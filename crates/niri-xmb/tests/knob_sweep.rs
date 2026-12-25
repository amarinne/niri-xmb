//! Track T programmatic knob sweep across every visual `popup.*` and `style.*`
//! knob configurable in the Studio Panel / Theme tabs.
//!
//! Each knob is rendered in a probe scene where that knob is active, checking:
//! - `visible_pixel_change`: pixels (or cropped frame size) actually differ across
//!   min/default/max or enum/bool/color variants.
//! - `clipped_or_panicked`: render returns `None`, panics, or any hit zone escapes
//!   its panel/surface bounds.
//! - `clean`: `visible_pixel_change && !clipped_or_panicked`.
//!
//! Set `KNOB_SWEEP_REPORT=<path>` to emit the full JSON report.

use niri_xmb::config::{
    AnchorX, AnchorY, BackgroundMode, BarConfig, Config, ConfigLength, PopupOutputs,
    PopupPlacement, PopupPosition, PopupSurfaceMode, UrgentIndicator,
};
use niri_xmb::draw::StyleColor;
use niri_xmb::model::Snapshot;
use niri_xmb::preview::{PopupPreview, PreviewSelection, PreviewTarget, snapshot_from_json};
use niri_xmb::render::{DragVisual, HitTarget, Rect, Renderer, SelectionVisual};
use niri_xmb::surface::{SurfaceInfo, SurfaceKind};
use serde::Serialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};

const HOST: &str = "DP-1";
const SECONDARY_HOST: &str = "eDP-1";
const SURFACE: usize = 1;
const BAR_SURFACE: usize = 2;
const EPSILON_PX: f32 = 0.5;

#[derive(Debug, Clone, Serialize)]
struct KnobResult {
    key: String,
    scope: &'static str,
    clean: bool,
    visible_change: bool,
    clipped: bool,
    notes: String,
}

#[derive(Clone, Copy)]
enum DistinctRule {
    /// Every tested variant must produce a distinct rendered signature.
    AllDistinct,
    /// Numeric triple (`min`, `default`, `max`): `min != max` and at least two
    /// distinct pairs across `(min, default)`, `(default, max)`, `(min, max)`.
    NumericTriple,
    /// `popup.outputs`: `combined` must differ from both `focused` and `all`.
    CombinedDistinct,
}

#[derive(Debug, Clone, Serialize)]
struct SweepReport {
    total_knobs: usize,
    clean_knobs: usize,
    score: f64,
    knobs: Vec<KnobResult>,
}

#[derive(Clone, Copy)]
enum ProbeScene {
    /// Standard 2-output snapshot with workspaces, stacked column, floating
    /// window, urgent window, and adjacent empty workspace.
    Rich,
    /// Input-inactive (peek) panel so `style.border` is active.
    Peek,
    /// Hovered workspace row so `surface_hover`, `workspace_hover_outline`,
    /// and `radius` are active.
    HoverWorkspace,
    /// Hovered window icon so `icon_outline` is active.
    HoverWindow,
    /// Urgent window selected; leaves `config.style.urgent_indicator` as configured.
    UrgentWindow,
    /// Urgent window selected with a specific indicator preset.
    Urgent(UrgentIndicator),
    /// Active drag over workspace 2 so `selection_border` is active.
    Drag,
    /// Full-surface render (uncropped) so panel position/fixed/placement changes
    /// are directly observable in surface pixels and hit zones.
    FullSurface,
    /// Native workspace bar surface (`SurfaceKind::Bar(0)`) for bar-scoped style
    /// knobs (`style.surface`, `style.gap`) consumed by `render/bar.rs`.
    Bar,
}

impl ProbeScene {
    fn scope(self) -> &'static str {
        match self {
            ProbeScene::Bar => "bar",
            _ => "popup",
        }
    }
}

#[derive(Clone, Copy)]
struct RenderedSample {
    width: u32,
    height: u32,
    hash: u64,
    clipped: bool,
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn rich_snapshot(urgent: bool) -> Snapshot {
    // Workspace 1 (focused): stacked column (1, 2), second column (3), floating window (4).
    // Workspace 2: empty (right below focused so empty_dot_radius is inside the canvas).
    // Workspace 3: urgent window (12) + normal window (11).
    // Secondary output eDP-1: workspace 4 with window 21 (for Combined / canvas_gap / border_soft).
    let value = json!({
        "generation": 1,
        "focused_window": 1,
        "outputs": [
            {
                "name": HOST,
                "x": 0,
                "y": 0,
                "width": 2560,
                "height": 1440,
                "workspaces": [
                    {
                        "id": 1, "index": 1, "active": true, "focused": true, "active_window": 1,
                        "windows": [
                            {"id": 1, "workspace_id": 1, "app_id": "kitty", "title": "Terminal", "focused": true, "urgent": urgent, "column": 0, "row": 0},
                            {"id": 2, "workspace_id": 1, "app_id": "firefox", "title": "Firefox", "focused": false, "urgent": false, "column": 0, "row": 1},
                            {"id": 3, "workspace_id": 1, "app_id": "code", "title": "Code", "focused": false, "urgent": false, "column": 1, "row": 0},
                            {"id": 4, "workspace_id": 1, "app_id": "org.gnome.Nautilus", "title": "Files", "focused": false, "urgent": false, "floating": true}
                        ]
                    },
                    {
                        "id": 2, "index": 2, "active": false, "focused": false,
                        "windows": []
                    },
                    {
                        "id": 3, "index": 3, "active": false, "focused": false, "active_window": 11,
                        "urgent": urgent,
                        "windows": [
                            {"id": 11, "workspace_id": 3, "app_id": "org.gnome.TextEditor", "title": "Editor", "focused": false, "urgent": false, "column": 0, "row": 0},
                            {"id": 12, "workspace_id": 3, "app_id": "thunderbird", "title": "Mail", "focused": false, "urgent": urgent, "column": 1, "row": 0}
                        ]
                    }
                ]
            },
            {
                "name": "eDP-1",
                "x": 2560,
                "y": 0,
                "width": 1920,
                "height": 1200,
                "workspaces": [
                    {
                        "id": 4, "index": 1, "active": true, "focused": false, "active_window": 21,
                        "windows": [
                            {"id": 21, "workspace_id": 4, "app_id": "org.gnome.Settings", "title": "Settings", "focused": false, "urgent": false, "column": 0, "row": 0}
                        ]
                    }
                ]
            }
        ]
    });
    snapshot_from_json(&value).expect("rich snapshot parses")
}

fn rect_contains(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x - EPSILON_PX
        && inner.y >= outer.y - EPSILON_PX
        && inner.x + inner.width <= outer.x + outer.width + EPSILON_PX
        && inner.y + inner.height <= outer.y + outer.height + EPSILON_PX
}

struct SweepContext {
    preview: PopupPreview,
    renderer: Renderer,
    snap_normal: Snapshot,
    snap_urgent: Snapshot,
}

impl SweepContext {
    fn new() -> Self {
        Self {
            preview: PopupPreview::new(),
            renderer: Renderer::new(),
            snap_normal: rich_snapshot(false),
            snap_urgent: rich_snapshot(true),
        }
    }

