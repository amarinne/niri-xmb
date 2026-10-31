//! Generic field editors, form rows and their layout helpers for the studio.

use crate::bindings::{BUTTONS, button_menu};
use crate::i18n;
use crate::model::{
    LengthUnit, format_f64_editor_value, format_length_value, get_path, get_path_mut,
    is_intermediate_numeric, length_slider_bounds, numeric_value_text, parse_length_value,
    parse_number_value, parse_signed_value, parse_unsigned_value, set_json_path,
    toggle_length_value,
};
use crate::{BORDER, CARD, ERROR, StudioApp, TEXT_MUTED, WARN, color_to_hex, style_color};
use eframe::egui;
use egui::color_picker::Alpha;
use egui::{Align2, ComboBox, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use niri_xmb::config::ConfigLengthKind;
use niri_xmb::preview::snapshot_from_json;
use serde_json::{Value, json};

pub(super) fn section_card(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let title_response = ui.add(
                egui::Label::new(RichText::new(title).size(12.5).strong()).sense(Sense::hover()),
            );
            if let Some(hover) = i18n::hover_for(None, title) {
                title_response.on_hover_text(hover);
            }
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(6.0);
            add(ui);
        });
    ui.add_space(8.0);
}

/// Field row whose label and hover text come from the i18n catalog by
/// config path (see `i18n.rs`); `label` is only the fallback.
///
/// Labels are right-aligned in a fixed-width box so the inputs of
/// consecutive rows start at the same x position. (`Ui::add_sized` centers
/// its content, which leaves both label edges ragged.)
/// Source picker used by the pointer and scroll groups. Returns the chosen
/// option index so the caller maps it to a persisted source value.
pub(super) fn source_selector(
    ui: &mut Ui,
    id_salt: &str,
    display: &str,
    options: &[&str],
    selected: usize,
    enabled: bool,
) -> Option<usize> {
    let mut chosen = None;
    ui.add_enabled_ui(enabled, |ui| {
        ComboBox::from_id_salt(id_salt)
            .width(170.0)
            .selected_text(display)
            .show_ui(ui, |ui| {
                for (index, option) in options.iter().enumerate() {
                    if ui.selectable_label(index == selected, *option).clicked() {
                        chosen = Some(index);
                    }
                }
            })
            .response
            .on_disabled_hover_text("Desktop map only");
    });
    chosen
}

/// Inline conflict banner: cause, the concrete keys a fix touches, and at
/// most a short row of actions. Returns the clicked action index.
pub(super) fn conflict_banner(
    ui: &mut Ui,
    title: &str,
    details: &str,
    keys: &[String],
    actions: &[&str],
) -> Option<usize> {
    let color = WARN;
    let mut clicked = None;
    egui::Frame::new()
        .fill(egui::Color32::from_rgba_unmultiplied(
            color.r(),
            color.g(),
            color.b(),
            22,
        ))
        .stroke(Stroke::new(1.0_f32, color))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(11.0).strong().color(color));
            });
            ui.label(RichText::new(details).size(10.5).color(crate::TEXT));
            if !keys.is_empty() {
                ui.label(
                    RichText::new(keys.join("  ·  "))
                        .monospace()
                        .size(9.0)
                        .color(crate::TEXT_DIM),
                );
            }
            ui.horizontal_wrapped(|ui| {
                for (index, action) in actions.iter().enumerate() {
                    if ui.small_button(*action).clicked() {
                        clicked = Some(index);
                    }
                }
            });
        });
    ui.add_space(6.0);
    clicked
}

pub(super) fn field_row_path(
    ui: &mut Ui,
    path: Option<&str>,
    label: &str,
    add: impl FnOnce(&mut Ui) -> bool,
) -> bool {
    let label = path.map_or(label, |path| i18n::label_for_path(path, label));
    let label_width = stable_label_width(ui);
    ui.horizontal(|ui| {
        let label_response = right_label(ui, label_width, label);
        if let Some(hover) = i18n::hover_for(path, label) {
            label_response.on_hover_text(hover);
        }
        add(ui)
    })
    .inner
}

