//! Digital shoulder set state. Event arrival order breaks timestamp ties.
use crate::config::{XhbActivation, XhbSet};
use evdev::KeyCode;
use std::time::Duration;

pub(super) const MODIFIERS: [u16; 2] = [KeyCode::BTN_TL.0, KeyCode::BTN_TR.0];

#[derive(Default)]
pub(super) struct XhbState {
    mode: XhbActivation,
    down: [bool; 2],
    double: [bool; 2],
    /// A double set returned to its single set for the rest of this hold.
    returned: [bool; 2],
    clean: [bool; 2],
    released: [Option<Duration>; 2],
    pressed_at: [Option<Duration>; 2],
    window: Duration,
    first: Option<usize>,
    latch: Option<usize>,
}

impl XhbState {
    pub(super) fn new(mode: XhbActivation) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    pub(super) fn clear_latch(&mut self) {
        self.latch = None;
    }

    pub(super) fn press(&mut self, code: u16, now: Duration, window: Duration) {
        let side = MODIFIERS.iter().position(|modifier| *modifier == code);
        for index in 0..2 {
            if side != Some(index) {
                self.clean[index] = false;
                self.released[index] = None;
            }
        }
        let Some(index) = side else { return };
        self.window = window;
        self.double[index] = if self.mode == XhbActivation::Hold {
            self.released[index]
                .take()
                .is_some_and(|last| now.checked_sub(last).is_some_and(|gap| gap <= window))
        } else {
            self.released[index] = None;
            false
        };
        self.clean[index] = !self.down[1 - index];
        self.down[index] = true;
        self.pressed_at[index] = Some(now);
        self.first.get_or_insert(index);
    }

    pub(super) fn release(&mut self, code: u16, now: Duration) {
        let Some(index) = MODIFIERS.iter().position(|modifier| *modifier == code) else {
            return;
        };
        match self.mode {
            XhbActivation::Hold => {
                self.released[index] = (self.clean[index] && !self.double[index]).then_some(now);
            }
            XhbActivation::Toggle => {
                if self.clean[index] {
                    self.toggle_latch(index);
                }
            }
            XhbActivation::Mixed => {
                let quick = self.pressed_at[index].is_some_and(|start| {
                    now.checked_sub(start)
                        .is_some_and(|held| held <= self.window)
                });
                if self.clean[index] && quick {
                    self.toggle_latch(index);
                }
            }
        }
        self.pressed_at[index] = None;
        self.down[index] = false;
        self.double[index] = false;
        self.returned[index] = false;
        if self.first == Some(index) {
            self.first = self.down[1 - index].then_some(1 - index);
        }
    }

    fn toggle_latch(&mut self, index: usize) {
        self.latch = if self.latch == Some(index) {
            None
        } else {
            Some(index)
        };
    }

    /// Like a click: the latched side stays selected between presses.
    pub(super) fn active(&self) -> Option<XhbSet> {
        match self.down {
            [true, true] => Some(if self.mode == XhbActivation::Toggle {
                [XhbSet::L, XhbSet::R][self.first.unwrap_or(0)]
            } else if self.first == Some(1) {
                XhbSet::RThenL
            } else {
                XhbSet::LThenR
            }),
            [true, false] => Some(if self.double[0] && !self.returned[0] {
                XhbSet::Ll
            } else {
                XhbSet::L
            }),
            [false, true] => Some(if self.double[1] && !self.returned[1] {
                XhbSet::Rr
            } else {
                XhbSet::R
            }),
            _ => self.latch.map(|side| [XhbSet::L, XhbSet::R][side]),
        }
    }

