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

mod popup;
pub use popup::*;

mod xhb;
pub use xhb::*;

#[cfg(test)]
mod tests;

/// Optional built-in controller layout.
///
/// `Auto` detects the layout per device from its name, USB identity, and
/// capabilities. `None` leaves evdev codes unchanged.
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
    /// Open the manual popup, or close it when it is already open.
    XmbToggle,
    /// Emit Linux input keys through the daemon's virtual keyboard device:
    /// one key, or a combo such as Ctrl+W held and released together.
    Key(KeyChord),
}

/// Most keys one keyboard action may hold at once, such as Ctrl+Shift+Alt+T.
pub const KEY_CHORD_MAX: usize = 4;

/// One to [`KEY_CHORD_MAX`] distinct evdev key codes. Keys press in order and
/// release in reverse, so `key.leftctrl+w` sends Ctrl down, W down, W up,
/// Ctrl up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyChord {
    codes: [u16; KEY_CHORD_MAX],
    len: u8,
}

impl KeyChord {
    pub const fn single(code: u16) -> Self {
        let mut codes = [0; KEY_CHORD_MAX];
        codes[0] = code;
        Self { codes, len: 1 }
    }

    /// Keys in press order.
    pub fn codes(&self) -> &[u16] {
        &self.codes[..usize::from(self.len)]
    }
}

