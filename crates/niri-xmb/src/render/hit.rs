use super::Renderer;
use super::geometry::{Rect, damage_for_rect};
use crate::model::{OutputModel, WindowSlot, WorkspaceModel};
use crate::surface::{DamageRect, SurfaceInfo};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub enum HitTarget {
    Panel,
    Workspace {
        workspace_id: u64,
    },
    /// The gap between two workspace rows, or the space above the first row.
    WorkspaceInsert {
        output: String,
        index: usize,
    },
    Canvas {
        workspace_id: u64,
        rect: Rect,
    },
    Window {
        workspace_id: u64,
        window_id: u64,
        rect: Rect,
        canvas: Option<Rect>,
    },
}

#[derive(Debug, Clone)]
pub struct HitZone {
    pub rect: Rect,
    pub target: HitTarget,
}

impl HitZone {
    pub(super) fn translate(&mut self, dx: f32, dy: f32) {
        self.rect.x += dx;
        self.rect.y += dy;
        match &mut self.target {
            HitTarget::Canvas { rect, .. } => {
                rect.x += dx;
                rect.y += dy;
            }
            HitTarget::Window { rect, canvas, .. } => {
                rect.x += dx;
                rect.y += dy;
                if let Some(canvas) = canvas {
                    canvas.x += dx;
                    canvas.y += dy;
                }
            }
            HitTarget::Panel | HitTarget::Workspace { .. } | HitTarget::WorkspaceInsert { .. } => {}
        }
    }
}

/// A gap between workspace rows where a release inserts a new workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertVisual {
    pub output: String,
    /// 1-based insertion slot.
    pub index: usize,
}

#[derive(Debug, Clone)]
pub struct DragVisual {
    pub window_id: u64,
    pub app_id: String,
    pub global_x: f64,
    pub global_y: f64,
    /// Workspace the drop would land on, highlighted while the pointer is
    /// over it.
    pub target_workspace: Option<u64>,
    /// New-workspace gap under the pointer, drawn as an insertion line.
    pub insert: Option<InsertVisual>,
    /// The planner rejects a release here; the ghost says so before the
    /// release rather than after.
    pub invalid: bool,
}

#[derive(Debug, Clone)]
pub struct SelectionVisual {
    pub output: String,
    pub workspace_id: u64,
    pub window_id: Option<u64>,
    /// Staged window id per workspace, for workspaces the popup session has
    /// already visited. Ids survive a window reorder. Absent or missing ids
    /// fall back to the workspace's own active window.
    pub anchors: HashMap<u64, u64>,
}

impl SelectionVisual {
    /// Index that should sit on the focal column for `workspace`.
    pub fn anchor(&self, workspace: &WorkspaceModel) -> usize {
        match self.anchors.get(&workspace.id) {
            Some(staged) => workspace
                .windows()
                .position(|window| window.id == *staged)
                .unwrap_or_else(|| workspace.active_index()),
            _ => workspace.active_index(),
        }
    }

