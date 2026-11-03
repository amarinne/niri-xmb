//! Generic field editors, form rows and their layout helpers for the studio.

use crate::i18n;
use crate::model::{
    LengthUnit, format_f64_editor_value, format_length_value, get_path, is_intermediate_numeric,
    length_slider_bounds, numeric_value_text, parse_length_value, parse_number_value,
    parse_signed_value, parse_unsigned_value, set_json_path, template_model, toggle_length_value,
};
use crate::{
    ACCENT, BORDER, ERROR, FIELD_BG, StudioApp, TEXT, TEXT_DIM, TEXT_MUTED, WARN, card_frame,
    color_to_hex, style_color,
};
use eframe::egui;
use egui::color_picker::Alpha;
use egui::{
    Align2, Color32, ComboBox, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use niri_xmb::config::{ConfigLength, ConfigLengthBounds, ConfigLengthKind};
use niri_xmb::preview::snapshot_from_json;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

#[cfg(test)]
#[path = "widgets_audit_tests.rs"]
mod audit_tests;

/// Stable ids for the collapsible sections. Keys are persisted in
/// `$XDG_STATE_HOME/niri-xmb/config-studio.json`, so they must not change
/// when a card is renamed or moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SectionId {
    ControllerStage,
    ControllerPanel,
    ControllerPointer,
    ControllerScroll,
    ControllerStick,
    PopupPanel,
    PopupPlacements,
    PopupBehavior,
    PopupPeek,
    PopupAnimation,
    PopupTheme,
    PopupStylePanel,
    PopupItems,
    PopupText,
    PopupLayout,
    PopupUrgent,
    PopupBars,
    PopupLivePreview,
}

impl SectionId {
    #[cfg(test)]
    pub(super) const ALL: &[Self] = &[
        Self::ControllerStage,
        Self::ControllerPanel,
        Self::ControllerPointer,
        Self::ControllerScroll,
        Self::ControllerStick,
        Self::PopupPanel,
        Self::PopupPlacements,
        Self::PopupBehavior,
        Self::PopupPeek,
        Self::PopupAnimation,
        Self::PopupTheme,
        Self::PopupStylePanel,
        Self::PopupItems,
        Self::PopupText,
        Self::PopupLayout,
        Self::PopupUrgent,
        Self::PopupBars,
        Self::PopupLivePreview,
    ];

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::ControllerStage => "ui.section.controller.stage",
            Self::ControllerPanel => "ui.section.controller.panel",
            Self::ControllerPointer => "ui.section.controller.pointer",
            Self::ControllerScroll => "ui.section.controller.scroll",
            Self::ControllerStick => "ui.section.controller.stick-response",
            Self::PopupPanel => "ui.section.popup.panel",
            Self::PopupPlacements => "ui.section.popup.placements",
            Self::PopupBehavior => "ui.section.popup.behavior",
            Self::PopupPeek => "ui.section.popup.peek",
            Self::PopupAnimation => "ui.section.popup.animation",
            Self::PopupTheme => "ui.section.popup.theme",
            Self::PopupStylePanel => "ui.section.popup.style-panel",
            Self::PopupItems => "ui.section.popup.items",
            Self::PopupText => "ui.section.popup.text",
            Self::PopupLayout => "ui.section.popup.layout",
            Self::PopupUrgent => "ui.section.popup.urgent",
            Self::PopupBars => "ui.section.popup.bars",
            Self::PopupLivePreview => "ui.section.popup.live-preview",
        }
    }
}

/// One shared minimum column width for responsive forms. A column has to
/// hold a right-aligned label plus a numeric slider or colour row.
pub(super) const MIN_COLUMN_WIDTH: f32 = 250.0;

/// Temporary store for the collapsed section ids, filled from prefs at the
/// start of each frame and read back to persist a toggle at the end.
pub(crate) fn collapse_state_id() -> egui::Id {
    egui::Id::new("niri-xmb-studio-collapsed-sections")
}

fn collapsed_map(ui: &Ui) -> BTreeMap<String, bool> {
    ui.ctx()
        .data(|data| data.get_temp::<BTreeMap<String, bool>>(collapse_state_id()))
        .unwrap_or_default()
}

fn is_collapsed(ui: &Ui, id: &str) -> bool {
    collapsed_map(ui).get(id).copied().unwrap_or(false)
}

fn set_collapsed(ui: &Ui, id: &str, collapsed: bool) {
    let mut sections = collapsed_map(ui);
    sections.insert(id.to_string(), collapsed);
    ui.ctx()
        .data_mut(|data| data.insert_temp(collapse_state_id(), sections));
}

/// Collapse a section the first time it is shown; a stored user choice wins.
pub(super) fn collapse_unless_set(ui: &Ui, id: &str) {
    let mut sections = collapsed_map(ui);
    if sections.contains_key(id) {
        return;
    }
    sections.insert(id.to_string(), true);
    ui.ctx()
        .data_mut(|data| data.insert_temp(collapse_state_id(), sections));
}

/// Number of equal columns that fit at the shared minimum field width.
/// Callers cap it at the number of groups they actually have.
pub(super) fn column_count(ui: &Ui, max_columns: usize) -> usize {
    column_count_at(ui, max_columns, MIN_COLUMN_WIDTH)
}

/// Same rule with a caller-supplied minimum, for groups whose rows need more
/// room than the shared default (for example a graph beside its controls).
fn column_count_at(ui: &Ui, max_columns: usize, min_width: f32) -> usize {
    let spacing = ui.spacing().item_spacing.x;
    let usable = ui.available_width() + spacing;
    ((usable / (min_width + spacing)).floor() as usize).clamp(1, max_columns.max(1))
}

/// Lay groups out in as many columns as fit, wrapping groups round-robin so
/// an odd last group shares a column instead of leaving a dead area.
pub(super) fn responsive_group_columns<A, F>(
    app: &mut A,
    ui: &mut Ui,
    groups: usize,
    max_columns: usize,
    add: F,
) where
    F: FnMut(&mut A, &mut Ui, usize),
{
    responsive_group_columns_min(app, ui, groups, max_columns, MIN_COLUMN_WIDTH, add);
}

/// Same layout with a caller-supplied minimum column width.
pub(super) fn responsive_group_columns_min<A, F>(
    app: &mut A,
    ui: &mut Ui,
    groups: usize,
    max_columns: usize,
    min_width: f32,
    mut add: F,
) where
    F: FnMut(&mut A, &mut Ui, usize),
{
    let columns = column_count_at(ui, max_columns, min_width).min(groups.max(1));
    if columns <= 1 {
        for group in 0..groups {
            if group > 0 {
                ui.add_space(8.0);
            }
            add(app, ui, group);
        }
        return;
    }
    ui.columns(columns, |cols| {
        for group in 0..groups {
            let column = group % columns;
            if group >= columns {
                cols[column].add_space(8.0);
            }
            add(app, &mut cols[column], group);
        }
    });
}

/// Same column rule for a fixed list of rows (colors, numeric groups).
pub(super) fn responsive_table<A, T, F>(
    app: &mut A,
    ui: &mut Ui,
    max_columns: usize,
    items: &[T],
    mut add: F,
) where
    F: FnMut(&mut A, &mut Ui, &T),
{
    let columns = column_count(ui, max_columns).min(items.len().max(1));
    if columns <= 1 {
        for item in items {
            add(app, ui, item);
        }
        return;
    }
    ui.columns(columns, |cols| {
        for (index, item) in items.iter().enumerate() {
            let column = index % columns;
            if index >= columns {
                cols[column].add_space(8.0);
            }
            add(app, &mut cols[column], item);
        }
    });
}

