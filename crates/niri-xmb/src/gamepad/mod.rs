//! Optional evdev gamepad button bridge.
//!
//! Gamepads are not part of the Wayland seat. Each enabled device gets a
//! reader thread that maps configured key codes to manual-popup actions and
//! forwards them to the daemon loop through a bounded channel. The threads
//! never block the Wayland or Niri event paths. The device is not grabbed in
//! game mode, so other clients keep receiving its input; navi mode grabs it so
//! desktop navigation does not also reach the game.

mod discovery;
mod emitter;
mod hat;
mod navi;
mod presets;
mod status;
mod supervisor;
#[cfg(test)]
mod test_support;
mod xmb;

pub use discovery::{
    DeviceCandidate, DiscoverySnapshot, NodeId, SysfsMetadata, discover_automatic,
    discover_snapshot, is_accepted_capability,
};
pub use emitter::KeyboardEmitter;
pub use status::{
    GamepadDeviceLive, GamepadDeviceStatus, GamepadDiscoveryError, GamepadDiscoveryStatus,
    GamepadStatus, gamepad_status_json,
};
pub use supervisor::GamepadService;

use crate::config::{GamepadAction, GamepadMode, NaviAction};
use std::sync::atomic::{AtomicU8, Ordering};

/// High-level input or output change emitted by a controller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GamepadEvent {
    /// An existing manual-XMB action (including Open).
    Xmb(GamepadAction),
    /// An immediate desktop-navigation action.
    Navi(NaviAction),
    PointerMotion {
        dx: f32,
        dy: f32,
    },
    PointerButton {
        button: u16,
        pressed: bool,
    },
    /// Wheel steps: `steps` is vertical (positive scrolls down) and
    /// `horizontal` is positive to the right.
    PointerScroll {
        steps: f32,
        horizontal: f32,
    },
    Keyboard {
        code: u16,
        pressed: bool,
    },
    ModeChanged(GamepadMode),
}

fn mode_to_u8(mode: GamepadMode) -> u8 {
    match mode {
        GamepadMode::Game => 0,
        GamepadMode::Navi => 1,
    }
}

fn mode_from_u8(mode: u8) -> GamepadMode {
    if mode == 1 {
        GamepadMode::Navi
    } else {
        GamepadMode::Game
    }
}

fn toggle_mode(mode: &AtomicU8) -> GamepadMode {
    loop {
        let current = mode.load(Ordering::Relaxed);
        let next = if current == mode_to_u8(GamepadMode::Game) {
            GamepadMode::Navi
        } else {
            GamepadMode::Game
        };
        if mode
            .compare_exchange(
                current,
                mode_to_u8(next),
                Ordering::Relaxed,
                Ordering::Relaxed,
            )
            .is_ok()
        {
            return next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navi_mode_atomic_round_trips() {
        let mode = AtomicU8::new(mode_to_u8(GamepadMode::Game));
        assert_eq!(toggle_mode(&mode), GamepadMode::Navi);
        assert_eq!(
            mode_from_u8(mode.load(Ordering::Relaxed)),
            GamepadMode::Navi
        );
        assert_eq!(toggle_mode(&mode), GamepadMode::Game);
        assert_eq!(
            mode_from_u8(mode.load(Ordering::Relaxed)),
            GamepadMode::Game
        );
    }
}

mod xhb;
