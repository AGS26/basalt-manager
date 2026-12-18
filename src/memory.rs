//! How a start would fill the VRAM and the RAM, before doing it. The sizes come from the header of the model file; the
//! rules, from Basalt's documentation ("Memory floors") checked against real starts. Each start also corrects the
//! estimate (`Learned`), and while Basalt runs the split it reports is shown instead. All of it is informative: when
//! something cannot be read there is simply less to show.
//!
//! Basalt gives the experts all the VRAM left after the fixed part, so the VRAM is always "full"; what changes with the
//! settings is how many experts stay there, in RAM or on the SSD. The conversation (KV cache) grows on demand and takes
//! its room from the experts of the GPU: the bars show it at its full size.

use crate::config::{arg_value, Config};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const GIB: f64 = (1u64 << 30) as f64;

/// VRAM of the process beside the weights (CUDA context, sessions, scratch).
const VRAM_OVERHEAD: f64 = 0.5;
/// VRAM for what loads after the experts (windows, graphs, first requests).
const VRAM_AFTER: f64 = 0.43;
/// The MTP drafter backs its own KV at the start: this part of the model's (measured with int8 and nvfp4).
const MTP_KV: f64 = 0.098;
/// Default of --vram-reserve-mib on most models, and the floor Basalt imposes on Windows.
const VRAM_RESERVE_MIB: f64 = 700.0;
const VRAM_RESERVE_FLOOR_MIB: f64 = 256.0;
/// VRAM the expert cache never gives to the conversation (a prompt chunk needs it).
const VRAM_EXPERT_FLOOR: f64 = 0.63;
/// RAM of the server and the engine before they share out the rest.
const RAM_BASE: f64 = 3.0;
/// RAM they take later (checkpoints, graphs), and the cached part of the experts read from the SSD.
const RAM_LATER: f64 = 0.85;
const RAM_PER_SSD: f64 = 0.28;
/// Basalt leaves --ram-reserve-mib free plus this much.
const RAM_RESERVE_MIB: f64 = 2048.0;
const RAM_MARGIN: f64 = 2.25;
/// With experts on the SSD it also keeps file cache: half of their size, up to this.
const RAM_FILE_CACHE_MAX: f64 = 4.1;
/// Experts added to the RAM at the end of the load, with what was left (measured: between 0 and 2.7).
const RAM_TOP_UP: f64 = 1.3;

/// Bytes per token of the KV cache, from Basalt's documentation.
const KV_BYTES: &[(&str, &str, f64)] = &[
    // Basalt 0.9, docs/models/mistral5.md: about 6.4 GiB at 1,048,576 positions in either format.
    ("mistral-5-nano", "fp8", 6554.0),
    ("mistral-5-nano", "int8", 6554.0),
    ("qwen4-35b", "int8", 12083.0),
    ("qwen3.6-35b", "int8", 10547.0),
    // with its drafter, from the sizes it gives when the context does not fit
    ("inkling-2-mini", "nvfp4", 14450.0),
    ("inkling-2-mini", "fp8", 20400.0),
    ("inkling-2-mini", "int8", 20450.0),
    ("inkling-2-mini", "fp16", 36860.0),
    ("deepseek-v4.1", "fp8", 920.0),
    ("deepseek-v4.1", "fp16", 3200.0),
    ("ernie-5.5", "fp8", 4500.0),
    ("ernie-5.5", "fp16", 8700.0),
    // from a real start (fp8) and the contexts its documentation says that fit
    ("gemma-4-26b", "fp8", 5120.0),
    ("gemma-4-26b", "fp16", 9216.0),
    // only from the contexts its documentation says that fit (docs/models/gemma4.md), with the sizes of `LAYOUTS`
    ("gemma-4-12b", "fp8", 8192.0),
    ("gemma-4-12b", "fp16", 21000.0),
    ("gemma-4-31b", "fp8", 37000.0),
    ("gemma-4-31b", "fp16", 72000.0),
];

/// Gemma 4 and Inkling 2 share out the memory in another way: the token embedding stays in RAM, the whole conversation has
/// its room in the VRAM from the start, and the experts take all the RAM down to the reserve. What Basalt needs afterwards
/// comes out of the reserve, and below it for 10 s Basalt stops every request (measured on 0.7.3: it happened with 8 GB
/// free and with 18): `with_ram_cap` keeps that room.
struct Layout {
    prefix: &'static str,
    /// Token embedding, in GiB.
    embedding: f64,
    /// VRAM beside the weights, the experts and the conversation: drafter, buffers to read the prompt, CUDA, graphs.
    beside: f64,
    /// The same, only when part of the experts are not on the card: where they are copied to read the prompt.
    staging: f64,
    /// RAM of the server and the engine, without the embedding.
    ram: f64,
    /// What does not fit in RAM is read from the SSD. If not, Basalt does not start, and a limit changes nothing.
    ssd: bool,
}

const LAYOUTS: &[Layout] = &[
    // Nano keeps a RAM copy of every expert. Allow 201 MiB for one slot on top of generic overhead.
    Layout { prefix: "mistral-5-nano", embedding: 0.0, beside: VRAM_OVERHEAD + VRAM_AFTER + 201.0 / 1024.0, staging: 0.0, ram: RAM_BASE, ssd: false },
    // from real starts on a card of 8 GB
    Layout { prefix: "gemma-4-26b", embedding: 1.38, beside: 2.6, staging: 0.0, ram: 0.5, ssd: true },
    Layout { prefix: "inkling-2-mini", embedding: 0.86, beside: 1.83, staging: 1.0, ram: 0.0, ssd: false },
    // from its documentation
    Layout { prefix: "gemma-4-12b", embedding: 1.88, beside: 1.6, staging: 0.0, ram: 0.5, ssd: true },
    Layout { prefix: "gemma-4-31b", embedding: 2.63, beside: 1.6, staging: 0.0, ram: 0.5, ssd: true },
];
const LAYOUT_VRAM_RESERVE_MIB: f64 = 1024.0;
/// RAM they take once the experts are placed: until the model is ready and with the first requests (more if part of the
/// experts are read from the SSD), and the checkpoints with `CHECKPOINTS_MIB` or with the default.
const LATER: f64 = 1.3;
const LATER_SSD: f64 = 2.8;
const LATER_ALL_CHECKPOINTS: f64 = 1.9;
/// RAM that must be left when the experts are placed, or the load stops ("RAM ran out loading").
const RAM_TO_LOAD: f64 = 1.8;
/// RAM left for other programs to grow without Basalt stopping.
const RAM_SPARE: f64 = 1.5;
/// Basalt leaves the RAM reserve and `RAM_MARGIN` with Qwen4, and then takes this much until the model is ready and with the
/// first requests. With the reserve by default there is enough; with a smaller one it may end below what it asks for and
/// close ("RAM ran out loading": measured with 512 MiB and 19.5 GB free; with 22 all the experts fit and nothing is missing).
const QWEN4_LATER: f64 = 2.25;
/// RAM that Basalt wants free at the end of the load, whatever the reserve is.
const RAM_LOADED: f64 = 1.0;
/// RAM left beside it, for the error of the estimate and what other programs take while it loads.
const QWEN4_SPARE: f64 = 0.75;
/// Checkpoints when the RAM is short, instead of the 4096 by default.
pub const CHECKPOINTS_MIB: u32 = 512;

