//! Drawing the blocks of `crate::markdown`.

use super::*;
use crate::markdown::{Align as Column, Block, Doc, Kind, Spans};
use eframe::egui::text::LayoutJob;
use eframe::egui::{CornerRadius, FontId, Pos2, Rect, TextFormat, Ui, UiBuilder};

/// Between a block and the next.
const GAP: f32 = 8.0;

#[derive(Clone, Copy)]
pub(super) struct Look {
    pub size: f32,
    pub color: Color32,
    pub width: f32,
    pub lang: Lang,
}

/// Height of a line of text of that size.
fn line(size: f32) -> f32 {
    (size * 1.45).round()
}

fn job(spans: &Spans, size: f32, color: Color32, strong: bool, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (text, style) in spans {
        let font_id = match (style.code, style.bold || strong) {
            (true, _) => FontId::monospace(size - 1.0),
            (_, true) => semibold(size),
            _ => FontId::proportional(size),
        };
        let color = if style.link.is_some() { accent() } else { color };
        let strikethrough = if style.strike { Stroke::new(1.0f32, color) } else { Stroke::NONE };
        let mut format = TextFormat { font_id, color, italics: style.italic, strikethrough, ..Default::default() };
        if style.code {
            // (only as tall as its letters, or its background would touch the one of the next line)
            (format.background, format.valign) = (raised(), Align::Max);
        } else {
            (format.line_height, format.valign) = (Some(line(size)), Align::Center);
        }
        job.append(text, 0.0, format);
    }
    job.wrap.max_width = width;
    raise_marks(job)
}

/// The web page under a point of the text. What a model writes is not to be trusted: nothing else is opened.
fn link_at<'a>(galley: &egui::Galley, at: Vec2, spans: &Spans, links: &'a [String]) -> Option<&'a str> {
    if !galley.rows.iter().any(|r| r.rect.contains(at.to_pos2())) {
        return None; // after the end of a line
    }
    let index = galley.cursor_from_pos(at).ccursor.index;
    let mut end = 0;
    let span = spans.iter().find(|s| {
        end += s.0.chars().count();
        index < end
    })?;
    let url = links.get(span.1.link?)?;
    (url.starts_with("https://") || url.starts_with("http://")).then_some(url.as_str())
}

/// Text that can be selected, with links that open.
fn text(ui: &mut Ui, spans: &Spans, links: &[String], job: LayoutJob) -> Rect {
    let resp = ui.add(egui::Label::new(job.clone()).wrap());
    if !spans.iter().any(|s| s.1.link.is_some()) {
        return resp.rect;
    }
    let Some(pos) = resp.hover_pos() else { return resp.rect };
    let galley = ui.fonts(|f| f.layout_job(job));
    if let Some(url) = link_at(&galley, pos - resp.rect.min, spans, links) {
        if resp.clicked() {
            platform::open(url);
        }
        resp.clone().on_hover_cursor(CursorIcon::PointingHand).on_hover_text_at_pointer(url);
    }
    resp.rect
}

fn table(ui: &mut Ui, align: &[Column], rows: &[Vec<Spans>], links: &[String], look: Look) {
    const PAD: Vec2 = Vec2::new(8.0, 4.5);
    let width = look.width;
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    // smaller letters if not even the longest words fit
    let mut size = look.size - 1.0;
    let widths = loop {
        let mut needs = vec![(0f32, 0f32); columns];
        for (i, row) in rows.iter().enumerate() {
            for (need, cell) in needs.iter_mut().zip(row) {
                let measure = |spans: &Spans| ui.fonts(|f| f.layout_job(job(spans, size, look.color, i == 0, f32::INFINITY))).size().x.ceil() + 2.0 * PAD.x + 1.0;
                let words = cell.iter().flat_map(|(text, style)| text.split_whitespace().map(|w| vec![(w.to_string(), *style)]));
                // (the longest by letters; measuring them all would take too long)
                let word = words.max_by_key(|w| w[0].0.chars().count());
                *need = (need.0.max(word.map_or(0.0, |w| measure(&w))), need.1.max(measure(cell)));
            }
        }
        if needs.iter().map(|n| n.0).sum::<f32>() <= width {
            break fit(&needs, width);
        }
        size -= 1.0;
        if size < look.size - 3.0 {
            records(ui, rows, links, look);
            return;
        }
    };
    let start = ui.cursor().min;
    let mut y = start.y;
    for (i, row) in rows.iter().enumerate() {
        let color = if i == 0 { fg2() } else { look.color };
        let cells: Vec<(LayoutJob, Vec2)> = row
            .iter()
            .zip(&widths)
            .map(|(cell, w)| {
                let job = job(cell, size, color, i == 0, w - 2.0 * PAD.x);
                let size = ui.fonts(|f| f.layout_job(job.clone())).size();
                (job, size)
            })
            .collect();
        let height = cells.iter().map(|c| c.1.y).fold(line(size), f32::max) + 2.0 * PAD.y;
        let mut x = start.x;
        for (c, (job, cell)) in cells.into_iter().enumerate() {
            let free = widths[c] - 2.0 * PAD.x - cell.x;
            let dx = match align.get(c) {
                Some(Column::Right) => free,
                Some(Column::Center) => free / 2.0,
                _ => 0.0,
            };
            // a lone piece of code is less tall than a line, and goes at its bottom as among other text
            let dy = (line(size) - cell.y).max(0.0);
            let place = Rect::from_min_size(Pos2::new(x + PAD.x + dx, y + PAD.y + dy), cell + Vec2::new(1.0, 0.0));
            let mut inside = ui.new_child(UiBuilder::new().max_rect(place).id_salt((i, c)).layout(Layout::top_down(Align::Min)));
            text(&mut inside, &row[c], links, job);
            x += widths[c];
        }
        y += height;
        if i + 1 < rows.len() {
            let color = if i == 0 { alpha(accent(), 120) } else { rule() };
            ui.painter().hline(start.x..=start.x + width, y, Stroke::new(1.0f32, color));
        }
    }
    ui.allocate_space(Vec2::new(width, y - start.y));
}

