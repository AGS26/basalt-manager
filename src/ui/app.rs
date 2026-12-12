//! The window: header, status, main button, /v1/status data, launch settings, footer with Auto/Test and the
//! gear that switches to the settings view (Advanced, Installation and About tabs).

use super::*;
use crate::api;
use crate::config::{self, Config};
use crate::controller::{Cmd, Controller, Phase, Snapshot};
use crate::i18n::{t, Lang};
use crate::platform;
use crate::updater::{self, Updater};
use eframe::egui::{self, Align, Color32, CursorIcon, Layout, RichText, Sense, Stroke, Vec2};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum SettingsTab {
    Advanced,
    Install,
    About,
}

struct EditPaths {
    basalt_dir: String,
    model: String,
    dll_dirs: String,
    log_dir: String,
}

pub struct BasaltApp {
    ctrl: Controller,
    upd: Updater,
    cfg_path: PathBuf,
    cfg: Config,
    lang: Lang,
    #[cfg_attr(not(windows), allow(dead_code))]
    hwnd: Option<isize>,
    translucent: bool,
    icon: Option<egui::TextureHandle>,
    edit: Option<EditPaths>,
    show_notice: bool,
    /// Settings view (footer gear) instead of the normal content.
    view_settings: bool,
    tab: SettingsTab,
    quitting: bool,
    quit_stops: Option<u32>,
    allow_close: bool,
    copied: Option<(String, Instant)>,
    save_error: Option<String>,
    /// Last test_done seen (to save the test result only once).
    last_test_done: u32,
    snapshot: Option<PathBuf>,
    started: Instant,
    shot_sent: bool,
}

impl BasaltApp {
    pub fn new(cc: &eframe::CreationContext<'_>, snapshot: Option<PathBuf>) -> Self {
        let cfg_path = config::config_path();
        let (cfg, load_error) = match config::load(&cfg_path) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(e)),
        };
        let lang = Lang::from_pref(&cfg.ui.language);

        // HWND (Windows): to show/hide from the tray and for the window chrome
        #[allow(unused_mut)]
        let mut hwnd = None;
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = cc.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    hwnd = Some(w.hwnd.get());
                }
            }
        }
        let translucent = apply_backdrop(cc, &cfg.ui.backdrop);
        if let Some(h) = hwnd {
            #[cfg(windows)]
            {
                platform::dark_title_bar(h);
                platform::borderless_chrome(h);
            }
            let _ = h;
        }
        super::theme(&cc.egui_ctx, translucent);

        let icon = decode_png(ICON_256).map(|(rgba, w, h)| {
            let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
            cc.egui_ctx
                .load_texture("basalt-icon", img, egui::TextureOptions::LINEAR)
        });

        let ctx = cc.egui_ctx.clone();
        let ctrl = Controller::new(
            cfg.clone(),
            lang,
            std::sync::Arc::new(move || ctx.request_repaint()),
        );

        let ctx = cc.egui_ctx.clone();
        let upd = Updater::new(std::sync::Arc::new(move || ctx.request_repaint()));
        if snapshot.is_some() {
            #[cfg(debug_assertions)]
            updater::demo(&upd);
        } else if updater::SUPPORTED && cfg.ui.check_updates {
            upd.check();
        }

        #[cfg(windows)]
        if snapshot.is_none() {
            if let Some(h) = hwnd {
                super::tray::create(ctrl.clone(), cc.egui_ctx.clone(), h, lang);
            }
        }

        BasaltApp {
            ctrl,
            upd,
            cfg_path,
            cfg,
            lang,
            hwnd,
            translucent,
            icon,
            edit: None,
            show_notice: false,
            // `--settings [advanced|install|about]`: open straight into the settings view
            view_settings: std::env::args().any(|a| a == "--settings"),
            tab: match std::env::args()
                .skip_while(|a| a != "--settings")
                .nth(1)
                .as_deref()
            {
                Some("install") => SettingsTab::Install,
                Some("about") => SettingsTab::About,
                _ => SettingsTab::Advanced,
            },
            quitting: false,
            quit_stops: None,
            allow_close: false,
            copied: None,
            save_error: load_error,
            snapshot,
            started: Instant::now(),
            shot_sent: false,
            last_test_done: 0,
        }
    }

    fn t(&self, key: &str) -> &'static str {
        t(self.lang, key)
    }

    fn save(&mut self) {
        self.save_error = config::save(&self.cfg_path, &self.cfg).err();
        self.ctrl.send(Cmd::SetConfig(self.cfg.clone()));
    }

    /// Changes the UI language at run time ("auto" | "es" | "en"): window, tray and controller messages.
    fn set_language(&mut self, pref: &str) {
        self.cfg.ui.language = pref.to_string();
        self.lang = Lang::from_pref(pref);
        #[cfg(windows)]
        super::tray::set_lang(self.lang);
        self.save();
    }

    // (option_label / choice_label / field_label are free functions below: they are used while the options are
    // borrowed mutably)
}

fn pick(lang: Lang, (es, en): (&'static str, &'static str)) -> String {
    (if lang == Lang::Es { es } else { en }).to_string()
}

/// Label of an option: the built-in one in the current language for known options whose JSON label is one of the
/// standard labels (in any language); a custom label from the JSON is kept as is.
fn option_label(lang: Lang, o: &crate::config::LaunchOption) -> String {
    match crate::i18n::standard_label(&o.key) {
        Some((es, en)) if o.label.is_empty() || o.label == es || o.label == en => pick(lang, (es, en)),
        _ => o.label.clone(),
    }
}

/// Label of a choice, translated when it is a standard one (e.g. "Sin drafter" / "No drafter").
fn choice_label(lang: Lang, c: &crate::config::Choice) -> String {
    let shown = if c.label.is_empty() { c.value.clone() } else { c.label.clone() };
    match crate::i18n::standard_choice_label(&c.value) {
        Some((es, en)) if shown == es || shown == en => pick(lang, (es, en)),
        _ => shown,
    }
}

/// Label of a status field, translated when it is a standard one.
fn field_label(lang: Lang, f: &crate::config::StatusField) -> String {
    match crate::i18n::standard_field_label(&f.path) {
        Some((es, en)) if f.label == es || f.label == en => pick(lang, (es, en)),
        _ => f.label.clone(),
    }
}

impl BasaltApp {

    fn hide_to_tray(&mut self) {
        #[cfg(windows)]
        if let Some(h) = self.hwnd {
            platform::hide_window(h);
        }
    }
}

/// Windows 11 Acrylic/Mica backdrop. Returns whether the window ends up translucent.
fn apply_backdrop(cc: &eframe::CreationContext<'_>, mode: &str) -> bool {
    #[cfg(windows)]
    {
        let ok = match mode {
            "mica" => window_vibrancy::apply_mica(cc, Some(true)).is_ok(),
            "acrylic" => window_vibrancy::apply_acrylic(cc, Some((14, 17, 20, 150))).is_ok(),
            _ => false,
        };
        return ok;
    }
    #[allow(unreachable_code)]
    {
        let _ = (cc, mode);
        false
    }
}

// ------------------------------------------------------------------------------------------------ drawing helpers

/// Inner margin of the cards.
const CARD_MARGIN: f32 = 14.0;

fn card(translucent: bool) -> egui::Frame {
    egui::Frame::default()
        .fill(if translucent {
            alpha(PANEL, 240)
        } else {
            PANEL
        })
        .stroke(Stroke::new(1.0f32, LINE))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::same(CARD_MARGIN as i8))
}

fn phase_color(p: Phase) -> Color32 {
    match p {
        Phase::Stopped => FG3,
        Phase::Error => ERROR,
        _ => ACCENT,
    }
}

/// Status dot with a glow; it pulses while loading or stopping.
fn status_dot(ui: &mut egui::Ui, phase: Phase, time: f64) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
    let c = rect.center();
    let col = phase_color(phase);
    let p = ui.painter();
    let pulse = matches!(phase, Phase::Starting | Phase::Stopping);
    let k = if pulse {
        0.55 + 0.45 * (time * 4.0).sin() as f32
    } else {
        1.0
    };
    if phase != Phase::Stopped {
        p.circle_filled(c, 10.0, alpha(col, (24.0 * k) as u8));
        p.circle_filled(c, 7.5, alpha(col, (55.0 * k) as u8));
    }
    p.circle_filled(
        c,
        4.5,
        if pulse {
            alpha(col, (120.0 + 135.0 * k) as u8)
        } else {
            col
        },
    );
}

