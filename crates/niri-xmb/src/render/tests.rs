use super::geometry::visible_hit_rect;
use super::icon::IconMetrics;
use super::label::truncate_label_to_width;
use super::*;
use crate::config::{BarConfig, Config, PopupConfig, PopupOutputs};
use crate::model::{OutputModel, Snapshot, WindowModel, WorkspaceModel};
use crate::surface::{SurfaceInfo, SurfaceKind};
use crate::text::TextRenderer;
use std::collections::BTreeMap;
use tiny_skia::Pixmap;

#[test]
fn partially_visible_icon_keeps_visible_hit_area() {
    let canvas = Rect {
        x: 10.0,
        y: 10.0,
        width: 100.0,
        height: 100.0,
    };
    let icon = Rect {
        x: 95.0,
        y: 40.0,
        width: 30.0,
        height: 30.0,
    };

    let hit = visible_hit_rect(icon, canvas).unwrap();
    assert_eq!(hit.x, 95.0);
    assert_eq!(hit.width, 15.0);
    assert!(hit.contains(109.0, 55.0));
    assert!(!hit.contains(110.0, 55.0));
}

#[test]
fn popup_grab_hit_is_limited_to_the_panel_border_inset() {
    let mut renderer = Renderer::new();
    renderer.hit_zones.insert(
        1,
        vec![HitZone {
            rect: Rect {
                x: 10.0,
                y: 20.0,
                width: 100.0,
                height: 80.0,
            },
            target: HitTarget::Panel,
        }],
    );

    assert!(renderer.panel_grab_hit(1, 12.0, 50.0, 4.0));
    assert!(renderer.panel_grab_hit(1, 50.0, 97.0, 4.0));
    assert!(!renderer.panel_grab_hit(1, 50.0, 60.0, 4.0));
    assert!(!renderer.panel_grab_hit(1, 5.0, 50.0, 4.0));
}
fn snapshot() -> Snapshot {
    Snapshot {
        outputs: BTreeMap::from([
            (
                "eDP-1".into(),
                OutputModel {
                    name: "eDP-1".into(),
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    workspaces: Vec::new(),
                },
            ),
            (
                "HDMI-A-1".into(),
                OutputModel {
                    name: "HDMI-A-1".into(),
                    x: 1920,
                    y: 0,
                    width: 2560,
                    height: 1440,
                    workspaces: Vec::new(),
                },
            ),
        ]),
        generation: 7,
        ..Snapshot::default()
    }
}

fn bar_surface(id: usize, index: usize, output: &str, width: u32) -> SurfaceInfo {
    SurfaceInfo {
        id,
        kind: SurfaceKind::Bar(index),
        output: output.into(),
        global_x: 0.0,
        global_y: 0.0,
        width,
        height: 38,
        configured: true,
        frame_ready: true,
        needs_full_redraw: false,
        scale_factor: 1,
    }
}

#[test]
fn labels_do_not_change_the_popup_layout() {
    let mut renderer = Renderer::new();
    let snapshot = snapshot();
    let config = Config::default();
    let labelled = Config {
        popup: PopupConfig {
            show_labels: true,
            ..config.popup.clone()
        },
        ..config.clone()
    };

    let mut plain_pixmap = Pixmap::new(1600, 900).unwrap();
    let plain = renderer
        .render_popup(
            &mut plain_pixmap,
            "eDP-1",
            &snapshot,
            &config,
            None,
            &mut Vec::new(),
        )
        .expect("popup renders");
    let mut labelled_pixmap = Pixmap::new(1600, 900).unwrap();
    let with_labels = renderer
        .render_popup(
            &mut labelled_pixmap,
            "eDP-1",
            &snapshot,
            &labelled,
            None,
            &mut Vec::new(),
        )
        .expect("popup renders");

    // The output name is an overlay in the canvas corner, so turning labels
    // on must not move the panel or the canvases inside it.
    assert_eq!(plain.x, with_labels.x);
    assert_eq!(plain.y, with_labels.y);
    assert_eq!(plain.width, with_labels.width);
    assert_eq!(plain.height, with_labels.height);
}

