//! The window: header, status, main button, /v1/status data, launch settings, footer with Auto/Test and the
//! gear that switches to the settings view (Advanced, Installation and About tabs).

#[path = "models.rs"]
mod models;
#[path = "results.rs"]
mod results;
#[path = "setup.rs"]
mod setup_window;
#[path = "versions.rs"]
mod versions_window;

use super::*;
use crate::api;
use crate::catalog::Catalog;
use crate::config::{self, Config};
use crate::controller::{Cmd, Controller, Phase, Snapshot};
use crate::i18n::{t, Lang};
use crate::launcher;
use crate::platform;
use crate::updater::{self, Updater};
use crate::versions::{self, Versions};
use eframe::egui::{self, Align, Color32, CursorIcon, Layout, RichText, Sense, Stroke, Vec2};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum SettingsTab {
    Advanced,
    Install,
    About,
}

/// A window of its own beside the main one: no frame, as tall as what it shows.
struct OwnWindow {
    width: f32,
    height: f32,
    position: Option<egui::Pos2>,
    /// Frames drawn, to round the window once the system has created it.
    #[cfg_attr(not(windows), allow(dead_code))]
    frames: u32,
}

const WINDOW_MARGIN: f32 = 20.0;

impl OwnWindow {
    /// `height`: a guess, for the first frame.
    fn new(width: f32, height: f32) -> Self {
        OwnWindow { width, height, position: None, frames: 0 }
    }

    /// Draws it. Returns whether the system or the Escape key asked to close it.
    fn show(&mut self, ctx: &egui::Context, id: &str, title: &str, mut content: impl FnMut(&mut egui::Ui)) -> bool {
        let size = Vec2::new(self.width, self.height);
        if self.position.is_none() {
            let main = ctx.input(|i| i.viewport().outer_rect);
            self.position = main.map(|r| r.center() - size / 2.0);
        }
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size(size)
            .with_resizable(false)
            .with_decorations(false);
        if let Some(p) = self.position {
            builder = builder.with_position(p);
        }
        if let Some((rgba, width, height)) = decode_png(ICON_32) {
            builder = builder.with_icon(std::sync::Arc::new(egui::IconData { rgba, width, height }));
        }
        let mut close = false;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(id), builder, |ctx, class| {
            if class == egui::ViewportClass::Embedded {
                // a system without several windows
                egui::Window::new(title).title_bar(false).resizable(false).show(ctx, |ui| {
                    ui.set_width(self.width - 2.0 * WINDOW_MARGIN);
                    content(ui);
                });
                return;
            }
            let frame = egui::Frame::default().fill(BG).inner_margin(WINDOW_MARGIN).stroke(Stroke::new(1.0f32, LINE));
            egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
                let drag = ui.interact(
                    egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(self.width, 56.0)),
                    egui::Id::new((id, "drag")),
                    Sense::click_and_drag(),
                );
                if drag.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                // measured apart: the panel itself always takes the whole window, so it would never get smaller
                let height = ui.scope(|ui| content(ui)).response.rect.height() + 2.0 * WINDOW_MARGIN + 2.0;
                if (height - self.height).abs() > 1.0 {
                    self.height = height;
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            });
            close = ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape));
        });
        #[cfg(windows)]
        if self.frames < 3 {
            self.frames += 1;
            platform::round_own_window(title);
        }
        close
    }
}

struct EditPaths {
    basalt_dir: String,
    model: String,
    dll_dirs: String,
    log_dir: String,
}

pub struct BasaltApp {
    ctx: egui::Context,
    ctrl: Controller,
    upd: Updater,
    cfg_path: PathBuf,
    cfg: Config,
    lang: Lang,
    #[cfg_attr(not(windows), allow(dead_code))]
    hwnd: Option<isize>,
    translucent: bool,
    icon: Option<egui::TextureHandle>,
    basalt_icon: Option<egui::TextureHandle>,
    edit: Option<EditPaths>,
    /// Extra arguments being typed (Settings → Advanced).
    extra_edit: Option<String>,
    /// Height the launch settings need, for the column beside them.
    settings_h: f32,
    /// Extra space between its rows.
    row_gap: f32,
    /// Height of the main button: less when the column would not fit in the window.
    button_h: f32,
    /// Height the memory card needs, without the space shared out between its rows.
    memory_h: f32,
    /// Settings view with two columns: where the column drawn first puts its titles, and its end, for the other one to
    /// line up with it. Empty with a single column.
    marks: Vec<f32>,
    /// Height of the language block (Settings → Installation).
    language_h: f32,
    /// Height of the card of the settings, and the one the paths of the installation take without spreading them out.
    tab_h: f32,
    paths_h: f32,
    last_learned: u32,
    /// Model files in the models folder, and when they were looked for.
    installed: Option<(Instant, Vec<PathBuf>)>,
    /// File being downloaded (to select it at the end if there is none).
    downloading: Option<PathBuf>,
    /// Model chosen while Basalt runs, waiting for a yes to start again with it.
    switching: Option<String>,
    /// What the context limit was last calculated for.
    limit_for: String,
    show_notice: bool,
    /// Settings view (footer gear) instead of the normal content.
    view_settings: bool,
    tab: SettingsTab,
    quitting: bool,
    quit_stops: Option<u32>,
    allow_close: bool,
    #[cfg_attr(not(windows), allow(dead_code))]
    in_tray: bool,
    /// When to give back the memory that is not used.
    #[cfg_attr(not(windows), allow(dead_code))]
    free_memory_at: Option<Instant>,
    copied: Option<(String, Instant)>,
    save_error: Option<String>,
    /// Last test_done seen (to save the test result only once).
    last_test_done: u32,
    results: Option<OwnWindow>,
    catalog: Catalog,
    models: Option<models::ModelsView>,
    /// `--models` with `--snapshot`: in the main window.
    models_snapshot: bool,
    versions: Versions,
    versions_view: Option<versions_window::VersionsView>,
    /// `--versions` with `--snapshot`: in the main window.
    versions_snapshot: bool,
    /// First installation: its window and the work, that goes on without it.
    setup_view: Option<setup_window::SetupView>,
    setup_run: Option<setup_window::Run>,
    /// `--setup` with `--snapshot`: in the main window.
    setup_snapshot: bool,
    /// `--results`: opens that window with the saved results (with `--snapshot`, in the main window).
    results_snapshot: bool,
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

