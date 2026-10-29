//! Status and snapshot JSON for the control socket and stream subscribers.

use super::*;

fn snapshot_json(snapshot: &Snapshot, output_filter: Option<&str>) -> String {
    serde_json::to_string(&wire::SnapshotJson::from_snapshot(snapshot, output_filter))
        .expect("snapshot JSON is serializable")
}

pub(super) fn snapshot_response(snapshot: &Snapshot, output_filter: Option<&str>) -> String {
    if output_filter.is_some_and(|name| !snapshot.outputs.contains_key(name)) {
        return "error: unknown output\n".into();
    }
    snapshot_json(snapshot, output_filter) + "\n"
}

pub(super) fn popup_mode_name(mode: PopupMode) -> &'static str {
    match mode {
        PopupMode::Hidden => "hidden",
        PopupMode::Manual => "manual",
        PopupMode::Peek => "peek",
        PopupMode::PeekArmed => "peek_armed",
    }
}

/// Mirror the newest snapshot and keep the latest frame for stream subscribers.
///
/// The hub retains the frame even when nobody is listening yet. A subscriber
/// that connects between publishes must receive the last known state right
/// after hello; gating this call on `subscriber_count` left every new
/// subscriber waiting for the next Niri change.
pub(super) fn publish_snapshot(
    snapshot: &Snapshot,
    subscriptions: &subscribe::SubscriptionHub,
    mirror: Option<&mirror::SnapshotMirror>,
) {
    let body = snapshot_json(snapshot, None);
    if let Some(mirror) = mirror {
        mirror.write(&body);
    }
    subscriptions.publish(snapshot.generation, &body);
}

