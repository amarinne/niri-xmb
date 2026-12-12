//! Activator chips use the daemon validator for every proposed selection.
use super::*;
use niri_xmb::config::{GamepadModsetConfig, validate_modsets};

fn matches_input(
    existing: &str,
    input: &str,
    parsed: Option<niri_xmb::config::GamepadModsetInput>,
) -> bool {
    existing == input
        || (parsed.is_some() && niri_xmb::config::gamepad_modset_input(existing).ok() == parsed)
}

pub(super) fn select_candidate(
    sets: &[GamepadModsetConfig],
    index: usize,
    input: &str,
) -> Result<Vec<String>, String> {
    let mut candidate = sets.to_vec();
    candidate[index].activator = vec![input.to_string()];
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
        // Keep hand-written evdev inputs visible and replaceable too.
        for input in &set.activator {
            let parsed = niri_xmb::config::gamepad_modset_input(input).ok();
            if !inputs
                .iter()
                .any(|option| matches_input(option, input, parsed))
            {
                inputs.push(input.clone());
            }
        }
        crate::widgets::field_row_path(ui, Some(&path), "Activator", |ui| {
            ui.horizontal_wrapped(|ui| {
                for input in inputs {
                    let parsed = niri_xmb::config::gamepad_modset_input(&input).ok();
                    let selected = set
                        .activator
                        .iter()
                        .any(|existing| matches_input(existing, &input, parsed));
                    let already_selected = set.activator.len() == 1 && selected;
                    let candidate = select_candidate(&sets, index, &input);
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
                        && !already_selected
                        && let Ok(value) = &candidate
                    {
                        set_json_path(&mut self.model, &path, json!(value));
                    }
                    if let Err(error) = candidate
                        && response.contains_pointer()
                    {
                        crate::widgets::warn_hover(ui, response.rect, error);
                    }
                }
            });
            false
        });
        self.show_field_error(ui, &path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_replaces_activator_and_validates_against_daemon_rules() {
        let sets = vec![
            GamepadModsetConfig {
                name: "One".into(),
                activator: vec!["BTN_TL".into()],
                bindings: Default::default(),
            },
            GamepadModsetConfig {
                name: "Two".into(),
                activator: vec!["ABS_Z".into()],
                bindings: Default::default(),
            },
        ];
        // Clicking the already-selected chip is valid (no error, keeps single activator).
        assert_eq!(select_candidate(&sets, 0, "BTN_TL").unwrap(), ["BTN_TL"]);
        // Selecting another free button replaces the activator cleanly.
        assert_eq!(select_candidate(&sets, 0, "BTN_TR").unwrap(), ["BTN_TR"]);
        assert_eq!(select_candidate(&sets, 0, "ABS_RZ").unwrap(), ["ABS_RZ"]);
        // Selecting an activator already used by another modset is rejected.
        assert_eq!(
            select_candidate(&sets, 0, "ABS_Z").unwrap_err(),
            "gamepad.navi.modset[1].activator must be unique"
        );
        // Non-trigger axes are rejected with the daemon's error wording.
        assert!(
            select_candidate(&sets, 0, "ABS_X")
                .unwrap_err()
                .contains("only ABS_Z and ABS_RZ can be held")
        );
        // Selecting one chip repairs a hand-written multi-activator entry.
        let mut broken = sets.clone();
        broken[0].activator = vec!["BTN_TL".into(), "BTN_TR".into()];
        assert_eq!(select_candidate(&broken, 0, "BTN_TL").unwrap(), ["BTN_TL"]);
    }

    #[test]
    fn picker_prevents_mod_button_bindings_in_another_layer() {
        let mut sets = niri_xmb::config::default_modsets();
        sets[0]
            .bindings
            .insert("BTN_SOUTH".into(), "pointer.left".into());
        assert!(
            select_candidate(&sets, 1, "BTN_SOUTH")
                .unwrap_err()
                .contains("mod buttons keep their Base tap")
        );
    }
}
