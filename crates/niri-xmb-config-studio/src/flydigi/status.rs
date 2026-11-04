//! FlyDigi status card, slot switcher, write confirmation and backups card.

use crate::flydigi::fields::note_stop;
use crate::flydigi::labels::{sanitize_profile_name, slot_label};
use crate::flydigi::{Page, SECTION_BACKUPS, t};
use crate::widgets::{chip_button, section_card_keyed, segmented_tabs_marked};
use crate::{ACCENT, BORDER, ERROR, FIELD_BG, OK, TEXT, TEXT_DIM, TEXT_MUTED, WARN, card_frame};
use eframe::egui;
use egui::{Align, Color32, Layout, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use niri_xmb::flydigi::config::PROFILE_SLOTS;

impl Page {
    pub(super) fn header(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(t("ui.flydigi.title", "FlyDigi Vader 4"))
                    .size(20.0)
                    .strong(),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(t(
                    "ui.flydigi.hint",
                    "On-device profiles, mapping, curves, macros and lighting",
                ))
                .size(11.0)
                .color(TEXT_DIM),
            );
        });
        ui.add_space(8.0);
    }

    pub(super) fn status_card(&mut self, ui: &mut Ui, hot_save: bool) {
        // Field borrows stay disjoint so the card body can record stops
        // while it reads; the write jobs run after the borrow ends.
        let connected = self.summary.is_some();
        let busy = self.busy();
        let can_save = self.can_request_save();
        let dirty = self.dirty();
        let summary = self.summary.as_ref();
        let summary_error = self.summary_error.as_ref();
        let activity = self.activity.as_ref();
        let stops = &mut self.content_stops;
        let mut refresh = false;
        let mut read = false;
        let mut save = false;
        let mut retry = false;
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                connection_chip(
                    ui,
                    connected,
                    if connected {
                        t("ui.flydigi.connected", "Connected")
                    } else {
                        t("ui.flydigi.not_connected", "Not connected")
                    },
                );
                let device = summary
                    .map(|summary| summary.device.as_str())
                    .filter(|device| !device.is_empty())
                    .unwrap_or("Vader 4");
                ui.label(RichText::new(device).size(13.0).strong());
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
                    ui.label(
                        RichText::new(format!(
                            "{} {slot}",
                            t("ui.flydigi.active_slot", "Active slot")
                        ))
                        .size(10.5)
                        .color(TEXT_MUTED),
                    )
                    .on_hover_text(t(
                        "ui.flydigi.active_slot_hover",
                        "Profile slot the controller has selected. The studio does not change it.",
                    ));
                    battery_gauge(ui, summary.battery);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if summary.is_none() {
                        let retry_button =
                            ui.add(egui::Button::new(t("ui.flydigi.retry", "Retry")));
                        note_stop(stops, &retry_button);
                        if retry_button.clicked() {
                            retry = true;
                        }
                    }
                });
            });
            if let Some(summary) = summary {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("{} {}", t("ui.flydigi.mac", "MAC"), summary.mac))
                            .monospace()
                            .size(9.5)
                            .color(TEXT_DIM),
                    );
                    if summary.connect != 0 {
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                t("ui.flydigi.connect_type", "Connect type"),
                                summary.connect
                            ))
                                .monospace()
                                .size(9.5)
                                .color(TEXT_DIM),
                        )
                        .on_hover_text(t(
                            "ui.flydigi.connect_hover",
                            "Firmware connection-type byte. Its wired/receiver mapping is not documented.",
                        ));
                    }
                    if hot_save {
                        let response = chip_button(
                            ui,
                            t("ui.flydigi.hot_save", "Hot save: config only"),
                            false,
                        );
                        response.on_hover_text(t(
                            "ui.flydigi.hot_save_hover",
                            "Hot save writes config.toml only; it never writes the controller.",
                        ));
                    }
                });
            } else if let Some(error) = summary_error {
                ui.add(
                    egui::Label::new(RichText::new(error).size(10.5).color(ERROR)).wrap(),
                );
                ui.label(
                    RichText::new(t(
                        "ui.flydigi.no_controller",
                        "Connect the controller in XInput mode with a USB cable or its receiver.",
                    ))
                    .size(10.5)
                    .color(TEXT_MUTED),
                );
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let refresh_button = ui
                    .add_enabled(!busy, egui::Button::new(t("ui.flydigi.refresh", "Refresh")))
                    .on_hover_text(t(
                        "ui.flydigi.refresh_hover",
                        "Read the controller identity and the four stored slot names.",
                    ));
                note_stop(stops, &refresh_button);
                if refresh_button.clicked() {
                    refresh = true;
                }
                let read_button = ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(t("ui.flydigi.read_slot", "Read slot")),
                    )
                    .on_hover_text(t(
                        "ui.flydigi.read_slot_hover",
                        "Read the selected slot's profile and lighting from the controller.",
                    ));
                note_stop(stops, &read_button);
                if read_button.clicked() {
                    read = true;
                }
                let save_button = egui::Button::new(
                    RichText::new(t("ui.flydigi.save_slot", "Save slot")).color(if can_save {
                        Color32::WHITE
                    } else {
                        TEXT_DIM
                    }),
                )
                .fill(if can_save {
                    ACCENT.gamma_multiply(0.55)
                } else {
                    FIELD_BG
                });
                let save_response = ui
                    .add_enabled(can_save, save_button)
                    .on_disabled_hover_text(t(
                        "ui.flydigi.save_disabled",
                        "Save needs loaded, changed, valid edits and no running transfer.",
                    ))
                    .on_hover_text(t(
                        "ui.flydigi.save_hover",
                        "Ask to write this profile back; a backup and readback check run first.",
                    ));
                note_stop(stops, &save_response);
                if save_response.clicked() {
                    save = true;
                }
                if dirty {
                    let discard_button = ui
                        .small_button(t("ui.flydigi.discard", "Discard edits"))
                        .on_hover_text(t(
                            "ui.flydigi.discard_hover",
                            "Read the slot again and drop the edits in this page.",
                        ));
                    note_stop(stops, &discard_button);
                    if discard_button.clicked() {
                        read = true;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(activity) = activity {
                        ui.add(egui::Spinner::new().size(13.0));
                        ui.label(
                            RichText::new(activity.label())
                                .size(10.5)
                                .color(TEXT_MUTED),
                        );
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
        if retry {
            self.refresh();
            self.read_selected();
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
            .map(|(slot, name)| slot_label(slot, name))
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
            } else if !self.busy() {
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
            if let Some(config) = &self.config {
                ui.label(
                    RichText::new(format!(
                        "{} {} {}",
                        config
                            .keys
                            .iter()
                            .filter(
                                |key| key.target != niri_xmb::flydigi::config::KeyTarget::Identity
                            )
                            .count(),
                        t("ui.flydigi.mapped", "keys mapped"),
                        "·"
                    ))
                    .size(10.0)
                    .color(TEXT_DIM),
                );
            }
            ui.label(
                RichText::new(self.state_label())
                    .size(10.0)
                    .color(if self.dirty() { WARN } else { TEXT_DIM }),
            );
        });
        ui.add_space(8.0);
    }

    fn state_label(&self) -> String {
        if self.config.is_none() {
            t(
                "ui.flydigi.read_to_load",
                "Read a slot to load its profile.",
            )
            .to_string()
        } else if self.dirty() {
            t("ui.flydigi.unsaved", "Unsaved edits").to_string()
        } else {
            t(
                "ui.flydigi.stored",
                "Matches the controller's stored profile",
            )
            .to_string()
        }
    }

    /// Inline confirm row for a controller write. It is part of the page, never
    /// a floating dialog, and no write job exists until Confirm is clicked.
    pub(super) fn write_bar(&mut self, ui: &mut Ui) {
        let Some(slot) = self.pending_write else {
            return;
        };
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
                sanitize_profile_name(&summary.name).unwrap_or_else(|| "unnamed".to_string())
            })
            .unwrap_or_else(|| "unnamed".to_string());
        let changes = self.key_changes();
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
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!(
                        "{} {}?",
                        t("ui.flydigi.write_title", "Write slot"),
                        slot + 1
                    ))
                    .size(12.5)
                    .strong()
                    .color(WARN),
                );
                ui.label(
                    RichText::new(t(
                        "ui.flydigi.write_backup",
                        "A backup of the current profile and lighting is stored first, then both are read back.",
                    ))
                    .size(10.5)
                    .color(TEXT),
                );
                ui.label(
                    RichText::new(format!(
                        "Slot {} · {name} · {changes} {} · {} {active}",
                        slot + 1,
                        if changes == 1 {
                            t("ui.flydigi.change", "key change")
                        } else {
                            t("ui.flydigi.changes", "key changes")
                        },
                        t("ui.flydigi.active_slot", "Active slot")
                    ))
                    .size(10.5)
                    .color(TEXT_MUTED),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let button = egui::Button::new(
                        RichText::new(t("ui.flydigi.confirm_write", "Confirm write"))
                            .color(Color32::WHITE),
                    )
                    .fill(WARN.gamma_multiply(0.55));
                    let confirm_button = ui.add_enabled(!busy, button);
                    note_stop(stops, &confirm_button);
                    if confirm_button.clicked() {
                        confirm = true;
                    }
                    let cancel_button = ui.add_enabled(
                        !busy,
                        egui::Button::new(t("ui.flydigi.cancel", "Cancel")),
                    );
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
        let Some(notice) = &self.notice else {
            return;
        };
        if notice.error {
            egui::Frame::new()
                .fill(egui::Color32::from_rgb(44, 25, 28))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(94, 44, 50)))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(&notice.text)
                            .size(11.0)
                            .color(Color32::from_rgb(240, 190, 190)),
                    );
                });
        } else {
            ui.label(RichText::new(&notice.text).size(11.0).color(OK));
        }
        ui.add_space(6.0);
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
                ui.label(
                    RichText::new(t(
                        "ui.flydigi.backup_note",
                        "Every write stores the previous profile and lighting first, then reads both back and restores them on a mismatch.",
                    ))
                    .size(10.5)
                    .color(TEXT_MUTED),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(t("ui.flydigi.backup_folder", "Backup folder"))
                            .size(10.5)
                            .color(TEXT_DIM),
                    );
                    ui.label(
                        RichText::new(backup_root().display().to_string())
                            .monospace()
                            .size(10.0)
                            .color(TEXT_MUTED),
                    );
                    let folder_button = ui.small_button(t("ui.flydigi.show_folder", "Show folder"));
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
                            t("ui.flydigi.last_backup", "Last backup")
                        ))
                        .monospace()
                        .size(10.0)
                        .color(TEXT_MUTED),
                    ),
                    None => ui.label(
                        RichText::new(t(
                            "ui.flydigi.no_backup",
                            "No backup from this session yet.",
                        ))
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
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.5, color);
        ui.label(RichText::new(text).size(11.0).color(color));
    });
}

fn battery_gauge(ui: &mut Ui, percent: u8) {
    let percent = percent.min(100);
    let color = if percent <= 20 {
        ERROR
    } else if percent <= 40 {
        WARN
    } else {
        OK
    };
    ui.horizontal(|ui| {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(34.0, 14.0), Sense::hover());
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
        let fill = inner.width() * f32::from(percent) / 100.0;
        if fill > 0.5 {
            painter.rect_filled(
                egui::Rect::from_min_size(inner.min, Vec2::new(fill, inner.height())),
                1.0,
                color,
            );
        }
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(body.right() + 1.0, body.center().y - 3.0),
                Vec2::new(2.0, 6.0),
            ),
            1.0,
            BORDER,
        );
        response.on_hover_text(format!("{} {percent}%", t("ui.flydigi.battery", "Battery")));
        ui.label(RichText::new(format!("{percent}%")).size(10.5).color(color));
    });
}

/// Backup folder the CLI writes to; the studio only displays it.
pub(crate) fn backup_root() -> std::path::PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".local/state"))
        })
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
    state.join("niri-xmb").join("controller-backups")
}
