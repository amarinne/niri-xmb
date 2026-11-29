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
  trigger curves, motion sensing, body and trigger vibration, and macros. The
  lighting card edits the profile's basic LED block (mode, period, brightness,
  and two colours) above the slot's advanced LED blob, including all 160
  per-unit colors: a swatch selects its unit, and the selected unit's editor
  sets it by picker or by Red, Green, and Blue numbers. Mapping rows, macros,
  and macro steps are list groups with "+ Add" and a Delete that asks first;
  each curve has a Sample picker and the Output of that sample. The slot
  toolbar's **Profile File** path feeds **Export Slot** (writes the editor's
  profile as JSON) and **Import Slot** (loads an exported JSON profile or an
  840-byte raw blob as an unsaved edit). Import never writes the controller;
  only Save Slot does. Saving backs up the previous profile and lighting first,
  verifies both read-backs, and restores the old bytes on a mismatch. USB work
  runs on a worker thread so the window never blocks while `xpad` is detached.
- **Navi source:** `Pointer` and `Scroll Wheel` each choose one source:
  `Automatic (legacy)`, `Left Stick`, `Right Stick`, or `D-pad`. An explicit
  choice writes `gamepad.navi.pointer.source` / `scroll_source` so the daemon
  never mixes the stick with stale D-pad binds. Choosing D-pad writes the four
  move binds (scroll: up/down only); choosing a stick removes them. Overwriting
  an unrelated action or removing bindings from a modset asks for Replace/Remove
  confirmation and the whole switch stays one undo step. Field borders and hover cards
  explain legacy `auto` mixes, remaining modset bindings, shared sticks, and
  partial D-pad maps without ever mutating the file on load. Disabling a card
  collapses it to its header (icon, title, enable switch); enabling it expands
  its source, stick, and tuning options.
- **Buttons** is one full-width card. A fixed tab strip at the left edge of the
  page (there is no page title; the sidebar names the page) selects **Buttons**,
  **Analog**, **Diagnostics**, or **Device** and stays in the same place on
  every tab. A segmented switch always shows
  **Base** (`gamepad.navi.bindings`),
  and each configured modset (`gamepad.navi.modset`).
  **+ Modset** adds an unused single-input activator and leaves the name empty, so it
  shows that button in the current layout. Every entry can be renamed or deleted. Activator inputs accept
  comma-separated buttons and `ABS_Z` / `ABS_RZ`. Each entry allows one to four
  distinct inputs; the list allows eight entries. Explicit names and activator
  sets must be unique; an omitted name shows the activator labels.
  An invalid input gets a red border and a hover card in daemon wording, and
  blocks Save.
  Base keeps the controller drawing and dock. Above 820 px the
  controller drawing sits between mirrored callout columns: trigger, bumper,
  D-pad cross group, L stick, and L3 on the left; trigger, bumper, face cross
  group, R stick, and R3 on the right. Share, PS/Home, and Options sit in one
  strip under the drawing. Each cross group has four cells in visual order up,
  left, right, down. Each cell is two separate buttons, as in the callout rows:
  the layout's painted face mark next to the drawing, and the short action or
  `—` assigned to it. One click or drop target covers both. A cross group is about 235 pt wide and sits against the drawing, like the
  callout rows. A button that is held to open a page is a modifier: its row
  keeps a plain key chip and shows a pages glyph, in the colour of that button,
  where an empty function box would show its dash (before the action when one
  is assigned). Each page tab carries the same colour as a bar on its bottom
  edge. A double click on the glyph shows the first of its pages; a single click selects the row. The **Lines** chip
  turns on lines from each row to its button on the drawing, and from each
  page tab to the tag of its modifier. It is a studio preference and is off by
  default. Below 820 px the drawing stacks above the two columns. Clicking a callout
  or the drawing opens one docked editor below the drawing. The editor keeps a
  window height that is left below the page, from 300 to 312 pt, so a window
  with room for the page does not scroll, and the page does not shift when the
  selection changes. Its content scrolls only in a smaller window. The header
  row keeps fixed slots: one painted face mark and the situation, a search
  field, a trash icon (**Nothing** in Base, **Use Base** in a modset), a
  refresh icon that restores the default and states it on hover, **Reset
  <control> to defaults**, and **Close**. The title elides and the search
  field keeps its width, so picking another control never moves the row.
  Below it are the valid actions: a mouse picture
  with the buttons M1 to M5 and two arrow clusters for scrolling and for
  moving the pointer, a keyboard, and the Desktop / Niri and Popup actions.
  Desktop / Niri chips draw two frames and fill the frame the action goes to:
  workspace pairs stack vertically, window and column pairs lie side by side
  (windows are tiles of unequal width), and monitor pairs are two screens over
  a base. Move chips add an arrowhead in the filled frame. Icon parts are
  snapped to whole physical pixels, so they stay crisp at any scale. The Popup group offers only `open`. Base
  A plain click on an action only explores: it rings the action and the
  inspector line lists the buttons that use it. Right-click sets the action on
  the button the dock edits, and dragging it onto a button sets it there.
  Dragging one button's callout onto another swaps their two assignments in
  the shown situation as one undo step. Right-click a callout for a floating
  trash button that clears it without moving the layout; it closes on use,
  Esc, or a click elsewhere. The page and the dock are left-aligned. The
  keyboard has no numeric keypad, keeps
  its key shape, and is shown without a scrollbar when the dock is wide enough
  for it; otherwise it stacks under the mouse. Changed bindings carry no
  marker: the action text differs from the default and the refresh icon is
  enabled.
  Base removal reads
  **Nothing** because it disables the input. A modset reads **Use Base**.
  **Falls back to:** names the Base action. The combo editor uses the same dock.
  A second click on the control, **Close**, or Esc closes the dock.
  Its inspector lists Desktop, Popup, and modset bindings.
