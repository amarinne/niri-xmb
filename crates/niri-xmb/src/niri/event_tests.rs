//! Event-stream replay and frame-identity tests.

use super::*;
use crate::test_fixtures::SocketTestDir;
use std::os::unix::net::UnixListener;

/// Subscribers order frames by `(epoch, generation, content_revision)`, so
/// an urgency change that moves neither counter is dropped as a repeat.
#[test]
fn urgency_changes_advance_the_generation_once() {
    let dir = SocketTestDir::new("urg");
    let mut query = QuerySocket::for_path(dir.join("absent.sock"));
    let mut state = NiriState::default();
    for event in seed_events() {
        apply_event(&mut state, event, &mut query);
    }

    for event in [
        Event::WindowUrgencyChanged {
            id: 10,
            urgent: true,
        },
        Event::WorkspaceUrgencyChanged {
            id: 1,
            urgent: true,
        },
        Event::WorkspaceUrgencyChanged {
            id: 1,
            urgent: false,
        },
        Event::WindowUrgencyChanged {
            id: 10,
            urgent: false,
        },
    ] {
        let before = state.snapshot();
        assert!(apply_event(&mut state, event.clone(), &mut query));
        let after = state.snapshot();
        assert_eq!(after.content_revision, before.content_revision, "{event:?}");
        assert_eq!(
            after.generation,
            before.generation + 1,
            "{event:?} must reach subscribers"
        );
        // Repeating the same state is not a change.
        assert!(!apply_event(&mut state, event, &mut query));
        assert_eq!(state.snapshot().generation, after.generation);
    }
}

fn seed_outputs() -> std::collections::HashMap<String, niri_ipc::Output> {
    serde_json::from_value(serde_json::json!({ "DP-1": {
        "name": "DP-1", "make": "", "model": "", "serial": null,
        "physical_size": null, "modes": [], "current_mode": null,
        "is_custom_mode": false, "vrr_supported": false, "vrr_enabled": false,
        "logical": {
            "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.0,
            "transform": "Normal"
        }
    }}))
    .unwrap()
}

fn seed_events() -> [Event; 2] {
    let workspace = serde_json::json!({
        "id": 1, "idx": 1, "name": null, "output": "DP-1", "is_urgent": false,
        "is_active": true, "is_focused": true, "active_window_id": 10
    });
    let window = serde_json::json!({
        "id": 10, "title": "t", "app_id": "a", "pid": 1, "workspace_id": 1,
        "is_focused": true, "is_floating": false, "is_urgent": false,
        "layout": {
            "pos_in_scrolling_layout": [1, 1], "tile_size": [800.0, 600.0],
            "window_size": [800, 600], "tile_pos_in_workspace_view": null,
            "window_offset_in_tile": [0.0, 0.0]
        },
        "focus_timestamp": null
    });
    [
        Event::WorkspacesChanged {
            workspaces: vec![serde_json::from_value(workspace).unwrap()],
        },
        Event::WindowsChanged {
            windows: vec![serde_json::from_value(window).unwrap()],
        },
    ]
}

/// Niri replays its state on connect as workspaces first, then windows.
/// Publishing between the two shows every workspace empty.
#[test]
fn a_new_event_stream_never_publishes_workspaces_without_their_windows() {
    let dir = SocketTestDir::new("seed");
    let path = dir.join("niri.sock");
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("failed to bind fake Niri socket: {error}"),
    };
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        for event in seed_events() {
            writeln!(stream, "{}", serde_json::to_string(&event).unwrap()).unwrap();
        }
    });

    let mut state = NiriState::default();
    state.replace_outputs(seed_outputs());
    let mut query = QuerySocket::for_path(dir.join("absent.sock"));
    let (snapshot_tx, snapshot_rx) = crossbeam_channel::unbounded();
    let (health_tx, _health_rx) = crossbeam_channel::unbounded();
    let wake = crate::wake::WakePipe::new().unwrap();
    pump_event_stream(
        Socket::connect_to(&path).unwrap(),
        &mut state,
        &mut query,
        &snapshot_tx,
        &health_tx,
        &wake.handle(),
    );
    server.join().unwrap();

    let windows: Vec<usize> = snapshot_rx
        .try_iter()
        .map(|update| {
            update.snapshot.outputs["DP-1"].workspaces[0]
                .windows()
                .count()
        })
        .collect();
    assert_eq!(windows, vec![1], "one complete first frame");
}

