//! The line under the field of the chat: the history, the workspace and its git on the left; the thinking and the speed on
//! the right. And what those buttons open: the list of workspaces, the editor of one and the commit. The questions that
//! cannot be missed are here too.

use super::*;
use crate::git::{self, Kind};
use crate::workspace::{List, Workspace};

/// The git of a folder is asked again after this, with the window in front: somebody else may be using it.
const EVERY: Duration = Duration::from_secs(10);
const GAP: f32 = 16.0;

/// The git of a folder, as it was the last time it was asked. The program runs in other threads.
pub(super) struct Repo {
    dir: PathBuf,
    pub state: git::State,
    told: Arc<Mutex<Option<Told>>>,
    working: Arc<AtomicBool>,
    /// What the user asked for while it was working: it comes next.
    next: Option<Work>,
    asked: Option<Instant>,
    /// It has answered at least once.
    known: bool,
    demo: bool,
}

type Work = Box<dyn FnOnce(&std::path::Path) -> Result<Done, String> + Send>;

struct Told {
    state: git::State,
    /// Of something that was asked for, and not only looking.
    result: Option<Result<Done, String>>,
}

#[derive(PartialEq)]
enum Done {
    Started,
    Confirm(git::Confirmation),
    Switched,
    Committed,
}

impl Repo {
    fn new(dir: PathBuf) -> Self {
        Repo { dir, state: Default::default(), told: Default::default(), working: Default::default(), next: None, asked: None, known: false, demo: false }
    }

    #[cfg(debug_assertions)]
    pub fn demo(dir: PathBuf, state: git::State) -> Self {
        Repo { state, asked: Some(Instant::now()), known: true, demo: true, ..Repo::new(dir) }
    }

    #[cfg(test)]
    pub fn seen(&self) -> bool {
        self.known
    }

    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.working.load(Ordering::SeqCst)
    }

    /// Does something, if there is something to do, and looks at how it is. Not two things at once.
    fn ask(&mut self, ctx: &egui::Context, work: Option<Work>) -> bool {
        if self.demo {
            return false;
        }
        if self.working.swap(true, Ordering::SeqCst) {
            self.next = work.or(self.next.take());
            return false;
        }
        self.asked = Some(Instant::now());
        let (dir, told, working, ctx, id) = (self.dir.clone(), self.told.clone(), self.working.clone(), ctx.clone(), ctx.viewport_id());
        let ask = move || {
            let result = work.map(|w| w(&dir));
            let state = git::look(&dir);
            let mut told = told.lock().unwrap_or_else(|e| e.into_inner());
            // (how something ended is not lost if nobody has read it yet)
            let result = result.or(told.take().and_then(|t| t.result));
            *told = Some(Told { state, result });
            drop(told);
            working.store(false, Ordering::SeqCst);
            ctx.request_repaint_of(id);
        };
        let started = std::thread::Builder::new().name("chat-git".into()).spawn(ask).is_ok();
        if !started {
            self.working.store(false, Ordering::SeqCst);
        }
        started
    }
}

/// The list of workspaces, over the conversation.
#[derive(Default)]
pub(super) struct Spaces {
    /// The one that is going to be removed, waiting for a yes.
    asking: Option<String>,
    /// The one being changed, as it will be if it is saved.
    edit: Option<Workspace>,
}

#[cfg(debug_assertions)]
impl Spaces {
    pub fn editing(space: Workspace) -> Self {
        Spaces { asking: None, edit: Some(space) }
    }
}

/// The message of a commit being written.
#[derive(Default)]
pub(super) struct Commit {
    pub open: bool,
    pub text: String,
    focus: bool,
}

/// A question that waits for an answer, over the conversation.
pub(super) enum Question {
    Switch(PathBuf, git::Confirmation),
    /// Basalt is going to start with this model and this context: what to do with the conversation.
    Model { path: String, context: u64, used: u64 },
    /// An exported chat that takes almost all the context.
    Import(Imported),
}

/// A file that was chosen to import.
pub(super) struct Imported {
    pub file: String,
    /// None: it is not an exported chat.
    pub messages: Option<Vec<Saved>>,
    /// Tokens it takes with the model in use.
    pub used: u64,
}

/// From this part of the context on, a chat hardly leaves any room to go on.
const ALMOST: f64 = 0.9;

/// Reads the files, and counts what each one takes: as the model in use counts it or, if it cannot be asked, as it did where
/// it was exported, or by its length.
pub(super) fn read_imports(paths: &[PathBuf], ctrl: &Controller, server: &Server) -> Vec<Imported> {
    let read = |path: &PathBuf| {
        let file = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let Some((messages, before)) = export::read(path) else { return Imported { file, messages: None, used: 0 } };
        let texts: Vec<(bool, &str)> = messages.iter().map(|m| (m.mine, m.text.as_str())).collect();
        // The listener can change while the file dialog is open or between files.
        let used = if server.can_count(&ctrl.snapshot()) { api::count_tokens(&ctrl.config(), &server.model, &texts) } else { None }
            .unwrap_or_else(|| if before > 0 { before } else { guess(&texts) });
        Imported { file, messages: Some(messages), used }
    };
    paths.iter().map(read).collect()
}

/// Tokens of some messages by their length, when nobody can count them.
fn guess(texts: &[(bool, &str)]) -> u64 {
    texts.iter().map(|t| t.1.chars().count() as u64 * 10 / 33 + 5).sum()
}

