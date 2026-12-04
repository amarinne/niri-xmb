# Mechanical rules

Each rule is a Rust parser check over the source tree, not line matching.
Rules live in `crates/niri-xmb/tests/mechanical_rules/rules/`; one file per
rule, with a good-case and a bad-case test. A finding fails the run. There is
no baseline file. The UX rules keep their known breaks in the rule file
itself (`KNOWN_VIOLATIONS`, or `BUDGETS` for colours), each with an issue
label; an entry that no longer matches fails the run, so the lists only
shrink. [UX_RULES.md](UX_RULES.md) maps every owner UX demand to the rule or
check that enforces it.

## Commands

```sh
scripts/check.sh
cargo test -p niri-xmb --test mechanical_rules_test
cargo test -p niri-xmb-config-studio ux_lint
cargo test -p niri-xmb --bin niri-xmb drop_transaction::ordering
```

## Rules

| Rule | What it checks |
| --- | --- |
| `allow-ratchet` | Workspace `.rs` files under `crates/` contain no `dead_code` or `clippy::too_many_arguments` suppression in `#[allow(...)]`, `#![allow(...)]`, combined lists, or `#[cfg_attr(..., allow(...))]`. AST parsing ignores comments and string literals. |
| `bin-no-lib-redeclare` | `crates/niri-xmb/src/main.rs` does not redeclare modules already exported by `lib.rs`, and `crates/niri-xmb/src/` uses no `#[path = ...]` module includes, so shared modules compile once with one type identity. |
| `cli-signed-arg-negative` | Signed numeric clap arguments (`i*`/`f*`, including `Option`/`Vec`) in `crates/niri-xmb/src/` set `#[arg(..., allow_negative_numbers = true)]`, so negative values never fail parsing as unknown flags. |
| `ipc-command-parity` | Every `ControlCommand` variant in `control_protocol.rs` is constructed by `parse_command` and exercised in `tests::command_serialization_round_trips`. |
| `ipc-command-dispatch-parity` | Every non-`Subscribe` `ControlCommand` variant is constructed in `crates/niri-xmb/src/cli.rs`, and `control.rs::handle_control` dispatches `request.command` exhaustively without a wildcard `_ =>` arm. |
| `module-import-cycles` | Whole-crate directed module import graph in `crates/niri-xmb/src/` and `crates/niri-xmb-config-studio/src/` (ignoring `#[cfg(test)]` items and test modules) adds no new import cycle beyond the shrink-only `KNOWN_CYCLES` list. |
| `studio-analog-readonly-bindings` | `crates/niri-xmb-config-studio/src/controller/pods.rs` keeps input assignments read-only: no writes to `decel_axis`, `accel_axis`, `pointer.source`, `scroll_source`, `gamepad.navi.bindings`, or `gamepad.navi.modset`, no redirect to `ControllerTab::Bindings`, and no `ComboBox` in `pedal_input_row` or `consumer_card`. |
| `studio-daemon-boundaries` | Studio UI files outside `model/patch.rs`, `model/persistence.rs`, and `copy_lint.rs` do not re-parse TOML (`toml::from_str`, `toml_edit::DocumentMut`); `preview.rs` renders through the shared `niri_xmb::preview` / `niri_xmb::surface` API rather than importing `niri_xmb::draw` or `niri_xmb::render`. |
| `studio-numeric-widget` | Studio code outside `widgets.rs` does not build a bespoke `DragValue`. Numeric boxes use the shared widgets so every box shows its unit with the same alignment. |
| `studio-glyph` | String literals in the studio do not contain glyphs the studio font lacks (`☷ ✓ ✕ →`). |
| `studio-pointer-only` | Studio code uses right-click, middle-click, double-click and drag gestures only in the files listed in `KEYBOARD_TWINS` (`rules/studio_pointer_only.rs`). Each entry names the keyboard path that does the same action. Curve graph drags and double/right click have a function-scoped allowance for their numeric, add, and delete twins; other curve functions remain checked. A new gesture elsewhere fails the run. |
| `studio-field-activation` | A studio stop registered from a widget that senses no click (a `Slider`, `Sense::drag()`, or `Sense::hover()`) records its field kind with `mark_kind` in the same function, so confirm opens its editor. The journey `every_registered_field_has_a_non_pointer_activation` checks the same at runtime on every page. |
| `studio-process-boundary` | Studio code outside `model/persistence.rs` and `changes.rs` (and test modules) does not spawn subprocesses with `Command::new`. Existing sites stay in `KNOWN_VIOLATIONS` and only shrink. |
| `ux-inline-warning` | UX-R-001. Studio code outside `widgets::warn_hover` does not draw warning text into the layout: no `.color(WARN \| ERROR)`, no `colored_label(WARN \| ERROR, ..)`, and no `label` / `Label::new` / `RichText::new` whose text is an `error`, `warning`, or `*_error` value. `STATUS_COLOUR_SITES` lists text that is always drawn in the same place and only changes colour. |
| `ux-scroll-write` | UX-R-002. Studio code calls `scroll_to_rect`, `scroll_to_cursor`, `scroll_to_me`, `scroll_with_delta` (and their `_animation` forms) or sets a `ScrollArea` offset (`vertical_scroll_offset`, `horizontal_scroll_offset`, `scroll_offset`) only at `ALLOWED_SITES`: `focus.rs::reveal_focus` (the ring moved by a verb, only when the target is outside the viewport) and `ui.rs::content` (PageUp, PageDown, and the Diagnostics scroll verbs). |
| `ux-palette-literal` | UX-R-020. Studio files outside `style.rs` add no literal `Color32` (a `Color32::from_*` call with a numeric first argument, or a named constant other than `TRANSPARENT`). Drawing files with existing literals have a count in `BUDGETS` that may fall, never rise. |
| `ux-label-rationale` | UX-R-012. Studio string literals, including `format!` and i18n catalog text, contain no rationale phrase ("because", "so that", "to avoid", "recommended", "slider keeps", ...). A literal that uses a phrase as a fact goes verbatim into `rules/ux_label_rationale_allow.txt`. |
| `ux-copy` | UX-R-035, -042, -044, -045, -046, -048, -050. Studio string literals passed to `label`, `Label::new`, `button`, `heading`, `on_hover_text`, `selectable_label`, and `RichText::new` (reached through `format!`, the FlyDigi `t(key, fallback)` helper, or a local string `const`) break no copy rule: no "Click to…", trailing ellipsis or colon, raw evdev identifier or `({code})`, rejected glossary term, unit in a label, trailing full stop on a hover, legend note for a marker, or hover that repeats its label. Existing breaks stay in a shrink-only per-file `KNOWN` budget with an issue label. |
| `core-ambient-clock` | Core state, input, control, gamepad mapping, and planning code (`daemon_core.rs`, `input.rs`, `control.rs`, `panel.rs`, `focus.rs`, `drop_plan.rs`, `drop_transaction.rs`, `selection.rs`, `model.rs`, `config/`, `wire.rs`, `gamepad/navi.rs`, `gamepad/context.rs`) does not read `Instant::now` or `SystemTime::now`; the event loop passes `now` in. |
| `daemon-layer-boundaries` | Non-Wayland daemon modules (`niri`, `ipc`, `subscribe`, `gamepad/*`, `daemon_core`, `surface_sink`, `panel`, `focus`, `selection`, `drop_plan`, `drop_transaction`, `drag_preview`, `mirror`, `status`, `wake`) do not import `crate::wayland`, lower daemon layers (`panel`, `subscribe`, `daemon_core`, `control`) do not introduce upward/cyclic imports, live code across both crates cannot use `use crate::*`, and root daemon modules cannot use `use super::*`. |

