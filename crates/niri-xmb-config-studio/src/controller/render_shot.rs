//! Headless render of the studio window for UI review. Ignored by default;
//! run it explicitly, for example:
//!
//! ```sh
//! SHOT_TAB=pedals SHOT_SEL=RT SHOT_OUT=target/pedals.png \
//!   cargo test -p niri-xmb-config-studio render_studio_png -- --ignored
//! ```
//!
//! Optional variables: `SHOT_CONFIG` (default: the example config),
//! `SHOT_W`/`SHOT_H` (logical window size, default 1440x920; the studio's
//! fit zoom turns it into the authored point width), `SHOT_PPP` (scale),
//! `SHOT_ZOOM` (manual zoom multiplier on top of the fit),
//! `SHOT_TAB` (bindings | analog | pedals | diagnostics | device),
//! `SHOT_SEL` (control id such as `L STICK` or `RT`), `SHOT_TEMPLATE`
//! (xbox | ds4 | switch), `SHOT_SECTION` (panel | popup | bars | controller |
//! flydigi | keyboard), `SHOT_POPUP_TAB` (panel | placements | theme | behavior |
//! inputs; default: panel), `SHOT_GAMEPAD_DISABLED` (1: keep gamepad disabled on
//! Controller so the first-run Enable card is captured), `SHOT_BAR_SEED` (1:
//! seed one configured bar on `DP-1`), `SHOT_PLACEMENT_SEED` (1: seed one
//! configured placement on `DP-1`), `SHOT_THEME` (theme path passed to
//! `change_theme`), `SHOT_SCROLL_BOTTOM` (1: scroll content area to bottom),
//! `SHOT_POPUP_KEYS` (type the Up key list), `SHOT_POPUP_INVALID_KEY` (type the Down key list),
//! `SHOT_FLYDIGI_STATE` (idle | busy | disconnected | dirty | confirm |
//! lost | save-lost | read-cut | save-cut |
//! recovered | refreshed),
//! `SHOT_FLYDIGI_SLOT` (0..3), `SHOT_FLYDIGI_SECTION` (all | none | profile |
//! mapping | sticks | triggers | motion | vibration | macros | lighting |
//! backups; `all` expands every card and `none` collapses every card),
//! `SHOT_FLYDIGI_SCROLL` (card name such as `lighting`: align that card's top
//! with the page viewport top), `SHOT_SYNC` (0 | 1), `SHOT_HOT` (any value: Hot save mode), `SHOT_CHANGES` (any value: edit a few
//! keys and open the Changes popover), and
//! `SHOT_SITUATION` (desktop | modset index),
//! `SHOT_INPUT_STATE` (down | off | noreader: force one D9 banner state),
//! `SHOT_LINES` (draw
//! the link lines),
//! `SHOT_FOCUS` (walk the ring there by pad verbs: a layer-chip index,
//! `nav:N` for the rail, `tabs:N` for a page tab, `call:N` for the Nth
//! button callout in draw order, `dock:N` for the Nth dock item with
//! `SHOT_DOCK` open, or `content:N` for the Nth native stop),
//! `SHOT_FIELD` (focus a registered field by its label),
//! `SHOT_DIRTY_CALLOUT` (button code to edit away from its default, so the
//! header refresh icon is enabled),
//! `SHOT_HOVER_CALLOUT` (button code whose callout the pointer hovers),
//! `SHOT_TRASH` (button code to right-click, showing the floating trash),
//! `SHOT_CURVE_POINT` (seed a valid Pointer point before focusing),
//! `SHOT_VERBS` (pad verbs from pointer mode, comma separated, such as
//! `down,confirm,confirm,confirm`),
//! `SHOT_MENU` (any value: open the main menu),
//! `SHOT_OSK` (any value: open the on-screen keyboard on the config path),
//! `SHOT_COLOUR` (any value: open the colour editor on `style.background`),
//! `SHOT_TAKEOVER` (pad name to inject as the active fallback, or `error`
//! for the failed-open banner; combine with `SHOT_INPUT_STATE=down`),
//! `SHOT_DOCK` (button code to open in the dock, or `STICK_L` / `STICK_R` to open that stick's menu), `SHOT_COMBO` (open | toggle),
//! `SHOT_DOCK_DESKTOP` (scroll an open dock to Desktop / Niri),
//! `SHOT_PANEL` (layers | press | display: open one Buttons panel),
//! `SHOT_XHB_SETTINGS` (open Layer settings), `SHOT_XHB_MS` (window text),
//! `SHOT_XHB_ACTIVATION` (hold | toggle | mixed),
//! `SHOT_NIRI_XMB` (daemon binary that loads the config; default: the
//! installed one, which may predate the validator under test).
//! Set `SHOT_HOVER=workspace` to seed a deterministic snapshot and render a
//! hovered workspace in the popup preview.
//! It never starts a window, so a running studio is left alone.

