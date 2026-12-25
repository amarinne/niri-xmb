//! Event-boundary fixtures: physical events enter the same mapper as evdev readers.
use super::{GamepadEvent, context::PadContext, reader::PadMapper, test_support::*};
use crate::config::{GamepadConfig, GamepadMode, GamepadModsetConfig, PopupVerb};
use evdev::{AbsoluteAxisCode, EventType, InputEvent, KeyCode};
use std::{collections::HashMap, time::Duration};

fn mapper(config: &GamepadConfig, studio: bool, popup: bool, mode: GamepadMode) -> PadMapper {
    let mut context = PadContext::new(mode).with_studio_navigation(config.studio_navigation);
    context.focus(studio.then(|| (1, "niri-xmb-config-studio".into())), popup);
    PadMapper::new(config, context, HashMap::new())
}

fn feed(mapper: &mut PadMapper, event: InputEvent) -> Vec<GamepadEvent> {
    let (toggle, events) = mapper.feed(&event, Duration::from_secs(1), true);
    assert!(!toggle);
    events
}

fn keyboard(code: KeyCode, pressed: bool) -> Vec<GamepadEvent> {
    vec![GamepadEvent::Keyboard {
        code: code.0,
        pressed,
    }]
}

#[test]
fn event_boundary_navi_studio_uses_first_held_modset_then_base() {
    let mut config = GamepadConfig::default();
    config
        .navi
        .bindings
        .insert("BTN_SOUTH".into(), "key.a".into());
    config.navi.modset[0]
        .bindings
        .insert("BTN_SOUTH".into(), "key.b".into());
    config.navi.modset.insert(
        0,
        GamepadModsetConfig {
            name: "Custom".into(),
            activator: vec!["BTN_THUMBL".into()],
            bindings: [("BTN_SOUTH".into(), "key.c".into())].into(),
        },
    );
    for (studio, set, hold, expected) in [
        (false, false, false, KeyCode::KEY_A),
        (true, false, false, KeyCode::KEY_A),
        (false, false, true, KeyCode::KEY_C),
        (false, true, true, KeyCode::KEY_C),
        (false, true, false, KeyCode::KEY_B),
        (true, true, true, KeyCode::KEY_C),
    ] {
        let mut mapper = mapper(&config, studio, false, GamepadMode::Navi);
        if set {
            feed(&mut mapper, key(KeyCode::BTN_TL, 1));
        }
        if hold {
            feed(&mut mapper, key(KeyCode::BTN_THUMBL, 1));
        }
        assert_eq!(
            feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
            keyboard(expected, true)
        );
    }
}

#[test]
fn event_boundary_popup_is_exclusive_even_with_studio_focus() {
    for studio in [false, true] {
        let mut mapper = mapper(&GamepadConfig::default(), studio, true, GamepadMode::Navi);
        assert_eq!(
            feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
            vec![GamepadEvent::Popup(PopupVerb::Confirm)]
        );
        assert!(feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0)).is_empty());
        assert!(feed(&mut mapper, key(KeyCode::BTN_START, 1)).is_empty());
        assert!(feed(&mut mapper, key(KeyCode::BTN_START, 0)).is_empty());
    }
}

#[test]
fn event_boundary_popup_directional_reports_redispatch_but_hat_does_not() {
    let mut mapper = mapper(&GamepadConfig::default(), false, true, GamepadMode::Navi);
    for _ in 0..3 {
        assert_eq!(
            feed(&mut mapper, key(KeyCode::BTN_DPAD_UP, 1)),
            vec![GamepadEvent::Popup(PopupVerb::Up)]
        );
    }
    assert!(feed(&mut mapper, key(KeyCode::BTN_DPAD_UP, 2)).is_empty());
    assert!(feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0Y, -1)).is_empty());
    feed(&mut mapper, key(KeyCode::BTN_DPAD_UP, 0));
    feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0Y, 0));
    assert_eq!(
        feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0Y, -1)),
        vec![GamepadEvent::Popup(PopupVerb::Up)]
    );
    assert!(feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0Y, -1)).is_empty());
}

