//! Dedicated `Tartarus` section hosting the interactive 28-control Razer
//! Tartarus Pro visual mapper and the Logitech B100 foot pedal tab.

use super::key_record::egui_key_to_binding;
use super::{MonitorSnapshot, TartarusActionTarget, TartarusTab, resolve_niri_xmb_bin};
use crate::StudioApp;
use crate::card_frame;
use crate::focus::{close_group, open_group, page_id, paint_focus_ring};
use crate::style::{
    ACCENT, BORDER, CARD, FIELD_BG, OK, TARTARUS_ACTIVE_BG, TARTARUS_AMBER, TARTARUS_AMBER_BG,
    TARTARUS_AMBER_BORDER, TARTARUS_APPLY_BG, TARTARUS_CROSS, TARTARUS_CROSS_HUB,
    TARTARUS_CROSS_RING, TARTARUS_DANGER_BG, TARTARUS_MINT, TARTARUS_MINT_BORDER, TARTARUS_OFF,
    TARTARUS_OFF_BG, TARTARUS_OFF_BORDER, TARTARUS_PILL_BG, TARTARUS_SCAN_ROW_BG, TEXT,
    TEXT_BRIGHT, TEXT_DIM, TEXT_MUTED, WHITE, WIDGET_ACTIVE_BG, WIDGET_INACTIVE_BG, with_alpha,
};
use crate::widgets::icons;
use eframe::egui::{
    self, Align, Align2, CornerRadius, Event, FontId, Key, Layout, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};
use niri_xmb::peripherals::model::{
    CANVAS_HEIGHT, CANVAS_WIDTH, ControlGroup, TARTARUS_CONTROLS, control_by_name, dpad_controls,
    format_badge_studio, format_readable_studio, hit_test_control,
};

const QUICK_ROW_1: &[(&str, &str)] = &[
    ("LMB", "BTN LEFT"),
    ("RMB", "BTN RIGHT"),
    ("Mid", "BTN MIDDLE"),
    ("Back", "BTN SIDE"),
    ("Fwd", "BTN EXTRA"),
    ("Scroll Up", "Scroll \u{2191}"),
    ("Scroll Down", "Scroll \u{2193}"),
];

const QUICK_ROW_2: &[(&str, &str)] = &[
    ("F13", "F13"),
    ("F14", "F14"),
    ("Mute", "MUTE"),
    ("Vol-", "VOLUMEDOWN"),
    ("Vol+", "VOLUMEUP"),
    ("Disable", "NONE"),
    ("Reset", "__RESET__"),
];

impl StudioApp {
    /// Dedicated top-level `Tartarus` section with native tab strip
    /// (`Tartarus Pro` and `Foot Pedal`) matching `Controller`.
    pub(crate) fn tartarus_section(&mut self, ui: &mut Ui) {
        self.peripherals.ensure_loaded(ui.ctx());
        self.peripherals.poll_scanner(ui.ctx());
        let snap = self.peripherals.snapshot();

        self.tartarus_page_header(ui, &snap);

        let width = ui.available_width();
        let frame = card_frame();
        let margin = frame.inner_margin.sum().x;
        frame.show(ui, |ui| {
            ui.set_width((width - margin).max(0.0));
            match self.peripherals.tab {
                TartarusTab::TartarusPro => self.tartarus_buttons_page(ui, &snap),
                TartarusTab::FootPedal => self.foot_pedal_buttons_page(ui, &snap),
            }
        });
    }

