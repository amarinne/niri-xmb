//! Macro editor: one card per macro, key pickers, 10 ms delay steps, and
//! daemon-backed limits. Add actions only commit when the whole profile still
//! encodes.

use crate::flydigi::fields::{key_combo, key_combo_row, ms_row, note_stop};
use crate::flydigi::labels::macro_trigger_label;
use crate::flydigi::{ContentStops, Page, SECTION_MACROS, t};
use crate::sections::list;
use crate::widgets::{combo_arrow_step, section_card_keyed};
use crate::{TEXT_DIM, TEXT_MUTED, card_frame};
use eframe::egui;
use egui::{ComboBox, RichText};
use niri_xmb::flydigi::config::{MACRO_LIMIT, Macro, MacroStep};

impl Page {
    pub(super) fn macros_card(&mut self, ui: &mut egui::Ui) {
        let validation = self.derived.validation.clone();
        let Some(config) = self.config.as_mut() else {
            return;
        };
        let stops = &mut self.content_stops;
        section_card_keyed(
            ui,
            SECTION_MACROS,
            t("ui.flydigi.section.macros", "Macros"),
            |ui| {
                let mut error = validation.filter(|error| error.contains("macro"));
                let mut remove_macro = None;
                let mut remove_step = None;
                let mut add_step = None;
                for index in 0..config.macros.len() {
                    let macro_ = &mut config.macros[index];
                    let macro_key = format!("flydigi.macro.{index}");
                    let title = format!("{} {}", t("ui.flydigi.macro", "Macro"), index + 1);
                    list::row_group(ui, &macro_key, &title, |ui| {
                        card_frame()
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(t("ui.flydigi.macro_button", "Button"))
                                            .size(10.0)
                                            .color(TEXT_MUTED),
                                    );
                                    key_combo(
                                        stops,
                                        ui,
                                        ("macro-button", index),
                                        &mut macro_.button,
                                    );
                                    macro_trigger_picker(
                                        stops,
                                        ui,
                                        index,
                                        &mut macro_.trigger_type,
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            list::delete_button(ui, stops, &macro_key);
                                        },
                                    );
                                });
                                if list::delete_confirm(
                                    ui,
                                    stops,
                                    &macro_key,
                                    t("ui.flydigi.delete_macro", "Delete Macro?"),
                                ) {
                                    remove_macro = Some(index);
                                }
                                ui.add_space(3.0);
                                for (step_index, step) in macro_.steps.iter_mut().enumerate() {
                                    let step_key = format!("{macro_key}.step.{step_index}");
                                    let step_title = format!(
                                        "{} {}",
                                        t("ui.flydigi.macro_step", "Step"),
                                        step_index + 1
                                    );
                                    list::row_group(ui, &step_key, &step_title, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            list::delete_button(ui, stops, &step_key);
                                        });
                                        if list::delete_confirm(
                                            ui,
                                            stops,
                                            &step_key,
                                            t("ui.flydigi.delete_step", "Delete Step?"),
                                        ) {
                                            remove_step = Some((index, step_index));
                                        }
                                        ms_row(
                                            stops,
                                            ui,
                                            t("ui.flydigi.macro_time", "Delay"),
                                            &mut step.time_ms,
                                        );
                                        key_combo_row(
                                            stops,
                                            ui,
                                            ("macro-step-key", index, step_index),
                                            t("ui.flydigi.macro_key", "Key"),
                                            &mut step.button,
                                        );
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(t("ui.flydigi.macro_state", "State"))
                                                    .size(10.5)
                                                    .color(TEXT_MUTED),
                                            );
                                            let mut pressed = step.state != 0;
                                            let press = ui.selectable_value(
                                                &mut pressed,
                                                true,
                                                t("ui.flydigi.press", "Press"),
                                            );
                                            note_stop(stops, &press);
                                            let mut changed = press.changed();
                                            let release = ui.selectable_value(
                                                &mut pressed,
                                                false,
                                                t("ui.flydigi.release", "Release"),
                                            );
                                            note_stop(stops, &release);
                                            changed |= release.changed();
                                            if changed {
                                                step.state = u8::from(pressed);
                                            }
                                        });
                                    });
                                }
                                let add = ui.small_button(t("ui.flydigi.add_step", "+ Add Step"));
                                note_stop(stops, &add);
                                if add.clicked() {
                                    add_step = Some((index, macro_step_seed()));
                                }
                            });
                    });
                    ui.add_space(6.0);
                }
                if let Some(index) = remove_macro {
                    config.macros.remove(index);
                    super::fields::mark_edit(ui.ctx());
                }
                if let Some((macro_index, step_index)) = remove_step
                    && let Some(macro_) = config.macros.get_mut(macro_index)
                    && step_index < macro_.steps.len()
                {
                    macro_.steps.remove(step_index);
                    super::fields::mark_edit(ui.ctx());
                }
                if let Some((index, step)) = add_step {
                    let mut trial = config.clone();
                    if let Some(macro_) = trial.macros.get_mut(index) {
                        macro_.steps.push(step.clone());
                    }
                    match trial.to_bytes() {
                        Ok(_) => {
                            if let Some(macro_) = config.macros.get_mut(index) {
                                macro_.steps.push(step);
                                let row = format!(
                                    "flydigi.macro.{index}.step.{}",
                                    macro_.steps.len() - 1
                                );
                                list::request_focus(ui.ctx(), list::row_id(&row));
                            }
                        }
                        Err(encode_error) => error = Some(format!("{encode_error:#}")),
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    let at_limit = config.macros.len() >= MACRO_LIMIT;
                    let add = ui.add_enabled(
                        !at_limit,
                        egui::Button::new(t("ui.flydigi.add_macro", "+ Add Macro")),
                    );
                    if at_limit && add.contains_pointer() {
                        crate::widgets::warn_hover(
                            ui,
                            add.rect,
                            t("ui.flydigi.macro_limit", "Max 5 Macros Per Profile"),
                        );
                    }
                    note_stop(stops, &add);
                    if add.clicked() {
                        let mut trial = config.clone();
                        trial.macros.push(macro_seed());
                        match trial.to_bytes() {
                            Ok(_) => {
                                config.macros.push(macro_seed());
                                let row = format!("flydigi.macro.{}", config.macros.len() - 1);
                                list::request_focus(ui.ctx(), list::row_id(&row));
                            }
                            Err(encode_error) => error = Some(format!("{encode_error:#}")),
                        }
                    }
                    ui.label(
                        RichText::new(format!("{}/{}", config.macros.len(), MACRO_LIMIT))
                            .size(10.0)
                            .color(TEXT_DIM),
                    );
                });
                if let Some(error) = error {
                    crate::widgets::warn_hover(ui, ui.min_rect(), error);
                }
            },
        );
    }
}

