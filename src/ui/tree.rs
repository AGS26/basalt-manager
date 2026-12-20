//! The folder of a conversation: its tree beside the chat, and what the model did in it inside the replies.

use super::*;
use crate::folder::{self, Change, Folder, Line, Rules, Step};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const WIDTH: f32 = 236.0;
const ROW: f32 = 25.0;
/// The tree is read again after this, in case somebody else changes it.
const FRESH: Duration = Duration::from_secs(2);

struct Row {
    path: String,
    name: String,
    level: usize,
    dir: bool,
    ignored: bool,
}

/// What is open of the tree, and the rows that makes.
#[derive(Default)]
pub(super) struct Tree {
    open: BTreeSet<String>,
    rows: Vec<Row>,
    read: Option<Instant>,
}

/// What was clicked.
pub(super) enum Clicked {
    Close,
    Write(bool),
    /// To open it, or to name it in the message.
    File(String),
    Mention(String),
    UndoAll,
}

impl Tree {
    /// Something has changed in the folder.
    pub fn stale(&mut self) {
        self.read = None;
    }

    #[cfg(debug_assertions)]
    pub fn open_all<const N: usize>(&mut self, paths: [&str; N]) {
        self.open.extend(paths.map(String::from));
        self.stale();
    }

    fn refresh(&mut self, folder: &Folder) {
        if self.read.is_some_and(|t| t.elapsed() < FRESH) {
            return;
        }
        self.rows.clear();
        let rules = folder.rules();
        self.add(folder, &rules, "", 0);
        self.read = Some(Instant::now());
    }

