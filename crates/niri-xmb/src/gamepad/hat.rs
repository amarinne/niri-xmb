//! Shared D-pad and hat state machine for both navigation trackers.

use evdev::{AbsoluteAxisCode, KeyCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HatAxis {
    X,
    Y,
}

const DPAD_UP: usize = 0;
const DPAD_DOWN: usize = 1;
const DPAD_LEFT: usize = 2;
const DPAD_RIGHT: usize = 3;
const DPAD_UP_CODE: u16 = KeyCode::BTN_DPAD_UP.0;
const DPAD_DOWN_CODE: u16 = KeyCode::BTN_DPAD_DOWN.0;
const DPAD_LEFT_CODE: u16 = KeyCode::BTN_DPAD_LEFT.0;
const DPAD_RIGHT_CODE: u16 = KeyCode::BTN_DPAD_RIGHT.0;

pub(super) fn dpad_index(code: u16) -> Option<usize> {
    match code {
        DPAD_UP_CODE => Some(DPAD_UP),
        DPAD_DOWN_CODE => Some(DPAD_DOWN),
        DPAD_LEFT_CODE => Some(DPAD_LEFT),
        DPAD_RIGHT_CODE => Some(DPAD_RIGHT),
        _ => None,
    }
}

pub(super) fn dpad_code(index: usize) -> u16 {
    match index {
        DPAD_UP => DPAD_UP_CODE,
        DPAD_DOWN => DPAD_DOWN_CODE,
        DPAD_LEFT => DPAD_LEFT_CODE,
        DPAD_RIGHT => DPAD_RIGHT_CODE,
        _ => unreachable!("gamepad D-pad index"),
    }
}

pub(super) fn hat_direction(axis: HatAxis, value: i32) -> Option<usize> {
    match (axis, value.signum()) {
        (HatAxis::X, -1) => Some(DPAD_LEFT),
        (HatAxis::X, 1) => Some(DPAD_RIGHT),
        (HatAxis::Y, -1) => Some(DPAD_UP),
        (HatAxis::Y, 1) => Some(DPAD_DOWN),
        _ => None,
    }
}

/// The hat axis an absolute event code belongs to, if any.
pub(super) fn hat_axis(code: u16) -> Option<HatAxis> {
    if code == AbsoluteAxisCode::ABS_HAT0X.0 {
        Some(HatAxis::X)
    } else if code == AbsoluteAxisCode::ABS_HAT0Y.0 {
        Some(HatAxis::Y)
    } else {
        None
    }
}

/// Observable differences between the two D-pad consumers.
///
/// Both share the ownership rules below; these flags keep the differences
/// explicit instead of flattening them into one behavior.
#[derive(Debug, Clone, Copy)]
pub(super) struct HatPolicy {
    /// Report a release when the source that owns a direction lets go.
    /// Navi maps presses and releases to pointer keys; game-mode bindings are
    /// press-only.
    pub(super) emit_release: bool,
    /// Let a direction without an action own itself while it is held.
    /// Navi treats every D-pad direction as a hold (modsets, move bindings);
    /// game mode only tracks directions it can dispatch.
    pub(super) claim_unbound: bool,
    /// Re-emit a press on repeated `value == 1` key reports while the key is
    /// already held and no hat owns the direction. Game mode re-dispatches;
    /// navi only reacts to the first press.
    pub(super) repeat_key_press: bool,
}

/// Game mode: press-only actions, bound directions only, key repeats repeat.
pub(super) const XMB: HatPolicy = HatPolicy {
    emit_release: false,
    claim_unbound: false,
    repeat_key_press: true,
};

/// Navi mode: press and release every direction, first press only.
pub(super) const NAVI: HatPolicy = HatPolicy {
    emit_release: true,
    claim_unbound: true,
    repeat_key_press: false,
};

/// One D-pad direction change produced by [`HatMachine`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct HatDelta {
    /// Direction that stopped being held; apply before `press`.
    pub(super) release: Option<usize>,
    /// Direction that started being held.
    pub(super) press: Option<usize>,
}

/// Shared D-pad state: hat axes plus hat and key ownership per direction.
///
/// A direction can be owned by the hat axis or by the `BTN_DPAD_*` key. The
/// two sources suppress each other so a device that reports both does not
/// double dispatch, and diagonals are tracked per axis so two directions can
/// be held at once.
#[derive(Debug, Clone)]
pub(super) struct HatMachine {
    policy: HatPolicy,
    hat_x: i32,
    hat_y: i32,
    /// The hat axis currently owns this direction.
    hat_active: [bool; 4],
    /// The `BTN_DPAD_*` key currently owns this direction.
    key_down: [bool; 4],
}

impl HatMachine {
    pub(super) fn new(policy: HatPolicy) -> Self {
        Self {
            policy,
            hat_x: 0,
            hat_y: 0,
            hat_active: [false; 4],
            key_down: [false; 4],
        }
    }