fn macro_trigger_picker(stops: &mut ContentStops, ui: &mut egui::Ui, index: usize, value: &mut u8) {
    let before = *value;
    let current = *value;
    // Arrow cycle over the popup order before the menu renders.
    let step = combo_arrow_step(ui, ("macro-trigger", index));
    if step != 0 {
        const OPTIONS: [u8; 3] = [0, 1, 2];
        let position = OPTIONS
            .iter()
            .position(|option| *option == current)
            .map_or(if step > 0 { -1 } else { 0 }, |at| at as isize);
        *value = OPTIONS[(position + step as isize).rem_euclid(3) as usize];
    }
    let current = *value;
    let menu = ComboBox::from_id_salt(("macro-trigger", index))
        .width(96.0)
        .selected_text(macro_trigger_label(current))
        .show_ui(ui, |ui| {
            for option in 0..=2_u8 {
                if ui
                    .selectable_label(current == option, macro_trigger_label(option))
                    .clicked()
                {
                    *value = option;
                }
            }
            if current > 2 {
                ui.label(
                    RichText::new(macro_trigger_label(current))
                        .size(9.5)
                        .color(TEXT_DIM),
                );
            }
        });
    note_stop(stops, &menu.response);
    if *value != before {
        super::fields::mark_edit(ui.ctx());
    }
    ui.label(
        RichText::new(t("ui.flydigi.macro_trigger", "Trigger Type"))
            .size(9.5)
            .color(TEXT_DIM),
    );
}

fn macro_seed() -> Macro {
    Macro {
        button: 18,
        trigger_type: 1,
        steps: vec![macro_step_seed()],
    }
}

fn macro_step_seed() -> MacroStep {
    MacroStep {
        time_ms: 50,
        button: 4,
        state: 1,
    }
}
