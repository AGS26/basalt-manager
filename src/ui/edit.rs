//! A file of the folder, in the place of the changes: to read it and for small corrections by hand.

use super::changes::{self, Lines, ROW};
use super::*;
use crate::folder::{Change, Locked, NotCopied, NotSaved, Opened, Shape, Unreadable};
use std::time::SystemTime;

/// How often the file is looked at, in case somebody else changes it.
const EVERY: Duration = Duration::from_secs(1);
/// What the texts to go back to can take.
const UNDO: usize = 8 << 20;

pub(super) fn field() -> egui::Id {
    egui::Id::new("chat-file")
}

/// What was going to happen, and waits until it is known what to do with what is not saved.
pub(super) enum Next {
    Close,
    Open(String),
    See(Arc<Change>),
    Window,
    /// The whole app was going to close: the user will do it again.
    Nothing,
}

/// What somebody else did with the file while it was open.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Others {
    Changed,
    Gone,
}

/// Save a copy, after a save that kept the file as it was.
#[derive(Clone, Debug, PartialEq)]
enum Copying {
    /// The name being written beside the original, and why the last try did not work.
    Naming { name: String, problem: Option<NotCopied>, focus: bool },
    /// Where the copy went. What is written stays here, unsaved.
    Done(String),
    /// The copy no longer has what is written here, so it is not opened.
    Differs(String),
}

pub(super) struct Editor {
    folder: Folder,
    pub path: String,
    full: Option<PathBuf>,
    pub text: String,
    saved: String,
    shape: Shape,
    print: u64,
    /// It can only be read: why, and what it has.
    locked: Option<(Locked, Lines)>,
    others: Option<Others>,
    /// Why it could not be saved.
    problem: Option<NotSaved>,
    next: Option<Next>,
    /// When the disk was looked at, and how the file was.
    pub(super) looked: Instant,
    about: Option<(SystemTime, u64)>,
    /// The text is another one: nothing to go back to.
    fresh: bool,
    /// Line to begin at, with the cursor there.
    go_to: Option<usize>,
    /// The keyboard was here in the last frame.
    pub keyboard: bool,
    copy: Option<Copying>,
    /// A copy was just written: the tree and git look again.
    made: bool,
}