/// Numeric types the numeric editors drive. Each keeps the text the user
/// typed visible until it parses, and only then writes a JSON number back.
pub(super) trait NumericValue: egui::emath::Numeric {
    /// `f64` editors right-align their text so decimal points line up;
    /// integer editors stay left-aligned like the surrounding form rows.
    const RIGHT_ALIGNED: bool;

    fn parse(text: &str) -> Option<Self>;

    /// Canonical text for a value the slider or drag box produced.
    fn editor_text(self) -> String;

    /// Model value for the current text; unparsable text is kept as a
    /// string so the field error stays visible while editing.
    fn to_json(text: &str) -> Value;
}

impl NumericValue for f64 {
    const RIGHT_ALIGNED: bool = true;

    fn parse(text: &str) -> Option<Self> {
        text.trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
    }

    fn editor_text(self) -> String {
        format_f64_editor_value(self)
    }

    fn to_json(text: &str) -> Value {
        parse_number_value(text)
    }
}

impl NumericValue for u64 {
    const RIGHT_ALIGNED: bool = false;

    fn parse(text: &str) -> Option<Self> {
        text.trim().parse::<u64>().ok()
    }

    fn editor_text(self) -> String {
        self.to_string()
    }

    fn to_json(text: &str) -> Value {
        parse_unsigned_value(text)
    }
}

impl NumericValue for i64 {
    const RIGHT_ALIGNED: bool = false;

    fn parse(text: &str) -> Option<Self> {
        text.trim().parse::<i64>().ok()
    }

    fn editor_text(self) -> String {
        self.to_string()
    }

    fn to_json(text: &str) -> Value {
        parse_signed_value(text)
    }
}

/// Bounds, step and unit for one numeric row, so the editor, slider and
/// field wrappers do not repeat four arguments each.
#[derive(Clone, Copy)]
pub(super) struct NumericSpec<T> {
    min: T,
    max: T,
    step: f64,
    suffix: &'static str,
}

impl<T> NumericSpec<T> {
    pub(super) const fn new(min: T, max: T, step: f64, suffix: &'static str) -> Self {
        Self {
            min,
            max,
            step,
            suffix,
        }
    }
}

/// Snap `value` to the multiples of `step` and trim float noise, so a drag
/// yields 0.1 instead of 0.0999999. Bounds win over the grid, and are
/// trimmed the same way.
fn snap_to_step<T: NumericValue>(value: T, spec: NumericSpec<T>) -> T {
    if spec.step <= 0.0 {
        return value;
    }
    let decimals = (0..=6)
        .find(|decimals| {
            let scaled = spec.step * 10f64.powi(*decimals);
            (scaled - scaled.round()).abs() < 1e-9
        })
        .unwrap_or(6);
    let trim = |raw: f64| {
        let scale = 10f64.powi(decimals);
        T::from_f64((raw * scale).round() / scale)
    };
    let snapped = trim((value.to_f64() / spec.step).round() * spec.step);
    trim(clamp(snapped, spec.min, spec.max).to_f64())
}

fn clamp<T: PartialOrd + Copy>(value: T, min: T, max: T) -> T {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// A compact slider paired with an unrestricted numeric editor. The slider
/// covers the useful everyday range; typing remains available for larger or
/// more precise values accepted by the daemon validator.
pub(super) fn numeric_editor<T: NumericValue>(
    ui: &mut Ui,
    text: &mut String,
    spec: NumericSpec<T>,
) -> bool {
    let before = text.clone();
    let parsed = T::parse(text);
    ui.horizontal(|ui| {
        let width = numeric_slider_width(ui, spec.suffix);
        let mut slider_value = clamp(parsed.unwrap_or(spec.min), spec.min, spec.max);
        let slider = egui::Slider::new(&mut slider_value, spec.min..=spec.max)
            .step_by(spec.step)
            .show_value(false);
        // A slider sizes itself from `slider_width`, not from `add_sized`.
        ui.spacing_mut().slider_width = width;
        let slider_changed = ui
            .add_enabled_ui(parsed.is_some(), |ui| ui.add_sized([width, 20.0], slider))
            .inner
            .changed();
        if slider_changed {
            *text = snap_to_step(slider_value, spec).editor_text();
        }
        let mut edit = egui::TextEdit::singleline(text);
        if T::RIGHT_ALIGNED {
            edit = edit.horizontal_align(egui::Align::RIGHT);
        }
        let response = ui.add_sized([64.0, 20.0], edit);
        paint_invalid_border(
            ui,
            response.rect,
            !is_intermediate_numeric(text) && parsed.is_none(),
        );
        static_unit_label(ui, spec.suffix);
    });
    *text != before
}

pub(super) fn paint_invalid_border(ui: &mut Ui, rect: Rect, invalid: bool) {
    if invalid {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            3.0,
            Stroke::new(1.0_f32, ERROR),
            StrokeKind::Outside,
        );
    }
}