/// A table too wide for the window: each row is a paragraph with a line for each column.
fn records(ui: &mut Ui, rows: &[Vec<Spans>], links: &[String], look: Look) {
    let Some((header, rows)) = rows.split_first() else { return };
    let size = look.size - 1.0;
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            ui.add_space(7.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(look.width, 1.0), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, rule());
            ui.add_space(7.0);
        }
        for (c, cell) in row.iter().enumerate().filter(|(_, cell)| !cell.is_empty()) {
            if c == 0 {
                text(ui, cell, links, job(cell, size, look.color, true, look.width));
                continue;
            }
            let name: String = header.get(c).into_iter().flatten().map(|s| s.0.as_str()).collect();
            let mut spans = vec![(format!("{name}: "), Default::default())];
            spans.extend(cell.iter().cloned());
            let mut job = job(&spans, size, look.color, false, look.width);
            if let Some(name) = job.sections.first_mut() {
                name.format.color = fg2();
            }
            text(ui, &spans, links, job);
        }
    }
    ui.add_space(4.0);
}

/// Widths for the columns that add up to `width`. Of each one, what its longest word needs and what it would take in a
/// single line. The words fit.
fn fit(needs: &[(f32, f32)], width: f32) -> Vec<f32> {
    let least: f32 = needs.iter().map(|n| n.0).sum();
    let most: f32 = needs.iter().map(|n| n.1).sum();
    if most <= width {
        let extra = (width - most) / needs.len() as f32;
        needs.iter().map(|n| n.1 + extra).collect()
    } else {
        let share = ((width - least) / (most - least)).max(0.0);
        needs.iter().map(|n| n.0 + (n.1 - n.0) * share).collect()
    }
}

