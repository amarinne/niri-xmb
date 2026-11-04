//! Shoulder set views share the existing dock and binding model.
use super::diff::{ChangeKind, DefaultChange};
use super::*;
use niri_xmb::config::{XHB_DOUBLE_TAP_MAX_MS, XHB_DOUBLE_TAP_MIN_MS, XhbSet};

fn activation_help_key(activation: &str) -> &'static str {
    match activation {
        "toggle" => "ui.xhb.help_toggle",
        "mixed" => "ui.xhb.help_mixed",
        _ => "ui.xhb.help_hold",
    }
}

fn activation_help_fallback(activation: &str) -> &'static str {
    match activation {
        "toggle" => {
            "Tap L1 or R1 to latch a set. Tap the latched shoulder again to return to Base."
        }
        "mixed" => {
            "Hold L1 or R1, or tap to latch a set. Tap the latched shoulder again to return to Base. Hold both in order for L>R or R<L."
        }
        _ => "Hold L1 or R1. Double-tap and hold for LL or RR. Hold both in order for L>R or R<L.",
    }
}

impl StudioApp {
    pub(super) fn xhb_controls(&mut self, ui: &mut Ui) {
        crate::widgets::collapse_unless_set(ui, "xhb-settings");
        crate::widgets::collapsible_frame(
            ui,
            egui::Frame::NONE,
            "xhb-settings",
            "L1 / R1 sets",
            |ui| {
                self.bool_field(ui, "gamepad.navi.xhb.enabled", "Enable shoulder sets");
                self.bool_field(ui, "gamepad.navi.xhb.overlay", "Show learning overlay");
                self.bool_field(ui, "gamepad.navi.xhb.overlay_always", "Always in Desktop");
                let activation = self.activation_field(ui);
                self.return_after_action_field(ui);
                ui.add_enabled_ui(activation != "toggle", |ui| {
                    self.numeric_field(
                        ui,
                        "gamepad.navi.xhb.double_tap_ms",
                        "Tap window",
                        NumericSpec::new(
                            XHB_DOUBLE_TAP_MIN_MS,
                            XHB_DOUBLE_TAP_MAX_MS,
                            180.0..=380.0,
                            1.0,
                            Unit::Ms,
                        ),
                    );
                });
                ui.label(
                    RichText::new(i18n::label_for_key(
                        activation_help_key(&activation),
                        activation_help_fallback(&activation),
                    ))
                    .size(10.0)
                    .color(TEXT_DIM),
                );
                ui.label(
                    RichText::new(i18n::label_for_key(
                        "ui.xhb.help_fallback",
                        "Unassigned buttons use legacy Holds, then Base. Trigger speed pedals stay active.",
                    ))
                    .size(10.0)
                    .color(TEXT_DIM),
                );
                if activation != "hold" {
                    ui.label(
                        RichText::new(i18n::label_for_key(
                            "ui.xhb.hold_only_note",
                            "Double-tap sets (LL, RR) apply in Hold mode.",
                        ))
                        .size(10.0)
                        .color(TEXT_DIM),
                    );
                }
                self.show_all_sets_field(ui);
            },
        );
    }

    /// The stored activation mode, or `hold` while the key is absent.
    fn activation_field(&mut self, ui: &mut Ui) -> String {
        let mut activation = get_path(&self.model, "gamepad.navi.xhb.activation")
            .and_then(Value::as_str)
            .unwrap_or("hold")
            .to_string();
        let changed = crate::widgets::field_row_path(
            ui,
            Some("gamepad.navi.xhb.activation"),
            "Activation",
            |ui| {
                let mut changed = false;
                ui.horizontal_wrapped(|ui| {
                    for option in ["hold", "toggle", "mixed"] {
                        changed |= ui
                            .selectable_value(
                                &mut activation,
                                option.to_string(),
                                crate::widgets::segmented_option_label(option),
                            )
                            .changed();
                    }
                });
                changed
            },
        );
        if changed {
            set_json_path(
                &mut self.model,
                "gamepad.navi.xhb.activation",
                Value::String(activation.clone()),
            );
        }
        self.show_field_error(ui, "gamepad.navi.xhb.activation");
        activation
    }

    /// The long label does not fit the shared right-aligned label column, so
    /// the checkbox starts in that column and its label runs to the right.
    fn return_after_action_field(&mut self, ui: &mut Ui) {
        let path = "gamepad.navi.xhb.return_after_action";
        let mut value = get_path(&self.model, path)
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let label = i18n::label_for_key(path, "Return after a set action");
        let changed = ui
            .horizontal(|ui| {
                ui.add_space(crate::widgets::stable_label_width(ui));
                let response = ui.add(egui::Checkbox::new(
                    &mut value,
                    RichText::new(label).size(10.5),
                ));
                if let Some(hover) = i18n::hover_for(Some(path), label) {
                    response.on_hover_text(hover).changed()
                } else {
                    response.changed()
                }
            })
            .inner;
        if changed {
            set_json_path(&mut self.model, path, Value::Bool(value));
        }
        self.show_field_error(ui, path);
    }

