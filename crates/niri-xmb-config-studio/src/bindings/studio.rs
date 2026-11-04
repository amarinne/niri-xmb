//! The "In the studio" situation: bindings used while the config studio
//! window is focused. Mirrors the daemon resolver exactly: an absent table
//! means the built-in studio keys, a present table means explicit entries
//! with Base inheritance, and Reset removes the table.

use super::diff::{ChangeKind, DefaultChange};
use super::*;
use crate::live::LiveState;
use crate::widgets::section_card_keyed;
use eframe::egui::{RichText, Ui};
use std::collections::BTreeMap;

/// Whether `gamepad.navi.studio` exists. A missing table means the daemon's
/// built-in studio keys; a present table means explicit entries with Base
/// inheritance (a table without the map behaves as an empty one).
pub(super) fn studio_table_present(model: &Value) -> bool {
    !model["gamepad"]["navi"]["studio"].is_null()
}

/// Resolve one studio callout row. Explicit entries read plainly; unbound
/// buttons show the built-in default while the table is absent, Base while
/// the table is present.
pub(super) fn studio_callout(view: &mut CalloutView, model: &Value, code: &str) {
    let face = view.face.clone();
    view.tooltip = format!("{face}  ({code})\nIn the studio");
    if view.raw.is_some() {
        view.accent = true;
        view.detail = "In the studio".to_string();
        return;
    }
    if !studio_table_present(model) {
        let default = default_action(&Situation::Studio, code);
        view.main = default
            .as_deref()
            .map_or_else(|| "—".to_string(), action_label);
        view.raw = default;
        view.detail = "(Default)".to_string();
        view.dimmed = true;
        view.changed = false;
    } else {
        let desktop = current_action(model, &Situation::Desktop, code);
        view.main = desktop
            .as_deref()
            .map_or_else(|| "—".to_string(), action_label);
        view.raw = desktop;
        view.detail = "(Desktop)".to_string();
        view.dimmed = true;
    }
    if view.main == "—"
        && let Some(role) = pedal_role(model, code)
    {
        view.main = role.to_string();
        view.dimmed = false;
    }
}

/// What acts when the studio table leaves a button unbound: the built-in
/// default while the table is absent, Base while it is present.
pub(super) fn studio_fallback_text(model: &Value, code: &str) -> Option<(String, String)> {
    if !studio_table_present(model)
        && let Some(action) = default_action(&Situation::Studio, code)
    {
        return Some((action_label(&action), "Default".to_string()));
    }
    base_fallback(model, code)
}

/// Explicit studio entries that differ from the built-in keys. An absent
/// table is the defaults, not a change. The default column predicts Revert:
/// the built-in key, or the inherited Base action for codes without one.
pub(super) fn studio_changes(model: &Value, template: Template) -> Vec<DefaultChange> {
    let mut changes = Vec::new();
    let Some(current) = model["gamepad"]["navi"]["studio"]["bindings"].as_object() else {
        return changes;
    };
    let expected = template_model()["gamepad"]["navi"]["studio"]["bindings"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    for (code, action) in current {
        let now = action.as_str();
        let was = expected.get(code).and_then(Value::as_str);
        if now == was {
            continue;
        }
        changes.push(DefaultChange {
            kind: ChangeKind::Studio,
            code: code.clone(),
            label: format!("{} · In the studio", button_face_label(template, code)),
            current: now.map_or_else(|| "nothing".to_string(), action_label),
            default: was.map_or_else(
                || {
                    current_action(model, &Situation::Desktop, code)
                        .as_deref()
                        .map_or_else(|| "nothing".to_string(), action_label)
                },
                action_label,
            ),
        });
    }
    changes
}

/// Effective studio controls the edited model resolves to after save:
/// explicit studio entries win, the rest inherit Base. An absent table
/// resolves to the built-ins, like the daemon's serde default.
pub(super) fn studio_after_save(model: &Value) -> BTreeMap<String, String> {
    fn entries(map: &Value) -> impl Iterator<Item = (String, String)> + '_ {
        map.as_object()
            .into_iter()
            .flat_map(serde_json::Map::iter)
            .filter_map(|(code, action)| {
                action
                    .as_str()
                    .map(|action| (code.clone(), action.to_string()))
            })
    }
    let mut after: BTreeMap<String, String> =
        entries(&model["gamepad"]["navi"]["bindings"]).collect();
    if studio_table_present(model) {
        after.extend(entries(&model["gamepad"]["navi"]["studio"]["bindings"]));
    } else {
        let defaults = template_model()["gamepad"]["navi"]["studio"]["bindings"].clone();
        after.extend(entries(&defaults));
    }
    after
}

/// One button where the running daemon and the edited model disagree.
pub(super) struct StudioControlRow {
    pub(super) code: String,
    pub(super) active: Option<String>,
    pub(super) after: Option<String>,
}

