//! Controller section: tab bar and the stage that frames the map and pods.

mod artwork;
mod hotspots;
mod map;
mod pods;
#[cfg(test)]
mod render_shot;

pub(crate) use hotspots::Template;

use self::hotspots::{is_left_stick, is_right_stick, stick_control_for_template};
use crate::bindings::paint_binding_link;
use crate::live::{GamepadLiveView, LiveState};
use crate::{
    ACCENT, BORDER, ERROR, FIELD_BG, OK, StudioApp, TEXT_DIM, TEXT_MUTED, WARN, card,
    draw_cursor_icon,
};
use eframe::egui;
use egui::{
    Align, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum ControllerTab {
    #[default]
    Bindings,
    Analog,
    Diagnostics,
    Device,
}

/// Which response the Analog tab edits below the consumer cards: the stick
/// curves, or the brake and gas pedals that scale them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum AnalogView {
    #[default]
    Stick,
    Acceleration,
}

impl ControllerTab {
    pub(super) const ALL: [Self; 4] = [
        Self::Bindings,
        Self::Analog,
        Self::Diagnostics,
        Self::Device,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Bindings => "Bindings & Layers",
            Self::Analog => "Analog",
            Self::Diagnostics => "Diagnostics",
            Self::Device => "Device Settings",
        }
    }

    /// Font glyph for the tab; `None` tabs paint their icon (cursor, gauge).
    pub(super) fn icon(self) -> Option<&'static str> {
        match self {
            Self::Bindings => Some("⌨"),
            Self::Analog => None,
            Self::Diagnostics => Some("⏱"),
            Self::Device => Some("⚙"),
        }
    }

    /// The Analog tab shows the live readout and follows the clicked stick
    /// or trigger.
    fn is_analog(self) -> bool {
        matches!(self, Self::Analog)
    }
}

impl StudioApp {
    pub(super) fn follow_selected_analog_view(&mut self) {
        if !self.controller_tab.is_analog() {
            return;
        }
        if matches!(self.selected, "LT" | "RT" | "L2" | "R2") {
            self.analog_view = AnalogView::Acceleration;
        } else if is_left_stick(self.selected) || is_right_stick(self.selected) {
            self.analog_view = AnalogView::Stick;
        }
    }

