# niri-xmb UX specification

This document defines the product interaction rules. See
[MACHINE_PROFILE.md](MACHINE_PROFILE.md) for one machine-specific configuration.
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

`peek.pointer_promote = false` keeps the overlay click-through. Promotion is then
keybind-only. All pointer events pass to the surface below.

`peek.pointer_promote = true` enables pointer handover:

- The overlay must stay click-through for `peek.arm_grace_ms` after it appears.
- The panel rectangle must accept pointer input after the grace period.
- No surface outside the panel may accept pointer input for the overlay.
- Peek must never take keyboard focus.
- Pointer motion over the panel must arm the overlay.
- A stationary pointer must not arm the overlay.
- An armed overlay must not expire while the pointer rests on it.
- An armed overlay must use `style.accent` after it claims pointer input.
- Pointer exit must hide the overlay after `peek.demote_ms`.
- A click on peek must promote it and perform the selected action once.
- Promotion must reuse the mapped surface without a second open animation.
- Peek must never capture the full output.

## Panel placement and outputs

`popup.outputs` controls which output maps appear in a popup.
`popup.surface_mode` controls whether the popup stays on its initial output.
`popup.position` and placement rules control the popup anchor and margin.

The daemon must add a popup surface when an output connects after startup.
An absent output must not create visible empty content.
`popup.surface_mode = "fixed"` must keep the panel on its initial output.
`popup.surface_mode = "follow_active"` must follow focus after `follow_delay_ms`.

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
drop closure setting.

## Popup lifetime

Behavior settings must independently control closure after these actions:

- Focus a window.
- Focus a workspace.
- Complete drag and drop.
- Click outside the popup.
- Press `Escape`.
- Run the toggle command.

An action that keeps the popup open must preserve valid navigation state.
An action that closes the popup must release all input focus and capture surfaces.

## Keyboard navigation

In `navigation = "deferred"` mode, arrow keys must change only popup selection.
Enter must apply the selected window or workspace action.
Selection must remember its position on each visited workspace during one session.
Closing the popup must clear staged selection.

In `navigation = "live"` mode, each navigation step may move Niri focus.
XMB-generated focus changes must not count as external changes.
External Niri keybinds must not change manual mode into hidden or peek mode.

## Gamepad input

Optional evdev gamepads start in **game** mode. The daemon reads only configured
absolute device paths; an empty list discovers
`/dev/input/by-id/*-event-joystick` and `*-event-gamepad`. It does not grab the
device in game mode, so games receive normal input. The mode toggle
(`gamepad.mode.toggle`, default `BTN_MODE`+`BTN_START`) switches to **navi**
mode, which grabs the device and activates desktop navigation. The completing
toggle press is consumed; a device that disconnects resets the mode to game.

Navi mode maps stick motion, clicks, and scroll through the Wayland virtual
pointer. The default base bindings are left stick pointer, right stick scroll,
South/Cross left click, East/Circle right click, West/Square middle click,
North/Triangle open the manual popup, Select/Share send Escape, Start send
Super, LB/RB send pointer back/forward, and the D-pad sends arrow keys. Hold
layers are configured under `gamepad.navi.layers`: by default TL focuses
workspaces and windows, TR moves windows/columns, and holding both analog
triggers focuses or moves between monitors. D-pad hats and `BTN_DPAD_*` events
both resolve these layers. Navi actions call Niri directly, so workspace/output
changes are immediate rather than deferred.

The Popup table (`gamepad.buttons`) applies only while the popup is open. Each
button has one action, so no action appears twice in the default map.

| Button | Default Popup action |
| --- | --- |
| D-pad | Up, down, left, right navigation |
| South / Cross | Confirm |
| North / Triangle | Confirm |
| East / Circle | Close |
| Select / Share | Close |
| LB / L1 | Previous output (`back`) |
| RB / R1 | Next output (`tab`) |

