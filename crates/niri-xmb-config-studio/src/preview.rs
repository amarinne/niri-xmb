//! Live popup preview: rendering, hover targets, urgent simulation and clicks.

use crate::model::map_len;
use crate::style::{ACCENT, FIELD_BG, TEXT, TEXT_HIGHLIGHT, with_alpha};
use crate::widgets::{SectionId, section_card_keyed, segmented_option_label};
use crate::{BORDER, StudioApp, TEXT_DIM, metric_chip, on_off};
use eframe::egui;
use egui::TextureHandle;
use egui::{
    Align, ColorImage, CursorIcon, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextureOptions, Ui, Vec2,
};
use niri_xmb::config::Config;
use niri_xmb::control_protocol::{ControlCommand, send_to_with_timeout};
use niri_xmb::preview::{
    PopupPreview, PreviewFrame, PreviewSelection, PreviewTarget, snapshot_from_json,
};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
struct PreviewRenderKey {
    model_revision: u64,
    snapshot_revision: u64,
    popup_revision: u64,
    selection: Option<PreviewSelection>,
    input_active: bool,
    urgent: bool,
    stage_size: (i32, i32),
}

/// Everything the live popup preview remembers between frames.
pub(crate) struct PreviewState {
    texture: Option<TextureHandle>,
    frame: Option<PreviewFrame>,
    key: Option<PreviewRenderKey>,
    texture_generation: u64,
    hover: Option<PreviewTarget>,
    selection: Option<PreviewSelection>,
    selection_at: Instant,
    /// Local-only urgent styling simulation for the live preview.
    pub(crate) urgent: bool,
    /// Resolved config is reused until the editor model changes.
    config_revision: u64,
    config: Option<niri_xmb::config::Config>,
    cached_snapshot_revision: Option<u64>,
    cached_popup_revision: Option<u64>,
    cached_snapshot: Option<niri_xmb::model::Snapshot>,
    cached_mode: String,
    cached_live_selection: Option<PreviewSelection>,
    #[cfg(test)]
    snapshot_parse_count: u64,
    render_generation: u64,
    render_tx: Sender<PreviewRequest>,
    render_rx: Receiver<PreviewResult>,
    command_tx: Sender<PreviewCommand>,
    render_pending: bool,
    render_error: Option<String>,
}

struct PreviewCommand {
    socket: PathBuf,
    command: ControlCommand,
}

struct PreviewRequest {
    generation: u64,
    ctx: egui::Context,
    config: Config,
    snapshot: niri_xmb::model::Snapshot,
    selection: Option<PreviewSelection>,
    input_active: bool,
    pointer: Option<(f32, f32)>,
}

struct PreviewResult {
    generation: u64,
    frame: Option<PreviewFrame>,
}

impl PreviewState {
    pub(crate) fn new() -> Self {
        let (request_tx, request_rx) = mpsc::channel::<PreviewRequest>();
        let (result_tx, result_rx) = mpsc::channel::<PreviewResult>();
        let (command_tx, command_rx) = mpsc::channel::<PreviewCommand>();
        thread::spawn(move || {
            let mut renderer = PopupPreview::new();
            while let Ok(mut request) = request_rx.recv() {
                // A colour drag can enqueue several edits before the renderer
                // finishes. Only the newest request has any value.
                while let Ok(next) = request_rx.try_recv() {
                    request = next;
                }
                renderer.set_input_active(request.input_active);
                renderer.set_pointer(request.pointer);
                let frame = renderer.render(
                    &request.config,
                    &request.snapshot,
                    request.selection.as_ref(),
                );
                let _ = result_tx.send(PreviewResult {
                    generation: request.generation,
                    frame,
                });
                request.ctx.request_repaint();
            }
        });
        thread::spawn(move || {
            let timeout = Duration::from_millis(200);
            while let Ok(mut pending) = command_rx.recv() {
                // Rapid preview clicks only need the newest focus request sent.
                while let Ok(next) = command_rx.try_recv() {
                    pending = next;
                }
                let _ = send_to_with_timeout(&pending.socket, pending.command, timeout, timeout);
            }
        });
        Self {
            texture: None,
            frame: None,
            key: None,
            texture_generation: 0,
            hover: None,
            selection: None,
            selection_at: Instant::now(),
            urgent: false,
            config_revision: u64::MAX,
            config: None,
            cached_snapshot_revision: None,
            cached_popup_revision: None,
            cached_snapshot: None,
            cached_mode: "hidden".to_string(),
            cached_live_selection: None,
            #[cfg(test)]
            snapshot_parse_count: 0,
            render_generation: 0,
            render_tx: request_tx,
            render_rx: result_rx,
            command_tx,
            render_pending: false,
            render_error: None,
        }
    }