        let texture = |name: &str, png: &[u8]| {
            decode_png(png).map(|(rgba, w, h)| {
                let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                cc.egui_ctx.load_texture(name, img, egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)))
            })
        };
        let icon = texture("magma-icon", ICON_256);
        let basalt_icon = texture("basalt-icon", BASALT_ICON);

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

        let ctx = cc.egui_ctx.clone();
        let catalog = Catalog::new(std::sync::Arc::new(move || ctx.request_repaint()));

        let ctx = cc.egui_ctx.clone();
        let versions = Versions::new(std::sync::Arc::new(move || ctx.request_repaint()));
        if versions::SUPPORTED {
            versions.look(&cfg, false);
            #[cfg(debug_assertions)]
            if snapshot.is_some() {
                versions::demo(&versions);
            }
            if cfg.ui.check_updates && snapshot.is_none() {
                versions.check(false);
            }
        }

        #[cfg(windows)]
        if snapshot.is_none() {
            if let Some(h) = hwnd {
                super::tray::create(ctrl.clone(), cc.egui_ctx.clone(), h, lang);
            }
        }

        let snapshot_mode = snapshot.is_some();
        let show_results = std::env::args().any(|a| a == "--results");
        let show_models = std::env::args().any(|a| a == "--models");
        let show_versions = std::env::args().any(|a| a == "--versions");
        let show_setup = std::env::args().any(|a| a == "--setup");
        let mut app = BasaltApp {
            ctx: cc.egui_ctx.clone(),
            ctrl,
            upd,
            cfg_path,
            cfg,
            lang,
            hwnd,
            translucent,
            icon,
            basalt_icon,
            edit: None,
            extra_edit: None,
            settings_h: 0.0,
            row_gap: 0.0,
            button_h: BUTTON_H.1,
            memory_h: 0.0,
            marks: vec![],
            language_h: 0.0,
            tab_h: 0.0,
            paths_h: 0.0,
            last_learned: 0,
            installed: None,
            downloading: None,
            switching: None,
            limit_for: String::new(),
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
            in_tray: false,
            free_memory_at: (!snapshot_mode).then(|| Instant::now() + Duration::from_secs(8)),
            copied: None,
            save_error: load_error,
            snapshot,
            started: Instant::now(),
            shot_sent: false,
            last_test_done: 0,
            results: None,
            results_snapshot: show_results && snapshot_mode,
            catalog,
            models: None,
            models_snapshot: show_models && snapshot_mode,
            versions,
            versions_view: None,
            versions_snapshot: show_versions && snapshot_mode,
            setup_view: None,
            setup_run: None,
            setup_snapshot: show_setup && snapshot_mode,
        };
        if show_models {
            app.open_models();
        }
        if show_versions {
            app.open_versions();
        }
        if show_setup {
            app.open_setup();
        }
        if show_results && !snapshot_mode {
            app.open_results();
        }
        app
    }

    /// Keeps the limit of the context slider in line with the model and the settings, unless the user fixed one.
    fn follow_model(&mut self, snap: &Snapshot) {
        let name = config::file_name(&self.cfg.model);
        let pack = snap.pack.as_ref().filter(|p| p.name == name);
        let machine = crate::memory::idle_machine(snap);
        if !snap.memory_ready || (pack.is_none() && snap.pack.is_some()) || (pack.is_some() && machine.is_none() && snap.phase.active()) {
            return; // still finding out
        }
        // the context itself does not change it, nor what other programs use
        let args = self.cfg.build_args(None).0;
        let context = self.cfg.option("context").map(|o| o.flag.clone()).unwrap_or_default();
        let at = args.iter().position(|a| *a == context).map_or(args.len(), |i| i + 1);
        let others: Vec<&str> = args.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, a)| a.as_str()).collect();
        let key = format!("{} {} {:?}", others.join(" "), pack.is_some(), machine.map(|m| m.vram_total as u32));
        if key == self.limit_for {
            return;
        }
        self.limit_for = key;
        let Some(limit) = crate::recommend::context_limit(&self.cfg, pack, machine.as_ref()) else { return };
        let option = self.cfg.options.iter_mut().find(|o| o.key == "context" && !o.fixed_limit && o.limit != limit.to_string());
        if let Some(o) = option {
            o.limit = limit.to_string();
            self.save();
        }
    }

    fn t(&self, key: &str) -> &'static str {
        t(self.lang, key)
    }

    fn save(&mut self) {
        self.cfg.tidy();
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

/// Least and usual height of the main button beside the launch settings.
const BUTTON_H: (f32, f32) = (40.0, 64.0);

/// Height of the main button, in a column whose other parts take `rest`, to be seen whole in `room`.
fn button_height(rest: f32, room: f32) -> f32 {
    (room - rest).clamp(BUTTON_H.0, BUTTON_H.1).floor()
}

/// A message that is not an error and fits beside the status, so that the rest of the window does not move down.
fn short_notice(snap: &Snapshot) -> Option<&str> {
    snap.message.as_ref().filter(|(err, text)| !err && text.chars().count() <= 60 && !text.contains('\n')).map(|m| m.1.as_str())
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
fn choice_label(lang: Lang, key: &str, c: &crate::config::Choice) -> String {
    let shown = if c.label.is_empty() { c.value.clone() } else { c.label.clone() };
    match crate::i18n::standard_choice_label(key, &c.value) {
        // "off" also belongs to other options, so there it is only translated if it was labelled "No drafter"
        Some(names) if shown == c.value && c.value != "off" => pick(lang, names),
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
    /// The window going to the tray or coming back, also from the tray itself or another instance, and the memory.
    #[cfg(windows)]
    fn follow_tray(&mut self) {
        if let Some(h) = self.hwnd.filter(|h| platform::asked_to_show(*h)) {
            platform::show_window(h);
        }
        let in_tray = platform::in_tray();
        if in_tray != self.in_tray {
            self.in_tray = in_tray;
            if in_tray {
                self.free_memory_at = Some(Instant::now() + Duration::from_secs(2));
            }
        }
        if self.free_memory_at.is_some_and(|at| Instant::now() >= at) {
            self.free_memory_at = None;
            platform::free_memory();
        }
    }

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
/// Height a card adds to its content: margins and outline.
const CARD_FRAME: f32 = 2.0 * CARD_MARGIN + 2.0;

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
    tall_button(ui, text, primary, enabled, 40.0)
}

fn tall_button(ui: &mut egui::Ui, text: &str, primary: bool, enabled: bool, height: f32) -> egui::Response {
    let size = Vec2::new(ui.available_width(), height);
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

/// Diagnostics: with the MAGMA_DEBUG variable set, every mouse button event that reaches egui is logged to
/// %TEMP%\magma-debug.log with its position and the layer under the pointer. If a click is missing here, it
/// never reached the window (e.g. another window was on top).
fn debug_log_pointer(ctx: &egui::Context) {
    if std::env::var_os("MAGMA_DEBUG").is_none() {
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
    let path = std::env::temp_dir().join("magma-debug.log");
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
fn progress_button(ui: &mut egui::Ui, text: &str, fraction: f32, height: f32) -> egui::Response {
    let resp = progress_bar(ui, text, fraction, height, false);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// `emptying`: the same with the colours swapped, for what is going away: it starts all orange, and it is not a button.
fn progress_bar(ui: &mut egui::Ui, text: &str, fraction: f32, height: f32, emptying: bool) -> egui::Response {
    /// The empty part, over the window.
    const EMPTY: Color32 = Color32::from_rgb(0x22, 0x2a, 0x31);
    let sense = if emptying { Sense::hover() } else { Sense::click() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), sense);
    let p = ui.painter();
    let orange = if !emptying && resp.hovered() { Color32::from_rgb(0xff, 0x8d, 0x5a) } else { ACCENT };
    let (done, rest) = if emptying { (EMPTY, orange) } else { (orange, EMPTY) };
    let (on_done, on_rest) = if emptying { (FG, ON_ACCENT) } else { (ON_ACCENT, FG) };
    p.rect_filled(rect, 7.0, rest);
    let fill = egui::Rect::from_min_max(
        rect.min,
        egui::pos2(
            rect.left() + rect.width() * fraction.clamp(0.0, 1.0),
            rect.bottom(),
        ),
    );
    if fill.width() > 1.0 {
        p.rect_filled(fill, 7.0, done);
    }
    p.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0f32, alpha(ACCENT, 140)),
        egui::StrokeKind::Inside,
    );
    // two-colour text: dark over the filled part, light over the empty part
    let galley = |c: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), semibold(15.0), c);
        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 28.0);
        ui.painter().layout_job(job)
    };
    let pos = rect.center() - galley(FG).size() / 2.0;
    ui.painter()
        .with_clip_rect(fill)
        .galley(pos, galley(on_done), on_done);
    let rest = egui::Rect::from_min_max(egui::pos2(fill.right(), rect.top()), rect.max);
    ui.painter()
        .with_clip_rect(rest)
        .galley(pos, galley(on_rest), on_rest);
    resp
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

/// Column of a settings tab that sets the height of the titles.
enum Guide {
    Left,
    Right,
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

fn question_mark(ui: &egui::Ui, rect: egui::Rect, active: bool) {
    let col = if active { ACCENT } else { FG3 };
    ui.painter().circle_stroke(rect.center(), 8.0, Stroke::new(1.2f32, col));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "?", semibold(11.5), col);
}

/// "?" button that opens an explanation of the setting. Lines starting with "• " are shown as bullets, with the part
/// before ":" highlighted (the value) and the rest as the explanation.
fn help_button(ui: &mut egui::Ui, key: &str, title: &str, text: &str, width: f32) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
    let hover = resp.hovered();
    let id = ui.make_persistent_id(("help", key));
    let open = ui.memory(|m| m.is_popup_open(id));
    question_mark(ui, rect, hover || open);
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
            ui.set_width(width);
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

/// Scale of a slider, from 0 to 1.
enum Scale<'a> {
    /// Logarithmic over values it snaps to; in between it moves in steps of 4096.
    Stops(&'a [u64]),
    /// Between the minimum of the range and a top, sticking to some values.
    Linear(&'a config::Range, u64, &'a [u64]),
}

impl Scale<'_> {
    fn position(&self, v: f64) -> f32 {
        match self {
            Scale::Stops(s) => {
                let (lo, hi) = Self::ends(s);
                ((v.max(1.0).log2() - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
            }
            Scale::Linear(r, top, _) => ((v - r.min as f64) / (top - r.min).max(1) as f64).clamp(0.0, 1.0) as f32,
        }
    }

    fn value(&self, t: f32) -> u64 {
        match self {
            Scale::Stops(s) => {
                if let Some(near) = s.iter().find(|x| (self.position(**x as f64) - t).abs() < 0.055) {
                    return *near;
                }
                let (lo, hi) = Self::ends(s);
                let raw = 2f64.powf(lo + (hi - lo) * t as f64);
                ((raw / 4096.0).round() as u64 * 4096).clamp(s[0], s[s.len() - 1])
            }
            Scale::Linear(r, top, magnets) => {
                let distance = |m: &u64| (self.position(*m as f64) - t).abs();
                match magnets.iter().min_by(|a, b| distance(a).total_cmp(&distance(b))) {
                    Some(m) if distance(m) < 0.018 => *m,
                    _ => r.snap(r.min as f64 + (top - r.min) as f64 * t as f64, *top),
                }
            }
        }
    }

    fn ends(s: &[u64]) -> (f64, f64) {
        ((s[0].max(1) as f64).log2(), (s[s.len() - 1].max(2) as f64).log2())
    }
}

/// Slider: orange while dragged, grey at rest. While `value` is empty (Basalt's default) the knob is hollow and rests at
/// `rest`; a double click goes back to it. Returns true on release if the value changed.
fn slider(ui: &mut egui::Ui, id_key: &str, value: &mut String, scale: &Scale, rest: Option<u64>, width: f32, enabled: bool) -> bool {
    let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 26.0), sense);
    let track = egui::Rect::from_center_size(rect.center(), Vec2::new(width - 16.0, 4.0));
    let id = ui.make_persistent_id(("slider-start", id_key));
    let mut changed = false;

    if enabled && (resp.dragged() || resp.drag_started() || resp.drag_stopped() || resp.clicked()) {
        if resp.drag_started() || resp.clicked() {
            ui.data_mut(|d| d.insert_temp(id, value.clone()));
        }
        if let Some(p) = resp.interact_pointer_pos() {
            *value = scale.value(((p.x - track.left()) / track.width()).clamp(0.0, 1.0)).to_string();
        }
    }
    // two quick clicks on different places are two moves, not a double click
    let same_place = || ui.data(|d| d.get_temp::<String>(id)).is_some_and(|b| b == *value);
    if enabled && rest.is_some() && resp.double_clicked() && same_place() {
        value.clear();
    }
    if resp.drag_stopped() || resp.clicked() {
        let before: Option<String> = ui.data_mut(|d| d.remove_temp(id));
        changed = before.map_or(true, |b| b != *value);
    }

    let active = enabled && (resp.dragged() || resp.is_pointer_button_down_on());
    let hover = enabled && resp.hovered();
    let by_default = rest.is_some() && value.trim().is_empty();
    let shown = value.trim().parse().ok().or(rest.map(|r| r as f64)).unwrap_or(0.0);
    let knob = egui::pos2(track.left() + track.width() * scale.position(shown), track.center().y);
    let p = ui.painter();
    p.rect_filled(track, 2.0, alpha(RAISED, 220));
    let fill_col = if active {
        ACCENT
    } else if enabled && !by_default {
        FG3
    } else {
        alpha(FG3, 110)
    };
    p.rect_filled(egui::Rect::from_min_max(track.left_top(), egui::pos2(knob.x, track.bottom())), 2.0, fill_col);
    {
        let (Scale::Stops(marks) | Scale::Linear(_, _, marks)) = scale;
        for s in *marks {
            let x = track.left() + track.width() * scale.position(*s as f64);
            let c = if x <= knob.x + 0.5 { fill_col } else { alpha(FG3, 150) };
            p.circle_filled(egui::pos2(x, track.center().y), 2.2, c);
        }
    }
    if active {
        p.circle_filled(knob, 11.0, alpha(ACCENT, 45));
    }
    let knob_col = match (active, hover, enabled) {
        (true, ..) => ACCENT,
        (_, true, _) => FG,
        (_, _, true) => FG2,
        _ => FG3,
    };
    if by_default && !active {
        p.circle_filled(knob, 7.0, PANEL);
        p.circle_stroke(knob, 6.2, Stroke::new(1.6f32, if hover { FG2 } else { FG3 }));
    } else {
        p.circle_filled(knob, 7.0, knob_col);
        p.circle_stroke(knob, 7.0, Stroke::new(1.0f32, alpha(BG, 200)));
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    changed
}

/// The value of a slider, as text that can be edited: the exact amount, with or without unit. `empty`: what Basalt uses
/// when there is no value (shown in grey; clearing the text goes back to it); None if a value is required.
fn amount_box(ui: &mut egui::Ui, lang: Lang, id_key: &str, value: &mut String, unit: &str, empty: Option<&str>, size: Vec2, enabled: bool) -> bool {
    let id = ui.make_persistent_id(("amount", id_key));
    let editing: Option<String> = ui.data(|d| d.get_temp(id));
    let by_default = value.trim().is_empty();
    let mut text = editing.clone().unwrap_or_else(|| {
        config::format_amount(if by_default { empty.unwrap_or("") } else { value }, unit)
    });
    let col = match (enabled, by_default && editing.is_none()) {
        (true, false) => FG,
        _ => FG3,
    };
    let resp = ui
        .allocate_ui(size, |ui| {
            ui.add_enabled(
                enabled,
                egui::TextEdit::singleline(&mut text)
                    .id(id)
                    .font(egui::FontId::monospace(12.5))
                    .text_color(col)
                    .horizontal_align(Align::Center)
                    .vertical_align(Align::Center)
                    .min_size(size)
                    .desired_width(size.x),
            )
        })
        .inner;
    if resp.gained_focus() {
        // edit the current amount, all selected so that typing replaces it
        let start = if by_default { String::new() } else { config::format_amount(value, unit) };
        let start = start.split(' ').next().unwrap_or("").to_string(); // without "MB": a double click takes it whole
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(start.chars().count()));
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), id);
        ui.data_mut(|d| d.insert_temp(id, start));
    } else if resp.lost_focus() {
        ui.data_mut(|d| d.remove_temp::<String>(id));
        let new = match config::parse_amount(&text, unit) {
            Some(n) => n.to_string(),
            None if text.trim().is_empty() && empty.is_some() => String::new(),
            None => return false, // not an amount: the previous one stays
        };
        let changed = new != *value;
        *value = new;
        return changed;
    } else if resp.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
    }
    if enabled && empty.is_some() && !resp.has_focus() {
        resp.on_hover_text(t(lang, "amount_hint"));
    }
    false
}

