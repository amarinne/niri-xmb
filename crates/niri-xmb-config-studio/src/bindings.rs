//! Bindings and hold-layer editor: one card per situation, controller face
//! labels, readable action names, and the hold layers that override pointer
//! mode.

use crate::controller::Template;
use crate::model::{
    binding_path, defaults, ensure_object_path, get_path, remove_map_key, set_json_path,
    set_map_value,
};
use crate::validation;
use crate::widgets::{NumericSpec, Unit, numeric_slider};
use crate::{
    ACCENT, ACTIONS, BORDER, FIELD_BG, StudioApp, TEXT_DIM, TEXT_MUTED, XMB_ACTIONS, card_frame,
    i18n, tt,
};
use eframe::egui;
use egui::{
    Align, Color32, ComboBox, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2,
};
use niri_xmb::config::slider_typical;
use serde_json::{Value, json};

/// Standard gamepad buttons offered by the binding dropdowns, with the usual
/// Xbox and DualShock labels. Stored values stay evdev names so the TOML also
/// matches the daemon's presets.
pub(crate) const BUTTONS: &[(&str, &str)] = &[
    ("BTN_DPAD_UP", "D-pad up"),
    ("BTN_DPAD_DOWN", "D-pad down"),
    ("BTN_DPAD_LEFT", "D-pad left"),
    ("BTN_DPAD_RIGHT", "D-pad right"),
    ("BTN_SOUTH", "A / Cross"),
    ("BTN_EAST", "B / Circle"),
    ("BTN_WEST", "X / Square"),
    ("BTN_NORTH", "Y / Triangle"),
    ("BTN_TL", "LB / L1"),
    ("BTN_TR", "RB / R1"),
    ("BTN_TL2", "LT / L2"),
    ("BTN_TR2", "RT / R2"),
    ("BTN_SELECT", "Back / Share"),
    ("BTN_START", "Start / Options"),
    ("BTN_MODE", "Guide / PS"),
    ("BTN_THUMBL", "L3"),
    ("BTN_THUMBR", "R3"),
    ("BTN_TRIGGER_HAPPY1", "Paddle 1"),
    ("BTN_TRIGGER_HAPPY2", "Paddle 2"),
    ("BTN_TRIGGER_HAPPY3", "Paddle 3"),
    ("BTN_TRIGGER_HAPPY4", "Paddle 4"),
];

/// egui temp-data key for the binding row under the pointer, so the drawing
/// can highlight it even though the controller is painted before the tab.
const HOVER_CODE_KEY: &str = "niri-xmb-studio-binding-hover-code";

/// A row shows its raw evdev code only when there is room beside the action.
const CODE_LABEL_MIN_WIDTH: f32 = 540.0;

/// Standard buttons that are not bound yet, so one physical button never
/// lands on two rows of the same map.
fn button_options(used: &[String]) -> Vec<(&'static str, &'static str)> {
    BUTTONS
        .iter()
        .copied()
        .filter(|(code, _)| !used.iter().any(|value| value == code))
        .collect()
}

/// Menu of unbound standard buttons. Returns the picked evdev name.
pub(crate) fn button_menu(ui: &mut Ui, title: &str, used: &[String]) -> Option<&'static str> {
    let options = button_options(used);
    ui.menu_button(title, |ui| {
        let mut picked = None;
        if options.is_empty() {
            ui.label(
                RichText::new("All standard buttons are bound")
                    .size(10.5)
                    .color(TEXT_MUTED),
            );
        }
        for (code, label) in &options {
            if ui
                .button(
                    RichText::new(format!("{code}   {label}"))
                        .monospace()
                        .size(11.0),
                )
                .clicked()
            {
                picked = Some(*code);
                ui.close();
            }
        }
        picked
    })
    .inner
    .flatten()
}

/// The face label printed on the controller for a button code in the selected
/// template. Custom codes return `?`; the raw code stays beside the row.
fn button_face_label(template: Template, code: &str) -> &'static str {
    match (template, code) {
        (Template::Ds4, "BTN_SOUTH") => "Cross",
        (Template::Ds4, "BTN_EAST") => "Circle",
        (Template::Ds4, "BTN_WEST") => "Square",
        (Template::Ds4, "BTN_NORTH") => "Triangle",
        (Template::Ds4, "BTN_TL") => "L1",
        (Template::Ds4, "BTN_TR") => "R1",
        (Template::Ds4, "BTN_TL2") => "L2",
        (Template::Ds4, "BTN_TR2") => "R2",
        (Template::Ds4, "BTN_SELECT") => "Share",
        (Template::Ds4, "BTN_START") => "Options",
        (Template::Ds4, "BTN_MODE") => "PS",
        (Template::Switch, "BTN_SOUTH") => "B",
        (Template::Switch, "BTN_EAST") => "A",
        (Template::Switch, "BTN_WEST") => "Y",
        (Template::Switch, "BTN_NORTH") => "X",
        (Template::Switch, "BTN_TL") => "L",
        (Template::Switch, "BTN_TR") => "R",
        (Template::Switch, "BTN_TL2") => "ZL",
        (Template::Switch, "BTN_TR2") => "ZR",
        (Template::Switch, "BTN_SELECT") => "-",
        (Template::Switch, "BTN_START") => "+",
        (Template::Switch, "BTN_MODE") => "Home",
        (_, "BTN_SOUTH") => "A",
        (_, "BTN_EAST") => "B",
        (_, "BTN_WEST") => "X",
        (_, "BTN_NORTH") => "Y",
        (_, "BTN_TL") => "LB",
        (_, "BTN_TR") => "RB",
        (_, "BTN_TL2") => "LT",
        (_, "BTN_TR2") => "RT",
        (_, "BTN_SELECT") => "Select",
        (_, "BTN_START") => "Start",
        (_, "BTN_MODE") => "Guide",
        (_, "BTN_DPAD_UP") => "D-pad up",
        (_, "BTN_DPAD_DOWN") => "D-pad down",
        (_, "BTN_DPAD_LEFT") => "D-pad left",
        (_, "BTN_DPAD_RIGHT") => "D-pad right",
        (_, "BTN_THUMBL") => "L3",
        (_, "BTN_THUMBR") => "R3",
        (_, "BTN_TRIGGER_HAPPY1") => "P1",
        (_, "BTN_TRIGGER_HAPPY2") => "P2",
        (_, "BTN_TRIGGER_HAPPY3") => "P3",
        (_, "BTN_TRIGGER_HAPPY4") => "P4",
        _ => "?",
    }
}

/// Trigger or stick axis in the selected template's terms.
fn axis_label(template: Template, axis: &str) -> String {
    let label = match axis {
        "ABS_Z" => match template {
            Template::Ds4 => "L2",
            Template::Switch => "ZL",
            Template::Xbox => "LT",
        },
        "ABS_RZ" => match template {
            Template::Ds4 => "R2",
            Template::Switch => "ZR",
            Template::Xbox => "RT",
        },
        "ABS_X" => "Left stick X",
        "ABS_Y" => "Left stick Y",
        "ABS_RX" => "Right stick X",
        "ABS_RY" => "Right stick Y",
        other => other,
    };
    label.to_string()
}

