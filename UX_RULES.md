# UX rules

This file lists every UX demand the owner has made, one rule per row.
Each rule has a stable ID. Do not reuse or renumber an ID. Mark a dropped
rule as superseded; do not delete it.

Enforcement kinds:

- `mechanical`: a parser rule in `crates/niri-xmb/tests/mechanical_rules/`
  (see [MECHANICAL_RULES.md](MECHANICAL_RULES.md)) or a unit test.
- `runtime`: a headless kittest check over rendered studio pages, mostly in
  `crates/niri-xmb-config-studio/src/journey/tests/ux_lint.rs`.
- `review`: no check can decide it. It is a checklist item (see the end of
  this file).

`scripts/check.sh` step 3/7 (`cargo test`) runs every mechanical and
runtime check. Known breaks are listed, with an issue label, in the
`KNOWN_VIOLATIONS` (or `BUDGETS`) constant of the check that finds them.
The list only shrinks: a listed break that no longer happens fails the run.

Sources: `state` is the integrator state file
`~/.local/share/t3-orchestration/state/niri-xmb-int.md` (item label, date);
`nav brief` is `briefs/niri-xmb-studio-nav-design-20261105.md` (section
"OWNER ANSWERS AND AMENDMENTS"); `CS plan` and `UIH plan` are the
controller-studio and UI hill-climb plans of 2026-11-04 in the same
`briefs/` folder. Quotes keep the owner's spelling.

## Rules

### Layout stability and warnings

| ID | Rule | Owner's words | Source | Kind | Enforced by |
| --- | --- | --- | --- | --- | --- |
| UX-R-001 | Show every warning, validation message, and conflict as a hover card on its field: a red or orange border, or a small fixed marker, plus hover text. Never show it as inline text. The layout must be identical with and without a warning. Banners must not shift the page. | "any warning texts should be a hover card. it should never appear inline and morph ui." Earlier: conflict banners replaced by "red control borders and hover text" (demanded once, then regressed). | state UXF-3, 2026-11-05; state 2026-10-29 polish checkpoint (L365) | mechanical, runtime | `ux-inline-warning`; `ux_warning_keeps_layout`; `layout.rs::modset_daemon_warning_and_page_banners_preserve_every_control_rect` |
| UX-R-002 | Scroll the page only for a verb or key move, and only when the target is outside the viewport. A click, a hover, a toggle, or opening a dock, editor, or dialog must not scroll the page. | "right now when i click some item it force scroll down. that cause unexpected behaviour ui should not move like that user should feel in control." | state UXF-2, 2026-11-05 | mechanical, runtime | `ux-scroll-write`; `ux_pointer_click_never_scrolls_large`, `ux_pointer_click_never_scrolls_small` |
| UX-R-003 | Keep the rail, the tab strip, the chrome bars, and the top of the page at the same position on every tab. | "have to move these though since the layout shift. that cause unexpected and inconsistent ui" | state UX-76, 2026-11-02 | runtime | `ux_tab_strip_and_chrome_stay_put` |
| UX-R-007 | Keep every element inside its card and inside the page width at every window size. | "the keyboard is too wide"; "its also getting out of bound. sliders take too much space" | state UXF-1, 2026-11-05; UX-35, 2026-10-31; CS-V4-5 and GS-02, 2026-10-29/30 | runtime | `ux_nothing_wider_than_the_page` |
| UX-R-023 | Do not float popovers over the pad drawing. Open one docked editor below the drawing with a reserved height, so the page does not shift when the selection changes. | "these popups are too obstructive ... maybe put a dedicated section below the pad for selected menu" | state UX-73, 2026-11-02 | review | — |

### Adaptive layout (owner, 2026-11-06)

