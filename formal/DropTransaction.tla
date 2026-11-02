---- MODULE DropTransaction ----
\* Ordering model for the drop transaction. One clock step is an abstract
\* decision point; only the order relative to the budgets matters.
\*
\* The Rust mirror in crates/niri-xmb/src/drop_transaction/tests/ordering.rs
\* uses the production budgets and reconciles eagerly after every event; this
\* spec splits Observe/Stream from Reconcile, so it explores a superset of the
\* daemon's interleavings.
EXTENDS Naturals, Integers, TLC

CONSTANTS MaxTime, ActionBudget, ConfirmTimeout, FailureHold

VARIABLES phase, now, submittedAt, resultAt, resultOk, snapshotConfirms, streamUp, outcome

vars == <<phase, now, submittedAt, resultAt, resultOk, snapshotConfirms, streamUp, outcome>>

TypeOK ==
    /\ phase \in {"idle", "executing", "confirming", "done"}
    /\ now \in 0..MaxTime
    /\ submittedAt \in 0..MaxTime
    /\ resultAt \in -1..MaxTime
    /\ resultOk \in BOOLEAN
    /\ snapshotConfirms \in BOOLEAN
    /\ streamUp \in BOOLEAN
    /\ outcome \in {"none", "confirmed", "action_failed", "action_timeout",
                    "confirmation_timeout", "event_stream_unavailable"}

Init ==
    /\ phase = "idle"
    /\ now = 0
    /\ submittedAt = 0
    /\ resultAt = -1
    /\ resultOk = FALSE
    /\ snapshotConfirms = FALSE
    /\ streamUp = TRUE
    /\ outcome = "none"

Submit ==
    /\ phase = "idle"
    /\ phase' = "executing"
    /\ submittedAt' = now
    /\ outcome' = "none"
    /\ UNCHANGED <<now, resultAt, resultOk, snapshotConfirms, streamUp>>

ActionResult(ok) ==
    /\ phase = "executing"
    /\ resultAt = -1
    /\ phase' = "confirming"
    /\ resultAt' = now
    /\ resultOk' = ok
    /\ UNCHANGED <<now, submittedAt, snapshotConfirms, streamUp, outcome>>

Observe(confirm) ==
    /\ phase \in {"idle", "executing", "confirming"}
    /\ snapshotConfirms' = confirm
    /\ UNCHANGED <<phase, now, submittedAt, resultAt, resultOk, streamUp, outcome>>

Stream(up) ==
    /\ phase \in {"idle", "executing", "confirming"}
    /\ streamUp' = up
    /\ UNCHANGED <<phase, now, submittedAt, resultAt, resultOk, snapshotConfirms, outcome>>

CanFinish ==
    \/ phase = "executing" /\ now - submittedAt >= ActionBudget
    \/ phase = "confirming" /\
        ( \/ resultOk = FALSE /\ now - resultAt >= FailureHold
          \/ resultOk = TRUE /\ snapshotConfirms
          \/ resultOk = TRUE /\ ~snapshotConfirms /\ ~streamUp
          \/ resultOk = TRUE /\ ~snapshotConfirms /\ streamUp
             /\ now - resultAt >= ConfirmTimeout )

Reconcile ==
    \/ /\ phase = "executing"
       /\ now - submittedAt >= ActionBudget
       /\ phase' = "done"
       /\ outcome' = "action_timeout"
       /\ UNCHANGED <<now, submittedAt, resultAt, resultOk, snapshotConfirms, streamUp>>
    \/ /\ phase = "confirming"
       /\ resultOk = FALSE
       /\ now - resultAt >= FailureHold
       /\ phase' = "done"
       /\ outcome' = "action_failed"
       /\ UNCHANGED <<now, submittedAt, resultAt, resultOk, snapshotConfirms, streamUp>>
    \/ /\ phase = "confirming"
       /\ resultOk = TRUE
       /\ snapshotConfirms
       /\ phase' = "done"
       /\ outcome' = "confirmed"
       /\ UNCHANGED <<now, submittedAt, resultAt, resultOk, snapshotConfirms, streamUp>>
    \/ /\ phase = "confirming"
       /\ resultOk = TRUE
       /\ ~snapshotConfirms
       /\ ~streamUp
       /\ phase' = "done"
       /\ outcome' = "event_stream_unavailable"
       /\ UNCHANGED <<now, submittedAt, resultAt, resultOk, snapshotConfirms, streamUp>>
    \/ /\ phase = "confirming"
       /\ resultOk = TRUE
       /\ ~snapshotConfirms
       /\ streamUp
       /\ now - resultAt >= ConfirmTimeout
       /\ phase' = "done"
       /\ outcome' = "confirmation_timeout"
       /\ UNCHANGED <<now, submittedAt, resultAt, resultOk, snapshotConfirms, streamUp>>
    \/ /\ ~CanFinish
       /\ UNCHANGED vars

Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<phase, submittedAt, resultAt, resultOk, snapshotConfirms, streamUp, outcome>>

Next ==
    \/ Submit
    \/ \E ok \in BOOLEAN: ActionResult(ok)
    \/ \E confirm \in BOOLEAN: Observe(confirm)
    \/ \E up \in BOOLEAN: Stream(up)
    \/ Reconcile
    \/ Tick

Spec == Init /\ [][Next]_vars

\* The transaction replies exactly once: reaching done is the reply, and a
\* done state only stutters.
Terminal == phase = "done" => outcome # "none"

ConfirmedNeedsSnapshot == outcome = "confirmed" => snapshotConfirms

NoConfirmBeforeResult == outcome = "confirmed" => resultAt >= 0 /\ resultOk

ActionTimeoutAfterBudget ==
    outcome = "action_timeout" => now - submittedAt >= ActionBudget

ConfirmTimeoutAfterDeadline ==
    outcome = "confirmation_timeout" => now - resultAt >= ConfirmTimeout

FailureAfterHold ==
    outcome = "action_failed" => now - resultAt >= FailureHold

EventStreamLossNeedsDown ==
    outcome = "event_stream_unavailable" => ~streamUp /\ ~snapshotConfirms

====
