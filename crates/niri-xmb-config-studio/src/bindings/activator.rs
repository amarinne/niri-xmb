//! A modset is a bindable modifier key. Binding it to a button, like any
//! other picker item, makes that button hold the modset and nothing else.
use super::*;
use niri_xmb::config::{GamepadModsetConfig, MODSET_MAX_COUNT, validate_modsets};

/// The picker item that creates a modset on the button it is bound to.
pub(super) const NEW_MODSET: &str = "modset.new";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModsetItem {
    New,
    Existing(usize),
}

/// A modset picker item: `modset.new` or `modset.<index>`.
pub(super) fn modset_item(action: &str) -> Option<ModsetItem> {
    match action.strip_prefix("modset.")? {
        "new" => Some(ModsetItem::New),
        index => index.parse().ok().map(ModsetItem::Existing),
    }
}

pub(super) fn modset_action(index: usize) -> String {
    format!("modset.{index}")
}

fn activator_len(model: &Value, set: usize) -> usize {
    model["gamepad"]["navi"]["modset"][set]["activator"]
        .as_array()
        .map_or(0, Vec::len)
}

/// Whether the modset is a chord: two or more modset keys held together.
pub(super) fn is_chord(model: &Value, set: usize) -> bool {
    activator_len(model, set) > 1
}

/// The single-key modset this button holds, if any. A trigger button holds
/// the modset of its pull axis too. Chords hold no button of their own.
pub(super) fn modset_key(model: &Value, code: &str) -> Option<usize> {
    (0..modset_count(model))
        .find(|set| activator_len(model, *set) == 1 && xhb::selected_activator(model, *set, code))
}

/// The activator input of a single-key modset, as stored.
fn key_input(model: &Value, set: usize) -> Option<String> {
    model["gamepad"]["navi"]["modset"][set]["activator"][0]
        .as_str()
        .map(str::to_string)
}

/// Chords that hold `input` among their keys.
fn chords_with(model: &Value, input: &str) -> Vec<usize> {
    let parsed = niri_xmb::config::gamepad_modset_input(input).ok();
    (0..modset_count(model))
        .filter(|set| is_chord(model, *set))
        .filter(|set| {
            codes(&model["gamepad"]["navi"]["modset"][*set]["activator"])
                .iter()
                .any(|member| {
                    member == input
                        || (parsed.is_some()
                            && niri_xmb::config::gamepad_modset_input(member).ok() == parsed)
                })
        })
        .collect()
}

/// The chord of exactly these two keys, in either order.
fn chord_of(model: &Value, first: &str, second: &str) -> Option<usize> {
    chords_with(model, first)
        .into_iter()
        .find(|set| activator_len(model, *set) == 2 && chords_with(model, second).contains(set))
}

/// Delete a modset and, for a key, every chord that holds it.
pub(super) fn delete_modset(model: &mut Value, set: usize) {
    let mut doomed = vec![set];
    if !is_chord(model, set)
        && let Some(input) = key_input(model, set)
    {
        doomed.extend(chords_with(model, &input));
    }
    doomed.sort_unstable();
    doomed.dedup();
    if let Some(list) = model["gamepad"]["navi"]["modset"].as_array_mut() {
        for index in doomed.into_iter().rev() {
            if index < list.len() {
                list.remove(index);
            }
        }
    }
}

/// Picker items: each modset by its label, then New Modset while there is
/// room for one.
pub(super) fn modset_items(template: Template, model: &Value) -> Vec<(String, String)> {
    let count = modset_count(model);
    // A chord is held through its keys, so it is not bound to a button.
    let mut items: Vec<_> = (0..count)
        .filter(|set| !is_chord(model, *set))
        .map(|set| (modset_action(set), xhb::layer_label(template, model, set)))
        .collect();
    if count < MODSET_MAX_COUNT {
        items.push((
            NEW_MODSET.to_string(),
            i18n::label_for_key("ui.modset.new", "New Modset").to_string(),
        ));
    }
    items
}

fn model_sets(model: &Value) -> Vec<GamepadModsetConfig> {
    serde_json::from_value(model["gamepad"]["navi"]["modset"].clone()).unwrap_or_default()
}

