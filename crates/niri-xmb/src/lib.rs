//! Reusable popup rendering for the daemon and the config studio.
//!
//! The daemon binary keeps its own module tree; this library exposes only the
//! parts the config studio needs to draw a real popup frame without a Wayland
//! connection.

pub mod anim;
pub mod config;
pub mod draw;
pub mod flydigi;
pub mod glass;
pub mod glass_memory;
pub mod icons;
pub mod model;
pub mod preview;
pub mod render;
pub mod surface;
pub mod text;
pub mod wire;

/// Pad discovery and preset identity shared with the daemon binary.
/// See `gamepad/shared.rs`; keep that file free of binary-only modules.
#[path = "gamepad/shared.rs"]
pub mod pad_probe;
