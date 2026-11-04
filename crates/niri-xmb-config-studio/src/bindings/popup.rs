//! Eight popup verbs, with keyboard and pad inputs edited together.
use super::diff::{ChangeKind, DefaultChange};
use super::*;
use niri_xmb::config::{GamepadHints, PopupVerb, popup_button_map};

// Read-only button inspectors use the same resolver as the daemon. Popup
// assignments themselves are edited by verb, never by the desktop picker.
pub(super) fn action_for_button(table: &Value, code: &str) -> Option<String> {
    let table = serde_json::from_value(table.clone()).ok()?;
    let code = niri_xmb::config::gamepad_button_code(code).ok()?;
    let verb = popup_button_map(&table, GamepadHints::Xbox)
        .ok()?
        .get(&code)
        .copied()?;
    Some(
        match verb {
            PopupVerb::Next => "tab",
            PopupVerb::Previous => "back",
            verb => verb.name(),
        }
        .into(),
    )
}

pub(super) fn popup_changes(model: &Value) -> Vec<DefaultChange> {
    let mut changes = Vec::new();
    for verb in PopupVerb::ALL {
        for field in ["key", "buttons"] {
            let path = format!("gamepad.popup.{}.{field}", verb.name());
            let now = get_path(model, &path).unwrap_or(&Value::Null);
            let was = get_path(template_model(), &path).unwrap();
            if now != was {
                changes.push(DefaultChange {
                    kind: ChangeKind::Popup(field.into()),
                    code: verb.name().into(),
                    label: format!("{} · Popup {field}", verb.name()),
                    current: display_value(now),
                    default: display_value(was),
                });
            }
        }
    }
    changes
}

fn display_value(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}

pub(super) fn reset_button(model: &mut Value, code: &str) {
    let defaults = &template_model()["gamepad"]["popup"];
    for verb in PopupVerb::ALL {
        let key = verb.name();
        let now = &model["gamepad"]["popup"][key]["buttons"];
        let was = &defaults[key]["buttons"];
        if [now, was].iter().any(|buttons| {
            buttons
                .as_array()
                .is_some_and(|buttons| buttons.iter().any(|button| button.as_str() == Some(code)))
        }) {
            set_json_path(model, &format!("gamepad.popup.{key}.buttons"), was.clone());
        }
    }
}

impl StudioApp {
    pub(super) fn popup_verbs_editor(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Popup inputs").strong());
        ui.label(RichText::new("Keyboard keys use XKB names. Separate gamepad buttons with commas. auto uses the controller's confirm or close button.").size(11.0).color(TEXT_MUTED));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_sized([80.0, 18.0], egui::Label::new("Verb"));
            ui.add_sized(
                [150.0, 18.0],
                egui::Label::new(i18n::label_for_path("gamepad.popup.*.key", "Keyboard key")),
            );
            ui.label(i18n::label_for_path(
                "gamepad.popup.*.buttons",
                "Gamepad buttons",
            ));
        });
        let row_width = ui
            .available_width()
            .min(ui.clip_rect().right() - ui.cursor().left() - 12.0);
        let buttons_width =
            (row_width - 80.0 - 150.0 - 70.0 - 3.0 * ui.spacing().item_spacing.x).max(80.0);
        for verb in PopupVerb::ALL {
            let name = verb.name();
            ui.push_id(("popup-verb", name), |ui| {
                ui.horizontal_top(|ui| {
                    ui.add_sized([80.0, 24.0], egui::Label::new(name));
                    for (field, width) in [("key", 150.0), ("buttons", buttons_width)] {
                        ui.allocate_ui_with_layout(
                            Vec2::new(width, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                self.popup_input(ui, name, field, width);
                                self.show_field_error(ui, &format!("gamepad.popup.{name}.{field}"));
                            },
                        );
                    }
                    let reset = ui.add_sized([70.0, 24.0], egui::Button::new("Default"));
                    self.note_content(&reset);
                    record_pick_rect(ui.ctx(), &format!("popup:{name}:default"), reset.rect);
                    if reset.clicked() {
                        let path = format!("gamepad.popup.{name}");
                        set_json_path(
                            &mut self.model,
                            &path,
                            get_path(template_model(), &path).unwrap().clone(),
                        );
                    }
                });
            });
        }
    }

    fn popup_input(&mut self, ui: &mut Ui, verb: &str, field: &str, width: f32) {
        let path = format!("gamepad.popup.{verb}.{field}");
        let value = get_path(&self.model, &path).cloned().unwrap_or(Value::Null);
        // Preserve typed spacing while editing. Undo, reload, and Default
        // replace the draft when the model value differs from its last write.
        let id = ui.make_persistent_id(&path);
        let mut draft: (Value, String) = ui
            .ctx()
            .data_mut(|data| data.get_temp(id))
            .unwrap_or_else(|| (value.clone(), display_value(&value)));
        if draft.0 != value {
            draft = (value.clone(), display_value(&value));
        }
        let response = ui.add(
            egui::TextEdit::singleline(&mut draft.1)
                .id(id)
                .desired_width(width),
        );
        let response = response.on_hover_text(i18n::hover_for(Some(&path), field).unwrap_or(field));
        self.note_content(&response);
        record_pick_rect(ui.ctx(), &format!("popup:{verb}:{field}"), response.rect);
        if field == "key" {
            self.text_stops.push((
                self.content_focus.len() - 1,
                crate::osk::OskTarget::Model(path.clone()),
            ));
        }
        if response.changed() {
            let value = if field == "buttons" {
                json!(draft.1.split(',').map(str::trim).collect::<Vec<_>>())
            } else {
                json!(draft.1)
            };
            set_json_path(&mut self.model, &path, value.clone());
            draft.0 = value;
        }
        ui.ctx().data_mut(|data| data.insert_temp(id, draft));
    }
}
