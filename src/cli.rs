//! Console mode: `Magma.exe start | stop | status | args | test | versions | install | use`. Uses the same core as the window.

use crate::api;
use crate::config;
use crate::i18n::{t, Lang};
use crate::launcher;
use crate::probe;
use crate::versions;
use std::io::Write;
use std::time::{Duration, Instant};

pub fn is_cli(arg: Option<&str>) -> bool {
    matches!(
        arg,
        Some(
            "start" | "stop" | "status" | "args" | "test" | "versions" | "install" | "use" | "help" | "--help" | "-h" | "--version"
        )
    )
}

fn status(h: &api::Health, verified: bool) -> (i32, &'static str) {
    match (h.reachable, verified, h.loaded, h.loading) {
        (false, ..) => (3, "stopped"),
        (_, false, ..) => (4, "unverified"),
        (_, _, Some(true), _) => (0, "running"),
        (_, _, _, Some(true)) => (0, "starting"),
        _ if h.starting => (0, "starting"),
        (_, _, Some(false), _) => (0, "idle"),
        _ => (0, "state_unknown"),
    }
}

#[test]
fn status_requires_a_verified_responder() {
    let mut h = api::Health::default();
    assert_eq!(status(&h, false), (3, "stopped"));
    h.reachable = true;
    assert_eq!(status(&h, true), (0, "state_unknown"));
    h.loaded = Some(true);
    assert_eq!(status(&h, false), (4, "unverified"));
    assert_eq!(status(&h, true), (0, "running"));
}

fn out(s: &str) {
    let mut o = std::io::stdout();
    let _ = writeln!(o, "{s}");
    let _ = o.flush();
}

