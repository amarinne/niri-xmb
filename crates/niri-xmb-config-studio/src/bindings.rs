//! Buttons page: one controller drawing, one situation switch, and one
//! callout per button. Bindings are edited by clicking a callout and picking
//! from the actions the daemon accepts in that situation.

use crate::controller::Template;
use crate::live::GamepadLiveView;
use crate::model::{
    defaults, get_path, remove_map_key, set_json_path, set_map_value, template_model,
};
use crate::widgets::{
    Callout, NumericSpec, PickerChoice, Unit, action_picker_contents, callout_row, chip_button,
    numeric_slider, segmented_tabs,
};
use crate::{
    ACCENT, BORDER, FIELD_BG, OK, StudioApp, TEXT, TEXT_DIM, TEXT_MUTED, WARN, card_frame, i18n, tt,
};
use eframe::egui;
use egui::{
    Align, Align2, Color32, ComboBox, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use niri_xmb::config::{TRIGGER_THRESHOLD_MAX, gamepad_hold_input, slider_typical};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Standard gamepad buttons offered by every bindings picker, with the usual
/// Xbox and DualShock labels. Stored values stay evdev names so the TOML also
/// matches the daemon's presets.
pub(crate) const BUTTONS: &[(&str, &str)] = &[
    ("BTN_DPAD_UP", "D-pad up"),
    ("BTN_DPAD_DOWN", "D-pad down"),
    ("BTN_DPAD_LEFT", "D-pad left"),
    ("BTN_DPAD_RIGHT", "D-pad right"),
    ("BTN_SOUTH", "A / Cross"),
    ("BTN_EAST", "B / Circle"),
    ("BTN_WEST", "X / Square"),
    ("BTN_NORTH", "Y / Triangle"),
    ("BTN_TL", "LB / L1"),
    ("BTN_TR", "RB / R1"),
    ("BTN_TL2", "LT / L2"),
    ("BTN_TR2", "RT / R2"),
    ("BTN_SELECT", "Back / Share"),
    ("BTN_START", "Start / Options"),
    ("BTN_MODE", "Guide / PS"),
    ("BTN_THUMBL", "L3"),
    ("BTN_THUMBR", "R3"),
    ("BTN_TRIGGER_HAPPY1", "Paddle 1"),
    ("BTN_TRIGGER_HAPPY2", "Paddle 2"),
    ("BTN_TRIGGER_HAPPY3", "Paddle 3"),
    ("BTN_TRIGGER_HAPPY4", "Paddle 4"),
];

/// Trigger axes a hold may use. The daemon accepts only these two.
const HOLD_AXES: &[&str] = &["ABS_Z", "ABS_RZ"];

const MOUSE_ACTIONS: &[&str] = &[
    "pointer.left",
    "pointer.right",
    "pointer.middle",
    "pointer.back",
    "pointer.forward",
    "pointer.move-up",
    "pointer.move-down",
    "pointer.move-left",
    "pointer.move-right",
    "pointer.scroll-up",
    "pointer.scroll-down",
    "pointer.scroll-left",
    "pointer.scroll-right",
];

const KEY_ACTIONS: &[&str] = &[
    "key.esc",
    "key.enter",
    "key.space",
    "key.tab",
    "key.leftctrl",
    "key.leftshift",
    "key.leftalt",
    "key.leftmeta",
    "key.backspace",
    "key.delete",
    "key.up",
    "key.down",
    "key.left",
    "key.right",
    "key.f1",
    "key.f2",
    "key.f3",
    "key.f4",
    "key.f5",
    "key.f6",
    "key.f7",
    "key.f8",
    "key.f9",
    "key.f10",
    "key.f11",
    "key.f12",
    "key.a",
    "key.b",
    "key.c",
    "key.d",
    "key.e",
    "key.f",
    "key.g",
    "key.h",
    "key.i",
    "key.j",
    "key.k",
    "key.l",
    "key.m",
    "key.n",
    "key.o",
    "key.p",
    "key.q",
    "key.r",
    "key.s",
    "key.t",
    "key.u",
    "key.v",
    "key.w",
    "key.x",
    "key.y",
    "key.z",
];

const DESKTOP_ACTIONS: &[&str] = &[
    "niri.focus-workspace-prev",
    "niri.focus-workspace-next",
    "niri.focus-window-prev",
    "niri.focus-window-next",
    "niri.move-window-workspace-prev",
    "niri.move-window-workspace-next",
    "niri.move-column-left",
    "niri.move-column-right",
    "niri.focus-monitor-prev",
    "niri.focus-monitor-next",
    "niri.move-window-monitor-prev",
    "niri.move-window-monitor-next",
    "niri.toggle-overview",
    "niri.close-window",
];

/// Every Desktop action, in picker group order.
#[cfg(test)]
pub(crate) const ACTIONS: &[&str] = &[
    "pointer.left",
    "pointer.right",
    "pointer.middle",
    "pointer.back",
    "pointer.forward",
    "pointer.move-up",
    "pointer.move-down",
    "pointer.move-left",
    "pointer.move-right",
    "pointer.scroll-up",
    "pointer.scroll-down",
    "pointer.scroll-left",
    "pointer.scroll-right",
    "xmb.open",
    "niri.focus-workspace-prev",
    "niri.focus-workspace-next",
    "niri.focus-window-prev",
    "niri.focus-window-next",
    "niri.move-window-workspace-prev",
    "niri.move-window-workspace-next",
    "niri.move-column-left",
    "niri.move-column-right",
    "niri.focus-monitor-prev",
    "niri.focus-monitor-next",
    "niri.move-window-monitor-prev",
    "niri.move-window-monitor-next",
    "niri.toggle-overview",
    "niri.close-window",
    "key.esc",
    "key.enter",
    "key.space",
    "key.tab",
    "key.leftctrl",
    "key.leftshift",
    "key.leftalt",
    "key.leftmeta",
    "key.backspace",
    "key.delete",
    "key.up",
    "key.down",
    "key.left",
    "key.right",
    "key.f1",
    "key.f2",
    "key.f3",
    "key.f4",
    "key.f5",
    "key.f6",
    "key.f7",
    "key.f8",
    "key.f9",
    "key.f10",
    "key.f11",
    "key.f12",
    "key.a",
    "key.b",
    "key.c",
    "key.d",
    "key.e",
    "key.f",
    "key.g",
    "key.h",
    "key.i",
    "key.j",
    "key.k",
    "key.l",
    "key.m",
    "key.n",
    "key.o",
    "key.p",
    "key.q",
    "key.r",
    "key.s",
    "key.t",
    "key.u",
    "key.v",
    "key.w",
    "key.x",
    "key.y",
    "key.z",
];

/// Popup actions. `open` stays out: the daemon rejects it in this table and
/// opening belongs to Desktop `xmb.open`.
#[cfg(test)]
pub(crate) const XMB_ACTIONS: &[&str] = &[
    "up", "down", "left", "right", "back", "tab", "confirm", "close",
];

const DESKTOP_GROUPS: &[(&str, &[&str])] = &[
    ("Mouse", MOUSE_ACTIONS),
    ("Keys", KEY_ACTIONS),
    ("Desktop", DESKTOP_ACTIONS),
    ("Popup", &["xmb.open"]),
];

const POPUP_GROUPS: &[(&str, &[&str])] = &[
    ("Move selection", &["up", "down", "left", "right"]),
    ("Output", &["back", "tab"]),
    ("Activate", &["confirm"]),
    ("Close", &["close"]),
];

/// The trigger pull at which a held trigger counts as held. The daemon range
/// is 0..=`TRIGGER_THRESHOLD_MAX`; the slider spans the usual tuning range.
const TRIGGER_THRESHOLD_SPEC: NumericSpec<f64> = NumericSpec::new(
    0.0,
    (TRIGGER_THRESHOLD_MAX * 100.0) as f64,
    slider_typical::NAVI_TRIGGER_THRESHOLD,
    1.0,
    Unit::Percent,
);

/// Which ordered buttons exist on the drawing, split around the controller.
const LEFT_BUTTONS: &[&str] = &["BTN_TL2", "BTN_TL", "BTN_SELECT", "BTN_THUMBL"];
const RIGHT_BUTTONS: &[&str] = &[
    "BTN_TR2",
    "BTN_TR",
    "BTN_START",
    "BTN_MODE",
    "BTN_NORTH",
    "BTN_WEST",
    "BTN_EAST",
    "BTN_SOUTH",
    "BTN_THUMBR",
];
const DPAD: [&str; 4] = [
    "BTN_DPAD_UP",
    "BTN_DPAD_DOWN",
    "BTN_DPAD_LEFT",
    "BTN_DPAD_RIGHT",
];
const PADDLES: [&str; 4] = [
    "BTN_TRIGGER_HAPPY1",
    "BTN_TRIGGER_HAPPY2",
    "BTN_TRIGGER_HAPPY3",
    "BTN_TRIGGER_HAPPY4",
];

/// The situation the callouts and picker show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Situation {
    #[default]
    Desktop,
    Popup,
    Hold(String),
}