#[test]
fn event_boundary_game_mode_routes_only_popup_and_grabs_without_changing_mode() {
    for grab in [false, true] {
        let mut config = GamepadConfig::default();
        config.mode.grab_in_navi = grab;
        let mut context = PadContext::new(GamepadMode::Game);
        let mut mapper = PadMapper::new(&config, context.clone(), HashMap::new());
        assert!(!mapper.wants_grab());
        assert!(feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)).is_empty());
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
        context.focus(None, true);
        mapper.sync(context.clone());
        assert!(mapper.wants_grab());
        assert_eq!(context.requested, GamepadMode::Game);
        assert_eq!(context.mode(), GamepadMode::Game);
        assert_eq!(
            feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
            vec![GamepadEvent::Popup(PopupVerb::Confirm)]
        );
        assert_eq!(
            feed(&mut mapper, key(KeyCode::BTN_DPAD_UP, 1)),
            vec![GamepadEvent::Popup(PopupVerb::Up)]
        );
        context.focus(None, false);
        mapper.sync(context.clone());
        assert!(!mapper.wants_grab());
        assert_eq!(context.mode(), GamepadMode::Game);
        assert!(feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)).is_empty());
    }
}

#[test]
fn event_boundary_context_and_disconnect_release_then_require_neutral() {
    let config = GamepadConfig::default();
    let mut context = PadContext::new(GamepadMode::Navi);
    let mut mapper = PadMapper::new(&config, context.clone(), HashMap::new());
    assert!(!feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)).is_empty());
    feed(&mut mapper, abs(AbsoluteAxisCode::ABS_X, 32767));
    context.focus(None, true);
    assert_eq!(
        mapper.sync(context.clone()),
        vec![GamepadEvent::PointerButton {
            button: KeyCode::BTN_LEFT.0,
            pressed: false
        }]
    );
    assert!(feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)).is_empty());
    assert!(feed(&mut mapper, abs(AbsoluteAxisCode::ABS_X, 32767)).is_empty());
    feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    feed(&mut mapper, abs(AbsoluteAxisCode::ABS_X, 0));
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
        vec![GamepadEvent::Popup(PopupVerb::Confirm)]
    );
    context.focus(None, false);
    mapper.sync(context);
    feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    feed(&mut mapper, key(KeyCode::BTN_DPAD_UP, 1));
    // reader_loop calls this exact cleanup on disconnect; pending taps never fire.
    assert_eq!(mapper.tracker.reset(), keyboard(KeyCode::KEY_UP, false));
}

#[test]
fn event_boundary_popup_stick_keeps_pointer_motion_in_both_modes() {
    use std::time::Instant;
    let now = Instant::now();
    for mode in [GamepadMode::Game, GamepadMode::Navi] {
        let mut mapper = mapper(&GamepadConfig::default(), false, true, mode);
        assert!(feed(&mut mapper, abs(AbsoluteAxisCode::ABS_X, 32767)).is_empty());
        assert!(mapper.tick(now, true).is_empty());
        assert!(
            mapper
                .tick(now + Duration::from_millis(20), true)
                .iter()
                .any(|e| matches!(e, GamepadEvent::PointerMotion { dx, .. } if *dx > 0.0))
        );
    }
}

#[test]
fn event_boundary_popup_keeps_toggle_and_rescue_in_both_modes() {
    use std::time::Instant;
    for mode in [GamepadMode::Game, GamepadMode::Navi] {
        let mut mapper = mapper(&GamepadConfig::default(), false, true, mode);
        let now = Instant::now();
        mapper.rescue_feed(&key(KeyCode::BTN_THUMBL, 1), now);
        mapper.rescue_feed(&key(KeyCode::BTN_THUMBR, 1), now);
        assert!(mapper.rescue_activate(now + Duration::from_secs(10)));
        assert!(
            !mapper
                .feed(&key(KeyCode::BTN_MODE, 1), Duration::ZERO, true)
                .0
        );
        let (toggle, events) = mapper.feed(&key(KeyCode::BTN_START, 1), Duration::ZERO, true);
        assert!(toggle);
        assert!(events.is_empty());
    }
}

