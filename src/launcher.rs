//! Starting and stopping Basalt. The command line comes from the JSON (config.rs); flags the installed version does not list
//! are skipped. Basalt's output goes straight to a log file, so Basalt does not depend on the app staying open.

use crate::api::{self, Unload};
use crate::config::Config;
use crate::i18n::{t, Lang};
use crate::platform;
use crate::probe::{self, ProbeResult};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

pub struct Started {
    pub child: Child,
    pub log: PathBuf,
    pub skipped: Vec<String>,
    pub unknown_extra: Vec<String>,
}

fn port_in_use(cfg: &Config) -> bool {
    if platform::listener_pid(cfg.port()).is_some() {
        return true;
    }
    let addr = format!("{}:{}", cfg.host(), cfg.port());
    std::net::ToSocketAddrs::to_socket_addrs(&addr)
        .ok()
        .and_then(|mut a| a.next())
        .map_or(false, |a| {
            std::net::TcpStream::connect_timeout(&a, Duration::from_millis(300)).is_ok()
        })
}

pub fn start(cfg: &Config, probe: &ProbeResult, lang: Lang) -> Result<Started, String> {
    let problems = probe::preflight(cfg, probe, lang);
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    if port_in_use(cfg) {
        return Err(format!("{} ({})", t(lang, "port_busy"), cfg.port()));
    }
    let exe = probe
        .executable
        .clone()
        .ok_or_else(|| t(lang, "pf_no_exe").to_string())?;
    let (args, skipped, unknown_extra) = cfg.build_args(probe.flags.as_ref());

    let dir = cfg.log_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let (file_ts, iso) = platform::local_timestamp();
    let log = dir.join(format!("basalt-{file_ts}.log"));
    let mut f = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let _ = writeln!(
        f,
        "[basalt-manager] {iso}  {} {}",
        exe.display(),
        args.join(" ")
    );
    if !skipped.is_empty() {
        let _ = writeln!(
            f,
            "[basalt-manager] {}: {}",
            t(Lang::En, "skipped"),
            skipped.join(", ")
        );
    }
    let err = f.try_clone().map_err(|e| e.to_string())?;

    let mut cmd = probe::basalt_command(cfg, &exe);
    platform::detach(&mut cmd);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(f))
        .stderr(Stdio::from(err));
    let child = cmd.spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
    Ok(Started {
        child,
        log,
        skipped,
        unknown_extra,
    })
}

/// Folders that count as "Basalt's" when deciding which processes may be closed.
fn owned_dirs(cfg: &Config) -> Vec<PathBuf> {
    let mut v = vec![];
    if !cfg.basalt_dir.trim().is_empty() {
        v.push(PathBuf::from(cfg.basalt_dir.trim()));
    }
    if let Some(dir) = cfg
        .executable()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        v.push(dir);
    }
    v
}

fn owned_top(pid: u32, cfg: &Config, procs: &[platform::ProcInfo]) -> Option<u32> {
    owned_dirs(cfg)
        .iter()
        .find_map(|d| platform::top_owned_ancestor(pid, d, procs))
}

#[derive(Debug, Default)]
pub struct StopReport {
    pub foreign: bool,
    pub was_running: bool,
    pub unloaded: bool,
    pub killed: usize,
    pub still_listening: bool,
}

/// Stops Basalt: clean unload (the engine saves its profile), retries while busy, then closes the process tree.
/// `known_pid`: the process this app started, if any (useful even before it listens on the port).
pub fn stop(
    cfg: &Config,
    known_pid: Option<u32>,
    lang: Lang,
    progress: &dyn Fn(&str),
) -> StopReport {
    let mut r = StopReport::default();
    let port = cfg.port();
    let listener = platform::listener_pid(port);
    let procs = platform::processes();
    let top = listener
        .and_then(|p| owned_top(p, cfg, &procs))
        .or_else(|| {
            known_pid
                .filter(|p| platform::process_alive(*p))
                .and_then(|p| owned_top(p, cfg, &procs).or(Some(p)))
        });
    if listener.is_some() && top.is_none() {
        r.foreign = true;
        return r;
    }
    let Some(top) = top else { return r };
    r.was_running = true;

    if listener.is_some() {
        progress(t(lang, "unloading"));
        let model = api::health(cfg).model;
        let start = Instant::now();
        loop {
            match api::unload(cfg, model.as_deref()) {
                Unload::Done => {
                    r.unloaded = true;
                    break;
                }
                Unload::Busy if start.elapsed() < Duration::from_secs(120) => {
                    progress(t(lang, "busy_wait"));
                    std::thread::sleep(Duration::from_secs(3));
                }
                _ => break,
            }
        }
        if r.unloaded {
            // the engine exits and saves its profile: wait until the model shows as unloaded
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(30) && api::health(cfg).loaded == Some(true) {
                std::thread::sleep(Duration::from_millis(500));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    progress(t(lang, "closing"));
    let procs = platform::processes();
    let mut ids = platform::tree(top, &procs);
    ids.reverse(); // children first
    for id in ids {
        if platform::kill(id) {
            r.killed += 1;
        }
    }
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(5) && platform::listener_pid(port).is_some() {
        std::thread::sleep(Duration::from_millis(250));
    }
    r.still_listening = platform::listener_pid(port).is_some();
    r
}

pub fn stop_summary(r: &StopReport, lang: Lang) -> (bool, String) {
    if r.foreign {
        return (true, t(lang, "port_foreign").to_string());
    }
    if !r.was_running {
        return (false, t(lang, "not_running").to_string());
    }
    if r.still_listening {
        return (true, t(lang, "still_listening").to_string());
    }
    if !r.unloaded {
        return (
            true,
            format!("{}. {}", t(lang, "stopped_ok"), t(lang, "no_unload")),
        );
    }
    (false, t(lang, "stopped_ok").to_string())
}

/// Most recent log in the logs folder.
pub fn latest_log(cfg: &Config) -> Option<PathBuf> {
    std::fs::read_dir(cfg.log_dir())
        .ok()?
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n.starts_with("basalt") && n.ends_with(".log")
        })
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// Last non-empty line of a log, as is (not interpreted), without escape codes.
pub fn last_line(path: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(8192))).ok()?;
    let mut buf = vec![];
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    let line = text.lines().rev().map(str::trim).find(|l| !l.is_empty())?;
    let mut out = String::new();
    let mut esc = false;
    for c in line.chars() {
        match (esc, c) {
            (false, '\u{1b}') => esc = true,
            (true, c) if c.is_ascii_alphabetic() => esc = false,
            (true, _) => {}
            (false, c) if !c.is_control() => out.push(c),
            _ => {}
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_line_strips_escapes() {
        let p = std::env::temp_dir().join("basalt-manager-test.log");
        std::fs::write(&p, "a\n\u{1b}[32m[server] placed ram 9.3GiB\u{1b}[0m\n\n").unwrap();
        assert_eq!(last_line(&p).unwrap(), "[server] placed ram 9.3GiB");
        let _ = std::fs::remove_file(p);
    }
}