    /// `return_after_action`: an action resolved from the active set's own map
    /// returns LL/RR to L/R for the rest of the hold, or clears a latch.
    pub(super) fn note_set_action(&mut self) {
        if self.mode == XhbActivation::Hold {
            match self.active() {
                Some(XhbSet::Ll) => self.returned[0] = true,
                Some(XhbSet::Rr) => self.returned[1] = true,
                _ => {}
            }
        } else {
            self.latch = None;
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

    const WINDOW: Duration = Duration::from_millis(280);

    fn press(state: &mut XhbState, side: usize, at_ms: u64) {
        state.press(MODIFIERS[side], Duration::from_millis(at_ms), WINDOW);
    }

    fn release(state: &mut XhbState, side: usize, at_ms: u64) {
        state.release(MODIFIERS[side], Duration::from_millis(at_ms));
    }

    fn tap(state: &mut XhbState, side: usize, at_ms: u64) {
        press(state, side, at_ms);
        release(state, side, at_ms + 10);
    }

    #[test]
    fn toggle_latches_switches_and_unlatches() {
        let mut state = XhbState::new(XhbActivation::Toggle);
        press(&mut state, 0, 1000);
        assert_eq!(state.active(), Some(XhbSet::L));
        release(&mut state, 0, 1010);
        assert_eq!(state.active(), Some(XhbSet::L));

        tap(&mut state, 0, 1020);
        assert_eq!(state.active(), None);
        tap(&mut state, 1, 1040);
        assert_eq!(state.active(), Some(XhbSet::R));
        tap(&mut state, 0, 1060);
        assert_eq!(state.active(), Some(XhbSet::L));
        // A physically held side wins over the other side's latch.
        press(&mut state, 1, 1080);
        assert_eq!(state.active(), Some(XhbSet::R));
        release(&mut state, 1, 1090);
        assert_eq!(state.active(), Some(XhbSet::R));
    }

    #[test]
    fn toggle_chord_press_does_not_latch() {
        for chord in [KeyCode::BTN_SOUTH.0, MODIFIERS[1]] {
            let mut state = XhbState::new(XhbActivation::Toggle);
            press(&mut state, 0, 1000);
            state.press(chord, Duration::from_millis(1005), WINDOW);
            release(&mut state, 0, 1010);
            if chord == MODIFIERS[1] {
                release(&mut state, 1, 1015);
            } else {
                state.release(chord, Duration::from_millis(1015));
            }
            assert_eq!(state.active(), None);
        }
    }

    #[test]
    fn toggle_has_no_double_or_ordered_sets() {
        let mut state = XhbState::new(XhbActivation::Toggle);
        tap(&mut state, 0, 1000);
        press(&mut state, 0, 1010);
        assert_eq!(state.active(), Some(XhbSet::L), "no LL in toggle");
        press(&mut state, 1, 1015);
        assert_eq!(state.active(), Some(XhbSet::L), "no ordered pair in toggle");
        release(&mut state, 1, 1020);
        release(&mut state, 0, 1025);
        assert_eq!(state.active(), Some(XhbSet::L));
    }

    #[test]
    fn mixed_short_tap_latches_long_and_chord_do_not() {
        let mut state = XhbState::new(XhbActivation::Mixed);
        press(&mut state, 0, 1000);
        assert_eq!(state.active(), Some(XhbSet::L));
        release(&mut state, 0, 1000 + 281);
        assert_eq!(state.active(), None, "long press does not latch");

        tap(&mut state, 0, 1100);
        assert_eq!(state.active(), Some(XhbSet::L));
        // A long press clears nothing.
        press(&mut state, 0, 1110);
        release(&mut state, 0, 1400);
        assert_eq!(state.active(), Some(XhbSet::L));
        // A chord-used short press clears nothing.
        press(&mut state, 0, 1500);
        state.press(KeyCode::BTN_SOUTH.0, Duration::from_millis(1510), WINDOW);
        release(&mut state, 0, 1520);
        state.release(KeyCode::BTN_SOUTH.0, Duration::from_millis(1530));
        assert_eq!(state.active(), Some(XhbSet::L));
        // A clean short tap of the same side unlatches; the other side switches.
        tap(&mut state, 0, 1600);
        assert_eq!(state.active(), None);
        tap(&mut state, 1, 1700);
        assert_eq!(state.active(), Some(XhbSet::R));
        tap(&mut state, 0, 1800);
        assert_eq!(state.active(), Some(XhbSet::L));
    }

    #[test]
    fn mixed_has_no_double_set_and_keeps_ordered_pairs() {
        let mut state = XhbState::new(XhbActivation::Mixed);
        tap(&mut state, 0, 1000);
        press(&mut state, 0, 1010);
        assert_eq!(state.active(), Some(XhbSet::L), "no LL in mixed");
        release(&mut state, 0, 1020);
        assert_eq!(state.active(), None);

        press(&mut state, 0, 1100);
        press(&mut state, 1, 1110);
        assert_eq!(state.active(), Some(XhbSet::LThenR));
        release(&mut state, 0, 1120);
        assert_eq!(state.active(), Some(XhbSet::R));
        release(&mut state, 1, 1130);
        assert_eq!(state.active(), None);

        press(&mut state, 1, 1200);
        press(&mut state, 0, 1210);
        assert_eq!(state.active(), Some(XhbSet::RThenL));
    }

    #[test]
    fn return_after_action_falls_back_in_hold_and_clears_latches() {
        let mut hold = XhbState::default();
        tap(&mut hold, 0, 1000);
        press(&mut hold, 0, 1010);
        assert_eq!(hold.active(), Some(XhbSet::Ll));
        hold.note_set_action();
        assert_eq!(hold.active(), Some(XhbSet::L));
        release(&mut hold, 0, 1020);
        assert_eq!(hold.active(), None);
        // The returned double hold must not arm another double.
        press(&mut hold, 0, 1030);
        assert_eq!(hold.active(), Some(XhbSet::L));

        for mode in [XhbActivation::Toggle, XhbActivation::Mixed] {
            let mut state = XhbState::new(mode);
            tap(&mut state, 0, 1000);
            assert_eq!(state.active(), Some(XhbSet::L));
            state.note_set_action();
            assert_eq!(state.active(), None);
        }
    }
}
