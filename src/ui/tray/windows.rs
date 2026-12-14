//! The icon of the tray on Windows. Its events arrive on the main thread, also between one update of the window and the
//! next, so everything that does not need the window is handled here: showing it, start/stop, copy…

use super::{Look, Order, Then};
use crate::controller::Controller;
use crate::i18n::Lang;
use crate::platform;
use eframe::egui;
use std::cell::RefCell;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

struct TrayState {
    icon: TrayIcon,
    start_stop: MenuItem,
    chat: MenuItem,
    web: MenuItem,
    copy: MenuItem,
    quit: MenuItem,
    last: Option<Look>,
}

thread_local! {
    static TRAY: RefCell<Option<TrayState>> = const { RefCell::new(None) };
}

pub fn create(ctrl: Controller, ctx: egui::Context, hwnd: isize, lang: Lang) -> bool {
    super::set_lang(lang);
    let Some((rgba, w, h)) = crate::ui::decode_png(crate::ui::ICON_32) else {
        return false;
    };
    let Ok(icon) = Icon::from_rgba(rgba, w, h) else {
        return false;
    };

    let look = Look::of(&ctrl);
    let start_stop = MenuItem::with_id("startstop", look.start_stop.0, true, None);
    let chat = MenuItem::with_id("chat", look.chat.0, false, None);
    let web = MenuItem::with_id("web", look.web, true, None);
    let copy = MenuItem::with_id("copy", look.copy, true, None);
    let quit = MenuItem::with_id("quit", look.quit, true, None);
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
    platform::draw_after_menus(tray.window_handle() as isize);
    TRAY.with(|s| {
        *s.borrow_mut() = Some(TrayState {
            icon: tray,
            start_stop,
            chat,
            web,
            copy,
            quit,
            last: None,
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
        let order = match e.id().0.as_str() {
            "startstop" => Order::StartStop,
            "chat" => Order::Chat,
            "web" => Order::Web,
            "copy" => Order::Copy,
            "quit" => Order::Quit,
            _ => return,
        };
        match super::obey(&ctrl, order) {
            Then::Nothing => {}
            Then::Show => platform::show_window(hwnd),
            Then::Quit => {
                hide();
                crate::attach::forget_pasted();
                std::process::exit(0);
            }
        }
        ctx.request_repaint();
    }));
    true
}

/// Tooltip and menu texts for the current state. Cheap: it only touches the icon if something changed.
pub fn refresh(ctrl: &Controller) {
    let look = Look::of(ctrl);
    TRAY.with(|s| {
        let mut s = s.borrow_mut();
        let Some(st) = s.as_mut() else { return };
        if st.last.as_ref() == Some(&look) {
            return;
        }
        let _ = st.icon.set_tooltip(Some(&look.tip));
        st.chat.set_enabled(look.chat.1);
        st.web.set_text(look.web);
        st.copy.set_text(look.copy);
        st.start_stop.set_text(look.start_stop.0);
        st.start_stop.set_enabled(look.start_stop.1);
        st.quit.set_text(look.quit);
        st.last = Some(look);
    });
}

/// The same as `remove`, from inside the menu, just before the end: what was chosen in it is still in use, and to undo the menu
/// there is a panic of `muda` (the app crashed instead of closing). So only the icon goes away.
fn hide() {
    TRAY.with(|s| {
        if let Some(st) = s.borrow_mut().take() {
            let _ = st.icon.set_visible(false);
            std::mem::forget(st);
        }
    });
}

/// Removes the icon (so no ghost icon is left behind on exit).
pub fn remove() {
    TRAY.with(|s| drop(s.borrow_mut().take()));
}
