//! One serde definition for the snapshot JSON contract.
//!
//! The daemon serializes [`SnapshotJson`] in `snapshot_json`; the config
//! studio's preview deserializes the same type through
//! [`crate::preview::snapshot_from_json`]. Defining the wire format once keeps
//! the producer and the consumer from drifting apart.
//!
//! The JSON shape is documented by the field names: an object with
//! `generation`, `content_revision`, `focused_window`, and `outputs`, where
//! each output carries positioned workspaces and each workspace carries its
//! tiled and floating windows.

use crate::model::{OutputModel, Snapshot, WindowModel, WorkspaceModel};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Top-level `snapshot` response frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotJson {
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub content_revision: u64,
    pub focused_window: Option<u64>,
    pub outputs: Vec<OutputJson>,
}

/// One logical output in a snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputJson {
    pub name: String,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default)]
    pub width: i32,
    #[serde(default)]
    pub height: i32,
    #[serde(default)]
    pub workspaces: Vec<WorkspaceJson>,
}

/// One workspace on an output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceJson {
    pub id: u64,
    #[serde(default)]
    pub index: u8,
    pub name: Option<String>,
    /// Display label, derived from the name (or the index when unnamed).
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub focused: bool,
    #[serde(default)]
    pub urgent: bool,
    pub active_window: Option<u64>,
    #[serde(default)]
    pub windows: Vec<WindowJson>,
}

/// One window, tiled or floating.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowJson {
    pub id: u64,
    /// Falls back to the containing workspace when absent.
    pub workspace_id: Option<u64>,
    #[serde(default)]
    pub app_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub focused: bool,
    #[serde(default)]
    pub urgent: bool,
    #[serde(default)]
    pub floating: bool,
    /// `None` for floating windows.
    pub column: Option<usize>,
    /// `None` for floating windows.
    pub row: Option<usize>,
    #[serde(default)]
    pub tile_width: f64,
    #[serde(default)]
    pub tile_height: f64,
    pub x: Option<f64>,
    pub y: Option<f64>,
}

impl SnapshotJson {
    /// Project a snapshot onto the wire format, optionally keeping only one
    /// output by name.
    pub fn from_snapshot(snapshot: &Snapshot, output_filter: Option<&str>) -> Self {
        Self {
            generation: snapshot.generation,
            content_revision: snapshot.content_revision,
            focused_window: snapshot.focused_window,
            outputs: snapshot
                .outputs
                .values()
                .filter(|output| output_filter.is_none_or(|name| output.name == name))
                .map(OutputJson::from_model)
                .collect(),
        }
    }

    /// Rebuild a snapshot from the wire format. `overview_open` is not part of
    /// the contract and always starts closed.
    pub fn to_snapshot(&self) -> Snapshot {
        let mut outputs = BTreeMap::new();
        for output in &self.outputs {
            let mut model = OutputModel {
                name: output.name.clone(),
                x: output.x,
                y: output.y,
                width: output.width,
                height: output.height,
                workspaces: Vec::new(),
            };
            for workspace in &output.workspaces {
                let mut model_workspace = WorkspaceModel {
                    id: workspace.id,
                    index: workspace.index,
                    name: workspace.name.clone(),
                    active: workspace.active,
                    focused: workspace.focused,
                    urgent: workspace.urgent,
                    active_window: workspace.active_window,
                    columns: BTreeMap::new(),
                    floating: Vec::new(),
                };
                for window in &workspace.windows {
                    let row = window.row.unwrap_or(0);
                    let window = window.to_model(workspace.id);
                    if window.floating {
                        model_workspace.floating.push(window);
                    } else {
                        model_workspace
                            .columns
                            .entry(window.column.unwrap_or(0))
                            .or_default()
                            .insert(row, window);
                    }
                }
                model.workspaces.push(model_workspace);
            }
            outputs.insert(output.name.clone(), model);
        }
        Snapshot {
            outputs,
            focused_window: self.focused_window,
            overview_open: false,
            generation: self.generation,
            content_revision: self.content_revision,
        }
    }
}

impl OutputJson {
    fn from_model(output: &OutputModel) -> Self {
        Self {
            name: output.name.clone(),
            x: output.x,
            y: output.y,
            width: output.width,
            height: output.height,
            workspaces: output
                .workspaces
                .iter()
                .map(WorkspaceJson::from_model)
                .collect(),
        }
    }
}

