//! Background thread that polls Basalt and runs start/stop. The UI and the tray only send commands and read
//! a snapshot of the state, so they work the same whether the window is visible or hidden.

use crate::api::{self, Health};
use crate::config::Config;
use crate::i18n::{t, Lang};
use crate::launcher;
use crate::memory::{self, Learned, Machine, Measured, Pack};
use crate::probe::{self, ProbeResult};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub mod server;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Phase {
    #[default]
    Stopped,
    Starting,
    Running,
    /// Server up with the model unloaded (e.g. from the web UI).
    Idle,
    Stopping,
    Error,
    /// Performance test running (starts and stops Basalt several times).
    Testing,
}

impl Phase {
    /// Is there a live Basalt server (or one starting/stopping)?
    pub fn active(self) -> bool {
        matches!(
            self,
            Phase::Starting | Phase::Running | Phase::Idle | Phase::Stopping | Phase::Testing
        )
    }
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub phase: Phase,
    pub server: server::Server,
    /// A start was asked for and has not begun yet: Basalt is not up, but it is not just stopped either.
    pub asked: bool,
    pub asked_at: Option<Instant>,
    /// That start comes after a stop: another model, context or version. Until it has loaded.
    pub restarting: bool,
    pub health: Health,
    pub status: Option<Value>,
    pub log_line: Option<String>,
    /// (is error, text)
    pub message: Option<(bool, String)>,
    pub probe: Option<ProbeResult>,
    /// The UI can select another installation before the worker receives SetConfig.
    pub probe_install: (String, String),
    pub probing: bool,
    pub problems: Vec<String>,
    pub log_path: Option<PathBuf>,
    /// The stop under way.
    pub stopping: Option<launcher::Stopping>,
    /// Counter of completed stops (for "Quit and stop").
    pub stops: u32,
    /// The last stop was refused: its message stays, also once the server is seen again, until another stop, start or
    /// test replaces it. A change that waited for that stop is not made.
    pub refused: bool,
    /// Counter of starts, also of those that failed at once.
    pub starts: u32,
    /// Hardware detected at startup (for Auto's recommendation).
    pub hw: Option<crate::recommend::Hw>,
    /// Test progress (0..1, text).
    pub test: Option<(f32, String)>,
    /// Model and last successful measurement (the UI saves them when the counter changes).
    pub test_result: Option<(String, crate::config::AutoRec)>,
    pub test_done: u32,
    /// Sizes inside the configured model file.
    pub pack: Option<Pack>,
    /// Memory free without Basalt (last time it was seen stopped).
    pub machine: Option<Machine>,
    /// The memory was looked at: if there is nothing to show by now, there will not be.
    pub memory_ready: bool,
    pub ram_free: Option<f64>,
    /// VRAM free now, in GiB: only while Basalt runs and the window can be seen.
    pub vram_free: Option<f64>,
    /// Split reported by the running Basalt.
    pub measured: Option<Measured>,
    /// Corrections for the estimate of a model (file name), and a counter: the UI saves them when it changes.
    pub learned: Option<(String, Learned)>,
    pub learned_count: u32,
}

/// A click on the button that starts Basalt is often two. The second one lands on what that button has become: the one that
/// stops it.
const SECOND_CLICK: Duration = Duration::from_secs(2);

impl Snapshot {
    pub fn probe_pending(&self, cfg: &Config) -> bool {
        self.probing || self.probe.is_none() || self.probe_install.0 != cfg.basalt_dir || self.probe_install.1 != cfg.executable
    }

    pub fn probed_release(&self, cfg: &Config) -> Option<String> {
        if self.probe_pending(cfg) {
            return None;
        }
        self.probe.as_ref()?.release()
    }

    /// Shared by the main window, model changes and tray-only starts.
    pub fn offers_test(&self, cfg: &Config, path: &str) -> bool {
        if !cfg.is_new(path) && !self.probed_release(cfg).is_some_and(|v| cfg.offer_retest(path, &v)) {
            return false;
        }
        if path.trim() == cfg.model.trim() {
            return crate::autotest::combos(cfg).len() > 1;
        }
        let mut other = cfg.clone();
        other.use_model(path);
        crate::autotest::combos(&other).len() > 1
    }

    /// The start was asked for a moment ago: a click now is not for stopping it.
    pub fn just_asked(&self) -> bool {
        self.asked_at.is_some_and(|t| t.elapsed() < SECOND_CLICK)
    }

    /// The phase to show: between the stop and the start of a restart it is already starting.
    fn seen(&self) -> Phase {
        match self.phase {
            Phase::Stopped | Phase::Error if self.asked => Phase::Starting,
            p => p,
        }
    }

    /// A server answers that Magma could not verify as the configured Basalt. Its own words (model, loading) mean nothing.
    pub fn unverified(&self) -> bool {
        self.server.identity == server::Identity::Unverified && matches!(self.phase, Phase::Starting | Phase::Running | Phase::Idle)
    }

