//! The chat window: a tall one that is drawn on its own (a "deferred viewport"), so that the main one can stay in the tray
//! and nothing is drawn while there is nothing new. What cannot be seen is not laid out either: only its height is kept.

#[path = "markdown.rs"]
mod markdown;
#[path = "changes.rs"]
mod changes;
#[path = "edit.rs"]
mod edit;
#[path = "spaces.rs"]
mod spaces;
#[path = "tree.rs"]
mod tree;

use super::*;
use crate::api::{self, Abilities};
use crate::attach::{self, Attached, Refusal};
use crate::chat::{self, Ask, Problem, Request, Said};
use crate::controller::server::{Identity, Server as Access};
use crate::export;
use crate::folder::{self, Folder, Step, Undo};
use crate::history::{self, Entry, Saved};
use crate::markdown::Doc;
use crate::workspace::{self, Workspace};
use eframe::egui::{Align2, FontId, Pos2, Rect, Ui};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub(super) const TITLE: &str = "Magma Chat";
const SIZE: Vec2 = Vec2::new(440.0, 720.0);
const MARGIN: f32 = 16.0;
const TITLE_H: f32 = 38.0;

thread_local! {
    /// The chat being drawn is an incognito one.
    static INCOGNITO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The orange of the app, or the colour of a chat that leaves no trace.
fn accent() -> Color32 {
    if INCOGNITO.get() {
        incognito_color()
    } else {
        orange()
    }
}

/// The same for large areas.
fn accent_fill() -> Color32 {
    if INCOGNITO.get() {
        incognito_color()
    } else {
        flame()
    }
}

fn background() -> Color32 {
    if INCOGNITO.get() {
        incognito()
    } else {
        talk()
    }
}

/// A little ghost, `size` tall (no font of Windows has a good one).
fn ghost(p: &egui::Painter, c: Pos2, size: f32, color: Color32, full: bool) {
    use std::f32::consts::{PI, TAU};
    let w = size * 0.84;
    let (left, top, bottom) = (c.x - w / 2.0, c.y - size / 2.0, c.y + size / 2.0);
    let head = (0..=16).map(|i| PI * (1.0 + i as f32 / 16.0)).map(|a| Pos2::new(c.x + a.cos() * w / 2.0, top + w / 2.0 + a.sin() * w / 2.0));
    let skirt = (0..=24).map(|i| i as f32 / 24.0).map(|x| Pos2::new(left + w * (1.0 - x), bottom - size * 0.09 + (x * TAU * 3.0).cos() * size * 0.08));
    let points: Vec<Pos2> = head.chain(skirt).collect();
    if full {
        // as a fan from the middle: egui only fills convex shapes
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(c, color);
        points.iter().for_each(|q| mesh.colored_vertex(*q, color));
        let n = points.len() as u32;
        (1..=n).for_each(|i| mesh.add_triangle(0, i, i % n + 1));
        p.add(mesh);
    }
    p.add(egui::Shape::closed_line(points, Stroke::new(1.3f32, color)));
    let eyes = if full { background() } else { color };
    for x in [-0.17, 0.17] {
        p.circle_filled(Pos2::new(c.x + x * size, c.y - size * 0.1), size * 0.085, eyes);
    }
}

/// Three points joined by two lines, as tall as the ghost beside it: share.
fn share(p: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    const R: f32 = 2.3;
    let s = Stroke::new(1.3f32, color);
    let at = |x: f32, y: f32| c + Vec2::new(x, y) * size;
    let from = at(-0.33, 0.0);
    for to in [at(0.33, -0.36), at(0.33, 0.36)] {
        let way = (to - from).normalized() * R;
        p.line_segment([from + way, to - way], s);
        p.circle_stroke(to, R, s);
    }
    p.circle_stroke(from, R, s);
}

/// Between a drawing and the next while the reply arrives.
const PACE: Duration = Duration::from_millis(66);

pub(in crate::ui) fn id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("chat")
}

/// What the window needs to know about the rest of the app.
#[derive(Clone, PartialEq)]
pub(super) struct Server {
    pub access: Access,
    pub phase: Phase,
    /// It is stopping or starting because of another model or context.
    pub restarting: bool,
    pub percent: Option<f64>,
    /// Name in the API.
    pub model: String,
    /// The one people know: that of the file.
    pub name: String,
    pub context: Option<u64>,
    pub lang: Lang,
    /// Settings of the chat: the context used as a percentage, and the size of the text.
    pub percent_used: bool,
    pub size: f32,
}

impl Server {
    pub(super) fn ready(&self) -> bool {
        self.access.allows_chat(self.phase)
    }

    fn can_count(&self, now: &Snapshot) -> bool {
        self.ready() && now.server.generation == self.access.generation && now.server.allows_chat(now.phase)
    }
}

/// A text by paragraphs, each one with the height it had the last time it was seen.
#[derive(Default)]
struct Paragraphs(Vec<(std::ops::Range<usize>, f32)>);

impl Paragraphs {
    /// `text` is the same as before with something more at the end.
    fn follow(&mut self, text: &str) {
        let start = self.0.pop().map_or(0, |p| p.0.start);
        let mut at = start;
        for line in text[start..].split_inclusive('\n') {
            self.0.push((at..at + line.trim_end_matches('\n').len(), 0.0));
            at += line.len();
        }
    }

    fn show(&mut self, ui: &mut Ui, text: &str, font: FontId, color: Color32, width: f32) {
        for (range, height) in &mut self.0 {
            let rect = Rect::from_min_size(ui.cursor().min, Vec2::new(width, *height));
            if *height > 0.0 && !ui.is_rect_visible(rect) {
                ui.allocate_space(rect.size());
                continue;
            }
            let label = egui::Label::new(written(&text[range.clone()], font.clone(), color, width)).wrap();
            *height = ui.scope(|ui| ui.add(label)).response.rect.height();
        }
    }
}

fn written(text: &str, font: FontId, color: Color32, width: f32) -> egui::text::LayoutJob {
    let line_height = Some((font.size * 1.45).round());
    let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat { font_id: font, color, line_height, ..Default::default() });
    job.wrap.max_width = width;
    raise_marks(job)
}

#[derive(Default)]
struct Message {
    mine: bool,
    text: String,
    files: Vec<Attached>,
    /// A question is shown as it was written, and a reply with its Markdown.
    shown: Paragraphs,
    doc: Doc,
    /// What the model thought before the reply, and the same by blocks: only once someone wants to see it.
    thoughts: String,
    thoughts_doc: Doc,
    open: bool,
    thought_for: f64,
    /// What it did in the folder, the same for Basalt, and how it is shown.
    steps: Vec<Step>,
    trace: Vec<serde_json::Value>,
    steps_shown: tree::Shown,
    /// Added to a question, for the model only.
    aside: String,
    /// Under a finished reply.
    note: String,
    /// The one that wrote it.
    model: String,
}

impl Message {
    fn new(mine: bool, text: String) -> Self {
        let mut m = Message { mine, text, ..Default::default() };
        m.follow();
        m
    }

    fn follow(&mut self) {
        if self.mine {
            self.shown.follow(&self.text);
        } else {
            self.doc.follow(&self.text);
        }
    }

    fn to_saved(&self) -> Saved {
        Saved {
            mine: self.mine,
            text: self.text.clone(),
            files: self.files.clone(),
            thoughts: self.thoughts.clone(),
            thought_for: self.thought_for,
            note: self.note.clone(),
            model: self.model.clone(),
            steps: self.steps.clone(),
            trace: self.trace.clone(),
            aside: self.aside.clone(),
        }
    }

    /// Does it have something to keep?
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.steps.is_empty()
    }

    fn has_changes(&self) -> bool {
        self.steps.iter().any(|s| s.change.is_some() && !s.undone)
    }

    fn from_saved(s: Saved) -> Self {
        Message { files: s.files, thoughts: s.thoughts, thought_for: s.thought_for, note: s.note, model: s.model, steps: s.steps, trace: s.trace, aside: s.aside, ..Message::new(s.mine, s.text) }
    }

    fn follow_thoughts(&mut self, ctx: &egui::Context) {
        if self.open {
            fonts_for(ctx, &self.thoughts);
            self.thoughts_doc.follow(&self.thoughts);
            if self.thoughts_doc.formulas {
                fonts_for(ctx, SYMBOLS);
            }
        }
    }

    /// The line that opens and closes the thinking, and the thinking. `hurry`: with a button to have the answer now.
    /// Returns whether that line can be seen, and whether the button was used.
    fn show_thoughts(&mut self, ui: &mut Ui, thinking: bool, hurry: bool, look: markdown::Look) -> (bool, bool) {
        let mut now = false;
        let seen = ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, Vec2::new(look.width, 26.0)).shrink(6.0));
        let key = if thinking { "chat_thinking" } else { "chat_thought" };
        // (a moment is not "0 s")
        let text = t(look.lang, key).replace("{time}", &format!("{:.0}", self.thought_for.max(1.0)));
        ui.horizontal(|ui| {
            ui.set_height(26.0);
            let font = FontId::proportional(12.5);
            let width = ui.painter().layout_no_wrap(text.clone(), font.clone(), fg2()).size().x + 18.0;
            let (rect, head) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::click());
            let color = match (head.hovered(), thinking) {
                (true, _) => fg(),
                (_, true) => accent(),
                _ => fg2(),
            };
            tree::triangle(ui, Pos2::new(rect.left() + 5.0, rect.center().y), self.open, if head.hovered() { fg() } else { fg3() });
            ui.painter().text(Pos2::new(rect.left() + 18.0, rect.center().y), Align2::LEFT_CENTER, &text, font, color);
            if head.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.open = !self.open;
                self.follow_thoughts(ui.ctx());
            }
            if hurry {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| now = answer_now(ui, look.lang));
            }
        });
        if self.open {
            ui.add_space(4.0);
            let top = ui.cursor().min;
            ui.horizontal_top(|ui| {
                ui.add_space(16.0);
                let look = markdown::Look { size: look.size - 1.5, color: fg2(), width: look.width - 16.0, ..look };
                ui.vertical(|ui| markdown::show(ui, &mut self.thoughts_doc, thinking, look));
            });
            let bar = Rect::from_min_max(top + Vec2::new(4.0, 0.0), Pos2::new(top.x + 6.0, ui.cursor().top()));
            ui.painter().rect_filled(bar, 1.0, rule());
        }
        ui.add_space(8.0);
        (seen, now)
    }
}

/// Something that needs the font of the symbols.
const SYMBOLS: &str = "∀";

fn weight(bytes: u64, lang: Lang) -> String {
    match bytes {
        0..=1_048_575 => format!("{} KB", bytes.div_ceil(1024)),
        _ => decimal(format!("{:.1} MB", bytes as f64 / 1_048_576.0), lang),
    }
}

const CHIP_NAME: f32 = 150.0;

/// What a chip with its cross takes.
fn chip_width(ui: &Ui, file: &Attached, lang: Lang) -> f32 {
    let width = |text: String, font| ui.painter().layout_no_wrap(text, font, fg()).size().x;
    let (stem, ext) = file.name.rsplit_once('.').unwrap_or((file.name.as_str(), ""));
    let name = width(stem.into(), FontId::proportional(12.5)).min(CHIP_NAME);
    width(ext.to_uppercase(), semibold(10.5)) + name + width(weight(file.size, lang), FontId::proportional(11.5)) + 12.0 + 3.0 * 7.0 + 20.0
}

/// A file, with a cross to take it away if it has not been sent. Returns whether it was used.
fn chip(ui: &mut Ui, file: &Attached, lang: Lang, removable: bool) -> bool {
    let mut gone = false;
    let frame = egui::Frame::default().fill(code()).stroke(Stroke::new(1.0f32, rule())).corner_radius(6.0);
    let r = frame.inner_margin(egui::Margin::symmetric(9, 4)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            let (stem, ext) = file.name.rsplit_once('.').unwrap_or((file.name.as_str(), ""));
            let label = |text: RichText| egui::Label::new(text).selectable(false);
            if !ext.is_empty() {
                ui.add(label(RichText::new(ext.to_uppercase()).font(semibold(10.5)).color(accent())));
            }
            let mut name = egui::text::LayoutJob::simple_singleline(stem.into(), FontId::proportional(12.5), fg());
            name.wrap = egui::text::TextWrapping::truncate_at_width(CHIP_NAME);
            let name = ui.painter().layout_job(name);
            let (rect, _) = ui.allocate_exact_size(name.size(), Sense::hover());
            ui.painter().galley(rect.min, name, fg());
            ui.add(label(RichText::new(weight(file.size, lang)).size(11.5).color(fg3())));
            if removable {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::click());
                let s = Stroke::new(1.3f32, if resp.hovered() { accent() } else { fg3() });
                let (c, d) = (r.center(), Vec2::splat(3.5));
                ui.painter().line_segment([c - d, c + d], s);
                ui.painter().line_segment([c + Vec2::new(-d.x, d.y), c + Vec2::new(d.x, -d.y)], s);
                gone = resp.on_hover_cursor(CursorIcon::PointingHand).clicked();
            }
        });
    });
    r.response.on_hover_text(file.path.to_string_lossy());
    gone
}

/// A saved chat: its title and when it was used, or a cross to delete it under the mouse, and then a question.
/// `total`: the context of the model in use, if it is known.
fn history_row(ui: &mut Ui, chat: &Entry, open: bool, asking: bool, now: &str, total: Option<u64>, lang: Lang) -> Option<Choice> {
    /// Room for the date, so that the amounts line up.
    const WHEN: f32 = 62.0;
    let over_total = total.filter(|t| chat.used >= *t);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    let mut choice = None;
    let cross = Rect::from_center_size(Pos2::new(rect.right() - 18.0, rect.center().y), Vec2::splat(26.0));
    let over = ui.rect_contains_pointer(rect);
    if over || asking {
        ui.painter().rect_filled(rect, 7.0, raised());
    }
    if open {
        ui.painter().rect_filled(Rect::from_min_size(rect.min + Vec2::new(0.0, 11.0), Vec2::new(3.0, 18.0)), 1.5, accent());
    }
    let mut end = rect.right() - 10.0;
    if asking {
        let place = Rect::from_min_max(Pos2::new(rect.right() - 170.0, rect.top() + 9.0), Pos2::new(rect.right() - 12.0, rect.bottom() - 9.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(place).layout(Layout::right_to_left(Align::Center)));
        ui.spacing_mut().item_spacing.x = 14.0;
        if text_button(&mut ui, t(lang, "no"), fg2()).clicked() {
            choice = Some(Choice::Ask(None));
        }
        if text_button(&mut ui, t(lang, "yes"), error_color()).clicked() {
            choice = Some(Choice::Delete(chat.id.clone()));
        }
        ui.add(egui::Label::new(RichText::new(t(lang, "chat_delete")).size(12.5).color(fg2())).selectable(false));
        end = ui.min_rect().left() - 8.0;
    } else if over {
        let x = ui.interact(cross, egui::Id::new(("chat-delete", &chat.id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let s = Stroke::new(1.4f32, if x.hovered() { accent() } else { fg2() });
        let (c, d) = (cross.center(), 4.5);
        ui.painter().line_segment([c - Vec2::splat(d), c + Vec2::splat(d)], s);
        ui.painter().line_segment([c + Vec2::new(-d, d), c + Vec2::new(d, -d)], s);
        if x.clicked() {
            choice = Some(Choice::Ask(Some(chat.id.clone())));
        }
    } else {
        let when = history::when(&chat.updated, now, t(lang, "yesterday"), t(lang, "months"));
        ui.painter().text(Pos2::new(end, rect.center().y), Align2::RIGHT_CENTER, when, FontId::proportional(12.0), fg3());
    }
    if !asking {
        end -= WHEN;
        if chat.used > 0 {
            let color = if over_total.is_some() { accent() } else { fg3() };
            end = ui.painter().text(Pos2::new(end, rect.center().y), Align2::RIGHT_CENTER, tokens(chat.used, lang), FontId::proportional(12.0), color).left() - 10.0;
        }
    }
    let mut title = egui::text::LayoutJob::simple_singleline(chat.title.clone(), FontId::proportional(13.5), fg());
    title.wrap = egui::text::TextWrapping::truncate_at_width(end - rect.left() - 12.0);
    let title = ui.painter().layout_job(raise_marks(title));
    ui.painter().galley(Pos2::new(rect.left() + 12.0, rect.center().y - title.size().y / 2.0), title, fg());
    let mut about = vec![chat.title.clone(), chat.model.clone()];
    if chat.used > 0 {
        about.push(t(lang, "chat_context_of").replace("{tokens}", &tokens(chat.used, lang)));
    }
    about.extend(over_total.map(|total| t(lang, "chat_context_over").replace("{total}", &tokens(total, lang))));
    about.retain(|x| !x.is_empty());
    let resp = if asking { resp } else { resp.on_hover_text(about.join("\n")) };
    if choice.is_none() && !asking && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        choice = Some(Choice::Open(chat.id.clone()));
    }
    choice
}

/// A line over the field, with what can be done about it at its right. `left`: part of something that is left, to show how
/// little it is. Returns what `buttons` returns.
fn notice_card(ui: &mut Ui, text: &str, left: Option<f32>, buttons: impl FnOnce(&mut Ui) -> bool) -> bool {
    let frame = card(false).inner_margin(egui::Margin { left: 14, right: 10, top: 8, bottom: 8 });
    let r = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.set_height(26.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let used = buttons(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let color = if left.is_some() { accent() } else { fg2() };
                    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(color)).selectable(false).truncate());
                });
                used
            })
            .inner
        })
        .inner
    });
    ui.add_space(2.0);
    r.inner
}

fn refuse(refusal: Refusal, name: &str, lang: Lang) -> String {
    let key = match refusal {
        Refusal::Missing => "file_missing",
        Refusal::TooLarge(_) => "file_large",
        Refusal::NoImages => "file_no_images",
        Refusal::NoDocuments => "file_no_documents",
        Refusal::Audio => "file_audio",
        Refusal::Video => "file_video",
        Refusal::Unknown => "file_unknown",
    };
    let max = if let Refusal::TooLarge(m) = refusal { m } else { 0 };
    t(lang, key).replace("{file}", name).replace("{max}", &max.to_string())
}

fn answer_now(ui: &mut Ui, lang: Lang) -> bool {
    small_button(ui, t(lang, "chat_answer_now"), true).on_hover_text(t(lang, "chat_answer_now_hint")).clicked()
}

/// The level to use among those of the model: the one wanted or, without it, the nearest there is.
fn level<'a>(wanted: &'a str, offered: &'a [String]) -> Option<&'a str> {
    if offered.iter().any(|o| o == wanted) {
        return Some(wanted);
    }
    match wanted {
        "none" => offered.first(),
        "low" | "minimal" => offered.iter().find(|o| *o != "none"),
        _ => offered.last(),
    }
    .map(String::as_str)
}

fn level_name(lang: Lang, level: &str) -> String {
    match t(lang, &format!("effort_{level}")) {
        "?" => level.to_string(),
        name => name.to_string(),
    }
}

/// The end of the conversation while there is something to take its place, to put it back if nothing does.
struct Aside {
    messages: Vec<Message>,
    used: u64,
    speed: Option<f64>,
    /// Editing the question: what was being written before. None: another reply to the same one is on its way.
    draft: Option<(String, Vec<Attached>)>,
}

/// A conversation and what was being written in it.
#[derive(Default)]
struct Conversation {
    id: Option<String>,
    messages: Vec<Message>,
    input: String,
    files: Vec<Attached>,
    used: u64,
    used_before: u64,
    speed: Option<f64>,
    folder: Option<Folder>,
    space: Option<Workspace>,
}

/// The list of saved chats, over the conversation.
struct Panel {
    chats: Vec<Entry>,
    recovery: Option<PathBuf>,
    review: bool,
    /// The one that is going to be deleted, waiting for a yes.
    asking: Option<String>,
}

impl Panel {
    fn load(chats: &std::path::Path, recovery: Option<PathBuf>) -> Self {
        let recovery = recovery.filter(|p| platform::recovery_folder(p));
        #[cfg(target_os = "linux")]
        let review = recovery.as_deref().is_some_and(platform::recovery::needs_review);
        #[cfg(windows)]
        let review = false;
        Self { chats: history::list(chats), recovery, review, asking: None }
    }
}

/// The model is writing the message that will start another chat with what matters of this one.
struct Summary {
    request: Request,
    /// What it was given: less each time it does not fit.
    said: Vec<Said>,
}

/// A model of the disk, in the panel to change it.
#[derive(Clone)]
pub(super) struct ModelRow {
    pub path: String,
    pub name: String,
    pub current: bool,
    /// The most it admits, and what is recommended in this computer.
    pub max: u64,
    pub recommended: Option<u64>,
    /// The one it would start with.
    pub context: u64,
    pub stops: Vec<u64>,
}

struct Models {
    rows: Vec<ModelRow>,
    chosen: usize,
    context: u64,
}

/// What only the app can do.
pub(super) enum Want {
    /// Look at the models there are.
    Models,
    /// Start Basalt with this model and this context.
    Use(String, u64),
    /// Start Basalt with the model there is, that may be a new one.
    Start,
}

enum Choice {
    New,
    Import,
    Recovery,
    Open(String),
    Ask(Option<String>),
    Delete(String),
}

/// What became of saving the chat.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Stored {
    /// Incognito, or the user keeps no chats.
    Off,
    Saved,
    Failed,
}

