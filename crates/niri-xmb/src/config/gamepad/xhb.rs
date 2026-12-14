//! Configurable mod sets. Base remains `navi.bindings`.
use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};

pub const XHB_TAP_MIN_MS: u64 = 150;
pub const XHB_TAP_MAX_MS: u64 = 500;
pub const MODSET_MAX_COUNT: usize = 8;
/// A chord modset holds up to this many modset keys together.
pub const MODSET_MAX_BUTTONS: usize = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum XhbActivation {
    #[default]
    Hold,
    Toggle,
    Mixed,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GamepadModsetConfig {
    /// Optional label. Omitted or blank means the activator's button labels.
    #[serde(default)]
    pub name: String,
    pub activator: Vec<String>,
    #[serde(default)]
    pub bindings: BTreeMap<String, String>,
}

impl GamepadModsetConfig {
    /// The explicit name, or the activator's button labels when it is omitted.
    pub fn display_name(&self) -> String {
        let name = self.name.trim();
        if name.is_empty() {
            derived_modset_name(&self.activator)
        } else {
            name.to_string()
        }
    }
}

impl GamepadModsetConfig {
    /// The user's own name: `None` when blank or equal to the derived label,
    /// which is recomputed from the activator and never stored.
    pub fn explicit_name(&self) -> Option<&str> {
        let name = self.name.trim();
        (!name.is_empty() && name != derived_modset_name(&self.activator)).then_some(name)
    }
}

impl Serialize for GamepadModsetConfig {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let name = self.explicit_name();
        let mut state = serializer
            .serialize_struct("GamepadModsetConfig", if name.is_some() { 3 } else { 2 })?;
        if let Some(name) = name {
            state.serialize_field("name", name)?;
        }
        state.serialize_field("activator", &self.activator)?;
        state.serialize_field("bindings", &self.bindings)?;
        state.end()
    }
}

pub fn default_modsets() -> Vec<GamepadModsetConfig> {
    let entry = |name: &str, activator: &[&str], bindings: &[(&str, &str)]| GamepadModsetConfig {
        name: name.into(),
        activator: activator.iter().map(|input| (*input).into()).collect(),
        bindings: bindings
            .iter()
            .map(|(button, action)| ((*button).into(), (*action).into()))
            .collect(),
    };
    let navigation = [
        ("BTN_DPAD_LEFT", "niri.focus-workspace-prev"),
        ("BTN_DPAD_RIGHT", "niri.focus-workspace-next"),
        ("BTN_DPAD_UP", "niri.focus-window-prev"),
        ("BTN_DPAD_DOWN", "niri.focus-window-next"),
    ];
    let movement = [
        ("BTN_DPAD_LEFT", "niri.move-window-workspace-prev"),
        ("BTN_DPAD_RIGHT", "niri.move-window-workspace-next"),
        ("BTN_DPAD_UP", "niri.move-column-left"),
        ("BTN_DPAD_DOWN", "niri.move-column-right"),
    ];
    vec![
        entry("", &["BTN_TL"], &navigation),
        entry("", &["BTN_TR"], &movement),
    ]
}

/// The name the daemon shows for a modset, including a derived default.
pub fn modset_label(sets: &[GamepadModsetConfig], index: usize) -> String {
    sets.get(index)
        .map(GamepadModsetConfig::display_name)
        .unwrap_or_default()
}

/// Button labels used when a modset has no explicit name. The studio seeds the
/// same words for the current controller layout.
fn derived_modset_name(activator: &[String]) -> String {
    activator
        .iter()
        .map(|input| modset_input_label(input))
        .collect::<Vec<_>>()
        .join("+")
}

fn modset_input_label(input: &str) -> String {
    let Ok(parsed) = super::gamepad_modset_input(input) else {
        return input.to_string();
    };
    match parsed {
        super::GamepadModsetInput::Axis(code) if code == evdev::AbsoluteAxisCode::ABS_Z.0 => {
            "LT Pull".to_string()
        }
        super::GamepadModsetInput::Axis(code) if code == evdev::AbsoluteAxisCode::ABS_RZ.0 => {
            "RT Pull".to_string()
        }
        super::GamepadModsetInput::Axis(_) => input.to_string(),
        super::GamepadModsetInput::Button(code) => button_label(code).unwrap_or(input).to_string(),
    }
}