    /// Refresh cached typed snapshot, mode, and selection only when the live
    /// revisions advance.
    fn sync_live_cache(&mut self, live: &crate::live::LiveState) -> (u64, u64) {
        let snapshot_revision = live.snapshot_revision;
        let popup_revision = live.popup_revision;
        let snapshot_changed = self.cached_snapshot_revision != Some(snapshot_revision)
            || (self.cached_snapshot.is_none() && !live.snapshot.is_null());
        let popup_changed = self.cached_popup_revision != Some(popup_revision);
        if snapshot_changed {
            self.cached_snapshot = snapshot_from_json(&live.snapshot);
            self.cached_snapshot_revision = Some(snapshot_revision);
            #[cfg(test)]
            {
                self.snapshot_parse_count += 1;
            }
        }
        if snapshot_changed || popup_changed {
            self.cached_mode = live.status["mode"].as_str().unwrap_or("hidden").to_string();
            self.cached_live_selection = self
                .cached_snapshot
                .as_ref()
                .and_then(|snapshot| PreviewSelection::from_live(&live.status, snapshot));
            self.cached_popup_revision = Some(popup_revision);
        }
        (snapshot_revision, popup_revision)
    }

    fn click(&mut self, socket: PathBuf, target: PreviewTarget, output: Option<String>) {
        match target {
            PreviewTarget::Window {
                workspace_id,
                window_id,
            } => {
                if let Some(output) = output {
                    self.selection = Some(PreviewSelection {
                        output,
                        workspace_id,
                        window_id: Some(window_id),
                    });
                    self.selection_at = Instant::now();
                }
                let _ = self.command_tx.send(PreviewCommand {
                    socket,
                    command: ControlCommand::FocusWindow { window_id },
                });
            }
            PreviewTarget::Workspace { workspace_id } | PreviewTarget::Canvas { workspace_id } => {
                if let Some(output) = output {
                    self.selection = Some(PreviewSelection {
                        output,
                        workspace_id,
                        window_id: None,
                    });
                    self.selection_at = Instant::now();
                }
                let _ = self.command_tx.send(PreviewCommand {
                    socket,
                    command: ControlCommand::FocusWorkspace { workspace_id },
                });
            }
            PreviewTarget::Panel => {}
        }
    }
}

impl StudioApp {
    pub(crate) fn preview_theme_chip_info(&self) -> (String, String) {
        let total_style_keys = map_len(&self.model["style"]);
        match &self.theme_file {
            Some(theme) => {
                let name = std::path::Path::new(&theme.label)
                    .file_name()
                    .and_then(|file| file.to_str())
                    .unwrap_or(&theme.label)
                    .to_string();
                let owned = theme.keys.len();
                let tip = format!(
                    "Writes {owned} of {total_style_keys} style keys to {}",
                    theme.label
                );
                (name, tip)
            }
            None => (
                "Built-in".to_string(),
                format!(
                    "All {total_style_keys} style keys write to {}",
                    self.config_hover_path()
                ),
            ),
        }
    }