    fn add(&mut self, folder: &Folder, rules: &Rules, dir: &str, level: usize) {
        const MOST: usize = 5000;
        for item in folder.items(dir, rules) {
            if self.rows.len() >= MOST {
                return;
            }
            let path = if dir.is_empty() { item.name.clone() } else { format!("{dir}/{}", item.name) };
            let open = item.dir && self.open.contains(&path);
            self.rows.push(Row { path: path.clone(), name: item.name, level, dir: item.dir, ignored: item.ignored });
            if open {
                self.add(folder, rules, &path, level + 1);
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect, folder: &Folder, marks: &BTreeMap<String, char>, open: Option<&str>, undoable: bool, retain: bool, lang: Lang) -> Option<Clicked> {
        self.refresh(folder);
        ui.ctx().request_repaint_after(FRESH);
        let ctx = ui.ctx().clone();
        let mut clicked = None;
        ui.painter().rect_filled(rect, 0.0, side());
        ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0f32, rule()));

        let head = Rect::from_min_size(rect.min, Vec2::new(rect.width(), TITLE_H));
        if ui.interact(head, egui::Id::new("chat-tree-drag"), Sense::click_and_drag()).drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let mut name = egui::text::LayoutJob::simple_singleline(folder.name(), semibold(13.5), fg());
        name.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 56.0);
        let name = ui.painter().layout_job(name);
        let at = Pos2::new(rect.left() + 16.0, head.center().y - name.size().y / 2.0);
        ui.interact(Rect::from_min_size(at, name.size()), egui::Id::new("chat-tree-name"), Sense::hover()).on_hover_text(folder.paths().join("\n"));
        ui.painter().galley(at, name, fg());
        let cross = Rect::from_center_size(Pos2::new(rect.right() - 20.0, head.center().y), Vec2::splat(24.0));
        let resp = ui.interact(cross, egui::Id::new("chat-tree-close"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        self::cross(ui, cross.center(), if resp.hovered() { accent() } else { fg3() });
        if resp.on_hover_text(t(lang, "folder_close")).clicked() {
            clicked = Some(Clicked::Close);
        }

        // what it may do
        let pill = Rect::from_min_size(Pos2::new(rect.left() + 12.0, head.bottom() + 6.0), Vec2::new(rect.width() - 24.0, 28.0));
        ui.painter().rect_filled(pill, 7.0, panel());
        let half = Vec2::new(pill.width() / 2.0, pill.height());
        for (write, key, hint) in [(false, "folder_read", "folder_read_hint"), (true, "folder_write", "folder_write_hint")] {
            let place = Rect::from_min_size(pill.min + Vec2::new(if write { half.x } else { 0.0 }, 0.0), half);
            let resp = ui.interact(place, egui::Id::new(("chat-tree-mode", write)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let on = folder.can_write() == write;
            if on {
                ui.painter().rect(place, 7.0, alpha(accent(), 40), Stroke::new(1.0f32, accent()), egui::StrokeKind::Inside);
            }
            let color = if on || resp.hovered() { fg() } else { fg2() };
            ui.painter().text(place.center(), Align2::CENTER_CENTER, t(lang, key), FontId::proportional(12.0), color);
            if resp.on_hover_text(t(lang, hint)).clicked() && !on {
                clicked = Some(Clicked::Write(write));
            }
        }

        let foot = rect.bottom() - 36.0;
        let list = Rect::from_min_max(Pos2::new(rect.left() + 6.0, pill.bottom() + 8.0), Pos2::new(rect.right() - 2.0, foot));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list).id_salt("chat-tree").layout(Layout::top_down(Align::Min)));
        inner.spacing_mut().item_spacing.y = 0.0;
        let mut toggled = None;
        egui::ScrollArea::vertical().id_salt("chat-tree").auto_shrink([false, false]).show_rows(&mut inner, ROW, self.rows.len(), |ui, rows| {
            for row in &self.rows[rows] {
                let (place, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width() - 4.0, ROW), Sense::click());
                let over = ui.rect_contains_pointer(place);
                if over || open == Some(row.path.as_str()) {
                    ui.painter().rect_filled(place, 5.0, if over { alpha(raised(), 140) } else { raised() });
                }
                let (x, y) = (place.left() + 10.0 + row.level as f32 * 14.0, place.center().y);
                // a folder shows that there is something new inside
                let inside = format!("{}/", row.path);
                let mark = match marks.get(&row.path) {
                    Some(m) => Some(*m),
                    None if row.dir => marks.range(inside.clone()..).take_while(|m| m.0.starts_with(&inside)).map(|m| *m.1).find(|m| *m != 'r'),
                    None => None,
                };
                let color = match mark {
                    _ if row.ignored => fg3(),
                    Some('N') if !row.dir => changes::added(),
                    Some('M' | 'N') => changes::removed(),
                    _ if row.dir => fg(),
                    _ => fg2(),
                };
                if row.dir {
                    triangle(ui, Pos2::new(x + 4.0, y), self.open.contains(&row.path), fg3());
                }
                let mut name = egui::text::LayoutJob::simple_singleline(row.name.clone(), FontId::proportional(13.0), color);
                name.wrap = egui::text::TextWrapping::truncate_at_width(place.right() - x - 37.0);
                let name = ui.painter().layout_job(name);
                ui.painter().galley(Pos2::new(x + 15.0, y - name.size().y / 2.0), name, color);
                let end = Pos2::new(place.right() - 12.0, y);
                match mark.filter(|_| !row.dir && !over) {
                    Some('r') => {
                        ui.painter().circle_filled(end, 2.5, fg3());
                    }
                    Some(m) => {
                        // the letter of the word in each language
                        let letter = t(lang, if m == 'N' { "folder_new_letter" } else { "folder_changed_letter" });
                        ui.painter().text(end, Align2::CENTER_CENTER, letter, semibold(11.5), color);
                    }
                    None => {}
                }
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                if row.dir {
                    if resp.clicked() {
                        toggled = Some(row.path.clone());
                    }
                    continue;
                }
                if over {
                    let plus = Rect::from_center_size(end, Vec2::new(24.0, ROW));
                    let resp = ui.interact(plus, ui.id().with(("mention", &row.path)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    let s = Stroke::new(1.5f32, if resp.hovered() { accent() } else { fg2() });
                    ui.painter().line_segment([end - Vec2::new(4.5, 0.0), end + Vec2::new(4.5, 0.0)], s);
                    ui.painter().line_segment([end - Vec2::new(0.0, 4.5), end + Vec2::new(0.0, 4.5)], s);
                    if resp.on_hover_text(t(lang, "folder_mention")).clicked() {
                        clicked = Some(Clicked::Mention(row.path.clone()));
                    }
                }
                if resp.on_hover_text(format!("{}\n{}", row.path, t(lang, "folder_open_file"))).clicked() {
                    clicked = Some(Clicked::File(row.path.clone()));
                }
            }
        });
        if let Some(path) = toggled {
            if !self.open.remove(&path) {
                self.open.insert(path);
            }
            self.stale();
            ctx.request_repaint();
        }

        let count = |m: char| marks.values().filter(|x| **x == m).count();
        let (read, changed, new) = (count('r'), count('M'), count('N'));
        // (what it read only matters while there is nothing else to say)
        let read = if changed + new > 0 { 0 } else { read };
        let parts = [(read, "folder_count_read"), (changed, "folder_count_changed"), (new, "folder_count_new")];
        let say = |(n, key): &(usize, &str)| if *n == 1 { t(lang, &format!("{key}_1")).to_string() } else { t(lang, key).replace("{n}", &n.to_string()) };
        let text: Vec<String> = parts.iter().filter(|p| p.0 > 0).map(say).collect();
        let mut line = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(Pos2::new(rect.left() + 16.0, foot + 4.0), rect.max - Vec2::new(14.0, 6.0))).layout(Layout::right_to_left(Align::Center)));
        if undoable {
            let edits_only = new > 0 && !retain && !crate::platform::CAN_UNDO_CREATION;
            let key = if edits_only { "folder_undo_edits" } else { "folder_undo_all" };
            let button = text_button(&mut line, t(lang, key), fg2());
            if button.clicked() {
                clicked = Some(Clicked::UndoAll);
            }
            if edits_only {
                button.on_hover_text(t(lang, "folder_keep_new_hint"));
            } else if retain && new > 0 {
                button.on_hover_text(t(lang, "folder_retain_hint"));
            }
        }
        line.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(text.join(" · ")).size(11.5).color(fg3())).selectable(false).truncate()));
        clicked
    }
}