impl WorkspaceJson {
    fn from_model(workspace: &WorkspaceModel) -> Self {
        let tiled_count: usize = workspace.columns.values().map(BTreeMap::len).sum();
        let mut windows = Vec::with_capacity(tiled_count + workspace.floating.len());
        for (column, rows) in &workspace.columns {
            for (row, window) in rows {
                windows.push(WindowJson::from_model(window, Some(*column), Some(*row)));
            }
        }
        for window in &workspace.floating {
            windows.push(WindowJson::from_model(window, None, None));
        }
        Self {
            id: workspace.id,
            index: workspace.index,
            name: workspace.name.clone(),
            label: workspace.label(),
            active: workspace.active,
            focused: workspace.focused,
            urgent: workspace.urgent,
            active_window: workspace.active_window,
            windows,
        }
    }
}

/// Serialize a [`Snapshot`] directly to the wire JSON format without cloning
/// strings or intermediate collections.
pub fn snapshot_to_json(snapshot: &Snapshot, output_filter: Option<&str>) -> String {
    #[derive(Serialize)]
    struct SnapshotRef<'a> {
        generation: u64,
        content_revision: u64,
        focused_window: Option<u64>,
        outputs: OutputsRef<'a>,
    }

    struct OutputsRef<'a> {
        outputs: &'a BTreeMap<String, OutputModel>,
        filter: Option<&'a str>,
    }

    impl Serialize for OutputsRef<'_> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeSeq;
            let mut seq = serializer.serialize_seq(None)?;
            for output in self.outputs.values() {
                if self.filter.is_none_or(|name| output.name == name) {
                    seq.serialize_element(&OutputRef(output))?;
                }
            }
            seq.end()
        }
    }

    struct OutputRef<'a>(&'a OutputModel);

    impl Serialize for OutputRef<'_> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            #[derive(Serialize)]
            struct Inner<'a> {
                name: &'a str,
                x: i32,
                y: i32,
                width: i32,
                height: i32,
                workspaces: WorkspacesRef<'a>,
            }
            Inner {
                name: &self.0.name,
                x: self.0.x,
                y: self.0.y,
                width: self.0.width,
                height: self.0.height,
                workspaces: WorkspacesRef(&self.0.workspaces),
            }
            .serialize(serializer)
        }
    }

    struct WorkspacesRef<'a>(&'a [WorkspaceModel]);

    impl Serialize for WorkspacesRef<'_> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeSeq;
            let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
            for workspace in self.0 {
                seq.serialize_element(&WorkspaceRef(workspace))?;
            }
            seq.end()
        }
    }

    struct WorkspaceRef<'a>(&'a WorkspaceModel);

    impl Serialize for WorkspaceRef<'_> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            #[derive(Serialize)]
            struct Inner<'a> {
                id: u64,
                index: u8,
                name: Option<&'a str>,
                label: LabelRef<'a>,
                active: bool,
                focused: bool,
                urgent: bool,
                active_window: Option<u64>,
                windows: WindowsRef<'a>,
            }
            Inner {
                id: self.0.id,
                index: self.0.index,
                name: self.0.name.as_deref(),
                label: LabelRef {
                    name: self.0.name.as_deref(),
                    index: self.0.index,
                },
                active: self.0.active,
                focused: self.0.focused,
                urgent: self.0.urgent,
                active_window: self.0.active_window,
                windows: WindowsRef(self.0),
            }
            .serialize(serializer)
        }
    }

    struct LabelRef<'a> {
        name: Option<&'a str>,
        index: u8,
    }

    impl Serialize for LabelRef<'_> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            if let Some(name) = self.name {
                serializer.serialize_str(name)
            } else {
                let mut buf = [0u8; 3];
                let mut n = self.index;
                let mut i = buf.len();
                loop {
                    i -= 1;
                    buf[i] = b'0' + (n % 10);
                    n /= 10;
                    if n == 0 {
                        break;
                    }
                }
                // SAFETY: `buf[i..]` contains only ASCII digits.
                let text = unsafe { std::str::from_utf8_unchecked(&buf[i..]) };
                serializer.serialize_str(text)
            }
        }
    }

    struct WindowsRef<'a>(&'a WorkspaceModel);

    impl Serialize for WindowsRef<'_> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeSeq;
            let len =
                self.0.columns.values().map(BTreeMap::len).sum::<usize>() + self.0.floating.len();
            let mut seq = serializer.serialize_seq(Some(len))?;
            for (column, rows) in &self.0.columns {
                for (row, window) in rows {
                    seq.serialize_element(&WindowRef::new(window, Some(*column), Some(*row)))?;
                }
            }
            for window in &self.0.floating {
                seq.serialize_element(&WindowRef::new(window, None, None))?;
            }
            seq.end()
        }
    }

    #[derive(Serialize)]
    struct WindowRef<'a> {
        id: u64,
        workspace_id: Option<u64>,
        app_id: &'a str,
        title: &'a str,
        focused: bool,
        urgent: bool,
        floating: bool,
        column: Option<usize>,
        row: Option<usize>,
        tile_width: f64,
        tile_height: f64,
        x: Option<f64>,
        y: Option<f64>,
    }

    impl<'a> WindowRef<'a> {
        fn new(window: &'a WindowModel, column: Option<usize>, row: Option<usize>) -> Self {
            Self {
                id: window.id,
                workspace_id: Some(window.workspace_id),
                app_id: &window.app_id,
                title: &window.title,
                focused: window.focused,
                urgent: window.urgent,
                floating: column.is_none(),
                column,
                row,
                tile_width: window.tile_width,
                tile_height: window.tile_height,
                x: window.x,
                y: window.y,
            }
        }
    }

    let wire = SnapshotRef {
        generation: snapshot.generation,
        content_revision: snapshot.content_revision,
        focused_window: snapshot.focused_window,
        outputs: OutputsRef {
            outputs: &snapshot.outputs,
            filter: output_filter,
        },
    };
    serde_json::to_string(&wire).expect("snapshot JSON is serializable")
}