#[test]
fn panel_fill_modes_change_pixels() {
    use crate::config::BackgroundMode;

    let snapshot = row_snapshot(&[]);
    let surface = popup_surface();
    let mut legacy = still_config();
    legacy.style.background_mode = BackgroundMode::Linear;
    legacy.style.background_angle = 180.0;
    let mut flat = legacy.clone();
    flat.style.background_mode = BackgroundMode::Flat;
    let mut radial = legacy.clone();
    radial.style.background_mode = BackgroundMode::Radial;

    let render = |config: &Config| {
        let mut renderer = Renderer::new();
        settle(&mut renderer, &snapshot, config);
        renderer
            .render(&surface, &snapshot, config, None, None)
            .expect("popup renders")
            .pixels
            .to_vec()
    };
    let legacy_pixels = render(&legacy);
    assert_ne!(legacy_pixels, render(&flat));
    assert_ne!(legacy_pixels, render(&radial));
    legacy.style.background_mode = BackgroundMode::Linear;
    legacy.style.background_angle = 90.0;
    assert_ne!(legacy_pixels, render(&legacy));
}

#[test]
fn unchanged_bar_is_not_redrawn_for_unrelated_dirty_frames() {
    let mut renderer = Renderer::new();
    let config = Config {
        bars: vec![BarConfig {
            output: "eDP-1".into(),
            ..BarConfig::default()
        }],
        ..Config::default()
    };
    let snapshot = snapshot();
    let surface = bar_surface(1, 0, "eDP-1", 420);

    assert!(
        renderer
            .render(&surface, &snapshot, &config, None, None)
            .is_some()
    );
    assert!(
        renderer
            .render(&surface, &snapshot, &config, None, None)
            .is_none()
    );
}

#[test]
fn scale_invalidation_bypasses_unchanged_bar_cache() {
    let mut renderer = Renderer::new();
    let config = Config {
        bars: vec![BarConfig {
            output: "eDP-1".into(),
            ..BarConfig::default()
        }],
        ..Config::default()
    };
    let snapshot = snapshot();
    let mut surface = bar_surface(1, 0, "eDP-1", 420);

    assert!(
        renderer
            .render(&surface, &snapshot, &config, None, None)
            .is_some()
    );
    surface.needs_full_redraw = true;
    assert!(
        renderer
            .render(&surface, &snapshot, &config, None, None)
            .is_some(),
        "scale invalidation must redraw an otherwise unchanged bar"
    );
}

#[test]
fn each_surface_keeps_its_own_sized_canvas() {
    let mut renderer = Renderer::new();
    let config = Config {
        bars: vec![
            BarConfig {
                output: "eDP-1".into(),
                ..BarConfig::default()
            },
            BarConfig {
                output: "HDMI-A-1".into(),
                ..BarConfig::default()
            },
        ],
        ..Config::default()
    };
    let snapshot = snapshot();
    let laptop = bar_surface(1, 0, "eDP-1", 420);
    let desktop = bar_surface(2, 1, "HDMI-A-1", 640);

    assert!(
        renderer
            .render(&laptop, &snapshot, &config, None, None)
            .is_some()
    );
    assert!(
        renderer
            .render(&desktop, &snapshot, &config, None, None)
            .is_some()
    );

    assert_eq!(renderer.surfaces[&1].canvas.as_ref().unwrap().width(), 420);
    assert_eq!(renderer.surfaces[&2].canvas.as_ref().unwrap().width(), 640);
}

#[test]
fn hidden_surface_releases_its_render_buffers() {
    let mut renderer = Renderer::new();
    let config = Config {
        bars: vec![BarConfig {
            output: "eDP-1".into(),
            ..BarConfig::default()
        }],
        ..Config::default()
    };
    let snapshot = snapshot();
    let surface = bar_surface(1, 0, "eDP-1", 420);

    assert!(
        renderer
            .render(&surface, &snapshot, &config, None, None)
            .is_some()
    );
    renderer.retain_surfaces(&[]);

    assert!(renderer.surfaces.is_empty());
    assert!(renderer.hit_zones.is_empty());
}

