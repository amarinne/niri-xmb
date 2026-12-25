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
    page.jobs = Some(jobs);
    page.events = Some(events);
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
fn auto_trigger_edit_dirties_and_round_trips_through_to_bytes() {
    let (mut page, _events, _jobs) = manual();
    assert!(!page.dirty());
    {
        let auto = &mut page.config.as_mut().unwrap().auto_triggers[0];
        auto.mode = auto.mode.wrapping_add(1);
        auto.mixed_border = auto.mixed_border.wrapping_add(3);
    }
    page.invalidate();
    page.update_derived();
    assert!(page.dirty());
    assert!(
        page.write_summary().contains("triggers"),
        "write confirmation must report triggers, not 0 changes: {}",
        page.write_summary()
    );
    let encoded = page.config.as_ref().unwrap().to_bytes().unwrap();
    let reparsed = ControllerConfig::parse(&encoded).unwrap();
    assert_eq!(
        reparsed.auto_triggers[0],
        page.config.as_ref().unwrap().auto_triggers[0]
    );
}

#[test]
fn partial_save_clears_slot_cache_and_updates_tab_name() {
    let (mut page, events, jobs) = manual();
    assert!(page.slots[0].is_some());
    page.config.as_mut().unwrap().name = "Updated".into();
    page.led.as_mut().unwrap().light_scale ^= 1;
    assert!(page.request_save());
    page.confirm_save();
    let Job::Save {
        id, slot, config, ..
    } = jobs.try_recv().unwrap()
    else {
        panic!("save");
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
                written: Some(Box::new(Snapshot {
                    config: config.map(|c| *c),
                    led: None,
                })),
            }),
        })
        .unwrap();
    page.poll();
    assert!(
        page.slots[0].is_none(),
        "partial write must invalidate stale cached slot snapshot"
    );
    assert_eq!(
        page.summary.as_ref().unwrap().slots[0].name,
        "Updated",
        "slot tab name must reflect written profile"
    );
    // Discard the remaining lighting edit and switch away + back: must re-read USB.
    page.discard_edits();
    assert!(!page.dirty());
    page.read_slot(1);
    let _ = jobs.try_recv().unwrap();
    let load1 = page.request_id;
    events.send(profile(load1, 1)).unwrap();
    events.send(lighting(load1, 1)).unwrap();
    page.poll();
    page.read_slot(0);
    assert!(
        matches!(jobs.try_recv().unwrap(), Job::Load { slot: 0, .. }),
        "returning to slot 0 after partial write must read USB, not stale cache"
    );
}

struct CountingReader {
    config_reads: usize,
    led_reads: usize,
    fail_led: bool,
}

impl ConfigReader for CountingReader {
    fn identify(&mut self) -> anyhow::Result<DeviceInfo> {
        unreachable!()
    }
    fn read_config(&mut self, slot: u8) -> anyhow::Result<Vec<u8>> {
        self.config_reads += 1;
        fixture::config(usize::from(slot))
            .and_then(|c| c.to_bytes().map_err(|e| format!("{e:#}")))
            .map_err(anyhow::Error::msg)
    }
    fn read_led_config(&mut self, _slot: u8) -> anyhow::Result<Vec<u8>> {
        self.led_reads += 1;
        if self.fail_led {
            anyhow::bail!("led readback failed");
        }
        fixture::led()
            .and_then(|l| l.to_bytes().map_err(|e| format!("{e:#}")))
            .map_err(anyhow::Error::msg)
    }
}

