//! Offline popup rendering for the config studio.
//!
//! The preview is not a mock: it drives the same [`Renderer`] the daemon uses,
//! with the config the editor is currently showing and the daemon's live
//! snapshot. The returned bitmap and hit zones are therefore pixel-identical
//! to the real panel, including icon lookup, titles, combined-output layout,
//! hover emphasis, and selection emphasis.

use crate::config::Config;
use crate::model::Snapshot;
use crate::render::{HitTarget, Rect, Renderer, SelectionVisual};
use crate::surface::{SurfaceInfo, SurfaceKind};
use crate::wire::SnapshotJson;
use serde_json::Value;
use std::collections::HashMap;

/// Which window the preview parks on the focal column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewSelection {
    pub output: String,
    pub workspace_id: u64,
    pub window_id: Option<u64>,
}

/// What sits under a point in a rendered [`PreviewFrame`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewTarget {
    Panel,
    Canvas { workspace_id: u64 },
    Workspace { workspace_id: u64 },
    Window { workspace_id: u64, window_id: u64 },
}

#[derive(Debug, Clone)]
pub struct PreviewZone {
    /// Panel-local logical pixels, relative to the cropped bitmap.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub target: PreviewTarget,
}

#[derive(Debug, Clone)]
pub struct PreviewFrame {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA, ready for `egui::ColorImage::from_rgba_premultiplied`.
    pub rgba: Vec<u8>,
    pub zones: Vec<PreviewZone>,
}

/// Topmost zone under a point in preview-bitmap coordinates.
///
/// Zones use half-open bounds: the left and top edges belong to the zone, the
/// right and bottom edges belong to the next one.
fn target_at(zones: &[PreviewZone], x: f32, y: f32) -> Option<&PreviewTarget> {
    zones
        .iter()
        .rev()
        .find(|zone| {
            Rect {
                x: zone.x,
                y: zone.y,
                width: zone.width,
                height: zone.height,
            }
            .contains(f64::from(x), f64::from(y))
        })
        .map(|zone| &zone.target)
}

impl PreviewFrame {
    /// Topmost zone under a point in preview-bitmap coordinates.
    pub fn target_at(&self, x: f32, y: f32) -> Option<&PreviewTarget> {
        target_at(&self.zones, x, y)
    }
}

/// Persistent renderer + crop state for one preview surface.
pub struct PopupPreview {
    renderer: Renderer,
    surface_id: usize,
    crop_x: f32,
    crop_y: f32,
    zones: Vec<PreviewZone>,
    hover: Option<PreviewTarget>,
    sample_backdrops: HashMap<String, (u32, u32)>,
    scale: u32,
}

impl Default for PopupPreview {
    fn default() -> Self {
        Self::new()
    }
}

impl PopupPreview {
    pub fn new() -> Self {
        Self {
            renderer: Renderer::new(),
            surface_id: usize::MAX,
            crop_x: 0.0,
            crop_y: 0.0,
            zones: Vec::new(),
            hover: None,
            sample_backdrops: HashMap::new(),
            scale: 1,
        }
    }

    /// Render at a HiDPI buffer scale; the daemon gets this from the output.
    pub fn set_scale(&mut self, scale: u32) {
        self.scale = scale.max(1);
    }

    /// A deterministic image for optical-material review when no desktop is captured.
    pub fn set_sample_backdrop(&mut self, output: &str, width: u32, height: u32) {
        if self.sample_backdrops.get(output) == Some(&(width, height)) {
            return;
        }
        let Some(mut pixels) = tiny_skia::Pixmap::new(width, height) else {
            return;
        };
        for y in 0..height {
            for x in 0..width {
                let u = x as f32 / width as f32;
                let v = y as f32 / height as f32;
                let wave = (u * 15.0 + v * 8.0).sin() * 0.5 + 0.5;
                let c = [0.1 + 0.5 * wave, 0.18 + 0.5 * v, 0.35 + 0.45 * (1.0 - u)];
                pixels.pixels_mut()[(y * width + x) as usize] =
                    tiny_skia::PremultipliedColorU8::from_rgba(
                        (c[0] * 255.0) as u8,
                        (c[1] * 255.0) as u8,
                        (c[2] * 255.0) as u8,
                        255,
                    )
                    .unwrap();
            }
        }
        self.renderer.set_backdrop(
            output.to_owned(),
            crate::glass::Backdrop {
                pixels: std::sync::Arc::new(pixels),
                revision: 1,
                resolution: 1.0,
            },
        );
        self.sample_backdrops
            .insert(output.to_owned(), (width, height));
    }

