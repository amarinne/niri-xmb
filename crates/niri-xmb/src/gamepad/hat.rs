//! Shared D-pad and hat-axis mapping for both navigation trackers.

use evdev::KeyCode;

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
