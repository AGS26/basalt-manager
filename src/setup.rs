//! First installation, from an empty folder to a Basalt that answers: what the computer needs, which model to propose and the
//! settings it starts with. The window (ui/setup.rs) puts it together with versions.rs and catalog.rs, which do the work.

use crate::catalog::{self, Fit, Local, Model};
use crate::config::{Config, SetupCfg};
use crate::controller::Snapshot;
use crate::memory::{self, Pack, Usage};
use crate::platform;
use crate::recommend;
use crate::versions;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

// ------------------------------------------------------------------------------------------------ the computer

/// What Basalt's documentation asks for (docs/platforms.md, 0.7.3).
const COMPUTE: (u32, u32) = (12, 0);
pub const DRIVER: u32 = 580;
/// The same on Linux, where NVIDIA gives all its numbers, and the ones with which Basalt repeats a reply without end.
const DRIVER_LINUX: [u32; 3] = [580, 95, 5];
const DRIVER_LOOPS: [[u32; 3]; 2] = [[615, 0, 0], [615, 71, 9]];
/// C library its files for Linux were built with.
const GLIBC: (u32, u32) = (2, 38);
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
    /// Its name, and the version of its C library.
    pub linux: Option<(String, (u32, u32))>,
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
        linux: platform::linux(),
        avx2,
        ram_mib: platform::ram_mib().map(|r| r.0),
        commit_mib: platform::commit_mib(),
    };
    #[cfg(debug_assertions)]
    demo(&mut pc);
    pc
}

/// What is wrong with a driver: "580.95.05" on Linux, "621.47" on Windows.
fn driver_problem(driver: &str, linux: bool) -> Option<&'static str> {
    let mut numbers = driver.trim().split('.').map(|n| n.parse::<u32>().ok());
    let old = if linux { "setup_old_driver_linux" } else { "setup_old_driver" };
    let Some(first) = numbers.next().flatten() else { return Some(old) };
    if !linux {
        return (first < DRIVER).then_some(old);
    }
    let mut next = || numbers.next().flatten().unwrap_or(0);
    let v = [first, next(), next()];
    match v {
        _ if v < DRIVER_LINUX => Some(old),
        _ if DRIVER_LOOPS[0] <= v && v < DRIVER_LOOPS[1] => Some("setup_loop_driver"),
        _ => None,
    }
}

