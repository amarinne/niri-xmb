//! Modset layers share the Base controller drawing and binding dock.
use super::*;
use egui::Color32;
use niri_xmb::config::{XHB_TAP_MAX_MS, XHB_TAP_MIN_MS};

/// The modset's name: the user's own, or the activator's button labels in
/// the current layout. A stored name equal to the derived label under any
/// layout is old seeded data, not a user choice.
pub(super) fn set_label(template: Template, model: &Value, index: usize) -> String {
    explicit_name(model, index).unwrap_or_else(|| derived_label(template, model, index))
}

fn derived_label(template: Template, model: &Value, index: usize) -> String {
    model["gamepad"]["navi"]["modset"][index]["activator"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|input| input_label(template, input))
        .collect::<Vec<_>>()
        .join("+")
}

/// What a mod button opens when held, for its Base callout.
pub(super) fn hold_target(model: &Value, index: usize) -> String {
    explicit_name(model, index).unwrap_or_else(|| "Modset".to_string())
}

fn explicit_name(model: &Value, index: usize) -> Option<String> {
    let name = model["gamepad"]["navi"]["modset"][index]["name"]
        .as_str()?
        .trim();
    let derived = [Template::Xbox, Template::Ds4, Template::Switch]
        .map(|template| derived_label(template, model, index));
    (!name.is_empty() && !derived.iter().any(|label| label == name)).then(|| name.to_string())
}

pub(super) fn default_set_action(model: &Value, index: usize, code: &str) -> Option<String> {
    let activator: BTreeSet<_> = codes(&model["gamepad"]["navi"]["modset"][index]["activator"])
        .iter()
        .filter_map(|input| niri_xmb::config::gamepad_modset_input(input).ok())
        .collect();
    let defaults = niri_xmb::config::default_modsets();
    defaults
        .iter()
        .find(|set| {
            set.activator
                .iter()
                .filter_map(|input| niri_xmb::config::gamepad_modset_input(input).ok())
                .collect::<BTreeSet<_>>()
                == activator
        })
        .and_then(|set| set.bindings.get(code))
        .cloned()
}

/// Chip text names the inputs once when the label is the derived activator
/// label, and shows both when the user gave the modset its own name.
pub(super) fn layer_label(template: Template, model: &Value, index: usize) -> String {
    let inputs = derived_label(template, model, index);
    match explicit_name(model, index) {
        Some(name) => format!("{inputs} · {name}"),
        None => inputs,
    }
}

pub(super) fn input_label(template: Template, input: &str) -> String {
    match input {
        "ABS_Z" => format!("{} Pull", button_face_label(template, "BTN_TL2")),
        "ABS_RZ" => format!("{} Pull", button_face_label(template, "BTN_TR2")),
        input => {
            let face = combo_face_label(template, input);
            if face == "?" {
                input.to_string()
            } else {
                face.to_string()
            }
        }
    }
}

pub(super) fn activation_badge(model: &Value, index: usize) -> String {
    let inputs = codes(&model["gamepad"]["navi"]["modset"][index]["activator"]);
    // Trigger pulls and chords never latch.
    if inputs.len() > 1
        || inputs
            .iter()
            .any(|input| MODSET_AXES.contains(&input.as_str()))
    {
        i18n::label_for_key("ui.modset.hold_only", "Hold Only").to_string()
    } else {
        crate::widgets::segmented_option_label(
            model["gamepad"]["navi"]["xhb"]["activation"]
                .as_str()
                .unwrap_or("hold"),
        )
    }
}

/// Whether `code` (or its trigger axis) is one of this modset's activator
/// inputs: its key, or one of a chord's keys.
pub(super) fn selected_activator(model: &Value, index: usize, code: &str) -> bool {
    let (button, axis) = input_aliases(code);
    let parsed_button = niri_xmb::config::gamepad_modset_input(button).ok();
    let parsed_axis = axis.and_then(|name| niri_xmb::config::gamepad_modset_input(name).ok());
    codes(&model["gamepad"]["navi"]["modset"][index]["activator"])
        .iter()
        .any(|input| {
            input == button
                || axis == Some(input.as_str())
                || niri_xmb::config::gamepad_modset_input(input)
                    .ok()
                    .is_some_and(|parsed| {
                        Some(parsed) == parsed_button || Some(parsed) == parsed_axis
                    })
        })
}

