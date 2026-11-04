//! Display labels and resolved fallbacks for bindings. The label helpers keep
//! an action id raw until the caller chooses a compact or long form, so the
//! same resolved action is formatted exactly once.

use super::studio::studio_fallback_text;
use super::*;

/// Short action text for a cross cell. The cell is narrower than a callout row,
/// so the long Niri names are abbreviated; the tooltip keeps the full action.
pub(super) fn action_cell_label(action: &str) -> String {
    match action {
        "niri.focus-workspace-prev" => "Prev workspace".to_string(),
        "niri.focus-workspace-next" => "Next workspace".to_string(),
        "niri.focus-window-prev" => "Prev window".to_string(),
        "niri.focus-window-next" => "Next window".to_string(),
        "niri.move-window-workspace-prev" => "Window to prev ws".to_string(),
        "niri.move-window-workspace-next" => "Window to next ws".to_string(),
        "niri.move-column-left" => "Column left".to_string(),
        "niri.move-column-right" => "Column right".to_string(),
        "niri.focus-monitor-prev" => "Prev monitor".to_string(),
        "niri.focus-monitor-next" => "Next monitor".to_string(),
        "niri.move-window-monitor-prev" => "Window to prev mon".to_string(),
        "niri.move-window-monitor-next" => "Window to next mon".to_string(),
        "niri.toggle-overview" => "Overview".to_string(),
        "niri.close-window" => "Close window".to_string(),
        _ => action_label(action),
    }
}

/// Trigger or layby axis in the selected layout's terms.
pub(super) fn axis_label(template: Template, axis: &str) -> String {
    match axis {
        "ABS_Z" => match template {
            Template::Ds4 => "L2",
            Template::Switch => "ZL",
            Template::Xbox => "LT",
        },
        "ABS_RZ" => match template {
            Template::Ds4 => "R2",
            Template::Switch => "ZR",
            Template::Xbox => "RT",
        },
        other => other,
    }
    .to_string()
}

/// What a bound action does, in plain words. Custom or unknown ids stay raw so
/// a hand-written value is never hidden.
pub(super) fn action_label(action: &str) -> String {
    if let Some(key) = action.strip_prefix("key.") {
        return match key {
            "esc" => "Esc".to_string(),
            "enter" | "return" => "Enter".to_string(),
            "space" => "Space".to_string(),
            "tab" => "Tab".to_string(),
            "leftctrl" => "Ctrl".to_string(),
            "leftshift" => "Shift".to_string(),
            "leftalt" => "Alt".to_string(),
            "leftmeta" => "Super".to_string(),
            "backspace" => "Backspace".to_string(),
            "delete" | "del" => "Delete".to_string(),
            "up" => "Up".to_string(),
            "down" => "Down".to_string(),
            "left" => "Left".to_string(),
            "right" => "Right".to_string(),
            other => other.to_ascii_uppercase(),
        };
    }
    match action {
        "up" => "Select up",
        "down" => "Select down",
        "left" => "Select left",
        "right" => "Select right",
        "tab" => "Next output",
        "back" => "Previous output",
        "confirm" => "Activate",
        "close" => "Close popup",
        "open" => "Open popup",
        "pointer.left" => "Left click",
        "pointer.right" => "Right click",
        "pointer.middle" => "Middle click",
        "pointer.back" => "Back mouse button",
        "pointer.forward" => "Forward mouse button",
        "pointer.move-up" => "Move pointer up",
        "pointer.move-down" => "Move pointer down",
        "pointer.move-left" => "Move pointer left",
        "pointer.move-right" => "Move pointer right",
        "pointer.scroll-up" => "Scroll up",
        "pointer.scroll-down" => "Scroll down",
        "pointer.scroll-left" => "Scroll left",
        "pointer.scroll-right" => "Scroll right",
        "xmb.open" => "Open popup",
        "niri.focus-workspace-prev" => "Previous workspace",
        "niri.focus-workspace-next" => "Next workspace",
        "niri.focus-window-prev" => "Previous window",
        "niri.focus-window-next" => "Next window",
        "niri.move-window-workspace-prev" => "Move window to previous workspace",
        "niri.move-window-workspace-next" => "Move window to next workspace",
        "niri.move-column-left" => "Move column left",
        "niri.move-column-right" => "Move column right",
        "niri.focus-monitor-prev" => "Previous monitor",
        "niri.focus-monitor-next" => "Next monitor",
        "niri.move-window-monitor-prev" => "Move window to previous monitor",
        "niri.move-window-monitor-next" => "Move window to next monitor",
        "niri.toggle-overview" => "Toggle overview",
        "niri.close-window" => "Close window",
        _ => return action.to_string(),
    }
    .to_string()
}

