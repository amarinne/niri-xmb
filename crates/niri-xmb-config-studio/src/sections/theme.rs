//! Theme and colors page body plus theme file discovery and creation.

use crate::model::{expand_home, get_path, map_len, set_json_path};
use crate::style::{ACCENT, BORDER, FIELD_BG, TEXT_HIGHLIGHT, TEXT_MUTED, with_alpha};
use crate::widgets::{
    NumericSpec, SectionId, Unit, combo_arrow_step, field_row_path, input_width, label_galley,
    responsive_group_columns_min, responsive_table, section_card_keyed, stable_label_width,
};
use crate::{ActionErrorKind, StudioApp, i18n, mini_heading, tt};
use eframe::egui;
use egui::{Align, ComboBox, FontId, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use niri_xmb::config::{
    Config, STYLE_FONT_SIZE_MAX, STYLE_ICON_SIZE_MAX, STYLE_LENGTH_MAX, slider_typical,
};
use serde_json::Value;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const PANEL_COLORS_FLAT: &[(&str, &str)] = &[
    ("style.background", "Background"),
    ("style.border", "Border"),
    ("style.shadow", "Shadow"),
    ("style.floating_backing", "Floating Backing"),
];
const PANEL_COLORS_GRADIENT: &[(&str, &str)] = &[
    ("style.background", "Background"),
    ("style.background_end", "Background End"),
    ("style.border", "Border"),
    ("style.shadow", "Shadow"),
    ("style.floating_backing", "Floating Backing"),
];
const PANEL_BACKGROUND_ANGLE: NumericSpec<f64> = NumericSpec::new(
    0.0,
    360.0,
    slider_typical::STYLE_BACKGROUND_ANGLE,
    1.0,
    Unit::Deg,
);
const PANEL_NUMBERS: &[(&str, &str, NumericSpec<f64>)] = &[
    (
        "style.panel_radius",
        "Panel Radius",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_PANEL_RADIUS,
            0.5,
            Unit::Px,
        ),
    ),
    (
        "style.border_width",
        "Border Width",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_BORDER_WIDTH,
            0.1,
            Unit::Px,
        ),
    ),
    (
        "style.panel_padding",
        "Panel Padding",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_PANEL_PADDING,
            0.5,
            Unit::Px,
        ),
    ),
    (
        "style.shadow_offset",
        "Shadow Offset",
        NumericSpec::new(
            -(STYLE_LENGTH_MAX as f64),
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_SHADOW_OFFSET,
            0.5,
            Unit::Px,
        ),
    ),
    (
        "style.shadow_spread",
        "Shadow Spread",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_SHADOW_SPREAD,
            0.5,
            Unit::Px,
        ),
    ),
    (
        "style.dim_alpha",
        "Dim Alpha",
        NumericSpec::new(
            0.0,
            100.0,
            slider_typical::STYLE_DIM_ALPHA,
            1.0,
            Unit::Percent,
        ),
    ),
];
const HOVER_COLORS: &[(&str, &str)] = &[("style.surface_hover", "Surface Hover")];
const ITEM_COLORS: &[(&str, &str)] = &[
    ("style.accent", "Accent"),
    ("style.selection_border", "Selection Border"),
    ("style.border_soft", "Soft Border"),
];
const BAR_STYLE_COLORS: &[(&str, &str)] = &[("style.surface", "Surface")];
const BAR_STYLE_NUMBERS: &[(&str, &str, NumericSpec<f64>)] = &[(
    "style.gap",
    "Gap",
    NumericSpec::new(
        0.0,
        STYLE_LENGTH_MAX as f64,
        slider_typical::STYLE_GAP,
        0.5,
        Unit::Px,
    ),
)];
const ITEM_NUMBERS: &[(&str, &str, NumericSpec<f64>)] = &[
    (
        "style.radius",
        "Small Radius",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_RADIUS,
            0.5,
            Unit::Px,
        ),
    ),
    (
        "style.empty_dot_radius",
        "Empty Dot Radius",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_EMPTY_DOT_RADIUS,
            0.5,
            Unit::Px,
        ),
    ),
];
const ITEM_SIZES: &[(&str, &str, NumericSpec<u64>)] = &[
    (
        "style.icon_size",
        "Icon Size",
        NumericSpec::new(
            1,
            STYLE_ICON_SIZE_MAX as u64,
            slider_typical::STYLE_ICON_SIZE,
            1.0,
            Unit::Px,
        ),
    ),
    (
        "style.icon_size_focused",
        "Focused Icon Size",
        NumericSpec::new(
            1,
            STYLE_ICON_SIZE_MAX as u64,
            slider_typical::STYLE_ICON_SIZE_FOCUSED,
            1.0,
            Unit::Px,
        ),
    ),
];
const TEXT_COLORS: &[(&str, &str)] = &[("style.text", "Primary Text"), ("style.muted", "Muted")];
const TEXT_NUMBERS: &[(&str, &str, NumericSpec<f64>)] = &[
    (
        "style.label_font_size",
        "Label Font Size",
        NumericSpec::new(
            1.0,
            STYLE_FONT_SIZE_MAX as f64,
            slider_typical::STYLE_LABEL_FONT_SIZE,
            0.5,
            Unit::Px,
        ),
    ),
    (
        "style.title_font_size",
        "Title Font Size",
        NumericSpec::new(
            1.0,
            STYLE_FONT_SIZE_MAX as f64,
            slider_typical::STYLE_TITLE_FONT_SIZE,
            0.5,
            Unit::Px,
        ),
    ),
];
const LAYOUT_NUMBERS: &[(&str, &str, NumericSpec<f64>)] = &[
    (
        "style.canvas_gap",
        "Canvas Gap",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_CANVAS_GAP,
            0.5,
            Unit::Px,
        ),
    ),
    (
        "style.column_gap",
        "Column Gap",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_COLUMN_GAP,
            0.5,
            Unit::Px,
        ),
    ),
    (
        "style.stack_gap",
        "Stack Gap",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_STACK_GAP,
            0.5,
            Unit::Px,
        ),
    ),
    (
        "style.row_gap",
        "Row Gap",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_ROW_GAP,
            0.5,
            Unit::Px,
        ),
    ),
];
const URGENT_COLORS: &[(&str, &str)] = &[("style.urgent", "Color")];
const URGENT_RING_NUMBERS: &[(&str, &str, NumericSpec<f64>)] = &[
    (
        "style.urgent_ring_width",
        "Ring Width",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_URGENT_RING_WIDTH,
            0.1,
            Unit::Px,
        ),
    ),
    (
        "style.urgent_ring_padding",
        "Ring Padding",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_URGENT_RING_PADDING,
            0.1,
            Unit::Px,
        ),
    ),
];
const URGENT_GLOW_NUMBERS: &[(&str, &str, NumericSpec<f64>)] = &[
    (
        "style.urgent_glow_spread",
        "Glow Spread",
        NumericSpec::new(
            0.0,
            STYLE_LENGTH_MAX as f64,
            slider_typical::STYLE_URGENT_GLOW_SPREAD,
            0.1,
            Unit::Px,
        ),
    ),
    (
        "style.urgent_glow_alpha",
        "Glow Alpha",
        NumericSpec::new(
            0.0,
            100.0,
            slider_typical::STYLE_URGENT_GLOW_ALPHA,
            1.0,
            Unit::Percent,
        ),
    ),
];
const URGENT_BADGE_NUMBERS: &[(&str, &str, NumericSpec<f64>)] = &[(
    "style.urgent_badge_radius",
    "Badge Radius",
    NumericSpec::new(
        0.0,
        STYLE_LENGTH_MAX as f64,
        slider_typical::STYLE_URGENT_BADGE_RADIUS,
        0.1,
        Unit::Px,
    ),
)];
/// Two numeric rows (22 px) and their spacing (6 px), the tallest knobs a
/// mode shows at a narrow window.
const URGENT_KNOB_SLOT: f32 = 50.0;