    pub(super) fn controller_section(&mut self, ui: &mut Ui) {
        self.section_header(ui);

        let live = self
            .live
            .lock()
            .map(|live| live.clone())
            .unwrap_or_default();
        let view = GamepadLiveView::from_status(&live.status);

        let selected_before = self.selected;
        let width = ui.available_width();
        if width >= 960.0 {
            let stage_width = (width * 0.44).clamp(420.0, 560.0);
            let mut hotspot = None;
            let mut rows = Vec::new();
            // Both cards stretch to the taller column, measured on the previous
            // frame, so the page ends on one line.
            let height_id = ui.id().with("controller-columns-height");
            let target: f32 = ui.data(|data| data.get_temp(height_id)).unwrap_or(0.0);
            let mut tallest = 0.0_f32;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(stage_width);
                    card(ui, |ui| {
                        // Set before the content: the minimum is measured from the cursor.
                        ui.set_min_height(target);
                        let top = ui.cursor().min.y;
                        hotspot = self.controller_stage(ui, &live, &view);
                        tallest = tallest.max(ui.cursor().min.y - top);
                    });
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    card(ui, |ui| {
                        // Set before the content: the minimum is measured from the cursor.
                        ui.set_min_height(target);
                        let top = ui.cursor().min.y;
                        rows = self.controller_tabs_panel(ui, &live, &view);
                        tallest = tallest.max(ui.cursor().min.y - top);
                    });
                });
            });
            if tallest != target {
                ui.data_mut(|data| data.insert_temp(height_id, tallest));
                ui.ctx().request_repaint();
            }
            if let Some(from) = hotspot
                && self.controller_tab != ControllerTab::Diagnostics
                && self.controller_tab != ControllerTab::Device
            {
                for to in rows {
                    paint_binding_link(ui, from, to);
                }
            }
        } else {
            let mut hotspot = None;
            let mut rows = Vec::new();
            card(ui, |ui| {
                hotspot = self.controller_stage(ui, &live, &view);
            });
            ui.add_space(4.0);
            card(ui, |ui| {
                rows = self.controller_tabs_panel(ui, &live, &view);
            });
            if let Some(from) = hotspot
                && self.controller_tab != ControllerTab::Diagnostics
                && self.controller_tab != ControllerTab::Device
            {
                for to in rows {
                    paint_binding_link(ui, from, to);
                }
            }
        }
        if self.selected != selected_before && self.controller_tab.is_analog() {
            if matches!(self.selected, "LT" | "RT" | "L2" | "R2") {
                self.analog_view = AnalogView::Acceleration;
            } else if is_left_stick(self.selected) || is_right_stick(self.selected) {
                self.analog_view = AnalogView::Stick;
            }
        }
    }

    /// Persistent controller visualizer stage: device identity, template switch,
    /// interactive SVG artwork with live stick deflections and trigger meters,
    /// paddle strip, and immediate inspector/quick-mapper for selected controls.
    fn controller_stage(
        &mut self,
        ui: &mut Ui,
        live: &LiveState,
        view: &GamepadLiveView,
    ) -> Option<Rect> {
        self.controller_stage_header(ui, live, view);
        ui.add_space(8.0);
        let hotspot = self.controller_map_body(ui, view);
        ui.add_space(6.0);
        self.controller_paddles_strip(ui, view);
        // Bindings needs no inspector here: the link points at the rows.
        if self.controller_tab.is_analog() {
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            self.speed_meter(ui, view);
        }
        hotspot
    }

    /// Header on the persistent controller stage: connection indicator, device name,
    /// vendor/product IDs, template toggle (Xbox/DS4/Switch), and live stream telemetry rate.
    fn controller_stage_header(&mut self, ui: &mut Ui, live: &LiveState, view: &GamepadLiveView) {
        let is_connected = view.connected > 0;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if view.device_name.is_empty() {
                    "No controller"
                } else {
                    &view.device_name
                })
                .size(13.0)
                .strong(),
            );
            let dot = if is_connected { OK } else { WARN };
            let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
            ui.painter().circle_filled(dot_rect.center(), 3.0, dot);
            ui.label(
                RichText::new(if is_connected {
                    "connected"
                } else {
                    "not detected"
                })
                .size(10.0)
                .color(dot),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for template in [Template::Switch, Template::Ds4, Template::Xbox] {
                    if ui
                        .selectable_label(self.template == template, template.label())
                        .clicked()
                    {
                        self.switch_template(template);
                    }
                }
            });
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let rate = if live.gamepad_hz > 0.5 {
                format!("{:.0} Hz", live.gamepad_hz)
            } else {
                "idle".to_string()
            };
            let count = self.connected_count();
            let count_str = if count > 1 {
                format!("{count} devices · ")
            } else {
                String::new()
            };
            ui.label(
                RichText::new(format!(
                    "{count_str}{} · {}",
                    rate,
                    self.gamepad_mode_name()
                ))
                .monospace()
                .size(9.5)
                .color(TEXT_DIM),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(error) = live.status["error"].as_str() {
                    ui.label(RichText::new(error).size(9.5).color(ERROR));
                } else if !live.error.is_empty() {
                    ui.label(RichText::new(&live.error).size(9.5).color(ERROR));
                } else {
                    ui.label(
                        RichText::new("click button to inspect & map")
                            .size(9.0)
                            .color(TEXT_DIM),
                    );
                }
            });
        });
    }

    /// Segmented tabs panel: tab bar organizing Bindings & Layers, Analog & Curves,
    /// Live Diagnostics, and Device Hardware settings.
    fn controller_tabs_panel(
        &mut self,
        ui: &mut Ui,
        live: &LiveState,
        view: &GamepadLiveView,
    ) -> Vec<Rect> {
        let mut rows = Vec::new();
        // Wraps at the minimum window width instead of widening the card.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for tab in ControllerTab::ALL {
                self.controller_tab_button(ui, tab);
            }
        });
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        match self.controller_tab {
            ControllerTab::Bindings => {
                rows = self.merged_bindings(ui);
            }
            ControllerTab::Analog => {
                rows.extend(self.analog_tab(ui, view));
            }
            ControllerTab::Diagnostics => {
                self.gamepad_diagnostics_body(ui, live, view);
            }
            ControllerTab::Device => {
                self.device_fields(ui);
            }
        }
        rows
    }

    fn is_left_stick_selected(&self) -> bool {
        is_left_stick(self.selected)
    }

    fn is_right_stick_selected(&self) -> bool {
        is_right_stick(self.selected)
    }

    fn select_stick(&mut self, stick: &str) {
        self.select_control(stick_control_for_template(self.template, stick));
        self.follow_selected_analog_view();
    }

    fn controller_tab_button(&mut self, ui: &mut Ui, tab: ControllerTab) {
        let is_selected = self.controller_tab == tab;
        let color = if is_selected {
            Color32::WHITE
        } else {
            TEXT_MUTED
        };
        let text = match tab.icon() {
            Some(glyph) => format!("{glyph} {}", tab.label()),
            None => tab.label().to_string(),
        };
        let galley = ui
            .painter()
            .layout_no_wrap(text, FontId::proportional(11.5), color);
        let icon_width = if tab.icon().is_none() { 18.0 } else { 0.0 };
        let size = Vec2::new(galley.size().x + icon_width + 20.0, 24.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let stroke = if is_selected {
            Stroke::new(1.2_f32, ACCENT)
        } else if response.hovered() {
            Stroke::new(1.0_f32, TEXT_DIM)
        } else {
            Stroke::new(1.0_f32, BORDER)
        };
        let fill = if is_selected {
            Color32::from_rgba_unmultiplied(116, 162, 255, 30)
        } else {
            FIELD_BG
        };
        let painter = ui.painter();
        painter.rect(rect, 4.0, fill, stroke, StrokeKind::Inside);
        let mut x = rect.min.x + 10.0;
        let icon = Rect::from_min_size(Pos2::new(x, rect.center().y - 7.0), Vec2::new(16.0, 14.0));
        if tab == ControllerTab::Analog {
            draw_cursor_icon(
                painter,
                Rect::from_center_size(icon.center(), Vec2::splat(13.0)),
                color,
            );
            x += icon_width;
        }
        painter.galley(
            Pos2::new(x, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        if response.clicked() {
            if self.controller_tab != tab {
                self.selected_point = None;
            }
            self.controller_tab = tab;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ACTIONS;
    use crate::bindings::BUTTONS;

    #[test]
    fn controller_tab_navigation_and_quick_map_actions() {
        assert_eq!(ControllerTab::default(), ControllerTab::Bindings);
        assert_eq!(ControllerTab::Bindings.label(), "Bindings & Layers");
        assert_eq!(ControllerTab::Diagnostics.label(), "Diagnostics");
        assert_eq!(ControllerTab::Device.label(), "Device Settings");
        assert_eq!(
            ControllerTab::ALL.map(ControllerTab::label),
            [
                "Bindings & Layers",
                "Analog",
                "Diagnostics",
                "Device Settings"
            ]
        );
        // Only the analog tab swaps the inspector for the live readout and
        // follows clicked sticks and triggers.
        assert!(ControllerTab::Analog.is_analog());
        assert!(!ControllerTab::Bindings.is_analog());

        // Discrete mouse and scroll actions must all be valid in ACTIONS
        for mouse_action in [
            "pointer.left",
            "pointer.right",
            "pointer.middle",
            "pointer.back",
            "pointer.forward",
            "pointer.move-up",
            "pointer.move-down",
            "pointer.move-left",
            "pointer.move-right",
            "pointer.scroll-up",
            "pointer.scroll-down",
        ] {
            assert!(
                ACTIONS.contains(&mouse_action),
                "action {mouse_action} must be selectable for any button"
            );
        }

        // Verify that D-pad and face buttons are recognized buttons
        let button_codes: Vec<&str> = BUTTONS.iter().map(|(code, _)| *code).collect();
        assert!(button_codes.contains(&"BTN_DPAD_UP"));
        assert!(button_codes.contains(&"BTN_DPAD_DOWN"));
        assert!(button_codes.contains(&"BTN_DPAD_LEFT"));
        assert!(button_codes.contains(&"BTN_DPAD_RIGHT"));
        assert!(button_codes.contains(&"BTN_SOUTH"));
        assert!(button_codes.contains(&"BTN_EAST"));
        assert!(button_codes.contains(&"BTN_TRIGGER_HAPPY1"));
    }
}
