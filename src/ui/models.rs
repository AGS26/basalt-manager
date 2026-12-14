//! Window with the models to download: what each one takes, whether it fits in this computer, and the download. Part of
//! app.rs (it uses its state).

use super::*;
use crate::catalog::{self, Active, Failure, Fit, Local, Model};
use crate::download::Step;
use crate::memory::Usage;

const WIDTH: f32 = 880.0;
const ROW_H: f32 = 46.0;
/// Rows shown at once; with more (the ones that do not fit, too) the list scrolls.
const ROWS: f32 = 9.0;
/// Columns, from the right: button, bin, size, fit and type.
const BUTTON_W: f32 = 112.0;
const BIN: f32 = BUTTON_W + 22.0;
const SIZE_RIGHT: f32 = BIN + 26.0;
const FIT_LEFT: f32 = SIZE_RIGHT + 150.0;
const TYPE_LEFT: f32 = FIT_LEFT + 150.0;
/// The two answers to a question, in the place of the last columns.
const ANSWER_W: f32 = 95.0;
/// Wide, so that the explanation fits in the window even when the list is short.
const HELP_W: f32 = 700.0;

pub(super) struct ModelsView {
    window: OwnWindow,
    /// Also the ones that do not fit.
    all: bool,
    disk: Disk,
    asking: Option<Ask>,
}

impl ModelsView {
    fn new() -> Self {
        ModelsView { window: OwnWindow::new(WIDTH, 440.0), all: false, disk: Disk::default(), asking: None }
    }
}

/// A question about a model, on its row.
#[derive(Clone)]
struct Ask {
    file: String,
    what: Question,
    at: Instant,
}

#[derive(Clone, Copy, PartialEq)]
enum Question {
    Delete,
    /// Use it, with Basalt running another one.
    Switch,
}

/// The answers are not taken at once: the second click of a double one would fall on them.
const ANSWER_AFTER: Duration = Duration::from_millis(400);

/// What the folder has, looked at once in a while and not on every frame.
#[derive(Default)]
struct Disk {
    at: Option<Instant>,
    dir: PathBuf,
    free: Option<u64>,
    local: std::collections::HashMap<String, Local>,
    /// Models that are not in the list.
    others: Vec<Model>,
}

impl Disk {
    fn refresh(&mut self, dir: &std::path::Path, models: &[Model]) {
        let recent = self.at.is_some_and(|t| t.elapsed() < Duration::from_secs(1));
        if recent && self.dir == dir && self.local.len() == models.len() + self.others.len() {
            return;
        }
        let others = catalog::only_here(dir, models, &self.others);
        *self = Disk {
            at: Some(Instant::now()),
            dir: dir.to_path_buf(),
            free: catalog::disk_free(dir),
            local: models.iter().chain(&others).map(|m| (m.file.clone(), m.local(dir))).collect(),
            others,
        };
    }
}

struct Row {
    model: Model,
    usage: Option<Usage>,
    fit: Fit,
    local: Local,
    selected: bool,
    asking: Option<Ask>,
}

enum Action {
    Download(Model),
    Ask(Model, Question),
    Keep,
    Delete(Model),
    Pause,
    Use(Model),
    Page(String),
    Folder,
    Refresh,
}

pub(super) fn decimal(lang: Lang, x: f64) -> String {
    let s = format!("{x:.1}");
    if lang == Lang::Es { s.replace('.', ",") } else { s }
}

/// "34,4 GB", as Hugging Face and the disk makers count them.
fn size_label(lang: Lang, bytes: u64) -> String {
    format!("{} GB", decimal(lang, bytes as f64 / 1e9))
}

/// "13,2 de 26,5 GB  ·  50 %"
fn amount_label(lang: Lang, done: u64, size: u64) -> String {
    let of = t(lang, "models_of").replace("{a}", &decimal(lang, done as f64 / 1e9)).replace("{b}", &size_label(lang, size));
    format!("{of}  ·  {:.0} %", done as f64 * 100.0 / size.max(1) as f64)
}

