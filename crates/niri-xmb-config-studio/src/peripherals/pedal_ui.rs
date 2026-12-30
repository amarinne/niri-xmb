//! Separate Logitech B100 (046d:c077) 3-switch foot pedal mapper under
//! `Controller › Buttons` for mic control and custom bindings.

use super::key_record::egui_key_to_binding;
use super::tartarus_ui::paint_status_pill;
use super::{MonitorSnapshot, resolve_niri_xmb_bin};
use crate::StudioApp;
use crate::focus::{close_group, open_group};
use crate::style::{
    ACCENT, BORDER, CARD, FIELD_BG, OK, TARTARUS_ACTIVE_BG, TARTARUS_AMBER, TARTARUS_AMBER_BG,
    TARTARUS_AMBER_BORDER, TARTARUS_APPLY_BG, TARTARUS_DANGER_BG, TARTARUS_MINT,
    TARTARUS_MINT_BORDER, TARTARUS_OFF, TARTARUS_OFF_BG, TARTARUS_OFF_BORDER, TEXT, TEXT_BRIGHT,
    TEXT_DIM, TEXT_MUTED, WIDGET_ACTIVE_BG, WIDGET_INACTIVE_BG, with_alpha,
};
use eframe::egui::{
    self, Align, Align2, CornerRadius, Event, FontId, Key, Layout, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};
use niri_xmb::peripherals::model::{
    PEDAL_SWITCHES, PedalConfig, format_readable_studio, pedal_switch_by_id,
};

const MIC_PRESETS: &[(&str, &str)] = &[
    ("Mic Push-to-Talk", "MIC PTT"),
    ("Mic Mute Toggle", "MIC MUTE"),
    ("Mic Push-to-Mute", "MIC PTM"),
];

const KEY_PRESETS: &[(&str, &str)] = &[
    ("F13", "F13"),
    ("F14", "F14"),
    ("F15", "F15"),
    ("Play", "PLAYPAUSE"),
    ("Mute", "MUTE"),
];