/// Buttons where `active` and `after` differ, in pad order with unknown
/// codes appended alphabetically. Matching buttons stay out.
pub(super) fn studio_control_diff(
    active: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> Vec<StudioControlRow> {
    let mut codes: BTreeMap<&str, ()> = BTreeMap::new();
    for code in active.keys().chain(after.keys()) {
        codes.insert(code.as_str(), ());
    }
    let mut ordered: Vec<&str> = BUTTONS
        .iter()
        .map(|(code, _)| *code)
        .filter(|code| codes.remove(code).is_some())
        .collect();
    ordered.extend(codes.into_keys());
    ordered
        .into_iter()
        .filter(|code| active.get(*code) != after.get(*code))
        .map(|code| StudioControlRow {
            code: code.to_string(),
            active: active.get(code).cloned(),
            after: after.get(code).cloned(),
        })
        .collect()
}

impl StudioApp {
    /// Inheritance line under the situation tabs for the studio table: what
    /// unbound buttons do, plus the reset that restores the built-in keys.
    pub(super) fn studio_header(&mut self, ui: &mut Ui) {
        if !matches!(self.buttons.situation, Situation::Studio) {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if studio_table_present(&self.model) {
                ui.label(
                    RichText::new("Unbound buttons use Base.")
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
                if tt(
                    chip_button(ui, "Reset to defaults", false),
                    "ui.buttons.reset_studio",
                )
                .clicked()
                    && let Some(navi) = self.model["gamepad"]["navi"].as_object_mut()
                {
                    navi.remove("studio");
                }
            } else {
                ui.label(
                    RichText::new(
                        "Built-in studio keys. Binding a button switches unbound buttons to Base.",
                    )
                    .size(10.5)
                    .color(TEXT_MUTED),
                );
            }
        });
    }

    /// Studio controls card: the running daemon's effective controls beside
    /// what the edited model resolves to after save. Only divergent buttons
    /// get rows; matching controls collapse into the summary line.
    pub(crate) fn studio_controls_card(&mut self, ui: &mut Ui, live: &LiveState) {
        let template = self.template;
        let after = studio_after_save(&self.model);
        section_card_keyed(ui, "device:studio-controls", "Studio controls", |ui| {
            if live.status.is_null() {
                ui.label(
                    RichText::new("Connecting to the daemon…")
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
                return;
            }
            if !live.daemon_running() {
                ui.label(
                    RichText::new("Start the daemon to compare live controls.")
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
                return;
            }
            let Some(active_map) = live.status["gamepad"]
                .get("studio_effective")
                .and_then(Value::as_object)
            else {
                ui.label(
                    RichText::new("Restart the daemon to compare live controls.")
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
                return;
            };
            let active: BTreeMap<String, String> = active_map
                .iter()
                .filter_map(|(code, action)| {
                    action
                        .as_str()
                        .map(|action| (code.clone(), action.to_string()))
                })
                .collect();
            let rows = studio_control_diff(&active, &after);
            let total = active.len() + after.len()
                - active
                    .keys()
                    .filter(|code| after.contains_key(*code))
                    .count();
            if rows.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "{total} controls. Active controls match the edited model."
                    ))
                    .size(10.5)
                    .color(TEXT_MUTED),
                );
                return;
            }
            ui.label(
                RichText::new(format!(
                    "{total} controls · {} differ after save",
                    rows.len()
                ))
                .size(10.5)
                .color(TEXT_MUTED),
            );
            for row in rows {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(button_face_label(template, &row.code))
                            .size(10.5)
                            .strong(),
                    );
                    ui.label(
                        RichText::new(
                            row.active
                                .as_deref()
                                .map_or_else(|| "—".to_string(), action_label),
                        )
                        .size(10.0)
                        .color(TEXT_MUTED)
                        .strikethrough(),
                    );
                    ui.label(RichText::new("->").size(10.0).color(TEXT_DIM));
                    ui.label(
                        RichText::new(
                            row.after
                                .as_deref()
                                .map_or_else(|| "—".to_string(), action_label),
                        )
                        .size(10.0)
                        .color(OK),
                    );
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model_without_studio_table() -> Value {
        let mut model = template_model().clone();
        model["gamepad"]["navi"]
            .as_object_mut()
            .expect("navi table")
            .remove("studio");
        model
    }

    #[test]
    fn studio_table_presence_drives_the_callout() {
        // Absent table: the built-in default reads plainly, unchanged.
        let model = model_without_studio_table();
        assert!(!studio_table_present(&model));
        let south = callout_view(Template::Xbox, &model, &Situation::Studio, "BTN_SOUTH");
        assert_eq!(south.main, "Enter");
        assert_eq!(south.detail, "(Default)");
        assert_eq!(south.raw.as_deref(), Some("key.enter"));
        assert!(south.dimmed);
        assert!(!south.changed);
        // A code with no built-in default shows nothing, like Base.
        let paddle = callout_view(
            Template::Xbox,
            &model,
            &Situation::Studio,
            "BTN_TRIGGER_HAPPY1",
        );
        assert_eq!(paddle.main, "—");
        assert!(!paddle.changed);
    }

    #[test]
    fn present_table_inherits_base_for_unbound_buttons() {
        // One explicit entry creates the table; the rest inherit Base.
        let mut model = model_without_studio_table();
        set_json_path(
            &mut model,
            "gamepad.navi.studio.bindings.BTN_NORTH",
            serde_json::json!("key.f9"),
        );
        assert!(studio_table_present(&model));
        let south = callout_view(Template::Xbox, &model, &Situation::Studio, "BTN_SOUTH");
        assert_eq!(south.main, "Left click");
        assert_eq!(south.detail, "(Desktop)");
        assert_eq!(south.raw.as_deref(), Some("pointer.left"));
        assert!(south.dimmed);
        assert!(south.changed, "Base differs from the built-in key");
        let north = callout_view(Template::Xbox, &model, &Situation::Studio, "BTN_NORTH");
        assert_eq!(north.main, "F9");
        assert!(north.accent);
        assert!(!north.changed, "explicit entry equals the built-in key");
    }

    #[test]
    fn studio_fallback_names_default_or_base() {
        let model = model_without_studio_table();
        assert_eq!(
            studio_fallback_text(&model, "BTN_SOUTH"),
            Some(("Enter".to_string(), "Default".to_string()))
        );
        let mut present = model_without_studio_table();
        set_json_path(
            &mut present,
            "gamepad.navi.studio.bindings.BTN_NORTH",
            serde_json::json!("key.f9"),
        );
        assert_eq!(
            studio_fallback_text(&present, "BTN_SOUTH"),
            Some(("Left click".to_string(), "Base".to_string()))
        );
    }

    #[test]
    fn after_save_applies_absent_table_defaults() {
        let model = model_without_studio_table();
        let after = studio_after_save(&model);
        // Absent table resolves to the built-ins, like the daemon's serde.
        assert_eq!(after["BTN_SOUTH"], "key.enter");
        assert_eq!(after["BTN_NORTH"], "key.f9");
    }

    #[test]
    fn after_save_merges_a_sparse_table_over_base() {
        let mut model = model_without_studio_table();
        set_json_path(
            &mut model,
            "gamepad.navi.bindings.BTN_TR2",
            serde_json::json!("key.q"),
        );
        set_json_path(
            &mut model,
            "gamepad.navi.studio.bindings.BTN_SOUTH",
            serde_json::json!("key.space"),
        );
        let after = studio_after_save(&model);
        assert_eq!(after["BTN_SOUTH"], "key.space");
        assert_eq!(after["BTN_TR2"], "key.q");
        // Present table: the other built-ins no longer apply.
        assert_eq!(
            after["BTN_NORTH"],
            model["gamepad"]["navi"]["bindings"]["BTN_NORTH"]
        );
    }

    #[test]
    fn control_diff_lists_divergent_buttons_in_pad_order() {
        use std::collections::BTreeMap;
        let active = BTreeMap::from([
            ("BTN_SOUTH".to_string(), "key.enter".to_string()),
            ("BTN_EAST".to_string(), "key.esc".to_string()),
            ("BTN_NORTH".to_string(), "key.f9".to_string()),
        ]);
        let after = BTreeMap::from([
            ("BTN_SOUTH".to_string(), "key.space".to_string()),
            ("BTN_EAST".to_string(), "key.esc".to_string()),
            ("BTN_WEST".to_string(), "key.backspace".to_string()),
        ]);
        let rows = studio_control_diff(&active, &after);
        // EAST matches and stays out; SOUTH changed, NORTH removed, WEST added.
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].code, "BTN_SOUTH");
        assert_eq!(rows[0].active.as_deref(), Some("key.enter"));
        assert_eq!(rows[0].after.as_deref(), Some("key.space"));
        assert_eq!(rows[1].code, "BTN_WEST");
        assert_eq!(rows[1].active, None);
        assert_eq!(rows[2].code, "BTN_NORTH");
        assert_eq!(rows[2].after, None);
    }

    #[test]
    fn studio_changes_list_only_explicit_entries() {
        let model = model_without_studio_table();
        assert!(studio_changes(&model, Template::Xbox).is_empty());
        let mut edited = model_without_studio_table();
        set_json_path(
            &mut edited,
            "gamepad.navi.studio.bindings.BTN_SOUTH",
            serde_json::json!("key.space"),
        );
        let changes = studio_changes(&edited, Template::Xbox);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].label, "A · In the studio");
        assert_eq!(changes[0].current, "Space");
        assert_eq!(changes[0].default, "Enter");
    }
}