/// "MoE" and "3B activos de 35B"; a dense one, "Denso" and "27B parámetros".
pub(super) fn type_labels(lang: Lang, m: &Model) -> (&'static str, String) {
    let params = crate::family::params(&m.file);
    let dense = m.pack.as_ref().map(|p| p.experts <= 0.0).or(params.map(|p| p.dense()));
    let billions = |x: f64| {
        let s = if x >= 10.0 || x.fract() < 0.05 { format!("{x:.0}B") } else { format!("{x:.1}B") };
        if lang == Lang::Es { s.replace('.', ",") } else { s }
    };
    let name = dense.map_or("", |d| t(lang, if d { "models_dense" } else { "models_moe" }));
    let detail = params.map(|p| {
        // without its own figure, the one of a mixture of experts is only the total
        let key = if dense == Some(true) || p.dense() { "models_total" } else { "models_active" };
        t(lang, key).replace("{a}", &billions(p.active)).replace("{b}", &billions(p.total))
    });
    (name, detail.unwrap_or_default())
}

/// Seconds as "40 s", "12 min" or "2 h 5 min".
pub(super) fn duration_label(s: u64) -> String {
    match s {
        0..=59 => format!("{s} s"),
        60..=3599 => format!("{} min", s.div_ceil(60)),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

fn fit_label(lang: Lang, fit: Fit, loading: bool) -> (&'static str, Color32) {
    match fit {
        Fit::Fits => (t(lang, "models_fits"), good()),
        Fit::Tight => (t(lang, "models_tight"), orange()),
        Fit::No => (t(lang, "models_no"), fg3()),
        Fit::Unknown => (if loading { "…" } else { "—" }, fg3()),
    }
}

/// Why it fits or not, in a few words.
pub(super) fn fit_reason(lang: Lang, u: &Usage) -> String {
    let fill = |key: &str, x: String| t(lang, key).replace("{}", &x);
    // the download is much bigger than what is loaded: without saying it, "all of it in the GPU" looks wrong
    let and_table = |key: &str| match size_label(lang, (u.table_ssd * (1u64 << 30) as f64) as u64) {
        size if u.table_ssd >= 0.5 => format!("{}{}", t(lang, key), fill("models_why_table", size)),
        _ => t(lang, key).to_string(),
    };
    if let Some(x) = u.missing {
        fill("models_why_vram", decimal(lang, x))
    } else if let Some(x) = u.missing_ram {
        fill("models_why_no_ram", decimal(lang, x))
    } else if u.experts_ssd >= 0.5 {
        fill("models_why_ssd", decimal(lang, u.experts_ssd))
    } else if let Some(n) = u.context_fits {
        fill("models_why_context", (n / 1024).to_string())
    } else if u.experts_ssd > 0.0 || u.tight || u.ram_short {
        t(lang, "models_why_tight").into()
    } else if u.ram.experts >= 0.5 {
        and_table("models_why_ram")
    } else {
        and_table(if u.table_ssd >= 0.5 { "models_why_gpu_rest" } else { "models_why_gpu" })
    }
}

pub(super) fn step_label(lang: Lang, a: &Active) -> String {
    match a.step {
        Step::Checking(..) => format!("{} {:.0} %", t(lang, "models_checking"), a.fraction() * 100.0),
        Step::Connecting(0) => t(lang, "connecting").to_string(),
        Step::Connecting(done) => format!("{}  ·  {}", amount_label(lang, done, a.size), t(lang, "connecting")),
        Step::Downloading(done) => {
            let mut parts = vec![amount_label(lang, done, a.size)];
            if a.speed > 0.0 {
                parts.push(format!("{:.0} MB/s", a.speed / 1e6));
            }
            parts.extend(a.left().map(duration_label));
            parts.join("  ·  ")
        }
    }
}

impl BasaltApp {
    pub(super) fn open_models(&mut self) {
        if self.models.is_none() {
            self.models = Some(ModelsView::new());
        }
        self.catalog.refresh();
    }

    /// Own window, like the one of the test results. A download goes on when it is closed.
    pub(super) fn models_window(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let Some(mut view) = self.models.take() else { return };
        let mut window = std::mem::replace(&mut view.window, OwnWindow::new(WIDTH, 0.0));
        let mut closed = false;
        let asked = window.show(ctx, "models", t(self.lang, "models_title"), |ui| closed = self.models_content(ui, &mut view, snap));
        view.window = window;
        if closed || asked {
            ctx.request_repaint();
        } else {
            self.models = Some(view);
        }
    }

    /// `--models --snapshot`: the same content in the main window (`--all`: also the ones that do not fit).
    pub(super) fn models_in_main(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let Some(mut view) = self.models.take() else { return };
        view.all = std::env::args().any(|a| a == "--all");
        let frame = egui::Frame::default().fill(bg()).inner_margin(WINDOW_MARGIN);
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| self.models_content(ui, &mut view, snap));
        self.models = Some(view);
    }

    /// Returns whether it was closed.
    fn models_content(&mut self, ui: &mut egui::Ui, view: &mut ModelsView, snap: &Snapshot) -> bool {
        let lang = self.lang;
        let state = self.catalog.state();
        let dir = self.cfg.models_dir();
        view.disk.refresh(&dir, &state.models);
        let mut action = None;

        let closed = ui
            .horizontal(|ui| {
                ui.label(RichText::new(t(lang, "models_title")).font(semibold(18.0)).color(fg()));
                help_button(ui, "models", t(lang, "models_title"), t(lang, "models_help"), HELP_W);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| window_button(ui, WinButton::Close).clicked()).inner
            })
            .inner;
        let (about, col) = if self.cfg.model.trim().is_empty() {
            (t(lang, "models_none_selected").to_string(), orange())
        } else {
            (self.computer(snap), fg3())
        };
        ui.label(RichText::new(about).size(12.0).color(col));
        ui.add_space(8.0);

        let mut rows: Vec<Row> = state
            .models
            .iter()
            .chain(&view.disk.others)
            .map(|m| {
                let usage = catalog::usage(&self.cfg, m, snap);
                Row {
                    fit: usage.as_ref().map_or(Fit::Unknown, catalog::fit),
                    usage,
                    local: view.disk.local.get(&m.file).copied().unwrap_or(Local::Missing),
                    selected: catalog::selected(&self.cfg, m),
                    asking: view.asking.clone().filter(|a| a.file == m.file),
                    model: m.clone(),
                }
            })
            .collect();
        // the ones that fit first; what is already here is always shown
        rows.sort_by_key(|r| r.fit);
        let mine = |r: &Row| r.selected || r.local != Local::Missing || state.active.as_ref().is_some_and(|a| a.file == r.model.file);
        let too_big = rows.iter().filter(|r| r.fit == Fit::No && !mine(r)).count();
        if !view.all {
            rows.retain(|r| r.fit != Fit::No || mine(r));
        }

        // the one that takes the place of the selected one if it is deleted: the first that is here
        let next = rows.iter().find(|r| r.local == Local::Ready && !r.selected).map(|r| r.model.clone());

        if rows.is_empty() {
            let (text, col) = match &state.error {
                _ if state.loading => (t(lang, "models_loading").to_string(), fg2()),
                Some(e) => (format!("{}: {}", t(lang, "models_error"), crate::i18n::reason(lang, e)), error_color()),
                None => (t(lang, "models_none").to_string(), fg2()),
            };
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(text).size(13.0).color(col)));
            ui.add_space(20.0);
        } else {
            let height = (rows.len() as f32).min(ROWS) * ROW_H;
            // clear of the scroll bar, when there is one
            let margin = if rows.len() as f32 > ROWS { 10.0 } else { 0.0 };
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink([false, true]).show(ui, |ui| {
                    ui.set_max_width(ui.available_width() - margin);
                    for (i, row) in rows.iter().enumerate() {
                        action = self.model_row(ui, row, i, &state, next.as_ref(), view.disk.free, snap).or(action.take());
                    }
                });
            });
        }
        ui.add_space(8.0);

        // folder on the left, what is shown on the right
        ui.horizontal(|ui| {
            if small_button(ui, t(lang, "models_folder"), state.active.is_none()).clicked() {
                action = Some(Action::Folder);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if too_big > 0 {
                    let text = format!("{} ({too_big})", t(lang, "models_show_all"));
                    ui.checkbox(&mut view.all, RichText::new(text).size(12.5).color(fg2()));
                }
                if state.error.is_some() && !state.loading && small_button(ui, t(lang, "models_retry"), true).clicked() {
                    action = Some(Action::Refresh);
                }
                let free = view.disk.free.map(|f| format!("  ·  {} {}", size_label(lang, f), t(lang, "models_free")));
                let text = format!("{}{}", dir.display(), free.unwrap_or_default());
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(fg3())).truncate());
                });
            });
        });
        if action.is_some() {
            view.asking = None;
        }
        if let Some(Action::Ask(m, what)) = action {
            view.asking = Some(Ask { file: m.file, what, at: Instant::now() });
        } else if action.is_some() {
            self.model_action(action, next, &dir, snap);
            view.disk.at = None; // looked at again at once
            self.installed = None;
        }
        closed
    }

    /// What the fit is calculated for: "NVIDIA GeForce RTX 5070 · VRAM 7,7 / 8,0 GB · RAM …".
    fn computer(&self, snap: &Snapshot) -> String {
        let lang = self.lang;
        let Some(m) = crate::memory::idle_machine(snap) else {
            return t(lang, if snap.memory_ready { "models_unknown_pc" } else { "mem_loading" }).into();
        };
        let free = |name: &str, free: f64, total: f64| {
            format!("{name}: {} GB {} / {}", decimal(lang, free), t(lang, "models_free"), decimal(lang, total))
        };
        let context = self.cfg.option("context").map(|o| short_tokens(&o.value)).unwrap_or_default();
        let gpu = snap.hw.as_ref().and_then(|h| h.gpu_name.clone());
        let rest = [
            free("VRAM", m.vram_free, m.vram_total),
            free("RAM", m.ram_free, m.ram_total),
            format!("{} {context}", t(lang, "results_context")),
        ];
        gpu.into_iter().chain(rest).collect::<Vec<_>>().join("  ·  ")
    }

    #[allow(clippy::too_many_arguments)]
    fn model_row(
        &self,
        ui: &mut egui::Ui,
        row: &Row,
        i: usize,
        state: &catalog::State,
        next: Option<&Model>,
        free: Option<u64>,
        snap: &Snapshot,
    ) -> Option<Action> {
        let lang = self.lang;
        let m = &row.model;
        let mut action = None;
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::hover());
        let p = ui.painter_at(r);
        if i > 0 {
            p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0f32, alpha(rule(), 160)));
        }
        let (line1, line2) = (r.top() + 15.0, r.top() + 32.0);
        let active = state.active.as_ref().filter(|a| a.file == m.file);

        // name: opens its page
        let name = p.layout_no_wrap(m.name().to_string(), semibold(13.5), fg());
        let at = egui::Rect::from_min_size(egui::pos2(r.left(), line1 - name.size().y / 2.0), name.size());
        let link = ui.interact(at, ui.id().with(("model-page", &m.file)), Sense::click());
        p.galley(at.min, name, fg());
        if link.hovered() && !m.repo.is_empty() {
            p.line_segment([at.left_bottom(), at.right_bottom()], Stroke::new(1.0f32, fg2()));
        }
        if !m.repo.is_empty() {
            let tip = format!("{}\n{}", t(lang, "models_page"), m.page());
            if link.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                action = Some(Action::Page(m.page()));
            }
        }
        if m.community {
            let tag = p.layout_no_wrap(t(lang, "models_community").to_string(), egui::FontId::proportional(11.0), fg2());
            let pill = egui::Rect::from_min_size(egui::pos2(at.right() + 10.0, line1 - 8.5), tag.size() + Vec2::new(14.0, 3.0));
            p.rect_stroke(pill, 8.0, Stroke::new(1.0f32, fg3()), egui::StrokeKind::Inside);
            p.galley(pill.center() - tag.size() / 2.0, tag, fg2());
        }

        // second line: the download, what went wrong or why it fits
        let (text_x, type_x, fit_x) = (r.left(), r.right() - TYPE_LEFT, r.right() - FIT_LEFT);
        let no_space = |n: u64| t(lang, "models_no_space").replace("{}", &size_label(lang, n));
        let failed = state.failed.as_ref().filter(|f| f.0 == m.file).map(|f| match &f.1 {
            Failure::NoSpace(n) => no_space(*n),
            Failure::Other(e) => format!("{}: {}", t(lang, "models_failed"), crate::i18n::reason(lang, e)),
            Failure::Delete(e) => format!("{}: {e}", t(lang, "models_delete_failed")),
        });
        let short = catalog::space_missing(m.size, row.local, free).filter(|_| row.local != Local::Ready);
        let (text, col) = match (active, failed, row.local, short) {
            (Some(a), ..) => (step_label(lang, a), fg2()),
            _ if row.asking.is_some() => self.question(row, next),
            (_, Some(e), ..) => (e, error_color()),
            (_, _, Local::Partial(n), None) => (format!("{}  ·  {}", amount_label(lang, n, m.size), t(lang, "models_paused")), fg2()),
            (_, _, _, Some(n)) if row.fit != Fit::No => (no_space(n), fg2()),
            (_, _, Local::Different, _) => (t(lang, "models_different").into(), fg2()),
            _ => (row.usage.as_ref().map(|u| fit_reason(lang, u)).unwrap_or_default(), fg3()),
        };
        // a question takes the place of the other columns
        let asking = row.asking.as_ref().filter(|_| active.is_none());
        let end = if asking.is_some() { r.right() - 2.0 * ANSWER_W - 16.0 } else { type_x - 8.0 };
        let left = p.with_clip_rect(egui::Rect::from_min_max(r.min, egui::pos2(end, r.bottom())));
        left.text(egui::pos2(text_x, line2), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(11.5), col);
        if let Some(a) = active {
            let bar = egui::Rect::from_min_max(egui::pos2(text_x, r.bottom() - 4.0), egui::pos2(r.right() - SIZE_RIGHT, r.bottom() - 2.0));
            p.rect_filled(bar, 1.0, raised());
            let done = egui::Rect::from_min_size(bar.min, Vec2::new(bar.width() * a.fraction().clamp(0.0, 1.0), bar.height()));
            p.rect_filled(done, 1.0, if matches!(a.step, Step::Checking(..)) { fg3() } else { orange() });
        }

        // type, fit and size
        let y = r.center().y;
        if let Some(ask) = asking {
            let ready = ask.at.elapsed() > ANSWER_AFTER;
            if !ready {
                ui.ctx().request_repaint_after(ANSWER_AFTER);
            }
            let (no, yes) = match ask.what {
                Question::Delete => ("models_keep", "models_delete"),
                Question::Switch => ("cancel", "models_switch"),
            };
            let mut answer = |right: f32, key: &str, primary: bool| {
                let place = egui::Rect::from_min_max(egui::pos2(right - ANSWER_W, y - 14.0), egui::pos2(right, y + 14.0));
                let mut c = ui.new_child(egui::UiBuilder::new().id_salt((key, &m.file)).max_rect(place));
                row_button(&mut c, t(lang, key), primary, true).clicked() && ready
            };
            if answer(r.right() - ANSWER_W - 6.0, no, false) {
                action = Some(Action::Keep);
            }
            if answer(r.right(), yes, true) {
                action = Some(if ask.what == Question::Delete { Action::Delete(m.clone()) } else { Action::Use(m.clone()) });
            }
            return action;
        }
        let (kind, params) = type_labels(lang, m);
        p.text(egui::pos2(type_x, line1), egui::Align2::LEFT_CENTER, kind, egui::FontId::proportional(13.0), fg());
        p.text(egui::pos2(type_x, line2), egui::Align2::LEFT_CENTER, params, egui::FontId::proportional(11.5), fg3());
        let (word, dot) = fit_label(lang, row.fit, state.loading);
        if row.fit != Fit::Unknown {
            p.circle_filled(egui::pos2(fit_x + 4.0, y), 4.0, dot);
        }
        let word_col = if matches!(row.fit, Fit::Fits | Fit::Tight) { fg() } else { fg3() };
        p.text(egui::pos2(fit_x + 15.0, y), egui::Align2::LEFT_CENTER, word, egui::FontId::proportional(13.0), word_col);
        let size = size_label(lang, m.size);
        p.text(egui::pos2(r.right() - SIZE_RIGHT, y), egui::Align2::RIGHT_CENTER, size, egui::FontId::proportional(13.0), fg2());

        // what can be done with it
        let place = egui::Rect::from_center_size(egui::pos2(r.right() - BUTTON_W / 2.0, y), Vec2::new(BUTTON_W, 28.0));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("model-button", &m.file)).max_rect(place));
        let ui = &mut child;
        let up = matches!(snap.phase, Phase::Running | Phase::Idle);
        let can_change = up || !snap.phase.active();
        if matches!(row.local, Local::Ready | Local::Partial(_)) && active.is_none() {
            let at = egui::Rect::from_center_size(egui::pos2(r.right() - BIN, y), Vec2::splat(26.0));
            // not the one Basalt has open
            let can = !(row.selected && row.local == Local::Ready && snap.phase.active());
            let tip = t(lang, if can { "models_delete_hint" } else { "models_delete_stop" });
            if bin_button(ui, at, &m.file, can).on_hover_text(tip).clicked() && can {
                action = Some(Action::Ask(m.clone(), Question::Delete));
            }
        }
        match row.local {
            _ if active.is_some() => {
                if row_button(ui, t(lang, "models_pause"), false, true).clicked() {
                    action = Some(Action::Pause);
                }
            }
            Local::Ready if row.selected => {
                // in use only while Basalt has it in memory
                let (key, col) = match snap.phase {
                    Phase::Running => ("models_in_use", good()),
                    Phase::Starting => ("starting", good()),
                    _ => ("models_selected", fg2()),
                };
                ui.painter().text(place.center(), egui::Align2::CENTER_CENTER, t(lang, key), semibold(13.0), col);
            }
            Local::Ready => {
                let tip = t(lang, if can_change { "models_use_hint" } else { "models_use_wait" });
                if row_button(ui, t(lang, "models_use"), true, can_change).on_hover_text(tip).clicked() {
                    action = Some(if up { Action::Ask(m.clone(), Question::Switch) } else { Action::Use(m.clone()) });
                }
            }
            _ => {
                let partial = matches!(row.local, Local::Partial(_));
                let busy = state.active.is_some();
                let text = t(lang, if partial { "models_resume" } else { "models_download" });
                let mut resp = row_button(ui, text, false, !busy && short.is_none());
                if busy {
                    resp = resp.on_hover_text(t(lang, "models_one"));
                }
                if resp.clicked() {
                    action = Some(Action::Download(m.clone()));
                }
            }
        }
        action
    }

    /// The text of the question on a row, and its colour.
    fn question(&self, row: &Row, next: Option<&Model>) -> (String, Color32) {
        let lang = self.lang;
        let m = &row.model;
        if row.asking.as_ref().is_some_and(|a| a.what == Question::Switch) {
            return (t(lang, "models_switch_ask").into(), orange());
        }
        let freed = size_label(lang, if let Local::Partial(n) = row.local { n } else { m.size });
        let text = if !row.selected || row.local != Local::Ready {
            t(lang, "models_delete_ask").replace("{}", &freed)
        } else {
            let then = match next {
                Some(n) => t(lang, "models_delete_next").replace("{}", n.name()),
                None => t(lang, "models_delete_last").into(),
            };
            format!("{} {then}", t(lang, "models_delete_ask_selected").replace("{}", &freed))
        };
        (text, error_color())
    }

    /// `next`: the model to select if the selected one is deleted.
    fn model_action(&mut self, action: Option<Action>, next: Option<Model>, dir: &std::path::Path, snap: &Snapshot) {
        match action {
            None | Some(Action::Ask(..) | Action::Keep) => {}
            Some(Action::Download(m)) => self.catalog.download(&m, dir),
            Some(Action::Delete(m)) => {
                let selected = catalog::selected(&self.cfg, &m) && m.local(dir) == Local::Ready;
                if (selected && snap.phase.active()) || !self.catalog.delete(&m, dir) || !selected {
                    return;
                }
                match next {
                    Some(n) => self.switch_model(&dir.join(&n.file).to_string_lossy(), n.pack.as_ref(), snap),
                    None => {
                        // none left; the folder was known by the model that has gone
                        self.cfg.models_dir = dir.to_string_lossy().to_string();
                        self.switch_model("", None, snap);
                    }
                }
            }
            Some(Action::Pause) => self.catalog.cancel(),
            Some(Action::Page(url)) => {
                platform::open(&url);
            }
            Some(Action::Refresh) => self.catalog.refresh(),
            Some(Action::Folder) => {
                if let Some(d) = rfd::FileDialog::new().set_directory(dir).pick_folder() {
                    self.cfg.models_dir = d.to_string_lossy().to_string();
                    self.save();
                }
            }
            Some(Action::Use(m)) => self.change_model(&dir.join(&m.file).to_string_lossy(), m.pack.as_ref(), snap),
        }
    }

    /// Uses another model; if Basalt is running, it starts again with it.
    pub(super) fn change_model(&mut self, path: &str, pack: Option<&crate::memory::Pack>, snap: &Snapshot) {
        let up = matches!(snap.phase, Phase::Running | Phase::Idle);
        if snap.phase.active() && !up {
            return; // starting, stopping or testing
        }
        // the controller does them in order: it stops the old model before it hears of the new one
        if up {
            self.ctrl.send(Cmd::Stop);
        }
        self.switch_model(path, pack, snap);
        if up {
            self.ctrl.send(Cmd::Start);
        }
    }

    /// With no model selected, the first one that finishes downloading is the one.
    pub(super) fn select_downloaded(&mut self, snap: &Snapshot) {
        if let Some(a) = self.catalog.active() {
            self.downloading = Some(self.cfg.models_dir().join(a.file));
        } else if let Some(path) = self.downloading.take() {
            if path.is_file() && self.cfg.model.trim().is_empty() && !snap.phase.active() {
                let pack = crate::memory::read_pack(&path);
                self.switch_model(&path.to_string_lossy(), pack.as_ref(), snap);
            }
        }
    }

    /// Changes the model and leaves the settings ready to start with it.
    pub(super) fn switch_model(&mut self, path: &str, pack: Option<&crate::memory::Pack>, snap: &Snapshot) {
        self.cfg.use_model(path);
        if let Some((pack, machine)) = pack.zip(crate::memory::idle_machine(snap)) {
            // Basalt does not start with a context that does not fit
            if let Some(context) = crate::recommend::context_that_fits(&self.cfg, pack, &machine) {
                self.cfg.options.iter_mut().filter(|o| o.key == "context").for_each(|o| o.value = context.clone());
            }
        }
        self.edit = None;
        self.installed = None;
        self.results = None; // they were of the other model
        self.save();
        self.ctrl.send(Cmd::Probe);
    }
}

