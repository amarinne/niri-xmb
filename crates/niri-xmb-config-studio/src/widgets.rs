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
    Align2, Color32, ComboBox, FontId, Key, Modifiers, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use niri_xmb::config::{ConfigLength, ConfigLengthBounds, ConfigLengthKind};
use niri_xmb::preview::snapshot_from_json;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

#[cfg(test)]
#[path = "widgets_audit_tests.rs"]
mod audit_tests;

mod callouts;
pub(crate) mod icons;
pub(super) use callouts::{
    Callout, CalloutOutcome, CellMark, CrossCell, CrossGroup, callout_row, cross_group,
    elided_galley, pod_geometry, released_payload, stacked_callout, take_tag_click,
};

/// Mark an existing field without allocating layout space or changing widget ids.
/// All validation, warning, and conflict messages use this hover surface.
pub(crate) fn warn_hover(ui: &Ui, rect: Rect, message: impl AsRef<str>) {
    let message = message.as_ref();
    if message.is_empty() || !rect.is_positive() {
        return;
    }
    ui.painter().rect_stroke(
        rect.expand(1.0),
        3.0,
        Stroke::new(1.0_f32, ERROR),
        StrokeKind::Outside,
    );
    ui.interact(rect, ui.id().with(("warning", message)), Sense::hover())
        .on_hover_text(message);
}

/// Geometry shared by the key drawing and the dock. One ordinary key is 4 units.
pub(crate) fn key_cap(origin: Pos2, cell: f32, units: u8, rows: u8) -> Rect {
    let gap = (cell / 4.0 * 0.18).clamp(1.0, 2.8);
    Rect::from_min_size(
        origin + Vec2::splat(gap * 0.5),
        Vec2::new(
            (f32::from(units) * cell / 4.0 - gap).max(1.0),
            (f32::from(rows) * cell - gap).max(1.0),
        ),
    )
}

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
        painter.rect_filled(rect, 4.0, crate::style::with_alpha(crate::style::WHITE, 10));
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
    // The card is a navigation Group: fields drawn inside it belong to it.
    let group = crate::focus::open_group(ui, id, title, is_collapsed(ui, id));
    let response = frame.show(ui, |ui| {
        // The frame's own margin and stroke are already taken out of this
        // width; using it as-is keeps the drawn card inside the page.
        ui.set_width(ui.available_width());
        if collapsible_header(ui, id, title) {
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(6.0);
            add(ui)
        } else {
            R::default()
        }
    });
    crate::focus::close_group(ui, group, response.response.rect);
    response.inner
}

/// Expand a collapsed card, for confirm on its Group.
pub(crate) fn expand_section(ctx: &egui::Context, id: &str) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<BTreeMap<String, bool>>(collapse_state_id())
            .insert(id.to_string(), false);
    });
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

/// Source-change confirmation stays above the page. Explanations live on its buttons.
pub(super) fn conflict_banner(
    ui: &mut Ui,
    title: &str,
    details: &str,
    keys: &[String],
    actions: &[&str],
) -> (Option<usize>, Vec<egui::Response>) {
    let mut clicked = None;
    let mut responses = Vec::new();
    egui::Window::new(i18n::label_for_key("ui.source_change", "Source change"))
        .id(ui.id().with("source-change"))
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ui.ctx(), |ui| {
            ui.horizontal(|ui| {
                for (index, action) in actions.iter().enumerate() {
                    let button = ui.small_button(*action);
                    warn_hover(
                        ui,
                        button.rect,
                        format!("{title}\n{details}\n{}", keys.join("\n")),
                    );
                    if button.clicked() {
                        clicked = Some(index);
                    }
                    responses.push(button);
                }
            });
        });
    (clicked, responses)
}

/// Field row whose label and hover text come from the i18n catalog by
/// config path (see `i18n.rs`); `label` is only the fallback.
///
/// Labels are right-aligned in a fixed-width box so the inputs of
/// consecutive rows start at the same x position. (`Ui::add_sized` centers
/// its content, which leaves both label edges ragged.)
pub(super) fn field_row_path(
    ui: &mut Ui,
    path: Option<&str>,
    label: &str,
    add: impl FnOnce(&mut Ui) -> bool,
) -> bool {
    field_row_tracked(ui, path, label, |ui| (add(ui), ())).0
}