- **Modset settings** edits enablement, activation, clear-latch behavior,
  and the tap window under `gamepad.navi.xhb`.
  Hold selects while held. Toggle latches an unused single-button tap.
  Mixed latches only a clean tap within `tap_ms` (150–500 ms, default 280).
  Composed and trigger activators are hold-only. **Clear latch after action**
  affects only latches; physical activation continues until release.
  A modset unbound input uses Base without trying a less-specific entry.
  Activator button taps are edited in Base.
  Each selected modset uses the existing D-pad and face-button cross grid.
  Click a slot to open the dock, or drag actions between slots and the dock.
  Extra buttons remain below the grid. Dim labels show Base fallback.
  A chip shows the activator labels once when they are the derived name, and
  the inputs followed by an explicit name.
  In navi mode, the studio uses Base and modsets like any desktop window.
  In game mode, it receives the configured popup verbs through the daemon
  stream while `gamepad.studio_navigation` is enabled (default `true`). Turn
  **Studio Navigation** off under **Device** to test live controller detection
  without moving focus or switching pages. The popup takes priority while it owns keyboard focus. The studio
  has no separate binding table, controls card, or situation tab. When the
  daemon is unreachable and `studio_navigation` is enabled, the studio reads the pad using the saved popup
  buttons and confirm setting. Buttons without a verb are inert.
- **Press together** sits above the situation switch. It edits the open-popup combo and the game/desktop toggle as
  two-input pairs, seeded with valid inputs and guarded against the same pair;
  the shared **Trigger counts as held at** slider writes
  `gamepad.navi.pointer.trigger_threshold`. The header chip reads **Defaults ·
  N changes** against the built-in defaults, **Show** lists each changed
  binding, modset list, or combo with **Revert**, **Reset all** restores every
  binding, modset, and combo in one undo step while keeping the
  modset enable and timing settings, and **Layout** edits
  `gamepad.button_glyphs`: Auto follows the connected pad, or pins Xbox, PlayStation,
  or Nintendo glyphs.
- The dock lists actions as plain-language buttons. Open combo and mode toggle
  use the shared input picker. Modset activators use a comma-separated text field.
  The hover ring and selection highlight use the drawing control ids.
