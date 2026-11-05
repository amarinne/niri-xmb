//! Popup input vocabulary shared by configuration, real keys, and pad readers.
use super::gamepad_button_code;
use anyhow::{Context, Result};
use evdev::KeyCode;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PopupVerb {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Next,
    Previous,
    Close,
}

impl PopupVerb {
    pub const ALL: [Self; 8] = [
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::Confirm,
        Self::Next,
        Self::Previous,
        Self::Close,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
            Self::Confirm => "confirm",
            Self::Next => "next",
            Self::Previous => "previous",
            Self::Close => "close",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|verb| verb.name() == name)
    }
}

/// Which face button `auto` uses for Confirm, independent of controller layout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PopupConfirmButton {
    #[default]
    Cross,
    Circle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PopupBinding {
    /// XKB keysym names (ISO_Left_Tab is Shift+Tab). ASCII letters ignore case.
    pub keys: Vec<String>,
    /// Evdev names/codes; `auto` follows `gamepad.popup_confirm_button`.
    pub buttons: Vec<String>,
}

pub fn popup_keysym(name: &str) -> Result<u32> {
    let name = match name {
        "Enter" => "Return",
        "Esc" => "Escape",
        "Shift+Tab" => "ISO_Left_Tab",
        name => name,
    };
    if name.is_empty() || name.contains('\0') {
        anyhow::bail!("unknown popup key {name:?}; use an XKB keysym name");
    }
    let sym = xkbcommon::xkb::keysym_from_name(name, xkbcommon::xkb::KEYSYM_NO_FLAGS).raw();
    anyhow::ensure!(
        sym != 0,
        "unknown popup key {name:?}; use an XKB keysym name"
    );
    Ok(sym)
}

/// Maximum number of keyboard inputs for one popup verb.
pub const POPUP_MAX_KEYS: usize = 8;

fn matching_keysym(keysym: u32) -> u32 {
    // The compositor sends W for Shift+w or Caps Lock+w. Keep navigation
    // stable for ASCII letters, while Tab and ISO_Left_Tab stay distinct.
    if (u32::from('A')..=u32::from('Z')).contains(&keysym) {
        keysym + u32::from('a') - u32::from('A')
    } else {
        keysym
    }
}

pub fn popup_verb_for_keysym(
    table: &BTreeMap<String, PopupBinding>,
    keysym: u32,
) -> Option<PopupVerb> {
    table.iter().find_map(|(name, binding)| {
        (binding.keys.iter().any(|key| {
            popup_keysym(key).ok().map(matching_keysym) == Some(matching_keysym(keysym))
        }))
        .then(|| PopupVerb::parse(name))
        .flatten()
    })
}

fn button_code(name: &str, verb: PopupVerb, confirm_button: PopupConfirmButton) -> Result<u16> {
    if name != "auto" {
        return gamepad_button_code(name);
    }
    let circle = confirm_button == PopupConfirmButton::Circle;
    match verb {
        PopupVerb::Confirm => Ok(if circle {
            KeyCode::BTN_EAST.0
        } else {
            KeyCode::BTN_SOUTH.0
        }),
        PopupVerb::Close => Ok(if circle {
            KeyCode::BTN_SOUTH.0
        } else {
            KeyCode::BTN_EAST.0
        }),
        _ => anyhow::bail!("auto is available only for confirm and close"),
    }
}

pub fn popup_button_map(
    table: &BTreeMap<String, PopupBinding>,
    confirm_button: PopupConfirmButton,
) -> Result<HashMap<u16, PopupVerb>> {
    let mut map = HashMap::new();
    for (name, binding) in table {
        let verb = PopupVerb::parse(name)
            .with_context(|| format!("gamepad.popup.{name}: unknown popup verb"))?;
        for button in &binding.buttons {
            map.insert(button_code(button, verb, confirm_button)?, verb);
        }
    }
    Ok(map)
}

