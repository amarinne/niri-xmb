//! Hold-only digital shoulder state. Event arrival order breaks timestamp ties.
use crate::config::XhbSet;
use evdev::KeyCode;
use std::time::Duration;

pub(super) const MODIFIERS: [u16; 2] = [KeyCode::BTN_TL.0, KeyCode::BTN_TR.0];

#[derive(Default)]
pub(super) struct XhbState {
    down: [bool; 2],
    double: [bool; 2],
    clean: [bool; 2],
    released: [Option<Duration>; 2],
    first: Option<usize>,
}

impl XhbState {
    pub(super) fn press(&mut self, code: u16, now: Duration, window: Duration) {
        let side = MODIFIERS.iter().position(|modifier| *modifier == code);
        for index in 0..2 {
            if side != Some(index) {
                self.clean[index] = false;
                self.released[index] = None;
            }
        }
        let Some(index) = side else { return };
        self.double[index] = self.released[index]
            .take()
            .is_some_and(|last| now.checked_sub(last).is_some_and(|gap| gap <= window));
        self.clean[index] = !self.down[1 - index];
        self.down[index] = true;
        self.first.get_or_insert(index);
    }

    pub(super) fn release(&mut self, code: u16, now: Duration) {
        let Some(index) = MODIFIERS.iter().position(|modifier| *modifier == code) else {
            return;
        };
        self.released[index] = (self.clean[index] && !self.double[index]).then_some(now);
        self.down[index] = false;
        self.double[index] = false;
        if self.first == Some(index) {
            self.first = self.down[1 - index].then_some(1 - index);
        }
    }

    pub(super) fn active(&self) -> Option<XhbSet> {
        match self.down {
            [true, true] => Some(if self.first == Some(0) {
                XhbSet::LThenR
            } else {
                XhbSet::RThenL
            }),
            [true, false] => Some(if self.double[0] {
                XhbSet::Ll
            } else {
                XhbSet::L
            }),
            [false, true] => Some(if self.double[1] {
                XhbSet::Rr
            } else {
                XhbSet::R
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn immediate_double_order_and_release_fallback() {
        let now = Duration::from_secs(1);
        let window = Duration::from_millis(280);
        for side in 0..2 {
            let mut state = XhbState::default();
            state.press(MODIFIERS[side], now, window);
            assert_eq!(state.active(), Some([XhbSet::L, XhbSet::R][side]));
            state.release(MODIFIERS[side], now);
            assert_eq!(state.active(), None);
            state.press(MODIFIERS[side], now + window, window);
            assert_eq!(state.active(), Some([XhbSet::Ll, XhbSet::Rr][side]));
            state.press(MODIFIERS[1 - side], now + window, window);
            assert_eq!(state.active(), Some([XhbSet::LThenR, XhbSet::RThenL][side]));
            state.release(MODIFIERS[1 - side], now + window);
            assert_eq!(state.active(), Some([XhbSet::Ll, XhbSet::Rr][side]));
            state.release(MODIFIERS[side], now + window);
            assert_eq!(state.active(), None);
        }
    }

    #[test]
    fn action_or_timeout_disarms_double_and_first_release_keeps_remaining_side() {
        let now = Duration::from_secs(1);
        let window = Duration::from_millis(280);
        for intervening in [true, false] {
            let mut state = XhbState::default();
            state.press(MODIFIERS[0], now, window);
            if intervening {
                state.press(KeyCode::BTN_SOUTH.0, now, window);
            }
            state.release(MODIFIERS[0], now);
            state.press(
                MODIFIERS[0],
                now + window + Duration::from_millis(u64::from(!intervening)),
                window,
            );
            assert_eq!(state.active(), Some(XhbSet::L));
            state.press(MODIFIERS[1], now, window);
            state.release(MODIFIERS[0], now);
            assert_eq!(state.active(), Some(XhbSet::R));
        }
    }
}
