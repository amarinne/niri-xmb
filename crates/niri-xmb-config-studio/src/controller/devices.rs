//! Device whitelist chips and controller page groups.
use crate::StudioApp;
use crate::focus;
use crate::live::{GamepadLiveView, LiveState};
use crate::model::{get_path, set_json_path};
use crate::widgets::section_card_keyed;
use eframe::egui::{self, Ui};
use serde_json::{Value, json};

impl StudioApp {
    pub(super) fn device_groups(&mut self, ui: &mut Ui) {
        self.show_exact_field_error(ui, "gamepad");
        section_card_keyed(ui, "device-input", "Input", |ui| {
            self.bool_field(ui, "gamepad.enabled", "Enabled");
            self.combo_field(
                ui,
                "gamepad.preset",
                "Preset",
                &["none", "auto", "xbox", "ds4", "flydigi"],
            );
            self.combo_field(
                ui,
                "gamepad.button_glyphs",
                "Button Glyphs",
                &["auto", "xbox", "playstation", "nintendo"],
            );
            self.bool_field(ui, "gamepad.studio_navigation", "Studio Navigation");
        });
        section_card_keyed(ui, "device-list", "Devices", |ui| self.device_rows(ui));
        section_card_keyed(ui, "device-defaults", "Rescue and Defaults", |ui| {
            self.bool_field(ui, "gamepad.rescue_combo", "Rescue Combo");
            self.combo_field(
                ui,
                "gamepad.mode.default",
                "Default Mode",
                &["game", "navi"],
            );
            self.bool_field(ui, "gamepad.mode.grab_in_navi", "Grab in navi");
            self.bool_field(
                ui,
                "gamepad.mode.reset_on_disconnect",
                "Reset on disconnect",
            );
        });
    }

    fn device_rows(&mut self, ui: &mut Ui) {
        let path = "gamepad.devices";
        let mut selected: Vec<String> = get_path(&self.model, path)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let mut devices = self.detected_devices();
        for device in &selected {
            if !devices.iter().any(|(_, item)| item == device) {
                devices.push((device.clone(), device.clone()));
            }
        }
        let automatic = ui.selectable_label(
            selected.is_empty(),
            crate::i18n::label_for_key("ui.devices.automatic", "Automatic Discovery"),
        );
        self.note_content(&automatic);
        if automatic.clicked() {
            selected.clear();
        }
        for (label, device) in devices {
            let group = focus::open_group(ui, &format!("device-row-{device}"), &label, false);
            let row = ui.vertical(|ui| {
                let mut enabled = selected.contains(&device);
                let toggle = ui.checkbox(&mut enabled, &label);
                focus::mark_kind(ui, toggle.id, focus::FieldKind::Toggle);
                self.note_content(&toggle);
                focus::mark_row(
                    ui,
                    egui::Rect::from_min_max(
                        toggle.rect.left_top() - egui::vec2(1.0, 0.0),
                        toggle.rect.left_bottom(),
                    ),
                    &label,
                );
                if toggle.changed() {
                    if enabled {
                        selected.push(device.clone());
                    } else {
                        selected.retain(|item| item != &device);
                    }
                }
            });
            focus::close_group(ui, group, row.response.rect);
        }
        // Keep custom paths available without a comma-separated input. The
        // seed is daemon-valid and can be replaced with the actual event path.
        let add = ui.button(crate::i18n::label_for_key(
            "ui.devices.add",
            "+ Device Path",
        ));
        self.note_content(&add);
        if add.clicked() {
            let unused = (0..)
                .map(|index| format!("/dev/input/event{index}"))
                .find(|item| !selected.contains(item))
                .expect("unused event path");
            selected.push(unused);
        }
        for (index, device) in selected.iter_mut().enumerate() {
            let group = focus::open_group(
                ui,
                &format!("device-path-{index}"),
                &format!("Path {}", index + 1),
                false,
            );
            let row = ui.horizontal(|ui| {
                let label = ui.label("Path");
                focus::mark_row(ui, label.rect, "Path");
                let edit = ui.add(
                    egui::TextEdit::singleline(device)
                        .id(egui::Id::new(("studio-device-path", index))),
                );
                self.note_content(&edit);
            });
            focus::close_group(ui, group, row.response.rect);
        }
        if get_path(&self.model, path) != Some(&json!(selected)) {
            set_json_path(&mut self.model, path, json!(selected));
        }
        self.show_field_error(ui, path);
    }

    pub(super) fn diagnostics_groups(
        &mut self,
        ui: &mut Ui,
        live: &LiveState,
        view: &GamepadLiveView,
    ) {
        section_card_keyed(ui, "diagnostics-live", "Live State", |ui| {
            // A read-only scroll target is an action field. Up/down are
            // consumed before tree movement while this field holds the ring.
            let scroll = ui.button(crate::i18n::label_for_key(
                "ui.devices.live_scroll",
                "Scroll Readout",
            ));
            self.note_content(&scroll);
            focus::mark_row(
                ui,
                egui::Rect::from_min_max(
                    scroll.rect.left_top() - egui::vec2(1.0, 0.0),
                    scroll.rect.left_bottom(),
                ),
                "Scroll Readout",
            );
            ui.ctx().data_mut(|data| {
                data.insert_temp(egui::Id::new("diagnostics-scroll-field"), scroll.id)
            });
            self.gamepad_diagnostics_body(ui, live, view);
        });
        section_card_keyed(ui, "diagnostics-discovery", "Discovery", |ui| {
            self.bool_field(ui, "gamepad.enabled", "Enabled");
            self.combo_field(
                ui,
                "gamepad.preset",
                "Preset",
                &["none", "auto", "xbox", "ds4", "flydigi"],
            );
            ui.label(format!("{} connected devices", view.connected));
            for (label, _) in self.detected_devices() {
                ui.label(label);
            }
        });
    }

    pub(crate) fn diagnostics_scroll_verb(
        &mut self,
        ctx: &egui::Context,
        verb: crate::verbs::Verb,
    ) -> bool {
        use crate::verbs::Verb;
        if self.section != crate::Section::Controller
            || self.controller_tab != super::ControllerTab::Diagnostics
        {
            return false;
        }
        let id = ctx
            .data_mut(|data| data.get_temp::<egui::Id>(egui::Id::new("diagnostics-scroll-field")));
        if !id.is_some_and(|id| self.focus.focused(id)) {
            return false;
        }
        let delta = match verb {
            Verb::Up => -80.0,
            Verb::Down => 80.0,
            _ => return false,
        };
        // The content area applies explicit scroll commands on the next build.
        ctx.data_mut(|data| {
            *data.get_temp_mut_or_default::<f32>(egui::Id::new("studio-verb-scroll")) -= delta;
        });
        true
    }
}
