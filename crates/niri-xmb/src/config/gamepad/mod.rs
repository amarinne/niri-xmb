use super::limits::{
    ACCEL_BOOST_MAX, ACCEL_BOOST_MIN, ACCEL_DECEL_MAX, ACCEL_DECEL_MIN, ACCEL_SMOOTHING_MAX,
    POINTER_CURVE_MAX, POINTER_CURVE_MIN, POINTER_MAX_STEP_MAX, POINTER_SPEED_MAX,
    SCROLL_SPEED_MAX, TRIGGER_THRESHOLD_MAX,
};
use super::validate::collect;
use anyhow::{Context, Result};
use evdev::{AbsoluteAxisCode, KeyCode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::str::FromStr;

mod xhb;
pub use xhb::*;

#[cfg(test)]
mod tests;

/// Optional built-in controller layout.
///
/// `Auto` detects the layout per device from its name, USB identity, and
/// capabilities. `None` keeps the explicit `buttons` map only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamepadPreset {
    #[default]
    None,
    Auto,
    Xbox,
    Ds4,
    /// Flydigi native layout, including exposed paddle buttons.
    Flydigi,
}

/// Requested controller glyph family, independent of the mapping preset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamepadHints {
    #[default]
    Auto,
    Xbox,
    Playstation,
    Nintendo,
}

/// Game or desktop-navigation mode for the controller.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamepadMode {
    #[default]
    Game,
    Navi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamepadPointerStick {
    Left,
    Right,
}

/// Which input drives a pointer or scroll consumer.
///
/// `auto` is the legacy additive behaviour: the configured stick and any
/// `pointer.move-*` / `pointer.scroll-*` bindings both contribute. `stick`
/// disables the digital bindings and `dpad` parks the stick, so an explicit
/// choice can never leave two sources moving the same consumer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerSource {
    #[default]
    Auto,
    Stick,
    Dpad,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerButton {
    Left,
    Right,
    Middle,
    Side,
    Extra,
}

impl PointerButton {
    pub fn code(self) -> u16 {
        match self {
            Self::Left => KeyCode::BTN_LEFT.0,
            Self::Right => KeyCode::BTN_RIGHT.0,
            Self::Middle => KeyCode::BTN_MIDDLE.0,
            Self::Side => KeyCode::BTN_SIDE.0,
            Self::Extra => KeyCode::BTN_EXTRA.0,
        }
    }
}

/// Immediate compositor action emitted by a navi binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NaviNiriAction {
    FocusWorkspacePrev,
    FocusWorkspaceNext,
    FocusWindowPrev,
    FocusWindowNext,
    MoveWindowWorkspacePrev,
    MoveWindowWorkspaceNext,
    MoveColumnLeft,
    MoveColumnRight,
    FocusMonitorPrev,
    FocusMonitorNext,
    MoveWindowMonitorPrev,
    MoveWindowMonitorNext,
    ToggleOverview,
    CloseWindow,
}

/// An action resolved from a navi button or layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NaviAction {
    Pointer(PointerButton),
    Scroll(i8),
    /// Horizontal wheel step: negative scrolls left, positive right.
    ScrollH(i8),
    Move(i16, i16),
    Niri(NaviNiriAction),
    XmbOpen,
    /// Emit a Linux input key through the daemon's virtual keyboard device.
    Key(u16),
}

/// Parse a navi action string from the config.
pub fn parse_navi_action(value: &str) -> Result<NaviAction> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(name) = value
        .strip_prefix("key.")
        .or_else(|| value.strip_prefix("keyboard."))
    {
        return Ok(NaviAction::Key(keyboard_key_code(name)?));
    }
    let action = match value.as_str() {
        "pointer.left" => NaviAction::Pointer(PointerButton::Left),
        "pointer.right" => NaviAction::Pointer(PointerButton::Right),
        "pointer.middle" => NaviAction::Pointer(PointerButton::Middle),
        "pointer.back" | "pointer.side" | "pointer.m4" => NaviAction::Pointer(PointerButton::Side),
        "pointer.forward" | "pointer.extra" | "pointer.m5" => {
            NaviAction::Pointer(PointerButton::Extra)
        }
        "pointer.move-up" | "pointer.up" => NaviAction::Move(0, -1),
        "pointer.move-down" | "pointer.down" => NaviAction::Move(0, 1),
        "pointer.move-left" | "pointer.left-move" => NaviAction::Move(-1, 0),
        "pointer.move-right" | "pointer.right-move" => NaviAction::Move(1, 0),
        "pointer.scroll-up" => NaviAction::Scroll(-1),
        "pointer.scroll-down" => NaviAction::Scroll(1),
        "pointer.scroll-left" => NaviAction::ScrollH(-1),
        "pointer.scroll-right" => NaviAction::ScrollH(1),
        "xmb.open" => NaviAction::XmbOpen,
        "niri.focus-workspace-prev" => NaviAction::Niri(NaviNiriAction::FocusWorkspacePrev),
        "niri.focus-workspace-next" => NaviAction::Niri(NaviNiriAction::FocusWorkspaceNext),
        "niri.focus-window-prev" => NaviAction::Niri(NaviNiriAction::FocusWindowPrev),
        "niri.focus-window-next" => NaviAction::Niri(NaviNiriAction::FocusWindowNext),
        "niri.move-window-workspace-prev" => {
            NaviAction::Niri(NaviNiriAction::MoveWindowWorkspacePrev)
        }
        "niri.move-window-workspace-next" => {
            NaviAction::Niri(NaviNiriAction::MoveWindowWorkspaceNext)
        }
        "niri.move-column-left" => NaviAction::Niri(NaviNiriAction::MoveColumnLeft),
        "niri.move-column-right" => NaviAction::Niri(NaviNiriAction::MoveColumnRight),
        "niri.focus-monitor-prev" => NaviAction::Niri(NaviNiriAction::FocusMonitorPrev),
        "niri.focus-monitor-next" => NaviAction::Niri(NaviNiriAction::FocusMonitorNext),
        "niri.move-window-monitor-prev" => NaviAction::Niri(NaviNiriAction::MoveWindowMonitorPrev),
        "niri.move-window-monitor-next" => NaviAction::Niri(NaviNiriAction::MoveWindowMonitorNext),
        "niri.toggle-overview" => NaviAction::Niri(NaviNiriAction::ToggleOverview),
        "niri.close-window" => NaviAction::Niri(NaviNiriAction::CloseWindow),
        _ => anyhow::bail!(
            "unknown gamepad navi action {value:?}; expected a pointer, keyboard, xmb, or niri action"
        ),
    };
    Ok(action)
}

