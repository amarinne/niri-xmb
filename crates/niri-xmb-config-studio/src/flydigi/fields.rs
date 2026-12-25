//! Shared field rows for the FlyDigi page.
//!
//! Every numeric box goes through the studio's `numeric_slider` so it shows a
//! unit and right-aligns its digits. Fields whose physical scale is not
//! documented use the byte unit (`/255`) and say so once in their card; the
//! editor never invents Hz, percent or a preset name.

use crate::flydigi::labels::turbo_type_name;
use crate::flydigi::{ContentStops, t};
use crate::widgets::{
    NumericSpec, Unit, collapsible_frame, combo_arrow_step, field_row_path, field_row_tracked,
    input_width, numeric_slider_tracked,
};
use crate::{BORDER, FIELD_BG, TEXT_DIM, TEXT_MUTED};
use eframe::egui;
use egui::{ComboBox, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use niri_xmb::flydigi::config::{JOY_TARGETS, KEY_NAMES, KeyTarget};

/// A stored byte with no documented physical unit.
pub(crate) const BYTE_SPEC: NumericSpec<u64> =
    NumericSpec::new(0, 255, 0.0..=255.0, 1.0, Unit::Raw);

/// Turbo burst stores a byte; zero disables it.
pub(crate) const RATE_SPEC: NumericSpec<u64> = NumericSpec::new(1, 255, 1.0..=30.0, 1.0, Unit::Raw);

/// Largest 10 ms macro delay representable in `u16`.
pub(crate) const MS_MAX: u16 = u16::MAX / 10 * 10;

/// Macro delay. The profile stores 10 ms units, so the editor steps by 10.
pub(crate) const MS_SPEC: NumericSpec<u64> =
    NumericSpec::new(0, MS_MAX as u64, 0.0..=1000.0, 10.0, Unit::Ms);

/// RGB and brightness bytes; the slider spans the Space Station editor's
/// common 0-100 range while the box still accepts the full byte.
pub(crate) const LEVEL_SPEC: NumericSpec<u64> =
    NumericSpec::new(0, 255, 0.0..=100.0, 1.0, Unit::Raw);

/// Record one FlyDigi widget stop for the Content region, in build
/// order. Builders take the stop list instead of the page: their value
/// borrows already hold `config`, so `&mut Page` would not compile.
pub(crate) fn note_stop(stops: &mut ContentStops, response: &egui::Response) {
    stops.push((response.id, response.rect));
    if response.changed() || response.clicked() {
        mark_edit(&response.ctx);
    }
}

pub(crate) fn byte_row(stops: &mut ContentStops, ui: &mut Ui, label: &str, value: &mut u8) -> bool {
    byte_row_spec(stops, ui, label, value, BYTE_SPEC)
}

pub(crate) fn byte_row_spec(
    stops: &mut ContentStops,
    ui: &mut Ui,
    label: &str,
    value: &mut u8,
    spec: NumericSpec<u64>,
) -> bool {
    let mut wide = u64::from(*value);
    let (changed, slider) = field_row_tracked(ui, None, label, |ui| {
        numeric_slider_tracked(ui, &mut wide, spec)
    });
    note_stop(stops, &slider);
    if changed {
        *value = wide.min(u64::from(u8::MAX)) as u8;
        mark_edit(ui.ctx());
    }
    changed
}

const COLOR_DRAG_THROTTLE: std::time::Duration = std::time::Duration::from_millis(50);

#[derive(Clone, Copy)]
struct ColorPickerDraft {
    value: [u8; 3],
    last_committed: [u8; 3],
    last_commit: std::time::Instant,
    pending: bool,
}

#[derive(Clone)]
struct HexTextDraft {
    text: String,
    last_rgb: [u8; 3],
}

pub(crate) fn format_rgb_hex(rgb: [u8; 3]) -> String {
    format!("{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

pub(crate) fn parse_rgb_hex(raw: &str) -> Option<[u8; 3]> {
    let trimmed = raw.trim().trim_start_matches('#');
    if trimmed.len() != 6 || !trimmed.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&trimmed[0..2], 16).ok()?;
    let g = u8::from_str_radix(&trimmed[2..4], 16).ok()?;
    let b = u8::from_str_radix(&trimmed[4..6], 16).ok()?;
    Some([r, g, b])
}

fn should_commit_picker(
    pending: bool,
    pointer_down: bool,
    last_commit: std::time::Instant,
    now: std::time::Instant,
) -> bool {
    pending && (!pointer_down || now.saturating_duration_since(last_commit) >= COLOR_DRAG_THROTTLE)
}

/// Colour picker throttled to 50 ms during drags or immediately on pointer
/// release (`UX-R-018`). Returns the swatch response and whether `rgb` was
/// committed this frame.
pub(crate) fn throttled_color_picker(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    rgb: &mut [u8; 3],
) -> (egui::Response, bool) {
    let draft_id = egui::Id::new(("flydigi-color-draft", id));
    let now = std::time::Instant::now();
    let mut draft = ui
        .ctx()
        .data(|data| data.get_temp::<ColorPickerDraft>(draft_id))
        .unwrap_or(ColorPickerDraft {
            value: *rgb,
            last_committed: *rgb,
            last_commit: now,
            pending: false,
        });
    if !draft.pending && draft.last_committed != *rgb {
        draft.value = *rgb;
        draft.last_committed = *rgb;
    }
    let picker = ui.color_edit_button_srgb(&mut draft.value);
    if picker.changed() {
        draft.pending = true;
    }
    let pointer_down = ui.input(|input| input.pointer.any_down());
    let mut committed = false;
    if should_commit_picker(draft.pending, pointer_down, draft.last_commit, now) {
        if *rgb != draft.value {
            *rgb = draft.value;
            committed = true;
            mark_edit(ui.ctx());
        }
        draft.last_committed = draft.value;
        draft.last_commit = now;
        draft.pending = false;
    } else if draft.pending {
        let elapsed = now.saturating_duration_since(draft.last_commit);
        ui.ctx()
            .request_repaint_after(COLOR_DRAG_THROTTLE.saturating_sub(elapsed));
    }
    ui.ctx().data_mut(|data| data.insert_temp(draft_id, draft));
    (picker, committed)
}

/// Inline hex `TextEdit` (OSK/keyboard operable) plus throttled colour swatch.
/// Records the text box as the single Content stop so pad Confirm opens the
/// on-screen keyboard instead of egui's pointer-only HSV popup.
pub(crate) fn rgb_controls(
    stops: &mut ContentStops,
    ui: &mut Ui,
    id: impl std::hash::Hash + Copy,
    tip_key: Option<&str>,
    rgb: &mut [u8; 3],
) -> bool {
    let text_id = egui::Id::new(("flydigi-hex-draft", id));
    let mut draft = ui
        .ctx()
        .data(|data| data.get_temp::<HexTextDraft>(text_id))
        .unwrap_or_else(|| HexTextDraft {
            text: format_rgb_hex(*rgb),
            last_rgb: *rgb,
        });
    if draft.last_rgb != *rgb {
        draft.text = format_rgb_hex(*rgb);
        draft.last_rgb = *rgb;
    }
    let width = (ui.available_width() - 56.0).clamp(64.0, 96.0);
    let hex_box = ui.add(
        egui::TextEdit::singleline(&mut draft.text)
            .id_salt(("flydigi-hex-input", id))
            .desired_width(width),
    );
    crate::focus::mark_local_text(ui, hex_box.id);
    let mut committed = false;
    let mut invalid = false;
    if hex_box.changed() {
        if let Some(parsed) = parse_rgb_hex(&draft.text) {
            if *rgb != parsed {
                *rgb = parsed;
                committed = true;
                mark_edit(ui.ctx());
            }
            draft.last_rgb = parsed;
        } else {
            invalid = true;
        }
    } else if parse_rgb_hex(&draft.text).is_none() {
        if hex_box.has_focus() {
            invalid = true;
        } else {
            draft.text = format_rgb_hex(*rgb);
            draft.last_rgb = *rgb;
        }
    }
    let (picker, picker_committed) = throttled_color_picker(ui, id, rgb);
    if let Some(key) = tip_key {
        let _ = crate::flydigi::with_tip(picker, key);
    }
    if picker_committed {
        draft.text = format_rgb_hex(*rgb);
        draft.last_rgb = *rgb;
        committed = true;
    }
    if invalid {
        crate::widgets::warn_hover(ui, hex_box.rect, "Enter 6 hex digits (RRGGBB)");
    }
    ui.ctx().data_mut(|data| data.insert_temp(text_id, draft));
    stops.push((hex_box.id, hex_box.rect));
    committed
}

/// Colour row with a controller-operable hex text box (`FieldKind::Text` -> OSK
/// on pad Confirm) beside a throttled pointer swatch.
pub(crate) fn rgb_row(
    stops: &mut ContentStops,
    ui: &mut Ui,
    id: impl std::hash::Hash + Copy,
    label: &str,
    rgb: &mut [u8; 3],
) -> bool {
    rgb_row_with_tip(stops, ui, id, label, None, rgb)
}

pub(crate) fn rgb_row_with_tip(
    stops: &mut ContentStops,
    ui: &mut Ui,
    id: impl std::hash::Hash + Copy,
    label: &str,
    tip_key: Option<&str>,
    rgb: &mut [u8; 3],
) -> bool {
    field_row_path(ui, tip_key, label, |ui| {
        rgb_controls(stops, ui, id, tip_key, rgb)
    })
}

pub(crate) fn ms_row(stops: &mut ContentStops, ui: &mut Ui, label: &str, value: &mut u16) -> bool {
    let mut wide = u64::from(*value);
    let (changed, slider) = field_row_tracked(ui, None, label, |ui| {
        numeric_slider_tracked(ui, &mut wide, MS_SPEC)
    });
    note_stop(stops, &slider);
    if changed {
        *value = wide.min(u64::from(MS_MAX)) as u16;
        mark_edit(ui.ctx());
    }
    changed
}

pub(crate) fn switch_row(
    stops: &mut ContentStops,
    ui: &mut Ui,
    label: &str,
    value: &mut bool,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(11.0).color(TEXT_MUTED));
        let check = ui.checkbox(value, "");
        note_stop(stops, &check);
        changed = check.changed();
    });
    if changed {
        mark_edit(ui.ctx());
    }
    changed
}