#[test]
fn lighting_only_save_skips_profile_read_and_reports_lighting_saved_on_error() {
    let mut reader = CountingReader {
        config_reads: 0,
        led_reads: 0,
        fail_led: false,
    };
    let snap = read_saved_sections(&mut reader, 0, false, true).expect("lighting readback");
    assert_eq!(
        reader.config_reads, 0,
        "lighting-only save must not read profile over USB"
    );
    assert_eq!(reader.led_reads, 2); // read_led_stable reads twice
    assert!(snap.config.is_none());
    assert!(snap.led.is_some());

    // Simulate Event::Saved failure after lighting already wrote.
    let (mut page, events, jobs) = manual();
    page.led.as_mut().unwrap().light_scale ^= 1;
    assert!(page.request_save());
    page.confirm_save();
    let Job::Save { id, slot, led, .. } = jobs.try_recv().unwrap() else {
        panic!("save");
    };
    events
        .send(Event::Saved {
            id,
            slot,
            result: Err(SaveFailure {
                error: "lighting readback failed".into(),
                profile_written: false,
                lighting_written: true,
                profile_uncertain: false,
                lighting_uncertain: false,
                backup: None,
                input: Some(fixture::restored_input()),
                written: Some(Box::new(Snapshot {
                    config: None,
                    led: led.map(|l| *l),
                })),
            }),
        })
        .unwrap();
    page.poll();
    assert!(page.slots[0].is_none());
    assert!(!page.dirty());
    let notice = page.notice.as_ref().expect("error notice");
    assert!(notice.error);
    assert!(
        notice.text.contains("lighting saved"),
        "notice must report lighting saved: {}",
        notice.text
    );
}

#[test]
fn discard_edits_restores_baselines_offline_and_while_swapped_without_usb() {
    let (mut page, _events, jobs) = manual();
    let orig_name = page.config.as_ref().unwrap().name.clone();
    let orig_scale = page.led.as_ref().unwrap().light_scale;
    page.config.as_mut().unwrap().name = "Unsaved".into();
    page.led.as_mut().unwrap().light_scale ^= 1;
    page.summary = None;
    page.different_controller = true;
    page.pending_switch = true;
    page.invalidate();
    page.update_derived();
    assert!(page.dirty());

    // Busy blocks discard.
    page.activity = Some(Activity::Read(0));
    page.discard_edits();
    assert!(page.dirty(), "discard must be ignored while busy");

    // Not busy: restores baselines cleanly offline with zero USB jobs.
    page.activity = None;
    page.discard_edits();
    assert!(!page.dirty());
    assert_eq!(page.config.as_ref().unwrap().name, orig_name);
    assert_eq!(page.led.as_ref().unwrap().light_scale, orig_scale);
    assert!(!page.pending_switch);
    assert!(page.pending_write.is_none());
    assert!(jobs.try_recv().is_err(), "discard must not open USB");
}

#[test]
fn refresh_disconnect_and_controller_mismatch_clear_pending_write_and_block_save() {
    let (mut page, events, jobs) = manual();
    page.config.as_mut().unwrap().name = "Edited".into();
    page.invalidate();
    page.update_derived();

    // Refresh clears open pending_write.
    assert!(page.request_save());
    assert_eq!(page.pending_write, Some(0));
    page.refresh();
    assert_eq!(page.pending_write, None);
    let Job::Refresh { id, .. } = jobs.try_recv().unwrap() else {
        panic!("refresh");
    };
    // Even if pending_write were somehow set, Summary Err clears it and blocks save.
    page.pending_write = Some(0);
    events
        .send(Event::Summary {
            id,
            result: Err("disconnected".into()),
            continues: None,
        })
        .unwrap();
    page.poll();
    assert_eq!(page.pending_write, None);
    assert!(!page.can_request_save());
    assert!(!page.can_request_save_cached());
    page.pending_write = Some(0);
    page.confirm_save();
    assert_eq!(page.pending_write, None);
    assert!(jobs.try_recv().is_err());

    // different_controller with Some(summary) still blocks save and confirm_save.
    page.summary = fixture::summary().ok();
    page.different_controller = true;
    page.invalidate();
    page.update_derived();
    assert!(!page.can_request_save());
    assert!(!page.can_request_save_cached());
    page.pending_write = Some(0);
    page.confirm_save();
    assert_eq!(page.pending_write, None);
    assert!(jobs.try_recv().is_err());

    // pending_switch also blocks save.
    page.different_controller = false;
    page.pending_switch = true;
    page.invalidate();
    page.update_derived();
    assert!(!page.can_request_save());
    assert!(!page.can_request_save_cached());
    page.pending_write = Some(0);
    page.confirm_save();
    assert_eq!(page.pending_write, None);
    assert!(jobs.try_recv().is_err());
}

