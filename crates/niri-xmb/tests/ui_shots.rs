//! Headless popup matrix for UI review, driven by `scripts/ui-shots.sh`.
//! `popup_layout_matches_golden` always runs: it checks every state's hit-zone
//! geometry, which does not depend on installed fonts, against
//! `tests/golden/popup_layout.txt` (`UPDATE_GOLDEN=1` rewrites it).
//! The PNG matrix is ignored by default; run it explicitly:
//!
//! ```sh
//! SHOT_OUT_DIR=$PWD/target/ui-climb/popup \
//!   cargo test -p niri-xmb --test ui_shots -- --ignored
//! ```
//!
//! It renders the daemon's own `Renderer` (no Wayland) for every style in
//! the matrix and every popup state below, cropped to the panel plus shadow.
//! Variables: `SHOT_OUT_DIR` (required), `SHOT_CONFIG` (base config, default:
//! the example config), `SHOT_THEMES` (directory of theme files, default:
//! `themes/`), `SHOT_LIVE_CONFIG` (an extra config rendered as the `live`
//! style; read only, skipped when unset or empty, panics on load error).

use niri_xmb::config::{Config, ConfigLength};
use niri_xmb::model::Snapshot;
use niri_xmb::preview::snapshot_from_json;
use niri_xmb::render::{DragVisual, HitTarget, InsertVisual, Renderer, SelectionVisual};
use niri_xmb::surface::{SurfaceInfo, SurfaceKind};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const HOST: &str = "DP-1";
const SURFACE: usize = 1;

/// Two outputs. Workspace 1 is focused and holds one window per column; with
/// `stacked`, window 3 sits below window 2 in a vertical column instead.
/// With `floating`, window 5 is added as a floating window on workspace 1.
/// Window 12 and workspace 2 are urgent only in the urgent state.
fn snapshot(urgent: bool, stacked: bool, floating: bool) -> Snapshot {
    let (files_column, files_row, code_column) = if stacked { (1, 1, 2) } else { (2, 0, 3) };
    let window = |id: u64, ws: u64, app: &str, title: &str, column: usize, row: usize| {
        json!({"id": id, "workspace_id": ws, "app_id": app, "title": title,
               "focused": id == 1, "urgent": urgent && id == 12,
               "column": column, "row": row})
    };
    let mut ws1_windows = vec![
        window(1, 1, "kitty", "Terminal", 0, 0),
        window(2, 1, "firefox", "Firefox Web Browser", 1, 0),
        window(3, 1, "org.gnome.Nautilus", "Files", files_column, files_row),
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
            {"name": HOST, "x": 0, "y": 0, "width": 2560, "height": 1440, "workspaces": [
                {"id": 1, "index": 1, "active": true, "focused": true, "active_window": 1,
                 "windows": ws1_windows},
                {"id": 2, "index": 2, "active": false, "focused": false, "active_window": 11,
                 "urgent": urgent,
                 "windows": [
                    window(11, 2, "org.gnome.TextEditor", "Text Editor", 0, 0),
                    window(12, 2, "thunderbird", "Mail", 1, 0)]},
                {"id": 3, "index": 3, "active": false, "focused": false, "windows": []}
            ]},
            {"name": "eDP-1", "x": 2560, "y": 0, "width": 1920, "height": 1200, "workspaces": [
                {"id": 4, "index": 1, "active": true, "focused": false, "active_window": 21,
                 "windows": [window(21, 4, "org.gnome.Settings", "Settings", 0, 0)]}
            ]}
        ]
    });
    snapshot_from_json(&value).expect("matrix snapshot parses")
}

#[derive(Clone, Copy)]
enum State {
    /// Manual open: input border, selection moved to another workspace.
    Manual,
    /// Armed peek: input border, selection on the focused window.
    PeekArmed,
    /// Passive peek: no input border.
    Peek,
    HoverWorkspace,
    HoverWindow,
    Urgent,
    Drag,
    /// Selection on the lower window of a vertically stacked column.
    TitlesStacked,
    TitlesOff,
    Scale2,
    /// Floating window on workspace 1 (tests `floating_backing`).
    Floating,
    /// Active drag targeting workspace insert line between rows 1 and 2.
    InsertLine,
    /// Active drag over an invalid drop target.
    DragInvalid,
    /// Narrow canvas (160x120) with a vertically stacked column.
    NarrowStacked,
}

const STATES: [(&str, State); 14] = [
    ("manual", State::Manual),
    ("peek-armed", State::PeekArmed),
    ("peek", State::Peek),
    ("hover-workspace", State::HoverWorkspace),
    ("hover-window", State::HoverWindow),
    ("urgent", State::Urgent),
    ("drag", State::Drag),
    ("titles-stacked", State::TitlesStacked),
    ("titles-off", State::TitlesOff),
    ("scale2", State::Scale2),
    ("floating", State::Floating),
    ("insert-line", State::InsertLine),
    ("drag-invalid", State::DragInvalid),
    ("narrow-stacked", State::NarrowStacked),
];

