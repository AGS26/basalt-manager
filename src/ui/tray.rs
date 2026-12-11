//! Tray icon (Windows). Its events arrive on the main thread even while the window is hidden (when egui
//! does not call update), so everything that does not need the window is handled here: showing it, start/stop, copy…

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

struct TrayState {
    icon: TrayIcon,
    open: MenuItem,
    start_stop: MenuItem,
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

    let open = MenuItem::with_id("open", t(lang, "tray_open"), true, None);
    let start_stop = MenuItem::with_id("startstop", t(lang, "start"), true, None);
    let web = MenuItem::with_id("web", t(lang, "open_web"), true, None);
    let copy = MenuItem::with_id("copy", t(lang, "tray_copy_api"), true, None);
    let quit = MenuItem::with_id("quit", t(lang, "tray_quit"), true, None);
    let menu = Menu::new();
    let sep1 = PredefinedMenuItem::separator();
    let sep2 = PredefinedMenuItem::separator();
    if menu
        .append_items(&[&open, &sep1, &start_stop, &web, &copy, &sep2, &quit])
        .is_err()
    {
        return false;
    }
    let Ok(tray) = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("Basalt")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
    else {
        return false;
    };
    TRAY.with(|s| {
        *s.borrow_mut() = Some(TrayState {
            icon: tray,
            open,
            start_stop,
            web,
            copy,
            quit,
            last: String::new(),
        })
    });

    let (c1, x1) = (ctrl.clone(), ctx.clone());
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        match e {
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } => {
                if platform::window_visible(hwnd) {
                    if c1.phase().active() {
                        platform::hide_window(hwnd);
                    }
                } else {
                    platform::show_window(hwnd);
                }
            }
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
            "open" => platform::show_window(hwnd),
            "startstop" => match ctrl.phase() {
                Phase::Running | Phase::Starting | Phase::Idle => ctrl.send(Cmd::Stop),
                Phase::Stopped | Phase::Error => ctrl.send(Cmd::Start),
                Phase::Stopping | Phase::Testing => {}
            },
            "web" => {
                platform::open(&format!("{}/", cfg.base_url()));
            }
            "copy" => {
                platform::copy_text(&format!("{}/v1", cfg.base_url()));
            }
            "quit" => {
                if ctrl.phase().active() {
                    // the window shows up, stops Basalt and closes itself
                    QUIT_REQUESTED.store(true, Ordering::SeqCst);
                    platform::show_window(hwnd);
                } else {
                    remove();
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
    let word = match snap.phase {
        Phase::Stopped => t(lang, "stopped").to_string(),
        Phase::Starting => match snap.health.percent {
            Some(p) => format!("{} {p:.0} %", t(lang, "starting")),
            None => format!("{}…", t(lang, "starting")),
        },
        Phase::Running => t(lang, "running").to_string(),
        Phase::Idle => t(lang, "idle").to_string(),
        Phase::Stopping => t(lang, "stopping").to_string(),
        Phase::Error => t(lang, "error").to_string(),
        Phase::Testing => format!(
            "{} {:.0} %",
            t(lang, "testing"),
            snap.test.as_ref().map_or(0.0, |x| x.0 * 100.0)
        ),
    };
    let tip = if snap.phase.active() {
        format!("Basalt — {word}\n{}:{}", cfg.host(), cfg.port())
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
        st.open.set_text(t(lang, "tray_open"));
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