#[test]
fn event_boundary_game_studio_routes_all_configured_verbs_and_grabs() {
    use crate::config::{GamepadHints, PopupBinding, PopupConfirmButton};
    for hints in [
        GamepadHints::Auto,
        GamepadHints::Playstation,
        GamepadHints::Xbox,
        GamepadHints::Nintendo,
    ] {
        for confirm in [PopupConfirmButton::Cross, PopupConfirmButton::Circle] {
            for explicit in [false, true] {
                let mut config = GamepadConfig {
                    button_glyphs: hints,
                    popup_confirm_button: confirm,
                    ..GamepadConfig::default()
                };
                config.mode.grab_in_navi = false;
                // Bind every verb explicitly, or exercise the shared defaults and auto resolver.
                if explicit {
                    for (verb, code) in PopupVerb::ALL.into_iter().zip(704..712) {
                        config.popup.insert(
                            verb.name().into(),
                            PopupBinding {
                                keys: vec![],
                                buttons: vec![code.to_string()],
                            },
                        );
                    }
                }
                let buttons = super::presets::binding_map_for(&config).unwrap();
                let mut mapper = mapper(&config, true, false, GamepadMode::Game);
                assert!(mapper.wants_grab());
                for verb in PopupVerb::ALL {
                    let code = *buttons.iter().find(|(_, value)| **value == verb).unwrap().0;
                    assert_eq!(
                        feed(&mut mapper, key(KeyCode(code), 1)),
                        vec![GamepadEvent::Studio { verb, window: 1 }]
                    );
                    assert!(feed(&mut mapper, key(KeyCode(code), 0)).is_empty());
                }
                let mut disabled_config = config.clone();
                disabled_config.studio_navigation = false;
                let mut disabled_mapper =
                    self::mapper(&disabled_config, true, false, GamepadMode::Game);
                assert!(!disabled_mapper.wants_grab());
                for verb in PopupVerb::ALL {
                    let code = *buttons.iter().find(|(_, value)| **value == verb).unwrap().0;
                    assert!(feed(&mut disabled_mapper, key(KeyCode(code), 1)).is_empty());
                    assert!(feed(&mut disabled_mapper, key(KeyCode(code), 0)).is_empty());
                }
                if !explicit {
                    let code = if confirm == PopupConfirmButton::Cross {
                        KeyCode::BTN_SOUTH
                    } else {
                        KeyCode::BTN_EAST
                    };
                    assert_eq!(
                        feed(&mut mapper, key(code, 1)),
                        vec![GamepadEvent::Studio {
                            verb: PopupVerb::Confirm,
                            window: 1
                        }]
                    );
                    feed(&mut mapper, key(code, 0));
                }
                assert!(feed(&mut mapper, key(KeyCode::BTN_WEST, 1)).is_empty());
                assert!(feed(&mut mapper, key(KeyCode::BTN_WEST, 0)).is_empty());
                assert!(feed(&mut mapper, abs(AbsoluteAxisCode::ABS_X, 32767)).is_empty());
                assert!(feed(&mut mapper, abs(AbsoluteAxisCode::ABS_Z, 255)).is_empty());
                assert!(mapper.tick(std::time::Instant::now(), true).is_empty());
            }
        }
    }
}

#[test]
fn event_boundary_popup_toggle_binding_opens_and_closes_while_open() {
    use crate::config::NaviAction;
    let mut config = GamepadConfig::default();
    config
        .navi
        .bindings
        .insert("BTN_TRIGGER_HAPPY1".into(), "xmb.toggle".into());
    let mut context = PadContext::new(GamepadMode::Navi);
    let mut mapper = PadMapper::new(&config, context.clone(), HashMap::new());

    // Hidden: the binding opens the popup.
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_TRIGGER_HAPPY1, 1)),
        vec![GamepadEvent::Navi(NaviAction::XmbToggle)]
    );
    feed(&mut mapper, key(KeyCode::BTN_TRIGGER_HAPPY1, 0));

    // Open: the same button closes it.
    context.focus(None, true);
    mapper.sync(context.clone());
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_TRIGGER_HAPPY1, 1)),
        vec![GamepadEvent::Navi(NaviAction::XmbToggle)]
    );
    feed(&mut mapper, key(KeyCode::BTN_TRIGGER_HAPPY1, 0));

    // Closed again: it opens again.
    context.focus(None, false);
    mapper.sync(context.clone());
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_TRIGGER_HAPPY1, 1)),
        vec![GamepadEvent::Navi(NaviAction::XmbToggle)]
    );
}

#[test]
fn event_boundary_popup_verb_wins_over_a_toggle_binding_on_the_same_button() {
    // Default Base binds North/Triangle to the toggle, and the default popup
    // table binds it to Confirm. Confirm must win while the popup is open.
    let mut mapper = mapper(&GamepadConfig::default(), false, true, GamepadMode::Navi);
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_NORTH, 1)),
        vec![GamepadEvent::Popup(PopupVerb::Confirm)]
    );
    assert!(feed(&mut mapper, key(KeyCode::BTN_NORTH, 0)).is_empty());
}

#[test]
fn event_boundary_popup_target_closes_from_a_modset_toggle_binding() {
    use crate::config::NaviAction;
    let mut config = GamepadConfig::default();
    config.navi.modset.push(GamepadModsetConfig {
        name: "Popup".into(),
        activator: vec!["BTN_THUMBL".into()],
        bindings: [("BTN_TRIGGER_HAPPY2".into(), "xmb.toggle".into())].into(),
    });
    let mut mapper = mapper(&config, false, true, GamepadMode::Navi);
    feed(&mut mapper, key(KeyCode::BTN_THUMBL, 1));
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_TRIGGER_HAPPY2, 1)),
        vec![GamepadEvent::Navi(NaviAction::XmbToggle)]
    );
}

