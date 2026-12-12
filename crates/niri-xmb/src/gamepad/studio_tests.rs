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
fn studio_never_forces_mode_and_only_game_mode_has_a_verb_target() {
    use super::context::{PadContext, VerbTarget};
    use crate::config::GamepadMode::*;
    let mut context = PadContext::new(Game);
    context.focus(Some((1, "niri-xmb-config-studio".into())), false);
    assert_eq!(context.mode(), Game);
    assert_eq!(context.verb_target(), Some(VerbTarget::Studio(1)));
    context.toggle();
    assert_eq!(context.mode(), Navi);
    assert_eq!(context.verb_target(), None);
    context.toggle();
    context.defaults(true);
    assert_eq!(context.mode(), Navi);
    assert_eq!(context.verb_target(), None);
    context.defaults(false);
    assert_eq!(context.mode(), Game);
    context.focus(context.focus.clone(), true);
    assert_eq!(context.verb_target(), Some(VerbTarget::Popup));
    context.focus(Some((2, "game".into())), false);
    assert_eq!(context.verb_target(), None);

    let mut disabled = PadContext::new(Game).with_studio_navigation(false);
    disabled.focus(Some((1, "niri-xmb-config-studio".into())), false);
    assert_eq!(disabled.mode(), Game);
    assert_eq!(disabled.verb_target(), None);
    disabled.focus(disabled.focus.clone(), true);
    assert_eq!(disabled.verb_target(), Some(VerbTarget::Popup));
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
fn navi_studio_keeps_desktop_open_combo_precedence() {
    use super::context::PadContext;
    use crate::config::{GamepadConfig, GamepadMode, NaviAction};
    use std::time::Duration;
    let config = GamepadConfig {
        open_combo: vec!["BTN_SELECT".into(), "BTN_START".into()],
        ..GamepadConfig::default()
    };
    let mut context = PadContext::new(GamepadMode::Navi);
    context.focus(Some((1, "niri-xmb-config-studio".into())), false);
    let mut mapper = mapper(&config, context);
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_SELECT, 1), Duration::ZERO, true)
            .1
            .is_empty()
    );
    assert_eq!(
        mapper
            .feed(&key(KeyCode::BTN_START, 1), Duration::ZERO, true)
            .1,
        vec![GamepadEvent::Navi(NaviAction::XmbToggle)]
    );
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_SELECT, 0), Duration::ZERO, true)
            .1
            .is_empty()
    );
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_START, 0), Duration::ZERO, true)
            .1
            .is_empty()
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
    mapper.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true);
    mapper.feed(&key(KeyCode::BTN_TL, 1), Duration::ZERO, true);
    context.focus(Some((1, "niri-xmb-config-studio".into())), false);
    context.toggle();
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
            .feed(&key(KeyCode::BTN_TL, 0), Duration::ZERO, true)
            .1
            .is_empty()
    );
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true)
            .1
            .is_empty()
    );
    mapper.feed(&key(KeyCode::BTN_SOUTH, 0), Duration::ZERO, true);
    assert_eq!(
        mapper
            .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true)
            .1,
        vec![GamepadEvent::Studio {
            verb: crate::config::PopupVerb::Confirm,
            window: 1
        }]
    );
    context.focus(context.focus.clone(), true);
    assert!(mapper.sync(context.clone()).is_empty());
    mapper.feed(&key(KeyCode::BTN_SOUTH, 0), Duration::ZERO, true);
    assert_eq!(
        mapper
            .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true)
            .1,
        vec![GamepadEvent::Popup(crate::config::PopupVerb::Confirm)]
    );
    context.focus(context.focus.clone(), false);
    mapper.sync(context.clone());
    context.defaults(true);
    mapper.sync(context.clone());
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true)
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
        mapper
            .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true)
            .1,
        vec![GamepadEvent::Studio {
            verb: crate::config::PopupVerb::Confirm,
            window: 1
        }]
    );
    context.defaults(true);
    mapper.sync(context.clone());
    mapper.feed(&key(KeyCode::BTN_SOUTH, 0), Duration::ZERO, true);
    assert_eq!(
        mapper
            .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true)
            .1,
        vec![GamepadEvent::PointerButton {
            button: KeyCode::BTN_LEFT.0,
            pressed: true
        }]
    );
    context.defaults(false);
    mapper.sync(context);
    mapper.feed(&key(KeyCode::BTN_SOUTH, 0), Duration::ZERO, true);
    assert_eq!(
        mapper
            .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true)
            .1,
        vec![GamepadEvent::Studio {
            verb: crate::config::PopupVerb::Confirm,
            window: 1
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
fn navi_studio_uses_base_and_trigger_modsets() {
    use super::context::PadContext;
    use crate::config::{
        GamepadConfig, GamepadMode, GamepadModsetConfig, NaviAction, NaviNiriAction,
    };
    use evdev::AbsoluteAxisCode;
    use std::time::Duration;
    let mut config = GamepadConfig::default();
    config.navi.modset.push(GamepadModsetConfig {
        name: "Monitors".into(),
        activator: vec!["ABS_Z".into()],
        bindings: [("BTN_DPAD_LEFT".into(), "niri.focus-monitor-prev".into())].into(),
    });
    let mut context = PadContext::new(GamepadMode::Navi);
    context.focus(Some((1, "niri-xmb-config-studio".into())), false);
    let mut mapper = mapper(&config, context);
    assert_eq!(
        mapper
            .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true)
            .1,
        vec![GamepadEvent::PointerButton {
            button: KeyCode::BTN_LEFT.0,
            pressed: true
        }]
    );
    assert_eq!(
        mapper
            .feed(&key(KeyCode::BTN_DPAD_UP, 1), Duration::ZERO, true)
            .1,
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_UP.0,
            pressed: true
        }]
    );
    mapper.feed(&abs(AbsoluteAxisCode::ABS_Z, 255), Duration::ZERO, true);
    assert_eq!(
        mapper
            .feed(&key(KeyCode::BTN_DPAD_LEFT, 1), Duration::ZERO, true)
            .1,
        vec![GamepadEvent::Navi(NaviAction::Niri(
            NaviNiriAction::FocusMonitorPrev
        ))]
    );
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
            assert_eq!(
                mapper(&config, context.clone()).wants_grab(),
                requested == GamepadMode::Game || grab
            );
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
    mapper.feed(&key(KeyCode::BTN_TL, 1), Duration::ZERO, true);
    mapper.feed(&key(KeyCode::BTN_TL, 0), Duration::ZERO, true);
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_DPAD_LEFT, 1), Duration::ZERO, true)
            .1
            .contains(&GamepadEvent::Navi(crate::config::NaviAction::Niri(
                crate::config::NaviNiriAction::FocusWorkspacePrev
            )))
    );
    mapper.feed(&key(KeyCode::BTN_DPAD_LEFT, 0), Duration::ZERO, true);
    context.defaults(true);
    mapper.sync(context.clone());
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_DPAD_LEFT, 1), Duration::ZERO, true)
            .1
            .contains(&GamepadEvent::Keyboard {
                code: KeyCode::KEY_LEFT.0,
                pressed: true
            })
    );
    mapper.feed(&key(KeyCode::BTN_DPAD_LEFT, 0), Duration::ZERO, true);
    context.defaults(false);
    mapper.sync(context.clone());
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_DPAD_LEFT, 1), Duration::ZERO, true)
            .1
            .contains(&GamepadEvent::Keyboard {
                code: KeyCode::KEY_LEFT.0,
                pressed: true
            })
    );
    mapper.feed(&key(KeyCode::BTN_DPAD_LEFT, 0), Duration::ZERO, true);
    mapper.feed(&key(KeyCode::BTN_TL, 1), Duration::ZERO, true);
    mapper.feed(&key(KeyCode::BTN_TL, 0), Duration::ZERO, true);
    context.focus(Some((1, "other-app".into())), false);
    mapper.sync(context);
    assert!(
        mapper
            .feed(&key(KeyCode::BTN_DPAD_LEFT, 1), Duration::ZERO, true)
            .1
            .contains(&GamepadEvent::Keyboard {
                code: KeyCode::KEY_LEFT.0,
                pressed: true
            })
    );
    mapper.feed(&key(KeyCode::BTN_DPAD_LEFT, 0), Duration::ZERO, true);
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
    mapper.feed(&abs(AbsoluteAxisCode::ABS_X, 32767), Duration::ZERO, true);
    // Focus-follows-mouse: the pointer crosses into another window.
    context.focus(Some((1, "kitty".into())), false);
    mapper.sync(context.clone());
    // The held stick is neither blocked nor forgotten.
    let now = std::time::Instant::now();
    mapper.feed(&abs(AbsoluteAxisCode::ABS_X, 32767), Duration::ZERO, true);
    assert!(mapper.tick(now, true).is_empty());
    let events = mapper.tick(now + Duration::from_millis(30), true);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, GamepadEvent::PointerMotion { dx, .. } if *dx > 0.0)),
        "the stick keeps moving the pointer after a focus change: {events:?}"
    );
    // Entering the studio in Navi is also an ordinary focus change.
    context.focus(Some((2, "niri-xmb-config-studio".into())), false);
    mapper.sync(context);
    mapper.feed(&abs(AbsoluteAxisCode::ABS_X, 32767), Duration::ZERO, true);
    assert!(
        mapper
            .tick(now + Duration::from_millis(60), true)
            .iter()
            .any(|event| matches!(event, GamepadEvent::PointerMotion { .. })),
        "a held stick keeps moving on studio focus in Navi"
    );
}