/// Colours of the parts of the memory bars (checked for contrast and colour-blind separation on the card).
const MEM_OTHERS: Color32 = Color32::from_rgb(0x56, 0x60, 0x6a);
const MEM_FIXED: Color32 = Color32::from_rgb(0x4d, 0x8f, 0xcb);
const MEM_EXPERTS: Color32 = ACCENT;
const MEM_KV: Color32 = Color32::from_rgb(0x2f, 0xae, 0x86);

/// One memory: name, bar by parts (fractions of the total; the empty end is what stays free) and "used / total". The
/// parts grow smoothly to their size. Without a value yet, an orange highlight runs along the empty bar.
fn memory_bar(ui: &mut egui::Ui, name: &str, value: Option<&str>, parts: &[(f64, Color32)]) -> egui::Response {
    const GAP: f32 = 2.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
    let p = ui.painter();
    let y = rect.center().y;
    let mono = egui::FontId::monospace(12.0);
    p.text(egui::pos2(rect.left(), y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(13.0), FG2);
    if let Some(value) = value {
        p.text(egui::pos2(rect.right(), y), egui::Align2::RIGHT_CENTER, value, mono, FG);
    }
    let bar = egui::Rect::from_min_max(egui::pos2(rect.left() + 44.0, y - 5.0), egui::pos2(rect.right() - 108.0, y + 5.0));
    p.rect_filled(bar, 3.0, alpha(RAISED, 150));
    let mut x = bar.left();
    for (i, (fraction, col)) in parts.iter().enumerate() {
        let shown = ui.ctx().animate_value_with_time(egui::Id::new(("memory-bar", name, i)), *fraction as f32, 0.35);
        let w = bar.width() * shown;
        if w > GAP {
            let part = egui::Rect::from_min_max(egui::pos2(x, bar.top()), egui::pos2((x + w - GAP).min(bar.right()), bar.bottom()));
            p.rect_filled(part, 2.0, *col);
        }
        x += w;
    }
    if value.is_none() {
        // a band that fades out on both sides, from before the bar to after it, every 1.4 s
        let half = bar.width() * 0.22;
        let t = (ui.input(|i| i.time) / 1.4).fract() as f32;
        let center = egui::lerp(bar.left() - half..=bar.right() + half, t);
        let mut mesh = egui::Mesh::default();
        for (dx, a) in [(-half, 0), (0.0, 210), (half, 0)] {
            for y in [bar.top(), bar.bottom()] {
                mesh.colored_vertex(egui::pos2(center + dx, y), alpha(ACCENT, a));
            }
        }
        for i in [0, 2] {
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i + 1, i + 2, i + 3);
        }
        p.with_clip_rect(bar.intersect(p.clip_rect())).add(egui::Shape::mesh(mesh));
        ui.ctx().request_repaint();
    }
    resp
}

/// 131072 -> "128K", 1048576 -> "1M" (rounded down)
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

/// From this width on, the main window and the settings use two columns.
const WIDE: f32 = 700.0;
const LABEL_GAP: f32 = 12.0;

/// Label, control and side column of one option (see `option_rows`). Returns whether it changed.
/// `choices`: the ones of the option that can be used with the current model.
fn option_row(ui: &mut egui::Ui, lang: Lang, o: &mut crate::config::LaunchOption, choices: &[config::Choice], label_w: f32, locked: bool, limits: &config::Limits) -> bool {
    const SIDE: f32 = 44.0;
    const BOX: f32 = 84.0;
    const ROW_H: f32 = 28.0;
    let mut changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (lr, _) = ui.allocate_exact_size(Vec2::new(label_w + LABEL_GAP, ROW_H), Sense::hover());
            ui.painter().text(
                lr.left_center(),
                egui::Align2::LEFT_CENTER,
                option_label(lang, o),
                egui::FontId::proportional(13.0),
                FG2,
            );
            let w = (ui.available_width() - SIDE).max(80.0);
            let stops = o.slider_stops();
            // sliders: the bar and, beside it, the value, which can also be typed
            let bar = w - BOX - 8.0;
            let size = Vec2::new(BOX, 26.0);
            if o.widget == "slider" && stops.len() >= 2 {
                changed |= slider(ui, &o.key, &mut o.value, &Scale::Stops(&stops), None, bar, !locked);
                ui.add_space(8.0);
                changed |= amount_box(ui, lang, &o.key, &mut o.value, "tokens", None, size, !locked);
            } else if o.widget == "range" {
                let top = o.range.top(limits);
                let default: Option<u64> = o.default_hint.parse().ok();
                let rest = default.unwrap_or(o.range.auto_at).min(top);
                let mut magnets = o.range.magnets.clone();
                magnets.push(rest);
                magnets.retain(|m| (o.range.min..=top).contains(m));
                // "all" of a context that is being reduced under the value (it is cleared on release)
                let all = o.key == "kv_resident" && o.value.trim().parse().is_ok_and(|v: u64| limits.context.is_some_and(|c| v >= c));
                let mut value = if all { String::new() } else { o.value.clone() };
                let before = value.clone();
                let moved = slider(ui, &o.key, &mut value, &Scale::Linear(&o.range, top, &magnets), Some(rest), bar, !locked);
                ui.add_space(8.0);
                let empty = Some(if o.key == "kv_resident" { t(lang, "amount_all") } else { &o.default_hint });
                let typed = amount_box(ui, lang, &o.key, &mut value, &o.range.unit, empty, size, !locked);
                if typed && o.range.strict {
                    if let Ok(v) = value.parse::<u64>() {
                        // 0 is how Basalt writes "all"
                        value = if v == 0 { String::new() } else { v.max(o.range.min).to_string() };
                    }
                }
                // the default is the same as no value; on the bar, also the place where "auto" or "all" rests
                let is_default = |v: u64| default == Some(v) || (moved && v == rest);
                if (moved || typed) && value.parse().is_ok_and(is_default) {
                    value.clear();
                }
                if value != before || moved || typed {
                    o.value = value;
                }
                changed |= moved || typed;
            } else {
                ui.add_enabled_ui(!locked, |ui| {
                    if o.choices.is_empty() {
                        let path = matches!(o.widget.as_str(), "file" | "save");
                        let hint = match o.default_hint.as_str() {
                            "" => t(lang, "by_default").to_string(),
                            v => format!("{}: {v}", t(lang, "by_default")),
                        };
                        let field = egui::TextEdit::singleline(&mut o.value)
                            .hint_text(RichText::new(hint).color(FG3))
                            .vertical_align(Align::Center);
                        let r = ui.add_sized([if path { w - 36.0 } else { w }, 26.0], field);
                        if o.widget == "number" && r.changed() {
                            o.value.retain(|c| c.is_ascii_digit() || c == '.');
                        }
                        changed |= r.lost_focus();
                        if path {
                            ui.add_space(6.0);
                            if ui.add_sized([30.0, 26.0], egui::Button::new("…")).clicked() {
                                let dialog = rfd::FileDialog::new();
                                let picked = if o.widget == "save" { dialog.save_file() } else { dialog.pick_file() };
                                if let Some(p) = picked {
                                    o.value = p.to_string_lossy().to_string();
                                    changed = true;
                                }
                            }
                        }
                    } else {
                        // while nothing is set, Basalt's default shows as chosen
                        let default = o.value.trim().is_empty() && !o.default_hint.is_empty();
                        let chosen = if default { &o.default_hint } else { &o.value };
                        let current = choices
                            .iter()
                            .find(|c| c.value == *chosen)
                            .map(|c| choice_label(lang, &o.key, c))
                            .unwrap_or_else(|| chosen.clone());
                        egui::ComboBox::from_id_salt(&o.key)
                            .selected_text(current)
                            .truncate()
                            .width(w)
                            .show_ui(ui, |ui| {
                                for c in choices {
                                    let label = choice_label(lang, &o.key, c);
                                    let selected = c.value == o.value || (default && c.value == o.default_hint);
                                    if ui.selectable_label(selected, label).clicked() && !selected {
                                        o.value = c.value.clone();
                                        changed = true;
                                    }
                                }
                            });
                    }
                });
            }
            // fixed right column: "?" centred between the end of the control and the edge of the card (the column plus the
            // card's inner margin, which lies to its right)
            let (side, _) = ui.allocate_exact_size(Vec2::new(SIDE, ROW_H), Sense::hover());
            let side_center = side.center() + Vec2::new(CARD_MARGIN / 2.0, 0.0);
            // help can be opened even while the settings are locked
            let help = if o.help.trim().is_empty() {
                crate::i18n::option_help(lang, &o.key).to_string()
            } else {
                o.help.clone()
            };
            if !help.is_empty() && !o.hide_help {
                let mut c = ui.new_child(
                    egui::UiBuilder::new().max_rect(egui::Rect::from_center_size(side_center, Vec2::splat(20.0))),
                );
                help_button(&mut c, &o.key, &option_label(lang, o), &help, 290.0);
            }
        });
    changed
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
        debug_log_pointer(ctx);
        // new test result: it becomes Auto's recommendation (saved to the JSON)
        if snap.test_done != self.last_test_done {
            self.last_test_done = snap.test_done;
            if let Some(rec) = snap.test_result.clone() {
                self.cfg.auto = Some(rec);
                self.save();
                self.open_results();
            }
        }

        // a real start corrected the memory estimate of its model
        if snap.learned_count != self.last_learned {
            self.last_learned = snap.learned_count;
            if let Some((model, learned)) = snap.learned.clone() {
                self.cfg.memory.insert(model, learned);
                self.save();
            }
        }

        if self.setup_run.as_ref().is_some_and(|r| r.busy()) {
            self.advance_setup(ctx, &snap);
        } else {
            self.select_downloaded(&snap);
            self.use_installed(&snap);
        }
        self.mark_tested(&snap);
        self.follow_model(&snap);

        #[cfg(windows)]
        {
            self.follow_tray();
            super::tray::refresh(&self.ctrl);
            if super::tray::QUIT_REQUESTED.swap(false, std::sync::atomic::Ordering::SeqCst) {
                self.quitting = true;
            }
        }
        self.handle_snapshot(ctx);
        if self.results_snapshot {
            self.results_in_main(ctx, &snap);
            return;
        }
        if self.models_snapshot {
            self.models_in_main(ctx, &snap);
            return;
        }
        if self.versions_snapshot {
            self.versions_in_main(ctx, &snap);
            return;
        }
        if self.setup_snapshot {
            self.setup_in_main(ctx, &snap);
            return;
        }
        self.handle_quit(ctx, &snap);
        self.handle_close(ctx, &snap);
        if !self.in_tray {
            self.main_window(ctx, &snap);
        }
        self.windows(ctx, &snap);
        self.results_window(ctx, &snap);
        self.models_window(ctx, &snap);
        self.versions_window(ctx, &snap);
        self.setup_window(ctx, &snap);
        resize_edges(ctx);

        let fast = !self.in_tray
            && (matches!(snap.phase, Phase::Starting | Phase::Stopping | Phase::Testing)
                || self.copied.is_some()
                || matches!(self.upd.state(), updater::State::Downloading(..)));
        ctx.request_repaint_after(Duration::from_millis(if fast { 50 } else { 1000 }));
    }
}

