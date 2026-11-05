//! Popup and bar rendering, plus the hit zones the daemon and the studio
//! preview use to translate clicks.

mod bar;
mod canvas;
mod geometry;
mod hit;
mod icon;
mod label;
mod popup;
#[cfg(test)]
mod tests;

pub use geometry::Rect;
pub use hit::{DragVisual, HitTarget, HitZone, InsertVisual, SelectionVisual};

use crate::anim::{Animator, Timing};
use crate::config::Config;
use crate::icons::IconCache;
use crate::model::Snapshot;
use crate::surface::{DamageRect, SurfaceInfo, SurfaceKind};
use crate::text::TextRenderer;
use geometry::{clear_damage, damage_for_rect};
use hit::HoverTarget;
use icon::IconMetrics;
use std::collections::HashMap;
use tiny_skia::Pixmap;

pub struct RenderedFrame<'a> {
    pub pixels: &'a [u8],
    pub damage: Option<DamageRect>,
}

pub struct Renderer {
    text: TextRenderer,
    backdrops: HashMap<String, crate::glass::Backdrop>,
    glass: HashMap<String, crate::glass::Glass>,
    glass_ink: Option<[tiny_skia::Color; 2]>,
    icons: IconCache,
    hit_zones: HashMap<usize, Vec<HitZone>>,
    popup_origins: HashMap<String, (f32, f32)>,
    /// Session-only manual offsets, keyed by the output hosting the popup.
    popup_offsets: HashMap<String, (f32, f32)>,
    hovered_surface: Option<usize>,
    hovered_target: Option<HoverTarget>,
    render_surface: Option<usize>,
    /// Device pixels per logical pixel for the surface being rendered.
    /// Layout stays in logical units; this is what maps it onto the buffer.
    render_scale: f32,
    panel_input_active: bool,
    /// The window being dragged and where it would land, for the surface
    /// being rendered. Layout code reads these instead of taking another
    /// parameter through every draw call.
    drag_source: Option<u64>,
    drag_target_workspace: Option<u64>,
    drag_insert: Option<InsertVisual>,
    drag_invalid: bool,
    anim: Animator,
    /// Scratch buffers and damage history belong to one Wayland surface.
    ///
    /// Bars and popups normally have different sizes. Sharing one canvas made
    /// the render loop replace that canvas each time it crossed a surface-size
    /// boundary, which was especially expensive during popup animation.
    surfaces: HashMap<usize, SurfaceRenderState>,
    /// Surfaces already presented blank, so they can be skipped.
    blanked: std::collections::HashSet<usize>,
}

#[derive(Default)]
struct SurfaceRenderState {
    canvas: Option<Pixmap>,
    layer: Option<Pixmap>,
    canvas_damage: Option<DamageRect>,
    bar_key: Option<BarRenderKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BarRenderKey {
    generation: u64,
    width: u32,
    height: u32,
    scale: u32,
    hover: Option<HoverTarget>,
    drag: Option<DragRenderKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DragRenderKey {
    window_id: u64,
    x_bits: u64,
    y_bits: u64,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            text: TextRenderer::new(),
            backdrops: HashMap::new(),
            glass: HashMap::new(),
            glass_ink: None,
            icons: IconCache::new(),
            hit_zones: HashMap::new(),
            popup_origins: HashMap::new(),
            popup_offsets: HashMap::new(),
            hovered_surface: None,
            hovered_target: None,
            render_surface: None,
            render_scale: 1.0,
            panel_input_active: false,
            drag_source: None,
            drag_target_workspace: None,
            drag_insert: None,
            drag_invalid: false,
            anim: Animator::new(),
            surfaces: HashMap::new(),
            blanked: std::collections::HashSet::new(),
        }
    }

    /// Replace an approved background frame. Revisions invalidate material tiles.
    pub fn set_backdrop(&mut self, output: String, backdrop: crate::glass::Backdrop) {
        self.backdrops.insert(output, backdrop);
    }

    pub fn remembered_ink(&self) -> HashMap<String, bool> {
        self.glass
            .iter()
            .filter_map(|(output, glass)| glass.remembered_ink().map(|ink| (output.clone(), ink)))
            .collect()
    }
    pub fn restore_ink(&mut self, remembered: HashMap<String, bool>) {
        for (output, ink) in remembered {
            self.glass.entry(output).or_default().restore_ink(ink);
        }
    }

    pub fn clear_backdrop(&mut self, output: &str) -> bool {
        if let Some(glass) = self.glass.get_mut(output) {
            glass.clear_pixels();
        }
        self.backdrops.remove(output).is_some()
    }

