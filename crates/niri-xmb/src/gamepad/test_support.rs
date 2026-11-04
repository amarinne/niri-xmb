//! Shared fixtures for the gamepad module tests.

use super::navi::{NaviRuntime, NaviTracker};
use super::presets::binding_map_for;
use super::xmb::HatTracker;
use crate::config::{GamepadConfig, PopupVerb, SpeedSocd};
use evdev::{AbsoluteAxisCode, EventType, InputEvent, KeyCode};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) fn explicit_bindings() -> HashMap<u16, PopupVerb> {
    HashMap::from([(0x130, PopupVerb::Confirm), (0x221, PopupVerb::Down)])
}

pub(super) fn default_popup_map() -> HashMap<u16, PopupVerb> {
    binding_map_for(&GamepadConfig::default()).unwrap()
}

pub(super) fn key(code: KeyCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::KEY.0, code.0, value)
}

pub(super) fn hat(axis: AbsoluteAxisCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::ABSOLUTE.0, axis.0, value)
}

pub(super) fn combo_tracker(codes: &[KeyCode]) -> HatTracker {
    HatTracker::new(
        codes.iter().map(|code| code.0).collect(),
        std::collections::HashSet::new(),
    )
}

pub(super) fn combo_tracker_with_toggle(combo: &[KeyCode], toggle: &[KeyCode]) -> HatTracker {
    HatTracker::new(
        combo.iter().map(|code| code.0).collect(),
        toggle.iter().map(|code| code.0).collect(),
    )
}

pub(super) fn navi_tracker() -> NaviTracker {
    navi_tracker_from(GamepadConfig::default())
}

pub(super) fn navi_tracker_from(config: GamepadConfig) -> NaviTracker {
    NaviTracker::new(
        Arc::new(NaviRuntime::from_config(&config).unwrap()),
        HashMap::new(),
    )
}

pub(super) fn navi_tracker_with_socd(speed_socd: SpeedSocd) -> NaviTracker {
    let mut config = GamepadConfig::default();
    config.navi.pointer.speed_socd = speed_socd;
    NaviTracker::new(
        Arc::new(NaviRuntime::from_config(&config).unwrap()),
        HashMap::new(),
    )
}

pub(super) fn navi_tracker_with_button_motion() -> NaviTracker {
    let mut config = GamepadConfig::default();
    config
        .navi
        .bindings
        .insert("BTN_DPAD_UP".into(), "pointer.move-up".into());
    NaviTracker::new(
        Arc::new(NaviRuntime::from_config(&config).unwrap()),
        HashMap::new(),
    )
}

pub(super) fn abs(axis: AbsoluteAxisCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::ABSOLUTE.0, axis.0, value)
}