    pub(crate) fn popup_preview_card(&mut self, ui: &mut Ui) {
        section_card_keyed(
            ui,
            SectionId::PopupLivePreview.key(),
            "Live Preview",
            |ui| {
                let (theme_name, theme_tip) = self.preview_theme_chip_info();
                ui.horizontal(|ui| {
                    preview_theme_chip(ui, &theme_name, self.theme_file.is_some())
                        .on_hover_text(theme_tip);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if self.preview.urgent {
                            "Clear Urgent"
                        } else {
                            "Simulate Urgent"
                        };
                        let urgent = ui.small_button(label);
                        self.content_focus.push((urgent.id, urgent.rect));
                        if self.preview.urgent {
                            crate::widgets::warn_hover(
                                ui,
                                urgent.rect,
                                "Urgent notice is simulated locally in this preview",
                            );
                        }
                        if urgent.clicked() {
                            self.preview.urgent = !self.preview.urgent;
                            self.preview.key = None;
                        }
                    });
                });
                ui.add_space(6.0);
                let available = ui.available_size();
                let stacked = available.x >= 760.0;
                // Anchor preview height to the viewport height rather than
                // remaining scroll height so sticky pinning never shrinks or
                // re-renders the stage while scrolling.
                let viewport_h = if self.content_visible_height > 0.0 {
                    self.content_visible_height
                } else {
                    available.y
                };
                let preview_height = if stacked {
                    (viewport_h * 0.32).clamp(168.0, 196.0)
                } else {
                    (viewport_h * 0.42).clamp(220.0, 320.0)
                };
                let preview_width = available.x.max(220.0);
                self.live_xmb_preview(ui, Vec2::new(preview_width, preview_height));
                ui.add_space(6.0);
                self.popup_preview_summary(ui);
            },
        );
    }

    fn popup_preview_summary(&self, ui: &mut Ui) {
        let summary = ui.horizontal_wrapped(|ui| {
            metric_chip(
                ui,
                "Outputs",
                segmented_option_label(
                    self.model["popup"]["outputs"].as_str().unwrap_or("focused"),
                ),
            );
            metric_chip(
                ui,
                "Position",
                segmented_option_label(
                    self.model["popup"]["position"].as_str().unwrap_or("cursor"),
                ),
            );
            metric_chip(
                ui,
                "Surface",
                segmented_option_label(
                    self.model["popup"]["surface_mode"]
                        .as_str()
                        .unwrap_or("fixed"),
                ),
            );
        });
        summary.response.on_hover_text(format!(
            "Labels {} · Titles {}",
            on_off(self.model["popup"]["show_labels"].as_bool()),
            on_off(self.model["popup"]["show_titles"].as_bool()),
        ));
    }

    fn live_xmb_preview(&mut self, ui: &mut Ui, max: Vec2) {
        self.poll_preview(ui.ctx());
        let Ok((snapshot_revision, popup_revision)) = self
            .live
            .lock()
            .map(|live| self.preview.sync_live_cache(&live))
        else {
            ui.label(
                RichText::new("Waiting for niri-xmb live snapshot")
                    .size(10.0)
                    .color(TEXT_DIM),
            );
            return;
        };
        let Some(snapshot_empty) = self
            .preview
            .cached_snapshot
            .as_ref()
            .map(|snapshot| snapshot.outputs.is_empty())
        else {
            ui.label(
                RichText::new("Waiting for niri-xmb live snapshot")
                    .size(10.0)
                    .color(TEXT_DIM),
            );
            return;
        };
        if snapshot_empty {
            ui.label(
                RichText::new("No outputs in live snapshot")
                    .size(10.0)
                    .color(TEXT_DIM),
            );
            return;
        }
        if self.preview.config_revision != self.model_revision {
            self.preview.config = Config::from_effective_json_value(&self.model).ok();
            self.preview.config_revision = self.model_revision;
        }
        let Some(config) = self.preview.config.clone() else {
            let (stage_rect, _) = ui.allocate_exact_size(max, Sense::hover());
            if let (Some(frame), Some(texture)) =
                (self.preview.frame.as_ref(), self.preview.texture.as_ref())
            {
                let image_size = Vec2::new(frame.width.max(1) as f32, frame.height.max(1) as f32);
                if let Some(size) = preview_image_size(max, image_size) {
                    let rect = Rect::from_center_size(stage_rect.center(), size);
                    paint_preview_frame(ui, stage_rect, rect, texture);
                }
                crate::widgets::warn_hover(
                    ui,
                    stage_rect,
                    "Showing last valid preview; fix invalid config fields to update",
                );
            } else {
                crate::widgets::warn_hover(
                    ui,
                    stage_rect,
                    "Preview cannot read the current config",
                );
            }
            return;
        };
        let live_selection = self.preview.cached_live_selection.clone();
        let landed = self.preview.selection.as_ref().is_some_and(|pending| {
            live_selection.as_ref().is_some_and(|live| {
                live.output == pending.output
                    && live.workspace_id == pending.workspace_id
                    && pending
                        .window_id
                        .is_none_or(|window| live.window_id == Some(window))
            })
        });
        if landed || self.preview.selection_at.elapsed() > Duration::from_millis(1800) {
            self.preview.selection = None;
        }
        let selection = self.preview.selection.clone().or(live_selection);
        let input_active = matches!(self.preview.cached_mode.as_str(), "manual" | "peek_armed");
        let key = PreviewRenderKey {
            model_revision: self.model_revision,
            snapshot_revision,
            popup_revision,
            selection: selection.clone(),
            input_active,
            urgent: self.preview.urgent,
            stage_size: (max.x.round() as i32, max.y.round() as i32),
        };
        if self.preview.key.as_ref() != Some(&key)
            || (self.preview.texture.is_none()
                && !self.preview.render_pending
                && self.preview.render_error.is_none())
        {
            self.preview.key = Some(key);
            if let Some(render_snapshot) = self.preview_render_snapshot(selection.as_ref()) {
                self.request_preview_render(
                    ui.ctx(),
                    &config,
                    &render_snapshot,
                    selection.as_ref(),
                    input_active,
                    None,
                );
            }
        }
        let Some(frame) = self.preview.frame.as_ref() else {
            ui.label(
                RichText::new("Popup could not be rendered")
                    .size(10.0)
                    .color(TEXT_DIM),
            );
            return;
        };
        let image_size = Vec2::new(frame.width.max(1) as f32, frame.height.max(1) as f32);
        let Some(size) = preview_image_size(max, image_size) else {
            return;
        };
        let (stage_rect, response) = ui.allocate_exact_size(max, Sense::click());
        let rect = Rect::from_center_size(stage_rect.center(), size);

        let pointer = response.hover_pos().and_then(|pos| {
            rect.contains(pos).then(|| {
                (
                    (pos.x - rect.min.x) / rect.width() * image_size.x,
                    (pos.y - rect.min.y) / rect.height() * image_size.y,
                )
            })
        });
        let pointer = pointer.or_else(|| {
            (std::env::var("SHOT_HOVER").ok().as_deref() == Some("workspace"))
                .then(|| {
                    let focused_ws = selection.as_ref().map(|sel| sel.workspace_id);
                    let zones = &self.preview.frame.as_ref()?.zones;
                    let zone = zones
                        .iter()
                        .find(|zone| {
                            matches!(
                                zone.target,
                                PreviewTarget::Workspace { workspace_id }
                                    if Some(workspace_id) != focused_ws
                            )
                        })
                        .or_else(|| {
                            zones
                                .iter()
                                .find(|zone| matches!(zone.target, PreviewTarget::Workspace { .. }))
                        })?;
                    Some((zone.x + 8.0, zone.y + zone.height * 0.5))
                })
                .flatten()
        });
        let target =
            pointer.and_then(|(x, y)| self.preview.frame.as_ref()?.target_at(x, y).cloned());
        if target != self.preview.hover {
            self.preview.hover = target.clone();
            if let Some(render_snapshot) = self.preview_render_snapshot(selection.as_ref()) {
                self.request_preview_render(
                    ui.ctx(),
                    &config,
                    &render_snapshot,
                    selection.as_ref(),
                    input_active,
                    pointer,
                );
            }
        }
        if matches!(
            target,
            Some(
                PreviewTarget::Window { .. }
                    | PreviewTarget::Workspace { .. }
                    | PreviewTarget::Canvas { .. }
            )
        ) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        if let Some(texture) = self.preview.texture.as_ref() {
            paint_preview_frame(ui, stage_rect, rect, texture);
        } else {
            let frame_rect = stage_rect.shrink(1.0);
            ui.painter().rect_stroke(
                frame_rect,
                5.0,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
        }

        if let Some(error) = &self.preview.render_error {
            crate::widgets::warn_hover(ui, stage_rect, format!("Preview update failed: {error}"));
        }

        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let click = (
                (pos.x - rect.min.x) / rect.width() * image_size.x,
                (pos.y - rect.min.y) / rect.height() * image_size.y,
            );
            let clicked = self
                .preview
                .frame
                .as_ref()
                .and_then(|frame| frame.target_at(click.0, click.1).cloned());
            if let Some(target) = clicked {
                let output = selection
                    .as_ref()
                    .map(|selection| selection.output.clone())
                    .or_else(|| {
                        self.preview
                            .cached_snapshot
                            .as_ref()
                            .and_then(|snapshot| snapshot.focused_output().map(str::to_string))
                    })
                    .or_else(|| {
                        self.preview
                            .cached_snapshot
                            .as_ref()
                            .and_then(|snapshot| snapshot.outputs.keys().next().cloned())
                    });
                self.preview_click(target, output);
            }
        }
    }

    fn preview_render_snapshot(
        &self,
        selection: Option<&PreviewSelection>,
    ) -> Option<niri_xmb::model::Snapshot> {
        let mut snapshot = self.preview.cached_snapshot.clone()?;
        if self.preview.urgent {
            Self::mark_preview_urgent(&mut snapshot, selection);
        }
        Some(snapshot)
    }

    fn request_preview_render(
        &mut self,
        ctx: &egui::Context,
        config: &Config,
        snapshot: &niri_xmb::model::Snapshot,
        selection: Option<&PreviewSelection>,
        input_active: bool,
        pointer: Option<(f32, f32)>,
    ) {
        let generation = self.preview.render_generation.wrapping_add(1);
        self.preview.render_generation = generation;
        self.preview.render_pending = true;
        self.preview.render_error = None;
        if self
            .preview
            .render_tx
            .send(PreviewRequest {
                generation,
                ctx: ctx.clone(),
                config: config.clone(),
                snapshot: snapshot.clone(),
                selection: selection.cloned(),
                input_active,
                pointer,
            })
            .is_err()
        {
            self.preview.render_pending = false;
            self.preview.render_error = Some("preview worker stopped".to_string());
        }
    }

    fn poll_preview(&mut self, ctx: &egui::Context) {
        let mut latest = None;
        let mut disconnected = false;
        loop {
            match self.preview.render_rx.try_recv() {
                Ok(result) => latest = Some(result),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        let Some(result) = latest else {
            if disconnected && self.preview.render_pending {
                self.preview.render_pending = false;
                self.preview.render_error = Some("preview worker stopped".to_string());
            }
            return;
        };
        if result.generation != self.preview.render_generation {
            return;
        }
        self.preview.render_pending = false;
        let Some(frame) = result.frame else {
            self.preview.render_error = Some("renderer returned no frame".to_string());
            return;
        };
        self.preview.render_error = None;
        let image = ColorImage::from_rgba_premultiplied(
            [frame.width as usize, frame.height as usize],
            &frame.rgba,
        );
        self.preview.texture = Some(ctx.load_texture(
            format!("xmb-popup-preview-{}", self.preview.texture_generation),
            image,
            TextureOptions::LINEAR,
        ));
        self.preview.texture_generation = self.preview.texture_generation.wrapping_add(1);
        self.preview.frame = Some(frame);
    }

    fn preview_click(&mut self, target: PreviewTarget, output: Option<String>) {
        let socket = self
            .live
            .lock()
            .ok()
            .map(|live| crate::live::control_socket_path(Some(&live.status)))
            .unwrap_or_else(niri_xmb::paths::control_socket_path);
        self.preview.click(socket, target, output);
    }

    /// Mark the currently selected window urgent in a private snapshot copy. This
    /// drives the real renderer's urgent ring/glow without sending an urgent hint
    /// to Niri or changing any persisted configuration.
    fn mark_preview_urgent(
        snapshot: &mut niri_xmb::model::Snapshot,
        selection: Option<&PreviewSelection>,
    ) {
        let window_id = selection
            .and_then(|selection| selection.window_id)
            .or(snapshot.focused_window)
            .or_else(|| {
                snapshot
                    .outputs
                    .values()
                    .flat_map(|output| output.workspaces.iter())
                    .find_map(|workspace| workspace.active_window)
            });
        let Some(window_id) = window_id else {
            return;
        };
        for output in snapshot.outputs.values_mut() {
            for workspace in &mut output.workspaces {
                for window in workspace
                    .columns
                    .values_mut()
                    .flat_map(|column| column.values_mut())
                {
                    if window.id == window_id {
                        window.urgent = true;
                    }
                }
                for window in &mut workspace.floating {
                    if window.id == window_id {
                        window.urgent = true;
                    }
                }
            }
        }
    }
}

fn preview_theme_chip(ui: &mut Ui, value: &str, themed: bool) -> egui::Response {
    let label =
        ui.painter()
            .layout_no_wrap("Theme".to_string(), FontId::proportional(8.5), TEXT_DIM);
    let value_color = if themed { TEXT_HIGHLIGHT } else { TEXT };
    let value_galley =
        ui.painter()
            .layout_no_wrap(value.to_string(), FontId::monospace(9.0), value_color);
    let padding = 6.0;
    let gap = 4.0;
    let dot_space = if themed { 9.0 } else { 0.0 };
    let size = Vec2::new(
        padding * 2.0 + dot_space + label.size().x + gap + value_galley.size().x,
        18.0,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let (fill, stroke) = if themed {
        (
            with_alpha(ACCENT, 26),
            Stroke::new(1.0_f32, with_alpha(ACCENT, 120)),
        )
    } else {
        (FIELD_BG, Stroke::new(1.0_f32, BORDER))
    };
    ui.painter()
        .rect(rect, 4.0, fill, stroke, StrokeKind::Inside);
    let mut x = rect.left() + padding;
    if themed {
        ui.painter()
            .circle_filled(Pos2::new(x + 2.5, rect.center().y), 2.5, ACCENT);
        x += dot_space;
    }
    let label_w = label.size().x;
    ui.painter().galley(
        Pos2::new(x, rect.center().y - label.size().y * 0.5),
        label,
        TEXT_DIM,
    );
    x += label_w + gap;
    ui.painter().galley(
        Pos2::new(x, rect.center().y - value_galley.size().y * 0.5),
        value_galley,
        value_color,
    );
    response
}

fn paint_preview_frame(ui: &Ui, stage_rect: Rect, rect: Rect, texture: &TextureHandle) {
    let frame_rect = stage_rect.shrink(1.0);
    ui.painter().rect_stroke(
        frame_rect,
        5.0,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    ui.painter().with_clip_rect(frame_rect).image(
        texture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        crate::style::WHITE,
    );
}

fn preview_image_size(max: Vec2, image: Vec2) -> Option<Vec2> {
    let inner = max - Vec2::splat(2.0);
    let scale = (inner.x / image.x).min(inner.y / image.y).min(1.0);
    (scale > 0.0).then_some(image * scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn test_snapshot_json() -> serde_json::Value {
        json!({
            "outputs": [{
                "name": "DP-1",
                "width": 1920,
                "height": 1080,
                "workspaces": [{
                    "id": 7,
                    "index": 1,
                    "active": true,
                    "focused": true,
                    "active_window": 11,
                    "windows": [
                        {"id": 11, "workspace_id": 7, "app_id": "one", "title": "One", "focused": true, "column": 0, "row": 0},
                        {"id": 12, "workspace_id": 7, "app_id": "two", "title": "Two", "column": 1, "row": 0}
                    ]
                }]
            }],
            "focused_window": 11
        })
    }

    struct TempConfigDir(PathBuf);
    impl TempConfigDir {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let id = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "niri-xmb-preview-{tag}-{}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).expect("create temp config dir");
            Self(dir)
        }
    }
    impl Drop for TempConfigDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn build_preview_test_app(config_path: PathBuf) -> Harness<'static, StudioApp> {
        let config_text = std::fs::read_to_string(&config_path).unwrap_or_default();
        let config_dir = config_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."));
        let resolved = Config::from_toml_str(&config_text, config_dir).expect("parse test config");
        let model = serde_json::to_value(&resolved).expect("serialize test config");
        let mut harness = Harness::builder().with_size([900.0, 600.0]).build_eframe({
            let config_path = config_path.clone();
            move |cc| StudioApp::new(cc, config_path, PathBuf::from("/nonexistent/niri-xmb"))
        });
        harness.state().live_stop.store(true, Ordering::Relaxed);
        if let Some(handle) = harness.state_mut().live_thread.take() {
            let _ = handle.join();
        }
        {
            let app = harness.state_mut();
            app.model = model.clone();
            app.loaded = model;
            app.model_revision = app.model_revision.wrapping_add(1);
        }
        harness
    }

    fn run_preview_frame(
        harness: &mut Harness<'static, StudioApp>,
        size: Vec2,
    ) -> egui::FullOutput {
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.live_xmb_preview(ui, size);
            });
        })
    }

    fn wait_for_preview_frame(
        harness: &mut Harness<'static, StudioApp>,
        size: Vec2,
        previous_generation: u64,
    ) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let _ = run_preview_frame(harness, size);
            let app = harness.state();
            if app.preview.frame.is_some()
                && !app.preview.render_pending
                && app.preview.texture_generation > previous_generation
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for preview frame (gen={}, pending={})",
                app.preview.texture_generation,
                app.preview.render_pending
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn pending_theme_edit_changes_preview_pixels_before_save() {
        let dir = TempConfigDir::new("theme-edit");
        std::fs::create_dir_all(dir.0.join("themes")).unwrap();
        std::fs::write(
            dir.0.join("themes/custom.toml"),
            "[style]\naccent = \"#FF112233\"\nbackground = \"#FF101018\"\n",
        )
        .unwrap();
        let config_path = dir.0.join("config.toml");
        std::fs::write(&config_path, "theme = \"themes/custom.toml\"\n").unwrap();

        let mut harness = build_preview_test_app(config_path);
        {
            let mut live = harness.state().live.lock().unwrap();
            live.set_status(json!({"mode": "manual"}));
            live.set_snapshot(test_snapshot_json());
        }

        let size = Vec2::new(640.0, 320.0);
        wait_for_preview_frame(&mut harness, size, 0);
        let before = harness
            .state()
            .preview
            .frame
            .as_ref()
            .expect("initial frame")
            .rgba
            .clone();
        let gen_before = harness.state().preview.texture_generation;

        // Edit a theme-owned style key in memory without saving to disk.
        {
            let app = harness.state_mut();
            app.model["style"]["accent"] = json!("#FFFF00AA");
            app.model_revision = app.model_revision.wrapping_add(1);
        }

        wait_for_preview_frame(&mut harness, size, gen_before);
        let after = harness
            .state()
            .preview
            .frame
            .as_ref()
            .expect("updated frame")
            .rgba
            .clone();
        assert!(
            before != after,
            "pending edit to theme-owned style.accent must change rendered preview pixels before Save"
        );
    }

    #[test]
    fn invalid_draft_keeps_cached_preview_painted_with_stale_warning() {
        let dir = TempConfigDir::new("stale-frame");
        let config_path = dir.0.join("config.toml");
        std::fs::write(&config_path, "").unwrap();

        let mut harness = build_preview_test_app(config_path);
        harness
            .state()
            .live
            .lock()
            .unwrap()
            .set_snapshot(test_snapshot_json());

        let size = Vec2::new(640.0, 320.0);
        wait_for_preview_frame(&mut harness, size, 0);
        let cached_texture_id = harness
            .state()
            .preview
            .texture
            .as_ref()
            .expect("cached texture exists")
            .id();

        // Make the draft config invalid so Config::from_effective_json_value returns Err -> None.
        {
            let app = harness.state_mut();
            app.model["style"]["accent"] = json!("not-a-color");
            app.model_revision = app.model_revision.wrapping_add(1);
        }

        let output = run_preview_frame(&mut harness, size);
        assert!(harness.state().preview.config.is_none());
        assert!(harness.state().preview.frame.is_some());
        assert!(harness.state().preview.texture.is_some());

        let mut painted_cached_texture = false;
        let mut painted_error_border = false;
        for clipped in &output.shapes {
            match &clipped.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id == cached_texture_id => {
                    painted_cached_texture = true;
                }
                egui::Shape::Rect(rect) if rect.stroke.color == crate::ERROR => {
                    painted_error_border = true;
                }
                _ => {}
            }
        }
        assert!(
            painted_cached_texture,
            "cached preview texture must stay painted when config is temporarily None"
        );
        assert!(
            painted_error_border,
            "stale preview must attach a warn_hover indicator when config is None"
        );
    }

    #[test]
    fn revision_cache_reuses_parsed_snapshot_and_bumps_trigger_refresh() {
        let dir = TempConfigDir::new("rev-cache");
        let config_path = dir.0.join("config.toml");
        std::fs::write(&config_path, "").unwrap();

        let mut harness = build_preview_test_app(config_path);
        let parses_before = harness.state().preview.snapshot_parse_count;
        harness
            .state()
            .live
            .lock()
            .unwrap()
            .set_snapshot(test_snapshot_json());

        let size = Vec2::new(640.0, 320.0);
        wait_for_preview_frame(&mut harness, size, 0);
        let parses_after_first = harness.state().preview.snapshot_parse_count;
        let render_gen_after_first = harness.state().preview.render_generation;
        assert_eq!(parses_after_first, parses_before + 1);

        // Multiple unchanged frames must neither reparse snapshot JSON nor enqueue renders.
        for _ in 0..5 {
            let _ = run_preview_frame(&mut harness, size);
        }
        assert_eq!(
            harness.state().preview.snapshot_parse_count,
            parses_after_first,
            "unchanged snapshot_revision must not reparse snapshot JSON"
        );
        assert_eq!(
            harness.state().preview.render_generation,
            render_gen_after_first,
            "unchanged revisions and inputs must not trigger redundant renders"
        );

        // A popup stream frame bumps popup_revision: refreshes preview without reparsing snapshot.
        let mut last_gamepad = None;
        {
            let mut live = harness.state().live.lock().unwrap();
            assert!(live.apply_stream_frame(
                &json!({"type": "hello", "protocol": 1, "instance": "daemon-1"}),
                Instant::now(),
                &mut last_gamepad,
            ));
            assert!(live.apply_stream_frame(
                &json!({
                    "type": "popup",
                    "protocol": 1,
                    "instance": "daemon-1",
                    "sequence": 1,
                    "popup": {
                        "visible": true,
                        "mode": "manual",
                        "selection": {"output": "DP-1", "workspace_id": 7, "window_id": 12}
                    }
                }),
                Instant::now(),
                &mut last_gamepad,
            ));
        }
        let _ = run_preview_frame(&mut harness, size);
        assert_eq!(
            harness.state().preview.snapshot_parse_count,
            parses_after_first,
            "popup_revision bump alone must not reparse snapshot JSON"
        );
        assert!(
            harness.state().preview.render_generation > render_gen_after_first,
            "popup_revision bump must schedule a preview refresh"
        );

        // Bumping snapshot_revision reparses snapshot JSON and triggers a fresh render.
        let render_gen_after_popup = harness.state().preview.render_generation;
        harness
            .state()
            .live
            .lock()
            .unwrap()
            .set_snapshot(test_snapshot_json());
        let _ = run_preview_frame(&mut harness, size);
        assert_eq!(
            harness.state().preview.snapshot_parse_count,
            parses_after_first + 1
        );
        assert!(harness.state().preview.render_generation > render_gen_after_popup);
    }

    #[test]
    fn pending_render_does_not_poll_repaint_until_worker_completes() {
        let dir = TempConfigDir::new("no-poll-repaint");
        let config_path = dir.0.join("config.toml");
        std::fs::write(&config_path, "").unwrap();

        let mut harness = build_preview_test_app(config_path);
        let ctx = harness.ctx.clone();
        let repaints = Arc::new(AtomicUsize::new(0));
        let repaints_cb = Arc::clone(&repaints);
        ctx.set_request_repaint_callback(move |_| {
            repaints_cb.fetch_add(1, Ordering::Relaxed);
        });

        // Simulate an in-flight render with no result ready yet.
        harness.state_mut().preview.render_pending = true;
        repaints.store(0, Ordering::Relaxed);
        for _ in 0..5 {
            harness.state_mut().poll_preview(&ctx);
        }
        assert_eq!(
            repaints.load(Ordering::Relaxed),
            0,
            "poll_preview must not request repaints while waiting for worker result"
        );

        // Submitting a real render request wakes egui from the worker upon completion,
        // not synchronously inside request_preview_render.
        let snapshot = snapshot_from_json(&test_snapshot_json()).expect("snapshot");
        let config = Config::default();
        harness
            .state_mut()
            .request_preview_render(&ctx, &config, &snapshot, None, false, None);
        let deadline = Instant::now() + Duration::from_secs(5);
        while repaints.load(Ordering::Relaxed) == 0 {
            assert!(
                Instant::now() < deadline,
                "worker must call ctx.request_repaint() when render completes"
            );
            thread::sleep(Duration::from_millis(10));
        }
        harness.state_mut().poll_preview(&ctx);
        assert!(!harness.state().preview.render_pending);
        assert!(harness.state().preview.frame.is_some());
    }

    #[test]
    fn urgent_preview_marks_only_the_selected_window_in_a_copy() {
        let mut snapshot = snapshot_from_json(&json!({
            "outputs": [{
                "name": "DP-1",
                "width": 1920,
                "height": 1080,
                "workspaces": [{
                    "id": 7,
                    "index": 1,
                    "focused": true,
                    "windows": [
                        {"id": 11, "workspace_id": 7, "app_id": "one", "title": "One", "column": 0, "row": 0},
                        {"id": 12, "workspace_id": 7, "app_id": "two", "title": "Two", "column": 1, "row": 0}
                    ]
                }]
            }],
            "focused_window": 11
        }))
        .expect("snapshot parses");
        let selection = PreviewSelection {
            output: "DP-1".to_string(),
            workspace_id: 7,
            window_id: Some(12),
        };
        StudioApp::mark_preview_urgent(&mut snapshot, Some(&selection));
        assert!(!snapshot.window(11).expect("window 11").urgent);
        assert!(snapshot.window(12).expect("window 12").urgent);
    }

    #[test]
    fn preview_image_stays_inside_a_large_stage() {
        let size = preview_image_size(Vec2::new(1600.0, 900.0), Vec2::new(640.0, 240.0))
            .expect("large preview stage should have room");
        assert!(size.x <= 1598.0 && size.y <= 898.0);
        assert!((size.x / size.y - 640.0 / 240.0).abs() < 0.01);
    }

    #[test]
    fn preview_click_command_returns_without_waiting_for_slow_daemon_reply() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        struct SocketCleanup(PathBuf);
        impl Drop for SocketCleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }

        let socket = PathBuf::from(format!(
            "/tmp/niri-xmb-preview-test-{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).expect("bind test control socket");
        let _cleanup = SocketCleanup(socket.clone());

        let (received_tx, received_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept client");
            let mut line = String::new();
            let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
            reader.read_line(&mut line).expect("read command");
            let _ = received_tx.send(line);
            // Delay longer than the UI frame budget so a blocking caller would fail.
            thread::sleep(Duration::from_millis(250));
            let _ = stream.write_all(b"ok\n");
        });

        let mut preview = PreviewState::new();
        let started = Instant::now();
        preview.click(
            socket,
            PreviewTarget::Window {
                workspace_id: 7,
                window_id: 42,
            },
            Some("DP-1".to_string()),
        );
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(50),
            "preview click blocked the UI thread for {elapsed:?}"
        );
        assert_eq!(
            preview.selection,
            Some(PreviewSelection {
                output: "DP-1".to_string(),
                workspace_id: 7,
                window_id: Some(42),
            })
        );
        let line = received_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("worker delivered focus-window command");
        assert_eq!(line, "focus-window 42");
        server.join().expect("server thread finished");
    }

    #[test]
    fn preview_canvas_click_focuses_workspace_and_updates_selection() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        struct SocketCleanup(PathBuf);
        impl Drop for SocketCleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }

        let socket = PathBuf::from(format!(
            "/tmp/niri-xmb-preview-canvas-test-{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).expect("bind test control socket");
        let _cleanup = SocketCleanup(socket.clone());

        let (received_tx, received_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept client");
            let mut line = String::new();
            let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
            reader.read_line(&mut line).expect("read command");
            let _ = received_tx.send(line);
            let _ = stream.write_all(b"ok\n");
        });

        let mut preview = PreviewState::new();
        preview.click(
            socket,
            PreviewTarget::Canvas { workspace_id: 9 },
            Some("DP-1".to_string()),
        );
        assert_eq!(
            preview.selection,
            Some(PreviewSelection {
                output: "DP-1".to_string(),
                workspace_id: 9,
                window_id: None,
            })
        );
        let line = received_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("worker delivered focus-workspace command");
        assert_eq!(line, "focus-workspace 9");
        server.join().expect("server thread finished");
    }

    #[test]
    fn none_frame_latches_error_per_key_without_looping_and_recovers_on_change() {
        let dir = TempConfigDir::new("none-frame-latch");
        let config_path = dir.0.join("config.toml");
        std::fs::write(&config_path, "").unwrap();

        let mut harness = build_preview_test_app(config_path);
        harness
            .state()
            .live
            .lock()
            .unwrap()
            .set_snapshot(test_snapshot_json());

        // Replace preview worker channels with a controllable stub that returns None once.
        let (req_tx, req_rx) = mpsc::channel::<PreviewRequest>();
        let (res_tx, res_rx) = mpsc::channel::<PreviewResult>();
        {
            let app = harness.state_mut();
            app.preview.render_tx = req_tx;
            app.preview.render_rx = res_rx;
        }

        let size = Vec2::new(640.0, 320.0);
        let _ = run_preview_frame(&mut harness, size);
        let first_req = req_rx.try_recv().expect("initial render requested");
        let first_gen = first_req.generation;
        assert!(harness.state().preview.render_pending);

        // Deliver a None frame (renderer could not produce pixels).
        res_tx
            .send(PreviewResult {
                generation: first_gen,
                frame: None,
            })
            .unwrap();

        // Repeated frames with the same key must NOT resubmit requests in a loop.
        for _ in 0..5 {
            let _ = run_preview_frame(&mut harness, size);
        }
        assert!(
            req_rx.try_recv().is_err(),
            "failed None render must not retry while PreviewRenderKey is unchanged"
        );
        assert_eq!(harness.state().preview.render_generation, first_gen);
        assert!(!harness.state().preview.render_pending);
        assert!(harness.state().preview.render_error.is_some());

        // Changing model_revision changes PreviewRenderKey and retries once.
        harness.state_mut().model_revision = harness.state().model_revision.wrapping_add(1);
        let _ = run_preview_frame(&mut harness, size);
        let retry_req = req_rx
            .try_recv()
            .expect("changing key after failed render must retry once");
        assert!(retry_req.generation > first_gen);
        assert!(harness.state().preview.render_error.is_none());

        // Disconnecting the worker clears render_pending and surfaces an error.
        drop(res_tx);
        drop(req_rx);
        let ctx = harness.ctx.clone();
        harness.state_mut().poll_preview(&ctx);
        assert!(!harness.state().preview.render_pending);
        assert!(
            harness
                .state()
                .preview
                .render_error
                .as_deref()
                .is_some_and(|msg| msg.contains("stopped"))
        );
    }
}