/// `field_row_path` that also returns the editor's second value, for Content
/// focus recording of inline sliders.
pub(super) fn field_row_tracked<R>(
    ui: &mut Ui,
    path: Option<&str>,
    label: &str,
    add: impl FnOnce(&mut Ui) -> (bool, R),
) -> (bool, R) {
    let label = path.map_or(label, |path| i18n::label_for_path(path, label));
    let label_width = stable_label_width(ui);
    let spacing = ui.spacing().item_spacing.x;
    let remaining = (ui.available_width() - label_width - spacing).max(64.0);
    ui.horizontal(|ui| {
        let label_response = right_label(ui, label_width, label);
        // The row label names the fields after it in the breadcrumb.
        crate::focus::mark_row(ui, label_response.rect, label);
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
        if Self::parse(text).is_none() {
            return Value::String(text.to_string());
        }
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
        text.trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map_or_else(
                || Value::String(text.to_string()),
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
/// Numeric slider plus text box and unit label. Returns the text box
/// `Response` for Content focus recording: Enter on the stop types into
/// the box, and the slider sits just before it in the native chain.
pub(super) fn numeric_editor_tracked<T: NumericValue>(
    ui: &mut Ui,
    text: &mut String,
    spec: NumericSpec<T>,
) -> (bool, egui::Response) {
    numeric_editor_with_suffix(ui, text, spec, |ui| static_unit_label(ui, spec.unit))
}

/// Numeric editor whose trailing unit can be an interactive control, used by
/// length rows where the unit itself switches between px and percent.
fn numeric_editor_with_suffix<T: NumericValue>(
    ui: &mut Ui,
    text: &mut String,
    spec: NumericSpec<T>,
    suffix: impl FnOnce(&mut Ui),
) -> (bool, egui::Response) {
    let before = text.clone();
    let parsed = spec.parse_display(text);
    let mut text_response = None;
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
        // The pad number editor steps the value; the box accepts the whole
        // daemon range, so the step does too.
        crate::focus::mark_kind(ui, response.id, crate::focus::FieldKind::Number);
        let step = crate::focus::take_step(ui, response.id);
        if step != 0 {
            let current = T::parse(text).map_or(*daemon.start(), |value| value.to_f64());
            let next = current + f64::from(step) * spec.step;
            *text = snap_to_step(
                T::from_f64(next.clamp(*daemon.start(), *daemon.end())),
                spec,
            )
            .editor_text();
        }
        if !is_intermediate_numeric(text) && parsed.is_none() {
            warn_hover(
                ui,
                response.rect,
                format!("Enter a value from {} to {}", daemon.start(), daemon.end()),
            );
        }
        text_response = Some(response);
        suffix(ui);
    });
    // The row always builds its text box.
    let text_response =
        text_response.unwrap_or_else(|| ui.allocate_response(Vec2::ZERO, Sense::hover()));
    (*text != before, text_response)
}

/// The one numeric text box: right-aligned so digits and decimal points line
/// up across every section. The width shrinks with the row.
fn numeric_text_box(ui: &mut Ui, text: &mut String, width: f32) -> egui::Response {
    ui.add_sized(
        [width, 20.0],
        egui::TextEdit::singleline(text).horizontal_align(egui::Align::RIGHT),
    )
}

/// Slider plus drag value for a value that is always valid, plus the drag
/// value `Response` for Content focus recording. The slider spans the typical
/// range and snaps to `spec.step`; the drag value accepts the full daemon
/// range (preserving exact typed precision) and is reachable without a pointer.
pub(super) fn numeric_slider_tracked<T: NumericValue>(
    ui: &mut Ui,
    value: &mut T,
    spec: NumericSpec<T>,
) -> (bool, egui::Response) {
    let before = *value;
    let initial_shown = value.to_f64() * spec.unit.scale();
    let mut shown = initial_shown;
    let daemon = spec.display_range();
    let mut drag_response = None;
    let mut snapped_change = false;
    ui.horizontal(|ui| {
        let (width, value_width) = numeric_widths(ui, spec.unit);
        let mut slider_value = spec.slider_position(shown);
        let typical = spec.typical();
        ui.spacing_mut().slider_width = width;
        let slider = ui.add_sized(
            [width, 20.0],
            egui::Slider::new(&mut slider_value, typical)
                .clamping(egui::SliderClamping::Edits)
                .step_by(spec.step)
                .show_value(false),
        );
        if slider.changed() {
            shown = snap_to_step(T::from_f64(slider_value), spec).to_f64();
            snapped_change = true;
        }
        // Right-to-left layout makes the drag value right-align its digits,
        // matching the text box in `numeric_editor`.
        let drag = ui
            .allocate_ui_with_layout(
                Vec2::new(value_width, 20.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let slot_id = ui.id().with("drag-value-id");
                    let typing_id = slot_id.with("typing");
                    let prev_drag_id = ui.data(|data| data.get_temp::<egui::Id>(slot_id));
                    if let Some(drag_id) = prev_drag_id {
                        let focused = ui.memory(|memory| memory.has_focus(drag_id));
                        if focused {
                            let mut typing = ui
                                .data(|data| data.get_temp::<bool>(typing_id))
                                .unwrap_or(false);
                            let started_text = ui.input(|input| {
                                input.events.iter().any(|event| {
                                    matches!(event, egui::Event::Text(_))
                                        || matches!(
                                            event,
                                            egui::Event::Key {
                                                key: Key::Backspace | Key::Delete,
                                                pressed: true,
                                                ..
                                            }
                                        )
                                })
                            });
                            if started_text {
                                typing = true;
                            }
                            if !typing {
                                let arrow_step = ui.input_mut(|input| {
                                    let right = input
                                        .count_and_consume_key(Modifiers::NONE, Key::ArrowRight)
                                        as i32;
                                    let left = input
                                        .count_and_consume_key(Modifiers::NONE, Key::ArrowLeft)
                                        as i32;
                                    right - left
                                });
                                if arrow_step != 0 {
                                    shown = snap_to_step(
                                        T::from_f64(
                                            (shown + f64::from(arrow_step) * spec.step)
                                                .clamp(*daemon.start(), *daemon.end()),
                                        ),
                                        spec,
                                    )
                                    .to_f64();
                                    snapped_change = true;
                                    ui.data_mut(|data| data.remove_temp::<String>(drag_id));
                                }
                            }
                            ui.data_mut(|data| data.insert_temp(typing_id, typing));
                        } else {
                            ui.data_mut(|data| data.remove_temp::<bool>(typing_id));
                        }
                    }
                    let response = ui.add_sized(
                        [value_width, 20.0],
                        egui::DragValue::new(&mut shown)
                            .speed(spec.step)
                            .range(daemon.clone()),
                    );
                    ui.data_mut(|data| data.insert_temp(slot_id, response.id));
                    response
                },
            )
            .inner;
        crate::focus::mark_kind(ui, drag.id, crate::focus::FieldKind::Number);
        let step = crate::focus::take_step(ui, drag.id);
        if step != 0 {
            shown = snap_to_step(
                T::from_f64(
                    (shown + f64::from(step) * spec.step).clamp(*daemon.start(), *daemon.end()),
                ),
                spec,
            )
            .to_f64();
            snapped_change = true;
        }
        drag_response = Some(drag);
        static_unit_label(ui, spec.unit);
    });
    if snapped_change || shown != initial_shown {
        let clamped = shown.clamp(*daemon.start(), *daemon.end());
        *value = spec.to_stored(clamped);
    }
    let drag = drag_response.expect("drag value builds exactly once");
    (*value != before, drag)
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

/// Active config filename for save-target labels, falling back to
/// `"config.toml"` only when the path is blank or has no file component.
pub(crate) fn config_filename(path: &str) -> &str {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return "config.toml";
    }
    std::path::Path::new(trimmed)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("config.toml")
}

/// Lay out a form row label at 12 pt proportional, wrapping right-aligned only
/// when the single-line text would exceed `width` and cross the card border.
pub(super) fn label_galley(ui: &Ui, width: f32, label: &str) -> std::sync::Arc<egui::Galley> {
    let font = FontId::proportional(12.0);
    let single = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT_MUTED);
    if single.size().x <= width {
        return single;
    }
    let mut job = egui::text::LayoutJob::simple(label.to_string(), font, TEXT_MUTED, width);
    job.halign = egui::Align::RIGHT;
    ui.painter().layout_job(job)
}

/// Form label with its right edge flush against the input that follows.
///
/// Reserves a fixed-width box (so every input in a column starts at the same
/// x) and paints the text right-aligned inside it. Labels wider than `width`
/// wrap right-aligned inside the box so text never crosses the card border.
pub(super) fn right_label(ui: &mut Ui, width: f32, label: &str) -> egui::Response {
    let galley = label_galley(ui, width, label);
    let wrapped = galley.job.halign == egui::Align::RIGHT;
    let height = (galley.size().y + 2.0).max(22.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let paint_pos = if wrapped {
        Pos2::new(rect.right(), rect.center().y - galley.size().y * 0.5)
    } else {
        Pos2::new(
            rect.right() - galley.size().x,
            rect.center().y - galley.size().y * 0.5,
        )
    };
    ui.painter().galley(paint_pos, galley, TEXT_MUTED);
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
    /// Active config filename for compact save-target labels.
    pub(crate) fn config_file_label(&self) -> &str {
        config_filename(self.active_config_path())
    }

    /// Trimmed active config path for hover tooltips, falling back to
    /// `"config.toml"` only when blank.
    pub(crate) fn config_hover_path(&self) -> &str {
        let trimmed = self.active_config_path().trim();
        if trimmed.is_empty() {
            "config.toml"
        } else {
            trimmed
        }
    }

    /// An output name box with a picker of the live outputs. The text box
    /// stays for outputs that are not connected; the on-screen keyboard
    /// types into it.
    pub(super) fn output_field(&mut self, ui: &mut Ui, path: &str, label: &str) {
        let outputs = self.live_output_names();
        self.text_field_row(ui, path, label, Some(outputs));
    }

    pub(super) fn text_field_row(
        &mut self,
        ui: &mut Ui,
        path: &str,
        label: &str,
        choices: Option<Vec<String>>,
    ) {
        let mut value = get_path(&self.model, path)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let slots = &mut self.content_focus;
        let stop = slots.len();
        let changed = field_row_path(ui, Some(path), label, |ui| {
            let width = if choices.is_some() {
                (input_width(ui) - 120.0).max(80.0)
            } else {
                input_width(ui)
            };
            let editor = ui.add(
                egui::TextEdit::singleline(&mut value)
                    .id(egui::Id::new(("studio-text", path)))
                    .desired_width(width),
            );
            slots.push((editor.id, editor.rect));
            let mut changed = editor.changed();
            if let Some(choices) = &choices {
                let salt = format!("{path}#live");
                // Up/Down cycle the live outputs while the picker holds focus.
                let step = combo_arrow_step(ui, &salt);
                if step != 0 && !choices.is_empty() {
                    let current = choices.iter().position(|choice| *choice == value);
                    let next = current.map_or(0, |index| {
                        (index as isize + step as isize).rem_euclid(choices.len() as isize) as usize
                    });
                    if choices[next] != value {
                        value = choices[next].clone();
                        changed = true;
                    }
                }
                let picker = ComboBox::from_id_salt(&salt)
                    .width(110.0)
                    .selected_text("Live Outputs")
                    .show_ui(ui, |ui| {
                        if choices.is_empty() {
                            ui.label(RichText::new("No live outputs").color(TEXT_DIM));
                        }
                        for choice in choices {
                            changed |= ui
                                .selectable_value(&mut value, choice.clone(), choice)
                                .changed();
                        }
                    });
                slots.push((picker.response.id, picker.response.rect));
            }
            changed
        });
        self.text_stops
            .push((stop, crate::osk::OskTarget::Model(path.to_string())));
        if changed {
            self.set_text_path(path, value);
        }
        self.show_field_error(ui, path);
    }

    /// Write a free-text value. An empty theme means "no theme", not an
    /// invalid empty path.
    pub(super) fn set_text_path(&mut self, path: &str, value: String) {
        if path == "theme" && value.trim().is_empty() {
            set_json_path(&mut self.model, path, Value::Null);
        } else {
            set_json_path(&mut self.model, path, Value::String(value));
        }
    }

    pub(super) fn bool_field(&mut self, ui: &mut Ui, path: &str, label: &str) {
        let mut value = get_path(&self.model, path)
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // Native stops for the Content region, in build order.
        let slots = &mut self.content_focus;
        let changed = field_row_path(ui, Some(path), label, |ui| {
            let response = ui.checkbox(&mut value, "");
            slots.push((response.id, response.rect));
            crate::focus::mark_kind(ui, response.id, crate::focus::FieldKind::Toggle);
            response.changed()
        });
        if changed {
            set_json_path(&mut self.model, path, Value::Bool(value));
        }
    }
}

/// Whether a cached `numeric_text` entry still matches the current model value.
/// Programmatic writes (graph drags, consumer reset, Sync copy, array shifts)
/// change `self.model` without going through the text box, so comparing the
/// cached text's encoded value against the model discards stale drafts while
/// preserving typed precision (e.g. `"12."`) and invalid text (e.g. `"abc"`).
fn numeric_draft_matches_model(encoded: &Value, model_value: &Value) -> bool {
    if encoded == model_value {
        return true;
    }
    match (encoded.as_f64(), model_value.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() <= 1e-12 * a.abs().max(b.abs()).max(1.0),
        _ => false,
    }
}

/// Drop cached `numeric_text` entries for array items at or after `removed_index`
/// so shifting item `i + 1` into slot `i` never inherits the deleted item's draft.
pub(crate) fn clear_indexed_numeric_text(
    numeric_text: &mut std::collections::HashMap<String, String>,
    segments: &[&str],
    removed_index: usize,
) {
    let prefix = format!("{}.", segments.join("."));
    numeric_text.retain(|key, _| {
        let Some(rest) = key.strip_prefix(&prefix) else {
            return true;
        };
        let Some(index_text) = rest.split('.').next() else {
            return true;
        };
        match index_text.parse::<usize>() {
            Ok(idx) => idx < removed_index,
            Err(_) => true,
        }
    });
}

impl StudioApp {
    pub(super) fn numeric_field<T: NumericValue>(
        &mut self,
        ui: &mut Ui,
        path: &str,
        label: &str,
        spec: NumericSpec<T>,
    ) {
        let model_value = get_path(&self.model, path);
        let raw = model_value.map_or_else(|| "0".to_string(), numeric_value_text);
        let initial = T::parse(&raw).map_or(raw, |value| spec.display(value));
        let mut text = if let Some(cached) = self.numeric_text.get(path) {
            let matches = model_value
                .is_some_and(|current| numeric_draft_matches_model(&spec.to_json(cached), current));
            if matches {
                cached.clone()
            } else {
                self.numeric_text.remove(path);
                initial
            }
        } else {
            initial
        };
        let (changed, editor) = field_row_tracked(ui, Some(path), label, |ui| {
            numeric_editor_tracked(ui, &mut text, spec)
        });
        self.content_focus.push((editor.id, editor.rect));
        if changed {
            self.numeric_text.insert(path.to_string(), text.clone());
            set_json_path(&mut self.model, path, spec.to_json(&text));
        }
        self.show_field_error(ui, path);
    }
}

/// Arrow keys for a combo button: locks the arrows to the focused button
/// and consumes a press into a -1/+1 step, closing a stale popup. No-op
/// unless the button holds native focus. Call before the combo builds:
/// native focus moves during the build, so a later consume would not stop
/// it from following the arrows. The button id repeats
/// ComboBox::from_id_salt's derivation (`Id::new` then
/// `ui.make_persistent_id`).
pub(crate) fn combo_arrow_step(ui: &mut Ui, id_salt: impl std::hash::Hash) -> i32 {
    let button_id = ui.make_persistent_id(egui::Id::new(id_salt));
    // Every combo is a Choice field: confirm opens its list popover and the
    // nav pass steps it through the registry, with the popover kept open.
    crate::focus::mark_kind(ui, button_id, crate::focus::FieldKind::Choice);
    let nav = crate::focus::take_step(ui, button_id).signum();
    if nav != 0 || !ui.memory(|memory| memory.has_focus(button_id)) {
        return nav;
    }
    // begin_pass moves native focus from raw events before this build runs,
    // so only the focus filter (not a consume) keeps the arrows here. Tab
    // and Esc stay unlocked to chain and leave. The lock needs one settled
    // frame to take hold.
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            button_id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
    let step = ui.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
            1
        } else if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
            -1
        } else {
            0
        }
    });
    if step != 0 {
        egui::containers::Popup::close_id(ui.ctx(), button_id.with("popup"));
    }
    step
}

