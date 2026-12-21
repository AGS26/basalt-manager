//! An HTTP response, a process match and API access are independent observations.

use super::{api, just_now, phase_of, Config, Health, Instant, Phase};
use crate::launcher::PinnedListener;
use std::sync::{mpsc, Arc};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Identity {
    #[default]
    Offline,
    Pending,
    Unverified,
    Verified,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyWarning {
    #[default]
    None,
    Missing,
    Rejected,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Server {
    pub identity: Identity,
    pub model_unknown: bool,
    pub generation: u64,
    pub key_warning: KeyWarning,
    pub managed_child: bool,
}

impl Server {
    pub fn allows_chat(self, phase: Phase) -> bool {
        self.identity == Identity::Verified && !self.model_unknown && matches!(phase, Phase::Running | Phase::Idle)
    }
}

// Private to the worker. Never publish credentials or include them in diagnostics.
#[derive(PartialEq)]
struct Query {
    address: String,
    folder: String,
    executable: String,
    configured_model: String,
    model: Option<String>,
    phase: Phase,
    key: Option<String>,
}

type Reply = Result<(), api::MetadataError>;

#[derive(Default)]
pub(super) struct Monitor {
    server: Server,
    pin: Option<Arc<PinnedListener>>,
    query: Option<Query>,
    pending: Option<mpsc::Receiver<Reply>>,
    retried: bool,
    uncertain_since: Option<Instant>,
}

impl Monitor {
    pub(super) fn chat_succeeded(&mut self, generation: u64) {
        if self.server.generation == generation {
            self.server.key_warning = KeyWarning::None;
            // A late models 401 cannot overrule the chat's own answer.
            self.pending = None;
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.query.is_some()
    }

    pub(super) fn current(&self, cfg: &Config) -> bool {
        self.query.as_ref().is_some_and(|q| q.key == cfg.api_key())
            && self.pin.as_ref().is_some_and(|pin| pin.current())
    }

    pub(super) fn observe(
        &mut self, cfg: &Config, h: &Health, pin: Option<PinnedListener>, prev: Phase,
        child: Option<u32>, exited: bool, recent: bool,
    ) -> (Phase, Server) {
        let identity = if !h.reachable {
            Identity::Offline
        } else if pin.is_some() {
            Identity::Verified
        } else if child.is_some_and(|pid| possible_child(cfg.port(), pid)) {
            // Bound uncertainty from the first inconclusive observation, even after launch.
            // A loading response from an unknown server must never renew it.
            self.uncertain_since.get_or_insert_with(Instant::now);
            if just_now(self.uncertain_since) { Identity::Pending } else { Identity::Unverified }
        } else {
            Identity::Unverified
        };
        if child.is_none() || pin.is_some() {
            self.uncertain_since = None;
        }
        let foreign_loading = pin.is_none() && (h.starting || h.loading == Some(true));
        let phase = if identity == Identity::Pending && matches!(prev, Phase::Running | Phase::Idle) {
            // Keep the display steady. Only a fresh pin can enable the query below.
            prev
        } else if pin.is_none() && (child.is_some() || exited || (prev == Phase::Error && foreign_loading)) {
            phase_of(&Health::default(), prev, child.is_some(), exited, recent)
        } else {
            phase_of(h, prev, child.is_some(), exited, recent)
        };
        let query = (pin.is_some() && h.loaded.is_some() && matches!(phase, Phase::Running | Phase::Idle))
            .then(|| Query {
                address: cfg.base_url(),
                folder: cfg.basalt_dir.clone(),
                executable: cfg.executable.clone(),
                configured_model: cfg.model.clone(),
                model: h.model.clone(),
                phase,
                key: cfg.api_key(),
            });
        // current() also checks the original handle/pidfd. Equal numeric PIDs do not suffice.
        let continuous = pin.is_some() && self.pin.as_ref().is_some_and(|old| old.current());
        self.pin = pin.map(Arc::new);
        self.server.managed_child = child.is_some();
        self.server.model_unknown = identity == Identity::Verified && phase == Phase::Running && h.loaded.is_none();
        self.update_access(identity, query, continuous);
        (phase, self.server)
    }

    fn update_access(&mut self, identity: Identity, query: Option<Query>, continuous: bool) {
        if (identity == Identity::Verified && !continuous) || identity != self.server.identity || query != self.query {
            self.server.identity = identity;
            self.server.generation = self.server.generation.wrapping_add(1);
            self.server.key_warning = KeyWarning::None;
            self.query = query;
            // Each generation has a private return channel. Dropping the old receiver
            // discards even a late reply from the same model on the same port.
            self.pending = None;
            self.retried = false;
            self.ask();
        } else if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(reply) => self.accept(reply),
                Err(mpsc::TryRecvError::Disconnected) => self.accept(Err(api::MetadataError::Unavailable)),
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    fn ask(&mut self) {
        let (Some(pin), Some(query)) = (&self.pin, &self.query) else { return };
        let (tx, rx) = mpsc::channel();
        let pin = pin.clone();
        let key = query.key.clone();
        self.pending = Some(rx);
        let _ = std::thread::Builder::new().name("basalt-models".into()).spawn(move || {
            let _ = tx.send(api::models(&pin, key.as_deref()).map(|_| ()));
        });
    }

    fn accept(&mut self, reply: Reply) {
        use api::MetadataError::{Http, Unavailable};
        self.pending = None;
        match reply {
            Err(Http(401)) => {
                self.server.key_warning = if self.query.as_ref().is_some_and(|q| q.key.is_some()) {
                    KeyWarning::Rejected
                } else {
                    KeyWarning::Missing
                };
            }
            Err(Unavailable | Http(408 | 429 | 500..=599)) if !self.retried => {
                self.retried = true;
                self.ask();
            }
            _ => {}
        }
    }
}

/// Only a hint for the loading indicator, never permission to send or stop.
/// Windows can put a Python redirector between the launcher and the listener.
fn possible_child(port: u16, child: u32) -> bool {
    let Some(mut pid) = crate::platform::listener_pid(port) else { return true };
    if pid == child { return true; }
    let processes = crate::platform::processes();
    for _ in 0..2 {
        let Some(p) = processes.iter().find(|p| p.pid == pid) else { return true };
        pid = p.ppid;
        if pid == child { return true; }
        if pid == 0 { return false; }
    }
    false
}