    fn tartarus_page_header(&mut self, ui: &mut Ui, snap: &MonitorSnapshot) {
        let mut tabs = [Rect::NOTHING; 2];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (slot, tab) in tabs.iter_mut().zip(TartarusTab::ALL) {
                *slot = self.tartarus_tab_button(ui, tab);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (connected, remap_active, device_name) = match self.peripherals.tab {
                    TartarusTab::TartarusPro => (
                        snap.tartarus_connected,
                        snap.tartarus_remap.active,
                        "Razer Tartarus Pro",
                    ),
                    TartarusTab::FootPedal => (
                        snap.pedal_connected,
                        snap.pedal_remap.active,
                        "Logitech B100",
                    ),
                };
                let (remap_label, remap_bg, remap_fg, remap_bd) = if remap_active {
                    ("Remap Active", TARTARUS_ACTIVE_BG, OK, OK)
                } else {
                    ("Remap Off", FIELD_BG, TEXT_MUTED, BORDER)
                };
                paint_status_pill(ui, remap_label, remap_bg, remap_fg, remap_bd);
                let (conn_label, conn_col) = if connected {
                    ("Connected", OK)
                } else {
                    ("Offline", TEXT_MUTED)
                };
                paint_status_pill(ui, conn_label, FIELD_BG, conn_col, BORDER);
                ui.label(RichText::new(device_name).size(11.0).color(TEXT_MUTED));
            });
        });
        for (index, rect) in tabs.iter().enumerate() {
            let section = self.section.index();
            let label = TartarusTab::ALL[index].label();
            self.focus.register_page(section, index, *rect, label);
            if self.focus.focused(page_id(section, index)) {
                paint_focus_ring(ui, *rect);
            }
        }
        ui.add_space(8.0);
    }

    fn tartarus_tab_button(&mut self, ui: &mut Ui, tab: TartarusTab) -> Rect {
        let is_selected = self.peripherals.tab == tab;
        let color = if is_selected { TEXT_BRIGHT } else { TEXT_DIM };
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
            with_alpha(ACCENT, 30)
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
            TartarusTab::TartarusPro => icons::paint_keyboard(painter, icon, color),
            TartarusTab::FootPedal => icons::paint_gear(painter, icon, color),
        }
        painter.galley(
            Pos2::new(rect.min.x + 28.0, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        if response.clicked() {
            if let Some(index) = TartarusTab::ALL
                .iter()
                .position(|candidate| *candidate == tab)
            {
                self.focus.sync(page_id(self.section.index(), index));
            }
            self.peripherals.set_tab(tab);
        }
        rect
    }

    pub(crate) fn tartarus_buttons_page(&mut self, ui: &mut Ui, snap: &MonitorSnapshot) {
        self.handle_tartarus_recording_keys(ui.ctx());

        let avail_w = ui.available_width();
        let compact_height = ui.ctx().screen_rect().height() < 760.0;

        if avail_w >= 860.0 {
            let gap = 14.0;
            let canvas_w = ((avail_w - gap) * 0.46).clamp(320.0, 540.0);
            let right_w = (avail_w - canvas_w - gap).max(340.0);
            let max_canvas_h = if compact_height { 430.0 } else { 620.0 };
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(canvas_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(canvas_w);
                        self.tartarus_visual_canvas(ui, canvas_w, max_canvas_h);
                    },
                );
                ui.add_space(gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(right_w);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        self.tartarus_right_pane(ui, compact_height);
                    },
                );
            });
        } else {
            let canvas_w = avail_w.min(440.0);
            self.tartarus_visual_canvas(ui, canvas_w, 400.0);
            ui.add_space(6.0);
            self.tartarus_right_pane(ui, compact_height);
        }

        ui.add_space(if compact_height { 6.0 } else { 8.0 });
        self.tartarus_footer_bar(ui, snap, compact_height);
    }

    fn handle_tartarus_recording_keys(&mut self, ctx: &egui::Context) {
        if self.peripherals.scan_active_control.is_some() {
            let esc = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            if esc {
                self.peripherals.suppress_nav_for_frame();
                self.peripherals.stop_scan();
            }
            return;
        }
        if !self.peripherals.tartarus_recording {
            return;
        }
        self.peripherals.suppress_nav_for_frame();
        let mut captured: Option<Option<String>> = None;
        ctx.input_mut(|input| {
            input.events.retain(|ev| {
                if captured.is_some() {
                    return true;
                }
                if let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = ev
                {
                    if *key == Key::Escape {
                        captured = Some(None);
                        return false;
                    }
                    if let Some(binding) = egui_key_to_binding(*key, *modifiers) {
                        captured = Some(Some(binding));
                        return false;
                    }
                }
                true
            });
        });
        if let Some(result) = captured {
            self.peripherals.tartarus_recording = false;
            match result {
                None => self.peripherals.post_tartarus_notice("Record Cancelled"),
                Some(binding) => {
                    let target = self.peripherals.selected_control.clone();
                    self.peripherals
                        .apply_tartarus_override(&target, Some(&binding));
                }
            }
        }
    }

    fn tartarus_visual_canvas(&mut self, ui: &mut Ui, width: f32, max_height: f32) {
        let aspect = CANVAS_HEIGHT as f32 / CANVAS_WIDTH as f32;
        let height = (width * aspect).clamp(320.0, max_height);
        let draw_w = height / aspect;
        let draw_size = Vec2::new(draw_w, height);
        let scale = draw_w / CANVAS_WIDTH as f32;

        let tex_id = self.peripherals.ensure_pad_texture(ui.ctx()).id();

        let (outer, response) =
            ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
        let canvas_rect = Rect::from_center_size(outer.center(), draw_size);

        let painter = ui.painter();
        painter.rect_filled(outer, 8.0, FIELD_BG);
        painter.rect_stroke(outer, 8.0, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
        painter.image(
            tex_id,
            canvas_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            WHITE,
        );

        // Pointer hit-testing in 620x710 photo coordinate space (zero I/O).
        if let Some(pos) = response.hover_pos() {
            let px = (pos.x - canvas_rect.min.x) / scale;
            let py = (pos.y - canvas_rect.min.y) / scale;
            self.peripherals.hovered_control = hit_test_control(px, py).map(str::to_string);
        } else {
            self.peripherals.hovered_control = None;
        }
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let px = (pos.x - canvas_rect.min.x) / scale;
            let py = (pos.y - canvas_rect.min.y) / scale;
            if let Some(hit) = hit_test_control(px, py) {
                self.peripherals.select_control(hit);
            }
        }

        // Subtle D-pad connector cross under the 4 directional pills.
        let to_screen = |x: f32, y: f32| {
            Pos2::new(canvas_rect.min.x + x * scale, canvas_rect.min.y + y * scale)
        };
        let [up, right, down, left] = dpad_controls();
        painter.line_segment(
            [to_screen(up.x, up.y), to_screen(down.x, down.y)],
            Stroke::new((3.0 * scale).max(1.5), TARTARUS_CROSS),
        );
        painter.line_segment(
            [to_screen(left.x, left.y), to_screen(right.x, right.y)],
            Stroke::new((3.0 * scale).max(1.5), TARTARUS_CROSS),
        );
        let hub = to_screen(up.x, left.y);
        painter.circle_filled(hub, (5.0 * scale).max(3.0), TARTARUS_CROSS_HUB);
        painter.circle_stroke(
            hub,
            (5.0 * scale).max(3.0),
            Stroke::new(1.0_f32, TARTARUS_CROSS_RING),
        );

        // Paint all 28 physical control badges.
        for c in &TARTARUS_CONTROLS {
            let eff = self.peripherals.tartarus_effective(c.name);
            let is_remapped = self.peripherals.tartarus_is_remapped(c.name);
            let is_disabled = eff == "NONE";
            let is_selected = self.peripherals.selected_control == c.name;
            let is_hovered = self.peripherals.hovered_control.as_deref() == Some(c.name);
            let is_scan = self.peripherals.scan_active_control.as_deref() == Some(c.name);

            let compact = matches!(c.group, ControlGroup::Wheel | ControlGroup::Pad);
            let badge = format_badge_studio(&eff, compact);

            let (fg, bg, border) = if is_disabled {
                (TARTARUS_OFF, TARTARUS_OFF_BG, TARTARUS_OFF_BORDER)
            } else if is_remapped {
                (TARTARUS_AMBER, TARTARUS_AMBER_BG, TARTARUS_AMBER_BORDER)
            } else {
                (TARTARUS_MINT, TARTARUS_PILL_BG, TARTARUS_MINT_BORDER)
            };

            let center = to_screen(c.x, c.y + c.badge_dy);
            let pw = c.badge_w * scale;
            let ph = c.badge_h * scale;
            let pill = Rect::from_center_size(center, Vec2::new(pw, ph));

            // Non-overlapping rounded frame around keycap/pill bounds while scanning.
            if is_scan {
                let scan_rect = if c.group == ControlGroup::Key {
                    let kw = if c.name == "20" { 82.0 } else { 66.0 } * scale;
                    let kh = if c.name == "20" { 74.0 } else { 58.0 } * scale;
                    let top_c = to_screen(c.x, c.y + 2.0);
                    Rect::from_center_size(top_c, Vec2::new(kw, kh)).union(pill.expand(3.0))
                } else {
                    pill.expand(4.0)
                };
                painter.rect_stroke(
                    scan_rect,
                    CornerRadius::same(8),
                    Stroke::new(2.5_f32, TARTARUS_MINT),
                    StrokeKind::Outside,
                );
            }

            let (stroke_color, stroke_w) = if is_selected && !is_scan {
                (ACCENT, 2.2_f32)
            } else if is_hovered {
                (TEXT_BRIGHT, 1.8_f32)
            } else if is_remapped {
                (border, 1.6_f32)
            } else {
                (border, 1.0_f32)
            };

            painter.rect_filled(pill, CornerRadius::same(5), bg);
            painter.rect_stroke(
                pill,
                CornerRadius::same(5),
                Stroke::new(stroke_w, stroke_color),
                StrokeKind::Inside,
            );

            if is_selected && !is_scan {
                painter.rect_stroke(
                    pill.expand(2.0),
                    CornerRadius::same(7),
                    Stroke::new(1.5_f32, with_alpha(ACCENT, 190)),
                    StrokeKind::Outside,
                );
            }

            let base_font = match c.group {
                ControlGroup::Key => 14.0 * scale,
                ControlGroup::Thumb => 12.0 * scale,
                ControlGroup::Wheel | ControlGroup::Pad => 11.0 * scale,
            }
            .clamp(8.5, 15.0);
            let font_size = if badge.len() > 5 {
                (base_font * 0.86).max(8.0)
            } else {
                base_font
            };
            painter.text(
                pill.center(),
                Align2::CENTER_CENTER,
                badge,
                FontId::proportional(font_size),
                fg,
            );
        }
    }

    fn tartarus_right_pane(&mut self, ui: &mut Ui, compact: bool) {
        // 2-column 28-control list (14 rows x 2 cols), tightened so 900x600 fits cleanly.
        let row_h = if compact { 16.5 } else { 20.0 };
        let grid_group = open_group(ui, "tartarus-controls", "Controls", false);
        let grid_resp = ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = if compact { 1.5 } else { 2.0 };
            let col_gap = 6.0;
            let col_w = ((ui.available_width() - col_gap) * 0.5).max(130.0);
            for row_idx in 0..14 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = col_gap;
                    for col in 0..2 {
                        let idx = col * 14 + row_idx;
                        let c = &TARTARUS_CONTROLS[idx];
                        self.tartarus_control_row(ui, c.name, c.display_name, col_w, row_h);
                    }
                });
            }
        });
        close_group(ui, grid_group, grid_resp.response.rect);

        ui.add_space(if compact { 4.0 } else { 8.0 });

        // Inspector card for the selected control.
        let insp_group = open_group(ui, "tartarus-inspector", "Selected Control", false);
        let insp_frame = egui::Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(if compact { 6 } else { 10 }));
        let insp_resp = insp_frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.tartarus_inspector_body(ui, compact);
        });
        close_group(ui, insp_group, insp_resp.response.rect);
    }

    fn tartarus_control_row(
        &mut self,
        ui: &mut Ui,
        name: &str,
        display_name: &str,
        width: f32,
        height: f32,
    ) {
        let eff = self.peripherals.tartarus_effective(name);
        let is_remapped = self.peripherals.tartarus_is_remapped(name);
        let is_sel = self.peripherals.selected_control == name;
        let is_scan = self.peripherals.scan_active_control.as_deref() == Some(name);

        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
        self.note_content(&resp);

        let bg = if is_sel {
            WIDGET_ACTIVE_BG
        } else if is_scan {
            TARTARUS_SCAN_ROW_BG
        } else if resp.hovered() {
            WIDGET_INACTIVE_BG
        } else {
            FIELD_BG
        };
        let bd = if is_sel {
            ACCENT
        } else if is_scan {
            TARTARUS_MINT
        } else {
            BORDER
        };
        let name_col = if is_sel {
            ACCENT
        } else if is_scan {
            TARTARUS_MINT
        } else {
            TEXT_MUTED
        };
        let val_col = if eff == "NONE" {
            TARTARUS_OFF
        } else if is_remapped {
            TARTARUS_AMBER
        } else {
            TARTARUS_MINT
        };

        let mut val_txt = format_readable_studio(&eff);
        if val_txt.len() > 13 {
            val_txt = format_badge_studio(&eff, false);
        }

        let painter = ui.painter();
        painter.rect_filled(rect, 4.0, bg);
        painter.rect_stroke(rect, 4.0, Stroke::new(1.0_f32, bd), StrokeKind::Inside);
        painter.text(
            Pos2::new(rect.left() + 6.0, rect.center().y),
            Align2::LEFT_CENTER,
            display_name,
            FontId::proportional(9.5),
            name_col,
        );
        painter.text(
            Pos2::new(rect.right() - 6.0, rect.center().y),
            Align2::RIGHT_CENTER,
            val_txt,
            FontId::proportional(9.5),
            val_col,
        );
        if resp.clicked() {
            self.peripherals.select_control(name);
        }
    }

    fn tartarus_inspector_body(&mut self, ui: &mut Ui, compact: bool) {
        let sel = self.peripherals.selected_control.clone();
        let display_name = control_by_name(&sel).map_or(sel.as_str(), |c| c.display_name);
        let hw = self.peripherals.tartarus_hw(&sel);
        let eff = self.peripherals.tartarus_effective(&sel);
        let is_remapped = self.peripherals.tartarus_is_remapped(&sel);

        let (state_lbl, state_col) = if eff == "NONE" {
            ("Off", TARTARUS_OFF)
        } else if is_remapped {
            ("Remapped", TARTARUS_AMBER)
        } else {
            ("Default", TARTARUS_MINT)
        };

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(display_name)
                    .size(if compact { 13.0 } else { 15.0 })
                    .strong()
                    .color(TEXT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                paint_status_pill(ui, state_lbl, FIELD_BG, state_col, state_col);
            });
        });

        ui.add_space(if compact { 2.0 } else { 4.0 });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(RichText::new("Hardware").size(10.5).color(TEXT_MUTED));
            ui.label(
                RichText::new(format_readable_studio(&hw))
                    .size(10.5)
                    .color(TEXT),
            );
            ui.add_space(12.0);
            ui.label(RichText::new("Assigned").size(10.5).color(TEXT_MUTED));
            ui.label(
                RichText::new(format_readable_studio(&eff))
                    .size(10.5)
                    .strong()
                    .color(state_col),
            );
        });

        ui.add_space(if compact { 4.0 } else { 6.0 });

        // Text entry + Record + Save (validation error anchored strictly to text input).
        let mut commit = false;
        let ctrl_h = if compact { 21.0 } else { 24.0 };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let input_w = (ui.available_width() - 134.0).max(110.0);
            let edit = ui.add_sized(
                Vec2::new(input_w, ctrl_h),
                egui::TextEdit::singleline(&mut self.peripherals.tartarus_draft)
                    .id(egui::Id::new("tartarus-binding-input")),
            );
            crate::focus::mark_local_text(ui, edit.id);
            self.note_content(&edit);
            if edit.gained_focus() && self.peripherals.tartarus_recording {
                self.peripherals.tartarus_recording = false;
            }
            if edit.changed() {
                self.peripherals.tartarus_input_feedback.clear();
            }
            if !self.peripherals.tartarus_input_feedback.is_empty() {
                crate::widgets::warn_hover(
                    ui,
                    edit.rect,
                    &self.peripherals.tartarus_input_feedback,
                );
            }
            if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                commit = true;
            }

            let rec_label = if self.peripherals.tartarus_recording {
                "Listening"
            } else {
                "Record"
            };
            let rec_fill = if self.peripherals.tartarus_recording {
                TARTARUS_AMBER_BG
            } else {
                WIDGET_INACTIVE_BG
            };
            let rec_btn = ui.add(
                egui::Button::new(RichText::new(rec_label).size(10.5).strong())
                    .fill(rec_fill)
                    .min_size(Vec2::new(66.0, ctrl_h)),
            );
            self.note_content(&rec_btn);
            if rec_btn.clicked() {
                self.peripherals.tartarus_recording = !self.peripherals.tartarus_recording;
                self.peripherals.tartarus_input_feedback.clear();
                if self.peripherals.tartarus_recording {
                    ui.ctx().memory_mut(|m| {
                        m.surrender_focus(egui::Id::new("tartarus-binding-input"));
                    });
                }
            }

            let save_enabled = self.peripherals.tartarus_input_feedback.is_empty();
            let save_btn = ui.add_enabled(
                save_enabled,
                egui::Button::new(RichText::new("Save").size(10.5).strong())
                    .fill(TARTARUS_APPLY_BG)
                    .min_size(Vec2::new(56.0, ctrl_h)),
            );
            self.note_content(&save_btn);
            if save_btn.clicked() {
                commit = true;
            }
        });

        if commit {
            self.peripherals.tartarus_recording = false;
            let draft = self.peripherals.tartarus_draft.trim().to_string();
            if draft.is_empty() {
                self.peripherals.apply_tartarus_override(&sel, None);
            } else {
                self.peripherals.apply_tartarus_override(&sel, Some(&draft));
            }
        }

        ui.add_space(if compact { 4.0 } else { 6.0 });

        // Quick-assign preset buttons (2 compact wrapped rows).
        let q_h = if compact { 19.0 } else { 22.0 };
        for row in [QUICK_ROW_1, QUICK_ROW_2] {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
                for &(lbl, val) in row {
                    let enabled = val != "__RESET__" || is_remapped;
                    let btn = ui.add_enabled(
                        enabled,
                        egui::Button::new(RichText::new(lbl).size(9.5))
                            .min_size(Vec2::new(0.0, q_h)),
                    );
                    self.note_content(&btn);
                    if btn.clicked() {
                        self.peripherals.tartarus_recording = false;
                        let arg = if val == "__RESET__" { None } else { Some(val) };
                        self.peripherals.apply_tartarus_override(&sel, arg);
                    }
                }
            });
            ui.add_space(2.0);
        }
    }

    fn tartarus_footer_bar(&mut self, ui: &mut Ui, snap: &MonitorSnapshot, compact: bool) {
        let group = open_group(ui, "tartarus-actions", "Actions", false);
        let frame = egui::Frame::new()
            .fill(FIELD_BG)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(6.0)
            .inner_margin(egui::Margin::symmetric(10, if compact { 4 } else { 6 }));
        let resp = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let summary = if let Some(active_ctl) = &self.peripherals.scan_active_control {
                let verb = if active_ctl.starts_with("Wheel") && active_ctl != "Wheel click" {
                    "Roll"
                } else {
                    "Press"
                };
                let display =
                    control_by_name(active_ctl).map_or(active_ctl.as_str(), |c| c.display_name);
                format!("{verb} {display}")
            } else if self.peripherals.tartarus_recording {
                "Press Key or Combo (Esc Cancels)".to_string()
            } else if let Some(notice) = self.peripherals.active_tartarus_notice() {
                notice.to_string()
            } else {
                let scanned = self.peripherals.scan.len();
                let custom = self.peripherals.tartarus_custom_count();
                format!("{scanned} Scanned · {custom} Custom")
            };

            let wide = ui.available_width() >= 680.0;
            if wide {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&summary).size(11.0).color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        self.tartarus_footer_buttons(ui, snap, true);
                    });
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    ui.label(RichText::new(&summary).size(11.0).color(TEXT));
                    self.tartarus_footer_buttons(ui, snap, false);
                });
            }
        });
        close_group(ui, group, resp.response.rect);
    }

    fn tartarus_footer_buttons(&mut self, ui: &mut Ui, snap: &MonitorSnapshot, rtl: bool) {
        let scanning = self.peripherals.scan_active_control.is_some();
        let has_custom = self.peripherals.tartarus_custom_count() > 0;
        let niri_exe = resolve_niri_xmb_bin(&self.niri_xmb);
        let legacy_active = snap.tartarus_remap.active
            && snap.tartarus_remap.owner.as_deref() == Some("tartarus-map");
        let action_err = self.peripherals.tartarus_action_feedback.clone();

        let draw_remap = |app: &mut Self, ui: &mut Ui| {
            if legacy_active {
                let stop_btn = ui.add(
                    egui::Button::new(RichText::new("Stop Remap").strong())
                        .fill(TARTARUS_DANGER_BG),
                );
                app.note_content(&stop_btn);
                if stop_btn.clicked() {
                    app.peripherals.stop_tartarus_remap_any();
                }
                let takeover_btn = ui.add(
                    egui::Button::new(RichText::new("Switch to Niri XMB").strong())
                        .fill(TARTARUS_APPLY_BG),
                );
                app.note_content(&takeover_btn);
                if let Some((TartarusActionTarget::Remap, msg)) = &action_err {
                    crate::widgets::warn_hover(ui, takeover_btn.rect, msg);
                }
                if takeover_btn.clicked() {
                    app.peripherals.toggle_tartarus_remap(&niri_exe);
                }
            } else {
                let (remap_lbl, remap_fill) = if snap.tartarus_remap.active {
                    ("Stop Remap", TARTARUS_DANGER_BG)
                } else {
                    ("Apply Remap", TARTARUS_APPLY_BG)
                };
                let mut remap_btn = ui.add_enabled(
                    snap.tartarus_remap.active || snap.tartarus_connected,
                    egui::Button::new(RichText::new(remap_lbl).strong()).fill(remap_fill),
                );
                if !snap.tartarus_connected && !snap.tartarus_remap.active {
                    remap_btn = remap_btn.on_disabled_hover_text("Connect Razer Tartarus Pro");
                }
                app.note_content(&remap_btn);
                if let Some((TartarusActionTarget::Remap, msg)) = &action_err {
                    crate::widgets::warn_hover(ui, remap_btn.rect, msg);
                }
                if remap_btn.clicked() {
                    app.peripherals.toggle_tartarus_remap(&niri_exe);
                }
            }
        };

        let draw_export = |app: &mut Self, ui: &mut Ui| {
            let export_btn = ui.button("Export PNG");
            app.note_content(&export_btn);
            if let Some((TartarusActionTarget::Export, msg)) = &action_err {
                crate::widgets::warn_hover(ui, export_btn.rect, msg);
            }
            if export_btn.clicked() {
                app.peripherals.export_tartarus_png();
            }
        };

        let draw_reset = |app: &mut Self, ui: &mut Ui| {
            let reset_all_btn = ui.add_enabled(has_custom, egui::Button::new("Reset All"));
            app.note_content(&reset_all_btn);
            if reset_all_btn.clicked() {
                app.peripherals.reset_all_tartarus();
            }
        };

        let draw_scan = |app: &mut Self, ui: &mut Ui| {
            let scan_lbl = if scanning { "Stop Scan" } else { "Scan Pad" };
            let scan_fill = if scanning {
                TARTARUS_DANGER_BG
            } else {
                WIDGET_INACTIVE_BG
            };
            let mut scan_btn = ui.add_enabled(
                scanning || snap.tartarus_connected,
                egui::Button::new(scan_lbl).fill(scan_fill),
            );
            if !scanning && !snap.tartarus_connected {
                scan_btn = scan_btn.on_disabled_hover_text("Connect Razer Tartarus Pro");
            }
            app.note_content(&scan_btn);
            if let Some((TartarusActionTarget::Scan, msg)) = &action_err {
                crate::widgets::warn_hover(ui, scan_btn.rect, msg);
            }
            if scan_btn.clicked() {
                app.peripherals.start_or_stop_scan();
            }
        };

        let draw_skip = |app: &mut Self, ui: &mut Ui| {
            if scanning {
                let skip_btn = ui.button("Skip");
                app.note_content(&skip_btn);
                if skip_btn.clicked() {
                    app.peripherals.skip_scan_control();
                }
            }
        };

        if rtl {
            draw_remap(self, ui);
            draw_export(self, ui);
            draw_reset(self, ui);
            draw_scan(self, ui);
            draw_skip(self, ui);
        } else {
            draw_skip(self, ui);
            draw_scan(self, ui);
            draw_reset(self, ui);
            draw_export(self, ui);
            draw_remap(self, ui);
        }
    }
}

pub(super) fn paint_status_pill(
    ui: &mut Ui,
    text: &str,
    bg: egui::Color32,
    fg: egui::Color32,
    border: egui::Color32,
) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(10.0), fg);
    let size = Vec2::new(galley.size().x + 14.0, 20.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 10.0, bg);
    painter.rect_stroke(rect, 10.0, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    painter.galley(
        Pos2::new(rect.left() + 7.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
}
