//! The first time that Basalt is going to start with a model: a test before, starting without it, or neither. Every way of starting
//! it comes through here (`start`, `change_model`, `use_from_chat`), and nothing is stopped nor changed until there is an answer.
//! Part of app.rs (it uses its state).

use super::*;

/// What was going to start.
#[derive(Clone)]
pub(super) enum First {
    /// The model that is already chosen.
    Chosen,
    /// Another one, in place of the one that is running.
    Another(String),
    /// The one chosen in the chat, with its context.
    Chat(String, u64),
}

impl BasaltApp {
    /// Starts Basalt with the model there is, or asks first.
    pub(super) fn start(&mut self, snap: &Snapshot) {
        let path = self.cfg.model.clone();
        // (with something missing it will not start: what it is has to be said)
        if snap.problems.is_empty() && self.asks_first(&path) {
            self.ask_first(First::Chosen);
        } else {
            self.ctrl.send(Cmd::Start);
        }
    }

    /// Basalt has never started with that model here, and a test would have something to compare.
    pub(super) fn asks_first(&self, path: &str) -> bool {
        self.cfg.is_new(path) && {
            let mut cfg = self.cfg.clone();
            if path.trim() != cfg.model.trim() {
                cfg.use_model(path);
            }
            crate::autotest::combos(&cfg).len() > 1
        }
    }

    pub(super) fn ask_first(&mut self, first: First) {
        self.first = Some(first);
        // it may have been asked for in the tray, in the chat or in the window of the models
        if let Some(h) = self.hwnd {
            platform::show_window(h);
        }
        self.ctx.request_repaint();
    }

    pub(super) fn first_window(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let Some(first) = self.first.clone() else { return };
        let up = matches!(snap.phase, Phase::Running | Phase::Idle);
        // something else started, or stopped, it meanwhile
        if snap.phase.active() && (!up || matches!(first, First::Chosen)) {
            self.first = None;
            return;
        }
        let path = match &first {
            First::Chosen => &self.cfg.model,
            First::Another(path) | First::Chat(path, _) => path,
        };
        let name = config::file_name(path).trim_end_matches(".basalt").to_string();
        let lang = self.lang;
        let gb = |x: f64| models::decimal(lang, x);
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::new("first-start")).frame(card(false).inner_margin(20.0)).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 2.0 * (BETWEEN + 20.0)).min(380.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            let text = |ui: &mut egui::Ui, text: &str, color: Color32| ui.add(egui::Label::new(RichText::new(text).size(13.0).color(color)).wrap());
            ui.add(egui::Label::new(RichText::new(self.t("first_title").replace("{}", &name)).font(semibold(16.0)).color(fg())).wrap());
            ui.add_space(8.0);
            text(ui, self.t("first_text"), fg2());
            ui.add_space(10.0);
            text(ui, self.t("first_close_apps"), fg());
            if let Some((total, free)) = crate::controller::ram_gib() {
                ui.add_space(4.0);
                // (it goes up as they are closed)
                text(ui, &self.t("first_ram").replace("{free}", &gb(free)).replace("{total}", &gb(total)), orange());
                ctx.request_repaint_after(Duration::from_secs(1));
            }
            if up {
                ui.add_space(10.0);
                text(ui, self.t("first_restart"), fg2());
            }
            ui.add_space(16.0);
            if big_button(ui, self.t("first_test"), true, true).clicked() {
                answer = Some(true);
            }
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.columns(2, |c| {
                if big_button(&mut c[0], self.t("cancel"), false, true).clicked() {
                    self.first = None;
                }
                if big_button(&mut c[1], self.t("first_start"), false, true).clicked() {
                    answer = Some(false);
                }
            });
        });
        if modal.should_close() {
            self.first = None;
        }
        if let Some(test) = answer {
            self.first = None;
            self.go_first(first, test, snap);
        }
    }

    pub(super) fn go_first(&mut self, first: First, test: bool, snap: &Snapshot) {
        if matches!(snap.phase, Phase::Running | Phase::Idle) {
            return self.stop_then(Change::First(first, test), snap);
        }
        self.first_change(first, test, snap);
    }

    /// With Basalt stopped: the model, the context, and the test or the start.
    pub(super) fn first_change(&mut self, first: First, test: bool, snap: &Snapshot) {
        if let First::Another(path) | First::Chat(path, _) = &first {
            if path.trim() != self.cfg.model.trim() {
                let pack = crate::memory::read_pack(std::path::Path::new(path));
                self.switch_model(path, pack.as_ref(), snap);
            }
        }
        if let First::Chat(_, context) = first {
            self.cfg.choose_context(context);
            self.save();
        }
        self.then_start = test;
        if test {
            self.ctrl.send(Cmd::Test); // (cancelled or without results, it is asked again)
        } else {
            self.cfg.started.insert(config::file_name(&self.cfg.model).to_string());
            self.save();
            self.ctrl.send(Cmd::Start);
        }
    }
}
