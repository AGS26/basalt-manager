//! Icon in the tray: what its menu says and what each thing does. How it is shown is of each system (`windows.rs`, `linux.rs`).

use crate::controller::{Cmd, Controller, Phase, Snapshot};
use crate::i18n::{t, Lang};
use crate::platform;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use self::linux::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;

/// "Quit and stop Basalt" requested from the tray: the window sees it on its next update.
pub static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);
/// The UI (or Linux tray loop) checks the selected model and release before starting.
pub static START_REQUESTED: AtomicBool = AtomicBool::new(false);
/// The same for opening the chat.
pub static CHAT_REQUESTED: AtomicBool = AtomicBool::new(false);
/// The chat has a file that is not saved: the app cannot just go away.
pub static UNSAVED: AtomicBool = AtomicBool::new(false);

/// Current UI language for the tray (it can change at run time from Settings; the event handlers read it here).
static LANG_EN: AtomicBool = AtomicBool::new(false);

pub fn set_lang(lang: Lang) {
    LANG_EN.store(lang == Lang::En, Ordering::SeqCst);
}

fn cur_lang() -> Lang {
    if LANG_EN.load(Ordering::SeqCst) { Lang::En } else { Lang::Es }
}

/// What can be chosen in the menu.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Order {
    StartStop,
    Chat,
    Web,
    Copy,
    Quit,
}

/// What is left to do after an order.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Then {
    Nothing,
    /// The window has to be seen.
    Show,
    /// Nothing keeps the app.
    Quit,
}

fn obey(ctrl: &Controller, order: Order) -> Then {
    let snap = ctrl.snapshot();
    match order {
        Order::StartStop => match snap.phase {
            // nothing here may stop a server that Magma could not verify and did not start
            _ if snap.foreign() => {}
            Phase::Running | Phase::Starting | Phase::Idle => ctrl.send(Cmd::Stop),
            Phase::Stopped | Phase::Error => START_REQUESTED.store(true, Ordering::SeqCst),
            Phase::Stopping | Phase::Testing => {}
        },
        Order::Chat => CHAT_REQUESTED.store(true, Ordering::SeqCst),
        Order::Web => {
            platform::open(&format!("{}/", ctrl.config().base_url()));
        }
        Order::Copy => {
            platform::copy_text(&format!("{}/v1", ctrl.config().shared_url()));
        }
        Order::Quit => {
            let then = quit(stops_on_quit(&snap), UNSAVED.load(Ordering::SeqCst));
            if then == Then::Show {
                QUIT_REQUESTED.store(true, Ordering::SeqCst);
            }
            return then;
        }
    }
    Then::Nothing
}

/// Quitting stops Basalt too. A server that Magma could not verify and did not start is left alone.
fn stops_on_quit(snap: &Snapshot) -> bool {
    snap.phase.active() && !snap.foreign()
}

/// With something to stop or to save, the window shows up, sees to it and closes itself.
fn quit(active: bool, unsaved: bool) -> Then {
    if active || unsaved {
        Then::Show
    } else {
        Then::Quit
    }
}

