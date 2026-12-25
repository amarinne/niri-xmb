//! UIH-2 programmatic UI gates enforced by `scripts/check.sh` via `cargo test`:
//! 1. Popup theme WCAG AA contrast gate (`>= 4.5:1`) for default + every theme.
//! 2. Popup fit, hit-zone containment, pixel damage envelope, and text width gate
//!    across every matrix state and narrow/long/urgent stress cells.
//! 3. Embedded daemon font (`NotoSans-Regular.ttf`) glyph coverage gate.

use fontdue::{Font, FontSettings};
use niri_xmb::config::{Config, ConfigLength, PopupOutputs, StyleConfig, UrgentIndicator};
use niri_xmb::draw::StyleColor;
use niri_xmb::model::Snapshot;
use niri_xmb::preview::snapshot_from_json;
use niri_xmb::render::{DragVisual, HitTarget, HitZone, Rect, Renderer, SelectionVisual};
use niri_xmb::surface::{SurfaceInfo, SurfaceKind};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const WCAG_AA_NORMAL_TEXT: f64 = 4.5;
const DIVIDER_MIN_CONTRAST: f64 = 1.30;
const EPSILON_PX: f32 = 0.5;
const HOST: &str = "DP-1";
const LONG_HOST: &str = "DP-1-VERY-LONG-OUTPUT-CONNECTOR-NAME";
const LONG_SECONDARY: &str = "eDP-1-SECONDARY-LONG-CONNECTOR-NAME";
const LONG_TITLE: &str = "A Very Long Application Window Title That Must Truncate Cleanly";
const SURFACE: usize = 1;

/// Frozen composite-only WCAG AA contrast floors on existing theme files.
/// Opaque contrast is still strictly gated at >= 4.5:1 for every theme.
/// Regressions below a floor fail; improvements up to or above 4.5:1 pass.
/// Format: `(theme_name, fg_field, bg_field, min_composite_ratio)`.
const KNOWN_COMPOSITE_FLOORS: &[(&str, &str, &str, f64)] = &[
    ("liquid-glass", "muted", "background", 4.25),
    ("liquid-glass", "muted", "background_end", 4.02),
];

/// Frozen divider (`border_soft` over `background`) contrast floors.
/// Standard target is `DIVIDER_MIN_CONTRAST` (1.30:1); regressions below the
/// floor fail while improvements up to or above 1.30:1 pass.
const KNOWN_DIVIDER_FLOORS: &[(&str, f64)] = &[("liquid-glass", 1.005)];

/// Frozen fallback icon plate (`text` on `border` over `background`) contrast
/// floors. Every shipped theme currently meets WCAG AA (>= 4.5:1).
const KNOWN_FALLBACK_PLATE_FLOORS: &[(&str, f64)] = &[];

// ---------------------------------------------------------------------------
// 1. WCAG 2.1 contrast calculation and theme gate
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ContrastMeasurement {
    theme: String,
    fg_name: &'static str,
    bg_name: &'static str,
    opaque: f64,
    over_black: f64,
    over_white: f64,
}

impl ContrastMeasurement {
    fn worst_composite(&self) -> f64 {
        self.over_black.min(self.over_white)
    }
}

