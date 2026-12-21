//! The window: header, status, main button, /v1/status data, launch settings, footer with Auto/Test and the
//! gear that switches to the settings view (settings.rs).

#[path = "chat.rs"]
pub(super) mod chat_window;
#[path = "first.rs"]
mod first;
#[path = "models.rs"]
mod models;
#[path = "results.rs"]
mod results;
#[path = "settings.rs"]
mod settings;
#[path = "setup.rs"]
mod setup_window;
#[path = "versions.rs"]
mod versions_window;

use super::*;
use crate::api;
use crate::catalog::Catalog;
use crate::config::{self, Config};
use crate::controller::{Cmd, Controller, Phase, Snapshot};
use crate::i18n::{choice_label, t, Lang};
use crate::launcher;
use crate::platform;
use crate::updater::{self, Updater};
use crate::versions::{self, Versions};
use eframe::egui::{self, Align, Color32, CursorIcon, Layout, RichText, Sense, Stroke, Vec2};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A message of the main window, shown in the place of the memory card: what a stop, a start or a save came to, what the
/// state of the server means, what is missing to start.
#[derive(Clone, PartialEq, Debug)]
struct Notice {
    text: String,
    /// Below it, smaller: where to look, or what else to know.
    detail: Option<String>,
    /// The tab of the settings where it is seen to ("Abrir ajustes").
    tab: Option<SettingsTab>,
    tone: Tone,
    source: Source,
    /// The server, or the stop or start, it is about: the same text another time is another notice.
    generation: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tone {
    Error,
    Warning,
    Info,
}

/// Where a notice comes from, which also says how it goes away.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Source {
    /// What a stop, a start or a test came to.
    Message,
    /// The settings could not be saved: "Entendido" forgets that error.
    Save,
    Server,
    /// The simple window shares Basalt on the network without a key (the detailed one says it beside the launch settings).
    Exposed,
    /// What is missing to start: it has no "Entendido" and goes when it is solved.
    Problems,
}

/// What the memory card shows: a message, the memory, or the data of the running server. One tab each, with a dot at
/// the bottom of the card.
#[derive(Clone, PartialEq, Debug)]
enum CardTab {
    Notice(Notice),
    Memory,
    Data,
}

/// The tabs of the memory card fade into each other in this time, in seconds.
const NOTICE_FADE: f32 = 0.2;
/// The row of dots inside the bottom edge of the memory card: what the content leaves above the card's margin for it,
/// the size of a dot, the distance between two, and how many are seen at once (beyond, they slide).
const DOTS_ROOM: f32 = 8.0;
const DOT: f32 = 6.0;
const DOT_STEP: f32 = 13.0;
const DOTS_SEEN: usize = 3;
/// Between what a notice means and where to look about it.
const NOTICE_HINT_GAP: f32 = 4.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum SettingsTab {
    /// Only in the simple mode: what the main window of the detailed one has.
    Launch,
    Basalt,
    Chat,
    App,
    Install,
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
            .with_app_id(super::APP_ID)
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
            let frame = egui::Frame::default().fill(bg()).inner_margin(WINDOW_MARGIN).stroke(Stroke::new(1.0f32, rule()));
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
            platform::round_own_window(title, !is_light());
        }
        close
    }
}

/// A change that needs Basalt stopped first: another model, context or version. It is made only once that stop has gone
/// well; if the stop is refused, nothing changes (not the file, the controller nor what the windows show) and the refusal
/// stays in sight.
struct AfterStop {
    /// Stops counted when it was asked for: the next one is its own.
    stops: u32,
    /// What was seen when it was asked for (the estimates of a new model come from it, as when it was made at once).
    snap: Snapshot,
    change: Change,
}

enum Change {
    Model(String, Option<crate::memory::Pack>),
    Chat(String, u64),
    Install(PathBuf, versions::Runtime),
    First(first::First, bool),
}

/// The chat. It stays here when its window closes: the conversation is the same when it opens again.
struct Chat {
    view: std::sync::Arc<std::sync::Mutex<chat_window::ChatView>>,
    open: bool,
    /// The main window has to go to the tray, as soon as the one of the chat can be seen.
    hide: bool,
    /// The main window comes back when the one of the chat closes.
    back: bool,
}

pub struct BasaltApp {
    ctx: egui::Context,
    ctrl: Controller,
    upd: Updater,
    cfg_path: PathBuf,
    cfg: Config,
    lang: Lang,
    /// The main window, for what `platform` does with it: none where it cannot be shown nor hidden from here.
    hwnd: Option<isize>,
    translucent: bool,
    icon: Option<egui::TextureHandle>,
    basalt_icon: Option<egui::TextureHandle>,
    edit: Option<settings::EditPaths>,
    /// Extra arguments being typed (Settings → Basalt).
    extra_edit: Option<String>,
    /// Height the launch settings need, for the column beside them.
    settings_h: f32,
    /// Extra space between its rows.
    row_gap: f32,
    /// Least width of the names of the options: for the groups of a column to have their controls in line.
    label_w: f32,
    /// Height of the main button: less when the column would not fit in the window.
    button_h: f32,
    /// Height the memory card needs, without the space shared out between its rows.
    memory_h: f32,
    /// The tabs of the memory card: the one chosen, the one drawn (still drawn while it fades out), all of them now, the
    /// messages already seen (a new one comes to the front), those understood (they do not come back until they change), and
    /// the height a message needs.
    card_tab: CardTab,
    card_shown: CardTab,
    card_tabs: Vec<CardTab>,
    notices_seen: Vec<Notice>,
    understood: Vec<Notice>,
    notice_h: f32,
    /// Settings view with two columns: where the column drawn first puts its titles, and its end, for the other one to
    /// line up with it. Empty with a single column.
    marks: Vec<f32>,
    /// Height of the card of the settings.
    tab_h: f32,
    last_learned: u32,
    /// Model files in the models folder, and when they were looked for.
    installed: Option<(Instant, Vec<PathBuf>)>,
    /// File being downloaded (to select it at the end if there is none).
    downloading: Option<PathBuf>,
    /// Model chosen while Basalt runs, waiting for a yes to start again with it.
    switching: Option<String>,
    /// Pending test offer and the release it refers to.
    first: Option<(first::First, Option<String>)>,
    baseline_pending: bool,
    /// What waits for Basalt to stop.
    after_stop: Option<AfterStop>,
    /// The test was chosen there: Basalt starts when its results are seen.
    then_start: bool,
    /// The context recommended for the model in this computer.
    best_context: Option<u64>,
    /// What the context limit was last calculated for.
    limit_for: String,
    show_notice: bool,
    /// Settings view (footer gear) instead of the normal content.
    view_settings: bool,
    /// The window has the tall and narrow shape, and the size it had the last time with each one (narrow, wide).
    narrow: bool,
    sizes: [Option<Vec2>; 2],
    tab: SettingsTab,
    quitting: bool,
    quit_stops: Option<u32>,
    allow_close: bool,
    in_tray: bool,
    /// When to give back the memory that is not used.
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
    chat: Option<Chat>,
    /// `--chat`: opens it as soon as Basalt is up (with `--snapshot`, in the main window).
    chat_wanted: bool,
    /// Basalt was loading in the last update.
    was_loading: bool,
    snapshot: Option<PathBuf>,
    started: Instant,
    shot_sent: bool,
}

impl BasaltApp {
    /// `waited`: what was already working in the tray before there was a window (Linux).
    pub fn new(cc: &eframe::CreationContext<'_>, snapshot: Option<PathBuf>, waited: Option<Controller>) -> Self {
        #[cfg(target_os = "linux")]
        let from_tray = waited.is_some();
        let cfg_path = config::config_path();
        let (cfg, load_error) = match config::load(&cfg_path) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(e)),
        };
        let lang = Lang::from_pref(&cfg.ui.language);
        COLOR_BLIND.store(cfg.ui.color_blind, std::sync::atomic::Ordering::Relaxed);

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
        use_light(wants_light(&cfg.ui.theme, &cc.egui_ctx));
        let translucent = apply_backdrop(cc, &cfg.ui.backdrop);
        if let Some(h) = hwnd {
            #[cfg(windows)]
            {
                platform::dark_title_bar(h, !is_light());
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
        let ctrl = waited.unwrap_or_else(|| Controller::new(cfg.clone(), lang, std::sync::Arc::new(move || ctx.request_repaint())));

        let ctx = cc.egui_ctx.clone();
        let upd = Updater::new(std::sync::Arc::new(move || ctx.request_repaint()));
        if snapshot.is_some() {
            #[cfg(debug_assertions)]
            updater::demo(&upd);
        } else if updater::supported() && cfg.ui.check_updates {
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

        #[cfg(target_os = "linux")]
        if snapshot.is_none() {
            super::tray::set_lang(lang);
            if super::desktop::begin(cc) {
                hwnd = Some(0); // (there is only one: the number says nothing)
                if !from_tray {
                    super::tray::create(ctrl.clone());
                }
                if platform::in_tray() && super::tray::CHAT_REQUESTED.load(std::sync::atomic::Ordering::SeqCst) {
                    // only the chat is wanted
                    platform::hide_window(0);
                    cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                } else if from_tray || platform::has_token() {
                    platform::show_window(0); // the menu of the desktop also waits to see it
                }
            } else if from_tray {
                platform::show_window(0); // (it cannot be hidden any more)
            }
        }

        // opened by Windows when the user signs in
        #[cfg(windows)]
        if let Some(h) = hwnd.filter(|_| snapshot.is_none() && std::env::args().any(|a| a == platform::TO_TRAY)) {
            platform::hide_window(h);
        }
        // (its file is written the first time that something is saved: here, so that this is said only once)
        let first_time = snapshot.is_none() && !cfg_path.exists();
        if first_time {
            let _ = config::save(&cfg_path, &cfg);
        }
        let snapshot_mode = snapshot.is_some();
        let show_results = std::env::args().any(|a| a == "--results");
        let show_models = std::env::args().any(|a| a == "--models");
        let show_versions = std::env::args().any(|a| a == "--versions");
        let show_setup = std::env::args().any(|a| a == "--setup");
        let cfg_simple = cfg.ui.simple;
        let narrow = cfg_simple && !std::env::args().any(|a| a == "--settings");
        let mut app = BasaltApp {
            narrow,
            sizes: [None; 2],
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
            label_w: 0.0,
            button_h: BUTTON_H.1,
            memory_h: 0.0,
            // (debug builds, for `--snapshot`: `MAGMA_CARD_TAB=data` opens the server data tab of the memory card)
            card_tab: if cfg!(debug_assertions) && std::env::var("MAGMA_CARD_TAB").as_deref() == Ok("data") { CardTab::Data } else { CardTab::Memory },
            card_shown: if cfg!(debug_assertions) && std::env::var("MAGMA_CARD_TAB").as_deref() == Ok("data") { CardTab::Data } else { CardTab::Memory },
            card_tabs: vec![],
            notices_seen: vec![],
            understood: vec![],
            notice_h: 0.0,
            marks: vec![],
            tab_h: 0.0,
            last_learned: 0,
            installed: None,
            downloading: None,
            switching: None,
            first: None,
            baseline_pending: true,
            after_stop: None,
            then_start: cfg!(debug_assertions) && show_results && std::env::var_os("MAGMA_FIRST_DEMO").is_some(),
            best_context: None,
            limit_for: String::new(),
            show_notice: false,
            // `--settings [basalt|app|install]`: open straight into the settings view (up to 0.6: advanced, install, about)
            view_settings: std::env::args().any(|a| a == "--settings"),
            // (in the simple mode, what is not in the main window goes first)
            tab: match std::env::args()
                .skip_while(|a| a != "--settings")
                .nth(1)
                .as_deref()
            {
                Some("install" | "about") => SettingsTab::Install,
                Some("app") => SettingsTab::App,
                Some("chat") => SettingsTab::Chat,
                Some("basalt") => SettingsTab::Basalt,
                _ if narrow || cfg_simple => SettingsTab::Launch,
                _ => SettingsTab::Basalt,
            },
            quitting: false,
            quit_stops: None,
            allow_close: false,
            in_tray: platform::in_tray(),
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
            chat: None,
            chat_wanted: std::env::args().any(|a| a == "--chat"),
            was_loading: false,
        };
        if show_models {
            app.open_models();
        }
        if show_versions {
            app.open_versions();
        }
        // the first time, straight to the installation
        if show_setup || (first_time && versions::SUPPORTED && app.cfg.basalt_dir.trim().is_empty() && app.cfg.executable.trim().is_empty()) {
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
        self.best_context = Some(limit);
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
        super::tray::set_lang(self.lang);
        self.save();
    }

    // (option_label / choice_label / field_label are free functions below: they are used while the options are
    // borrowed mutably)
}

fn pick(lang: Lang, (es, en): (&'static str, &'static str)) -> String {
    (if lang == Lang::Es { es } else { en }).to_string()
}

/// Between two cards, a card and a row of buttons, or two columns: always the same, and the margin of the window too.
const BETWEEN: f32 = 16.0;
/// Height of the buttons at the bottom of the window.
const ROW_H: f32 = 34.0;
const GEAR_W: f32 = 44.0;

/// Leaves that space after what was drawn. (egui already adds its own between two things)
fn between(ui: &mut egui::Ui) {
    ui.add_space(BETWEEN - ui.spacing().item_spacing.y);
}

/// Makes what has been drawn as tall as `height`, if it is not already.
fn down_to(ui: &mut egui::Ui, height: f32) {
    if height > ui.min_rect().height() {
        ui.expand_to_include_y(ui.min_rect().top() + height);
    }
}

/// Least and usual height of the main button beside the launch settings.
const BUTTON_H: (f32, f32) = (40.0, 64.0);

/// Height of the main button, in a column whose other parts take `rest`, to be seen whole in `room`.
fn button_height(rest: f32, room: f32) -> f32 {
    (room - rest).clamp(BUTTON_H.0, BUTTON_H.1).floor()
}

/// Label of an option: the built-in one in the current language for known options whose JSON label is one of the
/// standard labels (in any language); a custom label from the JSON is kept as is.
fn option_label(lang: Lang, o: &crate::config::LaunchOption) -> String {
    match crate::i18n::standard_label(&o.key) {
        Some((es, en)) if o.label.is_empty() || o.label == es || o.label == en => pick(lang, (es, en)),
        _ => o.label.clone(),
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
    fn follow_tray(&mut self) {
        if let Some(h) = self.hwnd.filter(|h| platform::asked_to_show(*h)) {
            platform::show_window(h);
        }
        #[cfg(target_os = "linux")]
        if platform::go_on_raising() {
            self.ctx.request_repaint();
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
        if let Some(h) = self.hwnd.filter(|_| platform::has_tray()) {
            platform::hide_window(h);
            #[cfg(target_os = "linux")]
            self.ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Minimized(true));
        }
    }
}

/// `theme`: dark | light | auto.
fn wants_light(theme: &str, ctx: &egui::Context) -> bool {
    match theme {
        "light" => true,
        "auto" => ctx.system_theme() == Some(egui::Theme::Light),
        _ => false,
    }
}

/// Windows 11 Acrylic/Mica backdrop. Returns whether the window ends up translucent.
fn apply_backdrop(cc: &impl raw_window_handle::HasWindowHandle, mode: &str) -> bool {
    #[cfg(windows)]
    {
        let ok = match mode {
            "mica" => window_vibrancy::apply_mica(cc, Some(!is_light())).is_ok(),
            "acrylic" => {
                // (a light window lets less through: what is behind is usually dark)
                let c = bg();
                window_vibrancy::apply_acrylic(cc, Some((c.r(), c.g(), c.b(), if is_light() { 225 } else { 150 }))).is_ok()
            }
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
            alpha(panel(), 240)
        } else {
            panel()
        })
        .stroke(Stroke::new(1.0f32, rule()))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::same(CARD_MARGIN as i8))
}

fn phase_color(p: Phase) -> Color32 {
    match p {
        Phase::Stopped => fg3(),
        Phase::Error => error_color(),
        _ => orange(),
    }
}

/// Status dot with a glow; it pulses while loading or stopping. Grey and still for a server that could not be verified:
/// what it says about loading is not Magma's.
fn status_dot(ui: &mut egui::Ui, phase: Phase, unverified: bool, time: f64) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
    let c = rect.center();
    let col = if unverified { fg2() } else { phase_color(phase) };
    let p = ui.painter();
    let pulse = !unverified && matches!(phase, Phase::Starting | Phase::Stopping);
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
        (_, false) => (alpha(raised(), 120), Stroke::new(1.0f32, rule()), fg3()),
        (true, true) => (
            if hover {
                flame_hover()
            } else {
                flame()
            },
            Stroke::NONE,
            on_flame(),
        ),
        (false, true) => (
            if hover {
                alpha(orange(), 30)
            } else {
                alpha(panel(), 140)
            },
            Stroke::new(1.0f32, if hover { orange() } else { alpha(orange(), 115) }),
            fg(),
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

/// A button in its place, without the colour of the main ones.
fn quiet_button(ui: &mut egui::Ui, rect: egui::Rect, text: &str, enabled: bool) -> egui::Response {
    let resp = ui.interact(rect, egui::Id::new(("quiet", text)), if enabled { Sense::click() } else { Sense::hover() });
    let hover = enabled && resp.hovered();
    let fill = if hover { alpha(orange(), 22) } else { alpha(panel(), if enabled { 140 } else { 80 }) };
    let edge = if hover { alpha(orange(), 160) } else { rule() };
    ui.painter().rect(rect, 7.0, fill, Stroke::new(1.0f32, edge), egui::StrokeKind::Inside);
    let color = match (enabled, hover) {
        (false, _) => alpha(fg3(), 150),
        (_, true) => fg(),
        _ => fg2(),
    };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, semibold(13.0), color);
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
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
    let resp = progress_bar(ui, text, fraction, height, Bar::Filling);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[derive(Clone, Copy, PartialEq)]
enum Bar {
    Filling,
    /// The same with nothing to fill it yet: a light goes through it, so that it is seen that something is going on.
    Beginning,
    /// The same, and it is not a button.
    Waiting,
    /// With the colours swapped, for what is going away: it starts all orange, and it is not a button.
    Emptying,
}

fn progress_bar(ui: &mut egui::Ui, text: &str, fraction: f32, height: f32, bar: Bar) -> egui::Response {
    let emptying = bar == Bar::Emptying;
    let sense = if matches!(bar, Bar::Emptying | Bar::Waiting) { Sense::hover() } else { Sense::click() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), sense);
    let p = ui.painter();
    let full = if !emptying && resp.hovered() { flame_hover() } else { flame() };
    let (done, rest) = if emptying { (empty(), full) } else { (full, empty()) };
    let (on_done, on_rest) = if emptying { (fg(), on_flame()) } else { (on_flame(), fg()) };
    p.rect_filled(rect, 7.0, rest);
    if matches!(bar, Bar::Beginning | Bar::Waiting) {
        let half = rect.width() * 0.22;
        let t = (ui.input(|i| i.time) / 1.5).fract() as f32;
        let x = egui::lerp(rect.left() - half..=rect.right() + half, t);
        let mut light = egui::Mesh::default();
        let most = (85.0 * (t * std::f32::consts::PI).sin()) as u8; // it comes and goes softly at the ends
        for (dx, strength) in [(-half, 0), (0.0, most), (half, 0)] {
            for y in [rect.top(), rect.bottom()] {
                light.colored_vertex(egui::pos2(x + dx, y), alpha(flame(), strength));
            }
        }
        for [a, b, c] in [[0, 1, 2], [1, 2, 3], [2, 3, 4], [3, 4, 5]] {
            light.add_triangle(a, b, c);
        }
        p.with_clip_rect(rect.shrink2(Vec2::new(3.0, 1.0)).intersect(p.clip_rect())).add(light);
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }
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
        Stroke::new(1.0f32, alpha(orange(), 140)),
        egui::StrokeKind::Inside,
    );
    // two-colour text: dark over the filled part, light over the empty part
    let galley = |c: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), semibold(15.0), c);
        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 28.0);
        ui.painter().layout_job(job)
    };
    let pos = rect.center() - galley(fg()).size() / 2.0;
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
    tall_window_button(ui, kind, 30.0)
}

