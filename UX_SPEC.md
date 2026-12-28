# niri-xmb UX specification

This document defines product interaction rules. Built-in defaults match
[config/niri-xmb.toml.example](config/niri-xmb.toml.example): native per-output
bars are enabled (`bars_enabled = true`), Panel placement is automatic, and
optional gamepad input is disabled (`gamepad.enabled = false`).
**Panel** is the user-facing name for the workspace switcher; `[panel]` is
accepted in `config.toml` as an alias for `[popup]`.
The words **must**, **should**, and **may** state requirement levels.

## Design goals

- The popup must show Niri state without changing the window layout.
- Window organization must not move pointer focus to the target output.
- Surfaces outside the panel must keep normal pointer and click behavior.
- Window activation from the panel must require one action.
- Multi-window organization must keep the popup open when configured.
- Missing optional configuration must use documented defaults.
- Invalid configuration must not stop the active daemon.

## Runtime modes

| Mode | Trigger | Pointer input | Keyboard input | Close rule |
| --- | --- | --- | --- | --- |
| Hidden | Startup or explicit hide | None | None | Not applicable |
| Manual | `show` or `toggle` | Panel and capture surface | Yes | Outside click always closes |
| Peek | Niri workspace navigation | None, or panel with pointer promotion | None | Hide after `peek.duration_ms` |
| Peek armed | Pointer moves onto a promoted peek panel | Panel only | None | Hide after configured pointer exit delay |

Manual mode must take keyboard focus for navigation. Peek mode must remain passive.
The daemon must track pointer focus and keyboard focus separately.
A manual panel must keep answering keys after the pointer leaves the panel.
Opening manual mode while peek is visible must promote the existing popup.
The configured event policy controls which Niri events raise peek.
Each qualifying focus move must extend active peek without hiding it first.
Peek expiry must pause while a focus event burst settles.

## Peek promotion

`peek.pointer_takeover = false` keeps the overlay click-through. Promotion is then
keybind-only. All pointer events pass to the surface below.

`peek.pointer_takeover = true` enables pointer handover:

- The overlay must stay click-through for `peek.click_through_delay_ms` after it appears.
- The panel rectangle must accept pointer input after the grace period.
- No surface outside the panel may accept pointer input for the overlay.
- Peek must never take keyboard focus.
- Pointer motion over the panel must arm the overlay.
- A stationary pointer must not arm the overlay.
- An armed overlay must not expire while the pointer rests on it.
- An armed overlay must use `style.accent` after it claims pointer input.
- Pointer exit must hide the overlay after `peek.pointer_leave_delay_ms`.
- An armed overlay that follows focus to another output must return to its countdown.
- A click on peek must promote it and perform the selected action once.
- Promotion must reuse the mapped surface without a second open animation.
- Peek must never capture the full output.

## Panel placement and outputs

`popup.outputs` (or `panel.outputs` via the `[panel]` alias) controls which
output maps appear in a Panel.
`popup.surface_mode` controls whether the Panel stays on its initial output.
`popup.position` and placement rules control the Panel anchor and margin.

The daemon must add a popup surface when an output connects after startup.
An absent output must not create visible empty content.
`popup.surface_mode = "fixed"` must keep the panel on its initial output.
`popup.surface_mode = "follow_active"` must follow focus after `follow_delay_ms`.
`popup.position = "cursor"` must place the panel at the cursor when it opens on
the output the cursor is on. The pointer arriving later must not move a panel
that is on screen, including a promoted peek.

Workspaces must run from top to bottom in each output map.
Windows must follow Niri column order from left to right.
Panel size must shrink to visible content and stop at configured maximum sizes.

## Pointer behavior

Manual mode must advertise only required input regions.
Armed peek mode must advertise only the visible panel as its input region.
Windows, bars, and docks outside those regions must receive normal pointer input.
Dock magnification and drag operations must work while the popup is open.

`close_on_external_focus_change` controls external focus handling.
`close_on_outside_click` controls whether an outside click on the manual popup
closes it. `replay_outside_click` independently controls whether the daemon
replays that click after dismissal. Click replay cannot reproduce hover or
drag motion.

An outside press does not close while a press begun inside the panel is active.
The release resolves the click or drag first; a completed drag follows the
drop closure setting. Closing on an external focus change or a confirmed drop
waits for the same release, and a confirmed drop closes only the session it was
made in.

## Popup lifetime

Behavior settings must independently control closure after these actions:

- Focus a window.
- Focus a workspace.
- Complete drag and drop.
- Click outside the popup.
- Press `Escape`.
- Run the toggle command.

