//! Surface operations needed by the daemon core, decoupled from Wayland so
//! deterministic simulation tests can drive the event loop offline.

use anyhow::Result;
use niri_xmb::surface::{DamageRect, PopupInput, SurfaceInfo};

pub(crate) trait SurfaceSink {
    fn surfaces(&self) -> Vec<SurfaceInfo>;
    fn popup_has_keyboard_focus(&self) -> bool;
    fn cursor_restore_available(&self) -> bool;
    fn show_popups(&mut self, outputs: &[String], capture_outside: bool) -> Result<()>;
    fn show_popups_with(
        &mut self,
        outputs: &[String],
        input: PopupInput,
        capture_outside: bool,
    ) -> Result<()>;
    fn set_popup_input(&mut self, input: PopupInput, capture_outside: bool) -> Result<()>;
    fn set_popup_input_rect(&mut self, surface_id: usize, rect: DamageRect) -> Result<()>;
    fn hide_all_popups(&mut self) -> Result<()>;
    fn present(
        &mut self,
        surface_id: usize,
        pixels: &[u8],
        current_damage: Option<DamageRect>,
    ) -> Result<bool>;
    fn replay_pointer_click(&mut self, global_x: f64, global_y: f64, button: u32) -> bool;
    fn pointer_motion(&mut self, dx: f64, dy: f64) -> bool;
    fn pointer_button(&mut self, button: u32, pressed: bool) -> bool;
    fn pointer_scroll(&mut self, vertical: f64, horizontal: f64) -> bool;
}