#[test]
fn default_profile_path_follows_slot_switches_and_preserves_custom_path() {
    let (mut page, events, jobs) = manual();
    assert_eq!(page.profile_path, io::default_profile_path(0));

    // Switching slots advances the default path.
    page.read_slot(2);
    assert_eq!(page.profile_path, io::default_profile_path(2));
    let Job::Load { id, .. } = jobs.try_recv().unwrap() else {
        panic!("load");
    };
    events.send(profile(id, 2)).unwrap();
    events.send(lighting(id, 2)).unwrap();
    page.poll();

    // Initial active-slot load advances the default path too.
    page.config = None;
    page.baseline_config = None;
    page.refresh();
    let Job::Refresh { id, .. } = jobs.try_recv().unwrap() else {
        panic!("refresh");
    };
    let mut summary = fixture::summary().unwrap();
    summary.active = 3;
    events
        .send(Event::Summary {
            id,
            result: Ok(Box::new(PageLoad {
                summary,
                input: fixture::restored_input(),
                slot: None,
            })),
            continues: Some(3),
        })
        .unwrap();
    events.send(profile(id, 3)).unwrap();
    events.send(lighting(id, 3)).unwrap();
    page.poll();
    assert_eq!(page.selected, 3);
    assert_eq!(page.profile_path, io::default_profile_path(3));

    // Explicit custom path is preserved across slot switches.
    page.set_profile_path("/tmp/my-custom-profile.json");
    page.read_slot(1);
    assert_eq!(page.profile_path, "/tmp/my-custom-profile.json");
}

#[test]
fn macro_delay_max_round_trips_without_staying_dirty() {
    let (mut page, events, jobs) = manual();
    page.config
        .as_mut()
        .unwrap()
        .macros
        .push(niri_xmb::flydigi::config::Macro {
            button: 18,
            trigger_type: 1,
            steps: vec![niri_xmb::flydigi::config::MacroStep {
                time_ms: fields::MS_MAX,
                button: 4,
                state: 1,
            }],
        });
    assert!(page.request_save());
    page.confirm_save();
    let Job::Save {
        id, slot, config, ..
    } = jobs.try_recv().unwrap()
    else {
        panic!("save");
    };
    let written = Snapshot {
        config: config.map(|c| *c),
        led: None,
    }
    .normalize()
    .unwrap();
    assert_eq!(
        written.config.as_ref().unwrap().macros[0].steps[0].time_ms,
        fields::MS_MAX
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
                Box::new(written),
            )),
        })
        .unwrap();
    page.poll();
    assert!(!page.dirty());
}

#[test]
fn import_slot_bounds_files_clears_pending_switch_and_matches_json_vs_bin_dirty() {
    let (mut page, _events, _jobs) = manual();
    // Trailing-slash directory path is rejected.
    page.set_profile_path("/tmp/some-dir/");
    page.import_slot();
    assert!(
        page.profile_error()
            .expect("trailing slash error")
            .contains("is not a file path")
    );

    // Oversized file (> 1 MiB) is rejected before reading into memory.
    let big = temp_file("oversized");
    std::fs::write(&big, vec![b' '; 1024 * 1024 + 16]).unwrap();
    page.set_profile_path(big.display().to_string());
    page.import_slot();
    assert!(
        page.profile_error()
            .expect("oversized error")
            .contains("is too large")
    );
    let _ = std::fs::remove_file(&big);

    // Importing slot 0 raw .bin clears pending_switch and matches JSON dirty semantics.
    let raw_path = temp_file("slot0-raw");
    let raw = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../niri-xmb/tests/fixtures/flydigi/slot0.bin"),
    )
    .unwrap();
    std::fs::write(&raw_path, &raw).unwrap();
    page.pending_switch = true;
    page.set_profile_path(raw_path.display().to_string());
    page.import_slot();
    assert!(page.profile_error().is_none());
    assert!(!page.pending_switch);
    assert!(
        page.dirty(),
        "raw .bin import must match JSON import dirty semantics"
    );
    assert_eq!(page.write_summary(), "imported profile");
    page.discard_edits();
    assert!(!page.dirty());
    let _ = std::fs::remove_file(&raw_path);
}