#[test]
fn event_boundary_held_modset_toggle_beats_a_popup_verb_again_and_again() {
    use crate::config::NaviAction;
    // The owner's bind: hold L1, press X (cross, South) to toggle the popup.
    // South is also the popup's Confirm; with L1 held the modset bind rules,
    // so the chord keeps toggling, like holding Mod and tapping Z.
    let mut config = GamepadConfig::default();
    config.navi.modset[0]
        .bindings
        .insert("BTN_SOUTH".into(), "xmb.toggle".into());
    let mut context = PadContext::new(GamepadMode::Navi);
    let mut mapper = PadMapper::new(&config, context.clone(), HashMap::new());
    let toggle = vec![GamepadEvent::Navi(NaviAction::XmbToggle)];

    feed(&mut mapper, key(KeyCode::BTN_TL, 1));
    assert_eq!(feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)), toggle);
    feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    for popup in [true, false, true, false] {
        context.focus(None, popup);
        mapper.sync(context.clone());
        assert_eq!(
            feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
            toggle,
            "popup open: {popup}"
        );
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    }

    // Released activator: South is the popup's Confirm again while it is open.
    context.focus(None, true);
    mapper.sync(context.clone());
    feed(&mut mapper, key(KeyCode::BTN_TL, 0));
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
        vec![GamepadEvent::Popup(PopupVerb::Confirm)]
    );
}

#[test]
fn event_boundary_popup_target_closes_from_a_guide_button_toggle_binding() {
    use crate::config::NaviAction;
    let mut config = GamepadConfig::default();
    config
        .navi
        .bindings
        .insert("BTN_MODE".into(), "xmb.toggle".into());
    let mut mapper = mapper(&config, false, true, GamepadMode::Navi);
    // Guide is a mode-toggle member, so its own action taps on release.
    assert!(feed(&mut mapper, key(KeyCode::BTN_MODE, 1)).is_empty());
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_MODE, 0)),
        vec![GamepadEvent::Navi(NaviAction::XmbToggle)]
    );
}

#[test]
fn event_boundary_popup_target_game_mode_does_not_route_navi_toggle() {
    let mut config = GamepadConfig::default();
    config
        .navi
        .bindings
        .insert("BTN_TRIGGER_HAPPY1".into(), "xmb.toggle".into());
    let mut mapper = mapper(&config, false, true, GamepadMode::Game);
    assert!(feed(&mut mapper, key(KeyCode::BTN_TRIGGER_HAPPY1, 1)).is_empty());
}

#[test]
fn event_boundary_game_studio_focus_exit_releases_target_and_gates_held_inputs() {
    use super::context::VerbTarget;
    let config = GamepadConfig::default();
    let mut context = PadContext::new(GamepadMode::Game);
    let mut mapper = PadMapper::new(&config, context.clone(), HashMap::new());
    feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1));
    context.focus(Some((1, "niri-xmb-config-studio".into())), false);
    mapper.sync(context.clone());
    assert!(mapper.wants_grab());
    assert!(feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)).is_empty());
    feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
        vec![GamepadEvent::Studio {
            verb: PopupVerb::Confirm,
            window: 1
        }]
    );
    context.focus(Some((2, "game".into())), false);
    mapper.sync(context.clone());
    assert_eq!(context.verb_target(), None);
    assert!(!mapper.wants_grab());
    feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    assert!(feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)).is_empty());
    context.focus(Some((1, "niri-xmb-config-studio".into())), false);
    mapper.sync(context.clone());
    assert_eq!(context.mode(), GamepadMode::Game);
    assert_eq!(context.verb_target(), Some(VerbTarget::Studio(1)));
    assert!(feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)).is_empty());
    feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
        vec![GamepadEvent::Studio {
            verb: PopupVerb::Confirm,
            window: 1
        }]
    );
    context.focus(context.focus.clone(), true);
    mapper.sync(context.clone());
    feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
        vec![GamepadEvent::Popup(PopupVerb::Confirm)]
    );
    context.focus(context.focus.clone(), false);
    mapper.sync(context);
    assert!(feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)).is_empty());
}