impl WindowJson {
    fn from_model(window: &WindowModel, column: Option<usize>, row: Option<usize>) -> Self {
        Self {
            id: window.id,
            workspace_id: Some(window.workspace_id),
            app_id: window.app_id.clone(),
            title: window.title.clone(),
            focused: window.focused,
            urgent: window.urgent,
            // The map slot decides tiling; a floating window has no slot.
            floating: column.is_none(),
            column,
            row,
            tile_width: window.tile_width,
            tile_height: window.tile_height,
            x: window.x,
            y: window.y,
        }
    }

    fn to_model(&self, workspace_id: u64) -> WindowModel {
        WindowModel {
            id: self.id,
            workspace_id: self.workspace_id.unwrap_or(workspace_id),
            app_id: self.app_id.clone(),
            title: self.title.clone(),
            focused: self.focused,
            urgent: self.urgent,
            floating: self.floating,
            column: self.column,
            tile_width: self.tile_width,
            tile_height: self.tile_height,
            x: self.x,
            y: self.y,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, workspace_id: u64, floating: bool) -> WindowModel {
        WindowModel {
            id,
            workspace_id,
            app_id: format!("app{id}"),
            title: format!("window {id}"),
            focused: id == 2,
            urgent: id == 3,
            floating,
            column: None,
            tile_width: if floating { 0.0 } else { 640.0 },
            tile_height: if floating { 0.0 } else { 480.0 },
            x: floating.then_some(12.5),
            y: floating.then_some(34.0),
        }
    }

    /// Snapshot fields the wire format carries must survive a full
    /// serialize/parse round trip, including nulls, multiple outputs, tiled
    /// rows, and floating windows.
    #[test]
    fn snapshot_round_trips_through_the_wire_format() {
        let tiled = |id: u64, column: usize| {
            let mut window = window(id, 10, false);
            window.column = Some(column);
            window
        };
        let mut columns = BTreeMap::new();
        columns.insert(0, BTreeMap::from([(0, tiled(1, 0))]));
        columns.insert(1, BTreeMap::from([(0, tiled(2, 1)), (1, tiled(3, 1))]));
        let snapshot = Snapshot {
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
                                floating: vec![window(4, 10, true)],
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
                        workspaces: Vec::new(),
                    },
                ),
            ]),
            focused_window: Some(2),
            overview_open: false,
            generation: 41,
            content_revision: 7,
        };

        let json = serde_json::to_string(&SnapshotJson::from_snapshot(&snapshot, None)).unwrap();
        assert_eq!(snapshot_to_json(&snapshot, None), json);
        assert_eq!(
            snapshot_to_json(&snapshot, Some("DP-1")),
            serde_json::to_string(&SnapshotJson::from_snapshot(&snapshot, Some("DP-1"))).unwrap()
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        let from_wire = SnapshotJson::deserialize(&parsed).unwrap().to_snapshot();
        assert_eq!(from_wire, snapshot);

        let via_preview = crate::preview::snapshot_from_json(&parsed).unwrap();
        assert_eq!(via_preview, snapshot);
    }
}