#[test]
fn mapping_delete_and_turbo_off_clear_hidden_turbo_type() {
    let stored = niri_xmb::flydigi::config::KeyMapping {
        key: "A".into(),
        target: niri_xmb::flydigi::config::KeyTarget::Identity,
        turbo_type: 1,
        turbo: 0,
    };
    let mut edited = stored.clone();
    mapping::toggle_key_turbo(&mut edited, Some(&stored));
    assert!(edited.turbo > 0);
    edited.turbo_type = 2;
    mapping::toggle_key_turbo(&mut edited, Some(&stored));
    assert_eq!(edited.turbo, 0);
    assert_eq!(edited.turbo_type, 1);
    assert!(!mapping::key_changed(&edited, &stored));

    edited.target = niri_xmb::flydigi::config::KeyTarget::Button(5);
    edited.turbo = 15;
    edited.turbo_type = 2;
    mapping::reset_deleted_key(&mut edited, Some(&stored));
    assert_eq!(
        edited.target,
        niri_xmb::flydigi::config::KeyTarget::Identity
    );
    assert_eq!(edited.turbo, 0);
    assert_eq!(edited.turbo_type, 1);
    assert!(!mapping::key_changed(&edited, &stored));
}

#[test]
fn macro_add_encode_error_persists_across_frames_until_edited() {
    let (mut page, _events, _jobs) = manual();
    page.config.as_mut().unwrap().name = "a".repeat(20);
    let err = macros::try_add_macro(page.config.as_mut().unwrap()).unwrap_err();
    page.macro_error = Some(err);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                page.show(ui, false);
            });
        });
    }
    assert!(
        page.macro_error.is_some(),
        "macro add failure must survive subsequent frames"
    );
    page.discard_edits();
    assert!(page.macro_error.is_none());
}

#[test]
fn unprintable_profile_name_skips_readonly_preview_stop() {
    let mut page = Page::fixture(FixtureOptions {
        state: FixtureState::Idle,
        slot: 1, // Slot 2 has CJK name "枪战游戏配置"
        focus: Some("profile".to_string()),
    });
    let ctx = egui::Context::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        crate::focus::begin_marks(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            page.profile_card(ui);
        });
        let marks = crate::focus::take_marks(ctx);
        assert!(
            marks.local_text.is_empty(),
            "non-interactive preview box must not register as a local_text target"
        );
    });
    assert!(
        !page.content_stops.is_empty(),
        "Use Printable Name button remains registered as a focus stop"
    );
}

#[test]
fn worker_skips_obsolete_refresh_and_switch_and_write_timeout_invalidates_slot_cache() {
    // 1. Worker skips obsolete Refresh and SwitchController jobs.
    let (source, _saves, loads) = super::tests::TestSource::new();
    let (job_tx, jobs) = mpsc::channel();
    let (event_tx, events) = mpsc::channel();
    job_tx
        .send(Job::Refresh {
            id: 1,
            target: OpenTarget::Active,
        })
        .unwrap();
    job_tx.send(Job::SwitchController { id: 2 }).unwrap();
    job_tx
        .send(Job::Refresh {
            id: 3,
            target: OpenTarget::Active,
        })
        .unwrap();
    drop(job_tx);
    worker(
        Box::new(source),
        jobs,
        event_tx,
        std::sync::Arc::new(std::sync::atomic::AtomicU64::new(3)),
    );
    assert_eq!(
        loads.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "only the latest Refresh (id 3) should run"
    );
    let received: Vec<Event> = events.try_iter().collect();
    assert_eq!(received.len(), 3); // Summary + Profile + Lighting for id 3 only

    // 2. Timed-out write invalidates cached slot snapshot.
    let (mut page, _events, _jobs) = manual();
    assert!(page.slots[0].is_some());
    page.config.as_mut().unwrap().name = "Timeout".into();
    assert!(page.request_save());
    page.confirm_save();
    assert_eq!(page.activity, Some(Activity::Write(0)));
    page.started = Some(std::time::Instant::now() - std::time::Duration::from_secs(121));
    page.poll();
    assert!(!page.busy());
    assert!(
        page.slots[0].is_none(),
        "write timeout must invalidate cached slot 0"
    );
    assert!(page.notice.as_ref().is_some_and(|notice| notice.error));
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

#[test]
fn lighting_card_colour_controls_register_controller_operable_text_stops() {
    let mut page = Page::fixture(FixtureOptions {
        state: FixtureState::Idle,
        slot: 0,
        focus: Some("lighting".to_string()),
    });
    let ctx = egui::Context::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        crate::focus::begin_marks(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            page.lighting_card(ui);
        });
        let marks = crate::focus::take_marks(ctx);
        // Basic LED Colour 0, Colour 1, Advanced All Units, and Selected Unit
        // all register local_text stops so pad Confirm opens OSK.
        assert!(
            marks.local_text.len() >= 4,
            "expected at least 4 hex colour local_text stops, got {}",
            marks.local_text.len()
        );
    });
}