/// What a bound action does, in plain words. Custom or unknown ids stay raw so
/// a hand-written value is never hidden.
fn action_label(action: &str) -> String {
    if let Some(key) = action.strip_prefix("key.") {
        let name = match key {
            "esc" => "Esc".to_string(),
            "enter" | "return" => "Enter".to_string(),
            "space" => "Space".to_string(),
            "tab" => "Tab".to_string(),
            "leftctrl" => "Ctrl".to_string(),
            "leftshift" => "Shift".to_string(),
            "leftalt" => "Alt".to_string(),
            "leftmeta" => "Super".to_string(),
            "backspace" => "Backspace".to_string(),
            "delete" | "del" => "Delete".to_string(),
            "up" => "Up".to_string(),
            "down" => "Down".to_string(),
            "left" => "Left".to_string(),
            "right" => "Right".to_string(),
            other => other.to_ascii_uppercase(),
        };
        return format!("Press {name}");
    }
    let label = match action {
        "up" => "Select up",
        "down" => "Select down",
        "left" => "Select left",
        "right" => "Select right",
        "tab" => "Next output",
        "back" => "Previous output",
        "confirm" => "Activate selection",
        "close" => "Close popup",
        "open" => "Open popup",
        "pointer.left" => "Left click",
        "pointer.right" => "Right click",
        "pointer.middle" => "Middle click",
        "pointer.back" => "Back mouse button",
        "pointer.forward" => "Forward mouse button",
        "pointer.move-up" => "Move pointer up",
        "pointer.move-down" => "Move pointer down",
        "pointer.move-left" => "Move pointer left",
        "pointer.move-right" => "Move pointer right",
        "pointer.scroll-up" => "Scroll up",
        "pointer.scroll-down" => "Scroll down",
        "pointer.scroll-left" => "Scroll left",
        "pointer.scroll-right" => "Scroll right",
        "xmb.open" => "Open popup",
        "niri.focus-workspace-prev" => "Previous workspace",
        "niri.focus-workspace-next" => "Next workspace",
        "niri.focus-window-prev" => "Previous window",
        "niri.focus-window-next" => "Next window",
        "niri.move-window-workspace-prev" => "Move window to previous workspace",
        "niri.move-window-workspace-next" => "Move window to next workspace",
        "niri.move-column-left" => "Move column left",
        "niri.move-column-right" => "Move column right",
        "niri.focus-monitor-prev" => "Previous monitor",
        "niri.focus-monitor-next" => "Next monitor",
        "niri.move-window-monitor-prev" => "Move window to previous monitor",
        "niri.move-window-monitor-next" => "Move window to next monitor",
        "niri.toggle-overview" => "Toggle overview",
        "niri.close-window" => "Close window",
        _ => return action.to_string(),
    };
    label.to_string()
}

/// Title of the two base situations. Layer names are not accepted here.
fn context_title(context: &str) -> Option<&'static str> {
    match context {
        "xmb" => Some(i18n::label_for_key("ui.bindings.popup_open", "Popup open")),
        "base" => Some(i18n::label_for_key(
            "ui.bindings.pointer_mode",
            "Pointer mode",
        )),
        _ => None,
    }
}

/// "While holding LB" / "While holding LB + RB" / "While holding LT 25%".
fn layer_title(template: Template, layer: &Value) -> String {
    let prefix = i18n::label_for_key("ui.bindings.while_holding", "While holding");
    let mut parts = Vec::new();
    if let Some(holds) = layer["hold"].as_array() {
        for hold in holds.iter().filter_map(Value::as_str) {
            parts.push(button_face_label(template, hold).to_string());
        }
    }
    if let Some(axes) = layer["hold_axes"].as_array() {
        for axis in axes {
            let name = axis["axis"].as_str().unwrap_or("");
            let threshold = axis["threshold"].as_f64().unwrap_or(0.0);
            parts.push(format!(
                "{} {:.0}%",
                axis_label(template, name),
                threshold * 100.0
            ));
        }
    }
    if parts.is_empty() {
        format!("{prefix} (no input)")
    } else {
        format!("{prefix} {}", parts.join(" + "))
    }
}

/// Whether a layer's hold list already uses a button code.
fn layer_holds(layer: &Value, code: &str) -> bool {
    layer["hold"]
        .as_array()
        .is_some_and(|holds| holds.iter().any(|hold| hold.as_str() == Some(code)))
}

/// A chord is held by more than one input, with at least one button so a
/// two-trigger layer (the monitor layer) is not labelled as a button chord.
fn is_chord_layer(layer: &Value) -> bool {
    let holds = layer["hold"].as_array().map_or(0, Vec::len);
    let axes = layer["hold_axes"].as_array().map_or(0, Vec::len);
    holds > 1 || (holds == 1 && axes > 0)
}

/// Button codes in the controller's own reading order, then any custom code.
fn ordered_codes(template: Template, codes: &[String]) -> Vec<String> {
    let mut ordered: Vec<String> = Vec::new();
    for hotspot in template.hotspots() {
        if let Some(code) = hotspot.code
            && codes.iter().any(|value| value == code)
            && !ordered.iter().any(|value| value == code)
        {
            ordered.push(code.to_string());
        }
    }
    for code in codes {
        if !ordered.contains(code) {
            ordered.push(code.clone());
        }
    }
    ordered
}

/// Remember which row the pointer is over so the controller drawing can ring
/// the same button. The drawing is painted before this tab, so it reads the
/// value from the previous frame.
pub(super) fn set_hover_code(ctx: &egui::Context, code: &str) {
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::new(HOVER_CODE_KEY), code.to_string());
    });
}

pub(super) fn clear_hover_code(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.remove::<String>(egui::Id::new(HOVER_CODE_KEY));
    });
}

pub(super) fn hovered_code(ctx: &egui::Context) -> Option<String> {
    ctx.data(|data| data.get_temp::<String>(egui::Id::new(HOVER_CODE_KEY)))
}

/// One binding map in the list: its context key, config path, the actions it
/// accepts, and the daemon's name for it (blank for layers).
struct BindingSection<'a> {
    context: &'a str,
    path: &'a str,
    actions: &'a [&'a str],
    config_name: &'a str,
}

fn section_gap(ui: &mut Ui) {
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);
}

/// Determine the button code and default action to auto-fill when adding a binding.
/// Prefers the currently selected controller hotspot/button; if already bound in
/// this table or unmapped, searches the template hotspots in selection order, then
/// falls back to unbound standard gamepad buttons. Avoids empty/invalid states.
fn next_binding_entry<'a>(
    template: Template,
    selected: &str,
    path: &str,
    actions: &[&'a str],
    used: &[String],
) -> Option<(&'static str, &'a str)> {
    let code = next_binding_code_for(template, selected, used)?;
    let action = default_action_for_code(path, actions, code);
    Some((code, action))
}

fn next_binding_code_for(
    template: Template,
    selected: &str,
    used: &[String],
) -> Option<&'static str> {
    let is_used = |code: &str| used.iter().any(|u| u == code);

    // 1. Prefer currently selected controller hotspot if it has an unbound button code.
    let hotspots = template.hotspots();
    if let Some(code) = hotspots
        .iter()
        .find(|h| h.control == selected)
        .and_then(|h| h.code)
        && !is_used(code)
    {
        return Some(code);
    }

    // 2. Preserve selection order: search hotspots starting after selected control.
    let selected_idx = hotspots
        .iter()
        .position(|h| h.control == selected)
        .unwrap_or(0);

    for offset in 1..=hotspots.len() {
        let idx = (selected_idx + offset) % hotspots.len();
        if let Some(code) = hotspots[idx].code
            && !is_used(code)
        {
            return Some(code);
        }
    }

    // 3. Fall back to remaining standard gamepad buttons in BUTTONS.
    for (code, _) in BUTTONS {
        if !is_used(code) {
            return Some(*code);
        }
    }

    None
}

