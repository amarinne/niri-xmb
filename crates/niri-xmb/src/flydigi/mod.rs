//! Native FlyDigi Vader 4 configuration.
//!
//! This module talks to the controller's vendor-specific USB interface, reads
//! and writes the same per-profile blobs Space Station uses, and exposes them
//! through the `niri-xmb controller` command family.

pub mod cli;
pub mod config;
pub mod led;
pub mod protocol;
