//! FlyDigi status card, slot switcher, write confirmation and backups card.

use crate::flydigi::fields::note_stop;
use crate::flydigi::labels::{sanitize_profile_name, slot_label};
use crate::flydigi::{Page, SECTION_BACKUPS, t, with_tip};
use crate::widgets::{chip_button, section_card_keyed, segmented_tabs_marked};
use crate::{ACCENT, BORDER, ERROR, FIELD_BG, OK, TEXT_DIM, TEXT_MUTED, WARN, card_frame};
use eframe::egui;
use egui::{Align, Layout, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use niri_xmb::flydigi::config::PROFILE_SLOTS;
use niri_xmb::flydigi::protocol::Battery;

impl Page {
    pub(super) fn header(&self, ui: &mut Ui) {
        ui.label(
            RichText::new(t("ui.flydigi.title", "FlyDigi Vader 4"))
                .size(20.0)
                .strong(),
        );
        ui.add_space(8.0);
    }

    pub(super) fn connect_card(&mut self, ui: &mut Ui) {
        let mut connect = false;
        let stops = &mut self.content_stops;
        section_card_keyed(
            ui,
            "flydigi-connect",
            t("ui.flydigi.connect_card", "USB Access"),
            |ui| {
                ui.label(
                    RichText::new(
                        "Reading or writing the Vader 4 briefly detaches xpad and pauses game input.",
                    )
                    .size(12.0)
                    .color(TEXT_MUTED),
                );
                ui.add_space(8.0);
                let label = t("ui.flydigi.read_controller", "Read Controller");
                let button = with_tip(
                    ui.add(
                        egui::Button::new(RichText::new(label).strong().color(crate::style::WHITE))
                            .fill(ACCENT.gamma_multiply(0.55)),
                    ),
                    "ui.flydigi.read_controller",
                );
                name_button(ui, &button, label);
                note_stop(stops, &button);
                if button.clicked() {
                    connect = true;
                }
            },
        );
        if connect {
            self.connect_hardware();
        }
    }

    pub(super) fn status_card(&mut self, ui: &mut Ui, hot_save: bool) {
        // Field borrows stay disjoint so the card body can record stops
        // while it reads; the write jobs run after the borrow ends.
        let connected = self.summary.is_some();
        let different_controller = self.different_controller;
        let busy = self.busy();
        let can_save = self.can_request_save_cached();
        let save_hint = self.save_block_reason();
        let dirty = self.derived.dirty;
        let summary = self.summary.as_ref();
        let summary_error = self.summary_error.as_ref();
        let activity = self.activity.as_ref();
        let stops = &mut self.content_stops;
        let mut refresh = false;
        let mut read = false;
        let mut discard = false;
        let mut save = false;
        let mut switch_controller = false;
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let row_height = ui.spacing().interact_size.y;
            ui.allocate_ui(Vec2::new(ui.available_width(), row_height), |ui| {
                ui.set_min_height(row_height);
                ui.horizontal_wrapped(|ui| {
                    connection_chip(
                        ui,
                        connected,
                        if connected {
                            t("ui.flydigi.connected", "Connected")
                        } else {
                            t("ui.flydigi.not_connected", "Not Connected")
                        },
                    );
                    if let Some(summary) = summary {
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                t("ui.flydigi.firmware", "Firmware"),
                                summary.firmware
                            ))
                            .size(10.5)
                            .color(TEXT_MUTED),
                        );
                        let slot = summary.active.saturating_add(1).min(PROFILE_SLOTS as u8);
                        let active_slot = ui.label(
                            RichText::new(format!(
                                "{} {slot}",
                                t("ui.flydigi.active_slot", "Active Slot")
                            ))
                            .size(10.5)
                            .color(TEXT_MUTED),
                        );
                        let _ = with_tip(active_slot, "ui.flydigi.active_slot");
                        battery_gauge(ui, summary.battery);
                    }
                });
            });
            // Reserve the UID row height across connected/disconnected states
            // so the slot bar and cards below never shift.
            ui.allocate_ui(Vec2::new(ui.available_width(), row_height), |ui| {
                ui.set_min_height(row_height);
                ui.horizontal_wrapped(|ui| {
                    if let Some(summary) = summary {
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                t("ui.flydigi.uid", "UID"),
                                summary.uid
                            ))
                            .monospace()
                            .size(9.5)
                            .color(TEXT_DIM),
                        );
                        let connect = ui.label(
                            RichText::new(format!(
                                "{} {}",
                                t("ui.flydigi.connect_type", "Connection"),
                                summary.connect.label()
                            ))
                            .monospace()
                            .size(9.5)
                            .color(TEXT_DIM),
                        );
                        let _ = with_tip(connect, "ui.flydigi.connect_type");
                        ui.label(
                            RichText::new(&summary.device)
                                .monospace()
                                .size(9.5)
                                .color(TEXT_DIM),
                        );
                        if hot_save {
                            let response = chip_button(
                                ui,
                                t("ui.flydigi.hot_save", "Hot Save: Config Only"),
                                false,
                            );
                            let _ = with_tip(response, "ui.flydigi.hot_save");
                        }
                    } else {
                        let disconnected = ui.label(
                            RichText::new(t("ui.flydigi.no_controller", "Connect in XInput Mode"))
                                .size(10.5)
                                .color(TEXT_MUTED),
                        );
                        if let Some(error) = summary_error {
                            crate::widgets::warn_hover(ui, disconnected.rect, error);
                        }
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let refresh_button = with_tip(
                    ui.add_enabled(!busy, egui::Button::new(t("ui.flydigi.refresh", "Refresh"))),
                    "ui.flydigi.refresh",
                );
                note_stop(stops, &refresh_button);
                if refresh_button.clicked() {
                    refresh = true;
                }
                let read_button = with_tip(
                    ui.add_enabled(
                        !busy,
                        egui::Button::new(t("ui.flydigi.read_slot", "Read Slot")),
                    ),
                    "ui.flydigi.read_slot",
                );
                note_stop(stops, &read_button);
                if read_button.clicked() {
                    read = true;
                }
                let save_button = egui::Button::new(
                    RichText::new(t("ui.flydigi.save_slot", "Save Slot")).color(if can_save {
                        crate::style::WHITE
                    } else {
                        TEXT_DIM
                    }),
                )
                .fill(if can_save {
                    ACCENT.gamma_multiply(0.55)
                } else {
                    FIELD_BG
                });
                let save_response = with_tip(
                    ui.add_enabled(can_save, save_button),
                    "ui.flydigi.save_slot",
                );
                if !can_save && save_response.contains_pointer() {
                    crate::widgets::warn_hover(ui, save_response.rect, &save_hint);
                }
                note_stop(stops, &save_response);
                if save_response.clicked() {
                    save = true;
                }
                if dirty {
                    let discard_button = ui.add_enabled(
                        !busy,
                        egui::Button::new(t("ui.flydigi.discard", "Discard Edits")).small(),
                    );
                    note_stop(stops, &discard_button);
                    if discard_button.clicked() {
                        discard = true;
                    }
                }
                if different_controller {
                    let switch_text = t("ui.flydigi.switch_controller", "Switch Controller");
                    let switch_button = ui.add_enabled(!busy, egui::Button::new(switch_text));
                    name_button(ui, &switch_button, switch_text);
                    note_stop(stops, &switch_button);
                    if switch_button.clicked() {
                        switch_controller = true;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(activity) = activity {
                        ui.add(egui::Spinner::new().size(13.0));
                        ui.label(RichText::new(activity.label()).size(10.5).color(TEXT_MUTED));
                    }
                });
            });
        });
        ui.add_space(8.0);
        if refresh {
            self.refresh();
        }
        if read {
            self.read_selected();
        }
        if discard {
            self.discard_edits();
        }
        if switch_controller {
            self.request_switch_controller();
        }
        if save && !self.request_save() {
            // `request_save` only fails when the edit state is not writable;
            // the disabled button normally prevents this.
        }
    }

    pub(super) fn slot_bar(&mut self, ui: &mut Ui) {
        let names = (0..PROFILE_SLOTS)
            .map(|slot| {
                self.summary
                    .as_ref()
                    .and_then(|summary| summary.slots.get(slot))
                    .map(|summary| summary.name.as_str())
                    .unwrap_or("")
            })
            .collect::<Vec<_>>();
        let labels = names
            .iter()
            .enumerate()
            .map(|(slot, name)| {
                if self
                    .summary
                    .as_ref()
                    .and_then(|summary| summary.slots.get(slot))
                    .is_none_or(|summary| summary.version.is_empty())
                {
                    format!("Slot {}", slot + 1)
                } else {
                    slot_label(slot, name)
                }
            })
            .collect::<Vec<_>>();
        let selected = self.selected;
        let stops = &mut self.content_stops;
        // Empty groups and marks render the plain strip; the marked form
        // also hands back each tab's click response for Content stops.
        let (clicked, _, tabs) =
            segmented_tabs_marked(ui, "flydigi-slots", &labels, selected, &[], &[], &[]);
        for tab in &tabs {
            note_stop(stops, tab);
        }
        if let Some(slot) = clicked
            && slot != self.selected
        {
            if self.dirty() {
                self.notice = Some(crate::flydigi::Notice::error(t(
                    "ui.flydigi.slot_switch_blocked",
                    "Save or discard the current slot's edits before switching slots.",
                )));
            } else if !matches!(
                self.activity,
                Some(super::Activity::Write(_) | super::Activity::Refresh)
            ) {
                self.read_slot(slot);
            }
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if let Some(summary) = self
                .summary
                .as_ref()
                .and_then(|summary| summary.slots.get(self.selected))
            {
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        t("ui.flydigi.version", "Version"),
                        summary.version
                    ))
                    .size(10.0)
                    .color(TEXT_DIM),
                );
            }
            if self.config.is_some() {
                ui.label(
                    RichText::new(format!(
                        "{} {} {}",
                        self.derived.mapped,
                        t("ui.flydigi.mapped", "Keys Mapped"),
                        "·"
                    ))
                    .size(10.0)
                    .color(TEXT_DIM),
                );
            }
            ui.label(
                RichText::new(self.state_label())
                    .size(10.0)
                    .color(if self.derived.dirty { WARN } else { TEXT_DIM }),
            );
        });
        self.profile_io_row(ui);
        ui.add_space(8.0);
    }

    /// Profile File plus the two slot-file verbs. Import only loads the file
    /// into the editor; the Save Slot confirmation stays the only write path.
    fn profile_io_row(&mut self, ui: &mut Ui) {
        let can_io = self.can_io_profile();
        let error = self.profile_error().map(str::to_string);
        let path = &mut self.profile_path;
        let stops = &mut self.content_stops;
        let mut changed = false;
        let mut export = false;
        let mut import = false;
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(
                RichText::new(t("ui.flydigi.profile_file", "Profile File"))
                    .size(10.5)
                    .color(TEXT_DIM),
            );
            crate::focus::mark_row(ui, label.rect, t("ui.flydigi.profile_file", "Profile File"));
            let width = (ui.available_width() - 250.0).clamp(140.0, 420.0);
            let path_box = ui.add(
                egui::TextEdit::singleline(path)
                    .desired_width(width)
                    .hint_text("~/.local/state/niri-xmb/controller-profiles/slot1.json"),
            );
            crate::focus::mark_local_text(ui, path_box.id);
            note_stop(stops, &path_box);
            changed = path_box.changed();
            if let Some(error) = error.as_deref() {
                crate::widgets::warn_hover(ui, path_box.rect, error);
            }
            let export_text = t("ui.flydigi.export_slot", "Export Slot");
            let export_button = ui.add_enabled(can_io, egui::Button::new(export_text).small());
            name_button(ui, &export_button, export_text);
            note_stop(stops, &export_button);
            if export_button.clicked() {
                export = true;
            }
            let import_text = t("ui.flydigi.import_slot", "Import Slot");
            let import_button = ui.add_enabled(can_io, egui::Button::new(import_text).small());
            name_button(ui, &import_button, import_text);
            note_stop(stops, &import_button);
            if import_button.clicked() {
                import = true;
            }
        });
        if changed {
            self.clear_profile_error();
        }
        if export {
            self.export_slot();
        }
        if import {
            self.import_slot();
        }
    }

    fn state_label(&self) -> String {
        if self.config.is_none() {
            t("ui.flydigi.read_to_load", "Read a Slot to Edit").to_string()
        } else if self.derived.dirty {
            t("ui.flydigi.unsaved", "Unsaved Edits").to_string()
        } else {
            t("ui.flydigi.stored", "Matches Stored Profile").to_string()
        }
    }

    /// Inline confirm row for a controller write or switch. It is part of the
    /// page, never a floating dialog, and no write or switch job exists until
    /// confirmed.
    pub(super) fn write_bar(&mut self, ui: &mut Ui) {
        let height = 52.0;
        if self.pending_switch {
            let busy = self.busy();
            let stops = &mut self.content_stops;
            let mut confirm = false;
            let mut cancel = false;
            egui::Frame::new()
                .fill(egui::Color32::from_rgba_unmultiplied(
                    WARN.r(),
                    WARN.g(),
                    WARN.b(),
                    18,
                ))
                .stroke(Stroke::new(1.2_f32, WARN))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_height(height - 20.0);
                    ui.set_width(ui.available_width());
                    let warning = "Discard unsaved slot edits and load the connected controller";
                    ui.horizontal_wrapped(|ui| {
                        let confirm_text = t("ui.flydigi.discard_and_switch", "Discard & Switch");
                        let button = egui::Button::new(
                            RichText::new(confirm_text).color(crate::style::WHITE),
                        )
                        .fill(WARN.gamma_multiply(0.55));
                        let confirm_button = ui.add_enabled(!busy, button);
                        crate::widgets::warn_hover(ui, confirm_button.rect, warning);
                        name_button(ui, &confirm_button, confirm_text);
                        note_stop(stops, &confirm_button);
                        if confirm_button.clicked() {
                            confirm = true;
                        }
                        let cancel_text = t("ui.flydigi.keep_current", "Keep Current");
                        let cancel_button = ui.add_enabled(!busy, egui::Button::new(cancel_text));
                        name_button(ui, &cancel_button, cancel_text);
                        note_stop(stops, &cancel_button);
                        if cancel_button.clicked() {
                            cancel = true;
                        }
                    });
                });
            ui.add_space(8.0);
            if cancel {
                self.cancel_switch_controller();
            }
            if confirm {
                self.confirm_switch_controller();
            }
            return;
        }
        let Some(slot) = self.pending_write else {
            ui.allocate_space(egui::Vec2::new(ui.available_width(), height));
            ui.add_space(8.0);
            return;
        };
        if self.summary.is_none() || self.different_controller {
            self.pending_write = None;
            ui.allocate_space(egui::Vec2::new(ui.available_width(), height));
            ui.add_space(8.0);
            return;
        }
        let active = self
            .summary
            .as_ref()
            .map(|summary| summary.active.saturating_add(1))
            .unwrap_or(0);
        let name = self
            .summary
            .as_ref()
            .and_then(|summary| summary.slots.get(slot))
            .map(|summary| {
                sanitize_profile_name(&summary.name)
                    .unwrap_or_else(|| t("ui.flydigi.unnamed", "Unnamed").to_string())
            })
            .unwrap_or_else(|| t("ui.flydigi.unnamed", "Unnamed").to_string());
        let changes_summary = self.write_summary();
        let busy = self.busy();
        let stops = &mut self.content_stops;
        let mut confirm = false;
        let mut cancel = false;
        egui::Frame::new()
            .fill(egui::Color32::from_rgba_unmultiplied(
                WARN.r(),
                WARN.g(),
                WARN.b(),
                18,
            ))
            .stroke(Stroke::new(1.2_f32, WARN))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_min_height(height - 20.0);
                ui.set_width(ui.available_width());
                let target = slot + 1;
                let backup = crate::i18n::hover_for_key("ui.flydigi.write_backup")
                    .unwrap_or("Backs up profile and lighting; rolls back on mismatch");
                let warning = format!(
                    "{} {target}?\n{backup}\n{name} · {changes_summary} · {} {active}",
                    t("ui.flydigi.write_title", "Write Slot"),
                    t("ui.flydigi.active_slot", "Active Slot"),
                );
                ui.horizontal_wrapped(|ui| {
                    let confirm_text = t("ui.flydigi.confirm_write", "Confirm Write");
                    let button =
                        egui::Button::new(RichText::new(confirm_text).color(crate::style::WHITE))
                            .fill(WARN.gamma_multiply(0.55));
                    let confirm_button = ui.add_enabled(!busy, button);
                    crate::widgets::warn_hover(ui, confirm_button.rect, &warning);
                    name_button(ui, &confirm_button, confirm_text);
                    note_stop(stops, &confirm_button);
                    if confirm_button.clicked() {
                        confirm = true;
                    }
                    let cancel_text = t("ui.flydigi.keep_current", "Keep Current");
                    let cancel_button = ui.add_enabled(!busy, egui::Button::new(cancel_text));
                    name_button(ui, &cancel_button, cancel_text);
                    note_stop(stops, &cancel_button);
                    if cancel_button.clicked() {
                        cancel = true;
                    }
                });
            });
        ui.add_space(8.0);
        if cancel {
            self.cancel_save();
        }
        if confirm {
            self.confirm_save();
        }
    }

    pub(super) fn notice(&mut self, ui: &mut Ui) {
        // Keep the notice anchor present, so device errors cannot move the cards.
        let (rect, _) = ui.allocate_exact_size(
            egui::Vec2::new(ui.available_width(), 18.0),
            egui::Sense::hover(),
        );
        if let Some(notice) = &self.notice {
            if notice.error {
                crate::widgets::warn_hover(ui, rect, &notice.text);
            } else {
                ui.painter().text(
                    rect.left_center(),
                    egui::Align2::LEFT_CENTER,
                    &notice.text,
                    egui::FontId::proportional(11.0),
                    OK,
                );
            }
        }
    }

    pub(super) fn backups_card(&mut self, ui: &mut Ui) {
        let last_backup = self.last_backup.clone();
        let stops = &mut self.content_stops;
        let mut notice: Option<String> = None;
        section_card_keyed(
            ui,
            SECTION_BACKUPS,
            t("ui.flydigi.section.backups", "Backups"),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(t("ui.flydigi.backup_folder", "Backup Folder"))
                            .size(10.5)
                            .color(TEXT_DIM),
                    );
                    ui.label(
                        RichText::new(backup_root().display().to_string())
                            .monospace()
                            .size(10.0)
                            .color(TEXT_MUTED),
                    );
                    let folder_button = ui.small_button(t("ui.flydigi.show_folder", "Show Folder"));
                    note_stop(stops, &folder_button);
                    if folder_button.clicked()
                        && let Err(error) = crate::changes::open_external(&backup_root())
                    {
                        notice = Some(error);
                    }
                });
                match &last_backup {
                    Some(path) => ui.label(
                        RichText::new(format!(
                            "{} {path}",
                            t("ui.flydigi.last_backup", "Last Backup")
                        ))
                        .monospace()
                        .size(10.0)
                        .color(TEXT_MUTED),
                    ),
                    None => ui.label(
                        RichText::new(t("ui.flydigi.no_backup", "No Backup This Session"))
                            .size(10.0)
                            .color(TEXT_DIM),
                    ),
                };
            },
        );
        if let Some(error) = notice {
            self.notice = Some(crate::flydigi::Notice::error(error));
        }
    }
}