| ID | Rule | Owner's words | Source | Kind | Enforced by |
| --- | --- | --- | --- | --- | --- |
| UX-R-054 | Keep one studio layout authored for a 1920-point-wide window. Scale the whole UI to the window with a fit zoom of width/1920, clamped to 0.8-1.5, snapped to 0.05 with hysteresis, and keep Ctrl+plus/minus/0 as a persisted multiplier. Run the UX lint and journeys at the four canonical logical sizes. | "we would like a way to handle adaptive layout without worrying about multiple zooms. use current 1980p as baseline default" | owner, 2026-11-06 | runtime | `ux_lint` at 1920x1080, 3000x1400, 1100x800, and 900x600; `ux_buttons_toolbar_has_no_overlapping_picks` |

### Controller and keyboard operation

| ID | Rule | Owner's words | Source | Kind | Enforced by |
| --- | --- | --- | --- | --- | --- |
| UX-R-004 | Make every studio control reachable and operable with the eight popup verbs, through layered in and out menus: section, page, group, field, editor. | "every single components need to be accessible through layered in and out menus"; "every setting is operable with only a controller" (R1) | state UI-6, 2026-11-05; CS plan R1/CS-1, 2026-11-04 | mechanical, runtime | `studio-field-activation`, `studio-pointer-only`; `every_registered_field_has_a_non_pointer_activation` and the `journey/tests/tree.rs` journeys |
| UX-R-005 | Give the studio no input mapping of its own. The keyboard and the pad send the popup verbs of `[gamepad.popup]`. In navi mode the studio is an ordinary window, and the button bound to click clicks. In game mode the studio is a verb target, and cross confirms (circle when the toggle is set). | "it should not need its own mapping"; "if controller is on navi mode, and i click the button bound to click, it should click. if controller is on gamepad mode, clicking x confirms (or circle as confirm thats configurable toggle)" | state UI-5 and UI-4, 2026-11-05; nav brief answer 2 | runtime | journeys in `journey/tests/verbs.rs` and `popup_verbs.rs`; the daemon rejects `[gamepad.navi.studio]` |
| UX-R-029 | Give the popup eight verbs (up, down, left, right, confirm, next, previous, close). Each verb accepts a list of keys and buttons, is editable in the studio, and works in every mode, including dummy mode. | "it should be able to accept multiple inputs"; "these popup binds should also be configurable in the studio"; "even if its on dummy mode, pop up should still be able to respond to gamepad inputs" | state UI-2, 2026-11-05; state popup verbs, 2026-11-04 (L970) | runtime | popup verb journeys (`journey/tests/popup_verbs.rs`) and daemon popup tests |
| UX-R-032 | Make the sticks act as a normal mouse, also while the popup is open. The popup treats that pointer as a normal mouse. | "Sticks emulate a normal mouse and move regardless of the popup" (condensed by INT) | state owner decisions 2026-11-04 (3), POP-5 | review | daemon tests for POP-5 |
| UX-R-033 | Send a button bound to a keyboard key as a normal key down and key up. The compositor does the repeating. | "least responsibility" (condensed by INT) | state owner decisions 2026-11-04 (1), DESK-1 | review | daemon tests for DESK-1 |
| UX-R-014 | Name pad buttons with PlayStation names in owner-facing text: x is cross (South), circle is East, square is West, triangle is North. | "im usually mentioning buttons in ps mapping, x is cross" | nav brief answer 5, 2026-11-05; memory `owner-pad-button-names` | review | — |
| UX-R-031 | Call shoulder sets "modsets". Each modset has exactly one activator (a single button or trigger axis `ABS_Z`/`ABS_RZ`), honoring FFXIV XHB Principle 4 ("no gesture needs more than one modifier plus one button"). Modifier names must not clash with mouse or keyboard names. (History: 2026-11-05 originally allowed composed 2–4 input activators; owner ruled 2026-12-12 to scrap multi-activator modsets for `UIH-5-OWNER`.) | "i dont like bank / mod set" (brief); "m1 m2 conflict with mouse button ... shift, alt ... confuse with keyboard"; "scrap multi activator" (2026-12-12, `UIH-5-OWNER`) | state MODSET-1, 2026-11-05 (L1004); L970, 2026-11-04; owner ruling 2026-12-12 (`UIH-5-OWNER`) | review | `validate_modsets` (`MODSET_MAX_BUTTONS = 1`) |