/// Serves fixture data and reports the given link for its next session.
struct LinkSource(Option<Link>);

impl Source for LinkSource {
    fn open_page(&mut self, _: OpenTarget) -> Result<PageLoad, String> {
        Err("unused".into())
    }
    fn switch_controller(&mut self) -> Result<PageLoad, String> {
        Err("unused".into())
    }
    fn load_slot(&mut self, slot: usize) -> Result<SlotLoad, String> {
        match &self.0 {
            Some(Link::Lost(error)) => Err(error.clone()),
            _ => Ok(SlotLoad {
                slot,
                profile: fixture::config(slot),
                lighting: fixture::led(),
                input: fixture::restored_input(),
            }),
        }
    }
    fn save(
        &mut self,
        _: usize,
        _: Option<&ControllerConfig>,
        _: Option<&LedConfigV2>,
        _: &Snapshot,
    ) -> Result<SaveReport, SaveFailure> {
        Ok(SaveReport {
            message: "Slot 1 saved and verified".into(),
            backup: None,
            input: RestoreReport {
                state: RestoreState::Disconnected,
                waited_ms: 0,
                detail: String::new(),
            },
            stored: None,
        })
    }
    fn take_link(&mut self) -> Option<Link> {
        self.0.take()
    }
}

/// A page on fixture data whose jobs run through the real worker.
fn linked_page(link: Link) -> Page {
    let (mut page, _, _) = manual();
    let mut live = Page::with_source(LinkSource(Some(link)));
    page.jobs = live.jobs.take();
    page.events = live.events.take();
    page.latest = std::sync::Arc::clone(&live.latest);
    page
}

