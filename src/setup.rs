//! First installation, from an empty folder to a Basalt that answers: what the computer needs, which model to propose and the
//! settings it starts with. The window (ui/setup.rs) puts it together with versions.rs and catalog.rs, which do the work.

use crate::catalog::{self, Fit, Local, Model};
use crate::config::Config;
use crate::controller::Snapshot;
use crate::memory::{self, Pack, Usage};
use crate::platform;
use crate::recommend;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

// ------------------------------------------------------------------------------------------------ the computer

/// What Basalt's documentation asks for (docs/platforms.md, 0.7.3).
const COMPUTE: (u32, u32) = (12, 0);
pub const DRIVER: u32 = 580;
/// Ada Lovelace (RTX 40): Basalt does not run there, but an unofficial version of it does.
const ADA: (u32, u32) = (8, 9);
const WINDOWS_BUILD: u32 = 18_362;
/// First build of Windows 11.
const WINDOWS_11: u32 = 22_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Gpu {
    pub name: String,
    pub compute: (u32, u32),
    pub driver: String,
    pub vram_mib: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Computer {
    /// The one Basalt would use: the first Blackwell or, without any, the first one.
    pub gpu: Option<Gpu>,
    pub windows: Option<u32>,
    pub avx2: bool,
    pub ram_mib: Option<u64>,
    /// Memory Windows can promise: (limit, available), in MiB.
    pub commit_mib: Option<(u64, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Gpu,
    Driver,
    System,
    Cpu,
    Ram,
}

/// Something the computer has, and the text (i18n) that says why it is not enough.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub item: Item,
    pub value: String,
    pub problem: Option<&'static str>,
}

/// "NVIDIA GeForce RTX 5070, 12.0, 621.47, 8151" -> the cards.
fn parse_gpus(text: &str) -> Vec<Gpu> {
    let line = |l: &str| {
        let mut parts = l.rsplitn(4, ',').map(str::trim);
        let (vram, driver, compute, name) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        let (major, minor) = compute.split_once('.')?;
        Some(Gpu {
            name: name.into(),
            compute: (major.parse().ok()?, minor.parse().ok()?),
            driver: driver.into(),
            vram_mib: vram.parse().ok()?,
        })
    };
    text.lines().filter_map(line).collect()
}

pub fn look() -> Computer {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args(["--query-gpu=name,compute_cap,driver_version,memory.total", "--format=csv,noheader,nounits"]);
    platform::no_window(&mut cmd);
    let gpus = parse_gpus(&crate::probe::run_capture(cmd, Duration::from_secs(20)).unwrap_or_default());
    #[cfg(target_arch = "x86_64")]
    let avx2 = std::arch::is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    let avx2 = false;
    #[allow(unused_mut)]
    let mut pc = Computer {
        gpu: gpus.iter().find(|g| g.compute == COMPUTE).or(gpus.first()).cloned(),
        windows: platform::system_build(),
        avx2,
        ram_mib: platform::ram_mib().map(|r| r.0),
        commit_mib: platform::commit_mib(),
    };
    #[cfg(debug_assertions)]
    demo(&mut pc);
    pc
}

/// Debug builds: `MAGMA_SETUP_DEMO=nogpu|oldgpu|adagpu|olddriver|oldwindows|noavx2|lowcommit` (several, with commas).
#[cfg(debug_assertions)]
fn demo(pc: &mut Computer) {
    for what in std::env::var("MAGMA_SETUP_DEMO").unwrap_or_default().split(',') {
        match (what, pc.gpu.as_mut()) {
            ("nogpu", _) => pc.gpu = None,
            ("oldgpu", Some(g)) => (g.name, g.compute) = ("NVIDIA GeForce RTX 3060".into(), (8, 6)),
            ("adagpu", Some(g)) => (g.name, g.compute) = ("NVIDIA GeForce RTX 4080".into(), ADA),
            ("olddriver", Some(g)) => g.driver = "566.14".into(),
            ("oldwindows", _) => pc.windows = Some(17_763),
            ("noavx2", _) => pc.avx2 = false,
            ("lowcommit", _) => pc.commit_mib = Some((37_000, 16_000)),
            _ => {}
        }
    }
}

impl Computer {
    pub fn checks(&self) -> Vec<Check> {
        let check = |item, value: String, problem: Option<&'static str>| Check { item, value, problem };
        let mut out = vec![];
        match &self.gpu {
            None => out.push(check(Item::Gpu, String::new(), Some("setup_no_gpu"))),
            Some(g) => {
                let bad = match g.compute {
                    COMPUTE => None,
                    ADA => Some("setup_ada_gpu"),
                    _ => Some("setup_old_gpu"),
                };
                out.push(check(Item::Gpu, format!("{}  ·  {:.0} GB", g.name, g.vram_mib as f64 / 1024.0), bad));
                let branch = g.driver.split('.').next().and_then(|d| d.parse::<u32>().ok());
                out.push(check(Item::Driver, g.driver.clone(), branch.is_none_or(|b| b < DRIVER).then_some("setup_old_driver")));
            }
        }
        if let Some(b) = self.windows {
            let name = if b >= WINDOWS_11 { "Windows 11" } else { "Windows 10" };
            out.push(check(Item::System, format!("{name} ({b})"), (b < WINDOWS_BUILD).then_some("setup_old_windows")));
        }
        out.push(check(Item::Cpu, if self.avx2 { "AVX2".into() } else { String::new() }, (!self.avx2).then_some("setup_no_avx2")));
        if let Some(ram) = self.ram_mib {
            out.push(check(Item::Ram, format!("{:.0} GB", ram as f64 / 1024.0), None));
        }
        out
    }

    pub fn can_run(&self) -> bool {
        self.checks().iter().all(|c| c.problem.is_none())
    }

    /// GiB by which what Basalt would take goes over what Windows can promise: the RAM it locks, all the VRAM (the driver
    /// charges it too) and the checkpoints it keeps later. Measured: with 32 GB and the usual page file, it failed.
    pub fn commit_missing(&self, cfg: &Config, u: &Usage) -> Option<f64> {
        let (_, free) = self.commit_mib?;
        let pool = cfg.option("checkpoint_pool").and_then(|o| o.value.trim().parse::<f64>().ok()).unwrap_or(4096.0) / 1024.0;
        let part = |s: &memory::Split| s.fixed + s.experts + s.kv;
        let missing = part(&u.ram) + part(&u.vram) + pool - free as f64 / 1024.0;
        (missing > 0.0).then_some(missing)
    }
}

// ------------------------------------------------------------------------------------------------ folder

/// The configuration seen from the folder of the installation: what is in use now, if it is another one, does not count.
pub fn at(cfg: &Config, home: &Path) -> Config {
    let mut c = cfg.clone();
    c.setup.folder = home.to_string_lossy().to_string();
    if c.basalt_home() != home {
        c.basalt_dir.clear();
        c.executable.clear();
        c.models_dir = home.join("models").to_string_lossy().to_string();
    }
    c
}

/// Makes the folder and writes in it, to know before downloading anything.
pub fn try_folder(home: &Path) -> Result<(), String> {
    if !home.is_absolute() {
        return Err(home.display().to_string());
    }
    let test = home.join(".magma-test");
    std::fs::create_dir_all(home).and_then(|_| std::fs::write(&test, "x")).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(test);
    Ok(())
}

// ------------------------------------------------------------------------------------------------ model and settings

/// A model with the settings it would start with.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub model: Model,
    pub usage: Usage,
    pub fit: Fit,
    pub local: Local,
    /// Bytes missing on the disk.
    pub short: Option<u64>,
}

