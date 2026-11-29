//! High-resolution wheel and continuous-axis step accumulation.

use wayland_client::protocol::wl_pointer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollAxis {
    Vertical,
    Horizontal,
}

/// Where wheel input should go.
///
/// `Hovered` carries the surface under the pointer. `Focused` means the
/// pointer is not over any XMB panel, so the UI resolves the panel on the
/// focused output. Keyboard focus is deliberately not part of this choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollTarget {
    Hovered,
    Focused,
}

/// How a frame's axis motion was produced.
///
/// `None` sources are treated as a legacy wheel because compositors that omit
/// `axis_source` predate touchpad-aware clients. Finger and Continuous deltas
/// are arbitrary per-frame values, not ratchet detents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScrollSource {
    Wheel,
    Finger,
    Continuous,
    WheelTilt,
}

impl ScrollSource {
    fn is_continuous(self) -> bool {
        matches!(self, Self::Finger | Self::Continuous)
    }
}

pub(super) fn scroll_source(source: wl_pointer::AxisSource) -> ScrollSource {
    match source {
        wl_pointer::AxisSource::Wheel => ScrollSource::Wheel,
        wl_pointer::AxisSource::Finger => ScrollSource::Finger,
        wl_pointer::AxisSource::Continuous => ScrollSource::Continuous,
        wl_pointer::AxisSource::WheelTilt => ScrollSource::WheelTilt,
        _ => ScrollSource::Wheel,
    }
}

/// One logical axis step after 15 units of continuous (touchpad) motion.
///
/// The Wayland continuous axis unit is arbitrary; 15 matches the value a
/// legacy wheel reports for one notch. A crossed threshold emits at most one
/// step and clears the residue, so one large touchpad frame cannot queue
/// several workspace changes.
pub(crate) const CONTINUOUS_STEP_THRESHOLD: f64 = 15.0;

/// All axis events in one `wl_pointer.frame`, collapsed per axis.
///
/// SCTK exposes `axis_value120`, `axis_discrete`, continuous `axis`, and
/// `axis_stop` as separate `Axis` events. Treating each as a step duplicates
/// physical wheel motion. The frame keeps the flags as well as the sums so a
/// value120 report wins even when its sum is zero.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct AxisFrame {
    value120: i32,
    discrete: i32,
    absolute: f64,
    has_value120: bool,
    has_discrete: bool,
    stop: bool,
}

impl AxisFrame {
    pub(crate) fn add(&mut self, value120: i32, discrete: i32, absolute: f64, stop: bool) {
        if value120 != 0 {
            self.value120 = self.value120.saturating_add(value120);
            self.has_value120 = true;
        }
        if discrete != 0 {
            self.discrete = self.discrete.saturating_add(discrete);
            self.has_discrete = true;
        }
        self.absolute += absolute;
        self.stop |= stop;
    }

    fn has_motion(self) -> bool {
        self.has_value120 || self.has_discrete || self.absolute.abs() > f64::EPSILON
    }

    pub(super) fn is_empty(self) -> bool {
        !self.has_motion() && !self.stop
    }
}

/// Convert high-resolution Wayland wheel data into complete wheel steps.
///
/// A G502X ratchet click can arrive as `30 + 6 * 15` value120 units. Do not
/// act on a partial value, because that makes one physical click move several
/// workspace rows. Free-spin still emits completed 120-unit steps rapidly.
#[derive(Debug, Default)]
pub(crate) struct WheelStepAccumulator {
    value120_remainder: i64,
    continuous_remainder: f64,
}

impl WheelStepAccumulator {
    #[cfg(test)]
    pub(crate) fn value120_remainder(&self) -> i64 {
        self.value120_remainder
    }

    #[cfg(test)]
    pub(crate) fn continuous_remainder(&self) -> f64 {
        self.continuous_remainder
    }

