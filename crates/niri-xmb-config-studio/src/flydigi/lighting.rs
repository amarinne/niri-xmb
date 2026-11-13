//! Lighting card: the legacy basic block first, then the advanced per-unit
//! editor. The basic block edits `ControllerConfig.led` (mode, period,
//! brightness and two colours); the advanced editor edits the separate
//! 500-byte `LedConfigV2` blob. A swatch selects its unit; the editor sets it
//! by picker or by red, green and blue numbers.

use crate::flydigi::fields::{LEVEL_SPEC, advanced, byte_row, byte_row_spec, note_stop, rgb_row};
use crate::flydigi::{ContentStops, Page, SECTION_LIGHTING, t, with_tip};
use crate::sections::list;
use crate::widgets::{responsive_group_columns_min, section_card_keyed};
use crate::{ACCENT, BORDER, TEXT, TEXT_DIM, TEXT_MUTED};
use eframe::egui;
use egui::{Color32, RichText, Stroke, Vec2};
use niri_xmb::flydigi::config::LedConfig;
use niri_xmb::flydigi::led::{LED_GROUPS, LED_UNITS_PER_GROUP, LedConfigV2, Rgb};

impl Page {
    pub(super) fn lighting_card(&mut self, ui: &mut egui::Ui) {
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let stops = &mut self.content_stops;
        let led = self.led.as_mut();
        let unit = &mut self.led_unit;
        section_card_keyed(
            ui,
            SECTION_LIGHTING,
            t("ui.flydigi.section.lighting", "Lighting"),
            |ui| {
                basic_led(stops, ui, &mut config.led);
                ui.add_space(6.0);
                match led {
                    Some(led) => advanced_led(stops, ui, led, unit),
                    None => {
                        let missing = ui.label(
                            RichText::new(t("ui.flydigi.lighting_missing", "Lighting Missing"))
                                .size(10.5)
                                .color(TEXT_MUTED),
                        );
                        crate::flydigi::with_tip(missing, "ui.flydigi.lighting_missing");
                    }
                }
            },
        );
    }
}

/// The legacy LED block stored inside the slot profile. The mode stays a raw
/// number: the install's mode names have no verified numeric mapping.
fn basic_led(stops: &mut ContentStops, ui: &mut egui::Ui, led: &mut LedConfig) {
    let label = ui.label(
        RichText::new(t("ui.flydigi.lighting_basic", "Unverified Lighting"))
            .size(11.0)
            .strong()
            .color(TEXT),
    );
    with_tip(label, "ui.flydigi.lighting_basic");
    byte_row(
        stops,
        ui,
        t("ui.flydigi.led_basic_mode", "Mode"),
        &mut led.mode,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.led_period", "Period"),
        &mut led.period,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.brightness", "Brightness"),
        &mut led.light,
    );
    rgb_row(
        stops,
        ui,
        t("ui.flydigi.led_colour_0", "Colour 0"),
        &mut led.rgb0,
    );
    rgb_row(
        stops,
        ui,
        t("ui.flydigi.led_colour_1", "Colour 1"),
        &mut led.rgb1,
    );
}

fn advanced_led(
    stops: &mut ContentStops,
    ui: &mut egui::Ui,
    led: &mut LedConfigV2,
    unit: &mut (usize, usize),
) {
    byte_row_spec(
        stops,
        ui,
        t("ui.flydigi.light_scale", "Light Scale"),
        &mut led.light_scale,
        LEVEL_SPEC,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.loop_start", "Loop Start"),
        &mut led.loop_start,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.loop_end", "Loop End"),
        &mut led.loop_end,
    );
    byte_row(
        stops,
        ui,
        t("ui.flydigi.loop_time", "Loop Time"),
        &mut led.loop_time,
    );
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(t("ui.flydigi.all_units", "All Units"))
                .size(10.5)
                .color(TEXT_MUTED),
        );
        let mut color = [
            led.groups[0].units[0].r,
            led.groups[0].units[0].g,
            led.groups[0].units[0].b,
        ];
        let all_units = with_tip(
            ui.color_edit_button_srgb(&mut color),
            "ui.flydigi.all_units",
        );
        note_stop(stops, &all_units);
        if all_units.changed() {
            led.set_all(Rgb::new(color[0], color[1], color[2]));
        }
    });
    ui.add_space(6.0);
    ui.label(
        RichText::new(t("ui.flydigi.per_unit", "Per-Unit Colours"))
            .size(11.0)
            .strong()
            .color(TEXT),
    );
    ui.add_space(2.0);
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
                for index in 0..LED_UNITS_PER_GROUP {
                    let rgb = led.groups[group].units[index];
                    let selected = *unit == (group, index);
                    let swatch = ui.add(
                        egui::Button::new("")
                            .fill(Color32::from_rgb(rgb.r, rgb.g, rgb.b))
                            .stroke(if selected {
                                Stroke::new(2.0_f32, ACCENT)
                            } else {
                                Stroke::new(1.0_f32, BORDER)
                            })
                            .min_size(Vec2::new(24.0, 18.0)),
                    );
                    note_stop(stops, &swatch);
                    if swatch.clicked() {
                        // The editor above draws the new unit on the next frame.
                        *unit = (group, index);
                        ui.ctx().request_repaint();
                    }
                }
            });
        });
    });
    ui.add_space(6.0);
    advanced(ui, "flydigi.lighting-advanced", |ui| {
        byte_row(
            stops,
            ui,
            t("ui.flydigi.led_type", "Lighting Type"),
            &mut led.type_,
        );
        byte_row(
            stops,
            ui,
            t("ui.flydigi.led_mode", "LED Mode"),
            &mut led.led_mode,
        );
        byte_row(
            stops,
            ui,
            t("ui.flydigi.rgb_count", "RGB Unit Count"),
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
        "{} {:02}, {} {:02}",
        t("ui.flydigi.led_group", "Group"),
        group + 1,
        t("ui.flydigi.led_unit", "Unit"),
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
        let all = ui.small_button(t("ui.flydigi.led_copy_all", "Copy to All Units"));
        note_stop(stops, &all);
        if all.clicked() {
            led.set_all(copy);
        }
    });
}

#[cfg(test)]
mod tests {
    use crate::flydigi::fields::BYTE_SPEC;

    /// The daemon stores every legacy byte as `u8`; the shared widget must
    /// accept exactly that range and no narrower invented limit.
    #[test]
    fn basic_led_numbers_use_the_daemon_byte_range() {
        crate::widgets::assert_slider_typical_edge("Mode", BYTE_SPEC, 4.0);
        crate::widgets::assert_slider_typical_edge("Period", BYTE_SPEC, 40.0);
        crate::widgets::assert_slider_typical_edge("Brightness", BYTE_SPEC, 160.0);
    }
}
