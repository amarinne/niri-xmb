//! Modset list editing shares the existing binding dock and grid.
use super::*;
use niri_xmb::config::{GamepadModsetConfig, MODSET_MAX_COUNT, XHB_TAP_MAX_MS, XHB_TAP_MIN_MS};

pub(super) fn set_label(model: &Value, index: usize) -> String {
    let sets: Vec<GamepadModsetConfig> =
        serde_json::from_value(model["gamepad"]["navi"]["modset"].clone()).unwrap_or_default();
    niri_xmb::config::modset_label(&sets, index)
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

pub(super) fn activator_label(model: &Value, index: usize) -> String {
    codes(&model["gamepad"]["navi"]["modset"][index]["activator"])
        .into_iter()
        .collect::<Vec<_>>()
        .join(" + ")
}

pub(super) fn new_modset_seed(model: &Value) -> Option<Value> {
    if modset_count(model) >= MODSET_MAX_COUNT {
        return None;
    }
    let names: BTreeSet<_> = model["gamepad"]["navi"]["modset"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|set| set["name"].as_str().map(str::trim))
        .collect();
    let name = (1..)
        .map(|number| format!("Mod set {number}"))
        .find(|name| !names.contains(name.as_str()))?;
    let input = BUTTONS
        .iter()
        .map(|(code, _)| *code)
        .chain(MODSET_AXES.iter().copied())
        .find(|input| {
            !model["gamepad"]["navi"]["modset"]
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
    Some(json!({"name": name, "activator": [input], "bindings": {}}))
}

impl StudioApp {
    pub(super) fn add_modset(&mut self) {
        if let Some(seed) = new_modset_seed(&self.model) {
            let index = modset_count(&self.model);
            if let Some(sets) = self.model["gamepad"]["navi"]["modset"].as_array_mut() {
                sets.push(seed);
                self.buttons.situation = Situation::Set(index);
                self.buttons.close_dock();
            }
        }
    }

    pub(super) fn modset_fields(&mut self, ui: &mut Ui, index: usize) {
        let prefix = format!("gamepad.navi.modset.{index}");
        self.text_field_row(ui, &format!("{prefix}.name"), "Modset name", None);
        self.modset_activator_field(ui, &format!("{prefix}.activator"));
        ui.label(RichText::new("Buttons and ABS_Z / ABS_RZ, separated by commas. Composed and trigger activators are hold-only.").size(10.).color(TEXT_DIM));
        let delete = ui.small_button(i18n::label_for_key("ui.modset.delete", "Delete modset"));
        self.note_content(&delete);
        record_pick_rect(ui.ctx(), "modset:delete", delete.rect);
        if delete.clicked() {
            if let Some(sets) = self.model["gamepad"]["navi"]["modset"].as_array_mut() {
                sets.remove(index);
            }
            self.buttons.situation = Situation::Desktop;
            self.buttons.close_dock();
        }
        self.show_errors_for_prefix(ui, &format!("{prefix}.bindings"));
    }

    fn modset_activator_field(&mut self, ui: &mut Ui, path: &str) {
        let value = get_path(&self.model, path).cloned().unwrap_or(Value::Null);
        let id = ui.make_persistent_id(path);
        let mut draft: (Value, String) = ui
            .ctx()
            .data_mut(|data| data.get_temp(id))
            .unwrap_or_else(|| {
                (
                    value.clone(),
                    value
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            });
        if draft.0 != value {
            draft = (
                value.clone(),
                value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        crate::widgets::field_row_path(ui, Some(path), "Activator inputs", |ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut draft.1)
                    .id(id)
                    .desired_width(360.),
            );
            self.note_content(&response);
            record_pick_rect(ui.ctx(), "modset:activator", response.rect);
            if response.changed() {
                let value = json!(draft.1.split(',').map(str::trim).collect::<Vec<_>>());
                set_json_path(&mut self.model, path, value.clone());
                draft.0 = value;
            }
            response.changed()
        });
        ui.ctx().data_mut(|data| data.insert_temp(id, draft));
        self.show_field_error(ui, path);
    }

    pub(super) fn xhb_controls(&mut self, ui: &mut Ui) {
        crate::widgets::collapse_unless_set(ui, "xhb-settings");
        crate::widgets::collapsible_frame(
            ui,
            egui::Frame::NONE,
            "xhb-settings",
            "Modset settings",
            |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} / {MODSET_MAX_COUNT} modsets",
                        modset_count(&self.model)
                    ))
                    .size(10.)
                    .color(TEXT_DIM),
                );
                self.bool_field(ui, "gamepad.navi.xhb.enabled", "Enable modsets");
                self.bool_field(ui, "gamepad.navi.xhb.overlay", "Show learning overlay");
                self.bool_field(
                    ui,
                    "gamepad.navi.xhb.overlay_always",
                    "Show between activations",
                );
                self.segmented_field(
                    ui,
                    "gamepad.navi.xhb.activation",
                    "Activation",
                    &["hold", "toggle", "mixed"],
                );
                self.bool_field(
                    ui,
                    "gamepad.navi.xhb.return_after_action",
                    "Clear latch after action",
                );
                self.numeric_field(
                    ui,
                    "gamepad.navi.xhb.tap_ms",
                    "Tap window",
                    NumericSpec::new(XHB_TAP_MIN_MS, XHB_TAP_MAX_MS, 180.0..=380.0, 1.0, Unit::Ms),
                );
                ui.label(RichText::new("Hold selects while pressed. Toggle latches a clean tap. Mixed latches a clean tap within the tap window. Unbound buttons use Base.").size(10.).color(TEXT_DIM));
            },
        );
        self.show_exact_field_error(ui, "gamepad.navi.modset");
    }
}

pub(super) fn set_callout(view: &mut CalloutView, model: &Value, set: usize, code: &str) {
    if set_modifier(model, set, code) {
        view.badge = Some("Activator".into());
        view.detail = "Base tap when unused".into();
        view.main = current_action(model, &Situation::Desktop, code)
            .as_deref()
            .map_or_else(|| "—".into(), action_label);
    } else if current_action(model, &Situation::Set(set), code).is_some() {
        view.accent = true;
        view.detail = set_label(model, set);
    } else {
        let action = current_action(model, &Situation::Desktop, code);
        view.main = action.as_deref().map_or_else(|| "—".into(), action_label);
        view.detail = "(Base)".into();
        view.dimmed = true;
        if action.is_none()
            && let Some(role) = pedal_role(model, code)
        {
            view.main = role.into();
            view.detail.clear();
            view.dimmed = false;
        }
    }
    view.tooltip
        .push_str("\nModset binding overrides Base. Activator buttons keep their Base tap.");
}
