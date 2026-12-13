//! Window with the versions of Basalt: what the new ones bring, installing them and changing from one to another. Part of
//! app.rs (it uses its state).

use super::models::{bin_button, decimal, duration_label, row_button, GOOD};
use super::*;
use crate::download::Step;
use crate::versions::{self, label, Active, Env, Failure, Installed, Needs, Release, Stage, State, Target, Version};

const WIDTH: f32 = 760.0;
const ROW_H: f32 = 46.0;
/// Rows shown at once; with more, the list scrolls.
const ROWS: f32 = 5.0;
const NOTES_H: f32 = 250.0;
/// Columns, from the right: button, bin and size.
const BUTTON_W: f32 = 112.0;
const BIN: f32 = BUTTON_W + 22.0;
const SIZE_RIGHT: f32 = BIN + 26.0;
/// The two answers to a question, in the place of the last columns.
const ANSWER_W: f32 = 95.0;
const HELP_W: f32 = 600.0;
/// The answers are not taken at once: the second click of a double one would fall on them.
const ANSWER_AFTER: Duration = Duration::from_millis(400);
/// Of each novelty, what fits in a couple of lines.
const SENTENCE: usize = 200;

pub(super) struct VersionsView {
    window: OwnWindow,
    /// Also the old ones that are not installed.
    all: bool,
    asking: Option<(Version, Question, Instant)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Question {
    Delete,
    /// Use it, with Basalt running.
    Switch,
}

struct Row {
    version: Version,
    release: Option<Release>,
    installed: Option<Installed>,
    current: bool,
    /// Newer than the one in use.
    newer: bool,
}

impl Row {
    /// What its button would install.
    fn target(&self) -> Option<Target> {
        match (&self.installed, &self.release) {
            (Some(i), _) if i.ready => None,
            (Some(i), _) => Some(Target::Folder(i.version, i.dir.clone())),
            (None, r) => r.clone().map(Target::Release),
        }
    }
}

enum Action {
    Install(Target),
    Cancel,
    Use(PathBuf),
    Ask(Version, Question),
    Keep,
    Delete(Version, PathBuf),
    Page(String),
    Refresh,
}

/// "82 MB", "1,3 GB"
pub(super) fn size_label(lang: Lang, bytes: u64) -> String {
    if bytes < 1_000_000_000 { format!("{:.0} MB", bytes as f64 / 1e6) } else { format!("{} GB", decimal(lang, bytes as f64 / 1e9)) }
}

/// The published and the installed versions, one row each, newest first.
fn rows(state: &State, current_dir: &std::path::Path, current: Option<Version>) -> Vec<Row> {
    let mut out: Vec<Row> = state
        .installed
        .iter()
        .map(|i| Row { version: i.version, release: None, installed: Some(i.clone()), current: i.dir == current_dir, newer: false })
        .collect();
    for r in &state.releases {
        let mut known = false;
        for row in out.iter_mut().filter(|x| x.version == r.version) {
            row.release = Some(r.clone());
            known = true;
        }
        if !known {
            out.push(Row { version: r.version, release: Some(r.clone()), installed: None, current: false, newer: false });
        }
    }
    for row in &mut out {
        row.newer = current.is_some_and(|c| row.version > c);
    }
    out.sort_by(|a, b| b.version.cmp(&a.version));
    out
}

/// The version worth announcing, and whether it is already installed. `passed_over`: going back to an older one was the
/// user's choice, so only what came out later is news.
fn news(state: &State, current: Version, passed_over: &str) -> Option<(Version, bool)> {
    let known = current.max(crate::probe::parse_version(passed_over).unwrap_or_default());
    let here = state.installed.iter().map(|i| i.version).max().filter(|v| *v > known);
    match state.newer(Some(known)).map(|r| r.version) {
        Some(v) if here.is_none_or(|h| v > h) => Some((v, false)),
        _ => here.map(|v| (v, true)),
    }
}

/// The newest version there is, if the one in `dir` is older.
fn passed_over(state: &State, dir: &std::path::Path) -> String {
    let newest = state.releases.iter().map(|r| r.version).chain(state.installed.iter().map(|i| i.version)).max();
    let chosen = state.installed.iter().find(|i| i.dir == dir).map(|i| i.version);
    newest.filter(|n| chosen.is_some_and(|c| c < *n)).map(label).unwrap_or_default()
}

/// What is being done, in a few words.
pub(super) fn stage_label(lang: Lang, a: &Active) -> String {
    let download = |name: &str, step: &Step| match step {
        Step::Checking(..) => t(lang, "models_checking").to_string(),
        Step::Connecting(_) => t(lang, "connecting").to_string(),
        Step::Downloading(done) => {
            let of = t(lang, "models_of").replace("{a}", &format!("{:.0}", *done as f64 / 1e6)).replace("{b}", &size_label(lang, a.size));
            let mut parts = vec![format!("{} {name}", t(lang, "upd_downloading")), of];
            if a.speed > 1e5 {
                parts.push(format!("{:.0} MB/s", a.speed / 1e6));
                parts.push(duration_label((a.size.saturating_sub(*done) as f64 / a.speed) as u64));
            }
            parts.join("  ·  ")
        }
    };
    match &a.stage {
        Stage::Basalt(s) => download("Basalt", s),
        Stage::Cuda(s) => download("CUDA", s),
        Stage::Unpack => t(lang, "ver_unpack").into(),
        Stage::Msvc => t(lang, "ver_msvc").into(),
        Stage::Python => t(lang, "ver_python").into(),
        Stage::Check => t(lang, "ver_check").into(),
    }
}

pub(super) fn failure_label(lang: Lang, f: &Failure) -> String {
    let with = |key: &str, e: &str| format!("{}: {e}", t(lang, key));
    match f {
        Failure::NoSpace(n) => t(lang, "models_no_space").replace("{}", &size_label(lang, *n)),
        Failure::DoesNotStart(e) => with("ver_no_start", e),
        Failure::Belongings(p) => with("ver_belongings", p),
        Failure::Delete(e) => with("models_delete_failed", e),
        Failure::Other(e) => with("ver_failed", e),
    }
}

fn needs_label(lang: Lang, n: &Needs) -> String {
    let parts = [("Basalt", n.basalt), ("Python", n.python), ("CUDA", n.cuda), ("Visual C++", n.msvc)];
    let list = parts.iter().filter(|p| p.1 > 0).map(|p| format!("{}: {}", p.0, size_label(lang, p.1))).collect::<Vec<_>>().join("\n");
    format!("{}\n{list}", t(lang, "ver_needs"))
}

/// A line of the notes, with its bold and its code.
fn note_line(ui: &mut egui::Ui, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(RichText::new("•").size(12.5).color(ACCENT));
        let mut job = egui::text::LayoutJob::default();
        for s in versions::spans(text) {
            let (font, color) = match (s.code, s.strong) {
                (true, _) => (egui::FontId::monospace(11.5), FG),
                (_, true) => (semibold(12.5), FG),
                _ => (egui::FontId::proportional(12.5), FG2),
            };
            job.append(&s.text, 0.0, egui::TextFormat { font_id: font, color, ..Default::default() });
        }
        ui.add(egui::Label::new(job).wrap());
    });
}