/// Debug builds: `MAGMA_SETUP_DEMO=nogpu|oldgpu|adagpu|olddriver|loopdriver|oldwindows|oldlinux|noavx2|lowcommit` (several, with commas).
#[cfg(debug_assertions)]
fn demo(pc: &mut Computer) {
    for what in std::env::var("MAGMA_SETUP_DEMO").unwrap_or_default().split(',') {
        match (what, pc.gpu.as_mut()) {
            ("nogpu", _) => pc.gpu = None,
            ("oldgpu", Some(g)) => (g.name, g.compute) = ("NVIDIA GeForce RTX 3060".into(), (8, 6)),
            ("adagpu", Some(g)) => (g.name, g.compute) = ("NVIDIA GeForce RTX 4080".into(), ADA),
            ("olddriver", Some(g)) => g.driver = "566.14".into(),
            ("loopdriver", Some(g)) => g.driver = "615.45.02".into(),
            ("oldwindows", _) => pc.windows = Some(17_763),
            ("oldlinux", _) => pc.linux = Some(("Ubuntu 22.04.5 LTS".into(), (2, 35))),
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
                out.push(check(Item::Driver, g.driver.clone(), driver_problem(&g.driver, self.linux.is_some())));
            }
        }
        if let Some(b) = self.windows {
            let name = if b >= WINDOWS_11 { "Windows 11" } else { "Windows 10" };
            out.push(check(Item::System, format!("{name} ({b})"), (b < WINDOWS_BUILD).then_some("setup_old_windows")));
        }
        if let Some((name, libc)) = &self.linux {
            out.push(check(Item::System, format!("{name} (glibc {}.{})", libc.0, libc.1), (*libc < GLIBC).then_some("setup_old_linux")));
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
            // it would start, and stop answering as soon as something else needs memory
            (false, _) if c.usage.ram_short => 3,
            (false, _) => 2,
            _ => 4,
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
    recommend::apply(&mut c, pack, machine.as_ref(), &hw, &[]);
    c.tidy();
    c
}

/// Was this model used before here? Then its settings are the user's, and stay as they are.
pub fn is_new(cfg: &Config, file: &str) -> bool {
    crate::config::file_name(&cfg.model) != file && !cfg.models.contains_key(file)
}

// ------------------------------------------------------------------------------------------------ cancelling

/// Notes what an installation of `file` is about to bring to `home`. `before`: the notes of one that was left half done.
pub fn begin(cfg: &Config, home: &Path, file: &str, local: Local) -> SetupCfg {
    let there = at(cfg, home);
    let folder = home.to_string_lossy().to_string();
    let before = Some(&cfg.setup).filter(|s| s.folder == folder && !s.model.is_empty());
    let mut s = SetupCfg { folder, model: file.into(), ..before.cloned().unwrap_or_default() };
    s.new_basalt |= cfg.basalt_dir.trim().is_empty() && cfg.executable.trim().is_empty() && !versions::any(&there);
    if matches!(local, Local::Missing | Local::Partial(_)) && !s.new_models.iter().any(|m| m == file) {
        s.new_models.push(file.into());
    }
    s
}

/// The files of the models it downloaded: what is left of an unfinished one or, if there is nothing unfinished, the whole.
fn model_files(dir: &Path, names: &[String]) -> Vec<PathBuf> {
    let all: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    names
        .iter()
        .flat_map(|m| {
            let parts: Vec<PathBuf> = all.iter().filter(|p| crate::download::is_part(&name(p), m)).cloned().collect();
            if parts.is_empty() { all.iter().filter(|p| name(p) == *m).cloned().collect() } else { parts }
        })
        .collect()
}

/// Bytes that cancelling would free.
pub fn downloaded(cfg: &Config) -> u64 {
    let there = at(cfg, Path::new(&cfg.setup.folder));
    let models = model_files(&there.models_dir(), &cfg.setup.new_models);
    let models: u64 = models.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum();
    models + if cfg.setup.new_basalt { versions::size_of_all(&there) } else { 0 }
}

/// Deletes what the installation brought, and only that. Returns the configuration without it.
pub fn undo(cfg: &Config) -> Result<Config, String> {
    let home = PathBuf::from(&cfg.setup.folder);
    let there = at(cfg, &home);
    let (models, logs) = (there.models_dir(), there.log_dir());
    if models.is_dir() {
        let mut guards = Vec::new();
        for name in &cfg.setup.new_models {
            if Path::new(name).file_name().is_some_and(|n| n == name.as_str()) {
                guards.push(crate::download::lock(&models.join(name))?);
            }
        }
        for f in model_files(&models, &cfg.setup.new_models) {
            std::fs::remove_file(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        }
    }
    let mut c = cfg.clone();
    if !c.model.trim().is_empty() && !Path::new(c.model.trim()).is_file() && c.setup.new_models.contains(&crate::config::file_name(&c.model)) {
        let file = crate::config::file_name(&c.model);
        c.use_model("");
        c.models.remove(&file); // if it comes back, it is new
    }
    if cfg.setup.new_basalt {
        // nothing of this folder is in use any more
        let inside = |p: &str| !p.trim().is_empty() && Path::new(p.trim()).starts_with(&home);
        for p in [&mut c.basalt_dir, &mut c.executable, &mut c.python, &mut c.log_dir, &mut c.models_dir] {
            if inside(p) {
                p.clear();
            }
        }
        c.env_path_prepend.retain(|p| !inside(p));
        c.options.iter_mut().filter(|o| inside(&o.value)).for_each(|o| o.value.clear());
        versions::delete_all(&at(&c, &home)).map_err(|f| match f {
            versions::Failure::Delete(e) | versions::Failure::Belongings(e) | versions::Failure::Other(e) => e,
            f => format!("{f:?}"),
        })?;
        if logs.starts_with(&home) {
            for e in std::fs::read_dir(&logs).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("basalt-") && name.ends_with(".log") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        // only if they are empty
        for d in [&logs, &models, &home] {
            let _ = std::fs::remove_dir(d);
        }
    }
    c.setup = SetupCfg::default();
    Ok(c)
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

    fn pc() -> Computer {
        Computer {
            gpu: parse_gpus("NVIDIA GeForce RTX 5070 Laptop GPU, 12.0, 621.47, 8151\r\n").pop(),
            windows: Some(26_300),
            linux: None,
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
        let linux = |driver: &str, libc: (u32, u32)| {
            problems(&|c| {
                (c.windows, c.commit_mib, c.linux) = (None, None, Some(("CachyOS".into(), libc)));
                c.gpu.as_mut().unwrap().driver = driver.into();
            })
        };
        let none: [&str; 0] = [];
        for good in ["580.95.05", "610.43.02", "615.71.09", "620.10"] {
            assert_eq!(linux(good, (2, 38)), none, "{good}");
        }
        assert_eq!([linux("580.82.07", (2, 43)), linux("570.10", (2, 43))], [["setup_old_driver_linux"]; 2]);
        assert_eq!([linux("615.36", (2, 43)), linux("615.71.08", (2, 43))], [["setup_loop_driver"]; 2]);
        assert_eq!(linux("620.10", (2, 35)), ["setup_old_linux"]);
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

    /// Cancelling takes away what the installation brought and nothing else of the folder.
    #[test]
    fn cancelling_leaves_the_folder_as_it_was() {
        let home = std::env::temp_dir().join(format!("magma-undo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let write = |p: &str| {
            let p = home.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "12345").unwrap();
        };
        write("models/Other.basalt");
        write("notes.txt");
        let cfg = Config { setup: begin(&Config::default(), &home, "New.basalt", Local::Missing), ..Config::default() };
        assert!(cfg.setup.new_basalt && cfg.setup.new_models == ["New.basalt"]);
        // half way: Basalt is there, the model is not complete
        let exe = if cfg!(windows) { "basalt.exe" } else { "basalt" };
        write(&format!("basalt-v0.7.3-windows-x64/bin/{exe}"));
        versions::Env::of(&cfg).writable().unwrap();
        write("env/cuda/a.dll");
        write("models/New.basalt.abababab.part");
        write("logs/basalt-1.log");
        let dir = home.join("basalt-v0.7.3-windows-x64").to_string_lossy().to_string();
        let mut half = Config { basalt_dir: dir, python: home.join("env/p.exe").to_string_lossy().to_string(), ..cfg.clone() };
        half.log_dir = home.join("logs").to_string_lossy().to_string();
        // going on with it, or with another model, does not forget what was its own
        let again = begin(&half, &home, "Other.basalt", Local::Ready);
        assert!(again.new_basalt && again.new_models == ["New.basalt"] && again.model == "Other.basalt");
        assert_eq!(downloaded(&half), 15);
        let guard = crate::download::lock(&home.join("models/New.basalt")).unwrap();
        assert!(undo(&half).is_err());
        assert_eq!(downloaded(&half), 15);
        drop(guard);
        let after = undo(&half).unwrap();
        assert!(after.basalt_dir.is_empty() && after.python.is_empty() && after.log_dir.is_empty() && after.setup == SetupCfg::default());
        let mut left: Vec<String> = std::fs::read_dir(&home).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        left.sort();
        assert_eq!(left, ["models", "notes.txt"]);
        assert!(home.join("models/Other.basalt").is_file() && !home.join("models/New.basalt.abababab.part").exists());

        // An unrelated environment can appear between choosing the folder and cancelling.
        write("env/tmp/user");
        undo(&cfg).unwrap();
        assert_eq!(std::fs::read(home.join("env/tmp/user")).unwrap(), b"12345");

        // where there was a Basalt, only the model goes
        write(&format!("basalt-v0.7.3-windows-x64/bin/{exe}"));
        write("models/New.basalt");
        let cfg = Config { setup: begin(&Config::default(), &home, "New.basalt", Local::Partial(5)), ..Config::default() };
        assert!(!cfg.setup.new_basalt);
        undo(&cfg).unwrap();
        assert!(home.join("basalt-v0.7.3-windows-x64").is_dir() && !home.join("models/New.basalt").exists());
        let _ = std::fs::remove_dir_all(&home);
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