    pub(crate) fn steps(&mut self, frame: AxisFrame, source: Option<ScrollSource>) -> i32 {
        if !frame.has_motion() && !frame.stop {
            return 0;
        }

        let mut steps = 0;
        if frame.has_value120 {
            // The high-resolution value is authoritative for this frame. Do
            // not also read discrete or continuous fallback fields from the
            // same physical packet. Keep the signed remainder so a direction
            // change cannot turn a partial packet into an extra step.
            self.value120_remainder += i64::from(frame.value120);
            steps = (self.value120_remainder / 120) as i32;
            self.value120_remainder %= 120;
            self.continuous_remainder = 0.0;
        } else if frame.has_discrete {
            // Deprecated `axis_discrete` is already measured in whole steps.
            // Preserve its magnitude instead of collapsing every event to one.
            steps = frame.discrete;
            self.continuous_remainder = 0.0;
        } else if frame.absolute.abs() > f64::EPSILON {
            if source.unwrap_or(ScrollSource::Wheel).is_continuous() {
                steps = self.continuous_step(frame.absolute);
            } else {
                // A legacy wheel frame is one notch. Frame grouping keeps a
                // paired continuous event from becoming a second report.
                steps = frame.absolute.signum() as i32;
                self.continuous_remainder = 0.0;
            }
        }

        if frame.stop {
            self.finish_axis_stop();
        }
        steps
    }

    /// Accumulate touchpad/precision motion to at most one step per frame.
    ///
    /// The residue is cleared when a step is emitted, on a direction change,
    /// and on `axis_stop`. That keeps it bounded and prevents a large frame
    /// from becoming a multi-workspace jump.
    fn continuous_step(&mut self, delta: f64) -> i32 {
        if self.continuous_remainder != 0.0 && self.continuous_remainder.signum() != delta.signum()
        {
            self.continuous_remainder = 0.0;
        }
        self.continuous_remainder += delta;
        if self.continuous_remainder.abs() >= CONTINUOUS_STEP_THRESHOLD {
            let step = self.continuous_remainder.signum() as i32;
            self.continuous_remainder = 0.0;
            step
        } else {
            0
        }
    }

    /// `axis_stop` ends a continuous gesture. The high-resolution wheel
    /// remainder is a physical partial detent and deliberately survives:
    /// clearing it here made a click split across frames and a stop never
    /// complete.
    fn finish_axis_stop(&mut self) {
        self.continuous_remainder = 0.0;
    }
}

#[derive(Debug, Default)]
pub(super) struct WheelStepAccumulators {
    vertical: WheelStepAccumulator,
    horizontal: WheelStepAccumulator,
}

impl WheelStepAccumulators {
    pub(super) fn steps(
        &mut self,
        axis: ScrollAxis,
        frame: AxisFrame,
        source: Option<ScrollSource>,
    ) -> i32 {
        let accumulator = match axis {
            ScrollAxis::Vertical => &mut self.vertical,
            ScrollAxis::Horizontal => &mut self.horizontal,
        };
        accumulator.steps(frame, source)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AxisFrame, ScrollAxis, ScrollSource, WheelStepAccumulator, WheelStepAccumulators,
        scroll_source,
    };

    fn frame(value120: i32, discrete: i32, absolute: f64) -> AxisFrame {
        let mut frame = AxisFrame::default();
        frame.add(value120, discrete, absolute, false);
        frame
    }

    fn stop_frame() -> AxisFrame {
        let mut frame = AxisFrame::default();
        frame.add(0, 0, 0.0, true);
        frame
    }

    #[test]
    fn g502x_ratchet_accumulates_30_plus_six_15_packets() {
        let mut wheel = WheelStepAccumulator::default();
        assert_eq!(
            wheel.steps(frame(30, 0, 3.75), Some(ScrollSource::Wheel)),
            0
        );
        for _ in 0..5 {
            assert_eq!(
                wheel.steps(frame(15, 0, 1.88), Some(ScrollSource::Wheel)),
                0
            );
        }
        assert_eq!(
            wheel.steps(frame(15, 0, 1.88), Some(ScrollSource::Wheel)),
            1
        );
    }

    #[test]
    fn high_resolution_wheel_preserves_negative_sequences() {
        let mut wheel = WheelStepAccumulator::default();
        assert_eq!(
            wheel.steps(frame(-30, 0, -3.75), Some(ScrollSource::Wheel)),
            0
        );
        for _ in 0..5 {
            assert_eq!(
                wheel.steps(frame(-15, 0, -1.88), Some(ScrollSource::Wheel)),
                0
            );
        }
        assert_eq!(
            wheel.steps(frame(-15, 0, -1.88), Some(ScrollSource::Wheel)),
            -1
        );
    }