    fn render_via_preview(
        &mut self,
        config: &Config,
        urgent: bool,
        input_active: bool,
        hover_target: Option<PreviewTarget>,
    ) -> Option<RenderedSample> {
        let snapshot = if urgent {
            &self.snap_urgent
        } else {
            &self.snap_normal
        };
        let mut cfg = config.clone();
        cfg.animation.enabled = false;
        let selection = PreviewSelection {
            output: HOST.into(),
            workspace_id: 1,
            window_id: Some(1),
        };
        self.preview.set_pointer(None);
        self.preview.set_input_active(input_active);
        let first = self.preview.render(&cfg, snapshot, Some(&selection))?;
        let frame = if let Some(target) = hover_target {
            let zone = first.zones.iter().find(|z| z.target == target)?;
            let point = (zone.x + zone.width * 0.5, zone.y + zone.height * 0.5);
            self.preview.set_pointer(Some(point));
            self.preview.render(&cfg, snapshot, Some(&selection))?
        } else {
            first
        };

        let Some(panel_zone) = frame
            .zones
            .iter()
            .find(|z| matches!(z.target, PreviewTarget::Panel))
        else {
            return Some(RenderedSample {
                width: frame.width,
                height: frame.height,
                hash: fnv1a_64(&frame.rgba),
                clipped: true,
            });
        };
        let panel = Rect {
            x: panel_zone.x,
            y: panel_zone.y,
            width: panel_zone.width,
            height: panel_zone.height,
        };
        let frame_rect = Rect {
            x: 0.0,
            y: 0.0,
            width: frame.width as f32,
            height: frame.height as f32,
        };
        let mut clipped =
            !rect_contains(frame_rect, panel) || panel.width <= 0.0 || panel.height <= 0.0;
        for zone in &frame.zones {
            if matches!(zone.target, PreviewTarget::Panel) {
                continue;
            }
            let r = Rect {
                x: zone.x,
                y: zone.y,
                width: zone.width,
                height: zone.height,
            };
            if !rect_contains(panel, r) {
                clipped = true;
            }
        }
        Some(RenderedSample {
            width: frame.width,
            height: frame.height,
            hash: fnv1a_64(&frame.rgba),
            clipped,
        })
    }

