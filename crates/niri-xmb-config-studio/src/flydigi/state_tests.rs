//! Deterministic event and race tests. The channels have no USB worker.
use super::fixture::{FixtureOptions, FixtureState};
use super::*;

fn manual() -> (Page, Sender<Event>, Receiver<Job>) {
    let mut page = Page::fixture(FixtureOptions {
        state: FixtureState::Idle,
        slot: 0,
        focus: None,
    });
    let (jobs, job_rx) = mpsc::channel();
    let (event_tx, events) = mpsc::channel();
    page.jobs = jobs;
    page.events = events;
    (page, event_tx, job_rx)
}

#[test]
fn saved_revision_updates_the_baseline_without_creating_an_edit() {
    let (mut page, _, _) = manual();
    let mut config = page.config.clone().unwrap();
    config.random = 0x1234;
    let stored = Snapshot {
        config: Some(config),
        led: None,
    }
    .normalize()
    .unwrap();
    page.apply_written(stored);
    page.invalidate();
    assert_eq!(page.config.as_ref().unwrap().random, 0x1234);
    assert_eq!(page.baseline_config.as_ref().unwrap().random, 0x1234);
    assert!(
        !page.dirty(),
        "firmware metadata is not an unsaved user edit"
    );
}

fn profile(id: u64, slot: usize) -> Event {
    Event::Profile {
        id,
        slot,
        result: fixture::config(slot).map(Box::new),
    }
}
fn lighting(id: u64, slot: usize) -> Event {
    Event::Lighting {
        id,
        slot,
        result: fixture::led().map(Box::new),
        input: None,
    }
}

#[test]
fn opening_follows_active_slot_four_in_one_session() {
    let (mut page, events, jobs) = manual();
    page.config = None;
    page.baseline_config = None;
    page.refresh();
    let Job::Refresh { id, target } = jobs.try_recv().unwrap() else {
        panic!("refresh");
    };
    assert_eq!(target, OpenTarget::Active);
    let mut summary = fixture::summary().unwrap();
    summary.active = 3;
    events
        .send(Event::Summary {
            id,
            result: Ok(Box::new(PageLoad {
                summary,
                input: fixture::restored_input(),
                slot: Some(SlotLoad {
                    slot: 3,
                    profile: fixture::config(3),
                    lighting: fixture::led(),
                    input: fixture::restored_input(),
                }),
            })),
            continues: Some(3),
        })
        .unwrap();
    events.send(profile(id, 3)).unwrap();
    events.send(lighting(id, 3)).unwrap();
    page.poll();
    assert_eq!(page.selected, 3);
    assert!(page.config.is_some());
    assert!(!page.busy());
    assert!(page.led.is_some());
    assert!(
        jobs.try_recv().is_err(),
        "the page-open session must not request a second USB open"
    );
}

#[test]
fn profile_is_editable_before_lighting_arrives() {
    let (mut page, events, jobs) = manual();
    page.read_slot(2);
    let Job::Load { id, .. } = jobs.try_recv().unwrap() else {
        panic!("load");
    };
    assert_eq!(page.selected, 2);
    assert!(page.config.is_none(), "do not expose another slot's data");
    events.send(profile(id, 2)).unwrap();
    page.poll();
    assert!(page.config.is_some());
    assert!(!page.profile_loading);
    assert!(page.busy(), "lighting is still in flight");
    page.config.as_mut().unwrap().name = "Edited".into();
    events.send(lighting(id, 2)).unwrap();
    page.poll();
    assert_eq!(page.config.as_ref().unwrap().name, "Edited");
    assert!(page.dirty());
    assert!(!page.busy());
}

#[test]
fn stale_and_wrong_slot_replies_cannot_replace_the_current_read() {
    let (mut page, events, jobs) = manual();
    page.read_slot(1);
    let old = page.request_id;
    page.read_slot(2);
    let current = page.request_id;
    for event in [
        profile(old, 1),
        lighting(old, 1),
        profile(current, 1),
        lighting(current, 1),
    ] {
        events.send(event).unwrap();
    }
    page.poll();
    assert_eq!(page.selected, 2);
    assert!(page.config.is_none());
    assert!(page.profile_loading);
    events.send(profile(current, 2)).unwrap();
    events.send(lighting(current, 2)).unwrap();
    page.poll();
    assert_eq!(page.config, fixture::config(2).ok());
    assert!(!page.busy());
    assert_eq!(jobs.try_iter().count(), 2);
}

#[test]
fn read_timeout_ends_busy_and_rejects_even_same_slot_late_replies() {
    let (mut page, events, jobs) = manual();
    page.read_slot(1);
    let old = page.request_id;
    page.started = Some(std::time::Instant::now() - std::time::Duration::from_secs(21));
    page.poll();
    assert!(!page.busy());
    assert!(!page.profile_loading);
    assert!(page.notice.as_ref().unwrap().error);
    page.read_slot(1);
    events.send(profile(old, 1)).unwrap();
    events.send(lighting(old, 1)).unwrap();
    page.poll();
    assert!(page.profile_loading);
    assert!(page.config.is_none());
    events.send(profile(page.request_id, 1)).unwrap();
    events.send(lighting(page.request_id, 1)).unwrap();
    page.poll();
    assert!(!page.busy());
    assert!(page.config.is_some());
    assert_eq!(jobs.try_iter().count(), 2);
}

