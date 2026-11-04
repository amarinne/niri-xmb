//! Event-boundary fixtures: physical events enter the same mapper as evdev readers.
use super::{GamepadEvent, context::PadContext, reader::PadMapper, test_support::*};
use crate::config::{GamepadAction, GamepadConfig, GamepadLayerConfig, GamepadMode};
use evdev::{AbsoluteAxisCode, InputEvent, KeyCode};
use std::{collections::HashMap, time::Duration};

fn mapper(config: &GamepadConfig, studio: bool, popup: bool, mode: GamepadMode) -> PadMapper {
    let mut context = PadContext::new(mode);
    context.focus(studio.then(|| (1, "niri-xmb-config-studio".into())), popup);
    PadMapper::new(config, context, HashMap::new())
}

fn feed(mapper: &mut PadMapper, event: InputEvent) -> Vec<GamepadEvent> {
    let (toggle, events) = mapper.feed(&event, Duration::from_secs(1));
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
fn event_boundary_studio_then_set_then_hold_then_base() {
    let mut config = GamepadConfig::default();
    config
        .navi
        .bindings
        .insert("BTN_SOUTH".into(), "key.a".into());
    config.navi.xhb.l.insert("BTN_SOUTH".into(), "key.b".into());
    config
        .navi
        .studio
        .bindings
        .insert("BTN_SOUTH".into(), "key.d".into());
    config.navi.layers.clear();
    config.navi.layers.insert(
        "test".into(),
        GamepadLayerConfig {
            hold: vec!["BTN_THUMBL".into()],
            bindings: [("BTN_SOUTH".into(), "key.c".into())].into(),
            ..Default::default()
        },
    );
    for (studio, set, hold, expected) in [
        (false, false, false, KeyCode::KEY_A),
        (false, false, true, KeyCode::KEY_C),
        (false, true, true, KeyCode::KEY_B),
        (true, true, true, KeyCode::KEY_D),
    ] {
        let mut mapper = mapper(&config, studio, false, GamepadMode::Navi);
        if hold {
            feed(&mut mapper, key(KeyCode::BTN_THUMBL, 1));
        }
        if set {
            feed(&mut mapper, key(KeyCode::BTN_TL, 1));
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
            vec![GamepadEvent::Xmb(GamepadAction::Confirm)]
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
            vec![GamepadEvent::Xmb(GamepadAction::Up)]
        );
    }
    assert!(feed(&mut mapper, key(KeyCode::BTN_DPAD_UP, 2)).is_empty());
    assert!(feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0Y, -1)).is_empty());
    feed(&mut mapper, key(KeyCode::BTN_DPAD_UP, 0));
    feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0Y, 0));
    assert_eq!(
        feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0Y, -1)),
        vec![GamepadEvent::Xmb(GamepadAction::Up)]
    );
    assert!(feed(&mut mapper, abs(AbsoluteAxisCode::ABS_HAT0Y, -1)).is_empty());
}

#[test]
fn event_boundary_game_mode_ignores_popup_and_desktop() {
    for popup in [false, true] {
        let mut mapper = mapper(&GamepadConfig::default(), false, popup, GamepadMode::Game);
        for code in [KeyCode::BTN_SOUTH, KeyCode::BTN_DPAD_UP, KeyCode::BTN_TL] {
            assert!(feed(&mut mapper, key(code, 1)).is_empty());
            assert!(feed(&mut mapper, key(code, 0)).is_empty());
        }
        assert!(!mapper.wants_grab());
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
        vec![GamepadEvent::Xmb(GamepadAction::Confirm)]
    );
    context.focus(None, false);
    mapper.sync(context);
    feed(&mut mapper, key(KeyCode::BTN_SOUTH, 0));
    feed(&mut mapper, key(KeyCode::BTN_DPAD_UP, 1));
    // reader_loop calls this exact cleanup on disconnect; pending taps never fire.
    assert_eq!(mapper.tracker.reset(), keyboard(KeyCode::KEY_UP, false));
}