#[test]
fn blocked_grab_suppresses_mapped_actions_while_allowing_toggle_and_release_tracking() {
    use std::time::Instant;
    let config = GamepadConfig::default();

    // Navi desktop actions and pointer ticks are suppressed while owns_pad is false.
    let mut navi = mapper(&config, false, false, GamepadMode::Navi);
    let now = Instant::now();
    assert_eq!(
        navi.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, false),
        (false, Vec::new())
    );
    assert_eq!(
        navi.feed(&abs(AbsoluteAxisCode::ABS_X, 32767), Duration::ZERO, false),
        (false, Vec::new())
    );
    assert!(navi.tick(now, false).is_empty());
    assert!(navi.tick(now + Duration::from_millis(30), false).is_empty());

    // Mode toggle still fires when grab is blocked so the user can recover.
    assert_eq!(
        navi.feed(&key(KeyCode::BTN_MODE, 1), Duration::ZERO, false),
        (false, Vec::new())
    );
    assert_eq!(
        navi.feed(&key(KeyCode::BTN_START, 1), Duration::ZERO, false),
        (true, Vec::new())
    );

    // Popup and Studio verbs are also suppressed while owns_pad is false.
    let mut popup = mapper(&config, false, true, GamepadMode::Game);
    assert_eq!(
        popup.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, false),
        (false, Vec::new())
    );
    let mut studio = mapper(&config, true, false, GamepadMode::Game);
    assert_eq!(
        studio.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, false),
        (false, Vec::new())
    );

    // Physical release tracking still runs while owns_pad is false: a button held across a
    // context transition and released while unowned is unblocked once ownership returns.
    let mut ctx = PadContext::new(GamepadMode::Game);
    let mut gated = PadMapper::new(&config, ctx.clone(), HashMap::new());
    gated.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true);
    ctx.focus(None, true);
    gated.sync(ctx);
    // Still held after transition, released while grab is blocked (owns_pad = false).
    assert_eq!(
        gated.feed(&key(KeyCode::BTN_SOUTH, 0), Duration::ZERO, false),
        (false, Vec::new())
    );
    // Once grab succeeds (owns_pad = true), a fresh press dispatches normally.
    assert_eq!(
        gated.feed(&key(KeyCode::BTN_SOUTH, 1), Duration::ZERO, true),
        (false, vec![GamepadEvent::Popup(PopupVerb::Confirm)])
    );
}

#[test]
fn reconcile_grab_updates_ownership_across_failures_retries_and_ungrab() {
    use super::context::GrabRetry;
    use super::reader::reconcile_grab_with;
    use super::status::GamepadReaderStatus;
    use std::path::Path;
    use std::time::Instant;

    let now = Instant::now();
    let mut retry = GrabRetry::default();
    retry.reset(now);
    let mut reader = GamepadReaderStatus {
        path: "/dev/input/event0".into(),
        owns_pad: false,
        grabbed: false,
        grab_error: None,
    };

    // Required grab fails -> owns_pad is false and grab_error is recorded.
    reconcile_grab_with(
        Path::new("/dev/input/event0"),
        true,
        &mut retry,
        &mut reader,
        now,
        |_| {
            Err(std::io::Error::new(
                std::io::ErrorKind::ResourceBusy,
                "busy",
            ))
        },
    );
    assert!(!reader.grabbed);
    assert!(!reader.owns_pad);
    assert!(reader.grab_error.is_some());

    // Retry after 250ms succeeds -> grabbed and owns_pad become true.
    reconcile_grab_with(
        Path::new("/dev/input/event0"),
        true,
        &mut retry,
        &mut reader,
        now + Duration::from_millis(250),
        |grab| {
            assert!(grab);
            Ok(())
        },
    );
    assert!(reader.grabbed);
    assert!(reader.owns_pad);
    assert!(reader.grab_error.is_none());

    // Dropping grab requirement ungrabs while keeping owns_pad = true.
    reconcile_grab_with(
        Path::new("/dev/input/event0"),
        false,
        &mut retry,
        &mut reader,
        now + Duration::from_millis(300),
        |grab| {
            assert!(!grab);
            Ok(())
        },
    );
    assert!(!reader.grabbed);
    assert!(reader.owns_pad);
    assert!(reader.grab_error.is_none());
}