/// A drawn bin (no font dependency).
pub(super) fn bin_button(ui: &mut egui::Ui, rect: egui::Rect, key: &str, enabled: bool) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(rect, ui.id().with(("bin", key)), sense);
    let hover = enabled && resp.hovered();
    let p = ui.painter().with_clip_rect(rect);
    if hover {
        p.rect_filled(rect, 6.0, alpha(error_color(), 35));
    }
    let col = if hover { error_color() } else if enabled { fg2() } else { alpha(fg3(), 110) };
    let (c, s) = (rect.center(), Stroke::new(1.3f32, col));
    let line = |a: (f32, f32), b: (f32, f32)| {
        p.line_segment([c + Vec2::new(a.0, a.1), c + Vec2::new(b.0, b.1)], s);
    };
    line((-6.0, -4.0), (6.0, -4.0)); // lid
    line((-2.0, -6.2), (2.0, -6.2));
    line((-4.6, -4.0), (-3.8, 6.2)); // sides and bottom
    line((4.6, -4.0), (3.8, 6.2));
    line((-3.8, 6.2), (3.8, 6.2));
    line((-1.4, -1.2), (-1.2, 3.6));
    line((1.4, -1.2), (1.2, 3.6));
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

/// Button of a row: filled if it is the next step.
pub(super) fn row_button(ui: &mut egui::Ui, text: &str, primary: bool, enabled: bool) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), sense);
    let hover = enabled && resp.hovered();
    let (fill, line, col) = match (enabled, primary) {
        (false, _) => (alpha(raised(), 90), rule(), fg3()),
        (_, true) => (if hover { flame_hover() } else { flame() }, Color32::TRANSPARENT, on_flame()),
        _ => (if hover { alpha(orange(), 30) } else { alpha(panel(), 140) }, if hover { orange() } else { alpha(orange(), 115) }, fg()),
    };
    ui.painter().rect_filled(rect, 6.0, fill);
    ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0f32, line), egui::StrokeKind::Inside);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, semibold(12.5), col);
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(size_label(Lang::Es, 34_379_000_000), "34,4 GB");
        assert_eq!([40, 700, 7500].map(duration_label), ["40 s", "12 min", "2 h 5 min"]);
        let mut a = Active { file: String::new(), size: 10_000_000_000, step: Step::Downloading(2_500_000_000), speed: 5e7 };
        assert_eq!(step_label(Lang::En, &a), "2.5 of 10.0 GB  ·  25 %  ·  50 MB/s  ·  3 min");
        assert_eq!(amount_label(Lang::Es, 13_250_000_000, 26_500_000_000), "13,2 de 26,5 GB  ·  50 %");
        a.step = Step::Connecting(2_500_000_000);
        assert_eq!(step_label(Lang::En, &a), "2.5 of 10.0 GB  ·  25 %  ·  Connecting…");
        // what there was is checked from 0 to 100 %
        a.step = Step::Checking(2_000_000_000, 4_000_000_000);
        assert!((a.have() - 0.4).abs() < 1e-6);
        assert!(step_label(Lang::En, &a).ends_with("50 %") && step_label(Lang::En, &a).starts_with("Verifying"));
    }

    #[test]
    fn types() {
        let model = |file: &str| catalog::tests::model(file, None);
        assert_eq!(type_labels(Lang::Es, &model("Gemma-4-26B-A4B-it-NVFP4-F8.basalt")), ("MoE", "3,8B activos de 25B".into()));
        assert_eq!(type_labels(Lang::En, &model("Qwen3.8-27B-QUASAR-NVFP4.basalt")), ("Dense", "27B parameters".into()));
        assert_eq!(type_labels(Lang::En, &model("New.basalt")), ("", String::new()));
        // what the file has counts more than its name
        let pack = crate::memory::Pack { experts: 9.0, ..Default::default() };
        assert_eq!(type_labels(Lang::En, &catalog::tests::model("New-80B.basalt", Some(pack))), ("MoE", "80B parameters".into()));
    }

    /// The window is only as tall as the list, and a popup cannot go out of it.
    #[test]
    fn the_help_fits() {
        let ctx = egui::Context::default();
        load_fonts(&ctx, 0);
        for lang in [Lang::Es, Lang::En] {
            let mut height = 0.0;
            for _ in 0..2 {
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let body = |ui: &mut egui::Ui| {
                            ui.set_width(HELP_W);
                            help_body(ui, t(lang, "models_title"), t(lang, "models_help"));
                        };
                        height = ui.scope(body).response.rect.height();
                    });
                });
            }
            assert!((100.0..250.0).contains(&height), "{height}");
        }
    }

    /// The most important reason first.
    #[test]
    fn reasons() {
        let mut u = Usage { experts_total: 17.0, ..Default::default() };
        assert_eq!(fit_reason(Lang::En, &u), t(Lang::En, "models_why_gpu"));
        u.table_ssd = 11.23;
        assert_eq!(fit_reason(Lang::Es, &u), "En la GPU; aparte, una tabla de 12,1 GB en el SSD");
        u.table_ssd = 0.0;
        u.ram.experts = 12.0;
        assert_eq!(fit_reason(Lang::En, &u), t(Lang::En, "models_why_ram"));
        u.context_fits = Some(65_536);
        assert!(fit_reason(Lang::En, &u).contains("64K"));
        u.experts_ssd = 3.7;
        assert!(fit_reason(Lang::Es, &u).contains("3,7 GB"));
        u.missing = Some(2.0);
        assert!(fit_reason(Lang::En, &u).contains("2.0 GB"));
    }
}