    /// ... and Magma did not start it either: nothing here may stop it, and it does not keep the installation busy.
    pub fn foreign(&self) -> bool {
        self.unverified() && !self.server.managed_child
    }

    /// The chat can be offered: a model loaded in the configured Basalt.
    pub fn can_chat(&self) -> bool {
        self.phase == Phase::Running && !self.unverified()
    }

    /// What it is doing, in a word: "Loading 45 %".
    pub fn word(&self, lang: Lang) -> String {
        let percent = |key: &str, p: f64| format!("{} {p:.0} %", t(lang, key));
        if self.unverified() {
            return t(lang, "unverified").into();
        }
        if self.server.model_unknown && self.phase == Phase::Running {
            return t(lang, "state_unknown").into();
        }
        match self.phase {
            Phase::Starting | Phase::Stopping if self.restarting => match self.health.percent.filter(|_| self.phase == Phase::Starting) {
                Some(p) => percent("restarting", p),
                None => format!("{}…", t(lang, "restarting")),
            },
            Phase::Starting => match self.health.percent {
                Some(p) => percent("starting", p),
                None => format!("{}…", t(lang, "beginning")),
            },
            Phase::Stopped => t(lang, "stopped").into(),
            Phase::Running => t(lang, "running").into(),
            Phase::Idle => t(lang, "idle").into(),
            Phase::Stopping => t(lang, "stopping").into(),
            Phase::Error => t(lang, "error").into(),
            Phase::Testing => percent("testing", self.test.as_ref().map_or(0.0, |x| x.0 as f64 * 100.0)),
        }
    }
}

pub enum Cmd {
    ChatSucceeded(u64),
    Start,
    Stop,
    /// A stop before another model, context or version, which the window makes only if the stop goes well. Until then it
    /// shows as restarting.
    Change,
    SetConfig(Config),
    Probe,
    Test,
}

#[derive(Clone)]
pub struct Controller {
    shared: Arc<Mutex<Snapshot>>,
    tx: Sender<Cmd>,
    cancel: Arc<AtomicBool>,
    cfg: Arc<Mutex<Config>>,
    notify: Notify,
}

type Notify = Arc<dyn Fn() + Send + Sync>;