/// Wide button: orange fill (primary) or outlined (secondary).
fn big_button(ui: &mut egui::Ui, text: &str, primary: bool, enabled: bool) -> egui::Response {
    let size = Vec2::new(ui.available_width(), 40.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let hover = enabled && resp.hovered();
    let p = ui.painter();
    let (fill, stroke, fg) = match (primary, enabled) {
        (_, false) => (alpha(RAISED, 120), Stroke::new(1.0f32, LINE), FG3),
        (true, true) => (
            if hover {
                Color32::from_rgb(0xff, 0x8d, 0x5a)
            } else {
                ACCENT
            },
            Stroke::NONE,
            ON_ACCENT,
        ),
        (false, true) => (
            if hover {
                alpha(ACCENT, 30)
            } else {
                alpha(PANEL, 140)
            },
            Stroke::new(1.0f32, if hover { ACCENT } else { alpha(ACCENT, 115) }),
            FG,
        ),
    };
    p.rect_filled(rect, 7.0, fill);
    if stroke != Stroke::NONE {
        p.rect_stroke(rect, 7.0, stroke, egui::StrokeKind::Inside);
    }
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        semibold(15.0),
        fg,
    );
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Diagnostics: with the BASALT_MANAGER_DEBUG variable set, every mouse button event that reaches egui is logged to
/// %TEMP%\basalt-manager-debug.log with its position and the layer under the pointer. If a click is missing here, it
/// never reached the window (e.g. another window was on top).
fn debug_log_pointer(ctx: &egui::Context) {
    if std::env::var_os("BASALT_MANAGER_DEBUG").is_none() {
        return;
    }
    let lines: Vec<String> = ctx.input(|i| {
        i.raw
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::PointerButton { pos, pressed, .. } => Some(format!(
                    "{:.2} button pressed={pressed} pos=({:.0},{:.0}) screen={:?}",
                    i.time,
                    pos.x,
                    pos.y,
                    i.screen_rect.size()
                )),
                _ => None,
            })
            .collect()
    });
    if lines.is_empty() {
        return;
    }
    let layer = ctx
        .input(|i| i.pointer.interact_pos())
        .and_then(|p| ctx.layer_id_at(p));
    let path = std::env::temp_dir().join("basalt-manager-debug.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write;
        for l in lines {
            let _ = writeln!(
                f,
                "{l} layer={layer:?} wants_pointer={}",
                ctx.wants_pointer_input()
            );
        }
    }
}

/// Progress bar the size of the main button: fills with orange from left to right. Clickable (cancel).
fn progress_button(ui: &mut egui::Ui, text: &str, fraction: f32) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, 7.0, alpha(RAISED, 150));
    let fill = egui::Rect::from_min_max(
        rect.min,
        egui::pos2(
            rect.left() + rect.width() * fraction.clamp(0.0, 1.0),
            rect.bottom(),
        ),
    );
    if fill.width() > 1.0 {
        p.rect_filled(
            fill,
            7.0,
            if resp.hovered() {
                Color32::from_rgb(0xff, 0x8d, 0x5a)
            } else {
                ACCENT
            },
        );
    }
    p.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0f32, alpha(ACCENT, 140)),
        egui::StrokeKind::Inside,
    );
    // two-colour text: dark over the filled part, light over the empty part
    let galley = |c: Color32| {
        ui.painter()
            .layout_no_wrap(text.to_string(), semibold(15.0), c)
    };
    let pos = rect.center() - galley(FG).size() / 2.0;
    ui.painter()
        .with_clip_rect(fill)
        .galley(pos, galley(ON_ACCENT), ON_ACCENT);
    let rest = egui::Rect::from_min_max(egui::pos2(fill.right(), rect.top()), rect.max);
    ui.painter()
        .with_clip_rect(rest)
        .galley(pos, galley(FG), FG);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[derive(Clone, Copy, PartialEq)]
enum WinButton {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn toggle_maximized(ctx: &egui::Context) {
    let maximized = ctx.input(|i| i.viewport().maximized).unwrap_or(false);
    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
}

/// Drawn window button (minimize, maximize/restore, close) in the app's style; close turns red.
fn window_button(ui: &mut egui::Ui, kind: WinButton) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(42.0, 30.0), Sense::click());
    let hover = resp.hovered();
    let p = ui.painter();
    if hover {
        let fill = if kind == WinButton::Close { Color32::from_rgb(0xc4, 0x2b, 0x1c) } else { alpha(RAISED, 170) };
        p.rect_filled(rect, 0.0, fill);
    }
    let col = if hover { FG } else { FG2 };
    let s = Stroke::new(1.0f32, col);
    let c = rect.center();
    match kind {
        WinButton::Minimize => {
            p.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(5.0, 0.0)], s);
        }
        WinButton::Maximize => {
            p.rect_stroke(egui::Rect::from_center_size(c, Vec2::splat(9.0)), 1.0, s, egui::StrokeKind::Inside);
        }
        WinButton::Restore => {
            p.rect_stroke(egui::Rect::from_center_size(c + Vec2::new(-1.5, 1.5), Vec2::splat(8.0)), 1.0, s, egui::StrokeKind::Inside);
            p.line_segment([c + Vec2::new(-3.5, -3.5), c + Vec2::new(4.5, -3.5)], s);
            p.line_segment([c + Vec2::new(4.5, -3.5), c + Vec2::new(4.5, 4.5)], s);
        }
        WinButton::Close => {
            p.line_segment([c + Vec2::new(-5.0, -5.0), c + Vec2::new(5.0, 5.0)], s);
            p.line_segment([c + Vec2::new(-5.0, 5.0), c + Vec2::new(5.0, -5.0)], s);
        }
    }
    resp
}

/// Update indicator, left of the window buttons: an arrow (a new version can be downloaded), a thin progress line in the
/// same place and, once downloaded, a word that restarts into the new version. Returns whether it was clicked.
fn update_indicator(ui: &mut egui::Ui, lang: Lang, state: &updater::State, can_restart: bool) -> bool {
    use updater::State;
    let hover_fill = |ui: &egui::Ui, resp: &egui::Response| {
        if resp.hovered() {
            ui.painter().rect_filled(resp.rect, 0.0, alpha(RAISED, 170));
        }
    };
    match state {
        State::Available(r, error) => {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(42.0, 30.0), Sense::click());
            hover_fill(ui, &resp);
            let (c, s) = (rect.center(), Stroke::new(1.6f32, ACCENT));
            let p = ui.painter();
            p.line_segment([c + Vec2::new(0.0, -6.0), c + Vec2::new(0.0, 2.5)], s);
            p.line_segment([c + Vec2::new(-3.8, -1.2), c + Vec2::new(0.0, 2.6)], s);
            p.line_segment([c + Vec2::new(3.8, -1.2), c + Vec2::new(0.0, 2.6)], s);
            p.line_segment([c + Vec2::new(-5.5, 6.0), c + Vec2::new(5.5, 6.0)], s);
            let mut tip = format!("{} {}. {}", t(lang, "upd_available"), r.version, t(lang, "upd_click_download"));
            if let Some(e) = error {
                tip = format!("{}: {e}\n{tip}", t(lang, "upd_failed"));
            }
            resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
        }
        State::Downloading(r, f) => {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(42.0, 30.0), Sense::hover());
            let line = egui::Rect::from_center_size(rect.center(), Vec2::new(30.0, 2.0));
            ui.painter().rect_filled(line, 1.0, RAISED);
            let done = egui::Rect::from_min_size(line.min, Vec2::new(line.width() * f.clamp(0.0, 1.0), line.height()));
            ui.painter().rect_filled(done, 1.0, ACCENT);
            resp.on_hover_text(format!("{} {}: {:.0} %", t(lang, "upd_downloading"), r.version, f * 100.0));
            false
        }
        State::Ready(r) => {
            let text = t(lang, "upd_restart_short");
            let col = if can_restart { ACCENT } else { FG3 };
            let galley = ui.painter().layout_no_wrap(text.to_string(), semibold(12.5), col);
            let size = Vec2::new(galley.size().x + 20.0, 30.0);
            let (rect, resp) = ui.allocate_exact_size(size, if can_restart { Sense::click() } else { Sense::hover() });
            if can_restart {
                hover_fill(ui, &resp);
            }
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, col);
            let tip = if can_restart { "upd_restart_hint" } else { "upd_wait" };
            let resp = resp.on_hover_text(format!("{} {}. {}", t(lang, "upd_ready"), r.version, t(lang, tip)));
            can_restart && resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
        }
        _ => false,
    }
}