fn drag_window(id: u64, workspace_id: u64) -> WindowModel {
    WindowModel {
        id,
        workspace_id,
        app_id: format!("app-{id}"),
        title: String::new(),
        focused: false,
        urgent: false,
        floating: false,
        column: None,
        tile_width: 400.0,
        tile_height: 300.0,
        x: None,
        y: None,
    }
}

/// One output, one workspace holding `ids` left to right.
fn row_snapshot(ids: &[u64]) -> Snapshot {
    let columns = ids
        .iter()
        .enumerate()
        .map(|(index, id)| (index + 1, BTreeMap::from([(1, drag_window(*id, 1))])))
        .collect();
    Snapshot {
        outputs: BTreeMap::from([(
            "eDP-1".into(),
            OutputModel {
                name: "eDP-1".into(),
                x: 0,
                y: 0,
                width: 1600,
                height: 900,
                workspaces: vec![WorkspaceModel {
                    id: 1,
                    index: 1,
                    name: None,
                    active: true,
                    focused: true,
                    urgent: false,
                    active_window: ids.first().copied(),
                    columns,
                    floating: Vec::new(),
                }],
            },
        )]),
        generation: 1,
        ..Snapshot::default()
    }
}

fn popup_surface() -> SurfaceInfo {
    SurfaceInfo {
        id: 9,
        kind: SurfaceKind::Popup,
        output: "eDP-1".into(),
        global_x: 0.0,
        global_y: 0.0,
        width: 1600,
        height: 900,
        configured: true,
        frame_ready: true,
        needs_full_redraw: true,
        scale_factor: 1,
    }
}

fn still_config() -> Config {
    let mut config = Config::default();
    config.animation.enabled = false;
    config
}

fn settle(renderer: &mut Renderer, snapshot: &Snapshot, config: &Config) {
    let open = ["eDP-1".to_string()].into_iter().collect();
    for _ in 0..3 {
        renderer.update_animations(snapshot, config, None, &open);
    }
}

fn window_rect(renderer: &Renderer, window_id: u64) -> Rect {
    renderer
        .hit_zones(9)
        .iter()
        .find_map(|zone| match zone.target {
            HitTarget::Window {
                window_id: id,
                rect,
                ..
            } if id == window_id => Some(rect),
            _ => None,
        })
        .expect("window has a hit zone")
}

fn drag_of(window_id: u64) -> DragVisual {
    DragVisual {
        window_id,
        app_id: format!("app-{window_id}"),
        global_x: 800.0,
        global_y: 450.0,
        target_workspace: Some(1),
        insert: None,
        invalid: false,
    }
}

#[test]
fn the_dragged_window_keeps_a_hit_zone_and_is_drawn_as_a_placeholder() {
    let config = still_config();
    let snapshot = row_snapshot(&[1, 2, 3]);
    let surface = popup_surface();

    let mut plain = Renderer::new();
    settle(&mut plain, &snapshot, &config);
    let plain_pixels = plain
        .render(&surface, &snapshot, &config, None, None)
        .unwrap()
        .pixels
        .to_vec();

    let mut dragging = Renderer::new();
    settle(&mut dragging, &snapshot, &config);
    let drag = drag_of(2);
    let dragged_pixels = dragging
        .render(&surface, &snapshot, &config, Some(&drag), None)
        .unwrap()
        .pixels
        .to_vec();

    // The release lands on the pointer, which the placeholder sits under:
    // it must stay hittable or the preview could not hold its gap.
    let slot = window_rect(&dragging, 2);
    let unmoved = window_rect(&plain, 2);
    assert_eq!(
        (slot.x, slot.y),
        (unmoved.x, unmoved.y),
        "the slot does not move"
    );
    assert_ne!(plain_pixels, dragged_pixels, "drag draws something");

    let width = surface.width as usize;
    let slot_pixels = |pixels: &[u8]| -> Vec<u8> {
        let (x0, x1) = (slot.x as usize, (slot.x + slot.width) as usize);
        let (y0, y1) = (slot.y as usize, (slot.y + slot.height) as usize);
        (y0..y1)
            .flat_map(|y| pixels[(y * width + x0) * 4..(y * width + x1) * 4].to_vec())
            .collect()
    };
    assert_ne!(
        slot_pixels(&plain_pixels),
        slot_pixels(&dragged_pixels),
        "the slot is dimmed, not left as the ordinary icon"
    );
}