fn default_action_for_code<'a>(path: &str, actions: &[&'a str], code: &str) -> &'a str {
    if actions.is_empty() {
        return "";
    }
    let preferred = if path.contains("buttons") {
        // XMB actions
        match code {
            "BTN_DPAD_UP" => "up",
            "BTN_DPAD_DOWN" => "down",
            "BTN_DPAD_LEFT" => "left",
            "BTN_DPAD_RIGHT" => "right",
            "BTN_SOUTH" => "confirm",
            "BTN_EAST" => "back",
            "BTN_WEST" => "close",
            "BTN_NORTH" => "open",
            "BTN_START" => "tab",
            _ => "confirm",
        }
    } else {
        // Navi base / layer actions
        match code {
            "BTN_SOUTH" => "pointer.left",
            "BTN_EAST" => "pointer.right",
            "BTN_WEST" => "pointer.middle",
            "BTN_NORTH" => "xmb.open",
            "BTN_START" => "niri.toggle-overview",
            "BTN_DPAD_UP" => "pointer.scroll-up",
            "BTN_DPAD_DOWN" => "pointer.scroll-down",
            _ => "pointer.left",
        }
    };
    if actions.contains(&preferred) {
        preferred
    } else {
        actions[0]
    }
}

pub(super) fn paint_binding_link(ui: &Ui, from: Rect, to: Rect) {
    let clip = ui.clip_rect();
    if !clip.intersects(from) || !clip.intersects(to) {
        return;
    }
    let painter = ui.painter();
    let color = Color32::from_rgba_unmultiplied(116, 162, 255, 180);

    if to.left() >= from.center().x {
        // Horizontal connection (side-by-side wide layout)
        let start = Pos2::new(from.right() + 4.0, from.center().y);
        let end = Pos2::new(to.left() - 6.0, to.center().y);
        let reach = ((end.x - start.x) * 0.45).clamp(20.0, 90.0);
        painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
            [
                start,
                Pos2::new(start.x + reach, start.y),
                Pos2::new(end.x - reach, end.y),
                end,
            ],
            false,
            Color32::TRANSPARENT,
            Stroke::new(1.5_f32, color),
        ));
        painter.circle_filled(start, 2.5, color);
        painter.circle_filled(end, 3.0, color);
    } else if to.top() > from.bottom() {
        // Vertical connection (stacked narrow layout)
        let start = Pos2::new(from.center().x, from.bottom() + 4.0);
        let end = Pos2::new(to.center().x, to.top() - 6.0);
        let reach = ((end.y - start.y) * 0.45).clamp(15.0, 60.0);
        painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
            [
                start,
                Pos2::new(start.x, start.y + reach),
                Pos2::new(end.x, end.y - reach),
                end,
            ],
            false,
            Color32::TRANSPARENT,
            Stroke::new(1.5_f32, color),
        ));
        painter.circle_filled(start, 2.5, color);
        painter.circle_filled(end, 3.0, color);
    }
}

/// Replace the three gamepad binding maps with the daemon default template.
/// The caller records one history step for the whole replacement.
fn reset_bindings_model(model: &mut Value) {
    let defaults = niri_xmb::config::GamepadConfig::default();
    let buttons = serde_json::to_value(defaults.buttons).unwrap_or(Value::Null);
    let bindings = serde_json::to_value(defaults.navi.bindings).unwrap_or(Value::Null);
    let layers = serde_json::to_value(defaults.navi.layers).unwrap_or(Value::Null);
    set_json_path(model, "gamepad.buttons", buttons);
    set_json_path(model, "gamepad.navi.bindings", bindings);
    set_json_path(model, "gamepad.navi.layers", layers);
}

