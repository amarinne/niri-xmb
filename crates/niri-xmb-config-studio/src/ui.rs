//! Command bar, navigation, actions, and section layout.

use crate::focus::{Chrome, NodeKind, paint_focus_ring, section_id};
use crate::live::StudioInputState;
use crate::model::expand_home;
use crate::style::{
    ACCENT, BG, BORDER, CARD, ERROR, FIELD_BG, NAV_BAR_RADIUS, NAV_RADIUS, NAV_SELECTED, NAV_TEXT,
    NAV_TEXT_SELECTED, OK, PANEL, TEXT, TEXT_DIM, TEXT_MUTED, WARN,
};
use crate::{
    Section, StudioApp, changes, prefs, snap_even_extent, snap_pos, snap_pos_center, snap_stroke,
    snap_to_pixel, tt,
};
use eframe::egui;
use egui::{
    Align, Align2, Color32, FontId, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use std::fs::{DirBuilder, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn next_preview_nonce() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Write the pending TOML preview to an owner-private path (`$XDG_RUNTIME_DIR`
/// when set, else a per-UID `0700` temp directory verified to be owned by the
/// current user) using atomic `0600` temp-file replacement so multi-user `/tmp`
/// collisions and symlink attacks are impossible.
pub(crate) fn write_pending_preview(content: &str) -> Result<PathBuf, String> {
    let default = changes::preview_path();
    let name = default
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("niri-xmb-config-preview.toml");
    let uid = unsafe { libc::geteuid() };
    let dir = if let Some(runtime) = niri_xmb::paths::runtime_dir() {
        runtime
    } else {
        let private_dir = std::env::temp_dir().join(format!("niri-xmb-studio-{uid}"));
        if std::fs::symlink_metadata(&private_dir).is_err() {
            let _ = DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&private_dir);
        }
        let verified = std::fs::symlink_metadata(&private_dir)
            .ok()
            .is_some_and(|meta| meta.file_type().is_dir() && meta.uid() == uid);
        if verified {
            private_dir
        } else {
            // Fallback: unique owner-only file created with O_EXCL in temp_dir.
            let unique = std::env::temp_dir().join(format!(
                "niri-xmb-preview-{uid}-{}-{}-{name}",
                std::process::id(),
                next_preview_nonce()
            ));
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&unique)
                .map_err(|error| format!("{}: {error}", unique.display()))?;
            file.write_all(content.as_bytes())
                .map_err(|error| format!("{}: {error}", unique.display()))?;
            return Ok(unique);
        }
    };
    let target = dir.join(name);
    let temp = dir.join(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        next_preview_nonce()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .map_err(|error| format!("{}: {error}", temp.display()))?;
    if let Err(error) = file.write_all(content.as_bytes()) {
        drop(file);
        let _ = std::fs::remove_file(&temp);
        return Err(format!("{}: {error}", target.display()));
    }
    drop(file);
    if let Err(error) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("{}: {error}", target.display()));
    }
    Ok(target)
}

pub(crate) fn metric_chip(ui: &mut Ui, label: &str, value: impl ToString) {
    struct Chip {
        label: String,
        value: String,
    }

    impl egui::Widget for Chip {
        fn ui(self, ui: &mut Ui) -> egui::Response {
            let label =
                ui.painter()
                    .layout_no_wrap(self.label, FontId::proportional(8.5), TEXT_DIM);
            let value = ui
                .painter()
                .layout_no_wrap(self.value, FontId::monospace(9.0), TEXT);
            let padding = 6.0;
            let gap = 4.0;
            let size = Vec2::new(padding * 2.0 + label.size().x + gap + value.size().x, 18.0);
            let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
            ui.painter().rect(
                rect,
                4.0,
                FIELD_BG,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
            let label_pos = Pos2::new(
                rect.left() + padding,
                rect.center().y - label.size().y * 0.5,
            );
            let value_pos = Pos2::new(
                rect.left() + padding + label.size().x + gap,
                rect.center().y - value.size().y * 0.5,
            );
            ui.painter().galley(label_pos, label, TEXT_DIM);
            ui.painter().galley(value_pos, value, TEXT);
            response
        }
    }

    ui.add(Chip {
        label: label.to_string(),
        value: value.to_string(),
    });
}

/// Both consumer icons scale with the rect's shorter side so a pair on one
/// line (pointer and wheel) has the same height and the same centre line.
pub(crate) fn draw_cursor_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let center = snap_pos_center(painter, rect.center());
    let size = snap_even_extent(painter, rect.width().min(rect.height()) * 0.9);
    // The arrow's bounding box centre is (0.41, 0.54) of `size`; centre that,
    // not the polygon origin, so it sits level with the wheel.
    let origin = snap_pos(painter, center - Vec2::new(size * 0.41, size * 0.54));
    let pts = [
        origin + Vec2::new(0.0, 0.0),
        origin + Vec2::new(size * 0.82, size * 0.60),
        origin + Vec2::new(size * 0.48, size * 0.60),
        origin + Vec2::new(size * 0.70, size * 1.02),
        origin + Vec2::new(size * 0.52, size * 1.08),
        origin + Vec2::new(size * 0.32, size * 0.68),
        origin + Vec2::new(0.0, size * 0.85),
    ]
    .map(|point| snap_pos(painter, point));
    painter.add(egui::Shape::convex_polygon(
        pts.to_vec(),
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 45),
        Stroke::new(snap_stroke(painter, 1.4_f32), color),
    ));
}

pub(crate) fn draw_scroll_wheel_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let center = snap_pos_center(painter, rect.center());
    let h = snap_even_extent(painter, rect.width().min(rect.height()) * 0.96);
    let w = snap_even_extent(painter, h * 0.62);
    let body_rect = Rect::from_center_size(center, Vec2::new(w, h));
    let stroke = snap_stroke(painter, 1.3_f32);
    painter.rect_filled(
        body_rect,
        w * 0.42,
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30),
    );
    painter.rect_stroke(
        body_rect,
        w * 0.42,
        Stroke::new(stroke, color),
        StrokeKind::Inside,
    );
    // Upper centre wheel capsule
    let wheel_center = snap_pos_center(painter, Pos2::new(center.x, center.y - h * 0.18));
    let wheel_rect = Rect::from_center_size(
        wheel_center,
        Vec2::new(
            snap_even_extent(painter, w * 0.25),
            snap_even_extent(painter, h * 0.33),
        ),
    );
    painter.rect_filled(wheel_rect, w * 0.125, color);
    // Subtle tick line below the wheel
    let tick_top = snap_pos_center(painter, Pos2::new(center.x, center.y + h * 0.14));
    let tick_bottom = snap_pos_center(painter, Pos2::new(center.x, center.y + h * 0.31));
    painter.line_segment(
        [tick_top, tick_bottom],
        Stroke::new(
            snap_stroke(painter, 1.0_f32),
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 120),
        ),
    );
}