Start and Guide stay unbound in the Popup table because the default mode
toggle uses them. The table has no `open` action: opening belongs to the
desktop `xmb.open` binding. An optional `gamepad.open_combo` can still open the
popup from two buttons; it is empty by default.

The studio's **Reset all** action replaces the XMB, Navi, layer, and
press-together maps with these defaults in one undoable edit.

The studio's **Buttons** tab is one full-width card. A fixed tab strip in the
page header selects **Buttons**, **Analog**, **Diagnostics**, or **Device
Settings**. The strip stays in the same place on every tab. A segmented switch
selects **Desktop** (navi base bindings), **Popup open** (`gamepad.buttons`),
or one **Hold …** layer per `gamepad.navi.layers` entry; **+ Hold** seeds a new
layer from a first hold input. Above 820 px the drawing sits between two
mirrored callout columns. The left column holds the trigger, bumper, D-pad
cross group, L stick, and L3. The right column holds the trigger, bumper, face
cross group, R stick, and R3 in the same order. Share, PS/Home, and Options
form one strip under the drawing. Below 820 px the drawing stacks above the two
columns.

Each cross group has four cells in visual order up, left, right, down. The
D-pad cells use arrows. The face cells use the layout's painted marks: DS4
triangle, circle, cross, and square; Xbox Y, B, A, and X; Switch X, A, B, and
Y. Each cell shows the short action or `—`, a selection ring, and a changed
dot. A known D-pad set adds one summary line. A callout names the printed
control (`A`/`Cross`, `LB`/`L1`, `D-pad`, …) and its action in plain words
(`Next output`, `Previous output`, `Left click`), marks changed rows, and for a
Hold shows the Desktop fallback when the layer does not rebind that control.
Hovering a callout marks the control on the drawing.

Clicking a callout or a control on the drawing selects it and opens one docked
editor directly below the drawing. The editor has a reserved height, so the
drawing and callouts never move. It shows the face label, with the raw `BTN_*`
code in the tooltip, a search field, **Nothing**, **Default: …**, and **Use as
Hold…**. Below those it lists the valid actions in Mouse, Keys, Desktop / Niri,
and Popup columns. The Popup column offers only `xmb.open`. The combo editor
uses the same dock. A second click on the control, **Close**, or Esc closes the
editor. An inspector line inside the dock shows the Desktop, Popup, and
per-Hold actions plus **Reset <control> to defaults**. No editor floats above
the drawing.

A layer has one `hold` list of one or two buttons and/or `ABS_Z`/`ABS_RZ`; the
active layer with the most held inputs wins, and two layers with the same hold
set are rejected. Its bindings replace the pointer-mode bindings for the
buttons it binds, and other buttons fall through. Hold inputs and combo
members use the shared standard-button picker, bindings use the dock's action
columns, and validation messages appear inside the dock using the daemon's own
wording.

Below the docked editor, **Press together** edits `gamepad.open_combo` and
`gamepad.mode.toggle` as two-input pairs, seeded with valid inputs and guarded
against the same pair; the shared **Trigger counts as held at** slider writes
`gamepad.navi.pointer.trigger_threshold`. The header chip reads **Defaults ·
N changes** against the built-in defaults. **Show** lists each changed
binding, Hold, or combo as current → default with a **Revert** action, and
**Reset all** restores every binding, hold, and combo. A **Layout** dropdown
switches the drawing between Xbox, DualShock, and Switch labels without
changing the config.

On load, the studio runs the daemon's controller bindings migration in memory.
The Changes popover lists each behaviour change, and one **Revert** action
restores the pre-migration map; that map also stays one undo step. Saving
writes the migrated tables.

Pointer and scroll each have one explicit source. `gamepad.navi.pointer.source`
and `scroll_source` accept `auto`, `stick`, or `dpad`; omitting them means
`auto`, which keeps the legacy additive behaviour where the configured stick
and any held `pointer.move-*` / `pointer.scroll-*` bindings both contribute.
`stick` makes the digital direction binds inert, and `dpad` parks the stick, so
a stale D-pad bind can never keep moving the cursor after a stick is selected.
The studio writes an explicit `stick`/`dpad` on every source change, while
hand-written `auto` configs keep working exactly as before.