impl Situation {
    fn label(&self, template: Template, model: &Value) -> String {
        match self {
            Self::Desktop => "Desktop".to_string(),
            Self::Popup => "Popup open".to_string(),
            Self::Hold(name) => hold_label(template, &model["gamepad"]["navi"]["layers"][name]),
        }
    }

    fn binding_path(&self, code: &str) -> String {
        match self {
            Self::Desktop => format!("gamepad.navi.bindings.{code}"),
            Self::Popup => format!("gamepad.buttons.{code}"),
            Self::Hold(name) => format!("gamepad.navi.layers.{name}.bindings.{code}"),
        }
    }

    /// The same path relative to the `[gamepad]` table, for defaults lookups.
    fn gamepad_path(&self, code: &str) -> String {
        match self {
            Self::Desktop => format!("navi.bindings.{code}"),
            Self::Popup => format!("buttons.{code}"),
            Self::Hold(name) => format!("navi.layers.{name}.bindings.{code}"),
        }
    }
}

/// One difference between the current model and the daemon defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DefaultChange {
    kind: ChangeKind,
    /// Button code, hold name, or empty for a combo.
    code: String,
    label: String,
    current: String,
    default: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ChangeKind {
    Desktop,
    Popup,
    Hold(String),
    ComboOpen,
    ComboToggle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ComboKind {
    Open,
    Toggle,
}

impl ComboKind {
    fn label(self) -> &'static str {
        match self {
            Self::Open => "Open popup",
            Self::Toggle => "Game / Desktop",
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Open => "gamepad.open_combo",
            Self::Toggle => "gamepad.mode.toggle",
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Open => Self::Toggle,
            Self::Toggle => Self::Open,
        }
    }
}

#[derive(Clone)]
struct Picker {
    code: String,
    target: Situation,
    anchor: Rect,
    search: String,
}
/// Page-local state: the selected situation, the open popover, and the cached
/// defaults diff.
#[derive(Default)]
pub(crate) struct PageState {
    pub(crate) situation: Situation,
    picker: Option<Picker>,
    pub(crate) show_defaults: bool,
    changes_revision: u64,
    changes_template: Option<Template>,
    changes: Vec<DefaultChange>,
    combo_popover: Option<ComboKind>,
    adding_hold: bool,
}

impl PageState {
    pub(crate) fn open_picker(&mut self, code: &str, target: Situation, anchor: Rect) {
        self.picker = Some(Picker {
            code: code.to_string(),
            target,
            anchor,
            search: String::new(),
        });
    }

    fn refresh_changes(&mut self, template: Template, revision: u64, model: &Value) {
        if self.changes_revision == revision && self.changes_template == Some(template) {
            return;
        }
        self.changes = default_changes(template, model);
        self.changes_revision = revision;
        self.changes_template = Some(template);
    }
}

/// egui temp-data key for the callout under the pointer, so the drawing rings
/// the same button. The drawing is painted before the callout rows, so it
/// reads the value from the previous frame.
const HOVER_CODE_KEY: &str = "niri-xmb-studio-binding-hover-code";

pub(super) fn set_hover_code(ctx: &egui::Context, code: &str) {
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::new(HOVER_CODE_KEY), code.to_string());
    });
}

#[cfg(test)]
pub(super) fn clear_hover_code(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.remove::<String>(egui::Id::new(HOVER_CODE_KEY));
    });
}

pub(super) fn hovered_code(ctx: &egui::Context) -> Option<String> {
    ctx.data(|data| data.get_temp::<String>(egui::Id::new(HOVER_CODE_KEY)))
}

/// Menu of every standard button, including ones already bound elsewhere.
/// `disabled` entries are hidden because picking them would make the combo
/// equal the other combo, which the daemon rejects.
fn combo_button_menu(
    ui: &mut Ui,
    current: &str,
    blocked: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    let mut picked = None;
    ComboBox::from_id_salt(("combo-button", current))
        .width(180.0)
        .selected_text(RichText::new(current).size(10.5))
        .show_ui(ui, |ui| {
            for (code, label) in BUTTONS {
                if blocked(code) {
                    ui.add_enabled(
                        false,
                        egui::Button::new(
                            RichText::new(format!("{code}   {label}"))
                                .monospace()
                                .size(10.5),
                        ),
                    )
                    .on_disabled_hover_text("The other combo already uses this pair");
                } else if ui
                    .selectable_label(
                        *code == current,
                        RichText::new(format!("{code}   {label}"))
                            .monospace()
                            .size(10.5),
                    )
                    .clicked()
                {
                    picked = Some(*code);
                    ui.close();
                }
            }
        });
    picked
}

