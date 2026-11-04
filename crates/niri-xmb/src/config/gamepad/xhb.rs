//! Configurable mod sets. Base remains `navi.bindings`.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const XHB_TAP_MIN_MS: u64 = 150;
pub const XHB_TAP_MAX_MS: u64 = 500;
pub const MODSET_MAX_COUNT: usize = 8;
pub const MODSET_MAX_BUTTONS: usize = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum XhbActivation {
    #[default]
    Hold,
    Toggle,
    Mixed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GamepadModsetConfig {
    pub name: String,
    pub activator: Vec<String>,
    #[serde(default)]
    pub bindings: BTreeMap<String, String>,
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
        entry("Mod set 1", &["BTN_TL"], &navigation),
        entry("Mod set 2", &["BTN_TR"], &movement),
        // Keep monitor actions ahead of the composed button entry on a tie.
        entry(
            "Monitors",
            &["ABS_Z", "ABS_RZ"],
            &[
                ("BTN_DPAD_LEFT", "niri.focus-monitor-prev"),
                ("BTN_DPAD_RIGHT", "niri.focus-monitor-next"),
                ("BTN_DPAD_UP", "niri.move-window-monitor-prev"),
                ("BTN_DPAD_DOWN", "niri.move-window-monitor-next"),
                ("BTN_SOUTH", "niri.focus-monitor-next"),
            ],
        ),
        // The old equal-size fallback selected the window map.
        entry("Combined", &["BTN_TL", "BTN_TR"], &movement),
    ]
}

/// Composed entries derive their visible label from single-button entries.
/// If any component has no single-button entry, use the physical button names.
pub fn modset_label(sets: &[GamepadModsetConfig], index: usize) -> String {
    let Some(set) = sets.get(index) else {
        return String::new();
    };
    if set.activator.len() == 1 {
        return set.name.clone();
    }
    let components: Option<Vec<_>> = set
        .activator
        .iter()
        .map(|button| {
            let code = super::gamepad_modset_input(button).ok()?;
            sets.iter()
                .find(|single| {
                    single.activator.len() == 1
                        && super::gamepad_modset_input(&single.activator[0]).ok() == Some(code)
                })
                .map(|single| single.name.clone())
        })
        .collect();
    components
        .unwrap_or_else(|| set.activator.clone())
        .join(" + ")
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
    pub overlay: bool,
    /// Show Base between activations in Desktop mode.
    pub overlay_always: bool,
}

impl Default for GamepadXhbConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            activation: XhbActivation::Hold,
            tap_ms: 280,
            return_after_action: false,
            overlay: true,
            overlay_always: false,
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
        if set.name.trim().is_empty() {
            errors.push(format!("{path}.name must not be empty"));
        } else if !names.insert(set.name.trim()) {
            errors.push(format!("{path}.name must be unique"));
        }
        if set.activator.is_empty() || set.activator.len() > MODSET_MAX_BUTTONS {
            errors.push(format!("{path}.activator must contain 1 to {MODSET_MAX_BUTTONS} distinct buttons or trigger axes"));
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
                        errors.push(format!("{path}.activator: {button} has a binding in gamepad.navi.modset[{other}]; mod buttons keep their Base tap"));
                    }
                }
                Err(error) => {
                    errors.push(format!("{path}.activator: {error}"));
                    valid = false;
                }
            }
        }
        if valid && !codes.is_empty() && !activators.insert(codes) {
            errors.push(format!(
                "{path}.activator must be unique regardless of button order"
            ));
        }
        for button in set.bindings.keys() {
            if super::gamepad_button_code(button).is_ok_and(|code| modifiers.contains(&code)) {
                errors.push(format!("{path}.bindings.{button}: mod buttons keep their Base tap; configure it in gamepad.navi.bindings"));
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
        assert_eq!(modset_label(&sets, 3), "Mod set 1 + Mod set 2");
        let mut custom = sets.clone();
        custom[0].name = "Navigation".into();
        assert_eq!(modset_label(&custom, 3), "Navigation + Mod set 2");
        custom.remove(0);
        assert_eq!(modset_label(&custom, 2), "BTN_TL + BTN_TR");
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
    fn constraints_reject_alias_duplicates_axes_empty_and_oversized_entries() {
        for (activator, expected) in [
            (vec![], "1 to 4"),
            (vec!["ABS_X"], "activator"),
            (vec!["BTN_TL", "310"], "duplicate"),
            (
                vec!["BTN_SOUTH", "BTN_EAST", "BTN_NORTH", "BTN_WEST", "BTN_TL"],
                "1 to 4",
            ),
        ] {
            let sets = vec![GamepadModsetConfig {
                name: "Custom".into(),
                activator: activator.into_iter().map(str::to_string).collect(),
                bindings: BTreeMap::new(),
            }];
            assert!(
                validate_modsets(&sets)
                    .iter()
                    .any(|error| error.contains(expected))
            );
        }
        let mut sets = default_modsets();
        sets.push(sets[2].clone());
        sets.last_mut().unwrap().activator.reverse();
        let errors = validate_modsets(&sets);
        assert!(
            errors
                .iter()
                .any(|error| error.contains("name must be unique"))
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("regardless of button order"))
        );
        sets[0].name = " ".into();
        assert!(
            validate_modsets(&sets)
                .iter()
                .any(|error| error.contains("name must not be empty"))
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
}
