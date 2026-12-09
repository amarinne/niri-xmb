//! Repeatable headless performance benchmark harness for `niri-xmb`.
//!
//! Run with:
//!   cargo run --release --example perf_bench -p niri-xmb

use niri_xmb::config::{BackgroundMode, Config, PopupOutputs};
use niri_xmb::draw::{IconBitmap, blit_icon_alpha};
use niri_xmb::icons::IconCache;
use niri_xmb::model::{NiriState, OutputModel, Snapshot, WindowModel, WorkspaceModel};
use niri_xmb::pad_probe;
use niri_xmb::render::{Renderer, SelectionVisual};
use niri_xmb::surface::{SurfaceInfo, SurfaceKind};
use niri_xmb::text::TextRenderer;
use niri_xmb::wire::SnapshotJson;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

const APP_COUNT: usize = 20;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|arg| arg == "--child") {
        let mode = args.get(pos + 1).map(String::as_str).unwrap_or("");
        let fixture_dir = args.get(pos + 2).map(PathBuf::from);
        run_child_mode(mode, fixture_dir.as_deref());
        return;
    }

    let fixture_root = create_fixture_xdg_tree();
    let fixture_xdg = fixture_root.to_string_lossy().into_owned();

    println!(
        "{:<34} {:>10} {:>10} {:>10} {:>10} {:>7} {:>5}",
        "benchmark", "median", "mean", "min", "max", "cv%", "runs"
    );
    println!("{}", "-".repeat(92));

    // 1. Frame time: popup navigation (1x and 2x HiDPI)
    let nav_1x = bench_popup_nav(&fixture_xdg, 1, 7, 30);
    print_time_row("popup_nav_1x (2560x1440)", &nav_1x);

    let nav_2x = bench_popup_nav(&fixture_xdg, 2, 7, 20);
    print_time_row("popup_nav_2x (5120x2880)", &nav_2x);

    // 2. Frame time: popup open/close scale animation (2x HiDPI)
    let open_2x = bench_popup_open_anim(&fixture_xdg, 2, 7, 15);
    print_time_row("popup_open_anim_2x (5120x2880)", &open_2x);

    // 3. Frame time: bar render (2x HiDPI)
    let bar_2x = bench_bar_render(&fixture_xdg, 2, 7, 30);
    print_time_row("bar_render_2x (5120x76)", &bar_2x);

    // 4. Microbenchmarks: icon blit and text draw
    let blit_512 = bench_blit_icon(512, 80, 9, 50);
    print_time_row("blit_icon_512_to_80 (x10)", &blit_512);

    let text_warm = bench_text_draw_warm(9, 100);
    print_time_row("text_draw_warm (x20)", &text_warm);

    // 5. Startup to first frame (fresh child processes so caches & fonts are cold)
    let cold_renderer = bench_child_ms("startup-renderer", None, 7);
    print_time_row("startup_renderer_new (cold)", &cold_renderer);

    let cold_first_1x = bench_child_ms("startup-first-frame-1x", Some(&fixture_root), 7);
    print_time_row("startup_first_frame_1x (cold)", &cold_first_1x);

    let cold_real_icons = bench_child_ms("startup-real-icons", None, 7);
    print_time_row("startup_icons_real_20 (cold)", &cold_real_icons);

    // 6. Background / event-loop hot paths
    let pad_scan = bench_pad_discover(7);
    print_time_row("pad_discover_automatic", &pad_scan);

    let snap_json = bench_snapshot_and_json(9, 50);
    print_time_row("snapshot_build_and_json", &snap_json);

    // 7. RSS (isolated child processes reporting VmRSS in KiB)
    println!();
    println!(
        "{:<34} {:>10} {:>10} {:>10} {:>10} {:>7} {:>5}",
        "memory (VmRSS MiB)", "median", "mean", "min", "max", "cv%", "runs"
    );
    println!("{}", "-".repeat(92));

    let rss_baseline = bench_child_rss_mib("rss-empty", None, 5);
    print_mib_row("rss_empty_process", &rss_baseline);

    let rss_text = bench_child_rss_mib("rss-text", None, 5);
    print_mib_row("rss_text_renderer", &rss_text);

    let rss_icons = bench_child_rss_mib("rss-icons", Some(&fixture_root), 5);
    print_mib_row("rss_icon_cache_20_mixed", &rss_icons);

    let rss_popup_2x = bench_child_rss_mib("rss-popup-2x", Some(&fixture_root), 5);
    print_mib_row("rss_popup_frame_2x", &rss_popup_2x);

    let _ = std::fs::remove_dir_all(&fixture_root);
}