/// The face label printed on the controller for a button code in the selected
/// layout. Custom codes return `?`; the raw code stays in the tooltip.
fn button_face_label(template: Template, code: &str) -> &'static str {
    match (template, code) {
        (Template::Ds4, "BTN_SOUTH") => "Cross",
        (Template::Ds4, "BTN_EAST") => "Circle",
        (Template::Ds4, "BTN_WEST") => "Square",
        (Template::Ds4, "BTN_NORTH") => "Triangle",
        (Template::Ds4, "BTN_TL") => "L1",
        (Template::Ds4, "BTN_TR") => "R1",
        (Template::Ds4, "BTN_TL2") => "L2",
        (Template::Ds4, "BTN_TR2") => "R2",
        (Template::Ds4, "BTN_SELECT") => "Share",
        (Template::Ds4, "BTN_START") => "Options",
        (Template::Ds4, "BTN_MODE") => "PS",
        (Template::Switch, "BTN_SOUTH") => "B",
        (Template::Switch, "BTN_EAST") => "A",
        (Template::Switch, "BTN_WEST") => "Y",
        (Template::Switch, "BTN_NORTH") => "X",
        (Template::Switch, "BTN_TL") => "L",
        (Template::Switch, "BTN_TR") => "R",
        (Template::Switch, "BTN_TL2") => "ZL",
        (Template::Switch, "BTN_TR2") => "ZR",
        (Template::Switch, "BTN_SELECT") => "-",
        (Template::Switch, "BTN_START") => "+",
        (Template::Switch, "BTN_MODE") => "Home",
        (_, "BTN_SOUTH") => "A",
        (_, "BTN_EAST") => "B",
        (_, "BTN_WEST") => "X",
        (_, "BTN_NORTH") => "Y",
        (_, "BTN_TL") => "LB",
        (_, "BTN_TR") => "RB",
        (_, "BTN_TL2") => "LT",
        (_, "BTN_TR2") => "RT",
        (_, "BTN_SELECT") => "Select",
        (_, "BTN_START") => "Start",
        (_, "BTN_MODE") => "Guide",
        (_, "BTN_DPAD_UP") => "D-pad up",
        (_, "BTN_DPAD_DOWN") => "D-pad down",
        (_, "BTN_DPAD_LEFT") => "D-pad left",
        (_, "BTN_DPAD_RIGHT") => "D-pad right",
        (_, "BTN_THUMBL") => "L3",
        (_, "BTN_THUMBR") => "R3",
        (_, "BTN_TRIGGER_HAPPY1") => "P1",
        (_, "BTN_TRIGGER_HAPPY2") => "P2",
        (_, "BTN_TRIGGER_HAPPY3") => "P3",
        (_, "BTN_TRIGGER_HAPPY4") => "P4",
        _ => "?",
    }
}