/// Parse a compact keyboard action name such as `key.esc`, `key.enter`, or
/// `key.leftctrl`. Full evdev names (`key.KEY_ESC`) are accepted as well.
fn keyboard_key_code(name: &str) -> Result<u16> {
    let name = name.trim().to_ascii_uppercase();
    let alias = match name.as_str() {
        "ESC" | "ESCAPE" => "ESC",
        "RETURN" => "ENTER",
        "CTRL" => "LEFTCTRL",
        "SHIFT" => "LEFTSHIFT",
        "ALT" => "LEFTALT",
        "SUPER" | "META" | "WIN" => "LEFTMETA",
        "DEL" => "DELETE",
        "BACKSPACE" => "BACKSPACE",
        "SPACE" => "SPACE",
        "TAB" => "TAB",
        "UP" => "UP",
        "DOWN" => "DOWN",
        "LEFT" => "LEFT",
        "RIGHT" => "RIGHT",
        _ => name.as_str(),
    };
    let code_name = if alias.starts_with("KEY_") {
        alias.to_string()
    } else {
        format!("KEY_{alias}")
    };
    KeyCode::from_str(&code_name)
        .map(|code| code.code())
        .with_context(|| format!("unknown keyboard key {name:?}; use key.<name> or key.KEY_<name>"))
}

/// Parse an absolute axis name or 16-bit decimal/hex code.
pub fn gamepad_axis_code(name: &str) -> Result<u16> {
    let name = name.trim();
    if name.is_empty() {
        anyhow::bail!("gamepad axis name must not be empty");
    }
    let code = match name {
        "ABS_X" => AbsoluteAxisCode::ABS_X.0,
        "ABS_Y" => AbsoluteAxisCode::ABS_Y.0,
        "ABS_Z" => AbsoluteAxisCode::ABS_Z.0,
        "ABS_RX" => AbsoluteAxisCode::ABS_RX.0,
        "ABS_RY" => AbsoluteAxisCode::ABS_RY.0,
        "ABS_RZ" => AbsoluteAxisCode::ABS_RZ.0,
        _ => {
            let number =
                if let Some(hex) = name.strip_prefix("0x").or_else(|| name.strip_prefix("0X")) {
                    u16::from_str_radix(hex, 16).ok()
                } else {
                    name.parse::<u16>().ok()
                };
            number.with_context(|| {
                format!("unknown gamepad axis {name:?}; use an ABS name or a 16-bit code")
            })?
        }
    };
    Ok(code)
}

/// Where a speed pedal (brake or gas) reads its pull from: an analog trigger
/// axis, or any button treated as a binary 0/1 pedal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PedalInput {
    Axis(u16),
    Button(u16),
}

/// Parse a pedal input: `ABS_Z` / `ABS_RZ` (or their codes) are the analog
/// triggers; any other evdev button name or code is a binary pedal.
pub fn pedal_input(name: &str) -> Result<PedalInput> {
    let name = name.trim();
    match gamepad_axis_code(name) {
        Ok(code) if code == AbsoluteAxisCode::ABS_Z.0 || code == AbsoluteAxisCode::ABS_RZ.0 => {
            Ok(PedalInput::Axis(code))
        }
        Ok(_) if name.starts_with("ABS_") => {
            anyhow::bail!("must be a trigger axis (ABS_Z or ABS_RZ) or a button, got {name:?}")
        }
        _ => gamepad_button_code(name).map(PedalInput::Button),
    }
}

/// One action a gamepad input can trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamepadAction {
    Up,
    Down,
    Left,
    Right,
    /// Next output; matches Tab in the popup.
    Tab,
    /// Previous output; matches Shift+Tab in the popup.
    Back,
    /// Activate the selected window or workspace; matches Return.
    Confirm,
    /// Close the manual popup; matches Escape and follows `close_on_escape`.
    Close,
    /// Show the manual popup from hidden or peek. Also emitted by the
    /// configured simultaneous open combo.
    Open,
}

/// Optional evdev gamepad button map.
///
/// Gamepads are read outside the Wayland seat. The daemon only grabs the
/// device while navi mode is active.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GamepadConfig {
    pub enabled: bool,
    pub hints: GamepadHints,
    pub rescue_combo: bool,
    /// Built-in layout, automatic detection, or no preset. Explicit
    /// `buttons` entries override preset entries by evdev code.
    pub preset: GamepadPreset,
    /// Absolute evdev event device paths. Empty means discover gamepad event
    /// nodes under `/dev/input/event*` by their input capabilities; a device's
    /// `/dev/input/by-id` link is used as its display path when one exists.
    pub devices: Vec<String>,
    /// evdev button name such as `BTN_SOUTH`, or a 16-bit decimal/hex code,
    /// mapped to one manual-popup action. These override preset entries.
    pub buttons: BTreeMap<String, GamepadAction>,
    /// At least two unique evdev button names or 16-bit codes held together to
    /// open the manual popup. Empty disables the combo.
    pub open_combo: Vec<String>,
    /// Game/navi mode and capture behavior.
    pub mode: GamepadModeConfig,
    /// Desktop-navigation pointer, bindings, and modifier layers.
    pub navi: GamepadNaviConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadModeConfig {
    pub default: GamepadMode,
    /// At least two unique codes; empty disables the mode toggle.
    pub toggle: Vec<String>,
    /// Grab the device while navi is active so games do not receive nav input.
    pub grab_in_navi: bool,
    /// Return to game mode when the last controller disconnects.
    pub reset_on_disconnect: bool,
}