/// Painted disclosure row shared by every card: title on the left, a chevron
/// that points right when collapsed and down when expanded. The whole row is
/// a focusable button, so Space and Enter toggle it like a pointer click.
fn collapsible_header(ui: &mut Ui, id: &str, title: &str) -> bool {
    let open = !is_collapsed(ui, id);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(
            rect,
            4.0,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 10),
        );
    }
    if response.has_focus() {
        painter.rect_stroke(rect, 4.0, Stroke::new(1.0_f32, ACCENT), StrokeKind::Inside);
    }
    let color = if response.hovered() { TEXT } else { TEXT_MUTED };
    let center = Vec2::new(rect.min.x + 8.0, rect.center().y);
    let points = if open {
        vec![
            egui::pos2(center.x - 3.5, center.y - 2.0),
            egui::pos2(center.x, center.y + 1.8),
            egui::pos2(center.x + 3.5, center.y - 2.0),
        ]
    } else {
        vec![
            egui::pos2(center.x - 2.0, center.y - 3.5),
            egui::pos2(center.x + 1.8, center.y),
            egui::pos2(center.x - 2.0, center.y + 3.5),
        ]
    };
    painter.add(egui::Shape::line(points, Stroke::new(1.6_f32, color)));
    painter.text(
        egui::pos2(rect.min.x + 18.0, center.y),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(12.5),
        TEXT,
    );
    let mut response = response;
    if let Some(hover) = i18n::hover_for(None, title) {
        response = response.on_hover_text(hover);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    let toggled = response.clicked();
    if toggled {
        set_collapsed(ui, id, open);
    }
    if toggled { !open } else { open }
}

/// Draw a collapsible header inside an existing frame. Collapsed cards keep
/// only their title row and render no body.
pub(super) fn collapsible_frame<R: Default>(
    ui: &mut Ui,
    frame: egui::Frame,
    id: &str,
    title: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = ui.available_width();
    let margin = frame.inner_margin.sum().x;
    let response = frame.show(ui, |ui| {
        ui.set_width((width - margin).max(0.0));
        if collapsible_header(ui, id, title) {
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(6.0);
            add(ui)
        } else {
            R::default()
        }
    });
    response.inner
}

/// A card in the shared [`card_frame`] with a stable collapsible section id.
pub(super) fn section_card_keyed<R: Default>(
    ui: &mut Ui,
    id: &str,
    title: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let result = collapsible_frame(ui, card_frame(), id, title, add);
    ui.add_space(8.0);
    result
}

/// Cards without an explicit stable id; the title seeds one. Used by the
/// Keyboard page, whose section ids are owned by its own slice.
pub(super) fn section_card<R: Default>(
    ui: &mut Ui,
    title: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    section_card_keyed(ui, &format!("section:{title}"), title, add)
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
    let spacing = ui.spacing().item_spacing.x;
    let remaining = (ui.available_width() - label_width - spacing).max(64.0);
    ui.horizontal(|ui| {
        let label_response = right_label(ui, label_width, label);
        if let Some(hover) = i18n::hover_for(path, label) {
            label_response.on_hover_text(hover);
        }
        // Cap the editor to the space left after the label. Without this a
        // slider inside the row sizes itself from the whole column and paints
        // over the neighbouring column.
        ui.scope(|ui| {
            ui.set_max_width(remaining);
            add(ui)
        })
        .inner
    })
    .inner
}

/// Numeric types the numeric editors drive. Each keeps the text the user
/// typed visible until it parses, and only then writes a JSON number back.
pub(super) trait NumericValue: egui::emath::Numeric {
    fn parse(text: &str) -> Option<Self>;

    /// Canonical text for a value the slider or drag box produced.
    fn editor_text(self) -> String;

    /// Model value for the current text; unparsable text is kept as a
    /// string so the field error stays visible while editing.
    fn to_json(text: &str) -> Value;
}

impl NumericValue for f64 {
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

/// Display unit for one numeric row. Bounds, steps and typed text are in
/// these display units; `Percent` converts a stored 0..1 fraction to 0..100.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Unit {
    Px,
    /// Stored as a 0..1 fraction, displayed and typed as 0..100.
    Percent,
    /// Stored and displayed as 0..100, for length percentages.
    PercentValue,
    Ms,
    Deg,
    X,
    PxPerSecond,
    StepsPerSecond,
    /// A stored byte with no documented physical unit; shows `/255`.
    Raw,
}

impl Unit {
    pub(super) const fn suffix(self) -> &'static str {
        match self {
            Self::Px => "px",
            Self::Percent | Self::PercentValue => "%",
            Self::Ms => "ms",
            Self::Deg => "deg",
            Self::X => "x",
            Self::PxPerSecond => "px/s",
            Self::StepsPerSecond => "steps/s",
            Self::Raw => "/255",
        }
    }

    const fn scale(self) -> f64 {
        match self {
            Self::Percent => 100.0,
            _ => 1.0,
        }
    }
}

/// Bounds, step and unit for one numeric row, so the editor, slider and
/// field wrappers do not repeat four arguments each. All numbers are in
/// display units, as shown in the value box and its unit label.
///
/// `min..=max` is the daemon's validated range and is what the value box
/// accepts. `typical` is the narrower, explicit soft range the slider spans,
/// chosen so the daemon default sits near the middle of the bar; a value
/// outside it parks the knob at that end without changing the value. Every
/// spec names its typical range at the call site, so a new slider cannot
/// silently fall back to the full daemon range.
#[derive(Clone, Copy)]
pub(super) struct NumericSpec<T> {
    min: T,
    max: T,
    typical_min: f64,
    typical_max: f64,
    step: f64,
    unit: Unit,
}

impl<T: NumericValue> NumericSpec<T> {
    pub(super) const fn new(
        min: T,
        max: T,
        typical: RangeInclusive<f64>,
        step: f64,
        unit: Unit,
    ) -> Self {
        Self {
            min,
            max,
            typical_min: *typical.start(),
            typical_max: *typical.end(),
            step,
            unit,
        }
    }

    /// Slider span, clipped to the daemon range so dragging can never produce
    /// a value the validator rejects. Specs whose daemon range shrinks at
    /// runtime (trigger deadzone) still get a usable bar.
    pub(super) fn typical(&self) -> RangeInclusive<f64> {
        let daemon = self.display_range();
        let low = clamp(self.typical_min, *daemon.start(), *daemon.end());
        let high = clamp(self.typical_max, *daemon.start(), *daemon.end());
        if low <= high { low..=high } else { daemon }
    }

    /// The daemon's validated range in display units.
    pub(super) fn display_range(&self) -> RangeInclusive<f64> {
        self.min.to_f64()..=self.max.to_f64()
    }

    /// Slider position for a display value: inside the typical range it is
    /// the value itself, outside it the knob parks at the nearer end.
    fn slider_position(&self, display_value: f64) -> f64 {
        let typical = self.typical();
        clamp(display_value, *typical.start(), *typical.end())
    }

    /// Text shown in the value box: stored units converted to display units.
    fn display(&self, stored: T) -> String {
        let scaled = self.to_display(stored);
        if self.unit.scale() == 1.0 {
            return stored.editor_text();
        }
        T::from_f64((scaled * 1_000_000.0).round() / 1_000_000.0).editor_text()
    }

    /// Stored value in display units, for the slider.
    fn to_display(self, stored: T) -> f64 {
        stored.to_f64() * self.unit.scale()
    }

    /// Stored value for a number typed in display units.
    fn to_stored(self, display: f64) -> T {
        T::from_f64(display / self.unit.scale())
    }

    /// Parse text typed in display units back to the stored value.
    fn parse_display(&self, text: &str) -> Option<T> {
        T::parse(text).map(|value| self.to_stored(value.to_f64()))
    }