- **Trigger curves:** each curve in the Acceleration area has its own group.
  With Sync on, Pointer and Scroll share the Pointer curve. With Sync off,
  each consumer has its own curve. Point selects any interior point; its
  final + Point entry adds a valid point in an available gap. Pull and Output
  edit percentages within the neighboring points' bounds. Delete point opens
  on Cancel; close cancels, and choosing Delete removes the point. Zero
  interior points uses Shape curve again. Pull deadzone, Pull cap, and Shape
  curve stay reachable. Mouse dragging edits the same values.
- **Device Settings:** Input holds Enabled, Preset, Layout, and Studio
  Navigation. Devices is a
  list of path groups with independent selection toggles. Automatic discovery
  clears the path selection. + Device path seeds an unused absolute event
  path, and each selected path has a text field. Rescue and defaults holds
  the rescue toggle and startup and disconnect behavior.
- **Diagnostics:** Live state shows controller buttons and axes. Confirm into
  the group, then use up and down on Scroll live state. Close leaves that
  field. Discovery contains Enabled, Preset, and detected device paths.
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
- **Popup inputs:** the Popup section has five tabs: `Panel & Placements`,
  `Behavior, Peek & Animation`, `Theme & Colors`, `Bars`, and `Inputs`. **Inputs**
  shows eight verb rows: Up, Down, Left, Right, Confirm, Next, Previous, and
  Close. Each row edits comma-separated keyboard keys and gamepad buttons.
  Keys accept one to eight XKB names. ASCII letters ignore case, so `w`
  handles Shift+w and Caps Lock+w. `ISO_Left_Tab` is Shift+Tab. Confirm and
  Close accept `auto`. The keys-only **Confirm button** control selects Cross
  (Xbox A / South, default) or Circle (Xbox B / East) on every layout. Close
  uses the other face button. Explicit per-verb lists override the setting.
  Each row has a Default button. All fields and Default buttons are fields of
  the navigation tree. Pad confirm opens the on-screen keyboard for either
  input list. A key that
  the studio cannot read, such as a keypad key, marks the field with a hover
  warning. The warning does not block Save. Daemon errors mark their fields,
  name the invalid entry in hover cards, and block Save. Defaults, Changes,
  undo, Reset all, and per-field revert include both lists.
- **Popup preview:** on the Popup page, a Live preview card holds the daemon's
  own renderer with the edited config and the live status/snapshot, so icons,
  layout, emphasis, and hit zones match the real panel. Hovering highlights the
  same target; clicking a window or workspace sends the existing `focus-window`
  / `focus-workspace` command. Below 960 px the card stacks above the editor.
- **Controller:** the current layout with live pressed-button highlights,
  trigger bars, and each control's Desktop and Popup binding plus the modsets that activate or rebind it. Live state comes from `gamepad.live` in
  `niri-xmb status` and the pushed gamepad frames.
- **Keyboard:** Search and filter, Results, and Key drawing are separate
  groups. Search filters hotkeys, actions, or titles; pad confirm opens the
  on-screen keyboard. Results is a list of binding groups. Each hotkey button
  opens its full action and source path. The bindings remain read-only. The
  full-size ANSI drawing scales beside the results above 1080 points and
  stacks below that width. Confirm on a key filters the list. Bound keys are
  tinted, held keys light up, and duplicate or overridden binds are flagged.
- The top command bar holds the config path and Load. The sidebar footer (a
  bottom bar in narrow windows) holds save status, Undo/Redo, Changes, the
  Manual/Hot save switch, and the Save & Restart button in Manual mode.
  Changes opens a floating patch list grouped by target file, with
  `Open preview`, `Open config`, and `Show folder` actions.
- Controller hotspots select a control and highlight its callout on the
  Buttons page. Both layouts use the same display box.
- Callouts show the selected layout's printed button and a plain-language
  action; open combo, mode toggle, lists share the picker.