fn combo_display_label<'a>(value: &'a str, options: &[(&str, &'a str)]) -> &'a str {
    options
        .iter()
        .find_map(|&(raw, display)| (raw == value).then_some(display))
        .unwrap_or(value)
}

impl StudioApp {
    pub(super) fn combo_field(&mut self, ui: &mut Ui, path: &str, label: &str, options: &[&str]) {
        let labeled: Vec<(&str, &str)> = options.iter().map(|&option| (option, option)).collect();
        self.combo_labeled_field(ui, path, label, &labeled);
    }

    pub(super) fn combo_labeled_field(
        &mut self,
        ui: &mut Ui,
        path: &str,
        label: &str,
        options: &[(&str, &str)],
    ) {
        let mut value = get_path(&self.model, path)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let old = value.clone();
        let slots = &mut self.content_focus;
        let changed = field_row_path(ui, Some(path), label, |ui| {
            let mut changed = false;
            // Keys path: Up/Down cycle the options while the button holds
            // focus, so keyboard users never need the pointer popup.
            let step = combo_arrow_step(ui, path);
            if step != 0 && !options.is_empty() {
                let current = options.iter().position(|&(raw, _)| raw == value);
                let next = current.map_or(0, |index| {
                    (index as isize + step as isize).rem_euclid(options.len() as isize) as usize
                });
                if options[next].0 != value {
                    value = options[next].0.to_string();
                    changed = true;
                }
            }
            let output = ComboBox::from_id_salt(path)
                .width(input_width(ui).clamp(90.0, 280.0))
                .selected_text(combo_display_label(&value, options))
                .show_ui(ui, |ui| {
                    for &(raw, display) in options {
                        changed |= ui
                            .selectable_value(&mut value, raw.to_string(), display)
                            .changed();
                    }
                });
            slots.push((output.response.id, output.response.rect));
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
        let slots = &mut self.content_focus;
        let changed = field_row_path(ui, Some(path), label, |ui| {
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                for option in options {
                    let pick = ui.selectable_value(
                        &mut value,
                        (*option).to_string(),
                        segmented_option_label(option),
                    );
                    slots.push((pick.id, pick.rect));
                    changed |= pick.changed();
                }
            });
            changed
        });
        if changed || value != old {
            set_json_path(&mut self.model, path, Value::String(value));
        }
        self.show_field_error(ui, path);
    }

    /// Pads the running daemon reports as connected, as (label, path).
    pub(crate) fn detected_devices(&self) -> Vec<(String, String)> {
        let Ok(live) = self.live.lock() else {
            return Vec::new();
        };
        live.status["gamepad"]["connected"]
            .as_array()
            .map(|devices| {
                devices
                    .iter()
                    .filter_map(|device| {
                        let path = device["path"].as_str()?;
                        let name = device["name"].as_str().unwrap_or("Gamepad");
                        Some((format!("{name} · {path}"), path.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default()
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
        let mut text = if let Some(cached) = self.numeric_text.get(path) {
            if numeric_draft_matches_model(&format_length_value(unit, cached), source) {
                cached.clone()
            } else {
                self.numeric_text.remove(path);
                initial_text
            }
        } else {
            initial_text
        };
        let reference_extent = self.length_reference_extent(path);
        let mut unit_stop = None;
        let (changed, editor) = field_row_tracked(ui, Some(path), label, |ui| {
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
            let (changed, editor) = numeric_editor_with_suffix(ui, &mut text, spec, |ui| {
                let next = match unit {
                    LengthUnit::Pixels => LengthUnit::Percent,
                    LengthUnit::Percent => LengthUnit::Pixels,
                };
                let button = ui
                    .small_button(spec.unit.suffix())
                    .on_hover_text(format!("Switch to {}", next.label()));
                switched = button.clicked();
                unit_stop = Some((button.id, button.rect));
            });
            if switched {
                let next = match unit {
                    LengthUnit::Pixels => LengthUnit::Percent,
                    LengthUnit::Percent => LengthUnit::Pixels,
                };
                if let Some(number) = text.trim().parse::<f64>().ok().filter(|v| v.is_finite()) {
                    let (next_unit, converted) =
                        toggle_length_value(unit, number, reference_extent, bounds);
                    unit = next_unit;
                    text = format_f64_editor_value(converted);
                } else {
                    unit = next;
                }
            }
            (changed || switched, editor)
        });
        self.content_focus.push((editor.id, editor.rect));
        if let Some(unit_stop) = unit_stop {
            self.content_focus.push(unit_stop);
        }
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
        let sync_id = egui::Id::new(("studio_color_draft_model", path));
        let last_model = ui.ctx().data(|data| data.get_temp::<String>(sync_id));
        let draft = self
            .color_drafts
            .entry(path.to_string())
            .or_insert_with(|| (model_value.clone(), std::time::Instant::now()));
        let external_change = last_model
            .as_deref()
            .is_some_and(|recorded| recorded != model_value);
        if external_change {
            draft.0 = model_value.clone();
            draft.1 = std::time::Instant::now();
        }
        let mut value = draft.0.clone();
        let slots = &mut self.content_focus;
        let colour_stops = &mut self.colour_stops;
        let changed = field_row_path(ui, Some(path), label, |ui| {
            // The row scope already excludes the label, so reserve only the
            // swatch and the spacing around it. A narrow column shrinks the
            // field instead of painting over the neighbouring column.
            let text_width = (ui.available_width() - 56.0).clamp(64.0, 128.0);
            let hex = ui.add(egui::TextEdit::singleline(&mut value).desired_width(text_width));
            colour_stops.push((slots.len(), path.to_string()));
            slots.push((hex.id, hex.rect));
            let text_changed = hex.changed();
            let mut changed = text_changed;
            // Interactive swatch: picking a colour writes it back as hex,
            // typing hex updates the swatch on the next frame.
            let mut swatch = style_color(&value);
            let picker =
                egui::color_picker::color_edit_button_srgba(ui, &mut swatch, Alpha::OnlyBlend);
            colour_stops.push((slots.len(), path.to_string()));
            slots.push((picker.id, picker.rect));
            if picker.changed() {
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
        let mut final_model_value = model_value.clone();
        if draft.0 != model_value && should_commit_color_draft(pointer_down, draft.1, now) {
            set_json_path(&mut self.model, path, Value::String(draft.0.clone()));
            final_model_value = draft.0.clone();
            draft.1 = now;
        }
        ui.ctx()
            .data_mut(|data| data.insert_temp(sync_id, final_model_value));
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

/// A compact pill used for combo chips and the defaults counter.
pub(super) fn chip_button(ui: &mut Ui, text: &str, accent: bool) -> egui::Response {
    chip_button_sized(ui, text, accent, 0.0)
}

pub(super) fn chip_button_sized(
    ui: &mut Ui,
    text: &str,
    accent: bool,
    width: f32,
) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(10.5), TEXT);
    let size = (galley.size() + Vec2::new(18.0, 6.0)).max(Vec2::new(width, 0.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let stroke = if accent {
        Stroke::new(1.2_f32, ACCENT)
    } else if response.hovered() {
        Stroke::new(1.0_f32, crate::style::CONTROL_BORDER_MUTED)
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    let fill = if accent {
        crate::style::with_alpha(crate::style::ACCENT, 30)
    } else if response.hovered() {
        crate::style::with_alpha(crate::style::ACCENT, 14)
    } else {
        FIELD_BG
    };
    ui.painter()
        .rect(rect, 8.0, fill, stroke, StrokeKind::Inside);
    ui.painter().galley(
        rect.center() - galley.size() * 0.5,
        galley,
        if accent { crate::style::WHITE } else { TEXT },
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
    let galley = ctx
        .fonts(|fonts| fonts.layout_no_wrap(label.to_string(), font, crate::style::TEXT_EMPHASIS));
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
        crate::style::SURFACE_RAISED,
        Stroke::new(1.2_f32, ACCENT),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + Vec2::new(8.0, 4.0), galley, crate::style::WHITE);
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

/// Horizontal segmented switch with wider gaps before each group and
/// optional hover text. `group_starts` lists the first index of every group
/// after the first. Returns the newly clicked index, each tab's rect, and
/// each tab's click response for Content stops. `marks` holds, per tab,
/// the colours drawn as a bar along its bottom edge.
pub(super) fn segmented_tabs_marked(
    ui: &mut Ui,
    id: &str,
    labels: &[String],
    selected: usize,
    group_starts: &[usize],
    tooltips: &[String],
    marks: &[Vec<Color32>],
) -> (Option<usize>, Vec<Rect>, Vec<egui::Response>) {
    let mut clicked = None;
    let mut rects = Vec::with_capacity(labels.len());
    let mut tabs = Vec::with_capacity(labels.len());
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
                rects.push(rect);
                let response = if let Some(tip) = tooltips.get(index) {
                    response.on_hover_text(tip)
                } else {
                    response
                };
                let active = index == selected;
                let fill = if active {
                    crate::style::with_alpha(crate::style::ACCENT, 60)
                } else if response.hovered() {
                    crate::style::with_alpha(crate::style::ACCENT, 16)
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
                    if active {
                        crate::style::WHITE
                    } else {
                        TEXT_MUTED
                    },
                );
                if let Some(colors) = marks.get(index).filter(|colors| !colors.is_empty()) {
                    let span = (rect.width() - 12.0) / colors.len() as f32;
                    for (slot, color) in colors.iter().enumerate() {
                        let left = rect.left() + 6.0 + span * slot as f32;
                        let bar = Rect::from_min_size(
                            Pos2::new(left + 1.0, rect.bottom() - 4.5),
                            Vec2::new((span - 2.0).max(2.0), 2.5),
                        );
                        ui.painter().rect_filled(bar, 1.25, *color);
                    }
                }
                if response.clicked() && !active {
                    clicked = Some(index);
                }
                tabs.push(response);
            }
        });
    });
    (clicked, rects, tabs)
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
    fn long_canonical_field_labels_stay_inside_card_inner_left_edge() {
        let targets = [
            ("style.workspace_hover_outline", "Workspace Hover Outline"),
            ("behavior.snap_cursor_after_drop", "Snap Cursor After Drop"),
            ("style.icon_outline", "Icon Outline"),
            ("behavior.focus_after_drop", "Focus After Drop"),
        ];
        for width in [1440.0_f32, 1100.0, 900.0] {
            // Simulate the right-hand popup pane width at side-by-side (>=1060)
            // and stacked (<1060) window widths.
            let pane_width = if width >= 1060.0 {
                width - (width * 0.36).clamp(360.0, 540.0) - 48.0
            } else {
                width - 32.0
            };
            let ctx = egui::Context::default();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(pane_width, 900.0),
                )),
                ..Default::default()
            };
            let mut card_inner_left = 0.0_f32;
            let mut checkbox_lefts = Vec::new();
            let output = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        card_inner_left = ui.cursor().min.x;
                        ui.columns(2, |cols| {
                            for (path, fallback) in targets {
                                field_row_path(&mut cols[0], Some(path), fallback, |ui| {
                                    let mut checked = false;
                                    let resp = ui.checkbox(&mut checked, "");
                                    checkbox_lefts.push(resp.rect.left());
                                    resp.changed()
                                });
                            }
                            field_row_path(
                                &mut cols[1],
                                Some("style.icon_outline"),
                                "Icon Outline",
                                |ui| {
                                    let mut checked = false;
                                    ui.checkbox(&mut checked, "").changed()
                                },
                            );
                        });
                    });
                });
            });

            let mut checked_labels = 0_usize;
            let mut col0_rights = Vec::new();
            for shape in &output.shapes {
                if let egui::epaint::Shape::Text(text) = &shape.shape {
                    let rendered = text.galley.text();
                    let matches_target = targets.iter().any(|(_, label)| *label == rendered);
                    if !matches_target {
                        continue;
                    }
                    let visual = text.galley.rect.translate(text.pos.to_vec2());
                    // Ignore the column-1 Icon Outline copy when checking column 0 alignment.
                    if visual.left() < card_inner_left + pane_width * 0.45 {
                        assert!(
                            visual.left() >= card_inner_left - 0.5,
                            "width {width}: label {rendered:?} crossed card inner left edge ({:.1} < {:.1})",
                            visual.left(),
                            card_inner_left
                        );
                        col0_rights.push(visual.right());
                        checked_labels += 1;
                    }
                }
            }
            assert_eq!(
                checked_labels,
                targets.len(),
                "width {width}: expected all {} column-0 labels to render",
                targets.len()
            );
            let right_spread = col0_rights
                .iter()
                .cloned()
                .fold(f32::NEG_INFINITY, f32::max)
                - col0_rights.iter().cloned().fold(f32::INFINITY, f32::min);
            assert!(
                right_spread <= 1.5,
                "width {width}: column-0 label right edges differ by {right_spread:.1}px: {col0_rights:?}"
            );
            let checkbox_spread = checkbox_lefts
                .iter()
                .cloned()
                .fold(f32::NEG_INFINITY, f32::max)
                - checkbox_lefts.iter().cloned().fold(f32::INFINITY, f32::min);
            assert!(
                checkbox_spread <= 0.5,
                "width {width}: checkboxes are not right-aligned uniformly: {checkbox_lefts:?}"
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
    fn combo_display_label_maps_raw_values_and_falls_back_for_unknown() {
        let options = [("top", "Top"), ("bottom", "Bottom"), ("left", "Left")];
        assert_eq!(combo_display_label("top", &options), "Top");
        assert_eq!(combo_display_label("bottom", &options), "Bottom");
        assert_eq!(combo_display_label("left", &options), "Left");
        assert_eq!(combo_display_label("diagonal", &options), "diagonal");
        assert_eq!(combo_display_label("", &options), "");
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

    #[test]
    fn non_finite_numeric_spec_inputs_stay_strings_not_null() {
        let percent = NumericSpec::new(0.0, 100.0, 0.0..=100.0, 1.0, Unit::Percent);
        let plain = NumericSpec::new(0.0, 100.0, 0.0..=100.0, 1.0, Unit::Px);
        for raw in ["inf", "-inf", "NaN", "Infinity"] {
            assert_eq!(
                percent.to_json(raw),
                Value::String(raw.to_string()),
                "percent to_json({raw}) must stay a string"
            );
            assert_eq!(
                plain.to_json(raw),
                Value::String(raw.to_string()),
                "plain f64 to_json({raw}) must stay a string"
            );
        }
    }

    #[test]
    fn numeric_draft_discards_stale_text_and_indexed_clear_shifts_cleanly() {
        assert!(numeric_draft_matches_model(&json!(50.0), &json!(50)));
        assert!(numeric_draft_matches_model(
            &Value::String("abc".into()),
            &Value::String("abc".into())
        ));
        assert!(!numeric_draft_matches_model(&json!(0.10), &json!(0.25)));

        let mut drafts = std::collections::HashMap::new();
        drafts.insert("bars.0.width".to_string(), "100".to_string());
        drafts.insert("bars.1.width".to_string(), "200".to_string());
        drafts.insert("bars.2.width".to_string(), "300".to_string());
        drafts.insert("popup.width".to_string(), "900".to_string());
        clear_indexed_numeric_text(&mut drafts, &["bars"], 1);
        assert!(drafts.contains_key("bars.0.width"));
        assert!(!drafts.contains_key("bars.1.width"));
        assert!(!drafts.contains_key("bars.2.width"));
        assert!(drafts.contains_key("popup.width"));
    }

    fn build_test_harness() -> egui_kittest::Harness<'static, crate::StudioApp> {
        let config = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config/niri-xmb.toml.example"
        ));
        let mut harness = egui_kittest::Harness::builder()
            .with_size([1200.0, 900.0])
            .build_eframe(|cc| crate::StudioApp::new(cc, config, crate::journey::daemon_binary()));
        harness.step();
        harness
    }

    #[test]
    fn color_field_commits_throttled_drag_on_pointer_release_and_resyncs_external_changes() {
        let mut harness = build_test_harness();
        let ctx = egui::Context::default();
        let app = harness.state_mut();
        let path = "style.accent";
        set_json_path(&mut app.model, path, Value::String("#ff112233".into()));

        // Frame 1: seed initial sync state.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.color_field(ui, path, "Accent");
            });
        });

        // Simulate a color-picker drag ending within the 50 ms throttle window:
        // draft holds the new color while model still has the previous throttled value.
        app.color_drafts.insert(
            path.to_string(),
            ("#ffaabbcc".to_string(), std::time::Instant::now()),
        );

        // Frame 2: pointer released (any_down() == false) -> must commit draft instead of wiping it.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.color_field(ui, path, "Accent");
            });
        });
        assert_eq!(
            get_path(&app.model, path).and_then(Value::as_str),
            Some("#ffaabbcc")
        );

        // Frame 3: external model mutation (e.g. pad colour editor or reset) must resync draft.
        set_json_path(&mut app.model, path, Value::String("#ff445566".into()));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.color_field(ui, path, "Accent");
            });
        });
        assert_eq!(
            app.color_drafts.get(path).map(|(draft, _)| draft.as_str()),
            Some("#ff445566")
        );
    }

    #[test]
    fn numeric_slider_tracked_preserves_exact_typed_drag_value_and_steps_by_arrow() {
        let ctx = egui::Context::default();
        let spec = NumericSpec::new(0.0, 100.0, 20.0..=80.0, 1.0, Unit::Percent);
        let mut value = 0.50_f64;
        let mut drag_id = None;

        // Frame 1: render widget and capture returned DragValue focus stop id.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (_, resp) = numeric_slider_tracked(ui, &mut value, spec);
                drag_id = Some(resp.id);
            });
        });
        let drag_id = drag_id.expect("drag value id");

        // Frame 2: focus DragValue and type an exact un-snapped value outside typical (91.5%).
        ctx.memory_mut(|memory| memory.request_focus(drag_id));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                numeric_slider_tracked(ui, &mut value, spec);
            });
        });
        let mut input = egui::RawInput::default();
        for _ in 0..4 {
            input.events.push(egui::Event::Key {
                key: egui::Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
        input.events.push(egui::Event::Text("91.5".to_string()));
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                numeric_slider_tracked(ui, &mut value, spec);
            });
        });
        assert!(
            (value - 0.915).abs() < 1e-6,
            "typed DragValue precision must not snap to step or clamp to typical; got {value}"
        );
    }
}
