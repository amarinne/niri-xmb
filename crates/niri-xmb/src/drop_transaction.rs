//! The drop transaction: submit, await the action result, then confirm it
//! against the event stream before answering the caller.
//!
//! A drop is answered by its transaction rather than by the control
//! socket, because "the action returned" and "Niri actually did it" are
//! different events and only the second is worth reporting as success.

use crate::drop_plan;
use crate::ipc;
use crate::model::Snapshot;
use crate::niri::{ActionStep, ActionTransactionResult, NiriRequest, RestorationStatus};
use std::time::{Duration, Instant};

/// Let events from a failed partial action sequence reach the canonical model.
pub(crate) const DROP_FAILURE_RECONCILE: Duration = Duration::from_millis(120);

#[derive(Default)]
pub(crate) struct DropTransactionState {
    next_request_id: u64,
    pending: Option<PendingDropTransaction>,
    /// Request whose action phase timed out locally while the worker may still
    /// be running; new drops are rejected until its worker result arrives.
    inflight_uncertain: Option<u64>,
    /// Wayland cursor restoration outcome that arrived before the matching
    /// worker transaction result.
    pending_cursor_restoration: Option<(u64, RestorationStatus)>,
    last: Option<CompletedDropTransaction>,
}

enum PendingPhase {
    Executing {
        submitted_at: Instant,
    },
    Confirming {
        result: ActionTransactionResult,
        result_at: Instant,
    },
    ReconcilingFailure {
        result: ActionTransactionResult,
        result_at: Instant,
    },
}

impl PendingPhase {
    fn action_result(&self) -> Option<&ActionTransactionResult> {
        match self {
            Self::Executing { .. } => None,
            Self::Confirming { result, .. } | Self::ReconcilingFailure { result, .. } => {
                Some(result)
            }
        }
    }

    fn action_result_mut(&mut self) -> Option<&mut ActionTransactionResult> {
        match self {
            Self::Executing { .. } => None,
            Self::Confirming { result, .. } | Self::ReconcilingFailure { result, .. } => {
                Some(result)
            }
        }
    }

    fn into_action_result(self) -> Option<ActionTransactionResult> {
        match self {
            Self::Executing { .. } => None,
            Self::Confirming { result, .. } | Self::ReconcilingFailure { result, .. } => {
                Some(result)
            }
        }
    }

    fn status_label(&self) -> &'static str {
        match self {
            Self::Executing { .. } => "executing",
            Self::Confirming { .. } | Self::ReconcilingFailure { .. } => "confirming",
        }
    }
}

struct PendingDropTransaction {
    request_id: u64,
    plan: drop_plan::DropPlan,
    phase: PendingPhase,
    reply: Option<crossbeam_channel::Sender<String>>,
    close_popup_on_confirm: bool,
    /// Whether the layout already satisfied the postcondition at submit. A
    /// match seen while the actions still run then proves nothing.
    satisfied_at_submit: bool,
    /// Generation of the first snapshot that showed the drop's result.
    matched_generation: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DropFinished {
    pub(crate) outcome: DropOutcome,
    pub(crate) close_popup_on_confirm: bool,
}

struct CompletedDropTransaction {
    request_id: u64,
    base_generation: u64,
    final_generation: u64,
    outcome: DropOutcome,
    action_result: Option<ActionTransactionResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DropOutcome {
    Confirmed,
    ActionFailed(String),
    ConfirmationTimedOut,
    /// The Niri actions did not come back inside their share of the
    /// budget. Distinct from ConfirmationTimedOut, which means the actions
    /// returned but the event stream never showed the result.
    ActionTimedOut,
    EventStreamUnavailable,
}

impl DropTransactionState {
    pub(crate) fn submit(
        &mut self,
        plan: drop_plan::DropPlan,
        snapshot: &Snapshot,
        reply: Option<crossbeam_channel::Sender<String>>,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
        now: Instant,
        close_popup_on_confirm: bool,
    ) -> std::result::Result<u64, &'static str> {
        if self.pending.is_some() {
            return Err("drop transaction already active");
        }
        if self.inflight_uncertain.is_some() {
            return Err("previous drop still settling");
        }
        if plan.base_generation != snapshot.generation {
            return Err("stale drop plan");
        }
        self.next_request_id = self.next_request_id.wrapping_add(1).max(1);
        let request_id = self.next_request_id;
        tracing::info!(
            request_id,
            source = plan.source_window_id,
            base_generation = plan.base_generation,
            postcondition = %plan.confirmation.describe(),
            "drop transaction submitted"
        );
        let command = plan.clone().into_command();
        niri_tx
            .send(NiriRequest {
                request_id: Some(request_id),
                deadline: Some(now + ipc::DROP_ACTION_BUDGET),
                command,
            })
            .map_err(|_| "Niri command worker unavailable")?;
        self.pending_cursor_restoration = None;
        self.pending = Some(PendingDropTransaction {
            request_id,
            satisfied_at_submit: plan.postcondition_matches(snapshot),
            matched_generation: None,
            plan,
            phase: PendingPhase::Executing { submitted_at: now },
            reply,
            close_popup_on_confirm,
        });
        Ok(request_id)
    }

