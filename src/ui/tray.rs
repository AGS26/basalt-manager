//! Tray icon (Windows). Its events arrive on the main thread, also between one update of the window and the
//! next, so everything that does not need the window is handled here: showing it, start/stop, copy…

use crate::controller::{Cmd, Controller, Phase};
use crate::i18n::{t, Lang};
use crate::platform;
use eframe::egui;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// "Quit and stop Basalt" requested from the tray: the window sees it on its next update.
pub static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);
/// Start a model for the first time, for which there is a question in the window.
pub static START_REQUESTED: AtomicBool = AtomicBool::new(false);
/// The same for opening the chat.
pub static CHAT_REQUESTED: AtomicBool = AtomicBool::new(false);
/// The chat has a file that is not saved: the app cannot just go away.
pub static UNSAVED: AtomicBool = AtomicBool::new(false);

struct TrayState {
    icon: TrayIcon,
    start_stop: MenuItem,
    chat: MenuItem,
    web: MenuItem,
    copy: MenuItem,
    quit: MenuItem,
    last: String,
}

/// Current UI language for the tray (it can change at run time from Settings; the event handlers read it here).
static LANG_EN: AtomicBool = AtomicBool::new(false);

pub fn set_lang(lang: Lang) {
    LANG_EN.store(lang == Lang::En, Ordering::SeqCst);
}

fn cur_lang() -> Lang {
    if LANG_EN.load(Ordering::SeqCst) { Lang::En } else { Lang::Es }
}

thread_local! {
    static TRAY: RefCell<Option<TrayState>> = const { RefCell::new(None) };
}

pub fn create(ctrl: Controller, ctx: egui::Context, hwnd: isize, lang: Lang) -> bool {
    set_lang(lang);
    let Some((rgba, w, h)) = super::decode_png(super::ICON_32) else {
        return false;
    };
    let Ok(icon) = Icon::from_rgba(rgba, w, h) else {
        return false;
    };

    let start_stop = MenuItem::with_id("startstop", t(lang, "start"), true, None);
    let chat = MenuItem::with_id("chat", t(lang, "chat"), false, None);
    let web = MenuItem::with_id("web", t(lang, "open_web"), true, None);
    let copy = MenuItem::with_id("copy", t(lang, "tray_copy_api"), true, None);
    let quit = MenuItem::with_id("quit", t(lang, "tray_quit"), true, None);
    let menu = Menu::new();
    let separator = PredefinedMenuItem::separator();
    if menu
        .append_items(&[&start_stop, &chat, &web, &copy, &separator, &quit])
        .is_err()
    {
        return false;
    }
    let Ok(tray) = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("Magma")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
    else {
        return false;
    };
    TRAY.with(|s| {
        *s.borrow_mut() = Some(TrayState {
            icon: tray,
            start_stop,
            chat,
            web,
            copy,
            quit,
            last: String::new(),
        })
    });

    let (c1, x1) = (ctrl.clone(), ctx.clone());
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        match e {
            // always opens it: if a click also hid it, the second one of a double click would undo the first
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } => platform::show_window(hwnd),
            TrayIconEvent::Enter { .. }
            | TrayIconEvent::Move { .. }
            | TrayIconEvent::Click { .. } => {}
            _ => return,
        }
        refresh(&c1);
        x1.request_repaint();
    }));

    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        let cfg = ctrl.config();
        let id: &MenuId = e.id();
        match id.0.as_str() {
            "startstop" => match ctrl.phase() {
                Phase::Running | Phase::Starting | Phase::Idle => ctrl.send(Cmd::Stop),
                Phase::Stopped | Phase::Error if cfg.is_new(&cfg.model) => START_REQUESTED.store(true, Ordering::SeqCst),
                Phase::Stopped | Phase::Error => ctrl.send(Cmd::Start),
                Phase::Stopping | Phase::Testing => {}
            },
            "chat" => CHAT_REQUESTED.store(true, Ordering::SeqCst),
            "web" => {
                platform::open(&format!("{}/", cfg.base_url()));
            }
            "copy" => {
                platform::copy_text(&format!("{}/v1", cfg.shared_url()));
            }
            "quit" => {
                if ctrl.phase().active() || UNSAVED.load(Ordering::SeqCst) {
                    // the window shows up, stops Basalt and closes itself
                    QUIT_REQUESTED.store(true, Ordering::SeqCst);
                    platform::show_window(hwnd);
                } else {
                    remove();
                    crate::attach::forget_pasted();
                    std::process::exit(0);
                }
            }
            _ => {}
        }
        ctx.request_repaint();
    }));
    true
}

/// Tooltip and menu texts for the current state. Cheap: it only touches the icon if something changed.
pub fn refresh(ctrl: &Controller) {
    let lang = cur_lang();
    let snap = ctrl.snapshot();
    let cfg = ctrl.config();
    let word = snap.word(lang);
    let tip = if snap.phase.active() {
        format!("Basalt — {word}\n{}", cfg.shared_url().trim_start_matches("http://"))
    } else {
        format!("Basalt — {word}")
    };
    let key = format!("{tip}|{:?}|{:?}", snap.phase, lang);
    TRAY.with(|s| {
        let mut s = s.borrow_mut();
        let Some(st) = s.as_mut() else { return };
        if st.last == key {
            return;
        }
        st.last = key;
        let _ = st.icon.set_tooltip(Some(&tip));
        st.chat.set_enabled(snap.phase == Phase::Running);
        st.web.set_text(t(lang, "open_web"));
        st.copy.set_text(t(lang, "tray_copy_api"));
        let (label, enabled) = match snap.phase {
            Phase::Stopped | Phase::Error => (t(lang, "start"), true),
            Phase::Stopping => (t(lang, "stopping_btn"), false),
            Phase::Testing => (t(lang, "test_running"), false),
            _ => (t(lang, "stop"), true),
        };
        st.start_stop.set_text(label);
        st.start_stop.set_enabled(enabled);
        st.quit.set_text(if snap.phase.active() {
            t(lang, "tray_quit_stop")
        } else {
            t(lang, "tray_quit")
        });
    });
}

/// Removes the icon (so no ghost icon is left behind on exit).
pub fn remove() {
    TRAY.with(|s| drop(s.borrow_mut().take()));
}