    /// JSON value for the current text; unparsable text stays a string so
    /// the inline field error remains visible while editing.
    fn to_json(self, text: &str) -> Value {
        let scale = self.unit.scale();
        if scale == 1.0 {
            return T::to_json(text);
        }
        text.trim().parse::<f64>().map_or_else(
            |_| Value::String(text.to_string()),
            |value| json!(value / scale),
        )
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

/// Test helper: every slider's typical range must lie inside the daemon
/// range and contain the daemon default, near the middle of the bar.
#[cfg(test)]
pub(super) fn assert_slider_typical<T: NumericValue>(
    label: &str,
    spec: NumericSpec<T>,
    default_stored: f64,
) {
    assert_slider_typical_where(label, spec, default_stored, true);
}

/// Test helper for documented edge cases: the value is meaningful only near
/// one end of its range (a full-pull cap at 1.0, a trigger curve point), so
/// the default is only required to sit inside the typical range.
#[cfg(test)]
pub(super) fn assert_slider_typical_edge<T: NumericValue>(
    label: &str,
    spec: NumericSpec<T>,
    default_stored: f64,
) {
    assert_slider_typical_where(label, spec, default_stored, false);
}

#[cfg(test)]
fn assert_slider_typical_where<T: NumericValue>(
    label: &str,
    spec: NumericSpec<T>,
    default_stored: f64,
    centred: bool,
) {
    let daemon = spec.display_range();
    let typical = spec.typical();
    assert!(
        typical.start() >= daemon.start() && typical.end() <= daemon.end(),
        "{label}: typical {typical:?} is outside the daemon range {daemon:?}"
    );
    assert!(
        typical.start() < typical.end(),
        "{label}: typical range is empty"
    );
    let display = spec.to_display(T::from_f64(default_stored));
    assert!(
        typical.contains(&display),
        "{label}: default {display} is outside the typical range {typical:?}"
    );
    if centred {
        let fraction = (display - typical.start()) / (typical.end() - typical.start());
        assert!(
            (0.25..=0.75).contains(&fraction),
            "{label}: default {display} sits at {:.0}% of {typical:?}",
            fraction * 100.0
        );
    }
}

/// A compact slider paired with an editable value box. The slider spans the
/// typical range for normal use; the box accepts every value in the daemon's
/// validated range, so a tuned value outside the bar can still be typed.
pub(super) fn numeric_editor<T: NumericValue>(
    ui: &mut Ui,
    text: &mut String,
    spec: NumericSpec<T>,
) -> bool {
    numeric_editor_with_suffix(ui, text, spec, |ui| static_unit_label(ui, spec.unit))
}

/// Numeric editor whose trailing unit can be an interactive control, used by
/// length rows where the unit itself switches between px and percent.
fn numeric_editor_with_suffix<T: NumericValue>(
    ui: &mut Ui,
    text: &mut String,
    spec: NumericSpec<T>,
    suffix: impl FnOnce(&mut Ui),
) -> bool {
    let before = text.clone();
    let parsed = spec.parse_display(text);
    ui.horizontal(|ui| {
        let (width, value_width) = numeric_widths(ui, spec.unit);
        let daemon = spec.display_range();
        let mut slider_value = spec.slider_position(
            parsed
                .map_or(*daemon.start(), |value| spec.to_display(value))
                .clamp(*daemon.start(), *daemon.end()),
        );
        let typical = spec.typical();
        let slider = egui::Slider::new(&mut slider_value, typical)
            .step_by(spec.step)
            .show_value(false);
        // A slider sizes itself from `slider_width`, not from `add_sized`.
        ui.spacing_mut().slider_width = width;
        let slider_changed = ui
            .add_enabled_ui(parsed.is_some(), |ui| ui.add_sized([width, 20.0], slider))
            .inner
            .changed();
        if slider_changed {
            *text = snap_to_step(T::from_f64(slider_value), spec).editor_text();
        }
        let response = numeric_text_box(ui, text, value_width);
        paint_invalid_border(
            ui,
            response.rect,
            !is_intermediate_numeric(text) && parsed.is_none(),
        );
        suffix(ui);
    });
    *text != before
}

/// The one numeric text box: right-aligned so digits and decimal points line
/// up across every section. The width shrinks with the row.
fn numeric_text_box(ui: &mut Ui, text: &mut String, width: f32) -> egui::Response {
    ui.add_sized(
        [width, 20.0],
        egui::TextEdit::singleline(text).horizontal_align(egui::Align::RIGHT),
    )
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

/// Slider plus drag value for a value that is always valid, used by the
/// trigger curve and axis threshold editors. The slider spans the typical
/// range; the drag value accepts the full daemon range.
pub(super) fn numeric_slider<T: NumericValue>(
    ui: &mut Ui,
    value: &mut T,
    spec: NumericSpec<T>,
) -> bool {
    let before = *value;
    let mut shown = value.to_f64() * spec.unit.scale();
    let daemon = spec.display_range();
    ui.horizontal(|ui| {
        let (width, value_width) = numeric_widths(ui, spec.unit);
        let mut slider_value = spec.slider_position(shown);
        let typical = spec.typical();
        ui.spacing_mut().slider_width = width;
        let slider_changed = ui
            .add_sized(
                [width, 20.0],
                egui::Slider::new(&mut slider_value, typical)
                    .clamping(egui::SliderClamping::Edits)
                    .step_by(spec.step)
                    .show_value(false),
            )
            .changed();
        if slider_changed {
            shown = slider_value;
        }
        // Right-to-left layout makes the drag value right-align its digits,
        // matching the text box in `numeric_editor`.
        ui.allocate_ui_with_layout(
            Vec2::new(value_width, 20.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.add_sized(
                    [value_width, 20.0],
                    egui::DragValue::new(&mut shown)
                        .speed(spec.step)
                        .range(daemon.clone()),
                );
            },
        );
        static_unit_label(ui, spec.unit);
    });
    if shown != before.to_f64() * spec.unit.scale() {
        *value = spec.to_stored(snap_to_step(T::from_f64(shown), spec).to_f64());
    }
    *value != before
}

pub(super) fn static_unit_label(ui: &mut Ui, unit: Unit) {
    ui.label(RichText::new(unit.suffix()).color(TEXT_MUTED));
}

const MAX_SLIDER_WIDTH: f32 = 160.0;

/// Width of the slider and the value box for one numeric row. Both shrink
/// together in a narrow column, so a row never paints over its neighbor.
pub(super) fn numeric_widths(ui: &Ui, unit: Unit) -> (f32, f32) {
    let spacing = ui.spacing().item_spacing.x;
    let glyphs = unit.suffix().chars().count() as f32;
    // Room for the unit text or the compact unit button after the value box.
    let unit_reserve = glyphs * 7.0 + 20.0;
    let available = ui.available_width();
    let value = (available * 0.25).clamp(44.0, 64.0);
    let slider = (available - value - unit_reserve - spacing * 2.0).clamp(24.0, MAX_SLIDER_WIDTH);
    (slider, value)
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

/// The daemon default for a length field, read from the same template the
/// editor seeds omitted keys from. New array items (placements) are not in
/// that template, so they fall back to the item default the studio seeds.
fn default_length(path: &str) -> Option<ConfigLength> {
    if path.starts_with("popup.placements") {
        return Some(niri_xmb::config::PopupPlacement::default().margin);
    }
    serde_json::from_value(get_path(template_model(), path)?.clone()).ok()
}

/// Slider span for a length row: zero to twice the daemon default, in the
/// unit currently shown, so the default sits mid-bar. Switching units
/// converts the default through the live output size; without one the
/// default cannot be expressed in the other unit, so the bar keeps the
/// daemon's full range instead of guessing.
fn length_typical(
    default: ConfigLength,
    unit: LengthUnit,
    extent: Option<f64>,
    bounds: ConfigLengthBounds,
) -> RangeInclusive<f64> {
    let (low, high, default_value) = match unit {
        LengthUnit::Pixels => (
            f64::from(bounds.min_pixels),
            f64::from(bounds.max_pixels),
            match default {
                ConfigLength::Pixels(value) => Some(f64::from(value)),
                ConfigLength::Percent(value) => {
                    extent.map(|extent| extent * f64::from(value) / 100.0)
                }
            },
        ),
        LengthUnit::Percent => (
            f64::from(bounds.min_percent),
            f64::from(bounds.max_percent),
            match default {
                ConfigLength::Percent(value) => Some(f64::from(value)),
                ConfigLength::Pixels(value) => extent
                    .filter(|extent| *extent > 0.0)
                    .map(|extent| f64::from(value) / extent * 100.0),
            },
        ),
    };
    let Some(default_value) = default_value.filter(|value| value.is_finite()) else {
        return low..=high;
    };
    let start = 0.0_f64.clamp(low, high);
    let end = (default_value * 2.0).clamp(low, high);
    if start < end { start..=end } else { low..=high }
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
        self.show_field_error(ui, path);
    }

    pub(super) fn bool_field(&mut self, ui: &mut Ui, path: &str, label: &str) {
        let mut value = get_path(&self.model, path)
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let xhb_enabled = get_path(&self.model, "gamepad.navi.xhb.enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let overlay = get_path(&self.model, "gamepad.navi.xhb.overlay")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        // The overlay depends on shoulder sets, and the between-holds view
        // depends on the overlay. Keeping the rule here means every caller
        // gets the same disabled state and explanation.
        let (enabled, disabled_hint) = match path {
            "gamepad.navi.xhb.overlay" => (
                xhb_enabled,
                i18n::label_for_key(
                    "ui.xhb.overlay_disabled_hint",
                    "Turn on Enable shoulder sets first.",
                ),
            ),
            "gamepad.navi.xhb.overlay_always" => (
                xhb_enabled && overlay,
                if xhb_enabled {
                    i18n::label_for_key(
                        "ui.xhb.overlay_always_disabled_hint",
                        "Turn on Show learning overlay first.",
                    )
                } else {
                    i18n::label_for_key(
                        "ui.xhb.overlay_disabled_hint",
                        "Turn on Enable shoulder sets first.",
                    )
                },
            ),
            _ => (true, ""),
        };
        let changed = field_row_path(ui, Some(path), label, |ui| {
            let response = ui.add_enabled(enabled, egui::Checkbox::new(&mut value, ""));
            let response = if enabled {
                response
            } else {
                response.on_disabled_hover_text(disabled_hint)
            };
            response.changed()
        });
        if changed {
            set_json_path(&mut self.model, path, Value::Bool(value));
        }
        if path == "gamepad.navi.xhb.overlay_always" {
            ui.label(
                RichText::new(i18n::label_for_key(
                    "ui.xhb.overlay_always_note",
                    "Desktop mode only. Hidden while the popup is open.",
                ))
                .size(9.0)
                .color(TEXT_DIM),
            );
        }
    }

    pub(super) fn numeric_field<T: NumericValue>(
        &mut self,
        ui: &mut Ui,
        path: &str,
        label: &str,
        spec: NumericSpec<T>,
    ) {
        let raw = get_path(&self.model, path).map_or_else(|| "0".to_string(), numeric_value_text);
        let initial = T::parse(&raw).map_or(raw, |value| spec.display(value));
        let mut text = self.numeric_text.get(path).cloned().unwrap_or(initial);
        let changed = field_row_path(ui, Some(path), label, |ui| {
            numeric_editor(ui, &mut text, spec)
        });
        if changed {
            self.numeric_text.insert(path.to_string(), text.clone());
            set_json_path(&mut self.model, path, spec.to_json(&text));
        }
        self.show_field_error(ui, path);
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
            let (min, max) = length_slider_bounds(bounds, unit);
            let typical = default_length(path).map_or(min..=max, |default| {
                length_typical(default, unit, reference_extent, bounds)
            });
            let spec = NumericSpec::new(
                min,
                max,
                typical,
                1.0,
                match unit {
                    LengthUnit::Pixels => Unit::Px,
                    LengthUnit::Percent => Unit::PercentValue,
                },
            );
            let mut switched = false;
            let changed = numeric_editor_with_suffix(ui, &mut text, spec, |ui| {
                let next = match unit {
                    LengthUnit::Pixels => LengthUnit::Percent,
                    LengthUnit::Percent => LengthUnit::Pixels,
                };
                switched = ui
                    .small_button(spec.unit.suffix())
                    .on_hover_text(format!("Switch to {}", next.label()))
                    .clicked();
            });
            if switched {
                let next = match unit {
                    LengthUnit::Pixels => LengthUnit::Percent,
                    LengthUnit::Percent => LengthUnit::Pixels,
                };
                if let Ok(number) = text.trim().parse::<f64>() {
                    let (next_unit, converted) =
                        toggle_length_value(unit, number, reference_extent, bounds);
                    unit = next_unit;
                    text = format_f64_editor_value(converted);
                } else {
                    unit = next;
                }
            }
            changed || switched
        });
        if changed {
            self.numeric_text.insert(path.to_string(), text.clone());
            set_json_path(&mut self.model, path, format_length_value(unit, &text));
        }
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
            // The row scope already excludes the label, so reserve only the
            // swatch and the spacing around it. A narrow column shrinks the
            // field instead of painting over the neighbouring column.
            let text_width = (ui.available_width() - 56.0).clamp(64.0, 128.0);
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

/// Drag-and-drop payloads for the Buttons page. Dragging a button carries
/// its code; dragging an assignable action carries the action id.
#[derive(Clone, Debug)]
pub(super) struct DragButton(pub String);

#[derive(Clone, Debug)]
pub(super) struct DragAction(pub String);

/// One callout beside the controller drawing: a compact face chip sits on
/// the edge nearest the controller, then a visible gap, then a shorter
/// function box on the far edge. The two boxes read as one control without
/// stretching the function across the whole column. The row is painted
/// because the three columns must align at every width.
pub(super) struct Callout<'a> {
    pub code: &'a str,
    pub face: &'a str,
    pub main: &'a str,
    pub detail: &'a str,
    pub badge: Option<&'a str>,
    pub changed: bool,
    pub dimmed: bool,
    pub accent: bool,
    pub selected: bool,
    /// Right column rows mirror the left: face on the left (nearest the
    /// drawing), function on the right.
    pub mirrored: bool,
    pub tooltip: &'a str,
}

pub(super) fn callout_row(ui: &mut Ui, callout: &Callout<'_>) -> egui::Response {
    const HEIGHT: f32 = 24.0;
    const CHIP_GAP: f32 = 6.0;
    const CHIP_PAD: f32 = 7.0;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), HEIGHT),
        Sense::click_and_drag(),
    );
    if !callout.code.is_empty() {
        response.dnd_set_drag_payload(DragButton(callout.code.to_string()));
    }
    let drop_hover = egui::DragAndDrop::payload::<DragAction>(ui.ctx()).is_some()
        && ui
            .ctx()
            .pointer_interact_pos()
            .is_some_and(|pos| rect.contains(pos));
    let selected = callout.selected;
    let hovered = response.hovered();
    let fill = if selected || drop_hover {
        Color32::from_rgba_unmultiplied(116, 162, 255, 34)
    } else if hovered {
        Color32::from_rgba_unmultiplied(116, 162, 255, 18)
    } else {
        Color32::from_rgb(30, 35, 44)
    };
    let face_fill = if selected || drop_hover || hovered {
        fill
    } else {
        Color32::from_rgb(37, 43, 54)
    };
    let stroke = if selected || drop_hover {
        Stroke::new(1.2_f32, ACCENT)
    } else if hovered {
        Stroke::new(1.0_f32, Color32::from_rgb(96, 108, 128))
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    let text_color = if callout.dimmed {
        TEXT_DIM
    } else if callout.accent {
        ACCENT
    } else {
        TEXT
    };
    // The face is a key-cap sized chip; full text colour keeps it strong
    // without bolding a font the studio does not carry.
    let face_color = if callout.dimmed { TEXT_DIM } else { TEXT };
    let painter = ui.painter_at(rect);
    let face_galley = painter.layout_no_wrap(
        callout.face.to_string(),
        FontId::proportional(10.5),
        face_color,
    );
    let face_width = face_galley.size().x + 12.0;
    let chip_height = HEIGHT - 4.0;
    let chip_y = rect.top() + 2.0;
    let face_rect = if callout.mirrored {
        Rect::from_min_size(
            Pos2::new(rect.left(), chip_y),
            Vec2::new(face_width, chip_height),
        )
    } else {
        Rect::from_min_size(
            Pos2::new(rect.right() - face_width, chip_y),
            Vec2::new(face_width, chip_height),
        )
    };
    let main_galley = painter.layout_no_wrap(
        callout.main.to_string(),
        FontId::proportional(11.5),
        text_color,
    );
    let badge_galley = callout
        .badge
        .map(|badge| painter.layout_no_wrap(badge.to_string(), FontId::proportional(9.0), WARN));
    let badge_width = badge_galley
        .as_ref()
        .map_or(0.0, |galley| galley.size().x + 10.0);
    let detail_galley = (!callout.detail.is_empty()).then(|| {
        painter.layout_no_wrap(
            callout.detail.to_string(),
            FontId::proportional(9.5),
            TEXT_DIM,
        )
    });
    // The function box is a short, fixed-cap chip pinned to the face chip.
    // Anchoring the pair keeps the row free of a long empty middle when the
    // text is short, and the cap keeps long Niri names from stretching it.
    const ACTION_MAX_WIDTH: f32 = 164.0;
    let detail_width = detail_galley.as_ref().map_or(0.0, |galley| galley.size().x);
    let far_edge = if callout.mirrored {
        rect.right() - (face_rect.right() + CHIP_GAP)
    } else {
        face_rect.left() - CHIP_GAP - rect.left()
    };
    let action_cap = ACTION_MAX_WIDTH.min(far_edge.max(18.0));
    let badge_extra = if callout.badge.is_some() {
        badge_width + 6.0
    } else {
        0.0
    };
    let content_width = |main_width: f32, with_detail: bool| {
        let mut width = main_width + CHIP_PAD * 2.0 + badge_extra;
        if with_detail {
            width += detail_width + 6.0;
        }
        width
    };
    let main_font = FontId::proportional(11.5);
    let mut show_detail = detail_galley.is_some();
    let mut main_galley = main_galley;
    let mut action_width = content_width(main_galley.size().x, show_detail);
    if action_width > action_cap {
        show_detail = false;
        action_width = content_width(main_galley.size().x, false);
    }
    if action_width > action_cap {
        let max_main = (action_cap - CHIP_PAD * 2.0 - badge_extra).max(12.0);
        main_galley = elided_galley(&painter, callout.main, main_font, text_color, max_main);
        action_width = content_width(main_galley.size().x, false);
    }
    let min_action_width = 30.0_f32.min(action_cap);
    let action_width = action_width
        .clamp(min_action_width, action_cap.max(min_action_width))
        .min(action_cap.max(1.0));
    let action_rect = if callout.mirrored {
        Rect::from_min_size(
            Pos2::new(face_rect.right() + CHIP_GAP, chip_y),
            Vec2::new(action_width, chip_height),
        )
    } else {
        Rect::from_min_size(
            Pos2::new(face_rect.left() - CHIP_GAP - action_width, chip_y),
            Vec2::new(action_width, chip_height),
        )
    };
    painter.rect(face_rect, 4.0, face_fill, stroke, StrokeKind::Inside);
    painter.galley(
        Pos2::new(
            face_rect.center().x - face_galley.size().x * 0.5,
            face_rect.center().y - face_galley.size().y * 0.5,
        ),
        face_galley,
        face_color,
    );
    painter.rect(action_rect, 4.0, fill, stroke, StrokeKind::Inside);
    let action_painter = painter.with_clip_rect(action_rect.intersect(painter.clip_rect()));
    let baseline_y = |galley: &egui::Galley| action_rect.center().y - galley.size().y * 0.5;
    if callout.mirrored {
        // Nearest the face: badge, then detail, then the function text at
        // the far end.
        let mut cursor = action_rect.left() + CHIP_PAD;
        if let Some(galley) = &badge_galley {
            let size = galley.size() + Vec2::new(10.0, 3.0);
            let badge_rect = Rect::from_min_size(
                Pos2::new(cursor, action_rect.center().y - size.y * 0.5),
                size,
            );
            action_painter.rect(
                badge_rect,
                7.0,
                Color32::from_rgba_unmultiplied(230, 170, 70, 24),
                Stroke::new(1.0_f32, WARN),
                StrokeKind::Inside,
            );
            action_painter.galley(
                Pos2::new(
                    badge_rect.center().x - galley.size().x * 0.5,
                    badge_rect.center().y - galley.size().y * 0.5,
                ),
                galley.clone(),
                WARN,
            );
            cursor += badge_width + 6.0;
        }
        if show_detail && let Some(galley) = &detail_galley {
            action_painter.galley(
                Pos2::new(cursor, baseline_y(galley)),
                galley.clone(),
                TEXT_DIM,
            );
        }
        action_painter.galley(
            Pos2::new(
                action_rect.right() - CHIP_PAD - main_galley.size().x,
                baseline_y(&main_galley),
            ),
            main_galley.clone(),
            text_color,
        );
    } else {
        // Function text at the far end, then detail, then the badge nearest
        // the face.
        action_painter.galley(
            Pos2::new(action_rect.left() + CHIP_PAD, baseline_y(&main_galley)),
            main_galley.clone(),
            text_color,
        );
        let mut cursor = action_rect.right() - CHIP_PAD;
        if show_detail && let Some(galley) = &detail_galley {
            cursor -= detail_width;
            action_painter.galley(
                Pos2::new(cursor, baseline_y(galley)),
                galley.clone(),
                TEXT_DIM,
            );
            cursor -= 6.0;
        }
        if let Some(galley) = &badge_galley {
            let size = galley.size() + Vec2::new(10.0, 3.0);
            let badge_rect = Rect::from_min_size(
                Pos2::new(cursor - size.x, action_rect.center().y - size.y * 0.5),
                size,
            );
            action_painter.rect(
                badge_rect,
                7.0,
                Color32::from_rgba_unmultiplied(230, 170, 70, 24),
                Stroke::new(1.0_f32, WARN),
                StrokeKind::Inside,
            );
            action_painter.galley(
                Pos2::new(
                    badge_rect.center().x - galley.size().x * 0.5,
                    badge_rect.center().y - galley.size().y * 0.5,
                ),
                galley.clone(),
                WARN,
            );
        }
    }
    if callout.changed {
        let dot_x = if callout.mirrored {
            rect.right() - 5.0
        } else {
            rect.left() + 5.0
        };
        painter.circle_filled(Pos2::new(dot_x, rect.top() + 5.0), 2.5, ACCENT);
    }
    if callout.tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(callout.tooltip)
    }
}