fn run_child_mode(mode: &str, fixture_root: Option<&Path>) {
    match mode {
        "startup-renderer" => {
            let start = Instant::now();
            let renderer = Renderer::new();
            black_box(&renderer);
            println!("{:.6}", start.elapsed().as_secs_f64() * 1000.0);
        }
        "startup-first-frame-1x" => {
            let start = Instant::now();
            let mut renderer = Renderer::new();
            let mut config = bench_config();
            config.animation.enabled = false;
            let snapshot = bench_snapshot();
            let open_outputs: HashSet<String> = snapshot.outputs.keys().cloned().collect();
            let surface = popup_surface(1, "DP-1", 2560, 1440, 1);
            let sel = selection_for(&snapshot, "DP-1", 1, Some(101));
            renderer.update_animations(&snapshot, &config, Some(&sel), &open_outputs);
            let frame = renderer.render(&surface, &snapshot, &config, None, Some(&sel));
            black_box(frame.map(|f| f.pixels.len()));
            println!("{:.6}", start.elapsed().as_secs_f64() * 1000.0);
        }
        "startup-real-icons" => {
            let app_ids = discover_system_app_ids(20);
            let start = Instant::now();
            let mut icons = IconCache::new();
            let mut hits = 0usize;
            for app_id in &app_ids {
                if icons.get(app_id).is_some() {
                    hits += 1;
                }
            }
            black_box(hits);
            println!("{:.6}", start.elapsed().as_secs_f64() * 1000.0);
        }
        "rss-empty" => {
            println!("{:.3}", read_vm_rss_mib());
        }
        "rss-text" => {
            let text = TextRenderer::new();
            black_box(&text);
            println!("{:.3}", read_vm_rss_mib());
        }
        "rss-icons" => {
            let _ = fixture_root;
            let mut icons = IconCache::new();
            let mut total_bytes = 0usize;
            for idx in 0..APP_COUNT {
                let app_id = format!("org.bench.app{idx:02}");
                if let Some((_, _, pixels)) = icons.get(&app_id) {
                    total_bytes += pixels.len();
                }
            }
            black_box(total_bytes);
            println!("{:.3}", read_vm_rss_mib());
        }
        "rss-popup-2x" => {
            let mut renderer = Renderer::new();
            let mut config = bench_config();
            config.animation.enabled = false;
            let snapshot = bench_snapshot();
            let open_outputs: HashSet<String> = snapshot.outputs.keys().cloned().collect();
            let surface = popup_surface(1, "DP-1", 2560, 1440, 2);
            let sel = selection_for(&snapshot, "DP-1", 1, Some(101));
            renderer.update_animations(&snapshot, &config, Some(&sel), &open_outputs);
            let frame = renderer.render(&surface, &snapshot, &config, None, Some(&sel));
            black_box(frame.map(|f| f.pixels.len()));
            println!("{:.3}", read_vm_rss_mib());
        }
        other => panic!("unknown child mode: {other}"),
    }
}

fn bench_child_ms(mode: &str, fixture_root: Option<&Path>, runs: usize) -> Vec<f64> {
    let exe = std::env::current_exe().expect("current_exe");
    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let mut cmd = Command::new(&exe);
        cmd.arg("--child").arg(mode);
        if let Some(root) = fixture_root {
            cmd.arg(root);
            cmd.env("XDG_DATA_HOME", root);
        }
        let out = cmd.output().expect("spawn child bench");
        assert!(
            out.status.success(),
            "child {mode} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let value: f64 = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .expect("parse child ms");
        samples.push(value);
    }
    samples
}

