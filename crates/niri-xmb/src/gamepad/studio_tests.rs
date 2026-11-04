use super::GamepadEvent;
use super::test_support::*;
use evdev::KeyCode;

#[test]
fn context_reset_releases_pointer_and_keyboard() {
    let mut tracker = navi_tracker();
    tracker.update(&key(KeyCode::BTN_SOUTH, 1));
    tracker.update(&key(KeyCode::BTN_DPAD_UP, 1));
    let released = tracker.reset();
    assert!(released.contains(&GamepadEvent::PointerButton {
        button: KeyCode::BTN_LEFT.0,
        pressed: false
    }));
    assert!(released.contains(&GamepadEvent::Keyboard {
        code: KeyCode::KEY_UP.0,
        pressed: false
    }));
}

#[test]
fn studio_buttons_override_sets_without_latching_and_inherit_other_buttons() {
    let mut tracker = navi_tracker();
    tracker.set_studio(true);
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_TL, 1)),
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_PAGEUP.0,
            pressed: true
        }]
    );
    assert!(tracker.learning_state().active.is_none());
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_ENTER.0,
            pressed: true
        }]
    );
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_SELECT, 1)),
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_ESC.0,
            pressed: true
        }]
    );
}

#[test]
fn focus_restores_requested_game_and_default_controls_force_navi() {
    use super::context::PadContext;
    use crate::config::GamepadMode::*;
    let mut context = PadContext::new(Game);
    context.focus(Some((1, "niri-xmb-config-studio".into())), false);
    assert_eq!(context.mode(), Navi);
    context.toggle();
    context.toggle();
    context.focus(Some((2, "game".into())), false);
    assert_eq!(context.mode(), Game);
    context.defaults(true);
    assert_eq!(context.mode(), Navi);
    context.defaults(false);
    assert_eq!(context.mode(), Game);
}

#[test]
fn old_press_is_dropped_and_two_pads_release_only_their_own_holds() {
    use super::context::{OutputLedger, QueuedEvent};
    let mut ledger = OutputLedger::default();
    let event = |source: &str, generation, pressed| QueuedEvent {
        source: source.into(),
        generation,
        event: GamepadEvent::Keyboard {
            code: KeyCode::KEY_ENTER.0,
            pressed,
        },
    };
    assert!(ledger.accept(event("a", 0, true), 1).is_none());
    assert!(ledger.accept(event("a", 1, true), 1).is_some());
    assert!(ledger.accept(event("b", 1, true), 1).is_none());
    assert!(ledger.accept(event("a", 1, false), 2).is_none());
    assert!(ledger.accept(event("b", 1, false), 2).is_some());
    assert!(ledger.accept(event("a", 0, false), 2).is_none());
}

#[test]
fn rescue_requires_ten_seconds_and_full_release_before_repeat() {
    use super::context::RescueHold;
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let mut rescue = RescueHold::default();
    rescue.feed(&key(KeyCode::BTN_THUMBL, 1), now);
    rescue.feed(&key(KeyCode::BTN_THUMBR, 1), now);
    assert_eq!(rescue.progress(now + Duration::from_secs(2)), None);
    assert_eq!(rescue.progress(now + Duration::from_secs(3)), Some(3));
    assert!(!rescue.activate(now + Duration::from_secs(9)));
    assert!(rescue.activate(now + Duration::from_secs(10)));
    assert!(!rescue.activate(now + Duration::from_secs(20)));
    rescue.feed(&key(KeyCode::BTN_THUMBL, 0), now);
    rescue.feed(&key(KeyCode::BTN_THUMBL, 1), now);
    assert!(!rescue.activate(now + Duration::from_secs(30)));
    rescue.feed(&key(KeyCode::BTN_THUMBL, 0), now);
    rescue.feed(&key(KeyCode::BTN_THUMBR, 0), now);
    rescue.feed(&key(KeyCode::BTN_THUMBL, 1), now);
    rescue.feed(&key(KeyCode::BTN_THUMBR, 1), now);
    assert!(rescue.activate(now + Duration::from_secs(10)));
}