fn button_label(code: u16) -> Option<&'static str> {
    Some(match code {
        c if c == evdev::KeyCode::BTN_SOUTH.0 => "A",
        c if c == evdev::KeyCode::BTN_EAST.0 => "B",
        c if c == evdev::KeyCode::BTN_WEST.0 => "X",
        c if c == evdev::KeyCode::BTN_NORTH.0 => "Y",
        c if c == evdev::KeyCode::BTN_TL.0 => "LB",
        c if c == evdev::KeyCode::BTN_TR.0 => "RB",
        c if c == evdev::KeyCode::BTN_TL2.0 => "LT",
        c if c == evdev::KeyCode::BTN_TR2.0 => "RT",
        c if c == evdev::KeyCode::BTN_SELECT.0 => "Select",
        c if c == evdev::KeyCode::BTN_START.0 => "Start",
        c if c == evdev::KeyCode::BTN_MODE.0 => "Guide",
        c if c == evdev::KeyCode::BTN_DPAD_UP.0 => "D-pad Up",
        c if c == evdev::KeyCode::BTN_DPAD_DOWN.0 => "D-pad Down",
        c if c == evdev::KeyCode::BTN_DPAD_LEFT.0 => "D-pad Left",
        c if c == evdev::KeyCode::BTN_DPAD_RIGHT.0 => "D-pad Right",
        c if c == evdev::KeyCode::BTN_THUMBL.0 => "L3",
        c if c == evdev::KeyCode::BTN_THUMBR.0 => "R3",
        c if c == evdev::KeyCode::BTN_TRIGGER_HAPPY1.0 => "P1",
        c if c == evdev::KeyCode::BTN_TRIGGER_HAPPY2.0 => "P2",
        c if c == evdev::KeyCode::BTN_TRIGGER_HAPPY3.0 => "P3",
        c if c == evdev::KeyCode::BTN_TRIGGER_HAPPY4.0 => "P4",
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GamepadXhbConfig {
    pub enabled: bool,
    pub activation: XhbActivation,
    /// Maximum clean tap duration for Mixed activation. Toggle has no limit.
    pub tap_ms: u64,
    /// Clear only a latch after an action from the active mod set's own map.
    pub return_after_action: bool,
}

impl Default for GamepadXhbConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            activation: XhbActivation::Hold,
            tap_ms: 280,
            return_after_action: false,
        }
    }
}

impl GamepadXhbConfig {
    pub(super) fn validate_all(&self) -> Vec<String> {
        if !(XHB_TAP_MIN_MS..=XHB_TAP_MAX_MS).contains(&self.tap_ms) {
            vec![format!(
                "gamepad.navi.xhb.tap_ms must be between {XHB_TAP_MIN_MS} and {XHB_TAP_MAX_MS}"
            )]
        } else {
            Vec::new()
        }
    }
}

/// Whether `input` is the whole activator of some modset.
pub fn is_modset_key(sets: &[GamepadModsetConfig], input: &str) -> bool {
    let Ok(parsed) = super::gamepad_modset_input(input) else {
        return false;
    };
    sets.iter().any(|set| {
        set.activator.len() == 1
            && super::gamepad_modset_input(&set.activator[0]).ok() == Some(parsed)
    })
}

