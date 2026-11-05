use super::length::ConfigLength;
use serde::{Deserialize, Serialize};

impl PopupConfig {
    /// Anchor for `output`, or a centred default when it has no entry.
    pub fn placement(&self, output: &str) -> PopupPlacement {
        self.placements
            .iter()
            .find(|placement| placement.output == output)
            .cloned()
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BarConfig {
    /// Niri connector name, for example `eDP-1` or `HDMI-A-1`.
    pub output: String,
    pub edge: Edge,
    pub align: Align,
    pub width: u32,
    pub height: u32,
    pub margin: i32,
    pub offset: i32,
    pub allow_column_join: bool,
    pub show_workspace_labels: bool,
    pub hide_empty_workspaces: bool,
    pub show_capsule: bool,
    pub show_active_indicator: bool,
    pub scroll_to_switch: bool,
    pub scroll_wrap: bool,
    pub scroll_reverse: bool,
    /// Minimum time between workspace moves from one bar's wheel input.
    /// This keeps a free-spinning wheel smooth without losing ratchet clicks.
    pub scroll_repeat_ms: u64,
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            output: String::new(),
            edge: Edge::Top,
            align: Align::Start,
            width: 420,
            height: 38,
            margin: 4,
            offset: 8,
            allow_column_join: false,
            show_workspace_labels: false,
            hide_empty_workspaces: false,
            show_capsule: true,
            show_active_indicator: true,
            scroll_to_switch: true,
            scroll_wrap: true,
            scroll_reverse: false,
            scroll_repeat_ms: 75,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Start,
    Center,
    End,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupConfig {
    pub outputs: PopupOutputs,
    pub surface_mode: PopupSurfaceMode,
    pub follow_delay_ms: u64,
    pub position: PopupPosition,
    pub width: ConfigLength,
    pub height: ConfigLength,
    pub fixed_x: ConfigLength,
    pub fixed_y: ConfigLength,
    /// Per-output anchors, used when `position = "anchored"`. Outputs without an
    /// entry fall back to centred.
    pub placements: Vec<PopupPlacement>,
    /// Size of one monitor's canvas. Each output gets its own canvas and they
    /// are laid out side by side inside the panel.
    pub canvas_width: ConfigLength,
    pub canvas_height: ConfigLength,
    /// Overlay output names in the corner of each monitor canvas. Drawn on top
    /// of the canvas, so toggling it never changes the panel or canvas layout.
    /// Off by default for the icon-only look.
    pub show_labels: bool,
    pub show_titles: bool,
}

impl Default for PopupConfig {
    fn default() -> Self {
        Self {
            outputs: PopupOutputs::Combined,
            surface_mode: PopupSurfaceMode::Mirror,
            follow_delay_ms: 250,
            position: PopupPosition::Anchored,
            width: ConfigLength::Percent(30.0),
            height: ConfigLength::pixels(370.0),
            fixed_x: ConfigLength::pixels(96.0),
            fixed_y: ConfigLength::pixels(80.0),
            placements: Vec::new(),
            canvas_width: ConfigLength::Percent(25.0),
            canvas_height: ConfigLength::Percent(17.0),
            show_labels: false,
            show_titles: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PopupOutputs {
    Focused,
    All,
    Combined,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PopupSurfaceMode {
    Fixed,
    FollowActive,
    Mirror,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PopupPosition {
    Cursor,
    Fixed,
    Center,
    /// Pin the panel to an edge of whichever monitor hosts it, per
    /// [`PopupConfig::placements`].
    Anchored,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnchorX {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnchorY {
    Top,
    #[default]
    Center,
    Bottom,
}

/// Where the panel sits on one particular monitor.
///
/// Each popup surface resolves its placement against its own host output.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupPlacement {
    /// Niri connector name, for example `HDMI-A-1`.
    pub output: String,
    pub x: AnchorX,
    pub y: AnchorY,
    /// Gap kept between the panel and the edges it is anchored to.
    /// Percentage values resolve against width for X and height for Y.
    pub margin: ConfigLength,
}

impl Default for PopupPlacement {
    fn default() -> Self {
        Self {
            output: String::new(),
            x: AnchorX::default(),
            y: AnchorY::default(),
            margin: ConfigLength::pixels(48.0),
        }
    }
}
/// Timing and easing of the popup's transitions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimationConfig {
    /// With this off every transition is applied instantly.
    pub enabled: bool,
    /// Panel open and close, in milliseconds.
    pub panel_ms: f32,
    /// Selection and hover emphasis, in milliseconds.
    pub emphasis_ms: f32,
    /// Canvas scrolling under the focal point, in milliseconds.
    pub scroll_ms: f32,
    /// Scale the panel grows from when opening. 1.0 disables the scale.
    pub open_scale: f32,
}

impl Default for AnimationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            panel_ms: 100.0,
            emphasis_ms: 30.0,
            scroll_ms: 110.0,
            open_scale: 0.55,
        }
    }
}

/// Passive overlay shown while navigating Niri with its own keybinds.
///
/// The popup appears by itself, mirrors where focus has moved to, and hides
/// again once navigation stops. It never takes pointer or keyboard input, so
/// the keybinds driving the navigation keep working.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PeekConfig {
    pub enabled: bool,
    /// How long the overlay lingers after the last focus change. Each further
    /// change restarts the countdown, so it stays up while you keep moving.
    pub duration_ms: u64,
    /// Let the pointer take the overlay over instead of it staying click-through.
    ///
    /// The overlay accepts pointer input over the panel rectangle only, and only
    /// while it is on screen. Moving onto it holds it open; clicking it turns it
    /// into a full manual session in place. The keyboard is never taken, so the
    /// keybinds that raised the overlay keep working while the pointer rests on
    /// it.
    ///
    /// On by default: a click on the overlay promotes it in place.
    pub pointer_takeover: bool,
    /// Allow moving an armed peek from its border. Off keeps peek passive.
    pub border_drag: bool,
    /// How long the overlay stays click-through after appearing.
    ///
    /// A click already travelling towards whatever the overlay just covered must
    /// still land there, so the pointer region is withheld for this long.
    pub click_through_delay_ms: u64,
    /// How long the overlay lingers after the pointer leaves it again.
    ///
    /// Shorter than `duration_ms`: the user just declined it by moving away, and
    /// the full countdown would read as the panel refusing to go.
    pub pointer_leave_delay_ms: u64,
}

impl Default for PeekConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            duration_ms: 2000,
            pointer_takeover: true,
            border_drag: true,
            click_through_delay_ms: 500,
            pointer_leave_delay_ms: 1500,
        }
    }
}

/// How keyboard navigation in the popup relates to Niri's real focus.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NavigationMode {
    /// Move a selection inside the popup and apply it only on confirm.
    Deferred,
    /// Move Niri's focus with every step, alt-tab style.
    Live,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BehaviorConfig {
    /// `deferred` queues the move until confirmed; `live` follows immediately.
    pub navigation: NavigationMode,
    pub drag_threshold: f64,
    /// Allow a manual popup to move when its border is pressed and held.
    pub border_drag: bool,
    /// Border inset, in logical pixels, that starts a popup move press.
    pub popup_grab_region: f64,
    pub empty_drop_floats: bool,
    pub floating_drop_tiles: bool,
    pub focus_after_drop: bool,
    pub snap_cursor_after_drop: bool,
    pub close_on_window_click: bool,
    pub close_on_workspace_click: bool,
    pub close_on_drop: bool,
    /// Close when Niri focus changes outside an XMB action.
    pub close_on_external_focus_change: bool,
    /// Close the manual popup when a click lands outside it. When false,
    /// outside clicks pass through without closing; use
    /// `replay_outside_click` to control click replay after dismissal.
    pub close_on_outside_click: bool,
    /// Replay a captured outside click after manual mode closes.
    pub replay_outside_click: bool,
    pub close_on_escape: bool,
}

impl Default for BehaviorConfig {
    fn default() -> Self {
        Self {
            navigation: NavigationMode::Live,
            drag_threshold: 5.0,
            border_drag: true,
            popup_grab_region: 96.0,
            empty_drop_floats: false,
            floating_drop_tiles: false,
            focus_after_drop: false,
            snap_cursor_after_drop: true,
            close_on_window_click: true,
            close_on_workspace_click: false,
            close_on_drop: false,
            close_on_external_focus_change: false,
            close_on_outside_click: true,
            replay_outside_click: false,
            close_on_escape: true,
        }
    }
}