use super::ControllerTab;
use super::pods::copy_pointer_response_to_scroll;
use crate::bindings::Situation;
use crate::model::default_niri_xmb;
use crate::takeover::PadCandidate;
use crate::{PopupTab, Section, StudioApp};
use eframe::egui;
use egui_kittest::Harness;
use std::path::PathBuf;
use std::thread;
use std::time::Instant;

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

/// Prevent headless render shots from overwriting tracked example configs.
fn assert_shot_env_safe(shot_hot: bool, shot_changes: bool, config: &std::path::Path) {
    assert!(
        !(shot_hot && shot_changes),
        "SHOT_HOT must not be combined with SHOT_CHANGES: hot save writes edits back to disk"
    );
    if shot_hot {
        let tracked_config_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let canonical_dir =
            std::fs::canonicalize(&tracked_config_dir).unwrap_or(tracked_config_dir);
        let canonical_cfg = std::fs::canonicalize(config).unwrap_or_else(|_| config.to_path_buf());
        assert!(
            !canonical_cfg.starts_with(&canonical_dir),
            "SHOT_HOT must not target a tracked file under {}: got {}",
            canonical_dir.display(),
            canonical_cfg.display()
        );
    }
}

#[test]
fn shot_env_guard_rejects_hot_with_changes_or_tracked_config() {
    let example = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../config/niri-xmb.toml.example"
    ));
    let scratch = PathBuf::from("/tmp/niri-xmb-shot-safe.toml");
    // Safe combinations pass.
    assert_shot_env_safe(false, true, &example);
    assert_shot_env_safe(true, false, &scratch);
    // Unsafe combinations panic loudly.
    assert!(std::panic::catch_unwind(|| assert_shot_env_safe(true, true, &scratch)).is_err());
    assert!(std::panic::catch_unwind(|| assert_shot_env_safe(true, false, &example)).is_err());
}

