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

/// Whether a new modset held on `input` passes the daemon validator.
pub(super) fn new_candidate(sets: &[GamepadModsetConfig], input: &str) -> Result<(), String> {
    let mut candidate = sets.to_vec();
    candidate.push(GamepadModsetConfig {
        name: String::new(),
        activator: vec![input.to_string()],
        bindings: Default::default(),
    });
    let before = validate_modsets(sets);
    match validate_modsets(&candidate)
        .into_iter()
        .find(|error| !before.contains(error))
    {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn model_sets(model: &Value) -> Vec<GamepadModsetConfig> {
    serde_json::from_value(model["gamepad"]["navi"]["modset"].clone()).unwrap_or_default()
}

/// Every input a modset may hold, plus hand-written ones already in `held`.
fn activator_inputs(held: &[String]) -> Vec<String> {
    let mut inputs = BUTTONS
        .iter()
        .map(|(code, _)| (*code).to_string())
        .chain(MODSET_AXES.iter().map(|code| (*code).to_string()))
        .collect::<Vec<_>>();
    for input in held {
        let parsed = niri_xmb::config::gamepad_modset_input(input).ok();
        if !inputs
            .iter()
            .any(|option| matches_input(option, input, parsed))
        {
            inputs.push(input.clone());
        }
    }
    inputs
}

impl StudioApp {
    /// "Hold" and one chip per input the daemon accepts here, plus the held
    /// one. Taken inputs stay off the row. Returns the clicked input.
    fn activator_chips(
        &mut self,
        ui: &mut Ui,
        pick_prefix: &str,
        held: &[String],
        candidate: impl Fn(&str) -> Result<(), String>,
    ) -> Option<String> {
        let caption = ui
            .label(RichText::new(i18n::label_for_key("ui.modset.hold", "Hold")).color(TEXT_MUTED));
        crate::focus::mark_row(ui, caption.rect, "Hold");
        let mut clicked = None;
        for input in activator_inputs(held) {
            let parsed = niri_xmb::config::gamepad_modset_input(&input).ok();
            let selected = held
                .iter()
                .any(|existing| matches_input(existing, &input, parsed));
            if !selected && candidate(&input).is_err() {
                continue;
            }
            let response = chip_button(ui, &xhb::input_label(self.template, &input), selected);
            self.note_content(&response);
            // Add Modset rings its first choice.
            if pick_prefix == "modset:new" && std::mem::take(&mut self.buttons.row_focus_pending) {
                self.focus.sync(response.id);
            }
            record_pick_rect(ui.ctx(), &format!("{pick_prefix}:{input}"), response.rect);
            if response.clicked() {
                clicked = Some(input.clone());
            }
        }
        clicked
    }

    /// The modset row's Hold chips: the lit chip is the button that holds
    /// this modset; another chip moves the modset to that button.
    pub(super) fn modset_activator_field(&mut self, ui: &mut Ui, index: usize) {
        let path = format!("gamepad.navi.modset.{index}.activator");
        let sets = model_sets(&self.model);
        let Some(set) = sets.get(index) else {
            return;
        };
        let held = set.activator.clone();
        let picked = self.activator_chips(ui, "modset:activator", &held, |input| {
            select_candidate(&sets, index, input).map(|_| ())
        });
        // A click on the lone selected chip keeps the activator as it is.
        let already = held.len() == 1 && picked.as_deref() == held.first().map(String::as_str);
        if let Some(input) = picked
            && !already
            && let Ok(value) = select_candidate(&sets, index, &input)
        {
            set_json_path(&mut self.model, &path, json!(value));
        }
    }

    /// Add Modset: pick the button to hold, and the modset is created on it
    /// and selected.
    pub(super) fn new_modset_row(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new(i18n::label_for_key("ui.modset.new", "New Modset"))
                .color(TEXT)
                .strong(),
        );
        let sets = model_sets(&self.model);
        let picked =
            self.activator_chips(ui, "modset:new", &[], |input| new_candidate(&sets, input));
        ui.add_space(8.0);
        let cancel = ui.button(i18n::label_for_key("ui.modset.cancel_add", "Cancel"));
        self.note_content(&cancel);
        record_pick_rect(ui.ctx(), "modset:cancel-add", cancel.rect);
        if cancel.clicked() {
            self.buttons.adding_modset = false;
        }
        if let Some(input) = picked {
            let index = modset_count(&self.model);
            if let Some(list) = self.model["gamepad"]["navi"]["modset"].as_array_mut() {
                list.push(json!({"activator": [input], "bindings": {}}));
                self.buttons.situation = Situation::Set(index);
                self.buttons.adding_modset = false;
                self.buttons.close_dock();
            }
        }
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
    fn new_modset_offers_free_inputs_and_explains_taken_ones() {
        let sets = niri_xmb::config::default_modsets();
        assert!(new_candidate(&sets, "BTN_THUMBL").is_ok());
        assert!(new_candidate(&sets, "BTN_THUMBR").is_ok());
        let taken = &sets[0].activator[0];
        assert!(
            new_candidate(&sets, taken)
                .unwrap_err()
                .contains("must be unique")
        );
        // A button bound inside another modset cannot become a mod button.
        let bound = sets[0].bindings.keys().next().expect("default binding");
        assert!(
            new_candidate(&sets, bound)
                .unwrap_err()
                .contains("mod buttons keep their Base tap")
        );
        assert!(new_candidate(&sets, "ABS_X").is_err());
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
