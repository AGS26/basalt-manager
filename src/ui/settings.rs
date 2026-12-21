//! The settings view (footer gear): its tabs. Part of app.rs (it uses its state).

use super::*;
use crate::platform::Shortcut;

/// Paths being typed, until they are saved.
pub(super) struct EditPaths {
    basalt_dir: String,
    model: String,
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
        .layout_no_wrap(text.to_string(), semibold(13.5), fg());
    let size = Vec2::new(galley.size().x + 20.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let col = if active {
        fg()
    } else if resp.hovered() {
        fg2()
    } else {
        fg3()
    };
    if resp.hovered() && !active {
        ui.painter().rect_filled(rect, 6.0, alpha(raised(), 90));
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
            Stroke::new(2.0f32, orange()),
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Selectable "pill" option (context limit).
fn chip(ui: &mut egui::Ui, text: &str, selected: bool) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), egui::FontId::monospace(12.5), fg());
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 22.0, 26.0), Sense::click());
    let (fill, stroke, fg) = if selected {
        (alpha(orange(), 40), Stroke::new(1.0f32, orange()), fg())
    } else if resp.hovered() {
        (
            alpha(raised(), 140),
            Stroke::new(1.0f32, alpha(orange(), 110)),
            fg(),
        )
    } else {
        (alpha(panel(), 120), Stroke::new(1.0f32, rule()), fg2())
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
            let install = if ui.available_width() < 430.0 { "tab_install_short" } else { "tab_install" };
            // (in the detailed mode they are in the main window)
            let simple = self.cfg.ui.simple;
            if !simple && self.tab == SettingsTab::Launch {
                self.tab = SettingsTab::Basalt;
            }
            for (tab, key) in simple.then_some((SettingsTab::Launch, "tab_launch")).into_iter().chain([
                (SettingsTab::Basalt, "tab_basalt"),
                (SettingsTab::Chat, "chat"),
                (SettingsTab::App, "tab_app"),
                (SettingsTab::Install, install),
            ]) {
                if tab_button(ui, t(self.lang, key), self.tab == tab).clicked() && self.tab != tab {
                    self.tab = tab;
                    self.edit = None; // the installation tab reloads the configuration
                }
            }
        });
        ui.add_space(8.0);
        columns(ui.ctx(), ui.cursor().top(), ui.max_rect().right());
        // the card fills the height left above the gear; its outline never moves
        let card_h = ui.available_height().max(120.0);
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
                            SettingsTab::Launch => self.tab_launch(ui, snap),
                            SettingsTab::Basalt => self.tab_basalt(ui, snap),
                            SettingsTab::Chat => self.tab_chat(ui),
                            SettingsTab::App => self.tab_app(ui),
                            SettingsTab::Install => self.tab_install(ui, snap),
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
        ui.spacing_mut().item_spacing.x = spacing;
    }

    /// Moves down to the height of a mark of the other column, if it is not below it already.
    fn line_up(&self, ui: &mut egui::Ui, mark: usize) {
        if let Some(y) = self.marks.get(mark) {
            ui.add_space((y - ui.cursor().top()).max(0.0));
        }
    }

    /// The launch settings of the main window of the detailed mode, in two columns with the same lines.
    fn tab_launch(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        const GAP: f32 = 5.0;
        let lang = self.lang;
        let shown = self.shown_options(snap);
        let of = |app: &Self, keys: &[&str]| -> Vec<usize> { keys.iter().filter_map(|k| shown.iter().find(|i| app.cfg.options[**i].key == *k).copied()).collect() };
        let memory = of(self, &["context", "kv_resident", "vram_reserve", "ram_reserve", "resident_budget", "kv", "ple_io"]);
        let model = of(self, &["drafter", "vision", "idle_unload"]);
        let mut server = of(self, &["max_running", "port", "listen"]);
        // custom options of the JSON
        server.extend(shown.iter().filter(|i| self.cfg.options[**i].in_main() && ![&memory, &model, &server].iter().any(|l| l.contains(i))).copied().collect::<Vec<_>>());
        // a title as tall as a row, so that both columns go together
        let title = |ui: &mut egui::Ui, key: &str, note: Option<&str>| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, t(lang, key), semibold(13.5), fg());
            if let Some(note) = note {
                ui.painter().text(r.right_center(), egui::Align2::RIGHT_CENTER, note, egui::FontId::proportional(11.5), fg3());
            }
            ui.add_space(4.0 + GAP);
        };
        let changed = std::cell::Cell::new(false);
        let note = snap.phase.active().then(|| t(lang, "next_start"));
        self.halves(
            ui,
            Guide::Left,
            |app, ui| {
                title(ui, "launch_memory", None);
                changed.set(app.option_rows(ui, snap, &memory, GAP) || changed.get());
            },
            |app, ui| {
                title(ui, "launch_model", note);
                app.label_w = app.widest_label(ui, model.iter().chain(&server).copied());
                changed.set(app.option_rows(ui, snap, &model, GAP) || changed.get());
                title(ui, "launch_server", None);
                changed.set(app.option_rows(ui, snap, &server, GAP) || changed.get());
                app.label_w = 0.0;
            },
        );
        if changed.get() {
            self.save();
        }
    }

    /// The options of Basalt that are not in the main window.
    fn tab_basalt(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.lang;
        let end = ui.cursor().top() + self.tab_h;
        let shown = self.shown_options(snap);
        let rows = |app: &Self, group: &str| -> Vec<usize> {
            shown.iter().copied().filter(|i| !app.cfg.options[*i].in_main() && app.cfg.options[*i].group == group).collect()
        };
        // with several cards there is one more group on the left, and everything still has to fit without scrolling: the
        // extra arguments go on the right then, instead of under both columns
        let cards = !rows(self, "gpu").is_empty();
        let gap = if cards { 0.0 } else { 3.0 };
        let changed = std::cell::Cell::new(false);
        let group = |app: &mut Self, ui: &mut egui::Ui, name: &str| {
            let rows = rows(app, name);
            if !rows.is_empty() {
                section(ui, t(lang, &format!("group_{name}")));
                changed.set(app.option_rows(ui, snap, &rows, gap) || changed.get());
                ui.add_space(4.0 + 3.0 * gap);
            }
        };
        self.halves(
            ui,
            Guide::Left,
            |app, ui| {
                let title = ui.cursor().top();
                app.label_w = app.widest_label(ui, config::GROUPS_LEFT.iter().flat_map(|g| rows(app, g)));
                for (i, name) in config::GROUPS_LEFT.iter().enumerate() {
                    if i == 1 {
                        app.marks.push(ui.cursor().top());
                    }
                    group(app, ui, name);
                }
                app.label_w = 0.0;
                if snap.phase.active() {
                    // painted on the title's line, so that it takes no room
                    let at = egui::pos2(ui.max_rect().right(), title + 9.0);
                    ui.painter().text(at, egui::Align2::RIGHT_CENTER, t(lang, "next_start"), egui::FontId::proportional(11.5), fg3());
                }
            },
            |app, ui| {
                config::GROUPS_RIGHT.iter().for_each(|name| group(app, ui, name));
                app.line_up(ui, 0);
                changed.set(app.slider_limits(ui) || changed.get());
                if cards {
                    changed.set(app.extra_args(ui, snap, end) || changed.get());
                }
            },
        );
        if (!cards && self.extra_args(ui, snap, end)) || changed.get() {
            self.save();
        }
    }

    /// Limit of each slider: another one with its value beside it and, for the context, a button for the recommended one (the
    /// real ceiling depends on the model and the memory).
    fn slider_limits(&mut self, ui: &mut egui::Ui) -> bool {
        let lang = self.lang;
        let mut changed = false;
        let max = self.cfg.model_max_context();
        let best = self.best_context;
        for o in self.cfg.options.iter_mut().filter(|o| o.widget == "slider") {
            let is_context = o.key == "context";
            let stops = o.limit_stops(if is_context { max } else { u64::MAX });
            if stops.len() < 2 {
                continue;
            }
            let name = option_label(lang, o);
            section(ui, &t(lang, "menu_limit").replace("{}", if lang == Lang::Es { name.to_lowercase() } else { name }.as_str()));
            let rest = if is_context { best } else { None };
            if limit_row(ui, lang, o, &stops, is_context, rest) {
                self.limit_for.clear(); // calculated again
                changed = true;
            }
            let note = match best {
                _ if !is_context => String::new(),
                Some(b) if b < max => t(lang, "limit_note").replace("{best}", &short_tokens(&b.to_string())),
                Some(_) => t(lang, "limit_note_all").into(),
                None => t(lang, "limit_note_model").into(), // still finding out
            };
            let note = note.replace("{max}", &short_tokens(&max.to_string()));
            ui.add(egui::Label::new(RichText::new(note).size(11.5).color(fg3())).wrap());
            ui.add_space(4.0);
        }
        section(ui, t(lang, "sec_context_shared"));
        ui.horizontal_wrapped(|ui| {
            for (shared, key) in [(false, "context_own"), (true, "context_shared")] {
                let chosen = self.cfg.context_shared == shared;
                if chip(ui, t(lang, key), chosen).clicked() && !chosen {
                    self.cfg.context_shared = shared;
                    self.cfg.remember_context();
                    changed = true;
                }
            }
        });
        ui.add_space(4.0);
        changed
    }

    /// Any other argument, over both columns if it can be: a command line is long. The box takes the height left down to `end`.
    fn extra_args(&mut self, ui: &mut egui::Ui, snap: &Snapshot, end: f32) -> bool {
        let lang = self.lang;
        let mut changed = false;
        let flags = snap.probe.as_ref().and_then(|p| p.flags.as_ref());
        let mut warnings: Vec<String> = [("unknown_extra", self.cfg.build_args(flags).2), ("extra_repeated", self.cfg.repeated_extra())]
            .into_iter()
            .filter(|(_, list)| !list.is_empty())
            .map(|(title, list)| format!("{}: {}", t(lang, title), list.join(" ")))
            .collect();
        let others = !warnings.is_empty();
        let key_written = self.cfg.direct_key_in_extra();
        if key_written {
            warnings.insert(0, t(lang, "extra_args_key").into()); // (never the key itself)
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(t(lang, "extra_args")).font(semibold(13.5)).color(fg()));
            help_button(ui, "extra_args", t(lang, "extra_args"), || crate::i18n::extra_args_help(lang, key_written, others), 290.0);
        });
        let font = egui::FontId::monospace(12.0);
        let line = ui.fonts(|f| f.row_height(&font));
        let rest = end - ui.cursor().top() - 8.0 - 22.0 * warnings.len() as f32;
        let text = self.extra_edit.get_or_insert_with(|| config::join_args(&self.cfg.extra_args));
        let edit = egui::TextEdit::multiline(text)
            .hint_text(RichText::new(t(lang, "extra_args_hint")).font(egui::FontId::proportional(12.5)).color(fg3()))
            .font(font)
            .desired_rows((rest / line).clamp(1.0, 4.0) as usize)
            .desired_width(f32::INFINITY);
        if ui.add_enabled(!snap.phase.active(), edit).lost_focus() {
            let args = config::split_args(text);
            self.extra_edit = None;
            if args != self.cfg.extra_args {
                self.cfg.extra_args = args;
                changed = true;
            }
        }
        for text in warnings {
            ui.label(RichText::new(text).size(12.0).color(orange()));
        }
        changed
    }

    /// How the app itself behaves.
    fn tab_app(&mut self, ui: &mut egui::Ui) {
        const GAP: f32 = 12.0; // (all of it fits without scrolling)
        let lang = self.lang;
        let changed = std::cell::Cell::new(false);
        let check = |ui: &mut egui::Ui, value: &mut bool, key: &str| {
            if ui.checkbox(value, RichText::new(t(lang, key)).size(13.0).color(fg())).changed() {
                changed.set(true);
            }
        };
        self.halves(
            ui,
            Guide::Right,
            |app, ui| {
                app.language(ui);
                ui.add_space(GAP);
                app.line_up(ui, 0);
                app.close_action(ui);
                ui.add_space(GAP);
                app.line_up(ui, 1);
                section(ui, t(lang, "sec_colors"));
                app.theme_choice(ui);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    check(ui, &mut app.cfg.ui.color_blind, "set_color_blind");
                    help_button(ui, "color_blind", t(lang, "set_color_blind"), || t(lang, if app.cfg.ui.color_blind { "set_color_blind_active" } else { "set_color_blind_note" }), 290.0);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (color, key) in [(flame(), "color_main"), (error_color(), "color_error"), (good(), "color_good"), (mem_fixed(), "color_memory"), (incognito_color(), "color_incognito")] {
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                        ui.painter().rect_filled(dot, 2.5, color);
                        ui.label(RichText::new(t(lang, key)).size(12.0).color(fg2()));
                        ui.add_space(6.0);
                    }
                });
                ui.add_space(GAP);
            },
            |app, ui| {
                section(ui, t(lang, "sec_window"));
                ui.horizontal_wrapped(|ui| {
                    for (simple, key) in [(true, "mode_simple"), (false, "mode_detailed")] {
                        let chosen = app.cfg.ui.simple == simple;
                        if chip(ui, t(lang, key), chosen).on_hover_text(t(lang, if simple { "mode_simple_about" } else { "mode_detailed_about" })).clicked() && !chosen {
                            app.cfg.ui.simple = simple;
                            changed.set(true);
                        }
                    }
                });
                ui.add_space(4.0);
                check(ui, &mut app.cfg.ui.show_status, "menu_show_status");
                ui.add_space(GAP);
                app.marks.push(ui.cursor().top());
                // a row, as tall as the title beside it, which has a "?"
                ui.horizontal(|ui| ui.label(RichText::new(t(lang, "sec_start")).font(semibold(13.5)).color(fg())));
                check(ui, &mut app.cfg.ui.check_updates, "upd_at_start");
                if platform::offers(Shortcut::SignIn) {
                    app.shortcut_box(ui, Shortcut::SignIn, "short_sign_in");
                }
                ui.add_space(GAP);
                app.marks.push(ui.cursor().top());
                section(ui, t(lang, "sec_config"));
                ui.horizontal(|ui| {
                    if small_button(ui, t(lang, "open"), true).clicked() {
                        if !app.cfg_path.is_file() {
                            app.save();
                        }
                        platform::open(&app.cfg_path.to_string_lossy());
                    }
                    let path = RichText::new(app.cfg_path.to_string_lossy()).monospace().size(11.0).color(fg3());
                    ui.add(egui::Label::new(path).truncate());
                });
            },
        );
        if changed.get() {
            if COLOR_BLIND.swap(self.cfg.ui.color_blind, std::sync::atomic::Ordering::Relaxed) != self.cfg.ui.color_blind {
                crate::ui::theme(ui.ctx(), self.translucent);
                ui.ctx().request_repaint_of(chat_window::id());
            }
            self.save();
        }
    }

    fn tab_chat(&mut self, ui: &mut egui::Ui) {
        const GAP: f32 = 24.0;
        let lang = self.lang;
        let changed = std::cell::Cell::new(false);
        let check = |ui: &mut egui::Ui, value: &mut bool, key: &str| {
            if ui.checkbox(value, RichText::new(t(lang, key)).size(13.0).color(fg())).changed() {
                changed.set(true);
            }
        };
        self.halves(
            ui,
            Guide::Right,
            |app, ui| {
                section(ui, t(lang, "chat_history"));
                check(ui, &mut app.cfg.ui.chat_history, "set_chat_history");
                ui.add_space(GAP);
                app.line_up(ui, 0);
                section(ui, t(lang, "sec_chat_context"));
                ui.horizontal_wrapped(|ui| {
                    for (percent, key) in [(false, "set_chat_tokens"), (true, "set_chat_percent")] {
                        let chosen = app.cfg.ui.chat_percent == percent;
                        if chip(ui, t(lang, key), chosen).clicked() && !chosen {
                            app.cfg.ui.chat_percent = percent;
                            changed.set(true);
                        }
                    }
                });
                ui.add_space(GAP);
            },
            |app, ui| {
                section(ui, t(lang, "sec_chat_start"));
                check(ui, &mut app.cfg.ui.chat_at_start, "set_chat_start");
                ui.add_space(GAP);
                app.marks.push(ui.cursor().top());
                section(ui, t(lang, "sec_chat_size"));
                ui.horizontal_wrapped(|ui| {
                    for (size, key) in [(14.0, "set_size_normal"), (16.0, "set_size_large"), (18.0, "set_size_larger")] {
                        let chosen = app.cfg.ui.chat_size == size;
                        if chip(ui, t(lang, key), chosen).clicked() && !chosen {
                            app.cfg.ui.chat_size = size;
                            changed.set(true);
                        }
                    }
                });
                ui.add_space(GAP);
            },
        );
        let usual = crate::git::usual_branch().unwrap_or_default();
        let now = if self.cfg.ui.git_branch.trim().is_empty() { usual.to_string() } else { self.cfg.ui.git_branch.clone() };
        self.halves(
            ui,
            Guide::Left,
            |_, ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(26.0);
                    ui.label(RichText::new(t(lang, "sec_git_branch")).font(semibold(13.5)).color(fg()));
                    help_button(ui, "git_branch", t(lang, "sec_git_branch"), || {
                        if now.is_empty() { t(lang, "set_git_branch_note").into() } else { t(lang, "set_git_branch_current").replace("{}", &now) }
                    }, 290.0);
                });
            },
            |app, ui| {
                ui.horizontal_wrapped(|ui| {
                    // (and any other that git or the user has set)
                    let mut names = vec!["main", "master"];
                    for other in [usual, now.as_str()] {
                        if !other.is_empty() && !names.contains(&other) {
                            names.push(other);
                        }
                    }
                    for name in names {
                        let chosen = name == now;
                        if chip(ui, name, chosen).clicked() && !chosen {
                            app.cfg.ui.git_branch = name.into();
                            changed.set(true);
                        }
                    }
                });
            },
        );
        // (part of the branch section: under it as under any title, then the usual gap)
        ui.add_space(2.0);
        check(ui, &mut self.cfg.ui.git_switch_from_subfolder, "set_git_switch_from_subfolder");
        ui.add_space(GAP);
        ui.horizontal(|ui| {
            ui.label(RichText::new(t(lang, "sec_chat_instructions")).font(semibold(13.5)).color(fg()));
            help_button(ui, "chat_instructions", t(lang, "sec_chat_instructions"), || t(lang, if self.cfg.ui.chat_instructions.trim().is_empty() { "set_instructions_empty" } else { "set_instructions_note" }), 290.0);
        });
        let edit = egui::TextEdit::multiline(&mut self.cfg.ui.chat_instructions)
            .hint_text(RichText::new(t(lang, "set_instructions_hint")).size(12.5).color(fg3()))
            .font(egui::FontId::proportional(13.0))
            .desired_rows(4)
            .desired_width(f32::INFINITY);
        if ui.add(edit).lost_focus() || changed.get() {
            self.save();
        }
    }

    /// What the X does while Basalt runs (with Basalt stopped it always closes).
    fn close_action(&mut self, ui: &mut egui::Ui) {
        const KEY: &str = "close_action";
        let lang = self.lang;
        let title = crate::i18n::standard_label(KEY).map(|l| pick(lang, l)).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(RichText::new(&title).font(semibold(13.5)).color(fg()));
            help_button(ui, KEY, &title, || crate::i18n::close_help(lang), 290.0);
        });
        ui.horizontal_wrapped(|ui| {
            // (without a tray, what chose it only quits)
            let tray = platform::has_tray();
            for value in ["tray", "stop", "leave"].into_iter().filter(|v| tray || *v != "tray") {
                let label = crate::i18n::standard_choice_label(KEY, value).map(|l| pick(lang, l)).unwrap_or_default();
                let chosen = self.cfg.ui.close_action == value || (!tray && value == "leave" && self.cfg.ui.close_action == "tray");
                if chip(ui, &label, chosen).clicked() && !chosen {
                    self.cfg.ui.close_action = value.into();
                    self.save();
                }
            }
        });
    }

    /// Dark or light: applied at once (see `follow_theme`).
    fn theme_choice(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let now = match self.cfg.ui.theme.as_str() {
                x @ ("light" | "auto") => x.to_string(),
                _ => "dark".into(),
            };
            for value in ["dark", "light", "auto"] {
                if chip(ui, t(self.lang, &format!("theme_{value}")), now == value).clicked() && now != value {
                    self.cfg.ui.theme = value.into();
                    self.save();
                    ui.ctx().request_repaint();
                }
            }
        });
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

    /// Both programs with their versions, one facing the other, with the button for both in the middle; under them, the folders.
    fn tab_install(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let end = ui.cursor().top() + self.tab_h;
        let (mut versions, mut models, mut setup) = (false, false, false);
        let top = ui.cursor().top();
        let wide = ui.available_width() >= WIDE - 60.0;
        let (middle, width) = (ui.cursor().left() + ui.available_width() / 2.0, if versions::SUPPORTED { self.versions_button_width(ui) } else { 0.0 });
        self.halves(ui, Guide::Left, |app, ui| app.product_magma(ui, width / 2.0, false), |app, ui| app.product_basalt(ui, snap, width / 2.0, wide));
        if versions::SUPPORTED {
            let place = |x: f32, y: f32| egui::Rect::from_center_size(egui::pos2(x, y), Vec2::new(width, 30.0));
            let rect = if wide {
                place(middle, top + 15.0)
            } else {
                ui.add_space(6.0);
                let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
                place(row.center().x, row.center().y)
            };
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::centered_and_justified(egui::Direction::LeftToRight)));
            versions = small_button(&mut ui, t(self.lang, "ver_open"), true).on_hover_text(t(self.lang, "ver_open_hint")).clicked();
        }
        ui.add_space(8.0);
        let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
        ui.painter().rect_filled(line, 0.0, rule());
        ui.add_space(8.0);
        self.halves(ui, Guide::Left, |app, ui| (models, setup) = app.install_paths(ui), |app, ui| app.install_state(ui, snap));
        self.save_paths(ui, snap, end);
        if versions {
            self.open_versions(); // (it looks for new ones)
        }
        if models {
            self.open_models();
        }
        if setup {
            self.open_setup();
        }
    }

    fn versions_button_width(&self, ui: &egui::Ui) -> f32 {
        let font = egui::TextStyle::Button.resolve(ui.style());
        ui.painter().layout_no_wrap(t(self.lang, "ver_open").into(), font, fg()).size().x + 28.0
    }

    /// Icon, name with its version and what there is about it; then whose it is. `taken`: room at the end of the first line
    /// for half of the button of the versions. `mirror`: everything from the right.
    fn product(&self, ui: &mut egui::Ui, icon: Option<&egui::TextureHandle>, name: &str, state: (String, Color32), (about, link): (&str, &str), taken: f32, mirror: bool) {
        // (the button takes its place across the gap between the columns)
        let row = Vec2::new((ui.available_width() - taken).max(120.0), 30.0);
        let (line, column) = if mirror { (Layout::right_to_left(Align::Center), Align::Max) } else { (Layout::left_to_right(Align::Center), Align::Min) };
        ui.with_layout(Layout::top_down(column), |ui| {
            ui.allocate_ui_with_layout(row, line, |ui| {
                if let Some(icon) = icon {
                    ui.add(egui::Image::new(icon).fit_to_exact_size(Vec2::splat(28.0)));
                }
                ui.label(RichText::new(name).font(semibold(16.0)).color(fg()));
                ui.add(egui::Label::new(RichText::new(&state.0).size(12.5).color(state.1)).truncate());
            });
            ui.label(RichText::new(about).size(12.0).color(fg2()));
            ui.hyperlink_to(RichText::new(link.trim_start_matches("https://")).size(12.0), link);
        });
    }

    fn product_magma(&mut self, ui: &mut egui::Ui, taken: f32, mirror: bool) {
        use updater::State;
        let lang = self.lang;
        let state = match self.upd.state() {
            State::Idle => (String::new(), fg3()),
            State::Checking => (t(lang, "checking").into(), fg3()),
            State::UpToDate => (t(lang, "upd_to_date").into(), fg3()),
            State::CheckFailed(_) => (t(lang, "upd_check_failed").into(), error_color()),
            State::Available(r, None) | State::Ready(r) => (format!("{} {}", t(lang, "upd_new"), r.version), orange()),
            State::Available(_, Some(_)) => (t(lang, "upd_failed").into(), error_color()),
            State::Downloading(_, f) => (format!("{} {:.0} %", t(lang, "upd_downloading"), f * 100.0), fg2()),
        };
        let name = format!("Magma {}", env!("CARGO_PKG_VERSION"));
        self.product(ui, self.icon.as_ref(), &name, state, (t(lang, "about_app"), updater::REPOSITORY), taken, mirror)
    }

    fn product_basalt(&mut self, ui: &mut egui::Ui, snap: &Snapshot, taken: f32, mirror: bool) {
        let lang = self.lang;
        let version = self.basalt_version(snap).map(versions::label).unwrap_or_default();
        let state = match (self.versions.active(), self.basalt_news(snap)) {
            (Some(a), _) => (format!("{} {:.0} %", t(lang, "ver_installing_short"), a.fraction() * 100.0), fg2()),
            (_, Some((v, _))) => (format!("{} {}", t(lang, "upd_new"), versions::label(v)), orange()),
            _ if version.is_empty() || self.versions.state().releases.is_empty() => (String::new(), fg3()),
            _ => (t(lang, "upd_to_date").into(), fg3()),
        };
        let name = format!("Basalt {version}");
        self.product(ui, self.basalt_icon.as_ref(), name.trim_end(), state, (t(lang, "about_basalt"), "https://basaltllm.com"), taken, mirror)
    }

    /// Where Basalt and the model are, and the first installation. Returns whether the buttons for the models and for that
    /// installation were clicked.
    fn install_paths(&mut self, ui: &mut egui::Ui) -> (bool, bool) {
        let lang = self.lang;
        let models = match self.catalog.active() {
            Some(a) => format!("{} {:.0} %", t(lang, "upd_downloading"), a.fraction() * 100.0),
            None => t(lang, "models_open").to_string(),
        };
        let e = self.paths_being_typed();
        path_field(ui, lang, "basalt_dir", &mut e.basalt_dir, true, None);
        ui.add_space(8.0);
        let models = path_field(ui, lang, "model", &mut e.model, false, Some(&models));
        if !versions::SUPPORTED {
            return (models, false);
        }
        ui.add_space(8.0);
        self.marks.push(ui.cursor().top());
        let setup = heading(ui, t(lang, "sec_setup"), Some(t(lang, "setup_open")));
        ui.with_layout(Layout::top_down(Align::Min), |ui| ui.label(RichText::new(t(lang, "setup_open_hint")).size(12.0).color(fg3())));
        (models, setup)
    }

    fn paths_being_typed(&mut self) -> &mut EditPaths {
        let cfg = &self.cfg;
        self.edit.get_or_insert_with(|| EditPaths { basalt_dir: cfg.basalt_dir.clone(), model: cfg.model.clone(), log_dir: cfg.log_dir.clone() })
    }

    /// The logs and what was found in the folders.
    fn install_state(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let lang = self.lang;
        let e = self.paths_being_typed();
        if path_field(ui, lang, "log_dir", &mut e.log_dir, true, Some(t(lang, "open"))) {
            let dir = self.cfg.log_dir();
            let _ = std::fs::create_dir_all(&dir);
            platform::open(&dir.to_string_lossy());
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.set_min_height(26.0); // as tall as the heading beside it, which has a button
            ui.label(RichText::new(t(lang, "sec_state")).size(12.5).color(fg2()));
        });
        // (the columns justify their text, and a long path left the words before it full of gaps)
        ui.with_layout(Layout::top_down(Align::Min), |ui| match (&snap.probe, snap.probing) {
            (_, true) => {
                ui.label(RichText::new(t(lang, "checking")).size(12.5).color(fg2()));
            }
            (Some(p), false) => {
                for pr in &snap.problems {
                    ui.add(egui::Label::new(RichText::new(format!("• {pr}")).size(12.0).color(error_color())).wrap());
                }
                if snap.problems.is_empty() {
                    ui.label(RichText::new(t(lang, "all_ok")).size(12.5).color(orange()));
                    let exe = p.executable.as_ref().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| t(lang, "not_found").into());
                    ui.add(egui::Label::new(RichText::new(exe).monospace().size(11.0).color(fg3())).truncate());
                }
            }
            _ => {}
        });
        if platform::offers(Shortcut::StartMenu) {
            // in line with the first installation, if there is room
            self.line_up(ui, 0);
            heading(ui, t(lang, "sec_shortcuts"), None);
            ui.horizontal(|ui| {
                if platform::offers(Shortcut::Desktop) {
                    self.shortcut_box(ui, Shortcut::Desktop, "short_desktop");
                    ui.add_space(12.0);
                }
                self.shortcut_box(ui, Shortcut::StartMenu, "short_start");
            });
        }
    }

    /// A shortcut to Magma that is made or taken away at once.
    fn shortcut_box(&mut self, ui: &mut egui::Ui, place: Shortcut, key: &str) {
        let mut on = platform::has_shortcut(place);
        if ui.checkbox(&mut on, RichText::new(self.t(key)).size(13.0).color(fg())).on_hover_text(self.t(&format!("{key}_hint"))).clicked() {
            self.save_error = platform::set_shortcut(place, on).err().map(|e| format!("{}: {e}", self.t("short_failed")));
        }
    }

    /// The last line of the tab: saving the paths.
    fn save_paths(&mut self, ui: &mut egui::Ui, snap: &Snapshot, end: f32) {
        const H: f32 = 30.0;
        let lang = self.lang;
        ui.add_space((end - H - 2.0 - ui.cursor().top()).max(8.0));
        let e = self.paths_being_typed();
        let (dir, model, logs) = (e.basalt_dir.trim().to_string(), e.model.trim().to_string(), e.log_dir.trim().to_string());
        let dirty = dir != self.cfg.basalt_dir || model != self.cfg.model || logs != self.cfg.log_dir;
        let mut save = false;
        let locked = install_locked(snap);
        let row = Vec2::new(ui.available_width(), H);
        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
            ui.allocate_ui(Vec2::new(140.0, H), |ui| {
                save = tall_button(ui, t(lang, "save"), true, dirty && !locked, H).clicked();
            });
            if locked {
                ui.label(RichText::new(t(lang, "install_locked")).size(11.5).color(fg3()));
            }
        });
        if save {
            self.edit = None;
            if dir != self.cfg.basalt_dir {
                let dir = PathBuf::from(&dir);
                let runtime = versions::Env::of(&self.cfg).runtime(&self.cfg, &dir).unwrap_or_default();
                self.cfg.use_install(&dir, &runtime);
            }
            self.cfg.log_dir = logs;
            if model != self.cfg.model {
                let pack = crate::memory::read_pack(std::path::Path::new(&model));
                self.switch_model(&model, pack.as_ref(), snap);
            } else {
                self.save();
                self.ctrl.send(Cmd::Probe);
            }
        }
    }
}

