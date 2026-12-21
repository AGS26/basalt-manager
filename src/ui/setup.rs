//! Window of the first installation: the computer, the model and the installation itself, that goes on by itself to a
//! Basalt that answers. Part of app.rs (it uses its state).

use super::models::{decimal, fit_reason, row_button, step_label, type_labels};
use super::versions_window::{failure_label, size_label, stage_label};
use super::*;
use crate::catalog::{self, Local};
use crate::platform::Shortcut;
use crate::setup::{self, Candidate, Computer, Item};
use crate::versions::{label, Env, Installed, Needs, Stage, Target};
use std::path::Path;
use std::sync::{Arc, Mutex};

const WIDTH: f32 = 680.0;
const HELP_W: f32 = 560.0;
/// Models shown until all of them are asked for, and rows at once then.
const FEW: usize = 3;
const ROWS: f32 = 6.0;
const ROW_H: f32 = 50.0;
const DRIVERS: &str = "https://www.nvidia.com/drivers/";
/// Not Basalt's, nor tried with this app: only where to find it.
const BASALT_ADA: &str = "https://github.com/KurrynDev13/Basalt-Ada";

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Computer,
    Model,
    /// How the main window will be.
    Mode,
    Shortcuts,
    Install,
}

/// The main window in each mode, small: dark and light. They are made by `local/herramientas/capturas_modos.py`.
const PICTURES: [[&[u8]; 2]; 2] = [
    [include_bytes!("../../assets/mode-simple-dark.png"), include_bytes!("../../assets/mode-simple-light.png")],
    [include_bytes!("../../assets/mode-detailed-dark.png"), include_bytes!("../../assets/mode-detailed-light.png")],
];

/// The shortcuts that are offered, with their texts (and "_hint" for what each one is).
const SHORTCUTS: [(Shortcut, &str); 3] = [(Shortcut::Desktop, "short_desktop"), (Shortcut::StartMenu, "short_start"), (Shortcut::SignIn, "short_sign_in")];

/// What takes a moment to find out: the computer and the Basalt the folder has.
#[derive(Clone, Default)]
struct Found {
    pc: Computer,
    here: Vec<Installed>,
}

pub(super) struct SetupView {
    window: OwnWindow,
    page: Page,
    home: PathBuf,
    /// Why the folder cannot be used.
    folder_error: Option<String>,
    found: Arc<Mutex<Option<Found>>>,
    /// Model file; None: the one proposed.
    chosen: Option<String>,
    all: bool,
    list: Option<List>,
    /// Asking whether to cancel: bytes it would free.
    asking: Option<u64>,
    /// The mode chosen, and the shortcuts: they are set when the installation begins.
    simple: bool,
    shortcuts: [bool; 3],
    /// Bytes to download with the model chosen.
    total: u64,
    /// `PICTURES` ready to draw, and whether they are the light ones.
    pictures: Option<(bool, [Option<egui::TextureHandle>; 2])>,
}

/// The models that fit, calculated once in a while and not on every frame.
struct List {
    at: Instant,
    models: Vec<Candidate>,
    /// Bytes free on the disk.
    free: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
enum Step {
    Basalt,
    Model,
    Settings,
    Start,
    Done,
}

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Going,
    /// Cancelled, or left half done the last time.
    Stopped,
    Failed(String),
}

/// What deleting the installation ended with.
type Undone = Arc<Mutex<Option<Result<Config, String>>>>;

/// The installation under way. It does not need its window.
pub(super) struct Run {
    home: PathBuf,
    file: String,
    step: Step,
    status: Status,
    /// The download of this step began.
    launched: bool,
    /// The list this step needs was asked for.
    asked: bool,
    /// The model was never used here: it gets its settings.
    fresh: bool,
    /// `Snapshot::starts` before starting Basalt.
    starts: u32,
    /// Cancelled: everything stops first, and then what it downloaded is deleted.
    undoing: bool,
    undone: Option<Undone>,
}

impl Run {
    pub(super) fn going(&self) -> bool {
        self.status == Status::Going && self.step != Step::Done && !self.undoing
    }

    /// Going on, or being undone.
    pub(super) fn busy(&self) -> bool {
        self.going() || self.undoing
    }

    fn next(&mut self, step: Step) {
        (self.step, self.launched, self.asked) = (step, false, false);
    }
}

enum Action {
    Folder,
    /// Basalt is already somewhere else.
    Have,
    Page(Page),
    Open(String),
    Choose(String),
    Refresh,
    Go,
    Again,
    Pause,
    /// Cancel and delete: asks first.
    Ask,
    Keep,
    Undo,
    Chat,
    Test,
}

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Pending,
    Going,
    Done,
    Bad,
}

/// A step as the window shows it.
struct Line {
    name: String,
    mark: Mark,
    about: String,
    fraction: Option<f32>,
}

/// A drawn mark (no font dependency).
fn mark(ui: &mut egui::Ui, what: Mark) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
    let (c, p) = (rect.center(), ui.painter());
    let lines = |points: &[(f32, f32)], col: Color32| {
        for w in points.windows(2) {
            p.line_segment([c + Vec2::new(w[0].0, w[0].1), c + Vec2::new(w[1].0, w[1].1)], Stroke::new(1.8f32, col));
        }
    };
    match what {
        Mark::Pending => {
            p.circle_stroke(c, 5.0, Stroke::new(1.3f32, fg3()));
        }
        Mark::Going => {
            p.circle_filled(c, 9.0, alpha(orange(), 45));
            p.circle_filled(c, 4.5, orange());
        }
        Mark::Done => lines(&[(-5.0, 0.0), (-1.5, 4.0), (5.5, -4.5)], good()),
        Mark::Bad => {
            lines(&[(-4.0, -4.0), (4.0, 4.0)], error_color());
            lines(&[(-4.0, 4.0), (4.0, -4.0)], error_color());
        }
    }
}

fn text(ui: &mut egui::Ui, s: impl Into<String>, size: f32, col: Color32) {
    ui.add(egui::Label::new(RichText::new(s).size(size).color(col)).wrap());
}

