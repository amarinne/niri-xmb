# Config Studio UX Redesign

Design pass for the Controller section of the niri-xmb Config Studio.
Target revision: `c9ec68a` (main). No product code is changed by this document.

The companion wireframe is [`CONFIG_STUDIO_UX_WIREFRAME.html`](CONFIG_STUDIO_UX_WIREFRAME.html).
It is a static reference for spacing and grouping, not a source of behaviour;
this document is authoritative where they differ.

## 1. Goals and non-goals

Goals:

1. One exclusive input source per consumer (pointer, scroll). A stale D-pad bind can never
   keep moving the cursor after a stick is selected.
2. Scroll behaves like pointer: continuous while held, deadzone, response curve, trigger
   acceleration/deceleration, clean release.
3. Graphs and live visualisations live on the left, below the controller map; numeric
   controls live on the right.
4. One merged control area on the right with no duplicated pointer/scroll fields.
5. Each section carries the icon of the thing it configures.

Non-goals:

- No change to popup, peek, bar, keyboard, drag-and-drop, or XMB renderer behaviour.
- No redesign of the non-Controller sections.
- No new input hardware support (paddles/gyro stay out of scope).
- No change to a config that the user has not edited in the studio.

## 2. Current-state audit

What exists today (`crates/niri-xmb-config-studio/src/main.rs`):

| Area | Current behaviour | Problem |
| --- | --- | --- |
| Layout | Two columns: stage card left, tab card right (`controller_section`). Tabs: Bindings & Layers, Analog & Curves, Diagnostics, Device Settings. | Graphs are on the right; the owner wants them left. Four tabs split related work. |
| Pointer source | `pointer_control_source` infers Left/Right/D-pad/Other; `ControlSource::Other` is selectable but does nothing. | "Other" is a dead option. Inference checks only `BTN_DPAD_UP`, so a partial D-pad bind is reported as a full D-pad source. |
| D-pad assignment | `set_pointer_control_source(Dpad)` writes the four `pointer.move-*` binds. Stick selection writes `pointer.stick` only. | Old D-pad binds survive. The daemon adds held Move bindings to stick motion (`navi.rs::tick`), so both drive the cursor. |
| Scroll | `navi.rs::tick` integrates the scroll stick through a remainder with its own `scroll_accel`. `pointer.scroll-up/down` presses emit one step in `button_event`/`action_event`. | No response curve, no continuous hold for the button path, so scroll does not match pointer. |
| Scroll config | `scroll_enabled`, `scroll_stick`, `scroll_deadzone`, `scroll_speed`, `scroll_invert_y`, `scroll_accel` exist. | Setup is split: enable/invert appear only in the Bindings pods, deadzone/speed only in the Curves tab, accel only inside the trigger group. |
| Duplication | Pointer/scroll fields render in `pointer_pod_ui` + `scroll_pod_ui` and again in `controller_curves_body` → `pointer_fields`. | Two edit surfaces for one value; different subsets of fields in each. |
| Graphs | `controller_curves_body` holds the trigger graphs, point inspector and presets. | Owner asked for them left; the accel/decel meter row was removed from the current build. |
| Context writes | D-pad assignment in the XMB context writes to `gamepad.navi.bindings` instead of `gamepad.buttons`. | Editing XMB silently changes Navi base. |
| Undo | `sync_history` snapshots the whole model once per changed frame, 50 entries. | Fine as-is; a source switch must stay one frame / one undo step. |
| Icons | `draw_cursor_icon`, `draw_scroll_wheel_icon` exist. | Used only in pod headers; the numeric sections and graphs have no icon. |

Daemon facts that constrain the design (`crates/niri-xmb/src/gamepad/navi.rs`):

- `tick` runs every 8 ms, clamps `dt` to 50 ms, applies a radial deadzone to the pointer stick,
  shapes it with `pointer.curve`, adds the sum of held `NaviAction::Move` directions, clamps to
  `[-1, 1]`, multiplies by `pointer.speed * accel * dt`, and clamps each axis to `pointer.max_step`.