fn about(path: &std::path::Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

impl Editor {
    pub fn open(folder: &Folder, path: &str, line: Option<usize>) -> Result<Self, Unreadable> {
        let full = folder.full_path(path);
        // (before reading it: a change in between is seen later)
        let about = full.as_deref().and_then(about);
        let file = folder.open_file(path)?;
        let mut e = Editor {
            folder: folder.clone(),
            path: path.into(),
            full,
            text: String::new(),
            saved: String::new(),
            shape: Shape::default(),
            print: 0,
            locked: None,
            others: None,
            problem: None,
            next: None,
            looked: Instant::now(),
            about,
            fresh: true,
            go_to: line,
            keyboard: false,
            copy: None,
            made: false,
        };
        e.take(file);
        Ok(e)
    }

    fn take(&mut self, file: Opened) {
        self.locked = file.locked.map(|why| (why, Lines::of(&file.text)));
        // (what can only be read is already in its lines)
        self.text = if self.locked.is_some() { String::new() } else { file.text };
        self.saved = self.text.clone();
        (self.shape, self.print, self.others, self.problem, self.fresh) = (file.shape, file.print, None, None, true);
    }

    fn written(&self) -> bool {
        self.locked.is_none() && self.text != self.saved
    }

    fn uncertain(&self) -> bool {
        self.problem == Some(NotSaved::Uncertain)
    }

    /// Closing it would lose something: what is written, or the only copy there is of it.
    pub fn unsaved(&self) -> bool {
        self.uncertain() || self.written() || (self.locked.is_none() && self.others.is_some())
    }

    /// Whether it is of these folders, and not of others that there were before.
    fn is_of(&self, folder: Option<&Folder>) -> bool {
        folder.is_some_and(|f| f.paths() == self.folder.paths())
    }

    /// What the disk has now. What is not saved is never lost because of it.
    fn look(&mut self) {
        self.looked = Instant::now();
        let now = self.full.as_deref().and_then(about);
        if now == self.about {
            return;
        }
        match self.folder.open_file(&self.path) {
            Ok(file) if file.print == self.print => self.others = None,
            Ok(file) if !self.written() && !self.uncertain() => self.take(file),
            Ok(_) => self.others = Some(Others::Changed),
            Err(_) if now.is_none() && self.locked.is_some() => self.next = Some(Next::Close),
            Err(_) if now.is_none() => self.others = Some(Others::Gone),
            Err(_) if self.written() || self.uncertain() => self.others = Some(Others::Changed),
            Err(_) => return, // somebody may be writing it: another time
        }
        self.about = now;
    }

    /// `over`: whatever there is in the disk.
    fn save(&mut self, over: bool) -> bool {
        match self.folder.save_file(&self.path, &self.text, self.shape, (!over).then_some(self.print)) {
            Ok(print) => {
                self.print = print;
                self.saved.clone_from(&self.text);
                self.about = self.full.as_deref().and_then(about);
                (self.others, self.problem) = (None, None);
                return true;
            }
            Err(NotSaved::Changed) => (self.others, self.problem) = (Some(Others::Changed), None),
            Err(NotSaved::Gone) => (self.others, self.problem) = (Some(Others::Gone), None),
            Err(e) => (self.others, self.problem) = (None, Some(e)),
        }
        false
    }

    /// Back to what the disk has.
    fn discard(&mut self) {
        let now = self.full.as_deref().and_then(about);
        match self.folder.open_file(&self.path) {
            Ok(file) => {
                self.about = now;
                self.take(file);
            }
            // it is not there: nothing to show
            Err(_) => {
                (self.others, self.problem) = (None, None);
                self.text.clone_from(&self.saved);
                if matches!(self.next, None | Some(Next::Nothing)) {
                    self.next = Some(Next::Close);
                }
            }
        }
    }

    // A disk poll cannot confirm publication or cleanup. Keep tracking conflicts
    // but do not offer to overwrite or discard the draft until review.
    fn reviewed(&mut self) {
        self.look();
        self.problem = None;
    }

    /// The save was refused before anything was written, for a reason a private copy can get around.
    fn can_copy(&self) -> bool {
        let kept = match self.problem {
            Some(NotSaved::Access | NotSaved::Metadata) => true,
            #[cfg(windows)]
            Some(NotSaved::Attributes | NotSaved::Indexing) => true,
            _ => false,
        };
        kept && self.others.is_none() && self.locked.is_none()
    }

    fn start_copy(&mut self, lang: Lang) {
        self.copy = Some(Copying::Naming { name: copy_name(&self.path, lang), problem: None, focus: true });
    }

    /// Where the copy goes inside the folders, for its name.
    fn copy_path(&self, name: &str) -> String {
        match self.path.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/{name}"),
            None => name.to_string(),
        }
    }

    fn make_copy(&mut self) {
        let Some(Copying::Naming { name, .. }) = &self.copy else { return };
        let name = name.trim().to_string();
        match self.folder.save_copy(&self.path, &name, &self.text, self.shape, self.print) {
            Ok(path) => {
                // The original keeps what is written here, unsaved. Whatever was going to happen waits for another answer.
                (self.copy, self.problem, self.next, self.made) = (Some(Copying::Done(path)), None, None, true);
            }
            Err(NotCopied::Changed) => (self.copy, self.others) = (None, Some(Others::Changed)),
            Err(e) => {
                self.made |= e == NotCopied::Uncertain;
                if let Some(Copying::Naming { problem, focus, .. }) = &mut self.copy {
                    (*problem, *focus) = (Some(e), true);
                }
            }
        }
    }

    /// Only if the copy still has exactly what is written here: then nothing is lost by leaving the original.
    fn open_copy(&mut self) {
        let Some(Copying::Done(path)) = self.copy.clone() else { return };
        match self.folder.open_file(&path) {
            Ok(file) if file.locked.is_none() && file.text == self.text => {
                self.discard();
                (self.copy, self.next) = (None, Some(Next::Open(path)));
            }
            _ => self.copy = Some(Copying::Differs(path)),
        }
    }

    /// For `--snapshot`: a save refused for attached data, then Save a copy and where it went.
    pub(super) fn demo(&mut self, how: &str, lang: Lang) {
        self.problem = Some(NotSaved::Metadata);
        match how {
            "-copy" => self.start_copy(lang),
            "-copied" => (self.problem, self.copy) = (None, Some(Copying::Done(self.copy_path(&copy_name(&self.path, lang))))),
            _ => {}
        }
    }

    /// Save a copy, in the place of the other questions. Returns the height it takes.
    fn copy_bar(&mut self, ui: &mut Ui, rect: Rect, lang: Lang) -> f32 {
        let Some(copy) = self.copy.clone() else { return 0.0 };
        let place = Rect::from_min_max(rect.min + Vec2::new(MARGIN, 4.0), rect.max - Vec2::new(MARGIN, 0.0));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt("file-copy").layout(Layout::top_down(Align::Min)));
        let mut done = None;
        let label = |ui: &mut Ui, text: &str, color: Color32| {
            ui.add(egui::Label::new(RichText::new(text).size(13.0).color(color)).selectable(false).wrap());
        };
        card(false).inner_margin(egui::Margin { left: 12, right: 12, top: 10, bottom: 10 }).show(&mut inner, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 8.0);
            let buttons: &[(&str, char)] = match copy {
                Copying::Naming { mut name, problem, focus } => {
                    let question = match self.path.rsplit_once('/') {
                        Some((dir, _)) => t(lang, "file_copy_where_in").replace("{dir}", &format!("{dir}/")),
                        None => t(lang, "file_copy_where").to_string(),
                    };
                    label(ui, &question, fg());
                    let id = egui::Id::new("file-copy-name");
                    let field = ui.add(egui::TextEdit::singleline(&mut name).id(id).font(FontId::proportional(13.0)).desired_width(f32::INFINITY));
                    if focus {
                        field.request_focus();
                    }
                    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        done = Some('k');
                    }
                    if field.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                        done = Some('c');
                    }
                    if let Some(problem) = problem {
                        let text = match problem {
                            NotCopied::Collision => t(lang, "file_copy_collision").to_string(),
                            NotCopied::Name => t(lang, "file_copy_name").to_string(),
                            NotCopied::Metadata => t(lang, "file_copy_metadata").to_string(),
                            NotCopied::Unsafe => t(lang, "file_copy_unsafe").to_string(),
                            NotCopied::Uncertain => t(lang, "file_copy_uncertain").replace("{path}", &self.copy_path(name.trim())),
                            NotCopied::Changed | NotCopied::Failed => t(lang, "file_copy_failed").to_string(),
                        };
                        label(ui, &text, error_color());
                    }
                    self.copy = Some(Copying::Naming { name, problem, focus: false });
                    &[("file_copy_confirm", 'k'), ("cancel", 'c')]
                }
                Copying::Done(path) => {
                    label(ui, &t(lang, "file_copy_done").replace("{path}", &path), fg());
                    &[("file_copy_open", 'o'), ("file_copy_stay", 'c')]
                }
                Copying::Differs(_) => {
                    label(ui, t(lang, "file_copy_differs"), error_color());
                    &[("file_copy_stay", 'c')]
                }
            };
            ui.horizontal_wrapped(|ui| {
                for (key, what) in buttons {
                    if small_button(ui, t(lang, key), true).clicked() {
                        done = Some(*what);
                    }
                }
                if matches!(self.copy, Some(Copying::Naming { .. })) {
                    help_button(ui, "file-copy", t(lang, "file_save_copy"), t(lang, "file_copy_help"), 300.0);
                }
            });
        });
        match done {
            Some('k') => self.make_copy(),
            Some('o') => self.open_copy(),
            Some(_) => self.copy = None,
            None => {}
        }
        if done.is_some() {
            ui.ctx().request_repaint();
        }
        inner.min_rect().height() + 8.0
    }

    /// What there is to decide, over the text. Returns how much it takes, and whether it was saved.
    fn bar(&mut self, ui: &mut Ui, rect: Rect, lang: Lang) -> (f32, bool) {
        // A change by somebody else, or a save that could not be confirmed, comes before any copy.
        if self.others.is_some() || self.uncertain() {
            self.copy = None;
        }
        if self.copy.is_some() {
            return (self.copy_bar(ui, rect, lang), false);
        }
        let text = match (self.others, self.problem) {
            (_, Some(NotSaved::Uncertain)) => t(lang, "file_uncertain"),
            (Some(Others::Changed), _) => t(lang, "file_changed"),
            (Some(Others::Gone), _) => t(lang, "file_gone"),
            (_, Some(NotSaved::CannotOpen)) => t(lang, "file_save_denied"),
            #[cfg(windows)]
            (_, Some(NotSaved::Attributes)) => t(lang, "file_save_attributes"),
            (_, Some(NotSaved::Access)) => t(lang, "file_save_access"),
            (_, Some(NotSaved::Metadata)) => t(lang, "file_save_metadata"),
            #[cfg(windows)]
            (_, Some(NotSaved::Indexing)) => t(lang, "file_save_indexing"),
            (_, Some(NotSaved::Linked)) => t(lang, "file_locked_linked"),
            (_, Some(_)) => t(lang, "file_not_saved"),
            _ if self.next.is_some() => t(lang, "file_unsaved"),
            _ => return (0.0, false),
        };
        let buttons: &[(&str, char)] = match (self.others, self.next.is_some()) {
            (None, false) if self.can_copy() => &[("file_retry", 's'), ("file_save_copy", 'k')],
            (None, true) if self.can_copy() => &[("file_retry", 's'), ("file_save_copy", 'k'), ("file_do_not_save", 'd'), ("cancel", 'c')],
            (_, false) if self.uncertain() => &[("file_reviewed", 'r')],
            (_, true) if self.uncertain() => &[("file_reviewed", 'r'), ("cancel", 'c')],
            (Some(Others::Gone), false) => &[("file_save_again", 's'), ("file_close", 'd')],
            (Some(Others::Changed), false) => &[("file_keep_mine", 's'), ("file_load_new", 'd')],
            (None, false) => &[("file_retry", 's')],
            (Some(Others::Gone), true) => &[("file_save_again", 's'), ("file_do_not_save", 'd'), ("cancel", 'c')],
            (Some(Others::Changed), true) => &[("file_keep_mine", 's'), ("file_do_not_save", 'd'), ("cancel", 'c')],
            (None, true) => &[("save", 's'), ("file_do_not_save", 'd'), ("cancel", 'c')],
        };
        let place = Rect::from_min_max(rect.min + Vec2::new(MARGIN, 4.0), rect.max - Vec2::new(MARGIN, 0.0));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt("file-bar").layout(Layout::top_down(Align::Min)));
        let mut done = None;
        card(false).inner_margin(egui::Margin { left: 12, right: 12, top: 10, bottom: 10 }).show(&mut inner, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 8.0);
            let color = if self.uncertain() || (self.problem.is_some() && self.others.is_none()) { error_color() } else { fg() };
            ui.add(egui::Label::new(RichText::new(text).size(13.0).color(color)).selectable(false).wrap());
            ui.horizontal_wrapped(|ui| {
                for (key, what) in buttons {
                    if small_button(ui, t(lang, key), true).clicked() {
                        done = Some(*what);
                    }
                }
            });
        });
        let mut saved = false;
        match done {
            Some('r') => self.reviewed(),
            Some('k') => self.start_copy(lang),
            Some('s') => saved = self.save(self.others.is_some()),
            Some('d') => self.discard(),
            Some(_) => self.next = None,
            None => {}
        }
        if done.is_some() {
            ui.ctx().request_repaint();
        }
        (inner.min_rect().height() + 8.0, saved)
    }

    /// `undoable`: the model has changed it, and that can still be undone. Returns whether it was saved, and whether to close it.
    fn show(&mut self, ui: &mut Ui, rect: Rect, undoable: bool, lang: Lang) -> (bool, bool) {
        let ctx = ui.ctx().clone();
        if self.looked.elapsed() >= EVERY {
            self.look();
        }
        ctx.request_repaint_after(EVERY);
        if self.fresh {
            let mut state = egui::text_edit::TextEditState::default();
            let settings = egui::util::undoer::Settings { max_undos: (UNDO / self.text.len().max(1)).clamp(10, 100), ..Default::default() };
            state.set_undoer(egui::util::undoer::Undoer::with_settings(settings));
            state.store(&ctx, field());
            fonts_for(&ctx, &self.text);
            self.fresh = false;
        }
        let dirty = self.unsaved();
        let (head, mut right, closed) = changes::paper(ui, rect, "file", t(lang, "file_close"));
        let mut saved = false;
        if let Some((why, _)) = &self.locked {
            let hint = match why {
                Locked::Shape => "file_locked_shape",
                Locked::Size => "file_locked_size",
                Locked::Own => "file_locked_own",
                Locked::Linked => "file_locked_linked",
            };
            let label = egui::Label::new(RichText::new(t(lang, "file_read_only")).size(12.5).color(fg3())).selectable(false);
            right.add(label).on_hover_text(t(lang, hint));
        } else {
            let keys = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S);
            let can_save = dirty && !self.uncertain();
            let mut save = ctx.input_mut(|i| i.consume_shortcut(&keys)) && can_save;
            if can_save {
                let hint = if undoable { format!("Ctrl+S\n{}", t(lang, "file_save_hint")) } else { "Ctrl+S".into() };
                if text_button(&mut right, t(lang, "save"), accent()).on_hover_text(hint).clicked() {
                    save = true;
                    ctx.memory_mut(|m| m.request_focus(field()));
                }
            }
            if save {
                saved = self.save(false);
                ctx.request_repaint();
            }
        }
        let end = changes::title(ui, head, right.min_rect().left() - 14.0 - if dirty { 14.0 } else { 0.0 }, &self.path);
        if dirty {
            ui.painter().circle_filled(Pos2::new(end + 10.0, head.center().y + 1.0), 3.0, accent());
        }

        let mut list = Rect::from_min_max(Pos2::new(rect.left() + 1.0, head.bottom() + 4.0), rect.max - Vec2::new(2.0, 2.0));
        let (height, kept) = self.bar(ui, Rect::from_min_max(Pos2::new(rect.left(), head.bottom()), rect.max), lang);
        saved |= kept;
        list.min.y += height;
        if let Some((_, lines)) = &mut self.locked {
            lines.show(ui, list, ("file-lines", &self.path), lang);
            self.keyboard = false;
        } else {
            self.write(ui, list);
        }
        (saved, closed)
    }

    fn write(&mut self, ui: &mut Ui, list: Rect) {
        let ctx = ui.ctx().clone();
        // Escape is not for what the model is doing: at most, for the question there is here
        if self.keyboard && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.next = None;
            ctx.memory_mut(|m| m.request_focus(field())); // (egui takes it away)
        }
        let is_tab = |e: &egui::Event| matches!(e, egui::Event::Key { key: egui::Key::Tab, pressed: true, modifiers, .. } if modifiers.is_none());
        if self.keyboard && ctx.input(|i| i.events.iter().any(is_tab)) {
            if let Some(wide) = spaces(&self.text) {
                ctx.input_mut(|i| i.events.iter_mut().filter(|e| is_tab(e)).for_each(|e| *e = egui::Event::Text(wide.into())));
            }
        }
        let (font, letter) = changes::letters(ui);
        let font = FontId::new(font.size, low_code());
        let gutter = changes::gutter(self.text.bytes().filter(|b| *b == b'\n').count() + 1, letter);
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list).id_salt("file").layout(Layout::top_down(Align::Min)));
        inner.visuals_mut().clip_rect_margin = 0.0;
        inner.visuals_mut().text_cursor.stroke.color = accent();
        egui::ScrollArea::vertical().id_salt(("file", &self.path)).auto_shrink([false, false]).show(&mut inner, |ui| {
            let all = ui.available_rect_before_wrap();
            let place = Rect::from_min_max(all.min + Vec2::new(gutter + 16.0, 0.0), Pos2::new(all.right() - 12.0, all.bottom()));
            let mut column = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt("file-text").layout(Layout::top_down(Align::Min)));
            let mut layout = |ui: &Ui, text: &str, width: f32| {
                let format = egui::TextFormat { font_id: font.clone(), color: fg(), line_height: Some(ROW), valign: Align::Center, ..Default::default() };
                let mut job = egui::text::LayoutJob::single_section(text.into(), format);
                job.wrap.max_width = width;
                ui.fonts(|f| f.layout_job(raise_marks(job)))
            };
            let edit = egui::TextEdit::multiline(&mut self.text).id(field()).frame(false).margin(egui::Margin::ZERO).lock_focus(true);
            let out = edit.desired_width(place.width()).min_size(Vec2::new(0.0, list.height())).layouter(&mut layout).show(&mut column);
            if out.response.changed() {
                fonts_for(&ctx, &self.text);
                if !self.uncertain() {
                    self.problem = None;
                }
            }
            self.keyboard = out.response.has_focus();
            ui.advance_cursor_after_rect(column.min_rect());

            let (seen, top) = (ui.clip_rect(), out.galley_pos.y);
            let (mut number, mut begins, mut wanted) = (1, true, None);
            for row in &out.galley.rows {
                if begins {
                    if self.go_to == Some(number) {
                        wanted = Some(row.rect.translate(out.galley_pos.to_vec2()));
                    }
                    let y = top + row.rect.center().y;
                    if y > seen.top() - ROW && y < seen.bottom() + ROW {
                        ui.painter().text(Pos2::new(all.left() + gutter - 10.0, y), Align2::RIGHT_CENTER, number, FontId::monospace(11.0), fg3());
                    }
                    number += 1;
                }
                begins = row.ends_with_newline;
            }
            if let Some(line) = self.go_to.take() {
                if let Some(rect) = wanted {
                    ui.scroll_to_rect(rect, Some(Align::Center));
                }
                let at: usize = self.text.split('\n').take(line.saturating_sub(1)).map(|l| l.chars().count() + 1).sum();
                let at = egui::text::CCursor::new(at.min(self.text.chars().count()));
                let mut state = out.state;
                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(at)));
                state.store(&ctx, field());
                ctx.memory_mut(|m| m.request_focus(field()));
                self.keyboard = true;
                ctx.request_repaint();
            }
        });
    }
}

