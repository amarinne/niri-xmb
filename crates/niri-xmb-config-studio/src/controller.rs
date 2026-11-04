//! Controller section: tab bar and the stage that frames the map and pods.

mod artwork;
mod hotspots;
pub(crate) mod map;
mod pods;
#[cfg(test)]
mod render_shot;

pub(crate) use hotspots::Template;
pub(crate) use hotspots::{HINT_OPTIONS, requested_hints};

use self::hotspots::{is_left_stick, is_right_stick, stick_control_for_template};
use crate::focus::{FocusRegion, paint_focus_ring};
use crate::live::{GamepadLiveView, LiveState};
use crate::widgets::{SectionId, icons, section_card_keyed};
use crate::{
    ACCENT, BORDER, ERROR, FIELD_BG, OK, StudioApp, TEXT_DIM, TEXT_MUTED, WARN, card_frame,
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

impl ControllerTab {
    pub(super) const ALL: [Self; 4] = [
        Self::Bindings,
        Self::Analog,
        Self::Diagnostics,
        Self::Device,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Bindings => "Buttons",
            Self::Analog => "Analog",
            Self::Diagnostics => "Diagnostics",
            Self::Device => "Device Settings",
        }
    }

    /// The Analog tab shows the live readout and follows the clicked stick
    /// or trigger.
    fn is_analog(self) -> bool {
        matches!(self, Self::Analog)
    }
}

/// Rects of the fixed tab strip in the page header, recorded each frame so a
/// headless test can prove the strip does not move between tabs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TabStripRects {
    pub strip: Rect,
    pub tabs: [Rect; 4],
}

const TAB_STRIP_KEY: &str = "niri-xmb-studio-controller-tab-strip";

#[cfg(test)]
pub(crate) fn tab_strip_rects(ctx: &egui::Context) -> Option<TabStripRects> {
    ctx.data(|data| data.get_temp::<TabStripRects>(egui::Id::new(TAB_STRIP_KEY)))
}