pub fn run(args: &[String]) -> i32 {
    // the updater asks the new version this before installing it: the settings must not be touched yet (finding their path
    // copies those of the old name)
    if args.first().is_some_and(|a| a == "--version") {
        out(&format!("Magma {}", env!("CARGO_PKG_VERSION")));
        return 0;
    }
    let path = config::config_path();
    let cfg = match config::load(&path) {
        Ok(c) => c,
        Err(e) => {
            out(&format!("error: {e}"));
            return 2;
        }
    };
    let lang = Lang::from_pref(&cfg.ui.language);
    match args.first().map(String::as_str) {
        Some("status") => {
            let pin = launcher::pin_listener(&cfg);
            let h = api::health(&cfg);
            let (code, state) = status(&h, pin.is_some_and(|p| p.current()));
            let word = t(lang, state);
            out(&format!("Basalt: {word}"));
            if code == 0 {
                out(&format!(
                    "  {}   API: {}/v1",
                    cfg.base_url(),
                    cfg.base_url()
                ));
                if let Some(m) = h.model {
                    out(&format!(
                        "  model: {m}   max_context: {}",
                        h.max_context.map_or("—".into(), |c| c.to_string())
                    ));
                }
            }
            code
        }
        Some("start") => {
            let p = probe::run(&cfg);
            if let Some(v) = &p.version {
                out(&format!("Basalt {v}  ({})", cfg.basalt_dir));
            }
            let mut started = match launcher::start(&cfg, &p, lang) {
                Ok(s) => s,
                Err(e) => {
                    out(&e);
                    return 1;
                }
            };
            if !started.skipped.is_empty() {
                out(&format!(
                    "{}: {}",
                    t(lang, "skipped"),
                    started.skipped.join(", ")
                ));
            }
            out(&format!("log: {}", started.log.display()));
            let t0 = Instant::now();
            let mut last = String::new();
            while t0.elapsed() < Duration::from_secs(600) {
                std::thread::sleep(Duration::from_secs(2));
                if let Ok(Some(_)) = started.child.try_wait() {
                    out(&launcher::why_it_ended(started.last_error(&cfg).as_deref(), lang));
                    return 1;
                }
                let h = api::health(&cfg);
                if h.reachable && h.loaded == Some(true) {
                    out(&format!(
                        "{} ({} s): {}/   API: {}/v1",
                        t(lang, "ready"),
                        t0.elapsed().as_secs(),
                        cfg.base_url(),
                        cfg.base_url()
                    ));
                    return 0;
                }
                let line = match h.percent {
                    Some(p) => format!("{} {p:.0} %", t(lang, "starting")),
                    None => format!("{}…", t(lang, "starting")),
                };
                if line != last {
                    out(&line);
                    last = line;
                }
            }
            out("timeout");
            1
        }
        Some("stop") => {
            let r = launcher::stop(&cfg, None, &|stage| out(t(lang, stage.key())));
            let (err, text) = launcher::stop_summary(&r, lang);
            out(&text);
            if err {
                1
            } else {
                0
            }
        }
        Some("args") => {
            // Diagnostics without starting anything: what is detected and which command line would be used
            let p = probe::run(&cfg);
            out(&format!("config:     {}", path.display()));
            out(&format!(
                "executable: {}",
                p.executable
                    .as_ref()
                    .map_or("—".into(), |e| e.display().to_string())
            ));
            out(&format!(
                "version:    {}  (tested: {})",
                p.version.as_deref().unwrap_or("—"),
                cfg.tested_version
            ));
            out(&format!(
                "flags:      {}",
                p.flags.as_ref().map_or(
                    "could not read --help: nothing is filtered".into(),
                    |f| format!("{} listed", f.len())
                )
            ));
            let (mut args, skipped, unknown) = cfg.build_args(p.flags.as_ref());
            // (with Basalt running, the memory free now says nothing)
            let stopped = !api::health(&cfg).reachable;
            if stopped {
                args = crate::launcher::with_ram_cap(&cfg, args);
            }
            out(&format!("command:    {}", config::diagnostic_command(&args)));
            if !skipped.is_empty() {
                out(&format!("{}: {}", t(lang, "skipped"), skipped.join(", ")));
            }
            if !unknown.is_empty() {
                out(&format!(
                    "{}: {}",
                    t(lang, "unknown_extra"),
                    unknown.join(" ")
                ));
            }
            // estimated memory of that command (only with Basalt stopped: the free memory has to be the real one)
            if stopped {
                let snap = crate::controller::Snapshot {
                    pack: crate::memory::read_pack(std::path::Path::new(cfg.model.trim())),
                    machine: crate::controller::machine(&crate::recommend::detect(), crate::controller::ram_gib()),
                    ..Default::default()
                };
                if let Some(u) = crate::memory::current(&cfg, &args, &snap) {
                    out(&format!(
                        "memory:     VRAM {:.1} GiB fixed + {:.1} experts + {:.1} conversation of {:.1}; \
                         RAM {:.1} fixed + {:.1} experts, {:.1} free of {:.1}; {:.1} GiB of experts on the SSD (estimate{})",
                        u.vram.fixed, u.vram.experts, u.vram.kv, u.vram.total,
                        u.ram.fixed, u.ram.experts, u.ram.free(), u.ram.total, u.experts_ssd,
                        if u.learned { ", corrected with a real start" } else { "" }
                    ));
                }
            }
            for pr in probe::preflight(&cfg, &p, lang) {
                out(&format!("problem:    {pr}"));
            }
            0
        }
        Some("test") => {
            // The same test as the Test button; saves the result as Auto's recommendation.
            let p = probe::run(&cfg);
            let hw = crate::recommend::detect();
            let base = crate::recommend::estimate(&cfg, &hw);
            let pack = crate::memory::read_pack(std::path::Path::new(cfg.model.trim()));
            let machine = crate::controller::machine(&hw, crate::controller::ram_gib());
            let values = crate::controller::test_values(&cfg);
            let memory = crate::recommend::memory_options(&cfg, &values, pack.as_ref(), machine.as_ref());
            out(&format!("hardware: {:?}  ->  estimate: {:?}", hw, base));
            out(&format!("memory options: {memory:?}"));
            out(&format!(
                "combinations: {}",
                crate::autotest::combos(&cfg).len()
            ));
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let last = std::cell::RefCell::new(String::new());
            let r =
                crate::autotest::run(&cfg, &p, lang, &base, &memory, &cancel, &|f: f32, label: String| {
                    if *last.borrow() != label {
                        out(&format!("[{:>3.0} %] {label}", f * 100.0));
                        *last.borrow_mut() = label;
                    }
                });
            match r {
                Ok(rec) => {
                    for row in &rec.results {
                        out(&format!(
                            "  {:?}  {}  {}",
                            row.values,
                            row.tok_s.map_or("—".into(), |x| format!("{x:.1} tok/s")),
                            row.error
                        ));
                    }
                    out(&format!("recommended: {:?}", rec.values));
                    let mut c = cfg.clone();
                    c.record_test(&cfg.model, rec);
                    if let Err(e) = config::save(&path, &c) {
                        out(&format!("could not save: {e}"));
                    }
                    0
                }
                Err(e) => {
                    out(&format!("error: {e}"));
                    1
                }
            }
        }
        Some("versions") => {
            let s = versions::State { installed: versions::installed(&cfg, &[], true), ..Default::default() };
            for i in &s.installed {
                let mark = if i.dir == std::path::Path::new(cfg.basalt_dir.trim()) { "*" } else { " " };
                let note = if i.ready { "" } else { "  (without its Python: Magma.exe install prepares it)" };
                out(&format!("{mark} {:8} {}{note}", versions::label(i.version), i.dir.display()));
            }
            match versions::published() {
                Ok(list) => list.iter().filter(|r| !s.installed.iter().any(|i| i.version == r.version)).for_each(|r| {
                    out(&format!("  {:8} {}  {:.0} MB", versions::label(r.version), r.date, r.size as f64 / 1e6));
                }),
                Err(e) => {
                    out(&format!("error: {e}"));
                    return 1;
                }
            }
            0
        }
        Some("install") => {
            let wanted = args.get(1).and_then(|v| probe::parse_version(v));
            let here = versions::installed(&cfg, &[], true);
            let found = here.iter().find(|i| Some(i.version) == wanted);
            let target = match (found, versions::published()) {
                (Some(i), _) if i.ready => {
                    out(&format!("{} is already in {}", versions::label(i.version), i.dir.display()));
                    return 0;
                }
                (Some(i), _) => versions::Target::Folder(i.version, i.dir.clone()),
                (None, Ok(list)) => match list.into_iter().find(|r| wanted.is_none_or(|w| w == r.version)) {
                    Some(r) => versions::Target::Release(r),
                    None => {
                        out("error: no such version");
                        return 1;
                    }
                },
                (None, Err(e)) => {
                    out(&format!("error: {e}"));
                    return 1;
                }
            };
            let n = versions::needs(&cfg, &target);
            let mb = |n: u64| n / 1_000_000;
            out(&format!("to download: up to {} MB (Basalt {}, Python {}, CUDA {}, Visual C++ {})", mb(n.download()), mb(n.basalt), mb(n.python), mb(n.cuda), mb(n.msvc)));
            let last = std::cell::Cell::new(-1);
            let result = versions::install(&cfg, &target, &std::sync::atomic::AtomicBool::new(false), &|a| {
                let percent = (a.fraction() * 20.0) as i32 * 5;
                if last.replace(percent) != percent {
                    out(&format!("[{percent:>3} %]"));
                }
            });
            match result {
                Ok((dir, _)) => {
                    let version = match &target {
                        versions::Target::Release(r) => r.version,
                        versions::Target::Folder(v, _) => *v,
                    };
                    out(&format!("installed in {}\nto use it: Magma.exe use {}", dir.display(), versions::label(version)));
                    0
                }
                Err(e) => {
                    out(&format!("error: {e:?}"));
                    1
                }
            }
        }
        Some("use") => {
            let wanted = args.get(1).and_then(|v| probe::parse_version(v));
            let found = versions::installed(&cfg, &[], true).into_iter().find(|i| Some(i.version) == wanted);
            let env = versions::Env::of(&cfg);
            let Some((i, runtime)) = found.and_then(|i| env.runtime(&cfg, &i.dir).map(|r| (i, r))) else {
                out("error: that version is not installed (Magma.exe versions)");
                return 1;
            };
            if api::health(&cfg).reachable {
                out("error: stop Basalt first (Magma.exe stop)");
                return 1;
            }
            let mut c = cfg.clone();
            c.use_install(&i.dir, &runtime);
            if let Err(e) = config::save(&path, &c) {
                out(&format!("could not save: {e}"));
                return 1;
            }
            out(&format!("Basalt {}  ({})", versions::label(i.version), c.basalt_dir));
            0
        }
        _ => {
            out("Magma - usage:");
            out("  Magma.exe                     opens the window");
            out("  Magma.exe start               starts Basalt and waits until the model is loaded");
            out("  Magma.exe stop                unloads the model and stops Basalt");
            out(&format!("  Magma.exe status              {}", t(lang, "cli_status")));
            out("  Magma.exe args                dry run: what is detected and the command line that would be used");
            out("  Magma.exe test                runs the performance test and saves Auto's recommendation");
            out("  Magma.exe versions            lists the versions of Basalt: installed (* in use) and published");
            out("  Magma.exe install [X.Y.Z]     installs that version of Basalt, or the latest one, beside the others");
            out("  Magma.exe use X.Y.Z           changes to a version that is installed");
            out("  Magma.exe --settings [tab]    opens the window on Settings (basalt | app | install)");
            out("  Magma.exe --results           opens the window with the results of the last test");
            out("  Magma.exe --models            opens the window with the models to download");
            out("  Magma.exe --setup             opens the window of the first installation");
            out("  Magma.exe --versions          opens the window with the versions of Magma and Basalt");
            out(&format!("  config: {}", path.display()));
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asking for the version leaves the settings of the old name where they are; what was changed until the update is
    /// installed would be lost otherwise.
    #[test]
    fn version_does_not_touch_the_settings() {
        let dir = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
        let (old, new) = (dir.join(config::OLD_CONFIG_FILE), dir.join(config::CONFIG_FILE));
        let _ = std::fs::remove_file(&new);
        std::fs::write(&old, "{}").unwrap();
        assert_eq!(run(&["--version".to_string()]), 0);
        let copied = new.exists();
        let _ = std::fs::remove_file(&old);
        assert!(!copied);
    }
}