/// The name first offered for a copy of `path`: beside it, with its extension.
fn copy_name(path: &str, lang: Lang) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let word = t(lang, "file_copy_word");
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem} ({word}).{extension}"),
        _ => format!("{name} ({word})"),
    }
}

/// What the Tab key writes in a file that is indented with spaces. None: the tab itself.
fn spaces(text: &str) -> Option<&'static str> {
    if text.lines().any(|l| l.starts_with('\t')) {
        return None;
    }
    let least = text.lines().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start_matches(' ').len()).filter(|n| *n > 1).min()?;
    Some(if least == 2 { "  " } else { "    " })
}

#[cfg(test)]
mod tests {
    use super::*;

    // The editor tests use the same process-local project name.
    static PROJECT: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn labels(editor: &mut Editor, lang: Lang) -> Vec<String> {
        let ctx = egui::Context::default();
        // The "?" of Save a copy is drawn in semibold.
        load_fonts(&ctx, 0);
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                editor.bar(ui, Rect::from_min_size(Pos2::ZERO, Vec2::new(340.0, 400.0)), lang);
            });
        });
        output.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(label) => Some(label.galley.text().to_owned()),
            _ => None,
        }).collect()
    }

    #[test]
    fn uncertain_after_publication_survives_disk_poll() {
        let _guard = PROJECT.lock().unwrap();
        let (folder, path, _project) = crate::folder::tests::editor_project();
        let mut e = Editor::open(&folder, "README.md", None).unwrap();
        let original = e.saved.clone();
        let print = e.print;
        e.text = "draft".into();
        // Simulate publication followed by a failed cleanup.
        std::fs::write(&path, &e.text).unwrap();
        e.problem = Some(NotSaved::Uncertain);
        for state in [None, Some(Others::Changed), Some(Others::Gone)] {
            if state == Some(Others::Gone) {
                e.next = Some(Next::Open("src/a.rs".into()));
                std::fs::rename(&path, path.with_extension("moved")).unwrap();
            }
            if state.is_some() {
                e.look();
                e.look();
            }
            assert_eq!(e.others, state);
            for lang in [Lang::Es, Lang::En] {
                let shown = labels(&mut e, lang);
                assert!(shown.iter().any(|s| s == t(lang, "file_uncertain")), "{shown:?}");
                assert!(shown.iter().any(|s| s == t(lang, "file_reviewed")));
                assert_eq!(shown.iter().any(|s| s == t(lang, "cancel")), e.next.is_some());
                for key in ["file_keep_mine", "file_save_again", "file_retry", "file_do_not_save"] {
                    assert!(!shown.iter().any(|s| s == t(lang, key)));
                }
            }
            assert!(e.unsaved() && e.text == "draft" && e.print == print);
        }
        assert!(matches!(e.next, Some(Next::Open(_))));
        assert!(!path.exists());
        std::fs::write(&path, "other contents").unwrap();
        e.text = original;
        e.look();
        assert!(e.unsaved() && e.text == e.saved && e.print == print);
        assert_eq!(e.others, Some(Others::Changed));
        e.reviewed();
        assert!(e.unsaved() && matches!(e.next, Some(Next::Open(_))));
        assert!(labels(&mut e, Lang::Es).iter().any(|s| s == t(Lang::Es, "file_changed")));
        assert!(!e.save(false));
        assert_eq!(std::fs::read(&path).unwrap(), b"other contents");
    }

    #[test]
    fn save_refusal_keeps_the_draft_and_explains_metadata() {
        let _guard = PROJECT.lock().unwrap();
        let (folder, path, _project) = crate::folder::tests::editor_project();
        #[cfg(windows)]
        let stream = path.with_file_name("README.md:Zone.Identifier");
        #[cfg(windows)]
        std::fs::write(&stream, b"private").unwrap();
        #[cfg(target_os = "linux")]
        let file = std::fs::File::open(&path).unwrap();
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            assert_eq!(unsafe { libc::fsetxattr(file.as_raw_fd(), c"user.xdg.origin.url".as_ptr(),
                b"private".as_ptr().cast(), 7, 0) }, 0);
        }
        let mut editor = Editor::open(&folder, "README.md", None).unwrap();
        let print = editor.print;
        editor.text = "draft".into();
        editor.next = Some(Next::Close);
        for (tool, args) in [
            ("read_file", r#"{"path":"README.md"}"#),
            ("write_file", r#"{"path":"README.md","content":"new"}"#),
            ("replace", r#"{"path":"README.md","old":"Title","new":"New"}"#),
        ] {
            let (step, answer) = folder.run(tool, args, &|| false);
            assert_eq!(step.failed, tool != "read_file");
            assert!(step.change.is_none() && !answer.contains("private"));
        }
        for (over, lang, message) in [(false, Lang::Es, "datos asociados"), (true, Lang::En, "additional data")] {
            assert!(!editor.save(over));
            assert!(editor.unsaved() && editor.next.is_some() && editor.print == print);
            assert_eq!(editor.text, "draft");
            assert_eq!(std::fs::read(&path).unwrap(), b"# Title\nText\n");
            #[cfg(windows)]
            assert_eq!(std::fs::read(&stream).unwrap(), b"private");
            #[cfg(target_os = "linux")]
            {
                use std::os::fd::AsRawFd;
                let mut value = [0u8; 7];
                assert_eq!(unsafe { libc::fgetxattr(file.as_raw_fd(), c"user.xdg.origin.url".as_ptr(),
                    value.as_mut_ptr().cast(), value.len()) }, 7);
                assert_eq!(&value, b"private");
            }
            let labels = labels(&mut editor, lang);
            assert!(labels.iter().any(|s| s.contains(message)), "{labels:?}");
            assert!(labels.iter().all(|s| !s.contains("private")));
        }
    }

    /// Attached data that a save cannot keep and a copy can.
    fn mark(path: &std::path::Path) {
        #[cfg(windows)]
        std::fs::write(path.with_file_name("README.md:Zone.Identifier"), b"private").unwrap();
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::ffi::OsStrExt;
            let p = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
            assert_eq!(unsafe { libc::setxattr(p.as_ptr(), c"user.xdg.origin.url".as_ptr(), b"private".as_ptr().cast(), 7, 0) }, 0);
        }
    }

    fn shows(editor: &mut Editor, lang: Lang, key: &str) -> bool {
        labels(editor, lang).iter().any(|s| s == t(lang, key))
    }

    fn refused(folder: &Folder, path: &std::path::Path) -> Editor {
        mark(path);
        let mut e = Editor::open(folder, "README.md", None).unwrap();
        e.text = "draft\n".into();
        assert!(!e.save(false));
        e
    }

    #[test]
    fn a_refused_save_offers_a_private_copy_and_stays_on_the_draft() {
        let _guard = PROJECT.lock().unwrap();
        let (folder, path, _project) = crate::folder::tests::editor_project();
        let mut e = refused(&folder, &path);
        e.next = Some(Next::Open("src/a.rs".into()));
        for lang in [Lang::Es, Lang::En] {
            for key in ["file_save_metadata", "file_retry", "file_save_copy", "file_do_not_save", "cancel"] {
                assert!(shows(&mut e, lang, key), "{key}");
            }
        }
        e.start_copy(Lang::Es);
        let shown = labels(&mut e, Lang::Es);
        for text in ["README (copia).md", t(Lang::Es, "file_copy_where"), t(Lang::Es, "file_copy_confirm"), t(Lang::Es, "cancel")] {
            assert!(shown.iter().any(|s| s == text), "{text} {shown:?}");
        }
        e.make_copy();
        let copy = path.with_file_name("README (copia).md");
        assert_eq!(std::fs::read(&copy).unwrap(), b"draft\n");
        assert_eq!(std::fs::read(&path).unwrap(), b"# Title\nText\n");
        // Still on the original with the draft unsaved, and the switch that was waiting is cancelled.
        assert!(e.unsaved() && e.text == "draft\n" && e.next.is_none() && e.made);
        let done = t(Lang::En, "file_copy_done").replace("{path}", "README (copia).md");
        let shown = labels(&mut e, Lang::En);
        assert!(shown.contains(&done) && shown.iter().any(|s| s == t(Lang::En, "file_copy_open")), "{shown:?}");
        assert!(shown.iter().any(|s| s == t(Lang::En, "file_copy_stay")));
        // The same name again: refused, still asking for a name, nothing replaced.
        e.start_copy(Lang::Es);
        e.make_copy();
        assert!(matches!(&e.copy, Some(Copying::Naming { problem: Some(NotCopied::Collision), .. })));
        assert!(shows(&mut e, Lang::Es, "file_copy_collision"));
        assert_eq!(std::fs::read(&copy).unwrap(), b"draft\n");
        if let Some(Copying::Naming { name, .. }) = &mut e.copy {
            *name = "src/README.md".into();
        }
        e.make_copy();
        assert!(shows(&mut e, Lang::En, "file_copy_name"));
        assert!(!path.with_file_name("src").join("README.md").exists());
    }

    #[test]
    fn opening_the_copy_checks_that_it_still_has_the_draft() {
        let _guard = PROJECT.lock().unwrap();
        let (folder, path, _project) = crate::folder::tests::editor_project();
        let mut e = refused(&folder, &path);
        e.start_copy(Lang::En);
        e.make_copy();
        let copy = path.with_file_name("README (copy).md");
        std::fs::write(&copy, "changed by someone else\n").unwrap();
        e.open_copy();
        assert!(matches!(e.copy, Some(Copying::Differs(_))) && e.unsaved() && e.next.is_none());
        assert!(shows(&mut e, Lang::Es, "file_copy_differs"));
        std::fs::write(&copy, "draft\n").unwrap();
        e.copy = Some(Copying::Done("README (copy).md".into()));
        e.open_copy();
        assert!(!e.unsaved() && e.copy.is_none());
        assert!(matches!(&e.next, Some(Next::Open(p)) if p == "README (copy).md"));
        assert_eq!(std::fs::read(&path).unwrap(), b"# Title\nText\n");
    }

    #[test]
    fn a_copy_is_offered_only_after_a_kept_file_and_never_hides_a_conflict() {
        let _guard = PROJECT.lock().unwrap();
        let (folder, path, _project) = crate::folder::tests::editor_project();
        let mut e = refused(&folder, &path);
        e.start_copy(Lang::Es);
        std::fs::write(&path, "other\n").unwrap();
        e.look();
        assert_eq!(e.others, Some(Others::Changed));
        let shown = labels(&mut e, Lang::Es);
        assert!(shown.iter().any(|s| s == t(Lang::Es, "file_changed")) && e.copy.is_none(), "{shown:?}");
        assert!(!shown.iter().any(|s| s == t(Lang::Es, "file_save_copy")));
        e.others = None;
        for problem in [NotSaved::Failed, NotSaved::Uncertain, NotSaved::CannotOpen, NotSaved::Linked] {
            e.problem = Some(problem);
            assert!(!shows(&mut e, Lang::En, "file_save_copy"), "{problem:?}");
        }
        e.problem = Some(NotSaved::Access);
        assert!(shows(&mut e, Lang::En, "file_save_copy"));
        assert!(!path.with_file_name("README (copia).md").exists());
    }

    #[test]
    fn the_name_offered_for_a_copy_keeps_the_extension() {
        for (path, lang, name) in [("src/a.rs", Lang::En, "a (copy).rs"), ("README.md", Lang::Es, "README (copia).md"),
            (".gitignore", Lang::En, ".gitignore (copy)"), ("Makefile", Lang::Es, "Makefile (copia)"), ("x/a.tar.gz", Lang::En, "a.tar (copy).gz")] {
            assert_eq!(copy_name(path, lang), name);
        }
    }

    #[test]
    fn what_the_tab_key_writes() {
        for (text, wide) in [("a\n  b\n    c\n", Some("  ")), ("a\n    b\n        c\n", Some("    ")), ("a\n\tb\n", None), ("a\nb\n", None), ("/*\n * a\n */\n    b\n", Some("    ")), ("", None)] {
            assert_eq!(super::spaces(text), wide, "{text:?}");
        }
    }
}

