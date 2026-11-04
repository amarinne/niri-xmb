//! Key mapping card: keys grouped by shell area, mapped keys first, identity
//! rows quiet, one revert per changed key.

use crate::flydigi::fields::{RATE_SPEC, note_stop, target_combo, turbo_type_combo};
use crate::flydigi::labels::{KEY_GROUPS, key_name, target_label, turbo_type_name};
use crate::flydigi::{ContentStops, Page, SECTION_MAPPING, t};
use crate::widgets::{chip_button, responsive_group_columns_min, section_card_keyed};
use crate::{ACCENT, TEXT, TEXT_DIM, TEXT_MUTED};
use eframe::egui;
use egui::{Align2, Color32, FontId, RichText, Sense, Ui, Vec2};
use niri_xmb::flydigi::config::{ControllerConfig, KeyMapping, KeyTarget};

/// Turbo a key gets when the toggle is switched on. This is the value found in
/// the captured slot 0 mapping, so enabling turbo seeds a known-good byte.
const TURBO_SEED: u8 = 15;

pub(super) fn key_changed(current: &KeyMapping, stored: &KeyMapping) -> bool {
    current.target != stored.target
        || current.turbo != stored.turbo
        || current.turbo_type != stored.turbo_type
}

impl Page {
    /// Number of physical keys whose target or turbo differs from the loaded
    /// slot. Used by the mapping chip and the write confirmation.
    pub(super) fn key_changes(&self) -> usize {
        match (&self.config, &self.baseline_config) {
            (Some(config), Some(baseline)) => config
                .keys
                .iter()
                .zip(&baseline.keys)
                .filter(|(current, stored)| key_changed(current, stored))
                .count(),
            _ => 0,
        }
    }

    pub(super) fn mapping_card(&mut self, ui: &mut Ui) {
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let baseline = self.baseline_config.as_ref();
        let show_identity = &mut self.show_identity;
        let stops = &mut self.content_stops;
        section_card_keyed(
            ui,
            SECTION_MAPPING,
            t("ui.flydigi.section.mapping", "Key mapping"),
            |ui| {
                let changes = baseline.map_or(0, |baseline| {
                    config
                        .keys
                        .iter()
                        .zip(&baseline.keys)
                        .filter(|(current, stored)| key_changed(current, stored))
                        .count()
                });
                let mut revert_all = false;
                ui.horizontal_wrapped(|ui| {
                    let text = if changes == 0 {
                        t(
                            "ui.flydigi.matches",
                            "Matches the slot's stored profile",
                        )
                        .to_string()
                    } else if changes == 1 {
                        format!(
                            "1 {}",
                            t(
                                "ui.flydigi.change_from_stored",
                                "change from the slot's stored profile",
                            )
                        )
                    } else {
                        format!(
                            "{changes} {}",
                            t(
                                "ui.flydigi.changes_from_stored",
                                "changes from the slot's stored profile",
                            )
                        )
                    };
                    let _ = chip_button(ui, &text, changes > 0);
                    if changes > 0 {
                        let revert_button =
                            ui.button(t("ui.flydigi.revert_all", "Revert all"));
                        note_stop(stops, &revert_button);
                        if revert_button.clicked() {
                            revert_all = true;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if *show_identity {
                            t("ui.flydigi.hide_unchanged", "Hide unchanged keys")
                        } else {
                            t("ui.flydigi.show_unchanged", "Show unchanged keys")
                        };
                        let toggle = ui
                            .selectable_label(*show_identity, label)
                            .on_hover_text(t(
                                "ui.flydigi.chip_hover",
                                "Click to show or hide keys that still use their stored identity mapping.",
                            ));
                        note_stop(stops, &toggle);
                        if toggle.clicked() {
                            *show_identity = !*show_identity;
                        }
                    });
                });
                if revert_all && let Some(baseline) = baseline {
                    for (key, stored) in config.keys.iter_mut().zip(&baseline.keys) {
                        *key = stored.clone();
                    }
                }
                ui.add_space(6.0);
                responsive_group_columns_min(
                    &mut (),
                    ui,
                    KEY_GROUPS.len(),
                    3,
                    330.0,
                    |_, ui, group_index| {
                        let group = &KEY_GROUPS[group_index];
                        let notable = group
                            .keys
                            .iter()
                            .filter(|index| is_notable(config, baseline, **index))
                            .count();
                        ui.label(
                            RichText::new(group.heading())
                                .size(11.5)
                                .strong()
                                .color(TEXT),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{notable} {}",
                                t("ui.flydigi.mapped", "mapped")
                            ))
                            .size(9.5)
                            .color(TEXT_DIM),
                        );
                        ui.add_space(2.0);
                        for &index in group.keys {
                            if is_notable(config, baseline, index) {
                                key_row(stops, ui, index, config, baseline, true);
                            }
                        }
                        let identity = group
                            .keys
                            .iter()
                            .copied()
                            .filter(|index| !is_notable(config, baseline, *index))
                            .collect::<Vec<_>>();
                        if !identity.is_empty() {
                            ui.add_space(3.0);
                            if *show_identity {
                                ui.label(
                                    RichText::new(t("ui.flydigi.unchanged", "Unchanged"))
                                        .size(9.5)
                                        .color(TEXT_DIM),
                                );
                                for index in identity {
                                    key_row(stops, ui, index, config, baseline, false);
                                }
                            } else {
                                let response = ui.small_button(format!(
                                    "{} {}",
                                    identity.len(),
                                    t("ui.flydigi.unchanged", "unchanged")
                                ));
                                note_stop(stops, &response);
                                if response.clicked() {
                                    *show_identity = true;
                                }
                            }
                        }
                        ui.add_space(4.0);
                    },
                );
            },
        );
    }
}