impl Default for GamepadModeConfig {
    fn default() -> Self {
        Self {
            default: GamepadMode::Game,
            toggle: vec!["BTN_MODE".into(), "BTN_START".into()],
            grab_in_navi: true,
            reset_on_disconnect: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadPointerAccelConfig {
    pub enabled: bool,
    /// Multiplier at full left trigger. 0.0 is a full stop at full pull; short
    /// of it the factor follows the curve toward 0.01.
    pub decel_floor: f32,
    /// Multiplier at full right trigger.
    pub boost_cap: f32,
    /// Time constant for multiplier changes, in milliseconds.
    pub smoothing_ms: f32,
}

/// Decel factor at a shaped pull (0..=1): `floor^shape`. A floor of exactly 0
/// follows the same curve with 0.01 standing in (`0^shape` would stop at the
/// deadzone), and becomes a true 0 only at full pull.
pub fn decel_factor(floor: f32, shape: f32) -> f32 {
    const ZERO_FLOOR_STAND_IN: f32 = 0.01;
    if floor != 0.0 {
        floor.powf(shape)
    } else if shape >= 1.0 {
        0.0
    } else {
        ZERO_FLOOR_STAND_IN.powf(shape)
    }
}

impl Default for GamepadPointerAccelConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            decel_floor: 0.05,
            boost_cap: 3.0,
            smoothing_ms: 100.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GamepadTriggerPoint {
    /// Absolute trigger pull in 0..1, after the trigger deadzone.
    pub pull: f32,
    /// Effective shaped pull in 0..1.
    pub output: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedSocd {
    /// The most recently pressed speed input wins.
    Last,
    /// The earliest still-held speed input wins.
    First,
    /// Both speed inputs cancel: holding both produces no speed change.
    Cancel,
    /// Both speed inputs multiply, preserving the original behavior.
    #[default]
    Multiply,
    /// Deceleration (LT/brake) wins while both are held.
    PrioDecel,
    /// Acceleration (RT/gas) wins while both are held.
    PrioAccel,
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadPointerConfig {
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub scroll_enabled: bool,
    /// Explicit input source for pointer motion. `auto` keeps the legacy
    /// additive stick + `pointer.move-*` behaviour.
    pub source: PointerSource,
    /// Explicit input source for scrolling, same table as [`Self::source`].
    pub scroll_source: PointerSource,
    pub stick: GamepadPointerStick,
    pub deadzone: f32,
    /// Response exponent; 1.0 is linear.
    pub curve: f32,
    /// Logical pixels per second at full deflection.
    pub speed: f32,
    /// Maximum pointer movement emitted in one frame. Zero disables the cap.
    pub max_step: f32,
    pub invert_x: bool,
    pub invert_y: bool,
    pub scroll_stick: GamepadPointerStick,
    pub scroll_deadzone: f32,
    /// Response exponent for the deadzoned scroll axis; 1.0 is linear.
    pub scroll_curve: f32,
    /// Wheel steps per second at full deflection.
    pub scroll_speed: f32,
    /// Flips horizontal scrolling from the scroll stick's X axis.
    pub scroll_invert_x: bool,
    pub scroll_invert_y: bool,
    /// Pull at which a trigger in a layer `hold` list counts as held. One
    /// threshold applies to every hold.
    pub trigger_threshold: f32,
    /// Deadzone for analog trigger speed modulation.
    pub trigger_deadzone: f32,
    /// Pull at which analog trigger speed modulation reaches full effect.
    pub trigger_full_pull: f32,
    /// Response exponent for trigger speed modulation.
    pub trigger_curve: f32,
    /// Optional bounded piecewise-linear response points. Empty uses
    /// `trigger_curve` exactly as before.
    pub trigger_points: Vec<GamepadTriggerPoint>,
    /// Deadzone for analog trigger scroll-speed modulation.
    pub scroll_trigger_deadzone: f32,
    /// Pull at which analog trigger scroll-speed modulation reaches full effect.
    pub scroll_trigger_full_pull: f32,
    /// Response exponent for trigger scroll-speed modulation.
    pub scroll_trigger_curve: f32,
    /// Optional bounded piecewise-linear response points for scroll speed.
    /// Empty uses `scroll_trigger_curve` exactly as before.
    pub scroll_trigger_points: Vec<GamepadTriggerPoint>,
    /// Input that decelerates (brakes) pointer and scroll speed: an analog
    /// trigger axis (`ABS_Z`, the default, or `ABS_RZ`) or any button, which
    /// acts as a binary 0/1 pedal.
    #[serde(default = "default_decel_axis")]
    pub decel_axis: String,
    /// Input that accelerates (boosts) pointer and scroll speed, like
    /// `decel_axis`. Defaults to the right trigger, `ABS_RZ`.
    #[serde(default = "default_accel_axis")]
    pub accel_axis: String,
    /// Simultaneous speed-control resolution: `last`, `first`, `cancel`,
    /// `multiply`, `prio_decel`, or `prio_accel`. Only affects pointer/scroll
    /// speed, not trigger bindings or layers.
    #[serde(alias = "trigger_socd")]
    pub speed_socd: SpeedSocd,
    pub accel: GamepadPointerAccelConfig,
    pub scroll_accel: GamepadPointerAccelConfig,
}

impl Default for GamepadPointerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            scroll_enabled: true,
            source: PointerSource::Auto,
            scroll_source: PointerSource::Auto,
            stick: GamepadPointerStick::Left,
            deadzone: 0.10,
            curve: 3.0,
            speed: 3200.0,
            max_step: 96.0,
            invert_x: false,
            invert_y: false,
            scroll_stick: GamepadPointerStick::Right,
            scroll_deadzone: 0.10,
            scroll_curve: 3.0,
            scroll_speed: 250.0,
            scroll_invert_x: false,
            scroll_invert_y: false,
            trigger_threshold: 0.5,
            trigger_deadzone: 0.10,
            trigger_full_pull: 1.0,
            trigger_curve: 4.0,
            trigger_points: Vec::new(),
            scroll_trigger_deadzone: 0.10,
            scroll_trigger_full_pull: 1.0,
            scroll_trigger_curve: 4.0,
            scroll_trigger_points: Vec::new(),
            decel_axis: default_decel_axis(),
            accel_axis: default_accel_axis(),
            speed_socd: SpeedSocd::Last,
            accel: GamepadPointerAccelConfig::default(),
            scroll_accel: GamepadPointerAccelConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GamepadAxisHold {
    pub axis: String,
    #[serde(default = "default_trigger_threshold")]
    pub threshold: f32,
}

/// One input in a layer `hold` list: an evdev button or a trigger axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GamepadHoldInput {
    Button(u16),
    Axis(u16),
}

/// Parse one `gamepad.navi.layers.*.hold` entry.
///
/// Button names and codes are accepted as buttons. Only `ABS_Z` and `ABS_RZ`
/// can be held as axes; another `ABS_*` name is rejected.
pub fn gamepad_hold_input(name: &str) -> Result<GamepadHoldInput> {
    let name = name.trim();
    if name.is_empty() {
        anyhow::bail!("gamepad hold input name must not be empty");
    }
    if name.starts_with("ABS_") {
        let code = gamepad_axis_code(name)?;
        if code != AbsoluteAxisCode::ABS_Z.0 && code != AbsoluteAxisCode::ABS_RZ.0 {
            anyhow::bail!("only ABS_Z and ABS_RZ can be held");
        }
        return Ok(GamepadHoldInput::Axis(code));
    }
    gamepad_button_code(name).map(GamepadHoldInput::Button)
}

/// Default threshold for the legacy `hold_axes[].threshold` field.
pub(super) fn default_trigger_threshold() -> f32 {
    0.25
}

fn default_decel_axis() -> String {
    "ABS_Z".to_string()
}

fn default_accel_axis() -> String {
    "ABS_RZ".to_string()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadLayerConfig {
    /// Inputs that activate this hold layer: evdev buttons and/or `ABS_Z` /
    /// `ABS_RZ`, one or two entries. When several layers match, the one with
    /// the most inputs wins.
    pub hold: Vec<String>,
    /// Legacy per-axis holds. Readable for old configs; migration moves each
    /// axis into `hold`. The daemon never writes this field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hold_axes: Vec<GamepadAxisHold>,
    pub bindings: BTreeMap<String, String>,
}

/// A missing table uses defaults; an explicitly empty bindings map inherits Base.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadStudioConfig {
    pub bindings: BTreeMap<String, String>,
}

impl Default for GamepadStudioConfig {
    fn default() -> Self {
        Self {
            bindings: [
                ("BTN_DPAD_UP", "key.up"),
                ("BTN_DPAD_DOWN", "key.down"),
                ("BTN_DPAD_LEFT", "key.left"),
                ("BTN_DPAD_RIGHT", "key.right"),
                ("BTN_SOUTH", "key.enter"),
                ("BTN_EAST", "key.esc"),
                ("BTN_WEST", "key.backspace"),
                ("BTN_NORTH", "key.f9"),
                ("BTN_TL", "key.pageup"),
                ("BTN_TR", "key.pagedown"),
                ("BTN_START", "key.f10"),
            ]
            .into_iter()
            .map(|(key, action)| (key.into(), action.into()))
            .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadNaviConfig {
    pub studio: GamepadStudioConfig,
    pub xhb: GamepadXhbConfig,
    pub pointer: GamepadPointerConfig,
    pub bindings: BTreeMap<String, String>,
    pub layers: BTreeMap<String, GamepadLayerConfig>,
}

impl Default for GamepadNaviConfig {
    fn default() -> Self {
        Self {
            studio: GamepadStudioConfig::default(),
            pointer: GamepadPointerConfig::default(),
            xhb: GamepadXhbConfig::default(),
            bindings: default_navi_bindings(),
            layers: default_navi_layers(),
        }
    }
}

pub(super) fn default_navi_bindings() -> BTreeMap<String, String> {
    [
        ("BTN_SOUTH", "pointer.left"),
        ("BTN_EAST", "pointer.right"),
        ("BTN_WEST", "pointer.middle"),
        ("BTN_NORTH", "xmb.open"),
        ("BTN_SELECT", "key.esc"),
        ("BTN_START", "key.leftmeta"),
        ("BTN_TL", "pointer.back"),
        ("BTN_TR", "pointer.forward"),
        ("BTN_DPAD_UP", "key.up"),
        ("BTN_DPAD_DOWN", "key.down"),
        ("BTN_DPAD_LEFT", "key.left"),
        ("BTN_DPAD_RIGHT", "key.right"),
    ]
    .into_iter()
    .map(|(button, action)| (button.to_string(), action.to_string()))
    .collect()
}

impl Default for GamepadConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hints: GamepadHints::Auto,
            rescue_combo: true,
            preset: GamepadPreset::default(),
            devices: Vec::new(),
            buttons: default_xmb_bindings(),
            open_combo: Vec::new(),
            mode: GamepadModeConfig::default(),
            navi: GamepadNaviConfig::default(),
        }
    }
}

/// Default Popup table. Each button has one action: D-pad navigation, both
/// South and North confirm, East and Select close, and the bumpers step to the
/// previous and next output. Start and Guide stay unbound because the open
/// combo and the mode toggle use them.
pub(super) fn default_xmb_bindings() -> BTreeMap<String, GamepadAction> {
    XBOX_XMB_PRESET
        .iter()
        .map(|(button, action)| ((*button).to_string(), *action))
        .collect()
}

/// Xbox and DS4 Popup tables. Linux exposes both families through the same
/// positional key codes, so the tables are intentionally identical.
pub(crate) const XBOX_XMB_PRESET: &[(&str, GamepadAction)] = &[
    ("BTN_DPAD_UP", GamepadAction::Up),
    ("BTN_DPAD_DOWN", GamepadAction::Down),
    ("BTN_DPAD_LEFT", GamepadAction::Left),
    ("BTN_DPAD_RIGHT", GamepadAction::Right),
    ("BTN_SOUTH", GamepadAction::Confirm),
    ("BTN_NORTH", GamepadAction::Confirm),
    ("BTN_EAST", GamepadAction::Close),
    ("BTN_SELECT", GamepadAction::Close),
    ("BTN_TL", GamepadAction::Back),
    ("BTN_TR", GamepadAction::Tab),
];

pub(crate) const DS4_XMB_PRESET: &[(&str, GamepadAction)] = XBOX_XMB_PRESET;

/// Flydigi table: the Xbox controls plus the native M1-M4 paddles.
pub(crate) const FLYDIGI_XMB_PRESET: &[(&str, GamepadAction)] = &[
    ("BTN_DPAD_UP", GamepadAction::Up),
    ("BTN_DPAD_DOWN", GamepadAction::Down),
    ("BTN_DPAD_LEFT", GamepadAction::Left),
    ("BTN_DPAD_RIGHT", GamepadAction::Right),
    ("BTN_SOUTH", GamepadAction::Confirm),
    ("BTN_NORTH", GamepadAction::Confirm),
    ("BTN_EAST", GamepadAction::Close),
    ("BTN_SELECT", GamepadAction::Close),
    ("BTN_TL", GamepadAction::Back),
    ("BTN_TR", GamepadAction::Tab),
    ("BTN_TRIGGER_HAPPY1", GamepadAction::Left),
    ("BTN_TRIGGER_HAPPY2", GamepadAction::Right),
    ("BTN_TRIGGER_HAPPY3", GamepadAction::Back),
    ("BTN_TRIGGER_HAPPY4", GamepadAction::Confirm),
];

pub(crate) fn preset_xmb_entries(
    preset: GamepadPreset,
) -> &'static [(&'static str, GamepadAction)] {
    match preset {
        GamepadPreset::Xbox | GamepadPreset::Auto => XBOX_XMB_PRESET,
        GamepadPreset::Ds4 => DS4_XMB_PRESET,
        GamepadPreset::Flydigi => FLYDIGI_XMB_PRESET,
        GamepadPreset::None => &[],
    }
}

fn default_navi_layers() -> BTreeMap<String, GamepadLayerConfig> {
    let layer = |hold: &[&str], bindings: &[(&str, &str)]| GamepadLayerConfig {
        hold: hold.iter().map(|input| (*input).to_string()).collect(),
        hold_axes: Vec::new(),
        bindings: bindings
            .iter()
            .map(|(button, action)| (button.to_string(), action.to_string()))
            .collect(),
    };
    BTreeMap::from([
        (
            "monitor".into(),
            layer(
                &["ABS_Z", "ABS_RZ"],
                &[
                    ("BTN_DPAD_LEFT", "niri.focus-monitor-prev"),
                    ("BTN_DPAD_RIGHT", "niri.focus-monitor-next"),
                    ("BTN_DPAD_UP", "niri.move-window-monitor-prev"),
                    ("BTN_DPAD_DOWN", "niri.move-window-monitor-next"),
                    ("BTN_SOUTH", "niri.focus-monitor-next"),
                ],
            ),
        ),
        (
            "window".into(),
            layer(
                &["BTN_TR"],
                &[
                    ("BTN_DPAD_LEFT", "niri.move-window-workspace-prev"),
                    ("BTN_DPAD_RIGHT", "niri.move-window-workspace-next"),
                    ("BTN_DPAD_UP", "niri.move-column-left"),
                    ("BTN_DPAD_DOWN", "niri.move-column-right"),
                ],
            ),
        ),
        (
            "workspace".into(),
            layer(
                &["BTN_TL"],
                &[
                    ("BTN_DPAD_LEFT", "niri.focus-workspace-prev"),
                    ("BTN_DPAD_RIGHT", "niri.focus-workspace-next"),
                    ("BTN_DPAD_UP", "niri.focus-window-prev"),
                    ("BTN_DPAD_DOWN", "niri.focus-window-next"),
                ],
            ),
        ),
    ])
}

impl GamepadConfig {
    pub(super) fn validate_all(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let navi_has_input = self.rescue_combo
            || !self.navi.studio.bindings.is_empty()
            || self.navi.pointer.enabled
            || self.navi.pointer.scroll_enabled
            || !self.navi.bindings.is_empty()
            || !self.navi.layers.is_empty()
            || (self.navi.xhb.enabled
                && XhbSet::ALL
                    .iter()
                    .any(|set| !self.navi.xhb.bindings(*set).is_empty()));
        if self.enabled
            && self.preset == GamepadPreset::None
            && self.buttons.is_empty()
            && self.open_combo.is_empty()
            && !navi_has_input
        {
            errors.push(
                "gamepad must define XMB buttons, an open combo, or navi input when gamepad.enabled is true and gamepad.preset is \"none\""
                    .to_string(),
            );
        }
        for (index, device) in self.devices.iter().enumerate() {
            let device = device.trim();
            if device.is_empty() {
                errors.push(format!("gamepad.devices[{index}] must not be empty"));
            } else if !Path::new(device).is_absolute() {
                errors.push(format!(
                    "gamepad.devices[{index}] must be an absolute path: {device}"
                ));
            }
        }
        let mut codes = HashSet::new();
        for (name, action) in &self.buttons {
            if *action == GamepadAction::Open {
                errors.push(format!(
                    "gamepad.buttons.{name}: \"open\" works only on the desktop; bind xmb.open in gamepad.navi.bindings"
                ));
            }
            match gamepad_button_code(name).with_context(|| format!("gamepad.buttons.{name}")) {
                Ok(code) => {
                    if !codes.insert(code) {
                        errors.push(format!(
                            "gamepad.buttons contains duplicate code {code:#06x} via {name:?}"
                        ));
                    }
                }
                Err(error) => errors.push(format!("{error:#}")),
            }
        }
        let open_combo = match self.open_combo_codes() {
            Ok(codes) => codes,
            Err(error) => {
                errors.push(format!("{error:#}"));
                HashSet::new()
            }
        };
        let mode_toggle = match self.mode_toggle_codes() {
            Ok(codes) => codes,
            Err(error) => {
                errors.push(format!("{error:#}"));
                HashSet::new()
            }
        };
        if !open_combo.is_empty() && open_combo == mode_toggle {
            errors.push("gamepad.mode.toggle must differ from gamepad.open_combo".to_string());
        }
        errors.extend(self.navi.validate_all());
        errors
    }

    /// Apply the bindings migration (M1-M5) and return notes for each change
    /// that affects behaviour.
    ///
    /// The function works on the deserialized struct, so the daemon (TOML) and
    /// the config studio (JSON model) share one implementation. It is
    /// idempotent: once a config has the current shape, a second call returns
    /// no notes and leaves the tables unchanged.
    pub fn migrate(&mut self) -> Vec<String> {
        let mut changed = false;
        changed |= self.migrate_preset_buttons();

        let mut hold_notes = Vec::new();
        changed |= self.migrate_hold_axes(&mut hold_notes);

        // M3 must see the Popup `open` entry and the original Desktop keys.
        let open_buttons: Vec<String> = self
            .buttons
            .iter()
            .filter(|(_, action)| **action == GamepadAction::Open)
            .map(|(button, _)| button.clone())
            .collect();
        let mut passthrough_notes = Vec::new();
        changed |= self.migrate_key_passthrough(&mut passthrough_notes);
        let mut open_notes = Vec::new();
        changed |= self.migrate_open_buttons(&mut open_notes, &open_buttons);

        let mut duplicate_notes = Vec::new();
        changed |= self.migrate_duplicate_holds(&mut duplicate_notes);

        // Notes about keys that used to reach the popup describe the run that
        // removed passthrough. An already migrated config has no changes, so
        // it reports nothing.
        let mut notes = hold_notes;
        if changed {
            notes.append(&mut passthrough_notes);
        }
        notes.append(&mut open_notes);
        notes.append(&mut duplicate_notes);
        notes
    }

    /// M4: write the configured preset's Popup table into `buttons`.
    ///
    /// Names that are already bound stay untouched. A numeric alias for the
    /// same evdev code also counts as bound, so migration never introduces a
    /// duplicate code beside a user's explicit entry.
    fn migrate_preset_buttons(&mut self) -> bool {
        let mut existing_codes = self
            .buttons
            .keys()
            .filter_map(|name| gamepad_button_code(name).ok())
            .collect::<HashSet<_>>();
        let mut changed = false;
        for (name, action) in preset_xmb_entries(self.preset) {
            let Ok(code) = gamepad_button_code(name) else {
                continue;
            };
            if self.buttons.contains_key(*name) || !existing_codes.insert(code) {
                continue;
            }
            self.buttons.insert((*name).to_string(), *action);
            changed = true;
        }
        changed
    }

    /// M1: move `hold_axes` into `hold` and make the shared trigger threshold
    /// the value those axes used.
    fn migrate_hold_axes(&mut self, notes: &mut Vec<String>) -> bool {
        let mut thresholds = Vec::new();
        for (name, layer) in &self.navi.layers {
            for axis in &layer.hold_axes {
                thresholds.push((name.clone(), axis.threshold));
            }
        }
        if thresholds.is_empty() {
            return false;
        }
        let target = thresholds
            .iter()
            .fold(f32::NEG_INFINITY, |max, (_, value)| max.max(*value));
        let first_value = thresholds[0].1;
        let all_equal = thresholds.iter().all(|(_, value)| *value == first_value);
        let old = self.navi.pointer.trigger_threshold;
        if all_equal {
            if old != target {
                self.navi.pointer.trigger_threshold = target;
                notes.push(format!(
                    "Trigger hold threshold set to {} (the {} layer's value; the old {} had no effect).",
                    format_percent(target),
                    thresholds[0].0,
                    format_percent(old)
                ));
            }
        } else {
            self.navi.pointer.trigger_threshold = target;
            let mut noted = HashSet::new();
            for (name, value) in &thresholds {
                if *value != target && noted.insert(name.clone()) {
                    notes.push(format!(
                        "gamepad.navi.layers.{name}.hold_axes threshold {} was dropped; the shared hold threshold is {}",
                        format_percent(*value),
                        format_percent(target)
                    ));
                }
            }
        }
        for layer in self.navi.layers.values_mut() {
            let axes = std::mem::take(&mut layer.hold_axes);
            for axis in axes {
                if !layer.hold.contains(&axis.axis) {
                    layer.hold.push(axis.axis);
                }
            }
        }
        // Any parsed axis means this run rewrote the layer shape.
        true
    }

    /// M3: copy the effect of Desktop `key.*` bindings into the Popup table.
    fn migrate_key_passthrough(&mut self, notes: &mut Vec<String>) -> bool {
        let bindings: Vec<(String, String)> = self
            .navi
            .bindings
            .iter()
            .map(|(button, action)| (button.clone(), action.clone()))
            .collect();
        let mut popup_codes = self
            .buttons
            .iter()
            .filter(|(_, action)| **action != GamepadAction::Open)
            .filter_map(|(name, _)| gamepad_button_code(name).ok())
            .collect::<HashSet<_>>();
        let mut changed = false;
        for (button, action) in bindings {
            let Ok(NaviAction::Key(code)) = parse_navi_action(&action) else {
                continue;
            };
            let Ok(button_code) = gamepad_button_code(&button) else {
                continue;
            };
            // A real Popup action already covers this code, possibly under a
            // numeric alias. `Open` does not: it never acts in the Popup
            // situation.
            if popup_codes.contains(&button_code) {
                continue;
            }
            match popup_action_for_key(code) {
                Some(popup) => {
                    self.buttons.insert(button, popup);
                    popup_codes.insert(button_code);
                    changed = true;
                }
                None => notes.push(format!(
                    "{}: {} no longer reaches the open popup",
                    button_label(&button),
                    key_label(code)
                )),
            }
        }
        changed
    }

    /// M2: move a Popup `open` action to Desktop `xmb.open`.
    fn migrate_open_buttons(&mut self, notes: &mut Vec<String>, open_buttons: &[String]) -> bool {
        let mut changed = false;
        for button in open_buttons {
            match self.navi.bindings.get(button).cloned() {
                Some(desktop) if !desktop.trim().is_empty() => {
                    if desktop != "xmb.open" {
                        self.navi
                            .bindings
                            .insert(button.clone(), "xmb.open".to_string());
                        notes.push(format!(
                            "{}: desktop {desktop} was replaced by xmb.open; open is not a popup action",
                            button_label(button)
                        ));
                        changed = true;
                    }
                }
                _ => {
                    self.navi
                        .bindings
                        .insert(button.clone(), "xmb.open".to_string());
                    changed = true;
                }
            }
            if self.buttons.get(button) == Some(&GamepadAction::Open) {
                self.buttons.remove(button);
                changed = true;
            }
        }
        changed
    }

    /// M5: merge layers with the same hold set into the first by name.
    fn migrate_duplicate_holds(&mut self, notes: &mut Vec<String>) -> bool {
        let mut groups: BTreeMap<Vec<GamepadHoldInput>, Vec<String>> = BTreeMap::new();
        for (name, layer) in &self.navi.layers {
            let mut hold = Vec::new();
            let mut valid = true;
            for input in &layer.hold {
                match gamepad_hold_input(input) {
                    Ok(value) => hold.push(value),
                    Err(_) => {
                        valid = false;
                        break;
                    }
                }
            }
            if !valid || hold.is_empty() {
                continue;
            }
            hold.sort_unstable();
            hold.dedup();
            groups.entry(hold).or_default().push(name.clone());
        }

        let mut changed = false;
        for group in groups.into_values().filter(|group| group.len() > 1) {
            let keep = &group[0];
            for duplicate in &group[1..] {
                let Some(layer) = self.navi.layers.get(duplicate) else {
                    continue;
                };
                let bindings: Vec<(String, String)> = layer
                    .bindings
                    .iter()
                    .map(|(button, action)| (button.clone(), action.clone()))
                    .collect();
                for (button, action) in bindings {
                    let keep_has_button = self
                        .navi
                        .layers
                        .get(keep)
                        .is_some_and(|layer| layer.bindings.contains_key(&button));
                    if keep_has_button {
                        notes.push(format!(
                            "gamepad.navi.layers.{duplicate}.bindings.{button} dropped: {keep} holds the same inputs and already binds it"
                        ));
                    } else if let Some(layer) = self.navi.layers.get_mut(keep) {
                        layer.bindings.insert(button, action);
                    }
                }
                self.navi.layers.remove(duplicate);
                changed = true;
            }
        }
        changed
    }

    /// Recovery replaces all control behavior and preserves source eligibility.
    pub fn default_controls(&self) -> Self {
        Self {
            enabled: self.enabled,
            devices: self.devices.clone(),
            preset: self.preset,
            hints: self.hints,
            rescue_combo: self.rescue_combo,
            ..Self::default()
        }
    }

    /// Parse and validate the simultaneous open-combo codes.
    pub fn open_combo_codes(&self) -> Result<HashSet<u16>> {
        combo_codes(&self.open_combo, "gamepad.open_combo")
    }

    /// Parse and validate the game/navi toggle combo.
    pub fn mode_toggle_codes(&self) -> Result<HashSet<u16>> {
        combo_codes(&self.mode.toggle, "gamepad.mode.toggle")
    }
}

fn combo_codes(names: &[String], label: &str) -> Result<HashSet<u16>> {
    let mut codes = HashSet::new();
    for (index, name) in names.iter().enumerate() {
        let code = gamepad_button_code(name).with_context(|| format!("{label}[{index}]"))?;
        if !codes.insert(code) {
            anyhow::bail!("{label} contains duplicate code {code:#06x} via {name:?}");
        }
    }
    if codes.len() == 1 {
        anyhow::bail!("{label} must contain at least two unique button codes");
    }
    Ok(codes)
}

impl GamepadNaviConfig {
    pub(super) fn validate_all(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let pointer = &self.pointer;
        errors.extend(self.xhb.validate_all());
        for (name, value) in [
            ("deadzone", pointer.deadzone),
            ("scroll_deadzone", pointer.scroll_deadzone),
        ] {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                errors.push(format!(
                    "gamepad.navi.pointer.{name} must be between 0.0 and 1.0"
                ));
            }
        }
        if !pointer.trigger_threshold.is_finite()
            || !(0.0..=TRIGGER_THRESHOLD_MAX).contains(&pointer.trigger_threshold)
        {
            errors.push(format!(
                "gamepad.navi.pointer.trigger_threshold must be between 0.0 and {TRIGGER_THRESHOLD_MAX}"
            ));
        }
        for (name, value) in [
            ("curve", pointer.curve),
            ("scroll_curve", pointer.scroll_curve),
        ] {
            if !value.is_finite() || !(POINTER_CURVE_MIN..=POINTER_CURVE_MAX).contains(&value) {
                errors.push(format!(
                    "gamepad.navi.pointer.{name} must be between {POINTER_CURVE_MIN} and {POINTER_CURVE_MAX}"
                ));
            }
        }
        for (name, value, max) in [
            ("speed", pointer.speed, POINTER_SPEED_MAX),
            ("max_step", pointer.max_step, POINTER_MAX_STEP_MAX),
            ("scroll_speed", pointer.scroll_speed, SCROLL_SPEED_MAX),
        ] {
            if !value.is_finite() || !(0.0..=max).contains(&value) {
                errors.push(format!(
                    "gamepad.navi.pointer.{name} must be between 0.0 and {max}"
                ));
            }
        }
        errors.extend(validate_trigger_shape(
            pointer.trigger_deadzone,
            pointer.trigger_full_pull,
            pointer.trigger_curve,
            &pointer.trigger_points,
            "gamepad.navi.pointer.trigger",
        ));
        errors.extend(validate_trigger_shape(
            pointer.scroll_trigger_deadzone,
            pointer.scroll_trigger_full_pull,
            pointer.scroll_trigger_curve,
            &pointer.scroll_trigger_points,
            "gamepad.navi.pointer.scroll_trigger",
        ));
        for (name, accel) in [
            ("accel", &pointer.accel),
            ("scroll_accel", &pointer.scroll_accel),
        ] {
            let label = format!("gamepad.navi.pointer.{name}");
            if !accel.decel_floor.is_finite()
                || !(ACCEL_DECEL_MIN..=ACCEL_DECEL_MAX).contains(&accel.decel_floor)
            {
                errors.push(format!(
                    "{label}.decel_floor must be between {ACCEL_DECEL_MIN} and {ACCEL_DECEL_MAX}"
                ));
            }
            if !accel.boost_cap.is_finite()
                || !(ACCEL_BOOST_MIN..=ACCEL_BOOST_MAX).contains(&accel.boost_cap)
            {
                errors.push(format!(
                    "{label}.boost_cap must be between {ACCEL_BOOST_MIN} and {ACCEL_BOOST_MAX}"
                ));
            }
            if !accel.smoothing_ms.is_finite()
                || !(0.0..=ACCEL_SMOOTHING_MAX).contains(&accel.smoothing_ms)
            {
                errors.push(format!(
                    "{label}.smoothing_ms must be between 0 and {ACCEL_SMOOTHING_MAX}"
                ));
            }
        }
        let mut speed_inputs = Vec::new();
        for (name, value) in [
            ("decel_axis", &pointer.decel_axis),
            ("accel_axis", &pointer.accel_axis),
        ] {
            let field = format!("gamepad.navi.pointer.{name}");
            match pedal_input(value) {
                Ok(input) => speed_inputs.push(input),
                Err(error) => errors.push(format!("{field}: {error:#}")),
            }
        }
        if speed_inputs.len() == 2 && speed_inputs[0] == speed_inputs[1] {
            errors.push(
                "gamepad.navi.pointer.decel_axis and accel_axis must name different inputs"
                    .to_string(),
            );
        }

        collect(
            &mut errors,
            validate_navi_bindings(&self.bindings, "gamepad.navi.bindings"),
        );
        collect(
            &mut errors,
            validate_navi_bindings(&self.studio.bindings, "gamepad.navi.studio.bindings"),
        );
        let mut holds: Vec<(String, HashSet<GamepadHoldInput>)> = Vec::new();
        for (name, layer) in &self.layers {
            let label = format!("gamepad.navi.layers.{name}");
            if layer.hold.is_empty() {
                errors.push(format!(
                    "{label}.hold must name at least one button or trigger"
                ));
            }
            if layer.hold.len() > 2 {
                errors.push(format!("{label}.hold supports at most two inputs"));
            }
            let mut hold_inputs = HashSet::new();
            for input in &layer.hold {
                match gamepad_hold_input(input).with_context(|| format!("{label}.hold.{input}")) {
                    Ok(code) => {
                        if !hold_inputs.insert(code) {
                            errors.push(format!("{label}.hold contains duplicate input {input:?}"));
                        }
                    }
                    Err(error) => errors.push(format!("{error:#}")),
                }
            }
            if !hold_inputs.is_empty() {
                holds.push((name.clone(), hold_inputs));
            }
            collect(
                &mut errors,
                validate_navi_bindings(&layer.bindings, &format!("{label}.bindings")),
            );
        }
        for (index, (name, hold)) in holds.iter().enumerate() {
            for (other_name, other_hold) in &holds[index + 1..] {
                if hold == other_hold {
                    errors.push(format!(
                        "gamepad.navi.layers.{name} and gamepad.navi.layers.{other_name} hold the same inputs"
                    ));
                }
            }
        }
        errors
    }
}

impl GamepadNaviConfig {
    /// Effective studio controls at rest: explicit studio entries win, the
    /// rest inherit Base. Mirrors the dispatcher's at-rest chain (no set
    /// latched, no Hold held) so status readers show what the daemon acts.
    pub fn studio_effective_bindings(&self) -> BTreeMap<String, String> {
        let mut effective = self.bindings.clone();
        effective.extend(self.studio.bindings.clone());
        effective
    }
}

fn validate_trigger_shape(
    deadzone: f32,
    full_pull: f32,
    curve: f32,
    points: &[GamepadTriggerPoint],
    label: &str,
) -> Vec<String> {
    let mut errors = Vec::new();
    let deadzone_key = format!("{label}_deadzone");
    let full_pull_key = format!("{label}_full_pull");
    let curve_key = format!("{label}_curve");
    let points_key = format!("{label}_points");
    if !(0.0..=0.9).contains(&deadzone) {
        errors.push(format!("{deadzone_key} must be between 0.0 and 0.9"));
    }
    if !full_pull.is_finite() || !(0.5..=1.0).contains(&full_pull) {
        errors.push(format!(
            "{full_pull_key} must be finite and between 0.5 and 1.0"
        ));
    }
    if full_pull <= deadzone + 0.10 {
        errors.push(format!(
            "{full_pull_key} must be greater than {deadzone_key} + 0.10"
        ));
    }
    if !curve.is_finite() || !(POINTER_CURVE_MIN..=POINTER_CURVE_MAX).contains(&curve) {
        errors.push(format!(
            "{curve_key} must be between {POINTER_CURVE_MIN} and {POINTER_CURVE_MAX}"
        ));
    }
    if points.len() > 5 {
        errors.push(format!("{points_key} supports at most 5 interior points"));
    }
    let mut previous_pull = deadzone;
    let mut previous_output = 0.0_f32;
    for (index, point) in points.iter().enumerate() {
        let point_key = format!("{points_key}[{index}]");
        if !point.pull.is_finite() || !point.output.is_finite() {
            errors.push(format!("{point_key} must be finite"));
        }
        if point.pull <= deadzone || point.pull >= full_pull {
            errors.push(format!(
                "{point_key}.pull must be greater than {deadzone_key} and less than {full_pull_key}"
            ));
        }
        if point.pull - previous_pull < 0.10 {
            errors.push(format!(
                "{point_key}.pull must be at least 0.10 after the previous point"
            ));
        }
        if !(0.0..=1.0).contains(&point.output) || point.output < previous_output {
            errors.push(format!(
                "{point_key}.output must be non-decreasing and between 0.0 and 1.0"
            ));
        }
        previous_pull = point.pull;
        previous_output = point.output;
    }
    errors
}

fn validate_navi_bindings(bindings: &BTreeMap<String, String>, label: &str) -> Result<()> {
    let mut codes = HashSet::new();
    for (button, action) in bindings {
        let code = gamepad_button_code(button).with_context(|| format!("{label}.{button}"))?;
        if !codes.insert(code) {
            anyhow::bail!("{label} contains duplicate code {code:#06x} via {button:?}");
        }
        parse_navi_action(action).with_context(|| format!("{label}.{button}"))?;
    }
    Ok(())
}

/// Parse an evdev button name or a 16-bit numeric code.
pub fn gamepad_button_code(name: &str) -> Result<u16> {
    let name = name.trim();
    if name.is_empty() {
        anyhow::bail!("gamepad button name must not be empty");
    }
    if let Ok(code) = KeyCode::from_str(name) {
        return Ok(code.code());
    }
    let number = if let Some(hex) = name.strip_prefix("0x").or_else(|| name.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).ok()
    } else {
        name.parse::<u16>().ok()
    };
    number.with_context(|| {
        format!("unknown gamepad button {name:?}; use an evdev name or a 16-bit code")
    })
}

