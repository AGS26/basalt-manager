//! Console mode: `Magma.exe start | stop | status | args | test`. Uses the same core as the window.

use crate::api;
use crate::config;
use crate::i18n::{t, Lang};
use crate::launcher;
use crate::probe;
use std::io::Write;
use std::time::{Duration, Instant};

pub fn is_cli(arg: Option<&str>) -> bool {
    matches!(
        arg,
        Some(
            "start" | "stop" | "status" | "args" | "test" | "help" | "--help" | "-h" | "--version"
        )
    )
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
            let h = api::health(&cfg);
            let word = match (h.reachable, h.loaded, h.loading) {
                (false, _, _) => t(lang, "stopped"),
                (true, Some(true), _) => t(lang, "running"),
                (true, _, Some(true)) => t(lang, "starting"),
                (true, Some(false), _) => t(lang, "idle"),
                _ => t(lang, "running"),
            };
            out(&format!("Basalt: {word}"));
            if h.reachable {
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
            if h.reachable {
                0
            } else {
                3
            }
        }
        Some("start") => {
            let p = probe::run(&cfg);
            if let Some(v) = &p.version {
                out(&format!("Basalt {v}  ({})", cfg.basalt_dir));
            }
            let started = match launcher::start(&cfg, &p, lang) {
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
            let mut child = started.child;
            let t0 = Instant::now();
            let mut last = String::new();
            while t0.elapsed() < Duration::from_secs(600) {
                std::thread::sleep(Duration::from_secs(2));
                if let Ok(Some(_)) = child.try_wait() {
                    out(&format!(
                        "{}: {}",
                        t(lang, "exited"),
                        launcher::last_line(&started.log).unwrap_or_default()
                    ));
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
            let (args, skipped, unknown) = cfg.build_args(p.flags.as_ref());
            out(&format!("command:    {}", args.join(" ")));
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
            if !api::health(&cfg).reachable {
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
            for (v, dir) in &p.newer {
                out(&format!(
                    "{}: {v} in {}",
                    t(lang, "newer_found"),
                    dir.display()
                ));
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
                    c.auto = Some(rec);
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
        _ => {
            out("Magma - usage:");
            out("  Magma.exe                     opens the window");
            out("  Magma.exe start               starts Basalt and waits until the model is loaded");
            out("  Magma.exe stop                unloads the model and stops Basalt");
            out("  Magma.exe status              shows whether Basalt is up");
            out("  Magma.exe args                dry run: what is detected and the command line that would be used");
            out("  Magma.exe test                runs the performance test and saves Auto's recommendation");
            out("  Magma.exe --settings [tab]    opens the window on Settings (advanced | install | about)");
            out("  Magma.exe --results           opens the window with the results of the last test");
            out("  Magma.exe --models            opens the window with the models to download");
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