impl StudioApp {
    pub(super) fn controller_section(&mut self, ui: &mut Ui) {
        self.buttons.page_origin = ui.min_rect().top();
        self.controller_page_header(ui);

        let live = self
            .live
            .lock()
            .map(|live| live.clone())
            .unwrap_or_default();
        let view = GamepadLiveView::from_status(&live.status);
        self.sync_template_from_hints(&live);
        if self.controller_tab == ControllerTab::Bindings {
            // The Buttons page owns the whole width: one drawing, one
            // situation switch, and the callouts share a single card. The
            // tab strip above already names the page, so the card has no
            // header of its own.
            let width = ui.available_width();
            let frame = card_frame();
            let margin = frame.inner_margin.sum().x;
            frame.show(ui, |ui| {
                ui.set_width((width - margin).max(0.0));
                self.controller_tabs_panel(ui, &live, &view);
            });
            ui.add_space(8.0);
            return;
        }
        let synced = self.analog_sync_state(ui);
        let width = ui.available_width();
        if width >= 1080.0 {
            let stage_width = (width * 0.5).clamp(420.0, 580.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(stage_width);
                    self.controller_cards(ui, &live, &view, synced);
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    section_card_keyed(
                        ui,
                        SectionId::ControllerPanel.key(),
                        self.controller_tab.label(),
                        |ui| self.controller_tabs_panel(ui, &live, &view),
                    );
                });
            });
        } else {
            self.controller_cards(ui, &live, &view, synced);
            ui.add_space(4.0);
            section_card_keyed(
                ui,
                SectionId::ControllerPanel.key(),
                self.controller_tab.label(),
                |ui| self.controller_tabs_panel(ui, &live, &view),
            );
        }
    }

    /// The stage card and, on the Analog tab, the live stick card. The wide
    /// layout stacks them in its left column; the narrow layout puts them
    /// above the panel card.
    fn controller_cards(
        &mut self,
        ui: &mut Ui,
        live: &LiveState,
        view: &GamepadLiveView,
        synced: bool,
    ) {
        section_card_keyed(ui, SectionId::ControllerStage.key(), "Controller", |ui| {
            self.controller_stage(ui, live, view)
        });
        if self.controller_tab.is_analog() {
            section_card_keyed(
                ui,
                SectionId::ControllerStick.key(),
                "Stick response",
                |ui| self.stick_live_panel(ui, view, synced),
            );
        }
    }

    /// Page title row: the section title and hint on the left, one fixed tab
    /// strip on the right. The strip sits in this row for every tab, so it
    /// never moves and adds no vertical space of its own.
    fn controller_page_header(&mut self, ui: &mut Ui) {
        let mut tabs = [Rect::NOTHING; 4];
        self.focus
            .register(FocusRegion::ControllerTabs, ControllerTab::ALL.len());
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.section.title()).size(20.0).strong());
            ui.add_space(2.0);
            ui.label(
                RichText::new(self.section.hint())
                    .size(11.0)
                    .color(TEXT_DIM),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for index in (0..ControllerTab::ALL.len()).rev() {
                    tabs[index] = self.controller_tab_button(ui, ControllerTab::ALL[index]);
                }
            });
        });
        for (index, rect) in tabs.iter().enumerate() {
            if self.focus.focused(FocusRegion::ControllerTabs, index) {
                paint_focus_ring(ui, *rect);
            }
        }
        let strip = tabs
            .iter()
            .fold(Rect::NOTHING, |acc, rect| acc.union(*rect));
        ui.ctx().data_mut(|data| {
            data.insert_temp(egui::Id::new(TAB_STRIP_KEY), TabStripRects { strip, tabs });
        });
        ui.add_space(8.0);
    }

    /// Persistent controller visualizer stage: device identity, template switch,
    /// interactive SVG artwork with live stick deflections and trigger meters,
    /// paddle strip, and immediate inspector/quick-mapper for selected controls.
    fn controller_stage(&mut self, ui: &mut Ui, live: &LiveState, view: &GamepadLiveView) {
        self.controller_stage_header(ui, live, view);
        ui.add_space(8.0);
        let _ = self.controller_map_body(ui, view);
        ui.add_space(6.0);
        self.controller_paddles_strip(ui, view);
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
                let current = hotspots::requested_hints(&self.model);
                for (value, label) in hotspots::HINT_OPTIONS.into_iter().rev() {
                    if ui.selectable_label(current == value, label).clicked() {
                        self.set_hints(value);
                    }
                }
                ui.label(RichText::new("Layout").size(10.0).color(TEXT_MUTED));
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

    /// Segmented tabs panel: tab bar organizing Buttons, Analog & Curves, Live
    /// Diagnostics, and Device Hardware settings.
    fn controller_tabs_panel(
        &mut self,
        ui: &mut Ui,
        live: &LiveState,
        view: &GamepadLiveView,
    ) -> Vec<Rect> {
        let mut rows = Vec::new();
        match self.controller_tab {
            ControllerTab::Bindings => {
                self.buttons_page(ui, view);
            }
            ControllerTab::Analog => {
                rows.extend(self.analog_tab(ui, view));
            }
            ControllerTab::Diagnostics => {
                self.gamepad_diagnostics_body(ui, live, view);
            }
            ControllerTab::Device => {
                self.device_fields(ui, live);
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
    }

    fn controller_tab_button(&mut self, ui: &mut Ui, tab: ControllerTab) -> Rect {
        let is_selected = self.controller_tab == tab;
        let color = if is_selected {
            Color32::WHITE
        } else {
            TEXT_MUTED
        };
        let galley =
            ui.painter()
                .layout_no_wrap(tab.label().to_string(), FontId::proportional(11.5), color);
        let size = Vec2::new(galley.size().x + 38.0, 22.0);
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
        let icon = Rect::from_center_size(
            Pos2::new(rect.min.x + 19.0, rect.center().y),
            Vec2::new(16.0, 14.0),
        );
        match tab {
            ControllerTab::Bindings => icons::paint_keyboard(painter, icon, color),
            ControllerTab::Analog => draw_cursor_icon(painter, icon, color),
            ControllerTab::Diagnostics => icons::paint_clock(painter, icon, color),
            ControllerTab::Device => icons::paint_gear(painter, icon, color),
        }
        painter.galley(
            Pos2::new(rect.min.x + 28.0, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        if response.clicked() {
            if let Some(index) = ControllerTab::ALL
                .iter()
                .position(|candidate| *candidate == tab)
            {
                self.focus.focus(FocusRegion::ControllerTabs, index);
            }
            self.select_controller_tab(tab);
        }
        rect
    }

    /// Switch controller tabs from a click or Enter, closing the dock.
    pub(crate) fn select_controller_tab(&mut self, tab: ControllerTab) {
        if self.controller_tab != tab {
            self.selected_point = None;
            self.buttons.close_dock();
            self.deselect_control();
        }
        self.controller_tab = tab;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::{BUTTONS, Situation, picker_groups};

    #[test]
    fn controller_tab_navigation_and_quick_map_actions() {
        assert_eq!(ControllerTab::default(), ControllerTab::Bindings);
        assert_eq!(ControllerTab::Bindings.label(), "Buttons");
        assert_eq!(ControllerTab::Diagnostics.label(), "Diagnostics");
        assert_eq!(ControllerTab::Device.label(), "Device Settings");
        assert_eq!(
            ControllerTab::ALL.map(ControllerTab::label),
            ["Buttons", "Analog", "Diagnostics", "Device Settings"]
        );
        // Only the analog tab swaps the inspector for the live readout and
        // follows clicked sticks and triggers.
        assert!(ControllerTab::Analog.is_analog());
        assert!(!ControllerTab::Bindings.is_analog());

        // Discrete mouse and scroll actions must all be offered on the Desktop.
        let offered: Vec<&str> = picker_groups(&Situation::Desktop)
            .iter()
            .flat_map(|(_, items)| items.iter().copied())
            .collect();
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
                offered.contains(&mouse_action),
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

#[cfg(test)]
mod headless_layout_tests {
    use super::*;
    use crate::{Section, StudioApp};
    use egui_kittest::Harness;
    use std::path::PathBuf;

    fn harness() -> Option<Harness<'static, StudioApp>> {
        let niri = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/niri-xmb");
        if !niri.is_file() {
            eprintln!("skipping headless studio test: build target/debug/niri-xmb first");
            return None;
        }
        let config = PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config/niri-xmb.toml.example"
        ));
        Some(
            Harness::builder()
                .with_size([1440.0, 920.0])
                .wgpu()
                .build_eframe(|cc| StudioApp::new(cc, config, niri)),
        )
    }

    #[test]
    fn tab_cycles_nav_rail_tab_strip_and_situations() {
        use crate::focus::{FocusPosition, FocusRegion};
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        harness.state_mut().section = Section::Controller;
        harness.state_mut().controller_tab = ControllerTab::Bindings;
        harness.step();
        // The Buttons page records Content stops (header chips, combos, the
        // threshold slider), so Content joins the cycle before the wrap.
        for expected in [
            FocusRegion::NavRail,
            FocusRegion::ControllerTabs,
            FocusRegion::Situations,
            FocusRegion::Callouts,
            FocusRegion::Content,
            FocusRegion::NavRail,
        ] {
            harness.key_press(egui::Key::Tab);
            harness.step();
            assert_eq!(
                harness.state().focus.current(),
                Some(FocusPosition(expected, 0))
            );
        }
    }

    #[test]
    fn enter_activates_tab_strip_and_nav_rail() {
        use crate::bindings::Situation;
        use crate::focus::{FocusPosition, FocusRegion};
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        {
            let app = harness.state_mut();
            app.section = Section::Controller;
            app.controller_tab = ControllerTab::Bindings;
            app.buttons.open_dock_code("BTN_SOUTH", Situation::Desktop);
        }
        harness.step();
        assert!(harness.state().buttons.dock_target().is_some());
        harness.key_press(egui::Key::Tab);
        harness.step();
        harness.key_press(egui::Key::Tab);
        harness.step();
        assert_eq!(
            harness.state().focus.current(),
            Some(FocusPosition(FocusRegion::ControllerTabs, 0))
        );
        harness.key_press(egui::Key::ArrowRight);
        harness.step();
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_eq!(harness.state().controller_tab, ControllerTab::Analog);
        assert!(
            harness.state().buttons.dock_target().is_none(),
            "switching tabs closes the dock, like a click"
        );
        harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Tab);
        harness.step();
        assert_eq!(
            harness.state().focus.current(),
            Some(FocusPosition(FocusRegion::NavRail, 0))
        );
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert_eq!(harness.state().section, Section::FlyDigi);
    }

    #[test]
    fn f10_menu_navigates_and_activates_changes() {
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        harness.key_press(egui::Key::F10);
        harness.step();
        assert!(harness.state().show_menu);
        // Clean model: Save & Restart, Undo and Redo are disabled, so the
        // menu opens on Restart daemon.
        assert_eq!(harness.state().menu_index, 3);
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(harness.state().menu_index, 4);
        harness.key_press(egui::Key::ArrowDown);
        harness.step();
        assert_eq!(
            harness.state().menu_index,
            3,
            "arrows wrap over enabled items only"
        );
        harness.key_press(egui::Key::ArrowUp);
        harness.step();
        assert_eq!(harness.state().menu_index, 4);
        harness.key_press(egui::Key::Enter);
        harness.step();
        assert!(harness.state().show_changes);
        assert!(!harness.state().show_menu);
        // Esc closes the menu even with the engine idle: the menu is modal.
        harness.key_press(egui::Key::F10);
        harness.step();
        assert!(harness.state().show_menu);
        harness.key_press(egui::Key::Escape);
        harness.step();
        assert!(!harness.state().show_menu);
    }

    #[test]
    fn menu_opens_on_save_when_dirty() {
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        harness.state_mut().model["popup"]["width"] = serde_json::json!("32%");
        harness.step();
        harness.key_press(egui::Key::F10);
        harness.step();
        assert_eq!(harness.state().menu_index, 0);
    }

    #[test]
    fn esc_closes_menu_before_keyboard_mode() {
        use crate::focus::{FocusPosition, FocusRegion};
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        harness.state_mut().section = Section::Controller;
        harness.step();
        harness.key_press(egui::Key::Tab);
        harness.step();
        assert_eq!(
            harness.state().focus.current(),
            Some(FocusPosition(FocusRegion::NavRail, 0))
        );
        harness.key_press(egui::Key::F10);
        harness.step();
        assert!(harness.state().show_menu);
        harness.key_press(egui::Key::Escape);
        harness.step();
        assert!(!harness.state().show_menu);
        assert!(
            harness.state().focus.is_active(),
            "Esc closes the menu first"
        );
        harness.key_press(egui::Key::Escape);
        harness.step();
        assert!(!harness.state().focus.is_active());
    }

    #[test]
    fn hint_bar_names_modes_and_verbs() {
        use crate::bindings::Situation;
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        harness.state_mut().section = Section::Controller;
        harness.state_mut().controller_tab = ControllerTab::Bindings;
        harness.step();
        let (mode, hints) = harness.state().hint_state();
        assert_eq!(mode, "Pointer");
        assert!(hints.contains(&("Tab".to_string(), "keyboard".to_string())));
        assert!(hints.contains(&("F10".to_string(), "menu".to_string())));
        for (region, verb) in [
            ("Sections", "switch"),
            ("Tabs", "switch"),
            ("Situations", "switch"),
            ("Buttons", "edit"),
        ] {
            harness.key_press(egui::Key::Tab);
            harness.step();
            let (mode, hints) = harness.state().hint_state();
            assert_eq!(mode, region);
            assert!(
                hints.contains(&("Enter".to_string(), verb.to_string())),
                "{region} offers Enter to {verb}"
            );
        }
        // Shoulder sets swap the callout rows for the grid.
        harness.state_mut().buttons.situation = Situation::Set(niri_xmb::config::XhbSet::L);
        for _ in 0..4 {
            harness.key_press(egui::Key::Tab);
            harness.step();
        }
        let (mode, hints) = harness.state().hint_state();
        assert_eq!(mode, "Grid");
        assert!(hints.contains(&("Enter".to_string(), "edit".to_string())));
    }

    #[test]
    fn hint_bar_dock_assign_and_esc_target() {
        use crate::bindings::Situation;
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        {
            let app = harness.state_mut();
            app.section = Section::Controller;
            app.controller_tab = ControllerTab::Bindings;
            app.buttons.open_dock_code("BTN_SOUTH", Situation::Desktop);
        }
        harness.step();
        for _ in 0..5 {
            harness.key_press(egui::Key::Tab);
            harness.step();
        }
        let (mode, hints) = harness.state().hint_state();
        assert_eq!(mode, "Dock");
        assert!(hints.contains(&("Enter".to_string(), "assign".to_string())));
        assert!(
            hints.contains(&("Esc".to_string(), "close dock".to_string())),
            "Esc names the top of the ladder"
        );
        harness.state_mut().buttons.close_dock();
        harness.state_mut().buttons.adding_hold = true;
        harness.key_press(egui::Key::Tab);
        harness.step();
        let (mode, hints) = harness.state().hint_state();
        assert_eq!(mode, "Sections");
        assert!(hints.contains(&("Esc".to_string(), "cancel hold".to_string())));
    }

    #[test]
    fn takeover_roles_drive_engine_menu_and_back() {
        use crate::focus::{FocusPosition, FocusRegion};
        use crate::takeover::TakeoverRole;
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        harness.state_mut().section = Section::Controller;
        harness.state_mut().controller_tab = ControllerTab::Bindings;
        harness.step();
        harness.key_press(egui::Key::Tab);
        harness.step();
        let app = harness.state_mut();
        app.apply_takeover_role(TakeoverRole::Next, true);
        assert_eq!(
            app.focus.current(),
            Some(FocusPosition(FocusRegion::ControllerTabs, 0))
        );
        app.apply_takeover_role(TakeoverRole::Prev, true);
        assert_eq!(
            app.focus.current(),
            Some(FocusPosition(FocusRegion::NavRail, 0))
        );
        app.apply_takeover_role(TakeoverRole::Down, true);
        assert_eq!(
            app.focus.current(),
            Some(FocusPosition(FocusRegion::NavRail, 1))
        );
        app.apply_takeover_role(TakeoverRole::Menu, true);
        assert!(app.show_menu);
        app.apply_takeover_role(TakeoverRole::Down, true);
        assert_eq!(app.menu_index, 4, "roles steer the open menu");
        app.apply_takeover_role(TakeoverRole::Back, true);
        assert!(!app.show_menu);
        assert!(app.focus.is_active(), "Back closes the menu first");
        app.apply_takeover_role(TakeoverRole::Confirm, true);
        assert_eq!(app.section, Section::FlyDigi, "Confirm switches section");
        app.apply_takeover_role(TakeoverRole::Back, true);
        assert!(!app.focus.is_active(), "Back at rest leaves keyboard mode");
        // Gated roles do nothing while typing; Back and Menu stay live.
        app.focus.clear();
        app.apply_takeover_role(TakeoverRole::Next, false);
        assert!(!app.focus.is_active());
        app.apply_takeover_role(TakeoverRole::Menu, false);
        assert!(app.show_menu);
    }

    #[test]
    fn tab_strip_keeps_the_same_rect_on_every_controller_tab() {
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        harness.state_mut().section = Section::Controller;
        let mut first = None;
        for tab in ControllerTab::ALL {
            harness.state_mut().controller_tab = tab;
            harness.step();
            let rects = tab_strip_rects(&harness.ctx)
                .unwrap_or_else(|| panic!("tab strip missing on {:?}", tab));
            if let Some(first) = first {
                assert_eq!(first, rects, "{:?} moved the tab strip", tab);
            } else {
                assert!(rects.strip.width() > 0.0);
                first = Some(rects);
            }
        }
    }
}
