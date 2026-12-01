//! The popup's eight verbs as studio input.
//!
//! Keyboard verbs come from the keys that the saved config binds in
//! `[gamepad.popup]`; unsaved edits never change navigation. Pad verbs arrive
//! from the daemon as `verb` frames on the live socket. Both sources reach
//! `StudioApp::apply_verb`.

use crate::StudioApp;
use crate::takeover::TakeoverRole;
use eframe::egui::{self, Key, Modifiers};
use niri_xmb::config::{
    Config, PopupBinding, PopupConfirmButton, default_popup_bindings, popup_keysym,
};
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) use niri_xmb::config::PopupVerb as Verb;

/// Where a verb came from. Confirm on a text, number, or colour field opens
/// the on-screen tool for a pad, but starts native editing for a keyboard.
/// The hint bar names the inputs of the last source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VerbSource {
    Keyboard,
    Pad,
}

/// How Shift must be held for a key to match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShiftRule {
    /// Shift is ignored, like the daemon's case-insensitive letters.
    Any,
    /// `Tab`: plain Tab only.
    Without,
    /// `ISO_Left_Tab`: Shift+Tab only.
    With,
}

/// One egui key press that stands for an XKB keysym.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeyChord {
    pub key: Key,
    pub shift: ShiftRule,
}

impl KeyChord {
    const fn any(key: Key) -> Self {
        Self {
            key,
            shift: ShiftRule::Any,
        }
    }

    /// Whether a pressed key with these modifiers matches. Ctrl and Command
    /// never match, so accelerators such as Ctrl+Z keep their keys; Alt is
    /// ignored like `consume_key` does.
    pub(crate) fn matches(self, key: Key, modifiers: Modifiers) -> bool {
        key == self.key
            && !modifiers.ctrl
            && !modifiers.command
            && !modifiers.mac_cmd
            && match self.shift {
                ShiftRule::Any => true,
                ShiftRule::Without => !modifiers.shift,
                ShiftRule::With => modifiers.shift,
            }
    }

    /// Escape and function keys never type or edit text, so they still act
    /// while a native text field owns the keyboard.
    pub(crate) fn passes_text_editing(self) -> bool {
        self.key == Key::Escape || is_function_key(self.key)
    }

    /// The short keycap name for the hint bar.
    pub(crate) fn label(self) -> String {
        match (self.key, self.shift) {
            (Key::Tab, ShiftRule::With) => "Shift+Tab".to_string(),
            (Key::Escape, _) => "Esc".to_string(),
            (Key::ArrowUp, _) => "Up".to_string(),
            (Key::ArrowDown, _) => "Down".to_string(),
            (Key::ArrowLeft, _) => "Left".to_string(),
            (Key::ArrowRight, _) => "Right".to_string(),
            (key, _) => key.symbol_or_name().to_string(),
        }
    }
}

fn is_function_key(key: Key) -> bool {
    key.name()
        .strip_prefix('F')
        .is_some_and(|number| number.parse::<u8>().is_ok())
}

/// The egui key for an XKB keysym name, or `None` when egui cannot read it
/// (keypad keys, media keys, non-ASCII symbols) or the name is not a keysym.
pub(crate) fn chord_for_keysym(name: &str) -> Option<KeyChord> {
    let keysym = popup_keysym(name).ok()?;
    let key = match keysym {
        0xff09 => {
            return Some(KeyChord {
                key: Key::Tab,
                shift: ShiftRule::Without,
            });
        }
        0xfe20 => {
            return Some(KeyChord {
                key: Key::Tab,
                shift: ShiftRule::With,
            });
        }
        0xff08 => Key::Backspace,
        0xff0d => Key::Enter,
        0xff1b => Key::Escape,
        0xff50 => Key::Home,
        0xff51 => Key::ArrowLeft,
        0xff52 => Key::ArrowUp,
        0xff53 => Key::ArrowRight,
        0xff54 => Key::ArrowDown,
        0xff55 => Key::PageUp,
        0xff56 => Key::PageDown,
        0xff57 => Key::End,
        0xff63 => Key::Insert,
        0xffff => Key::Delete,
        // F1..F35 are contiguous in both XKB and egui's naming.
        0xffbe..=0xffe0 => Key::from_name(&format!("F{}", keysym - 0xffbe + 1))?,
        // Printable ASCII keysyms equal their character code.
        0x20..=0x7e => Key::from_name(&char::from_u32(keysym)?.to_string())?,
        _ => return None,
    };
    Some(KeyChord::any(key))
}

