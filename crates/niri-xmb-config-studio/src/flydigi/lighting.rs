//! Advanced lighting card: header levels, one colour for every unit, and the
//! 16x10 per-unit RGB grid.

use crate::flydigi::fields::{LEVEL_SPEC, advanced, byte_row, byte_row_spec, note_stop, raw_note};
use crate::flydigi::{Page, SECTION_LIGHTING, t};
use crate::widgets::{responsive_group_columns_min, section_card_keyed};
use crate::{TEXT, TEXT_DIM, TEXT_MUTED};
use eframe::egui;
use egui::RichText;
use niri_xmb::flydigi::led::{LED_GROUPS, LED_UNITS_PER_GROUP, Rgb};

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
                responsive_group_columns_min(&mut (), ui, LED_GROUPS, 3, 340.0, |_, ui, group| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        ui.spacing_mut().interact_size.x = 24.0;
                        ui.label(
                            RichText::new(format!("{:02}", group + 1))
                                .monospace()
                                .size(9.5)
                                .color(TEXT_DIM),
                        );
                        for unit in 0..LED_UNITS_PER_GROUP {
                            let rgb = &mut led.groups[group].units[unit];
                            let mut color = [rgb.r, rgb.g, rgb.b];
                            let swatch = ui
                                .color_edit_button_srgb(&mut color)
                                .on_hover_text(format!("Group {}, unit {}", group + 1, unit + 1));
                            note_stop(stops, &swatch);
                            if swatch.changed() {
                                *rgb = Rgb::new(color[0], color[1], color[2]);
                            }
                        }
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