/// Trim text to `max_width`, ending with ASCII dots. Long Niri names keep
/// their full form in the row tooltip; the painted box stays short.
fn elided_galley(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let full = painter.layout_no_wrap(text.to_string(), font.clone(), color);
    if full.size().x <= max_width || text.is_empty() {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut low = 0usize;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let candidate = chars[..mid].iter().collect::<String>() + "...";
        if painter
            .layout_no_wrap(candidate, font.clone(), color)
            .size()
            .x
            <= max_width
        {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let candidate = if low == 0 {
        "...".to_string()
    } else {
        chars[..low].iter().collect::<String>() + "..."
    };
    painter.layout_no_wrap(candidate, font, color)
}

/// A compact two-line cell for the strip under the drawing: the button label
/// on top and its function underneath, instead of a face chip beside a box.
pub(super) fn stacked_callout(ui: &mut Ui, callout: &Callout<'_>) -> egui::Response {
    const HEIGHT: f32 = 40.0;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), HEIGHT),
        Sense::click_and_drag(),
    );
    if !callout.code.is_empty() {
        response.dnd_set_drag_payload(DragButton(callout.code.to_string()));
    }
    let drop_hover = egui::DragAndDrop::payload::<DragAction>(ui.ctx()).is_some()
        && ui
            .ctx()
            .pointer_interact_pos()
            .is_some_and(|pos| rect.contains(pos));
    let fill = if callout.selected || drop_hover {
        Color32::from_rgba_unmultiplied(116, 162, 255, 60)
    } else if response.hovered() {
        Color32::from_rgba_unmultiplied(116, 162, 255, 18)
    } else {
        Color32::from_rgb(30, 35, 44)
    };
    let stroke = if callout.selected || drop_hover {
        Stroke::new(2.0_f32, ACCENT)
    } else if response.hovered() {
        Stroke::new(1.0_f32, Color32::from_rgb(96, 108, 128))
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    let painter = ui.painter_at(rect);
    painter.rect(rect, 4.0, fill, stroke, StrokeKind::Inside);
    let face_color = if callout.dimmed { TEXT_DIM } else { TEXT };
    let main_color = if callout.dimmed {
        TEXT_DIM
    } else if callout.accent {
        ACCENT
    } else {
        TEXT
    };
    painter.text(
        Pos2::new(rect.center().x, rect.top() + 10.0),
        Align2::CENTER_CENTER,
        callout.face,
        FontId::proportional(10.5),
        face_color,
    );
    let main = elided_galley(
        &painter,
        callout.main,
        FontId::proportional(11.5),
        main_color,
        (rect.width() - 10.0).max(12.0),
    );
    painter.galley(
        Pos2::new(
            rect.center().x - main.size().x * 0.5,
            rect.top() + 25.0 - main.size().y * 0.5,
        ),
        main,
        main_color,
    );
    if callout.changed {
        painter.circle_filled(Pos2::new(rect.right() - 6.0, rect.top() + 6.0), 2.5, ACCENT);
    }
    if callout.tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(callout.tooltip)
    }
}