/// Physical-key picker used by motion and macro fields.
pub(crate) fn key_combo(
    stops: &mut ContentStops,
    ui: &mut Ui,
    id: impl std::hash::Hash + Clone,
    value: &mut u8,
) -> bool {
    let mut changed = false;
    // Arrow cycle over the key table, like the popup rows.
    let step = combo_arrow_step(ui, id.clone());
    if step != 0 && !KEY_NAMES.is_empty() {
        let len = KEY_NAMES.len() as isize;
        let at = usize::from(*value);
        let position = if at < KEY_NAMES.len() {
            at as isize
        } else if step > 0 {
            -1
        } else {
            0
        };
        let next = (position + step as isize).rem_euclid(len) as usize;
        if next as u8 != *value {
            *value = next as u8;
            changed = true;
        }
    }
    let current = crate::flydigi::labels::key_name(*value);
    let menu = ComboBox::from_id_salt(id)
        .width(input_width(ui).clamp(80.0, 170.0))
        .selected_text(current)
        .show_ui(ui, |ui| {
            for index in 0..KEY_NAMES.len() {
                let option = index as u8;
                if ui
                    .selectable_label(*value == option, crate::flydigi::labels::key_name(option))
                    .clicked()
                    && *value != option
                {
                    *value = option;
                    changed = true;
                }
            }
        });
    note_stop(stops, &menu.response);
    if changed {
        mark_edit(ui.ctx());
    }
    changed
}

