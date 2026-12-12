//! Eight popup verbs, with keyboard and pad inputs edited together.
use super::diff::{ChangeKind, DefaultChange};
use super::*;
use niri_xmb::config::{PopupConfirmButton, PopupVerb, popup_button_map};

// Read-only button inspectors use the same resolver as the daemon. Popup
// assignments themselves are edited by verb, never by the desktop picker.
pub(super) fn action_for_button(gamepad: &Value, code: &str) -> Option<String> {
    let table = serde_json::from_value(gamepad["popup"].clone()).ok()?;
    let confirm_button: PopupConfirmButton =
        serde_json::from_value(gamepad["popup_confirm_button"].clone()).ok()?;
    let code = niri_xmb::config::gamepad_button_code(code).ok()?;
    let verb = popup_button_map(&table, confirm_button)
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
    let path = "gamepad.popup_confirm_button";
    let now = get_path(model, path).unwrap_or(&Value::Null);
    let was = get_path(template_model(), path).unwrap();
    if now != was {
        changes.push(DefaultChange {
            kind: ChangeKind::PopupConfirmButton,
            code: String::new(),
            label: "Popup Confirm Button".into(),
            current: display_value(now),
            default: display_value(was),
        });
    }
    for verb in PopupVerb::ALL {
        for field in ["keys", "buttons"] {
            let path = format!("gamepad.popup.{}.{field}", verb.name());
            let now = get_path(model, &path).unwrap_or(&Value::Null);
            let was = get_path(template_model(), &path).unwrap();
            if now != was {
                changes.push(DefaultChange {
                    kind: ChangeKind::Popup(field.into()),
                    code: verb.name().into(),
                    label: format!(
                        "{} · Popup {}",
                        crate::widgets::segmented_option_label(verb.name()),
                        crate::widgets::segmented_option_label(field)
                    ),
                    current: display_value(now),
                    default: display_value(was),
                });
            }
        }
    }
    changes
}

pub(crate) fn display_value(value: &Value) -> String {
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

pub(crate) fn input_list(text: &str) -> Value {
    if text.trim().is_empty() {
        json!([])
    } else {
        json!(text.split(',').map(str::trim).collect::<Vec<_>>())
    }
}

impl StudioApp {
    pub(crate) fn popup_verbs_editor(&mut self, ui: &mut Ui) {
        begin_page_rects(ui.ctx());
        self.segmented_field(
            ui,
            "gamepad.popup_confirm_button",
            "Confirm Button",
            &["cross", "circle"],
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new("Comma-separated keys and buttons; auto follows Confirm")
                .size(11.0)
                .color(TEXT_MUTED),
        );
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);
        let spacing = ui.spacing().item_spacing.x;
        let row_width = ui
            .available_width()
            .min(ui.clip_rect().right() - ui.cursor().left() - 12.0);
        let usable = (row_width - 80.0 - 70.0 - 3.0 * spacing).max(160.0);
        let keys_width = (usable * 0.42).clamp(130.0, 300.0);
        let buttons_width = (usable - keys_width).max(80.0);
        ui.horizontal(|ui| {
            for (width, heading) in [
                (80.0, "Verb"),
                (
                    keys_width,
                    i18n::label_for_path("gamepad.popup.*.keys", "Keyboard Keys"),
                ),
                (
                    buttons_width,
                    i18n::label_for_path("gamepad.popup.*.buttons", "Gamepad Buttons"),
                ),
            ] {
                ui.allocate_ui_with_layout(
                    Vec2::new(width, 18.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(width);
                        ui.label(RichText::new(heading).size(10.5).strong().color(TEXT_DIM));
                    },
                );
            }
        });
        ui.add_space(2.0);
        for verb in PopupVerb::ALL {
            let name = verb.name();
            let label = crate::widgets::segmented_option_label(name);
            ui.push_id(("popup-verb", name), |ui| {
                // Each verb row is a Group: keys, buttons, Reset.
                let key = format!("popup-inputs-{name}");
                crate::sections::list::row_group(ui, &key, &label, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(80.0, 24.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_min_width(80.0);
                                ui.label(&label);
                            },
                        );
                        for (field, width) in [("keys", keys_width), ("buttons", buttons_width)] {
                            ui.allocate_ui_with_layout(
                                Vec2::new(width, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    self.popup_input(ui, name, field, width);
                                    let path = format!("gamepad.popup.{name}.{field}");
                                    self.show_field_error(ui, &path);
                                    if field == "keys" {
                                        self.studio_key_warning(ui, &path);
                                    }
                                },
                            );
                        }
                        let reset = ui.add_sized([70.0, 24.0], egui::Button::new("Reset"));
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
                    })
                });
            });
            ui.add_space(2.0);
        }
    }

    /// Non-blocking note for keys the popup reads but the studio cannot:
    /// the studio only sees what egui reports, which has no keypad keys.
    fn studio_key_warning(&self, ui: &mut Ui, path: &str) {
        let unreadable =
            crate::verbs::unreadable_keys(get_path(&self.model, path).unwrap_or(&Value::Null));
        if !unreadable.is_empty() {
            crate::widgets::warn_hover(
                ui,
                self.content_focus
                    .last()
                    .map_or(ui.min_rect(), |(_, rect)| *rect),
                format!(
                    "The studio cannot read {}; the popup still uses it.",
                    unreadable.join(", ")
                ),
            );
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
        let response = match i18n::hover_for(Some(&path), field) {
            Some(hover) => response.on_hover_text(hover),
            None => response,
        };
        self.note_content(&response);
        record_pick_rect(ui.ctx(), &format!("popup:{verb}:{field}"), response.rect);
        self.text_stops.push((
            self.content_focus.len() - 1,
            crate::osk::OskTarget::PopupInputs(path.clone()),
        ));
        if response.changed() {
            let value = input_list(&draft.1);
            set_json_path(&mut self.model, &path, value.clone());
            draft.0 = value;
        }
        ui.ctx().data_mut(|data| data.insert_temp(id, draft));
    }
}