impl StudioApp {
    pub(crate) fn cancel_layer_delete(&mut self) -> bool {
        self.buttons.delete_layer.take().is_some()
    }

    /// Side-by-side left control column header: layer chips, fixed-height
    /// selected-layer controls, and utility panel toggles stacked together so
    /// Modsets, active-layer actions, and Modset Settings sit in one sightline.
    pub(super) fn buttons_control_rail(&mut self, ui: &mut Ui) {
        let situations = visible_situations(&self.model);
        if !situations.contains(&self.buttons.situation) {
            self.buttons.situation = Situation::Desktop;
            self.follow_dock_to_situation();
        }
        self.buttons.tab_rects.clear();
        let mut items: Vec<(Rect, String)> = Vec::new();
        let marks = self.tab_marks(&situations);
        let width = ui.available_width();
        let frame = egui::Frame::new()
            .fill(crate::style::SURFACE_RAISED)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(crate::style::CARD_RADIUS)
            .inner_margin(egui::Margin::symmetric(12, 10));
        let margin = frame.inner_margin.sum().x;
        let inner_width = (width - margin).max(0.0);
        let card = frame.show(ui, |ui| {
            ui.set_width(inner_width);
            // 1. Layer selector: Base and Modsets chips.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                self.toolbar_layers(ui, &situations, &marks, &mut items);
            });
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            // 2. Active layer detail block (fixed height so switching Base and
            // Modsets never shifts the utility toggles below).
            let layer_group = open_group(ui, "buttons-layer", "Layer", false);
            let layer_resp = ui.allocate_ui_with_layout(
                Vec2::new(inner_width, LAYER_DETAIL_HEIGHT),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_size(Vec2::new(inner_width, LAYER_DETAIL_HEIGHT));
                    self.sidebar_layer_detail(ui);
                },
            );
            close_group(ui, layer_group, layer_resp.response.rect);
            if let Situation::Set(index) = self.buttons.situation {
                self.show_errors_for_prefix(ui, &format!("gamepad.navi.modset.{index}"));
            }
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(6.0);
            // 3. Utility panel toggles anchored directly above the open panel.
            let toolbar_group = open_group(ui, "buttons-toolbar", "Modsets", false);
            let toggles_resp = ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                self.toolbar_panels_ltr(ui);
            });
            close_group(ui, toolbar_group, toggles_resp.response.rect);
        });
        record_toolbar_rect(ui.ctx(), card.response.rect);
        self.focus
            .register_items(ItemGroup::Situations, None, &items);
    }

    fn sidebar_layer_detail(&mut self, ui: &mut Ui) {
        let Situation::Set(index) = self.buttons.situation else {
            self.buttons.delete_layer = None;
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), LAYER_DETAIL_HEIGHT),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(i18n::label_for_key(
                            "ui.modset.nothing_held",
                            "Nothing Held",
                        ))
                        .color(TEXT)
                        .strong(),
                    );
                    ui.label(RichText::new("·").color(TEXT_DIM));
                    ui.label(
                        RichText::new(i18n::label_for_key(
                            "ui.modset.inherit_base",
                            "Modsets Inherit Base",
                        ))
                        .color(TEXT_MUTED),
                    );
                },
            );
            return;
        };
        let inputs = codes(&self.model["gamepad"]["navi"]["modset"][index]["activator"]);
        let held = inputs
            .iter()
            .map(|input| input_label(self.template, input))
            .collect::<Vec<_>>()
            .join("+");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                RichText::new(i18n::label_for_key("ui.modset.hold", "Hold")).color(TEXT_MUTED),
            );
            ui.label(RichText::new(held).color(TEXT).strong());
            ui.add_space(4.0);
            let confirming = self.buttons.delete_layer == Some(index);
            let delete = ui.add(
                egui::Button::new(i18n::label_for_key("ui.modset.delete", "Delete Modset"))
                    .selected(confirming),
            );
            self.note_content(&delete);
            record_pick_rect(ui.ctx(), "modset:delete", delete.rect);
            if delete.clicked() && !confirming {
                self.buttons.delete_layer = Some(index);
                self.buttons.row_focus_pending = true;
            }
            if self.buttons.delete_layer == Some(index) {
                self.delete_confirm(ui, index);
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let path = format!("gamepad.navi.modset.{index}.name");
            self.inline_text(
                ui,
                &path,
                i18n::label_for_key("ui.modset.name", "Name"),
                122.0,
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(i18n::label_for_key(
                    "ui.modset.inherit_note",
                    "Dimmed Buttons Use Base",
                ))
                .size(10.0)
                .color(TEXT_DIM),
            );
        });
    }

    /// Compact stacked toolbar for narrower windows: layer chips and panel
    /// toggles stay grouped together on the left instead of separated by a
    /// full-width void.
    pub(super) fn buttons_toolbar(&mut self, ui: &mut Ui) {
        let situations = visible_situations(&self.model);
        if !situations.contains(&self.buttons.situation) {
            self.buttons.situation = Situation::Desktop;
            self.follow_dock_to_situation();
        }
        self.buttons.tab_rects.clear();
        let mut items: Vec<(Rect, String)> = Vec::new();
        let marks = self.tab_marks(&situations);
        let group = open_group(ui, "buttons-toolbar", "Modsets", false);
        let width = ui.available_width();
        let row = if width >= TOOLBAR_WIDE_MIN {
            ui.allocate_ui_with_layout(
                Vec2::new(width, TOOLBAR_HEIGHT),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    self.toolbar_layers(ui, &situations, &marks, &mut items);
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    self.toolbar_panels_ltr(ui);
                },
            )
            .response
            .rect
        } else {
            let origin = ui.cursor().min;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                self.toolbar_layers(ui, &situations, &marks, &mut items);
            });
            ui.add_space(4.0);
            ui.allocate_ui_with_layout(
                Vec2::new(width, TOOLBAR_HEIGHT),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    self.toolbar_panels_ltr(ui);
                },
            );
            Rect::from_min_max(origin, Pos2::new(origin.x + width, ui.cursor().top()))
        };
        close_group(ui, group, row);
        record_toolbar_rect(ui.ctx(), row);
        self.focus
            .register_items(ItemGroup::Situations, None, &items);
        ui.add_space(2.0);
    }

    fn toolbar_layers(
        &mut self,
        ui: &mut Ui,
        situations: &[Situation],
        marks: &[Vec<Color32>],
        items: &mut Vec<(Rect, String)>,
    ) {
        for (index, situation) in situations.iter().enumerate() {
            // Base stands apart: modsets are what a held button switches to.
            if index == 1 {
                self.modsets_divider(ui);
            }
            let label = match situation {
                Situation::Desktop => "Base".to_string(),
                Situation::Set(set) => layer_label(self.template, &self.model, *set),
            };
            let response = chip_button(ui, &label, *situation == self.buttons.situation);
            for (offset, color) in marks[index].iter().enumerate() {
                let start =
                    response.rect.left_bottom() + Vec2::new(7.0 + offset as f32 * 10.0, -2.0);
                ui.painter().line_segment(
                    [start, start + Vec2::new(8.0, 0.0)],
                    Stroke::new(2.0_f32, *color),
                );
            }
            record_pick_rect(ui.ctx(), &format!("layer:{index}"), response.rect);
            self.buttons
                .tab_rects
                .push((situation.clone(), response.rect));
            items.push((response.rect, label));
            if self.focus.item_focused(ItemGroup::Situations, index) {
                paint_focus_ring(ui, response.rect);
            }
            if response.clicked() {
                self.focus.sync_item(ItemGroup::Situations, index);
                self.activate_situation_tab(index);
            }
        }
        // No modset yet: the divider still names the group, and the
        // picker's New Modset item is the way to add one.
        if situations.len() == 1 {
            self.modsets_divider(ui);
            ui.label(RichText::new(i18n::label_for_key("ui.modset.none", "None")).color(TEXT_DIM));
        }
    }

    fn modsets_divider(&self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.separator();
        ui.label(
            RichText::new(i18n::label_for_key("ui.modset.layers", "Modsets")).color(TEXT_MUTED),
        );
    }

    fn toolbar_panels_ltr(&mut self, ui: &mut Ui) {
        self.panel_toggle(
            ui,
            ButtonsPanel::LayerSettings,
            i18n::label_for_key("ui.modset.settings", "Modset Settings"),
        );
        self.panel_toggle(
            ui,
            ButtonsPanel::PressTogether,
            i18n::label_for_key("ui.modset.press_together", "Press Together"),
        );
        let display = self.display_toggle_label();
        self.panel_toggle(ui, ButtonsPanel::Display, &display);
    }

    /// The Display toggle carries the changed-binding count, like the chip it
    /// replaced, and never changes the row height.
    fn display_toggle_label(&self) -> String {
        let count = self.buttons.changes.len();
        let noun = if count == 1 { "Change" } else { "Changes" };
        let display = i18n::label_for_key("ui.buttons.show_defaults", "Display");
        format!("{display} · {count} {noun}")
    }

    fn panel_toggle(&mut self, ui: &mut Ui, panel: ButtonsPanel, label: &str) {
        let response = chip_button(ui, label, self.buttons.panel == Some(panel));
        self.note_content(&response);
        record_pick_rect(ui.ctx(), panel.pick_key(), response.rect);
        if response.clicked() {
            self.buttons.toggle_panel(panel);
        }
    }

    pub(super) fn layer_settings_body(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "gamepad.navi.xhb.enabled", "Enable Modsets");
        self.segmented_field(
            ui,
            "gamepad.navi.xhb.activation",
            "Activation",
            &["hold", "toggle", "mixed"],
        );
        self.numeric_field(
            ui,
            "gamepad.navi.xhb.tap_ms",
            "Tap Window",
            NumericSpec::new(XHB_TAP_MIN_MS, XHB_TAP_MAX_MS, 180.0..=380.0, 1.0, Unit::Ms),
        );
        self.bool_field(
            ui,
            "gamepad.navi.xhb.return_after_action",
            "Clear Latch After Action",
        );
        self.show_exact_field_error(ui, "gamepad.navi.modset");
    }

    /// The row under the toolbar says what the selected layer is and holds
    /// its own controls: Base explains itself; a modset shows the button
    /// that holds it, its name, and Delete; Add Modset asks for the button.
    /// One fixed height, so switching layers never moves the drawing.
    pub(super) fn layer_bar(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        let group = open_group(ui, "buttons-layer", "Layer", false);
        // A narrow page scrolls the row sideways instead of wrapping it, so
        // the drawing below keeps its place for every layer.
        let response = ui.allocate_ui_with_layout(
            Vec2::new(width, TOOLBAR_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_size(Vec2::new(width, TOOLBAR_HEIGHT));
                egui::ScrollArea::horizontal()
                    .id_salt("buttons-layer-bar")
                    .max_width(width)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_min_height(TOOLBAR_HEIGHT);
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            self.layer_bar_row(ui, width);
                        });
                    });
            },
        );
        close_group(ui, group, response.response.rect);
        if let Situation::Set(index) = self.buttons.situation {
            self.show_errors_for_prefix(ui, &format!("gamepad.navi.modset.{index}"));
        }
        ui.add_space(self.lane_space());
    }

    fn layer_bar_row(&mut self, ui: &mut Ui, width: f32) {
        if let Situation::Set(index) = self.buttons.situation {
            self.modset_row(ui, index, width);
        } else {
            self.buttons.delete_layer = None;
            ui.label(
                RichText::new(i18n::label_for_key(
                    "ui.modset.nothing_held",
                    "Nothing Held",
                ))
                .color(TEXT)
                .strong(),
            );
            ui.label(RichText::new("·").color(TEXT_DIM));
            ui.label(
                RichText::new(i18n::label_for_key(
                    "ui.modset.inherit_base",
                    "Modsets Inherit Base",
                ))
                .color(TEXT_MUTED),
            );
        }
    }

    fn modset_row(&mut self, ui: &mut Ui, index: usize, _width: f32) {
        // The button that holds it. Moving it is a picker pick, like any
        // other binding.
        let inputs = codes(&self.model["gamepad"]["navi"]["modset"][index]["activator"]);
        let held = inputs
            .iter()
            .map(|input| input_label(self.template, input))
            .collect::<Vec<_>>()
            .join("+");
        ui.label(RichText::new(i18n::label_for_key("ui.modset.hold", "Hold")).color(TEXT_MUTED));
        ui.label(RichText::new(held).color(TEXT).strong());
        ui.add_space(8.0);
        let path = format!("gamepad.navi.modset.{index}.name");
        self.inline_text(
            ui,
            &path,
            i18n::label_for_key("ui.modset.name", "Name"),
            150.0,
        );
        ui.add_space(8.0);
        // Delete stays drawn while its confirmation is open, so the stops
        // after it keep their order.
        let confirming = self.buttons.delete_layer == Some(index);
        let delete = ui.add(
            egui::Button::new(i18n::label_for_key("ui.modset.delete", "Delete Modset"))
                .selected(confirming),
        );
        self.note_content(&delete);
        record_pick_rect(ui.ctx(), "modset:delete", delete.rect);
        if delete.clicked() && !confirming {
            self.buttons.delete_layer = Some(index);
            self.buttons.row_focus_pending = true;
        }
        if self.buttons.delete_layer == Some(index) {
            self.delete_confirm(ui, index);
            return;
        }
        ui.add_space(6.0);
        ui.label(RichText::new("·").color(TEXT_DIM));
        ui.add_space(4.0);
        let note = i18n::label_for_key("ui.modset.inherit_note", "Dimmed Buttons Use Base");
        ui.label(RichText::new(note).color(TEXT_DIM));
    }

    fn delete_confirm(&mut self, ui: &mut Ui, index: usize) {
        let question = i18n::label_for_key("ui.modset.delete_confirm", "Delete This Modset?");
        let cancel = ui.button(i18n::label_for_key("ui.modset.cancel", "Keep Modset"));
        crate::widgets::warn_hover(ui, cancel.rect, question);
        self.note_content(&cancel);
        // The confirmation opens on its safe choice.
        if std::mem::take(&mut self.buttons.row_focus_pending) {
            self.focus.sync(cancel.id);
        }
        record_pick_rect(ui.ctx(), "modset:cancel", cancel.rect);
        if cancel.clicked() {
            self.buttons.delete_layer = None;
        }
        let confirm = ui.button(i18n::label_for_key("ui.modset.confirm_delete", "Delete"));
        crate::widgets::warn_hover(ui, confirm.rect, question);
        self.note_content(&confirm);
        record_pick_rect(ui.ctx(), "modset:confirm-delete", confirm.rect);
        if confirm.clicked() {
            // A key's chords cannot outlive it.
            activator::delete_modset(&mut self.model, index);
            self.buttons.delete_layer = None;
            self.buttons.situation = Situation::Desktop;
            self.buttons.close_dock();
        }
        // Close (Esc or the pad) cancels in the verb close ladder.
    }

    /// A one-line text box for the bar, with the same Content stop and
    /// on-screen keyboard target as a field row.
    fn inline_text(&mut self, ui: &mut Ui, path: &str, label: &str, width: f32) {
        let mut value = get_path(&self.model, path)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let caption = ui.label(RichText::new(label).color(TEXT_MUTED));
        crate::focus::mark_row(ui, caption.rect, label);
        let stop = self.content_focus.len();
        let editor = ui.add(
            egui::TextEdit::singleline(&mut value)
                .id(egui::Id::new(("studio-text", path)))
                .hint_text(
                    RichText::new(i18n::label_for_key("ui.modset.name_hint", "Optional"))
                        .color(TEXT_DIM),
                )
                .desired_width(width),
        );
        self.content_focus.push((editor.id, editor.rect));
        self.text_stops
            .push((stop, crate::osk::OskTarget::Model(path.to_string())));
        if editor.changed() {
            self.set_text_path(path, value);
        }
    }
}