/// Trigger or layby axis in the selected layout's terms.
fn axis_label(template: Template, axis: &str) -> String {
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
fn action_label(action: &str) -> String {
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
fn combo_face_label(template: Template, code: &str) -> &'static str {
    match button_face_label(template, code) {
        "-" => "Minus",
        "+" => "Plus",
        other => other,
    }
}

/// The input names a hold layer lists. An empty list still names the segment.
fn hold_inputs_label(template: Template, layer: &Value) -> String {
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
fn hold_label(template: Template, layer: &Value) -> String {
    format!("Hold {}", hold_inputs_label(template, layer))
}

fn hold_codes(layer: &Value) -> BTreeSet<String> {
    layer["hold"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn combo_label(template: Template, combo: &Value) -> String {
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

fn combo_codes(value: &Value) -> BTreeSet<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The trigger's pedal role when the pointer config drives speed from it.
fn pedal_role(model: &Value, code: &str) -> Option<&'static str> {
    let pointer = &model["gamepad"]["navi"]["pointer"];
    let axis = match code {
        "BTN_TL2" => "ABS_Z",
        "BTN_TR2" => "ABS_RZ",
        _ => return None,
    };
    if pointer["decel_axis"].as_str() == Some(axis) {
        Some("Brake")
    } else if pointer["accel_axis"].as_str() == Some(axis) {
        Some("Boost")
    } else {
        None
    }
}

fn current_action(model: &Value, situation: &Situation, code: &str) -> Option<String> {
    get_path(&model["gamepad"], &situation.gamepad_path(code))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn default_action(situation: &Situation, code: &str) -> Option<String> {
    get_path(&template_model()["gamepad"], &situation.gamepad_path(code))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn layers_holding(model: &Value, code: &str) -> Vec<String> {
    model["gamepad"]["navi"]["layers"]
        .as_object()
        .map(|layers| {
            layers
                .iter()
                .filter(|(_, layer)| layer_holds_code(layer, code))
                .map(|(name, _)| name.clone())
                .collect()
        })
        .unwrap_or_default()
}

fn hold_names(model: &Value) -> Vec<String> {
    model["gamepad"]["navi"]["layers"]
        .as_object()
        .map(|layers| layers.keys().cloned().collect())
        .unwrap_or_default()
}

fn member_of(model: &Value, path: &str, code: &str) -> bool {
    combo_codes(get_path(&model["gamepad"], path).unwrap_or(&Value::Null)).contains(code)
}

/// Trigger buttons and their axis share one physical control: a Hold may name
/// either the button code or `ABS_Z`/`ABS_RZ`, and both callouts must agree.
fn hold_aliases(code: &str) -> (&str, Option<&str>) {
    match code {
        "BTN_TL2" => ("BTN_TL2", Some("ABS_Z")),
        "BTN_TR2" => ("BTN_TR2", Some("ABS_RZ")),
        "ABS_Z" => ("ABS_Z", Some("BTN_TL2")),
        "ABS_RZ" => ("ABS_RZ", Some("BTN_TR2")),
        other => (other, None),
    }
}

fn layer_holds_code(layer: &Value, code: &str) -> bool {
    let held = hold_codes(layer);
    let (first, second) = hold_aliases(code);
    held.contains(first) || second.is_some_and(|alias| held.contains(alias))
}

fn layer_binding<'a>(layer: &'a Value, code: &str) -> Option<&'a str> {
    layer["bindings"].get(code).and_then(Value::as_str)
}

/// Everything that differs from `Config::default()`: each situation cell, each
/// hold, and each press-together combo.
pub(crate) fn default_changes(template: Template, model: &Value) -> Vec<DefaultChange> {
    let defaults = &template_model()["gamepad"];
    let mut changes = Vec::new();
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
        let now = combo_codes(combo_value(&model["gamepad"], kind));
        let was = combo_codes(combo_value(defaults, kind));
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

/// The combo array inside a `[gamepad]` value.
fn combo_value(gamepad: &Value, kind: ComboKind) -> &Value {
    let path = kind.path().trim_start_matches("gamepad.");
    get_path(gamepad, path).unwrap_or(&Value::Null)
}

fn hold_summary(template: Template, layer: &Value) -> String {
    let actions = layer["bindings"]
        .as_object()
        .map_or(0, serde_json::Map::len);
    let actions = match actions {
        0 => "no actions".to_string(),
        1 => "1 action".to_string(),
        count => format!("{count} actions"),
    };
    format!("{} · {actions}", hold_inputs_label(template, layer))
}

fn combo_names(template: Template, codes: &BTreeSet<String>) -> String {
    if codes.is_empty() {
        return "not set".to_string();
    }
    codes
        .iter()
        .map(|code| combo_face_label(template, code).to_string())
        .collect::<Vec<_>>()
        .join(" + ")
}

/// One callout's display state, derived from the model without any UI work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CalloutView {
    pub code: String,
    pub face: String,
    pub main: String,
    pub detail: String,
    pub badge: Option<String>,
    pub changed: bool,
    pub dimmed: bool,
    pub accent: bool,
    pub tooltip: String,
}

pub(crate) fn callout_view(
    template: Template,
    model: &Value,
    situation: &Situation,
    code: &str,
) -> CalloutView {
    let face = button_face_label(template, code).to_string();
    let now = current_action(model, situation, code);
    let was = default_action(situation, code);
    let mut view = CalloutView {
        code: code.to_string(),
        face: face.clone(),
        main: now.as_deref().map_or_else(|| "—".to_string(), action_label),
        detail: String::new(),
        badge: None,
        changed: now != was,
        dimmed: now.is_none(),
        accent: false,
        tooltip: format!("{face}  ({code})"),
    };
    match situation {
        Situation::Desktop => {
            if now.is_none()
                && let Some(role) = pedal_role(model, code)
            {
                view.main = role.to_string();
                view.dimmed = false;
            }
            let holds = layers_holding(model, code);
            let mut detail = Vec::new();
            if !holds.is_empty() {
                let names = holds
                    .iter()
                    .map(|name| hold_label(template, &model["gamepad"]["navi"]["layers"][name]))
                    .collect::<Vec<_>>()
                    .join(", ");
                detail.push(names);
            }
            let mut combos = Vec::new();
            if member_of(model, "open_combo", code) {
                combos.push("open combo");
            }
            if member_of(model, "mode.toggle", code) {
                combos.push("mode toggle");
            }
            if !combos.is_empty() {
                detail.push(format!("tap · {}", combos.join(" + ")));
            }
            view.detail = detail.join(" · ");
        }
        Situation::Popup => {
            view.tooltip = format!("{face}  ({code})\nPopup open action");
        }
        Situation::Hold(name) => {
            let layer = &model["gamepad"]["navi"]["layers"][name];
            let default_layer = &template_model()["gamepad"]["navi"]["layers"][name];
            let desktop = current_action(model, &Situation::Desktop, code);
            let desktop_label = || {
                desktop
                    .as_deref()
                    .map_or_else(|| "—".to_string(), action_label)
            };
            let held = layer_holds_code(layer, code);
            let membership_changed = hold_codes(layer) != hold_codes(default_layer);
            let binding = layer_binding(layer, code).map(action_label);
            let default_binding = layer_binding(default_layer, code).map(action_label);
            if held {
                view.badge = Some("Held".to_string());
                view.detail = hold_label(template, layer);
                if let Some(action) = &binding {
                    view.main = action.clone();
                    view.accent = true;
                } else {
                    view.main = desktop_label();
                    if now.is_none()
                        && let Some(role) = pedal_role(model, code)
                    {
                        view.main = role.to_string();
                    }
                }
                view.dimmed = binding.is_none() && view.main == "—";
                view.changed = membership_changed || binding != default_binding;
            } else if let Some(action) = &binding {
                view.main = action.clone();
                view.dimmed = false;
                view.accent = true;
                view.detail = hold_label(template, layer);
                view.changed = binding != default_binding;
            } else {
                view.main = desktop_label();
                view.detail = "(Desktop)".to_string();
                view.dimmed = true;
                view.changed = membership_changed || default_binding.is_some();
            }
            view.tooltip = format!("{face}  ({code})\n{}", situation.label(template, model));
        }
    }
    if let Some(role) = pedal_role(model, code)
        && matches!(situation, Situation::Popup)
        && now.is_none()
    {
        view.main = role.to_string();
        view.dimmed = false;
    }
    view
}

/// D-pad callout state: the four direction labels and, when they form one
/// family, one summary line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DpadView {
    pub summary: String,
    pub detail: String,
    pub changed: bool,
    pub dimmed: bool,
    pub accent: bool,
    pub dirs: Vec<(String, String)>,
}

pub(crate) fn dpad_view(template: Template, model: &Value, situation: &Situation) -> DpadView {
    let mut dirs = Vec::new();
    let mut actions = Vec::new();
    for code in DPAD {
        let view = callout_view(template, model, situation, code);
        let name = button_face_label(template, code)
            .trim_start_matches("D-pad ")
            .to_string();
        actions.push(view.main.clone());
        dirs.push((name, view.main));
    }
    let summary = dpad_summary(situation, &actions);
    let dimmed = matches!(situation, Situation::Hold(_))
        && actions
            .iter()
            .all(|action| action == "—" || action == "Brake" || action == "Boost")
        && summary.is_empty();
    let detail = dirs
        .iter()
        .map(|(dir, action)| format!("{dir} {action}"))
        .collect::<Vec<_>>()
        .join(" · ");
    let default_actions = DPAD.map(|code| default_action(situation, code));
    let current_actions = DPAD.map(|code| current_action(model, situation, code));
    DpadView {
        summary,
        detail,
        changed: current_actions != default_actions,
        dimmed,
        accent: matches!(situation, Situation::Hold(_)) && !dimmed,
        dirs,
    }
}

fn dpad_summary(situation: &Situation, actions: &[String]) -> String {
    if actions.iter().all(|action| action == "—") {
        return "—".to_string();
    }
    let popup = matches!(situation, Situation::Popup);
    let arrows = if popup {
        ["Select up", "Select down", "Select left", "Select right"]
    } else {
        ["Up", "Down", "Left", "Right"]
    };
    if actions
        .iter()
        .zip(arrows)
        .all(|(action, arrow)| action == arrow)
    {
        return if popup {
            "Select up / down / left / right".to_string()
        } else {
            "Arrow keys".to_string()
        };
    }
    let workspace = [
        "Previous window",
        "Next window",
        "Previous workspace",
        "Next workspace",
    ];
    let window = [
        "Previous window",
        "Next window",
        "Previous window",
        "Next window",
    ];
    if actions
        .iter()
        .zip(workspace)
        .all(|(action, expected)| action == expected)
    {
        return "Workspace left / right · Window up / down".to_string();
    }
    if actions
        .iter()
        .zip(window)
        .all(|(action, expected)| action == expected)
    {
        return "Windows up / down".to_string();
    }
    let monitor = [
        "Move window to previous monitor",
        "Move window to next monitor",
        "Previous monitor",
        "Next monitor",
    ];
    if actions
        .iter()
        .zip(monitor)
        .all(|(action, expected)| action == expected)
    {
        return "Move window up / down · Focus monitor left / right".to_string();
    }
    String::new()
}

/// The action list the picker offers for a situation.
pub(crate) fn picker_groups(
    situation: &Situation,
) -> &'static [(&'static str, &'static [&'static str])] {
    match situation {
        Situation::Popup => POPUP_GROUPS,
        Situation::Desktop | Situation::Hold(_) => DESKTOP_GROUPS,
    }
}

/// A hold seeded from one input, or `None` when that single-input hold already
/// exists (the daemon rejects equal hold sets).
pub(crate) fn new_hold_seed(model: &Value, code: &str) -> Option<(String, Value)> {
    if hold_names(model).iter().any(|name| {
        hold_codes(&model["gamepad"]["navi"]["layers"][name]) == BTreeSet::from([code.to_string()])
    }) {
        return None;
    }
    if gamepad_hold_input(code).is_err() {
        return None;
    }
    let mut name = "hold".to_string();
    let mut suffix = 1;
    while model["gamepad"]["navi"]["layers"]
        .as_object()
        .is_some_and(|layers| layers.contains_key(&name))
    {
        name = format!("hold{suffix}");
        suffix += 1;
    }
    Some((
        name,
        json!({ "hold": [code], "hold_axes": [], "bindings": {} }),
    ))
}