fn bench_child_rss_mib(mode: &str, fixture_root: Option<&Path>, runs: usize) -> Vec<f64> {
    bench_child_ms(mode, fixture_root, runs)
}

fn bench_popup_nav(fixture_xdg: &str, scale: i32, runs: usize, frames_per_run: usize) -> Vec<f64> {
    let exe = std::env::current_exe().expect("current_exe");
    let _ = exe;
    // Run in-process with XDG_DATA_HOME pointed at our fixture before IconCache scans.
    // SAFETY: perf_bench is single-threaded here before any threads are spawned.
    unsafe {
        std::env::set_var("XDG_DATA_HOME", fixture_xdg);
    }
    let mut renderer = Renderer::new();
    let mut config = bench_config();
    let snapshot = bench_snapshot();
    let open_outputs: HashSet<String> = snapshot.outputs.keys().cloned().collect();
    let surface = popup_surface(1, "DP-1", 2560, 1440, scale);

    // Snap panel open and warm icon/text caches before measuring steady-state nav animation.
    config.animation.enabled = false;
    let sel_a = selection_for(&snapshot, "DP-1", 1, Some(101));
    renderer.update_animations(&snapshot, &config, Some(&sel_a), &open_outputs);
    let _ = renderer.render(&surface, &snapshot, &config, None, Some(&sel_a));

    // Enable smooth scroll/emphasis animations so every frame animates scrolling & focus.
    config.animation.enabled = true;
    config.animation.scroll_ms = 240.0;
    config.animation.emphasis_ms = 120.0;
    let sel_b = selection_for(&snapshot, "DP-1", 4, Some(403));

    // Warmup run.
    for i in 0..5 {
        let sel = if i % 2 == 0 { &sel_b } else { &sel_a };
        renderer.update_animations(&snapshot, &config, Some(sel), &open_outputs);
        let frame = renderer.render(&surface, &snapshot, &config, None, Some(sel));
        black_box(frame.map(|f| f.pixels.len()));
    }

    let mut samples = Vec::with_capacity(runs);
    for run in 0..runs {
        let sel = if run % 2 == 0 { &sel_b } else { &sel_a };
        // Advance clock once so scroll tracks have a nonzero delta.
        std::thread::sleep(Duration::from_millis(8));
        let start = Instant::now();
        for _ in 0..frames_per_run {
            renderer.update_animations(&snapshot, &config, Some(sel), &open_outputs);
            let frame = renderer.render(&surface, &snapshot, &config, None, Some(sel));
            black_box(frame.map(|f| f.pixels.len()));
        }
        let per_frame_ms = start.elapsed().as_secs_f64() * 1000.0 / frames_per_run as f64;
        samples.push(per_frame_ms);
    }
    samples
}

