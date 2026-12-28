//! Optional evdev gamepad button bridge.
//!
//! Gamepads are not part of the Wayland seat. Each enabled device gets a
//! reader thread that maps configured key codes to manual-popup actions and
//! forwards them to the daemon loop through a channel that preserves releases. The threads
//! never block the Wayland or Niri event paths. The device is not grabbed in
//! game mode outside the popup or focused studio; navi mode and verb targets grab it so
//! desktop navigation does not also reach the game.

mod context;
mod discovery;
mod emitter;
mod handoff;
mod navi;
mod presets;
mod reader;
pub(crate) use niri_xmb::pad_probe as shared;
mod status;
mod supervisor;
#[cfg(test)]
mod test_support;
mod xmb;

pub use emitter::KeyboardEmitter;
pub use handoff::ModeHandoff;
pub use shared::{
    DeviceCandidate, DiscoverySnapshot, GamepadDiscoveryError, NodeId, SysfsMetadata,
    discover_automatic, discover_snapshot, is_accepted_capability, normalize_event_for_preset,
    resolve_identity,
};
pub use status::{
    GamepadDeviceLive, GamepadDeviceStatus, GamepadDiscoveryStatus, GamepadReaderStatus,
    GamepadStatus, gamepad_status_json,
};
pub use supervisor::GamepadService;

use crate::config::{GamepadMode, NaviAction, PopupVerb};

/// High-level input or output change emitted by a controller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GamepadEvent {
    /// A verb owned exclusively by the manual popup.
    Popup(PopupVerb),
    /// A verb addressed to the focused studio in Game mode.
    Studio {
        verb: PopupVerb,
        window: u64,
    },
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

mod xhb;

#[cfg(test)]
mod reader_tests;
#[cfg(test)]
mod studio_tests;
