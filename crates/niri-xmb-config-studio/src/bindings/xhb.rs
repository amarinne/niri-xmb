//! Shoulder set views share the existing dock and binding model.
use super::*;
use niri_xmb::config::{XHB_DOUBLE_TAP_MAX_MS, XHB_DOUBLE_TAP_MIN_MS, XhbSet};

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
                self.numeric_field(
                    ui,
                    "gamepad.navi.xhb.double_tap_ms",
                    "Double-tap window",
                    NumericSpec::new(
                        XHB_DOUBLE_TAP_MIN_MS,
                        XHB_DOUBLE_TAP_MAX_MS,
                        180.0..=380.0,
                        1.0,
                        Unit::Ms,
                    ),
                );
                ui.label(RichText::new("Hold L1 or R1. Double-tap and hold for LL or RR. Hold both in order for L>R or R<L.").size(10.0).color(TEXT_DIM));
                ui.label(RichText::new("Unassigned buttons use legacy Holds, then Base. Trigger speed pedals stay active.").size(10.0).color(TEXT_DIM));
            },
        );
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