pub(crate) fn key_combo_row(
    stops: &mut ContentStops,
    ui: &mut Ui,
    id: impl std::hash::Hash + Clone,
    label: &str,
    value: &mut u8,
) -> bool {
    // The row helper owns the only `Response` the row builds, so the
    // combo records itself and the row stays a plain wrapper.
    field_row_path(ui, None, label, |ui| key_combo(stops, ui, id, value))
}

/// Mapping target picker. Options are grouped by target kind and use readable
/// names; an unknown stored id stays selectable so opening the menu cannot
/// silently replace it.
pub(crate) fn target_combo(
    stops: &mut ContentStops,
    ui: &mut Ui,
    index: usize,
    target: &mut KeyTarget,
) -> bool {
    let mut changed = false;
    let current = *target;
    // Arrow cycle over the popup order: the two mappings, the stored
    // unknown id when present, every button, then the joystick targets.
    let step = combo_arrow_step(ui, ("flydigi-target", index));
    if step != 0 {
        let mut options = vec![KeyTarget::Identity, KeyTarget::KeyboardMouse];
        if matches!(current, KeyTarget::Macro | KeyTarget::Unknown(_)) {
            options.push(current);
        }
        options.extend(
            KEY_NAMES
                .iter()
                .enumerate()
                .map(|(id, _)| KeyTarget::Button(id as u8)),
        );
        options.extend(JOY_TARGETS.iter().map(|(id, _)| KeyTarget::Joy(*id)));
        let position = options
            .iter()
            .position(|option| *option == current)
            .map_or(if step > 0 { -1 } else { 0 }, |at| at as isize);
        let next = options[(position + step as isize).rem_euclid(options.len() as isize) as usize];
        if next != current {
            *target = next;
            changed = true;
        }
    }
    let current = *target;
    let menu = ComboBox::from_id_salt(("flydigi-target", index))
        .width(132.0)
        .selected_text(crate::flydigi::labels::target_label(current))
        .show_ui(ui, |ui| {
            ui.label(
                RichText::new(t("ui.flydigi.group_mapping", "Mapping"))
                    .size(9.5)
                    .color(TEXT_DIM),
            );
            for option in [KeyTarget::Identity, KeyTarget::KeyboardMouse] {
                if ui
                    .selectable_label(
                        current == option,
                        crate::flydigi::labels::target_label(option),
                    )
                    .clicked()
                    && current != option
                {
                    *target = option;
                    changed = true;
                }
            }
            if matches!(current, KeyTarget::Macro | KeyTarget::Unknown(_)) {
                let label = crate::flydigi::labels::target_label(current);
                if ui.selectable_label(true, label).clicked() {
                    // Already selected; keep the stored target available.
                }
            }
            ui.separator();
            ui.label(
                RichText::new(t("ui.flydigi.group_buttons", "Buttons"))
                    .size(9.5)
                    .color(TEXT_DIM),
            );
            for id in 0..KEY_NAMES.len() {
                let option = KeyTarget::Button(id as u8);
                if ui
                    .selectable_label(
                        *target == option,
                        crate::flydigi::labels::key_name(id as u8),
                    )
                    .clicked()
                    && *target != option
                {
                    *target = option;
                    changed = true;
                }
            }
            ui.separator();
            ui.label(
                RichText::new(t("ui.flydigi.group_joystick", "Joystick Targets"))
                    .size(9.5)
                    .color(TEXT_DIM),
            );
            for (id, name) in JOY_TARGETS {
                let option = KeyTarget::Joy(id);
                if ui
                    .selectable_label(*target == option, format!("Joystick {name}"))
                    .clicked()
                    && *target != option
                {
                    *target = option;
                    changed = true;
                }
            }
        });
    note_stop(stops, &menu.response);
    if changed {
        mark_edit(ui.ctx());
    }
    changed
}