pub(super) fn validate_popup(
    table: &BTreeMap<String, PopupBinding>,
    confirm_button: PopupConfirmButton,
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut keys = HashMap::new();
    for verb in PopupVerb::ALL {
        if !table.contains_key(verb.name()) {
            errors.push(format!("gamepad.popup.{}: missing popup verb", verb.name()));
        }
    }
    for (name, binding) in table {
        let Some(verb) = PopupVerb::parse(name) else {
            errors.push(format!("gamepad.popup.{name}: unknown popup verb"));
            continue;
        };
        let path = format!("gamepad.popup.{name}");
        if binding.keys.is_empty() || binding.keys.len() > POPUP_MAX_KEYS {
            errors.push(format!(
                "{path}.keys: must contain between 1 and {POPUP_MAX_KEYS} popup keys"
            ));
        }
        for key in &binding.keys {
            match popup_keysym(key) {
                Ok(keysym) => {
                    if let Some(first) = keys.insert(matching_keysym(keysym), name) {
                        errors.push(format!(
                            "{path}.keys: duplicate popup key {key:?}; already bound to gamepad.popup.{first}.keys (ASCII letters ignore case)"
                        ));
                    }
                }
                Err(error) => errors.push(format!("{path}.keys: {error:#}")),
            }
        }
        if binding.buttons.is_empty() {
            errors.push(format!(
                "{path}.buttons: must contain at least one gamepad button"
            ));
        }
        for button in &binding.buttons {
            if let Err(error) = button_code(button, verb, confirm_button) {
                errors.push(format!("{path}.buttons: {error:#}"));
            }
        }
    }
    // Reject collisions for the selected button, including numeric aliases.
    {
        let mut buttons = HashSet::new();
        for (name, binding) in table {
            let Some(verb) = PopupVerb::parse(name) else {
                continue;
            };
            for button in &binding.buttons {
                if let Ok(code) = button_code(button, verb, confirm_button)
                    && !buttons.insert(code)
                {
                    let error = format!(
                        "gamepad.popup.{name}.buttons: duplicate gamepad button {button:?} ({code:#06x}, {confirm_button:?})"
                    );
                    if !errors.contains(&error) {
                        errors.push(error);
                    }
                }
            }
        }
    }
    errors
}