An action that keeps the popup open must preserve valid navigation state.
Clicking the empty part of a workspace row in the panel must focus that
workspace, follow `close_on_workspace_click`, and move selection to it.
A click that focuses a window or workspace must move the selection to it.
An action that closes the popup must release all input focus and capture surfaces.

## Keyboard navigation

In `navigation = "deferred"` mode, arrow keys must change only popup selection.
Enter must apply the selected window or workspace action.
Selection must remember its position on each visited workspace during one session.
Closing the popup must clear staged selection.
A window that opens or closes, or focus moving within a workspace, must not
replace a staged selection. A switch to another workspace must, unless an
opening window caused it.

In `navigation = "live"` mode, each navigation step may move Niri focus.
XMB-generated focus changes must not count as external changes.
External Niri keybinds must not change manual mode into hidden or peek mode.

## Gamepad input

Evdev gamepad support is optional and disabled by default (`gamepad.enabled = false`).
Users opt in through `setup.sh --gamepad`, `config.toml`, or the Config Studio
**Controller** Enable card. Once enabled, gamepads start in **game** mode. The daemon reads configured
device paths; an empty list discovers gamepad event nodes under `/dev/input` by
their input capabilities. Outside the manual popup, game mode leaves the pad
ungrabbed so games receive normal input. The mode toggle
(`gamepad.mode.toggle`, default `BTN_MODE`+`BTN_START`) switches to **navi**
mode, which grabs the device and activates desktop navigation. The completing
toggle press is consumed. A daemon restart in the same Niri session (including
Config Studio Hot Save) keeps the requested mode unless `gamepad.mode.default`
itself changed; a fresh login or boot starts in `gamepad.mode.default`. With
`reset_on_disconnect`, the requested mode resets to `gamepad.mode.default` only
after no readers or candidate devices remain for ten seconds (counting across
restarts), so a radio dropout, a power cycle, or a cable swap keeps the mode.

Navi mode maps stick motion, clicks, and scroll through the Wayland virtual
pointer. The default base bindings are left stick pointer, right stick scroll,
South/Cross left click, East/Circle right click, West/Square middle click,
North/Triangle toggle the manual popup, Select/Share send Escape, Start send
Super, the shoulder buttons send pointer back/forward, and the D-pad sends arrow keys.
Modsets under `gamepad.navi.modset` replace Base bindings while their activators
are held. D-pad hats and `BTN_DPAD_*` events resolve the same bindings.
Navi actions call Niri directly.

Each modset has an optional `name`, a single-entry `activator` list, and a
`bindings` table. An omitted name shows the activator's label: `LB` or
`LT Pull`. A name that is set must be unique and wins over the derived label.
The derived label is never stored: it follows the controller layout (`L1` on a
PlayStation pad, `LB` on an Xbox pad). Configure up to eight modsets with
exactly one input each (honoring FFXIV XHB Principle 4: no gesture needs more
than one modifier plus one button). Inputs accept evdev button names, 16-bit
button codes, and trigger axes `ABS_Z` or `ABS_RZ`. Other axes are invalid. No
two entries can share the same activator, including button aliases. Trigger
inputs count as held at `gamepad.navi.pointer.trigger_threshold`.

When multiple single-activator modsets are physically held at once, config list
order wins (first matching modset wins). A button unbound in the winning modset
uses Base directly. It never tries another modset. Releasing an activator input
selects the first remaining held modset in list order, or Base when none
matches. The old separate Hold tables and their migrations are removed. Old
configurations require an explicit conversion before loading.

Defaults provide `LB` on `BTN_TL` and `RB` on `BTN_TR`. The first entry focuses
workspaces and windows. The second entry moves windows and columns. The default
buttons are the left and right shoulders; every activator is editable.

Settings stay under `gamepad.navi.xhb`. `enabled` defaults to true.
`activation = "hold"` selects while held. `toggle` latches an unused
single-button tap and clears it on the next tap of that button. Another
single-button tap switches the latch. `mixed` latches only a clean tap within
`tap_ms`. The default tap window is 280 ms; the valid range is 150 through
500 ms. Trigger-axis activators are hold-only in every mode. A physical match
takes precedence over a latch. Mode switches, recovery, and disconnects clear
the state.

`return_after_action` defaults to false. When true, an action from the active
modset's own table clears only a latch. A physically held activator remains
active. A Base fallback does not clear a latch.

