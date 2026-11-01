//! Bindings and hold-layer editor: rows, dropdowns, add-binding and conflict marking.

use crate::controller::Template;
use crate::model::{
    binding_path, defaults, ensure_object_path, get_path, remove_map_key, set_json_path,
    set_map_value,
};
use crate::validation;
use crate::widgets::{NumericSpec, Unit, numeric_slider};
use crate::{ACTIONS, StudioApp, TEXT_MUTED, XMB_ACTIONS, i18n, tt};
use eframe::egui;
use egui::{Align, Color32, ComboBox, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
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

/// One binding map in the flat list: its context key, config path, the
/// actions it accepts, and its heading (layers draw their own header).
struct BindingSection<'a> {
    context: &'a str,
    path: &'a str,
    actions: &'a [&'a str],
    title: Option<&'a str>,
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
    /// Every binding map in one flat list: XMB, Navi, then each hold layer
    /// with its hold inputs. Returns the rows (or the staged row) for the
    /// selected controller button so the card can link each to the control.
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

        let mut rects = self.bindings_ui(
            ui,
            BindingSection {
                context: "xmb",
                path: "gamepad.buttons",
                actions: XMB_ACTIONS,
                title: Some("XMB"),
            },
            target,
            staged,
        );
        section_gap(ui);
        rects.extend(self.bindings_ui(
            ui,
            BindingSection {
                context: "base",
                path: "gamepad.navi.bindings",
                actions: ACTIONS,
                title: Some("Navi"),
            },
            target,
            staged,
        ));
        for name in &layers {
            section_gap(ui);
            rects.extend(self.layer_editor(ui, name, target, staged));
        }
        section_gap(ui);
        let mut reset = false;
        ui.horizontal(|ui| {
            if ui.button("Reset bindings to template").clicked() {
                reset = true;
            }
            ui.label(
                RichText::new("Replaces XMB, Navi, and layer bindings with the defaults.")
                    .size(10.5)
                    .color(TEXT_MUTED),
            );
        });
        if reset {
            self.reset_bindings_to_template();
        }
        ui.horizontal(|ui| {
            if let Some(name) = self.add_layer_button(ui) {
                self.context = name;
            }
        });
        rects
    }

    /// Replace every gamepad binding map with the daemon default template as
    /// one model edit, so the normal history and patch paths apply it.
    fn reset_bindings_to_template(&mut self) {
        reset_bindings_model(&mut self.model);
        self.context = "base".to_string();
    }

    /// Seed a fresh layer object with an unused name; returns the name so the
    /// caller can jump to its tab.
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

    fn add_layer_button(&mut self, ui: &mut Ui) -> Option<String> {
        let mut added = None;
        if tt(ui.add(egui::Button::new("+ Layer")), "ui.action.add_layer").clicked() {
            added = self.add_layer_object(false);
        }
        if ui
            .button("+ Chord")
            .on_hover_text("Create a valid layer holding Start, then bind another button")
            .clicked()
        {
            added = self.add_layer_object(true);
        }
        added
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

    fn bindings_ui(
        &mut self,
        ui: &mut Ui,
        section: BindingSection<'_>,
        highlight: Option<&str>,
        staged: Option<&'static str>,
    ) -> Vec<Rect> {
        let BindingSection {
            context,
            path,
            actions,
            title,
        } = section;
        let entries = get_path(&self.model, path)
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .map(|(code, action)| (code.clone(), action.as_str().unwrap_or("").to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if let Some(title) = title {
            let title_response = ui.add(
                egui::Label::new(RichText::new(title).size(11.5).strong()).sense(Sense::hover()),
            );
            if let Some(hover) = i18n::hover_for(None, title) {
                title_response.on_hover_text(hover);
            }
            ui.add_space(3.0);
        }
        let mut targets = Vec::new();
        let mut touched = false;
        if entries.is_empty() {
            ui.label(RichText::new("No bindings").size(11.0).color(TEXT_MUTED));
        } else if ui.available_width() >= 640.0 && entries.len() > 1 {
            let left = entries.len().div_ceil(2);
            ui.columns(2, |cols| {
                for (index, (code, action)) in entries.iter().enumerate() {
                    let column = if index < left { 0 } else { 1 };
                    let (rect, interacted) =
                        self.binding_row(&mut cols[column], path, actions, code, action, highlight);
                    targets.extend(rect);
                    touched |= interacted;
                }
            });
        } else {
            for (code, action) in &entries {
                let (rect, interacted) =
                    self.binding_row(ui, path, actions, code, action, highlight);
                targets.extend(rect);
                touched |= interacted;
            }
        }
        self.show_errors_for_prefix(ui, path);
        if let Some(code) = staged.filter(|_| self.context == context) {
            targets.push(self.staged_row(ui, path, actions, code));
        }
        let used = entries
            .iter()
            .map(|(code, _)| code.clone())
            .collect::<Vec<_>>();
        let candidate = self.next_binding_entry(path, actions, &used);
        ui.horizontal(|ui| {
            let can_add = candidate.is_some();
            let add_btn = ui.add_enabled(can_add, egui::Button::new("Add binding"));
            let response = tt(add_btn, "ui.action.add_binding");
            if response.clicked()
                && let Some((code, action)) = candidate
            {
                touched = true;
                set_map_value(&mut self.model, path, code, action);
                self.select_code(code);
            }
            if !can_add {
                response.on_disabled_hover_text("All standard buttons are bound in this map");
            }
            if let Some(code) = button_menu(ui, "▾", &used) {
                touched = true;
                let action = self.default_action_for_code(path, actions, code);
                set_map_value(&mut self.model, path, code, action);
                self.select_code(code);
            }
        });
        if touched {
            self.context = context.to_string();
        }
        targets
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
        }
    }

    /// Row for a selected button that has no binding yet: the button is
    /// filled in, the action starts blank, and picking one writes the binding.
    fn staged_row(&mut self, ui: &mut Ui, path: &str, actions: &[&str], code: &str) -> Rect {
        let mut action = String::new();
        let frame = egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(116, 162, 255, 30))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(116, 162, 255, 110),
            ))
            .corner_radius(4.0)
            .inner_margin(egui::Margin::symmetric(4, 1))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(false, |ui| {
                        ComboBox::from_id_salt(("staged-code", path))
                            .truncate()
                            .width(120.0)
                            .selected_text(RichText::new(code).monospace())
                            .show_ui(ui, |_| {});
                    });
                    // Cap the combo so a long action name truncates instead of
                    // widening the row (and with it the whole card).
                    ui.scope(|ui| {
                        ui.set_max_width((ui.available_width() - 34.0).max(100.0));
                        ComboBox::from_id_salt(("staged-action", path, code))
                            .truncate()
                            .width(ui.available_width())
                            .selected_text("")
                            .show_ui(ui, |ui| {
                                for option in actions {
                                    ui.selectable_value(
                                        &mut action,
                                        (*option).to_string(),
                                        *option,
                                    );
                                }
                            });
                    });
                });
            });
        if !action.is_empty() {
            set_map_value(&mut self.model, path, code, &action);
        }
        frame.response.rect
    }

    fn binding_row(
        &mut self,
        ui: &mut Ui,
        path: &str,
        actions: &[&str],
        code: &str,
        action: &str,
        highlight: Option<&str>,
    ) -> (Option<Rect>, bool) {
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
                    let mut code_changed = false;
                    let code_response = ComboBox::from_id_salt(("binding-code", path, code))
                        .truncate()
                        .width(120.0)
                        .selected_text(RichText::new(&next_code).monospace())
                        .show_ui(ui, |ui| {
                            if !BUTTONS.iter().any(|(name, _)| *name == next_code) {
                                let current = next_code.clone();
                                ui.selectable_value(
                                    &mut next_code,
                                    current.clone(),
                                    RichText::new(current).monospace(),
                                )
                                .on_hover_text("Custom button code from the config");
                            }
                            for (option, label) in button_options(&used) {
                                code_changed |= ui
                                    .selectable_value(
                                        &mut next_code,
                                        option.to_string(),
                                        RichText::new(format!("{option}   {label}"))
                                            .monospace()
                                            .size(11.0),
                                    )
                                    .changed();
                            }
                        });
                    row_interacted |= code_response.response.clicked() || code_changed;
                    let mut action_changed = false;
                    let action_response = ui
                        .scope(|ui| {
                            // Cap the combo so a long action name truncates
                            // instead of widening the row (and the card).
                            ui.set_max_width((ui.available_width() - 34.0).max(100.0));
                            ComboBox::from_id_salt(("binding", path, code))
                                .truncate()
                                .width(ui.available_width())
                                .selected_text(&next_action)
                                .show_ui(ui, |ui| {
                                    for option in actions {
                                        action_changed |= ui
                                            .selectable_value(
                                                &mut next_action,
                                                (*option).to_string(),
                                                *option,
                                            )
                                            .changed();
                                    }
                                })
                        })
                        .inner;
                    row_interacted |= action_response.response.clicked() || action_changed;
                    remove = ui
                        .small_button("x")
                        .on_hover_text("Remove binding")
                        .clicked();
                    row_interacted |= remove;
                    code_changed || action_changed
                })
                .inner
            });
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
        (selected.then_some(frame.response.rect), row_interacted)
    }

    /// A single hold layer: name + delete, hold buttons and axes, and its
    /// bindings. One section of the flat list in `merged_bindings`.
    fn layer_editor(
        &mut self,
        ui: &mut Ui,
        name: &str,
        target: Option<&str>,
        staged: Option<&'static str>,
    ) -> Vec<Rect> {
        let mut remove_layer = None;
        let path = format!("gamepad.navi.layers.{name}");
        ui.horizontal(|ui| {
            ui.label(RichText::new("Layer").size(11.5).strong());
            ui.label(RichText::new(name).monospace().size(11.5).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Delete").clicked() {
                    remove_layer = Some(name.to_string());
                    self.context = "base".to_string();
                }
            });
        });
        ui.add_space(4.0);
        self.button_list_field(ui, &format!("{path}.hold"), "Hold buttons");
        let axes_count = self.model["gamepad"]["navi"]["layers"][&name]["hold_axes"]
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
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut axis)
                            .desired_width(90.0)
                            .font(egui::TextStyle::Monospace),
                    )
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
                self.model["gamepad"]["navi"]["layers"][&name]["hold_axes"].as_array_mut()
        {
            axes.remove(index);
        }
        if tt(ui.button("Add hold axis"), "ui.action.add_hold_axis").clicked() {
            let used_axes = self.model["gamepad"]["navi"]["layers"][&name]["hold_axes"]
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
                self.model["gamepad"]["navi"]["layers"][&name]["hold_axes"].as_array_mut()
            {
                axes.push(json!({"axis": axis, "threshold": defaults::trigger_threshold()}));
            }
        }
        self.show_exact_field_error(ui, &path);
        ui.add_space(4.0);
        let bindings_path = format!("{path}.bindings");
        let rects = self.bindings_ui(
            ui,
            BindingSection {
                context: name,
                path: &bindings_path,
                actions: ACTIONS,
                title: None,
            },
            target,
            staged,
        );
        if let Some(name) = remove_layer
            && let Some(layers) = self.model["gamepad"]["navi"]["layers"].as_object_mut()
        {
            layers.remove(&name);
        }
        rects
    }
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
}