#[test]
fn disconnected_worker_ends_spinner_and_keeps_loaded_data() {
    let (mut page, events, _jobs) = manual();
    page.read_selected();
    drop(events);
    page.poll();
    assert!(!page.busy());
    assert!(page.config.is_some());
    assert!(page.notice.as_ref().unwrap().error);
}

#[test]
fn busy_timeout_disconnect_errors_are_hover_notices_and_end_reads() {
    for error in ["device busy", "USB timeout", "device disconnected"] {
        let (mut page, events, _jobs) = manual();
        page.read_slot(1);
        let id = page.request_id;
        events
            .send(Event::Profile {
                id,
                slot: 1,
                result: Err(error.into()),
            })
            .unwrap();
        events
            .send(Event::Lighting {
                id,
                slot: 1,
                result: Err(error.into()),
                input: None,
            })
            .unwrap();
        page.poll();
        assert!(!page.busy());
        assert!(page.config.is_none());
        assert!(page.notice.as_ref().unwrap().error);
        assert!(page.notice.as_ref().unwrap().text.contains(error));
    }
}

#[test]
fn revisiting_a_clean_slot_uses_cache_but_read_slot_forces_a_read() {
    let (mut page, events, jobs) = manual();
    page.read_slot(1);
    let id = page.request_id;
    events.send(profile(id, 1)).unwrap();
    events.send(lighting(id, 1)).unwrap();
    page.poll();
    page.read_slot(0);
    assert!(page.config.is_some());
    assert!(!page.busy());
    page.read_slot(1);
    assert_eq!(page.config, fixture::config(1).ok());
    assert!(!page.busy());
    assert_eq!(jobs.try_iter().count(), 1);
    page.read_selected();
    assert!(matches!(
        jobs.try_recv().unwrap(),
        Job::Load { slot: 1, .. }
    ));
}

#[test]
fn pending_confirmation_is_cancelled_by_read_and_invalid_slot_is_ignored() {
    let (mut page, _events, jobs) = manual();
    page.config.as_mut().unwrap().name = "Edited".into();
    assert!(page.request_save());
    page.read_selected();
    assert!(page.pending_write.is_none());
    assert!(matches!(
        jobs.try_recv().unwrap(),
        Job::Load { slot: 0, .. }
    ));
    page.read_slot(usize::MAX);
    assert_eq!(page.selected, 0);
    assert!(jobs.try_recv().is_err());
    assert_eq!(
        page.config.as_ref().unwrap().name,
        "Edited",
        "read failure must not discard edits"
    );
}

#[test]
fn save_jobs_only_include_changed_components_and_rebase_verified_bytes() {
    for lighting_only in [false, true] {
        let (mut page, events, jobs) = manual();
        if lighting_only {
            page.led.as_mut().unwrap().light_scale ^= 1;
        } else {
            page.config.as_mut().unwrap().name = "New Name".into();
        }
        assert!(page.request_save());
        assert!(jobs.try_recv().is_err(), "confirmation alone never writes");
        page.confirm_save();
        let Job::Save {
            id,
            slot,
            config,
            led,
            ..
        } = jobs.try_recv().unwrap()
        else {
            panic!("save");
        };
        assert_eq!(config.is_some(), !lighting_only);
        assert_eq!(led.is_some(), lighting_only);
        events
            .send(Event::Saved {
                id,
                slot,
                result: Ok((
                    SaveReport {
                        message: "Saved".into(),
                        backup: None,
                        input: fixture::restored_input(),
                        stored: None,
                    },
                    Box::new(
                        Snapshot {
                            config: config.map(|config| *config),
                            led: led.map(|led| *led),
                        }
                        .normalize()
                        .unwrap(),
                    ),
                )),
            })
            .unwrap();
        page.poll();
        assert!(!page.busy());
        assert!(!page.dirty());
        let config = page.config.as_ref().unwrap();
        assert_eq!(config.raw(), config.to_bytes().unwrap());
        let led = page.led.as_ref().unwrap();
        assert_eq!(led.raw(), led.to_bytes().unwrap());
    }
}

#[test]
fn legacy_led_block_reads_the_fixture_and_a_basic_edit_writes_the_profile() {
    let (mut page, events, jobs) = manual();
    let led = &page.config.as_ref().unwrap().led;
    assert_eq!(
        (led.mode, led.period, led.light),
        (4, 40, 160),
        "fixture legacy LED mode, period and brightness"
    );
    assert_eq!(led.rgb0, [0, 0, 255]);
    assert_eq!(led.rgb1, [0, 0, 0]);
    assert!(!page.dirty());

    {
        let led = &mut page.config.as_mut().unwrap().led;
        led.mode = 6;
        led.rgb0 = [7, 8, 9];
    }
    assert!(page.dirty(), "a basic LED edit dirties the profile");

    assert!(page.request_save());
    page.confirm_save();
    let Job::Save {
        id,
        slot,
        config,
        led,
        ..
    } = jobs.try_recv().unwrap()
    else {
        panic!("save");
    };
    assert!(
        led.is_none(),
        "the advanced blob did not change and must not be written"
    );
    let config = config.expect("a basic LED edit writes the profile");
    assert_eq!(config.led.mode, 6);
    assert_eq!(config.led.rgb0, [7, 8, 9]);
    events
        .send(Event::Saved {
            id,
            slot,
            result: Ok((
                SaveReport {
                    message: "Saved".into(),
                    backup: None,
                    input: fixture::restored_input(),
                    stored: None,
                },
                Box::new(
                    Snapshot {
                        config: Some(*config),
                        led: None,
                    }
                    .normalize()
                    .unwrap(),
                ),
            )),
        })
        .unwrap();
    page.poll();
    assert!(!page.dirty());
}