    fn render_via_bar(&mut self, config: &Config) -> Option<RenderedSample> {
        let snapshot = &self.snap_normal;
        let mut cfg = config.clone();
        cfg.animation.enabled = false;
        if cfg.bars.is_empty() {
            cfg.bars.push(BarConfig {
                output: HOST.into(),
                width: 420,
                height: 38,
                show_capsule: true,
                ..BarConfig::default()
            });
        }
        let bar = &cfg.bars[0];
        let (width, height) = (bar.width, bar.height);
        let surface = SurfaceInfo {
            id: BAR_SURFACE,
            kind: SurfaceKind::Bar(0),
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
        self.renderer.clear_hover(BAR_SURFACE);
        let rendered = self.renderer.render(&surface, snapshot, &cfg, None, None)?;
        let hash = fnv1a_64(rendered.pixels);
        let zones = self.renderer.hit_zones(BAR_SURFACE);
        let surface_rect = Rect {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
        };
        let mut clipped = zones.is_empty();
        for zone in zones {
            if zone.rect.width <= 0.0 || zone.rect.height <= 0.0 {
                continue;
            }
            if !rect_contains(surface_rect, zone.rect) {
                clipped = true;
            }
        }
        Some(RenderedSample {
            width,
            height,
            hash,
            clipped,
        })
    }

    fn render_full_surface_on_output(
        &mut self,
        config: &Config,
        output_name: &str,
        with_drag: bool,
    ) -> Option<RenderedSample> {
        let snapshot = &self.snap_normal;
        let mut cfg = config.clone();
        cfg.animation.enabled = false;
        let host = snapshot.outputs.get(output_name)?;
        let (width, height) = (host.width as u32, host.height as u32);
        let surface = SurfaceInfo {
            id: SURFACE,
            kind: SurfaceKind::Popup,
            output: output_name.into(),
            global_x: host.x as f64,
            global_y: host.y as f64,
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
        self.renderer.clear_hover(SURFACE);
        self.renderer.clear_popup_offsets();
        self.renderer.set_panel_input_active(true);
        self.renderer
            .set_popup_cursor_origin(output_name, 300.0, 200.0);
        let open: HashSet<String> = snapshot.outputs.keys().cloned().collect();
        for _ in 0..3 {
            self.renderer
                .update_animations(snapshot, &cfg, Some(&visual), &open);
        }
        self.renderer
            .render(&surface, snapshot, &cfg, None, Some(&visual))?;

        let drag = if with_drag {
            let ws2 = self.renderer.hit_zones(SURFACE).iter().find(
                |z| matches!(z.target, HitTarget::Workspace { workspace_id } if workspace_id == 2),
            )?;
            Some(DragVisual {
                window_id: 2,
                app_id: "firefox".into(),
                global_x: f64::from(ws2.rect.x + ws2.rect.width * 0.5),
                global_y: f64::from(ws2.rect.y + ws2.rect.height * 0.5),
                target_workspace: Some(2),
                insert: None,
                invalid: false,
            })
        } else {
            None
        };

        for _ in 0..3 {
            self.renderer
                .update_animations(snapshot, &cfg, Some(&visual), &open);
        }
        let rendered =
            self.renderer
                .render(&surface, snapshot, &cfg, drag.as_ref(), Some(&visual))?;
        let hash = fnv1a_64(rendered.pixels);
        let zones = self.renderer.hit_zones(SURFACE);
        let Some(panel_zone) = zones.iter().find(|z| matches!(z.target, HitTarget::Panel)) else {
            return Some(RenderedSample {
                width,
                height,
                hash,
                clipped: true,
            });
        };
        let surface_rect = Rect {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
        };
        let panel = panel_zone.rect;
        let mut clipped =
            !rect_contains(surface_rect, panel) || panel.width <= 0.0 || panel.height <= 0.0;
        for zone in zones {
            if matches!(zone.target, HitTarget::Panel) {
                continue;
            }
            // Skip zero-area unhittable rects emitted by `clamp_rect` for
            // scrolled-out workspaces (matching `PopupPreview::render`).
            if zone.rect.width <= 0.0 || zone.rect.height <= 0.0 {
                continue;
            }
            if !rect_contains(panel, zone.rect) {
                clipped = true;
            }
        }
        Some(RenderedSample {
            width,
            height,
            hash,
            clipped,
        })
    }

    fn render_via_full_surface(
        &mut self,
        config: &Config,
        with_drag: bool,
    ) -> Option<RenderedSample> {
        self.render_full_surface_on_output(config, HOST, with_drag)
    }

    fn render_probe(&mut self, config: &Config, scene: ProbeScene) -> Option<RenderedSample> {
        if !config.validate_all().is_empty() {
            return None;
        }
        match scene {
            ProbeScene::Rich => self.render_via_preview(config, false, true, None),
            ProbeScene::Peek => self.render_via_preview(config, false, false, None),
            ProbeScene::HoverWorkspace => self.render_via_preview(
                config,
                false,
                true,
                Some(PreviewTarget::Workspace { workspace_id: 2 }),
            ),
            ProbeScene::HoverWindow => self.render_via_preview(
                config,
                false,
                true,
                Some(PreviewTarget::Window {
                    workspace_id: 1,
                    window_id: 3,
                }),
            ),
            ProbeScene::UrgentWindow => self.render_via_preview(config, true, true, None),
            ProbeScene::Urgent(indicator) => {
                let mut cfg = config.clone();
                cfg.style.urgent_indicator = indicator;
                self.render_via_preview(&cfg, true, true, None)
            }
            ProbeScene::Drag => self.render_via_full_surface(config, true),
            ProbeScene::FullSurface => self.render_via_full_surface(config, false),
            ProbeScene::Bar => self.render_via_bar(config),
        }
    }

    fn sweep_knob_with_rule(
        &mut self,
        key: &str,
        scene: ProbeScene,
        rule: DistinctRule,
        variants: Vec<(&str, Config)>,
    ) -> KnobResult {
        let mut samples: Vec<(&str, Option<RenderedSample>)> = Vec::with_capacity(variants.len());
        for (label, cfg) in &variants {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.render_probe(cfg, scene)
            }));
            match outcome {
                Ok(sample) => samples.push((label, sample)),
                Err(_) => {
                    *self = Self::new();
                    samples.push((label, None));
                }
            }
        }

        let mut clipped = false;
        let mut clipped_labels = Vec::new();
        let mut signatures: Vec<(&str, (u32, u32, u64))> = Vec::new();
        for (label, sample) in &samples {
            match sample {
                Some(s) => {
                    if s.clipped {
                        clipped = true;
                        clipped_labels.push(format!("{label}:clipped"));
                    }
                    signatures.push((label, (s.width, s.height, s.hash)));
                }
                None => {
                    clipped = true;
                    clipped_labels.push(format!("{label}:none_or_panic"));
                }
            }
        }

        let unique_sigs: HashSet<(u32, u32, u64)> =
            signatures.iter().map(|(_, sig)| *sig).collect();
        let (visible_change, rule_note) = if signatures.len() != variants.len() {
            (false, "missing rendered sample".to_string())
        } else {
            match rule {
                DistinctRule::AllDistinct => {
                    let ok = unique_sigs.len() == variants.len();
                    let note = if ok {
                        format!("all {} variants distinct and clean", variants.len())
                    } else {
                        format!(
                            "expected {} distinct variants, got {}",
                            variants.len(),
                            unique_sigs.len()
                        )
                    };
                    (ok, note)
                }
                DistinctRule::NumericTriple => {
                    assert_eq!(signatures.len(), 3, "NumericTriple requires 3 variants");
                    let min_sig = signatures[0].1;
                    let def_sig = signatures[1].1;
                    let max_sig = signatures[2].1;
                    let distinct_pairs = usize::from(min_sig != def_sig)
                        + usize::from(def_sig != max_sig)
                        + usize::from(min_sig != max_sig);
                    let ok = min_sig != max_sig && distinct_pairs >= 2;
                    let note = if ok {
                        format!(
                            "{}/3 numeric variants distinct ({distinct_pairs}/3 pairs differ)",
                            unique_sigs.len()
                        )
                    } else {
                        format!(
                            "numeric sweep failed distinctness (unique={}, pairs={distinct_pairs}, min==max={})",
                            unique_sigs.len(),
                            min_sig == max_sig
                        )
                    };
                    (ok, note)
                }
                DistinctRule::CombinedDistinct => {
                    let focused = signatures
                        .iter()
                        .find(|(l, _)| *l == "focused")
                        .map(|(_, s)| *s);
                    let all = signatures
                        .iter()
                        .find(|(l, _)| *l == "all")
                        .map(|(_, s)| *s);
                    let combined = signatures
                        .iter()
                        .find(|(l, _)| *l == "combined")
                        .map(|(_, s)| *s);
                    let ok = matches!((focused, all, combined), (Some(f), Some(a), Some(c)) if c != f && c != a);
                    let note = if ok {
                        "combined differs from focused/all; focused & all share single-surface host rendering (popup.rs:519-523)".to_string()
                    } else {
                        "popup.outputs combined did not differ from focused and all".to_string()
                    };
                    (ok, note)
                }
            }
        };
        let clean = visible_change && !clipped;