pub fn validate_modsets(sets: &[GamepadModsetConfig]) -> Vec<String> {
    let mut errors = Vec::new();
    if sets.len() > MODSET_MAX_COUNT {
        errors.push(format!(
            "gamepad.navi.modset must contain at most {MODSET_MAX_COUNT} modsets"
        ));
    }
    let mut names = BTreeSet::new();
    let mut activators = BTreeSet::new();
    let modifiers: BTreeSet<_> = sets
        .iter()
        .flat_map(|set| &set.activator)
        .filter_map(|button| match super::gamepad_modset_input(button).ok()? {
            super::GamepadModsetInput::Button(code) => Some(code),
            _ => None,
        })
        .collect();
    for (index, set) in sets.iter().enumerate() {
        let path = format!("gamepad.navi.modset[{index}]");
        if !names.insert(set.display_name()) {
            errors.push(format!("{path}.name must be unique"));
        }
        if set.activator.is_empty() || set.activator.len() > MODSET_MAX_BUTTONS {
            errors.push(format!(
                "{path}.activator must contain 1 to {MODSET_MAX_BUTTONS} buttons or trigger axes"
            ));
        }
        let mut codes = BTreeSet::new();
        let mut valid = true;
        for button in &set.activator {
            match super::gamepad_modset_input(button) {
                Ok(code) => {
                    if !codes.insert(code) {
                        errors.push(format!(
                            "{path}.activator contains duplicate button {button}"
                        ));
                        valid = false;
                    }
                    if let super::GamepadModsetInput::Button(code) = code
                        && let Some(other) = sets.iter().position(|entry| {
                            entry
                                .bindings
                                .keys()
                                .any(|key| super::gamepad_button_code(key).ok() == Some(code))
                        })
                    {
                        errors.push(format!("{path}.activator: {button} has a binding in gamepad.navi.modset[{other}]; a mod button only holds its modset"));
                    }
                }
                Err(error) => {
                    errors.push(format!("{path}.activator: {error}"));
                    valid = false;
                }
            }
        }
        // A chord combines modset keys: each input already holds a modset
        // of its own.
        if set.activator.len() > 1 {
            for button in &set.activator {
                if !is_modset_key(sets, button) {
                    errors.push(format!(
                        "{path}.activator: {button} is not a modset key; a chord combines modset keys"
                    ));
                }
            }
        }
        if valid && !set.activator.is_empty() && !activators.insert(codes.clone()) {
            errors.push(format!("{path}.activator must be unique"));
        }
        for button in set.bindings.keys() {
            if super::gamepad_button_code(button).is_ok_and(|code| modifiers.contains(&code)) {
                errors.push(format!(
                    "{path}.bindings.{button}: a mod button only holds its modset"
                ));
            }
        }
        super::collect(
            &mut errors,
            super::validate_navi_bindings(&set.bindings, &format!("{path}.bindings")),
        );
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modset_shape_defaults_labels_and_roundtrip() {
        let sets = default_modsets();
        assert!(validate_modsets(&sets).is_empty());
        assert_eq!(modset_label(&sets, 0), "LB");
        assert_eq!(modset_label(&sets, 1), "RB");
        let mut custom = sets.clone();
        custom[0].name = "Navigation".into();
        assert_eq!(modset_label(&custom, 0), "Navigation");
        assert_eq!(modset_label(&custom, 1), "RB");
        let config = super::super::GamepadNaviConfig::default();
        let restored =
            toml::from_str::<super::super::GamepadNaviConfig>(&toml::to_string(&config).unwrap())
                .unwrap();
        assert_eq!(restored, config);
        for old in [
            "[layers]",
            "[[layers.custom.hold_axes]]\naxis = 'ABS_Z'\nthreshold = 0.5",
        ] {
            assert!(toml::from_str::<super::super::GamepadNaviConfig>(old).is_err());
        }
        for old in [
            "l = {}",
            "ll = {}",
            "rr = {}",
            "l_r = {}",
            "r_l = {}",
            "double_tap_ms = 280",
        ] {
            assert!(toml::from_str::<GamepadXhbConfig>(old).is_err());
        }
    }
    #[test]
    fn omitted_names_derive_from_the_activator_labels() {
        let set = |activator: &[&str]| GamepadModsetConfig {
            name: String::new(),
            activator: activator.iter().map(|input| (*input).to_string()).collect(),
            bindings: BTreeMap::new(),
        };
        assert_eq!(set(&["BTN_TL"]).display_name(), "LB");
        assert_eq!(set(&["BTN_TR"]).display_name(), "RB");
        assert_eq!(set(&["ABS_Z"]).display_name(), "LT Pull");
        assert_eq!(set(&["ABS_RZ"]).display_name(), "RT Pull");
        assert_eq!(set(&["0x130"]).display_name(), "A");
        let mut named = set(&["BTN_TL"]);
        named.name = " Navigation ".into();
        assert_eq!(named.display_name(), "Navigation");
        let sets = vec![set(&["BTN_TL"]), set(&["BTN_TR"])];
        assert!(validate_modsets(&sets).is_empty());
        let mut duplicate = sets.clone();
        duplicate[1].name = "LB".into();
        assert!(
            validate_modsets(&duplicate)
                .iter()
                .any(|error| error.contains("name must be unique"))
        );
    }
    #[test]
    fn derived_names_are_not_stored_in_config_json() {
        let config: super::super::GamepadNaviConfig = toml::from_str(
            "modset = [{ activator = ['BTN_TL'], bindings = { BTN_SOUTH = 'key.q' } }]",
        )
        .unwrap();
        let json = serde_json::to_value(&config).unwrap();
        assert!(json["modset"][0].get("name").is_none(), "{json}");
        let saved = toml::to_string(&config).unwrap();
        assert!(!saved.contains("name"), "{saved}");
        let named: super::super::GamepadNaviConfig = toml::from_str(
            "modset = [{ name = 'LB', activator = ['BTN_TL'] }, { name = 'Nav', activator = ['BTN_TR'] }]",
        )
        .unwrap();
        let json = serde_json::to_value(&named).unwrap();
        assert!(json["modset"][0].get("name").is_none(), "{json}");
        assert_eq!(json["modset"][1]["name"], "Nav");
    }
    #[test]
    fn constraints_reject_alias_duplicates_axes_empty_and_loose_chords() {
        for (activator, expected) in [
            (vec![], "must contain 1 to 4 buttons or trigger axes"),
            (vec!["ABS_X"], "activator"),
            (vec!["BTN_TL", "BTN_TR"], "is not a modset key"),
            (vec!["ABS_Z", "ABS_RZ"], "is not a modset key"),
            (vec!["BTN_TL", "310"], "duplicate"),
            (
                vec!["BTN_SOUTH", "BTN_EAST", "BTN_NORTH", "BTN_WEST", "BTN_TL"],
                "must contain 1 to 4 buttons or trigger axes",
            ),
        ] {
            let sets = vec![GamepadModsetConfig {
                name: "Custom".into(),
                activator: activator.into_iter().map(str::to_string).collect(),
                bindings: BTreeMap::new(),
            }];
            let errors = validate_modsets(&sets);
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "{sets:?}: {errors:?}"
            );
        }
        let mut sets = default_modsets();
        sets.push(sets[0].clone());
        sets[0].name = "Left".into();
        sets.last_mut().unwrap().name = "Left".into();
        let errors = validate_modsets(&sets);
        assert!(
            errors
                .iter()
                .any(|error| error.contains("name must be unique"))
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("activator must be unique"))
        );
        sets.resize(9, sets[0].clone());
        assert!(validate_modsets(&sets)[0].contains("at most 8"));
        for ms in [149, 501] {
            assert!(
                !GamepadXhbConfig {
                    tap_ms: ms,
                    ..Default::default()
                }
                .validate_all()
                .is_empty()
            );
        }
        for ms in [150, 280, 500] {
            assert!(
                GamepadXhbConfig {
                    tap_ms: ms,
                    ..Default::default()
                }
                .validate_all()
                .is_empty()
            );
        }
    }

    #[test]
    fn xhb_defaults_round_trip_and_disabled_preserves_stored_modsets() {
        let defaults = GamepadXhbConfig::default();
        assert!(defaults.enabled);
        assert_eq!(defaults.activation, XhbActivation::Hold);
        assert_eq!(defaults.tap_ms, 280);
        assert!(!defaults.return_after_action);

        for activation in [
            XhbActivation::Hold,
            XhbActivation::Toggle,
            XhbActivation::Mixed,
        ] {
            let xhb = GamepadXhbConfig {
                enabled: false,
                activation,
                tap_ms: 210,
                return_after_action: true,
            };
            let restored: GamepadXhbConfig =
                toml::from_str(&toml::to_string(&xhb).unwrap()).unwrap();
            assert_eq!(restored, xhb);
        }

        let mut navi = super::super::GamepadNaviConfig::default();
        navi.xhb.enabled = false;
        let expected_modsets = navi.modset.clone();
        let restored: super::super::GamepadNaviConfig =
            toml::from_str(&toml::to_string(&navi).unwrap()).unwrap();
        assert!(!restored.xhb.enabled);
        assert_eq!(restored.modset, expected_modsets);
        assert!(restored.validate_all().is_empty());
    }

    #[test]
    fn default_modsets_match_spec_activators_order_and_bindings() {
        let sets = default_modsets();
        assert_eq!(sets.len(), 2);
        assert_eq!(sets[0].activator, vec!["BTN_TL"]);
        assert_eq!(sets[1].activator, vec!["BTN_TR"]);

        assert_eq!(
            sets[0].bindings,
            BTreeMap::from([
                ("BTN_DPAD_LEFT".into(), "niri.focus-workspace-prev".into()),
                ("BTN_DPAD_RIGHT".into(), "niri.focus-workspace-next".into()),
                ("BTN_DPAD_UP".into(), "niri.focus-window-prev".into()),
                ("BTN_DPAD_DOWN".into(), "niri.focus-window-next".into()),
            ])
        );
        let expected_movement = BTreeMap::from([
            (
                "BTN_DPAD_LEFT".into(),
                "niri.move-window-workspace-prev".into(),
            ),
            (
                "BTN_DPAD_RIGHT".into(),
                "niri.move-window-workspace-next".into(),
            ),
            ("BTN_DPAD_UP".into(), "niri.move-column-left".into()),
            ("BTN_DPAD_DOWN".into(), "niri.move-column-right".into()),
        ]);
        assert_eq!(sets[1].bindings, expected_movement);

        let single_axis = |axis: &str| GamepadModsetConfig {
            name: String::new(),
            activator: vec![axis.into()],
            bindings: BTreeMap::new(),
        };
        assert_eq!(single_axis("ABS_Z").display_name(), "LT Pull");
        assert_eq!(single_axis("ABS_RZ").display_name(), "RT Pull");
    }

    #[test]
    fn modset_validation_enforces_single_activator_aliases_invalid_axes_and_activator_bindings() {
        let entry =
            |name: &str, activator: &[&str], bindings: &[(&str, &str)]| GamepadModsetConfig {
                name: name.into(),
                activator: activator.iter().map(|input| (*input).into()).collect(),
                bindings: bindings
                    .iter()
                    .map(|(k, v)| ((*k).into(), (*v).into()))
                    .collect(),
            };

        // Eight valid single-activator modsets including numeric button codes and trigger axes.
        let eight = vec![
            entry("One", &["310"], &[("BTN_SOUTH", "key.a")]),
            entry("Two", &["0x137"], &[("BTN_SOUTH", "key.b")]),
            entry("Three", &["ABS_Z"], &[("BTN_SOUTH", "key.c")]),
            entry("Four", &["ABS_RZ"], &[("BTN_SOUTH", "key.d")]),
            entry("Five", &["BTN_THUMBL"], &[("BTN_SOUTH", "key.e")]),
            entry("Six", &["BTN_THUMBR"], &[("BTN_SOUTH", "key.f")]),
            entry("Seven", &["BTN_WEST"], &[("BTN_SOUTH", "key.g")]),
            entry("Eight", &["BTN_NORTH"], &[("BTN_SOUTH", "key.h")]),
        ];
        assert!(
            validate_modsets(&eight).is_empty(),
            "{:?}",
            validate_modsets(&eight)
        );

        // A chord needs every input to be a modset key of its own.
        for loose in [
            &["BTN_TL", "BTN_TR"][..],
            &["ABS_Z", "ABS_RZ"][..],
            &["BTN_TL", "ABS_Z"][..],
        ] {
            let errors = validate_modsets(&[entry("Multi", loose, &[])]);
            assert!(
                errors
                    .iter()
                    .any(|error| error.contains("is not a modset key")),
                "{loose:?}: {errors:?}"
            );
        }
        let chorded = vec![
            entry("Left", &["BTN_TL"], &[]),
            entry("Right", &["BTN_TR"], &[]),
            entry("Both", &["BTN_TL", "BTN_TR"], &[("BTN_SOUTH", "key.a")]),
        ];
        assert!(
            validate_modsets(&chorded).is_empty(),
            "{:?}",
            validate_modsets(&chorded)
        );
        // The same chord twice, in any order, is a duplicate.
        let mut twice = chorded.clone();
        twice.push(entry("Again", &["BTN_TR", "BTN_TL"], &[]));
        assert!(
            validate_modsets(&twice)
                .iter()
                .any(|error| error.contains("must be unique"))
        );

        // Non-trigger axes are rejected.
        for (bad_axis, expected) in [
            ("ABS_X", "only ABS_Z and ABS_RZ"),
            ("ABS_Y", "only ABS_Z and ABS_RZ"),
            ("ABS_RX", "only ABS_Z and ABS_RZ"),
            ("ABS_RY", "only ABS_Z and ABS_RZ"),
            ("ABS_HAT0X", "unknown gamepad axis"),
        ] {
            let errors = validate_modsets(&[entry("BadAxis", &[bad_axis], &[])]);
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "{bad_axis}: {errors:?}"
            );
        }

        // Cross-entry activator uniqueness rejects numeric aliases even with distinct names.
        let alias_collision = vec![
            entry("First", &["BTN_TL"], &[]),
            entry("Second", &["310"], &[]),
        ];
        let errors = validate_modsets(&alias_collision);
        assert!(
            errors
                .iter()
                .any(|error| error.contains("activator must be unique")),
            "{errors:?}"
        );

        // Activator buttons cannot have modset-table actions in their own or another modset,
        // including via numeric alias.
        for bad_sets in [
            vec![entry("OwnName", &["BTN_TL"], &[("BTN_TL", "key.a")])],
            vec![entry("OwnAlias", &["BTN_TL"], &[("310", "key.a")])],
            vec![
                entry("Left", &["BTN_TL"], &[]),
                entry("Right", &["BTN_TR"], &[("BTN_TL", "key.a")]),
            ],
        ] {
            let errors = validate_modsets(&bad_sets);
            assert!(
                errors
                    .iter()
                    .any(|error| error.contains("a mod button only holds its modset")),
                "{bad_sets:?}: {errors:?}"
            );
        }
    }
}
