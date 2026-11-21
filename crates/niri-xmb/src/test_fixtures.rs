//! Shared deterministic test fixtures for daemon unit and simulation tests.

use crate::model::{OutputModel, Snapshot, WindowModel, WorkspaceModel};
use std::collections::BTreeMap;

pub(crate) fn protocol_snapshot() -> Snapshot {
    let window = WindowModel {
        id: 42,
        workspace_id: 7,
        app_id: "org.example.App".into(),
        title: "Example".into(),
        focused: true,
        urgent: false,
        floating: false,
        column: Some(2),
        tile_width: 800.0,
        tile_height: 600.0,
        x: Some(10.0),
        y: Some(20.0),
    };
    Snapshot {
        outputs: BTreeMap::from([(
            "eDP-1".into(),
            OutputModel {
                name: "eDP-1".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                workspaces: vec![WorkspaceModel {
                    id: 7,
                    index: 1,
                    name: Some("main".into()),
                    active: true,
                    focused: true,
                    urgent: false,
                    active_window: Some(42),
                    columns: BTreeMap::from([(2, BTreeMap::from([(3, window)]))]),
                    floating: Vec::new(),
                }],
            },
        )]),
        focused_window: Some(42),
        overview_open: false,
        generation: 9,
        content_revision: 0,
    }
}

pub(crate) fn window(id: u64, column: usize) -> WindowModel {
    WindowModel {
        id,
        workspace_id: 0,
        app_id: "app".into(),
        title: String::new(),
        focused: false,
        urgent: false,
        floating: false,
        column: Some(column),
        tile_width: 100.0,
        tile_height: 100.0,
        x: None,
        y: None,
    }
}

/// `active` is the index of the window Niri would focus on this workspace.
pub(crate) fn workspace(id: u64, count: usize, active: usize) -> WorkspaceModel {
    let mut columns: BTreeMap<usize, BTreeMap<usize, WindowModel>> = BTreeMap::new();
    for index in 0..count {
        let mut item = window(id * 100 + index as u64, index);
        item.workspace_id = id;
        columns.entry(index).or_default().insert(0, item);
    }
    WorkspaceModel {
        id,
        index: id as u8,
        name: None,
        active: id == 1,
        focused: id == 1,
        urgent: false,
        active_window: (count > 0).then_some(id * 100 + active as u64),
        columns,
        floating: Vec::new(),
    }
}

pub(crate) fn snapshot() -> Snapshot {
    let mut outputs = BTreeMap::new();
    outputs.insert(
        "DP-1".to_string(),
        OutputModel {
            name: "DP-1".into(),
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
            // Each workspace's active window sits at a different index.
            workspaces: vec![workspace(1, 4, 2), workspace(2, 3, 1), workspace(3, 5, 4)],
        },
    );
    Snapshot {
        outputs,
        focused_window: None,
        overview_open: false,
        generation: 1,
        content_revision: 0,
    }
}
