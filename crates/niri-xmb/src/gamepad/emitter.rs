//! Optional virtual keyboard used by `key.*` navi bindings.

use crate::config::{GamepadConfig, NaviAction, parse_navi_action};
use anyhow::{Context, Result};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};
use std::collections::BTreeSet;

/// Optional virtual keyboard used by `key.*` navi bindings.
///
/// Registers the union of configured keyboard actions and built-in recovery
/// defaults so runtime rescue controls work without reopening `/dev/uinput`.
/// Missing `/dev/uinput` access disables those actions gracefully;
/// controller discovery and pointer navigation continue to work.
pub struct KeyboardEmitter {
    device: VirtualDevice,
    held: BTreeSet<u16>,
}

impl KeyboardEmitter {
    pub fn new(config: &GamepadConfig) -> Result<Option<Self>> {
        let codes = keyboard_codes(config)?;
        if codes.is_empty() {
            return Ok(None);
        }
        let mut keys = AttributeSet::<KeyCode>::new();
        for code in codes {
            keys.insert(KeyCode(code));
        }
        let device = VirtualDevice::builder()
            .context("open /dev/uinput for gamepad keyboard bindings")?
            .name("niri-xmb gamepad keyboard")
            .with_keys(&keys)
            .context("configure niri-xmb gamepad keyboard keys")?
            .build()
            .context("create niri-xmb gamepad keyboard")?;
        Ok(Some(Self {
            device,
            held: BTreeSet::new(),
        }))
    }

    pub fn emit(&mut self, code: u16, pressed: bool) -> Result<()> {
        emit_held(&mut self.held, code, pressed, |events| {
            self.device.emit(events)
        })
    }

    pub fn release_all(&mut self) -> Result<()> {
        release_all_held(&mut self.held, |events| self.device.emit(events))
    }
}

fn emit_held(
    held: &mut BTreeSet<u16>,
    code: u16,
    pressed: bool,
    mut send: impl FnMut(&[InputEvent]) -> std::io::Result<()>,
) -> Result<()> {
    if pressed {
        if held.contains(&code) {
            return Ok(());
        }
    } else if !held.contains(&code) {
        return Ok(());
    }
    let value = i32::from(pressed);
    send(&[
        InputEvent::new(EventType::KEY.0, code, value),
        InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
    ])
    .context("emit gamepad keyboard event")?;
    if pressed {
        held.insert(code);
    } else {
        held.remove(&code);
    }
    Ok(())
}

fn release_all_held(
    held: &mut BTreeSet<u16>,
    mut send: impl FnMut(&[InputEvent]) -> std::io::Result<()>,
) -> Result<()> {
    let codes: Vec<u16> = held.iter().copied().collect();
    let mut first_error = None;
    for code in codes {
        match send(&[
            InputEvent::new(EventType::KEY.0, code, 0),
            InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
        ])
        .context("release gamepad keyboard key")
        {
            Ok(()) => {
                held.remove(&code);
            }
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Union of all resolver tables, including runtime recovery controls.
fn keyboard_codes(config: &GamepadConfig) -> Result<BTreeSet<u16>> {
    let defaults = GamepadConfig::default();
    let mut codes = BTreeSet::new();
    for config in [config, &defaults] {
        for action in config.navi.bindings.values().chain(
            config
                .navi
                .modset
                .iter()
                .flat_map(|set| set.bindings.values()),
        ) {
            if let NaviAction::Key(chord) = parse_navi_action(action)? {
                codes.extend(chord.codes());
            }
        }
    }
    Ok(codes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn virtual_keyboard_covers_base_sets_and_recovery() {
        let mut config = GamepadConfig::default();
        config.navi.bindings.clear();
        config
            .navi
            .bindings
            .insert("BTN_WEST".into(), "key.f9".into());
        config.navi.modset[1]
            .bindings
            .insert("BTN_SOUTH".into(), "key.f8".into());
        let codes = keyboard_codes(&config).unwrap();
        for code in [KeyCode::KEY_F8, KeyCode::KEY_F9, KeyCode::KEY_UP] {
            assert!(codes.contains(&code.0), "{code:?}");
        }
    }

    #[test]
    fn emit_error_keeps_held_state_synced_and_release_all_continues_after_error() {
        let mut held = BTreeSet::new();

        // Failing press must not mark the key held.
        let err = emit_held(&mut held, KeyCode::KEY_A.0, true, |_| {
            Err(std::io::Error::other("write failed"))
        });
        assert!(err.is_err());
        assert!(!held.contains(&KeyCode::KEY_A.0));

        // Succeeding presses mark keys held.
        for key in [KeyCode::KEY_A, KeyCode::KEY_B, KeyCode::KEY_C] {
            emit_held(&mut held, key.0, true, |_| Ok(())).unwrap();
        }
        assert_eq!(held.len(), 3);

        // Failing single release keeps the key in `held` for retry.
        let err = emit_held(&mut held, KeyCode::KEY_B.0, false, |_| {
            Err(std::io::Error::other("release failed"))
        });
        assert!(err.is_err());
        assert!(held.contains(&KeyCode::KEY_B.0));

        // release_all attempts every held key even when the first fails,
        // removes succeeded keys, and retains only the failed key.
        let mut attempted = Vec::new();
        let err = release_all_held(&mut held, |events| {
            let code = events[0].code();
            attempted.push(code);
            if code == KeyCode::KEY_A.0 {
                Err(std::io::Error::other("first key failed"))
            } else {
                Ok(())
            }
        });
        assert!(err.is_err());
        assert_eq!(
            attempted,
            vec![KeyCode::KEY_A.0, KeyCode::KEY_C.0, KeyCode::KEY_B.0]
        );
        assert_eq!(held, BTreeSet::from([KeyCode::KEY_A.0]));

        // Subsequent retry releases the remaining failed key cleanly.
        let mut retried = Vec::new();
        release_all_held(&mut held, |events| {
            retried.push(events[0].code());
            Ok(())
        })
        .unwrap();
        assert_eq!(retried, vec![KeyCode::KEY_A.0]);
        assert!(held.is_empty());
    }
}