/// Draw the history controls as vector icons instead of relying on a font's
/// Unicode arrow coverage. This keeps the buttons visible across systems.
fn history_icon_button(ui: &mut Ui, enabled: bool, redo: bool, key: &str) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("").min_size(Vec2::new(28.0, 24.0)),
    );
    let rect = response.rect.shrink2(Vec2::new(7.0, 5.0));
    let color = if enabled { TEXT } else { TEXT_DIM };
    let stroke = Stroke::new(snap_stroke(ui.painter(), 1.7_f32), color);
    let center = snap_pos_center(ui.painter(), rect.center());
    let radius = snap_to_pixel(
        ui.painter(),
        (rect.width().min(rect.height()) * 0.48).max(3.0),
    );
    let arc_rect = Rect::from_center_size(center, Vec2::new(radius * 2.0, radius * 1.65));
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = std::f32::consts::PI * 1.5;
    let mut points = Vec::with_capacity(25);
    for index in 0..=24 {
        let angle = start + sweep * index as f32 / 24.0;
        let unit = Vec2::new(angle.cos(), angle.sin());
        let point = Pos2::new(
            if redo {
                arc_rect.center().x - unit.x * arc_rect.width() * 0.5
            } else {
                arc_rect.center().x + unit.x * arc_rect.width() * 0.5
            },
            arc_rect.center().y + unit.y * arc_rect.height() * 0.5,
        );
        points.push(snap_pos(ui.painter(), point));
    }
    ui.painter().add(egui::Shape::line(points.clone(), stroke));
    let tip = points[points.len() - 1];
    let direction = if redo { 1.0 } else { -1.0 };
    let arrow = |dx: f32, dy: f32| snap_pos(ui.painter(), tip + Vec2::new(-direction * dx, dy));
    ui.painter().line_segment([tip, arrow(4.0, -3.0)], stroke);
    ui.painter().line_segment([tip, arrow(4.0, 3.0)], stroke);
    tt(response, key)
}

fn nav_item(ui: &mut Ui, selected: bool, label: &str) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, NAV_RADIUS, NAV_SELECTED);
        let bar = Rect::from_min_max(
            Pos2::new(rect.min.x, rect.min.y + 9.0),
            Pos2::new(rect.min.x + 3.0, rect.max.y - 9.0),
        );
        ui.painter().rect_filled(bar, NAV_BAR_RADIUS, ACCENT);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, NAV_RADIUS, crate::style::nav_hovered());
    }
    ui.painter().text(
        Pos2::new(rect.min.x + 13.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        if selected {
            NAV_TEXT_SELECTED
        } else {
            NAV_TEXT
        },
    );
    if response.hovered() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// A key name in a keycap frame for the hint bar.
fn keycap(ui: &mut Ui, label: &str) {
    egui::Frame::new()
        .fill(FIELD_BG)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(3.5)
        .inner_margin(egui::Margin {
            left: 5,
            right: 5,
            top: 1,
            bottom: 1,
        })
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(10.0).monospace().color(TEXT));
        });
}

/// Action-bar label for the standalone daemon restart (D9): a running
/// daemon is restarted, a missing one is started by the same command.
fn restart_daemon_label(running: bool) -> &'static str {
    if running {
        "Restart Daemon"
    } else {
        "Start Daemon"
    }
}

/// Id of the status line's click stop, shown while an error is pending.
/// Global (not salted by the parent) so the sidebar and the narrow bar agree.
pub(crate) fn status_stop_id() -> egui::Id {
    egui::Id::new("studio-action-status")
}

