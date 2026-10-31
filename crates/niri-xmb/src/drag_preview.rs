//! Live drag preview for the popup.
//!
//! While a window is dragged, the drop planner answers "what would a release
//! here do?" for the target under the pointer. The popup draws that answer
//! before the button comes up: the layout shows the planned result, with the
//! dragged window parked in its destination slot. Releasing commits exactly
//! the plan that was shown, because both paths call `plan_drop` with the same
//! request.

use crate::drop_plan::{
    DropPlanError, DropProjection, DropRequest, DropTarget, ProjectedWorkspace, ProjectionLimit,
    plan_drop,
};
use crate::model::{Snapshot, WindowModel};
use std::collections::{BTreeMap, HashMap};

/// What a release at the current pointer position would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewOutcome {
    /// A move the planner can project exactly.
    Move(Vec<ProjectedWorkspace>),
    /// The window would end up where it already is.
    Unchanged,
    /// Valid, but the result needs live validation, so no layout is shown.
    Join,
    /// The release creates a workspace at the requested position. The renderer
    /// shows the gap; the new workspace has no id until Niri creates it.
    Insert,
    /// The planner refuses this target.
    Invalid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DragPreview {
    /// What the pointer was over. A release commits this target, not whatever
    /// the layout has slid under the pointer since: the user releases on what
    /// they saw.
    pub target: DropTarget,
    pub allow_column_join: bool,
    /// Workspace the release would land on.
    pub target_workspace: Option<u64>,
    pub outcome: PreviewOutcome,
}

impl DragPreview {
    pub fn invalid(&self) -> bool {
        self.outcome == PreviewOutcome::Invalid
    }

    /// The snapshot the popup draws while this preview is live.
    pub fn projected(&self, snapshot: &Snapshot) -> Option<Snapshot> {
        match &self.outcome {
            PreviewOutcome::Move(projection) => Some(project(snapshot, projection)),
            _ => None,
        }
    }
}

fn target_workspace(target: &DropTarget) -> Option<u64> {
    match target {
        DropTarget::Panel => None,
        DropTarget::Workspace { workspace_id }
        | DropTarget::Canvas { workspace_id, .. }
        | DropTarget::Window { workspace_id, .. } => Some(*workspace_id),
        DropTarget::WorkspaceInsert { .. } => None,
    }
}

/// Resolve the preview for the pointer's current target.
///
/// `previous` is the preview already on screen. A target over the dragged
/// window's own slot keeps it: the projected layout parks that window under
/// the pointer, so re-planning there would flip the gap back and forth.
/// Returns `None` where a release cancels: off any workspace, or on the
/// panel chrome.
pub fn preview_for(
    snapshot: &Snapshot,
    request: DropRequest,
    previous: Option<&DragPreview>,
) -> Option<DragPreview> {
    if matches!(request.target, DropTarget::Panel) {
        return None;
    }
    if let DropTarget::Window { window_id, .. } = request.target
        && window_id == request.source_window_id
        && let Some(previous) = previous
    {
        return Some(previous.clone());
    }
    let target_workspace = target_workspace(&request.target);
    let allow_column_join = request.policy.allow_column_join;
    let target = request.target.clone();
    let outcome = match plan_drop(snapshot, request) {
        Ok(plan) => match plan.projection {
            DropProjection::Exact(projection) => PreviewOutcome::Move(projection),
            DropProjection::Unsupported(ProjectionLimit::NewWorkspaceNeedsLiveValidation) => {
                PreviewOutcome::Insert
            }
            DropProjection::Unsupported(_) => PreviewOutcome::Join,
        },
        Err(error) if error.is_noop() => PreviewOutcome::Unchanged,
        Err(DropPlanError::PanelTarget) => return None,
        Err(_) => PreviewOutcome::Invalid,
    };
    Some(DragPreview {
        target,
        allow_column_join,
        target_workspace,
        outcome,
    })
}

