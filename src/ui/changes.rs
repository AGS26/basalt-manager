//! The changes of a file, between the folder and the chat, with the numbers of its lines.

use super::*;
use crate::folder::{self, Change, Line};

/// Room the window makes for it.
pub(super) const WIDTH: f32 = 480.0;
/// With less than this there is nothing to see.
pub(super) const LEAST: f32 = 240.0;
pub(super) const ROW: f32 = 19.0;
const AROUND: usize = 6;

pub(super) fn undo_button(ui: &mut Ui, change: &Change, lang: Lang) -> bool {
    let button = text_button(ui, t(lang, "folder_undo"), fg2());
    if change.supports_undo() { button.clicked() } else { button.on_hover_text(t(lang, "folder_retain_hint")).clicked() }
}

pub(super) fn kept(ui: &mut Ui, lang: Lang) {
    ui.add(egui::Label::new(RichText::new(t(lang, "folder_keep_new")).size(12.5).color(fg3())).selectable(false))
        .on_hover_text(t(lang, "folder_keep_new_hint"));
}

pub(super) fn added() -> Color32 {
    incognito_color()
}

/// (the orange of the app also in an incognito chat: there it would be the colour of what is new)
pub(super) fn removed() -> Color32 {
    orange()
}

/// "+2 −1", each one in its colour.
pub(super) fn amounts(new: usize, gone: usize, size: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let format = |color| egui::TextFormat::simple(FontId::proportional(size), color);
    job.append(&format!("+{new}"), 0.0, format(added()));
    job.append(&format!("−{gone}"), 6.0, format(removed()));
    job
}

/// Background and sign of a line of a difference. `row`: all its width, and all its rows. Returns the colour of its text.
pub(super) fn line(ui: &Ui, row: Rect, kind: char, sign_x: f32) -> Color32 {
    let color = match kind {
        '+' => added(),
        '-' => removed(),
        _ => return fg2(),
    };
    ui.painter().rect_filled(row, 0.0, if kind == '+' { new_line() } else { gone_line() });
    ui.painter().rect_filled(Rect::from_min_size(row.min, Vec2::new(3.0, row.height())), 0.0, color);
    let sign = if kind == '-' { '−' } else { kind };
    ui.painter().text(Pos2::new(sign_x, row.top() + ROW / 2.0), Align2::LEFT_CENTER, sign, FontId::monospace(12.0), color);
    fg()
}

/// The change that is being looked at.
pub(super) struct Shown {
    pub change: Arc<Change>,
    /// The whole file, and not only what is around what changed.
    whole: bool,
    lines: Lines,
    new: usize,
    gone: usize,
}

/// Lines with their numbers, of which only those that are seen are laid out.
pub(super) struct Lines {
    lines: Vec<Line>,
    /// Where each line begins, and the end of the last one, in a column this wide: a long one takes several rows.
    tops: Vec<f32>,
    fitted: f32,
}

/// The letters of the code, and the width that one takes in a line: the one of the font, to whole pixels.
pub(super) fn letters(ui: &Ui) -> (FontId, f32) {
    let font = FontId::monospace(12.5);
    let width = ui.painter().layout_no_wrap("0".repeat(100), font.clone(), fg()).size().x / 100.0;
    (font, width)
}

/// Room for the numbers of the lines, the largest of which is this one.
pub(super) fn gutter(last: usize, letter: f32) -> f32 {
    last.to_string().len().max(3) as f32 * letter + 20.0
}

/// How much lower a text has to be in a row: egui puts the letters at the top of a taller one.
fn down(ui: &Ui, font: &FontId) -> f32 {
    ((ROW - ui.fonts(|f| f.row_height(font))) / 2.0).round()
}