/// Align one FlyDigi card's top with the page viewport top. Collapsing the
/// other cards still leaves their headers above a long card such as Lighting,
/// so a proof shot of that card has to scroll to it.
fn scroll_to_flydigi_card(harness: &mut Harness<StudioApp>, section: &str) {
    use crate::focus::NodeKind;
    let key = format!("ui.section.flydigi.{section}");
    let top = harness
        .state()
        .focus
        .nodes()
        .iter()
        .find_map(|node| match &node.kind {
            NodeKind::Group { key: node_key, .. } if node_key == &key => Some(node.rect.top()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("FlyDigi card {section:?} is not drawn"));
    let id = harness
        .state()
        .content_scroll_id
        .expect("content scroll area");
    let viewport_top = harness
        .ctx
        .data(|data| data.get_temp::<egui::Rect>(id.with("viewport")))
        .expect("viewport rect recorded")
        .top();
    let mut state = egui::scroll_area::State::load(&harness.ctx, id).unwrap_or_default();
    state.offset.y =
        (state.offset.y + top - viewport_top - 8.0).clamp(0.0, harness.state().content_scroll_max);
    state.store(&harness.ctx, id);
    harness.step();
    harness.step();
}

/// Force a Layout for a shot as if the loaded file contained it: the model,
/// the saved baseline, and the drawing agree, with no pending edit.
fn force_hints_for_shot(app: &mut StudioApp, hints: &str) {
    app.set_hints(hints);
    app.loaded = app.model.clone();
    app.history_cursor = app.model.clone();
    app.synced_model = app.model.clone();
    app.history_undo.clear();
    app.history_redo.clear();
    app.model_revision = app.model_revision.wrapping_add(1);
    app.cached_patch_revision = u64::MAX;
    let live = app.live.lock().map(|live| live.clone()).unwrap_or_default();
    app.sync_template_from_hints(&live);
}

#[test]
#[ignore = "reports stage timings for the popup theme edit path"]
fn timing_popup_theme_edits() {
    let example = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../config/niri-xmb.toml.example"
    );
    let config = PathBuf::from(env_or("SHOT_CONFIG", example));
    let niri_xmb = PathBuf::from(env_or("SHOT_NIRI_XMB", &default_niri_xmb()));
    let mut harness = Harness::builder()
        .with_size([1440.0, 920.0])
        .wgpu()
        .build_eframe(|cc| StudioApp::new(cc, config, niri_xmb));
    harness.step();
    {
        let app = harness.state_mut();
        app.section = Section::Popup;
        app.popup_tab = PopupTab::Theme;
        app.live.lock().unwrap().snapshot = serde_json::json!({
            "generation": 1,
            "focused_window": 7,
            "outputs": [{"name":"DP-1","width":1920,"height":1080,
                "workspaces":[{"id":1,"index":1,"active":true,"focused":true,
                "active_window":7,"windows":[{"id":7,"workspace_id":1,"app_id":"kitty","title":"Terminal","focused":true,"column":0,"row":0}]}]}]
        });
    }
    for _ in 0..3 {
        harness.step();
    }
    let mut totals = [0u128; 5];
    let iterations = 20;
    let mut preview = niri_xmb::preview::PopupPreview::new();
    for index in 0..iterations {
        harness.state_mut().model["style"]["background"] =
            serde_json::json!(format!("#FF{:02X}1122", index));
        let app = harness.state_mut();
        let start = Instant::now();
        app.sync_history();
        totals[2] += start.elapsed().as_nanos();
        let start = Instant::now();
        app.refresh_validation();
        totals[0] += start.elapsed().as_nanos();
        let start = Instant::now();
        let _ = app.patch();
        totals[1] += start.elapsed().as_nanos();
        let config =
            niri_xmb::config::Config::from_json_value(&app.model, std::path::Path::new("."))
                .unwrap();
        let snapshot =
            niri_xmb::preview::snapshot_from_json(&app.live.lock().unwrap().snapshot).unwrap();
        let start = Instant::now();
        let _ = preview.render(&config, &snapshot, None);
        totals[3] += start.elapsed().as_nanos();
        let start = Instant::now();
        harness.step();
        totals[4] += start.elapsed().as_nanos();
    }
    println!(
        "TIMING N={iterations} validation={:.3} patch={:.3} history={:.3} preview={:.3} paint={:.3} ms/frame",
        totals[0] as f64 / iterations as f64 / 1e6,
        totals[1] as f64 / iterations as f64 / 1e6,
        totals[2] as f64 / iterations as f64 / 1e6,
        totals[3] as f64 / iterations as f64 / 1e6,
        totals[4] as f64 / iterations as f64 / 1e6
    );
}

#[test]
#[ignore = "renders all four controller tabs and checks the fixed tab strip"]
fn render_controller_tabs_png() {
    use super::{ControllerTab, tab_strip_rects};
    let example = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../config/niri-xmb.toml.example"
    );
    let out_dir = PathBuf::from(env_or("SHOT_OUT_DIR", "target/shots/tabs"));
    std::fs::create_dir_all(&out_dir).expect("create shot dir");
    let config = PathBuf::from(env_or("SHOT_CONFIG", example));
    let niri_xmb = PathBuf::from(env_or("SHOT_NIRI_XMB", &default_niri_xmb()));
    let mut harness = Harness::builder()
        .with_size([1440.0, 920.0])
        .wgpu()
        .build_eframe(|cc| StudioApp::new(cc, config, niri_xmb));
    harness.step();
    {
        let app = harness.state_mut();
        app.model["gamepad"]["enabled"] = serde_json::json!(true);
        app.section = Section::Controller;
        force_hints_for_shot(app, "playstation");
        app.selected = "";
        app.buttons.close_dock();
    }
    let mut baseline = None;
    for (tab, name) in
        ControllerTab::ALL
            .into_iter()
            .zip(["buttons", "analog", "diagnostics", "device"])
    {
        harness.state_mut().controller_tab = tab;
        for _ in 0..3 {
            harness.step();
        }
        let rects = tab_strip_rects(&harness.ctx).expect("the tab strip is recorded every frame");
        if let Some(base) = baseline {
            assert_eq!(
                rects,
                base,
                "the fixed tab strip moved on the {} tab",
                tab.label()
            );
        } else {
            baseline = Some(rects);
        }
        let image = harness.render().expect("render");
        image
            .save(out_dir.join(format!("tab-{name}.png")))
            .expect("save png");
    }
}