pub(super) struct ChatView {
    /// Where the chats are kept, and the name of this one once it is there.
    dir: PathBuf,
    recovery: Option<PathBuf>,
    id: Option<String>,
    /// In an incognito chat, the one there was before it.
    behind: Option<Conversation>,
    panel: Option<Panel>,
    models: Option<Models>,
    /// The folders the model works in, and the workspace they are of.
    folder: Option<Folder>,
    space: Option<Workspace>,
    spaces: workspace::List,
    spaces_panel: Option<spaces::Spaces>,
    /// The git of one of those folders, which one, and whether it has to be asked again.
    repo: Option<spaces::Repo>,
    repo_at: usize,
    repo_stale: bool,
    had_focus: bool,
    commit: spaces::Commit,
    /// Something that has to be answered, and the imported chats that wait for their question.
    question: Option<spaces::Question>,
    waiting: Vec<spaces::Imported>,
    tree: tree::Tree,
    /// The changes of a file, between the folder and the chat, and the width they have there.
    changes: Option<changes::Shown>,
    changes_width: f32,
    /// A file of the folder, in the same place: there is only one of them.
    editor: Option<edit::Editor>,
    /// Width of the chat when that place opened, and when: what the window has besides is for it.
    beside: (f32, Instant),
    /// The window was going to close, and nothing is left to save.
    close_now: bool,
    /// Height of the conversation the last time it was drawn.
    talk_height: f32,
    /// Width that the window has for the folder and for the changes, and how far from its place it had to stay to fit with them.
    sides: (f32, f32),
    moved: f32,
    /// Files whose changes were undone, to tell the model.
    undone: BTreeSet<String>,
    /// Files that it knew and the user has changed by hand, for the same.
    edited: BTreeSet<String>,
    pub wants: Option<Want>,
    summary: Option<Summary>,
    /// Something to say that is not a problem, and since when it is seen.
    tip: Option<&'static str>,
    tip_since: Option<(&'static str, Instant)>,
    /// Basalt said that the conversation does not fit any more.
    full: bool,
    ctrl: Controller,
    server: Server,
    messages: Vec<Message>,
    input: String,
    /// What goes with the next message, and why something cannot.
    files: Vec<Attached>,
    refused: Option<String>,
    /// Files chosen, or photos taken, in other windows.
    inbox: Arc<Mutex<Vec<PathBuf>>>,
    /// The window to choose files is open.
    choosing: Arc<AtomicBool>,
    /// How the last export went: the reason if it could not be written.
    exported: Arc<Mutex<Option<Result<(), String>>>>,
    /// Files chosen to import, already read.
    imports: Arc<Mutex<Vec<spaces::Imported>>>,
    /// Folders chosen for the workspace that is being changed.
    to_space: Arc<Mutex<Vec<PathBuf>>>,
    /// Waiting for a photo; true: not any more.
    photo: Option<Arc<AtomicBool>>,
    /// Ctrl+V was pressed in the previous frame.
    #[cfg(windows)]
    pasting: bool,
    running: Option<Request>,
    /// Generation at dispatch, shared by mutually exclusive replies and summaries.
    request_generation: u64,
    aside: Option<Aside>,
    /// Tokens of the context in use.
    used: u64,
    /// The same before the last question.
    used_before: u64,
    speed: Option<f64>,
    problem: Option<String>,
    /// Level of thinking chosen (see `UiPrefs::chat_effort`), and whether it has to be saved.
    pub effort: String,
    pub effort_changed: bool,
    abilities: Abilities,
    /// Model they were asked for, and where they arrive.
    asked_about: Option<(u64, String)>,
    /// Until they arrive, nothing is refused.
    known: bool,
    told: std::sync::Arc<std::sync::Mutex<Option<Abilities>>>,
    /// The answer was already asked for.
    hurried: bool,
    /// The close button was used.
    pub closed: bool,
    /// A reply has just ended: what was only needed to draw it can be given back.
    pub rest: bool,
    /// Frames drawn since it opened.
    pub frames: u32,
    /// Where it is on the screen, to open in the same place.
    pub rect: Option<Rect>,
    /// The size it has now, and the one it opens with: where it was when it closed. Apart from the place, which Wayland does not say.
    size: Option<Vec2>,
    opened: Vec2,
    focus: bool,
}

/// "980", "3.2K", "128K".
fn tokens(n: u64, lang: Lang) -> String {
    match n {
        0..=999 => n.to_string(),
        1000..=10_188 => decimal(format!("{:.1}K", n as f64 / 1024.0), lang),
        _ => format!("{:.0}K", n as f64 / 1024.0),
    }
}

/// "3 %", if the total is known.
fn percent(used: u64, total: u64) -> Option<String> {
    let part = (total > 0).then(|| used as f64 / total as f64 * 100.0)?;
    Some(if part > 0.0 && part < 1.0 { "<1 %".into() } else { format!("{part:.0} %") })
}

fn decimal(text: String, lang: Lang) -> String {
    if lang == Lang::Es {
        text.replace('.', ",")
    } else {
        text
    }
}

fn explain(problem: &Problem, server: &Server, address: &str) -> String {
    let key = match problem {
        Problem::Unreachable => "chat_unreachable",
        Problem::Unverified => "chat_unverified",
        Problem::ReplyLimit => "chat_reply_limit",
        Problem::Cut => "chat_cut",
        Problem::LowRam => "chat_low_ram",
        Problem::TooLong => "chat_too_long",
        Problem::Key => "chat_key",
        Problem::Missing(file) => return t(server.lang, "chat_missing").replace("{file}", file),
        Problem::Other(text) => return format!("{} {text}", t(server.lang, "chat_other")),
    };
    let context = server.context.map_or("—".into(), |c| tokens(c, server.lang));
    t(server.lang, key).replace("{context}", &context).replace("{address}", address)
}

/// Text that is also a button.
fn text_button(ui: &mut Ui, text: &str, color: Color32) -> egui::Response {
    let font = FontId::proportional(12.5);
    let size = ui.painter().layout_no_wrap(text.into(), font.clone(), color).size();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(size.x, 22.0), Sense::click());
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, text, font, if resp.hovered() { accent() } else { color });
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Orange square with an arrow to send, or a square to stop.
fn send_button(ui: &mut Ui, running: bool, enabled: bool) -> egui::Response {
    let on = running || enabled;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), if on { Sense::click() } else { Sense::hover() });
    let fill = match (on, resp.hovered()) {
        (false, _) => raised(),
        (_, true) => mix(accent_fill(), Color32::WHITE, 0.15),
        _ => accent_fill(),
    };
    let (p, c) = (ui.painter(), rect.center());
    p.rect_filled(rect, 8.0, fill);
    let color = if on { on_flame() } else { fg3() };
    if running {
        p.rect_filled(Rect::from_center_size(c, Vec2::splat(11.0)), 2.0, color);
    } else {
        for (x, y) in [(0.0, 6.5), (-5.0, -1.0), (5.0, -1.0)] {
            p.line_segment([c + Vec2::new(x, y), c + Vec2::new(0.0, -6.5)], Stroke::new(2.0f32, color));
        }
    }
    if on {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

impl ChatView {
    pub fn new(ctrl: Controller, server: Server, dir: PathBuf) -> Self {
        ChatView {
            spaces: Self::spaces_list(&dir),
            recovery: platform::recovery_path(),
            dir,
            id: None,
            behind: None,
            panel: None,
            models: None,
            folder: None,
            space: None,
            spaces_panel: None,
            repo: None,
            repo_at: 0,
            repo_stale: false,
            had_focus: false,
            commit: Default::default(),
            question: None,
            waiting: vec![],
            tree: Default::default(),
            changes: None,
            changes_width: 0.0,
            editor: None,
            beside: (0.0, Instant::now()),
            close_now: false,
            talk_height: 0.0,
            sides: (0.0, 0.0),
            moved: 0.0,
            undone: BTreeSet::new(),
            edited: BTreeSet::new(),
            wants: None,
            summary: None,
            tip: None,
            tip_since: None,
            full: false,
            effort: ctrl.config().ui.chat_effort,
            effort_changed: false,
            abilities: Abilities::default(),
            asked_about: None,
            known: false,
            told: Default::default(),
            hurried: false,
            ctrl,
            server,
            messages: vec![],
            input: String::new(),
            files: vec![],
            refused: None,
            inbox: Default::default(),
            choosing: Default::default(),
            exported: Default::default(),
            imports: Default::default(),
            to_space: Default::default(),
            photo: None,
            #[cfg(windows)]
            pasting: false,
            running: None,
            request_generation: 0,
            aside: None,
            used: 0,
            used_before: 0,
            speed: None,
            problem: None,
            closed: false,
            rest: false,
            frames: 0,
            rect: None,
            size: None,
            opened: SIZE,
            focus: true,
        }
    }

    /// The window is about to open, the first time or again.
    pub fn open(&mut self) {
        self.closed = false;
        self.frames = 0;
        self.focus = true;
        self.opened = self.size.unwrap_or(SIZE);
    }

    /// Returns whether something changed, and so it has to be drawn.
    pub fn follow(&mut self, mut server: Server) -> bool {
        server.context = server.context.or(self.server.context); // a stopped Basalt does not say it
        let changed = self.server != server;
        self.server = server;
        changed
    }

    pub fn builder(&self, main: Option<Rect>) -> egui::ViewportBuilder {
        let size = self.rect.map_or(self.opened, |r| r.size());
        let mut b = egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_app_id(crate::ui::APP_ID)
            .with_inner_size(size)
            .with_min_inner_size([360.0 + self.sides.0 + self.sides.1.min(changes::LEAST), 400.0])
            .with_decorations(false)
            .with_resizable(true);
        // over the main one, that goes away; its title always on the screen
        let over = main.map(|r| Pos2::new(r.center().x - size.x / 2.0, (r.center().y - size.y / 2.0).max(r.top().min(0.0))));
        if let Some(p) = self.rect.map(|r| r.min).or(over) {
            b = b.with_position(p);
        }
        if let Some((rgba, width, height)) = decode_png(ICON_32) {
            b = b.with_icon(std::sync::Arc::new(egui::IconData { rgba, width, height }));
        }
        b
    }

    fn t(&self, key: &str) -> &'static str {
        t(self.server.lang, key)
    }

    fn send(&mut self, ctx: &egui::Context) {
        if self.busy() || !self.something_to_send() || !self.server.ready() {
            return;
        }
        let text = std::mem::take(&mut self.input).trim().to_string();
        let mut question = Message::new(true, text);
        question.files = std::mem::take(&mut self.files);
        let mut notes = vec![];
        for (files, key) in [(std::mem::take(&mut self.undone), "folder_undone_note"), (std::mem::take(&mut self.edited), "folder_edited_note")] {
            if !files.is_empty() {
                notes.push(self.t(key).replace("{files}", &files.into_iter().collect::<Vec<_>>().join(", ")));
            }
        }
        question.aside = notes.join("\n");
        self.messages.push(question);
        self.used_before = self.used;
        self.ask(ctx);
    }

    /// Another reply to the last question. The one there was comes back if this one does not arrive.
    fn again(&mut self, ctx: &egui::Context) {
        if self.busy() || !self.server.ready() || self.messages.last().is_none_or(|m| m.mine) {
            return;
        }
        let messages = self.messages.pop().into_iter().collect();
        self.aside = Some(Aside { messages, used: self.used, speed: self.speed, draft: None });
        self.ask(ctx);
    }

    /// Back to the last question, to change it.
    fn edit(&mut self) {
        let Some(at) = self.messages.iter().rposition(|m| m.mine).filter(|_| !self.busy() && self.aside.is_none()) else { return };
        let messages = self.messages.split_off(at);
        let draft = (std::mem::replace(&mut self.input, messages[0].text.clone()), std::mem::replace(&mut self.files, messages[0].files.clone()));
        self.aside = Some(Aside { messages, used: self.used, speed: self.speed, draft: Some(draft) });
        (self.used, self.speed, self.problem, self.refused) = (self.used_before, None, None, None);
        self.focus = true;
    }

    /// Everything as it was before editing, or before asking again.
    fn put_back(&mut self) {
        let Some(aside) = self.aside.take() else { return };
        self.messages.extend(aside.messages);
        (self.used, self.speed) = (aside.used, aside.speed);
        if let Some((input, files)) = aside.draft {
            (self.input, self.files) = (input, files);
            self.refused = None;
        }
        self.focus = true;
    }

    fn editing(&self) -> bool {
        self.running.is_none() && self.aside.as_ref().is_some_and(|a| a.draft.is_some())
    }

    /// Asks for the reply to the conversation as it is.
    fn ask(&mut self, ctx: &egui::Context) {
        self.request_generation = self.server.access.generation;
        (self.problem, self.refused, self.tip, self.full) = (None, None, None, false);
        let effort = level(&self.effort, &self.abilities.efforts).filter(|l| *l != "on");
        self.running = Some(self.request(ctx, self.said(), effort, self.folder.clone()));
        self.hurried = false;
        self.messages.push(Message { model: self.server.name.clone(), ..Default::default() });
        self.speed = None;
        self.panel = None;
    }

    fn said(&self) -> Vec<Said> {
        let text = |m: &Message| if m.aside.is_empty() { m.text.clone() } else { format!("{}\n\n{}", m.text, m.aside) };
        self.messages.iter().map(|m| Said { mine: m.mine, text: text(m), files: m.files.clone(), trace: m.trace.clone() }).collect()
    }

    fn request(&self, ctx: &egui::Context, said: Vec<Said>, effort: Option<&str>, folder: Option<Folder>) -> Request {
        let (ctx, id) = (ctx.clone(), ctx.viewport_id());
        let wake = move || ctx.request_repaint_after_for(PACE, id);
        let cfg = self.ctrl.config();
        let ask = Ask { model: &self.server.model, instructions: &cfg.ui.chat_instructions, messages: said, effort, folder };
        chat::ask(&cfg, ask, wake)
    }

    fn busy(&self) -> bool {
        self.running.is_some() || self.summary.is_some()
    }

    /// Part of the context that is free.
    fn left(&self) -> Option<f32> {
        let total = self.server.context.filter(|t| *t > 0)?;
        Some((1.0 - self.used as f32 / total as f32).max(0.0))
    }

    /// Asks the model for the first message of another chat that goes on with this one.
    fn sum_up(&mut self, ctx: &egui::Context, mut said: Vec<Said>) {
        if !self.server.ready() {
            return;
        }
        self.request_generation = self.server.access.generation;
        // (what it read in the folder can be read again, and takes most of the room)
        said.iter_mut().for_each(|s| s.trace.clear());
        let mut asked = said.clone();
        // (two messages of the user in a row are only one: a question without a reply, and this)
        asked.push(Said { mine: true, text: self.t("chat_summary_prompt").into(), files: vec![], trace: vec![] });
        // (thinking about it would take the room there is left)
        let effort = self.abilities.efforts.first().map(String::as_str).filter(|l| *l == "none");
        self.summary = Some(Summary { request: self.request(ctx, asked, effort, None), said });
        (self.refused, self.tip) = (None, None);
    }

    fn receive_summary(&mut self, ctx: &egui::Context) {
        let Some(summary) = &self.summary else { return };
        let mut reply = summary.request.look();
        let Some(end) = reply.end.clone() else { return };
        let text = std::mem::take(&mut reply.text).trim().to_string();
        let cut = reply.full;
        drop(reply);
        let Some(mut summary) = self.summary.take() else { return };
        if end.is_ok() {
            self.ctrl.send(Cmd::ChatSucceeded(self.request_generation));
        }
        match end {
            // what was said first matters less: without it there is room
            Err(Problem::TooLong) | Ok(()) if summary.said.len() > 2 && (cut || text.is_empty()) => {
                let half = summary.said.len() / 2;
                summary.said.drain(..half);
                if !summary.said[0].mine {
                    summary.said.remove(0);
                }
                let said = std::mem::take(&mut summary.said);
                if self.server.access.generation == self.request_generation {
                    self.sum_up(ctx, said);
                }
            }
            Ok(()) if !text.is_empty() => {
                fonts_for(ctx, &text);
                self.new_chat();
                self.input = text;
                self.tip = Some("chat_summed_up");
            }
            Ok(()) => self.refused = Some(self.t("chat_no_summary").into()),
            Err(p) => self.refused = Some(format!("{} {}", self.t("chat_no_summary"), explain(&p, &self.server, &self.ctrl.config().base_url()))),
        }
        ctx.request_repaint();
    }

    fn something_to_send(&self) -> bool {
        !self.input.trim().is_empty() || !self.files.is_empty()
    }

    /// Where the copies of the files that change go: with the chat or, if nothing is kept of it, where it is all forgotten.
    fn copies(&mut self) -> PathBuf {
        let kept = self.behind.is_none() && self.ctrl.config().ui.chat_history;
        if !kept {
            return attach::pasted_dir().join(format!("before-{}", history::new_id(&self.dir)));
        }
        let id = self.id.get_or_insert_with(|| history::new_id(&self.dir)).clone();
        self.dir.join(id).join("before")
    }

    /// The model can work in this folder from now on.
    fn open_folder(&mut self, path: &std::path::Path, write: bool) {
        let known = self.spaces.of_folder(&path.to_string_lossy()).cloned();
        self.open_space(known.unwrap_or_else(|| Workspace::of(path, write)), write);
    }

    fn can_retain(&self) -> bool {
        self.folder.as_ref().is_some_and(|f| f.recovery.is_some()) && self.behind.is_none() && self.ctrl.config().ui.chat_history
    }

    fn undo(&mut self, message: usize, step: usize) -> Undo {
        let result = self.undo_with(message, step, Folder::undo);
        if result != Undo::Refused {
            self.store();
        }
        result
    }

    fn undo_with(&mut self, message: usize, step: usize, run: impl FnOnce(&Folder, &Step) -> Undo) -> Undo {
        let retain = self.can_retain();
        let Some(folder) = self.folder.as_ref().filter(|_| !self.busy()) else { return Undo::Refused };
        let Some(s) = self.messages.get_mut(message).and_then(|m| m.steps.get_mut(step)) else { return Undo::Refused };
        if s.change.as_ref().is_none_or(|c| !c.supports_undo() && !retain) || s.undone || matches!(s.outcome, Some(Undo::Review(_))) || !folder.belongs(s) {
            return Undo::Refused;
        }
        let result = run(folder, s);
        let lang = self.server.lang;
        if result == Undo::Refused {
            if let Some((settled, gone)) = self.settle(message, step) {
                // Not a failure: said for a while, like what is done. Several in one Undo all are said once.
                if self.tip != Some("folder_settled_recovery") {
                    self.tip = Some(if gone && retain { "folder_settled_recovery" } else { "folder_settled" });
                }
                self.tree.stale();
                self.repo_stale = true;
                return settled;
            }
        }
        let Some(s) = self.messages.get_mut(message).and_then(|m| m.steps.get_mut(step)) else { return Undo::Refused };
        if result != Undo::Refused {
            s.outcome = Some(result.clone());
        }
        match &result {
            Undo::Restored | Undo::Removed | Undo::Retained(_) | Undo::Settled | Undo::Gone => {
                s.undone = true;
                self.undone.insert(s.path.clone());
            }
            Undo::Refused | Undo::RolledBack => {
                let key = if result == Undo::Refused { "folder_not_undone" } else { "folder_rollback" };
                self.refused = Some(t(lang, key).replace("{file}", &s.path));
            }
            Undo::Review(place) => {
                self.refused = Some(t(lang, "folder_review").replace("{place}", place));
            }
        }
        self.tree.stale();
        self.repo_stale = true;
        result
    }

    /// After a refused undo of the last change to a file that still stands: when the file already holds what it had before
    /// that change, or before an earlier one, those changes were undone already (an undo the chat could not save, or by
    /// hand). Marks them undone without writing anything. A new file that is no longer there counts as such.
    /// Returns the outcome of this change, and whether a new file was among them.
    fn settle(&mut self, message: usize, step: usize) -> Option<(Undo, bool)> {
        let retain = self.can_retain();
        let folder = self.folder.as_ref()?;
        let first = self.messages.get(message)?.steps.get(step)?;
        let mut chain = vec![];
        'all: for (m, msg) in self.messages.iter().enumerate().rev() {
            for (i, s) in msg.steps.iter().enumerate().rev() {
                let Some(change) = &s.change else { continue };
                if s.path != first.path || s.origin != first.origin || s.undone || !folder.belongs(s) {
                    continue;
                }
                // Undoing goes backwards: only from the last change, and never past one waiting for review or kept.
                if matches!(s.outcome, Some(Undo::Review(_))) || !(change.supports_undo() || retain) {
                    break 'all;
                }
                chain.push((m, i, change.clone()));
            }
        }
        if chain.first().is_none_or(|(m, i, _)| (*m, *i) != (message, step)) {
            return None;
        }
        let now = folder.now(first)?;
        let mut settled = 0;
        for (n, (_, _, change)) in chain.iter().enumerate() {
            if now.as_deref() == Some(change.after.as_bytes()) {
                settled = n;
                break;
            }
            if now.as_deref() == change.before.as_deref().map(str::as_bytes) {
                settled = n + 1;
                break;
            }
        }
        if settled == 0 {
            return None;
        }
        let mut gone = false;
        for (m, i, change) in chain.iter().take(settled) {
            let s = &mut self.messages[*m].steps[*i];
            gone |= change.before.is_none();
            s.undone = true;
            s.outcome = Some(if change.before.is_some() { Undo::Settled } else { Undo::Gone });
            self.undone.insert(s.path.clone());
        }
        Some((self.messages[message].steps[step].outcome.clone()?, gone))
    }

    /// The last change of each file that still stands: undoing has to go backwards.
    fn can_undo(&self) -> Vec<(usize, usize)> {
        let mut seen = BTreeSet::new();
        let mut last = vec![];
        let retain = self.can_retain();
        let Some(folder) = self.folder.as_ref().filter(|_| !self.busy()) else { return last };
        for (m, message) in self.messages.iter().enumerate().rev() {
            for (i, s) in message.steps.iter().enumerate().rev() {
                let Some(change) = &s.change else { continue };
                // A retained creation still blocks earlier edits to the same name.
                if !s.undone && folder.belongs(s) && seen.insert(s.path.clone()) && !matches!(s.outcome, Some(Undo::Review(_)))
                    && (change.supports_undo() || retain) {
                    last.push((m, i));
                }
            }
        }
        last
    }

    fn undo_all(&mut self) {
        self.undo_all_with(Folder::undo);
    }

    fn undo_all_with(&mut self, run: impl Fn(&Folder, &Step) -> Undo) {
        let mut kept = BTreeSet::new(); // what has changed since then
        loop {
            let next = self.can_undo().into_iter().find(|(m, i)| !kept.contains(&self.messages[*m].steps[*i].path));
            let Some((m, i)) = next else { break };
            let result = self.undo_with(m, i, &run);
            // Each change on its own: what is already undone in the folder must not look pending after a crash. Nothing
            // more while the chat cannot be saved, and its reason stays in sight.
            if result != Undo::Refused && self.store() == Stored::Failed {
                return;
            }
            match result {
                Undo::Review(_) => break,
                Undo::Refused | Undo::RolledBack => {
                    kept.insert(self.messages[m].steps[i].path.clone());
                }
                _ => {}
            }
        }
        self.store();
    }

    /// The window grows to the left to make room for the folder and the changes, so that the chat does not move, and goes back
    /// without them.
    fn fit_the_sides(&mut self, ctx: &egui::Context) {
        let wanted = (if self.folder.is_some() { tree::WIDTH } else { 0.0 }, if self.changes.is_some() || self.editor.is_some() { changes::WIDTH } else { 0.0 });
        let had = std::mem::replace(&mut self.sides, wanted);
        let had_file = ctx.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<bool>(edit::field()), self.editor.is_some()));
        if had_file && self.editor.is_none() {
            // what there was to go back to in it
            egui::text_edit::TextEditState::default().store(ctx, edit::field());
            self.rest = true;
        }
        if wanted == had || ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return;
        }
        // (it may have been made wider meanwhile: the chat keeps its width)
        let changes = if wanted.1 < had.1 { -self.changes_width } else { wanted.1 - had.1 };
        let more = wanted.0 - had.0 + changes;
        let mut size = ctx.screen_rect().size() + Vec2::new(more, 0.0);
        if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
            let mut x = r.left() - more;
            if changes < 0.0 {
                x += std::mem::take(&mut self.moved);
            }
            let scale = ctx.pixels_per_point();
            if let Some((from, to)) = platform::screen_of_own_window(TITLE).map(|(a, b)| (a / scale, b / scale)) {
                size.x = size.x.min(to - from);
                let inside = x.min(to - size.x).max(from);
                if changes > 0.0 {
                    self.moved = x - inside;
                }
                x = inside;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(x, r.top())));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
    }

    /// The changes of the conversation, in order: message and step.
    fn all_changes(&self) -> Vec<(usize, usize)> {
        let of = |(m, message): (usize, &Message)| message.steps.iter().enumerate().filter(|s| s.1.change.is_some()).map(|s| (m, s.0)).collect::<Vec<_>>();
        self.messages.iter().enumerate().flat_map(of).collect()
    }

    /// Opens the changes of a step beside the chat, or closes them if they are there.
    fn see(&mut self, message: usize, step: usize, chat_width: f32) {
        let Some(change) = self.messages.get(message).and_then(|m| m.steps.get(step)).and_then(|s| s.change.clone()) else { return };
        if !self.can_leave_file(|| edit::Next::See(change.clone())) {
            return;
        }
        self.make_room(chat_width);
        self.editor = None;
        match &mut self.changes {
            Some(c) if Arc::ptr_eq(&c.change, &change) => self.changes = None,
            Some(c) => c.turn_to(change),
            None => self.changes = Some(changes::Shown::new(change)),
        }
    }

    /// Something is going to open beside the chat, that has this width, if there is nothing there yet.
    fn make_room(&mut self, chat_width: f32) {
        if self.changes.is_none() && self.editor.is_none() {
            self.beside = (chat_width, Instant::now());
        }
    }

    /// Width of what is beside the chat. None: the window is still growing.
    fn panel_width(&mut self, ui: &Ui, room: Rect) -> Option<f32> {
        let mut width = room.width() - self.beside.0;
        if width < changes::LEAST {
            if self.beside.1.elapsed() < Duration::from_millis(300) {
                ui.ctx().request_repaint();
                return None;
            }
            width = (room.width() / 2.0).min(changes::WIDTH);
        }
        self.changes_width = width;
        Some(width)
    }

    /// Draws them in what the window has at the left of the chat. Returns the width they take.
    fn changes_panel(&mut self, ui: &mut Ui, room: Rect) -> f32 {
        let Some(mut shown) = self.changes.take() else { return 0.0 };
        let all = self.all_changes();
        let is_it = |(m, s): &(usize, usize)| self.messages[*m].steps[*s].change.as_ref().is_some_and(|c| Arc::ptr_eq(c, &shown.change));
        // (not there: another conversation, or an answer that was asked again)
        let Some(at) = all.iter().position(is_it) else {
            ui.ctx().request_repaint();
            return 0.0;
        };
        let Some(width) = self.panel_width(ui, room) else {
            self.changes = Some(shown);
            return 0.0;
        };
        let rect = Rect::from_min_size(room.min, Vec2::new(width, room.height()));
        let (m, s) = all[at];
        let step = &self.messages[m].steps[s];
        let undo = (!step.undone).then(|| self.can_undo().contains(&(m, s)));
        let edit = self.folder.as_ref().is_some_and(|f| f.belongs(step));
        match shown.show(ui, rect, &step.path, (at + 1, all.len()), undo, edit, self.server.lang) {
            Some(changes::Clicked::Close) => {
                ui.ctx().request_repaint();
                return width;
            }
            Some(changes::Clicked::Undo) => {
                self.undo(m, s);
            }
            Some(changes::Clicked::Edit(line)) => {
                let path = step.path.clone();
                self.changes = Some(shown);
                self.open_file(&path, Some(line), 0.0);
                ui.ctx().request_repaint();
                return width;
            }
            Some(changes::Clicked::Move(by)) => {
                let to = all.get(at.wrapping_add_signed(by)).and_then(|(m, s)| self.messages[*m].steps[*s].change.clone());
                if let Some(change) = to {
                    shown.turn_to(change);
                }
            }
            None => {}
        }
        self.changes = Some(shown);
        width
    }

    fn attach(&mut self, path: &std::path::Path) {
        if path.is_dir() {
            return self.add_folder(path);
        }
        let all = Abilities { images: true, documents: true, ..Default::default() };
        match attach::look(path, if self.known { &self.abilities } else { &all }) {
            Ok(file) => {
                if !self.files.iter().any(|f| f.path == file.path) {
                    self.files.push(file);
                }
            }
            Err(r) => self.refused = Some(refuse(r, &path.file_name().unwrap_or_default().to_string_lossy(), self.server.lang)),
        }
    }

    /// (on Linux they come later, with those dropped on the window)
    #[cfg(target_os = "linux")]
    fn paste(&mut self, ctx: &egui::Context) {
        super::super::desktop::paste(ctx, None);
    }

    #[cfg(not(target_os = "linux"))]
    fn paste(&mut self, _ctx: &egui::Context) {
        let files = platform::clipboard_files();
        let files = if files.is_empty() { platform::clipboard_image().and_then(|png| attach::keep_pasted(&png)).into_iter().collect() } else { files };
        for f in files {
            self.attach(&f);
        }
    }

    /// Files dropped on the window, pasted, or that come from other windows.
    fn collect_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        let chosen = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        if !dropped.is_empty() || !chosen.is_empty() {
            self.refused = None;
        }
        for f in dropped.iter().chain(&chosen) {
            self.attach(f);
        }
        let exported = self.exported.lock().unwrap_or_else(|e| e.into_inner()).take();
        match exported {
            Some(Ok(())) => self.tip = Some("chat_exported"),
            Some(Err(e)) => self.refused = Some(self.t("chat_not_exported").replace("{error}", &e)),
            None => {}
        }
        let imports = std::mem::take(&mut *self.imports.lock().unwrap_or_else(|e| e.into_inner()));
        if !imports.is_empty() {
            self.import(ctx, imports);
        }
        let to_space = std::mem::take(&mut *self.to_space.lock().unwrap_or_else(|e| e.into_inner()));
        to_space.iter().for_each(|f| self.add_to_edited(f));
        #[cfg(target_os = "linux")]
        super::super::desktop::takes_files(!self.writes_in_file());
        #[cfg(windows)]
        {
            let pasting = ctx.input(|i| i.focused) && platform::pasting() && !self.writes_in_file();
            if pasting && !std::mem::replace(&mut self.pasting, pasting) {
                self.refused = None;
                self.paste(ctx);
            }
            self.pasting = pasting;
        }
        if self.photo.as_ref().is_some_and(|p| p.load(Ordering::SeqCst)) {
            self.photo = None;
        }
    }

    /// The window of the system to choose files, in a thread of its own: this one goes on drawing.
    fn choose_files(&mut self, ctx: &egui::Context, folder: bool) {
        self.choose_for(ctx, folder, self.inbox.clone());
    }

    /// A folder for the workspace that is being changed.
    fn choose_folder_to_add(&mut self, ctx: &egui::Context) {
        self.choose_for(ctx, true, self.to_space.clone());
    }

    fn choose_for(&mut self, ctx: &egui::Context, folder: bool, inbox: Arc<Mutex<Vec<PathBuf>>>) {
        if self.choosing.swap(true, Ordering::SeqCst) {
            return;
        }
        let (choosing, ctx, id) = (self.choosing.clone(), ctx.clone(), ctx.viewport_id());
        let choose = move || {
            let window = rfd::FileDialog::new();
            let files = if folder { window.pick_folder().into_iter().collect() } else { window.pick_files().unwrap_or_default() };
            inbox.lock().unwrap_or_else(|e| e.into_inner()).extend(files);
            choosing.store(false, Ordering::SeqCst);
            ctx.request_repaint_of(id);
        };
        let _ = std::thread::Builder::new().name("chat-files".into()).spawn(choose);
    }

    /// Asks for exported chats, in a thread of its own.
    fn choose_imports(&mut self, ctx: &egui::Context) {
        if self.choosing.swap(true, Ordering::SeqCst) {
            return;
        }
        let (imports, choosing, ctx, id, lang) = (self.imports.clone(), self.choosing.clone(), ctx.clone(), ctx.viewport_id(), self.server.lang);
        let (ctrl, server) = (self.ctrl.clone(), self.server.clone());
        let choose = move || {
            let window = rfd::FileDialog::new().set_title(t(lang, "chat_import_hint")).add_filter(t(lang, "chat_import_files"), &["html", "htm", "md"]);
            let files = spaces::read_imports(&window.pick_files().unwrap_or_default(), &ctrl, &server);
            imports.lock().unwrap_or_else(|e| e.into_inner()).extend(files);
            choosing.store(false, Ordering::SeqCst);
            ctx.request_repaint_of(id);
        };
        let _ = std::thread::Builder::new().name("chat-import".into()).spawn(choose);
    }

    /// Asks where, and writes the whole chat there (see `export.rs`), in a thread of its own.
    fn export(&mut self, ctx: &egui::Context) {
        let messages: Vec<Saved> = self.messages.iter().filter(|m| m.mine || !m.is_empty()).map(Message::to_saved).collect();
        if messages.is_empty() || self.choosing.swap(true, Ordering::SeqCst) {
            return;
        }
        (self.refused, self.tip) = (None, None);
        let lang = self.server.lang;
        let (title, at, model) = (history::title(&messages), platform::local_timestamp().1, self.server.name.clone());
        let chat = export::Chat { title, at, model, used: self.used, messages, lang };
        let (exported, choosing, ctx, id) = (self.exported.clone(), self.choosing.clone(), ctx.clone(), ctx.viewport_id());
        let save = move || {
            let window = rfd::FileDialog::new().add_filter(t(lang, "export_page"), &["html"]).add_filter("Markdown", &["md"]);
            // (without an extension: Windows adds the one of the type that is chosen)
            let name = export::file_name(&chat.title) + if cfg!(windows) { "" } else { ".html" };
            let path = window.set_title(t(lang, "chat_export")).set_file_name(name).save_file();
            if let Some(path) = path {
                let result = export::write(&path, &chat).map_err(|e| e.to_string());
                *exported.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            }
            choosing.store(false, Ordering::SeqCst);
            ctx.request_repaint_of(id);
        };
        let _ = std::thread::Builder::new().name("chat-export".into()).spawn(save);
    }

    /// The Camera app of Windows takes the photo: here only the new file is waited for, so nothing of this program uses
    /// the camera.
    fn take_photo(&mut self, ctx: &egui::Context) {
        self.stop_photo();
        self.refused = None;
        let Some(dir) = platform::open_camera() else {
            self.refused = Some(self.t("chat_no_camera").into());
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.photo = Some(stop.clone());
        let (inbox, ctx, id) = (self.inbox.clone(), ctx.clone(), ctx.viewport_id());
        let wait = move || {
            if let Some(photo) = attach::next_photo(&dir, &|| stop.load(Ordering::SeqCst)) {
                inbox.lock().unwrap_or_else(|e| e.into_inner()).push(photo);
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
            }
            stop.store(true, Ordering::SeqCst);
            ctx.request_repaint_of(id);
        };
        let _ = std::thread::Builder::new().name("chat-photo".into()).spawn(wait);
    }

    fn stop_photo(&mut self) {
        if let Some(stop) = self.photo.take() {
            stop.store(true, Ordering::SeqCst);
        }
    }

    /// Finds out what the loaded model can do.
    fn ask_about_the_model(&mut self, ctx: &egui::Context) {
        let target = self.server.ready().then(|| (self.server.access.generation, self.server.model.clone()));
        if self.asked_about == target {
            if let Some(told) = self.told.lock().unwrap_or_else(|e| e.into_inner()).take() {
                self.abilities = told;
                self.known = true;
            }
            return;
        }
        // Give each generation its own mailbox, even when the model name is unchanged.
        self.told = Default::default();
        self.abilities = Abilities::default();
        self.known = false;
        self.asked_about = target;
        if self.asked_about.is_none() {
            return;
        }
        let (cfg, model, told) = (self.ctrl.config(), self.server.model.clone(), self.told.clone());
        let (ctx, id) = (ctx.clone(), ctx.viewport_id());
        let ask = move || {
            if let Some(a) = api::abilities(&cfg, &model) {
                *told.lock().unwrap_or_else(|e| e.into_inner()) = Some(a);
                ctx.request_repaint_of(id);
            }
        };
        let _ = std::thread::Builder::new().name("chat-model".into()).spawn(ask);
    }

    /// What has arrived since the last frame.
    fn receive(&mut self, ctx: &egui::Context) {
        let Some(request) = &self.running else { return };
        let reply = request.look();
        if let Some(m) = self.messages.last_mut() {
            if m.steps.len() < reply.steps.len() {
                m.steps.extend_from_slice(&reply.steps[m.steps.len()..]);
                m.steps.iter().for_each(|s| fonts_for(ctx, &s.detail));
                self.tree.stale();
            }
            if m.trace.len() < reply.trace.len() {
                m.trace.extend_from_slice(&reply.trace[m.trace.len()..]);
            }
            // what it said before using its tools is one of the steps now
            if !reply.text.starts_with(m.text.as_str()) {
                m.text.clear();
                m.doc = Doc::default();
            }
        }
        if let Some(m) = self.messages.last_mut().filter(|m| m.text.len() < reply.text.len()) {
            let new = &reply.text[m.text.len()..];
            fonts_for(ctx, new);
            m.text.push_str(new);
            m.follow();
            if m.doc.formulas {
                fonts_for(ctx, SYMBOLS);
            }
        }
        if let Some(m) = self.messages.last_mut().filter(|_| !reply.thoughts.is_empty()) {
            m.thought_for = reply.thought_for();
            if m.thoughts.len() < reply.thoughts.len() {
                m.thoughts.push_str(&reply.thoughts[m.thoughts.len()..]);
                m.follow_thoughts(ctx);
            }
        }
        self.used = reply.used().unwrap_or(self.used);
        self.speed = reply.speed();
        let Some(end) = reply.end.clone() else { return };
        if let (Some(m), Some(first)) = (self.messages.last_mut(), reply.first_after()) {
            let first = decimal(format!("{first:.1}"), self.server.lang);
            m.note = t(self.server.lang, "chat_note").replace("{tokens}", &reply.written().to_string()).replace("{first}", &first);
        }
        let full = reply.full;
        drop(reply);
        self.full = full || end == Err(Problem::TooLong);
        if end.is_ok() {
            self.ctrl.send(Cmd::ChatSucceeded(self.request_generation));
        }
        let limited = end == Err(Problem::ReplyLimit);
        match end {
            Err(p) => self.problem = Some(explain(&p, &self.server, &self.ctrl.config().base_url())),
            Ok(()) if full => self.problem = Some(explain(&Problem::TooLong, &self.server, "")),
            Ok(()) => {}
        }
        self.finish_reply(limited);
    }

    /// Without a word of reply, the question goes back to where it was written, to change it or try again; or the reply
    /// there was before, to its place.
    fn finish(&mut self) {
        self.finish_reply(false);
    }

    fn finish_reply(&mut self, limited: bool) {
        let was_running = self.running.take().is_some();
        self.rest = true;
        self.repo_stale = true;
        if self.messages.last().is_some_and(|m| !m.mine && m.is_empty() && (!limited || m.thoughts.is_empty())) {
            self.messages.pop();
            (self.used, self.speed) = (self.used_before, None);
            if self.aside.as_ref().is_some_and(|a| a.draft.is_none()) {
                self.put_back();
            } else if let Some(question) = self.messages.pop() {
                let typed = std::mem::take(&mut self.input);
                self.input = if typed.trim().is_empty() { question.text } else { format!("{}\n{typed}", question.text) };
                self.files.splice(0..0, question.files);
                self.focus = true;
            }
        } else if was_running {
            self.aside = None; // the new one is here
            self.store();
        }
    }

    /// Saves the conversation, unless it is an incognito one or the user does not want them.
    fn store(&mut self) -> Stored {
        if self.behind.is_some() || !self.ctrl.config().ui.chat_history {
            return Stored::Off;
        }
        let mut saved: Vec<Saved> = self.messages.iter().map(Message::to_saved).collect();
        let entry = Entry {
            id: self.id.get_or_insert_with(|| history::new_id(&self.dir)).clone(),
            title: history::title(&saved),
            updated: platform::local_timestamp().1,
            used: self.used,
            used_before: self.used_before,
            model: self.server.name.clone(),
            workspace: self.space.as_ref().map(|s| s.id.clone()).unwrap_or_default(),
            folder: self.folder.as_ref().and_then(|f| f.paths().into_iter().next()).unwrap_or_default(),
            folder_write: self.folder.as_ref().is_some_and(Folder::can_write),
        };
        match history::save(&self.dir, &entry, &mut saved) {
            Ok(()) => {
                // the pasted images have moved
                self.messages.iter_mut().zip(saved).for_each(|(m, s)| m.files = s.files);
                Stored::Saved
            }
            Err(e) => {
                self.refused = Some(self.t("chat_not_saved").replace("{error}", &e.to_string()));
                Stored::Failed
            }
        }
    }

    /// An empty chat. The one there was is already saved.
    fn new_chat(&mut self) {
        if self.running.is_some() && self.messages.last().is_some_and(|m| !m.is_empty()) {
            self.finish();
        }
        self.clear();
        self.id = None;
        self.panel = None;
        self.undone.clear();
        self.edited.clear();
        // the folder is still the one of the work in hand
        if let Some(f) = self.folder.take() {
            let copies = self.copies();
            self.folder = Some(f.again(copies));
        }
    }

    fn open_saved(&mut self, ctx: &egui::Context, id: &str) {
        self.panel = None;
        self.leave_incognito();
        if self.id.as_deref() == Some(id) {
            return;
        }
        let Some((entry, saved)) = history::load(&self.dir, id) else {
            self.refused = Some(self.t("chat_not_opened").into());
            return;
        };
        (self.folder, self.space) = (None, None);
        self.new_chat();
        self.show_saved(ctx, saved);
        (self.id, self.used, self.used_before) = (Some(entry.id), entry.used, entry.used_before);
        match self.spaces.get(&entry.workspace).cloned() {
            Some(space) => {
                self.open_space(space, entry.folder_write);
            }
            None if !entry.folder.is_empty() => self.open_folder(std::path::Path::new(&entry.folder), entry.folder_write),
            None => {}
        }
    }

    fn show_saved(&mut self, ctx: &egui::Context, saved: Vec<Saved>) {
        self.messages = saved.into_iter().map(Message::from_saved).collect();
        for m in &self.messages {
            fonts_for(ctx, &m.text);
            if m.doc.formulas {
                fonts_for(ctx, SYMBOLS);
            }
        }
    }

    fn delete_saved(&mut self, id: &str) {
        if let Err(e) = history::delete(&self.dir, id) {
            self.refused = Some(e.to_string());
        }
        let this = |c: &Option<String>| c.as_deref() == Some(id);
        if this(&self.id) {
            self.clear();
            self.id = None;
        }
        if self.behind.as_ref().is_some_and(|b| this(&b.id)) {
            self.behind = Some(Conversation::default());
        }
        self.panel = Some(self.saved_chats());
    }

    pub fn show_models(&mut self, rows: Vec<ModelRow>) {
        let chosen = rows.iter().position(|r| r.current).unwrap_or(0);
        let context = rows.get(chosen).map_or(0, |r| r.context);
        self.close_panels();
        self.models = Some(Models { rows, chosen, context });
    }

    fn saved_chats(&self) -> Panel {
        Panel::load(&self.dir, self.recovery.clone())
    }

    /// From now on nothing is saved; the chat there was waits behind.
    fn enter_incognito(&mut self) {
        if self.behind.is_some() {
            return;
        }
        self.finish();
        if self.editing() {
            self.put_back();
        }
        self.behind = Some(self.swap(Conversation::default()));
        self.panel = None;
    }

    /// Forgets the incognito chat, its pasted images too, and goes back to the one before.
    fn leave_incognito(&mut self) {
        let Some(before) = self.behind.take() else { return };
        self.running = None;
        self.summary = None;
        self.aside = None;
        let gone = self.swap(before);
        if let Some(f) = &gone.folder {
            f.forget_copies();
        }
        for f in gone.files.iter().chain(gone.messages.iter().flat_map(|m| &m.files)) {
            if f.path.starts_with(attach::pasted_dir()) {
                let _ = std::fs::remove_file(&f.path);
            }
        }
    }

    fn swap(&mut self, new: Conversation) -> Conversation {
        (self.problem, self.refused, self.tip, self.full) = (None, None, None, false);
        self.summary = None;
        self.focus = true;
        self.tree = Default::default();
        self.undone.clear();
        self.edited.clear();
        Conversation {
            id: std::mem::replace(&mut self.id, new.id),
            messages: std::mem::replace(&mut self.messages, new.messages),
            input: std::mem::replace(&mut self.input, new.input),
            files: std::mem::replace(&mut self.files, new.files),
            used: std::mem::replace(&mut self.used, new.used),
            used_before: std::mem::replace(&mut self.used_before, new.used_before),
            speed: std::mem::replace(&mut self.speed, new.speed),
            folder: std::mem::replace(&mut self.folder, new.folder),
            space: std::mem::replace(&mut self.space, new.space),
        }
    }

    fn clear(&mut self) {
        self.running = None;
        (self.summary, self.tip, self.full) = (None, None, false);
        self.aside = None;
        self.messages.clear();
        self.problem = None;
        (self.used, self.speed) = (0, None);
        self.focus = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, class: egui::ViewportClass) {
        INCOGNITO.set(self.behind.is_some());
        self.ask_about_the_model(ctx);
        self.collect_files(ctx);
        self.receive(ctx);
        self.receive_summary(ctx);
        self.follow_git(ctx);
        self.fit_the_sides(ctx);
        if class == egui::ViewportClass::Embedded {
            // a system without several windows
            egui::Window::new(TITLE).title_bar(false).fixed_size(SIZE).show(ctx, |ui| self.content(ui));
            return;
        }
        egui::CentralPanel::default().frame(egui::Frame::default().fill(background())).show(ctx, |ui| self.content(ui));
        ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("chat-edge"))).rect_stroke(
            ctx.screen_rect(),
            8.0,
            Stroke::new(1.0f32, rule()),
            egui::StrokeKind::Inside,
        );
        resize_edges(ctx);
        if self.frames < 3 {
            self.frames += 1;
            #[cfg(windows)]
            platform::round_own_window(TITLE, !is_light());
            ctx.request_repaint();
            ctx.request_repaint_of(egui::ViewportId::ROOT); // the main window waits for this one to go away
        }
        if self.frames >= 3 && !ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            self.size = Some(ctx.screen_rect().size());
        }
        ctx.input(|i| {
            let v = i.viewport();
            if let (Some(outer), Some(inner), false) = (v.outer_rect, v.inner_rect, v.minimized.unwrap_or(false)) {
                self.rect = Some(Rect::from_min_size(outer.min, inner.size()));
            }
        });
        super::super::tray::UNSAVED.store(self.editor.as_ref().is_some_and(edit::Editor::unsaved), Ordering::SeqCst);
        let close = ctx.input(|i| i.viewport().close_requested()) || std::mem::take(&mut self.close_now);
        if close && !self.can_leave_file(|| edit::Next::Window) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.request_repaint();
        } else if close {
            // what had arrived stays for when it opens again
            self.finish();
            self.summary = None;
            self.leave_incognito();
            self.close_panels();
            self.question = None;
            self.waiting.clear();
            self.stop_photo();
            self.closed = true;
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    pub fn content(&mut self, ui: &mut Ui) {
        let mut all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, background());
        if let Some(folder) = self.folder.clone() {
            let side = Rect::from_min_size(all.min, Vec2::new(tree::WIDTH.min(all.width() / 2.0), all.height()));
            let marks = folder::marks(self.messages.iter().flat_map(|m| &m.steps).filter(|s| s.change.is_none() || folder.belongs(s)));
            let undoable = !self.can_undo().is_empty();
            let open = self.editor.as_ref().map(|e| e.path.clone());
            match self.tree.show(ui, side, &folder, &marks, open.as_deref(), undoable, self.can_retain(), self.server.lang) {
                Some(tree::Clicked::Close) => self.leave_space(),
                Some(tree::Clicked::Write(on)) => self.let_write(on),
                Some(tree::Clicked::File(path)) => self.open_file(&path, None, all.width() - side.width()),
                Some(tree::Clicked::Mention(path)) => {
                    if !self.input.is_empty() && !self.input.ends_with([' ', '\n']) {
                        self.input.push(' ');
                    }
                    self.input.push_str(&path);
                    self.input.push(' ');
                    self.focus = true;
                }
                Some(tree::Clicked::UndoAll) => self.undo_all(),
                None => {}
            }
            all.min.x = side.right();
        }
        all.min.x += if self.editor.is_some() { self.file_panel(ui, all) } else { self.changes_panel(ui, all) };
        self.title(ui, Rect::from_min_size(all.min, Vec2::new(all.width(), TITLE_H)));
        let rest = Rect::from_min_max(all.min + Vec2::new(0.0, TITLE_H), all.max);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rest).layout(Layout::top_down(Align::Min)));
        let margin = egui::Margin { left: MARGIN as i8, right: MARGIN as i8, top: 8, bottom: 8 };
        egui::TopBottomPanel::bottom("chat-bottom")
            .show_separator_line(false)
            .frame(egui::Frame::default().inner_margin(margin))
            .show_inside(&mut ui, |ui| {
                self.notice(ui);
                self.composer(ui);
            });
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(&mut ui, |ui| {
            self.conversation(ui);
            let over = ui.input(|i| i.raw.hovered_files.first().map(|f| f.path.as_ref().is_some_and(|p| p.is_dir())));
            if let Some(folder) = over {
                let rect = ui.max_rect().shrink2(Vec2::new(MARGIN, 10.0));
                ui.painter().rect_filled(ui.max_rect(), 0.0, shade());
                ui.painter().rect_stroke(rect, 10.0, Stroke::new(1.5f32, accent()), egui::StrokeKind::Inside);
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, self.t(if folder { "chat_drop_folder" } else { "chat_drop" }), semibold(17.0), fg());
            }
            self.history_panel(ui.ctx(), ui.max_rect());
            self.models_panel(ui.ctx(), ui.max_rect());
            self.show_spaces(ui.ctx(), ui.max_rect());
            self.show_commit(ui.ctx(), ui.max_rect());
            self.show_question(ui.ctx(), ui.max_rect());
        });
    }

    /// Model, context in use and window buttons. The line under them is the context too.
    fn title(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let drag = ui.interact(rect, egui::Id::new("chat-drag"), Sense::click_and_drag());
        if drag.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Min)));
        buttons.spacing_mut().item_spacing.x = 0.0;
        if tall_window_button(&mut buttons, WinButton::Close, TITLE_H - 2.0).clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if tall_window_button(&mut buttons, WinButton::Minimize, TITLE_H - 2.0).clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        let (place, resp) = buttons.allocate_exact_size(Vec2::new(40.0, TITLE_H - 2.0), Sense::click());
        let on = self.behind.is_some();
        if on {
            buttons.painter().rect_filled(Rect::from_center_size(place.center(), Vec2::new(30.0, 24.0)), 6.0, alpha(fg2(), 40));
        }
        let color = if on || resp.hovered() { accent() } else { fg2() };
        ghost(buttons.painter(), place.center(), 15.0, color, on);
        let hint = self.t(if on { "chat_incognito_leave" } else { "chat_incognito" });
        if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked() {
            if on {
                self.leave_incognito();
            } else {
                self.enter_incognito();
            }
            ctx.request_repaint(); // with its new look
        }
        let something = self.messages.iter().any(|m| !m.mine && !m.is_empty());
        let (place, resp) = buttons.allocate_exact_size(Vec2::new(34.0, TITLE_H - 2.0), if something { Sense::click() } else { Sense::hover() });
        let color = match (something, resp.hovered()) {
            (false, _) => alpha(fg3(), 110),
            (_, true) => accent(),
            _ => fg2(),
        };
        share(buttons.painter(), place.center(), 15.0, color);
        let resp = if something { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
        if resp.on_hover_text(self.t("chat_export")).clicked() {
            self.export(&ctx);
        }
        let end = buttons.min_rect().left() - 12.0;

        let lang = self.server.lang;
        let total = self.server.context.unwrap_or(0);
        let p = ui.painter();
        let y = rect.top() + (TITLE_H - 2.0) / 2.0;
        let amounts = if total > 0 { format!("{} / {}", tokens(self.used, lang), tokens(total, lang)) } else { tokens(self.used, lang) };
        let percent = percent(self.used, total).filter(|_| self.server.percent_used);
        let count = percent.unwrap_or_else(|| amounts.clone());
        let count = p.layout_no_wrap(count, FontId::proportional(12.0), fg3());
        let mut name = egui::text::LayoutJob::simple_singleline(self.server.name.clone(), semibold(14.0), fg());
        name.wrap = egui::text::TextWrapping::truncate_at_width(end - rect.left() - MARGIN - 10.0 - count.size().x);
        let name = p.layout_job(name);
        let x = rect.left() + MARGIN;
        let after = x + name.size().x + 10.0;
        let place = Rect::from_min_size(Pos2::new(after, y + 1.0 - count.size().y / 2.0), count.size());
        let button = Rect::from_min_max(Pos2::new(x - 6.0, y - 13.0), Pos2::new(place.right() + 6.0, y + 13.0));
        let resp = ui.interact(button, egui::Id::new("chat-model"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if resp.hovered() || self.models.is_some() {
            ui.painter().rect_filled(button, 6.0, alpha(raised(), 140));
        }
        ui.painter().galley(Pos2::new(x, y - name.size().y / 2.0), name, fg());
        ui.painter().galley(place.min, count, fg3());
        if resp.on_hover_text(format!("{}\n{}: {amounts}", t(lang, "chat_models"), t(lang, "chat_context"))).clicked() {
            if self.models.take().is_none() {
                self.wants = Some(Want::Models);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        }
        let p = ui.painter();

        let line = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 2.0), rect.max);
        p.rect_filled(line, 0.0, rule());
        if total > 0 {
            let part = (self.used as f32 / total as f32).min(1.0);
            p.rect_filled(Rect::from_min_size(line.min, Vec2::new(line.width() * part, 2.0)), 0.0, accent_fill());
        }
    }

    fn conversation(&mut self, ui: &mut Ui) {
        if self.messages.is_empty() && self.problem.is_none() {
            let c = ui.max_rect().center();
            let incognito = self.behind.is_some();
            let (title, hint) = if incognito { ("chat_incognito_title", "chat_incognito_hint") } else { ("chat_hello", "chat_drop_hint") };
            ui.painter().text(c - Vec2::new(0.0, 12.0), Align2::CENTER_CENTER, self.t(title), semibold(20.0), fg());
            if incognito || platform::takes_drops() {
                ui.painter().text(c + Vec2::new(0.0, 16.0), Align2::CENTER_CENTER, self.t(hint), FontId::proportional(13.0), fg3());
            }
            if incognito {
                ghost(ui.painter(), c - Vec2::new(0.0, 58.0), 38.0, fg3(), false);
                let disk = |o: &config::LaunchOption| !matches!(o.value.trim(), "" | "0");
                if self.ctrl.config().option("conv_disk").is_some_and(disk) {
                    let text = written(self.t("chat_incognito_disk"), FontId::proportional(12.5), fg2(), 300.0);
                    let galley = ui.painter().layout_job(egui::text::LayoutJob { halign: Align::Center, ..text });
                    ui.painter().galley(c + Vec2::new(0.0, 40.0), galley, fg2());
                }
            }
            return;
        }
        let (lang, size) = (self.server.lang, self.server.size);
        let thinking_now = self.running.as_ref().is_some_and(|r| r.look().is_thinking());
        let doing = self.running.as_ref().map(|r| {
            let r = r.look();
            if let Some((tool, path)) = &r.doing {
                return tree::doing(lang, tool, path);
            }
            match r.prompt {
                _ if !r.steps.is_empty() && r.text.is_empty() && !r.is_thinking() => "…".into(),
                _ if !r.text.is_empty() || !r.thoughts.is_empty() => String::new(),
                _ if r.waiting() => t(lang, "chat_waiting").into(),
                // (a short one is read at once)
                Some((read, total)) if total > 2000 => t(lang, "chat_reading").replace("{read}", &tokens(read, lang)).replace("{total}", &tokens(total, lang)),
                _ => "…".into(),
            }
        });
        if doing.as_ref().is_some_and(|d| !d.is_empty()) {
            ui.ctx().request_repaint_after(Duration::from_secs(1)); // nothing may arrive while it waits
        }
        let mut copy = None;
        let (mut now, mut out_of_sight) = (false, false);
        let (mut again, mut edit, mut undo) = (false, false, None);
        let can_undo = self.can_undo();
        let (beside, chat_width) = (self.changes.as_ref().map(|c| c.change.clone()), ui.max_rect().width());
        let can_change = self.aside.is_none() && !self.busy();
        let ready = self.server.ready();
        let can_hurry = self.abilities.answer_now && !self.hurried;
        let talk = egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            let width = ui.available_width() - 2.0 * MARGIN;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.add_space(MARGIN);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(10.0);
                    let last = self.messages.len().saturating_sub(1);
                    for (i, m) in self.messages.iter_mut().enumerate() {
                        if m.mine {
                            let top = ui.cursor().min;
                            ui.horizontal_top(|ui| {
                                ui.add_space(14.0);
                                ui.vertical(|ui| {
                                    for f in &m.files {
                                        chip(ui, f, lang, false);
                                        ui.add_space(5.0);
                                    }
                                    m.shown.show(ui, &m.text, semibold(size), fg(), width - 14.0);
                                });
                            });
                            let bar = Rect::from_min_max(top, Pos2::new(top.x + 3.0, ui.cursor().top()));
                            ui.painter().rect_filled(bar, 1.5, accent_fill());
                            ui.add_space(12.0);
                            continue;
                        }
                        let growing = doing.is_some() && i == last;
                        let look = markdown::Look { size, color: fg(), width, lang };
                        ui.push_id(i, |ui| {
                            if !m.thoughts.is_empty() {
                                let thinking = growing && thinking_now;
                                let (seen, clicked) = ui.push_id("thoughts", |ui| m.show_thoughts(ui, thinking, thinking && can_hurry, look)).inner;
                                now |= clicked;
                                out_of_sight = thinking && !seen;
                            }
                            if !m.steps.is_empty() {
                                let of_this = can_undo.iter().filter(|u| u.0 == i).map(|u| u.1).collect();
                                if let Some(used) = tree::steps(ui, &m.steps, &mut m.steps_shown, &of_this, beside.as_ref(), look) {
                                    undo = Some((i, used));
                                }
                            }
                            markdown::show(ui, &mut m.doc, growing, look);
                        });
                        match &doing {
                            Some(d) if i == last => {
                                if !d.is_empty() {
                                    ui.label(RichText::new(d).size(13.0).color(fg2()));
                                }
                            }
                            _ => {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    if text_button(ui, t(lang, "copy"), fg3()).clicked() {
                                        copy = Some(i);
                                    }
                                    // (another reply would start from files that this one has changed)
                                    if i == last && can_change && !m.has_changes() {
                                        ui.add_space(14.0);
                                        if ready {
                                            again = text_button(ui, t(lang, "chat_again"), fg3()).clicked();
                                            ui.add_space(14.0);
                                        }
                                        edit = text_button(ui, t(lang, "chat_edit"), fg3()).clicked();
                                        ui.add_space(14.0);
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.add(egui::Label::new(RichText::new(&m.note).size(11.5).color(fg3())).selectable(false).truncate()).on_hover_text(&m.model);
                                    });
                                });
                            }
                        }
                        ui.add_space(16.0);
                    }
                    if let Some(p) = &self.problem {
                        ui.add(egui::Label::new(RichText::new(p).size(13.0).color(error_color())).wrap());
                        ui.add_space(12.0);
                    }
                });
            });
        });
        // egui follows the end of the text one frame late: what is at the bottom, like the edge of a box of code that is being
        // written, would go down a line and up again each time. Drawn again before it is seen, it stays where it is
        let (height, room) = (talk.content_size.y, talk.inner_rect.height());
        let at_the_end = height > room && talk.state.offset.y + room > height - 1.0;
        if std::mem::replace(&mut self.talk_height, height) != height && at_the_end {
            ui.ctx().request_discard("the conversation grew");
        }
        if out_of_sight && can_hurry {
            // the thinking being read pushes its line out of the window, but the button has to be at hand
            let area = ui.max_rect();
            let place = Rect::from_min_max(Pos2::new(area.right() - MARGIN - 120.0, area.top() + 8.0), Pos2::new(area.right() - MARGIN, area.top() + 36.0));
            let mut over = ui.new_child(egui::UiBuilder::new().max_rect(place).layout(Layout::right_to_left(Align::Min)));
            over.style_mut().visuals.widgets.inactive.weak_bg_fill = panel();
            let back = over.painter().add(egui::Shape::Noop);
            now |= answer_now(&mut over, lang);
            over.painter().set(back, egui::Shape::rect_filled(over.min_rect().expand(2.0), 8.0, background()));
        }
        if let Some((m, used)) = undo {
            match used {
                tree::Used::Undo(step) => {
                    self.undo(m, step);
                }
                tree::Used::See(step) => self.see(m, step, chat_width),
            }
            ui.ctx().request_repaint();
        }
        if again {
            self.again(&ui.ctx().clone());
        } else if edit {
            self.edit();
        }
        if let Some(r) = self.running.as_ref().filter(|_| now) {
            self.hurried = r.answer_now().is_some();
        }
        if let Some(m) = copy.and_then(|i| self.messages.get(i)) {
            crate::ui::copy(ui.ctx(), &m.text);
        }
    }

    /// The saved chats, over the conversation (`area`).
    fn history_panel(&mut self, ctx: &egui::Context, area: Rect) {
        let Some(history) = &self.panel else { return };
        const ROW: f32 = 42.0;
        const HEAD: f32 = 60.0;
        let lang = self.server.lang;
        let cover = egui::Area::new(egui::Id::new("chat-shade")).order(egui::Order::Middle).fixed_pos(area.min).fade_in(false);
        let outside = cover.show(ctx, |ui| {
            ui.painter().rect_filled(area, 0.0, shade());
            ui.allocate_rect(area, Sense::click()).clicked()
        });
        let saving = self.ctrl.config().ui.chat_history;
        let notice = if saving { 0.0 } else { 24.0 };
        let extra = notice + if history.recovery.is_some() { ROW } else { 0.0 };
        let wanted = HEAD + extra + ROW * history.chats.len().max(1) as f32 + 8.0;
        let size = Vec2::new(area.width() - 2.0 * MARGIN, wanted.min(area.height() - 16.0));
        let at = Pos2::new(area.left() + MARGIN, area.bottom() - size.y);
        let mut choice = None;
        let over = egui::Area::new(egui::Id::new("chat-history")).order(egui::Order::Foreground).fixed_pos(at).fade_in(false);
        over.show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::click());
            ui.painter().rect(rect, 10.0, panel(), Stroke::new(1.0f32, rule()), egui::StrokeKind::Inside);
            let title = Pos2::new(rect.left() + 18.0, rect.top() + 30.0);
            ui.painter().text(title, Align2::LEFT_CENTER, t(lang, "chat_history"), semibold(15.0), fg());
            let (new, import) = (t(lang, "chat_new"), t(lang, "chat_import"));
            let (w, at) = (spaces::button_width(ui, new), Pos2::new(rect.right() - 14.0, rect.top() + 14.0));
            if spaces::panel_button(ui, at, w, "chat-new", new, true, true).on_hover_text("Ctrl+N").clicked() {
                choice = Some(Choice::New);
            }
            let at = at - Vec2::new(w + 8.0, 0.0);
            if spaces::panel_button(ui, at, spaces::button_width(ui, import), "chat-import", import, false, true).on_hover_text(t(lang, "chat_import_hint")).clicked() {
                choice = Some(Choice::Import);
            }
            let middle = Pos2::new(rect.center().x, rect.top() + HEAD + extra + ROW / 2.0 - 4.0);
            if !saving {
                let at = Pos2::new(rect.left() + 18.0, rect.top() + HEAD + 8.0);
                ui.painter().text(at, Align2::LEFT_CENTER, t(lang, "chat_history_off"), FontId::proportional(12.0), accent());
            }
            if history.recovery.is_some() {
                let at = Pos2::new(rect.right() - 14.0, rect.top() + HEAD + notice);
                let open = spaces::panel_button(ui, at, rect.width() - 28.0, "chat-recovery", t(lang, if history.review { "recovery_review" } else { "recovery_open" }), false, true);
                if open.on_hover_text(t(lang, "recovery_hint")).clicked() {
                    choice = Some(Choice::Recovery);
                }
            }
            if history.chats.is_empty() {
                ui.painter().text(middle, Align2::CENTER_CENTER, t(lang, "chat_no_history"), FontId::proportional(13.0), fg3());
            }
            let list = Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.top() + HEAD + extra), rect.max - Vec2::new(8.0, 8.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
            ui.spacing_mut().item_spacing.y = 2.0;
            let now = platform::local_timestamp().1;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(&mut ui, ROW - 2.0, history.chats.len(), |ui, rows| {
                for chat in &history.chats[rows] {
                    let open = self.id.as_deref() == Some(chat.id.as_str());
                    let asking = history.asking.as_deref() == Some(chat.id.as_str());
                    if let Some(c) = history_row(ui, chat, open, asking, &now, self.server.context, lang) {
                        choice = Some(c);
                    }
                }
            });
        });
        match choice {
            Some(Choice::New) => self.new_chat(),
            Some(Choice::Import) => self.choose_imports(ctx),
            Some(Choice::Recovery) => {
                let opened = history.recovery.as_deref().is_some_and(|p| {
                    platform::recovery_folder(p) && p.to_str().is_some_and(|s| platform::open(&format!("{s}/")))
                });
                self.panel = None;
                if !opened {
                    self.refused = Some(self.t("recovery_unavailable").into());
                }
            }
            Some(Choice::Open(id)) => self.open_saved(ctx, &id),
            Some(Choice::Delete(id)) => self.delete_saved(&id),
            Some(Choice::Ask(id)) => {
                if let Some(p) = &mut self.panel {
                    p.asking = id;
                }
            }
            None if outside.inner => self.panel = None,
            None => return,
        }
        ctx.request_repaint();
    }

    /// The models there are and the context to start with, under the name of the one in use.
    fn models_panel(&mut self, ctx: &egui::Context, area: Rect) {
        let Some(models) = &self.models else { return };
        const ROW: f32 = 52.0;
        const HEAD: f32 = 50.0;
        const FOOT: f32 = 124.0;
        let lang = self.server.lang;
        let size_of = |n: u64| short_tokens(&n.to_string());
        let cover = egui::Area::new(egui::Id::new("chat-shade")).order(egui::Order::Middle).fixed_pos(area.min).fade_in(false);
        let outside = cover.show(ctx, |ui| {
            ui.painter().rect_filled(area, 0.0, shade());
            ui.allocate_rect(area, Sense::click()).clicked()
        });
        let wanted = HEAD + ROW * models.rows.len() as f32 + FOOT;
        let size = Vec2::new(area.width() - 2.0 * MARGIN, wanted.min(area.height() - 16.0));
        let at = Pos2::new(area.left() + MARGIN, area.top() + 8.0);
        let (mut chosen, mut context, mut start) = (models.chosen, models.context, false);
        let over = egui::Area::new(egui::Id::new("chat-models-panel")).order(egui::Order::Foreground).fixed_pos(at).fade_in(false);
        over.show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::click());
            ui.painter().rect(rect, 10.0, panel(), Stroke::new(1.0f32, rule()), egui::StrokeKind::Inside);
            let title = Pos2::new(rect.left() + 18.0, rect.top() + 26.0);
            ui.painter().text(title, Align2::LEFT_CENTER, t(lang, "chat_model_title"), semibold(15.0), fg());

            let list = Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.top() + HEAD), Pos2::new(rect.right() - 8.0, rect.bottom() - FOOT));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
            inner.spacing_mut().item_spacing.y = 2.0;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(&mut inner, ROW - 2.0, models.rows.len(), |ui, rows| {
                for i in rows {
                    let m = &models.rows[i];
                    let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW - 2.0), Sense::click());
                    if i == chosen || resp.hovered() {
                        ui.painter().rect_filled(row, 7.0, if i == chosen { raised() } else { alpha(raised(), 110) });
                    }
                    if m.current {
                        ui.painter().rect_filled(Rect::from_min_size(row.min + Vec2::new(0.0, 14.0), Vec2::new(3.0, 22.0)), 1.5, accent());
                    }
                    let mut name = egui::text::LayoutJob::simple_singleline(m.name.clone(), FontId::proportional(13.5), fg());
                    name.wrap = egui::text::TextWrapping::truncate_at_width(row.width() - 24.0);
                    let name = ui.painter().layout_job(name);
                    ui.painter().galley(row.min + Vec2::new(12.0, 7.0), name, fg());
                    let mut about = t(lang, "chat_model_up_to").replace("{max}", &size_of(m.max));
                    if let Some(best) = m.recommended.filter(|b| *b < m.max) {
                        about += &format!(" · {}", t(lang, "chat_model_best").replace("{best}", &size_of(best)));
                    }
                    ui.painter().text(row.min + Vec2::new(12.0, 36.0), Align2::LEFT_CENTER, about, FontId::proportional(12.0), fg3());
                    if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(&m.name).clicked() {
                        (chosen, context) = (i, m.context);
                    }
                }
            });

            let foot = Rect::from_min_max(Pos2::new(rect.left() + 18.0, rect.bottom() - FOOT), rect.max - Vec2::new(14.0, 12.0));
            ui.painter().hline(foot.x_range(), foot.top() + 4.0, Stroke::new(1.0f32, rule()));
            ui.painter().text(Pos2::new(foot.left(), foot.top() + 22.0), Align2::LEFT_CENTER, t(lang, "chat_model_context"), FontId::proportional(12.5), fg2());
            let Some(m) = models.rows.get(chosen) else { return };
            // the same bar of the main window, with the amounts it sticks to and the value to type it
            const BOX: f32 = 84.0;
            let least = m.stops.first().copied().unwrap_or(4096).min(m.max);
            let line = Rect::from_min_size(Pos2::new(foot.left() - 8.0, foot.top() + 36.0), Vec2::new(foot.width() + 8.0, 28.0));
            let mut row = ui.new_child(egui::UiBuilder::new().max_rect(line).layout(Layout::left_to_right(Align::Center)));
            row.spacing_mut().item_spacing.x = 0.0;
            let mut value = context.to_string();
            if m.stops.len() >= 2 {
                tinted_slider(&mut row, "chat-context", &mut value, &Scale::Stops(&m.stops), None, line.width() - BOX - 8.0, true, accent());
                row.add_space(8.0);
            }
            amount_box(&mut row, lang, "chat-context", &mut value, "tokens", None, Vec2::new(BOX, 26.0), true);
            context = value.parse().unwrap_or(context).clamp(least, m.max);
            if let Some(best) = m.recommended.filter(|b| *b != context) {
                let place = Rect::from_min_max(Pos2::new(foot.center().x, foot.top() + 10.0), Pos2::new(foot.right(), foot.top() + 34.0));
                let mut right = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt("best").layout(Layout::right_to_left(Align::Center)));
                let text = t(lang, "chat_model_use_best").replace("{best}", &size_of(best));
                if text_button(&mut right, &text, fg2()).on_hover_text(t(lang, "chat_model_is_best")).clicked() {
                    context = best;
                }
            }
            let stopped = matches!(self.server.phase, Phase::Stopped | Phase::Error);
            let busy = matches!(self.server.phase, Phase::Starting | Phase::Stopping | Phase::Testing);
            let same = m.current && context == m.context && !stopped;
            let line = Rect::from_min_max(Pos2::new(foot.left(), foot.bottom() - 34.0), foot.max);
            let mut last = ui.new_child(egui::UiBuilder::new().max_rect(line).layout(Layout::right_to_left(Align::Center)));
            start = small_button(&mut last, t(lang, if stopped { "start" } else { "chat_model_restart" }), !same && !busy).clicked();
            last.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let much = m.recommended.is_some_and(|b| context > b);
                let (note, color) = match (same, much) {
                    (true, _) => ("chat_model_same", fg3()),
                    (_, true) => ("chat_model_too_much", accent()),
                    _ => ("chat_model_note", fg3()),
                };
                let label = ui.add(egui::Label::new(RichText::new(t(lang, note)).size(12.0).color(color)).selectable(false).truncate());
                if much {
                    label.on_hover_text(t(lang, "chat_model_too_much_hint"));
                }
            });
        });
        if start {
            let (path, another) = (models.rows[chosen].path.clone(), !models.rows[chosen].current);
            self.use_model(ctx, path, context, another);
        } else if outside.inner {
            self.models = None;
        } else if let Some(m) = &mut self.models {
            if (m.chosen, m.context) == (chosen, context) {
                return;
            }
            (m.chosen, m.context) = (chosen, context);
        }
        ctx.request_repaint();
    }

    /// Without Basalt nobody answers: says so, and starts it. And what there is to say about the files.
    fn notice(&mut self, ui: &mut Ui) {
        if let Some(text) = &self.refused {
            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(error_color())).wrap());
            ui.add_space(2.0);
        }
        // (what is already done is said for a while; what there is to do, until it is done)
        let now = Instant::now();
        self.tip_since = self.tip.map(|tip| self.tip_since.filter(|s| s.0 == tip).unwrap_or((tip, now)));
        if let Some((tip, since)) = self.tip_since.filter(|s| s.0 != "chat_summed_up") {
            let left = Duration::from_secs(6).saturating_sub(now - since);
            if left.is_zero() {
                self.tip = self.tip.filter(|t| *t != tip);
            }
            ui.ctx().request_repaint_after(left);
        }
        if let Some(tip) = self.tip {
            ui.label(RichText::new(self.t(tip)).size(12.5).color(accent()));
            ui.add_space(2.0);
        }
        if self.editing() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.t("chat_editing")).size(12.5).color(accent()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if text_button(ui, self.t("cancel"), fg2()).clicked() {
                        self.put_back();
                    }
                });
            });
        }
        if self.photo.is_some() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.t("chat_photo")).size(12.5).color(accent()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if text_button(ui, self.t("cancel"), fg2()).clicked() {
                        self.stop_photo();
                    }
                });
            });
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        if self.server.ready() {
            self.context_notice(ui);
            return;
        }
        let unverified = self.server.access.identity == Identity::Unverified;
        if matches!(self.server.phase, Phase::Running | Phase::Idle) || (self.server.phase == Phase::Starting && unverified) {
            let (label, detail) = if unverified {
                ("unverified", self.t("unverified_why").replace("{address}", &self.ctrl.config().base_url()))
            } else {
                ("state_unknown", self.t("state_unknown_why").to_string())
            };
            let text = format!("Basalt — {}", self.t(label));
            let card = ui.scope(|ui| notice_card(ui, &text, None, |_| false));
            if unverified || self.server.access.model_unknown {
                card.response.on_hover_text(detail);
            }
            return;
        }
        let text = match (self.server.phase, self.server.percent) {
            (Phase::Starting, Some(p)) if self.server.restarting => format!("{} {p:.0} %", self.t("chat_restarting")),
            (Phase::Starting | Phase::Stopping, _) if self.server.restarting => format!("{}…", self.t("chat_restarting")),
            (Phase::Starting, Some(p)) => format!("{} {p:.0} %", self.t("starting")),
            (Phase::Starting, None) => format!("{}…", self.t("beginning")),
            (Phase::Stopping, _) => self.t("stopping").into(),
            (Phase::Testing, _) => self.t("chat_testing").into(),
            _ => self.t("chat_stopped").to_string(),
        };
        let stopped = matches!(self.server.phase, Phase::Stopped | Phase::Error);
        if notice_card(ui, &text, None, |ui| stopped && small_button(ui, self.t("start"), true).clicked()) {
            let cfg = self.ctrl.config();
            if cfg.is_new(&cfg.model) {
                self.wants = Some(Want::Start);
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            } else {
                self.ctrl.send(Cmd::Start);
            }
        }
    }

    /// There is hardly any context left: another chat, empty or with a summary of this one.
    fn context_notice(&mut self, ui: &mut Ui) {
        if let Some(s) = &self.summary {
            let written = s.request.look().tokens;
            // (first it has to read it all)
            let written = if written > 0 { format!("{written} tokens") } else { String::new() };
            let text = self.t("chat_summing_up").replace("{n}", &written);
            if notice_card(ui, &text, None, |ui| small_button(ui, self.t("cancel"), true).clicked()) {
                self.summary = None;
            }
            return;
        }
        let left = self.left().unwrap_or(1.0);
        if self.messages.is_empty() || self.running.is_some() || self.editing() || (left > 0.1 && !self.full) {
            return;
        }
        let percent = (left * 100.0).floor();
        let text = if self.full || percent < 1.0 { self.t("chat_full").to_string() } else { self.t(if ui.available_width() < 380.0 { "chat_left_short" } else { "chat_left" }).replace("{n}", &percent.to_string()) };
        let (mut new, mut carry_on) = (false, false);
        notice_card(ui, &text, Some(left), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            new = small_button(ui, self.t("chat_new"), true).clicked();
            carry_on = small_button(ui, self.t("chat_carry_on"), true).on_hover_text(self.t("chat_carry_on_hint")).clicked();
            false
        });
        if new {
            self.new_chat();
        } else if carry_on {
            let ctx = ui.ctx().clone();
            let mut said = self.said();
            if said.last().is_some_and(|m| m.mine) {
                said.pop();
            }
            self.sum_up(&ctx, said);
        }
    }

    fn composer(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let id = egui::Id::new("chat-input");
        // what is typed always goes to the field, also after a click somewhere else
        // (but not while a file is being written)
        if (std::mem::take(&mut self.focus) && !self.writes_in_file()) || ctx.memory(|m| m.focused().is_none() && !m.any_popup_open()) {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let focused = ctx.memory(|m| m.has_focus(id));
        // Enter sends; with Shift it is a new line
        let enter = focused && ctx.input_mut(|i| !i.modifiers.shift && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let open = self.panel.is_some() || self.models.is_some() || self.spaces_panel.is_some() || self.commit.open || self.question.is_some();
        if open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close_panels();
            self.question = None;
            self.waiting.clear();
            ctx.request_repaint();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::N)) {
            self.new_chat();
        }
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let running = self.busy();
        let can_send = self.server.ready() && self.something_to_send();
        let mut clicked = false;
        let edge = if focused { alpha(accent(), 115) } else { rule() };
        ui.visuals_mut().text_cursor.stroke.color = accent();
        let frame = egui::Frame::default().fill(panel()).corner_radius(10.0).stroke(Stroke::new(1.0f32, edge));
        frame.inner_margin(egui::Margin { left: 10, right: 8, top: 8, bottom: 8 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !self.files.is_empty() {
                let mut gone = None;
                let (lang, room) = (self.server.lang, ui.available_width());
                let widths: Vec<f32> = self.files.iter().map(|f| chip_width(ui, f, lang)).collect();
                let mut next = 0;
                while next < widths.len() {
                    // as many as fit in a row
                    let mut used = 0.0;
                    let fit = widths[next..].iter().take_while(|w| {
                        used += **w + 6.0;
                        used <= room + 6.0
                    });
                    let end = next + fit.count().max(1);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for i in next..end {
                            if chip(ui, &self.files[i], lang, true) {
                                gone = Some(i);
                            }
                        }
                    });
                    next = end;
                }
                if let Some(i) = gone {
                    self.files.remove(i);
                }
                ui.add_space(2.0);
            }
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                self.attach_button(ui);
                let width = ui.available_width() - 42.0;
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(2.0);
                    egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                        let edit = egui::TextEdit::multiline(&mut self.input).id(id).frame(false).desired_rows(1).desired_width(width);
                        let hint = RichText::new(t(self.server.lang, "chat_write")).color(fg3());
                        let (font, color) = (FontId::proportional(self.server.size), fg());
                        let mut layout = |ui: &Ui, text: &str, width: f32| ui.fonts(|f| f.layout_job(raise_marks(egui::text::LayoutJob::simple(text.into(), font.clone(), color, width))));
                        let field = ui.add(edit.layouter(&mut layout).margin(Vec2::new(0.0, 4.0)).hint_text(hint).font(FontId::proportional(self.server.size)));
                        if field.changed() {
                            self.refused = None;
                            fonts_for(&ctx, &self.input);
                        }
                    });
                });
                clicked = send_button(ui, running, can_send).clicked();
            });
        });
        self.bottom_line(ui);
        if escape {
            ctx.request_repaint(); // egui takes the keyboard away from the field, and it comes back
        }
        if !running && escape && self.editing() {
            self.put_back();
        } else if running && (clicked || escape) {
            if self.summary.take().is_none() {
                self.finish();
            }
            ctx.request_repaint();
        } else if !running && (clicked || enter) {
            self.send(&ctx);
            ctx.request_repaint();
        }
    }

    /// "+": files, the camera and the image that was copied.
    fn attach_button(&mut self, ui: &mut Ui) {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 32.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(self.t("chat_attach"));
        let (c, s) = (rect.center(), Stroke::new(1.6f32, if resp.hovered() { accent() } else { fg2() }));
        ui.painter().line_segment([c - Vec2::new(6.0, 0.0), c + Vec2::new(6.0, 0.0)], s);
        ui.painter().line_segment([c - Vec2::new(0.0, 6.0), c + Vec2::new(0.0, 6.0)], s);
        let ctx = ui.ctx().clone();
        let menu = egui::Id::new("chat-attach");
        let sees = cfg!(windows) && (self.abilities.images || !self.known);
        if resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(menu));
        }
        let side = egui::AboveOrBelow::Above;
        egui::popup_above_or_below_widget(ui, menu, &resp, side, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(150.0);
            if ui.selectable_label(false, self.t("chat_file")).clicked() {
                self.choose_files(&ctx, false);
            }
            if ui.selectable_label(false, self.t("chat_folder")).clicked() {
                self.refused = None;
                self.choose_files(&ctx, true);
            }
            if sees && ui.selectable_label(false, self.t("chat_camera")).clicked() {
                self.take_photo(&ctx);
            }
            let paste = match () {
                _ if platform::clipboard_has_files() => Some("chat_paste_files"),
                _ if platform::clipboard_has_image() => Some("chat_paste"),
                _ => None,
            };
            if paste.is_some_and(|p| ui.selectable_label(false, self.t(p)).clicked()) {
                self.refused = None;
                self.paste(&ctx);
            }
        });
    }

    /// How much the model thinks, if it can be chosen.
    fn effort_menu(&mut self, ui: &mut Ui) {
        let lang = self.server.lang;
        let Some(now) = level(&self.effort, &self.abilities.efforts).map(String::from) else { return };
        let shown = level_name(lang, &now);
        // in orange while it thinks
        let color = if now == "none" { fg2() } else { accent() };
        let mut chosen = None;
        let resp = text_button(ui, &shown, color).on_hover_text(t(lang, "chat_effort_hint"));
        let menu = egui::Id::new("chat-effort");
        if resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(menu));
        }
        egui::popup_above_or_below_widget(ui, menu, &resp, egui::AboveOrBelow::Above, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(140.0);
            for l in &self.abilities.efforts {
                let name = if l == "none" { t(lang, "effort_none_menu").to_string() } else { level_name(lang, l) };
                if ui.selectable_label(*l == now, name).clicked() {
                    chosen = Some(l.clone());
                }
            }
        });
        if let Some(l) = chosen.filter(|l| *l != self.effort) {
            self.effort = l;
            self.effort_changed = true;
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT); // it saves it
        }
    }

    #[cfg(debug_assertions)]
    fn demo_folder(&mut self, live: bool, es: bool) {
        let dir = std::env::temp_dir().join("magma-demo").join(if es { "tienda-web" } else { "web-shop" });
        let old = "export type Line = { price: number; amount: number };\n\nexport function total(lines: Line[]) {\n  return lines.reduce((s, l) => s + l.price, 0);\n}\n";
        let new = old.replace("s + l.price, 0", "s + l.price * l.amount, 0");
        let files = [("src/components/Cart.tsx", "cart"), ("src/components/Product.tsx", "product"), ("src/components/Total.tsx", "export const Total = 1;\n"), ("src/pages/Home.tsx", ""), ("src/api.ts", "api"), ("src/prices.ts", new.as_str()),
            ("src/main.tsx", ""), ("tests/prices.test.ts", "test"), ("public/logo.svg", ""), ("node_modules/x/index.js", ""), ("index.html", ""), ("package.json", "{}"), ("README.md", "#"), (".gitignore", "node_modules\n")];
        for (path, text) in files {
            let _ = std::fs::create_dir_all(dir.join(path).parent().unwrap_or(&dir));
            let _ = std::fs::write(dir.join(path), text);
        }
        self.server.phase = Phase::Running;
        self.server.context.get_or_insert(131_072);
        self.abilities = Abilities { efforts: ["none", "low", "high", "max"].map(String::from).to_vec(), answer_now: true, images: true, documents: true, tools: true };
        self.behind = None;
        self.open_folder(&dir, true);
        let at = self.folder.as_ref().map(|f| f.paths()[0].clone()).unwrap_or_default();
        let changes = [('M', "src/prices.ts"), ('N', "src/components/Total.tsx")].map(|c| (c.0, c.1.to_string())).to_vec();
        let state = crate::git::State { kind: crate::git::Kind::Ready, branch: "main".into(), changes, branches: vec!["main".into(), "checkout".into()], ..Default::default() };
        self.repo = Some(spaces::Repo::demo(at.into(), state));
        self.tree.open_all(["src", "src/components", "tests"]);
        let question = if es { "El total del carrito no tiene en cuenta la cantidad. Arréglalo y saca el total a su componente." } else { "The total of the cart ignores the amount. Fix it, and move the total to its own component." };
        self.messages.push(Message::new(true, question.into()));
        let step = |tool: &str, path: &str, detail: &str, change: Option<(Option<&str>, &str)>| Step {
            tool: tool.into(),
            path: path.into(),
            detail: detail.into(),
            origin: self.folder.as_ref().map(Folder::demo_origin).unwrap_or_default(),
            change: change.map(|(b, a)| Arc::new(folder::Change { before: b.map(String::from), after: a.into() })),
            ..Default::default()
        };
        let mut m = Message::new(false, String::new());
        m.steps = vec![step("search", "", "total(", None), step("read_file", "src/prices.ts", "", None), step("read_file", "src/components/Cart.tsx", "1-200", None), step("read_file", "tests/prices.test.ts", "", None),
            step("replace", "src/prices.ts", "", Some((Some(old), &new)))];
        if live {
            self.messages.push(m);
            self.running = Some(Request::demo("", "", None));
            if let Some(r) = &self.running {
                r.look().doing = Some(("write_file".into(), "src/components/Total.tsx".into()));
            }
        } else {
            m.steps.push(step("write_file", "src/components/Total.tsx", "", Some((None, "export const Total = 1;\n"))));
            let demo = std::env::var("MAGMA_CHAT_DEMO").unwrap_or_default();
            if demo.contains("long") {
                let text: String = (1..=120).map(|i| format!("export const item{i} = load(\"/items/{i}\");\n")).collect();
                m.steps.push(step("write_file", "src/api.ts", "", Some((Some("api\n"), &text))));
                if demo.ends_with("open") {
                    m.steps_shown.toggle(m.steps.len() - 1);
                }
            }
            m.text = if es { "Arreglado: `total()` sumaba el precio de cada línea sin multiplicarlo por la cantidad.\n\nEl total está ahora en `Total.tsx`. La prueba no comprueba cantidades: ¿añado un caso?" } else { "Fixed: `total()` added the price of each line without multiplying it by the amount.\n\nThe total is now in `Total.tsx`. The test does not check amounts: shall I add a case?" }.into();
            m.follow();
            (m.thoughts, m.thought_for) = ("…".into(), 3.0);
            self.messages.push(m);
        }
        (self.used, self.speed) = (6_300, Some(121.0));
        if std::env::var("MAGMA_CHAT_DEMO").is_ok_and(|d| d.ends_with("diff")) {
            self.see(1, 4, SIZE.x);
        }
        // folder-file, or with something to save: folder-file-ask, folder-file-others; or that can only be read: folder-file-locked;
        // a save refused for attached data: folder-file-refused, then Save a copy: folder-file-copy, folder-file-copied
        let lang = self.server.lang;
        if let Some(how) = std::env::var("MAGMA_CHAT_DEMO").unwrap_or_default().strip_prefix("folder-file") {
            if how == "-locked" {
                let _ = std::fs::write(dir.join("README.md"), "# Shop\r\n\r\nTwo kinds of line ends.\n");
            }
            self.open_file(if how == "-locked" { "README.md" } else { "src/prices.ts" }, (how != "-locked").then_some(4), SIZE.x);
            if let Some(e) = self.editor.as_mut().filter(|_| how != "-locked" && !how.is_empty()) {
                e.text = e.text.replace("(s, l)", "(sum, line)").replace("s + l.price * l.amount", "sum + line.price * line.amount * (1 - (line.discount ?? 0))");
                if how == "-others" {
                    let _ = std::fs::write(dir.join("src/prices.ts"), "export {};\n");
                    e.looked = Instant::now() - Duration::from_secs(5);
                } else if matches!(how, "-refused" | "-copy" | "-copied") {
                    e.demo(how, lang);
                } else {
                    self.can_leave_file(|| edit::Next::Close);
                }
            }
        }
    }

    /// Something to see without Basalt (`--chat` with `--snapshot`): MAGMA_CHAT_DEMO=talk|thoughts|thinking|live|reading|files|history|incognito|error|stopped, or a
    /// file with a reply.
    #[cfg(debug_assertions)]
    pub fn demo(&mut self, ctx: &egui::Context) {
        let es = self.server.lang == Lang::Es;
        let question = if es { "¿Por qué el cielo es azul y los atardeceres son rojos?" } else { "Why is the sky blue, and why are sunsets red?" };
        let answer = if es {
            "La luz del sol lleva todos los colores. Al chocar con las moléculas del aire, la azul se desvía mucho más que la roja, porque su onda es más corta. Por eso, mires donde mires, te llega luz azul.\n\nAl atardecer el sol está muy bajo y su luz cruza mucho más aire. La azul se pierde por el camino y la que queda es la naranja y la roja.\n\nEse reparto se llama dispersión de Rayleigh."
        } else {
            "Sunlight carries every color. When it hits the molecules of the air, blue is deflected much more than red, because its wave is shorter. So wherever you look, blue light reaches you.\n\nAt sunset the sun is very low and its light goes through much more air. The blue is lost on the way, and orange and red are what is left.\n\nThat is called Rayleigh scattering."
        };
        let mut demo = std::env::var("MAGMA_CHAT_DEMO").unwrap_or_default();
        if !demo.is_empty() && std::env::var_os("MAGMA_SERVER_DEMO").is_none() {
            self.server.access.identity = Identity::Verified;
        }
        if demo.starts_with("incognito") {
            self.behind = Some(Conversation::default());
            INCOGNITO.set(true);
            demo = demo.trim_start_matches("incognito").trim_start_matches('-').into();
        }
        if demo == "models" {
            demo = "talk".into();
            let row = |name: &str, max, recommended, context, current| ModelRow {
                path: name.into(),
                name: name.into(),
                current,
                max,
                recommended: Some(recommended),
                context,
                stops: [32, 64, 128, 256, 512, 768, 1024].into_iter().map(|k| k * 1024).filter(|s| *s <= max).collect(),
            };
            let (k256, m1) = (262_144, 1_048_576);
            self.show_models(vec![
                row("Gemma-4-26B-A4B-it-NVFP4", k256, 65_536, 65_536, false),
                row("Qwen3.8-27B-QUASAR-NVFP4", k256, 32_768, 32_768, false),
                row("Qwen4-35B-A3B-NVFP4", m1, 131_072, 131_072, true),
                row("Inkling-2-Mini-NVFP4", k256, k256, 131_072, false),
            ]);
        }
        if demo.starts_with("space") || demo == "commit" {
            self.demo_folder(false, es);
            let home = |p: &str| format!("C:\\Users\\me\\code\\{p}");
            let of = |id: &str, name: &str, folders: &[&str]| Workspace { id: id.into(), name: name.into(), folders: folders.iter().map(|f| home(f)).collect(), write: true };
            let all = vec![of("", if es { "Tienda" } else { "Shop" }, &["web-shop", "shop-api"]), of("2", "Magma", &["magma"]), of("3", if es { "Apuntes" } else { "Notes" }, &["notes"])];
            self.space = Some(all[0].clone());
            match demo.as_str() {
                "commit" => (self.commit.open, self.commit.text) = (true, if es { "Total del carrito con cantidades" } else { "Cart total with amounts" }.into()),
                "space-edit" => self.spaces_panel = Some(spaces::Spaces::editing(all[0].clone())),
                _ => self.spaces_panel = Some(Default::default()),
            }
            self.spaces.all = all;
            self.spaces.all[0].id = "1".into();
            self.space = Some(self.spaces.all[0].clone());
            self.messages.iter().for_each(|m| fonts_for(ctx, &m.text));
            return;
        }
        if demo.starts_with("keep") {
            self.question = Some(spaces::Question::Model { path: "b".into(), context: if demo == "keep-over" { 2048 } else { 32_768 }, used: 3_310 });
            demo = "talk".into();
        }
        if demo.starts_with("import") {
            self.question = Some(spaces::Question::Import(spaces::Imported { file: "receta.html".into(), messages: None, used: 121_000 }));
            demo = "talk".into();
        }
        if demo.starts_with("folder") {
            self.demo_folder(demo == "folder-live", es);
            for m in &self.messages {
                fonts_for(ctx, &m.text);
            }
            return;
        }
        let low = demo.starts_with("low");
        let summing = demo == "low-summary";
        if low {
            demo = "talk".into();
        }
        if demo == "history" {
            demo = "talk".into();
            self.id = Some("0".into());
            let today = platform::local_timestamp().1;
            let titles = [question, "Resume el presupuesto en tres puntos", "Correo para pedir cita en el taller", "Diferencia entre NVFP4 e int8", "Plan de entrenamiento de 5 km en ocho semanas, con tres días a la semana"];
            let at = [today.as_str(), "2026-12-12 10:00:00", "2026-12-11 10:00:00", "2026-12-09 10:00:00", "2025-11-30 10:00:00"];
            let chats = titles.iter().zip(at).enumerate().map(|(i, (t, at))| Entry { id: i.to_string(), title: t.to_string(), updated: at.into(), used: [3_310, 18_700, 940, 140_300, 7_900][i], ..Default::default() });
            self.panel = Some(Panel { chats: chats.collect(), recovery: None, review: false, asking: Some("2".into()) });
        }
        let thoughts = if es {
            "Pregunta de física básica. Dos partes: el azul y el rojo.\n\n- Azul: dispersión de **Rayleigh**, proporcional a 1/λ⁴.\n- Rojo: más atmósfera por atravesar.\n\nCorto y sin fórmulas."
        } else {
            "A question of basic physics. Two parts: blue and red.\n\n- Blue: **Rayleigh** scattering, proportional to 1/λ⁴.\n- Red: more atmosphere to go through.\n\nShort, without formulas."
        };
        self.server.context.get_or_insert(131_072);
        self.abilities = Abilities { efforts: ["none", "low", "high", "max"].map(String::from).to_vec(), answer_now: true, images: true, documents: true, tools: true };
        let file = |name: &str, size| Attached { path: name.into(), name: name.into(), size, kind: attach::Kind::Document };
        if !demo.is_empty() {
            self.server.phase = Phase::Running;
            self.messages.push(Message::new(true, question.into()));
        }
        match demo.as_str() {
            "talk" | "thoughts" | "stopped" | "error" => {
                let mut m = Message::new(false, answer.into());
                (m.thoughts, m.thought_for, m.open) = (thoughts.into(), 3.2, demo == "thoughts");
                m.follow_thoughts(ctx);
                m.note = t(self.server.lang, "chat_note").replace("{tokens}", "143").replace("{first}", if es { "0,4" } else { "0.4" });
                self.messages.push(m);
                (self.used, self.speed) = (if low { 121_900 } else { 3_310 }, Some(138.4));
                if summing {
                    self.summary = Some(Summary { request: Request::demo("", "", None), said: vec![] });
                }
                if std::env::var_os("MAGMA_CHAT_EDIT").is_some() {
                    self.edit();
                }
                if demo == "stopped" {
                    self.server.phase = Phase::Stopped;
                }
                if demo == "error" {
                    self.problem = Some(explain(&Problem::LowRam, &self.server, ""));
                }
            }
            "files" => {
                self.messages[0] = Message::new(true, if es { "Resume el presupuesto en dos frases." } else { "Sum up the budget in two sentences." }.into());
                self.messages[0].files = vec![file("presupuesto-2027.pdf", 1_290_000)];
                self.messages.push(Message::new(false, answer.split_at(answer.find("\n\n").unwrap_or(0)).0.into()));
                self.files = vec![file("gastos-enero.xlsx", 48_000), file("factura.png", 310_000), file("un nombre de archivo larguísimo que no cabe.docx", 25_000)];
                self.input = if es { "¿Cuadra enero con lo previsto?" } else { "Does January match the plan?" }.into();
                self.refused = Some(refuse(Refusal::Audio, "reunion.mp3", self.server.lang));
                (self.used, self.speed) = (14_870, Some(131.0));
            }
            "live" | "thinking" | "reading" => {
                let text = if demo == "live" { answer.split_at(answer.find("\n\n").unwrap_or(0)).0 } else { "" };
                self.messages.push(Message::default());
                let reading = (demo == "reading").then_some((18_400, 52_000));
                self.running = Some(Request::demo(if demo == "reading" { "" } else { thoughts }, text, reading));
                self.receive(ctx);
                (self.used, self.speed) = if reading.is_some() { (52_000, None) } else { (2_204, Some(142.6)) };
            }
            "" => {}
            file => {
                let text = std::fs::read_to_string(file).unwrap_or_default();
                self.messages = vec![Message::new(false, text)];
            }
        }
        for m in &self.messages {
            fonts_for(ctx, &format!("{}{SYMBOLS}", m.text));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers};

    #[test]
    fn only_the_last_paragraph_changes() {
        let mut p = Paragraphs::default();
        p.follow("one\n\ntw");
        p.0[0].1 = 20.0;
        p.follow("one\n\ntwo\nñu");
        let text = "one\n\ntwo\nñu";
        let shown: Vec<&str> = p.0.iter().map(|x| &text[x.0.clone()]).collect();
        assert_eq!(shown, ["one", "", "two", "ñu"]);
        assert_eq!(p.0[0].1, 20.0, "its height is kept");
        p.follow("one\n\ntwo\nñu\n");
        p.follow("one\n\ntwo\nñu\nx");
        assert_eq!(p.0.len(), 5);
    }

    #[test]
    fn amounts() {
        assert_eq!([percent(0, 100), percent(1, 1000), percent(250, 1000), percent(5, 0)], [Some("0 %".into()), Some("<1 %".into()), Some("25 %".into()), None]);
        let es = |n| tokens(n, Lang::Es);
        assert_eq!([es(0), es(999), es(3_310), es(14_870), es(131_072)], ["0", "999", "3,2K", "15K", "128K"]);
        assert_eq!(tokens(3_310, Lang::En), "3.2K");
    }

    struct Window {
        ctx: egui::Context,
        view: ChatView,
        time: f64,
        size: Vec2,
    }

    impl Drop for Window {
        fn drop(&mut self) {
            let _ = self.view.dir.parent().map(std::fs::remove_dir_all);
        }
    }

    impl Window {
        fn new(phase: Phase) -> Self {
            let mut cfg = Config::default();
            cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = "9".into();
            Self::with_config(phase, cfg, "m")
        }

        fn with_config(phase: Phase, cfg: Config, model: &str) -> Self {
            let access = Access { identity: Identity::Verified, ..Default::default() };
            let server = Server { phase, access, restarting: false, percent: None, model: model.into(), name: "Model".into(), context: Some(131_072), lang: Lang::En, percent_used: false, size: 14.0 };
            let ctrl = Controller::new(cfg, Lang::En, std::sync::Arc::new(|| {}));
            static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("magma-test-chats-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst))).join("chats");
            let mut w = Window { ctx: egui::Context::default(), view: ChatView::new(ctrl, server, dir), time: 0.0, size: SIZE };
            w.view.recovery = None;
            load_fonts(&w.ctx, 0);
            w.frame(vec![], Modifiers::NONE);
            w
        }

        fn frame(&mut self, events: Vec<Event>, modifiers: Modifiers) {
            self.render(events, modifiers);
        }

        fn render(&mut self, events: Vec<Event>, modifiers: Modifiers) -> egui::FullOutput {
            self.time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                modifiers,
                ..Default::default()
            };
            let view = &mut self.view;
            self.ctx.run(input, |ctx| view.show(ctx, egui::ViewportClass::Deferred))
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }], modifiers);
            }
        }

        /// Enter, in one frame: on Linux the port refuses at once, and in the next one the reply would already have failed.
        fn send(&mut self) {
            let key = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
            self.frame(vec![key], Modifiers::NONE);
        }

        fn write(&mut self, text: &str) {
            self.frame(vec![Event::Text(text.into())], Modifiers::NONE);
        }
    }

    fn click(w: &mut Window, pos: Pos2) {
        w.frame(vec![Event::PointerMoved(pos)], Modifiers::NONE);
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            w.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }], Modifiers::NONE);
        }
    }

    /// While code is written and it is longer than the window, its box ends always at the same place: the text goes up inside.
    #[test]
    fn the_box_of_the_code_does_not_jump() {
        let mut w = Window::new(Phase::Running);
        w.view.messages = vec![Message::new(true, "q".into()), Message::new(false, String::new())];
        w.view.running = Some(Request::demo("", "", None));
        let code: String = (1..=80).map(|i| format!("let value_{i} = compute(value_{});\n", i - 1)).collect();
        let whole = format!("Here it is:\n\n```rust\n{code}");
        let mut ends = vec![];
        for n in (0..whole.len()).step_by(14) {
            w.view.running.as_ref().unwrap().look().text = whole[..n].into();
            w.time += 0.066;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), time: Some(w.time), ..Default::default() };
            let view = &mut w.view;
            let out = w.ctx.run(input, |ctx| view.show(ctx, egui::ViewportClass::Deferred));
            let boxes = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.fill == super::code() && r.corner_radius.sw > 0 => Some((r.rect.bottom() * 10.0).round() / 10.0),
                _ => None,
            });
            ends.extend(boxes.last());
        }
        let last = &ends[ends.len() - 60..];
        assert!(last.iter().all(|y| *y == last[0]), "{last:?}");
    }

    /// The window opens again with the size it had, also where nobody says its place (Wayland); while it is open, what is asked
    /// for does not follow it, or it would go against who is changing it.
    #[test]
    fn it_opens_again_as_it_was() {
        let mut w = Window::new(Phase::Running);
        w.view.open();
        assert_eq!(w.view.builder(None).inner_size, Some(SIZE));
        w.size = SIZE + Vec2::new(tree::WIDTH, 30.0);
        (0..4).for_each(|_| w.frame(vec![], Modifiers::NONE));
        assert_eq!(w.view.builder(None).inner_size, Some(SIZE));
        w.view.open();
        assert_eq!(w.view.builder(None).inner_size, Some(w.size));
    }

    #[test]
    fn writing_and_sending() {
        let mut w = Window::new(Phase::Running);
        w.write("a");
        w.key(Key::Enter, Modifiers::SHIFT);
        w.write("b");
        assert_eq!(w.view.input, "a\nb");
        assert!(w.view.messages.is_empty());
        w.key(Key::Enter, Modifiers::NONE);
        // sent; as nobody answers, the question is back with the reason
        for _ in 0..200 {
            if w.view.problem.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            w.frame(vec![], Modifiers::NONE);
        }
        assert!(w.view.problem.as_ref().unwrap().contains("127.0.0.1:9"), "{:?}", w.view.problem);
        assert_eq!((w.view.input.as_str(), w.view.messages.len()), ("a\nb", 0));
    }

    #[test]
    fn stopping_keeps_what_arrived() {
        let mut w = Window::new(Phase::Running);
        w.view.messages = vec![Message::new(true, "q".into()), Message::new(false, "half".into())];
        w.view.running = Some(Request::demo("", "half a reply", None));
        w.frame(vec![], Modifiers::NONE);
        assert_eq!(w.view.messages[1].text, "half a reply");
        w.key(Key::Escape, Modifiers::NONE);
        assert!(w.view.running.is_none());
        assert_eq!(w.view.messages.len(), 2);
        w.write("go on");
        assert_eq!(w.view.input, "go on", "the keyboard is still in the field");
        // nor does a click somewhere else take it away
        let pos = Pos2::new(200.0, 400.0);
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            w.frame(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }], Modifiers::NONE);
        }
        w.write(" please");
        assert_eq!(w.view.input, "go on please");
    }

    #[test]
    fn the_thinking_is_read_when_it_is_opened() {
        let mut w = Window::new(Phase::Running);
        w.view.messages = vec![Message::new(true, "q".into()), Message::default()];
        w.view.running = Some(Request::demo("one\n\ntwo", "", None));
        w.frame(vec![], Modifiers::NONE);
        let m = &w.view.messages[1];
        assert_eq!((m.thoughts.as_str(), m.thoughts_doc.blocks.len(), m.text.as_str()), ("one\n\ntwo", 0, ""));
        assert!(m.thought_for >= 4.0);
        // a click on its line, under the question
        let pos = Pos2::new(40.0, TITLE_H + 10.0 + 20.0 + 12.0 + 13.0);
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            w.frame(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }], Modifiers::NONE);
        }
        assert_eq!(w.view.messages[1].thoughts_doc.blocks.len(), 2);
    }

    fn conversation(w: &mut Window) {
        w.view.messages = vec![Message::new(true, "q1".into()), Message::new(false, "a1".into()), Message::new(true, "q2".into()), Message::new(false, "a2".into())];
        (w.view.used, w.view.used_before, w.view.speed) = (90, 40, Some(100.0));
    }

    fn texts(w: &Window) -> Vec<&str> {
        w.view.messages.iter().map(|m| m.text.as_str()).collect()
    }

    #[test]
    fn uncertain_chat_keeps_the_draft_and_the_previous_reply() {
        fn click_send(w: &mut Window, enabled: bool) {
            // The composer follows the new notice height on the next frame.
            w.frame(vec![], Modifiers::NONE);
            let frame = w.render(vec![], Modifiers::NONE);
            let button = frame.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.rect.size() == Vec2::splat(32.0) && r.corner_radius.sw == 8 => Some(r),
                _ => None,
            }).unwrap();
            assert_eq!(button.fill, if enabled { accent_fill() } else { raised() });
            click(w, button.rect.center());
        }

        let mut w = Window::new(Phase::Running);
        talk(&mut w, "q", "a");
        let ctx = w.ctx.clone();
        w.write("draft");
        let mut now = Snapshot { phase: Phase::Running, server: w.view.server.access, ..Default::default() };
        assert!(w.view.server.can_count(&now));
        now.server.generation += 1;
        assert!(!w.view.server.can_count(&now));
        now.server.generation -= 1;
        for (identity, unknown) in [(Identity::Unverified, false), (Identity::Pending, false), (Identity::Verified, true)] {
            let access = Access { identity, model_unknown: unknown, ..Default::default() };
            let mut opening = w.view.server.clone();
            opening.access = now.server;
            assert!(!opening.can_count(&Snapshot { server: access, ..now.clone() }));
            w.view.server.access = access;
            assert!(!w.view.server.can_count(&now));
            click_send(&mut w, false);
            assert!(!w.view.busy());
            w.send();
            assert!(!w.view.busy());
            w.view.send(&ctx);
            w.view.again(&ctx);
            w.view.sum_up(&ctx, w.view.said());
            assert!(!w.view.busy() && w.view.asked_about.is_none());
            assert_eq!(w.view.input, "draft");
            assert_eq!(texts(&w), ["q", "a"]);
        }
        w.view.server.access = now.server;
        w.view.server.access.key_warning = crate::controller::server::KeyWarning::Rejected;
        click_send(&mut w, true);
        assert!(w.view.running.is_some());
    }

    #[test]
    fn abilities_from_a_previous_generation_are_discarded() {
        let mut w = Window::new(Phase::Running);
        let old = w.view.told.clone();
        w.view.known = true;
        w.view.abilities.tools = true;
        w.view.server.access.generation += 1;
        w.view.ask_about_the_model(&w.ctx);
        *old.lock().unwrap() = Some(Abilities { tools: true, ..Default::default() });
        w.view.ask_about_the_model(&w.ctx);
        assert!(!w.view.known && !w.view.abilities.tools);
        *w.view.told.lock().unwrap() = Some(Abilities { images: true, ..Default::default() });
        w.view.ask_about_the_model(&w.ctx);
        assert!(w.view.known && w.view.abilities.images);
    }

    #[test]
    fn another_reply() {
        let mut w = Window::new(Phase::Running);
        conversation(&mut w);
        let ctx = w.ctx.clone();
        w.view.again(&ctx);
        assert!(w.view.running.is_some());
        assert_eq!(texts(&w), ["q1", "a1", "q2", ""]);
        // nobody answers: the one there was comes back, and what was being written is not touched
        w.view.input = "draft".into();
        for _ in 0..200 {
            if w.view.running.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            w.frame(vec![], Modifiers::NONE);
        }
        assert_eq!(texts(&w), ["q1", "a1", "q2", "a2"]);
        assert!(w.view.problem.is_some() && w.view.aside.is_none());
        assert_eq!((w.view.input.as_str(), w.view.used, w.view.speed), ("draft", 90, Some(100.0)));
        // and one that arrives takes its place
        w.view.again(&ctx);
        w.view.running = Some(Request::demo("", "a3", None));
        w.frame(vec![], Modifiers::NONE);
        w.view.finish();
        assert_eq!(texts(&w), ["q1", "a1", "q2", "a3"]);
        assert!(w.view.aside.is_none());
    }

    #[test]
    fn editing_the_last_question() {
        let mut w = Window::new(Phase::Running);
        conversation(&mut w);
        w.view.input = "draft".into();
        w.view.edit();
        assert_eq!((texts(&w), w.view.input.as_str(), w.view.used), (vec!["q1", "a1"], "q2", 40));
        w.frame(vec![], Modifiers::NONE);
        assert!(w.view.editing());
        // nothing is lost if it is not wanted after all
        w.key(Key::Escape, Modifiers::NONE);
        assert_eq!((texts(&w), w.view.input.as_str(), w.view.used), (vec!["q1", "a1", "q2", "a2"], "draft", 90));
        // sent without an answer, it goes on being edited
        w.view.edit();
        w.frame(vec![], Modifiers::NONE);
        w.write("!");
        w.key(Key::Enter, Modifiers::NONE);
        for _ in 0..200 {
            if w.view.running.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            w.frame(vec![], Modifiers::NONE);
        }
        assert!(w.view.editing() && w.view.problem.is_some());
        assert_eq!((texts(&w), w.view.input.contains('!')), (vec!["q1", "a1"], true));
        // and with one, the old ones are gone
        w.send();
        w.view.running = Some(Request::demo("", "a3", None));
        w.frame(vec![], Modifiers::NONE);
        w.view.finish();
        assert_eq!(w.view.messages.len(), 4);
        assert!(w.view.aside.is_none() && w.view.messages[3].text == "a3");
    }

    #[test]
    fn reply_limit_keeps_partial_text_and_thoughts_in_history() {
        for (lang, text) in [(Lang::En, "accepted"), (Lang::Es, "")] {
            let mut w = Window::new(Phase::Running);
            w.view.server.lang = lang;
            w.view.messages = vec![Message::new(true, "q".into()), Message::default()];
            let request = Request::demo("prior", text, None);
            request.look().end = Some(Err(Problem::ReplyLimit));
            w.view.running = Some(request);
            w.frame(vec![], Modifiers::NONE);
            assert!(w.view.running.is_none());
            assert_eq!(w.view.problem.as_deref(), Some(t(lang, "chat_reply_limit")));
            assert_eq!(w.view.messages.len(), 2);
            assert_eq!(w.view.messages[1].thoughts, "prior");
            assert_eq!(w.view.messages[1].text, text);
            let (_, saved) = history::load(&w.view.dir, w.view.id.as_ref().unwrap()).unwrap();
            assert_eq!(saved[1].thoughts, "prior");
        }
    }

    /// A question and its reply, without Basalt.
    fn talk(w: &mut Window, question: &str, reply: &str) {
        w.view.messages.push(Message::new(true, question.into()));
        w.view.messages.push(Message::default());
        w.view.running = Some(Request::demo("", reply, None));
        w.frame(vec![], Modifiers::NONE);
        w.view.finish();
    }

    fn titles(w: &Window) -> Vec<String> {
        history::list(&w.view.dir).into_iter().map(|e| e.title).collect()
    }

    #[test]
    fn changing_the_model() {
        let mut w = Window::new(Phase::Running);
        talk(&mut w, "q1", "a1");
        // the name at the top asks the app for the models
        click(&mut w, Pos2::new(30.0, 18.0));
        assert!(matches!(w.view.wants.take(), Some(Want::Models)));
        let row = |path: &str, current, context| ModelRow {
            path: path.into(),
            name: path.into(),
            current,
            max: 131_072,
            recommended: Some(65_536),
            context,
            stops: vec![32_768, 65_536, 131_072],
        };
        w.view.show_models(vec![row("a", true, 65_536), row("b", false, 32_768)]);
        w.frame(vec![], Modifiers::NONE);
        w.frame(vec![], Modifiers::NONE);
        let rect = w.ctx.memory(|m| m.area_rect(egui::Id::new("chat-models-panel"))).unwrap();
        let start = Pos2::new(rect.right() - 40.0, rect.bottom() - 29.0);
        click(&mut w, start);
        assert!(w.view.wants.is_none(), "it is what is running");
        // another model brings its context, and another amount can be chosen
        click(&mut w, Pos2::new(rect.left() + 60.0, rect.top() + 50.0 + 52.0 + 20.0));
        assert_eq!(w.view.models.as_ref().map(|m| (m.chosen, m.context)), Some((1, 32_768)));
        // the bar sticks to its amounts, and the box takes any other, up to what the model admits
        let line = rect.bottom() - 124.0 + 50.0;
        let context = |w: &Window| w.view.models.as_ref().map(|m| m.context);
        click(&mut w, Pos2::new(rect.left() + 160.0, line));
        assert_eq!(context(&w), Some(65_536));
        for (typed, taken) in [("100k", 100 * 1024), ("900K", 131_072)] {
            click(&mut w, Pos2::new(rect.right() - 50.0, line));
            w.write(typed);
            w.key(Key::Enter, Modifiers::NONE);
            assert_eq!(context(&w), Some(taken), "{typed}");
        }
        click(&mut w, start);
        assert!(w.view.wants.is_none() && w.view.models.is_none() && w.view.question.is_some(), "first, what to do with the chat");
        w.frame(vec![], Modifiers::NONE);
        w.frame(vec![], Modifiers::NONE);
        let rect = w.ctx.memory(|m| m.area_rect(egui::Id::new("chat-question"))).unwrap();
        let keep = Pos2::new(rect.right() - 40.0, rect.bottom() - 30.0);
        click(&mut w, keep);
        assert!(matches!(w.view.wants.take(), Some(Want::Use(path, 131_072)) if path == "b"));
        assert!(w.view.question.is_none() && w.view.messages.len() == 2, "the conversation is still there");
        // it does not fit: it cannot be kept, only left for a new one or thought again
        let ctx = w.ctx.clone();
        w.view.used = 50_000;
        w.view.use_model(&ctx, "b".into(), 32_768, true);
        w.frame(vec![], Modifiers::NONE);
        w.frame(vec![], Modifiers::NONE);
        click(&mut w, keep);
        assert!(w.view.question.is_some() && w.view.wants.is_none());
        w.key(Key::Escape, Modifiers::NONE);
        assert!(w.view.question.is_none() && w.view.messages.len() == 2);
        w.view.use_model(&ctx, "b".into(), 32_768, true);
        w.frame(vec![], Modifiers::NONE);
        w.frame(vec![], Modifiers::NONE);
        let rect = w.ctx.memory(|m| m.area_rect(egui::Id::new("chat-question"))).unwrap();
        click(&mut w, Pos2::new(rect.right() - 14.0 - 130.0 - 8.0 - 60.0, rect.bottom() - 30.0));
        assert!(w.view.messages.is_empty() && w.view.wants.take().is_some(), "a new one, with the other model");
        // the same model with a context where it all fits well, or nothing to keep: no questions
        w.view.use_model(&ctx, "b".into(), 32_768, true);
        assert!(w.view.question.is_none() && w.view.wants.take().is_some());
        talk(&mut w, "q", "a");
        w.view.used = 1000;
        w.view.use_model(&ctx, "b".into(), 65_536, false);
        assert!(w.view.question.is_none() && w.view.wants.take().is_some());
    }

    #[test]
    fn undo_stops_on_uncertain_results_and_remembers_the_location() {
        let mut w = Window::new(Phase::Running);
        let dir = w.view.dir.with_file_name("project");
        std::fs::create_dir_all(&dir).unwrap();
        w.view.attach(&dir);
        let folder = w.view.folder.as_ref().unwrap();
        let steps = ["a", "b", "c"].map(|path| {
            std::fs::write(dir.join(path), "before").unwrap();
            let args = serde_json::json!({"path": path, "old": "before", "new": "after"});
            folder.run("replace", &args.to_string(), &|| false).0
        });
        w.view.messages = vec![Message::new(true, "q".into()), Message { steps: steps.into(), ..Default::default() }];
        w.view.undo_all_with(|folder, step| match step.path.as_str() {
            "c" => Undo::RolledBack,
            "b" => Undo::Review("recovery/123".into()),
            _ => folder.undo(step),
        });
        assert!(w.view.repo_stale && w.view.undone.is_empty());
        assert!(w.view.refused.as_deref().unwrap().contains("recovery/123"));
        assert_eq!(std::fs::read_to_string(dir.join("a")).unwrap(), "after");
        let id = w.view.id.clone().unwrap();
        w.view.new_chat();
        w.view.open_saved(&w.ctx, &id);
        assert!(w.view.messages[1].steps.iter().all(|s| !s.undone));
        assert_eq!(w.view.messages[1].steps[1].outcome, Some(Undo::Review("recovery/123".into())));
        assert_eq!(w.view.can_undo(), [(1, 2), (1, 0)]);
    }

    fn historical_diff(two_roots: bool) {
        let mut w = Window::new(Phase::Running);
        w.size = Vec2::new(1450.0, 800.0);
        let original = w.view.dir.with_file_name("original").join("project");
        let other = w.view.dir.with_file_name("other").join("project");
        let empty = w.view.dir.with_file_name("empty");
        for dir in [&original, &other, &empty] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(original.join("file.txt"), "before").unwrap();
        std::fs::write(other.join("file.txt"), "different project").unwrap();
        w.view.attach(&original);
        let folder = w.view.folder.as_ref().unwrap();
        let current = folder.run("replace", r#"{"path":"file.txt","old":"before","new":"after"}"#, &|| false).0;
        let legacy: Step = serde_json::from_str(r#"{"tool":"replace","path":"file.txt","change":{"before":"before","after":"after"}}"#).unwrap();
        w.view.messages = vec![Message::new(true, "q".into()), Message { steps: vec![current, legacy], ..Default::default() }];
        w.view.store();
        let id = w.view.id.clone().unwrap();
        w.view.new_chat();
        w.view.open_saved(&w.ctx, &id);

        let edit_visible = |w: &mut Window, step| {
            w.view.see(1, step, 500.0);
            w.frame(vec![], Modifiers::NONE);
            let output = w.render(vec![], Modifiers::NONE);
            let diff = &w.view.changes.as_ref().unwrap().change;
            assert_eq!(diff.before.as_deref(), Some("before"));
            assert_eq!(diff.after, "after");
            output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(label) if label.galley.text() == t(w.view.server.lang, "file_edit")))
        };
        assert!(edit_visible(&mut w, 0));
        // Even a unique filename in the replacement workspace cannot identify the original.
        let roots = if two_roots { vec![empty, other] } else { vec![other] };
        w.view.folder = Folder::open_all("replacement", &roots, true, w.view.dir.join("copies"), &[]).0;
        assert_eq!(w.view.folder.as_ref().unwrap().paths().len(), roots.len());
        assert!(!edit_visible(&mut w, 1));
        assert!(!edit_visible(&mut w, 0));
    }

    #[test]
    fn historical_diff_after_reassignment() {
        historical_diff(false);
    }

    #[test]
    fn historical_diff_with_one_match_in_two_folders() {
        historical_diff(true);
    }

    #[test]
    fn undo_stays_in_the_original_folder() {
        let mut w = Window::new(Phase::Running);
        let a = w.view.dir.with_file_name("a").join("project");
        let b = w.view.dir.with_file_name("b").join("project");
        for dir in [&a, &b] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("file.txt"), "before").unwrap();
        }
        let replace = |f: &Folder| f.run("replace", r#"{"path":"file.txt","old":"before","new":"after"}"#, &|| false).0;
        w.view.attach(&a);
        let folder = w.view.folder.as_ref().unwrap();
        let made = folder.run("write_file", r#"{"path":"new.txt","content":"same"}"#, &|| false).0;
        let steps = vec![replace(folder), made];
        w.view.messages = vec![Message::new(true, "q".into()), Message { steps, ..Default::default() }];
        let available = if crate::platform::CAN_UNDO_CREATION { vec![(1, 1), (1, 0)] } else { vec![(1, 0)] };
        assert_eq!(w.view.can_undo(), available);

        // Same folder name, relative paths and contents. Only the change made here belongs to B.
        w.view.attach(&b);
        std::fs::write(b.join("new.txt"), "same").unwrap();
        let changed = replace(w.view.folder.as_ref().unwrap());
        w.view.messages[1].steps.push(changed);
        assert_eq!(w.view.can_undo(), [(1, 2)]);
        assert!(!w.view.undo(1, 0).done() && !w.view.undo(1, 1).done());
        w.view.undo_all();
        assert_eq!(std::fs::read_to_string(b.join("file.txt")).unwrap(), "before");
        assert_eq!(std::fs::read_to_string(b.join("new.txt")).unwrap(), "same");
        assert_eq!(std::fs::read_to_string(a.join("file.txt")).unwrap(), "after");
        assert!(a.join("new.txt").exists() && w.view.can_undo().is_empty());

        // An older change without its origin is still visible after reopening, but cannot be undone.
        let old: Step = serde_json::from_str(r#"{"tool":"write_file","path":"new.txt","change":{"before":null,"after":"same"}}"#).unwrap();
        w.view.messages[1].steps.push(old);
        w.view.store();
        let id = w.view.id.clone().unwrap();
        w.view.new_chat();
        w.view.open_saved(&w.ctx, &id);
        assert_eq!(w.view.all_changes().len(), 4);
        assert!(w.view.can_undo().is_empty() && !w.view.undo(1, 3).done());
        w.view.attach(&a);
        assert_eq!(w.view.can_undo(), available);
        w.view.undo_all();
        assert_eq!(std::fs::read_to_string(a.join("file.txt")).unwrap(), "before");
        assert_eq!(a.join("new.txt").exists(), !crate::platform::CAN_UNDO_CREATION);
        assert!(b.join("new.txt").exists());
    }

    #[test]
    fn a_chat_with_a_folder() {
        let mut w = Window::new(Phase::Running);
        let dir = std::env::temp_dir().join(format!("magma-test-chat-folder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "two\n").unwrap();
        std::fs::write(dir.join("new.txt"), "x").unwrap();
        w.view.attach(&dir);
        assert!(w.view.folder.as_ref().is_some_and(Folder::can_write));
        let origin = w.view.folder.as_ref().unwrap().demo_origin();
        let change = |path: &str, before: Option<&str>, after: &str| Step {
            tool: "replace".into(),
            path: path.into(),
            origin: origin.clone(),
            change: Some(Arc::new(folder::Change { before: before.map(String::from), after: after.into() })),
            ..Default::default()
        };
        // a reply that arrives with its steps, and that was saying something before using its tools
        w.view.messages = vec![Message::new(true, "q".into()), Message::new(false, "Let me see".into())];
        w.view.running = Some(Request::demo("", "", None));
        {
            let running = w.view.running.as_ref().unwrap();
            let mut r = running.look();
            r.steps = vec![change("a.txt", Some("zero\n"), "one\n"), change("a.txt", Some("one\n"), "two\n"), change("new.txt", None, "x")];
            r.trace = vec![serde_json::json!({"role": "assistant"})];
        }
        w.frame(vec![], Modifiers::NONE);
        assert_eq!((w.view.messages[1].text.as_str(), w.view.messages[1].steps.len()), ("", 3));
        assert!(w.view.can_undo().is_empty(), "not while it works");
        // stopped without a word, what it did stays
        w.key(Key::Escape, Modifiers::NONE);
        assert_eq!(w.view.messages.len(), 2);
        let id = w.view.id.clone().unwrap();
        let available = if crate::platform::CAN_UNDO_CREATION { vec![(1, 2), (1, 1)] } else { vec![(1, 1)] };
        assert_eq!(w.view.can_undo(), available, "the last supported changes");
        // the changes beside the chat: the same numbers close them, and they go away with the conversation
        w.view.see(1, 1, 200.0);
        w.frame(vec![], Modifiers::NONE);
        assert!(w.view.changes.is_some());
        w.frame(vec![], Modifiers::NONE);
        assert_eq!(w.view.sides, (tree::WIDTH, changes::WIDTH));
        w.view.see(1, 2, 200.0);
        assert!(w.view.changes.is_some(), "another one takes its place");
        w.view.see(1, 2, 200.0);
        assert!(w.view.changes.is_none());
        w.view.see(1, 0, 200.0);
        let before = std::mem::take(&mut w.view.messages);
        w.frame(vec![], Modifiers::NONE);
        assert!(w.view.changes.is_none());
        w.view.messages = before;
        assert!(w.view.undo(1, 1).done() && w.view.messages[1].steps[1].undone);
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "one\n");
        // it all comes back from the history, the folder and what can be undone too
        w.view.store();
        w.view.new_chat();
        assert!(w.view.folder.is_some(), "a new chat goes on in the same folder");
        w.view.folder = None;
        let ctx = w.ctx.clone();
        w.view.open_saved(&ctx, &id);
        assert!(w.view.folder.is_some() && w.view.messages[1].trace.len() == 1);
        w.frame(vec![], Modifiers::NONE);
        w.view.undo_all();
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "zero\n");
        assert!(w.view.can_undo().is_empty());
        #[cfg(windows)]
        assert!(!dir.join("new.txt").exists());
        #[cfg(target_os = "linux")]
        {
            assert!(!w.view.undo(1, 2).done());
            assert!(!w.view.messages[1].steps[2].undone);
            assert_eq!(std::fs::read_to_string(dir.join("new.txt")).unwrap(), "x");
        }
        // the model hears about it with the next question
        w.view.input = "go on".into();
        w.view.send(&ctx);
        let note = &w.view.said()[2].text;
        assert!(note.contains("a.txt") && w.view.messages[2].text == "go on");
        assert_eq!(note.contains("new.txt"), crate::platform::CAN_UNDO_CREATION);
        // an incognito chat starts without it
        w.view.finish();
        w.view.enter_incognito();
        assert!(w.view.folder.is_none());
        w.view.leave_incognito();
        assert!(w.view.folder.is_some());
        // (git may still be looking at it)
        let gone = (0..100).any(|_| std::fs::remove_dir_all(&dir).is_ok() || { std::thread::sleep(Duration::from_millis(50)); false });
        assert!(gone);
    }

    /// A chat with a folder that has these files.
    fn with_files(name: &str, files: &[(&str, &str)]) -> (Window, PathBuf) {
        let mut w = Window::new(Phase::Running);
        let dir = std::env::temp_dir().join(format!("magma-test-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|(path, text)| std::fs::write(dir.join(path), text).unwrap());
        w.size.x += tree::WIDTH + changes::WIDTH;
        w.view.attach(&dir);
        w.frame(vec![], Modifiers::NONE);
        (w, dir)
    }

    /// Where the text of the open file begins.
    const FILE: Pos2 = Pos2::new(tree::WIDTH + 70.0, TITLE_H + 14.0);

    #[test]
    fn a_file_changed_by_hand() {
        let (mut w, dir) = with_files("by-hand", &[("a.txt", "one\r\ntwo\r\n"), ("b.txt", "other\n"), ("c.bin", "\0\u{1}")]);
        let on_disk = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
        let editor = |w: &Window| w.view.editor.as_ref().map(|e| (e.path.clone(), e.text.clone(), e.unsaved()));
        let wait = |w: &mut Window| {
            // (as if a second had gone by)
            w.view.editor.as_mut().unwrap().looked = Instant::now() - Duration::from_secs(5);
            w.frame(vec![], Modifiers::NONE);
        };
        // a click on its row opens it, and the keyboard stays in the chat until there is a click in the text
        let row = |n: f32| Pos2::new(80.0, TITLE_H + 6.0 + 28.0 + 8.0 + 12.0 + 28.0 * n);
        click(&mut w, row(0.0));
        w.view.beside.0 = SIZE.x; // (this window is already as wide as it would become)
        assert_eq!(editor(&w), Some(("a.txt".into(), "one\ntwo\n".into(), false)));
        for _ in 0..3 {
            w.frame(vec![], Modifiers::NONE);
        }
        w.write("hello");
        assert_eq!((w.view.input.as_str(), editor(&w).unwrap().2), ("hello", false));
        // the "+" at the end names it in the message, and does not open it
        click(&mut w, Pos2::new(tree::WIDTH - 18.0, row(1.0).y));
        assert_eq!((w.view.input.as_str(), editor(&w).unwrap().0.as_str()), ("hello b.txt ", "a.txt"));
        click(&mut w, FILE);
        w.write("X");
        w.key(Key::Enter, Modifiers::NONE);
        let (_, text, unsaved) = editor(&w).unwrap();
        assert!(unsaved && text.contains("X\n") && w.view.input == "hello b.txt " && w.view.messages.is_empty(), "{text:?}");
        // Escape does not stop the model, nor takes the keyboard away
        w.view.messages = vec![Message::new(true, "q".into()), Message::new(false, "half".into())];
        w.view.running = Some(Request::demo("", "half", None));
        w.key(Key::Escape, Modifiers::NONE);
        w.write("Y");
        assert!(w.view.running.is_some() && editor(&w).unwrap().1.contains("X\nY"));
        w.view.running = None;
        // saved with the line ends it had
        w.key(Key::S, Modifiers::COMMAND);
        assert!(!editor(&w).unwrap().2 && on_disk("a.txt") == editor(&w).unwrap().1.replace('\n', "\r\n"));
        // somebody else changes it: without anything to save, it is read again
        std::fs::write(dir.join("a.txt"), "of others\n").unwrap();
        wait(&mut w);
        assert_eq!(editor(&w).unwrap().1, "of others\n");
        w.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(editor(&w).unwrap().1, "of others\n", "there is nothing to go back to: it is another text");
        // with something to save, neither of the two is lost
        click(&mut w, FILE);
        w.write("mine ");
        std::fs::write(dir.join("a.txt"), "of others again\n").unwrap();
        w.key(Key::S, Modifiers::COMMAND);
        assert!(editor(&w).unwrap().2 && on_disk("a.txt") == "of others again\n");
        // nothing takes its place, nor closes the window, without asking
        w.view.open_file("b.txt", None, SIZE.x);
        assert_eq!(editor(&w).unwrap().0, "a.txt");
        assert!(w.view.has_to_wait());
        w.view.new_chat();
        w.view.folder = None;
        w.frame(vec![], Modifiers::NONE);
        assert!(editor(&w).is_some_and(|e| e.2), "not even in another folder");
        w.view.attach(&dir);
        w.frame(vec![], Modifiers::NONE);
        // a file that is not a text says so
        w.view.editor = None;
        w.view.open_file("c.bin", None, SIZE.x);
        assert!(w.view.editor.is_none() && w.view.refused.as_ref().is_some_and(|r| r.contains("c.bin")));
        let gone = (0..100).any(|_| std::fs::remove_dir_all(&dir).is_ok() || { std::thread::sleep(Duration::from_millis(50)); false });
        assert!(gone);
    }

    #[test]
    fn what_is_asked_before_closing_a_file() {
        let (mut w, dir) = with_files("asked", &[("a.txt", "one\n"), ("b.txt", "other\n")]);
        let on_disk = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
        // (left to right, the buttons under the question)
        let button = |n: usize| Pos2::new(tree::WIDTH + MARGIN + 12.0 + [20.0, 80.0, 170.0][n], TITLE_H + 4.0 + 10.0 + 17.0 + 8.0 + 12.0);
        let write = |w: &mut Window| {
            w.view.editor = None;
            w.view.open_file("a.txt", Some(1), SIZE.x);
            w.frame(vec![], Modifiers::NONE);
            w.frame(vec![], Modifiers::NONE);
            w.write("x");
            assert!(w.view.editor.as_ref().is_some_and(edit::Editor::unsaved), "the cursor is at that line");
            w.view.open_file("b.txt", None, SIZE.x);
            w.frame(vec![], Modifiers::NONE);
        };
        let open = |w: &Window| w.view.editor.as_ref().map(|e| (e.path.clone(), e.unsaved()));
        write(&mut w);
        click(&mut w, button(2));
        w.frame(vec![], Modifiers::NONE);
        assert_eq!((open(&w), on_disk("a.txt").as_str()), (Some(("a.txt".into(), true)), "one\n"), "cancelled");
        write(&mut w);
        click(&mut w, button(1));
        assert_eq!((open(&w), on_disk("a.txt").as_str()), (Some(("b.txt".into(), false)), "one\n"), "without saving");
        write(&mut w);
        click(&mut w, button(0));
        assert_eq!((open(&w), on_disk("a.txt").as_str()), (Some(("b.txt".into(), false)), "xone\n"), "saved");
        // the model hears of it only if it had seen the file
        let ctx = w.ctx.clone();
        assert!(w.view.edited.is_empty());
        let step = Step { tool: "read_file".into(), path: "a.txt".into(), ..Default::default() };
        w.view.messages = vec![Message::new(true, "q".into()), Message { steps: vec![step], text: "a".into(), ..Default::default() }];
        write(&mut w);
        click(&mut w, button(0));
        w.view.input = "go on".into();
        w.view.send(&ctx);
        assert!(w.view.said()[2].text.contains("edited by hand: a.txt"));
        w.view.finish();
        // the window waits too, and closes when it is decided
        w.view.editor = None;
        w.view.open_file("a.txt", Some(1), SIZE.x);
        w.frame(vec![], Modifiers::NONE);
        w.frame(vec![], Modifiers::NONE);
        w.write("y");
        assert!(!w.view.can_leave_file(|| edit::Next::Window));
        w.frame(vec![], Modifiers::NONE);
        assert!(!w.view.closed);
        click(&mut w, button(0));
        w.frame(vec![], Modifiers::NONE);
        assert!(w.view.closed && on_disk("a.txt").starts_with('y'));
        let gone = (0..100).any(|_| std::fs::remove_dir_all(&dir).is_ok() || { std::thread::sleep(Duration::from_millis(50)); false });
        assert!(gone);
    }

    /// `cargo test --release time_of_a_letter -- --ignored --nocapture`: where the limit of what can be changed comes from.
    #[test]
    #[ignore]
    fn time_of_a_letter() {
        for kb in [16, 64, 128, 256] {
            let text = "    let value = compute(other_value, 12); // what it does\n".repeat(kb * 1024 / 58);
            let (mut w, dir) = with_files("time", &[("a.txt", &text)]);
            w.view.open_file("a.txt", Some(1), SIZE.x);
            let time = |w: &mut Window, letter: bool| {
                let mut all: Vec<f64> = (0..15).map(|_| {
                    let t = Instant::now();
                    if letter { w.write("x") } else { w.frame(vec![], Modifiers::NONE) }
                    t.elapsed().as_secs_f64() * 1000.0
                }).collect();
                all.sort_by(f64::total_cmp);
                all[7]
            };
            time(&mut w, false);
            println!("{kb} KB: {:.1} ms with a letter, {:.1} ms without", time(&mut w, true), time(&mut w, false));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn going_on_in_another_chat() {
        let mut w = Window::new(Phase::Running);
        talk(&mut w, "q1", "a1");
        let old = w.view.id.clone();
        let ctx = w.ctx.clone();
        let end = |w: &mut Window, text: &str, end: Result<(), Problem>| {
            let request = Request::demo("", text, None);
            request.look().end = Some(end);
            w.view.summary.as_mut().unwrap().request = request;
            w.frame(vec![], Modifiers::NONE);
        };
        // cancelled, or without an answer, everything stays
        w.view.sum_up(&ctx, w.view.said());
        assert!(w.view.busy());
        w.key(Key::Escape, Modifiers::NONE);
        assert!(!w.view.busy() && w.view.messages.len() == 2);
        w.view.sum_up(&ctx, w.view.said());
        end(&mut w, "", Err(Problem::LowRam));
        assert!(w.view.refused.is_some() && w.view.messages.len() == 2);
        // the message is ready to check and send, in a chat that is another one
        w.view.sum_up(&ctx, w.view.said());
        end(&mut w, "\nWe were at q1.\n", Ok(()));
        assert!(w.view.messages.is_empty() && w.view.id.is_none() && w.view.tip.is_some());
        assert_eq!(w.view.input, "We were at q1.");
        assert!(history::load(&w.view.dir, &old.unwrap()).is_some(), "the old one is still there");
    }

    #[test]
    fn a_summary_that_does_not_fit() {
        let mut w = Window::new(Phase::Running);
        conversation(&mut w);
        let ctx = w.ctx.clone();
        w.view.sum_up(&ctx, w.view.said());
        let request = Request::demo("", "", None);
        request.look().end = Some(Err(Problem::TooLong));
        w.view.summary.as_mut().unwrap().request = request;
        w.frame(vec![], Modifiers::NONE);
        // tried again with the second half
        let said: Vec<&str> = w.view.summary.as_ref().unwrap().said.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(said, ["q2", "a2"]);
        assert_eq!(w.view.messages.len(), 4);
    }

    #[test]
    fn little_context_left() {
        let mut w = Window::new(Phase::Running);
        conversation(&mut w);
        assert!(w.view.left().unwrap() > 0.99);
        w.view.used = 125_000;
        assert!(w.view.left().unwrap() < 0.05);
        w.frame(vec![], Modifiers::NONE);
        w.view.server.context = None;
        assert_eq!(w.view.left(), None);
        w.frame(vec![], Modifiers::NONE);
    }

    #[test]
    fn chats_are_kept() {
        let mut w = Window::new(Phase::Running);
        talk(&mut w, "first", "a1");
        talk(&mut w, "more", "a2");
        assert_eq!(titles(&w), ["first"]);
        let first = w.view.id.clone().unwrap();
        w.key(Key::N, Modifiers::COMMAND);
        assert!(w.view.messages.is_empty() && w.view.id.is_none());
        talk(&mut w, "second", "b1");
        assert_eq!(titles(&w).len(), 2);
        let ctx = w.ctx.clone();
        w.view.open_saved(&ctx, &first);
        assert_eq!(texts(&w), ["first", "a1", "more", "a2"]);
        // it goes on in the same file
        talk(&mut w, "again", "a3");
        assert_eq!((titles(&w).len(), w.view.id.as_deref()), (2, Some(first.as_str())));
        w.view.delete_saved(&first);
        assert_eq!(titles(&w), ["second"]);
        assert!(w.view.messages.is_empty() && w.view.panel.is_some());
        w.key(Key::Escape, Modifiers::NONE);
        assert!(w.view.panel.is_none());
        w.view.open_saved(&ctx, "nothing");
        assert!(w.view.refused.is_some());
    }

    #[test]
    fn an_exported_chat_comes_back() {
        let mut w = Window::new(Phase::Running);
        talk(&mut w, "First", "One");
        w.view.used = 900;
        let messages = w.view.messages.iter().map(Message::to_saved).collect();
        let file = w.view.dir.with_extension("html");
        let chat = export::Chat { title: "First".into(), at: "2026-12-14 10:00:00".into(), model: "M".into(), used: 900, messages, lang: Lang::En };
        export::write(&file, &chat).unwrap();
        w.view.new_chat();
        let ctx = w.ctx.clone();
        w.view.enter_incognito();
        let files = spaces::read_imports(&[file.clone(), w.view.dir.join("none.md")], &w.view.ctrl, &w.view.server);
        w.view.import(&ctx, files);
        assert_eq!(texts(&w), ["First", "One"]);
        assert!(w.view.behind.is_none() && w.view.used == 900 && w.view.tip.is_some() && w.view.refused.is_some());
        assert_eq!(titles(&w), ["First", "First"], "a new one, beside the one it came from");
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn an_imported_chat_has_to_fit() {
        let mut w = Window::new(Phase::Running);
        let ctx = w.ctx.clone();
        w.view.server.context = Some(1000);
        let chat = |file: &str, used| spaces::Imported {
            file: file.into(),
            messages: Some(vec![Saved { mine: true, text: file.into(), ..Default::default() }, Saved { text: "a".into(), ..Default::default() }]),
            used,
        };
        w.view.import(&ctx, vec![chat("over", 1001), chat("tight", 900), chat("well", 500), chat("full", 1000)]);
        assert!(w.view.refused.as_ref().is_some_and(|r| r.contains("over") && !r.contains("tight")));
        assert_eq!(texts(&w), ["well", "a"]);
        assert!(matches!(&w.view.question, Some(spaces::Question::Import(f)) if f.file == "tight"));
        // no to the first one, yes to the other
        let button = |w: &mut Window, x: f32| {
            w.frame(vec![], Modifiers::NONE);
            w.frame(vec![], Modifiers::NONE);
            let rect = w.ctx.memory(|m| m.area_rect(egui::Id::new("chat-question"))).unwrap();
            let pos = Pos2::new(rect.right() - x, rect.bottom() - 30.0);
            w.frame(vec![Event::PointerMoved(pos)], Modifiers::NONE);
            for pressed in [true, false] {
                let button = egui::PointerButton::Primary;
                w.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }], Modifiers::NONE);
            }
        };
        button(&mut w, 110.0);
        assert!(matches!(&w.view.question, Some(spaces::Question::Import(f)) if f.file == "full"));
        button(&mut w, 40.0);
        assert!(w.view.question.is_none() && w.view.used == 1000);
        assert_eq!(texts(&w), ["full", "a"]);
        assert_eq!(titles(&w).len(), 2);
    }

    #[test]
    fn workspaces() {
        let mut w = Window::new(Phase::Running);
        let ctx = w.ctx.clone();
        let top = w.view.dir.with_file_name("folders");
        for f in ["web", "api"] {
            std::fs::create_dir_all(top.join(f)).unwrap();
            std::fs::write(top.join(f).join("a.txt"), f).unwrap();
        }
        // a folder that is dropped becomes one, only once
        w.view.attach(&top.join("web"));
        w.view.attach(&top.join("web"));
        assert_eq!(w.view.spaces.all.len(), 1);
        let web = w.view.space.clone().unwrap();
        assert!(web.name == "web" && !web.id.is_empty() && w.view.folder.as_ref().is_some_and(Folder::can_write));
        // what it may do is remembered
        w.view.let_write(false);
        assert!(!w.view.spaces.get(&web.id).unwrap().write && !w.view.folder.as_ref().unwrap().can_write());
        // another name and another folder, chosen in the editor
        w.view.spaces_panel = Some(Default::default());
        w.frame(vec![], Modifiers::NONE);
        w.frame(vec![], Modifiers::NONE);
        let click = |w: &mut Window, x: f32, y: f32| {
            w.frame(vec![], Modifiers::NONE);
            w.frame(vec![], Modifiers::NONE);
            let rect = w.ctx.memory(|m| m.area_rect(egui::Id::new("chat-spaces"))).unwrap();
            let pos = Pos2::new(if x < 0.0 { rect.right() + x } else { rect.left() + x }, if y < 0.0 { rect.bottom() + y } else { rect.top() + y });
            w.frame(vec![Event::PointerMoved(pos)], Modifiers::NONE);
            for pressed in [true, false] {
                let button = egui::PointerButton::Primary;
                w.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }], Modifiers::NONE);
            }
        };
        click(&mut w, -70.0, 60.0 + 25.0);
        w.time += 1.0; // (or it would be a double click)
        click(&mut w, 150.0, 62.0);
        w.write(" shop");
        w.view.add_to_edited(&top.join("web"));
        assert!(w.view.refused.take().is_some(), "it is there already");
        w.view.add_to_edited(&top.join("api"));
        click(&mut w, -50.0, -30.0);
        let shop = w.view.space.clone().unwrap();
        assert_eq!((shop.name.as_str(), shop.folders.len(), shop.id == web.id), ("web shop", 2, true));
        assert_eq!(w.view.folder.as_ref().unwrap().labels(), ["web", "api"]);
        // the chat remembers it, and it goes to a new one but not to an incognito one
        talk(&mut w, "q", "a");
        w.view.store();
        let id = w.view.id.clone().unwrap();
        w.view.enter_incognito();
        assert!(w.view.space.is_none() && w.view.folder.is_none());
        w.view.attach(&top.join("api"));
        assert!(w.view.folder.is_some() && w.view.spaces.all.len() == 1, "nothing is written of it");
        w.view.leave_incognito();
        w.view.new_chat();
        assert_eq!(w.view.space.as_ref().map(|s| s.name.as_str()), Some("web shop"));
        w.view.leave_space();
        w.view.open_saved(&ctx, &id);
        assert_eq!(w.view.space.as_ref().map(|s| s.name.as_str()), Some("web shop"));
        // removed from the list, the chat goes on with its first folder and the folders stay
        w.view.leave_space();
        w.view.spaces.remove(&shop.id).unwrap();
        w.view.new_chat();
        w.view.open_saved(&ctx, &id);
        assert!(w.view.space.as_ref().is_some_and(|s| s.id.is_empty() && s.name == "web") && w.view.spaces.all.is_empty());
        assert!(top.join("api/a.txt").exists());
    }

    /// With the git of this computer.
    #[test]
    fn the_git_of_a_workspace() {
        let mut w = Window::new(Phase::Running);
        let dir = w.view.dir.with_file_name("repo");
        std::fs::create_dir_all(&dir).unwrap();
        w.view.attach(&dir);
        let until = |w: &mut Window, what: &dyn Fn(&ChatView) -> bool| {
            for _ in 0..1200 {
                w.frame(vec![], Modifiers::NONE);
                if what(&w.view) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            false
        };
        let kind = |v: &ChatView| v.repo.as_ref().map(|r| r.state.kind.clone());
        assert!(until(&mut w, &|v| v.repo.as_ref().is_some_and(|r| r.seen())));
        if kind(&w.view) == Some(crate::git::Kind::Missing) {
            return;
        }
        // the button that says "git" starts it
        let row = 720.0 - 8.0 - 13.0;
        let size = |w: &Window, text: &str| w.ctx.fonts(|f| f.layout_no_wrap(text.into(), FontId::proportional(12.5), fg()).size().x);
        let x = 16.0 + 14.0 + size(&w, "History") + 16.0 + size(&w, "repo") + 16.0 + 6.0;
        let left = tree::WIDTH.min(SIZE.x / 2.0);
        let pos = Pos2::new(left + x, row);
        w.frame(vec![Event::PointerMoved(pos)], Modifiers::NONE);
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            w.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }], Modifiers::NONE);
        }
        assert!(until(&mut w, &|v| kind(v) == Some(crate::git::Kind::Ready)), "{:?}", w.view.refused);
        // a commit that git does not take says why, and its text is not lost
        std::fs::write(dir.join("a.txt"), "1").unwrap();
        w.view.repo_stale = true;
        assert!(until(&mut w, &|v| v.repo.as_ref().is_some_and(|r| r.state.changes.len() == 1)));
        // (while the chat looks at it, its settings cannot be changed)
        let once = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(&dir).args(args).output().unwrap().status.success();
        let git = |args: &[&str]| assert!((0..100).any(|_| once(args) || { std::thread::sleep(Duration::from_millis(50)); false }), "{args:?}");
        git(&["config", "user.name", ""]);
        git(&["config", "user.email", ""]);
        git(&["config", "user.useConfigOnly", "true"]);
        git(&["config", "commit.gpgsign", "false"]);
        let commit = |w: &mut Window, text: &str| {
            w.view.commit.open = true;
            w.time += 1.0;
            w.frame(vec![], Modifiers::NONE);
            w.frame(vec![], Modifiers::NONE);
            let rect = w.ctx.memory(|m| m.area_rect(egui::Id::new("chat-commit"))).unwrap();
            for pos in [Pos2::new(rect.right() - 40.0, rect.bottom() - 73.0), Pos2::new(rect.right() - 50.0, rect.bottom() - 30.0)] {
                w.frame(vec![Event::PointerMoved(pos)], Modifiers::NONE);
                for pressed in [true, false] {
                    let button = egui::PointerButton::Primary;
                    w.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }], Modifiers::NONE);
                }
                if !text.is_empty() && w.view.commit.text.is_empty() {
                    w.write(text);
                }
            }
        };
        commit(&mut w, "first one");
        assert!(!w.view.commit.open);
        assert!(until(&mut w, &|v| v.refused.is_some()), "nobody signs it");
        assert!(w.view.commit.text == "first one" && w.view.input.is_empty());
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "test@example.com"]);
        // in the middle of looking at it: it waits for its turn
        assert!(until(&mut w, &|v| v.repo.as_ref().is_some_and(|r| !r.busy())));
        w.view.repo_stale = true;
        w.frame(vec![], Modifiers::NONE);
        commit(&mut w, "");
        assert!(until(&mut w, &|v| v.tip == Some("git_committed")), "{:?}", w.view.refused);
        let state = w.view.repo.as_ref().unwrap().state.clone();
        assert!(state.changes.is_empty() && state.branches.len() == 1 && w.view.commit.text.is_empty());

        git(&["branch", "other"]);
        let part = dir.join("part");
        std::fs::create_dir(&part).unwrap();
        w.view.open_folder(&part, true);
        assert!(until(&mut w, &|v| v.repo.as_ref().is_some_and(|r| r.state.branches.len() == 2)));
        w.view.switch_branch(&w.ctx, "other".into(), None);
        assert!(until(&mut w, &|v| v.refused.as_ref().is_some_and(|s| s.contains("repository root"))));
        let mut cfg = w.view.ctrl.config();
        cfg.ui.git_switch_from_subfolder = true;
        w.view.ctrl.send(Cmd::SetConfig(cfg));
        assert!(until(&mut w, &|v| v.ctrl.config().ui.git_switch_from_subfolder));
        for x in [155.0, 40.0] {
            w.view.switch_branch(&w.ctx, "other".into(), None);
            assert!(until(&mut w, &|v| matches!(v.question, Some(spaces::Question::Switch(..)))));
            assert_eq!(crate::git::look(&dir).branch, state.branch);
            w.frame(vec![], Modifiers::NONE);
            w.frame(vec![], Modifiers::NONE);
            let rect = w.ctx.memory(|m| m.area_rect(egui::Id::new("chat-question"))).unwrap();
            click(&mut w, Pos2::new(rect.right() - x, rect.bottom() - 30.0));
            assert!(w.view.question.is_none());
        }
        assert!(until(&mut w, &|v| v.repo.as_ref().is_some_and(|r| r.state.branch == "other")));
    }

    #[test]
    fn an_incognito_chat_leaves_nothing() {
        let mut w = Window::new(Phase::Running);
        talk(&mut w, "normal", "a");
        w.view.input = "draft".into();
        w.view.enter_incognito();
        assert!(w.view.messages.is_empty() && w.view.input.is_empty());
        talk(&mut w, "secret", "b");
        let image = attach::keep_pasted(b"png").unwrap();
        w.view.attach(&image);
        assert_eq!((titles(&w), w.view.files.len()), (vec!["normal".to_string()], 1));
        w.view.leave_incognito();
        assert_eq!((texts(&w), w.view.input.as_str()), (vec!["normal", "a"], "draft"));
        assert!(!image.exists() && titles(&w) == ["normal"]);
        // nor does one when the window closes, or from the list
        w.view.enter_incognito();
        talk(&mut w, "secret", "b");
        let (ctx, id) = (w.ctx.clone(), history::list(&w.view.dir)[0].id.clone());
        w.view.open_saved(&ctx, &id);
        assert_eq!((texts(&w), w.view.behind.is_none()), (vec!["normal", "a"], true));
        let all = std::fs::read_dir(&w.view.dir).unwrap().flatten().map(|f| std::fs::read_to_string(f.path()).unwrap()).collect::<String>();
        assert!(!all.contains("secret"));
    }

    enum UndoChat {
        Saved,
        Incognito,
        HistoryOff,
        #[cfg(target_os = "linux")]
        WithoutRecovery,
    }

    #[test]
    fn undo_parity_saved() {
        check_undo(UndoChat::Saved);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn undo_parity_saved_without_recovery() {
        check_undo(UndoChat::WithoutRecovery);
    }

    #[test]
    fn undo_parity_incognito() {
        check_undo(UndoChat::Incognito);
    }

    #[test]
    fn undo_parity_history_off() {
        check_undo(UndoChat::HistoryOff);
    }

    fn check_undo(mode: UndoChat) {
        let saved = !matches!(mode, UndoChat::HistoryOff | UndoChat::Incognito);
        for bulk in [false, true] {
            let mut cfg = Config::default();
            cfg.ui.chat_history = !matches!(mode, UndoChat::HistoryOff);
            cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = "9".into();
            let mut w = Window::with_config(Phase::Running, cfg, "m");
            let v = &mut w.view;
            let base = v.dir.parent().unwrap().to_path_buf();
            let project = base.join("project");
            let store = base.join("data/magma/recovery");
            std::fs::create_dir_all(&project).unwrap();
            std::fs::create_dir(base.join("data")).unwrap();
            std::fs::write(project.join("existing"), "one").unwrap();
            #[cfg(target_os = "linux")]
            if !matches!(mode, UndoChat::WithoutRecovery) {
                v.recovery = Some(store.clone());
            }
            if matches!(mode, UndoChat::Incognito) {
                v.enter_incognito();
            }
            v.open_folder(&project, true);
            // Keep temporary backups inside the test window's directory too.
            if !saved {
                v.folder = Some(v.folder.as_ref().unwrap().again(base.join("copies")));
            }
            let folder = v.folder.as_ref().unwrap();
            let run = |tool, args| folder.run(tool, args, &|| false).0;
            assert!(!run("read_file", r#"{"path":"existing"}"#).failed);
            let edit = run("replace", r#"{"path":"existing","old":"one","new":"two"}"#);
            let create = run("write_file", r#"{"path":"new","content":"created"}"#);
            assert!(edit.change.is_some() && create.change.is_some());
            v.messages = vec![Message::new(true, "q".into()), Message { steps: vec![edit, create], ..Default::default() }];
            // Off never stops Undo all: there is nothing to keep track of.
            assert_eq!(v.store(), if saved { Stored::Saved } else { Stored::Off });

            #[cfg(windows)]
            let retain = false;
            #[cfg(target_os = "linux")]
            let retain = {
                let available = platform::recovery::available(&project, &store);
                if std::env::var_os("MAGMA_TEST_RETENTION").is_some() {
                    assert!(available, "this run requires an ext filesystem");
                }
                matches!(mode, UndoChat::Saved) && available
            };
            let remove = cfg!(windows) || retain;
            assert_eq!(v.can_undo().contains(&(1, 1)), remove);
            if bulk {
                v.undo_all();
            } else {
                let result = v.undo(1, 1);
                if remove {
                    assert!(result.done());
                } else {
                    assert_eq!(result, Undo::Refused);
                }
                assert_eq!(std::fs::read(project.join("existing")).unwrap(), b"two");
                assert_eq!(v.undo(1, 0), Undo::Restored);
            }
            let steps = &v.messages[1].steps;
            assert_eq!(std::fs::read(project.join("existing")).unwrap(), b"one");
            assert!(steps[0].undone && v.undone.contains("existing"));
            assert_eq!(steps[1].undone, remove);
            assert_eq!(v.undone.contains("new"), remove);
            assert!(v.can_undo().is_empty());
            assert_eq!(store.try_exists().unwrap(), retain);
            assert_eq!(project.join("new").try_exists().unwrap(), !remove);
            if retain {
                let Some(Undo::Retained(place)) = &steps[1].outcome else { panic!("missing recovery location") };
                assert_eq!(std::fs::read(PathBuf::from(place).join("payload")).unwrap(), b"created");
            } else if remove {
                assert_eq!(steps[1].outcome, Some(Undo::Removed));
            } else {
                assert_eq!(steps[1].outcome, None);
                assert_eq!(std::fs::read(project.join("new")).unwrap(), b"created");
            }
            if saved {
                let (_, messages) = history::load(&v.dir, v.id.as_ref().unwrap()).unwrap();
                assert!(messages[1].steps[0].undone);
                assert_eq!(messages[1].steps[1].undone, remove);
            } else {
                assert!(history::list(&v.dir).is_empty());
            }
        }
    }

    /// A saved chat with a1 (a: one → two), b1 (b: x → y), a2 (a: two → three) and c (new file).
    fn undo_chat() -> (Window, PathBuf, String) {
        let mut cfg = Config::default();
        cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = "9".into();
        let mut w = Window::with_config(Phase::Running, cfg, "m");
        let v = &mut w.view;
        let base = v.dir.parent().unwrap().to_path_buf();
        let project = base.join("project");
        std::fs::create_dir_all(base.join("data")).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("a"), "one").unwrap();
        std::fs::write(project.join("b"), "x").unwrap();
        #[cfg(target_os = "linux")]
        {
            v.recovery = Some(base.join("data/magma/recovery"));
        }
        v.open_folder(&project, true);
        let folder = v.folder.as_ref().unwrap();
        let run = |tool, args| folder.run(tool, args, &|| false).0;
        assert!(!run("read_file", r#"{"path":"a"}"#).failed && !run("read_file", r#"{"path":"b"}"#).failed);
        let steps = vec![
            run("replace", r#"{"path":"a","old":"one","new":"two"}"#),
            run("replace", r#"{"path":"b","old":"x","new":"y"}"#),
            run("replace", r#"{"path":"a","old":"two","new":"three"}"#),
            run("write_file", r#"{"path":"new","content":"created"}"#),
        ];
        assert!(steps.iter().all(|s| s.change.is_some()));
        v.messages = vec![Message::new(true, "q".into()), Message { steps, ..Default::default() }];
        v.store();
        let id = v.id.clone().unwrap();
        (w, project, id)
    }

    #[test]
    fn an_interrupted_undo_all_leaves_nothing_pending() {
        let (mut w, project, id) = undo_chat();
        let new_too = cfg!(windows) || w.view.can_retain();
        // Stop right after the second change is undone in the folder, as a crash would.
        let calls = std::cell::Cell::new(0);
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            w.view.undo_all_with(|folder, step| {
                let result = folder.undo(step);
                calls.set(calls.get() + 1);
                assert_ne!(calls.get(), 2, "interrupted");
                result
            })
        }));
        std::panic::set_hook(previous);
        assert!(stopped.is_err());
        let (_, saved) = history::load(&w.view.dir, &id).unwrap();
        assert_eq!(saved[1].steps.iter().filter(|s| s.undone).count(), 1, "the first one is saved before the second runs");
        // As after a restart.
        let ctx = w.ctx.clone();
        (w.view.id, w.view.refused) = (None, None);
        w.view.open_saved(&ctx, &id);
        w.view.undo_all();
        assert_eq!(std::fs::read(project.join("a")).unwrap(), b"one");
        assert_eq!(std::fs::read(project.join("b")).unwrap(), b"x");
        assert_eq!(project.join("new").exists(), !new_too);
        assert_eq!((w.view.refused.as_deref(), w.view.tip), (None, Some("folder_settled")));
        assert!(w.view.can_undo().is_empty());
        let (_, saved) = history::load(&w.view.dir, &id).unwrap();
        let undone: Vec<bool> = saved[1].steps.iter().map(|s| s.undone).collect();
        assert_eq!(undone, [true, true, true, new_too]);
        assert_eq!(saved[1].steps.iter().filter(|s| s.outcome == Some(Undo::Settled)).count(), 1);
    }

    #[test]
    fn undo_all_stops_when_the_chat_cannot_be_saved() {
        let (mut w, project, id) = undo_chat();
        let new_too = cfg!(windows) || w.view.can_retain();
        let read = |name: &str| std::fs::read(project.join(name)).ok();
        let names = ["a", "b", "new"];
        let before = names.map(read);
        // The save after the first change undone fails: there is a folder where its temporary file goes.
        let blocker = w.view.dir.join(format!("{id}.tmp"));
        let calls = std::cell::Cell::new(0);
        w.view.undo_all_with(|folder, step| {
            let result = folder.undo(step);
            calls.set(calls.get() + 1);
            std::fs::create_dir_all(&blocker).unwrap();
            result
        });
        assert_eq!(calls.get(), 1, "nothing more is undone after a failed save");
        let undone: Vec<String> = w.view.messages[1].steps.iter().filter(|s| s.undone).map(|s| s.path.clone()).collect();
        assert_eq!(undone.len(), 1);
        for (name, was) in names.into_iter().zip(&before) {
            assert_eq!(read(name) != *was, name == undone[0], "{name}");
        }
        let not_saved = t(w.view.server.lang, "chat_not_saved");
        let reason = not_saved.split("{error}").next().unwrap();
        assert!(w.view.refused.as_deref().is_some_and(|r| r.starts_with(reason)), "the reason stays in sight: {:?}", w.view.refused);
        let (_, saved) = history::load(&w.view.dir, &id).unwrap();
        assert!(saved[1].steps.iter().all(|s| !s.undone), "the chat on disk is as it was");
        // Once it can be saved, as after a restart: the change already undone is settled and the rest follows.
        std::fs::remove_dir(&blocker).unwrap();
        let ctx = w.ctx.clone();
        (w.view.id, w.view.refused) = (None, None);
        w.view.open_saved(&ctx, &id);
        w.view.undo_all();
        assert_eq!((read("a").as_deref(), read("b").as_deref()), (Some(&b"one"[..]), Some(&b"x"[..])));
        assert_eq!(project.join("new").exists(), !new_too);
        let tip = if w.view.can_retain() { "folder_settled_recovery" } else { "folder_settled" };
        assert_eq!((w.view.refused.as_deref(), w.view.tip), (None, Some(tip)));
        let (_, saved) = history::load(&w.view.dir, &id).unwrap();
        let undone: Vec<bool> = saved[1].steps.iter().map(|s| s.undone).collect();
        assert_eq!(undone, [true, true, true, new_too]);
    }

    #[test]
    fn undo_settles_only_a_file_already_as_before() {
        let (mut w, project, id) = undo_chat();
        let a = project.join("a");
        // Changed by somebody else: nothing is marked.
        std::fs::write(&a, "other").unwrap();
        assert_eq!(w.view.undo(1, 2), Undo::Refused);
        assert!(w.view.refused.take().is_some() && w.view.tip.is_none() && !w.view.messages[1].steps[2].undone);
        assert_eq!(std::fs::read(&a).unwrap(), b"other");
        // An earlier change is not undone while a later one of the same file stands.
        std::fs::write(&a, "one").unwrap();
        assert_eq!(w.view.undo(1, 0), Undo::Refused);
        assert!(w.view.refused.take().is_some() && !w.view.messages[1].steps[0].undone);
        // Back as before both: both are marked, and the file is not written.
        let written = std::fs::metadata(&a).unwrap().modified().unwrap();
        assert_eq!(w.view.undo(1, 2), Undo::Settled);
        assert_eq!(std::fs::metadata(&a).unwrap().modified().unwrap(), written);
        assert_eq!(std::fs::read(&a).unwrap(), b"one");
        assert_eq!((w.view.refused.as_deref(), w.view.tip), (None, Some("folder_settled")));
        let steps = &w.view.messages[1].steps;
        assert!(steps[0].undone && steps[2].undone && !steps[1].undone && w.view.undone.contains("a"));
        assert_eq!((&steps[0].outcome, &steps[2].outcome), (&Some(Undo::Settled), &Some(Undo::Settled)));
        let (_, saved) = history::load(&w.view.dir, &id).unwrap();
        assert!(saved[1].steps[0].undone && saved[1].steps[2].undone);
        // A new file removed by hand, where new files can be undone.
        if cfg!(windows) || w.view.can_retain() {
            w.view.tip = None;
            std::fs::remove_file(project.join("new")).unwrap();
            assert_eq!(w.view.undo(1, 3), Undo::Gone);
            let tip = if w.view.can_retain() { "folder_settled_recovery" } else { "folder_settled" };
            assert_eq!((w.view.refused.as_deref(), w.view.tip), (None, Some(tip)));
        }
    }

    #[test]
    fn undo_never_settles_past_a_change_waiting_for_review() {
        let (mut w, project, _) = undo_chat();
        let v = &mut w.view;
        let a3 = v.folder.as_ref().unwrap().run("replace", r#"{"path":"a","old":"three","new":"four"}"#, &|| false).0;
        assert!(a3.change.is_some());
        let mut a2 = v.messages[1].steps.remove(2);
        a2.outcome = Some(Undo::Review("place".into()));
        v.messages.extend([
            Message::new(true, "q2".into()),
            Message { steps: vec![a2], ..Default::default() },
            Message::new(true, "q3".into()),
            Message { steps: vec![a3], ..Default::default() },
        ]);
        // As before a1, but a2 waits for review in between: nothing is marked.
        std::fs::write(project.join("a"), "one").unwrap();
        assert_eq!(v.undo(5, 0), Undo::Refused);
        assert!(!v.messages[5].steps[0].undone && !v.messages[1].steps[0].undone && v.tip.is_none());
        assert_eq!(std::fs::read(project.join("a")).unwrap(), b"one");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn recovery_respects_chat_privacy_and_survives_bulk_undo() {
        let mut w = Window::new(Phase::Running);
        let base = w.view.dir.parent().unwrap().to_path_buf();
        let project = base.join("project");
        let store = base.join("data/magma/recovery");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir(base.join("data")).unwrap();
        w.view.recovery = Some(store.clone());
        w.view.attach(&project);
        let create = |view: &mut ChatView| {
            let f = view.folder.as_ref().unwrap();
            let step = f.run("write_file", r#"{"path":"new","content":"one"}"#, &|| false).0;
            assert!(step.change.is_some());
            view.messages = vec![Message::new(true, "q".into()), Message { steps: vec![step], ..Default::default() }];
        };
        create(&mut w.view);
        let supported = platform::recovery::available(&project, &store);
        assert_eq!(w.view.can_retain(), supported);
        if std::env::var_os("MAGMA_TEST_RETENTION").is_some() {
            assert!(supported, "this run requires an ext filesystem");
        }
        w.view.enter_incognito();
        w.view.open_folder(&project, true);
        assert!(!w.view.can_retain());
        w.view.leave_incognito();
        let mut cfg = w.view.ctrl.config();
        cfg.ui.chat_history = false;
        let private = Controller::new(cfg, Lang::En, Arc::new(|| {}));
        let original = std::mem::replace(&mut w.view.ctrl, private);
        assert!(!w.view.can_retain());
        assert_eq!(w.view.undo(1, 0), Undo::Refused);
        w.view.ctrl = original;
        assert!(!store.exists());
        let f = w.view.folder.as_ref().unwrap();
        let edit = f.run("replace", r#"{"path":"new","old":"one","new":"two"}"#, &|| false).0;
        w.view.messages[1].steps.push(edit);
        w.view.undo_all();
        assert!(w.view.messages[1].steps[1].undone);
        if !supported {
            assert_eq!(std::fs::read(project.join("new")).unwrap(), b"one");
            assert!(!store.exists());
            return;
        }
        let Some(Undo::Retained(place)) = &w.view.messages[1].steps[0].outcome else { panic!("failed to retain") };
        let payload = PathBuf::from(place).join("payload");
        assert!(!project.join("new").exists() && w.view.undone.contains("new"));
        let id = w.view.id.clone().unwrap();
        w.view.delete_saved(&id);
        let panel = w.view.saved_chats();
        assert!(panel.recovery.is_some() && !panel.review);
        assert_eq!(std::fs::read(payload).unwrap(), b"one");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn recovery_survives_deleting_the_last_chat() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let mut w = Window::new(Phase::Running);
        talk(&mut w, "question", "answer");
        let id = w.view.id.clone().unwrap();
        let base = w.view.dir.parent().unwrap().to_path_buf();
        let store = base.join("data/magma/recovery");
        let load = |view: &ChatView| Panel::load(&view.dir, Some(store.clone()));
        assert!(load(&w.view).recovery.is_none() && !store.exists());
        std::fs::create_dir_all(&store).unwrap();
        std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(load(&w.view).recovery.is_none());
        let entry = store.join("one");
        symlink(&w.view.dir, store.join("link")).unwrap();
        assert!(load(&w.view).recovery.is_none());
        std::fs::create_dir(&entry).unwrap();
        std::fs::write(entry.join("payload"), "retained").unwrap();
        let alias = base.join("alias");
        symlink(&store, &alias).unwrap();
        assert!(Panel::load(&w.view.dir, Some(alias)).recovery.is_none());
        w.view.delete_saved(&id);
        w.view.enter_incognito();
        w.view.leave_incognito();
        let panel = load(&w.view);
        assert!(panel.chats.is_empty());
        assert_eq!(panel.recovery.as_ref(), Some(&store));
        w.view.panel = Some(panel);
        w.frame(vec![], Modifiers::NONE);
        w.frame(vec![], Modifiers::NONE);
        let rect = w.ctx.memory(|m| m.area_rect(egui::Id::new("chat-history"))).unwrap();
        // Lose private permissions while the panel is open. Do not launch the file manager.
        std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(load(&w.view).recovery.is_none());
        click(&mut w, Pos2::new(rect.center().x, rect.top() + 76.0));
        assert_eq!(w.view.refused.as_deref(), Some(t(Lang::En, "recovery_unavailable")));
        assert_eq!(std::fs::read(entry.join("payload")).unwrap(), b"retained");
    }

    #[test]
    fn the_list_with_the_mouse() {
        let mut w = Window::new(Phase::Running);
        talk(&mut w, "first", "a1");
        w.view.new_chat();
        talk(&mut w, "second", "b1");
        w.view.panel = Some(w.view.saved_chats());
        w.frame(vec![], Modifiers::NONE);
        w.frame(vec![], Modifiers::NONE);
        let rect = w.ctx.memory(|m| m.area_rect(egui::Id::new("chat-history"))).unwrap();
        let second_row = rect.top() + 60.0 + 42.0 + 20.0;
        // the cross asks, and the question is answered in its place
        click(&mut w, Pos2::new(rect.right() - 26.0, second_row));
        assert!(w.view.panel.as_ref().unwrap().asking.is_some() && titles(&w).len() == 2);
        click(&mut w, Pos2::new(rect.right() - 24.0, second_row));
        assert!(w.view.panel.as_ref().unwrap().asking.is_none() && titles(&w).len() == 2);
        // anywhere else in the row opens it
        click(&mut w, Pos2::new(rect.left() + 60.0, second_row));
        assert!(w.view.panel.is_none());
        assert_eq!(w.view.messages.len(), 2);
        // and outside the list, it closes
        w.view.panel = Some(w.view.saved_chats());
        w.frame(vec![], Modifiers::NONE);
        click(&mut w, Pos2::new(200.0, 80.0));
        assert!(w.view.panel.is_none());
    }

    /// With Basalt running (MAGMA_TEST_PORT and MAGMA_TEST_CONFIG) and a context of 32K.
    #[test]
    #[ignore]
    fn real_summary() {
        let cfg = chat::real_chat_config();
        let health = api::health(&cfg);
        let mut w = Window::with_config(Phase::Running, cfg, &health.model.unwrap());
        w.view.server.context = health.max_context;
        w.view.effort = "none".into();
        let wait = |w: &mut Window| {
            for _ in 0..2400 {
                w.frame(vec![], Modifiers::NONE);
                if !w.view.busy() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            panic!("no end");
        };
        for _ in 0..40 {
            w.frame(vec![], Modifiers::NONE); // what the model can do
            std::thread::sleep(Duration::from_millis(50));
        }
        w.write("I am planning a trip to Lisbon from 3 to 7 May with a budget of 600 euros. Suggest three neighbourhoods in one line.");
        w.key(Key::Enter, Modifiers::NONE);
        wait(&mut w);
        w.view.input = "I choose Alfama. Keep this list of prices and answer only: noted.\n".to_string() + &(0..2600).map(|i| format!("Hotel {i}: {} euros\n", 40 + i * 7 % 90)).collect::<String>();
        w.key(Key::Enter, Modifiers::NONE);
        wait(&mut w);
        println!("used {} of {:?}, left {:?}, {:?}", w.view.used, w.view.server.context, w.view.left(), w.view.problem);
        assert!(w.view.left().unwrap() < 0.1);
        let (ctx, t0) = (w.ctx.clone(), Instant::now());
        w.view.sum_up(&ctx, w.view.said());
        wait(&mut w);
        println!("in {:?}: {:?}\n{}", t0.elapsed(), w.view.refused, w.view.input);
        assert!(w.view.messages.is_empty() && w.view.tip.is_some());
        for word in ["Lisb", "600", "Alfama"] {
            assert!(w.view.input.contains(word), "{word}");
        }
    }

    /// With Basalt running (MAGMA_TEST_PORT and MAGMA_TEST_CONFIG): the summary is in the language of the conversation, whatever that of the app is.
    #[test]
    #[ignore]
    fn real_summary_languages() {
        let cfg = chat::real_chat_config();
        let health = api::health(&cfg);
        // (language, conversation, words of which the summary has one)
        let talks = [
            ("es", ["Quiero pintar el salón de 20 m² con 150 euros. ¿Qué pintura compro?", "Una plástica mate lavable: con 5 litros das dos manos.", "Vale, color arena. ¿Y el rodillo?", "De pelo corto, 22 cm, para pared lisa."], " que | para "),
            ("en", ["I want to paint my 20 m² living room with 150 euros. Which paint should I buy?", "A washable matt emulsion: 5 litres are enough for two coats.", "OK, sand colour. And the roller?", "Short pile, 22 cm, for a smooth wall."], " the | my "),
            ("fr", ["Je veux peindre mon salon de 20 m² avec 150 euros. Quelle peinture acheter ?", "Une acrylique mate lessivable : 5 litres suffisent pour deux couches.", "D'accord, couleur sable. Et le rouleau ?", "À poils courts, 22 cm, pour un mur lisse."], " je | pour |J'ai|Je "),
            ("de", ["Ich möchte mein 20 m² großes Wohnzimmer für 150 Euro streichen. Welche Farbe soll ich kaufen?", "Eine matte, waschbare Dispersionsfarbe: 5 Liter reichen für zwei Anstriche.", "Gut, Sandfarbe. Und die Rolle?", "Kurzflorig, 22 cm, für glatte Wände."], " und | ich |Ich "),
            ("ja", ["20平米のリビングを150ユーロで塗りたいです。どの塗料を買えばいいですか？", "洗えるつや消しの水性塗料がおすすめです。5リットルで2回塗れます。", "では砂色にします。ローラーは？", "滑らかな壁なら短毛の22cmです。"], "です|ます|たい"),
            ("ru", ["Хочу покрасить гостиную 20 м² за 150 евро. Какую краску купить?", "Матовую моющуюся водоэмульсионную: 5 литров хватит на два слоя.", "Хорошо, песочный цвет. А валик?", "С коротким ворсом, 22 см, для гладкой стены."], " для | на "),
            ("code", ["Fix this: def total(l): return sum(x.price for x in l)", "`def total(l): return sum(x.price * x.amount for x in l)`", "ahora añade un descuento del 10 % si pasa de 100", "`t = ...; return t * 0.9 if t > 100 else t`"], " que | para | el "),
        ];
        let mut wrong = vec![];
        for lang in [Lang::Es, Lang::En] {
            for (name, talk, words) in &talks {
                let mut w = Window::with_config(Phase::Running, cfg.clone(), health.model.as_deref().unwrap());
                w.view.server.lang = lang;
                w.view.server.context = health.max_context;
                for _ in 0..40 {
                    w.frame(vec![], Modifiers::NONE); // what the model can do
                    std::thread::sleep(Duration::from_millis(50));
                }
                w.view.messages = talk.iter().enumerate().map(|(i, t)| Message::new(i % 2 == 0, t.to_string())).collect();
                let ctx = w.ctx.clone();
                w.view.sum_up(&ctx, w.view.said());
                for _ in 0..1200 {
                    w.frame(vec![], Modifiers::NONE);
                    if !w.view.busy() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                let text = w.view.input.clone();
                // (once, Gemma 4 went from Russian to Ukrainian)
                let ok = words.split('|').any(|x| text.contains(x)) && !(*name == "ru" && text.contains('і'));
                println!("\n{} app {lang:?}, talk {name}: {:?}\n{text}", if ok { "ok  " } else { "BAD " }, w.view.refused);
                if !ok {
                    wrong.push(format!("{lang:?} {name}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// With Basalt running (MAGMA_TEST_PORT and MAGMA_TEST_CONFIG).
    #[test]
    #[ignore]
    fn real_conversation() {
        let cfg = chat::real_chat_config();
        let model = api::health(&cfg).model.unwrap();
        let mut w = Window::with_config(Phase::Running, cfg, &model);
        w.view.effort = "none".into();
        let ctx = w.ctx.clone();
        let wait = |w: &mut Window| {
            for _ in 0..600 {
                w.frame(vec![], Modifiers::NONE);
                if w.view.running.is_none() {
                    println!("{:?} used {} at {:?}", texts(w), w.view.used, w.view.speed);
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            panic!("no end");
        };
        for _ in 0..40 {
            w.frame(vec![], Modifiers::NONE); // what the model can do
            std::thread::sleep(Duration::from_millis(50));
        }
        w.write("Say a random number from 1 to 1000. Only the number.");
        w.key(Key::Enter, Modifiers::NONE);
        wait(&mut w);
        let used = w.view.used;
        let mut replies = std::collections::HashSet::new();
        for _ in 0..4 {
            w.view.again(&ctx);
            wait(&mut w);
            replies.insert(w.view.messages[1].text.clone());
            assert_eq!(w.view.messages.len(), 2);
        }
        assert!(replies.len() > 1, "always the same: {replies:?}");
        w.view.edit();
        w.view.input = "Say the word basalt. Only the word.".into();
        w.key(Key::Enter, Modifiers::NONE);
        wait(&mut w);
        assert!(w.view.messages.len() == 2 && w.view.messages[1].text.to_lowercase().contains("basalt"));
        assert!(w.view.used < used + 10, "the old question is not there any more");
        // stopped before a word: the reply there was comes back
        let before = w.view.messages[1].text.clone();
        w.view.again(&ctx);
        w.key(Key::Escape, Modifiers::NONE);
        assert_eq!(w.view.messages.last().unwrap().text, before);
    }

    #[test]
    fn files_go_with_the_message() {
        let mut w = Window::new(Phase::Running);
        let dir = std::env::temp_dir().join(format!("magma-test-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            std::fs::write(dir.join(name), bytes).unwrap();
            egui::DroppedFile { path: Some(dir.join(name)), ..Default::default() }
        };
        let drop = |w: &mut Window, files: Vec<egui::DroppedFile>| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), dropped_files: files, ..Default::default() };
            let view = &mut w.view;
            let _ = w.ctx.run(input, |ctx| view.show(ctx, egui::ViewportClass::Deferred));
        };
        drop(&mut w, vec![file("a.txt", b"x"), file("b.pdf", b"%PDF"), file("a.txt", b"x")]);
        assert_eq!(w.view.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["a.txt", "b.pdf"]);
        drop(&mut w, vec![file("c.mp3", b"ID3")]);
        assert!(w.view.files.len() == 2 && w.view.refused.as_ref().unwrap().contains("c.mp3"));
        // without a word, and as nobody answers they come back
        w.send();
        assert!(w.view.running.is_some() && w.view.files.is_empty() && w.view.refused.is_none());
        for _ in 0..200 {
            if w.view.running.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            w.frame(vec![], Modifiers::NONE);
        }
        assert_eq!((w.view.files.len(), w.view.messages.len()), (2, 0));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_nearest_level() {
        let all = ["none", "low", "high", "max"].map(String::from);
        let two = ["none", "on"].map(String::from);
        assert_eq!(level("high", &all), Some("high"));
        assert_eq!((level("high", &two), level("low", &two), level("none", &two)), (Some("on"), Some("on"), Some("none")));
        assert_eq!(level("on", &all), Some("max"));
        // a level saved as "max" with Basalt 0.10.0, which names the top one "xhigh", and back
        let new = ["none", "low", "high", "xhigh"].map(String::from);
        assert_eq!((level("max", &new), level("xhigh", &all)), (Some("xhigh"), Some("max")));
        assert_eq!(level("high", &[]), None);
        assert_eq!((level_name(Lang::En, "low"), level_name(Lang::En, "new one")), ("Low".into(), "new one".into()));
    }

    #[test]
    fn a_stopped_basalt_does_not_forget_the_context() {
        let mut w = Window::new(Phase::Running);
        let stopped = Server { phase: Phase::Stopped, context: None, ..w.view.server.clone() };
        assert!(w.view.follow(stopped.clone()));
        assert_eq!(w.view.server.context, Some(131_072));
        assert!(!w.view.follow(stopped), "nothing new to draw");
    }

    #[test]
    fn nothing_is_sent_without_basalt() {
        let mut w = Window::new(Phase::Stopped);
        w.write("hello");
        w.key(Key::Enter, Modifiers::NONE);
        assert!(w.view.running.is_none() && w.view.messages.is_empty());
        assert_eq!(w.view.input, "hello");
    }
}