#[test]
fn held_inputs_wait_for_release_and_analog_neutral_after_focus_or_bypass() {
    use super::context::InputGate;
    use evdev::AbsoluteAxisCode;
    use std::collections::HashMap;
    let mut gate = InputGate::default();
    let ranges = HashMap::new();
    gate.feed(&key(KeyCode::BTN_SOUTH, 1), &ranges);
    gate.feed(&abs(AbsoluteAxisCode::ABS_X, 32767), &ranges);
    gate.transition();
    assert!(!gate.feed(&key(KeyCode::BTN_SOUTH, 1), &ranges));
    assert!(!gate.feed(&abs(AbsoluteAxisCode::ABS_X, 32767), &ranges));
    assert!(!gate.feed(&key(KeyCode::BTN_SOUTH, 0), &ranges));
    assert!(!gate.feed(&abs(AbsoluteAxisCode::ABS_X, 0), &ranges));
    assert!(gate.feed(&key(KeyCode::BTN_SOUTH, 1), &ranges));
    assert!(gate.feed(&abs(AbsoluteAxisCode::ABS_X, 32767), &ranges));
}

fn mapper(
    config: &crate::config::GamepadConfig,
    context: super::context::PadContext,
) -> super::reader::PadMapper {
    super::reader::PadMapper::new(config, context, std::collections::HashMap::new())
}

#[test]
fn studio_plain_button_does_not_complete_desktop_open_combo() {
    use super::context::PadContext;
    use crate::config::{GamepadConfig, GamepadMode};
    use std::time::Duration;
    let config = GamepadConfig {
        open_combo: vec!["BTN_SELECT".into(), "BTN_START".into()],
        ..GamepadConfig::default()
    };
    let mut context = PadContext::new(GamepadMode::Navi);
    context.focus(Some((1, "niri-xmb-config-studio".into())), false);
    let mut mapper = mapper(&config, context);
    mapper.feed(&key(KeyCode::BTN_SELECT, 1), Duration::ZERO);
    let (_, events) = mapper.feed(&key(KeyCode::BTN_START, 1), Duration::ZERO);
    assert_eq!(
        events,
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_F10.0,
            pressed: true
        }]
    );
}

#[test]
fn mapper_focus_popup_bypass_and_disconnect_cancel_deferred_input() {
    use super::context::PadContext;
    use crate::config::{GamepadConfig, GamepadMode};
    use std::time::Duration;
    let config = GamepadConfig::default();
    let mut context = PadContext::new(GamepadMode::Navi);
    let mut mapper = mapper(&config, context.clone());
    mapper.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO);
    mapper.feed(&key(KeyCode::BTN_TL, 1), Duration::ZERO);
    context.focus(Some((1, "niri-xmb-config-studio".into())), false);
    assert!(
        mapper
            .sync(context.clone())
            .contains(&GamepadEvent::PointerButton {
                button: KeyCode::BTN_LEFT.0,
                pressed: false
            })
    );
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_TL, 0), Duration::ZERO)
            .1
            .is_empty()
    );
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO)
            .1
            .is_empty()
    );
    mapper.feed(&key(KeyCode::BTN_SOUTH, 0), Duration::ZERO);
    assert_eq!(
        mapper.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO).1,
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_ENTER.0,
            pressed: true
        }]
    );
    context.focus(context.focus.clone(), true);
    assert_eq!(
        mapper.sync(context.clone()),
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_ENTER.0,
            pressed: false
        }]
    );
    mapper.feed(&key(KeyCode::BTN_SOUTH, 0), Duration::ZERO);
    assert_eq!(
        mapper.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO).1,
        vec![GamepadEvent::Popup(crate::config::PopupVerb::Confirm)]
    );
    context.focus(context.focus.clone(), false);
    mapper.sync(context.clone());
    context.defaults(true);
    mapper.sync(context.clone());
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO)
            .1
            .is_empty()
    );
    context.defaults(false);
    mapper.sync(context);
    assert!(mapper.tracker.reset().is_empty()); // disconnect cleanup has no deferred tap
}

#[test]
fn bypass_uses_default_bindings_and_tuning_then_restores_custom_controls() {
    use super::context::PadContext;
    use crate::config::{GamepadConfig, GamepadMode};
    use std::time::Duration;
    let mut config = GamepadConfig::default();
    config
        .navi
        .bindings
        .insert("BTN_SOUTH".into(), "key.f8".into());
    config
        .navi
        .studio
        .bindings
        .insert("BTN_SOUTH".into(), "key.f7".into());
    config.navi.pointer.speed = 1.0;
    config.mode.toggle.clear();
    let original = config.clone();
    let recovery = config.default_controls();
    assert_eq!(recovery.navi.pointer, GamepadConfig::default().navi.pointer);
    assert_eq!(recovery.mode.toggle, GamepadConfig::default().mode.toggle);
    assert_eq!(config, original);
    let mut context = PadContext::new(GamepadMode::Game);
    context.focus(Some((1, "niri-xmb-config-studio".into())), false);
    let mut mapper = mapper(&config, context.clone());
    assert_eq!(
        mapper.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO).1,
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_F7.0,
            pressed: true
        }]
    );
    context.defaults(true);
    mapper.sync(context.clone());
    mapper.feed(&key(KeyCode::BTN_SOUTH, 0), Duration::ZERO);
    assert_eq!(
        mapper.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO).1,
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_ENTER.0,
            pressed: true
        }]
    );
    context.defaults(false);
    mapper.sync(context);
    mapper.feed(&key(KeyCode::BTN_SOUTH, 0), Duration::ZERO);
    assert_eq!(
        mapper.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO).1,
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_F7.0,
            pressed: true
        }]
    );
}

