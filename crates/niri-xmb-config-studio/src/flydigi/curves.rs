//! Stick and trigger response cards. Each curve is a Group: the painted
//! samples, a sample picker, and the picked sample's output; legacy curve
//! bytes live under Advanced.

use crate::flydigi::fields::note_stop;
use crate::flydigi::fields::{advanced, byte_row, curve_preview, raw_note};
use crate::flydigi::{ContentStops, Page, SECTION_STICKS, SECTION_TRIGGERS, t};
use crate::sections::list;
use crate::widgets::{
    combo_arrow_step, field_row_path, input_width, responsive_group_columns_min, section_card_keyed,
};
use crate::{TEXT, TEXT_DIM};
use eframe::egui;
use egui::{ComboBox, RichText};
use niri_xmb::flydigi::config::{Curve, MotionCurve, TriggerMotorSet};

impl Page {
    pub(super) fn sticks_card(&mut self, ui: &mut egui::Ui) {
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let stops = &mut self.content_stops;
        let points = &mut self.curve_point;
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
                    curve_points(
                        stops,
                        ui,
                        &format!("flydigi.stick-curve-{side}"),
                        label,
                        &mut points[side],
                        &mut stick.points,
                    );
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
        let points = &mut self.curve_point;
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
                    curve_points(
                        stops,
                        ui,
                        &format!("flydigi.trigger-curve-{side}"),
                        label,
                        &mut points[2 + side],
                        &mut trigger.curve.points,
                    );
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

/// One response curve as a Group: the graph with the selected sample
/// ringed, the sample picker with its fixed pull, and the sample's output.
/// The controller stores a fixed number of samples, so samples are not added
/// or deleted.
fn curve_points(
    stops: &mut ContentStops,
    ui: &mut egui::Ui,
    key: &str,
    title: &str,
    selected: &mut usize,
    points: &mut [u8],
) {
    let last = points.len().saturating_sub(1);
    *selected = (*selected).min(last);
    list::row_group(ui, key, title, |ui| {
        curve_preview(ui, points, *selected);
        ui.add_space(2.0);
        let pull = |index: usize| {
            if last == 0 {
                0
            } else {
                (index * 100 + last / 2) / last
            }
        };
        let sample = |index: usize| {
            format!(
                "{} {} · {} {}%",
                t("ui.flydigi.point", "Point"),
                index + 1,
                t("ui.flydigi.pull", "pull"),
                pull(index)
            )
        };
        field_row_path(ui, None, t("ui.flydigi.sample", "Sample"), |ui| {
            let salt = format!("{key}-sample");
            let step = combo_arrow_step(ui, &salt);
            if step != 0 && !points.is_empty() {
                *selected =
                    (*selected as isize + step as isize).rem_euclid(points.len() as isize) as usize;
            }
            let menu = ComboBox::from_id_salt(&salt)
                .width(input_width(ui).clamp(90.0, 200.0))
                .selected_text(sample(*selected))
                .show_ui(ui, |ui| {
                    for index in 0..points.len() {
                        if ui
                            .selectable_label(*selected == index, sample(index))
                            .clicked()
                        {
                            *selected = index;
                        }
                    }
                });
            note_stop(stops, &menu.response);
            false
        });
        if let Some(point) = points.get_mut(*selected) {
            byte_row(stops, ui, t("ui.flydigi.output", "Output"), point);
        }
    });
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
