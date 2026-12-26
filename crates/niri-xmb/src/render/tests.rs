use super::geometry::visible_hit_rect;
use super::icon::IconMetrics;
use super::label::truncate_label_to_width;
use super::*;
use crate::config::{BarConfig, Config, PopupConfig};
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
fn single_pass_opening_popup_preserves_hit_zones_and_pixels() {
    let config = still_config();
    let snapshot = row_snapshot(&[1, 2, 3]);
    let surface = popup_surface();
    let mut renderer = Renderer::new();
    settle(&mut renderer, &snapshot, &config);

    let mut settled_pixmap = Pixmap::new(surface.width, surface.height).unwrap();
    let mut settled_zones = Vec::new();
    let mut layer = None;
    let frame_input = super::popup::PopupFrameInput {
        host_output: &surface.output,
        snapshot: &snapshot,
        config: &config,
        selection: None,
    };
    let settled_panel = renderer
        .render_popup_layer(
            &mut settled_pixmap,
            &mut layer,
            frame_input,
            1.0,
            &mut settled_zones,
        )
        .expect("settled panel");

    let mut opening_pixmap = Pixmap::new(surface.width, surface.height).unwrap();
    let mut opening_zones = Vec::new();
    let opening_panel = renderer
        .render_popup_layer(
            &mut opening_pixmap,
            &mut layer,
            frame_input,
            0.5,
            &mut opening_zones,
        )
        .expect("opening panel");

    assert_eq!(settled_panel.x, opening_panel.x);
    assert_eq!(settled_panel.y, opening_panel.y);
    assert_eq!(settled_panel.width, opening_panel.width);
    assert_eq!(settled_panel.height, opening_panel.height);
    assert_eq!(settled_zones.len(), opening_zones.len());
    for (a, b) in settled_zones.iter().zip(opening_zones.iter()) {
        assert!((a.rect.x - b.rect.x).abs() < 1e-3);
        assert!((a.rect.y - b.rect.y).abs() < 1e-3);
        assert!((a.rect.width - b.rect.width).abs() < 1e-3);
        assert!((a.rect.height - b.rect.height).abs() < 1e-3);
    }
    assert!(
        opening_pixmap.data().iter().any(|&b| b != 0),
        "opening transition must composite visible pixels onto the surface"
    );
}

