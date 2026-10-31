//! Bars page body and the small bar preview.

use crate::widgets::{NumericSpec, Unit, section_card};
use crate::{StudioApp, TEXT_MUTED, style_color, tt, validation};
use eframe::egui;
use egui::{Align, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use niri_xmb::config::{MAX_BAR_SCROLL_REPEAT_MS, MAX_BAR_THICKNESS_PX, MAX_LOGICAL_DIMENSION_PX};
use serde_json::Value;

impl StudioApp {
    pub(super) fn bars_fields(&mut self, ui: &mut Ui) {
        section_card(ui, "Bars", |ui| {
            self.bool_field(ui, "bars_enabled", "Enabled");
            ui.add_space(4.0);
            let count = self.model["bars"].as_array().map_or(0, Vec::len);
            if count == 0 {
                ui.label(RichText::new("No bars").size(11.0).color(TEXT_MUTED));
            }
            let mut remove = None;
            for index in 0..count {
                let label = self.model["bars"][index]["output"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let title = if label.is_empty() {
                    format!("Bar {}", index + 1)
                } else {
                    format!("Bar {} - {label}", index + 1)
                };
                let preview = self.model["bars"][index].clone();
                if index > 0 {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).size(12.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Delete").clicked() {
                            remove = Some(index);
                        }
                    });
                });
                ui.add_space(4.0);
                let base = format!("bars.{index}");
                let edge = self.model["bars"][index]["edge"].as_str().unwrap_or("top");
                let (max_width, max_height) = if matches!(edge, "left" | "right") {
                    (
                        u64::from(MAX_BAR_THICKNESS_PX),
                        u64::from(MAX_LOGICAL_DIMENSION_PX),
                    )
                } else {
                    (
                        u64::from(MAX_LOGICAL_DIMENSION_PX),
                        u64::from(MAX_BAR_THICKNESS_PX),
                    )
                };
                let wide = ui.available_width() >= 480.0;
                if wide {
                    ui.columns(2, |cols| {
                        self.bar_identity(&mut cols[0], &base, max_width, max_height);
                        self.bar_display(&mut cols[1], &base);
                    });
                } else {
                    self.bar_identity(ui, &base, max_width, max_height);
                    self.bar_display(ui, &base);
                }
                ui.add_space(6.0);
                self.bar_preview(ui, &preview, ui.available_width());
            }
            if let Some(index) = remove
                && let Some(bars) = self.model["bars"].as_array_mut()
            {
                bars.remove(index);
            }
            if tt(ui.button("Add bar"), "ui.action.add_bar").clicked() {
                let seed = self.output_seed("bars");
                if let Some(bars) = self.model["bars"].as_array_mut() {
                    bars.push(validation::default_bar(seed));
                }
            }
        });
    }

    fn bar_identity(&mut self, ui: &mut Ui, base: &str, max_width: u64, max_height: u64) {
        self.text_field(ui, &format!("{base}.output"), "Output");
        self.combo_field(
            ui,
            &format!("{base}.edge"),
            "Edge",
            &["top", "bottom", "left", "right"],
        );
        self.combo_field(
            ui,
            &format!("{base}.align"),
            "Align",
            &["start", "center", "end"],
        );
        self.u64_field(
            ui,
            &format!("{base}.width"),
            "Width",
            NumericSpec::new(1, max_width, 1.0, Unit::Px),
        );
        self.u64_field(
            ui,
            &format!("{base}.height"),
            "Height",
            NumericSpec::new(1, max_height, 1.0, Unit::Px),
        );
        self.i64_field(
            ui,
            &format!("{base}.margin"),
            "Margin",
            NumericSpec::new(0, i64::from(MAX_LOGICAL_DIMENSION_PX), 1.0, Unit::Px),
        );
        self.i64_field(
            ui,
            &format!("{base}.offset"),
            "Offset",
            NumericSpec::new(
                -i64::from(MAX_LOGICAL_DIMENSION_PX),
                i64::from(MAX_LOGICAL_DIMENSION_PX),
                1.0,
                Unit::Px,
            ),
        );
        self.bool_field(ui, &format!("{base}.allow_column_join"), "Column join");
    }

    fn bar_display(&mut self, ui: &mut Ui, base: &str) {
        self.bool_field(
            ui,
            &format!("{base}.show_workspace_labels"),
            "Workspace labels",
        );
        self.bool_field(ui, &format!("{base}.hide_empty_workspaces"), "Hide empty");
        self.bool_field(ui, &format!("{base}.show_capsule"), "Capsule");
        self.bool_field(
            ui,
            &format!("{base}.show_active_indicator"),
            "Active indicator",
        );
        self.bool_field(ui, &format!("{base}.scroll_to_switch"), "Wheel switches");
        self.bool_field(ui, &format!("{base}.scroll_wrap"), "Wheel wraps");
        self.bool_field(ui, &format!("{base}.scroll_reverse"), "Reverse wheel");
        self.u64_field(
            ui,
            &format!("{base}.scroll_repeat_ms"),
            "Wheel repeat",
            NumericSpec::new(0, MAX_BAR_SCROLL_REPEAT_MS, 1.0, Unit::Ms),
        );
    }

    fn bar_preview(&self, ui: &mut Ui, bar: &Value, max_width: f32) {
        let style = &self.model["style"];
        let width = bar["width"]
            .as_f64()
            .unwrap_or(420.0)
            .clamp(200.0, 640.0)
            .min(max_width.max(160.0) as f64) as f32;
        let height = bar["height"].as_f64().unwrap_or(38.0).clamp(18.0, 80.0) as f32;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let painter = ui.painter();
        let background = style_color(style["background"].as_str().unwrap_or(""));
        let border = style_color(style["border"].as_str().unwrap_or(""));
        let surface = style_color(style["surface"].as_str().unwrap_or(""));
        let hover = style_color(style["surface_hover"].as_str().unwrap_or(""));
        let accent = style_color(style["accent"].as_str().unwrap_or(""));
        painter.rect_filled(rect, 8.0, background);
        painter.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        for index in 0..4 {
            let center = Pos2::new(rect.min.x + 18.0 + index as f32 * 24.0, rect.center().y);
            painter.circle_filled(center, 7.0, if index == 0 { hover } else { surface });
            if bar["show_capsule"].as_bool().unwrap_or(false) {
                let capsule = Rect::from_min_size(
                    Pos2::new(rect.max.x - 58.0, rect.center().y - 5.0),
                    Vec2::new(28.0, 10.0),
                );
                painter.rect_filled(capsule, 5.0, accent);
            }
        }
        if bar["show_active_indicator"].as_bool().unwrap_or(false) {
            painter.circle_filled(Pos2::new(rect.max.x - 18.0, rect.center().y), 3.0, accent);
        }
    }
}