fn hold_input_options(model: &Value) -> Vec<(&'static str, String)> {
    let mut options = Vec::new();
    for (code, label) in BUTTONS {
        if new_hold_seed(model, code).is_some() {
            options.push((*code, (*label).to_string()));
        }
    }
    for axis in HOLD_AXES {
        if new_hold_seed(model, axis).is_some() {
            options.push((*axis, axis_label(Template::Xbox, axis)));
        }
    }
    options
}

/// Two-button seed for a press-together combo that differs from the other one.
fn seed_combo(kind: ComboKind, model: &Value) -> Option<Vec<String>> {
    let other = combo_codes(combo_value(&model["gamepad"], kind.other()));
    let pairs = [
        ["BTN_SELECT", "BTN_START"],
        ["BTN_MODE", "BTN_START"],
        ["BTN_SELECT", "BTN_MODE"],
        ["BTN_TL", "BTN_TR"],
        ["BTN_TL", "BTN_START"],
    ];
    for pair in pairs {
        let set = BTreeSet::from([pair[0].to_string(), pair[1].to_string()]);
        if set != other {
            return Some(pair.iter().map(|code| (*code).to_string()).collect());
        }
    }
    None
}

fn set_or_remove(model: &mut Value, path: &str, code: &str, action: Option<&str>) {
    match action {
        Some(action) => set_map_value(model, path, code, action),
        None => remove_map_key(model, path, code),
    }
}

/// Write the picker result into the model. A callout click plus one picker
/// click is the complete edit, so this is the only place that resolves a
/// situation to its TOML table.
fn apply_picker_choice(model: &mut Value, situation: &Situation, code: &str, choice: PickerChoice) {
    let path = situation.binding_path(code);
    let (table, _) = path.rsplit_once('.').expect("binding paths end in a code");
    match choice {
        PickerChoice::Nothing => remove_map_key(model, table, code),
        PickerChoice::Action(action) => set_map_value(model, table, code, &action),
        PickerChoice::Default => {
            let action = default_action(situation, code);
            set_or_remove(model, table, code, action.as_deref());
        }
    }
}