Analog triggers modulate pointer and scroll speed around the configured baseline
speed. `decel_axis` (default `ABS_Z`, the left trigger) is a
precision/deceleration control and `accel_axis` (default `ABS_RZ`, the right
trigger) is a boost; either can be swapped to the other analog trigger or to
any controller button, which acts as a binary 0/1 pedal (`smoothing_ms` ramps
it), and the two must differ. The Analog tab's Acceleration view puts the
Enabled tick first in each block, then both inputs with their multipliers and
smoothing in one frame, with the chart beside it (below when narrow). With Sync
off, a "Shared" frame holds the inputs, SOCD, and the pull shape (deadzone,
curve, points) because both consumers read them; each consumer then has its own
Enabled, multipliers and chart. A
selected trigger links to the input row that reads it. Trigger depth is
deadzoned and shaped, then combined multiplicatively with separate deceleration
floors (0.0–1.0), boost caps (1.0–100.0), and smoothing
for pointer and scroll. A floor of exactly 0.0 is a full stop: the decel factor
follows the same curve as any floor with 0.01 standing in (`0^shape` would stop
at the deadzone), and becomes exactly 0 only at full pull. `smoothing_ms` ramps
changes. The shape is either
the legacy power curve or an optional ordered list of up to five piecewise-linear
`trigger_points`; empty points preserve the legacy behavior. Each consumer has its own pull shape (`trigger_*` for the pointer, `scroll_trigger_*` for scroll; Sync copies the pointer's) with a pull cap (`*_trigger_full_pull`, default 1.0): pull at or above it counts as 100%, so a trigger that never reaches 1.0 still gets the full effect, including the zero-floor full stop. `speed_socd`
controls simultaneous decel/accel speed modulation: `last` (most recent press),
`first` (earliest held), `cancel` (neither), `multiply` (both factors),
`prio_decel` (decel wins), or `prio_accel` (accel wins). Trigger bindings and
hold layers still see both raw triggers. The speed multiplier
is smoothed, not the stick position, so trigger ADC noise does not step the
pointer. Both triggers can also form the monitor layer's hold set, and the one
shared `gamepad.navi.pointer.trigger_threshold` (default 0.5) decides when a
trigger counts as held. Layer actions take precedence when the D-pad is used.

Scrolling follows the pointer's held-input model. The stick axis is
deadzoned, shaped by `scroll_curve` (0.05–5.0; `1.0` is linear and preserves
the legacy feel), clamped with any held digital scroll direction, then
multiplied by `scroll_speed` and the configured `scroll_accel` decel/accel
multiplier. Held
D-pad scroll directions integrate every tick like stick motion, while the
press still credits one step so a quick tap matches the old behaviour.
Release removes the direction, the next tick contributes zero, and the
existing 0.01-step remainder threshold still emits a pending partial step.
The scroll stick's X axis scrolls horizontally through the same deadzone,
curve, speed, and multiplier; digital scroll bindings stay vertical.
`invert_x`/`invert_y` flip the pointer axes and
`scroll_invert_x`/`scroll_invert_y` flip the scroll axes.
`scroll_enabled` and `scroll_invert_y` keep their existing meanings. Configs
that already bound scroll to the D-pad keep their one-step tap, but holding the
direction now scrolls continuously instead of stopping after one step; that is
the intended parity change, and `scroll_source = "stick"` opts a consumer out
of digital input entirely.

While the manual XMB is open, only the `gamepad.buttons` Popup table acts. Navi
pointer motion remains available, but pointer clicks and Niri actions are
suppressed. New desktop key presses from the pad are dropped, and keys still
held when the popup opens are released first, so nothing sticks in the focused
app. When the XMB closes, navi base/layers resume.
`gamepad.open_combo` is active only in navi mode. Presses trigger one action;
releases and repeats are ignored, except that a hold or combo member runs its
own desktop action on release when its hold or combo was not used. A quick tap
of LB/RB/Select/Start therefore still sends Back/Forward/Escape/Super on
release, while LB + D-pad sends only the layer action. Gamepad input is
disabled by default.

The current xpad interface exposes standard Xbox controls only. Full Vader 4
paddles and gyro are a follow-up DInput/vendor-HID source; they are not inferred
from the standard axes.

`gamepad.preset` selects `none`, `auto`, `xbox`, `ds4`, or `flydigi`. At
runtime only `gamepad.buttons` is used: on load, migration writes the preset
table into that map for entries the config does not already set. `preset` still
selects identity detection, the Xbox North/West swap, and the studio drawing.
`auto` maps Flydigi VADER4 devices in Xbox/xpad mode to `xbox`, other
xpad-compatible pads with face buttons to `xbox`, and Sony/DualShock/DualSense
devices to `ds4`; it falls back to explicit bindings for devices without a
recognized layout. D-pad `ABS_HAT0X`/`ABS_HAT0Y` axes are translated to the
configured `BTN_DPAD_*` actions, with neutral values acting as releases and no
repeat while a direction is held. A device that reports both hat axes and D-pad
key events produces one action per direction.

`gamepad.open_combo` lists at least two unique evdev button names or 16-bit
codes. Holding them simultaneously on one device opens the manual popup from
hidden or peek through the same desktop `xmb.open` path as a button binding,
and does nothing when the manual popup is already open. The press that
completes the combo does not run that button's own action, and its members do
not tap their own actions on release. Further repeats are suppressed until one
combo button is released. An empty list disables the combo.

The daemon rescans `/dev/input/by-id` every 500 ms, starts a reader when a
controller appears, and stops/joins readers when it disappears. Configured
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

When `behavior.move_popup` is enabled, pressing the configured popup border and
moving beyond `behavior.drag_threshold` moves the panel for that session.
`peek.move_popup` separately opts an armed peek into this movement; passive peek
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

## Noctalia taskbar integration

Each taskbar widget must target one Niri output.
Each widget must route focus, workspace cycling, and drag through `niri-xmb`.
Taskbar focus changes must not raise peek unless the event policy requests it.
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

A configured middle-click command must replace native window close.
An omitted or empty command must keep native window close.
Middle-click behavior must apply to grouped and running pinned icons.
An output-specific widget must remain empty when its output is absent.

Noctalia dock reordering must apply only to pinned applications.
The configured hold delay must expire before a pinned icon moves.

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
A missing configuration file must use the complete built-in configuration.

An empty value is not an omitted value.
Invalid TOML, a wrong type, or an unknown preset must return an error.
`niri-xmb restart` must validate configuration before it stops the active daemon.
The active daemon must keep its current configuration after validation failure.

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

## Config studio numeric inputs

Each numeric row pairs a slider with an editable value box.
The slider spans a typical range around the daemon default, so the default sits near the middle of the bar.
The value box accepts every value the daemon validates, including values outside the slider's range; the slider then shows its knob at the nearer end without changing the value.
The daemon's validated range stays the only validation limit, and its error appears under the field.

## Config studio save controls

The sidebar footer holds the save controls: one status text, undo and redo, the Changes button, a Manual / Hot save switch, and the Save button.
Manual and Hot save exclude each other.
The Save button appears only in Manual mode; Hot save mode saves and restarts after each valid edit.
The studio remembers the chosen mode between runs.
The Changes button opens a popover beside the footer. It lists each pending config key with its old and new value, and it validates the edits with the daemon.
The popover opens the validated TOML or the saved config file in the default text editor, or the config folder in the file manager.
It never embeds a TOML view.
A window narrower than 700 px replaces the sidebar with a bottom bar that has the same controls.