fn tall_window_button(ui: &mut egui::Ui, kind: WinButton, height: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(42.0, height), Sense::click());
    let hover = resp.hovered();
    let p = ui.painter();
    if hover {
        let fill = if kind == WinButton::Close { Color32::from_rgb(0xc4, 0x2b, 0x1c) } else { alpha(raised(), 170) };
        p.rect_filled(rect, 0.0, fill);
    }
    let col = if hover { fg() } else { fg2() };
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
    ui.label(RichText::new(text).font(semibold(13.5)).color(fg()));
    ui.add_space(2.0);
}

/// Button with a minimalist drawn gear (no font dependency). Orange while the settings view is open.
fn gear_button(ui: &mut egui::Ui, rect: egui::Rect, active: bool) -> egui::Response {
    let resp = ui.interact(rect, egui::Id::new("gear"), Sense::click());
    let hover = resp.hovered();
    let p = ui.painter();
    p.rect_filled(
        rect,
        7.0,
        if active {
            alpha(orange(), 40)
        } else if hover {
            alpha(raised(), 140)
        } else {
            alpha(panel(), 120)
        },
    );
    p.rect_stroke(
        rect,
        7.0,
        Stroke::new(
            1.0f32,
            if active {
                orange()
            } else if hover {
                alpha(orange(), 110)
            } else {
                rule()
            },
        ),
        egui::StrokeKind::Inside,
    );
    let col = if active || hover { orange() } else { fg2() };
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
            .color(if enabled { fg() } else { fg3() }),
    )
    // (in cream, a veil that fades when it is disabled would end up brighter than the others)
    .fill(if is_light() { panel() } else { alpha(panel(), 120) })
    .stroke(Stroke::new(1.0f32, rule()))
    .corner_radius(6.0);
    let r = ui.add_enabled(enabled, b);
    if enabled {
        r.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        r
    }
}

/// A button of a notice: the one that closes it in orange, so that it stands out.
fn notice_button(text: &str, primary: bool) -> egui::Button<'static> {
    let (color, fill, stroke) = if primary {
        (on_flame(), flame(), Stroke::NONE)
    } else {
        (fg(), if is_light() { panel() } else { alpha(panel(), 120) }, Stroke::new(1.0f32, rule()))
    };
    egui::Button::new(RichText::new(text).size(12.5).color(color)).fill(fill).stroke(stroke).corner_radius(6.0)
}

/// From the bottom border of the memory card to the middle of its row of dots: halfway between the border and what is
/// above them.
fn dots_center() -> f32 {
    (CARD_FRAME / 2.0 + DOTS_ROOM) / 2.0
}

/// Spaces that must not break a line: inside parentheses and «quotes», and around an arrow ("Ajustes → Basalt"). A path
/// to a setting is read as one thing; a line more is better than half of it on each line.
fn keep_together(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut depth = 0usize;
    let mut out = String::with_capacity(text.len());
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '(' | '«' => depth += 1,
            ')' | '»' => depth = depth.saturating_sub(1),
            _ => {}
        }
        let arrow = chars.get(i + 1) == Some(&'→') || (i > 0 && chars[i - 1] == '→');
        out.push(if c == ' ' && (depth > 0 || arrow) { '\u{a0}' } else { c });
    }
    out
}

fn question_mark(ui: &egui::Ui, rect: egui::Rect, active: bool) {
    let col = if active { orange() } else { fg3() };
    ui.painter().circle_stroke(rect.center(), 8.0, Stroke::new(1.2f32, col));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "?", semibold(11.5), col);
}

/// Outline of a polygon with its corners rounded by `radius`: each corner a curve between its two edges.
fn rounded(corners: &[egui::Pos2], radius: f32) -> Vec<egui::Pos2> {
    let n = corners.len();
    let mut out = Vec::with_capacity(n * 7);
    for i in 0..n {
        let (prev, at, next) = (corners[(i + n - 1) % n], corners[i], corners[(i + 1) % n]);
        let a = at + (prev - at).normalized() * radius.min((prev - at).length() / 2.0);
        let b = at + (next - at).normalized() * radius.min((next - at).length() / 2.0);
        for k in 0..=6 {
            let s = k as f32 / 6.0;
            let p = a.to_vec2() * (1.0 - s) * (1.0 - s) + at.to_vec2() * 2.0 * s * (1.0 - s) + b.to_vec2() * s * s;
            out.push(p.to_pos2());
        }
    }
    out
}

/// Orange warning triangle, in the place and size of the "?": as wide as its circle, with the same line and rounded tips.
/// The "!" is drawn, not written (a font would place it differently on each system), halfway between the inside of the
/// tip and the inside of the base.
fn warning_mark(ui: &egui::Ui, rect: egui::Rect) {
    let (c, col) = (rect.center(), orange());
    let corners = [c + Vec2::new(0.0, -8.9), c + Vec2::new(9.1, 7.2), c + Vec2::new(-9.1, 7.2)];
    ui.painter().add(egui::Shape::closed_line(rounded(&corners, 2.6), Stroke::new(1.2f32, col)));
    let (bar, gap, dot) = (5.6, 1.0, 0.8);
    let top = (-7.2 + 6.6) / 2.0 - (bar + gap + 2.0 * dot) / 2.0;
    ui.painter().rect_filled(egui::Rect::from_min_max(c + Vec2::new(-0.75, top), c + Vec2::new(0.75, top + bar)), 0.75, col);
    ui.painter().circle_filled(c + Vec2::new(0.0, top + bar + gap + dot), dot, col);
}

/// Closes a popup as soon as the pointer leaves its button and it (with a margin to cross the gap between them).
fn close_when_left(ui: &egui::Ui, button: egui::Rect, popup: egui::Rect) {
    let bridge = egui::Rect::from_min_max(
        egui::pos2(button.left() - 6.0, button.top().min(popup.top())),
        egui::pos2(button.right() + 6.0, button.bottom().max(popup.bottom())),
    );
    let inside = ui.input(|i| i.pointer.hover_pos()).map_or(false, |p| {
        button.expand(6.0).contains(p) || popup.expand(10.0).contains(p) || bridge.contains(p)
    });
    if !inside {
        ui.memory_mut(|m| m.close_popup());
    }
}

/// Warning triangle in the place of the "?" of an option that cannot be used, opening why. Its popup opens to the left,
/// from the right edge of the triangle, so that it stays inside the card's column.
fn warning_button(ui: &mut egui::Ui, key: &str, title: &str, text: &str, width: f32) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
    let id = ui.make_persistent_id(("warning", key));
    warning_mark(ui, rect);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    if !ui.memory(|m| m.is_popup_open(id)) {
        return;
    }
    let popup = egui::Area::new(id)
        .kind(egui::UiKind::Popup)
        .order(egui::Order::Foreground)
        .fixed_pos(rect.right_bottom())
        .pivot(egui::Align2::RIGHT_TOP)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style())
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| help_body(ui, title, text));
                })
                .response
                .rect
        })
        .inner;
    close_when_left(ui, rect, popup);
}

/// "?" button that opens an explanation of the setting. Lines starting with "• " are shown as bullets, with the part
/// before ":" highlighted (the value) and the rest as the explanation.
fn help_button<S: AsRef<str>>(ui: &mut egui::Ui, key: &str, title: &str, text: impl FnOnce() -> S, width: f32) {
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
                help_body(ui, title, text().as_ref())
            });
            ui.min_rect()
        },
    );
    if let Some(popup) = popup_rect {
        close_when_left(ui, rect, popup);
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
    tinted_slider(ui, id_key, value, scale, rest, width, enabled, orange())
}

/// The same with another colour in the place of the orange.
#[allow(clippy::too_many_arguments)]
fn tinted_slider(ui: &mut egui::Ui, id_key: &str, value: &mut String, scale: &Scale, rest: Option<u64>, width: f32, enabled: bool, tint: Color32) -> bool {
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
    // disabled, greyed out the way egui greys the lists and boxes beside it
    let mut p = ui.painter().clone();
    if !enabled {
        p.set_fade_to_color(Some(ui.visuals().fade_out_to_color()));
    }
    p.rect_filled(track, 2.0, alpha(raised(), 220));
    let fill_col = if active {
        tint
    } else if enabled && !by_default {
        fg3()
    } else {
        alpha(fg3(), 110)
    };
    p.rect_filled(egui::Rect::from_min_max(track.left_top(), egui::pos2(knob.x, track.bottom())), 2.0, fill_col);
    {
        let (Scale::Stops(marks) | Scale::Linear(_, _, marks)) = scale;
        for s in *marks {
            let x = track.left() + track.width() * scale.position(*s as f64);
            let c = if x <= knob.x + 0.5 { fill_col } else { alpha(fg3(), 150) };
            p.circle_filled(egui::pos2(x, track.center().y), 2.2, c);
        }
    }
    if active {
        p.circle_filled(knob, 11.0, alpha(tint, 45));
    }
    let knob_col = match (active, hover, enabled) {
        (true, ..) => tint,
        (_, true, _) => fg(),
        (_, _, true) => fg2(),
        _ => fg3(),
    };
    if by_default && !active {
        p.circle_filled(knob, 7.0, panel());
        p.circle_stroke(knob, 6.2, Stroke::new(1.6f32, if hover { fg2() } else { fg3() }));
    } else {
        p.circle_filled(knob, 7.0, knob_col);
        p.circle_stroke(knob, 7.0, Stroke::new(1.0f32, alpha(bg(), 200)));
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
        (true, false) => fg(),
        _ => fg3(),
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


/// One memory: name, bar by parts (fractions of the total; the empty end is what stays free) and "used / total". The
/// parts grow smoothly to their size. Without a value yet, an orange highlight runs along the empty bar.
fn memory_bar(ui: &mut egui::Ui, name: &str, value: Option<&str>, parts: &[(f64, Color32)]) -> egui::Response {
    const GAP: f32 = 2.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
    let p = ui.painter();
    let y = rect.center().y;
    let mono = egui::FontId::monospace(12.0);
    p.text(egui::pos2(rect.left(), y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(13.0), fg2());
    if let Some(value) = value {
        p.text(egui::pos2(rect.right(), y), egui::Align2::RIGHT_CENTER, value, mono, fg());
    }
    let bar = egui::Rect::from_min_max(egui::pos2(rect.left() + 44.0, y - 5.0), egui::pos2(rect.right() - 108.0, y + 5.0));
    p.rect_filled(bar, 3.0, alpha(raised(), 150));
    let mut x = bar.left();
    for (i, (fraction, col)) in parts.iter().enumerate() {
        // (by steps of about a point: the amounts change all the time, and each change would be drawn many times)
        let fraction = (*fraction as f32 * 200.0).round() / 200.0;
        let shown = ui.ctx().animate_value_with_time(egui::Id::new(("memory-bar", name, i)), fraction, 0.35);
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
                mesh.colored_vertex(egui::pos2(center + dx, y), alpha(orange(), a));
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
    ui.label(RichText::new(title).font(semibold(14.0)).color(fg()));
    ui.add_space(2.0);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            ui.add_space(4.0);
        } else if let Some(rest) = line.strip_prefix("• ") {
            let (value, expl) = rest.split_once(':').unwrap_or((rest, ""));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("•  ").size(12.5).color(orange()));
                ui.label(RichText::new(value.trim()).size(12.5).color(fg()));
                if !expl.is_empty() {
                    ui.label(
                        RichText::new(format!(": {}", expl.trim()))
                            .size(12.5)
                            .color(fg2()),
                    );
                }
            });
        } else {
            ui.label(RichText::new(line).size(12.5).color(fg2()));
        }
    }
}