fn srgb_to_linear(channel: f64) -> f64 {
    let v = (channel / 255.0).clamp(0.0, 1.0);
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(rgb: [f64; 3]) -> f64 {
    0.2126 * srgb_to_linear(rgb[0])
        + 0.7152 * srgb_to_linear(rgb[1])
        + 0.0722 * srgb_to_linear(rgb[2])
}

fn contrast_ratio(a: [f64; 3], b: [f64; 3]) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn composite_over(fg: [u8; 4], bg: [f64; 3]) -> [f64; 3] {
    let alpha = f64::from(fg[3]) / 255.0;
    [
        f64::from(fg[0]) * alpha + bg[0] * (1.0 - alpha),
        f64::from(fg[1]) * alpha + bg[1] * (1.0 - alpha),
        f64::from(fg[2]) * alpha + bg[2] * (1.0 - alpha),
    ]
}

fn evaluate_style_contrast(theme: &str, style: &StyleConfig) -> Vec<ContrastMeasurement> {
    let fgs = [("text", style.text), ("muted", style.muted)];
    let bgs = [
        ("background", style.background),
        ("background_end", style.background_end),
    ];
    let mut measurements = Vec::with_capacity(4);
    for (fg_name, fg_color) in fgs {
        let fg = fg_color.to_rgba8();
        let fg_rgb = [f64::from(fg[0]), f64::from(fg[1]), f64::from(fg[2])];
        for (bg_name, bg_color) in bgs {
            let bg = bg_color.to_rgba8();
            let bg_rgb = [f64::from(bg[0]), f64::from(bg[1]), f64::from(bg[2])];
            let opaque = contrast_ratio(fg_rgb, bg_rgb);

            let bg_over_black = composite_over(bg, [0.0, 0.0, 0.0]);
            let fg_over_black = composite_over(fg, bg_over_black);
            let over_black = contrast_ratio(fg_over_black, bg_over_black);

            let bg_over_white = composite_over(bg, [255.0, 255.0, 255.0]);
            let fg_over_white = composite_over(fg, bg_over_white);
            let over_white = contrast_ratio(fg_over_white, bg_over_white);

            measurements.push(ContrastMeasurement {
                theme: theme.to_string(),
                fg_name,
                bg_name,
                opaque,
                over_black,
                over_white,
            });
        }
    }
    measurements
}

fn check_style_contrast_gate(
    theme: &str,
    style: &StyleConfig,
    known_composite_floors: &[(&str, &str, &str, f64)],
) -> (Vec<String>, Vec<ContrastMeasurement>) {
    let measurements = evaluate_style_contrast(theme, style);
    let mut violations = Vec::new();
    for m in &measurements {
        if m.opaque < WCAG_AA_NORMAL_TEXT {
            violations.push(format!(
                "{}: {} on {} opaque contrast {:.2}:1 < {:.1}:1",
                m.theme, m.fg_name, m.bg_name, m.opaque, WCAG_AA_NORMAL_TEXT
            ));
        }
        let required = known_composite_floors
            .iter()
            .find(|&&(t, fg, bg, _)| t == m.theme && fg == m.fg_name && bg == m.bg_name)
            .map_or(WCAG_AA_NORMAL_TEXT, |&(_, _, _, floor)| floor);
        let worst = m.worst_composite();
        if worst < required {
            violations.push(format!(
                "{}: {} on {} composite contrast {:.2}:1 (black {:.2}, white {:.2}) < {:.2}:1",
                m.theme, m.fg_name, m.bg_name, worst, m.over_black, m.over_white, required
            ));
        }
    }
    (violations, measurements)
}

#[derive(Debug, Clone, Copy)]
struct ChromeContrastMeasurement {
    fallback_plate_worst: f64,
    divider_worst: f64,
}

fn evaluate_chrome_contrast(style: &StyleConfig) -> ChromeContrastMeasurement {
    let bg = style.background.to_rgba8();
    let border = style.border.to_rgba8();
    let border_soft = style.border_soft.to_rgba8();
    let text = style.text.to_rgba8();
    let bases = [
        [f64::from(bg[0]), f64::from(bg[1]), f64::from(bg[2])],
        composite_over(bg, [0.0, 0.0, 0.0]),
        composite_over(bg, [255.0, 255.0, 255.0]),
    ];
    let mut fallback_plate_worst = f64::INFINITY;
    let mut divider_worst = f64::INFINITY;
    for base in bases {
        let plate = composite_over(border, base);
        let text_on_plate = composite_over(text, plate);
        fallback_plate_worst = fallback_plate_worst.min(contrast_ratio(text_on_plate, plate));

        let divider = composite_over(border_soft, base);
        divider_worst = divider_worst.min(contrast_ratio(divider, base));
    }
    ChromeContrastMeasurement {
        fallback_plate_worst,
        divider_worst,
    }
}

fn check_chrome_contrast_gate(
    theme: &str,
    style: &StyleConfig,
    plate_floors: &[(&str, f64)],
    divider_floors: &[(&str, f64)],
) -> (Vec<String>, ChromeContrastMeasurement) {
    let m = evaluate_chrome_contrast(style);
    let mut violations = Vec::new();
    let plate_required = plate_floors
        .iter()
        .find(|&&(t, _)| t == theme)
        .map_or(WCAG_AA_NORMAL_TEXT, |&(_, floor)| floor);
    if m.fallback_plate_worst < plate_required {
        violations.push(format!(
            "{theme}: fallback icon plate (text on border over background) contrast {:.3}:1 < {:.3}:1",
            m.fallback_plate_worst, plate_required
        ));
    }
    let divider_required = divider_floors
        .iter()
        .find(|&&(t, _)| t == theme)
        .map_or(DIVIDER_MIN_CONTRAST, |&(_, floor)| floor);
    if m.divider_worst < divider_required {
        violations.push(format!(
            "{theme}: divider (border_soft over background) contrast {:.3}:1 < {:.3}:1",
            m.divider_worst, divider_required
        ));
    }
    (violations, m)
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_all_theme_configs() -> Vec<(String, Config)> {
    let root = repo_root();
    let example_path = root.join("config/niri-xmb.toml.example");
    let source = std::fs::read_to_string(&example_path).expect("read example config");
    let dir = example_path.parent().unwrap_or(Path::new("."));

    let mut configs = vec![
        ("default".to_string(), Config::default()),
        (
            "example".to_string(),
            Config::from_toml_str(&source, dir).expect("parse example config"),
        ),
    ];
    let themes_dir = root.join("themes");
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&themes_dir)
        .expect("read themes dir")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    entries.sort();
    assert!(!entries.is_empty(), "themes/ directory must contain themes");

    for theme in entries {
        let name = theme
            .file_stem()
            .expect("theme file stem")
            .to_string_lossy()
            .into_owned();
        let themed = format!("theme = {:?}\n{source}", theme.display().to_string());
        let config = Config::from_toml_str(&themed, dir)
            .unwrap_or_else(|error| panic!("theme {name}: {error:#}"));
        configs.push((name, config));
    }
    if let Some(live) = std::env::var_os("SHOT_LIVE_CONFIG")
        && !live.is_empty()
    {
        let config = Config::load(Path::new(&live)).unwrap_or_else(|error| {
            panic!(
                "SHOT_LIVE_CONFIG={} failed to load: {error:#}",
                Path::new(&live).display()
            )
        });
        configs.push(("live".to_string(), config));
    }
    configs
}

#[test]
fn popup_themes_meet_wcag_aa_contrast() {
    let mut violations = Vec::new();
    let mut seen_floors = HashSet::new();

    for (name, config) in load_all_theme_configs() {
        let (theme_violations, measurements) =
            check_style_contrast_gate(&name, &config.style, KNOWN_COMPOSITE_FLOORS);
        for m in &measurements {
            if KNOWN_COMPOSITE_FLOORS
                .iter()
                .any(|&(t, fg, bg, _)| t == m.theme && fg == m.fg_name && bg == m.bg_name)
            {
                seen_floors.insert((m.theme.clone(), m.fg_name, m.bg_name));
            }
        }
        violations.extend(theme_violations);
    }

    for &(t, fg, bg, _) in KNOWN_COMPOSITE_FLOORS {
        if !seen_floors.contains(&(t.to_string(), fg, bg)) {
            violations.push(format!(
                "KNOWN_COMPOSITE_FLOORS entry ({t}, {fg}, {bg}) did not match any loaded theme"
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "popup WCAG AA contrast gate failed:\n{}",
        violations.join("\n")
    );
}

#[test]
fn popup_themes_meet_fallback_plate_and_divider_contrast() {
    let mut violations = Vec::new();
    let mut seen_themes = HashSet::new();
    for (name, config) in load_all_theme_configs() {
        let (chrome_violations, _) = check_chrome_contrast_gate(
            &name,
            &config.style,
            KNOWN_FALLBACK_PLATE_FLOORS,
            KNOWN_DIVIDER_FLOORS,
        );
        seen_themes.insert(name);
        violations.extend(chrome_violations);
    }
    for &(t, _) in KNOWN_DIVIDER_FLOORS
        .iter()
        .chain(KNOWN_FALLBACK_PLATE_FLOORS.iter())
    {
        if !seen_themes.contains(t) {
            violations.push(format!("chrome contrast floor theme {t:?} not loaded"));
        }
    }
    assert!(
        violations.is_empty(),
        "popup fallback plate / divider contrast gate failed:\n{}",
        violations.join("\n")
    );
}

#[test]
fn seeded_low_contrast_theme_fails_gate() {
    // 1. Opaque contrast < 4.5:1 must fail.
    let opaque_bad = StyleConfig {
        background: StyleColor::parse("#ff1e222a").unwrap(),
        background_end: StyleColor::parse("#ff161920").unwrap(),
        text: StyleColor::parse("#ff4c5464").unwrap(),
        ..StyleConfig::default()
    };
    let (violations, _) = check_style_contrast_gate("seeded-opaque-bad", &opaque_bad, &[]);
    assert!(
        violations.iter().any(|v| v.contains("opaque contrast")),
        "expected opaque contrast violation, got: {violations:?}"
    );

    // 2. Opaque passes (~4.51), but alpha-composited over black fails (< 4.5:1) when no floor exists.
    let composite_bad = StyleConfig {
        background: StyleColor::parse("#f2f6f8fa").unwrap(),
        background_end: StyleColor::parse("#f2eef2f6").unwrap(),
        text: StyleColor::parse("#ff1c1c1e").unwrap(),
        muted: StyleColor::parse("#ff6e6e73").unwrap(),
        ..StyleConfig::default()
    };
    let (violations, _) = check_style_contrast_gate("seeded-composite-bad", &composite_bad, &[]);
    assert!(
        violations.iter().any(|v| v.contains("composite contrast")),
        "expected composite contrast violation, got: {violations:?}"
    );

    // 3. Composite below a frozen floor must fail, while improvement >= 4.5 must pass.
    let (below_floor, _) = check_style_contrast_gate(
        "seeded-composite-bad",
        &composite_bad,
        &[("seeded-composite-bad", "muted", "background", 4.40)],
    );
    assert!(
        below_floor
            .iter()
            .any(|v| v.contains("muted on background")),
        "expected regression below frozen floor to fail, got: {below_floor:?}"
    );
    let improved = StyleConfig::default();
    let (improved_pass, _) = check_style_contrast_gate(
        "seeded-improved",
        &improved,
        &[("seeded-improved", "muted", "background", 4.25)],
    );
    assert!(
        improved_pass.is_empty(),
        "improvement above 4.5:1 must pass even when a frozen floor exists: {improved_pass:?}"
    );

    // 4. Low-contrast fallback icon plate and invisible divider must fail chrome probe.
    let bad_chrome = StyleConfig {
        background: StyleColor::parse("#ff202020").unwrap(),
        border: StyleColor::parse("#ffdddddd").unwrap(),
        border_soft: StyleColor::parse("#ff212121").unwrap(),
        text: StyleColor::parse("#ffeeeeee").unwrap(),
        ..StyleConfig::default()
    };
    let (chrome_violations, _) = check_chrome_contrast_gate("seeded-chrome", &bad_chrome, &[], &[]);
    assert!(
        chrome_violations
            .iter()
            .any(|v| v.contains("fallback icon plate"))
            && chrome_violations.iter().any(|v| v.contains("divider")),
        "expected both fallback plate and divider failures, got: {chrome_violations:?}"
    );
}

// ---------------------------------------------------------------------------
// 2. Popup fit, clipping, pixel envelope, and text width gate
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum MatrixCell {
    Manual,
    PeekArmed,
    Peek,
    HoverWorkspace,
    HoverWindow,
    Urgent,
    Drag,
    TitlesStacked,
    TitlesStackedUpper,
    TitlesOff,
    Floating,
    Scale2,
    NarrowCanvas,
    NarrowStacked,
    LongLabels,
    UrgentRing,
    UrgentGlow,
    UrgentBadge,
}

const MATRIX_CELLS: [(&str, MatrixCell); 18] = [
    ("manual", MatrixCell::Manual),
    ("peek-armed", MatrixCell::PeekArmed),
    ("peek", MatrixCell::Peek),
    ("hover-workspace", MatrixCell::HoverWorkspace),
    ("hover-window", MatrixCell::HoverWindow),
    ("urgent", MatrixCell::Urgent),
    ("drag", MatrixCell::Drag),
    ("titles-stacked", MatrixCell::TitlesStacked),
    ("titles-stacked-upper", MatrixCell::TitlesStackedUpper),
    ("titles-off", MatrixCell::TitlesOff),
    ("floating", MatrixCell::Floating),
    ("scale2", MatrixCell::Scale2),
    ("narrow-canvas", MatrixCell::NarrowCanvas),
    ("narrow-stacked", MatrixCell::NarrowStacked),
    ("long-labels", MatrixCell::LongLabels),
    ("urgent-ring", MatrixCell::UrgentRing),
    ("urgent-glow", MatrixCell::UrgentGlow),
    ("urgent-badge", MatrixCell::UrgentBadge),
];

fn build_snapshot(
    urgent: bool,
    stacked: bool,
    floating: bool,
    long_titles: bool,
    long_outputs: bool,
) -> Snapshot {
    let host_name = if long_outputs { LONG_HOST } else { HOST };
    let secondary_name = if long_outputs {
        LONG_SECONDARY
    } else {
        "eDP-1"
    };
    let (files_column, files_row, code_column) = if stacked { (1, 1, 2) } else { (2, 0, 3) };
    let t1 = if long_titles { LONG_TITLE } else { "Terminal" };
    let t2 = if long_titles {
        LONG_TITLE
    } else {
        "Firefox Web Browser"
    };
    let t3 = if long_titles { LONG_TITLE } else { "Files" };
    let window = |id: u64, ws: u64, app: &str, title: &str, column: usize, row: usize| {
        json!({
            "id": id,
            "workspace_id": ws,
            "app_id": app,
            "title": title,
            "focused": id == 1,
            "urgent": urgent && id == 12,
            "column": column,
            "row": row
        })
    };
    let mut ws1_windows = vec![
        window(1, 1, "kitty", t1, 0, 0),
        window(2, 1, "firefox", t2, 1, 0),
        window(3, 1, "org.gnome.Nautilus", t3, files_column, files_row),
        window(4, 1, "code", "Visual Studio Code", code_column, 0),
    ];
    if floating {
        ws1_windows.push(json!({
            "id": 5,
            "workspace_id": 1,
            "app_id": "org.gnome.Calculator",
            "title": "Calculator",
            "focused": false,
            "urgent": false,
            "floating": true
        }));
    }
    let value = json!({
        "generation": 1,
        "focused_window": 1,
        "outputs": [
            {
                "name": host_name,
                "x": 0,
                "y": 0,
                "width": 2560,
                "height": 1440,
                "workspaces": [
                    {
                        "id": 1, "index": 1, "active": true, "focused": true, "active_window": 1,
                        "windows": ws1_windows
                    },
                    {
                        "id": 2, "index": 2, "active": false, "focused": false, "active_window": 11,
                        "urgent": urgent,
                        "windows": [
                            window(11, 2, "org.gnome.TextEditor", "Text Editor", 0, 0),
                            window(12, 2, "thunderbird", "Mail", 1, 0)
                        ]
                    },
                    {
                        "id": 3, "index": 3, "active": false, "focused": false,
                        "windows": []
                    }
                ]
            },
            {
                "name": secondary_name,
                "x": 2560,
                "y": 0,
                "width": 1920,
                "height": 1200,
                "workspaces": [
                    {
                        "id": 4, "index": 1, "active": true, "focused": false, "active_window": 21,
                        "windows": [window(21, 4, "org.gnome.Settings", "Settings", 0, 0)]
                    }
                ]
            }
        ]
    });
    snapshot_from_json(&value).expect("matrix snapshot parses")
}

fn rect_contains_rect(outer: Rect, inner: Rect, eps: f32) -> bool {
    inner.x >= outer.x - eps
        && inner.y >= outer.y - eps
        && inner.x + inner.width <= outer.x + outer.width + eps
        && inner.y + inner.height <= outer.y + outer.height + eps
}

#[derive(Debug, Clone, Copy)]
struct DeviceBox {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl DeviceBox {
    fn contains_pixel(self, x: u32, y: u32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

fn panel_chrome_envelope(
    panel: Rect,
    style: &StyleConfig,
    scale: u32,
    device_w: u32,
    device_h: u32,
) -> DeviceBox {
    let s = scale as f32;
    let spread = style.shadow_spread.max(0.0);
    let offset = style.shadow_offset;
    let border_w = style.border_width.max(0.0);
    let pad_x = (spread * 0.5 + border_w + 2.0).ceil();
    let pad_top = ((spread * 0.5 - offset).max(0.0) + border_w + 2.0).ceil();
    let pad_bottom = ((spread * 0.5 + offset).max(0.0) + border_w + 2.0).ceil();

    let x0 = ((panel.x - pad_x) * s).floor().clamp(0.0, device_w as f32) as u32;
    let y0 = ((panel.y - pad_top) * s)
        .floor()
        .clamp(0.0, device_h as f32) as u32;
    let x1 = ((panel.x + panel.width + pad_x) * s)
        .ceil()
        .clamp(0.0, device_w as f32) as u32;
    let y1 = ((panel.y + panel.height + pad_bottom) * s)
        .ceil()
        .clamp(0.0, device_h as f32) as u32;
    DeviceBox { x0, y0, x1, y1 }
}

fn drag_ghost_envelope(
    drag: &DragVisual,
    surface: &SurfaceInfo,
    style: &StyleConfig,
    scale: u32,
    device_w: u32,
    device_h: u32,
) -> DeviceBox {
    let s = scale as f32;
    let x = (drag.global_x - surface.global_x) as f32;
    let y = (drag.global_y - surface.global_y) as f32;
    let half = style.icon_size.max(28) as f32 * 0.5 + 5.0 + 6.0;
    let x0 = ((x - half) * s).floor().clamp(0.0, device_w as f32) as u32;
    let y0 = ((y - half) * s).floor().clamp(0.0, device_h as f32) as u32;
    let x1 = ((x + half) * s).ceil().clamp(0.0, device_w as f32) as u32;
    let y1 = ((y + half) * s).ceil().clamp(0.0, device_h as f32) as u32;
    DeviceBox { x0, y0, x1, y1 }
}

fn canvas_device_boxes(
    zones: &[HitZone],
    scale: u32,
    device_w: u32,
    device_h: u32,
) -> Vec<DeviceBox> {
    let s = scale as f32;
    let mut seen: Vec<Rect> = Vec::new();
    for zone in zones {
        if let HitTarget::Canvas { rect, .. } = zone.target
            && !seen.iter().any(|r| {
                (r.x - rect.x).abs() < 0.1
                    && (r.y - rect.y).abs() < 0.1
                    && (r.width - rect.width).abs() < 0.1
                    && (r.height - rect.height).abs() < 0.1
            })
        {
            seen.push(rect);
        }
    }
    seen.into_iter()
        .map(|canvas| {
            // Allow 1 logical px anti-alias tolerance around canvas edges.
            let x0 = ((canvas.x - 1.0) * s).floor().clamp(0.0, device_w as f32) as u32;
            let y0 = ((canvas.y - 1.0) * s).floor().clamp(0.0, device_h as f32) as u32;
            let x1 = ((canvas.x + canvas.width + 1.0) * s)
                .ceil()
                .clamp(0.0, device_w as f32) as u32;
            let y1 = ((canvas.y + canvas.height + 1.0) * s)
                .ceil()
                .clamp(0.0, device_h as f32) as u32;
            DeviceBox { x0, y0, x1, y1 }
        })
        .collect()
}

fn perturb_color(color: StyleColor) -> StyleColor {
    let [r, g, b, _] = color.to_rgba8();
    StyleColor::parse(&format!(
        "#ff{:02x}{:02x}{:02x}",
        r ^ 0x80,
        g ^ 0x80,
        b ^ 0x80
    ))
    .expect("perturbed hex color parses")
}

fn with_perturbed_text_colors(config: &Config) -> Config {
    let mut perturbed = config.clone();
    perturbed.style.text = perturb_color(config.style.text);
    perturbed.style.muted = perturb_color(config.style.muted);
    perturbed
}

fn rect_contains_point(rect: Rect, x: f32, y: f32) -> bool {
    x >= rect.x && y >= rect.y && x < rect.x + rect.width && y < rect.y + rect.height
}

#[derive(Clone, Copy)]
struct StackedIconCheck {
    window_id: u64,
    icon: Rect,
    max_right_x: Option<f32>,
}

struct TextBoundsInput<'a> {
    label: &'a str,
    kind: &'a str,
    with_text: &'a [u8],
    without_text: &'a [u8],
    surface_width: u32,
    surface_height: u32,
    scale: u32,
    zones: &'a [HitZone],
    stacked_icons: &'a [StackedIconCheck],
    ignore_rects: &'a [Rect],
}

/// Real pixel-diff check for painted text (`show_titles` or `show_labels`):
/// 1. Painted diff pixels must be non-empty (cannot cheat by dropping text).
/// 2. Every painted diff pixel must stay inside a canvas rect (+1 logical px AA tolerance).
/// 3. For every visible stacked row in `stacked_icons`, diff pixels must exist to
///    the right of that row's icon (`x > icon.x + icon.width`) and strictly before
///    any following column (`x < max_right_x`, enforcing `UX_SPEC.md:515-517`).
fn check_text_pixel_bounds(input: &TextBoundsInput<'_>) -> Vec<String> {
    let device_w = input.surface_width * input.scale;
    let device_h = input.surface_height * input.scale;
    let canvases = canvas_device_boxes(input.zones, input.scale, device_w, device_h);
    let mut violations = Vec::new();
    let mut diff_count = 0usize;
    let mut outside_pixel: Option<(u32, u32)> = None;
    let mut right_of_stacked_counts = vec![0usize; input.stacked_icons.len()];
    let s = input.scale as f32;

    let row_bytes = device_w as usize * 4;
    const CHUNK_PX: usize = 64;
    const CHUNK_BYTES: usize = CHUNK_PX * 4;

    for y in 0..device_h {
        let row_off = y as usize * row_bytes;
        let row_with = &input.with_text[row_off..row_off + row_bytes];
        let row_without = &input.without_text[row_off..row_off + row_bytes];
        if row_with == row_without {
            continue;
        }
        let ly = y as f32 / s;
        for (chunk_idx, (cw, cwo)) in row_with
            .chunks(CHUNK_BYTES)
            .zip(row_without.chunks(CHUNK_BYTES))
            .enumerate()
        {
            if cw == cwo {
                continue;
            }
            let base_x = (chunk_idx * CHUNK_PX) as u32;
            for (px_idx, (pw, pwo)) in cw
                .as_chunks::<4>()
                .0
                .iter()
                .zip(cwo.as_chunks::<4>().0.iter())
                .enumerate()
            {
                if pw == pwo {
                    continue;
                }
                let x = base_x + px_idx as u32;
                let lx = x as f32 / s;
                if input
                    .ignore_rects
                    .iter()
                    .any(|rect| rect_contains_point(*rect, lx, ly))
                {
                    continue;
                }
                diff_count += 1;
                if !canvases.iter().any(|b| b.contains_pixel(x, y)) && outside_pixel.is_none() {
                    outside_pixel = Some((x, y));
                }
                for (idx, check) in input.stacked_icons.iter().enumerate() {
                    let icon = check.icon;
                    if lx > icon.x + icon.width
                        && check.max_right_x.is_none_or(|limit| lx < limit)
                        && ly >= icon.y - 2.0
                        && ly <= icon.y + icon.height + 2.0
                    {
                        right_of_stacked_counts[idx] += 1;
                    }
                }
            }
        }
    }

    if diff_count == 0 {
        violations.push(format!(
            "{}: no painted {} pixels found",
            input.label, input.kind
        ));
    }
    if let Some((ox, oy)) = outside_pixel {
        violations.push(format!(
            "{}: painted {} pixel ({ox}, {oy}) escapes canvas bounds",
            input.label, input.kind
        ));
    }
    for (idx, check) in input.stacked_icons.iter().enumerate() {
        if right_of_stacked_counts[idx] == 0 {
            let icon = check.icon;
            violations.push(format!(
                "{}: stacked window {} {} has no painted pixels to the right of stacked icon ({:.1},{:.1} {:.1}x{:.1})",
                input.label, check.window_id, input.kind, icon.x, icon.y, icon.width, icon.height
            ));
        }
    }
    violations
}

struct FrameGateInput<'a> {
    label: &'a str,
    surface_width: u32,
    surface_height: u32,
    scale: u32,
    style: &'a StyleConfig,
    zones: &'a [HitZone],
    pixels: &'a [u8],
    ghost_envelope: Option<DeviceBox>,
}

fn check_frame_fit_and_clipping(input: &FrameGateInput<'_>) -> Vec<String> {
    let mut violations = Vec::new();
    let surface_rect = Rect {
        x: 0.0,
        y: 0.0,
        width: input.surface_width as f32,
        height: input.surface_height as f32,
    };

    let Some(panel_zone) = input
        .zones
        .iter()
        .find(|zone| matches!(zone.target, HitTarget::Panel))
    else {
        violations.push(format!("{}: missing HitTarget::Panel", input.label));
        return violations;
    };
    let panel = panel_zone.rect;

    if panel.width <= 0.0 || panel.height <= 0.0 {
        violations.push(format!(
            "{}: non-positive panel rect {}x{}",
            input.label, panel.width, panel.height
        ));
    }
    if !rect_contains_rect(surface_rect, panel, EPSILON_PX) {
        violations.push(format!(
            "{}: panel rect ({:.1},{:.1} {:.1}x{:.1}) exceeds surface {}x{}",
            input.label,
            panel.x,
            panel.y,
            panel.width,
            panel.height,
            input.surface_width,
            input.surface_height
        ));
    }

    let mut canvases_by_ws: HashMap<u64, Rect> = HashMap::new();
    for zone in input.zones {
        if let HitTarget::Canvas { workspace_id, rect } = zone.target {
            canvases_by_ws.insert(workspace_id, rect);
        }
    }

    for zone in input.zones {
        match &zone.target {
            HitTarget::Panel => {}
            HitTarget::Workspace { .. }
            | HitTarget::Canvas { .. }
            | HitTarget::WorkspaceInsert { .. } => {
                // `clamp_rect` emits zero-area unhittable rects for scrolled-out
                // workspace rows (matching `golden/popup_layout.txt` and skipped
                // by `PopupPreview::render`). Every non-empty zone must stay
                // strictly inside `HitTarget::Panel`.
                if zone.rect.width <= 0.0 || zone.rect.height <= 0.0 {
                    continue;
                }
                if !rect_contains_rect(panel, zone.rect, EPSILON_PX) {
                    violations.push(format!(
                        "{}: zone {:?} ({:.1},{:.1} {:.1}x{:.1}) escapes panel ({:.1},{:.1} {:.1}x{:.1})",
                        input.label,
                        zone.target,
                        zone.rect.x,
                        zone.rect.y,
                        zone.rect.width,
                        zone.rect.height,
                        panel.x,
                        panel.y,
                        panel.width,
                        panel.height
                    ));
                }
            }
            HitTarget::Window {
                workspace_id,
                window_id,
                canvas,
                ..
            } => {
                if !rect_contains_rect(panel, zone.rect, EPSILON_PX) {
                    violations.push(format!(
                        "{}: window {window_id} hit rect ({:.1},{:.1} {:.1}x{:.1}) escapes panel ({:.1},{:.1} {:.1}x{:.1})",
                        input.label,
                        zone.rect.x,
                        zone.rect.y,
                        zone.rect.width,
                        zone.rect.height,
                        panel.x,
                        panel.y,
                        panel.width,
                        panel.height
                    ));
                }
                if let Some(canvas_rect) = canvas
                    && !rect_contains_rect(*canvas_rect, zone.rect, EPSILON_PX)
                {
                    violations.push(format!(
                        "{}: window {window_id} hit rect ({:.1},{:.1} {:.1}x{:.1}) escapes its canvas ({:.1},{:.1} {:.1}x{:.1})",
                        input.label,
                        zone.rect.x,
                        zone.rect.y,
                        zone.rect.width,
                        zone.rect.height,
                        canvas_rect.x,
                        canvas_rect.y,
                        canvas_rect.width,
                        canvas_rect.height
                    ));
                }
                if let Some(&ws_canvas) = canvases_by_ws.get(workspace_id)
                    && !rect_contains_rect(ws_canvas, zone.rect, EPSILON_PX)
                {
                    violations.push(format!(
                        "{}: window {window_id} hit rect ({:.1},{:.1} {:.1}x{:.1}) escapes workspace {workspace_id} canvas ({:.1},{:.1} {:.1}x{:.1})",
                        input.label,
                        zone.rect.x,
                        zone.rect.y,
                        zone.rect.width,
                        zone.rect.height,
                        ws_canvas.x,
                        ws_canvas.y,
                        ws_canvas.width,
                        ws_canvas.height
                    ));
                }
            }
        }
    }

    // Pixel-level envelope check.
    let device_w = input.surface_width * input.scale;
    let device_h = input.surface_height * input.scale;
    let panel_env = panel_chrome_envelope(panel, input.style, input.scale, device_w, device_h);
    let row_bytes = device_w as usize * 4;
    let zero_row = vec![0u8; row_bytes];
    let mut visible_pixels = 0usize;
    let mut leaked_pixel: Option<(u32, u32, u8)> = None;
    let check_span = |row: &[u8],
                      y: u32,
                      x0: u32,
                      x1: u32,
                      visible: &mut usize,
                      leaked: &mut Option<(u32, u32, u8)>| {
        if x0 >= x1 {
            return;
        }
        let b0 = x0 as usize * 4;
        let b1 = x1 as usize * 4;
        let slice = &row[b0..b1];
        if slice == &zero_row[..b1 - b0] {
            return;
        }
        for (idx, px) in slice.as_chunks::<4>().0.iter().enumerate() {
            let alpha = px[3];
            if alpha == 0 {
                continue;
            }
            *visible += 1;
            let x = x0 + idx as u32;
            let in_ghost = input
                .ghost_envelope
                .is_some_and(|env| env.contains_pixel(x, y));
            if !in_ghost && leaked.is_none() {
                *leaked = Some((x, y, alpha));
            }
        }
    };
    for y in 0..device_h {
        let row_off = y as usize * row_bytes;
        let row = &input.pixels[row_off..row_off + row_bytes];
        if row == zero_row.as_slice() {
            continue;
        }
        if y >= panel_env.y0 && y < panel_env.y1 {
            check_span(
                row,
                y,
                0,
                panel_env.x0,
                &mut visible_pixels,
                &mut leaked_pixel,
            );
            if visible_pixels == 0 && panel_env.x0 < panel_env.x1 {
                let b0 = panel_env.x0 as usize * 4;
                let b1 = panel_env.x1 as usize * 4;
                if row[b0..b1].as_chunks::<4>().0.iter().any(|px| px[3] != 0) {
                    visible_pixels += 1;
                }
            }
            check_span(
                row,
                y,
                panel_env.x1,
                device_w,
                &mut visible_pixels,
                &mut leaked_pixel,
            );
        } else {
            check_span(row, y, 0, device_w, &mut visible_pixels, &mut leaked_pixel);
        }
    }
    if visible_pixels == 0 {
        violations.push(format!(
            "{}: rendered frame has no visible pixels",
            input.label
        ));
    }
    if let Some((lx, ly, la)) = leaked_pixel {
        violations.push(format!(
            "{}: non-zero alpha pixel ({lx}, {ly}, a={la}) outside panel envelope [{},{}]..[{},{}]",
            input.label, panel_env.x0, panel_env.y0, panel_env.x1, panel_env.y1
        ));
    }

    violations
}

fn zone_center(renderer: &Renderer, pick: impl Fn(&HitTarget) -> bool) -> Option<(f64, f64)> {
    renderer
        .hit_zones(SURFACE)
        .iter()
        .find(|zone| pick(&zone.target))
        .map(|zone| {
            (
                f64::from(zone.rect.x + zone.rect.width * 0.5),
                f64::from(zone.rect.y + zone.rect.height * 0.5),
            )
        })
}

fn evaluate_matrix_cell(
    renderer: &mut Renderer,
    theme_name: &str,
    base_config: &Config,
    cell_name: &str,
    cell: MatrixCell,
) -> Vec<String> {
    let mut config = base_config.clone();
    config.animation.enabled = false;

    let urgent = matches!(
        cell,
        MatrixCell::Urgent
            | MatrixCell::UrgentRing
            | MatrixCell::UrgentGlow
            | MatrixCell::UrgentBadge
    );
    let stacked = matches!(
        cell,
        MatrixCell::TitlesStacked | MatrixCell::TitlesStackedUpper | MatrixCell::NarrowStacked
    );
    let floating = matches!(cell, MatrixCell::Floating);
    let long_titles = matches!(
        cell,
        MatrixCell::NarrowCanvas | MatrixCell::NarrowStacked | MatrixCell::LongLabels
    );
    let long_outputs = matches!(cell, MatrixCell::NarrowCanvas | MatrixCell::LongLabels);

    match cell {
        MatrixCell::TitlesOff => {
            config.popup.show_titles = false;
        }
        MatrixCell::NarrowCanvas | MatrixCell::NarrowStacked => {
            config.popup.outputs = PopupOutputs::Focused;
            config.popup.width = ConfigLength::pixels(180.0);
            config.popup.canvas_width = ConfigLength::pixels(160.0);
            config.popup.show_titles = true;
            config.popup.show_labels = matches!(cell, MatrixCell::NarrowCanvas);
        }
        MatrixCell::LongLabels => {
            config.popup.show_labels = true;
            config.popup.show_titles = true;
        }
        MatrixCell::UrgentRing => {
            config.style.urgent_indicator = UrgentIndicator::Ring;
        }
        MatrixCell::UrgentGlow => {
            config.style.urgent_indicator = UrgentIndicator::Glow;
        }
        MatrixCell::UrgentBadge => {
            config.style.urgent_indicator = UrgentIndicator::Badge;
        }
        _ => {}
    }

    let host_name = if long_outputs { LONG_HOST } else { HOST };
    let snapshot = build_snapshot(urgent, stacked, floating, long_titles, long_outputs);
    let (sel_ws, sel_win) = match cell {
        MatrixCell::Manual => (2, 12),
        MatrixCell::TitlesStacked | MatrixCell::NarrowStacked => (1, 3),
        MatrixCell::TitlesStackedUpper => (1, 2),
        MatrixCell::Floating => (1, 5),
        MatrixCell::Urgent
        | MatrixCell::UrgentRing
        | MatrixCell::UrgentGlow
        | MatrixCell::UrgentBadge => (2, 12),
        _ => (1, 1),
    };
    let visual = SelectionVisual {
        output: host_name.into(),
        workspace_id: sel_ws,
        window_id: Some(sel_win),
        anchors: HashMap::new(),
    };
    let scale: u32 = if matches!(cell, MatrixCell::Scale2) {
        2
    } else {
        1
    };
    let host = &snapshot.outputs[host_name];
    let (width, height) = (host.width as u32, host.height as u32);
    let surface = SurfaceInfo {
        id: SURFACE,
        kind: SurfaceKind::Popup,
        output: host_name.into(),
        global_x: 0.0,
        global_y: 0.0,
        width,
        height,
        configured: true,
        frame_ready: true,
        needs_full_redraw: true,
        scale_factor: scale as i32,
    };

    renderer.clear_hover(SURFACE);
    renderer.clear_popup_offsets();
    renderer.set_panel_input_active(matches!(
        cell,
        MatrixCell::Manual
            | MatrixCell::PeekArmed
            | MatrixCell::Drag
            | MatrixCell::TitlesStacked
            | MatrixCell::TitlesStackedUpper
            | MatrixCell::Floating
            | MatrixCell::Scale2
            | MatrixCell::NarrowCanvas
            | MatrixCell::NarrowStacked
    ));
    let open: HashSet<String> = snapshot.outputs.keys().cloned().collect();
    for _ in 0..3 {
        renderer.update_animations(&snapshot, &config, Some(&visual), &open);
    }
    renderer
        .render(&surface, &snapshot, &config, None, Some(&visual))
        .expect("initial popup render");

    let other_workspace = |target: &HitTarget| matches!(target, HitTarget::Workspace { workspace_id } if *workspace_id == 2);
    let drag = match cell {
        MatrixCell::HoverWorkspace => {
            let row = renderer
                .hit_zones(SURFACE)
                .iter()
                .find(|zone| other_workspace(&zone.target))
                .expect("workspace 2 row")
                .rect;
            renderer.update_hover(
                SURFACE,
                f64::from(row.x + 8.0),
                f64::from(row.y + row.height * 0.5),
            );
            None
        }
        MatrixCell::HoverWindow => {
            let (x, y) = zone_center(
                renderer,
                |target| matches!(target, HitTarget::Window { window_id, .. } if *window_id == 4),
            )
            .expect("window 4 icon");
            renderer.update_hover(SURFACE, x, y);
            None
        }
        MatrixCell::Drag => {
            let (x, y) = zone_center(renderer, other_workspace).expect("workspace 2 row");
            Some(DragVisual {
                window_id: 2,
                app_id: "firefox".into(),
                global_x: x,
                global_y: y,
                target_workspace: Some(2),
                insert: None,
                invalid: false,
            })
        }
        _ => None,
    };
    for _ in 0..3 {
        renderer.update_animations(&snapshot, &config, Some(&visual), &open);
    }
    let pixels = renderer
        .render(&surface, &snapshot, &config, drag.as_ref(), Some(&visual))
        .expect("final popup render")
        .pixels
        .to_vec();
    let zones = renderer.hit_zones(SURFACE).to_vec();

    let ghost_envelope = drag.as_ref().map(|d| {
        drag_ghost_envelope(
            d,
            &surface,
            &config.style,
            scale,
            width * scale,
            height * scale,
        )
    });
    let label = format!("{theme_name}/{cell_name}");
    let mut violations = check_frame_fit_and_clipping(&FrameGateInput {
        label: &label,
        surface_width: width,
        surface_height: height,
        scale,
        style: &config.style,
        zones: &zones,
        pixels: &pixels,
        ghost_envelope,
    });

    // Real pixel-diff text bounds verification against rendered canvas rects.
    if config.popup.show_titles {
        if stacked {
            // Stacked columns reserve horizontal title space when `show_titles` is
            // enabled, so toggling `show_titles` shifts trailing columns. Perturb
            // `text` and `muted` colors with identical layout and mask out window
            // icon rects to isolate painted title glyphs cleanly.
            let cfg_recolored = with_perturbed_text_colors(&config);
            let recolored = renderer
                .render(
                    &surface,
                    &snapshot,
                    &cfg_recolored,
                    drag.as_ref(),
                    Some(&visual),
                )
                .expect("recolored-titles baseline render")
                .pixels
                .to_vec();
            let next_col_x = zones.iter().find_map(|zone| match zone.target {
                HitTarget::Window {
                    window_id: 4, rect, ..
                } => Some(rect.x),
                _ => None,
            });
            let stacked_icons: Vec<StackedIconCheck> = [2u64, 3u64]
                .into_iter()
                .filter_map(|id| {
                    zones.iter().find_map(|zone| match zone.target {
                        HitTarget::Window {
                            window_id, rect, ..
                        } if window_id == id => Some(StackedIconCheck {
                            window_id,
                            icon: rect,
                            max_right_x: next_col_x,
                        }),
                        _ => None,
                    })
                })
                .collect();
            if stacked_icons.len() < 2 {
                violations.push(format!(
                    "{label}: expected both stacked rows (ids 2 and 3) visible in hit zones, found {}",
                    stacked_icons.len()
                ));
            }
            let icon_rects: Vec<Rect> = zones
                .iter()
                .filter_map(|zone| match zone.target {
                    HitTarget::Window { rect, .. } => Some(rect),
                    _ => None,
                })
                .collect();
            violations.extend(check_text_pixel_bounds(&TextBoundsInput {
                label: &label,
                kind: "title",
                with_text: &pixels,
                without_text: &recolored,
                surface_width: width,
                surface_height: height,
                scale,
                zones: &zones,
                stacked_icons: &stacked_icons,
                ignore_rects: &icon_rects,
            }));
        } else {
            let mut cfg_no_titles = config.clone();
            cfg_no_titles.popup.show_titles = false;
            let without_titles = renderer
                .render(
                    &surface,
                    &snapshot,
                    &cfg_no_titles,
                    drag.as_ref(),
                    Some(&visual),
                )
                .expect("no-titles baseline render")
                .pixels
                .to_vec();
            violations.extend(check_text_pixel_bounds(&TextBoundsInput {
                label: &label,
                kind: "title",
                with_text: &pixels,
                without_text: &without_titles,
                surface_width: width,
                surface_height: height,
                scale,
                zones: &zones,
                stacked_icons: &[],
                ignore_rects: &[],
            }));
        }
    }
    if floating {
        let win5_rect = zones.iter().find_map(|zone| match zone.target {
            HitTarget::Window {
                window_id: 5, rect, ..
            } => Some(rect),
            _ => None,
        });
        if win5_rect.is_none() {
            violations.push(format!(
                "{label}: floating window 5 is missing from visible canvas hit zones"
            ));
        } else {
            // Confirm the floating indicator (disc + dashed ring) itself renders
            // visibly by comparing the exact same scene with window 5 tiled.
            let mut tiled_snapshot = snapshot.clone();
            if let Some(ws1) = tiled_snapshot
                .outputs
                .get_mut(host_name)
                .and_then(|o| o.workspaces.first_mut())
                && let Some(mut win) = ws1.floating.pop()
            {
                win.floating = false;
                let next_col = ws1.columns.keys().next_back().map_or(1, |c| c + 1);
                ws1.columns.entry(next_col).or_default().insert(1, win);
            }
            let tiled_pixels = renderer
                .render(
                    &surface,
                    &tiled_snapshot,
                    &config,
                    drag.as_ref(),
                    Some(&visual),
                )
                .expect("tiled comparison render")
                .pixels
                .to_vec();
            if pixels == tiled_pixels {
                violations.push(format!(
                    "{label}: floating window 5 rendered identically to tiled window (floating indicator invisible)"
                ));
            }
        }
    }
    if config.popup.show_labels {
        let mut cfg_no_labels = config.clone();
        cfg_no_labels.popup.show_labels = false;
        let without_labels = renderer
            .render(
                &surface,
                &snapshot,
                &cfg_no_labels,
                drag.as_ref(),
                Some(&visual),
            )
            .expect("no-labels baseline render")
            .pixels
            .to_vec();
        violations.extend(check_text_pixel_bounds(&TextBoundsInput {
            label: &label,
            kind: "label",
            with_text: &pixels,
            without_text: &without_labels,
            surface_width: width,
            surface_height: height,
            scale,
            zones: &zones,
            stacked_icons: &[],
            ignore_rects: &[],
        }));
    }

    violations
}

#[test]
fn popup_matrix_fits_without_clipping_or_overflow() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let themes = load_all_theme_configs();
    let jobs: Vec<(usize, usize)> = (0..themes.len())
        .flat_map(|ti| (0..MATRIX_CELLS.len()).map(move |ci| (ti, ci)))
        .collect();
    let workers = std::env::var("RUST_TEST_THREADS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map_or(4, std::num::NonZeroUsize::get)
                .min(4)
        })
        .min(jobs.len().max(1));
    let next_job = AtomicUsize::new(0);
    let per_job: Vec<std::sync::Mutex<Vec<String>>> = (0..jobs.len())
        .map(|_| std::sync::Mutex::new(Vec::new()))
        .collect();

    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                let mut renderer = Renderer::new();
                loop {
                    let idx = next_job.fetch_add(1, Ordering::Relaxed);
                    if idx >= jobs.len() {
                        break;
                    }
                    let (ti, ci) = jobs[idx];
                    let (ref theme_name, ref config) = themes[ti];
                    let (cell_name, cell) = MATRIX_CELLS[ci];
                    let res =
                        evaluate_matrix_cell(&mut renderer, theme_name, config, cell_name, cell);
                    if !res.is_empty() {
                        *per_job[idx].lock().expect("matrix lock") = res;
                    }
                }
            });
        }
    });

    let violations: Vec<String> = per_job
        .into_iter()
        .flat_map(|m| m.into_inner().expect("matrix lock"))
        .collect();
    assert!(
        violations.is_empty(),
        "popup fit & clipping gate failed with {} violation(s):\n{}",
        violations.len(),
        violations.join("\n")
    );
}

