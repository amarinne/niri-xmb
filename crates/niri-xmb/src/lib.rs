//! Reusable popup rendering for the daemon and the config studio.
//!
//! The daemon binary keeps its own module tree; this library exposes only the
//! parts the config studio needs to draw a real popup frame without a Wayland
//! connection.

pub mod anim;
pub mod config;
pub mod control_protocol;
pub mod dinput;
pub mod draw;
pub mod flydigi;
pub mod gamepad_hat;
pub mod icons;
pub mod model;
pub mod paths;
pub mod peripherals;
pub mod preview;
pub mod render;
pub mod surface;
pub mod text;
pub mod wire;

/// Pad discovery and preset identity shared with the daemon binary and config studio.
pub mod pad_probe;
