# Drop transaction, in TLA+

`DropTransaction.tla` models the ordering rules of
`crates/niri-xmb/src/drop_transaction.rs`: one pending transaction, an action
result, a confirmation snapshot, the event-stream flag, and three budgets.

The exhaustive Rust test
`crates/niri-xmb/src/drop_transaction/ordering.rs` replays every sequence of up
to three events from the same alphabet against the real state machine and
compares the state label, next deadline, and reply with a Rust translation of
this spec. Run it with:

```sh
cargo test -p niri-xmb --bin niri-xmb drop_transaction::ordering
```

Run TLC (not part of `scripts/check.sh`, because it needs Java and a download):

```sh
scripts/formal.sh
```

The script pins tla2tools **1.8.0** and verifies the jar's SHA-256; the jar is
cached at `target/formal/tla2tools.jar`.

Mutation check used when adding the model, kept here as the evidence that TLC
is not vacuous: remove `snapshotConfirms` from the `confirmed` branch of
`Reconcile` and TLC reports `ConfirmedNeedsSnapshot` violated. The Rust mirror
has the same guard; flipping it makes the exhaustive test fail.