/// Basalt keeps the installation busy. A server that Magma could not verify and did not start does not: the way out may be
/// precisely another folder. Nothing of Magma's may be under way then either (a start asked for; a stop or a test are
/// phases of their own).
fn install_locked(snap: &Snapshot) -> bool {
    snap.phase.active() && !(snap.foreign() && !snap.asked)
}

/// A name with, at the other end, a button of its own. Returns whether it was clicked.
fn heading(ui: &mut egui::Ui, name: &str, button: Option<&str>) -> bool {
    let row = Vec2::new(ui.available_width(), 26.0);
    ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(26.0);
        ui.label(RichText::new(name).size(12.5).color(fg2()));
        let Some(text) = button else { return false };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| small_button(ui, text, true).clicked()).inner
    })
    .inner
}

/// Name of a path with, at the other end, a button of its own; under it, the path and the button to choose another.
/// Returns whether the first button was clicked.
fn path_field(ui: &mut egui::Ui, lang: Lang, label: &str, value: &mut String, folder: bool, button: Option<&str>) -> bool {
    let row = Vec2::new(ui.available_width(), 26.0);
    let clicked = heading(ui, t(lang, label), button);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        if small_button(ui, t(lang, "choose"), true).clicked() {
            let dialog = rfd::FileDialog::new();
            let picked = if folder { dialog.pick_folder() } else { dialog.add_filter("Basalt", &["basalt"]).pick_file() };
            if let Some(p) = picked {
                *value = p.to_string_lossy().to_string();
            }
        }
        ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
    });
    clicked
}

