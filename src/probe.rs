//! What is found out about the Basalt installation at run time instead of assumed:
//! version, accepted flags (`--help`) and pre-start check.

use crate::config::Config;
use crate::platform;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct ProbeResult {
    pub executable: Option<PathBuf>,
    pub version: Option<String>,
    /// Flags listed by `--help`; None if it could not be read (then nothing is filtered).
    pub flags: Option<HashSet<String>>,
}

impl ProbeResult {
    /// Only a complete release reported by the selected executable can identify a measurement.
    pub fn release(&self) -> Option<String> {
        let reported = self.version.as_deref()?.trim();
        let number = reported.strip_prefix('v').unwrap_or(reported);
        let release = crate::versions::label(parse_version(number)?);
        (number == release).then_some(release)
    }
}

/// Prepares a Command for the Basalt executable with no window and the folders of its libraries (for the child only).
pub fn basalt_command(cfg: &Config, exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    let dir = Path::new(&cfg.basalt_dir);
    if dir.is_dir() {
        cmd.current_dir(dir);
    }
    let extra: Vec<PathBuf> = cfg
        .env_path_prepend
        .iter()
        .filter(|p| !p.trim().is_empty())
        .map(PathBuf::from)
        .collect();
    if !extra.is_empty() {
        let mut paths = extra;
        if let Some(old) = std::env::var_os(platform::LIBRARY_PATH) {
            // (an empty one would be the current folder for the loader of Linux)
            paths.extend(std::env::split_paths(&old).filter(|p| !p.as_os_str().is_empty()));
        }
        if let Ok(joined) = std::env::join_paths(paths) {
            cmd.env(platform::LIBRARY_PATH, joined);
        }
    }
    platform::no_window(&mut cmd);
    cmd
}

/// Runs it and returns stdout+stderr, with a timeout.
pub fn run_capture(mut cmd: Command, timeout: Duration) -> Option<String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let (mut out, mut err) = (child.stdout.take()?, child.stderr.take()?);
    let t_out = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut s);
        s
    });
    let t_err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut err, &mut s);
        s
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let mut s = t_out.join().unwrap_or_default();
    s.push('\n');
    s.push_str(&t_err.join().unwrap_or_default());
    Some(s)
}

pub fn version(cfg: &Config, exe: &Path) -> Option<String> {
    let mut cmd = basalt_command(cfg, exe);
    cmd.arg("--version");
    let out = run_capture(cmd, Duration::from_secs(15))?;
    out.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.to_string())
}

/// Flags Basalt accepts: the union of the engine help (`basalt --help`: --kv, --drafter, --ple-io…) and the server help
/// (`basalt serve --help`: --port, --vision, --alias…). If either fails or is almost empty, None:
/// better to filter nothing than to drop a valid flag.
pub fn help_flags(cfg: &Config, exe: &Path) -> Option<HashSet<String>> {
    help_flags_within(cfg, exe, Duration::from_secs(30))
}

/// The same, waiting up to `limit` for each help. The first run of a version just installed can take longer than usual:
/// its Python and packages have never run on that computer (0.8.0 failed its check once here, with the processor busy).
pub fn help_flags_within(cfg: &Config, exe: &Path, limit: Duration) -> Option<HashSet<String>> {
    let read = |args: Vec<String>| -> Option<HashSet<String>> {
        let mut cmd = basalt_command(cfg, exe);
        cmd.args(args);
        let flags = parse_flags(&run_capture(cmd, limit)?);
        (flags.len() >= 5).then_some(flags)
    };
    let mut engine = read(vec!["--help".into()])?;
    let mut serve_args = cfg.serve_args.clone();
    serve_args.extend(cfg.python_args()); // it is its server that answers
    serve_args.push("--help".into());
    engine.extend(read(serve_args)?);
    Some(engine)
}

/// Every token shaped like a long flag (`--some-flag`) in a help text.
pub fn parse_flags(help: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    let bytes = help.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        let boundary = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'-');
        if boundary
            && bytes[i] == b'-'
            && bytes[i + 1] == b'-'
            && bytes[i + 2].is_ascii_alphanumeric()
        {
            let mut j = i + 2;
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-' || bytes[j] == b'_')
            {
                j += 1;
            }
            set.insert(help[i..j].trim_end_matches('-').to_string());
            i = j;
        } else {
            i += 1;
        }
    }
    set
}

/// "v0.7.3", "basalt-v0.8.0-windows-x64", "0.7.3 (abc)" -> (0,7,3)
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let start = s.find(|c: char| c.is_ascii_digit())?;
    let mut parts = s[start..]
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty());
    let a = parts.next()?.parse().ok()?;
    let b = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let c = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Some((a, b, c))
}

