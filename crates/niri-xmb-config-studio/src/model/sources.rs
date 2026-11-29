//! Pure JSON transformations for Navi pointer/scroll source selection and conflict detection.

use super::patch::{get_path, remove_map_key, set_json_path, set_map_value};
use serde_json::Value;

// -- Navi pointer/scroll source model ---------------------------------------
//
// These helpers are pure JSON transformations so the source flow, conflict
// detection and reset can be tested without an egui context. `StudioApp`
// stays the state owner and still funnels every change through one model
// mutation per frame, which keeps history and save patches atomic.

/// Pointer or scroll consumer of `gamepad.navi.pointer`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Consumer {
    Pointer,
    Scroll,
}

impl Consumer {
    pub(crate) const ALL: [Self; 2] = [Self::Pointer, Self::Scroll];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Pointer => "Pointer",
            Self::Scroll => "Scroll",
        }
    }

    pub(crate) fn source_path(self) -> &'static str {
        match self {
            Self::Pointer => "gamepad.navi.pointer.source",
            Self::Scroll => "gamepad.navi.pointer.scroll_source",
        }
    }

    pub(crate) fn stick_path(self) -> &'static str {
        match self {
            Self::Pointer => "gamepad.navi.pointer.stick",
            Self::Scroll => "gamepad.navi.pointer.scroll_stick",
        }
    }

    pub(crate) fn enabled_path(self) -> &'static str {
        match self {
            Self::Pointer => "gamepad.navi.pointer.enabled",
            Self::Scroll => "gamepad.navi.pointer.scroll_enabled",
        }
    }

    /// `(code, action)` pairs this consumer writes when D-pad drives it.
    pub(crate) fn directions(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Pointer => &[
                ("BTN_DPAD_UP", "pointer.move-up"),
                ("BTN_DPAD_DOWN", "pointer.move-down"),
                ("BTN_DPAD_LEFT", "pointer.move-left"),
                ("BTN_DPAD_RIGHT", "pointer.move-right"),
            ],
            // Scroll is one-dimensional: left/right are outside its contract
            // and stay untouched.
            Self::Scroll => &[
                ("BTN_DPAD_UP", "pointer.scroll-up"),
                ("BTN_DPAD_DOWN", "pointer.scroll-down"),
            ],
        }
    }

    fn direction_actions(self) -> impl Iterator<Item = &'static str> {
        self.directions().iter().map(|(_, action)| *action)
    }

    fn default_stick(self) -> &'static str {
        match self {
            Self::Pointer => "left",
            Self::Scroll => "right",
        }
    }
}

/// Persisted `source` / `scroll_source` value.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum ConsumerSource {
    #[default]
    Auto,
    Stick,
    Dpad,
}

