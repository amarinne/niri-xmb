//! Modset layers share the Base controller drawing and binding dock.
use super::*;
use egui::Color32;
use niri_xmb::config::{MODSET_MAX_COUNT, XHB_TAP_MAX_MS, XHB_TAP_MIN_MS};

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

pub(super) fn new_modset_seed(model: &Value, template: Template) -> Option<Value> {
    if modset_count(model) >= MODSET_MAX_COUNT {
        return None;
    }
    let names: BTreeSet<_> = (0..modset_count(model))
        .map(|index| set_label(template, model, index))
        .collect();
    let input = BUTTONS
        .iter()
        .map(|(code, _)| *code)
        .chain(MODSET_AXES.iter().copied())
        .find(|input| {
            !names.contains(&input_label(template, input))
                && !model["gamepad"]["navi"]["modset"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|set| {
                        codes(&set["activator"]).len() == 1
                            && codes(&set["activator"]).iter().any(|existing| {
                                niri_xmb::config::gamepad_modset_input(existing).ok()
                                    == niri_xmb::config::gamepad_modset_input(input).ok()
                            })
                            || set["bindings"].as_object().is_some_and(|bindings| {
                                bindings.keys().any(|button| {
                                    niri_xmb::config::gamepad_modset_input(button).ok()
                                        == niri_xmb::config::gamepad_modset_input(input).ok()
                                })
                            })
                    })
        })?;
    Some(json!({"activator": [input], "bindings": {}}))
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

/// Composed activators inherit Base directly, so only they need the note.
pub(super) fn layer_tooltip(model: &Value, index: usize) -> Option<String> {
    (codes(&model["gamepad"]["navi"]["modset"][index]["activator"]).len() > 1)
        .then(|| "Inherits Base, not its components".to_string())
}

/// Only the selected layer's activator receives a badge. Other mod buttons
/// still keep their Base taps, as enforced by the daemon validator.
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

    pub(super) fn add_modset(&mut self) {
        if let Some(seed) = new_modset_seed(&self.model, self.template) {
            let index = modset_count(&self.model);
            if let Some(sets) = self.model["gamepad"]["navi"]["modset"].as_array_mut() {
                sets.push(seed);
                self.buttons.situation = Situation::Set(index);
                self.buttons.close_dock();
            }
        }
    }

    /// One fixed-height row above the drawing: layer chips on the left, one
    /// panel toggle each on the right. Opening a panel never resizes this row.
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
        // Wide pages keep one fixed-height row. Narrow pages wrap the chips
        // and put the toggles on their own row, so the toolbar never widens
        // the page or squeezes the dock.
        let row = if width >= TOOLBAR_WIDE_MIN {
            ui.allocate_ui_with_layout(
                Vec2::new(width, TOOLBAR_HEIGHT),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    self.toolbar_layers(ui, &situations, &marks, &mut items);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.toolbar_panels(ui);
                    });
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
            // Own fixed-height row: a bare right_to_left layout would centre
            // the toggles in all the page height below the chips.
            ui.add_space(4.0);
            ui.allocate_ui_with_layout(
                Vec2::new(width, TOOLBAR_HEIGHT),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.toolbar_panels(ui);
                    });
                },
            );
            Rect::from_min_max(origin, Pos2::new(origin.x + width, ui.cursor().top()))
        };
        close_group(ui, group, row);
        record_toolbar_rect(ui.ctx(), row);
        self.focus
            .register_items(ItemGroup::Situations, None, &items);
        ui.add_space(self.lane_space());
    }

    fn toolbar_layers(
        &mut self,
        ui: &mut Ui,
        situations: &[Situation],
        marks: &[Vec<Color32>],
        items: &mut Vec<(Rect, String)>,
    ) {
        ui.label(
            RichText::new(i18n::label_for_key("ui.modset.layers", "Modsets")).color(TEXT_MUTED),
        );
        for (index, situation) in situations.iter().enumerate() {
            let label = match situation {
                Situation::Desktop => "Base".to_string(),
                Situation::Set(set) => layer_label(self.template, &self.model, *set),
            };
            let response = chip_button(ui, &label, *situation == self.buttons.situation);
            for (offset, color) in marks[index].iter().enumerate() {
                let start = response.rect.left_bottom() + Vec2::new(offset as f32 * 10., -1.);
                ui.painter().line_segment(
                    [start, start + Vec2::new(8., 0.)],
                    Stroke::new(2_f32, *color),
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
        let can_add = new_modset_seed(&self.model, self.template).is_some();
        let response = ui.add_enabled(
            can_add,
            egui::Button::new(i18n::label_for_key("ui.modset.add", "Add Modset")),
        );
        record_pick_rect(ui.ctx(), "layer:add", response.rect);
        if can_add {
            items.push((
                response.rect,
                i18n::label_for_key("ui.modset.add", "Add Modset").to_string(),
            ));
        }
        if self
            .focus
            .item_focused(ItemGroup::Situations, situations.len())
        {
            paint_focus_ring(ui, response.rect);
        }
        if response.clicked() {
            self.activate_situation_tab(situations.len());
        }
    }

    fn toolbar_panels(&mut self, ui: &mut Ui) {
        let display = self.display_toggle_label();
        self.panel_toggle(ui, ButtonsPanel::Display, &display);
        self.panel_toggle(
            ui,
            ButtonsPanel::PressTogether,
            i18n::label_for_key("ui.modset.press_together", "Press Together"),
        );
        self.panel_toggle(
            ui,
            ButtonsPanel::LayerSettings,
            i18n::label_for_key("ui.modset.settings", "Modset Settings"),
        );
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
        if let Situation::Set(index) = self.buttons.situation {
            let prefix = format!("gamepad.navi.modset.{index}");
            self.text_field_row(ui, &format!("{prefix}.name"), "Modset Name", None);
            self.modset_activator_field(ui, index);
            let delete = ui.button(i18n::label_for_key("ui.modset.delete", "Delete Modset"));
            self.note_content(&delete);
            record_pick_rect(ui.ctx(), "modset:delete", delete.rect);
            let opened = delete.clicked();
            if opened {
                self.buttons.delete_layer = Some(index);
            }
            if self.buttons.delete_layer == Some(index) {
                let question =
                    i18n::label_for_key("ui.modset.delete_confirm", "Delete This Modset?");
                ui.horizontal(|ui| {
                    let cancel = ui.button(i18n::label_for_key("ui.modset.cancel", "Keep Modset"));
                    crate::widgets::warn_hover(ui, cancel.rect, question);
                    self.note_content(&cancel);
                    // The confirmation opens on its safe choice.
                    if opened {
                        self.focus.sync(cancel.id);
                    }
                    record_pick_rect(ui.ctx(), "modset:cancel", cancel.rect);
                    if cancel.clicked() {
                        self.buttons.delete_layer = None;
                    }
                    let confirm =
                        ui.button(i18n::label_for_key("ui.modset.confirm_delete", "Delete"));
                    self.note_content(&confirm);
                    crate::widgets::warn_hover(ui, confirm.rect, question);
                    record_pick_rect(ui.ctx(), "modset:confirm-delete", confirm.rect);
                    if confirm.clicked() {
                        if let Some(sets) = self.model["gamepad"]["navi"]["modset"].as_array_mut() {
                            sets.remove(index);
                        }
                        self.buttons.delete_layer = None;
                        self.buttons.situation = Situation::Desktop;
                        self.buttons.close_dock();
                    }
                });
                // Close (Esc or the pad) cancels in the verb close ladder.
            }
            self.show_errors_for_prefix(ui, &format!("{prefix}.bindings"));
        } else {
            self.buttons.delete_layer = None;
        }
        self.show_exact_field_error(ui, "gamepad.navi.modset");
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
    if let Some(note) = layer_tooltip(model, set) {
        view.tooltip = note;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_layers_inherit_base_directly_and_badge_only_their_activators() {
        let mut model = template_model().clone();
        model["gamepad"]["navi"]["modset"][3]["bindings"] = json!({});
        let view = callout_view(Template::Xbox, &model, &Situation::Set(3), "BTN_DPAD_UP");
        assert_eq!(view.raw.as_deref(), Some("key.up"));
        assert!(view.dimmed && !view.accent);
        assert!(view.detail.is_empty());
        assert!(view.tooltip.contains("Inherits Base, not its components"));
        for activation in ["hold", "toggle", "mixed"] {
            model["gamepad"]["navi"]["xhb"]["activation"] = json!(activation);
            assert_eq!(
                activation_badge(&model, 0),
                crate::widgets::segmented_option_label(activation)
            );
            assert_eq!(activation_badge(&model, 2), "Hold Only");
            assert_eq!(activation_badge(&model, 3), "Hold Only");
        }
        let other = callout_view(Template::Xbox, &model, &Situation::Set(0), "BTN_TR");
        assert!(
            other.badge.is_none(),
            "another layer's activator is inherited"
        );
        let trigger = callout_view(Template::Xbox, &model, &Situation::Set(2), "BTN_TL2");
        assert_eq!(trigger.badge.as_deref(), Some("Activator Pull"));
        assert_eq!(trigger.main, "Decel");
        assert_eq!(trigger.detail, "Hold Only");
    }
}