### Fields, numbers, and text

| ID | Rule | Owner's words | Source | Kind | Enforced by |
| --- | --- | --- | --- | --- | --- |
| UX-R-008 | Show a unit on every numeric box, and align every value the same way. Build numeric boxes only with the shared widgets. | "does these sliders not have units to display on right side of the box"; "alot of these boxes are still lacking units. and values inconsistently being aligned left and right." | state UX-36 and UX-56, 2026-10-31 | mechanical | `studio-numeric-widget` |
| UX-R-009 | Cap the slider width so that a slider does not take more space than its value needs. | "sliders take too much space"; "sliders too wide, icon should be on left side" | state UX-35 and UX-35b, 2026-10-31 | review | — |
| UX-R-010 | Let a slider span a typical range with the default near the middle. Let the value box accept every daemon-valid value outside that range. | "by default sliders should be around the middle of the bar ... all sliders and ui rule should follow this" | state UX-70, 2026-11-01; AGENTS.md "Defaults follow the owner's tuning" | review | — |
| UX-R-028 | Keep whole numbers without a decimal in value boxes, and keep a trailing decimal point while the user types. | Owner clarification, paraphrased by INT: integer text should "stay `1` rather than becoming `1.0`" | state GS-03/GS-04, 2026-10-29 | review | — |
| UX-R-011 | Validate each value at its input against the daemon validator, in the daemon's wording. Seed new items with valid values. Keep Save disabled while a field is invalid, and count the invalid fields. Show the message as UX-R-001 says. | "Add binding" must not seed an empty "Choose action" row (screenshot) | AGENTS.md "Design principle: validate at the input, seed valid defaults"; state UX-72, 2026-11-02 | review | studio validation unit tests |
| UX-R-012 | Make labels and tooltips state facts about a control. Do not write design principles, tuning rationale, or "why this default" text into them. | "remove these texts they are slop. those are current working principles i outline while designing, not meant to be written out." | state UX-54, 2026-10-31; AGENTS.md "i18n" | mechanical | `ux-label-rationale`; i18n test `descriptions_state_function_not_slider_design_notes` |
| UX-R-021 | Use only glyphs that the studio font has. Use text or painted icons for the others. | — (owner screenshots of box glyphs) | AGENTS.md "Font glyphs" | mechanical | `studio-glyph` |
| UX-R-020 | Take studio colours from the palette in `style.rs`. Do not add literal colours elsewhere. | "approve, fold into the plan" (UIH-2: palette-literal ratchet) | UIH plan UIH-2, 2026-11-04 | mechanical | `ux-palette-literal` |

### Page content and structure