/// Slider plus drag box for a value that is always valid, used by the
/// trigger curve and axis threshold editors.
pub(super) fn numeric_slider<T: NumericValue>(
    ui: &mut Ui,
    value: &mut T,
    spec: NumericSpec<T>,
) -> bool {
    let before = *value;
    ui.horizontal(|ui| {
        let width = numeric_slider_width(ui, spec.suffix);
        ui.spacing_mut().slider_width = width;
        ui.add_sized(
            [width, 20.0],
            egui::Slider::new(&mut *value, spec.min..=spec.max)
                .step_by(spec.step)
                .show_value(false),
        );
        ui.add(
            egui::DragValue::new(value)
                .speed(spec.step)
                .range(spec.min..=spec.max),
        );
        static_unit_label(ui, spec.suffix);
    });
    *value = snap_to_step(*value, spec);
    *value != before
}

pub(super) fn static_unit_label(ui: &mut Ui, suffix: &str) {
    let unit = suffix.trim();
    if !unit.is_empty() {
        ui.label(RichText::new(unit).color(TEXT_MUTED));
    }
}

/// Sliders stop growing here: a wider track makes a value far from its label
/// and crowds out whatever shares the row.
const MAX_SLIDER_WIDTH: f32 = 160.0;

pub(super) fn numeric_slider_width(ui: &Ui, suffix: &str) -> f32 {
    // Room for the unit text after the value box (about 6.5 px a glyph).
    let unit = suffix.trim().chars().count() as f32;
    let unit_reserve = if unit == 0.0 { 0.0 } else { unit * 6.5 + 10.0 };
    (ui.available_width() - 84.0 - unit_reserve).clamp(40.0, MAX_SLIDER_WIDTH)
}

/// Form label with its right edge flush against the input that follows.
///
/// Reserves a fixed-width box (so every input in a column starts at the same
/// x) and paints the text right-aligned inside it. A `Label` widget cannot do
/// this: `Ui::add_sized` centers its content, and a shrink-to-text galley in
/// a `top_down(Align::RIGHT)` box still lands on the left.
pub(super) fn right_label(ui: &mut Ui, width: f32, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::hover());
    ui.painter().text(
        rect.right_center(),
        Align2::RIGHT_CENTER,
        label,
        FontId::proportional(12.0),
        TEXT_MUTED,
    );
    response
}

pub(super) fn input_width(ui: &Ui) -> f32 {
    (ui.available_width() - 2.0).clamp(64.0, 360.0)
}

