//! Panel, placements, behavior, peek and animation page bodies.

use super::list;
use crate::model::array_len;
use crate::widgets::{
    NumericSpec, SectionId, Unit, responsive_group_columns, responsive_group_columns_min,
    section_card_keyed,
};
use crate::{
    ANIMATION_SLIDER_MAX_MS, ANIMATION_SLIDER_MIN_MS, ANIMATION_SLIDER_STEP_MS, PopupTab,
    StudioApp, TEXT_MUTED, TIMING_SLIDER_MAX_MS, TIMING_SLIDER_MIN_MS, TIMING_SLIDER_STEP_MS, card,
    card_frame, i18n, mini_heading, tt, validation,
};
use eframe::egui;
use egui::{Align, Layout, RichText, Ui, Vec2};
use niri_xmb::config::{
    ConfigLengthKind, MAX_DURATION_MS, MAX_LOGICAL_DIMENSION_PX, slider_typical,
};

// Sliders span the typical range; their boxes still accept the daemon range.
const FOLLOW_DELAY_SPEC: NumericSpec<u64> = NumericSpec::new(
    TIMING_SLIDER_MIN_MS,
    TIMING_SLIDER_MAX_MS,
    slider_typical::POPUP_FOLLOW_DELAY,
    TIMING_SLIDER_STEP_MS as f64,
    Unit::Ms,
);
const PEEK_DURATION_SPEC: NumericSpec<u64> = NumericSpec::new(
    0,
    MAX_DURATION_MS,
    slider_typical::PEEK_DURATION,
    25.0,
    Unit::Ms,
);
const PEEK_CLICK_THROUGH_SPEC: NumericSpec<u64> = NumericSpec::new(
    TIMING_SLIDER_MIN_MS,
    TIMING_SLIDER_MAX_MS,
    slider_typical::PEEK_ARM_GRACE,
    TIMING_SLIDER_STEP_MS as f64,
    Unit::Ms,
);
const PEEK_POINTER_LEAVE_SPEC: NumericSpec<u64> = NumericSpec::new(
    TIMING_SLIDER_MIN_MS,
    TIMING_SLIDER_MAX_MS,
    slider_typical::PEEK_DEMOTE,
    TIMING_SLIDER_STEP_MS as f64,
    Unit::Ms,
);
const PANEL_MS_SPEC: NumericSpec<f64> = NumericSpec::new(
    ANIMATION_SLIDER_MIN_MS,
    ANIMATION_SLIDER_MAX_MS,
    slider_typical::ANIMATION_PANEL,
    ANIMATION_SLIDER_STEP_MS,
    Unit::Ms,
);
const EMPHASIS_MS_SPEC: NumericSpec<f64> = NumericSpec::new(
    ANIMATION_SLIDER_MIN_MS,
    ANIMATION_SLIDER_MAX_MS,
    slider_typical::ANIMATION_EMPHASIS,
    ANIMATION_SLIDER_STEP_MS,
    Unit::Ms,
);
const SCROLL_MS_SPEC: NumericSpec<f64> = NumericSpec::new(
    ANIMATION_SLIDER_MIN_MS,
    ANIMATION_SLIDER_MAX_MS,
    slider_typical::ANIMATION_SCROLL,
    ANIMATION_SLIDER_STEP_MS,
    Unit::Ms,
);
const OPEN_SCALE_SPEC: NumericSpec<f64> = NumericSpec::new(
    0.1,
    2.0,
    slider_typical::ANIMATION_OPEN_SCALE,
    0.01,
    Unit::X,
);
const GRAB_REGION_SPEC: NumericSpec<f64> = NumericSpec::new(
    0.0,
    MAX_LOGICAL_DIMENSION_PX as f64,
    slider_typical::BEHAVIOR_GRAB_REGION,
    1.0,
    Unit::Px,
);
const DRAG_THRESHOLD_SPEC: NumericSpec<f64> = NumericSpec::new(
    0.0,
    MAX_LOGICAL_DIMENSION_PX as f64,
    slider_typical::BEHAVIOR_DRAG_THRESHOLD,
    0.5,
    Unit::Px,
);

impl StudioApp {
    fn behavior_fields(&mut self, ui: &mut Ui) {
        // 3 groups wrapped round-robin into 2 columns puts Input + Drop Behavior
        // in column 0 and Close When in column 1 while keeping stop order intact.
        responsive_group_columns_min(self, ui, 3, 2, 300.0, |app, ui, group| match group {
            0 => app.behavior_input(ui),
            1 => app.behavior_close(ui),
            _ => app.behavior_drop(ui),
        });
    }