#[test]
fn context_meaning_depends_on_verb_recipient_not_navi_studio_focus() {
    use super::context::PadContext;
    use crate::config::GamepadMode;
    for mode in [GamepadMode::Navi, GamepadMode::Game] {
        let ordinary = PadContext::new(mode);
        let mut studio = ordinary.clone();
        studio.focus(Some((1, "niri-xmb-config-studio".into())), false);
        assert_eq!(ordinary.means_same_as(&studio), mode == GamepadMode::Navi);
        assert_eq!(studio.means_same_as(&ordinary), mode == GamepadMode::Navi);
        let mut second = studio.clone();
        second.focus(Some((2, "niri-xmb-config-studio".into())), false);
        assert_eq!(studio.means_same_as(&second), mode == GamepadMode::Navi);
        studio.focus(studio.focus.clone(), true);
        second.focus(second.focus.clone(), true);
        assert!(studio.means_same_as(&second)); // Popup owns both contexts.
    }
}

#[test]
fn ordinary_focus_change_keeps_held_keys_and_buttons_in_ledger_while_clearing_latches() {
    use super::context::{OutputLedger, PadContext, QueuedEvent};
    use crate::config::{GamepadConfig, GamepadMode, NaviAction, NaviNiriAction, XhbActivation};
    use evdev::AbsoluteAxisCode;
    use std::time::{Duration, Instant};

    let mut config = GamepadConfig::default();
    config.navi.xhb.activation = XhbActivation::Toggle;
    let mut context = PadContext::new(GamepadMode::Navi);
    context.focus(Some((1, "kitty".into())), false);
    let initial_gen = context.generation;
    let mut mapper = mapper(&config, context.clone());
    let mut ledger = OutputLedger::default();
    assert!(ledger.next_release(context.generation).is_none());

    // Hold a Base pointer button (BTN_SOUTH -> BTN_LEFT) and keyboard key (BTN_DPAD_UP -> KEY_UP),
    // then tap BTN_TL to latch Modset 0.
    let press_btn = mapper
        .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true)
        .1;
    let press_key = mapper
        .feed(&key(KeyCode::BTN_DPAD_UP, 1), Duration::ZERO, true)
        .1;
    assert_eq!(
        press_btn,
        vec![GamepadEvent::PointerButton {
            button: KeyCode::BTN_LEFT.0,
            pressed: true,
        }]
    );
    assert_eq!(
        press_key,
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_UP.0,
            pressed: true,
        }]
    );
    mapper.feed(&key(KeyCode::BTN_TL, 1), Duration::ZERO, true);
    mapper.feed(&key(KeyCode::BTN_TL, 0), Duration::ZERO, true);
    for event in press_btn.into_iter().chain(press_key) {
        assert!(
            ledger
                .accept(
                    QueuedEvent {
                        source: "pad-a".into(),
                        generation: context.generation,
                        event,
                    },
                    context.generation,
                )
                .is_some()
        );
    }

    // Push stick before focus crosses a window edge.
    mapper.feed(&abs(AbsoluteAxisCode::ABS_X, 32767), Duration::ZERO, true);
    let now = Instant::now();
    assert!(mapper.tick(now, true).is_empty());
    let pre_motion = mapper.tick(now + Duration::from_millis(20), true);
    assert!(!pre_motion.is_empty());

    // Ordinary focus-follows-mouse change between two windows in Navi mode.
    let prev_rev = context.revision;
    context.focus(Some((2, "firefox".into())), false);
    assert_eq!(
        context.generation, initial_gen,
        "ordinary focus change must not bump output ownership generation"
    );
    assert_ne!(
        context.revision, prev_rev,
        "ordinary focus change must bump revision so readers clear latches"
    );

    // OutputLedger must NOT force-release held keys/buttons or drop queued motion.
    assert!(ledger.next_release(context.generation).is_none());
    for event in pre_motion {
        assert!(
            ledger
                .accept(
                    QueuedEvent {
                        source: "pad-a".into(),
                        generation: initial_gen,
                        event,
                    },
                    context.generation,
                )
                .is_some()
        );
    }

    // Reader sync clears the toggle latch without releasing held outputs.
    assert!(mapper.sync(context.clone()).is_empty());
    assert_ne!(
        mapper
            .feed(&key(KeyCode::BTN_DPAD_LEFT, 1), Duration::ZERO, true)
            .1,
        vec![GamepadEvent::Navi(NaviAction::Niri(
            NaviNiriAction::FocusWorkspacePrev
        ))],
        "toggle-set latch must clear on focus change"
    );
    mapper.feed(&key(KeyCode::BTN_DPAD_LEFT, 0), Duration::ZERO, true);

    // Releasing the still-held button and key emits matching releases accepted by the ledger.
    let rel_btn = mapper
        .feed(&key(KeyCode::BTN_SOUTH, 0), Duration::ZERO, true)
        .1;
    let rel_key = mapper
        .feed(&key(KeyCode::BTN_DPAD_UP, 0), Duration::ZERO, true)
        .1;
    assert_eq!(
        rel_btn,
        vec![GamepadEvent::PointerButton {
            button: KeyCode::BTN_LEFT.0,
            pressed: false,
        }]
    );
    assert_eq!(
        rel_key,
        vec![GamepadEvent::Keyboard {
            code: KeyCode::KEY_UP.0,
            pressed: false,
        }]
    );
    for event in rel_btn.into_iter().chain(rel_key) {
        assert_eq!(
            ledger.accept(
                QueuedEvent {
                    source: "pad-a".into(),
                    generation: context.generation,
                    event,
                },
                context.generation,
            ),
            Some(event)
        );
    }

    // Opening the popup changes verb_target -> bumps generation and drains any new hold.
    let re_press = mapper
        .feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true)
        .1;
    for event in re_press {
        assert!(
            ledger
                .accept(
                    QueuedEvent {
                        source: "pad-a".into(),
                        generation: context.generation,
                        event,
                    },
                    context.generation,
                )
                .is_some()
        );
    }
    context.focus(Some((2, "firefox".into())), true);
    assert_eq!(context.generation, initial_gen + 1);
    assert_eq!(
        ledger.next_release(context.generation),
        Some(GamepadEvent::PointerButton {
            button: KeyCode::BTN_LEFT.0,
            pressed: false,
        })
    );
}