impl StudioApp {
    pub(crate) fn command_bar(&mut self, ctx: &egui::Context) {
        let bar = egui::TopBottomPanel::top("command-bar")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                let wide = ui.available_width() >= 760.0;
                if wide {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                        ui.painter().rect_filled(rect, 2.0, ACCENT);
                        ui.label(RichText::new("niri-xmb").size(15.0).strong());
                        ui.label(RichText::new("Config").size(10.5).color(TEXT_DIM));
                        ui.add_space(8.0);
                        let path_width = (ui.available_width() - 390.0).clamp(140.0, 620.0);
                        let path = ui.add(
                            egui::TextEdit::singleline(&mut self.config_path)
                                .desired_width(path_width)
                                .hint_text("~/.config/niri-xmb/config.toml"),
                        );
                        crate::focus::mark_local_text(ui, path.id);
                        self.chrome_stops.push((path.id, path.rect));
                        let load = tt(ui.button("Load"), "ui.action.load");
                        self.chrome_stops.push((load.id, load.rect));
                        if load.clicked() {
                            self.request_load();
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                        ui.painter().rect_filled(rect, 2.0, ACCENT);
                        ui.label(RichText::new("niri-xmb").size(15.0).strong());
                    });
                    ui.horizontal(|ui| {
                        let path_width = (ui.available_width() - 58.0).max(80.0);
                        let path = ui.add(
                            egui::TextEdit::singleline(&mut self.config_path)
                                .desired_width(path_width)
                                .hint_text("~/.config/niri-xmb/config.toml"),
                        );
                        crate::focus::mark_local_text(ui, path.id);
                        self.chrome_stops.push((path.id, path.rect));
                        let load = tt(ui.button("Load"), "ui.action.load");
                        self.chrome_stops.push((load.id, load.rect));
                        if load.clicked() {
                            self.request_load();
                        }
                    });
                }
            });
        let rect = bar.response.rect;
        self.focus.register_chrome(Chrome::Toolbar, rect);
    }

    /// Bottom bar, shown only when the window is too narrow for the sidebar.
    /// It carries the same controls as the sidebar footer, in one row.
    pub(crate) fn action_bar(&mut self, ctx: &egui::Context, wide: bool) {
        if wide {
            return;
        }
        let bar = egui::TopBottomPanel::bottom("action-bar")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    self.action_status(ui);
                    self.history_and_changes(ui);
                    ui.separator();
                    self.apply_mode_switch(ui, 78.0);
                    self.save_control(ui, 70.0);
                    self.restart_control(ui, 70.0);
                });
            });
        self.focus
            .register_chrome(Chrome::Actions, bar.response.rect);
    }

    /// Sidebar footer: status line, undo/redo + Changes, one Manual / Hot save
    /// switch, and the Save button only while saving is manual. Pinned to the
    /// bottom of the rail so the content area keeps its height.
    fn sidebar_actions(&mut self, ui: &mut Ui) {
        let actions = egui::Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    self.action_status(ui);
                    ui.add_space(6.0);
                    self.history_and_changes(ui);
                    ui.add_space(8.0);
                    ui.label(RichText::new("Save Mode").size(10.0).color(TEXT_DIM));
                    let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                    self.apply_mode_switch(ui, half);
                    ui.add_space(4.0);
                    let width = ui.available_width();
                    self.save_control(ui, width);
                    ui.add_space(4.0);
                    self.restart_control(ui, width);
                });
            });
        self.focus
            .register_chrome(Chrome::Actions, actions.response.rect);
    }

    /// Status text and palette colour for the action status line.
    /// Validation errors strictly own `"{n} to fix"`; action errors name the
    /// failed operation (`Save failed`, `Restart failed`, `Load failed`, or
    /// `Action failed`).
    pub(crate) fn action_status_display(&mut self) -> (String, Color32) {
        if !self.field_errors.is_empty() {
            (format!("{} to fix", self.field_errors.len()), ERROR)
        } else if !self.error.is_empty() {
            let label = self
                .error_kind
                .unwrap_or(crate::ActionErrorKind::Other)
                .label();
            (label.to_string(), ERROR)
        } else if let n @ 1.. = self.pending_count() {
            (format!("{n} unsaved"), WARN)
        } else if self.create_pending {
            ("Built-in defaults".to_string(), TEXT_MUTED)
        } else {
            ("All saved".to_string(), OK)
        }
    }

    /// Status line: pending count, invalid-field count, action failure, or
    /// "All saved", coloured to match. A save, load, or restart failure and a
    /// lost controller input path show as hover cards on this line. Clicking an
    /// error clears it.
    fn action_status(&mut self, ui: &mut Ui) {
        let has_action_error = !self.error.is_empty();
        let (text, color) = self.action_status_display();
        ui.horizontal(|ui| {
            let label = ui.label(RichText::new(text.as_str()).size(11.5).color(color));
            if has_action_error {
                let response = ui.interact(label.rect, status_stop_id(), Sense::click());
                crate::focus::mark_kind(ui, response.id, crate::focus::FieldKind::Action);
                crate::focus::mark_row(
                    ui,
                    egui::Rect::from_min_max(
                        response.rect.left_top(),
                        egui::pos2(response.rect.left(), response.rect.bottom()),
                    ),
                    text.as_str(),
                );
                self.chrome_stops.push((response.id, response.rect));
                crate::widgets::warn_hover(ui, response.rect, &self.error);
                if response.clicked() {
                    self.clear_action_error();
                    self.restart_failed = false;
                }
            }
            self.input_notice(ui);
        });
    }

    fn pending_count(&mut self) -> usize {
        let patch = self.patch().clone();
        let theme = self.theme_patch().clone();
        patch.set.len() + patch.remove.len() + theme.set.len() + theme.remove.len()
    }

    fn history_and_changes(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            // Three controls must fit the 184 px rail without widening it.
            ui.spacing_mut().item_spacing.x = 4.0;
            let can_undo = self.can_undo();
            let can_redo = !self.history_redo.is_empty();
            let undo = history_icon_button(ui, can_undo, false, "ui.action.undo");
            self.chrome_stops.push((undo.id, undo.rect));
            if undo.clicked() {
                self.undo();
            }
            let redo = history_icon_button(ui, can_redo, true, "ui.action.redo");
            self.chrome_stops.push((redo.id, redo.rect));
            if redo.clicked() {
                self.redo();
            }
            let changes = tt(
                ui.selectable_label(self.show_changes, "Changes"),
                "ui.action.changes",
            );
            self.chrome_stops.push((changes.id, changes.rect));
            if changes.clicked() {
                self.show_changes = !self.show_changes;
            }
        });
    }

    /// Manual and Hot save are alternatives, so they are one two-way switch.
    /// The choice is stored and survives a restart. Switching to Hot save
    /// applies the edits that are already pending.
    fn apply_mode_switch(&mut self, ui: &mut Ui, width: f32) {
        let before = self.hot_save;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (hot, label, key) in [
                (false, "Manual", "ui.action.save_manual"),
                (true, "Hot Save", "ui.action.hot_save"),
            ] {
                let button = egui::Button::selectable(self.hot_save == hot, label);
                let mode = tt(ui.add_sized([width, 22.0], button), key);
                self.chrome_stops.push((mode.id, mode.rect));
                if mode.clicked() {
                    self.hot_save = hot;
                }
            }
        });
        if self.hot_save != before {
            prefs::store_hot_save(self.hot_save);
            if self.hot_save {
                if self.dirty() && self.field_errors.is_empty() {
                    if self.save(true) {
                        self.hot_save_pending = false;
                    } else if self.is_busy() {
                        self.hot_save_pending = true;
                        if self.last_edit_at.is_none() {
                            self.last_edit_at = Some(std::time::Instant::now());
                        }
                    }
                }
            } else {
                self.hot_save_pending = false;
            }
        }
    }

    /// Restart the daemon from the config file on disk, without saving.
    /// Reads "Start daemon" while no daemon answers the control socket.
    fn restart_control(&mut self, ui: &mut Ui, width: f32) {
        let running = self
            .live
            .lock()
            .map(|live| live.daemon_running())
            .unwrap_or(true);
        let label = if self.restart_in_flight {
            "Restarting…"
        } else {
            restart_daemon_label(running)
        };
        let busy = self.is_busy();
        let restart = tt(
            ui.add_enabled(
                !busy,
                egui::Button::new(label).min_size(Vec2::new(width, 28.0)),
            ),
            "ui.action.restart_daemon",
        );
        self.chrome_stops.push((restart.id, restart.rect));
        if restart.clicked() {
            self.restart_daemon();
        }
    }

    /// Save button in Manual mode; reserves a fixed blank slot in Hot save
    /// mode so switching modes never shifts the action bar.
    fn save_control(&mut self, ui: &mut Ui, width: f32) {
        if self.hot_save {
            ui.allocate_space(Vec2::new(width, 28.0));
            return;
        }
        let can_save = self.can_save();
        let save = egui::Button::new(RichText::new("Save & Restart").strong().color(if can_save {
            crate::style::WHITE
        } else {
            TEXT_DIM
        }))
        .fill(if can_save {
            ACCENT.gamma_multiply(0.55)
        } else {
            FIELD_BG
        });
        let save_button = tt(
            ui.add_enabled(can_save, save.min_size(Vec2::new(width, 28.0))),
            "ui.action.save_restart",
        );
        self.chrome_stops.push((save_button.id, save_button.rect));
        if save_button.clicked() {
            self.save(true);
        }
    }

    /// Main menu rows with their enablement. Labels and enablement mirror
    /// the sidebar controls exactly, so the menu never offers what a button
    /// would refuse.
    fn menu_items(&self) -> Vec<(String, bool)> {
        let busy = self.is_busy();
        let running = self
            .live
            .lock()
            .map(|live| live.daemon_running())
            .unwrap_or(true);
        let restart = if self.restart_in_flight {
            "Restarting…".to_string()
        } else {
            restart_daemon_label(running).to_string()
        };
        vec![
            ("Save & Restart".to_string(), self.can_save()),
            ("Undo".to_string(), self.can_undo()),
            ("Redo".to_string(), !self.history_redo.is_empty()),
            (restart, !busy),
            ("Changes".to_string(), true),
            (
                if self.show_hints {
                    "Hide Key Hints"
                } else {
                    "Show Key Hints"
                }
                .to_string(),
                true,
            ),
        ]
    }

    /// Toggle the menu. Opening selects the first enabled row.
    pub(crate) fn toggle_menu(&mut self) {
        self.show_menu = !self.show_menu;
        self.menu_rect = Rect::NOTHING;
        if self.show_menu {
            let items = self.menu_items();
            self.menu_index = items.iter().position(|(_, enabled)| *enabled).unwrap_or(0);
        }
    }

    /// Move the menu selection over enabled rows, wrapping at the ends.
    pub(crate) fn menu_move(&mut self, delta: isize) {
        let items = self.menu_items();
        if items.iter().all(|(_, enabled)| !enabled) {
            return;
        }
        let len = items.len() as isize;
        let mut index = self.menu_index as isize;
        for _ in 0..items.len() {
            index = (index + delta).rem_euclid(len);
            if items[index as usize].1 {
                self.menu_index = index as usize;
                return;
            }
        }
    }

    /// Run the selected menu row, then close the menu.
    pub(crate) fn menu_activate(&mut self) {
        let items = self.menu_items();
        if !items
            .get(self.menu_index)
            .is_some_and(|(_, enabled)| *enabled)
        {
            return;
        }
        match self.menu_index {
            0 => {
                if self.save(true) {
                    self.hot_save_pending = false;
                }
            }
            1 => self.undo(),
            2 => self.redo(),
            3 => self.restart_daemon(),
            4 => self.show_changes = true,
            _ => {
                self.show_hints = !self.show_hints;
                prefs::store_show_hints(self.show_hints);
            }
        }
        self.show_menu = false;
        self.menu_rect = Rect::NOTHING;
    }

    /// The main menu (close at the rail). It floats over the content; a click outside closes
    /// it, using last frame's rect so the opening click never counts.
    pub(crate) fn main_menu(&mut self, ctx: &egui::Context) {
        if !self.show_menu {
            return;
        }
        if self.menu_rect != Rect::NOTHING
            && ctx.input(|input| {
                input.pointer.primary_clicked()
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|pos| !self.menu_rect.contains(pos))
            })
        {
            self.show_menu = false;
            self.menu_rect = Rect::NOTHING;
            return;
        }
        // The model may have changed while the menu stood open; keep the
        // selection on an enabled row.
        let items = self.menu_items();
        if items
            .get(self.menu_index)
            .is_none_or(|(_, enabled)| !enabled)
            && let Some(first) = items.iter().position(|(_, enabled)| *enabled)
        {
            self.menu_index = first;
        }
        let response = egui::Window::new("main-menu")
            .anchor(Align2::CENTER_TOP, [0.0, 8.0])
            .resizable(false)
            .collapsible(false)
            .title_bar(false)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(6)),
            )
            .show(ctx, |ui| {
                ui.set_min_width(220.0);
                for (index, (label, enabled)) in items.iter().enumerate() {
                    let row = ui
                        .add_enabled_ui(*enabled, |ui| {
                            ui.selectable_label(self.menu_index == index, label.as_str())
                        })
                        .inner;
                    if row.hovered() {
                        self.menu_index = index;
                    }
                    if row.clicked() {
                        self.menu_index = index;
                        self.menu_activate();
                    }
                }
            });
        if let Some(response) = response {
            self.menu_rect = response.response.rect;
        }
    }

    /// Floating confirmation prompt before Load discards unsaved edits.
    /// Keeps default focus on the safe "Keep Draft" choice (UX-R-049) without
    /// shifting persistent chrome layout.
    pub(crate) fn load_confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.load_confirm.clone() else {
            return;
        };
        if confirm.rect != egui::Rect::NOTHING
            && ctx.input(|input| {
                input.pointer.primary_clicked()
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|pos| !confirm.rect.contains(pos))
            })
        {
            self.cancel_load_confirm();
            return;
        }
        let mut keep_clicked = false;
        let mut discard_clicked = false;
        let mut next_selected = confirm.selected;
        let mut focus_default = confirm.focus_default;
        let response = egui::Window::new("load-confirm")
            .anchor(Align2::CENTER_TOP, [0.0, 48.0])
            .resizable(false)
            .collapsible(false)
            .title_bar(false)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                let heading =
                    crate::i18n::label_for_key("ui.action.confirm_load", "Discard Unsaved Edits?");
                ui.label(RichText::new(heading).size(12.5).strong().color(TEXT));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let keep_label =
                        crate::i18n::label_for_key("ui.action.keep_draft", "Keep Draft");
                    let keep = ui.button(keep_label);
                    if focus_default {
                        keep.request_focus();
                        focus_default = false;
                    }
                    if keep.hovered() {
                        next_selected = 0;
                    }
                    if next_selected == 0 {
                        paint_focus_ring(ui, keep.rect);
                    }
                    if keep.clicked() {
                        keep_clicked = true;
                    }

                    let discard_label =
                        crate::i18n::label_for_key("ui.action.discard_and_load", "Discard & Load");
                    let discard = ui.add(
                        egui::Button::new(RichText::new(discard_label).color(crate::style::WHITE))
                            .fill(WARN.gamma_multiply(0.55)),
                    );
                    if discard.hovered() {
                        next_selected = 1;
                    }
                    if next_selected == 1 {
                        paint_focus_ring(ui, discard.rect);
                    }
                    if discard.clicked() {
                        discard_clicked = true;
                    }
                });
            });
        if keep_clicked {
            self.cancel_load_confirm();
        } else if discard_clicked {
            self.confirm_load_discard();
        } else if let Some(state) = &mut self.load_confirm {
            state.selected = next_selected;
            state.focus_default = focus_default;
            if let Some(response) = response {
                state.rect = response.response.rect;
            }
        }
    }

    /// Hint bar state: the level name plus input/meaning pairs. Inputs are
    /// each verb's first configured input from the last source: pad glyphs
    /// after a pad verb, key names after a keyboard verb. Pure over app
    /// state so headless probes assert it without rendering.
    pub(crate) fn hint_state(&self) -> (String, Vec<(String, String)>) {
        use crate::focus::{FieldKind, ItemGroup, Level, NodeKind};
        use crate::verbs::{FieldEditKind, Verb, VerbSource};
        let keys = &self.verb_keys;
        let pad = self.last_source == VerbSource::Pad;
        let label = |verb: Verb| {
            if pad {
                keys.pad_label(verb, self.template)
            } else {
                keys.label(verb)
            }
        };
        let pair = |a: Verb, b: Verb| {
            let (a, b) = (label(a), label(b));
            // Two D-pad directions share one prefix: `D-pad left/right`.
            match (a.strip_prefix("D-pad "), b.strip_prefix("D-pad ")) {
                (Some(a), Some(b)) => format!("D-pad {a}/{b}"),
                _ => format!("{a}/{b}"),
            }
        };
        let hint = |key: String, verb: &str| (key, verb.to_string());
        let moves = if pad {
            keys.pad_directions_label(self.template)
        } else {
            keys.directions_label()
        };
        let confirm = label(Verb::Confirm);
        let close = label(Verb::Close);
        let pages = pair(Verb::Previous, Verb::Next);
        if self.load_confirm.is_some() {
            return (
                "Confirm".to_string(),
                vec![
                    hint(moves, "choose"),
                    hint(confirm, "confirm"),
                    hint(close, "keep draft"),
                ],
            );
        }
        if self.show_menu {
            return (
                "Menu".to_string(),
                vec![
                    hint(moves, "move"),
                    hint(confirm, "run"),
                    hint(close, "close"),
                ],
            );
        }
        if self.colour_edit.is_some() {
            return (
                "Colour".to_string(),
                vec![
                    hint(pair(Verb::Up, Verb::Down), "row"),
                    hint(pair(Verb::Left, Verb::Right), "change"),
                    hint(confirm, "pick swatch"),
                    hint(close, "done"),
                ],
            );
        }
        if self.osk.is_some() {
            return (
                "Keyboard".to_string(),
                vec![
                    hint(moves, "move"),
                    hint(confirm, "type"),
                    hint(close, "close"),
                ],
            );
        }
        if let Some(edit) = &self.field_edit {
            return match edit.kind {
                FieldEditKind::Number => (
                    "Edit".to_string(),
                    vec![
                        hint(pair(Verb::Left, Verb::Right), "step"),
                        hint(pair(Verb::Down, Verb::Up), "step x10"),
                        hint(confirm, "done"),
                        hint(close, "cancel"),
                    ],
                ),
                FieldEditKind::Choice => (
                    "List".to_string(),
                    vec![
                        hint(pair(Verb::Up, Verb::Down), "move"),
                        hint(confirm, "pick"),
                        hint(close, "cancel"),
                    ],
                ),
            };
        }
        // Native focus wins: while editing, keys type and close leaves.
        if self.native_focused {
            return ("Editing".to_string(), vec![hint(close, "done")]);
        }
        let Some(node) = self.focus.current() else {
            return (
                "Pointer".to_string(),
                vec![hint(moves, "show focus"), hint(close, "menu")],
            );
        };
        let has_pages = self.current_page().is_some() && self.section.pages().len() > 1;
        let (mode, act, back) = match (&node.kind, node.level()) {
            (NodeKind::Section(_), _) => ("Sections", "open", "menu"),
            (NodeKind::Page(_), _) => ("Pages", "open", "back"),
            (
                NodeKind::Group {
                    collapsed: true, ..
                },
                _,
            ) => ("Groups", "expand", "back"),
            (_, Level::Group) => ("Groups", "open", "back"),
            (NodeKind::Item(group, _), _) => (
                "Field",
                match group {
                    ItemGroup::Situations => "select",
                    ItemGroup::Callouts => "edit",
                    ItemGroup::Dock => "assign",
                },
                if *group == ItemGroup::Dock {
                    "close dock"
                } else {
                    "back"
                },
            ),
            (NodeKind::Field(kind), _) => (
                "Field",
                match kind {
                    FieldKind::Action => "run",
                    FieldKind::Toggle => "toggle",
                    FieldKind::Choice => "list",
                    FieldKind::Number => "edit",
                    FieldKind::Text => "type",
                    FieldKind::Colour => "colour",
                },
                "back",
            ),
            _ => ("Field", "run", "back"),
        };
        let mut hints = vec![hint(moves, "move")];
        hints.push(hint(confirm, act));
        hints.push(hint(close, back));
        if self.focus.path().contains(&ItemGroup::Situations.id()) {
            hints.push(hint(pages, "modset"));
        } else if has_pages {
            hints.push(hint(pages, "page"));
        }
        (mode.to_string(), hints)
    }

    /// Low-profile bottom footer bar with the active input mode and keycap
    /// hints. Reserves its own slim band so scrollable content never slides
    /// under a floating badge. Can be toggled off from the main menu. Key
    /// names are words because the studio font has no arrow glyphs.
    pub(crate) fn hint_bar(&self, ctx: &egui::Context) {
        if !self.show_hints {
            return;
        }
        let (mode, hints) = self.hint_state();
        egui::TopBottomPanel::bottom("hint-bar")
            .exact_height(26.0)
            .resizable(false)
            .show_separator_line(true)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 3)),
            )
            .show(ctx, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let width_id = ui.id().with("hint-bar-content-width");
                    let measured = ui
                        .data(|data| data.get_temp::<f32>(width_id))
                        .unwrap_or(0.0);
                    let pad = ((ui.available_width() - measured) * 0.5).max(0.0);
                    if pad > 0.0 {
                        ui.add_space(pad);
                    }
                    let start_x = ui.cursor().min.x;
                    ui.label(RichText::new(mode).size(10.0).strong().color(TEXT_MUTED));
                    ui.add_space(4.0);
                    for (index, (key, verb)) in hints.iter().enumerate() {
                        if index > 0 {
                            ui.add_space(4.0);
                        }
                        keycap(ui, key);
                        ui.label(RichText::new(verb).size(10.0).color(TEXT_DIM));
                    }
                    let width = (ui.cursor().min.x - start_x).max(0.0);
                    ui.data_mut(|data| data.insert_temp(width_id, width));
                    if (width - measured).abs() > 0.5 {
                        ctx.request_repaint();
                    }
                });
            });
    }

    /// Pending changes as a popover beside the sidebar footer. It floats over
    /// the content instead of taking a dock, and it re-validates with the
    /// daemon whenever the edits change.
    pub(crate) fn changes_popover(&mut self, ctx: &egui::Context, wide: bool) {
        if !self.show_changes {
            return;
        }
        let patch = self.patch().clone();
        let theme_patch = self.theme_patch().clone();
        let key = self.current_patch_key();
        let settled = !ctx.input(|input| input.pointer.any_down());
        if settled && self.checked_patch != key {
            self.start_validate(key, false);
        }
        let mut rows = changes::change_rows(&self.loaded, &patch, "config.toml");
        rows.extend(changes::change_rows(
            &self.theme_baseline(),
            &theme_patch,
            self.theme_file
                .as_ref()
                .map_or("theme file", |theme| theme.label.as_str()),
        ));
        let bottom_inset = if self.show_hints { 26.0 } else { 0.0 };
        let offset = if wide {
            [192.0, -(8.0 + bottom_inset)]
        } else {
            [8.0, -(48.0 + bottom_inset)]
        };
        let max_list = (ctx.screen_rect().height() * 0.5).max(120.0);
        let mut open = true;
        egui::Window::new("Pending Changes")
            .anchor(Align2::LEFT_BOTTOM, offset)
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .min_width(400.0)
            .max_width(400.0)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(crate::style::CARD_RADIUS)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let heading = ui.label(RichText::new("Pending Changes").size(12.5).strong());
                    crate::widgets::warn_hover(ui, heading.rect, &self.error);
                    if !rows.is_empty() {
                        egui::Frame::new()
                            .fill(FIELD_BG)
                            .stroke(Stroke::new(1.0_f32, BORDER))
                            .corner_radius(4.0)
                            .inner_margin(egui::Margin::symmetric(5, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(rows.len().to_string())
                                        .monospace()
                                        .size(10.0)
                                        .color(TEXT_MUTED),
                                );
                            });
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close = ui.small_button("Close");
                        self.chrome_stops.push((close.id, close.rect));
                        if close.clicked() {
                            open = false;
                        }
                    });
                });
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(6.0);
                if rows.is_empty() && !self.create_pending {
                    ui.label(RichText::new("Nothing to save.").color(TEXT_DIM));
                } else if rows.is_empty() {
                    ui.label(RichText::new("New config file").color(TEXT_DIM));
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);
                    self.open_actions(ui);
                } else {
                    ScrollArea::vertical()
                        .id_salt("patch-paths")
                        .max_height(max_list)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let mut last_file: Option<&str> = None;
                            for row in &rows {
                                if last_file != Some(row.file.as_str()) {
                                    if last_file.is_some() {
                                        ui.add_space(8.0);
                                    }
                                    ui.label(
                                        RichText::new(&row.file)
                                            .monospace()
                                            .size(9.5)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.add_space(3.0);
                                    last_file = Some(row.file.as_str());
                                }
                                crate::change_row(ui, row);
                            }
                        });
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);
                    self.open_actions(ui);
                }
            });
        if !open {
            self.show_changes = false;
        }
    }

    pub(crate) fn open_pending_preview_file(&mut self) {
        let result =
            write_pending_preview(&self.candidate).and_then(|path| changes::open_external(&path));
        if let Err(error) = result {
            self.set_action_error(crate::ActionErrorKind::Other, error);
        }
    }

    /// Open the validated candidate or the live file in the default editor, or
    /// the config folder in the file manager.
    fn open_actions(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let open_preview = ui.small_button("Open Pending TOML");
            self.chrome_stops.push((open_preview.id, open_preview.rect));
            if open_preview.clicked() {
                let key = self.current_patch_key();
                if !self.candidate.is_empty() && self.candidate_patch_key == key {
                    self.open_pending_preview_file();
                } else {
                    self.start_validate(key, true);
                }
            }
            let open_config = ui.small_button("Open Config");
            self.chrome_stops.push((open_config.id, open_config.rect));
            if open_config.clicked()
                && let Err(error) = changes::open_external(&expand_home(self.active_config_path()))
            {
                self.set_action_error(crate::ActionErrorKind::Other, error);
            }
            let show_folder = ui.small_button("Show Folder");
            self.chrome_stops.push((show_folder.id, show_folder.rect));
            if show_folder.clicked()
                && let Some(folder) = expand_home(self.active_config_path()).parent()
                && let Err(error) = changes::open_external(folder)
            {
                self.set_action_error(crate::ActionErrorKind::Other, error);
            }
        });
    }

    pub(crate) fn nav_rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("nav-rail")
            .exact_width(184.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(10, 12))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                for (index, (section, label)) in Section::ALL.into_iter().enumerate() {
                    if section == Section::Controller {
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);
                    }
                    let response = nav_item(ui, self.section == section, label);
                    self.focus.register_section(index, response.rect, label);
                    if self.focus.focused(section_id(index)) {
                        paint_focus_ring(ui, response.rect);
                    }
                    if response.clicked() {
                        self.focus.sync(section_id(index));
                        self.select_section(section);
                    }
                    ui.add_space(2.0);
                }
                // Push the actions card to the bottom of the rail. Its height
                // is measured the frame before, so the spacer follows it.
                let height_id = ui.id().with("actions-height");
                let height: f32 = ui.data(|data| data.get_temp(height_id)).unwrap_or(150.0);
                ui.add_space((ui.available_height() - height).max(8.0));
                let top = ui.cursor().min.y;
                self.sidebar_actions(ui);
                let used = ui.cursor().min.y - top;
                if (used - height).abs() > 0.5 {
                    ui.data_mut(|data| data.insert_temp(height_id, used));
                    ui.ctx().request_repaint();
                }
            });
    }

    pub(crate) fn nav_strip(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("nav-strip")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (index, (section, label)) in Section::ALL.into_iter().enumerate() {
                        if section == Section::Controller {
                            ui.separator();
                        }
                        let response = ui.selectable_label(self.section == section, label);
                        self.focus.register_section(index, response.rect, label);
                        if self.focus.focused(section_id(index)) {
                            paint_focus_ring(ui, response.rect);
                        }
                        if response.clicked() {
                            self.focus.sync(section_id(index));
                            self.select_section(section);
                        }
                    }
                });
            });
    }

    /// D9 notice: names why pad input cannot reach the studio, as a mark with
    /// a hover card beside the status. Skips the dead-daemon note while the
    /// studio itself is restarting the daemon.
    fn input_notice(&mut self, ui: &mut Ui) {
        let state = self
            .live
            .lock()
            .map(|live| live.studio_input_state())
            .unwrap_or(StudioInputState::Ok);
        if state == StudioInputState::Ok
            || (!self.saved_gamepad_enabled() && state != StudioInputState::NoReader)
            || (state == StudioInputState::DaemonDown
                && (self.save_in_flight || self.restart_in_flight))
        {
            return;
        }
        let title = if state == StudioInputState::DaemonDown && self.takeover.is_active() {
            "Fallback Controller Input"
        } else {
            "No Controller Input"
        };
        let body = match state {
            StudioInputState::Ok => return,
            StudioInputState::DaemonDown => {
                if let Some(name) = self.takeover.active_name() {
                    let display = self.takeover.active_display().unwrap_or("unknown device");
                    format!("Daemon not running. Pad input comes from {name} ({display}).")
                } else if let Some(error) = self.takeover.last_error() {
                    format!("Daemon not running. Fallback input failed: {error}")
                } else {
                    "Daemon not running. Start it to use controller input.".to_string()
                }
            }
            StudioInputState::GamepadOff => {
                "Gamepad input is off. Turn on Enabled on the Device tab, then save.".to_string()
            }
            StudioInputState::NoReader => {
                "A controller is connected, but the daemon opened no reader for it.".to_string()
            }
        };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "!",
            egui::FontId::proportional(12.0),
            WARN,
        );
        crate::widgets::warn_hover(ui, rect, format!("{title}\n{body}"));
    }

    pub(crate) fn content(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.pointer.any_pressed() || input.pointer.any_click()) {
            self.focus.cancel_scroll();
        }
        self.content_focus.clear();
        self.text_stops.clear();
        self.colour_stops.clear();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                // One scope for the lines above the page. egui salts a child
                // Ui's ids with the count of widgets drawn before it, so a
                // banner that appears or leaves would otherwise change every
                // page id: native focus, the ring path, and widget state
                // would be lost. The scope always counts as one widget. Its
                // content already ends with the breadcrumb's space, so the
                // scope adds no item spacing after it.
                let spacing = ui.spacing().item_spacing.y;
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = spacing;
                    self.breadcrumb_line(ui);
                    ui.add_space(6.0);
                });
                ui.spacing_mut().item_spacing.y = spacing;
                // Page keys scroll the content: no text edit in the studio
                // uses them, so they always mean scroll.
                let page = (self.content_visible_height - 64.0).max(120.0);
                // ScrollArea negates programmatic deltas at its sink, so
                // PageDown (offset grows) passes a negative delta.
                let scroll_delta = if self.peripherals_recording() {
                    0.0
                } else {
                    ui.input(|input| {
                        if input.key_pressed(egui::Key::PageDown) {
                            -page
                        } else if input.key_pressed(egui::Key::PageUp) {
                            page
                        } else {
                            0.0
                        }
                    })
                } + ctx
                    .data_mut(|data| data.remove_temp::<f32>(egui::Id::new("studio-verb-scroll")))
                    .unwrap_or(0.0);
                let mut area = ScrollArea::vertical().id_salt("section-scroll");
                if scroll_delta != 0.0
                    && let Some(id) = self.content_scroll_id
                {
                    // Page keys and Diagnostics verbs scroll the content; this is
                    // one of the two allowed scroll sites (see UX_RULES).
                    let offset = egui::scroll_area::State::load(ctx, id)
                        .unwrap_or_default()
                        .offset
                        .y;
                    area = area.vertical_scroll_offset(
                        (offset - scroll_delta).clamp(0.0, self.content_scroll_max),
                    );
                }
                let output = area
                    .scroll_source(egui::containers::scroll_area::ScrollSource {
                        drag: false,
                        ..Default::default()
                    })
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match self.section {
                            Section::Popup => self.popup_section(ui),
                            Section::Bars => self.bars_section(ui),
                            Section::Keyboard => self.keyboard_section(ui),
                            Section::Controller => self.controller_section(ui),
                            Section::FlyDigi => {
                                self.flydigi.show(ui, self.hot_save);
                                let stops = std::mem::take(&mut self.flydigi.content_stops);
                                self.content_focus.extend(stops);
                            }
                            Section::Tartarus => self.tartarus_section(ui),
                        }
                        ui.add_space(24.0);
                        if let Some(id) = crate::sections::list::take_focus_request(ui.ctx()) {
                            self.focus.sync_later(id);
                        }
                        // Page groups and fields ring here, clipped to the
                        // page, and scroll into view when the ring moves.
                        // Native focus shows the widget's own focus instead.
                        // Rail, chrome and item rings paint where they draw.
                        self.paint_page_ring(ui);
                    });
                #[cfg(test)]
                ctx.data_mut(|data| {
                    data.insert_temp(output.id.with("viewport"), output.inner_rect)
                });
                if self.focus.scroll_pending() {
                    self.focus.cancel_scroll();
                }
                self.content_scroll_id = Some(output.id);
                self.content_visible_height = output.inner_rect.height();
                self.content_scroll_max =
                    (output.content_size.y - output.inner_rect.height()).max(0.0);
            });
    }

    /// The breadcrumb over the page: where the verbs act. It stays above
    /// the scroll area, so it never scrolls away.
    fn breadcrumb_line(&self, ui: &mut Ui) {
        let active = self.focus.is_active();
        ui.label(
            RichText::new(self.breadcrumb())
                .size(11.0)
                .color(if active { TEXT_MUTED } else { TEXT_DIM }),
        );
    }

    /// Ring the focused page group or field and keep it in view.
    fn paint_page_ring(&self, ui: &mut Ui) {
        let Some(node) = self.focus.current() else {
            return;
        };
        let page_node = match &node.kind {
            NodeKind::Group { .. } | NodeKind::Items(_) | NodeKind::Item(_, _) => true,
            NodeKind::Field(_) => node
                .parent
                .and_then(|parent| self.focus.node(parent))
                .is_none_or(|parent| !matches!(parent.kind, NodeKind::Chrome(_))),
            _ => false,
        };
        if !page_node || self.native_focused {
            return;
        }
        // Native field rects are from this build; the tree still contains
        // last frame's geometry until register_tree runs after content.
        let rect = self
            .content_focus
            .iter()
            .find(|(id, _)| *id == node.id)
            .map_or(node.rect, |(_, rect)| *rect);
        let target = if self
            .focus
            .path()
            .contains(&crate::focus::ItemGroup::Dock.id())
        {
            crate::bindings::page_rects(ui.ctx()).dock.unwrap_or(rect)
        } else {
            rect
        };
        crate::focus::reveal_focus(ui, target, self.focus.scroll_pending());
        if matches!(node.kind, NodeKind::Group { .. } | NodeKind::Field(_)) {
            paint_focus_ring(ui, rect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StudioApp;
    use egui_kittest::Harness;
    use serde_json::json;

    const EXAMPLE_CONFIG: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../config/niri-xmb.toml.example"
    );

    /// Headless studio over a config file. `None` when the daemon binary is
    /// not built, so the caller skips instead of failing.
    fn studio_harness(
        size: [f32; 2],
        config: impl AsRef<std::path::Path>,
    ) -> Option<Harness<'static, StudioApp>> {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping headless studio test: build target/debug/niri-xmb first");
            return None;
        }
        let mut harness = Harness::builder()
            .with_size(size)
            .build_eframe(|cc| StudioApp::new(cc, config.as_ref().to_path_buf(), niri));
        harness.step();
        Some(harness)
    }

    #[test]
    fn restart_label_names_start_when_no_daemon_answers() {
        assert_eq!(restart_daemon_label(true), "Restart Daemon");
        assert_eq!(restart_daemon_label(false), "Start Daemon");
    }

    #[test]
    fn restart_with_an_invalid_config_surfaces_the_validation_error() {
        let Some(mut harness) = studio_harness([1280.0, 900.0], EXAMPLE_CONFIG) else {
            return;
        };
        // The CLI validates before stopping anything, so pointing the studio
        // at a broken file exercises the failure path without touching the
        // live daemon.
        let dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-restart");
        std::fs::create_dir_all(&dir).expect("scratch dir under target/");
        let broken = dir.join("invalid.toml");
        std::fs::write(&broken, "not = [valid toml\n").expect("write broken config");
        {
            let app = harness.state_mut();
            app.loaded_config_path = broken.display().to_string();
            app.restart_daemon();
            assert!(app.restart_in_flight);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            {
                let app = harness.state_mut();
                app.poll_restart();
                if !app.restart_in_flight {
                    break;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "restart worker never replied"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let app = harness.state_mut();
        assert!(app.restart_failed);
        assert!(
            app.error.contains("config validation failed"),
            "unexpected restart error: {}",
            app.error
        );
    }

    #[test]
    fn restart_success_clears_only_a_restart_error() {
        let Some(mut harness) = studio_harness([1280.0, 900.0], EXAMPLE_CONFIG) else {
            return;
        };
        let app = harness.state_mut();
        // A validation error from pending edits survives a successful restart.
        app.error = "some field error".to_string();
        app.restart_failed = false;
        let generation = app.restart_generation;
        app.restart_tx
            .send(crate::RestartResult {
                generation,
                result: json!({"ok": true}),
            })
            .expect("restart channel open");
        app.poll_restart();
        assert_eq!(app.error, "some field error");
        assert!(!app.restart_failed);
        // A failed restart records its error; the next success clears it.
        app.restart_tx
            .send(crate::RestartResult {
                generation,
                result: json!({"ok": false, "error": "daemon did not become ready within 5 seconds"}),
            })
            .expect("restart channel open");
        app.poll_restart();
        assert!(app.restart_failed);
        assert!(!app.error.is_empty());
        app.restart_tx
            .send(crate::RestartResult {
                generation,
                result: json!({"ok": true}),
            })
            .expect("restart channel open");
        app.poll_restart();
        assert!(app.error.is_empty());
        assert!(!app.restart_failed);
    }

    #[test]
    fn layout_edits_gamepad_hints_and_resolves_the_drawing() {
        use crate::controller::Template;
        use crate::live::LiveState;
        let Some(mut harness) = studio_harness([1280.0, 900.0], EXAMPLE_CONFIG) else {
            return;
        };
        let app = harness.state_mut();
        // The Layout switch writes the config model, not a view-local field.
        app.set_hints("playstation");
        assert_eq!(app.model["gamepad"]["button_glyphs"], json!("playstation"));
        app.sync_history();
        assert!(app.dirty(), "a Layout pick must be a pending edit");
        // An explicit choice draws that family whatever pad is connected.
        let live = LiveState {
            status: json!({"gamepad": {"hints_resolved": "xbox"}}),
            ..Default::default()
        };
        app.sync_template_from_hints(&live);
        assert_eq!(app.template, Template::Ds4);
        // Auto follows the live pad, Xbox when nothing resolved.
        app.set_hints("auto");
        let live = LiveState {
            status: json!({"gamepad": {"hints_resolved": "nintendo"}}),
            ..Default::default()
        };
        app.sync_template_from_hints(&live);
        assert_eq!(app.template, Template::Switch);
        app.sync_template_from_hints(&LiveState::default());
        assert_eq!(app.template, Template::Xbox);
    }
}
