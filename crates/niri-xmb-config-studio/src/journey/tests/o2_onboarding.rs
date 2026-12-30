//! O2 onboarding regressions: Panel-first IA, top-level Bars ("Automatic"),
//! zero-gate missing-config defaults, optional Controller Enable card,
//! explicit FlyDigi hardware read, lazy keyboard shortcut discovery, and
//! `[panel]` alias persistence.

use super::*;
use crate::flydigi::{OpenTarget, PageLoad, SaveFailure, SaveReport, SlotLoad, Source};
use crate::focus::{NodeKind, section_id};
use egui_kittest::kittest::Queryable;
use niri_xmb::flydigi::config::ControllerConfig;
use niri_xmb::flydigi::led::LedConfigV2;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

fn o2_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/journey/o2-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("o2 test dir");
    dir
}

struct CountingSource {
    opens: Arc<AtomicUsize>,
}

impl Source for CountingSource {
    fn open_page(&mut self, target: OpenTarget) -> Result<PageLoad, String> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        let summary = crate::flydigi::fixture::summary()?;
        let slot = match target {
            OpenTarget::Summary => None,
            OpenTarget::Active => Some(usize::from(summary.active)),
        };
        let slot = slot.map(|slot| SlotLoad {
            slot,
            profile: crate::flydigi::fixture::config(slot),
            lighting: crate::flydigi::fixture::led(),
            input: crate::flydigi::fixture::restored_input(),
        });
        Ok(PageLoad {
            summary,
            slot,
            input: crate::flydigi::fixture::restored_input(),
        })
    }

    fn switch_controller(&mut self) -> Result<PageLoad, String> {
        self.open_page(OpenTarget::Active)
    }

    fn load_slot(&mut self, slot: usize) -> Result<SlotLoad, String> {
        Ok(SlotLoad {
            slot,
            profile: crate::flydigi::fixture::config(slot),
            lighting: crate::flydigi::fixture::led(),
            input: crate::flydigi::fixture::restored_input(),
        })
    }

    fn save(
        &mut self,
        _slot: usize,
        _config: Option<&ControllerConfig>,
        _led: Option<&LedConfigV2>,
        _original: &crate::flydigi::Snapshot,
    ) -> Result<SaveReport, SaveFailure> {
        Err(SaveFailure {
            error: "stub".to_string(),
            profile_written: false,
            lighting_written: false,
            profile_uncertain: false,
            lighting_uncertain: false,
            backup: None,
            input: None,
            written: None,
        })
    }
}

/// First launch with no config.toml lands on Panel with editable built-in
/// defaults (no Initialize Config gate), writes nothing before Save, and writes
/// a clean minimal config on Save. Broken symlinks still error.
#[test]
fn o2_missing_config_lands_on_panel_with_clean_defaults_and_minimal_first_save() {
    let dir = o2_dir("missing-first-launch");
    let target = dir.join("nested/config.toml");
    assert!(!target.exists());

    let mut harness = require_harness([1440.0, 920.0], target.clone());
    assert_eq!(harness.state().section, Section::Popup);
    assert_eq!(harness.state().popup_tab, PopupTab::PanelPlacements);
    assert_ne!(harness.state().model, serde_json::Value::Null);
    assert!(harness.state().create_pending);
    assert!(!harness.state().dirty());
    assert!(harness.state().can_save());
    assert!(harness.state().error.is_empty());
    assert!(
        harness.query_by_label("Initialize Config").is_none(),
        "no Initialize Config gate should block first launch"
    );
    assert!(
        !target.exists(),
        "launching without config.toml must not write to disk before Save"
    );

    // Edit a Panel field, then save: creates config.toml cleanly without
    // dumping untouched gamepad boilerplate.
    harness.state_mut().model["popup"]["height"] = json!(425);
    harness.state_mut().sync_history();
    assert!(harness.state().dirty());
    harness.state_mut().save(false);
    poll_frames(&mut harness, 400, |harness| !harness.state().save_in_flight);
    assert!(
        harness.state().error.is_empty(),
        "{}",
        harness.state().error
    );
    assert!(!harness.state().create_pending);
    assert!(!harness.state().dirty());
    let written = fs::read_to_string(&target).unwrap();
    assert!(written.contains("height = 425"), "{written}");
    assert!(!written.contains("[gamepad]"), "{written}");

    // Broken symlink still surfaces a Load error instead of masking with defaults.
    let broken_link = dir.join("broken.toml");
    std::os::unix::fs::symlink(dir.join("does-not-exist.toml"), &broken_link).unwrap();
    let broken_harness = require_harness([1440.0, 920.0], broken_link);
    assert_eq!(broken_harness.state().model, serde_json::Value::Null);
    assert_eq!(
        broken_harness.state().error_kind,
        Some(crate::ActionErrorKind::Load)
    );
    assert!(
        broken_harness.state().error.contains("broken symlink"),
        "{}",
        broken_harness.state().error
    );
    fs::remove_dir_all(&dir).ok();
}

