# Config Studio

Native `egui` editor for the controller and XMB TOML.

## Run

```sh
cargo build -p niri-xmb --bin niri-xmb
cargo build -p niri-xmb-config-studio
cargo run -p niri-xmb -- \
  gui \
  --config ~/.config/niri-xmb/config.toml
```

The `gui` subcommand launches the packaged studio helper and passes it the
selected config and binary paths. Use the installed `niri-xmb gui` command;
the window loads the selected TOML immediately.

Install the helper, icon, and application entry:

```sh
cargo build --release -p niri-xmb-config-studio
scripts/install-config-studio.sh
```

This installs into `~/.local` by default; set `PREFIX=/path` to override. The
entry appears as **niri-xmb Config**.

## Behavior

- **Controller:** the **Buttons** tab takes the full width as one card (see
  below); Analog, Diagnostics, and Device Settings keep the controller drawing
  beside their panel when space allows. The left
  column holds the detected-controller status, the controller map with
  hotspots, paddles, the selected-control inspector, and a dedicated **Analog
  Response** panel below it (brake/boost speed meter, pointer and scroll
  transfer graphs with live markers, shared acceleration graphs, and the point
  inspector). The right column holds the merged control area: one Pointer group
  and one Scroll group, each with its own source, stick, deadzone, curve,
  speed, invert, and trigger speed range, followed by the shared Acceleration
  group.
- **FlyDigi:** reads and writes the four on-device Vader 4 profiles. Pick a
  slot, then edit its name, the 32-key mapping table with turbo, stick and
  trigger curves, motion/gyro, body and trigger vibration, and macros. A
  separate lighting card edits that slot's advanced LED blob, including all 160
  per-unit colors. Saving backs up the previous profile and lighting first,
  verifies both read-backs, and restores the old bytes on a mismatch. USB work
  runs on a worker thread so the window never blocks while `xpad` is detached.
- **Navi source:** `Pointer` and `Scroll Wheel` each choose one source:
  `Automatic (legacy)`, `Left Stick`, `Right Stick`, or `D-pad`. An explicit
  choice writes `gamepad.navi.pointer.source` / `scroll_source` so the daemon
  never mixes the stick with stale D-pad binds. Choosing D-pad writes the four
  move binds (scroll: up/down only); choosing a stick removes them. Overwriting
  an unrelated action or removing binds from a layer asks for Replace/Remove
  confirmation and the whole switch stays one undo step. Conflict banners
  explain legacy `auto` mixes, leftover layer binds, shared sticks, and
  partial D-pad maps without ever mutating the file on load. Disabling a card
  collapses it to its header (icon, title, enable switch); enabling it expands
  its source, stick, and tuning options.