/// Make `code` hold a modset: a new one, or an existing one moved off its
/// old button. The button loses every other binding first, in Base and in
/// each modset. Returns the modset index; the model is unchanged on error.
pub(super) fn bind_modset(
    model: &mut Value,
    code: &str,
    item: ModsetItem,
) -> Result<usize, String> {
    match (item, modset_key(model, code)) {
        (ModsetItem::Existing(set), Some(held)) if set == held => return Ok(set),
        (_, Some(held)) => {
            return Err(format!("{code} already holds gamepad.navi.modset[{held}]"));
        }
        _ => {}
    }
    let count = modset_count(model);
    let mut next = model.clone();
    remove_matching_map_keys(&mut next, "gamepad.navi.bindings", code);
    for set in 0..count {
        remove_matching_map_keys(
            &mut next,
            &format!("gamepad.navi.modset.{set}.bindings"),
            code,
        );
    }
    let index = match item {
        ModsetItem::New if count < MODSET_MAX_COUNT => {
            let Some(list) = next["gamepad"]["navi"]["modset"].as_array_mut() else {
                return Err("gamepad.navi.modset is not a list".into());
            };
            list.push(json!({"activator": [code], "bindings": {}}));
            count
        }
        ModsetItem::New => return Err(format!("at most {MODSET_MAX_COUNT} modsets")),
        ModsetItem::Existing(set) if set < count && !is_chord(model, set) => {
            // Chords follow their key to the new button.
            if let Some(old) = key_input(model, set) {
                for chord in chords_with(model, &old) {
                    let members: Vec<Value> =
                        codes(&next["gamepad"]["navi"]["modset"][chord]["activator"])
                            .iter()
                            .map(|member| {
                                if same_button_identity(member, &old) || *member == old {
                                    json!(code)
                                } else {
                                    json!(member)
                                }
                            })
                            .collect();
                    next["gamepad"]["navi"]["modset"][chord]["activator"] = Value::Array(members);
                }
            }
            next["gamepad"]["navi"]["modset"][set]["activator"] = json!([code]);
            set
        }
        ModsetItem::Existing(set) => return Err(format!("no gamepad.navi.modset[{set}]")),
    };
    // Errors the model already had must not block this edit.
    let before = validate_modsets(&model_sets(model));
    if let Some(error) = validate_modsets(&model_sets(&next))
        .into_iter()
        .find(|error| !before.contains(error))
    {
        return Err(error);
    }
    *model = next;
    Ok(index)
}

impl StudioApp {
    /// Assign a picker item to `code`. A modset item makes the button hold
    /// that modset; any other action is refused on a button that holds one.
    pub(super) fn assign_action(&mut self, situation: &Situation, code: &str, action: String) {
        if let Some(item) = modset_item(&action) {
            if bind_modset(&mut self.model, code, item).is_ok() {
                self.buttons.delete_layer = None;
            }
            return;
        }
        apply_picker_choice(
            &mut self.model,
            situation,
            code,
            PickerChoice::Action(action),
        );
    }