/// The background of what goes between the folder and the chat, and its head, with a cross. Returns the head, what it has from the
/// cross to the left, and whether the cross was clicked.
pub(super) fn paper(ui: &mut Ui, rect: Rect, id: &str, close: &str) -> (Rect, Ui, bool) {
    ui.painter().rect_filled(rect, 0.0, side());
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0f32, rule()));
    // the same head as the folder. The line under that of the chat is its context: there is none here
    let head = Rect::from_min_size(rect.min, Vec2::new(rect.width(), TITLE_H));
    if ui.interact(head, egui::Id::new((id, "drag")), Sense::click_and_drag()).drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    let head = Rect::from_min_max(head.min + Vec2::new(MARGIN, 0.0), head.max - Vec2::new(9.0, 0.0));
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(head).id_salt((id, "head")).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 10.0;
    let (cross, resp) = right.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    tree::cross(&right, cross.center(), if resp.hovered() { accent() } else { fg3() });
    let closed = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(close).clicked();
    (head, right, closed)
}

/// The name of the file in that head, no further than `end`. Returns where it ends.
pub(super) fn title(ui: &mut Ui, head: Rect, end: f32, path: &str) -> f32 {
    let mut name = egui::text::LayoutJob::simple_singleline(path.rsplit('/').next().unwrap_or(path).into(), semibold(13.5), fg());
    name.wrap = egui::text::TextWrapping::truncate_at_width((end - head.left()).max(20.0));
    let name = ui.painter().layout_job(name);
    let place = Rect::from_min_size(Pos2::new(head.left(), head.center().y - name.size().y / 2.0), name.size());
    ui.painter().galley(place.min, name, fg());
    ui.interact(place, egui::Id::new("changes-name"), Sense::hover()).on_hover_text(path);
    place.right()
}

/// Columns of its indentation, that the rows of a long line keep: no more than half of the room.
fn indent(text: &str, columns: usize) -> usize {
    text.chars().take_while(|c| *c == ' ').count().min(columns / 2)
}

/// A line of code in the rows it needs, without its indentation.
fn rows_of(ui: &Ui, text: &str, indent: usize, font: &FontId, color: Color32, width: f32) -> Arc<egui::Galley> {
    let format = egui::TextFormat { font_id: font.clone(), color, line_height: Some(ROW), valign: Align::Center, ..Default::default() };
    let mut job = egui::text::LayoutJob::single_section(text[indent..].to_string(), format);
    job.wrap.max_width = width;
    ui.painter().layout_job(job)
}

pub(super) enum Clicked {
    Close,
    Undo,
    /// The file as it is now, to change it, from this line on.
    Edit(usize),
    /// The change before it in the conversation, or the one after it.
    Move(isize),
}

impl Shown {
    pub fn new(change: Arc<Change>) -> Self {
        let mut s = Shown { change, whole: false, lines: Lines::new(vec![]), new: 0, gone: 0 };
        s.read();
        s
    }

    /// Another one in the same place.
    pub fn turn_to(&mut self, change: Arc<Change>) {
        (self.change, self.whole) = (change, false);
        self.read();
    }

    fn read(&mut self) {
        let lines;
        (lines, self.new, self.gone) = folder::difference(&self.change, (!self.whole).then_some(AROUND));
        self.lines = Lines::new(lines);
    }
}

impl Lines {
    pub fn new(mut lines: Vec<Line>) -> Self {
        lines.iter_mut().filter(|l| l.text.contains('\t')).for_each(|l| l.text = l.text.replace('\t', "    "));
        Lines { lines, tops: vec![], fitted: 0.0 }
    }

    /// A whole file, to read it.
    pub fn of(text: &str) -> Self {
        Self::new(text.lines().enumerate().map(|(i, l)| Line { kind: ' ', number: i + 1, text: l.into() }).collect())
    }

    /// Works out the rows of each line for that width, if it is another one.
    fn fit(&mut self, ui: &Ui, font: &FontId, letter: f32, width: f32) {
        if self.fitted == width {
            return;
        }
        self.fitted = width;
        let columns = (width / letter) as usize;
        let mut y = 0.0;
        self.tops.clear();
        for l in &self.lines {
            self.tops.push(y);
            // (most of them fit, and are not measured)
            let short = l.kind == '…' || (l.text.is_ascii() && l.text.len() <= columns);
            y += if short {
                ROW
            } else {
                let indent = indent(&l.text, columns);
                rows_of(ui, &l.text, indent, font, fg(), width - indent as f32 * letter).size().y.max(ROW)
            };
        }
        self.tops.push(y);
    }

