//! Instant recommendation for the Auto button, from the hardware. It is an estimate: the test (autotest.rs)
//! replaces it with measured values. It only proposes values that exist in the JSON options.

use crate::config::Config;
use crate::memory::{self, Machine, Pack};
use std::collections::BTreeMap;
use std::process::Command;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hw {
    pub gpu_name: Option<String>,
    pub vram_mib: Option<u64>,
    /// Free when it was asked (Basalt may have been running).
    pub vram_free_mib: Option<u64>,
    /// What the driver keeps for itself: neither free nor in use.
    pub vram_reserved_mib: Option<u64>,
    /// NVIDIA cards in the computer.
    pub gpus: usize,
    pub ram_mib: Option<u64>,
}

/// VRAM of GPU 0 (nvidia-smi ships with the NVIDIA driver on Windows and Linux) and total RAM.
pub fn detect() -> Hw {
    let mut hw = Hw {
        ram_mib: crate::platform::ram_mib().map(|r| r.0),
        ..Default::default()
    };
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=name,memory.total,memory.free,memory.used",
        "--format=csv,noheader,nounits",
    ]);
    crate::platform::no_window(&mut cmd);
    if let Ok(out) = cmd.output() {
        let text = String::from_utf8_lossy(&out.stdout);
        hw.gpus = text.lines().filter(|l| l.contains(',')).count();
        if let Some(line) = text.lines().next() {
            let mut parts = line.rsplitn(4, ',');
            let used: Option<u64> = parts.next().and_then(|v| v.trim().parse().ok());
            hw.vram_free_mib = parts.next().and_then(|v| v.trim().parse().ok());
            hw.vram_mib = parts.next().and_then(|v| v.trim().parse().ok());
            let taken = used.zip(hw.vram_free_mib).map(|(u, f)| u + f);
            hw.vram_reserved_mib = hw.vram_mib.zip(taken).map(|(total, taken)| total.saturating_sub(taken));
            hw.gpu_name = parts.next().map(|n| n.trim().to_string());
        }
    }
    hw
}

/// Recommended value per option. General rules for models whose experts do not all fit on the GPU:
/// with little VRAM, save memory (KV nvfp4, MTP drafter) so more experts fit; with plenty, favour
/// precision (int8) and the default drafter. The context grows with VRAM and never exceeds the slider's limit.
pub fn estimate(cfg: &Config, hw: &Hw) -> BTreeMap<String, String> {
    let vram = hw.vram_mib.unwrap_or(0);
    let small = vram == 0 || vram <= 12 * 1024;
    let kv = if small { "nvfp4" } else { "int8" };
    // the models without those formats have one of 8 bits
    let kv = if cfg.accepts("kv", kv) { kv } else { "fp8" };
    let mut want: Vec<(&str, String)> = vec![
        ("kv", kv.into()),
        ("drafter", if small { "mtp" } else { "dflash2" }.into()),
        ("vision", "dynamic".into()),
    ];
    let ctx_target: u64 = match vram {
        0..=8_800 => 131_072,
        8_801..=17_000 => 262_144,
        17_001..=25_000 => 524_288,
        _ => 1_048_576,
    };
    let ctx_target = cfg.family().map_or(ctx_target, |f| ctx_target.min(f.max_context));
    want.push(("context", ctx_target.to_string()));

    let mut out = BTreeMap::new();
    for (key, value) in want {
        let Some(opt) = cfg.option(key).filter(|_| cfg.accepts(key, &value)) else { continue };
        if key == "context" {
            // the largest slider value that does not exceed the target (nor the limit)
            let stops = opt.slider_stops();
            let pick = stops
                .iter()
                .copied()
                .filter(|s| *s <= ctx_target)
                .max()
                .or_else(|| stops.first().copied());
            if let Some(v) = pick {
                out.insert(key.to_string(), v.to_string());
            }
        } else if opt.choices.iter().any(|c| c.value == value) {
            out.insert(key.to_string(), value);
        }
    }
    out
}