#[test]
fn seeded_clipping_violation_fails_gate() {
    let style = StyleConfig::default();
    let panel = Rect {
        x: 100.0,
        y: 100.0,
        width: 200.0,
        height: 150.0,
    };
    let canvas = Rect {
        x: 110.0,
        y: 110.0,
        width: 180.0,
        height: 130.0,
    };
    let (w, h) = (400u32, 350u32);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    // Draw one valid pixel inside the panel so frame is non-blank.
    let inside_off = ((150 * w + 150) * 4) as usize;
    pixels[inside_off + 3] = 255;

    // 1. Out-of-bounds window zone escaping both its canvas and panel.
    let bad_zones = vec![
        HitZone {
            rect: panel,
            target: HitTarget::Panel,
        },
        HitZone {
            rect: canvas,
            target: HitTarget::Canvas {
                workspace_id: 1,
                rect: canvas,
            },
        },
        HitZone {
            rect: Rect {
                x: 280.0,
                y: 120.0,
                width: 40.0,
                height: 40.0,
            },
            target: HitTarget::Window {
                workspace_id: 1,
                window_id: 1,
                rect: Rect {
                    x: 280.0,
                    y: 120.0,
                    width: 40.0,
                    height: 40.0,
                },
                canvas: Some(canvas),
            },
        },
    ];
    let zone_violations = check_frame_fit_and_clipping(&FrameGateInput {
        label: "seeded-bad-zone",
        surface_width: w,
        surface_height: h,
        scale: 1,
        style: &style,
        zones: &bad_zones,
        pixels: &pixels,
        ghost_envelope: None,
    });
    assert!(
        zone_violations.iter().any(|v| v.contains("escapes panel"))
            && zone_violations
                .iter()
                .any(|v| v.contains("escapes its canvas")),
        "expected zone escape violations, got: {zone_violations:?}"
    );

    // 2. Non-zero alpha pixel leaking outside panel + shadow + border envelope.
    let mut leaked_pixels = pixels.clone();
    let leak_off = ((5 * w + 5) * 4) as usize;
    leaked_pixels[leak_off + 3] = 200;
    let good_zones = vec![
        HitZone {
            rect: panel,
            target: HitTarget::Panel,
        },
        HitZone {
            rect: canvas,
            target: HitTarget::Canvas {
                workspace_id: 1,
                rect: canvas,
            },
        },
    ];
    let pixel_violations = check_frame_fit_and_clipping(&FrameGateInput {
        label: "seeded-leaked-pixel",
        surface_width: w,
        surface_height: h,
        scale: 1,
        style: &style,
        zones: &good_zones,
        pixels: &leaked_pixels,
        ghost_envelope: None,
    });
    assert!(
        pixel_violations
            .iter()
            .any(|v| v.contains("outside panel envelope")),
        "expected pixel envelope violation, got: {pixel_violations:?}"
    );

    // 3. Real pixel-diff text bounds violations: dropped title, canvas escape,
    // and stacked title missing pixels to the right of its icon.
    let dropped_violations = check_text_pixel_bounds(&TextBoundsInput {
        label: "seeded-dropped-title",
        kind: "title",
        with_text: &pixels,
        without_text: &pixels,
        surface_width: w,
        surface_height: h,
        scale: 1,
        zones: &good_zones,
        stacked_icons: &[],
        ignore_rects: &[],
    });
    assert!(
        dropped_violations
            .iter()
            .any(|v| v.contains("no painted title pixels")),
        "expected dropped title violation, got: {dropped_violations:?}"
    );

    let mut escaped_text = pixels.clone();
    let escape_off = ((120 * w + 310) * 4) as usize;
    escaped_text[escape_off] = 255;
    escaped_text[escape_off + 3] = 255;
    let escape_violations = check_text_pixel_bounds(&TextBoundsInput {
        label: "seeded-escaped-title",
        kind: "title",
        with_text: &escaped_text,
        without_text: &pixels,
        surface_width: w,
        surface_height: h,
        scale: 1,
        zones: &good_zones,
        stacked_icons: &[],
        ignore_rects: &[],
    });
    assert!(
        escape_violations
            .iter()
            .any(|v| v.contains("escapes canvas bounds")),
        "expected canvas escape text violation, got: {escape_violations:?}"
    );

    let mut one_row_only = pixels.clone();
    // Paint text only to the right of lower stacked row (id 3); upper row (id 2) is dropped.
    let lower_right_off = ((190 * w + 172) * 4) as usize;
    one_row_only[lower_right_off] = 255;
    one_row_only[lower_right_off + 3] = 255;
    let stacked_checks = [
        StackedIconCheck {
            window_id: 2,
            icon: Rect {
                x: 130.0,
                y: 130.0,
                width: 32.0,
                height: 32.0,
            },
            max_right_x: Some(250.0),
        },
        StackedIconCheck {
            window_id: 3,
            icon: Rect {
                x: 130.0,
                y: 174.0,
                width: 32.0,
                height: 32.0,
            },
            max_right_x: Some(250.0),
        },
    ];
    let stacked_violations = check_text_pixel_bounds(&TextBoundsInput {
        label: "seeded-stacked-dropped-upper",
        kind: "title",
        with_text: &one_row_only,
        without_text: &pixels,
        surface_width: w,
        surface_height: h,
        scale: 1,
        zones: &good_zones,
        stacked_icons: &stacked_checks,
        ignore_rects: &[],
    });
    assert!(
        stacked_violations
            .iter()
            .any(|v| v.contains("stacked window 2") && v.contains("to the right of stacked icon")),
        "expected dropped upper stacked row violation, got: {stacked_violations:?}"
    );
}