/// Painted mark on one arm of a cross callout. The studio font lacks the
/// DualShock shape glyphs (`△ ○ ✕ □`) and the D-pad arrows, so both are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CellMark {
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Triangle,
    Circle,
    Cross,
    Square,
    Letter(&'static str),
}

impl CellMark {
    /// The painted extent of this mark around its centre, inside the nominal
    /// square. Tests use it to keep every shape inside its cell.
    #[cfg(test)]
    pub(super) fn bounds(self, center: Pos2, size: f32) -> Rect {
        let r = size * 0.5;
        let (half_w, half_h) = match self {
            Self::ArrowUp | Self::ArrowDown | Self::ArrowLeft | Self::ArrowRight => (r, r),
            Self::Triangle => (r, r * 0.9),
            Self::Circle => (r * 0.82, r * 0.82),
            Self::Cross => (r * 0.75, r * 0.75),
            Self::Square => (r * 0.8, r * 0.8),
            Self::Letter(_) => (r * 0.6, r * 0.85),
        };
        Rect::from_center_size(center, Vec2::new(half_w * 2.0, half_h * 2.0))
    }

    pub(super) fn paint(self, painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
        let stroke = Stroke::new(1.25_f32, color);
        let r = size * 0.5;
        match self {
            Self::ArrowUp | Self::ArrowDown | Self::ArrowLeft | Self::ArrowRight => {
                let (dir_x, dir_y) = match self {
                    Self::ArrowUp => (0.0, -1.0),
                    Self::ArrowDown => (0.0, 1.0),
                    Self::ArrowLeft => (-1.0, 0.0),
                    _ => (1.0, 0.0),
                };
                let tip = center + Vec2::new(dir_x, dir_y) * r;
                let side = Vec2::new(-dir_y, dir_x) * (r * 0.72);
                let back = center - Vec2::new(dir_x, dir_y) * (r * 0.55);
                painter.add(egui::Shape::convex_polygon(
                    vec![tip, back + side, back - side],
                    color,
                    Stroke::NONE,
                ));
            }
            Self::Triangle => {
                let pts = vec![
                    center + Vec2::new(0.0, -r),
                    center + Vec2::new(r, r * 0.8),
                    center + Vec2::new(-r, r * 0.8),
                ];
                painter.add(egui::Shape::closed_line(pts, stroke));
            }
            Self::Circle => {
                painter.circle_stroke(center, r * 0.82, stroke);
            }
            Self::Cross => {
                let d = r * 0.68;
                painter.line_segment(
                    [center + Vec2::new(-d, -d), center + Vec2::new(d, d)],
                    stroke,
                );
                painter.line_segment(
                    [center + Vec2::new(d, -d), center + Vec2::new(-d, d)],
                    stroke,
                );
            }
            Self::Square => {
                painter.rect_stroke(
                    Rect::from_center_size(center, Vec2::splat(r * 1.55)),
                    1.5,
                    stroke,
                    StrokeKind::Inside,
                );
            }
            Self::Letter(letter) => {
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    letter,
                    FontId::proportional((size * 0.82).max(8.0)),
                    color,
                );
            }
        }
    }
}