- **Buttons** is one full-width card. A fixed tab strip in the page header
  selects **Buttons**, **Analog**, **Diagnostics**, or **Device Settings** and
  stays in the same place on every tab. A segmented switch always shows
  **Base** (`gamepad.navi.bindings`), **Popup open** (`gamepad.popup`),
  **L**, and **R** (`gamepad.navi.xhb`). **LL**, **RR**, **L>R**, and **R<L**
  appear when that set has at least one binding; **Show all sets** in the
  L1 / R1 sets panel keeps all six set tabs visible. Each **Hold …** layer and
  **+ Hold** follows them, which seeds a layer from a chosen first input (a
  single-input hold unless that exact hold already exists).
  **Popup open** shows eight fixed verb rows: Up, Down, Left, Right, Confirm,
  Next, Previous, and Close. Each row edits an XKB keyboard key and a
  comma-separated list of gamepad buttons. Confirm and Close accept `auto`
  for identity-based face buttons. Each row has a Default button. All inputs
  and Default buttons are Content focus stops. Daemon validation errors appear
  beside the input and block Save. Defaults, Changes, undo, and per-field
  revert include both inputs. This situation has no popup-action picker.
  Other situations keep the controller drawing and dock. Above 820 px the
  controller drawing sits between mirrored callout columns: trigger, bumper,
  D-pad cross group, L stick, and L3 on the left; trigger, bumper, face cross
  group, R stick, and R3 on the right. Share, PS/Home, and Options sit in one
  strip under the drawing. Each cross group has four cells in visual order up,
  left, right, down. Each cell is two separate buttons, as in the callout rows:
  the layout's painted face mark next to the drawing, and the short action or
  `—` assigned to it. One click or drop target covers both. A cross group is about 235 pt wide and sits against the drawing, like the
  callout rows. A button that is held to open a page is a modifier: its row
  shows a tag with the page names, in the colour of that button, and each page
  tab carries the same colour as a bar on its bottom edge. The tag is a button
  of its own, apart from the function box: a click shows the first of its
  pages. The **Lines** chip
  turns on lines from each row to its button on the drawing, and from each
  page tab to the tag of its modifier. It is a studio preference and is off by
  default. Below 820 px the drawing stacks above the two columns. Clicking a callout
  or the drawing opens one docked editor below the drawing. The editor keeps a
  window height that is left below the page, from 300 to 312 pt, so a window
  with room for the page does not scroll, and the page does not shift when the
  selection changes. Its content scrolls only in a smaller window. The header
  row shows one painted face mark and the situation, a search field, the
  removal choice, **Default: …**, **Use as Hold…**, **Reset <control> to
  defaults**, and **Close**. Below it are the valid actions: a mouse picture
  with the buttons M1 to M5 and two arrow clusters for scrolling and for
  moving the pointer, a keyboard, and the Desktop / Niri and Popup actions.
  Desktop / Niri chips draw two frames and fill the frame the action goes to:
  workspace pairs stack vertically, window and column pairs lie side by side
  (windows are tiles of unequal width), and monitor pairs are two screens over
  a base. Move chips add an arrowhead in the filled frame. Icon parts are
  snapped to whole physical pixels, so they stay crisp at any scale. The Popup group offers only `open`. Base
  A plain click on an action only explores: it rings the action and the
  inspector line lists the buttons that use it. Right-click sets the action on
  the button the dock edits, and dragging it onto a button sets it there. The
  page and the dock are left-aligned. The keyboard has no numeric keypad, keeps
  its key shape, and is shown without a scrollbar when the dock is wide enough
  for it; otherwise it stacks under the mouse. A blue dot on a row, cell, or
  tag means the binding differs from the default; its hover text says so.
  Base removal reads
  **Nothing** because it disables the input; a Hold reads **Use Base**, and a
  set reads **Use Hold / Base** because removal falls back. A
  **Falls back to:** line names the resolved action beneath a Hold or set. The
  combo editor uses the same dock. A second click on the control, **Close**, or
  Esc closes it. An inspector inside the dock lists the Desktop, Popup, set
  overrides, and per-Hold actions.
- **L1 / R1 sets** edits the enable switch, the activation mode, the
  return-to-Base switch, the double-tap window with the shared numeric editor,
  and the learning-overlay visibility toggles. **Activation** writes
  `gamepad.navi.xhb.activation` as **Hold**, **Toggle**, or **Mixed**, and shows
  **Hold** while the key is absent. **Return to Base after a set action** writes
  `gamepad.navi.xhb.return_after_action`. The help line describes the gestures
  for the selected mode; in Toggle mode a note states that double-tap sets
  (LL, RR) apply in Hold mode. **Show all sets** is a studio preference, not a
  config key. The overlay
  and **Show between holds** switches are disabled while shoulder sets are off;
  **Show between holds** also needs the overlay. Its factual note says
  **Desktop mode only. Hidden while the popup is open.** The daemon validates
  150-500 ms; invalid text stays beside the field and blocks Save. Each set uses
  the same dock and bidirectional drag-and-drop as Base. Shoulder views use a
  four-cross grid with square slots: D-pad and face buttons per side. Click a
  slot to open the dock, drag an action into it, or drag the slot onto an action
  in the dock. The left and right headings identify their set; below the width
  of both panels at the 60 pt slot unit they stack in separate rows. Extra
  buttons remain below the grid. Base, Popup, Hold, and In the studio keep the
  controller drawing. The passive
  daemon overlay uses these slot positions and enlarges the held side.
  Unassigned actions fall through to legacy Holds and Base. L1/R1 tap actions are edited only in Base.
  **In the studio** edits the bindings used while the studio window is focused:
  unbound buttons use Base, and its Reset removes the table to restore the
  built-in keys.
