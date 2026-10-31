//! Panel, placements, behavior, peek and animation page bodies.

use crate::widgets::{NumericSpec, Unit, section_card};
use crate::{
    ANIMATION_SLIDER_MAX_MS, ANIMATION_SLIDER_MIN_MS, ANIMATION_SLIDER_STEP_MS, PopupTab,
    StudioApp, TEXT_DIM, TEXT_MUTED, TIMING_SLIDER_MAX_MS, TIMING_SLIDER_MIN_MS,
    TIMING_SLIDER_STEP_MS, card, mini_heading, tt, validation,
};
use eframe::egui;
use egui::{Align, Layout, RichText, Ui, Vec2};
use niri_xmb::config::{ConfigLengthKind, MAX_DURATION_MS, MAX_LOGICAL_DIMENSION_PX};

impl StudioApp {
    fn behavior_fields(&mut self, ui: &mut Ui) {
        if ui.available_width() >= 900.0 {
            ui.columns(3, |cols| {
                self.behavior_input(&mut cols[0]);
                self.behavior_close(&mut cols[1]);
                self.behavior_drop(&mut cols[2]);
            });
        } else {
            self.behavior_input(ui);
            ui.add_space(8.0);
            self.behavior_close(ui);
            ui.add_space(8.0);
            self.behavior_drop(ui);
        }
    }

    fn behavior_input(&mut self, ui: &mut Ui) {
        mini_heading(ui, "Input");
        self.segmented_field(
            ui,
            "behavior.navigation",
            "Navigation",
            &["deferred", "live"],
        );
        self.bool_field(ui, "behavior.move_popup", "Border drag");
        self.f32_field(
            ui,
            "behavior.popup_grab_region",
            "Grab region",
            NumericSpec::new(0.0, f64::from(MAX_LOGICAL_DIMENSION_PX), 1.0, Unit::Px),
        );
        self.f32_field(
            ui,
            "behavior.drag_threshold",
            "Drag threshold",
            NumericSpec::new(0.0, f64::from(MAX_LOGICAL_DIMENSION_PX), 0.5, Unit::Px),
        );
    }

    fn behavior_close(&mut self, ui: &mut Ui) {
        mini_heading(ui, "Close when");
        self.bool_field(ui, "behavior.close_on_outside_click", "Outside click");
        self.bool_field(ui, "behavior.replay_outside_click", "Replay outside");
        self.bool_field(ui, "behavior.close_on_window_click", "Window click");
        self.bool_field(ui, "behavior.close_on_workspace_click", "Workspace click");
        self.bool_field(ui, "behavior.close_on_drop", "Drop");
        self.bool_field(
            ui,
            "behavior.close_on_external_focus_change",
            "External focus",
        );
        self.bool_field(ui, "behavior.close_on_escape", "Escape");
    }

    fn behavior_drop(&mut self, ui: &mut Ui) {
        mini_heading(ui, "Drop behavior");
        self.bool_field(ui, "behavior.empty_drop_floats", "Empty drop floats");
        self.bool_field(ui, "behavior.floating_drop_tiles", "Floating drop tiles");
        self.bool_field(ui, "behavior.focus_after_drop", "Focus after drop");
        self.bool_field(
            ui,
            "behavior.snap_cursor_after_drop",
            "Snap cursor after drop",
        );
    }