    /// The panel session the pending drop was made in has ended.
    pub(crate) fn keep_popup_on_confirm(&mut self) {
        if let Some(pending) = &mut self.pending {
            pending.close_popup_on_confirm = false;
        }
    }

    /// Whether a drop is still waiting for Niri to confirm it.
    pub(crate) fn is_active(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn record_cursor_restoration(&mut self, request_id: u64, status: RestorationStatus) {
        if let Some(pending) = self.pending.as_mut()
            && pending.request_id == request_id
        {
            if let Some(result) = pending.phase.action_result_mut() {
                result.cursor_restoration = status;
            } else {
                self.pending_cursor_restoration = Some((request_id, status));
            }
            return;
        }
        if let Some(last) = self.last.as_mut()
            && last.request_id == request_id
        {
            if let Some(result) = last.action_result.as_mut() {
                result.cursor_restoration = status;
            } else {
                self.pending_cursor_restoration = Some((request_id, status));
            }
            return;
        }
        if self.inflight_uncertain == Some(request_id) {
            self.pending_cursor_restoration = Some((request_id, status));
        }
    }

    pub(crate) fn record_action_result(
        &mut self,
        mut result: ActionTransactionResult,
        now: Instant,
    ) {
        if self
            .pending_cursor_restoration
            .as_ref()
            .is_some_and(|(id, _)| *id == result.request_id)
            && let Some((_, status)) = self.pending_cursor_restoration.take()
        {
            result.cursor_restoration = status;
        }
        if self.inflight_uncertain == Some(result.request_id) {
            self.inflight_uncertain = None;
            tracing::info!(
                request_id = result.request_id,
                "late Niri transaction result settled after action timeout"
            );
            if let Some(last) = self.last.as_mut()
                && last.request_id == result.request_id
            {
                last.action_result = Some(result);
            }
            return;
        }
        let Some(pending) = self.pending.as_mut() else {
            tracing::warn!(
                request_id = result.request_id,
                "orphan Niri transaction result"
            );
            return;
        };
        if pending.request_id != result.request_id {
            tracing::warn!(
                expected = pending.request_id,
                received = result.request_id,
                "out-of-order Niri transaction result"
            );
            return;
        }
        let steps = result
            .completed_steps
            .iter()
            .map(|step| action_step_name(*step))
            .collect::<Vec<_>>()
            .join(",");
        pending.phase = if let Some(failure) = &result.failure {
            tracing::warn!(
                request_id = result.request_id,
                completed_steps = %steps,
                failed_step = action_step_name(failure.step),
                error = %failure.error,
                "drop action step failed"
            );
            PendingPhase::ReconcilingFailure {
                result,
                result_at: now,
            }
        } else {
            tracing::debug!(
                request_id = result.request_id,
                completed_steps = %steps,
                "drop action steps completed"
            );
            PendingPhase::Confirming {
                result,
                result_at: now,
            }
        };
    }

    /// Look for the drop's result in one snapshot from the event stream.
    ///
    /// Every snapshot must pass through here. Several can arrive between two
    /// [`Self::reconcile`] calls, and before the action result does, so the
    /// newest one alone can already show a later change.
    pub(crate) fn observe_snapshot(&mut self, snapshot: &Snapshot) {
        let Some(pending) = self.pending.as_mut() else {
            return;
        };
        let executing = matches!(pending.phase, PendingPhase::Executing { .. });
        if pending.matched_generation.is_none()
            && !(executing && pending.satisfied_at_submit)
            && snapshot.generation > pending.plan.base_generation
            && pending.plan.postcondition_matches(snapshot)
        {
            pending.matched_generation = Some(snapshot.generation);
        }
    }

    pub(crate) fn reconcile(
        &mut self,
        snapshot: &Snapshot,
        event_stream_connected: bool,
        now: Instant,
    ) -> Option<DropFinished> {
        self.observe_snapshot(snapshot);
        let pending = self.pending.as_ref()?;
        let outcome = match &pending.phase {
            PendingPhase::Executing { submitted_at } => (now.duration_since(*submitted_at)
                >= ipc::DROP_ACTION_BUDGET)
                .then_some(DropOutcome::ActionTimedOut),
            PendingPhase::ReconcilingFailure { result, result_at } => {
                (now.duration_since(*result_at) >= DROP_FAILURE_RECONCILE).then(|| {
                    let message = result
                        .failure
                        .as_ref()
                        .map(|failure| {
                            format!("{}: {}", action_step_name(failure.step), failure.error)
                        })
                        .unwrap_or_else(|| "action failed".to_string());
                    DropOutcome::ActionFailed(message)
                })
            }
            PendingPhase::Confirming { result_at, .. } => {
                if pending.matched_generation.is_some() {
                    Some(DropOutcome::Confirmed)
                } else if !event_stream_connected {
                    Some(DropOutcome::EventStreamUnavailable)
                } else if now.duration_since(*result_at) >= ipc::DROP_CONFIRM_TIMEOUT {
                    Some(DropOutcome::ConfirmationTimedOut)
                } else {
                    None
                }
            }
        };
        outcome.and_then(|outcome| self.finish(snapshot.generation, outcome))
    }

    fn finish(&mut self, final_generation: u64, outcome: DropOutcome) -> Option<DropFinished> {
        let mut pending = self.pending.take()?;
        let close_popup_on_confirm = pending.close_popup_on_confirm;
        if matches!(outcome, DropOutcome::ActionTimedOut) {
            self.inflight_uncertain = Some(pending.request_id);
        }
        tracing::info!(
            request_id = pending.request_id,
            base_generation = pending.plan.base_generation,
            final_generation,
            outcome = drop_outcome_name(&outcome),
            "drop transaction finished"
        );
        let response = match &outcome {
            DropOutcome::Confirmed => "ok\n".to_string(),
            DropOutcome::ActionFailed(error) => format!("error: drop action failed: {error}\n"),
            DropOutcome::ConfirmationTimedOut => "error: drop confirmation timeout\n".to_string(),
            DropOutcome::ActionTimedOut => "error: drop action timeout\n".to_string(),
            DropOutcome::EventStreamUnavailable => {
                "error: Niri event stream unavailable\n".to_string()
            }
        };
        if let Some(reply) = pending.reply.take() {
            let _ = reply.send(response);
        }
        let finished = DropFinished {
            outcome: outcome.clone(),
            close_popup_on_confirm,
        };
        self.last = Some(CompletedDropTransaction {
            request_id: pending.request_id,
            base_generation: pending.plan.base_generation,
            final_generation,
            outcome,
            action_result: pending.phase.into_action_result(),
        });
        Some(finished)
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        let pending = self.pending.as_ref()?;
        Some(match &pending.phase {
            PendingPhase::Executing { submitted_at } => *submitted_at + ipc::DROP_ACTION_BUDGET,
            PendingPhase::ReconcilingFailure { result_at, .. } => {
                *result_at + DROP_FAILURE_RECONCILE
            }
            PendingPhase::Confirming { result_at, .. } => *result_at + ipc::DROP_CONFIRM_TIMEOUT,
        })
    }

    pub(crate) fn status_json(&self) -> serde_json::Value {
        if let Some(pending) = &self.pending {
            let action_result = pending.phase.action_result();
            return serde_json::json!({
                "state": pending.phase.status_label(),
                "request_id": pending.request_id,
                "base_generation": pending.plan.base_generation,
                "completed_steps": action_result.map(|result| {
                    result.completed_steps.iter().map(|step| action_step_name(*step)).collect::<Vec<_>>()
                }).unwrap_or_default(),
                "failed_step": action_result.and_then(|result| result.failure.as_ref())
                    .map(|failure| action_step_name(failure.step)),
            });
        }
        if let Some(last) = &self.last {
            return serde_json::json!({
                "state": drop_outcome_name(&last.outcome),
                "request_id": last.request_id,
                "base_generation": last.base_generation,
                "final_generation": last.final_generation,
                "completed_steps": last.action_result.as_ref().map(|result| {
                    result.completed_steps.iter().map(|step| action_step_name(*step)).collect::<Vec<_>>()
                }).unwrap_or_default(),
                "failed_step": last.action_result.as_ref().and_then(|result| result.failure.as_ref())
                    .map(|failure| action_step_name(failure.step)),
                "focus_restoration": last.action_result.as_ref().map(|result| restoration_name(&result.focus_restoration)),
                "cursor_restoration": last.action_result.as_ref().map(|result| restoration_name(&result.cursor_restoration)),
            });
        }
        serde_json::json!({ "state": "idle" })
    }
}

fn action_step_name(step: ActionStep) -> &'static str {
    match step {
        ActionStep::FocusWindow => "focus-window",
        ActionStep::FocusWorkspace => "focus-workspace",
        ActionStep::DetachJoinedSource => "detach-joined-source",
        ActionStep::MoveToTiling => "move-to-tiling",
        ActionStep::MoveToFloating => "move-to-floating",
        ActionStep::MoveToWorkspace => "move-to-workspace",
        ActionStep::FocusMovedWindow => "focus-moved-window",
        ActionStep::MoveColumn => "move-column",
        ActionStep::MoveWorkspaceToIndex => "move-workspace-to-index",
        ActionStep::JoinLeft => "join-left",
        ActionStep::MoveFloatingWindow => "move-floating-window",
        ActionStep::RestoreFocus => "restore-focus",
        ActionStep::Navi => "navi",
    }
}

fn drop_outcome_name(outcome: &DropOutcome) -> &'static str {
    match outcome {
        DropOutcome::Confirmed => "confirmed",
        DropOutcome::ActionFailed(_) => "action_failed",
        DropOutcome::ConfirmationTimedOut => "confirmation_timeout",
        DropOutcome::ActionTimedOut => "action_timeout",
        DropOutcome::EventStreamUnavailable => "event_stream_unavailable",
    }
}

