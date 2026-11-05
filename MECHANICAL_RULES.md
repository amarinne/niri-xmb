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
| `studio-numeric-widget` | Studio code outside `widgets.rs` does not build a bespoke `DragValue`. Numeric boxes use the shared widgets so every box shows its unit with the same alignment. |
| `studio-glyph` | String literals in the studio do not contain glyphs the studio font lacks (`☷ ✓ ✕ →`). |
| `studio-pointer-only` | Studio code uses right-click, middle-click, double-click and drag gestures only in the files listed in `KEYBOARD_TWINS` (`rules/studio_pointer_only.rs`). Each entry names the keyboard path that does the same action. Curve graph drags and double/right click have a function-scoped allowance for their numeric, add, and delete twins; other curve functions remain checked. A new gesture elsewhere fails the run. |
| `studio-field-activation` | A studio stop registered from a widget that senses no click (a `Slider`, `Sense::drag()`, or `Sense::hover()`) records its field kind with `mark_kind` in the same function, so confirm opens its editor. The journey `every_registered_field_has_a_non_pointer_activation` checks the same at runtime on every page. |
| `ux-inline-warning` | UX-R-001. Studio code outside `widgets::warn_hover` does not draw warning text into the layout: no `.color(WARN \| ERROR)`, no `colored_label(WARN \| ERROR, ..)`, and no `label` / `Label::new` / `RichText::new` whose text is an `error`, `warning`, or `*_error` value. `STATUS_COLOUR_SITES` lists text that is always drawn in the same place and only changes colour. |
| `ux-scroll-write` | UX-R-002. Studio code calls `scroll_to_rect`, `scroll_to_cursor`, `scroll_to_me`, `scroll_with_delta` (and their `_animation` forms) or sets a `ScrollArea` offset (`vertical_scroll_offset`, `horizontal_scroll_offset`, `scroll_offset`) only at `ALLOWED_SITES`: `focus.rs::reveal_focus` (the ring moved by a verb, only when the target is outside the viewport) and `ui.rs::content` (PageUp, PageDown, and the Diagnostics scroll verbs). |
| `ux-palette-literal` | UX-R-020. Studio files outside `style.rs` add no literal `Color32` (a `Color32::from_*` call with a numeric first argument, or a named constant other than `TRANSPARENT`). Drawing files with existing literals have a count in `BUDGETS` that may fall, never rise. |
| `ux-label-rationale` | UX-R-012. Studio string literals, including `format!` and i18n catalog text, contain no rationale phrase ("because", "so that", "to avoid", "recommended", "slider keeps", ...). A literal that uses a phrase as a fact goes verbatim into `rules/ux_label_rationale_allow.txt`. |
| `core-ambient-clock` | Core state and planning code does not read `Instant::now` or `SystemTime::now`; the event loop passes `now` in. |

## Runtime UX lint

`crates/niri-xmb-config-studio/src/journey/tests/ux_lint.rs` renders every
studio page headless (no GPU) at 1440×920 and 1100×760 and checks:

| Test | Rule | What it checks |
| --- | --- | --- |
| `ux_tab_strip_and_chrome_stay_put` | UX-R-003 | The rail, tab strip, chrome bars, and page top keep their rects on every Controller and Popup tab. |
| `ux_nothing_wider_than_the_page` | UX-R-007 | No page node reaches more than 6 px past the page viewport or past its parent card. |
| `ux_pointer_click_never_scrolls_large`, `_small` | UX-R-002 | A pointer click on any page stop leaves the page scroll offset unchanged. |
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