- Scroll reads only the Y axis of `scroll_stick`, applies a 1-D deadzone, multiplies by
  `scroll_speed * scroll_accel * dt`, and accumulates into `scroll_remainder`.
- `pointer.move-*` already uses the hold/press model (no jump on press).
- `pointer.scroll-up/down` is the only directional action still emitted once per press.

## 3. Decisions

### D1 — Persist an explicit source per consumer

Add two enum keys, defaulting to the legacy additive behaviour:

```toml
[gamepad.navi.pointer]
source = "auto"          # "auto" | "stick" | "dpad"; default "auto"
scroll_source = "auto"   # "auto" | "stick" | "dpad"; default "auto"
```

Daemon semantics:

| `source` | Stick contributes | `pointer.move-*` contributes |
| --- | --- | --- |
| `auto` | yes | yes (today's behaviour) |
| `stick` | yes | no |
| `dpad` | no | yes |

`scroll_source` uses the same table with the scroll stick and `pointer.scroll-up/down`.

Why a persisted key and not only binding cleanup:

- Cleanup alone cannot express D-pad-only: the schema has no "no stick" value, and the daemon
  always reads the configured stick. Without a gate, choosing D-pad leaves the stick live.
- `auto` keeps every existing config bit-for-bit compatible. The studio never writes `auto`
  during a source change; it writes `stick` or `dpad`, so configs edited in the new UI become
  unambiguous. `auto` remains valid for hand-written additive setups.
- Conflicts stay a studio concern. `config-check` must not reject `auto` + D-pad binds.

### D2 — Clean bindings as well as gating

Selecting a stick removes the four `pointer.move-*` entries in the map being edited, so the
saved file matches the selected source. Selecting D-pad writes all four (scroll: up/down).
Confirmation is required when the same map has non-pointer actions on those codes, or when
other Navi maps (layers) contain Move bindings; the dialog lists them. Removal is a normal
model mutation and therefore one undo step.

### D3 — Scroll parity with opt-in defaults

Add one key:

```toml
scroll_curve = 1.0   # 0.05-5.0; 1.0 is linear and matches current behaviour
```

Scroll then uses: 1-D deadzone (scroll has one axis, so the pointer's radial deadzone does not
apply), `scroll_curve`, `scroll_speed`, `scroll_accel`, invert, remainder. No `scroll_max_step`:
`max_step` protects against pointer jumps; scroll already quantises through the remainder, and a
per-tick clamp would only distort accumulated steps.

D-pad scroll becomes continuous by removing the one-shot emission for held directions and
integrating them in `tick`, but a press still credits one step so a quick tap behaves as today.
This is the smallest change that gives hold semantics without regressing taps.

### D4 — Layout

```
┌ Controller section ─────────────────────────────────────────────────────────────┐
│ LEFT (44%, min 420)                    RIGHT (remaining)                        │
│ ┌ Controller card ─────────────────┐   ┌ Control card ────────────────────────┐ │
│ │ device · template · live map    │   │ [Bindings & Layers] [Diagnostics]     │ │
│ │ paddles                          │   │ [Device Settings]                     │ │
│ │ selected control · binding editor│   │                                       │ │
│ └─────────────────────────────────┘   │ ┌ Pointer  (cursor icon) ───────────┐ │ │
│ ┌ Analog Response card ───────────┐   │ │ source · stick · knobs · accel    │ │ │
│ │ Trigger Speed Dynamics meter    │   │ └───────────────────────────────────┘ │ │
│ │  LT brake ▓▓░░  RT gas ▓▓▓▓     │   │ ┌ Scroll  (wheel icon) ─────────────┐ │ │
│ │ net multiplier                  │   │ │ source · stick · knobs · accel    │ │ │
│ │ [Pointer graph] [Scroll graph]  │   │ └───────────────────────────────────┘ │ │
│ │ trigger speed graphs + points   │   │ ┌ Conflict banner (only when set) ──┐ │ │
│ │ point inspector                 │   │ └───────────────────────────────────┘ │ │
│ └─────────────────────────────────┘   │ context pills + binding rows          │ │
│                                       └───────────────────────────────────────┘ │
└─────────────────────────────────────────────────────────────────────────────────┘
```

- Remove the `Analog & Curves` tab. `ControllerTab` becomes `Bindings`, `Diagnostics`,
  `Device`.
- Left card is independently scrollable so a tall graph panel never pushes the map off screen.
- Below 960 px the two columns stack: controller card, analog panel, control card.
- Inside the right card, pointer and scroll stack below 520 px; binding tables already stack.
- The selected-control inspector stays under the map: it is the "what am I editing" anchor.

### D5 — Merge and prune

| Keep (right card) | Remove / move |
| --- | --- |
| One Pointer group: enabled, source, stick, deadzone, curve, speed, max step, invert Y, accel/decel, smoothing | Pod headers and the `∿ Curves` jump button |
| One Scroll group: enabled, source, stick, deadzone, curve, speed, invert Y, accel/decel, smoothing | The duplicate deadzone/speed render in the Curves tab |
| Trigger group: presets, trigger deadzone, trigger curve, speed SOCD, trigger points list | Wireframe-only controls that do not exist in the schema: scroll threshold, scroll repeat, horizontal invert |
| Context pills, conflict banner, binding rows, add binding | The separate "Motion"/"Scroll" sub-headings on narrow layouts (labels already carry the prefix) |
| Graphs, meter, point inspector (left) | `ControlSource::Other` from the source picker; show "Custom" read-only instead |

The accel/decel knobs move under their own consumer (pointer or scroll) instead of living in one
shared trigger group, because they are applied per consumer. Trigger shape/preset/SOCD settings
remain shared and move to the right card's Trigger group. The trigger graphs stay paired because
they share the trigger shape.

## 4. State model

```text
ConsumerState (pointer | scroll)
  source:  Auto | Stick | Dpad        // persisted; Auto is legacy
  stick:   Left | Right               // pointer.stick / pointer.scroll_stick
  enabled: bool
  accel:   { enabled, decel_floor, boost_cap, smoothing_ms }

Derived per consumer
  effective_source:
    explicit Dpad  -> Dpad
    explicit Stick -> Stick
    Auto + Move/Scroll binds in the base map -> Mixed (legacy)
    Auto + none    -> Stick
  stick_live    = enabled && effective_source != Dpad
  buttons_live  = enabled && effective_source != Stick
```

Conflicts are computed from the model on every frame; nothing extra is persisted.

| ID | Condition | Severity | Actions |
| --- | --- | --- | --- |
| `C1` | `source = auto` and Move/Scroll binds exist in the base map | Warning | Use D-pad · Use stick (clear binds) · Keep additive |
| `C2` | `source = stick` and any Navi map still contains the consumer's direction binds | Warning | Clear binds · Switch to D-pad |
| `C3` | `source = dpad` and only some direction binds exist in the base map | Error state for the group | Populate missing binds |
| `C4` | Pointer and scroll are enabled and resolve to the same stick | Warning | Move scroll to the other stick · Disable scroll hold |
| `C5` | `source = dpad` and the stick field still names a stick | Info | "Stick parked while D-pad is the source" |
| `C6` | A move/scroll action is bound to a non-D-pad code in the base map | Info | "Custom digital source" (read-only) |

`C1`/`C2` are not daemon errors: `auto` keeps working exactly as before. They exist so the studio
never presents an ambiguous setup as intentional.

Conflict banner content: icon of the affected consumer, one-sentence cause, the concrete keys
that will change (`gamepad.navi.bindings.BTN_DPAD_UP`, …), and at most two action buttons plus
`Review binds` which switches the context pill to the first affected map.

### Reset and undo

- `Reset pointer` / `Reset scroll` replace the consumer's fields with `Default` values except
  `source` (explicit source is kept) and `accel.enabled`. One confirmation, one model mutation,
  one undo step.
- Source switches mutate only JSON paths; `sync_history` already coalesces a frame into one
  entry. No new undo system.
- `Revert` restores the loaded model and clears history through the existing `load` path.
- Hot save, when enabled, runs after the same single mutation; a source switch can never leave
  a half-applied state.

## 5. Interaction flows

### F1 — Choose D-pad for pointer

1. User opens the Pointer group and picks `D-pad` in Source.
2. Studio collects the four codes already bound in the active map.
3. If any code currently holds a non-pointer action, show `Replace 3 bindings in Navi base?`
   listing `BTN_DPAD_UP → niri.focus-window-prev`, etc.
4. On confirm: write `pointer.source = "dpad"`, set the four `pointer.move-*` entries, keep
   `pointer.stick` untouched, select the D-pad hotspot, show banner `C5` ("Left Stick parked").
5. Toast: `D-pad drives the pointer · Undo`.
6. If other maps (layers) still contain Move binds, banner offers `Review binds`; no automatic
   deletion there, because a layer bind is scoped to its hold.

### F2 — Choose a stick after D-pad

1. User picks `Left Stick` or `Right Stick`.
2. Studio writes `pointer.source = "stick"`, `pointer.stick = left|right`, and removes the four
   Move entries from the active map.
3. If other maps contain Move entries, confirm first: `D-pad pointer movement also exists in
   2 layers` with the map/code list and three choices: `Remove them` (recommended),
   `Keep them but disable` (the gate makes them inert; banner `C2` stays), or `Cancel`
   (no source change at all).
4. Toast: `Left Stick drives the pointer · 4 D-pad binds removed · Undo`.
5. Banner `C2` disappears; the graph footer switches to the chosen stick.

### F3 — Choose D-pad for scroll

Same as F1 with up/down only. Left/right are left untouched and shown as `Unassigned`; they are
not part of the scroll contract. If left/right already hold pointer Move actions in the same map,
the banner warns that D-pad now serves pointer and scroll; separating them requires choosing a
stick for one consumer (`C4`).

### F4 — Resolve a legacy conflict on load

1. Config with `source = auto` and D-pad Move binds loads.
2. The Pointer group shows source `Automatic (legacy)` and banner `C1`.
3. `Use D-pad` writes `source = "dpad"` only. `Use stick` runs F2. `Keep additive` writes
   `source = "auto"` explicitly and dismisses the banner for this session.
4. No toast on load; the studio never mutates a config merely by opening it.

### F5 — Scroll hold

1. With `scroll_source` resolving to D-pad, holding Up sends `pointer.scroll-up`.
2. On press the daemon emits one step (tap credit), then each tick adds
   `direction * shape(deadzone) * scroll_speed * accel * dt` to the remainder.
3. LT slows and RT speeds the hold through `scroll_accel`, using the shared trigger shape.
4. Release removes the direction; the next tick contributes zero. A pending remainder still
   emits once it reaches 0.01 steps, so a release never strands a partial step.

### F6 — Edit a trigger point

Unchanged from today's graph: double-click to add, drag to move, right-click to delete. The graph
moves to the left panel; the point inspector and preset buttons move to the right Trigger group.
Inline validation text stays adjacent to the numeric inputs on the right.

### F7 — Save, revert, reload

Saving writes only changed paths (existing patch). A source switch adds `pointer.source` and may
remove four binding keys. Reloading the saved file must reproduce the same resolved source with
no banner. Reverting returns to the last loaded source and bindings.

## 6. Data and schema changes

### Config (`crates/niri-xmb/src/config.rs`)

```rust
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerSource {
    #[default]
    Auto,
    Stick,
    Dpad,
}
```

`GamepadPointerConfig` additions:

| Key | Type | Default | Validation | Notes |
| --- | --- | --- | --- | --- |
| `source` | `PointerSource` | `auto` | serde enum | Pointer consumer only |
| `scroll_source` | `PointerSource` | `auto` | serde enum | Scroll consumer |
| `scroll_curve` | `f32` | `1.0` | finite, `0.05..=5.0` | Applied to the deadzoned scroll axis |

No key is renamed or removed. `scroll_enabled` and `scroll_invert_y` stay as they are.

### Daemon (`crates/niri-xmb/src/gamepad/navi.rs`)

- `PointerRuntime` carries `source`, `scroll_source`, `scroll_curve`.
- `tick`:
  - `stick_allowed = source != Dpad`; `buttons_allowed = source != Stick`.
  - Scroll: `stick_allowed = scroll_source != Dpad`; `buttons_allowed = scroll_source != Stick`.
  - Scroll axis = `clamp(stick_y_shaped + digitals, -1, 1)` where the stick side uses
    `apply_deadzone` then `shape(value, scroll_curve)`; invert and accel are applied after the sum.
  - Digital scroll directions are collected from `self.pressed` exactly like `Move`, and each
    press keeps its one-step credit in `button_event`/`action_event`.
  - Remainder logic and the 0.01 emission threshold are unchanged.
- Pointer math, deadzone, `curve`, `max_step`, and accel are unchanged.
- No new events; `GamepadEvent` stays the same.

### Config Studio

| File | Change |
| --- | --- |
| `src/main.rs` | New two-column controller layout; `ControllerTab::Curves` removed; `pointer_pod_ui`/`scroll_pod_ui` become sections inside the right card; graphs and meter move into a new left `analog_response_panel`; `pointer_fields` merged into the right sections; `ControlSource` replaced by a source view model (keep the enum only if it still reads well, drop `Other`). |
| `src/model.rs` | Pure helpers: `consumer_state(model, consumer, context)`, `consumer_conflicts(...)`, `apply_pointer_source(...)`, `clear_direction_binds(...)`, `direction_binds(model, consumer)`, `reset_consumer(...)`. Pure functions are unit-testable without egui. |
| `src/widgets.rs` | Reuse `f32_field`, `bool_field`, `combo_field`; add a `source_selector` and `conflict_banner` widget. |
| `src/i18n.rs`, `locales/en.json` | Add keys for `gamepad.navi.pointer.source`, `scroll_source`, `scroll_curve`, the banner text, reset actions, and the new group titles. Description text doubles as hover text. |
| `config/niri-xmb.toml.example` | Document the three keys in `[gamepad.navi.pointer]` with the legacy note. |
| `CONFIG_STUDIO.md` | Update the Controller paragraph: left analog panel, right merged groups, exclusive source, scroll hold. |
| `UX_SPEC.md` | Add a "Navi source exclusivity" paragraph and extend the scroll paragraph with curve/hold/release rules. |

Do not touch `crates/niri-xmb/src/gamepad.rs`-adjacent files beyond `navi.rs`; the root-only
formatting commit is unrelated and stays intact.

## 7. Migration plan

| Phase | Scope | Ships independently | Depends on |
| --- | --- | --- | --- |
| P1 | Schema + daemon: three keys, validation, example TOML, source gating, scroll curve, continuous scroll hold, daemon tests | Yes; old configs behave identically | — |
| P2 | Layout: two-column rework, remove Curves tab, left analog panel with meter/graphs, right merged groups, pruning, icons | Yes; reads only existing keys | — |
| P3 | Source flow: selector, conflict computation, cleanup + confirm, reset, undo verification, XMB write fix | Yes | P1 |
| P4 | Polish: live markers, narrow stacking checks, hover text, doc/wireframe alignment | Yes | P2, P3 |

P2 and P1 can proceed in parallel. P3 must not land before P1, otherwise the studio would write a
key the daemon ignores. If only one phase can land, ship P1: it fixes the runtime conflict even
with the old layout.

Compatibility rules:

- Omitting `source`/`scroll_source` yields `auto`, which reproduces current motion exactly.
- Omitting `scroll_curve` yields `1.0`, which reproduces the current linear scroll.
- A config written by the new studio always carries explicit `stick`/`dpad`, so its behaviour
  does not depend on inference.
- Existing `pointer.scroll-up/down` taps still emit one step.

## 8. Test plan

### Daemon (`cargo test -p niri-xmb`)

| Test | Asserts |
| --- | --- |
| `pointer_source_stick_ignores_move_bindings` | Held `BTN_DPAD_UP` with `source = stick` emits no motion; stick motion still does. |
| `pointer_source_dpad_ignores_stick` | Deflected stick with `source = dpad` emits no motion; held D-pad does. |
| `pointer_source_auto_keeps_additive_legacy` | Stick + D-pad sum exactly as before within the clamp. |
| `scroll_source_dpad_holds_continuously` | 500 ms hold emits roughly `scroll_speed * 0.5 + 1` steps and keeps accelerating with RT. |
| `scroll_tap_emits_one_step` | A press shorter than one tick still emits exactly one step. |
| `scroll_release_stops_and_flushes_remainder` | No contribution after release; a pending remainder is emitted once. |
| `scroll_curve_linear_default_is_unchanged` | `scroll_curve = 1.0` matches pre-change output at several deadzone values. |
| `scroll_curve_shapes_deadzoned_axis` | `scroll_curve = 2.0` halves mid-deflection output. |
| `pointer_scroll_source_resolve_independently` | Pointer `dpad` + scroll `stick` coexist. |

### Config (`cargo test -p niri-xmb`)

| Test | Asserts |
| --- | --- |
| `pointer_source_defaults_to_auto` | Serde default and `Default` impl agree. |
| `pointer_source_rejects_unknown_value` | A typo is a config error, not a silent fallback. |
| `scroll_curve_range_is_validated` | `0.0`, `0.01`, `5.1`, and NaN fail; `1.0` and `5.0` pass. |
| `example_config_parses_and_validates` | Shipped example with the new commented keys still passes `config-check`. |

### Studio (`cargo test -p niri-xmb-config-studio`)

| Test | Asserts |
| --- | --- |
| `pointer_source_dpad_populates_four_binds` | All four keys written in the active map. |
| `scroll_source_dpad_populates_up_down_only` | Left/right unchanged. |
| `stick_source_clears_dpad_binds_in_active_map` | Four keys removed; one undo restores them. |
| `source_switch_lists_cross_context_conflicts` | Layer Move binds are reported and only removed after confirmation. |
| `xmb_source_switch_writes_gamepad_buttons` | No write to `gamepad.navi.bindings` from the XMB context. |
| `legacy_auto_with_dpad_binds_reports_conflict_c1` | Banner state derived, model unchanged on load. |
| `shared_stick_reports_conflict_c4` | Pointer and scroll on the same stick warn. |
| `reset_consumer_is_single_undo_step` | Reset reverts in one undo. |
| `save_patch_contains_source_keys_only_when_changed` | Patch generation stays minimal. |
| `reload_round_trip_has_no_conflict` | Save then load resolves to the selected source, no banner. |

### Manual verification (record screen captures in the task report)

| ID | Steps | Evidence |
| --- | --- | --- |
| `V1` | Xbox + DS4 template, 1440 px: controller card left, analog panel directly below, right card unchanged in position. | Screenshot |
| `V2` | 960 px and 520 px widths: columns stack in order controller → analog → controls; no horizontal scroll. | Screenshot |
| `V3` | Select D-pad for pointer, then Left Stick: banner appears, binds disappear, Undo restores all four. | Screen recording |
| `V4` | Legacy config with `auto` + D-pad binds: banner C1 on load, no file write; `Use stick` resolves. | Recording + `git diff` of config |
| `V5` | Hold D-pad Up with scroll source D-pad: continuous scroll; release stops within one tick; RT changes speed; meter reflects LT/RT. | Recording |
| `V6` | Live pointer/scroll markers move with the controller and match the drawn curve. | Recording |
| `V7` | Save → external edit → Save conflict path still rechecks SHA; Revert restores source and binds. | Terminal log |
| `V8` | `cargo test -p niri-xmb`, `cargo test -p niri-xmb-config-studio`, `cargo clippy --all-targets -- -D warnings`, `scripts/check.sh` pass. | CI output |

## 9. Acceptance checklist

Every item is testable and maps to a phase. "Evidence" names the automated test or the manual
step that proves it.

### Layout

| ID | Requirement | Evidence |
| --- | --- | --- |
| `CS-LAYOUT-001` | Analog/curve visualisations, trigger graphs, and the accel/decel meter occupy one panel directly below the controller map on the left. | `V1`, `V3` |
| `CS-LAYOUT-002` | The right card holds one merged control area; tabs are Bindings & Layers, Diagnostics, Device Settings only. | Code review of `ControllerTab`; `V1` |
| `CS-LAYOUT-003` | At < 960 px the left and right columns stack; at < 520 px pointer and scroll groups stack; nothing clips. | `V2` |
| `CS-LAYOUT-004` | Each pointer/scroll field renders exactly once in the product UI. | `rg` for the field keys finds one call site each; `V1` |
| `CS-METER-001` | The meter shows LT brake and RT gas contributions, the net multiplier, and live values; it reflects the consumer selected in the trigger graph focus. | `V5` |
| `CS-CURVE-001` | Trigger graphs move with the point inspector; presets, deadzone, curve, SOCD and points remain editable on the right. | `V1`, `F6` |
| `CS-CURVE-002` | Pointer and scroll response graphs derive from the current deadzone/curve/speed and show live markers when a controller is connected. | `V6` |

### Icons

| ID | Requirement | Evidence |
| --- | --- | --- |
| `CS-ICON-001` | The cursor icon sits in the Pointer group header and the pointer graph header. | `V1` |
| `CS-ICON-002` | The scroll-wheel icon sits in the Scroll group header and the scroll graph header. | `V1` |
| `CS-ICON-003` | Icons are decorative; every group title has a hover description via i18n. | `cargo test -p niri-xmb-config-studio` i18n sync test |

### Binding flow

| ID | Requirement | Evidence |
| --- | --- | --- |
| `CS-BIND-001` | Choosing D-pad for pointer writes all four move binds in the active map; scroll writes up/down only. | `pointer_source_dpad_populates_four_binds`, `scroll_source_dpad_populates_up_down_only` |
| `CS-BIND-002` | Any ambiguous state shows a banner naming the cause, the affected keys, and at most two actions plus Review binds. | `legacy_auto_with_dpad_binds_reports_conflict_c1`, `V3` |
| `CS-BIND-003` | Choosing a stick removes the consumer's direction binds from the active map in the same undo step. | `stick_source_clears_dpad_binds_in_active_map` |
| `CS-BIND-004` | Cross-context direction binds require confirmation and are listed by map and code. | `source_switch_lists_cross_context_conflicts` |
| `CS-BIND-005` | Runtime exclusivity is guaranteed by `pointer.source`/`scroll_source`, not by UI state alone. | Daemon source tests |
| `CS-BIND-006` | XMB-context edits write `gamepad.buttons`, never `gamepad.navi.bindings`. | `xmb_source_switch_writes_gamepad_buttons` |
| `CS-BIND-007` | Source conflicts never block Save; only schema validation does. | `legacy_auto_...` + save test |
| `CS-RESET-001` | Reset pointer / Reset scroll restore defaults, keep the chosen source, and undo in one step. | `reset_consumer_is_single_undo_step` |

### Scroll

| ID | Requirement | Evidence |
| --- | --- | --- |
| `CS-SCROLL-001` | Held D-pad scroll is continuous and uses `scroll_accel` for LT/RT modulation. | `scroll_source_dpad_holds_continuously` |
| `CS-SCROLL-002` | Scroll applies deadzone then `scroll_curve`; `1.0` preserves current output. | `scroll_curve_linear_default_is_unchanged`, `scroll_curve_shapes_deadzoned_axis` |
| `CS-SCROLL-003` | A tap still emits one step; release stops contribution and flushes a pending remainder once. | `scroll_tap_emits_one_step`, `scroll_release_stops_and_flushes_remainder` |
| `CS-SCROLL-004` | Scroll source exclusivity mirrors pointer and resolves independently. | `pointer_scroll_source_resolve_independently` |
| `CS-SCROLL-005` | Pointer and scroll resolving to the same stick trigger warning C4 with a one-click fix. | `shared_stick_reports_conflict_c4`, `V5` |

### Persistence and compatibility

| ID | Requirement | Evidence |
| --- | --- | --- |
| `CS-PERSIST-001` | Patch generation writes only changed paths, including the new source keys. | `save_patch_contains_source_keys_only_when_changed` |
| `CS-PERSIST-002` | Save/reload reproduces the resolved source with no conflict banner. | `reload_round_trip_has_no_conflict` |
| `CS-PERSIST-003` | Revert restores the loaded source and bindings and clears history. | `V7` |
| `CS-MIG-001` | A config without the new keys loads and behaves exactly as before. | `pointer_source_defaults_to_auto`, daemon auto test |
| `CS-MIG-002` | Example TOML, `CONFIG_STUDIO.md`, and `UX_SPEC.md` document the keys and rules. | Diff review |
| `CS-MIG-003` | Unknown enum values are validation errors, not silent fallbacks. | `pointer_source_rejects_unknown_value` |
| `CS-MIG-004` | The unrelated root `gamepad.rs` formatting change is not modified by this work. | `git diff --stat` shows no gamepad module formatting churn |

### Quality gate

| ID | Requirement | Evidence |
| --- | --- | --- |
| `CS-TEST-001` | All automated tests listed above pass. | `cargo test -p niri-xmb -p niri-xmb-config-studio` |
| `CS-TEST-002` | Clippy is clean with `-D warnings`. | `cargo clippy --all-targets -- -D warnings` |
| `CS-TEST-003` | The repository check script passes. | `scripts/check.sh` |
| `CS-TEST-004` | No product code is included in the design-pass commit. | Commit contains only `CONFIG_STUDIO_UX_REDESIGN.md` and the wireframe if kept |

## 10. Risks and open points

1. **Layer Move binds.** A layer that deliberately maps the D-pad to pointer movement is a valid
   advanced setup. Gate it behind the cross-context confirmation; never delete layer binds
   silently. If the user keeps them while choosing a stick, the daemon gate makes them inert and
   the banner stays until they are removed or `auto` is chosen.
2. **Shared stick.** The default left/right split is the intended design. C4 warns but does not
   force a change; some users may want cursor motion while scrolling.
3. **Scroll curve default.** `1.0` is chosen to avoid a silent feel change. The UI can offer the
   pointer's curve value as a one-click match.
4. **Unknown source value.** Serde rejects it, matching the project rule that unknown presets are
   errors rather than fallbacks.
5. **Wireframe drift.** The wireframe shows mock values and three controls that do not exist
   (scroll threshold, scroll repeat, horizontal invert). They are intentionally excluded from
   this specification; treat the wireframe as layout guidance only.
