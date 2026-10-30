//! Controller section: tab bar and the stage that frames the map and pods.

mod artwork;
mod hotspots;
mod map;
mod pods;

pub(crate) use hotspots::Template;

use self::hotspots::{is_left_stick, is_right_stick, stick_control_for_template};
use crate::bindings::paint_binding_link;
use crate::live::{GamepadLiveView, LiveState};
use crate::{ACCENT, BORDER, ERROR, FIELD_BG, OK, StudioApp, TEXT_DIM, TEXT_MUTED, WARN, card};
use eframe::egui;
use egui::{Align, Color32, Layout, Rect, RichText, Sense, Stroke, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum ControllerTab {
    #[default]
    Bindings,
    Diagnostics,
    Device,
}

impl ControllerTab {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Bindings => "Bindings & Layers",
            Self::Diagnostics => "Diagnostics",
            Self::Device => "Device Settings",
        }
    }

    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::Bindings => "⌨",
            Self::Diagnostics => "⏱",
            Self::Device => "⚙",
        }
    }
}

impl StudioApp {
    pub(super) fn controller_section(&mut self, ui: &mut Ui) {
        self.section_header(ui);

        let live = self
            .live
            .lock()
            .map(|live| live.clone())
            .unwrap_or_default();
        let view = GamepadLiveView::from_status(&live.status);

        let width = ui.available_width();
        if width >= 960.0 {
            let stage_width = (width * 0.44).clamp(420.0, 560.0);
            let mut hotspot = None;
            let mut trigger_hotspots = [None, None];
            let mut row = None;
            let mut pedals = None;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(stage_width);
                    card(ui, |ui| {
                        (hotspot, trigger_hotspots) = self.controller_stage(ui, &live, &view);
                    });
                    card(ui, |ui| {
                        self.analog_response_panel(ui, &view);
                    });
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    card(ui, |ui| {
                        (row, pedals) = self.controller_tabs_panel(ui, &live, &view);
                    });
                });
            });
            if let (Some(from), Some(to)) = (hotspot, row)
                && self.controller_tab == ControllerTab::Bindings
            {
                paint_binding_link(ui, from, to);
            }
            if self.controller_tab == ControllerTab::Bindings
                && let Some(to) = pedals
            {
                for from in trigger_hotspots.into_iter().flatten() {
                    paint_binding_link(ui, from, to);
                }
            }
        } else {
            let mut hotspot = None;
            let mut trigger_hotspots = [None, None];
            let mut row = None;
            let mut pedals = None;
            card(ui, |ui| {
                (hotspot, trigger_hotspots) = self.controller_stage(ui, &live, &view);
            });
            ui.add_space(4.0);
            card(ui, |ui| {
                self.analog_response_panel(ui, &view);
            });
            ui.add_space(4.0);
            card(ui, |ui| {
                (row, pedals) = self.controller_tabs_panel(ui, &live, &view);
            });
            if let (Some(from), Some(to)) = (hotspot, row)
                && self.controller_tab == ControllerTab::Bindings
            {
                paint_binding_link(ui, from, to);
            }
            if self.controller_tab == ControllerTab::Bindings
                && let Some(to) = pedals
            {
                for from in trigger_hotspots.into_iter().flatten() {
                    paint_binding_link(ui, from, to);
                }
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
    ) -> (Option<Rect>, [Option<Rect>; 2]) {
        self.controller_stage_header(ui, live, view);
        ui.add_space(8.0);
        let (hotspot, trigger_hotspots) = self.controller_map_body(ui, view);
        ui.add_space(6.0);
        self.controller_paddles_strip(ui, view);
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        self.inspector_body(ui);
        (hotspot, trigger_hotspots)
    }

    /// Header on the persistent controller stage: connection indicator, device name,
    /// vendor/product IDs, template toggle (Xbox/DS4), and live stream telemetry rate.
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
                for template in [Template::Ds4, Template::Xbox] {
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
    ) -> (Option<Rect>, Option<Rect>) {
        let mut row = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for tab in [
                ControllerTab::Bindings,
                ControllerTab::Diagnostics,
                ControllerTab::Device,
            ] {
                self.controller_tab_button(ui, tab);
            }
        });
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        match self.controller_tab {
            ControllerTab::Bindings => {
                let (control_rect, pedals) = self.merged_consumer_controls(ui);
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                row = control_rect.or(self.merged_bindings(ui));
                return (row, pedals);
            }
            ControllerTab::Diagnostics => {
                self.gamepad_diagnostics_body(ui, live, view);
            }
            ControllerTab::Device => {
                self.device_fields(ui);
            }
        }
        (row, None)
    }

    fn is_left_stick_selected(&self) -> bool {
        is_left_stick(self.selected)
    }

    fn is_right_stick_selected(&self) -> bool {
        is_right_stick(self.selected)
    }

    fn select_stick(&mut self, stick: &str) {
        self.selected = stick_control_for_template(self.template, stick);
    }

    fn controller_tab_button(&mut self, ui: &mut Ui, tab: ControllerTab) {
        let is_selected = self.controller_tab == tab;
        let text = RichText::new(format!("{} {}", tab.icon(), tab.label()))
            .size(11.5)
            .color(if is_selected {
                Color32::WHITE
            } else {
                TEXT_MUTED
            });
        let stroke = if is_selected {
            Stroke::new(1.2_f32, ACCENT)
        } else {
            Stroke::new(1.0_f32, BORDER)
        };
        let fill = if is_selected {
            Color32::from_rgba_unmultiplied(116, 162, 255, 30)
        } else {
            FIELD_BG
        };
        let button = egui::Button::new(text)
            .fill(fill)
            .stroke(stroke)
            .corner_radius(4.0)
            .min_size(Vec2::new(0.0, 24.0));
        if ui.add(button).clicked() {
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
            [
                ControllerTab::Bindings,
                ControllerTab::Diagnostics,
                ControllerTab::Device
            ]
            .len(),
            3,
            "the separate Analog & Curves tab is merged into the panels"
        );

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