/// Rebuild the workspaces the plan touches. Everything else is shared as is.
fn project(snapshot: &Snapshot, projection: &[ProjectedWorkspace]) -> Snapshot {
    let windows: HashMap<u64, &WindowModel> = snapshot
        .outputs
        .values()
        .flat_map(|output| output.workspaces.iter())
        .flat_map(|workspace| workspace.windows())
        .map(|window| (window.id, window))
        .collect();
    let mut projected = snapshot.clone();
    for output in projected.outputs.values_mut() {
        for workspace in &mut output.workspaces {
            let Some(planned) = projection
                .iter()
                .find(|planned| planned.workspace_id == workspace.id)
            else {
                continue;
            };
            let place = |id: &u64, floating: bool| {
                windows.get(id).map(|window| {
                    let mut window = (*window).clone();
                    window.workspace_id = workspace.id;
                    window.floating = floating;
                    window
                })
            };
            workspace.columns = planned
                .columns
                .iter()
                .map(|column| {
                    column
                        .iter()
                        .filter_map(|id| place(id, false))
                        .enumerate()
                        .map(|(row, window)| (row + 1, window))
                        .collect::<BTreeMap<_, _>>()
                })
                .filter(|column| !column.is_empty())
                .enumerate()
                .map(|(column, rows)| (column + 1, rows))
                .collect();
            workspace.floating = planned
                .floating
                .iter()
                .filter_map(|id| place(id, true))
                .collect();
            // The popup parks the active window on the focal column. One that
            // left this workspace falls back to the first window left.
            let active_survives = workspace
                .active_window
                .is_some_and(|id| workspace.windows().any(|window| window.id == id));
            if !active_survives {
                let first = workspace.windows().next().map(|window| window.id);
                workspace.active_window = first;
            }
        }
    }
    projected
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drop_plan::DropPolicy;
    use crate::model::{OutputModel, WorkspaceModel};

    fn window(id: u64, workspace_id: u64, column: usize) -> WindowModel {
        WindowModel {
            id,
            workspace_id,
            app_id: format!("app-{id}"),
            title: String::new(),
            focused: false,
            urgent: false,
            floating: false,
            column: Some(column),
            tile_width: 400.0,
            tile_height: 300.0,
            x: None,
            y: None,
        }
    }

    fn workspace(id: u64, ids: &[u64]) -> WorkspaceModel {
        WorkspaceModel {
            id,
            index: id as u8,
            name: None,
            active: id == 1,
            focused: id == 1,
            urgent: false,
            active_window: ids.first().copied(),
            columns: ids
                .iter()
                .enumerate()
                .map(|(index, window_id)| {
                    (
                        index + 1,
                        BTreeMap::from([(1, window(*window_id, id, index + 1))]),
                    )
                })
                .collect(),
            floating: Vec::new(),
        }
    }

    /// Workspace 1 holds windows 11, 12, 13; workspace 2 holds 21.
    fn snapshot() -> Snapshot {
        Snapshot {
            outputs: BTreeMap::from([(
                "left".into(),
                OutputModel {
                    name: "left".into(),
                    x: 0,
                    y: 0,
                    width: 1600,
                    height: 900,
                    workspaces: vec![workspace(1, &[11, 12, 13]), workspace(2, &[21])],
                },
            )]),
            focused_window: Some(11),
            overview_open: false,
            generation: 1,
            content_revision: 0,
        }
    }

    fn request(source_window_id: u64, target: DropTarget) -> DropRequest {
        DropRequest {
            source_window_id,
            target,
            policy: DropPolicy {
                allow_column_join: false,
                empty_drop_floats: false,
                floating_drop_tiles: true,
                focus_after_drop: false,
            },
            preserved_focus: None,
            restore_cursor: None,
        }
    }

    fn beside(workspace_id: u64, window_id: u64, fraction: f32) -> DropTarget {
        DropTarget::Window {
            workspace_id,
            window_id,
            fraction,
            canvas_point: None,
        }
    }

    fn order(snapshot: &Snapshot, workspace_id: u64) -> Vec<u64> {
        snapshot
            .workspace(workspace_id)
            .unwrap()
            .windows()
            .map(|window| window.id)
            .collect()
    }

    #[test]
    fn a_move_projects_the_layout_a_release_would_produce() {
        let snapshot = snapshot();
        let preview = preview_for(&snapshot, request(11, beside(1, 13, 0.9)), None).unwrap();
        assert_eq!(preview.target_workspace, Some(1));
        assert_eq!(
            preview.target,
            beside(1, 13, 0.9),
            "a release commits this target"
        );
        let projected = preview.projected(&snapshot).expect("an exact projection");
        assert_eq!(order(&projected, 1), vec![12, 13, 11]);
        assert_eq!(
            order(&snapshot, 1),
            vec![11, 12, 13],
            "the input is untouched"
        );
    }

    #[test]
    fn a_cross_workspace_move_updates_both_rows_and_their_anchors() {
        let snapshot = snapshot();
        let preview = preview_for(&snapshot, request(11, beside(2, 21, 0.1)), None).unwrap();
        let projected = preview.projected(&snapshot).unwrap();
        assert_eq!(order(&projected, 1), vec![12, 13]);
        assert_eq!(order(&projected, 2), vec![11, 21]);
        assert_eq!(
            projected.workspace(1).unwrap().active_window,
            Some(12),
            "a row that lost its active window re-anchors on one it still has"
        );
        let moved = projected.workspace(2).unwrap().windows().next().unwrap();
        assert_eq!(moved.workspace_id, 2);
    }

    #[test]
    fn dropping_in_place_shows_no_change() {
        let snapshot = snapshot();
        let preview = preview_for(&snapshot, request(12, beside(1, 11, 0.9)), None).unwrap();
        assert_eq!(preview.outcome, PreviewOutcome::Unchanged);
        assert!(preview.projected(&snapshot).is_none());
        assert!(!preview.invalid());
    }

    #[test]
    fn a_target_the_planner_refuses_is_marked_invalid() {
        let snapshot = snapshot();
        let preview = preview_for(&snapshot, request(11, beside(1, 99, 0.5)), None).unwrap();
        assert!(preview.invalid());
        let preview = preview_for(
            &snapshot,
            request(11, DropTarget::Workspace { workspace_id: 77 }),
            None,
        )
        .unwrap();
        assert!(preview.invalid());
    }

    #[test]
    fn panel_chrome_cancels_instead_of_flagging_an_error() {
        let snapshot = snapshot();
        assert_eq!(
            preview_for(&snapshot, request(11, DropTarget::Panel), None),
            None
        );
    }

    #[test]
    fn hovering_the_parked_window_keeps_the_open_gap() {
        let snapshot = snapshot();
        let shown = preview_for(&snapshot, request(11, beside(1, 13, 0.9)), None).unwrap();
        // The projected layout parks the dragged window under the pointer.
        // Re-planning on it would be a self-drop and close the gap.
        let again = preview_for(&snapshot, request(11, beside(1, 11, 0.5)), Some(&shown)).unwrap();
        assert_eq!(again, shown);
        // Without a gap on screen, a self-drop is simply no change.
        let first = preview_for(&snapshot, request(11, beside(1, 11, 0.5)), None).unwrap();
        assert_eq!(first.outcome, PreviewOutcome::Unchanged);
    }
}
