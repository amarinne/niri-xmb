//! Modifier toggles on the dock keyboard. With Ctrl lit, every key cap
//! carries `key.leftctrl+<key>`, so a pick, a drag, or pad confirm binds the
//! combo, and the daemon holds the keys together.
use super::*;

/// Modifier keys in the order a combo stores them, with their toggle labels.
pub(super) const MODIFIERS: &[(&str, &str)] = &[
    ("leftctrl", "Ctrl"),
    ("leftshift", "Shift"),
    ("leftalt", "Alt"),
    ("leftmeta", "Super"),
];

fn same_key(left: &str, right: &str) -> bool {
    let parse = |name: &str| niri_xmb::config::parse_navi_action(&format!("key.{name}")).ok();
    parse(left).is_some_and(|parsed| Some(parsed) == parse(right))
}

/// The lit modifiers of a key combo and its last key's own action. Plain
/// keys, other actions, and combos with a non-modifier before the last key
/// have no lit modifiers.
pub(super) fn split_modifiers(action: &str) -> (Vec<&'static str>, String) {
    let plain = || (Vec::new(), action.to_string());
    let Some(keys) = action.strip_prefix("key.") else {
        return plain();
    };
    let parts: Vec<&str> = keys.split('+').collect();
    let Some((last, held)) = parts.split_last() else {
        return plain();
    };
    if held.is_empty() {
        return plain();
    }
    let mut lit = Vec::new();
    for part in held {
        let Some((name, _)) = MODIFIERS.iter().find(|(name, _)| same_key(name, part)) else {
            return plain();
        };
        lit.push(*name);
    }
    (lit, format!("key.{last}"))
}

/// A plain key action with the lit modifiers held before it. Other actions
/// and existing combos stay as they are.
pub(super) fn with_modifiers(mods: &[&'static str], action: &str) -> String {
    let Some(key) = action.strip_prefix("key.") else {
        return action.to_string();
    };
    if mods.is_empty() || key.contains('+') {
        return action.to_string();
    }
    let mut parts: Vec<&str> = MODIFIERS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| mods.contains(name) && !same_key(name, key))
        .collect();
    parts.push(key);
    format!("key.{}", parts.join("+"))
}

/// Flip one modifier, keeping the stored order.
pub(super) fn toggle_modifier(mods: &mut Vec<&'static str>, name: &str) {
    if let Some(index) = mods.iter().position(|lit| *lit == name) {
        mods.remove(index);
    } else if let Some((name, _)) = MODIFIERS.iter().find(|(known, _)| *known == name) {
        mods.push(name);
        mods.sort_by_key(|lit| MODIFIERS.iter().position(|(known, _)| known == lit));
    }
}

/// The toggles in the keyboard panel's title strip, right-aligned.
pub(super) fn modifier_toggles(ui: &mut Ui, strip: Rect, mods: &mut Vec<&'static str>) {
    const GAP: f32 = 3.0;
    const HEIGHT: f32 = 14.0;
    let font = egui::FontId::proportional(8.5);
    let width = |label: &str| {
        ui.painter()
            .layout_no_wrap(label.to_string(), font.clone(), TEXT)
            .size()
            .x
            + 10.0
    };
    let mut right = strip.right();
    let mut flip = None;
    for (name, label) in MODIFIERS.iter().rev() {
        let rect = Rect::from_min_size(
            Pos2::new(right - width(label), strip.center().y - HEIGHT * 0.5),
            Vec2::new(width(label), HEIGHT),
        );
        right = rect.left() - GAP;
        let response = ui.interact(rect, ui.id().with(("dock-modifier", name)), Sense::click());
        let lit = mods.contains(name);
        let (fill, stroke, color) = if lit {
            (
                crate::style::with_alpha(ACCENT, 60),
                Stroke::new(1.0_f32, ACCENT),
                crate::style::WHITE,
            )
        } else if response.hovered() {
            (
                crate::style::with_alpha(ACCENT, 18),
                Stroke::new(1.0_f32, crate::style::CONTROL_BORDER_MUTED),
                TEXT,
            )
        } else {
            (
                crate::style::CONTROL_BG,
                Stroke::new(1.0_f32, BORDER),
                TEXT_MUTED,
            )
        };
        let painter = ui.painter();
        painter.rect(rect, 3.0, fill, stroke, StrokeKind::Inside);
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            font.clone(),
            color,
        );
        record_pick_rect(ui.ctx(), &format!("dock:modifier:{name}"), rect);
        record_pick_label(ui.ctx(), &format!("dock:modifier:{name}"), label);
        if response.clicked() {
            flip = Some(*name);
        }
    }
    ui.painter().text(
        Pos2::new(right - 2.0, strip.center().y),
        egui::Align2::RIGHT_CENTER,
        "Modifiers",
        font,
        TEXT_DIM,
    );
    if let Some(name) = flip {
        toggle_modifier(mods, name);
    }
}

impl StudioApp {
    /// Light the modifiers of the binding the dock opens on, once per
    /// control, so the board shows the combo's key as current.
    pub(super) fn sync_key_modifiers(&mut self, code: &str, situation: &Situation, current: &str) {
        let target = (code.to_string(), situation.clone());
        if self.buttons.key_mods_for.as_ref() != Some(&target) {
            self.buttons.key_mods = split_modifiers(current).0;
            self.buttons.key_mods_for = Some(target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_modifiers_compose_a_combo_the_daemon_parses() {
        let mods = vec!["leftctrl", "leftshift"];
        let combo = with_modifiers(&mods, "key.t");
        assert_eq!(combo, "key.leftctrl+leftshift+t");
        assert!(niri_xmb::config::parse_navi_action(&combo).is_ok());
        assert_eq!(split_modifiers(&combo), (mods.clone(), "key.t".into()));
        assert_eq!(action_label(&combo), "Ctrl+Shift+T");
        // A lit modifier's own cap stays one key, not Ctrl+Ctrl.
        assert_eq!(
            with_modifiers(&["leftctrl"], "key.leftctrl"),
            "key.leftctrl"
        );
        // Mouse and desktop actions never take modifiers.
        assert_eq!(with_modifiers(&mods, "pointer.left"), "pointer.left");
        assert_eq!(with_modifiers(&[], "key.w"), "key.w");
        // Hand-written aliases light the same toggles.
        assert_eq!(
            split_modifiers("key.ctrl+w"),
            (vec!["leftctrl"], "key.w".into())
        );
        assert_eq!(split_modifiers("key.a+b"), (vec![], "key.a+b".into()));
        assert_eq!(split_modifiers("key.esc"), (vec![], "key.esc".into()));
    }

    #[test]
    fn toggles_keep_the_stored_order() {
        let mut mods = Vec::new();
        toggle_modifier(&mut mods, "leftshift");
        toggle_modifier(&mut mods, "leftctrl");
        assert_eq!(mods, ["leftctrl", "leftshift"]);
        toggle_modifier(&mut mods, "leftctrl");
        assert_eq!(mods, ["leftshift"]);
        toggle_modifier(&mut mods, "nosuchkey");
        assert_eq!(mods, ["leftshift"]);
    }
}
