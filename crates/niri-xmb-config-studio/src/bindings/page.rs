//! Egui page layout and interactions for the Controller › Buttons tab.

use super::*;

impl StudioApp {
    /// Compact device selector at the top of `Controller › Buttons` so Gamepad,
    /// Razer Tartarus Pro, and Logitech B100 Foot Pedal all share the single
    /// input-binding owner page.
    pub(crate) fn buttons_device_strip(
        &mut self,
        ui: &mut Ui,
        left_header: impl FnOnce(&mut Ui),
    ) {
        let group = open_group(ui, "buttons-device", "Input Device", false);
        let width = ui.available_width();
        let resp = ui.allocate_ui_with_layout(
            Vec2::new(width, TOOLBAR_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_size(Vec2::new(width, TOOLBAR_HEIGHT));
                ui.spacing_mut().item_spacing.x = 6.0;
                left_header(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for dev in crate::peripherals::ButtonsDevice::ALL.into_iter().rev() {
                        let active = self.peripherals.device == dev;
                        let btn = chip_button(ui, dev.label(), active);
                        self.note_content(&btn);
                        record_pick_rect(
                            ui.ctx(),
                            match dev {
                                crate::peripherals::ButtonsDevice::Gamepad => "device:gamepad",
                                crate::peripherals::ButtonsDevice::TartarusPro => "device:tartarus",
                                crate::peripherals::ButtonsDevice::FootPedal => "device:pedal",
                            },
                            btn.rect,
                        );
                        if btn.clicked() && self.peripherals.device != dev {
                            self.peripherals.device = dev;
                        }
                    }
                });
            },
        );
        close_group(ui, group, resp.response.rect);
    }

    /// The Buttons tab body. It replaces the old stage-plus-cards layout: the
    /// drawing, the situation switch, one docked editor, and the press-together
    /// row share one card. Nothing floats above the drawing.
    pub(crate) fn buttons_page(&mut self, ui: &mut Ui, live: &GamepadLiveView) {
        begin_page_rects(ui.ctx());
        begin_hover_frame(ui.ctx());
        match self.peripherals.device {
            crate::peripherals::ButtonsDevice::TartarusPro => {
                self.tartarus_buttons_page(ui);
                return;
            }
            crate::peripherals::ButtonsDevice::FootPedal => {
                self.foot_pedal_buttons_page(ui);
                return;
            }
            crate::peripherals::ButtonsDevice::Gamepad => {}
        }
        self.tick_trash_overlay(ui);
        self.tick_stick_menu(ui);
        self.buttons.callout_rects.clear();
        self.buttons.callout_clicked = None;
        if !self.buttons.lines_loaded {
            self.buttons.show_lines = crate::prefs::load_show_lines();
            self.buttons.lines_loaded = true;
        }
        self.buttons
            .refresh_changes(self.template, self.model_revision, &self.model);
        self.buttons_toolbar(ui);
        self.buttons_stage(ui, live);
        self.callout_trash_overlay(ui);
        self.stick_menu_overlay(ui);
        self.callouts_focus_pass(ui);
        if let Some(code) = crate::widgets::take_tag_click(ui.ctx()) {
            self.open_modifier_page(&code);
        }
        ui.add_space(6.0);
        self.buttons_dock(ui);
        self.dock_focus_pass(ui);
        ui.add_space(4.0);
        // Close (any close input) shuts the dock in the verb ladder.
        // The ghost follows the pointer while a button or action is dragged,
        // so the drag is visible on every side of the page.
        let drag_label = if let Some(action) = egui::DragAndDrop::payload::<DragAction>(ui.ctx()) {
            Some(action_label(&action.0))
        } else if let Some(button) = egui::DragAndDrop::payload::<DragButton>(ui.ctx()) {
            Some(binding_drag_label(self.template, &button.0))
        } else {
            None
        };
        if let Some(label) = drag_label {
            drag_chip(ui.ctx(), &label);
        } else {
            clear_drag_chip(ui.ctx());
        }
    }

    /// Render the active utility panel inside the reserved bottom dock so
    /// toggling Modset Settings, Press Together, or Display never shifts the
    /// toolbar, controller drawing, or dock frame.
    fn buttons_panel_in_dock(
        &mut self,
        ui: &mut Ui,
        panel: ButtonsPanel,
        combo: Option<ComboKind>,
        dock_rect: Rect,
    ) {
        let group = open_group(ui, "buttons-panel", panel.title(), false);
        let mut close_panel = false;
        let (header, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), DOCK_HEADER_HEIGHT),
            Sense::hover(),
        );
        ui.painter().text(
            Pos2::new(header.left() + 2.0, header.center().y),
            egui::Align2::LEFT_CENTER,
            panel.title(),
            egui::FontId::proportional(11.5),
            TEXT,
        );
        let close_rect = Rect::from_min_size(
            Pos2::new(header.right() - DOCK_CLOSE_WIDTH, header.top()),
            Vec2::new(DOCK_CLOSE_WIDTH, header.height()),
        );
        let close_button = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(close_rect)
                    .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                |ui| ui.add(egui::Button::new("Close").min_size(close_rect.size())),
            )
            .inner;
        self.note_content(&close_button);
        record_pick_rect(ui.ctx(), "panel:close", close_button.rect);
        if close_button.clicked() {
            close_panel = true;
        }
        ui.add_space(6.0);
        match panel {
            ButtonsPanel::LayerSettings => self.layer_settings_body(ui),
            ButtonsPanel::PressTogether => {
                let available = ui.available_width();
                if let Some(kind) = combo
                    && available >= 760.0
                {
                    let left_w = 430.0_f32.min(available * 0.5);
                    let right_w = (available - left_w - 24.0).clamp(260.0, 340.0);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        ui.allocate_ui_with_layout(
                            Vec2::new(left_w, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(left_w);
                                self.press_together_body(ui);
                            },
                        );
                        ui.separator();
                        ui.allocate_ui_with_layout(
                            Vec2::new(right_w, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(right_w);
                                self.dock_combo(ui, kind, true);
                            },
                        );
                    });
                } else {
                    let width = available.min(460.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(width, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(width);
                            self.press_together_body(ui);
                        },
                    );
                    if let Some(kind) = combo {
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);
                        self.dock_combo(ui, kind, true);
                    }
                }
            }
            ButtonsPanel::Display => self.display_panel(ui),
        }
        close_group(ui, group, dock_rect);
        record_panel_rect(ui.ctx(), dock_rect);
        if close_panel {
            self.buttons.panel = None;
            if matches!(self.buttons.dock, Some(DockTarget::Combo(_))) {
                self.buttons.close_dock();
            }
        }
    }

    fn display_panel(&mut self, ui: &mut Ui) {
        let available = ui.available_width();
        let has_changes = !self.buttons.changes.is_empty();
        if available >= 820.0 && has_changes {
            let left_w = 320.0_f32;
            let right_w = (available - left_w - 24.0).max(300.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(left_w);
                        self.display_controls(ui);
                    },
                );
                ui.separator();
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(right_w);
                        self.defaults_panel(ui);
                    },
                );
            });
        } else {
            self.display_controls(ui);
            self.defaults_panel(ui);
        }
    }

    fn display_controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let reset_all = tt(ui.button("Reset All"), "ui.buttons.reset_all");
            self.note_content(&reset_all);
            if reset_all.clicked() {
                reset_bindings_model(&mut self.model);
                self.buttons.situation = Situation::Desktop;
                self.buttons.close_dock();
            }
            let lines = tt(
                chip_button(
                    ui,
                    i18n::label_for_key("ui.buttons.show_lines", "Lines"),
                    self.buttons.show_lines,
                ),
                "ui.buttons.show_lines",
            );
            self.note_content(&lines);
            if lines.clicked() {
                self.buttons.show_lines = !self.buttons.show_lines;
                crate::prefs::store_show_lines(self.buttons.show_lines);
            }
        });
        ui.add_space(4.0);
        crate::widgets::field_row_path(ui, Some("gamepad.button_glyphs"), "Layout", |ui| {
            let current = requested_hints(&self.model);
            let selected_label = HINT_OPTIONS
                .iter()
                .find(|(value, _)| *value == current)
                .map(|(_, label)| *label)
                .unwrap_or("Auto");
            let step = combo_arrow_step(ui, "buttons-layout");
            if step != 0 {
                let position = HINT_OPTIONS
                    .iter()
                    .position(|(value, _)| *value == current)
                    .unwrap_or(0);
                let next = (position as isize + step as isize)
                    .rem_euclid(HINT_OPTIONS.len() as isize) as usize;
                self.set_hints(HINT_OPTIONS[next].0);
            }
            let layout = ComboBox::from_id_salt("buttons-layout")
                .width(92.0)
                .selected_text(RichText::new(selected_label).size(10.5))
                .show_ui(ui, |ui| {
                    for (value, label) in HINT_OPTIONS {
                        if ui.selectable_label(current == value, label).clicked() {
                            self.set_hints(value);
                        }
                    }
                });
            self.note_content(&layout.response);
            record_pick_rect(ui.ctx(), "display:layout", layout.response.rect);
            false
        });
    }

    /// What the mode-toggle combo does, for its chip tooltip. No combo means
    /// no hover: the chip already says "Not Set".
    fn mode_note(&self) -> String {
        let toggle = combo_label(self.template, &self.model["gamepad"]["mode"]["toggle"]);
        if toggle == "Not Set" {
            String::new()
        } else {
            i18n::label_for_key("ui.buttons.game_mode_only", "Game Mode: Bindings Off").to_string()
        }
    }

    fn defaults_panel(&mut self, ui: &mut Ui) {
        let changes = self.buttons.changes.clone();
        let mut revert = None;
        if changes.is_empty() {
            return;
        }
        ui.add_space(2.0);
        let draw_row = |app: &mut Self, ui: &mut Ui, index: usize, change: &DefaultChange| {
            let mut clicked = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&change.label).size(10.5).strong());
                ui.label(
                    RichText::new(&change.current)
                        .size(10.0)
                        .color(TEXT_MUTED)
                        .strikethrough(),
                );
                ui.label(RichText::new("->").size(10.0).color(TEXT_DIM));
                ui.label(RichText::new(&change.default).size(10.0).color(OK));
                let revert_button = ui.small_button("Revert");
                app.note_content(&revert_button);
                record_pick_rect(
                    ui.ctx(),
                    &format!("display:revert:{index}"),
                    revert_button.rect,
                );
                if revert_button.clicked() {
                    clicked = true;
                }
            });
            clicked
        };
        if ui.available_width() >= 860.0 && changes.len() > 8 {
            let split = changes.len().div_ceil(2);
            let col_w = ((ui.available_width() - 16.0) * 0.5).max(300.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        for (index, change) in changes.iter().enumerate().take(split) {
                            if draw_row(self, ui, index, change) {
                                revert = Some(index);
                            }
                        }
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        for (index, change) in changes.iter().enumerate().skip(split) {
                            if draw_row(self, ui, index, change) {
                                revert = Some(index);
                            }
                        }
                    },
                );
            });
        } else {
            for (index, change) in changes.iter().enumerate() {
                if draw_row(self, ui, index, change) {
                    revert = Some(index);
                }
            }
        }
        if let Some(index) = revert {
            revert_change(&mut self.model, &changes[index]);
        }
    }

    fn buttons_stage(&mut self, ui: &mut Ui, live: &GamepadLiveView) {
        let origin = ui.cursor().min;
        let width = ui.available_width();
        if width >= 820.0 {
            let gap = if width >= 1100.0 { 16.0 } else { 10.0 };
            let center = (width * 0.29).clamp(280.0, 500.0);
            // Anchor the stage toward the left edge to balance the left nav
            // rail and align with the left-anchored toolbar, Mouse + Keyboard
            // dock block, and the Analog tab's controller column.
            let side = ((width - center - gap * 2.0) * 0.5).clamp(240.0, 290.0);
            let map_height = (center * 0.62).clamp(200.0, 340.0);
            let side_pad = ((map_height - 216.0) * 0.42).clamp(0.0, 32.0);
            let mut drawn = None;
            ui.horizontal_top(|ui| {
                // The explicit gaps below are the only spacing: the layout's
                // own item spacing would make the three columns wider than
                // the page at the 900 px minimum window.
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(side, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(side);
                        if side_pad > 0.0 {
                            ui.add_space(side_pad);
                        }
                        self.left_column(ui);
                    },
                );
                ui.add_space(gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(center, 0.0),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.set_width(center);
                        let map = self.controller_map_body(ui, live);
                        self.paint_layer_rings(ui, &map);
                        self.handle_map_click(ui.ctx(), &map);
                        drawn = Some(map);
                        ui.add_space(6.0);
                        self.centre_strip(ui);
                    },
                );
                ui.add_space(gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(side, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(side);
                        if side_pad > 0.0 {
                            ui.add_space(side_pad);
                        }
                        self.right_column(ui);
                    },
                );
            });
            if let Some(map) = drawn {
                self.draw_links(ui, &map);
            }
        } else {
            ui.vertical_centered(|ui| {
                let map = self.controller_map_body(ui, live);
                self.paint_layer_rings(ui, &map);
                self.handle_map_click(ui.ctx(), &map);
                ui.add_space(6.0);
                self.centre_strip(ui);
            });
            ui.add_space(6.0);
            ui.columns(2, |columns| {
                self.left_column(&mut columns[0]);
                self.right_column(&mut columns[1]);
            });
        }
        record_drawing_rect(
            ui.ctx(),
            Rect::from_min_max(origin, Pos2::new(origin.x + width, ui.cursor().top())),
        );
    }

    /// Left column, top to bottom: trigger, bumper, D-pad group, L stick, L3,
    /// and the paddles when they carry a binding.
    fn left_column(&mut self, ui: &mut Ui) {
        for code in LEFT_SHOULDERS {
            let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
            let outcome = self.draw_callout(ui, &view, false);
            self.record_and_click(ui.ctx(), &outcome, &view.code);
        }
        self.dpad_group(ui);
        self.stick_row(ui, true, false);
        self.stick_click_row(ui, "BTN_THUMBL", false);
        self.paddle_rows(ui);
    }

    /// Right column mirrors the left: trigger, bumper, face group, R stick, R3.
    fn right_column(&mut self, ui: &mut Ui) {
        for code in RIGHT_SHOULDERS {
            let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
            let outcome = self.draw_callout(ui, &view, true);
            self.record_and_click(ui.ctx(), &outcome, &view.code);
        }
        self.face_group(ui);
        self.stick_row(ui, false, true);
        self.stick_click_row(ui, "BTN_THUMBR", true);
    }

    fn stick_click_row(&mut self, ui: &mut Ui, code: &'static str, mirrored: bool) {
        let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
        let outcome = self.draw_callout(ui, &view, mirrored);
        self.record_and_click(ui.ctx(), &outcome, &view.code);
    }

    fn stick_row(&mut self, ui: &mut Ui, left: bool, mirrored: bool) {
        let face = if left { "L Stick" } else { "R Stick" };
        let roles = stick_roles(&self.model, &self.buttons.situation, left);
        let view = CalloutView {
            code: String::new(),
            face: face.to_string(),
            main: roles.main,
            raw: None,
            detail: roles.detail,
            badge: None,
            dimmed: roles.dimmed,
            accent: false,
            tooltip: if roles.tooltip.is_empty() {
                String::new()
            } else {
                format!("{face}\n{}", roles.tooltip)
            },
        };
        let outcome = self.draw_callout(ui, &view, mirrored);
        record_callout_rect(ui.ctx(), face, outcome.response.rect);
        let code = if left {
            sources::STICK_LEFT
        } else {
            sources::STICK_RIGHT
        };
        self.buttons
            .callout_rects
            .push((code.to_string(), outcome.response.rect));
        if outcome.response.clicked() {
            self.buttons.callout_clicked = Some(code.to_string());
            self.handle_code_click(code);
        }
    }

    fn paddle_rows(&mut self, ui: &mut Ui) {
        let selected = self.selected_code();
        let situation = self.buttons.situation.clone();
        let paddles = PADDLES
            .iter()
            .copied()
            .filter(|code| {
                resolved_set_or_base(&self.model, &situation, code).is_some()
                    || selected == Some(*code)
                    || links::page_modifiers(&self.model, &situation).contains(code)
            })
            .collect::<Vec<_>>();
        for code in paddles {
            let view = callout_view(self.template, &self.model, &situation, code);
            let outcome = self.draw_callout(ui, &view, false);
            self.record_and_click(ui.ctx(), &outcome, &view.code);
        }
    }

    fn draw_callout(&self, ui: &mut Ui, view: &CalloutView, mirrored: bool) -> CalloutOutcome {
        let selected = if view.code.is_empty() {
            // A stick callout is selected while its menu is open.
            match view.face.as_str() {
                "L Stick" => self.buttons.stick_menu == Some(true),
                "R Stick" => self.buttons.stick_menu == Some(false),
                _ => false,
            }
        } else {
            self.selected_code().is_some_and(|code| code == view.code)
        };
        let modifier = (!view.code.is_empty() && self.opens_pages(&view.code))
            .then(|| links::modifier_color(&view.code));
        let outcome = callout_row(
            ui,
            &Callout {
                code: &view.code,
                face: &view.face,
                main: &view.main,
                detail: &view.detail,
                badge: view.badge.as_deref(),
                dimmed: view.dimmed,
                accent: view.accent,
                modifier,
                selected,
                mirrored,
                tooltip: &view.tooltip,
            },
        );
        if outcome.response.hovered() && !view.code.is_empty() {
            set_hover_code(ui.ctx(), &view.code);
        }
        outcome
    }

    fn record_and_click(&mut self, ctx: &egui::Context, outcome: &CalloutOutcome, code: &str) {
        record_callout_rect(ctx, code, outcome.response.rect);
        self.buttons
            .callout_rects
            .push((code.to_string(), outcome.response.rect));
        if let Some(button) = released_payload::<DragButton>(ctx, &outcome.response) {
            // A button dropped on another callout swaps the two assignments
            // in the shown situation; both writes share one history step.
            let situation = self.buttons.situation.clone();
            if swap_bindings(&mut self.model, &situation, &button.0, code) {
                select_code_for(self, code);
                self.buttons.retarget_dock(code, &situation);
            }
            return;
        }
        if let Some(action) = released_payload::<DragAction>(ctx, &outcome.response) {
            // An action dropped on this callout is assigned to its button.
            let action = action.0.clone();
            let situation = self.buttons.situation.clone();
            self.assign_action(&situation, code, action);
            select_code_for(self, code);
            let situation = self.buttons.situation.clone();
            self.buttons.retarget_dock(code, &situation);
            return;
        }
        if outcome.response.secondary_clicked() {
            if !code.is_empty() {
                self.buttons.open_trash(code, outcome.response.rect);
                self.buttons.overlay_epoch = Some(self.ui_epoch);
            }
            return;
        }
        if outcome.response.clicked() {
            self.buttons.callout_clicked = Some(code.to_string());
            self.handle_code_click(code);
        }
    }

    /// Two-click edit: a click opens the dock for that control, and a second
    /// click on the same control closes it. Esc does the same.
    pub(super) fn handle_code_click(&mut self, code: &str) {
        if let Some(left) = sources::stick_of(code) {
            let open = self.buttons.stick_menu == Some(left);
            self.buttons.stick_menu = (!open).then_some(left);
            self.buttons.stick_menu_focus_pending = !open && self.focus.is_active();
            self.buttons.overlay_epoch = (!open).then_some(self.ui_epoch);
            self.source_prompt = None;
            return;
        }
        let same = matches!(
            &self.buttons.dock,
            Some(DockTarget::Button { code: open, .. }) if open == code
        );
        if same {
            self.buttons.close_dock();
            self.deselect_control();
            return;
        }
        select_code_for(self, code);
        let situation = self.buttons.situation.clone();
        self.buttons.open_dock_code(code, situation);
    }

    fn handle_map_click(&mut self, ctx: &egui::Context, map: &crate::controller::map::MapBody) {
        record_callout_rect(ctx, "pad", map.rect);
        if let Some((code, action)) = &map.dropped {
            // An action dropped on the pad drawing is assigned there.
            let situation = self.buttons.situation.clone();
            apply_picker_choice(
                &mut self.model,
                &situation,
                code,
                PickerChoice::Action(action.clone()),
            );
            select_code_for(self, code);
            let situation = self.buttons.situation.clone();
            self.buttons.retarget_dock(code, &situation);
            return;
        }
        if map.clicked.is_none() {
            return;
        }
        let Some(code) = self.selected_code() else {
            return;
        };
        let same = matches!(
            &self.buttons.dock,
            Some(DockTarget::Button { code: open, .. }) if open == code
        );
        if same {
            self.buttons.close_dock();
            self.deselect_control();
            return;
        }
        let situation = self.buttons.situation.clone();
        self.buttons.open_dock_code(code, situation);
    }

    fn dpad_group(&mut self, ui: &mut Ui) {
        let view = dpad_view(self.template, &self.model, &self.buttons.situation);
        let marks = [
            CellMark::ArrowUp,
            CellMark::ArrowLeft,
            CellMark::ArrowRight,
            CellMark::ArrowDown,
        ];
        self.draw_cross(ui, "D-pad", &view, &marks, false, DPAD);
    }

    fn face_group(&mut self, ui: &mut Ui) {
        let view = face_view(self.template, &self.model, &self.buttons.situation);
        let marks = FACE.map(|code| face_mark(self.template, code));
        self.draw_cross(ui, "Face Buttons", &view, &marks, true, FACE);
    }

    fn draw_cross(
        &mut self,
        ui: &mut Ui,
        title: &str,
        view: &CrossView,
        marks: &[CellMark; 4],
        mirrored: bool,
        codes: [&'static str; 4],
    ) {
        let selected = self.selected_code();
        let cells = std::array::from_fn(|index| CrossCell {
            code: view.cells[index].code,
            mark: marks[index],
            action: &view.cells[index].action,
            dimmed: view.cells[index].dimmed,
            selected: selected == Some(view.cells[index].code),
        });
        let summary_width = ui
            .painter()
            .layout_no_wrap(
                view.summary.clone(),
                egui::FontId::proportional(9.5),
                TEXT_MUTED,
            )
            .size()
            .x;
        let summary = if summary_width + 80. <= ui.available_width().min(246.0) {
            &view.summary
        } else {
            ""
        };
        let outcome = cross_group(
            ui,
            &CrossGroup {
                title,
                summary,
                cells,
                mirrored,
            },
        );
        record_callout_rect(ui.ctx(), title, outcome.response.rect);
        self.paint_layer_cross(ui, &outcome.cell_rects, codes, mirrored);
        for (index, rect) in outcome.cell_rects.iter().enumerate() {
            record_callout_rect(ui.ctx(), view.cells[index].code, *rect);
            record_cell_id(ui.ctx(), view.cells[index].code, outcome.cell_ids[index]);
            self.buttons
                .callout_rects
                .push((codes[index].to_string(), *rect));
        }
        if let Some((index, button)) = outcome.button_dropped {
            let situation = self.buttons.situation.clone();
            if swap_bindings(&mut self.model, &situation, &button, codes[index]) {
                select_code_for(self, codes[index]);
                self.buttons.retarget_dock(codes[index], &situation);
            }
        } else if let Some((index, action)) = outcome.dropped {
            let situation = self.buttons.situation.clone();
            apply_picker_choice(
                &mut self.model,
                &situation,
                codes[index],
                PickerChoice::Action(action),
            );
            select_code_for(self, codes[index]);
            self.buttons.retarget_dock(codes[index], &situation);
        } else if let Some(index) = outcome.secondary_clicked {
            self.buttons
                .open_trash(codes[index], outcome.cell_rects[index]);
            self.buttons.overlay_epoch = Some(self.ui_epoch);
        } else if let Some(index) = outcome.clicked {
            self.buttons.callout_clicked = Some(codes[index].to_string());
            self.handle_code_click(codes[index]);
        }
    }

    /// Share, PS/Home, and Options in one strip under the drawing. The strip
    /// keeps those controls out of the mirrored shoulder columns. Each cell
    /// stacks the button label over its function so the three fit the pad
    /// width without the old side-by-side squeeze.
    fn centre_strip(&mut self, ui: &mut Ui) {
        let situation = self.buttons.situation.clone();
        let ctx = ui.ctx().clone();
        let mut responses = Vec::new();
        ui.columns(3, |columns| {
            for (index, code) in CENTRE_STRIP.iter().enumerate() {
                let view = callout_view(self.template, &self.model, &situation, code);
                let selected = self.selected_code() == Some(*code);
                let mut tooltip = view.tooltip.clone();
                if !view.detail.is_empty() {
                    if !tooltip.is_empty() {
                        tooltip.push('\n');
                    }
                    tooltip.push_str(&view.detail);
                }
                let face = view.badge.as_ref().map_or_else(
                    || view.face.clone(),
                    |badge| format!("{} · {badge}", view.face),
                );
                let main = view.main.clone();
                let outcome = stacked_callout(
                    &mut columns[index],
                    &Callout {
                        code: &view.code,
                        face: &face,
                        main: &main,
                        detail: &view.detail,
                        badge: view.badge.as_deref(),
                        dimmed: view.dimmed,
                        accent: view.accent,
                        modifier: None,
                        selected,
                        mirrored: false,
                        tooltip: &tooltip,
                    },
                );
                if outcome.response.hovered() && !view.code.is_empty() {
                    set_hover_code(&ctx, &view.code);
                }
                responses.push((view.code.clone(), outcome));
            }
        });
        for (code, outcome) in responses {
            self.record_and_click(&ctx, &outcome, &code);
        }
    }

    /// The dock takes the window height left below the page content, within
    /// its limits, so a window of normal height shows the whole page without
    /// scrolling. It depends on the window only, never on the selection.
    fn dock_height(&self, ui: &Ui) -> f32 {
        let used = ui.cursor().top() - self.buttons.page_origin;
        (ui.clip_rect().height() - used - PAGE_TAIL).clamp(DOCK_MIN_HEIGHT, DOCK_HEIGHT)
    }

    /// One reserved full-width box below the drawing: holds the action palette,
    /// the selected button's editor, a combo editor, or the active utility
    /// panel. Its height never changes, so the toolbar and drawing never move.
    fn buttons_dock(&mut self, ui: &mut Ui) {
        let available = ui.available_width();
        let width = available.min(DOCK_MAX_WIDTH);
        let height = self.dock_height(ui);
        record_fit(
            ui.ctx(),
            ui.cursor().top() - self.buttons.page_origin,
            ui.clip_rect().height(),
        );
        let (slot, _) = ui.allocate_exact_size(Vec2::new(available, height), Sense::hover());
        let rect =
            Rect::from_min_size(Pos2::new(slot.left(), slot.top()), Vec2::new(width, height));
        record_dock_rect(ui.ctx(), rect);
        let panel = self.buttons.panel;
        let target = self.buttons.dock.clone();
        let open = target.is_some() || panel.is_some();
        ui.painter().rect(
            rect,
            8.0,
            crate::CARD,
            Stroke::new(
                if open { 1.2_f32 } else { 1.0_f32 },
                if open { ACCENT } else { BORDER },
            ),
            StrokeKind::Inside,
        );
        let inner = rect.shrink2(Vec2::new(12.0, 7.0));
        // A plain child UI, not a scope: the reserved rect above already
        // advanced the page cursor by the full dock height.
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
        );
        let picker_height = (inner.height() - DOCK_HEADER_HEIGHT - 36.0).max(150.0);
        let scroll = egui::ScrollArea::vertical()
            .id_salt("buttons-dock-content")
            .max_height(inner.height())
            .auto_shrink([false, false])
            .show(&mut child, |child| {
                match (panel, target) {
                    (Some(panel), Some(DockTarget::Combo(kind)))
                        if panel == ButtonsPanel::PressTogether =>
                    {
                        self.buttons_panel_in_dock(child, panel, Some(kind), rect);
                    }
                    (Some(panel), None) => {
                        self.buttons_panel_in_dock(child, panel, None, rect);
                    }
                    (_, Some(DockTarget::Button { code, situation })) => {
                        self.dock_button(child, &code, &situation, picker_height);
                    }
                    (_, Some(DockTarget::Combo(kind))) => self.dock_combo(child, kind, false),
                    (None, None) => self.dock_palette(child, picker_height),
                }
                #[cfg(test)]
                if child
                    .ctx()
                    .data(|data| data.get_temp::<bool>(egui::Id::new(DOCK_DESKTOP_SCROLL_KEY)))
                    .unwrap_or(false)
                    && let Some((_, rect)) = page_rects(child.ctx())
                        .picks
                        .iter()
                        .find(|(name, _)| name == "dock:niri.focus-workspace-prev")
                {
                    crate::focus::reveal_focus(child, *rect, true);
                }
                let target = self.focus.current().and_then(|node| {
                    if let Some((ItemGroup::Dock, index)) = self.focus.current_item() {
                        dock_focus_items(&page_rects(child.ctx()))
                            .get(index)
                            .map(|(_, rect)| *rect)
                    } else if self.focus.path().contains(&ItemGroup::Dock.id()) {
                        self.content_focus
                            .iter()
                            .find(|(id, _)| *id == node.id)
                            .map(|(_, rect)| *rect)
                    } else {
                        None
                    }
                });
                if let Some(rect) = target {
                    crate::focus::reveal_focus(child, rect, self.focus.scroll_pending());
                }
            });
        record_dock_scroll(ui.ctx(), scroll.content_size.y, scroll.inner_rect.height());
    }

    /// Close the floating trash button on Esc or on a click outside it. A
    /// click on the button itself is handled when the overlay is drawn.
    fn tick_trash_overlay(&mut self, ui: &mut Ui) {
        if self.buttons.trash_overlay.is_none() {
            self.buttons.trash_rect = None;
            return;
        }
        if self
            .buttons
            .overlay_epoch
            .is_some_and(|epoch| epoch != self.ui_epoch)
        {
            self.buttons.close_trash();
            return;
        }
        let escape = ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape {
            self.buttons.close_trash();
            return;
        }
        let outside = ui.ctx().input(|input| input.pointer.any_click())
            && ui.ctx().pointer_interact_pos().is_some_and(|pos| {
                !self
                    .buttons
                    .trash_rect
                    .is_some_and(|rect| rect.contains(pos))
            });
        if outside {
            self.buttons.close_trash();
        }
    }

    /// The floating trash button beside a right-clicked callout. It sits on a
    /// foreground layer and takes no layout space, so no row moves.
    pub(super) fn callout_trash_overlay(&mut self, ui: &mut Ui) {
        let Some((code, stored)) = self.buttons.trash_overlay.clone() else {
            return;
        };
        let anchor = self
            .buttons
            .callout_rects
            .iter()
            .rev()
            .find(|(name, _)| name == &code)
            .map(|(_, rect)| *rect)
            .unwrap_or(stored);
        let size = Vec2::splat(22.0);
        let screen = ui.ctx().screen_rect();
        let x = if anchor.right() + 4.0 + size.x > screen.right() {
            (anchor.left() - size.x - 4.0).max(screen.left())
        } else {
            anchor.right() + 4.0
        };
        let y = (anchor.center().y - size.y * 0.5)
            .clamp(screen.top(), (screen.bottom() - size.y).max(screen.top()));
        let rect = Rect::from_min_size(Pos2::new(x, y), size);
        self.buttons.trash_rect = Some(rect);
        let response = egui::Area::new(egui::Id::new("callout-trash-overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(size);
                let response = ui.add(egui::Button::new("").min_size(size));
                crate::widgets::icons::paint_trash(
                    &ui.painter_at(response.rect),
                    response.rect.shrink(4.0),
                    TEXT,
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Remove Binding")
                });
                response
            })
            .inner;
        if response.clicked() {
            let situation = self.buttons.situation.clone();
            apply_picker_choice(&mut self.model, &situation, &code, PickerChoice::Nothing);
            self.buttons.close_trash();
        }
    }

    fn dock_button(&mut self, ui: &mut Ui, code: &str, situation: &Situation, picker_height: f32) {
        let mut close = false;
        let mut reset = false;
        // A modset key has no action to pick: its card replaces the picker.
        let held_set = activator::modset_key(&self.model, code);
        let selects_sets = held_set.is_some();
        let current = current_action(&self.model, situation, code);
        let default = default_action_for(&self.model, situation, code);
        let mut choice = None;
        // One header row of fixed slots: title, search, trash, refresh, then
        // Reset and Close at the right edge. Every slot sits at the same
        // position for every selected control and every default value, so
        // changing the selection never shifts the row.
        let (header, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), DOCK_HEADER_HEIGHT),
            Sense::hover(),
        );
        let slots = dock_header_slots(header);
        paint_dock_title(
            ui,
            slots.title,
            self.template,
            code,
            &situation.label(self.template, &self.model),
        );
        record_pick_rect(ui.ctx(), "dock:title", slots.title);
        let search = dock_search_field(ui, slots.search, &mut self.buttons.search, !selects_sets);
        self.buttons.search_rect = Some(search.rect);
        if !selects_sets {
            self.text_stops
                .push((self.content_focus.len(), crate::osk::OskTarget::DockSearch));
        }
        self.note_content(&search);
        record_pick_rect(ui.ctx(), "dock:search", search.rect);
        let removal = removal_label(situation);
        let trash = dock_icon_button(
            ui,
            slots.trash,
            "nothing",
            !selects_sets && current.is_some(),
            removal,
            crate::widgets::icons::paint_trash,
        );
        record_pick_label(ui.ctx(), "dock:nothing", removal);
        record_pick_rect(ui.ctx(), "dock:nothing", trash.response.rect);
        self.note_content(&trash.response);
        if trash.activated {
            choice = Some(PickerChoice::Nothing);
        }
        let default_text = default.as_deref().map_or_else(
            || default_removal_label(situation).to_string(),
            |action| format!("Default: {}", action_label(action)),
        );
        let refresh = dock_icon_button(
            ui,
            slots.refresh,
            "default",
            !selects_sets && current != default,
            &default_text,
            crate::widgets::icons::paint_refresh,
        );
        let refresh_hover = refresh.response.clone().on_hover_text(&default_text);
        record_pick_label(ui.ctx(), "dock:default", &default_text);
        record_pick_rect(ui.ctx(), "dock:default", refresh.response.rect);
        self.note_content(&refresh_hover);
        if refresh.activated {
            choice = Some(PickerChoice::Default);
        }
        let close_button = egui::Button::new("Close").min_size(slots.close.size());
        let close_button = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(slots.close)
                    .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                |ui| ui.add(close_button),
            )
            .inner;
        self.note_content(&close_button);
        record_pick_rect(ui.ctx(), "dock:close", close_button.rect);
        if close_button.clicked() {
            close = true;
        }
        let reset_button = egui::Button::new("Reset to Defaults")
            .min_size(slots.reset.size())
            .wrap_mode(egui::TextWrapMode::Truncate);
        let reset_button = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(slots.reset)
                    .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                |ui| ui.add_enabled(!selects_sets, reset_button),
            )
            .inner;
        self.note_content(&reset_button);
        record_pick_rect(ui.ctx(), "dock:reset", reset_button.rect);
        if reset_button.clicked() {
            reset = true;
        }
        ui.add_space(4.0);
        if let Some(set) = held_set {
            self.modset_key_card(ui, set);
            if close {
                self.buttons.close_dock();
                self.deselect_control();
            }
            return;
        }
        let needle = self.buttons.search.trim().to_lowercase();
        let mut assign_to = None;
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                dock::explored_id(),
                self.buttons.explored.clone().unwrap_or_default(),
            );
        });
        self.sync_key_modifiers(code, situation, current.as_deref().unwrap_or(""));
        let modsets = activator::modset_items(self.template, &self.model);
        match dock_picker(
            ui,
            situation,
            current.as_deref().unwrap_or(""),
            &needle,
            &mut self.buttons.key_mods,
            &modsets,
            picker_height,
        ) {
            Some(DockPick::Explore(action)) => {
                // A plain click only shows where the action is used.
                self.buttons.explored = if self.buttons.explored.as_deref() == Some(&action) {
                    None
                } else {
                    Some(action)
                };
            }
            Some(DockPick::Assign(action)) => choice = Some(PickerChoice::Action(action)),
            Some(DockPick::AssignTo { code, action }) => assign_to = Some((code, action)),
            None => {}
        }
        ui.add_space(4.0);
        let situation_path = situation.binding_path(code);
        self.show_field_error(ui, &situation_path);
        self.dock_inspector(ui, code, situation);
        if reset {
            self.reset_code_to_defaults(code);
        }
        if let Some((target, action)) = assign_to {
            // A button dropped on an item is assigned that item's action in
            // the situation the dock is showing; the dock stays open.
            self.assign_action(situation, &target, action);
            select_code_for(self, &target);
            self.buttons.retarget_dock(&target, situation);
        } else if let Some(PickerChoice::Action(action)) = choice {
            self.assign_action(situation, code, action);
            select_code_for(self, code);
        } else if let Some(choice) = choice {
            // Picking an action changes the binding in place; the dock stays
            // open on the same button so a misclick can be corrected at once.
            apply_picker_choice(&mut self.model, situation, code, choice);
            select_code_for(self, code);
        } else if close {
            self.buttons.close_dock();
            self.deselect_control();
        }
    }

    /// The dock with no control selected: every action, sharing the exact same
    /// header row and picker geometry as a selected button so clicking a
    /// control never shifts the keyboard or mouse.
    fn dock_palette(&mut self, ui: &mut Ui, picker_height: f32) {
        let situation = self.buttons.situation.clone();
        let (header, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), DOCK_HEADER_HEIGHT),
            Sense::hover(),
        );
        let slots = dock_header_slots(header);
        let title = situation.label(self.template, &self.model);
        let galley = crate::widgets::elided_galley(
            ui.painter(),
            &title,
            egui::FontId::proportional(11.5),
            TEXT_MUTED,
            (slots.title.width() - 4.0).max(1.0),
        );
        ui.painter().galley(
            Pos2::new(
                slots.title.left() + 2.0,
                slots.title.center().y - galley.size().y * 0.5,
            ),
            galley,
            TEXT_MUTED,
        );
        let search = dock_search_field(ui, slots.search, &mut self.buttons.search, true);
        self.buttons.search_rect = Some(search.rect);
        self.text_stops
            .push((self.content_focus.len(), crate::osk::OskTarget::DockSearch));
        self.note_content(&search);
        record_pick_rect(ui.ctx(), "dock:search", search.rect);
        ui.add_space(4.0);
        let needle = self.buttons.search.trim().to_lowercase();
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                dock::explored_id(),
                self.buttons.explored.clone().unwrap_or_default(),
            );
        });
        let modsets = activator::modset_items(self.template, &self.model);
        match dock_picker(
            ui,
            &situation,
            "",
            &needle,
            &mut self.buttons.key_mods,
            &modsets,
            picker_height,
        ) {
            Some(DockPick::Explore(action)) => {
                self.buttons.explored = if self.buttons.explored.as_deref() == Some(&action) {
                    None
                } else {
                    Some(action)
                };
            }
            Some(DockPick::AssignTo { code, action }) => {
                self.assign_action(&situation, &code, action);
                select_code_for(self, &code);
                self.buttons.retarget_dock(&code, &situation);
            }
            // A right click needs a selected control.
            Some(DockPick::Assign(_)) | None => {}
        }
        if let Some(action) = &self.buttons.explored {
            let users = BUTTONS
                .iter()
                .filter(|(button, _)| {
                    current_action(&self.model, &situation, button).as_deref() == Some(action)
                })
                .map(|(button, _)| button_face_label(self.template, button))
                .collect::<Vec<_>>();
            let scope = situation.label(self.template, &self.model);
            let text = if users.is_empty() {
                format!("{}: not bound in {scope}", action_label(action))
            } else {
                format!(
                    "{}: bound to {} in {scope}",
                    action_label(action),
                    users.join(", ")
                )
            };
            ui.add_space(4.0);
            ui.label(RichText::new(text).size(10.0).color(TEXT));
        }
    }

    fn reset_code_to_defaults(&mut self, code: &str) {
        let default = default_action(&Situation::Desktop, code);
        set_or_remove(
            &mut self.model,
            "gamepad.navi.bindings",
            code,
            default.as_deref(),
        );
        popup::reset_button(&mut self.model, code);
        for set in 0..modset_count(&self.model) {
            apply_picker_choice(
                &mut self.model,
                &Situation::Set(set),
                code,
                PickerChoice::Default,
            );
        }
    }

    fn press_together_body(&mut self, ui: &mut Ui) {
        let open = codes(&self.model["gamepad"]["open_combo"]);
        let toggle = codes(&self.model["gamepad"]["mode"]["toggle"]);
        let full = !open.is_empty() && !toggle.is_empty();
        let mut edit = None;
        let mut add = false;
        let mut threshold = self.model["gamepad"]["navi"]["pointer"]["trigger_threshold"]
            .as_f64()
            .unwrap_or(defaults::trigger_threshold());
        let mode_note = self.mode_note();
        // The chips row and the threshold share the panel's width; the
        // threshold label uses the shared field label column below.
        ui.horizontal_wrapped(|ui| {
            for (kind, codes) in [(ComboKind::Open, &open), (ComboKind::Toggle, &toggle)] {
                let text = if codes.is_empty() {
                    format!("{} · Not Set", kind.label())
                } else {
                    format!("{} · {}", kind.label(), combo_names(self.template, codes))
                };
                let chip = chip_button(ui, &text, !codes.is_empty());
                let chip = if kind == ComboKind::Toggle && !mode_note.is_empty() {
                    chip.on_hover_text(&mode_note)
                } else {
                    chip
                };
                self.note_content(&chip);
                record_pick_rect(
                    ui.ctx(),
                    if kind == ComboKind::Open {
                        "combo:open"
                    } else {
                        "combo:toggle"
                    },
                    chip.rect,
                );
                if chip.clicked() {
                    edit = Some(kind);
                }
            }
            let add_button = ui.add_enabled(!full, egui::Button::new("Add Combo"));
            self.note_content(&add_button);
            if add_button.clicked() {
                add = true;
            }
            if full {
                crate::widgets::warn_hover(ui, add_button.rect, "Remove a combo first");
            }
        });
        ui.add_space(2.0);
        let (threshold_changed, slider) = crate::widgets::field_row_tracked(
            ui,
            Some("gamepad.navi.pointer.trigger_threshold"),
            "Trigger Threshold",
            |ui| numeric_slider_tracked(ui, &mut threshold, TRIGGER_THRESHOLD_SPEC),
        );
        self.note_content(&slider);
        record_pick_rect(ui.ctx(), "combo:threshold", slider.rect);
        if threshold_changed {
            set_json_path(
                &mut self.model,
                "gamepad.navi.pointer.trigger_threshold",
                json!(threshold),
            );
        }
        self.show_field_error(ui, "gamepad.navi.pointer.trigger_threshold");
        if let Some(kind) = edit {
            let same = self.buttons.dock_target() == Some(&DockTarget::Combo(kind));
            if same {
                self.buttons.close_dock();
            } else {
                self.deselect_control();
                self.buttons.open_dock_combo(match kind {
                    ComboKind::Open => "open",
                    ComboKind::Toggle => "toggle",
                });
            }
        }
        if add {
            let kind = if open.is_empty() {
                ComboKind::Open
            } else {
                ComboKind::Toggle
            };
            if let Some(seed) = seed_combo(kind, &self.model) {
                set_json_path(&mut self.model, kind.path(), json!(seed));
                self.deselect_control();
                self.buttons.open_dock_combo(match kind {
                    ComboKind::Open => "open",
                    ComboKind::Toggle => "toggle",
                });
            }
        }
    }
}