    /// Supply the studio scene to the same optical renderer as the daemon.
    pub fn set_backdrop(&mut self, output: String, backdrop: crate::glass::Backdrop) {
        self.renderer.set_backdrop(output, backdrop);
    }

    /// Accumulated optical-material tile cost, for the bench and daemon log.
    pub fn glass_stats(&self) -> crate::glass::Stats {
        self.renderer.glass_stats()
    }

    /// Match the live panel's input-active border state.
    pub fn set_input_active(&mut self, active: bool) {
        self.renderer.set_panel_input_active(active);
    }

    /// Point the hover emphasis at a panel-local coordinate, or clear it with
    /// `None`. Returns true when the hovered target changed, so the caller can
    /// skip a redundant render.
    pub fn set_pointer(&mut self, pointer: Option<(f32, f32)>) -> bool {
        let target = pointer.and_then(|(x, y)| self.target_at(x, y).cloned());
        if target == self.hover {
            return false;
        }
        self.hover = target.clone();
        match pointer {
            Some((x, y)) => {
                self.renderer.update_hover(
                    self.surface_id,
                    ((x + self.crop_x) / self.scale as f32) as f64,
                    ((y + self.crop_y) / self.scale as f32) as f64,
                );
            }
            None => {
                self.renderer.clear_hover(self.surface_id);
            }
        }
        true
    }

    fn target_at(&self, x: f32, y: f32) -> Option<&PreviewTarget> {
        target_at(&self.zones, x, y)
    }