| ID | Rule | Owner's words | Source | Kind | Enforced by |
| --- | --- | --- | --- | --- | --- |
| UX-R-006 | Draw the dock keyboard with near-square keys, in the same proportions as the Keyboard page's key drawing. | "the keyboard is too wide ... it should be square like [Keyboard page Key drawing]" | state UXF-1, 2026-11-05 | review | width part: `ux_nothing_wider_than_the_page` |
| UX-R-013 | Hide the pointer and scroll options while their enable switch is off. Expand the card when the switch is on. | "if pointer and scrollwheel enable box is disabled, hide their options. the box should expand to show when enabled." | state UX-09, 2026-10-29 | runtime | `analog_hides_pointer_and_scroll_options_while_disabled` |
| UX-R-015 | Do not add a learning overlay. The layered Buttons drawing is the only place that shows modset bindings. | "lets remove the learning overlay altogether thats bloat in both interaction, ux, visual and overhead." | state OVR-1, 2026-11-05; nav brief answer 4 | review | — |
| UX-R-016 | Put behaviour before looks. The studio is set up once and then left alone: it must be intuitive, calm, and not scattered. Put visual effort on the popup and its tweak surfaces. | "a lot of our focus are in the behaviour stuffs not necessarity the ui looks"; "this is looking too busy and scattered at the same time." | UIH plan owner direction, 2026-11-04; state UXF-5, 2026-11-05; memory `ui-priorities-and-ffxiv-reference` | review | — |
| UX-R-024 | Show each control once. Remove duplicate controls and redundant sections. Show modsets as layers over the Base drawing. | "there is also duplicate item here why are there 2 box to select"; "make the whole section no redundant ux wise"; "putting mod set as an extra layer on top of the base display" | state UX-27 and UX-44, 2026-10-31; UI-3, 2026-11-05 | review | — |
| UX-R-026 | Put settings of the same concern on one tab. | "merge the panel and placement tab. they are same concerns. behaviour, peek and animation also same concern." | state 2026-10-28 (L94) | review | — |
| UX-R-022 | Give each card a chevron that collapses it. Keep the collapsed state between runs. | "each section should have a chevron to collapse to hide the section to save space and concerns" | state UX-66, 2026-10-31 | review | — |
| UX-R-027 | Derive link lines and structure from the current config, not from fixed positions. | "our lines and structures should be dynamic" | state UX-46, 2026-10-31 | review | — |
| UX-R-030 | Use FFXIV cross hotbar principles as a behaviour reference only. Keep the input model small. | "those are just reference we are not bringing the whole full suite there are not 32 different buttons to press to navigate a desktop." | UIH plan rev 3, 2026-11-04 | review | — |

### Save, preview, performance, and defaults

| ID | Rule | Owner's words | Source | Kind | Enforced by |
| --- | --- | --- | --- | --- | --- |
| UX-R-017 | Make Manual save and Hot save exclusive, and keep the chosen mode between runs. Show pending changes with old and new values beside the footer. Open TOML in an external editor; never embed it. | "hot save and save button should be exclusive"; "hot save should persist so i dont get confused why things dont apply after restart"; "that button should just open the toml in an external notepad" | state UX-41, UX-42, UX-43, UX-44, 2026-10-31 | review | — |
| UX-R-018 | Keep editing smooth: no whole-model work per frame, colour pickers commit on release or every 50 ms, and saves and preview renders run off the UI thread. | "the selection cause a lot of stutter when tweaking. color picker is too laggy even when hot save is off." | state UX-48, 2026-10-31; AGENTS.md "Studio performance" | review | — |
| UX-R-019 | Render the preview with the real popup code, at parity with the real popup. Keep the last frame while a new one renders; never blank it. | "we want the preview to actually use the real pop up code as an extra instance"; "this thing just closes the preview on every change" | state UX-49, UX-50, UX-52, 2026-10-31 | mechanical, review | `studio-daemon-boundaries` (renderer boundary); review for visual parity |
| UX-R-025 | Make the owner's tuned values the defaults. The full-pull cap defaults to 1.0. | "my currently tuning values will become the default"; "cap default should be 1" | state UX-55 and UX-45, 2026-10-31 | runtime, review | `gamepad::tests::defaults_are_valid` (`full_pull == 1.0`, `scroll_full_pull == 1.0`), `slider_typical_ranges_centre_their_daemon_defaults`; review for future tuning |
| UX-R-034 | Never write to the controller from Hot save. Ask for an inline confirmation before a write to controller hardware. | "this ui is not meeting standards already. send it to redo" (scope set by INT) | state UX-77, 2026-11-02 | runtime, review | `flydigi::tests::hot_save_never_queues_a_controller_write`; review for confirmation UX |

### Copy (owner, 2026-11-06)

Priority order: UX-R-035, then UX-R-036, then UX-R-037 (UX-R-038).