/// One arm of a cross callout: its painted mark, short action, and state.
pub(super) struct CrossCell<'a> {
    pub code: &'a str,
    pub mark: CellMark,
    pub action: &'a str,
    pub tooltip: &'a str,
    pub changed: bool,
    pub dimmed: bool,
    pub selected: bool,
}

/// A D-pad or face-button group: a four-cell cross with a painted mark and
/// the short action inside each cell, plus one summary line when the four
/// directions form a known set. The D-pad and the face group share this
/// geometry, so the two columns mirror each other.
pub(super) struct CrossGroup<'a> {
    /// Group name, for example "D-pad" or "Face buttons".
    pub title: &'a str,
    /// Known-set summary; empty leaves the header to the title only.
    pub summary: &'a str,
    /// Visual order: up, left, right, down.
    pub cells: [CrossCell<'a>; 4],
    /// Right column groups put the painted mark on the left of each cell
    /// (nearest the drawing) and the action on the right; left groups mirror.
    pub mirrored: bool,
}

/// What a cross group produced: its response, the four cell rects in
/// visual order, the clicked cell index, and any action dropped on a cell
/// as `(cell index, action)`.
pub(super) struct CrossOutcome {
    pub response: egui::Response,
    pub cell_rects: [Rect; 4],
    pub clicked: Option<usize>,
    pub dropped: Option<(usize, String)>,
}