/// Slider, value and, if the limit can be calculated (`can_auto`), the button that goes back to the recommended one, `best`.
/// Returns whether it changed.
fn limit_row(ui: &mut egui::Ui, lang: Lang, o: &mut config::LaunchOption, stops: &[u64], can_auto: bool, best: Option<u64>) -> bool {
    const BOX: f32 = 84.0;
    const AUTO: f32 = 104.0;
    let auto = can_auto && !o.fixed_limit;
    let now = o.limit.trim().parse().unwrap_or(stops[stops.len() - 1]);
    let rest = can_auto.then(|| best.unwrap_or(now));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        // empty: the recommended one, where the knob rests
        let set = if auto { String::new() } else { now.to_string() };
        // (what is being dragged is only set when it is released)
        let dragging = ui.make_persistent_id(("limit", &o.key));
        let mut limit = ui.data_mut(|d| d.remove_temp(dragging)).unwrap_or_else(|| set.clone());
        let width = ui.available_width() - BOX - 8.0 - if can_auto { AUTO + 8.0 } else { 0.0 };
        let key = format!("limit-{}", o.key);
        let mut new = slider(ui, &key, &mut limit, &Scale::Stops(stops), rest, width, true);
        new |= amount_box(ui, lang, &key, &mut limit, "tokens", can_auto.then_some("Auto"), Vec2::new(BOX, 26.0), true);
        if can_auto {
            let text = match rest {
                Some(r) if auto => format!("Auto ({})", short_tokens(&r.to_string())),
                _ => "Auto".into(),
            };
            let place = ui.allocate_ui_with_layout(Vec2::new(AUTO, 26.0), Layout::right_to_left(Align::Center), |ui| chip(ui, &text, auto));
            if place.inner.clicked() && !auto {
                limit.clear();
                new = true;
            }
        }
        if new {
            o.set_limit(&limit, stops);
        } else if limit != set {
            ui.data_mut(|d| d.insert_temp(dragging, limit));
        }
        new
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton};

    /// Another installation folder can be saved while only a server that Magma could not verify answers, and only then.
    #[test]
    fn the_installation_is_free_beside_a_foreign_server() {
        use crate::controller::server::{Identity, Server};
        let snap = |phase, identity, managed_child, asked| Snapshot {
            phase,
            server: Server { identity, managed_child, ..Default::default() },
            asked,
            ..Default::default()
        };
        for phase in [Phase::Starting, Phase::Running, Phase::Idle] {
            assert!(!install_locked(&snap(phase, Identity::Unverified, false, false)), "{phase:?}");
            assert!(install_locked(&snap(phase, Identity::Unverified, false, true)), "a start asked for: {phase:?}");
            assert!(install_locked(&snap(phase, Identity::Unverified, true, false)), "Magma's own child: {phase:?}");
            assert!(install_locked(&snap(phase, Identity::Verified, false, false)), "the configured Basalt: {phase:?}");
            assert!(install_locked(&snap(phase, Identity::Pending, true, false)), "still finding out: {phase:?}");
        }
        for phase in [Phase::Stopping, Phase::Testing] {
            assert!(install_locked(&snap(phase, Identity::Unverified, false, false)), "{phase:?}");
        }
        for phase in [Phase::Stopped, Phase::Error] {
            assert!(!install_locked(&snap(phase, Identity::Offline, false, false)), "{phase:?}");
        }
    }

    #[test]
    fn the_limit_with_the_mouse_and_the_keyboard() {
        const WIDTH: f32 = 520.0;
        let ctx = egui::Context::default();
        crate::ui::load_fonts(&ctx, 0);
        let mut o = Config::default().option("context").unwrap().clone();
        (o.value, o.limit, o.fixed_limit) = ("65536".into(), "131072".into(), false);
        let stops = o.limit_stops(1_048_576);
        let mut time = 0.0;
        let mut frame = |o: &mut config::LaunchOption, events: Vec<Event>| {
            time += 0.05;
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(WIDTH, 60.0)));
            let input = egui::RawInput { screen_rect, time: Some(time), events, ..Default::default() };
            let mut changed = false;
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| changed |= limit_row(ui, Lang::En, o, &stops, true, Some(131_072)));
            });
            changed
        };
        let at = |x: f32| egui::pos2(x, 14.0);
        let button = |x: f32, pressed: bool| vec![Event::PointerMoved(at(x)), Event::PointerButton { pos: at(x), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
        // the bar: from 8 to the box, the button and their gaps
        let bar = |t: f32| 8.0 + (WIDTH - 84.0 - 8.0 - 104.0 - 8.0 - 16.0) * t;
        frame(&mut o, vec![]);
        // dragged: set when it is released, also if the last movement came before
        frame(&mut o, button(bar(0.25), true));
        assert!(!frame(&mut o, vec![Event::PointerMoved(at(bar(0.4)))]));
        assert!(!frame(&mut o, vec![Event::PointerMoved(at(bar(0.5)))]) && !o.fixed_limit);
        assert!(frame(&mut o, button(bar(0.5), false)));
        assert_eq!((o.limit.as_str(), o.fixed_limit), ("262144", true));
        // typed
        frame(&mut o, button(WIDTH - 104.0 - 8.0 - 42.0, true));
        frame(&mut o, button(WIDTH - 104.0 - 8.0 - 42.0, false));
        frame(&mut o, vec![]);
        frame(&mut o, vec![Event::Text("200K".into())]);
        let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let changed = frame(&mut o, vec![enter]) | frame(&mut o, vec![]);
        assert!(changed && o.limit == "204800" && o.fixed_limit, "{}", o.limit);
        // and back to the recommended one
        frame(&mut o, button(WIDTH - 20.0, true));
        assert!(frame(&mut o, button(WIDTH - 20.0, false)) && !o.fixed_limit);
    }
}
