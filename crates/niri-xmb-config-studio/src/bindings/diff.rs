//! Defaults diff, per-change revert, and Reset-all for the Buttons page.
//! Moved out of `bindings.rs` so the page layout stays under the file limit.

use super::studio::studio_changes;
use super::*;

/// One difference between the current model and the daemon defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DefaultChange {
    pub(super) kind: ChangeKind,
    /// Button code, or empty for a modset list or combo.
    pub(super) code: String,
    pub(super) label: String,
    pub(super) current: String,
    pub(super) default: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ChangeKind {
    Desktop,
    Popup(String),
    PopupConfirmButton,
    Modsets,
    Studio,
    ComboOpen,
    ComboToggle,
}

pub(super) fn default_changes(template: Template, model: &Value) -> Vec<DefaultChange> {
    let defaults = &template_model()["gamepad"];
    let mut changes = Vec::new();
    changes.extend(studio_changes(model, template));
    changes.extend(super::popup::popup_changes(model));
    for (kind, path) in [("Desktop", "navi.bindings")] {
        let current = get_path(model, &format!("gamepad.{path}"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let expected = get_path(defaults, path)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let codes = current
            .keys()
            .chain(expected.keys())
            .cloned()
            .collect::<BTreeSet<_>>();
        for code in codes {
            let now = current.get(&code).and_then(Value::as_str);
            let was = expected.get(&code).and_then(Value::as_str);
            if now == was {
                continue;
            }
            changes.push(DefaultChange {
                kind: ChangeKind::Desktop,
                code: code.clone(),
                label: format!("{} · {kind}", button_face_label(template, &code)),
                current: now.map_or_else(|| "nothing".to_string(), action_label),
                default: was.map_or_else(|| "nothing".to_string(), action_label),
            });
        }
    }
    if model["gamepad"]["navi"]["modset"] != defaults["navi"]["modset"] {
        changes.push(DefaultChange {
            kind: ChangeKind::Modsets,
            code: String::new(),
            label: "Modsets".into(),
            current: format!("{} entries", modset_count(model)),
            default: "Default modsets".into(),
        });
    }
    for kind in [ComboKind::Open, ComboKind::Toggle] {
        let now = codes(combo_value(&model["gamepad"], kind));
        let was = codes(combo_value(defaults, kind));
        if now == was {
            continue;
        }
        changes.push(DefaultChange {
            kind: if kind == ComboKind::Open {
                ChangeKind::ComboOpen
            } else {
                ChangeKind::ComboToggle
            },
            code: String::new(),
            label: kind.label().to_string(),
            current: combo_names(template, &now),
            default: combo_names(template, &was),
        });
    }
    changes
}

pub(super) fn revert_change(model: &mut Value, change: &DefaultChange) {
    match &change.kind {
        ChangeKind::Modsets => set_json_path(
            model,
            "gamepad.navi.modset",
            template_model()["gamepad"]["navi"]["modset"].clone(),
        ),
        ChangeKind::Studio => apply_picker_choice(
            model,
            &Situation::Studio,
            &change.code,
            PickerChoice::Default,
        ),
        ChangeKind::Desktop => {
            let action = default_action(&Situation::Desktop, &change.code);
            set_or_remove(
                model,
                "gamepad.navi.bindings",
                &change.code,
                action.as_deref(),
            );
        }
        ChangeKind::PopupConfirmButton => set_json_path(
            model,
            "gamepad.popup_confirm_button",
            template_model()["gamepad"]["popup_confirm_button"].clone(),
        ),
        ChangeKind::Popup(field) => {
            let path = format!("gamepad.popup.{}.{field}", change.code);
            let default = get_path(template_model(), &path).unwrap().clone();
            set_json_path(model, &path, default);
        }
        ChangeKind::ComboOpen => {
            let defaults = template_model()["gamepad"]["open_combo"].clone();
            set_json_path(model, "gamepad.open_combo", defaults);
        }
        ChangeKind::ComboToggle => {
            let defaults = template_model()["gamepad"]["mode"]["toggle"].clone();
            set_json_path(model, "gamepad.mode.toggle", defaults);
        }
    }
}

/// Replace the gamepad binding maps, modsets, and both
/// press-together combos with the daemon defaults, and drop the studio
/// table (an absent table is the built-in studio keys). Modset
/// enable, timing, and overlay settings stay as they are. The caller
/// records one history step for the whole replacement.
pub(super) fn reset_bindings_model(model: &mut Value) {
    if let Some(navi) = model["gamepad"]["navi"].as_object_mut() {
        navi.remove("studio");
    }
    let defaults = niri_xmb::config::GamepadConfig::default();
    let popup = serde_json::to_value(defaults.popup).unwrap_or(Value::Null);
    let bindings = serde_json::to_value(defaults.navi.bindings).unwrap_or(Value::Null);
    let modsets = serde_json::to_value(defaults.navi.modset).unwrap_or(Value::Null);
    let open_combo = serde_json::to_value(defaults.open_combo).unwrap_or(Value::Null);
    let toggle = serde_json::to_value(defaults.mode.toggle).unwrap_or(Value::Null);
    set_json_path(model, "gamepad.popup", popup);
    set_json_path(
        model,
        "gamepad.popup_confirm_button",
        serde_json::to_value(defaults.popup_confirm_button).unwrap(),
    );
    set_json_path(model, "gamepad.navi.bindings", bindings);
    set_json_path(model, "gamepad.navi.modset", modsets);
    set_json_path(model, "gamepad.open_combo", open_combo);
    set_json_path(model, "gamepad.mode.toggle", toggle);
}
