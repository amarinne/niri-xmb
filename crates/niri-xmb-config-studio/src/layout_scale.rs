//! Scale-to-fit window layout.
//!
//! The studio is authored once for a 1920-point-wide window. The UI zoom
//! follows the window's zoom-independent width, so the same layout is shown
//! at every supported window size instead of several breakpoint layouts.

use eframe::egui::{Context, Key, Modifiers};

/// Logical window width the layout is authored for, in points.
pub(crate) const BASELINE_WIDTH: f32 = 1920.0;

/// The fit zoom never leaves this range. Below it the layout narrows past the
/// authored width; above it the layout widens.
pub(crate) const FIT_MIN: f32 = 0.8;
pub(crate) const FIT_MAX: f32 = 1.5;

/// Fit zoom changes snap to this step.
pub(crate) const FIT_STEP: f32 = 0.05;

/// Smallest window in logical pixels.
pub(crate) const MIN_WINDOW: [f32; 2] = [900.0, 600.0];

/// The manual zoom multiplier behind Ctrl+plus, Ctrl+minus, and Ctrl+0.
/// The step and limits match egui's own GUI zoom shortcuts.
pub(crate) const USER_ZOOM_MIN: f32 = 0.2;
pub(crate) const USER_ZOOM_MAX: f32 = 5.0;
pub(crate) const USER_ZOOM_STEP: f32 = 0.1;

/// Canonical review sizes in logical pixels: the authored baseline, a wide
/// window at the zoom cap, a narrow laptop window, and the smallest window.
#[cfg(test)]
pub(crate) const CANONICAL_NAMES: [&str; 4] = ["baseline", "wide", "narrow", "minimum"];
#[cfg(test)]
pub(crate) const CANONICAL_SIZES: [[f32; 2]; 4] = [
    [1920.0, 1080.0],
    [3000.0, 1400.0],
    [1100.0, 800.0],
    [900.0, 600.0],
];

/// The zoom this window width gets at the default manual multiplier.
pub(crate) fn fit_zoom(logical_width: f32) -> f32 {
    quantise(raw_zoom(logical_width))
}

/// Fit zoom for a window that already had `previous`: the zoom holds until
/// the width moves the raw value by more than half a step, so dragging a
/// window edge does not make the UI shimmer.
pub(crate) fn held_zoom(logical_width: f32, previous: Option<f32>) -> f32 {
    let raw = raw_zoom(logical_width);
    match previous {
        Some(previous) if (raw - previous).abs() <= FIT_STEP * 0.5 => quantise(previous),
        Some(_) => quantise(raw),
        None => fit_zoom(logical_width),
    }
}

fn raw_zoom(logical_width: f32) -> f32 {
    if logical_width.is_nan() {
        1.0
    } else {
        (logical_width / BASELINE_WIDTH).clamp(FIT_MIN, FIT_MAX)
    }
}

fn quantise(zoom: f32) -> f32 {
    ((zoom * 20.0).round() / 20.0).clamp(FIT_MIN, FIT_MAX)
}

/// The point size the layout sees for a logical window at the fit zoom.
#[cfg(test)]
pub(crate) fn layout_points(logical: [f32; 2]) -> [f32; 2] {
    let zoom = fit_zoom(logical[0]);
    [logical[0] / zoom, logical[1] / zoom]
}

/// The zoom-independent window width: points times the zoom currently
/// applied. Applying a different zoom scales the screen rect by the same
/// ratio, so this value does not move when the fit zoom changes.
pub(crate) fn logical_width(ctx: &Context) -> f32 {
    ctx.screen_rect().width() * ctx.zoom_factor()
}

/// Apply the fit zoom for this frame and return the fit factor used.
pub(crate) fn apply(ctx: &Context, user_zoom: f32, previous: Option<f32>) -> f32 {
    let fit = held_zoom(logical_width(ctx), previous);
    ctx.set_zoom_factor(user_zoom * fit);
    fit
}

/// A Ctrl+plus, Ctrl+minus, or Ctrl+0 press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ZoomKey {
    In,
    Out,
    Reset,
}

/// Take one manual zoom key press from this frame's input.
pub(crate) fn zoom_key(ctx: &Context) -> Option<ZoomKey> {
    ctx.input_mut(|input| {
        if input.consume_key(Modifiers::COMMAND, Key::Num0) {
            Some(ZoomKey::Reset)
        } else if input.consume_key(Modifiers::COMMAND, Key::Plus)
            || input.consume_key(Modifiers::COMMAND, Key::Equals)
        {
            Some(ZoomKey::In)
        } else if input.consume_key(Modifiers::COMMAND, Key::Minus) {
            Some(ZoomKey::Out)
        } else {
            None
        }
    })
}