pub(super) fn cross(ui: &Ui, c: Pos2, color: Color32) {
    let s = Stroke::new(1.2f32, color);
    ui.painter().line_segment([c - Vec2::splat(4.0), c + Vec2::splat(4.0)], s);
    ui.painter().line_segment([c + Vec2::new(-4.0, 4.0), c + Vec2::new(4.0, -4.0)], s);
}

pub(super) fn triangle(ui: &Ui, c: Pos2, open: bool, color: Color32) {
    let points = if open { [(-4.0, -2.0), (4.0, -2.0), (0.0, 3.0)] } else { [(-2.0, -4.0), (3.0, 0.0), (-2.0, 4.0)] };
    let points = points.iter().map(|(x, y)| c + Vec2::new(*x, *y)).collect();
    ui.painter().add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

/// "Reading precios.ts…"
pub(super) fn doing(lang: Lang, tool: &str, path: &str) -> String {
    let key = match tool {
        "read_file" => "folder_reading",
        "write_file" | "replace" => "folder_writing",
        _ => "folder_looking",
    };
    t(lang, key).replace("{file}", path.rsplit('/').next().unwrap_or(path)).replace(" …", "…")
}

/// What a message keeps to show its steps: what was opened or closed by hand, and the differences already worked out.
#[derive(Default)]
pub(super) struct Shown {
    toggled: BTreeSet<usize>,
    differences: BTreeMap<usize, (Vec<Line>, usize, usize)>,
}

#[cfg(debug_assertions)]
impl Shown {
    pub fn toggle(&mut self, step: usize) {
        self.toggled.insert(step);
    }
}

/// A change opens by itself with up to these lines changed, if with what is around them they are not many more.
const SHORT: (usize, usize) = (5, 14);
/// Lines of a difference in the reply: the rest are seen beside the chat.
const MOST: usize = 40;

fn is_short(changed: usize, lines: usize) -> bool {
    changed <= SHORT.0 && lines <= SHORT.1
}

pub(super) enum Used {
    Undo(usize),
    /// Its numbers: to see it beside the chat.
    See(usize),
}

/// What the model did, in order. `undo`: steps that can be undone; `beside`: the change that is being looked at.
pub(super) fn steps(ui: &mut Ui, steps: &[Step], shown: &mut Shown, undo: &BTreeSet<usize>, beside: Option<&Arc<Change>>, look: markdown::Look) -> Option<Used> {
    let (lang, width) = (look.lang, look.width);
    let mut wanted = None;
    let mut i = 0;
    while i < steps.len() {
        let s = &steps[i];
        if s.tool == "said" {
            ui.add_space(4.0);
            ui.add(egui::Label::new(written(&s.detail, FontId::proportional(look.size - 0.5), fg2(), width)).wrap());
            ui.add_space(4.0);
            i += 1;
            continue;
        }
        let Some(change) = &s.change else {
            // all that it looked at before doing something else
            let end = steps[i..].iter().position(|s| s.change.is_some() || s.tool == "said").map_or(steps.len(), |n| i + n);
            let group = &steps[i..end];
            let files: BTreeSet<&str> = group.iter().filter(|s| s.tool == "read_file" && !s.failed).map(|s| s.path.as_str()).collect();
            let text = match files.len() {
                0 => t(lang, "folder_looked").to_string(),
                1 => t(lang, "folder_read_one").replace("{file}", files.first().map_or("", |f| f.rsplit('/').next().unwrap_or(f))),
                n => t(lang, "folder_read_many").replace("{n}", &n.to_string()),
            };
            let open = shown.toggled.contains(&i);
            if head(ui, i, &text, open, width, |_| false).0 && !shown.toggled.remove(&i) {
                shown.toggled.insert(i);
            }
            if open {
                for s in group {
                    let line = about(s, lang);
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        let color = if s.failed { error_color() } else { fg3() };
                        ui.add(egui::Label::new(RichText::new(line).size(12.0).color(color)).truncate());
                    });
                }
                ui.add_space(4.0);
            }
            i = end;
            continue;
        };
        let (lines, new, gone) = shown.differences.entry(i).or_insert_with(|| {
            let (mut lines, new, gone) = folder::difference(change, Some(2));
            if lines.last().is_some_and(|l| l.kind == '…') {
                lines.pop();
            }
            if lines.first().is_some_and(|l| l.kind == '…') {
                lines.remove(0);
            }
            (lines, new, gone)
        });
        let open = (is_short(*new + *gone, lines.len()) && !s.undone) != shown.toggled.contains(&i);
        let file = s.path.rsplit('/').next().unwrap_or(&s.path);
        let text = t(lang, if change.before.is_none() { "folder_created" } else { "folder_changed" }).replace("{file}", file);
        let mut see = false;
        let (clicked, undone) = head(ui, i, &text, open, width, |ui| {
            let mut used = false;
            if let Some(folder::Undo::Review(place)) = &s.outcome {
                ui.label(RichText::new(t(lang, "folder_check")).size(12.5).color(error_color()))
                    .on_hover_text(t(lang, "folder_review").replace("{place}", place));
            } else if s.undone {
                let label = ui.add(egui::Label::new(RichText::new(t(lang, "folder_undone")).size(12.5).color(fg3())).selectable(false));
                if let Some(folder::Undo::Retained(place)) = &s.outcome {
                    label.on_hover_text(place);
                }
            } else if undo.contains(&i) {
                used = changes::undo_button(ui, change, lang);
            } else if !change.supports_undo() {
                changes::kept(ui, lang);
            }
            ui.add_space(6.0);
            let numbers = ui.painter().layout_job(changes::amounts(*new, *gone, 12.0));
            let (place, resp) = ui.allocate_exact_size(numbers.size() + Vec2::new(12.0, 6.0), Sense::click());
            if resp.hovered() || beside.is_some_and(|b| Arc::ptr_eq(b, change)) {
                ui.painter().rect_filled(place, 5.0, raised());
            }
            ui.painter().galley(place.min + Vec2::new(6.0, 3.0), numbers, fg3());
            see = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(t(lang, "diff_open")).clicked();
            used
        });
        if undone {
            wanted = Some(Used::Undo(i));
        } else if see {
            wanted = Some(Used::See(i));
        } else if clicked && !shown.toggled.remove(&i) {
            shown.toggled.insert(i);
        }
        if open && difference(ui, lines, width, lang) {
            wanted = Some(Used::See(i));
        }
        i += 1;
    }
    ui.add_space(8.0);
    wanted
}