/// Parse a navi action string from the config.
pub fn parse_navi_action(value: &str) -> Result<NaviAction> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(name) = value
        .strip_prefix("key.")
        .or_else(|| value.strip_prefix("keyboard."))
    {
        return Ok(NaviAction::Key(key_chord(name)?));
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
        "xmb.toggle" => NaviAction::XmbToggle,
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

/// Parse `esc` or a `+`-joined combo such as `leftctrl+leftshift+t`.
fn key_chord(names: &str) -> Result<KeyChord> {
    let mut chord = KeyChord {
        codes: [0; KEY_CHORD_MAX],
        len: 0,
    };
    for name in names.split('+') {
        if name.trim().is_empty() {
            anyhow::bail!("empty key in keyboard combo {names:?}");
        }
        let code = keyboard_key_code(name)?;
        if chord.codes().contains(&code) {
            anyhow::bail!("keyboard combo {names:?} repeats {name:?}");
        }
        if usize::from(chord.len) == KEY_CHORD_MAX {
            anyhow::bail!("keyboard combo {names:?} has more than {KEY_CHORD_MAX} keys");
        }
        chord.codes[usize::from(chord.len)] = code;
        chord.len += 1;
    }
    Ok(chord)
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
        "INS" => "INSERT",
        "PGUP" => "PAGEUP",
        "PGDN" => "PAGEDOWN",
        "PRTSC" | "PRINTSCREEN" => "SYSRQ",
        "SCRLK" => "SCROLLLOCK",
        "CAPS" => "CAPSLOCK",
        "NUM" => "NUMLOCK",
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

/// Optional evdev gamepad button map.
///
/// Gamepads are read outside the Wayland seat. The daemon only grabs the
/// device while navi mode or the manual popup is active.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct GamepadConfig {
    pub enabled: bool,
    /// Allow controller popup verbs to navigate Config Studio in Game mode
    /// (and via fallback takeover when the daemon is down). Off keeps live
    /// controller detection and telemetry without moving studio focus.
    pub studio_navigation: bool,
    pub button_glyphs: GamepadHints,
    pub rescue_combo: bool,
    /// Built-in device normalization, automatic detection, or no mapping.
    pub preset: GamepadPreset,
    /// Absolute evdev event device paths. Empty means discover gamepad event
    /// nodes under `/dev/input/event*` by their input capabilities; a device's
    /// `/dev/input/by-id` link is used as its display path when one exists.
    pub devices: Vec<String>,
    /// Eight popup verbs, each with keyboard and gamepad input lists.
    pub popup: BTreeMap<String, PopupBinding>,
    /// Face button for automatic Confirm; explicit verb button lists take precedence.
    pub popup_confirm_button: PopupConfirmButton,
    /// At least two unique evdev button names or 16-bit codes held together to
    /// open the manual popup. Empty disables the combo.
    pub open_combo: Vec<String>,
    /// Game/navi mode and capture behavior.
    pub mode: GamepadModeConfig,
    /// Desktop-navigation pointer, bindings, and modsets.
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
            decel_floor: 0.09,
            boost_cap: 4.0,
            smoothing_ms: 20.0,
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

/// Apply an exponent curve to a signed or unsigned normalized value.
pub fn shape_value(value: f32, curve: f32) -> f32 {
    value.signum() * value.abs().powf(curve.max(POINTER_CURVE_MIN))
}

/// Deadzone and curve shaping for a normalized single-axis magnitude in `0..=1`.
pub fn shape_axis(input: f32, deadzone: f32, curve: f32) -> f32 {
    let input = input.clamp(0.0, 1.0);
    if input <= deadzone {
        return 0.0;
    }
    let normalized = ((input - deadzone) / (1.0 - deadzone).max(0.001)).clamp(0.0, 1.0);
    normalized.powf(curve.max(POINTER_CURVE_MIN))
}

/// Map a raw analog trigger pull (`0..=1`) through deadzone, full-pull cap, and
/// either custom piecewise-linear control points or a power curve.
pub fn shape_trigger(
    value: f32,
    deadzone: f32,
    full_pull: f32,
    curve: f32,
    points: &[GamepadTriggerPoint],
) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= deadzone {
        return 0.0;
    }
    if value >= full_pull {
        return 1.0;
    }
    if points.is_empty() {
        let normalized = ((value - deadzone) / (full_pull - deadzone).max(0.001)).clamp(0.0, 1.0);
        return normalized.powf(curve.max(POINTER_CURVE_MIN));
    }
    let mut previous_pull = deadzone;
    let mut previous_output = 0.0_f32;
    for point in points {
        if value <= point.pull {
            let span = (point.pull - previous_pull).max(0.001);
            let t = ((value - previous_pull) / span).clamp(0.0, 1.0);
            return previous_output + (point.output - previous_output) * t;
        }
        previous_pull = point.pull;
        previous_output = point.output;
    }
    let span = (full_pull - previous_pull).max(0.001);
    previous_output + (1.0 - previous_output) * ((value - previous_pull) / span).clamp(0.0, 1.0)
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
#[serde(default, deny_unknown_fields)]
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
    pub full_pull: f32,
    /// Response exponent for trigger speed modulation.
    pub trigger_curve: f32,
    /// Optional bounded piecewise-linear response points. Empty uses
    /// `trigger_curve` exactly as before.
    pub trigger_points: Vec<GamepadTriggerPoint>,
    /// Deadzone for analog trigger scroll-speed modulation.
    pub scroll_trigger_deadzone: f32,
    /// Pull at which analog trigger scroll-speed modulation reaches full effect.
    pub scroll_full_pull: f32,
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
    /// speed, not trigger bindings or modsets.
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
            deadzone: 0.05,
            curve: 1.8,
            speed: 2400.0,
            max_step: 32.0,
            invert_x: false,
            invert_y: false,
            scroll_stick: GamepadPointerStick::Right,
            scroll_deadzone: 0.05,
            scroll_curve: 1.8,
            scroll_speed: 3000.0,
            scroll_invert_x: false,
            scroll_invert_y: false,
            trigger_threshold: 0.3,
            trigger_deadzone: 0.10,
            full_pull: 1.0,
            trigger_curve: 2.05,
            trigger_points: Vec::new(),
            scroll_trigger_deadzone: 0.10,
            scroll_full_pull: 1.0,
            scroll_trigger_curve: 2.05,
            scroll_trigger_points: Vec::new(),
            decel_axis: default_decel_axis(),
            accel_axis: default_accel_axis(),
            speed_socd: SpeedSocd::Last,
            accel: GamepadPointerAccelConfig::default(),
            scroll_accel: GamepadPointerAccelConfig::default(),
        }
    }
}