/// Something over the conversation, against the bottom of `area`, with the rest in the shade. Returns whether it was clicked
/// outside.
fn over(ctx: &egui::Context, area: Rect, id: &str, height: f32, add: impl FnOnce(&mut Ui, Rect)) -> bool {
    let cover = egui::Area::new(egui::Id::new("chat-shade")).order(egui::Order::Middle).fixed_pos(area.min).fade_in(false);
    let outside = cover.show(ctx, |ui| {
        ui.painter().rect_filled(area, 0.0, shade());
        ui.allocate_rect(area, Sense::click()).clicked()
    });
    let size = Vec2::new(area.width() - 2.0 * MARGIN, height.min(area.height() - 16.0));
    let at = Pos2::new(area.left() + MARGIN, area.bottom() - size.y);
    egui::Area::new(egui::Id::new(id)).order(egui::Order::Foreground).fixed_pos(at).fade_in(false).show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(size, Sense::click());
        ui.painter().rect(rect, 10.0, panel(), Stroke::new(1.0f32, rule()), egui::StrokeKind::Inside);
        add(ui, rect);
    });
    outside.inner
}

/// A button of a panel, `width` wide, that ends at `right`. The main one is full of colour.
pub(super) fn panel_button(ui: &mut Ui, right: Pos2, width: f32, id: &str, text: &str, main: bool, enabled: bool) -> egui::Response {
    let rect = Rect::from_min_size(Pos2::new(right.x - width, right.y), Vec2::new(width, 32.0));
    let resp = ui.interact(rect, egui::Id::new(id), if enabled { Sense::click() } else { Sense::hover() });
    let hover = enabled && resp.hovered();
    let (fill, edge, color) = match (main, enabled) {
        (_, false) => (Color32::TRANSPARENT, rule(), fg3()),
        (true, _) => (if hover { mix(accent_fill(), Color32::WHITE, 0.15) } else { accent_fill() }, Color32::TRANSPARENT, on_flame()),
        _ => (if hover { alpha(accent(), 30) } else { Color32::TRANSPARENT }, if hover { accent() } else { alpha(accent(), 115) }, fg()),
    };
    ui.painter().rect(rect, 7.0, fill, Stroke::new(1.0f32, edge), egui::StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, semibold(13.0), color);
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

/// How wide a button has to be for its text.
pub(super) fn button_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.into(), semibold(13.0), fg()).size().x + 28.0
}

/// `text` cut to fit in `width`, in one line.
fn short(ui: &Ui, text: &str, width: f32) -> String {
    let size = |t: String| ui.painter().layout_no_wrap(t, FontId::proportional(12.5), fg()).size().x;
    if size(text.into()) <= width {
        return text.into();
    }
    let mut cut: Vec<char> = text.chars().collect();
    while cut.len() > 1 && size(cut.iter().collect::<String>() + "…") > width {
        cut.pop();
    }
    cut.iter().collect::<String>().trim_end().to_string() + "…"
}

fn line(ui: &Ui, at: Pos2, text: &str, font: FontId, color: Color32, width: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(Pos2::new(at.x, at.y - galley.size().y / 2.0), galley, color);
}

/// A text field of a panel.
fn field(ui: &mut Ui, rect: Rect, id: &str, text: &mut String, hint: &str) -> egui::Response {
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    let hint = RichText::new(hint).color(fg3());
    let edit = egui::TextEdit::singleline(text).id(egui::Id::new(id)).hint_text(hint).font(FontId::proportional(13.0)).vertical_align(Align::Center);
    ui.add_sized(rect.size(), edit)
}

enum Chosen {
    Open(Workspace),
    Leave,
    Add,
    Ask(Option<String>),
    Remove(String),
    Edit(Option<Workspace>),
    AddFolder,
    Save,
}

impl ChatView {
    // ------------------------------------------------------------------------------------------------ the workspace

    /// The model can work in these folders from now on. Returns whether there is any.
    pub(super) fn open_space(&mut self, space: Workspace, write: bool) -> bool {
        if self.known && !self.abilities.tools {
            self.refused = Some(self.t("folder_no_tools").into());
            return false;
        }
        let basalt = PathBuf::from(self.ctrl.config().basalt_dir.trim());
        let mut own = vec![self.dir.clone(), self.dir.with_file_name("magma.json"), self.dir.with_file_name("workspaces.json"), config::config_path()];
        own.extend(platform::program_file());
        own.extend((!basalt.as_os_str().is_empty()).then_some(basalt));
        let copies = self.copies();
        let paths: Vec<PathBuf> = space.folders.iter().map(PathBuf::from).collect();
        let (folder, refused) = Folder::open_all(&space.name, &paths, write, copies, &own);
        if let Some((path, why)) = refused.first() {
            self.refused = Some(self.why_not(path, *why));
        }
        let Some(folder) = folder else { return false };
        #[cfg(target_os = "linux")]
        let folder = {
            let mut folder = folder;
            if let Some(store) = &self.recovery {
                folder.allow_recovery(&self.dir, store);
            }
            folder
        };
        (self.folder, self.space, self.repo_at, self.repo) = (Some(folder), Some(space), 0, None);
        self.tree = Default::default();
        true
    }

