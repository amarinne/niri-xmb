//! Popup surface lifecycle.
use super::*;

impl SurfaceManager {
    pub(super) fn show_panel_surfaces(
        &mut self,
        kind: SurfaceKind,
        outputs: &[String],
        input: PopupInput,
        capture_outside: bool,
    ) -> Result<()> {
        // `capture_outside` is intentionally separate from `input.keyboard`:
        // pointer-only manual capture must still observe an outside press.
        for index in 0..self.state.surfaces.len() {
            if self.state.surfaces[index].kind != kind {
                continue;
            }
            let show = outputs
                .iter()
                .any(|output| output == &self.state.surfaces[index].output);
            if show {
                let remap = self.state.surfaces[index].layer_surface.is_none();
                if remap {
                    self.state.map_panel_surface(index, &self.queue.handle())?;
                }
                let surface = &mut self.state.surfaces[index];
                surface.visible = true;
                surface.input = input;
                surface.capture_outside = capture_outside;
                if remap {
                    // A new layer role needs a fresh configure before the
                    // cached SHM buffer can be attached.
                    surface.configured = false;
                    surface.frame_ready = true;
                    surface.last_damage = None;
                }
                apply_input_region(&self.queue.handle(), &self.state.compositor, surface);
                let Some(layer_surface) = &surface.layer_surface else {
                    continue;
                };
                layer_surface.set_keyboard_interactivity(if input.keyboard {
                    KeyboardInteractivity::Exclusive
                } else {
                    KeyboardInteractivity::None
                });
                layer_surface.commit();
            } else if self.state.surfaces[index].visible
                || self.state.surfaces[index].configured
                || self.state.surfaces[index].layer_surface.is_some()
            {
                let surface = &mut self.state.surfaces[index];
                surface.visible = false;
                surface.input = PopupInput::NONE;
                surface.capture_outside = false;
                surface.input_rect = None;
                surface.configured = false;
                surface.frame_ready = true;
                surface.last_damage = None;
                if self.state.pointer_surface == Some(surface.id) {
                    self.state.pointer_surface = None;
                }
                if self.state.keyboard_surface == Some(surface.id) {
                    self.state.keyboard_surface = None;
                }
                // Dropping the layer role also destroys its wl_surface. Keep
                // the SHM pool and buffers in SurfaceEntry for a cheap remap.
                surface.layer_surface.take();
            }
        }
        // Keep the daemon and buffer pools alive, but destroy hidden popup
        // layer objects. Remapping is asynchronous; the event loop renders
        // after the compositor sends a fresh configure.
        self.queue
            .flush()
            .context("failed to flush popup state to Wayland")?;
        Ok(())
    }
}

impl WaylandState {
    fn map_panel_surface(&mut self, index: usize, qh: &QueueHandle<Self>) -> Result<()> {
        let Some(entry) = self.surfaces.get(index) else {
            return Ok(());
        };
        if matches!(entry.kind, SurfaceKind::Bar(_)) || entry.layer_surface.is_some() {
            return Ok(());
        }
        let output_name = entry.output.clone();
        let output = self
            .outputs
            .values()
            .find(|output| output.name == output_name)
            .map(|output| output.output.clone())
            .with_context(|| format!("popup output {output_name} disappeared"))?;

        let surface = self.compositor.create_surface(qh);
        let layer_surface = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("niri-xmb-popup"),
            Some(&output),
        );
        layer_surface.set_anchor(Anchor::all());
        layer_surface.set_size(0, 0);
        layer_surface.set_exclusive_zone(-1);
        layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer_surface.commit();

        self.surfaces[index].layer_surface = Some(layer_surface);
        Ok(())
    }
}

impl crate::surface_sink::SurfaceSink for SurfaceManager {
    fn surfaces(&self) -> Vec<SurfaceInfo> {
        SurfaceManager::surfaces(self)
    }

    fn popup_has_keyboard_focus(&self) -> bool {
        SurfaceManager::popup_has_keyboard_focus(self)
    }

    fn cursor_restore_available(&self) -> bool {
        SurfaceManager::cursor_restore_available(self)
    }

    fn show_popups(&mut self, outputs: &[String], capture_outside: bool) -> Result<()> {
        SurfaceManager::show_popups(self, outputs, capture_outside)
    }

    fn show_popups_with(
        &mut self,
        outputs: &[String],
        input: PopupInput,
        capture_outside: bool,
    ) -> Result<()> {
        SurfaceManager::show_popups_with(self, outputs, input, capture_outside)
    }

    fn set_popup_input(&mut self, input: PopupInput, capture_outside: bool) -> Result<()> {
        SurfaceManager::set_popup_input(self, input, capture_outside)
    }

    fn set_popup_input_rect(&mut self, surface_id: usize, rect: DamageRect) -> Result<()> {
        SurfaceManager::set_popup_input_rect(self, surface_id, rect)
    }

    fn hide_all_popups(&mut self) -> Result<()> {
        SurfaceManager::hide_all_popups(self)
    }

    fn present(
        &mut self,
        surface_id: usize,
        pixels: &[u8],
        current_damage: Option<DamageRect>,
    ) -> Result<bool> {
        SurfaceManager::present(self, surface_id, pixels, current_damage)
    }

    fn replay_pointer_click(&mut self, global_x: f64, global_y: f64, button: u32) -> bool {
        SurfaceManager::replay_pointer_click(self, global_x, global_y, button)
    }

    fn pointer_motion(&mut self, dx: f64, dy: f64) -> bool {
        SurfaceManager::pointer_motion(self, dx, dy)
    }

    fn pointer_button(&mut self, button: u32, pressed: bool) -> bool {
        SurfaceManager::pointer_button(self, button, pressed)
    }

    fn pointer_scroll(&mut self, vertical: f64, horizontal: f64) -> bool {
        SurfaceManager::pointer_scroll(self, vertical, horizontal)
    }
}