impl DaemonState {
    /// The status frame shared by one-shot requests and pushed frames.
    pub(super) fn status_response(
        &self,
        cursor_restore: bool,
        gamepad: Option<GamepadStatus>,
        subscribers: usize,
    ) -> String {
        serde_json::json!({
            "visible": !self.panel.outputs().is_empty(),
            "mode": popup_mode_name(self.panel.mode()),
            // Live pressed buttons, axes, and discovery diagnostics for the Config Studio overlay.
            // The shared serializer keeps one-shot status and pushed stream frames identical.
            "gamepad": gamepad::gamepad_status_json(gamepad.as_ref()),
            "selection": selection_visual(&self.selection, &self.snapshot).map(|visual| {
                serde_json::json!({
                    "output": visual.output,
                    "workspace_id": visual.workspace_id,
                    "window_id": visual.window_id,
                })
            }),
            "outputs": self.panel.outputs(),
            "generation": self.snapshot.generation,
            "socket": ipc::socket_path(),
            // The dock polls this file instead of forking a process per tick; it
            // cannot read the environment, so the path is published here.
            "snapshot_mirror": mirror::mirror_path(),
            "cursor_restore": cursor_restore,
            "niri": {
                "event_stream_connected": self.niri_health.event_stream_connected,
                "last_event_error": self.niri_health.last_event_error,
                "last_action_error": self.niri_health.last_action_error,
            },
            "drop_transaction": self.drop_transactions.status_json(),
            "subscribers": subscribers,
        })
        .to_string()
            + "\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{OutputModel, WindowModel, WorkspaceModel};
    use crate::tests::protocol_snapshot;
    use std::collections::BTreeMap;

    #[test]
    fn a_new_subscriber_receives_the_last_snapshot_published_while_idle() {
        use std::io::{BufRead, BufReader};
        use std::os::unix::net::UnixStream;

        let subscriptions = Arc::new(subscribe::SubscriptionHub::new());
        let snapshot = protocol_snapshot();
        publish_snapshot(&snapshot, &subscriptions, None);

        let (client, server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        subscriptions.attach(server, subscribe::STREAM_PROTOCOL);
        let mut reader = BufReader::new(client);
        let mut line = String::new();

        reader.read_line(&mut line).expect("hello frame");
        let hello: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(hello["type"], "hello");

        line.clear();
        reader
            .read_line(&mut line)
            .expect("a new subscriber must receive the last published snapshot");
        let frame: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(frame["type"], "snapshot");
        assert_eq!(frame["generation"], snapshot.generation);
    }

    #[test]
    fn snapshot_json_schema_is_stable() {
        let value: serde_json::Value =
            serde_json::from_str(&snapshot_json(&protocol_snapshot(), None)).unwrap();

        assert_eq!(value["generation"], 9);
        assert_eq!(value["content_revision"], 0);
        assert_eq!(value["focused_window"], 42);
        assert_eq!(value["outputs"][0]["name"], "eDP-1");
        assert_eq!(value["outputs"][0]["workspaces"][0]["label"], "main");
        assert_eq!(value["outputs"][0]["workspaces"][0]["windows"][0]["id"], 42);
        assert_eq!(
            value["outputs"][0]["workspaces"][0]["windows"][0]["column"],
            2
        );
        assert_eq!(value["outputs"][0]["workspaces"][0]["windows"][0]["row"], 3);
        assert_eq!(
            value.as_object().unwrap().keys().collect::<Vec<_>>(),
            vec![
                "content_revision",
                "focused_window",
                "generation",
                "outputs"
            ]
        );
    }

    #[test]
    fn snapshot_filter_rejects_unknown_output() {
        let snapshot = protocol_snapshot();
        assert_eq!(
            snapshot_response(&snapshot, Some("missing")),
            "error: unknown output\n"
        );
        let value: serde_json::Value =
            serde_json::from_str(&snapshot_response(&snapshot, Some("eDP-1"))).unwrap();
        assert_eq!(value["outputs"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn status_response_reports_niri_health_additively() {
        let mut state = DaemonState::new(protocol_snapshot());
        state
            .niri_health
            .apply(niri::NiriHealthUpdate::EventDisconnected(
                "stream lost".into(),
            ));
        state
            .niri_health
            .apply(niri::NiriHealthUpdate::ActionFailed("focus failed".into()));
        let value: serde_json::Value =
            serde_json::from_str(&state.status_response(true, None, 0)).unwrap();

        assert_eq!(value["visible"], false);
        assert_eq!(value["mode"], "hidden");
        assert_eq!(value["cursor_restore"], true);
        assert_eq!(value["niri"]["event_stream_connected"], false);
        assert_eq!(value["niri"]["last_event_error"], "stream lost");
        assert_eq!(value["niri"]["last_action_error"], "focus failed");

        // The dock discovers the mirror through status; without this it would
        // have to keep forking a process every tick.
        assert!(
            value.get("snapshot_mirror").is_some(),
            "status must publish where the snapshot mirror lives"
        );
    }

    #[test]
    fn status_response_reports_gamepad_mode() {
        let state = DaemonState::new(protocol_snapshot());
        let value: serde_json::Value = serde_json::from_str(&state.status_response(
            true,
            Some(GamepadStatus {
                mode: GamepadMode::Navi,
                preset: crate::config::GamepadPreset::Auto,
                open_combo: true,
                devices: 1,
                connected: vec![gamepad::GamepadDeviceStatus {
                    path: "/dev/input/event10".into(),
                    name: "Flydigi VADER4".into(),
                    preset: crate::config::GamepadPreset::Xbox,
                    vendor: 0x37d7,
                    product: 0x2401,
                }],
                live: vec![gamepad::GamepadDeviceLive {
                    path: "/dev/input/event10".into(),
                    buttons: [evdev::KeyCode::BTN_SOUTH.0].into_iter().collect(),
                    axes: [(evdev::AbsoluteAxisCode::ABS_Z.0, 0.5)]
                        .into_iter()
                        .collect(),
                }],
                discovery: None,
            }),
            0,
        ))
        .unwrap();

        assert_eq!(value["gamepad"]["enabled"], true);
        assert_eq!(value["gamepad"]["mode"], "navi");
        assert_eq!(value["gamepad"]["preset"], "auto");
        assert_eq!(value["gamepad"]["open_combo"], true);
        assert_eq!(value["gamepad"]["devices"], 1);
        assert_eq!(value["gamepad"]["connected"][0]["name"], "Flydigi VADER4");
        assert_eq!(value["gamepad"]["connected"][0]["vendor"], 0x37d7);
        assert_eq!(value["gamepad"]["connected"][0]["product"], 0x2401);
        assert_eq!(value["gamepad"]["live"][0]["buttons"][0], "BTN_SOUTH");
        assert_eq!(value["gamepad"]["live"][0]["axes"]["ABS_Z"], 0.5);
    }

    /// The retired `json!` builder, kept verbatim as the reference for the
    /// wire contract. `snapshot_json` must stay value-identical to it.
    fn legacy_snapshot_json(snapshot: &Snapshot, output_filter: Option<&str>) -> String {
        let outputs = snapshot
            .outputs
            .values()
            .filter(|output| output_filter.is_none_or(|name| output.name == name))
            .map(|output| {
                let workspaces = output
                    .workspaces
                    .iter()
                    .map(|workspace| {
                        let windows = workspace
                            .columns
                            .iter()
                            .flat_map(|(column, rows)| {
                                rows.iter().map(move |(row, window)| {
                                    serde_json::json!({
                                        "id": window.id,
                                        "workspace_id": window.workspace_id,
                                        "app_id": window.app_id,
                                        "title": window.title,
                                        "focused": window.focused,
                                        "urgent": window.urgent,
                                        "floating": false,
                                        "column": column,
                                        "row": row,
                                        "tile_width": window.tile_width,
                                        "tile_height": window.tile_height,
                                        "x": window.x,
                                        "y": window.y,
                                    })
                                })
                            })
                            .chain(workspace.floating.iter().map(|window| {
                                serde_json::json!({
                                    "id": window.id,
                                    "workspace_id": window.workspace_id,
                                    "app_id": window.app_id,
                                    "title": window.title,
                                    "focused": window.focused,
                                    "urgent": window.urgent,
                                    "floating": true,
                                    "column": null,
                                    "row": null,
                                    "tile_width": window.tile_width,
                                    "tile_height": window.tile_height,
                                    "x": window.x,
                                    "y": window.y,
                                })
                            }))
                            .collect::<Vec<_>>();
                        serde_json::json!({
                            "id": workspace.id,
                            "index": workspace.index,
                            "name": workspace.name,
                            "label": workspace.label(),
                            "active": workspace.active,
                            "focused": workspace.focused,
                            "urgent": workspace.urgent,
                            "active_window": workspace.active_window,
                            "windows": windows,
                        })
                    })
                    .collect::<Vec<_>>();
                serde_json::json!({
                    "name": output.name,
                    "x": output.x,
                    "y": output.y,
                    "width": output.width,
                    "height": output.height,
                    "workspaces": workspaces,
                })
            })
            .collect::<Vec<_>>();

        serde_json::json!({
            "generation": snapshot.generation,
            "content_revision": snapshot.content_revision,
            "focused_window": snapshot.focused_window,
            "outputs": outputs,
        })
        .to_string()
    }

    /// A snapshot with multiple outputs, tiled rows, floating windows, and
    /// null fields (unnamed workspace, no active window, absent x/y).
    fn mixed_snapshot(focused_window: Option<u64>) -> Snapshot {
        let tiled = |id: u64, column: usize, row: usize| WindowModel {
            id,
            workspace_id: 10,
            app_id: format!("app{id}"),
            title: format!("window {id}"),
            focused: focused_window == Some(id),
            urgent: id == 3,
            floating: false,
            column: Some(column),
            tile_width: 640.0,
            tile_height: 480.0,
            x: Some(column as f64 * 100.0),
            y: Some(row as f64 * 50.0),
        };
        let floating = |id: u64, workspace_id: u64, x: Option<f64>, y: Option<f64>| WindowModel {
            id,
            workspace_id,
            app_id: format!("app{id}"),
            title: format!("floating {id}"),
            focused: focused_window == Some(id),
            urgent: false,
            floating: true,
            column: None,
            tile_width: 0.0,
            tile_height: 0.0,
            x,
            y,
        };
        let mut columns = BTreeMap::new();
        columns.insert(0, BTreeMap::from([(0, tiled(1, 0, 0))]));
        columns.insert(
            2,
            BTreeMap::from([(0, tiled(2, 2, 0)), (1, tiled(3, 2, 1))]),
        );

        Snapshot {
            outputs: BTreeMap::from([
                (
                    "DP-1".into(),
                    OutputModel {
                        name: "DP-1".into(),
                        x: -1920,
                        y: 0,
                        width: 1920,
                        height: 1080,
                        workspaces: vec![
                            WorkspaceModel {
                                id: 10,
                                index: 1,
                                name: Some("main".into()),
                                active: true,
                                focused: true,
                                urgent: false,
                                active_window: Some(2),
                                columns,
                                floating: vec![floating(4, 10, Some(12.5), Some(34.0))],
                            },
                            WorkspaceModel {
                                id: 11,
                                index: 2,
                                name: None,
                                active: false,
                                focused: false,
                                urgent: true,
                                active_window: None,
                                columns: BTreeMap::new(),
                                floating: Vec::new(),
                            },
                        ],
                    },
                ),
                (
                    "HDMI-A-1".into(),
                    OutputModel {
                        name: "HDMI-A-1".into(),
                        x: 0,
                        y: 0,
                        width: 2560,
                        height: 1440,
                        workspaces: vec![WorkspaceModel {
                            id: 20,
                            index: 1,
                            name: Some("side".into()),
                            active: true,
                            focused: false,
                            urgent: false,
                            active_window: None,
                            columns: BTreeMap::new(),
                            floating: vec![floating(5, 20, None, None)],
                        }],
                    },
                ),
            ]),
            focused_window,
            overview_open: true,
            generation: 12,
            content_revision: 3,
        }
    }

    #[test]
    fn snapshot_json_matches_the_retired_json_builder() {
        for focused in [Some(2u64), None] {
            let snapshot = mixed_snapshot(focused);
            for filter in [None, Some("DP-1"), Some("HDMI-A-1")] {
                let legacy: serde_json::Value =
                    serde_json::from_str(&legacy_snapshot_json(&snapshot, filter)).unwrap();
                let wire: serde_json::Value =
                    serde_json::from_str(&snapshot_json(&snapshot, filter)).unwrap();
                assert_eq!(wire, legacy, "filter {filter:?}, focused {focused:?}");
            }
        }
    }
}