/// Turbo type picker: type 1 is named after the tool that writes it, every
/// other stored value is shown as a numbered type.
pub(crate) fn turbo_type_combo(
    stops: &mut ContentStops,
    ui: &mut Ui,
    index: usize,
    value: &mut u8,
) -> bool {
    let mut changed = false;
    let current = *value;
    // Arrow cycle over the popup order before the menu renders.
    let step = combo_arrow_step(ui, ("flydigi-turbo-type", index));
    if step != 0 {
        const OPTIONS: [u8; 3] = [1, 0, 2];
        let position = OPTIONS
            .iter()
            .position(|option| *option == current)
            .map_or(if step > 0 { -1 } else { 0 }, |at| at as isize);
        let next = OPTIONS[(position + step as isize).rem_euclid(3) as usize];
        if next != current {
            *value = next;
            changed = true;
        }
    }
    let current = *value;
    let menu = ComboBox::from_id_salt(("flydigi-turbo-type", index))
        .width(178.0)
        .selected_text(turbo_type_name(current))
        .show_ui(ui, |ui| {
            for option in [1_u8, 0, 2] {
                if ui
                    .selectable_label(current == option, turbo_type_name(option))
                    .clicked()
                    && current != option
                {
                    *value = option;
                    changed = true;
                }
            }
            if !matches!(current, 0..=2) {
                ui.label(
                    RichText::new(format!(
                        "{}: {}",
                        t("ui.flydigi.stored_value", "Stored"),
                        turbo_type_name(current)
                    ))
                    .size(9.5)
                    .color(TEXT_DIM),
                );
            }
        });
    note_stop(stops, &menu.response);
    if changed {
        mark_edit(ui.ctx());
    }
    changed
}

