//! Exhaustive-ordering test for the drop transaction.
//!
//! The expected transition table below is written independently of
//! `DropTransactionState`. Every sequence of up to three events from the alphabet below is
//! replayed against the real `DropTransactionState`, and after each step the
//! status label, next-deadline presence and reply must agree with the model.

use super::tests::{protocol_snapshot, transaction_plan};
use super::{DROP_FAILURE_RECONCILE, DropOutcome, DropTransactionState};
use crate::ipc;
use crate::model::Snapshot;
use crate::niri::{ActionStep, ActionTransactionResult, RestorationStatus};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    /// Only used as the first event; not part of the exhaustive alphabet.
    Submit,
    ResultOk,
    ResultFail,
    Confirm,
    Miss,
    StreamUp,
    StreamDown,
    EarlyTick,
    ActionDeadline,
    ConfirmDeadline,
    FailureDeadline,
}

const ALPHABET: [Op; 10] = [
    Op::ResultOk,
    Op::ResultFail,
    Op::Confirm,
    Op::Miss,
    Op::StreamUp,
    Op::StreamDown,
    Op::EarlyTick,
    Op::ActionDeadline,
    Op::ConfirmDeadline,
    Op::FailureDeadline,
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum ModelPhase {
    Idle,
    Executing,
    Confirming,
    Done(DropOutcome),
}

struct Model {
    phase: ModelPhase,
    submitted_at: Instant,
    result: Option<(bool, Instant)>,
    /// A matching snapshot arrived at some point; later ones cannot undo it.
    seen_match: bool,
    stream_up: bool,
    failure: Option<String>,
}

impl Model {
    fn new(now: Instant) -> Self {
        Self {
            phase: ModelPhase::Idle,
            submitted_at: now,
            result: None,
            seen_match: false,
            stream_up: true,
            failure: None,
        }
    }

    fn submit(&mut self, now: Instant) {
        assert_eq!(self.phase, ModelPhase::Idle);
        self.phase = ModelPhase::Executing;
        self.submitted_at = now;
    }

    fn result(&mut self, ok: bool, now: Instant, error: &str) {
        if self.phase == ModelPhase::Executing {
            self.phase = ModelPhase::Confirming;
            self.result = Some((ok, now));
            self.failure = (!ok).then(|| error.to_string());
        }
        self.reconcile(now);
    }

    fn observe(&mut self, confirms: bool, now: Instant) {
        self.seen_match |= confirms;
        self.reconcile(now);
    }

    fn stream(&mut self, up: bool, now: Instant) {
        self.stream_up = up;
        self.reconcile(now);
    }

    fn tick(&mut self, now: Instant) {
        self.reconcile(now);
    }

    fn reconcile(&mut self, now: Instant) {
        let finished = match self.phase {
            ModelPhase::Executing
                if now.duration_since(self.submitted_at) >= ipc::DROP_ACTION_BUDGET =>
            {
                Some(DropOutcome::ActionTimedOut)
            }
            ModelPhase::Confirming => match self.result {
                Some((false, at)) if now.duration_since(at) >= DROP_FAILURE_RECONCILE => Some(
                    DropOutcome::ActionFailed(self.failure.clone().unwrap_or_default()),
                ),
                Some((true, _)) if self.seen_match => Some(DropOutcome::Confirmed),
                Some((true, _)) if !self.stream_up => Some(DropOutcome::EventStreamUnavailable),
                Some((true, at)) if now.duration_since(at) >= ipc::DROP_CONFIRM_TIMEOUT => {
                    Some(DropOutcome::ConfirmationTimedOut)
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(outcome) = finished {
            self.phase = ModelPhase::Done(outcome);
        }
    }

    fn label(&self) -> String {
        match &self.phase {
            ModelPhase::Idle => "idle".into(),
            ModelPhase::Executing => "executing".into(),
            ModelPhase::Confirming => "confirming".into(),
            ModelPhase::Done(outcome) => outcome_name(outcome).into(),
        }
    }
}

fn outcome_name(outcome: &DropOutcome) -> &'static str {
    match outcome {
        DropOutcome::Confirmed => "confirmed",
        DropOutcome::ActionFailed(_) => "action_failed",
        DropOutcome::ActionTimedOut => "action_timeout",
        DropOutcome::ConfirmationTimedOut => "confirmation_timeout",
        DropOutcome::EventStreamUnavailable => "event_stream_unavailable",
    }
}

fn reply_text(outcome: &DropOutcome) -> String {
    match outcome {
        DropOutcome::Confirmed => "ok\n".into(),
        DropOutcome::ActionFailed(error) => format!("error: drop action failed: {error}\n"),
        DropOutcome::ConfirmationTimedOut => "error: drop confirmation timeout\n".into(),
        DropOutcome::ActionTimedOut => "error: drop action timeout\n".into(),
        DropOutcome::EventStreamUnavailable => "error: Niri event stream unavailable\n".into(),
    }
}

/// A snapshot the submitted plan's projection cannot satisfy.
fn missing_snapshot() -> Snapshot {
    protocol_snapshot()
}

/// The same snapshot with the projected workspace present, so the exact
/// projection matches. See `transaction_plan`.
fn matching_snapshot() -> Snapshot {
    let mut snapshot = protocol_snapshot();
    snapshot.generation += 1;
    let output = snapshot.outputs.get_mut("eDP-1").unwrap();
    output.workspaces[0].id = u64::MAX;
    snapshot
}

struct Harness {
    state: DropTransactionState,
    request_id: u64,
    last_op: Op,
    reply_rx: crossbeam_channel::Receiver<String>,
    model: Model,
    replied: bool,
    now: Instant,
    submitted_at: Instant,
    result_at: Option<Instant>,
    confirms: bool,
    stream_up: bool,
}

impl Harness {
    fn new() -> Self {
        let snapshot = missing_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let now = Instant::now();
        let mut state = DropTransactionState::default();
        let request_id = state
            .submit(
                transaction_plan(snapshot.generation),
                &snapshot,
                Some(reply_tx),
                &niri_tx,
                now,
                false,
            )
            .expect("submit");
        let mut model = Model::new(now);
        model.submit(now);
        Self {
            state,
            request_id,
            last_op: Op::Submit,
            reply_rx,
            model,
            replied: false,
            now,
            submitted_at: now,
            result_at: None,
            confirms: false,
            stream_up: true,
        }
    }

    fn now_for(&mut self, op: Op) -> Instant {
        let now = match op {
            Op::ActionDeadline => (self.submitted_at + ipc::DROP_ACTION_BUDGET).max(self.now),
            Op::ConfirmDeadline => (self.result_at.unwrap_or(self.now)
                + ipc::DROP_CONFIRM_TIMEOUT
                + Duration::from_millis(1))
            .max(self.now),
            Op::FailureDeadline => (self.result_at.unwrap_or(self.now)
                + DROP_FAILURE_RECONCILE
                + Duration::from_millis(1))
            .max(self.now),
            _ => self.now + Duration::from_millis(1),
        };
        self.now = now;
        now
    }

    fn snapshot(&self) -> Snapshot {
        if self.confirms {
            matching_snapshot()
        } else {
            missing_snapshot()
        }
    }

    fn apply(&mut self, op: Op) {
        let now = self.now_for(op);
        match op {
            Op::Submit => unreachable!("submit happens when the harness is built"),
            Op::ResultOk => {
                self.state
                    .record_action_result(result(self.request_id, false, None), now);
                // The daemon reconciles right after draining action results.
                self.state.reconcile(&self.snapshot(), self.stream_up, now);
                self.result_at = Some(now);
                self.model.result(true, now, "");
            }
            Op::ResultFail => {
                self.state.record_action_result(
                    result(self.request_id, true, Some("column move rejected")),
                    now,
                );
                self.state.reconcile(&self.snapshot(), self.stream_up, now);
                self.result_at = Some(now);
                self.model
                    .result(false, now, "move-column: column move rejected");
            }
            Op::Confirm => {
                self.confirms = true;
                self.state
                    .reconcile(&matching_snapshot(), self.stream_up, now);
                self.model.observe(true, now);
            }
            Op::Miss => {
                self.confirms = false;
                self.state
                    .reconcile(&missing_snapshot(), self.stream_up, now);
                self.model.observe(false, now);
            }
            Op::StreamUp => {
                self.stream_up = true;
                self.state.reconcile(&self.snapshot(), true, now);
                self.model.stream(true, now);
            }
            Op::StreamDown => {
                self.stream_up = false;
                self.state.reconcile(&self.snapshot(), false, now);
                self.model.stream(false, now);
            }
            Op::EarlyTick | Op::ActionDeadline | Op::ConfirmDeadline | Op::FailureDeadline => {
                self.state.reconcile(&self.snapshot(), self.stream_up, now);
                self.model.tick(now);
            }
        }
        self.compare();
    }

    fn compare(&mut self) {
        let real = self.state.status_json()["state"]
            .as_str()
            .expect("state label")
            .to_string();
        assert_eq!(
            real,
            self.model.label(),
            "state diverged after {:?}",
            self.last_op
        );
        let reply = self.reply_rx.try_recv().ok();
        match (&self.model.phase, reply) {
            (ModelPhase::Done(outcome), Some(text)) if !self.replied => {
                assert_eq!(text, reply_text(outcome), "reply text diverged");
                self.replied = true;
            }
            (ModelPhase::Done(_), None) if !self.replied => {
                panic!("model expects a reply, real state sent none")
            }
            (_, Some(text)) => panic!("real state replied {text:?} more than once"),
            (_, None) => {}
        }
        assert_eq!(
            self.state.next_deadline().is_some(),
            !matches!(self.model.phase, ModelPhase::Done(_)),
            "next_deadline disagrees with the model"
        );
    }
}

fn result(request_id: u64, failed: bool, error: Option<&str>) -> ActionTransactionResult {
    ActionTransactionResult {
        request_id,
        completed_steps: vec![ActionStep::MoveToWorkspace],
        failure: failed.then(|| crate::niri::ActionStepFailure {
            step: ActionStep::MoveColumn,
            error: error.unwrap_or("failed").into(),
        }),
        focus_restoration: RestorationStatus::Completed,
        cursor_restoration: RestorationStatus::NotRequested,
    }
}

fn replay(sequence: &[Op]) {
    // One action result per transaction; a duplicate is a protocol error the
    // model does not cover (the daemon logs and overwrites it).
    if sequence
        .iter()
        .filter(|op| matches!(op, Op::ResultOk | Op::ResultFail))
        .count()
        > 1
    {
        return;
    }
    let mut harness = Harness::new();
    harness.compare();
    for &op in sequence {
        harness.last_op = op;
        harness.apply(op);
    }
}

fn exhaustive(prefix: Vec<Op>, depth: usize) {
    if depth == 0 {
        replay(&prefix);
        return;
    }
    for op in ALPHABET {
        let mut next = prefix.clone();
        next.push(op);
        exhaustive(next, depth - 1);
    }
}

#[test]
fn every_short_event_order_matches_the_model() {
    // 1000 sequences of length 3 over the 10-event alphabet. Sequences with
    // two action results describe a protocol error and are skipped by replay.
    exhaustive(Vec::new(), 3);
}

#[test]
fn matching_snapshot_satisfies_the_plan() {
    assert!(
        transaction_plan(9).postcondition_matches(&matching_snapshot()),
        "fixture must satisfy the exact projection"
    );
    assert!(!transaction_plan(9).postcondition_matches(&missing_snapshot()));
}