        let notes = if !clipped_labels.is_empty() {
            format!("clipping/failure in: {}", clipped_labels.join(", "))
        } else {
            rule_note
        };

        KnobResult {
            key: key.to_string(),
            scope: scene.scope(),
            clean,
            visible_change,
            clipped,
            notes,
        }
    }

    fn sweep_knob(
        &mut self,
        key: &str,
        scene: ProbeScene,
        variants: Vec<(&str, Config)>,
    ) -> KnobResult {
        self.sweep_knob_with_rule(key, scene, DistinctRule::AllDistinct, variants)
    }

    fn sweep_surface_mode_behavior(&mut self) -> KnobResult {
        let variants = [
            ("fixed", PopupSurfaceMode::Fixed),
            ("follow_active", PopupSurfaceMode::FollowActive),
            ("mirror", PopupSurfaceMode::Mirror),
        ];
        let mut parsed_modes = Vec::new();
        let mut clipped = false;
        let mut errors = Vec::new();
        for (toml_val, expected) in variants {
            let src = format!("[popup]\nsurface_mode = {toml_val:?}\n");
            match Config::from_toml_str(&src, std::path::Path::new(".")) {
                Ok(mut cfg) => {
                    cfg.animation.enabled = false;
                    if cfg.popup.surface_mode != expected {
                        errors.push(format!("{toml_val}: parsed {:?}", cfg.popup.surface_mode));
                    }
                    if !cfg.validate_all().is_empty() {
                        errors.push(format!("{toml_val}: validate_all failed"));
                    }
                    parsed_modes.push(cfg.popup.surface_mode);
                    match self.render_probe(&cfg, ProbeScene::FullSurface) {
                        Some(s) if !s.clipped => {}
                        _ => {
                            clipped = true;
                            errors.push(format!("{toml_val}: render clipped/failed"));
                        }
                    }
                }
                Err(err) => errors.push(format!("{toml_val}: parse error {err:#}")),
            }
        }
        let invalid_rejected = Config::from_toml_str(
            "[popup]\nsurface_mode = \"invalid_mode\"\n",
            std::path::Path::new("."),
        )
        .is_err();
        if !invalid_rejected {
            errors.push("invalid surface_mode was not rejected".into());
        }
        let distinct = parsed_modes.len() == 3
            && parsed_modes[0] != parsed_modes[1]
            && parsed_modes[1] != parsed_modes[2]
            && parsed_modes[0] != parsed_modes[2];
        let visible_change = distinct && invalid_rejected && errors.is_empty();
        let clean = visible_change && !clipped;
        KnobResult {
            key: "popup.surface_mode".into(),
            scope: "behavior",
            clean,
            visible_change,
            clipped,
            notes: if clean {
                "all 3 surface_mode variants parse, validate, render cleanly; invalid value rejected"
                    .into()
            } else {
                errors.join("; ")
            },
        }
    }

    fn sweep_follow_delay_behavior(&mut self) -> KnobResult {
        let values = [0u64, 250, 60_000];
        let mut parsed = Vec::new();
        let mut clipped = false;
        let mut errors = Vec::new();
        for ms in values {
            let src = format!("[popup]\nfollow_delay_ms = {ms}\n");
            match Config::from_toml_str(&src, std::path::Path::new(".")) {
                Ok(mut cfg) => {
                    cfg.animation.enabled = false;
                    if cfg.popup.follow_delay_ms != ms {
                        errors.push(format!("{ms}: parsed {}", cfg.popup.follow_delay_ms));
                    }
                    if !cfg.validate_all().is_empty() {
                        errors.push(format!("{ms}: validate_all failed"));
                    }
                    parsed.push(cfg.popup.follow_delay_ms);
                    match self.render_probe(&cfg, ProbeScene::FullSurface) {
                        Some(s) if !s.clipped => {}
                        _ => {
                            clipped = true;
                            errors.push(format!("{ms}: render clipped/failed"));
                        }
                    }
                }
                Err(err) => errors.push(format!("{ms}: parse error {err:#}")),
            }
        }
        let mut over_max = base_config();
        over_max.popup.follow_delay_ms = 60_001;
        let out_of_range_rejected = !over_max.validate_all().is_empty();
        if !out_of_range_rejected {
            errors.push("follow_delay_ms=60001 was not rejected".into());
        }
        let distinct = parsed == values;
        let visible_change = distinct && out_of_range_rejected && errors.is_empty();
        let clean = visible_change && !clipped;
        KnobResult {
            key: "popup.follow_delay_ms".into(),
            scope: "behavior",
            clean,
            visible_change,
            clipped,
            notes: if clean {
                "0/250/60000 ms parse, validate, render cleanly; 60001 rejected".into()
            } else {
                errors.join("; ")
            },
        }
    }
}

fn base_config() -> Config {
    let mut cfg = Config::default();
    cfg.animation.enabled = false;
    cfg
}

type SweepTask = Box<dyn FnOnce(&mut SweepContext) -> KnobResult + Send>;

struct SweepPlan {
    tasks: Vec<SweepTask>,
}

impl SweepPlan {
    fn new() -> Self {
        Self { tasks: Vec::new() }
    }