- **Press together** sits above the situation switch. It edits the open-popup combo and the game/desktop toggle as
  two-input pairs, seeded with valid inputs and guarded against the same pair;
  the shared **Trigger counts as held at** slider writes
  `gamepad.navi.pointer.trigger_threshold`. The header chip reads **Defaults ·
  N changes** against the built-in defaults, **Show** lists each changed
  binding, hold, or combo with **Revert**, **Reset all** restores every
  binding, Hold, combo, and shoulder-set map in one undo step while keeping the
  shoulder-set enable, timing, and overlay settings, and **Layout** edits
  `gamepad.hints`: Auto follows the connected pad, or pins Xbox, PlayStation,
  or Nintendo glyphs.
- The dock lists actions as plain-language buttons; open combo, mode toggle,
  and hold lists use the shared input picker, so button codes never need
  typing. The hover ring and selection highlight use the same control ids as
  the drawing.
- **Trigger Lab:** the graphs and point inspector live in the left Analog
  Response panel; the **Acceleration** group (cursor + wheel icons) holds the
  shared brake/boost axis pickers, presets, pull deadzone, shape curve, speed
  SOCD, and the point list. The meter shows the configured
  brake and boost pulls, their multipliers, and the net multiplier for the
  selected consumer.
- **Acceleration graphs:** each graph plots trigger pull (0–100%) against
  speed multiplier with a ×1.0 neutral line, shades the pull deadzone, labels
  the configured brake/boost inputs directly on each curve, and marks the live
  trigger positions when a controller is connected.
- **Popup:** always-docked live preview beside the editor, panel, placements, behavior grouped into
  Input / Close when / Drop behavior, peek, animation, then theme (one
  `Theme file` dropdown listing the themes beside the config plus `(none)`,
  with `+ New theme`), colors, geometry, and bar configuration. The selected
  theme supplies the displayed style values, and a field the theme sets is
  edited in the theme file.
- **Popup preview:** on the Popup page, a Live preview card holds the daemon's
  own renderer with the edited config and the live status/snapshot, so icons,
  layout, emphasis, and hit zones match the real panel. Hovering highlights the
  same target; clicking a window or workspace sends the existing `focus-window`
  / `focus-workspace` command. Below 960 px the card stacks above the editor.
- **Controller:** the current layout with live pressed-button highlights,
  trigger bars, and each control's Desktop and Popup binding plus the hold
  layers that hold or rebind it. Live state comes from `gamepad.live` in
  `niri-xmb status` and the pushed gamepad frames.
- **Keyboard:** the full Niri keybind map read from `~/.config/niri/config.kdl`
  and its includes. The full-size ANSI board (104 keys: main block,
  navigation cluster, and numpad, square caps) scales to the available
  width and sits beside an aligned Hotkey / Action / Source table; it stacks
  below 1080 points and scrolls sideways below its minimum size. Bound keys are tinted, keys held in
  the studio light up, clicking a key filters the list, and overridden or
  duplicate binds are flagged. The search box filters by hotkey, action, or
  overlay title.
- The top command bar holds the config path and Load. The sidebar footer (a
  bottom bar in narrow windows) holds save status, Undo/Redo, Changes, the
  Manual/Hot save switch, and the Save & Restart button in Manual mode.
  Changes opens a floating patch list grouped by target file, with
  `Open preview`, `Open config`, and `Show folder` actions.
- Controller hotspots select a control and highlight its callout on the
  Buttons page. Both layouts use the same display box.
- Callouts show the selected layout's printed button and a plain-language
  action; open combo, mode toggle, and hold lists share the picker.
- Acceleration Lab's compact pedals use the same points and speed-SOCD policy;
  they are simulation, not live controller input. `speed_socd` selects `last`,
  `first`, `cancel`, `multiply`, `prio_decel`, or `prio_accel` for simultaneous
  speed inputs. This does not alter trigger bindings or hold layers; every
  trigger hold shares `gamepad.navi.pointer.trigger_threshold`.
- Below 820 px the Buttons drawing stacks above two callout columns; below
  700 px the rail becomes a top strip, and below 900/1000 px the controller,
  trigger, and appearance grids stack.

## Inline validation

