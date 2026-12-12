//! Window with the results of the performance test: a bar and the figures of each combination, why one is recommended,
//! what would change in the settings, and the choice between applying it or not. Part of app.rs (it uses its state).

use super::*;
use crate::config::{AutoRec, LaunchOption, TestRow};
use std::collections::BTreeMap;

const WIDTH: f32 = 700.0;
const MARGIN: f32 = 20.0;
const ROW_H: f32 = 30.0;
/// Right edges of the figures, from the right: load time, prose, code, mean.
const COLUMNS: [f32; 4] = [8.0, 74.0, 139.0, 209.0];
const BAR_COLOR: Color32 = Color32::from_rgb(0x5d, 0x7a, 0x96);

/// Row of the recommendation: the last one whose values are all in it (the second phase comes last, with more values).
fn recommended(rec: &AutoRec) -> Option<usize> {
    rec.results.iter().rposition(|r| r.tok_s.is_some() && r.values.iter().all(|(k, v)| rec.values.get(k) == Some(v)))
}

fn fastest(rows: &[TestRow]) -> f64 {
    rows.iter().filter_map(|r| r.tok_s).fold(0.0, f64::max)
}

/// Are these two values the same for Basalt? (empty = its default)
fn same(o: &LaunchOption, a: &str, b: &str) -> bool {
    let full = |v: &str| if v.trim().is_empty() { o.default_hint.clone() } else { v.trim().to_string() };
    full(a) == full(b)
}

impl BasaltApp {
    pub(super) fn open_results(&mut self) {
        self.results = Some(ResultsView { height: 420.0, position: None, frames: 0 });
    }