fn is_notable(
    config: &ControllerConfig,
    baseline: Option<&ControllerConfig>,
    index: usize,
) -> bool {
    let key = &config.keys[index];
    if key.target != KeyTarget::Identity || key.turbo > 0 {
        return true;
    }
    baseline.is_some_and(|baseline| key_changed(key, &baseline.keys[index]))
}

fn key_row(
    stops: &mut ContentStops,
    ui: &mut Ui,
    index: usize,
    config: &mut ControllerConfig,
    baseline: Option<&ControllerConfig>,
    notable: bool,
) {
    let stored = baseline.map(|baseline| baseline.keys[index].clone());
    let changed = stored
        .as_ref()
        .is_some_and(|stored| key_changed(&config.keys[index], stored));
    let key = &mut config.keys[index];
    ui.horizontal_wrapped(|ui| {
        left_label(
            ui,
            58.0,
            &key_name(index as u8),
            if notable { TEXT } else { TEXT_DIM },
        );
        let _ = target_combo(stops, ui, index, &mut key.target);
        let turbo = ui.selectable_label(key.turbo > 0, t("ui.flydigi.turbo", "Turbo"));
        note_stop(stops, &turbo);
        if turbo.clicked() {
            key.turbo = if key.turbo > 0 { 0 } else { TURBO_SEED };
        }
        if changed {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 2.5, ACCENT);
            let revert = ui
                .small_button(t("ui.flydigi.revert", "Revert"))
                .on_hover_text(stored_tooltip(stored.as_ref()));
            note_stop(stops, &revert);
            if revert.clicked()
                && let Some(stored) = stored.clone()
            {
                *key = stored;
            }
        }
    });
    if key.turbo > 0 {
        let key = &mut config.keys[index];
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let rate_label = ui.label(
                RichText::new(t("ui.flydigi.turbo_rate", "Turbo rate"))
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
            rate_label.on_hover_text(t(
                "ui.flydigi.turbo_rate_hover",
                "Stored burst value, 1-255. Zero turns turbo off; the firmware rate scale is not documented.",
            ));
            let mut rate = u64::from(key.turbo);
            let (rate_changed, rate_slider) =
                crate::widgets::numeric_slider_tracked(ui, &mut rate, RATE_SPEC);
            note_stop(stops, &rate_slider);
            if rate_changed {
                key.turbo = rate.min(u64::from(u8::MAX)) as u8;
            }
        });
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let type_label = ui.label(
                RichText::new(t("ui.flydigi.turbo_type", "Turbo type"))
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
            type_label.on_hover_text(t(
                "ui.flydigi.turbo_type",
                "Stored turbo mode byte; type 1 is the value Space Station writes.",
            ));
            turbo_type_combo(stops, ui, index, &mut key.turbo_type);
        });
    }
}

fn stored_tooltip(stored: Option<&KeyMapping>) -> String {
    match stored {
        Some(stored) => format!(
            "{}: {} / turbo {} / {}",
            t("ui.flydigi.stored_value", "Stored"),
            target_label(stored.target),
            stored.turbo,
            turbo_type_name(stored.turbo_type)
        ),
        None => t("ui.flydigi.no_stored", "No stored value").to_string(),
    }
}

fn left_label(ui: &mut Ui, width: f32, text: &str, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::hover());
    ui.painter().text(
        egui::pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(11.0),
        color,
    );
}