    fn behavior_input(&mut self, ui: &mut Ui) {
        mini_heading(ui, "Input");
        self.segmented_field(
            ui,
            "behavior.navigation",
            "Navigation",
            &["deferred", "live"],
        );
        self.bool_field(ui, "behavior.border_drag", "Border Drag");
        self.numeric_field(
            ui,
            "behavior.popup_grab_region",
            "Grab Region",
            GRAB_REGION_SPEC,
        );
        self.numeric_field(
            ui,
            "behavior.drag_threshold",
            "Drag Threshold",
            DRAG_THRESHOLD_SPEC,
        );
    }

    fn behavior_close(&mut self, ui: &mut Ui) {
        mini_heading(ui, "Close When");
        self.bool_field(ui, "behavior.close_on_outside_click", "Outside Click");
        self.bool_field(ui, "behavior.replay_outside_click", "Replay Outside Click");
        self.bool_field(ui, "behavior.close_on_window_click", "Window Click");
        self.bool_field(ui, "behavior.close_on_workspace_click", "Workspace Click");
        self.bool_field(ui, "behavior.close_on_drop", "Drop");
        self.bool_field(
            ui,
            "behavior.close_on_external_focus_change",
            "External Focus",
        );
        self.bool_field(ui, "behavior.close_on_escape", "Escape");
    }

    fn behavior_drop(&mut self, ui: &mut Ui) {
        mini_heading(ui, "Drop Behavior");
        self.bool_field(ui, "behavior.empty_drop_floats", "Empty Drop Floats");
        self.bool_field(ui, "behavior.floating_drop_tiles", "Floating Drop Tiles");
        self.bool_field(ui, "behavior.focus_after_drop", "Focus After Drop");
        self.bool_field(
            ui,
            "behavior.snap_cursor_after_drop",
            "Snap Cursor After Drop",
        );
    }