    #[test]
    fn high_resolution_wheel_emits_every_complete_step_in_a_large_burst() {
        let mut wheel = WheelStepAccumulator::default();
        assert_eq!(
            wheel.steps(frame(360, 0, 45.0), Some(ScrollSource::Wheel)),
            3
        );
        assert_eq!(
            wheel.steps(frame(-480, 0, -60.0), Some(ScrollSource::Wheel)),
            -4
        );
    }

    #[test]
    fn high_resolution_wheel_keeps_partial_packets_until_the_next_packet() {
        let mut wheel = WheelStepAccumulator::default();
        assert_eq!(
            wheel.steps(frame(90, 0, 11.25), Some(ScrollSource::Wheel)),
            0
        );
        assert_eq!(
            wheel.steps(frame(29, 0, 3.63), Some(ScrollSource::Wheel)),
            0
        );
        assert_eq!(wheel.steps(frame(1, 0, 0.12), Some(ScrollSource::Wheel)), 1);
        assert_eq!(
            wheel.steps(frame(-90, 0, -11.25), Some(ScrollSource::Wheel)),
            0
        );
        assert_eq!(
            wheel.steps(frame(-31, 0, -3.88), Some(ScrollSource::Wheel)),
            -1
        );
    }

    #[test]
    fn value120_wins_over_discrete_and_absolute_in_one_frame() {
        let mut wheel = WheelStepAccumulator::default();
        // One physical click carries all three fields. It must report one
        // step, not two or three.
        assert_eq!(
            wheel.steps(frame(120, 1, 15.0), Some(ScrollSource::Wheel)),
            1
        );
        assert_eq!(
            wheel.steps(frame(360, 3, 45.0), Some(ScrollSource::Wheel)),
            3
        );
        assert_eq!(
            wheel.steps(frame(30, 1, 3.75), Some(ScrollSource::Wheel)),
            0
        );
        assert_eq!(wheel.steps(frame(90, 0, 0.0), Some(ScrollSource::Wheel)), 1);
    }

    #[test]
    fn separate_axis_events_in_one_frame_do_not_duplicate_a_value120_step() {
        // SCTK delivers discrete, value120, and continuous events separately
        // inside one wl_pointer.frame. Either order must report one step.
        for discrete_first in [false, true] {
            let mut frame = AxisFrame::default();
            if discrete_first {
                frame.add(0, 1, 0.0, false);
                frame.add(120, 0, 0.0, false);
            } else {
                frame.add(120, 0, 0.0, false);
                frame.add(0, 1, 0.0, false);
            }
            frame.add(0, 0, 15.0, false);
            let mut wheel = WheelStepAccumulator::default();
            assert_eq!(wheel.steps(frame, Some(ScrollSource::Wheel)), 1);
        }
    }

    #[test]
    fn discrete_magnitude_is_preserved_for_legacy_fallbacks() {
        let mut wheel = WheelStepAccumulator::default();
        assert_eq!(wheel.steps(frame(0, 2, 0.0), Some(ScrollSource::Wheel)), 2);
        assert_eq!(
            wheel.steps(frame(0, -2, 0.0), Some(ScrollSource::Wheel)),
            -2
        );
        // Continuous wheel data has no step count; a frame is one notch.
        assert_eq!(wheel.steps(frame(0, 0, 8.0), Some(ScrollSource::Wheel)), 1);
        assert_eq!(
            wheel.steps(frame(0, 0, -8.0), Some(ScrollSource::Wheel)),
            -1
        );
        assert_eq!(wheel.steps(frame(0, 0, 100.0), None), 1);
    }

    #[test]
    fn wheel_value120_residue_keeps_its_sign() {
        let mut wheel = WheelStepAccumulator::default();
        assert_eq!(wheel.steps(frame(90, 0, 0.0), Some(ScrollSource::Wheel)), 0);
        assert_eq!(
            wheel.steps(frame(-90, 0, 0.0), Some(ScrollSource::Wheel)),
            0
        );
        assert_eq!(
            wheel.steps(frame(-120, 0, 0.0), Some(ScrollSource::Wheel)),
            -1
        );
        assert_eq!(wheel.steps(frame(30, 0, 0.0), Some(ScrollSource::Wheel)), 0);
        assert_eq!(
            wheel.steps(frame(-30, 0, 0.0), Some(ScrollSource::Wheel)),
            0
        );
        assert_eq!(wheel.steps(frame(90, 0, 0.0), Some(ScrollSource::Wheel)), 0);
        assert_eq!(wheel.steps(frame(30, 0, 0.0), Some(ScrollSource::Wheel)), 1);
    }

