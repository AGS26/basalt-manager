//! The icon of the tray on Linux (StatusNotifierItem, through D-Bus). Only where the window can be hidden with it: Plasma with
//! Wayland. What is chosen arrives in the thread of `ksni`; the window, or what waits without one, sees it when it wakes up.

use super::{obey, Look, Order, Then, QUIT_REQUESTED};
use crate::controller::Controller;
use crate::platform;
use crate::ui::desktop;
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use ksni::{MenuItem, OfflineReason, ToolTip};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

struct Icon {
    ctrl: Controller,
    look: Look,
    pictures: Vec<ksni::Icon>,
}

/// With what it shows now.
static TRAY: Mutex<Option<(Handle<Icon>, Look)>> = Mutex::new(None);

fn tray() -> MutexGuard<'static, Option<(Handle<Icon>, Look)>> {
    TRAY.lock().unwrap_or_else(|e| e.into_inner())
}

/// In a thread of its own: the panel may not be there yet if the user has just signed in, and it takes its time to answer.
pub fn create(ctrl: Controller) {
    if !platform::wayland::is_plasma() {
        return;
    }
    let make = move || {
        for _ in 0..10 {
            let look = Look::of(&ctrl);
            let icon = Icon { ctrl: ctrl.clone(), look: look.clone(), pictures: pictures() };
            platform::set_tray(true); // (it says so itself when there is no panel)
            match icon.assume_sni_available(true).spawn() {
                Ok(handle) => {
                    *tray() = Some((handle, look));
                    desktop::wake(); // with what has changed meanwhile
                    return;
                }
                Err(_) => platform::set_tray(false),
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    };
    let _ = std::thread::Builder::new().name("tray".into()).spawn(make);
}

/// Tooltip and menu texts for the current state. Cheap: it only touches the icon if something changed.
pub fn refresh(ctrl: &Controller) {
    let look = Look::of(ctrl);
    if let Some((handle, last)) = tray().as_mut().filter(|t| t.1 != look) {
        *last = look.clone();
        handle.update(|icon| icon.look = look);
    }
}

/// Removes the icon. (Not from its own thread)
pub fn remove() {
    let made = tray().take();
    if let Some((handle, _)) = made {
        handle.shutdown().wait();
    }
    platform::set_tray(false);
}

/// The icon in two sizes, for panels of one height and another: ARGB, from the most significant byte.
fn pictures() -> Vec<ksni::Icon> {
    let small = crate::ui::decode_png(crate::ui::ICON_32);
    let large = crate::ui::decode_png(crate::ui::ICON_256).map(|(rgba, w, h)| (quarter(&rgba, w as usize), w / 4, h / 4));
    let argb = |(rgba, w, h): (Vec<u8>, u32, u32)| {
        let data = rgba.chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
        ksni::Icon { width: w as i32, height: h as i32, data }
    };
    [small, large].into_iter().flatten().map(argb).collect()
}

/// A picture four times smaller: the average of each square, where what is seen more counts more.
fn quarter(rgba: &[u8], width: usize) -> Vec<u8> {
    let height = rgba.len() / 4 / width;
    let mut out = Vec::with_capacity(rgba.len() / 16);
    for (y, x) in (0..height / 4).flat_map(|y| (0..width / 4).map(move |x| (y * 4, x * 4))) {
        let mut sum = [0u32; 4];
        for at in (0..16).map(|i| ((y + i / 4) * width + x + i % 4) * 4) {
            let alpha = rgba[at + 3] as u32;
            (0..3).for_each(|c| sum[c] += rgba[at + c] as u32 * alpha);
            sum[3] += alpha;
        }
        out.extend((0..3).map(|c| (sum[c] / sum[3].max(1)) as u8));
        out.push((sum[3] / 16) as u8);
    }
    out
}

/// None: the icon itself, which always opens the window (if a click also hid it, the second one of a double click would undo
/// the first).
fn chosen(ctrl: &Controller, order: Option<Order>) {
    // what lets a window come to the front; it can arrive a little after the click
    let token = (0..20).find_map(|i| {
        std::thread::sleep(Duration::from_millis(if i > 0 { 2 } else { 0 }));
        ksni::current_xdg_activation_token()
    });
    platform::keep_token(token);
    match order.map_or(Then::Show, |o| obey(ctrl, o)) {
        Then::Nothing => {}
        Then::Show => platform::ask_to_show(),
        Then::Quit => QUIT_REQUESTED.store(true, Ordering::SeqCst),
    }
    desktop::wake();
}

impl ksni::Tray for Icon {
    fn id(&self) -> String {
        crate::ui::APP_ID.into()
    }

    fn title(&self) -> String {
        "Magma".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.pictures.clone()
    }

    fn tool_tip(&self) -> ToolTip {
        let (title, rest) = self.look.tip.split_once('\n').unwrap_or((&self.look.tip, ""));
        ToolTip { title: title.into(), description: rest.into(), ..Default::default() }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        chosen(&self.ctrl, None);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let item = |(label, enabled): (&str, bool), order: Order| {
            let activate = Box::new(move |icon: &mut Self| chosen(&icon.ctrl, Some(order)));
            StandardItem { label: label.into(), enabled, activate, ..Default::default() }.into()
        };
        let look = &self.look;
        vec![
            item(look.start_stop, Order::StartStop),
            item(look.chat, Order::Chat),
            item((look.web, true), Order::Web),
            item((look.copy, true), Order::Copy),
            MenuItem::Separator,
            item((look.quit, true), Order::Quit),
        ]
    }

    fn watcher_online(&self) {
        platform::set_tray(true);
    }

    fn watcher_offline(&self, _reason: OfflineReason) -> bool {
        platform::set_tray(false);
        true // it comes back with the panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_in_two_sizes() {
        let sizes: Vec<_> = pictures().iter().map(|p| (p.width, p.height, p.data.len())).collect();
        assert_eq!(sizes, [(32, 32, 4096), (64, 64, 16384)]);
        // half of the square is red and the rest cannot be seen: red, half transparent
        let half: Vec<u8> = (0..16).flat_map(|i| if i % 4 < 2 { [200, 0, 0, 255] } else { [0, 99, 99, 0] }).collect();
        assert_eq!(quarter(&half, 4), [200, 0, 0, 127]);
    }
}
