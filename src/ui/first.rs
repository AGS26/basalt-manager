//! Offer a test for a new model or another Basalt release, before stopping or changing anything.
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
        if snap.phase.active() || snap.foreign() || self.quitting {
            return;
        }
        // (with something missing it will not start: what it is has to be said)
        if snap.problems.is_empty() && snap.offers_test(&self.cfg, &self.cfg.model) {
            self.ask_first(First::Chosen, snap);
        } else {
            self.ctrl.send(Cmd::Start);
        }
    }

    pub(super) fn ask_first(&mut self, first: First, snap: &Snapshot) {
        self.first = Some((first, snap.probed_release(&self.cfg)));
        // it may have been asked for in the tray, in the chat or in the window of the models
        if let Some(h) = self.hwnd {
            platform::show_window(h);
        }
        self.ctx.request_repaint();
    }

    pub(super) fn first_window(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let Some((first, release)) = self.first.clone() else { return };
        let up = matches!(snap.phase, Phase::Running | Phase::Idle);
        // something else started, or stopped, it meanwhile
        if release != snap.probed_release(&self.cfg) || snap.phase.active() && (!up || matches!(first, First::Chosen)) {
            self.first = None;
            return;
        }
        let path = match &first {
            First::Chosen => &self.cfg.model,
            First::Another(path) | First::Chat(path, _) => path,
        };
        let file = config::file_name(path);
        let name = file.trim_end_matches(".basalt");
        let repeat = release.as_deref().filter(|v| self.cfg.offer_retest(path, v));
        let (title, body) = match repeat {
            Some(v) => {
                let intro = match self.cfg.model_test(&file).and_then(|r| r.basalt_version.as_deref()) {
                    Some(old) => self.t("retest_last").replace("{version}", old),
                    None => self.t("retest_model").to_string(),
                };
                (self.t("retest_title").replace("{}", v), format!("{} {}", intro.replace("{model}", name), self.t("retest_text")))
            }
            None => (self.t("first_title").replace("{}", name), self.t("first_text").to_string()),
        };
        let lang = self.lang;
        let gb = |x: f64| models::decimal(lang, x);
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::new("first-start")).frame(card(false).inner_margin(20.0)).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 2.0 * (BETWEEN + 20.0)).min(380.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            let text = |ui: &mut egui::Ui, text: &str, color: Color32| ui.add(egui::Label::new(RichText::new(text).size(13.0).color(color)).wrap());
            ui.add(egui::Label::new(RichText::new(title).font(semibold(16.0)).color(fg())).wrap());
            ui.add_space(8.0);
            text(ui, &body, fg2());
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
            let name = config::file_name(&self.cfg.model);
            if let Some(release) = snap.probed_release(&self.cfg) {
                self.cfg.test_skips.entry(name.clone()).or_default().insert(release);
            }
            self.cfg.started.insert(name);
            self.save();
            self.ctrl.send(Cmd::Start);
        }
    }
}