// ---------------------------------------------------------------------------
// 3. Embedded daemon font glyph coverage gate
// ---------------------------------------------------------------------------

fn load_embedded_daemon_font() -> Font {
    let font_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/NotoSans-Regular.ttf");
    let bytes = std::fs::read(&font_path).expect("read embedded NotoSans-Regular.ttf");
    Font::from_bytes(bytes.as_slice(), FontSettings::default())
        .expect("parse embedded NotoSans-Regular.ttf")
}

fn missing_daemon_glyphs(font: &Font, text: &str) -> Vec<char> {
    let mut missing = Vec::new();
    for ch in text.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if font.lookup_glyph_index(ch) == 0 && !missing.contains(&ch) {
            missing.push(ch);
        }
    }
    missing
}

#[test]
fn daemon_embedded_font_covers_ui_glyphs() {
    let font = load_embedded_daemon_font();
    let ascii_printable: String = (0x20u8..=0x7Eu8).map(char::from).collect();
    let samples = [
        ("ascii_printable", ascii_printable.as_str()),
        ("ellipsis", "…"),
        ("fallback_question", "?"),
        ("connectors", "DP-1 HDMI-A-1 eDP-1 VGA-1 DisplayPort-2"),
        (
            "sample_titles",
            "Terminal Firefox Web Browser Files Visual Studio Code Text Editor Mail Settings",
        ),
        ("long_title", LONG_TITLE),
        ("truncated_title", "A Very Long Applic…"),
    ];

    let mut missing = Vec::new();
    for (name, sample) in samples {
        for ch in missing_daemon_glyphs(&font, sample) {
            missing.push(format!("{name}: U+{:04X} ({ch:?})", ch as u32));
        }
    }
    assert!(
        missing.is_empty(),
        "embedded NotoSans-Regular.ttf is missing required daemon glyphs:\n{}",
        missing.join("\n")
    );
}

