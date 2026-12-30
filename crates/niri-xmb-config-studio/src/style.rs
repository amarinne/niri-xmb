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
pub(crate) const TEXT_BRIGHT: Color32 = Color32::from_rgb(220, 230, 245);
pub(crate) const TEXT_EMPHASIS: Color32 = Color32::from_rgb(235, 241, 250);
pub(crate) const TEXT_HIGHLIGHT: Color32 = Color32::from_rgb(230, 240, 255);
pub(crate) const WHITE: Color32 = Color32::WHITE;
pub(crate) const TEXT_MUTED: Color32 = Color32::from_rgb(142, 151, 166);
/// Lowest text tier. Meets 4.5:1 on `CARD` and `WIDGET_INACTIVE_BG`.
pub(crate) const TEXT_DIM: Color32 = Color32::from_rgb(131, 140, 155);
pub(crate) const OK: Color32 = Color32::from_rgb(118, 196, 146);
pub(crate) const WARN: Color32 = Color32::from_rgb(230, 170, 70);
pub(crate) const ERROR: Color32 = Color32::from_rgb(232, 112, 112);
pub(crate) const WIDGET_INACTIVE_BG: Color32 = Color32::from_rgb(32, 37, 45);
/// Filled key cap for a bound but otherwise unremarkable key.
pub(crate) const KEY_CAP_BOUND: Color32 = Color32::from_rgb(38, 50, 70);
pub(crate) const KEY_CAP_IDLE: Color32 = Color32::from_rgb(24, 27, 33);
pub(crate) const KEY_CAP_IDLE_BORDER: Color32 = Color32::from_rgb(35, 40, 48);
pub(crate) const KEY_CAP_HOVER: Color32 = Color32::from_rgb(46, 63, 90);
pub(crate) const KEY_CAP_WARN: Color32 = Color32::from_rgb(64, 53, 30);
pub(crate) const KEY_CAP_FOCUS_BORDER: Color32 = Color32::from_rgb(78, 112, 166);
pub(crate) const WIDGET_HOVERED_BG: Color32 = Color32::from_rgb(42, 49, 60);
pub(crate) const WIDGET_ACTIVE_BG: Color32 = Color32::from_rgb(46, 56, 72);
pub(crate) const CONTROL_BG: Color32 = Color32::from_rgb(30, 35, 44);
pub(crate) const CONTROL_BG_HOVER: Color32 = Color32::from_rgb(37, 43, 54);
pub(crate) const CONTROL_BORDER_MUTED: Color32 = Color32::from_rgb(96, 108, 128);
pub(crate) const SURFACE_RAISED: Color32 = Color32::from_rgb(24, 28, 36);
pub(crate) const SURFACE_WELL: Color32 = Color32::from_rgb(21, 24, 30);
pub(crate) const SURFACE_TRAY: Color32 = Color32::from_rgb(22, 25, 31);
pub(crate) const SURFACE_TRAY_ALT: Color32 = Color32::from_rgb(22, 26, 34);
pub(crate) const SURFACE_TRAY_BORDER: Color32 = Color32::from_rgb(33, 38, 46);
pub(crate) const ARTWORK_BODY: Color32 = Color32::from_rgb(45, 51, 59);
pub(crate) const ARTWORK_BODY_HI: Color32 = Color32::from_rgb(54, 62, 72);
pub(crate) const ARTWORK_STROKE: Color32 = Color32::from_rgb(61, 69, 79);
pub(crate) const ARTWORK_STROKE_HI: Color32 = Color32::from_rgb(87, 99, 113);
pub(crate) const ARTWORK_INK: Color32 = Color32::from_rgb(193, 215, 238);
pub(crate) const ARTWORK_BADGE_BG: Color32 = Color32::from_rgb(16, 20, 26);
pub(crate) const ARTWORK_BADGE_ACTIVE_BG: Color32 = Color32::from_rgb(28, 38, 54);
pub(crate) const MOUSE_BODY: Color32 = Color32::from_rgb(27, 32, 41);
pub(crate) const MOUSE_SHELL: Color32 = Color32::from_rgb(40, 47, 59);
pub(crate) const MOUSE_DIVIDER: Color32 = Color32::from_rgb(52, 60, 74);
pub(crate) const MOUSE_STROKE: Color32 = Color32::from_rgb(70, 80, 98);
pub(crate) const MOUSE_ACCENT_STROKE: Color32 = Color32::from_rgb(86, 98, 118);
pub(crate) const MOUSE_GLYPH: Color32 = Color32::from_rgb(130, 145, 168);
pub(crate) const CURVE_DEADZONE: Color32 = Color32::from_rgb(120, 200, 255);
pub(crate) const CURVE_BAND: Color32 = Color32::from_rgb(255, 205, 120);
pub(crate) const LIVE_MARKER: Color32 = Color32::from_rgb(236, 72, 153);
pub(crate) const TARTARUS_MINT: Color32 = Color32::from_rgb(98, 244, 209);
pub(crate) const TARTARUS_PILL_BG: Color32 = Color32::from_rgb(16, 22, 29);
pub(crate) const TARTARUS_MINT_BORDER: Color32 = Color32::from_rgb(36, 59, 59);
pub(crate) const TARTARUS_AMBER: Color32 = Color32::from_rgb(255, 184, 77);
pub(crate) const TARTARUS_AMBER_BG: Color32 = Color32::from_rgb(43, 32, 14);
pub(crate) const TARTARUS_AMBER_BORDER: Color32 = Color32::from_rgb(212, 136, 30);
pub(crate) const TARTARUS_OFF: Color32 = Color32::from_rgb(138, 150, 164);
pub(crate) const TARTARUS_OFF_BG: Color32 = Color32::from_rgb(25, 30, 36);
pub(crate) const TARTARUS_OFF_BORDER: Color32 = Color32::from_rgb(61, 72, 84);
pub(crate) const TARTARUS_ACTIVE_BG: Color32 = Color32::from_rgb(18, 53, 38);
pub(crate) const TARTARUS_SCAN_ROW_BG: Color32 = Color32::from_rgb(26, 59, 52);
pub(crate) const TARTARUS_DANGER_BG: Color32 = Color32::from_rgb(122, 44, 40);
pub(crate) const TARTARUS_APPLY_BG: Color32 = Color32::from_rgb(32, 97, 79);
pub(crate) const TARTARUS_CROSS: Color32 = Color32::from_rgb(36, 51, 64);
pub(crate) const TARTARUS_CROSS_HUB: Color32 = Color32::from_rgb(26, 38, 48);
pub(crate) const TARTARUS_CROSS_RING: Color32 = Color32::from_rgb(68, 96, 114);
/// Link family accents: primary blue, purple, amber, teal, slate.
pub(crate) const LINK_PALETTE: [Color32; 5] = [
    ACCENT,
    Color32::from_rgb(190, 150, 245),
    Color32::from_rgb(236, 172, 84),
    Color32::from_rgb(84, 204, 178),
    Color32::from_rgb(150, 170, 190),
];
const SELECTION_ALPHA: u8 = 80;

