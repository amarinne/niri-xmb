//! Stick and trigger response cards. Stored samples are painted and edited
//! through shared numeric rows; legacy curve bytes live under Advanced.

use crate::flydigi::fields::{advanced, byte_row, curve_preview, raw_note};
use crate::flydigi::{ContentStops, Page, SECTION_STICKS, SECTION_TRIGGERS, t};
use crate::widgets::{responsive_group_columns_min, section_card_keyed};
use crate::{TEXT, TEXT_DIM};
use eframe::egui;
use egui::RichText;
use niri_xmb::flydigi::config::{Curve, MotionCurve, TriggerMotorSet};

impl Page {
    pub(super) fn sticks_card(&mut self, ui: &mut egui::Ui) {
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let stops = &mut self.content_stops;
        section_card_keyed(
            ui,
            SECTION_STICKS,
            t("ui.flydigi.section.sticks", "Stick response"),
            |ui| {
                responsive_group_columns_min(&mut (), ui, 2, 2, 320.0, |_, ui, side| {
                    let (label, stick) = if side == 0 {
                        (
                            t("ui.flydigi.left_stick", "Left stick"),
                            &mut config.sticks.left,
                        )
                    } else {
                        (
                            t("ui.flydigi.right_stick", "Right stick"),
                            &mut config.sticks.right,
                        )
                    };
                    ui.label(RichText::new(label).size(11.5).strong().color(TEXT));
                    curve_preview(ui, &stick.points);
                    ui.add_space(2.0);
                    for (index, point) in stick.points.iter_mut().enumerate() {
                        byte_row(
                            stops,
                            ui,
                            &format!("{} {}", t("ui.flydigi.point", "Point"), index + 1),
                            point,
                        );
                    }
                    ui.add_space(4.0);
                    advanced(ui, &format!("flydigi.stick-advanced-{side}"), |ui| {
                        raw_note(ui);
                        legacy_curve_rows(stops, ui, &mut stick.curve);
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.round_type", "Round type"),
                            &mut stick.round_type,
                        );
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.edge", "Stick edge"),
                            &mut stick.edge,
                        );
                    });
                    ui.add_space(6.0);
                });
            },
        );
    }

    pub(super) fn triggers_card(&mut self, ui: &mut egui::Ui) {
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let stops = &mut self.content_stops;
        section_card_keyed(
            ui,
            SECTION_TRIGGERS,
            t("ui.flydigi.section.triggers", "Trigger response"),
            |ui| {
                responsive_group_columns_min(&mut (), ui, 2, 2, 340.0, |_, ui, side| {
                    let (label, trigger) = if side == 0 {
                        (t("ui.flydigi.left", "Left"), &mut config.triggers.left)
                    } else {
                        (t("ui.flydigi.right", "Right"), &mut config.triggers.right)
                    };
                    ui.label(RichText::new(label).size(11.5).strong().color(TEXT));
                    curve_preview(ui, &trigger.curve.points);
                    ui.add_space(2.0);
                    for (index, point) in trigger.curve.points.iter_mut().enumerate() {
                        byte_row(
                            stops,
                            ui,
                            &format!("{} {}", t("ui.flydigi.point", "Point"), index + 1),
                            point,
                        );
                    }
                    ui.add_space(4.0);
                    advanced(ui, &format!("flydigi.trigger-advanced-{side}"), |ui| {
                        raw_note(ui);
                        ui.label(
                            RichText::new(t("ui.flydigi.response_raw", "Response bytes"))
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                        legacy_curve_rows(stops, ui, &mut trigger.curve.curve);
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(t("ui.flydigi.auto_trigger", "Auto trigger"))
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                        let auto = &mut trigger.auto_trigger;
                        byte_row(stops, ui, t("ui.flydigi.auto_mode", "Mode"), &mut auto.mode);
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.auto_vibration", "Vibration type"),
                            &mut auto.vibration_type,
                        );
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.auto_filter", "Minimum filter"),
                            &mut auto.min_filter,
                        );
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.motor_scale", "Scale"),
                            &mut auto.scale,
                        );
                        byte_row(
                            stops,
                            ui,
                            t("ui.flydigi.auto_border", "Mixed border"),
                            &mut auto.mixed_border,
                        );
                        ui.add_space(4.0);
                        trigger_motor_rows(
                            stops,
                            ui,
                            t("ui.flydigi.motor_line", "Line motor"),
                            &mut trigger.motor.line,
                        );
                        trigger_motor_rows(
                            stops,
                            ui,
                            t("ui.flydigi.motor_micro", "Micro motor"),
                            &mut trigger.motor.micro,
                        );
                    });
                    ui.add_space(6.0);
                });
            },
        );
    }
}

fn legacy_curve_rows(stops: &mut ContentStops, ui: &mut egui::Ui, curve: &mut Curve) {
    byte_row(
        stops,
        ui,
        t("ui.flydigi.curve_type", "Curve type"),
        &mut curve.type_,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.curve_zero", "Zero"),
        &mut curve.zero,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.curve_p0x", "Point 0 X"),
        &mut curve.p0x,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.curve_p0y", "Point 0 Y"),
        &mut curve.p0y,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.curve_p1x", "Point 1 X"),
        &mut curve.p1x,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.curve_p1y", "Point 1 Y"),
        &mut curve.p1y,
    );
    byte_row(stops, ui, t("ui.flydigi.curve_end", "End"), &mut curve.end);
}

fn trigger_motor_rows(
    stops: &mut ContentStops,
    ui: &mut egui::Ui,
    label: &str,
    motor: &mut TriggerMotorSet,
) {
    ui.label(RichText::new(label).size(10.5).color(TEXT_DIM));
    byte_row(
        stops,
        ui,
        t("ui.flydigi.motor_type", "Motor type"),
        &mut motor.type_,
    );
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
}

/// Motion curve uses the same six stored bytes; kept here so the tuning card
/// does not duplicate the labels.
pub(super) fn motion_curve_rows(
    stops: &mut ContentStops,
    ui: &mut egui::Ui,
    curve: &mut MotionCurve,
) {
    byte_row(
        stops,
        ui,
        t("ui.flydigi.curve_zero", "Zero"),
        &mut curve.zero,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.curve_p0x", "Point 0 X"),
        &mut curve.p0x,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.curve_p0y", "Point 0 Y"),
        &mut curve.p0y,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.curve_p1x", "Point 1 X"),
        &mut curve.p1x,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.curve_p1y", "Point 1 Y"),
        &mut curve.p1y,
    );
    byte_row(stops, ui, t("ui.flydigi.curve_end", "End"), &mut curve.end);
}