fn restoration_name(status: &RestorationStatus) -> &'static str {
    match status {
        RestorationStatus::NotRequested => "not_requested",
        RestorationStatus::Queued => "queued",
        RestorationStatus::Completed => "completed",
        RestorationStatus::Failed(_) => "failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) use crate::test_fixtures::protocol_snapshot;

    pub(super) fn transaction_plan(generation: u64) -> drop_plan::DropPlan {
        drop_plan::DropPlan {
            base_generation: generation,
            source_window_id: 42,
            source_workspace_id: 7,
            source_joined: false,
            destination: drop_plan::DropDestination::Tiled {
                workspace_id: 7,
                column: 1,
                join: None,
            },
            // A projection no live snapshot can ever satisfy: the workspace
            // does not exist and the expectation is non-empty. (An empty
            // expectation would be satisfied by absence, since Niri destroys
            // emptied workspaces.)
            projection: drop_plan::DropProjection::Exact(vec![drop_plan::ProjectedWorkspace {
                workspace_id: u64::MAX,
                columns: vec![vec![42]],
                floating: Vec::new(),
            }]),
            confirmation: drop_plan::DropConfirmation::ExactProjection,
            restore_focus: None,
            restore_cursor: None,
        }
    }

    fn confirmed_plan(generation: u64) -> drop_plan::DropPlan {
        let mut plan = transaction_plan(generation);
        // An empty exact projection is vacuously satisfied, so any snapshot
        // after a successful action confirms the transaction.
        plan.projection = drop_plan::DropProjection::Exact(Vec::new());
        plan
    }

    fn failed_result(request_id: u64) -> crate::niri::ActionTransactionResult {
        crate::niri::ActionTransactionResult {
            request_id,
            completed_steps: vec![ActionStep::MoveToWorkspace],
            failure: Some(crate::niri::ActionStepFailure {
                step: ActionStep::MoveColumn,
                error: "column move rejected".into(),
            }),
            focus_restoration: crate::niri::RestorationStatus::Completed,
            cursor_restoration: crate::niri::RestorationStatus::NotRequested,
        }
    }

    #[test]
    fn drop_transaction_confirms_after_successful_action() {
        let snapshot = protocol_snapshot();
        let (niri_tx, niri_rx) = crossbeam_channel::unbounded();
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let mut state = DropTransactionState::default();

        let request_id = state
            .submit(
                confirmed_plan(snapshot.generation),
                &snapshot,
                Some(reply_tx),
                &niri_tx,
                Instant::now(),
                false,
            )
            .unwrap();
        let sent = niri_rx.try_recv().unwrap();
        assert!(sent.deadline.is_some());
        assert!(reply_rx.try_recv().is_err(), "reply must stay deferred");

        let submitted_at = Instant::now();
        // Before the action worker reports, nothing may confirm or reply.
        assert!(state.reconcile(&snapshot, true, submitted_at).is_none());
        assert!(reply_rx.try_recv().is_err());

        state.record_action_result(
            crate::niri::ActionTransactionResult {
                request_id,
                completed_steps: vec![ActionStep::FocusWindow, ActionStep::MoveColumn],
                failure: None,
                focus_restoration: crate::niri::RestorationStatus::Completed,
                cursor_restoration: crate::niri::RestorationStatus::NotRequested,
            },
            submitted_at,
        );

        // Stale pre-move snapshot must never confirm before an event-stream update advances generation.
        assert!(
            state
                .reconcile(&snapshot, true, submitted_at + Duration::from_millis(1))
                .is_none(),
            "must wait for a snapshot newer than base_generation"
        );

        let mut updated = snapshot.clone();
        updated.generation += 1;
        let finished = state
            .reconcile(&updated, true, submitted_at + Duration::from_millis(2))
            .expect("confirmed transaction");
        assert_eq!(finished.outcome, DropOutcome::Confirmed);
        assert!(!finished.close_popup_on_confirm);
        assert_eq!(reply_rx.try_recv().unwrap(), "ok\n");
        assert!(state.next_deadline().is_none());
    }

    /// A match seen before the actions return counts only when the drop could
    /// have caused it.
    #[test]
    fn an_early_match_counts_only_if_the_layout_had_to_change() {
        let base = protocol_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let mut state = DropTransactionState::default();
        let now = Instant::now();
        let request_id = state
            .submit(
                confirmed_plan(base.generation),
                &base,
                None,
                &niri_tx,
                now,
                false,
            )
            .unwrap();

        let mut unrelated = base.clone();
        unrelated.generation += 1;
        state.observe_snapshot(&unrelated);
        assert_eq!(state.pending.as_ref().unwrap().matched_generation, None);

        let mut result = failed_result(request_id);
        result.failure = None;
        state.record_action_result(result, now);
        state.observe_snapshot(&unrelated);
        assert_eq!(
            state.pending.as_ref().unwrap().matched_generation,
            Some(unrelated.generation)
        );
    }

    #[test]
    fn drop_transaction_reports_failed_step_and_keeps_reply() {
        let snapshot = protocol_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let mut state = DropTransactionState::default();

        let request_id = state
            .submit(
                transaction_plan(snapshot.generation),
                &snapshot,
                Some(reply_tx),
                &niri_tx,
                Instant::now(),
                false,
            )
            .unwrap();

        let result_at = Instant::now();
        state.record_action_result(failed_result(request_id), result_at);
        // The failure holds briefly so an immediately following event burst
        // cannot race the structured result.
        state.reconcile(&snapshot, true, result_at + Duration::from_millis(1));
        assert!(reply_rx.try_recv().is_err());

        state.reconcile(
            &snapshot,
            true,
            result_at + DROP_FAILURE_RECONCILE + Duration::from_millis(1),
        );
        assert_eq!(
            reply_rx.try_recv().unwrap(),
            "error: drop action failed: move-column: column move rejected\n"
        );
    }

    #[test]
    fn drop_transaction_times_out_without_confirmation() {
        let snapshot = protocol_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let mut state = DropTransactionState::default();

        let request_id = state
            .submit(
                transaction_plan(snapshot.generation),
                &snapshot,
                Some(reply_tx),
                &niri_tx,
                Instant::now(),
                false,
            )
            .unwrap();

        let result_at = Instant::now();
        state.record_action_result(
            crate::niri::ActionTransactionResult {
                request_id,
                completed_steps: vec![ActionStep::MoveColumn],
                failure: None,
                focus_restoration: crate::niri::RestorationStatus::Completed,
                cursor_restoration: crate::niri::RestorationStatus::NotRequested,
            },
            result_at,
        );
        state.reconcile(
            &snapshot,
            true,
            result_at + ipc::DROP_CONFIRM_TIMEOUT + Duration::from_millis(1),
        );
        assert_eq!(
            reply_rx.try_recv().unwrap(),
            "error: drop confirmation timeout\n"
        );
    }

    /// Niri actions used to have to finish inside about 800 ms or the control
    /// socket gave up and reported a failure for a drop that was still being
    /// confirmed. A slow action sequence must still be able to reply ok.
    #[test]
    fn a_slow_action_sequence_still_confirms() {
        let snapshot = protocol_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let mut state = DropTransactionState::default();

        let request_id = state
            .submit(
                confirmed_plan(snapshot.generation),
                &snapshot,
                Some(reply_tx),
                &niri_tx,
                Instant::now(),
                false,
            )
            .unwrap();

        // The actions take longer than the old 2 s reply bound allowed.
        let submitted_at = Instant::now();
        let result_at = submitted_at + Duration::from_millis(2500);
        state.record_action_result(
            crate::niri::ActionTransactionResult {
                request_id,
                completed_steps: vec![ActionStep::MoveColumn],
                failure: None,
                focus_restoration: crate::niri::RestorationStatus::Completed,
                cursor_restoration: crate::niri::RestorationStatus::NotRequested,
            },
            result_at,
        );
        let mut updated = snapshot.clone();
        updated.generation += 1;
        state.reconcile(&updated, true, result_at + Duration::from_millis(1));

        assert_eq!(reply_rx.try_recv().unwrap(), "ok\n");
    }

    #[test]
    fn drop_transaction_rejects_overlap_and_stale_plans() {
        let snapshot = protocol_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let mut state = DropTransactionState::default();

        state
            .submit(
                transaction_plan(snapshot.generation),
                &snapshot,
                None,
                &niri_tx,
                Instant::now(),
                false,
            )
            .unwrap();
        assert_eq!(
            state.submit(
                transaction_plan(snapshot.generation),
                &snapshot,
                None,
                &niri_tx,
                Instant::now(),
                false,
            ),
            Err("drop transaction already active")
        );

        let mut stale = DropTransactionState::default();
        assert_eq!(
            stale.submit(
                transaction_plan(snapshot.generation - 1),
                &snapshot,
                None,
                &niri_tx,
                Instant::now(),
                false,
            ),
            Err("stale drop plan")
        );
    }

    #[test]
    fn drop_transaction_survives_event_stream_loss() {
        let snapshot = protocol_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let mut state = DropTransactionState::default();

        let request_id = state
            .submit(
                transaction_plan(snapshot.generation),
                &snapshot,
                Some(reply_tx),
                &niri_tx,
                Instant::now(),
                false,
            )
            .unwrap();

        let result_at = Instant::now();
        state.record_action_result(
            crate::niri::ActionTransactionResult {
                request_id,
                completed_steps: vec![ActionStep::MoveColumn],
                failure: None,
                focus_restoration: crate::niri::RestorationStatus::Completed,
                cursor_restoration: crate::niri::RestorationStatus::NotRequested,
            },
            result_at,
        );
        // Without events no postcondition can ever be observed; report that
        // instead of waiting for a timeout that proves nothing.
        state.reconcile(&snapshot, false, result_at + Duration::from_millis(1));
        assert_eq!(
            reply_rx.try_recv().unwrap(),
            "error: Niri event stream unavailable\n"
        );
    }

    /// Actions that never come back used to leave the transaction pending
    /// forever -- reconcile returned early with no result, and next_deadline
    /// returned None, so the daemon never finished it at all.
    #[test]
    fn actions_that_never_return_time_out() {
        let snapshot = protocol_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let mut state = DropTransactionState::default();

        let submitted_at = Instant::now();
        let request_id = state
            .submit(
                transaction_plan(snapshot.generation),
                &snapshot,
                Some(reply_tx),
                &niri_tx,
                submitted_at,
                false,
            )
            .unwrap();

        // Still inside the action budget: nothing is decided yet.
        state.reconcile(&snapshot, true, submitted_at + Duration::from_millis(1));
        assert!(reply_rx.try_recv().is_err());
        // And the loop knows when to come back.
        assert!(state.next_deadline().is_some());

        let finished = state
            .reconcile(
                &snapshot,
                true,
                submitted_at + ipc::DROP_ACTION_BUDGET + Duration::from_millis(1),
            )
            .expect("action timeout finishes transaction");
        assert_eq!(finished.outcome, DropOutcome::ActionTimedOut);
        assert_eq!(reply_rx.try_recv().unwrap(), "error: drop action timeout\n");
        assert!(!state.is_active());

        // New drops are serialized until the timed-out worker returns.
        assert_eq!(
            state.submit(
                transaction_plan(snapshot.generation),
                &snapshot,
                None,
                &niri_tx,
                submitted_at + ipc::DROP_ACTION_BUDGET + Duration::from_millis(2),
                false,
            ),
            Err("previous drop still settling")
        );

        // Once the worker reports for the timed-out request, a new drop can run.
        state.record_action_result(
            failed_result(request_id),
            submitted_at + ipc::DROP_ACTION_BUDGET + Duration::from_millis(10),
        );
        assert_eq!(state.status_json()["state"], "action_timeout");
        assert!(
            state
                .submit(
                    transaction_plan(snapshot.generation),
                    &snapshot,
                    None,
                    &niri_tx,
                    submitted_at + ipc::DROP_ACTION_BUDGET + Duration::from_millis(11),
                    false,
                )
                .is_ok()
        );
    }

    #[test]
    fn cursor_restoration_updates_in_either_order_and_reports_failure() {
        let snapshot = protocol_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let now = Instant::now();

        // Order 1: Wayland outcome arrives BEFORE record_action_result.
        let mut state = DropTransactionState::default();
        let id = state
            .submit(
                confirmed_plan(snapshot.generation),
                &snapshot,
                None,
                &niri_tx,
                now,
                false,
            )
            .unwrap();
        state.record_cursor_restoration(
            id,
            RestorationStatus::Failed("virtual-pointer unavailable".into()),
        );
        state.record_action_result(
            ActionTransactionResult {
                request_id: id,
                completed_steps: vec![ActionStep::MoveColumn],
                failure: None,
                focus_restoration: RestorationStatus::NotRequested,
                cursor_restoration: RestorationStatus::Queued,
            },
            now,
        );
        let mut updated = snapshot.clone();
        updated.generation += 1;
        state.reconcile(&updated, true, now + Duration::from_millis(1));
        assert_eq!(state.status_json()["cursor_restoration"], "failed");

        // Order 2: Wayland outcome arrives AFTER finish() stored `last`.
        let mut state = DropTransactionState::default();
        let id = state
            .submit(
                confirmed_plan(snapshot.generation),
                &snapshot,
                None,
                &niri_tx,
                now,
                false,
            )
            .unwrap();
        state.record_action_result(
            ActionTransactionResult {
                request_id: id,
                completed_steps: vec![ActionStep::MoveColumn],
                failure: None,
                focus_restoration: RestorationStatus::NotRequested,
                cursor_restoration: RestorationStatus::Queued,
            },
            now,
        );
        state.reconcile(&updated, true, now + Duration::from_millis(1));
        assert_eq!(state.status_json()["cursor_restoration"], "queued");

        state.record_cursor_restoration(id, RestorationStatus::Completed);
        assert_eq!(state.status_json()["cursor_restoration"], "completed");
    }
}

#[cfg(test)]
mod ordering;
