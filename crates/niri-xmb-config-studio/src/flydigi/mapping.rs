//! Key mapping card: keys grouped by shell area, mapped keys first, identity
//! rows quiet, one revert per changed key.

use crate::flydigi::fields::{RATE_SPEC, note_stop, target_combo, turbo_type_combo};
use crate::flydigi::labels::{KEY_GROUPS, key_name, target_label, turbo_type_name};
use crate::flydigi::{ContentStops, Page, SECTION_MAPPING, t, with_tip};
use crate::sections::list;
use crate::widgets::{responsive_group_columns_min, section_card_keyed};
use crate::{ACCENT, BORDER, FIELD_BG, TEXT, TEXT_DIM, TEXT_MUTED};
use eframe::egui;
use egui::{Align2, Color32, FontId, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use niri_xmb::flydigi::config::{ControllerConfig, KeyMapping, KeyTarget};

/// Turbo a key gets when the toggle is switched on. This is the value found in
/// the captured slot 0 mapping, so enabling turbo seeds a known-good byte.
const TURBO_SEED: u8 = 15;

fn is_macro_owned(config: &ControllerConfig, index: usize) -> bool {
    config
        .macros
        .iter()
        .any(|macro_| usize::from(macro_.button) == index)
}

/// Effective baseline key for key-mapping comparisons and reverts.
///
/// When a saved macro on `index` is deleted or reassigned in the current
/// draft, `baseline.keys[index]` still holds `KeyTarget::Macro`; treating it
/// as `Identity` prevents Revert / Revert All from restoring an orphaned `0x20`
/// target onto a non-macro button and prevents Delete from stalling.
pub(super) fn effective_stored_key(
    config: &ControllerConfig,
    baseline: &ControllerConfig,
    index: usize,
) -> KeyMapping {
    let stored = &baseline.keys[index];
    if stored.target == KeyTarget::Macro
        && is_macro_owned(baseline, index)
        && !is_macro_owned(config, index)
    {
        let mut clean = stored.clone();
        clean.target = KeyTarget::Identity;
        clean
    } else {
        stored.clone()
    }
}

pub(super) fn key_changed(current: &KeyMapping, stored: &KeyMapping) -> bool {
    current.target != stored.target
        || current.turbo != stored.turbo
        || current.turbo_type != stored.turbo_type
}

pub(super) fn reset_deleted_key(key: &mut KeyMapping, stored: Option<&KeyMapping>) {
    key.target = KeyTarget::Identity;
    key.turbo = 0;
    key.turbo_type = match stored {
        Some(stored) if stored.target == KeyTarget::Identity && stored.turbo == 0 => {
            stored.turbo_type
        }
        _ => 1,
    };
}

pub(super) fn toggle_key_turbo(key: &mut KeyMapping, stored: Option<&KeyMapping>) {
    if key.turbo > 0 {
        key.turbo = 0;
        key.turbo_type = stored.map_or(1, |stored| stored.turbo_type);
    } else {
        key.turbo = TURBO_SEED;
    }
}

impl Page {
    /// Number of physical keys whose target or turbo differs from the loaded
    /// slot. Used by the mapping chip and the write confirmation.
    pub(super) fn key_changes(&self) -> usize {
        self.derived.key_changes
    }

    pub(super) fn count_key_changes(&self) -> usize {
        match (&self.config, &self.baseline_config) {
            (Some(config), Some(baseline)) => (0..config.keys.len())
                .filter(|&index| {
                    !is_macro_owned(config, index)
                        && key_changed(
                            &config.keys[index],
                            &effective_stored_key(config, baseline, index),
                        )
                })
                .count(),
            _ => 0,
        }
    }

    pub(super) fn mapping_card(&mut self, ui: &mut Ui) {
        let changes = self.derived.key_changes;
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let baseline = self.baseline_config.as_ref();
        let show_identity = &mut self.show_identity;
        let pinned = &mut self.pinned_keys;
        let stops = &mut self.content_stops;
        section_card_keyed(
            ui,
            SECTION_MAPPING,
            t("ui.flydigi.section.mapping", "Key Mapping"),
            |ui| {
                let mut revert_all = false;
                ui.horizontal_wrapped(|ui| {
                    if changes > 0 {
                        let text = if changes == 1 {
                            format!("1 {}", t("ui.flydigi.change_from_stored", "Unsaved Change"))
                        } else {
                            format!(
                                "{changes} {}",
                                t("ui.flydigi.changes_from_stored", "Unsaved Changes")
                            )
                        };
                        status_pill(ui, &text, true);
                        let revert_button = ui.button(t("ui.flydigi.revert_all", "Revert All"));
                        note_stop(stops, &revert_button);
                        if revert_button.clicked() {
                            revert_all = true;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if *show_identity {
                            t("ui.flydigi.hide_unchanged", "Hide Unchanged Keys")
                        } else {
                            t("ui.flydigi.show_unchanged", "Show Unchanged Keys")
                        };
                        let toggle = ui.selectable_label(*show_identity, label);
                        note_stop(stops, &toggle);
                        if toggle.clicked() {
                            *show_identity = !*show_identity;
                        }
                    });
                });
                if revert_all && let Some(baseline) = baseline {
                    for index in 0..config.keys.len() {
                        if !is_macro_owned(config, index) {
                            config.keys[index] = effective_stored_key(config, baseline, index);
                        }
                    }
                    config.sync_macro_targets();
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
                        ui.label(
                            RichText::new(group.heading())
                                .size(11.5)
                                .strong()
                                .color(TEXT),
                        );
                        ui.add_space(2.0);
                        let mut remove = None;
                        for &index in group.keys {
                            if (pinned.contains(&index) || is_notable(config, baseline, index))
                                && key_row(stops, ui, index, config, baseline, true)
                            {
                                remove = Some(index);
                            }
                        }
                        if let Some(index) = remove {
                            // Delete unmaps the key, clears turbo state, and drops its row.
                            let stored = baseline
                                .map(|baseline| effective_stored_key(config, baseline, index));
                            reset_deleted_key(&mut config.keys[index], stored.as_ref());
                            pinned.remove(&index);
                            super::fields::mark_edit(ui.ctx());
                        }
                        let identity = group
                            .keys
                            .iter()
                            .copied()
                            .filter(|index| {
                                !pinned.contains(index) && !is_notable(config, baseline, *index)
                            })
                            .collect::<Vec<_>>();
                        if let Some(&next) = identity.first() {
                            // "+ Add" lists the next unchanged key; the
                            // user then picks its target.
                            let add = ui.small_button(format!(
                                "+ {} {}",
                                t("ui.flydigi.add_mapping", "Add"),
                                key_name(next as u8)
                            ));
                            note_stop(stops, &add);
                            if add.clicked() {
                                pinned.insert(next);
                                list::request_focus(ui.ctx(), list::row_id(&row_key(next)));
                            }
                        }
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
                                    t("ui.flydigi.unchanged", "Unchanged")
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

pub(super) fn is_notable(
    config: &ControllerConfig,
    baseline: Option<&ControllerConfig>,
    index: usize,
) -> bool {
    let key = &config.keys[index];
    if key.target != KeyTarget::Identity || key.turbo > 0 {
        return true;
    }
    baseline
        .is_some_and(|baseline| key_changed(key, &effective_stored_key(config, baseline, index)))
}

fn key_row(
    stops: &mut ContentStops,
    ui: &mut Ui,
    index: usize,
    config: &mut ControllerConfig,
    baseline: Option<&ControllerConfig>,
    notable: bool,
) -> bool {
    if is_macro_owned(config, index) {
        ui.horizontal_wrapped(|ui| {
            left_label(ui, 58.0, &key_name(index as u8), TEXT);
            status_pill(ui, &target_label(KeyTarget::Macro), false)
                .on_hover_text("Edit or delete in Macros");
        });
        return false;
    }
    let stored = baseline.map(|baseline| effective_stored_key(config, baseline, index));
    let changed = stored
        .as_ref()
        .is_some_and(|stored| key_changed(&config.keys[index], stored));
    let row = row_key(index);
    list::row_group(ui, &row, &key_name(index as u8), |ui| {
        key_row_fields(stops, ui, index, config, stored.as_ref(), changed, notable)
    })
}

/// The list row key of physical key `index`.
fn row_key(index: usize) -> String {
    format!("flydigi.key.{index}")
}

/// One key row's fields. A listed row ends with Delete; `true` once its
/// confirmation deletes it.
fn key_row_fields(
    stops: &mut ContentStops,
    ui: &mut Ui,
    index: usize,
    config: &mut ControllerConfig,
    stored: Option<&KeyMapping>,
    changed: bool,
    notable: bool,
) -> bool {
    let row = row_key(index);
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
            toggle_key_turbo(key, stored);
        }
        if changed {
            let revert = ui
                .small_button(t("ui.flydigi.revert", "Revert"))
                .on_hover_text(stored_tooltip(stored));
            note_stop(stops, &revert);
            if revert.clicked()
                && let Some(stored) = stored.cloned()
            {
                *key = stored;
            }
        }
        if notable {
            list::delete_button(ui, stops, &row);
        }
    });
    let deleted = if notable {
        list::delete_confirm(
            ui,
            stops,
            &row,
            t("ui.flydigi.delete_mapping", "Map This Key to Itself?"),
        )
    } else {
        false
    };
    if key.turbo > 0 {
        let key = &mut config.keys[index];
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let rate_label = ui.label(
                RichText::new(t("ui.flydigi.turbo_rate", "Turbo Rate"))
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
            with_tip(rate_label, "ui.flydigi.turbo_rate");
            let mut rate = u64::from(key.turbo);
            let (rate_changed, rate_slider) =
                crate::widgets::numeric_slider_tracked(ui, &mut rate, RATE_SPEC);
            note_stop(stops, &rate_slider);
            if rate_changed {
                super::fields::mark_edit(ui.ctx());
                key.turbo = rate.min(u64::from(u8::MAX)) as u8;
            }
        });
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(
                RichText::new(t("ui.flydigi.turbo_type", "Turbo Type"))
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
            turbo_type_combo(stops, ui, index, &mut key.turbo_type);
        });
    }
    deleted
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
        None => t("ui.flydigi.no_stored", "No Stored Value").to_string(),
    }
}

fn status_pill(ui: &mut Ui, text: &str, accent: bool) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(10.5), TEXT);
    let size = galley.size() + Vec2::new(18.0, 6.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let (fill, stroke, text_color) = if accent {
        (
            crate::style::with_alpha(ACCENT, 30),
            Stroke::new(1.2_f32, ACCENT),
            crate::style::WHITE,
        )
    } else {
        (FIELD_BG, Stroke::new(1.0_f32, BORDER), TEXT_MUTED)
    };
    ui.painter()
        .rect(rect, 8.0, fill, stroke, StrokeKind::Inside);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, text_color);
    response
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