/// The configured key names that are valid keysyms but that egui cannot
/// read, for the warning at Popup > Inputs.
pub(crate) fn unreadable_keys(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|name| popup_keysym(name).is_ok() && chord_for_keysym(name).is_none())
        .map(str::to_string)
        .collect()
}

/// Keyboard chords and pad buttons per verb, resolved once from the saved
/// config.
#[derive(Clone, Debug)]
pub(crate) struct VerbKeys {
    chords: Vec<(Verb, KeyChord)>,
    /// First pad button name per verb, with `auto` resolved.
    buttons: Vec<(Verb, String)>,
}

impl Default for VerbKeys {
    fn default() -> Self {
        Self::from_table(&default_popup_bindings())
    }
}

impl VerbKeys {
    pub(crate) fn from_table(table: &BTreeMap<String, PopupBinding>) -> Self {
        Self::from_parts(table, PopupConfirmButton::default())
    }

    fn from_parts(table: &BTreeMap<String, PopupBinding>, confirm: PopupConfirmButton) -> Self {
        let circle = confirm == PopupConfirmButton::Circle;
        let buttons = Verb::ALL
            .iter()
            .filter_map(|verb| {
                let first = table.get(verb.name())?.buttons.first()?;
                let name = match (first.as_str(), verb, circle) {
                    ("auto", Verb::Confirm, false) | ("auto", Verb::Close, true) => "BTN_SOUTH",
                    ("auto", _, _) => "BTN_EAST",
                    (name, _, _) => name,
                };
                Some((*verb, name.to_string()))
            })
            .collect();
        let mut chords = Vec::new();
        for verb in Verb::ALL {
            for key in table
                .get(verb.name())
                .map(|binding| binding.keys.as_slice())
                .unwrap_or_default()
            {
                if let Some(chord) = chord_for_keysym(key) {
                    chords.push((verb, chord));
                }
            }
        }
        Self { chords, buttons }
    }

    /// The saved model's popup table. A missing table, or one the daemon
    /// validator rejects, falls back to the daemon's built-in defaults.
    pub(crate) fn from_saved(model: &Value) -> Self {
        let mut config = Config::default();
        let gamepad = &model["gamepad"];
        let Ok(popup) = serde_json::from_value(gamepad["popup"].clone()) else {
            return Self::default();
        };
        config.gamepad.popup = popup;
        config.gamepad.popup_confirm_button =
            serde_json::from_value(gamepad["popup_confirm_button"].clone()).unwrap_or_default();
        if config
            .validate_all()
            .iter()
            .any(|error| error.starts_with("gamepad.popup"))
        {
            return Self::default();
        }
        Self::from_parts(&config.gamepad.popup, config.gamepad.popup_confirm_button)
    }

    /// The verb a pressed key stands for.
    pub(crate) fn lookup(&self, key: Key, modifiers: Modifiers) -> Option<(Verb, KeyChord)> {
        self.chords
            .iter()
            .find(|(_, chord)| chord.matches(key, modifiers))
            .copied()
    }

    /// The first readable key of a verb, for the hint bar.
    pub(crate) fn first(&self, verb: Verb) -> Option<KeyChord> {
        self.chords
            .iter()
            .find(|(bound, _)| *bound == verb)
            .map(|(_, chord)| *chord)
    }

    /// Keycap text for a verb, or `-` when no key egui reads is bound.
    pub(crate) fn label(&self, verb: Verb) -> String {
        self.first(verb)
            .map_or_else(|| "-".to_string(), KeyChord::label)
    }