fn layout(p: &Pack) -> Option<&'static Layout> {
    let name = p.name.to_lowercase();
    LAYOUTS.iter().find(|g| name.starts_with(g.prefix))
}

/// Size of each KV format relative to int8.
fn kv_factor(format: &str) -> Option<f64> {
    Some(match format {
        "int8" => 1.0,
        "fp16" => 1.94,
        "nvfp4" => 0.6,
        "q4_0" => 0.55,
        "k8v4" => 0.773,
        "k8v5" => 0.883,
        _ => return None,
    })
}

// ------------------------------------------------------------------------------------------------ model file

/// Sizes inside a .basalt file, in GiB.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pack {
    pub name: String,
    pub experts: f64,
    /// Weights that always go to the GPU.
    pub weights: f64,
    pub mtp: f64,
    /// Block drafter (DFlash 2, DSpark…): the default one when the file has it.
    pub block_drafter: f64,
    pub vision: f64,
    /// N-gram table, read from the SSD or, with `--ple-io ram`, kept in RAM.
    pub table: f64,
}

pub const HEADER_BYTES: u64 = 64 << 10;
/// Part of a DSpark drafter that goes to the GPU: Basalt keeps the most used quarter of its experts there (2.41 of
/// 7.47 GiB on DeepSeek, by its documentation).
const DSPARK_VRAM: f64 = 0.32;

/// Reads the header: 64 KiB with a table of named sections (docs/model-file.md).
pub fn read_pack(path: &Path) -> Option<Pack> {
    let mut head = Vec::new();
    std::fs::File::open(path).ok()?.take(HEADER_BYTES).read_to_end(&mut head).ok()?;
    parse_pack(&path.file_name()?.to_string_lossy(), &head)
}

/// The same from the first `HEADER_BYTES` of a file that may be elsewhere.
pub fn parse_pack(name: &str, head: &[u8]) -> Option<Pack> {
    let mut p = Pack { name: name.to_string(), ..pack_from(&sections(head)?) };
    // The official Nano pack bundles the vision encoder in gguf. A text-only conversion is smaller.
    if name.eq_ignore_ascii_case("Mistral-5-Nano-Preview-MXFP4.basalt") && p.vision == 0.0
        && (p.weights + p.experts - 55.15).abs() < 0.1 && p.weights >= 3.1
    {
        p.vision = 3.1;
        p.weights -= p.vision;
    }
    Some(p)
}

fn sections(head: &[u8]) -> Option<Vec<(String, u64)>> {
    if head.get(..8)? != b"BASALTMF" {
        return None;
    }
    let n = u32::from_le_bytes(head.get(12..16)?.try_into().ok()?) as usize;
    (0..n)
        .map(|i| {
            let e = head.get(64 + i * 128..64 + (i + 1) * 128)?;
            let name = e[..64].split(|b| *b == 0).next()?;
            let size = u64::from_le_bytes(e[72..80].try_into().ok()?);
            Some((String::from_utf8_lossy(name).to_string(), size))
        })
        .collect()
}

fn pack_from(sections: &[(String, u64)]) -> Pack {
    let mut p = Pack::default();
    let has = |prefix: &str| sections.iter().any(|(n, _)| n.starts_with(prefix));
    // with dense sections, `gguf` only keeps what is not loaded (the n-gram table), unless the table has its own section;
    // without them it is the model
    let table_in_gguf = has("dense") && !has("engram");
    for (name, size) in sections {
        let g = *size as f64 / GIB;
        match name.as_str() {
            n if n == "meta" || n.starts_with("tokenizer") || n.ends_with(".index") => {}
            n if n.starts_with("experts") => p.experts += g,
            n if n.starts_with("vision") => p.vision += g,
            n if n.starts_with("mtp") => p.mtp += g,
            n if n.starts_with("dspark") => p.block_drafter += g * DSPARK_VRAM,
            n if ["dflash", "dfly"].iter().any(|d| n.starts_with(d)) => p.block_drafter += g,
            "gguf" if table_in_gguf => p.table += g,
            "engram" => p.table += g,
            _ => p.weights += g,
        }
    }
    p
}

// ------------------------------------------------------------------------------------------------ estimate

/// Corrections learned from the last real start of a model.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Learned {
    pub at: String,
    pub vram_overhead: Option<f64>,
    pub vram_after: Option<f64>,
    /// KV bytes per token, as int8.
    pub kv_bytes: Option<f64>,
    pub ram_base: Option<f64>,
}

/// What the machine has free without Basalt, in GiB.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Machine {
    pub vram_total: f64,
    pub vram_free: f64,
    pub ram_total: f64,
    pub ram_free: f64,
}

/// Parts of a memory, in GiB.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Split {
    pub total: f64,
    /// Other programs and the system.
    pub others: f64,
    /// Basalt's fixed part.
    pub fixed: f64,
    pub experts: f64,
    /// Conversations.
    pub kv: f64,
}