- Every field is validated as it is edited, under the input itself.
  The checks call the daemon's `Config::validate_all`, so messages and
  limits match `config-check` exactly; free-text fields (output names,
  colours, lengths, device paths, axis names) are checked
  directly so one bad field never hides another.
- Widget ranges match the daemon ranges (bar size depends on edge,
  `scroll_repeat_ms` ≤ 5000, `animation.open_scale` 0.1–2.0, …).
- Sliders span a typical range centred on the daemon default, so a tuned
  value sits mid-bar; the same row's value box still accepts every value in
  the daemon range, and a value outside the bar parks the knob at the nearer
  end without changing it. Each typical range is an explicit constant from
  `niri_xmb::config::slider_typical` or the editor's own spec; curve-point
  sliders span their whole valid envelope because a point may sit anywhere.
- `Add bar` / `Add placement` seed an unused live output name (falling
  back to `eDP-1`, `HDMI-A-1`, …) and `+ Hold` seeds a valid single-input
  hold, so new items are valid on creation instead of failing at save time.
- While any field is invalid, Save and Save & Restart are disabled and
  the action bar counts the invalid fields. Choosing `(none)` in the
  `Theme file` dropdown removes the theme reference instead of writing an
  empty path.

## Save

- `Load` reads the TOML and gets the real model from
  `niri-xmb --config PATH config-json`.
- Daemon startup and `config-check` retain only the hold migrations: move
  `hold_axes` into `hold` and merge duplicate hold sets. Popup presets,
  desktop-key passthrough, and Popup `open` migrations are removed.
  Old `gamepad.buttons` tables are rejected; convert them to the eight verbs
  explicitly before loading. `config-check` prints hold migration notes, and
  `config-json` returns the migrated model. Migration remains in memory until Save.
- The studio runs the same migration on load. The Changes popover lists each
  note with **Revert**, which restores the pre-migration controller map, and
  that original map is a single undo step.
- Edits build a patch of changed paths only. Unknown fields and unrelated
  tables remain in the source document.
- The selected theme file is part of the edited document. The style fields
  show the merged values, so editing a field the theme sets writes that
  theme file under `themes/`; a field the theme does not set writes
  config.toml's `[style]` as before. A theme set field is never shown as
  ignored.
- The Changes list names the file each change goes to (`config.toml` or the
  theme file).
- `Validate` writes a temporary file beside the config, runs
  `niri-xmb --config TMP config-check`, and shows errors before saving. With
  theme edits, the validation copy points at the patched theme, so the
  merged result is checked.
- `Save` asks for confirmation, rechecks the loaded SHA-256 of both files,
  validates again, writes each file through a same-directory temporary file,
  preserves the target mode, and renames it atomically. The theme file is
  written first; if either write fails the error names that file and the save
  is not reported as successful.
- `Save & Restart` saves first, then invokes the existing
  `niri-xmb --config PATH restart` path. Saving alone does not restart the
  daemon.
- `Revert` restores the last loaded/saved model.

Comments outside edited scalar fields and unknown sections are preserved.
Comments attached to an edited scalar may be normalized by `toml_edit`. The
loaded style includes the theme merge; editing a theme-owned style field
writes the theme file and leaves the shadowed config `[style]` value alone.

`assets/controller-render.png` is the CC0 Xbox Controller.svg render from
Wikimedia Commons.

## Display texts and translations

Every label, heading, button, and status is catalogued in
`crates/niri-xmb-config-studio/src/i18n.rs` with a stable key (config path
for fields, `ui.*` otherwise) and a one-sentence description. That
description is the hover text on the label in the UI, so opaque terms
(Pointer `Stick`/`Deadzone`/`Curve`/`Speed`/`Max step`/`Invert Y`, trigger
`Shape curve`/`Speed SOCD`, peek timings, …) explain themselves on hover.
The generated English template at
`crates/niri-xmb-config-studio/locales/en.json` (same
`{label, description}` shape as the Noctalia plugin translations) is kept
in sync by a test; see `crates/niri-xmb-config-studio/locales/README.md`
for the convention and how a future translation plugs in.

## Checks

```sh
cargo test -p niri-xmb-config-studio
cargo clippy --all-targets -- -D warnings
```

The helper tests cover patch generation, unknown/comment preservation,
array-of-table patches, binding removal, atomic replacement, and a real
`config-check` + atomic save of the shipped example.
