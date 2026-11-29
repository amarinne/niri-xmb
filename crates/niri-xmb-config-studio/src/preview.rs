//! Live popup preview: rendering, hover targets, urgent simulation and clicks.

use crate::model::{array_len, map_len};
use crate::widgets::{SectionId, section_card_keyed};
use crate::{BORDER, StudioApp, TEXT_DIM, TEXT_MUTED, metric_chip, on_off};
use eframe::egui;
use egui::TextureHandle;
use egui::{
    Align, ColorImage, CursorIcon, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextureOptions, Ui, Vec2,
};
use niri_xmb::config::Config;
use niri_xmb::control_protocol::{ControlCommand, send_to_with_timeout};
use niri_xmb::preview::{
    PopupPreview, PreviewFrame, PreviewSelection, PreviewTarget, snapshot_from_json,
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// Everything the live popup preview remembers between frames.
pub(crate) struct PreviewState {
    texture: Option<TextureHandle>,
    frame: Option<PreviewFrame>,
    key: String,
    texture_generation: u64,
    hover: Option<PreviewTarget>,
    selection: Option<PreviewSelection>,
    selection_at: Instant,
    /// Local-only urgent styling simulation for the live preview.
    pub(crate) urgent: bool,
    /// Resolved config is reused until the editor model changes. Resolution
    /// includes the daemon's theme overlay and validation.
    config_revision: u64,
    config: Option<niri_xmb::config::Config>,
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
            key: String::new(),
            texture_generation: 0,
            hover: None,
            selection: None,
            selection_at: Instant::now(),
            urgent: false,
            config_revision: u64::MAX,
            config: None,
            render_generation: 0,
            render_tx: request_tx,
            render_rx: result_rx,
            command_tx,
            render_pending: false,
            render_error: None,
        }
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
            PreviewTarget::Workspace { workspace_id } => {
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
            PreviewTarget::Panel | PreviewTarget::Canvas { .. } => {}
        }
    }
}