pub(super) fn segmented_option_label(value: &str) -> String {
    value
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Fixed form label width. Proportional label widths drift apart when the
/// window is resized or the UI is zoomed because each column measures a
/// different available width; one constant keeps every input in a column
/// starting at the same x. Very narrow panels still get a smaller box so
/// the input keeps some room.
pub(super) const LABEL_WIDTH: f32 = 120.0;

pub(super) fn stable_label_width(ui: &Ui) -> f32 {
    LABEL_WIDTH.min(ui.available_width() * 0.55).max(72.0)
}

impl StudioApp {
    pub(super) fn text_field(&mut self, ui: &mut Ui, path: &str, label: &str) {
        let mut value = get_path(&self.model, path)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let changed = field_row_path(ui, Some(path), label, |ui| {
            ui.add(egui::TextEdit::singleline(&mut value).desired_width(input_width(ui)))
                .changed()
        });
        if changed {
            // An empty theme means "no theme", not an invalid empty path.
            if path == "theme" && value.trim().is_empty() {
                set_json_path(&mut self.model, path, Value::Null);
            } else {
                set_json_path(&mut self.model, path, Value::String(value));
            }
        }
        self.show_theme_override(ui, path);
        self.show_field_error(ui, path);
    }

    pub(super) fn bool_field(&mut self, ui: &mut Ui, path: &str, label: &str) {
        let mut value = get_path(&self.model, path)
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let changed = field_row_path(ui, Some(path), label, |ui| {
            ui.checkbox(&mut value, "").changed()
        });
        if changed {
            set_json_path(&mut self.model, path, Value::Bool(value));
        }
    }

    fn numeric_field<T: NumericValue>(
        &mut self,
        ui: &mut Ui,
        path: &str,
        label: &str,
        spec: NumericSpec<T>,
    ) {
        let initial =
            get_path(&self.model, path).map_or_else(|| "0".to_string(), numeric_value_text);
        let mut text = self.numeric_text.get(path).cloned().unwrap_or(initial);
        let changed = field_row_path(ui, Some(path), label, |ui| {
            numeric_editor(ui, &mut text, spec)
        });
        if changed {
            self.numeric_text.insert(path.to_string(), text.clone());
            set_json_path(&mut self.model, path, T::to_json(&text));
        }
        self.show_theme_override(ui, path);
        self.show_field_error(ui, path);
    }

    pub(super) fn f32_field(
        &mut self,
        ui: &mut Ui,
        path: &str,
        label: &str,
        min: f64,
        max: f64,
        speed: f64,
    ) {
        self.numeric_field(ui, path, label, NumericSpec::new(min, max, speed, ""));
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn slider_f32_field(
        &mut self,
        ui: &mut Ui,
        path: &str,
        label: &str,
        min: f64,
        max: f64,
        step: f64,
        suffix: &'static str,
    ) {
        self.numeric_field(ui, path, label, NumericSpec::new(min, max, step, suffix));
    }

    pub(super) fn u64_field(&mut self, ui: &mut Ui, path: &str, label: &str, min: u64, max: u64) {
        self.numeric_field(ui, path, label, NumericSpec::new(min, max, 1.0, ""));
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn slider_u64_field(
        &mut self,
        ui: &mut Ui,
        path: &str,
        label: &str,
        min: u64,
        max: u64,
        step: u64,
        suffix: &'static str,
    ) {
        self.numeric_field(
            ui,
            path,
            label,
            NumericSpec::new(min, max, step as f64, suffix),
        );
    }

    pub(super) fn i64_field(&mut self, ui: &mut Ui, path: &str, label: &str, min: i64, max: i64) {
        self.numeric_field(ui, path, label, NumericSpec::new(min, max, 1.0, ""));
    }

    pub(super) fn combo_field(&mut self, ui: &mut Ui, path: &str, label: &str, options: &[&str]) {
        let mut value = get_path(&self.model, path)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let old = value.clone();
        let changed = field_row_path(ui, Some(path), label, |ui| {
            let mut changed = false;
            ComboBox::from_id_salt(path)
                .width(input_width(ui).clamp(90.0, 280.0))
                .selected_text(&value)
                .show_ui(ui, |ui| {
                    for option in options {
                        changed |= ui
                            .selectable_value(&mut value, (*option).to_string(), *option)
                            .changed();
                    }
                });
            changed
        });
        if changed || value != old {
            set_json_path(&mut self.model, path, Value::String(value));
        }
        self.show_theme_override(ui, path);
        self.show_field_error(ui, path);
    }

    pub(super) fn segmented_field(
        &mut self,
        ui: &mut Ui,
        path: &str,
        label: &str,
        options: &[&str],
    ) {
        let mut value = get_path(&self.model, path)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let old = value.clone();
        let changed = field_row_path(ui, Some(path), label, |ui| {
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                for option in options {
                    changed |= ui
                        .selectable_value(
                            &mut value,
                            (*option).to_string(),
                            segmented_option_label(option),
                        )
                        .changed();
                }
            });
            changed
        });
        if changed || value != old {
            set_json_path(&mut self.model, path, Value::String(value));
        }
        self.show_theme_override(ui, path);
        self.show_field_error(ui, path);
    }

    pub(super) fn list_field(&mut self, ui: &mut Ui, path: &str, label: &str) {
        let value = get_path(&self.model, path)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let mut text = value;
        let changed = field_row_path(ui, Some(path), label, |ui| {
            ui.add(egui::TextEdit::singleline(&mut text).desired_width(input_width(ui)))
                .changed()
        });
        if changed {
            let values = text
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(|part| Value::String(part.to_string()))
                .collect::<Vec<_>>();
            set_json_path(&mut self.model, path, Value::Array(values));
        }
        self.show_theme_override(ui, path);
        self.show_field_error(ui, path);
    }

    /// Multi-select for button-code lists such as the open combo, the mode
    /// toggle, and layer hold buttons.
    pub(super) fn button_list_field(&mut self, ui: &mut Ui, path: &str, label: &str) {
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
        field_row_path(ui, Some(path), label, |ui| {
            for (index, value) in values.iter().enumerate() {
                let mut text = RichText::new(format!("{value}  ×")).monospace().size(10.5);
                if !BUTTONS.iter().any(|(name, _)| *name == value.as_str()) {
                    text = text.color(WARN);
                }
                if ui.small_button(text).on_hover_text("Remove").clicked() {
                    removed = Some(index);
                }
            }
            added = button_menu(ui, "+ Add", &values);
            removed.is_some() || added.is_some()
        });
        if let Some(index) = removed {
            if let Some(items) = get_path_mut(&mut self.model, path).and_then(Value::as_array_mut)
                && index < items.len()
            {
                items.remove(index);
            }
        } else if let Some(button) = added
            && let Some(items) = get_path_mut(&mut self.model, path).and_then(Value::as_array_mut)
        {
            items.push(json!(button));
        }
        self.show_theme_override(ui, path);
        self.show_field_error(ui, path);
    }

    pub(super) fn length_reference_extent(&self, path: &str) -> Option<f64> {
        let live = self.live.lock().ok()?.clone();
        let snapshot = snapshot_from_json(&live.snapshot)?;
        let output = snapshot
            .focused_output()
            .and_then(|name| snapshot.outputs.get(name))?;
        if path.contains("height") || path.contains("fixed_y") {
            Some(output.height.max(1) as f64)
        } else {
            Some(output.width.max(1) as f64)
        }
    }

    pub(super) fn length_field(
        &mut self,
        ui: &mut Ui,
        path: &str,
        kind: ConfigLengthKind,
        label: &str,
    ) {
        let bounds = kind.bounds();
        let source = get_path(&self.model, path).unwrap_or(&Value::Null);
        let (mut unit, initial_text, _parsed) = parse_length_value(source);
        let mut text = self.numeric_text.get(path).cloned().unwrap_or(initial_text);
        let reference_extent = self.length_reference_extent(path);
        let changed = field_row_path(ui, Some(path), label, |ui| {
            ui.horizontal(|ui| {
                let mut changed;
                if text.trim().parse::<f64>().is_ok() {
                    let (min, max) = length_slider_bounds(bounds, unit);
                    changed = numeric_editor(ui, &mut text, NumericSpec::new(min, max, 1.0, ""));
                } else {
                    let response =
                        ui.add(egui::TextEdit::singleline(&mut text).desired_width(120.0));
                    if !is_intermediate_numeric(&text) {
                        paint_invalid_border(
                            ui,
                            response.rect,
                            text.trim().parse::<f64>().is_err(),
                        );
                    }
                    changed = response.changed();
                }
                let next = match unit {
                    LengthUnit::Pixels => LengthUnit::Percent,
                    LengthUnit::Percent => LengthUnit::Pixels,
                };
                if ui
                    .small_button(unit.label())
                    .on_hover_text(format!("Switch to {}", next.label()))
                    .clicked()
                {
                    if let Ok(number) = text.trim().parse::<f64>() {
                        let (next_unit, converted) =
                            toggle_length_value(unit, number, reference_extent, bounds);
                        unit = next_unit;
                        text = format_f64_editor_value(converted);
                    } else {
                        unit = next;
                    }
                    changed = true;
                }
                changed
            })
            .inner
        });
        if changed {
            self.numeric_text.insert(path.to_string(), text.clone());
            set_json_path(&mut self.model, path, format_length_value(unit, &text));
        }
        self.show_theme_override(ui, path);
        self.show_field_error(ui, path);
    }

    pub(super) fn color_field(&mut self, ui: &mut Ui, path: &str, label: &str) {
        let model_value = get_path(&self.model, path)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let draft = self
            .color_drafts
            .entry(path.to_string())
            .or_insert_with(|| (model_value.clone(), std::time::Instant::now()));
        if draft.0 != model_value && !ui.input(|input| input.pointer.any_down()) {
            draft.0 = model_value.clone();
        }
        let mut value = draft.0.clone();
        let changed = field_row_path(ui, Some(path), label, |ui| {
            // Fixed compact text width: the swatch shares the row, and an
            // adaptive width lets the row overflow narrow columns and paint
            // over the neighbouring column when zoomed.
            let text_width = 132.0_f32.min(ui.available_width()).max(64.0);
            let text_changed = ui
                .add(egui::TextEdit::singleline(&mut value).desired_width(text_width))
                .changed();
            let mut changed = text_changed;
            // Interactive swatch: picking a colour writes it back as hex,
            // typing hex updates the swatch on the next frame.
            let mut swatch = style_color(&value);
            if egui::color_picker::color_edit_button_srgba(ui, &mut swatch, Alpha::OnlyBlend)
                .on_hover_text("Pick a colour")
                .changed()
            {
                value = color_to_hex(swatch);
                changed = true;
            }
            changed
        });
        let now = std::time::Instant::now();
        let pointer_down = ui.input(|input| input.pointer.any_down());
        let draft = self.color_drafts.get_mut(path).expect("colour draft");
        if changed {
            draft.0 = value;
        }
        if changed && !pointer_down {
            draft.1 = now;
        }
        if draft.0 != model_value && should_commit_color_draft(pointer_down, draft.1, now) {
            set_json_path(&mut self.model, path, Value::String(draft.0.clone()));
            draft.1 = now;
        }
        self.show_theme_override(ui, path);
        self.show_field_error(ui, path);
    }
}

fn should_commit_color_draft(
    pointer_down: bool,
    last_commit: std::time::Instant,
    now: std::time::Instant,
) -> bool {
    !pointer_down
        || now.saturating_duration_since(last_commit) >= std::time::Duration::from_millis(50)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n;
    use crate::model::COLOR_FIELDS;

    #[test]
    fn slider_values_snap_to_clean_steps() {
        let spec = NumericSpec::new(0.01, 1.0, 0.01, "");
        assert_eq!(snap_to_step(0.099_999_9, spec).editor_text(), "0.1");
        assert_eq!(snap_to_step(0.30000000000000004, spec).editor_text(), "0.3");
        assert_eq!(snap_to_step(5.0, spec).editor_text(), "1");
        let coarse = NumericSpec::new(1.0, 10.0, 0.05, "");
        assert_eq!(snap_to_step(2.199_999_8, coarse).editor_text(), "2.2");
        let whole = NumericSpec::new(0u64, 500, 1.0, "");
        assert_eq!(snap_to_step(100u64, whole), 100);
    }

    #[test]
    fn colour_draft_waits_during_drag_but_commits_on_release() {
        let at = std::time::Instant::now();
        assert!(!should_commit_color_draft(
            true,
            at,
            at + std::time::Duration::from_millis(20)
        ));
        assert!(should_commit_color_draft(
            true,
            at,
            at + std::time::Duration::from_millis(50)
        ));
        assert!(should_commit_color_draft(false, at, at));
    }

    #[test]
    fn numeric_values_keep_typed_text_and_compact_integers() {
        // A trailing dot is a valid intermediate edit for f64 but never for
        // the integer editors; compact text drops the ".0".
        assert_eq!(<f64 as NumericValue>::parse("1."), Some(1.0));
        assert_eq!(<f64 as NumericValue>::parse("."), None);
        assert_eq!(<f64 as NumericValue>::parse("inf"), None);
        assert_eq!(1.0_f64.editor_text(), "1");
        assert_eq!(1.25_f64.editor_text(), "1.25");
        assert_eq!(<u64 as NumericValue>::parse("1."), None);
        assert_eq!(7_u64.editor_text(), "7");
        assert_eq!(<i64 as NumericValue>::parse("-1"), Some(-1));
        assert_eq!(<i64 as NumericValue>::to_json("-1"), json!(-1));
        assert_eq!(<f64 as NumericValue>::to_json("1."), json!(1.0));
        assert_eq!(<f64 as NumericValue>::to_json("."), json!("."));
    }

    #[test]
    fn field_rows_stay_aligned_across_window_widths() {
        // Zoom/resize drift: label right edges must line up per column at
        // every width, so inputs start at the same x no matter the scale.
        let left = COLOR_FIELDS.len().div_ceil(2);
        let wanted: Vec<String> = COLOR_FIELDS
            .iter()
            .map(|(path, label)| i18n::label_for_path(path, label).to_string())
            .collect();
        for width in [560.0_f32, 900.0, 1440.0, 2200.0] {
            let ctx = egui::Context::default();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(width, 900.0),
                )),
                ..Default::default()
            };
            let output = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.columns(2, |cols| {
                        for (index, (path, label)) in COLOR_FIELDS.iter().copied().enumerate() {
                            let column = usize::from(index >= left);
                            field_row_path(&mut cols[column], Some(path), label, |ui| {
                                ui.label("x");
                                true
                            });
                        }
                    });
                });
            });
            let mut edges: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
            for shape in &output.shapes {
                if let egui::epaint::Shape::Text(text) = &shape.shape
                    && let Some(index) = wanted
                        .iter()
                        .position(|want| want.as_str() == text.galley.text())
                {
                    let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                    edges[usize::from(index >= left)].push(rect.right());
                }
            }
            for (column, group) in edges.iter().enumerate() {
                let spread = group.iter().cloned().fold(f32::NEG_INFINITY, f32::max)
                    - group.iter().cloned().fold(f32::INFINITY, f32::min);
                assert!(
                    spread <= 1.5,
                    "width {width}: column {column} right edges differ by {spread:.1}px"
                );
            }
        }
    }

    #[test]
    fn field_row_labels_share_a_right_edge_per_column() {
        // Regression test for the Colors card: labels used to be centered in
        // their fixed-width box (`Ui::add_sized` centers its content), leaving
        // both edges ragged. They must be right-aligned so every input starts
        // at the same x. Runs headless on the embedded font; no display needed.
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1440.0, 900.0),
            )),
            ..Default::default()
        };
        // Same two-column split as `style_fields`.
        let left = COLOR_FIELDS.len().div_ceil(2);
        let output = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.columns(2, |cols| {
                    for (index, (path, label)) in COLOR_FIELDS.iter().copied().enumerate() {
                        let column = usize::from(index >= left);
                        field_row_path(&mut cols[column], Some(path), label, |ui| {
                            ui.label("x");
                            true
                        });
                    }
                });
            });
        });
        let wanted: Vec<String> = COLOR_FIELDS
            .iter()
            .map(|(path, label)| i18n::label_for_path(path, label).to_string())
            .collect();
        let mut edges: [Vec<(f32, f32)>; 2] = [Vec::new(), Vec::new()];
        for shape in &output.shapes {
            if let egui::epaint::Shape::Text(text) = &shape.shape
                && let Some(index) = wanted
                    .iter()
                    .position(|want| want.as_str() == text.galley.text())
            {
                let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                edges[usize::from(index >= left)].push((rect.left(), rect.right()));
            }
        }
        let spread = |xs: &[f32]| {
            xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max)
                - xs.iter().cloned().fold(f32::INFINITY, f32::min)
        };
        for (column, group) in edges.iter().enumerate() {
            let expected = if column == 0 {
                left
            } else {
                COLOR_FIELDS.len() - left
            };
            assert_eq!(
                group.len(),
                expected,
                "column {column} should render {expected} labels"
            );
            let rights: Vec<f32> = group.iter().map(|&(_, right)| right).collect();
            let lefts: Vec<f32> = group.iter().map(|&(left, _)| left).collect();
            assert!(
                spread(&rights) <= 1.5,
                "column {column} label right edges differ by {:.1}px: {rights:?}",
                spread(&rights)
            );
            assert!(
                spread(&lefts) > 20.0,
                "column {column} labels look left-aligned or degenerate: {lefts:?}"
            );
        }
    }
}
