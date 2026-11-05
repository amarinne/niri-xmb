//! Activator chips use the daemon validator for every proposed selection.
use super::*;
use niri_xmb::config::{GamepadModsetConfig, validate_modsets};

pub(super) fn toggle_candidate(
    sets: &[GamepadModsetConfig],
    index: usize,
    input: &str,
) -> Result<Vec<String>, String> {
    let mut candidate = sets.to_vec();
    let inputs = &mut candidate[index].activator;
    let parsed = niri_xmb::config::gamepad_modset_input(input).ok();
    if let Some(position) = inputs.iter().position(|existing| {
        existing == input || niri_xmb::config::gamepad_modset_input(existing).ok() == parsed
    }) {
        inputs.remove(position);
    } else {
        inputs.push(input.to_string());
    }
    // Unrelated name or binding errors must not prevent repairing an activator.
    let before = validate_modsets(sets);
    let prefix = format!("gamepad.navi.modset[{index}].activator");
    if let Some(error) = validate_modsets(&candidate)
        .into_iter()
        .find(|error| error.starts_with(&prefix) || !before.contains(error))
    {
        return Err(error);
    }
    Ok(candidate[index].activator.clone())
}

impl StudioApp {
    pub(super) fn modset_activator_field(&mut self, ui: &mut Ui, index: usize) {
        let path = format!("gamepad.navi.modset.{index}.activator");
        let sets: Vec<GamepadModsetConfig> =
            serde_json::from_value(self.model["gamepad"]["navi"]["modset"].clone())
                .unwrap_or_default();
        let Some(set) = sets.get(index) else {
            return;
        };
        let mut inputs = BUTTONS
            .iter()
            .map(|(code, _)| (*code).to_string())
            .chain(MODSET_AXES.iter().map(|code| (*code).to_string()))
            .collect::<Vec<_>>();
        // Keep hand-written evdev inputs visible and removable too.
        for input in &set.activator {
            if !inputs.iter().any(|option| {
                option == input
                    || niri_xmb::config::gamepad_modset_input(input).is_ok_and(|parsed| {
                        niri_xmb::config::gamepad_modset_input(option).ok() == Some(parsed)
                    })
            }) {
                inputs.push(input.clone());
            }
        }
        let mut blocked = None;
        crate::widgets::field_row_path(ui, Some(&path), "Activator inputs", |ui| {
            ui.horizontal_wrapped(|ui| {
                for input in inputs {
                    let parsed = niri_xmb::config::gamepad_modset_input(&input).ok();
                    let selected = set.activator.iter().any(|existing| {
                        existing == &input
                            || parsed.is_some()
                                && niri_xmb::config::gamepad_modset_input(existing).ok() == parsed
                    });
                    let candidate = toggle_candidate(&sets, index, &input);
                    let response = ui.add_enabled(
                        candidate.is_ok(),
                        egui::Button::new(xhb::input_label(self.template, &input))
                            .selected(selected),
                    );
                    if candidate.is_ok() {
                        self.note_content(&response);
                    }
                    record_pick_rect(
                        ui.ctx(),
                        &format!("modset:activator:{input}"),
                        response.rect,
                    );
                    if response.clicked()
                        && let Ok(value) = &candidate
                    {
                        set_json_path(&mut self.model, &path, json!(value));
                    }
                    match candidate {
                        Ok(_) => {
                            response.on_hover_text(&input);
                        }
                        Err(error) => {
                            if response.contains_pointer() {
                                blocked = Some(error.clone());
                            }
                            response.on_disabled_hover_text(error);
                        }
                    }
                }
            });
            false
        });
        if let Some(error) = blocked {
            ui.label(RichText::new(error).size(10.).color(WARN));
        }
        self.show_field_error(ui, &path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_prevents_empty_duplicate_and_overfull_activators_with_daemon_errors() {
        let sets = vec![
            GamepadModsetConfig {
                name: "One".into(),
                activator: vec!["BTN_TL".into()],
                bindings: Default::default(),
            },
            GamepadModsetConfig {
                name: "Two".into(),
                activator: vec!["BTN_TL".into(), "ABS_Z".into()],
                bindings: Default::default(),
            },
        ];
        assert_eq!(
            toggle_candidate(&sets, 0, "BTN_TL").unwrap_err(),
            "gamepad.navi.modset[0].activator must contain 1 to 4 distinct buttons or trigger axes"
        );
        assert_eq!(
            toggle_candidate(&sets, 0, "ABS_Z").unwrap_err(),
            "gamepad.navi.modset[1].activator must be unique regardless of button order"
        );
        assert!(
            toggle_candidate(&sets, 0, "ABS_X")
                .unwrap_err()
                .contains("only ABS_Z and ABS_RZ can be held")
        );
        assert_eq!(
            toggle_candidate(&sets, 0, "BTN_TR").unwrap(),
            ["BTN_TL", "BTN_TR"]
        );
        let mut four = sets.clone();
        four[0].activator = vec!["BTN_TL", "BTN_TR", "ABS_Z", "ABS_RZ"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert!(
            toggle_candidate(&four, 0, "BTN_SOUTH")
                .unwrap_err()
                .contains("1 to 4")
        );
    }

    #[test]
    fn picker_prevents_mod_button_bindings_in_another_layer() {
        let mut sets = niri_xmb::config::default_modsets();
        sets[0]
            .bindings
            .insert("BTN_SOUTH".into(), "pointer.left".into());
        assert!(
            toggle_candidate(&sets, 1, "BTN_SOUTH")
                .unwrap_err()
                .contains("mod buttons keep their Base tap")
        );
    }
}