    fn sweep_knob_with_rule(
        &mut self,
        key: &'static str,
        scene: ProbeScene,
        rule: DistinctRule,
        variants: Vec<(&'static str, Config)>,
    ) -> SweepTask {
        Box::new(move |ctx| ctx.sweep_knob_with_rule(key, scene, rule, variants))
    }

    fn sweep_knob(
        &mut self,
        key: &'static str,
        scene: ProbeScene,
        variants: Vec<(&'static str, Config)>,
    ) -> SweepTask {
        self.sweep_knob_with_rule(key, scene, DistinctRule::AllDistinct, variants)
    }

    fn sweep_color(
        &mut self,
        key: &'static str,
        scene: ProbeScene,
        setup: impl Fn(&mut Config),
        mutate: impl Fn(&mut Config, StyleColor),
        perturbed_hex: &str,
    ) -> SweepTask {
        let mut default_cfg = base_config();
        setup(&mut default_cfg);
        let mut perturbed_cfg = default_cfg.clone();
        mutate(
            &mut perturbed_cfg,
            StyleColor::parse(perturbed_hex).expect("perturbed hex"),
        );
        self.sweep_knob_with_rule(
            key,
            scene,
            DistinctRule::AllDistinct,
            vec![("default", default_cfg), ("perturbed", perturbed_cfg)],
        )
    }

    fn sweep_triple<T: Copy>(
        &mut self,
        key: &'static str,
        scene: ProbeScene,
        setup: impl Fn(&mut Config),
        mutate: impl Fn(&mut Config, T),
        values: [T; 3],
    ) -> SweepTask {
        let make = |v: T| {
            let mut cfg = base_config();
            setup(&mut cfg);
            mutate(&mut cfg, v);
            cfg
        };
        self.sweep_knob_with_rule(
            key,
            scene,
            DistinctRule::NumericTriple,
            vec![
                ("min", make(values[0])),
                ("default", make(values[1])),
                ("max", make(values[2])),
            ],
        )
    }

    fn sweep_bool(
        &mut self,
        key: &'static str,
        scene: ProbeScene,
        setup: impl Fn(&mut Config),
        mutate: impl Fn(&mut Config, bool),
    ) -> SweepTask {
        let make = |v: bool| {
            let mut cfg = base_config();
            setup(&mut cfg);
            mutate(&mut cfg, v);
            cfg
        };
        self.sweep_knob_with_rule(
            key,
            scene,
            DistinctRule::AllDistinct,
            vec![("false", make(false)), ("true", make(true))],
        )
    }

    fn sweep_surface_mode_behavior(&mut self) -> SweepTask {
        Box::new(SweepContext::sweep_surface_mode_behavior)
    }

    fn sweep_follow_delay_behavior(&mut self) -> SweepTask {
        Box::new(SweepContext::sweep_follow_delay_behavior)
    }

    fn run(self) -> Vec<KnobResult> {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let count = self.tasks.len();
        let slots: Vec<Mutex<Option<SweepTask>>> = self
            .tasks
            .into_iter()
            .map(|task| Mutex::new(Some(task)))
            .collect();
        let outputs: Vec<Mutex<Option<KnobResult>>> =
            (0..count).map(|_| Mutex::new(None)).collect();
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
            .min(count.max(1));

        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    let mut ctx = SweepContext::new();
                    loop {
                        let idx = next.fetch_add(1, Ordering::Relaxed);
                        if idx >= count {
                            break;
                        }
                        let task = slots[idx]
                            .lock()
                            .expect("knob task lock")
                            .take()
                            .expect("knob task once");
                        let res = task(&mut ctx);
                        *outputs[idx].lock().expect("knob output lock") = Some(res);
                    }
                });
            }
        });

        outputs
            .into_iter()
            .map(|slot| {
                slot.into_inner()
                    .expect("knob output lock")
                    .expect("knob result populated")
            })
            .collect()
    }
}