    pub(crate) fn popup_section(&mut self, ui: &mut Ui) {
        self.section_header(ui);
        let width = ui.available_width();
        if width >= 960.0 {
            let preview_width = (width * 0.44).clamp(420.0, 680.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(preview_width);
                    self.popup_preview_card(ui);
                });
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    card(ui, |ui| self.popup_tabs_panel(ui));
                });
            });
        } else {
            self.popup_preview_card(ui);
            ui.add_space(8.0);
            card(ui, |ui| self.popup_tabs_panel(ui));
        }
    }

    fn popup_tabs_panel(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for tab in PopupTab::ALL {
                let selected = self.popup_tab == tab;
                let response = ui.selectable_label(selected, tab.label());
                if response.clicked() {
                    self.popup_tab = tab;
                }
            }
        });
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);
        match self.popup_tab {
            PopupTab::PanelPlacements => self.panel_placements_fields(ui),
            PopupTab::BehaviorPeekAnimation => self.behavior_peek_animation_fields(ui),
            PopupTab::Theme => self.style_fields(ui),
            PopupTab::Bars => self.bars_fields(ui),
        }
    }

    fn panel_placements_fields(&mut self, ui: &mut Ui) {
        section_card(ui, "Panel", |ui| self.popup_panel_fields(ui));
        section_card(ui, "Placements", |ui| self.placements_ui(ui));
    }

    fn behavior_peek_animation_fields(&mut self, ui: &mut Ui) {
        section_card(ui, "Behavior", |ui| self.behavior_fields(ui));
        section_card(ui, "Peek", |ui| self.popup_peek_fields(ui));
        section_card(ui, "Animation", |ui| self.popup_animation_fields(ui));
    }

    fn popup_panel_fields(&mut self, ui: &mut Ui) {
        self.show_exact_field_error(ui, "popup");
        let combined = self.model["popup"]["outputs"]
            .as_str()
            .is_some_and(|outputs| outputs == "combined");
        let wide = ui.available_width() >= 480.0;
        if wide {
            ui.columns(2, |cols| {
                mini_heading(&mut cols[0], "Panel surface");
                self.panel_surface(&mut cols[0]);
                self.panel_timing(&mut cols[0]);
                mini_heading(&mut cols[1], "Placement and canvas");
                self.panel_placement(&mut cols[1], combined);
                self.panel_labels(&mut cols[1]);
            });
        } else {
            self.panel_surface(ui);
            self.panel_placement(ui, combined);
            self.panel_timing(ui);
            self.panel_labels(ui);
        }
    }

    fn panel_surface(&mut self, ui: &mut Ui) {
        self.segmented_field(
            ui,
            "popup.outputs",
            "Outputs",
            &["focused", "all", "combined"],
        );
        self.segmented_field(
            ui,
            "popup.surface_mode",
            "Surface",
            &["fixed", "follow_active", "mirror"],
        );
        self.segmented_field(
            ui,
            "popup.position",
            "Position",
            &["cursor", "fixed", "center", "anchored"],
        );
        self.length_field(
            ui,
            "popup.width",
            ConfigLengthKind::Dimension,
            "Panel width",
        );
        self.length_field(ui, "popup.height", ConfigLengthKind::Dimension, "Height");
    }

    fn panel_timing(&mut self, ui: &mut Ui) {
        self.u64_field(
            ui,
            "popup.follow_delay_ms",
            "Follow delay",
            NumericSpec::new(
                TIMING_SLIDER_MIN_MS,
                TIMING_SLIDER_MAX_MS,
                TIMING_SLIDER_STEP_MS as f64,
                Unit::Ms,
            ),
        );
    }

    fn panel_labels(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "popup.show_labels", "Labels");
        self.bool_field(ui, "popup.show_titles", "Titles");
    }

    fn panel_placement(&mut self, ui: &mut Ui, combined: bool) {
        self.length_field(ui, "popup.fixed_x", ConfigLengthKind::Offset, "Fixed X");
        self.length_field(ui, "popup.fixed_y", ConfigLengthKind::Offset, "Fixed Y");
        ui.label(
            RichText::new(if combined {
                "Combined output canvas"
            } else {
                "Combined output canvas (inactive for focused/all)"
            })
            .size(10.0)
            .color(TEXT_DIM),
        );
        ui.add_enabled_ui(combined, |ui| {
            self.length_field(
                ui,
                "popup.canvas_width",
                ConfigLengthKind::Dimension,
                "Canvas width",
            );
            self.length_field(
                ui,
                "popup.canvas_height",
                ConfigLengthKind::Dimension,
                "Canvas height",
            );
        });
    }

    fn popup_peek_fields(&mut self, ui: &mut Ui) {
        let wide = ui.available_width() >= 480.0;
        if wide {
            ui.columns(2, |cols| {
                self.peek_linger(&mut cols[0]);
                self.peek_grace(&mut cols[1]);
            });
        } else {
            self.peek_linger(ui);
            self.peek_grace(ui);
        }
    }

    fn peek_linger(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "peek.enabled", "Enabled");
        self.u64_field(
            ui,
            "peek.duration_ms",
            "Peek linger",
            NumericSpec::new(0, MAX_DURATION_MS, 25.0, Unit::Ms),
        );
        self.bool_field(ui, "peek.pointer_promote", "Pointer promote");
    }

    fn peek_grace(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "peek.move_popup", "Border move");
        self.u64_field(
            ui,
            "peek.arm_grace_ms",
            "Arm grace",
            NumericSpec::new(
                TIMING_SLIDER_MIN_MS,
                TIMING_SLIDER_MAX_MS,
                TIMING_SLIDER_STEP_MS as f64,
                Unit::Ms,
            ),
        );
        self.u64_field(
            ui,
            "peek.demote_ms",
            "Demote linger",
            NumericSpec::new(
                TIMING_SLIDER_MIN_MS,
                TIMING_SLIDER_MAX_MS,
                TIMING_SLIDER_STEP_MS as f64,
                Unit::Ms,
            ),
        );
    }

    fn popup_animation_fields(&mut self, ui: &mut Ui) {
        let wide = ui.available_width() >= 480.0;
        if wide {
            ui.columns(2, |cols| {
                self.animation_transition(&mut cols[0]);
                self.animation_scroll(&mut cols[1]);
            });
        } else {
            self.animation_transition(ui);
            self.animation_scroll(ui);
        }
    }

    fn animation_transition(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "animation.enabled", "Enabled");
        self.f32_field(
            ui,
            "animation.panel_ms",
            "Panel transition",
            NumericSpec::new(
                ANIMATION_SLIDER_MIN_MS,
                ANIMATION_SLIDER_MAX_MS,
                ANIMATION_SLIDER_STEP_MS,
                Unit::Ms,
            ),
        );
        self.f32_field(
            ui,
            "animation.emphasis_ms",
            "Selection emphasis",
            NumericSpec::new(
                ANIMATION_SLIDER_MIN_MS,
                ANIMATION_SLIDER_MAX_MS,
                ANIMATION_SLIDER_STEP_MS,
                Unit::Ms,
            ),
        );
    }

    fn animation_scroll(&mut self, ui: &mut Ui) {
        self.f32_field(
            ui,
            "animation.scroll_ms",
            "Canvas scroll",
            NumericSpec::new(
                ANIMATION_SLIDER_MIN_MS,
                ANIMATION_SLIDER_MAX_MS,
                ANIMATION_SLIDER_STEP_MS,
                Unit::Ms,
            ),
        );
        self.f32_field(
            ui,
            "animation.open_scale",
            "Open scale",
            NumericSpec::new(0.1, 2.0, 0.01, Unit::X),
        );
    }

    fn placements_ui(&mut self, ui: &mut Ui) {
        let count = self.model["popup"]["placements"]
            .as_array()
            .map_or(0, Vec::len);
        if count == 0 {
            ui.label(RichText::new("No placements").size(11.0).color(TEXT_MUTED));
        }
        let mut remove = None;
        let mut first = true;
        for index in 0..count {
            let output = self.model["popup"]["placements"][index]["output"]
                .as_str()
                .unwrap_or("")
                .to_string();
            let title = if output.is_empty() {
                format!("Placement {}", index + 1)
            } else {
                format!("Placement {} - {output}", index + 1)
            };
            if !first {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
            }
            first = false;
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(11.5).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Delete").clicked() {
                        remove = Some(index);
                    }
                });
            });
            ui.add_space(4.0);
            let base = format!("popup.placements.{index}");
            let wide = ui.available_width() >= 480.0;
            if wide {
                ui.columns(2, |cols| {
                    self.placement_position(&mut cols[0], &base);
                    self.length_field(
                        &mut cols[1],
                        &format!("{base}.margin"),
                        ConfigLengthKind::Margin,
                        "Margin",
                    );
                });
            } else {
                self.placement_position(ui, &base);
                self.length_field(
                    ui,
                    &format!("{base}.margin"),
                    ConfigLengthKind::Margin,
                    "Margin",
                );
            }
        }
        if let Some(index) = remove
            && let Some(items) = self.model["popup"]["placements"].as_array_mut()
        {
            items.remove(index);
        }
        if tt(ui.button("Add placement"), "ui.action.add_placement").clicked() {
            let seed = self.output_seed("popup.placements");
            if let Some(items) = self.model["popup"]["placements"].as_array_mut() {
                items.push(validation::default_placement(seed));
            }
        }
    }

    fn placement_position(&mut self, ui: &mut Ui, base: &str) {
        self.text_field(ui, &format!("{base}.output"), "Output");
        self.segmented_field(ui, &format!("{base}.x"), "X", &["left", "center", "right"]);
        self.segmented_field(ui, &format!("{base}.y"), "Y", &["top", "center", "bottom"]);
    }
}