impl StudioApp {
    pub(crate) fn popup_preview_card(&mut self, ui: &mut Ui) {
        section_card_keyed(
            ui,
            SectionId::PopupLivePreview.key(),
            "Live preview",
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(
                            "Rendered from the daemon's popup renderer; edits update live.",
                        )
                        .size(10.0)
                        .color(TEXT_MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if self.preview.urgent {
                            "Clear urgent simulation"
                        } else {
                            "Send urgent notice"
                        };
                        let urgent = ui.small_button(label);
                        self.content_focus.push((urgent.id, urgent.rect));
                        if urgent.clicked() {
                            self.preview.urgent = !self.preview.urgent;
                            self.preview.key.clear();
                        }
                    });
                });
                ui.add_space(6.0);
                let available = ui.available_size();
                let wide = available.x >= 760.0;
                let preview_height = available.y.min(if wide { 360.0 } else { 300.0 }).max(220.0);
                let preview_width = if wide {
                    (available.x * 0.62).clamp(280.0, 760.0)
                } else {
                    available.x.max(220.0)
                };
                if wide {
                    let meta_width = (available.x - preview_width - 14.0).max(160.0);
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(preview_width, preview_height),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_min_width(preview_width);
                                ui.set_min_height(preview_height);
                                self.live_xmb_preview(ui, Vec2::new(preview_width, preview_height));
                            },
                        );
                        ui.add_space(14.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(meta_width, preview_height),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_max_width(meta_width);
                                self.popup_preview_meta(ui);
                            },
                        );
                    });
                } else {
                    self.live_xmb_preview(ui, Vec2::new(preview_width, preview_height));
                    ui.add_space(10.0);
                    self.popup_preview_meta(ui);
                }
            },
        );
    }

    fn popup_preview_meta(&self, ui: &mut Ui) {
        ui.vertical(|ui| {
            ui.label(RichText::new("Current Panel").size(12.0).strong());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                metric_chip(
                    ui,
                    "outputs",
                    self.model["popup"]["outputs"].as_str().unwrap_or("focused"),
                );
                metric_chip(
                    ui,
                    "position",
                    self.model["popup"]["position"].as_str().unwrap_or("cursor"),
                );
                metric_chip(
                    ui,
                    "surface",
                    self.model["popup"]["surface_mode"]
                        .as_str()
                        .unwrap_or("fixed"),
                );
                metric_chip(
                    ui,
                    "labels",
                    on_off(self.model["popup"]["show_labels"].as_bool()),
                );
                metric_chip(
                    ui,
                    "titles",
                    on_off(self.model["popup"]["show_titles"].as_bool()),
                );
                metric_chip(
                    ui,
                    "anim",
                    format!(
                        "{} ms",
                        self.model["animation"]["panel_ms"].as_f64().unwrap_or(0.0)
                    ),
                );
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new("Click a window or workspace to focus it")
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
            if self.preview.urgent {
                crate::widgets::warn_hover(
                    ui,
                    ui.min_rect(),
                    "Urgent notice is simulated locally in this preview.",
                );
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                metric_chip(ui, "bars", array_len(&self.model["bars"]));
                metric_chip(
                    ui,
                    "placements",
                    array_len(&self.model["popup"]["placements"]),
                );
                metric_chip(
                    ui,
                    "navi binds",
                    map_len(&self.model["gamepad"]["navi"]["bindings"]),
                );
                metric_chip(ui, "popup verbs", map_len(&self.model["gamepad"]["popup"]));
            });
        });
    }

    fn live_xmb_preview(&mut self, ui: &mut Ui, max: Vec2) {
        self.poll_preview(ui.ctx());
        let live = self
            .live
            .lock()
            .map(|live| live.clone())
            .unwrap_or_default();
        let Some(snapshot) = snapshot_from_json(&live.snapshot) else {
            ui.label(
                RichText::new("Waiting for niri-xmb live snapshot")
                    .size(10.0)
                    .color(TEXT_DIM),
            );
            return;
        };
        if snapshot.outputs.is_empty() {
            ui.label(
                RichText::new("No outputs in live snapshot")
                    .size(10.0)
                    .color(TEXT_DIM),
            );
            return;
        }
        if self.preview.config_revision != self.model_revision {
            let config_dir = crate::model::expand_home(&self.config_path)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| Path::new(".").to_path_buf());
            self.preview.config =
                niri_xmb::config::Config::from_json_value(&self.model, &config_dir).ok();
            self.preview.config_revision = self.model_revision;
        }
        let Some(config) = self.preview.config.clone() else {
            let (rect, _) = ui.allocate_exact_size(max, Sense::hover());
            crate::widgets::warn_hover(ui, rect, "Preview cannot read the current config");
            return;
        };
        let live_selection = PreviewSelection::from_live(&live.status, &snapshot);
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
        let mode = live.status["mode"].as_str().unwrap_or("hidden");
        let input_active = matches!(mode, "manual" | "peek_armed");
        let key = format!(
            "revision={}\n{}\n{:?}\n{}\n{input_active}\nurgent={}\nstage={:.0}x{:.0}",
            self.model_revision, live.snapshot, selection, mode, self.preview.urgent, max.x, max.y
        );
        let render_snapshot = if self.preview.urgent {
            let mut snapshot = snapshot.clone();
            Self::mark_preview_urgent(&mut snapshot, selection.as_ref());
            snapshot
        } else {
            snapshot.clone()
        };
        if key != self.preview.key
            || (self.preview.texture.is_none() && !self.preview.render_pending)
        {
            self.preview.key = key;
            self.request_preview_render(
                ui.ctx(),
                &config,
                &render_snapshot,
                selection.as_ref(),
                input_active,
                None,
            );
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
                    self.preview
                        .frame
                        .as_ref()?
                        .zones
                        .iter()
                        .find(|zone| matches!(zone.target, PreviewTarget::Workspace { .. }))
                        .map(|zone| (zone.x + zone.width * 0.5, zone.y + zone.height * 0.5))
                })
                .flatten()
        });
        let target =
            pointer.and_then(|(x, y)| self.preview.frame.as_ref()?.target_at(x, y).cloned());
        if target != self.preview.hover {
            self.preview.hover = target.clone();
            self.request_preview_render(
                ui.ctx(),
                &config,
                &render_snapshot,
                selection.as_ref(),
                input_active,
                pointer,
            );
        }
        if matches!(
            target,
            Some(PreviewTarget::Window { .. } | PreviewTarget::Workspace { .. })
        ) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        let frame_rect = stage_rect.shrink(1.0);
        ui.painter().rect_stroke(
            frame_rect,
            5.0,
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
        if let Some(texture) = self.preview.texture.clone() {
            ui.painter().with_clip_rect(frame_rect).image(
                texture.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                crate::style::WHITE,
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
                    .or_else(|| snapshot.focused_output().map(str::to_string))
                    .or_else(|| snapshot.outputs.keys().next().cloned());
                self.preview_click(target, output);
            }
        }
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
        let _ = self.preview.render_tx.send(PreviewRequest {
            generation,
            config: config.clone(),
            snapshot: snapshot.clone(),
            selection: selection.cloned(),
            input_active,
            pointer,
        });
        ctx.request_repaint();
    }

    fn poll_preview(&mut self, ctx: &egui::Context) {
        let mut latest = None;
        while let Ok(result) = self.preview.render_rx.try_recv() {
            latest = Some(result);
        }
        let Some(result) = latest else {
            if self.preview.render_pending {
                ctx.request_repaint();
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

fn preview_image_size(max: Vec2, image: Vec2) -> Option<Vec2> {
    let inner = max - Vec2::splat(2.0);
    let scale = (inner.x / image.x).min(inner.y / image.y).min(1.0);
    (scale > 0.0).then_some(image * scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
}
