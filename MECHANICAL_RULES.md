# Mechanical rules

Each rule is a Rust parser check over the source tree, not line matching.
Rules live in `crates/niri-xmb/tests/mechanical_rules/rules/`; one file per
rule, with a good-case and a bad-case test. A finding fails the run. There is
no baseline.

## Commands

```sh
scripts/check.sh
cargo test -p niri-xmb --test mechanical_rules_test
cargo test -p niri-xmb --bin niri-xmb drop_transaction::ordering
```

## Rules

| Rule | What it checks |
| --- | --- |
| `studio-numeric-widget` | Studio code outside `widgets.rs` does not build a bespoke `DragValue`. Numeric boxes use the shared widgets so every box shows its unit with the same alignment. |
| `studio-glyph` | String literals in the studio do not contain glyphs the studio font lacks (`☷ ✓ ✕ →`). |
| `studio-pointer-only` | Studio code uses right-click, middle-click, double-click and drag gestures only in the files listed in `KEYBOARD_TWINS` (`rules/studio_pointer_only.rs`). Each entry names the keyboard path that does the same action. Curve graph drags and double/right click have a function-scoped allowance for their numeric, add, and delete twins; other curve functions remain checked. A new gesture elsewhere fails the run. |
| `studio-field-activation` | A studio stop registered from a widget that senses no click (a `Slider`, `Sense::drag()`, or `Sense::hover()`) records its field kind with `mark_kind` in the same function, so confirm opens its editor. The journey `every_registered_field_has_a_non_pointer_activation` checks the same at runtime on every page. |
| `core-ambient-clock` | Core state and planning code does not read `Instant::now` or `SystemTime::now`; the event loop passes `now` in. |

The file-size limit is not a rule. `scripts/check.sh` step 7/7 fails if any
Rust file exceeds 2500 lines.

## Adding a rule

1. Add `rules/<name>.rs` with `pub const RULE: Rule` and a good-case and a
   bad-case test.
2. Declare the module in `rules/mod.rs` and add the rule to `all()` in
   `tests/mechanical_rules/mod.rs`.
3. Run `cargo test -p niri-xmb --test mechanical_rules_test`.

## Owner decisions (not rules)

| Decision |
| --- |
| Comments stay; no comment-ban rule (rustfmt owns formatting) |
| No TODO/FIXME policy rule |
| No `unsafe` ban |
| No `.hot` suffix or per-frame allocation rule |
| Preview/real renderer parity stays review-only |
| i18n label prose stays review-only |