An activator button keeps its Base action on an unused release. Another button
pressed during activation suppresses that tap, including an unbound button.
Activator buttons cannot have modset-table actions; edit their taps in Base.
Ordinary keyboard bindings send key down on press and key up on release.
The compositor repeats held keys; the daemon does not repeat them. Activator
and combo members defer their unused Base action until release and emit a tap.
Keys, pointer buttons, and digital motion keep their press-time action across
modset changes. Deferred combo members can use a modset action on unused release.

The Buttons page has one fixed-height toolbar directly above the drawing.
On its left are Layers, Base and each modset in config order, and + Modset.
Each chip shows its activator inputs once when the name is the derived
activator label, otherwise the inputs and the name. Selecting the active
modset chip returns to Base. New entries start valid and unnamed, so the chip
shows the button they take in the current layout. The chip's hover text names its layer and activation, so no
separate status line sits below the row.

The toolbar's right side holds three panel toggles: Layer settings, Press
together, and Display · N changes. At most one panel is open, none opens by
default, and opening one closes another. The open panel fills the page width
directly below the drawing, with the same left edge and label column. The
toolbar and drawing keep their rects when a panel opens.

Every layer uses the same controller drawing. Overrides use the accent colour.
Unbound inputs show their Base actions dimmed with “(Base)”. Activator buttons
have an Activator badge and a ring. Trigger-axis activators show
“Activator Pull” on the LT or RT callout. Selecting a callout opens
the binding dock for the selected layer.

The selected layer shows hold, toggle, or mixed activation. Trigger-axis
activators show hold only. Layer settings contains enable, activation, tap
window, clear latch, name, activator chips, and Delete for the selected modset.
Delete requires confirmation. Activator chips select one valid button or trigger
axis (single-select replacement). Press together edits the Open popup and Game /
Desktop combos and the shared Trigger counts as held at slider. Display holds
Layout, Lines, Reset all, and the default diff with Revert. The daemon validator
prevents invalid changes and supplies messages on the field through hover
cards. Field errors block Save.

Panel → Inputs edits the verbs used by the Panel and the focused studio in
game mode. The studio has no separate binding table, card, or situation tab.

Trigger speed pedals remain active independently of modset selection. Popup
verbs, the open combo, and the Game/Desktop toggle retain their precedence.
`enabled = false` disables all modset selection and preserves the stored list.

The popup has eight verbs under `gamepad.popup`: `up`, `down`, `left`,
`right`, `confirm`, `next`, `previous`, and `close`. Each row has a keyboard
`keys` list with one to eight entries and a nonempty `buttons` list.
Keys are XKB keysym names. Defaults are Up, Down, Left, Right, Return, Tab, ISO_Left_Tab (Shift+Tab), and Escape.
ASCII letters ignore case: `w` and `W` resolve to the same verb, including
Shift+w and Caps Lock+w. Tab and ISO_Left_Tab remain distinct. Unknown verbs,
keys, buttons, missing verbs, and duplicate inputs are invalid. Duplicate key
errors name both verbs, including aliases and letter-case variants.
The Panel section's Inputs tab edits both lists as comma-separated text.
Validation marks each invalid field and names the invalid entry in its hover card. It blocks Save.
Keyboard repeat comes from Wayland. The pad keeps its existing D-pad repeat
policy: repeated press reports redispatch, repeated held hat values do not.

Default pad inputs are the D-pad, North as a second Confirm input, Select as
a second Close input, LB for Previous, and RB for Next. Confirm and Close also
accept `auto`, which follows `gamepad.popup_confirm_button`: `"cross"` (default)
or `"circle"`. Cross is South (Xbox A); Circle is East (Xbox B). Every layout
uses the same rule. Close uses the other face button, plus Select by default.
Controller identity and `gamepad.button_glyphs` do not change these assignments. Explicit per-verb button lists
or numeric codes override the setting and remain as written. Panel → Inputs
provides a keys-only Confirm button control, with field hover validation, Changes,
undo, default revert, and Reset all support.

Popup input works in game and navi modes. Opening the popup grabs the pad;
closing it restores the mode's grab policy. The requested and effective mode
stay unchanged. Mode toggle and the ten-second rescue hold remain active.
The popup owns buttons even while the studio is focused. Outside the popup,
the studio receives verbs only in game mode. In navi mode, Base and modsets
apply as they do in every desktop window.

Start and Guide have no default popup verb. `xmb.toggle` belongs to the desktop:
it opens the manual popup from hidden or peek and closes it while open. In
navi mode a pad button bound to it also works inside the popup. A button that
is also a popup verb input keeps that verb, so it cannot close the popup; use
another button. A modset binding of `xmb.toggle` is stronger: while its
activator is held (the held activator survives the popup opening or closing),
it wins over a popup verb on the same button, so LB + X toggles repeatedly. `gamepad.open_combo` opens from navi mode and is empty by
default.