#[test]
fn failed_grab_retries_every_250ms_for_five_seconds() {
    use super::context::GrabRetry;
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let mut retry = GrabRetry::default();
    retry.reset(now);
    assert!(retry.due(now));
    retry.attempted(now, false);
    assert!(!retry.due(now + Duration::from_millis(249)));
    assert!(retry.due(now + Duration::from_millis(250)));
    retry.attempted(now + Duration::from_millis(250), false);
    assert!(retry.due(now + Duration::from_secs(5)));
    assert!(!retry.due(now + Duration::from_millis(5001)));
    retry.reset(now);
    retry.attempted(now, true);
    assert!(!retry.due(now + Duration::from_secs(1)));
}

#[test]
fn empty_studio_table_inherits_base_and_trigger_hold_still_works() {
    use crate::config::GamepadConfig;
    use evdev::AbsoluteAxisCode;
    let mut config = GamepadConfig::default();
    config.navi.studio.bindings.clear();
    let mut tracker = navi_tracker_from(config);
    tracker.set_studio(true);
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_SOUTH, 1)),
        vec![GamepadEvent::PointerButton {
            button: KeyCode::BTN_LEFT.0,
            pressed: true
        }]
    );
    let mut tracker = navi_tracker();
    tracker.set_studio(true);
    tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
    tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
    // Studio D-pad wins even over the both-trigger monitor modset.
    assert_eq!(
        tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1)),
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_LEFT.0,
            pressed: true
        }]
    );
    // Removing a studio role lets that button inherit the both-trigger modset.
    let mut config = GamepadConfig::default();
    config.navi.studio.bindings.remove("BTN_DPAD_LEFT");
    let mut tracker = navi_tracker_from(config);
    tracker.set_studio(true);
    tracker.update(&abs(AbsoluteAxisCode::ABS_Z, 255));
    tracker.update(&abs(AbsoluteAxisCode::ABS_RZ, 255));
    assert!(matches!(
        tracker.update(&key(KeyCode::BTN_DPAD_LEFT, 1)).as_slice(),
        [GamepadEvent::Navi(crate::config::NaviAction::Niri(
            crate::config::NaviNiriAction::FocusMonitorPrev
        ))]
    ));
}

#[test]
fn rescue_is_checked_in_game_and_navi_and_can_be_disabled() {
    use super::context::PadContext;
    use crate::config::{GamepadConfig, GamepadMode};
    use std::time::{Duration, Instant};
    let now = Instant::now();
    for mode in [GamepadMode::Game, GamepadMode::Navi] {
        for enabled in [true, false] {
            let config = GamepadConfig {
                rescue_combo: enabled,
                ..GamepadConfig::default()
            };
            let mut mapper = mapper(&config, PadContext::new(mode));
            mapper.rescue_feed(&key(KeyCode::BTN_THUMBL, 1), now);
            mapper.rescue_feed(&key(KeyCode::BTN_THUMBR, 1), now);
            assert_eq!(
                mapper.rescue_progress(now + Duration::from_secs(3)),
                enabled.then_some(3)
            );
            assert_eq!(
                mapper.rescue_activate(now + Duration::from_secs(10)),
                enabled
            );
            assert!(!mapper.rescue_activate(now + Duration::from_secs(20)));
        }
    }
}