impl Split {
    pub fn free(&self) -> f64 {
        (self.total - self.used()).max(0.0)
    }
    pub fn used(&self) -> f64 {
        self.others + self.fixed + self.experts + self.kv
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub vram: Split,
    pub ram: Split,
    pub experts_total: f64,
    pub experts_ssd: f64,
    /// N-gram table that is read from the SSD, as it is made for: part of the download, but not of what is loaded.
    pub table_ssd: f64,
    /// Little or nothing is expected on the SSD, but within the error of the estimate (about 1 GiB).
    pub tight: bool,
    /// Experts on the GPU while the conversation is empty.
    pub experts_vram_empty: f64,
    /// The size of the conversation is unknown for this model.
    pub kv_unknown: bool,
    /// The context asked for does not fit in the VRAM: tokens that do.
    pub context_fits: Option<u64>,
    /// Part of the conversation is kept in RAM although all of it would fit in the VRAM (measured: 20-35 % slower).
    pub kv_needless: bool,
    /// GiB missing to load the model at all.
    pub missing: Option<f64>,
    /// GiB of experts in RAM from which Basalt would be left without the RAM it needs later: `with_ram_cap` asks for it.
    pub ram_cap: Option<f64>,
    /// The same for the checkpoints: fewer than by default.
    pub few_checkpoints: bool,
    /// It starts, but with so little RAM left that another program can make Basalt stop the requests.
    pub ram_short: bool,
    /// GiB of RAM missing to load a model that cannot leave experts on the SSD.
    pub missing_ram: Option<f64>,
    /// Reported by Basalt, not estimated.
    pub measured: bool,
    /// The VRAM free is the one there is now, not the one after the load.
    pub live: bool,
    /// Corrected with a real start.
    pub learned: bool,
}

fn number(args: &[String], flag: &str) -> Option<f64> {
    arg_value(args, flag)?.trim().parse().ok()
}

/// Several cards share the model in ways this does not model.
pub fn several_gpus(args: &[String]) -> bool {
    arg_value(args, "--gpu").is_some_and(|g| !matches!(g.trim(), "" | "0"))
}

/// VRAM of the drafter: the block one by default when the file has it.
fn drafter_size(p: &Pack, args: &[String], learned: &Learned) -> f64 {
    if number(args, "--spec").is_some_and(|s| s <= 1.0) {
        0.0
    } else if p.block_drafter > 0.0 && arg_value(args, "--drafter") != Some("mtp") {
        p.block_drafter
    } else if p.mtp > 0.0 {
        let kv = kv_per_token(p, args, learned).unwrap_or(0.0) / GIB;
        p.mtp + MTP_KV * kv * context(args)
    } else {
        0.0
    }
}

fn context(args: &[String]) -> f64 {
    number(args, "--max-context").unwrap_or(8192.0)
}

/// KV bytes per token with the format of the command line.
fn kv_per_token(p: &Pack, args: &[String], learned: &Learned) -> Option<f64> {
    let name = p.name.to_lowercase();
    let documented = |format: &str| {
        KV_BYTES
            .iter()
            .find(|(m, f, _)| name.starts_with(m) && *f == format)
            .map(|x| x.2)
    };
    if name.starts_with("mistral-5-nano") {
        let format = arg_value(args, "--kv").unwrap_or("fp8");
        return documented(format).map(|bytes| learned.kv_bytes.unwrap_or(bytes));
    }
    let format = arg_value(args, "--kv").unwrap_or(if documented("fp8").is_some() && documented("int8").is_none() { "fp8" } else { "fp16" });
    let int8 = learned.kv_bytes.or_else(|| documented("int8"));
    documented(format)
        .filter(|_| learned.kv_bytes.is_none())
        .or_else(|| Some(int8? * kv_factor(format)?))
}

fn vision_in_ram(p: &Pack, args: &[String]) -> f64 {
    match arg_value(args, "--vision") {
        Some("dynamic") | Some("cpu") => p.vision,
        _ => 0.0,
    }
}

pub fn estimate(p: &Pack, args: &[String], m: &Machine, learned: Option<&Learned>) -> Usage {
    let none = Learned::default();
    let l = learned.unwrap_or(&none);
    let mut u = Usage {
        experts_total: p.experts,
        learned: learned.is_some(),
        ..Default::default()
    };

    // VRAM: the fixed part first; the experts and the conversation share the rest
    let after = l.vram_after.unwrap_or(VRAM_AFTER);
    let own = layout(p);
    let nano = own.is_some_and(|o| o.prefix == "mistral-5-nano");
    let usual_reserve = if nano { 512.0 } else if own.is_some() { LAYOUT_VRAM_RESERVE_MIB } else { VRAM_RESERVE_MIB };
    let reserve = number(args, "--vram-reserve-mib").unwrap_or(usual_reserve).max(VRAM_RESERVE_FLOOR_MIB) / 1024.0;
    let vision_gpu = match arg_value(args, "--vision") {
        Some(v) if v.parse::<u32>().is_ok() => p.vision,
        _ => 0.0,
    };
    let context = if nano { number(args, "--max-context").unwrap_or(32768.0) } else { context(args) };
    let want = kv_per_token(p, args, l).unwrap_or(0.0) / GIB * context;
    let fixed = match own {
        Some(o) => {
            let whole = p.weights - o.embedding + o.beside;
            whole + if whole + reserve + want + p.experts > m.vram_free { o.staging } else { 0.0 }
        }
        None => p.weights + drafter_size(p, args, l) + vision_gpu + l.vram_overhead.unwrap_or(VRAM_OVERHEAD) + after,
    };
    let room = m.vram_free - fixed - reserve;
    if room < 0.0 {
        u.missing = Some(-room);
    } else if p.experts > room && crate::family::of(&p.name).is_some_and(|f| !f.experts_outside) {
        u.missing = Some(p.experts - room);
    }
    let room = room.max(0.0);

    let per_token = kv_per_token(p, args, l).map(|b| b / GIB);
    u.kv_unknown = per_token.is_none();
    let per_token = per_token.unwrap_or(0.0);
    let resident = number(args, "--kv-resident").filter(|n| *n > 0.0 && *n < context);
    let kv_want = per_token * resident.unwrap_or(context);
    // (the staging already is that room)
    let floor = if own.is_some_and(|o| o.staging > 0.0) { 0.0 } else { VRAM_EXPERT_FLOOR };
    let kv_max = (room - p.experts.min(floor)).max(0.0);
    if kv_want > kv_max && u.missing.is_none() {
        u.context_fits = Some((kv_max / per_token) as u64);
    }
    u.kv_needless = resident.is_some() && per_token > 0.0 && per_token * context <= kv_max;
    let kv = kv_want.min(kv_max);
    u.experts_vram_empty = p.experts.min(if own.is_some() { room - kv } else { room });
    u.vram = Split {
        total: m.vram_total,
        others: (m.vram_total - m.vram_free).max(0.0),
        fixed: fixed.min(m.vram_free),
        experts: p.experts.min(room - kv),
        kv,
    };

    // RAM: what the load finds free, less the floors, holds the experts the GPU does not; the rest stay on the SSD
    let table = if arg_value(args, "--ple-io") == Some("ram") { p.table } else { 0.0 };
    u.table_ssd = p.table - table;
    let engine = own.map_or(l.ram_base.unwrap_or(RAM_BASE), |o| o.ram + o.embedding);
    let base = engine + vision_in_ram(p, args) + table;
    let streamed = resident.map_or(0.0, |_| per_token * context);
    let found = m.ram_free - base - streamed;
    let outside = if nano { p.experts } else { p.experts - u.experts_vram_empty };
    let ram_reserve = number(args, "--ram-reserve-mib").unwrap_or(RAM_RESERVE_MIB) / 1024.0;
    if let Some(o) = own.filter(|_| outside > 0.0) {
        let after = |later: f64| found - ram_reserve - RAM_SPARE - later;
        let short = outside > after(LATER);
        if !o.ssd {
            u.missing_ram = Some(outside + RAM_TO_LOAD - found).filter(|n| *n > 0.0);
            u.ram_short = short;
        } else if short && arg_value(args, "--resident-budget-gib").is_none() {
            u.ram_cap = Some(after(LATER_SSD).floor().max(1.0));
        }
        // (a limit of the user's can already leave room for all of them)
        let in_ram = number(args, "--resident-budget-gib").filter(|_| o.ssd).map_or(outside, |b| outside.min(b));
        u.few_checkpoints = in_ram > after(LATER_ALL_CHECKPOINTS);
    }
    if p.name.to_lowercase().starts_with("qwen4") && ram_reserve * 1024.0 < RAM_RESERVE_MIB && arg_value(args, "--resident-budget-gib").is_none() {
        let most = found - QWEN4_LATER - ram_reserve.max(RAM_LOADED) - QWEN4_SPARE;
        u.ram_cap = Some((most * 10.0).floor() / 10.0).filter(|_| outside > most).map(|n| n.max(1.0));
    }
    let margin = ram_reserve + if own.is_some() { 0.1 } else { RAM_MARGIN };
    let short = outside - (found - margin);
    let mut ssd = if outside <= 0.0 || short <= 0.0 || own.is_some_and(|o| !o.ssd) {
        0.0
    } else if short <= RAM_FILE_CACHE_MAX {
        2.0 * short
    } else {
        short + RAM_FILE_CACHE_MAX
    };
    let before_top_up = ssd;
    ssd = (ssd - if own.is_some() { 0.0 } else { RAM_TOP_UP }).max(0.0);
    if let Some(budget) = number(args, "--resident-budget-gib").filter(|_| own.is_none_or(|o| o.ssd)).or(u.ram_cap) {
        ssd = ssd.max(outside - budget);
    }
    let ssd = ssd.clamp(0.0, outside.max(0.0));
    u.experts_ssd = ssd;
    u.tight = before_top_up > 0.0 && ssd < 0.5;
    let fixed = (base + RAM_LATER + RAM_PER_SSD * ssd).min(m.ram_free);
    let experts = (outside - ssd).clamp(0.0, m.ram_free - fixed);
    let parked = number(args, "--conversation-cache-mib").unwrap_or(0.0) / 1024.0;
    u.ram = Split {
        total: m.ram_total,
        others: (m.ram_total - m.ram_free).max(0.0),
        fixed,
        experts,
        kv: (streamed + parked).clamp(0.0, m.ram_free - fixed - experts),
    };
    u
}

// ------------------------------------------------------------------------------------------------ real starts

/// What the engine's log says about the last start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measured {
    pub experts_vram: f64,
    pub experts_ram: f64,
    pub experts_ssd: f64,
    /// VRAM left with everything loaded.
    pub vram_free: Option<f64>,
    /// VRAM free when the experts are placed, and what is set aside for later loads.
    vram_before: Option<f64>,
    vram_after: Option<f64>,
    /// RAM the load found free.
    ram_found: Option<f64>,
    kv_bytes: Option<f64>,
    /// Arguments of that start (first line of the app's log).
    args: Vec<String>,
}