#[test]
fn a_layout_change_slides_windows_instead_of_jumping() {
    let config = Config::default();
    let before = row_snapshot(&[1, 2, 3]);
    let after = row_snapshot(&[2, 1, 3]);
    let surface = popup_surface();
    let open = ["eDP-1".to_string()].into_iter().collect();

    let mut renderer = Renderer::new();
    let still = still_config();
    settle(&mut renderer, &before, &still);
    renderer.render(&surface, &before, &still, None, None);
    let start = window_rect(&renderer, 1).x;

    // Animations on: window 1 moves one column right, window 2 left.
    renderer.update_animations(&after, &config, None, &open);
    std::thread::sleep(std::time::Duration::from_millis(12));
    let moving = renderer.update_animations(&after, &config, None, &open);
    assert!(moving, "a re-ordered row asks for frames");
    renderer.render(&surface, &after, &config, None, None);
    let mid = window_rect(&renderer, 1).x;

    let target = IconMetrics::new(&config).column_step;
    assert!(
        mid > start && mid < start + target + 0.5,
        "mid-slide x {mid} sits between {start} and the new slot"
    );
}

#[test]
fn workspace_gaps_map_to_insertion_targets() {
    let mut snapshot = row_snapshot(&[1, 2, 3]);
    let output = snapshot.outputs.get_mut("eDP-1").unwrap();
    let mut second = output.workspaces[0].clone();
    second.id = 2;
    second.index = 2;
    second.active = false;
    second.focused = false;
    second.active_window = Some(21);
    second.columns = BTreeMap::from([(1, BTreeMap::from([(1, drag_window(21, 2))]))]);
    output.workspaces.push(second);

    let config = still_config();
    let surface = popup_surface();
    let mut renderer = Renderer::new();
    settle(&mut renderer, &snapshot, &config);
    renderer
        .render(&surface, &snapshot, &config, None, None)
        .expect("popup renders");

    let gap = renderer
        .hit_zones(surface.id)
        .iter()
        .find(|zone| matches!(zone.target, HitTarget::WorkspaceInsert { index: 2, .. }))
        .expect("the gap between the two rows is a drop target");
    let (x, y) = (
        f64::from(gap.rect.x + gap.rect.width * 0.5),
        f64::from(gap.rect.y + gap.rect.height * 0.5),
    );
    assert!(matches!(
        renderer.hit_test(surface.id, x, y),
        Some(HitTarget::WorkspaceInsert { output, index: 2 }) if output == "eDP-1"
    ));

    // The empty space above the first row is the slot above slot 1.
    let above = renderer
        .hit_zones(surface.id)
        .iter()
        .find(|zone| matches!(zone.target, HitTarget::WorkspaceInsert { index: 1, .. }))
        .expect("space above the first row is a drop target");
    assert!(above.rect.y <= gap.rect.y);
}

#[test]
fn the_insert_line_is_drawn_for_a_new_workspace_gap() {
    let snapshot = row_snapshot(&[1, 2, 3]);
    let surface = popup_surface();
    let config = still_config();
    let render_with = |insert: Option<InsertVisual>| {
        let mut renderer = Renderer::new();
        settle(&mut renderer, &snapshot, &config);
        renderer
            .render(
                &surface,
                &snapshot,
                &config,
                Some(&DragVisual {
                    insert,
                    ..drag_of(2)
                }),
                None,
            )
            .expect("popup renders")
            .pixels
            .to_vec()
    };
    assert_ne!(
        render_with(None),
        render_with(Some(InsertVisual {
            output: "eDP-1".into(),
            index: 1,
        }))
    );
}