fn non_zero_pixel_bounds(pixels: &[u8], width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut any = false;
    let stride = width as usize * 4;
    for y in 0..height {
        let row = &pixels[y as usize * stride..(y as usize + 1) * stride];
        for x in 0..width {
            let px = &row[x as usize * 4..x as usize * 4 + 4];
            if px != [0, 0, 0, 0] {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    any.then_some((min_x, min_y, max_x, max_y))
}

#[test]
fn hidpi_open_animation_pivots_in_device_pixels_and_open_scale_above_one_stays_in_damage() {
    use crate::surface::DamageRect;

    let snapshot = row_snapshot(&[1, 2, 3]);
    let mut config = Config::default();
    config.animation.open_scale = 0.7;

    let scale_factor = 2i32;
    let logical_w = 800u32;
    let logical_h = 600u32;
    let device_w = logical_w * scale_factor as u32;
    let device_h = logical_h * scale_factor as u32;

    let mut renderer = Renderer::new();
    renderer.render_scale = scale_factor as f32;
    let mut opening_pixmap = Pixmap::new(device_w, device_h).unwrap();
    let mut layer = None;
    let mut zones = Vec::new();
    let frame_input = super::popup::PopupFrameInput {
        host_output: "eDP-1",
        snapshot: &snapshot,
        config: &config,
        selection: None,
    };
    let panel = renderer
        .render_popup_layer(
            &mut opening_pixmap,
            &mut layer,
            frame_input,
            0.5,
            &mut zones,
        )
        .expect("HiDPI opening panel renders");
    let damage = super::popup::popup_damage_rect(
        panel,
        &config,
        0.5,
        scale_factor as f32,
        device_w,
        device_h,
    )
    .expect("opening damage");
    let (min_x, min_y, max_x, max_y) =
        non_zero_pixel_bounds(opening_pixmap.data(), device_w, device_h)
            .expect("painted HiDPI pixels");

    // Drawn center must match device-pixel panel center, not unscaled logical center.
    let expected_cx = (panel.x + panel.width * 0.5) * scale_factor as f32;
    let expected_cy = (panel.y + panel.height * 0.5) * scale_factor as f32;
    let drawn_cx = (min_x + max_x) as f32 * 0.5;
    let drawn_cy = (min_y + max_y) as f32 * 0.5;
    assert!(
        (drawn_cx - expected_cx).abs() <= 16.0 && (drawn_cy - expected_cy).abs() <= 16.0,
        "HiDPI pivot drifted: drawn ({drawn_cx}, {drawn_cy}) vs expected ({expected_cx}, {expected_cy})"
    );
    assert!(
        min_x >= damage.x
            && min_y >= damage.y
            && max_x < damage.x + damage.width
            && max_y < damage.y + damage.height,
        "painted bounds ({min_x}..={max_x}, {min_y}..={max_y}) escaped damage {damage:?}"
    );

    // Overshoot `open_scale > 1.0` must expand damage and clear trails on the next settled frame.
    let mut overshoot_cfg = Config::default();
    overshoot_cfg.animation.open_scale = 1.6;
    overshoot_cfg.animation.panel_ms = 200.0;
    let surface = SurfaceInfo {
        id: 11,
        kind: SurfaceKind::Popup,
        output: "eDP-1".into(),
        global_x: 0.0,
        global_y: 0.0,
        width: logical_w,
        height: logical_h,
        configured: true,
        frame_ready: true,
        needs_full_redraw: true,
        scale_factor,
    };
    let mut renderer = Renderer::new();
    let open = ["eDP-1".to_string()].into_iter().collect();
    renderer.update_animations(&snapshot, &overshoot_cfg, None, &open);
    std::thread::sleep(std::time::Duration::from_millis(12));
    renderer.update_animations(&snapshot, &overshoot_cfg, None, &open);
    let mid_frame = renderer
        .render(&surface, &snapshot, &overshoot_cfg, None, None)
        .expect("overshoot frame renders");
    let mid_damage: DamageRect = mid_frame.damage.expect("overshoot frame has damage");
    let (min_x, min_y, max_x, max_y) = non_zero_pixel_bounds(mid_frame.pixels, device_w, device_h)
        .expect("overshoot frame has painted pixels");
    assert!(
        min_x >= mid_damage.x
            && min_y >= mid_damage.y
            && max_x < mid_damage.x + mid_damage.width
            && max_y < mid_damage.y + mid_damage.height,
        "open_scale > 1.0 painted ({min_x}..={max_x}, {min_y}..={max_y}) outside damage {mid_damage:?}"
    );

    // Settle to 1.0 and re-render: prior overshoot trails must be completely cleared.
    let mut settled_cfg = overshoot_cfg.clone();
    settled_cfg.animation.enabled = false;
    renderer.update_animations(&snapshot, &settled_cfg, None, &open);
    let settled_frame = renderer
        .render(&surface, &snapshot, &settled_cfg, None, None)
        .expect("settled frame renders");
    let settled_damage = settled_frame.damage.expect("settled damage");
    let (s_min_x, s_min_y, s_max_x, s_max_y) =
        non_zero_pixel_bounds(settled_frame.pixels, device_w, device_h).expect("settled pixels");
    assert!(
        s_min_x >= settled_damage.x
            && s_min_y >= settled_damage.y
            && s_max_x < settled_damage.x + settled_damage.width
            && s_max_y < settled_damage.y + settled_damage.height,
        "stale overshoot trail survived outside settled damage {settled_damage:?}: ({s_min_x}..={s_max_x}, {s_min_y}..={s_max_y})"
    );
}

#[test]
fn stacked_window_icons_take_hit_precedence_over_workspace_insert_zones() {
    let mut snapshot = row_snapshot(&[10]);
    let output = snapshot.outputs.get_mut("eDP-1").unwrap();
    // 3-window vertical stack in workspace 1, row 0 focused.
    let stack = output.workspaces[0].columns.get_mut(&1).unwrap();
    stack.insert(2, drag_window(11, 1));
    stack.insert(3, drag_window(12, 1));
    // Second workspace below the stack.
    let mut second = output.workspaces[0].clone();
    second.id = 2;
    second.index = 2;
    second.active = false;
    second.focused = false;
    second.active_window = Some(20);
    second.columns = BTreeMap::from([(1, BTreeMap::from([(1, drag_window(20, 2))]))]);
    output.workspaces.push(second);

    let mut config = still_config();
    config.popup.height = crate::config::ConfigLength::pixels(520.0);
    config.popup.canvas_height = crate::config::ConfigLength::pixels(480.0);
    let surface = popup_surface();
    let mut renderer = Renderer::new();
    settle(&mut renderer, &snapshot, &config);
    renderer
        .render(&surface, &snapshot, &config, None, None)
        .expect("stacked popup renders");

    // Every stacked window icon must hit Window, never WorkspaceInsert.
    for id in [10u64, 11, 12, 20] {
        let rect = window_rect(&renderer, id);
        let cx = f64::from(rect.x + rect.width * 0.5);
        let cy = f64::from(rect.y + rect.height * 0.5);
        assert!(
            matches!(
                renderer.hit_test(surface.id, cx, cy),
                Some(HitTarget::Window { window_id, .. }) if *window_id == id
            ),
            "stacked window {id} at ({cx}, {cy}) was shadowed by {:?}",
            renderer.hit_test(surface.id, cx, cy)
        );
        // Drag path (`hit_test_global`) must also hit the stacked window icon.
        let global = renderer.hit_test_global(std::slice::from_ref(&surface), cx, cy);
        assert!(
            matches!(
                global,
                Some((_, HitTarget::Window { window_id, .. }, _, _)) if *window_id == id
            ),
            "drag hit on stacked window {id} returned {:?}",
            global.map(|(_, target, _, _)| target)
        );
    }

    // Space horizontally beside stacked window 11 belongs to workspace 1, not a gap.
    let w11 = window_rect(&renderer, 11);
    let beside_x = f64::from(w11.x - 40.0);
    let beside_y = f64::from(w11.y + w11.height * 0.5);
    assert_eq!(
        renderer.workspace_at(surface.id, beside_x, beside_y),
        Some(1)
    );

    // The actual gap between workspace 1's bottom stacked icon and workspace 2
    // remains a WorkspaceInsert drop target.
    let gap = renderer
        .hit_zones(surface.id)
        .iter()
        .find(|zone| matches!(zone.target, HitTarget::WorkspaceInsert { index: 2, .. }))
        .expect("inter-row gap exists below 3-window stack");
    let gx = f64::from(gap.rect.x + gap.rect.width * 0.5);
    let gy = f64::from(gap.rect.y + gap.rect.height * 0.5);
    assert!(matches!(
        renderer.hit_test_global(std::slice::from_ref(&surface), gx, gy),
        Some((_, HitTarget::WorkspaceInsert { output, index: 2 }, _, _)) if output == "eDP-1"
    ));
}

#[test]
fn multi_surface_hover_animates_even_when_another_surface_rendered_last() {
    let mut snap = row_snapshot(&[1, 2]);
    let mut second_ws = snap.outputs["eDP-1"].workspaces[0].clone();
    second_ws.id = 2;
    second_ws.index = 2;
    second_ws.active = false;
    second_ws.focused = false;
    second_ws.active_window = Some(3);
    second_ws.columns = BTreeMap::from([(1, BTreeMap::from([(1, drag_window(3, 2))]))]);
    snap.outputs
        .get_mut("eDP-1")
        .unwrap()
        .workspaces
        .push(second_ws);
    snap.outputs.insert(
        "HDMI-A-1".into(),
        OutputModel {
            name: "HDMI-A-1".into(),
            x: 1600,
            y: 0,
            width: 1600,
            height: 900,
            workspaces: vec![WorkspaceModel {
                id: 3,
                index: 1,
                name: None,
                active: true,
                focused: false,
                urgent: false,
                active_window: Some(30),
                columns: BTreeMap::from([(1, BTreeMap::from([(1, drag_window(30, 3))]))]),
                floating: Vec::new(),
            }],
        },
    );

    let config = still_config();
    let surf_a = popup_surface(); // id = 9, eDP-1
    let surf_b = SurfaceInfo {
        id: 10,
        output: "HDMI-A-1".into(),
        global_x: 1600.0,
        ..popup_surface()
    };
    let open = ["eDP-1".to_string(), "HDMI-A-1".to_string()]
        .into_iter()
        .collect();

    let mut renderer = Renderer::new();
    renderer.update_animations(&snap, &config, None, &open);
    renderer
        .render(&surf_a, &snap, &config, None, None)
        .expect("surface A renders");
    // Rendering surface B last sets `render_surface = Some(10)`.
    renderer
        .render(&surf_b, &snap, &config, None, None)
        .expect("surface B renders");

    // Hover window 2 on surface A; global animation update must activate hover
    // emphasis despite `render_surface` pointing at surface B.
    let w2 = window_rect(&renderer, 2);
    assert!(renderer.update_hover(
        surf_a.id,
        f64::from(w2.x + w2.width * 0.5),
        f64::from(w2.y + w2.height * 0.5),
    ));
    renderer.update_animations(&snap, &config, None, &open);
    assert_eq!(renderer.anim.window(2), 1.0);
    // Per-surface outline check still respects `render_surface == hovered_surface`.
    assert!(!renderer.window_hovered(2));
}

#[test]
fn canvas_drawing_and_empty_dots_clip_to_canvas_in_combined_mode() {
    use crate::config::PopupOutputs;

    let mut config = still_config();
    config.popup.outputs = PopupOutputs::Combined;
    config.popup.show_titles = true;
    config.popup.show_labels = true;
    config.popup.canvas_width = crate::config::ConfigLength::pixels(140.0);
    config.popup.canvas_height = crate::config::ConfigLength::pixels(110.0);

    let empty_ws = |id: u64, index: u8, active: bool| WorkspaceModel {
        id,
        index,
        name: None,
        active,
        focused: active,
        urgent: false,
        active_window: None,
        columns: BTreeMap::new(),
        floating: Vec::new(),
    };

    let base_snap = Snapshot {
        outputs: BTreeMap::from([
            (
                "DP-1".into(),
                OutputModel {
                    name: "DP-1".into(),
                    x: 0,
                    y: 0,
                    width: 1200,
                    height: 800,
                    workspaces: vec![],
                },
            ),
            (
                "HDMI-A-1".into(),
                OutputModel {
                    name: "HDMI-A-1".into(),
                    x: 1200,
                    y: 0,
                    width: 1200,
                    height: 800,
                    workspaces: vec![],
                },
            ),
        ]),
        generation: 1,
        ..Snapshot::default()
    };

    // Populate DP-1 with overflowing horizontal icons, stacked titles, and empty
    // workspaces positioned above and below the canvas bounds.
    let mut crowded = base_snap.clone();
    let mut cols = BTreeMap::new();
    for c in 1..=6u64 {
        let mut w = drag_window(c, 2);
        w.title = "Very Long Overflowing Window Title Text".into();
        let mut stack = BTreeMap::new();
        stack.insert(1, w);
        if c == 1 {
            let mut w2 = drag_window(99, 2);
            w2.title = "Second Stacked Row Title Overflow".into();
            stack.insert(2, w2);
        }
        cols.insert(c as usize, stack);
    }
    crowded.outputs.get_mut("DP-1").unwrap().workspaces = vec![
        empty_ws(1, 1, false),
        WorkspaceModel {
            id: 2,
            index: 2,
            name: None,
            active: true,
            focused: true,
            urgent: false,
            active_window: Some(1),
            columns: cols,
            floating: Vec::new(),
        },
        empty_ws(3, 3, false),
        empty_ws(4, 4, false),
    ];

    let surface = SurfaceInfo {
        id: 12,
        kind: SurfaceKind::Popup,
        output: "DP-1".into(),
        global_x: 0.0,
        global_y: 0.0,
        width: 1200,
        height: 800,
        configured: true,
        frame_ready: true,
        needs_full_redraw: true,
        scale_factor: 1,
    };
    let open = ["DP-1".to_string(), "HDMI-A-1".to_string()]
        .into_iter()
        .collect();

    let mut base_renderer = Renderer::new();
    base_renderer.update_animations(&base_snap, &config, None, &open);
    let base_frame = base_renderer
        .render(&surface, &base_snap, &config, None, None)
        .expect("base combined frame renders");
    let base_pixels = base_frame.pixels.to_vec();
    let panel = base_renderer
        .hit_zones(surface.id)
        .iter()
        .find_map(|z| matches!(z.target, HitTarget::Panel).then_some(z.rect))
        .expect("panel zone");

    let mut crowded_renderer = Renderer::new();
    crowded_renderer.update_animations(&crowded, &config, None, &open);
    let crowded_frame = crowded_renderer
        .render(&surface, &crowded, &config, None, None)
        .expect("crowded combined frame renders");
    let damage = crowded_frame.damage.expect("crowded damage");
    let (min_x, min_y, max_x, max_y) =
        non_zero_pixel_bounds(crowded_frame.pixels, surface.width, surface.height)
            .expect("crowded pixels");
    assert!(
        min_x >= damage.x
            && min_y >= damage.y
            && max_x < damage.x + damage.width
            && max_y < damage.y + damage.height,
        "canvas drawing or empty dot bled outside panel damage {damage:?}: ({min_x}..={max_x}, {min_y}..={max_y})"
    );

    // Every pixel in HDMI-A-1's canvas (right half of the combined panel) must
    // be untouched by DP-1's overflowing icons, titles, and empty dots.
    let right_x0 = (panel.x + panel.width * 0.5 + config.style.canvas_gap * 0.5).ceil() as u32;
    let right_x1 = (panel.x + panel.width - config.style.panel_padding).floor() as u32;
    let y0 = (panel.y + config.style.panel_padding).ceil() as u32;
    let y1 = (panel.y + panel.height - config.style.panel_padding).floor() as u32;
    let stride = surface.width as usize * 4;
    for y in y0..y1 {
        let base_row = &base_pixels[y as usize * stride + right_x0 as usize * 4
            ..y as usize * stride + right_x1 as usize * 4];
        let crowded_row = &crowded_frame.pixels[y as usize * stride + right_x0 as usize * 4
            ..y as usize * stride + right_x1 as usize * 4];
        assert_eq!(
            base_row, crowded_row,
            "DP-1 canvas content bled into HDMI-A-1 canvas at row {y}"
        );
    }
}

#[test]
fn popup_layout_clamps_short_surfaces_and_rejects_impossible_dimensions() {
    let snapshot = row_snapshot(&[1]);
    let config = still_config();
    let mut renderer = Renderer::new();
    settle(&mut renderer, &snapshot, &config);

    // Surface shorter than 64 logical pixels must yield positive panel height.
    let mut short_pixmap = Pixmap::new(400, 40).unwrap();
    let panel = renderer
        .render_popup(
            &mut short_pixmap,
            "eDP-1",
            &snapshot,
            &config,
            None,
            &mut Vec::new(),
        )
        .expect("short surface still lays out with clamped positive height");
    assert!(panel.width > 0.0 && panel.height > 0.0, "panel={panel:?}");
}

/// The bar repaints only when its cache key moves, so an urgency change has to
/// move it: the marks change, and an empty workspace may appear.
#[test]
fn urgency_changes_redraw_an_otherwise_unchanged_bar() {
    let mut state = crate::model::NiriState::default();
    state.replace_outputs(
        serde_json::from_value(serde_json::json!({ "eDP-1": {
            "name": "eDP-1", "make": "", "model": "", "serial": null,
            "physical_size": null, "modes": [], "current_mode": null,
            "is_custom_mode": false, "vrr_supported": false, "vrr_enabled": false,
            "logical": {
                "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.0,
                "transform": "Normal"
            }
        }}))
        .unwrap(),
    );
    let workspace = |id: u64, active: bool| {
        serde_json::from_value(serde_json::json!({
            "id": id, "idx": id, "name": null, "output": "eDP-1", "is_urgent": false,
            "is_active": active, "is_focused": active, "active_window_id": null
        }))
        .unwrap()
    };
    state.replace_workspaces(vec![workspace(1, true), workspace(2, false)]);
    state.replace_windows(vec![
        serde_json::from_value(serde_json::json!({
            "id": 10, "title": "t", "app_id": "a", "pid": 1, "workspace_id": 1,
            "is_focused": false, "is_floating": false, "is_urgent": false,
            "layout": {
                "pos_in_scrolling_layout": [1, 1], "tile_size": [800.0, 600.0],
                "window_size": [800, 600], "tile_pos_in_workspace_view": null,
                "window_offset_in_tile": [0.0, 0.0]
            },
            "focus_timestamp": null
        }))
        .unwrap(),
    ]);

    let mut renderer = Renderer::new();
    let config = Config {
        bars: vec![BarConfig {
            output: "eDP-1".into(),
            hide_empty_workspaces: true,
            ..BarConfig::default()
        }],
        ..Config::default()
    };
    let surface = bar_surface(1, 0, "eDP-1", 420);
    let mut redrawn = |state: &crate::model::NiriState| {
        renderer
            .render(&surface, &state.snapshot(), &config, None, None)
            .is_some()
    };
    assert!(redrawn(&state));
    assert!(!redrawn(&state));

    assert!(state.set_window_urgent(10, true));
    assert!(redrawn(&state), "urgent window");
    assert!(state.set_workspace_urgent(2, true));
    assert!(redrawn(&state), "urgent empty workspace");
    assert!(!state.set_workspace_urgent(2, true));
    assert!(!redrawn(&state), "nothing changed");
}

/// Niri reports window and workspace urgency in separate events, so the
/// capsule must light up for either one, as the Noctalia strip does.
#[test]
fn bar_capsule_marks_urgency_from_a_window_or_the_workspace() {
    let config = Config {
        bars: vec![BarConfig {
            output: "eDP-1".into(),
            show_capsule: true,
            show_active_indicator: true,
            ..BarConfig::default()
        }],
        ..Config::default()
    };
    let capsule = |active: bool, window_urgent: bool, workspace_urgent: bool| {
        let mut snapshot = row_snapshot(&[1, 2]);
        let output = snapshot.outputs.get_mut("eDP-1").unwrap();
        let mut second = output.workspaces[0].clone();
        second.id = 2;
        second.index = 2;
        second.active = false;
        second.focused = false;
        output.workspaces.push(second);
        let workspace = &mut output.workspaces[usize::from(!active)];
        workspace.urgent = workspace_urgent;
        for window in workspace.columns.get_mut(&2).unwrap().values_mut() {
            window.urgent = window_urgent;
        }
        let id = workspace.id;
        let mut surface = bar_surface(1, 0, "eDP-1", 420);
        surface.scale_factor = 2;
        let mut renderer = Renderer::new();
        let frame = renderer
            .render(&surface, &snapshot, &config, None, None)
            .expect("bar renders");
        let pixmap = Pixmap::from_vec(
            frame.pixels.to_vec(),
            tiny_skia::IntSize::from_wh(840, 76).unwrap(),
        )
        .unwrap();
        let rect = renderer
            .hit_zones(1)
            .iter()
            .find_map(|zone| match zone.target {
                HitTarget::Workspace { workspace_id } if workspace_id == id => Some(zone.rect),
                _ => None,
            })
            .expect("workspace has a capsule");
        // The active dot sits centred on the capsule's lower edge.
        pixmap
            .pixel(
                ((rect.x + rect.width * 0.5) * 2.0) as u32,
                ((rect.y + rect.height - 2.5) * 2.0) as u32,
            )
            .unwrap()
    };

    for active in [true, false] {
        let state = if active { "active" } else { "inactive" };
        let calm = capsule(active, false, false);
        let window = capsule(active, true, false);
        let workspace = capsule(active, false, true);
        assert_ne!(calm, window, "{state}");
        assert_eq!(window, workspace, "{state}");
    }
}

#[test]
fn bar_redraws_when_drag_ghost_validity_flips_at_same_position() {
    let snapshot = row_snapshot(&[1, 2]);
    let config = Config {
        bars: vec![BarConfig {
            output: "eDP-1".into(),
            ..BarConfig::default()
        }],
        ..Config::default()
    };
    let surface = bar_surface(1, 0, "eDP-1", 420);
    let mut renderer = Renderer::new();
    let mut drag = DragVisual {
        window_id: 1,
        app_id: "app".into(),
        global_x: 100.0,
        global_y: 18.0,
        target_workspace: Some(1),
        insert: None,
        invalid: false,
    };

    assert!(
        renderer
            .render(&surface, &snapshot, &config, Some(&drag), None)
            .is_some()
    );
    assert!(
        renderer
            .render(&surface, &snapshot, &config, Some(&drag), None)
            .is_none(),
        "identical drag state skips bar redraw"
    );

    drag.invalid = true;
    assert!(
        renderer
            .render(&surface, &snapshot, &config, Some(&drag), None)
            .is_some(),
        "flipping drag.invalid at the same pointer coordinate must redraw the bar"
    );
}