fn bench_popup_open_anim(
    fixture_xdg: &str,
    scale: i32,
    runs: usize,
    frames_per_run: usize,
) -> Vec<f64> {
    // SAFETY: perf_bench is single-threaded.
    unsafe {
        std::env::set_var("XDG_DATA_HOME", fixture_xdg);
    }
    let mut renderer = Renderer::new();
    let mut config = bench_config();
    let snapshot = bench_snapshot();
    let open_outputs: HashSet<String> = snapshot.outputs.keys().cloned().collect();
    let empty_outputs: HashSet<String> = HashSet::new();
    let surface = popup_surface(1, "DP-1", 2560, 1440, scale);
    let sel = selection_for(&snapshot, "DP-1", 1, Some(101));

    // Warm icon/text caches once.
    config.animation.enabled = false;
    renderer.update_animations(&snapshot, &config, Some(&sel), &open_outputs);
    let _ = renderer.render(&surface, &snapshot, &config, None, Some(&sel));

    // Use a long panel_ms so progress stays strictly inside (0.05, 0.95) across the run.
    config.animation.enabled = true;
    config.animation.panel_ms = 5000.0;

    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        // Reset panel closed immediately.
        config.animation.enabled = false;
        renderer.update_animations(&snapshot, &config, Some(&sel), &empty_outputs);
        let _ = renderer.render(&surface, &snapshot, &config, None, Some(&sel));

        // Begin opening animation and advance slightly past 0.004.
        config.animation.enabled = true;
        renderer.update_animations(&snapshot, &config, Some(&sel), &open_outputs);
        std::thread::sleep(Duration::from_millis(30));

        let start = Instant::now();
        for _ in 0..frames_per_run {
            renderer.update_animations(&snapshot, &config, Some(&sel), &open_outputs);
            let frame = renderer.render(&surface, &snapshot, &config, None, Some(&sel));
            black_box(frame.map(|f| f.pixels.len()));
        }
        let per_frame_ms = start.elapsed().as_secs_f64() * 1000.0 / frames_per_run as f64;
        samples.push(per_frame_ms);
    }
    samples
}

fn bench_bar_render(fixture_xdg: &str, scale: i32, runs: usize, frames_per_run: usize) -> Vec<f64> {
    // SAFETY: perf_bench is single-threaded.
    unsafe {
        std::env::set_var("XDG_DATA_HOME", fixture_xdg);
    }
    let mut renderer = Renderer::new();
    let mut config = bench_config();
    config.bars_enabled = true;
    config.bars = vec![niri_xmb::config::BarConfig {
        output: "DP-1".into(),
        show_workspace_labels: true,
        ..Default::default()
    }];
    let mut snapshot = bench_snapshot();
    let mut surface = SurfaceInfo {
        id: 2,
        kind: SurfaceKind::Bar(0),
        output: "DP-1".into(),
        global_x: 0.0,
        global_y: 0.0,
        width: 2560,
        height: 38,
        configured: true,
        frame_ready: true,
        needs_full_redraw: true,
        scale_factor: scale,
    };

    // Warm caches.
    let _ = renderer.render(&surface, &snapshot, &config, None, None);

    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        for _ in 0..frames_per_run {
            snapshot.generation += 1;
            surface.needs_full_redraw = false;
            let frame = renderer.render(&surface, &snapshot, &config, None, None);
            black_box(frame.map(|f| f.pixels.len()));
        }
        let per_frame_ms = start.elapsed().as_secs_f64() * 1000.0 / frames_per_run as f64;
        samples.push(per_frame_ms);
    }
    samples
}

fn bench_blit_icon(src_size: u32, dst_size: u32, runs: usize, iters: usize) -> Vec<f64> {
    let rgba = make_rgba_pattern(src_size, src_size, 7);
    let mut pixmap = Pixmap::new(dst_size + 32, dst_size + 32).unwrap();
    let bitmap = IconBitmap {
        rgba: &rgba,
        width: src_size,
        height: src_size,
    };

    // Warmup.
    blit_icon_alpha(&mut pixmap, 10, 10, dst_size, bitmap, 0.75);

    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        for _ in 0..iters {
            for _ in 0..10 {
                blit_icon_alpha(&mut pixmap, 10, 10, dst_size, bitmap, 0.75);
            }
        }
        black_box(pixmap.data()[0]);
        samples.push(start.elapsed().as_secs_f64() * 1000.0 / iters as f64);
    }
    samples
}

fn bench_text_draw_warm(runs: usize, iters: usize) -> Vec<f64> {
    let mut text = TextRenderer::new();
    let mut pixmap = Pixmap::new(600, 120).unwrap();
    let color = tiny_skia::Color::from_rgba8(225, 226, 229, 255);
    let titles = [
        "Firefox Browser",
        "Visual Studio Code",
        "Kitty Terminal",
        "Nautilus Files",
        "Obsidian Notes",
    ];
    for title in &titles {
        let _ = text.measure(title, 24.0);
        let _ = text.draw(&mut pixmap, title, 8.0, 20.0, 24.0, color);
    }

    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        for _ in 0..iters {
            for i in 0..20 {
                let title = titles[i % titles.len()];
                let w = text.measure(title, 24.0);
                let adv = text.draw(&mut pixmap, title, 8.0, 20.0, 24.0, color);
                black_box(w + adv);
            }
        }
        samples.push(start.elapsed().as_secs_f64() * 1000.0 / iters as f64);
    }
    samples
}

