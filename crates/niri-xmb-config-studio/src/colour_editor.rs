//! D8 colour editor: swatches plus hue, saturation, value and alpha sliders.
//!
//! Pad confirm (or F9) opens it on a focused colour stop. It owns the verbs
//! while open, like the on-screen keyboard. Up and Down
//! pick a row, Left and Right change it, and every change writes the model
//! at once. The pointer works too: each row is a slider and each swatch a
//! button.

use crate::model::{get_path, set_json_path};
use crate::style::{ACCENT, BORDER, PANEL, TEXT, TEXT_MUTED};
use crate::{StudioApp, color_to_hex, style_color};
use eframe::egui;
use egui::ecolor::Hsva;
use egui::{Align2, Color32, RichText, Sense, Stroke, Vec2};
use serde_json::Value;

/// Rows: hue, saturation, value, alpha, then the swatch row.
pub(crate) const ROWS: usize = 5;
const SWATCH_ROW: usize = 4;

/// Preset swatches: neutrals, then one per hue family.
pub(crate) const SWATCHES: [(u8, u8, u8); 12] = [
    (255, 255, 255),
    (200, 200, 200),
    (128, 128, 128),
    (32, 32, 32),
    (0, 0, 0),
    (229, 72, 77),
    (245, 165, 36),
    (247, 220, 111),
    (70, 167, 88),
    (18, 165, 148),
    (62, 99, 221),
    (142, 78, 198),
];

/// Open editor: the model path it edits, the selected row and swatch.
#[derive(Clone, Debug)]
pub(crate) struct ColourEditState {
    pub path: String,
    pub row: usize,
    pub swatch: usize,
}

/// Hue moves in 5 degree steps; the other channels in 2 percent steps.
const HUE_STEP: f32 = 5.0 / 360.0;
const CHANNEL_STEP: f32 = 0.02;

impl StudioApp {
    /// The colour path of the focused Content stop, when it is a colour box
    /// or its swatch button.
    pub(crate) fn colour_target_at_focus(&self) -> Option<String> {
        let index = self.focused_stop()?;
        self.colour_stops
            .iter()
            .find(|(stop, _)| *stop == index)
            .map(|(_, path)| path.clone())
    }

    fn colour_hsva(&self, path: &str) -> Hsva {
        let value = get_path(&self.model, path)
            .and_then(Value::as_str)
            .unwrap_or("");
        let [r, g, b, a] = style_color(value).to_srgba_unmultiplied();
        Hsva::from_srgba_unmultiplied([r, g, b, a])
    }

    fn colour_write(&mut self, path: &str, hsva: Hsva) {
        let [r, g, b, a] = hsva.to_srgba_unmultiplied();
        let hex = color_to_hex(Color32::from_rgba_unmultiplied(r, g, b, a));
        set_json_path(&mut self.model, path, Value::String(hex));
    }

    /// Up/Down: pick a row, wrapping.
    pub(crate) fn colour_move_row(&mut self, delta: isize) {
        if let Some(state) = self.colour_edit.as_mut() {
            state.row = (state.row as isize + delta).rem_euclid(ROWS as isize) as usize;
        }
    }

    /// Left/Right: change the selected channel, or pick the next swatch.
    pub(crate) fn colour_adjust(&mut self, direction: isize) {
        let Some(state) = self.colour_edit.clone() else {
            return;
        };
        if state.row == SWATCH_ROW {
            let len = SWATCHES.len() as isize;
            if let Some(open) = self.colour_edit.as_mut() {
                open.swatch = (open.swatch as isize + direction).rem_euclid(len) as usize;
            }
            return;
        }
        let mut hsva = self.colour_hsva(&state.path);
        let sign = direction as f32;
        match state.row {
            0 => hsva.h = (hsva.h + sign * HUE_STEP).rem_euclid(1.0),
            1 => hsva.s = (hsva.s + sign * CHANNEL_STEP).clamp(0.0, 1.0),
            2 => hsva.v = (hsva.v + sign * CHANNEL_STEP).clamp(0.0, 1.0),
            _ => hsva.a = (hsva.a + sign * CHANNEL_STEP).clamp(0.0, 1.0),
        }
        self.colour_write(&state.path, hsva);
    }

    /// Enter: apply the selected swatch on the swatch row, otherwise done.
    pub(crate) fn colour_activate(&mut self) {
        let Some(state) = self.colour_edit.clone() else {
            return;
        };
        if state.row == SWATCH_ROW {
            self.colour_apply_swatch(&state.path, state.swatch);
        } else {
            self.colour_edit = None;
        }
    }