#[test]
#[ignore = "renders a PNG for manual review"]
fn render_studio_png() {
    let example = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../config/niri-xmb.toml.example"
    );
    let out = env_or("SHOT_OUT", "target/niri-xmb-studio.png");
    let config = PathBuf::from(env_or("SHOT_CONFIG", example));
    assert_shot_env_safe(
        std::env::var_os("SHOT_HOT").is_some(),
        std::env::var_os("SHOT_CHANGES").is_some(),
        &config,
    );
    let niri_xmb = PathBuf::from(env_or("SHOT_NIRI_XMB", &default_niri_xmb()));
    let size = [
        env_or("SHOT_W", "1440").parse().expect("SHOT_W"),
        env_or("SHOT_H", "920").parse().expect("SHOT_H"),
    ];
    let mut harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(env_or("SHOT_PPP", "1").parse().expect("SHOT_PPP"))
        .wgpu()
        .build_eframe(|cc| StudioApp::new(cc, config, niri_xmb));
    // Step once so the app settles its fit zoom, then apply the manual
    // multiplier; the next frame applies fit zoom times that value.
    harness.step();
    if let Ok(zoom) = std::env::var("SHOT_ZOOM") {
        harness.state_mut().user_zoom = zoom.parse().expect("SHOT_ZOOM");
        harness.step();
    }
    let app = harness.state_mut();
    app.section = match env_or("SHOT_SECTION", "panel").as_str() {
        "panel" | "popup" => Section::Popup,
        "bars" => Section::Bars,
        "keyboard" => Section::Keyboard,
        "controller" => Section::Controller,
        "flydigi" => Section::FlyDigi,
        "tartarus" => Section::Tartarus,
        _ => Section::Popup,
    };
    if app.section == Section::Controller {
        let disabled = matches!(
            std::env::var("SHOT_GAMEPAD_DISABLED").ok().as_deref(),
            Some("1" | "true")
        );
        app.model["gamepad"]["enabled"] = serde_json::json!(!disabled);
    }
    if matches!(
        std::env::var("SHOT_BAR_SEED").ok().as_deref(),
        Some("1" | "true")
    ) {
        app.model["bars"] = serde_json::json!([crate::validation::default_bar("DP-1".into())]);
    }
    if matches!(
        std::env::var("SHOT_PLACEMENT_SEED").ok().as_deref(),
        Some("1" | "true")
    ) {
        app.model["popup"]["placements"] =
            serde_json::json!([crate::validation::default_placement("DP-1".into())]);
    }
    if app.section == Section::FlyDigi {
        let state =
            crate::flydigi::fixture::FixtureState::parse(&env_or("SHOT_FLYDIGI_STATE", "idle"));
        let slot = env_or("SHOT_FLYDIGI_SLOT", "0")
            .parse()
            .expect("SHOT_FLYDIGI_SLOT");
        let focus = std::env::var("SHOT_FLYDIGI_SECTION")
            .ok()
            .filter(|value| !value.is_empty());
        app.flydigi = crate::flydigi::Page::fixture(crate::flydigi::fixture::FixtureOptions {
            state,
            slot,
            focus,
        });
    }
    if app.section == Section::Keyboard {
        if let Ok(query) = std::env::var("SHOT_SHORTCUT_QUERY") {
            app.keymap_search = query;
        }
        if let Ok(owner) = std::env::var("SHOT_SHORTCUT_OWNER") {
            app.shortcut_owner = Some(owner);
        }
        app.shortcut_context = match env_or("SHOT_SHORTCUT_CONTEXT", "").as_str() {
            "global" => Some(crate::shortcuts::ScopeCategory::Global),
            "mode" => Some(crate::shortcuts::ScopeCategory::Mode),
            "unknown" => Some(crate::shortcuts::ScopeCategory::Unknown),
            _ => None,
        };
        app.shortcut_conflicts_only = std::env::var_os("SHOT_SHORTCUT_CONFLICTS").is_some();
        if let Ok(key) = std::env::var("SHOT_SHORTCUT_KEY") {
            app.keymap_selected = Some(key);
        }
        if let Ok(home) = std::env::var("SHOT_SHORTCUTS_HOME") {
            app.shortcuts = crate::shortcuts::Inventory::build(
                app.keymap.clone(),
                crate::shortcuts::Paths::from_home(home),
            );
            app.shortcuts_loaded = true;
        }
    }
    if app.section == Section::Popup {
        app.popup_tab = match env_or("SHOT_POPUP_TAB", "panel").as_str() {
            "theme" => PopupTab::Theme,
            "panel" | "placements" => PopupTab::PanelPlacements,
            "behavior" => PopupTab::BehaviorPeekAnimation,
            "inputs" => PopupTab::Inputs,
            _ => PopupTab::PanelPlacements,
        };
    }
    app.controller_tab = match env_or("SHOT_TAB", "bindings").as_str() {
        "analog" | "pedals" | "accel" => ControllerTab::Analog,
        "diagnostics" => ControllerTab::Diagnostics,
        "device" => ControllerTab::Device,
        _ => ControllerTab::Bindings,
    };
    if app.controller_tab == ControllerTab::Bindings {
        app.buttons.lines_loaded = true;
        app.buttons.show_lines = std::env::var_os("SHOT_LINES").is_some();
        let situation = env_or("SHOT_SITUATION", "desktop");
        app.buttons.situation = match situation.as_str() {
            "desktop" | "" => Situation::Desktop,
            name => name
                .parse::<usize>()
                .ok()
                .map_or(Situation::Desktop, Situation::Set),
        };
        if std::env::var_os("SHOT_DEFAULTS").is_some() {
            app.buttons.panel = Some(crate::bindings::ButtonsPanel::Display);
        }
        if let Ok(panel) = std::env::var("SHOT_PANEL") {
            app.buttons.panel = match panel.as_str() {
                "layers" | "layer-settings" => Some(crate::bindings::ButtonsPanel::LayerSettings),
                "press" | "press-together" => Some(crate::bindings::ButtonsPanel::PressTogether),
                "display" => Some(crate::bindings::ButtonsPanel::Display),
                "none" | "" => None,
                other => panic!("unknown SHOT_PANEL={other}"),
            };
        }
        if let Some(left) = std::env::var("SHOT_DOCK")
            .ok()
            .and_then(|code| crate::bindings::sources::stick_of(&code))
        {
            app.buttons.stick_menu = Some(left);
        } else if let Ok(code) = std::env::var("SHOT_DOCK") {
            app.buttons
                .open_dock_code(&code, app.buttons.situation.clone());
            if let Some(hotspot) = app
                .template
                .hotspots()
                .iter()
                .find(|hotspot| hotspot.code == Some(code.as_str()))
            {
                app.selected = hotspot.control;
            }
        }
        if let Ok(kind) = std::env::var("SHOT_COMBO") {
            app.buttons.open_dock_combo(&kind);
        }
    }
    if app.section == Section::Tartarus
        && let Ok(dev) = std::env::var("SHOT_TARTARUS_TAB")
    {
        use crate::peripherals::{MonitorSnapshot, TartarusTab};
        use niri_xmb::peripherals::model::{PedalConfig, factory_defaults_map, parse_binding};
        use niri_xmb::peripherals::worker::RemapStatus;
        use std::collections::BTreeMap;

        let scan = factory_defaults_map();
        let mut demo_overrides = BTreeMap::new();
        demo_overrides.insert("01".into(), parse_binding("Ctrl+C").unwrap().canonical);
        demo_overrides.insert("08".into(), parse_binding("UP").unwrap().canonical);
        demo_overrides.insert("11".into(), parse_binding("NONE").unwrap().canonical);
        demo_overrides.insert("15".into(), parse_binding("BTN_SIDE").unwrap().canonical);
        demo_overrides.insert("20".into(), parse_binding("ENTER").unwrap().canonical);
        demo_overrides.insert(
            "Wheel \u{2191}".into(),
            parse_binding("VOLUMEUP").unwrap().canonical,
        );
        demo_overrides.insert(
            "Wheel click".into(),
            parse_binding("MUTE").unwrap().canonical,
        );
        demo_overrides.insert(
            "Thumb".into(),
            parse_binding("Ctrl+Shift+T").unwrap().canonical,
        );

        let mut pedal_cfg = PedalConfig::default();
        pedal_cfg
            .switches
            .insert("pedal_1".into(), "MIC PTT".into());
        pedal_cfg
            .switches
            .insert("pedal_2".into(), "MIC MUTE".into());
        pedal_cfg
            .switches
            .insert("pedal_3".into(), parse_binding("F13").unwrap().canonical);

        match dev.as_str() {
            "tartarus" => {
                let mut live_overrides = BTreeMap::new();
                live_overrides.insert("20".into(), "ENTER".into());
                app.peripherals.tab = TartarusTab::TartarusPro;
                app.peripherals.seed_fixture(
                    scan,
                    live_overrides,
                    pedal_cfg,
                    MonitorSnapshot {
                        tartarus_connected: true,
                        tartarus_remap: RemapStatus {
                            active: true,
                            pid: Some(4242),
                            owner: Some("niri-xmb".into()),
                            overrides: 1,
                            ..RemapStatus::default()
                        },
                        ..MonitorSnapshot::default()
                    },
                    true,
                );
                app.peripherals.select_control("20");
            }
            "tartarus-edited" => {
                app.peripherals.tab = TartarusTab::TartarusPro;
                app.peripherals.seed_fixture(
                    scan,
                    demo_overrides,
                    pedal_cfg,
                    MonitorSnapshot {
                        tartarus_connected: true,
                        tartarus_remap: RemapStatus::default(),
                        ..MonitorSnapshot::default()
                    },
                    true,
                );
                app.peripherals.select_control("Thumb");
            }
            "tartarus-scan" => {
                app.peripherals.tab = TartarusTab::TartarusPro;
                app.peripherals.seed_fixture(
                    scan,
                    BTreeMap::new(),
                    pedal_cfg,
                    MonitorSnapshot {
                        tartarus_connected: true,
                        ..MonitorSnapshot::default()
                    },
                    true,
                );
                app.peripherals.start_or_stop_scan();
            }
            "tartarus-fallback" => {
                app.peripherals.tab = TartarusTab::TartarusPro;
                app.peripherals.seed_fixture(
                    scan,
                    demo_overrides,
                    pedal_cfg,
                    MonitorSnapshot {
                        tartarus_connected: false,
                        ..MonitorSnapshot::default()
                    },
                    false,
                );
                app.peripherals.select_control("08");
            }
            "tartarus-invalid" => {
                app.peripherals.tab = TartarusTab::TartarusPro;
                app.peripherals.seed_fixture(
                    scan,
                    BTreeMap::new(),
                    pedal_cfg,
                    MonitorSnapshot {
                        tartarus_connected: true,
                        ..MonitorSnapshot::default()
                    },
                    true,
                );
                app.peripherals.select_control("08");
                app.peripherals.tartarus_draft = "NOT_A_KEY".to_string();
                app.peripherals
                    .apply_tartarus_override("08", Some("NOT_A_KEY"));
            }
            "tartarus-record" => {
                app.peripherals.tab = TartarusTab::TartarusPro;
                app.peripherals.seed_fixture(
                    scan,
                    BTreeMap::new(),
                    pedal_cfg,
                    MonitorSnapshot {
                        tartarus_connected: true,
                        ..MonitorSnapshot::default()
                    },
                    true,
                );
                app.peripherals.select_control("08");
                app.peripherals.tartarus_recording = true;
            }
            "pedal" => {
                app.peripherals.tab = TartarusTab::FootPedal;
                app.peripherals.seed_fixture(
                    scan,
                    BTreeMap::new(),
                    pedal_cfg,
                    MonitorSnapshot {
                        pedal_connected: false,
                        ..MonitorSnapshot::default()
                    },
                    false,
                );
                app.peripherals.select_pedal("pedal_1");
            }
            "pedal-active" => {
                app.peripherals.tab = TartarusTab::FootPedal;
                app.peripherals.seed_fixture(
                    scan,
                    BTreeMap::new(),
                    pedal_cfg,
                    MonitorSnapshot {
                        pedal_connected: true,
                        pedal_remap: RemapStatus {
                            active: true,
                            pid: Some(5151),
                            owner: Some("niri-xmb".into()),
                            overrides: 3,
                            ..RemapStatus::default()
                        },
                        ..MonitorSnapshot::default()
                    },
                    false,
                );
                app.peripherals.select_pedal("pedal_2");
            }
            _ => {}
        }
    }
    if let Ok(collapsed) = std::env::var("SHOT_COLLAPSE") {
        for id in collapsed
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            app.collapsed.insert(id.to_string(), true);
        }
    }
    force_hints_for_shot(
        app,
        match env_or("SHOT_TEMPLATE", "xbox").as_str() {
            "ds4" => "playstation",
            "switch" => "nintendo",
            _ => "xbox",
        },
    );
    if let Ok(theme_raw) = std::env::var("SHOT_THEME")
        && !theme_raw.is_empty()
    {
        let config_dir = app.config_dir();
        let theme_arg = if std::path::Path::new(&theme_raw).is_relative()
            && !config_dir.join(&theme_raw).is_file()
        {
            let repo_candidate = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(&theme_raw);
            if repo_candidate.is_file() {
                repo_candidate.display().to_string()
            } else {
                theme_raw
            }
        } else {
            theme_raw
        };
        app.change_theme(Some(theme_arg.clone()));
        assert!(
            app.theme_file.is_some(),
            "SHOT_THEME={theme_arg:?} failed to load relative to {}",
            config_dir.display()
        );
    }
    if std::env::var_os("SHOT_SEL").is_none() {
        app.selected = app.template.default_control();
    }
    if std::env::var_os("SHOT_HOVER").is_some() {
        app.live.lock().unwrap().snapshot = serde_json::json!({
            "generation": 1,
            "focused_window": 7,
            "outputs": [{"name":"DP-1","width":1920,"height":1080,
                "workspaces":[
                    {"id":1,"index":1,"active":true,"focused":true,"active_window":7,
                     "windows":[{"id":7,"workspace_id":1,"app_id":"kitty","title":"Terminal","focused":true,"column":0,"row":0}]},
                    {"id":2,"index":2,"active":false,"focused":false,"active_window":8,
                     "windows":[{"id":8,"workspace_id":2,"app_id":"editor","title":"Editor","column":0,"row":0}]}
                ]}]
        });
    }
    if let Ok(selected) = std::env::var("SHOT_SEL") {
        app.selected = Box::leak(selected.into_boxed_str());
    }
    if let Ok(code) = std::env::var("SHOT_DIRTY_CALLOUT") {
        app.model["gamepad"]["navi"]["bindings"][&code] = serde_json::json!("pointer.right");
    }
    // Force one D9 banner state: down (dead stream past the grace),
    // off (gamepad disabled), noreader (pad connected, no reader).
    if let Ok(forced) = std::env::var("SHOT_INPUT_STATE") {
        let mut live = app.live.lock().unwrap();
        match forced.as_str() {
            "down" => {
                live.stream_alive = false;
                live.reconnects = 3;
                live.consecutive_reconnects = 3;
            }
            "off" => {
                live.stream_alive = true;
                live.reconnects = 0;
                live.consecutive_reconnects = 0;
                live.status["gamepad"]["enabled"] = serde_json::json!(false);
            }
            "noreader" => {
                live.stream_alive = true;
                live.reconnects = 0;
                live.consecutive_reconnects = 0;
                live.status["gamepad"]["enabled"] = serde_json::json!(true);
                live.status["gamepad"]["connected"] = serde_json::json!([{"path": "shot-pad"}]);
                live.status["gamepad"]["readers"] = serde_json::json!([]);
            }
            other => panic!("unknown SHOT_INPUT_STATE={other}"),
        }
    }
    if let Ok(forced) = std::env::var("SHOT_TAKEOVER") {
        if forced == "error" {
            // A bogus configured path fails the open deterministically,
            // whether or not a real pad is plugged in.
            app.model["gamepad"]["devices"] =
                serde_json::json!(["/dev/input/event-takeover-nonexistent"]);
        } else {
            app.takeover.inject_active(PadCandidate {
                display: "/dev/input/event9".to_string(),
                name: forced,
                preset: niri_xmb::config::GamepadPreset::Xbox,
            });
        }
    }
    if let Ok(sync) = std::env::var("SHOT_SYNC") {
        let synced = sync == "1";
        if synced {
            copy_pointer_response_to_scroll(&mut harness.state_mut().model);
        }
        let id = egui::Id::new((
            "analog-sync",
            harness.state().sha256.clone(),
            harness.state().ui_epoch,
        ));
        harness.ctx.data_mut(|data| data.insert_temp(id, synced));
    }
    if std::env::var_os("SHOT_CURVE_POINT").is_some() {
        harness
            .state_mut()
            .add_trigger_point(crate::model::Consumer::Pointer);
        if std::env::var("SHOT_SYNC").as_deref() != Ok("0") {
            copy_pointer_response_to_scroll(&mut harness.state_mut().model);
        }
    }
    if let Ok(activation) = std::env::var("SHOT_XHB_ACTIVATION") {
        assert!(["hold", "toggle", "mixed"].contains(&activation.as_str()));
        harness.state_mut().model["gamepad"]["navi"]["xhb"]["activation"] =
            serde_json::json!(activation);
    }
    if let Ok(ms) = std::env::var("SHOT_XHB_MS") {
        harness.state_mut().model["gamepad"]["navi"]["xhb"]["tap_ms"] =
            ms.parse::<u64>().map_or_else(
                |_| serde_json::json!(ms),
                |number| serde_json::json!(number),
            );
    }
    if std::env::var_os("SHOT_CHANGES").is_some() {
        let app = harness.state_mut();
        app.model["gamepad"]["navi"]["pointer"]["scroll_invert_x"] = serde_json::json!(true);
        app.model["gamepad"]["navi"]["pointer"]["scroll_deadzone"] = serde_json::json!(0.1);
        app.model["popup"]["width"] = serde_json::json!("32%");
        app.model["peek"]["enabled"] = serde_json::json!(false);
        app.show_changes = true;
    }
    if std::env::var_os("SHOT_HOT").is_some() {
        harness.state_mut().hot_save = true;
    }
    if std::env::var_os("SHOT_DOCK_DESKTOP").is_some() {
        crate::bindings::request_dock_desktop_scroll(&harness.ctx);
    }
    for _ in 0..6 {
        harness.step();
    }
    if let Ok(section) = std::env::var("SHOT_FLYDIGI_SCROLL") {
        scroll_to_flydigi_card(&mut harness, &section);
    }
    let scroll_bottom = matches!(
        std::env::var("SHOT_SCROLL_BOTTOM").ok().as_deref(),
        Some("1" | "true")
    );
    if scroll_bottom {
        let id = harness
            .state()
            .content_scroll_id
            .expect("content scroll area");
        let max = harness.state().content_scroll_max;
        let mut state = egui::scroll_area::State::load(&harness.ctx, id).unwrap_or_default();
        state.offset.y = max;
        state.store(&harness.ctx, id);
        harness.step();
        harness.step();
    }
    if std::env::var_os("SHOT_XHB_SETTINGS").is_some() {
        harness
            .state_mut()
            .buttons
            .open_panel(crate::bindings::ButtonsPanel::LayerSettings);
        harness.step();
    }
    // Open the F10 main menu through the public key path.
    if std::env::var_os("SHOT_MENU").is_some() {
        harness.key_press(egui::Key::F10);
        harness.step();
        harness.step();
    }
    // Drive keyboard mode through the public key path, then settle so the
    // ring paints before the capture.
    if let Ok(focus) = std::env::var("SHOT_FOCUS") {
        use crate::focus::{ItemGroup, page_id, section_id};
        use crate::journey::{goto, goto_stop};
        let (region, index) = match focus.split_once(':') {
            Some((region, index)) => (region, index.parse().expect("SHOT_FOCUS")),
            None => ("situations", focus.parse().expect("SHOT_FOCUS")),
        };
        // Pad verbs walk the tree to the item, as a user would.
        let section = harness.state().section.index();
        match region {
            "nav" => goto(&mut harness, section_id(index)),
            "tabs" => goto(&mut harness, page_id(section, index)),
            "situations" => goto(&mut harness, ItemGroup::Situations.item_id(index)),
            "call" => goto(&mut harness, ItemGroup::Callouts.item_id(index)),
            "dock" => goto(&mut harness, ItemGroup::Dock.item_id(index)),
            "content" => goto_stop(&mut harness, index),
            other => panic!("unknown SHOT_FOCUS region={other}"),
        }
        harness.step();
    }
    // Pad verbs, comma separated, from pointer mode: for example
    // `down,confirm,confirm,confirm` shows the breadcrumb and hint bar of a
    // field.
    if let Ok(label) = std::env::var("SHOT_FIELD") {
        let id = crate::journey::node_labelled(&harness, &label, |node| {
            matches!(node.kind, crate::focus::NodeKind::Field(_))
        });
        crate::journey::goto(&mut harness, id);
        assert_eq!(harness.state().focus.current().unwrap().label, label);
    }
    if let Ok(verbs) = std::env::var("SHOT_VERBS") {
        for name in verbs.split(',').filter(|name| !name.is_empty()) {
            let verb = crate::verbs::Verb::parse(name.trim())
                .unwrap_or_else(|| panic!("unknown SHOT_VERBS verb {name}"));
            crate::journey::press_verb(&mut harness, verb);
        }
        harness.step();
    }
    for (variable, verb) in [
        ("SHOT_POPUP_KEYS", "up"),
        ("SHOT_POPUP_INVALID_KEY", "down"),
    ] {
        if let Ok(text) = std::env::var(variable) {
            assert!(
                !harness.state().hot_save,
                "typed shots must not save the example config"
            );
            let name = format!("popup:{verb}:keys");
            let rect = crate::bindings::page_rects(&harness.ctx)
                .picks
                .into_iter()
                .find(|(key, _)| key == &name)
                .expect("popup input is drawn")
                .1;
            let id = harness
                .state()
                .content_focus
                .iter()
                .find(|(_, drawn)| *drawn == rect)
                .unwrap()
                .0;
            harness.ctx.memory_mut(|memory| memory.request_focus(id));
            harness.step();
            for _ in 0..35 {
                harness.key_press(egui::Key::Backspace);
                harness.step();
            }
            harness
                .input_mut()
                .events
                .push(egui::Event::Text(text.clone()));
            harness.step();
            harness.key_press(egui::Key::Escape);
            harness.step();
            let expected = crate::bindings::popup::input_list(&text);
            assert_eq!(
                harness.state().model["gamepad"]["popup"][verb]["keys"],
                expected
            );
        }
    }
    if std::env::var_os("SHOT_COLOUR").is_some() {
        harness.state_mut().colour_edit = Some(crate::colour_editor::ColourEditState {
            path: "style.background".to_string(),
            row: 3,
            swatch: 5,
        });
        harness.step();
    }
    if std::env::var_os("SHOT_OSK").is_some() {
        harness.state_mut().osk = Some(crate::osk::OskState {
            target: crate::osk::OskTarget::ConfigPath,
            row: 1,
            col: 2,
            shift: false,
            draft: None,
        });
        harness.step();
    }
    // The production preview renders off-thread; give the headless capture
    // one worker turn before taking its deterministic image. FlyDigi fixture
    // renders have no live preview worker to wait for.
    if harness.state().section != Section::FlyDigi {
        thread::sleep(std::time::Duration::from_secs(10));
    }
    if let Ok(code) = std::env::var("SHOT_TRASH") {
        let rect = harness
            .state()
            .buttons
            .callout_rects
            .iter()
            .rev()
            .find(|(name, _)| name == &code)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("{code} has no callout rect"));
        let pos = rect.center();
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(pos));
        harness.step();
        for pressed in [true, false] {
            harness.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            harness.step();
        }
        harness.step();
    }
    if let Ok(code) = std::env::var("SHOT_HOVER_CALLOUT") {
        let rect = harness
            .state()
            .buttons
            .callout_rects
            .iter()
            .rev()
            .find(|(name, _)| name == &code)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("{code} has no callout rect"));
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(rect.center()));
    }
    if scroll_bottom {
        let id = harness
            .state()
            .content_scroll_id
            .expect("content scroll area");
        let max = harness.state().content_scroll_max;
        let mut state = egui::scroll_area::State::load(&harness.ctx, id).unwrap_or_default();
        state.offset.y = max;
        state.store(&harness.ctx, id);
    }
    for _ in 0..3 {
        harness.step();
        thread::sleep(std::time::Duration::from_millis(20));
    }
    if std::env::var_os("SHOT_FIELD").is_some() {
        // A delayed input banner can move the target after the worker wait.
        // Capture only after the scroll offset has affected a painted frame.
        let visible = |harness: &Harness<StudioApp>| {
            let app = harness.state();
            let viewport = harness
                .ctx
                .data_mut(|data| {
                    data.get_temp::<egui::Rect>(app.content_scroll_id.unwrap().with("viewport"))
                })
                .unwrap();
            viewport.contains_rect(app.focus.current().unwrap().rect)
        };
        for _ in 0..8 {
            if visible(&harness) {
                break;
            }
            harness.step();
        }
        assert!(
            visible(&harness),
            "SHOT_FIELD must be visible in the capture"
        );
    }
    let image = harness.render().expect("render");
    image.save(&out).expect("save png");
}