fn bench_pad_discover(runs: usize) -> Vec<f64> {
    // Warmup.
    black_box(pad_probe::discover_automatic().candidates.len());

    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        let snap = pad_probe::discover_automatic();
        black_box(snap.candidates.len() + snap.rejected);
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    samples
}

fn bench_snapshot_and_json(runs: usize, iters: usize) -> Vec<f64> {
    let mut state = NiriState::default();
    let mut outputs = HashMap::new();
    for (idx, name) in ["DP-1", "HDMI-A-1"].iter().enumerate() {
        outputs.insert(
            (*name).to_string(),
            niri_ipc::Output {
                name: (*name).to_string(),
                make: "Bench".into(),
                model: "Display".into(),
                serial: None,
                physical_size: None,
                modes: Vec::new(),
                current_mode: None,
                is_custom_mode: false,
                vrr_supported: false,
                vrr_enabled: false,
                logical: Some(niri_ipc::LogicalOutput {
                    x: (idx as i32) * 2560,
                    y: 0,
                    width: 2560,
                    height: 1440,
                    scale: 2.0,
                    transform: niri_ipc::Transform::Normal,
                }),
            },
        );
    }
    state.replace_outputs(outputs);

    let mut workspaces = Vec::new();
    let mut windows = Vec::new();
    let mut win_id = 100u64;
    for (out_idx, out_name) in ["DP-1", "HDMI-A-1"].iter().enumerate() {
        for ws_idx in 1..=5u8 {
            let ws_id = (out_idx as u64) * 10 + u64::from(ws_idx);
            let first_win = win_id;
            workspaces.push(niri_ipc::Workspace {
                id: ws_id,
                idx: ws_idx,
                name: None,
                output: Some((*out_name).to_string()),
                is_urgent: false,
                is_active: ws_idx == 1,
                is_focused: out_idx == 0 && ws_idx == 1,
                active_window_id: Some(first_win),
            });
            for col in 1..=5usize {
                windows.push(niri_ipc::Window {
                    id: win_id,
                    title: Some(format!("Bench Window {win_id} — document.rs")),
                    app_id: Some(format!("org.bench.app{:02}", (win_id as usize) % APP_COUNT)),
                    pid: Some(1000 + win_id as i32),
                    workspace_id: Some(ws_id),
                    is_focused: win_id == 100,
                    is_floating: false,
                    is_urgent: false,
                    layout: niri_ipc::WindowLayout {
                        pos_in_scrolling_layout: Some((col, 1)),
                        tile_size: (1280.0, 1440.0),
                        window_size: (1260, 1420),
                        tile_pos_in_workspace_view: Some(((col as f64) * 1280.0, 0.0)),
                        window_offset_in_tile: (10.0, 10.0),
                    },
                    focus_timestamp: None,
                });
                win_id += 1;
            }
        }
    }
    state.replace_workspaces(workspaces);
    state.replace_windows(windows);

    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        for _ in 0..iters {
            let snap = state.snapshot();
            let json = serde_json::to_string(&SnapshotJson::from_snapshot(&snap, None)).unwrap();
            black_box(json.len());
        }
        samples.push(start.elapsed().as_secs_f64() * 1000.0 / iters as f64);
    }
    samples
}

fn bench_config() -> Config {
    let mut config = Config::default();
    config.popup.outputs = PopupOutputs::Combined;
    config.popup.show_titles = true;
    config.popup.show_labels = true;
    config.style.background_mode = BackgroundMode::Radial;
    config
}

