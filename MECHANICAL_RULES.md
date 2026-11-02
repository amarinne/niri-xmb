# Mechanical rules

Every listed invariant is checked by the Rust parser, not by line matching.
Rules live in `crates/niri-xmb/tests/mechanical_rules/rules/`; one file per
rule with a good-case and a bad-case test.

## Commands

```sh
scripts/check.sh
cargo test -p niri-xmb --test mechanical_rules_test
UPDATE_RULES_BASELINE=1 cargo test -p niri-xmb --test mechanical_rules_test
cargo test -p niri-xmb --bin niri-xmb drop_transaction::ordering
scripts/formal.sh
scripts/size-budget.sh x86_64
scripts/package-release.sh x86_64-unknown-linux-gnu x86_64
```

## Rules

| Rule | Source |
| --- | --- |
| `file-length` | 2500-line limit already warned by `scripts/check.sh` |
| `studio-numeric-widget` | AGENTS.md "Numeric boxes" |
| `studio-glyph` | AGENTS.md "Font glyphs" |
| `core-ambient-clock` | INTERACTION_DESIGN.md pure drop planner; tests already pass `now` |

`crates/niri-xmb/tests/mechanical_rules/baseline.tsv` is the ratchet. A new
violation fails, and a fixed violation also fails until the baseline is
lowered. Never add an entry to pass new code.

## Formal

`formal/DropTransaction.tla` models `drop_transaction.rs`; the exhaustive
ordering test replays every sequence of up to three events against the real
state machine and a Rust translation of the model. TLC is pinned to
tla2tools 1.8.0 with a SHA-256 check and is not part of `scripts/check.sh`
because it needs Java and a one-time download.

## Friction entries

The tracker (`.private/PAPERCUTS.md`, written by `scripts/papercut.sh`) is
local-only and excluded from git. A fixed entry must cite the guard that keeps
the bug from returning, in one of these forms:

```text
guard: rule:<rule-name>
guard: test:<path>
guard: model:<path>
guard: unguardable:<reason>
```

## Owner decisions (not rules)

| Decision | Current count |
| --- | --- |
| Comments stay; no comment-ban rule (rustfmt owns formatting) | 3291 `//` lines in `crates/` |
| No TODO/FIXME policy rule | 0 markers |
| No `unsafe` ban | 8 mentions in `crates/` |
| No `.hot` suffix or per-frame allocation rule | Rust repo; no profiled hot module |
| Preview/real renderer parity stays review-only | shared renderer; no pixel-diff harness |
| i18n label prose stays review-only | not mechanically decidable |
| `flydigi_page.rs` bespoke numeric fields stay baselined | 5 `DragValue` sites |
| `config.rs` and `render.rs` stay over the line limit | 4808 and 2808 lines |

## Size

`scripts/package-release.sh` fails when the first-download tarball exceeds the
per-arch budget in `scripts/size-budget.txt`. The entry is the measured
tarball plus 4%.