    /// Set the RGB of a swatch and keep the current alpha.
    fn colour_apply_swatch(&mut self, path: &str, index: usize) {
        let (r, g, b) = SWATCHES[index];
        let alpha = self.colour_hsva(path).a;
        let mut hsva = Hsva::from_srgb([r, g, b]);
        hsva.a = alpha;
        self.colour_write(path, hsva);
    }

    /// The editor window. A click outside it closes it, judged by last
    /// frame's rect so the opening click never counts.
    pub(crate) fn colour_window(&mut self, ctx: &egui::Context) {
        let Some(state) = self.colour_edit.clone() else {
            return;
        };
        if ctx.input(|input| {
            input.pointer.primary_clicked()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !self.colour_rect.contains(pos))
        }) {
            self.colour_edit = None;
            return;
        }
        let mut hsva = self.colour_hsva(&state.path);
        let before = hsva;
        let mut picked = None;
        let mut selected_row = None;
        let response = egui::Window::new("colour-editor")
            .anchor(Align2::CENTER_BOTTOM, [0.0, -40.0])
            .resizable(false)
            .collapsible(false)
            .title_bar(false)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                ui.set_min_width(320.0);
                ui.spacing_mut().slider_width = 200.0;
                let [r, g, b, a] = hsva.to_srgba_unmultiplied();
                ui.horizontal(|ui| {
                    let (swatch, _) = ui.allocate_exact_size(Vec2::new(44.0, 28.0), Sense::hover());
                    ui.painter().rect_filled(
                        swatch,
                        4.0,
                        Color32::from_rgba_unmultiplied(r, g, b, a),
                    );
                    ui.painter().rect_stroke(
                        swatch,
                        4.0,
                        Stroke::new(1.0_f32, BORDER),
                        egui::StrokeKind::Inside,
                    );
                    ui.label(
                        RichText::new(color_to_hex(Color32::from_rgba_unmultiplied(r, g, b, a)))
                            .monospace()
                            .size(13.0)
                            .color(TEXT),
                    );
                });
                ui.add_space(6.0);
                let rows: [(&str, &mut f32); 4] = [
                    ("Hue", &mut hsva.h),
                    ("Saturation", &mut hsva.s),
                    ("Value", &mut hsva.v),
                    ("Alpha", &mut hsva.a),
                ];
                for (index, (label, value)) in rows.into_iter().enumerate() {
                    let active = state.row == index;
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [80.0, 20.0],
                            egui::Label::new(RichText::new(label).size(11.0).color(if active {
                                TEXT
                            } else {
                                TEXT_MUTED
                            })),
                        );
                        let slider = ui.add(
                            egui::Slider::new(value, 0.0..=1.0)
                                .show_value(false)
                                .trailing_fill(active),
                        );
                        if slider.dragged() {
                            selected_row = Some(index);
                        }
                    });
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                    for (index, (r, g, b)) in SWATCHES.iter().enumerate() {
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
                        ui.painter()
                            .rect_filled(rect, 4.0, Color32::from_rgb(*r, *g, *b));
                        let chosen = state.row == SWATCH_ROW && state.swatch == index;
                        ui.painter().rect_stroke(
                            rect,
                            4.0,
                            Stroke::new(
                                if chosen { 2.0_f32 } else { 1.0_f32 },
                                if chosen { ACCENT } else { BORDER },
                            ),
                            egui::StrokeKind::Outside,
                        );
                        if response.clicked() {
                            picked = Some(index);
                        }
                    }
                });
            });
        if let Some(response) = response {
            self.colour_rect = response.response.rect;
        }
        if let Some(index) = picked {
            if let Some(open) = self.colour_edit.as_mut() {
                open.row = SWATCH_ROW;
                open.swatch = index;
            }
            self.colour_apply_swatch(&state.path, index);
            return;
        }
        if hsva != before {
            self.colour_write(&state.path, hsva);
        }
        if let (Some(index), Some(open)) = (selected_row, self.colour_edit.as_mut()) {
            open.row = index;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swatches_are_distinct() {
        let mut seen = std::collections::HashSet::new();
        for swatch in SWATCHES {
            assert!(seen.insert(swatch), "duplicate swatch {swatch:?}");
        }
    }

    #[test]
    fn hue_step_wraps_a_full_turn_in_72_steps() {
        let mut hue = 0.25_f32;
        for _ in 0..72 {
            hue = (hue + HUE_STEP).rem_euclid(1.0);
        }
        assert!((hue - 0.25).abs() < 1e-4);
    }
}
