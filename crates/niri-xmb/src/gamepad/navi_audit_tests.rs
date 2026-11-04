use super::*;
use crate::gamepad::test_support::{abs, key, navi_tracker_from};
use evdev::KeyCode;

fn tick(tracker: &mut NaviTracker) -> Vec<GamepadEvent> {
    tracker.last_tick = Instant::now() - Duration::from_millis(60);
    tracker.tick()
}

#[test]
fn reader_starts_for_scroll_only_and_enabled_modset_only() {
    let mut config = GamepadConfig::default();
    config.navi.pointer.enabled = false;
    config.navi.pointer.scroll_enabled = false;
    config.navi.bindings.clear();
    for set in &mut config.navi.modset {
        set.bindings.clear();
    }
    config.navi.studio.bindings.clear();
    assert!(!NaviRuntime::from_config(&config).unwrap().has_input());
    config.navi.pointer.scroll_enabled = true;
    assert!(NaviRuntime::from_config(&config).unwrap().has_input());
    config.navi.pointer.scroll_enabled = false;
    config.navi.modset[0]
        .bindings
        .insert("BTN_SOUTH".into(), "key.a".into());
    assert!(NaviRuntime::from_config(&config).unwrap().has_input());
    config.navi.xhb.enabled = false;
    assert!(!NaviRuntime::from_config(&config).unwrap().has_input());
}

#[test]
fn scroll_still_runs_with_pointer_disabled_including_trigger_boost() {
    let mut config = GamepadConfig::default();
    config.navi.pointer.enabled = false;
    config.navi.pointer.scroll_accel.smoothing_ms = 0.0;
    let mut tracker = navi_tracker_from(config);
    tracker.update(&abs(AbsoluteAxisCode::ABS_X, 24000));
    tracker.update(&abs(AbsoluteAxisCode::ABS_RY, 24000));
    let scroll = |events: Vec<GamepadEvent>| match events.as_slice() {
        [GamepadEvent::PointerScroll { steps, .. }] => *steps,
        other => panic!("expected scroll only, got {other:?}"),
    };
    let base = scroll(tick(&mut tracker));
    assert!(base > 0.0);
    tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
    assert!(scroll(tick(&mut tracker)) > base);
}

#[test]
fn disabled_scroll_suppresses_stick_button_and_deferred_taps() {
    let mut config = GamepadConfig::default();
    config.navi.pointer.scroll_enabled = false;
    config
        .navi
        .bindings
        .insert("BTN_SOUTH".into(), "pointer.scroll-down".into());
    config
        .navi
        .bindings
        .insert("BTN_START".into(), "pointer.scroll-right".into());
    let mut tracker = navi_tracker_from(config);
    tracker.update(&abs(AbsoluteAxisCode::ABS_RY, 24000));
    assert!(tracker.update(&key(KeyCode::BTN_SOUTH, 1)).is_empty());
    assert!(tracker.update(&key(KeyCode::BTN_SOUTH, 0)).is_empty());
    assert!(tracker.update(&key(KeyCode::BTN_START, 1)).is_empty());
    assert!(tracker.update(&key(KeyCode::BTN_START, 0)).is_empty());
    assert!(tick(&mut tracker).is_empty());
}

#[test]
fn inverted_digital_scroll_tap_and_hold_have_the_same_direction() {
    let mut config = GamepadConfig::default();
    config.navi.pointer.scroll_source = PointerSource::Dpad;
    config.navi.pointer.scroll_invert_x = true;
    config.navi.pointer.scroll_invert_y = true;
    config
        .navi
        .bindings
        .insert("BTN_DPAD_DOWN".into(), "pointer.scroll-down".into());
    config
        .navi
        .bindings
        .insert("BTN_DPAD_RIGHT".into(), "pointer.scroll-right".into());
    let mut tracker = navi_tracker_from(config);
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_DPAD_DOWN, 1)),
        vec![GamepadEvent::PointerScroll {
            steps: -1.0,
            horizontal: 0.0
        }]
    );
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_DPAD_RIGHT, 1)),
        vec![GamepadEvent::PointerScroll {
            steps: 0.0,
            horizontal: -1.0
        }]
    );
    assert!(
        matches!(tick(&mut tracker).as_slice(), [GamepadEvent::PointerScroll { steps, horizontal }] if *steps < 0.0 && *horizontal < 0.0)
    );
}