fn selection(workspace_id: u64, window_id: u64) -> SelectionVisual {
    SelectionVisual {
        output: HOST.into(),
        workspace_id,
        window_id: Some(window_id),
        anchors: HashMap::new(),
    }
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

/// Renders one state, writes its PNG crop when `out` is set, and returns the
/// final frame's hit zones (one line each) plus its RGBA pixels.
fn render_state(config: &Config, state: State, out: Option<&Path>) -> (Vec<String>, Vec<u8>) {
    let mut renderer = Renderer::new();
    render_state_with(&mut renderer, config, state, out)
}

fn render_state_with(
    renderer: &mut Renderer,
    config: &Config,
    state: State,
    out: Option<&Path>,
) -> (Vec<String>, Vec<u8>) {
    let mut config = config.clone();
    config.animation.enabled = false;
    if matches!(state, State::TitlesOff) {
        config.popup.show_titles = false;
    }
    if matches!(state, State::NarrowStacked) {
        config.popup.canvas_width = ConfigLength::pixels(160.0);
        config.popup.canvas_height = ConfigLength::pixels(120.0);
        config.popup.show_titles = true;
    }
    let snapshot = snapshot(
        matches!(state, State::Urgent),
        matches!(state, State::TitlesStacked | State::NarrowStacked),
        matches!(state, State::Floating),
    );
    let visual = match state {
        State::Manual => selection(2, 12),
        State::TitlesStacked | State::NarrowStacked => selection(1, 3),
        State::Floating => selection(1, 5),
        _ => selection(1, 1),
    };
    let scale: u32 = if matches!(state, State::Scale2) { 2 } else { 1 };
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
        scale_factor: scale as i32,
    };

    renderer.clear_hover(SURFACE);
    renderer.clear_popup_offsets();
    renderer.set_panel_input_active(matches!(
        state,
        State::Manual
            | State::PeekArmed
            | State::Drag
            | State::InsertLine
            | State::DragInvalid
            | State::Floating
            | State::TitlesStacked
            | State::NarrowStacked
            | State::Scale2
    ));
    let open: HashSet<String> = snapshot.outputs.keys().cloned().collect();
    for _ in 0..3 {
        renderer.update_animations(&snapshot, &config, Some(&visual), &open);
    }
    // A first frame lays out the hit zones that hover and drag aim at.
    renderer
        .render(&surface, &snapshot, &config, None, Some(&visual))
        .expect("popup renders");
    let other_workspace = |target: &HitTarget| matches!(target, HitTarget::Workspace { workspace_id } if *workspace_id == 2);
    let drag = match state {
        State::HoverWorkspace => {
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
        State::HoverWindow => {
            let (x, y) = zone_center(
                renderer,
                |target| matches!(target, HitTarget::Window { window_id, .. } if *window_id == 4),
            )
            .expect("window 4 icon");
            renderer.update_hover(SURFACE, x, y);
            None
        }
        State::Drag => {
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
        State::InsertLine => {
            let (x, y) = zone_center(
                renderer,
                |target| matches!(target, HitTarget::WorkspaceInsert { output, index } if output == HOST && *index == 2),
            )
            .expect("workspace insert slot 2");
            Some(DragVisual {
                window_id: 2,
                app_id: "firefox".into(),
                global_x: x,
                global_y: y,
                target_workspace: None,
                insert: Some(InsertVisual {
                    output: HOST.into(),
                    index: 2,
                }),
                invalid: false,
            })
        }
        State::DragInvalid => {
            let (x, y) = zone_center(renderer, other_workspace).expect("workspace 2 row");
            Some(DragVisual {
                window_id: 2,
                app_id: "firefox".into(),
                global_x: x,
                global_y: y,
                target_workspace: Some(2),
                insert: None,
                invalid: true,
            })
        }
        _ => None,
    };
    for _ in 0..3 {
        renderer.update_animations(&snapshot, &config, Some(&visual), &open);
    }
    let pixels = renderer
        .render(&surface, &snapshot, &config, drag.as_ref(), Some(&visual))
        .expect("popup renders")
        .pixels
        .to_vec();

    let zones: Vec<String> = renderer
        .hit_zones(SURFACE)
        .iter()
        .map(|zone| {
            let r = zone.rect;
            format!(
                "{:?} {:.1},{:.1} {:.1}x{:.1}",
                zone.target, r.x, r.y, r.width, r.height
            )
        })
        .collect();
    let Some(out) = out else {
        return (zones, pixels);
    };
    let panel = renderer
        .hit_zones(SURFACE)
        .iter()
        .find(|zone| matches!(zone.target, HitTarget::Panel))
        .expect("panel hit zone")
        .rect;
    let pad =
        (config.style.shadow_spread + config.style.shadow_offset.abs() + 4.0).clamp(0.0, 64.0);
    let s = scale as f32;
    let clamp = |value: f32, max: u32| (value * s).clamp(0.0, (max * scale) as f32) as u32;
    let x0 = clamp((panel.x - pad).floor(), width);
    let y0 = clamp((panel.y - pad).floor(), height);
    let x1 = clamp((panel.x + panel.width + pad).ceil(), width);
    let y1 = clamp((panel.y + panel.height + pad).ceil(), height);
    let stride = (width * scale) as usize * 4;
    let mut rgba = Vec::new();
    for row in y0..y1 {
        let start = row as usize * stride + x0 as usize * 4;
        rgba.extend_from_slice(&pixels[start..start + (x1 - x0) as usize * 4]);
    }
    tiny_skia::Pixmap::from_vec(
        rgba,
        tiny_skia::IntSize::from_wh(x1 - x0, y1 - y0).expect("non-empty crop"),
    )
    .expect("crop pixmap")
    .save_png(out)
    .expect("save png");
    (zones, pixels)
}

/// Base config plus one variant per theme file, with the theme referenced the
/// way a user config does, so the daemon's own merge applies.
fn styles(base: &Path, themes: &Path) -> Vec<(String, Config)> {
    let source = std::fs::read_to_string(base).expect("read base config");
    let dir = base.parent().unwrap_or(Path::new("."));
    let mut styles = vec![(
        "example".to_string(),
        Config::from_toml_str(&source, dir).expect("base config"),
    )];
    let mut entries: Vec<PathBuf> = std::fs::read_dir(themes)
        .expect("read themes dir")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    entries.sort();
    for theme in entries {
        let name = theme.file_stem().unwrap().to_string_lossy().into_owned();
        let themed = format!("theme = {:?}\n{source}", theme.display().to_string());
        let config = Config::from_toml_str(&themed, dir)
            .unwrap_or_else(|error| panic!("theme {name}: {error:#}"));
        styles.push((name, config));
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
        styles.push(("live".to_string(), config));
    }
    styles
}

#[test]
#[ignore = "renders the popup review matrix; run through scripts/ui-shots.sh"]
fn render_popup_matrix_png() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = PathBuf::from(std::env::var("SHOT_OUT_DIR").expect("SHOT_OUT_DIR"));
    std::fs::create_dir_all(&out).expect("create shot dir");
    let base = std::env::var_os("SHOT_CONFIG")
        .map_or_else(|| root.join("config/niri-xmb.toml.example"), PathBuf::from);
    let themes = std::env::var_os("SHOT_THEMES").map_or_else(|| root.join("themes"), PathBuf::from);
    for (style, config) in styles(&base, &themes) {
        for (state_name, state) in STATES {
            render_state(
                &config,
                state,
                Some(&out.join(format!("{style}-{state_name}.png"))),
            );
        }
    }
}

#[test]
fn popup_layout_matches_golden() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let example = root.join("../../config/niri-xmb.toml.example");
    let source = std::fs::read_to_string(&example).expect("read example config");
    let config = Config::from_toml_str(&source, example.parent().unwrap()).expect("example config");
    let per_state: Vec<Mutex<Option<Vec<String>>>> =
        (0..STATES.len()).map(|_| Mutex::new(None)).collect();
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
        .min(STATES.len().max(1));

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let mut renderer = Renderer::new();
                loop {
                    let idx = next.fetch_add(1, Ordering::Relaxed);
                    if idx >= STATES.len() {
                        break;
                    }
                    let (_, state) = STATES[idx];
                    let (zones, _) = render_state_with(&mut renderer, &config, state, None);
                    *per_state[idx].lock().expect("ui_shots state lock") = Some(zones);
                }
            });
        }
    });

    let mut actual = String::new();
    for ((state_name, _), slot) in STATES.iter().zip(per_state) {
        let zones = slot
            .into_inner()
            .expect("ui_shots state lock")
            .expect("ui_shots zones");
        for zone in zones {
            actual.push_str(&format!("{state_name}: {zone}\n"));
        }
    }
    let golden = root.join("tests/golden/popup_layout.txt");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(golden.parent().unwrap()).expect("create golden dir");
        std::fs::write(&golden, &actual).expect("write golden");
        return;
    }
    let expected = std::fs::read_to_string(&golden).expect("read golden; run with UPDATE_GOLDEN=1");
    assert!(
        actual == expected,
        "popup hit zones changed; review and rerun with UPDATE_GOLDEN=1\n--- expected\n{expected}\n--- actual\n{actual}"
    );
}

#[test]
fn floating_state_renders_visible_floating_window_distinct_from_peek_armed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let example = root.join("../../config/niri-xmb.toml.example");
    let source = std::fs::read_to_string(&example).expect("read example config");
    let config = Config::from_toml_str(&source, example.parent().unwrap()).expect("example config");

    let mut renderer = Renderer::new();
    let (floating_zones, floating_pixels) =
        render_state_with(&mut renderer, &config, State::Floating, None);
    let (_, peek_armed_pixels) = render_state_with(&mut renderer, &config, State::PeekArmed, None);

    assert!(
        floating_zones
            .iter()
            .any(|zone| zone.contains("window_id: 5")),
        "State::Floating must place floating window 5 inside the visible canvas; zones:\n{}",
        floating_zones.join("\n")
    );
    assert_ne!(
        floating_pixels, peek_armed_pixels,
        "State::Floating must render visibly distinct pixels from State::PeekArmed"
    );
}