#[test]
fn initial_replay_holds_empty_workspaces_across_interleaved_non_window_events() {
    let dir = SocketTestDir::new("seed-interleaved");
    let path = dir.join("niri.sock");
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("failed to bind fake Niri socket: {error}"),
    };
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let [workspaces, windows] = seed_events();
        let interleaved = [
            workspaces,
            Event::OverviewOpenedOrClosed { is_open: false },
            Event::ConfigLoaded { failed: false },
            windows,
        ];
        for event in interleaved {
            writeln!(stream, "{}", serde_json::to_string(&event).unwrap()).unwrap();
        }
    });

    let mut state = NiriState::default();
    state.replace_outputs(
        serde_json::from_value(serde_json::json!({ "DP-1": {
            "name": "DP-1", "make": "", "model": "", "serial": null,
            "physical_size": null, "modes": [], "current_mode": null,
            "is_custom_mode": false, "vrr_supported": false, "vrr_enabled": false,
            "logical": {
                "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.0,
                "transform": "Normal"
            }
        }}))
        .unwrap(),
    );
    let mut query = QuerySocket::for_path(dir.join("absent.sock"));
    let (snapshot_tx, snapshot_rx) = crossbeam_channel::unbounded();
    let (health_tx, _health_rx) = crossbeam_channel::unbounded();
    let wake = crate::wake::WakePipe::new().unwrap();
    pump_event_stream(
        Socket::connect_to(&path).unwrap(),
        &mut state,
        &mut query,
        &snapshot_tx,
        &health_tx,
        &wake.handle(),
    );
    server.join().unwrap();

    let windows: Vec<usize> = snapshot_rx
        .try_iter()
        .map(|update| {
            update.snapshot.outputs["DP-1"].workspaces[0]
                .windows()
                .count()
        })
        .collect();
    assert_eq!(
        windows,
        vec![1],
        "interleaved non-window replay events must not flush an empty-workspace frame"
    );
}

/// Niri refreshes workspaces before windows, so a window opening on another
/// workspace first shows as that workspace activating. That must not read as
/// the user navigating there; switching to a workspace whose window is known
/// must.
#[test]
fn an_opening_window_activating_its_workspace_is_not_navigation() {
    use crate::focus::navigated_between;

    let workspace = |id: u64, focused: bool, active_window: Option<u64>| -> niri_ipc::Workspace {
        serde_json::from_value(serde_json::json!({
            "id": id, "idx": id, "name": null, "output": "DP-1", "is_urgent": false,
            "is_active": focused, "is_focused": focused, "active_window_id": active_window
        }))
        .unwrap()
    };
    let dir = SocketTestDir::new("open");
    let mut query = QuerySocket::for_path(dir.join("absent.sock"));
    let mut state = NiriState::default();
    state.replace_outputs(seed_outputs());
    let mut seed = seed_events();
    seed[0] = Event::WorkspacesChanged {
        workspaces: vec![workspace(1, true, Some(10)), workspace(2, false, None)],
    };
    for event in seed {
        apply_event(&mut state, event, &mut query);
    }
    let seeded = state.snapshot();

    // Window 11 opens on workspace 2, first as separate events, then as the
    // full list Niri sends when the opening also adds an empty workspace.
    let activated = Event::WorkspaceActivated {
        id: 2,
        focused: true,
    };
    let openings = [
        vec![
            Event::WorkspaceActiveWindowChanged {
                workspace_id: 2,
                active_window_id: Some(11),
            },
            activated.clone(),
        ],
        vec![Event::WorkspacesChanged {
            workspaces: vec![
                workspace(1, false, Some(10)),
                workspace(2, true, Some(11)),
                workspace(3, false, None),
            ],
        }],
    ];
    for events in openings {
        for event in &events {
            let before = state.snapshot();
            apply_event(&mut state, event.clone(), &mut query);
            assert!(!navigated_between(&before, &state.snapshot()), "{event:?}");
        }
        assert!(!navigated_between(&seeded, &state.snapshot()));
        state.replace_workspaces(vec![
            workspace(1, true, Some(10)),
            workspace(2, false, None),
        ]);
    }

    apply_event(&mut state, activated, &mut query);
    assert!(navigated_between(&seeded, &state.snapshot()));
}