    pub fn clear_backdrops(&mut self) -> bool {
        let changed = !self.backdrops.is_empty();
        self.backdrops.clear();
        for glass in self.glass.values_mut() {
            glass.clear_pixels();
        }
        changed
    }

    /// Sum of tile-rebuild work across outputs, for the daemon log and bench.
    pub fn glass_stats(&self) -> crate::glass::Stats {
        let mut total = crate::glass::Stats::default();
        for glass in self.glass.values() {
            let stats = glass.stats();
            total.builds += stats.builds;
            total.total += stats.total;
            total.last = total.last.max(stats.last);
        }
        total
    }

    pub(super) fn ink(&self, color: crate::draw::StyleColor) -> tiny_skia::Color {
        self.glass_ink.map_or_else(|| color.get(), |ink| ink[0])
    }

    pub(super) fn secondary_ink(&self, color: crate::draw::StyleColor) -> tiny_skia::Color {
        self.glass_ink.map_or_else(|| color.get(), |ink| ink[1])
    }

    /// Set whether the popup is in an input-owning mode. Returns true when a
    /// redraw is needed to update the panel border.
    pub fn set_panel_input_active(&mut self, active: bool) -> bool {
        if self.panel_input_active == active {
            return false;
        }
        self.panel_input_active = active;
        true
    }

    /// Recompute every animation target from current state and advance the
    /// clock. Returns true while anything is still moving, which the caller
    /// uses to keep redrawing.
    ///
    /// Targets are derived here rather than during drawing so that rendering
    /// stays a pure function of animation state.
    pub fn update_animations(
        &mut self,
        snapshot: &Snapshot,
        config: &Config,
        selection: Option<&SelectionVisual>,
        open_outputs: &std::collections::HashSet<String>,
    ) -> bool {
        self.anim.begin_sync();
        for output in snapshot.outputs.keys() {
            self.anim
                .set_panel_open(output, open_outputs.contains(output));
        }
        // A popup surface can outlive its output in the snapshot; keep any
        // panel that is still open so it does not vanish mid-transition.
        for output in open_outputs {
            self.anim.set_panel_open(output, true);
        }

        let metrics = IconMetrics::new(config);
        for output in snapshot.outputs.values() {
            let workspace_step = metrics.workspace_step(output);
            let selected = selection.filter(|selection| selection.output == output.name);
            // A canvas the selection is not on still centres something useful:
            // its own active workspace.
            let mut focal_row = output
                .workspaces
                .iter()
                .position(|workspace| workspace.active || workspace.focused)
                .unwrap_or(0);
            for (index, workspace) in output.workspaces.iter().enumerate() {
                let is_selected =
                    selected.is_some_and(|selection| selection.workspace_id == workspace.id);
                let emphasized = is_selected
                    || self.workspace_hovered(workspace.id)
                    || workspace.active
                    || workspace.focused;
                self.anim.set_workspace_emphasis(workspace.id, emphasized);
                if is_selected {
                    focal_row = index;
                }

                // Which window this row parks on the focal column. For the
                // selected row that is the selection; for every other row its
                // own staged-or-active window. Each row keeps its own track, so
                // becoming selected does not change where the row already sits.
                let mut focal_slot = selected
                    .map(|selection| selection.anchor_slot(workspace))
                    .unwrap_or_else(|| workspace.active_slot());
                for window in workspace.windows() {
                    let focused = selected
                        .and_then(|selection| selection.window_id)
                        .is_some_and(|id| id == window.id);
                    self.anim
                        .set_window_emphasis(window.id, focused || self.window_hovered(window.id));
                    if is_selected && focused {
                        focal_slot = workspace.window_slot(window.id).unwrap_or(focal_slot);
                    }
                }
                for (column, rows) in workspace.columns.values().enumerate() {
                    for (row, window) in rows.values().enumerate() {
                        self.anim.set_window_slot(
                            window.id,
                            workspace.id,
                            column as f32 * metrics.column_step,
                            row as f32 * metrics.stack_step,
                        );
                    }
                }
                for (index, window) in workspace.floating.iter().enumerate() {
                    self.anim.set_window_slot(
                        window.id,
                        workspace.id,
                        (workspace.columns.len() + index) as f32 * metrics.column_step,
                        0.0,
                    );
                }
                self.anim
                    .set_row_scroll(workspace.id, focal_slot.column as f32 * metrics.column_step);
                self.anim
                    .set_stack_scroll(workspace.id, focal_slot.row as f32 * metrics.stack_step);
            }
            self.anim
                .set_column_scroll(&output.name, focal_row as f32 * workspace_step);
        }
        self.anim.retain_scrolls(
            |output| snapshot.outputs.contains_key(output),
            |workspace| snapshot.workspace(workspace).is_some(),
        );
        self.anim.retain_slots(|window| {
            snapshot
                .outputs
                .values()
                .flat_map(|output| output.workspaces.iter())
                .any(|workspace| workspace.windows().any(|w| w.id == window))
        });
        let mut moving = self.anim.tick(Timing::from_config(&config.animation));
        for glass in self.glass.values_mut() {
            moving |= glass.advance(self.anim.frame_delta(), config.animation.enabled);
        }
        moving
    }