/// Rail order is Panel -> Bars -> Keyboard -> Controller -> FlyDigi -> Tartarus,
/// stays stable across controller hotplug, and all 6 sections are reachable via
/// the 8 popup verbs.
#[test]
fn o2_rail_order_is_panel_first_stable_and_all_five_sections_are_verb_reachable() {
    assert_eq!(
        Section::ALL,
        [
            (Section::Popup, "Panel"),
            (Section::Bars, "Bars"),
            (Section::Keyboard, "Keyboard"),
            (Section::Controller, "Controller"),
            (Section::FlyDigi, "FlyDigi"),
            (Section::Tartarus, "Tartarus"),
        ]
    );
    let mut harness = require_harness([1440.0, 920.0], journey_config("o2_rail"));
    harness.state_mut().peripherals.seed_fixture(
        niri_xmb::peripherals::model::factory_defaults_map(),
        std::collections::BTreeMap::new(),
        niri_xmb::peripherals::model::PedalConfig::default(),
        crate::peripherals::MonitorSnapshot::default(),
        false,
    );
    assert_eq!(harness.state().section, Section::Popup);

    // Simulate controller hotplug while walking every rail section by verbs.
    harness.state().live.lock().expect("live").status = json!({
        "gamepad": {"connected": [{"path": "/dev/input/event7", "name": "Test Pad"}]}
    });
    harness.step();

    for (index, (section, label)) in Section::ALL.into_iter().enumerate() {
        goto(&mut harness, section_id(index));
        let node = harness.state().focus.current().expect("focused rail node");
        assert_eq!(node.label, label);
        press_verb(&mut harness, Verb::Confirm);
        assert_eq!(harness.state().section, section);
    }
}

/// Bars displays "Automatic" when bars_enabled=true and bars is empty,
/// displays "Native Bars Off" when disabled, and places Enabled at the top.
#[test]
fn o2_bars_shows_automatic_when_empty_and_enabled_at_top() {
    let mut harness = open_bars();
    assert_eq!(journey_value(&harness, "bars_enabled"), json!(true));
    assert_eq!(journey_value(&harness, "bars"), json!([]));
    assert!(
        harness.query_by_label("Automatic").is_some(),
        "empty bars with bars_enabled=true must display Automatic"
    );
    assert!(
        harness.query_by_label("No bars").is_none(),
        "misleading 'No bars' label must not appear"
    );

    let enabled_id = node_labelled(&harness, "Enabled", |node| {
        matches!(node.kind, NodeKind::Field(_))
    });
    assert!(harness.query_by_label("+ Add Bar").is_some());
    let bars_group = node_labelled(&harness, "Bars", |node| {
        matches!(node.kind, NodeKind::Group { .. })
    });
    let add_id = harness
        .state()
        .focus
        .children(bars_group)
        .into_iter()
        .rev()
        .find(|node| matches!(node.kind, NodeKind::Field(_)))
        .expect("Bars ends with + Add Bar")
        .id;
    let enabled_rect = harness.state().focus.node(enabled_id).unwrap().rect;
    let add_rect = harness.state().focus.node(add_id).unwrap().rect;
    assert!(
        enabled_rect.top() < add_rect.top(),
        "bars_enabled toggle must sit above the bar list"
    );

    // Toggling bars_enabled off clearly shows native bars are disabled.
    goto(&mut harness, enabled_id);
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    assert_eq!(journey_value(&harness, "bars_enabled"), json!(false));
    assert!(harness.query_by_label("Automatic").is_none());
    assert!(harness.query_by_label("Native Bars Off").is_some());
}

/// Controller shows the verb-accessible Enable Gamepad card when
/// gamepad.enabled=false; activating it sets gamepad.enabled=true in the draft
/// and reveals the full Controller tabs.
#[test]
fn o2_controller_shows_enable_card_when_disabled_and_reveals_tabs_on_enable() {
    let mut harness = require_harness([1440.0, 920.0], journey_config("o2_controller_gate"));
    assert_eq!(journey_value(&harness, "gamepad.enabled"), json!(false));
    assert!(!harness.state().saved_gamepad_enabled());

    goto(&mut harness, section_id(Section::Controller.index()));
    press_verb(&mut harness, Verb::Confirm);
    assert_eq!(harness.state().section, Section::Controller);
    assert_eq!(
        harness.state().current_page(),
        None,
        "tabs stay hidden until gamepad is enabled"
    );
    assert!(harness.query_by_label("Enable Gamepad").is_some());

    let enable_btn = node_labelled(&harness, "Enable Gamepad", |node| {
        matches!(node.kind, NodeKind::Field(_))
    });
    goto(&mut harness, enable_btn);
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    harness.step();

    assert_eq!(journey_value(&harness, "gamepad.enabled"), json!(true));
    assert!(harness.state().dirty());
    assert_eq!(harness.state().current_page(), Some(0));
    assert!(harness.query_by_label("Enable Gamepad").is_none());
    for tab in ControllerTab::ALL {
        let page = crate::focus::page_id(
            Section::Controller.index(),
            ControllerTab::ALL.iter().position(|t| *t == tab).unwrap(),
        );
        assert!(
            harness.state().focus.node(page).is_some(),
            "Controller tab {:?} should be registered once enabled",
            tab
        );
    }
}