    /// The face glyph of a verb's first pad button in the drawn layout, or
    /// `-` when no button is bound.
    pub(crate) fn pad_label(&self, verb: Verb, template: crate::controller::Template) -> String {
        self.buttons
            .iter()
            .find(|(bound, _)| *bound == verb)
            .map_or_else(|| "-".to_string(), |(_, code)| pad_glyph(template, code))
    }

    /// One glyph for the four directions: `D-pad` for the default buttons.
    pub(crate) fn pad_directions_label(&self, template: crate::controller::Template) -> String {
        let directions = [Verb::Up, Verb::Down, Verb::Left, Verb::Right];
        let dpad = directions.iter().all(|verb| {
            self.buttons
                .iter()
                .any(|(bound, code)| bound == verb && code.starts_with("BTN_DPAD_"))
        });
        if dpad {
            return "D-pad".to_string();
        }
        directions
            .iter()
            .map(|verb| self.pad_label(*verb, template))
            .collect::<Vec<_>>()
            .join("/")
    }

    /// One keycap for the four directions: `Arrows` for the default keys,
    /// otherwise the four first keys in up/down/left/right order.
    pub(crate) fn directions_label(&self) -> String {
        let directions = [Verb::Up, Verb::Down, Verb::Left, Verb::Right];
        let arrows = [
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
        ];
        if directions
            .iter()
            .zip(arrows)
            .all(|(verb, key)| self.first(*verb).is_some_and(|chord| chord.key == key))
        {
            return "Arrows".to_string();
        }
        directions
            .iter()
            .map(|verb| self.label(*verb))
            .collect::<Vec<_>>()
            .join("/")
    }
}

/// Pad face names in the owner's terms: PlayStation shapes on a DS4 layout,
/// letters on Xbox and Switch layouts.
fn pad_glyph(template: crate::controller::Template, code: &str) -> String {
    crate::bindings::button_full_name(template, code).to_string()
}

/// Pad input for one frame, from the daemon or the D9 fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadInput {
    Verb(Verb),
}

impl From<TakeoverRole> for PadInput {
    fn from(role: TakeoverRole) -> Self {
        Self::Verb(match role {
            TakeoverRole::Up => Verb::Up,
            TakeoverRole::Down => Verb::Down,
            TakeoverRole::Left => Verb::Left,
            TakeoverRole::Right => Verb::Right,
            TakeoverRole::Next => Verb::Next,
            TakeoverRole::Prev => Verb::Previous,
            TakeoverRole::Confirm => Verb::Confirm,
            TakeoverRole::Back => Verb::Close,
        })
    }
}

/// An open step editor: the field, and the values from before editing,
/// which close puts back.
#[derive(Clone, Debug)]
pub(crate) struct FieldEdit {
    pub id: egui::Id,
    pub kind: FieldEditKind,
    pub model: Value,
    pub numeric_text: std::collections::HashMap<String, String>,
    pub flydigi: crate::flydigi::Snapshot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldEditKind {
    Number,
    Choice,
}

/// What the nav pass knew at its start, so every verb of one frame sees
/// the same state, whatever an earlier verb of that frame changed.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NavFrame {
    /// No native widget held focus before the build: the tree steers.
    pub browse: bool,
    /// A native widget held focus last frame (Esc already released it).
    pub editing: bool,
    /// An egui popup was open before the build; Esc closed it there.
    pub popup_before: bool,
    /// The tree moved or ran something; stray native focus is dropped.
    pub acted: bool,
    /// Confirm handed native focus to a field this frame.
    pub requested: bool,
}

