//! Mod set state. Largest held activator wins; list order breaks ties.
use crate::config::{GamepadModsetInput as Input, XhbActivation};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

pub(super) struct XhbState {
    mode: XhbActivation,
    activators: Vec<Vec<Input>>,
    down: HashSet<Input>,
    clean: HashMap<u16, Duration>,
    window: Duration,
    latch: Option<usize>,
}

impl XhbState {
    pub(super) fn new(mode: XhbActivation, activators: Vec<Vec<Input>>) -> Self {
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
        if self
            .activators
            .iter()
            .any(|buttons| buttons.contains(&Input::Button(code)))
        {
            if self.down.is_empty() {
                self.clean.insert(code, now);
            }
            self.down.insert(Input::Button(code));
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
                    .position(|buttons| buttons.as_slice() == [Input::Button(code)])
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
        if !self.activators.iter().any(|inputs| inputs.contains(&input)) {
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
            .enumerate()
            .filter(|(_, buttons)| {
                !buttons.is_empty() && buttons.iter().all(|code| self.down.contains(code))
            })
            .max_by_key(|(index, buttons)| (buttons.len(), std::cmp::Reverse(*index)))
            .map(|(index, _)| index)
            .or(self.latch)
    }
    /// Only the latch clears. Physical activators stay active until release.
    pub(super) fn note_set_action(&mut self) {
        self.clear_latch();
    }
}