/// A face name for text that joins inputs with " + ". Switch's "-" and "+"
/// labels would otherwise read as separators, so they become words here; the
/// callout on the controller keeps the glyph.
pub(super) fn combo_face_label(template: Template, code: &str) -> &'static str {
    match button_face_label(template, code) {
        "-" => "Minus",
        "+" => "Plus",
        other => other,
    }
}

/// The input names a hold layer lists. An empty list still names the segment.
pub(super) fn hold_inputs_label(template: Template, layer: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(holds) = layer["hold"].as_array() {
        for hold in holds.iter().filter_map(Value::as_str) {
            parts.push(match hold {
                "ABS_Z" | "ABS_RZ" => axis_label(template, hold),
                other => combo_face_label(template, other).to_string(),
            });
        }
    }
    if parts.is_empty() {
        "(no input)".to_string()
    } else {
        parts.join(" + ")
    }
}

/// "Hold LB" / "Hold LT + RT" / "Hold (no input)".
pub(super) fn hold_label(template: Template, layer: &Value) -> String {
    format!("Hold {}", hold_inputs_label(template, layer))
}

pub(super) fn combo_label(template: Template, combo: &Value) -> String {
    let names = combo
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|code| combo_face_label(template, code).to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if names.is_empty() {
        "not set".to_string()
    } else {
        names.join(" + ")
    }
}

/// True for the shoulder buttons that act as set modifiers rather than
/// binding targets inside a set.
pub(super) fn set_modifier(set: XhbSet, code: &str) -> bool {
    matches!(
        (set, code),
        (
            XhbSet::L | XhbSet::Ll | XhbSet::LThenR | XhbSet::RThenL,
            "BTN_TL"
        ) | (
            XhbSet::R | XhbSet::Rr | XhbSet::LThenR | XhbSet::RThenL,
            "BTN_TR"
        )
    )
}

fn evdev_code(button: &str) -> Option<u16> {
    niri_xmb::config::gamepad_button_code(button).ok()
}

/// The longest matching legacy Hold for a set's shoulder inputs, if any.
fn active_legacy_hold(model: &Value, set: XhbSet) -> Option<(String, &Value)> {
    let held = match set {
        XhbSet::L | XhbSet::Ll => vec![evdev_code("BTN_TL")],
        XhbSet::R | XhbSet::Rr => vec![evdev_code("BTN_TR")],
        _ => vec![evdev_code("BTN_TL"), evdev_code("BTN_TR")],
    };
    let mut active: Option<(usize, String, &Value)> = None;
    for name in hold_names(model) {
        let layer = &model["gamepad"]["navi"]["layers"][&name];
        let inputs = codes(&layer["hold"]);
        if !inputs.is_empty()
            && inputs.iter().all(|input| held.contains(&evdev_code(input)))
            && active
                .as_ref()
                .is_none_or(|(count, _, _)| inputs.len() > *count)
        {
            active = Some((inputs.len(), name, layer));
        }
    }
    active.map(|(_, name, layer)| (name, layer))
}

/// The action a set slot resolves to: its own binding, then the matching
/// legacy Hold, then Base. Modifier buttons always keep their Base tap.
pub(super) fn resolved_set_action(model: &Value, set: XhbSet, code: &str) -> Option<String> {
    if set_modifier(set, code) {
        return current_action(model, &Situation::Desktop, code);
    }
    current_action(model, &Situation::Set(set), code)
        .or_else(|| {
            active_legacy_hold(model, set)
                .and_then(|(_, layer)| layer_binding(layer, code).map(str::to_string))
        })
        .or_else(|| current_action(model, &Situation::Desktop, code))
}

/// The removal label for the dock's primary choice. Base and Popup removal
/// disables the input, so only those keep "Nothing".
pub(super) fn removal_label(situation: &Situation) -> &'static str {
    match situation {
        Situation::Set(_) => i18n::label_for_key("ui.buttons.set_fallback", "Use Hold / Base"),
        Situation::Hold(_) => i18n::label_for_key("ui.buttons.hold_fallback", "Use Base"),
        Situation::Studio => i18n::label_for_key("ui.buttons.studio_fallback", "Use Base"),
        Situation::Desktop | Situation::Popup => "Nothing",
    }
}

/// The label for a default choice that resolves to no stored action.
pub(super) fn default_removal_label(situation: &Situation) -> &'static str {
    match situation {
        Situation::Set(_) => {
            i18n::label_for_key("ui.buttons.default_set_fallback", "Default: Hold / Base")
        }
        Situation::Hold(_) => {
            i18n::label_for_key("ui.buttons.default_hold_fallback", "Default: Base")
        }
        Situation::Studio => {
            i18n::label_for_key("ui.buttons.default_studio_fallback", "Default: Base")
        }
        Situation::Desktop | Situation::Popup => "Default: nothing",
    }
}