#[test]
fn mapper_sync_clears_toggle_and_mixed_latches_holds_and_deferred_taps_across_transitions() {
    use super::context::PadContext;
    use crate::config::{GamepadConfig, GamepadMode, XhbActivation};
    use std::time::Duration;

    let at = Duration::from_millis;
    for mode in [XhbActivation::Toggle, XhbActivation::Mixed] {
        let mut config = GamepadConfig::default();
        config.navi.xhb.activation = mode;
        config.navi.modset[0]
            .bindings
            .insert("BTN_SOUTH".into(), "key.a".into());
        let mut context = PadContext::new(GamepadMode::Navi);
        context.focus(Some((1, "kitty".into())), false);
        let mut mapper = mapper(&config, context.clone());

        // 1. Mode switch (Navi -> Game -> Navi) clears latch, releases active holds, and drops deferred taps.
        mapper.feed(&key(KeyCode::BTN_TL, 1), at(1000), true);
        mapper.feed(&key(KeyCode::BTN_TL, 0), at(1010), true);
        assert_eq!(
            mapper.feed(&key(KeyCode::BTN_SOUTH, 1), at(1020), true).1,
            vec![GamepadEvent::Keyboard {
                code: KeyCode::KEY_A.0,
                pressed: true,
            }]
        );
        assert!(
            mapper
                .feed(&key(KeyCode::BTN_START, 1), at(1025), true)
                .1
                .is_empty()
        );
        context.toggle();
        assert_eq!(
            mapper.sync(context.clone()),
            vec![GamepadEvent::Keyboard {
                code: KeyCode::KEY_A.0,
                pressed: false,
            }]
        );
        assert!(
            mapper
                .feed(&key(KeyCode::BTN_START, 0), at(1030), true)
                .1
                .is_empty()
        );
        assert!(
            mapper
                .feed(&key(KeyCode::BTN_SOUTH, 0), at(1035), true)
                .1
                .is_empty()
        );
        context.toggle();
        assert!(mapper.sync(context.clone()).is_empty());
        assert_eq!(
            mapper.feed(&key(KeyCode::BTN_SOUTH, 1), at(1040), true).1,
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_LEFT.0,
                pressed: true,
            }],
            "{mode:?}: mode switch must clear latch"
        );
        mapper.feed(&key(KeyCode::BTN_SOUTH, 0), at(1045), true);

        // 2. Ordinary focus transition clears both Toggle and Mixed latches while keeping held outputs.
        mapper.feed(&key(KeyCode::BTN_TL, 1), at(2000), true);
        mapper.feed(&key(KeyCode::BTN_TL, 0), at(2010), true);
        assert_eq!(
            mapper.feed(&key(KeyCode::BTN_WEST, 1), at(2020), true).1,
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_MIDDLE.0,
                pressed: true,
            }]
        );
        context.focus(Some((2, "firefox".into())), false);
        assert!(mapper.sync(context.clone()).is_empty());
        assert_eq!(
            mapper.feed(&key(KeyCode::BTN_SOUTH, 1), at(2030), true).1,
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_LEFT.0,
                pressed: true,
            }],
            "{mode:?}: focus transition must clear latch"
        );
        mapper.feed(&key(KeyCode::BTN_SOUTH, 0), at(2035), true);
        assert_eq!(
            mapper.feed(&key(KeyCode::BTN_WEST, 0), at(2040), true).1,
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_MIDDLE.0,
                pressed: false,
            }]
        );

        // 3. Recovery transition clears latch, releases active holds, and drops deferred taps.
        mapper.feed(&key(KeyCode::BTN_TL, 1), at(3000), true);
        mapper.feed(&key(KeyCode::BTN_TL, 0), at(3010), true);
        assert_eq!(
            mapper.feed(&key(KeyCode::BTN_SOUTH, 1), at(3020), true).1,
            vec![GamepadEvent::Keyboard {
                code: KeyCode::KEY_A.0,
                pressed: true,
            }]
        );
        assert!(
            mapper
                .feed(&key(KeyCode::BTN_START, 1), at(3025), true)
                .1
                .is_empty()
        );
        context.defaults(true);
        assert_eq!(
            mapper.sync(context.clone()),
            vec![GamepadEvent::Keyboard {
                code: KeyCode::KEY_A.0,
                pressed: false,
            }]
        );
        assert!(
            mapper
                .feed(&key(KeyCode::BTN_START, 0), at(3030), true)
                .1
                .is_empty()
        );
        assert!(
            mapper
                .feed(&key(KeyCode::BTN_SOUTH, 0), at(3035), true)
                .1
                .is_empty()
        );
        context.defaults(false);
        assert!(mapper.sync(context.clone()).is_empty());

        // 4. Disconnect cleanup (reader_loop exit) clears latch, releases active holds, and drops deferred taps.
        mapper.feed(&key(KeyCode::BTN_TL, 1), at(4000), true);
        mapper.feed(&key(KeyCode::BTN_TL, 0), at(4010), true);
        assert_eq!(
            mapper.feed(&key(KeyCode::BTN_SOUTH, 1), at(4020), true).1,
            vec![GamepadEvent::Keyboard {
                code: KeyCode::KEY_A.0,
                pressed: true,
            }]
        );
        assert!(
            mapper
                .feed(&key(KeyCode::BTN_START, 1), at(4025), true)
                .1
                .is_empty()
        );
        assert_eq!(
            mapper.tracker.reset(),
            vec![GamepadEvent::Keyboard {
                code: KeyCode::KEY_A.0,
                pressed: false,
            }]
        );
        assert!(
            mapper
                .feed(&key(KeyCode::BTN_START, 0), at(4030), true)
                .1
                .is_empty()
        );
        mapper.feed(&key(KeyCode::BTN_SOUTH, 0), at(4035), true);
        assert_eq!(
            mapper.feed(&key(KeyCode::BTN_SOUTH, 1), at(4040), true).1,
            vec![GamepadEvent::PointerButton {
                button: KeyCode::BTN_LEFT.0,
                pressed: true,
            }],
            "{mode:?}: disconnect reset must clear latch"
        );
    }
}