    pub fn set_popup_cursor_origin(&mut self, output: &str, x: f64, y: f64) {
        self.popup_origins
            .insert(output.to_string(), (x as f32, y as f32));
    }

    /// Move a popup by a pointer delta. Offsets live only in this renderer and
    /// are cleared when the panel session ends; config placement remains the
    /// source of truth for the next session.
    pub fn move_popup(&mut self, output: &str, dx: f64, dy: f64) -> bool {
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        let offset = self.popup_offsets.entry(output.to_owned()).or_default();
        offset.0 += dx as f32;
        offset.1 += dy as f32;
        true
    }

    pub fn clear_popup_offsets(&mut self) {
        self.popup_offsets.clear();
    }

    /// Drop render state for surfaces that are no longer visible.
    ///
    /// Popup canvases are output-sized. A follow-active popup can visit many
    /// outputs during one daemon lifetime, so retaining every old canvas would
    /// turn the per-surface CPU fix into steady memory growth.
    pub fn retain_surfaces(&mut self, surfaces: &[SurfaceInfo]) {
        let live = surfaces
            .iter()
            .map(|surface| surface.id)
            .collect::<std::collections::HashSet<_>>();
        self.backdrops.retain(|output, _| {
            surfaces
                .iter()
                .any(|s| s.output == *output && s.kind == SurfaceKind::Popup)
        });
        for (output, glass) in &mut self.glass {
            if !surfaces
                .iter()
                .any(|s| s.output == *output && s.kind == SurfaceKind::Popup)
            {
                glass.clear_pixels();
            }
        }
        self.surfaces.retain(|id, _| live.contains(id));
        self.hit_zones.retain(|id, _| live.contains(id));
        self.blanked.retain(|id| live.contains(id));
    }

    /// Render `surface`, returning its pixels, or `None` when there is nothing
    /// new to present.
    ///
    /// A popup layer surface spans its whole output, so a naive implementation
    /// allocates, clears, and uploads a full-screen buffer every frame for
    /// every monitor — including monitors showing no popup at all. Both are
    /// avoided here: the scratch pixmap is reused across frames, and a surface
    /// that is blank and was already blank last frame is skipped entirely.
    pub fn render(
        &mut self,
        surface: &SurfaceInfo,
        snapshot: &Snapshot,
        config: &Config,
        drag: Option<&DragVisual>,
        selection: Option<&SelectionVisual>,
    ) -> Option<RenderedFrame<'_>> {
        let (width, height) = (surface.width.max(1), surface.height.max(1));
        // The compositor is told this scale via set_buffer_scale, so the
        // buffer must be this many device pixels per logical pixel.
        let scale = surface.scale_factor.max(1) as u32;
        self.render_scale = scale as f32;
        let (device_width, device_height) = (width * scale, height * scale);
        if surface.kind == SurfaceKind::Popup
            && let Some(backdrop) = self.backdrops.get_mut(&surface.output)
            && (backdrop.pixels.width() != device_width
                || backdrop.pixels.height() != device_height)
        {
            let mut resized = Pixmap::new(device_width, device_height)?;
            resized.draw_pixmap(
                0,
                0,
                backdrop.pixels.as_ref().as_ref(),
                &tiny_skia::PixmapPaint {
                    quality: tiny_skia::FilterQuality::Bilinear,
                    ..Default::default()
                },
                tiny_skia::Transform::from_scale(
                    device_width as f32 / backdrop.pixels.width() as f32,
                    device_height as f32 / backdrop.pixels.height() as f32,
                ),
                None,
            );
            backdrop.pixels = std::sync::Arc::new(resized);
        }
        let bar_key = matches!(surface.kind, SurfaceKind::Bar(_)).then(|| BarRenderKey {
            generation: snapshot.generation,
            width,
            height,
            scale,
            hover: (self.hovered_surface == Some(surface.id))
                .then_some(self.hovered_target)
                .flatten(),
            drag: drag.map(|drag| DragRenderKey {
                window_id: drag.window_id,
                x_bits: drag.global_x.to_bits(),
                y_bits: drag.global_y.to_bits(),
            }),
        });
        if let Some(key) = bar_key
            && !surface.needs_full_redraw
            && self
                .surfaces
                .get(&surface.id)
                .is_some_and(|state| state.bar_key == Some(key))
        {
            // Popup animation marks the controller dirty every frame. A bar
            // whose model, hover, size, and drag state did not change has no
            // reason to join that work.
            return None;
        }
        let progress = match surface.kind {
            SurfaceKind::Bar(_) => 1.0,
            SurfaceKind::Popup => self.anim.panel(&surface.output),
        };
        let blank = progress <= 0.004 && drag.is_none();
        if blank && !surface.needs_full_redraw && !self.blanked.insert(surface.id) {
            // Already cleared on a previous frame; nothing to upload.
            return None;
        }
        if !blank {
            self.blanked.remove(&surface.id);
        }