/// Resize edges (the window has no Windows frame): resize cursor near the edge and, on press, the system's native
/// resize.
fn resize_edges(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().maximized).unwrap_or(false) {
        return;
    }
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let r = ctx.screen_rect();
    const M: f32 = 5.0;
    let (l, rt, t, b) = (p.x - r.left() < M, r.right() - p.x < M, p.y - r.top() < M, r.bottom() - p.y < M);
    use egui::ResizeDirection as D;
    let (dir, cursor) = match (l, rt, t, b) {
        (true, _, true, _) => (D::NorthWest, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (D::NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (D::SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (D::SouthEast, CursorIcon::ResizeNwSe),
        (true, _, _, _) => (D::West, CursorIcon::ResizeHorizontal),
        (_, true, _, _) => (D::East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (D::North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (D::South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

/// Section title inside a card.
fn section(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).font(semibold(13.5)).color(FG));
    ui.add_space(2.0);
}

/// Tab: text with an orange underline when active.
fn tab_button(ui: &mut egui::Ui, text: &str, active: bool) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), semibold(13.5), FG);
    let size = Vec2::new(galley.size().x + 20.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let col = if active {
        FG
    } else if resp.hovered() {
        FG2
    } else {
        FG3
    };
    if resp.hovered() && !active {
        ui.painter().rect_filled(rect, 6.0, alpha(RAISED, 90));
    }
    ui.painter().text(
        rect.center() - Vec2::new(0.0, 2.0),
        egui::Align2::CENTER_CENTER,
        text,
        semibold(13.5),
        col,
    );
    if active {
        let y = rect.bottom() - 2.0;
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + 8.0, y),
                egui::pos2(rect.right() - 8.0, y),
            ],
            Stroke::new(2.0f32, ACCENT),
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Selectable "pill" option (context limit).
fn chip(ui: &mut egui::Ui, text: &str, selected: bool) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), egui::FontId::monospace(12.5), FG);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 22.0, 26.0), Sense::click());
    let (fill, stroke, fg) = if selected {
        (alpha(ACCENT, 40), Stroke::new(1.0f32, ACCENT), FG)
    } else if resp.hovered() {
        (
            alpha(RAISED, 140),
            Stroke::new(1.0f32, alpha(ACCENT, 110)),
            FG,
        )
    } else {
        (alpha(PANEL, 120), Stroke::new(1.0f32, LINE), FG2)
    };
    ui.painter().rect_filled(rect, 13.0, fill);
    ui.painter()
        .rect_stroke(rect, 13.0, stroke, egui::StrokeKind::Inside);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::monospace(12.5),
        fg,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Button with a minimalist drawn gear (no font dependency). Orange while the settings view is open.
fn gear_button(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 26.0), Sense::click());
    let hover = resp.hovered();
    let p = ui.painter();
    p.rect_filled(
        rect,
        6.0,
        if active {
            alpha(ACCENT, 40)
        } else if hover {
            alpha(RAISED, 140)
        } else {
            alpha(PANEL, 120)
        },
    );
    p.rect_stroke(
        rect,
        6.0,
        Stroke::new(
            1.0f32,
            if active {
                ACCENT
            } else if hover {
                alpha(ACCENT, 110)
            } else {
                LINE
            },
        ),
        egui::StrokeKind::Inside,
    );
    let col = if active || hover { ACCENT } else { FG2 };
    let c = rect.center();
    let stroke = Stroke::new(1.6f32, col);
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::TAU / 8.0;
        let dir = Vec2::new(a.cos(), a.sin());
        p.line_segment([c + dir * 5.2, c + dir * 7.6], Stroke::new(2.4f32, col));
    }
    p.circle_stroke(c, 5.0, stroke);
    p.circle_stroke(c, 1.9, Stroke::new(1.3f32, col));
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Small outlined button.
fn small_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    let b = egui::Button::new(
        RichText::new(text)
            .size(12.5)
            .color(if enabled { FG } else { FG3 }),
    )
    .fill(alpha(PANEL, 120))
    .stroke(Stroke::new(1.0f32, LINE))
    .corner_radius(6.0);
    let r = ui.add_enabled(enabled, b);
    if enabled {
        r.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        r
    }
}

/// "?" button that opens an explanation of the setting. Lines starting with "• " are shown as bullets, with the part
/// before ":" highlighted (the value) and the rest as the explanation.
fn help_button(ui: &mut egui::Ui, key: &str, title: &str, text: &str) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
    let hover = resp.hovered();
    let id = ui.make_persistent_id(("help", key));
    let open = ui.memory(|m| m.is_popup_open(id));
    let col = if hover || open { ACCENT } else { FG3 };
    ui.painter()
        .circle_stroke(rect.center(), 8.0, Stroke::new(1.2f32, col));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "?",
        semibold(11.5),
        col,
    );
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    let popup_rect = egui::popup_below_widget(
        ui,
        id,
        &resp,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_width(290.0);
            // left-aligned: the justified popup layout stretches the spaces between words
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                help_body(ui, title, text)
            });
            ui.min_rect()
        },
    );
    // closes as soon as the pointer leaves the "?" and the popup (with a margin to cross the gap between them)
    if let Some(popup) = popup_rect {
        let bridge = egui::Rect::from_min_max(
            egui::pos2(rect.left() - 6.0, rect.top().min(popup.top())),
            egui::pos2(rect.right() + 6.0, rect.bottom().max(popup.bottom())),
        );
        let inside = ui.input(|i| i.pointer.hover_pos()).map_or(false, |p| {
            rect.expand(6.0).contains(p) || popup.expand(10.0).contains(p) || bridge.contains(p)
        });
        if !inside {
            ui.memory_mut(|m| m.close_popup());
        }
    }
}