pub fn default_popup_bindings() -> BTreeMap<String, PopupBinding> {
    [
        ("up", "Up", vec!["BTN_DPAD_UP"]),
        ("down", "Down", vec!["BTN_DPAD_DOWN"]),
        ("left", "Left", vec!["BTN_DPAD_LEFT"]),
        ("right", "Right", vec!["BTN_DPAD_RIGHT"]),
        ("confirm", "Return", vec!["auto", "BTN_NORTH"]),
        ("next", "Tab", vec!["BTN_TR"]),
        ("previous", "ISO_Left_Tab", vec!["BTN_TL"]),
        ("close", "Escape", vec!["auto", "BTN_SELECT"]),
    ]
    .into_iter()
    .map(|(verb, key, buttons)| {
        (
            verb.into(),
            PopupBinding {
                keys: vec![key.into()],
                buttons: buttons.into_iter().map(str::to_string).collect(),
            },
        )
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, GamepadHints, GamepadPreset};

    #[test]
    fn popup_defaults_preserve_keys_and_shoulders() {
        let table = default_popup_bindings();
        assert!(validate_popup(&table, PopupConfirmButton::Cross).is_empty());
        for (name, key) in [
            ("up", 0xff52),
            ("down", 0xff54),
            ("left", 0xff51),
            ("right", 0xff53),
            ("confirm", 0xff0d),
            ("next", 0xff09),
            ("previous", 0xfe20),
            ("close", 0xff1b),
        ] {
            assert_eq!(popup_verb_for_keysym(&table, key), PopupVerb::parse(name));
        }
        for confirm_button in [PopupConfirmButton::Cross, PopupConfirmButton::Circle] {
            let map = popup_button_map(&table, confirm_button).unwrap();
            assert_eq!(map[&KeyCode::BTN_TL.0], PopupVerb::Previous);
            assert_eq!(map[&KeyCode::BTN_TR.0], PopupVerb::Next);
        }
    }

    #[test]
    fn popup_defaults_pin_cross_and_circle_on_every_layout() {
        for hints in [
            GamepadHints::Auto,
            GamepadHints::Xbox,
            GamepadHints::Playstation,
            GamepadHints::Nintendo,
        ] {
            for (setting, confirm, close) in [
                (
                    PopupConfirmButton::Cross,
                    KeyCode::BTN_SOUTH,
                    KeyCode::BTN_EAST,
                ),
                (
                    PopupConfirmButton::Circle,
                    KeyCode::BTN_EAST,
                    KeyCode::BTN_SOUTH,
                ),
            ] {
                let mut config = Config::default();
                assert_eq!(
                    config.gamepad.popup_confirm_button,
                    PopupConfirmButton::Cross
                );
                config.gamepad.button_glyphs = hints;
                config.gamepad.popup_confirm_button = setting;
                config.validate().unwrap();
                let map =
                    popup_button_map(&config.gamepad.popup, config.gamepad.popup_confirm_button)
                        .unwrap();
                assert_eq!(map[&confirm.0], PopupVerb::Confirm);
                assert_eq!(map[&close.0], PopupVerb::Close);
                assert_eq!(map[&KeyCode::BTN_NORTH.0], PopupVerb::Confirm);
                assert_eq!(map[&KeyCode::BTN_SELECT.0], PopupVerb::Close);
                assert!(!map.contains_key(&KeyCode::BTN_WEST.0));
                // The owner's explicit lists override either setting.
                config.gamepad.popup.get_mut("confirm").unwrap().buttons =
                    vec!["BTN_NORTH".into(), "BTN_SOUTH".into()];
                config.gamepad.popup.get_mut("close").unwrap().buttons =
                    vec!["BTN_EAST".into(), "BTN_SELECT".into()];
                config.validate().unwrap();
                let map =
                    popup_button_map(&config.gamepad.popup, config.gamepad.popup_confirm_button)
                        .unwrap();
                assert_eq!(map[&KeyCode::BTN_SOUTH.0], PopupVerb::Confirm);
                assert_eq!(map[&KeyCode::BTN_EAST.0], PopupVerb::Close);
            }
        }
        assert!(toml::from_str::<Config>("[gamepad]\npopup_confirm_button = 'triangle'").is_err());
    }

    #[test]
    fn popup_keys_and_buttons_are_independent_of_desktop_and_preset() {
        let mut config = Config::default();
        config.gamepad.popup.get_mut("up").unwrap().keys = vec!["w".into()];
        config.gamepad.popup.get_mut("up").unwrap().buttons = vec!["0x2f0".into()];
        config.validate().unwrap();
        assert_eq!(
            popup_verb_for_keysym(&config.gamepad.popup, u32::from('w')),
            Some(PopupVerb::Up)
        );
        assert_eq!(popup_verb_for_keysym(&config.gamepad.popup, 0xff52), None);
        let before = config.gamepad.navi.clone();
        for preset in [
            GamepadPreset::None,
            GamepadPreset::Xbox,
            GamepadPreset::Ds4,
            GamepadPreset::Flydigi,
        ] {
            config.gamepad.preset = preset;
            assert_eq!(
                popup_button_map(&config.gamepad.popup, config.gamepad.popup_confirm_button)
                    .unwrap()[&0x2f0],
                PopupVerb::Up
            );
            assert_eq!(config.gamepad.navi, before);
        }
        let roundtrip: Config = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(roundtrip.gamepad.popup, config.gamepad.popup);
    }

    #[test]
    fn popup_second_key_accepts_real_keyboard_case_without_changing_tab() {
        let mut config = Config::default();
        config
            .gamepad
            .popup
            .get_mut("up")
            .unwrap()
            .keys
            .push("w".into());
        config.validate().unwrap();
        for key in ["Up", "w", "W"] {
            assert_eq!(
                popup_verb_for_keysym(&config.gamepad.popup, popup_keysym(key).unwrap()),
                Some(PopupVerb::Up)
            );
        }
        assert_eq!(
            popup_verb_for_keysym(&config.gamepad.popup, 0xff09),
            Some(PopupVerb::Next)
        );
        assert_eq!(
            popup_verb_for_keysym(&config.gamepad.popup, 0xfe20),
            Some(PopupVerb::Previous)
        );
        let context = xkbcommon::xkb::Context::new(xkbcommon::xkb::CONTEXT_NO_FLAGS);
        let keymap = xkbcommon::xkb::Keymap::new_from_names(
            &context,
            "evdev",
            "pc105",
            "us",
            "",
            None,
            xkbcommon::xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .unwrap();
        let mut state = xkbcommon::xkb::State::new(&keymap);
        let w = xkbcommon::xkb::Keycode::new(25); // evdev KEY_W + 8, as in Wayland.
        assert_eq!(state.key_get_one_sym(w).raw(), u32::from('w'));
        assert_eq!(
            popup_verb_for_keysym(&config.gamepad.popup, state.key_get_one_sym(w).raw()),
            Some(PopupVerb::Up)
        );
        state.update_key(
            xkbcommon::xkb::Keycode::new(50),
            xkbcommon::xkb::KeyDirection::Down,
        );
        assert_eq!(state.key_get_one_sym(w).raw(), u32::from('W'));
        assert_eq!(
            popup_verb_for_keysym(&config.gamepad.popup, state.key_get_one_sym(w).raw()),
            Some(PopupVerb::Up)
        );
        config
            .gamepad
            .popup
            .get_mut("down")
            .unwrap()
            .keys
            .push("W".into());
        let errors = config.validate_all().join("\n");
        assert!(
            errors.contains("gamepad.popup.up.keys: duplicate popup key"),
            "{errors}"
        );
        assert!(errors.contains("gamepad.popup.down.keys"), "{errors}");
    }

    #[test]
    fn popup_keys_reject_empty_excess_duplicate_and_alias_entries() {
        for keys in [
            vec![],
            vec!["w"; POPUP_MAX_KEYS + 1],
            vec!["w", "W"],
            vec!["Enter", "Return"],
        ] {
            let mut config = Config::default();
            config.gamepad.popup.get_mut("confirm").unwrap().keys =
                keys.iter().map(|key| (*key).into()).collect();
            let errors = config.validate_all().join("\n");
            assert!(errors.contains("gamepad.popup.confirm.keys"), "{errors}");
            if keys.is_empty() || keys.len() > POPUP_MAX_KEYS {
                assert!(errors.contains("between 1 and 8"), "{errors}");
            } else {
                assert!(errors.contains("duplicate popup key"), "{errors}");
            }
        }
        let mut config = Config::default();
        config.gamepad.popup.get_mut("up").unwrap().keys = (b'a'..=b'h')
            .map(|key| char::from(key).to_string())
            .collect();
        config.validate().unwrap();
        assert!(
            toml::from_str::<Config>("[gamepad.popup.up]\nkey = 'Up'\nbuttons = ['BTN_DPAD_UP']")
                .is_err()
        );
    }

    #[test]
    fn popup_validation_rejects_unknown_missing_duplicate_and_empty_fields() {
        for (verb, field, value, expected) in [
            (
                "up",
                "keys",
                serde_json::json!(["Up", "not_a_keysym"]),
                "gamepad.popup.up.keys: unknown popup key \"not_a_keysym\"",
            ),
            (
                "up",
                "keys",
                serde_json::json!(["Down"]),
                "gamepad.popup.up.keys: duplicate popup key",
            ),
            (
                "up",
                "buttons",
                serde_json::json!([]),
                "gamepad.popup.up.buttons: must contain",
            ),
            (
                "up",
                "buttons",
                serde_json::json!(["NOT_A_BUTTON"]),
                "gamepad.popup.up.buttons: unknown gamepad button",
            ),
            (
                "up",
                "buttons",
                serde_json::json!(["0x131"]),
                "duplicate gamepad button",
            ),
            (
                "up",
                "buttons",
                serde_json::json!(["auto"]),
                "auto is available only",
            ),
        ] {
            let mut model = serde_json::to_value(Config::default()).unwrap();
            model["gamepad"]["popup"][verb][field] = value;
            let config: Config = serde_json::from_value(model).unwrap();
            assert!(
                config.validate_all().iter().any(|e| e.contains(expected)),
                "{:?}",
                config.validate_all()
            );
        }
        let mut config = Config::default();
        let up = config.gamepad.popup.remove("up").unwrap();
        config.gamepad.popup.insert("jump".into(), up);
        let errors = config.validate_all().join("\n");
        assert!(errors.contains("gamepad.popup.up: missing popup verb"));
        assert!(errors.contains("gamepad.popup.jump: unknown popup verb"));
        assert!(toml::from_str::<Config>("[gamepad.buttons]\nBTN_SOUTH = 'confirm'").is_err());
    }
}