    /// Render the popup exactly as the daemon would for the current snapshot
    /// and config, cropped to the panel plus its shadow.
    pub fn render(
        &mut self,
        config: &Config,
        snapshot: &Snapshot,
        selection: Option<&PreviewSelection>,
    ) -> Option<PreviewFrame> {
        let host = self.host_output(snapshot, selection)?;
        let output = snapshot.outputs.get(&host)?;
        let width = u32::try_from(output.width.max(1)).ok()?;
        let height = u32::try_from(output.height.max(1)).ok()?;

        // Keep the workspace selection when its window is gone (closed or
        // moved): the daemon normalizes the same way and still draws the
        // workspace row and its titles. Only a workspace that left the host
        // output drops the whole selection.
        let selection = selection.and_then(|selection| {
            let workspace_ok =
                snapshot
                    .workspace(selection.workspace_id)
                    .is_some_and(|workspace| {
                        output
                            .workspaces
                            .iter()
                            .any(|candidate| candidate.id == workspace.id)
                    });
            if !workspace_ok {
                return None;
            }
            let window_ok = selection.window_id.is_none_or(|id| {
                snapshot
                    .window(id)
                    .is_some_and(|window| window.workspace_id == selection.workspace_id)
            });
            Some(PreviewSelection {
                output: selection.output.clone(),
                workspace_id: selection.workspace_id,
                window_id: selection.window_id.filter(|_| window_ok),
            })
        });
        let visual = selection.map(|selection| SelectionVisual {
            output: selection.output.clone(),
            workspace_id: selection.workspace_id,
            window_id: selection.window_id,
            anchors: HashMap::new(),
        });

        // The preview is a still frame; make every animated quantity land on
        // its target immediately instead of simulating a panel that is still
        // opening.
        let mut still = config.clone();
        still.animation.enabled = false;
        let open_outputs = snapshot.outputs.keys().cloned().collect();
        for _ in 0..3 {
            self.renderer
                .update_animations(snapshot, &still, visual.as_ref(), &open_outputs);
        }

        let surface = SurfaceInfo {
            id: self.surface_id,
            kind: SurfaceKind::Popup,
            output: host,
            global_x: 0.0,
            global_y: 0.0,
            width,
            height,
            configured: true,
            frame_ready: true,
            needs_full_redraw: false,
            scale_factor: self.scale as i32,
        };
        let pixels = {
            let frame = self
                .renderer
                .render(&surface, snapshot, &still, None, visual.as_ref())?;
            frame.pixels.to_vec()
        };

        let zones = self.renderer.hit_zones(self.surface_id);
        let panel = zones
            .iter()
            .find(|zone| matches!(zone.target, HitTarget::Panel))?
            .rect;
        let padding =
            (still.style.shadow_spread + still.style.shadow_offset.abs() + 4.0).clamp(0.0, 64.0);
        // Zones and geometry are logical; the bitmap is device pixels.
        let scale = self.scale as f32;
        let (width, height) = (width as f32 * scale, height as f32 * scale);
        let x0 = ((panel.x - padding) * scale).floor().clamp(0.0, width);
        let y0 = ((panel.y - padding) * scale).floor().clamp(0.0, height);
        let x1 = ((panel.x + panel.width + padding) * scale)
            .ceil()
            .clamp(0.0, width);
        let y1 = ((panel.y + panel.height + padding) * scale)
            .ceil()
            .clamp(0.0, height);
        let crop_width = (x1 - x0).max(1.0) as u32;
        let crop_height = (y1 - y0).max(1.0) as u32;
        self.crop_x = x0;
        self.crop_y = y0;

        let stride = width as usize * 4;
        let mut rgba = Vec::with_capacity(crop_width as usize * crop_height as usize * 4);
        for row in 0..crop_height {
            let start = (y0 as usize + row as usize) * stride + x0 as usize * 4;
            rgba.extend_from_slice(&pixels[start..start + crop_width as usize * 4]);
        }

        let mut cropped = Vec::new();
        for zone in zones {
            let (zx, zy, zw, zh) = (
                zone.rect.x * scale,
                zone.rect.y * scale,
                zone.rect.width * scale,
                zone.rect.height * scale,
            );
            let x0z = zx.max(x0);
            let y0z = zy.max(y0);
            let x1z = (zx + zw).min(x1);
            let y1z = (zy + zh).min(y1);
            if x1z <= x0z || y1z <= y0z {
                continue;
            }
            let target = match zone.target {
                HitTarget::Panel => PreviewTarget::Panel,
                HitTarget::Canvas { workspace_id, .. } => PreviewTarget::Canvas { workspace_id },
                HitTarget::Workspace { workspace_id } => PreviewTarget::Workspace { workspace_id },
                // The studio preview has no drag gesture; an insertion gap
                // behaves like panel chrome there.
                HitTarget::WorkspaceInsert { .. } => PreviewTarget::Panel,
                HitTarget::Window {
                    workspace_id,
                    window_id,
                    ..
                } => PreviewTarget::Window {
                    workspace_id,
                    window_id,
                },
            };
            cropped.push(PreviewZone {
                x: x0z - x0,
                y: y0z - y0,
                width: x1z - x0z,
                height: y1z - y0z,
                target,
            });
        }
        self.zones = cropped.clone();

        Some(PreviewFrame {
            width: crop_width,
            height: crop_height,
            rgba,
            zones: cropped,
        })
    }

    fn host_output(
        &self,
        snapshot: &Snapshot,
        selection: Option<&PreviewSelection>,
    ) -> Option<String> {
        selection
            .map(|selection| selection.output.as_str())
            .filter(|output| snapshot.outputs.contains_key(*output))
            .or_else(|| snapshot.focused_output())
            .map(str::to_string)
            .or_else(|| snapshot.outputs.keys().next().cloned())
    }
}