#[test]
fn unchanged_basic_led_block_is_not_written_with_the_advanced_blob() {
    let (mut page, events, jobs) = manual();
    let stored = page.config.as_ref().unwrap().led.clone();
    page.led.as_mut().unwrap().light_scale ^= 1;
    assert!(page.request_save());
    page.confirm_save();
    let Job::Save {
        id,
        slot,
        config,
        led,
        ..
    } = jobs.try_recv().unwrap()
    else {
        panic!("save");
    };
    assert!(
        config.is_none(),
        "the unchanged basic block must not be written"
    );
    let led = led.expect("the advanced blob write");
    assert_eq!(
        page.config.as_ref().unwrap().led,
        stored,
        "the basic block bytes stay as stored"
    );
    events
        .send(Event::Saved {
            id,
            slot,
            result: Ok((
                SaveReport {
                    message: "Saved".into(),
                    backup: None,
                    input: fixture::restored_input(),
                    stored: None,
                },
                Box::new(
                    Snapshot {
                        config: None,
                        led: Some(*led),
                    }
                    .normalize()
                    .unwrap(),
                ),
            )),
        })
        .unwrap();
    page.poll();
    assert!(!page.dirty());
}

fn temp_file(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("niri-xmb-fly3-{}-{name}.json", std::process::id()))
}