/// The one Basalt's documentation starts with, and up to which part of its experts on the SSD it is the one proposed.
const FEATURED: &str = "qwen4-35b-a3b-nvfp4";
const FEATURED_ON_SSD: f64 = 0.2;

/// The models that run here, the best one first: the featured one, then the ones of Basalt's author that fit whole, then the
/// rest; among them, the ones that read less from the SSD and have less to calculate for each word. `free`: bytes of the disk for models.
pub fn candidates(cfg: &Config, models: &[Model], snap: &Snapshot, free: Option<u64>) -> Vec<Candidate> {
    let Some(machine) = memory::idle_machine(snap) else { return vec![] };
    let dir = cfg.models_dir();
    let mut out: Vec<Candidate> = models
        .iter()
        .filter_map(|m| {
            let pack = m.pack.as_ref()?;
            let c = settings_for(cfg, &dir.join(&m.file), Some(pack), snap);
            let usage = memory::estimate(pack, &c.build_args(None).0, &machine, cfg.memory.get(&pack.name));
            let (fit, local) = (catalog::fit(&usage), m.local(&dir));
            let short = catalog::space_missing(m.size, local, free).filter(|_| local != Local::Ready);
            (fit != Fit::No).then(|| Candidate { model: m.clone(), usage, fit, local, short })
        })
        .collect();
    let rank = |c: &Candidate| {
        let featured = !c.model.community
            && c.model.file.to_lowercase().starts_with(FEATURED)
            && c.usage.experts_ssd <= c.usage.experts_total * FEATURED_ON_SSD;
        let group = match (c.model.community, c.fit) {
            _ if featured => 0,
            (false, Fit::Fits) => 1,
            (false, _) => 2,
            _ => 3,
        };
        let active = crate::family::params(&c.model.file).map_or(u64::MAX, |p| (p.active * 10.0) as u64);
        let on_ssd = if featured { 0 } else { (c.usage.experts_ssd * 10.0 / c.usage.experts_total.max(0.1)) as u64 };
        (c.short.is_some(), group, on_ssd, active, std::cmp::Reverse(c.model.size))
    };
    out.sort_by_key(rank);
    out
}