impl Controller {
    pub fn new(cfg: Config, lang: Lang, notify: Notify) -> Self {
        let shared = Arc::new(Mutex::new(Snapshot::default()));
        let cfg = Arc::new(Mutex::new(cfg));
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let w = Worker::new(shared.clone(), cfg.clone(), lang, notify.clone(), cancel.clone());
        std::thread::Builder::new()
            .name("basalt-controller".into())
            .spawn(move || w.run(rx))
            .expect("controller thread");
        Controller {
            shared,
            tx,
            cancel,
            cfg,
            notify,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut s = self.shared.lock().map(|s| s.clone()).unwrap_or_default();
        s.phase = s.seen();
        #[cfg(debug_assertions)]
        demo_server(&mut s, &self.config());
        s
    }

    pub fn send(&self, cmd: Cmd) {
        if let Ok(mut s) = self.shared.lock() {
            match cmd {
                Cmd::Start => {
                    s.asked = true;
                    s.asked_at = Some(Instant::now());
                    if matches!(s.phase, Phase::Stopped | Phase::Error) {
                        s.message = None; // that of the last time
                        s.refused = false;
                    }
                    // (after a change, the stop has just gone well)
                    s.restarting = (s.restarting && s.phase == Phase::Stopped)
                        || matches!(s.phase, Phase::Running | Phase::Idle | Phase::Stopping);
                }
                Cmd::Stop => s.restarting = false,
                Cmd::Change => s.restarting = matches!(s.phase, Phase::Running | Phase::Idle),
                _ => {}
            }
        }
        if matches!(cmd, Cmd::Test) {
            self.cancel.store(false, Ordering::SeqCst);
        }
        let _ = self.tx.send(cmd);
        // the thread can take some seconds to get to it: what was asked for is seen at once
        (self.notify)();
    }

    /// Cancels the running test (the thread is busy with it, so this goes through a flag, not the channel).
    pub fn cancel_test(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn config(&self) -> Config {
        self.cfg.lock().map(|c| c.clone()).unwrap_or_default()
    }
}

/// Debug builds, for `--snapshot`: `MAGMA_SERVER_DEMO=unverified|unverified-child|unknown|key-missing|key-rejected|refused|data|many`
/// shows that state of the server instead of the real one (`refused`: a stop refused by a server that is not verified; `data`:
/// running, with the data of the server; `many`: a failed start, a refused key and the data, four tabs in the memory card).
#[cfg(debug_assertions)]
fn demo_server(s: &mut Snapshot, cfg: &Config) {
    use server::{Identity, KeyWarning};
    let Ok(what) = std::env::var("MAGMA_SERVER_DEMO") else { return };
    let lang = Lang::from_pref(&cfg.ui.language);
    if what == "refused" {
        s.message = Some((true, stop_message(t(lang, "port_foreign").into(), true, lang)));
        s.refused = true;
        s.stops = 1;
    }
    if what == "data" || what == "many" {
        s.status = Some(serde_json::json!({
            "model": "Gemma-4-26B-A4B-it-NVFP4-F8", "context": {"max_positions": 131072}, "uptime_s": 5400,
            "last_timings": {"predicted_per_second": 38.2, "prompt_per_second": 910.5}, "activity": {"requests": 12},
            "machine": {"gpu": {"used_mib": 7100, "total_mib": 8151, "temp_c": 61, "power_w": 74}}
        }));
    }
    if what == "many" {
        s.message = Some((true, t(lang, "stop_failed").into()));
        s.stops = 1;
    }
    let (phase, identity) = match what.as_str() {
        "unverified" | "refused" => (Phase::Running, Identity::Unverified),
        "unverified-child" => (Phase::Starting, Identity::Unverified),
        "unknown" | "key-missing" | "key-rejected" | "data" | "many" => (Phase::Running, Identity::Verified),
        _ => return,
    };
    s.phase = phase;
    s.server.identity = identity;
    s.server.managed_child = what == "unverified-child";
    s.server.model_unknown = what == "unknown";
    s.server.key_warning = match what.as_str() {
        "key-missing" => KeyWarning::Missing,
        "key-rejected" | "many" => KeyWarning::Rejected,
        _ => KeyWarning::None,
    };
}

/// Settings the test keeps as they are, for the memory calculation.
pub fn test_values(cfg: &Config) -> std::collections::BTreeMap<String, String> {
    cfg.option("context").map(|o| (o.key.clone(), o.value.clone())).into_iter().collect()
}

/// RAM in GiB: (total, available).
pub fn ram_gib() -> Option<(f64, f64)> {
    crate::platform::ram_mib().map(|(t, f)| (t as f64 / 1024.0, f as f64 / 1024.0))
}

pub fn machine(hw: &crate::recommend::Hw, ram: Option<(f64, f64)>) -> Option<Machine> {
    let (ram_total, ram_free) = ram?;
    Some(Machine {
        vram_total: hw.vram_mib? as f64 / 1024.0,
        vram_free: hw.vram_free_mib? as f64 / 1024.0,
        ram_total,
        ram_free,
    })
}

/// GiB of VRAM free now, from what Basalt says is in use. What the driver keeps for itself is not free either.
fn vram_free(status: &Value, hw: &crate::recommend::Hw) -> Option<f64> {
    let gpu = status.get("machine")?.get("gpu")?;
    let (used, total) = (gpu.get("used_mib")?.as_f64()?, gpu.get("total_mib")?.as_f64()?);
    let free = total - used - hw.vram_reserved_mib.unwrap_or(0) as f64;
    (total > 0.0 && used > 0.0).then_some(free.max(0.0) / 1024.0)
}

/// Basalt opens its server some seconds before it says that it is loading the model: until then "not loaded" does not mean
/// that it was unloaded.
fn just_now(at: Option<Instant>) -> bool {
    at.is_some_and(|t| t.elapsed() < Duration::from_secs(15))
}

/// What Basalt is doing, from what it answers and its process. `recent`: it was started, or was still loading, a moment ago.
/// When a load fails Basalt goes on answering for some seconds that nothing is loaded, and then ends: that is not a model
/// that was unloaded, and taking it for one hid the reason.
fn phase_of(h: &Health, prev: Phase, child: bool, exited: bool, recent: bool) -> Phase {
    if h.reachable {
        match (h.loaded, h.loading) {
            (Some(true), _) => Phase::Running,
            (_, Some(true)) => Phase::Starting,
            _ if h.starting => Phase::Starting,
            (Some(false), _) if prev == Phase::Starting && recent => Phase::Starting,
            (Some(false), _) => Phase::Idle,
            _ => Phase::Running, // unknown shape but it answers: up
        }
    } else if child {
        Phase::Starting
    } else if (exited && prev == Phase::Starting) || prev == Phase::Error {
        Phase::Error
    } else {
        Phase::Stopped
    }
}

fn stop_message(mut text: String, change_not_made: bool, lang: Lang) -> String {
    if change_not_made {
        if !text.ends_with('.') {
            text.push('.');
        }
        text.push(' ');
        text.push_str(t(lang, "change_not_made"));
    }
    text
}

/// A missing PID can also mean that the system could not identify the listener.
/// Require an explicit refusal on the configured loopback address before reporting an exit.
fn unconfirmed_unload(cfg: &Config, report: &launcher::StopReport, child_succeeded: bool) -> bool {
    if !child_succeeded || !report.foreign || !report.was_running || report.unloaded || report.still_listening {
        return false;
    }
    let Ok(ip) = cfg.host().parse::<std::net::Ipv4Addr>() else { return false };
    let port = cfg.port();
    if !ip.is_loopback() || port == 0 || crate::platform::listener_pid(port).is_some() {
        return false;
    }
    std::net::TcpStream::connect_timeout(&(ip, port).into(), Duration::from_secs(3))
        .is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionRefused)
        && crate::platform::listener_pid(port).is_none()
}

struct Worker {
    monitor: server::Monitor,
    shared: Arc<Mutex<Snapshot>>,
    cfg: Arc<Mutex<Config>>,
    lang: Lang,
    notify: Notify,
    child: Option<Child>,
    launch_secrets: Option<launcher::LaunchSecrets>,
    cancel: Arc<AtomicBool>,
    measure_tries: u32,
    /// When this app started Basalt, if it did.
    started: Option<Instant>,
    /// When it was last seen loading the model.
    loading: Option<Instant>,
    /// When Basalt was last asked.
    polled: Option<Instant>,
}

impl Worker {
    fn new(shared: Arc<Mutex<Snapshot>>, cfg: Arc<Mutex<Config>>, lang: Lang, notify: Notify, cancel: Arc<AtomicBool>) -> Self {
        Self {
            shared, cfg, lang, notify, cancel,
            monitor: server::Monitor::default(),
            child: None,
            launch_secrets: None,
            measure_tries: 0,
            started: None,
            loading: None,
            polled: None,
        }
    }