fn format_percent(value: f32) -> String {
    format!("{}%", (value * 100.0).round() as i32)
}

/// Popup action that matches the old key passthrough for a Desktop key.
fn popup_action_for_key(code: u16) -> Option<GamepadAction> {
    match code {
        code if code == KeyCode::KEY_ESC.0 => Some(GamepadAction::Close),
        code if code == KeyCode::KEY_ENTER.0 => Some(GamepadAction::Confirm),
        code if code == KeyCode::KEY_UP.0 => Some(GamepadAction::Up),
        code if code == KeyCode::KEY_DOWN.0 => Some(GamepadAction::Down),
        code if code == KeyCode::KEY_LEFT.0 => Some(GamepadAction::Left),
        code if code == KeyCode::KEY_RIGHT.0 => Some(GamepadAction::Right),
        code if code == KeyCode::KEY_TAB.0 => Some(GamepadAction::Tab),
        _ => None,
    }
}

/// Printed controller label used in migration notes.
fn button_label(button: &str) -> String {
    match button {
        "BTN_SOUTH" => "A".to_string(),
        "BTN_EAST" => "B".to_string(),
        "BTN_WEST" => "X".to_string(),
        "BTN_NORTH" => "Y".to_string(),
        "BTN_TL" => "LB".to_string(),
        "BTN_TR" => "RB".to_string(),
        "BTN_SELECT" => "Select".to_string(),
        "BTN_START" => "Start".to_string(),
        "BTN_MODE" => "Guide".to_string(),
        other => other.to_string(),
    }
}

/// Key name used in migration notes.
fn key_label(code: u16) -> String {
    match code {
        code if code == KeyCode::KEY_ESC.0 => "Esc".to_string(),
        code if code == KeyCode::KEY_ENTER.0 => "Enter".to_string(),
        code if code == KeyCode::KEY_LEFTMETA.0 => "Super".to_string(),
        code if code == KeyCode::KEY_LEFTCTRL.0 => "Ctrl".to_string(),
        code if code == KeyCode::KEY_LEFTALT.0 => "Alt".to_string(),
        code if code == KeyCode::KEY_LEFTSHIFT.0 => "Shift".to_string(),
        code if code == KeyCode::KEY_TAB.0 => "Tab".to_string(),
        code if code == KeyCode::KEY_SPACE.0 => "Space".to_string(),
        other => format!("key {other:#06x}"),
    }
}