impl StudioApp {
    pub(super) fn style_fields(&mut self, ui: &mut Ui) {
        section_card_keyed(ui, SectionId::PopupTheme.key(), "Theme", |ui| {
            self.theme_selector(ui);
        });
        section_card_keyed(ui, SectionId::PopupStylePanel.key(), "Panel", |ui| {
            self.background_mode_field(ui);
            let mode = get_path(&self.model, "style.background_mode")
                .and_then(Value::as_str)
                .unwrap_or("linear")
                .to_string();
            let (show_end, show_angle) = background_fields_visible(&mode);
            ui.add_space(4.0);
            self.style_colors(
                ui,
                if show_end {
                    PANEL_COLORS_GRADIENT
                } else {
                    PANEL_COLORS_FLAT
                },
            );
            ui.add_space(4.0);
            self.style_numbers(ui, PANEL_NUMBERS);
            ui.add_space(4.0);
            {
                let row_origin = ui.cursor().min;
                let label_width = stable_label_width(ui);
                self.bool_field(ui, "style.panel_bevel", "Panel Bevel");
                self.theme_owner_mark(
                    ui,
                    "style.panel_bevel",
                    "Panel Bevel",
                    row_origin,
                    label_width,
                );
            }
            if show_angle {
                ui.add_space(4.0);
                let row_origin = ui.cursor().min;
                let label_width = stable_label_width(ui);
                self.numeric_field(
                    ui,
                    "style.background_angle",
                    "Background Angle",
                    PANEL_BACKGROUND_ANGLE,
                );
                self.theme_owner_mark(
                    ui,
                    "style.background_angle",
                    "Background Angle",
                    row_origin,
                    label_width,
                );
            }
        });
        section_card_keyed(ui, SectionId::PopupItems.key(), "Items / Selection", |ui| {
            mini_heading(ui, "Hover");
            responsive_group_columns_min(self, ui, 2, 2, 250.0, |app, ui, group| {
                let (path, label) = if group == 0 {
                    ("style.workspace_hover_outline", "Workspace Hover Outline")
                } else {
                    ("style.icon_outline", "Icon Outline")
                };
                let row_origin = ui.cursor().min;
                let label_width = stable_label_width(ui);
                app.bool_field(ui, path, label);
                app.theme_owner_mark(ui, path, label, row_origin, label_width);
            });
            ui.add_space(4.0);
            self.style_colors(ui, HOVER_COLORS);
            ui.add_space(8.0);
            mini_heading(ui, "Selection & Icons");
            self.style_colors(ui, ITEM_COLORS);
            ui.add_space(4.0);
            self.style_u64s(ui, ITEM_SIZES);
            ui.add_space(4.0);
            self.style_numbers(ui, ITEM_NUMBERS);
            ui.add_space(4.0);
            {
                let row_origin = ui.cursor().min;
                let label_width = stable_label_width(ui);
                self.bool_field(ui, "style.focus_rim", "Focus Rim");
                self.theme_owner_mark(ui, "style.focus_rim", "Focus Rim", row_origin, label_width);
            }
        });
        section_card_keyed(ui, SectionId::PopupText.key(), "Text", |ui| {
            self.style_colors(ui, TEXT_COLORS);
            ui.add_space(4.0);
            self.style_numbers(ui, TEXT_NUMBERS);
        });
        section_card_keyed(ui, SectionId::PopupLayout.key(), "Layout / Spacing", |ui| {
            self.style_numbers(ui, LAYOUT_NUMBERS);
        });
        section_card_keyed(ui, "ui.section.popup.bar-style", "Bar Style", |ui| {
            responsive_group_columns_min(self, ui, 2, 2, 300.0, |app, ui, group| {
                if group == 0 {
                    for &(path, label) in BAR_STYLE_COLORS {
                        let row_origin = ui.cursor().min;
                        let label_width = stable_label_width(ui);
                        app.color_field(ui, path, label);
                        app.theme_owner_mark(ui, path, label, row_origin, label_width);
                    }
                } else {
                    for &(path, label, spec) in BAR_STYLE_NUMBERS {
                        let row_origin = ui.cursor().min;
                        let label_width = stable_label_width(ui);
                        app.numeric_field(ui, path, label, spec);
                        app.theme_owner_mark(ui, path, label, row_origin, label_width);
                    }
                }
            });
        });
        section_card_keyed(ui, SectionId::PopupUrgent.key(), "Urgent", |ui| {
            self.style_colors(ui, URGENT_COLORS);
            let row_origin = ui.cursor().min;
            let label_width = stable_label_width(ui);
            self.segmented_field(
                ui,
                "style.urgent_indicator",
                "Indicator",
                &["none", "ring", "glow", "badge"],
            );
            self.theme_owner_mark(
                ui,
                "style.urgent_indicator",
                "Indicator",
                row_origin,
                label_width,
            );
            let numbers =
                match get_path(&self.model, "style.urgent_indicator").and_then(Value::as_str) {
                    Some("ring") => Some(URGENT_RING_NUMBERS),
                    Some("glow") => Some(URGENT_GLOW_NUMBERS),
                    Some("badge") => Some(URGENT_BADGE_NUMBERS),
                    _ => None,
                };
            // The knobs of the other modes stay out of the layout, so reserve
            // the tallest set for every mode: choosing one never changes the
            // card height, and egui never clamps the page offset under the
            // pointer (UX-R-002).
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                Vec2::new(width, URGENT_KNOB_SLOT),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_height(URGENT_KNOB_SLOT);
                    if let Some(numbers) = numbers {
                        self.style_numbers(ui, numbers);
                    }
                },
            );
        });
    }

    /// Visual ownership dot and hover cue on every style field that writes to
    /// the active theme file instead of the active config file. Takes no layout
    /// space.
    fn theme_owner_mark(
        &self,
        ui: &mut Ui,
        path: &str,
        fallback: &str,
        row_origin: Pos2,
        label_width: f32,
    ) {
        let Some(key) = path.strip_prefix(concat!("style", ".")) else {
            return;
        };
        let Some(theme) = &self.theme_file else {
            return;
        };
        if !theme.keys.contains(key) {
            return;
        }
        let label = i18n::label_for_path(path, fallback);
        let galley = label_galley(ui, label_width, label);
        let row_height = (galley.size().y + 2.0).max(22.0);
        let (first_width, first_center_y) = galley
            .rows
            .first()
            .map(|row| (row.size.x, row.rect().center().y))
            .unwrap_or((galley.size().x, galley.size().y * 0.5));
        let top_y = row_origin.y + (row_height - galley.size().y) * 0.5;
        let dot_x = (row_origin.x + label_width - first_width - 7.0).max(row_origin.x + 3.0);
        let center = Pos2::new(dot_x, top_y + first_center_y);
        ui.painter().circle_filled(center, 2.5, ACCENT);
        let tip = format!("Writes to {}", theme.label);
        let dot_rect = Rect::from_center_size(center, Vec2::splat(10.0));
        ui.interact(
            dot_rect,
            ui.id().with(("theme-owner-dot", path)),
            Sense::hover(),
        )
        .on_hover_text(&tip);
        if self.field_error(path).is_none()
            && let Some((_, rect)) = self.content_focus.last()
        {
            ui.interact(*rect, ui.id().with(("theme-owner", path)), Sense::hover())
                .on_hover_text(tip);
        }
    }

    fn style_colors(&mut self, ui: &mut Ui, fields: &[(&str, &str)]) {
        responsive_table(self, ui, 2, fields, |app, ui, &(path, label)| {
            let row_origin = ui.cursor().min;
            let label_width = stable_label_width(ui);
            app.color_field(ui, path, label);
            app.theme_owner_mark(ui, path, label, row_origin, label_width);
        });
    }

    fn style_numbers(&mut self, ui: &mut Ui, fields: &[(&str, &str, NumericSpec<f64>)]) {
        responsive_table(self, ui, 2, fields, |app, ui, &(path, label, spec)| {
            let row_origin = ui.cursor().min;
            let label_width = stable_label_width(ui);
            app.numeric_field(ui, path, label, spec);
            app.theme_owner_mark(ui, path, label, row_origin, label_width);
        });
    }

    fn style_u64s(&mut self, ui: &mut Ui, fields: &[(&str, &str, NumericSpec<u64>)]) {
        responsive_table(self, ui, 2, fields, |app, ui, &(path, label, spec)| {
            let row_origin = ui.cursor().min;
            let label_width = stable_label_width(ui);
            app.numeric_field(ui, path, label, spec);
            app.theme_owner_mark(ui, path, label, row_origin, label_width);
        });
    }

    fn background_mode_field(&mut self, ui: &mut Ui) {
        let mut mode = get_path(&self.model, "style.background_mode")
            .and_then(Value::as_str)
            .unwrap_or("linear")
            .to_string();
        let old = mode.clone();
        let row_origin = ui.cursor().min;
        let label_width = stable_label_width(ui);
        let slots = &mut self.content_focus;
        let changed = field_row_path(ui, Some("style.background_mode"), "Background Mode", |ui| {
            let mut changed = false;
            // Arrow cycle over the popup order before the menu renders.
            const OPTIONS: [&str; 3] = ["flat", "linear", "radial"];
            let step = combo_arrow_step(ui, "style.background_mode");
            if step != 0 {
                let position = OPTIONS
                    .iter()
                    .position(|option| *option == mode)
                    .map_or(if step > 0 { -1 } else { 0 }, |at| at as isize);
                let next = OPTIONS[(position + step as isize).rem_euclid(3) as usize];
                if next != mode {
                    mode = next.to_string();
                    changed = true;
                }
            }
            let menu = ComboBox::from_id_salt("style.background_mode")
                .width(input_width(ui).clamp(90.0, 280.0))
                .selected_text(fill_mode_label(&mode))
                .show_ui(ui, |ui| {
                    for option in OPTIONS {
                        changed |= ui
                            .selectable_value(
                                &mut mode,
                                option.to_string(),
                                fill_mode_label(option),
                            )
                            .changed();
                    }
                });
            slots.push((menu.response.id, menu.response.rect));
            changed
        });
        if changed || mode != old {
            set_json_path(
                &mut self.model,
                "style.background_mode",
                Value::String(mode),
            );
        }
        self.show_field_error(ui, "style.background_mode");
        self.theme_owner_mark(
            ui,
            "style.background_mode",
            "Background Mode",
            row_origin,
            label_width,
        );
    }

    /// Theme picker: one `Theme file` dropdown listing the themes beside the
    /// config plus `(none)`, and a `+` button that creates a new valid theme
    /// file and selects it. Style edits on this page are written to the
    /// selected theme file when it sets the key.
    fn theme_selector(&mut self, ui: &mut Ui) {
        let active_path = self.active_config_path().to_string();
        let candidates = theme_candidates(&active_path);
        let current = get_path(&self.model, "theme")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let normalized = normalize_theme_path(&current, &active_path);
        let mut selected = if current.trim().is_empty() {
            String::new()
        } else {
            candidates
                .iter()
                .find(|candidate| normalize_theme_path(candidate, &active_path) == normalized)
                .cloned()
                .unwrap_or_else(|| current.clone())
        };
        let old = selected.clone();
        // Popup order, shared by the menu and the arrow cycle: (none),
        // every discovered theme, then a missing selected file.
        let mut options = vec![String::new()];
        options.extend(candidates.iter().cloned());
        if !old.is_empty() && !candidates.contains(&old) {
            options.push(old.clone());
        }
        let slots = &mut self.content_focus;
        let mut create_clicked = false;
        field_row_path(ui, Some("theme"), "Theme File", |ui| {
            let mut changed = false;
            let step = combo_arrow_step(ui, "theme-selector");
            if step != 0 && !options.is_empty() {
                let position = options
                    .iter()
                    .position(|option| *option == selected)
                    .map_or(if step > 0 { -1 } else { 0 }, |at| at as isize);
                let next = options
                    [(position + step as isize).rem_euclid(options.len() as isize) as usize]
                    .clone();
                if next != selected {
                    selected = next;
                    changed = true;
                }
            }
            let button_label = i18n::label_for_key("ui.action.new_theme", "+ New Theme");
            let combo_width =
                (ui.available_width() - 112.0 - ui.spacing().item_spacing.x).clamp(90.0, 260.0);
            let menu = ComboBox::from_id_salt("theme-selector")
                .width(combo_width)
                .selected_text(if selected.is_empty() {
                    "None".to_string()
                } else {
                    theme_display_name(&selected).to_string()
                })
                .show_ui(ui, |ui| {
                    for option in &options {
                        let label = if option.is_empty() {
                            "None"
                        } else {
                            theme_display_name(option)
                        };
                        changed |= ui
                            .selectable_value(&mut selected, option.clone(), label)
                            .changed();
                    }
                });
            slots.push((menu.response.id, menu.response.rect));
            let new_theme = tt(ui.button(button_label), "ui.action.new_theme");
            slots.push((new_theme.id, new_theme.rect));
            crate::focus::mark_label(ui, new_theme.id, button_label);
            create_clicked = new_theme.clicked();
            changed
        });
        if selected != old {
            let next = (!selected.trim().is_empty()).then_some(selected);
            self.change_theme(next);
        }
        if create_clicked {
            match create_theme_file(&active_path, &self.model) {
                Some(path) => self.change_theme(Some(path)),
                None => {
                    self.set_action_error(
                        ActionErrorKind::Other,
                        "Could not create a theme file beside the config",
                    );
                }
            }
        }
        self.theme_ownership_strip(ui);
    }

    fn theme_ownership_pills(&self) -> (Option<(String, String)>, (String, String)) {
        let config_name = self.config_file_label();
        let config_hover = self.config_hover_path().to_string();
        match &self.theme_file {
            Some(theme) => {
                let owned = theme.keys.len();
                let total = map_len(&self.model["style"]);
                (
                    Some((
                        "Theme file".to_string(),
                        format!("Writes {owned} of {total} style keys to {}", theme.label),
                    )),
                    (format!("Other: {config_name}"), config_hover),
                )
            }
            None => (None, (format!("Saves to {config_name}"), config_hover)),
        }
    }

    fn theme_ownership_strip(&self, ui: &mut Ui) {
        ui.add_space(4.0);
        let label_width = stable_label_width(ui);
        let spacing = ui.spacing().item_spacing.x;
        let remaining = (ui.available_width() - label_width - spacing).max(64.0);
        let (theme_pill, config_pill) = self.theme_ownership_pills();
        ui.horizontal(|ui| {
            ui.allocate_exact_size(Vec2::new(label_width, 19.0), Sense::hover());
            ui.scope(|ui| {
                ui.set_max_width(remaining);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    if let Some((text, tip)) = theme_pill {
                        ownership_pill(ui, &text, true).on_hover_text(tip);
                    }
                    ownership_pill(ui, &config_pill.0, false).on_hover_text(config_pill.1);
                });
            });
        });
    }
}

