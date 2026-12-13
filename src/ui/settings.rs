//! The settings view (footer gear): its tabs. Part of app.rs (it uses its state).

use super::*;

/// Paths being typed, until they are saved.
pub(super) struct EditPaths {
    basalt_dir: String,
    model: String,
    dll_dirs: String,
    log_dir: String,
}

/// Column of a settings tab that sets the height of the titles.
enum Guide {
    Left,
    Right,
}

/// Tab: text with an orange underline when active.
fn tab_button(ui: &mut egui::Ui, text: &str, active: bool) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), semibold(13.5), FG);
    let size = Vec2::new(galley.size().x + 20.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let col = if active {
        FG
    } else if resp.hovered() {
        FG2
    } else {
        FG3
    };
    if resp.hovered() && !active {
        ui.painter().rect_filled(rect, 6.0, alpha(RAISED, 90));
    }
    ui.painter().text(
        rect.center() - Vec2::new(0.0, 2.0),
        egui::Align2::CENTER_CENTER,
        text,
        semibold(13.5),
        col,
    );
    if active {
        let y = rect.bottom() - 2.0;
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + 8.0, y),
                egui::pos2(rect.right() - 8.0, y),
            ],
            Stroke::new(2.0f32, ACCENT),
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Selectable "pill" option (context limit).
fn chip(ui: &mut egui::Ui, text: &str, selected: bool) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), egui::FontId::monospace(12.5), FG);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 22.0, 26.0), Sense::click());
    let (fill, stroke, fg) = if selected {
        (alpha(ACCENT, 40), Stroke::new(1.0f32, ACCENT), FG)
    } else if resp.hovered() {
        (
            alpha(RAISED, 140),
            Stroke::new(1.0f32, alpha(ACCENT, 110)),
            FG,
        )
    } else {
        (alpha(PANEL, 120), Stroke::new(1.0f32, LINE), FG2)
    };
    ui.painter().rect_filled(rect, 13.0, fill);
    ui.painter()
        .rect_stroke(rect, 13.0, stroke, egui::StrokeKind::Inside);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::monospace(12.5),
        fg,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