| ID | Rule | Owner's words | Source | Kind | Enforced by |
| --- | --- | --- | --- | --- | --- |
| UX-R-035 | Show nothing twice in one view: label, value, heading, tooltip, hint bar, and chip text each say a thing once. This rule has the highest priority of the copy rules. | "remove redundants" | state COPY rules, 2026-11-06 | mechanical | `ux-copy` (hover restates its label); review for the rest |
| UX-R-036 | Name a control after its config key, in words and without the section prefix: `allow_column_join` is "Allow Column Join", `prio_accel` is "Prio Accel". Deviate only through the exceptions list with a reason. | "prefer plain config if its self explanatory enough (prio_accel, cancel, etc). this will also help with looking at code and comparing and mental reference" | state COPY rules, 2026-11-06 | mechanical | `copy_lint` (`catalog_copy_is_clean`: label equals the key words; `LABEL_KEY_EXCEPTIONS`) |
| UX-R-037 | Use Title Case for labels, headings, tabs, buttons, and chips. Use sentence case for any note that remains. Keep acronyms and brands as written: D-pad, LT, RT, RGB, LED, FlyDigi. | "proper case" | state COPY rules, 2026-11-06 | mechanical | `copy_lint` (`catalog_copy_is_clean`: Title Case, `CASE_BUDGET`) |
| UX-R-038 | When copy rules conflict, redundancy beats config naming, and config naming beats case. | owner's priority order: redundants, plain config, proper case (INT tie-break, accepted "lets go with that") | state COPY rules, 2026-11-06 | review | — |
| UX-R-039 | Keep a config abbreviation when the key is the name the owner would use (`prio`, `accel`, `decel`). Expand it only when the key is unreadable. | accepted INT default #4, "lets go with that" | state COPY rules, 2026-11-06 | review | glossary `copy-glossary.toml` |
| UX-R-040 | Fix an unreadable config key by renaming the key in the daemon (no migration before the first production deploy), not by labelling it differently. Note (Panel-first onboarding): **Panel** maps to `[popup]` / `[panel]` (serde alias preserved for v0.3.0 compatibility). | accepted INT default #5 | state COPY rules, 2026-11-06 | review | — |
| UX-R-041 | Name cards and tabs after the TOML table. Show no heading that repeats the name of its tab or card. Note (Panel-first onboarding): **Panel** maps to `[popup]` / `[panel]` (serde alias preserved for v0.3.0 compatibility), and **Bars** is promoted to a top-level rail section for `[bars]` / `bars_enabled`. | accepted INT default #7 | state COPY rules, 2026-11-06 | review | — |
| UX-R-042 | Use one term per concept. `copy-glossary.toml` lists the allowed term and the rejected alternates. Use the config's word when it has one. | accepted INT default #6 | state COPY rules, 2026-11-06 | mechanical | `copy_lint`, `ux-copy` (rejected alternates in the catalog and in literals; `copy-glossary.toml`) |
| UX-R-043 | Show no hover text by default. A hover text exists only when it states one fact the label cannot: a side effect, a special value ("0 disables"), a consequence ("needs restart"), or a constraint beyond the widget. Every catalog tip carries its reason tag. | accepted INT default #8 ("hover text is opt-in and needs a reason") | state COPY rules, 2026-11-06 | mechanical | `copy_lint` (tip without a non-Legacy reason; `LEGACY_TIP_BUDGET` per page) |
| UX-R-044 | Write a hover text as one sentence of at most 60 characters with no trailing full stop. | accepted INT default #9 | state COPY rules, 2026-11-06 | mechanical | `copy_lint`, `ux-copy` (length, sentences, trailing full stop; `LEGACY_TIP_SHAPE_BUDGET`) |
| UX-R-045 | Never show a raw identifier (`BTN_*`, `KEY_*`, `ABS_*`) next to its friendly name. Show raw codes only where the code is the content, such as the Diagnostics page. | accepted INT default #10; owner flagged "D-pad right (BTN_DPAD_RIGHT)" shown twice | state COPY rules, 2026-11-06 | mechanical | `copy_lint`, `ux-copy` (raw identifier outside the Diagnostics allow-list) |
| UX-R-046 | Make a marker explain itself. Write no legend text for a dot, colour, or badge. Do not mark changed bindings with a dot: their differing text and the enabled refresh icon state the fact. | owner flagged "Blue dot: differs from the default." as slop; accepted INT default #11; dot removed in UXD-1 | state COPY rules, 2026-11-06 | mechanical, runtime | `ux-copy` (legend-note literal); `ux_lint` (no legend note) |
| UX-R-055 | Keep the dock header geometry fixed. Title, search, trash, refresh, Close, and Reset sit in slots that do not move with the selected control, the selected situation, or the default value; only the title text elides. | owner: "ui contract demands stable component not moving unexpectedly" | state UXD-1, 2026-11-06 | runtime | `dock_header_slots_keep_their_rects_across_controls_and_situations` |
| UX-R-047 | Show a banner or empty state on one line and only when the user has something to do. Say what to do, not what went wrong. | accepted INT default #12 | state COPY rules, 2026-11-06 | review | — |
| UX-R-048 | Name an action with a verb ("Add Modset", "Delete") and a state with a noun. Write no "Click to…", no trailing ellipsis, and no trailing colon. | accepted INT default #13 | state COPY rules, 2026-11-06 | mechanical | `copy_lint`, `ux-copy` (banned patterns) |
| UX-R-049 | Name dialog buttons after the action, not OK and Cancel. Keep the default focus on the safe choice. | accepted INT default #14 | state COPY rules, 2026-11-06 | review | journey tests for dialogs |
| UX-R-050 | Show units through the shared numeric widget as `ms`, `px`, `%`, `x`. Never type a unit into a label. | accepted INT default #15; AGENTS.md numeric boxes | state COPY rules, 2026-11-06 | mechanical | `studio-numeric-widget`; `copy_lint`, `ux-copy` (unit text in a label) |
| UX-R-051 | Keep a label to at most 24 characters and a hover text to at most 60. Exceptions need an entry on the allow-list with a reason. | accepted INT default #16 | state COPY rules, 2026-11-06 | mechanical | `copy_lint` (`copy-allow.toml`; the cap applies to catalog labels) |
| UX-R-052 | Keep FlyDigi byte fields in the Advanced section under the vendor's names, without descriptions. Keep their limits and units. | accepted INT default #17 | state COPY rules, 2026-11-06 | review | — |
| UX-R-053 | Name pad buttons with PlayStation names: Cross, Circle, Square, Triangle, L1, R1, L2, R2. | owner uses PlayStation names (memory `owner-pad-button-names`); accepted INT default #18 | state COPY rules, 2026-11-06 | mechanical | `copy_lint`, `ux-copy` (glossary) |

