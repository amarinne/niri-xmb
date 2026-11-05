//! Popup surface lifecycle.
use super::background_effect;
use super::*;
use crate::render::{PopupFrame, popup_visual_rect};

impl SurfaceManager {
    /// Whether the compositor advertised the blur capability.
    pub fn glass_blur_supported(&self) -> bool {
        self.state
            .background_effect
            .as_ref()
            .is_some_and(background_effect::BackgroundEffect::has_blur)
    }

    /// Whether `ext-background-effect-v1` itself is present.
    pub fn glass_background_effect_available(&self) -> bool {
        self.state
            .background_effect
            .as_ref()
            .is_some_and(background_effect::BackgroundEffect::capabilities_seen)
    }

    pub(super) fn show_panel_surfaces(
        &mut self,
        outputs: &[String],
        input: PopupInput,
        capture_outside: bool,
        style: &crate::config::StyleConfig,
        layouts: &HashMap<String, PopupFrame>,
    ) -> Result<()> {
        // `capture_outside` is intentionally separate from `input.keyboard`:
        // pointer-only manual capture must still observe an outside press.
        let compositor_glass = style.compositor_glass();
        self.state.popup_style = style.clone();
        for index in 0..self.state.surfaces.len() {
            if self.state.surfaces[index].kind != SurfaceKind::Popup {
                continue;
            }
            let show = outputs
                .iter()
                .any(|output| output == &self.state.surfaces[index].output);
            if show {
                let remap = self.state.surfaces[index].layer_surface.is_none();
                if remap {
                    let layout = compositor_glass
                        .then(|| layouts.get(&self.state.surfaces[index].output).copied())
                        .flatten();
                    self.state
                        .map_panel_surface(index, &self.queue.handle(), layout)?;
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
                let output = self.state.surfaces[index].output.clone();
                self.state.drop_popup_visual(&output);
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

    /// Move and resize panel-sized visual surfaces to follow the panel.
    ///
    /// Called every time the daemon draws. Layer-shell margins only reflow the
    /// surface, so a drag costs a commit rather than a close and reopen.
    pub fn set_popup_layouts(&mut self, layouts: &HashMap<String, PopupFrame>) -> Result<()> {
        let mut changed = false;
        let mut updates = Vec::new();
        for parent in &self.state.surfaces {
            if parent.kind != SurfaceKind::Popup || !parent.visible {
                continue;
            }
            let Some(visual_id) = parent.visual_id else {
                continue;
            };
            let Some(frame) = layouts.get(&parent.output) else {
                continue;
            };
            let visual_live = self
                .state
                .surfaces
                .iter()
                .any(|surface| surface.id == visual_id);
            if visual_live {
                updates.push((visual_id, *frame));
            }
        }
        let style = self.state.popup_style.clone();
        let qh = self.queue.handle();
        for (visual_id, frame) in updates {
            let (output_width, output_height) = self
                .state
                .surfaces
                .iter()
                .find(|surface| surface.id == visual_id)
                .map_or((1.0, 1.0), |surface| {
                    (
                        surface.output_width.max(1) as f32,
                        surface.output_height.max(1) as f32,
                    )
                });
            let visual = popup_visual_rect(
                frame.panel,
                // The layer surface was sized with the style that was active
                // when it mapped; keep that style's margin for later updates.
                &style,
                output_width,
                output_height,
            );
            let target_width = visual.width.max(1.0).round() as u32;
            let target_height = visual.height.max(1.0).round() as u32;
            let Some(surface) = self
                .state
                .surfaces
                .iter_mut()
                .find(|surface| surface.id == visual_id)
            else {
                continue;
            };
            let moved = surface.view_x != visual.x as f64 || surface.view_y != visual.y as f64;
            let resized = surface.width != target_width || surface.height != target_height;
            let panel_local = [
                frame.panel.x - visual.x,
                frame.panel.y - visual.y,
                frame.panel.width,
                frame.panel.height,
            ];
            let region_changed = surface
                .panel_local
                .is_none_or(|previous| previous != panel_local);
            // A capability event can arrive after the visual surface mapped;
            // create the effect then instead of falling back to a tint with no
            // blur underneath.
            let need_effect = surface.glass_effect.is_none()
                && self
                    .state
                    .background_effect
                    .as_ref()
                    .is_some_and(background_effect::BackgroundEffect::has_blur);
            if !moved && !resized && !region_changed && !need_effect {
                continue;
            }
            surface.view_x = visual.x as f64;
            surface.view_y = visual.y as f64;
            surface.panel_local = Some(panel_local);
            if let Some(layer_surface) = &surface.layer_surface {
                layer_surface.set_anchor(Anchor::TOP | Anchor::LEFT);
                layer_surface.set_size(target_width, target_height);
                layer_surface.set_margin(
                    visual.y.round().max(0.0) as i32,
                    0,
                    0,
                    visual.x.round().max(0.0) as i32,
                );
                let rects = background_effect::rounded_region_rects(
                    crate::render::Rect {
                        x: panel_local[0],
                        y: panel_local[1],
                        width: panel_local[2],
                        height: panel_local[3],
                    },
                    style.panel_radius,
                    target_width,
                    target_height,
                );
                if surface.glass_effect.is_none()
                    && let Some(effect) = self
                        .state
                        .background_effect
                        .as_ref()
                        .and_then(|manager| manager.create(layer_surface.wl_surface(), &qh))
                {
                    background_effect::set_blur_region(
                        &self.state.compositor,
                        &qh,
                        layer_surface.wl_surface(),
                        &effect,
                        &rects,
                    );
                    surface.glass_effect = Some(effect);
                    surface.blur_rects = rects.len();
                } else if let Some(effect) = &surface.glass_effect {
                    background_effect::set_blur_region(
                        &self.state.compositor,
                        &self.queue.handle(),
                        layer_surface.wl_surface(),
                        effect,
                        &rects,
                    );
                    surface.blur_rects = rects.len();
                }
                layer_surface.commit();
                changed = true;
            }
        }
        if changed {
            self.queue.flush().context("failed to flush popup layout")?;
        }
        Ok(())
    }
}

impl WaylandState {
    fn map_panel_surface(
        &mut self,
        index: usize,
        qh: &QueueHandle<Self>,
        layout: Option<PopupFrame>,
    ) -> Result<()> {
        let Some(entry) = self.surfaces.get(index) else {
            return Ok(());
        };
        if matches!(entry.kind, SurfaceKind::Bar(_)) || entry.layer_surface.is_some() {
            return Ok(());
        }
        let output_name = entry.output.clone();
        let parent_id = entry.id;
        let compositor_glass = layout.is_some();
        let output = self
            .outputs
            .values()
            .find(|output| output.name == output_name)
            .map(|output| output.output.clone())
            .with_context(|| format!("popup output {output_name} disappeared"))?;

        // Create the visual surface first so the transparent input surface is
        // mapped above it and can draw the drag ghost over the panel.
        let visual_id = match layout {
            Some(frame) => {
                Some(self.map_popup_visual(qh, &output, &output_name, parent_id, frame)?)
            }
            None => None,
        };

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

        let entry = &mut self.surfaces[index];
        entry.layer_surface = Some(layer_surface);
        entry.visual_id = visual_id;
        entry.view_x = 0.0;
        entry.view_y = 0.0;
        if compositor_glass && let Some(frame) = layout {
            tracing::debug!(
                target: "niri_xmb::glass",
                output = %output_name,
                surface_width = frame.visual.width.round() as u32,
                surface_height = frame.visual.height.round() as u32,
                region_rects = self
                    .surfaces
                    .iter()
                    .find(|surface| surface.id == visual_id.unwrap_or(0))
                    .map_or(0, |surface| surface.blur_rects),
                backend = "compositor",
                "glass popup shown"
            );
        } else {
            tracing::debug!(
                target: "niri_xmb::glass",
                output = %output_name,
                backend = "full-output",
                "glass popup shown"
            );
        }
        Ok(())
    }

    /// Create or remap the panel-sized visual surface for a popup.
    fn map_popup_visual(
        &mut self,
        qh: &QueueHandle<Self>,
        output: &wl_output::WlOutput,
        output_name: &str,
        parent_id: usize,
        frame: PopupFrame,
    ) -> Result<usize> {
        let width = frame.visual.width.max(1.0).round() as u32;
        let height = frame.visual.height.max(1.0).round() as u32;
        let panel_local = [
            frame.panel.x - frame.visual.x,
            frame.panel.y - frame.visual.y,
            frame.panel.width,
            frame.panel.height,
        ];
        let rects = background_effect::rounded_region_rects(
            crate::render::Rect {
                x: panel_local[0],
                y: panel_local[1],
                width: panel_local[2],
                height: panel_local[3],
            },
            self.popup_style.panel_radius,
            width,
            height,
        );
        let (output_x, output_y, output_width, output_height, scale_factor) = self
            .surfaces
            .iter()
            .find(|surface| surface.id == parent_id)
            .map_or((0, 0, 0, 0, 1), |parent| {
                (
                    parent.output_x,
                    parent.output_y,
                    parent.output_width,
                    parent.output_height,
                    parent.scale_factor,
                )
            });
        let existing = self
            .surfaces
            .iter()
            .position(|surface| surface.visual_of == Some(parent_id));
        let id = existing.map_or(self.next_surface_id, |index| self.surfaces[index].id);
        if existing.is_none() {
            self.next_surface_id += 1;
        }

        let surface = self.compositor.create_surface(qh);
        let layer_surface = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("niri-xmb-popup-visual"),
            Some(output),
        );
        layer_surface.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer_surface.set_size(width, height);
        layer_surface.set_margin(
            frame.visual.y.round().max(0.0) as i32,
            0,
            0,
            frame.visual.x.round().max(0.0) as i32,
        );
        layer_surface.set_exclusive_zone(-1);
        layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
        let input_region = self.compositor.wl_compositor().create_region(qh, ());
        layer_surface
            .wl_surface()
            .set_input_region(Some(&input_region));
        input_region.destroy();
        let glass_effect = self
            .background_effect
            .as_ref()
            .and_then(|effect| effect.create(layer_surface.wl_surface(), qh));
        if let Some(effect) = &glass_effect {
            background_effect::set_blur_region(
                &self.compositor,
                qh,
                layer_surface.wl_surface(),
                effect,
                &rects,
            );
        }
        layer_surface.commit();

        let entry_index = if let Some(index) = existing {
            index
        } else {
            let Ok(pool) = SlotPool::new(8 * 1024 * 1024, &self.shm) else {
                return Ok(id);
            };
            self.surfaces.push(SurfaceEntry {
                id,
                kind: SurfaceKind::PopupVisual(parent_id),
                output: output_name.to_owned(),
                output_x,
                output_y,
                output_width,
                output_height,
                layer_surface: None,
                pool,
                width: 0,
                height: 0,
                configured: false,
                visible: true,
                input: PopupInput::NONE,
                capture_outside: false,
                input_rect: None,
                frame_ready: true,
                buffers: Vec::new(),
                last_damage: None,
                scale_factor,
                needs_full_redraw: true,
                view_x: 0.0,
                view_y: 0.0,
                visual_of: Some(parent_id),
                visual_id: None,
                glass_effect: None,
                blur_rects: 0,
                pending_feedback: None,
                presented: 0,
                discarded: 0,
                last_presented_ns: None,
                max_gap_ns: 0,
                panel_local: None,
            });
            self.surfaces.len() - 1
        };
        let entry = &mut self.surfaces[entry_index];
        entry.layer_surface = Some(layer_surface);
        entry.glass_effect = glass_effect;
        entry.blur_rects = rects.len();
        entry.width = width;
        entry.height = height;
        entry.configured = false;
        entry.visible = true;
        entry.view_x = frame.visual.x as f64;
        entry.view_y = frame.visual.y as f64;
        entry.panel_local = Some(panel_local);
        entry.needs_full_redraw = true;
        entry.last_damage = None;
        entry.buffers.clear();
        Ok(id)
    }

    fn drop_popup_visual(&mut self, output: &str) {
        let visual_id = self
            .surfaces
            .iter()
            .find(|surface| surface.output == output && surface.kind == SurfaceKind::Popup)
            .and_then(|surface| surface.visual_id);
        let Some(visual_id) = visual_id else {
            return;
        };
        if let Some(visual) = self
            .surfaces
            .iter_mut()
            .find(|surface| surface.id == visual_id)
        {
            tracing::debug!(
                target: "niri_xmb::glass",
                output = %output,
                presented = visual.presented,
                discarded = visual.discarded,
                max_gap_ms = visual.max_gap_ns as f64 / 1e6,
                region_rects = visual.blur_rects,
                "glass presentation summary"
            );
            visual.visible = false;
            visual.configured = false;
            visual.pending_feedback = None;
            visual.glass_effect.take();
            visual.layer_surface.take();
            visual.buffers.clear();
        }
        if let Some(parent) = self
            .surfaces
            .iter_mut()
            .find(|surface| surface.output == output && surface.kind == SurfaceKind::Popup)
        {
            parent.visual_id = None;
        }
    }
}
