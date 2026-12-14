//! Icon in the tray: what its menu says and what each thing does. How it is shown is of each system (`windows.rs`, `linux.rs`).

use crate::controller::{Cmd, Controller, Phase};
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
/// Start a model for the first time, for which there is a question in the window.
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
    let cfg = ctrl.config();
    match order {
        Order::StartStop => match ctrl.phase() {
            Phase::Running | Phase::Starting | Phase::Idle => ctrl.send(Cmd::Stop),
            Phase::Stopped | Phase::Error if cfg.is_new(&cfg.model) => START_REQUESTED.store(true, Ordering::SeqCst),
            Phase::Stopped | Phase::Error => ctrl.send(Cmd::Start),
            Phase::Stopping | Phase::Testing => {}
        },
        Order::Chat => CHAT_REQUESTED.store(true, Ordering::SeqCst),
        Order::Web => {
            platform::open(&format!("{}/", cfg.base_url()));
        }
        Order::Copy => {
            platform::copy_text(&format!("{}/v1", cfg.shared_url()));
        }
        Order::Quit => {
            let then = quit(ctrl.phase().active(), UNSAVED.load(Ordering::SeqCst));
            if then == Then::Show {
                QUIT_REQUESTED.store(true, Ordering::SeqCst);
            }
            return then;
        }
    }
    Then::Nothing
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
        let lang = cur_lang();
        let snap = ctrl.snapshot();
        let mut tip = format!("Basalt — {}", snap.word(lang));
        if snap.phase.active() {
            tip += &format!("\n{}", ctrl.config().shared_url().trim_start_matches("http://"));
        }
        Look {
            tip,
            start_stop: match snap.phase {
                Phase::Stopped | Phase::Error => (t(lang, "start"), true),
                Phase::Stopping => (t(lang, "stopping_btn"), false),
                Phase::Testing => (t(lang, "test_running"), false),
                _ => (t(lang, "stop"), true),
            },
            chat: (t(lang, "chat"), snap.phase == Phase::Running),
            web: t(lang, "open_web"),
            copy: t(lang, "tray_copy_api"),
            quit: t(lang, if snap.phase.active() { "tray_quit_stop" } else { "tray_quit" }),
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
        assert_eq!(obey(&ctrl, Order::Chat), Then::Nothing);
        assert!(CHAT_REQUESTED.swap(false, Ordering::SeqCst), "the window opens it");
        // what has to be asked or stopped first needs the window
        assert_eq!([(false, false), (true, false), (false, true)].map(|(active, unsaved)| quit(active, unsaved)), [Then::Quit, Then::Show, Then::Show]);
    }
}