## Copy lint

The copy rules have two layers. Both run in `cargo test` (and therefore in
`scripts/check.sh` step 3/7).

- **Catalog:** `crates/niri-xmb-config-studio/src/copy_lint.rs` reads
  `i18n::CATALOG` and fails on a `Legacy` tip, a tip longer than 60
  characters or with more than one sentence or a trailing full stop, a
  label longer than 24 characters, a label that is not Title Case, a label
  that is not the config key's last segment in words, a raw identifier, a
  unit in a label, a banned pattern ("Click to…", trailing ellipsis or
  colon), and a rejected term from `copy-glossary.toml`. Run
  `cargo test -p niri-xmb-config-studio catalog_copy_is_clean --
  --nocapture` to print the counts.
- **Literals:** the `ux-copy` mechanical rule checks studio string literals
  passed to the egui text calls for the same banned patterns, raw
  identifiers, rejected terms, hover full stops, units in labels, legend
  notes, and a hover that repeats its label.

Both layers are shrink-only. The catalog keeps its current breaks in:

- `LEGACY_TIP_BUDGET`, `LEGACY_TIP_SHAPE_BUDGET`, and `CASE_BUDGET` in
  `copy_lint.rs`, counted per page prefix;
- `LABEL_KEY_EXCEPTIONS` in `copy_lint.rs`, with the current label and a
  reason;