/// Memory options to go with `values` (context, KV format…), calculated rather than measured; "" = Basalt's default.
/// Measured on an 8 GB card with 32 GB of RAM: streaming a conversation that fits costs 20-35 % of the speed, the
/// n-gram table in RAM 80 % if it pushes experts to the SSD, and the VRAM reserve makes no difference.
pub fn memory_options(cfg: &Config, values: &BTreeMap<String, String>, pack: Option<&Pack>, machine: Option<&Machine>) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = ["kv_resident", "vram_reserve", "ram_reserve", "resident_budget"]
        .iter()
        .filter(|k| cfg.option(k).is_some())
        .map(|k| (k.to_string(), String::new()))
        .collect();
    if cfg.option("ple_io").is_some() && cfg.accepts("ple_io", "direct") {
        out.insert("ple_io".into(), "direct".into());
    }
    let (Some(pack), Some(machine)) = (pack, machine) else { return out };
    let estimate = |changes: &BTreeMap<String, String>| {
        let mut c = cfg.clone();
        for o in c.options.iter_mut() {
            if let Some(v) = changes.get(&o.key).or_else(|| values.get(&o.key)) {
                o.value = v.clone();
            }
        }
        memory::estimate(pack, &c.build_args(None).0, machine, cfg.memory.get(&pack.name))
    };
    // only a context that does not fit in the VRAM is worth keeping partly in RAM
    let can_stream = out.contains_key("kv_resident") && cfg.accepts("kv_resident", "x");
    if can_stream && estimate(&out).context_fits.is_some() {
        out.insert("kv_resident".into(), KV_IN_VRAM.to_string());
    }
    // the table in RAM only if every expert still fits, with room to spare
    if pack.table > 0.0 && out.contains_key("ple_io") {
        let mut with_table = out.clone();
        with_table.insert("ple_io".into(), "ram".into());
        let u = estimate(&with_table);
        if u.experts_ssd <= 0.0 && !u.tight && u.ram.free() > 6.0 {
            out = with_table;
        }
    }
    out
}

/// The largest value of the slider that fits, if the context that is set does not: Basalt would not start with it.
pub fn context_that_fits(cfg: &Config, pack: &Pack, machine: &Machine) -> Option<String> {
    let tokens = memory::estimate(pack, &cfg.build_args(None).0, machine, cfg.memory.get(&pack.name)).context_fits?;
    let fits = cfg.option("context")?.slider_stops().into_iter().filter(|s| *s <= tokens).max()?;
    Some(fits.to_string())
}

/// Sets what Auto would choose for the configured model and, if nothing fixed it, the limit of its context. `only`: the
/// options it may change (all of them if empty).
pub fn apply(cfg: &mut Config, pack: Option<&Pack>, machine: Option<&Machine>, hw: &Hw, only: &[&str]) {
    let may = |key: &str| only.is_empty() || only.contains(&key);
    // the limit of the slider depends on the format of the conversation, and what Auto chooses, on the limit
    for _ in 0..2 {
        if let Some(limit) = context_limit(cfg, pack, machine) {
            cfg.options.iter_mut().filter(|o| o.key == "context" && !o.fixed_limit).for_each(|o| o.limit = limit.to_string());
        }
        let mut values = estimate(cfg, hw);
        values.extend(memory_options(cfg, &values, pack, machine));
        values.into_iter().filter(|(key, _)| may(key)).for_each(|(key, value)| cfg.set(&key, value));
    }
    // Basalt does not start with a context that does not fit
    if let Some(context) = pack.zip(machine).and_then(|(p, m)| context_that_fits(cfg, p, m)) {
        cfg.set("context", context);
    }
}

/// Changes the model and leaves the settings ready to start with it: the last ones it had or, the first time, what Auto
/// would choose. Those of the computer (memory reserves, network…) stay as they are.
pub fn use_model(cfg: &mut Config, path: &str, pack: Option<&Pack>, snap: &crate::controller::Snapshot) {
    let new = crate::setup::is_new(cfg, &crate::config::file_name(path));
    cfg.use_model(path);
    let machine = memory::idle_machine(snap);
    let hw = snap.hw.as_ref().filter(|hw| new && hw.vram_mib.is_some());
    // (about an unknown one there is nothing to recommend)
    if let Some(hw) = hw.filter(|_| cfg.family().is_some()) {
        let shared = cfg.context_shared;
        let only: Vec<&str> = crate::config::PER_MODEL.iter().copied().filter(|k| !(shared && *k == "context")).collect();
        apply(cfg, pack, machine.as_ref(), hw, &only);
    } else if let Some(context) = pack.zip(machine.as_ref()).and_then(|(p, m)| context_that_fits(cfg, p, m)) {
        cfg.set("context", context);
    }
}

/// Highest context worth offering: the largest value of the slider that the model admits and, with the other settings,
/// fits in the VRAM of the computer when nothing else uses it.
pub fn context_limit(cfg: &Config, pack: Option<&Pack>, machine: Option<&Machine>) -> Option<u64> {
    /// Error of the estimate: one that is this close counts as fitting.
    const CLOSE: f64 = 1.1;
    let option = cfg.option("context")?;
    let max = cfg.family().map_or(u64::MAX, |f| f.max_context);
    let stops: Vec<u64> = option.all_stops().into_iter().filter(|s| *s <= max).collect();
    let fits = |tokens: u64| {
        let Some((pack, machine)) = pack.zip(machine) else { return true };
        let free = Machine { vram_free: machine.vram_free.max(machine.vram_total - VRAM_OTHERS), ..*machine };
        let mut c = cfg.clone();
        c.options.iter_mut().filter(|o| o.key == "context").for_each(|o| o.value = tokens.to_string());
        let u = memory::estimate(pack, &c.build_args(None).0, &free, cfg.memory.get(&pack.name));
        u.context_fits.is_none_or(|n| n as f64 * CLOSE >= tokens as f64)
    };
    // a slider needs some room, even if what fits is less
    let floor = stops.get(1).or(stops.first()).copied()?;
    Some(stops.into_iter().filter(|s| *s <= floor || fits(*s)).max().unwrap_or(floor))
}