    /// Own window, beside the main one. Drawn while `self.results` is set.
    pub(super) fn results_window(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let Some(mut view) = self.results.take() else { return };
        let Some(rec) = self.cfg.auto.clone().filter(|r| !r.results.is_empty()) else { return };
        let title = t(self.lang, "results_title");
        let size = Vec2::new(WIDTH, view.height);
        if view.position.is_none() {
            let main = ctx.input(|i| i.viewport().outer_rect);
            view.position = main.map(|r| r.center() - Vec2::new(WIDTH, 440.0) / 2.0);
        }
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size(size)
            .with_resizable(false)
            .with_decorations(false);
        if let Some(p) = view.position {
            builder = builder.with_position(p);
        }
        if let Some((rgba, width, height)) = decode_png(ICON_32) {
            builder = builder.with_icon(std::sync::Arc::new(egui::IconData { rgba, width, height }));
        }
        let mut choice = None;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("test-results"), builder, |ctx, class| {
            if class == egui::ViewportClass::Embedded {
                // a system without several windows
                egui::Window::new(title).title_bar(false).resizable(false).show(ctx, |ui| {
                    ui.set_width(WIDTH - 2.0 * MARGIN);
                    choice = self.results_content(ui, &rec, snap);
                });
                return;
            }
            let frame = egui::Frame::default().fill(BG).inner_margin(MARGIN).stroke(Stroke::new(1.0f32, LINE));
            egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
                let drag = ui.interact(
                    egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(WIDTH, 56.0)),
                    egui::Id::new("results-drag"),
                    Sense::click_and_drag(),
                );
                if drag.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                choice = self.results_content(ui, &rec, snap);
                // the window is as tall as what it shows
                let height = ui.min_rect().height() + 2.0 * MARGIN + 2.0;
                if (height - view.height).abs() > 1.0 {
                    view.height = height;
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            });
            if ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
                choice = Some(false);
            }
        });
        #[cfg(windows)]
        if view.frames < 3 {
            view.frames += 1;
            platform::round_own_window(title);
        }
        match choice {
            None => self.results = Some(view),
            Some(apply) => {
                if apply {
                    let values = self.auto_values(snap).0;
                    self.apply_values(&values);
                }
                ctx.request_repaint();
            }
        }
    }

    /// `--results --snapshot`: the same content in the main window, as egui cannot capture a secondary one.
    pub(super) fn results_in_main(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let rec = self.cfg.auto.clone().unwrap_or_default();
        let frame = egui::Frame::default().fill(BG).inner_margin(MARGIN);
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| self.results_content(ui, &rec, snap));
    }

    /// Returns Some(true) to apply the recommendation and Some(false) to close without changes.
    fn results_content(&self, ui: &mut egui::Ui, rec: &AutoRec, snap: &Snapshot) -> Option<bool> {
        let lang = self.lang;
        let number = |x: f64, decimals: usize| {
            let s = format!("{x:.decimals$}");
            if lang == Lang::Es { s.replace('.', ",") } else { s }
        };
        ui.label(RichText::new(t(lang, "results_title")).font(semibold(18.0)).color(FG));
        let context = self.cfg.option("context").map(|o| self.value_label(o, &o.value)).unwrap_or_default();
        let model = snap.pack.as_ref().map(|p| p.name.trim_end_matches(".basalt").to_string());
        let about: Vec<String> =
            [model, Some(format!("{} {context}", t(lang, "results_context"))), Some(rec.at.clone())].into_iter().flatten().collect();
        ui.label(RichText::new(about.join("  ·  ")).size(12.0).color(FG3));
        ui.add_space(8.0);

        // table: combination, bar, and the figures on the right
        let small = egui::FontId::proportional(11.5);
        let mono = egui::FontId::monospace(12.5);
        let full = ui.available_width();
        let (head, _) = ui.allocate_exact_size(Vec2::new(full, 18.0), Sense::hover());
        for (key, from_right) in ["results_load", "results_prose", "results_code", "results_mean"].iter().zip(COLUMNS) {
            let at = egui::pos2(head.right() - from_right, head.center().y);
            ui.painter().text(at, egui::Align2::RIGHT_CENTER, t(lang, key), small.clone(), FG3);
        }
        let winner = recommended(rec);
        let top = fastest(&rec.results).max(1.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        // the bars start after the longest name
        let label_w = rec
            .results
            .iter()
            .map(|r| ui.painter().layout_no_wrap(self.combination(r), semibold(13.0), FG).size().x)
            .fold(120.0f32, f32::max)
            .min(300.0)
            + 24.0;
        for (i, row) in rec.results.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(full, ROW_H), Sense::hover());
            let p = ui.painter_at(r.expand(2.0));
            let best = winner == Some(i);
            if best {
                p.rect_filled(r.expand2(Vec2::new(2.0, 0.0)), 6.0, alpha(ACCENT, 22));
            }
            let y = r.center().y;
            let name = self.combination(row);
            let font = if best { semibold(13.0) } else { egui::FontId::proportional(13.0) };
            p.text(egui::pos2(r.left() + 8.0, y), egui::Align2::LEFT_CENTER, name, font, if best { FG } else { FG2 });
            let Some(speed) = row.tok_s else {
                let error = row.error.lines().next().unwrap_or("").chars().take(60).collect::<String>();
                let text = format!("{}: {error}", t(lang, "results_failed"));
                p.text(egui::pos2(r.left() + label_w, y), egui::Align2::LEFT_CENTER, text, small.clone(), ERROR);
                continue;
            };
            let (from, to) = (r.left() + label_w, r.right() - COLUMNS[3] - 62.0);
            let end = from + (to - from) * (speed / top) as f32;
            let bar = egui::Rect::from_min_max(egui::pos2(from, y - 6.0), egui::pos2(end, y + 6.0));
            let round = egui::CornerRadius { nw: 0, sw: 0, ne: 4, se: 4 };
            p.rect_filled(bar, round, if best { ACCENT } else { BAR_COLOR });
            let figures = [
                (row.load_s.map(|x| format!("{x:.0} s")), FG2),
                (row.speeds.get(1).map(|x| number(*x, 1)), FG2),
                (row.speeds.first().map(|x| number(*x, 1)), FG2),
                (Some(number(speed, 1)), FG),
            ];
            for ((text, col), from_right) in figures.into_iter().zip(COLUMNS) {
                let at = egui::pos2(r.right() - from_right, y);
                p.text(at, egui::Align2::RIGHT_CENTER, text.unwrap_or("—".into()), mono.clone(), col);
            }
        }
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.label(RichText::new(t(lang, "results_units")).size(11.5).color(FG3));
        if let Some(row) = winner.map(|i| &rec.results[i]) {
            ui.add_space(4.0);
            let is_fastest = row.tok_s.unwrap_or(0.0) >= top - 1e-9;
            let why = if is_fastest { "results_fastest" } else { "results_tie" };
            let margin = number(self.cfg.autotest.tie_percent, 0);
            let text = format!("{}: {}. {}", t(lang, "results_best"), self.combination(row), t(lang, why).replace("{}", &margin));
            ui.add(egui::Label::new(RichText::new(text).size(13.0).color(FG)).wrap());
        }

        // what applying it would change
        ui.add_space(10.0);
        section(ui, t(lang, "results_changes"));
        let changes = self.changes(&self.auto_values(snap).0);
        if changes.is_empty() {
            ui.label(RichText::new(t(lang, "results_no_changes")).size(12.5).color(FG2));
        }
        egui::Grid::new("results-changes").num_columns(4).spacing([14.0, 5.0]).show(ui, |ui| {
            for pair in changes.chunks(2) {
                for (name, old, new) in pair {
                    ui.label(RichText::new(name).size(12.5).color(FG2));
                    ui.horizontal(|ui| {
                        ui.set_min_width(170.0);
                        ui.label(RichText::new(format!("{old}  →")).size(12.5).color(FG3));
                        ui.label(RichText::new(new).size(12.5).color(FG));
                    });
                }
                ui.end_row();
            }
        });

        ui.add_space(12.0);
        let mut choice = None;
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.columns(2, |c| {
            if big_button(&mut c[0], t(lang, "results_close"), false, true).clicked() {
                choice = Some(false);
            }
            let can_apply = !changes.is_empty() && !snap.phase.active();
            if big_button(&mut c[1], t(lang, "results_apply"), true, can_apply).clicked() {
                choice = Some(true);
            }
        });
        choice
    }

    /// "DFlash 2 · int8"
    fn combination(&self, row: &TestRow) -> String {
        let vary = self.cfg.autotest.vary.iter().chain(&self.cfg.autotest.then).map(|v| &v.key);
        let mut keys: Vec<&String> = vary.filter(|k| row.values.contains_key(*k)).collect();
        keys.extend(row.values.keys().filter(|k| !keys.contains(k)).collect::<Vec<_>>());
        let label = |k: &String| {
            let v = &row.values[k];
            self.cfg.option(k).map_or(v.clone(), |o| {
                let value = self.value_label(o, v);
                // the two usual ones are understood without their name
                if matches!(k.as_str(), "drafter" | "kv") { value } else { format!("{} {value}", option_label(self.lang, o)) }
            })
        };
        keys.into_iter().map(label).collect::<Vec<_>>().join(" · ")
    }

    /// Options that would change: name, value now and value recommended.
    fn changes(&self, values: &BTreeMap<String, String>) -> Vec<(String, String, String)> {
        self.cfg
            .options
            .iter()
            .filter_map(|o| values.get(&o.key).map(|v| (o, v)))
            .filter(|(o, v)| !same(o, &o.value, v))
            .map(|(o, v)| (option_label(self.lang, o), self.value_label(o, &o.value), self.value_label(o, v)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(values: &[(&str, &str)], tok_s: Option<f64>) -> TestRow {
        let values = values.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        TestRow { values, tok_s, ..Default::default() }
    }

    #[test]
    fn finds_the_recommended_row() {
        let mut rec = AutoRec {
            values: BTreeMap::from([("kv".into(), "int8".into()), ("context".into(), "131072".into())]),
            results: vec![row(&[("kv", "int8")], Some(100.0)), row(&[("kv", "nvfp4")], Some(103.0))],
            ..Default::default()
        };
        assert_eq!(recommended(&rec), Some(0));
        assert_eq!(fastest(&rec.results), 103.0);
        // the second phase changed something on the winner, and it won
        rec.results.push(row(&[("kv", "int8"), ("ple_io", "ram")], Some(120.0)));
        rec.values.insert("ple_io".into(), "ram".into());
        assert_eq!(recommended(&rec), Some(2));
        // or it lost
        rec.values.insert("ple_io".into(), "direct".into());
        assert_eq!(recommended(&rec), Some(0));
    }

    #[test]
    fn default_and_empty_are_the_same_value() {
        let c = Config::default();
        let ple = c.option("ple_io").unwrap();
        assert!(same(ple, "", "direct") && !same(ple, "", "ram"));
        let vram = c.option("vram_reserve").unwrap();
        assert!(same(vram, "", "") && !same(vram, "512", ""));
    }
}
