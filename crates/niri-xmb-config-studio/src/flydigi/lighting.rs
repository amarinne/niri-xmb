//! Advanced lighting card: header levels, one colour for every unit, the
//! selected unit's editor, and the 16x10 per-unit grid. A swatch selects its
//! unit; the editor sets it by picker or by red, green and blue numbers.

use crate::flydigi::fields::{LEVEL_SPEC, advanced, byte_row, byte_row_spec, note_stop, raw_note};
use crate::flydigi::{ContentStops, Page, SECTION_LIGHTING, t};
use crate::sections::list;
use crate::widgets::{responsive_group_columns_min, section_card_keyed};
use crate::{ACCENT, BORDER, TEXT, TEXT_DIM, TEXT_MUTED};
use eframe::egui;
use egui::{Color32, RichText, Stroke, Vec2};
use niri_xmb::flydigi::led::{LED_GROUPS, LED_UNITS_PER_GROUP, LedConfigV2, Rgb};

impl Page {
    pub(super) fn lighting_card(&mut self, ui: &mut egui::Ui) {
        let Some(led) = self.led.as_mut() else {
            section_card_keyed(
                ui,
                SECTION_LIGHTING,
                t("ui.flydigi.section.lighting", "Advanced lighting"),
                |ui| {
                    ui.label(
                        RichText::new(t(
                            "ui.flydigi.lighting_missing",
                            "The lighting blob could not be read; saving writes the profile only.",
                        ))
                        .size(10.5)
                        .color(TEXT_MUTED),
                    );
                },
            );
            return;
        };
        let stops = &mut self.content_stops;
        section_card_keyed(
            ui,
            SECTION_LIGHTING,
            t("ui.flydigi.section.lighting", "Advanced lighting"),
            |ui| {
                ui.label(
                    RichText::new(t(
                        "ui.flydigi.lighting_separate",
                        "Lighting is stored separately for this profile slot.",
                    ))
                    .size(10.5)
                    .color(TEXT_MUTED),
                );
                ui.add_space(4.0);
                byte_row_spec(
                    stops,
                    ui,
                    t("ui.flydigi.brightness", "Brightness"),
                    &mut led.light_scale,
                    LEVEL_SPEC,
                );
                byte_row(
                    stops,
                    ui,
                    t("ui.flydigi.loop_start", "Loop start"),
                    &mut led.loop_start,
                );
                byte_row(
                    stops,
                    ui,
                    t("ui.flydigi.loop_end", "Loop end"),
                    &mut led.loop_end,
                );
                byte_row(
                    stops,
                    ui,
                    t("ui.flydigi.loop_time", "Loop time"),
                    &mut led.loop_time,
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(t("ui.flydigi.all_units", "All units"))
                            .size(10.5)
                            .color(TEXT_MUTED),
                    );
                    let mut color = [
                        led.groups[0].units[0].r,
                        led.groups[0].units[0].g,
                        led.groups[0].units[0].b,
                    ];
                    let all_units = ui.color_edit_button_srgb(&mut color);
                    note_stop(stops, &all_units);
                    if all_units.changed() {
                        led.set_all(Rgb::new(color[0], color[1], color[2]));
                    }
                    ui.label(
                        RichText::new(t(
                            "ui.flydigi.all_units_hover",
                            "Picking a colour writes it to all 160 units.",
                        ))
                        .size(9.5)
                        .color(TEXT_DIM),
                    );
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(t("ui.flydigi.per_unit", "Per-unit colours"))
                        .size(11.0)
                        .strong()
                        .color(TEXT),
                );
                ui.add_space(2.0);
                let unit = &mut self.led_unit;
                *unit = (
                    unit.0.min(LED_GROUPS - 1),
                    unit.1.min(LED_UNITS_PER_GROUP - 1),
                );
                selected_unit(stops, ui, led, *unit);
                ui.add_space(4.0);
                responsive_group_columns_min(&mut (), ui, LED_GROUPS, 3, 340.0, |_, ui, group| {
                    let title = format!("{} {:02}", t("ui.flydigi.led_group", "Group"), group + 1);
                    list::row_group(ui, &format!("flydigi.led.{group}"), &title, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            ui.label(
                                RichText::new(format!("{:02}", group + 1))
                                    .monospace()
                                    .size(9.5)
                                    .color(TEXT_DIM),
                            );
                            for index in 0..LED_UNITS_PER_GROUP {
                                let rgb = led.groups[group].units[index];
                                let selected = *unit == (group, index);
                                let swatch = ui
                                    .add(
                                        egui::Button::new("")
                                            .fill(Color32::from_rgb(rgb.r, rgb.g, rgb.b))
                                            .stroke(if selected {
                                                Stroke::new(2.0_f32, ACCENT)
                                            } else {
                                                Stroke::new(1.0_f32, BORDER)
                                            })
                                            .min_size(Vec2::new(24.0, 18.0)),
                                    )
                                    .on_hover_text(format!(
                                        "Group {}, unit {}",
                                        group + 1,
                                        index + 1
                                    ));
                                note_stop(stops, &swatch);
                                if swatch.clicked() {
                                    // The editor above draws the new unit
                                    // on the next frame.
                                    *unit = (group, index);
                                    ui.ctx().request_repaint();
                                }
                            }
                        });
                    });
                });
                ui.add_space(6.0);
                advanced(ui, "flydigi.lighting-advanced", |ui| {
                    raw_note(ui);
                    byte_row(
                        stops,
                        ui,
                        t("ui.flydigi.led_type", "Blob type"),
                        &mut led.type_,
                    );
                    byte_row(
                        stops,
                        ui,
                        t("ui.flydigi.led_mode", "Mode"),
                        &mut led.led_mode,
                    );
                    byte_row(
                        stops,
                        ui,
                        t("ui.flydigi.rgb_count", "RGB unit count"),
                        &mut led.rgb_num,
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} {}.{}",
                                t("ui.flydigi.version", "Version"),
                                led.version[1],
                                led.version[0]
                            ))
                            .size(10.0)
                            .color(TEXT_DIM),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                t("ui.flydigi.reserve", "Reserved"),
                                led.reserve_hex
                            ))
                            .monospace()
                            .size(9.5)
                            .color(TEXT_DIM),
                        );
                    });
                });
            },
        );
    }
}

