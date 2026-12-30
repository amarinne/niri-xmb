//! Controller section: tab bar and the stage that frames the map and pods.

mod artwork;
mod devices;
mod hotspots;
pub(crate) mod map;
mod pods;
#[cfg(test)]
mod render_shot;

pub(crate) use hotspots::{HINT_OPTIONS, HotspotShape, Template, requested_hints};
pub(crate) use pods::SourceChoice;

use self::hotspots::{is_left_stick, is_right_stick, stick_control_for_template};
use crate::focus::{page_id, paint_focus_ring};
use crate::live::{GamepadLiveView, LiveState};
use crate::widgets::{SectionId, icons, section_card_keyed};
use crate::{
    ACCENT, BORDER, FIELD_BG, OK, StudioApp, TEXT_DIM, TEXT_MUTED, WARN, card_frame,
    draw_cursor_icon,
};
use eframe::egui;
use egui::{Align, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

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
            Self::Device => "Device",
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
        let peripheral_selected =
            self.peripherals.device != crate::peripherals::ButtonsDevice::Gamepad;
        if !self.gamepad_enabled() && !peripheral_selected {
            self.controller_disabled_card(ui);
            return;
        }
        if !self.gamepad_enabled() && peripheral_selected {
            let width = ui.available_width();
            let frame = card_frame();
            let margin = frame.inner_margin.sum().x;
            frame.show(ui, |ui| {
                ui.set_width((width - margin).max(0.0));
                self.buttons_device_strip(ui);
                ui.add_space(6.0);
                match self.peripherals.device {
                    crate::peripherals::ButtonsDevice::TartarusPro => {
                        self.tartarus_buttons_page(ui);
                    }
                    crate::peripherals::ButtonsDevice::FootPedal => {
                        self.foot_pedal_buttons_page(ui);
                    }
                    crate::peripherals::ButtonsDevice::Gamepad => {}
                }
            });
            ui.add_space(8.0);
            return;
        }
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

    /// Verb-accessible opt-in card shown while `gamepad.enabled = false`.
    fn controller_disabled_card(&mut self, ui: &mut Ui) {
        let title = crate::i18n::label_for_key("ui.section.controller", "Controller");
        let avail_w = ui.available_width();
        let avail_h = ui.available_height();
        let card_w = avail_w.min(600.0);
        let lead = ((avail_w - card_w) * 0.5).max(0.0);
        let top_pad = ((avail_h - 210.0) * 0.22).clamp(12.0, 72.0);
        ui.add_space(top_pad);
        ui.horizontal(|ui| {
            if lead > 0.0 {
                ui.add_space(lead);
            }
            ui.allocate_ui_with_layout(
                Vec2::new(card_w, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(card_w);
                    let group = crate::focus::open_group(ui, "controller-disabled", title, false);
                    let frame = card_frame().inner_margin(egui::Margin::same(18));
                    let response = frame.show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let texture_id = self.xbox_texture.as_ref().map(egui::TextureHandle::id);
                        let show_art = card_w >= 480.0 && texture_id.is_some();
                        if show_art {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 18.0;
                                let art_w = 160.0;
                                let art_h = art_w * (403.0 / 441.0);
                                egui::Frame::new()
                                    .fill(FIELD_BG)
                                    .stroke(Stroke::new(1.0_f32, BORDER))
                                    .corner_radius(8.0)
                                    .inner_margin(egui::Margin::same(10))
                                    .show(ui, |ui| {
                                        let (rect, _) = ui.allocate_exact_size(
                                            Vec2::new(art_w, art_h),
                                            Sense::hover(),
                                        );
                                        if let Some(id) = texture_id {
                                            ui.painter().image(
                                                id,
                                                rect,
                                                Rect::from_min_max(
                                                    Pos2::new(0.0, 0.0),
                                                    Pos2::new(1.0, 1.0),
                                                ),
                                                crate::style::with_alpha(crate::style::WHITE, 130),
                                            );
                                        }
                                    });
                                ui.vertical(|ui| {
                                    ui.add_space(10.0);
                                    self.controller_disabled_copy_and_cta(ui);
                                });
                            });
                        } else {
                            self.controller_disabled_copy_and_cta(ui);
                        }
                    });
                    crate::focus::close_group(ui, group, response.response.rect);
                },
            );
        });
    }

    fn controller_disabled_copy_and_cta(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
            ui.painter().circle_filled(dot_rect.center(), 3.0, TEXT_DIM);
            ui.label(
                RichText::new("Gamepad Off")
                    .size(15.0)
                    .strong()
                    .color(crate::style::TEXT),
            );
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new("Enable gamepad input to configure buttons, sticks, and devices.")
                .size(12.0)
                .color(TEXT_MUTED),
        );
        ui.add_space(14.0);
        let label = crate::i18n::label_for_key("ui.controller.enable", "Enable Gamepad");
        let button = crate::tt(
            ui.add(
                egui::Button::new(RichText::new(label).strong().color(crate::style::WHITE))
                    .fill(ACCENT.gamma_multiply(0.60))
                    .min_size(Vec2::new(0.0, 28.0)),
            ),
            "ui.controller.enable",
        );
        crate::focus::mark_kind(ui, button.id, crate::focus::FieldKind::Action);
        crate::focus::mark_row(
            ui,
            egui::Rect::from_min_max(
                button.rect.left_top(),
                egui::pos2(button.rect.left(), button.rect.bottom()),
            ),
            label,
        );
        self.note_content(&button);
        if button.clicked() {
            crate::model::set_json_path(
                &mut self.model,
                "gamepad.enabled",
                serde_json::Value::Bool(true),
            );
            if self.focus.is_active() {
                self.focus.sync_later(page_id(self.section.index(), 0));
            }
        }
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            let tartarus_btn = ui.button("Tartarus Pro");
            self.note_content(&tartarus_btn);
            if tartarus_btn.clicked() {
                self.peripherals.device = crate::peripherals::ButtonsDevice::TartarusPro;
            }
            let pedal_btn = ui.button("Foot Pedal");
            self.note_content(&pedal_btn);
            if pedal_btn.clicked() {
                self.peripherals.device = crate::peripherals::ButtonsDevice::FootPedal;
            }
        });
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
                "Stick Response",
                |ui| self.stick_live_panel(ui, view, synced),
            );
        }
    }

    /// Page tab strip at the left edge. The sidebar already names the page,
    /// so there is no title; the strip sits in the same row for every tab, so
    /// it never moves.
    fn controller_page_header(&mut self, ui: &mut Ui) {
        let mut tabs = [Rect::NOTHING; 4];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (slot, tab) in tabs.iter_mut().zip(ControllerTab::ALL) {
                *slot = self.controller_tab_button(ui, tab);
            }
        });
        for (index, rect) in tabs.iter().enumerate() {
            let section = self.section.index();
            let label = ControllerTab::ALL[index].label();
            self.focus.register_page(section, index, *rect, label);
            if self.focus.focused(page_id(section, index)) {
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
    /// and live stream telemetry rate. Shown on Analog, Diagnostics, and Device tabs.
    fn controller_stage_header(&mut self, ui: &mut Ui, live: &LiveState, view: &GamepadLiveView) {
        let is_connected = view.connected > 0;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if view.device_name.is_empty() {
                    "No Controller"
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
                    "Connected"
                } else {
                    "Not Detected"
                })
                .size(10.0)
                .color(dot),
            );
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let rate = if live.gamepad_hz > 0.5 {
                format!("{:.0} Hz", live.gamepad_hz)
            } else {
                "Idle".to_string()
            };
            let mode = match self.gamepad_mode_name() {
                "navi" => "Navi",
                "game" => "Game",
                _ => "Off",
            };
            let count = self.connected_count();
            let count_str = if count > 1 {
                format!("{count} Devices · ")
            } else {
                String::new()
            };
            let telemetry = ui.label(
                RichText::new(format!("{count_str}{rate} · {mode}"))
                    .monospace()
                    .size(9.5)
                    .color(TEXT_DIM),
            );
            let error = live.status["error"].as_str().unwrap_or(&live.error);
            crate::widgets::warn_hover(ui, telemetry.rect, error);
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
                self.diagnostics_groups(ui, live, view);
            }
            ControllerTab::Device => {
                self.device_groups(ui);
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
            crate::style::WHITE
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
            crate::style::with_alpha(ACCENT, 30)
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
                self.focus.sync(page_id(self.section.index(), index));
            }
            self.select_controller_tab(tab);
        }
        rect
    }

    /// Switch controller tabs from a click or Enter, closing the dock.
    pub(crate) fn select_controller_tab(&mut self, tab: ControllerTab) {
        if self.controller_tab != tab {
            self.source_prompt = None;
            self.selected_point = None;
            self.buttons.close_dock();
            self.buttons.close_overlays();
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
        assert_eq!(ControllerTab::Device.label(), "Device");
        assert_eq!(
            ControllerTab::ALL.map(ControllerTab::label),
            ["Buttons", "Analog", "Diagnostics", "Device"]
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
        let niri = crate::journey::daemon_binary();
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
                .build_eframe(|cc| StudioApp::new(cc, config, niri)),
        )
    }

    fn key(harness: &mut Harness<'static, StudioApp>, key: egui::Key) {
        harness.key_press(key);
        harness.step();
        harness.step();
    }

    fn current_kind(harness: &Harness<'static, StudioApp>) -> Option<crate::focus::NodeKind> {
        harness
            .state()
            .focus
            .current()
            .map(|node| node.kind.clone())
    }

    #[test]
    fn verbs_walk_the_rail_and_the_page_tabs() {
        use crate::bindings::Situation;
        use crate::focus::NodeKind;
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        {
            let app = harness.state_mut();
            app.model["gamepad"]["enabled"] = serde_json::json!(true);
            app.section = Section::Controller;
            app.controller_tab = ControllerTab::Bindings;
            app.buttons.open_dock_code("BTN_SOUTH", Situation::Desktop);
        }
        harness.step();
        assert!(harness.state().buttons.dock_target().is_some());
        let controller_idx = Section::Controller.index();
        // The first verb only shows the ring, on the shown section.
        key(&mut harness, egui::Key::ArrowDown);
        assert_eq!(
            current_kind(&harness),
            Some(NodeKind::Section(controller_idx))
        );
        // Confirm enters the section at its shown page.
        key(&mut harness, egui::Key::Enter);
        assert_eq!(current_kind(&harness), Some(NodeKind::Page(0)));
        // Right moves to the next tab and shows it, closing the dock.
        key(&mut harness, egui::Key::ArrowRight);
        assert_eq!(current_kind(&harness), Some(NodeKind::Page(1)));
        assert_eq!(harness.state().controller_tab, ControllerTab::Analog);
        assert!(
            harness.state().buttons.dock_target().is_none(),
            "switching tabs closes the dock, like a click"
        );
        // Close goes out one level, to the rail; Down moves to FlyDigi without wrap.
        key(&mut harness, egui::Key::Escape);
        assert_eq!(
            current_kind(&harness),
            Some(NodeKind::Section(controller_idx))
        );
        key(&mut harness, egui::Key::ArrowDown);
        key(&mut harness, egui::Key::ArrowDown);
        assert_eq!(
            current_kind(&harness),
            Some(NodeKind::Section(Section::FlyDigi.index())),
            "down stops at the bottom of the rail without wrapping"
        );
        key(&mut harness, egui::Key::Enter);
        assert_eq!(harness.state().section, Section::FlyDigi);
        assert!(
            harness.state().focus.path().len() >= 2,
            "confirm on a one-page section lands on its first group"
        );
    }

    #[test]
    fn close_at_the_rail_opens_the_menu_which_navigates_and_activates() {
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        key(&mut harness, egui::Key::Escape);
        assert!(
            harness.state().show_menu,
            "close with no ring opens the menu"
        );
        // Clean model: Save & Restart, Undo and Redo are disabled, so the
        // menu opens on Restart daemon.
        assert_eq!(harness.state().menu_index, 3);
        key(&mut harness, egui::Key::ArrowDown);
        assert_eq!(harness.state().menu_index, 4);
        key(&mut harness, egui::Key::ArrowDown);
        assert_eq!(harness.state().menu_index, 5);
        key(&mut harness, egui::Key::ArrowDown);
        assert_eq!(
            harness.state().menu_index,
            3,
            "arrows wrap over enabled items only"
        );
        key(&mut harness, egui::Key::ArrowUp);
        assert_eq!(harness.state().menu_index, 5);
        key(&mut harness, egui::Key::ArrowUp);
        assert_eq!(harness.state().menu_index, 4);
        key(&mut harness, egui::Key::Enter);
        assert!(harness.state().show_changes);
        assert!(!harness.state().show_menu);
        // From the rail: close opens the menu, close again dismisses it and
        // keeps the ring on the rail.
        key(&mut harness, egui::Key::ArrowDown);
        assert!(harness.state().focus.is_active());
        key(&mut harness, egui::Key::Escape);
        assert!(harness.state().show_menu);
        key(&mut harness, egui::Key::Escape);
        assert!(!harness.state().show_menu);
        assert!(
            harness.state().focus.is_active(),
            "close shuts the menu first"
        );
    }

    #[test]
    fn menu_opens_on_save_when_dirty() {
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        harness.state_mut().model["popup"]["width"] = serde_json::json!("32%");
        harness.step();
        key(&mut harness, egui::Key::Escape);
        assert_eq!(harness.state().menu_index, 0);
    }

    #[test]
    fn hint_bar_names_each_level_and_its_verbs() {
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        harness.state_mut().model["gamepad"]["enabled"] = serde_json::json!(true);
        harness.state_mut().section = Section::Controller;
        harness.state_mut().controller_tab = ControllerTab::Device;
        harness.step();
        let (mode, hints) = harness.state().hint_state();
        assert_eq!(mode, "Pointer");
        assert!(hints.contains(&("Esc".to_string(), "menu".to_string())));
        key(&mut harness, egui::Key::ArrowDown);
        let (mode, hints) = harness.state().hint_state();
        assert_eq!(mode, "Sections");
        assert!(hints.contains(&("Enter".to_string(), "open".to_string())));
        assert!(hints.contains(&("Esc".to_string(), "menu".to_string())));
        assert!(hints.contains(&("Shift+Tab/Tab".to_string(), "page".to_string())));
        key(&mut harness, egui::Key::Enter);
        assert_eq!(harness.state().hint_state().0, "Pages");
        key(&mut harness, egui::Key::Enter);
        let (mode, hints) = harness.state().hint_state();
        assert_eq!(mode, "Groups");
        assert!(hints.contains(&("Esc".to_string(), "back".to_string())));
        // After a pad verb the hint bar names pad glyphs.
        crate::journey::press_verb(&mut harness, crate::verbs::Verb::Right);
        let (_, hints) = harness.state().hint_state();
        assert!(
            hints.contains(&("A".to_string(), "open".to_string())),
            "{hints:?}"
        );
        assert!(hints.contains(&("B".to_string(), "back".to_string())));
        assert!(hints.contains(&("LB/RB".to_string(), "page".to_string())));
        assert!(hints.contains(&("D-pad".to_string(), "move".to_string())));
    }

    #[test]
    fn hint_bar_names_the_dock_and_its_close() {
        use crate::bindings::Situation;
        use crate::focus::ItemGroup;
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        {
            let app = harness.state_mut();
            app.model["gamepad"]["enabled"] = serde_json::json!(true);
            app.section = Section::Controller;
            app.controller_tab = ControllerTab::Bindings;
            app.buttons.open_dock_code("BTN_SOUTH", Situation::Desktop);
        }
        harness.step();
        harness.step();
        // The dock's own buttons are native stops; the first item node is
        // the first action.
        let dock_item = harness
            .state()
            .focus
            .nodes()
            .iter()
            .find(|node| matches!(node.kind, crate::focus::NodeKind::Item(ItemGroup::Dock, _)))
            .map(|node| node.id)
            .expect("the dock lists actions");
        assert!(harness.state_mut().focus.focus_node(dock_item));
        harness.step();
        let (mode, hints) = harness.state().hint_state();
        assert_eq!(mode, "Field");
        assert!(hints.contains(&("Enter".to_string(), "assign".to_string())));
        assert!(hints.contains(&("Esc".to_string(), "close dock".to_string())));
        harness.state_mut().buttons.close_dock();
    }

    #[test]
    fn pad_verbs_drive_the_tree_the_menu_and_back() {
        use crate::focus::NodeKind;
        use crate::journey::press_verb;
        use crate::verbs::Verb;
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        {
            let app = harness.state_mut();
            app.model["gamepad"]["enabled"] = serde_json::json!(true);
            app.loaded["gamepad"]["enabled"] = serde_json::json!(true);
            app.history_cursor["gamepad"]["enabled"] = serde_json::json!(true);
            app.synced_model["gamepad"]["enabled"] = serde_json::json!(true);
            app.section = Section::Controller;
            app.controller_tab = ControllerTab::Bindings;
        }
        harness.step();
        let controller_idx = Section::Controller.index();
        press_verb(&mut harness, Verb::Down);
        assert_eq!(
            current_kind(&harness),
            Some(NodeKind::Section(controller_idx))
        );
        press_verb(&mut harness, Verb::Confirm);
        assert_eq!(current_kind(&harness), Some(NodeKind::Page(0)));
        // Next/previous switch the page tab and keep the depth.
        press_verb(&mut harness, Verb::Next);
        assert_eq!(harness.state().controller_tab, ControllerTab::Analog);
        assert_eq!(current_kind(&harness), Some(NodeKind::Page(1)));
        press_verb(&mut harness, Verb::Previous);
        assert_eq!(harness.state().controller_tab, ControllerTab::Bindings);
        press_verb(&mut harness, Verb::Close);
        press_verb(&mut harness, Verb::Down);
        assert_eq!(
            current_kind(&harness),
            Some(NodeKind::Section(Section::FlyDigi.index()))
        );
        press_verb(&mut harness, Verb::Close);
        assert!(
            harness.state().show_menu,
            "close at the rail opens the menu"
        );
        press_verb(&mut harness, Verb::Down);
        assert_eq!(harness.state().menu_index, 4, "verbs steer the open menu");
        press_verb(&mut harness, Verb::Close);
        assert!(!harness.state().show_menu, "close again dismisses it");
        press_verb(&mut harness, Verb::Confirm);
        assert_eq!(
            harness.state().section,
            Section::FlyDigi,
            "confirm switches section"
        );
    }

    #[test]
    fn tab_strip_keeps_the_same_rect_on_every_controller_tab() {
        let Some(mut harness) = harness() else {
            return;
        };
        harness.step();
        harness.state_mut().model["gamepad"]["enabled"] = serde_json::json!(true);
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