/// Opening Studio or switching to FlyDigi does NOT spawn the USB worker or
/// trigger USB reads until Read Controller is explicitly activated.
#[test]
fn o2_flydigi_defers_worker_and_usb_read_until_read_controller_clicked() {
    let mut harness = require_harness([1440.0, 920.0], journey_config("o2_flydigi_lazy"));
    // Default Studio construction must not spawn a FlyDigi worker.
    assert!(!harness.state().flydigi.worker_spawned());
    assert!(!harness.state().flydigi.hardware_opted_in());

    let opens = Arc::new(AtomicUsize::new(0));
    harness.state_mut().flydigi = crate::flydigi::Page::lazy_with_source(CountingSource {
        opens: Arc::clone(&opens),
    });

    // Clicking / confirming FlyDigi in the rail must not trigger USB I/O.
    goto(&mut harness, section_id(Section::FlyDigi.index()));
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    harness.step();
    assert_eq!(harness.state().section, Section::FlyDigi);
    assert!(!harness.state().flydigi.worker_spawned());
    assert!(!harness.state().flydigi.hardware_opted_in());
    assert_eq!(opens.load(Ordering::SeqCst), 0);
    assert!(harness.query_by_label("Read Controller").is_some());

    // Activating Read Controller lazily spawns the worker and performs one read.
    let read_btn = node_labelled(&harness, "Read Controller", |node| {
        matches!(node.kind, NodeKind::Field(_))
    });
    goto(&mut harness, read_btn);
    press_verb(&mut harness, Verb::Confirm);

    assert!(harness.state().flydigi.hardware_opted_in());
    assert!(harness.state().flydigi.worker_spawned());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while opens.load(Ordering::SeqCst) == 0 {
        harness.step();
        assert!(
            std::time::Instant::now() < deadline,
            "lazy FlyDigi worker never ran open_page"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(opens.load(Ordering::SeqCst), 1);
}

/// Opening Studio does NOT eagerly scan keyboard shortcuts until Keyboard
/// is visited.
#[test]
fn o2_keyboard_shortcut_discovery_is_lazy_until_visited() {
    let mut harness = require_harness([1440.0, 920.0], journey_config("o2_lazy_shortcuts"));
    harness.step();
    harness.step();
    assert_eq!(harness.state().section, Section::Popup);
    assert!(!harness.state().shortcuts_loaded);
    assert!(harness.state().shortcuts.entries.is_empty());
    assert!(harness.state().shortcuts.coverage.is_empty());

    // Visiting Keyboard triggers lazy discovery.
    goto(&mut harness, section_id(Section::Keyboard.index()));
    press_verb(&mut harness, Verb::Confirm);
    harness.step();
    assert_eq!(harness.state().section, Section::Keyboard);
    assert!(harness.state().shortcuts_loaded);
    assert!(
        !harness.state().shortcuts.coverage.is_empty(),
        "visiting Keyboard should populate shortcut source coverage"
    );
}

/// End-to-end Studio load & save of a config using `[panel]` preserves
/// `[panel]` without emitting a duplicate `[popup]` table.
#[test]
fn o2_studio_loads_and_saves_panel_alias_cleanly() {
    let dir = o2_dir("panel-alias-e2e");
    let path = dir.join("config.toml");
    fs::write(&path, "[panel]\noutputs = \"focused\"\nheight = 360\n").unwrap();

    let mut harness = require_harness([1440.0, 920.0], path.clone());
    assert_eq!(journey_value(&harness, "popup.outputs"), json!("focused"));
    assert_eq!(journey_value(&harness, "popup.height"), json!(360));

    harness.state_mut().model["popup"]["height"] = json!(415);
    harness.state_mut().sync_history();
    harness.state_mut().save(false);
    poll_frames(&mut harness, 400, |harness| !harness.state().save_in_flight);
    assert!(
        harness.state().error.is_empty(),
        "{}",
        harness.state().error
    );

    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("[panel]"), "{written}");
    assert!(written.contains("height = 415"), "{written}");
    assert!(!written.contains("[popup]"), "{written}");
    fs::remove_dir_all(&dir).ok();
}