impl BasaltApp {
    /// What is drawn only when it can be seen.
    fn main_window(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let time = ctx.input(|i| i.time);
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
                // the footer stays at the bottom, in the same place as in the settings view
                let room = (ui.available_height() - 36.0).max(120.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(room)
                    .show(ui, |ui| {
                        let total = ui.available_width();
                        if total >= WIDE {
                            // server and memory on the left, launch settings on the right, both as tall as the taller one
                            let gap = 12.0;
                            let left_w = (total * 0.37).clamp(330.0, 460.0);
                            ui.horizontal_top(|ui| {
                                let spacing = ui.spacing().item_spacing;
                                let column = |ui: &mut egui::Ui, w: f32, add: &mut dyn FnMut(&mut egui::Ui)| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    ui.allocate_ui_with_layout(Vec2::new(w, 0.0), Layout::top_down(Align::Min), |ui| {
                                        ui.spacing_mut().item_spacing = spacing;
                                        ui.set_width(w);
                                        add(ui);
                                    })
                                    .response
                                    .rect
                                    .height()
                                };
                                let settings_h = self.settings_h; // without stretching, in the previous frame
                                let h = column(ui, left_w, &mut |ui| self.server_column(ui, &snap, time, settings_h, room));
                                column(ui, total - left_w - gap, &mut |ui| self.settings_card(ui, &snap, h));
                            });
                        } else {
                            self.server_column(ui, &snap, time, 0.0, room);
                            ui.add_space(10.0);
                            self.settings_card(ui, &snap, 0.0);
                        }
                    });
                ui.add_space(10.0);
                self.footer(ui, &snap);
            });
    }

    /// Status of the server, start/stop button, messages and memory. Beside the launch settings (`height` > 0) the button
    /// is taller and the memory card stretches, so that both columns end at the same height. `room`: what can be seen without
    /// scrolling.
    fn server_column(&mut self, ui: &mut egui::Ui, snap: &Snapshot, time: f64, height: f32, room: f32) {
        self.status_card(ui, snap, time);
        ui.add_space(10.0);
        let button = if height > 0.0 { self.button_h } else { BUTTON_H.0 };
        self.main_button(ui, snap, button);
        self.messages(ui, snap);
        let data = snap.phase == Phase::Running && self.cfg.ui.show_status;
        if height > 0.0 {
            // a message or a note of the memory card takes its room from the button
            let memory = if self.cfg.ui.show_memory { 10.0 + ui.spacing().item_spacing.y + self.memory_h } else { 0.0 };
            let fits = button_height(ui.min_rect().height() - button + memory, room);
            if (fits - self.button_h).abs() > 0.5 {
                self.button_h = fits;
                ui.ctx().request_repaint();
            }
        }
        if self.cfg.ui.show_memory {
            self.memory_card(ui, snap, if data { 0.0 } else { height });
        }
        if data {
            ui.add_space(10.0);
            self.data_card(ui, snap);
        }
    }

    fn handle_snapshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.snapshot.clone() else {
            return;
        };
        // these lists come from the Internet
        let setup = self.setup_snapshot;
        let loading = ((self.models_snapshot || setup) && self.catalog.state().loading) || ((self.versions_snapshot || setup) && self.versions.state().checking);
        let waiting = loading && self.started.elapsed() < Duration::from_secs(30);
        if !self.shot_sent && !waiting && self.started.elapsed() > Duration::from_millis(2500) {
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
        // with Basalt stopped the X always closes the app, unless it is downloading something
        let action = if !snap.phase.active() {
            let downloading = self.catalog.active().is_some() || self.versions.active().is_some();
            if downloading && cfg!(windows) && self.cfg.ui.close_action == "tray" { "tray" } else { "leave" }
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
            ui.label(RichText::new("Magma").font(semibold(22.0)).color(FG));
            let (ver, warn) = match snap.probe.as_ref().and_then(|p| p.version.clone()) {
                Some(v) => {
                    let differs = crate::probe::parse_version(&v)
                        != crate::probe::parse_version(&self.cfg.tested_version)
                        && !self.cfg.tested_version.is_empty();
                    (v, differs)
                }
                None if snap.probing => ("…".to_string(), false),
                None => ("—".to_string(), false),
            };
            let mut line =
                RichText::new(format!("Basalt {ver}  ·  {}:{}", self.cfg.host(), self.cfg.port()))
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
        self.tab_h = inner_h;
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
                            SettingsTab::Advanced => self.tab_advanced(ui, snap),
                            SettingsTab::Install => self.tab_install(ui, snap),
                            SettingsTab::About => self.tab_about(ui, snap),
                        }
                    });
                });
        });
    }

    /// Two halves of a settings tab: side by side if there is room, one under the other if not. Side by side, `guide`
    /// is drawn first and the other one lines up with its `marks`.
    fn halves(&mut self, ui: &mut egui::Ui, guide: Guide, left: impl FnOnce(&mut Self, &mut egui::Ui), right: impl FnOnce(&mut Self, &mut egui::Ui)) {
        self.marks.clear();
        if ui.available_width() < WIDE - 60.0 {
            left(self, ui);
            self.marks.clear();
            ui.add_space(10.0);
            right(self, ui);
            return;
        }
        let spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 32.0;
        ui.columns(2, |c| {
            for ui in c.iter_mut() {
                ui.spacing_mut().item_spacing.x = spacing;
            }
            match guide {
                Guide::Left => {
                    left(self, &mut c[0]);
                    right(self, &mut c[1]);
                }
                Guide::Right => {
                    right(self, &mut c[1]);
                    left(self, &mut c[0]);
                }
            }
        });
    }

    /// Moves down to the height of a mark of the other column, if it is not below it already.
    fn line_up(&self, ui: &mut egui::Ui, mark: usize) {
        if let Some(y) = self.marks.get(mark) {
            ui.add_space((y - ui.cursor().top()).max(0.0));
        }
    }

    /// The options that are not in the main window, and how the app behaves.
    fn tab_advanced(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let changed = std::cell::Cell::new(false);
        self.halves(
            ui,
            Guide::Left,
            |app, ui| changed.set(app.advanced_options(ui, snap)),
            |app, ui| changed.set(app.advanced_app(ui, snap) || changed.get()),
        );
        if changed.get() {
            self.save();
        }
    }

    fn advanced_options(&mut self, ui: &mut egui::Ui, snap: &Snapshot) -> bool {
        let lang = self.lang;
        let mut changed = false;
        let mut notice = snap.phase.active();
        let shown = self.shown_options(snap);
        for (group, title) in [
            ("memory", "group_memory"),
            ("conversation", "group_conversation"),
            ("server", "group_server"),
            ("gpu", "group_gpu"),
        ] {
            let rows: Vec<usize> = shown
                .iter()
                .copied()
                .filter(|i| !self.cfg.options[*i].in_main() && self.cfg.options[*i].group == group)
                .collect();
            if !rows.is_empty() {
                let title = ui.label(RichText::new(t(lang, title)).font(semibold(13.5)).color(FG)).rect;
                self.marks.push(title.top());
                if std::mem::take(&mut notice) {
                    // painted on the title's line, so that it takes no room: everything has to fit without scrolling
                    let right = egui::pos2(ui.max_rect().right(), title.center().y);
                    let font = egui::FontId::proportional(11.5);
                    ui.painter().text(right, egui::Align2::RIGHT_CENTER, t(lang, "next_start"), font, FG3);
                }
                changed |= self.option_rows(ui, snap, &rows, 0.0);
                ui.add_space(4.0);
            }
        }
        // what the X does while Basalt runs (with Basalt stopped it always closes): drawn like one more option
        let choice = |v: &str| config::Choice { value: v.into(), ..Default::default() };
        let mut o = config::LaunchOption {
            key: "close_action".into(),
            value: self.cfg.ui.close_action.clone(),
            choices: vec![choice("tray"), choice("stop"), choice("leave")],
            default_hint: "tray".into(),
            ..Default::default()
        };
        let label_w = ui
            .painter()
            .layout_no_wrap(option_label(lang, &o), egui::FontId::proportional(13.0), FG2)
            .size()
            .x;
        let choices = o.choices.clone();
        if option_row(ui, lang, &mut o, &choices, label_w, false, &Default::default()) {
            self.cfg.ui.close_action = o.value;
            changed = true;
        }
        changed
    }

    fn advanced_app(&mut self, ui: &mut egui::Ui, snap: &Snapshot) -> bool {
        let lang = self.lang;
        let mut changed = false;

        // each title lines up with the one at its height on the left column
        section(ui, t(lang, "extra_args"));
        ui.label(RichText::new(t(lang, "extra_args_note")).size(11.5).color(FG3));
        let text = self.extra_edit.get_or_insert_with(|| config::join_args(&self.cfg.extra_args));
        let edit = egui::TextEdit::multiline(text)
            .font(egui::FontId::monospace(12.0))
            .desired_rows(2)
            .desired_width(f32::INFINITY);
        if ui.add_enabled(!snap.phase.active(), edit).lost_focus() {
            let args = config::split_args(text);
            self.extra_edit = None;
            if args != self.cfg.extra_args {
                self.cfg.extra_args = args;
                changed = true;
            }
        }
        let flags = snap.probe.as_ref().and_then(|p| p.flags.as_ref());
        for (title, list) in [
            ("unknown_extra", self.cfg.build_args(flags).2),
            ("extra_repeated", self.cfg.repeated_extra()),
        ] {
            if !list.is_empty() {
                let text = format!("{}: {}", t(lang, title), list.join(" "));
                ui.label(RichText::new(text).size(12.0).color(ACCENT));
            }
        }

        ui.add_space(4.0);
        self.line_up(ui, 1);

        // limit of each slider (context: 128K…1M; the real ceiling depends on the model and the memory)
        let max = self.cfg.family().map_or(u64::MAX, |f| f.max_context);
        for o in self.cfg.options.iter_mut().filter(|o| o.widget == "slider") {
            let limits: Vec<u64> = o.limit_choices().into_iter().filter(|l| o.key != "context" || *l <= max).collect();
            if limits.is_empty() {
                continue;
            }
            section(
                ui,
                &format!("{} {}", t(lang, "menu_limit"), option_label(lang, o).to_lowercase()),
            );
            let current: u64 = o.limit.trim().parse().unwrap_or(*limits.last().unwrap());
            let auto = o.key == "context" && !o.fixed_limit;
            ui.horizontal_wrapped(|ui| {
                if o.key == "context" {
                    let text = if auto { format!("Auto ({})", short_tokens(&o.limit)) } else { "Auto".into() };
                    if chip(ui, &text, auto).clicked() && !auto {
                        o.fixed_limit = false;
                        self.limit_for.clear(); // calculated again
                        changed = true;
                    }
                }
                for l in limits {
                    let chosen = current == l && !auto;
                    if chip(ui, &short_tokens(&l.to_string()), chosen).clicked() && !chosen {
                        o.limit = l.to_string();
                        o.fixed_limit = true;
                        if o.value.trim().parse::<u64>().map_or(false, |v| v > l) {
                            o.value = l.to_string();
                        }
                        changed = true;
                    }
                }
            });
            ui.label(RichText::new(t(lang, "limit_note")).size(11.5).color(FG3));
            ui.add_space(4.0);
        }

        self.line_up(ui, 2);
        section(ui, t(lang, "sec_data"));
        changed |= ui
            .checkbox(
                &mut self.cfg.ui.show_memory,
                RichText::new(t(lang, "menu_show_memory")).size(13.0).color(FG),
            )
            .changed();
        changed |= ui
            .checkbox(
                &mut self.cfg.ui.show_status,
                RichText::new(t(lang, "menu_show_status"))
                    .size(13.0)
                    .color(FG),
            )
            .changed();
        changed
    }

    fn tab_install(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let (mut setup, mut versions, mut models) = (false, false, false);
        self.halves(ui, Guide::Left, |app, ui| (setup, versions, models) = app.install_paths(ui), |app, ui| app.install_state(ui, snap));
        if setup {
            self.open_setup();
        }
        if versions {
            self.open_versions();
        }
        if models {
            self.open_models();
        }
    }

    /// Returns whether the buttons for the first installation, the versions of Basalt and the models were clicked.
    fn install_paths(&mut self, ui: &mut egui::Ui) -> (bool, bool, bool) {
        let lang = self.lang;
        let models = match self.catalog.active() {
            Some(a) => format!("{} {:.0} %", t(lang, "upd_downloading"), a.fraction() * 100.0),
            None => t(lang, "models_open").to_string(),
        };
        let versions = match self.versions.active() {
            Some(a) => format!("{} {:.0} %", t(lang, "ver_installing_short"), a.fraction() * 100.0),
            None => t(lang, "ver_open").to_string(),
        };
        if self.edit.is_none() {
            self.edit = Some(EditPaths {
                basalt_dir: self.cfg.basalt_dir.clone(),
                model: self.cfg.model.clone(),
                dll_dirs: self.cfg.env_path_prepend.join("\n"),
                log_dir: self.cfg.log_dir.clone(),
            });
        }
        let e = self.edit.as_mut().unwrap();
        // returns the bottom of the text box
        let field = |ui: &mut egui::Ui, label: &str, value: &mut String, folder: bool| -> f32 {
            if !label.is_empty() {
                ui.label(RichText::new(label).size(12.5).color(FG2));
            }
            let row = Vec2::new(ui.available_width(), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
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
                ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY)).rect.bottom()
            })
            .inner
        };
        let title = ui.cursor().top();
        // the room left over is shared out among the four paths, if the other column is beside this one
        let beside = ui.max_rect().width() < (WIDE - 60.0).min(ui.ctx().screen_rect().width() * 0.6);
        let spread = if beside && self.paths_h > 0.0 { ((self.tab_h - self.paths_h) / 4.0).clamp(0.0, 26.0) } else { 0.0 };
        section(ui, t(lang, "basalt_title"));
        // beside the title and without taking room, to stay in line with the other column
        let open_setup = versions::SUPPORTED && {
            let place = egui::Rect::from_min_max(egui::pos2(ui.max_rect().left(), title - 4.0), egui::pos2(ui.max_rect().right(), title + 22.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(place).layout(Layout::right_to_left(Align::Center)));
            // it is taller than the title: its top goes over the margin of the card
            child.set_clip_rect(ui.clip_rect().expand(6.0));
            small_button(&mut child, t(lang, "setup_open"), true).on_hover_text(t(lang, "setup_open_hint")).clicked()
        };
        // label and, at the other end, the button to get one
        let heading = |ui: &mut egui::Ui, label: &str, button: Option<&str>| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(12.5).color(FG2));
                let Some(text) = button else { return false };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| small_button(ui, text, true).clicked()).inner
            })
            .inner
        };
        ui.add_space(spread);
        let open_versions = heading(ui, t(lang, "basalt_dir"), Some(versions.as_str()).filter(|_| versions::SUPPORTED));
        field(ui, "", &mut e.basalt_dir, true);
        ui.add_space(spread);
        let open_models = heading(ui, t(lang, "model"), Some(&models));
        field(ui, "", &mut e.model, false);
        ui.add_space(spread);
        ui.label(RichText::new(t(lang, "dll_dirs")).size(12.5).color(FG2));
        ui.add(
            egui::TextEdit::multiline(&mut e.dll_dirs)
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(spread);
        let bottom = field(ui, t(lang, "log_dir"), &mut e.log_dir, true);
        self.paths_h = bottom + 4.0 - title - 4.0 * spread;
        self.marks.push(bottom + 2.0); // the outline of the box is drawn outside its rectangle
        (open_setup, open_versions, open_models)
    }

    /// What was found in those folders, the language and, ending at the same height as the paths, saving them.
    fn install_state(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.lang;
        section(ui, t(lang, "sec_state"));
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
                    // (the columns justify their text, and a long path left the words before it full of gaps)
                    let text = RichText::new(format!("• {pr}")).size(12.0).color(ERROR);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| ui.add(egui::Label::new(text).wrap()));
                }
            }
            _ => {}
        }
        if snap.phase.active() {
            ui.label(RichText::new(t(lang, "install_locked")).size(11.5).color(FG3));
        }

        // the room left is shared out above and below the language
        const SAVE_H: f32 = 40.0;
        let bottom = self.marks.first().copied().unwrap_or(0.0);
        let gap = ((bottom - SAVE_H - self.language_h - ui.cursor().top()) / 2.0).max(10.0);
        ui.add_space(gap);
        let top = ui.cursor().top();
        self.language(ui);
        self.language_h = ui.cursor().top() - top;
        ui.add_space((bottom - SAVE_H - ui.cursor().top()).max(10.0));

        let Some(e) = &self.edit else { return };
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
            let typed: Vec<String> = e.dll_dirs.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
            let same_dlls = typed == self.cfg.env_path_prepend;
            let dir = PathBuf::from(e.basalt_dir.trim());
            if e.basalt_dir.trim() != self.cfg.basalt_dir {
                let runtime = versions::Env::of(&self.cfg).runtime(&self.cfg, &dir).unwrap_or_default();
                self.cfg.use_install(&dir, &runtime);
            }
            if !same_dlls {
                self.cfg.env_path_prepend = typed; // what is written there counts more
            }
            self.cfg.log_dir = e.log_dir.trim().to_string();
            let path = e.model.trim();
            if path != self.cfg.model {
                let pack = crate::memory::read_pack(std::path::Path::new(path));
                self.switch_model(path, pack.as_ref(), snap);
            } else {
                self.save();
                self.ctrl.send(Cmd::Probe);
            }
        }
    }

    /// UI language: applied at once (no Save needed), independent of the system language.
    fn language(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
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
        self.halves(ui, Guide::Right, |app, ui| app.about_app(ui, snap), |app, ui| app.about_basalt(ui, snap));
    }

    fn about_app(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.lang;
        self.about_title(ui, &format!("Magma {}", env!("CARGO_PKG_VERSION")), self.icon.as_ref());
        ui.label(RichText::new(t(lang, "about_app")).size(12.5).color(FG2));
        ui.hyperlink("https://github.com/AGS26");
        if updater::SUPPORTED {
            ui.add_space(10.0);
            self.line_up(ui, 0);
            section(ui, t(lang, "sec_updates"));
            self.updates(ui, snap);
        }
    }

    /// Icon, name and version, the same on both columns.
    fn about_title(&self, ui: &mut egui::Ui, text: &str, icon: Option<&egui::TextureHandle>) {
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            if let Some(icon) = icon {
                ui.add(egui::Image::new(icon).fit_to_exact_size(Vec2::splat(28.0)));
            }
            ui.label(RichText::new(text).font(semibold(16.0)).color(FG));
        });
        ui.add_space(4.0);
    }

    fn about_basalt(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.lang;
        let version = snap.probe.as_ref().and_then(|p| p.version.as_deref()).unwrap_or("");
        self.about_title(ui, format!("Basalt {}", version.trim_start_matches('v')).trim_end(), self.basalt_icon.as_ref());
        ui.label(RichText::new(t(lang, "about_basalt")).size(12.5).color(FG2));
        ui.hyperlink("https://basaltllm.com");
        ui.add_space(10.0);
        self.marks.push(ui.cursor().top());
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
                        // everything is read; preparing the GPU takes some seconds more
                        Some(p) if p >= 99.0 => self.t("almost").into(),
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
                // what it is doing now, on the same line: the card does not grow and everything keeps fitting in the window
                let doing = match (&snap.test, snap.phase) {
                    (Some((_, label)), _) if !label.is_empty() => Some(label),
                    // (while it loads, the button says it)
                    (_, Phase::Error) => snap.log_line.as_ref(),
                    _ => None,
                };
                let doing = doing.map(|l| launcher::plain_log(l));
                let notice = short_notice(snap).map(String::from);
                let mono = notice.is_none();
                if let Some(line) = notice.or(doing) {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let text = RichText::new(&line).size(if mono { 11.0 } else { 12.0 }).color(if mono { FG3 } else { FG2 });
                        let text = if mono { text.monospace() } else { text };
                        ui.add(egui::Label::new(text).truncate()).on_hover_text(line);
                    });
                }
            });
            ui.add_space(4.0);
            self.model_selector(ui, snap);
            let base = self.cfg.base_url();
            let up = matches!(snap.phase, Phase::Running | Phase::Idle | Phase::Starting);
            ui.add_enabled_ui(true, |ui| {
                if !up {
                    ui.style_mut().visuals.override_text_color = Some(FG3);
                }
                self.copy_row(ui, self.t("address"), format!("{base}/"));
                self.copy_row(ui, self.t("api"), format!("{base}/v1"));
            });
        });
    }

    /// The models on the disk, to choose the one Basalt will load.
    fn model_selector(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.lang;
        if self.installed.as_ref().is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(2)) {
            let mut files = crate::catalog::installed(&self.cfg.models_dir());
            let current = PathBuf::from(self.cfg.model.trim());
            if !self.cfg.model.trim().is_empty() && !files.contains(&current) {
                files.insert(0, current); // it may be in another folder
            }
            self.installed = Some((Instant::now(), files));
        }
        let files = self.installed.as_ref().map(|x| x.1.clone()).unwrap_or_default();
        let name = |path: &str| config::file_name(path).trim_end_matches(".basalt").to_string();
        let mut chosen = None;
        let mut download = false;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(70.0, 26.0), Sense::hover());
            let font = egui::FontId::proportional(12.5);
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, t(lang, "model_short"), font, FG2);
            let locked = snap.phase.active() && !matches!(snap.phase, Phase::Running | Phase::Idle);
            let current = name(&self.cfg.model);
            let shown = if current.is_empty() { t(lang, "pick_model").to_string() } else { current.clone() };
            let combo = ui.add_enabled_ui(!locked, |ui| {
                egui::ComboBox::from_id_salt("model").selected_text(&shown).truncate().width(ui.available_width()).show_ui(ui, |ui| {
                    for path in &files {
                        let path = path.to_string_lossy().to_string();
                        let is_current = path == self.cfg.model.trim();
                        if ui.selectable_label(is_current, name(&path)).clicked() && !is_current {
                            chosen = Some(path);
                        }
                    }
                    ui.separator();
                    download = ui.selectable_label(false, t(lang, "models_open")).clicked();
                })
            });
            let tip = if locked { format!("{shown}\n{}", t(lang, "models_use_wait")) } else { shown.clone() };
            combo.response.on_hover_text(tip);
        });
        if let Some(path) = chosen {
            if snap.phase.active() {
                self.switching = Some(path); // asks first
            } else {
                let pack = crate::memory::read_pack(std::path::Path::new(&path));
                self.change_model(&path, pack.as_ref(), snap);
            }
        }
        if download {
            self.open_models();
        }
    }

    fn main_button(&mut self, ui: &mut egui::Ui, snap: &Snapshot, height: f32) {
        // loading: the same bar as the test, filled with what Basalt reports
        let id = egui::Id::new("loading-bar");
        if snap.phase == Phase::Starting && !self.quitting {
            let f = snap.health.percent.unwrap_or(0.0) as f32 / 100.0;
            let shown = ui.ctx().animate_value_with_time(id, f, 0.5);
            let line = snap.log_line.as_deref();
            let step = line.and_then(|l| launcher::loading_step(l, snap.health.percent, self.lang));
            // the whole line of the log and what a click does
            let tip = match line.filter(|_| step.is_some()) {
                Some(l) => format!("{}\n{}", launcher::plain_log(l), self.t("test_stop")),
                None => self.t("test_stop").to_string(),
            };
            let text = step.unwrap_or_else(|| format!("{}…", self.t("starting")));
            let resp = progress_button(ui, &text, shown, height).on_hover_text(tip);
            if resp.clicked() {
                self.ctrl.send(Cmd::Stop);
            }
            return;
        }
        ui.ctx().animate_value_with_time(id, 0.0, 0.0); // the next load starts empty
        // stopping: the bar of the load the other way round, as the memory is given back
        let id = egui::Id::new("unloading-bar");
        if snap.phase == Phase::Stopping {
            let ram = crate::controller::ram_gib().map_or(0.0, |r| r.1);
            let (f, key) = snap.stopping.map_or((0.0, "unloading"), |s| (s.fraction(ram), s.step(ram)));
            let shown = ui.ctx().animate_value_with_time(id, f as f32, 0.3);
            progress_bar(ui, self.t(key), shown, height, true);
            return;
        }
        ui.ctx().animate_value_with_time(id, 0.0, 0.0);
        if snap.phase == Phase::Testing {
            let f = snap.test.as_ref().map_or(0.0, |x| x.0);
            // the status and % are already in the card above: the bar only says what clicking it does
            let r = progress_button(ui, self.t("test_stop"), f, height);
            if r.clicked() {
                self.ctrl.cancel_test();
            }
            return;
        }
        if self.setup_button(ui, snap, height) {
            return;
        }
        let (text, primary, enabled) = match snap.phase {
            Phase::Stopped | Phase::Error => (self.t("start"), true, !snap.probing),
            Phase::Starting | Phase::Running | Phase::Idle => (self.t("stop"), false, true),
            Phase::Stopping | Phase::Testing => (self.t("stopping_btn"), false, false),
        };
        if tall_button(ui, text, primary, enabled && !self.quitting, height).clicked() {
            if primary && self.cfg.model.trim().is_empty() {
                self.open_models(); // there is nothing to start: choose or download one
                return;
            }
            self.ctrl.send(if primary { Cmd::Start } else { Cmd::Stop });
        }
    }

    fn messages(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        if let Some((err, text)) = snap.message.as_ref().filter(|_| short_notice(snap).is_none()) {
            ui.add_space(6.0);
            ui.label(
                RichText::new(text)
                    .size(12.5)
                    .color(if *err { ERROR } else { FG2 }),
            );
        }
        // that there is no model is already said above, where it is chosen
        let problems: Vec<&String> = snap.problems.iter().filter(|p| *p != self.t("pf_no_model")).collect();
        // (nor what the button is for, while nothing is installed)
        if !snap.phase.active() && !problems.is_empty() && !snap.probing && !self.needs_setup(snap) {
            ui.add_space(6.0);
            for p in problems {
                ui.label(RichText::new(format!("• {p}")).size(12.5).color(ACCENT));
            }
        }
        let installing = self.setup_run.as_ref().is_some_and(|r| r.going());
        if let Some(text) = self.version_notice(snap).filter(|_| versions::SUPPORTED && !installing) {
            // one line of text, not a button: it takes less room from the rest
            let line = RichText::new(format!("{text}  ·  {}", self.t("ver_see"))).size(12.5).color(ACCENT);
            let r = ui.add(egui::Label::new(line).selectable(false).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand);
            if r.clicked() {
                self.open_versions();
            }
        }
        if let Some(e) = &self.save_error {
            ui.label(RichText::new(e).size(12.0).color(ERROR));
        }
    }

    /// A version of Basalt that has loaded a model here is a tested one: the header no longer warns about it.
    fn mark_tested(&mut self, snap: &Snapshot) {
        let version = snap.probe.as_ref().and_then(|p| p.version.as_deref()).and_then(crate::probe::parse_version);
        let Some(v) = version.filter(|_| snap.phase == Phase::Running && !snap.probing) else { return };
        if crate::probe::parse_version(&self.cfg.tested_version) != Some(v) {
            self.cfg.tested_version = versions::label(v);
            self.save();
        }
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

    /// VRAM and RAM by parts, and the experts left on the SSD: estimated for the current settings or, while Basalt runs,
    /// what it reported. Until there is something to show, the same bars with a highlight running along them.
    /// `column_h`: height the column must reach with this card (0 = only what it needs).
    fn memory_card(&mut self, ui: &mut egui::Ui, snap: &Snapshot, column_h: f32) {
        const PARTS: [(&str, Color32); 4] =
            [("mem_others", MEM_OTHERS), ("mem_fixed", MEM_FIXED), ("mem_experts", MEM_EXPERTS), ("mem_kv", MEM_KV)];
        let lang = self.lang;
        let flags = snap.probe.as_ref().and_then(|p| p.flags.as_ref());
        let args = self.cfg.build_args(flags).0;
        let usage = crate::memory::current(&self.cfg, &args, snap);
        let gb = |x: f64| {
            let s = format!("{x:.1}");
            if lang == Lang::Es { s.replace('.', ",") } else { s }
        };
        ui.add_space(10.0);
        let missing = column_h - ui.min_rect().height();
        card(self.translucent).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let source = match &usage {
                None if !snap.memory_ready => "mem_loading",
                None => "",
                Some(u) if u.measured => "mem_measured",
                Some(u) if u.learned => "mem_learned",
                Some(_) => "mem_estimate",
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(lang, "memory")).font(semibold(14.0)).color(FG));
                if !source.is_empty() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(t(lang, source)).size(11.5).color(FG3));
                    });
                }
            });
            if usage.is_none() && snap.memory_ready {
                let reason = if crate::memory::several_gpus(&args) {
                    "mem_several_gpus"
                } else if snap.pack.is_none() {
                    "mem_no_model"
                } else {
                    "mem_no_gpu"
                };
                ui.add(egui::Label::new(RichText::new(t(lang, reason)).size(12.5).color(FG2)).wrap());
                ui.add_space((missing - CARD_FRAME - ui.min_rect().height() - ui.spacing().item_spacing.y).max(0.0));
                return;
            }

            // one line at most, the most important: (text, details for the "?", colour)
            let note = usage.as_ref().and_then(|u| {
                let fill = |key: &str, x: &str| t(lang, key).replace("{}", x);
                if let Some(x) = u.missing {
                    Some((fill("mem_missing", &gb(x)), t(lang, "mem_missing_help"), ACCENT))
                } else if let Some(x) = u.missing_ram {
                    Some((fill("mem_no_ram", &gb(x)), t(lang, "mem_no_ram_help"), ACCENT))
                } else if let Some(n) = u.context_fits {
                    Some((fill("mem_ctx", &(n / 1024).to_string()), t(lang, "mem_ctx_help"), ACCENT))
                } else if u.ram_short {
                    Some((fill("mem_ram_short", ""), t(lang, "mem_ram_short_help"), ACCENT))
                } else if u.kv_needless {
                    Some((fill("mem_kv_needless", ""), t(lang, "mem_kv_needless_help"), ACCENT))
                } else {
                    u.kv_unknown.then(|| (fill("mem_kv_unknown", ""), t(lang, "mem_kv_unknown_help"), FG2))
                }
            });
            // what is left to reach the height of the other column is shared out between the rows
            let ssd = usage.as_ref().is_none_or(|u| u.experts_total > 0.0);
            let gaps = 3.0 + ssd as u32 as f32 + note.is_some() as u32 as f32;
            let gap = ((missing - self.memory_h) / gaps).clamp(0.0, 18.0);

            for name in ["VRAM", "RAM"] {
                ui.add_space(gap);
                let split = usage.as_ref().map(|u| if name == "VRAM" { &u.vram } else { &u.ram });
                let Some(s) = split else {
                    memory_bar(ui, name, None, &[(0.0, FG3); 4]);
                    continue;
                };
                let sizes = [s.others, s.fixed, s.experts, s.kv];
                let value = format!("{} / {} GB", gb(s.used()), gb(s.total));
                let parts: Vec<_> = sizes.iter().zip(PARTS).map(|(x, p)| (x / s.total.max(0.1), p.1)).collect();
                memory_bar(ui, name, Some(&value), &parts).on_hover_ui(|ui| {
                    ui.set_max_width(300.0);
                    egui::Grid::new(("mem-tip", name)).num_columns(2).spacing([16.0, 3.0]).show(ui, |ui| {
                        let keys = PARTS.iter().map(|p| p.0).chain(["mem_free"]);
                        for (key, x) in keys.zip(sizes.into_iter().chain([s.free()])) {
                            ui.label(RichText::new(t(lang, key)).size(12.5).color(FG2));
                            ui.label(RichText::new(format!("{} GB", gb(x))).monospace().size(12.5).color(FG));
                            ui.end_row();
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(RichText::new(t(lang, "mem_hint")).size(12.0).color(FG2));
                });
            }
            if ssd {
                ui.add_space(gap);
                match &usage {
                    None => {
                        memory_bar(ui, "SSD", None, &[(0.0, FG3)]);
                    }
                    Some(u) => {
                        let amount = if u.tight { "<1".to_string() } else { gb(u.experts_ssd) };
                        let value = format!("{amount} / {} GB", gb(u.experts_total));
                        let parts = [(u.experts_ssd / u.experts_total, MEM_EXPERTS)];
                        memory_bar(ui, "SSD", Some(&value), &parts).on_hover_ui(|ui| {
                            ui.set_max_width(300.0);
                            ui.label(RichText::new(t(lang, "mem_ssd_hint")).size(12.0).color(FG2));
                            if u.tight {
                                ui.label(RichText::new(t(lang, "mem_tight")).size(12.0).color(FG));
                            }
                        });
                    }
                }
            }
            ui.add_space(gap);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (key, col) in PARTS {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(8.0, 18.0), Sense::hover());
                    ui.painter().rect_filled(egui::Rect::from_center_size(r.center(), Vec2::splat(8.0)), 2.0, col);
                    ui.label(RichText::new(t(lang, key)).size(11.5).color(FG2));
                    ui.add_space(4.0);
                }
            });
            if let Some((text, help, col)) = note {
                ui.add_space(gap);
                let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::hover());
                let font = egui::FontId::proportional(12.0);
                ui.painter().text(row.left_center(), egui::Align2::LEFT_CENTER, text, font, col);
                let mark = egui::Rect::from_center_size(row.right_center() - Vec2::new(10.0, 0.0), Vec2::splat(20.0));
                let resp = ui.interact(mark, ui.id().with("memory-note"), Sense::hover());
                question_mark(ui, mark, resp.hovered());
                resp.on_hover_ui(|ui| {
                    ui.set_max_width(290.0);
                    ui.label(RichText::new(help).size(12.5).color(FG2));
                });
            }
            let natural = ui.min_rect().height() + CARD_FRAME - gap * gaps;
            if (natural - self.memory_h).abs() > 0.5 {
                self.memory_h = natural;
                ui.ctx().request_repaint();
            }
        });
    }

    /// Options this computer can use (those for several GPUs only with more than one), as indexes.
    fn shown_options(&self, snap: &Snapshot) -> Vec<usize> {
        let multi_gpu = snap.hw.as_ref().is_some_and(|h| h.gpus > 1);
        (0..self.cfg.options.len()).filter(|i| multi_gpu || !self.cfg.options[*i].multi_gpu).collect()
    }

    /// Launch settings of the main window: the sliders over two columns with the rest.
    fn settings_card(&mut self, ui: &mut egui::Ui, snap: &Snapshot, min_height: f32) {
        let mut changed = false;
        card(self.translucent).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.t("settings")).font(semibold(14.0)).color(FG));
                if snap.phase.active() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(self.t("next_start")).size(11.5).color(FG3));
                    });
                }
            });
            ui.add_space(4.0);
            let shown = self.shown_options(snap);
            let key = |i: &usize| self.cfg.options[*i].key.as_str();
            let of = |keys: &[&str]| -> Vec<usize> {
                keys.iter().filter_map(|k| shown.iter().find(|i| key(i) == *k).copied()).collect()
            };
            let (top, left, mut right) = (of(config::MAIN_TOP), of(config::MAIN_LEFT), of(config::MAIN_RIGHT));
            // custom options of the JSON
            right.extend(shown.iter().filter(|i| {
                self.cfg.options[**i].in_main() && !top.contains(i) && !left.contains(i) && !of(config::MAIN_RIGHT).contains(i)
            }));
            let two = ui.available_width() >= 480.0;
            let rows = (top.len() + if two { left.len().max(right.len()) } else { left.len() + right.len() }) as f32;
            changed |= self.option_rows(ui, snap, &top, self.row_gap);
            if two {
                let spacing = ui.spacing().item_spacing.x;
                ui.spacing_mut().item_spacing.x = 24.0;
                ui.columns(2, |c| {
                    for (ui, rows) in c.iter_mut().zip([&left, &right]) {
                        ui.spacing_mut().item_spacing.x = spacing;
                        changed |= self.option_rows(ui, snap, rows, self.row_gap);
                    }
                });
            } else {
                changed |= self.option_rows(ui, snap, &[left, right].concat(), self.row_gap);
            }
            let natural = ui.min_rect().height() + CARD_FRAME - self.row_gap * rows;
            // when the other column is taller, the rows spread out to end at the same height
            let gap = ((min_height - natural) / rows).clamp(0.0, 16.0);
            if (natural - self.settings_h).abs() > 0.5 || (gap - self.row_gap).abs() > 0.1 {
                self.settings_h = natural;
                self.row_gap = gap;
                ui.ctx().request_repaint();
            }
        });
        if changed {
            self.save();
        }
    }

    /// One row per option: label (width of the longest one) · control (all the remaining width) · fixed column on the
    /// right with the "?". `gap`: extra space after each row. Returns whether something changed.
    fn option_rows(&mut self, ui: &mut egui::Ui, snap: &Snapshot, rows: &[usize], gap: f32) -> bool {
        let lang = self.lang;
        let locked = snap.phase.active();
        let flags = snap.probe.as_ref().and_then(|p| p.flags.as_ref());
        let label_w = rows
            .iter()
            .map(|i| {
                ui.painter()
                    .layout_no_wrap(option_label(lang, &self.cfg.options[*i]), egui::FontId::proportional(13.0), FG2)
                    .size()
                    .x
            })
            .fold(60.0f32, f32::max);
        let limits = config::Limits {
            vram_mib: snap.hw.as_ref().and_then(|h| h.vram_mib),
            ram_mib: snap.hw.as_ref().and_then(|h| h.ram_mib),
            context: self.cfg.option("context").and_then(|o| o.value.trim().parse().ok()),
        };
        let mut changed = false;
        for i in rows {
            let o = &self.cfg.options[*i];
            let note = if self.cfg.option_supported(o, flags) == Some(false) {
                Some((t(lang, "unsupported").to_string(), ACCENT))
            } else if o.flag == "--host" && self.cfg.exposed_without_key() {
                Some((t(lang, "exposed").to_string(), ACCENT))
            } else {
                (!o.note.is_empty()).then(|| (o.note.clone(), FG3))
            };
            let choices = self.cfg.choices_for(o);
            // nothing to choose with this model
            let locked = locked || self.cfg.family().is_some_and(|f| f.ignores(&o.key));
            changed |= option_row(ui, lang, &mut self.cfg.options[*i], &choices, label_w, locked, &limits);
            // notices under the control, aligned with it
            if let Some((text, col)) = note {
                ui.horizontal(|ui| {
                    ui.add_space(label_w + LABEL_GAP);
                    ui.add(egui::Label::new(RichText::new(text).size(11.5).color(col)).wrap());
                });
            }
            ui.add_space(4.0 + gap);
        }
        changed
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
                                let shown = self.value_label(o, v);
                                format!("{}: {shown}", option_label(self.lang, o))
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
                        self.apply_values(&rec);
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

    fn apply_values(&mut self, values: &std::collections::BTreeMap<String, String>) {
        for o in self.cfg.options.iter_mut() {
            if let Some(v) = values.get(&o.key) {
                o.value = v.clone();
            }
        }
        self.save();
    }

    /// A value as the settings show it: the label of the choice, the amount with its unit, or the default if empty.
    fn value_label(&self, o: &config::LaunchOption, v: &str) -> String {
        let v = if v.trim().is_empty() { o.default_hint.as_str() } else { v.trim() };
        if let Some(c) = o.choices.iter().find(|c| c.value == v) {
            let label = choice_label(self.lang, &o.key, c);
            return if o.widget == "slider" { short_tokens(v) } else { label };
        }
        match o.widget.as_str() {
            "range" if o.key == "kv_resident" && v == o.default_hint => t(self.lang, "amount_all").to_string(),
            "range" => config::format_amount(v, &o.range.unit),
            _ => short_tokens(v),
        }
    }

    /// Values Auto would apply and where they come from (test or hardware estimate). The memory options are always
    /// calculated for the machine as it is now, except those the test measured.
    fn auto_values(&self, snap: &Snapshot) -> (std::collections::BTreeMap<String, String>, String) {
        let (mut values, source) = self.auto_base(snap);
        if !values.is_empty() {
            let memory = crate::recommend::memory_options(&self.cfg, &values, snap.pack.as_ref(), snap.machine.as_ref());
            for (key, value) in memory {
                values.entry(key).or_insert(value);
            }
        }
        (values, source)
    }

    fn auto_base(&self, snap: &Snapshot) -> (std::collections::BTreeMap<String, String>, String) {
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

    fn windows(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        // another model was chosen with Basalt running
        if let Some(path) = self.switching.clone() {
            let name = config::file_name(&path).trim_end_matches(".basalt").to_string();
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::new("switch-model")).frame(card(false).inner_margin(20.0)).show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(RichText::new(self.t("switch_title")).font(semibold(16.0)).color(FG));
                ui.add_space(6.0);
                let text = self.t("switch_text").replace("{}", &name);
                ui.add(egui::Label::new(RichText::new(text).size(13.0).color(FG2)).wrap());
                ui.add_space(12.0);
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.columns(2, |c| {
                    if big_button(&mut c[0], self.t("cancel"), false, true).clicked() {
                        answer = Some(false);
                    }
                    if big_button(&mut c[1], self.t("models_switch"), true, true).clicked() {
                        answer = Some(true);
                    }
                });
            });
            if answer.is_some() || modal.should_close() {
                self.switching = None;
            }
            if answer == Some(true) {
                let pack = crate::memory::read_pack(std::path::Path::new(&path));
                self.change_model(&path, pack.as_ref(), snap);
            }
        }
        // tray notice (shown once)
        if self.show_notice {
            egui::Window::new("Magma")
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{LaunchOption, Limits};
    use egui::{Event, Key, Modifiers, PointerButton, Pos2};

    /// One option row in a window without a screen, driven with mouse and keyboard events.
    struct Row {
        ctx: egui::Context,
        option: LaunchOption,
        time: f64,
        /// Times the row said "changed" (each one saves the settings).
        saves: u32,
    }

    const WIDTH: f32 = 500.0;

    impl Row {
        fn new(key: &str, value: &str) -> Self {
            let mut option = Config::default().option(key).unwrap().clone();
            option.value = value.into();
            let mut r = Row { ctx: egui::Context::default(), option, time: 0.0, saves: 0 };
            load_fonts(&r.ctx);
            r.frame(vec![]);
            r
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH, 60.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let limits = Limits { vram_mib: Some(8151), ram_mib: Some(32_400), context: Some(131_072) };
            let (option, saves) = (&mut self.option, &mut self.saves);
            let _ = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    let choices = option.choices.clone();
                    *saves += option_row(ui, Lang::En, option, &choices, 60.0, false, &limits) as u32;
                });
            });
        }

        fn button(&mut self, x: f32, pressed: bool) {
            let pos = egui::pos2(x, 14.0);
            let button = PointerButton::Primary;
            self.frame(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
        }

        fn click(&mut self, x: f32) {
            self.button(x, true);
            self.button(x, false);
        }

        /// x of a point of the bar (0 to 1): after the label (60 + 12), before the box (84 + 8) and the "?" (44).
        fn bar(t: f32) -> f32 {
            let (left, right) = (72.0 + 8.0, WIDTH - 44.0 - 84.0 - 8.0 - 8.0);
            left + (right - left) * t
        }

        fn type_amount(&mut self, text: &str) {
            self.click(WIDTH - 44.0 - 42.0);
            self.frame(vec![]);
            let key = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
            self.frame(vec![if text.is_empty() { key(Key::Backspace) } else { Event::Text(text.into()) }]);
            self.frame(vec![key(Key::Enter)]);
            self.frame(vec![]);
        }
    }

    #[test]
    fn the_button_makes_room() {
        assert_eq!(button_height(400.0, 530.0), 64.0);
        assert_eq!(button_height(480.0, 530.0), 50.0);
        assert_eq!(button_height(700.0, 530.0), 40.0, "never too small to be the main one");
    }

    #[test]
    fn dragging_the_bar() {
        let mut r = Row::new("vram_reserve", "");
        r.button(Row::bar(0.1), true);
        r.frame(vec![Event::PointerMoved(egui::pos2(Row::bar(0.5), 14.0))]);
        assert_eq!(r.saves, 0, "saved only on release");
        r.button(Row::bar(1.0), false);
        assert_eq!((r.option.value.as_str(), r.saves), ("4032", 1)); // half of the VRAM
    }

    #[test]
    fn magnets() {
        // 2048 is at (2048 - 512) / (16128 - 512) = 0.098 of the bar; a bit further it still sticks to it
        let mut r = Row::new("ram_reserve", "8192");
        r.click(Row::bar(0.11));
        assert_eq!(r.option.value, "", "Basalt's default");
        let mut r = Row::new("vram_reserve", "2048");
        r.click(Row::bar(0.075));
        assert_eq!(r.option.value, "512");
        let mut r = Row::new("vram_reserve", "2048");
        r.click(Row::bar(0.12));
        assert_eq!(r.option.value, "", "700, where the automatic value rests");
    }

    #[test]
    fn typing_the_exact_amount() {
        let mut r = Row::new("vram_reserve", "512");
        r.type_amount("700");
        assert_eq!((r.option.value.as_str(), r.saves), ("700", 1)); // replaces the old one; not a step of the bar
        r.type_amount("1 GB");
        assert_eq!(r.option.value, "1024");
        r.type_amount("nonsense");
        assert_eq!(r.option.value, "1024");
        r.type_amount("");
        assert_eq!((r.option.value.as_str(), r.saves), ("", 3)); // Basalt's default
        let mut r = Row::new("context", "131072");
        r.type_amount("100000");
        assert_eq!(r.option.value, "100000");
        r.type_amount("");
        assert_eq!(r.option.value, "100000", "the context cannot be empty");
    }

    #[test]
    fn back_to_the_default() {
        // typing Basalt's default is the same as leaving it empty
        let mut r = Row::new("ram_reserve", "4096");
        r.type_amount("2048");
        assert_eq!(r.option.value, "");
        // a double click on the bar
        let mut r = Row::new("ram_reserve", "4096");
        r.click(Row::bar(0.7));
        assert!(!r.option.value.is_empty());
        r.click(Row::bar(0.7));
        assert_eq!(r.option.value, "");
        let mut r = Row::new("kv_resident", "65536");
        r.click(Row::bar(1.0));
        assert_eq!(r.option.value, "", "the right end is the whole conversation");
        r.click(Row::bar(0.0));
        assert_eq!(r.option.value, "20480", "and the left one, the least Basalt takes");
        r.type_amount("5000");
        assert_eq!(r.option.value, "20480");
        // experts in RAM: the right end is "all that fit"
        let mut r = Row::new("resident_budget", "6");
        r.click(Row::bar(1.0));
        assert_eq!(r.option.value, "");
    }
}