/// GiB of VRAM the system usually has taken.
const VRAM_OTHERS: f64 = 0.3;

/// Tokens of the conversation kept in VRAM when all of it does not fit.
const KV_IN_VRAM: u64 = 32_768;

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        let mut c = Config::default();
        c.options
            .iter_mut()
            .find(|o| o.key == "context")
            .unwrap()
            .limit = "1048576".into();
        c
    }

    #[test]
    fn small_gpu() {
        let r = estimate(
            &cfg(),
            &Hw {
                vram_mib: Some(8151),
                ram_mib: Some(32_000),
                ..Default::default()
            },
        );
        assert_eq!(r["kv"], "nvfp4");
        assert_eq!(r["drafter"], "mtp");
        assert_eq!(r["context"], "131072");
        assert_eq!(r["vision"], "dynamic");
    }

    #[test]
    fn a_model_starts_with_its_own_settings() {
        use crate::memory::tests::{machine, qwen4};
        let hw = Hw { vram_mib: Some(8151), ram_mib: Some(32_400), ..Default::default() };
        let snap = crate::controller::Snapshot { machine: Some(machine(19.0)), hw: Some(hw), ..Default::default() };
        let value = |c: &Config, key: &str| c.option(key).unwrap().value.clone();
        let (gemma, qwen) = ("Gemma-4-26B-A4B-it-NVFP4-F8.basalt", "Qwen4-35B-A3B-NVFP4.basalt");
        let mut c = cfg();
        c.model = gemma.into();
        c.set("vram_reserve", "1024".into());
        c.set("vision", "off".into());
        // the first time, the recommended ones; not those of the computer
        use_model(&mut c, qwen, Some(&qwen4()), &snap);
        assert_eq!((value(&c, "kv"), value(&c, "drafter"), value(&c, "vision")), ("nvfp4".into(), "mtp".into(), "dynamic".into()));
        assert_eq!((value(&c, "context"), value(&c, "vram_reserve")), ("131072".into(), "1024".into()));
        // later, the last ones it had
        c.set("kv", "int8".into());
        c.set("context", "65536".into());
        use_model(&mut c, gemma, None, &snap);
        assert_eq!(value(&c, "vision"), "off");
        use_model(&mut c, qwen, Some(&qwen4()), &snap);
        assert_eq!((value(&c, "kv"), value(&c, "context")), ("int8".into(), "65536".into()));
        // an unknown one keeps what is sure to work
        use_model(&mut c, "New.basalt", None, &snap);
        assert_eq!((value(&c, "kv"), value(&c, "drafter")), ("".into(), "".into()));
        // one context for all the models
        let mut c = cfg();
        (c.model, c.context_shared) = (gemma.into(), true);
        c.set("context", "65536".into());
        c.remember_context();
        use_model(&mut c, qwen, Some(&qwen4()), &snap);
        assert_eq!((value(&c, "context"), value(&c, "kv")), ("65536".into(), "nvfp4".into()));
    }

    #[test]
    fn memory_options_follow_the_machine() {
        use crate::memory::tests::{machine, qwen4};
        let values = |context: &str| -> BTreeMap<String, String> {
            [("context", context), ("kv", "int8"), ("drafter", "mtp")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
        };
        let mut c = cfg();
        c.options.iter_mut().find(|o| o.key == "kv_resident").unwrap().value = "20480".into();
        // what the user had is replaced: the conversation fits, so all of it goes to the VRAM
        let r = memory_options(&c, &values("131072"), Some(&qwen4()), Some(&machine(19.0)));
        assert_eq!((r["kv_resident"].as_str(), r["ple_io"].as_str(), r["vram_reserve"].as_str()), ("", "direct", ""));
        let r = memory_options(&c, &values("524288"), Some(&qwen4()), Some(&machine(19.0)));
        assert_eq!(r["kv_resident"], "32768");
        // plenty of RAM
        let pc = Machine { ram_total: 128.0, ram_free: 100.0, ..machine(19.0) };
        assert_eq!(memory_options(&c, &values("131072"), Some(&qwen4()), Some(&pc))["ple_io"], "ram");
        // applied, they leave a command line without empty or made-up values
        let mut applied = c.clone();
        for o in applied.options.iter_mut() {
            if let Some(v) = memory_options(&c, &values("524288"), Some(&qwen4()), Some(&machine(19.0))).get(&o.key) {
                o.value = v.clone();
            }
        }
        let args = applied.build_args(None).0;
        assert!(!args.iter().any(|a| a.is_empty() || a == "auto" || a == "all"), "{args:?}");
        // nothing known about the model or the machine
        assert_eq!(memory_options(&c, &values("131072"), None, None)["kv_resident"], "");
    }

    /// Auto never proposes what the model refuses.
    #[test]
    fn only_what_the_model_accepts() {
        let small = Hw { vram_mib: Some(8151), ..Default::default() };
        let mut c = cfg();
        c.use_model("Gemma-4-26B-A4B-it-NVFP4-F8.basalt");
        let r = estimate(&c, &small);
        assert_eq!((r["kv"].as_str(), r.get("drafter"), r["vision"].as_str()), ("fp8", None, "dynamic"));
        let memory = memory_options(&c, &r, None, None);
        assert!(!memory.contains_key("ple_io") && memory["kv_resident"].is_empty());
        let big = Hw { vram_mib: Some(32_607), ..Default::default() };
        assert_eq!(estimate(&c, &big)["context"], "262144");
        c.use_model("ERNIE-5.5-Flash-Preview-MXFP4.basalt");
        assert!(!estimate(&c, &small).contains_key("vision"));
    }

    #[test]
    fn the_limit_follows_the_model() {
        use crate::memory::tests::{machine, qwen4};
        let mut c = cfg();
        c.model = "Qwen4-35B-A3B-NVFP4.basalt".into();
        let set = |c: &mut Config, key: &str, v: &str| c.options.iter_mut().find(|o| o.key == key).unwrap().value = v.into();
        set(&mut c, "drafter", "mtp");
        let (pack, here) = (qwen4(), machine(19.0));
        let limit = |c: &Config| context_limit(c, Some(&pack), Some(&here));
        set(&mut c, "kv", "fp16");
        let fp16 = limit(&c).unwrap();
        set(&mut c, "kv", "nvfp4");
        assert!(fp16 < limit(&c).unwrap(), "a smaller cache allows a longer context");
        // part of it in RAM: whatever the model admits
        set(&mut c, "kv_resident", "32768");
        assert_eq!(limit(&c), Some(1_048_576));
        // nothing known about the computer or the file: what the model admits
        c.use_model("Gemma-4-26B-A4B-it-NVFP4-F8.basalt");
        assert_eq!(context_limit(&c, None, None), Some(262_144));
        c.use_model("unknown.basalt");
        assert_eq!(context_limit(&c, None, None), Some(1_048_576));
    }

    #[test]
    fn a_context_that_fits() {
        use crate::memory::tests::{machine, qwen4};
        let mut c = cfg();
        c.model = "Qwen4-35B-A3B-NVFP4.basalt".into();
        c.options.iter_mut().find(|o| o.key == "context").unwrap().value = "524288".into();
        assert_eq!(context_that_fits(&c, &qwen4(), &machine(19.0)).as_deref(), Some("131072"));
        c.options.iter_mut().find(|o| o.key == "context").unwrap().value = "131072".into();
        assert_eq!(context_that_fits(&c, &qwen4(), &machine(19.0)), None);
    }

    #[test]
    fn big_gpu_and_limit() {
        let mut c = cfg();
        let r = estimate(
            &c,
            &Hw {
                vram_mib: Some(32_607),
                ..Default::default()
            },
        );
        assert_eq!(r["kv"], "int8");
        assert_eq!(r["drafter"], "dflash2");
        assert_eq!(r["context"], "1048576");
        c.options
            .iter_mut()
            .find(|o| o.key == "context")
            .unwrap()
            .limit = "262144".into();
        assert_eq!(
            estimate(
                &c,
                &Hw {
                    vram_mib: Some(32_607),
                    ..Default::default()
                }
            )["context"],
            "262144"
        );
    }

    #[test]
    fn only_existing_choices() {
        let mut c = cfg();
        c.options
            .iter_mut()
            .find(|o| o.key == "kv")
            .unwrap()
            .choices
            .retain(|ch| ch.value != "nvfp4");
        let r = estimate(
            &c,
            &Hw {
                vram_mib: Some(8000),
                ..Default::default()
            },
        );
        assert!(!r.contains_key("kv"));
        // no GPU detected: a cautious estimate, without failing
        let r = estimate(&c, &Hw::default());
        assert_eq!(r["drafter"], "mtp");
    }
}
