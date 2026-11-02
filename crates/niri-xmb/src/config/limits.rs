/// Largest logical-pixel length accepted for popup dimensions and bar lengths.
pub const MAX_LOGICAL_DIMENSION_PX: u32 = 8192;
/// Largest size in logical pixels for compact elements such as bar thickness
/// and font sizes.
const MAX_COMPACT_SIZE_PX: u32 = 512;
/// Largest thickness accepted across a bar that runs along a screen edge.
pub const MAX_BAR_THICKNESS_PX: u32 = MAX_COMPACT_SIZE_PX;
/// Longest timeout, in milliseconds, accepted for delays and animations.
pub const MAX_DURATION_MS: u64 = 60_000;
/// Longest wheel-switch repeat interval accepted for a bar.
pub const MAX_BAR_SCROLL_REPEAT_MS: u64 = 5_000;

/// Pointer and scroll tuning bounds shared with the config studio sliders.
pub const POINTER_CURVE_MIN: f32 = 0.05;
pub const POINTER_CURVE_MAX: f32 = 5.0;
pub const POINTER_SPEED_MAX: f32 = 8000.0;
pub const POINTER_MAX_STEP_MAX: f32 = 512.0;
pub const SCROLL_SPEED_MAX: f32 = 1000.0;
/// Smallest and largest multiplier at full decel.
pub const ACCEL_DECEL_MIN: f32 = 0.0;
pub const ACCEL_DECEL_MAX: f32 = 1.0;
/// Smallest and largest multiplier at full accel.
pub const ACCEL_BOOST_MIN: f32 = 1.0;
pub const ACCEL_BOOST_MAX: f32 = 100.0;
pub const ACCEL_SMOOTHING_MAX: f32 = 500.0;
/// Largest analog pull accepted for a layer hold threshold.
pub const TRIGGER_THRESHOLD_MAX: f32 = 1.0;

/// Largest logical-pixel style length accepted by the daemon.
pub const STYLE_LENGTH_MAX: f32 = 2048.0;
/// Largest style font size in logical pixels.
pub const STYLE_FONT_SIZE_MAX: f32 = MAX_COMPACT_SIZE_PX as f32;
/// Largest style icon size in logical pixels.
pub const STYLE_ICON_SIZE_MAX: u32 = 1024;

/// Typical slider ranges for the config studio, in display units.
///
/// These are soft display ranges only: a slider spans one of them so the
/// matching [`Default`] value sits near the middle of the bar, covering
/// values suited to normal use. Validation still uses the `*_MAX` bounds
/// above, and the studio's value box accepts any value the daemon validates —
/// a value outside the bar parks the knob at that end instead of being
/// clamped. Each range is twice its nonzero default, or the default's
/// natural band where zero is not meaningful; the tests in
/// `niri-xmb-config-studio` check them against the actual defaults.
pub mod slider_typical {
    use std::ops::RangeInclusive;

    // Style defaults live in `StyleConfig::default`.
    /// Panel radius, default 16; up to 48 covers the rounder panels used in
    /// normal layouts without making the default sit near one end.
    pub const STYLE_PANEL_RADIUS: RangeInclusive<f64> = 0.0..=48.0;
    /// Popup border width, default 1.5.
    pub const STYLE_BORDER_WIDTH: RangeInclusive<f64> = 0.0..=3.0;
    /// Panel padding, default 6; up to 16 covers the usual generous insets.
    pub const STYLE_PANEL_PADDING: RangeInclusive<f64> = 0.0..=16.0;
    /// Shadow offset, default 0: centred, since a shadow can fall either way.
    pub const STYLE_SHADOW_OFFSET: RangeInclusive<f64> = -8.0..=8.0;
    /// Shadow spread, default 4.
    pub const STYLE_SHADOW_SPREAD: RangeInclusive<f64> = 0.0..=8.0;
    /// Dim alpha in percent, default 50%.
    pub const STYLE_DIM_ALPHA: RangeInclusive<f64> = 0.0..=100.0;
    /// Small-element radius, default 12.
    pub const STYLE_RADIUS: RangeInclusive<f64> = 0.0..=24.0;
    /// Empty-workspace dot radius, default 1.
    pub const STYLE_EMPTY_DOT_RADIUS: RangeInclusive<f64> = 0.0..=2.0;
    /// Icon size, default 32; icons below 16 px are not a normal size.
    pub const STYLE_ICON_SIZE: RangeInclusive<f64> = 16.0..=64.0;
    /// Focused icon size, default 40.
    pub const STYLE_ICON_SIZE_FOCUSED: RangeInclusive<f64> = 20.0..=80.0;
    /// Label font size, default 12.
    pub const STYLE_LABEL_FONT_SIZE: RangeInclusive<f64> = 8.0..=20.0;
    /// Title font size, default 12.
    pub const STYLE_TITLE_FONT_SIZE: RangeInclusive<f64> = 8.0..=20.0;
    /// Popup item gap, default 10.
    pub const STYLE_GAP: RangeInclusive<f64> = 0.0..=20.0;
    /// Canvas gap, default 12.
    pub const STYLE_CANVAS_GAP: RangeInclusive<f64> = 0.0..=24.0;
    /// Column gap, default 10.
    pub const STYLE_COLUMN_GAP: RangeInclusive<f64> = 0.0..=20.0;
    /// Stack gap, default 15.
    pub const STYLE_STACK_GAP: RangeInclusive<f64> = 0.0..=30.0;
    /// Row gap, default 15.
    pub const STYLE_ROW_GAP: RangeInclusive<f64> = 0.0..=30.0;
    /// Urgent ring width, default 1.5.
    pub const STYLE_URGENT_RING_WIDTH: RangeInclusive<f64> = 0.0..=3.0;
    /// Urgent ring padding, default 4.
    pub const STYLE_URGENT_RING_PADDING: RangeInclusive<f64> = 0.0..=8.0;
    /// Urgent glow spread, default 8.
    pub const STYLE_URGENT_GLOW_SPREAD: RangeInclusive<f64> = 0.0..=16.0;
    /// Urgent glow alpha in percent, default 80%: below 40% the glow is
    /// invisible, so the bar starts there.
    pub const STYLE_URGENT_GLOW_ALPHA: RangeInclusive<f64> = 40.0..=100.0;
    /// Urgent badge radius, default 6.
    pub const STYLE_URGENT_BADGE_RADIUS: RangeInclusive<f64> = 0.0..=12.0;
    /// Background angle in degrees, default 180.
    pub const STYLE_BACKGROUND_ANGLE: RangeInclusive<f64> = 0.0..=360.0;

