//! Studio colour, radius and spacing tokens, and the egui visuals built from them.

use eframe::egui;
use egui::{Color32, Stroke, Vec2};

pub(crate) const BG: Color32 = Color32::from_rgb(16, 18, 22);
pub(crate) const PANEL: Color32 = Color32::from_rgb(20, 23, 28);
pub(crate) const CARD: Color32 = Color32::from_rgb(25, 29, 35);
pub(crate) const FIELD_BG: Color32 = Color32::from_rgb(13, 15, 19);
pub(crate) const BORDER: Color32 = Color32::from_rgb(42, 48, 58);
pub(crate) const NAV_SELECTED: Color32 = Color32::from_rgb(33, 42, 58);
pub(crate) const NAV_TEXT: Color32 = Color32::from_rgb(190, 198, 211);
pub(crate) const NAV_TEXT_SELECTED: Color32 = Color32::from_rgb(236, 241, 250);
pub(crate) const HANDLE_RING: Color32 = Color32::from_rgb(240, 244, 250);
pub(crate) const ACCENT: Color32 = Color32::from_rgb(116, 162, 255);
pub(crate) const TEXT: Color32 = Color32::from_rgb(226, 231, 240);
pub(crate) const TEXT_MUTED: Color32 = Color32::from_rgb(142, 151, 166);
/// Lowest text tier. Meets 4.5:1 on `CARD` and `WIDGET_INACTIVE_BG`.
pub(crate) const TEXT_DIM: Color32 = Color32::from_rgb(131, 140, 155);
pub(crate) const OK: Color32 = Color32::from_rgb(118, 196, 146);
pub(crate) const WARN: Color32 = Color32::from_rgb(230, 170, 70);
pub(crate) const ERROR: Color32 = Color32::from_rgb(232, 112, 112);
pub(crate) const WIDGET_INACTIVE_BG: Color32 = Color32::from_rgb(32, 37, 45);
/// Filled key cap for a bound but otherwise unremarkable key.
pub(crate) const KEY_CAP_BOUND: Color32 = Color32::from_rgb(38, 50, 70);
pub(crate) const WIDGET_HOVERED_BG: Color32 = Color32::from_rgb(42, 49, 60);
pub(crate) const WIDGET_ACTIVE_BG: Color32 = Color32::from_rgb(46, 56, 72);
const SELECTION_ALPHA: u8 = 80;

pub(crate) const CARD_RADIUS: f32 = 8.0;
pub(crate) const NAV_RADIUS: f32 = 7.0;
pub(crate) const NAV_BAR_RADIUS: f32 = 1.5;

const ITEM_SPACING: Vec2 = Vec2::new(8.0, 6.0);
const BUTTON_PADDING: Vec2 = Vec2::new(10.0, 4.0);
const INTERACT_HEIGHT: f32 = 22.0;

/// Faint white wash behind a hovered navigation item.
pub(crate) fn nav_hovered() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, 8)
}

/// Install the studio visuals and spacing on `ctx`.
pub(crate) fn apply(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.extreme_bg_color = FIELD_BG;
    visuals.faint_bg_color = CARD;
    visuals.text_edit_bg_color = Some(FIELD_BG);
    visuals.selection.bg_fill =
        Color32::from_rgba_unmultiplied(ACCENT.r(), ACCENT.g(), ACCENT.b(), SELECTION_ALPHA);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.inactive.bg_fill = WIDGET_INACTIVE_BG;
    visuals.widgets.inactive.weak_bg_fill = WIDGET_INACTIVE_BG;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.hovered.bg_fill = WIDGET_HOVERED_BG;
    visuals.widgets.hovered.weak_bg_fill = WIDGET_HOVERED_BG;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.bg_fill = WIDGET_ACTIVE_BG;
    visuals.widgets.active.weak_bg_fill = WIDGET_ACTIVE_BG;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = ITEM_SPACING;
    style.spacing.button_padding = BUTTON_PADDING;
    style.spacing.interact_size.y = INTERACT_HEIGHT;
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color32) -> f64 {
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_tokens_meet_wcag_aa_on_studio_surfaces() {
        for text in [TEXT, TEXT_MUTED, TEXT_DIM] {
            for surface in [BG, PANEL, CARD, FIELD_BG, WIDGET_INACTIVE_BG] {
                let ratio = contrast(text, surface);
                assert!(
                    ratio >= 4.5,
                    "{text:?} on {surface:?} is {ratio:.2}:1, below 4.5:1"
                );
            }
        }
    }
}