/// The configuration to use a model for the first time: what Auto would choose, its own profile of experts and the logs
/// beside the versions of Basalt, not inside one.
pub fn settings_for(cfg: &Config, model: &Path, pack: Option<&Pack>, snap: &Snapshot) -> Config {
    let mut c = cfg.clone();
    let home = c.basalt_home();
    c.use_model(&model.to_string_lossy());
    if c.log_dir.trim().is_empty() {
        c.log_dir = home.join("logs").to_string_lossy().to_string();
    }
    let no_profile = c.option("profile_save").is_some_and(|o| o.value.trim().is_empty());
    if no_profile && c.family().is_some_and(|f| f.accepts("profile_save", "x")) {
        let file = Path::new(&crate::config::file_name(&c.model)).with_extension("prof");
        c.set("profile_save", home.join(file).to_string_lossy().to_string());
    }
    let (machine, hw) = (memory::idle_machine(snap), snap.hw.clone().unwrap_or_default());
    // the limit of the slider depends on the format of the conversation, and what Auto chooses, on the limit
    for _ in 0..2 {
        if let Some(limit) = recommend::context_limit(&c, pack, machine.as_ref()) {
            c.options.iter_mut().filter(|o| o.key == "context" && !o.fixed_limit).for_each(|o| o.limit = limit.to_string());
        }
        let mut values = recommend::estimate(&c, &hw);
        values.extend(recommend::memory_options(&c, &values, pack, machine.as_ref()));
        values.into_iter().for_each(|(key, value)| c.set(&key, value));
    }
    if let Some((pack, machine)) = pack.zip(machine) {
        if let Some(context) = recommend::context_that_fits(&c, pack, &machine) {
            c.set("context", context);
        }
    }
    c.tidy();
    c
}

/// Was this model used before here? Then its settings are the user's, and stay as they are.
pub fn is_new(cfg: &Config, file: &str) -> bool {
    crate::config::file_name(&cfg.model) != file && !cfg.models.contains_key(file)
}