impl ConsumerSource {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Stick => "stick",
            Self::Dpad => "dpad",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "stick" => Some(Self::Stick),
            "dpad" => Some(Self::Dpad),
            _ => None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Auto | Self::Stick => "Stick",
            Self::Dpad => "D-pad",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ConflictSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConsumerConflict {
    pub(crate) id: &'static str,
    pub(crate) severity: ConflictSeverity,
    pub(crate) summary: String,
    /// Concrete config keys that the cause or a one-click fix touches.
    pub(crate) keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DirectionBind {
    pub(crate) map_path: String,
    pub(crate) code: String,
    pub(crate) action: String,
}

pub(crate) fn consumer_source(model: &Value, consumer: Consumer) -> ConsumerSource {
    get_path(model, consumer.source_path())
        .and_then(Value::as_str)
        .and_then(ConsumerSource::parse)
        .unwrap_or_default()
}

pub(crate) fn set_consumer_source(model: &mut Value, consumer: Consumer, source: ConsumerSource) {
    set_json_path(
        model,
        consumer.source_path(),
        Value::String(source.as_str().to_string()),
    );
}

pub(crate) fn direction_binds(
    model: &Value,
    map_path: &str,
    consumer: Consumer,
) -> Vec<DirectionBind> {
    let actions = consumer.direction_actions().collect::<Vec<_>>();
    get_path(model, map_path)
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter(|(_, action)| {
                    action
                        .as_str()
                        .is_some_and(|action| actions.contains(&action))
                })
                .map(|(code, action)| DirectionBind {
                    map_path: map_path.to_string(),
                    code: code.clone(),
                    action: action.as_str().unwrap_or_default().to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Navi maps that can hold pointer/scroll direction actions: the base map and
/// every modset. The XMB map is deliberately excluded.
pub(crate) fn navi_maps(model: &Value) -> Vec<(String, String)> {
    let mut maps = vec![("Navi base".to_string(), "gamepad.navi.bindings".to_string())];
    if let Some(sets) = get_path(model, "gamepad.navi.modset").and_then(Value::as_array) {
        for (index, set) in sets.iter().enumerate() {
            maps.push((
                set["name"].as_str().unwrap_or("Modset").into(),
                format!("gamepad.navi.modset.{index}.bindings"),
            ));
        }
    }
    maps
}

/// Direction binds for this consumer outside `exclude_path`.
pub(crate) fn cross_map_direction_binds(
    model: &Value,
    consumer: Consumer,
    exclude_path: &str,
) -> Vec<DirectionBind> {
    navi_maps(model)
        .into_iter()
        .filter(|(_, path)| path != exclude_path)
        .flat_map(|(_, path)| direction_binds(model, &path, consumer))
        .collect()
}

/// Direction binds whose code already holds a different action in `map_path`.
pub(crate) fn direction_replacements(
    model: &Value,
    map_path: &str,
    consumer: Consumer,
) -> Vec<DirectionBind> {
    consumer
        .directions()
        .iter()
        .filter_map(|(code, desired)| {
            let current = get_path(model, map_path)
                .and_then(Value::as_object)
                .and_then(|map| map.get(*code))
                .and_then(Value::as_str)?;
            (current != *desired).then(|| DirectionBind {
                map_path: map_path.to_string(),
                code: (*code).to_string(),
                action: current.to_string(),
            })
        })
        .collect()
}

pub(crate) fn populate_direction_binds(model: &mut Value, map_path: &str, consumer: Consumer) {
    for (code, action) in consumer.directions() {
        set_map_value(model, map_path, code, action);
    }
}

/// Remove this consumer's direction binds from one map. Returns the codes
/// removed; callers turn the whole operation into a single model mutation.
pub(crate) fn clear_direction_binds(
    model: &mut Value,
    map_path: &str,
    consumer: Consumer,
) -> Vec<String> {
    let codes = direction_binds(model, map_path, consumer)
        .into_iter()
        .map(|bind| bind.code)
        .collect::<Vec<_>>();
    for code in &codes {
        remove_map_key(model, map_path, code);
    }
    codes
}

pub(crate) fn clear_cross_map_direction_binds(
    model: &mut Value,
    consumer: Consumer,
    exclude_path: &str,
) -> Vec<DirectionBind> {
    let binds = cross_map_direction_binds(model, consumer, exclude_path);
    for bind in &binds {
        remove_map_key(model, &bind.map_path, &bind.code);
    }
    binds
}

fn source_stick(model: &Value, consumer: Consumer) -> String {
    get_path(model, consumer.stick_path())
        .and_then(Value::as_str)
        .unwrap_or_else(|| consumer.default_stick())
        .to_string()
}

fn is_standard_direction_code(code: &str) -> bool {
    matches!(
        code,
        "BTN_DPAD_UP" | "BTN_DPAD_DOWN" | "BTN_DPAD_LEFT" | "BTN_DPAD_RIGHT"
    )
}

/// Conflicts derived from the model on every frame; nothing is persisted.
pub(crate) fn consumer_conflicts(
    model: &Value,
    consumer: Consumer,
    base_path: &str,
) -> Vec<ConsumerConflict> {
    let mut conflicts = Vec::new();
    let source = consumer_source(model, consumer);
    let base_binds = direction_binds(model, base_path, consumer);

    if source == ConsumerSource::Auto && !base_binds.is_empty() {
        conflicts.push(ConsumerConflict {
            id: "C1",
            severity: ConflictSeverity::Warning,
            summary: format!(
                "{} uses the stick and {} digital bind{} at the same time.",
                consumer.label(),
                base_binds.len(),
                if base_binds.len() == 1 { "" } else { "s" }
            ),
            keys: base_binds
                .iter()
                .map(|bind| format!("{base_path}.{}", bind.code))
                .collect(),
        });
    }

    if source == ConsumerSource::Stick {
        let leftover = navi_maps(model)
            .into_iter()
            .flat_map(|(_, path)| direction_binds(model, &path, consumer))
            .collect::<Vec<_>>();
        if !leftover.is_empty() {
            conflicts.push(ConsumerConflict {
                id: "C2",
                severity: ConflictSeverity::Warning,
                summary: format!(
                    "{} is stick-only but {} digital bind{} still exist; they are inert until removed.",
                    consumer.label(),
                    leftover.len(),
                    if leftover.len() == 1 { "" } else { "s" }
                ),
                keys: leftover
                    .iter()
                    .map(|bind| format!("{}.{}", bind.map_path, bind.code))
                    .collect(),
            });
        }
    }

    if source == ConsumerSource::Dpad {
        let missing = consumer
            .directions()
            .iter()
            .filter(|(code, desired)| {
                !base_binds
                    .iter()
                    .any(|bind| bind.code == *code && bind.action == *desired)
            })
            .map(|(code, _)| (*code).to_string())
            .collect::<Vec<_>>();
        if !missing.is_empty() && !base_binds.is_empty() {
            conflicts.push(ConsumerConflict {
                id: "C3",
                severity: ConflictSeverity::Error,
                summary: format!(
                    "{} is D-pad-only but only {} of {} direction binds are present.",
                    consumer.label(),
                    base_binds.len(),
                    consumer.directions().len()
                ),
                keys: missing
                    .iter()
                    .map(|code| format!("{base_path}.{code}"))
                    .collect(),
            });
        }
        conflicts.push(ConsumerConflict {
            id: "C5",
            severity: ConflictSeverity::Info,
            summary: format!(
                "{} stick parked while D-pad is the source.",
                consumer.label()
            ),
            keys: vec![consumer.stick_path().to_string()],
        });
    }

    let custom = get_path(model, base_path)
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter(|(code, action)| {
                    !is_standard_direction_code(code)
                        && action.as_str().is_some_and(|action| {
                            consumer.direction_actions().any(|wanted| wanted == action)
                        })
                })
                .map(|(code, _)| format!("{base_path}.{code}"))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if !custom.is_empty() {
        conflicts.push(ConsumerConflict {
            id: "C6",
            severity: ConflictSeverity::Info,
            summary: format!("{} also has a custom digital source.", consumer.label()),
            keys: custom,
        });
    }

    let enabled = match consumer {
        Consumer::Pointer => get_path(model, "gamepad.navi.pointer.enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        Consumer::Scroll => get_path(model, "gamepad.navi.pointer.scroll_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    };
    let other = match consumer {
        Consumer::Pointer => Consumer::Scroll,
        Consumer::Scroll => Consumer::Pointer,
    };
    let other_enabled = match other {
        Consumer::Pointer => get_path(model, "gamepad.navi.pointer.enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        Consumer::Scroll => get_path(model, "gamepad.navi.pointer.scroll_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    };
    if enabled
        && other_enabled
        && source_stick(model, consumer) == source_stick(model, other)
        && source != ConsumerSource::Dpad
        && consumer_source(model, other) != ConsumerSource::Dpad
    {
        let stick = source_stick(model, consumer);
        conflicts.push(ConsumerConflict {
            id: "C4",
            severity: ConflictSeverity::Warning,
            summary: format!(
                "Pointer and scroll both use the {stick} stick; they will fight for it."
            ),
            keys: vec![
                "gamepad.navi.pointer.stick".to_string(),
                "gamepad.navi.pointer.scroll_stick".to_string(),
            ],
        });
    }

    conflicts
}

/// One undo/history step worth of source change. Removing or writing binds is
/// part of the same model mutation.
pub(crate) fn apply_consumer_source(
    model: &mut Value,
    consumer: Consumer,
    source: ConsumerSource,
    stick: Option<&str>,
    map_path: Option<&str>,
    remove_cross_map_binds: bool,
) {
    set_consumer_source(model, consumer, source);
    if let Some(stick) = stick {
        set_json_path(
            model,
            consumer.stick_path(),
            Value::String(stick.to_string()),
        );
    }
    let Some(map_path) = map_path else {
        return;
    };
    match source {
        ConsumerSource::Dpad => populate_direction_binds(model, map_path, consumer),
        ConsumerSource::Stick => {
            if remove_cross_map_binds {
                clear_cross_map_direction_binds(model, consumer, map_path);
            }
            clear_direction_binds(model, map_path, consumer);
        }
        ConsumerSource::Auto => {}
    }
}

/// Restore this consumer's defaults while keeping its chosen source and the
/// accel/decel switch. Returns the written dotted paths.
pub(crate) fn reset_consumer(model: &mut Value, consumer: Consumer) -> Vec<String> {
    let defaults = serde_json::to_value(niri_xmb::config::GamepadPointerConfig::default())
        .ok()
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let keys: &[&str] = match consumer {
        Consumer::Pointer => &[
            "enabled", "source", "stick", "deadzone", "curve", "speed", "max_step", "invert_x",
            "invert_y", "accel",
        ],
        Consumer::Scroll => &[
            "scroll_enabled",
            "scroll_source",
            "scroll_stick",
            "scroll_deadzone",
            "scroll_curve",
            "scroll_speed",
            "scroll_invert_x",
            "scroll_invert_y",
            "scroll_accel",
        ],
    };
    let base = "gamepad.navi.pointer";
    let mut written = Vec::new();
    for key in keys {
        if matches!(*key, "source" | "scroll_source") {
            continue;
        }
        let Some(default) = defaults.get(*key) else {
            continue;
        };
        let path = format!("{base}.{key}");
        let value = default.clone();
        if *key == "accel" || *key == "scroll_accel" {
            // Rewrite known subfields only: the accel switch is preserved and
            // unknown subfields stay in the source document.
            if let Some(object) = value.as_object() {
                for (field, default_value) in object {
                    if field == "enabled" {
                        continue;
                    }
                    let field_path = format!("{path}.{field}");
                    set_json_path(model, &field_path, default_value.clone());
                    written.push(field_path);
                }
            }
            continue;
        }
        set_json_path(model, &path, value);
        written.push(path);
    }
    written
}

#[cfg(test)]
mod source_tests {
    use super::super::patch::{compute_patch, seed_missing_template_siblings, template_model};
    use super::super::persistence::apply_patch;
    use super::*;
    use serde_json::json;

    fn model() -> Value {
        json!({
            "gamepad": {
                "navi": {
                    "pointer": {
                        "enabled": true,
                        "scroll_enabled": true,
                        "source": "auto",
                        "scroll_source": "auto",
                        "stick": "left",
                        "scroll_stick": "right",
                        "curve": 1.6,
                        "speed": 1200.0,
                        "accel": {"enabled": false, "decel_floor": 0.30, "boost_cap": 2.5, "smoothing_ms": 90},
                        "scroll_accel": {"enabled": true, "decel_floor": 0.35, "boost_cap": 3.0, "smoothing_ms": 120}
                    },
                    "bindings": {"BTN_SOUTH": "pointer.left"},
                    "modset": [{"name": "Custom", "activator": ["BTN_TL"], "bindings": {"BTN_DPAD_LEFT": "niri.focus-workspace-prev"}}]
                }
            }
        })
    }

    fn actions(model: &Value, path: &str) -> Vec<(String, String)> {
        get_path(model, path)
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .map(|(code, action)| {
                        (
                            code.clone(),
                            action.as_str().unwrap_or_default().to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn pointer_source_dpad_populates_four_binds() {
        let mut model = model();
        apply_consumer_source(
            &mut model,
            Consumer::Pointer,
            ConsumerSource::Dpad,
            None,
            Some("gamepad.navi.bindings"),
            false,
        );
        assert_eq!(
            consumer_source(&model, Consumer::Pointer),
            ConsumerSource::Dpad
        );
        let map = actions(&model, "gamepad.navi.bindings");
        for (code, action) in Consumer::Pointer.directions() {
            assert!(map.contains(&((*code).to_string(), (*action).to_string())));
        }
        assert_eq!(
            map.iter()
                .filter(|(_, a)| a.starts_with("pointer.move-"))
                .count(),
            4
        );
    }

    #[test]
    fn scroll_source_dpad_populates_up_down_only() {
        let mut model = model();
        apply_consumer_source(
            &mut model,
            Consumer::Scroll,
            ConsumerSource::Dpad,
            None,
            Some("gamepad.navi.bindings"),
            false,
        );
        let map = actions(&model, "gamepad.navi.bindings");
        assert!(map.contains(&("BTN_DPAD_UP".into(), "pointer.scroll-up".into())));
        assert!(map.contains(&("BTN_DPAD_DOWN".into(), "pointer.scroll-down".into())));
        assert!(!map.iter().any(|(code, _)| code == "BTN_DPAD_LEFT"));
        assert!(!map.iter().any(|(code, _)| code == "BTN_DPAD_RIGHT"));
    }

    #[test]
    fn stick_source_clears_dpad_binds_in_active_map() {
        let mut before = model();
        populate_direction_binds(&mut before, "gamepad.navi.bindings", Consumer::Pointer);
        let mut after = before.clone();
        apply_consumer_source(
            &mut after,
            Consumer::Pointer,
            ConsumerSource::Stick,
            Some("right"),
            Some("gamepad.navi.bindings"),
            false,
        );
        assert!(direction_binds(&after, "gamepad.navi.bindings", Consumer::Pointer).is_empty());
        assert_eq!(
            get_path(&after, "gamepad.navi.pointer.stick").and_then(Value::as_str),
            Some("right")
        );
        // The whole switch is one model mutation: restoring the snapshot also
        // restores every removed binding.
        assert_eq!(
            direction_binds(&before, "gamepad.navi.bindings", Consumer::Pointer).len(),
            4
        );
        let patch = compute_patch(&before, &after);
        assert_eq!(patch.set["gamepad.navi.pointer.source"], "stick");
        assert_eq!(patch.remove.len(), 4);
    }

    #[test]
    fn source_switch_lists_cross_context_conflicts() {
        let mut model = model();
        populate_direction_binds(&mut model, "gamepad.navi.bindings", Consumer::Pointer);
        populate_direction_binds(
            &mut model,
            "gamepad.navi.modset.0.bindings",
            Consumer::Pointer,
        );
        let conflicts =
            cross_map_direction_binds(&model, Consumer::Pointer, "gamepad.navi.bindings");
        assert!(
            conflicts
                .iter()
                .any(|bind| bind.map_path == "gamepad.navi.modset.0.bindings")
        );
        assert!(
            conflicts
                .iter()
                .all(|bind| bind.map_path != "gamepad.navi.bindings")
        );

        // Declining the cross-map action keeps the modset binds untouched.
        apply_consumer_source(
            &mut model,
            Consumer::Pointer,
            ConsumerSource::Stick,
            None,
            Some("gamepad.navi.bindings"),
            false,
        );
        assert_eq!(
            direction_binds(&model, "gamepad.navi.modset.0.bindings", Consumer::Pointer).len(),
            4
        );
        assert_eq!(
            conflicts.len(),
            4,
            "every modset bind is listed for confirmation"
        );
    }

    #[test]
    fn legacy_auto_with_dpad_binds_reports_conflict_c1() {
        let mut model = model();
        populate_direction_binds(&mut model, "gamepad.navi.bindings", Consumer::Pointer);
        let before = model.clone();
        let conflicts = consumer_conflicts(&model, Consumer::Pointer, "gamepad.navi.bindings");
        let c1 = conflicts.iter().find(|c| c.id == "C1").expect("C1");
        assert_eq!(c1.severity, ConflictSeverity::Warning);
        assert_eq!(c1.keys.len(), 4);
        assert_eq!(model, before, "loading must not rewrite the model");
    }

    #[test]
    fn shared_stick_reports_conflict_c4() {
        let mut model = model();
        set_json_path(
            &mut model,
            "gamepad.navi.pointer.scroll_stick",
            Value::String("left".into()),
        );
        let pointer = consumer_conflicts(&model, Consumer::Pointer, "gamepad.navi.bindings");
        let scroll = consumer_conflicts(&model, Consumer::Scroll, "gamepad.navi.bindings");
        assert!(pointer.iter().any(|c| c.id == "C4"));
        assert!(scroll.iter().any(|c| c.id == "C4"));
    }

    #[test]
    fn reset_consumer_is_single_undo_step() {
        let mut before = model();
        set_json_path(&mut before, "gamepad.navi.pointer.curve", json!(2.0));
        set_json_path(&mut before, "gamepad.navi.pointer.deadzone", json!(0.4));
        set_json_path(&mut before, "gamepad.navi.pointer.source", json!("dpad"));
        set_json_path(
            &mut before,
            "gamepad.navi.pointer.accel.enabled",
            json!(false),
        );
        let mut after = before.clone();
        reset_consumer(&mut after, Consumer::Pointer);
        let patch = compute_patch(&before, &after);
        assert!((patch.set["gamepad.navi.pointer.curve"].as_f64().unwrap() - 1.8).abs() < 1e-6);
        assert!((patch.set["gamepad.navi.pointer.deadzone"].as_f64().unwrap() - 0.05).abs() < 1e-6);
        assert!(!patch.set.contains_key("gamepad.navi.pointer.source"));
        assert_eq!(
            get_path(&after, "gamepad.navi.pointer.accel.enabled").and_then(Value::as_bool),
            Some(false)
        );
        // Reset is one history entry: every write lands in the same patch.
        assert_ne!(after, before);
        assert!(patch.remove.is_empty());
        assert!(patch.set.contains_key("gamepad.navi.pointer.max_step"));
        assert_eq!(
            get_path(&after, "gamepad.navi.pointer.curve"),
            Some(&json!(f64::from(1.8_f32)))
        );
    }

    #[test]
    fn reset_consumer_keeps_accel_switch_and_unknown_subfields() {
        let mut model = model();
        set_json_path(
            &mut model,
            "gamepad.navi.pointer.accel.enabled",
            json!(false),
        );
        set_json_path(
            &mut model,
            "gamepad.navi.pointer.accel.decel_floor",
            json!(0.9),
        );
        let unknown = format!("gamepad.navi.pointer.accel.{}", "future_knob");
        set_json_path(&mut model, &unknown, json!(7));
        let written = reset_consumer(&mut model, Consumer::Pointer);
        assert_eq!(
            get_path(&model, "gamepad.navi.pointer.accel.enabled").and_then(Value::as_bool),
            Some(false),
            "the accel switch is the user's choice, not a default"
        );
        assert_eq!(
            get_path(&model, "gamepad.navi.pointer.accel.decel_floor").and_then(Value::as_f64),
            Some(f64::from(0.09_f32))
        );
        assert_eq!(
            get_path(&model, &unknown),
            Some(&json!(7)),
            "unknown subfields must survive a reset"
        );
        assert!(written.contains(&"gamepad.navi.pointer.accel.decel_floor".to_string()));
        assert!(
            !written
                .iter()
                .any(|path| path == "gamepad.navi.pointer.accel")
        );
    }

    #[test]
    fn save_patch_contains_source_keys_only_when_changed() {
        let before = model();
        assert!(compute_patch(&before, &before).is_empty());

        let mut after = before.clone();
        apply_consumer_source(
            &mut after,
            Consumer::Scroll,
            ConsumerSource::Dpad,
            None,
            Some("gamepad.navi.bindings"),
            false,
        );
        let patch = compute_patch(&before, &after);
        assert_eq!(patch.set["gamepad.navi.pointer.scroll_source"], "dpad");
        assert_eq!(
            patch.set["gamepad.navi.bindings.BTN_DPAD_UP"],
            "pointer.scroll-up"
        );
        assert!(!patch.set.contains_key("gamepad.navi.pointer.stick"));
    }

    #[test]
    fn editing_an_absent_key_writes_it_through_patch() {
        let before = json!({"gamepad": {"navi": {"pointer": {"enabled": true}}}});
        let mut after = before.clone();
        set_json_path(
            &mut after,
            "gamepad.navi.pointer.scroll_trigger_curve",
            json!(2.5),
        );
        let patch = compute_patch(&before, &after);
        assert_eq!(
            patch.set.get("gamepad.navi.pointer.scroll_trigger_curve"),
            Some(&json!(2.5))
        );
        let source = "[gamepad.navi.pointer]\nenabled = true\n";
        let output = apply_patch(source, &patch.to_json()).unwrap();
        assert!(
            output.contains("scroll_trigger_curve = 2.5"),
            "patched file omitted the edited key:\n{output}"
        );
    }

    #[test]
    fn first_edit_seeds_absent_siblings_from_the_default_template() {
        let before = json!({"gamepad": {"navi": {"pointer": {"enabled": false}}}});
        let mut after = before.clone();
        set_json_path(
            &mut after,
            "gamepad.navi.pointer.scroll_trigger_curve",
            json!(2.5),
        );
        let patch = compute_patch(&before, &after);
        let seeded = seed_missing_template_siblings(&mut after, &before, &patch);
        assert!(
            seeded.contains(&"gamepad.navi.pointer.scroll_trigger_deadzone".to_string()),
            "{seeded:?}"
        );
        assert!(seeded.contains(&"gamepad.navi.pointer.scroll_full_pull".to_string()));
        let template = template_model();
        assert_eq!(
            get_path(&after, "gamepad.navi.pointer.scroll_trigger_deadzone"),
            get_path(template, "gamepad.navi.pointer.scroll_trigger_deadzone")
        );
        // Seeded siblings never overwrite an explicit user value.
        assert_eq!(
            get_path(&after, "gamepad.navi.pointer.enabled"),
            Some(&json!(false))
        );
        let completed = compute_patch(&before, &after);
        assert!(
            completed
                .set
                .contains_key("gamepad.navi.pointer.scroll_trigger_deadzone")
        );
        let source = "[gamepad.navi.pointer]\nenabled = false\n";
        let output = apply_patch(source, &completed.to_json()).unwrap();
        assert!(output.contains("scroll_trigger_deadzone = 0.1"), "{output}");
    }

    #[test]
    fn seeding_does_not_add_bindings_the_user_did_not_choose() {
        let before = json!({"gamepad": {"navi": {"bindings": {}}}});
        let mut after = before.clone();
        set_json_path(
            &mut after,
            "gamepad.navi.bindings.BTN_SOUTH",
            json!("key.enter"),
        );
        let patch = compute_patch(&before, &after);
        let seeded = seed_missing_template_siblings(&mut after, &before, &patch);
        assert!(seeded.is_empty(), "{seeded:?}");
        assert_eq!(
            get_path(&after, "gamepad.navi.bindings"),
            Some(&json!({"BTN_SOUTH": "key.enter"}))
        );
    }

    #[test]
    fn reload_round_trip_has_no_conflict() {
        let mut model = model();
        apply_consumer_source(
            &mut model,
            Consumer::Pointer,
            ConsumerSource::Stick,
            Some("left"),
            Some("gamepad.navi.bindings"),
            true,
        );
        let reloaded = model.clone();
        let conflicts = consumer_conflicts(&reloaded, Consumer::Pointer, "gamepad.navi.bindings")
            .into_iter()
            .filter(|conflict| conflict.severity != ConflictSeverity::Info)
            .collect::<Vec<_>>();
        assert!(conflicts.is_empty(), "{conflicts:?}");
    }
}