fn render_with_hover(
    snapshot: &Snapshot,
    config: &Config,
    surface: &SurfaceInfo,
    hover: Option<(f64, f64)>,
) -> Vec<u8> {
    let mut renderer = Renderer::new();
    settle(&mut renderer, snapshot, config);
    renderer
        .render(surface, snapshot, config, None, None)
        .expect("popup renders");
    if let Some((x, y)) = hover {
        renderer.update_hover(surface.id, x, y);
    }
    renderer
        .render(surface, snapshot, config, None, None)
        .expect("popup renders")
        .pixels
        .to_vec()
}

fn row_hover_point(renderer: &Renderer) -> (f64, f64) {
    let row = renderer
        .hit_zones(9)
        .iter()
        .find_map(|zone| match zone.target {
            HitTarget::Canvas { .. } => Some(zone.rect),
            _ => None,
        })
        .expect("workspace row zone");
    (
        f64::from(row.x) + 1.0,
        f64::from(row.y) + f64::from(row.height) * 0.5,
    )
}

#[test]
fn the_workspace_hover_outline_can_be_disabled() {
    let snapshot = row_snapshot(&[1, 2, 3]);
    let surface = popup_surface();
    let on = still_config();
    let mut off = on.clone();
    off.style.workspace_hover_outline = false;

    let mut probe = Renderer::new();
    settle(&mut probe, &snapshot, &on);
    probe
        .render(&surface, &snapshot, &on, None, None)
        .expect("popup renders");
    let hover = row_hover_point(&probe);

    let plain = render_with_hover(&snapshot, &on, &surface, None);
    let outlined = render_with_hover(&snapshot, &on, &surface, Some(hover));
    let hidden = render_with_hover(&snapshot, &off, &surface, Some(hover));
    assert_ne!(plain, outlined, "the hover outline changes pixels");
    assert_eq!(
        plain, hidden,
        "disabling the outline must restore the plain render"
    );
}

#[test]
fn the_icon_outline_can_be_disabled() {
    let snapshot = row_snapshot(&[1, 2, 3]);
    let surface = popup_surface();
    let on = still_config();
    let mut off = on.clone();
    off.style.icon_outline = false;

    let mut probe = Renderer::new();
    settle(&mut probe, &snapshot, &on);
    probe
        .render(&surface, &snapshot, &on, None, None)
        .expect("popup renders");
    let icon = window_rect(&probe, 2);
    let hover = (
        f64::from(icon.x + icon.width * 0.5),
        f64::from(icon.y + icon.height * 0.5),
    );

    let plain = render_with_hover(&snapshot, &on, &surface, None);
    let outlined = render_with_hover(&snapshot, &on, &surface, Some(hover));
    let hidden = render_with_hover(&snapshot, &off, &surface, Some(hover));
    assert_ne!(plain, outlined, "the icon outline changes pixels");
    assert_eq!(
        plain, hidden,
        "disabling the outline must restore the plain render"
    );
}

#[test]
fn the_ghost_and_the_destination_row_show_where_a_release_lands() {
    let config = still_config();
    let snapshot = row_snapshot(&[1, 2, 3]);
    let surface = popup_surface();

    let render_with = |drag: DragVisual| {
        let mut renderer = Renderer::new();
        settle(&mut renderer, &snapshot, &config);
        renderer
            .render(&surface, &snapshot, &config, Some(&drag), None)
            .unwrap()
            .pixels
            .to_vec()
    };
    let valid = render_with(drag_of(2));
    let invalid = render_with(DragVisual {
        invalid: true,
        ..drag_of(2)
    });
    let elsewhere = render_with(DragVisual {
        target_workspace: None,
        ..drag_of(2)
    });
    assert_ne!(valid, invalid, "an invalid target marks the ghost");
    assert_ne!(valid, elsewhere, "the destination row is highlighted");
}