fn settle(page: &mut Page) {
    for _ in 0..400 {
        page.poll();
        if !page.busy() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the controller job did not finish");
}

#[test]
fn reading_a_slot_refreshes_battery_connection_and_active_slot() {
    let mut fresh = fixture::summary().unwrap();
    fresh.battery = Battery::from_raw(0x12);
    fresh.connect = ConnectType::Wireless;
    fresh.active = 3;
    let mut page = linked_page(Link::Seen(Box::new(fresh)));
    let before = page.summary.clone().unwrap();
    assert_ne!(before.battery, Battery::from_raw(0x12));

    page.read_selected();
    settle(&mut page);
    let summary = page.summary.as_ref().expect("still connected");
    assert_eq!(summary.battery.describe(), "charging (level 2/5)");
    assert_eq!(summary.connect, ConnectType::Wireless);
    assert_eq!(summary.active, 3);
    assert_eq!(summary.slots[1].name, before.slots[1].name);
    assert!(page.config.is_some());
}

#[test]
fn a_read_that_finds_no_controller_shows_it_disconnected_and_keeps_edits() {
    let mut page = linked_page(Link::Lost("FlyDigi Vader 4 not found".into()));
    page.config.as_mut().unwrap().name = "Edited".into();
    page.read_selected();
    settle(&mut page);
    assert!(page.summary.is_none(), "no stale battery or Connected chip");
    assert_eq!(
        page.summary_error.as_deref(),
        Some("FlyDigi Vader 4 not found")
    );
    assert!(page.notice.is_none(), "the status card carries the error");
    assert_eq!(page.config.as_ref().unwrap().name, "Edited");
    assert!(!page.can_request_save());
    assert_eq!(page.save_block_reason(), "Controller disconnected");
}

#[test]
fn unplugging_after_a_verified_save_reports_each_fact_in_one_place() {
    let mut page = linked_page(Link::Lost("controller disconnected".into()));
    page.config.as_mut().unwrap().name = "Edited".into();
    page.invalidate();
    page.update_derived();
    assert!(page.request_save());
    page.confirm_save();
    settle(&mut page);
    assert!(page.summary.is_none());
    assert!(!page.dirty(), "the save was verified before the unplug");
    let notice = page.notice.as_ref().unwrap();
    assert_eq!(notice.text, "Slot 1 saved and verified");
    assert!(!notice.error);
    assert_eq!(
        page.summary_error.as_deref(),
        Some("controller disconnected")
    );
}

#[test]
fn only_leaving_the_bus_counts_as_a_lost_link() {
    for (state, lost) in [
        (RestoreState::Restored, false),
        (RestoreState::Stalled, false),
        (RestoreState::Disconnected, true),
    ] {
        let mut source = UsbSource::default();
        source.note_release(&RestoreReport {
            state,
            waited_ms: 0,
            detail: String::new(),
        });
        assert_eq!(matches!(source.take_link(), Some(Link::Lost(_))), lost);
    }
}

#[test]
fn a_link_from_an_abandoned_request_is_ignored() {
    let (mut page, events, _jobs) = manual();
    page.read_slot(1);
    let old = page.request_id;
    page.read_slot(2);
    events
        .send(Event::Link {
            id: old,
            link: Link::Lost("late".into()),
        })
        .unwrap();
    page.poll();
    assert!(page.summary.is_some());
}

fn unplugged() -> RestoreReport {
    RestoreReport {
        state: RestoreState::Disconnected,
        waited_ms: 0,
        detail: String::new(),
    }
}

#[test]
fn a_save_that_finds_no_controller_shows_the_error_once() {
    let page = Page::fixture(FixtureOptions {
        state: FixtureState::SaveLost,
        slot: 0,
        focus: None,
    });
    assert!(page.summary.is_none());
    assert!(page.summary_error.as_ref().unwrap().contains("not found"));
    assert!(page.notice.is_none(), "the status card carries the error");
    assert!(page.dirty(), "the edits were not written");
}

#[test]
fn a_failed_save_still_reports_what_the_status_card_cannot() {
    let (mut page, events, _jobs) = manual();
    page.config.as_mut().unwrap().name = "Edited".into();
    page.begin(Activity::Write(0));
    let id = page.request_id;
    let link = Link::Lost("controller disconnected".into());
    events.send(Event::Link { id, link }).unwrap();
    events
        .send(Event::Saved {
            id,
            slot: 0,
            result: Err(SaveFailure {
                error: "controller disconnected".into(),
                profile_written: false,
                lighting_written: false,
                profile_uncertain: true,
                lighting_uncertain: false,
                backup: Some("/backups/slot0.bin".into()),
                input: Some(unplugged()),
                written: None,
            }),
        })
        .unwrap();
    page.poll();
    let text = &page.notice.as_ref().expect("uncertain write").text;
    assert!(text.contains("device state unknown"), "{text}");
    assert!(text.contains("/backups/slot0.bin"), "{text}");
    assert_eq!(
        page.summary_error.as_deref(),
        Some("controller disconnected")
    );
}

#[test]
fn unplugging_right_after_a_read_shows_the_disconnect_once() {
    let (mut page, events, _jobs) = manual();
    page.read_selected();
    let id = page.request_id;
    let link = Link::Lost(unplugged().message());
    events.send(Event::Link { id, link }).unwrap();
    events.send(profile(id, 0)).unwrap();
    events
        .send(Event::Lighting {
            id,
            slot: 0,
            result: fixture::led().map(Box::new),
            input: Some(unplugged()),
        })
        .unwrap();
    page.poll();
    assert!(page.config.is_some() && page.led.is_some());
    assert!(page.summary.is_none());
    assert!(page.notice.is_none(), "the status card carries the error");
}

#[test]
fn unplugging_during_a_refresh_does_not_leave_the_card_connected() {
    let (mut page, events, _jobs) = manual();
    page.refresh();
    events
        .send(Event::Summary {
            id: page.request_id,
            result: Ok(Box::new(PageLoad {
                summary: fixture::summary().unwrap(),
                input: unplugged(),
                slot: None,
            })),
            continues: None,
        })
        .unwrap();
    page.poll();
    assert!(!page.busy());
    assert!(page.summary.is_none());
    assert_eq!(page.summary_error, Some(unplugged().message()));
    assert!(page.notice.is_none(), "the status card carries the error");
}

/// Uses the strings the worker builds, through the page's own event handler.
#[test]
fn unplugging_in_the_middle_of_a_read_or_save_uses_only_the_status_card() {
    for state in [FixtureState::ReadCut, FixtureState::SaveCut] {
        let page = Page::fixture(FixtureOptions {
            state,
            slot: 0,
            focus: None,
        });
        assert!(page.summary.is_none());
        assert_eq!(
            page.summary_error.as_deref(),
            Some("profile: USB write failed: device disconnected; controller disconnected")
        );
        assert!(page.notice.is_none(), "{state:?}");
        assert!(page.dirty(), "{state:?} keeps the edits");
    }
}

#[test]
fn reconnecting_the_same_controller_restores_slot_labels() {
    let before = fixture::summary().unwrap().slots;
    let page = Page::fixture(FixtureOptions {
        state: FixtureState::Recovered,
        slot: 0,
        focus: None,
    });
    let after = &page.summary.as_ref().expect("connected again").slots;
    for (before, after) in before.iter().zip(after) {
        assert_eq!(after.name, before.name);
        assert_eq!(after.version, before.version);
    }
    assert!(page.summary_error.is_none());
    assert!(page.dirty(), "recovering keeps the edits");
}

#[test]
fn slot_labels_follow_the_controller_they_were_read_from() {
    let (mut page, _events, _jobs) = manual();
    page.apply_link(Link::Lost("gone".into()));
    page.slot_summary_mut(0).unwrap().name = "Renamed".into();
    let mut same = fixture::summary().unwrap();
    same.slots = vec![SlotSummary::default(); PROFILE_SLOTS];
    let mut other = same.clone();
    other.uid = "00:00:00:01".into();

    page.apply_link(Link::Seen(Box::new(same)));
    assert_eq!(page.summary.as_ref().unwrap().slots[0].name, "Renamed");
    page.apply_link(Link::Lost("gone".into()));
    page.apply_link(Link::Seen(Box::new(other)));
    assert!(page.summary.as_ref().unwrap().slots[0].name.is_empty());
}

#[test]
fn stalled_game_input_is_still_reported_beside_a_failed_read() {
    let stalled = RestoreReport {
        state: RestoreState::Stalled,
        waited_ms: 1500,
        detail: String::new(),
    };
    let text = with_stalled_input("USB timeout".into(), &stalled);
    assert!(text.starts_with("USB timeout; "), "{text}");
    assert!(text.contains("did not return"), "{text}");
    assert_eq!(with_stalled_input("gone".into(), &unplugged()), "gone");
}

#[test]
fn macro_add_picks_free_button_and_keeps_key_target_synced_with_firmware() {
    use niri_xmb::flydigi::config::KeyTarget;
    let (mut page, _events, _jobs) = manual();
    let config = page.config.as_mut().unwrap();
    // Slot 0 maps M1..M4 (18..=21); M5 (22) is Identity.
    assert_eq!(config.keys[18].target, KeyTarget::Button(5));
    assert_eq!(config.keys[22].target, KeyTarget::Identity);

    let index = macros::try_add_macro(config).expect("add macro");
    assert_eq!(index, 0);
    assert_eq!(
        config.macros[0].button, 22,
        "should pick unmapped M5 over mapped M1"
    );
    assert_eq!(config.keys[18].target, KeyTarget::Button(5), "M1 untouched");
    assert_eq!(
        config.keys[22].target,
        KeyTarget::Macro,
        "M5 synced to 0x20"
    );

    // Removing the macro restores M5 to Identity and leaves no stray edits.
    let baseline_keys = page.baseline_config.as_ref().map(|c| &c.keys);
    let config = page.config.as_mut().unwrap();
    let prev = config.macros.clone();
    config.macros.clear();
    config.sync_macro_targets_from(&prev, baseline_keys);
    assert_eq!(config.keys[22].target, KeyTarget::Identity);
    page.invalidate();
    page.update_derived();
    assert!(!page.dirty());
}

#[test]
fn deleting_or_reassigning_a_saved_macro_never_reverts_to_an_orphaned_macro_target() {
    use niri_xmb::flydigi::config::KeyTarget;
    let (mut page, _events, _jobs) = manual();
    // Simulate a slot already saved on hardware with a macro on M5 (22).
    {
        let config = page.config.as_mut().unwrap();
        macros::try_add_macro(config).expect("add macro");
        assert_eq!(config.macros[0].button, 22);
        assert_eq!(config.keys[22].target, KeyTarget::Macro);
    }
    page.baseline_config = page.config.clone();
    page.invalidate();
    page.update_derived();
    assert!(!page.dirty());
    assert_eq!(page.count_key_changes(), 0);

    // Delete the saved macro in the current draft (before saving).
    let baseline_keys = page.baseline_config.as_ref().map(|c| &c.keys);
    {
        let config = page.config.as_mut().unwrap();
        let prev = config.macros.clone();
        config.macros.clear();
        config.sync_macro_targets_from(&prev, baseline_keys);
    }
    page.invalidate();
    page.update_derived();

    let config = page.config.as_ref().unwrap();
    let baseline = page.baseline_config.as_ref().unwrap();
    assert_eq!(config.keys[22].target, KeyTarget::Identity);
    assert!(page.dirty(), "macro deletion remains an unsaved edit");
    assert_eq!(
        page.count_key_changes(),
        0,
        "deleted macro button must not show an un-revertable key change"
    );
    assert!(
        !mapping::is_notable(config, Some(baseline), 22),
        "M5 must leave the mapped list cleanly instead of stalling on Identity"
    );
    assert_eq!(
        mapping::effective_stored_key(config, baseline, 22).target,
        KeyTarget::Identity,
        "Revert / Revert All must not restore an orphaned KeyTarget::Macro"
    );

    // Remapping M5 after deleting the macro allows normal Revert and Delete back to Identity.
    page.config.as_mut().unwrap().keys[22].target = KeyTarget::Button(4);
    page.invalidate();
    page.update_derived();
    assert_eq!(page.count_key_changes(), 1);
    assert!(mapping::is_notable(
        page.config.as_ref().unwrap(),
        Some(page.baseline_config.as_ref().unwrap()),
        22
    ));
    let stored = mapping::effective_stored_key(
        page.config.as_ref().unwrap(),
        page.baseline_config.as_ref().unwrap(),
        22,
    );
    mapping::reset_deleted_key(&mut page.config.as_mut().unwrap().keys[22], Some(&stored));
    assert_eq!(
        page.config.as_ref().unwrap().keys[22].target,
        KeyTarget::Identity
    );
    assert!(!mapping::is_notable(
        page.config.as_ref().unwrap(),
        Some(page.baseline_config.as_ref().unwrap()),
        22
    ));

    // Discard Edits restores both the saved macro and M5 -> Macro.
    page.discard_edits();
    assert!(!page.dirty());
    assert_eq!(page.config.as_ref().unwrap().macros.len(), 1);
    assert_eq!(
        page.config.as_ref().unwrap().keys[22].target,
        KeyTarget::Macro
    );
}