/// Snapping slider: log scale between the smallest and largest `stops`; near one it snaps to it, and in between
/// it moves in steps of `step`. Orange while dragged, grey at rest. Returns true on release if the value changed.
fn snap_slider(
    ui: &mut egui::Ui,
    id_key: &str,
    value: &mut String,
    stops: &[u64],
    width: f32,
    enabled: bool,
    step: u64,
) -> bool {
    let (lo, hi) = (
        *stops.first().unwrap_or(&1) as f64,
        *stops.last().unwrap_or(&2) as f64,
    );
    let (llo, lhi) = (lo.max(1.0).log2(), hi.max(2.0).log2());
    let to_t = |v: f64| ((v.max(1.0).log2() - llo) / (lhi - llo)).clamp(0.0, 1.0) as f32;
    let current: f64 = value.trim().parse().unwrap_or(lo);

    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 26.0), sense);
    let track = egui::Rect::from_center_size(rect.center(), Vec2::new(width - 16.0, 4.0));
    let id = ui.make_persistent_id(("slider-start", id_key));
    let mut changed = false;

    if enabled && (resp.dragged() || resp.drag_started() || resp.clicked()) {
        if resp.drag_started() || resp.clicked() {
            ui.data_mut(|d| d.insert_temp(id, value.clone()));
        }
        if let Some(p) = resp.interact_pointer_pos() {
            let t = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
            let snap = stops
                .iter()
                .map(|s| (*s, to_t(*s as f64)))
                .find(|(_, st)| (st - t).abs() < 0.055);
            let v = match snap {
                Some((s, _)) => s,
                None => {
                    let raw = 2f64.powf(llo + (lhi - llo) * t as f64);
                    (((raw / step as f64).round() as u64) * step).clamp(lo as u64, hi as u64)
                }
            };
            *value = v.to_string();
        }
    }
    if resp.drag_stopped() || resp.clicked() {
        let before: Option<String> = ui.data_mut(|d| d.remove_temp(id));
        changed = before.map_or(true, |b| b != *value);
    }

    let active = enabled && (resp.dragged() || resp.is_pointer_button_down_on());
    let hover = enabled && resp.hovered();
    let t = to_t(value.trim().parse().unwrap_or(current));
    let knob = egui::pos2(track.left() + track.width() * t, track.center().y);
    let p = ui.painter();
    p.rect_filled(track, 2.0, alpha(RAISED, 220));
    let fill_col = if active {
        ACCENT
    } else if enabled {
        FG3
    } else {
        alpha(FG3, 110)
    };
    p.rect_filled(
        egui::Rect::from_min_max(track.left_top(), egui::pos2(knob.x, track.bottom())),
        2.0,
        fill_col,
    );
    for s in stops {
        let x = track.left() + track.width() * to_t(*s as f64);
        let c = if x <= knob.x + 0.5 {
            fill_col
        } else {
            alpha(FG3, 150)
        };
        p.circle_filled(egui::pos2(x, track.center().y), 2.2, c);
    }
    if active {
        p.circle_filled(knob, 11.0, alpha(ACCENT, 45));
    }
    let knob_col = if active {
        ACCENT
    } else if hover {
        FG
    } else if enabled {
        FG2
    } else {
        FG3
    };
    p.circle_filled(knob, 7.0, knob_col);
    p.circle_stroke(knob, 7.0, Stroke::new(1.0f32, alpha(BG, 200)));
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    changed
}

/// 131072 -> "128K", 1048576 -> "1M"
fn short_tokens(v: &str) -> String {
    match v.trim().parse::<u64>() {
        Ok(n) if n >= 1_048_576 && n % 1_048_576 == 0 => format!("{}M", n / 1_048_576),
        Ok(n) if n >= 1024 => format!("{}K", n / 1024),
        Ok(n) => n.to_string(),
        Err(_) => v.to_string(),
    }
}

fn help_body(ui: &mut egui::Ui, title: &str, text: &str) {
    ui.label(RichText::new(title).font(semibold(14.0)).color(FG));
    ui.add_space(2.0);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            ui.add_space(4.0);
        } else if let Some(rest) = line.strip_prefix("• ") {
            let (value, expl) = rest.split_once(':').unwrap_or((rest, ""));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("•  ").size(12.5).color(ACCENT));
                ui.label(RichText::new(value.trim()).size(12.5).color(FG));
                if !expl.is_empty() {
                    ui.label(
                        RichText::new(format!(": {}", expl.trim()))
                            .size(12.5)
                            .color(FG2),
                    );
                }
            });
        } else {
            ui.label(RichText::new(line).size(12.5).color(FG2));
        }
    }
}

/// Faint static contour lines (like the website background). They fade out towards the left so they do not
/// compete with the title.
fn contours(ui: &egui::Ui, rect: egui::Rect) {
    let p = ui.painter_at(rect);
    const N: usize = 72;
    for k in 0..7 {
        let kf = k as f32;
        let pt = |i: usize| {
            let u = i as f32 / N as f32;
            let x = rect.left() + rect.width() * u;
            let y = rect.top()
                + 8.0
                + kf * 8.5
                + 7.0 * (u * 6.3 + kf * 0.8).sin()
                + 4.0 * (u * 13.0 - kf * 1.7).sin() * (0.4 + u);
            (u, egui::pos2(x, y))
        };
        for i in 0..N {
            let (u, a) = pt(i);
            let (_, b) = pt(i + 1);
            let fade = ((u - 0.38) / 0.45).clamp(0.0, 1.0);
            let fade = fade * fade * (3.0 - 2.0 * fade);
            let al = ((14.0 + 26.0 * kf / 6.0) * fade) as u8;
            if al > 0 {
                p.line_segment([a, b], Stroke::new(1.0f32, alpha(ACCENT, al)));
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ eframe::App

impl eframe::App for BasaltApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.translucent {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            egui::Rgba::from(BG).to_array()
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let snap = self.ctrl.snapshot();
        let time = ctx.input(|i| i.time);
        debug_log_pointer(ctx);
        // new test result: it becomes Auto's recommendation (saved to the JSON)
        if snap.test_done != self.last_test_done {
            self.last_test_done = snap.test_done;
            if let Some(rec) = snap.test_result.clone() {
                self.cfg.auto = Some(rec);
                self.save();
            }
        }

        #[cfg(windows)]
        {
            super::tray::refresh(&self.ctrl);
            if super::tray::QUIT_REQUESTED.swap(false, std::sync::atomic::Ordering::SeqCst) {
                self.quitting = true;
            }
        }
        self.handle_snapshot(ctx);
        self.handle_quit(ctx, &snap);
        self.handle_close(ctx, &snap);

        // fixed header at the top (acts as the title bar; does not scroll with the content)
        egui::TopBottomPanel::top("titlebar")
            .show_separator_line(false)
            .frame(
                egui::Frame::default()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(egui::Margin { left: 16, right: 0, top: 0, bottom: 0 }),
            )
            .show(ctx, |ui| self.header(ui, &snap));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(egui::Margin { left: 16, right: 16, top: 6, bottom: 16 }),
            )
            .show(ctx, |ui| {
                if self.view_settings {
                    // settings view: tabs and the card outline stay fixed, only the card's content scrolls; the
                    // footer (gear) stays at the bottom
                    self.settings_view(ui, &snap);
                    ui.add_space(10.0);
                    self.footer(ui, &snap);
                    return;
                }
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        {
                            self.status_card(ui, &snap, time);
                            ui.add_space(10.0);
                            self.main_button(ui, &snap);
                            self.messages(ui, &snap);
                            if snap.phase == Phase::Running && self.cfg.ui.show_status {
                                ui.add_space(10.0);
                                self.data_card(ui, &snap);
                            }
                            if self.cfg.options.iter().any(|o| o.visible) {
                                ui.add_space(10.0);
                                self.settings_card(ui, &snap);
                            }
                        }
                        ui.add_space(10.0);
                        self.footer(ui, &snap);
                    });
            });

        self.windows(ctx);
        resize_edges(ctx);

        let fast = matches!(
            snap.phase,
            Phase::Starting | Phase::Stopping | Phase::Testing
        ) || self.copied.is_some()
            || matches!(self.upd.state(), updater::State::Downloading(..));
        ctx.request_repaint_after(if fast {
            Duration::from_millis(50)
        } else {
            Duration::from_millis(1000)
        });
    }
}