    pub(super) fn why_not(&self, path: &std::path::Path, why: folder::Refusal) -> String {
        let name = path.file_name().map_or_else(|| path.to_string_lossy().to_string(), |n| n.to_string_lossy().to_string());
        let key = match why {
            folder::Refusal::Missing => "folder_missing",
            folder::Refusal::TooWide => "folder_too_wide",
            folder::Refusal::Recovery => "folder_recovery_private",
            folder::Refusal::Repeated => "folder_repeated",
        };
        self.t(key).replace("{file}", &name)
    }

    /// A folder that was dropped or chosen: its workspace, or a new one.
    pub(super) fn add_folder(&mut self, path: &std::path::Path) {
        let known = self.spaces.of_folder(&path.to_string_lossy()).cloned();
        let space = known.unwrap_or_else(|| Workspace::of(path, true));
        let write = space.write;
        // (an incognito chat leaves nothing written)
        if self.open_space(space.clone(), write) && space.id.is_empty() && self.behind.is_none() {
            self.keep_space(space);
        }
    }

    /// In the list, and in use.
    fn keep_space(&mut self, space: Workspace) {
        match self.spaces.put(space) {
            Ok(space) => self.space = Some(space),
            Err(e) => self.refused = Some(self.t("space_not_saved").replace("{error}", &e)),
        }
    }

    pub(super) fn leave_space(&mut self) {
        // a reply on its way would go on changing it
        if self.running.is_some() {
            self.finish();
        }
        (self.folder, self.space, self.repo) = (None, None, None);
    }

    /// Whether the model can write, now and the next time.
    pub(super) fn let_write(&mut self, on: bool) {
        if let Some(folder) = &self.folder {
            folder.set_write(on);
        }
        if let Some(space) = self.space.clone().filter(|s| !s.id.is_empty() && self.behind.is_none()) {
            self.keep_space(Workspace { write: on, ..space });
        }
    }

    fn save_space(&mut self, mut new: Workspace) {
        new.name = new.name.trim().to_string();
        if new.name.is_empty() {
            new.name = Workspace::of(std::path::Path::new(&new.folders[0]), true).name;
        }
        let this = self.space.as_ref().is_some_and(|s| s.id == new.id);
        let same_folders = self.space.as_ref().is_some_and(|s| s.folders == new.folders);
        match self.spaces.put(new) {
            Ok(new) if this && same_folders => {
                if let Some(f) = &mut self.folder {
                    f.rename(&new.name);
                }
                self.space = Some(new);
            }
            Ok(new) if this => {
                let write = self.folder.as_ref().map_or(new.write, Folder::can_write);
                self.open_space(new, write);
            }
            Ok(_) => {}
            Err(e) => self.refused = Some(self.t("space_not_saved").replace("{error}", &e)),
        }
    }

    /// A folder chosen for the workspace that is being changed.
    pub(super) fn add_to_edited(&mut self, path: &std::path::Path) {
        let Some(edit) = self.spaces_panel.as_ref().and_then(|p| p.edit.as_ref()) else { return };
        match folder::fits_with(path, &edit.folders) {
            Ok(()) => {
                if let Some(edit) = self.spaces_panel.as_mut().and_then(|p| p.edit.as_mut()) {
                    edit.folders.push(folder::shown(path));
                }
            }
            Err(why) => self.refused = Some(self.why_not(path, why)),
        }
    }

    pub(super) fn spaces_list(dir: &std::path::Path) -> List {
        List::load(dir.with_file_name("workspaces.json"))
    }

    pub(super) fn close_panels(&mut self) {
        (self.panel, self.models, self.spaces_panel) = (None, None, None);
        self.commit.open = false;
    }

