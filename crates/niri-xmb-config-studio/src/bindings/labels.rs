//! Display labels and resolved fallbacks for bindings. The label helpers keep
//! an action id raw until the caller chooses a compact or long form, so the
//! same resolved action is formatted exactly once.

use super::*;

/// Short action text for a cross cell. The cell is narrower than a callout row,
/// so the long Niri names are abbreviated; the tooltip keeps the full action.
pub(super) fn action_cell_label(action: &str) -> String {
    match action {
        "niri.focus-workspace-prev" => "Prev Workspace".to_string(),
        "niri.focus-workspace-next" => "Next Workspace".to_string(),
        "niri.focus-window-prev" => "Prev Window".to_string(),
        "niri.focus-window-next" => "Next Window".to_string(),
        "niri.move-window-workspace-prev" => "Window to Prev WS".to_string(),
        "niri.move-window-workspace-next" => "Window to Next WS".to_string(),
        "niri.move-column-left" => "Column Left".to_string(),
        "niri.move-column-right" => "Column Right".to_string(),
        "niri.focus-monitor-prev" => "Prev Monitor".to_string(),
        "niri.focus-monitor-next" => "Next Monitor".to_string(),
        "niri.move-window-monitor-prev" => "Window to Prev Mon".to_string(),
        "niri.move-window-monitor-next" => "Window to Next Mon".to_string(),
        "niri.toggle-overview" => "Overview".to_string(),
        "niri.close-window" => "Close Window".to_string(),
        _ => action_label(action),
    }
}

/// What a bound action does, in plain words. Custom or unknown ids stay raw so
/// a hand-written value is never hidden.
pub(super) fn action_label(action: &str) -> String {
    if let Some(keys) = action.strip_prefix("key.")
        && keys.contains('+')
    {
        return keys
            .split('+')
            .map(|key| action_label(&format!("key.{key}")))
            .collect::<Vec<_>>()
            .join("+");
    }
    if let Some(key) = action.strip_prefix("key.") {
        return match key {
            "esc" => "Esc".to_string(),
            "enter" | "return" => "Enter".to_string(),
            "space" => "Space".to_string(),
            "tab" => "Tab".to_string(),
            "leftctrl" | "ctrl" => "Ctrl".to_string(),
            "rightctrl" => "Right Ctrl".to_string(),
            "leftshift" | "shift" => "Shift".to_string(),
            "rightshift" => "Right Shift".to_string(),
            "leftalt" | "alt" => "Alt".to_string(),
            "rightalt" => "Right Alt".to_string(),
            "leftmeta" | "super" | "meta" | "win" => "Super".to_string(),
            "rightmeta" => "Right Super".to_string(),
            "capslock" => "Caps Lock".to_string(),
            "numlock" => "Num Lock".to_string(),
            "scrolllock" => "Scroll Lock".to_string(),
            "sysrq" => "Print Screen".to_string(),
            "pause" => "Pause".to_string(),
            "insert" => "Insert".to_string(),
            "home" => "Home".to_string(),
            "pageup" => "Page Up".to_string(),
            "backspace" => "Backspace".to_string(),
            "delete" | "del" => "Delete".to_string(),
            "end" => "End".to_string(),
            "pagedown" => "Page Down".to_string(),
            "compose" => "Menu".to_string(),
            "up" => "Up".to_string(),
            "down" => "Down".to_string(),
            "left" => "Left".to_string(),
            "right" => "Right".to_string(),
            "grave" => "`".to_string(),
            "minus" => "-".to_string(),
            "equal" => "=".to_string(),
            "leftbrace" => "[".to_string(),
            "rightbrace" => "]".to_string(),
            "backslash" => "\\".to_string(),
            "semicolon" => ";".to_string(),
            "apostrophe" => "'".to_string(),
            "comma" => ",".to_string(),
            "dot" => ".".to_string(),
            "slash" => "/".to_string(),
            "kp0" => "KP 0".to_string(),
            "kp1" => "KP 1".to_string(),
            "kp2" => "KP 2".to_string(),
            "kp3" => "KP 3".to_string(),
            "kp4" => "KP 4".to_string(),
            "kp5" => "KP 5".to_string(),
            "kp6" => "KP 6".to_string(),
            "kp7" => "KP 7".to_string(),
            "kp8" => "KP 8".to_string(),
            "kp9" => "KP 9".to_string(),
            "kpdot" => "KP .".to_string(),
            "kpslash" => "KP /".to_string(),
            "kpasterisk" => "KP *".to_string(),
            "kpminus" => "KP -".to_string(),
            "kpplus" => "KP +".to_string(),
            "kpenter" => "KP Enter".to_string(),
            other => other.to_ascii_uppercase(),
        };
    }
    match action {
        "up" => "Select Up",
        "down" => "Select Down",
        "left" => "Select Left",
        "right" => "Select Right",
        "tab" => "Next Output",
        "back" => "Previous Output",
        "confirm" => "Confirm",
        "close" => "Close Popup",
        "open" => "Open Popup",
        "pointer.left" => "Left Click",
        "pointer.right" => "Right Click",
        "pointer.middle" => "Middle Click",
        "pointer.back" => "Back Mouse Button",
        "pointer.forward" => "Forward Mouse Button",
        "pointer.move-up" => "Move Pointer Up",
        "pointer.move-down" => "Move Pointer Down",
        "pointer.move-left" => "Move Pointer Left",
        "pointer.move-right" => "Move Pointer Right",
        "pointer.scroll-up" => "Scroll Up",
        "pointer.scroll-down" => "Scroll Down",
        "pointer.scroll-left" => "Scroll Left",
        "pointer.scroll-right" => "Scroll Right",
        "xmb.toggle" => "Toggle Popup",
        "niri.focus-workspace-prev" => "Previous Workspace",
        "niri.focus-workspace-next" => "Next Workspace",
        "niri.focus-window-prev" => "Previous Window",
        "niri.focus-window-next" => "Next Window",
        "niri.move-window-workspace-prev" => "Move Window to Previous Workspace",
        "niri.move-window-workspace-next" => "Move Window to Next Workspace",
        "niri.move-column-left" => "Move Column Left",
        "niri.move-column-right" => "Move Column Right",
        "niri.focus-monitor-prev" => "Previous Monitor",
        "niri.focus-monitor-next" => "Next Monitor",
        "niri.move-window-monitor-prev" => "Move Window to Previous Monitor",
        "niri.move-window-monitor-next" => "Move Window to Next Monitor",
        "niri.toggle-overview" => "Toggle Overview",
        "niri.close-window" => "Close Window",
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
        "Not Set".to_string()
    } else {
        names.join(" + ")
    }
}