#[test]
fn event_boundary_popup_hat_modset_toggle_beats_popup_verb_and_skips_hidden_holds() {
    use crate::config::{NaviAction, PointerSource};
    use std::time::Instant;

    let mut config = GamepadConfig::default();
    config.navi.pointer.source = PointerSource::Auto;
    config
        .navi
        .bindings
        .insert("BTN_DPAD_UP".into(), "pointer.move-up".into());
    config.navi.modset[0]
        .bindings
        .insert("BTN_DPAD_LEFT".into(), "xmb.toggle".into());

    let mut context = PadContext::new(GamepadMode::Navi);
    let mut mapper = PadMapper::new(&config, context.clone(), HashMap::new());

    // Hold L1 across popup open (carried chord) and push ABS_HAT0X=-1:
    // modset XmbToggle beats the popup's Left verb just like BTN_DPAD_LEFT.
    assert!(feed(&mut mapper, key(KeyCode::BTN_TL, 1)).is_empty());
    context.focus(None, true);
    mapper.sync(context.clone());
    assert_eq!(
        feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0X, -1)),
        vec![GamepadEvent::Navi(NaviAction::XmbToggle)]
    );
    assert!(feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0X, 0)).is_empty());
    assert!(feed(&mut mapper, key(KeyCode::BTN_TL, 0)).is_empty());

    // Without L1 held, ABS_HAT0X=-1 dispatches the popup Left verb normally.
    assert_eq!(
        feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0X, -1)),
        vec![GamepadEvent::Popup(PopupVerb::Left)]
    );
    assert!(feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0X, 0)).is_empty());

    // Pressing popup-owned buttons with Base pointer/move/key bindings must not
    // record hidden pointer/keyboard holds or drive pointer motion while popup is open.
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
        vec![GamepadEvent::Popup(PopupVerb::Confirm)]
    );
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_DPAD_UP, 1)),
        vec![GamepadEvent::Popup(PopupVerb::Up)]
    );
    let now = Instant::now();
    assert!(mapper.tick(now, true).is_empty());
    assert!(
        mapper
            .tick(now + Duration::from_millis(20), true)
            .is_empty(),
        "popup-owned D-pad Up must not leak continuous pointer motion"
    );

    // Closing the popup must not emit unmatched pointer/keyboard releases from hidden holds.
    context.focus(None, false);
    assert!(
        mapper.sync(context).is_empty(),
        "no hidden holds should exist to release when closing popup"
    );
}

#[test]
fn mode_toggle_combo_notifies_live_stream_when_grab_in_navi_is_false() {
    use super::reader::apply_mode_toggle;
    use super::status::{
        GamepadDiscoveryStatus, GamepadReaderStatus, GamepadShared, GamepadSharedState,
        build_status,
    };
    use crate::config::{GamepadHints, GamepadPreset};
    use crate::wake::WakePipe;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64},
    };

    let wake = WakePipe::new().unwrap();
    let (live_notify, notify_rx) = crossbeam_channel::bounded::<()>(1);
    let reader_status = GamepadReaderStatus {
        path: "/dev/input/event0".into(),
        owns_pad: true,
        grabbed: false,
        grab_error: None,
    };
    let shared = GamepadShared {
        stop: Arc::new(AtomicBool::new(false)),
        generation: Arc::new(AtomicU64::new(0)),
        revision: Arc::new(AtomicU64::new(0)),
        state: Arc::new(Mutex::new(GamepadSharedState {
            context: PadContext::new(GamepadMode::Game),
            readers: HashMap::from([(reader_status.path.clone(), reader_status.clone())]),
            reader_wakes: HashMap::new(),
            connected: Vec::new(),
            live: HashMap::new(),
            discovery: GamepadDiscoveryStatus {
                mode: "automatic".into(),
                last_scan_ms: 0,
                candidates: 1,
                accepted: 1,
                rejected: 0,
                errors: vec![],
            },
        })),
        hints: GamepadHints::Auto,
        preset: GamepadPreset::Auto,
        open_combo: true,
        live_notify,
        wake: wake.handle(),
    };

    // With grab_in_navi = false, readers stay identical across Game <-> Navi toggle,
    // so the mode-toggle combo itself must notify live_notify.
    apply_mode_toggle(&shared);
    assert!(
        notify_rx.try_recv().is_ok(),
        "mode toggle combo must wake live stream publisher"
    );
    let status = build_status(&shared);
    assert_eq!(status.mode, GamepadMode::Navi);
    assert_eq!(status.readers, vec![reader_status]);
    assert_eq!(shared.generation(), 1);
    assert_eq!(shared.revision(), 1);
}