impl BasaltApp {
    fn handle_snapshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.snapshot.clone() else {
            return;
        };
        if !self.shot_sent && self.started.elapsed() > Duration::from_millis(2500) {
            self.shot_sent = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            if let Ok(f) = std::fs::File::create(&path) {
                let mut enc = png::Encoder::new(
                    std::io::BufWriter::new(f),
                    img.size[0] as u32,
                    img.size[1] as u32,
                );
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                if let Ok(mut w) = enc.write_header() {
                    let bytes: Vec<u8> = img
                        .pixels
                        .iter()
                        .flat_map(|c| c.to_srgba_unmultiplied())
                        .collect();
                    let _ = w.write_image_data(&bytes);
                }
            }
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// "Quit and stop Basalt": stop, wait and close.
    fn handle_quit(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        if !self.quitting {
            return;
        }
        if snap.phase.active() && self.quit_stops.is_none() {
            self.quit_stops = Some(snap.stops);
            if snap.phase == Phase::Testing {
                self.ctrl.cancel_test(); // the test stops Basalt itself when cancelled
            } else {
                self.ctrl.send(Cmd::Stop);
            }
        }
        let stopped_now = self.quit_stops.map_or(true, |n| snap.stops > n);
        if !snap.phase.active() && stopped_now {
            self.allow_close = true;
            #[cfg(windows)]
            super::tray::remove();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// X: with Basalt running, does what `ui.close_action` says (tray, stop or leave); with Basalt stopped, closes the app.
    fn handle_close(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.allow_close {
            return;
        }
        if self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose); // waits for the stop to finish
            return;
        }
        // with Basalt stopped the X always closes the app
        let action = if !snap.phase.active() {
            "leave"
        } else {
            match self.cfg.ui.close_action.as_str() {
                "stop" => "stop",
                // quitting without stopping cannot leave a test half done: this app runs the test
                "leave" if snap.phase == Phase::Testing => "stop",
                "leave" => "leave",
                _ if cfg!(windows) => "tray",
                _ => "leave", // no tray (Linux, for now)
            }
        };
        match action {
            "tray" => {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                if self.cfg.ui.tray_notice_shown {
                    self.hide_to_tray();
                } else {
                    self.show_notice = true;
                }
            }
            "stop" => {
                // same as the tray's "Quit and stop Basalt": stops Basalt and then closes itself
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.quitting = true;
                ctx.request_repaint();
            }
            _ => {
                // quit leaving Basalt running (it does not depend on the app: its output goes to its log)
                #[cfg(windows)]
                super::tray::remove();
            }
        }
    }

    /// Not in the middle of a start, a stop or a test: those belong to this process. A running Basalt does not, so it
    /// goes on serving while the app restarts.
    fn can_restart(&self, snap: &Snapshot) -> bool {
        !self.quitting && !matches!(snap.phase, Phase::Starting | Phase::Stopping | Phase::Testing)
    }

    /// Next step of an update: download it or, once downloaded, restart into it.
    fn advance_update(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        match self.upd.state() {
            updater::State::Available(..) => self.upd.download(),
            updater::State::Ready(_) if self.can_restart(snap) => {
                if self.upd.install().is_ok() {
                    self.allow_close = true;
                    #[cfg(windows)]
                    super::tray::remove();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            _ => {}
        }
    }

    /// Header = title bar: drag to move the window, double click to maximize, and it holds the window buttons
    /// at the top right (the window has no Windows frame).
    fn header(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let (rect, drag) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 74.0), Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        if drag.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            toggle_maximized(&ctx);
        }
        contours(ui, rect.expand2(Vec2::new(16.0, 0.0)));

        // window buttons in the top right corner
        let bw = 42.0;
        let buttons = egui::Rect::from_min_size(egui::pos2(rect.right() - 3.0 * bw, rect.top()), Vec2::new(3.0 * bw, 30.0));
        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(buttons).layout(Layout::right_to_left(Align::Min)));
        b.spacing_mut().item_spacing.x = 0.0;
        if window_button(&mut b, WinButton::Close).clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let maximized = ctx.input(|i| i.viewport().maximized).unwrap_or(false);
        if window_button(&mut b, if maximized { WinButton::Restore } else { WinButton::Maximize }).clicked() {
            toggle_maximized(&ctx);
        }
        if window_button(&mut b, WinButton::Minimize).clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        let left = egui::Rect::from_min_max(rect.min, egui::pos2(buttons.left(), buttons.bottom()));
        let mut u = ui.new_child(egui::UiBuilder::new().max_rect(left).layout(Layout::right_to_left(Align::Min)));
        if update_indicator(&mut u, self.lang, &self.upd.state(), self.can_restart(snap)) {
            self.advance_update(&ctx, snap);
        }

        let content = egui::Rect::from_min_max(rect.min + Vec2::new(0.0, 8.0), egui::pos2(buttons.left(), rect.bottom()));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let ui = &mut child;
        // labels must not capture the mouse (otherwise the window could not be dragged from them)
        ui.style_mut().interaction.selectable_labels = false;
        if let Some(icon) = &self.icon {
            ui.add(egui::Image::new(icon).fit_to_exact_size(Vec2::splat(34.0)));
        }
        ui.vertical(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new("Basalt").font(semibold(22.0)).color(FG));
            let (ver, warn) = match snap.probe.as_ref().and_then(|p| p.version.clone()) {
                Some(v) => {
                    let differs = crate::probe::parse_version(&v)
                        != crate::probe::parse_version(&self.cfg.tested_version)
                        && !self.cfg.tested_version.is_empty();
                    (v, differs)
                }
                None if snap.probing => (self.t("checking").to_string(), false),
                None => ("—".to_string(), false),
            };
            let mut line =
                RichText::new(format!("{ver}  ·  {}:{}", self.cfg.host(), self.cfg.port()))
                    .monospace()
                    .size(12.0)
                    .color(FG2);
            if warn {
                line = line.color(ACCENT);
            }
            let r = ui.label(line);
            if warn {
                r.on_hover_text(format!(
                    "{} ({} {})",
                    self.t("version_differs"),
                    self.t("tested_with"),
                    self.cfg.tested_version
                ));
            }
        });
    }

    // ------------------------------------------------------------------------------------ settings view (gear)

    fn settings_view(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (tab, key) in [
                (SettingsTab::Advanced, "tab_advanced"),
                (SettingsTab::Install, "tab_install"),
                (SettingsTab::About, "tab_about"),
            ] {
                if tab_button(ui, t(self.lang, key), self.tab == tab).clicked() && self.tab != tab {
                    self.tab = tab;
                    self.edit = None; // the installation tab reloads the configuration
                }
            }
        });
        ui.add_space(8.0);
        // the card fills the height left above the footer (gear row: 26 px + 10 px gap); its outline never moves
        let card_h = (ui.available_height() - 36.0).max(120.0);
        let inner_h = card_h - 2.0 * CARD_MARGIN - 2.0;
        let tab = self.tab;
        card(self.translucent).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(inner_h);
            egui::ScrollArea::vertical()
                .id_salt(("settings-tab", tab as u8))
                .auto_shrink([false, false])
                .max_height(inner_h)
                .show(ui, |ui| {
                    // keep the content clear of the floating scroll bar on the right
                    egui::Frame::default().inner_margin(egui::Margin { left: 0, right: 10, top: 0, bottom: 0 }).show(ui, |ui| {
                        match tab {
                            SettingsTab::Advanced => self.tab_advanced(ui),
                            SettingsTab::Install => self.tab_install(ui, snap),
                            SettingsTab::About => self.tab_about(ui, snap),
                        }
                    });
                });
        });
    }

    fn tab_advanced(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let mut changed = false;

        section(ui, t(lang, "menu_visible"));
        for o in self.cfg.options.iter_mut() {
            let label = option_label(lang, o);
            changed |= ui
                .checkbox(&mut o.visible, RichText::new(label).size(13.0).color(FG))
                .changed();
        }
        ui.horizontal(|ui| {
            if small_button(ui, t(lang, "show_all"), true).clicked() {
                self.cfg.options.iter_mut().for_each(|o| o.visible = true);
                changed = true;
            }
            if small_button(ui, t(lang, "hide_all"), true).clicked() {
                self.cfg.options.iter_mut().for_each(|o| o.visible = false);
                changed = true;
            }
        });

        // limit of each slider (context: 128K…1M; the real ceiling depends on the model and the memory)
        for o in self.cfg.options.iter_mut().filter(|o| o.widget == "slider") {
            let limits = o.limit_choices();
            if limits.is_empty() {
                continue;
            }
            ui.add_space(10.0);
            section(
                ui,
                &format!("{} {}", t(lang, "menu_limit"), option_label(lang, o).to_lowercase()),
            );
            let current: u64 = o.limit.trim().parse().unwrap_or(*limits.last().unwrap());
            ui.horizontal_wrapped(|ui| {
                for l in limits {
                    if chip(ui, &short_tokens(&l.to_string()), current == l).clicked()
                        && current != l
                    {
                        o.limit = l.to_string();
                        if o.value.trim().parse::<u64>().map_or(false, |v| v > l) {
                            o.value = l.to_string();
                        }
                        changed = true;
                    }
                }
            });
            ui.label(RichText::new(t(lang, "limit_note")).size(11.5).color(FG3));
        }

        ui.add_space(10.0);
        section(ui, t(lang, "sec_data"));
        changed |= ui
            .checkbox(
                &mut self.cfg.ui.show_status,
                RichText::new(t(lang, "menu_show_status"))
                    .size(13.0)
                    .color(FG),
            )
            .changed();

        // what the X does while Basalt runs (with Basalt stopped it always closes)
        ui.add_space(10.0);
        section(ui, t(lang, "sec_close"));
        for (value, title, desc) in [
            ("tray", "close_tray", "close_tray_desc"),
            ("stop", "close_stop", "close_stop_desc"),
            ("leave", "close_leave", "close_leave_desc"),
        ] {
            let selected = self.cfg.ui.close_action == value
                || (value == "tray" && !matches!(self.cfg.ui.close_action.as_str(), "stop" | "leave"));
            if ui.radio(selected, RichText::new(t(lang, title)).size(13.0).color(FG)).clicked() && !selected {
                self.cfg.ui.close_action = value.to_string();
                changed = true;
            }
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.add(egui::Label::new(RichText::new(t(lang, desc)).size(11.5).color(FG3)).wrap());
            });
        }

        if changed {
            self.save();
        }
    }

    fn tab_install(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.lang;
        if self.edit.is_none() {
            self.edit = Some(EditPaths {
                basalt_dir: self.cfg.basalt_dir.clone(),
                model: self.cfg.model.clone(),
                dll_dirs: self.cfg.env_path_prepend.join("\n"),
                log_dir: self.cfg.log_dir.clone(),
            });
        }
        let e = self.edit.as_mut().unwrap();
        let field = |ui: &mut egui::Ui, label: &str, value: &mut String, folder: bool| {
            ui.label(RichText::new(label).size(12.5).color(FG2));
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 80.0).max(120.0);
                ui.add(egui::TextEdit::singleline(value).desired_width(w));
                if small_button(ui, t(lang, "choose"), true).clicked() {
                    let picked = if folder {
                        rfd::FileDialog::new().pick_folder()
                    } else {
                        rfd::FileDialog::new()
                            .add_filter("Basalt", &["basalt"])
                            .pick_file()
                    };
                    if let Some(p) = picked {
                        *value = p.to_string_lossy().to_string();
                    }
                }
            });
        };
        section(ui, t(lang, "basalt_title"));
        field(ui, t(lang, "basalt_dir"), &mut e.basalt_dir, true);
        field(ui, t(lang, "model"), &mut e.model, false);
        ui.label(RichText::new(t(lang, "dll_dirs")).size(12.5).color(FG2));
        ui.add(
            egui::TextEdit::multiline(&mut e.dll_dirs)
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        field(ui, t(lang, "log_dir"), &mut e.log_dir, true);
        ui.add_space(6.0);
        match (&snap.probe, snap.probing) {
            (_, true) => {
                ui.label(RichText::new(t(lang, "checking")).size(12.5).color(FG2));
            }
            (Some(p), false) => {
                let exe = p
                    .executable
                    .as_ref()
                    .map(|x| x.to_string_lossy().to_string())
                    .unwrap_or_else(|| t(lang, "not_found").into());
                ui.label(
                    RichText::new(format!(
                        "{}: {}",
                        t(lang, "detected"),
                        p.version.clone().unwrap_or("—".into())
                    ))
                    .size(12.5)
                    .color(FG2),
                );
                ui.add(
                    egui::Label::new(RichText::new(exe).monospace().size(11.0).color(FG3))
                        .truncate(),
                );
                if snap.problems.is_empty() {
                    ui.label(RichText::new(t(lang, "all_ok")).size(12.5).color(ACCENT));
                }
                for pr in &snap.problems {
                    ui.label(RichText::new(format!("• {pr}")).size(12.0).color(ERROR));
                }
            }
            _ => {}
        }
        ui.add_space(6.0);
        let dirty = e.basalt_dir.trim() != self.cfg.basalt_dir
            || e.model.trim() != self.cfg.model
            || e.log_dir.trim() != self.cfg.log_dir
            || e.dll_dirs
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect::<Vec<_>>()
                != self.cfg.env_path_prepend;
        if big_button(ui, t(lang, "save"), true, dirty && !snap.phase.active()).clicked() {
            let e = self.edit.take().unwrap();
            if e.basalt_dir.trim() != self.cfg.basalt_dir {
                self.cfg.executable.clear();
            }
            self.cfg.basalt_dir = e.basalt_dir.trim().to_string();
            self.cfg.model = e.model.trim().to_string();
            self.cfg.env_path_prepend = e
                .dll_dirs
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect();
            self.cfg.log_dir = e.log_dir.trim().to_string();
            self.save();
            self.ctrl.send(Cmd::Probe);
        }
        if snap.phase.active() {
            ui.label(
                RichText::new(t(lang, "install_locked"))
                    .size(11.5)
                    .color(FG3),
            );
        }

        // language: applied at once (no Save needed), independent of the system language
        ui.add_space(14.0);
        section(ui, t(lang, "sec_language"));
        let current = match self.cfg.ui.language.as_str() {
            "es" => "es",
            "en" => "en",
            _ => "auto",
        };
        let mut pick: Option<&str> = None;
        ui.horizontal_wrapped(|ui| {
            for (value, label) in [("auto", t(lang, "lang_auto")), ("es", "Español"), ("en", "English")] {
                if chip(ui, label, current == value).clicked() && current != value {
                    pick = Some(value);
                }
            }
        });
        if let Some(v) = pick {
            self.set_language(v);
        }
    }

    fn tab_about(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.lang;
        ui.horizontal(|ui| {
            if let Some(icon) = &self.icon {
                ui.add(egui::Image::new(icon).fit_to_exact_size(Vec2::splat(28.0)));
            }
            ui.label(
                RichText::new(format!("Basalt Manager {}", env!("CARGO_PKG_VERSION")))
                    .font(semibold(16.0))
                    .color(FG),
            );
        });
        ui.add_space(4.0);
        ui.label(RichText::new(t(lang, "about_app")).size(12.5).color(FG2));
        ui.hyperlink("https://github.com/AGS26");
        if updater::SUPPORTED {
            ui.add_space(10.0);
            section(ui, t(lang, "sec_updates"));
            self.updates(ui, snap);
        }
        ui.add_space(10.0);
        section(ui, "Basalt");
        ui.label(RichText::new(t(lang, "about_basalt")).size(12.5).color(FG2));
        ui.hyperlink("https://basaltllm.com");
        ui.add_space(10.0);
        section(ui, t(lang, "sec_files"));
        ui.horizontal_wrapped(|ui| {
            if small_button(ui, t(lang, "menu_logs"), true).clicked() {
                let dir = self.cfg.log_dir();
                let _ = std::fs::create_dir_all(&dir);
                platform::open(&dir.to_string_lossy());
            }
            if small_button(ui, t(lang, "menu_config"), true).clicked() {
                if !self.cfg_path.is_file() {
                    self.save();
                }
                platform::open(&self.cfg_path.to_string_lossy());
            }
        });
        ui.add(
            egui::Label::new(
                RichText::new(self.cfg_path.to_string_lossy())
                    .monospace()
                    .size(11.0)
                    .color(FG3),
            )
            .truncate(),
        );
    }

    /// Updates of the app: state, the next step and the check at startup.
    fn updates(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        use updater::State;
        let lang = self.lang;
        let state = self.upd.state();
        let can_restart = self.can_restart(snap);
        let line = |ui: &mut egui::Ui, text: String, col: Color32| {
            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(col)).wrap());
        };
        let mut advance = false;
        match &state {
            State::Idle => {}
            State::Checking => line(ui, t(lang, "checking").into(), FG2),
            State::UpToDate => line(ui, t(lang, "upd_latest").into(), FG2),
            State::CheckFailed(e) => line(ui, format!("{}: {e}", t(lang, "upd_check_failed")), ERROR),
            State::Available(r, error) => {
                line(ui, format!("{} {}", t(lang, "upd_available"), r.version), ACCENT);
                if let Some(e) = error {
                    line(ui, format!("{}: {e}", t(lang, "upd_failed")), ERROR);
                }
            }
            State::Downloading(r, f) => {
                line(ui, format!("{} {}: {:.0} %", t(lang, "upd_downloading"), r.version, f * 100.0), FG2)
            }
            State::Ready(r) => {
                line(ui, format!("{} {}", t(lang, "upd_ready"), r.version), ACCENT);
                if !can_restart {
                    line(ui, t(lang, "upd_wait").into(), FG3);
                }
            }
        }
        ui.horizontal_wrapped(|ui| match &state {
            State::Available(r, _) => {
                advance = small_button(ui, t(lang, "upd_download"), true).clicked();
                if small_button(ui, t(lang, "upd_notes"), true).clicked() {
                    platform::open(&r.page);
                }
            }
            State::Downloading(..) => {
                if small_button(ui, t(lang, "cancel"), true).clicked() {
                    self.upd.cancel();
                }
            }
            State::Ready(r) => {
                advance = small_button(ui, t(lang, "upd_restart"), can_restart).clicked();
                if small_button(ui, t(lang, "upd_notes"), true).clicked() {
                    platform::open(&r.page);
                }
            }
            _ => {
                if small_button(ui, t(lang, "upd_check"), state != State::Checking).clicked() {
                    self.upd.check();
                }
            }
        });
        let label = RichText::new(t(lang, "upd_at_start")).size(13.0).color(FG);
        if ui.checkbox(&mut self.cfg.ui.check_updates, label).changed() {
            self.save();
        }
        if advance {
            let ctx = ui.ctx().clone();
            self.advance_update(&ctx, snap);
        }
    }

    fn copy_row(&mut self, ui: &mut egui::Ui, label: &str, value: String) {
        ui.horizontal(|ui| {
            // fixed-width label column so both addresses line up
            let (r, _) = ui.allocate_exact_size(Vec2::new(70.0, 22.0), Sense::hover());
            ui.painter().text(
                r.left_center(),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(12.5),
                FG2,
            );
            ui.label(RichText::new(&value).monospace().color(FG));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let done = self.copied.as_ref().map_or(false, |(v, at)| {
                    *v == value && at.elapsed() < Duration::from_millis(1500)
                });
                if small_button(
                    ui,
                    if done {
                        self.t("copied")
                    } else {
                        self.t("copy")
                    },
                    true,
                )
                .clicked()
                {
                    platform::copy_text(&value);
                    self.copied = Some((value.clone(), Instant::now()));
                }
            });
        });
    }

    fn status_card(&mut self, ui: &mut egui::Ui, snap: &Snapshot, time: f64) {
        card(self.translucent).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                status_dot(ui, snap.phase, time);
                let word = match snap.phase {
                    Phase::Starting => match snap.health.percent {
                        Some(p) => format!("{} {p:.0} %", self.t("starting")),
                        None => format!("{}…", self.t("starting")),
                    },
                    Phase::Stopped => self.t("stopped").into(),
                    Phase::Running => self.t("running").into(),
                    Phase::Idle => self.t("idle").into(),
                    Phase::Stopping => self.t("stopping").into(),
                    Phase::Error => self.t("error").into(),
                    Phase::Testing => format!(
                        "{} {:.0} %",
                        self.t("testing"),
                        snap.test.as_ref().map_or(0.0, |x| x.0 * 100.0)
                    ),
                };
                ui.label(RichText::new(word).font(semibold(16.0)).color(
                    if snap.phase == Phase::Error {
                        ERROR
                    } else {
                        FG
                    },
                ));
            });
            ui.add_space(4.0);
            let base = self.cfg.base_url();
            let up = matches!(snap.phase, Phase::Running | Phase::Idle | Phase::Starting);
            ui.add_enabled_ui(true, |ui| {
                if !up {
                    ui.style_mut().visuals.override_text_color = Some(FG3);
                }
                self.copy_row(ui, self.t("address"), format!("{base}/"));
                self.copy_row(ui, self.t("api"), format!("{base}/v1"));
            });
            if let Some((_, label)) = snap.test.as_ref().filter(|x| !x.1.is_empty()) {
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(RichText::new(label).monospace().size(11.5).color(FG3))
                        .truncate(),
                );
            } else if let (true, Some(line)) = (
                matches!(snap.phase, Phase::Starting | Phase::Error),
                &snap.log_line,
            ) {
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(RichText::new(line).monospace().size(11.5).color(FG3))
                        .truncate(),
                );
            }
        });
    }

    fn main_button(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        if snap.phase == Phase::Testing {
            let f = snap.test.as_ref().map_or(0.0, |x| x.0);
            // the status and % are already in the card above: the bar only says what clicking it does
            let r = progress_button(ui, self.t("test_stop"), f);
            if r.clicked() {
                self.ctrl.cancel_test();
            }
            return;
        }
        let (text, primary, enabled) = match snap.phase {
            Phase::Stopped | Phase::Error => (self.t("start"), true, !snap.probing),
            Phase::Starting => (self.t("stop"), false, true),
            Phase::Running | Phase::Idle => (self.t("stop"), false, true),
            Phase::Stopping | Phase::Testing => (self.t("stopping_btn"), false, false),
        };
        if big_button(ui, text, primary, enabled && !self.quitting).clicked() {
            self.ctrl.send(if primary { Cmd::Start } else { Cmd::Stop });
        }
    }

    fn messages(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        if let Some((err, text)) = &snap.message {
            ui.add_space(6.0);
            ui.label(
                RichText::new(text)
                    .size(12.5)
                    .color(if *err { ERROR } else { FG2 }),
            );
        }
        if !snap.phase.active() && !snap.problems.is_empty() && !snap.probing {
            ui.add_space(6.0);
            for p in &snap.problems {
                ui.label(RichText::new(format!("• {p}")).size(12.5).color(ACCENT));
            }
        }
        if let Some((v, path)) = snap.probe.as_ref().and_then(|p| p.newer.first()).cloned() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("{}: {v}", self.t("newer_found")))
                        .size(12.5)
                        .color(ACCENT),
                );
                if small_button(ui, self.t("use"), !snap.phase.active()).clicked() {
                    self.switch_install(path);
                }
            });
        }
        if let Some(e) = &self.save_error {
            ui.label(RichText::new(e).size(12.0).color(ERROR));
        }
    }

    /// Switch to another Basalt folder: DLL folders that were inside the old one move to the new one if they
    /// exist there (otherwise the old ones are kept, since they still work).
    fn switch_install(&mut self, new_dir: PathBuf) {
        let old = PathBuf::from(&self.cfg.basalt_dir);
        let new_dir_s = new_dir.to_string_lossy().to_string();
        self.cfg.env_path_prepend = self
            .cfg
            .env_path_prepend
            .iter()
            .map(|p| {
                let pb = PathBuf::from(p);
                match pb.strip_prefix(&old) {
                    Ok(rest) if new_dir.join(rest).is_dir() => {
                        new_dir.join(rest).to_string_lossy().to_string()
                    }
                    _ => p.clone(),
                }
            })
            .collect();
        self.cfg.basalt_dir = new_dir_s;
        self.cfg.executable.clear();
        self.save();
    }

    fn data_card(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let Some(status) = &snap.status else { return };
        let comma = self.lang == Lang::Es;
        let lang = self.lang;
        card(self.translucent).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("data")
                .num_columns(2)
                .spacing([18.0, 6.0])
                .show(ui, |ui| {
                    for f in &self.cfg.status_fields {
                        ui.label(RichText::new(field_label(lang, f)).size(12.5).color(FG2));
                        ui.label(
                            RichText::new(api::format_field(status, f, comma))
                                .monospace()
                                .color(FG),
                        );
                        ui.end_row();
                    }
                });
        });
    }

    fn settings_card(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let locked = snap.phase.active();
        let flags = snap.probe.as_ref().and_then(|p| p.flags.clone());
        let mut changed = false;
        card(self.translucent).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(self.t("settings"))
                        .font(semibold(14.0))
                        .color(FG),
                );
                if locked {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(self.t("next_start")).size(11.5).color(FG3));
                    });
                }
            });
            ui.add_space(4.0);
            let cfg_view = self.cfg.clone();
            // Rows: label (width of the longest one) · control (all the remaining width) · fixed column on the right with
            // the "?" or the slider value, centred in that space (they do not move if the value changes length).
            const SIDE: f32 = 44.0;
            const GAP: f32 = 12.0;
            const ROW_H: f32 = 28.0;
            let lang = self.lang;
            let label_w = self
                .cfg
                .options
                .iter()
                .filter(|o| o.visible)
                .map(|o| {
                    ui.painter()
                        .layout_no_wrap(option_label(lang, o), egui::FontId::proportional(13.0), FG2)
                        .size()
                        .x
                })
                .fold(60.0f32, f32::max);
            let lang = self.lang;
            for o in self.cfg.options.iter_mut().filter(|o| o.visible) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (lr, _) = ui.allocate_exact_size(Vec2::new(label_w + GAP, ROW_H), Sense::hover());
                    ui.painter().text(
                        lr.left_center(),
                        egui::Align2::LEFT_CENTER,
                        option_label(lang, o),
                        egui::FontId::proportional(13.0),
                        FG2,
                    );
                    let w = (ui.available_width() - SIDE).max(80.0);
                    let stops = o.slider_stops();
                    let slider = o.widget == "slider" && stops.len() >= 2;
                    if slider {
                        changed |= snap_slider(ui, &o.key, &mut o.value, &stops, w, !locked, 4096);
                    } else {
                        ui.add_enabled_ui(!locked, |ui| {
                            if o.choices.is_empty() {
                                let r = ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut o.value));
                                changed |= r.lost_focus();
                            } else {
                                let current = o
                                    .choices
                                    .iter()
                                    .find(|c| c.value == o.value)
                                    .map(|c| choice_label(lang, c))
                                    .unwrap_or_else(|| o.value.clone());
                                egui::ComboBox::from_id_salt(&o.key)
                                    .selected_text(current)
                                    .width(w)
                                    .show_ui(ui, |ui| {
                                        for c in &o.choices {
                                            let label = choice_label(lang, c);
                                            changed |=
                                                ui.selectable_value(&mut o.value, c.value.clone(), label).changed();
                                        }
                                    });
                            }
                        });
                    }
                    // fixed right column: slider value or "?" centred between the end of the control and the edge
                    // of the card (the column plus the card's inner margin, which lies to its right)
                    let (side, _) = ui.allocate_exact_size(Vec2::new(SIDE, ROW_H), Sense::hover());
                    let side_center = side.center() + Vec2::new(CARD_MARGIN / 2.0, 0.0);
                    if slider {
                        ui.painter().text(
                            side_center,
                            egui::Align2::CENTER_CENTER,
                            short_tokens(&o.value),
                            egui::FontId::monospace(13.0),
                            if locked { FG3 } else { FG },
                        );
                    }
                    // help can be opened even while the settings are locked
                    let help = if o.help.trim().is_empty() {
                        crate::i18n::option_help(lang, &o.key).to_string()
                    } else {
                        o.help.clone()
                    };
                    if !help.is_empty() && !o.hide_help && !slider {
                        let mut c = ui.new_child(
                            egui::UiBuilder::new().max_rect(egui::Rect::from_center_size(side_center, Vec2::splat(20.0))),
                        );
                        help_button(&mut c, &o.key, &option_label(lang, o), &help);
                    }
                });
                // notices under the control, aligned with it
                let note = if cfg_view.option_supported(o, flags.as_ref()) == Some(false) {
                    Some((t(lang, "unsupported").to_string(), ACCENT))
                } else if !o.note.is_empty() {
                    Some((o.note.clone(), FG3))
                } else {
                    None
                };
                if let Some((text, col)) = note {
                    ui.horizontal(|ui| {
                        ui.add_space(label_w + GAP);
                        ui.label(RichText::new(text).size(11.5).color(col));
                    });
                }
                ui.add_space(4.0);
            }
        });
        if changed {
            self.save();
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.horizontal(|ui| {
            // in the settings view the footer only has the gear (to go back)
            if !self.view_settings {
                let up = matches!(snap.phase, Phase::Running | Phase::Idle);
                if small_button(ui, self.t("open_web"), up).clicked() {
                    platform::open(&format!("{}/", self.cfg.base_url()));
                }
                let log = snap.log_path.clone();
                if small_button(ui, self.t("view_log"), log.is_some()).clicked() {
                    if let Some(p) = log {
                        platform::open(&p.to_string_lossy());
                    }
                }
                let idle = !snap.phase.active() && !self.quitting;
                {
                    // Auto: the measured recommendation if there is one; otherwise the hardware estimate
                    let (rec, source) = self.auto_values(snap);
                    let tip = if rec.is_empty() {
                        t(self.lang, "auto_hint_none").to_string()
                    } else {
                        let what = self
                            .cfg
                            .options
                            .iter()
                            .filter_map(|o| rec.get(&o.key).map(|v| (o, v)))
                            .map(|(o, v)| {
                                let shown = o.choices.iter().find(|c| &c.value == v).map(|c| choice_label(self.lang, c));
                                format!("{}: {}", option_label(self.lang, o), shown.unwrap_or_else(|| short_tokens(v)))
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        format!("{}\n\n{what}", source)
                    };
                    if small_button(ui, "Auto", idle && !rec.is_empty())
                        .on_hover_text(&tip)
                        .on_disabled_hover_text(&tip)
                        .clicked()
                    {
                        for o in self.cfg.options.iter_mut() {
                            if let Some(v) = rec.get(&o.key) {
                                o.value = v.clone();
                            }
                        }
                        self.save();
                    }
                }
                // Test
                let can_test = idle && !snap.probing && snap.problems.is_empty();
                let hint = if snap.phase.active() {
                    t(self.lang, "test_needs_stop")
                } else {
                    t(self.lang, "test_hint")
                };
                if small_button(ui, "Test", can_test)
                    .on_hover_text(hint)
                    .on_disabled_hover_text(hint)
                    .clicked()
                {
                    self.ctrl.send(Cmd::Test);
                }
            }
            // gear: toggles between the normal view and the settings view
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let tip = if self.view_settings {
                    t(self.lang, "settings_back")
                } else {
                    t(self.lang, "settings_open")
                };
                if gear_button(ui, self.view_settings)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.view_settings = !self.view_settings;
                    self.edit = None;
                }
            });
        });
    }

    /// Values Auto would apply and where they come from (test or hardware estimate).
    fn auto_values(&self, snap: &Snapshot) -> (std::collections::BTreeMap<String, String>, String) {
        if let Some(rec) = self
            .cfg
            .auto
            .as_ref()
            .filter(|r| r.source == "test" && !r.values.is_empty())
        {
            // the test does not measure the context: it is clamped to the slider's current limit
            let mut v = rec.values.clone();
            if let (Some(o), Some(ctx)) = (
                self.cfg.option("context"),
                v.get("context").and_then(|c| c.parse::<u64>().ok()),
            ) {
                if let Some(max) = o.slider_stops().last() {
                    if ctx > *max {
                        v.insert("context".into(), max.to_string());
                    }
                }
            }
            return (
                v,
                format!("{} ({})", t(self.lang, "auto_hint_test"), rec.at),
            );
        }
        match &snap.hw {
            Some(hw) => {
                let gpu = match (&hw.gpu_name, hw.vram_mib) {
                    (Some(n), Some(v)) => format!(" — {n}, {:.0} GB VRAM", v as f64 / 1024.0),
                    _ => String::new(),
                };
                (
                    crate::recommend::estimate(&self.cfg, hw),
                    format!("{}{gpu}", t(self.lang, "auto_hint_hw")),
                )
            }
            None => (Default::default(), String::new()),
        }
    }

    fn windows(&mut self, ctx: &egui::Context) {
        // tray notice (shown once)
        if self.show_notice {
            egui::Window::new("Basalt")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(320.0);
                    ui.label(self.t("tray_notice"));
                    ui.add_space(6.0);
                    if big_button(ui, self.t("ok"), true, true).clicked() {
                        self.show_notice = false;
                        self.cfg.ui.tray_notice_shown = true;
                        self.save();
                        self.hide_to_tray();
                    }
                });
        }
    }
}