#[test]
fn seeded_missing_daemon_glyph_fails_gate() {
    let font = load_embedded_daemon_font();
    // Powerline PUA glyph and CJK ideograph are absent from Latin-only NotoSans-Regular.ttf.
    let missing = missing_daemon_glyphs(&font, "Label \u{E0B0} \u{4E2D}");
    assert!(
        missing.contains(&'\u{E0B0}') && missing.contains(&'\u{4E2D}'),
        "seeded missing glyphs must be flagged; got: {missing:?}"
    );
}

// ---------------------------------------------------------------------------
// 4. Pixel-diff title-vs-icon collision gate (non-tautological renderer check)
// ---------------------------------------------------------------------------

/// Per-scene pixel-overlap ceilings (zero waivers after Track V-Fix R2 landed).
/// Every tested scene must achieve 0 px title-vs-icon / hover-outline overlap.
const KNOWN_TITLE_OVERLAP_CEILINGS: &[(&str, usize)] = &[];

fn count_diff_pixels_in_rect(
    with_titles: &[u8],
    without_titles: &[u8],
    width: u32,
    height: u32,
    rect: Rect,
) -> usize {
    let x0 = (rect.x.floor() as i32).clamp(0, width as i32) as u32;
    let y0 = (rect.y.floor() as i32).clamp(0, height as i32) as u32;
    let x1 = ((rect.x + rect.width).ceil() as i32).clamp(0, width as i32) as u32;
    let y1 = ((rect.y + rect.height).ceil() as i32).clamp(0, height as i32) as u32;
    let stride = width as usize * 4;
    let mut diffs = 0usize;
    for y in y0..y1 {
        let row_off = y as usize * stride;
        for x in x0..x1 {
            let off = row_off + x as usize * 4;
            if with_titles[off..off + 4] != without_titles[off..off + 4] {
                diffs += 1;
            }
        }
    }
    diffs
}