impl BasaltApp {
    pub(super) fn settings_view(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (tab, key) in [
                (SettingsTab::Advanced, "tab_advanced"),
                (SettingsTab::Install, "tab_install"),
                (SettingsTab::About, "tab_about"),
            ] {
                if tab_button(ui, t(self.lang, key), self.tab == tab).clicked() && self.tab != tab {
                    self.tab = tab;
                    self.edit = None; // the installation tab reloads the configuration
                }
            }
        });
        ui.add_space(8.0);
        // the card fills the height left above the footer (gear row: 26 px + 10 px gap); its outline never moves
        let card_h = (ui.available_height() - 36.0).max(120.0);
        let inner_h = card_h - 2.0 * CARD_MARGIN - 2.0;
        self.tab_h = inner_h;
        let tab = self.tab;
        card(self.translucent).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(inner_h);
            egui::ScrollArea::vertical()
                .id_salt(("settings-tab", tab as u8))
                .auto_shrink([false, false])
                .max_height(inner_h)
                .show(ui, |ui| {
                    // keep the content clear of the floating scroll bar on the right
                    egui::Frame::default().inner_margin(egui::Margin { left: 0, right: 10, top: 0, bottom: 0 }).show(ui, |ui| {
                        match tab {
                            SettingsTab::Advanced => self.tab_advanced(ui, snap),
                            SettingsTab::Install => self.tab_install(ui, snap),
                            SettingsTab::About => self.tab_about(ui, snap),
                        }
                    });
                });
        });
    }

    /// Two halves of a settings tab: side by side if there is room, one under the other if not. Side by side, `guide`
    /// is drawn first and the other one lines up with its `marks`.
    fn halves(&mut self, ui: &mut egui::Ui, guide: Guide, left: impl FnOnce(&mut Self, &mut egui::Ui), right: impl FnOnce(&mut Self, &mut egui::Ui)) {
        self.marks.clear();
        if ui.available_width() < WIDE - 60.0 {
            left(self, ui);
            self.marks.clear();
            ui.add_space(10.0);
            right(self, ui);
            return;
        }
        let spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 32.0;
        ui.columns(2, |c| {
            for ui in c.iter_mut() {
                ui.spacing_mut().item_spacing.x = spacing;
            }
            match guide {
                Guide::Left => {
                    left(self, &mut c[0]);
                    right(self, &mut c[1]);
                }
                Guide::Right => {
                    right(self, &mut c[1]);
                    left(self, &mut c[0]);
                }
            }
        });
    }

    /// Moves down to the height of a mark of the other column, if it is not below it already.
    fn line_up(&self, ui: &mut egui::Ui, mark: usize) {
        if let Some(y) = self.marks.get(mark) {
            ui.add_space((y - ui.cursor().top()).max(0.0));
        }
    }

    /// The options that are not in the main window, and how the app behaves.
    fn tab_advanced(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let changed = std::cell::Cell::new(false);
        self.halves(
            ui,
            Guide::Left,
            |app, ui| changed.set(app.advanced_options(ui, snap)),
            |app, ui| changed.set(app.advanced_app(ui, snap) || changed.get()),
        );
        if changed.get() {
            self.save();
        }
    }

    fn advanced_options(&mut self, ui: &mut egui::Ui, snap: &Snapshot) -> bool {
        let lang = self.lang;
        let mut changed = false;
        let mut notice = snap.phase.active();
        let shown = self.shown_options(snap);
        for (group, title) in [
            ("memory", "group_memory"),
            ("conversation", "group_conversation"),
            ("server", "group_server"),
            ("gpu", "group_gpu"),
        ] {
            let rows: Vec<usize> = shown
                .iter()
                .copied()
                .filter(|i| !self.cfg.options[*i].in_main() && self.cfg.options[*i].group == group)
                .collect();
            if !rows.is_empty() {
                let title = ui.label(RichText::new(t(lang, title)).font(semibold(13.5)).color(FG)).rect;
                self.marks.push(title.top());
                if std::mem::take(&mut notice) {
                    // painted on the title's line, so that it takes no room: everything has to fit without scrolling
                    let right = egui::pos2(ui.max_rect().right(), title.center().y);
                    let font = egui::FontId::proportional(11.5);
                    ui.painter().text(right, egui::Align2::RIGHT_CENTER, t(lang, "next_start"), font, FG3);
                }
                changed |= self.option_rows(ui, snap, &rows, 0.0);
                ui.add_space(4.0);
            }
        }
        // what the X does while Basalt runs (with Basalt stopped it always closes): drawn like one more option
        let choice = |v: &str| config::Choice { value: v.into(), ..Default::default() };
        let mut o = config::LaunchOption {
            key: "close_action".into(),
            value: self.cfg.ui.close_action.clone(),
            choices: vec![choice("tray"), choice("stop"), choice("leave")],
            default_hint: "tray".into(),
            ..Default::default()
        };
        let label_w = ui
            .painter()
            .layout_no_wrap(option_label(lang, &o), egui::FontId::proportional(13.0), FG2)
            .size()
            .x;
        let choices = o.choices.clone();
        if option_row(ui, lang, &mut o, &choices, label_w, false, &Default::default()) {
            self.cfg.ui.close_action = o.value;
            changed = true;
        }
        changed
    }

    fn advanced_app(&mut self, ui: &mut egui::Ui, snap: &Snapshot) -> bool {
        let lang = self.lang;
        let mut changed = false;

        // each title lines up with the one at its height on the left column
        section(ui, t(lang, "extra_args"));
        ui.label(RichText::new(t(lang, "extra_args_note")).size(11.5).color(FG3));
        let text = self.extra_edit.get_or_insert_with(|| config::join_args(&self.cfg.extra_args));
        let edit = egui::TextEdit::multiline(text)
            .font(egui::FontId::monospace(12.0))
            .desired_rows(2)
            .desired_width(f32::INFINITY);
        if ui.add_enabled(!snap.phase.active(), edit).lost_focus() {
            let args = config::split_args(text);
            self.extra_edit = None;
            if args != self.cfg.extra_args {
                self.cfg.extra_args = args;
                changed = true;
            }
        }
        let flags = snap.probe.as_ref().and_then(|p| p.flags.as_ref());
        for (title, list) in [
            ("unknown_extra", self.cfg.build_args(flags).2),
            ("extra_repeated", self.cfg.repeated_extra()),
        ] {
            if !list.is_empty() {
                let text = format!("{}: {}", t(lang, title), list.join(" "));
                ui.label(RichText::new(text).size(12.0).color(ACCENT));
            }
        }

        ui.add_space(4.0);
        self.line_up(ui, 1);

        // limit of each slider (context: 128K…1M; the real ceiling depends on the model and the memory)
        let max = self.cfg.family().map_or(u64::MAX, |f| f.max_context);
        for o in self.cfg.options.iter_mut().filter(|o| o.widget == "slider") {
            let limits: Vec<u64> = o.limit_choices().into_iter().filter(|l| o.key != "context" || *l <= max).collect();
            if limits.is_empty() {
                continue;
            }
            section(
                ui,
                &format!("{} {}", t(lang, "menu_limit"), option_label(lang, o).to_lowercase()),
            );
            let current: u64 = o.limit.trim().parse().unwrap_or(*limits.last().unwrap());
            let auto = o.key == "context" && !o.fixed_limit;
            ui.horizontal_wrapped(|ui| {
                if o.key == "context" {
                    let text = if auto { format!("Auto ({})", short_tokens(&o.limit)) } else { "Auto".into() };
                    if chip(ui, &text, auto).clicked() && !auto {
                        o.fixed_limit = false;
                        self.limit_for.clear(); // calculated again
                        changed = true;
                    }
                }
                for l in limits {
                    let chosen = current == l && !auto;
                    if chip(ui, &short_tokens(&l.to_string()), chosen).clicked() && !chosen {
                        o.limit = l.to_string();
                        o.fixed_limit = true;
                        if o.value.trim().parse::<u64>().map_or(false, |v| v > l) {
                            o.value = l.to_string();
                        }
                        changed = true;
                    }
                }
            });
            ui.label(RichText::new(t(lang, "limit_note")).size(11.5).color(FG3));
            ui.add_space(4.0);
        }

        self.line_up(ui, 2);
        section(ui, t(lang, "sec_data"));
        changed |= ui
            .checkbox(
                &mut self.cfg.ui.show_memory,
                RichText::new(t(lang, "menu_show_memory")).size(13.0).color(FG),
            )
            .changed();
        changed |= ui
            .checkbox(
                &mut self.cfg.ui.show_status,
                RichText::new(t(lang, "menu_show_status"))
                    .size(13.0)
                    .color(FG),
            )
            .changed();
        changed
    }

    fn tab_install(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let (mut setup, mut versions, mut models) = (false, false, false);
        self.halves(ui, Guide::Left, |app, ui| (setup, versions, models) = app.install_paths(ui), |app, ui| app.install_state(ui, snap));
        if setup {
            self.open_setup();
        }
        if versions {
            self.open_versions();
        }
        if models {
            self.open_models();
        }
    }

    /// Returns whether the buttons for the first installation, the versions of Basalt and the models were clicked.
    fn install_paths(&mut self, ui: &mut egui::Ui) -> (bool, bool, bool) {
        let lang = self.lang;
        let models = match self.catalog.active() {
            Some(a) => format!("{} {:.0} %", t(lang, "upd_downloading"), a.fraction() * 100.0),
            None => t(lang, "models_open").to_string(),
        };
        let versions = match self.versions.active() {
            Some(a) => format!("{} {:.0} %", t(lang, "ver_installing_short"), a.fraction() * 100.0),
            None => t(lang, "ver_open").to_string(),
        };
        if self.edit.is_none() {
            self.edit = Some(EditPaths {
                basalt_dir: self.cfg.basalt_dir.clone(),
                model: self.cfg.model.clone(),
                dll_dirs: self.cfg.env_path_prepend.join("\n"),
                log_dir: self.cfg.log_dir.clone(),
            });
        }
        let e = self.edit.as_mut().unwrap();
        // returns the bottom of the text box
        let field = |ui: &mut egui::Ui, label: &str, value: &mut String, folder: bool| -> f32 {
            if !label.is_empty() {
                ui.label(RichText::new(label).size(12.5).color(FG2));
            }
            let row = Vec2::new(ui.available_width(), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                if small_button(ui, t(lang, "choose"), true).clicked() {
                    let picked = if folder {
                        rfd::FileDialog::new().pick_folder()
                    } else {
                        rfd::FileDialog::new()
                            .add_filter("Basalt", &["basalt"])
                            .pick_file()
                    };
                    if let Some(p) = picked {
                        *value = p.to_string_lossy().to_string();
                    }
                }
                ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY)).rect.bottom()
            })
            .inner
        };
        let title = ui.cursor().top();
        // the room left over is shared out among the four paths, if the other column is beside this one
        let beside = ui.max_rect().width() < (WIDE - 60.0).min(ui.ctx().screen_rect().width() * 0.6);
        let spread = if beside && self.paths_h > 0.0 { ((self.tab_h - self.paths_h) / 4.0).clamp(0.0, 26.0) } else { 0.0 };
        section(ui, t(lang, "basalt_title"));
        // beside the title and without taking room, to stay in line with the other column
        let open_setup = versions::SUPPORTED && {
            let place = egui::Rect::from_min_max(egui::pos2(ui.max_rect().left(), title - 4.0), egui::pos2(ui.max_rect().right(), title + 22.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(place).layout(Layout::right_to_left(Align::Center)));
            // it is taller than the title: its top goes over the margin of the card
            child.set_clip_rect(ui.clip_rect().expand(6.0));
            small_button(&mut child, t(lang, "setup_open"), true).on_hover_text(t(lang, "setup_open_hint")).clicked()
        };
        // label and, at the other end, the button to get one
        let heading = |ui: &mut egui::Ui, label: &str, button: Option<&str>| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(12.5).color(FG2));
                let Some(text) = button else { return false };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| small_button(ui, text, true).clicked()).inner
            })
            .inner
        };
        ui.add_space(spread);
        let open_versions = heading(ui, t(lang, "basalt_dir"), Some(versions.as_str()).filter(|_| versions::SUPPORTED));
        field(ui, "", &mut e.basalt_dir, true);
        ui.add_space(spread);
        let open_models = heading(ui, t(lang, "model"), Some(&models));
        field(ui, "", &mut e.model, false);
        ui.add_space(spread);
        ui.label(RichText::new(t(lang, "dll_dirs")).size(12.5).color(FG2));
        ui.add(
            egui::TextEdit::multiline(&mut e.dll_dirs)
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(spread);
        let bottom = field(ui, t(lang, "log_dir"), &mut e.log_dir, true);
        self.paths_h = bottom + 4.0 - title - 4.0 * spread;
        self.marks.push(bottom + 2.0); // the outline of the box is drawn outside its rectangle
        (open_setup, open_versions, open_models)
    }

    /// What was found in those folders, the language and, ending at the same height as the paths, saving them.
    fn install_state(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.lang;
        section(ui, t(lang, "sec_state"));
        match (&snap.probe, snap.probing) {
            (_, true) => {
                ui.label(RichText::new(t(lang, "checking")).size(12.5).color(FG2));
            }
            (Some(p), false) => {
                let exe = p
                    .executable
                    .as_ref()
                    .map(|x| x.to_string_lossy().to_string())
                    .unwrap_or_else(|| t(lang, "not_found").into());
                ui.label(
                    RichText::new(format!(
                        "{}: {}",
                        t(lang, "detected"),
                        p.version.clone().unwrap_or("—".into())
                    ))
                    .size(12.5)
                    .color(FG2),
                );
                ui.add(
                    egui::Label::new(RichText::new(exe).monospace().size(11.0).color(FG3))
                        .truncate(),
                );
                if snap.problems.is_empty() {
                    ui.label(RichText::new(t(lang, "all_ok")).size(12.5).color(ACCENT));
                }
                for pr in &snap.problems {
                    // (the columns justify their text, and a long path left the words before it full of gaps)
                    let text = RichText::new(format!("• {pr}")).size(12.0).color(ERROR);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| ui.add(egui::Label::new(text).wrap()));
                }
            }
            _ => {}
        }
        if snap.phase.active() {
            ui.label(RichText::new(t(lang, "install_locked")).size(11.5).color(FG3));
        }

        // the room left is shared out above and below the language
        const SAVE_H: f32 = 40.0;
        let bottom = self.marks.first().copied().unwrap_or(0.0);
        let gap = ((bottom - SAVE_H - self.language_h - ui.cursor().top()) / 2.0).max(10.0);
        ui.add_space(gap);
        let top = ui.cursor().top();
        self.language(ui);
        self.language_h = ui.cursor().top() - top;
        ui.add_space((bottom - SAVE_H - ui.cursor().top()).max(10.0));

        let Some(e) = &self.edit else { return };
        let dirty = e.basalt_dir.trim() != self.cfg.basalt_dir
            || e.model.trim() != self.cfg.model
            || e.log_dir.trim() != self.cfg.log_dir
            || e.dll_dirs
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect::<Vec<_>>()
                != self.cfg.env_path_prepend;
        if big_button(ui, t(lang, "save"), true, dirty && !snap.phase.active()).clicked() {
            let e = self.edit.take().unwrap();
            let typed: Vec<String> = e.dll_dirs.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
            let same_dlls = typed == self.cfg.env_path_prepend;
            let dir = PathBuf::from(e.basalt_dir.trim());
            if e.basalt_dir.trim() != self.cfg.basalt_dir {
                let runtime = versions::Env::of(&self.cfg).runtime(&self.cfg, &dir).unwrap_or_default();
                self.cfg.use_install(&dir, &runtime);
            }
            if !same_dlls {
                self.cfg.env_path_prepend = typed; // what is written there counts more
            }
            self.cfg.log_dir = e.log_dir.trim().to_string();
            let path = e.model.trim();
            if path != self.cfg.model {
                let pack = crate::memory::read_pack(std::path::Path::new(path));
                self.switch_model(path, pack.as_ref(), snap);
            } else {
                self.save();
                self.ctrl.send(Cmd::Probe);
            }
        }
    }

    /// UI language: applied at once (no Save needed), independent of the system language.
    fn language(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        section(ui, t(lang, "sec_language"));
        let current = match self.cfg.ui.language.as_str() {
            "es" => "es",
            "en" => "en",
            _ => "auto",
        };
        let mut pick: Option<&str> = None;
        ui.horizontal_wrapped(|ui| {
            for (value, label) in [("auto", t(lang, "lang_auto")), ("es", "Español"), ("en", "English")] {
                if chip(ui, label, current == value).clicked() && current != value {
                    pick = Some(value);
                }
            }
        });
        if let Some(v) = pick {
            self.set_language(v);
        }
    }

    fn tab_about(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        self.halves(ui, Guide::Right, |app, ui| app.about_app(ui, snap), |app, ui| app.about_basalt(ui, snap));
    }

    fn about_app(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.lang;
        self.about_title(ui, &format!("Magma {}", env!("CARGO_PKG_VERSION")), self.icon.as_ref());
        ui.label(RichText::new(t(lang, "about_app")).size(12.5).color(FG2));
        ui.hyperlink("https://github.com/AGS26");
        if updater::SUPPORTED {
            ui.add_space(10.0);
            self.line_up(ui, 0);
            section(ui, t(lang, "sec_updates"));
            self.updates(ui, snap);
        }
    }

    /// Icon, name and version, the same on both columns.
    fn about_title(&self, ui: &mut egui::Ui, text: &str, icon: Option<&egui::TextureHandle>) {
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            if let Some(icon) = icon {
                ui.add(egui::Image::new(icon).fit_to_exact_size(Vec2::splat(28.0)));
            }
            ui.label(RichText::new(text).font(semibold(16.0)).color(FG));
        });
        ui.add_space(4.0);
    }

    fn about_basalt(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.lang;
        let version = snap.probe.as_ref().and_then(|p| p.version.as_deref()).unwrap_or("");
        self.about_title(ui, format!("Basalt {}", version.trim_start_matches('v')).trim_end(), self.basalt_icon.as_ref());
        ui.label(RichText::new(t(lang, "about_basalt")).size(12.5).color(FG2));
        ui.hyperlink("https://basaltllm.com");
        ui.add_space(10.0);
        self.marks.push(ui.cursor().top());
        section(ui, t(lang, "sec_files"));
        ui.horizontal_wrapped(|ui| {
            if small_button(ui, t(lang, "menu_logs"), true).clicked() {
                let dir = self.cfg.log_dir();
                let _ = std::fs::create_dir_all(&dir);
                platform::open(&dir.to_string_lossy());
            }
            if small_button(ui, t(lang, "menu_config"), true).clicked() {
                if !self.cfg_path.is_file() {
                    self.save();
                }
                platform::open(&self.cfg_path.to_string_lossy());
            }
        });
        ui.add(
            egui::Label::new(
                RichText::new(self.cfg_path.to_string_lossy())
                    .monospace()
                    .size(11.0)
                    .color(FG3),
            )
            .truncate(),
        );
    }

    /// Updates of the app: state, the next step and the check at startup.
    fn updates(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        use updater::State;
        let lang = self.lang;
        let state = self.upd.state();
        let can_restart = self.can_restart(snap);
        let line = |ui: &mut egui::Ui, text: String, col: Color32| {
            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(col)).wrap());
        };
        let mut advance = false;
        match &state {
            State::Idle => {}
            State::Checking => line(ui, t(lang, "checking").into(), FG2),
            State::UpToDate => line(ui, t(lang, "upd_latest").into(), FG2),
            State::CheckFailed(e) => line(ui, format!("{}: {e}", t(lang, "upd_check_failed")), ERROR),
            State::Available(r, error) => {
                line(ui, format!("{} {}", t(lang, "upd_available"), r.version), ACCENT);
                if let Some(e) = error {
                    line(ui, format!("{}: {e}", t(lang, "upd_failed")), ERROR);
                }
            }
            State::Downloading(r, f) => {
                line(ui, format!("{} {}: {:.0} %", t(lang, "upd_downloading"), r.version, f * 100.0), FG2)
            }
            State::Ready(r) => {
                line(ui, format!("{} {}", t(lang, "upd_ready"), r.version), ACCENT);
                if !can_restart {
                    line(ui, t(lang, "upd_wait").into(), FG3);
                }
            }
        }
        ui.horizontal_wrapped(|ui| match &state {
            State::Available(r, _) => {
                advance = small_button(ui, t(lang, "upd_download"), true).clicked();
                if small_button(ui, t(lang, "upd_notes"), true).clicked() {
                    platform::open(&r.page);
                }
            }
            State::Downloading(..) => {
                if small_button(ui, t(lang, "cancel"), true).clicked() {
                    self.upd.cancel();
                }
            }
            State::Ready(r) => {
                advance = small_button(ui, t(lang, "upd_restart"), can_restart).clicked();
                if small_button(ui, t(lang, "upd_notes"), true).clicked() {
                    platform::open(&r.page);
                }
            }
            _ => {
                if small_button(ui, t(lang, "upd_check"), state != State::Checking).clicked() {
                    self.upd.check();
                }
            }
        });
        let label = RichText::new(t(lang, "upd_at_start")).size(13.0).color(FG);
        if ui.checkbox(&mut self.cfg.ui.check_updates, label).changed() {
            self.save();
        }
        if advance {
            let ctx = ui.ctx().clone();
            self.advance_update(&ctx, snap);
        }
    }
}