pub(super) fn set_callout(
    view: &mut CalloutView,
    template: Template,
    model: &Value,
    set: usize,
    code: &str,
) {
    if selected_activator(model, set, code) {
        let inputs = codes(&model["gamepad"]["navi"]["modset"][set]["activator"]);
        let axis = match code {
            "BTN_TL2" => "ABS_Z",
            "BTN_TR2" => "ABS_RZ",
            _ => "",
        };
        view.badge = Some(
            if inputs.contains(axis) {
                i18n::label_for_key("ui.modset.activator_pull", "Activator Pull")
            } else {
                i18n::label_for_key("ui.modset.activator", "Activator")
            }
            .to_string(),
        );
        view.detail = activation_badge(model, set);
        view.main = current_action(model, &Situation::Desktop, code)
            .as_deref()
            .map_or_else(
                || pedal_role(model, code).unwrap_or("—").into(),
                action_label,
            );
        view.dimmed = false;
        view.accent = true;
    } else if current_action(model, &Situation::Set(set), code).is_some()
        && !set_modifier(model, set, code)
    {
        view.accent = true;
        view.dimmed = false;
        view.detail = set_label(template, model, set);
    } else {
        let action = current_action(model, &Situation::Desktop, code);
        view.main = action.as_deref().map_or_else(
            || pedal_role(model, code).unwrap_or("—").into(),
            action_label,
        );
        view.detail.clear();
        view.dimmed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modset_layers_inherit_base_and_badge_only_their_activator() {
        let mut model = template_model().clone();
        model["gamepad"]["navi"]["modset"]
            .as_array_mut()
            .unwrap()
            .push(json!({"activator": ["ABS_Z"], "bindings": {}}));
        let view = callout_view(Template::Xbox, &model, &Situation::Set(2), "BTN_DPAD_UP");
        assert_eq!(view.raw.as_deref(), Some("key.up"));
        assert!(view.dimmed && !view.accent);
        assert!(view.detail.is_empty());
        assert!(view.tooltip.is_empty());
        for activation in ["hold", "toggle", "mixed"] {
            model["gamepad"]["navi"]["xhb"]["activation"] = json!(activation);
            assert_eq!(
                activation_badge(&model, 0),
                crate::widgets::segmented_option_label(activation)
            );
            assert_eq!(activation_badge(&model, 2), "Hold Only");
        }
        let other = callout_view(Template::Xbox, &model, &Situation::Set(0), "BTN_TR");
        assert!(
            other.badge.is_none(),
            "another layer's activator is inherited"
        );
        // A modset key reads as its modset in Base: the default name, or the
        // user's own; its pedal role stays as the detail.
        let base = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_TL2");
        assert_eq!(base.main, "Modset");
        assert_eq!(base.detail, "Decel");
        model["gamepad"]["navi"]["modset"][2]["name"] = json!("Browser");
        let base = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_TL2");
        assert_eq!(base.main, "Browser");
        let trigger = callout_view(Template::Xbox, &model, &Situation::Set(2), "BTN_TL2");
        assert_eq!(trigger.badge.as_deref(), Some("Activator Pull"));
        assert_eq!(trigger.main, "Browser");
        assert_eq!(trigger.detail, "Hold Only");
        // Dimmed in another layer, where it cannot be bound.
        let elsewhere = callout_view(Template::Xbox, &model, &Situation::Set(0), "BTN_TL2");
        assert!(elsewhere.dimmed && elsewhere.badge.is_none());
    }
}