## Superseded and dropped demands

These are not rules. They stay listed so they do not come back.

| Demand | Replaced by | Source |
| --- | --- | --- |
| The studio binding takes priority inside the studio (CS-8, "within the studio the studio bind takes prio"); the "In the studio" tab | UX-R-005: no studio mapping | state UI-4, UI-5, 2026-11-05 |
| "Keep these controls?" probation (CS-9) | Dropped: "skip that. its probably overengineering" | state 2026-11-04 (L960) |
| "Show learning overlay" and its settings (UX-85, UX-102) | UX-R-015: no learning overlay | state OVR-1, 2026-11-05 |
| Bank 1 / Bank 2 / Bank 1+2 names; `mod1/mod2/mod12` keys | UX-R-031: modsets (amended 2026-12-12 to single activator) | state MODSET-1, 2026-11-05 |
| Multi-activator / composed modsets (2–4 inputs, `LB+RB`, `LT Pull+RT Pull`) | UX-R-031 (amended 2026-12-12): single activator per modset, honoring FFXIV XHB Principle 4 (`UIH-5-OWNER`) | "scrap multi activator" (owner, 2026-12-12) |
| LL / RR double-tap sets; L>R and R>L as separate sets | One L+R set, then modsets | state owner decisions 2026-11-04 (2) |
| Holds as a separate feature | Folded into modsets: "[Holds] should be folded in so they dont overlap." | state 2026-11-05 (L1010) |
| Set tabs on the Buttons page (UX-105) | Modsets as layers over Base (UX-R-024) | state UI-3 / S5, 2026-11-05 |
| Slider range equals the daemon range | UX-R-010: typical range, wider typed values | state UX-70, 2026-11-01 |
| Full-stop toggle for the brake (UX-22) | A decel floor of 0 is the full stop: "why do we not just treat 0 as full brake why making a redundant tickbox" | state UX-26, 2026-10-31 |
| "Set by theme <file>; this value is ignored" note | Style edits write the selected theme file | state UX-60 clarified, 2026-11-01 |
| Conflict banners and the "Automatic (legacy)" picker (UX-01 design) | UX-R-001: red borders and hover text | state 2026-10-29 (L365, L370) |
| Validation message shown under the field (AGENTS.md, UX_SPEC.md, CONFIG_STUDIO.md wording) | UX-R-001: hover card; validation itself stays at the input (UX-R-011) | state UXF-3, 2026-11-05 |
| Inline TOML view | External editor or file manager (UX-R-017) | state UX-42, 2026-10-31 |
| Confirm = circle (East) on PlayStation layouts | Cross confirms by default; circle by a toggle | nav brief answer 2, 2026-11-05 |
| Pointer/Focus state machine for the studio (nav design 3.5) | The ring is the only verb focus; hover stays plain hover | nav brief answer 2, 2026-11-05 |
| Separate pointer/scroll and pedal pages (UX-24) | One Analog tab with Acceleration on the right, no tabs (UX-65) | state UX-24, UX-30, UX-65, 2026-10-30/31 |
| UX-12 pedal design 02ab806; UX-20 separate charts under Sync for pedals | CS-V4 design; one shared pedal chart under Sync (UX-23) | state 2026-10-30 |
| Icon variants UX-83, UX-90 | Axis-true icons from one icon pack (UX-106) | state UX-106, 2026-11-02 |

