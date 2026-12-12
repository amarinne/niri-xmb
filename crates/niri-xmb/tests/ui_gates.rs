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
use niri_xmb::text::TextRenderer;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const WCAG_AA_NORMAL_TEXT: f64 = 4.5;
const EPSILON_PX: f32 = 0.5;
const HOST: &str = "DP-1";
const LONG_HOST: &str = "DP-1-VERY-LONG-OUTPUT-CONNECTOR-NAME";
const LONG_SECONDARY: &str = "eDP-1-SECONDARY-LONG-CONNECTOR-NAME";
const LONG_TITLE: &str = "A Very Long Application Window Title That Must Truncate Cleanly";
const SURFACE: usize = 1;

/// Known composite-only WCAG AA contrast waivers on owner-gated theme files.
/// Opaque contrast is still strictly gated at >= 4.5:1 for every theme.
/// Format: `(theme_name, fg_field, bg_field)`.
const KNOWN_COMPOSITE_LOW: &[(&str, &str, &str)] = &[
    ("liquid-glass", "muted", "background"),
    ("liquid-glass", "muted", "background_end"),
];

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
    known_composite_low: &[(&str, &str, &str)],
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
        let waived = known_composite_low
            .iter()
            .any(|&(t, fg, bg)| t == m.theme && fg == m.fg_name && bg == m.bg_name);
        let worst = m.worst_composite();
        if worst < WCAG_AA_NORMAL_TEXT && !waived {
            violations.push(format!(
                "{}: {} on {} composite contrast {:.2}:1 (black {:.2}, white {:.2}) < {:.1}:1",
                m.theme,
                m.fg_name,
                m.bg_name,
                worst,
                m.over_black,
                m.over_white,
                WCAG_AA_NORMAL_TEXT
            ));
        }
        if worst >= WCAG_AA_NORMAL_TEXT && waived {
            violations.push(format!(
                "{}: {} on {} passes composite contrast ({:.2}:1); remove stale KNOWN_COMPOSITE_LOW waiver",
                m.theme, m.fg_name, m.bg_name, worst
            ));
        }
    }
    (violations, measurements)
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_all_theme_configs() -> Vec<(String, Config)> {
    let root = repo_root();
    let example_path = root.join("config/niri-xmb.toml.example");
    let source = std::fs::read_to_string(&example_path).expect("read example config");
    let dir = example_path.parent().unwrap_or(Path::new("."));

    let mut configs = vec![("default".to_string(), Config::default())];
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
    configs
}