/// A line that opens and closes what is under it, with something at its right. Returns whether each of them was used.
fn head(ui: &mut Ui, id: usize, text: &str, open: bool, width: f32, right: impl FnOnce(&mut Ui) -> bool) -> (bool, bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::hover());
    let mut end = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("step", id)).layout(Layout::right_to_left(Align::Center)));
    let used = right(&mut end);
    let place = Rect::from_min_max(rect.min, Pos2::new((end.min_rect().left() - 8.0).max(rect.left() + 40.0), rect.bottom()));
    let resp = ui.interact(place, ui.id().with(("step-head", id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    triangle(ui, Pos2::new(rect.left() + 5.0, rect.center().y), open, if resp.hovered() { fg() } else { fg3() });
    let color = if resp.hovered() { fg() } else { fg2() };
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), FontId::proportional(12.5), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(place.width() - 18.0);
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(Pos2::new(rect.left() + 18.0, rect.center().y - galley.size().y / 2.0), galley, color);
    (resp.clicked(), used)
}

fn about(s: &Step, lang: Lang) -> String {
    let path = if s.path.is_empty() { "/" } else { &s.path };
    let text = match s.tool.as_str() {
        "read_file" if s.detail.is_empty() => path.to_string(),
        "read_file" => format!("{path} · {}", s.detail),
        "search" => format!("{} «{}» · {path}", t(lang, "folder_searched"), s.detail),
        "list_files" => format!("{} {path}", t(lang, "folder_listed")),
        _ => path.to_string(),
    };
    if s.failed {
        format!("{text} · {}", t(lang, "folder_failed"))
    } else {
        text
    }
}

/// Returns whether the rest of it was asked for.
fn difference(ui: &mut Ui, lines: &[Line], width: f32, lang: Lang) -> bool {
    const H: f32 = 19.0;
    // (nobody goes to another place for a few more)
    let shown = if lines.len() <= MOST + 5 { lines.len() } else { MOST };
    let more = if shown < lines.len() { 28.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, shown as f32 * H + 16.0 + more), Sense::hover());
    ui.painter().rect_filled(rect, 7.0, code());
    for (i, Line { kind, text, .. }) in lines.iter().take(shown).enumerate() {
        let row = Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 8.0 + i as f32 * H), Vec2::new(width, H));
        if !ui.is_rect_visible(row) {
            continue;
        }
        if *kind == '…' {
            ui.painter().text(row.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, kind, FontId::monospace(12.0), fg3());
            continue;
        }
        let letters = changes::line(ui, row, *kind, row.left() + 10.0);
        let mut job = egui::text::LayoutJob::simple_singleline(text.replace('\t', "    "), FontId::monospace(12.0), letters);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width - 34.0);
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(Pos2::new(row.left() + 24.0, row.center().y - galley.size().y / 2.0), galley, letters);
        if text.len() > 40 {
            ui.interact(row, ui.id().with(("line", i, rect.top() as i32)), Sense::hover()).on_hover_text(RichText::new(text).monospace().size(12.0));
        }
    }
    let mut asked = false;
    if more > 0.0 {
        let row = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - more - 2.0), rect.max);
        let resp = ui.interact(row, ui.id().with(("more", rect.top() as i32)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let text = t(lang, "diff_more").replace("{n}", &(lines.len() - shown).to_string());
        let color = if resp.hovered() { accent() } else { fg2() };
        ui.painter().text(row.left_center() + Vec2::new(24.0, 0.0), Align2::LEFT_CENTER, text, FontId::proportional(12.0), color);
        asked = resp.clicked();
    }
    ui.add_space(4.0);
    asked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_short_changes_open() {
        assert!(is_short(2, 6) && is_short(5, 9));
        assert!(!is_short(6, 10), "many lines");
        assert!(!is_short(5, 29), "few, but all over the file");
    }
}