fn run_full_knob_sweep() -> SweepReport {
    let mut ctx = SweepPlan::new();
    let noop = |_: &mut Config| {};
    let mut results: Vec<SweepTask> = Vec::new();

    // --- Popup enums & behavior ---
    results.push(Box::new(|ctx: &mut SweepContext| {
        let mut outputs_res = ctx.sweep_knob_with_rule(
            "popup.outputs",
            ProbeScene::Rich,
            DistinctRule::CombinedDistinct,
            [
                ("focused", PopupOutputs::Focused),
                ("all", PopupOutputs::All),
                ("combined", PopupOutputs::Combined),
            ]
            .into_iter()
            .map(|(name, variant)| {
                let mut cfg = base_config();
                cfg.popup.outputs = variant;
                (name, cfg)
            })
            .collect(),
        );
        // Also confirm multi-output `All` renders distinct host canvases per output.
        let mut all_cfg = base_config();
        all_cfg.popup.outputs = PopupOutputs::All;
        let host_a = ctx.render_full_surface_on_output(&all_cfg, HOST, false);
        let host_b = ctx.render_full_surface_on_output(&all_cfg, SECONDARY_HOST, false);
        let multi_ok = matches!((host_a, host_b), (Some(a), Some(b)) if !a.clipped && !b.clipped && (a.width, a.height, a.hash) != (b.width, b.height, b.hash));
        if !multi_ok {
            outputs_res.visible_change = false;
            outputs_res.clean = false;
            outputs_res.notes = "popup.outputs=all failed multi-output host render check".into();
        }
        outputs_res
    }));
    results.push(ctx.sweep_surface_mode_behavior());
    results.push(ctx.sweep_follow_delay_behavior());
    results.push(
        ctx.sweep_knob(
            "popup.position",
            ProbeScene::FullSurface,
            [
                ("cursor", PopupPosition::Cursor),
                ("fixed", PopupPosition::Fixed),
                ("center", PopupPosition::Center),
                ("anchored", PopupPosition::Anchored),
            ]
            .into_iter()
            .map(|(name, variant)| {
                let mut cfg = base_config();
                cfg.popup.position = variant;
                cfg.popup.fixed_x = ConfigLength::pixels(120.0);
                cfg.popup.fixed_y = ConfigLength::pixels(100.0);
                cfg.popup.placements = vec![PopupPlacement {
                    output: HOST.into(),
                    x: AnchorX::Right,
                    y: AnchorY::Bottom,
                    margin: ConfigLength::pixels(48.0),
                }];
                (name, cfg)
            })
            .collect(),
        ),
    );

    // --- Popup lengths & placements ---
    results.push(ctx.sweep_triple(
        "popup.width",
        ProbeScene::Rich,
        noop,
        |c, v| c.popup.width = v,
        [
            ConfigLength::pixels(240.0),
            ConfigLength::Percent(30.0),
            ConfigLength::Percent(90.0),
        ],
    ));
    results.push(ctx.sweep_triple(
        "popup.height",
        ProbeScene::Rich,
        |c| c.popup.canvas_height = ConfigLength::Percent(40.0),
        |c, v| c.popup.height = v,
        [
            ConfigLength::pixels(160.0),
            ConfigLength::pixels(370.0),
            ConfigLength::pixels(800.0),
        ],
    ));
    results.push(ctx.sweep_triple(
        "popup.canvas_width",
        ProbeScene::Rich,
        |c| c.popup.width = ConfigLength::Percent(90.0),
        |c, v| c.popup.canvas_width = v,
        [
            ConfigLength::pixels(160.0),
            ConfigLength::Percent(25.0),
            ConfigLength::Percent(45.0),
        ],
    ));
    results.push(ctx.sweep_triple(
        "popup.canvas_height",
        ProbeScene::Rich,
        |c| c.popup.height = ConfigLength::Percent(90.0),
        |c, v| c.popup.canvas_height = v,
        [
            ConfigLength::pixels(120.0),
            ConfigLength::Percent(17.0),
            ConfigLength::Percent(45.0),
        ],
    ));
    results.push(ctx.sweep_triple(
        "popup.fixed_x",
        ProbeScene::FullSurface,
        |c| c.popup.position = PopupPosition::Fixed,
        |c, v| c.popup.fixed_x = v,
        [
            ConfigLength::pixels(20.0),
            ConfigLength::pixels(96.0),
            ConfigLength::pixels(800.0),
        ],
    ));
    results.push(ctx.sweep_triple(
        "popup.fixed_y",
        ProbeScene::FullSurface,
        |c| c.popup.position = PopupPosition::Fixed,
        |c, v| c.popup.fixed_y = v,
        [
            ConfigLength::pixels(20.0),
            ConfigLength::pixels(80.0),
            ConfigLength::pixels(500.0),
        ],
    ));
    results.push(Box::new(|ctx: &mut SweepContext| {
        let mut placement_output_res = ctx.sweep_knob(
            "popup.placements.0.output",
            ProbeScene::FullSurface,
            [("host", HOST), ("secondary", SECONDARY_HOST)]
                .into_iter()
                .map(|(name, output)| {
                    let mut cfg = base_config();
                    cfg.popup.position = PopupPosition::Anchored;
                    cfg.popup.placements = vec![PopupPlacement {
                        output: output.into(),
                        x: AnchorX::Left,
                        y: AnchorY::Top,
                        margin: ConfigLength::pixels(48.0),
                    }];
                    (name, cfg)
                })
                .collect(),
        );
        let mut empty_out = base_config();
        empty_out.popup.placements = vec![PopupPlacement {
            output: String::new(),
            ..PopupPlacement::default()
        }];
        if empty_out.validate_all().is_empty() {
            placement_output_res.visible_change = false;
            placement_output_res.clean = false;
            placement_output_res.notes = "empty placement output was not rejected".into();
        }
        placement_output_res
    }));
    results.push(
        ctx.sweep_knob(
            "popup.placements.x",
            ProbeScene::FullSurface,
            [
                ("left", AnchorX::Left),
                ("center", AnchorX::Center),
                ("right", AnchorX::Right),
            ]
            .into_iter()
            .map(|(name, x)| {
                let mut cfg = base_config();
                cfg.popup.position = PopupPosition::Anchored;
                cfg.popup.placements = vec![PopupPlacement {
                    output: HOST.into(),
                    x,
                    y: AnchorY::Center,
                    margin: ConfigLength::pixels(48.0),
                }];
                (name, cfg)
            })
            .collect(),
        ),
    );
    results.push(
        ctx.sweep_knob(
            "popup.placements.y",
            ProbeScene::FullSurface,
            [
                ("top", AnchorY::Top),
                ("center", AnchorY::Center),
                ("bottom", AnchorY::Bottom),
            ]
            .into_iter()
            .map(|(name, y)| {
                let mut cfg = base_config();
                cfg.popup.position = PopupPosition::Anchored;
                cfg.popup.placements = vec![PopupPlacement {
                    output: HOST.into(),
                    x: AnchorX::Center,
                    y,
                    margin: ConfigLength::pixels(48.0),
                }];
                (name, cfg)
            })
            .collect(),
        ),
    );
    results.push(ctx.sweep_triple(
        "popup.placements.margin",
        ProbeScene::FullSurface,
        |c| {
            c.popup.position = PopupPosition::Anchored;
            c.popup.placements = vec![PopupPlacement {
                output: HOST.into(),
                x: AnchorX::Left,
                y: AnchorY::Top,
                margin: ConfigLength::pixels(48.0),
            }];
        },
        |c, v| c.popup.placements[0].margin = v,
        [
            ConfigLength::pixels(0.0),
            ConfigLength::pixels(48.0),
            ConfigLength::pixels(200.0),
        ],
    ));

    // --- Popup booleans ---
    results.push(
        ctx.sweep_bool("popup.show_labels", ProbeScene::Rich, noop, |c, v| {
            c.popup.show_labels = v
        }),
    );
    results.push(
        ctx.sweep_bool("popup.show_titles", ProbeScene::Rich, noop, |c, v| {
            c.popup.show_titles = v
        }),
    );

    // --- Style enums ---
    results.push(
        ctx.sweep_knob(
            "style.background_mode",
            ProbeScene::Rich,
            [
                ("flat", BackgroundMode::Flat),
                ("linear", BackgroundMode::Linear),
                ("radial", BackgroundMode::Radial),
            ]
            .into_iter()
            .map(|(name, mode)| {
                let mut cfg = base_config();
                cfg.style.background = StyleColor::parse("#ff203050").unwrap();
                cfg.style.background_end = StyleColor::parse("#ff05070c").unwrap();
                cfg.style.background_mode = mode;
                (name, cfg)
            })
            .collect(),
        ),
    );
    results.push(
        ctx.sweep_knob(
            "style.urgent_indicator",
            ProbeScene::UrgentWindow,
            [
                ("none", UrgentIndicator::None),
                ("ring", UrgentIndicator::Ring),
                ("glow", UrgentIndicator::Glow),
                ("badge", UrgentIndicator::Badge),
            ]
            .into_iter()
            .map(|(name, ind)| {
                let mut cfg = base_config();
                cfg.style.urgent_indicator = ind;
                (name, cfg)
            })
            .collect(),
        ),
    );

    // --- Style booleans ---
    results.push(ctx.sweep_bool(
        "style.workspace_hover_outline",
        ProbeScene::HoverWorkspace,
        noop,
        |c, v| c.style.workspace_hover_outline = v,
    ));
    results.push(ctx.sweep_bool(
        "style.icon_outline",
        ProbeScene::HoverWindow,
        noop,
        |c, v| c.style.icon_outline = v,
    ));
    results.push(
        ctx.sweep_bool("style.panel_bevel", ProbeScene::Rich, noop, |c, v| {
            c.style.panel_bevel = v
        }),
    );
    results.push(
        ctx.sweep_bool("style.focus_rim", ProbeScene::Rich, noop, |c, v| {
            c.style.focus_rim = v
        }),
    );

    // --- Style colors (all 13) ---
    results.push(ctx.sweep_color(
        "style.background",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.background = v,
        "#ffff00aa",
    ));
    results.push(ctx.sweep_color(
        "style.background_end",
        ProbeScene::Rich,
        |c| c.style.background_mode = BackgroundMode::Radial,
        |c, v| c.style.background_end = v,
        "#ff00ff88",
    ));
    results.push(ctx.sweep_color(
        "style.surface",
        ProbeScene::Bar,
        noop,
        |c, v| c.style.surface = v,
        "#ffff00ff",
    ));
    results.push(ctx.sweep_color(
        "style.surface_hover",
        ProbeScene::HoverWorkspace,
        noop,
        |c, v| c.style.surface_hover = v,
        "#ffff00aa",
    ));
    results.push(ctx.sweep_color(
        "style.border",
        ProbeScene::Peek,
        noop,
        |c, v| c.style.border = v,
        "#ffff00aa",
    ));
    results.push(ctx.sweep_color(
        "style.border_soft",
        ProbeScene::Rich,
        |c| c.popup.outputs = PopupOutputs::Combined,
        |c, v| c.style.border_soft = v,
        "#ffff00aa",
    ));
    results.push(ctx.sweep_color(
        "style.accent",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.accent = v,
        "#ffff00aa",
    ));
    results.push(ctx.sweep_color(
        "style.selection_border",
        ProbeScene::Drag,
        noop,
        |c, v| c.style.selection_border = v,
        "#ffff00aa",
    ));
    results.push(ctx.sweep_color(
        "style.text",
        ProbeScene::Rich,
        |c| c.popup.show_titles = true,
        |c, v| c.style.text = v,
        "#ffff00aa",
    ));
    results.push(ctx.sweep_color(
        "style.muted",
        ProbeScene::Rich,
        |c| c.popup.show_labels = true,
        |c, v| c.style.muted = v,
        "#ffff00aa",
    ));
    results.push(ctx.sweep_color(
        "style.urgent",
        ProbeScene::Urgent(UrgentIndicator::Badge),
        noop,
        |c, v| c.style.urgent = v,
        "#ff00ff00",
    ));
    results.push(ctx.sweep_color(
        "style.shadow",
        ProbeScene::Rich,
        |c| {
            c.style.shadow_spread = 6.0;
            c.style.shadow_offset = 4.0;
        },
        |c, v| c.style.shadow = v,
        "#ffff0000",
    ));
    results.push(ctx.sweep_color(
        "style.floating_backing",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.floating_backing = v,
        "#ffff00aa",
    ));

    // --- Style numerics & lengths (all 21) ---
    results.push(ctx.sweep_triple(
        "style.background_angle",
        ProbeScene::Rich,
        |c| {
            c.style.background_mode = BackgroundMode::Linear;
            c.style.background = StyleColor::parse("#ff203050").unwrap();
            c.style.background_end = StyleColor::parse("#ff05070c").unwrap();
        },
        |c, v| c.style.background_angle = v,
        [0.0, 180.0, 90.0],
    ));
    results.push(ctx.sweep_triple(
        "style.urgent_ring_width",
        ProbeScene::Urgent(UrgentIndicator::Ring),
        noop,
        |c, v| c.style.urgent_ring_width = v,
        [0.0, 1.5, 3.0],
    ));
    results.push(ctx.sweep_triple(
        "style.urgent_ring_padding",
        ProbeScene::Urgent(UrgentIndicator::Ring),
        noop,
        |c, v| c.style.urgent_ring_padding = v,
        [0.0, 4.0, 8.0],
    ));
    results.push(ctx.sweep_triple(
        "style.urgent_glow_spread",
        ProbeScene::Urgent(UrgentIndicator::Glow),
        noop,
        |c, v| c.style.urgent_glow_spread = v,
        [0.0, 8.0, 16.0],
    ));
    results.push(ctx.sweep_triple(
        "style.urgent_glow_alpha",
        ProbeScene::Urgent(UrgentIndicator::Glow),
        noop,
        |c, v| c.style.urgent_glow_alpha = v,
        [0.0, 0.8, 1.0],
    ));
    results.push(ctx.sweep_triple(
        "style.urgent_badge_radius",
        ProbeScene::Urgent(UrgentIndicator::Badge),
        noop,
        |c, v| c.style.urgent_badge_radius = v,
        [0.0, 6.0, 12.0],
    ));
    results.push(ctx.sweep_triple(
        "style.radius",
        ProbeScene::HoverWorkspace,
        noop,
        |c, v| c.style.radius = v,
        [0.0, 12.0, 24.0],
    ));
    results.push(ctx.sweep_triple(
        "style.panel_radius",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.panel_radius = v,
        [0.0, 32.0, 64.0],
    ));
    results.push(ctx.sweep_triple(
        "style.border_width",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.border_width = v,
        [0.0, 1.5, 3.0],
    ));
    results.push(ctx.sweep_triple(
        "style.icon_size",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.icon_size = v,
        [16u32, 32, 64],
    ));
    results.push(ctx.sweep_triple(
        "style.icon_size_focused",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.icon_size_focused = v,
        [20u32, 40, 80],
    ));
    results.push(ctx.sweep_triple(
        "style.dim_alpha",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.dim_alpha = v,
        [0.0, 0.5, 1.0],
    ));
    results.push(ctx.sweep_triple(
        "style.gap",
        ProbeScene::Bar,
        noop,
        |c, v| c.style.gap = v,
        [0.0, 10.0, 20.0],
    ));
    results.push(ctx.sweep_triple(
        "style.panel_padding",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.panel_padding = v,
        [0.0, 10.0, 20.0],
    ));
    results.push(ctx.sweep_triple(
        "style.canvas_gap",
        ProbeScene::Rich,
        |c| c.popup.outputs = PopupOutputs::Combined,
        |c, v| c.style.canvas_gap = v,
        [0.0, 12.0, 24.0],
    ));
    results.push(ctx.sweep_triple(
        "style.column_gap",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.column_gap = v,
        [0.0, 10.0, 20.0],
    ));
    results.push(ctx.sweep_triple(
        "style.stack_gap",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.stack_gap = v,
        [0.0, 16.0, 32.0],
    ));
    results.push(ctx.sweep_triple(
        "style.row_gap",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.row_gap = v,
        [0.0, 16.0, 32.0],
    ));
    results.push(ctx.sweep_triple(
        "style.shadow_offset",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.shadow_offset = v,
        [-8.0, 0.0, 8.0],
    ));
    results.push(ctx.sweep_triple(
        "style.shadow_spread",
        ProbeScene::Rich,
        noop,
        |c, v| c.style.shadow_spread = v,
        [0.0, 4.0, 8.0],
    ));
    results.push(ctx.sweep_triple(
        "style.empty_dot_radius",
        ProbeScene::Rich,
        |c| {
            // Ensure empty workspace 2 dot is well inside the canvas and visible.
            c.popup.height = ConfigLength::pixels(420.0);
            c.popup.canvas_height = ConfigLength::pixels(360.0);
        },
        |c, v| c.style.empty_dot_radius = v,
        [0.0, 1.0, 4.0],
    ));
    results.push(ctx.sweep_triple(
        "style.label_font_size",
        ProbeScene::Rich,
        |c| c.popup.show_labels = true,
        |c, v| c.style.label_font_size = v,
        [8.0, 12.0, 20.0],
    ));
    results.push(ctx.sweep_triple(
        "style.title_font_size",
        ProbeScene::Rich,
        |c| c.popup.show_titles = true,
        |c, v| c.style.title_font_size = v,
        [8.0, 12.0, 20.0],
    ));

    ctx.tasks.extend(results);
    let results = ctx.run();

    let total_knobs = results.len();
    let clean_knobs = results.iter().filter(|r| r.clean).count();
    let score = if total_knobs == 0 {
        0.0
    } else {
        clean_knobs as f64 / total_knobs as f64
    };
    SweepReport {
        total_knobs,
        clean_knobs,
        score,
        knobs: results,
    }
}

