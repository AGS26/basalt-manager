//! Starting and stopping Basalt. The command line comes from the JSON (config.rs); flags the installed version does not list
//! are skipped. Basalt's output goes straight to a log file, so Basalt does not depend on the app staying open.

use crate::api::{self, Unload};
use crate::config::Config;
use crate::i18n::{t, Lang};
use crate::memory;
use crate::platform;
use crate::probe::{self, ProbeResult};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct Started {
    pub child: Child,
    pub log: PathBuf,
    pub secrets: LaunchSecrets,
    pub skipped: Vec<String>,
    pub unknown_extra: Vec<String>,
}

/// Private to the launch and its log reader. Never put keys in a UI snapshot.
pub struct LaunchSecrets {
    log: PathBuf,
    keys: Vec<String>,
}

impl LaunchSecrets {
    fn new(log: &Path, cfg: &Config, args: &[String]) -> Self {
        Self {
            log: log.to_owned(),
            keys: crate::config::secrets(args, Path::new(&cfg.basalt_dir)),
        }
    }
}

pub fn log_secrets(cfg: &Config, path: &Path, launch: Option<&LaunchSecrets>) -> Vec<String> {
    let mut keys = crate::config::secrets(&cfg.build_args(None).0, Path::new(&cfg.basalt_dir));
    if let Some(launch) = launch.filter(|s| s.log == path) {
        for key in &launch.keys {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
    }
    keys
}

impl Started {
    pub fn last_error(&self, cfg: &Config) -> Option<String> {
        last_error(&self.log, &log_secrets(cfg, &self.log, Some(&self.secrets)))
    }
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
    let args = with_ram_cap(cfg, args);

    let dir = cfg.log_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let (file_ts, iso) = platform::local_timestamp();
    let log = dir.join(format!("basalt-{file_ts}.log"));
    let mut f = create_log(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let _ = writeln!(
        f,
        "[magma] {iso}  {} {}",
        exe.display(),
        crate::config::diagnostic_command(&args)
    );
    if !skipped.is_empty() {
        let _ = writeln!(
            f,
            "[magma] {}: {}",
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
    let secrets = LaunchSecrets::new(&log, cfg, &args);
    let child = cmd.spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
    Ok(Started {
        child,
        log,
        secrets,
        skipped,
        unknown_extra,
    })
}

/// Opens the log like `File::create`. On Linux a new log asks for owner-only access, since Basalt may echo a key into it.
/// An existing file keeps its permissions; the umask and default ACLs of the folder still apply to a new one.
fn create_log(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// See `memory::with_ram_cap`: with what is free right now.
pub fn with_ram_cap(cfg: &Config, args: Vec<String>) -> Vec<String> {
    let Some(pack) = memory::read_pack(Path::new(cfg.model.trim())) else { return args };
    match crate::controller::machine(&crate::recommend::detect(), crate::controller::ram_gib()) {
        Some(m) => memory::with_ram_cap(args, &pack, &m),
        None => args,
    }
}

/// An executable directory can be shared with a shell or even the entire system.
fn is_engine(pid: u32, exe: Option<&Path>) -> bool {
    let Some(exe) = exe else { return false };
    platform::exe_path(pid).and_then(|p| p.canonicalize().ok()).as_deref() == Some(exe)
}

/// A benchmark must measure the child it started, including when Python owns the socket.
pub fn benchmark_listener(cfg: &Config, child: u32) -> Option<PinnedListener> {
    verified_listener(cfg, Some(child))
}

fn loopback_address(cfg: &Config) -> Option<std::net::Ipv4Addr> {
    cfg.host().parse::<std::net::Ipv4Addr>().ok().filter(|a| a.is_loopback())
}

pub struct PinnedListener {
    address: std::net::SocketAddrV4,
    pid: u32,
    target: Arc<platform::StopTarget>,
    launcher: Option<Arc<platform::StopTarget>>,
}

pub fn pin_listener(cfg: &Config) -> Option<PinnedListener> {
    verified_listener(cfg, None)
}

impl PinnedListener {
    pub fn alive(&self) -> bool {
        self.target.alive() && self.launcher.as_deref().is_none_or(platform::StopTarget::alive)
    }

    pub fn current(&self) -> bool {
        platform::local_listener(self.address.port(), *self.address.ip()) == Some(self.pid) && self.alive()
    }

    /// Validate the reverse TCP tuple of this socket before handing it to the HTTP writer.
    pub fn connect(&self, deadline: Instant, cancelled: &dyn Fn() -> bool) -> Option<std::net::TcpStream> {
        if cancelled() || !self.current() {
            return None;
        }
        let timeout = deadline.checked_duration_since(Instant::now())?.min(Duration::from_secs(5));
        let stream = std::net::TcpStream::connect_timeout(&self.address.into(), timeout).ok()?;
        let std::net::SocketAddr::V4(client) = stream.local_addr().ok()? else { return None };
        let until = deadline.min(Instant::now() + Duration::from_millis(500));
        while !cancelled() && Instant::now() < until && self.alive() {
            // A doubt (a read of the table caught while it changed, or a child of the server between fork and exec)
            // is read again until the deadline; only an answer for this process lets the stream through.
            let Some(peer) = platform::connection_peer(self.address, client) else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            match peer {
                platform::Peer::Process(pid) => {
                    return (pid == self.pid && self.current() && Instant::now() < until && !cancelled()).then_some(stream);
                }
                // Linux has no socket inode for the owner until accept.
                platform::Peer::AwaitingAccept => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        None
    }
}

fn verified_listener(cfg: &Config, child: Option<u32>) -> Option<PinnedListener> {
    let address = loopback_address(cfg)?;
    let port = cfg.port();
    let pid = platform::local_listener(port, address)?;
    let target = platform::StopTarget::open(pid)?;
    let exe = cfg.executable().and_then(|p| p.canonicalize().ok());
    let dir = Path::new(cfg.basalt_dir.trim());
    let root = platform::basalt_root(Some(pid), None, &platform::processes(),
        &|p| is_engine(p, exe.as_deref()), &|p| platform::python_server(p, dir))?;
    let launcher = match child {
        Some(expected) if expected != root => return None,
        Some(_) if root != pid => Some(Arc::new(platform::StopTarget::open(root)?)),
        _ => None,
    };
    Some(PinnedListener { address: std::net::SocketAddrV4::new(address, port), pid, target: Arc::new(target), launcher })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StopStage {
    /// Generating a reply: Basalt does not unload until it ends.
    Busy,
    Unloading,
    Closing,
}

impl StopStage {
    /// Its text for the console.
    pub fn key(self) -> &'static str {
        match self {
            StopStage::Busy => "busy_wait",
            StopStage::Unloading => "unloading",
            StopStage::Closing => "closing",
        }
    }
}

/// A stop under way, to show how far it is. Basalt does not say it, but the memory does: the RAM is given back steadily
/// (measured: 16 GiB in 3 s) and the VRAM, at the end of it.
#[derive(Clone, Copy, Debug)]
pub struct Stopping {
    pub stage: StopStage,
    /// Free RAM when it began and the one there was without Basalt, in GiB.
    pub ram_from: f64,
    pub ram_to: Option<f64>,
}

impl Stopping {
    /// Part of the bar for unloading; the rest is closing the processes.
    const UNLOAD: f64 = 0.9;

    fn freed(&self, ram_free: f64) -> f64 {
        let all = self.ram_to.map_or(0.0, |to| to - self.ram_from);
        if all < 0.5 { 0.0 } else { ((ram_free - self.ram_from) / all).clamp(0.0, 1.0) }
    }

    /// From 0 to 1.
    pub fn fraction(&self, ram_free: f64) -> f64 {
        match self.stage {
            StopStage::Busy => 0.0,
            StopStage::Unloading => self.freed(ram_free) * Self::UNLOAD,
            StopStage::Closing => 0.97,
        }
    }

    /// Its text, in a few words.
    pub fn step(&self, ram_free: f64) -> &'static str {
        match self.stage {
            StopStage::Busy => "unload_busy",
            StopStage::Unloading if self.ram_to.is_none() => "unloading",
            StopStage::Unloading if self.freed(ram_free) < 0.7 => "unload_ram",
            StopStage::Unloading => "unload_vram",
            StopStage::Closing => "unload_close",
        }
    }
}

#[derive(Debug, Default)]
pub struct StopReport {
    pub foreign: bool,
    pub was_running: bool,
    pub unloaded: bool,
    pub unload_key_rejected: bool,
    /// It was still loading: there was nothing to unload, nor a profile to save.
    pub loading: bool,
    pub killed: usize,
    pub still_listening: bool,
}

fn stop_targets<T>(
    top: u32,
    procs: &[platform::ProcInfo],
    open: impl Fn(u32) -> Option<T>,
    benchmark: Option<(u32, impl FnOnce() -> bool)>,
) -> Vec<(u32, T)> {
    if benchmark.as_ref().is_some_and(|(pid, _)| *pid != top) {
        return Vec::new();
    }
    let targets = platform::basalt_tree(top, procs, open);
    // Check the original Child after pinning. A replacement with the same PID
    // cannot pass this check, and later signals use only the pinned handles.
    if benchmark.is_some_and(|(_, running)| !running()) {
        return Vec::new();
    }
    targets
}

/// Stops Basalt: clean unload (the engine saves its profile), retries while busy, then closes the process tree.
/// `known_pid`: the process this app started, if any (useful even before it listens on the port).
pub fn stop(
    cfg: &Config,
    known_pid: Option<u32>,
    progress: &dyn Fn(StopStage),
) -> StopReport {
    stop_inner(cfg, known_pid, progress, None)
}

/// A stopped test child never authorizes a fresh lookup by its old PID.
pub fn stop_benchmark(cfg: &Config, child: &mut Child) -> StopReport {
    match child.try_wait() {
        Ok(Some(_)) => StopReport { foreign: platform::listener_pid(cfg.port()).is_some(), ..Default::default() },
        Err(_) => StopReport { foreign: true, ..Default::default() },
        Ok(None) => stop_inner(cfg, Some(child.id()), &|_| {}, Some(child)),
    }
}

/// Use the handles already selected for shutdown. Never reopen a PID for a retry.
fn unload_listener(
    cfg: &Config, pid: u32, top: u32, original: impl Fn(u32) -> Option<Arc<platform::StopTarget>>,
) -> Option<PinnedListener> {
    let listener = PinnedListener {
        address: std::net::SocketAddrV4::new(loopback_address(cfg)?, cfg.port()),
        pid,
        target: original(pid)?,
        launcher: if top == pid { None } else { Some(original(top)?) },
    };
    listener.current().then_some(listener)
}

fn stop_inner(
    cfg: &Config,
    known_pid: Option<u32>,
    progress: &dyn Fn(StopStage),
    benchmark: Option<&mut Child>,
) -> StopReport {
    let mut r = StopReport::default();
    let port = cfg.port();
    let listener = platform::listener_pid(port);
    let procs = platform::processes();
    let exe = cfg.executable().and_then(|p| p.canonicalize().ok());
    let dir = Path::new(cfg.basalt_dir.trim());
    let engine = |pid| is_engine(pid, exe.as_deref());
    let server = |pid| platform::python_server(pid, dir);
    let top = platform::basalt_root(listener, known_pid, &procs, &engine, &server);
    if listener.is_some() && top.is_none() {
        r.foreign = true;
        return r;
    }
    let Some(top) = top else { return r };
    // Pin each process before checking ownership. A PID can change hands during unload.
    let owned = |pid| if pid == top {
        platform::basalt_root(Some(pid), None, &procs, &engine, &server) == Some(top)
    } else {
        engine(pid) || server(pid)
    };
    let expected = benchmark.map(|child| (child.id(), move || matches!(child.try_wait(), Ok(None))));
    let targets = stop_targets(top, &procs, |pid| {
        let target = platform::StopTarget::open(pid)?;
        (owned(pid) && target.alive()).then(|| Arc::new(target))
    }, expected);
    let original = |pid| platform::original_target(&targets, pid, |target| target.alive());
    if original(listener.unwrap_or(top)).is_none() {
        r.foreign = true;
        return r;
    }
    r.was_running = true;

    if let Some(pid) = listener {
        let Some(pinned) = unload_listener(cfg, pid, top, |p| original(p).cloned()) else {
            r.foreign = true;
            return r;
        };
        let key = cfg.api_key();
        progress(StopStage::Unloading);
        let model = api::health(cfg).model;
        let start = Instant::now();
        loop {
            if !pinned.current() {
                r.foreign = true;
                return r;
            }
            // while it loads, Basalt does not unload until it ends; nothing has been used yet, so it is just closed
            let h = api::health(cfg);
            if h.reachable && (h.loading == Some(true) || h.starting) {
                r.loading = true;
                break;
            }
            match api::unload(&pinned, key.as_deref(), model.as_deref()) {
                Unload::Unverified => {
                    r.foreign = true;
                    return r;
                }
                Unload::KeyRejected => {
                    r.unload_key_rejected = true;
                    break;
                }
                Unload::Done => {
                    r.unloaded = true;
                    break;
                }
                Unload::Busy if start.elapsed() < Duration::from_secs(120) => {
                    progress(StopStage::Busy);
                    std::thread::sleep(Duration::from_secs(3));
                }
                _ => break,
            }
        }
        if r.unloaded {
            // the engine exits and saves its profile: wait until the model shows as unloaded
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(30) && pinned.current() && api::health(cfg).loaded == Some(true) {
                std::thread::sleep(Duration::from_millis(500));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    if !r.loading {
        progress(StopStage::Closing);
    }
    let closing = platform::basalt_tree(top, &platform::processes(), |pid| original(pid).filter(|_| owned(pid)));
    for (_, target) in closing.iter().rev() {
        if target.kill() {
            r.killed += 1;
        }
    }
    // closed with the model in memory, the system takes some time to take it back
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(15) && closing.iter().any(|(_, target)| target.alive()) {
        std::thread::sleep(Duration::from_millis(100));
    }
    progress(StopStage::Closing);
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
    if !r.unloaded && !r.loading {
        if r.unload_key_rejected {
            return (true, t(lang, "unload_key_rejected").to_string());
        }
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

/// Last non-empty log line, cleaned for display.
pub fn last_line(path: &Path, secrets: &[String]) -> Option<String> {
    last_lines(&tail(path)?, 1, secrets)
}

/// Why Basalt ended, from its log: the first error of the last lines or, if none says so, the last one.
pub fn last_error(path: &Path, secrets: &[String]) -> Option<String> {
    last_lines(&tail(path)?, 8, secrets)
}

/// The same, to show it: Basalt ended before the model was ready.
pub fn why_it_ended(line: Option<&str>, lang: Lang) -> String {
    let line = line.unwrap_or_default();
    // (what is not known is told in its own words, which are in English)
    const ENDS: &[(&str, &str)] = &[
        ("RAM ran out loading", "ran_out_of_ram"),
        ("not enough device memory", "end_vram"),
        // 0.8.0 refuses a start whose context or slots do not fit, and says what to lower
        (" lower --max-", "end_vram"),
        ("cannot allocate", "end_memory"),
        // 0.10.0 refuses a start with a key in both flags, or a key file whose first line is blank
        ("--api-key-file, not both", "end_key_both"),
        (": no key in its first line", "end_key_blank"),
    ];
    if let Some((_, key)) = ENDS.iter().find(|e| line.contains(e.0)) {
        return t(lang, key).into();
    }
    if line.contains("is not an engine flag") {
        if let Some(flag) = line.split_whitespace().find(|w| w.starts_with("--")) {
            return t(lang, "end_option").replace("{}", flag);
        }
    }
    let text = plain_log(line);
    let text = text.strip_prefix("error: ").unwrap_or(&text);
    if text.is_empty() {
        return t(lang, "exited").into();
    }
    format!("{}. {} {text}", t(lang, "exited"), t(lang, "end_says"))
}

/// Select before masking so a suppressed error never falls back to a later line.
fn last_lines(text: &str, count: usize, secrets: &[String]) -> Option<String> {
    let lines = text.lines().rev().enumerate()
        .map(|(i, line)| (i, without_codes(line)))
        .filter(|(_, line)| !line.trim().is_empty())
        .take(count);
    let mut selected = None;
    for (i, line) in lines {
        if selected.is_none() || plain_log(&line).to_lowercase().starts_with("error") {
            selected = Some((i, line));
        }
    }
    let (i, line) = selected?;
    let unfinished = i == 0 && !text.ends_with('\n');
    let line = mask_log_line(&line, unfinished, secrets)?;
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

fn mask_log_line(line: &str, unfinished: bool, secrets: &[String]) -> Option<String> {
    if secrets.is_empty() {
        return Some(line.to_owned());
    }
    // A short match suppresses the entire line, even inside a longer key.
    if secrets.iter().any(|k| !k.is_empty() && k.chars().take(8).count() < 8 && line.contains(k)) {
        return None;
    }
    // Match on the original text even inside a previous match. Overlapping
    // keys must not leave the end of one visible after replacing the other.
    let mut out = String::new();
    let mut covered = 0;
    for (i, ch) in line.char_indices() {
        let rest = &line[i..];
        let mut end = covered;
        let mut partial = false;
        for key in secrets.iter().filter(|k| !k.is_empty()) {
            if rest.starts_with(key) {
                end = end.max(i + key.len());
            } else if unfinished && key.starts_with(rest) {
                partial = true;
            }
        }
        if i >= covered {
            if end > i {
                out.push_str("***");
            } else if !partial {
                out.push(ch);
            }
        }
        if partial {
            break;
        }
        covered = end;
    }
    Some(out)
}

fn tail(path: &Path) -> Option<String> {
    read_tail(std::fs::File::open(path).ok()?)
}

fn read_tail(mut f: impl std::io::Read + std::io::Seek) -> Option<String> {
    use std::io::{Read, SeekFrom};
    let len = f.seek(SeekFrom::End(0)).ok()?;
    // One byte of lookbehind distinguishes a full first line from a fragment.
    let start = len.saturating_sub(8192);
    let offset = start.saturating_sub(1);
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = vec![];
    f.take(len - offset).read_to_end(&mut buf).ok()?;
    let first = if start == 0 { 0 } else { buf.iter().position(|&b| b == b'\n')? + 1 };
    let bytes = &buf[first..];
    // A partial UTF-8 character would add a replacement character after the
    // key prefix, preventing the unfinished-line check from recognizing it.
    let trailing = bytes.utf8_chunks().last().map_or(0, |chunk| chunk.invalid().len());
    Some(String::from_utf8_lossy(&bytes[..bytes.len() - trailing]).into_owned())
}

fn without_codes(line: &str) -> String {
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
    out
}

/// A line of Basalt's log without its prefix or the spaces that line up its columns.
pub fn plain_log(line: &str) -> String {
    line.trim_start().trim_start_matches("[server]").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What the lines Basalt writes while it loads mean, by how they start (seen in 0.7.3, the same in 0.8.0; they come from its server, so they
/// are the same for every model): a text of i18n, or "" for what comes before the load and says nothing.
const LOADING: &[(&str, &str)] = &[
    ("[magma]", ""),
    ("legend ", ""),
    ("ready ", ""),
    ("engine log:", ""),
    ("planning weight allocation", "load_plan"),
    ("auto ram-experts", "load_experts"),
    ("ram floor", "load_ram_free"),
    ("loading model weights", "load_weights"),
    // each line is written when its step ends, and the next one is what takes the time: first the part of the GPU, then
    // the part of the RAM (its own log says so)
    ("placed cuda", "load_ram"),
    ("placed ram", "load_weights"),
    ("loaded ", "load_done"),
    ("weights loaded", "load_done"),
    ("kv ", "load_kv"),
    ("slots ", "load_slots"),
    ("video off", "load_video"),
    ("video on", "load_video_on"),
    ("network ", "load_network"),
    ("warning no api key", "exposed"),
    ("warning: --resident-budget-gib", "load_experts"),
    ("warning: deferred checkpoint", "load_slots"),
    ("warning: the engine stopped", "load_restart"),
    ("error", "load_failed"),
    ("stopped", ""),
    ("model unloaded", ""),
    ("warning: this CPU has no AVX-512", "load_avx2"),
    ("warning: the whole complement does not fit", "load_ssd"),
    ("warning: model ", "load_ssd"),
];

/// Steps before the weights: once there is a percentage they are over, though no other line says so yet.
const BEFORE_WEIGHTS: &[&str] = &["load_settings", "load_avx2", "load_plan", "load_experts", "load_ram_free", "load_ssd"];

/// Characters that fit in the button.
const STEP_MAX: usize = 40;

/// What Basalt is doing while it loads, in a few words, from the last line of its log. Its lines are in English: one that is
/// not known is shown as it is in that language, cut where its details start, and in another one only says that it goes on. `percent`: how much of the weights it has read.
pub fn loading_step(line: &str, percent: Option<f64>, lang: Lang) -> Option<String> {
    let text = plain_log(line);
    let key = LOADING.iter().find(|(start, _)| text.starts_with(start)).map(|(_, key)| *key).or_else(|| {
        // "qwen4 ctx=131072 kv=int8 …": the settings of the model
        if text.contains(" ctx=") && text.contains(" kv=") {
            Some("load_settings")
        } else {
            text.contains("experts on SSD").then_some("load_ssd")
        }
    });
    let reading = percent.is_some_and(|p| p > 0.0 && p < 99.0);
    match key {
        Some("") => None,
        Some(key) if reading && BEFORE_WEIGHTS.contains(&key) => Some(t(lang, "load_gpu").to_string()),
        Some(key) => Some(t(lang, key).to_string()),
        None if lang == Lang::En => cut_details(&text),
        None => (!text.is_empty()).then(|| t(lang, "load_other").to_string()),
    }
}

/// "warning: compiling kernels (the first start only…)" -> "Compiling kernels"
fn cut_details(text: &str) -> Option<String> {
    let mut cut = text.strip_prefix("warning: ").unwrap_or(text);
    for mark in [" [", " (", " · ", ": ", "; ", ", "] {
        if cut.chars().count() > STEP_MAX {
            cut = cut.split(mark).next().unwrap_or(cut);
        }
    }
    let mut chars = cut.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_logs_are_private_on_linux_and_existing_logs_keep_their_mode() {
        let dir = std::env::temp_dir().join(format!("magma-log-mode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let (new, old) = (dir.join("basalt-new.log"), dir.join("basalt-old.log"));
        writeln!(create_log(&new).unwrap(), "first").unwrap();
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "first\n");
        std::fs::write(&old, "an earlier run, longer than the next one\n").unwrap();
        #[cfg(unix)]
        let mode = |p: &Path| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(p).unwrap().permissions().mode() & 0o7777
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // (the umask or a default ACL can only take bits away)
            eprintln!("new log mode {:o}", mode(&new));
            assert_eq!(mode(&new) & !0o600, 0, "{:o}", mode(&new));
            std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        writeln!(create_log(&old).unwrap(), "next").unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "next\n");
        #[cfg(unix)]
        assert_eq!(mode(&old), 0o644);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn manual_unload_requires_the_original_listener_at_the_configured_address() {
        #[cfg(target_os = "linux")]
        if crate::platform::run_socket_test_in_child() { return; }
        use std::net::TcpListener;
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let pid = std::process::id();
        let top = pid + 1;
        let mut cfg = Config::default();
        cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = port.to_string();
        let target = Arc::new(platform::StopTarget::open(pid).unwrap());
        let verified = |cfg: &Config| unload_listener(cfg, pid, top, |_| Some(target.clone())).is_some();
        assert!(verified(&cfg));
        for host in ["127.0.0.2", "localhost", "192.0.2.1", "0.0.0.0", "[::1]"] {
            cfg.host = host.into();
            assert!(!verified(&cfg), "accepted {host}");
        }
        cfg.host = "127.0.0.1".into();
        assert!(unload_listener(&cfg, pid, top, |p| (p == pid).then(|| target.clone())).is_none());
        assert!(unload_listener(&cfg, pid, top, |p| (p == top).then(|| target.clone())).is_none());
        assert!(unload_listener(&cfg, top, top, |_| Some(target.clone())).is_none());
        let conflict = TcpListener::bind(("127.0.0.2", port)).unwrap();
        assert!(!verified(&cfg));
        drop(conflict);
        assert!(verified(&cfg));
        drop(socket);
        assert!(!verified(&cfg));
    }

    #[test]
    fn benchmark_stop_only_targets_the_original_child() {
        let process = |pid, ppid| platform::ProcInfo { pid, ppid };
        let procs = [process(11, 1), process(12, 11), process(21, 1), process(22, 21)];
        let engine = |pid| matches!(pid, 11 | 21);
        let server = |pid| matches!(pid, 12 | 22);
        let select = |listener, running| {
            let top = platform::basalt_root(listener, Some(11), &procs, &engine, &server).unwrap();
            stop_targets(top, &procs, Some, Some((11, || running)))
        };
        assert!(select(Some(21), true).is_empty(), "another instance took the port");
        assert!(select(Some(22), true).is_empty(), "another Python server took the port");
        assert!(select(Some(11), false).is_empty(), "the original PID was reused");
        assert!(select(None, false).is_empty());
        assert_eq!(select(Some(11), true), [(11, 11), (12, 12)]);
        assert_eq!(select(None, true), [(11, 11), (12, 12)]);
        #[cfg(windows)]
        assert_eq!(select(Some(12), true), [(11, 11), (12, 12)]);

        let running = std::cell::Cell::new(true);
        let targets = stop_targets(11, &procs, |pid| {
            if pid == 12 {
                running.set(false);
            }
            Some(pid)
        }, Some((11, || running.get())));
        assert!(targets.is_empty(), "the launcher exited while pinning its tree");
    }

    #[test]
    fn only_the_configured_executable_matches() {
        let me = std::process::id();
        let exe = platform::exe_path(me).unwrap().canonicalize().unwrap();
        assert!(is_engine(me, Some(&exe)));
        assert!(!is_engine(me, exe.parent()));
        assert!(!is_engine(me, None));
    }

    #[test]
    fn log_secrets_follow_the_launch_path_and_current_configuration() {
        let log = Path::new("own.log");
        let mut cfg = Config::default();
        cfg.basalt_dir = "tests/fixtures".into();
        cfg.extra_args = crate::config::split_args("--api-key=original --api-key-file serve-help.txt");
        let launch = LaunchSecrets::new(log, &cfg, &cfg.build_args(None).0);
        assert_eq!(log_secrets(&cfg, log, Some(&launch)), launch.keys);
        cfg.extra_args = crate::config::split_args("--api-key=current");
        assert_eq!(log_secrets(&cfg, log, Some(&launch)), [
            "current", "original", include_str!("../tests/fixtures/serve-help.txt").lines().next().unwrap(),
        ]);
        assert_eq!(log_secrets(&cfg, Path::new("other.log"), Some(&launch)), ["current"]);
        assert_eq!(log_secrets(&cfg, log, None), ["current"]);
        cfg.extra_args.clear();
        assert_eq!(log_secrets(&cfg, log, Some(&launch)), launch.keys);
        assert!(log_secrets(&cfg, log, None).is_empty());
    }

    #[test]
    fn log_masks_overlaps_and_counts_unicode_characters() {
        let keys = ["", "abcdefgh", "defghijkl", "éééééééé"].map(String::from);
        let text = "  abc\u{1b}[31mdef\u{1b}[0mghijkl / éééééééé / abcdefgh\n";
        assert_eq!(last_lines(text, 1, &keys).as_deref(), Some("*** / *** / ***"));
        assert_eq!(last_lines("ordinary message\n", 1, &keys).as_deref(), Some("ordinary message"));
        assert_eq!(last_lines("echo ééééééé\n", 1, &["ééééééé".into()]), None);
        assert_eq!(last_lines("echo abcdefgh", 1, &["abcdefgh".into(), "abc".into()]), None);
    }

    #[test]
    fn log_selects_the_first_error_before_masking() {
        let text = "[server] error: first\nerror: later\nstopped\n";
        assert_eq!(last_lines(text, 8, &["error: first".into()]).as_deref(), Some("[server] ***"));
        let hidden = last_lines(text, 8, &["first".into()]);
        assert_eq!(hidden, None);
        for lang in [Lang::Es, Lang::En] {
            assert_eq!(why_it_ended(hidden.as_deref(), lang), t(lang, "exited"));
        }
        assert_eq!(last_lines(text, 1, &["first".into()]).as_deref(), Some("stopped"));
    }

    #[test]
    fn log_only_drops_a_truncated_first_line() {
        use std::io::Cursor;
        let block = format!("error: intact\n{}", "x".repeat(8192 - "error: intact\n".len()));
        for prefix in ["", "older\n"] {
            let text = read_tail(Cursor::new(format!("{prefix}{block}"))).unwrap();
            assert_eq!(last_lines(&text, 8, &[]).as_deref(), Some("error: intact"));
        }
        let text = read_tail(Cursor::new(format!("older{block}"))).unwrap();
        assert_eq!(text, block.split_once('\n').unwrap().1);
        assert_eq!(read_tail(Cursor::new("x".repeat(8193))), None);
    }

    #[test]
    fn log_hides_unfinished_key_prefixes_only_on_the_last_line() {
        let keys = ["abcdefgé".into(), "abcdefgé-more".into()];
        let read = |s: &str| last_lines(s, 1, &keys);
        assert_eq!(read("echo abc\n").as_deref(), Some("echo abc"));
        assert_eq!(read("echo abc\n  ").as_deref(), Some("echo abc"));
        assert_eq!(read("echo abc").as_deref(), Some("echo"));
        assert_eq!(read("echo abcdefgé").as_deref(), Some("echo ***"));
        assert_eq!(read("abc"), None);
        let bytes = b"echo abcdefg\xc3";
        let text = read_tail(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(read(&text).as_deref(), Some("echo"));
    }

    /// The end of a real log (0.7.3), with an option that does not exist.
    #[test]
    fn reason_of_the_end() {
        let f = std::env::temp_dir().join(format!("magma-test-log-{}.log", std::process::id()));
        let log = "[server] ready    http://127.0.0.1:8081/v1\n\u{1b}[31m[server] error: model 'm.basalt': --x is not an engine flag\u{1b}[0m\n\
                   [server] error: no model passed its checks\n[server] stopped\n\n";
        std::fs::write(&f, log).unwrap();
        assert_eq!(last_line(&f, &[]).as_deref(), Some("[server] stopped"));
        assert_eq!(last_error(&f, &[]).as_deref(), Some("[server] error: model 'm.basalt': --x is not an engine flag"));
        assert!(why_it_ended(last_error(&f, &[]).as_deref(), Lang::En).contains("the option --x."));
        std::fs::write(&f, "[server] kv  0.3GiB\n[server] error: RAM ran out loading (1006 MiB free); use --resident-budget-gib 13\n[server] stopped\n").unwrap();
        assert_eq!(why_it_ended(last_error(&f, &[]).as_deref(), Lang::En), t(Lang::En, "ran_out_of_ram"));
        let es = |line: &str| why_it_ended(Some(line), Lang::Es);
        assert_eq!(es("[server] error: engine reported prefill: cannot allocate the CPU experts' rows"), t(Lang::Es, "end_memory"));
        // (0.8.0)
        let refused = "[server] error: Qwen4-35B-A3B did not load: the KV of 1x1048576 needs 12198 MiB, 1827 MiB available; lower --max-context or use --kv fp8";
        assert_eq!(es(refused), t(Lang::Es, "end_vram"));
        assert_eq!(es("[server] error: m did not load: does not fit even without a KV floor; lower --max-running or --max-context"), t(Lang::Es, "end_vram"));
        assert_eq!(es("[server] error: something new"), "Basalt terminó durante la carga. Basalt dice: something new");
        // (0.10.0, stdout and stderr in one log as `start` writes them; neither line holds the key itself)
        let legend = "[server] legend   pp=prompt read  tg=generation  c=cached\n";
        for (said, key) in [
            ("[server] error: give --api-key or --api-key-file, not both", "end_key_both"),
            (r"[server] error: --api-key-file C:\keys\blank 6.txt: no key in its first line", "end_key_blank"),
        ] {
            std::fs::write(&f, format!("{legend}{said}\n")).unwrap();
            assert_eq!(last_error(&f, &[]).as_deref(), Some(said));
            for lang in [Lang::Es, Lang::En] {
                assert_eq!(why_it_ended(last_error(&f, &[]).as_deref(), lang), t(lang, key));
            }
        }
        // (a missing or undecodable key file ends in Python's own words, which also name other files: left as they are)
        assert_eq!(
            es(r"[server] error: [Errno 2] No such file or directory: 'keys\\missing.txt'"),
            r"Basalt terminó durante la carga. Basalt dice: [Errno 2] No such file or directory: 'keys\\missing.txt'"
        );
        assert_eq!(why_it_ended(None, Lang::Es), "Basalt terminó durante la carga");
        std::fs::write(&f, "a\nb\n").unwrap();
        assert_eq!(last_error(&f, &[]).as_deref(), Some("b"));
        std::fs::write(&f, "").unwrap();
        assert_eq!(last_error(&f, &[]), None);
        let _ = std::fs::remove_file(f);
    }

    /// The lines of real starts (Qwen4 and Gemma 4 on 0.7.3), and one nobody has seen.
    #[test]
    fn steps_of_the_load() {
        for (line, want) in [
            ("", None),
            ("[magma] 2026-12-12 19:49:19  C:\\basalt.exe serve --max-context 1", None),
            ("[server] legend   pp=prompt read  tg=generation  c=cached", None),
            ("[server] ready    http://127.0.0.1:8090/v1  openai+anthropic", None),
            ("[server] engine log: C:\\x\\engine.log", None),
            ("[server] qwen4  ctx=131072 kv=int8 drafter=mtp ple-io=direct spec=8", Some("Reading the settings")),
            ("[server] Gemma 4  ctx=131072 kv=fp8 checkpoint-pool=1024MiB", Some("Reading the settings")),
            ("[server] planning weight allocation", Some("Planning weight allocation")),
            ("[server] auto     ram-experts=12.0GB pool-affinity=auto pool=5", Some("Distributing the experts")),
            ("[server] ram      floor 5.1 GiB (0.7 file cache) of 17.1 GiB free", Some("Checking free RAM")),
            ("[server] warning: the whole complement does not fit in RAM (FileExpertSource: …)", Some("Some experts stay on the SSD")),
            ("[server] warning: 172 experts on SSD (0.3 GiB) · free 0.3 GiB RAM, or a smaller quant", Some("Some experts stay on the SSD")),
            ("[server] placed   cuda0 5.9GiB 3.7s", Some("Loading weights into RAM")),
            ("[server] placed   ram 12.3GiB 11.1s", Some("Loading model weights")),
            ("[server] loading model weights [=======>      ]  18.0/18.2 GiB  1547 MB/s", Some("Loading model weights")),
            ("[server] loaded   18.2GiB 19.1s  cuda0=5.9GiB ram=12.3GiB", Some("Weights loaded")),
            ("[server] kv       0.3/1.8GiB cuda0 elastic slots=1 ceiling=131072", Some("Preparing the KV cache")),
            ("[server] weights  loaded, ctx=131072 images=on", Some("Weights loaded")),
            ("[server] warning: compiling kernels for this card (the first start only, about a minute)", Some("Compiling kernels for this card")),
        ] {
            assert_eq!(loading_step(line, None, Lang::En).as_deref(), want, "{line}");
        }
        // what else it can say, and nothing of it in English when the app is in Spanish
        let es = |line: &str| loading_step(line, None, Lang::Es);
        for (line, want) in [
            ("[server] network  http://192.168.1.68:8090/v1", Some("Abriendo a la red local")),
            ("[server] warning  no api key, open to the network (--api-key KEY)", Some("Red local sin clave de API")),
            ("[server] video    on, FFmpeg 8 (avformat-62.dll)", Some("Vídeo activado")),
            ("[server] warning: --resident-budget-gib 12 exceeds available-room estimate 11.2 (…)", Some("Repartiendo los expertos")),
            ("[server] warning: model 19.4 GiB, free VRAM + RAM 17.5 GiB: the rest is read from the SSD", Some("Algunos expertos se quedan en el SSD")),
            ("[server] warning: the engine stopped unexpectedly (exit code 1) ... restarting it", Some("El motor ha fallado: reiniciándolo")),
            ("[server] error: RAM ran out loading (1006 MiB free)", Some("No se ha podido cargar")),
            ("[server] warning: compiling kernels for this card (the first start only)", Some("Preparando Basalt")),
            ("[server] slots    slots 1 × up to 131072 ctx, others queue", Some("Preparando las conversaciones")),
            ("[server] stopped", None),
        ] {
            assert_eq!(es(line).as_deref(), want, "{line}");
        }
        // with the weights on their way, the last line still talks about the step before
        let now = |line: &str, percent: f64| loading_step(line, Some(percent), Lang::Es).unwrap();
        assert_eq!(now("[server] warning: the whole complement does not fit in RAM", 20.0), "Cargando pesos en la GPU");
        assert_eq!(now("[server] placed   cuda0 5.9GiB 3.7s", 60.0), "Cargando pesos en la RAM");
        assert_eq!(now("[server] warning: 172 experts on SSD (0.3 GiB)", 99.0), "Algunos expertos se quedan en el SSD");
        // every step has its text, short enough for the button, in both languages
        for key in LOADING.iter().map(|x| x.1).chain(BEFORE_WEIGHTS.iter().copied()).chain(["load_gpu"]).filter(|k| !k.is_empty()) {
            for lang in [Lang::Es, Lang::En] {
                assert!((5..=STEP_MAX).contains(&t(lang, key).chars().count()), "{key}");
            }
        }
    }

    #[test]
    fn rejected_unload_warns_only_after_stop() {
        let mut r = StopReport { was_running: true, unload_key_rejected: true, ..Default::default() };
        for (lang, phrase) in [(Lang::Es, "no aceptó la clave de API"), (Lang::En, "did not accept the API key")] {
            let (warning, message) = stop_summary(&r, lang);
            assert!(warning && message.contains(phrase));
        }
        r.still_listening = true;
        assert_eq!(stop_summary(&r, Lang::En).1, t(Lang::En, "still_listening"));
        r.foreign = true;
        assert_eq!(stop_summary(&r, Lang::En).1, t(Lang::En, "port_foreign"));
    }

    #[test]
    fn summary_of_a_stop() {
        let r = |unloaded, loading| StopReport { was_running: true, unloaded, loading, ..Default::default() };
        assert!(!stop_summary(&r(true, false), Lang::En).0);
        assert!(!stop_summary(&r(false, true), Lang::En).0, "stopped while loading: nothing was lost");
        assert!(stop_summary(&r(false, false), Lang::En).0);
    }

    #[test]
    fn progress_of_a_stop() {
        let stop = |stage, to| Stopping { stage, ram_from: 4.0, ram_to: to };
        let s = stop(StopStage::Unloading, Some(20.0));
        assert_eq!((s.fraction(4.0), s.fraction(3.0)), (0.0, 0.0));
        assert!((s.fraction(12.0) - 0.45).abs() < 0.01 && s.fraction(30.0) < 1.0);
        assert_eq!((s.step(8.0), s.step(18.0)), ("unload_ram", "unload_vram"));
        // waiting for a reply to finish, nothing is freed yet
        assert_eq!((stop(StopStage::Busy, Some(20.0)).fraction(9.0), stop(StopStage::Busy, None).step(9.0)), (0.0, "unload_busy"));
        // with the model already unloaded, or without knowing what was free before, only the last step counts
        assert_eq!(stop(StopStage::Unloading, Some(3.0)).fraction(4.0), 0.0);
        assert_eq!(stop(StopStage::Unloading, None).fraction(9.0), 0.0);
        assert!(stop(StopStage::Closing, None).fraction(4.0) > 0.9);
    }
}