/// Whether `code` is reserved as an activator on modset `set`:
/// - Any button activator in any modset is reserved globally (`UX_SPEC.md:169`).
/// - Trigger-axis activators (`ABS_Z`/`ABS_RZ`) reserve their physical trigger
///   representation (`BTN_TL2`/`BTN_TR2`) on the drawing for modsets activated
///   by that trigger axis while keeping runtime evdev identities distinct.
pub(super) fn set_modifier(model: &Value, set: usize, code: &str) -> bool {
    let Ok(parsed) = niri_xmb::config::gamepad_modset_input(code) else {
        return false;
    };
    let global_button = model["gamepad"]["navi"]["modset"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entry| codes(&entry["activator"]))
        .any(|input| niri_xmb::config::gamepad_modset_input(&input).ok() == Some(parsed));
    global_button || super::xhb::selected_activator(model, set, code)
}

pub(super) fn resolved_set_action(model: &Value, set: usize, code: &str) -> Option<String> {
    if set_modifier(model, set, code) {
        return current_action(model, &Situation::Desktop, code);
    }
    current_action(model, &Situation::Set(set), code)
        .or_else(|| current_action(model, &Situation::Desktop, code))
}

/// The removal label for the dock's primary choice. Base removal disables the input.
pub(super) fn removal_label(situation: &Situation) -> &'static str {
    match situation {
        Situation::Set(_) => i18n::label_for_key("ui.buttons.set_fallback", "Use Base"),
        Situation::Desktop => "Nothing",
    }
}

/// The label for a default choice that resolves to no stored action.
pub(super) fn default_removal_label(situation: &Situation) -> &'static str {
    match situation {
        Situation::Set(_) => {
            i18n::label_for_key("ui.buttons.default_set_fallback", "Default: Base")
        }
        Situation::Desktop => "Default: Nothing",
    }
}

/// What acts when the edited situation has no binding: the display action and
/// its source, for example `("Left click", "Base")` or `("Scroll Up", "LB")`.
pub(super) fn fallback_text(
    model: &Value,
    _template: Template,
    situation: &Situation,
    code: &str,
) -> Option<(String, String)> {
    match situation {
        Situation::Set(set) if !set_modifier(model, *set, code) => base_fallback(model, code),
        Situation::Desktop | Situation::Set(_) => None,
    }
}

pub(super) fn base_fallback(model: &Value, code: &str) -> Option<(String, String)> {
    if let Some(action) = current_action(model, &Situation::Desktop, code) {
        return Some((action_label(&action), "Base".to_string()));
    }
    pedal_role(model, code).map(|role| (role.to_string(), "Speed Pedal".to_string()))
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

pub(super) fn stick_roles(model: &Value, _situation: &Situation, left: bool) -> StickRoles {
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
    let mut main = Vec::new();
    let mut tooltip = Vec::new();
    if pointer {
        main.push("Pointer".to_string());
        tooltip.push("Pointer stays active in every situation.");
    }
    if scroll {
        main.push("Scroll".to_string());
        tooltip.push("Scroll follows this stick outside the popup.");
    }
    if main.is_empty() {
        main.push("—".to_string());
        tooltip.push("No pointer or scroll uses this stick.");
    }
    StickRoles {
        main: main.join(" + "),
        detail: String::new(),
        tooltip: tooltip.join("\n"),
        dimmed: !pointer && !scroll,
    }
}

/// The inspector line's parts: this control's Base and Popup verb actions, each
/// modset override.
pub(super) fn inspector_parts(model: &Value, template: Template, code: &str) -> Vec<String> {
    let desktop = current_action(model, &Situation::Desktop, code);
    let popup = popup::action_for_button(&model["gamepad"], code);
    let mut parts = vec![
        format!(
            "Base: {}",
            desktop
                .as_deref()
                .map_or_else(|| "—".to_string(), action_label)
        ),
        format!(
            "Popup verbs: {}",
            popup
                .as_deref()
                .map_or_else(|| "—".to_string(), action_label)
        ),
    ];
    for set in 0..modset_count(model) {
        if let Some(action) = current_action(model, &Situation::Set(set), code) {
            parts.push(format!(
                "{}: {}",
                xhb::set_label(template, model, set),
                action_label(&action)
            ));
        }
    }
    parts
}