/// Draw the group and report what the user did with it.
pub(super) fn cross_group(ui: &mut Ui, group: &CrossGroup<'_>) -> CrossOutcome {
    const HEADER: f32 = 15.0;
    const ROW: f32 = 25.0;
    const GAP: f32 = 5.0;
    const PAD: f32 = 6.0;
    const CENTRE: f32 = 22.0;
    let width = ui.available_width();
    let height = HEADER + ROW * 3.0 + GAP * 2.0;
    let (rect, group_response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        5.0,
        FIELD_BG,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(rect.left() + PAD, rect.top() + 4.0),
        Align2::LEFT_TOP,
        group.title,
        FontId::proportional(9.5),
        TEXT_MUTED,
    );
    if !group.summary.is_empty() {
        painter.text(
            Pos2::new(rect.right() - PAD, rect.top() + 4.0),
            Align2::RIGHT_TOP,
            group.summary,
            FontId::proportional(9.5),
            TEXT_DIM,
        );
    }
    let cell_w = ((width - PAD * 2.0 - CENTRE) * 0.5).max(60.0);
    let left_x = rect.left() + PAD;
    let right_x = rect.right() - PAD - cell_w;
    let top_y = rect.top() + HEADER;
    let middle_y = top_y + ROW + GAP;
    let bottom_y = middle_y + ROW + GAP;
    let cell_rects = [
        Rect::from_min_size(
            Pos2::new(rect.center().x - cell_w * 0.5, top_y),
            Vec2::new(cell_w, ROW),
        ),
        Rect::from_min_size(Pos2::new(left_x, middle_y), Vec2::new(cell_w, ROW)),
        Rect::from_min_size(Pos2::new(right_x, middle_y), Vec2::new(cell_w, ROW)),
        Rect::from_min_size(
            Pos2::new(rect.center().x - cell_w * 0.5, bottom_y),
            Vec2::new(cell_w, ROW),
        ),
    ];
    let mut clicked = None;
    let mut dropped = None;
    for (index, (cell, cell_rect)) in group.cells.iter().zip(cell_rects.iter()).enumerate() {
        let response = ui.interact(
            *cell_rect,
            ui.id().with(("cross-cell", group.title, index)),
            Sense::click_and_drag(),
        );
        if !cell.code.is_empty() {
            response.dnd_set_drag_payload(DragButton(cell.code.to_string()));
        }
        if let Some(action) = response.dnd_release_payload::<DragAction>() {
            dropped = Some((index, action.0.clone()));
        }
        let drop_hover = egui::DragAndDrop::payload::<DragAction>(ui.ctx()).is_some()
            && ui
                .ctx()
                .pointer_interact_pos()
                .is_some_and(|pos| cell_rect.contains(pos));
        let selected = cell.selected;
        let fill = if selected || drop_hover {
            Color32::from_rgba_unmultiplied(116, 162, 255, 60)
        } else if response.hovered() {
            Color32::from_rgba_unmultiplied(116, 162, 255, 18)
        } else {
            Color32::from_rgb(30, 35, 44)
        };
        let stroke = if selected || drop_hover {
            Stroke::new(2.0_f32, ACCENT)
        } else if response.hovered() {
            Stroke::new(1.0_f32, Color32::from_rgb(220, 230, 245))
        } else {
            Stroke::new(1.0_f32, BORDER)
        };
        let cell_painter = ui.painter_at(*cell_rect);
        cell_painter.rect(*cell_rect, 5.0, fill, stroke, StrokeKind::Inside);
        if cell.changed {
            cell_painter.circle_filled(
                Pos2::new(cell_rect.right() - 5.0, cell_rect.top() + 5.0),
                2.5,
                ACCENT,
            );
        }
        let text_color = if cell.dimmed {
            TEXT_DIM
        } else if selected {
            Color32::WHITE
        } else {
            TEXT
        };
        // The mark sits on the side nearest the controller, the action on
        // the far side, mirroring the callout rows.
        if group.mirrored {
            let mark_center = Pos2::new(cell_rect.left() + 12.0, cell_rect.center().y);
            cell.mark
                .paint(&cell_painter, mark_center, 13.0, text_color);
            cell_painter.text(
                Pos2::new(cell_rect.left() + 23.0, cell_rect.center().y),
                Align2::LEFT_CENTER,
                cell.action,
                FontId::proportional(9.5),
                text_color,
            );
        } else {
            let mark_center = Pos2::new(cell_rect.right() - 12.0, cell_rect.center().y);
            cell.mark
                .paint(&cell_painter, mark_center, 13.0, text_color);
            cell_painter.text(
                Pos2::new(cell_rect.right() - 23.0, cell_rect.center().y),
                Align2::RIGHT_CENTER,
                cell.action,
                FontId::proportional(9.5),
                text_color,
            );
        }
        let response = if cell.tooltip.is_empty() {
            response
        } else {
            response.on_hover_text(cell.tooltip)
        };
        if response.clicked() {
            clicked = Some(index);
        }
    }
    CrossOutcome {
        response: group_response,
        cell_rects,
        clicked,
        dropped,
    }
}

/// A compact pill used for combo chips and the defaults counter.
pub(super) fn chip_button(ui: &mut Ui, text: &str, accent: bool) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(10.5), TEXT);
    let size = galley.size() + Vec2::new(18.0, 6.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let stroke = if accent {
        Stroke::new(1.2_f32, ACCENT)
    } else if response.hovered() {
        Stroke::new(1.0_f32, Color32::from_rgb(96, 108, 128))
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    let fill = if accent {
        Color32::from_rgba_unmultiplied(116, 162, 255, 30)
    } else if response.hovered() {
        Color32::from_rgba_unmultiplied(116, 162, 255, 14)
    } else {
        FIELD_BG
    };
    ui.painter()
        .rect(rect, 8.0, fill, stroke, StrokeKind::Inside);
    ui.painter().galley(
        rect.center() - galley.size() * 0.5,
        galley,
        if accent { Color32::WHITE } else { TEXT },
    );
    response
}

/// The last painted drag ghost: its label and the chip rect around the
/// pointer. Tests read this mid-drag to prove a preview is presented.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DragChip {
    pub label: String,
    pub rect: Rect,
}

impl Default for DragChip {
    fn default() -> Self {
        Self {
            label: String::new(),
            rect: Rect::NOTHING,
        }
    }
}

const DRAG_CHIP_KEY: &str = "niri-xmb-studio-drag-chip";

/// Paint the dragged item's label at the pointer on the tooltip layer.
pub(super) fn drag_chip(ctx: &egui::Context, label: &str) -> Option<Rect> {
    let pos = ctx.pointer_latest_pos()?;
    let font = FontId::proportional(10.5);
    let galley = ctx.fonts(|fonts| {
        fonts.layout_no_wrap(label.to_string(), font, Color32::from_rgb(235, 241, 250))
    });
    let size = galley.size() + Vec2::new(16.0, 8.0);
    let mut rect = Rect::from_min_size(pos + Vec2::new(14.0, 10.0), size);
    let screen = ctx.screen_rect();
    if rect.right() > screen.right() - 4.0 {
        rect = rect.translate(Vec2::new(-size.x - 24.0, 0.0));
    }
    if rect.bottom() > screen.bottom() - 4.0 {
        rect = rect.translate(Vec2::new(0.0, -size.y - 20.0));
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new(DRAG_CHIP_KEY),
    ));
    painter.rect(
        rect,
        6.0,
        Color32::from_rgb(24, 28, 36),
        Stroke::new(1.2_f32, ACCENT),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + Vec2::new(8.0, 4.0), galley, Color32::WHITE);
    ctx.data_mut(|data| {
        data.insert_temp(
            egui::Id::new(DRAG_CHIP_KEY),
            DragChip {
                label: label.to_string(),
                rect,
            },
        );
    });
    Some(rect)
}

pub(super) fn clear_drag_chip(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove_temp::<DragChip>(egui::Id::new(DRAG_CHIP_KEY)));
}

#[cfg(test)]
pub(super) fn drag_chip_state(ctx: &egui::Context) -> Option<DragChip> {
    ctx.data(|data| data.get_temp::<DragChip>(egui::Id::new(DRAG_CHIP_KEY)))
}

/// Horizontal segmented switch. Returns the newly clicked index.
pub(super) fn segmented_tabs(
    ui: &mut Ui,
    id: &str,
    labels: &[String],
    selected: usize,
) -> Option<usize> {
    segmented_tabs_grouped(ui, id, labels, selected, &[], &[])
}

/// Segmented switch with wider gaps before each group and optional hover
/// text. `group_starts` lists the first index of every group after the first.
pub(super) fn segmented_tabs_grouped(
    ui: &mut Ui,
    id: &str,
    labels: &[String],
    selected: usize,
    group_starts: &[usize],
    tooltips: &[String],
) -> Option<usize> {
    let mut clicked = None;
    ui.push_id(id, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (index, label) in labels.iter().enumerate() {
                ui.spacing_mut().item_spacing.x = if index > 0 && group_starts.contains(&index) {
                    12.0
                } else {
                    4.0
                };
                let galley =
                    ui.painter()
                        .layout_no_wrap(label.clone(), FontId::proportional(10.5), TEXT);
                let size = Vec2::new(galley.size().x + 22.0, 24.0);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                let response = if let Some(tip) = tooltips.get(index) {
                    response.on_hover_text(tip)
                } else {
                    response
                };
                let active = index == selected;
                let fill = if active {
                    Color32::from_rgba_unmultiplied(116, 162, 255, 60)
                } else if response.hovered() {
                    Color32::from_rgba_unmultiplied(116, 162, 255, 16)
                } else {
                    FIELD_BG
                };
                let stroke = if active {
                    Stroke::new(1.2_f32, ACCENT)
                } else {
                    Stroke::new(1.0_f32, BORDER)
                };
                ui.painter()
                    .rect(rect, 5.0, fill, stroke, StrokeKind::Inside);
                ui.painter().galley(
                    rect.center() - galley.size() * 0.5,
                    galley,
                    if active { Color32::WHITE } else { TEXT_MUTED },
                );
                if response.clicked() && !active {
                    clicked = Some(index);
                }
            }
        });
    });
    clicked
}

