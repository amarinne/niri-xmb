//! Motion (gyro) and vibration cards.

use crate::flydigi::curves::motion_curve_rows;
use crate::flydigi::fields::{advanced, byte_row, key_combo_row, raw_note, switch_row};
use crate::flydigi::{ContentStops, Page, SECTION_MOTION, SECTION_VIBRATION, t};
use crate::widgets::{responsive_group_columns_min, section_card_keyed};
use crate::{TEXT, TEXT_DIM};
use eframe::egui;
use egui::RichText;
use niri_xmb::flydigi::config::TriggerMotorSet;

impl Page {
    pub(super) fn motion_card(&mut self, ui: &mut egui::Ui) {
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let stops = &mut self.content_stops;
        section_card_keyed(
            ui,
            SECTION_MOTION,
            t("ui.flydigi.section.motion", "Motion (gyro)"),
            |ui| {
                responsive_group_columns_min(&mut (), ui, 2, 2, 300.0, |_, ui, group| {
                    let motion = &mut config.motion;
                    if group == 0 {
                        ui.label(
                            RichText::new(t("ui.flydigi.sensitivity", "Sensitivity"))
                                .size(11.0)
                                .strong()
                                .color(TEXT),
                        );
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.sensitivity_x", "Horizontal"),
                            &mut motion.sensitivity,
                        );
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.sensitivity_y", "Vertical"),
                            &mut motion.sensitivity_y,
                        );
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.motion_zero", "Zero"),
                            &mut motion.zero,
                        );
                    } else {
                        ui.label(
                            RichText::new(t("ui.flydigi.motion_buttons", "Activation"))
                                .size(11.0)
                                .strong()
                                .color(TEXT),
                        );
                        key_combo_row(
                            stops,
                            ui,
                            "motion-open",
                            t("ui.flydigi.open_key", "Open key"),
                            &mut motion.open_key_id,
                        );
                        key_combo_row(
                            stops,
                            ui,
                            "motion-ext",
                            t("ui.flydigi.ext_key", "Extra key"),
                            &mut motion.ext_key_id,
                        );
                    }
                });
                ui.add_space(4.0);
                advanced(ui, "flydigi.motion-advanced", |ui| {
                    raw_note(ui);
                    let motion = &mut config.motion;
                    byte_row(
                        stops,
                        ui,
                        t("ui.flydigi.map_type", "Map type"),
                        &mut motion.map_type,
                    );
                    byte_row(
                        stops,
                        ui,
                        t("ui.flydigi.open_method", "Open method"),
                        &mut motion.open_method,
                    );
                    byte_row(
                        stops,
                        ui,
                        t("ui.flydigi.motion_mode", "Mode"),
                        &mut motion.mode,
                    );
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(t("ui.flydigi.motion_curve", "Response curve"))
                            .size(10.5)
                            .color(TEXT_DIM),
                    );
                    motion_curve_rows(stops, ui, &mut motion.curve);
                });
            },
        );
    }

    pub(super) fn vibration_card(&mut self, ui: &mut egui::Ui) {
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let stops = &mut self.content_stops;
        section_card_keyed(
            ui,
            SECTION_VIBRATION,
            t("ui.flydigi.section.vibration", "Vibration"),
            |ui| {
                let body_enabled = &mut config.vibration.main_switch;
                switch_row(
                    stops,
                    ui,
                    t("ui.flydigi.motors_enabled", "Body motors enabled"),
                    body_enabled,
                );
                let enabled = *body_enabled;
                ui.add_enabled_ui(enabled, |ui| {
                    responsive_group_columns_min(&mut (), ui, 2, 2, 280.0, |_, ui, side| {
                        let (label, motor) = if side == 0 {
                            (
                                t("ui.flydigi.left_motor", "Left motor"),
                                &mut config.vibration.left,
                            )
                        } else {
                            (
                                t("ui.flydigi.right_motor", "Right motor"),
                                &mut config.vibration.right,
                            )
                        };
                        ui.label(RichText::new(label).size(11.0).color(TEXT));
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.motor_min", "Minimum"),
                            &mut motor.min,
                        );
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.motor_max", "Maximum"),
                            &mut motor.max,
                        );
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.motor_scale", "Scale"),
                            &mut motor.scale,
                        );
                        advanced(ui, &format!("flydigi.vibration-advanced-{side}"), |ui| {
                            byte_row(
                                stops,
                                ui,
                                t("ui.flydigi.motor_type", "Motor type"),
                                &mut motor.type_,
                            );
                        });
                    });
                });
                ui.add_space(6.0);
                let trigger_enabled = &mut config.trigger_motors.main_switch;
                switch_row(
                    stops,
                    ui,
                    t(
                        "ui.flydigi.trigger_motors_enabled",
                        "Trigger motors enabled",
                    ),
                    trigger_enabled,
                );
                let enabled = *trigger_enabled;
                ui.add_enabled_ui(enabled, |ui| {
                    responsive_group_columns_min(&mut (), ui, 2, 2, 320.0, |_, ui, side| {
                        let (label, motor) = if side == 0 {
                            (
                                t("ui.flydigi.left_trigger_motor", "Left trigger motors"),
                                &mut config.trigger_motors.left,
                            )
                        } else {
                            (
                                t("ui.flydigi.right_trigger_motor", "Right trigger motors"),
                                &mut config.trigger_motors.right,
                            )
                        };
                        ui.label(RichText::new(label).size(11.0).color(TEXT));
                        trigger_motor(
                            stops,
                            ui,
                            &mut motor.line,
                            t("ui.flydigi.motor_line_short", "Line"),
                            side,
                        );
                        trigger_motor(
                            stops,
                            ui,
                            &mut motor.micro,
                            t("ui.flydigi.motor_micro_short", "Micro"),
                            side + 2,
                        );
                    });
                });
            },
        );
    }
}

fn trigger_motor(
    stops: &mut ContentStops,
    ui: &mut egui::Ui,
    motor: &mut TriggerMotorSet,
    label: &str,
    id: usize,
) {
    ui.add_space(2.0);
    ui.label(RichText::new(label).size(10.0).color(TEXT_DIM));
    byte_row(
        stops,
        ui,
        t("ui.flydigi.motor_min", "Minimum"),
        &mut motor.min,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.motor_max", "Maximum"),
        &mut motor.max,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.motor_filter", "Filter"),
        &mut motor.filter,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.motor_vibr", "Vibration limit"),
        &mut motor.vibr_limit,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.motor_scale", "Scale"),
        &mut motor.scale,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.motor_time", "Time limit"),
        &mut motor.time_limit,
    );
    advanced(ui, &format!("flydigi.trigger-motor-advanced-{id}"), |ui| {
        byte_row(
            stops,
            ui,
            t("ui.flydigi.motor_type", "Motor type"),
            &mut motor.type_,
        );
    });
}