    /// Forget every held direction, as after a mode change.
    pub(super) fn reset(&mut self) {
        self.hat_x = 0;
        self.hat_y = 0;
        self.hat_active = [false; 4];
        self.key_down = [false; 4];
    }

    /// Feed a D-pad key event.
    ///
    /// `bound` says whether the direction has an action in the current mode;
    /// it only matters when the policy does not claim unbound directions.
    pub(super) fn key(&mut self, code: u16, value: i32, bound: bool) -> HatDelta {
        let Some(index) = dpad_index(code) else {
            return HatDelta::default();
        };
        let mut delta = HatDelta::default();
        match value {
            1 => {
                let claimed = bound || self.policy.claim_unbound;
                let first = !self.key_down[index];
                self.key_down[index] = claimed;
                if claimed && !self.hat_active[index] && (first || self.policy.repeat_key_press) {
                    delta.press = Some(index);
                }
            }
            0 => {
                let held = std::mem::replace(&mut self.key_down[index], false);
                if held && self.policy.emit_release && !self.hat_active[index] {
                    delta.release = Some(index);
                }
            }
            _ => {}
        }
        delta
    }

    /// Feed a hat axis event.
    ///
    /// `bound` says whether the newly entered direction has an action in the
    /// current mode; it only matters when the policy does not claim unbound
    /// directions.
    pub(super) fn axis(&mut self, axis: HatAxis, value: i32, bound: bool) -> HatDelta {
        let old = match axis {
            HatAxis::X => self.hat_x,
            HatAxis::Y => self.hat_y,
        };
        let new = value.signum();
        if new == old {
            return HatDelta::default();
        }
        let mut delta = HatDelta::default();
        if let Some(index) = hat_direction(axis, old)
            && self.hat_active[index]
        {
            self.hat_active[index] = false;
            if self.policy.emit_release && !self.key_down[index] {
                delta.release = Some(index);
            }
        }
        match axis {
            HatAxis::X => self.hat_x = new,
            HatAxis::Y => self.hat_y = new,
        }
        let Some(index) = hat_direction(axis, new) else {
            return delta;
        };
        let claimed = bound || self.policy.claim_unbound;
        self.hat_active[index] = claimed;
        if claimed && !self.key_down[index] {
            delta.press = Some(index);
        }
        delta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: usize = DPAD_UP;
    const DOWN: usize = DPAD_DOWN;
    const LEFT: usize = DPAD_LEFT;
    const RIGHT: usize = DPAD_RIGHT;

    fn xmb() -> HatMachine {
        HatMachine::new(XMB)
    }

    fn navi() -> HatMachine {
        HatMachine::new(NAVI)
    }

    fn press(index: usize) -> HatDelta {
        HatDelta {
            release: None,
            press: Some(index),
        }
    }

    fn release(index: usize) -> HatDelta {
        HatDelta {
            release: Some(index),
            press: None,
        }
    }

    #[test]
    fn xmb_hat_presses_bound_directions_once_and_ignores_neutral() {
        let mut hat = xmb();
        assert_eq!(hat.axis(HatAxis::X, -1, true), press(LEFT));
        assert_eq!(hat.axis(HatAxis::X, -1, true), HatDelta::default());
        assert_eq!(hat.axis(HatAxis::X, 0, true), HatDelta::default());
        assert_eq!(hat.axis(HatAxis::X, -1, true), press(LEFT));
        assert_eq!(hat.axis(HatAxis::X, 1, true), press(RIGHT));
        assert_eq!(hat.axis(HatAxis::Y, -1, true), press(UP));
        assert_eq!(hat.axis(HatAxis::Y, 1, true), press(DOWN));
    }

    #[test]
    fn xmb_unbound_hat_never_claims_and_key_repeats_redispatch() {
        let mut hat = xmb();
        assert_eq!(hat.axis(HatAxis::Y, -1, false), HatDelta::default());
        // The unbound hat direction does not suppress the unbound key either.
        assert_eq!(
            hat.key(KeyCode::BTN_DPAD_UP.0, 1, false),
            HatDelta::default()
        );
        assert_eq!(
            hat.key(KeyCode::BTN_DPAD_UP.0, 0, false),
            HatDelta::default()
        );

        // A bound key re-dispatches on every value==1 report, unlike navi.
        assert_eq!(hat.key(KeyCode::BTN_DPAD_UP.0, 1, true), press(UP));
        assert_eq!(hat.key(KeyCode::BTN_DPAD_UP.0, 1, true), press(UP));
        assert_eq!(
            hat.key(KeyCode::BTN_DPAD_UP.0, 2, true),
            HatDelta::default()
        );
        assert_eq!(
            hat.key(KeyCode::BTN_DPAD_UP.0, 0, true),
            HatDelta::default()
        );
    }

    #[test]
    fn xmb_key_and_hat_suppress_each_other_and_never_release() {
        // Key first: the hat must not double dispatch while the key owns it.
        let mut key_first = xmb();
        assert_eq!(key_first.key(KeyCode::BTN_DPAD_UP.0, 1, true), press(UP));
        assert_eq!(key_first.axis(HatAxis::Y, -1, true), HatDelta::default());
        assert_eq!(
            key_first.key(KeyCode::BTN_DPAD_UP.0, 0, true),
            HatDelta::default()
        );
        assert_eq!(key_first.axis(HatAxis::Y, 0, true), HatDelta::default());

        // Hat first: the key press is suppressed until the hat lets go.
        let mut hat_first = xmb();
        assert_eq!(hat_first.axis(HatAxis::Y, -1, true), press(UP));
        assert_eq!(
            hat_first.key(KeyCode::BTN_DPAD_UP.0, 1, true),
            HatDelta::default()
        );
        assert_eq!(
            hat_first.key(KeyCode::BTN_DPAD_UP.0, 0, true),
            HatDelta::default()
        );
        assert_eq!(hat_first.axis(HatAxis::Y, 0, true), HatDelta::default());
    }

    #[test]
    fn xmb_diagonal_holds_both_axes() {
        let mut hat = xmb();
        assert_eq!(hat.axis(HatAxis::X, -1, true), press(LEFT));
        assert_eq!(hat.axis(HatAxis::Y, -1, true), press(UP));
        assert_eq!(hat.axis(HatAxis::X, 0, true), HatDelta::default());
        assert_eq!(hat.axis(HatAxis::Y, 0, true), HatDelta::default());
    }

    #[test]
    fn navi_reports_press_and_release_and_first_press_wins() {
        let mut hat = navi();
        assert_eq!(hat.key(KeyCode::BTN_DPAD_RIGHT.0, 1, false), press(RIGHT));
        assert_eq!(
            hat.key(KeyCode::BTN_DPAD_RIGHT.0, 1, false),
            HatDelta::default(),
            "repeat press reports must not repeat the event"
        );
        assert_eq!(hat.key(KeyCode::BTN_DPAD_RIGHT.0, 0, false), release(RIGHT));
        assert_eq!(
            hat.key(KeyCode::BTN_DPAD_RIGHT.0, 0, false),
            HatDelta::default()
        );
    }

    #[test]
    fn navi_hat_claims_unbound_directions_and_releases_before_press() {
        let mut hat = navi();
        // Unbound directions still own themselves, so a later key is muted.
        assert_eq!(hat.axis(HatAxis::X, -1, false), press(LEFT));
        assert_eq!(
            hat.key(KeyCode::BTN_DPAD_LEFT.0, 1, false),
            HatDelta::default()
        );
        assert_eq!(
            hat.key(KeyCode::BTN_DPAD_LEFT.0, 0, false),
            HatDelta::default()
        );
        // A direct reversal releases the old direction before pressing the
        // new one.
        assert_eq!(
            hat.axis(HatAxis::X, 1, true),
            HatDelta {
                release: Some(LEFT),
                press: Some(RIGHT),
            }
        );
        assert_eq!(hat.axis(HatAxis::X, 0, true), release(RIGHT));
    }

    #[test]
    fn navi_ownership_handoff_emits_one_release_per_direction() {
        // Hat owns the direction; a key press is muted, and releasing the hat
        // leaves the release to the still-held key.
        let mut hat = navi();
        assert_eq!(hat.axis(HatAxis::Y, 1, true), press(DOWN));
        assert_eq!(
            hat.key(KeyCode::BTN_DPAD_DOWN.0, 1, true),
            HatDelta::default()
        );
        assert_eq!(hat.axis(HatAxis::Y, 0, true), HatDelta::default());
        assert_eq!(hat.key(KeyCode::BTN_DPAD_DOWN.0, 0, true), release(DOWN));

        // Key owns the direction; the hat press and release are muted.
        let mut hat = navi();
        assert_eq!(hat.key(KeyCode::BTN_DPAD_DOWN.0, 1, true), press(DOWN));
        assert_eq!(hat.axis(HatAxis::Y, 1, true), HatDelta::default());
        assert_eq!(hat.axis(HatAxis::Y, 0, true), HatDelta::default());
        assert_eq!(hat.key(KeyCode::BTN_DPAD_DOWN.0, 0, true), release(DOWN));
    }

    #[test]
    fn navi_diagonal_and_reset_clear_held_directions() {
        let mut hat = navi();
        assert_eq!(hat.axis(HatAxis::X, 1, true), press(RIGHT));
        assert_eq!(hat.axis(HatAxis::Y, -1, true), press(UP));
        hat.reset();
        // Fresh presses after a reset are reported again, and a neutral axis
        // report no longer matches the stale value.
        assert_eq!(hat.axis(HatAxis::X, 0, true), HatDelta::default());
        assert_eq!(hat.axis(HatAxis::X, 1, true), press(RIGHT));
    }
}