- Acceleration Lab's compact pedals use the same points and speed-SOCD policy;
  they are simulation, not live controller input. `speed_socd` selects `last`,
  `first`, `cancel`, `multiply`, `prio_decel`, or `prio_accel` for simultaneous
  speed inputs. This does not alter trigger bindings or modsets; every
  trigger activator shares `gamepad.navi.pointer.trigger_threshold`.
- Below 820 px the Buttons drawing stacks above two callout columns; below
  700 px the rail becomes a top strip, and below 900/1000 px the controller,
  trigger, and appearance grids stack.

## Keyboard and pad navigation

The studio uses the eight popup verbs: up, down, left, right, confirm, next,
previous, and close. The keyboard and the pad send the same verbs.

- **Keyboard keys.** The studio reads the keys of each verb from
  `[gamepad.popup]` in the saved config file. Unsaved edits on Popup > Inputs
  do not change navigation until you save. When the file has no valid table,
  the studio uses the daemon defaults: arrows, Return, Tab, Shift+Tab, and
  Escape. ASCII letters ignore case and Shift, as in the popup.
- **Tree.** Every control sits in a tree: rail section, page tab, group
  (a card, the Buttons Layers chips, drawing, or dock, or the toolbar and
  actions bars), and field. Up, down, left, and right move the ring to the
  nearest sibling, without wrap. Left past the page edge reaches the rail.
  Up past the top group reaches the toolbar; down past the bottom group
  reaches the actions.
- **Confirm.** Confirm enters one level and lands on the remembered child; a
  collapsed card expands. On a field, a checkbox flips, a button runs, a combo
  opens its list (up and down move, confirm picks, close cancels), and a pad
  confirm on a number opens the step editor (left and right step once, up,
  down, next, and previous step ten times, confirm keeps, close restores). A
  pad confirm opens the on-screen keyboard on a text field and the colour
  editor on a colour field. A keyboard confirm on a text or number field
  gives it native focus, so you can type.
- **Typing.** While a text field has native focus, the verb keys stay with the
  field, so no character is lost. Only Escape and function keys bound to close
  leave the field.
- **Lists.** Placements, bars, FlyDigi mapping rows, macros, and macro steps
  are rows of a list group. "+ Add" ends the list. Delete opens a dialog on
  Cancel; close cancels it, and its Delete removes the row.
- **Close.** Close goes back one level: the menu, the on-screen keyboard, the
  colour editor, a step editor or list (restoring the value), the focused
  field, the dock, and then one tree level. At the rail, and with no ring,
  close opens the main menu. Close again shuts the menu.
- **Next and previous.** They switch the page tab of the section (Controller
  and Popup) and keep the depth; each page keeps its own path. In the Buttons
  Layers group they cycle the layers.
- **Breadcrumb and hints.** The page header shows the focused path, for
  example `Controller › Buttons › Layers › LB`. The key hints (a small
  floating pill at the bottom; **Hide Key Hints** in the Esc menu turns it off)
  show the first input of each verb and its meaning at the current level: pad
  glyphs after a pad verb, key names after a keyboard verb.
- **Pad verbs.** In game mode, the daemon sends pad verbs to the focused
  studio as `verb` frames on the live socket (daemon slice S2). The studio
  applies a frame only while its window has focus, keeps the frame order, and
  drops a repeated `seq`. The studio does not match the frame's `window` id,
  because it does not know its own Niri window id. While the daemon is
  stopped, the D9 fallback pad sends the same verbs.

Pointer clicks, hover, toggles, and opening editors keep the page viewport in place.
Verb focus moves reveal only targets outside the viewport. Explicit wheel,
PageUp, PageDown, and Diagnostics scroll commands still scroll.
The dock keyboard uses the Keyboard drawing's square key geometry and fits its container.

## Field validation

- Every field is validated as it is edited. A border and hover card show its error.
  The checks call the daemon's `Config::validate_all`, so messages and
  limits match `config-check` exactly; free-text fields (output names,
  colours, lengths, device paths, axis names) are checked
  directly so one bad field never hides another.