    /// The dock body for a button that holds a modset: what it holds, and
    /// the way to that modset's bindings or its removal.
    pub(super) fn modset_key_card(&mut self, ui: &mut Ui, set: usize) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new(i18n::label_for_key("ui.modset.activator", "Activator"))
                    .color(TEXT_MUTED),
            );
            ui.label(
                RichText::new(xhb::layer_label(self.template, &self.model, set))
                    .color(TEXT)
                    .strong(),
            );
            let edit = ui.button(i18n::label_for_key("ui.modset.edit", "Edit Modset"));
            self.note_content(&edit);
            record_pick_rect(ui.ctx(), "dock:modset-edit", edit.rect);
            if edit.clicked() {
                self.buttons.situation = Situation::Set(set);
                self.buttons.close_dock();
                self.deselect_control();
            }
            let delete = ui.button(i18n::label_for_key("ui.modset.delete", "Delete Modset"));
            self.note_content(&delete);
            record_pick_rect(ui.ctx(), "dock:modset-delete", delete.rect);
            if delete.clicked() {
                self.buttons.situation = Situation::Set(set);
                self.buttons.delete_layer = Some(set);
                self.buttons.row_focus_pending = true;
                self.buttons.close_dock();
                self.deselect_control();
            }
        });
        self.chord_chips(ui, set);
    }

    /// Chord With: one chip per other modset key. A lit chip has its chord;
    /// a click opens that chord's layer, creating the chord first if needed.
    fn chord_chips(&mut self, ui: &mut Ui, set: usize) {
        let Some(own) = key_input(&self.model, set) else {
            return;
        };
        let others: Vec<(usize, String)> = (0..modset_count(&self.model))
            .filter(|other| *other != set && !is_chord(&self.model, *other))
            .filter_map(|other| key_input(&self.model, other).map(|input| (other, input)))
            .collect();
        if others.is_empty() {
            return;
        }
        let mut open = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
            let caption = ui.label(
                RichText::new(i18n::label_for_key("ui.modset.chord_with", "Chord With"))
                    .color(TEXT_MUTED),
            );
            crate::focus::mark_row(ui, caption.rect, "Chord With");
            for (other, input) in &others {
                let existing = chord_of(&self.model, &own, input);
                let label = xhb::layer_label(self.template, &self.model, *other);
                let chip = chip_button(ui, &label, existing.is_some());
                self.note_content(&chip);
                record_pick_rect(ui.ctx(), &format!("dock:chord:{input}"), chip.rect);
                if chip.clicked() {
                    open = Some((existing, input.clone()));
                }
            }
        });
        let Some((existing, input)) = open else {
            return;
        };
        let target = match existing {
            Some(chord) => Some(chord),
            None => add_chord(&mut self.model, &own, &input).ok(),
        };
        if let Some(chord) = target {
            self.buttons.situation = Situation::Set(chord);
            self.buttons.close_dock();
            self.deselect_control();
        }
    }
}