/// Two buttons, one at each end; the main one, on the right and `width` wide.
fn buttons(ui: &mut egui::Ui, left: Option<&str>, right: Option<(&str, bool)>, width: f32) -> (bool, bool) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
    let mut button = |x: f32, w: f32, s: &str, primary: bool, enabled: bool| {
        let place = egui::Rect::from_min_size(egui::pos2(x, r.top()), Vec2::new(w, 28.0));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("setup-button", primary)).max_rect(place));
        row_button(&mut child, s, primary, enabled).clicked() && enabled
    };
    let a = left.is_some_and(|s| button(r.left(), 150.0, s, false, true));
    let b = right.is_some_and(|(s, enabled)| button(r.right() - width, width, s, true, enabled));
    (a, b)
}

/// Two or three buttons without a main one: the ones of `left` together, and `right` at the other end.
fn plain_buttons(ui: &mut egui::Ui, left: &[&str], right: (&str, bool, bool), width: f32) -> Option<usize> {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
    let mut clicked = None;
    let mut button = |n: usize, x: f32, w: f32, s: &str, primary: bool, enabled: bool| {
        let place = egui::Rect::from_min_size(egui::pos2(x, r.top()), Vec2::new(w, 28.0));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("setup-plain", n)).max_rect(place));
        if row_button(&mut child, s, primary, enabled).clicked() && enabled {
            clicked = Some(n);
        }
    };
    for (i, s) in left.iter().enumerate() {
        button(i, r.left() + i as f32 * (width + 10.0), width, s, false, true);
    }
    let (s, primary, enabled) = right;
    button(left.len(), r.right() - width, width, s, primary, enabled);
    clicked
}

/// Bytes still to download of a model.
fn model_left(c: &Candidate) -> u64 {
    match c.local {
        Local::Ready => 0,
        Local::Partial(n) => c.model.size.saturating_sub(n),
        _ => c.model.size,
    }
}

impl BasaltApp {
    /// Nothing to start yet, or an installation that did not get to its model.
    pub(super) fn needs_setup(&self, snap: &Snapshot) -> bool {
        let none = self.cfg.basalt_dir.trim().is_empty() && self.cfg.executable.trim().is_empty();
        let half = self.cfg.model.trim().is_empty() && !self.cfg.setup.model.is_empty();
        versions::SUPPORTED && !snap.phase.active() && (none || half)
    }

    pub(super) fn open_setup(&mut self) {
        if self.setup_view.is_some() {
            return;
        }
        if self.setup_run.as_ref().is_some_and(|r| r.step == Step::Done) {
            self.setup_run = None;
        }
        if self.setup_run.is_none() && !self.cfg.setup.model.is_empty() {
            // left half done the last time
            let (home, file) = (PathBuf::from(&self.cfg.setup.folder), self.cfg.setup.model.clone());
            self.setup_run = Some(self.new_run(home, file, Status::Stopped));
        }
        let view = SetupView {
            window: OwnWindow::new(WIDTH, 440.0),
            page: if self.setup_run.is_some() { Page::Install } else { Page::Computer },
            home: self.setup_run.as_ref().map_or_else(|| self.cfg.basalt_home(), |r| r.home.clone()),
            folder_error: None,
            found: Default::default(),
            chosen: None,
            all: false,
            list: None,
            asking: None,
            // (the first time, what most people will want; later, what there is)
            simple: self.cfg.ui.simple || self.cfg.basalt_dir.trim().is_empty(),
            shortcuts: SHORTCUTS.map(|s| platform::has_shortcut(s.0) || (self.cfg.basalt_dir.trim().is_empty() && s.0 != Shortcut::SignIn && platform::offers(s.0))),
            total: 0,
            pictures: None,
        };
        self.look_around(&view);
        self.setup_view = Some(view);
        self.catalog.refresh();
        self.versions.check(false);
    }

    /// Looks at the computer and the folder, in the background.
    fn look_around(&self, view: &SetupView) {
        let (cfg, found, ctx) = (setup::at(&self.cfg, &view.home), view.found.clone(), self.ctx.clone());
        if let Ok(mut f) = found.lock() {
            *f = None;
        }
        std::thread::spawn(move || {
            let now = Found { pc: setup::look(), here: versions::installed(&cfg, &[], false) };
            if let Ok(mut f) = found.lock() {
                *f = Some(now);
            }
            ctx.request_repaint();
        });
    }

    fn new_run(&self, home: PathBuf, file: String, status: Status) -> Run {
        let fresh = setup::is_new(&self.cfg, &file);
        Run { home, file, step: Step::Basalt, status, launched: false, asked: false, fresh, starts: 0, undoing: false, undone: None }
    }

    pub(super) fn setup_window(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        // the first time it opens by itself: after the main window is there, or on Linux that one would cover it
        if self.setup_view.is_some() && ctx.cumulative_pass_nr_for(egui::ViewportId::ROOT) < 5 {
            ctx.request_repaint();
            return;
        }
        let Some(mut view) = self.setup_view.take() else { return };
        let mut window = std::mem::replace(&mut view.window, OwnWindow::new(WIDTH, 0.0));
        let mut closed = false;
        let asked = window.show(ctx, "setup", t(self.lang, "setup_title"), |ui| closed |= self.setup_content(ui, &mut view, snap));
        view.window = window;
        if closed || asked {
            ctx.request_repaint();
        } else {
            self.setup_view = Some(view);
        }
    }