/// The texts of the icon for a state of Basalt, and what can be chosen in its menu.
#[derive(Clone, PartialEq, Debug)]
struct Look {
    /// What is said over the icon.
    tip: String,
    start_stop: (&'static str, bool),
    chat: (&'static str, bool),
    web: &'static str,
    copy: &'static str,
    quit: &'static str,
}

impl Look {
    fn of(ctrl: &Controller) -> Look {
        Look::from(&ctrl.snapshot(), &ctrl.config().shared_url(), cur_lang())
    }

    fn from(snap: &Snapshot, url: &str, lang: Lang) -> Look {
        let mut tip = format!("Basalt — {}", snap.word(lang));
        if snap.phase.active() {
            tip += &format!("\n{}", url.trim_start_matches("http://"));
        }
        Look {
            tip,
            start_stop: match snap.phase {
                Phase::Stopped | Phase::Error => (t(lang, "start"), true),
                Phase::Stopping => (t(lang, "stopping_btn"), false),
                Phase::Testing => (t(lang, "test_running"), false),
                _ => (t(lang, "stop"), !snap.foreign()),
            },
            chat: (t(lang, "chat"), snap.can_chat()),
            web: t(lang, "open_web"),
            copy: t(lang, "tray_copy_api"),
            quit: t(lang, if stops_on_quit(snap) { "tray_quit_stop" } else { "tray_quit" }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    /// With Basalt stopped, and a port where nothing answers.
    #[test]
    fn the_menu_with_basalt_stopped() {
        let mut cfg = Config::default();
        cfg.options.iter_mut().filter(|o| o.key == "port").for_each(|o| o.value = "9".into());
        let ctrl = Controller::new(cfg, Lang::En, std::sync::Arc::new(|| {}));
        let look = Look::of(&ctrl);
        assert!(!look.tip.contains('\n') && look.start_stop.1 && !look.chat.1, "{look:?}");
        assert_eq!(look.start_stop.0, t(cur_lang(), "start"));
        assert_eq!(look.quit, t(cur_lang(), "tray_quit"));
        assert_eq!(obey(&ctrl, Order::StartStop), Then::Nothing);
        assert!(START_REQUESTED.swap(false, Ordering::SeqCst), "resolve the offer before sending Start");
        assert_eq!(obey(&ctrl, Order::Chat), Then::Nothing);
        assert!(CHAT_REQUESTED.swap(false, Ordering::SeqCst), "the window opens it");
        // what has to be asked or stopped first needs the window
        assert_eq!([(false, false), (true, false), (false, true)].map(|(active, unsaved)| quit(active, unsaved)), [Then::Quit, Then::Show, Then::Show]);
    }

    /// A server that answers but is not verified as the configured Basalt: quit only, no stop and no chat, unless Magma
    /// started it itself (its own child can still be stopped).
    #[test]
    fn the_menu_with_an_unverified_server() {
        use crate::controller::server::{Identity, Server};
        let snap = |phase, identity, managed_child| Snapshot {
            phase,
            server: Server { identity, managed_child, ..Default::default() },
            ..Default::default()
        };
        for lang in [Lang::Es, Lang::En] {
            for phase in [Phase::Starting, Phase::Running, Phase::Idle] {
                let foreign = snap(phase, Identity::Unverified, false);
                let look = Look::from(&foreign, "http://127.0.0.1:8090", lang);
                assert!(look.tip.starts_with(&format!("Basalt — {}\n", t(lang, "unverified"))), "{look:?}");
                assert_eq!((look.start_stop, look.chat.1, look.quit), ((t(lang, "stop"), false), false, t(lang, "tray_quit")));
                assert!(!stops_on_quit(&foreign));
                let child = snap(phase, Identity::Unverified, true);
                let look = Look::from(&child, "http://127.0.0.1:8090", lang);
                assert_eq!((look.start_stop.1, look.chat.1, look.quit), (true, false, t(lang, "tray_quit_stop")), "{phase:?}");
                assert!(stops_on_quit(&child));
            }
            // verified, and while it is still being found out (Magma's own start): as before
            for identity in [Identity::Verified, Identity::Pending] {
                let look = Look::from(&snap(Phase::Running, identity, identity == Identity::Pending), "http://127.0.0.1:8090", lang);
                assert_eq!((look.start_stop, look.chat.1, look.quit), ((t(lang, "stop"), true), true, t(lang, "tray_quit_stop")));
                assert!(look.tip.starts_with(&format!("Basalt — {}\n", t(lang, "running"))));
            }
            // Basalt answers without saying whether a model is loaded
            let mut unknown = snap(Phase::Running, Identity::Verified, false);
            unknown.server.model_unknown = true;
            let look = Look::from(&unknown, "http://127.0.0.1:8090", lang);
            assert!(look.tip.starts_with(&format!("Basalt — {}\n", t(lang, "state_unknown"))) && look.chat.1);
        }
    }
}