The studio's **Reset all** action replaces the popup verb, Navi, modset, and
press-together maps with these defaults in one undoable edit.

The studio's **Buttons** page is specified in
[CONFIG_STUDIO.md](CONFIG_STUDIO.md).

Removed controller binding tables fail validation on load. Edit `config.toml`
to remove or convert them, or back up the file and run `niri-xmb init`
([CONFIG_STUDIO.md](CONFIG_STUDIO.md#validation--save-controls)).

Pointer and scroll each have one explicit source. `gamepad.navi.pointer.source`
and `scroll_source` accept `auto`, `stick`, or `dpad`; omitting them means
`auto`, which keeps the legacy additive behaviour where the configured stick
and any held `pointer.move-*` / `pointer.scroll-*` bindings both contribute.
`stick` makes the digital direction binds inert, and `dpad` parks the stick, so
a stale D-pad bind can never keep moving the cursor after a stick is selected.
The studio writes an explicit `stick`/`dpad` on every source change, while
hand-written `auto` configs keep working exactly as before.

Analog triggers scale pointer and scroll speed. `decel_axis` (default `ABS_Z`)
brakes; `accel_axis` (default `ABS_RZ`) boosts. Either accepts the other
trigger or a button, which acts as 0/1 and is smoothed; the two must differ.
Pull is deadzoned and shaped, then capped by `full_pull` and `scroll_full_pull` (default
1.0): pull at or above the cap counts as 100%.

A `decel_floor` of exactly 0.0 is a full stop once the shaped pull reaches 1.0
(full pull, or the lower `full_pull` or `scroll_full_pull` cap). Short of that the factor
follows the same curve with 0.01 standing in (`0^shape` would stop at the
deadzone). The multiplier is smoothed, not the stick position.

Held D-pad scroll directions integrate every tick like stick motion. The press
also credits one step, so a quick tap keeps its one-step behaviour. Release
removes the direction and the next tick contributes zero. A remainder of 0.01
or more emits one pending partial step, then clears. A D-pad source uses only
the bound directions; missing directions stay inert.

While the manual XMB is open, `gamepad.popup` owns button input in every
mode. Stick state continues to feed pointer ticks, including in game mode.
Virtual pointer motion returns through the Wayland seat and updates the
popup's ordinary hover and drag handling. Desktop pointer clicks, scroll,
and Niri actions are suppressed. New desktop key presses from the pad are dropped, and keys still
held when the popup opens are released first, so nothing sticks in the focused
app. When the XMB closes, the current mode resumes its normal input path.
`gamepad.open_combo` is active only in navi mode. Presses trigger one action;
releases and repeats are ignored, except that an activator or combo member runs its
own desktop action on release when its modset or combo was not used. A quick tap
of LB/RB/Select/Start therefore still sends Back/Forward/Escape/Super on
release, while LB + D-pad sends only the modset action. Gamepad input is
disabled by default (`gamepad.enabled = false`). Once enabled, desktop startup
stays in game mode without a grab while the Panel is hidden. Explicit
`enabled`, startup mode, and grab settings are preserved.

The focused `niri-xmb-config-studio` window does not change the effective mode.
In navi mode, it is an ordinary desktop window. Base bindings and modsets apply.
A button bound to a click clicks, D-pad bindings send their keys, and the stick
moves the pointer. The studio has no separate binding table.

In game mode, the focused studio is a verb target and the daemon grabs the pad,
even when `grab_in_navi` is false. The daemon resolves all eight verbs from the
buttons in `[gamepad.popup]`, including `auto` and `popup_confirm_button`.
Other buttons are inert, except the mode toggle and rescue gesture. Sticks and
triggers produce no desktop output. Leaving the studio removes its target and
releases the game-mode grab. The effective mode stays Game.

The studio is a navigation tree: rail section, page tab, group (card), field,
and editor. The eight verbs act the same from the keyboard and the pad:

- Up, down, left, and right move the ring to the nearest sibling in that
  direction, without wrap. Left past a page's left edge moves the ring to the
  rail; right on the rail returns to the page. Up past the top group reaches
  the toolbar, and down past the bottom group reaches the actions.
- Confirm enters one level and lands on the remembered child. A collapsed card
  expands. On a field, confirm flips a checkbox, runs a button, and opens the
  list of a combo or the step editor of a number. A pad confirm on a text or
  colour field opens the on-screen keyboard or the colour editor. A keyboard
  confirm on a text or number field starts native editing.
- Close goes out one level. In an editor, close cancels and restores the
  value from before editing. At the rail, close opens the main menu, and close
  again shuts it.
- Next and previous switch the page tab of the section and keep the depth.
  Each page keeps its own focus path. In the Buttons Layers group, next and
  previous cycle the layers.
- The ring is the only focus indicator for verbs. Pointer hover stays plain
  hover, and a click on a field moves the ring there.
- The page header shows the breadcrumb of the focused path. The key hints, a small floating pill
  that takes no layout space and can be hidden from the Esc menu, show
  each verb's first configured input, as a pad glyph after a pad verb or a key
  name after a keyboard verb, and its meaning at the current level.

The manual popup has priority while it owns keyboard focus, in either mode.
Its existing analog behavior stays active. Entering or leaving a verb target,
changing mode, or changing default controls cancels deferred input, releases
emitted holds, and requires held inputs to return to release or neutral.
Ordinary navi focus changes, including studio focus, clear toggle latches
without resetting held input or blocking a held stick.

Studio verbs use the existing subscribe stream. Each frame has exactly
`{"type":"verb","verb":"confirm","seq":N,"window":42}`. The window value is
the focused studio window ID. The sequence increases for each published verb
within one daemon instance. Each subscriber has an independent FIFO of 32 verb
frames. The queue never coalesces verbs and drops the oldest on overflow.
New subscribers receive only new input. Snapshot and gamepad frames keep their
existing coalescing rules.

`niri-xmb gamepad default-controls on|off|status` controls a runtime recovery
map. It uses built-in bindings, combos, mode toggle, and analog tuning without
rewriting the config. Holding L3 + R3 for ten seconds toggles recovery. Set
`gamepad.rescue_combo = false` to disable the gesture. Recovery forces navi
mode and ends when disabled or when the daemon restarts.

`gamepad.button_glyphs` stores `auto`, `xbox`, `playstation`, or `nintendo` independently
of the mapping preset. Status reports `hints_resolved`, `active_device`,
`default_controls`, and per-path `readers` with grab ownership and errors.
Automatic hints follow the last deliberately used pad. Startup and ties use
path order. A failed navi grab retries every 250 ms for five seconds.

The current xpad interface exposes standard Xbox controls only. Full Vader 4
paddles and gyro are a follow-up DInput/vendor-HID source; they are not inferred
from the standard axes.

`gamepad.preset` selects `none`, `auto`, `xbox`, `ds4`, or `flydigi` for device
mapping and the Xbox North/West swap. It does not add or change popup bindings.
The studio drawing follows `gamepad.button_glyphs` (Auto resolves from the connected
pad) independently of the preset.
`auto` maps Flydigi VADER4 devices in Xbox/xpad mode to `xbox`, other
xpad-compatible pads with face buttons to `xbox`, and Sony/DualShock/DualSense
devices to `ds4`; it falls back to explicit bindings for devices without a
recognized layout. D-pad `ABS_HAT0X`/`ABS_HAT0Y` axes are translated to the
configured `BTN_DPAD_*` actions, with neutral values acting as releases and no
repeat while a direction is held. A device that reports both hat axes and D-pad
key events produces one action per direction.

`gamepad.open_combo` lists at least two unique evdev button names or 16-bit
codes. Holding them simultaneously on one device opens the manual popup from
hidden or peek through the same desktop `xmb.toggle` path as a button binding,
and does nothing when the manual popup is already open. The press that
completes the combo does not run that button's own action, and its members do
not tap their own actions on release. Further repeats are suppressed until one
combo button is released. An empty list disables the combo.

The daemon rescans `/dev/input/event*` every 500 ms, filters nodes by their
input capabilities, and starts a reader when a controller appears; it
stops/joins readers when the controller disappears. A device's
`/dev/input/by-id` link is used as its display path when one exists. Configured
paths that are temporarily absent retry with a two-second backoff, so no
daemon restart is needed after connecting a controller. Reading the event
node still requires permission. The project-owned
`udev/60-niri-xmb-gamepad.rules` tags joystick devices with `uaccess`, giving
the active seat user an ACL without the broad `input` group; niri-xmb still
owns discovery, reading, decoding, hotplug, and action handling.

## Drag and drop

Pointer travel must exceed `drag_threshold` before a press becomes a drag.
Drop behavior settings must control tiled, floating, focus, and cursor results.
The result must match those settings for empty workspaces and window targets.

When `behavior.border_drag` is enabled, pressing the configured popup border and
moving beyond `behavior.drag_threshold` moves the panel for that session.
`peek.border_drag` separately opts an armed peek into this movement; passive peek
remains click-through. A border press never dispatches a Niri focus action.

When column joining is disabled, a window target must have two zones.
The left zone inserts before the target. The right zone inserts after the target.
No target zone may create a joined Niri column in this mode.

A drop in the gap between two workspace rows must insert the window into a new
workspace at that position. A drop above the first row must insert at the top.
A drop below the last row must append before Niri's trailing empty workspace.
The empty space above the first row and below the last row belongs to the
adjacent insertion slot, not to the empty-canvas floating drop.
A drop on a workspace row keeps its existing move and insertion behavior.
While an insertion gap is the live target, the popup must draw an insertion
line at that position.

## Noctalia workspace-strip plugin

Each workspace-strip widget targets one Niri output (or the bar's host output
automatically when `target_output = ""`).
Each widget must route focus, workspace cycling, and drops through `niri-xmb`.
Widget focus changes must not raise peek unless the event policy requests it.
An output-specific widget must remain empty when its output is absent.
Wheel input goes to the panel under the pointer. When no panel is under the
pointer, it goes to the open panel on the focused output; a fixed panel keeps
its own output. With no open panel, it goes to the bar on the focused output.
Keyboard focus must not choose the wheel target.
When the pointer is over a bar, wheel input must start from the workspace row
under the pointer.
A wheel gesture must keep a stable target until the pointer changes rows or panels.
Queued requests must use the previous queued target until Niri updates state.
Ratchet input must move one workspace per complete 120-unit step.
Free-spin input must use the configured repeat limit.
High-resolution packets must accumulate across frames and preserve every complete
step in a packet, including multiple steps from one burst. Vertical and
horizontal axes must keep independent remainders. A packet that includes both
deprecated discrete data and value120 data must produce one logical report.
Touchpad and continuous sources accumulate 15 axis units per workspace step and
emit at most one step per frame. A direction change or axis stop clears that
partial accumulation. The high-resolution wheel remainder survives axis stop so
a detent split across frames still completes exactly once.

### Patched Noctalia fork taskbar extensions (optional)

These rules apply only when using the patched Noctalia v5 fork's native taskbar
and bar-side drag/drop host extensions:

- A configured `middle_click_command` on a native Noctalia taskbar widget must
  replace native window close; an omitted or empty command must keep native
  window close. Middle-click behavior applies to grouped and running pinned icons.
- Noctalia dock reordering applies only to pinned applications, and the
  configured hold delay must expire before a pinned icon moves.

## Urgency indicators

Urgency means that a Niri window requests attention.
It does not mean normal focus or selection.

`style.urgent_indicator` supports these presets:

| Preset | Result |
| --- | --- |
| `"none"` | Hide window urgency indicator |
| `"ring"` | Draw an outline around the icon |
| `"glow"` | Draw a soft radial background glow |
| `"badge"` | Draw a dot at the icon top-right corner |

The theme field `style.urgent` must control indicator color.
The indicator must remain visible in Niri overview mode.
The indicator must follow Niri urgency changes without a daemon restart.

Use these commands to test urgency:

```bash
niri msg windows
niri msg action set-window-urgent --id WINDOW_ID
niri msg action unset-window-urgent --id WINDOW_ID
```

Niri does not set urgency on the focused window. Select a non-focused window ID.

## Visual treatment

Manual panels must use `style.accent` while XMB owns keyboard input.
Armed peek panels must use `style.accent` after they claim pointer input.
Normal peek panels must use `style.border`.
The fixed focal icon, scale, and opacity must indicate selection.
`style.workspace_hover_outline` (default true) controls the outline around the
hovered workspace row. `style.icon_outline` (default true) controls the outline
around the hovered window icon. Setting either key to false must remove only
that hover outline; selection scale, urgency indicators, and the drag
placeholder keep their current appearance.

Panel fill uses `style.background_mode`: `flat` paints `style.background`,
`linear` blends to `style.background_end` using `style.background_angle` in CSS
convention (`180` is top to bottom and `90` is left to right), and `radial`
blends from the centre to the edge without an angle. The default is `radial`.

When `popup.show_titles` is true, a vertical stack must show titles on the right.
Each title must fit inside the canvas.
The below-icon title position applies only outside vertical stacks.
Transparency must not change pointer input regions or popup lifetime behavior.

## Configuration resolution

An omitted field must use its Rust `Default` value.
An omitted section must use all defaults for that section.
A missing configuration file must use the complete built-in configuration
(matching `config/niri-xmb.toml.example`).
`[panel]` must be accepted as an alias for `[popup]`.

An empty value is not an omitted value.
Invalid TOML, unknown top-level TOML keys, a wrong type, or an unknown preset
must return an error.
`niri-xmb restart` must validate configuration before it stops the active daemon.
The active daemon must keep its current configuration after validation failure.

Opening Config Studio when `config.toml` does not exist must load built-in
defaults directly without an initialization gate; the first Save & Restart (or
Hot Save) creates the file. Opening a second Config Studio while a responsive
instance holds unsaved edits (config, theme, or FlyDigi) must focus that window
instead of closing it; with no unsaved edits, or if the first window is hung,
the new launch takes over.

A referenced theme may contain a partial `[style]` table.
Theme fields must override matching fields from the main configuration.
Absent theme fields must keep main configuration or built-in values.
Theme files may set `background_mode` and `background_angle` alongside the
other `[style]` keys. The same mode and angle validation applies after merge.

The config studio edits the referenced theme as part of the document.
The Theme page shows the selected theme's values in every style field, so a
field the theme sets is never presented as ignored.
Editing a field the theme sets writes that theme file; editing a field it
does not set writes the config's own `[style]`.
The Changes list names the file each change goes to, and Save writes every
changed file or reports the failure of the file that did not save.
Switching the `Theme file` dropdown re-reads the style values for display.

## Config studio navigation

The rail must use a Panel-first order with optional hardware sections below a
divider: **Panel** (default landing: `Placements`, `Behavior`, `Theme`,
`Inputs`) → **Bars** (`bars_enabled` toggle and per-output list showing
`"Automatic"` when empty) → **Keyboard** → *(optional)* **Controller** (one-click
**Enable** card while `gamepad.enabled = false`) → **FlyDigi** (explicit
**Read Controller** / **Connect** action with an `xpad`-detach notice; never
reads USB automatically on rail click).

The studio uses the eight Panel verbs for keys-only and pad operation.
Keyboard verbs use the keys of `[gamepad.popup]` in the saved config. Unsaved
edits do not change navigation. Pad confirm on a text field opens the
on-screen keyboard. Pad confirm on a colour field opens the colour editor.
Keyboard confirm on a field starts native editing, and typing keeps every
character. Close goes back one level; with no focused item it opens the main
menu, and close again shuts it. In game mode, the daemon sends pad verbs to the
focused studio over the live socket. When the daemon is unreachable, the
studio reads the pad directly and resolves buttons through the same saved
popup verb table, including `auto` and `gamepad.popup_confirm_button`. Buttons
without a verb are inert. The removed `[gamepad.navi.studio]` table is rejected
as an unknown field; remove it from `config.toml`, or back up the file and run
`niri-xmb init`.

### Adaptive layout

The studio has one layout, authored for a 1920-point-wide window. The window
width in logical pixels chooses a fit zoom of `width / 1920`, clamped to
0.8-1.5 and snapped to 0.05 steps. The zoom holds until the raw value moves
more than half a step, so dragging a window edge does not shimmer.
The layout therefore sees 1920 points between 1536 and 2880 logical px, less
than 1920 only below 1536 px, and no more than 2000 points above 2880 px where
the 1.5 cap applies.
Ctrl+plus, Ctrl+minus, and Ctrl+0 change a manual multiplier on top of the fit
zoom in 0.1 steps; the studio remembers it between runs.
The window minimum is 900x600 logical pixels.
Authors lay out in baseline points and never copy pixel widths from a
screenshot. A width breakpoint below 1920 points only runs when the fit zoom
is at its floor or the manual multiplier is above 1.
The lint, journeys, and review renders use four canonical logical sizes:
1920x1080 (zoom 1.0), 3000x1400 (1.5 cap, 2000 points), 1100x800 (0.8 floor,
1375 points), and 900x600 (0.8 floor, 1125 points).

### Stable page layout and scrolling

Pointer clicks, hover, toggles, and opening an editor or dialog must keep the page scroll position.
Only a verb or keyboard focus move may reveal a target outside the viewport.
A visible target must not move the viewport. PageUp, PageDown, wheel input,
and the Diagnostics scroll control remain explicit scroll commands.

Warnings, validation messages, and conflicts must use a field border or fixed marker with hover text.
They must not add an inline label or change any page control rectangle.
Daemon and save status markers reserve fixed space beside the breadcrumb.
Invalid fields still block Save, and the action bar still counts them.

The binding dock keyboard and Keyboard page drawing share key geometry.
Ordinary keys must remain square. The dock keyboard must fit its container.
Extra page width must not stretch the keys.

[UX_RULES.md](UX_RULES.md) lists each owner UX rule and the check that enforces it.

### Analog, Keyboard, and device groups

Each Analog pull curve has a group with Point, Pull, Output, Delete point,
Pull deadzone, Pull cap, and Shape curve fields. Confirm on Point opens its
list; left or right cycles points and the final + Point entry. Adding a point
uses an available gap and keeps the curve valid. Pull and Output show
percentages and respect neighboring points. Delete point opens a dialog on
Cancel. Close cancels. The daemon allows zero to five interior points; deleting
the last point restores the power curve. Mouse graph dragging stays available.
Stick response fields use the same numeric editors and daemon ranges.

Keyboard has Search and filter, Results, and Key drawing groups. Pad confirm
on Search opens the on-screen keyboard. Results contains one group per
matching binding. Confirm on its hotkey shows the full action and source path.
The keymap remains read-only. Confirm on a drawing key filters the results.

Device Settings has Input, Devices, and Rescue and defaults groups. Input
holds Enabled, Preset, and Layout. Devices contains selectable path rows;
confirm toggles each path independently. Automatic discovery clears the
selection. Custom paths have individual text fields and hover validation.
Diagnostics has Live state and Discovery groups. Enter Live state and use
up or down on Scroll live state to scroll; close returns to the group.
Discovery exposes Enabled and Preset with the detected device list.

### Panel, Bars, and FlyDigi list groups

A list is a group. Each row of the list is a group that holds its fields. The
final + Add field of the list adds a valid row and moves the ring onto it. New
placements and bars get an unused live output name. Each row has a Delete
field. Delete opens a dialog with the ring on Cancel. Close cancels and returns
the ring to Delete. The Delete button of the dialog removes the row.

Panel lists are the placements on **Panel → Placements**; Bars lists are the bar
rows on the top-level **Bars** section (an empty list displays `"Automatic"` to
indicate one bar per connected output).
**Panel → Inputs** is one group; each verb row is a group with its keys, buttons,
and Default. Pad confirm on a key or button list opens the on-screen keyboard.
Segmented choices are fields; confirm picks one. Colour fields open the colour
editor.

On **FlyDigi**, clicking the rail item must not read USB automatically; the
user triggers **Read Controller** / **Connect** after seeing the `xpad`-detach
notice. Once loaded, the slot toolbar holds Profile File, Export Slot, and
Import Slot.
The file path is a text field, so pad confirm opens the on-screen keyboard.
Export writes the editor's profile as JSON; Import loads a JSON profile or an
840-byte raw blob into the editor as an unsaved edit. Only Save Slot writes.

The nine cards are groups. In Key mapping, each mapped key is a row
group with Target, Turbo, Revert when changed, Delete, and the turbo fields.
Each key column ends with "+ Add" and the name of its next unchanged key. The
added row maps the key to itself until a target is picked. Delete maps the key
to itself and turns turbo off. Each macro is a row group that holds its
step groups and "+ Add step"; "+ Add macro" ends the Macros card. Each stick and
trigger curve is a group with a Sample choice and the Output of that sample.
The controller stores a fixed number of samples, so samples are not added or
deleted. In the Lighting card, the Basic group holds Mode, Period, Brightness,
and two colours. Below it, each of the 16 LED groups is a row of ten swatches.
Confirm on a swatch selects that unit. The selected unit's group holds its
colour picker, Red, Green, Blue, and Copy to all units. Close in a step editor
restores both the profile and the lighting.

## Config studio numeric inputs

Each numeric row pairs a slider with an editable value box.
The slider spans a typical range around the daemon default, so the default sits near the middle of the bar.
The value box accepts every value the daemon validates, including values outside the slider's range; the slider then shows its knob at the nearer end without changing the value.
The daemon's validated range stays the only validation limit, and its error appears in the field's hover card.

## Config studio save controls

The sidebar footer holds the save controls: one status text, undo and redo, the Changes button, a Manual / Hot save switch, and the Save button.
Manual and Hot save exclude each other.
The Save button appears only in Manual mode; Hot save mode saves and restarts after each valid edit.
The studio remembers the chosen mode between runs.
The Changes button opens a popover beside the footer. It lists each pending config key with its old and new value, and it validates the edits with the daemon.
The popover opens the validated TOML or the saved config file in the default text editor, or the config folder in the file manager.
It never embeds a TOML view.
A window narrower than 700 px replaces the sidebar with a bottom bar that has the same controls.