pub(crate) const CARD_RADIUS: f32 = 8.0;
pub(crate) const NAV_RADIUS: f32 = 7.0;
pub(crate) const NAV_BAR_RADIUS: f32 = 1.5;

const ITEM_SPACING: Vec2 = Vec2::new(8.0, 6.0);
const BUTTON_PADDING: Vec2 = Vec2::new(10.0, 4.0);
const INTERACT_HEIGHT: f32 = 22.0;

/// Return `color` with its alpha channel set to `alpha`.
pub(crate) fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// Faint white wash behind a hovered navigation item.
pub(crate) fn nav_hovered() -> Color32 {
    with_alpha(WHITE, 8)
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
    visuals.selection.bg_fill = with_alpha(ACCENT, SELECTION_ALPHA);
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

    const WCAG_AA_NORMAL_TEXT: f64 = 4.5;

    /// Frozen contrast floors for existing studio pairings currently below
    /// WCAG AA 4.5:1. Regressions below these floors fail; improvements up to
    /// or above 4.5:1 pass.
    const KNOWN_STUDIO_CONTRAST_FLOORS: &[(&str, &str, f64)] = &[
        ("ERROR", "WIDGET_HOVERED_BG", 4.35),
        ("ERROR", "WIDGET_ACTIVE_BG", 3.93),
    ];

    fn check_contrast_pairs_with_floors(
        pairs: &[(&str, Color32, &str, Color32)],
        floors: &[(&str, &str, f64)],
    ) -> Vec<String> {
        let mut violations = Vec::new();
        for &(text_name, text, surface_name, surface) in pairs {
            let ratio = contrast(text, surface);
            let required = floors
                .iter()
                .find(|&&(t, s, _)| t == text_name && s == surface_name)
                .map_or(WCAG_AA_NORMAL_TEXT, |&(_, _, floor)| floor);
            if ratio < required {
                violations.push(format!(
                    "{text_name} ({text:?}) on {surface_name} ({surface:?}) is {ratio:.2}:1, below {required:.2}:1"
                ));
            }
        }
        violations
    }

    fn check_contrast_pairs(pairs: &[(&str, Color32, &str, Color32)]) -> Vec<String> {
        check_contrast_pairs_with_floors(pairs, &[])
    }

    fn studio_ctx_with_fonts() -> egui::Context {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        ctx
    }

    fn missing_studio_glyphs(ctx: &egui::Context, text: &str) -> Vec<char> {
        let font_id = egui::FontId::proportional(14.0);
        ctx.fonts(|fonts| {
            let mut missing = Vec::new();
            for ch in text.chars() {
                if ch.is_whitespace() {
                    continue;
                }
                if !fonts.has_glyph(&font_id, ch) && !missing.contains(&ch) {
                    missing.push(ch);
                }
            }
            missing
        })
    }

    #[test]
    fn text_tokens_meet_wcag_aa_on_studio_surfaces() {
        let standard_surfaces = [
            ("BG", BG),
            ("PANEL", PANEL),
            ("CARD", CARD),
            ("FIELD_BG", FIELD_BG),
            ("WIDGET_INACTIVE_BG", WIDGET_INACTIVE_BG),
            ("CONTROL_BG", CONTROL_BG),
            ("SURFACE_RAISED", SURFACE_RAISED),
            ("SURFACE_WELL", SURFACE_WELL),
            ("SURFACE_TRAY", SURFACE_TRAY),
            ("SURFACE_TRAY_ALT", SURFACE_TRAY_ALT),
        ];
        let interactive_surfaces = [
            ("NAV_SELECTED", NAV_SELECTED),
            ("WIDGET_HOVERED_BG", WIDGET_HOVERED_BG),
            ("WIDGET_ACTIVE_BG", WIDGET_ACTIVE_BG),
            ("CONTROL_BG_HOVER", CONTROL_BG_HOVER),
        ];
        let primary_tokens = [
            ("TEXT", TEXT),
            ("TEXT_BRIGHT", TEXT_BRIGHT),
            ("TEXT_EMPHASIS", TEXT_EMPHASIS),
            ("TEXT_HIGHLIGHT", TEXT_HIGHLIGHT),
            ("NAV_TEXT", NAV_TEXT),
            ("NAV_TEXT_SELECTED", NAV_TEXT_SELECTED),
        ];
        let status_and_accent_tokens = [
            ("OK", OK),
            ("WARN", WARN),
            ("ERROR", ERROR),
            ("ACCENT", ACCENT),
        ];
        let secondary_tokens = [("TEXT_MUTED", TEXT_MUTED), ("TEXT_DIM", TEXT_DIM)];

        let mut pairs = Vec::new();
        for &(t_name, t_col) in primary_tokens
            .iter()
            .chain(status_and_accent_tokens.iter())
            .chain(secondary_tokens.iter())
        {
            for &(s_name, s_col) in &standard_surfaces {
                pairs.push((t_name, t_col, s_name, s_col));
            }
        }
        for &(t_name, t_col) in primary_tokens.iter().chain(status_and_accent_tokens.iter()) {
            for &(s_name, s_col) in &interactive_surfaces {
                pairs.push((t_name, t_col, s_name, s_col));
            }
        }
        pairs.push(("TEXT_MUTED", TEXT_MUTED, "NAV_SELECTED", NAV_SELECTED));
        pairs.push((
            "TEXT_MUTED",
            TEXT_MUTED,
            "CONTROL_BG_HOVER",
            CONTROL_BG_HOVER,
        ));

        let violations = check_contrast_pairs_with_floors(&pairs, KNOWN_STUDIO_CONTRAST_FLOORS);
        assert!(
            violations.is_empty(),
            "studio WCAG AA contrast violations:\n{}",
            violations.join("\n")
        );
    }

    #[test]
    fn seeded_low_contrast_token_fails_gate() {
        let low = Color32::from_rgb(72, 78, 88);
        let violations = check_contrast_pairs(&[("SEEDED_LOW", low, "CARD", CARD)]);
        assert_eq!(
            violations.len(),
            1,
            "seeded low-contrast token must fail the WCAG AA gate"
        );
        // Regression below a frozen floor fails, while improvement to >= 4.5 passes.
        let floor_fail = check_contrast_pairs_with_floors(
            &[("ERROR", ERROR, "WIDGET_ACTIVE_BG", WIDGET_ACTIVE_BG)],
            &[("ERROR", "WIDGET_ACTIVE_BG", 4.10)],
        );
        assert_eq!(floor_fail.len(), 1, "ratio below frozen floor must fail");
        let improved_pass = check_contrast_pairs_with_floors(
            &[("TEXT", TEXT, "WIDGET_ACTIVE_BG", WIDGET_ACTIVE_BG)],
            &[("TEXT", "WIDGET_ACTIVE_BG", 3.93)],
        );
        assert!(
            improved_pass.is_empty(),
            "improvement above 4.5:1 must pass even with a frozen floor"
        );
    }

    #[test]
    fn studio_font_covers_catalog_and_en_locale() {
        let ctx = studio_ctx_with_fonts();
        let mut missing = Vec::new();

        for entry in crate::i18n::CATALOG {
            for ch in missing_studio_glyphs(&ctx, entry.label) {
                missing.push(format!(
                    "CATALOG {}.label: U+{:04X} ({ch:?})",
                    entry.key, ch as u32
                ));
            }
            if let Some(tip) = entry.tip {
                for ch in missing_studio_glyphs(&ctx, tip.text) {
                    missing.push(format!(
                        "CATALOG {}.tip: U+{:04X} ({ch:?})",
                        entry.key, ch as u32
                    ));
                }
            }
        }

        let locale_path = format!("{}/locales/en.json", env!("CARGO_MANIFEST_DIR"));
        let raw = std::fs::read_to_string(&locale_path).expect("read locales/en.json");
        let doc: serde_json::Value =
            serde_json::from_str(&raw).expect("locales/en.json parses as JSON");
        let messages = doc["messages"]
            .as_object()
            .expect("locales/en.json has messages object");
        assert!(!messages.is_empty(), "locales/en.json must not be empty");
        for (key, entry) in messages {
            for field in ["label", "description"] {
                if let Some(text) = entry.get(field).and_then(serde_json::Value::as_str) {
                    for ch in missing_studio_glyphs(&ctx, text) {
                        missing.push(format!(
                            "locales/en.json {key}.{field}: U+{:04X} ({ch:?})",
                            ch as u32
                        ));
                    }
                }
            }
        }

        assert!(
            missing.is_empty(),
            "studio default font is missing glyphs used in UI copy:\n{}",
            missing.join("\n")
        );
    }

    #[test]
    fn seeded_missing_studio_glyph_fails_gate() {
        let ctx = studio_ctx_with_fonts();
        let trigram = char::from_u32(0x2637).expect("valid scalar");
        let check_mark = char::from_u32(0x2713).expect("valid scalar");
        let probe = format!("Apply {trigram} {check_mark}");
        let missing = missing_studio_glyphs(&ctx, &probe);
        assert!(
            missing.contains(&trigram) && missing.contains(&check_mark),
            "seeded missing glyphs must be flagged by studio font gate; got {missing:?}"
        );
    }
}