impl ChatView {
    /// Opens a file of the folder beside the chat. `line`: to change it from there on.
    pub(super) fn open_file(&mut self, path: &str, line: Option<usize>, chat_width: f32) {
        let Some(folder) = self.folder.clone() else { return };
        if self.editor.as_ref().is_some_and(|e| e.path == path && e.is_of(Some(&folder))) {
            return;
        }
        if !self.can_leave_file(|| Next::Open(path.into())) {
            return;
        }
        match Editor::open(&folder, path, line) {
            Ok(editor) => {
                self.make_room(chat_width);
                (self.editor, self.changes, self.refused) = (Some(editor), None, None);
            }
            Err(e) => {
                let key = match e {
                    Unreadable::Missing => "folder_file_missing",
                    Unreadable::TooLarge => "folder_file_large",
                    Unreadable::NotText => "folder_file_not_text",
                };
                self.refused = Some(self.t(key).replace("{file}", path.rsplit('/').next().unwrap_or(path)));
            }
        }
    }

    /// Whether nothing is lost if the open file goes away. Otherwise it asks, and `next` comes after the answer.
    pub(super) fn can_leave_file(&mut self, next: impl FnOnce() -> Next) -> bool {
        match self.editor.as_mut().filter(|e| e.unsaved()) {
            Some(e) => {
                e.next = Some(next());
                false
            }
            None => true,
        }
    }