    pub(super) fn show_spaces(&mut self, ctx: &egui::Context, area: Rect) {
        let Some(p) = &self.spaces_panel else { return };
        let lang = self.server.lang;
        let busy = self.busy();
        let mut chosen = None;
        let outside = if let Some(mut edit) = p.edit.clone() {
            const ROW: f32 = 30.0;
            let before = edit.clone();
            let this = self.space.as_ref().is_some_and(|s| s.id == edit.id);
            let height = 168.0 + ROW * (edit.folders.len() as f32 + 1.0);
            let outside = over(ctx, area, "chat-spaces", height, |ui, rect| {
                let (left, width) = (rect.left() + 18.0, rect.width() - 36.0);
                ui.painter().text(Pos2::new(left, rect.top() + 28.0), Align2::LEFT_CENTER, t(lang, "space_edit"), semibold(15.0), fg());
                ui.painter().text(Pos2::new(left, rect.top() + 62.0), Align2::LEFT_CENTER, t(lang, "space_name"), FontId::proportional(12.5), fg2());
                let place = Rect::from_min_size(Pos2::new(left + 62.0, rect.top() + 48.0), Vec2::new(width - 62.0, 28.0));
                field(ui, place, "space-name", &mut edit.name, "");
                ui.painter().text(Pos2::new(left, rect.top() + 96.0), Align2::LEFT_CENTER, t(lang, "space_folders"), FontId::proportional(12.5), fg2());
                let mut y = rect.top() + 110.0;
                let mut gone = None;
                for (i, f) in edit.folders.iter().enumerate() {
                    let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, ROW));
                    line(ui, row.left_center(), f, FontId::proportional(13.0), fg(), width - 34.0);
                    ui.interact(row, egui::Id::new(("space-folder", i)), Sense::hover()).on_hover_text(f);
                    if edit.folders.len() > 1 {
                        let place = Rect::from_center_size(row.right_center() - Vec2::new(10.0, 0.0), Vec2::splat(24.0));
                        let resp = ui.interact(place, egui::Id::new(("space-folder-out", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                        tree::cross(ui, place.center(), if resp.hovered() { accent() } else { fg3() });
                        if resp.on_hover_text(t(lang, "space_folder_out")).clicked() {
                            gone = Some(i);
                        }
                    }
                    y += ROW;
                }
                if let Some(i) = gone {
                    edit.folders.remove(i);
                }
                let place = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, ROW));
                let mut row = ui.new_child(egui::UiBuilder::new().id_salt("space-add").max_rect(place).layout(Layout::left_to_right(Align::Center)));
                if text_button(&mut row, t(lang, "space_add_folder"), accent()).clicked() {
                    chosen = Some(Chosen::AddFolder);
                }
                let (save, cancel) = (t(lang, "save"), t(lang, "cancel"));
                let (w, at) = (button_width(ui, save).max(90.0), Pos2::new(rect.right() - 14.0, rect.bottom() - 46.0));
                // (the model is working in it)
                if panel_button(ui, at, w, "space-save", save, true, !(this && busy)).clicked() {
                    chosen = Some(Chosen::Save);
                }
                if panel_button(ui, at - Vec2::new(w + 8.0, 0.0), button_width(ui, cancel).max(90.0), "space-cancel", cancel, false, true).clicked() {
                    chosen = Some(Chosen::Edit(None));
                }
            });
            if edit != before {
                if let Some(p) = &mut self.spaces_panel {
                    p.edit = Some(edit);
                }
            }
            // (a click outside does not lose what was being changed)
            let _ = outside;
            false
        } else {
            const ROW: f32 = 52.0;
            const HEAD: f32 = 60.0;
            let (all, asking) = (&self.spaces.all, p.asking.clone());
            let here = self.space.as_ref().map(|s| s.id.clone());
            let height = HEAD + ROW * all.len().max(1) as f32 + 8.0;
            over(ctx, area, "chat-spaces", height, |ui, rect| {
                ui.painter().text(Pos2::new(rect.left() + 18.0, rect.top() + 30.0), Align2::LEFT_CENTER, t(lang, "spaces"), semibold(15.0), fg());
                let (add, leave) = (t(lang, "space_add"), t(lang, "space_leave"));
                let (w, at) = (button_width(ui, add), Pos2::new(rect.right() - 14.0, rect.top() + 14.0));
                if panel_button(ui, at, w, "space-new", add, true, !busy).on_hover_text(t(lang, "space_add_hint")).clicked() {
                    chosen = Some(Chosen::Add);
                }
                if here.is_some() && panel_button(ui, at - Vec2::new(w + 8.0, 0.0), button_width(ui, leave), "space-leave", leave, false, true).on_hover_text(t(lang, "space_leave_hint")).clicked() {
                    chosen = Some(Chosen::Leave);
                }
                if all.is_empty() {
                    let at = Pos2::new(rect.center().x, rect.top() + HEAD + ROW / 2.0 - 6.0);
                    ui.painter().text(at, Align2::CENTER_CENTER, t(lang, "space_none"), FontId::proportional(13.0), fg3());
                }
                let list = Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.top() + HEAD), rect.max - Vec2::splat(8.0));
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
                inner.spacing_mut().item_spacing.y = 2.0;
                egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(&mut inner, ROW - 2.0, all.len(), |ui, rows| {
                    for w in &all[rows] {
                        let open = here.as_deref() == Some(w.id.as_str());
                        if let Some(c) = space_row(ui, w, open, asking.as_deref() == Some(w.id.as_str()), busy, lang) {
                            chosen = Some(c);
                        }
                    }
                });
            })
        };
        let panel = |v: &mut Self, f: &dyn Fn(&mut Spaces)| {
            if let Some(p) = &mut v.spaces_panel {
                f(p);
            }
        };
        match chosen {
            Some(Chosen::Open(w)) => {
                self.refused = None;
                let write = w.write;
                if self.space.as_ref().is_none_or(|s| s.id != w.id) {
                    self.open_space(w, write);
                }
                self.spaces_panel = None;
            }
            Some(Chosen::Leave) => {
                self.leave_space();
                self.spaces_panel = None;
            }
            Some(Chosen::Add) => {
                self.refused = None;
                self.spaces_panel = None;
                self.choose_files(ctx, true);
            }
            Some(Chosen::Ask(id)) => panel(self, &|p| p.asking = id.clone()),
            Some(Chosen::Remove(id)) => {
                if let Err(e) = self.spaces.remove(&id) {
                    self.refused = Some(self.t("space_not_saved").replace("{error}", &e));
                }
                if self.space.as_ref().is_some_and(|s| s.id == id) {
                    self.leave_space();
                }
                panel(self, &|p| p.asking = None);
            }
            Some(Chosen::Edit(w)) => {
                self.refused = None;
                panel(self, &|p| (p.edit, p.asking) = (w.clone(), None));
            }
            Some(Chosen::AddFolder) => {
                self.refused = None;
                self.choose_folder_to_add(ctx);
            }
            Some(Chosen::Save) => {
                if let Some(w) = self.spaces_panel.as_mut().and_then(|p| p.edit.take()) {
                    self.save_space(w);
                }
            }
            None if outside => self.spaces_panel = None,
            None => return,
        }
        ctx.request_repaint();
    }

    // ------------------------------------------------------------------------------------------------ git

    /// Hears what git said, and asks it again when something may have changed.
    pub(super) fn follow_git(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        let had = std::mem::replace(&mut self.had_focus, focused);
        let came_back = focused && !had;
        let Some(folder) = &self.folder else {
            self.repo = None;
            return;
        };
        let paths = folder.paths();
        self.repo_at = self.repo_at.min(paths.len() - 1);
        let dir = PathBuf::from(&paths[self.repo_at]);
        if self.repo.as_ref().is_none_or(|r| r.dir != dir) {
            self.repo = Some(Repo::new(dir.clone()));
        }
        let Some(repo) = &mut self.repo else { return };
        let told = repo.told.lock().unwrap_or_else(|e| e.into_inner()).take();
        let mut result = None;
        if let Some(told) = told {
            (repo.state, result, repo.known) = (told.state, told.result, true);
        }
        if !repo.working.load(Ordering::SeqCst) {
            if let Some(work) = repo.next.take() {
                repo.ask(ctx, Some(work));
            }
        }
        let old = repo.asked.is_none_or(|t| t.elapsed() > EVERY);
        if (repo.asked.is_none() || self.repo_stale || came_back || (old && focused)) && repo.ask(ctx, None) {
            self.repo_stale = false;
        }
        if focused {
            ctx.request_repaint_after(EVERY);
        }
        match result {
            Some(Ok(Done::Confirm(request))) => {
                if !self.ctrl.config().ui.git_switch_from_subfolder {
                    self.refused = Some(self.t("git_switch_blocked").into());
                } else if self.question.is_none() && !self.busy() {
                    self.question = Some(Question::Switch(dir, request));
                }
            }
            Some(Ok(done)) => {
                if done == Done::Committed {
                    self.commit = Commit::default();
                    self.tip = Some("git_committed");
                }
                self.tree.stale();
            }
            Some(Err(why)) => self.refused = Some(self.git_says(&why)),
            None => {}
        }
    }

    /// The usual reasons in other words, and the last lines of the rest.
    fn git_says(&self, why: &str) -> String {
        if why.contains("tell me who you are") {
            return self.t("git_who").into();
        }
        if why.contains("would be overwritten by checkout") {
            return self.t("git_would_lose").into();
        }
        let lines: Vec<&str> = why.lines().filter(|l| !l.trim().is_empty() && !l.starts_with("hint:")).collect();
        format!("Git: {}", lines[lines.len().saturating_sub(4)..].join("\n"))
    }

    fn start_git(&mut self, ctx: &egui::Context) {
        let branch = self.ctrl.config().ui.git_branch;
        self.git_do(ctx, move |dir| git::init(dir, &branch).map(|_| Done::Started));
    }

    fn git_do(&mut self, ctx: &egui::Context, work: impl FnOnce(&std::path::Path) -> Result<Done, String> + Send + 'static) {
        (self.refused, self.tip) = (None, None);
        if let Some(repo) = &mut self.repo {
            repo.ask(ctx, Some(Box::new(work)));
        }
    }

    /// What will be in the commit, and its message.
    pub(super) fn show_commit(&mut self, ctx: &egui::Context, area: Rect) {
        let Some(state) = self.repo.as_ref().map(|r| r.state.clone()).filter(|_| self.commit.open) else { return };
        const ROW: f32 = 24.0;
        let lang = self.server.lang;
        let height = 64.0 + ROW * state.changes.len().min(8) as f32 + 98.0;
        let mut text = std::mem::take(&mut self.commit.text);
        let focus = std::mem::take(&mut self.commit.focus);
        let can = !self.busy() && !state.changes.is_empty();
        let (mut go, mut cancel) = (false, false);
        let outside = over(ctx, area, "chat-commit", height, |ui, rect| {
            let (left, width) = (rect.left() + 18.0, rect.width() - 36.0);
            let title = t(lang, "git_commit_in").replace("{branch}", &state.branch);
            line(ui, Pos2::new(left, rect.top() + 28.0), &title, semibold(15.0), fg(), width - 90.0);
            let n = state.changes.len();
            let count = if n == 1 { t(lang, "git_changes_1").to_string() } else { t(lang, "git_changes").replace("{n}", &n.to_string()) };
            ui.painter().text(Pos2::new(left + width, rect.top() + 28.0), Align2::RIGHT_CENTER, count, FontId::proportional(12.0), fg3());
            let list = Rect::from_min_max(Pos2::new(left, rect.top() + 50.0), Pos2::new(left + width, rect.bottom() - 98.0));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
            inner.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(&mut inner, ROW, n, |ui, rows| {
                for (kind, path) in &state.changes[rows] {
                    let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::hover());
                    let (letter, color) = match kind {
                        'N' => (t(lang, "folder_new_letter"), changes::added()),
                        'D' => (t(lang, "git_gone_letter"), error_color()),
                        '!' => ("!", error_color()),
                        _ => (t(lang, "folder_changed_letter"), changes::removed()),
                    };
                    ui.painter().text(Pos2::new(row.left() + 6.0, row.center().y), Align2::CENTER_CENTER, letter, semibold(11.5), color);
                    line(ui, Pos2::new(row.left() + 20.0, row.center().y), path, FontId::proportional(12.5), fg2(), row.width() - 26.0);
                    resp.on_hover_text(path);
                }
            });
            let place = Rect::from_min_size(Pos2::new(left, rect.bottom() - 88.0), Vec2::new(width, 30.0));
            let resp = field(ui, place, "commit-message", &mut text, t(lang, "git_message"));
            if focus {
                resp.request_focus();
            }
            let ready = can && !text.trim().is_empty();
            go = ready && resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let at = Pos2::new(rect.right() - 14.0, rect.bottom() - 46.0);
            go |= panel_button(ui, at, 90.0, "commit-go", t(lang, "git_commit"), true, ready).clicked();
            cancel = panel_button(ui, at - Vec2::new(98.0, 0.0), 90.0, "commit-cancel", t(lang, "cancel"), false, true).clicked();
        });
        self.commit.text = text;
        if go {
            // (the text stays until git has taken it)
            let message = self.commit.text.clone();
            self.commit.open = false;
            self.git_do(ctx, move |dir| git::commit(dir, &message).map(|_| Done::Committed));
        } else if cancel || outside {
            self.commit.open = false;
        } else {
            return;
        }
        ctx.request_repaint();
    }

    /// The name of the branch, and what can be done with it.
    fn git_button(&mut self, ui: &mut Ui, width: f32) {
        let Some(repo) = &self.repo else { return };
        if !repo.known {
            return;
        }
        let lang = self.server.lang;
        let state = repo.state.clone();
        let labels = self.folder.as_ref().map(Folder::labels).unwrap_or_default();
        let several = labels.len() > 1;
        let ready = state.kind == Kind::Ready;
        let name = if ready { state.branch.as_str() } else { "git" };
        let color = if ready && !state.changes.is_empty() { accent() } else { fg2() };
        let hint = match &state.kind {
            Kind::Missing => t(lang, "git_missing").to_string(),
            Kind::None => t(lang, "git_start_hint").to_string(),
            Kind::Broken(why) => self.git_says(why),
            Kind::Ready if state.changes.is_empty() => format!("{}\n{}", state.branch, t(lang, "git_clean")),
            Kind::Ready => format!("{}\n{}", state.branch, t(lang, "git_dirty").replace("{n}", &state.changes.len().to_string())),
        };
        let shown = short(ui, name, width);
        let resp = text_button(ui, &shown, color).on_hover_text(hint);
        let ctx = ui.ctx().clone();
        let menu = egui::Id::new("chat-git");
        if resp.clicked() {
            match &state.kind {
                Kind::None if !several => {
                    self.start_git(&ctx);
                }
                Kind::Missing => self.refused = Some(t(lang, "git_missing").into()),
                Kind::Broken(why) if !several => self.refused = Some(self.git_says(why)),
                _ => ui.memory_mut(|m| m.toggle_popup(menu)),
            }
        }
        let busy = self.busy();
        let (mut at, mut start, mut commit, mut copy, mut switch) = (None, false, false, false, None);
        egui::popup_above_or_below_widget(ui, menu, &resp, egui::AboveOrBelow::Above, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(230.0);
            let title = |ui: &mut Ui, key: &str| {
                ui.horizontal(|ui| {
                    ui.add_space(ui.spacing().button_padding.x);
                    ui.add(egui::Label::new(RichText::new(t(lang, key)).size(11.5).color(fg3())).selectable(false));
                });
            };
            if several {
                title(ui, "space_folders");
                for (i, label) in labels.iter().enumerate() {
                    if ui.selectable_label(i == self.repo_at, label).clicked() {
                        at = Some(i);
                    }
                }
                ui.separator();
            }
            if state.kind == Kind::None {
                start = ui.selectable_label(false, t(lang, "git_start")).clicked();
            }
            if !ready {
                return;
            }
            // (a commit outside any branch is easily lost; and not while the model writes)
            let can = !busy && !state.changes.is_empty() && !state.detached;
            let text = if state.changes.is_empty() { t(lang, "git_nothing").to_string() } else { format!("{} ({})", t(lang, "git_commit_menu"), state.changes.len()) };
            commit = ui.add_enabled(can, egui::SelectableLabel::new(false, text)).clicked();
            copy = ui.selectable_label(false, t(lang, "git_copy")).clicked();
            let others: Vec<&String> = state.branches.iter().filter(|b| **b != state.branch).collect();
            if !others.is_empty() {
                ui.separator();
                title(ui, "git_switch");
                egui::ScrollArea::vertical().max_height(170.0).show(ui, |ui| {
                    for b in others {
                        if ui.add_enabled(!busy, egui::SelectableLabel::new(false, short(ui, b, 240.0))).on_hover_text(b).clicked() {
                            switch = Some(b.clone());
                        }
                    }
                });
            }
        });
        if let Some(i) = at {
            (self.repo_at, self.commit) = (i, Commit::default());
            ctx.request_repaint();
        } else if start {
            self.start_git(&ctx);
        } else if commit {
            self.close_panels();
            (self.commit.open, self.commit.focus) = (true, true);
        } else if copy {
            crate::ui::copy(&ctx, &state.branch);
        } else if let Some(branch) = switch {
            self.switch_branch(&ctx, branch, None);
        }
    }

    pub(super) fn switch_branch(&mut self, ctx: &egui::Context, branch: String, confirmed: Option<git::Confirmation>) {
        self.git_do(ctx, move |dir| git::switch(dir, &branch, confirmed.as_ref()).map(|ask| ask.map_or(Done::Switched, Done::Confirm)));
    }

    // ------------------------------------------------------------------------------------------------ the line

    pub(super) fn bottom_line(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_height(26.0);
            ui.spacing_mut().item_spacing.x = 0.0;
            let row = ui.max_rect();
            let mut right = ui.new_child(egui::UiBuilder::new().id_salt("chat-right").max_rect(row).layout(Layout::right_to_left(Align::Center)));
            right.add_space(2.0);
            if let Some(speed) = self.speed {
                let text = RichText::new(format!("{speed:.0} tok/s")).size(12.5).color(if self.running.is_some() { accent() } else { fg3() });
                right.add(egui::Label::new(text).selectable(false));
                right.add_space(GAP);
            }
            self.effort_menu(&mut right);
            let end = right.min_rect().left() - GAP;

            ui.add_space(14.0); // in line with the text of the field
            if text_button(ui, self.t("chat_history"), if self.panel.is_some() { accent() } else { fg2() }).clicked() {
                let open = self.panel.is_some();
                self.close_panels();
                self.panel = (!open).then(|| self.saved_chats());
            }
            ui.add_space(GAP);
            let name = self.space.as_ref().map_or_else(|| self.t("space").to_string(), |s| s.name.clone());
            let size = |t: &str| ui.painter().layout_no_wrap(t.into(), FontId::proportional(12.5), fg()).size().x;
            let branch = self.repo.as_ref().filter(|r| r.known).map_or(0.0, |r| size(if r.state.kind == Kind::Ready { &r.state.branch } else { "git" }) + GAP);
            // when both do not fit, the one that needs less keeps all of it
            let room = (end - ui.cursor().left()).max(40.0);
            let mine = size(&name).min((room - branch).max(room * 0.5)).min(room);
            let shown = short(ui, &name, mine);
            let color = if self.space.is_some() || self.spaces_panel.is_some() { accent() } else { fg2() };
            let hint = match (&self.space, &self.folder) {
                (Some(_), Some(f)) => format!("{name}\n{}", f.paths().join("\n")),
                _ => self.t("space_hint").into(),
            };
            if text_button(ui, &shown, color).on_hover_text(hint).clicked() {
                let open = self.spaces_panel.is_some();
                self.close_panels();
                self.spaces_panel = (!open).then(Spaces::default);
            }
            ui.add_space(GAP);
            let left = end - ui.cursor().left();
            if left > 20.0 {
                self.git_button(ui, left);
            }
        });
    }

    // ------------------------------------------------------------------------------------------------ questions

    /// Basalt starts again with another model or context. If there is a conversation that would be noticed in it, asks first.
    pub(super) fn use_model(&mut self, ctx: &egui::Context, path: String, context: u64, another: bool) {
        self.models = None;
        let texts: Vec<(bool, &str)> = self.messages.iter().map(|m| (m.mine, m.text.as_str())).collect();
        let used = if self.used > 0 { self.used } else { guess(&texts) };
        let full = context > 0 && used as f64 >= context as f64 * ALMOST;
        if self.messages.is_empty() || !(another || full) {
            return self.start_with(ctx, path, context);
        }
        self.question = Some(Question::Model { path, context, used });
    }

    fn start_with(&mut self, ctx: &egui::Context, path: String, context: u64) {
        self.finish();
        self.summary = None;
        self.wants = Some(Want::Use(path, context));
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    /// Each file becomes a new chat if it fits in the context; if it only just does, it asks first.
    pub(super) fn import(&mut self, ctx: &egui::Context, files: Vec<Imported>) {
        let (mut wrong, lang) = (vec![], self.server.lang);
        let total = self.server.context.filter(|t| *t > 0);
        self.panel = None;
        for f in files {
            let Some(messages) = &f.messages else {
                wrong.push(self.t("chat_not_imported").replace("{file}", &f.file));
                continue;
            };
            match total {
                Some(total) if f.used > total => {
                    let text = self.t("chat_import_over").replace("{file}", &f.file);
                    wrong.push(text.replace("{used}", &tokens(f.used, lang)).replace("{total}", &tokens(total, lang)));
                }
                Some(total) if f.used as f64 >= total as f64 * ALMOST => self.waiting.push(f),
                _ => {
                    let messages = messages.clone();
                    self.take_in(ctx, messages, f.used);
                }
            }
        }
        if !wrong.is_empty() {
            self.refused = Some(wrong.join("\n"));
        }
        self.ask_next();
    }

    fn ask_next(&mut self) {
        if self.question.is_none() && !self.waiting.is_empty() {
            self.question = Some(Question::Import(self.waiting.remove(0)));
        }
    }

    fn take_in(&mut self, ctx: &egui::Context, messages: Vec<Saved>, used: u64) {
        self.leave_incognito();
        (self.folder, self.space) = (None, None);
        self.new_chat();
        self.show_saved(ctx, messages);
        (self.used, self.used_before) = (used, used);
        self.store();
        self.tip = Some("chat_imported");
    }

    pub(super) fn show_question(&mut self, ctx: &egui::Context, area: Rect) {
        let Some(question) = &self.question else { return };
        let lang = self.server.lang;
        let part = |used: u64, total: u64| percent(used, total).unwrap_or_default();
        let fill = |key: &str, used: u64, total: u64| t(lang, key).replace("{used}", &tokens(used, lang)).replace("{total}", &tokens(total, lang)).replace("{part}", &part(used, total));
        // title, text, the main button and whether it can be used, and the other one
        let (title, text, main, can, other) = match question {
            Question::Switch(_, request) => {
                let text = t(lang, "git_switch_confirm").replace("{root}", &request.root).replacen("{branch}", &request.branch, 1);
                let title = t(lang, "git_switch");
                (title.to_string(), text, title, !self.busy(), t(lang, "cancel"))
            }
            Question::Model { context, used, .. } => {
                let fits = used <= context;
                let key = match () {
                    _ if !fits => "chat_keep_over",
                    _ if *used as f64 >= *context as f64 * ALMOST => "chat_keep_tight",
                    _ => "chat_keep_text",
                };
                (t(lang, "chat_keep_title").to_string(), fill(key, *used, *context), t(lang, "chat_keep"), fits, t(lang, "chat_keep_new"))
            }
            Question::Import(f) => {
                let total = self.server.context.unwrap_or(0);
                (t(lang, "chat_import_title").to_string(), fill("chat_import_tight", f.used, total).replace("{file}", &f.file), t(lang, "chat_import"), true, t(lang, "cancel"))
            }
        };
        let (mut yes, mut no) = (false, false);
        let width = area.width() - 2.0 * MARGIN - 36.0;
        let body = written(&text, FontId::proportional(13.0), fg2(), width);
        let body = ctx.fonts(|f| f.layout_job(body));
        let outside = over(ctx, area, "chat-question", 108.0 + body.size().y, |ui, rect| {
            let left = rect.left() + 18.0;
            ui.painter().text(Pos2::new(left, rect.top() + 28.0), Align2::LEFT_CENTER, title, semibold(15.0), fg());
            ui.painter().galley(Pos2::new(left, rect.top() + 48.0), body, fg2());
            let at = Pos2::new(rect.right() - 14.0, rect.bottom() - 46.0);
            let w = button_width(ui, main);
            yes = panel_button(ui, at, w, "question-yes", main, can, can).clicked();
            no = panel_button(ui, at - Vec2::new(w + 8.0, 0.0), button_width(ui, other), "question-no", other, !can, true).clicked();
        });
        if !(yes || no || outside) {
            return;
        }
        match self.question.take() {
            Some(Question::Switch(dir, request)) if yes && self.repo.as_ref().is_some_and(|r| r.dir == dir) && self.ctrl.config().ui.git_switch_from_subfolder => {
                self.switch_branch(ctx, request.branch.clone(), Some(request));
            }
            Some(Question::Model { path, context, .. }) if yes || no => {
                if no {
                    self.new_chat();
                }
                self.start_with(ctx, path, context);
            }
            Some(Question::Import(f)) if yes => self.take_in(ctx, f.messages.unwrap_or_default(), f.used),
            _ => {}
        }
        self.ask_next();
        ctx.request_repaint();
    }
}