    fn cfg(&self) -> Config {
        self.cfg.lock().map(|c| c.clone()).unwrap_or_default()
    }

    fn update(&self, f: impl FnOnce(&mut Snapshot)) {
        if let Ok(mut s) = self.shared.lock() {
            f(&mut s);
        }
        (self.notify)();
    }

    fn phase(&self) -> Phase {
        self.shared.lock().map(|s| s.phase).unwrap_or_default()
    }

    fn run(mut self, rx: mpsc::Receiver<Cmd>) {
        // first what is quick, so that the window has something to show: the hardware and, with nothing on the port, the
        // free memory (the first HTTP check takes a couple of seconds when Basalt is stopped)
        let hw = crate::recommend::detect();
        let cfg = self.cfg();
        let ram = ram_gib();
        let pack = memory::read_pack(std::path::Path::new(cfg.model.trim()));
        let stopped = crate::platform::listener_pid(cfg.port()).is_none();
        self.update(|s| {
            s.machine = machine(&hw, ram).filter(|_| stopped);
            s.ram_free = ram.map(|r| r.1);
            s.memory_ready = s.machine.is_some() || pack.is_none();
            s.pack = pack;
            s.hw = Some(hw);
        });
        self.probe();
        self.poll();
        loop {
            let interval = match self.phase() {
                Phase::Starting => Duration::from_millis(500), // the progress bar
                Phase::Running if !crate::platform::in_tray() => Duration::from_secs(1), // the memory
                p if p.active() => Duration::from_secs(2),
                _ => Duration::from_secs(4),
            };
            match rx.recv_timeout(interval) {
                Ok(Cmd::ChatSucceeded(generation)) => self.monitor.chat_succeeded(generation),
                Ok(Cmd::Start) => self.start(),
                Ok(Cmd::Stop) => self.stop(false),
                Ok(Cmd::Change) => self.stop(true),
                Ok(Cmd::Probe) => self.probe(),
                Ok(Cmd::Test) => self.test(),
                Ok(Cmd::SetConfig(c)) => {
                    let old = self.cfg();
                    let reprobe = old.basalt_dir != c.basalt_dir
                        || old.executable != c.executable
                        || old.env_path_prepend != c.env_path_prepend
                        || old.python != c.python
                        || old.serve_args != c.serve_args;
                    // the language can change at run time (Settings → Application): messages follow it, and the
                    // pre-start problems are rebuilt in the new language
                    let relang = old.ui.language != c.ui.language;
                    if relang {
                        self.lang = Lang::from_pref(&c.ui.language);
                    }
                    if let Ok(mut g) = self.cfg.lock() {
                        *g = c;
                    }
                    if reprobe || relang {
                        self.probe();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    // between two questions to Basalt, only the memory is looked at
                    if self.phase() == Phase::Running && self.polled.is_some_and(|t| t.elapsed() < Duration::from_millis(1500)) {
                        self.live_memory();
                        continue;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.poll();
        }
    }

    fn probe(&mut self) {
        self.update(|s| s.probing = true);
        let cfg = self.cfg();
        let p = probe::run(&cfg);
        let problems = probe::preflight(&cfg, &p, self.lang);
        let pack = memory::read_pack(std::path::Path::new(cfg.model.trim()));
        self.update(|s| {
            s.pack = pack;
            s.probe = Some(p);
            s.probe_install = (cfg.basalt_dir, cfg.executable);
            s.problems = problems;
            s.probing = false;
        });
    }

    /// The memory free now, and the data of the server. Basalt says how much of the card is in use (it takes 2 ms, and no
    /// library of NVIDIA here, which was 20 MB). Only while someone can see it.
    fn live_memory(&mut self) {
        let cfg = self.cfg();
        let wanted = self.phase() == Phase::Running && self.monitor.ready() && !crate::platform::in_tray();
        let status = if wanted {
            api::status(&cfg).filter(|_| self.monitor.current(&cfg))
        } else {
            None
        };
        let ram = ram_gib().map(|r| r.1);
        self.update(|s| {
            s.ram_free = ram;
            // (if it does not answer in time, the last one)
            if status.is_some() || !wanted {
                s.vram_free = status.as_ref().zip(s.hw.as_ref()).and_then(|(status, hw)| vram_free(status, hw));
            }
            s.status = status.filter(|_| cfg.ui.show_status);
        });
    }

    fn poll(&mut self) {
        self.polled = Some(Instant::now());
        let cfg = self.cfg();
        // Bracket discovery with a fresh process check and a check of that same target.
        // An answer during a handoff cannot grant access to the next listener.
        let pin = launcher::pin_listener(&cfg);
        let h = api::health(&cfg);
        let mut exited = false;
        if let Some(c) = self.child.as_mut() {
            if let Ok(Some(_)) = c.try_wait() {
                self.child = None;
                exited = true;
            }
        }
        let prev = self.phase();
        let child = self.child.as_ref().map(Child::id);
        let pin = pin.filter(|p| h.reachable && p.current());
        // (0.8.0 checks the model for some seconds before it loads it, and in between says for a moment that nothing is
        // loading: counted from its start, that came after 15 s on its first start here)
        if pin.is_some() && (h.loading == Some(true) || h.starting) {
            self.loading = Some(Instant::now());
        }
        let recent = just_now(self.started) || just_now(self.loading);
        let (phase, server) = self.monitor.observe(&cfg, &h, pin, prev, child, exited, recent);
        let log_path = launcher::latest_log(&cfg);
        // Error polls can still read the launch log after try_wait reaped the child.
        let log_line = match (phase, log_path.as_deref()) {
            (Phase::Starting | Phase::Error, Some(path)) => {
                let keys = launcher::log_secrets(&cfg, path, self.launch_secrets.as_ref());
                if phase == Phase::Starting {
                    launcher::last_line(path, &keys)
                } else {
                    launcher::last_error(path, &keys)
                }
            }
            _ => {
                if self.child.is_none() {
                    self.launch_secrets = None;
                }
                None
            }
        };
        let lang = self.lang;
        self.update(|s| {
            if phase == Phase::Error && prev == Phase::Starting {
                s.message = Some((true, launcher::why_it_ended(log_line.as_deref(), lang)));
            }
            // once loaded, old errors are cleared; notices (skipped flags) stay, and so does a refused stop: the server
            // that answers is the one that was not stopped
            if phase == Phase::Running
                && prev != Phase::Running
                && !s.refused
                && s.message.as_ref().map_or(false, |m| m.0)
            {
                s.message = None;
            }
            if prev == Phase::Starting && phase != Phase::Starting {
                s.restarting = false;
            }
            if s.server.generation != server.generation {
                s.status = None;
                s.vram_free = None;
                s.measured = None;
            }
            s.server = server;
            s.phase = phase;
            s.health = h;
            s.log_line = log_line;
            s.log_path = log_path;
        });
        self.watch_memory(prev, phase);
        self.live_memory();
    }

    /// With Basalt stopped, keeps what the machine has free (for the estimate). Once it is loaded, reads the split it
    /// reported and learns from it.
    fn watch_memory(&mut self, prev: Phase, phase: Phase) {
        let ram = ram_gib();
        let snap = self.shared.lock().map(|s| s.clone()).unwrap_or_default();
        if !phase.active() {
            // nvidia-smi only when it can have changed: at startup and after a stop
            let hw = if snap.machine.is_none() || prev.active() {
                Some(crate::recommend::detect())
            } else {
                snap.hw
            };
            let machine = hw.as_ref().and_then(|hw| machine(hw, ram));
            self.measure_tries = 0;
            self.update(|s| {
                s.hw = hw;
                s.machine = machine;
                s.memory_ready = true;
                s.ram_free = ram.map(|r| r.1);
                s.measured = None;
            });
            return;
        }
        // the engine writes its last memory lines right after the model shows as loaded
        let complete = |m: &Option<Measured>| m.as_ref().is_some_and(|m| m.vram_free.is_some());
        let mut measured = snap.measured.clone();
        if phase == Phase::Running && self.monitor.ready() && !complete(&measured) && self.measure_tries < 10 {
            self.measure_tries += 1;
            measured = snap.log_path.as_deref().and_then(memory::measure);
        }
        let model = self.cfg().model;
        let learned = measured
            .as_ref()
            .filter(|m| complete(&measured) && !complete(&snap.measured) && m.is_model(&model))
            .zip(snap.pack.as_ref())
            .map(|(m, p)| {
                let old = self.cfg().memory.get(&p.name).cloned();
                (p.name.clone(), m.learn(p, snap.machine, crate::platform::local_timestamp().1, old.as_ref()))
            });
        let gave_up = self.measure_tries >= 10;
        self.update(|s| {
            s.memory_ready = s.machine.is_some() || measured.is_some() || gave_up;
            s.ram_free = ram.map(|r| r.1);
            s.measured = if phase == Phase::Running { measured } else { None };
            if learned.is_some() {
                s.learned = learned;
                s.learned_count += 1;
            }
        });
    }

    fn start(&mut self) {
        self.launch();
        self.update(|s| {
            s.asked = false;
            s.restarting &= s.phase == Phase::Starting;
        });
    }

    fn launch(&mut self) {
        if matches!(
            self.phase(),
            Phase::Running | Phase::Starting | Phase::Stopping
        ) {
            return;
        }
        let cfg = self.cfg();
        // the installation may have changed (Basalt update): check again
        let stale = {
            let s = self
                .shared
                .lock()
                .map(|s| s.probe.clone())
                .unwrap_or_default();
            s.map_or(true, |p| {
                p.executable != cfg.executable() || p.version.is_none()
            })
        };
        if stale {
            self.probe();
        }
        let p = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.probe.clone())
            .unwrap_or_default();
        let lang = self.lang;
        match launcher::start(&cfg, &p, lang) {
            Ok(started) => {
                let mut notes = vec![];
                if !started.skipped.is_empty() {
                    notes.push(format!(
                        "{}: {}",
                        t(lang, "skipped"),
                        started.skipped.join(", ")
                    ));
                }
                if !started.unknown_extra.is_empty() {
                    notes.push(format!(
                        "{}: {}",
                        t(lang, "unknown_extra"),
                        started.unknown_extra.join(" ")
                    ));
                }
                self.child = Some(started.child);
                self.launch_secrets = Some(started.secrets);
                self.started = Some(Instant::now());
                self.update(|s| {
                    s.starts += 1;
                    s.phase = Phase::Starting;
                    s.message = (!notes.is_empty()).then(|| (false, notes.join("\n")));
                    s.refused = false;
                    s.log_path = Some(started.log);
                });
            }
            Err(e) => self.update(|s| {
                s.starts += 1;
                s.phase = Phase::Error;
                s.message = Some((true, e));
                s.refused = false;
            }),
        }
    }

    /// `change`: another model, context or version waits for it; if it is refused, the message says that nothing changed.
    fn stop(&mut self, change: bool) {
        if self.phase() == Phase::Stopping {
            return;
        }
        self.update(|s| {
            s.phase = Phase::Stopping;
            s.message = None;
            s.refused = false;
        });
        let cfg = self.cfg();
        let known = self.child.as_ref().map(|c| c.id());
        let shared = self.shared.clone();
        let notify = self.notify.clone();
        // what was free before Basalt started; if it was not seen, what it has taken
        let ram_from = ram_gib().map_or(0.0, |r| r.1);
        let snap = self.shared.lock().map(|s| s.clone()).unwrap_or_default();
        let ram_to = memory::idle_machine(&snap).map(|m| m.ram_free);
        let report = launcher::stop(&cfg, known, &|stage| {
            if let Ok(mut s) = shared.lock() {
                s.stopping = Some(launcher::Stopping { stage, ram_from, ram_to });
            }
            notify();
        });
        let exit = self.child.as_mut().and_then(|c| c.try_wait().ok().flatten());
        if exit.is_some() {
            self.child = None;
        }
        // The child can exit before we read the unload reply. This only changes what we
        // report. The unverified stop must still block a pending change or quit.
        let exited = unconfirmed_unload(&cfg, &report, exit.is_some_and(|status| status.success()));
        let (err, text) = if exited {
            (true, t(self.lang, "unload_unconfirmed").to_string())
        } else if self.child.is_some() && !report.foreign {
            (true, t(self.lang, "stop_failed").to_string())
        } else {
            launcher::stop_summary(&report, self.lang)
        };
        let failed = self.child.is_some() || report.foreign || report.still_listening;
        if !failed {
            self.launch_secrets = None;
        }
        let text = stop_message(text, failed && change, self.lang);
        self.update(|s| {
            s.phase = if failed && !exited {
                Phase::Error
            } else {
                Phase::Stopped
            };
            s.message = Some((err, text));
            s.refused = failed;
            s.restarting &= !failed;
            s.stopping = None;
            s.status = None;
            s.stops += 1;
        });
    }

    fn test(&mut self) {
        let lang = self.lang;
        if self.phase().active() {
            self.update(|s| {
                s.message = Some((true, t(lang, "test_needs_stop").into()));
                s.refused = false;
            });
            return;
        }
        let cfg = self.cfg();
        let p = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.probe.clone())
            .unwrap_or_default();
        let hw = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.hw.clone())
            .unwrap_or_default();
        let base = crate::recommend::estimate(&cfg, &hw);
        let (pack, machine) = self.shared.lock().map(|s| (s.pack.clone(), s.machine)).unwrap_or_default();
        let memory = crate::recommend::memory_options(&cfg, &test_values(&cfg), pack.as_ref(), machine.as_ref());
        self.update(|s| {
            s.phase = Phase::Testing;
            s.message = None;
            s.refused = false;
            s.test = Some((0.0, String::new()));
        });
        let shared = self.shared.clone();
        let notify = self.notify.clone();
        let result = crate::autotest::run(
            &cfg,
            &p,
            lang,
            &base,
            &memory,
            &self.cancel,
            &|f: f32, label: String| {
                if let Ok(mut s) = shared.lock() {
                    s.test = Some((f.clamp(0.0, 1.0), label));
                }
                notify();
            },
        );
        self.update(|s| {
            s.phase = Phase::Stopped;
            s.test = None;
            s.stops += 1;
            match result {
                // the UI opens the window with the results: no message needed
                Ok(rec) => {
                    s.test_result = Some((cfg.model.clone(), rec));
                    s.test_done += 1;
                }
                // cancelling is the user's choice: a neutral notice, not an error
                Err(e) => s.message = Some((!self.cancel.load(Ordering::SeqCst), e)),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_messages_add_one_period_only_when_joining_sentences() {
        for lang in [Lang::Es, Lang::En] {
            for key in ["stop_failed", "still_listening", "port_foreign", "unload_unconfirmed"] {
                let reason = t(lang, key);
                assert_eq!(stop_message(reason.into(), false, lang), reason);
                let expected = format!("{}. {}", reason.trim_end_matches('.'), t(lang, "change_not_made"));
                assert_eq!(stop_message(reason.into(), true, lang), expected);
            }
        }
    }

    #[test]
    fn unconfirmed_unload_requires_a_successful_child_exit_and_a_closed_local_port() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut cfg = Config::default();
        cfg.set("port", listener.local_addr().unwrap().port().to_string());
        let mut report = launcher::StopReport { foreign: true, was_running: true, ..Default::default() };
        assert!(!unconfirmed_unload(&cfg, &report, true), "another listener");
        drop(listener);
        assert!(!unconfirmed_unload(&cfg, &report, false), "no successful exit");
        report.was_running = false;
        assert!(!unconfirmed_unload(&cfg, &report, true), "ownership was never established");
        report.was_running = true;
        assert!(unconfirmed_unload(&cfg, &report, true));
        cfg.host = "192.0.2.1".into();
        assert!(!unconfirmed_unload(&cfg, &report, true));
    }

    #[test]
    fn a_restart_is_not_a_stop() {
        let mut s = Snapshot { phase: Phase::Stopping, asked: true, restarting: true, ..Default::default() };
        let word = |s: &Snapshot| Snapshot { phase: s.seen(), ..s.clone() }.word(Lang::En);
        assert_eq!(word(&s), "Restarting…");
        s.phase = Phase::Stopped;
        assert_eq!((s.seen(), word(&s).as_str()), (Phase::Starting, "Restarting…"), "nobody is offered to start it");
        (s.phase, s.asked, s.health.percent) = (Phase::Starting, false, Some(45.0));
        assert_eq!(word(&s), "Restarting 45 %");
        s.restarting = false;
        assert_eq!(word(&s), "Loading 45 %");
        // asked for and failed
        s.phase = Phase::Error;
        assert_eq!(s.seen(), Phase::Error);
    }

    /// What is asked for is seen without waiting for the thread, and a double click does not stop it.
    #[test]
    fn vram_of_a_running_basalt() {
        let hw = crate::recommend::Hw { vram_reserved_mib: Some(259), ..Default::default() };
        let status = serde_json::json!({"machine": {"gpu": {"used_mib": 7031.0, "total_mib": 8151.0}}});
        assert!((vram_free(&status, &hw).unwrap() - 861.0 / 1024.0).abs() < 0.001);
        // versions that do not say it
        assert_eq!(vram_free(&serde_json::json!({"machine": {"gpu": null}}), &hw), None);
        assert_eq!(vram_free(&serde_json::json!({}), &hw), None);
    }

    #[test]
    fn the_start_is_seen_at_once() {
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let (seen, (tx, rx)) = (times.clone(), mpsc::channel());
        let c = Controller {
            shared: Arc::new(Mutex::new(Snapshot { phase: Phase::Error, message: Some((true, "old".into())), ..Default::default() })),
            tx,
            cancel: Default::default(),
            cfg: Default::default(),
            notify: Arc::new(move || {
                seen.fetch_add(1, Ordering::SeqCst);
            }),
        };
        assert!(!c.snapshot().just_asked());
        c.send(Cmd::Start);
        let s = c.snapshot();
        assert!(matches!(rx.try_recv(), Ok(Cmd::Start)));
        assert_eq!((s.phase, s.word(Lang::En).as_str(), s.message.is_none(), s.just_asked()), (Phase::Starting, "Starting…", true, true));
        assert_eq!(times.load(Ordering::SeqCst), 1, "the window is drawn again");
        c.shared.lock().unwrap().asked_at = Instant::now().checked_sub(SECOND_CLICK);
        assert!(!c.snapshot().just_asked(), "later it can be stopped");
    }

    /// What /health said in a real load that ran out of RAM (0.7.3), and in one that went well.
    #[test]
    fn a_load_that_fails_is_an_error() {
        let up = |loaded: bool, loading: bool| Health { reachable: true, loaded: Some(loaded), loading: Some(loading), ..Default::default() };
        let mut phase = Phase::Starting;
        for (h, child, exited, expected) in [
            (up(false, true), true, false, Phase::Starting),
            (up(false, false), true, false, Phase::Starting), // three seconds like this
            (Health::default(), false, true, Phase::Error),
            (Health::default(), false, false, Phase::Error),
        ] {
            phase = phase_of(&h, phase, child, exited, true);
            assert_eq!(phase, expected);
        }
        // it ends while it still answered at the last look, or the model is unloaded later
        assert_eq!(phase_of(&up(false, true), Phase::Starting, true, false, true), Phase::Starting);
        assert_eq!(phase_of(&up(true, false), Phase::Starting, true, false, true), Phase::Running);
        assert_eq!(phase_of(&up(false, false), Phase::Running, true, false, true), Phase::Idle);
        assert_eq!(phase_of(&up(false, false), Phase::Starting, true, false, false), Phase::Idle);
        assert_eq!(phase_of(&Health::default(), Phase::Running, false, true, false), Phase::Stopped);
    }

    /// What is seen in a start with the settings of MAGMA_TEST_CONFIG (with Basalt stopped), until it is ready or fails.
    #[test]
    #[ignore]
    fn real_start() {
        let cfg = crate::config::load(std::path::Path::new(&std::env::var("MAGMA_TEST_CONFIG").unwrap())).unwrap();
        let c = Controller::new(cfg, Lang::Es, Arc::new(|| {}));
        c.send(Cmd::Start);
        let (since, mut last, mut step_before) = (Instant::now(), None, None);
        loop {
            let s = c.snapshot();
            let step = s.log_line.as_deref().and_then(|l| launcher::loading_step(l, s.health.percent, Lang::Es));
            if step.is_some() && step != step_before {
                println!("{:5.1} s      {}", since.elapsed().as_secs_f64(), step.as_deref().unwrap_or_default());
                step_before = step;
            }
            if last != Some(s.phase) {
                println!("{:5.1} s  {:?}  {:?}", since.elapsed().as_secs_f64(), s.phase, s.message);
                last = Some(s.phase);
            }
            if matches!(s.phase, Phase::Running | Phase::Error) {
                break;
            }
            assert!(s.phase != Phase::Idle && since.elapsed() < Duration::from_secs(180));
            std::thread::sleep(Duration::from_millis(5));
        }
        if last == Some(Phase::Running) {
            c.send(Cmd::Stop);
            while c.snapshot().phase != Phase::Stopped {
                assert!(since.elapsed() < Duration::from_secs(240));
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    /// With a Basalt already running, started with the settings of MAGMA_TEST_CONFIG: what is seen while it restarts.
    #[test]
    #[ignore]
    fn real_restart() {
        let cfg = crate::config::load(std::path::Path::new(&std::env::var("MAGMA_TEST_CONFIG").unwrap())).unwrap();
        let c = Controller::new(cfg, Lang::Es, Arc::new(|| {}));
        let wait = |what: Phase| {
            let since = Instant::now();
            while c.snapshot().phase != what {
                assert!(since.elapsed() < Duration::from_secs(120), "no {:?}", c.snapshot().word(Lang::Es));
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        wait(Phase::Running);
        c.send(Cmd::Stop);
        c.send(Cmd::Start);
        let (since, mut seen) = (Instant::now(), vec![]);
        loop {
            let s = c.snapshot();
            let word = s.word(Lang::Es);
            if seen.last() != Some(&word) {
                println!("{:5.1} s  {word}", since.elapsed().as_secs_f64());
                seen.push(word);
            }
            assert!(!matches!(s.phase, Phase::Stopped | Phase::Error | Phase::Idle), "{:?}", s.message);
            if seen.len() > 1 && s.phase == Phase::Running {
                break;
            }
            assert!(since.elapsed() < Duration::from_secs(180));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!c.snapshot().restarting);
        // and stopping it is just that
        c.send(Cmd::Stop);
        wait(Phase::Stopping);
        assert_eq!(c.snapshot().word(Lang::Es), "Deteniendo…");
        wait(Phase::Stopped);
    }
}