    pub(crate) fn popup_section(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        if width >= 1060.0 {
            let preview_width = (width * 0.36).clamp(360.0, 540.0);
            let scroll_y = self
                .content_scroll_id
                .and_then(|id| egui::scroll_area::State::load(ui.ctx(), id))
                .map_or(0.0, |state| state.offset.y.max(0.0));
            let tab_key = self.popup_tab.label();
            let preview_h_id = ui.id().with(("popup-sticky-preview-h", tab_key));
            let right_h_id = ui.id().with(("popup-sticky-right-h", tab_key));
            let (last_preview_h, last_right_h) = ui.ctx().memory(|mem| {
                (
                    mem.data.get_temp::<f32>(preview_h_id).unwrap_or(0.0),
                    mem.data.get_temp::<f32>(right_h_id).unwrap_or(0.0),
                )
            });
            let max_sticky = (last_right_h - last_preview_h).max(0.0);
            let sticky_offset = scroll_y.min(max_sticky);
            let mut preview_h = last_preview_h;
            let mut right_h = last_right_h;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(preview_width);
                    if sticky_offset > 0.0 {
                        ui.add_space(sticky_offset);
                    }
                    let preview_top = ui.cursor().min.y;
                    self.popup_preview_card(ui);
                    preview_h = (ui.cursor().min.y - preview_top).max(0.0);
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    let right_top = ui.cursor().min.y;
                    card(ui, |ui| self.popup_tabs_panel(ui));
                    right_h = (ui.cursor().min.y - right_top).max(0.0);
                });
            });
            if (preview_h - last_preview_h).abs() > 0.5 || (right_h - last_right_h).abs() > 0.5 {
                ui.ctx().memory_mut(|mem| {
                    mem.data.insert_temp(preview_h_id, preview_h);
                    mem.data.insert_temp(right_h_id, right_h);
                });
                ui.ctx().request_repaint();
            }
        } else {
            self.popup_preview_card(ui);
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.popup_tabs_panel(ui);
            });
            ui.add_space(8.0);
        }
        // Breathing room below the last control card above the bottom hint bar.
        ui.add_space(16.0);
    }

    fn popup_tabs_panel(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            let section = self.section.index();
            for (index, tab) in PopupTab::ALL.into_iter().enumerate() {
                let selected = self.popup_tab == tab;
                let response = ui.selectable_label(selected, tab.label());
                // The tabs are the Popup section's pages.
                self.focus
                    .register_page(section, index, response.rect, tab.label());
                let page = crate::focus::page_id(section, index);
                if self.focus.focused(page) {
                    crate::focus::paint_focus_ring(ui, response.rect);
                }
                if response.clicked() {
                    self.focus.sync(page);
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
            PopupTab::Inputs => {
                section_card_keyed(ui, "ui.section.popup.inputs", "Inputs", |ui| {
                    self.show_exact_field_error(ui, "gamepad.popup");
                    self.popup_verbs_editor(ui);
                });
            }
        }
    }

    fn panel_placements_fields(&mut self, ui: &mut Ui) {
        section_card_keyed(ui, SectionId::PopupPanel.key(), "Panel", |ui| {
            self.popup_panel_fields(ui)
        });
        section_card_keyed(ui, SectionId::PopupPlacements.key(), "Placements", |ui| {
            self.placements_ui(ui)
        });
    }

    fn behavior_peek_animation_fields(&mut self, ui: &mut Ui) {
        section_card_keyed(ui, SectionId::PopupBehavior.key(), "Behavior", |ui| {
            self.behavior_fields(ui)
        });
        section_card_keyed(ui, SectionId::PopupPeek.key(), "Peek", |ui| {
            self.popup_peek_fields(ui)
        });
        section_card_keyed(ui, SectionId::PopupAnimation.key(), "Animation", |ui| {
            self.popup_animation_fields(ui)
        });
    }

    fn popup_panel_fields(&mut self, ui: &mut Ui) {
        self.show_exact_field_error(ui, "popup");
        let combined = self.model["popup"]["outputs"]
            .as_str()
            .is_some_and(|outputs| outputs == "combined");
        let fixed_position = self.model["popup"]["position"]
            .as_str()
            .is_some_and(|position| position == "fixed");
        let follow_active = self.model["popup"]["surface_mode"]
            .as_str()
            .is_some_and(|mode| mode == "follow_active");
        responsive_group_columns_min(self, ui, 2, 2, 300.0, |app, ui, group| {
            if group == 0 {
                mini_heading(ui, "Surface & Size");
                app.panel_size_layout(ui, follow_active);
            } else {
                mini_heading(ui, "Placement & Canvas");
                app.panel_position_visibility(ui, fixed_position, combined);
            }
        });
    }

    fn panel_size_layout(&mut self, ui: &mut Ui, follow_active: bool) {
        self.segmented_field(
            ui,
            "popup.outputs",
            "Outputs",
            &["focused", "all", "combined"],
        );
        self.segmented_field(
            ui,
            "popup.surface_mode",
            "Surface Mode",
            &["fixed", "follow_active", "mirror"],
        );
        self.segmented_field(
            ui,
            "popup.position",
            "Position",
            &["cursor", "fixed", "center", "anchored"],
        );
        self.length_field(ui, "popup.width", ConfigLengthKind::Dimension, "Width");
        self.length_field(ui, "popup.height", ConfigLengthKind::Dimension, "Height");
        ui.add_enabled_ui(follow_active, |ui| {
            self.numeric_field(
                ui,
                "popup.follow_delay_ms",
                "Follow Delay",
                FOLLOW_DELAY_SPEC,
            );
        });
    }

    fn panel_position_visibility(&mut self, ui: &mut Ui, fixed_position: bool, combined: bool) {
        ui.add_enabled_ui(fixed_position, |ui| {
            self.length_field(ui, "popup.fixed_x", ConfigLengthKind::Offset, "Fixed X");
            self.length_field(ui, "popup.fixed_y", ConfigLengthKind::Offset, "Fixed Y");
        });
        ui.add_enabled_ui(combined, |ui| {
            self.length_field(
                ui,
                "popup.canvas_width",
                ConfigLengthKind::Dimension,
                "Canvas Width",
            );
            self.length_field(
                ui,
                "popup.canvas_height",
                ConfigLengthKind::Dimension,
                "Canvas Height",
            );
        });
        self.bool_field(ui, "popup.show_labels", "Show Labels");
        self.bool_field(ui, "popup.show_titles", "Show Titles");
    }

    fn popup_peek_fields(&mut self, ui: &mut Ui) {
        responsive_group_columns(self, ui, 2, 2, |app, ui, group| {
            if group == 0 {
                app.peek_linger(ui);
            } else {
                app.peek_grace(ui);
            }
        });
    }

    fn peek_linger(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "peek.enabled", "Enabled");
        self.numeric_field(ui, "peek.duration_ms", "Peek Linger", PEEK_DURATION_SPEC);
        self.bool_field(ui, "peek.pointer_takeover", "Pointer Takeover");
    }

    fn peek_grace(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "peek.border_drag", "Border Drag");
        self.numeric_field(
            ui,
            "peek.click_through_delay_ms",
            "Click Through Delay",
            PEEK_CLICK_THROUGH_SPEC,
        );
        self.numeric_field(
            ui,
            "peek.pointer_leave_delay_ms",
            "Pointer Leave Delay",
            PEEK_POINTER_LEAVE_SPEC,
        );
    }

    fn popup_animation_fields(&mut self, ui: &mut Ui) {
        responsive_group_columns(self, ui, 2, 2, |app, ui, group| {
            if group == 0 {
                app.animation_transition(ui);
            } else {
                app.animation_scroll(ui);
            }
        });
    }

    fn animation_transition(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "animation.enabled", "Enabled");
        self.numeric_field(ui, "animation.panel_ms", "Panel Transition", PANEL_MS_SPEC);
        self.numeric_field(
            ui,
            "animation.emphasis_ms",
            "Selection Emphasis",
            EMPHASIS_MS_SPEC,
        );
    }

    fn animation_scroll(&mut self, ui: &mut Ui) {
        self.numeric_field(ui, "animation.scroll_ms", "Scroll", SCROLL_MS_SPEC);
        self.numeric_field(ui, "animation.open_scale", "Open Scale", OPEN_SCALE_SPEC);
    }

    /// The Placements list: one row Group per placement, then "+ Add".
    fn placements_ui(&mut self, ui: &mut Ui) {
        let count = array_len(&self.model["popup"]["placements"]);
        if count == 0 {
            ui.label(RichText::new("No placements").size(11.0).color(TEXT_MUTED));
        }
        let mut remove = None;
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
            if index > 0 {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
            }
            let base = format!("popup.placements.{index}");
            list::row_group(ui, &base, &title, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&title).size(11.5).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        list::delete_button(ui, &mut self.content_focus, &base);
                    });
                });
                if list::delete_confirm(
                    ui,
                    &mut self.content_focus,
                    &base,
                    i18n::label_for_key("ui.list.delete_placement", "Delete This Placement?"),
                ) {
                    remove = Some(index);
                }
                ui.add_space(4.0);
                // The Output row (text box plus live-output picker) needs
                // more than half of a narrow panel; stack the two groups
                // before any control can reach the card edge.
                responsive_group_columns_min(self, ui, 2, 2, 340.0, |app, ui, group| {
                    if group == 0 {
                        app.placement_position(ui, &base);
                    } else {
                        app.length_field(
                            ui,
                            &format!("{base}.margin"),
                            ConfigLengthKind::Margin,
                            "Margin",
                        );
                    }
                });
            });
        }
        if let Some(index) = remove
            && let Some(items) = self.model["popup"]["placements"].as_array_mut()
        {
            items.remove(index);
            crate::widgets::clear_indexed_numeric_text(
                &mut self.numeric_text,
                &["popup", "placements"],
                index,
            );
        }
        ui.add_space(6.0);
        let add = tt(ui.button("+ Add Placement"), "ui.action.add_placement");
        self.content_focus.push((add.id, add.rect));
        if add.clicked() {
            let seed = self.output_seed("popup.placements");
            if let Some(items) = self.model["popup"]["placements"].as_array_mut() {
                items.push(validation::default_placement(seed));
                // The new row takes the ring.
                let row = format!("popup.placements.{}", items.len() - 1);
                list::request_focus(ui.ctx(), list::row_id(&row));
            }
        }
    }

    fn placement_position(&mut self, ui: &mut Ui, base: &str) {
        self.output_field(ui, &format!("{base}.output"), "Output");
        self.segmented_field(ui, &format!("{base}.x"), "X", &["left", "center", "right"]);
        self.segmented_field(ui, &format!("{base}.y"), "Y", &["top", "center", "bottom"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{get_path, template_model};
    use crate::widgets::assert_slider_typical;

    #[test]
    fn popup_sliders_centre_their_daemon_defaults() {
        let default = |path: &str| {
            get_path(template_model(), path)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or_else(|| panic!("{path} has no numeric default"))
        };
        for (path, label, spec) in [
            (
                "behavior.popup_grab_region",
                "Grab Region",
                GRAB_REGION_SPEC,
            ),
            (
                "behavior.drag_threshold",
                "Drag Threshold",
                DRAG_THRESHOLD_SPEC,
            ),
            ("animation.panel_ms", "Panel Transition", PANEL_MS_SPEC),
            (
                "animation.emphasis_ms",
                "Selection Emphasis",
                EMPHASIS_MS_SPEC,
            ),
            ("animation.scroll_ms", "Scroll", SCROLL_MS_SPEC),
            ("animation.open_scale", "Open Scale", OPEN_SCALE_SPEC),
        ] {
            assert_slider_typical(label, spec, default(path));
        }
        for (path, label, spec) in [
            ("popup.follow_delay_ms", "Follow delay", FOLLOW_DELAY_SPEC),
            ("peek.duration_ms", "Peek Linger", PEEK_DURATION_SPEC),
            (
                "peek.click_through_delay_ms",
                "Click Through Delay",
                PEEK_CLICK_THROUGH_SPEC,
            ),
            (
                "peek.pointer_leave_delay_ms",
                "Pointer Leave Delay",
                PEEK_POINTER_LEAVE_SPEC,
            ),
        ] {
            assert_slider_typical(label, spec, default(path));
        }
    }
}