#[test]
fn exported_profile_round_trips_through_import_and_stays_a_dirty_edit() {
    let (mut page, _events, jobs) = manual();
    let stored = fixture::config(0).expect("fixture");
    let stored_bytes = stored.to_bytes().expect("encode fixture");
    let path = temp_file("round-trip");
    let _ = std::fs::remove_file(&path);
    page.set_profile_path(path.display().to_string());
    page.export_slot();
    assert!(path.is_file(), "Export Slot writes the JSON file");
    let exported = std::fs::read_to_string(&path).expect("read export");
    let mut decoded = super::io::read_profile(&path).expect("decode export");
    decoded.rebase_raw(&stored);
    assert_eq!(
        decoded.to_bytes().expect("encode export"),
        stored_bytes,
        "the export encodes back to the captured profile"
    );
    assert!(exported.contains("\"name\": \"ff14\""), "{exported}");

    // Replace the editor with another slot's profile, then import slot 0.
    page.config = fixture::config(1).ok();
    page.invalidate();
    page.update_derived();
    assert!(page.dirty());
    page.import_slot();
    let mut imported = page.config.clone().unwrap();
    imported.rebase_raw(&stored);
    assert_eq!(
        imported.to_bytes().unwrap(),
        stored_bytes,
        "Import Slot loads the exported profile"
    );
    assert!(
        page.dirty(),
        "import replaces the editor only; the stored slot is unchanged"
    );
    assert!(page.profile_error().is_none());
    assert!(
        jobs.try_recv().is_err(),
        "import never queues a device write"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn raw_blob_import_uses_the_cli_decoder() {
    let (mut page, _events, jobs) = manual();
    let path = temp_file("raw-blob");
    let raw = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../niri-xmb/tests/fixtures/flydigi/slot2.bin"),
    )
    .expect("read slot2 fixture");
    std::fs::write(&path, &raw).expect("write raw blob");
    page.set_profile_path(path.display().to_string());
    page.import_slot();
    assert!(page.profile_error().is_none());
    assert_eq!(
        page.config.as_ref().unwrap().to_bytes().unwrap(),
        raw,
        "a raw 840-byte blob imports through the CLI decoder"
    );
    assert!(jobs.try_recv().is_err());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn failed_import_keeps_the_current_edits_and_reports_the_path() {
    let (mut page, _events, jobs) = manual();
    page.config.as_mut().unwrap().name = "Keep Me".to_string();
    page.invalidate();
    page.update_derived();
    let base = temp_file("invalid");
    let mut cases: Vec<(&str, Vec<u8>, &str)> = vec![
        (
            "short",
            vec![0; niri_xmb::flydigi::config::PROFILE_BYTES - 1],
            "expected a 840-byte raw profile",
        ),
        ("json", b"{ not json".to_vec(), "as JSON"),
    ];
    let mut wrong_version = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../niri-xmb/tests/fixtures/flydigi/slot0.bin"),
    )
    .expect("read slot0 fixture");
    wrong_version[2] = 83;
    cases.push(("version", wrong_version, "unexpected packet count"));
    let profile = fixture::config(0).expect("fixture");
    cases.push((
        "array",
        serde_json::to_vec(&[&profile, &profile]).expect("encode array"),
        "contains 2 profiles",
    ));
    let mut too_long = serde_json::to_value(&profile).expect("serialize profile");
    too_long["name"] = serde_json::json!("a".repeat(30));
    cases.push((
        "unencodable",
        serde_json::to_vec(&too_long).expect("encode profile"),
        "profile name is too long",
    ));

    for (name, bytes, expected) in cases {
        let path = std::path::PathBuf::from(format!("{}-{name}", base.display()));
        std::fs::write(&path, bytes).expect("write bad file");
        page.set_profile_path(path.display().to_string());
        page.import_slot();
        let error = page
            .profile_error()
            .unwrap_or_else(|| panic!("{name} must report"));
        assert!(error.contains(expected), "{name}: {error}");
        assert_eq!(
            page.config.as_ref().unwrap().name,
            "Keep Me",
            "{name} must keep the current edits"
        );
        assert!(page.notice.is_none(), "{name} must not claim success");
        assert!(jobs.try_recv().is_err(), "{name} must not write");
        let _ = std::fs::remove_file(&path);
    }

    page.set_profile_path("".to_string());
    page.import_slot();
    assert_eq!(page.profile_error(), Some("Enter a Profile File path"));
}

#[test]
fn import_then_switching_slots_needs_a_save_or_discard() {
    let (mut page, events, jobs) = manual();
    let path = temp_file("switch");
    let imported = fixture::config(2).expect("fixture");
    super::io::write_profile(&path, &imported).expect("write import file");
    page.set_profile_path(path.display().to_string());
    page.import_slot();
    assert!(page.dirty());

    // Another slot stays out of reach while the import is unsaved.
    page.read_slot(1);
    assert_eq!(page.selected, 0);
    assert!(jobs.try_recv().is_err(), "a dirty import blocks the load");
    assert!(page.notice.as_ref().is_some_and(|notice| notice.error));

    // Save the imported profile, then the switch is allowed.
    assert!(page.request_save());
    page.confirm_save();
    let Job::Save {
        id,
        slot,
        config,
        led,
        ..
    } = jobs.try_recv().unwrap()
    else {
        panic!("save");
    };
    assert!(config.is_some(), "import changes the profile");
    assert!(led.is_none(), "import does not touch the advanced lighting");
    let written = Snapshot {
        config: config.map(|config| *config),
        led: None,
    }
    .normalize()
    .unwrap();
    let written_name = written.config.as_ref().unwrap().name.clone();
    events
        .send(Event::Saved {
            id,
            slot,
            result: Ok((
                SaveReport {
                    message: "Saved".into(),
                    backup: None,
                    input: fixture::restored_input(),
                    stored: None,
                },
                Box::new(written),
            )),
        })
        .unwrap();
    page.poll();
    assert!(!page.dirty());
    assert_eq!(page.baseline_config.as_ref().unwrap().name, written_name);
    page.read_slot(1);
    assert!(
        matches!(jobs.try_recv().unwrap(), Job::Load { slot: 1, .. }),
        "after saving, switching slots loads the other slot"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn export_rejects_an_invalid_profile_without_writing_a_file() {
    let (mut page, _events, jobs) = manual();
    page.config.as_mut().unwrap().name = "a".repeat(30);
    let path = temp_file("invalid-export");
    let _ = std::fs::remove_file(&path);
    page.set_profile_path(path.display().to_string());
    page.export_slot();
    assert!(!path.exists(), "an invalid profile writes nothing");
    assert!(
        page.profile_error()
            .expect("error")
            .contains("profile name is too long")
    );
    assert!(jobs.try_recv().is_err());
}

#[test]
fn stale_save_result_cannot_clear_new_edits_or_errors() {
    let (mut page, events, _jobs) = manual();
    page.config.as_mut().unwrap().name = "Edited".into();
    events
        .send(Event::Saved {
            id: 999,
            slot: 0,
            result: Ok((
                SaveReport {
                    message: "Saved".into(),
                    backup: None,
                    input: fixture::restored_input(),
                    stored: None,
                },
                Box::new(Snapshot {
                    config: None,
                    led: None,
                }),
            )),
        })
        .unwrap();
    page.poll();
    assert!(page.dirty());
    assert!(page.notice.is_none());
}

#[test]
fn incomplete_lighting_is_not_reused_as_a_complete_cached_slot() {
    let (mut page, events, jobs) = manual();
    page.read_slot(1);
    let id = page.request_id;
    events.send(profile(id, 1)).unwrap();
    page.poll();
    assert!(page.led.is_none());
    page.read_slot(2);
    page.read_slot(1);
    assert!(page.profile_loading, "a partial read must retry lighting");
    assert_eq!(jobs.try_iter().count(), 3);
}

#[test]
fn failed_save_keeps_edits_and_blocks_no_later_retry() {
    let (mut page, events, jobs) = manual();
    page.config.as_mut().unwrap().name = "Edited".into();
    assert!(page.request_save());
    page.confirm_save();
    let Job::Save { id, slot, .. } = jobs.try_recv().unwrap() else {
        panic!("save");
    };
    events
        .send(Event::Saved {
            id,
            slot,
            result: Err(SaveFailure {
                error: "device busy".into(),
                profile_written: false,
                lighting_written: false,
                profile_uncertain: false,
                lighting_uncertain: false,
                backup: None,
                input: None,
                written: None,
            }),
        })
        .unwrap();
    page.poll();
    assert!(page.dirty());
    assert!(!page.busy());
    assert!(page.notice.as_ref().unwrap().error);
    assert!(page.request_save());
}

#[test]
fn failed_profile_read_ends_the_spinner_without_a_lighting_event() {
    let (mut page, events, _jobs) = manual();
    page.read_slot(1);
    let id = page.request_id;
    events
        .send(Event::Profile {
            id,
            slot: 1,
            result: Err("profile read failed".into()),
        })
        .unwrap();
    page.poll();
    assert!(!page.busy());
    assert!(!page.profile_loading);
    assert!(page.config.is_none());
    assert!(
        page.notice
            .as_ref()
            .is_some_and(|notice| notice.error && notice.text.contains("profile read failed"))
    );
}

#[test]
fn refresh_with_unsaved_edits_reads_identity_only() {
    let (mut page, _events, jobs) = manual();
    page.config.as_mut().unwrap().name = "Edited".into();
    page.refresh();
    let Job::Refresh { target, .. } = jobs.try_recv().unwrap() else {
        panic!("refresh");
    };
    assert_eq!(target, OpenTarget::Summary);
}

#[test]
fn stalled_input_after_a_read_is_reported_as_an_error() {
    let (mut page, events, _jobs) = manual();
    page.read_slot(1);
    let id = page.request_id;
    events.send(profile(id, 1)).unwrap();
    events
        .send(Event::Lighting {
            id,
            slot: 1,
            result: fixture::led().map(Box::new),
            input: Some(RestoreReport {
                state: niri_xmb::flydigi::protocol::RestoreState::Stalled,
                waited_ms: 1500,
                detail: "no driver".into(),
            }),
        })
        .unwrap();
    page.poll();
    assert!(!page.busy());
    assert!(page.config.is_some());
    assert!(
        page.notice
            .as_ref()
            .is_some_and(|notice| notice.error && notice.text.contains("did not return"))
    );
}

#[test]
fn profile_written_then_lighting_failure_keeps_only_lighting_dirty() {
    let (mut page, events, jobs) = manual();
    page.config.as_mut().unwrap().name = "Edited".into();
    page.led.as_mut().unwrap().light_scale ^= 1;
    assert!(page.request_save());
    page.confirm_save();
    let Job::Save {
        id, slot, config, ..
    } = jobs.try_recv().unwrap()
    else {
        panic!("save");
    };
    let written = Snapshot {
        config: config.map(|config| *config),
        led: None,
    };
    events
        .send(Event::Saved {
            id,
            slot,
            result: Err(SaveFailure {
                error: "lighting: device busy".into(),
                profile_written: true,
                lighting_written: false,
                profile_uncertain: false,
                lighting_uncertain: false,
                backup: None,
                input: Some(fixture::restored_input()),
                written: Some(Box::new(written)),
            }),
        })
        .unwrap();
    page.poll();
    assert_eq!(page.config.as_ref(), page.baseline_config.as_ref());
    assert_ne!(page.led.as_ref(), page.baseline_led.as_ref());
    assert!(page.dirty());
    assert!(
        page.notice
            .as_ref()
            .is_some_and(|notice| notice.error && notice.text.contains("profile saved"))
    );
    assert!(page.request_save(), "the lighting part can be retried");
}

#[test]
fn reverting_edits_after_confirmation_cannot_send_an_empty_write() {
    let (mut page, _events, jobs) = manual();
    let stored = page.snapshot();
    page.config.as_mut().unwrap().name = "Edited".into();
    assert!(page.request_save());
    page.restore(stored);
    page.confirm_save();
    assert!(jobs.try_recv().is_err());
    assert!(page.pending_write.is_none());
}

#[test]
fn queued_obsolete_reads_never_reach_the_source() {
    let (source, saves, loads) = super::tests::TestSource::new();
    let (job_tx, jobs) = mpsc::channel();
    let (event_tx, events) = mpsc::channel();
    for (id, slot) in [(1, 1), (2, 2), (3, 3)] {
        job_tx.send(Job::Load { id, slot }).unwrap();
    }
    drop(job_tx);
    worker(
        Box::new(source),
        jobs,
        event_tx,
        std::sync::Arc::new(std::sync::atomic::AtomicU64::new(3)),
    );
    assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(saves.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(events.try_iter().count(), 2);
}

#[test]
fn restoring_an_editor_during_a_save_keeps_edits_and_the_actual_rollback_base() {
    for lighting_only in [false, true] {
        let (mut page, events, jobs) = manual();
        let before = page.snapshot();
        if lighting_only {
            page.led.as_mut().unwrap().light_scale ^= 1;
        } else {
            page.config.as_mut().unwrap().name = "Written".into();
        }
        assert!(page.request_save());
        page.confirm_save();
        let Job::Save {
            id,
            slot,
            config,
            led,
            original,
        } = jobs.try_recv().unwrap()
        else {
            panic!("save");
        };
        assert_eq!(original.config.as_ref().unwrap().name, "ff14");
        // This is the same restore boundary as cancelling a native field editor.
        page.restore(before);
        let written = Snapshot {
            config: config.map(|config| *config),
            led: led.map(|led| *led),
        }
        .normalize()
        .unwrap();
        let written_bytes = if lighting_only {
            written.led.as_ref().unwrap().raw()
        } else {
            written.config.as_ref().unwrap().raw()
        }
        .to_vec();
        events
            .send(Event::Saved {
                id,
                slot,
                result: Ok((
                    SaveReport {
                        message: "Saved".into(),
                        backup: None,
                        input: fixture::restored_input(),
                        stored: None,
                    },
                    Box::new(written),
                )),
            })
            .unwrap();
        page.poll();
        assert_eq!(page.config.as_ref().unwrap().name, "ff14");
        if lighting_only {
            assert_ne!(
                page.led.as_ref().unwrap().light_scale,
                page.baseline_led.as_ref().unwrap().light_scale
            );
            assert_eq!(page.led.as_ref().unwrap().raw(), written_bytes);
        } else {
            assert_eq!(page.baseline_config.as_ref().unwrap().name, "Written");
            assert_eq!(page.config.as_ref().unwrap().raw(), written_bytes);
        }
        assert!(
            page.dirty(),
            "a save reply must not mark other edits as written"
        );
        assert!(page.request_save());
        page.confirm_save();
        let Job::Save { original, .. } = jobs.try_recv().unwrap() else {
            panic!("save");
        };
        let rollback = if lighting_only {
            original.led.as_ref().unwrap().raw()
        } else {
            original.config.as_ref().unwrap().raw()
        };
        assert_eq!(
            rollback, written_bytes,
            "a later rollback starts from the last verified save"
        );
    }
}

#[test]
fn status_only_refresh_reports_input_restore_failure_and_keeps_edits() {
    let (mut page, events, jobs) = manual();
    page.config.as_mut().unwrap().name = "Keep Edits".into();
    page.refresh();
    let Job::Refresh { id, target } = jobs.try_recv().unwrap() else {
        panic!("refresh")
    };
    assert_eq!(target, OpenTarget::Summary);
    let mut input = fixture::restored_input();
    input.state = niri_xmb::flydigi::protocol::RestoreState::Stalled;
    input.waited_ms = 1500;
    events
        .send(Event::Summary {
            id,
            result: Ok(Box::new(PageLoad {
                summary: fixture::summary().unwrap(),
                slot: None,
                input,
            })),
            continues: None,
        })
        .unwrap();
    page.poll();
    assert!(!page.busy());
    assert_eq!(page.config.as_ref().unwrap().name, "Keep Edits");
    assert!(page.notice.as_ref().unwrap().error);
    assert!(
        page.notice
            .as_ref()
            .unwrap()
            .text
            .contains("input did not return")
    );
}

struct FailedReadSource;

fn failed_slot(slot: usize) -> SlotLoad {
    let mut input = fixture::restored_input();
    input.state = niri_xmb::flydigi::protocol::RestoreState::Stalled;
    input.waited_ms = 1500;
    SlotLoad {
        slot,
        profile: Err("profile read failed".into()),
        lighting: fixture::led(),
        input,
    }
}

impl Source for FailedReadSource {
    fn open_page(&mut self, _target: OpenTarget) -> Result<PageLoad, String> {
        let slot = failed_slot(0);
        Ok(PageLoad {
            summary: fixture::summary()?,
            input: slot.input.clone(),
            slot: Some(slot),
        })
    }

    fn switch_controller(&mut self) -> Result<PageLoad, String> {
        self.open_page(OpenTarget::Active)
    }

    fn load_slot(&mut self, slot: usize) -> Result<SlotLoad, String> {
        Ok(failed_slot(slot))
    }

    fn save(
        &mut self,
        _slot: usize,
        _config: Option<&ControllerConfig>,
        _led: Option<&LedConfigV2>,
        _original: &Snapshot,
    ) -> Result<SaveReport, SaveFailure> {
        panic!("a failed read must never write")
    }
}

#[test]
fn failed_profile_worker_reports_input_restore_on_open_and_slot_read() {
    let (jobs, job_rx) = mpsc::channel();
    let (events, event_rx) = mpsc::channel();
    let latest = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
    let handle = std::thread::spawn(move || {
        worker(Box::new(FailedReadSource), job_rx, events, latest);
    });
    jobs.send(Job::Refresh {
        id: 1,
        target: OpenTarget::Active,
    })
    .unwrap();
    let timeout = std::time::Duration::from_secs(2);
    assert!(matches!(
        event_rx.recv_timeout(timeout).unwrap(),
        Event::Summary { .. }
    ));
    for job in [None, Some(Job::Load { id: 1, slot: 0 })] {
        if let Some(job) = job {
            jobs.send(job).unwrap();
        }
        let Event::Profile {
            result: Err(error), ..
        } = event_rx.recv_timeout(timeout).unwrap()
        else {
            panic!("profile failure must be terminal")
        };
        assert!(error.contains("profile read failed"));
        assert!(error.contains("input did not return"));
    }
    drop(jobs);
    handle.join().unwrap();
}

#[test]
fn hardware_write_error_info_classifies_uncertainty_and_preserves_backup() {
    let backup = std::path::PathBuf::from("/tmp/backups/100-1-0/slot0.bin");
    let unchanged = anyhow::Error::new(HardwareWriteError {
        message: "write failed; unchanged".into(),
        uncertainty: WriteUncertainty::Unchanged,
        backup: Some(backup.clone()),
    });
    assert_eq!(
        hardware_error_info(&unchanged),
        (false, Some("/tmp/backups/100-1-0/slot0.bin".to_string()))
    );

    let unknown = anyhow::Error::new(HardwareWriteError {
        message: "readback failed".into(),
        uncertainty: WriteUncertainty::Unknown,
        backup: Some(backup.clone()),
    });
    assert_eq!(
        hardware_error_info(&unknown),
        (true, Some("/tmp/backups/100-1-0/slot0.bin".to_string()))
    );

    let restored = anyhow::Error::new(HardwareWriteError {
        message: "mismatch; restored".into(),
        uncertainty: WriteUncertainty::Restored,
        backup: Some(backup),
    });
    assert_eq!(
        hardware_error_info(&restored),
        (true, Some("/tmp/backups/100-1-0/slot0.bin".to_string()))
    );

    let plain = anyhow::anyhow!("plain transport error");
    assert_eq!(hardware_error_info(&plain), (false, None));
}

#[test]
fn uncertain_save_failure_names_backup_advises_reread_and_clears_slot_cache() {
    let (mut page, events, jobs) = manual();
    page.config.as_mut().unwrap().name = "Edited".into();
    assert!(page.slots[0].is_some());
    assert!(page.request_save());
    page.confirm_save();
    let Job::Save { id, slot, .. } = jobs.try_recv().unwrap() else {
        panic!("save");
    };
    let backup_path = "/tmp/backups/100-1-0/slot0.bin".to_string();
    events
        .send(Event::Saved {
            id,
            slot,
            result: Err(SaveFailure {
                error: "profile: USB read failed".into(),
                profile_written: false,
                lighting_written: false,
                profile_uncertain: true,
                lighting_uncertain: false,
                backup: Some(backup_path.clone()),
                input: Some(fixture::restored_input()),
                written: None,
            }),
        })
        .unwrap();
    page.poll();
    assert!(
        page.slots[0].is_none(),
        "uncertain write invalidates slot cache"
    );
    assert_eq!(page.last_backup.as_deref(), Some(backup_path.as_str()));
    let notice = page.notice.as_ref().expect("error notice");
    assert!(notice.error);
    assert!(
        notice.text.contains("device state unknown"),
        "{}",
        notice.text
    );
    assert!(notice.text.contains("re-read slot"), "{}", notice.text);
    assert!(notice.text.contains(&backup_path), "{}", notice.text);
}

#[test]
fn uncertain_lighting_failure_keeps_reconciled_profile_and_names_backup() {
    let (mut page, events, jobs) = manual();
    page.config.as_mut().unwrap().name = "SavedProf".into();
    page.led.as_mut().unwrap().light_scale ^= 1;
    assert!(page.request_save());
    page.confirm_save();
    let Job::Save {
        id, slot, config, ..
    } = jobs.try_recv().unwrap()
    else {
        panic!("save");
    };
    let backup_path = "/tmp/backups/100-1-1/slot0-led.bin".to_string();
    events
        .send(Event::Saved {
            id,
            slot,
            result: Err(SaveFailure {
                error: "lighting: readback failed".into(),
                profile_written: true,
                lighting_written: false,
                profile_uncertain: false,
                lighting_uncertain: true,
                backup: Some(backup_path.clone()),
                input: Some(fixture::restored_input()),
                written: Some(Box::new(Snapshot {
                    config: config.map(|c| *c),
                    led: None,
                })),
            }),
        })
        .unwrap();
    page.poll();
    assert_eq!(page.config.as_ref(), page.baseline_config.as_ref());
    assert_ne!(page.led.as_ref(), page.baseline_led.as_ref());
    assert_eq!(page.last_backup.as_deref(), Some(backup_path.as_str()));
    let notice = page.notice.as_ref().expect("error notice");
    assert!(notice.error);
    assert!(notice.text.contains("profile saved"), "{}", notice.text);
    assert!(
        notice.text.contains("lighting device state unknown"),
        "{}",
        notice.text
    );
    assert!(notice.text.contains(&backup_path), "{}", notice.text);
}

#[test]
fn uid_mismatch_enables_switch_controller_clean_and_dirty_confirmation() {
    let (mut page, events, jobs) = manual();
    // 1. Clean editor: UID mismatch sets different_controller, clicking Switch Controller
    // dispatches Job::SwitchController immediately and clears cached slots.
    page.refresh();
    let Job::Refresh { id, .. } = jobs.try_recv().unwrap() else {
        panic!("refresh");
    };
    events
        .send(Event::Summary {
            id,
            result: Err(
                "A different controller answered; use Switch Controller before editing it".into(),
            ),
            continues: None,
        })
        .unwrap();
    page.poll();
    assert!(page.different_controller);
    assert!(page.request_switch_controller());
    assert!(!page.pending_switch);
    let Job::SwitchController { id } = jobs.try_recv().unwrap() else {
        panic!("expected Job::SwitchController");
    };
    assert!(page.slots.iter().all(Option::is_none));
    assert!(page.config.is_none());

    // Simulate new controller arriving with a different UID.
    let mut new_summary = fixture::summary().unwrap();
    new_summary.uid = "AA:BB:CC:DD".into();
    new_summary.active = 1;
    events
        .send(Event::Summary {
            id,
            result: Ok(Box::new(PageLoad {
                summary: new_summary,
                input: fixture::restored_input(),
                slot: None,
            })),
            continues: Some(1),
        })
        .unwrap();
    events.send(profile(id, 1)).unwrap();
    events.send(lighting(id, 1)).unwrap();
    page.poll();
    assert!(!page.different_controller);
    assert_eq!(page.summary.as_ref().unwrap().uid, "AA:BB:CC:DD");
    assert_eq!(page.selected, 1);
    assert!(!page.dirty());

    // 2. Dirty editor: clicking Switch Controller opens confirmation row; Keep Current preserves
    // edits; Discard & Switch dispatches Job::SwitchController and clears edits.
    page.config.as_mut().unwrap().name = "Unsaved".into();
    assert!(page.dirty());
    assert!(page.request_switch_controller());
    assert!(page.pending_switch);
    assert!(
        jobs.try_recv().is_err(),
        "dirty switch must wait for confirmation"
    );

    page.cancel_switch_controller();
    assert!(!page.pending_switch);
    assert_eq!(page.config.as_ref().unwrap().name, "Unsaved");
    assert!(jobs.try_recv().is_err());

    assert!(page.request_switch_controller());
    assert!(page.pending_switch);
    page.confirm_switch_controller();
    assert!(!page.pending_switch);
    assert!(page.config.is_none());
    assert!(matches!(
        jobs.try_recv().unwrap(),
        Job::SwitchController { .. }
    ));
}

struct SwappingUidSource {
    pinned_uid: Option<String>,
    connected_uid: String,
}

impl Source for SwappingUidSource {
    fn open_page(&mut self, target: OpenTarget) -> Result<PageLoad, String> {
        if let Some(pinned) = &self.pinned_uid
            && pinned != &self.connected_uid
        {
            return Err(format!(
                "{DIFFERENT_CONTROLLER_PREFIX}; use Switch Controller before editing it"
            ));
        }
        self.pinned_uid = Some(self.connected_uid.clone());
        let mut summary = fixture::summary()?;
        summary.uid = self.connected_uid.clone();
        let slot = match target {
            OpenTarget::Summary => None,
            OpenTarget::Active => Some(SlotLoad {
                slot: 0,
                profile: fixture::config(0),
                lighting: fixture::led(),
                input: fixture::restored_input(),
            }),
        };
        Ok(PageLoad {
            summary,
            slot,
            input: fixture::restored_input(),
        })
    }

    fn switch_controller(&mut self) -> Result<PageLoad, String> {
        self.pinned_uid = None;
        self.open_page(OpenTarget::Active)
    }

    fn load_slot(&mut self, slot: usize) -> Result<SlotLoad, String> {
        if let Some(pinned) = &self.pinned_uid
            && pinned != &self.connected_uid
        {
            return Err(format!(
                "{DIFFERENT_CONTROLLER_PREFIX}; use Switch Controller before editing it"
            ));
        }
        Ok(SlotLoad {
            slot,
            profile: fixture::config(slot),
            lighting: fixture::led(),
            input: fixture::restored_input(),
        })
    }

    fn save(
        &mut self,
        _slot: usize,
        _config: Option<&ControllerConfig>,
        _led: Option<&LedConfigV2>,
        _original: &Snapshot,
    ) -> Result<SaveReport, SaveFailure> {
        panic!("unused in switch test")
    }
}

#[test]
fn worker_switch_controller_rebinds_pinned_uid() {
    let (jobs, job_rx) = mpsc::channel();
    let (events, event_rx) = mpsc::channel();
    let latest = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
    let source = SwappingUidSource {
        pinned_uid: Some("11:22:33:44".into()),
        connected_uid: "55:66:77:88".into(),
    };
    let handle = std::thread::spawn(move || {
        worker(Box::new(source), job_rx, events, latest);
    });
    let timeout = std::time::Duration::from_secs(2);

    // Refresh rejects the new controller while UID is still pinned.
    jobs.send(Job::Refresh {
        id: 1,
        target: OpenTarget::Summary,
    })
    .unwrap();
    let Event::Summary {
        result: Err(error), ..
    } = event_rx.recv_timeout(timeout).unwrap()
    else {
        panic!("expected UID mismatch on refresh");
    };
    assert!(is_different_controller_error(&error), "{error}");

    // SwitchController clears the pin and loads the new controller.
    jobs.send(Job::SwitchController { id: 1 }).unwrap();
    let Event::Summary {
        result: Ok(load),
        continues,
        ..
    } = event_rx.recv_timeout(timeout).unwrap()
    else {
        panic!("expected summary after switch");
    };
    assert_eq!(load.summary.uid, "55:66:77:88");
    assert_eq!(continues, Some(0));
    assert!(matches!(
        event_rx.recv_timeout(timeout).unwrap(),
        Event::Profile { result: Ok(_), .. }
    ));
    assert!(matches!(
        event_rx.recv_timeout(timeout).unwrap(),
        Event::Lighting { result: Ok(_), .. }
    ));

    drop(jobs);
    handle.join().unwrap();
}