    /// `--setup [model|install] --snapshot`: the same content in the main window.
    pub(super) fn setup_in_main(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let Some(mut view) = self.setup_view.take() else { return };
        let has = |a: &str| std::env::args().any(|x| x == a);
        view.all = has("--all");
        view.asking = has("--ask").then_some(19_000_000_000);
        if has("model") {
            view.page = Page::Model;
        } else if has("mode") {
            view.page = Page::Mode;
        } else if has("shortcuts") {
            (view.page, view.total) = (Page::Shortcuts, 31_400_000_000);
        } else if has("install") {
            view.page = Page::Install;
            if self.setup_run.is_none() {
                self.setup_run = Some(self.new_run(view.home.clone(), "Qwen4-35B-A3B-NVFP4.basalt".into(), Status::Going));
            }
        }
        let frame = egui::Frame::default().fill(bg()).inner_margin(WINDOW_MARGIN);
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| self.setup_content(ui, &mut view, snap));
        self.setup_view = Some(view);
    }

    /// Returns whether it was closed.
    fn setup_content(&mut self, ui: &mut egui::Ui, view: &mut SetupView, snap: &Snapshot) -> bool {
        let lang = self.lang;
        let closed = ui
            .horizontal(|ui| {
                ui.label(RichText::new(t(lang, "setup_title")).font(semibold(18.0)).color(fg()));
                help_button(ui, "setup", t(lang, "setup_title"), || t(lang, match view.page {
                    Page::Computer => "setup_help",
                    Page::Model => "setup_help_model",
                    Page::Mode => "setup_help_mode",
                    Page::Shortcuts => "setup_help_shortcuts",
                    Page::Install => "setup_help_install",
                }), HELP_W);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| window_button(ui, WinButton::Close).clicked()).inner
            })
            .inner;
        let found = view.found.lock().ok().and_then(|f| f.clone());
        let action = match view.page {
            Page::Computer => self.setup_computer(ui, view, found.as_ref(), snap),
            Page::Model => self.setup_model(ui, view, found.as_ref(), snap),
            Page::Mode => self.setup_mode(ui, view),
            Page::Shortcuts => self.setup_shortcuts(ui, view, snap),
            Page::Install => self.setup_install(ui, view.asking, snap),
        };
        let closes = action.is_some_and(|a| self.setup_action(a, view, snap));
        closed || closes
    }

    // -------------------------------------------------------------------------------------------- the computer

    fn setup_computer(&self, ui: &mut egui::Ui, view: &SetupView, found: Option<&Found>, snap: &Snapshot) -> Option<Action> {
        let lang = self.lang;
        let mut action = None;
        text(ui, t(lang, "setup_1"), 12.0, fg3());
        ui.add_space(8.0);
        card(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            section(ui, t(lang, "setup_computer"));
            let Some(f) = found else {
                text(ui, t(lang, "checking"), 12.5, fg2());
                return;
            };
            for c in f.pc.checks() {
                ui.horizontal(|ui| {
                    mark(ui, if c.problem.is_some() { Mark::Bad } else { Mark::Done });
                    let key = match c.item {
                        Item::Gpu => "setup_gpu",
                        Item::Driver => "setup_driver",
                        Item::System => "setup_system",
                        Item::Cpu => "setup_cpu",
                        Item::Ram => "setup_ram",
                    };
                    let (r, _) = ui.allocate_exact_size(Vec2::new(96.0, 20.0), Sense::hover());
                    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, t(lang, key), egui::FontId::proportional(13.0), fg2());
                    let value = if c.value.is_empty() { "—" } else { c.value.as_str() };
                    ui.label(RichText::new(value).size(13.0).color(fg()));
                });
                let Some(why) = c.problem else { continue };
                ui.horizontal_top(|ui| {
                    ui.add_space(28.0);
                    ui.vertical(|ui| {
                        text(ui, t(lang, why), 12.0, error_color());
                        let link = match why {
                            // (on Linux it comes from the distribution)
                            "setup_no_gpu" | "setup_old_driver" if cfg!(windows) => Some(("setup_get_driver", DRIVERS)),
                            "setup_ada_gpu" => Some(("setup_see_ada", BASALT_ADA)),
                            _ => None,
                        };
                        if let Some((key, url)) = link {
                            if ui.link(RichText::new(t(lang, key)).size(12.0)).on_hover_text(url).clicked() {
                                action = Some(Action::Open(url.into()));
                            }
                        }
                    });
                });
            }
        });
        ui.add_space(10.0);
        card(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            section(ui, t(lang, "setup_folder"));
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if small_button(ui, t(lang, "choose"), true).clicked() {
                        action = Some(Action::Folder);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(view.home.to_string_lossy()).monospace().size(12.5).color(fg())).truncate());
                    });
                });
            });
            let free = catalog::disk_free(&view.home).map(|f| format!("{} {}. ", size_label(lang, f), t(lang, "models_free")));
            text(ui, format!("{}{}", free.unwrap_or_default(), t(lang, "setup_folder_hint")), 12.0, fg3());
            if let Some(i) = found.and_then(|f| f.here.iter().find(|i| i.ready)) {
                text(ui, t(lang, "setup_here").replace("{}", &label(i.version)), 12.0, good());
            }
            if let Some(e) = &view.folder_error {
                text(ui, format!("{}: {e}", t(lang, "setup_folder_bad")), 12.0, error_color());
            }
        });
        ui.add_space(12.0);
        let have = self.needs_setup(snap).then(|| t(lang, "setup_have"));
        let ready = found.is_some_and(|f| f.pc.can_run());
        let (left, right) = buttons(ui, have, Some((t(lang, "setup_next"), ready)), 150.0);
        if left {
            action = Some(Action::Have);
        }
        if right {
            action = Some(Action::Page(Page::Model));
        }
        action
    }

    // -------------------------------------------------------------------------------------------- the model

    /// What is missing of Basalt in the folder. None: not known yet.
    fn setup_needs(&self, view: &SetupView, found: Option<&Found>) -> Option<Needs> {
        let here = &found?.here;
        if here.iter().any(|i| i.ready) {
            return Some(Needs::default());
        }
        let target = match here.first() {
            Some(i) => Target::Folder(i.version, i.dir.clone()),
            None => Target::Release(self.versions.state().releases.first()?.clone()),
        };
        Some(versions::needs(&setup::at(&self.cfg, &view.home), &target))
    }

    fn setup_model(&self, ui: &mut egui::Ui, view: &mut SetupView, found: Option<&Found>, snap: &Snapshot) -> Option<Action> {
        let lang = self.lang;
        let mut action = None;
        text(ui, t(lang, "setup_2"), 12.0, fg3());
        ui.add_space(8.0);
        let state = self.catalog.state();
        if state.loading || view.list.as_ref().is_none_or(|l| l.at.elapsed() > Duration::from_secs(2)) {
            let needs = self.setup_needs(view, found);
            let cfg = setup::at(&self.cfg, &view.home);
            let free = catalog::disk_free(&view.home);
            let room = free.map(|f| f.saturating_sub(needs.map_or(0, |n| n.disk)));
            view.list = Some(List { at: Instant::now(), models: setup::candidates(&cfg, &state.models, snap, room), free });
        }
        let needs = self.setup_needs(view, found);
        let List { models: list, free, .. } = view.list.as_ref()?;
        // without one of the two lists there is nothing to install
        let versions = self.versions.state();
        let no_versions = versions.error.as_ref().filter(|_| needs.is_none() && !versions.checking);
        let error = no_versions.or(state.error.as_ref().filter(|_| !state.loading && list.is_empty()));
        // the order would change while they arrive
        let waiting = state.loading || needs.is_none() || !snap.memory_ready;
        if let Some(e) = error {
            text(ui, format!("{}: {}", t(lang, "setup_no_network"), crate::i18n::reason(lang, e)), 13.0, error_color());
            ui.add_space(6.0);
            if small_button(ui, t(lang, "models_retry"), true).clicked() {
                action = Some(Action::Refresh);
            }
        } else if waiting || list.is_empty() {
            text(ui, t(lang, if waiting { "models_loading" } else { "models_none" }), 13.0, fg2());
        }
        let picked = view.chosen.as_ref().and_then(|f| list.iter().find(|c| c.model.file == *f));
        let chosen = picked.or(list.first()).filter(|_| !waiting && error.is_none());
        if let Some(chosen) = chosen {
            let is_chosen = |c: &Candidate| c.model.file == chosen.model.file;
            let shown: Vec<&Candidate> = list.iter().enumerate().filter(|(i, c)| view.all || *i < FEW || is_chosen(c)).map(|x| x.1).collect();
            let height = (shown.len() as f32).min(ROWS) * ROW_H;
            let margin = if shown.len() as f32 > ROWS { 10.0 } else { 0.0 }; // clear of the scroll bar
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().id_salt("setup-models").max_height(height).min_scrolled_height(height).auto_shrink([false, true]).show(ui, |ui| {
                    ui.set_max_width(ui.available_width() - margin);
                    for c in shown {
                        let best = c.model.file == list[0].model.file && c.short.is_none();
                        action = self.setup_model_row(ui, c, is_chosen(c), best).or(action.take());
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let page = t(lang, "setup_licence").replace("{}", chosen.model.name());
                if ui.link(RichText::new(page).size(12.0)).on_hover_text(chosen.model.page()).clicked() {
                    action = Some(Action::Open(chosen.model.page()));
                }
                if list.len() > FEW {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let s = format!("{} ({})", t(lang, "setup_all"), list.len());
                        ui.checkbox(&mut view.all, RichText::new(s).size(12.5).color(fg2()));
                    });
                }
            });
            ui.add_space(8.0);
            card(false).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let row = |ui: &mut egui::Ui, name: &str, value: String, col: Color32| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).size(12.5).color(fg2()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(value).size(12.5).color(col)));
                    });
                };
                let amount = |n: u64| if n == 0 { t(lang, "setup_have_it").to_string() } else { size_label(lang, n) };
                row(ui, t(lang, "setup_basalt_all"), amount(needs.unwrap_or_default().download()), fg());
                row(ui, t(lang, "setup_the_model"), amount(model_left(chosen)), fg());
                row(ui, t(lang, "setup_disk"), free.map_or("—".into(), |f| size_label(lang, f)), if chosen.short.is_some() { error_color() } else { fg() });
                if let Some(n) = chosen.short {
                    text(ui, t(lang, "models_no_space").replace("{}", &size_label(lang, n)), 12.0, error_color());
                }
            });
            if let Some(n) = found.and_then(|f| f.pc.commit_missing(&self.cfg, &chosen.usage)) {
                ui.add_space(6.0);
                text(ui, t(lang, "setup_commit").replace("{}", &decimal(lang, n)), 12.0, orange());
            }
        }
        ui.add_space(12.0);
        if snap.phase.active() {
            text(ui, t(lang, "setup_stop_first"), 12.0, orange());
        }
        let total = chosen.map_or(0, |c| model_left(c) + needs.map_or(0, |n| n.download()));
        let can = chosen.is_some_and(|c| c.short.is_none()) && !snap.phase.active();
        let (left, right) = buttons(ui, Some(t(lang, "setup_back")), Some((t(lang, "setup_next"), can)), 150.0);
        if left {
            action = Some(Action::Page(Page::Computer));
        }
        if right {
            let file = chosen.map(|c| c.model.file.clone());
            (view.chosen, view.total) = (file, total);
            action = Some(Action::Page(Page::Mode));
        }
        action
    }

    // -------------------------------------------------------------------------------------------- how it will be

    fn setup_mode(&self, ui: &mut egui::Ui, view: &mut SetupView) -> Option<Action> {
        const PICTURE: f32 = 176.0;
        const GAP: f32 = 14.0;
        let lang = self.lang;
        text(ui, t(lang, "setup_3"), 12.0, fg3());
        ui.add_space(8.0);
        let light = is_light();
        if view.pictures.as_ref().is_none_or(|p| p.0 != light) {
            let load = |i: usize| {
                let (rgba, w, h) = decode_png(PICTURES[i][light as usize])?;
                let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                Some(ui.ctx().load_texture(format!("mode-{i}-{light}"), image, egui::TextureOptions::LINEAR))
            };
            view.pictures = Some((light, [load(0), load(1)]));
        }
        let pictures = view.pictures.as_ref().map(|p| p.1.clone()).unwrap_or_default();
        let width = (ui.available_width() - GAP) / 2.0;
        let modes = [(true, "mode_simple", "mode_simple_about"), (false, "mode_detailed", "mode_detailed_about")];
        // both as tall as the one with more to say
        let about = |ui: &egui::Ui, key: &str| ui.painter().layout(t(lang, key).into(), egui::FontId::proportional(12.5), fg2(), width - 32.0);
        let height = modes.iter().map(|m| about(ui, m.2).size().y).fold(0.0, f32::max) + PICTURE + 74.0;
        let (all, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        for (i, (simple, name, text)) in modes.into_iter().enumerate() {
            let r = egui::Rect::from_min_size(all.min + Vec2::new(i as f32 * (width + GAP), 0.0), Vec2::new(width, height));
            let resp = ui.interact(r, egui::Id::new(("setup-mode", simple)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let chosen = view.simple == simple;
            let (fill, edge) = match (chosen, resp.hovered()) {
                (true, _) => (panel(), orange()),
                (_, true) => (alpha(raised(), 110), rule()),
                _ => (panel(), rule()),
            };
            ui.painter().rect(r, 8.0, fill, Stroke::new(1.0f32, edge), egui::StrokeKind::Inside);
            if let Some(p) = &pictures[i] {
                let most = Vec2::new(width - 32.0, PICTURE);
                let size = p.size_vec2() * (most / p.size_vec2()).min_elem();
                let place = egui::Rect::from_center_size(egui::pos2(r.center().x, r.top() + 14.0 + PICTURE / 2.0), size);
                ui.painter().image(p.id(), place, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            let y = r.top() + PICTURE + 36.0;
            let dot = egui::pos2(r.left() + 23.0, y);
            ui.painter().circle_stroke(dot, 6.5, Stroke::new(1.4f32, if chosen { orange() } else { fg3() }));
            if chosen {
                ui.painter().circle_filled(dot, 3.5, orange());
            }
            ui.painter().text(egui::pos2(r.left() + 38.0, y), egui::Align2::LEFT_CENTER, t(lang, name), semibold(15.0), fg());
            ui.painter().galley(egui::pos2(r.left() + 16.0, y + 15.0), about(ui, text), fg2());
            if resp.clicked() {
                view.simple = simple;
            }
        }
        ui.add_space(8.0);
        text(ui, t(lang, "setup_mode_later"), 12.0, fg3());
        ui.add_space(8.0);
        match buttons(ui, Some(t(lang, "setup_back")), Some((t(lang, "setup_next"), true)), 150.0) {
            (true, _) => Some(Action::Page(Page::Model)),
            (_, true) => Some(Action::Page(Page::Shortcuts)),
            _ => None,
        }
    }

    fn setup_shortcuts(&self, ui: &mut egui::Ui, view: &mut SetupView, snap: &Snapshot) -> Option<Action> {
        let lang = self.lang;
        text(ui, t(lang, "setup_4"), 12.0, fg3());
        ui.add_space(8.0);
        card(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            section(ui, t(lang, "sec_shortcuts"));
            for ((_, key), on) in SHORTCUTS.iter().zip(&mut view.shortcuts).filter(|((place, _), _)| platform::offers(*place)) {
                ui.checkbox(on, RichText::new(t(lang, key)).size(13.5).color(fg()));
                ui.horizontal_top(|ui| {
                    ui.add_space(22.0);
                    ui.vertical(|ui| text(ui, t(lang, &format!("{key}_hint")), 12.0, fg3()));
                });
                ui.add_space(8.0);
            }
        });
        ui.add_space(12.0);
        if snap.phase.active() {
            text(ui, t(lang, "setup_stop_first"), 12.0, orange());
        }
        let go = match view.total {
            0 => t(lang, "setup_go_local").to_string(),
            n => format!("{} ({})", t(lang, "setup_go"), size_label(lang, n)),
        };
        match buttons(ui, Some(t(lang, "setup_back")), Some((&go, !snap.phase.active())), 250.0) {
            (true, _) => Some(Action::Page(Page::Mode)),
            (_, true) => Some(Action::Go),
            _ => None,
        }
    }

    /// The mode and the shortcuts, as they were chosen.
    fn setup_looks(&mut self, view: &SetupView) {
        self.cfg.ui.simple = view.simple;
        for ((place, _), on) in SHORTCUTS.iter().zip(view.shortcuts) {
            if platform::has_shortcut(*place) != on {
                if let Err(e) = platform::set_shortcut(*place, on) {
                    self.save_error = Some(format!("{}: {e}", self.t("short_failed")));
                }
            }
        }
    }

    fn setup_model_row(&self, ui: &mut egui::Ui, c: &Candidate, chosen: bool, best: bool) -> Option<Action> {
        let lang = self.lang;
        let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
        let p = ui.painter_at(r);
        let area = r.shrink2(Vec2::new(0.0, 3.0));
        let (fill, line) = match (chosen, resp.hovered()) {
            (true, _) => (alpha(orange(), 10), orange()),
            (_, true) => (alpha(raised(), 110), rule()),
            _ => (panel(), rule()),
        };
        p.rect_filled(area, 7.0, fill);
        p.rect_stroke(area, 7.0, Stroke::new(1.0f32, line), egui::StrokeKind::Inside);
        let dot = egui::pos2(r.left() + 20.0, r.center().y);
        p.circle_stroke(dot, 6.5, Stroke::new(1.4f32, if chosen { orange() } else { fg3() }));
        if chosen {
            p.circle_filled(dot, 3.5, orange());
        }
        let (x, right) = (r.left() + 40.0, r.right() - 14.0);
        let (line1, line2) = (r.center().y - 9.0, r.center().y + 9.0);
        let name = p.text(egui::pos2(x, line1), egui::Align2::LEFT_CENTER, c.model.name(), semibold(13.5), fg());
        let tag = if best { Some(("setup_best", orange())) } else { c.model.community.then_some(("models_community", fg2())) };
        if let Some((key, col)) = tag {
            let word = p.layout_no_wrap(t(lang, key).to_string(), egui::FontId::proportional(11.0), col);
            let pill = egui::Rect::from_min_size(egui::pos2(name.right() + 10.0, line1 - 8.5), word.size() + Vec2::new(14.0, 3.0));
            p.rect_stroke(pill, 8.0, Stroke::new(1.0f32, alpha(col, 140)), egui::StrokeKind::Inside);
            p.galley(pill.center() - word.size() / 2.0, word, col);
        }
        let (kind, params) = type_labels(lang, &c.model);
        let about = [format!("{kind} {params}").trim().to_string(), fit_reason(lang, &c.usage)];
        let about: Vec<String> = about.into_iter().filter(|s| !s.is_empty()).collect();
        p.text(egui::pos2(x, line2), egui::Align2::LEFT_CENTER, about.join("  ·  "), egui::FontId::proportional(11.5), if chosen { fg2() } else { fg3() });
        let have = match c.local {
            Local::Ready => Some("setup_have_it"),
            Local::Partial(_) => Some("setup_half"),
            _ => None,
        };
        let y = if have.is_some() { line1 } else { r.center().y };
        p.text(egui::pos2(right, y), egui::Align2::RIGHT_CENTER, size_label(lang, c.model.size), egui::FontId::proportional(13.0), fg2());
        if let Some(key) = have {
            p.text(egui::pos2(right, line2), egui::Align2::RIGHT_CENTER, t(lang, key), egui::FontId::proportional(11.5), good());
        }
        resp.on_hover_cursor(CursorIcon::PointingHand).clicked().then(|| Action::Choose(c.model.file.clone()))
    }

    // -------------------------------------------------------------------------------------------- the installation

    fn setup_lines(&self, run: &Run, snap: &Snapshot) -> Vec<Line> {
        let lang = self.lang;
        let active = self.versions.active();
        let now = match (run.step, active.as_ref().map(|a| &a.stage)) {
            (Step::Basalt, None | Some(Stage::Basalt(_) | Stage::Unpack)) => 0,
            (Step::Basalt, _) => 1,
            (Step::Model, _) => 2,
            (Step::Settings, _) => 3,
            (Step::Start, _) => 4,
            (Step::Done, _) => 5,
        };
        let model = run.file.trim_end_matches(".basalt");
        let names = ["Basalt", t(lang, "setup_python"), model, t(lang, "setup_settings"), t(lang, "setup_start")];
        let line = |(i, name): (usize, &str)| {
            let mark = match &run.status {
                _ if i < now => Mark::Done,
                _ if i > now => Mark::Pending,
                Status::Going => Mark::Going,
                Status::Stopped => Mark::Pending,
                Status::Failed(_) => Mark::Bad,
            };
            let waiting = || (t(lang, "checking").to_string(), None);
            let (about, fraction) = match (&run.status, mark, i) {
                (Status::Failed(e), Mark::Bad, _) => (e.clone(), None),
                (_, Mark::Going, 0 | 1) => active.as_ref().map_or_else(waiting, |a| {
                    // each one, its part of the whole (see Active::fraction)
                    let f = if i == 0 { a.fraction() / 0.4 } else { (a.fraction() - 0.45) / 0.55 };
                    (stage_label(lang, a), Some(f))
                }),
                (_, Mark::Going, 2) => self.catalog.active().map_or_else(waiting, |a| (step_label(lang, &a), Some(a.fraction()))),
                (_, Mark::Going, 3) => waiting(),
                (_, Mark::Going, _) => {
                    let percent = snap.health.percent;
                    // (the line can still be of the start before)
                    let line = snap.log_line.as_deref().filter(|_| snap.phase == Phase::Starting);
                    let doing = line.and_then(|l| launcher::loading_step(l, percent, lang));
                    (doing.unwrap_or_else(|| format!("{}…", t(lang, "starting"))), Some(percent.unwrap_or(0.0) as f32 / 100.0))
                }
                (_, Mark::Done, 3) => {
                    let value = |key: &str| self.cfg.option(key).map(|o| self.value_label(o, &o.value)).unwrap_or_default();
                    let parts = [("results_context", value("context")), ("setup_kv", value("kv")), ("setup_port", self.cfg.port().to_string())];
                    (parts.map(|(key, v)| format!("{} {v}", t(lang, key))).join("  ·  "), None)
                }
                _ => (String::new(), None),
            };
            Line { name: name.to_string(), mark, about, fraction }
        };
        names.into_iter().enumerate().map(line).collect()
    }

    fn setup_install(&self, ui: &mut egui::Ui, asking: Option<u64>, snap: &Snapshot) -> Option<Action> {
        let lang = self.lang;
        let run = self.setup_run.as_ref()?;
        let done = run.step == Step::Done;
        let (about, col) = match &run.status {
            _ if run.undoing => ("setup_undoing", fg2()),
            _ if done => ("setup_done", good()),
            Status::Going => ("setup_going", fg3()),
            Status::Stopped => ("setup_stopped", fg2()),
            Status::Failed(_) => ("setup_failed", error_color()),
        };
        let mut action = None;
        text(ui, t(lang, about), 12.0, col);
        ui.add_space(8.0);
        card(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for line in self.setup_lines(run, snap) {
                ui.horizontal_top(|ui| {
                    mark(ui, line.mark);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(RichText::new(line.name).font(semibold(13.5)).color(if line.mark == Mark::Pending { fg2() } else { fg() }));
                        if line.mark == Mark::Bad {
                            text(ui, line.about, 12.0, error_color());
                            // the reason is usually some lines before the last one
                            let log = snap.log_path.as_ref().filter(|_| run.step == Step::Start);
                            if log.is_some() && ui.link(RichText::new(t(lang, "view_log")).size(12.0)).clicked() {
                                action = log.map(|p| Action::Open(p.to_string_lossy().to_string()));
                            }
                        } else {
                            // always as tall, so that the window does not jump from one step to the next
                            let about = if line.about.is_empty() { " ".to_string() } else { line.about };
                            let col = if line.mark == Mark::Going { fg2() } else { fg3() };
                            ui.add(egui::Label::new(RichText::new(about).size(12.0).color(col)).truncate());
                        }
                        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 3.0), Sense::hover());
                        ui.add_space(3.0);
                        if let Some(f) = line.fraction {
                            ui.painter().rect_filled(r, 1.5, raised());
                            let part = egui::Rect::from_min_size(r.min, Vec2::new(r.width() * f.clamp(0.0, 1.0), r.height()));
                            ui.painter().rect_filled(part, 1.5, orange());
                        }
                    });
                });
            }
        });
        ui.add_space(12.0);
        if action.is_some() {
            return action;
        }
        if done {
            let (test, chat) = buttons(ui, Some(t(lang, "setup_test")), Some((t(lang, "set_chat_start"), true)), 190.0);
            return if test { Some(Action::Test) } else { chat.then_some(Action::Chat) };
        }
        const W: f32 = 150.0;
        if run.undoing {
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
            return None;
        }
        if let Some(freed) = asking {
            let key = if self.cfg.setup.new_basalt { "setup_undo_all" } else { "setup_undo_model" };
            text(ui, t(lang, key).replace("{}", &size_label(lang, freed)), 12.5, error_color());
            ui.add_space(6.0);
            // the one that deletes is not where the one that asked was: a double click does nothing
            return match plain_buttons(ui, &[t(lang, "models_keep")], (t(lang, "setup_undo_yes"), true, true), W) {
                Some(0) => Some(Action::Keep),
                other => other.map(|_| Action::Undo),
            };
        }
        let cancel = t(lang, "setup_undo");
        if run.going() {
            return match plain_buttons(ui, &[cancel], (t(lang, "models_pause"), false, true), W) {
                Some(0) => Some(Action::Ask),
                other => other.map(|_| Action::Pause),
            };
        }
        let again = t(lang, if run.status == Status::Stopped { "setup_resume" } else { "models_retry" });
        match plain_buttons(ui, &[cancel, t(lang, "setup_back")], (again, true, !snap.phase.active()), W) {
            Some(0) => Some(Action::Ask),
            Some(1) => Some(Action::Page(Page::Computer)),
            other => other.map(|_| Action::Again),
        }
    }

    /// Returns whether the window closes.
    fn setup_action(&mut self, action: Action, view: &mut SetupView, snap: &Snapshot) -> bool {
        match action {
            Action::Folder => {
                let start = view.home.ancestors().find(|d| d.is_dir()).map(PathBuf::from).unwrap_or_default();
                if let Some(d) = rfd::FileDialog::new().set_directory(start).pick_folder() {
                    (view.home, view.folder_error, view.list) = (d, None, None);
                    self.look_around(view);
                }
            }
            Action::Have => {
                (self.view_settings, self.tab, self.edit) = (true, SettingsTab::Install, None);
                return true;
            }
            Action::Page(Page::Model) => match setup::try_folder(&view.home) {
                Ok(()) => (view.page, view.folder_error, view.list) = (Page::Model, None, None),
                Err(e) => view.folder_error = Some(e),
            },
            Action::Page(page) => {
                if view.page == Page::Install {
                    // another folder or another model; what is downloaded stays
                    self.setup_run = None;
                    self.look_around(view);
                }
                view.page = page;
            }
            Action::Open(url) => {
                platform::open(&url);
            }
            Action::Choose(file) => view.chosen = Some(file),
            Action::Refresh => {
                self.catalog.refresh();
                self.versions.check(false);
                view.list = None;
            }
            Action::Go => {
                let file = view.chosen.clone().unwrap_or_default();
                // so that it can go on another day
                let list = view.list.as_ref().map(|l| l.models.as_slice()).unwrap_or_default();
                let local = list.iter().find(|c| c.model.file == file).map_or(Local::Missing, |c| c.local);
                self.setup_looks(view);
                self.cfg.setup = setup::begin(&self.cfg, &view.home, &file, local);
                self.save();
                self.setup_run = Some(self.new_run(view.home.clone(), file, Status::Going));
                view.page = Page::Install;
            }
            Action::Again => {
                let again = self.setup_run.as_ref().map(|r| self.new_run(r.home.clone(), r.file.clone(), Status::Going));
                self.setup_run = again;
            }
            Action::Pause => self.pause_setup(),
            Action::Ask => view.asking = Some(setup::downloaded(&self.cfg)),
            Action::Keep => view.asking = None,
            Action::Undo => {
                view.asking = None;
                if self.setup_run.as_ref().is_some_and(Run::going) {
                    self.pause_setup();
                }
                if let Some(run) = &mut self.setup_run {
                    (run.undoing, run.status) = (true, Status::Stopped);
                }
            }
            Action::Chat => {
                self.open_chat(&self.ctx.clone(), snap);
                return true;
            }
            Action::Test => {
                // it starts Basalt by itself, several times
                if snap.phase.active() {
                    self.ctrl.send(Cmd::Stop);
                }
                self.then_start = false;
                self.ctrl.send(Cmd::Test);
                return true;
            }
        }
        false
    }

    fn pause_setup(&mut self) {
        let Some(run) = &mut self.setup_run else { return };
        match run.step {
            Step::Basalt if run.launched => self.versions.cancel(),
            Step::Model if run.launched => self.catalog.cancel(),
            Step::Start => self.ctrl.send(Cmd::Stop),
            _ => run.status = Status::Stopped, // it was only waiting
        }
    }

    /// The installation was cancelled: once nothing of it is running, deletes what it downloaded, in the background.
    fn undo_setup(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let Some(run) = &mut self.setup_run else { return };
        let Some(undone) = &run.undone else {
            if self.versions.active().is_some() || self.catalog.active().is_some() {
                return; // each of them tells when it ends
            }
            if snap.phase.active() || (run.step == Step::Start && snap.starts == run.starts) {
                return; // Basalt is stopping, or was about to start
            }
            let (result, cfg, ctx) = (Undone::default(), self.cfg.clone(), ctx.clone());
            run.undone = Some(result.clone());
            std::thread::spawn(move || {
                let end = setup::undo(&cfg);
                if let Ok(mut r) = result.lock() {
                    *r = Some(end);
                }
                ctx.request_repaint();
            });
            return;
        };
        let Some(end) = undone.lock().ok().and_then(|mut r| r.take()) else { return };
        match end {
            Ok(c) => {
                // (the windows can have saved something of their own meanwhile)
                let ui = self.cfg.ui.clone();
                self.cfg = Config { ui, ..c };
                let _ = self.versions.take_done();
                (self.setup_run, self.edit, self.installed, self.results) = (None, None, None, None);
                self.save();
                self.ctrl.send(Cmd::Probe);
                self.catalog.refresh();
                if let Some(mut view) = self.setup_view.take() {
                    (view.page, view.list, view.chosen) = (Page::Computer, None, None);
                    self.look_around(&view);
                    self.setup_view = Some(view);
                }
            }
            Err(e) => {
                (run.undoing, run.undone) = (false, None);
                run.status = Status::Failed(format!("{}: {}", t(self.lang, "models_delete_failed"), crate::i18n::reason(self.lang, &e)));
            }
        }
        ctx.request_repaint();
    }

    /// Goes on with the installation, if there is one: each step begins when the one before has ended.
    pub(super) fn advance_setup(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        if !self.setup_snapshot && self.setup_run.as_ref().is_some_and(|r| r.undoing) {
            return self.undo_setup(ctx, snap);
        }
        if self.setup_snapshot || self.setup_run.as_ref().is_none_or(|r| !r.going()) {
            return;
        }
        let Some(mut run) = self.setup_run.take() else { return };
        let before = run.step;
        let result = match run.step {
            Step::Basalt => self.setup_get_basalt(&mut run),
            Step::Model => self.setup_get_model(&mut run),
            Step::Settings => self.setup_settings(&mut run, snap),
            Step::Start | Step::Done => self.setup_wait(&mut run, snap),
        };
        if let Err(status) = &result {
            run.status = status.clone();
        }
        if result.is_err() || before != run.step {
            ctx.request_repaint();
        }
        self.setup_run = Some(run);
    }

    fn setup_get_basalt(&mut self, run: &mut Run) -> Result<(), Status> {
        let lang = self.lang;
        if self.versions.active().is_some() {
            run.launched = true; // (it can come from the window of the versions)
            return Ok(());
        }
        let cfg = setup::at(&self.cfg, &run.home);
        let state = self.versions.state();
        if run.launched {
            return match (self.versions.take_done(), state.failed) {
                (Some(dir), _) => self.setup_use_basalt(run, &cfg, &dir),
                (_, Some((_, f))) => Err(Status::Failed(failure_label(lang, &f))),
                _ => Err(Status::Stopped),
            };
        }
        let here = versions::installed(&cfg, &[], false);
        let current = here.iter().find(|i| i.ready && i.dir == Path::new(cfg.basalt_dir.trim()));
        if let Some(i) = current.or_else(|| here.iter().find(|i| i.ready)) {
            return self.setup_use_basalt(run, &cfg, &i.dir);
        }
        let target = match (here.first(), state.releases.first()) {
            (Some(i), _) => Target::Folder(i.version, i.dir.clone()),
            (_, Some(r)) => Target::Release(r.clone()),
            _ if state.checking => return Ok(()),
            _ if run.asked => return Err(Status::Failed(format!("{}: {}", t(lang, "setup_no_network"), crate::i18n::reason(lang, &state.error.unwrap_or_default())))),
            _ => {
                run.asked = true;
                self.versions.check(false);
                return Ok(());
            }
        };
        self.versions.install(&cfg, &target);
        run.launched = true;
        Ok(())
    }

    /// `at`: the configuration seen from the folder of the installation.
    fn setup_use_basalt(&mut self, run: &mut Run, at: &Config, dir: &Path) -> Result<(), Status> {
        let none = || Status::Failed(t(self.lang, "ver_not_ready").into());
        let runtime = Env::of(at).runtime(at, dir).ok_or_else(none)?;
        if self.cfg.basalt_dir != dir.to_string_lossy() {
            self.cfg.models_dir = at.models_dir.clone();
            self.cfg.use_install(dir, &runtime);
            // from now on, whatever answers in its port would pass for it
            self.cfg.set("port", setup::free_port(&self.cfg).to_string());
            self.edit = None;
            self.save();
        }
        run.next(Step::Model);
        Ok(())
    }

    fn setup_get_model(&mut self, run: &mut Run) -> Result<(), Status> {
        let lang = self.lang;
        // one that was in use elsewhere is not the place for the new one
        let dir = setup::at(&self.cfg, &run.home).models_dir();
        let state = self.catalog.state();
        if let Some(a) = &state.active {
            run.launched |= a.file == run.file;
            return Ok(()); // one at a time
        }
        let Some(m) = state.models.iter().find(|m| m.file == run.file) else {
            if state.loading {
                return Ok(());
            }
            if dir.join(&run.file).is_file() {
                run.next(Step::Settings); // without the list there is nothing to compare it with
            } else if run.asked {
                return Err(Status::Failed(format!("{}: {}", t(lang, "models_error"), crate::i18n::reason(lang, &state.error.unwrap_or_default()))));
            } else {
                run.asked = true;
                self.catalog.refresh();
            }
            return Ok(());
        };
        if m.local(&dir) == Local::Ready {
            run.next(Step::Settings);
            return Ok(());
        }
        if !run.launched {
            run.launched = true;
            self.catalog.download(m, &dir);
            return Ok(());
        }
        Err(match state.failed.filter(|f| f.0 == run.file).map(|f| f.1) {
            Some(catalog::Failure::NoSpace(n)) => Status::Failed(t(lang, "models_no_space").replace("{}", &size_label(lang, n))),
            Some(catalog::Failure::Other(e) | catalog::Failure::Delete(e)) => Status::Failed(format!("{}: {}", t(lang, "models_failed"), crate::i18n::reason(lang, &e))),
            None => Status::Stopped,
        })
    }

    fn setup_settings(&mut self, run: &mut Run, snap: &Snapshot) -> Result<(), Status> {
        if snap.phase.active() {
            return Err(Status::Failed(t(self.lang, "setup_stop_first").into()));
        }
        if snap.hw.is_none() || !snap.memory_ready || snap.probing {
            return Ok(()); // what they are calculated with is on its way
        }
        let path = setup::at(&self.cfg, &run.home).models_dir().join(&run.file);
        if run.fresh {
            let pack = crate::memory::read_pack(&path);
            self.cfg = setup::settings_for(&self.cfg, &path, pack.as_ref(), snap);
        } else {
            self.cfg.use_model(&path.to_string_lossy());
        }
        let port = setup::free_port(&self.cfg);
        self.cfg.set("port", port.to_string());
        (self.edit, self.installed, self.results) = (None, None, None);
        self.cfg.started.insert(run.file.clone()); // (the test is offered when it ends)
        self.save();
        self.ctrl.send(Cmd::Probe);
        self.ctrl.send(Cmd::Start);
        run.starts = snap.starts;
        run.next(Step::Start);
        Ok(())
    }

    fn setup_wait(&mut self, run: &mut Run, snap: &Snapshot) -> Result<(), Status> {
        if snap.starts == run.starts {
            return Ok(()); // it has not begun
        }
        match snap.phase {
            Phase::Running | Phase::Idle => {
                run.next(Step::Done);
                // Setup offers its own test on the last page.
                if let Some(release) = snap.probed_release(&self.cfg) {
                    self.cfg.test_skips.entry(run.file.clone()).or_default().insert(release);
                }
                self.cfg.setup = config::SetupCfg { folder: std::mem::take(&mut self.cfg.setup.folder), ..Default::default() };
                self.save();
                Ok(())
            }
            Phase::Error => Err(Status::Failed(snap.message.as_ref().map(|m| m.1.clone()).unwrap_or_default())),
            Phase::Stopped => Err(Status::Stopped),
            _ => Ok(()),
        }
    }

    /// The main button while there is nothing to start. Returns whether it was drawn.
    pub(super) fn setup_button(&mut self, ui: &mut egui::Ui, snap: &Snapshot, height: f32) -> bool {
        let going = self.setup_run.as_ref().filter(|r| r.going() && r.step < Step::Start);
        let clicked = if let Some(run) = going {
            // most of it is the model
            let f = match run.step {
                Step::Basalt => 0.1 * self.versions.active().map_or(0.0, |a| a.fraction()),
                Step::Model => 0.1 + 0.8 * self.catalog.active().map_or(0.0, |a| a.have()),
                _ => 0.9,
            };
            let text = format!("{}: {:.0} %", self.t("ver_installing"), f * 100.0);
            progress_button(ui, &text, f, height).on_hover_text(self.t("setup_see")).clicked()
        } else if self.needs_setup(snap) {
            let key = if self.cfg.setup.model.is_empty() { "setup_title" } else { "setup_go_on" };
            tall_button(ui, self.t(key), true, !self.quitting, height).clicked()
        } else {
            return false;
        };
        if clicked {
            self.open_setup();
        }
        true
    }
}