/// One input in a modset activator: an evdev button or a trigger axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GamepadModsetInput {
    Button(u16),
    Axis(u16),
}

/// Parse one `gamepad.navi.modset[].activator` entry.
///
/// Button names and codes are accepted as buttons. Only `ABS_Z` and `ABS_RZ`
/// can be held as axes; another `ABS_*` name is rejected.
pub fn gamepad_modset_input(name: &str) -> Result<GamepadModsetInput> {
    let name = name.trim();
    if name.is_empty() {
        anyhow::bail!("modset activator input name must not be empty");
    }
    if name.starts_with("ABS_") {
        let code = gamepad_axis_code(name)?;
        if code != AbsoluteAxisCode::ABS_Z.0 && code != AbsoluteAxisCode::ABS_RZ.0 {
            anyhow::bail!("only ABS_Z and ABS_RZ can be held");
        }
        return Ok(GamepadModsetInput::Axis(code));
    }
    gamepad_button_code(name).map(GamepadModsetInput::Button)
}

fn default_decel_axis() -> String {
    "ABS_Z".to_string()
}

fn default_accel_axis() -> String {
    "ABS_RZ".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GamepadNaviConfig {
    pub xhb: GamepadXhbConfig,
    pub modset: Vec<GamepadModsetConfig>,
    pub pointer: GamepadPointerConfig,
    pub bindings: BTreeMap<String, String>,
}

impl Default for GamepadNaviConfig {
    fn default() -> Self {
        Self {
            pointer: GamepadPointerConfig::default(),
            xhb: GamepadXhbConfig::default(),
            modset: default_modsets(),
            bindings: default_navi_bindings(),
        }
    }
}

pub(super) fn default_navi_bindings() -> BTreeMap<String, String> {
    [
        ("BTN_SOUTH", "pointer.left"),
        ("BTN_EAST", "pointer.right"),
        ("BTN_WEST", "pointer.middle"),
        ("BTN_NORTH", "xmb.toggle"),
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
            enabled: false,
            studio_navigation: true,
            button_glyphs: GamepadHints::Auto,
            rescue_combo: true,
            preset: GamepadPreset::default(),
            devices: Vec::new(),
            popup: default_popup_bindings(),
            popup_confirm_button: PopupConfirmButton::default(),
            open_combo: Vec::new(),
            mode: GamepadModeConfig::default(),
            navi: GamepadNaviConfig::default(),
        }
    }
}

impl GamepadConfig {
    pub(super) fn validate_all(&self) -> Vec<String> {
        let mut errors = Vec::new();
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
        errors.extend(validate_popup(&self.popup, self.popup_confirm_button));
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

    /// Recovery replaces all control behavior and preserves source eligibility.
    pub fn default_controls(&self) -> Self {
        Self {
            enabled: self.enabled,
            devices: self.devices.clone(),
            preset: self.preset,
            button_glyphs: self.button_glyphs,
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
        errors.extend(xhb::validate_modsets(&self.modset));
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
            pointer.full_pull,
            pointer.trigger_curve,
            &pointer.trigger_points,
            "gamepad.navi.pointer.trigger",
            "gamepad.navi.pointer.full_pull",
        ));
        errors.extend(validate_trigger_shape(
            pointer.scroll_trigger_deadzone,
            pointer.scroll_full_pull,
            pointer.scroll_trigger_curve,
            &pointer.scroll_trigger_points,
            "gamepad.navi.pointer.scroll_trigger",
            "gamepad.navi.pointer.scroll_full_pull",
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
        errors
    }
}

fn validate_trigger_shape(
    deadzone: f32,
    full_pull: f32,
    curve: f32,
    points: &[GamepadTriggerPoint],
    label: &str,
    full_pull_key: &str,
) -> Vec<String> {
    let mut errors = Vec::new();
    let deadzone_key = format!("{label}_deadzone");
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