fn count_dual_diff_pixels(a: &[u8], b: &[u8], c: &[u8]) -> usize {
    const CHUNK: usize = 4096;
    let mut count = 0usize;
    for ((ca, cb), cc) in a.chunks(CHUNK).zip(b.chunks(CHUNK)).zip(c.chunks(CHUNK)) {
        if ca == cb || cb == cc {
            continue;
        }
        count += ca
            .as_chunks::<4>()
            .0
            .iter()
            .zip(cb.as_chunks::<4>().0.iter())
            .zip(cc.as_chunks::<4>().0.iter())
            .filter(|((pa, pb), pc)| pa != pb && pb != pc)
            .count();
    }
    count
}

fn rects_match(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() < 0.01
        && (a.y - b.y).abs() < 0.01
        && (a.width - b.width).abs() < 0.01
        && (a.height - b.height).abs() < 0.01
}

fn pixel_rgb_delta(a: &[u8], b: &[u8]) -> u16 {
    a[0].abs_diff(b[0]) as u16 + a[1].abs_diff(b[1]) as u16 + a[2].abs_diff(b[2]) as u16
}

struct ShiftedOverlapInput<'a> {
    with_titles: &'a [u8],
    with_recolored: &'a [u8],
    without_titles: &'a [u8],
    without_recolored: &'a [u8],
    width: u32,
    height: u32,
    rect_with: Rect,
    rect_without: Rect,
}

