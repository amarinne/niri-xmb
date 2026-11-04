//! Command bar, navigation, actions, and section layout.

use crate::focus::{FocusPosition, FocusRegion, paint_focus_ring};
use crate::live::StudioInputState;
use crate::*;
use eframe::egui;
use egui::{Align, Align2, Color32, Layout, ScrollArea, Sense, Stroke, Ui, Vec2};

/// A key name in a keycap frame for the hint bar.
fn keycap(ui: &mut Ui, label: &str) {
    egui::Frame::new()
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(4.0)
        .inner_margin(egui::Margin {
            left: 6,
            right: 6,
            top: 1,
            bottom: 1,
        })
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(10.5).monospace().color(TEXT));
        });
}

/// Action-bar label for the standalone daemon restart (D9): a running
/// daemon is restarted, a missing one is started by the same command.
fn restart_daemon_label(running: bool) -> &'static str {
    if running {
        "Restart daemon"
    } else {
        "Start daemon"
    }
}

impl StudioApp {
    pub(crate) fn command_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("command-bar")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                let wide = ui.available_width() >= 760.0;
                if wide {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("niri-xmb").size(15.0).strong());
                        ui.label(RichText::new("Config").size(10.5).color(TEXT_DIM));
                        ui.add_space(8.0);
                        let path_width = (ui.available_width() - 390.0).clamp(140.0, 620.0);
                        let path = ui.add(
                            egui::TextEdit::singleline(&mut self.config_path)
                                .desired_width(path_width)
                                .hint_text("~/.config/niri-xmb/config.toml"),
                        );
                        self.chrome_stops.push((path.id, path.rect));
                        let load = tt(ui.button("Load"), "ui.action.load");
                        self.chrome_stops.push((load.id, load.rect));
                        if load.clicked() {
                            self.load();
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("niri-xmb").size(15.0).strong());
                    });
                    ui.horizontal(|ui| {
                        let path_width = (ui.available_width() - 58.0).max(80.0);
                        let path = ui.add(
                            egui::TextEdit::singleline(&mut self.config_path)
                                .desired_width(path_width)
                                .hint_text("~/.config/niri-xmb/config.toml"),
                        );
                        self.chrome_stops.push((path.id, path.rect));
                        let load = tt(ui.button("Load"), "ui.action.load");
                        self.chrome_stops.push((load.id, load.rect));
                        if load.clicked() {
                            self.load();
                        }
                    });
                }
            });
    }

    /// Bottom bar, shown only when the window is too narrow for the sidebar.
    /// It carries the same controls as the sidebar footer, in one row.
    pub(crate) fn action_bar(&mut self, ctx: &egui::Context, wide: bool) {
        if wide {
            return;
        }
        egui::TopBottomPanel::bottom("action-bar")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    self.action_status(ui);
                    self.history_and_changes(ui);
                    ui.separator();
                    self.apply_mode_switch(ui, 78.0);
                    self.save_control(ui, 70.0);
                    self.restart_control(ui, 70.0);
                });
            });
    }

    /// Sidebar footer: status line, undo/redo + Changes, one Manual / Hot save
    /// switch, and the Save button only while saving is manual. Pinned to the
    /// bottom of the rail so the content area keeps its height.
    fn sidebar_actions(&mut self, ui: &mut Ui) {
        egui::Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    self.action_status(ui);
                    ui.add_space(6.0);
                    self.history_and_changes(ui);
                    ui.add_space(8.0);
                    ui.label(RichText::new("Save mode").size(10.0).color(TEXT_DIM));
                    let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                    self.apply_mode_switch(ui, half);
                    ui.add_space(4.0);
                    let width = ui.available_width();
                    self.save_control(ui, width);
                    ui.add_space(4.0);
                    self.restart_control(ui, width);
                });
            });
    }

    /// Status line: pending count, invalid-field count, or "All saved",
    /// coloured to match. One text, no extra indicator.
    fn action_status(&mut self, ui: &mut Ui) {
        let (text, color) = if !self.error.is_empty() || !self.field_errors.is_empty() {
            (format!("{} to fix", self.field_errors.len().max(1)), ERROR)
        } else if let n @ 1.. = self.pending_count() {
            (format!("{n} unsaved"), WARN)
        } else {
            ("All saved".to_string(), OK)
        };
        ui.label(RichText::new(text).size(11.5).color(color));
    }

    fn pending_count(&mut self) -> usize {
        let patch = self.patch().clone();
        let theme = self.theme_patch().clone();
        patch.set.len() + patch.remove.len() + theme.set.len() + theme.remove.len()
    }

    fn history_and_changes(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            // Three controls must fit the 184 px rail without widening it.
            ui.spacing_mut().item_spacing.x = 4.0;
            let can_undo = !self.history_undo.is_empty();
            let can_redo = !self.history_redo.is_empty();
            let undo = history_icon_button(ui, can_undo, false, "ui.action.undo");
            self.chrome_stops.push((undo.id, undo.rect));
            if undo.clicked() {
                self.undo();
            }
            let redo = history_icon_button(ui, can_redo, true, "ui.action.redo");
            self.chrome_stops.push((redo.id, redo.rect));
            if redo.clicked() {
                self.redo();
            }
            let changes = tt(
                ui.selectable_label(self.show_changes, "Changes"),
                "ui.action.changes",
            );
            self.chrome_stops.push((changes.id, changes.rect));
            if changes.clicked() {
                self.show_changes = !self.show_changes;
            }
        });
    }

    /// Manual and Hot save are alternatives, so they are one two-way switch.
    /// The choice is stored and survives a restart. Switching to Hot save
    /// applies the edits that are already pending.
    fn apply_mode_switch(&mut self, ui: &mut Ui, width: f32) {
        let before = self.hot_save;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (hot, label, hover) in [
                (false, "Manual", "Edits wait until you press Save (Ctrl+S)."),
                (
                    true,
                    "Hot save",
                    "Save and restart automatically after each valid edit.",
                ),
            ] {
                let button = egui::Button::selectable(self.hot_save == hot, label);
                let mode = ui.add_sized([width, 22.0], button).on_hover_text(hover);
                self.chrome_stops.push((mode.id, mode.rect));
                if mode.clicked() {
                    self.hot_save = hot;
                }
            }
        });
        if self.hot_save != before {
            prefs::store_hot_save(self.hot_save);
            if self.hot_save && self.dirty() && self.field_errors.is_empty() {
                self.save(true);
            }
        }
    }

    /// Restart the daemon from the config file on disk, without saving.
    /// Reads "Start daemon" while no daemon answers the control socket.
    fn restart_control(&mut self, ui: &mut Ui, width: f32) {
        let running = self
            .live
            .lock()
            .map(|live| live.daemon_running())
            .unwrap_or(true);
        let label = if self.restart_in_flight {
            "Restarting…"
        } else {
            restart_daemon_label(running)
        };
        let busy = self.save_in_flight || self.restart_in_flight;
        let restart = tt(
            ui.add_enabled(
                !busy,
                egui::Button::new(label).min_size(Vec2::new(width, 28.0)),
            ),
            "ui.action.restart_daemon",
        );
        self.chrome_stops.push((restart.id, restart.rect));
        if restart.clicked() {
            self.restart_daemon();
        }
    }

    /// Save button in Manual mode; a short note in Hot save mode, where the
    /// button would only duplicate what happens on every edit.
    fn save_control(&mut self, ui: &mut Ui, width: f32) {
        if self.hot_save {
            ui.add_sized(
                [width, 28.0],
                egui::Label::new(
                    RichText::new("Saves after every valid edit")
                        .size(10.5)
                        .color(TEXT_DIM),
                )
                .wrap(),
            );
            return;
        }
        let dirty = self.dirty() && self.field_errors.is_empty();
        let save = egui::Button::new(RichText::new("Save & Restart").strong().color(if dirty {
            Color32::WHITE
        } else {
            TEXT_DIM
        }))
        .fill(if dirty {
            ACCENT.gamma_multiply(0.55)
        } else {
            FIELD_BG
        });
        let save_button = tt(
            ui.add_enabled(dirty, save.min_size(Vec2::new(width, 28.0))),
            "ui.action.save_restart",
        );
        self.chrome_stops.push((save_button.id, save_button.rect));
        if save_button.clicked() {
            self.save(true);
        }
    }

    /// F10 main menu rows with their enablement. Labels and enablement mirror
    /// the sidebar controls exactly, so the menu never offers what a button
    /// would refuse.
    fn menu_items(&self) -> Vec<(String, bool)> {
        let busy = self.save_in_flight || self.restart_in_flight;
        let running = self
            .live
            .lock()
            .map(|live| live.daemon_running())
            .unwrap_or(true);
        let restart = if self.restart_in_flight {
            "Restarting…".to_string()
        } else {
            restart_daemon_label(running).to_string()
        };
        vec![
            (
                "Save & Restart".to_string(),
                self.dirty() && self.field_errors.is_empty(),
            ),
            ("Undo".to_string(), !self.history_undo.is_empty()),
            ("Redo".to_string(), !self.history_redo.is_empty()),
            (restart, !busy),
            ("Changes…".to_string(), true),
        ]
    }

    /// Toggle the menu. Opening selects the first enabled row.
    pub(crate) fn toggle_menu(&mut self) {
        self.show_menu = !self.show_menu;
        if self.show_menu {
            let items = self.menu_items();
            self.menu_index = items.iter().position(|(_, enabled)| *enabled).unwrap_or(0);
        }
    }

    /// Move the menu selection over enabled rows, wrapping at the ends.
    pub(crate) fn menu_move(&mut self, delta: isize) {
        let items = self.menu_items();
        if items.iter().all(|(_, enabled)| !enabled) {
            return;
        }
        let len = items.len() as isize;
        let mut index = self.menu_index as isize;
        for _ in 0..items.len() {
            index = (index + delta).rem_euclid(len);
            if items[index as usize].1 {
                self.menu_index = index as usize;
                return;
            }
        }
    }

    /// Run the selected menu row, then close the menu.
    pub(crate) fn menu_activate(&mut self) {
        match self.menu_index {
            0 => self.save(true),
            1 => self.undo(),
            2 => self.redo(),
            3 => self.restart_daemon(),
            _ => self.show_changes = true,
        }
        self.show_menu = false;
    }

    /// The F10 main menu. It floats over the content; a click outside closes
    /// it, using last frame's rect so the opening click never counts.
    pub(crate) fn main_menu(&mut self, ctx: &egui::Context) {
        if !self.show_menu {
            return;
        }
        if ctx.input(|input| {
            input.pointer.primary_clicked()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !self.menu_rect.contains(pos))
        }) {
            self.show_menu = false;
            return;
        }
        // The model may have changed while the menu stood open; keep the
        // selection on an enabled row.
        let items = self.menu_items();
        if items
            .get(self.menu_index)
            .is_none_or(|(_, enabled)| !enabled)
            && let Some(first) = items.iter().position(|(_, enabled)| *enabled)
        {
            self.menu_index = first;
        }
        let response = egui::Window::new("main-menu")
            .anchor(Align2::CENTER_TOP, [0.0, 8.0])
            .resizable(false)
            .collapsible(false)
            .title_bar(false)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(6)),
            )
            .show(ctx, |ui| {
                ui.set_min_width(220.0);
                for (index, (label, enabled)) in items.iter().enumerate() {
                    let row = ui
                        .add_enabled_ui(*enabled, |ui| {
                            ui.selectable_label(self.menu_index == index, label.as_str())
                        })
                        .inner;
                    if row.hovered() {
                        self.menu_index = index;
                    }
                    if row.clicked() {
                        self.menu_index = index;
                        self.menu_activate();
                    }
                }
            });
        if let Some(response) = response {
            self.menu_rect = response.response.rect;
        }
    }

    /// Hint bar state: the input mode plus key/verb pairs. Pure over app
    /// state so headless probes assert it without rendering.
    pub(crate) fn hint_state(&self) -> (String, Vec<(String, String)>) {
        if self.show_menu {
            return (
                "Menu".to_string(),
                vec![
                    ("Arrows".to_string(), "move".to_string()),
                    ("Enter".to_string(), "run".to_string()),
                    ("Esc".to_string(), "close".to_string()),
                ],
            );
        }
        if self.colour_edit.is_some() {
            return (
                "Colour".to_string(),
                vec![
                    ("Up/Down".to_string(), "row".to_string()),
                    ("Left/Right".to_string(), "change".to_string()),
                    ("Enter".to_string(), "pick swatch".to_string()),
                    ("F9".to_string(), "done".to_string()),
                ],
            );
        }
        if self.osk.is_some() {
            return (
                "Keyboard".to_string(),
                vec![
                    ("Arrows".to_string(), "move".to_string()),
                    ("Enter".to_string(), "type".to_string()),
                    ("F9".to_string(), "done".to_string()),
                    ("Esc".to_string(), "close".to_string()),
                ],
            );
        }
        // Native focus wins over a suspended engine: while editing, Tab
        // chains fields and Esc leaves the field, whatever the engine holds.
        if self.native_focused {
            return (
                "Focus".to_string(),
                vec![
                    ("Tab".to_string(), "next".to_string()),
                    ("Esc".to_string(), "release".to_string()),
                ],
            );
        }
        if let Some(FocusPosition(region, _)) = self.focus.current() {
            let (mode, verb) = match region {
                FocusRegion::NavRail => ("Sections", "switch"),
                FocusRegion::ControllerTabs => ("Tabs", "switch"),
                FocusRegion::Situations => ("Situations", "switch"),
                FocusRegion::Callouts => ("Buttons", "edit"),
                FocusRegion::Grid => ("Grid", "edit"),
                FocusRegion::Dock => ("Dock", "assign"),
                FocusRegion::Content => ("Content", "edit"),
            };
            let back = if self.buttons.dock_target().is_some() {
                "close dock"
            } else if self.buttons.adding_hold {
                "cancel hold"
            } else {
                "pointer"
            };
            return (
                mode.to_string(),
                vec![
                    ("Arrows".to_string(), "move".to_string()),
                    ("Enter".to_string(), verb.to_string()),
                    ("Tab".to_string(), "next region".to_string()),
                    ("Esc".to_string(), back.to_string()),
                ],
            );
        }
        (
            "Pointer".to_string(),
            vec![
                ("Tab".to_string(), "keyboard".to_string()),
                ("F10".to_string(), "menu".to_string()),
            ],
        )
    }

    /// Slim bar under everything: the input mode plus keycap hints. Key
    /// names are words because the studio font has no arrow glyphs.
    pub(crate) fn hint_bar(&self, ctx: &egui::Context) {
        let (mode, hints) = self.hint_state();
        egui::TopBottomPanel::bottom("hint-bar")
            .frame(egui::Frame::new().fill(PANEL).inner_margin(egui::Margin {
                left: 12,
                right: 12,
                top: 3,
                bottom: 3,
            }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(mode).size(10.5).strong().color(TEXT_MUTED));
                    ui.add_space(8.0);
                    for (key, verb) in &hints {
                        keycap(ui, key);
                        ui.label(RichText::new(verb).size(10.5).color(TEXT_DIM));
                        ui.add_space(8.0);
                    }
                });
            });
    }

    /// Pending changes as a popover beside the sidebar footer. It floats over
    /// the content instead of taking a dock, and it re-validates with the
    /// daemon whenever the edits change.
    pub(crate) fn changes_popover(&mut self, ctx: &egui::Context, wide: bool) {
        if !self.show_changes {
            return;
        }
        let patch = self.patch().clone();
        let theme_patch = self.theme_patch().clone();
        let key = format!("{}\n{}", patch.to_json(), theme_patch.to_json());
        let settled = !ctx.input(|input| input.pointer.any_down());
        if settled && self.checked_patch != key {
            self.validate();
            self.checked_patch = key;
        }
        let mut rows = changes::change_rows(&self.loaded, &patch, "config.toml");
        rows.extend(changes::change_rows(
            &self.theme_baseline(),
            &theme_patch,
            self.theme_file
                .as_ref()
                .map_or("theme file", |theme| theme.label.as_str()),
        ));
        let offset = if wide { [192.0, -8.0] } else { [8.0, -48.0] };
        let max_list = (ctx.screen_rect().height() * 0.5).max(120.0);
        let mut open = true;
        egui::Window::new("Pending changes")
            .anchor(Align2::LEFT_BOTTOM, offset)
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .min_width(400.0)
            .max_width(400.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Pending changes").size(12.0).strong());
                    ui.label(
                        RichText::new(rows.len().to_string())
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close = ui.small_button("Close");
                        self.chrome_stops.push((close.id, close.rect));
                        if close.clicked() {
                            open = false;
                        }
                    });
                });
                if !self.migration_notes.is_empty() {
                    let notes = self.migration_notes.clone();
                    let mut revert = false;
                    egui::Frame::new()
                        .fill(FIELD_BG)
                        .stroke(Stroke::new(1.0_f32, BORDER))
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Updated {} controller settings",
                                        notes.len()
                                    ))
                                    .size(10.5)
                                    .strong(),
                                );
                                let revert_button = ui.small_button("Revert");
                                self.chrome_stops
                                    .push((revert_button.id, revert_button.rect));
                                if revert_button.clicked() {
                                    revert = true;
                                }
                            });
                            for note in &notes {
                                ui.label(
                                    RichText::new(format!("· {note}"))
                                        .size(9.5)
                                        .color(TEXT_MUTED),
                                );
                            }
                        });
                    ui.add_space(4.0);
                    if revert {
                        self.revert_migration();
                    }
                }
                if rows.is_empty() {
                    ui.label(RichText::new("Nothing to save.").color(TEXT_DIM));
                } else {
                    let (text, color) = if self.error.is_empty() {
                        ("Valid, ready to save".to_string(), OK)
                    } else {
                        (self.error.lines().next().unwrap_or("").to_string(), ERROR)
                    };
                    ui.add(egui::Label::new(RichText::new(text).size(10.5).color(color)).wrap());
                    ui.add_space(4.0);
                    ScrollArea::vertical()
                        .id_salt("patch-paths")
                        .max_height(max_list)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let mut last_file: Option<&str> = None;
                            for row in &rows {
                                if last_file != Some(row.file.as_str()) {
                                    if last_file.is_some() {
                                        ui.add_space(6.0);
                                    }
                                    ui.label(
                                        RichText::new(&row.file)
                                            .monospace()
                                            .size(9.5)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.add_space(2.0);
                                    last_file = Some(row.file.as_str());
                                }
                                change_row(ui, row);
                            }
                        });
                    ui.add_space(4.0);
                    self.open_actions(ui);
                }
            });
        if !open {
            self.show_changes = false;
        }
    }

    /// Open the validated candidate or the live file in the default editor, or
    /// the config folder in the file manager.
    fn open_actions(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let open_preview = ui
                .small_button("Open preview")
                .on_hover_text("Open the TOML as it will be saved in your default text editor.");
            self.chrome_stops.push((open_preview.id, open_preview.rect));
            if open_preview.clicked() {
                if self.candidate.is_empty() {
                    self.validate();
                }
                let path = changes::preview_path();
                let result = std::fs::write(&path, &self.candidate)
                    .map_err(|error| format!("{}: {error}", path.display()))
                    .and_then(|()| changes::open_external(&path));
                if let Err(error) = result {
                    self.error = error;
                }
            }
            let open_config = ui
                .small_button("Open config")
                .on_hover_text("Open the saved config file in your default text editor.");
            self.chrome_stops.push((open_config.id, open_config.rect));
            if open_config.clicked()
                && let Err(error) = changes::open_external(&expand_home(&self.config_path))
            {
                self.error = error;
            }
            let show_folder = ui
                .small_button("Show folder")
                .on_hover_text("Open the config folder in your file manager.");
            self.chrome_stops.push((show_folder.id, show_folder.rect));
            if show_folder.clicked()
                && let Some(folder) = expand_home(&self.config_path).parent()
                && let Err(error) = changes::open_external(folder)
            {
                self.error = error;
            }
        });
    }

    pub(crate) fn nav_rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("nav-rail")
            .exact_width(184.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(10, 12))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                    ui.painter().rect_filled(rect, 2.0, ACCENT);
                    ui.label(RichText::new("niri-xmb").size(16.0).strong());
                });
                ui.label(RichText::new("Config studio").size(10.5).color(TEXT_DIM));
                ui.add_space(14.0);
                self.focus
                    .register(FocusRegion::NavRail, Section::ALL.len());
                for (index, (section, label)) in Section::ALL.into_iter().enumerate() {
                    let response = nav_item(ui, self.section == section, label);
                    if self.focus.focused(FocusRegion::NavRail, index) {
                        paint_focus_ring(ui, response.rect);
                    }
                    if response.clicked() {
                        self.focus.focus(FocusRegion::NavRail, index);
                        self.select_section(section);
                    }
                    ui.add_space(2.0);
                }
                // Push the actions card to the bottom of the rail. Its height
                // is measured the frame before, so the spacer follows it.
                let height_id = ui.id().with("actions-height");
                let height: f32 = ui.data(|data| data.get_temp(height_id)).unwrap_or(150.0);
                ui.add_space((ui.available_height() - height).max(8.0));
                let top = ui.cursor().min.y;
                self.sidebar_actions(ui);
                let used = ui.cursor().min.y - top;
                if (used - height).abs() > 0.5 {
                    ui.data_mut(|data| data.insert_temp(height_id, used));
                    ui.ctx().request_repaint();
                }
            });
    }

    pub(crate) fn nav_strip(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("nav-strip")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    self.focus
                        .register(FocusRegion::NavRail, Section::ALL.len());
                    for (index, (section, label)) in Section::ALL.into_iter().enumerate() {
                        let response = ui.selectable_label(self.section == section, label);
                        if self.focus.focused(FocusRegion::NavRail, index) {
                            paint_focus_ring(ui, response.rect);
                        }
                        if response.clicked() {
                            self.focus.focus(FocusRegion::NavRail, index);
                            self.select_section(section);
                        }
                    }
                });
            });
    }

    fn error_banner(&mut self, ui: &mut Ui) {
        if self.error.is_empty() {
            return;
        }
        egui::Frame::new()
            .fill(Color32::from_rgb(44, 25, 28))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(94, 44, 50)))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Error").strong().color(ERROR));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let dismiss = tt(ui.small_button("Dismiss"), "ui.action.dismiss");
                        // Chrome, not page: a banner stop at index 0 would
                        // shift every page stop while an error is showing.
                        self.chrome_stops.push((dismiss.id, dismiss.rect));
                        if dismiss.clicked() {
                            self.error.clear();
                        }
                    });
                });
                ui.label(
                    RichText::new(&self.error)
                        .size(11.5)
                        .color(Color32::from_rgb(240, 190, 190)),
                );
            });
        ui.add_space(8.0);
    }

    /// D9 banner: names why pad input cannot reach the studio. Skips the
    /// dead-daemon note while the studio itself is restarting the daemon.
    fn input_banner(&mut self, ui: &mut Ui) {
        let state = self
            .live
            .lock()
            .map(|live| live.studio_input_state())
            .unwrap_or(StudioInputState::Ok);
        if state == StudioInputState::Ok {
            return;
        }
        if state == StudioInputState::DaemonDown && (self.save_in_flight || self.restart_in_flight)
        {
            return;
        }
        let title = if state == StudioInputState::DaemonDown && self.takeover.is_active() {
            "Fallback controller input"
        } else {
            "No controller input"
        };
        let body = match state {
            StudioInputState::Ok => return,
            StudioInputState::DaemonDown => {
                if let Some(name) = self.takeover.active_name() {
                    let display = self.takeover.active_display().unwrap_or("unknown device");
                    format!(
                        "Daemon not running. Driving the studio from {name} ({display}). \
                         D-pad moves, A confirms, B goes back, Start opens the menu."
                    )
                } else if let Some(error) = self.takeover.last_error() {
                    format!("Daemon not running. Fallback input failed: {error}")
                } else {
                    "Daemon not running. Controller input is unavailable until it starts."
                        .to_string()
                }
            }
            StudioInputState::GamepadOff => {
                "Gamepad input is off in the daemon. Turn on Enabled on the Device tab, then save."
                    .to_string()
            }
            StudioInputState::NoReader => {
                "A controller is connected, but the daemon opened no reader for it.".to_string()
            }
        };
        egui::Frame::new()
            .fill(Color32::from_rgb(44, 36, 22))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(94, 74, 40)))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(title).strong().color(WARN));
                ui.label(
                    RichText::new(body)
                        .size(11.5)
                        .color(Color32::from_rgb(240, 214, 170)),
                );
            });
        ui.add_space(8.0);
    }

    pub(crate) fn content(&mut self, ctx: &egui::Context) {
        self.content_focus.clear();
        self.text_stops.clear();
        self.colour_stops.clear();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                self.error_banner(ui);
                self.input_banner(ui);
                // Page keys scroll the content: no text edit in the studio
                // uses them, so they always mean scroll.
                let page = (self.content_visible_height - 64.0).max(120.0);
                // ScrollArea negates programmatic deltas at its sink, so
                // PageDown (offset grows) passes a negative delta.
                let scroll_delta = ui.input(|input| {
                    if input.key_pressed(egui::Key::PageDown) {
                        -page
                    } else if input.key_pressed(egui::Key::PageUp) {
                        page
                    } else {
                        0.0
                    }
                });
                let output = ScrollArea::vertical()
                    .id_salt("section-scroll")
                    .scroll_source(egui::containers::scroll_area::ScrollSource {
                        drag: false,
                        ..Default::default()
                    })
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if scroll_delta != 0.0 {
                            ui.scroll_with_delta(egui::Vec2::new(0.0, scroll_delta));
                        }
                        match self.section {
                            Section::Controller => self.controller_section(ui),
                            Section::FlyDigi => {
                                self.flydigi.show(ui, self.hot_save);
                                let stops = std::mem::take(&mut self.flydigi.content_stops);
                                self.content_focus.extend(stops);
                            }
                            Section::Popup => self.popup_section(ui),
                            Section::Keyboard => self.keyboard_section(ui),
                        }
                        ui.add_space(24.0);
                        // The engine's content stop scrolls into view and
                        // rings, unless native focus owns the screen (editing
                        // shows the widget's own focus instead). Chrome stops
                        // are already collected (their panels build first) but
                        // join `content_focus` after this panel; they ring
                        // from `chrome_stops` and never scroll, living
                        // outside the scroll area.
                        if let Some(FocusPosition(FocusRegion::Content, index)) =
                            self.focus.current()
                        {
                            // Chrome stops trail the page stops; they ring
                            // from `chrome_stops` and never scroll, living
                            // outside the scroll area.
                            let page_len = self.content_focus.len();
                            let stop = self
                                .content_focus
                                .get(index)
                                .map(|(_, rect)| (true, *rect))
                                .or_else(|| {
                                    self.chrome_stops
                                        .get(index.wrapping_sub(page_len))
                                        .map(|(_, rect)| (false, *rect))
                                });
                            if let Some((in_page, rect)) = stop {
                                if in_page {
                                    ui.scroll_to_rect(rect, None);
                                }
                                if !self.native_focused {
                                    paint_focus_ring(ui, rect);
                                }
                            }
                        }
                    });
                self.content_scroll_id = Some(output.id);
                self.content_visible_height = output.inner_rect.height();
                self.content_scroll_max =
                    (output.content_size.y - output.inner_rect.height()).max(0.0);
                // Chrome stops join `content_focus` after this panel; the
                // engine counts them now so Tab and arrows can reach them.
                let content_total = self.content_focus.len() + self.chrome_stops.len();
                self.focus.register(FocusRegion::Content, content_total);
            });
    }

    pub(crate) fn section_header(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.section.title()).size(20.0).strong());
            ui.add_space(2.0);
            ui.label(
                RichText::new(self.section.hint())
                    .size(11.0)
                    .color(TEXT_DIM),
            );
        });
        ui.add_space(10.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StudioApp;
    use egui_kittest::Harness;
    use serde_json::json;

    const EXAMPLE_CONFIG: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../config/niri-xmb.toml.example"
    );

    /// Headless studio over a config file. `None` when the daemon binary is
    /// not built, so the caller skips instead of failing.
    fn studio_harness(
        size: [f32; 2],
        config: impl AsRef<std::path::Path>,
    ) -> Option<Harness<'static, StudioApp>> {
        let niri = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/debug/niri-xmb");
        if !niri.is_file() {
            eprintln!("skipping headless studio test: build target/debug/niri-xmb first");
            return None;
        }
        let mut harness = Harness::builder()
            .with_size(size)
            .wgpu()
            .build_eframe(|cc| StudioApp::new(cc, config.as_ref().to_path_buf(), niri));
        harness.step();
        Some(harness)
    }

    #[test]
    fn restart_label_names_start_when_no_daemon_answers() {
        assert_eq!(restart_daemon_label(true), "Restart daemon");
        assert_eq!(restart_daemon_label(false), "Start daemon");
    }

    #[test]
    fn restart_with_an_invalid_config_surfaces_the_validation_error() {
        let Some(mut harness) = studio_harness([1280.0, 900.0], EXAMPLE_CONFIG) else {
            return;
        };
        // The CLI validates before stopping anything, so pointing the studio
        // at a broken file exercises the failure path without touching the
        // live daemon.
        let dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-restart");
        std::fs::create_dir_all(&dir).expect("scratch dir under target/");
        let broken = dir.join("invalid.toml");
        std::fs::write(&broken, "not = [valid toml\n").expect("write broken config");
        {
            let app = harness.state_mut();
            app.config_path = broken.display().to_string();
            app.restart_daemon();
            assert!(app.restart_in_flight);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            {
                let app = harness.state_mut();
                app.poll_restart();
                if !app.restart_in_flight {
                    break;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "restart worker never replied"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let app = harness.state_mut();
        assert!(app.restart_failed);
        assert!(
            app.error.contains("config validation failed"),
            "unexpected restart error: {}",
            app.error
        );
    }

    #[test]
    fn restart_success_clears_only_a_restart_error() {
        let Some(mut harness) = studio_harness([1280.0, 900.0], EXAMPLE_CONFIG) else {
            return;
        };
        let app = harness.state_mut();
        // A validation error from pending edits survives a successful restart.
        app.error = "some field error".to_string();
        app.restart_failed = false;
        app.restart_tx
            .send(json!({"ok": true}))
            .expect("restart channel open");
        app.poll_restart();
        assert_eq!(app.error, "some field error");
        assert!(!app.restart_failed);
        // A failed restart records its error; the next success clears it.
        app.restart_tx
            .send(json!({"ok": false, "error": "daemon did not become ready within 5 seconds"}))
            .expect("restart channel open");
        app.poll_restart();
        assert!(app.restart_failed);
        assert!(!app.error.is_empty());
        app.restart_tx
            .send(json!({"ok": true}))
            .expect("restart channel open");
        app.poll_restart();
        assert!(app.error.is_empty());
        assert!(!app.restart_failed);
    }

    #[test]
    fn layout_edits_gamepad_hints_and_resolves_the_drawing() {
        use crate::controller::Template;
        use crate::live::LiveState;
        let Some(mut harness) = studio_harness([1280.0, 900.0], EXAMPLE_CONFIG) else {
            return;
        };
        let app = harness.state_mut();
        // The Layout switch writes the config model, not a view-local field.
        app.set_hints("playstation");
        assert_eq!(app.model["gamepad"]["hints"], json!("playstation"));
        app.sync_history();
        assert!(app.dirty(), "a Layout pick must be a pending edit");
        // An explicit choice draws that family whatever pad is connected.
        let live = LiveState {
            status: json!({"gamepad": {"hints_resolved": "xbox"}}),
            ..Default::default()
        };
        app.sync_template_from_hints(&live);
        assert_eq!(app.template, Template::Ds4);
        // Auto follows the live pad, Xbox when nothing resolved.
        app.set_hints("auto");
        let live = LiveState {
            status: json!({"gamepad": {"hints_resolved": "nintendo"}}),
            ..Default::default()
        };
        app.sync_template_from_hints(&live);
        assert_eq!(app.template, Template::Switch);
        app.sync_template_from_hints(&LiveState::default());
        assert_eq!(app.template, Template::Xbox);
    }
}