    #[test]
    fn axis_stop_preserves_partial_high_resolution_residue() {
        let mut wheel = WheelStepAccumulator::default();
        assert_eq!(wheel.steps(frame(90, 0, 0.0), Some(ScrollSource::Wheel)), 0);
        assert_eq!(wheel.steps(stop_frame(), Some(ScrollSource::Wheel)), 0);
        // The remaining 30 units of this detent still complete the click.
        assert_eq!(wheel.steps(frame(30, 0, 0.0), Some(ScrollSource::Wheel)), 1);
    }

    #[test]
    fn finger_scroll_emits_at_most_one_step_per_frame() {
        let mut wheel = WheelStepAccumulator::default();
        assert_eq!(
            wheel.steps(frame(0, 0, 10.0), Some(ScrollSource::Finger)),
            0
        );
        assert_eq!(
            wheel.steps(frame(0, 0, 10.0), Some(ScrollSource::Finger)),
            1
        );
        // A large frame must not become a multi-workspace jump.
        assert_eq!(
            wheel.steps(frame(0, 0, 100.0), Some(ScrollSource::Finger)),
            1
        );
        assert_eq!(
            wheel.steps(frame(0, 0, -100.0), Some(ScrollSource::Finger)),
            -1
        );
    }

    #[test]
    fn continuous_source_uses_the_same_capped_accumulator() {
        let mut wheel = WheelStepAccumulator::default();
        assert_eq!(
            wheel.steps(frame(0, 0, 10.0), Some(ScrollSource::Continuous)),
            0
        );
        assert_eq!(
            wheel.steps(frame(0, 0, 10.0), Some(ScrollSource::Continuous)),
            1
        );
    }

    #[test]
    fn finger_scroll_resets_on_direction_reversal() {
        let mut wheel = WheelStepAccumulator::default();
        assert_eq!(
            wheel.steps(frame(0, 0, 10.0), Some(ScrollSource::Finger)),
            0
        );
        assert_eq!(
            wheel.steps(frame(0, 0, -20.0), Some(ScrollSource::Finger)),
            -1
        );
        assert_eq!(
            wheel.steps(frame(0, 0, 10.0), Some(ScrollSource::Finger)),
            0
        );
        assert_eq!(
            wheel.steps(frame(0, 0, 10.0), Some(ScrollSource::Finger)),
            1
        );
    }

    #[test]
    fn finger_scroll_resets_on_axis_stop() {
        let mut wheel = WheelStepAccumulator::default();
        assert_eq!(
            wheel.steps(frame(0, 0, 10.0), Some(ScrollSource::Finger)),
            0
        );
        assert_eq!(wheel.steps(stop_frame(), Some(ScrollSource::Finger)), 0);
        assert_eq!(
            wheel.steps(frame(0, 0, 10.0), Some(ScrollSource::Finger)),
            0
        );
    }

    #[test]
    fn wheel_axes_accumulate_independently() {
        let mut wheels = WheelStepAccumulators::default();
        assert_eq!(
            wheels.steps(
                ScrollAxis::Vertical,
                frame(90, 0, 0.0),
                Some(ScrollSource::Wheel)
            ),
            0
        );
        assert_eq!(
            wheels.steps(
                ScrollAxis::Horizontal,
                frame(120, 0, 0.0),
                Some(ScrollSource::Wheel)
            ),
            1
        );
        assert_eq!(
            wheels.steps(
                ScrollAxis::Vertical,
                frame(30, 0, 0.0),
                Some(ScrollSource::Wheel)
            ),
            1
        );
    }

    #[test]
    fn axis_source_classification_separates_continuous_devices() {
        use wayland_client::protocol::wl_pointer::AxisSource;

        assert_eq!(scroll_source(AxisSource::Wheel), ScrollSource::Wheel);
        assert_eq!(scroll_source(AxisSource::Finger), ScrollSource::Finger);
        assert_eq!(
            scroll_source(AxisSource::Continuous),
            ScrollSource::Continuous
        );
        assert_eq!(
            scroll_source(AxisSource::WheelTilt),
            ScrollSource::WheelTilt
        );
        assert!(ScrollSource::Finger.is_continuous());
        assert!(ScrollSource::Continuous.is_continuous());
        assert!(!ScrollSource::Wheel.is_continuous());
        assert!(!ScrollSource::WheelTilt.is_continuous());
    }
}