    // Popup defaults live in `PopupConfig`, `PeekConfig`, and `AnimationConfig`.
    // `ConfigLength` rows (`popup.width`, `fixed_x`, …) derive their bar from
    // the default and the unit shown, because the same field can be edited in
    // pixels or as a percentage of a live output.
    /// Focus follow delay, default 250 ms.
    pub const POPUP_FOLLOW_DELAY: RangeInclusive<f64> = 0.0..=500.0;
    /// Peek linger, default 2000 ms.
    pub const PEEK_DURATION: RangeInclusive<f64> = 0.0..=4000.0;
    /// Peek arm grace, default 500 ms.
    pub const PEEK_ARM_GRACE: RangeInclusive<f64> = 0.0..=1000.0;
    /// Peek demote linger, default 1500 ms.
    pub const PEEK_DEMOTE: RangeInclusive<f64> = 0.0..=3000.0;
    /// Panel transition, default 100 ms.
    pub const ANIMATION_PANEL: RangeInclusive<f64> = 0.0..=200.0;
    /// Selection emphasis, default 30 ms.
    pub const ANIMATION_EMPHASIS: RangeInclusive<f64> = 0.0..=60.0;
    /// Canvas scroll, default 110 ms.
    pub const ANIMATION_SCROLL: RangeInclusive<f64> = 0.0..=220.0;
    /// Open scale, default 0.55.
    pub const ANIMATION_OPEN_SCALE: RangeInclusive<f64> = 0.1..=1.0;
    /// Border grab region, default 96.
    pub const BEHAVIOR_GRAB_REGION: RangeInclusive<f64> = 0.0..=192.0;
    /// Drag threshold, default 5.
    pub const BEHAVIOR_DRAG_THRESHOLD: RangeInclusive<f64> = 0.0..=10.0;

    // Bar defaults live in `BarConfig::default`.
    /// Bar width, default 420.
    pub const BAR_WIDTH: RangeInclusive<f64> = 0.0..=840.0;
    /// Bar height, default 38.
    pub const BAR_HEIGHT: RangeInclusive<f64> = 0.0..=76.0;
    /// Bar margin, default 4.
    pub const BAR_MARGIN: RangeInclusive<f64> = 0.0..=8.0;
    /// Bar offset, default 8.
    pub const BAR_OFFSET: RangeInclusive<f64> = 0.0..=16.0;
    /// Wheel repeat interval, default 75 ms.
    pub const BAR_SCROLL_REPEAT: RangeInclusive<f64> = 0.0..=150.0;

    // Pointer and trigger defaults live in `GamepadPointerConfig` and
    // `GamepadPointerAccelConfig::default`.
    /// Stick deadzone in percent, default 10%.
    pub const NAVI_DEADZONE: RangeInclusive<f64> = 0.0..=20.0;
    /// Stick response exponent, default 3.
    pub const NAVI_CURVE: RangeInclusive<f64> = 1.0..=5.0;
    /// Trigger shape exponent, default 4.
    pub const NAVI_TRIGGER_CURVE: RangeInclusive<f64> = 2.0..=5.0;
    /// Pointer speed in px/s, default 3200.
    pub const NAVI_SPEED: RangeInclusive<f64> = 1600.0..=4800.0;
    /// Largest pointer step, default 96.
    pub const NAVI_MAX_STEP: RangeInclusive<f64> = 0.0..=192.0;
    /// Scroll speed in steps/s, default 250.
    pub const NAVI_SCROLL_SPEED: RangeInclusive<f64> = 0.0..=500.0;
    /// Shared hold trigger threshold in percent, default 50%.
    pub const NAVI_TRIGGER_THRESHOLD: RangeInclusive<f64> = 0.0..=100.0;
    /// Decel floor at full pull, default 0.05: a small multiplier, so the bar
    /// spans the low end where the precision tuning lives.
    pub const NAVI_DECEL_FLOOR: RangeInclusive<f64> = 0.0..=0.10;
    /// Boost cap at full pull, default 3.
    pub const NAVI_BOOST_CAP: RangeInclusive<f64> = 1.0..=5.0;
    /// Multiplier smoothing, default 100 ms.
    pub const NAVI_SMOOTHING: RangeInclusive<f64> = 0.0..=200.0;
    /// Analog hold-axis threshold in percent, default 25%.
    pub const NAVI_HOLD_AXIS_THRESHOLD: RangeInclusive<f64> = 0.0..=50.0;
}

pub(super) const MAX_LOGICAL_DIMENSION: f32 = MAX_LOGICAL_DIMENSION_PX as f32;
pub(super) const MAX_OFFSET: f32 = MAX_LOGICAL_DIMENSION;
pub(super) const MAX_ANIMATION_MS: f32 = MAX_DURATION_MS as f32;