/// The editor of the selected unit: its colour picker, then red, green and
/// blue as numbers, then a copy to every unit.
fn selected_unit(
    stops: &mut ContentStops,
    ui: &mut egui::Ui,
    led: &mut LedConfigV2,
    unit: (usize, usize),
) {
    let (group, index) = unit;
    let title = format!(
        "{} {}, {} {}",
        t("ui.flydigi.led_group", "Group"),
        group + 1,
        t("ui.flydigi.led_unit", "unit"),
        index + 1
    );
    list::row_group(ui, "flydigi.led.selected", &title, |ui| {
        let rgb = &mut led.groups[group].units[index];
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&title).size(10.5).color(TEXT_MUTED));
            let mut color = [rgb.r, rgb.g, rgb.b];
            let picker = ui.color_edit_button_srgb(&mut color);
            note_stop(stops, &picker);
            if picker.changed() {
                *rgb = Rgb::new(color[0], color[1], color[2]);
            }
        });
        byte_row(stops, ui, t("ui.flydigi.led_red", "Red"), &mut rgb.r);
        byte_row(stops, ui, t("ui.flydigi.led_green", "Green"), &mut rgb.g);
        byte_row(stops, ui, t("ui.flydigi.led_blue", "Blue"), &mut rgb.b);
        let copy = *rgb;
        let all = ui.small_button(t("ui.flydigi.led_copy_all", "Copy to all units"));
        note_stop(stops, &all);
        if all.clicked() {
            led.set_all(copy);
        }
    });
}