#[test]
fn popup_themes_meet_wcag_aa_contrast() {
    let mut violations = Vec::new();
    let mut seen_waivers = HashSet::new();

    for (name, config) in load_all_theme_configs() {
        let (theme_violations, measurements) =
            check_style_contrast_gate(&name, &config.style, KNOWN_COMPOSITE_LOW);
        for m in &measurements {
            if KNOWN_COMPOSITE_LOW
                .iter()
                .any(|&(t, fg, bg)| t == m.theme && fg == m.fg_name && bg == m.bg_name)
            {
                seen_waivers.insert((m.theme.clone(), m.fg_name, m.bg_name));
            }
        }
        violations.extend(theme_violations);
    }

    for &(t, fg, bg) in KNOWN_COMPOSITE_LOW {
        if !seen_waivers.contains(&(t.to_string(), fg, bg)) {
            violations.push(format!(
                "stale KNOWN_COMPOSITE_LOW entry ({t}, {fg}, {bg}) did not match any theme"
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

    // 2. Opaque passes (~4.51), but alpha-composited over black fails (< 4.5:1) when not waived.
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
    TitlesOff,
    Scale2,
    NarrowCanvas,
    NarrowStacked,
    LongLabels,
    UrgentRing,
    UrgentGlow,
    UrgentBadge,
}

const MATRIX_CELLS: [(&str, MatrixCell); 16] = [
    ("manual", MatrixCell::Manual),
    ("peek-armed", MatrixCell::PeekArmed),
    ("peek", MatrixCell::Peek),
    ("hover-workspace", MatrixCell::HoverWorkspace),
    ("hover-window", MatrixCell::HoverWindow),
    ("urgent", MatrixCell::Urgent),
    ("drag", MatrixCell::Drag),
    ("titles-stacked", MatrixCell::TitlesStacked),
    ("titles-off", MatrixCell::TitlesOff),
    ("scale2", MatrixCell::Scale2),
    ("narrow-canvas", MatrixCell::NarrowCanvas),
    ("narrow-stacked", MatrixCell::NarrowStacked),
    ("long-labels", MatrixCell::LongLabels),
    ("urgent-ring", MatrixCell::UrgentRing),
    ("urgent-glow", MatrixCell::UrgentGlow),
    ("urgent-badge", MatrixCell::UrgentBadge),
];

fn build_snapshot(urgent: bool, stacked: bool, long_titles: bool, long_outputs: bool) -> Snapshot {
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
                        "windows": [
                            window(1, 1, "kitty", t1, 0, 0),
                            window(2, 1, "firefox", t2, 1, 0),
                            window(3, 1, "org.gnome.Nautilus", t3, files_column, files_row),
                            window(4, 1, "code", "Visual Studio Code", code_column, 0)
                        ]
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

/// Mirror of the daemon's width-based truncation contract (`render::label`) to
/// verify measured text widths against each rendered canvas budget.
fn truncate_to_width(text: &mut TextRenderer, label: &str, max_width: f32, size: f32) -> String {
    if max_width <= 0.0 || label.is_empty() {
        return String::new();
    }
    if text.measure(label, size) <= max_width {
        return label.to_string();
    }
    const ELLIPSIS: &str = "…";
    if text.measure(ELLIPSIS, size) > max_width {
        return String::new();
    }
    let mut boundaries: Vec<usize> = label.char_indices().map(|(at, _)| at).collect();
    boundaries.push(label.len());
    let mut fits = 0usize;
    let mut over = boundaries.len() - 1;
    let mut candidate = String::with_capacity(label.len() + ELLIPSIS.len());
    while over - fits > 1 {
        let middle = fits + (over - fits) / 2;
        candidate.clear();
        candidate.push_str(&label[..boundaries[middle]]);
        candidate.push_str(ELLIPSIS);
        if text.measure(&candidate, size) <= max_width {
            fits = middle;
        } else {
            over = middle;
        }
    }
    if fits == 0 {
        ELLIPSIS.to_string()
    } else {
        format!("{}{ELLIPSIS}", &label[..boundaries[fits]])
    }
}

fn truncate_chars(label: &str, max_chars: usize) -> String {
    let mut chars = label.chars();
    let mut out = chars.by_ref().take(max_chars).collect::<String>();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

#[derive(Debug, Clone)]
struct TextBudgetCheck {
    kind: &'static str,
    rendered: String,
    measured_width: f32,
    budget_width: f32,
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
    text_checks: &'a [TextBudgetCheck],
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
    let mut visible_pixels = 0usize;
    let mut leaked_pixel: Option<(u32, u32, u8)> = None;
    for y in 0..device_h {
        let row_off = (y * device_w) as usize * 4;
        for x in 0..device_w {
            let alpha = input.pixels[row_off + x as usize * 4 + 3];
            if alpha == 0 {
                continue;
            }
            visible_pixels += 1;
            let in_panel = panel_env.contains_pixel(x, y);
            let in_ghost = input
                .ghost_envelope
                .is_some_and(|env| env.contains_pixel(x, y));
            if !in_panel && !in_ghost && leaked_pixel.is_none() {
                leaked_pixel = Some((x, y, alpha));
            }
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

    for check in input.text_checks {
        if check.measured_width > check.budget_width + EPSILON_PX {
            violations.push(format!(
                "{}: {} text {:?} measured {:.2}px exceeds canvas budget {:.2}px",
                input.label, check.kind, check.rendered, check.measured_width, check.budget_width
            ));
        }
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
    text: &mut TextRenderer,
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
    let stacked = matches!(cell, MatrixCell::TitlesStacked | MatrixCell::NarrowStacked);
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
    let snapshot = build_snapshot(urgent, stacked, long_titles, long_outputs);
    let (sel_ws, sel_win) = match cell {
        MatrixCell::Manual => (2, 12),
        MatrixCell::TitlesStacked | MatrixCell::NarrowStacked => (1, 3),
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

    // Verify title & output-label text budgets against actual rendered canvas rects.
    let mut text_checks = Vec::new();
    let mut canvas_by_ws: HashMap<u64, Rect> = HashMap::new();
    for zone in &zones {
        if let HitTarget::Canvas { workspace_id, rect } = zone.target {
            canvas_by_ws.insert(workspace_id, rect);
        }
    }
    if config.popup.show_labels {
        for output in snapshot.outputs.values() {
            let Some(ws) = output.workspaces.first() else {
                continue;
            };
            let Some(&canvas) = canvas_by_ws.get(&ws.id) else {
                continue;
            };
            let budget = (canvas.width - 12.0).max(0.0);
            let rendered =
                truncate_to_width(text, &output.name, budget, config.style.label_font_size);
            let measured = text.measure(&rendered, config.style.label_font_size);
            text_checks.push(TextBudgetCheck {
                kind: "output_label",
                rendered,
                measured_width: measured,
                budget_width: budget,
            });
        }
    }
    if config.popup.show_titles {
        for zone in &zones {
            if let HitTarget::Window {
                workspace_id,
                window_id,
                rect,
                canvas: Some(canvas),
            } = zone.target
                && let Some(window) = snapshot.window(window_id)
                && let Some(ws) = snapshot.workspace(workspace_id)
            {
                let size = config.style.title_font_size;
                if !window.floating && ws.max_stack() > 1 {
                    let x = rect.x + rect.width + 5.0;
                    let budget = (canvas.x + canvas.width - x).max(0.0);
                    let rendered = truncate_to_width(text, &window.title, budget, size);
                    let measured = text.measure(&rendered, size);
                    text_checks.push(TextBudgetCheck {
                        kind: "stacked_title",
                        rendered,
                        measured_width: measured,
                        budget_width: budget,
                    });
                } else if sel_win == window_id {
                    let capped = truncate_chars(&window.title, 18);
                    let budget = (canvas.width - 8.0).max(0.0);
                    let rendered = truncate_to_width(text, &capped, budget, size);
                    let measured = text.measure(&rendered, size);
                    text_checks.push(TextBudgetCheck {
                        kind: "selected_title",
                        rendered,
                        measured_width: measured,
                        budget_width: budget,
                    });
                }
            }
        }
    }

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
    check_frame_fit_and_clipping(&FrameGateInput {
        label: &label,
        surface_width: width,
        surface_height: height,
        scale,
        style: &config.style,
        zones: &zones,
        pixels: &pixels,
        ghost_envelope,
        text_checks: &text_checks,
    })
}

#[test]
fn popup_matrix_fits_without_clipping_or_overflow() {
    let mut renderer = Renderer::new();
    let mut text = TextRenderer::new();
    let mut violations = Vec::new();
    for (theme_name, config) in load_all_theme_configs() {
        for (cell_name, cell) in MATRIX_CELLS {
            violations.extend(evaluate_matrix_cell(
                &mut renderer,
                &theme_name,
                &config,
                cell_name,
                cell,
                &mut text,
            ));
        }
    }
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
        text_checks: &[],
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
    let good_zones = vec![HitZone {
        rect: panel,
        target: HitTarget::Panel,
    }];
    let pixel_violations = check_frame_fit_and_clipping(&FrameGateInput {
        label: "seeded-leaked-pixel",
        surface_width: w,
        surface_height: h,
        scale: 1,
        style: &style,
        zones: &good_zones,
        pixels: &leaked_pixels,
        ghost_envelope: None,
        text_checks: &[],
    });
    assert!(
        pixel_violations
            .iter()
            .any(|v| v.contains("outside panel envelope")),
        "expected pixel envelope violation, got: {pixel_violations:?}"
    );

    // 3. Overflowing text width exceeding canvas budget.
    let text_violations = check_frame_fit_and_clipping(&FrameGateInput {
        label: "seeded-overflow-text",
        surface_width: w,
        surface_height: h,
        scale: 1,
        style: &style,
        zones: &good_zones,
        pixels: &pixels,
        ghost_envelope: None,
        text_checks: &[TextBudgetCheck {
            kind: "selected_title",
            rendered: LONG_TITLE.to_string(),
            measured_width: 240.0,
            budget_width: 152.0,
        }],
    });
    assert!(
        text_violations
            .iter()
            .any(|v| v.contains("exceeds canvas budget")),
        "expected text budget violation, got: {text_violations:?}"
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

/// Shrink-only waivers for title pixels colliding with window icons on base `main`.
/// Track V fixes must eliminate these and remove the waivers; stale waivers fail.
const KNOWN_TITLE_OVERLAPS: &[&str] = &["titles-stacked", "narrow-stacked"];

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

fn check_title_icon_overlap(
    cell_name: &str,
    config: &Config,
    stacked: bool,
    narrow: bool,
    sel: (u64, u64),
) -> Vec<String> {
    let mut base = config.clone();
    base.animation.enabled = false;
    if narrow {
        base.popup.canvas_width = ConfigLength::pixels(160.0);
        base.popup.canvas_height = ConfigLength::pixels(120.0);
    }
    let snapshot = build_snapshot(false, stacked, narrow, false);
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

    let render = |show_titles: bool| -> (Vec<u8>, Vec<HitZone>) {
        let mut cfg = base.clone();
        cfg.popup.show_titles = show_titles;
        let mut renderer = Renderer::new();
        renderer.set_panel_input_active(true);
        for _ in 0..3 {
            renderer.update_animations(&snapshot, &cfg, Some(&visual), &open);
        }
        let pixels = renderer
            .render(&surface, &snapshot, &cfg, None, Some(&visual))
            .expect("title overlap probe renders")
            .pixels
            .to_vec();
        let zones = renderer.hit_zones(SURFACE).to_vec();
        (pixels, zones)
    };

    let (with_titles, zones) = render(true);
    let (without_titles, _) = render(false);
    let mut overlaps = Vec::new();
    for zone in &zones {
        if let HitTarget::Window {
            window_id, rect, ..
        } = zone.target
        {
            let diff_px =
                count_diff_pixels_in_rect(&with_titles, &without_titles, width, height, rect);
            if diff_px > 0 {
                overlaps.push(format!(
                    "{cell_name}: title pixels ({diff_px} px) overlap window {window_id} icon rect {rect:?}"
                ));
            }
        }
    }
    overlaps
}

#[test]
fn popup_titles_do_not_overlap_window_icons() {
    let config = Config::default();
    let cases = [
        ("manual", false, false, (2, 12)),
        ("peek", false, false, (1, 1)),
        ("narrow-canvas", false, true, (1, 1)),
        ("titles-stacked", true, false, (1, 3)),
        ("narrow-stacked", true, true, (1, 3)),
    ];
    let mut violations = Vec::new();
    let mut seen_waivers = HashSet::new();
    for (name, stacked, narrow, sel) in cases {
        let overlaps = check_title_icon_overlap(name, &config, stacked, narrow, sel);
        let waived = KNOWN_TITLE_OVERLAPS.contains(&name);
        if overlaps.is_empty() {
            if waived {
                violations.push(format!(
                    "{name}: zero title-icon overlaps; remove stale KNOWN_TITLE_OVERLAPS waiver"
                ));
            }
        } else if waived {
            seen_waivers.insert(name);
        } else {
            violations.extend(overlaps);
        }
    }
    for &waiver in KNOWN_TITLE_OVERLAPS {
        if !seen_waivers.contains(waiver) {
            violations.push(format!(
                "stale KNOWN_TITLE_OVERLAPS entry {waiver:?} did not match any overlapping cell"
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "popup title-icon collision gate failed:\n{}",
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
}