#[test]
fn idle_reader_sleeps_on_wake_pipe_and_switches_to_8ms_when_stick_deflects() {
    use super::reader::reader_poll_timeout;
    use evdev::{AbsoluteAxisCode, EventType, InputEvent};
    use std::time::{Duration, Instant};

    let now = Instant::now();
    let config = GamepadConfig::default();
    let ranges = HashMap::from([
        (AbsoluteAxisCode::ABS_X.0, (-32768, 32767)),
        (AbsoluteAxisCode::ABS_Y.0, (-32768, 32767)),
        (AbsoluteAxisCode::ABS_RX.0, (-32768, 32767)),
        (AbsoluteAxisCode::ABS_RY.0, (-32768, 32767)),
    ]);
    let mut mapper = PadMapper::new(&config, PadContext::new(GamepadMode::Navi), ranges);

    // Centered stick in Navi mode: idle reader sleeps 60s instead of polling at 125 Hz.
    assert!(!mapper.needs_tick(true));
    assert_eq!(
        reader_poll_timeout(false, false, None, None, true, now),
        Duration::from_secs(60)
    );

    // Deflecting the pointer stick switches immediately to 8 ms active cadence.
    let tilt = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_X.0, 24000);
    let _ = mapper.feed(&tilt, Duration::from_millis(10), true);
    assert!(mapper.needs_tick(true));
    assert_eq!(
        reader_poll_timeout(true, false, None, None, true, now),
        Duration::from_millis(8)
    );

    // Returning stick to center returns to idle sleep.
    let center = InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_X.0, 0);
    let _ = mapper.feed(&center, Duration::from_millis(20), true);
    assert!(!mapper.needs_tick(true));

    // Grab retry and rescue deadlines clamp the idle sleep accurately.
    assert_eq!(
        reader_poll_timeout(
            false,
            false,
            Some(now + Duration::from_millis(900)),
            Some(now + Duration::from_millis(200)),
            true,
            now
        ),
        Duration::from_millis(200)
    );
}

#[test]
fn event_boundary_popup_open_combo_and_mode_toggle_keep_precedence_with_held_modset() {
    use crate::config::NaviAction;

    let mut config = GamepadConfig {
        open_combo: vec!["BTN_SELECT".into(), "BTN_START".into()],
        ..GamepadConfig::default()
    };
    config.mode.toggle = vec!["BTN_MODE".into(), "BTN_THUMBR".into()];
    config.navi.modset[0]
        .bindings
        .insert("BTN_SOUTH".into(), "key.a".into());
    config.navi.modset[0]
        .bindings
        .insert("BTN_NORTH".into(), "xmb.toggle".into());
    config.navi.modset[0]
        .bindings
        .insert("BTN_SELECT".into(), "key.s".into());
    config.navi.modset[0]
        .bindings
        .insert("BTN_START".into(), "key.t".into());
    config.navi.modset[0]
        .bindings
        .insert("BTN_MODE".into(), "key.m".into());
    config.navi.modset[0]
        .bindings
        .insert("BTN_THUMBR".into(), "key.r".into());

    // 1. Mode toggle keeps precedence over a held modset and consumes the completing press.
    {
        let mut context = PadContext::new(GamepadMode::Navi);
        let mut mapper = PadMapper::new(&config, context.clone(), HashMap::new());
        assert!(feed(&mut mapper, key(KeyCode::BTN_TL, 1)).is_empty());
        assert!(feed(&mut mapper, key(KeyCode::BTN_MODE, 1)).is_empty());
        let (toggle, events) =
            mapper.feed(&key(KeyCode::BTN_THUMBR, 1), Duration::from_secs(1), true);
        assert!(
            toggle,
            "mode toggle must win while modset activator is held"
        );
        assert!(
            events.is_empty(),
            "completing toggle press must be consumed"
        );
        context.toggle();
        assert!(mapper.sync(context).is_empty());
        assert!(feed(&mut mapper, key(KeyCode::BTN_THUMBR, 0)).is_empty());
        assert!(feed(&mut mapper, key(KeyCode::BTN_MODE, 0)).is_empty());
        assert!(feed(&mut mapper, key(KeyCode::BTN_TL, 0)).is_empty());
    }

    // 2. open_combo keeps precedence over a held modset in Navi mode; no modset or Base taps leak.
    {
        let mut mapper = mapper(&config, false, false, GamepadMode::Navi);
        assert!(feed(&mut mapper, key(KeyCode::BTN_TL, 1)).is_empty());
        assert!(feed(&mut mapper, key(KeyCode::BTN_SELECT, 1)).is_empty());
        assert_eq!(
            feed(&mut mapper, key(KeyCode::BTN_START, 1)),
            vec![GamepadEvent::Navi(NaviAction::XmbToggle)]
        );
        assert!(feed(&mut mapper, key(KeyCode::BTN_START, 0)).is_empty());
        assert!(feed(&mut mapper, key(KeyCode::BTN_SELECT, 0)).is_empty());
        assert!(feed(&mut mapper, key(KeyCode::BTN_TL, 0)).is_empty());
    }

    // 3. Popup verbs keep precedence over non-toggle modset bindings while activator is held,
    //    except the documented modset xmb.toggle override on the same button.
    {
        let mut context = PadContext::new(GamepadMode::Navi);
        let mut mapper = PadMapper::new(&config, context.clone(), HashMap::new());
        assert!(feed(&mut mapper, key(KeyCode::BTN_TL, 1)).is_empty());
        context.focus(None, true);
        mapper.sync(context.clone());

        assert_eq!(
            feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
            vec![GamepadEvent::Popup(PopupVerb::Confirm)],
            "popup Confirm must beat modset key.a while BTN_TL is held"
        );
        assert!(feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0)).is_empty());

        assert_eq!(
            feed(&mut mapper, key(KeyCode::BTN_DPAD_LEFT, 1)),
            vec![GamepadEvent::Popup(PopupVerb::Left)],
            "popup Left must beat modset niri.focus-workspace-prev while BTN_TL is held"
        );
        assert!(feed(&mut mapper, key(KeyCode::BTN_DPAD_LEFT, 0)).is_empty());

        // Documented exception: modset xmb.toggle beats popup Confirm on BTN_NORTH.
        assert_eq!(
            feed(&mut mapper, key(KeyCode::BTN_NORTH, 1)),
            vec![GamepadEvent::Navi(NaviAction::XmbToggle)]
        );
        assert!(feed(&mut mapper, key(KeyCode::BTN_NORTH, 0)).is_empty());
        assert!(feed(&mut mapper, key(KeyCode::BTN_TL, 0)).is_empty());
    }
}

