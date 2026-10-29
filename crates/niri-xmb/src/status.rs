//! Status and snapshot JSON for the control socket and stream subscribers.

use super::*;

fn snapshot_json(snapshot: &Snapshot, output_filter: Option<&str>) -> String {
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
    use crate::tests::protocol_snapshot;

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
}