    /// The app is going to close: if there is something to save it has to wait, and the question is in this window.
    pub fn has_to_wait(&mut self) -> bool {
        !self.can_leave_file(|| Next::Nothing)
    }

    /// Draws the file in what the window has at the left of the chat. Returns the width it takes.
    pub(super) fn file_panel(&mut self, ui: &mut Ui, room: Rect) -> f32 {
        let Some(mut editor) = self.editor.take() else { return 0.0 };
        // (with something to save, it stays although the chat is in another folder)
        if !editor.unsaved() && !editor.is_of(self.folder.as_ref()) {
            ui.ctx().request_repaint();
            return 0.0;
        }
        let Some(width) = self.panel_width(ui, room) else {
            self.editor = Some(editor);
            return 0.0;
        };
        let rect = Rect::from_min_size(room.min, Vec2::new(width, room.height()));
        let here = editor.is_of(self.folder.as_ref());
        let steps = || self.messages.iter().flat_map(|m| &m.steps).filter(|s| {
            here && !s.failed && s.path == editor.path && (s.change.is_none() || editor.folder.belongs(s))
        });
        let (known, undoable) = (steps().next().is_some(), steps().any(|s| !s.undone && s.change.as_ref().is_some_and(|c| c.supports_undo())));
        let (saved, closed) = editor.show(ui, rect, undoable, self.server.lang);
        if std::mem::take(&mut editor.made) {
            self.tree.stale();
            self.repo_stale = true;
        }
        if saved {
            if known {
                self.edited.insert(editor.path.clone());
            }
            self.tree.stale();
            self.repo_stale = true;
        }
        if closed {
            editor.next = Some(Next::Close);
            ui.ctx().request_repaint();
        }
        let next = if editor.unsaved() { None } else { editor.next.take() };
        self.editor = Some(editor);
        if let Some(next) = next {
            ui.ctx().request_repaint();
            match next {
                Next::Close => self.editor = None,
                Next::Open(path) => self.open_file(&path, None, 0.0),
                Next::See(change) => (self.editor, self.changes) = (None, Some(changes::Shown::new(change))),
                Next::Window => self.close_now = true,
                Next::Nothing => {}
            }
        }
        width
    }

    /// The keyboard is in the file, and not in the chat.
    pub(super) fn writes_in_file(&self) -> bool {
        self.editor.as_ref().is_some_and(|e| e.keyboard)
    }
}