impl BasaltApp {
    pub(super) fn open_versions(&mut self) {
        if self.versions_view.is_none() {
            self.versions_view = Some(VersionsView { window: OwnWindow::new(WIDTH, 480.0), all: false, asking: None });
        }
        self.versions.check(true);
        self.versions.look(&self.cfg, true);
    }

    pub(super) fn versions_window(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let Some(mut view) = self.versions_view.take() else { return };
        let mut window = std::mem::replace(&mut view.window, OwnWindow::new(WIDTH, 0.0));
        let mut closed = false;
        let asked = window.show(ctx, "versions", t(self.lang, "ver_title"), |ui| closed = self.versions_content(ui, &mut view, snap));
        view.window = window;
        if closed || asked {
            ctx.request_repaint();
        } else {
            self.versions_view = Some(view);
        }
    }

    /// `--versions --snapshot`: the same content in the main window (`--all`: also the old ones).
    pub(super) fn versions_in_main(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let Some(mut view) = self.versions_view.take() else { return };
        view.all = std::env::args().any(|a| a == "--all");
        let frame = egui::Frame::default().fill(BG).inner_margin(WINDOW_MARGIN);
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| self.versions_content(ui, &mut view, snap));
        self.versions_view = Some(view);
    }

    /// The version in use: what its program says or, until it does, the name of its folder.
    pub(super) fn basalt_version(&self, snap: &Snapshot) -> Option<Version> {
        let said = snap.probe.as_ref().and_then(|p| p.version.as_deref()).and_then(crate::probe::parse_version);
        said.or_else(|| crate::probe::parse_version(&config::file_name(&self.cfg.basalt_dir)))
    }

    /// The version of Basalt worth announcing, and whether it is already installed.
    pub(super) fn basalt_news(&self, snap: &Snapshot) -> Option<(Version, bool)> {
        news(&self.versions.state(), self.basalt_version(snap)?, &self.cfg.ui.passed_over)
    }

    /// The line of the main window about versions, if there is something to say.
    pub(super) fn version_notice(&self, snap: &Snapshot) -> Option<String> {
        if let Some(a) = self.versions.active() {
            return Some(format!("{} {}: {:.0} %", self.t("ver_installing"), label(a.version), a.fraction() * 100.0));
        }
        let (version, here) = self.basalt_news(snap)?;
        Some(self.t(if here { "ver_waiting" } else { "ver_available" }).replace("{}", &label(version)))
    }

    /// Returns whether it was closed.
    fn versions_content(&mut self, ui: &mut egui::Ui, view: &mut VersionsView, snap: &Snapshot) -> bool {
        let lang = self.lang;
        let state = self.versions.state();
        if !state.complete && !state.checking && state.error.is_none() {
            self.versions.check(true); // opened while it was asking only for the latest one
        }
        let current = self.basalt_version(snap);
        let mut action = None;

        let closed = ui
            .horizontal(|ui| {
                ui.label(RichText::new(t(lang, "ver_title")).font(semibold(18.0)).color(FG));
                help_button(ui, "versions", t(lang, "ver_title"), t(lang, "ver_help"), HELP_W);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| window_button(ui, WinButton::Close).clicked()).inner
            })
            .inner;
        // with none installed, the latest one is what there is to install
        let none = current.is_none() && self.cfg.basalt_dir.trim().is_empty();
        let newest = if none { state.releases.first() } else { state.newer(current) };
        let (about, col) = match (&state.error, newest) {
            (_, Some(r)) => (t(lang, "ver_available").replace("{}", &label(r.version)), ACCENT),
            (Some(e), _) => (format!("{}: {e}", t(lang, "upd_check_failed")), ERROR),
            _ if state.checking || state.releases.is_empty() => (t(lang, "checking").into(), FG3),
            _ => (t(lang, "upd_latest").into(), FG3),
        };
        ui.label(RichText::new(about).size(12.0).color(col));
        ui.add_space(8.0);

        let mut list = rows(&state, std::path::Path::new(self.cfg.basalt_dir.trim()), current);
        let newest = newest.map(|r| r.version);
        list.iter_mut().filter(|r| none && Some(r.version) == newest).for_each(|r| r.newer = true);
        let busy = |v: Version| state.active.as_ref().is_some_and(|a| a.version == v) || state.failed.as_ref().is_some_and(|f| f.0 == v);
        let main = |r: &Row| r.installed.is_some() || Some(r.version) == newest || busy(r.version);
        let others = list.iter().filter(|r| !main(r)).count();
        if !view.all {
            list.retain(main);
        }
        let height = (list.len() as f32).min(ROWS) * ROW_H;
        let margin = if list.len() as f32 > ROWS { 10.0 } else { 0.0 }; // clear of the scroll bar
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().id_salt("versions").max_height(height).min_scrolled_height(height).auto_shrink([false, true]).show(ui, |ui| {
                ui.set_max_width(ui.available_width() - margin);
                for (i, row) in list.iter().enumerate() {
                    let asking = view.asking.filter(|a| a.0 == row.version);
                    action = self.version_row(ui, row, i, asking, &state, snap).or(action.take());
                }
            });
        });
        ui.add_space(8.0);
        self.notes(ui, &state, current);
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if others > 0 {
                    let text = format!("{} ({others})", t(lang, "ver_show_all"));
                    ui.checkbox(&mut view.all, RichText::new(text).size(12.5).color(FG2));
                }
                if state.error.is_some() && !state.checking && small_button(ui, t(lang, "models_retry"), true).clicked() {
                    action = Some(Action::Refresh);
                }
                let home = self.cfg.basalt_home();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(home.to_string_lossy()).size(12.0).color(FG3)).truncate());
                });
            });
        });
        if action.is_some() {
            view.asking = None;
        }
        match action {
            Some(Action::Ask(v, what)) => view.asking = Some((v, what, Instant::now())),
            Some(a) => self.version_action(a, snap),
            None => {}
        }
        closed
    }

    /// What the versions newer than the one in use bring (or that one, if there are none): first what changes for who
    /// already has Basalt.
    fn notes(&self, ui: &mut egui::Ui, state: &State, current: Option<Version>) {
        let lang = self.lang;
        let mut shown: Vec<&Release> = state.releases.iter().filter(|r| current.is_some_and(|c| r.version > c)).collect();
        if shown.is_empty() {
            shown.extend(state.releases.iter().find(|r| current.is_none_or(|c| r.version == c)));
        }
        if shown.is_empty() {
            return;
        }
        card(false).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("notes").max_height(NOTES_H).auto_shrink([false, true]).show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 12.0);
                for (i, r) in shown.iter().enumerate() {
                    if i > 0 {
                        ui.add_space(12.0);
                    }
                    ui.label(RichText::new(format!("{} {}", t(lang, "ver_notes"), label(r.version))).font(semibold(14.0)).color(FG));
                    let section = |ui: &mut egui::Ui, key: &str, points: Vec<String>| {
                        if !points.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new(t(lang, key)).size(12.0).color(ACCENT));
                            points.iter().for_each(|p| note_line(ui, p));
                        }
                    };
                    let points = |title: &str| versions::notes_section(&r.notes, title);
                    section(ui, "ver_upgrading", points("Upgrading"));
                    section(ui, "ver_issues", points("Known issues"));
                    section(ui, "ver_highlights", points("Highlights").iter().map(|p| versions::first_sentence(p, SENTENCE)).collect());
                    ui.add_space(2.0);
                    ui.hyperlink_to(RichText::new(t(lang, "ver_all_notes")).size(12.0), &r.page);
                }
            });
        });
    }

    /// Settings in use that another version does not take.
    fn lost_with(&self, i: &Installed, snap: &Snapshot) -> Vec<String> {
        let now = snap.probe.as_ref().and_then(|p| p.flags.as_ref());
        let left_out = |flags| {
            let (_, options, extra) = self.cfg.build_args(flags);
            (options, extra)
        };
        let (options, extra) = left_out(i.flags.as_ref());
        let before = left_out(now);
        let name = |key: &String| self.cfg.option(key).map_or(key.clone(), |o| option_label(self.lang, o));
        let options = options.iter().filter(|k| !before.0.contains(k)).map(name);
        options.chain(extra.iter().filter(|a| !before.1.contains(a)).cloned()).collect()
    }

    fn version_row(
        &self,
        ui: &mut egui::Ui,
        row: &Row,
        i: usize,
        asking: Option<(Version, Question, Instant)>,
        state: &State,
        snap: &Snapshot,
    ) -> Option<Action> {
        let lang = self.lang;
        let mut action = None;
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::hover());
        let p = ui.painter_at(r);
        if i > 0 {
            p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0f32, alpha(LINE, 160)));
        }
        let (line1, line2, y) = (r.top() + 15.0, r.top() + 32.0, r.center().y);
        let active = state.active.as_ref().filter(|a| a.version == row.version);
        let asking = asking.filter(|_| active.is_none());
        let up = matches!(snap.phase, Phase::Running | Phase::Idle);
        let can_change = up || !snap.phase.active();

        // name: opens its page
        let name = p.layout_no_wrap(format!("Basalt {}", label(row.version)), semibold(13.5), FG);
        let at = egui::Rect::from_min_size(egui::pos2(r.left(), line1 - name.size().y / 2.0), name.size());
        p.galley(at.min, name, FG);
        if let Some(release) = &row.release {
            let link = ui.interact(at, ui.id().with(("version-page", row.version)), Sense::click());
            if link.hovered() {
                p.line_segment([at.left_bottom(), at.right_bottom()], Stroke::new(1.0f32, FG2));
            }
            let tip = format!("{}\n{}", t(lang, "ver_page"), release.page);
            if link.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                action = Some(Action::Page(release.page.clone()));
            }
        }
        if row.newer {
            let tag = p.layout_no_wrap(t(lang, "ver_new").to_string(), egui::FontId::proportional(11.0), ACCENT);
            let pill = egui::Rect::from_min_size(egui::pos2(at.right() + 10.0, line1 - 8.5), tag.size() + Vec2::new(14.0, 3.0));
            p.rect_stroke(pill, 8.0, Stroke::new(1.0f32, alpha(ACCENT, 140)), egui::StrokeKind::Inside);
            p.galley(pill.center() - tag.size() / 2.0, tag, ACCENT);
        }

        // second line
        let lost = row.installed.as_ref().filter(|i| i.ready && !row.current).map(|i| self.lost_with(i, snap)).unwrap_or_default();
        let failed = state.failed.as_ref().filter(|f| f.0 == row.version);
        let date = row.release.as_ref().map(|r| format!("{} {}", t(lang, "ver_date"), r.date));
        let (text, col) = match (active, asking, failed) {
            (Some(a), ..) => (stage_label(lang, a), FG2),
            (_, Some((_, Question::Switch, _)), _) => (t(lang, "ver_switch_ask").into(), ACCENT),
            (_, Some((_, Question::Delete, _)), _) => {
                let size = row.installed.as_ref().map_or(0, |i| i.size);
                let own = row.installed.as_ref().is_some_and(|i| i.dir.join(".venv").is_dir());
                (t(lang, if own { "ver_delete_ask_venv" } else { "models_delete_ask" }).replace("{}", &size_label(lang, size)), ERROR)
            }
            (_, _, Some((_, f))) => (failure_label(lang, f), ERROR),
            _ if !lost.is_empty() => (format!("{}: {}", t(lang, "ver_lost"), lost.join(", ")), ACCENT),
            _ if row.installed.as_ref().is_some_and(|i| !i.ready) => (t(lang, "ver_not_ready").into(), FG2),
            _ => (date.unwrap_or_default(), FG3),
        };
        let end = if asking.is_some() { r.right() - 2.0 * ANSWER_W - 16.0 } else { r.right() - SIZE_RIGHT - 70.0 };
        let place = egui::Rect::from_min_max(egui::pos2(r.left(), line2 - 8.0), egui::pos2(end, line2 + 8.0));
        let left = p.with_clip_rect(place);
        let line = left.layout_no_wrap(text.clone(), egui::FontId::proportional(11.5), col);
        let cut = line.size().x > place.width();
        left.galley(egui::pos2(place.left(), line2 - line.size().y / 2.0), line, col);
        if cut {
            ui.interact(place, ui.id().with(("version-text", row.version)), Sense::hover()).on_hover_text(text);
        }
        if let Some(a) = active {
            let bar = egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 4.0), egui::pos2(r.right() - SIZE_RIGHT, r.bottom() - 2.0));
            p.rect_filled(bar, 1.0, RAISED);
            let done = egui::Rect::from_min_size(bar.min, Vec2::new(bar.width() * a.fraction(), bar.height()));
            p.rect_filled(done, 1.0, ACCENT);
        }

        if let Some((_, what, at)) = asking {
            let ready = at.elapsed() > ANSWER_AFTER;
            if !ready {
                ui.ctx().request_repaint_after(ANSWER_AFTER);
            }
            let (no, yes) = match what {
                Question::Delete => ("models_keep", "models_delete"),
                Question::Switch => ("cancel", "models_switch"),
            };
            let mut answer = |right: f32, key: &str, primary: bool| {
                let place = egui::Rect::from_min_max(egui::pos2(right - ANSWER_W, y - 14.0), egui::pos2(right, y + 14.0));
                let mut c = ui.new_child(egui::UiBuilder::new().id_salt((key, row.version)).max_rect(place));
                row_button(&mut c, t(lang, key), primary, true).clicked() && ready
            };
            if answer(r.right() - ANSWER_W - 6.0, no, false) {
                action = Some(Action::Keep);
            }
            if answer(r.right(), yes, true) {
                action = row.installed.as_ref().map(|i| match what {
                    Question::Delete => Action::Delete(row.version, i.dir.clone()),
                    Question::Switch => Action::Use(i.dir.clone()),
                });
            }
            return action;
        }

        // size: on the disk or, if it is not here, what has to be downloaded at most
        let needs = row.target().map(|target| versions::needs(&self.cfg, &target)).filter(|_| active.is_none());
        let size = match (&needs, &row.installed) {
            (Some(n), _) if n.download() > 0 => size_label(lang, n.download()),
            (_, Some(i)) if i.size > 0 => size_label(lang, i.size),
            _ => String::new(),
        };
        let right = egui::pos2(r.right() - SIZE_RIGHT, y);
        let drawn = p.text(right, egui::Align2::RIGHT_CENTER, size, egui::FontId::proportional(13.0), FG2);
        if let Some(n) = needs.filter(|n| n.download() > 0) {
            ui.interact(drawn.expand(6.0), ui.id().with(("version-size", row.version)), Sense::hover()).on_hover_text(needs_label(lang, &n));
        }

        // what can be done with it
        let place = egui::Rect::from_center_size(egui::pos2(r.right() - BUTTON_W / 2.0, y), Vec2::new(BUTTON_W, 28.0));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("version-button", row.version)).max_rect(place));
        let ui = &mut child;
        if active.is_some() {
            if row_button(ui, t(lang, "cancel"), false, true).clicked() {
                action = Some(Action::Cancel);
            }
            return action;
        }
        if row.current && row.target().is_none() {
            let (key, col) = if snap.phase == Phase::Running { ("models_in_use", GOOD) } else { ("ver_current", FG2) };
            ui.painter().text(place.center(), egui::Align2::CENTER_CENTER, t(lang, key), semibold(13.0), col);
            return action;
        }
        let idle = state.active.is_none();
        if row.installed.is_some() && !row.current {
            let at = egui::Rect::from_center_size(egui::pos2(r.right() - BIN, y), Vec2::splat(26.0));
            if bin_button(ui, at, &label(row.version), idle).on_hover_text(t(lang, "models_delete_hint")).clicked() && idle {
                action = Some(Action::Ask(row.version, Question::Delete));
            }
        }
        if let Some(target) = row.target() {
            let resp = row_button(ui, t(lang, "ver_install"), row.newer, idle);
            let tip = if idle { needs_label(lang, &needs.unwrap_or_default()) } else { t(lang, "models_one").into() };
            if resp.on_hover_text(tip).clicked() && idle {
                action = Some(Action::Install(target));
            }
        } else if let Some(i) = &row.installed {
            let tip = t(lang, if can_change { "ver_use_hint" } else { "models_use_wait" });
            if row_button(ui, t(lang, "models_use"), true, can_change).on_hover_text(tip).clicked() {
                action = Some(if up { Action::Ask(row.version, Question::Switch) } else { Action::Use(i.dir.clone()) });
            }
        }
        action
    }

    fn version_action(&mut self, action: Action, snap: &Snapshot) {
        match action {
            Action::Install(target) => self.versions.install(&self.cfg, &target),
            Action::Cancel => self.versions.cancel(),
            Action::Use(dir) => self.change_install(&dir, snap),
            Action::Delete(version, dir) => self.versions.delete(&self.cfg, version, &dir),
            Action::Page(url) => {
                platform::open(&url);
            }
            Action::Refresh => self.versions.check(true),
            Action::Ask(..) | Action::Keep => {}
        }
    }

    /// Uses another version; if Basalt is running, it starts again with it.
    fn change_install(&mut self, dir: &std::path::Path, snap: &Snapshot) {
        let up = matches!(snap.phase, Phase::Running | Phase::Idle);
        if snap.phase.active() && !up {
            return; // starting, stopping or testing
        }
        let Some(runtime) = Env::of(&self.cfg).runtime(&self.cfg, dir) else { return };
        // the controller does them in order: it stops the old version before it hears of the new one
        if up {
            self.ctrl.send(Cmd::Stop);
        }
        self.cfg.ui.passed_over = passed_over(&self.versions.state(), dir);
        self.cfg.use_install(dir, &runtime);
        self.edit = None;
        self.save();
        if up {
            self.ctrl.send(Cmd::Start);
        }
    }

    /// The version just installed is used at once, if Basalt is stopped and it takes all the settings. If not, it waits in
    /// the window.
    pub(super) fn use_installed(&mut self, snap: &Snapshot) {
        let Some(dir) = self.versions.take_done() else { return };
        let state = self.versions.state();
        let whole = state.installed.iter().find(|i| i.dir == dir).is_some_and(|i| self.lost_with(i, snap).is_empty());
        if whole && !snap.phase.active() {
            self.change_install(&dir, snap);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(version: Version, ready: bool) -> Installed {
        Installed { version, dir: PathBuf::from(format!("basalt-v{}", label(version))), ready, flags: None, size: 5 }
    }

    #[test]
    fn one_row_for_each_version() {
        let release = versions::tests::release;
        let state = State {
            releases: vec![release((0, 8, 0)), release((0, 7, 3)), release((0, 7, 1))],
            installed: vec![installed((0, 7, 3), true), installed((0, 7, 2), false)],
            ..Default::default()
        };
        let rows = rows(&state, std::path::Path::new("basalt-v0.7.3"), Some((0, 7, 3)));
        let seen: Vec<_> = rows.iter().map(|r| (r.version.2, r.current, r.newer, r.target().is_some())).collect();
        assert_eq!(seen, [(0, false, true, true), (3, true, false, false), (2, false, false, true), (1, false, false, true)]);
        assert!(rows[1].release.is_some() && rows[2].release.is_none());
    }

    #[test]
    fn what_is_announced() {
        let release = versions::tests::release;
        let mut state = State { releases: vec![release((0, 7, 3))], installed: vec![installed((0, 7, 2), true)], ..Default::default() };
        assert_eq!(news(&state, (0, 7, 2), ""), Some(((0, 7, 3), false)));
        state.installed.insert(0, installed((0, 7, 3), true));
        assert_eq!(news(&state, (0, 7, 2), ""), Some(((0, 7, 3), true)));
        assert_eq!(news(&state, (0, 7, 3), ""), None);
        // back to the old one: silence until something newer comes out
        let passed = passed_over(&state, std::path::Path::new("basalt-v0.7.2"));
        assert_eq!((passed.as_str(), news(&state, (0, 7, 2), &passed)), ("0.7.3", None));
        state.releases.insert(0, release((0, 8, 0)));
        assert_eq!(news(&state, (0, 7, 2), &passed), Some(((0, 8, 0), false)));
        // using the newest one clears it
        state.releases.remove(0);
        assert_eq!(passed_over(&state, std::path::Path::new("basalt-v0.7.3")), "");
    }

    #[test]
    fn labels() {
        assert_eq!((size_label(Lang::Es, 81_687_865), size_label(Lang::Es, 1_340_000_000)), ("82 MB".into(), "1,3 GB".into()));
        let a = |stage, size, speed| Active { version: (0, 8, 0), stage, size, speed };
        let text = stage_label(Lang::En, &a(Stage::Cuda(Step::Downloading(100_000_000)), 400_000_000, 3e7));
        assert_eq!(text, "Downloading CUDA  ·  100 of 400 MB  ·  30 MB/s  ·  10 s");
        assert_eq!(stage_label(Lang::En, &a(Stage::Python, 0, 0.0)), t(Lang::En, "ver_python"));
        let needs = needs_label(Lang::En, &Needs { basalt: 80_000_000, python: 0, cuda: 436_000_000, ..Default::default() });
        assert!(needs.contains("Basalt: 80 MB\nCUDA: 436 MB") && !needs.contains("Python"));
    }
}