/// Picker entry kind: remove the binding, restore the default action, or set
/// one concrete action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PickerChoice {
    Nothing,
    Default,
    Action(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n;
    use crate::model::COLOR_FIELDS;

    #[test]
    fn slider_values_snap_to_clean_steps() {
        let spec = NumericSpec::new(0.01, 1.0, 0.01..=1.0, 0.01, Unit::X);
        assert_eq!(snap_to_step(0.099_999_9, spec).editor_text(), "0.1");
        assert_eq!(snap_to_step(0.30000000000000004, spec).editor_text(), "0.3");
        assert_eq!(snap_to_step(5.0, spec).editor_text(), "1");
        let coarse = NumericSpec::new(1.0, 10.0, 1.0..=10.0, 0.05, Unit::X);
        assert_eq!(snap_to_step(2.199_999_8, coarse).editor_text(), "2.2");
        let whole = NumericSpec::new(0u64, 500, 0.0..=500.0, 1.0, Unit::Px);
        assert_eq!(snap_to_step(100u64, whole), 100);
    }

    #[test]
    fn percent_specs_round_trip_between_stored_fraction_and_percent_text() {
        let spec = NumericSpec::new(0.0_f64, 100.0, 0.0..=100.0, 1.0, Unit::Percent);
        assert_eq!(spec.display(0.255), "25.5");
        assert_eq!(spec.to_display(0.255), 25.5);
        assert_eq!(spec.parse_display("25.5"), Some(0.255));
        assert_eq!(spec.to_json("25.5"), json!(0.255));
        assert_eq!(spec.display(1.0), "100");

        // Length percentages are already stored 0..100; they must not be
        // divided a second time.
        let literal = NumericSpec::new(0.0_f64, 100.0, 0.0..=100.0, 1.0, Unit::PercentValue);
        assert_eq!(literal.parse_display("80"), Some(80.0));
        assert_eq!(literal.to_json("80"), json!(80.0));
    }

    #[test]
    fn typed_values_outside_the_typical_range_keep_the_daemon_value() {
        let spec = NumericSpec::new(0.0_f64, 2048.0, 0.0..=32.0, 0.5, Unit::Px);
        // The box accepts any daemon-valid value, even far outside the bar.
        assert_eq!(spec.parse_display("600"), Some(600.0));
        assert_eq!(spec.to_json("600"), json!(600.0));
        // The knob parks at the bar's end without touching the value.
        assert_eq!(spec.slider_position(600.0), 32.0);
        assert_eq!(spec.slider_position(12.0), 12.0);
        // The same value the box writes survives the daemon's own model
        // reader, so typing outside the bar is not a validation error.
        let mut model = json!({"style": {"panel_radius": 16.0}});
        set_json_path(&mut model, "style.panel_radius", spec.to_json("600"));
        assert_eq!(model["style"]["panel_radius"], json!(600.0));
        let config = niri_xmb::config::Config::from_json_value(&model, std::path::Path::new("."))
            .expect("daemon accepts a value outside the slider bar");
        assert!((config.style.panel_radius - 600.0).abs() < f32::EPSILON);
    }

    #[test]
    fn length_sliders_centre_the_daemon_defaults() {
        use niri_xmb::config::ConfigLengthKind;
        for (path, kind) in [
            ("popup.width", ConfigLengthKind::Dimension),
            ("popup.height", ConfigLengthKind::Dimension),
            ("popup.fixed_x", ConfigLengthKind::Offset),
            ("popup.fixed_y", ConfigLengthKind::Offset),
            ("popup.canvas_width", ConfigLengthKind::Dimension),
            ("popup.canvas_height", ConfigLengthKind::Dimension),
            ("popup.placements.0.margin", ConfigLengthKind::Margin),
        ] {
            let default = default_length(path).unwrap_or_else(|| panic!("{path} default"));
            let (unit, _, value) = parse_length_value(&serde_json::to_value(default).unwrap());
            let value = value.unwrap_or_else(|| panic!("{path} default value"));
            let typical = length_typical(default, unit, None, kind.bounds());
            let start = *typical.start();
            let end = *typical.end();
            assert!(start < end, "{path}: empty typical range");
            let fraction = (value - start) / (end - start);
            assert!(
                (0.25..=0.75).contains(&fraction),
                "{path}: default {value} sits at {:.0}% of {typical:?}",
                fraction * 100.0
            );
        }
    }

    #[test]
    fn length_typical_keeps_the_daemon_range_without_a_live_output() {
        let bounds = ConfigLengthKind::Dimension.bounds();
        // A pixel default cannot be expressed as a percentage without an
        // output width, so the bar keeps the daemon range instead of guessing.
        let typical = length_typical(
            ConfigLength::pixels(370.0),
            LengthUnit::Percent,
            None,
            bounds,
        );
        assert_eq!(
            typical,
            bounds.min_percent as f64..=f64::from(bounds.max_percent)
        );
        // With one it converts, and twice the default still fills half the bar.
        let converted = length_typical(
            ConfigLength::pixels(370.0),
            LengthUnit::Percent,
            Some(1920.0),
            bounds,
        );
        assert_eq!(*converted.end(), 370.0 / 1920.0 * 100.0 * 2.0);
    }

    #[test]
    fn every_unit_has_a_suffix() {
        for unit in [
            Unit::Px,
            Unit::Percent,
            Unit::PercentValue,
            Unit::Ms,
            Unit::Deg,
            Unit::X,
            Unit::PxPerSecond,
            Unit::StepsPerSecond,
        ] {
            assert!(!unit.suffix().is_empty());
        }
        assert_eq!(Unit::Percent.suffix(), "%");
        assert_eq!(Unit::PercentValue.suffix(), "%");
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

    #[test]
    fn section_ids_are_stable_and_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for id in SectionId::ALL {
            assert!(seen.insert(id.key()), "duplicate collapse id {}", id.key());
        }
        assert_eq!(seen.len(), SectionId::ALL.len());
        assert!(seen.iter().all(|id| !id.is_empty()));
    }

    #[test]
    fn column_count_follows_the_shared_minimum_width() {
        for (width, expected) in [(400.0_f32, 1_usize), (620.0, 2), (920.0, 3)] {
            let ctx = egui::Context::default();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(width, 900.0),
                )),
                ..Default::default()
            };
            let mut counted = 0;
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    counted = column_count(ui, 3);
                });
            });
            assert_eq!(
                counted, expected,
                "{width}pt should lay out in {expected} columns with a {}pt minimum",
                MIN_COLUMN_WIDTH
            );
        }
    }
}

#[cfg(test)]
mod cross_group_tests {
    use super::*;

    #[test]
    fn every_painted_mark_stays_inside_its_cell_box() {
        let center = Pos2::new(100.0, 50.0);
        for mark in [
            CellMark::ArrowUp,
            CellMark::ArrowDown,
            CellMark::ArrowLeft,
            CellMark::ArrowRight,
            CellMark::Triangle,
            CellMark::Circle,
            CellMark::Cross,
            CellMark::Square,
            CellMark::Letter("Y"),
        ] {
            let bounds = mark.bounds(center, 13.0);
            assert_eq!(bounds.center(), center, "{mark:?} is not centred");
            // A 26 px cell leaves the mark 6.5 px of margin on each side.
            assert!(
                bounds.width() <= 13.0 && bounds.height() <= 13.0,
                "{mark:?} overflows its mark square: {bounds:?}"
            );
            assert!(bounds.width() > 3.0 && bounds.height() > 3.0);
        }
    }
}