/// Truncation must still produce the longest prefix that fits, and must
/// not measure every prefix on the way there.
#[test]
fn truncation_keeps_the_longest_prefix_that_fits() {
    let mut text = TextRenderer::new();
    let label = "a very long window title that will not fit";
    let full = text.measure(label, 14.0);

    // Room for everything: unchanged.
    assert_eq!(
        truncate_label_to_width(&mut text, label, full + 10.0, 14.0),
        label
    );
    // No room at all.
    assert_eq!(truncate_label_to_width(&mut text, label, 0.0, 14.0), "");

    let clipped = truncate_label_to_width(&mut text, label, full / 2.0, 14.0);
    assert!(
        clipped.ends_with('…'),
        "clipped label must be marked: {clipped:?}"
    );
    assert!(
        text.measure(&clipped, 14.0) <= full / 2.0,
        "clipped label must actually fit"
    );
    assert!(clipped.chars().count() < label.chars().count());
}

#[test]
fn optical_material_keeps_geometry_and_updates_from_the_backdrop() {
    let snapshot = snapshot();
    let surface = popup_surface();
    let mut config = still_config();
    let mut renderer = Renderer::new();
    settle(&mut renderer, &snapshot, &config);
    renderer
        .render(&surface, &snapshot, &config, None, None)
        .unwrap();
    let before: Vec<_> = renderer
        .hit_zones(surface.id)
        .iter()
        .map(|z| (z.rect.x, z.rect.y, z.rect.width, z.rect.height))
        .collect();
    config.style.glass_enabled = true;
    // Rebuild on every revision so the frame comparison is deterministic;
    // coalescing itself is covered by the glass tests.
    config.style.glass_refresh_hz = 0.0;
    let mut bg = Pixmap::new(surface.width, surface.height).unwrap();
    bg.fill(tiny_skia::Color::from_rgba8(30, 60, 100, 255));
    renderer.set_backdrop(
        surface.output.clone(),
        crate::glass::Backdrop {
            pixels: std::sync::Arc::new(bg),
            revision: 1,
            resolution: 1.0,
        },
    );
    let first = renderer
        .render(&surface, &snapshot, &config, None, None)
        .unwrap()
        .pixels
        .to_vec();
    let after: Vec<_> = renderer
        .hit_zones(surface.id)
        .iter()
        .map(|z| (z.rect.x, z.rect.y, z.rect.width, z.rect.height))
        .collect();
    assert_eq!(before, after);
    let mut bg = Pixmap::new(surface.width, surface.height).unwrap();
    bg.fill(tiny_skia::Color::from_rgba8(180, 160, 140, 255));
    renderer.set_backdrop(
        surface.output.clone(),
        crate::glass::Backdrop {
            pixels: std::sync::Arc::new(bg),
            revision: 2,
            resolution: 1.0,
        },
    );
    let second = renderer
        .render(&surface, &snapshot, &config, None, None)
        .unwrap()
        .pixels
        .to_vec();
    assert_ne!(first, second);
    renderer.clear_backdrops();
    assert!(renderer.backdrops.is_empty());
}

#[test]
fn bar_render_keeps_popup_backdrop_and_capture_loss_requests_fallback() {
    let mut renderer = Renderer::new();
    let pixels = std::sync::Arc::new(Pixmap::new(1920, 1080).unwrap());
    renderer.set_backdrop(
        "eDP-1".into(),
        crate::glass::Backdrop {
            pixels,
            revision: 1,
            resolution: 1.0,
        },
    );
    let surface = SurfaceInfo {
        id: 1234,
        kind: SurfaceKind::Bar(0),
        output: "eDP-1".into(),
        global_x: 0.0,
        global_y: 0.0,
        width: 1920,
        height: 48,
        configured: true,
        frame_ready: true,
        needs_full_redraw: true,
        scale_factor: 1,
    };
    let mut config = Config::default();
    config.bars.push(BarConfig::default());
    renderer.render(&surface, &snapshot(), &config, None, None);
    assert_eq!(renderer.backdrops["eDP-1"].pixels.height(), 1080);
    assert!(renderer.clear_backdrops());
    assert!(!renderer.clear_backdrops());
}