    pub fn anchor_slot(&self, workspace: &WorkspaceModel) -> WindowSlot {
        workspace
            .window_slot_at(self.anchor(workspace))
            .unwrap_or_else(|| workspace.active_slot())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HoverTarget {
    Workspace(u64),
    Window(u64),
}

pub(super) fn push_insert_zone(
    zones: &mut Vec<HitZone>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    output: &OutputModel,
    index: usize,
) {
    if width <= 0.0 || height <= 0.5 {
        return;
    }
    zones.push(HitZone {
        rect: Rect {
            x,
            y,
            width,
            height,
        },
        target: HitTarget::WorkspaceInsert {
            output: output.name.clone(),
            index,
        },
    });
}

impl Renderer {
    pub fn hit_test(&self, surface_id: usize, x: f64, y: f64) -> Option<&HitTarget> {
        self.hit_zones
            .get(&surface_id)?
            .iter()
            .rev()
            .find(|zone| zone.rect.contains(x, y))
            .map(|zone| &zone.target)
    }

    /// Every hit zone from the last render of `surface_id`, in paint order.
    ///
    /// The preview needs the whole set to translate panel-local clicks into
    /// workspace/window targets; the daemon only needs the single hit.
    pub fn hit_zones(&self, surface_id: usize) -> &[HitZone] {
        self.hit_zones
            .get(&surface_id)
            .map_or(&[], std::vec::Vec::as_slice)
    }

    /// Workspace under the pointer on a bar or popup canvas.
    ///
    /// A bar window icon belongs to its workspace too. Wheel navigation uses
    /// this id as its gesture start, so scrolling an icon and scrolling the
    /// empty part of the same workspace cell have the same target.
    pub fn workspace_at(&self, surface_id: usize, x: f64, y: f64) -> Option<u64> {
        match self.hit_test(surface_id, x, y)? {
            HitTarget::Workspace { workspace_id, .. }
            | HitTarget::Canvas { workspace_id, .. }
            | HitTarget::Window { workspace_id, .. } => Some(*workspace_id),
            HitTarget::WorkspaceInsert { .. } | HitTarget::Panel => None,
        }
    }
    pub fn panel_input_rect(
        &self,
        surface_id: usize,
        width: u32,
        height: u32,
    ) -> Option<DamageRect> {
        let panel = self
            .hit_zones
            .get(&surface_id)?
            .iter()
            .find_map(|zone| matches!(zone.target, HitTarget::Panel).then_some(zone.rect))?;
        damage_for_rect(panel, 0.0, width, height)
    }

    /// Return true when a point is inside the configured inset from the panel
    /// edge. Content zones are deliberately excluded by the caller.
    pub fn panel_grab_hit(&self, surface_id: usize, x: f64, y: f64, inset: f64) -> bool {
        if inset <= 0.0 {
            return false;
        }
        self.hit_zones
            .get(&surface_id)
            .into_iter()
            .flat_map(|zones| zones.iter())
            .find_map(|zone| {
                if !matches!(zone.target, HitTarget::Panel) || !zone.rect.contains(x, y) {
                    return None;
                }
                let edge = (x - zone.rect.x as f64)
                    .min(zone.rect.x as f64 + zone.rect.width as f64 - x)
                    .min(
                        (y - zone.rect.y as f64)
                            .min(zone.rect.y as f64 + zone.rect.height as f64 - y),
                    );
                Some(edge <= inset)
            })
            .unwrap_or(false)
    }

    pub fn update_hover(&mut self, surface_id: usize, x: f64, y: f64) -> bool {
        let target = self
            .hit_test(surface_id, x, y)
            .and_then(|target| match target {
                HitTarget::Workspace { workspace_id, .. }
                | HitTarget::Canvas { workspace_id, .. } => {
                    Some(HoverTarget::Workspace(*workspace_id))
                }
                HitTarget::Window { window_id, .. } => Some(HoverTarget::Window(*window_id)),
                HitTarget::WorkspaceInsert { .. } | HitTarget::Panel => None,
            });
        let changed = self.hovered_surface != Some(surface_id) || self.hovered_target != target;
        self.hovered_surface = Some(surface_id);
        self.hovered_target = target;
        changed
    }

    pub fn clear_hover(&mut self, surface_id: usize) -> bool {
        if self.hovered_surface != Some(surface_id) {
            return false;
        }
        let changed = self.hovered_target.is_some();
        self.hovered_surface = None;
        self.hovered_target = None;
        changed
    }

    pub(super) fn workspace_hovered(&self, workspace_id: u64) -> bool {
        self.hovered_surface == self.render_surface
            && self.hovered_target == Some(HoverTarget::Workspace(workspace_id))
    }

    pub(super) fn window_hovered(&self, window_id: u64) -> bool {
        self.hovered_surface == self.render_surface
            && self.hovered_target == Some(HoverTarget::Window(window_id))
    }

    /// Hover checks for the global animation pass, which runs before any
    /// individual surface sets `render_surface`.
    pub(super) fn active_workspace_hovered(&self, workspace_id: u64) -> bool {
        self.hovered_surface.is_some()
            && self.hovered_target == Some(HoverTarget::Workspace(workspace_id))
    }

    pub(super) fn active_window_hovered(&self, window_id: u64) -> bool {
        self.hovered_surface.is_some()
            && self.hovered_target == Some(HoverTarget::Window(window_id))
    }

    pub fn hit_test_global<'a>(
        &'a self,
        surfaces: &'a [SurfaceInfo],
        global_x: f64,
        global_y: f64,
    ) -> Option<(&'a SurfaceInfo, &'a HitTarget, f64, f64)> {
        for surface in surfaces.iter().rev() {
            if !surface.configured {
                continue;
            }
            let local_x = global_x - surface.global_x;
            let local_y = global_y - surface.global_y;
            if local_x < 0.0
                || local_y < 0.0
                || local_x >= surface.width as f64
                || local_y >= surface.height as f64
            {
                continue;
            }
            if let Some(target) = self.hit_test(surface.id, local_x, local_y) {
                return Some((surface, target, local_x, local_y));
            }
        }
        None
    }
}
