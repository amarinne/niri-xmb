//! Mod set state. First held activator in config list order wins.
use crate::config::{GamepadModsetInput as Input, XhbActivation};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

pub(super) struct XhbState {
    mode: XhbActivation,
    activators: Vec<Input>,
    down: HashSet<Input>,
    clean: HashMap<u16, Duration>,
    window: Duration,
    latch: Option<usize>,
}

impl XhbState {
    pub(super) fn new(mode: XhbActivation, activators: Vec<Input>) -> Self {
        Self {
            mode,
            activators,
            down: HashSet::new(),
            clean: HashMap::new(),
            window: Duration::ZERO,
            latch: None,
        }
    }
    pub(super) fn clear_latch(&mut self) {
        self.latch = None;
    }
    pub(super) fn press(&mut self, code: u16, now: Duration, window: Duration) {
        self.clean.clear();
        self.window = window;
        let input = Input::Button(code);
        if self.activators.contains(&input) {
            if self.down.is_empty() {
                self.clean.insert(code, now);
            }
            self.down.insert(input);
        }
    }
    pub(super) fn release(&mut self, code: u16, now: Duration) {
        if let Some(start) = self.clean.remove(&code) {
            let latchable = self.mode == XhbActivation::Toggle
                || (self.mode == XhbActivation::Mixed
                    && now
                        .checked_sub(start)
                        .is_some_and(|held| held <= self.window));
            if latchable
                && let Some(index) = self
                    .activators
                    .iter()
                    .position(|input| *input == Input::Button(code))
            {
                self.latch = if self.latch == Some(index) {
                    None
                } else {
                    Some(index)
                };
            }
        }
        self.down.remove(&Input::Button(code));
    }
    pub(super) fn axis(&mut self, code: u16, held: bool) {
        let input = Input::Axis(code);
        if !self.activators.contains(&input) {
            return;
        }
        if held {
            if self.down.insert(input) {
                self.clean.clear();
            }
        } else {
            self.down.remove(&input);
        }
    }
    pub(super) fn active(&self) -> Option<usize> {
        self.activators
            .iter()
            .position(|input| self.down.contains(input))
            .or(self.latch)
    }
    /// Only the latch clears. Physical activators stay active until release.
    pub(super) fn note_set_action(&mut self) {
        self.clear_latch();
    }
}
