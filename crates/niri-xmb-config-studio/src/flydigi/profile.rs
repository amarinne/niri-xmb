//! Slot profile card: stored name, version, and the legacy wheel bytes.

use crate::flydigi::fields::{advanced, byte_row, note_stop};
use crate::flydigi::labels::{name_needs_cleaning, sanitize_profile_name, slot_label};
use crate::flydigi::{Page, SECTION_PROFILE, t};
use crate::widgets::{input_width, section_card_keyed};
use crate::{ERROR, TEXT_DIM, TEXT_MUTED, WARN};
use eframe::egui;
use egui::RichText;
use niri_xmb::flydigi::config::NAME_MAX_UTF16_UNITS;

impl Page {
    pub(super) fn profile_card(&mut self, ui: &mut egui::Ui) {
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let selected = self.selected;
        let stops = &mut self.content_stops;
        section_card_keyed(
            ui,
            SECTION_PROFILE,
            t("ui.flydigi.section.profile", "Slot profile"),
            |ui| {
                let needs_cleaning = name_needs_cleaning(&config.name);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(t("ui.flydigi.profile_name", "Name"))
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                    let width = input_width(ui).clamp(160.0, 300.0);
                    if needs_cleaning {
                        // The studio font has no glyphs for the stored name,
                        // so the field shows a read-only printable preview.
                        // The raw value stays in the model until Clear/Use
                        // printable is clicked.
                        let mut preview = sanitize_profile_name(&config.name)
                            .unwrap_or_else(|| t("ui.flydigi.unnamed", "unnamed").to_string());
                        let preview_box = ui.add(
                            egui::TextEdit::singleline(&mut preview)
                                .desired_width(width)
                                .text_color(TEXT_MUTED)
                                .interactive(false),
                        );
                        note_stop(stops, &preview_box);
                    } else {
                        let name_box = ui
                            .add(egui::TextEdit::singleline(&mut config.name).desired_width(width));
                        note_stop(stops, &name_box);
                    }
                    let units = config.name.encode_utf16().count();
                    ui.label(
                        RichText::new(format!("{units}/{NAME_MAX_UTF16_UNITS}"))
                            .size(10.0)
                            .color(if units > NAME_MAX_UTF16_UNITS {
                                ERROR
                            } else {
                                TEXT_DIM
                            }),
                    )
                    .on_hover_text(t(
                        "ui.flydigi.name_hover",
                        "Stored as UTF-16; the controller accepts at most 10 units.",
                    ));
                });
                if config.name.encode_utf16().count() > NAME_MAX_UTF16_UNITS {
                    ui.label(
                        RichText::new(format!(
                            "profile name is too long ({} UTF-16 units, maximum {NAME_MAX_UTF16_UNITS})",
                            config.name.encode_utf16().count()
                        ))
                        .size(10.0)
                        .color(ERROR),
                    );
                }
                if needs_cleaning {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(t(
                                "ui.flydigi.name_warning",
                                "The stored name has characters the studio cannot draw.",
                            ))
                            .size(10.0)
                            .color(WARN),
                        );
                        let cleaned = sanitize_profile_name(&config.name);
                        let action = if cleaned.is_some() {
                            t("ui.flydigi.use_printable", "Use printable name")
                        } else {
                            t("ui.flydigi.clear_name", "Clear name")
                        };
                        let clean_button = ui.small_button(action);
                        note_stop(stops, &clean_button);
                        if clean_button.clicked() {
                            config.name = cleaned.unwrap_or_default();
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} {}.{} · {}",
                            t("ui.flydigi.version", "Version"),
                            config.version[1],
                            config.version[0],
                            slot_label(selected, &config.name)
                        ))
                        .size(10.0)
                        .color(TEXT_DIM),
                    );
                });
                ui.add_space(4.0);
                advanced(ui, "flydigi.profile-advanced", |ui| {
                    byte_row(
                        stops,
                        ui,
                        t("ui.flydigi.wheel_type", "Wheel (lunpan) type"),
                        &mut config.lunpan.type_,
                    );
                    byte_row(
                        stops,
                        ui,
                        t("ui.flydigi.wheel_reverse", "Wheel (lunpan) reverse"),
                        &mut config.lunpan.rev,
                    );
                    byte_row(
                        stops,
                        ui,
                        t("ui.flydigi.stored_byte", "Stored byte"),
                        &mut config.random,
                    );
                });
            },
        );
    }
}
