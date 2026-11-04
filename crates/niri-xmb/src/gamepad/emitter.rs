//! Optional virtual keyboard used by `key.*` navi bindings.

use crate::config::{GamepadConfig, NaviAction, parse_navi_action};
use anyhow::{Context, Result};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};
use std::collections::{BTreeSet, HashSet};

/// Optional virtual keyboard used by `key.*` navi bindings.
///
/// The device is created only when the loaded config contains keyboard
/// actions. Missing `/dev/uinput` access disables those actions gracefully;
/// controller discovery and pointer navigation continue to work.
pub struct KeyboardEmitter {
    device: VirtualDevice,
    held: HashSet<u16>,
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
            held: HashSet::new(),
        }))
    }

    pub fn emit(&mut self, code: u16, pressed: bool) -> Result<()> {
        if pressed {
            if !self.held.insert(code) {
                return Ok(());
            }
        } else if !self.held.remove(&code) {
            return Ok(());
        }
        let value = i32::from(pressed);
        self.device
            .emit(&[
                InputEvent::new(EventType::KEY.0, code, value),
                InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
            ])
            .context("emit gamepad keyboard event")
    }

    pub fn release_all(&mut self) -> Result<()> {
        let held = std::mem::take(&mut self.held);
        for code in held {
            self.device
                .emit(&[
                    InputEvent::new(EventType::KEY.0, code, 0),
                    InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
                ])
                .context("release gamepad keyboard key")?;
        }
        Ok(())
    }
}

/// Union of all resolver tables, including runtime recovery controls.
fn keyboard_codes(config: &GamepadConfig) -> Result<BTreeSet<u16>> {
    let defaults = GamepadConfig::default();
    let mut codes = BTreeSet::new();
    for config in [config, &defaults] {
        for action in config
            .navi
            .bindings
            .values()
            .chain(config.navi.studio.bindings.values())
            .chain(
                config
                    .navi
                    .layers
                    .values()
                    .flat_map(|layer| layer.bindings.values()),
            )
            .chain(
                crate::config::XhbSet::ALL
                    .into_iter()
                    .flat_map(|set| config.navi.xhb.bindings(set).values()),
            )
        {
            if let NaviAction::Key(code) = parse_navi_action(action)? {
                codes.insert(code);
            }
        }
    }
    Ok(codes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn virtual_keyboard_covers_sets_studio_and_recovery() {
        let mut config = GamepadConfig::default();
        config.navi.bindings.clear();
        config.navi.studio.bindings.clear();
        config
            .navi
            .xhb
            .ll
            .insert("BTN_SOUTH".into(), "key.f8".into());
        let codes = keyboard_codes(&config).unwrap();
        for code in [
            KeyCode::KEY_F8,
            KeyCode::KEY_F9,
            KeyCode::KEY_F10,
            KeyCode::KEY_PAGEUP,
            KeyCode::KEY_PAGEDOWN,
            KeyCode::KEY_ENTER,
        ] {
            assert!(codes.contains(&code.0), "{code:?}");
        }
    }
}
