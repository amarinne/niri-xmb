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
/// Valid bounds for `animation.open_scale`.
pub const ANIMATION_OPEN_SCALE_MIN: f32 = 0.1;
pub const ANIMATION_OPEN_SCALE_MAX: f32 = 2.0;

/// Pointer and scroll tuning bounds shared with the config studio sliders.
pub const POINTER_CURVE_MIN: f32 = 0.05;
pub const POINTER_CURVE_MAX: f32 = 5.0;
pub const POINTER_SPEED_MAX: f32 = 8000.0;
pub const POINTER_MAX_STEP_MAX: f32 = 512.0;
pub const SCROLL_SPEED_MAX: f32 = 8000.0;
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
    /// Panel radius, default 32; up to 64 covers the rounder panels used in
    /// normal layouts without making the default sit near one end.
    pub const STYLE_PANEL_RADIUS: RangeInclusive<f64> = 0.0..=64.0;
    pub const STYLE_BORDER_WIDTH: RangeInclusive<f64> = 0.0..=3.0;
    /// Panel padding, default 10; up to 20 covers the usual generous insets.
    pub const STYLE_PANEL_PADDING: RangeInclusive<f64> = 0.0..=20.0;
    /// Shadow offset, default 0: centred, since a shadow can fall either way.
    pub const STYLE_SHADOW_OFFSET: RangeInclusive<f64> = -8.0..=8.0;
    pub const STYLE_SHADOW_SPREAD: RangeInclusive<f64> = 0.0..=8.0;
    pub const STYLE_DIM_ALPHA: RangeInclusive<f64> = 0.0..=100.0;
    pub const STYLE_RADIUS: RangeInclusive<f64> = 0.0..=24.0;
    pub const STYLE_EMPTY_DOT_RADIUS: RangeInclusive<f64> = 0.0..=2.0;
    /// Icon size, default 32; icons below 16 px are not a normal size.
    pub const STYLE_ICON_SIZE: RangeInclusive<f64> = 16.0..=64.0;
    pub const STYLE_ICON_SIZE_FOCUSED: RangeInclusive<f64> = 20.0..=80.0;
    pub const STYLE_LABEL_FONT_SIZE: RangeInclusive<f64> = 8.0..=20.0;
    pub const STYLE_TITLE_FONT_SIZE: RangeInclusive<f64> = 8.0..=20.0;
    pub const STYLE_GAP: RangeInclusive<f64> = 0.0..=20.0;
    pub const STYLE_CANVAS_GAP: RangeInclusive<f64> = 0.0..=24.0;
    pub const STYLE_COLUMN_GAP: RangeInclusive<f64> = 0.0..=20.0;
    pub const STYLE_STACK_GAP: RangeInclusive<f64> = 0.0..=32.0;
    pub const STYLE_ROW_GAP: RangeInclusive<f64> = 0.0..=32.0;
    pub const STYLE_URGENT_RING_WIDTH: RangeInclusive<f64> = 0.0..=3.0;
    pub const STYLE_URGENT_RING_PADDING: RangeInclusive<f64> = 0.0..=8.0;
    pub const STYLE_URGENT_GLOW_SPREAD: RangeInclusive<f64> = 0.0..=16.0;
    /// Urgent glow alpha in percent, default 80%: below 40% the glow is
    /// invisible, so the bar starts there.
    pub const STYLE_URGENT_GLOW_ALPHA: RangeInclusive<f64> = 40.0..=100.0;
    pub const STYLE_URGENT_BADGE_RADIUS: RangeInclusive<f64> = 0.0..=12.0;
    pub const STYLE_BACKGROUND_ANGLE: RangeInclusive<f64> = 0.0..=360.0;

    // Popup defaults live in `PopupConfig`, `PeekConfig`, and `AnimationConfig`.
    // `ConfigLength` rows (`popup.width`, `fixed_x`, …) derive their bar from
    // the default and the unit shown, because the same field can be edited in
    // pixels or as a percentage of a live output.
    pub const POPUP_FOLLOW_DELAY: RangeInclusive<f64> = 0.0..=500.0;
    pub const PEEK_DURATION: RangeInclusive<f64> = 0.0..=3000.0;
    pub const PEEK_ARM_GRACE: RangeInclusive<f64> = 0.0..=1000.0;
    pub const PEEK_DEMOTE: RangeInclusive<f64> = 0.0..=3000.0;
    pub const ANIMATION_PANEL: RangeInclusive<f64> = 0.0..=200.0;
    pub const ANIMATION_EMPHASIS: RangeInclusive<f64> = 0.0..=60.0;
    pub const ANIMATION_SCROLL: RangeInclusive<f64> = 0.0..=220.0;
    pub const ANIMATION_OPEN_SCALE: RangeInclusive<f64> = 0.4..=1.0;
    pub const BEHAVIOR_GRAB_REGION: RangeInclusive<f64> = 0.0..=800.0;
    pub const BEHAVIOR_DRAG_THRESHOLD: RangeInclusive<f64> = 0.0..=12.0;

    // Bar defaults live in `BarConfig::default`.
    pub const BAR_WIDTH: RangeInclusive<f64> = 0.0..=840.0;
    pub const BAR_HEIGHT: RangeInclusive<f64> = 0.0..=76.0;
    pub const BAR_MARGIN: RangeInclusive<f64> = 0.0..=8.0;
    pub const BAR_OFFSET: RangeInclusive<f64> = 0.0..=16.0;
    pub const BAR_SCROLL_REPEAT: RangeInclusive<f64> = 0.0..=150.0;

    // Pointer and trigger defaults live in `GamepadPointerConfig` and
    // `GamepadPointerAccelConfig::default`.
    pub const NAVI_DEADZONE: RangeInclusive<f64> = 0.0..=16.0;
    pub const NAVI_CURVE: RangeInclusive<f64> = 1.0..=3.0;
    pub const NAVI_TRIGGER_CURVE: RangeInclusive<f64> = 1.0..=3.0;
    pub const NAVI_SPEED: RangeInclusive<f64> = 800.0..=4000.0;
    pub const NAVI_MAX_STEP: RangeInclusive<f64> = 0.0..=64.0;
    pub const NAVI_SCROLL_SPEED: RangeInclusive<f64> = 1000.0..=6000.0;
    pub const NAVI_TRIGGER_THRESHOLD: RangeInclusive<f64> = 0.0..=60.0;
    /// Decel floor at full pull, default 0.09: a small multiplier, so the bar
    /// spans the low end where the precision tuning lives.
    pub const NAVI_DECEL_FLOOR: RangeInclusive<f64> = 0.0..=0.20;
    pub const NAVI_BOOST_CAP: RangeInclusive<f64> = 1.0..=7.0;
    pub const NAVI_SMOOTHING: RangeInclusive<f64> = 0.0..=50.0;
}

pub(super) const MAX_LOGICAL_DIMENSION: f32 = MAX_LOGICAL_DIMENSION_PX as f32;
pub(super) const MAX_OFFSET: f32 = MAX_LOGICAL_DIMENSION;
pub(super) const MAX_ANIMATION_MS: f32 = MAX_DURATION_MS as f32;
