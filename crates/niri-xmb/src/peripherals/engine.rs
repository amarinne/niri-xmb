//! Pure, unit-testable event translation engines for the Tartarus Pro and the
//! Logitech B100 foot pedal.
//!
//! Both engines use ref-counted virtual keys and capture the active action at
//! press time so overlapping combos and mid-hold reloads never drop modifiers
//! early or leave stuck keys or stuck push-to-talk mic state.

use super::model::{
    ActionKind, ActionSpec, BTN_MOUSE_MAX, BTN_MOUSE_MIN, EV_KEY, EV_REL, EV_SYN, MicMode,
    PEDAL_SWITCHES, PedalConfig, REL_HWHEEL, REL_HWHEEL_HI_RES, REL_WHEEL, REL_WHEEL_HI_RES,
    SYN_REPORT, Trigger, code_to_name, control_by_name, factory_default, hardware_token_to_trigger,
    parse_binding,
};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicOp {
    ToggleMute,
    SetMute(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputEvent {
    Input { ev_type: u16, code: u16, value: i32 },
    Mic(MicOp),
}

impl OutputEvent {
    pub const fn key(code: u16, value: i32) -> Self {
        Self::Input {
            ev_type: EV_KEY,
            code,
            value,
        }
    }

    pub const fn rel(code: u16, value: i32) -> Self {
        Self::Input {
            ev_type: EV_REL,
            code,
            value,
        }
    }

    pub const fn syn() -> Self {
        Self::Input {
            ev_type: EV_SYN,
            code: SYN_REPORT,
            value: 0,
        }
    }
}

#[derive(Debug, Default)]
struct HoldTracker {
    held_phys: HashMap<u16, ActionSpec>,
    vkey_refs: BTreeMap<u16, u32>,
    ptt_refs: u32,
    ptm_refs: u32,
}

impl HoldTracker {
    fn vkey_down(&mut self, code: u16, out: &mut Vec<OutputEvent>) {
        let count = self.vkey_refs.get(&code).copied().unwrap_or(0);
        if count == 0 {
            out.push(OutputEvent::key(code, 1));
        }
        self.vkey_refs.insert(code, count + 1);
    }

    fn vkey_up(&mut self, code: u16, out: &mut Vec<OutputEvent>) {
        let count = self.vkey_refs.get(&code).copied().unwrap_or(0);
        if count <= 1 {
            self.vkey_refs.remove(&code);
            if count == 1 {
                out.push(OutputEvent::key(code, 0));
            }
        } else {
            self.vkey_refs.insert(code, count - 1);
        }
    }

    fn mic_down(&mut self, mode: MicMode, out: &mut Vec<OutputEvent>) {
        match mode {
            MicMode::ToggleMute => out.push(OutputEvent::Mic(MicOp::ToggleMute)),
            MicMode::PushToTalk => {
                if self.ptt_refs == 0 {
                    out.push(OutputEvent::Mic(MicOp::SetMute(false)));
                }
                self.ptt_refs += 1;
            }
            MicMode::PushToMute => {
                if self.ptm_refs == 0 {
                    out.push(OutputEvent::Mic(MicOp::SetMute(true)));
                }
                self.ptm_refs += 1;
            }
        }
    }

    fn mic_up(&mut self, mode: MicMode, out: &mut Vec<OutputEvent>) {
        match mode {
            MicMode::ToggleMute => {}
            MicMode::PushToTalk => {
                if self.ptt_refs <= 1 {
                    if self.ptt_refs == 1 {
                        out.push(OutputEvent::Mic(MicOp::SetMute(true)));
                    }
                    self.ptt_refs = 0;
                } else {
                    self.ptt_refs -= 1;
                }
            }
            MicMode::PushToMute => {
                if self.ptm_refs <= 1 {
                    if self.ptm_refs == 1 {
                        out.push(OutputEvent::Mic(MicOp::SetMute(false)));
                    }
                    self.ptm_refs = 0;
                } else {
                    self.ptm_refs -= 1;
                }
            }
        }
    }

    fn emit_tap(&self, action: &ActionSpec, out: &mut Vec<OutputEvent>) {
        match action.kind {
            ActionKind::None => {}
            ActionKind::Scroll => {
                out.push(OutputEvent::rel(action.rel_code, action.rel_dir));
                if action.rel_code == REL_WHEEL {
                    out.push(OutputEvent::rel(REL_WHEEL_HI_RES, action.rel_dir * 120));
                } else if action.rel_code == REL_HWHEEL {
                    out.push(OutputEvent::rel(REL_HWHEEL_HI_RES, action.rel_dir * 120));
                }
                out.push(OutputEvent::syn());
            }
            ActionKind::Mic(MicMode::ToggleMute) => {
                out.push(OutputEvent::Mic(MicOp::ToggleMute));
            }
            ActionKind::Mic(MicMode::PushToTalk) => {
                out.push(OutputEvent::Mic(MicOp::SetMute(false)));
                out.push(OutputEvent::Mic(MicOp::SetMute(true)));
            }
            ActionKind::Mic(MicMode::PushToMute) => {
                out.push(OutputEvent::Mic(MicOp::SetMute(true)));
                out.push(OutputEvent::Mic(MicOp::SetMute(false)));
            }
            ActionKind::Key | ActionKind::Mouse | ActionKind::Combo => {
                let mut pressed = Vec::new();
                for &code in &action.codes {
                    if self.vkey_refs.get(&code).copied().unwrap_or(0) == 0 {
                        out.push(OutputEvent::key(code, 1));
                        pressed.push(code);
                    }
                }
                if !pressed.is_empty() {
                    out.push(OutputEvent::syn());
                    for code in pressed.into_iter().rev() {
                        out.push(OutputEvent::key(code, 0));
                    }
                    out.push(OutputEvent::syn());
                }
            }
        }
    }

    fn press_action(&mut self, phys_code: u16, action: ActionSpec, out: &mut Vec<OutputEvent>) {
        self.held_phys.insert(phys_code, action.clone());
        match action.kind {
            ActionKind::None => {}
            ActionKind::Scroll => self.emit_tap(&action, out),
            ActionKind::Mic(mode) => self.mic_down(mode, out),
            ActionKind::Key | ActionKind::Mouse | ActionKind::Combo => {
                let before = out.len();
                for &c in &action.codes {
                    self.vkey_down(c, out);
                }
                if out.len() > before {
                    out.push(OutputEvent::syn());
                }
            }
        }
    }

    fn repeat_action(&self, action: &ActionSpec, out: &mut Vec<OutputEvent>) {
        match action.kind {
            ActionKind::Key if action.codes.len() == 1 => {
                out.push(OutputEvent::key(action.codes[0], 2));
                out.push(OutputEvent::syn());
            }
            ActionKind::Combo => {
                if let Some(&tail) = action.codes.last()
                    && !(BTN_MOUSE_MIN..=BTN_MOUSE_MAX).contains(&tail)
                {
                    out.push(OutputEvent::key(tail, 2));
                    out.push(OutputEvent::syn());
                }
            }
            _ => {}
        }
    }

    fn release_action(&mut self, action: &ActionSpec, out: &mut Vec<OutputEvent>) {
        match action.kind {
            ActionKind::None | ActionKind::Scroll => {}
            ActionKind::Mic(mode) => self.mic_up(mode, out),
            ActionKind::Key | ActionKind::Mouse | ActionKind::Combo => {
                let before = out.len();
                for &c in action.codes.iter().rev() {
                    self.vkey_up(c, out);
                }
                if out.len() > before {
                    out.push(OutputEvent::syn());
                }
            }
        }
    }

    fn release_all(&mut self) -> Vec<OutputEvent> {
        let mut out = Vec::new();
        let codes: Vec<u16> = self.vkey_refs.keys().copied().rev().collect();
        for code in codes {
            out.push(OutputEvent::key(code, 0));
        }
        self.vkey_refs.clear();
        self.held_phys.clear();
        if !out.is_empty() {
            out.push(OutputEvent::syn());
        }
        if self.ptt_refs > 0 {
            self.ptt_refs = 0;
            out.push(OutputEvent::Mic(MicOp::SetMute(true)));
        }
        if self.ptm_refs > 0 {
            self.ptm_refs = 0;
            out.push(OutputEvent::Mic(MicOp::SetMute(false)));
        }
        out
    }
}

/// Event translator for the Razer Tartarus Pro (1532:0244).
#[derive(Debug, Default)]
pub struct RemapEngine {
    pub key_rules: HashMap<u16, ActionSpec>,
    pub rel_rules: HashMap<(u16, i32), ActionSpec>,
    tracker: HoldTracker,
}

impl RemapEngine {
    pub fn from_config(
        scan: &BTreeMap<String, String>,
        overrides: &BTreeMap<String, String>,
    ) -> Self {
        let mut key_rules = HashMap::new();
        let mut rel_rules = HashMap::new();
        for (name, target_str) in overrides {
            if control_by_name(name).is_none() {
                continue;
            }
            let Some(hw_token) = scan
                .get(name)
                .map(String::as_str)
                .or_else(|| factory_default(name))
            else {
                continue;
            };
            let Some(trigger) = hardware_token_to_trigger(hw_token) else {
                continue;
            };
            let Ok(action) = parse_binding(target_str) else {
                continue;
            };
            if action.canonical == hw_token {
                continue;
            }
            match trigger {
                Trigger::Key(code) => {
                    key_rules.insert(code, action);
                }
                Trigger::Rel { code, dir } => {
                    rel_rules.insert((code, dir), action);
                }
            }
        }
        Self {
            key_rules,
            rel_rules,
            tracker: HoldTracker::default(),
        }
    }

    pub fn process_event(&mut self, ev_type: u16, code: u16, value: i32) -> Vec<OutputEvent> {
        let mut out = Vec::new();
        if ev_type == EV_KEY {
            match value {
                1 => {
                    let action = match self.key_rules.get(&code) {
                        Some(rule) => rule.clone(),
                        None => ActionSpec {
                            kind: if (BTN_MOUSE_MIN..=BTN_MOUSE_MAX).contains(&code) {
                                ActionKind::Mouse
                            } else {
                                ActionKind::Key
                            },
                            codes: vec![code],
                            rel_code: 0,
                            rel_dir: 0,
                            canonical: code_to_name(code),
                        },
                    };
                    self.tracker.press_action(code, action, &mut out);
                }
                2 => {
                    let held = self.tracker.held_phys.get(&code).cloned();
                    match held.or_else(|| self.key_rules.get(&code).cloned()) {
                        Some(action) => self.tracker.repeat_action(&action, &mut out),
                        None if !(BTN_MOUSE_MIN..=BTN_MOUSE_MAX).contains(&code) => {
                            out.push(OutputEvent::key(code, 2));
                            out.push(OutputEvent::syn());
                        }
                        None => {}
                    }
                }
                0 => {
                    if let Some(action) = self.tracker.held_phys.remove(&code) {
                        self.tracker.release_action(&action, &mut out);
                    } else if !self.key_rules.contains_key(&code) {
                        out.push(OutputEvent::key(code, 0));
                        out.push(OutputEvent::syn());
                    }
                }
                _ => {}
            }
        } else if ev_type == EV_REL && value != 0 {
            let direction = if value > 0 { 1 } else { -1 };
            if code == REL_WHEEL_HI_RES || code == REL_HWHEEL_HI_RES {
                let base_rel = if code == REL_WHEEL_HI_RES {
                    REL_WHEEL
                } else {
                    REL_HWHEEL
                };
                if self.rel_rules.contains_key(&(base_rel, direction)) {
                    return out;
                }
                out.push(OutputEvent::rel(code, value));
                out.push(OutputEvent::syn());
            } else if code == REL_WHEEL || code == REL_HWHEEL {
                if let Some(action) = self.rel_rules.get(&(code, direction)).cloned() {
                    self.tracker.emit_tap(&action, &mut out);
                } else {
                    out.push(OutputEvent::rel(code, value));
                    out.push(OutputEvent::syn());
                }
            } else {
                out.push(OutputEvent::rel(code, value));
                out.push(OutputEvent::syn());
            }
        }
        out
    }

    pub fn release_all(&mut self) -> Vec<OutputEvent> {
        self.tracker.release_all()
    }
}

/// Event translator for the Logitech B100 (046d:c077) foot pedal.
///
/// Translates only the 3 physical microswitches (`BTN_LEFT`, `BTN_RIGHT`,
/// `BTN_MIDDLE`) and swallows all `EV_REL` optical sensor / wheel noise so a
/// floor-mounted B100 PCB never drifts the desktop cursor.
#[derive(Debug, Default)]
pub struct PedalEngine {
    pub switch_rules: HashMap<u16, ActionSpec>,
    tracker: HoldTracker,
}

impl PedalEngine {
    pub fn from_config(cfg: &PedalConfig) -> Self {
        let mut switch_rules = HashMap::new();
        for sw in &PEDAL_SWITCHES {
            let raw = cfg.effective(sw.id);
            let action = parse_binding(&raw).unwrap_or_else(|_| ActionSpec {
                kind: ActionKind::None,
                codes: Vec::new(),
                rel_code: 0,
                rel_dir: 0,
                canonical: "NONE".to_string(),
            });
            switch_rules.insert(sw.evdev_code, action);
        }
        Self {
            switch_rules,
            tracker: HoldTracker::default(),
        }
    }

    pub fn process_event(&mut self, ev_type: u16, code: u16, value: i32) -> Vec<OutputEvent> {
        let mut out = Vec::new();
        if ev_type != EV_KEY {
            // Swallow all optical sensor / scroll wheel noise from the floor B100.
            return out;
        }
        match value {
            1 => {
                if let Some(action) = self.switch_rules.get(&code).cloned() {
                    self.tracker.press_action(code, action, &mut out);
                }
            }
            2 => {
                if let Some(action) = self
                    .tracker
                    .held_phys
                    .get(&code)
                    .or_else(|| self.switch_rules.get(&code))
                    .cloned()
                {
                    self.tracker.repeat_action(&action, &mut out);
                }
            }
            0 => {
                if let Some(action) = self.tracker.held_phys.remove(&code) {
                    self.tracker.release_action(&action, &mut out);
                }
            }
            _ => {}
        }
        out
    }

    pub fn release_all(&mut self) -> Vec<OutputEvent> {
        self.tracker.release_all()
    }
}