/// What acts when the edited situation has no binding: the display action and
/// its source, for example `("Left click", "Base")` or `("Scroll up", "Hold LB")`.
pub(super) fn fallback_text(
    model: &Value,
    template: Template,
    situation: &Situation,
    code: &str,
) -> Option<(String, String)> {
    match situation {
        Situation::Set(set) if !set_modifier(*set, code) => {
            if let Some((_, layer)) = active_legacy_hold(model, *set)
                && let Some(action) = layer_binding(layer, code)
            {
                return Some((action_label(action), hold_label(template, layer)));
            }
            base_fallback(model, code)
        }
        Situation::Hold(_) => base_fallback(model, code),
        Situation::Studio => studio_fallback_text(model, code),
        Situation::Desktop | Situation::Popup | Situation::Set(_) => None,
    }
}

pub(super) fn base_fallback(model: &Value, code: &str) -> Option<(String, String)> {
    if let Some(action) = current_action(model, &Situation::Desktop, code) {
        return Some((action_label(&action), "Base".to_string()));
    }
    pedal_role(model, code).map(|role| (role.to_string(), "speed pedal".to_string()))
}

/// What one stick drives in the selected situation, derived from the pointer
/// and scroll consumer settings instead of assuming the default assignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StickRoles {
    pub main: String,
    pub detail: String,
    pub tooltip: String,
    pub dimmed: bool,
}

fn model_str<'a>(model: &'a Value, path: &str, default: &'a str) -> &'a str {
    get_path(model, path)
        .and_then(Value::as_str)
        .unwrap_or(default)
}

pub(super) fn stick_roles(model: &Value, situation: &Situation, left: bool) -> StickRoles {
    let side = if left { "left" } else { "right" };
    let pointer_enabled = get_path(model, "gamepad.navi.pointer.enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let scroll_enabled = get_path(model, "gamepad.navi.pointer.scroll_enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let pointer_stick = model_str(model, "gamepad.navi.pointer.stick", "left");
    let scroll_stick = model_str(model, "gamepad.navi.pointer.scroll_stick", "right");
    let pointer_source = model_str(model, "gamepad.navi.pointer.source", "auto");
    let scroll_source = model_str(model, "gamepad.navi.pointer.scroll_source", "auto");
    let pointer = pointer_enabled && pointer_source != "dpad" && pointer_stick == side;
    let scroll = scroll_enabled && scroll_source != "dpad" && scroll_stick == side;
    let popup = matches!(situation, Situation::Popup);
    let scroll_inactive = scroll && popup;
    let mut main = Vec::new();
    let mut tooltip = Vec::new();
    if pointer {
        main.push("Pointer".to_string());
        tooltip.push("Pointer stays active in every situation.");
    }
    if scroll {
        if scroll_inactive {
            main.push(
                i18n::label_for_key("ui.buttons.stick_scroll_inactive", "Scroll inactive")
                    .to_string(),
            );
            tooltip.push("Scroll is inactive while the popup is open.");
        } else {
            main.push("Scroll".to_string());
            tooltip.push("Scroll follows this stick outside the popup.");
        }
    }
    if main.is_empty() {
        main.push("—".to_string());
        tooltip.push("No pointer or scroll uses this stick.");
    }
    StickRoles {
        main: main.join(" + "),
        detail: if scroll_inactive {
            i18n::label_for_key(
                "ui.buttons.stick_popup_detail",
                "Inactive while popup is open",
            )
            .to_string()
        } else {
            String::new()
        },
        tooltip: tooltip.join("\n"),
        dimmed: !pointer && !scroll,
    }
}

/// The inspector line's parts: this control's Desktop and Popup actions, each
/// set override, and each Hold.
pub(super) fn inspector_parts(model: &Value, template: Template, code: &str) -> Vec<String> {
    let desktop = current_action(model, &Situation::Desktop, code);
    let popup = current_action(model, &Situation::Popup, code);
    let mut parts = vec![
        format!(
            "Desktop: {}",
            desktop
                .as_deref()
                .map_or_else(|| "—".to_string(), action_label)
        ),
        format!(
            "Popup open: {}",
            popup
                .as_deref()
                .map_or_else(|| "—".to_string(), action_label)
        ),
    ];
    for set in XhbSet::ALL {
        if let Some(action) = current_action(model, &Situation::Set(set), code) {
            parts.push(format!("{}: {}", set.label(), action_label(&action)));
        }
    }
    for name in hold_names(model) {
        let layer = &model["gamepad"]["navi"]["layers"][name];
        let label = hold_label(template, layer);
        let text = if let Some(action) = layer_binding(layer, code) {
            action_label(action)
        } else if codes(&layer["hold"]).contains(code) {
            "Held".to_string()
        } else {
            format!(
                "{} (Desktop)",
                desktop
                    .as_deref()
                    .map_or_else(|| "—".to_string(), action_label)
            )
        };
        parts.push(format!("{label}: {text}"));
    }
    if let Some(action) = current_action(model, &Situation::Studio, code) {
        parts.push(format!("In the studio: {}", action_label(&action)));
    }
    parts
}