impl StudioApp {
    /// The one entry point for the eight verbs, from the keyboard and the pad.
    /// An open menu, colour editor, on-screen keyboard, or step editor owns
    /// the verbs; otherwise they drive the navigation tree.
    pub(crate) fn apply_verb(&mut self, ctx: &egui::Context, verb: Verb, source: VerbSource) {
        self.last_source = source;
        if self.curve_delete_verb(ctx, verb) {
            return;
        }
        if verb == Verb::Close {
            self.focus.request_scroll();
            self.verb_close(ctx);
        } else if self.show_menu {
            match verb {
                Verb::Next | Verb::Right | Verb::Down => self.menu_move(1),
                Verb::Previous | Verb::Left | Verb::Up => self.menu_move(-1),
                Verb::Confirm => self.menu_activate(),
                Verb::Close => {}
            }
        } else if self.colour_edit.is_some() {
            match verb {
                Verb::Next | Verb::Down => self.colour_move_row(1),
                Verb::Previous | Verb::Up => self.colour_move_row(-1),
                Verb::Left => self.colour_adjust(-1),
                Verb::Right => self.colour_adjust(1),
                Verb::Confirm => self.colour_activate(),
                Verb::Close => {}
            }
        } else if self.osk.is_some() {
            match verb {
                Verb::Next | Verb::Right => self.osk_move(1, 0),
                Verb::Previous | Verb::Left => self.osk_move(-1, 0),
                Verb::Up => self.osk_move(0, -1),
                Verb::Down => self.osk_move(0, 1),
                Verb::Confirm => self.osk_activate(),
                Verb::Close => {}
            }
        } else if self.field_edit.is_some() {
            self.field_edit_verb(ctx, verb);
        } else if !self.nav_frame.browse {
            // A native widget owns the keys. Keyboard verb keys stay native
            // and never get here; a pad has no keys of its own.
            if source == VerbSource::Pad {
                self.pad_while_editing(ctx, verb);
            }
        } else {
            self.nav_frame.acted = true;
            if !self.diagnostics_scroll_verb(ctx, verb) {
                self.tree_verb(ctx, verb, source);
            }
        }
    }

    /// The close ladder, one level per press: the menu, the on-screen
    /// keyboard, the colour editor, a step editor (restoring the value), a
    /// native field, the dock, an egui popup, then one tree level. At the rail (and with no
    /// ring) close opens the main menu; close again dismisses it.
    fn verb_close(&mut self, ctx: &egui::Context) {
        let on_buttons = self.section == crate::Section::Controller
            && self.controller_tab == crate::controller::ControllerTab::Bindings
            && !self
                .buttons
                .overlay_epoch
                .is_some_and(|epoch| epoch != self.ui_epoch);
        if !on_buttons {
            self.buttons.close_overlays();
        }
        let frame = self.nav_frame;
        if self.show_menu {
            self.show_menu = false;
        } else if self.cancel_layer_delete() {
            // An open layer-delete confirmation closes on Cancel.
        } else if crate::sections::list::cancel_delete(ctx) {
            // So does a list row's; the ring returns to its Delete.
        } else if self.osk.is_some() {
            self.osk = None;
        } else if self.colour_edit.is_some() {
            self.colour_edit = None;
        } else if self.field_edit.is_some() {
            self.cancel_field_edit(ctx);
        } else if !frame.browse {
            // A pad close or a function key: leave the field; the ring stays
            // on it. Esc did this in egui.
            self.release_native(ctx);
        } else if frame.editing {
            // Esc already left the field; the ring stays on it.
        } else if self.buttons.trash_overlay.is_some() {
            self.buttons.close_trash();
        } else if self.buttons.stick_menu.is_some() {
            self.buttons.close_overlays();
            self.source_prompt = None;
            let stick_group = egui::Id::new(("studio-nav-group", "stick-menu"));
            if self.focus.path().contains(&stick_group)
                && self
                    .focus
                    .focus_node(crate::focus::ItemGroup::Callouts.id())
            {
                self.focus.enter();
            }
        } else if self.buttons.dock.is_some() {
            // The dock is the button's editor: close returns to the callout.
            let was_button = matches!(
                self.buttons.dock,
                Some(crate::bindings::DockTarget::Button { .. })
            );
            self.buttons.close_dock();
            if was_button {
                self.deselect_control();
            }
            if self
                .focus
                .path()
                .contains(&crate::focus::ItemGroup::Dock.id())
                && self
                    .focus
                    .focus_node(crate::focus::ItemGroup::Callouts.id())
            {
                self.focus.enter();
            }
        } else if frame.popup_before {
            // Esc closed an egui popup during the build; a pad close closes
            // it here. Neither also leaves a level.
            egui::Popup::close_all(ctx);
        } else if !self.focus.leave() {
            self.toggle_menu();
        }
    }