/// The port of the configuration or, if something else has it, the next free one.
pub fn free_port(cfg: &Config) -> u16 {
    let first = cfg.port();
    (first..first.saturating_add(50)).find(|p| platform::listener_pid(*p).is_none()).unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::tests::{machine, qwen4};
    use crate::memory::Machine;
    use std::path::PathBuf;

    fn pc() -> Computer {
        Computer {
            gpu: parse_gpus("NVIDIA GeForce RTX 5070 Laptop GPU, 12.0, 621.47, 8151\r\n").pop(),
            windows: Some(26_300),
            avx2: true,
            ram_mib: Some(32_397),
            commit_mib: Some((48_000, 35_000)),
        }
    }

    #[test]
    fn what_the_computer_needs() {
        let good = pc();
        assert!(good.can_run() && good.checks().len() == 5);
        assert_eq!(good.checks()[0].value, "NVIDIA GeForce RTX 5070 Laptop GPU  ·  8 GB");
        let problems = |change: &dyn Fn(&mut Computer)| {
            let mut c = pc();
            change(&mut c);
            assert_eq!(c.can_run(), c.checks().iter().all(|c| c.problem.is_none()));
            c.checks().into_iter().filter_map(|c| c.problem).collect::<Vec<_>>()
        };
        assert_eq!(problems(&|c| c.gpu = None), ["setup_no_gpu"]);
        assert_eq!(problems(&|c| c.gpu.as_mut().unwrap().compute = (8, 6)), ["setup_old_gpu"]);
        assert_eq!(problems(&|c| c.gpu.as_mut().unwrap().compute = (8, 9)), ["setup_ada_gpu"]);
        assert_eq!(problems(&|c| c.gpu.as_mut().unwrap().driver = "579.99".into()), ["setup_old_driver"]);
        assert_eq!(problems(&|c| c.gpu.as_mut().unwrap().driver = "580.10".into()), [""; 0]);
        assert_eq!(problems(&|c| c.windows = Some(17_763)), ["setup_old_windows"]);
        assert_eq!(problems(&|c| c.avx2 = false), ["setup_no_avx2"]);
        // messages instead of cards
        assert!(parse_gpus("NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver.\n").is_empty());
        assert!(parse_gpus("GeForce GT 710, [N/A], 391.35, 2048").is_empty());
    }

    fn snap(m: Machine) -> Snapshot {
        let hw = recommend::Hw { vram_mib: Some((m.vram_total * 1024.0) as u64), ..Default::default() };
        Snapshot { machine: Some(m), hw: Some(hw), ..Default::default() }
    }

    fn models() -> Vec<Model> {
        let pack = |name: &str, weights: f64, experts: f64, mtp: f64| {
            let name = format!("{name}.basalt");
            catalog::tests::model(&name, Some(Pack { name: name.clone(), weights, experts, mtp, ..Default::default() }))
        };
        let mut community = pack("Qwen4-35B-A3B-STQ-2.500bpw-8GB", 2.25, 9.52, 0.25);
        community.community = true;
        vec![
            community,
            pack("Qwen3.6-35B-A3B-NVFP4", 2.9, 16.88, 0.42),
            pack("Gemma-4-26B-A4B-it-NVFP4-F8", 4.05, 11.96, 0.0),
            pack("Qwen3.8-FN-Q8_0", 2.0, 119.5, 0.8),
            catalog::tests::model("Qwen4-35B-A3B-NVFP4.basalt", Some(qwen4())),
            catalog::tests::model("New.basalt", None),
        ]
    }

    #[test]
    fn the_model_to_propose() {
        let cfg = Config { setup: crate::config::SetupCfg { folder: "D:/none".into(), ..Default::default() }, ..Config::default() };
        let names = |m: Machine, free: Option<u64>| -> Vec<String> {
            candidates(&cfg, &models(), &snap(m), free).iter().map(|c| c.model.name().to_string()).collect()
        };
        assert_eq!(names(machine(20.0), None), ["Qwen4-35B-A3B-NVFP4", "Gemma-4-26B-A4B-it-NVFP4-F8", "Qwen4-35B-A3B-STQ-2.500bpw-8GB"]);
        // a third of it would be read from the SSD
        assert_eq!(names(machine(18.0), None)[0], "Gemma-4-26B-A4B-it-NVFP4-F8");
        // none of them fits whole: the one that depends less on the SSD
        assert_eq!(names(machine(16.0), None)[0], "Gemma-4-26B-A4B-it-NVFP4-F8");
        let big = Machine { vram_total: 32.0, vram_free: 31.0, ram_total: 64.0, ram_free: 50.0 };
        assert_eq!(names(big, None)[..2], ["Qwen4-35B-A3B-NVFP4", "Qwen3.6-35B-A3B-NVFP4"]);
        // (1 GiB is always left free)
        assert!(candidates(&cfg, &models(), &snap(machine(19.0)), Some(5)).iter().all(|c| c.short.is_some()));
        assert!(candidates(&cfg, &models(), &Snapshot::default(), None).is_empty());
    }

    #[test]
    fn the_settings_it_starts_with() {
        let home = PathBuf::from(if cfg!(windows) { "D:\\basalt" } else { "/basalt" });
        let cfg = at(&Config::default(), &home);
        let file = home.join("models").join("Qwen4-35B-A3B-NVFP4.basalt");
        let c = settings_for(&cfg, &file, Some(&qwen4()), &snap(machine(19.0)));
        let value = |c: &Config, key: &str| c.option(key).unwrap().value.clone();
        assert_eq!((value(&c, "kv"), value(&c, "drafter"), value(&c, "context")), ("nvfp4".into(), "mtp".into(), "131072".into()));
        assert_eq!(value(&c, "profile_save"), home.join("Qwen4-35B-A3B-NVFP4.prof").to_string_lossy());
        assert_eq!((c.log_dir(), c.models_dir()), (home.join("logs"), home.join("models")));
        assert_eq!((c.basalt_home(), PathBuf::from(&c.model)), (home.clone(), file));
        // one that takes neither a profile nor those formats
        let c = settings_for(&cfg, Path::new("Gemma-4-26B-A4B-it-NVFP4-F8.basalt"), None, &snap(machine(19.0)));
        assert_eq!((value(&c, "kv"), value(&c, "profile_save")), ("fp8".into(), String::new()));
        assert!(is_new(&cfg, "a.basalt") && !is_new(&c, "Gemma-4-26B-A4B-it-NVFP4-F8.basalt"));
    }

    /// What was in use stays as it is until the new one works.
    #[test]
    fn another_folder() {
        let (a, b) = if cfg!(windows) { ("C:\\a", "D:\\b") } else { ("/a", "/b") };
        let (a, b) = (PathBuf::from(a), PathBuf::from(b));
        let cfg = Config { basalt_dir: a.join("basalt-v0.7.3-windows-x64").to_string_lossy().to_string(), ..Config::default() };
        assert_eq!((at(&cfg, &a).basalt_dir, at(&cfg, &a).models_dir()), (cfg.basalt_dir.clone(), a.join("models")));
        let c = at(&cfg, &b);
        assert_eq!((c.basalt_home(), c.models_dir(), c.basalt_dir.as_str()), (b.clone(), b.join("models"), ""));
    }

    /// The numbers of this computer before and after its page file was made larger (NOTAS.md, 5.4 and 5.7).
    #[test]
    fn memory_windows_can_promise() {
        let cfg = settings_for(&at(&Config::default(), Path::new("x")), Path::new("Qwen4-35B-A3B-NVFP4.basalt"), Some(&qwen4()), &snap(machine(19.0)));
        let u = memory::estimate(&qwen4(), &cfg.build_args(None).0, &machine(19.0), None);
        let with = |limit: u64| Computer { commit_mib: Some((limit, limit - 12_000)), ..pc() }.commit_missing(&cfg, &u);
        assert!(with(37_300).is_some(), "it failed there");
        assert_eq!(with(48_780), None);
        assert_eq!(Computer::default().commit_missing(&cfg, &u), None);
    }
}