/// The manual multiplier after one zoom key, rounded to the 0.1 step.
pub(crate) fn apply_zoom_key(user_zoom: f32, key: ZoomKey) -> f32 {
    let next = match key {
        ZoomKey::Reset => 1.0,
        ZoomKey::In => user_zoom + USER_ZOOM_STEP,
        ZoomKey::Out => user_zoom - USER_ZOOM_STEP,
    };
    ((next.clamp(USER_ZOOM_MIN, USER_ZOOM_MAX) * 10.0).round() / 10.0)
        .clamp(USER_ZOOM_MIN, USER_ZOOM_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(left: f32, right: f32) -> bool {
        (left - right).abs() < 1e-4
    }

    #[test]
    fn canonical_sizes_get_the_expected_zoom_and_points() {
        let expected = [
            (1.0, [1920.0, 1080.0]),
            (1.5, [2000.0, 933.333_3]),
            (0.8, [1375.0, 1000.0]),
            (0.8, [1125.0, 750.0]),
        ];
        for (index, size) in CANONICAL_SIZES.into_iter().enumerate() {
            let (zoom, points) = expected[index];
            assert!(
                close(fit_zoom(size[0]), zoom),
                "{} zoom {}",
                CANONICAL_NAMES[index],
                fit_zoom(size[0])
            );
            let got = layout_points(size);
            assert!(
                close(got[0], points[0]) && close(got[1], points[1]),
                "{} points {got:?}",
                CANONICAL_NAMES[index]
            );
        }
    }

    #[test]
    fn fit_zoom_clamps_at_the_floor_and_cap() {
        for width in [0.0, 100.0, 640.0, 1100.0, 1536.0] {
            assert!(close(fit_zoom(width), FIT_MIN), "{width}");
        }
        for width in [2880.0, 3000.0, 5000.0] {
            assert!(close(fit_zoom(width), FIT_MAX), "{width}");
        }
    }

    #[test]
    fn fit_zoom_quantises_to_the_five_percent_step() {
        // 1.02 rounds down, 1.03 rounds up.
        assert!(close(fit_zoom(1920.0 * 1.02), 1.0));
        assert!(close(fit_zoom(1920.0 * 1.03), 1.05));
        assert!(close(fit_zoom(1920.0 * 1.074), 1.05));
        assert!(close(fit_zoom(1920.0 * 1.076), 1.1));
        for width in (1100..=2800).step_by(7) {
            let zoom = fit_zoom(width as f32);
            let steps = zoom * 20.0;
            assert!(
                (steps - steps.round()).abs() < 1e-3,
                "{width} gave {zoom}, not a 0.05 step"
            );
        }
    }

    #[test]
    fn held_zoom_ignores_moves_under_half_a_step() {
        let hold = held_zoom(1920.0, Some(1.0));
        assert!(close(hold, 1.0));

        let held = held_zoom(1920.0 * 1.02, Some(1.0));
        assert!(close(held, 1.0), "2% is under half a step");
        let changed = held_zoom(1920.0 * 1.03, Some(1.0));
        assert!(close(changed, 1.05), "3% crosses half a step");

        // Once at 1.05, a 2% drop still holds it.
        let held = held_zoom(1920.0 * 1.03, Some(1.05));
        assert!(close(held, 1.05));
    }

    #[test]
    fn applying_the_zoom_does_not_change_the_next_fit() {
        for width in [
            900.0, 1100.0, 1536.0, 1600.0, 1920.0, 2400.0, 2880.0, 3000.0,
        ] {
            let zoom = fit_zoom(width);
            let points = width / zoom;
            let next_logical = points * zoom;
            assert!(
                close(fit_zoom(next_logical), zoom),
                "{width}: {zoom} -> {next_logical} -> {}",
                fit_zoom(next_logical)
            );
            assert!(
                close(held_zoom(next_logical, Some(zoom)), zoom),
                "{width}: the held zoom moved on a stable width"
            );
        }
    }

    #[test]
    fn user_zoom_steps_and_resets() {
        assert!(close(apply_zoom_key(1.0, ZoomKey::In), 1.1));
        assert!(close(apply_zoom_key(1.0, ZoomKey::Out), 0.9));
        assert!(close(apply_zoom_key(1.7, ZoomKey::Reset), 1.0));
        assert!(close(
            apply_zoom_key(USER_ZOOM_MIN, ZoomKey::Out),
            USER_ZOOM_MIN
        ));
        assert!(close(
            apply_zoom_key(USER_ZOOM_MAX, ZoomKey::In),
            USER_ZOOM_MAX
        ));
    }

    #[test]
    fn bad_widths_fall_back_to_the_baseline() {
        assert!(close(fit_zoom(f32::NAN), 1.0));
        assert!(close(fit_zoom(f32::INFINITY), FIT_MAX));
        assert!(close(fit_zoom(f32::NEG_INFINITY), FIT_MIN));
        assert!(close(held_zoom(f32::NAN, None), 1.0));
    }
}