impl StudioApp {
    pub(crate) fn foot_pedal_buttons_page(&mut self, ui: &mut Ui) {
        self.peripherals.ensure_loaded(ui.ctx());
        self.handle_pedal_recording_keys(ui.ctx());

        let snap = self.peripherals.snapshot();

        // Single top toolbar row: device title + status pills on left, device switcher on right.
        self.buttons_device_strip(ui, |ui| {
            ui.label(
                RichText::new("Logitech B100 Foot Pedal")
                    .size(14.0)
                    .strong()
                    .color(TEXT),
            );
            let (conn_lbl, conn_col) = if snap.pedal_connected {
                ("Connected", OK)
            } else {
                ("Offline", TEXT_MUTED)
            };
            paint_status_pill(ui, conn_lbl, FIELD_BG, conn_col, BORDER);

            let (remap_lbl, remap_bg, remap_fg, remap_bd) = if snap.pedal_remap.active {
                ("Remap Active", TARTARUS_ACTIVE_BG, OK, OK)
            } else {
                ("Remap Off", FIELD_BG, TEXT_MUTED, BORDER)
            };
            paint_status_pill(ui, remap_lbl, remap_bg, remap_fg, remap_bd);
        });

        ui.add_space(10.0);

        // Visual 3-pedal strip diagram (original vector illustration).
        let strip_group = open_group(ui, "pedal-strip", "Foot Pedals", false);
        let strip_resp = ui.vertical(|ui| {
            self.pedal_visual_strip(ui);
        });
        close_group(ui, strip_group, strip_resp.response.rect);

        ui.add_space(10.0);

        // Inspector card for the selected foot pedal switch.
        let insp_group = open_group(ui, "pedal-inspector", "Selected Pedal", false);
        let insp_frame = egui::Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(12));
        let insp_resp = insp_frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.pedal_inspector_body(ui);
        });
        close_group(ui, insp_group, insp_resp.response.rect);

        ui.add_space(10.0);
        self.pedal_footer_bar(ui, &snap);
    }

    fn handle_pedal_recording_keys(&mut self, ctx: &egui::Context) {
        if !self.peripherals.pedal_recording {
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
            self.peripherals.pedal_recording = false;
            match result {
                None => self.peripherals.post_pedal_notice("Record Cancelled"),
                Some(binding) => {
                    let target = self.peripherals.selected_pedal.clone();
                    self.peripherals.apply_pedal_binding(&target, &binding);
                }
            }
        }
    }

    fn pedal_visual_strip(&mut self, ui: &mut Ui) {
        let avail_w = ui.available_width();
        let gap = 12.0;
        let card_w = ((avail_w - gap * 2.0 - 1.0) / 3.0).max(160.0);
        let card_h = 176.0;

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
            for sw in &PEDAL_SWITCHES {
                let eff = self.peripherals.pedal.effective(sw.id);
                let is_sel = self.peripherals.selected_pedal == sw.id;
                let is_off = eff == "NONE";
                let is_mic = eff.starts_with("MIC ");

                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
                self.note_content(&resp);

                let fill = if is_sel {
                    WIDGET_ACTIVE_BG
                } else if resp.hovered() {
                    WIDGET_INACTIVE_BG
                } else {
                    FIELD_BG
                };
                let stroke = if is_sel {
                    Stroke::new(2.0_f32, ACCENT)
                } else if resp.hovered() {
                    Stroke::new(1.5_f32, TEXT_BRIGHT)
                } else {
                    Stroke::new(1.0_f32, BORDER)
                };

                let painter = ui.painter();
                painter.rect_filled(rect, 10.0, fill);
                painter.rect_stroke(rect, 10.0, stroke, StrokeKind::Inside);

                // Foot-pedal treadle silhouette inside the card.
                let treadle = Rect::from_min_max(
                    Pos2::new(rect.left() + 20.0, rect.top() + 34.0),
                    Pos2::new(rect.right() - 20.0, rect.bottom() - 20.0),
                );
                let (t_bg, t_bd, t_fg) = if is_off {
                    (TARTARUS_OFF_BG, TARTARUS_OFF_BORDER, TARTARUS_OFF)
                } else if is_mic {
                    (TARTARUS_AMBER_BG, TARTARUS_AMBER_BORDER, TARTARUS_AMBER)
                } else {
                    (TARTARUS_ACTIVE_BG, TARTARUS_MINT_BORDER, TARTARUS_MINT)
                };
                painter.rect_filled(treadle, CornerRadius::same(10), t_bg);
                painter.rect_stroke(
                    treadle,
                    CornerRadius::same(10),
                    Stroke::new(1.5_f32, t_bd),
                    StrokeKind::Inside,
                );
                // Grip ribs on the upper half of the foot treadle.
                for step in 1..=3 {
                    let y = treadle.top() + treadle.height() * (step as f32 * 0.19);
                    painter.line_segment(
                        [
                            Pos2::new(treadle.left() + 18.0, y),
                            Pos2::new(treadle.right() - 18.0, y),
                        ],
                        Stroke::new(2.0_f32, with_alpha(t_bd, 110)),
                    );
                }

                // Header label + B100 switch channel (LMB / RMB / MMB).
                painter.text(
                    Pos2::new(rect.left() + 12.0, rect.top() + 16.0),
                    Align2::LEFT_CENTER,
                    sw.label,
                    FontId::proportional(12.5),
                    if is_sel { ACCENT } else { TEXT },
                );
                painter.text(
                    Pos2::new(rect.right() - 12.0, rect.top() + 16.0),
                    Align2::RIGHT_CENTER,
                    sw.switch_hint,
                    FontId::proportional(10.0),
                    TEXT_DIM,
                );

                // Show each pedal's readable assignment once on the treadle face.
                painter.text(
                    Pos2::new(treadle.center().x, treadle.bottom() - 24.0),
                    Align2::CENTER_CENTER,
                    format_readable_studio(&eff),
                    FontId::proportional(13.5),
                    t_fg,
                );

                if resp.clicked() {
                    self.peripherals.select_pedal(sw.id);
                }
            }
        });
    }

    fn pedal_inspector_body(&mut self, ui: &mut Ui) {
        let sel_id = self.peripherals.selected_pedal.clone();
        let spec = pedal_switch_by_id(&sel_id).unwrap_or(&PEDAL_SWITCHES[0]);
        let eff = self.peripherals.pedal.effective(spec.id);
        let is_off = eff == "NONE";
        let state_lbl = if is_off { "Off" } else { "Assigned" };
        let state_col = if is_off {
            TARTARUS_OFF
        } else if eff.starts_with("MIC ") {
            TARTARUS_AMBER
        } else {
            TARTARUS_MINT
        };

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{} · {}", spec.label, spec.switch_hint))
                    .size(14.0)
                    .strong()
                    .color(TEXT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                paint_status_pill(ui, state_lbl, FIELD_BG, state_col, state_col);
            });
        });

        ui.add_space(6.0);

        // Primary mic presets + Disable / Reset with consistent typography.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for &(lbl, val) in MIC_PRESETS {
                let active = eff == val;
                let fill = if active {
                    TARTARUS_AMBER_BG
                } else {
                    WIDGET_INACTIVE_BG
                };
                let btn = ui.add(
                    egui::Button::new(RichText::new(lbl).size(10.5).strong())
                        .fill(fill)
                        .min_size(Vec2::new(0.0, 24.0)),
                );
                self.note_content(&btn);
                if btn.clicked() {
                    self.peripherals.pedal_recording = false;
                    self.peripherals.apply_pedal_binding(spec.id, val);
                }
            }
            let disable_btn = ui.add(
                egui::Button::new(RichText::new("Disable").size(10.5))
                    .min_size(Vec2::new(0.0, 24.0)),
            );
            self.note_content(&disable_btn);
            if disable_btn.clicked() {
                self.peripherals.pedal_recording = false;
                self.peripherals.apply_pedal_binding(spec.id, "NONE");
            }
            let reset_btn = ui.add(
                egui::Button::new(RichText::new("Reset").size(10.5)).min_size(Vec2::new(0.0, 24.0)),
            );
            self.note_content(&reset_btn);
            if reset_btn.clicked() {
                self.peripherals.pedal_recording = false;
                self.peripherals
                    .apply_pedal_binding(spec.id, spec.default_binding);
            }
        });

        ui.add_space(6.0);

        // Custom key/combo entry + Record + Save (validation error anchored strictly to input).
        let mut commit = false;
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 150.0).clamp(120.0, 320.0);
            let edit = ui.add_sized(
                Vec2::new(input_w, 24.0),
                egui::TextEdit::singleline(&mut self.peripherals.pedal_draft)
                    .id(egui::Id::new("pedal-binding-input")),
            );
            self.note_content(&edit);
            if edit.gained_focus() && self.peripherals.pedal_recording {
                self.peripherals.pedal_recording = false;
            }
            if edit.changed() {
                self.peripherals.pedal_input_feedback.clear();
            }
            if !self.peripherals.pedal_input_feedback.is_empty() {
                crate::widgets::warn_hover(ui, edit.rect, &self.peripherals.pedal_input_feedback);
            }
            if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                commit = true;
            }

            let rec_lbl = if self.peripherals.pedal_recording {
                "Listening"
            } else {
                "Record"
            };
            let rec_fill = if self.peripherals.pedal_recording {
                TARTARUS_AMBER_BG
            } else {
                WIDGET_INACTIVE_BG
            };
            let rec_btn = ui.add(
                egui::Button::new(RichText::new(rec_lbl).size(10.5).strong())
                    .fill(rec_fill)
                    .min_size(Vec2::new(66.0, 24.0)),
            );
            self.note_content(&rec_btn);
            if rec_btn.clicked() {
                self.peripherals.pedal_recording = !self.peripherals.pedal_recording;
                self.peripherals.pedal_input_feedback.clear();
                if self.peripherals.pedal_recording {
                    ui.ctx().memory_mut(|m| {
                        m.surrender_focus(egui::Id::new("pedal-binding-input"));
                    });
                    self.peripherals
                        .post_pedal_notice("Press Key or Combo (Esc Cancels)");
                }
            }

            let save_btn = ui.add(
                egui::Button::new(RichText::new("Save").size(10.5).strong())
                    .fill(TARTARUS_APPLY_BG)
                    .min_size(Vec2::new(56.0, 24.0)),
            );
            self.note_content(&save_btn);
            if save_btn.clicked() {
                commit = true;
            }
        });

        if commit {
            self.peripherals.pedal_recording = false;
            let draft = self.peripherals.pedal_draft.trim().to_string();
            let val = if draft.is_empty() { "NONE" } else { &draft };
            self.peripherals.apply_pedal_binding(spec.id, val);
        }

        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for &(lbl, val) in KEY_PRESETS {
                let btn = ui.add(
                    egui::Button::new(RichText::new(lbl).size(10.0)).min_size(Vec2::new(0.0, 22.0)),
                );
                self.note_content(&btn);
                if btn.clicked() {
                    self.peripherals.pedal_recording = false;
                    self.peripherals.apply_pedal_binding(spec.id, val);
                }
            }
        });
    }

    fn pedal_footer_bar(&mut self, ui: &mut Ui, snap: &MonitorSnapshot) {
        let group = open_group(ui, "pedal-actions", "Foot Pedal Actions", false);
        let frame = egui::Frame::new()
            .fill(FIELD_BG)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(6.0)
            .inner_margin(egui::Margin::symmetric(10, 6));
        let resp = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let assigned = self.peripherals.pedal.active_count();
            let summary = if let Some(notice) = self.peripherals.active_pedal_notice() {
                notice.to_string()
            } else if assigned == 0 {
                "No Pedals Assigned".to_string()
            } else if assigned == 1 {
                "1 Pedal Assigned".to_string()
            } else {
                format!("{assigned} Pedals Assigned")
            };

            let wide = ui.available_width() >= 560.0;
            if wide {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&summary).size(11.0).color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        self.pedal_footer_buttons(ui, snap, true);
                    });
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    ui.label(RichText::new(&summary).size(11.0).color(TEXT));
                    self.pedal_footer_buttons(ui, snap, false);
                });
            }
        });
        close_group(ui, group, resp.response.rect);
    }

    fn pedal_footer_buttons(&mut self, ui: &mut Ui, snap: &MonitorSnapshot, rtl: bool) {
        let niri_exe = resolve_niri_xmb_bin(&self.niri_xmb);
        let can_reset = self.peripherals.pedal != PedalConfig::default();
        let draw_toggle = |app: &mut Self, ui: &mut Ui| {
            let (btn_lbl, btn_fill) = if snap.pedal_remap.active {
                ("Stop Remap", TARTARUS_DANGER_BG)
            } else {
                ("Apply Remap", TARTARUS_APPLY_BG)
            };
            let mut toggle_btn = ui.add_enabled(
                snap.pedal_remap.active || snap.pedal_connected,
                egui::Button::new(RichText::new(btn_lbl).strong()).fill(btn_fill),
            );
            if !snap.pedal_connected && !snap.pedal_remap.active {
                toggle_btn = toggle_btn.on_disabled_hover_text("Connect Logitech B100");
            }
            app.note_content(&toggle_btn);
            if !app.peripherals.pedal_action_feedback.is_empty() {
                crate::widgets::warn_hover(
                    ui,
                    toggle_btn.rect,
                    &app.peripherals.pedal_action_feedback,
                );
            }
            if toggle_btn.clicked() {
                app.peripherals.toggle_pedal_remap(&niri_exe);
            }
        };
        let draw_reset = |app: &mut Self, ui: &mut Ui| {
            let reset_all = ui.add_enabled(can_reset, egui::Button::new("Reset All"));
            app.note_content(&reset_all);
            if reset_all.clicked() {
                app.peripherals.reset_all_pedals();
            }
        };
        if rtl {
            draw_toggle(self, ui);
            draw_reset(self, ui);
        } else {
            draw_reset(self, ui);
            draw_toggle(self, ui);
        }
    }
}