- `copy-allow.toml` at the repo root, one `[[allow]]` key and reason per
  label longer than 24 characters;
- `GLOSSARY_EXCEPTIONS`, `RAW_IDENTIFIER_EXCEPTIONS`, and
  `BANNED_EXCEPTIONS` in `copy_lint.rs`.

The `ux-copy` rule keeps a shrink-only per-file `KNOWN` budget.

A page worker shrinks a list in the same commit as the copy change:

1. Fix or remove the entry in `i18n/catalog.rs` (or the studio literal).
2. Regenerate the template: `UPDATE_LOCALES=1 cargo test -q -p
   niri-xmb-config-studio i18n`.
3. Lower the matching count in `copy_lint.rs` or the `ux-copy` `KNOWN`
   list. Delete a `LABEL_KEY_EXCEPTIONS`, `copy-allow.toml`, or exception
   entry when its break is gone.
4. Run `cargo test -p niri-xmb-config-studio catalog_copy_is_clean` and
   `cargo test -p niri-xmb --test mechanical_rules_test`. A count that no
   longer matches fails, so the lists can only fall.

## Runtime UX lint

`crates/niri-xmb-config-studio/src/journey/tests/ux_lint.rs` renders every
studio page headless (no GPU) at four canonical logical sizes: 1920×1080,
3000×1400, 1100×800, and 900×600. The studio fit zoom turns each into its
authored point width (see UX-R-054). It checks:

| Test | Rule | What it checks |
| --- | --- | --- |
| `ux_tab_strip_and_chrome_stay_put` | UX-R-003 | The rail, tab strip, chrome bars, and page top keep their rects on every Controller and Popup tab. |
| `ux_nothing_wider_than_the_page` | UX-R-007 | No page node reaches more than 6 px past the page viewport or past its parent card. |
| `ux_buttons_toolbar_has_no_overlapping_picks` | UX-R-054 | Layer chips and panel toggles stay inside the toolbar row and never overlap. |
| `ux_pointer_click_never_scrolls_baseline`, `_wide`, `_narrow`, `_minimum` | UX-R-002 | A pointer click on any page stop leaves the page scroll offset unchanged. |
| `ux_warning_keeps_layout` | UX-R-001 | An invalid field value (`animation.open_scale = 5.0`) changes no rect on the page or the chrome. `layout.rs::modset_daemon_warning_and_page_banners_preserve_every_control_rect` covers daemon warnings and page banners. |

Known breaks are in `KNOWN_VIOLATIONS` at the top of the file, by check,
page, node (`*` for the whole page), window width, and issue label.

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
| i18n label prose stays review-only. Since UXF-4 (2026-11-05), `ux-label-rationale` flags rationale phrases as a heuristic; prose quality stays a review item. INT accepted this change; it waits for owner confirmation. |
| "No baseline" is replaced for the UX rules by owner-visible `KNOWN_VIOLATIONS` / `BUDGETS` lists in the rule files, each entry with an issue label; the lists only shrink (UXF-4, 2026-11-05). INT accepted this change; it waits for owner confirmation. |