impl StudioApp {
    /// Every binding map as a card for the situation it applies in: the XMB
    /// popup, pointer mode, and each hold layer nested under pointer mode.
    ///
    /// A selected button bound nowhere gets a staged row in the section used
    /// last (Navi by default): its button is filled in and its action is
    /// blank until the user picks one.
    pub(super) fn merged_bindings(&mut self, ui: &mut Ui) -> Vec<Rect> {
        let target = self.selected_code();
        let layers: Vec<String> = self.model["gamepad"]["navi"]["layers"]
            .as_object()
            .map(|layers| layers.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        if self.context != "base"
            && self.context != "xmb"
            && !layers.iter().any(|name| name == &self.context)
        {
            self.context = "base".to_string();
        }
        let staged = target.filter(|code| {
            !["xmb".to_string(), "base".to_string()]
                .iter()
                .chain(&layers)
                .any(|context| {
                    get_path(&self.model, &binding_path(context))
                        .and_then(Value::as_object)
                        .is_some_and(|map| map.contains_key(*code))
                })
        });
        clear_hover_code(ui.ctx());

        ui.label(
            RichText::new(i18n::label_for_key(
                "ui.bindings.hint",
                "Select a control on the controller to highlight its rows here.",
            ))
            .size(10.0)
            .color(TEXT_DIM),
        );
        ui.add_space(6.0);

        let popup_section = BindingSection {
            context: "xmb",
            path: "gamepad.buttons",
            actions: XMB_ACTIONS,
            config_name: "XMB",
        };
        let pointer_section = BindingSection {
            context: "base",
            path: "gamepad.navi.bindings",
            actions: ACTIONS,
            config_name: "Navi",
        };
        self.context_card(ui, &popup_section, target, staged, &[]);
        self.context_card(ui, &pointer_section, target, staged, &layers);

        ui.add_space(2.0);
        let mut reset = false;
        ui.horizontal(|ui| {
            if tt(
                ui.add(egui::Button::new("Reset bindings to template")),
                "ui.action.reset_bindings",
            )
            .clicked()
            {
                reset = true;
            }
            ui.label(
                RichText::new(
                    "Replaces the popup, pointer mode, and layer bindings with the template.",
                )
                .size(10.5)
                .color(TEXT_MUTED),
            );
        });
        if reset {
            self.reset_bindings_to_template();
        }
        // The cards replace connector lines: the selected and hovered rows
        // ring their button on the drawing instead.
        Vec::new()
    }

    /// Replace every gamepad binding map with the daemon default template as
    /// one model edit, so the normal history and patch paths apply it.
    fn reset_bindings_to_template(&mut self) {
        reset_bindings_model(&mut self.model);
        self.context = "base".to_string();
    }

    /// Seed a fresh layer object with an unused name; returns the name so the
    /// caller can select its context.
    fn add_layer_object(&mut self, chord: bool) -> Option<String> {
        let layers = ensure_object_path(&mut self.model, "gamepad.navi.layers");
        let seed: fn() -> Value = if chord {
            validation::default_chord_layer
        } else {
            validation::default_layer
        };
        let prefix = if chord { "chord" } else { "layer" };
        let mut name = prefix.to_string();
        let mut suffix = 1;
        while layers.contains_key(&name) {
            name = format!("{prefix}{suffix}");
            suffix += 1;
        }
        layers.insert(name.clone(), seed());
        Some(name)
    }

    fn next_binding_entry<'a>(
        &self,
        path: &str,
        actions: &[&'a str],
        used: &[String],
    ) -> Option<(&'static str, &'a str)> {
        next_binding_entry(self.template, self.selected, path, actions, used)
    }

    fn default_action_for_code<'a>(&self, path: &str, actions: &[&'a str], code: &str) -> &'a str {
        default_action_for_code(path, actions, code)
    }

    /// One situation card: plain-language title, the daemon's name for the
    /// section, when it applies, the buttons it uses, and its rows.
    fn context_card(
        &mut self,
        ui: &mut Ui,
        section: &BindingSection<'_>,
        highlight: Option<&str>,
        staged: Option<&'static str>,
        layers: &[String],
    ) {
        let title = context_title(section.context).unwrap_or("Bindings");
        let statement = i18n::hover_for_key(match section.context {
            "xmb" => "ui.bindings.popup_open",
            _ => "ui.bindings.pointer_mode",
        })
        .unwrap_or("");
        let frame = card_frame().inner_margin(egui::Margin::symmetric(10, 8));
        let width = ui.available_width();
        let margin = frame.inner_margin.sum().x;
        frame.show(ui, |ui| {
            ui.set_width((width - margin).max(0.0));
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(13.0).strong());
                ui.label(
                    RichText::new(section.config_name)
                        .monospace()
                        .size(9.5)
                        .color(TEXT_DIM),
                );
            });
            if !statement.is_empty() {
                ui.label(RichText::new(statement).size(10.5).color(TEXT_MUTED));
            }
            ui.add_space(5.0);
            self.used_buttons_strip(ui, section, highlight);
            ui.add_space(3.0);
            self.bindings_ui(ui, section, highlight, staged);
            if section.context == "base" {
                self.hold_layers_section(ui, layers, highlight, staged);
            }
        });
        ui.add_space(8.0);
    }

    /// Compact strip of the buttons a card binds, in controller order.
    fn used_buttons_strip(
        &mut self,
        ui: &mut Ui,
        section: &BindingSection<'_>,
        highlight: Option<&str>,
    ) {
        let codes = get_path(&self.model, section.path)
            .and_then(Value::as_object)
            .map(|map| map.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(
                RichText::new(i18n::label_for_key("ui.bindings.used", "Used"))
                    .size(9.5)
                    .color(TEXT_DIM),
            );
            if codes.is_empty() {
                ui.label(RichText::new("none").size(9.5).color(TEXT_DIM));
            }
            for code in ordered_codes(self.template, &codes) {
                let selected = highlight == Some(code.as_str());
                let response = button_chip(ui, self.template, &code, selected, false);
                if response.hovered() {
                    set_hover_code(ui.ctx(), &code);
                }
                if response.clicked() {
                    self.select_code(&code);
                    self.context = section.context.to_string();
                }
            }
            if let Some(highlight) = highlight
                && !codes.iter().any(|code| code == highlight)
                && !self.layer_holds_code(section.context, highlight)
            {
                let response = button_chip(ui, self.template, highlight, false, true);
                if response.hovered() {
                    set_hover_code(ui.ctx(), highlight);
                }
                if response.clicked() {
                    self.select_code(highlight);
                    self.context = section.context.to_string();
                }
                response.on_hover_text(
                    i18n::hover_for_key("ui.bindings.not_bound").unwrap_or(
                        "The selected controller button has no binding in this situation.",
                    ),
                );
            }
        });
    }

    /// Whether a layer's hold list already uses `code`, so its Used strip does
    /// not mark the selected hold as an unbound binding.
    fn layer_holds_code(&self, context: &str, code: &str) -> bool {
        if context == "base" || context == "xmb" {
            return false;
        }
        layer_holds(&self.model["gamepad"]["navi"]["layers"][context], code)
    }

    fn bindings_ui(
        &mut self,
        ui: &mut Ui,
        section: &BindingSection<'_>,
        highlight: Option<&str>,
        staged: Option<&'static str>,
    ) {
        let entries = get_path(&self.model, section.path)
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .map(|(code, action)| (code.clone(), action.as_str().unwrap_or("").to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        // Rows read in the controller's order, not the config's alphabetical
        // key order, so the list matches the drawing and the Used strip.
        let order = ordered_codes(
            self.template,
            &entries
                .iter()
                .map(|(code, _)| code.clone())
                .collect::<Vec<_>>(),
        );
        let mut entries = entries;
        entries.sort_by_key(|(code, _)| {
            order
                .iter()
                .position(|ordered| ordered == code)
                .unwrap_or(usize::MAX)
        });
        let mut touched = false;
        if entries.is_empty() {
            ui.label(
                RichText::new(i18n::label_for_key("ui.status.no_bindings", "No bindings"))
                    .size(11.0)
                    .color(TEXT_MUTED),
            );
        } else {
            for (code, action) in &entries {
                touched |= self.binding_row(ui, section, code, action, highlight);
            }
        }
        self.show_errors_for_prefix(ui, section.path);
        if let Some(code) = staged.filter(|_| self.context == section.context) {
            touched |= self.staged_row(ui, section, code);
        }
        let used = entries
            .iter()
            .map(|(code, _)| code.clone())
            .collect::<Vec<_>>();
        let candidate = self.next_binding_entry(section.path, section.actions, &used);
        ui.horizontal(|ui| {
            let can_add = candidate.is_some();
            let add_btn = ui.add_enabled(can_add, egui::Button::new("Add binding"));
            let response = tt(add_btn, "ui.action.add_binding");
            if response.clicked()
                && let Some((code, action)) = candidate
            {
                touched = true;
                set_map_value(&mut self.model, section.path, code, action);
                self.select_code(code);
            }
            if !can_add {
                response.on_disabled_hover_text("All standard buttons are bound in this map");
            }
            if let Some(code) = button_menu(ui, "Choose button", &used) {
                touched = true;
                let action = self.default_action_for_code(section.path, section.actions, code);
                set_map_value(&mut self.model, section.path, code, action);
                self.select_code(code);
            }
        });
        if touched {
            self.context = section.context.to_string();
        }
    }

    /// Select the controller hotspot that carries `code`, if the template has one.
    fn select_code(&mut self, code: &str) {
        if let Some(control) = self
            .template
            .hotspots()
            .iter()
            .find(|h| h.code == Some(code))
            .map(|h| h.control)
        {
            self.select_control(control);
            return;
        }
        // Paddles live outside the artwork hotspot sets.
        if let Some(name) = match code {
            "BTN_TRIGGER_HAPPY1" => Some("Paddle 1"),
            "BTN_TRIGGER_HAPPY2" => Some("Paddle 2"),
            "BTN_TRIGGER_HAPPY3" => Some("Paddle 3"),
            "BTN_TRIGGER_HAPPY4" => Some("Paddle 4"),
            _ => None,
        } {
            self.select_control(name);
        }
    }

    /// Widths for one binding row, so the face picker, action picker, raw code,
    /// and remove button always fit inside the card.
    fn row_widths(ui: &Ui, remove: bool) -> (f32, f32, f32) {
        let total = ui.available_width();
        let spacing = ui.spacing().item_spacing.x;
        let code = if total >= CODE_LABEL_MIN_WIDTH {
            112.0
        } else {
            0.0
        };
        let trailing = if remove { 22.0 } else { 0.0 };
        let widgets = 2.0 + f32::from(code > 0.0) + f32::from(remove);
        let gaps = (widgets - 1.0) * spacing;
        let action = (total - 74.0 - code - trailing - gaps).max(120.0);
        (74.0, action, code)
    }

    /// Row for a selected button that has no binding yet: the button is
    /// filled in, the action starts blank, and picking one writes the binding.
    fn staged_row(&mut self, ui: &mut Ui, section: &BindingSection<'_>, code: &str) -> bool {
        let mut action = String::new();
        egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(116, 162, 255, 30))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(116, 162, 255, 110),
            ))
            .corner_radius(4.0)
            .inner_margin(egui::Margin::symmetric(4, 1))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (face_width, action_width, code_width) = Self::row_widths(ui, false);
                    ui.add_enabled_ui(false, |ui| {
                        ComboBox::from_id_salt(("staged-code", section.path))
                            .truncate()
                            .width(face_width)
                            .selected_text(
                                RichText::new(button_face_label(self.template, code)).size(10.5),
                            )
                            .show_ui(ui, |_| {});
                    });
                    ComboBox::from_id_salt(("staged-action", section.path, code))
                        .truncate()
                        .width(action_width)
                        .selected_text(RichText::new("Choose action").size(10.5))
                        .show_ui(ui, |ui| {
                            for option in section.actions {
                                ui.selectable_value(&mut action, (*option).to_string(), {
                                    RichText::new(format!("{}   {option}", action_label(option)))
                                        .size(11.0)
                                });
                            }
                        });
                    if code_width > 0.0 {
                        ui.allocate_ui_with_layout(
                            Vec2::new(code_width, 18.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(code).monospace().size(9.5).color(TEXT_DIM),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                    }
                });
            });
        if !action.is_empty() {
            set_map_value(&mut self.model, section.path, code, &action);
            self.select_code(code);
            return true;
        }
        false
    }

    fn binding_row(
        &mut self,
        ui: &mut Ui,
        section: &BindingSection<'_>,
        code: &str,
        action: &str,
        highlight: Option<&str>,
    ) -> bool {
        let path = section.path;
        let mut next_code = code.to_string();
        let mut next_action = action.to_string();
        let mut remove = false;
        let mut row_interacted = false;
        let selected = highlight == Some(code);
        // Register the row's background target before creating its children.
        // Egui resolves overlapping widgets in creation order, so the later
        // combo boxes and remove button remain above this target.
        let row_rect = Rect::from_min_size(
            ui.next_widget_position(),
            Vec2::new(ui.available_width(), ui.spacing().interact_size.y + 4.0),
        );
        let row_response = ui.interact(
            row_rect,
            egui::Id::new(("binding-row", path, code)),
            Sense::click(),
        );
        row_interacted |= row_response.clicked();
        let mut row_hovered = row_response.hovered();
        // Every other row's code, so the dropdown only offers free buttons.
        let used = get_path(&self.model, path)
            .and_then(Value::as_object)
            .map(|map| {
                map.keys()
                    .filter(|key| key.as_str() != code)
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let frame = egui::Frame::new()
            .fill(if selected {
                Color32::from_rgba_unmultiplied(116, 162, 255, 30)
            } else {
                Color32::TRANSPARENT
            })
            .stroke(if selected {
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(116, 162, 255, 110))
            } else {
                Stroke::new(1.0_f32, Color32::TRANSPARENT)
            })
            .corner_radius(4.0)
            .inner_margin(egui::Margin::symmetric(4, 1))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (face_width, action_width, code_width) = Self::row_widths(ui, true);
                    let mut code_changed = false;
                    let code_response = ComboBox::from_id_salt(("binding-code", path, code))
                        .truncate()
                        .width(face_width)
                        .selected_text(
                            RichText::new(button_face_label(self.template, &next_code)).size(10.5),
                        )
                        .show_ui(ui, |ui| {
                            if !BUTTONS.iter().any(|(name, _)| *name == next_code) {
                                let current = next_code.clone();
                                ui.selectable_value(
                                    &mut next_code,
                                    current.clone(),
                                    RichText::new(format!(
                                        "{}   {current}",
                                        button_face_label(self.template, &current)
                                    ))
                                    .size(11.0),
                                )
                                .on_hover_text("Custom button code from the config");
                            }
                            for (option, label) in button_options(&used) {
                                code_changed |= ui
                                    .selectable_value(
                                        &mut next_code,
                                        option.to_string(),
                                        RichText::new(format!(
                                            "{}   {option}   {label}",
                                            button_face_label(self.template, option)
                                        ))
                                        .size(11.0),
                                    )
                                    .changed();
                            }
                        });
                    row_hovered |= code_response.response.hovered();
                    let code_clicked = code_response.response.clicked();
                    code_response.response.on_hover_text(format!(
                        "{}  ({next_code})",
                        button_face_label(self.template, &next_code)
                    ));
                    row_interacted |= code_clicked || code_changed;
                    let mut action_changed = false;
                    let action_response = ComboBox::from_id_salt(("binding", path, code))
                        .truncate()
                        .width(action_width)
                        .selected_text(RichText::new(action_label(&next_action)).size(10.5))
                        .show_ui(ui, |ui| {
                            if !section.actions.contains(&next_action.as_str()) {
                                let current = next_action.clone();
                                ui.selectable_value(
                                    &mut next_action,
                                    current.clone(),
                                    RichText::new(format!(
                                        "{}   {current}",
                                        action_label(&current)
                                    ))
                                    .size(11.0),
                                )
                                .on_hover_text("Custom action from the config");
                            }
                            for option in section.actions {
                                action_changed |= ui
                                    .selectable_value(
                                        &mut next_action,
                                        (*option).to_string(),
                                        RichText::new(format!(
                                            "{}   {option}",
                                            action_label(option)
                                        ))
                                        .size(11.0),
                                    )
                                    .changed();
                            }
                        });
                    row_hovered |= action_response.response.hovered();
                    let action_clicked = action_response.response.clicked();
                    action_response.response.on_hover_text(next_action.clone());
                    row_interacted |= action_clicked || action_changed;
                    if code_width > 0.0 {
                        ui.allocate_ui_with_layout(
                            Vec2::new(code_width, 18.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(code).monospace().size(9.5).color(TEXT_DIM),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(format!("Controller code {code}"));
                            },
                        );
                    }
                    remove = ui
                        .add_sized([22.0, 18.0], egui::Button::new("x").small())
                        .on_hover_text("Remove binding")
                        .clicked();
                    row_interacted |= remove;
                    code_changed || action_changed
                })
                .inner
            });
        if row_hovered {
            set_hover_code(ui.ctx(), code);
        }
        // Do not call `frame.response.interact` here. `Frame::show` returns a
        // response after its children have been created, and `interact` adds
        // another full-row widget at that point. Egui gives the last widget
        // priority, so that invisible overlay consumed clicks intended for
        // both combo boxes and the remove button. Child responses above keep
        // row selection without covering those controls.
        if row_interacted {
            self.select_code(code);
        }
        if remove {
            remove_map_key(&mut self.model, path, code);
        } else if next_code != code {
            remove_map_key(&mut self.model, path, code);
            set_map_value(&mut self.model, path, &next_code, &next_action);
            self.select_code(&next_code);
        } else if frame.inner || next_action != action {
            set_map_value(&mut self.model, path, code, &next_action);
        }
        row_interacted
    }

    /// Hold layers under pointer mode: each one replaces the pointer-mode
    /// rows while its hold inputs are active.
    fn hold_layers_section(
        &mut self,
        ui: &mut Ui,
        layers: &[String],
        highlight: Option<&str>,
        staged: Option<&'static str>,
    ) {
        section_gap(ui);
        let mut added = None;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(i18n::label_for_key(
                    "ui.bindings.hold_layers",
                    "Hold layers",
                ))
                .size(11.5)
                .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tt(ui.add(egui::Button::new("+ Chord")), "ui.action.add_chord").clicked() {
                    added = self.add_layer_object(true);
                }
                if tt(ui.add(egui::Button::new("+ Layer")), "ui.action.add_layer").clicked() {
                    added = self.add_layer_object(false);
                }
            });
        });
        ui.add_space(4.0);
        if layers.is_empty() {
            ui.label(
                RichText::new("No hold layers. + Layer adds one with a trigger hold.")
                    .size(10.5)
                    .color(TEXT_MUTED),
            );
        } else {
            let inner = ui.indent("bindings-hold-layers", |ui| {
                for name in layers {
                    self.layer_card(ui, name, highlight, staged);
                }
            });
            let rect = inner.response.rect;
            ui.painter().line_segment(
                [
                    Pos2::new(rect.left() - 9.0, rect.top()),
                    Pos2::new(rect.left() - 9.0, (rect.bottom() - 6.0).max(rect.top())),
                ],
                Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(116, 162, 255, 90)),
            );
        }
        if let Some(name) = added {
            self.context = name;
        }
    }

    /// A single hold layer: the hold that activates it, its bindings, and its
    /// delete action. Nested under pointer mode by `hold_layers_section`.
    fn layer_card(
        &mut self,
        ui: &mut Ui,
        name: &str,
        target: Option<&str>,
        staged: Option<&'static str>,
    ) {
        let path = format!("gamepad.navi.layers.{name}");
        let layer = self.model["gamepad"]["navi"]["layers"][name].clone();
        let title = layer_title(self.template, &layer);
        let is_chord = is_chord_layer(&layer);
        let mut remove_layer = false;
        let frame = card_frame().inner_margin(egui::Margin::symmetric(10, 8));
        let width = ui.available_width();
        let margin = frame.inner_margin.sum().x;
        frame.show(ui, |ui| {
            ui.set_width((width - margin).max(0.0));
            ui.horizontal(|ui| {
                ui.label(RichText::new(&title).size(12.0).strong());
                if is_chord {
                    ui.label(
                        RichText::new(i18n::label_for_key("ui.bindings.chord", "Chord"))
                            .size(9.0)
                            .color(TEXT_DIM),
                    );
                }
                ui.label(RichText::new(name).monospace().size(9.5).color(TEXT_DIM));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Delete").clicked() {
                        remove_layer = true;
                    }
                });
            });
            ui.label(
                RichText::new(
                    i18n::hover_for_key("ui.bindings.layer_statement")
                        .unwrap_or("Replaces the pointer mode bindings while the hold is active."),
                )
                .size(10.5)
                .color(TEXT_MUTED),
            );
            ui.add_space(4.0);
            self.hold_buttons_field(ui, &format!("{path}.hold"));
            self.hold_axes_editor(ui, &path, name);
            self.show_exact_field_error(ui, &path);
            ui.add_space(4.0);
            let bindings_path = format!("{path}.bindings");
            let section = BindingSection {
                context: name,
                path: &bindings_path,
                actions: ACTIONS,
                config_name: "",
            };
            self.used_buttons_strip(ui, &section, target);
            ui.add_space(3.0);
            self.bindings_ui(ui, &section, target, staged);
        });
        ui.add_space(6.0);
        if remove_layer {
            self.context = "base".to_string();
            if let Some(layers) = self.model["gamepad"]["navi"]["layers"].as_object_mut() {
                layers.remove(name);
            }
        }
    }

    /// Hold buttons as face-labelled chips; the picker only offers free
    /// standard buttons and a custom code can still be typed in the TOML.
    fn hold_buttons_field(&mut self, ui: &mut Ui, path: &str) {
        let values = get_path(&self.model, path)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut removed = None;
        let mut added = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(
                RichText::new(i18n::label_for_path(
                    "gamepad.navi.layers.*.hold",
                    "Hold buttons",
                ))
                .size(10.5)
                .color(TEXT_MUTED),
            );
            for (index, value) in values.iter().enumerate() {
                let response = button_chip(ui, self.template, value, false, false);
                if response.hovered() {
                    set_hover_code(ui.ctx(), value);
                }
                if response.clicked() {
                    self.select_code(value);
                }
                if ui
                    .small_button("x")
                    .on_hover_text(format!("Remove {value}"))
                    .clicked()
                {
                    removed = Some(index);
                }
            }
            added = button_menu(ui, "+ Add", &values);
        });
        if let Some(index) = removed {
            if let Some(items) =
                crate::model::get_path_mut(&mut self.model, path).and_then(Value::as_array_mut)
                && index < items.len()
            {
                items.remove(index);
            }
        } else if let Some(button) = added
            && let Some(items) =
                crate::model::get_path_mut(&mut self.model, path).and_then(Value::as_array_mut)
        {
            items.push(json!(button));
            self.select_code(button);
        }
        self.show_field_error(ui, path);
    }

    /// Analog holds for one layer: axis name, threshold, remove, and add.
    fn hold_axes_editor(&mut self, ui: &mut Ui, path: &str, name: &str) {
        let axes_count = self.model["gamepad"]["navi"]["layers"][name]["hold_axes"]
            .as_array()
            .map_or(0, Vec::len);
        let mut remove_axis = None;
        for index in 0..axes_count {
            let axis_path = format!("{path}.hold_axes.{index}");
            ui.horizontal(|ui| {
                let mut axis = get_path(&self.model, &format!("{axis_path}.axis"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                ui.label(
                    RichText::new(axis_label(self.template, &axis))
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut axis)
                            .desired_width(76.0)
                            .font(egui::TextStyle::Monospace),
                    )
                    .on_hover_text("evdev axis, for example ABS_Z")
                    .changed()
                {
                    set_json_path(
                        &mut self.model,
                        &format!("{axis_path}.axis"),
                        Value::String(axis),
                    );
                }
                let mut threshold = get_path(&self.model, &format!("{axis_path}.threshold"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                if numeric_slider(
                    ui,
                    &mut threshold,
                    NumericSpec::new(
                        0.0,
                        100.0,
                        slider_typical::NAVI_HOLD_AXIS_THRESHOLD,
                        1.0,
                        Unit::Percent,
                    ),
                ) {
                    set_json_path(
                        &mut self.model,
                        &format!("{axis_path}.threshold"),
                        json!(threshold),
                    );
                }
                if ui.small_button("Delete").clicked() {
                    remove_axis = Some(index);
                }
            });
            self.show_field_error(ui, &axis_path);
        }
        if let Some(index) = remove_axis
            && let Some(axes) =
                self.model["gamepad"]["navi"]["layers"][name]["hold_axes"].as_array_mut()
        {
            axes.remove(index);
        }
        if tt(ui.button("Add hold axis"), "ui.action.add_hold_axis").clicked() {
            let used_axes = self.model["gamepad"]["navi"]["layers"][name]["hold_axes"]
                .as_array()
                .map(|axes| {
                    axes.iter()
                        .filter_map(|axis| axis.get("axis").and_then(Value::as_str))
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let axis = ["ABS_Z", "ABS_RZ", "ABS_X", "ABS_Y", "ABS_RX", "ABS_RY"]
                .into_iter()
                .find(|candidate| !used_axes.iter().any(|used| used == candidate))
                .unwrap_or("ABS_Z");
            if let Some(axes) =
                self.model["gamepad"]["navi"]["layers"][name]["hold_axes"].as_array_mut()
            {
                axes.push(json!({"axis": axis, "threshold": defaults::trigger_threshold()}));
            }
        }
    }
}

/// A face-labelled button chip used by the per-card strip and hold lists.
fn button_chip(
    ui: &mut Ui,
    template: Template,
    code: &str,
    selected: bool,
    missing: bool,
) -> egui::Response {
    let face = button_face_label(template, code);
    let color = if selected {
        Color32::WHITE
    } else if missing {
        TEXT_DIM
    } else {
        TEXT_MUTED
    };
    let galley = ui
        .painter()
        .layout_no_wrap(face.to_string(), FontId::proportional(9.5), color);
    let width = (galley.size().x + 12.0).max(24.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::click());
    let fill = if selected {
        Color32::from_rgba_unmultiplied(116, 162, 255, 70)
    } else if missing {
        Color32::TRANSPARENT
    } else {
        FIELD_BG
    };
    let stroke = if selected {
        Stroke::new(1.2_f32, ACCENT)
    } else if missing {
        Stroke::new(1.0_f32, TEXT_DIM)
    } else if response.hovered() {
        Stroke::new(1.0_f32, Color32::from_rgb(220, 230, 245))
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    let painter = ui.painter();
    painter.rect(rect, 4.0, fill, stroke, egui::StrokeKind::Inside);
    painter.galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        color,
    );
    response.on_hover_text(format!("{face}  ({code})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use niri_xmb::config::Config;

    #[test]
    fn binding_dropdown_lists_standard_buttons_only() {
        let used = vec!["BTN_SOUTH".to_string(), "0x130".to_string()];
        let options = button_options(&used);
        assert!(!options.iter().any(|(code, _)| *code == "BTN_SOUTH"));
        assert!(options.iter().any(|(code, _)| *code == "BTN_EAST"));

        let mut codes = BUTTONS.iter().map(|(code, _)| *code).collect::<Vec<_>>();
        let count = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), count, "dropdown codes must be unique");
    }

    #[test]
    fn binding_dropdown_codes_pass_config_validation() {
        let mut source = String::from("[gamepad.navi.bindings]\n");
        for (code, _) in BUTTONS {
            source.push_str(&format!("{code} = \"pointer.left\"\n"));
        }
        let config: Config = toml::from_str(&source).unwrap();
        config.validate().unwrap();
        use std::str::FromStr;
        for (code, _) in BUTTONS {
            assert!(
                evdev::KeyCode::from_str(code).is_ok(),
                "{code} must be a known evdev button"
            );
        }
    }

    #[test]
    fn add_binding_autofills_selected_button_and_valid_default() {
        // When 'A' is selected on Xbox, next binding should auto-fill BTN_SOUTH with default confirm for XMB
        let entry = next_binding_entry(Template::Xbox, "A", "gamepad.buttons", XMB_ACTIONS, &[]);
        assert_eq!(entry, Some(("BTN_SOUTH", "confirm")));

        // For Navi base, next binding should auto-fill BTN_SOUTH with default pointer.left
        let entry = next_binding_entry(Template::Xbox, "A", "gamepad.navi.bindings", ACTIONS, &[]);
        assert_eq!(entry, Some(("BTN_SOUTH", "pointer.left")));

        // For D-pad up, next binding should auto-fill BTN_DPAD_UP with default up
        let entry = next_binding_entry(
            Template::Xbox,
            "D-pad up",
            "gamepad.buttons",
            XMB_ACTIONS,
            &[],
        );
        assert_eq!(entry, Some(("BTN_DPAD_UP", "up")));
    }

    #[test]
    fn add_binding_preserves_selection_order_when_selected_already_bound() {
        let used = vec!["BTN_SOUTH".to_string()];
        // When 'A' (BTN_SOUTH) is already bound, next binding cycles hotspots in selection order.
        // In XBOX_HOTSPOTS order, after "A" comes "SELECT" (BTN_SELECT).
        let entry = next_binding_entry(Template::Xbox, "A", "gamepad.buttons", XMB_ACTIONS, &used);
        assert_eq!(entry, Some(("BTN_SELECT", "confirm")));

        let used_two = vec!["BTN_SOUTH".to_string(), "BTN_SELECT".to_string()];
        let entry = next_binding_entry(
            Template::Xbox,
            "A",
            "gamepad.buttons",
            XMB_ACTIONS,
            &used_two,
        );
        // After "SELECT" comes "START" (BTN_START).
        assert_eq!(entry, Some(("BTN_START", "tab")));
    }

    #[test]
    fn add_binding_avoids_invalid_empty_state_when_all_bound() {
        let all_used: Vec<String> = BUTTONS.iter().map(|(c, _)| (*c).to_string()).collect();
        let entry = next_binding_entry(
            Template::Xbox,
            "A",
            "gamepad.buttons",
            XMB_ACTIONS,
            &all_used,
        );
        assert_eq!(
            entry, None,
            "must not produce empty or duplicate binding when all buttons are bound"
        );
    }

    #[test]
    fn ds4_touchpad_unmapped_falls_back_in_order() {
        // Touchpad has code: None. next_binding_entry should find the first hotspot with a code in DS4 order.
        let entry = next_binding_entry(
            Template::Ds4,
            "Touchpad",
            "gamepad.buttons",
            XMB_ACTIONS,
            &[],
        );
        assert!(entry.is_some());
        let (code, action) = entry.unwrap();
        assert!(!code.is_empty());
        assert!(XMB_ACTIONS.contains(&action));
    }

    #[test]
    fn reset_replaces_all_binding_maps_with_the_template() {
        let mut model = json!({
            "gamepad": {
                "buttons": {"BTN_NORTH": "confirm"},
                "navi": {
                    "bindings": {"BTN_NORTH": "pointer.middle"},
                    "layers": {"custom": {"hold": ["BTN_MODE"], "bindings": {}}}
                }
            }
        });
        reset_bindings_model(&mut model);
        let defaults = niri_xmb::config::GamepadConfig::default();
        assert_eq!(
            get_path(&model, "gamepad.buttons"),
            serde_json::to_value(defaults.buttons).ok().as_ref()
        );
        assert_eq!(
            get_path(&model, "gamepad.navi.bindings"),
            serde_json::to_value(defaults.navi.bindings).ok().as_ref()
        );
        assert_eq!(
            get_path(&model, "gamepad.navi.layers"),
            serde_json::to_value(defaults.navi.layers).ok().as_ref()
        );
        assert_eq!(
            get_path(&model, "gamepad.navi.bindings.BTN_NORTH"),
            Some(&json!("xmb.open"))
        );
    }

    #[test]
    fn binding_sections_use_their_action_sets() {
        // Context "xmb" must use XMB_ACTIONS
        assert!(XMB_ACTIONS.contains(&"confirm"));
        assert!(!XMB_ACTIONS.contains(&"pointer.left"));

        // Context "base" or layers must use ACTIONS
        assert!(ACTIONS.contains(&"pointer.left"));
        assert!(!ACTIONS.contains(&"confirm"));
    }

    #[test]
    fn face_labels_follow_the_selected_template() {
        assert_eq!(button_face_label(Template::Xbox, "BTN_SOUTH"), "A");
        assert_eq!(button_face_label(Template::Xbox, "BTN_EAST"), "B");
        assert_eq!(button_face_label(Template::Xbox, "BTN_WEST"), "X");
        assert_eq!(button_face_label(Template::Xbox, "BTN_NORTH"), "Y");
        assert_eq!(button_face_label(Template::Xbox, "BTN_TL"), "LB");
        assert_eq!(button_face_label(Template::Xbox, "BTN_SELECT"), "Select");
        assert_eq!(button_face_label(Template::Ds4, "BTN_SOUTH"), "Cross");
        assert_eq!(button_face_label(Template::Ds4, "BTN_EAST"), "Circle");
        assert_eq!(button_face_label(Template::Ds4, "BTN_WEST"), "Square");
        assert_eq!(button_face_label(Template::Ds4, "BTN_NORTH"), "Triangle");
        assert_eq!(button_face_label(Template::Ds4, "BTN_TL"), "L1");
        assert_eq!(button_face_label(Template::Ds4, "BTN_START"), "Options");
        // Switch prints its face buttons by position: X top, Y left, A right,
        // B bottom, while evdev keeps the Xbox code names.
        assert_eq!(button_face_label(Template::Switch, "BTN_SOUTH"), "B");
        assert_eq!(button_face_label(Template::Switch, "BTN_EAST"), "A");
        assert_eq!(button_face_label(Template::Switch, "BTN_WEST"), "Y");
        assert_eq!(button_face_label(Template::Switch, "BTN_NORTH"), "X");
        assert_eq!(button_face_label(Template::Switch, "BTN_TL"), "L");
        assert_eq!(button_face_label(Template::Switch, "BTN_TR2"), "ZR");
        assert_eq!(button_face_label(Template::Xbox, "0x130"), "?");

        // Every standard button has a real face label in every template.
        for template in [Template::Xbox, Template::Ds4, Template::Switch] {
            for (code, _) in BUTTONS {
                assert_ne!(
                    button_face_label(template, code),
                    "?",
                    "{code} has no face label for {}",
                    match template {
                        Template::Xbox => "Xbox",
                        Template::Ds4 => "DS4",
                        Template::Switch => "Switch",
                    }
                );
            }
        }
    }

    #[test]
    fn action_labels_state_what_the_action_does() {
        assert_eq!(action_label("tab"), "Next output");
        assert_eq!(action_label("back"), "Previous output");
        assert_eq!(action_label("close"), "Close popup");
        assert_eq!(action_label("open"), "Open popup");
        assert_eq!(action_label("confirm"), "Activate selection");
        assert_eq!(action_label("pointer.left"), "Left click");
        assert_eq!(action_label("pointer.scroll-down"), "Scroll down");
        assert_eq!(action_label("niri.focus-workspace-next"), "Next workspace");
        assert_eq!(
            action_label("niri.move-window-monitor-prev"),
            "Move window to previous monitor"
        );
        assert_eq!(action_label("key.esc"), "Press Esc");
        assert_eq!(action_label("key.f10"), "Press F10");
        assert_eq!(action_label("key.a"), "Press A");
        // Custom values stay visible instead of being hidden behind a label.
        assert_eq!(action_label("custom.action"), "custom.action");
    }

    #[test]
    fn context_titles_name_the_situation() {
        assert_eq!(context_title("xmb"), Some("Popup open"));
        assert_eq!(context_title("base"), Some("Pointer mode"));
        assert_eq!(context_title("monitor"), None);

        let hold = json!({"hold": ["BTN_TL"], "hold_axes": []});
        assert_eq!(layer_title(Template::Xbox, &hold), "While holding LB");
        let chord = json!({"hold": ["BTN_TL", "BTN_TR"], "hold_axes": []});
        assert_eq!(layer_title(Template::Xbox, &chord), "While holding LB + RB");
        let axis = json!({
            "hold": [],
            "hold_axes": [{"axis": "ABS_Z", "threshold": 0.25}]
        });
        assert_eq!(layer_title(Template::Xbox, &axis), "While holding LT 25%");
        assert_eq!(layer_title(Template::Ds4, &axis), "While holding L2 25%");
        let empty = json!({"hold": [], "hold_axes": []});
        assert_eq!(
            layer_title(Template::Xbox, &empty),
            "While holding (no input)"
        );
    }

    #[test]
    fn used_buttons_follow_controller_order() {
        let codes = vec![
            "BTN_SOUTH".to_string(),
            "BTN_TL".to_string(),
            "BTN_DPAD_UP".to_string(),
        ];
        assert_eq!(
            ordered_codes(Template::Xbox, &codes),
            vec!["BTN_TL", "BTN_DPAD_UP", "BTN_SOUTH"]
        );
        // Unknown codes append in config order instead of disappearing.
        let mut with_custom = codes.clone();
        with_custom.push("0x130".to_string());
        assert_eq!(
            ordered_codes(Template::Xbox, &with_custom).last(),
            Some(&"0x130".to_string())
        );
    }

    #[test]
    fn chord_layers_need_two_inputs_with_at_least_one_button() {
        let two_buttons = json!({"hold": ["BTN_START", "BTN_SELECT"], "hold_axes": []});
        assert!(is_chord_layer(&two_buttons));
        let button_and_axis = json!({
            "hold": ["BTN_START"],
            "hold_axes": [{"axis": "ABS_Z", "threshold": 0.25}]
        });
        assert!(is_chord_layer(&button_and_axis));
        // Two triggers only is the monitor-style layer, not a button chord.
        let two_axes = json!({
            "hold": [],
            "hold_axes": [
                {"axis": "ABS_Z", "threshold": 0.25},
                {"axis": "ABS_RZ", "threshold": 0.25}
            ]
        });
        assert!(!is_chord_layer(&two_axes));
        let one_button = json!({"hold": ["BTN_TL"], "hold_axes": []});
        assert!(!is_chord_layer(&one_button));
        assert!(!is_chord_layer(&json!({})));
    }

    #[test]
    fn layer_holds_recognize_the_hold_button_not_a_binding() {
        let layer =
            json!({"hold": ["BTN_START", "BTN_SELECT"], "bindings": {"BTN_SOUTH": "xmb.open"}});
        assert!(layer_holds(&layer, "BTN_START"));
        assert!(layer_holds(&layer, "BTN_SELECT"));
        assert!(!layer_holds(&layer, "BTN_SOUTH"));
        assert!(!layer_holds(&json!({"hold": []}), "BTN_START"));
    }

    #[test]
    fn dropdown_hover_code_round_trips_through_egui_data() {
        let ctx = egui::Context::default();
        clear_hover_code(&ctx);
        assert_eq!(hovered_code(&ctx), None);
        set_hover_code(&ctx, "BTN_SOUTH");
        assert_eq!(hovered_code(&ctx).as_deref(), Some("BTN_SOUTH"));
        clear_hover_code(&ctx);
        assert_eq!(hovered_code(&ctx), None);
    }
}