fn ownership_pill(ui: &mut Ui, text: &str, accent: bool) -> egui::Response {
    let text_color = if accent { TEXT_HIGHLIGHT } else { TEXT_MUTED };
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_string(), FontId::proportional(10.5), text_color);
    let dot_space = if accent { 10.0 } else { 0.0 };
    let pad_x = 8.0;
    let size = Vec2::new(pad_x * 2.0 + dot_space + galley.size().x, 19.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let (fill, stroke) = if accent {
        (
            with_alpha(ACCENT, 26),
            Stroke::new(1.0_f32, with_alpha(ACCENT, 120)),
        )
    } else {
        (FIELD_BG, Stroke::new(1.0_f32, BORDER))
    };
    ui.painter()
        .rect(rect, 9.5, fill, stroke, StrokeKind::Inside);
    let mut x = rect.left() + pad_x;
    if accent {
        ui.painter()
            .circle_filled(Pos2::new(x + 2.5, rect.center().y), 2.5, ACCENT);
        x += dot_space;
    }
    ui.painter().galley(
        Pos2::new(x, rect.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
    response
}

fn fill_mode_label(mode: &str) -> &'static str {
    match mode {
        "flat" => "Flat",
        "radial" => "Radial",
        _ => "Linear",
    }
}

fn background_fields_visible(mode: &str) -> (bool, bool) {
    (mode != "flat", mode == "linear")
}

/// Directory containing the config file, with `~` expanded.
fn theme_config_dir(config_path: &str) -> PathBuf {
    let expanded = expand_home(config_path.trim());
    expanded
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Collapse an absolute path under `$HOME` back to `~/...`, matching the
/// stored theme style.
fn collapse_home(path: &Path) -> String {
    if let Some(home) = env::var_os("HOME") {
        let home = PathBuf::from(home);
        if let Ok(rest) = path.strip_prefix(&home) {
            return format!("~/{}", rest.display());
        }
    }
    path.display().to_string()
}

/// Resolve a stored theme value the same way the daemon does: `~/` against
/// `$HOME`, absolute as-is, relative against the config directory.
fn normalize_theme_path(value: &str, config_path: &str) -> PathBuf {
    let expanded = expand_home(value.trim());
    if expanded.is_absolute() {
        expanded
    } else {
        theme_config_dir(config_path).join(expanded)
    }
}

fn theme_display_name(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

/// Theme files beside the config (`themes/*.toml` and `*.toml`, excluding
/// the config itself), collapsed to `~/...` and sorted. Only existing files
/// are ever offered, so the dropdown can never select an invalid path.
fn theme_candidates(config_path: &str) -> Vec<String> {
    let dir = theme_config_dir(config_path);
    let config_file = expand_home(config_path.trim())
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string();
    let mut candidates = Vec::new();
    for scan in [dir.join("themes"), dir.clone()] {
        let Ok(entries) = fs::read_dir(&scan) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                continue;
            }
            if scan == dir
                && path.file_name().and_then(|name| name.to_str()) == Some(config_file.as_str())
            {
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let collapsed = collapse_home(&path);
            if !candidates.contains(&collapsed) {
                candidates.push(collapsed);
            }
        }
    }
    candidates.sort();
    candidates
}

/// Seed content for a new theme file: a `[style]` table with the currently
/// edited background/accent/text (or built-in defaults), which always
/// passes the daemon theme validator.
fn theme_seed(model: &Value) -> String {
    let pick = |key: &str, fallback: &str| {
        let chosen = model["style"][key]
            .as_str()
            .filter(|value| niri_xmb::draw::StyleColor::parse(value).is_ok())
            .unwrap_or(fallback);
        toml::Value::String(chosen.to_string()).to_string()
    };
    format!(
        "# Created by niri-xmb Config Studio. Every key under [style] is\n\
         # optional; delete a line to fall back to the built-in default.\n\
         [style]\n\
         background = {}\n\
         accent = {}\n\
         text = {}\n",
        pick("background", "#f2141218"),
        pick("accent", "#ffd0bcff"),
        pick("text", "#ffe6e1e5"),
    )
}

/// Create `themes/custom-N.toml` beside the config with valid seeded
/// defaults and return its collapsed path. The file is validated before it
/// is handed back, so an invalid path is never installed as a placeholder.
fn create_theme_file(config_path: &str, model: &Value) -> Option<String> {
    let dir = theme_config_dir(config_path);
    let themes = dir.join("themes");
    fs::create_dir_all(&themes).ok()?;
    let expanded_config = expand_home(config_path.trim());
    for index in 1..1000 {
        let candidate = themes.join(format!("custom-{index}.toml"));
        if candidate.exists() {
            continue;
        }
        fs::write(&candidate, theme_seed(model)).ok()?;
        let collapsed = collapse_home(&candidate);
        if Config::validate_theme_reference(&collapsed, &expanded_config).is_err() {
            fs::remove_file(&candidate).ok()?;
            return None;
        }
        return Some(collapsed);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn theme_seed_passes_daemon_validation() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-theme-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("themes")).unwrap();
        let config_path = dir.join("config.toml");
        fs::write(&config_path, "[popup]\n").unwrap();
        for model in [
            json!({}),
            json!({"style": {"background": "#f2141218", "accent": "#ffd0bcff"}}),
        ] {
            let seed_path = dir.join("themes").join("seed.toml");
            fs::write(&seed_path, theme_seed(&model)).unwrap();
            Config::validate_theme_reference("themes/seed.toml", &config_path)
                .expect("seeded theme must validate");
            fs::remove_file(&seed_path).ok();
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn background_mode_controls_studio_field_visibility() {
        assert_eq!(background_fields_visible("flat"), (false, false));
        assert_eq!(background_fields_visible("linear"), (true, true));
        assert_eq!(background_fields_visible("radial"), (true, false));
    }

    #[test]
    fn theme_discovery_lists_files_and_creation_selects_valid_file() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-theme-new-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("themes")).unwrap();
        let config_path = dir.join("config.toml");
        fs::write(&config_path, "[popup]\n").unwrap();
        fs::write(dir.join("themes").join("a.toml"), "[style]\n").unwrap();
        fs::write(dir.join("themes").join("b.toml"), "[style]\n").unwrap();
        let config_str = config_path.display().to_string();
        let candidates = theme_candidates(&config_str);
        assert_eq!(candidates.len(), 2, "{candidates:?}");
        assert!(candidates.iter().all(|path| path.ends_with(".toml")));
        // The config file itself is never offered, even though it is TOML.
        assert!(!candidates.iter().any(|path| path.ends_with("config.toml")));

        let created = create_theme_file(&config_str, &json!({})).expect("create theme");
        assert!(created.ends_with("custom-1.toml"), "{created}");
        assert!(
            normalize_theme_path(&created, &config_str).is_file(),
            "created file must exist"
        );
        Config::validate_theme_reference(&created, &expand_home(&config_str))
            .expect("created theme must validate");
        let again = theme_candidates(&config_str);
        assert_eq!(again.len(), 3, "{again:?}");
        let second = create_theme_file(&config_str, &json!({})).expect("create again");
        assert_ne!(created, second);
        fs::remove_dir_all(&dir).ok();
    }

    /// Drives the real editor: select a theme, edit one theme-owned style
    /// field and one config field, save, and check both files on disk.
    /// Ignored by default because it starts a headless wgpu window.
    #[test]
    #[ignore = "headless studio save writes a theme and a config file"]
    fn studio_save_writes_theme_and_config_files() {
        use crate::{PopupTab, Section};
        use egui_kittest::Harness;
        use serde_json::json;
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping headless studio test: build target/debug/niri-xmb first");
            return;
        }
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-theme-save-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("themes")).unwrap();
        let config_path = dir.join("config.toml");
        fs::write(
            &config_path,
            "theme = \"themes/t.toml\"\n\
             [style]\nbackground = \"#FF000000\"\naccent = \"#FF445566\"\n\
             [popup]\nwidth = 920\n",
        )
        .unwrap();
        fs::write(
            dir.join("themes/t.toml"),
            "# theme comment\n[style]\nbackground = \"#FF111111\"\n",
        )
        .unwrap();
        fs::write(
            dir.join("themes/t2.toml"),
            "[style]\nbackground = \"#FF222222\"\n",
        )
        .unwrap();

        let mut harness = Harness::builder()
            .with_size([1200.0, 800.0])
            .wgpu()
            .build_eframe(|cc| StudioApp::new(cc, config_path.clone(), niri));
        harness.step();
        {
            let app = harness.state_mut();
            app.section = Section::Popup;
            app.popup_tab = PopupTab::Theme;
            app.hot_save = false;
            // The dropdown selection path: re-read the values for display.
            app.change_theme(Some("themes/t.toml".to_string()));
            assert_eq!(app.model["style"]["background"], json!("#FF111111"));
            assert_eq!(app.model["style"]["accent"], json!("#FF445566"));
            // An edit to a key no theme controls stays pending across a switch.
            app.model["style"]["accent"] = json!("#FF777777");
            app.change_theme(Some("themes/t2.toml".to_string()));
            assert_eq!(app.model["style"]["background"], json!("#FF222222"));
            assert_eq!(app.model["style"]["accent"], json!("#FF777777"));
            app.change_theme(Some("themes/t.toml".to_string()));
            assert_eq!(app.model["style"]["background"], json!("#FF111111"));
            assert_eq!(app.model["style"]["accent"], json!("#FF777777"));
            app.model["style"]["background"] = json!("#FFAABBCC");
            app.model["popup"]["width"] = json!("33%");
        }
        harness.step();
        {
            let app = harness.state_mut();
            app.sync_history();
            assert!(
                !app.patch().set.contains_key("style.background"),
                "theme-owned edit leaked into the config patch"
            );
            assert_eq!(
                app.theme_patch().set.get("style.background"),
                Some(&json!("#FFAABBCC"))
            );
            assert_eq!(app.patch().set.get("popup.width"), Some(&json!("33%")));
            assert_eq!(
                app.patch().set.get("style.accent"),
                Some(&json!("#FF777777"))
            );
            app.save(false);
        }
        for _ in 0..200 {
            harness.step();
            if !harness.state().save_in_flight {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        harness.step();
        let saved_config = fs::read_to_string(&config_path).unwrap();
        let saved_theme = fs::read_to_string(dir.join("themes/t.toml")).unwrap();
        assert!(
            saved_theme.contains("background = \"#FFAABBCC\""),
            "{saved_theme}"
        );
        assert!(saved_theme.contains("# theme comment"));
        assert!(
            saved_config.contains("background = \"#FF000000\""),
            "{saved_config}"
        );
        assert!(
            saved_config.contains("accent = \"#FF777777\""),
            "{saved_config}"
        );
        assert!(saved_config.contains("width = \"33%\""));
        assert_eq!(harness.state().error, "");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn every_theme_slider_centres_its_daemon_default() {
        use crate::model::template_model;
        use crate::widgets::assert_slider_typical;
        // Defaults come from the daemon's own default config, not from the
        // values in a user file, so a regressed default fails here.
        let default = |path: &str| {
            get_path(template_model(), path)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or_else(|| panic!("{path} has no numeric default"))
        };
        for (card, table) in [
            ("Panel", PANEL_NUMBERS),
            ("Items", ITEM_NUMBERS),
            ("Layout", LAYOUT_NUMBERS),
            ("Urgent", URGENT_RING_NUMBERS),
            ("Urgent", URGENT_GLOW_NUMBERS),
            ("Urgent", URGENT_BADGE_NUMBERS),
            ("Bar Style", BAR_STYLE_NUMBERS),
        ] {
            for &(path, label, spec) in table {
                assert_slider_typical(&format!("{card}: {label}"), spec, default(path));
            }
        }
        for &(path, label, spec) in ITEM_SIZES {
            assert_slider_typical(&format!("Items: {label}"), spec, default(path));
        }
        assert_slider_typical(
            "Text: Label Font Size",
            TEXT_NUMBERS[0].2,
            default(TEXT_NUMBERS[0].0),
        );
        assert_slider_typical(
            "Text: Title Font Size",
            TEXT_NUMBERS[1].2,
            default(TEXT_NUMBERS[1].0),
        );
        let angle = NumericSpec::new(
            0.0,
            360.0,
            slider_typical::STYLE_BACKGROUND_ANGLE,
            1.0,
            Unit::Deg,
        );
        assert_slider_typical(
            "Panel: Background Angle",
            angle,
            default("style.background_angle"),
        );
    }

    #[test]
    fn theme_seed_sanitizes_malformed_and_invalid_draft_colors() {
        let model = json!({
            "style": {
                "background": "bad\"value\ninjected = true",
                "accent": "#nothex",
                "text": "#ff112233"
            }
        });
        let seed = theme_seed(&model);
        let parsed: toml::Value = toml::from_str(&seed).expect("seed must always be valid TOML");
        assert_eq!(parsed["style"]["background"].as_str(), Some("#f2141218"));
        assert_eq!(parsed["style"]["accent"].as_str(), Some("#ffd0bcff"));
        assert_eq!(parsed["style"]["text"].as_str(), Some("#ff112233"));
    }

    #[test]
    fn save_target_helpers_use_active_config_filename_never_hardcoded() {
        use crate::widgets::config_filename;
        use egui_kittest::Harness;
        use std::sync::atomic::Ordering;

        assert_eq!(
            config_filename("/tmp/niri-custom/my-niri.toml"),
            "my-niri.toml"
        );
        assert_eq!(
            config_filename("  ~/.config/niri-xmb/custom.toml  "),
            "custom.toml"
        );
        assert_eq!(config_filename(""), "config.toml");
        assert_eq!(config_filename("   "), "config.toml");

        let dir = std::env::temp_dir().join(format!(
            "niri-xmb-custom-config-label-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("themes")).expect("create temp dir");
        let custom_path = dir.join("my-niri.toml");
        fs::write(&custom_path, "[popup]\n").expect("write custom config");
        let theme_path = dir.join("themes/noctalia.toml");
        fs::write(&theme_path, "[style]\nbackground = \"#ff111111\"\n").expect("write theme");

        let mut harness = Harness::builder().with_size([900.0, 600.0]).build_eframe({
            let custom_path = custom_path.clone();
            move |cc| StudioApp::new(cc, custom_path, PathBuf::from("/nonexistent/niri-xmb"))
        });
        harness.state().live_stop.store(true, Ordering::Relaxed);
        if let Some(handle) = harness.state_mut().live_thread.take() {
            let _ = handle.join();
        }
        let custom_str = custom_path.display().to_string();
        {
            let app = harness.state_mut();
            app.loaded_config_path = custom_str.clone();
            app.config_path = custom_str.clone();
            app.theme_file = None;

            assert_eq!(app.config_file_label(), "my-niri.toml");
            assert_eq!(app.config_hover_path(), custom_str);

            let (theme_pill, config_pill) = app.theme_ownership_pills();
            assert!(theme_pill.is_none());
            assert_eq!(config_pill.0, "Saves to my-niri.toml");
            assert_eq!(config_pill.1, custom_str);
            assert!(!config_pill.0.contains("config.toml"));

            let (chip_name, chip_tip) = app.preview_theme_chip_info();
            assert_eq!(chip_name, "Built-in");
            assert!(chip_tip.contains("my-niri.toml"), "{chip_tip}");
            assert!(!chip_tip.contains("config.toml"), "{chip_tip}");

            app.theme_file = Some(crate::model::ThemeFile {
                label: "themes/noctalia.toml".to_string(),
                path: theme_path.clone(),
                sha256: "deadbeef".to_string(),
                keys: ["background".to_string()].into_iter().collect(),
            });
            let (theme_pill, config_pill) = app.theme_ownership_pills();
            let (theme_text, theme_tip) = theme_pill.expect("active theme pill");
            assert_eq!(theme_text, "Theme file");
            assert!(
                theme_tip.contains("themes/noctalia.toml"),
                "hover should include full theme path: {theme_tip}"
            );
            assert_eq!(config_pill.0, "Other: my-niri.toml");
            assert_eq!(config_pill.1, custom_str);
            assert!(!config_pill.0.contains("config.toml"));
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