fn bench_snapshot() -> Snapshot {
    let mut outputs = BTreeMap::new();
    for (out_idx, (name, w, h)) in [("DP-1", 2560, 1440), ("HDMI-A-1", 1920, 1080)]
        .iter()
        .enumerate()
    {
        let mut workspaces = Vec::new();
        for ws_idx in 1..=5u8 {
            let ws_id = (out_idx as u64) * 10 + u64::from(ws_idx);
            let mut columns: BTreeMap<usize, BTreeMap<usize, WindowModel>> = BTreeMap::new();
            let base_id = ws_id * 100;
            for col in 0..4usize {
                let stack_len = if col == 1 { 3 } else { 1 };
                let mut rows = BTreeMap::new();
                for row in 0..stack_len {
                    let id = base_id + (col as u64) * 10 + row as u64 + 1;
                    let app_num = ((ws_id as usize) * 5 + col + row) % APP_COUNT;
                    rows.insert(
                        row,
                        WindowModel {
                            id,
                            workspace_id: ws_id,
                            app_id: format!("org.bench.app{app_num:02}"),
                            title: format!(
                                "Bench App {app_num:02} — workspace {ws_idx} tile {col}:{row}"
                            ),
                            focused: out_idx == 0 && ws_idx == 1 && col == 0 && row == 0,
                            urgent: ws_idx == 2 && col == 2 && row == 0,
                            floating: false,
                            column: Some(col),
                            tile_width: 960.0,
                            tile_height: 720.0,
                            x: None,
                            y: None,
                        },
                    );
                }
                columns.insert(col, rows);
            }
            let floating = vec![WindowModel {
                id: base_id + 90,
                workspace_id: ws_id,
                app_id: format!("org.bench.app{:02}", (ws_id as usize) % APP_COUNT),
                title: format!("Floating {ws_id}"),
                focused: false,
                urgent: false,
                floating: true,
                column: None,
                tile_width: 480.0,
                tile_height: 360.0,
                x: Some(100.0),
                y: Some(100.0),
            }];
            workspaces.push(WorkspaceModel {
                id: ws_id,
                index: ws_idx,
                name: None,
                active: ws_idx == 1,
                focused: out_idx == 0 && ws_idx == 1,
                urgent: ws_idx == 2,
                active_window: Some(base_id + 1),
                columns,
                floating,
            });
        }
        outputs.insert(
            (*name).to_string(),
            OutputModel {
                name: (*name).to_string(),
                x: (out_idx as i32) * 2560,
                y: 0,
                width: *w,
                height: *h,
                workspaces,
            },
        );
    }
    Snapshot {
        outputs,
        focused_window: Some(101),
        overview_open: false,
        generation: 1,
        content_revision: 1,
    }
}

fn popup_surface(id: usize, output: &str, width: u32, height: u32, scale: i32) -> SurfaceInfo {
    SurfaceInfo {
        id,
        kind: SurfaceKind::Popup,
        output: output.into(),
        global_x: 0.0,
        global_y: 0.0,
        width,
        height,
        configured: true,
        frame_ready: true,
        needs_full_redraw: false,
        scale_factor: scale,
    }
}

fn selection_for(
    snapshot: &Snapshot,
    output: &str,
    workspace_id: u64,
    window_id: Option<u64>,
) -> SelectionVisual {
    let _ = snapshot;
    SelectionVisual {
        output: output.to_string(),
        workspace_id,
        window_id,
        anchors: HashMap::new(),
    }
}

