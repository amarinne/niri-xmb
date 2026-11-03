//! Fixed shoulder-button sets. Base remains `navi.bindings`.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const XHB_DOUBLE_TAP_MIN_MS: u64 = 150;
pub const XHB_DOUBLE_TAP_MAX_MS: u64 = 500;

/// How a shoulder set stays selected. `Hold` matches the original behaviour,
/// `Toggle` latches on a clean tap, and `Mixed` holds while pressed and latches
/// on a clean tap shorter than `double_tap_ms`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum XhbActivation {
    #[default]
    Hold,
    Toggle,
    Mixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XhbSet {
    L,
    R,
    Ll,
    Rr,
    LThenR,
    RThenL,
}

impl XhbSet {
    pub const ALL: [Self; 6] = [
        Self::L,
        Self::R,
        Self::Ll,
        Self::Rr,
        Self::LThenR,
        Self::RThenL,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::L => "l",
            Self::R => "r",
            Self::Ll => "ll",
            Self::Rr => "rr",
            Self::LThenR => "l_r",
            Self::RThenL => "r_l",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::L => "L",
            Self::R => "R",
            Self::Ll => "LL",
            Self::Rr => "RR",
            Self::LThenR => "L>R",
            Self::RThenL => "R<L",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GamepadXhbConfig {
    pub enabled: bool,
    pub activation: XhbActivation,
    pub double_tap_ms: u64,
    /// Return to Base after an action from the active set: LL/RR fall back to
    /// L/R for the rest of the hold, and a Toggle/Mixed latch clears.
    pub return_after_action: bool,
    /// Show the passive binding guide while a shoulder is held.
    pub overlay: bool,
    /// Keep both sides visible in Desktop mode, including between holds.
    pub overlay_always: bool,
    pub l: BTreeMap<String, String>,
    pub r: BTreeMap<String, String>,
    pub ll: BTreeMap<String, String>,
    pub rr: BTreeMap<String, String>,
    pub l_r: BTreeMap<String, String>,
    pub r_l: BTreeMap<String, String>,
}

impl Default for GamepadXhbConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            activation: XhbActivation::Hold,
            double_tap_ms: 280,
            return_after_action: false,
            overlay: true,
            overlay_always: false,
            l: BTreeMap::new(),
            r: BTreeMap::new(),
            ll: BTreeMap::new(),
            rr: BTreeMap::new(),
            l_r: BTreeMap::new(),
            r_l: BTreeMap::new(),
        }
    }
}

impl GamepadXhbConfig {
    pub fn bindings(&self, set: XhbSet) -> &BTreeMap<String, String> {
        match set {
            XhbSet::L => &self.l,
            XhbSet::R => &self.r,
            XhbSet::Ll => &self.ll,
            XhbSet::Rr => &self.rr,
            XhbSet::LThenR => &self.l_r,
            XhbSet::RThenL => &self.r_l,
        }
    }

    pub(super) fn validate_all(&self) -> Vec<String> {
        let mut errors = Vec::new();
        if !(XHB_DOUBLE_TAP_MIN_MS..=XHB_DOUBLE_TAP_MAX_MS).contains(&self.double_tap_ms) {
            errors.push(format!("gamepad.navi.xhb.double_tap_ms must be between {XHB_DOUBLE_TAP_MIN_MS} and {XHB_DOUBLE_TAP_MAX_MS}"));
        }
        for set in XhbSet::ALL {
            for button in self.bindings(set).keys() {
                if super::gamepad_button_code(button).is_ok_and(|code| {
                    [evdev::KeyCode::BTN_TL.0, evdev::KeyCode::BTN_TR.0].contains(&code)
                }) {
                    errors.push(format!("gamepad.navi.xhb.{}.{button}: L1 and R1 are set modifiers; configure their tap in gamepad.navi.bindings", set.key()));
                }
            }
            super::collect(
                &mut errors,
                super::validate_navi_bindings(
                    self.bindings(set),
                    &format!("gamepad.navi.xhb.{}", set.key()),
                ),
            );
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_shape_and_range_validate() {
        for ms in [150, 280, 500] {
            let config = GamepadXhbConfig {
                double_tap_ms: ms,
                ..Default::default()
            };
            assert!(config.validate_all().is_empty());
        }
        for ms in [0, 149, 501] {
            let config = GamepadXhbConfig {
                double_tap_ms: ms,
                ..Default::default()
            };
            assert_eq!(
                config.validate_all(),
                ["gamepad.navi.xhb.double_tap_ms must be between 150 and 500"]
            );
        }
        assert!(toml::from_str::<GamepadXhbConfig>("mystery = {}\n").is_err());
        let mut config = GamepadXhbConfig::default();
        config.ll.insert("310".into(), "key.a".into());
        assert!(
            config
                .validate_all()
                .iter()
                .any(|error| error.contains("set modifiers"))
        );
        config.ll.clear();
        config.ll.insert("BTN_SOUTH".into(), "invalid".into());
        assert!(
            config
                .validate_all()
                .iter()
                .any(|error| error.contains("gamepad.navi.xhb.ll.BTN_SOUTH"))
        );
    }
    #[test]
    fn activation_and_return_after_action_default_and_round_trip() {
        let config = GamepadXhbConfig::default();
        assert_eq!(config.activation, XhbActivation::Hold);
        assert!(!config.return_after_action);
        let parsed: GamepadXhbConfig = toml::from_str(
            r#"
activation = "toggle"
return_after_action = true
"#,
        )
        .unwrap();
        assert_eq!(parsed.activation, XhbActivation::Toggle);
        assert!(parsed.return_after_action);
        let serialized = toml::to_string(&parsed).unwrap();
        let restored: GamepadXhbConfig = toml::from_str(&serialized).unwrap();
        assert_eq!(restored, parsed);
        for (mode, expected) in [
            ("hold", XhbActivation::Hold),
            ("mixed", XhbActivation::Mixed),
        ] {
            let parsed: GamepadXhbConfig =
                toml::from_str(&format!("activation = \"{mode}\"\n")).unwrap();
            assert_eq!(parsed.activation, expected);
        }
        assert!(toml::from_str::<GamepadXhbConfig>("activation = \"double\"\n").is_err());
    }
    #[test]
    fn omitted_xhb_keeps_custom_button_and_trigger_layers_through_migration() {
        let mut config: super::super::GamepadConfig = toml::from_str(
            r#"
[navi.layers.custom]
hold = ["BTN_TL"]
[navi.layers.custom.bindings]
BTN_SOUTH = "key.q"
[navi.layers.triggers]
hold = ["ABS_Z", "ABS_RZ"]
[navi.layers.triggers.bindings]
BTN_EAST = "key.w"
"#,
        )
        .unwrap();
        let layers = config.navi.layers.clone();
        config.migrate();
        assert_eq!(config.navi.layers, layers);
        assert_eq!(config.navi.xhb, GamepadXhbConfig::default());
        let serialized = toml::to_string(&config).unwrap();
        let restored: super::super::GamepadConfig = toml::from_str(&serialized).unwrap();
        assert_eq!(restored.navi, config.navi);
    }
}