fn revert_change(model: &mut Value, change: &DefaultChange) {
    match &change.kind {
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

/// Replace the three gamepad binding maps and both press-together combos with
/// the daemon defaults. The caller records one history step for the whole
/// replacement.
fn reset_bindings_model(model: &mut Value) {
    let defaults = niri_xmb::config::GamepadConfig::default();
    let buttons = serde_json::to_value(defaults.buttons).unwrap_or(Value::Null);
    let bindings = serde_json::to_value(defaults.navi.bindings).unwrap_or(Value::Null);
    let layers = serde_json::to_value(defaults.navi.layers).unwrap_or(Value::Null);
    let open_combo = serde_json::to_value(defaults.open_combo).unwrap_or(Value::Null);
    let toggle = serde_json::to_value(defaults.mode.toggle).unwrap_or(Value::Null);
    set_json_path(model, "gamepad.buttons", buttons);
    set_json_path(model, "gamepad.navi.bindings", bindings);
    set_json_path(model, "gamepad.navi.layers", layers);
    set_json_path(model, "gamepad.open_combo", open_combo);
    set_json_path(model, "gamepad.mode.toggle", toggle);
}

/// Select the controller hotspot that carries `code`, if the layout has one.
fn select_code_for(app: &mut StudioApp, code: &str) {
    if let Some(control) = app
        .template
        .hotspots()
        .iter()
        .find(|hotspot| hotspot.code == Some(code))
        .map(|hotspot| hotspot.control)
    {
        app.select_control(control);
        return;
    }
    if let Some(name) = match code {
        "BTN_TRIGGER_HAPPY1" => Some("Paddle 1"),
        "BTN_TRIGGER_HAPPY2" => Some("Paddle 2"),
        "BTN_TRIGGER_HAPPY3" => Some("Paddle 3"),
        "BTN_TRIGGER_HAPPY4" => Some("Paddle 4"),
        _ => None,
    } {
        app.select_control(name);
    }
}

impl StudioApp {
    /// The Buttons tab body. It replaces the old stage-plus-cards layout: the
    /// drawing, the situation switch, and every callout share one card.
    pub(super) fn buttons_page(&mut self, ui: &mut Ui, live: &GamepadLiveView) {
        self.buttons
            .refresh_changes(self.template, self.model_revision, &self.model);
        self.buttons_header(ui);
        self.situation_switch(ui);
        self.buttons_stage(ui, live);
        ui.add_space(8.0);
        self.press_together_row(ui);
        ui.add_space(6.0);
        self.buttons_inspector(ui);
        self.buttons_popovers(ui);
    }

    fn buttons_header(&mut self, ui: &mut Ui) {
        let count = self.buttons.changes.len();
        let title = match count {
            0 => "Defaults · 0 changes".to_string(),
            1 => "Defaults · 1 change".to_string(),
            count => format!("Defaults · {count} changes"),
        };
        ui.horizontal(|ui| {
            if chip_button(ui, &title, count > 0).clicked() {
                self.buttons.show_defaults = !self.buttons.show_defaults;
            }
            if tt(ui.button("Show"), "ui.buttons.show_defaults").clicked() {
                self.buttons.show_defaults = !self.buttons.show_defaults;
            }
            if tt(ui.button("Reset all"), "ui.buttons.reset_all").clicked() {
                reset_bindings_model(&mut self.model);
                self.buttons.situation = Situation::Desktop;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut selected = self.template;
                ComboBox::from_id_salt("buttons-layout")
                    .width(92.0)
                    .selected_text(RichText::new(selected.label()).size(10.5))
                    .show_ui(ui, |ui| {
                        for template in [Template::Xbox, Template::Ds4, Template::Switch] {
                            if ui
                                .selectable_label(selected == template, template.label())
                                .clicked()
                            {
                                selected = template;
                            }
                        }
                    });
                if selected != self.template {
                    self.switch_template(selected);
                }
                ui.label(
                    RichText::new(i18n::label_for_key("ui.buttons.layout", "Layout"))
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
            });
        });
        ui.horizontal(|ui| {
            let toggle = combo_label(self.template, &self.model["gamepad"]["mode"]["toggle"]);
            let note = if toggle == "not set" {
                i18n::label_for_key(
                    "ui.buttons.game_mode_off",
                    "Game mode: controller input goes to games",
                )
                .to_string()
            } else {
                format!(
                    "{} {toggle} works",
                    i18n::label_for_key("ui.buttons.game_mode_only", "Game mode: only")
                )
            };
            ui.label(RichText::new(note).size(10.0).color(TEXT_DIM));
        });
        if self.buttons.show_defaults {
            self.defaults_panel(ui);
        }
        ui.add_space(4.0);
    }

    fn defaults_panel(&mut self, ui: &mut Ui) {
        let changes = self.buttons.changes.clone();
        let mut revert = None;
        let frame = card_frame().inner_margin(egui::Margin::symmetric(10, 8));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            if changes.is_empty() {
                ui.label(
                    RichText::new("All bindings, holds, and combos match the defaults.")
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
                return;
            }
            for (index, change) in changes.iter().enumerate() {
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
                    if ui.small_button("Revert").clicked() {
                        revert = Some(index);
                    }
                });
            }
        });
        if let Some(index) = revert {
            revert_change(&mut self.model, &changes[index]);
        }
    }

    fn situation_switch(&mut self, ui: &mut Ui) {
        let names = hold_names(&self.model);
        let mut labels = vec!["Desktop".to_string(), "Popup open".to_string()];
        for name in &names {
            labels.push(hold_label(
                self.template,
                &self.model["gamepad"]["navi"]["layers"][name],
            ));
        }
        labels.push("+ Hold".to_string());
        let selected = match &self.buttons.situation {
            Situation::Desktop => 0,
            Situation::Popup => 1,
            Situation::Hold(name) => names
                .iter()
                .position(|candidate| candidate == name)
                .map_or(0, |index| index + 2),
        };
        let clicked = segmented_tabs(ui, "buttons-situation", &labels, selected);
        if let Some(index) = clicked {
            if index == labels.len() - 1 {
                self.buttons.adding_hold = true;
            } else if index == 0 {
                self.buttons.situation = Situation::Desktop;
                self.buttons.adding_hold = false;
            } else if index == 1 {
                self.buttons.situation = Situation::Popup;
                self.buttons.adding_hold = false;
            } else if let Some(name) = names.get(index - 2) {
                self.buttons.situation = Situation::Hold(name.clone());
                self.buttons.adding_hold = false;
            }
        }
        if self.buttons.adding_hold {
            let options = hold_input_options(&self.model);
            let mut seeded = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("First hold input")
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
                ui.menu_button("Choose input", |ui| {
                    if options.is_empty() {
                        ui.label(
                            RichText::new("Every input already holds a single-input Hold")
                                .size(10.5)
                                .color(TEXT_MUTED),
                        );
                    }
                    for (code, label) in &options {
                        if ui
                            .button(
                                RichText::new(format!("{label}   {code}"))
                                    .size(10.5)
                                    .monospace(),
                            )
                            .clicked()
                        {
                            seeded = Some(*code);
                            ui.close();
                        }
                    }
                });
                if ui.small_button("Cancel").clicked() {
                    self.buttons.adding_hold = false;
                }
            });
            if let Some(code) = seeded
                && let Some((name, layer)) = new_hold_seed(&self.model, code)
            {
                set_json_path(
                    &mut self.model,
                    &format!("gamepad.navi.layers.{name}"),
                    layer,
                );
                self.buttons.situation = Situation::Hold(name);
                self.buttons.adding_hold = false;
            }
        }
        if let Situation::Hold(name) = &self.buttons.situation {
            self.show_errors_for_prefix(ui, &format!("gamepad.navi.layers.{name}"));
        } else {
            self.show_errors_for_prefix(ui, "gamepad.buttons");
        }
        ui.add_space(6.0);
    }

    fn buttons_stage(&mut self, ui: &mut Ui, live: &GamepadLiveView) {
        let width = ui.available_width();
        if width >= 820.0 {
            let gap = 8.0;
            let center = (width * 0.34).clamp(290.0, 360.0);
            let side = ((width - center - gap * 2.0) * 0.5).max(180.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(side, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(side);
                        self.callout_column(ui, true);
                    },
                );
                ui.add_space(gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(center, 0.0),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.set_width(center);
                        let map = self.controller_map_body(ui, live);
                        if let Some(control) = map.clicked {
                            self.select_control(control);
                            if let Some(code) = self.selected_code() {
                                let anchor = map.selected.unwrap_or(map.rect);
                                self.buttons.open_picker(
                                    code,
                                    self.buttons.situation.clone(),
                                    anchor,
                                );
                            }
                        }
                    },
                );
                ui.add_space(gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(side, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(side);
                        self.callout_column(ui, false);
                    },
                );
            });
        } else {
            ui.vertical_centered(|ui| {
                let map = self.controller_map_body(ui, live);
                if let Some(control) = map.clicked {
                    self.select_control(control);
                    if let Some(code) = self.selected_code() {
                        let anchor = map.selected.unwrap_or(map.rect);
                        self.buttons
                            .open_picker(code, self.buttons.situation.clone(), anchor);
                    }
                }
            });
            ui.add_space(6.0);
            ui.columns(2, |columns| {
                self.callout_column(&mut columns[0], true);
                self.callout_column(&mut columns[1], false);
            });
        }
    }

    /// One side of the drawing: LT/LB/Select/D-pad/L stick/L3, or the right
    /// half in controller order. Paddles appear when they are bound.
    fn callout_column(&mut self, ui: &mut Ui, left: bool) {
        let codes: &[&str] = if left { LEFT_BUTTONS } else { RIGHT_BUTTONS };
        let mut clicked = None;
        if left {
            for code in ["BTN_TL2", "BTN_TL", "BTN_SELECT"] {
                let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
                let response = self.draw_callout(ui, &view);
                if response.clicked() {
                    clicked = Some((view.code.clone(), response.rect));
                }
                self.show_field_error(ui, &self.buttons.situation.binding_path(code));
                if code == "BTN_SELECT" {
                    let dpad = dpad_view(self.template, &self.model, &self.buttons.situation);
                    let (response, direction) = self.dpad_callout(ui, &dpad);
                    if let Some(direction) = direction {
                        let dpad_code = DPAD[direction];
                        select_code_for(self, dpad_code);
                        self.buttons.open_picker(
                            dpad_code,
                            self.buttons.situation.clone(),
                            response.rect,
                        );
                    }
                    self.show_field_error(ui, "gamepad.navi.layers");
                }
            }
            let stick_view = CalloutView {
                code: String::new(),
                face: "L stick".to_string(),
                main: "Pointer".to_string(),
                detail: String::new(),
                badge: None,
                changed: false,
                dimmed: false,
                accent: false,
                tooltip: "Left stick moves the pointer in every situation".to_string(),
            };
            self.draw_callout(ui, &stick_view);
        } else {
            for code in ["BTN_TR2", "BTN_TR", "BTN_START", "BTN_MODE"] {
                let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
                let response = self.draw_callout(ui, &view);
                if response.clicked() {
                    clicked = Some((view.code.clone(), response.rect));
                }
                self.show_field_error(ui, &self.buttons.situation.binding_path(code));
            }
            for code in ["BTN_NORTH", "BTN_WEST", "BTN_EAST", "BTN_SOUTH"] {
                let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
                let response = self.draw_callout(ui, &view);
                if response.clicked() {
                    clicked = Some((view.code.clone(), response.rect));
                }
                self.show_field_error(ui, &self.buttons.situation.binding_path(code));
            }
        }
        for code in codes {
            if !matches!(*code, "BTN_THUMBL" | "BTN_THUMBR") {
                continue;
            }
            let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
            let response = self.draw_callout(ui, &view);
            if response.clicked() {
                clicked = Some((view.code.clone(), response.rect));
            }
            self.show_field_error(ui, &self.buttons.situation.binding_path(code));
        }
        if !left {
            let stick_view = CalloutView {
                code: String::new(),
                face: "R stick".to_string(),
                main: "Scroll".to_string(),
                detail: String::new(),
                badge: None,
                changed: false,
                dimmed: false,
                accent: false,
                tooltip: "Right stick scrolls in every situation".to_string(),
            };
            self.draw_callout(ui, &stick_view);
        }
        if left {
            let selected = self.selected_code();
            let paddles = PADDLES
                .iter()
                .copied()
                .filter(|code| {
                    current_action(&self.model, &self.buttons.situation, code).is_some()
                        || selected == Some(*code)
                })
                .collect::<Vec<_>>();
            for code in paddles {
                let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
                let response = self.draw_callout(ui, &view);
                if response.clicked() {
                    clicked = Some((view.code.clone(), response.rect));
                }
                self.show_field_error(ui, &self.buttons.situation.binding_path(code));
            }
        }
        if let Some((code, anchor)) = clicked {
            select_code_for(self, &code);
            self.buttons
                .open_picker(&code, self.buttons.situation.clone(), anchor);
        }
    }

    fn draw_callout(&self, ui: &mut Ui, view: &CalloutView) -> egui::Response {
        let selected = self.selected_code().is_some_and(|code| code == view.code);
        let response = callout_row(
            ui,
            &Callout {
                face: &view.face,
                main: &view.main,
                detail: &view.detail,
                badge: view.badge.as_deref(),
                changed: view.changed,
                dimmed: view.dimmed,
                accent: view.accent,
                selected,
                tooltip: &view.tooltip,
            },
        );
        if response.hovered() && !view.code.is_empty() {
            set_hover_code(ui.ctx(), &view.code);
        }
        response
    }

    fn dpad_callout(&self, ui: &mut Ui, view: &DpadView) -> (egui::Response, Option<usize>) {
        let height = 64.0;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
        let fill = FIELD_BG;
        let painter = ui.painter_at(rect);
        painter.rect(
            rect,
            4.0,
            fill,
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
        let face_pos = Pos2::new(rect.left() + 7.0, rect.top() + 12.0);
        painter.text(
            face_pos,
            Align2::LEFT_TOP,
            "D-pad",
            FontId::proportional(10.0),
            if view.dimmed { TEXT_DIM } else { TEXT_MUTED },
        );
        if view.changed {
            painter.circle_filled(
                Pos2::new(rect.right() - 9.0, rect.top() + 12.0),
                3.0,
                ACCENT,
            );
        }
        let cross = Rect::from_min_size(
            Pos2::new(rect.left() + 58.0, rect.top() + 3.0),
            Vec2::new(58.0, 58.0),
        );
        let arm = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, y), Vec2::new(19.0, 19.0));
        let arms = [
            arm(cross.center().x - 9.5, cross.top()),
            arm(cross.center().x - 9.5, cross.bottom() - 19.0),
            arm(cross.left(), cross.center().y - 9.5),
            arm(cross.right() - 19.0, cross.center().y - 9.5),
        ];
        let mut hovered = None;
        let mut clicked = None;
        for (index, arm_rect) in arms.iter().enumerate() {
            let response =
                ui.interact(*arm_rect, ui.id().with(("dpad-arm", index)), Sense::click());
            if response.hovered() {
                hovered = Some(index);
            }
            if response.clicked() {
                clicked = Some(index);
            }
            let fill = if hovered == Some(index) {
                Color32::from_rgba_unmultiplied(116, 162, 255, 30)
            } else {
                Color32::from_rgb(32, 38, 48)
            };
            painter.rect(
                *arm_rect,
                2.0,
                fill,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
        }
        for (index, dir) in view.dirs.iter().enumerate() {
            let arm_rect = arms[index];
            painter.text(
                arm_rect.center(),
                Align2::CENTER_CENTER,
                &dir.0,
                FontId::proportional(8.0),
                if view.dimmed { TEXT_DIM } else { TEXT_MUTED },
            );
        }
        let text_x = cross.right() + 8.0;
        let summary = if view.summary.is_empty() {
            "Four directions"
        } else {
            &view.summary
        };
        painter.text(
            Pos2::new(text_x, rect.top() + 6.0),
            Align2::LEFT_TOP,
            summary,
            FontId::proportional(10.5),
            if view.accent {
                ACCENT
            } else if view.dimmed {
                TEXT_DIM
            } else {
                TEXT
            },
        );
        if view.summary.is_empty() {
            let galley = painter.layout(
                view.detail.clone(),
                FontId::proportional(9.0),
                TEXT_DIM,
                (rect.right() - text_x - 8.0).max(20.0),
            );
            painter.galley(Pos2::new(text_x, rect.top() + 21.0), galley, TEXT_DIM);
        }
        let response = response.on_hover_text(
            view.dirs
                .iter()
                .map(|(dir, action)| format!("{dir}: {action}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        (response, clicked)
    }

    fn press_together_row(&mut self, ui: &mut Ui) {
        let open = combo_codes(&self.model["gamepad"]["open_combo"]);
        let toggle = combo_codes(&self.model["gamepad"]["mode"]["toggle"]);
        let full = !open.is_empty() && !toggle.is_empty();
        let mut edit = None;
        let mut add = false;
        let mut threshold = self.model["gamepad"]["navi"]["pointer"]["trigger_threshold"]
            .as_f64()
            .unwrap_or(defaults::trigger_threshold());
        let mut threshold_changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Press together")
                    .size(11.0)
                    .strong()
                    .color(TEXT_MUTED),
            );
            for (kind, codes) in [(ComboKind::Open, &open), (ComboKind::Toggle, &toggle)] {
                let text = if codes.is_empty() {
                    format!("{} · not set", kind.label())
                } else {
                    format!("{} · {}", combo_names(self.template, codes), kind.label())
                };
                if chip_button(ui, &text, !codes.is_empty()).clicked() {
                    edit = Some(kind);
                }
                let _ = kind;
            }
            let add_button = ui.add_enabled(!full, egui::Button::new("+ Add"));
            if add_button.clicked() {
                add = true;
            }
            if full {
                add_button.on_disabled_hover_text("Both combos are set");
            }
            ui.separator();
            ui.label(
                RichText::new(i18n::label_for_path(
                    "gamepad.navi.pointer.trigger_threshold",
                    "Trigger counts as held at",
                ))
                .size(10.5)
                .color(TEXT_MUTED),
            );
            threshold_changed = numeric_slider(ui, &mut threshold, TRIGGER_THRESHOLD_SPEC);
        });
        if threshold_changed {
            set_json_path(
                &mut self.model,
                "gamepad.navi.pointer.trigger_threshold",
                json!(threshold),
            );
        }
        self.show_field_error(ui, "gamepad.navi.pointer.trigger_threshold");
        self.show_field_error(ui, "gamepad.open_combo");
        self.show_field_error(ui, "gamepad.mode.toggle");
        if let Some(kind) = edit {
            self.buttons.combo_popover = Some(kind);
        }
        if add {
            let kind = if open.is_empty() {
                ComboKind::Open
            } else {
                ComboKind::Toggle
            };
            if let Some(seed) = seed_combo(kind, &self.model) {
                set_json_path(&mut self.model, kind.path(), json!(seed));
                self.buttons.combo_popover = Some(kind);
            }
        }
    }

    fn buttons_inspector(&mut self, ui: &mut Ui) {
        let Some(code) = self.selected_code() else {
            ui.label(
                RichText::new(i18n::label_for_key(
                    "ui.buttons.select_control",
                    "Select a control on the drawing to see its actions.",
                ))
                .size(10.5)
                .color(TEXT_DIM),
            );
            return;
        };
        let face = button_face_label(self.template, code);
        let desktop = current_action(&self.model, &Situation::Desktop, code);
        let popup = current_action(&self.model, &Situation::Popup, code);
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
        for name in hold_names(&self.model) {
            let layer = &self.model["gamepad"]["navi"]["layers"][name];
            let label = hold_label(self.template, layer);
            let text = if let Some(action) = layer_binding(layer, code) {
                action_label(action)
            } else if hold_codes(layer).contains(code) {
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
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(face).size(11.0).strong().color(ACCENT));
            for part in &parts {
                ui.label(RichText::new(part).size(10.0).color(TEXT_MUTED));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button(format!("Reset {face} to defaults"))
                    .clicked()
                {
                    self.reset_code_to_defaults(code);
                }
            });
        });
        self.show_field_error(ui, &Situation::Desktop.binding_path(code));
        self.show_field_error(ui, &Situation::Popup.binding_path(code));
    }

    fn reset_code_to_defaults(&mut self, code: &str) {
        for situation in [Situation::Desktop, Situation::Popup] {
            let default = default_action(&situation, code);
            set_or_remove(
                &mut self.model,
                match &situation {
                    Situation::Desktop => "gamepad.navi.bindings",
                    Situation::Popup => "gamepad.buttons",
                    Situation::Hold(_) => unreachable!(),
                },
                code,
                default.as_deref(),
            );
        }
        let names = hold_names(&self.model);
        for name in names {
            let default = get_path(
                &template_model()["gamepad"]["navi"]["layers"][&name]["bindings"],
                code,
            )
            .and_then(Value::as_str)
            .map(str::to_string);
            let path = format!("gamepad.navi.layers.{name}.bindings");
            set_or_remove(&mut self.model, &path, code, default.as_deref());
        }
    }

    /// The action picker and the combo editor float above the page beside the
    /// control that opened them.
    fn buttons_popovers(&mut self, ui: &mut Ui) {
        self.action_picker_popover(ui);
        self.combo_popover(ui);
    }

    fn action_picker_popover(&mut self, ui: &mut Ui) {
        let Some(picker) = self.buttons.picker.clone() else {
            return;
        };
        let situation = picker.target.clone();
        let code = picker.code.clone();
        let face = button_face_label(self.template, &code);
        let default = default_action(&situation, &code);
        let current = current_action(&self.model, &situation, &code);
        let mut search = picker.search.clone();
        let mut choice = None;
        let mut close = false;
        let screen = ui.ctx().screen_rect();
        let width = 248.0;
        let pos = Pos2::new(
            (picker.anchor.right() + 6.0).min(screen.right() - width - 8.0),
            (picker.anchor.top() - 4.0).clamp(screen.top() + 8.0, screen.bottom() - 220.0),
        );
        egui::Area::new(egui::Id::new("buttons-action-picker"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(crate::CARD)
                    .stroke(Stroke::new(1.2_f32, ACCENT))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(face).size(12.0).strong());
                            ui.label(
                                RichText::new(situation.label(self.template, &self.model))
                                    .size(10.0)
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Close").clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.label(
                            RichText::new(code.as_str())
                                .monospace()
                                .size(9.0)
                                .color(TEXT_DIM),
                        );
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .id_salt("buttons-picker-scroll")
                            .max_height(320.0)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                choice = action_picker_contents(
                                    ui,
                                    &mut search,
                                    picker_groups(&situation),
                                    current.as_deref().unwrap_or(""),
                                    default.as_deref(),
                                    action_label,
                                );
                            });
                        if matches!(situation, Situation::Desktop)
                            && new_hold_seed(&self.model, &code).is_some()
                            && ui
                                .button("Use as Hold…")
                                .on_hover_text("Creates a Hold with this button as its input")
                                .clicked()
                            && let Some((name, layer)) = new_hold_seed(&self.model, &code)
                        {
                            set_json_path(
                                &mut self.model,
                                &format!("gamepad.navi.layers.{name}"),
                                layer,
                            );
                            self.buttons.situation = Situation::Hold(name);
                            close = true;
                        }
                    });
            });
        if let Some(picker) = self.buttons.picker.as_mut() {
            picker.search = search;
        }
        if close {
            self.buttons.picker = None;
        }
        if let Some(choice) = choice {
            apply_picker_choice(&mut self.model, &situation, &code, choice);
            select_code_for(self, &code);
            self.buttons.picker = None;
        }
        if ui.ctx().input(|input| input.key_pressed(egui::Key::Escape)) {
            self.buttons.picker = None;
        }
    }

    fn combo_popover(&mut self, ui: &mut Ui) {
        let Some(kind) = self.buttons.combo_popover else {
            return;
        };
        let other = combo_codes(combo_value(&self.model["gamepad"], kind.other()));
        let codes = combo_value(&self.model["gamepad"], kind)
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut first = codes
            .first()
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut second = codes
            .get(1)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut close = false;
        let mut clear = false;
        let mut apply = false;
        let screen = ui.ctx().screen_rect();
        let pos = Pos2::new(
            (screen.center().x - 150.0).max(8.0),
            (screen.center().y - 110.0).max(8.0),
        );
        egui::Area::new(egui::Id::new("buttons-combo-editor"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(crate::CARD)
                    .stroke(Stroke::new(1.2_f32, ACCENT))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(300.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(kind.label()).size(12.0).strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Close").clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.label(
                            RichText::new("Both buttons pressed together")
                                .size(10.0)
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("First").size(10.5).color(TEXT_MUTED));
                            let current = first.clone();
                            let partner = second.clone();
                            if let Some(code) = combo_button_menu(ui, &current, |candidate| {
                                !partner.is_empty()
                                    && BTreeSet::from([candidate.to_string(), partner.clone()])
                                        == other
                            }) {
                                first = code.to_string();
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Second").size(10.5).color(TEXT_MUTED));
                            let current = second.clone();
                            let partner = first.clone();
                            if let Some(code) = combo_button_menu(ui, &current, |candidate| {
                                !partner.is_empty()
                                    && BTreeSet::from([candidate.to_string(), partner.clone()])
                                        == other
                            }) {
                                second = code.to_string();
                            }
                        });
                        ui.add_space(4.0);
                        let pair = BTreeSet::from([first.clone(), second.clone()]);
                        let valid = !first.is_empty()
                            && !second.is_empty()
                            && first != second
                            && pair != other;
                        if !valid {
                            ui.label(
                                RichText::new(
                                    "Choose two different buttons that differ from the other combo",
                                )
                                .size(10.0)
                                .color(WARN),
                            );
                        }
                        ui.horizontal(|ui| {
                            if ui.add_enabled(valid, egui::Button::new("Apply")).clicked() {
                                apply = true;
                            }
                            if ui.small_button("Clear").clicked() {
                                clear = true;
                            }
                        });
                    });
            });
        if clear {
            set_json_path(&mut self.model, kind.path(), json!([]));
            self.buttons.combo_popover = None;
        } else if apply {
            set_json_path(&mut self.model, kind.path(), json!([first, second]));
            self.buttons.combo_popover = None;
        } else if close || ui.ctx().input(|input| input.key_pressed(egui::Key::Escape)) {
            self.buttons.combo_popover = None;
        }
    }
}

#[cfg(test)]
mod tests;