    /// Drop native focus so the tree steers again.
    fn release_native(&mut self, ctx: &egui::Context) {
        if let Some(id) = ctx.memory(|memory| memory.focused()) {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
    }

    /// A pad verb while a native widget holds focus acts as its default key
    /// on that widget: confirm is Enter and directions are arrows. Next and
    /// previous leave the field and switch the page.
    fn pad_while_editing(&mut self, ctx: &egui::Context, verb: Verb) {
        let key = match verb {
            Verb::Confirm => Key::Enter,
            Verb::Up => Key::ArrowUp,
            Verb::Down => Key::ArrowDown,
            Verb::Left => Key::ArrowLeft,
            Verb::Right => Key::ArrowRight,
            Verb::Next | Verb::Previous => {
                self.release_native(ctx);
                self.tree_verb(ctx, verb, VerbSource::Pad);
                return;
            }
            Verb::Close => return,
        };
        for pressed in [true, false] {
            self.native_replay.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
        }
        ctx.request_repaint();
    }

    /// Daemon verb frames for this frame, in arrival order. A pad drives only
    /// the focused studio while `gamepad.studio_navigation` is enabled: frames
    /// that arrive while unfocused or disabled are dropped, never replayed later.
    pub(crate) fn take_pad_verbs(&mut self, ctx: &egui::Context) -> Vec<PadInput> {
        let frames = self
            .live
            .lock()
            .map(|mut live| live.take_verbs())
            .unwrap_or_default();
        if !self.studio_navigation_enabled()
            || !ctx.input(|input| input.viewport().focused).unwrap_or(true)
        {
            return Vec::new();
        }
        frames.into_iter().map(PadInput::Verb).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shift() -> Modifiers {
        Modifiers::SHIFT
    }

    #[test]
    fn defaults_map_to_todays_keys() {
        let keys = VerbKeys::default();
        for (key, verb) in [
            (Key::ArrowUp, Verb::Up),
            (Key::ArrowDown, Verb::Down),
            (Key::ArrowLeft, Verb::Left),
            (Key::ArrowRight, Verb::Right),
            (Key::Enter, Verb::Confirm),
            (Key::Tab, Verb::Next),
            (Key::Escape, Verb::Close),
        ] {
            assert_eq!(
                keys.lookup(key, Modifiers::NONE).map(|(verb, _)| verb),
                Some(verb),
                "{key:?}"
            );
        }
        assert_eq!(
            keys.lookup(Key::Tab, shift()).map(|(verb, _)| verb),
            Some(Verb::Previous)
        );
        assert_eq!(keys.lookup(Key::Enter, Modifiers::CTRL), None);
        assert_eq!(keys.directions_label(), "Arrows");
        assert_eq!(keys.label(Verb::Confirm), "Enter");
        assert_eq!(keys.label(Verb::Close), "Esc");
        assert_eq!(keys.label(Verb::Previous), "Shift+Tab");
    }

    #[test]
    fn iso_left_tab_is_shift_tab_and_tab_is_plain() {
        assert_eq!(
            chord_for_keysym("ISO_Left_Tab"),
            Some(KeyChord {
                key: Key::Tab,
                shift: ShiftRule::With
            })
        );
        assert_eq!(
            chord_for_keysym("Shift+Tab"),
            chord_for_keysym("ISO_Left_Tab")
        );
        let tab = chord_for_keysym("Tab").expect("Tab");
        assert!(tab.matches(Key::Tab, Modifiers::NONE));
        assert!(!tab.matches(Key::Tab, shift()));
    }

    #[test]
    fn letters_ignore_case_and_shift() {
        let lower = chord_for_keysym("w").expect("w");
        assert_eq!(chord_for_keysym("W"), Some(lower));
        assert!(lower.matches(Key::W, Modifiers::NONE));
        assert!(lower.matches(Key::W, shift()));
        assert!(!lower.matches(Key::W, Modifiers::CTRL));
    }

    #[test]
    fn names_and_aliases_resolve_like_the_daemon() {
        for (name, key) in [
            ("Return", Key::Enter),
            ("Enter", Key::Enter),
            ("Esc", Key::Escape),
            ("Prior", Key::PageUp),
            ("Page_Down", Key::PageDown),
            ("BackSpace", Key::Backspace),
            ("space", Key::Space),
            ("comma", Key::Comma),
            ("1", Key::Num1),
            ("F1", Key::F1),
            ("F10", Key::F10),
            ("F35", Key::F35),
        ] {
            assert_eq!(
                chord_for_keysym(name).map(|chord| chord.key),
                Some(key),
                "{name}"
            );
        }
    }

    #[test]
    fn unreadable_keys_are_named_and_invalid_names_are_left_to_validation() {
        for name in ["KP_Enter", "KP_Up", "XF86AudioMute", "adiaeresis"] {
            assert_eq!(chord_for_keysym(name), None, "{name}");
        }
        assert_eq!(
            unreadable_keys(&json!(["Up", "KP_Up", "nonsense", "w"])),
            vec!["KP_Up".to_string()]
        );
    }

    #[test]
    fn only_escape_and_function_keys_act_while_typing() {
        assert!(chord_for_keysym("Escape").unwrap().passes_text_editing());
        assert!(chord_for_keysym("F2").unwrap().passes_text_editing());
        for name in ["Return", "Up", "Tab", "w", "BackSpace", "space"] {
            assert!(
                !chord_for_keysym(name).unwrap().passes_text_editing(),
                "{name}"
            );
        }
    }

    fn saved_with(keys: &[(&str, Value)]) -> Value {
        let mut model = json!({"gamepad": {
            "popup": serde_json::to_value(default_popup_bindings()).unwrap(),
            "popup_confirm_button": "cross",
        }});
        for (verb, value) in keys {
            model["gamepad"]["popup"][verb]["keys"] = value.clone();
        }
        model
    }

    #[test]
    fn saved_table_adds_keys_and_keeps_listed_arrows() {
        let keys = VerbKeys::from_saved(&saved_with(&[("up", json!(["w", "Up"]))]));
        assert_eq!(
            keys.lookup(Key::W, Modifiers::NONE).map(|(v, _)| v),
            Some(Verb::Up)
        );
        assert_eq!(
            keys.lookup(Key::ArrowUp, Modifiers::NONE).map(|(v, _)| v),
            Some(Verb::Up)
        );
        assert_eq!(keys.label(Verb::Up), "W");
        assert_ne!(keys.directions_label(), "Arrows");
        let dropped = VerbKeys::from_saved(&saved_with(&[("up", json!(["w"]))]));
        assert_eq!(dropped.lookup(Key::ArrowUp, Modifiers::NONE), None);
    }

    #[test]
    fn invalid_or_missing_saved_tables_use_the_daemon_defaults() {
        // A duplicate key is a daemon validation error.
        let duplicate = VerbKeys::from_saved(&saved_with(&[("up", json!(["Return"]))]));
        assert_eq!(
            duplicate
                .lookup(Key::ArrowUp, Modifiers::NONE)
                .map(|(v, _)| v),
            Some(Verb::Up)
        );
        for model in [
            Value::Null,
            json!({"gamepad": {}}),
            json!({"gamepad": {"popup": 3}}),
        ] {
            let keys = VerbKeys::from_saved(&model);
            assert_eq!(
                keys.lookup(Key::Enter, Modifiers::NONE).map(|(v, _)| v),
                Some(Verb::Confirm)
            );
        }
    }
}