    fn show_all_sets_field(&mut self, ui: &mut Ui) {
        let mut show_all = self.buttons.show_all_sets;
        let changed = crate::widgets::field_row_path(
            ui,
            None,
            i18n::label_for_key("ui.xhb.show_all_sets", "Show all sets"),
            |ui| ui.checkbox(&mut show_all, "").changed(),
        );
        if changed {
            self.buttons.show_all_sets = show_all;
            crate::prefs::store_show_all_sets(show_all);
        }
    }
}

pub(super) fn set_callout(view: &mut CalloutView, model: &Value, set: XhbSet, code: &str) {
    let modifier = matches!(
        (set, code),
        (
            XhbSet::L | XhbSet::Ll | XhbSet::LThenR | XhbSet::RThenL,
            "BTN_TL"
        ) | (
            XhbSet::R | XhbSet::Rr | XhbSet::LThenR | XhbSet::RThenL,
            "BTN_TR"
        )
    );
    if modifier {
        view.badge = Some("Held".into());
        view.detail = "Base tap when unused".into();
        view.main = current_action(model, &Situation::Desktop, code)
            .as_deref()
            .map_or_else(|| "—".into(), action_label);
    } else if current_action(model, &Situation::Set(set), code).is_some() {
        view.accent = true;
        view.detail = set.label().into();
    } else {
        // Show fallback for the known shoulder holds. Other physical inputs
        // (including the speed pedals) may activate a more specific Hold.
        let held = match set {
            XhbSet::L | XhbSet::Ll => vec![evdev_code("BTN_TL")],
            XhbSet::R | XhbSet::Rr => vec![evdev_code("BTN_TR")],
            _ => vec![evdev_code("BTN_TL"), evdev_code("BTN_TR")],
        };
        let mut active = None;
        for name in hold_names(model) {
            let layer = &model["gamepad"]["navi"]["layers"][&name];
            let inputs = codes(&layer["hold"]);
            if !inputs.is_empty()
                && inputs.iter().all(|input| held.contains(&evdev_code(input)))
                && active
                    .as_ref()
                    .is_none_or(|(count, _)| inputs.len() > *count)
            {
                active = Some((inputs.len(), layer));
            }
        }
        let legacy = active.and_then(|(_, layer)| layer_binding(layer, code).map(str::to_string));
        let action = legacy.or_else(|| current_action(model, &Situation::Desktop, code));
        view.main = action.as_deref().map_or_else(|| "—".into(), action_label);
        view.detail = "(Hold / Base)".into();
        view.dimmed = true;
        if action.is_none()
            && let Some(role) = pedal_role(model, code)
        {
            view.main = role.to_string();
            view.detail.clear();
            view.dimmed = false;
        }
    }
    view.tooltip.push_str(
        "\nSet binding overrides legacy Holds and Base. Modifier buttons keep their Base tap.",
    );
}

pub(super) fn set_changes(model: &Value, template: Template) -> Vec<DefaultChange> {
    let mut changes = Vec::new();
    for set in XhbSet::ALL {
        if let Some(bindings) = model["gamepad"]["navi"]["xhb"][set.key()].as_object() {
            for (code, action) in bindings {
                changes.push(DefaultChange {
                    kind: ChangeKind::Set(set),
                    code: code.clone(),
                    label: format!("{} · {}", button_face_label(template, code), set.label()),
                    current: action
                        .as_str()
                        .map_or_else(|| "nothing".into(), action_label),
                    default: "Hold / Base".into(),
                });
            }
        }
    }
    changes
}

fn evdev_code(button: &str) -> Option<u16> {
    niri_xmb::config::gamepad_button_code(button).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_help_text_follows_the_mode() {
        assert_eq!(activation_help_key("hold"), "ui.xhb.help_hold");
        assert_eq!(activation_help_key("toggle"), "ui.xhb.help_toggle");
        assert_eq!(activation_help_key("mixed"), "ui.xhb.help_mixed");
        assert_eq!(activation_help_key("anything-else"), "ui.xhb.help_hold");

        assert!(activation_help_fallback("hold").contains("Double-tap"));
        assert!(!activation_help_fallback("toggle").contains("Double-tap"));
        assert!(!activation_help_fallback("mixed").contains("Double-tap"));
        assert!(activation_help_fallback("toggle").contains("latch"));
    }
}