/// The idle reader sleeps until the next event, so every held action that
/// `tick` repeats has to keep it awake.
#[test]
fn every_held_continuous_action_keeps_the_reader_ticking() {
    for action in [
        "pointer.move-up",
        "pointer.move-left",
        "pointer.scroll-up",
        "pointer.scroll-down",
        "pointer.scroll-left",
        "pointer.scroll-right",
    ] {
        let mut config = GamepadConfig::default();
        config
            .navi
            .bindings
            .insert("BTN_TRIGGER_HAPPY1".into(), action.into());
        let mut mapper = mapper(&config, false, false, GamepadMode::Navi);
        feed(&mut mapper, key(KeyCode::BTN_TRIGGER_HAPPY1, 1));
        assert!(mapper.needs_tick(true), "{action} stops after one step");
        feed(&mut mapper, key(KeyCode::BTN_TRIGGER_HAPPY1, 0));
        assert!(!mapper.needs_tick(true), "{action} released");
    }
}

/// Trigger counterpart of the L1 + X test above: a trigger activator that
/// stays pulled holds its modset across the popup opening and closing.
#[test]
fn event_boundary_held_trigger_modset_toggles_the_popup_again_and_again() {
    use crate::config::NaviAction;
    let pull = |value| InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_Z.0, value);
    let mut config = GamepadConfig::default();
    config.navi.modset.push(GamepadModsetConfig {
        name: "Trigger".into(),
        activator: vec!["ABS_Z".into()],
        bindings: [("BTN_SOUTH".into(), "xmb.toggle".into())].into(),
    });
    let mut context = PadContext::new(GamepadMode::Navi);
    let mut mapper = PadMapper::new(&config, context.clone(), HashMap::new());
    let toggle = vec![GamepadEvent::Navi(NaviAction::XmbToggle)];

    feed(&mut mapper, pull(255));
    assert_eq!(feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)), toggle);
    feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    for (popup, value) in [(true, 250), (false, 240), (true, 255), (false, 230)] {
        context.focus(None, popup);
        mapper.sync(context.clone());
        // A held trigger keeps reporting small changes.
        feed(&mut mapper, pull(value));
        assert_eq!(
            feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
            toggle,
            "popup open: {popup}"
        );
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    }

    // Letting go hands South back to the popup.
    context.focus(None, true);
    mapper.sync(context.clone());
    feed(&mut mapper, pull(0));
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
        vec![GamepadEvent::Popup(PopupVerb::Confirm)]
    );
}

/// Validation accepts a threshold of 0, which must mean any pull, not a
/// released trigger.
#[test]
fn a_released_trigger_never_holds_its_modset() {
    let pull = |value| InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_Z.0, value);
    let mut config = GamepadConfig::default();
    config.navi.pointer.trigger_threshold = 0.0;
    config.navi.modset.push(GamepadModsetConfig {
        name: "Trigger".into(),
        activator: vec!["ABS_Z".into()],
        bindings: [("BTN_SOUTH".into(), "key.f5".into())].into(),
    });
    let mut mapper = mapper(&config, false, false, GamepadMode::Navi);
    feed(&mut mapper, pull(10));
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
        keyboard(KeyCode::KEY_F5, true)
    );
    feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    feed(&mut mapper, pull(0));
    assert_eq!(
        feed(&mut mapper, key(KeyCode::BTN_SOUTH, 1)),
        vec![GamepadEvent::PointerButton {
            button: KeyCode::BTN_LEFT.0,
            pressed: true
        }]
    );
}