/// Detect title pixels overlapping a window whose icon rect shifted horizontally
/// when `show_titles` reserved stacked title space, without false positives from
/// either the icon's shift or its own fallback-icon glyph.
fn count_shifted_title_overlap_in_rect(input: &ShiftedOverlapInput<'_>) -> usize {
    let w_px = input.rect_with.width.ceil().max(0.0) as i32;
    let h_px = input.rect_with.height.ceil().max(0.0) as i32;
    let x0_with = input.rect_with.x.floor() as i32;
    let y0_with = input.rect_with.y.floor() as i32;
    let x0_without = input.rect_without.x.floor() as i32;
    let y0_without = input.rect_without.y.floor() as i32;
    let stride = input.width as usize * 4;
    let mut diffs = 0usize;
    for dy in 0..h_px {
        let yw = y0_with + dy;
        let yo = y0_without + dy;
        if yw < 0 || yw >= input.height as i32 {
            continue;
        }
        for dx in 0..w_px {
            let xw = x0_with + dx;
            let xo = x0_without + dx;
            if xw < 0 || xw >= input.width as i32 {
                continue;
            }
            let off_w = yw as usize * stride + xw as usize * 4;
            let delta_w = pixel_rgb_delta(
                &input.with_titles[off_w..off_w + 4],
                &input.with_recolored[off_w..off_w + 4],
            );
            if delta_w == 0 {
                continue;
            }
            let delta_o =
                if xo >= 0 && xo < input.width as i32 && yo >= 0 && yo < input.height as i32 {
                    let off_o = yo as usize * stride + xo as usize * 4;
                    pixel_rgb_delta(
                        &input.without_titles[off_o..off_o + 4],
                        &input.without_recolored[off_o..off_o + 4],
                    )
                } else {
                    0
                };
            if delta_o == 0 || delta_w > delta_o + 4 {
                diffs += 1;
            }
        }
    }
    diffs
}

struct TitleOverlapReport {
    total_px: usize,
    details: Vec<String>,
}

fn check_title_overlap(
    renderer: &mut Renderer,
    cell_name: &str,
    config: &Config,
    stacked: bool,
    narrow: bool,
    hover_workspace: bool,
    sel: (u64, u64),
) -> TitleOverlapReport {
    let mut base = config.clone();
    base.animation.enabled = false;
    if narrow {
        base.popup.canvas_width = ConfigLength::pixels(160.0);
        base.popup.canvas_height = ConfigLength::pixels(120.0);
    }
    let snapshot = build_snapshot(false, stacked, false, narrow, false);
    let visual = SelectionVisual {
        output: HOST.into(),
        workspace_id: sel.0,
        window_id: Some(sel.1),
        anchors: HashMap::new(),
    };
    let host = &snapshot.outputs[HOST];
    let (width, height) = (host.width as u32, host.height as u32);
    let surface = SurfaceInfo {
        id: SURFACE,
        kind: SurfaceKind::Popup,
        output: HOST.into(),
        global_x: 0.0,
        global_y: 0.0,
        width,
        height,
        configured: true,
        frame_ready: true,
        needs_full_redraw: true,
        scale_factor: 1,
    };
    let open: HashSet<String> = snapshot.outputs.keys().cloned().collect();

    let mut render = |show_titles: bool,
                      with_hover: bool,
                      recolor: bool|
     -> (Vec<u8>, Vec<HitZone>) {
        let mut cfg = if recolor {
            with_perturbed_text_colors(&base)
        } else {
            base.clone()
        };
        cfg.popup.show_titles = show_titles;
        renderer.clear_hover(SURFACE);
        renderer.clear_popup_offsets();
        renderer.set_panel_input_active(true);
        for _ in 0..3 {
            renderer.update_animations(&snapshot, &cfg, Some(&visual), &open);
        }
        renderer
            .render(&surface, &snapshot, &cfg, None, Some(&visual))
            .expect("initial title overlap render");
        if with_hover {
            let row = renderer
                .hit_zones(SURFACE)
                .iter()
                .find(|zone| matches!(zone.target, HitTarget::Workspace { workspace_id } if workspace_id == 2))
                .expect("workspace 2 row")
                .rect;
            renderer.update_hover(
                SURFACE,
                f64::from(row.x + 8.0),
                f64::from(row.y + row.height * 0.5),
            );
            for _ in 0..3 {
                renderer.update_animations(&snapshot, &cfg, Some(&visual), &open);
            }
        }
        let pixels = renderer
            .render(&surface, &snapshot, &cfg, None, Some(&visual))
            .expect("title overlap probe renders")
            .pixels
            .to_vec();
        let zones = renderer.hit_zones(SURFACE).to_vec();
        (pixels, zones)
    };

    let (with_titles, zones) = render(true, hover_workspace, false);
    let (without_titles, zones_without) = render(false, hover_workspace, false);
    let mut recolored_pair: Option<(Vec<u8>, Vec<u8>)> = None;
    let mut total_px = 0usize;
    let mut details = Vec::new();
    for zone in &zones {
        if let HitTarget::Window {
            window_id, rect, ..
        } = zone.target
        {
            let rect_without = zones_without.iter().find_map(|z| match z.target {
                HitTarget::Window {
                    window_id: id,
                    rect: r,
                    ..
                } if id == window_id => Some(r),
                _ => None,
            });
            let diff_px = if rect_without.is_some_and(|rw| rects_match(rect, rw)) {
                count_diff_pixels_in_rect(&with_titles, &without_titles, width, height, rect)
            } else {
                let (with_recolored, without_recolored) = recolored_pair.get_or_insert_with(|| {
                    (
                        render(true, hover_workspace, true).0,
                        render(false, hover_workspace, true).0,
                    )
                });
                count_shifted_title_overlap_in_rect(&ShiftedOverlapInput {
                    with_titles: &with_titles,
                    with_recolored,
                    without_titles: &without_titles,
                    without_recolored,
                    width,
                    height,
                    rect_with: rect,
                    rect_without: rect_without.unwrap_or(rect),
                })
            };
            if diff_px > 0 {
                total_px += diff_px;
                details.push(format!(
                    "{cell_name}: title pixels ({diff_px} px) overlap window {window_id} icon rect {rect:?}"
                ));
            }
        }
    }
    if hover_workspace {
        let (without_titles_no_hover, _) = render(false, false, false);
        let hover_overlap_px =
            count_dual_diff_pixels(&with_titles, &without_titles, &without_titles_no_hover);
        if hover_overlap_px > 0 {
            total_px += hover_overlap_px;
            details.push(format!(
                "{cell_name}: title pixels ({hover_overlap_px} px) overlap hovered workspace outline/highlight"
            ));
        }
    }
    TitleOverlapReport { total_px, details }
}

fn check_title_overlap_ceiling(
    cell_name: &str,
    report: &TitleOverlapReport,
    ceilings: &[(&str, usize)],
) -> Option<String> {
    let ceiling = ceilings
        .iter()
        .find(|&&(name, _)| name == cell_name)
        .map_or(0, |&(_, limit)| limit);
    if report.total_px > ceiling {
        Some(format!(
            "{cell_name}: {} overlap px exceeds ceiling {ceiling} ({})",
            report.total_px,
            report.details.join("; ")
        ))
    } else {
        None
    }
}

