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
    }
}

#[test]
fn opening_follows_active_slot_four_without_reading_other_slots() {
    let (mut page, events, jobs) = manual();
    page.config = None;
    page.baseline_config = None;
    page.refresh();
    let Job::Refresh(id) = jobs.try_recv().unwrap() else {
        panic!("refresh");
    };
    let mut summary = fixture::summary().unwrap();
    summary.active = 3;
    events
        .send(Event::Summary {
            id,
            result: Ok(summary),
        })
        .unwrap();
    page.poll();
    assert_eq!(page.selected, 3);
    assert!(matches!(
        jobs.try_recv().unwrap(),
        Job::Load { slot: 3, .. }
    ));
    assert!(jobs.try_recv().is_err());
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
            result: Err("device busy".into()),
        })
        .unwrap();
    page.poll();
    assert!(page.dirty());
    assert!(!page.busy());
    assert!(page.notice.as_ref().unwrap().error);
    assert!(page.request_save());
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