        let mut state = self.surfaces.remove(&surface.id).unwrap_or_default();
        let reusable = state.canvas.as_ref().is_some_and(|pixmap| {
            pixmap.width() == device_width && pixmap.height() == device_height
        });
        if !reusable {
            state.canvas = Pixmap::new(device_width, device_height);
            state.canvas_damage = None;
        }
        let Some(mut pixmap) = state.canvas.take() else {
            self.surfaces.insert(surface.id, state);
            return None;
        };
        if let Some(previous) = state.canvas_damage.take() {
            clear_damage(&mut pixmap, previous);
        }
        self.render_surface = Some(surface.id);
        self.glass_ink = None;
        self.drag_source = drag.map(|drag| drag.window_id);
        self.drag_target_workspace = drag.and_then(|drag| drag.target_workspace);
        self.drag_insert = drag.and_then(|drag| drag.insert.clone());
        self.drag_invalid = drag.is_some_and(|drag| drag.invalid);
        let mut zones = Vec::new();
        let mut damage = None;

        match surface.kind {
            SurfaceKind::Bar(index) => {
                if let (Some(bar), Some(output)) = (
                    config.bars.get(index),
                    snapshot.outputs.get(&surface.output),
                ) {
                    self.render_bar(&mut pixmap, output, bar, config, &mut zones);
                    damage = Some(DamageRect {
                        x: 0,
                        y: 0,
                        width: device_width,
                        height: device_height,
                    });
                }
            }
            SurfaceKind::Popup => {
                if progress > 0.004 {
                    let panel = self.render_popup_layer(
                        &mut pixmap,
                        &mut state.layer,
                        &surface.output,
                        snapshot,
                        config,
                        selection,
                        progress,
                        &mut zones,
                    );
                    damage = panel.and_then(|panel| {
                        let padding =
                            config.style.shadow_spread + config.style.shadow_offset.abs() + 4.0;
                        let device_panel = Rect {
                            x: panel.x * self.render_scale,
                            y: panel.y * self.render_scale,
                            width: panel.width * self.render_scale,
                            height: panel.height * self.render_scale,
                        };
                        damage_for_rect(
                            device_panel,
                            padding * self.render_scale,
                            device_width,
                            device_height,
                        )
                    });
                }
            }
        }

        if let Some(drag) = drag
            && let Some(rect) = self.render_drag_ghost(&mut pixmap, surface, drag, config)
            && let Some(ghost) = {
                let device_rect = Rect {
                    x: rect.x * self.render_scale,
                    y: rect.y * self.render_scale,
                    width: rect.width * self.render_scale,
                    height: rect.height * self.render_scale,
                };
                damage_for_rect(
                    device_rect,
                    6.0 * self.render_scale,
                    device_width,
                    device_height,
                )
            }
        {
            damage = Some(damage.map_or(ghost, |current| current.union(ghost)));
        }
        self.hit_zones.insert(surface.id, zones);
        state.canvas_damage = damage;
        state.canvas = Some(pixmap);
        state.bar_key = bar_key;
        self.surfaces.insert(surface.id, state);
        self.surfaces
            .get(&surface.id)?
            .canvas
            .as_ref()
            .map(|pixmap| RenderedFrame {
                pixels: pixmap.data(),
                damage,
            })
    }
}