- Warning text never occupies a layout row. Page status markers reserve fixed
  space beside the breadcrumb, so warning state does not move controls.
  `UX_RULES.md` UX-R-001 states the rule, and `ux-inline-warning` and
  `ux_warning_keeps_layout` check it.
- Widget ranges match the daemon ranges (bar size depends on edge,
  `scroll_repeat_ms` ≤ 5000, `animation.open_scale` 0.1–2.0, …).
- Sliders span a typical range centred on the daemon default, so a tuned
  value sits mid-bar; the same row's value box still accepts every value in
  the daemon range, and a value outside the bar parks the knob at the nearer
  end without changing it. Each typical range is an explicit constant from
  `niri_xmb::config::slider_typical` or the editor's own spec; curve-point
  sliders span their whole valid envelope because a point may sit anywhere.
- `+ Add bar` / `+ Add placement` seed an unused live output name (falling
  back to `eDP-1`, `HDMI-A-1`, …) and `+ Modset` seeds a valid single-input
  modset with no stored name (it shows its button), so new items are valid on creation instead of
  failing at save time.
- While any field is invalid, `Save & Restart` is disabled, `Hot Save` waits
  for valid input, and the action bar counts invalid fields. Choosing `(none)`
  in the `Theme file` dropdown removes the theme reference instead of writing
  an empty path.

## Save

- `Load` reads the TOML and gets the real model from
  `niri-xmb --config PATH config-json`.
- Old Hold tables, fixed set keys, and their migrations are removed.
  Convert these configurations explicitly before loading. `config-check` validates
  the new schema, and `config-json` returns the same effective model.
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
- Manual `Save & Restart` writes immediately with no confirmation prompt. It
  rechecks the loaded SHA-256 of both files, validates again, writes each
  changed file through a same-directory temporary file preserving target
  permissions, renames it atomically (theme file first), and runs
  `niri-xmb --config PATH restart`. If either write fails, the error names
  that file and the save is not reported as successful.
- `Hot Save` runs the same validation, atomic write, and restart path
  automatically after each valid edit, and applies pending valid edits when
  selected.
- `Restart Daemon` (`Start Daemon` while no daemon answers the control socket)
  runs `niri-xmb --config PATH restart` from the saved config on disk without
  writing pending edits.
- `Revert` restores the last loaded/saved model.

Comments outside edited scalar fields and unknown sections are preserved.
Comments attached to an edited scalar may be normalized by `toml_edit`. The
loaded style includes the theme merge; editing a theme-owned style field
writes the theme file and leaves the shadowed config `[style]` value alone.

`assets/controller-render.png` is the CC0 Xbox Controller.svg render from
Wikimedia Commons.

## Display texts and translations

Every label, heading, button, and status is catalogued in
`crates/niri-xmb-config-studio/src/i18n/catalog.rs` with a stable key (config
path for fields, `ui.*` otherwise), a label, and an **optional hover tip**.
Hover text is opt-in (`UX_RULES.md` UX-R-043): a tip exists only when it
states one fact the label cannot, and it carries its reason (`SideEffect`,
`SpecialValue`, `Consequence`, `Constraint`, or the transitional `Legacy`).
The catalog uses `e!(key, label)` for no tip and `t!(key, label, Reason,
"text")` for a tip; the field helpers resolve both by config path and render
no hover card when the tip is absent. `src/copy_lint.rs` enforces the copy
rules over the catalog, and the `ux-copy` mechanical rule does the same for
display literals passed to egui calls. The generated English template at
`crates/niri-xmb-config-studio/locales/en.json` (same `{label, description?,
reason?}` shape as the Noctalia plugin translations) is kept in sync by a
test; see `crates/niri-xmb-config-studio/locales/README.md` for the convention
and how a future translation plugs in.

## Checks

```sh
cargo test -p niri-xmb-config-studio
cargo clippy --all-targets -- -D warnings
```

The helper tests cover patch generation, unknown/comment preservation,
array-of-table patches, binding removal, atomic replacement, and a real
`config-check` + atomic save of the shipped example.