/// Build a snapshot from the daemon's `snapshot` JSON response.
pub fn snapshot_from_json(value: &Value) -> Option<Snapshot> {
    serde_json::from_value::<SnapshotJson>(value.clone())
        .ok()
        .map(|snapshot| snapshot.to_snapshot())
}

impl PreviewSelection {
    /// Live status selection when the daemon has one, otherwise the window
    /// Niri reports as focused.
    pub fn from_live(status: &Value, snapshot: &Snapshot) -> Option<Self> {
        let selection = &status["selection"];
        let output = selection["output"].as_str();
        let workspace_id = selection["workspace_id"].as_u64();
        if let (Some(output), Some(workspace_id)) = (output, workspace_id)
            && snapshot
                .outputs
                .get(output)
                .is_some_and(|model| model.workspaces.iter().any(|ws| ws.id == workspace_id))
        {
            return Some(Self {
                output: output.to_string(),
                workspace_id,
                window_id: selection["window_id"].as_u64(),
            });
        }

        if let Some(window_id) = snapshot.focused_window
            && let Some(window) = snapshot.window(window_id)
            && let Some(output) = snapshot.outputs.values().find(|output| {
                output
                    .workspaces
                    .iter()
                    .any(|ws| ws.id == window.workspace_id)
            })
        {
            return Some(Self {
                output: output.name.clone(),
                workspace_id: window.workspace_id,
                window_id: Some(window_id),
            });
        }

        let output = snapshot
            .outputs
            .values()
            .find(|output| output.workspaces.iter().any(|ws| ws.focused))?;
        let workspace = output
            .workspaces
            .iter()
            .find(|workspace| workspace.focused)
            .or_else(|| output.workspaces.iter().find(|workspace| workspace.active))
            .or_else(|| output.workspaces.first())?;
        Some(Self {
            output: output.name.clone(),
            workspace_id: workspace.id,
            window_id: workspace.active_window,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{OutputModel, WindowModel, WorkspaceModel};
    use serde_json::json;
    use std::collections::BTreeMap;

    fn snapshot() -> Snapshot {
        let mut outputs = BTreeMap::new();
        let window = WindowModel {
            id: 7,
            workspace_id: 1,
            app_id: "kitty".into(),
            title: "Terminal".into(),
            focused: true,
            urgent: false,
            floating: false,
            column: Some(0),
            tile_width: 1280.0,
            tile_height: 720.0,
            x: None,
            y: None,
        };
        let mut columns = BTreeMap::new();
        columns
            .entry(0)
            .or_insert_with(BTreeMap::new)
            .insert(0, window);
        outputs.insert(
            "DP-1".into(),
            OutputModel {
                name: "DP-1".into(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                workspaces: vec![WorkspaceModel {
                    id: 1,
                    index: 1,
                    name: None,
                    active: true,
                    focused: true,
                    urgent: false,
                    active_window: Some(7),
                    columns,
                    floating: Vec::new(),
                }],
            },
        );
        Snapshot {
            outputs,
            focused_window: Some(7),
            overview_open: false,
            generation: 1,
            content_revision: 0,
        }
    }

    #[test]
    fn config_json_round_trips_for_the_preview() {
        let config = Config::default();
        let value = serde_json::to_value(&config).unwrap();
        serde_json::from_value::<Config>(value).unwrap();
    }

    #[test]
    fn snapshot_json_keeps_tiling_and_selection() {
        let value = json!({
            "generation": 2,
            "focused_window": 7,
            "outputs": [{
                "name": "DP-1",
                "x": 0,
                "y": 0,
                "width": 2560,
                "height": 1440,
                "workspaces": [{
                    "id": 1,
                    "index": 1,
                    "active": true,
                    "focused": true,
                    "active_window": 7,
                    "windows": [{
                        "id": 7,
                        "workspace_id": 1,
                        "app_id": "kitty",
                        "title": "Terminal",
                        "focused": true,
                        "column": 0,
                        "row": 0
                    }]
                }]
            }]
        });
        let snapshot = snapshot_from_json(&value).unwrap();
        assert_eq!(snapshot.focused_window, Some(7));
        assert_eq!(snapshot.generation, 2);
        let workspace = snapshot.workspace(1).unwrap();
        assert_eq!(workspace.active_window, Some(7));
        assert_eq!(
            workspace.window_slot(7),
            Some(crate::model::WindowSlot { column: 0, row: 0 })
        );
    }

    fn stacked_snapshot() -> Snapshot {
        let first = WindowModel {
            id: 7,
            workspace_id: 1,
            app_id: "kitty".into(),
            title: "Terminal".into(),
            focused: true,
            urgent: false,
            floating: false,
            column: Some(0),
            tile_width: 1280.0,
            tile_height: 720.0,
            x: None,
            y: None,
        };
        let second = WindowModel {
            id: 8,
            workspace_id: 1,
            app_id: "editor".into(),
            title: "Editor".into(),
            focused: false,
            urgent: false,
            floating: false,
            column: Some(0),
            tile_width: 1280.0,
            tile_height: 720.0,
            x: None,
            y: None,
        };
        let mut columns = BTreeMap::new();
        columns
            .entry(0)
            .or_insert_with(BTreeMap::new)
            .insert(0, first);
        columns
            .entry(0)
            .or_insert_with(BTreeMap::new)
            .insert(1, second);
        let mut outputs = BTreeMap::new();
        outputs.insert(
            "DP-1".into(),
            OutputModel {
                name: "DP-1".into(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                workspaces: vec![WorkspaceModel {
                    id: 1,
                    index: 1,
                    name: None,
                    active: true,
                    focused: true,
                    urgent: false,
                    active_window: Some(7),
                    columns,
                    floating: Vec::new(),
                }],
            },
        );
        Snapshot {
            outputs,
            focused_window: Some(7),
            overview_open: false,
            generation: 1,
            content_revision: 0,
        }
    }

    fn hover_snapshot() -> Snapshot {
        let mut snapshot = snapshot();
        let second = WindowModel {
            id: 8,
            workspace_id: 2,
            app_id: "editor".into(),
            title: "Editor".into(),
            focused: false,
            urgent: false,
            floating: false,
            column: Some(0),
            tile_width: 1280.0,
            tile_height: 720.0,
            x: None,
            y: None,
        };
        let mut columns = BTreeMap::new();
        columns.insert(0, BTreeMap::from([(0, second)]));
        snapshot
            .outputs
            .get_mut("DP-1")
            .unwrap()
            .workspaces
            .push(WorkspaceModel {
                id: 2,
                index: 2,
                name: None,
                active: false,
                focused: false,
                urgent: false,
                active_window: Some(8),
                columns,
                floating: Vec::new(),
            });
        snapshot
    }

    #[test]
    fn preview_keeps_workspace_selection_when_window_closed() {
        // The daemon normalizes a closed selected window back to its
        // workspace instead of hiding the panel; the preview must do the
        // same or its titles vanish while the real popup keeps them.
        let snapshot = snapshot();
        let config = Config::default();
        let selection = PreviewSelection {
            output: "DP-1".into(),
            workspace_id: 1,
            window_id: Some(999),
        };
        let mut preview = PopupPreview::new();
        let frame = preview
            .render(&config, &snapshot, Some(&selection))
            .expect("workspace selection must still render");
        assert!(frame.width > 0 && frame.height > 0);
        assert!(
            frame.zones.iter().any(|zone| matches!(
                zone.target,
                PreviewTarget::Window { .. }
                    | PreviewTarget::Workspace { .. }
                    | PreviewTarget::Canvas { .. }
            )),
            "closed window must fall back to the workspace, not an empty frame"
        );
    }

    #[test]
    fn preview_title_toggle_changes_shared_renderer_output() {
        // A stacked column draws a title beside every row through the
        // shared daemon renderer, so flipping `show_titles` must change the
        // preview bitmap at identical dimensions.
        let snapshot = stacked_snapshot();
        let selection = PreviewSelection {
            output: "DP-1".into(),
            workspace_id: 1,
            window_id: Some(7),
        };
        let mut titled = Config::default();
        titled.popup.show_titles = true;
        let mut plain = Config::default();
        plain.popup.show_titles = false;
        let mut preview = PopupPreview::new();
        let with_titles = preview
            .render(&titled, &snapshot, Some(&selection))
            .expect("titled preview renders");
        let mut preview = PopupPreview::new();
        let without_titles = preview
            .render(&plain, &snapshot, Some(&selection))
            .expect("untitled preview renders");
        assert_eq!(with_titles.width, without_titles.width);
        assert_eq!(with_titles.height, without_titles.height);
        assert_ne!(
            with_titles.rgba, without_titles.rgba,
            "show_titles must change the preview bitmap through the shared renderer"
        );
    }

    #[test]
    fn preview_matches_daemon_renderer_for_same_inputs() {
        // The preview is an exact duplicate instance: drive a bare daemon
        // `Renderer` with the same still config, selection, and surface, and
        // the cropped bytes must equal the preview frame.
        use crate::render::Renderer;
        use crate::surface::{SurfaceInfo, SurfaceKind};
        use std::collections::HashSet;

        let snapshot = snapshot();
        let mut config = Config::default();
        config.popup.show_titles = true;
        let selection = PreviewSelection::from_live(&json!({}), &snapshot).unwrap();
        let mut preview = PopupPreview::new();
        let frame = preview
            .render(&config, &snapshot, Some(&selection))
            .expect("preview renders");

        let visual = SelectionVisual {
            output: selection.output.clone(),
            workspace_id: selection.workspace_id,
            window_id: selection.window_id,
            anchors: HashMap::new(),
        };
        let mut still = config.clone();
        still.animation.enabled = false;
        let open_outputs: HashSet<String> = snapshot.outputs.keys().cloned().collect();
        let mut renderer = Renderer::new();
        for _ in 0..3 {
            renderer.update_animations(&snapshot, &still, Some(&visual), &open_outputs);
        }
        let output = snapshot.outputs.get("DP-1").unwrap();
        let (width, height) = (output.width.max(1) as u32, output.height.max(1) as u32);
        let surface = SurfaceInfo {
            id: 7,
            kind: SurfaceKind::Popup,
            output: "DP-1".into(),
            global_x: 0.0,
            global_y: 0.0,
            width,
            height,
            configured: true,
            frame_ready: true,
            needs_full_redraw: false,
            scale_factor: 1,
        };
        let rendered = renderer
            .render(&surface, &snapshot, &still, None, Some(&visual))
            .expect("reference renderer renders");
        let pixels = rendered.pixels.to_vec();
        let zones = renderer.hit_zones(7).to_vec();
        let panel = zones
            .iter()
            .find(|zone| matches!(zone.target, crate::render::HitTarget::Panel))
            .expect("reference panel zone")
            .rect;
        let padding =
            (still.style.shadow_spread + still.style.shadow_offset.abs() + 4.0).clamp(0.0, 64.0);
        let x0 = (panel.x - padding).floor().clamp(0.0, width as f32);
        let y0 = (panel.y - padding).floor().clamp(0.0, height as f32);
        let x1 = (panel.x + panel.width + padding)
            .ceil()
            .clamp(0.0, width as f32);
        let y1 = (panel.y + panel.height + padding)
            .ceil()
            .clamp(0.0, height as f32);
        let crop_width = (x1 - x0).max(1.0) as u32;
        let crop_height = (y1 - y0).max(1.0) as u32;
        assert_eq!(frame.width, crop_width);
        assert_eq!(frame.height, crop_height);
        let stride = width as usize * 4;
        let mut expected = Vec::with_capacity(crop_width as usize * crop_height as usize * 4);
        for row in 0..crop_height {
            let start = (y0 as usize + row as usize) * stride + x0 as usize * 4;
            expected.extend_from_slice(&pixels[start..start + crop_width as usize * 4]);
        }
        assert_eq!(
            frame.rgba, expected,
            "preview frame must equal the daemon renderer output"
        );
    }

    #[test]
    fn hovered_workspace_and_window_match_daemon_renderer() {
        use crate::render::Renderer;
        use crate::surface::{SurfaceInfo, SurfaceKind};
        use std::collections::HashSet;

        let snapshot = hover_snapshot();
        let mut config = Config::default();
        config.animation.enabled = false;
        let open_outputs: HashSet<String> = snapshot.outputs.keys().cloned().collect();
        let mut preview = PopupPreview::new();
        let first = preview
            .render(&config, &snapshot, None)
            .expect("preview renders");

        for expected in [
            PreviewTarget::Workspace { workspace_id: 2 },
            PreviewTarget::Window {
                workspace_id: 2,
                window_id: 8,
            },
        ] {
            let zone = first
                .zones
                .iter()
                .find(|zone| zone.target == expected)
                .expect("hover target zone");
            let pointer = (zone.x + zone.width * 0.5, zone.y + zone.height * 0.5);
            preview.set_pointer(Some(pointer));
            let hovered = preview
                .render(&config, &snapshot, None)
                .expect("hovered preview renders");

            let mut renderer = Renderer::new();
            for _ in 0..3 {
                renderer.update_animations(&snapshot, &config, None, &open_outputs);
            }
            let surface = SurfaceInfo {
                id: 7,
                kind: SurfaceKind::Popup,
                output: "DP-1".into(),
                global_x: 0.0,
                global_y: 0.0,
                width: 2560,
                height: 1440,
                configured: true,
                frame_ready: true,
                needs_full_redraw: false,
                scale_factor: 1,
            };
            renderer
                .render(&surface, &snapshot, &config, None, None)
                .expect("reference render");
            let reference_zone = renderer
                .hit_zones(7)
                .iter()
                .find(|zone| match (&zone.target, &expected) {
                    (
                        crate::render::HitTarget::Workspace { workspace_id },
                        PreviewTarget::Workspace {
                            workspace_id: expected,
                        },
                    ) => workspace_id == expected,
                    (
                        crate::render::HitTarget::Window {
                            workspace_id,
                            window_id,
                            ..
                        },
                        PreviewTarget::Window {
                            workspace_id: expected_workspace,
                            window_id: expected_window,
                        },
                    ) => workspace_id == expected_workspace && window_id == expected_window,
                    _ => false,
                })
                .expect("reference hover zone")
                .rect;
            renderer.update_hover(
                7,
                f64::from(reference_zone.x + reference_zone.width * 0.5),
                f64::from(reference_zone.y + reference_zone.height * 0.5),
            );
            for _ in 0..3 {
                renderer.update_animations(&snapshot, &config, None, &open_outputs);
            }
            let rendered = renderer
                .render(&surface, &snapshot, &config, None, None)
                .expect("reference hovered render");
            let pixels = rendered.pixels.to_vec();
            let zones = renderer.hit_zones(7).to_vec();
            let panel = zones
                .iter()
                .find(|zone| matches!(zone.target, crate::render::HitTarget::Panel))
                .unwrap()
                .rect;
            let padding = (config.style.shadow_spread + config.style.shadow_offset.abs() + 4.0)
                .clamp(0.0, 64.0);
            let x0 = (panel.x - padding).floor().clamp(0.0, 2560.0);
            let y0 = (panel.y - padding).floor().clamp(0.0, 1440.0);
            let x1 = (panel.x + panel.width + padding).ceil().clamp(0.0, 2560.0);
            let y1 = (panel.y + panel.height + padding).ceil().clamp(0.0, 1440.0);
            let width = (x1 - x0).max(1.0) as u32;
            let height = (y1 - y0).max(1.0) as u32;
            let stride = 2560usize * 4;
            let mut expected_pixels = Vec::with_capacity(width as usize * height as usize * 4);
            for row in 0..height {
                let start = (y0 as usize + row as usize) * stride + x0 as usize * 4;
                expected_pixels.extend_from_slice(&pixels[start..start + width as usize * 4]);
            }
            assert_eq!(hovered.width, width);
            assert_eq!(hovered.height, height);
            assert_eq!(hovered.rgba, expected_pixels);
            assert_ne!(hovered.rgba, first.rgba, "hovering must be visible");
        }
    }

    #[test]
    fn rendered_frame_has_real_hit_zones() {
        let snapshot = snapshot();
        let config = Config::default();
        let selection = PreviewSelection::from_live(&json!({}), &snapshot).unwrap();
        let mut preview = PopupPreview::new();
        let frame = preview
            .render(&config, &snapshot, Some(&selection))
            .unwrap();
        assert!(frame.width > 0 && frame.height > 0);
        assert_eq!(
            frame.rgba.len(),
            frame.width as usize * frame.height as usize * 4
        );
        let window = frame
            .zones
            .iter()
            .find(|zone| matches!(zone.target, PreviewTarget::Window { window_id: 7, .. }))
            .expect("window zone");
        assert!(matches!(
            frame.target_at(
                window.x + window.width * 0.5,
                window.y + window.height * 0.5
            ),
            Some(PreviewTarget::Window { window_id: 7, .. })
        ));
    }
}

#[cfg(test)]
mod target_at_tests {
    use super::*;

    fn zones() -> Vec<PreviewZone> {
        vec![
            PreviewZone {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                target: PreviewTarget::Panel,
            },
            PreviewZone {
                x: 5.0,
                y: 5.0,
                width: 10.0,
                height: 10.0,
                target: PreviewTarget::Workspace { workspace_id: 3 },
            },
            PreviewZone {
                x: 20.0,
                y: 20.0,
                width: 5.0,
                height: 5.0,
                target: PreviewTarget::Window {
                    workspace_id: 3,
                    window_id: 7,
                },
            },
        ]
    }

    /// Zone bounds are half-open: left/top edges hit, right/bottom edges miss.
    /// Both entry points must agree because they share one helper.
    #[test]
    fn target_at_uses_half_open_zone_bounds() {
        let frame = PreviewFrame {
            width: 40,
            height: 40,
            rgba: Vec::new(),
            zones: zones(),
        };
        let mut preview = PopupPreview::new();
        preview.zones = zones();

        let boundary = [
            (0.0, 0.0, Some(PreviewTarget::Panel)),
            (9.999, 4.999, Some(PreviewTarget::Panel)),
            (10.0, 2.0, None),
            (2.0, 10.0, None),
            (-0.001, 5.0, None),
            (5.0, -0.001, None),
            (5.0, 5.0, Some(PreviewTarget::Workspace { workspace_id: 3 })),
            (
                20.0,
                20.0,
                Some(PreviewTarget::Window {
                    workspace_id: 3,
                    window_id: 7,
                }),
            ),
            (
                24.999,
                24.999,
                Some(PreviewTarget::Window {
                    workspace_id: 3,
                    window_id: 7,
                }),
            ),
            (25.0, 22.0, None),
            (22.0, 25.0, None),
        ];

        for (x, y, expected) in boundary {
            assert_eq!(frame.target_at(x, y), expected.as_ref(), "frame at {x},{y}");
            assert_eq!(
                preview.target_at(x, y),
                expected.as_ref(),
                "preview at {x},{y}"
            );
            assert_eq!(
                frame.target_at(x, y),
                preview.target_at(x, y),
                "entry points disagree at {x},{y}"
            );
        }
    }
}