fn connection_chip(ui: &mut Ui, connected: bool, text: &str) {
    let color = if connected { OK } else { ERROR };
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
    ui.label(RichText::new(text).size(11.0).color(color));
}

fn battery_gauge(ui: &mut Ui, battery: Battery) {
    use niri_xmb::flydigi::protocol::BATTERY_MAX_LEVEL;
    let level = battery.level.unwrap_or(0);
    let color = if battery.charging {
        ACCENT
    } else if level <= 1 {
        ERROR
    } else if level <= 2 {
        WARN
    } else {
        OK
    };
    let (text, tip) = if battery.charging {
        (
            "Charging".to_string(),
            format!(
                "{}; the controller reports no percent value",
                battery.describe()
            ),
        )
    } else if let Some(level) = battery.level {
        (
            format!("{level}/{BATTERY_MAX_LEVEL}"),
            format!(
                "Discrete level {level} of {BATTERY_MAX_LEVEL}; the controller reports no percent value"
            ),
        )
    } else {
        (
            "Unknown".to_string(),
            format!(
                "Raw battery byte 0x{:02X} is outside the documented 0 to 5 scale",
                battery.raw
            ),
        )
    };
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(34.0, 14.0), Sense::hover());
        let painter = ui.painter_at(rect);
        let body = egui::Rect::from_min_size(rect.min, Vec2::new(30.0, 14.0)).shrink(1.0);
        painter.rect(
            body,
            2.5,
            FIELD_BG,
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
        let inner = body.shrink(2.0);
        let gap = 1.5;
        let segment = (inner.width() - gap * 4.0) / 5.0;
        for index in 0..5 {
            let left = inner.left() + index as f32 * (segment + gap);
            let segment_rect = egui::Rect::from_min_size(
                egui::pos2(left, inner.top()),
                Vec2::new(segment, inner.height()),
            );
            let fill = if u8::try_from(index).unwrap_or(u8::MAX) < level {
                color
            } else {
                FIELD_BG
            };
            painter.rect_filled(segment_rect, 1.0, fill);
        }
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(body.right() + 1.0, body.center().y - 3.0),
                Vec2::new(2.0, 6.0),
            ),
            1.0,
            BORDER,
        );
        ui.label(RichText::new(text).size(10.5).color(color))
            .on_hover_text(tip);
    });
}

/// Name a button field in the focus tree by its text, like the list rows do.
fn name_button(ui: &Ui, response: &egui::Response, text: &str) {
    let rect = response.rect;
    crate::focus::mark_row(
        ui,
        egui::Rect::from_min_max(rect.left_top(), egui::pos2(rect.left(), rect.bottom())),
        text,
    );
}

/// Backup folder the CLI writes to; the studio only displays it.
pub(crate) fn backup_root() -> std::path::PathBuf {
    niri_xmb::paths::controller_backups_dir()
}