fn create_fixture_xdg_tree() -> PathBuf {
    let root = std::env::temp_dir().join(format!("niri-xmb-perf-xdg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let apps_dir = root.join("applications");
    std::fs::create_dir_all(&apps_dir).unwrap();

    // Realistic mix of PNG sizes found in hicolor on Linux desktops.
    let size_tiers = [
        (128u32, "128x128"),
        (256u32, "256x256"),
        (512u32, "512x512"),
    ];
    for (_, dir_name) in &size_tiers {
        std::fs::create_dir_all(root.join("icons/hicolor").join(dir_name).join("apps")).unwrap();
    }

    for idx in 0..APP_COUNT {
        let (px, dir_name) = size_tiers[idx % size_tiers.len()];
        let app_id = format!("org.bench.app{idx:02}");
        let icon_name = format!("bench-icon-{idx:02}");
        let desktop_path = apps_dir.join(format!("{app_id}.desktop"));
        std::fs::write(
            &desktop_path,
            format!(
                "[Desktop Entry]\nName=Bench App {idx:02}\nExec=bench-app-{idx:02}\nIcon={icon_name}\nStartupWMClass={app_id}\n"
            ),
        )
        .unwrap();

        let icon_path = root
            .join("icons/hicolor")
            .join(dir_name)
            .join("apps")
            .join(format!("{icon_name}.png"));
        let rgba = make_rgba_pattern(px, px, idx as u8);
        write_png_rgba(&icon_path, px, px, &rgba);
    }

    root
}

fn make_rgba_pattern(w: u32, h: u32, seed: u8) -> Vec<u8> {
    let mut out = vec![0u8; (w * h * 4) as usize];
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let r2 = (w.min(h) as f32 * 0.45).powi(2);
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist2 = dx * dx + dy * dy;
            if dist2 <= r2 {
                let idx = ((y * w + x) * 4) as usize;
                out[idx] = ((x * 255 / w.max(1)) as u8).wrapping_add(seed.wrapping_mul(37));
                out[idx + 1] = ((y * 255 / h.max(1)) as u8).wrapping_add(seed.wrapping_mul(19));
                out[idx + 2] = 180u8.wrapping_add(seed.wrapping_mul(13));
                out[idx + 3] = if dist2 > r2 * 0.85 { 160 } else { 255 };
            }
        }
    }
    out
}

fn write_png_rgba(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    let file = std::fs::File::create(path).unwrap();
    let writer = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder.write_header().unwrap();
    png_writer.write_image_data(rgba).unwrap();
}

fn discover_system_app_ids(limit: usize) -> Vec<String> {
    let mut ids = Vec::new();
    let Ok(entries) = std::fs::read_dir("/usr/share/applications") else {
        return ids;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) == Some("desktop") {
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
            } else {
                None
            }
        })
        .collect();
    names.sort();
    for name in names.into_iter().take(limit) {
        ids.push(name);
    }
    ids
}

fn read_vm_rss_mib() -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:")
            && let Some(kb) = rest.split_whitespace().next()
            && let Ok(kb) = kb.parse::<f64>()
        {
            return kb / 1024.0;
        }
    }
    0.0
}

fn stats(samples: &[f64]) -> (f64, f64, f64, f64, f64) {
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len() as f64;
    let median = if sorted.len().is_multiple_of(2) {
        (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) * 0.5
    } else {
        sorted[sorted.len() / 2]
    };
    let mean = sorted.iter().sum::<f64>() / n;
    let var = sorted.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
    let cv = if mean > 0.0 {
        (var.sqrt() / mean) * 100.0
    } else {
        0.0
    };
    (median, mean, sorted[0], sorted[sorted.len() - 1], cv)
}

fn print_time_row(name: &str, samples: &[f64]) {
    let (median, mean, min, max, cv) = stats(samples);
    println!(
        "{:<34} {:>8.3}ms {:>8.3}ms {:>8.3}ms {:>8.3}ms {:>6.1}% {:>5}",
        name,
        median,
        mean,
        min,
        max,
        cv,
        samples.len()
    );
}

fn print_mib_row(name: &str, samples: &[f64]) {
    let (median, mean, min, max, cv) = stats(samples);
    println!(
        "{:<34} {:>7.2}MiB {:>7.2}MiB {:>7.2}MiB {:>7.2}MiB {:>6.1}% {:>5}",
        name,
        median,
        mean,
        min,
        max,
        cv,
        samples.len()
    );
}