#[test]
fn visual_surface_rect_has_shadow_margin_and_covers_panel() {
    let config = still_config();
    let panel = Rect {
        x: 400.0,
        y: 300.0,
        width: 600.0,
        height: 400.0,
    };
    let rect = popup_visual_rect(panel, &config.style, 1600.0, 900.0);
    let margin = popup_shadow_margin(&config.style);
    assert!(margin >= config.style.shadow_spread);
    assert_eq!(rect.x, panel.x - margin);
    assert_eq!(rect.y, panel.y - margin);
    assert_eq!(rect.width, panel.width + margin * 2.0);
    assert_eq!(rect.height, panel.height + margin * 2.0);
    assert!(rect.contains(panel.x as f64, panel.y as f64));
}

#[test]
fn visual_surface_rect_clamps_to_the_output_edges() {
    let config = still_config();
    let margin = popup_shadow_margin(&config.style);
    let top_left = popup_visual_rect(
        Rect {
            x: 0.0,
            y: 0.0,
            width: 300.0,
            height: 200.0,
        },
        &config.style,
        1600.0,
        900.0,
    );
    assert_eq!(top_left.x, 0.0);
    assert_eq!(top_left.y, 0.0);
    assert_eq!(top_left.width, 300.0 + margin);
    assert_eq!(top_left.height, 200.0 + margin);

    let bottom_right = popup_visual_rect(
        Rect {
            x: 1550.0,
            y: 850.0,
            width: 50.0,
            height: 50.0,
        },
        &config.style,
        1600.0,
        900.0,
    );
    assert_eq!(bottom_right.x + bottom_right.width, 1600.0);
    assert_eq!(bottom_right.y + bottom_right.height, 900.0);
}

#[test]
fn compositor_visual_is_translucent_with_blur_and_opaque_without_it() {
    let mut config = still_config();
    config.style.glass_enabled = true;
    // Take the shadow out of the sample so the alpha measures the body paint.
    config.style.shadow = crate::draw::StyleColor::parse("#00000000").unwrap();
    config.popup.outputs = PopupOutputs::Focused;
    let snapshot = snapshot();
    let mut renderer = Renderer::new();
    let frame = renderer
        .popup_frame("eDP-1", &snapshot, &config)
        .expect("popup frame");
    let view = (frame.visual.x, frame.visual.y);
    // Sample inside the panel padding, clear of the workspace canvas and the
    // border stroke.
    let sample_x = ((frame.panel.x + 3.0) - view.0) as u32;
    let sample_y = ((frame.panel.y + frame.panel.height * 0.5) - view.1) as u32;

    let render = |renderer: &mut Renderer, blur: bool| {
        renderer.set_compositor_blur(blur);
        let mut layer = None;
        let mut pixmap =
            Pixmap::new(frame.visual.width as u32, frame.visual.height as u32).unwrap();
        let panel = renderer
            .render_popup_layer(
                &mut pixmap,
                &mut layer,
                "eDP-1",
                &snapshot,
                &config,
                None,
                1.0,
                &mut Vec::new(),
                Some(view),
            )
            .expect("visual renders");
        assert_eq!(panel.x, frame.panel.x - view.0);
        assert_eq!(panel.y, frame.panel.y - view.1);
        pixmap
            .pixel(sample_x, sample_y)
            .expect("sample inside the visual surface")
            .alpha()
    };

    let blurred = render(&mut renderer, true);
    assert!(
        blurred < 128,
        "compositor blur keeps the tint translucent: {blurred}"
    );
    let opaque = render(&mut renderer, false);
    assert!(
        opaque >= 200,
        "without the blur capability the panel keeps its theme fill: {opaque}"
    );
}