fn space_row(ui: &mut Ui, w: &Workspace, open: bool, asking: bool, busy: bool, lang: Lang) -> Option<Chosen> {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.0), Sense::click());
    let mut chosen = None;
    let over = ui.rect_contains_pointer(rect);
    if over || asking {
        ui.painter().rect_filled(rect, 7.0, raised());
    }
    if open {
        ui.painter().rect_filled(Rect::from_min_size(rect.min + Vec2::new(0.0, 14.0), Vec2::new(3.0, 22.0)), 1.5, accent());
    }
    let mut end = rect.right() - 12.0;
    if asking || over {
        let place = Rect::from_min_max(Pos2::new(rect.right() - 190.0, rect.top()), Pos2::new(rect.right() - 12.0, rect.bottom()));
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(&w.id).max_rect(place).layout(Layout::right_to_left(Align::Center)));
        ui.spacing_mut().item_spacing.x = 14.0;
        if asking {
            if text_button(&mut ui, t(lang, "no"), fg2()).clicked() {
                chosen = Some(Chosen::Ask(None));
            }
            if text_button(&mut ui, t(lang, "yes"), error_color()).clicked() {
                chosen = Some(Chosen::Remove(w.id.clone()));
            }
            ui.add(egui::Label::new(RichText::new(t(lang, "space_remove")).size(12.5).color(fg2())).selectable(false)).on_hover_text(t(lang, "space_remove_hint"));
        } else {
            let (place, x) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
            tree::cross(&ui, place.center(), if x.hovered() { accent() } else { fg2() });
            if x.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(t(lang, "space_remove_hint")).clicked() {
                chosen = Some(Chosen::Ask(Some(w.id.clone())));
            }
            if text_button(&mut ui, t(lang, "space_change"), fg2()).clicked() {
                chosen = Some(Chosen::Edit(Some(w.clone())));
            }
        }
        end = ui.min_rect().left() - 10.0;
    }
    let (left, width) = (rect.left() + 12.0, end - rect.left() - 12.0);
    line(ui, Pos2::new(left, rect.top() + 17.0), &w.name, FontId::proportional(13.5), fg(), width);
    line(ui, Pos2::new(left, rect.top() + 35.0), &w.folders.join("  ·  "), FontId::proportional(11.5), fg3(), width);
    let resp = if asking || busy { resp } else { resp.on_hover_text(w.folders.join("\n")).on_hover_cursor(CursorIcon::PointingHand) };
    if chosen.is_none() && !asking && !busy && resp.clicked() {
        chosen = Some(Chosen::Open(w.clone()));
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_length_of_a_chat_nobody_can_count() {
        assert_eq!(guess(&[]), 0);
        let text = "a".repeat(3300);
        assert_eq!(guess(&[(true, &text), (false, &text)]), 2010);
    }
}