/// Nested "Advanced" block for stored bytes and firmware values whose meaning
/// is not documented. It uses the shared painted chevron like every card.
pub(crate) fn advanced<R: Default>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let frame = egui::Frame::new()
        .fill(FIELD_BG)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(8));
    crate::widgets::collapse_unless_set(ui, id);
    collapsible_frame(ui, frame, id, t("ui.flydigi.advanced", "Advanced"), add)
}

/// Response curve painted from its stored samples. The horizontal axis is the
/// sample index, the vertical axis the stored 0-255 output. The `selected`
/// sample gets a ring.
pub(crate) fn curve_preview(ui: &mut Ui, points: &[u8], selected: usize) {
    let width = ui.available_width().min(330.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 96.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        5.0,
        FIELD_BG,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let plot = rect.shrink2(Vec2::new(10.0, 9.0));
    for step in 1..4 {
        let x = plot.left() + plot.width() * step as f32 / 4.0;
        let y = plot.top() + plot.height() * step as f32 / 4.0;
        let stroke = Stroke::new(1.0_f32, BORDER);
        painter.line_segment(
            [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
            stroke,
        );
        painter.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            stroke,
        );
    }
    painter.line_segment(
        [plot.left_bottom(), plot.right_top()],
        Stroke::new(1.0_f32, TEXT_DIM),
    );
    paint_curve(&painter, plot, points, selected);
    painter.text(
        plot.left_bottom() + Vec2::new(3.0, -2.0),
        egui::Align2::LEFT_BOTTOM,
        "0",
        egui::FontId::proportional(9.0),
        TEXT_DIM,
    );
    painter.text(
        plot.right_top() + Vec2::new(-3.0, 2.0),
        egui::Align2::RIGHT_TOP,
        "255",
        egui::FontId::proportional(9.0),
        TEXT_DIM,
    );
}

fn paint_curve(painter: &Painter, plot: Rect, points: &[u8], selected: usize) {
    if points.len() < 2 {
        return;
    }
    let mapped = points
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = plot.left() + plot.width() * index as f32 / (points.len() - 1) as f32;
            let y = plot.bottom() - plot.height() * f32::from(*value) / 255.0;
            Pos2::new(x, y)
        })
        .collect::<Vec<_>>();
    painter.add(egui::Shape::line(
        mapped.clone(),
        Stroke::new(1.8_f32, crate::ACCENT),
    ));
    for (index, point) in mapped.into_iter().enumerate() {
        painter.circle_filled(point, 2.2, crate::ACCENT);
        if index == selected {
            painter.circle_stroke(point, 5.0, Stroke::new(1.5_f32, crate::TEXT));
        }
    }
}

/// Widget mutations invalidate derived profile work once at the frame boundary.
pub(super) fn mark_edit(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("flydigi-edited"), true));
}

pub(super) fn take_edits(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| data.remove_temp::<bool>(egui::Id::new("flydigi-edited")))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_hex_parsing_handles_valid_invalid_and_utf8() {
        assert_eq!(parse_rgb_hex("00ff80"), Some([0, 255, 128]));
        assert_eq!(parse_rgb_hex("#102030"), Some([16, 32, 48]));
        assert_eq!(parse_rgb_hex("12345"), None);
        assert_eq!(parse_rgb_hex("zzzzzz"), None);
        assert_eq!(parse_rgb_hex("车手"), None);
        assert_eq!(format_rgb_hex([16, 32, 48]), "102030");
    }

    #[test]
    fn color_picker_throttle_commits_at_50ms_or_on_release() {
        let base = std::time::Instant::now();
        assert!(!should_commit_picker(false, false, base, base));
        assert!(
            !should_commit_picker(
                true,
                true,
                base,
                base + std::time::Duration::from_millis(20)
            ),
            "drag inside 50 ms window must stay buffered"
        );
        assert!(
            should_commit_picker(
                true,
                true,
                base,
                base + std::time::Duration::from_millis(50)
            ),
            "drag past 50 ms commits"
        );
        assert!(
            should_commit_picker(
                true,
                false,
                base,
                base + std::time::Duration::from_millis(5)
            ),
            "pointer release commits pending draft immediately"
        );
    }

    #[test]
    fn macro_delay_spec_caps_at_exact_10ms_u16_multiple() {
        assert_eq!(MS_MAX, 65530);
        assert_eq!(*MS_SPEC.display_range().end(), 65530.0);
        assert_eq!(MS_MAX % 10, 0);
    }
}
