//! Macro editor: one card per macro, key pickers, 10 ms delay steps, and
//! daemon-backed limits. Add actions only commit when the whole profile still
//! encodes.

use crate::flydigi::fields::{key_combo, key_combo_row, ms_row};
use crate::flydigi::labels::macro_trigger_label;
use crate::flydigi::{Page, SECTION_MACROS, t};
use crate::widgets::section_card_keyed;
use crate::{ERROR, TEXT, TEXT_DIM, TEXT_MUTED, card_frame};
use eframe::egui;
use egui::{ComboBox, RichText};
use niri_xmb::flydigi::config::{MACRO_LIMIT, Macro, MacroStep};

impl Page {
    pub(super) fn macros_card(&mut self, ui: &mut egui::Ui) {
        let Some(config) = self.config.as_mut() else {
            return;
        };
        section_card_keyed(
            ui,
            SECTION_MACROS,
            t("ui.flydigi.section.macros", "Macros"),
            |ui| {
                let mut error: Option<String> = config
                    .to_bytes()
                    .err()
                    .map(|error| format!("{error:#}"))
                    .filter(|error| error.contains("macro"));
                let mut remove_macro = None;
                let mut remove_step = None;
                let mut add_step = None;
                for index in 0..config.macros.len() {
                    let macro_ = &mut config.macros[index];
                    card_frame()
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        t("ui.flydigi.macro", "Macro"),
                                        index + 1
                                    ))
                                    .size(11.5)
                                    .strong()
                                    .color(TEXT),
                                );
                                ui.label(
                                    RichText::new(t("ui.flydigi.macro_button", "Button"))
                                        .size(10.0)
                                        .color(TEXT_MUTED),
                                );
                                key_combo(ui, ("macro-button", index), &mut macro_.button);
                                macro_trigger_picker(ui, index, &mut macro_.trigger_type);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .small_button(t(
                                                "ui.flydigi.remove_macro",
                                                "Remove macro",
                                            ))
                                            .clicked()
                                        {
                                            remove_macro = Some(index);
                                        }
                                    },
                                );
                            });
                            ui.add_space(3.0);
                            if macro_.steps.is_empty() {
                                ui.label(
                                    RichText::new(t("ui.flydigi.no_steps", "No steps yet."))
                                        .size(10.0)
                                        .color(TEXT_DIM),
                                );
                            }
                            for (step_index, step) in macro_.steps.iter_mut().enumerate() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} {}",
                                            t("ui.flydigi.macro_step", "Step"),
                                            step_index + 1
                                        ))
                                        .size(10.0)
                                        .color(TEXT_DIM),
                                    );
                                    if ui
                                        .small_button(t("ui.flydigi.remove_step", "Remove"))
                                        .clicked()
                                    {
                                        remove_step = Some((index, step_index));
                                    }
                                });
                                ms_row(ui, t("ui.flydigi.macro_time", "Delay"), &mut step.time_ms);
                                key_combo_row(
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
                                    let mut changed = ui
                                        .selectable_value(
                                            &mut pressed,
                                            true,
                                            t("ui.flydigi.press", "Press"),
                                        )
                                        .changed();
                                    changed |= ui
                                        .selectable_value(
                                            &mut pressed,
                                            false,
                                            t("ui.flydigi.release", "Release"),
                                        )
                                        .changed();
                                    if changed {
                                        step.state = u8::from(pressed);
                                    }
                                });
                            }
                            if ui
                                .small_button(t("ui.flydigi.add_step", "Add step"))
                                .clicked()
                            {
                                add_step = Some((index, macro_step_seed()));
                            }
                        });
                    ui.add_space(6.0);
                }
                if let Some(index) = remove_macro {
                    config.macros.remove(index);
                }
                if let Some((macro_index, step_index)) = remove_step
                    && let Some(macro_) = config.macros.get_mut(macro_index)
                    && step_index < macro_.steps.len()
                {
                    macro_.steps.remove(step_index);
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
                            }
                        }
                        Err(encode_error) => error = Some(format!("{encode_error:#}")),
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    let at_limit = config.macros.len() >= MACRO_LIMIT;
                    if ui
                        .add_enabled(
                            !at_limit,
                            egui::Button::new(t("ui.flydigi.add_macro", "Add macro")),
                        )
                        .on_disabled_hover_text(t(
                            "ui.flydigi.macro_limit",
                            "A profile can hold at most 5 macros.",
                        ))
                        .clicked()
                    {
                        let mut trial = config.clone();
                        trial.macros.push(macro_seed());
                        match trial.to_bytes() {
                            Ok(_) => config.macros.push(macro_seed()),
                            Err(encode_error) => error = Some(format!("{encode_error:#}")),
                        }
                    }
                    ui.label(
                        RichText::new(format!("{}/{}", config.macros.len(), MACRO_LIMIT))
                            .size(10.0)
                            .color(TEXT_DIM),
                    );
                    if config.macros.is_empty() {
                        ui.label(
                            RichText::new(t("ui.flydigi.no_macros", "No macros on this profile."))
                                .size(10.5)
                                .color(TEXT_MUTED),
                        );
                    }
                });
                if let Some(error) = error {
                    ui.add_space(3.0);
                    ui.add(egui::Label::new(RichText::new(error).size(10.0).color(ERROR)).wrap());
                }
            },
        );
    }
}

fn macro_trigger_picker(ui: &mut egui::Ui, index: usize, value: &mut u8) {
    let current = *value;
    ComboBox::from_id_salt(("macro-trigger", index))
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
    ui.label(
        RichText::new(t("ui.flydigi.macro_trigger", "Trigger mode"))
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