/// Reads the engine log named in `log` (the server's output, written by the app).
pub fn measure(log: &Path) -> Option<Measured> {
    let server = std::fs::read_to_string(log).ok()?;
    let engine = server.lines().rev().find_map(|l| l.split_once("engine log: ")).map(|x| x.1.trim())?;
    let mut f = std::fs::File::open(engine).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(512 << 10))).ok()?;
    let mut buf = vec![];
    f.read_to_end(&mut buf).ok()?;
    let args = crate::config::split_args(server.lines().next().unwrap_or(""));
    parse_engine_log(&String::from_utf8_lossy(&buf), args)
}

/// The number right before `after` in `text`.
fn before(text: &str, after: &str) -> Option<f64> {
    text.split_once(after)?.0.split_whitespace().last()?.trim_start_matches(['(', '+']).parse().ok()
}

fn parse_engine_log(text: &str, args: Vec<String>) -> Option<Measured> {
    // only the last start
    let start = text.rfind("VRAM reserve:").unwrap_or(0);
    let text = &text[start..];
    let line = |what: &str| text.lines().rev().find(|l| l.contains(what));
    let mut m = Measured { args, ..Default::default() };

    // "experts live in VRAM 3.7 GiB (22%), peer GPU …, RAM 7.3 GiB + 1.3 GiB topped up (51%), file (SSD) 4.7 GiB (28%); …"
    let experts = line("experts live in VRAM")?;
    m.experts_vram = before(experts.split_once("live in VRAM")?.1, "GiB")?;
    let ram = experts.split_once(", RAM ")?.1;
    let (ram, ssd) = ram.split_once("file (SSD)")?;
    m.experts_ram = before(ram, "GiB")? + before(ram, "GiB topped up").unwrap_or(0.0);
    m.experts_ssd = before(ssd, "GiB")?;

    m.vram_free = line("of VRAM free with everything loaded").and_then(|l| before(l, "MiB of VRAM")).map(|x| x / 1024.0);
    // "expert cache auto: 4.62 GiB free, 512 MiB reserved (+7 MiB for …, +368 MiB for …, +61 MiB for …) -> 2236 slots"
    if let Some(l) = line("expert cache auto:") {
        m.vram_before = before(l, "GiB free");
        m.vram_after = l.split_once("reserved").map(|(_, rest)| {
            rest.split('+').skip(1).filter_map(|p| p.split_whitespace().next()?.parse::<f64>().ok()).sum::<f64>() / 1024.0
        });
    }
    m.ram_found = line("RAM floor").and_then(|l| before(l, "GiB free"));
    // "elastic KV: 4096 cells backed per session, the other 0.91 GiB of KV are …"
    if let (Some(l), Some(ctx)) = (line("cells backed per session"), number(&m.args, "--max-context")) {
        let format = arg_value(&m.args, "--kv").unwrap_or("fp16");
        m.kv_bytes = (|| {
            let cells = before(l, "cells backed")?;
            let gib = before(l, "GiB of KV")?;
            (ctx > cells).then_some(())?;
            Some(gib * GIB / (ctx - cells) / kv_factor(format)?)
        })();
    }
    Some(m)
}