fn block(ui: &mut Ui, b: &Block, links: &[String], top: bool, look: Look) {
    let gap = if top { 0.0 } else { GAP };
    let Look { size, color, width, lang } = look;
    match &b.kind {
        Kind::Text { spans, indent, marker, quote } => {
            ui.add_space(if *indent > 0 && !top { 4.0 } else { gap });
            let left = *indent as f32 * 20.0 + if *quote { 14.0 } else { 0.0 };
            let color = if *quote { fg2() } else { color };
            let rect = ui
                .horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(left);
                    text(ui, spans, links, job(spans, size, color, false, width - left))
                })
                .inner;
            let end = Pos2::new(rect.left() - 5.0, rect.top() + line(size) / 2.0);
            if marker == "☐" || marker == "☑" {
                let square = Rect::from_center_size(end - Vec2::new(5.0, 0.0), Vec2::splat(11.0));
                ui.painter().rect_stroke(square, 2.0, Stroke::new(1.2f32, if marker == "☑" { accent() } else { fg3() }), egui::StrokeKind::Inside);
                if marker == "☑" {
                    let c = square.center();
                    let tick = [c + Vec2::new(-2.8, 0.2), c + Vec2::new(-0.8, 2.3), c + Vec2::new(3.0, -2.3)];
                    ui.painter().add(egui::Shape::line(tick.to_vec(), Stroke::new(1.5f32, accent())));
                }
            } else if !marker.is_empty() {
                ui.painter().text(end, egui::Align2::RIGHT_CENTER, marker, FontId::proportional(size), accent());
            }
            if *quote {
                let bar = Rect::from_min_size(Pos2::new(rect.left() - left, rect.top()), Vec2::new(3.0, rect.height()));
                ui.painter().rect_filled(bar, 1.5, rule());
            }
        }
        Kind::Heading(level, spans) => {
            ui.add_space(if top { 0.0 } else { 14.0 });
            let larger = [5.0, 3.0, 1.5, 0.5][level.saturating_sub(1).min(3)];
            text(ui, spans, links, job(spans, size + larger, color, true, width));
        }
        Kind::Rule => {
            ui.add_space(12.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, rule());
            ui.add_space(4.0);
        }
        Kind::Code { language, text, first, last, .. } => {
            if *first {
                ui.add_space(gap);
            }
            let back = ui.painter().add(egui::Shape::Noop);
            let inside = |ui: &mut Ui| {
                ui.set_width(width);
                if *first {
                    ui.horizontal(|ui| {
                        ui.set_height(CODE_HEAD);
                        ui.add_space(12.0);
                        let name = if language.is_empty() { t(lang, "chat_code") } else { language };
                        ui.add(egui::Label::new(RichText::new(name).size(11.5).color(fg3())).selectable(false));
                    });
                }
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(12.0);
                    let format = TextFormat { font_id: FontId::monospace(size - 1.5), color, line_height: Some(line(size - 1.5)), ..Default::default() };
                    let mut job = LayoutJob::single_section(text.clone(), format);
                    job.wrap.max_width = width - 24.0;
                    ui.add(egui::Label::new(job).wrap());
                });
                if *last {
                    ui.add_space(10.0);
                }
            };
            let rect = ui.vertical(inside).response.rect;
            let (n, s) = (if *first { 7 } else { 0 }, if *last { 7 } else { 0 });
            ui.painter().set(back, egui::Shape::rect_filled(rect, CornerRadius { nw: n, ne: n, sw: s, se: s }, code()));
        }
        Kind::Table { align, rows } => {
            ui.add_space(gap + 2.0);
            table(ui, align, rows, links, look);
        }
    }
}

const CODE_HEAD: f32 = 28.0;

/// The button of a piece of code that takes from `top` to `bottom`: at its corner or, if that is out of sight, at the top of
/// what can be seen of it.
fn copy_button(ui: &mut Ui, code: &str, whole: usize, right: f32, top: f32, bottom: f32, lang: Lang) {
    let seen = ui.clip_rect();
    if bottom < seen.top() || top > seen.bottom() {
        return;
    }
    let y = copy_button_at(top, bottom, seen.top());
    let id = ui.id().with(("copy-code", whole));
    let now = ui.input(|i| i.time);
    let copied = ui.data(|d| d.get_temp::<f64>(id)).is_some_and(|at| now - at < 1.5);
    let font = FontId::proportional(12.0);
    let text = t(lang, if copied { "copied" } else { "copy" });
    let width = ui.painter().layout_no_wrap(text.into(), font.clone(), fg()).size().x;
    let rect = Rect::from_min_size(Pos2::new(right - 6.0 - width - 14.0, y + 3.0), Vec2::new(width + 14.0, CODE_HEAD - 6.0));
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    if y > top {
        // over the code: it needs a background of its own
        ui.painter().rect(rect, 5.0, panel(), Stroke::new(1.0f32, rule()), egui::StrokeKind::Inside);
    }
    let color = match (copied, resp.hovered()) {
        (true, _) => fg(),
        (_, true) => accent(),
        _ if y > top => fg2(),
        _ => fg3(),
    };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, font, color);
    if resp.clicked() {
        super::copy(ui.ctx(), code);
        ui.data_mut(|d| d.insert_temp(id, now));
    }
    if copied {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
    }
}

fn copy_button_at(top: f32, bottom: f32, seen_from: f32) -> f32 {
    (seen_from + 4.0).clamp(top, (bottom - CODE_HEAD).max(top))
}