/// Add the chord of two modset keys. Returns its index; the model is
/// unchanged on error.
pub(super) fn add_chord(model: &mut Value, first: &str, second: &str) -> Result<usize, String> {
    let count = modset_count(model);
    if count >= MODSET_MAX_COUNT {
        return Err(format!("at most {MODSET_MAX_COUNT} modsets"));
    }
    let mut next = model.clone();
    let Some(list) = next["gamepad"]["navi"]["modset"].as_array_mut() else {
        return Err("gamepad.navi.modset is not a list".into());
    };
    list.push(json!({"activator": [first, second], "bindings": {}}));
    let before = validate_modsets(&model_sets(model));
    if let Some(error) = validate_modsets(&model_sets(&next))
        .into_iter()
        .find(|error| !before.contains(error))
    {
        return Err(error);
    }
    *model = next;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bindings(model: &Value, path: &str) -> Value {
        get_path(model, path).cloned().unwrap_or(Value::Null)
    }

    #[test]
    fn binding_a_new_modset_clears_the_button_everywhere() {
        let mut model = template_model().clone();
        set_map_value(&mut model, "gamepad.navi.bindings", "BTN_THUMBL", "key.esc");
        set_map_value(
            &mut model,
            "gamepad.navi.modset.0.bindings",
            "BTN_THUMBL",
            "key.a",
        );
        let index = bind_modset(&mut model, "BTN_THUMBL", ModsetItem::New).unwrap();
        assert_eq!(index, 2);
        assert_eq!(
            model["gamepad"]["navi"]["modset"][2]["activator"],
            json!(["BTN_THUMBL"])
        );
        assert!(bindings(&model, "gamepad.navi.bindings.BTN_THUMBL").is_null());
        assert!(bindings(&model, "gamepad.navi.modset.0.bindings.BTN_THUMBL").is_null());
        assert_eq!(modset_key(&model, "BTN_THUMBL"), Some(2));
        let sets = model_sets(&model);
        assert!(
            validate_modsets(&sets).is_empty(),
            "{:?}",
            validate_modsets(&sets)
        );
    }

    #[test]
    fn binding_an_existing_modset_moves_it_and_frees_the_old_button() {
        let mut model = template_model().clone();
        assert_eq!(modset_key(&model, "BTN_TL"), Some(0));
        assert_eq!(
            bind_modset(&mut model, "BTN_THUMBR", ModsetItem::Existing(0)),
            Ok(0)
        );
        assert_eq!(modset_key(&model, "BTN_TL"), None);
        assert_eq!(modset_key(&model, "BTN_THUMBR"), Some(0));
        // Its own bindings stay with it.
        assert!(
            model["gamepad"]["navi"]["modset"][0]["bindings"]
                .as_object()
                .is_some_and(|map| !map.is_empty())
        );
        // Binding it again to the same button is a no-op.
        assert_eq!(
            bind_modset(&mut model, "BTN_THUMBR", ModsetItem::Existing(0)),
            Ok(0)
        );
    }

    #[test]
    fn a_button_holding_a_modset_takes_no_other_modset_or_action() {
        let mut model = template_model().clone();
        let before = model.clone();
        assert!(bind_modset(&mut model, "BTN_TL", ModsetItem::New).is_err());
        assert!(bind_modset(&mut model, "BTN_TL", ModsetItem::Existing(1)).is_err());
        assert_eq!(model, before, "a refused bind leaves the model alone");
        apply_picker_choice(
            &mut model,
            &Situation::Desktop,
            "BTN_TL",
            PickerChoice::Action("key.esc".into()),
        );
        assert_eq!(model, before, "a plain action never lands on a modset key");
    }

    #[test]
    fn chords_join_existing_keys_follow_a_moved_key_and_go_with_a_deleted_one() {
        let mut model = template_model().clone();
        let chord = add_chord(&mut model, "BTN_TL", "BTN_TR").unwrap();
        assert!(is_chord(&model, chord));
        assert_eq!(chord_of(&model, "BTN_TR", "BTN_TL"), Some(chord));
        // A chord holds no button of its own and is not a picker item.
        assert_eq!(modset_key(&model, "BTN_TL"), Some(0));
        assert!(
            !modset_items(Template::Xbox, &model)
                .iter()
                .any(|(action, _)| *action == modset_action(chord))
        );
        assert!(bind_modset(&mut model, "BTN_SOUTH", ModsetItem::Existing(chord)).is_err());
        // Only modset keys can join a chord.
        assert!(add_chord(&mut model, "BTN_TL", "BTN_SOUTH").is_err());
        // Moving LB's modset to L3 carries the chord along.
        bind_modset(&mut model, "BTN_THUMBL", ModsetItem::Existing(0)).unwrap();
        assert_eq!(
            model["gamepad"]["navi"]["modset"][chord]["activator"],
            json!(["BTN_THUMBL", "BTN_TR"])
        );
        let sets = model_sets(&model);
        assert!(
            validate_modsets(&sets).is_empty(),
            "{:?}",
            validate_modsets(&sets)
        );
        // Deleting RB's modset deletes the chord that needs it.
        delete_modset(&mut model, 1);
        assert_eq!(modset_count(&model), 1);
        assert!(!is_chord(&model, 0));
    }

    #[test]
    fn picker_lists_each_modset_then_new_until_full() {
        let mut model = template_model().clone();
        let items = modset_items(Template::Xbox, &model);
        assert_eq!(
            items,
            [
                ("modset.0".to_string(), "LB".to_string()),
                ("modset.1".to_string(), "RB".to_string()),
                (NEW_MODSET.to_string(), "New Modset".to_string()),
            ]
        );
        assert_eq!(modset_item("modset.new"), Some(ModsetItem::New));
        assert_eq!(modset_item("modset.1"), Some(ModsetItem::Existing(1)));
        assert_eq!(modset_item("key.esc"), None);
        for code in [
            "BTN_THUMBL",
            "BTN_THUMBR",
            "BTN_SELECT",
            "BTN_START",
            "BTN_MODE",
            "BTN_TRIGGER_HAPPY1",
        ] {
            bind_modset(&mut model, code, ModsetItem::New).unwrap();
        }
        assert_eq!(modset_count(&model), MODSET_MAX_COUNT);
        assert!(
            !modset_items(Template::Xbox, &model)
                .iter()
                .any(|(action, _)| action == NEW_MODSET)
        );
        assert!(bind_modset(&mut model, "BTN_TRIGGER_HAPPY2", ModsetItem::New).is_err());
    }
}