    /// Returns whether the lines that are missing were asked for.
    pub fn show(&mut self, ui: &mut Ui, list: Rect, id: impl std::hash::Hash, lang: Lang) -> bool {
        let (font, letter) = letters(ui);
        let gutter = gutter(self.lines.iter().map(|l| l.number).max().unwrap_or(1), letter);
        let room = (list.width() - gutter - 16.0 - 12.0).max(60.0);
        self.fit(ui, &font, letter, room);
        let columns = (room / letter) as usize;
        let down = down(ui, &font);
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list).id_salt("changes").layout(Layout::top_down(Align::Min)));
        inner.visuals_mut().clip_rect_margin = 0.0; // not over the line that separates it from the chat
        let mut all = false;
        egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show_viewport(&mut inner, |ui, seen| {
            let height = self.tops.last().copied().unwrap_or(0.0);
            let (whole, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
            let first = self.tops.partition_point(|y| *y <= seen.top()).saturating_sub(1);
            for (i, l) in self.lines.iter().enumerate().skip(first) {
                if self.tops[i] > seen.bottom() {
                    break;
                }
                let place = Rect::from_min_max(Pos2::new(whole.left(), whole.top() + self.tops[i]), Pos2::new(whole.right(), whole.top() + self.tops[i + 1]));
                let row = Rect::from_min_size(place.min, Vec2::new(place.width(), ROW));
                if l.kind == '…' {
                    let resp = ui.interact(row, ui.id().with(("gap", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    ui.painter().rect_filled(row, 0.0, alpha(raised(), if resp.hovered() { 110 } else { 60 }));
                    let text = t(lang, if l.number == 1 { "diff_same_1" } else { "diff_same" }).replace("{n}", &l.number.to_string());
                    let color = if resp.hovered() { fg() } else { fg3() };
                    ui.painter().text(Pos2::new(row.left() + gutter, row.center().y), Align2::LEFT_CENTER, text, FontId::proportional(11.5), color);
                    all |= resp.on_hover_text(t(lang, "diff_whole")).clicked();
                    continue;
                }
                let color = line(ui, place, l.kind, row.left() + gutter);
                ui.painter().text(Pos2::new(row.left() + gutter - 10.0, row.center().y), Align2::RIGHT_CENTER, l.number, FontId::monospace(11.0), fg3());
                let indent = indent(&l.text, columns);
                let code = rows_of(ui, &l.text, indent, &font, color, room - indent as f32 * letter);
                ui.painter().galley(Pos2::new(row.left() + gutter + 16.0 + indent as f32 * letter, row.top() + down), code, color);
            }
        });
        all
    }
}

impl Shown {
    /// `at`: which one it is, and of how many. `undo`: whether it can be undone, or None if it already was. `edit`: whether the
    /// file can be opened.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, path: &str, at: (usize, usize), undo: Option<bool>, edit: bool, lang: Lang) -> Option<Clicked> {
        let (head, mut right, closed) = paper(ui, rect, "changes", t(lang, "diff_close"));
        let mut clicked = closed.then_some(Clicked::Close);
        match undo {
            Some(true) => {
                if undo_button(&mut right, &self.change, lang) {
                    clicked = Some(Clicked::Undo);
                }
            }
            Some(false) if !self.change.supports_undo() => kept(&mut right, lang),
            Some(false) => {}
            None => {
                right.add(egui::Label::new(RichText::new(t(lang, "folder_undone")).size(12.5).color(fg3())).selectable(false));
            }
        }
        if edit && text_button(&mut right, t(lang, "file_edit"), fg2()).on_hover_text(t(lang, "file_edit_hint")).clicked() {
            let first = self.lines.lines.iter().find(|l| matches!(l.kind, '+' | '-')).map_or(1, |l| l.number);
            clicked = Some(Clicked::Edit(first));
        }
        if at.1 > 1 {
            right.spacing_mut().item_spacing.x = 4.0;
            for (by, open) in [(1, at.0 < at.1), (-1, at.0 > 1)] {
                let (place, resp) = right.allocate_exact_size(Vec2::new(18.0, 24.0), if open { Sense::click() } else { Sense::hover() });
                let color = match (open, resp.hovered()) {
                    (false, _) => alpha(fg3(), 110),
                    (_, true) => accent(),
                    _ => fg2(),
                };
                let x = by as f32 * 2.5;
                let points = [(-x, -5.0), (x, 0.0), (-x, 5.0)].map(|(x, y)| place.center() + Vec2::new(x, y));
                right.painter().add(egui::Shape::line(points.to_vec(), Stroke::new(1.5f32, color)));
                let resp = if open { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
                if resp.on_hover_text(t(lang, if by > 0 { "diff_next" } else { "diff_before" })).clicked() {
                    clicked = Some(Clicked::Move(by));
                }
                if by > 0 {
                    right.add(egui::Label::new(RichText::new(format!("{}/{}", at.0, at.1)).size(12.0).color(fg3())).selectable(false));
                }
            }
        }
        let amounts = ui.painter().layout_job(amounts(self.new, self.gone, 12.5));
        let end = title(ui, head, right.min_rect().left() - 14.0 - amounts.size().x - 10.0, path);
        ui.painter().galley(Pos2::new(end + 10.0, head.center().y - amounts.size().y / 2.0), amounts, fg3());

        let list = Rect::from_min_max(Pos2::new(rect.left() + 1.0, head.bottom() + 4.0), rect.max - Vec2::new(2.0, 2.0));
        // (each one begins at its top)
        let all = self.lines.show(ui, list, ("changes", Arc::as_ptr(&self.change) as usize), lang);
        if all {
            self.whole = true;
            self.read();
            ui.ctx().request_repaint();
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_take_the_rows_they_need() {
        let long = format!("        let x = {};\n", "some_name + ".repeat(20));
        let change = Arc::new(Change { before: Some("a\n".into()), after: format!("a\n{long}b\n") });
        let mut shown = Shown::new(change).lines;
        let ctx = egui::Context::default();
        load_fonts(&ctx, 0);
        let mut heights = vec![];
        for width in [300.0, 600.0, 4000.0] {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (font, letter) = letters(ui);
                    shown.fit(ui, &font, letter, width);
                    let indent = indent(&shown.lines[1].text, (width / letter) as usize);
                    let code = rows_of(ui, &shown.lines[1].text, indent, &font, fg(), width - indent as f32 * letter);
                    assert!(code.size().x + indent as f32 * letter <= width, "nothing is out of sight");
                });
            });
            assert_eq!((shown.tops[0], shown.tops[1]), (0.0, ROW));
            heights.push(shown.tops[2] - shown.tops[1]);
        }
        assert!(heights[0] > heights[1] && heights[1] > heights[2], "{heights:?}");
        assert_eq!(heights[2], ROW);
        assert_eq!(indent(&" ".repeat(90), 40), 20, "there is always room for the code");
    }

    /// Those that only just fit, or do not, have the rows that they are drawn with.
    #[test]
    fn lines_as_long_as_the_room() {
        let text: String = (20..80).map(|n| format!("  {}\n", "word, ".repeat(n)[..n].trim_end())).collect();
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut lines = Lines::of(&text);
            let ctx = egui::Context::default();
            load_fonts(&ctx, 0);
            ctx.set_pixels_per_point(scale);
            let draw = |ui: &mut Ui| {
                let (font, letter) = letters(ui);
                lines.fit(ui, &font, letter, 408.0);
                for (i, l) in lines.lines.iter().enumerate() {
                    let drawn = rows_of(ui, &l.text, 2, &font, fg(), 408.0 - 2.0 * letter).size().y;
                    // (the height of a row is also to whole pixels)
                    assert!((lines.tops[i + 1] - lines.tops[i] - drawn).abs() < 1.0, "{scale}: {}", l.text.len());
                }
            };
            let mut draw = Some(draw);
            for _ in 0..2 {
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| if ctx.pixels_per_point() == scale { if let Some(mut d) = draw.take() { d(ui) } });
                });
            }
            assert!(draw.is_none());
        }
    }
}