## Review checklist

Use this list when you review studio UI work. A check cannot decide these
items. Attach a headless render (`render_studio_png`, see AGENTS.md) of
each changed page.

- [ ] UX-R-016: The page looks calm. No item is there only for decoration. Related controls sit together, aligned to one grid.
- [ ] UX-R-024: Each control appears once. No section repeats another section.
- [ ] UX-R-006: The dock keyboard keys are near square and match the Keyboard page drawing.
- [ ] UX-R-009: Sliders are no wider than the cap. Gauges and icons sit left of their labels.
- [ ] UX-R-013: A disabled pointer or scroll card shows only its header.
- [ ] UX-R-023: Selecting a control does not move the page. The docked editor keeps its reserved height.
- [ ] UX-R-012: Every new label and tooltip states a fact. Read the prose, not only the lint result.
- [ ] UX-R-014: Owner-facing button names are PlayStation names.
- [ ] UX-R-010, UX-R-025: New sliders have a typical range with the default near the middle, and owner-tuned defaults.
- [ ] UX-R-011: New "Add" actions create valid items. Save stays disabled while a field is invalid.
- [ ] UX-R-017, UX-R-018: Save behaviour and editing speed have not changed for the worse.
- [ ] UX-R-019: The preview still uses the real popup renderer and never blanks.
- [ ] UX-R-015: No learning or hint overlay came back.
- [ ] UX-R-030, UX-R-031: A new input feature keeps the model small and uses modset terms.
- [ ] UX-R-032, UX-R-033, UX-R-034: Pad behaviour and controller writes match the rules (needs a live pad).
- [ ] UX-R-035 to UX-R-053: Read new copy against the copy rules. A new label needs no hover text unless it carries one of the four facts.
- [ ] UX-R-054: New layout code is authored in baseline points, not screenshot pixels. A width breakpoint below 1536 logical px has a reason to exist, and the page passes the four canonical lint sizes.
- [ ] UX-R-055: A changed selection, situation, or default leaves the dock header slots where they were; the title elides instead of pushing them.