#[test]
fn popup_titles_do_not_overlap_window_icons() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let config = Config::default();
    let cases = [
        ("manual", false, false, false, (2, 12)),
        ("peek", false, false, false, (1, 1)),
        ("narrow-canvas", false, true, false, (1, 1)),
        ("titles-stacked", true, false, false, (1, 3)),
        ("titles-stacked-upper", true, false, false, (1, 2)),
        ("narrow-stacked", true, true, false, (1, 3)),
        ("narrow-stacked-upper", true, true, false, (1, 2)),
        ("hover-workspace", false, false, true, (1, 1)),
    ];
    let reports: Vec<Mutex<Option<TitleOverlapReport>>> =
        (0..cases.len()).map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    let workers = std::env::var("RUST_TEST_THREADS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map_or(4, std::num::NonZeroUsize::get)
                .min(4)
        })
        .min(cases.len().max(1));

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let mut renderer = Renderer::new();
                loop {
                    let idx = next.fetch_add(1, Ordering::Relaxed);
                    if idx >= cases.len() {
                        break;
                    }
                    let (name, stacked, narrow, hover_ws, sel) = cases[idx];
                    let report = check_title_overlap(
                        &mut renderer,
                        name,
                        &config,
                        stacked,
                        narrow,
                        hover_ws,
                        sel,
                    );
                    *reports[idx].lock().expect("title overlap lock") = Some(report);
                }
            });
        }
    });

    let mut violations = Vec::new();
    let mut seen_cases = HashSet::new();
    for ((name, _, _, _, _), slot) in cases.iter().zip(reports) {
        seen_cases.insert(*name);
        let report = slot
            .into_inner()
            .expect("title overlap lock")
            .expect("title overlap report");
        println!("TITLE OVERLAP {name}: {} px", report.total_px);
        if let Some(msg) = check_title_overlap_ceiling(name, &report, KNOWN_TITLE_OVERLAP_CEILINGS)
        {
            violations.push(msg);
        }
    }
    for &(name, _) in KNOWN_TITLE_OVERLAP_CEILINGS {
        if !seen_cases.contains(name) {
            violations.push(format!(
                "KNOWN_TITLE_OVERLAP_CEILINGS entry {name:?} did not match any tested cell"
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "popup title collision gate failed:\n{}",
        violations.join("\n")
    );
}

#[test]
fn seeded_title_icon_overlap_fails_gate() {
    let (w, h) = (80u32, 80u32);
    let without = vec![0u8; (w * h * 4) as usize];
    let mut with = without.clone();
    // Seed 1 title pixel inside icon rect (20..40, 20..40).
    let off = ((25 * w + 25) * 4) as usize;
    with[off] = 255;
    with[off + 3] = 255;
    let icon = Rect {
        x: 20.0,
        y: 20.0,
        width: 20.0,
        height: 20.0,
    };
    assert_eq!(count_diff_pixels_in_rect(&with, &without, w, h, icon), 1);
    assert_eq!(count_diff_pixels_in_rect(&without, &without, w, h, icon), 0);

    // Increasing above ceiling fails; decreasing to 0 passes.
    let regressed = TitleOverlapReport {
        total_px: 11,
        details: vec!["seeded".into()],
    };
    assert!(check_title_overlap_ceiling("seeded", &regressed, &[("seeded", 10)]).is_some());
    let improved = TitleOverlapReport {
        total_px: 0,
        details: Vec::new(),
    };
    assert!(check_title_overlap_ceiling("seeded", &improved, &[("seeded", 10)]).is_none());
}

#[test]
fn focus_rim_avoids_double_border_when_selected_window_is_hovered() {
    let snapshot = build_snapshot(false, false, false, false, false);
    let host = &snapshot.outputs[HOST];
    let (width, height) = (host.width as u32, host.height as u32);
    let surface = SurfaceInfo {
        id: SURFACE,
        kind: SurfaceKind::Popup,
        output: HOST.into(),
        global_x: 0.0,
        global_y: 0.0,
        width,
        height,
        configured: true,
        frame_ready: true,
        needs_full_redraw: true,
        scale_factor: 1,
    };
    let visual = SelectionVisual {
        output: HOST.into(),
        workspace_id: 1,
        window_id: Some(1),
        anchors: HashMap::new(),
    };
    let open: HashSet<String> = snapshot.outputs.keys().cloned().collect();

    let render_case = |renderer: &mut Renderer,
                       base: &Config,
                       focus_rim: bool,
                       icon_outline: bool,
                       hover_win: Option<u64>| {
        let mut cfg = base.clone();
        cfg.animation.enabled = false;
        cfg.style.focus_rim = focus_rim;
        cfg.style.icon_outline = icon_outline;
        renderer.clear_hover(SURFACE);
        renderer.clear_popup_offsets();
        renderer.set_panel_input_active(true);
        for _ in 0..3 {
            renderer.update_animations(&snapshot, &cfg, Some(&visual), &open);
        }
        renderer
            .render(&surface, &snapshot, &cfg, None, Some(&visual))
            .expect("initial focus-rim render");
        if let Some(target_id) = hover_win {
            let rect = renderer
                .hit_zones(SURFACE)
                .iter()
                .find_map(|zone| match zone.target {
                    HitTarget::Window {
                        window_id, rect, ..
                    } if window_id == target_id => Some(rect),
                    _ => None,
                })
                .expect("hovered window hit zone");
            renderer.update_hover(
                SURFACE,
                f64::from(rect.x + rect.width * 0.5),
                f64::from(rect.y + rect.height * 0.5),
            );
            for _ in 0..3 {
                renderer.update_animations(&snapshot, &cfg, Some(&visual), &open);
            }
        }
        let pixels = renderer
            .render(&surface, &snapshot, &cfg, None, Some(&visual))
            .expect("final focus-rim render")
            .pixels
            .to_vec();
        let zones = renderer.hit_zones(SURFACE).to_vec();
        (pixels, zones)
    };

    let expand = |rect: Rect, pad: f32| Rect {
        x: rect.x - pad,
        y: rect.y - pad,
        width: rect.width + pad * 2.0,
        height: rect.height + pad * 2.0,
    };
    let find_rect = |zones: &[HitZone], target_id: u64| {
        zones
            .iter()
            .find_map(|zone| match zone.target {
                HitTarget::Window {
                    window_id, rect, ..
                } if window_id == target_id => Some(rect),
                _ => None,
            })
            .expect("window rect")
    };

    let crisp_configs: Vec<_> = load_all_theme_configs()
        .into_iter()
        .filter(|(_, cfg)| cfg.style.focus_rim)
        .collect();
    assert!(
        crisp_configs.len() >= 4,
        "expected all four crisp presets with focus_rim=true"
    );

    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let workers = std::env::var("RUST_TEST_THREADS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map_or(4, std::num::NonZeroUsize::get)
                .min(4)
        })
        .min(crisp_configs.len().max(1));

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let mut renderer = Renderer::new();
                loop {
                    let idx = next.fetch_add(1, Ordering::Relaxed);
                    if idx >= crisp_configs.len() {
                        break;
                    }
                    let (ref name, ref cfg) = crisp_configs[idx];
                    let (unhovered_rim, zones) = render_case(&mut renderer, cfg, true, true, None);
                    let (unhovered_plain, _) = render_case(&mut renderer, cfg, false, true, None);
                    let sel_box = expand(find_rect(&zones, 1), 6.0);
                    let other_box = expand(find_rect(&zones, 4), 6.0);

                    assert!(
                        count_diff_pixels_in_rect(
                            &unhovered_rim,
                            &unhovered_plain,
                            width,
                            height,
                            sel_box
                        ) > 0,
                        "{name}: focus_rim should render on selected unhovered window"
                    );

                    // Selected + hovered with hover outline enabled: keep hover feedback, suppress focus_rim.
                    let (both_rim, _) = render_case(&mut renderer, cfg, true, true, Some(1));
                    let (both_plain, _) = render_case(&mut renderer, cfg, false, true, Some(1));
                    assert!(
                        count_diff_pixels_in_rect(
                            &both_rim,
                            &unhovered_rim,
                            width,
                            height,
                            sel_box
                        ) > 0,
                        "{name}: hover feedback must remain visible when hovering the selected window"
                    );
                    assert_eq!(
                        count_diff_pixels_in_rect(&both_rim, &both_plain, width, height, sel_box),
                        0,
                        "{name}: selected+hovered window must not stack focus_rim inside the hover outline"
                    );

                    // Selected + hovered with hover outline disabled: focus_rim stays visible.
                    let (no_outline_rim, _) = render_case(&mut renderer, cfg, true, false, Some(1));
                    let (no_outline_plain, _) =
                        render_case(&mut renderer, cfg, false, false, Some(1));
                    assert!(
                        count_diff_pixels_in_rect(
                            &no_outline_rim,
                            &no_outline_plain,
                            width,
                            height,
                            sel_box
                        ) > 0,
                        "{name}: focus_rim should stay visible when icon_outline is disabled"
                    );

                    // Unselected hovered window never receives focus_rim.
                    let (hover_other_rim, _) = render_case(&mut renderer, cfg, true, true, Some(4));
                    let (hover_other_plain, _) =
                        render_case(&mut renderer, cfg, false, true, Some(4));
                    assert_eq!(
                        count_diff_pixels_in_rect(
                            &hover_other_rim,
                            &hover_other_plain,
                            width,
                            height,
                            other_box
                        ),
                        0,
                        "{name}: unselected hovered window must not receive focus_rim"
                    );
                }
            });
        }
    });
}
