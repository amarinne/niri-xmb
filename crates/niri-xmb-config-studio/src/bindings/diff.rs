//! Defaults diff, per-change revert, and Reset-all for the Buttons page.
//! Moved out of `bindings.rs` so the page layout stays under the file limit.

use super::studio::studio_changes;
use super::xhb::set_changes;
use super::*;

/// One difference between the current model and the daemon defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DefaultChange {
    pub(super) kind: ChangeKind,
    /// Button code, hold name, or empty for a combo.
    pub(super) code: String,
    pub(super) label: String,
    pub(super) current: String,
    pub(super) default: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ChangeKind {
    Desktop,
    Popup,
    Hold(String),
    Set(XhbSet),
    Studio,
    ComboOpen,
    ComboToggle,
}

pub(super) fn default_changes(template: Template, model: &Value) -> Vec<DefaultChange> {
    let defaults = &template_model()["gamepad"];
    let mut changes = set_changes(model, template);
    changes.extend(studio_changes(model, template));
    for (kind, path) in [("Desktop", "navi.bindings"), ("Popup", "buttons")] {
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
                kind: if kind == "Desktop" {
                    ChangeKind::Desktop
                } else {
                    ChangeKind::Popup
                },
                code: code.clone(),
                label: format!("{} · {kind}", button_face_label(template, &code)),
                current: now.map_or_else(|| "nothing".to_string(), action_label),
                default: was.map_or_else(|| "nothing".to_string(), action_label),
            });
        }
    }
    let current_layers = model["gamepad"]["navi"]["layers"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let default_layers = defaults["navi"]["layers"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let names = current_layers
        .keys()
        .chain(default_layers.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    for name in names {
        let now = current_layers.get(&name);
        let was = default_layers.get(&name);
        if now == was {
            continue;
        }
        // A hold change is one entry even when it moves several actions.
        changes.push(DefaultChange {
            kind: ChangeKind::Hold(name.clone()),
            code: name.clone(),
            label: match now.or(was) {
                Some(layer) => hold_label(template, layer),
                None => format!("Hold {name}"),
            },
            current: now.map_or_else(
                || "not set".to_string(),
                |layer| hold_summary(template, layer),
            ),
            default: was.map_or_else(
                || "not set".to_string(),
                |layer| hold_summary(template, layer),
            ),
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
        ChangeKind::Set(set) => apply_picker_choice(
            model,
            &Situation::Set(*set),
            &change.code,
            PickerChoice::Default,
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
        ChangeKind::Popup => {
            let action = default_action(&Situation::Popup, &change.code);
            set_or_remove(model, "gamepad.buttons", &change.code, action.as_deref());
        }
        ChangeKind::Hold(name) => {
            let defaults = &template_model()["gamepad"]["navi"]["layers"][name];
            if defaults.is_null() {
                if let Some(layers) = model["gamepad"]["navi"]["layers"].as_object_mut() {
                    layers.remove(name);
                }
            } else {
                model["gamepad"]["navi"]["layers"][name] = defaults.clone();
            }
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

/// Replace the three gamepad binding maps, six shoulder-set maps, and both
/// press-together combos with the daemon defaults, and drop the studio
/// table (an absent table is the built-in studio keys). Shoulder-set
/// enable, timing, and overlay settings stay as they are. The caller
/// records one history step for the whole replacement.
pub(super) fn reset_bindings_model(model: &mut Value) {
    if let Some(navi) = model["gamepad"]["navi"].as_object_mut() {
        navi.remove("studio");
    }
    let defaults = niri_xmb::config::GamepadConfig::default();
    let buttons = serde_json::to_value(defaults.buttons).unwrap_or(Value::Null);
    let bindings = serde_json::to_value(defaults.navi.bindings).unwrap_or(Value::Null);
    let layers = serde_json::to_value(defaults.navi.layers).unwrap_or(Value::Null);
    let open_combo = serde_json::to_value(defaults.open_combo).unwrap_or(Value::Null);
    let toggle = serde_json::to_value(defaults.mode.toggle).unwrap_or(Value::Null);
    set_json_path(model, "gamepad.buttons", buttons);
    set_json_path(model, "gamepad.navi.bindings", bindings);
    set_json_path(model, "gamepad.navi.layers", layers);
    for set in XhbSet::ALL {
        set_json_path(model, &format!("gamepad.navi.xhb.{}", set.key()), json!({}));
    }
    set_json_path(model, "gamepad.open_combo", open_combo);
    set_json_path(model, "gamepad.mode.toggle", toggle);
}