impl Measured {
    /// Did that start load this model?
    pub fn is_model(&self, model: &str) -> bool {
        self.args.iter().any(|a| a == model.trim())
    }

    /// Corrections for the next estimates. `idle`: what was free before that start, if it is known.
    pub fn learn(&self, p: &Pack, idle: Option<Machine>, at: String, old: Option<&Learned>) -> Learned {
        let none = Learned::default();
        let old = old.unwrap_or(&none);
        let kv = Learned { kv_bytes: self.kv_bytes.or(old.kv_bytes), ..Default::default() };
        // with the conversation streamed from RAM both memories hold parts of it: nothing to learn from there
        let idle = idle.filter(|_| number(&self.args, "--kv-resident").unwrap_or(0.0) == 0.0);
        let overhead = idle
            .zip(self.vram_before)
            .map(|(i, free)| i.vram_free - free - p.weights - drafter_size(p, &self.args, &kv))
            .filter(|x| (0.0..4.0).contains(x));
        let table = if arg_value(&self.args, "--ple-io") == Some("ram") { p.table } else { 0.0 };
        let ram_base = idle
            .zip(self.ram_found)
            .map(|(i, found)| i.ram_free - found - vision_in_ram(p, &self.args) - table)
            .filter(|x| (0.0..16.0).contains(x));
        Learned {
            at,
            vram_overhead: overhead.or(old.vram_overhead),
            vram_after: self.vram_after.or(old.vram_after),
            kv_bytes: kv.kv_bytes,
            ram_base: ram_base.or(old.ram_base),
        }
    }

    /// The bars while Basalt runs: the experts it reported and the RAM free now. `est` fills in what it does not say.
    /// `vram_free_now`: if the card can be asked; without it, what was left after the load.
    pub fn usage(&self, est: &Usage, ram_free_now: f64, vram_free_now: Option<f64>) -> Usage {
        let mut u = est.clone();
        u.measured = true;
        u.tight = false;
        u.experts_ssd = self.experts_ssd;
        u.experts_vram_empty = self.experts_vram;
        u.vram.experts = (self.experts_vram - u.vram.kv).max(0.0);
        if let Some(free) = self.vram_free {
            u.vram.fixed = (u.vram.total - u.vram.others - free - u.vram.experts - u.vram.kv).max(0.0);
        }
        if let Some(free) = vram_free_now {
            // the parts of Basalt were set when it loaded: what changes since then is of other programs
            let used = (u.vram.total - free - u.vram.experts - u.vram.kv).max(0.0);
            u.vram.others = (used - u.vram.fixed).max(0.0);
            u.vram.fixed = used - u.vram.others;
            u.live = true;
        }
        u.ram.experts = self.experts_ram;
        u.ram.kv = 0.0; // already in what the system reports as used
        u.ram.others = (u.ram.total - ram_free_now - u.ram.experts - u.ram.fixed).max(0.0);
        u.ram.fixed = (u.ram.total - ram_free_now - u.ram.experts - u.ram.others).max(0.0);
        u
    }
}

/// The command line with a limit for the experts in RAM, if this model needs one here and the user set none. It depends on
/// the RAM free at that moment, so it is added to each start and not to the settings.
pub fn with_ram_cap(mut args: Vec<String>, pack: &Pack, m: &Machine) -> Vec<String> {
    if several_gpus(&args) {
        return args;
    }
    let u = estimate(pack, &args, m, None);
    if let Some(cap) = u.ram_cap {
        args.extend(["--resident-budget-gib".into(), cap.to_string()]);
    }
    if u.few_checkpoints && arg_value(&args, "--checkpoint-pool-mib").is_none() {
        args.extend(["--checkpoint-pool-mib".into(), CHECKPOINTS_MIB.to_string()]);
    }
    args
}

/// What to show: what Basalt reported if it is running, or the estimate for these arguments. None if the model or the
/// GPU cannot be read, or with several cards.
pub fn current(cfg: &Config, args: &[String], snap: &crate::controller::Snapshot) -> Option<Usage> {
    let pack = snap.pack.as_ref()?;
    let learned = cfg.memory.get(&pack.name);
    let guess = |args: &[String], m: &Machine| {
        (m.vram_total > 0.0 && m.ram_total > 0.0 && !several_gpus(args)).then(|| estimate(pack, args, m, learned))
    };
    if let (Some(real), Some(ram_free)) = (&snap.measured, snap.ram_free) {
        return Some(real.usage(&guess(&real.args, &idle_machine(snap)?)?, ram_free, snap.vram_free));
    }
    guess(args, snap.machine.as_ref()?)
}

