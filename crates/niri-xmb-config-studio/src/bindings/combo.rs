//! The press-together combo dock: First/Second menus with arrow cycling,
//! a draft that survives across frames, and Apply/Cancel/Clear.

use super::*;

impl StudioApp {
    pub(super) fn dock_combo(&mut self, ui: &mut Ui, kind: ComboKind, embedded: bool) {
        let other = codes(combo_value(&self.model["gamepad"], kind.other()));
        // Seed the draft from the model when the dock target changes; picks
        // and arrow cycles edit the draft across frames, Apply writes it
        // back. A stale draft survives external model edits like any draft.
        let keep = matches!(&self.buttons.combo_draft, Some(draft) if draft.kind == kind);
        if !keep {
            self.buttons.combo_draft = Some(ComboDraft {
                kind,
                first: draft_first(&self.model, kind),
                second: draft_second(&self.model, kind),
            });
        }
        let (mut first, mut second) = self
            .buttons
            .combo_draft
            .as_ref()
            .map(|draft| (draft.first.clone(), draft.second.clone()))
            .unwrap_or_default();
        let mut close = false;
        let mut clear = false;
        let mut apply = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(kind.label()).size(12.0).strong());
            if !embedded {
                ui.label(
                    RichText::new("Press Both Together")
                        .size(10.0)
                        .color(TEXT_MUTED),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close_button = ui.small_button("Close");
                    self.note_content(&close_button);
                    if close_button.clicked() {
                        close = true;
                    }
                });
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("First").size(10.5).color(TEXT_MUTED));
            let current = first.clone();
            let partner = second.clone();
            let other_ids = button_identity_set(&other);
            let blocked = |candidate: &str| {
                !partner.is_empty() && button_identity_set([candidate, &partner]) == other_ids
            };
            let step = combo_arrow_step(ui, ("combo-button", "first"));
            if step != 0
                && let Some(code) = combo_cycle(&current, step as isize, &blocked)
            {
                first = code.to_string();
            }
            let (picked, response) =
                combo_button_menu(ui, self.template, "first", &current, blocked);
            self.note_content(&response);
            record_pick_rect(ui.ctx(), "combo:first", response.rect);
            if let Some(code) = picked {
                first = code.to_string();
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Second").size(10.5).color(TEXT_MUTED));
            let current = second.clone();
            let partner = first.clone();
            let other_ids = button_identity_set(&other);
            let blocked = |candidate: &str| {
                !partner.is_empty() && button_identity_set([candidate, &partner]) == other_ids
            };
            let step = combo_arrow_step(ui, ("combo-button", "second"));
            if step != 0
                && let Some(code) = combo_cycle(&current, step as isize, &blocked)
            {
                second = code.to_string();
            }
            let (picked, response) =
                combo_button_menu(ui, self.template, "second", &current, blocked);
            self.note_content(&response);
            record_pick_rect(ui.ctx(), "combo:second", response.rect);
            if let Some(code) = picked {
                second = code.to_string();
            }
        });
        let error = combo_draft_error(&first, &second, &other);
        if let Some(error) = &error {
            crate::widgets::warn_hover(
                ui,
                self.content_focus
                    .last()
                    .map_or(ui.min_rect(), |(_, rect)| *rect),
                error,
            );
        }
        ui.horizontal(|ui| {
            let apply_button = ui.add_enabled(error.is_none(), egui::Button::new("Apply"));
            self.note_content(&apply_button);
            record_pick_rect(ui.ctx(), "combo:apply", apply_button.rect);
            if apply_button.clicked() {
                apply = true;
            }
            let clear_button = ui.small_button("Clear");
            self.note_content(&clear_button);
            record_pick_rect(ui.ctx(), "combo:clear", clear_button.rect);
            if clear_button.clicked() {
                clear = true;
            }
            if embedded {
                let cancel_button = ui.small_button("Cancel");
                self.note_content(&cancel_button);
                if cancel_button.clicked() {
                    close = true;
                }
            }
        });
        if clear {
            set_json_path(&mut self.model, kind.path(), json!([]));
            self.buttons.combo_draft = None;
            self.buttons.close_dock();
        } else if apply {
            set_json_path(&mut self.model, kind.path(), json!([first, second]));
            self.buttons.combo_draft = None;
            self.buttons.close_dock();
        } else if close {
            self.buttons.combo_draft = None;
            self.buttons.close_dock();
        } else if let Some(draft) = self.buttons.combo_draft.as_mut() {
            draft.first = first;
            draft.second = second;
        }
    }
}

/// One combo slot from the model: the combo-dock draft seed.
fn draft_slot(model: &Value, kind: ComboKind, index: usize) -> String {
    combo_value(&model["gamepad"], kind)
        .as_array()
        .and_then(|codes| codes.get(index))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn draft_first(model: &Value, kind: ComboKind) -> String {
    draft_slot(model, kind, 0)
}

fn draft_second(model: &Value, kind: ComboKind) -> String {
    draft_slot(model, kind, 1)
}

/// Next unblocked button code after `current` in `BUTTONS` order.
/// Empty `current` starts before the first entry, so stepping always lands
/// on a real candidate. Returns `None` when every entry is blocked.
fn combo_cycle(current: &str, step: isize, blocked: &dyn Fn(&str) -> bool) -> Option<&'static str> {
    let len = BUTTONS.len() as isize;
    if len == 0 {
        return None;
    }
    let start = BUTTONS
        .iter()
        .position(|(code, _)| same_button_identity(code, current))
        .map_or(if step > 0 { -1 } else { 0 }, |index| index as isize);
    for offset in 1..=len {
        let index = (start + step * offset).rem_euclid(len) as usize;
        let code = BUTTONS[index].0;
        if !blocked(code) {
            return Some(code);
        }
    }
    None
}

fn combo_code_text(template: Template, code: &str) -> String {
    match combo_face_label(template, code) {
        "?" => code.to_string(),
        face => face.to_string(),
    }
}

fn combo_button_menu(
    ui: &mut Ui,
    template: Template,
    which: &'static str,
    current: &str,
    blocked: impl Fn(&str) -> bool,
) -> (Option<&'static str>, egui::Response) {
    let mut picked = None;
    // Stable salt per slot: the old salt carried `current`, so every arrow
    // cycle rebuilt the button id and dropped native focus mid-edit.
    let menu = ComboBox::from_id_salt(("combo-button", which))
        .width(180.0)
        .selected_text(RichText::new(combo_code_text(template, current)).size(10.5))
        .show_ui(ui, |ui| {
            for (code, label) in BUTTONS {
                if blocked(code) {
                    let response = ui.add_enabled(false, egui::Button::new(*label));
                    if response.contains_pointer() {
                        crate::widgets::warn_hover(
                            ui,
                            response.rect,
                            "The other combo already uses this pair",
                        );
                    }
                } else if ui
                    .selectable_label(*code == current, RichText::new(*label).size(10.5))
                    .clicked()
                {
                    picked = Some(*code);
                    ui.close();
                }
            }
        });
    (picked, menu.response)
}
