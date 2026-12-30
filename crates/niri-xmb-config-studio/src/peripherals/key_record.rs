//! Convert egui keyboard press events into canonical evdev binding strings
//! for Record mode on Tartarus Pro and B100 foot pedal inspectors.

use eframe::egui::{Key, Modifiers};
use niri_xmb::peripherals::model::parse_binding;

/// Convert a pressed `egui::Key` + `egui::Modifiers` into a validated canonical
/// binding string (e.g. `LEFTCTRL + LEFTSHIFT + T`). Returns `None` for
/// unsupported keys.
pub(crate) fn egui_key_to_binding(key: Key, mods: Modifiers) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    if mods.ctrl {
        parts.push("LEFTCTRL");
    }
    if mods.shift {
        parts.push("LEFTSHIFT");
    }
    if mods.alt {
        parts.push("LEFTALT");
    }
    if mods.mac_cmd || mods.command && !mods.ctrl {
        parts.push("LEFTMETA");
    }

    let token = match key {
        Key::ArrowDown => "DOWN",
        Key::ArrowLeft => "LEFT",
        Key::ArrowRight => "RIGHT",
        Key::ArrowUp => "UP",
        Key::Escape => return None,
        Key::Tab => "TAB",
        Key::Backspace => "BACKSPACE",
        Key::Enter => "ENTER",
        Key::Space => "SPACE",
        Key::Insert => "INSERT",
        Key::Delete => "DELETE",
        Key::Home => "HOME",
        Key::End => "END",
        Key::PageUp => "PAGEUP",
        Key::PageDown => "PAGEDOWN",
        Key::Minus => "MINUS",
        Key::Equals | Key::Plus => "EQUAL",
        Key::OpenBracket => "LEFTBRACE",
        Key::CloseBracket => "RIGHTBRACE",
        Key::Semicolon | Key::Colon => "SEMICOLON",
        Key::Quote => "APOSTROPHE",
        Key::Backtick => "GRAVE",
        Key::Backslash | Key::Pipe => "BACKSLASH",
        Key::Comma => "COMMA",
        Key::Period => "DOT",
        Key::Slash | Key::Questionmark => "SLASH",
        Key::Num0 => "0",
        Key::Num1 => "1",
        Key::Num2 => "2",
        Key::Num3 => "3",
        Key::Num4 => "4",
        Key::Num5 => "5",
        Key::Num6 => "6",
        Key::Num7 => "7",
        Key::Num8 => "8",
        Key::Num9 => "9",
        Key::A => "A",
        Key::B => "B",
        Key::C => "C",
        Key::D => "D",
        Key::E => "E",
        Key::F => "F",
        Key::G => "G",
        Key::H => "H",
        Key::I => "I",
        Key::J => "J",
        Key::K => "K",
        Key::L => "L",
        Key::M => "M",
        Key::N => "N",
        Key::O => "O",
        Key::P => "P",
        Key::Q => "Q",
        Key::R => "R",
        Key::S => "S",
        Key::T => "T",
        Key::U => "U",
        Key::V => "V",
        Key::W => "W",
        Key::X => "X",
        Key::Y => "Y",
        Key::Z => "Z",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::F13 => "F13",
        Key::F14 => "F14",
        Key::F15 => "F15",
        Key::F16 => "F16",
        Key::F17 => "F17",
        Key::F18 => "F18",
        Key::F19 => "F19",
        Key::F20 => "F20",
        Key::F21 => "F21",
        Key::F22 => "F22",
        Key::F23 => "F23",
        Key::F24 => "F24",
        _ => return None,
    };
    parts.push(token);
    parse_binding(&parts.join(" + "))
        .ok()
        .map(|spec| spec.canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_single_keys_and_combos() {
        assert_eq!(
            egui_key_to_binding(Key::C, Modifiers::CTRL).as_deref(),
            Some("LEFTCTRL + C")
        );
        assert_eq!(
            egui_key_to_binding(Key::T, Modifiers::CTRL | Modifiers::SHIFT).as_deref(),
            Some("LEFTCTRL + LEFTSHIFT + T")
        );
        assert_eq!(
            egui_key_to_binding(Key::F13, Modifiers::NONE).as_deref(),
            Some("F13")
        );
        assert_eq!(egui_key_to_binding(Key::Escape, Modifiers::NONE), None);
    }
}