#[test]
fn compatibility_matrix_modes_grab_policy_hotplug_and_return_to_game() {
    use super::context::PadContext;
    use crate::config::{GamepadConfig, GamepadMode};
    for requested in [GamepadMode::Game, GamepadMode::Navi] {
        for grab in [true, false] {
            let mut config = GamepadConfig::default();
            config.mode.default = requested;
            config.mode.grab_in_navi = grab;
            let mut context = PadContext::new(config.mode.default);
            assert_eq!(
                mapper(&config, context.clone()).wants_grab(),
                requested == GamepadMode::Navi && grab
            );
            context.focus(Some((1, "niri-xmb-config-studio".into())), false);
            // Startup/hotplug evaluates existing focus without requiring a new focus event.
            assert_eq!(mapper(&config, context.clone()).wants_grab(), grab);
            context.focus(Some((2, "steam_app_123".into())), false);
            assert_eq!(context.mode(), requested);
            assert_eq!(
                mapper(&config, context).wants_grab(),
                requested == GamepadMode::Navi && grab
            );
        }
    }
}

#[test]
fn bypass_and_focus_transitions_clear_toggle_set_latches() {
    use super::context::PadContext;
    use crate::config::{GamepadConfig, GamepadMode, XhbActivation};
    use std::time::Duration;
    let mut config = GamepadConfig::default();
    config.navi.xhb.activation = XhbActivation::Toggle;
    let mut context = PadContext::new(GamepadMode::Navi);
    let mut mapper = mapper(&config, context.clone());
    mapper.feed(&key(KeyCode::BTN_TL, 1), Duration::ZERO);
    mapper.feed(&key(KeyCode::BTN_TL, 0), Duration::ZERO);
    assert!(mapper.tracker.learning_state().active.is_some());
    context.defaults(true);
    mapper.sync(context.clone());
    assert!(mapper.tracker.learning_state().active.is_none());
    context.defaults(false);
    mapper.sync(context.clone());
    assert!(mapper.tracker.learning_state().active.is_none());
    mapper.feed(&key(KeyCode::BTN_TL, 1), Duration::ZERO);
    mapper.feed(&key(KeyCode::BTN_TL, 0), Duration::ZERO);
    context.focus(Some((1, "other-app".into())), false);
    mapper.sync(context);
    assert!(mapper.tracker.learning_state().active.is_none());
}

#[test]
fn context_change_releases_old_pad_before_another_pad_can_repress_the_same_key() {
    use super::context::{OutputLedger, QueuedEvent};
    let event = |source: &str, generation, pressed| QueuedEvent {
        source: source.into(),
        generation,
        event: GamepadEvent::Keyboard {
            code: KeyCode::KEY_ENTER.0,
            pressed,
        },
    };
    let mut ledger = OutputLedger::default();
    assert!(ledger.next_release(0).is_none());
    assert!(ledger.accept(event("a", 0, true), 0).is_some());
    assert_eq!(
        ledger.next_release(1),
        Some(GamepadEvent::Keyboard {
            code: KeyCode::KEY_ENTER.0,
            pressed: false
        })
    );
    assert!(ledger.next_release(1).is_none());
    assert!(ledger.accept(event("b", 1, true), 1).is_some());
    assert!(ledger.accept(event("a", 0, false), 1).is_none());
    assert!(ledger.accept(event("b", 1, false), 1).is_some());
}

#[test]
fn focus_moving_between_ordinary_windows_keeps_a_held_stick_moving() {
    use super::context::PadContext;
    use crate::config::{GamepadConfig, GamepadMode};
    use evdev::AbsoluteAxisCode;
    use std::time::Duration;
    let config = GamepadConfig::default();
    let mut context = PadContext::new(GamepadMode::Navi);
    let mut mapper = mapper(&config, context.clone());
    mapper.feed(&abs(AbsoluteAxisCode::ABS_X, 32767), Duration::ZERO);
    // Focus-follows-mouse: the pointer crosses into another window.
    context.focus(Some((1, "kitty".into())), false);
    mapper.sync(context.clone());
    // The held stick is neither blocked nor forgotten.
    mapper.feed(&abs(AbsoluteAxisCode::ABS_X, 32767), Duration::ZERO);
    std::thread::sleep(Duration::from_millis(30));
    let events = mapper.tick();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, GamepadEvent::PointerMotion { dx, .. } if *dx > 0.0)),
        "the stick keeps moving the pointer after a focus change: {events:?}"
    );
    // Entering the studio is a real context switch and still blocks it.
    context.focus(Some((2, "niri-xmb-config-studio".into())), false);
    mapper.sync(context);
    mapper.feed(&abs(AbsoluteAxisCode::ABS_X, 32767), Duration::ZERO);
    std::thread::sleep(Duration::from_millis(30));
    assert!(
        !mapper
            .tick()
            .iter()
            .any(|event| matches!(event, GamepadEvent::PointerMotion { .. })),
        "a held stick waits for neutral after a real context switch"
    );
}