/// Always the same number from 0 to 1 for each `i`.
fn noise(i: i32) -> f32 {
    let x = (i as f32 * 12.9898).sin() * 43758.547;
    x - x.floor()
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Basalt columns that stand on the card whose top is `base`, up to its `right` end: higher towards the right, with some
/// tops still hot. They stay under the window buttons and the notice about updates and clear of the title, and there are
/// none if there is no room for them.
fn columns(ctx: &egui::Context, base: f32, right: f32) {
    /// Under the buttons of the header, which are 30 high.
    const TOP: f32 = 34.0;
    /// Width of a column, and half the height of its top.
    const W: f32 = 19.0;
    const TOP_H: f32 = 3.6;
    const ROWS: i32 = 3;
    // (the title and, in the settings, the tabs are on the left)
    let left = (ctx.screen_rect().width() * 0.46).max(TITLE_W + 110.0);
    let right = right - 6.0; // the corner of the card is round
    if right - left < 100.0 {
        return;
    }
    // behind everything else, over the header and the content
    let p = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(egui::Rect::from_min_max(egui::pos2(left, TOP), egui::pos2(right, base)));
    let stones = stone();
    for row in 0..ROWS {
        // the ones at the back first: higher, and darker
        let depth = row as f32;
        for i in 0..((right - left) / W) as i32 {
            let x = right - W * (i as f32 + if row % 2 == 1 { 1.0 } else { 0.5 });
            let u = ((x - left) / (right - left)).clamp(0.0, 1.0);
            let rise = 0.06 + 0.94 * u * u * (3.0 - 2.0 * u);
            let height = (base - TOP) * rise * (0.62 + 0.38 * noise(i * 7 + row * 31)) * (1.0 - depth * 0.27);
            // the first ones only show their top from behind the card. (Nothing fades out: the background is translucent, so
            // there is no colour to fade to, and see-through columns would show the ones behind)
            let y = base - height + TOP_H + 1.0;
            let shade = |c: Color32| mix(bg(), c, 0.55 + 0.22 * depth);
            let edge = Stroke::new(1.0f32, shade(stones[4]));
            let (a, b) = (W * 0.5, W * 0.225);
            for (side, (from, to)) in [((-a, 0.0), (-b, TOP_H)), ((-b, TOP_H), (b, TOP_H)), ((b, TOP_H), (a, 0.0))].into_iter().enumerate() {
                let corners = vec![egui::pos2(x + from.0, y + from.1), egui::pos2(x + to.0, y + to.1), egui::pos2(x + to.0, base), egui::pos2(x + from.0, base)];
                p.add(egui::Shape::convex_polygon(corners, shade(stones[side]), edge));
            }
            let hot = noise(i * 13 + row * 57 + 5) > 0.83;
            let top = if hot { mix(bg(), flame(), 0.85) } else { shade(stones[3]) };
            let corners = [(-a, 0.0), (-b, -TOP_H), (b, -TOP_H), (a, 0.0), (b, TOP_H), (-b, TOP_H)].map(|(dx, dy)| egui::pos2(x + dx, y + dy));
            p.add(egui::Shape::convex_polygon(corners.to_vec(), top, edge));
        }
    }
}

/// Room for the name of the app and the address in the header, which nothing else takes.
const TITLE_W: f32 = 290.0;
/// From this width on, the main window and the settings use two columns.
const WIDE: f32 = 700.0;
const LABEL_GAP: f32 = 12.0;

/// Label, control and side column of one option (see `option_rows`). Returns whether it changed.
/// `choices`: the ones of the option that can be used with the current model. `unusable`: why the selected Basalt cannot
/// take it; then its name is orange, its control greyed out and a warning triangle opens the reason in the place of the
/// "?", without a line of its own (the card keeps its size).
#[allow(clippy::too_many_arguments)]
fn option_row(ui: &mut egui::Ui, lang: Lang, o: &mut crate::config::LaunchOption, choices: &[config::Choice], label_w: f32, locked: bool, limits: &config::Limits, family: Option<&crate::family::Family>, unusable: Option<&str>) -> bool {
    let locked = locked || unusable.is_some();
    const SIDE: f32 = 32.0;
    const BOX: f32 = 84.0;
    // (as tall as the tallest of them, a list: so the rows of two columns stay in line)
    const ROW_H: f32 = 30.0;
    let mut changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (lr, _) = ui.allocate_exact_size(Vec2::new(label_w + LABEL_GAP, ROW_H), Sense::hover());
            ui.painter().text(
                lr.left_center(),
                egui::Align2::LEFT_CENTER,
                option_label(lang, o),
                egui::FontId::proportional(13.0),
                if unusable.is_some() { orange() } else { fg2() },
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
                    ui.set_max_width(w); // (a list with a long text would push the rest out of the card)
                    if o.choices.is_empty() {
                        let path = matches!(o.widget.as_str(), "file" | "save");
                        let hint = match o.default_hint.as_str() {
                            "" => t(lang, "by_default").to_string(),
                            v => format!("{}: {v}", t(lang, "by_default")),
                        };
                        let field = egui::TextEdit::singleline(&mut o.value)
                            .hint_text(RichText::new(hint).color(fg3()))
                            .vertical_align(Align::Center);
                        let r = ui.add_sized([if path { w - 36.0 } else { w }, 26.0], field);
                        if o.widget == "number" && r.changed() {
                            o.value.retain(|c| c.is_ascii_digit() || c == '.');
                        }
                        changed |= r.lost_focus();
                        if path {
                            ui.add_space(6.0);
                            ui.spacing_mut().button_padding.x = 4.0; // (in some fonts the dots are wide)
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
            let place = egui::Rect::from_center_size(side_center, Vec2::splat(20.0));
            if let Some(why) = unusable {
                // (also where there is no "?", as beside the context)
                let mut c = ui.new_child(egui::UiBuilder::new().max_rect(place));
                warning_button(&mut c, &o.key, &option_label(lang, o), why, 290.0);
            // help can be opened even while the settings are locked
            } else if !o.hide_help && (!o.help.trim().is_empty() || crate::i18n::standard_label(&o.key).is_some()) {
                let mut c = ui.new_child(egui::UiBuilder::new().max_rect(place));
                help_button(&mut c, &o.key, &option_label(lang, o), || {
                    crate::i18n::launch_help(lang, o, choices, family, limits)
                }, 290.0);
            }
        });
    changed
}

// ------------------------------------------------------------------------------------------------ eframe::App

impl eframe::App for BasaltApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.snapshot.is_none() {
            crate::attach::forget_pasted();
        }
        #[cfg(target_os = "linux")]
        platform::wayland::stop();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.translucent {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            egui::Rgba::from(bg()).to_array()
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        super::pace(ctx);
        self.follow_theme(ctx, frame);
        let snap = self.ctrl.snapshot();
        if self.baseline_pending {
            if let Some(release) = snap.probed_release(&self.cfg) {
                self.baseline_pending = false;
                if self.cfg.baseline_tests(&release) {
                    self.save();
                }
            }
        }
        // (what it has just asked for is seen at once: no "stopped" between the stop and the start of a change)
        let snap = if self.settle_change(&snap) { self.ctrl.snapshot() } else { snap };
        debug_log_pointer(ctx);
        // new test result: it becomes Auto's recommendation (saved to the JSON)
        if snap.test_done != self.last_test_done {
            self.last_test_done = snap.test_done;
            if let Some((model, rec)) = snap.test_result.clone() {
                let current = self.cfg.record_test(&model, rec);
                self.save();
                if current {
                    self.open_results();
                } else {
                    self.then_start = false;
                }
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

        self.follow_tray();
        super::tray::refresh(&self.ctrl);
        if super::tray::QUIT_REQUESTED.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.quitting = !self.unsaved_file(ctx, &snap);
        }
        if !snap.probe_pending(&self.cfg) && super::tray::START_REQUESTED.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.start(&snap);
        }
        self.chat_wanted |= super::tray::CHAT_REQUESTED.swap(false, std::sync::atomic::Ordering::SeqCst);
        self.handle_snapshot(ctx);
        if self.chat_wanted && self.snapshot.is_some() {
            self.chat_in_main(ctx, &snap);
            return;
        }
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
        self.handle_close(ctx, &snap);
        self.follow_shape(ctx);
        if !self.in_tray {
            self.main_window(ctx, &snap);
        }
        self.windows(ctx, &snap);
        self.results_window(ctx, &snap);
        self.models_window(ctx, &snap);
        self.versions_window(ctx, &snap);
        self.setup_window(ctx, &snap);
        self.chat_window(ctx, &snap);
        resize_edges(ctx);

        let fast = !self.in_tray
            && (matches!(snap.phase, Phase::Starting | Phase::Stopping | Phase::Testing)
                || self.copied.is_some()
                || matches!(self.upd.state(), updater::State::Downloading(..)));
        ctx.request_repaint_after(Duration::from_millis(if fast { 50 } else { 1000 }));
    }
}

impl BasaltApp {
    /// Dark or light, as chosen in the settings or, if so chosen, as the system is now.
    fn follow_theme(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if !use_light(wants_light(&self.cfg.ui.theme, ctx)) {
            return;
        }
        super::theme(ctx, self.translucent);
        if self.translucent {
            apply_backdrop(frame, &self.cfg.ui.backdrop);
        }
        #[cfg(windows)]
        if let Some(h) = self.hwnd {
            platform::dark_title_bar(h, !is_light());
        }
        #[cfg(not(windows))]
        let _ = frame;
        ctx.request_repaint_of(chat_window::id());
    }

    fn chat_server(&self, snap: &Snapshot) -> chat_window::Server {
        let name = config::file_name(&self.cfg.model).trim_end_matches(".basalt").to_string();
        // what a server that could not be verified says about its model is not taken
        let said = Some(&snap.health).filter(|_| snap.server.identity == crate::controller::server::Identity::Verified);
        chat_window::Server {
            access: snap.server,
            phase: snap.phase,
            restarting: snap.restarting,
            percent: said.and_then(|h| h.percent).map(f64::round),
            model: said.and_then(|h| h.model.clone()).unwrap_or_else(|| name.clone()),
            name,
            context: said.and_then(|h| h.max_context),
            lang: self.lang,
            percent_used: self.cfg.ui.chat_percent,
            size: self.cfg.ui.chat_size.clamp(10.0, 30.0),
        }
    }

    /// Opens the chat, or brings it to the front. The main window goes to the tray meanwhile.
    fn open_chat(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let server = self.chat_server(snap);
        let dir = self.cfg_path.with_file_name("chats");
        let chat = self.chat.get_or_insert_with(|| Chat {
            view: std::sync::Arc::new(std::sync::Mutex::new(chat_window::ChatView::new(self.ctrl.clone(), server, dir))),
            open: false,
            hide: false,
            back: false,
        });
        if chat.open {
            ctx.send_viewport_cmd_to(chat_window::id(), egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(chat_window::id(), egui::ViewportCommand::Focus);
            #[cfg(target_os = "linux")]
            platform::raise(true);
        } else {
            let mut view = chat.view.lock().unwrap_or_else(|e| e.into_inner());
            #[cfg(debug_assertions)]
            view.demo(ctx);
            view.open();
            drop(view);
            chat.open = true;
        }
        chat.hide = !self.in_tray && platform::has_tray();
        chat.back |= chat.hide;
        ctx.request_repaint();
    }

    /// There is a file in the chat that is not saved: instead of closing the app, the chat comes to the front and asks.
    fn unsaved_file(&mut self, ctx: &egui::Context, snap: &Snapshot) -> bool {
        let has_to_wait = |c: &Chat| c.view.lock().unwrap_or_else(|e| e.into_inner()).has_to_wait();
        let wait = self.chat.as_ref().is_some_and(has_to_wait);
        if wait {
            self.open_chat(ctx, snap);
            ctx.request_repaint_of(chat_window::id());
        }
        wait
    }

    fn chat_window(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let loading = snap.phase == Phase::Starting;
        let loaded = std::mem::replace(&mut self.was_loading, loading) && snap.can_chat();
        self.chat_wanted |= loaded && self.cfg.ui.chat_at_start;
        if self.chat_wanted && snap.can_chat() {
            self.chat_wanted = false;
            self.open_chat(ctx, snap);
        }
        let server = self.chat_server(snap);
        let Some(chat) = self.chat.as_mut().filter(|c| c.open) else { return };
        let mut view = chat.view.lock().unwrap_or_else(|e| e.into_inner());
        if view.follow(server) {
            ctx.request_repaint_of(chat_window::id());
        }
        let effort = std::mem::take(&mut view.effort_changed).then(|| view.effort.clone());
        let wants = if !view.closed && snap.probe_pending(&self.cfg) && matches!(view.wants, Some(chat_window::Want::Use(..) | chat_window::Want::Start)) {
            None // keep the request until the selected installation has been checked
        } else {
            view.wants.take()
        };
        if std::mem::take(&mut view.rest) || view.closed {
            self.free_memory_at = Some(Instant::now() + Duration::from_secs(2));
        }
        if view.closed {
            drop(view);
            chat.open = false;
            if let Some(h) = self.hwnd.filter(|_| std::mem::take(&mut chat.back)) {
                platform::show_window(h);
            }
            #[cfg(target_os = "linux")]
            platform::wayland::chat_ended();
            self.save_effort(effort);
            return;
        }
        let hide = view.frames >= 3 && std::mem::take(&mut chat.hide);
        let builder = view.builder(ctx.input(|i| i.viewport().outer_rect));
        drop(view);
        let view = chat.view.clone();
        ctx.show_viewport_deferred(chat_window::id(), builder, move |ctx, class| {
            super::pace(ctx);
            view.lock().unwrap_or_else(|e| e.into_inner()).show(ctx, class);
        });
        if hide {
            self.hide_to_tray();
        }
        self.save_effort(effort);
        match wants {
            Some(chat_window::Want::Models) => {
                let models = self.models_for_chat(snap);
                if let Some(chat) = &self.chat {
                    chat.view.lock().unwrap_or_else(|e| e.into_inner()).show_models(models);
                    ctx.request_repaint_of(chat_window::id());
                }
            }
            Some(chat_window::Want::Use(path, context)) => self.use_from_chat(&path, context, snap),
            Some(chat_window::Want::Start) => self.start(snap),
            None => {}
        }
    }

    /// The models on the disk with the context each one admits, the recommended one and the one it would have.
    fn models_for_chat(&self, snap: &Snapshot) -> Vec<chat_window::ModelRow> {
        let machine = crate::memory::idle_machine(snap);
        let current = self.cfg.model.trim();
        let mut files = crate::catalog::installed(&self.cfg.models_dir());
        if !current.is_empty() && !files.iter().any(|f| f.as_path() == std::path::Path::new(current)) {
            files.insert(0, current.into());
        }
        let row = |file: &PathBuf| {
            let path = file.to_string_lossy().to_string();
            let mut cfg = self.cfg.clone();
            let pack = crate::memory::read_pack(file);
            let set = cfg.option("context").map(|o| o.value.clone()).unwrap_or_default();
            crate::recommend::use_model(&mut cfg, &path, pack.as_ref(), snap);
            // (the one in use is the one that is running, even if it was chosen by hand)
            let value = if path == current { set } else { cfg.option("context").map(|o| o.value.clone()).unwrap_or_default() };
            let max = cfg.model_max_context();
            chat_window::ModelRow {
                current: path == current,
                name: config::file_name(&path).trim_end_matches(".basalt").to_string(),
                max,
                recommended: crate::recommend::context_limit(&cfg, pack.as_ref(), machine.as_ref()).filter(|_| machine.is_some()),
                context: value.parse().unwrap_or(0),
                stops: cfg.option("context").map(|o| o.all_stops().into_iter().filter(|s| *s <= max).collect()).unwrap_or_default(),
                path,
            }
        };
        files.iter().map(row).collect()
    }

    /// Starts Basalt again with the model and the context chosen in the chat.
    fn use_from_chat(&mut self, path: &str, context: u64, snap: &Snapshot) {
        let up = matches!(snap.phase, Phase::Running | Phase::Idle);
        if snap.phase.active() && !up {
            return; // starting, stopping or testing
        }
        if snap.offers_test(&self.cfg, path) {
            return self.ask_first(first::First::Chat(path.into(), context), snap);
        }
        if up {
            return self.stop_then(Change::Chat(path.into(), context), snap);
        }
        self.chat_change(path, context, snap);
    }

    fn chat_change(&mut self, path: &str, context: u64, snap: &Snapshot) {
        if path != self.cfg.model.trim() {
            let pack = crate::memory::read_pack(std::path::Path::new(path));
            self.switch_model(path, pack.as_ref(), snap);
        }
        self.cfg.choose_context(context);
        self.save();
        self.ctrl.send(Cmd::Start);
    }

    /// Stops Basalt, and makes `change` only if it stops (see `AfterStop`).
    fn stop_then(&mut self, change: Change, snap: &Snapshot) {
        self.ctrl.send(Cmd::Change);
        self.after_stop = Some(AfterStop { stops: snap.stops, snap: snap.clone(), change });
    }

    /// Once the stop it waited for has ended: the change, if it went well. True if something was done.
    fn settle_change(&mut self, snap: &Snapshot) -> bool {
        if self.after_stop.as_ref().is_none_or(|a| snap.stops == a.stops) {
            return false;
        }
        let Some(AfterStop { snap: then, change, .. }) = self.after_stop.take() else { return false };
        if snap.refused || self.quitting {
            return false; // the controller keeps the refusal in sight
        }
        match change {
            Change::Model(path, pack) => {
                self.switch_model(&path, pack.as_ref(), &then);
                self.ctrl.send(Cmd::Start);
            }
            Change::Chat(path, context) => self.chat_change(&path, context, &then),
            Change::Install(dir, runtime) => {
                self.install_change(&dir, &runtime);
                self.ctrl.send(Cmd::Start);
            }
            Change::First(first, test) => self.first_change(first, test, &then),
        }
        true
    }

    /// The level of thinking chosen in the chat is the one it has the next time.
    fn save_effort(&mut self, effort: Option<String>) {
        if let Some(effort) = effort {
            self.cfg.ui.chat_effort = effort;
            self.save();
        }
    }

    /// `--chat` with `--snapshot`.
    fn chat_in_main(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let server = self.chat_server(snap);
        if self.chat.is_none() {
            #[allow(unused_mut)]
            let mut view = chat_window::ChatView::new(self.ctrl.clone(), server, self.cfg_path.with_file_name("chats"));
            #[cfg(debug_assertions)]
            view.demo(ctx);
            self.chat = Some(Chat { view: std::sync::Arc::new(std::sync::Mutex::new(view)), open: false, hide: false, back: false });
        }
        let Some(chat) = &self.chat else { return };
        egui::CentralPanel::default().frame(egui::Frame::default().fill(bg())).show(ctx, |ui| {
            chat.view.lock().unwrap_or_else(|e| e.into_inner()).content(ui);
        });
    }

    /// The window is narrow in the simple mode and wide in the detailed one, and in the settings, that need it. It changes around
    /// the same place, and goes back to the size it had.
    fn follow_shape(&mut self, ctx: &egui::Context) {
        let narrow = self.cfg.ui.simple && !self.view_settings;
        if narrow == self.narrow {
            return;
        }
        let (maximized, outer) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().outer_rect));
        let now = ctx.screen_rect().size();
        if !maximized {
            self.sizes[!self.narrow as usize] = Some(now);
        }
        self.narrow = narrow;
        if maximized && !narrow {
            return; // there is room for everything
        }
        let usual = if narrow { super::SIMPLE } else { super::DETAILED };
        let size = self.sizes[!narrow as usize].unwrap_or(usual.into());
        if maximized {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
        } else if let Some(r) = outer {
            // (never with its title off the screen, or there would be no way to move it)
            let screen = ctx.input(|i| i.viewport().monitor_size).unwrap_or(Vec2::splat(f32::INFINITY));
            let mut at = r.center() - size / 2.0;
            if egui::Rect::from_min_size(egui::Pos2::ZERO, screen).contains(r.center()) {
                at.x = at.x.min(screen.x - size.x).max(0.0);
            }
            at.y = at.y.max(0.0);
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(at));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        ctx.request_repaint();
    }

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
                    .inner_margin(egui::Margin { left: BETWEEN as i8, right: BETWEEN as i8, top: 6, bottom: BETWEEN as i8 }),
            )
            .show(ctx, |ui| {
                // the buttons are always at the bottom, in the same place; the rest ends at the usual distance from them
                let area = ui.max_rect();
                let row = egui::Rect::from_min_max(egui::pos2(area.left(), area.bottom() - ROW_H), area.max);
                let above = |row: egui::Rect| egui::Rect::from_min_max(area.min, egui::pos2(area.right(), (row.top() - BETWEEN).max(area.top() + 120.0)));
                if self.view_settings {
                    // tabs and the outline of the card stay fixed: only its content scrolls
                    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("settings").max_rect(above(row)).layout(Layout::top_down(Align::Min)));
                    self.settings_view(&mut inner, &snap);
                    self.gear(ui, row);
                    return;
                }
                columns(ctx, area.top(), area.right());
                let simple = self.cfg.ui.simple;
                let wide = !simple && area.width() >= WIDE;
                // server and memory on the left, launch settings on the right, both as tall as the taller one
                let left_w = match (simple, wide) {
                    // (in the middle, if somebody makes the window wider)
                    (true, _) => area.width().min(460.0),
                    (_, true) => (area.width() * 0.37).clamp(330.0, 460.0),
                    _ => area.width(),
                };
                let left = if simple { area.center().x - left_w / 2.0 } else { area.left() };
                let part = |rect: egui::Rect, from: f32, to: f32| egui::Rect::from_min_max(egui::pos2(from, rect.top()), egui::pos2(to, rect.bottom()));
                // Auto and the test go under the memory: in the same row as the rest or, in the simple mode, over it
                let second = if simple { row.translate(Vec2::new(0.0, -ROW_H - BETWEEN)) } else { row };
                let content = above(second);
                let room = content.height();
                let end = content.bottom();
                let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("main").max_rect(content).layout(Layout::top_down(Align::Min)));
                egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(room).show(&mut inner, |ui| {
                    let column = |ui: &mut egui::Ui, from: f32, w: f32| {
                        let rect = egui::Rect::from_min_size(egui::pos2(from, ui.max_rect().top()), Vec2::new(w, room));
                        let mut c = ui.new_child(egui::UiBuilder::new().id_salt(from as i32).max_rect(rect).layout(Layout::top_down(Align::Min)));
                        c.set_width(w);
                        c
                    };
                    if simple || wide {
                        let height = if wide { room.max(self.settings_h) } else { room };
                        let mut c = column(ui, left, left_w);
                        self.server_column(&mut c, &snap, time, height, room);
                        let mut all = c.min_rect();
                        if wide {
                            let from = left + left_w + BETWEEN;
                            let mut c = column(ui, from, area.right() - from);
                            self.settings_card(&mut c, &snap, height);
                            all = all.union(c.min_rect());
                        }
                        // (with the rows of some fonts it is a fraction of a point taller, and that is not worth a scroll bar)
                        if all.height() < room + 1.0 {
                            all.max.y = all.max.y.min(all.min.y + room);
                        }
                        ui.allocate_rect(all, Sense::hover());
                    } else {
                        self.server_column(ui, &snap, time, 0.0, room);
                        between(ui);
                        let (place, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::hover());
                        self.auto_and_test(ui, &snap, place);
                        between(ui);
                        self.settings_card(ui, &snap, 0.0);
                    }
                });
                let up = Vec2::new(0.0, end - content.bottom());
                let (row, second) = (row.translate(up), second.translate(up));
                if simple || wide {
                    self.auto_and_test(ui, &snap, part(second, left, left + left_w));
                }
                let from = if wide { left + left_w + BETWEEN } else { left };
                self.web_and_log(ui, &snap, part(row, from, area.right()));
                self.gear(ui, part(row, left, if simple { left + left_w } else { area.right() }));
            });
    }

    /// Status of the server, start/stop button, messages and memory. Beside the launch settings (`height` > 0) the button
    /// is taller and the memory card stretches, so that both columns end at the same height. `room`: what can be seen without
    /// scrolling.
    fn server_column(&mut self, ui: &mut egui::Ui, snap: &Snapshot, time: f64, height: f32, room: f32) {
        self.status_card(ui, snap, time);
        between(ui);
        let button = if height > 0.0 { self.button_h } else { BUTTON_H.0 };
        self.main_button(ui, snap, button);
        self.update_tabs(snap);
        // what was shown fades out, then the chosen one fades in
        let same = self.card_shown == self.card_tab;
        let fade = ui.ctx().animate_bool_with_time(egui::Id::new("card-fade"), same, NOTICE_FADE / 2.0);
        if !same && fade == 0.0 {
            self.card_shown = self.card_tab.clone();
        }
        if height > 0.0 {
            // a note of the memory card takes its room from the button
            let fits = button_height(ui.min_rect().height() - button + BETWEEN + self.memory_h, room);
            if (fits - self.button_h).abs() > 0.5 {
                self.button_h = fits;
                ui.ctx().request_repaint();
            }
        }
        let shown = self.card_shown.clone();
        self.memory_card(ui, snap, height, &shown, fade);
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
        if snap.phase.active() && self.quit_stops.is_none() {
            self.quit_stops = Some(snap.stops);
            if snap.phase == Phase::Testing {
                self.ctrl.cancel_test(); // the test stops Basalt itself when cancelled
            } else {
                self.ctrl.send(Cmd::Stop);
            }
        }
        if let Some(before) = self.quit_stops {
            if snap.stops == before {
                return;
            }
            // A poll can already show Running again. The refusal survives that poll.
            if snap.refused {
                self.quitting = false;
                self.quit_stops = None;
                return;
            }
        }
        if !snap.phase.active() {
            self.allow_close = true;
            super::tray::remove();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// X: with Basalt running, does what `ui.close_action` says (tray, stop or leave); with Basalt stopped, closes the app.
    fn handle_close(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let close = ctx.input(|i| i.viewport().close_requested());
        if self.quitting {
            self.handle_quit(ctx, snap);
            // An X during the wait belongs to the same request, even on the refusal frame.
            if close && !self.allow_close {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            return;
        }
        if !close || self.allow_close {
            return;
        }
        // with Basalt stopped the X always closes the app, unless it is downloading something
        let action = if !snap.phase.active() {
            let downloading = self.catalog.active().is_some() || self.versions.active().is_some();
            if downloading && platform::has_tray() && self.cfg.ui.close_action == "tray" { "tray" } else { "leave" }
        } else {
            match self.cfg.ui.close_action.as_str() {
                "stop" => "stop",
                // quitting without stopping cannot leave a test half done: this app runs the test
                "leave" if snap.phase == Phase::Testing => "stop",
                "leave" => "leave",
                _ if platform::has_tray() => "tray",
                _ => "leave",
            }
        };
        if action != "tray" && self.unsaved_file(ctx, snap) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            return;
        }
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
                super::tray::remove();
            }
        }
    }

    /// Not in the middle of a start, a stop or a test: those belong to this process. A running Basalt does not, so it
    /// goes on serving while the app restarts.
    pub(super) fn can_restart(&self, snap: &Snapshot) -> bool {
        !self.quitting && !matches!(snap.phase, Phase::Starting | Phase::Stopping | Phase::Testing)
    }

    /// Next step of an update: download it or, once downloaded, restart into it.
    fn advance_update(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        match self.upd.state() {
            updater::State::Available(..) => self.upd.download(),
            updater::State::Ready(_) if self.can_restart(snap) && !self.unsaved_file(ctx, snap) => {
                if self.upd.install().is_ok() {
                    self.allow_close = true;
                    super::tray::remove();
                    // (it can be asked from the window of the versions)
                    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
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
        let left = egui::Rect::from_min_max(rect.min + Vec2::new(TITLE_W, 0.0), egui::pos2(buttons.left(), buttons.bottom()));
        let mut u = ui.new_child(egui::UiBuilder::new().max_rect(left).layout(Layout::right_to_left(Align::Min)));
        u.spacing_mut().item_spacing.x = 0.0;
        self.update_indicator(&mut u, snap);

        // (the second line goes under the buttons of the window, when it is narrow)
        let content = egui::Rect::from_min_max(rect.min + Vec2::new(0.0, 8.0), egui::pos2(rect.right() - 8.0, rect.bottom()));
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
            ui.label(RichText::new("Magma").font(semibold(22.0)).color(fg()));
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
                RichText::new(format!("Basalt {ver}  ·  {}", self.cfg.shared_url().trim_start_matches("http://")))
                    .monospace()
                    .size(12.0)
                    .color(fg2());
            if warn {
                line = line.color(orange());
            }
            let r = ui.add(egui::Label::new(line).truncate());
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

    fn copy_row(&mut self, ui: &mut egui::Ui, label: &str, value: String) {
        ui.horizontal(|ui| {
            // fixed-width label column so both addresses line up
            let (r, _) = ui.allocate_exact_size(Vec2::new(70.0, 22.0), Sense::hover());
            ui.painter().text(
                r.left_center(),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(12.5),
                fg2(),
            );
            // (the address in the network can be longer: a bit smaller, rather than cut)
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let wide = ui.painter().layout_no_wrap(value.clone(), font.clone(), fg()).size().x;
            let room = ui.available_width() - 70.0;
            let size = (font.size * (room / wide).min(1.0)).max(9.5);
            ui.label(RichText::new(&value).monospace().size(size).color(fg()));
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
                    super::copy(ui.ctx(), &value);
                    self.copied = Some((value.clone(), Instant::now()));
                }
            });
        });
    }

    fn status_card(&mut self, ui: &mut egui::Ui, snap: &Snapshot, time: f64) {
        card(self.translucent).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                status_dot(ui, snap.phase, snap.unverified(), time);
                // everything is read; preparing the GPU takes some seconds more
                let almost = snap.phase == Phase::Starting && !snap.unverified() && snap.health.percent.is_some_and(|p| p >= 99.0);
                let word = if almost { self.t("almost").into() } else { snap.word(self.lang) };
                ui.label(RichText::new(word).font(semibold(16.0)).color(
                    if snap.phase == Phase::Error {
                        error_color()
                    } else {
                        fg()
                    },
                ));
                // what it is doing now, on the same line: the card does not grow and everything keeps fitting in the window
                let doing = match (&snap.test, snap.phase) {
                    (Some((_, label)), _) if !label.is_empty() => Some(label),
                    // (while it loads, the button says it)
                    (_, Phase::Error) if snap.message.is_none() => snap.log_line.as_ref(),
                    _ => None,
                };
                // (the messages are tabs of the memory card)
                if let Some(line) = doing.map(|l| launcher::plain_log(l)) {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let text = RichText::new(&line).size(11.0).color(fg3()).monospace();
                        ui.add(egui::Label::new(text).truncate()).on_hover_text(line);
                    });
                }
            });
            ui.add_space(4.0);
            self.model_selector(ui, snap);
            let base = self.cfg.shared_url();
            let up = matches!(snap.phase, Phase::Running | Phase::Idle | Phase::Starting);
            ui.add_enabled_ui(true, |ui| {
                if !up {
                    ui.style_mut().visuals.override_text_color = Some(fg3());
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
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, t(lang, "model_short"), font, fg2());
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
            if snap.phase.active() && !snap.offers_test(&self.cfg, &path) {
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
        if snap.unverified() {
            // No bar and no chat: what that server says is not Magma's. Magma's own child can still be stopped.
            ui.ctx().animate_value_with_time(id, 0.0, 0.0);
            let own = snap.server.managed_child;
            let r = tall_button(ui, self.t("stop"), false, own && !self.quitting, height);
            let r = if own { r } else { r.on_hover_text(self.t("stop_unverified")) };
            if r.clicked() {
                self.ctrl.send(Cmd::Stop);
            }
            return;
        }
        if snap.phase == Phase::Starting && !self.quitting {
            let f = snap.health.percent.unwrap_or(0.0) as f32 / 100.0;
            let shown = ui.ctx().animate_value_with_time(id, f, 0.5);
            // (until the thread begins, the line is of the last time)
            let line = snap.log_line.as_deref().filter(|_| !snap.asked);
            let step = line.and_then(|l| launcher::loading_step(l, snap.health.percent, self.lang));
            // the whole line of the log and what a click does
            let tip = match line.filter(|_| step.is_some()) {
                Some(l) => format!("{}\n{}", launcher::plain_log(l), self.t("test_stop")),
                None => self.t("test_stop").to_string(),
            };
            let text = step.unwrap_or_else(|| format!("{}…", self.t("beginning")));
            if snap.just_asked() {
                // it was clicked just now, maybe twice: for a moment it is not a button
                progress_bar(ui, &text, shown, height, Bar::Waiting);
                return;
            }
            let bar = if shown < 0.005 { Bar::Beginning } else { Bar::Filling };
            let resp = progress_bar(ui, &text, shown, height, bar).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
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
            progress_bar(ui, self.t(key), shown, height, Bar::Emptying);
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
        if snap.phase == Phase::Running {
            // two buttons: stop, and a square one for the chat
            let gap = 8.0;
            let side = height.max(56.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
            let stop = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - side - gap, rect.bottom()));
            let chat = egui::Rect::from_min_max(egui::pos2(rect.right() - side, rect.top()), rect.max);
            let button = |ui: &mut egui::Ui, rect, key, primary| {
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
                tall_button(&mut ui, t(self.lang, key), primary, !self.quitting, height).clicked()
            };
            let stop = button(ui, stop, "stop", false);
            let chat = button(ui, chat, "chat", true);
            if stop {
                self.ctrl.send(Cmd::Stop);
            }
            if chat {
                self.open_chat(&ui.ctx().clone(), snap);
            }
            return;
        }
        let (text, primary, enabled) = match snap.phase {
            Phase::Stopped | Phase::Error => (self.t("start"), true, !snap.probe_pending(&self.cfg)),
            Phase::Starting | Phase::Running | Phase::Idle => (self.t("stop"), false, true),
            Phase::Stopping | Phase::Testing => (self.t("stopping_btn"), false, false),
        };
        if tall_button(ui, text, primary, enabled && !self.quitting, height).clicked() {
            if primary && self.cfg.model.trim().is_empty() {
                self.open_models(); // there is nothing to start: choose or download one
                return;
            }
            if primary {
                self.start(snap);
            } else {
                self.ctrl.send(Cmd::Stop);
            }
        }
    }

    /// Every message is a tab of the memory card, never a line under the button: the window keeps its shape. A new message
    /// comes to the front; the memory, and the data of the running server, are the other tabs.
    fn update_tabs(&mut self, snap: &Snapshot) {
        let all = self.notices(snap);
        self.understood.retain(|n| all.contains(n));
        let notices: Vec<Notice> = all.into_iter().filter(|n| !self.understood.contains(n)).collect();
        if let Some(new) = notices.iter().find(|n| !self.notices_seen.contains(n)) {
            self.card_tab = CardTab::Notice(new.clone());
        }
        self.notices_seen = notices.clone();
        let mut tabs: Vec<CardTab> = notices.into_iter().map(CardTab::Notice).collect();
        tabs.push(CardTab::Memory);
        if snap.phase == Phase::Running && self.cfg.ui.show_status && snap.status.is_some() {
            tabs.push(CardTab::Data);
        }
        if !tabs.contains(&self.card_tab) {
            self.card_tab = CardTab::Memory;
        }
        self.card_tabs = tabs;
    }

    /// What the state of the server means, and where to look about it (`controller/server.rs`).
    fn server_notice(&self, snap: &Snapshot) -> Option<Notice> {
        use crate::controller::server::KeyWarning;
        let notice = |text: String, hint: Option<(&str, SettingsTab)>| {
            Some(Notice {
                text,
                detail: hint.map(|(key, _)| self.t(key).to_string()),
                tab: hint.map(|(_, tab)| tab),
                tone: if hint.is_some() { Tone::Warning } else { Tone::Info },
                source: Source::Server,
                generation: snap.server.generation,
            })
        };
        if snap.unverified() {
            let address = self.cfg.base_url().trim_start_matches("http://").to_string();
            return notice(self.t("unverified_why").replace("{address}", &address), Some(("unverified_hint", SettingsTab::Install)));
        }
        if snap.phase != Phase::Running && snap.phase != Phase::Idle {
            return None;
        }
        if snap.server.model_unknown && snap.phase == Phase::Running {
            return notice(self.t("state_unknown_why").into(), None);
        }
        match snap.server.key_warning {
            KeyWarning::None => None,
            KeyWarning::Missing => notice(self.t("key_missing").into(), Some(("key_hint", SettingsTab::Basalt))),
            KeyWarning::Rejected => notice(self.t("chat_key").into(), Some(("key_hint", SettingsTab::Basalt))),
        }
    }

    /// Every message of the window now, in the order of their tabs: what was just done (also a short note), a failed save,
    /// the server, the network without a key, what is missing to start.
    fn notices(&self, snap: &Snapshot) -> Vec<Notice> {
        let notice = |text: String, tone, source, generation| Notice { text, detail: None, tab: None, tone, source, generation };
        let mut all = vec![];
        if let Some((err, text)) = &snap.message {
            // (the same words after another stop, start or test are another message)
            let occurrence = (snap.stops as u64) << 42 ^ (snap.starts as u64) << 21 ^ snap.test_done as u64;
            all.push(notice(text.clone(), if *err { Tone::Error } else { Tone::Info }, Source::Message, occurrence));
        }
        if let Some(e) = &self.save_error {
            all.push(notice(e.clone(), Tone::Error, Source::Save, 0));
        }
        all.extend(self.server_notice(snap));
        if self.cfg.ui.simple && self.cfg.exposed_without_key() {
            all.push(Notice { detail: Some(self.t("exposed_hint").into()), tab: Some(SettingsTab::Basalt), ..notice(self.t("exposed").into(), Tone::Warning, Source::Exposed, 0) });
        }
        // that there is no model is already said above, where it is chosen; nor what the button is for, while nothing is installed
        let problems: Vec<&str> = snap.problems.iter().map(String::as_str).filter(|p| *p != self.t("pf_no_model")).collect();
        if !snap.phase.active() && !problems.is_empty() && !snap.probing && !self.needs_setup(snap) {
            all.push(Notice { tab: Some(SettingsTab::Install), ..notice(problems.join("\n"), Tone::Warning, Source::Problems, 0) });
        }
        all
    }

    /// A version of Basalt that has loaded a model here is a tested one: the header no longer warns about it.
    fn mark_tested(&mut self, snap: &Snapshot) {
        let version = snap.probe.as_ref().and_then(|p| p.version.as_deref()).and_then(crate::probe::parse_version);
        // (only the configured Basalt counts: another server running proves nothing about this version)
        let verified = snap.server.identity == crate::controller::server::Identity::Verified;
        let Some(v) = version.filter(|_| snap.phase == Phase::Running && verified && !snap.probing) else { return };
        if crate::probe::parse_version(&self.cfg.tested_version) != Some(v) {
            self.cfg.tested_version = versions::label(v);
            self.save();
        }
    }

    /// The data of the running server (`/v1/status`), a tab of the memory card: its title, as the memory has, and the rows,
    /// which scroll inside the card when they do not fit (the card keeps its size).
    fn data_body(&mut self, ui: &mut egui::Ui, snap: &Snapshot, missing: f32) {
        let Some(status) = snap.status.clone() else { return };
        let comma = self.lang == Lang::Es;
        let lang = self.lang;
        let top = ui.min_rect().top();
        ui.label(RichText::new(t(lang, "server_data")).font(semibold(14.0)).color(fg()));
        let room = (missing - CARD_FRAME - DOTS_ROOM - (ui.cursor().top() - top)).max(0.0);
        egui::ScrollArea::vertical().id_salt("server-data").auto_shrink([false, false]).max_height(room).show(ui, |ui| {
            egui::Grid::new("data").num_columns(2).spacing([18.0, 6.0]).show(ui, |ui| {
                for f in &self.cfg.status_fields {
                    ui.label(RichText::new(field_label(lang, f)).size(12.5).color(fg2()));
                    ui.label(RichText::new(api::format_field(&status, f, comma)).monospace().color(fg()));
                    ui.end_row();
                }
            });
        });
        down_to(ui, missing - CARD_FRAME);
    }

    /// VRAM and RAM by parts, and the experts left on the SSD: estimated for the current settings or, while Basalt runs,
    /// what it reported. Until there is something to show, the same bars with a highlight running along them.
    /// `column_h`: height the column must reach with this card (0 = only what it needs).
    /// `shown`: its tab (a message or the server data take the place of the memory, inside the same card). `fade`: opacity of
    /// what is inside. Its tabs are dots inside its bottom edge.
    fn memory_card(&mut self, ui: &mut egui::Ui, snap: &Snapshot, column_h: f32, shown: &CardTab, fade: f32) {
        let parts_of: [(&str, Color32); 4] = [("mem_others", others()), ("mem_fixed", mem_fixed()), ("mem_experts", flame()), ("mem_kv", good())];
        let lang = self.lang;
        let flags = snap.probe.as_ref().and_then(|p| p.flags.as_ref());
        let args = self.cfg.build_args(flags).0;
        let usage = crate::memory::current(&self.cfg, &args, snap);
        let gb = |x: f64| {
            let s = format!("{x:.1}");
            if lang == Lang::Es { s.replace('.', ",") } else { s }
        };
        between(ui);
        let missing = ui.min_rect().top() + column_h - ui.cursor().top();
        let outline = card(self.translucent).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_opacity(fade);
            match shown {
                CardTab::Notice(n) => {
                    self.notice_body(ui, n, missing);
                    return;
                }
                CardTab::Data => {
                    self.data_body(ui, snap, missing);
                    return;
                }
                CardTab::Memory => {}
            }
            let source = match &usage {
                None if !snap.memory_ready => "mem_loading",
                None => "",
                Some(u) if u.live => "mem_live",
                Some(u) if u.measured => "mem_measured",
                Some(u) if u.learned => "mem_learned",
                Some(_) => "mem_estimate",
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(lang, "memory")).font(semibold(14.0)).color(fg()));
                if !source.is_empty() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(t(lang, source)).size(11.5).color(fg3()));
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
                ui.add(egui::Label::new(RichText::new(t(lang, reason)).size(12.5).color(fg2())).wrap());
                down_to(ui, missing - CARD_FRAME);
                return;
            }

            // one line at most, the most important: (text, details for the "?", colour)
            let note = usage.as_ref().and_then(|u| {
                let fill = |key: &str, x: &str| t(lang, key).replace("{}", x);
                if let Some(x) = u.missing {
                    Some((fill("mem_missing", &gb(x)), t(lang, "mem_missing_help"), orange()))
                } else if let Some(x) = u.missing_ram {
                    Some((fill("mem_no_ram", &gb(x)), t(lang, "mem_no_ram_help"), orange()))
                } else if let Some(n) = u.context_fits {
                    Some((fill("mem_ctx", &(n / 1024).to_string()), t(lang, "mem_ctx_help"), orange()))
                } else if u.ram_short {
                    Some((fill("mem_ram_short", ""), t(lang, "mem_ram_short_help"), orange()))
                } else if u.kv_needless {
                    Some((fill("mem_kv_needless", ""), t(lang, "mem_kv_needless_help"), orange()))
                } else {
                    u.kv_unknown.then(|| (fill("mem_kv_unknown", ""), t(lang, "mem_kv_unknown_help"), fg2()))
                }
            });
            // what is left to reach the height of the other column is shared out between the rows
            let ssd = usage.as_ref().is_none_or(|u| u.experts_total > 0.0);
            let gaps = 3.0 + ssd as u32 as f32 + note.is_some() as u32 as f32;
            let gap = ((missing - self.memory_h) / gaps).clamp(0.0, 30.0);

            for name in ["VRAM", "RAM"] {
                ui.add_space(gap);
                let split = usage.as_ref().map(|u| if name == "VRAM" { &u.vram } else { &u.ram });
                let Some(s) = split else {
                    memory_bar(ui, name, None, &[(0.0, fg3()); 4]);
                    continue;
                };
                let sizes = [s.others, s.fixed, s.experts, s.kv];
                let value = format!("{} / {} GB", gb(s.used()), gb(s.total));
                let parts: Vec<_> = sizes.iter().zip(parts_of).map(|(x, p)| (x / s.total.max(0.1), p.1)).collect();
                memory_bar(ui, name, Some(&value), &parts).on_hover_ui(|ui| {
                    ui.set_max_width(300.0);
                    egui::Grid::new(("mem-tip", name)).num_columns(2).spacing([16.0, 3.0]).show(ui, |ui| {
                        let keys = parts_of.iter().map(|p| p.0).chain(["mem_free"]);
                        for (key, x) in keys.zip(sizes.into_iter().chain([s.free()])) {
                            ui.label(RichText::new(t(lang, key)).size(12.5).color(fg2()));
                            ui.label(RichText::new(format!("{} GB", gb(x))).monospace().size(12.5).color(fg()));
                            ui.end_row();
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(RichText::new(t(lang, "mem_hint")).size(12.0).color(fg2()));
                });
            }
            if ssd {
                ui.add_space(gap);
                match &usage {
                    None => {
                        memory_bar(ui, "SSD", None, &[(0.0, fg3())]);
                    }
                    Some(u) => {
                        let amount = if u.tight { "<1".to_string() } else { gb(u.experts_ssd) };
                        let value = format!("{amount} / {} GB", gb(u.experts_total));
                        let parts = [(u.experts_ssd / u.experts_total, flame())];
                        memory_bar(ui, "SSD", Some(&value), &parts).on_hover_ui(|ui| {
                            ui.set_max_width(300.0);
                            ui.label(RichText::new(t(lang, "mem_ssd_hint")).size(12.0).color(fg2()));
                            if u.tight {
                                ui.label(RichText::new(t(lang, "mem_tight")).size(12.0).color(fg()));
                            }
                        });
                    }
                }
            }
            ui.add_space(gap);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (key, col) in parts_of {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(8.0, 18.0), Sense::hover());
                    ui.painter().rect_filled(egui::Rect::from_center_size(r.center(), Vec2::splat(8.0)), 2.0, col);
                    ui.label(RichText::new(t(lang, key)).size(11.5).color(fg2()));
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
                    ui.label(RichText::new(help).size(12.5).color(fg2()));
                });
            }
            // (and the row of dots under it)
            let natural = ui.min_rect().height() + CARD_FRAME - gap * gaps + DOTS_ROOM;
            if (natural - self.memory_h).abs() > 0.5 {
                self.memory_h = natural;
                ui.ctx().request_repaint();
            }
            // down to its place, whatever is left over
            down_to(ui, missing - CARD_FRAME);
        });
        self.card_dots(ui, outline.response.rect);
    }

    /// The tabs of the memory card: a dot each, centred inside its bottom edge, the chosen one bright, and a triangle on each
    /// side when there are more. At most three dots are seen: going further, the first fades, the rest slide and a new one
    /// appears in the place of the last. A click on a dot or a triangle chooses that tab.
    fn card_dots(&mut self, ui: &mut egui::Ui, card: egui::Rect) {
        let tabs = self.card_tabs.clone();
        let n = tabs.len();
        if n == 0 {
            return;
        }
        let chosen = tabs.iter().position(|t| *t == self.card_tab).unwrap_or(0);
        let seen = n.min(DOTS_SEEN);
        let first_target = chosen.saturating_sub(1).min(n - seen) as f32;
        let first = ui.ctx().animate_value_with_time(egui::Id::new("card-dots"), first_target, NOTICE_FADE);
        let y = card.bottom() - dots_center();
        let left = card.center().x - (seen as f32 - 1.0) / 2.0 * DOT_STEP;
        for (i, tab) in tabs.iter().enumerate() {
            let at = i as f32 - first;
            let shown = (at + 1.0).min(seen as f32 - at).clamp(0.0, 1.0);
            if shown <= 0.0 {
                continue;
            }
            let c = egui::pos2(left + at * DOT_STEP, y);
            let strength = if i == chosen { 1.0 } else { 0.35 };
            ui.painter().circle_filled(c, DOT / 2.0, alpha(fg(), (255.0 * strength * shown) as u8));
            let hit = egui::Rect::from_center_size(c, Vec2::splat(DOT_STEP));
            if shown > 0.5 && ui.interact(hit, ui.id().with(("card-dot", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.card_tab = tab.clone();
            }
        }
        if n < 2 {
            return;
        }
        for (side, to) in [(-1.0f32, chosen.checked_sub(1)), (1.0, Some(chosen + 1).filter(|i| *i < n))] {
            let x = if side < 0.0 { left - DOT_STEP } else { left + (seen as f32 - 1.0) * DOT_STEP + DOT_STEP };
            let c = egui::pos2(x, y);
            let col = alpha(fg(), if to.is_some() { 255 } else { 70 });
            let (w, h) = (DOT, DOT + 2.0);
            let tip = c + Vec2::new(side * w / 2.0, 0.0);
            let back = c - Vec2::new(side * w / 2.0, 0.0);
            let points = vec![tip, back + Vec2::new(0.0, -h / 2.0), back + Vec2::new(0.0, h / 2.0)];
            ui.painter().add(egui::Shape::convex_polygon(points, col, Stroke::NONE));
            let hit = egui::Rect::from_center_size(c, Vec2::splat(DOT_STEP));
            let r = ui.interact(hit, ui.id().with(("card-arrow", side as i32)), if to.is_some() { Sense::click() } else { Sense::hover() });
            if let Some(i) = to {
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.card_tab = tabs[i].clone();
                }
            }
        }
    }

    /// The notice inside the memory card: what it says and where to look, centred, and its buttons below. The space from
    /// the edge of the card to the text, from the text to the buttons and from the buttons to the other edge is the same.
    /// The card keeps the memory card's size; a text that does not fit there scrolls inside it, the buttons stay.
    fn notice_body(&mut self, ui: &mut egui::Ui, n: &Notice, missing: f32) {
        let width = ui.available_width();
        let paragraph = |ui: &egui::Ui, text: &str, size: f32, color: Color32| {
            let format = egui::TextFormat { font_id: egui::FontId::proportional(size), color, ..Default::default() };
            let mut job = egui::text::LayoutJob::single_section(keep_together(text), format);
            job.wrap.max_width = width;
            job.halign = Align::Center;
            ui.fonts(|f| f.layout_job(job))
        };
        let color = match n.tone {
            Tone::Error => error_color(),
            Tone::Warning => orange(),
            Tone::Info => fg2(),
        };
        let main = paragraph(ui, &n.text, 13.0, color);
        let detail = n.detail.as_ref().map(|d| paragraph(ui, d, 12.5, fg2()));
        // The spaces are measured to the ink: a row of text has room above and below its letters, and counting from the
        // row made the space above and between look larger than the one below the buttons.
        let ink = |g: &egui::Galley| g.rows.iter().map(|r| r.visuals.mesh_bounds).filter(|b| b.is_positive()).fold(None, |a: Option<(f32, f32)>, b| {
            Some(a.map_or((b.top(), b.bottom()), |(t, d)| (t.min(b.top()), d.max(b.bottom()))))
        });
        let detail_at = main.size().y + NOTICE_HINT_GAP;
        let (ink_top, mut ink_bottom) = ink(&main).unwrap_or((0.0, main.size().y));
        if let Some((_, b)) = detail.as_ref().and_then(|d| ink(d)) {
            ink_bottom = detail_at + b;
        }
        let text_h = ink_bottom - ink_top;
        // the buttons, as wide as their words: "Entendido" stands out; a problem that stops the start has none, only where to see to it
        let font = egui::FontId::proportional(12.5);
        let pad = ui.spacing().button_padding;
        let gap = ui.spacing().item_spacing.x;
        let mut buttons = vec![];
        if n.tab.is_some() {
            buttons.push((self.t("open_settings"), false));
        }
        if n.source != Source::Problems {
            buttons.push((self.t("understood"), true));
        }
        let widths: Vec<f32> = buttons.iter().map(|(text, _)| ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), fg()).size().x) + 2.0 * pad.x).collect();
        let row_w = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
        let row_h = if buttons.is_empty() { 0.0 } else { ui.fonts(|f| f.row_height(&font)) + 2.0 * pad.y };
        let parts = if buttons.is_empty() { 2.0 } else { 3.0 };
        // The top edge counts from the card's border (its margin is already part of that space), the bottom one from the top
        // of its row of dots.
        let edge = CARD_FRAME / 2.0;
        let dots = dots_center() + DOT / 2.0;
        self.notice_h = parts * edge + text_h + row_h + dots;
        // the memory card's size: down to the end of the column, or what the memory needed; only the first time, its own
        let card = if missing > 0.0 { missing } else if self.memory_h > 0.0 { self.memory_h } else { self.notice_h };
        let space = ((card - dots - text_h - row_h) / parts).max(edge);
        let top = ui.min_rect().top();
        let left = ui.min_rect().left();
        let center = left + width / 2.0;
        let text_top = top + space - edge;
        // what the text may take: all of it, or what the buttons and the spaces leave, scrolling inside the card
        let room = card - dots - space * 2.0 - if buttons.is_empty() { 0.0 } else { space + row_h };
        let draw = |ui: &egui::Ui, at: f32| {
            ui.painter().galley(egui::pos2(center, at - ink_top), main.clone(), fg());
            if let Some(d) = &detail {
                ui.painter().galley(egui::pos2(center, at - ink_top + detail_at), d.clone(), fg());
            }
        };
        if text_h <= room + 0.5 {
            draw(ui, text_top);
        } else {
            let area = egui::Rect::from_min_size(egui::pos2(left, text_top), Vec2::new(width, room));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Min)));
            egui::ScrollArea::vertical().id_salt("notice-text").auto_shrink([false, false]).max_height(room).show(&mut inner, |ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, text_h), Sense::hover());
                draw(ui, rect.top());
            });
        }
        let mut x = center - row_w / 2.0;
        let row_top = text_top + text_h.min(room) + space;
        for ((text, primary), w) in buttons.into_iter().zip(widths) {
            let rect = egui::Rect::from_min_size(egui::pos2(x, row_top), Vec2::new(w, row_h));
            if ui.put(rect, notice_button(text, primary)).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                match (primary, n.source) {
                    (false, _) => (self.view_settings, self.tab) = (true, n.tab.unwrap_or(self.tab)),
                    (true, source) => {
                        // to the next tab: the next message, or the memory
                        let at = self.card_tabs.iter().position(|t| *t == CardTab::Notice(n.clone()));
                        self.card_tab = at.and_then(|i| self.card_tabs.get(i + 1)).cloned().unwrap_or(CardTab::Memory);
                        if source == Source::Save {
                            self.save_error = None;
                        } else {
                            self.understood.push(n.clone());
                        }
                    }
                }
            }
            x += w + gap;
        }
        down_to(ui, card - CARD_FRAME);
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
                ui.label(RichText::new(self.t("settings")).font(semibold(14.0)).color(fg()));
                // on the title's line, so that they take no room: everything has to fit without scrolling
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.cfg.exposed_without_key() {
                        let text = RichText::new(self.t("exposed")).size(11.5).color(orange());
                        let r = ui.add(egui::Label::new(text).truncate().selectable(false).sense(Sense::click()));
                        if r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(self.t("exposed_hint")).clicked() {
                            self.view_settings = true;
                            self.tab = SettingsTab::Basalt;
                        }
                    } else if snap.phase.active() {
                        ui.label(RichText::new(self.t("next_start")).size(11.5).color(fg3()));
                    }
                });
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
            // (with less, the two columns would be wider than the window and push the gear out of it)
            let two = ui.available_width() >= 550.0;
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
            let gap = ((min_height - natural) / rows).clamp(0.0, 30.0);
            if (natural - self.settings_h).abs() > 0.5 || (gap - self.row_gap).abs() > 0.1 {
                self.settings_h = natural;
                self.row_gap = gap;
                ui.ctx().request_repaint();
            }
            down_to(ui, min_height - CARD_FRAME);
        });
        if changed {
            self.save();
        }
    }

    /// Width of the longest name of some options.
    fn widest_label(&self, ui: &egui::Ui, options: impl Iterator<Item = usize>) -> f32 {
        let width = |i: usize| ui.painter().layout_no_wrap(option_label(self.lang, &self.cfg.options[i]), egui::FontId::proportional(13.0), fg2()).size().x;
        options.map(width).fold(0.0, f32::max)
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
                    .layout_no_wrap(option_label(lang, &self.cfg.options[*i]), egui::FontId::proportional(13.0), fg2())
                    .size()
                    .x
            })
            .fold(self.label_w.max(60.0), f32::max);
        let limits = config::Limits {
            vram_mib: snap.hw.as_ref().and_then(|h| h.vram_mib),
            ram_mib: snap.hw.as_ref().and_then(|h| h.ram_mib),
            context: self.cfg.option("context").and_then(|o| o.value.trim().parse().ok()),
        };
        let mut changed = false;
        let why = self.unusable_why(snap);
        for i in rows {
            let o = &self.cfg.options[*i];
            let unusable = (self.cfg.option_supported(o, flags) == Some(false)).then_some(why.as_str());
            let note = (unusable.is_none() && !o.note.is_empty()).then(|| o.note.clone());
            let family = self.cfg.family();
            let choices = self.cfg.choices_for(o);
            // nothing to choose with this model
            let locked = locked || family.is_some_and(|f| f.ignores(&o.key));
            if option_row(ui, lang, &mut self.cfg.options[*i], &choices, label_w, locked, &limits, family, unusable) {
                changed = true;
                if self.cfg.options[*i].key == "context" {
                    self.cfg.remember_context();
                }
            }
            // notices under the control, aligned with it
            if let Some(text) = note {
                ui.horizontal(|ui| {
                    ui.add_space(label_w + LABEL_GAP);
                    ui.add(egui::Label::new(RichText::new(text).size(11.5).color(fg3())).wrap());
                });
            }
            ui.add_space(4.0 + gap);
        }
        changed
    }

    /// Why an option the selected Basalt does not list cannot be used, and where to choose a version that takes it.
    fn unusable_why(&self, snap: &Snapshot) -> String {
        let basalt = match snap.probe.as_ref().and_then(|p| p.release()) {
            Some(v) => format!("Basalt {v}"),
            None => self.t("this_basalt").to_string(),
        };
        let place = format!("{} → {} → {}", self.t("settings_open"), self.t("tab_install"), self.t("ver_title"));
        self.t("unusable_why").replace("{basalt}", &basalt).replace("{place}", &place)
    }

    /// Auto: the measured recommendation if there is one; otherwise the hardware estimate. `button` draws it, enabled or not.
    fn auto_button(&mut self, ui: &mut egui::Ui, snap: &Snapshot, button: impl FnOnce(&mut egui::Ui, bool) -> egui::Response) {
        let idle = !snap.phase.active() && !self.quitting;
        let (rec, source) = self.auto_values(snap);
        let tip = if rec.is_empty() {
            self.t("auto_hint_none").to_string()
        } else {
            let values = self.cfg.options.iter().filter_map(|o| rec.get(&o.key).map(|v| (o, v)));
            let what: Vec<String> = values.map(|(o, v)| format!("{}: {}", option_label(self.lang, o), self.value_label(o, v))).collect();
            format!("{source}\n\n{}", what.join("\n"))
        };
        if button(ui, idle && !rec.is_empty()).on_hover_text(&tip).on_disabled_hover_text(&tip).clicked() {
            self.apply_values(&rec);
        }
    }

    fn test_button(&mut self, ui: &mut egui::Ui, snap: &Snapshot, button: impl FnOnce(&mut egui::Ui, bool) -> egui::Response) {
        let can = !snap.phase.active() && !self.quitting && !snap.probing && snap.problems.is_empty();
        let hint = self.t(if snap.phase.active() { "test_needs_stop" } else { "test_hint" });
        if button(ui, can).on_hover_text(hint).on_disabled_hover_text(hint).clicked() {
            self.then_start = false;
            self.ctrl.send(Cmd::Test);
        }
    }

    /// The two of them under the memory, as wide as the ones that stop Basalt and open the chat, and quieter.
    fn auto_and_test(&mut self, ui: &mut egui::Ui, snap: &Snapshot, row: egui::Rect) {
        let middle = row.right() - self.button_h.max(56.0) - 8.0;
        let text = self.t("auto_long");
        let auto = egui::Rect::from_min_max(row.min, egui::pos2(middle, row.bottom()));
        self.auto_button(ui, snap, |ui, on| quiet_button(ui, auto, text, on));
        let test = egui::Rect::from_min_max(egui::pos2(middle + 8.0, row.top()), row.max);
        self.test_button(ui, snap, |ui, on| quiet_button(ui, test, "Test", on));
    }

    /// As wide as their texts, at the left of `row` or, in the detailed mode, beside the gear: at the left there are already the
    /// two under the memory.
    fn web_and_log(&mut self, ui: &mut egui::Ui, snap: &Snapshot, row: egui::Rect) {
        let width_of = |ui: &egui::Ui, text: &str| (ui.painter().layout_no_wrap(text.into(), semibold(13.0), fg()).size().x + 28.0).round();
        let both = width_of(ui, self.t("open_web")) + width_of(ui, self.t("view_log")) + 2.0 * 8.0;
        let mut x = if self.cfg.ui.simple { row.left() } else { row.right() - GEAR_W - both };
        let mut button = |ui: &mut egui::Ui, text: &str, enabled: bool| {
            let width = width_of(ui, text);
            let rect = egui::Rect::from_min_size(egui::pos2(x, row.top()), Vec2::new(width, row.height()));
            x = rect.right() + 8.0;
            quiet_button(ui, rect, text, enabled).clicked()
        };
        if button(ui, self.t("open_web"), matches!(snap.phase, Phase::Running | Phase::Idle)) {
            platform::open(&format!("{}/", self.cfg.base_url()));
        }
        let log = snap.log_path.clone();
        if button(ui, self.t("view_log"), log.is_some()) {
            if let Some(p) = log {
                platform::open(&p.to_string_lossy());
            }
        }
    }

    /// At the right end of `row`: to the settings and back.
    fn gear(&mut self, ui: &mut egui::Ui, row: egui::Rect) {
        let tip = self.t(if self.view_settings { "settings_back" } else { "settings_open" });
        let rect = egui::Rect::from_min_max(egui::pos2(row.right() - GEAR_W, row.top()), row.max);
        if gear_button(ui, rect, self.view_settings).on_hover_text(tip).clicked() {
            self.view_settings = !self.view_settings;
            self.edit = None;
        }
    }

    fn apply_values(&mut self, values: &std::collections::BTreeMap<String, String>) {
        for o in self.cfg.options.iter_mut() {
            if let Some(v) = values.get(&o.key) {
                o.value = v.clone();
            }
        }
        self.cfg.remember_context();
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

    fn matching_test(&self, snap: &Snapshot) -> Option<&config::AutoRec> {
        self.cfg.test_for_release(&snap.probed_release(&self.cfg)?)
    }

    /// Values Auto would apply and where they come from (test or hardware estimate). The memory options are always
    /// calculated for the machine as it is now, except those the test measured.
    fn auto_values(&self, snap: &Snapshot) -> (std::collections::BTreeMap<String, String>, String) {
        let (mut values, source) = self.auto_base(snap);
        if !values.is_empty() {
            let pack = snap.pack.as_ref().filter(|p| p.name == config::file_name(&self.cfg.model));
            let memory = crate::recommend::memory_options(&self.cfg, &values, pack, snap.machine.as_ref());
            for (key, value) in memory {
                values.entry(key).or_insert(value);
            }
        }
        (values, source)
    }

    fn auto_base(&self, snap: &Snapshot) -> (std::collections::BTreeMap<String, String>, String) {
        if let Some(rec) = self.matching_test(snap) {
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
                format!("{} ({})", self.t("auto_hint_test").replace("{}", &self.test_version(rec)), rec.at),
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
        #[cfg(debug_assertions)]
        if self.snapshot.is_some() {
            // MAGMA_FIRST_DEMO=chosen, or the path of another model
            self.first = std::env::var("MAGMA_FIRST_DEMO").ok().map(|d| {
                let first = if d == "chosen" { first::First::Chosen } else { first::First::Another(d) };
                (first, snap.probed_release(&self.cfg))
            });
        }
        self.first_window(ctx, snap);
        // another model was chosen with Basalt running
        if let Some(path) = self.switching.clone() {
            let name = config::file_name(&path).trim_end_matches(".basalt").to_string();
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::new("switch-model")).frame(card(false).inner_margin(20.0)).show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(RichText::new(self.t("switch_title")).font(semibold(16.0)).color(fg()));
                ui.add_space(6.0);
                let text = self.t("switch_text").replace("{}", &name);
                ui.add(egui::Label::new(RichText::new(text).size(13.0).color(fg2())).wrap());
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

    #[test]
    fn existing_version_folder_has_a_short_localized_error() {
        let failure = crate::versions::Failure::Other(crate::i18n::VERSION_FOLDER_EXISTS.into());
        let ctx = egui::Context::default();
        load_fonts(&ctx, 0);
        for (lang, expected) in [
            (Lang::Es, "No se pudo instalar: ya existe la carpeta de esta versión"),
            (Lang::En, "Could not install: the folder for this version already exists"),
        ] {
            let text = versions_window::failure_label(lang, &failure);
            assert_eq!(text, expected);
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let line = ctx.fonts(|f| f.layout_no_wrap(text.clone(), egui::FontId::proportional(11.5), Color32::WHITE));
                assert!(line.size().x < 400.0, "{lang:?}: {:?}", line.size());
            });
        }
    }

    #[test]
    fn save_copy_help_fits_in_a_popup() {
        let ctx = egui::Context::default();
        load_fonts(&ctx, 0);
        for lang in [Lang::Es, Lang::En] {
            let help = t(lang, "file_copy_help");
            assert!(help.contains("Windows"), "Indexing exclusion is Windows-specific");
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let rect = ui.scope(|ui| {
                        ui.set_width(300.0);
                        help_body(ui, t(lang, "file_save_copy"), help);
                    }).response.rect;
                    assert!(rect.width() <= 301.0 && rect.height() < 360.0, "{lang:?}: {rect:?}");
                });
            });
        }
    }

    #[test]
    fn launch_help_fits_in_a_popup() {
        let ctx = egui::Context::default();
        load_fonts(&ctx, 0);
        let mut cfg = Config::default();
        for model in ["Qwen4-35B", "Gemma-4-26B", "Mistral-5-Nano", "Muse-Glimmer-1.5-30B", "custom"] {
            cfg.use_model(&format!("{model}.basalt"));
            for lang in [Lang::Es, Lang::En] {
                for o in &cfg.options {
                    let help = crate::i18n::launch_help(lang, o, &cfg.choices_for(o), cfg.family(), &Limits::default());
                    let _ = ctx.run(egui::RawInput::default(), |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let rect = ui.scope(|ui| {
                                ui.set_width(290.0);
                                help_body(ui, &option_label(lang, o), &help);
                            }).response.rect;
                            assert!(rect.width() <= 291.0 && rect.height() < 360.0, "{model} {} {lang:?}: {rect:?}", o.key);
                        });
                    });
                }
            }
        }
        // The API key with a file chosen, and Extra arguments with each set of warnings under them (same width as in settings.rs)
        cfg.set("api_key_file", "key.txt".into());
        for lang in [Lang::Es, Lang::En] {
            let o = cfg.option("api_key_file").unwrap();
            let mut helps = vec![(option_label(lang, o), crate::i18n::launch_help(lang, o, &cfg.choices_for(o), cfg.family(), &Limits::default()))];
            for (key, others) in [(false, false), (false, true), (true, false), (true, true)] {
                helps.push((t(lang, "extra_args").to_string(), crate::i18n::extra_args_help(lang, key, others)));
            }
            for (title, help) in helps {
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let rect = ui.scope(|ui| {
                            ui.set_width(290.0);
                            help_body(ui, &title, &help);
                        }).response.rect;
                        assert!(rect.width() <= 291.0 && rect.height() < 360.0, "{title} {lang:?}: {help}: {rect:?}");
                    });
                });
            }
        }
    }

    /// One option row in a window without a screen, driven with mouse and keyboard events.
    struct Row {
        ctx: egui::Context,
        option: LaunchOption,
        time: f64,
        /// Times the row said "changed" (each one saves the settings).
        saves: u32,
        /// Why the selected Basalt cannot take it, if it cannot.
        unusable: Option<String>,
    }

    const WIDTH: f32 = 500.0;

    impl Row {
        fn new(key: &str, value: &str) -> Self {
            let mut option = Config::default().option(key).unwrap().clone();
            option.value = value.into();
            let mut r = Row { ctx: egui::Context::default(), option, time: 0.0, saves: 0, unusable: None };
            load_fonts(&r.ctx, 0);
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
            let (option, saves, unusable) = (&mut self.option, &mut self.saves, self.unusable.clone());
            let _ = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    let choices = option.choices.clone();
                    *saves += option_row(ui, Lang::En, option, &choices, 60.0, false, &limits, None, unusable.as_deref()) as u32;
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

        /// x of a point of the bar (0 to 1): after the label (60 + 12), before the box (84 + 8) and the "?" (32).
        fn bar(t: f32) -> f32 {
            let (left, right) = (72.0 + 8.0, WIDTH - 32.0 - 84.0 - 8.0 - 8.0);
            left + (right - left) * t
        }

        fn type_amount(&mut self, text: &str) {
            self.click(WIDTH - 32.0 - 42.0);
            self.frame(vec![]);
            let key = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
            self.frame(vec![if text.is_empty() { key(Key::Backspace) } else { Event::Text(text.into()) }]);
            self.frame(vec![key(Key::Enter)]);
            self.frame(vec![]);
        }
    }

    #[test]
    fn an_option_basalt_does_not_take_cannot_be_changed() {
        let mut r = Row::new("vram_reserve", "1024");
        r.unusable = Some("no".into());
        r.frame(vec![]);
        for t in [0.1, 0.9] {
            r.click(Row::bar(t));
        }
        r.type_amount("4096");
        assert_eq!((r.option.value.as_str(), r.saves), ("1024", 0));
    }

    /// The triangle opens why on a click, to its left: the popup ends at the triangle's right edge, so that it stays over
    /// the card and not past the window's edge.
    #[test]
    fn the_warning_opens_to_the_left() {
        let ctx = egui::Context::default();
        load_fonts(&ctx, 0);
        let place = egui::Rect::from_min_size(egui::pos2(560.0, 20.0), Vec2::splat(20.0));
        let frame = |events: Vec<Event>| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))), events, ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(place));
                    warning_button(&mut c, "context", "Contexto", t(Lang::Es, "unusable_why"), 290.0);
                });
            });
        };
        frame(vec![]);
        let (pos, button) = (place.center(), PointerButton::Primary);
        frame(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed: true, modifiers: Modifiers::NONE }]);
        frame(vec![Event::PointerButton { pos, button, pressed: false, modifiers: Modifiers::NONE }]);
        frame(vec![]);
        assert!(ctx.memory(|m| m.any_popup_open()));
        let popup = ctx.memory(|m| {
            m.layer_ids().filter(|l| l.order == egui::Order::Foreground).find_map(|l| m.area_rect(l.id))
        });
        let popup = popup.expect("the popup is drawn");
        assert!((popup.right() - place.right()).abs() <= 1.0 && popup.left() < place.left() - 250.0, "{popup:?}");
        assert!(popup.top() >= place.bottom() - 1.0, "under the triangle: {popup:?}");
        // and it goes when the pointer leaves both
        frame(vec![Event::PointerMoved(egui::pos2(10.0, 390.0))]);
        assert!(!ctx.memory(|m| m.any_popup_open()));
    }

    /// An option the selected Basalt does not take is said in its own row (name, greyed control and a triangle in the place
    /// of the "?"), never on a line of its own: the launch settings card keeps its size however many there are (U08).
    #[test]
    fn options_basalt_does_not_take_keep_the_size_of_the_card() {
        let mut cfg = Config::default();
        cfg.ui.language = "es".into();
        let every: std::collections::HashSet<String> = cfg
            .options
            .iter()
            .flat_map(|o| std::iter::once(o.flag.clone()).chain(o.choices.iter().flat_map(|c| c.args.clone().unwrap_or_default())))
            .filter(|a| a.starts_with("--"))
            .collect();
        let mut app = headless(cfg, PathBuf::new());
        let ctx = egui::Context::default();
        load_fonts(&ctx, 0);
        let height = |app: &mut BasaltApp, missing: &[&str]| {
            let flags = every.iter().filter(|f| !missing.contains(&f.as_str())).cloned().collect();
            let probe = crate::probe::ProbeResult { version: Some("0.8.0".into()), flags: Some(flags), ..Default::default() };
            let snap = Snapshot { probe: Some(probe), ..Default::default() };
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(620.0, 600.0))), ..Default::default() };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.settings_card(ui, &snap, 0.0));
                });
            }
            app.settings_h
        };
        let all = height(&mut app, &[]);
        assert!(all > 100.0);
        for missing in [&["--max-context"][..], &["--max-context", "--kv", "--vram-reserve-mib", "--host", "--port"]] {
            assert_eq!(height(&mut app, missing), all, "{missing:?}");
        }
        let snap = Snapshot { probe: Some(crate::probe::ProbeResult { version: Some("0.8.0".into()), ..Default::default() }), ..Default::default() };
        let why = app.unusable_why(&snap);
        for part in ["Basalt 0.8.0", t(Lang::Es, "tab_install"), t(Lang::Es, "ver_title")] {
            assert!(why.contains(part), "{why}");
        }
        assert!(app.unusable_why(&Snapshot::default()).starts_with(t(Lang::Es, "this_basalt")));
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

    /// A server on the configured port that Magma cannot verify as its own: it answers as a Basalt with `old` loaded, so
    /// every stop is refused (R05).
    struct Foreign {
        port: u16,
        quit: std::sync::Arc<std::sync::atomic::AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Foreign {
        fn new() -> Self {
            use std::io::{BufRead, BufReader, Write};
            let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            socket.set_nonblocking(true).unwrap();
            let port = socket.local_addr().unwrap().port();
            let quit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let stop = quit.clone();
            let thread = std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                    let mut stream = match socket.accept() {
                        Ok((s, _)) => s,
                        Err(_) => {
                            std::thread::sleep(Duration::from_millis(2));
                            continue;
                        }
                    };
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                    let mut lines = BufReader::new(&stream).lines();
                    while let Some(Ok(line)) = lines.next() {
                        if line.is_empty() {
                            break;
                        }
                    }
                    let body = r#"{"loaded":true,"model":"old","max_context":32768}"#;
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
            Foreign { port, quit, thread: Some(thread) }
        }

        /// Nothing listens on the port any more.
        fn close(&mut self) {
            self.quit.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Some(t) = self.thread.take() {
                t.join().unwrap();
            }
        }
    }

    impl Drop for Foreign {
        fn drop(&mut self) {
            self.close();
        }
    }

    /// The main window without a screen, with its settings in a folder of its own and `old.basalt` loaded in a
    /// foreign server.
    struct Rig {
        app: BasaltApp,
        server: Foreign,
        root: PathBuf,
        path: PathBuf,
    }

    impl Rig {
        fn new(name: &str) -> Self {
            let server = Foreign::new();
            let root = std::env::temp_dir().join(format!("magma-r05-{name}-{}-{}", std::process::id(), server.port));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("basalt-v0.8.0")).unwrap();
            std::fs::create_dir_all(root.join("basalt-v0.9.0")).unwrap();
            for model in ["old.basalt", "new.basalt"] {
                std::fs::write(root.join(model), b"fixture").unwrap();
            }
            let mut cfg = Config::default();
            cfg.basalt_dir = root.join("basalt-v0.8.0").display().to_string();
            cfg.executable = root.join("basalt-v0.8.0").join("missing-engine").display().to_string();
            cfg.ui.language = "es".into();
            cfg.ui.show_status = false;
            cfg.set("port", server.port.to_string());
            cfg.models_dir = root.display().to_string();
            cfg.model = root.join("old.basalt").display().to_string();
            cfg.started.insert("old.basalt".into());
            cfg.choose_context(32768);
            cfg.tidy();
            assert!(!cfg.context_shared);
            let path = root.join("magma.json");
            config::save(&path, &cfg).unwrap();
            let rig = Rig { app: headless(cfg, path.clone()), server, root, path };
            rig.wait(|s| s.phase == Phase::Running && s.health.model.as_deref() == Some("old"));
            assert_eq!(platform::listener_pid(rig.server.port), Some(std::process::id()), "the test owns the listener");
            rig
        }

        /// Frames of the main window until `done`: what it does with each snapshot, without drawing.
        fn wait(&self, done: impl Fn(&Snapshot) -> bool) -> Snapshot {
            let since = Instant::now();
            loop {
                let snap = self.app.ctrl.snapshot();
                if done(&snap) {
                    return snap;
                }
                assert!(since.elapsed() < Duration::from_secs(30), "{:?} {:?}", snap.phase, snap.message);
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        /// Runs the frames until the stop has ended and the next poll has seen the server again.
        fn after_refusal(&mut self) -> Snapshot {
            let since = Instant::now();
            loop {
                let snap = self.app.ctrl.snapshot();
                step(&mut self.app, &snap);
                if snap.stops >= 1 && snap.phase == Phase::Running && waiting(&self.app).is_none() {
                    break;
                }
                assert!(since.elapsed() < Duration::from_secs(30), "{:?} {:?}", snap.phase, snap.message);
                std::thread::sleep(Duration::from_millis(20));
            }
            // whatever was queued after the stop has been done, and another poll has come
            std::thread::sleep(Duration::from_millis(2500));
            let snap = self.app.ctrl.snapshot();
            step(&mut self.app, &snap);
            self.app.ctrl.snapshot()
        }

        fn disk(&self) -> Config {
            config::load(&self.path).unwrap()
        }

        /// Nothing changed anywhere, and the refusal is still in sight.
        fn unchanged(&self, snap: &Snapshot, value: impl Fn(&Config) -> String, before: &str) {
            assert_eq!(value(&self.disk()), before, "saved");
            assert_eq!(value(&self.app.cfg), before, "selected");
            assert_eq!(value(&self.app.ctrl.config()), before, "worker");
            assert_eq!((snap.phase, snap.starts, snap.health.model.as_deref()), (Phase::Running, 0, Some("old")));
            let refusal = t(Lang::Es, "port_foreign");
            assert!(
                snap.message.as_ref().is_some_and(|(err, text)| *err && text.contains(refusal)),
                "the refusal stays after the server was seen again: {:?}",
                snap.message
            );
            let said = snap.message.as_ref().map(|m| m.1.as_str()).unwrap_or_default();
            assert!(said.ends_with(t(Lang::Es, "change_not_made")), "{said}");
            assert!(snap.refused && !snap.restarting && !snap.asked);
            assert_eq!(platform::listener_pid(self.server.port), Some(std::process::id()), "same listener");
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.server.close();
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn headless(cfg: Config, cfg_path: PathBuf) -> BasaltApp {
        let notify = || -> std::sync::Arc<dyn Fn() + Send + Sync> { std::sync::Arc::new(|| {}) };
        let ctrl = Controller::new(cfg.clone(), Lang::from_pref(&cfg.ui.language), notify());
        BasaltApp {
            narrow: false,
            sizes: [None; 2],
            ctx: egui::Context::default(),
            ctrl,
            upd: Updater::new(notify()),
            cfg_path,
            lang: Lang::from_pref(&cfg.ui.language),
            cfg,
            hwnd: None,
            translucent: false,
            icon: None,
            basalt_icon: None,
            edit: None,
            extra_edit: None,
            settings_h: 0.0,
            row_gap: 0.0,
            label_w: 0.0,
            button_h: BUTTON_H.1,
            memory_h: 0.0,
            card_tab: CardTab::Memory,
            card_shown: CardTab::Memory,
            card_tabs: vec![],
            notices_seen: vec![],
            understood: vec![],
            notice_h: 0.0,
            marks: vec![],
            tab_h: 0.0,
            last_learned: 0,
            installed: None,
            downloading: None,
            switching: None,
            first: None,
            baseline_pending: true,
            after_stop: None,
            then_start: false,
            best_context: None,
            limit_for: String::new(),
            show_notice: false,
            view_settings: false,
            tab: SettingsTab::Basalt,
            quitting: false,
            quit_stops: None,
            allow_close: false,
            in_tray: false,
            free_memory_at: None,
            copied: None,
            save_error: None,
            snapshot: None,
            started: Instant::now(),
            shot_sent: false,
            last_test_done: 0,
            results: None,
            results_snapshot: false,
            catalog: Catalog::new(notify()),
            models: None,
            models_snapshot: false,
            versions: Versions::new(notify()),
            versions_view: None,
            versions_snapshot: false,
            setup_view: None,
            setup_run: None,
            setup_snapshot: false,
            chat: None,
            chat_wanted: false,
            was_loading: false,
        }
    }

    #[test]
    fn auto_and_results_follow_the_probed_release() {
        let model = "Qwen4-35B-A3B-NVFP4.basalt";
        let mut cfg = Config { model: model.into(), ..Default::default() };
        cfg.set("port", "0".into());
        let test = |release: &str, kv: &str| config::AutoRec {
            source: "test".into(),
            basalt_version: Some(release.into()),
            values: [("kv".into(), kv.into()), ("context".into(), "99999999".into())].into(),
            results: vec![config::TestRow { tok_s: Some(50.0), ..Default::default() }],
            ..Default::default()
        };
        cfg.record_test(model, test("0.8.0", "nvfp4"));
        cfg.record_test(model, test("0.9.0", "int8"));
        let original = cfg.clone();
        let mut app = headless(cfg, PathBuf::new());
        let mut snap = Snapshot { hw: Some(Default::default()), ..Default::default() };
        let probe = |v: &str| Some(crate::probe::ProbeResult { version: Some(v.into()), ..Default::default() });
        for (v, kv) in [("0.9.0", "int8"), ("0.8.0", "nvfp4"), ("0.9.0", "int8")] {
            snap.probe = probe(v);
            let (values, source) = app.auto_values(&snap);
            assert_eq!(values["kv"], kv);
            assert_ne!(values["context"], "99999999");
            assert!(source.contains(v));
            let preview = app.result_preview(&snap).unwrap();
            assert_eq!(preview.rec.basalt_version.as_deref(), Some(v));
            assert_eq!(preview.values.as_ref(), Some(&values));
        }
        assert_eq!(app.cfg, original);

        let fallback = |app: &BasaltApp, snap: &Snapshot| {
            let (values, source) = app.auto_base(snap);
            assert_eq!(values, crate::recommend::estimate(&app.cfg, snap.hw.as_ref().unwrap()));
            assert_eq!(source, app.t("auto_hint_hw"));
            assert!(app.result_preview(snap).unwrap().values.is_none());
        };
        snap.probing = true;
        fallback(&app, &snap);
        snap.probing = false;
        snap.probe_install.0 = "previous".into();
        fallback(&app, &snap);
        snap.probe_install = (String::new(), "other".into());
        fallback(&app, &snap);
        snap.probe_install = Default::default();
        for version in [None, probe("unknown"), probe("0.10.0")] {
            snap.probe = version;
            fallback(&app, &snap);
        }
        snap.probe = probe("0.9.0");
        app.cfg.auto.as_mut().unwrap().basalt_version = None;
        fallback(&app, &snap);
        app.cfg.use_model("other.basalt");
        snap.probe = probe("0.8.0");
        assert!(app.matching_test(&snap).is_none());
        assert!(app.result_preview(&snap).is_none());
    }

    /// What the main window does with each snapshot about a change that waits for a stop.
    fn step(app: &mut BasaltApp, snap: &Snapshot) {
        app.settle_change(snap);
    }

    fn waiting(app: &BasaltApp) -> Option<&AfterStop> {
        app.after_stop.as_ref()
    }

    fn model(c: &Config) -> String {
        config::file_name(&c.model).to_string()
    }

    fn context(c: &Config) -> String {
        c.option("context").unwrap().value.clone()
    }

    /// Run the close handler without closing a real window.
    fn quit_frame(app: &mut BasaltApp, snap: &Snapshot, x: bool) -> (bool, bool) {
        use egui::{ViewportCommand, ViewportId};
        let mut input = egui::RawInput::default();
        if x {
            input.viewports.get_mut(&ViewportId::ROOT).unwrap().events.push(egui::ViewportEvent::Close);
        }
        let out = app.ctx.clone().run(input, |ctx| app.handle_close(ctx, snap));
        let commands = &out.viewport_output[&ViewportId::ROOT].commands;
        (commands.contains(&ViewportCommand::Close), commands.contains(&ViewportCommand::CancelClose))
    }

    #[test]
    fn quit_waits_for_test_cancellation() {
        let mut rig = Rig::new("quit-test");
        let mut snap = rig.app.ctrl.snapshot();
        snap.phase = Phase::Testing;
        rig.app.quitting = true;
        assert_eq!(quit_frame(&mut rig.app, &snap, false), (false, false));
        snap.phase = Phase::Stopped;
        assert_eq!(quit_frame(&mut rig.app, &snap, true), (false, true));
        snap.stops += 1;
        assert_eq!(quit_frame(&mut rig.app, &snap, false), (true, false));
    }

    #[test]
    fn a_refused_quit_before_the_poll_keeps_the_window_open() {
        let mut rig = Rig::new("quit-early");
        let mut snap = rig.app.ctrl.snapshot();
        rig.app.quitting = true;
        rig.app.quit_stops = Some(snap.stops);
        snap.stops += 1;
        snap.phase = Phase::Error;
        snap.refused = true;
        // Even a second X in the frame that receives the refusal must not close the window.
        assert_eq!(quit_frame(&mut rig.app, &snap, true), (false, true));
        assert!(!rig.app.allow_close && !rig.app.quitting && rig.app.quit_stops.is_none());
    }

    #[test]
    fn a_refused_quit_after_the_poll_allows_a_retry() {
        // A parallel test can fork and keep the listener alive after server.close().
        #[cfg(target_os = "linux")]
        if crate::platform::run_socket_test_in_child() { return; }
        let mut rig = Rig::new("quit-late");
        rig.app.cfg.ui.close_action = "stop".into();
        let running = rig.app.ctrl.snapshot();
        assert_eq!(quit_frame(&mut rig.app, &running, true), (false, true));
        quit_frame(&mut rig.app, &running, false);
        let refused = rig.wait(|s| s.stops == 1 && s.phase == Phase::Running);
        assert!(refused.refused);
        assert_eq!(quit_frame(&mut rig.app, &refused, false), (false, false));
        assert!(rig.app.can_restart(&refused) && !rig.app.allow_close && rig.app.quit_stops.is_none());
        assert!(rig.app.ctrl.snapshot().message.unwrap().1.contains(t(Lang::Es, "port_foreign")));

        // Retry with the old refusal still visible. Only the next stop can settle this request.
        assert_eq!(quit_frame(&mut rig.app, &refused, true), (false, true));
        rig.server.close();
        assert_eq!(quit_frame(&mut rig.app, &refused, false), (false, false));
        assert!(rig.app.quitting && rig.app.quit_stops == Some(1));
        let done = rig.wait(|s| s.stops == 2);
        assert!(!done.refused);
        assert_eq!(quit_frame(&mut rig.app, &done, false), (true, false));
        assert!(rig.app.allow_close);
    }

    #[test]
    fn a_refused_stop_keeps_the_model() {
        let mut rig = Rig::new("model");
        let snap = rig.app.ctrl.snapshot();
        let new = rig.root.join("new.basalt").display().to_string();
        rig.app.cfg.started.insert("new.basalt".into()); // (no question of the first start)
        rig.app.change_model(&new, None, &snap);
        let snap = rig.after_refusal();
        rig.unchanged(&snap, model, "old.basalt");
    }

    #[test]
    fn a_refused_stop_keeps_the_context_of_the_chat() {
        let mut rig = Rig::new("context");
        let snap = rig.app.ctrl.snapshot();
        let old = rig.app.cfg.model.clone();
        rig.app.use_from_chat(&old, 65536, &snap);
        let snap = rig.after_refusal();
        rig.unchanged(&snap, context, "32768");
    }

    #[test]
    fn a_refused_stop_keeps_the_version() {
        let mut rig = Rig::new("version");
        let snap = rig.app.ctrl.snapshot();
        let before = rig.app.cfg.basalt_dir.clone();
        let dir = rig.root.join("basalt-v0.9.0");
        rig.app.switch_install(&dir, &crate::versions::Runtime::default(), &snap);
        let snap = rig.after_refusal();
        rig.unchanged(&snap, |c| c.basalt_dir.clone(), &before);
    }

    #[test]
    fn test_offers_follow_the_model_and_only_completed_decisions() {
        let model = "Qwen4-35B-A3B-NVFP4.basalt";
        let mut cfg = Config { model: model.into(), ..Default::default() };
        let mut snap = Snapshot::default();
        assert!(snap.offers_test(&cfg, model), "new model");
        cfg.started.insert(model.into());
        cfg.baseline_tests("0.8.0");
        assert!(!snap.offers_test(&cfg, model), "unknown version");
        let release = |v: &str| Some(crate::probe::ProbeResult { version: Some(v.into()), ..Default::default() });
        snap.probe = release("0.9.0");
        assert!(snap.offers_test(&cfg, model));
        snap.probing = true;
        assert!(!snap.offers_test(&cfg, model));
        snap.probing = false;
        cfg.record_test(model, config::AutoRec { source: "test".into(), basalt_version: Some("0.9.0".into()), ..Default::default() });
        assert!(!snap.offers_test(&cfg, model));
        cfg.record_test(model, config::AutoRec { source: "test".into(), basalt_version: Some("0.10.0".into()), ..Default::default() });
        assert!(!snap.offers_test(&cfg, model), "older measurement retained");
        cfg.use_model("other.basalt");
        assert!(!snap.offers_test(&cfg, model), "the destination model has a test");
        snap.probe = release("0.11.0");
        assert!(snap.offers_test(&cfg, model));
        cfg.autotest.vary.truncate(1);
        cfg.autotest.vary[0].values.truncate(1);
        assert!(!snap.offers_test(&cfg, model), "nothing to compare");
    }

    #[test]
    fn starting_without_a_test_remembers_only_the_offered_release() {
        let mut rig = Rig::new("skip-release");
        let mut snap = rig.app.ctrl.snapshot();
        snap.phase = Phase::Stopped;
        snap.server = Default::default();
        snap.problems.clear();
        snap.probe.as_mut().unwrap().version = Some("v0.9.0".into());
        rig.app.cfg.baseline_tests("0.8.0");
        let old = rig.app.cfg.model.clone();
        rig.app.start(&snap);
        assert!(matches!(rig.app.first.take(), Some((first::First::Chosen, Some(v))) if v == "0.9.0"));
        // Dismissing the question leaves the next explicit start eligible.
        rig.app.use_from_chat(&old, 65536, &snap);
        assert!(matches!(rig.app.first.take(), Some((first::First::Chat(_, 65536), _))));
        assert_eq!(context(&rig.app.cfg), "32768");
        rig.app.first_change(first::First::Chosen, false, &snap);
        let disk = rig.disk();
        assert!(!snap.offers_test(&disk, &old));
        assert!(!disk.offer_retest(&old, "0.8.0"));
        assert!(disk.offer_retest(&old, "0.10.0"));
        assert!(snap.offers_test(&disk, "new.basalt"));
    }

    #[test]
    fn a_refused_stop_keeps_the_model_after_the_first_start_question() {
        let mut rig = Rig::new("first");
        let mut snap = rig.app.ctrl.snapshot();
        snap.probe.as_mut().unwrap().version = Some("0.9.0".into());
        let new = rig.root.join("new.basalt").display().to_string();
        rig.app.go_first(first::First::Another(new), false, &snap);
        let snap = rig.after_refusal();
        rig.unchanged(&snap, model, "old.basalt");
        assert!(!rig.disk().started.contains("new.basalt"), "not marked as started");
        assert!(rig.disk().test_skips.is_empty());
    }

    #[test]
    fn a_stop_that_goes_well_changes_the_model_and_starts_it() {
        let mut rig = Rig::new("stopped");
        let snap = rig.app.ctrl.snapshot();
        let new = rig.root.join("new.basalt").display().to_string();
        rig.app.cfg.started.insert("new.basalt".into());
        rig.server.close(); // nothing on the port when the stop looks: there is nothing to refuse
        rig.app.change_model(&new, None, &snap);
        let since = Instant::now();
        let snap = loop {
            let snap = rig.app.ctrl.snapshot();
            step(&mut rig.app, &snap);
            if snap.stops >= 1 && snap.starts >= 1 {
                break snap;
            }
            assert!(since.elapsed() < Duration::from_secs(30), "{:?} {:?}", snap.phase, snap.message);
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(model(&rig.disk()), "new.basalt");
        assert_eq!(model(&rig.app.ctrl.config()), "new.basalt");
        // (the engine is missing: the start fails, but it was asked for with the new model)
        assert_eq!(snap.phase, Phase::Error);
        assert!(!snap.refused && waiting(&rig.app).is_none());
    }

    /// Every message of the window goes in the memory card's place, one at a time: first what was just done, then a failed
    /// save, then what is missing to start (which has no "Entendido" and goes only when it is solved).
    #[test]
    fn the_messages_take_turns_in_the_memory_card() {
        let root = std::env::temp_dir().join(format!("magma-notices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut cfg = Config::default();
        cfg.basalt_dir = root.join("missing-basalt").display().to_string();
        cfg.ui.language = "es".into();
        let mut app = headless(cfg, root.join("magma.json"));
        let problem = t(Lang::Es, "pf_dir_missing").to_string();
        let mut snap = Snapshot { message: Some((true, "Basalt terminó: falta memoria".into())), problems: vec![problem.clone(), t(Lang::Es, "pf_no_model").into()], ..Default::default() };
        app.save_error = Some("disco lleno".into());
        let all = app.notices(&snap);
        let order: Vec<(Source, Tone)> = all.iter().map(|n| (n.source, n.tone)).collect();
        assert_eq!(order, [(Source::Message, Tone::Error), (Source::Save, Tone::Error), (Source::Problems, Tone::Warning)]);
        assert_eq!(all[2].text, problem, "the missing model is said where the model is chosen");
        assert_eq!(all[2].tab, Some(SettingsTab::Install));
        // understood: the message stays away for this stop, and comes back with the same words after another one
        app.understood.push(all[0].clone());
        assert!(!app.notices(&snap).iter().any(|n| !app.understood.contains(n) && n.source == Source::Message));
        snap.stops += 1;
        assert!(app.notices(&snap).iter().any(|n| !app.understood.contains(n) && n.source == Source::Message));
        // a short note is a tab too, in the colour of information
        snap.message = Some((false, "Basalt detenido".into()));
        assert!(app.notices(&snap).iter().any(|n| n.source == Source::Message && n.tone == Tone::Info));
        // with Basalt running, what is missing to start is not said
        snap.phase = Phase::Running;
        assert!(!app.notices(&snap).iter().any(|n| n.source == Source::Problems));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The memory card's tabs: the messages first, then the memory, then the server data while it runs. A new message comes
    /// to the front; one understood goes, and so does its tab.
    #[test]
    fn the_memory_card_has_a_tab_for_each_message() {
        let root = std::env::temp_dir().join(format!("magma-tabs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut cfg = Config::default();
        cfg.ui.language = "es".into();
        cfg.ui.show_status = true;
        let mut app = headless(cfg, root.join("magma.json"));
        let mut snap = Snapshot::default();
        app.update_tabs(&snap);
        assert_eq!((app.card_tabs.clone(), app.card_tab.clone()), (vec![CardTab::Memory], CardTab::Memory), "one tab, one dot");
        snap.message = Some((true, "Basalt terminó".into()));
        app.save_error = Some("disco lleno".into());
        app.update_tabs(&snap);
        let kinds: Vec<_> = app.card_tabs.iter().map(|t| match t { CardTab::Notice(n) => Some(n.source), _ => None }).collect();
        assert_eq!(kinds, [Some(Source::Message), Some(Source::Save), None]);
        assert!(matches!(&app.card_tab, CardTab::Notice(n) if n.source == Source::Message), "a new message comes to the front");
        // chosen by hand, the memory stays chosen while nothing new comes
        app.card_tab = CardTab::Memory;
        app.update_tabs(&snap);
        assert_eq!(app.card_tab, CardTab::Memory);
        // understood: that tab goes; the server data is a tab only while it runs and has something to show
        let CardTab::Notice(first) = app.card_tabs[0].clone() else { panic!() };
        app.understood.push(first);
        snap.phase = Phase::Running;
        snap.status = Some(serde_json::json!({}));
        app.update_tabs(&snap);
        let kinds: Vec<_> = app.card_tabs.iter().map(|t| match t { CardTab::Notice(n) => Some(n.source), _ => None }).collect();
        assert_eq!(kinds, [Some(Source::Save), None, None]);
        assert_eq!(app.card_tabs.last(), Some(&CardTab::Data));
        // a chosen tab that goes leaves the memory chosen
        app.card_tab = CardTab::Data;
        snap.phase = Phase::Stopped;
        app.update_tabs(&snap);
        assert_eq!(app.card_tab, CardTab::Memory);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A path to a setting stays on one line in a notice; the rest of the text can break anywhere it usually does.
    #[test]
    fn notices_keep_the_paths_together() {
        let nb = '\u{a0}';
        for lang in [Lang::Es, Lang::En] {
            let kept = keep_together(t(lang, "unverified_hint"));
            let inside = &kept[kept.find('(').unwrap()..=kept.find(')').unwrap()];
            assert!(!inside.contains(' ') && inside.contains(nb), "{inside}");
            assert!(kept.starts_with(&t(lang, "unverified_hint")[..5]) && kept.contains(' '), "outside, spaces stay: {kept}");
            let key = keep_together(t(lang, "key_hint"));
            assert!(key.contains(&format!("{nb}→{nb}")), "{key}");
        }
        assert_eq!(keep_together("Revisa «Clave API» ya"), format!("Revisa «Clave{nb}API» ya"));
        assert_eq!(keep_together("a (b c) d"), format!("a (b{nb}c) d"));
    }

    /// Decision 4: the foreign server of the rig is said to be unverified, with where to look, and nothing it says about its
    /// model is taken. The chat is not opened for it, also when asked for (tray, chat at start).
    #[test]
    fn a_foreign_server_is_unverified() {
        let mut rig = Rig::new("unverified");
        let snap = rig.wait(|s| s.foreign());
        assert_eq!((snap.word(Lang::Es), snap.word(Lang::En)), ("Sin verificar".into(), "Unverified".into()));
        assert!(!snap.can_chat() && !snap.server.managed_child);
        let notice = rig.app.server_notice(&snap).unwrap();
        assert!(notice.text.contains(&format!(" 127.0.0.1:{},", rig.server.port)), "{notice:?}");
        assert_eq!((notice.tab, notice.detail.as_deref(), notice.tone), (Some(SettingsTab::Install), Some(t(Lang::Es, "unverified_hint")), Tone::Warning));
        assert!(rig.app.notices(&snap).contains(&notice));
        let said = rig.app.chat_server(&snap);
        assert!(!said.ready());
        assert_eq!((said.context, said.percent, said.model.as_str()), (None, None, "old"), "the configured file, not the answer");
        rig.app.chat_wanted = true;
        let _ = rig.app.ctx.clone().run(egui::RawInput::default(), |ctx| rig.app.chat_window(ctx, &snap));
        assert!(rig.app.chat.is_none(), "not opened");
        // Once it is the configured Basalt, it is as before.
        let mut verified = snap.clone();
        verified.server.identity = crate::controller::server::Identity::Verified;
        assert!(verified.can_chat() && rig.app.server_notice(&verified).is_none());
        verified.server.key_warning = crate::controller::server::KeyWarning::Missing;
        let key = rig.app.server_notice(&verified).unwrap();
        assert_eq!((key.text.as_str(), key.tab), (t(Lang::Es, "key_missing"), Some(SettingsTab::Basalt)));
        assert_eq!(rig.app.chat_server(&verified).context, Some(32768));
    }
}