/// Pre-start checks. Returns the problems as readable text (empty = all good).
pub fn preflight(cfg: &Config, probe: &ProbeResult, lang: crate::i18n::Lang) -> Vec<String> {
    use crate::i18n::t;
    let mut problems = vec![];
    if cfg.basalt_dir.trim().is_empty() {
        problems.push(t(lang, "pf_no_dir").to_string());
    } else if !Path::new(&cfg.basalt_dir).is_dir() {
        problems.push(format!("{}: {}", t(lang, "pf_dir_missing"), cfg.basalt_dir));
    }
    // (without the folder, that bin/basalt is not in it says nothing new)
    let no_folder = !problems.is_empty();
    match &probe.executable {
        None if no_folder => {}
        None => problems.push(t(lang, "pf_no_exe").to_string()),
        Some(_) if probe.version.is_none() => problems.push(t(lang, "pf_exe_fails").to_string()),
        _ => {}
    }
    if !cfg.python.trim().is_empty() && !Path::new(cfg.python.trim()).is_file() {
        problems.push(format!("{}: {}", t(lang, "pf_no_python"), cfg.python));
    }
    if cfg.model.trim().is_empty() {
        problems.push(t(lang, "pf_no_model").to_string());
    } else if !Path::new(cfg.model.trim()).is_file() {
        problems.push(format!("{}: {}", t(lang, "pf_model_missing"), cfg.model));
    }
    problems
}

pub fn run(cfg: &Config) -> ProbeResult {
    let executable = cfg.executable();
    let (version, flags) = match &executable {
        Some(exe) => (version(cfg, exe), help_flags(cfg, exe)),
        None => (None, None),
    };
    ProbeResult {
        executable,
        version,
        flags,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_from_help() {
        let mut f = parse_flags(include_str!("../tests/fixtures/serve-help.txt"));
        f.extend(parse_flags(include_str!(
            "../tests/fixtures/engine-help.txt"
        )));
        // every flag of a typical configuration must be listed
        for want in [
            "--model",
            "--max-context",
            "--kv",
            "--drafter",
            "--spec",
            "--port",
            "--vision",
            "--alias",
            "--ple-io",
            "--vram-reserve-mib",
            "--checkpoint-pool-mib",
            "--expert-profile-save",
            "--api-key-file",
        ] {
            assert!(f.contains(want), "missing {want}");
        }
        assert!(!f.contains("--"));
        assert!(!f.iter().any(|x| x.ends_with('-')));
        assert!(!f.contains("--flag-inventado"));
    }

    #[test]
    fn measurement_requires_a_complete_basalt_release() {
        let mut probe = ProbeResult::default();
        assert_eq!(probe.release(), None);
        for value in ["v0.10.0", "0.10.0"] {
            probe.version = Some(value.into());
            assert_eq!(probe.release().as_deref(), Some("0.10.0"));
        }
        for value in ["", "0.10", "error 2", "basalt-v0.10.0-windows-x64", "v0.10.0-rc1"] {
            probe.version = Some(value.into());
            assert_eq!(probe.release(), None);
        }
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("v0.7.3"), Some((0, 7, 3)));
        assert_eq!(
            parse_version("basalt-v0.10.1-windows-x64"),
            Some((0, 10, 1))
        );
        assert_eq!(parse_version("basalt 1.2"), Some((1, 2, 0)));
        assert_eq!(parse_version("sin version"), None);
        assert!(parse_version("v0.10.0") > parse_version("v0.9.9"));
    }

    #[test]
    fn a_missing_folder_is_said_once() {
        use crate::i18n::{t, Lang};
        let dir = std::env::temp_dir().join(format!("magma-test-preflight-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let none = ProbeResult { executable: None, version: None, flags: None };
        let mut cfg = Config { basalt_dir: dir.join("missing").to_string_lossy().into_owned(), model: "x.basalt".into(), ..Config::default() };
        let problems = preflight(&cfg, &none, Lang::Es);
        assert!(problems[0].starts_with(t(Lang::Es, "pf_dir_missing")), "{problems:?}");
        assert!(!problems.iter().any(|p| p == t(Lang::Es, "pf_no_exe")), "{problems:?}");
        cfg.basalt_dir.clear();
        assert!(!preflight(&cfg, &none, Lang::En).iter().any(|p| p == t(Lang::En, "pf_no_exe")));
        // A folder without bin/basalt still says so.
        std::fs::create_dir_all(&dir).unwrap();
        cfg.basalt_dir = dir.to_string_lossy().into_owned();
        assert!(preflight(&cfg, &none, Lang::Es).iter().any(|p| p == t(Lang::Es, "pf_no_exe")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