#[test]
fn track_t_popup_and_style_knob_sweep() {
    let report = run_full_knob_sweep();

    if let Ok(path) = std::env::var("KNOB_SWEEP_REPORT") {
        let out_path = std::path::Path::new(&path);
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).expect("create KNOB_SWEEP_REPORT parent dir");
        }
        let json = serde_json::to_string_pretty(&report).expect("serialize knob sweep report");
        std::fs::write(out_path, json + "\n").expect("write KNOB_SWEEP_REPORT");
    }

    let popup_count = report.knobs.iter().filter(|k| k.scope == "popup").count();
    let bar_count = report.knobs.iter().filter(|k| k.scope == "bar").count();
    let behavior_count = report
        .knobs
        .iter()
        .filter(|k| k.scope == "behavior")
        .count();
    println!(
        "KNOB SWEEP: {}/{} clean ({:.1}%) [popup={popup_count}, bar={bar_count}, behavior={behavior_count}]",
        report.clean_knobs,
        report.total_knobs,
        report.score * 100.0
    );
    for knob in &report.knobs {
        if !knob.clean {
            println!(
                "  FLAGGED {:30} [{}] visible_change={} clipped={} ({})",
                knob.key, knob.scope, knob.visible_change, knob.clipped, knob.notes
            );
        }
    }

    let unexpected: Vec<String> = report
        .knobs
        .iter()
        .filter(|knob| !knob.clean)
        .map(|knob| {
            format!(
                "{} [{}]: visible_change={}, clipped={} ({})",
                knob.key, knob.scope, knob.visible_change, knob.clipped, knob.notes
            )
        })
        .collect();

    assert!(
        unexpected.is_empty(),
        "knob sweep found unexpected failures:\n{}",
        unexpected.join("\n")
    );
}

#[test]
fn seeded_dead_knob_is_flagged() {
    let mut ctx = SweepContext::new();
    let base = base_config();
    let result = ctx.sweep_knob(
        "seeded.noop_knob",
        ProbeScene::Rich,
        vec![
            ("min", base.clone()),
            ("default", base.clone()),
            ("max", base.clone()),
        ],
    );
    assert!(
        !result.visible_change && !result.clean,
        "seeded no-op knob must be flagged with visible_change=false and clean=false; got {result:?}"
    );

    // Partial enum collapse (2 identical variants out of 3) must fail AllDistinct.
    let mut changed = base.clone();
    changed.popup.show_labels = true;
    let partial = ctx.sweep_knob(
        "seeded.partial_enum",
        ProbeScene::Rich,
        vec![("a", base.clone()), ("b", base), ("c", changed)],
    );
    assert!(
        !partial.visible_change && !partial.clean,
        "partial enum collapse must fail AllDistinct; got {partial:?}"
    );
}