/// What the machine has free without Basalt. The app may have been opened with it already running: then it is rebuilt.
pub fn idle_machine(snap: &crate::controller::Snapshot) -> Option<Machine> {
    snap.machine.or_else(|| {
        let (real, ram_free, hw) = (snap.measured.as_ref()?, snap.ram_free?, snap.hw.as_ref()?);
        let (vram, ram) = (hw.vram_mib? as f64 / 1024.0, hw.ram_mib? as f64 / 1024.0);
        let before = ram_free + real.experts_ram + RAM_BASE + RAM_LATER;
        Some(Machine { vram_total: vram, vram_free: vram - 0.25, ram_total: ram, ram_free: before.min(ram) })
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::config::split_args;

    /// Qwen4-35B-A3B-NVFP4.basalt
    pub fn qwen4() -> Pack {
        let s: Vec<(String, u64)> = [
            ("tokenizer/vocab.json", 5740407u64),
            ("dense", 130175488),
            ("dense.index", 61383),
            ("experts", 18119557120),
            ("experts.layout", 1257),
            ("gguf", 12060602368),
            ("mtp/dense", 43940864),
            ("mtp/experts", 226492416),
            ("vision/mmproj", 902821632),
            ("dense_i8", 1420887040),
            ("dflash2", 549472768),
            ("head_i8", 509552640),
            ("hc_fp8", 353740800),
            ("meta", 11945233),
        ]
        .iter()
        .map(|(n, b)| (n.to_string(), *b))
        .collect();
        Pack { name: "Qwen4-35B-A3B-NVFP4.basalt".into(), ..pack_from(&s) }
    }

    /// RTX 5070 Laptop 8 GB, 32 GB of RAM.
    pub fn machine(ram_free: f64) -> Machine {
        Machine { vram_total: 7.96, vram_free: 7.706, ram_total: 31.64, ram_free }
    }

    fn near(a: f64, b: f64, tolerance: f64) {
        assert!((a - b).abs() <= tolerance, "{a:.2} should be near {b:.2}");
    }

    /// Real starts: arguments, RAM free before → experts in VRAM, RAM and SSD.
    #[test]
    fn matches_real_starts() {
        for (args, ram, vram, in_ram, ssd) in [
            ("--max-context 131072 --kv nvfp4 --drafter mtp --vision dynamic --ple-io direct --vram-reserve-mib 512", 18.42, 3.7, 9.5, 3.7),
            ("--max-context 131072 --kv int8 --drafter mtp --vision off", 19.47, 3.5, 12.0, 1.4),
            ("--max-context 131072 --kv nvfp4 --drafter mtp --vision off --vram-reserve-mib 1500 --resident-budget-gib 6", 20.97, 2.8, 6.0, 8.1),
        ] {
            let u = estimate(&qwen4(), &split_args(args), &machine(ram), None);
            near(u.experts_vram_empty, vram, 0.2);
            near(u.ram.experts, in_ram, 1.3);
            near(u.experts_ssd, ssd, 1.3);
            near(u.experts_vram_empty + u.ram.experts + u.experts_ssd, u.experts_total, 0.01);
            assert!(u.context_fits.is_none() && u.missing.is_none());
        }
    }

    fn gemma26() -> Pack {
        Pack { name: "Gemma-4-26B-A4B-it-NVFP4-F8.basalt".into(), weights: 4.05, experts: 11.96, vision: 1.11, ..Default::default() }
    }

    /// Real starts of Gemma with a limit set by hand (0: none), on a card of 8 GB and on one of 16 GB with 16 GB of RAM
    /// (its free VRAM is not in the logs: the one that fits them).
    #[test]
    fn matches_real_starts_of_gemma() {
        let big = |ram_free: f64| Machine { vram_total: 15.92, vram_free: 14.4, ram_total: 15.9, ram_free };
        for (args, m, vram, in_ram, ssd) in [
            ("--max-context 65536 --kv fp8 --resident-budget-gib 99", machine(16.2), 1.5, 10.5, 0.0),
            ("--max-context 65536 --kv fp8 --resident-budget-gib 7", machine(16.2), 1.5, 7.0, 3.6),
            ("--max-context 65536 --kv fp8 --resident-budget-gib 99", machine(12.0), 1.5, 2.9, 7.6),
            ("--max-context 262144 --kv fp8 --resident-budget-gib 99", big(10.5), 6.8, 5.2, 0.0),
            ("--max-context 262144 --kv fp8 --resident-budget-gib 99", big(9.5), 6.6, 3.1, 2.3),
        ] {
            let u = estimate(&gemma26(), &split_args(&format!("{args} --vision dynamic")), &m, None);
            near(u.experts_vram_empty, vram, 0.8);
            near(u.ram.experts, in_ram, 0.8);
            near(u.experts_ssd, ssd, 1.3);
            assert!(u.context_fits.is_none() && u.missing.is_none());
        }
        // "not enough device memory for the expert tier"
        let u = estimate(&gemma26(), &split_args("--max-context 262144 --kv fp8 --vision dynamic"), &machine(8.1), None);
        assert!(u.context_fits.is_some_and(|n| n >= 131_072));
    }

    #[test]
    fn gemma_leaves_ram_for_later() {
        let args = || split_args("--max-context 65536 --kv fp8 --vision dynamic");
        let line = |ram: f64, extra: &str| {
            let mut a = args();
            a.extend(split_args(extra));
            with_ram_cap(a, &gemma26(), &machine(ram)).join(" ")
        };
        assert!(line(16.2, "").ends_with("--resident-budget-gib 6 --checkpoint-pool-mib 512"), "{}", line(16.2, ""));
        assert!(line(9.0, "").contains("--resident-budget-gib 1 "));
        // without a limit it also failed here, with 1.4 GB more for another program
        assert!(line(18.0, "").contains("--resident-budget-gib 8 "), "{}", line(18.0, ""));
        assert!(line(19.0, "").ends_with("dynamic --checkpoint-pool-mib 512"), "{}", line(19.0, ""));
        assert!(line(20.0, "").ends_with("dynamic"), "there is enough for everything");
        // what the user set stays
        assert!(line(16.2, "--resident-budget-gib 9").ends_with("--resident-budget-gib 9 --checkpoint-pool-mib 512"));
        assert!(line(16.2, "--resident-budget-gib 3").ends_with("--resident-budget-gib 3"));
        assert!(line(16.2, "--checkpoint-pool-mib 2048").ends_with("--checkpoint-pool-mib 2048 --resident-budget-gib 6"));
        // Basalt already leaves that room with Qwen4
        assert_eq!(with_ram_cap(args(), &qwen4(), &machine(12.0)), args());
        // the estimate counts with it
        let u = estimate(&gemma26(), &args(), &machine(16.2), None);
        assert!(u.ram.experts <= 6.0 && u.experts_ssd > 2.0);
        // one that fits whole in the card
        let small = Pack { name: "Gemma-4-12B-it-F8.basalt".into(), weights: 13.4, ..Default::default() };
        let card = Machine { vram_total: 15.92, vram_free: 15.6, ram_total: 15.9, ram_free: 8.0 };
        let u = estimate(&small, &split_args("--max-context 262144 --kv fp8"), &card, None);
        near(u.context_fits.unwrap() as f64 / 192_500.0, 1.0, 0.05);
        assert_eq!((u.ram_cap, u.missing), (None, None));
    }

    /// Real starts with a reserve of 512 MiB: without a limit it ended with "RAM ran out loading" with 19.5 GB free; with one of
    /// 11.5 or 12 it started, with 2.0 and 1.6 GB left.
    #[test]
    fn qwen4_with_a_small_reserve() {
        let line = |ram: f64, extra: &str| {
            let args = split_args(&format!("--max-context 131072 --kv int8 --drafter mtp --vision dynamic {extra}"));
            let n = args.len();
            with_ram_cap(args, &qwen4(), &machine(ram))[n..].join(" ")
        };
        for ram in [19.45, 19.49, 19.77] {
            let added = line(ram, "--ram-reserve-mib 512");
            let cap: f64 = added.strip_prefix("--resident-budget-gib ").unwrap().parse().unwrap();
            assert!((11.0..12.0).contains(&cap), "{ram}: {cap}");
        }
        assert_eq!(line(22.0, "--ram-reserve-mib 512"), "", "everything fits");
        assert_eq!(line(6.0, "--ram-reserve-mib 512"), "--resident-budget-gib 1");
        // Basalt leaves enough with its own reserve, and what the user set stays
        assert_eq!(line(19.5, "--ram-reserve-mib 2048"), "");
        assert_eq!(line(19.5, "--ram-reserve-mib 512 --resident-budget-gib 13"), "");
        // the bars count with it
        let u = estimate(&qwen4(), &split_args("--max-context 131072 --kv int8 --drafter mtp --vision dynamic --ram-reserve-mib 512"), &machine(19.75), None);
        near(u.ram.experts, 11.5, 0.6);
        near(u.experts_ssd, 1.8, 0.6);
    }

    /// Inkling starts with every expert in RAM or does not start: on this card, 127K (nvfp4) and 98K (int8) fit.
    #[test]
    fn inkling_needs_the_ram() {
        let pack = Pack { name: "Inkling-2-Mini-NVFP4-MX8.basalt".into(), weights: 3.03, experts: 14.6, vision: 0.6, ..Default::default() };
        let with = |args: &str, ram: f64| estimate(&pack, &split_args(&format!("{args} --vision dynamic")), &machine(ram), None);
        for (kv, fits) in [("nvfp4", 126_976.0), ("int8", 98_304.0), ("fp8", 98_304.0), ("fp16", 53_248.0)] {
            let u = with(&format!("--max-context 1048576 --kv {kv}"), 20.0);
            let n = u.context_fits.unwrap() as f64;
            assert!(n <= fits && n > fits * 0.85, "{kv}: {n}");
        }
        let args = "--max-context 65536 --kv nvfp4";
        let u = with(args, 18.5);
        near(u.ram.experts, 13.56, 0.3);
        assert!(u.ram_short && u.missing_ram.is_none() && u.experts_ssd == 0.0);
        assert!(with(args, 16.5).missing_ram.is_some(), "RAM ran out loading");
        let u = with(args, 21.0);
        assert!(!u.ram_short && u.missing_ram.is_none());
        // a limit would change nothing: only the checkpoints
        let line = with_ram_cap(split_args(args), &pack, &machine(18.5)).join(" ");
        assert_eq!(line, format!("{args} --checkpoint-pool-mib 512"));
        // everything on a big card
        let big = Machine { vram_total: 32.0, vram_free: 31.0, ram_total: 32.0, ram_free: 12.0 };
        let u = estimate(&pack, &split_args(args), &big, None);
        assert!(u.ram.experts < 0.01 && !u.ram_short && u.missing.is_none() && u.missing_ram.is_none());
    }

    /// With 512K, Basalt said that 266240 (int8) and 401408 (nvfp4) tokens fit.
    #[test]
    fn mistral_nano_memory() {
        // Section sizes from the public MXFP4 pack. A conversion without vision has a smaller gguf.
        let pack = |gguf: u64| {
            let mut head = [0u8; 64 + 2 * 128];
            head[..8].copy_from_slice(b"BASALTMF");
            head[12..16].copy_from_slice(&2u32.to_le_bytes());
            for (offset, name, size) in [(64, "experts", 49_627_004_928u64), (192, "gguf", gguf)] {
                head[offset..offset + name.len()].copy_from_slice(name.as_bytes());
                head[offset + 72..offset + 80].copy_from_slice(&size.to_le_bytes());
            }
            parse_pack("Mistral-5-Nano-Preview-MXFP4.basalt", &head).unwrap()
        };
        let p = pack(9_554_886_656);
        assert_eq!(p.vision, 3.1);
        assert_eq!(pack(6_226_000_000).vision, 0.0);
        let mut m = Machine { vram_total: 32.0, vram_free: 32.0, ram_total: 64.0, ram_free: 60.0 };
        let u = estimate(&p, &[], &m, None);
        near(u.vram.kv, 0.2, 0.01);
        near(u.ram.experts, p.experts, 0.01);
        for kv in ["int8", "fp8"] {
            let args = split_args(&format!("--kv {kv} --max-context 1048576 --vision dynamic"));
            let full = estimate(&p, &args, &m, None);
            near(full.vram.kv, 6.4, 0.01);
            near(full.ram.fixed - u.ram.fixed, 3.1, 0.01);
        }
        m.ram_free = 32.0;
        let short = estimate(&p, &[], &m, None);
        assert!(short.missing_ram.is_some() && short.experts_ssd == 0.0);
    }

    #[test]
    fn context_that_does_not_fit() {
        for (args, fits) in [
            ("--max-context 524288 --kv int8 --drafter dflash2 --vram-reserve-mib 512", 266_240.0),
            ("--max-context 524288 --kv nvfp4 --drafter mtp --vram-reserve-mib 512", 401_408.0),
        ] {
            let u = estimate(&qwen4(), &split_args(args), &machine(18.0), None);
            near(u.context_fits.unwrap() as f64 / fits, 1.0, 0.12);
        }
        let streamed = split_args("--max-context 524288 --kv int8 --kv-resident 32768");
        let u = estimate(&qwen4(), &streamed, &machine(28.0), None);
        assert!(u.context_fits.is_none() && u.ram.kv > 5.0 && !u.kv_needless);
        let needless = split_args("--max-context 131072 --kv int8 --kv-resident 32768");
        assert!(estimate(&qwen4(), &needless, &machine(28.0), None).kv_needless);
    }

    #[test]
    fn other_machines() {
        let args = split_args("--max-context 131072 --kv int8");
        let big = Machine { vram_total: 32.0, vram_free: 31.0, ram_total: 64.0, ram_free: 50.0 };
        let u = estimate(&qwen4(), &args, &big, None);
        near(u.vram.experts, u.experts_total, 0.01);
        assert!(u.experts_ssd == 0.0 && u.ram.experts == 0.0 && u.vram.free() > 5.0);
        // a dense model bigger than the card; its KV size is not documented
        let dense = pack_from(&[("gguf".into(), 20 << 30), ("vision/mmproj".into(), 1 << 30)]);
        let u = estimate(&dense, &args, &machine(18.0), None);
        assert!(u.missing.unwrap() > 12.0 && u.kv_unknown);
        assert!(u.vram.used() <= u.vram.total + 1e-9 && u.ram.used() <= u.ram.total + 1e-9);
        // no free RAM at all: still within the total
        let u = estimate(&qwen4(), &split_args("--ple-io ram --conversation-cache-mib 99999"), &machine(1.0), None);
        assert!(u.ram.used() <= u.ram.total + 1e-9 && u.vram.used() <= u.vram.total + 1e-9);
    }

    const LOG: &str = "\
12-12 14:55:41 basalt generate: VRAM reserve: 512 MiB (--vram-reserve-mib)
12-12 14:55:45 basalt generate: expert cache auto: 4.62 GiB free, 512 MiB reserved (+7 MiB for the draft head, +368 MiB for what the start loads after, +61 MiB for the first requests) -> 2236 slots
12-12 14:55:45 basalt generate: elastic KV: 4096 cells backed per session, the other 0.91 GiB of KV are the expert cache's last 550 slots until a request needs them
12-12 14:55:45 basalt generate: RAM floor 7.3 GiB (3.1 file cache) of 14.4 GiB free, 6.2 GiB experts on SSD, RAM copy target 7.0 GiB
12-12 14:55:58 basalt generate: experts live in VRAM 3.7 GiB (22%), peer GPU 0.0 GiB (0%), RAM 6.8 GiB + 2.7 GiB topped up (56%), file (SSD) 3.7 GiB (22%); 16.9 GiB in all
12-12 14:56:06 basalt serve: 651 MiB of VRAM free with everything loaded
";

    #[test]
    fn learns_from_the_engine_log() {
        let args = split_args("x serve --max-context 131072 --kv nvfp4 --drafter mtp --vision dynamic --vram-reserve-mib 512");
        // an older start before it is ignored
        let text = format!("{}{LOG}", LOG.replace("3.7 GiB (22%), peer", "1.0 GiB (6%), peer"));
        let m = parse_engine_log(&text, args.clone()).unwrap();
        assert_eq!((m.experts_vram, m.experts_ram, m.experts_ssd), (3.7, 9.5, 3.7));
        near(m.vram_free.unwrap(), 0.636, 0.001);
        let l = m.learn(&qwen4(), Some(machine(18.42)), "now".into(), None);
        near(l.vram_after.unwrap(), 0.426, 0.001);
        near(l.kv_bytes.unwrap(), 12_800.0, 300.0);
        near(l.ram_base.unwrap(), 3.18, 0.02);
        let u = estimate(&qwen4(), &args, &machine(18.42), Some(&l));
        assert!(u.learned);
        near(u.experts_vram_empty, 3.69, 0.03);
        // without knowing what was free before, earlier corrections stay
        let again = m.learn(&qwen4(), None, "later".into(), Some(&l));
        assert_eq!((again.ram_base, again.vram_overhead), (l.ram_base, l.vram_overhead));

        // another program takes 0.2 GB of the card, and gives it back
        let busy = m.usage(&u, 3.13, Some(0.436));
        near(busy.vram.free(), 0.436, 0.01);
        let now = m.usage(&u, 3.13, None);
        near(busy.vram.others - now.vram.others, 0.2, 0.01);
        assert!(busy.live && !now.live && busy.vram.experts == now.vram.experts);
        near(m.usage(&u, 3.13, Some(6.0)).vram.fixed, 0.0, 2.5);
        near(now.ram.free(), 3.13, 0.01);
        near(now.vram.free(), 0.636, 0.01);
        assert!(now.measured && now.ram.experts == 9.5);
    }

    /// The n-gram table is never loaded, whether it is inside `gguf` or in its own section.
    #[test]
    fn tables_are_not_weights() {
        let g = |n: &str, gib: u64| (n.to_string(), gib << 30);
        let deepseek = pack_from(&[g("dense", 1), g("experts", 123), g("gguf", 7), g("engram", 103), g("dspark/gguf", 7)]);
        assert_eq!((deepseek.weights, deepseek.table, deepseek.experts), (8.0, 103.0, 123.0));
        near(deepseek.block_drafter, 2.24, 0.01);
        let qwen4 = pack_from(&[g("dense_i8", 1), g("experts", 17), g("gguf", 11)]);
        assert_eq!((qwen4.weights, qwen4.table), (1.0, 11.0));
    }

    #[test]
    fn unknown_logs_and_files_are_ignored() {
        assert_eq!(parse_engine_log("basalt 9.0 says something else", vec![]), None);
        let m = parse_engine_log("experts live in VRAM 3.7 GiB (22%), RAM 6.8 GiB (40%), file (SSD) 0.0 GiB", vec![]).unwrap();
        assert_eq!((m.experts_ram, m.vram_free, m.kv_bytes), (6.8, None, None));
        assert_eq!(sections(b"GGUF...."), None);
        assert_eq!(sections(b"BASALTMF\x02\0\0\0\x09\0\0\0"), None); // truncated table
    }
}