/// Draws it; of what cannot be seen, only its height counts. `growing`: there is more to come.
pub(super) fn show(ui: &mut Ui, doc: &mut Doc, growing: bool, look: Look) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let Doc { blocks, codes, links, .. } = doc;
    let last = blocks.len().saturating_sub(1);
    let right = ui.cursor().left() + look.width;
    let mut code_top = 0.0;
    for (i, b) in blocks.iter_mut().enumerate() {
        if matches!(b.kind, Kind::Code { first: true, .. }) {
            code_top = ui.cursor().top() + if i == 0 { 0.0 } else { GAP };
        }
        let end_of_code = match b.kind {
            Kind::Code { last: true, whole, .. } => codes.get(whole).map(|code| (whole, code.as_str())),
            _ => None,
        };
        // the header of a table, until the line under it arrives, is a paragraph full of bars
        let table = matches!(&b.kind, Kind::Text { spans, .. } if spans.first().is_some_and(|s| s.0.starts_with('|')));
        if growing && i == last && table {
            continue;
        }
        let place = Rect::from_min_size(ui.cursor().min, Vec2::new(look.width, b.height));
        if b.height > 0.0 && !ui.is_rect_visible(place) {
            ui.allocate_space(place.size());
        } else {
            let draw = |ui: &mut Ui| {
                ui.set_width(look.width);
                block(ui, b, links, i == 0, look);
            };
            b.height = ui.push_id(i, |ui| ui.vertical(draw).response.rect.height()).inner;
        }
        if let Some((whole, code)) = end_of_code {
            copy_button(ui, code, whole, right, code_top, ui.cursor().top(), look.lang);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_share_the_width() {
        assert_eq!(fit(&[(50.0, 100.0), (20.0, 100.0)], 300.0), [150.0, 150.0]);
        // no word is cut while they all fit, and the longer texts get more
        assert_eq!(fit(&[(50.0, 50.0), (100.0, 400.0), (50.0, 200.0)], 350.0), [50.0, 200.0, 100.0]);
    }

    #[test]
    fn only_web_pages_are_links() {
        let ctx = egui::Context::default();
        load_fonts(&ctx, 0);
        let _ = ctx.run(Default::default(), |_| {});
        let at = |markdown: &str, x: f32| {
            let mut doc = Doc::default();
            doc.follow(markdown);
            let Kind::Text { spans, .. } = &doc.blocks[0].kind else { panic!() };
            let galley = ctx.fonts(|f| f.layout_job(job(spans, 14.0, fg(), false, 1000.0)));
            link_at(&galley, Vec2::new(galley.size().x * x, 8.0), spans, &doc.links).map(String::from)
        };
        let page = "aaaa aaaa [bbbb bbbb](https://example.com/ñ) cccc cccc";
        assert_eq!(at(page, 0.1), None);
        assert_eq!(at(page, 0.5).as_deref(), Some("https://example.com/ñ"));
        assert_eq!((at(page, 0.9), at(page, 1.5)), (None, None));
        assert_eq!(at("[bbbb](file:///C:/Windows/System32/calc.exe)", 0.5), None);
        assert_eq!(at("[bbbb](calc.exe)", 0.5), None);
    }

    /// Draws a reply in a window without a screen. Returns how much of it was laid out and its whole height.
    fn drawn(ctx: &egui::Context, doc: &mut Doc, events: Vec<egui::Event>) -> (egui::FullOutput, f32) {
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(440.0, 600.0)));
        let mut height = 0.0;
        let out = ctx.run(egui::RawInput { screen_rect, events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    show(ui, doc, false, Look { size: 14.0, color: fg(), width: 400.0, lang: Lang::En });
                    height = ui.min_rect().height();
                });
            });
        });
        (out, height)
    }

    #[test]
    fn the_copy_button_follows_the_code() {
        assert_eq!(copy_button_at(100.0, 900.0, 40.0), 100.0, "at its corner while it can be seen");
        assert_eq!(copy_button_at(-300.0, 900.0, 40.0), 44.0, "then at the top of the window");
        assert_eq!(copy_button_at(-900.0, 50.0, 40.0), 22.0, "and it goes away with the end of the code");
        assert_eq!(copy_button_at(-5.0, 15.0, 40.0), -5.0, "never above it");
    }

    #[test]
    fn only_what_is_seen_is_laid_out() {
        let ctx = egui::Context::default();
        load_fonts(&ctx, 0);
        let mut doc = Doc::default();
        doc.follow(&"Some words in **a paragraph**.\n\n```sh\nls -l\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n".repeat(200));
        let letters = |o: &egui::FullOutput| o.shapes.iter().filter(|s| matches!(s.shape, egui::Shape::Text(_))).count();
        drawn(&ctx, &mut doc, vec![]);
        let (out, height) = drawn(&ctx, &mut doc, vec![]);
        assert!(doc.blocks.iter().all(|b| b.height > 0.0));
        assert!(height > 10_000.0);
        assert!(letters(&out) < 80, "{} texts", letters(&out));
        // the heights kept are the real ones
        let kept: Vec<f32> = doc.blocks.iter().map(|b| b.height).collect();
        doc.blocks.iter_mut().for_each(|b| b.height = 0.0);
        drawn(&ctx, &mut doc, vec![]);
        assert_eq!(kept, doc.blocks.iter().map(|b| b.height).collect::<Vec<_>>());
    }
}
