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

Optional evdev gamepads start in **game** mode. The daemon reads configured
device paths; an empty list discovers gamepad event nodes under `/dev/input` by
their input capabilities. Outside the manual popup, game mode leaves the pad
ungrabbed so games receive normal input. The mode toggle
(`gamepad.mode.toggle`, default `BTN_MODE`+`BTN_START`) switches to **navi**
mode, which grabs the device and activates desktop navigation. The completing
toggle press is consumed. With `reset_on_disconnect`, the requested mode resets
to game only after no readers or candidate devices remain.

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

Shoulder sets under `gamepad.navi.xhb` add six fixed override tables: `l`,
`r`, `ll`, `rr`, `l_r`, and `r_l`. Base remains `gamepad.navi.bindings`.
The feature is enabled by default. Empty set tables preserve legacy bindings.

L1 (`BTN_TL`) and R1 (`BTN_TR`) are digital set modifiers. A press activates
L or R immediately. An unused release followed by the same button's second
press within `double_tap_ms` activates LL or RR for that hold. The default is
280 ms; valid values are 150 through 500 ms. The window starts at release,
so it adds no latency to the first hold. Another button press cancels the tap
candidate. A double hold does not arm a third tap as another double hold.

`xhb.activation` selects the control type. `hold` is the default and matches
the behaviour above. `toggle` latches L or R on a clean L1/R1 tap released
without another button press; tapping the latched side again unlatches, and
tapping the other side switches. It has no LL, RR, or ordered pair sets, and a
physically held side stays active regardless of the latch. `mixed` keeps the
single and ordered hold behaviour but has no LL/RR double sets; a clean press
released within `double_tap_ms` latches, with the same tap-to-clear and
other-side switching as toggle.

Holding L1 then pressing R1 selects L>R (`l_r`). Holding R1 then pressing L1
selects R<L (`r_l`). Event arrival order selects the first modifier when
both presses arrive in one batch. Releasing either modifier immediately
selects the remaining modifier's single or double set. Releasing both selects
Base. By default, actions do not clear or latch a set.

`xhb.return_after_action` defaults to false. When true, a button action taken
from the active set's own table returns to Base: an LL/RR hold falls back to
L/R for the rest of that hold, and a toggle or mixed latch clears. A Hold or
Base fall-through does not return. Mode switches and disconnects clear all tap,
order, and latch state.

An explicit active-set binding wins. An unassigned button uses the existing
most-specific legacy Hold, then Base. This compatibility fall-through is a
deliberate extension of direct-to-Base fallback: it preserves every custom
button or trigger Hold and gives L/R their default workspace/window actions
without copying tables. No set migration rewrites or deletes legacy bindings.
The Buttons page keeps the existing Hold editors alongside the seven set views.
The shoulder views use four square crosses: D-pad and face buttons for L1,
then the same pair for R1. Each slot accepts action drops from the existing
dock. Clicking a slot selects its set and opens the dock. Extra buttons stay
available below the grid. Base, Popup, and legacy Hold editors keep their
controller views.

A passive learning overlay uses the same slot positions on the focused output.
It shows the effective bindings, including legacy Hold and Base fall-through.
The held side is enlarged by 18 percent and marked active. LL and RR use the
same side as their single holds. Ordered holds emphasize the second shoulder
and display the ordered set name. The other side previews its single set.

`xhb.overlay` defaults to true. `xhb.overlay_always` defaults to false, so the
guide appears during shoulder holds. Enabling the second setting keeps both
sides visible between holds in Desktop mode. Turning off the first setting
hides the guide after learning. No timer disables it automatically. The guide
never accepts pointer or keyboard input. Game mode, an open popup, and the
last controller disconnect hide it. Per-device status exposes `active_set`
for diagnostics. With multiple controllers, an active set wins; device path
order breaks ties.

A modifier always keeps its Base tap when unused. Any other button pressed
during its hold suppresses that tap, including a button using fall-through.
Holding both modifiers suppresses both taps. The first unused tap is sent
immediately on release even when a later press becomes a double hold. Modifier
buttons cannot have set-table actions; edit their tap in Base. Keys, pointer
buttons, and digital motion keep their press-time action until release across
set changes. Deferred combo members can use a set action on an unused release.

Analog triggers remain speed pedals in every set. The monitor Hold and all
custom trigger Holds remain active, and `trigger_threshold` retains its existing
meaning. Popup actions, the open combo, and the Game/Desktop toggle keep their
existing precedence. `xhb.enabled = false` disables set selection without
removing the stored tables or changing legacy Holds.

The popup has eight verbs under `gamepad.popup`: `up`, `down`, `left`,
`right`, `confirm`, `next`, `previous`, and `close`. Each row has a keyboard
`key` and a nonempty `buttons` list. Keys are XKB keysym names; defaults are
Up, Down, Left, Right, Return, Tab, ISO_Left_Tab (Shift+Tab), and Escape.
Unknown verbs, keys, buttons, missing verbs, and duplicate inputs are invalid.
Keyboard repeat comes from Wayland. The pad keeps its existing D-pad repeat
policy: repeated press reports redispatch, repeated held hat values do not.

Default pad inputs are the D-pad, North as a second Confirm input, Select as
a second Close input, LB for Previous, and RB for Next. Confirm and Close also
accept `auto`: Xbox-style Confirm is South and Close is East; PlayStation-style
Confirm is East and Close is South. Existing controller identity resolution
and `gamepad.hints` select this family independently of the mapping preset.
Explicit evdev names or numeric codes replace automatic face buttons.
PlayStation Close changes from the old popup table's East to South, retaining
Select as an alias. This follows the circle-confirm and cross-cancel convention
and prevents East from serving both Confirm and Close.

Popup input works in game and navi modes. Opening the popup grabs the pad;
closing it restores the mode's grab policy. The requested and effective mode
stay unchanged. Mode toggle and the ten-second rescue hold remain active.
The popup owns buttons even while the studio is focused. Studio bindings have
priority over sets, Holds, and Base only outside the popup.

Start and Guide have no default popup verb. `xmb.open` belongs to the desktop;
`gamepad.open_combo` opens from navi mode and is empty by default.

The studio's **Reset all** action replaces the popup verb, Navi, layer, and
press-together maps with these defaults in one undoable edit.

The studio's **Buttons** page is specified in
[CONFIG_STUDIO.md](CONFIG_STUDIO.md).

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

Analog triggers scale pointer and scroll speed. `decel_axis` (default `ABS_Z`)
brakes; `accel_axis` (default `ABS_RZ`) boosts. Either accepts the other
trigger or a button, which acts as 0/1 and is smoothed; the two must differ.
Pull is deadzoned and shaped, then capped by `*_trigger_full_pull` (default
1.0): pull at or above the cap counts as 100%.

A `decel_floor` of exactly 0.0 is a full stop once the shaped pull reaches 1.0
(full pull, or the lower `*_trigger_full_pull` cap). Short of that the factor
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
releases and repeats are ignored, except that a hold or combo member runs its
own desktop action on release when its hold or combo was not used. A quick tap
of LB/RB/Select/Start therefore still sends Back/Forward/Escape/Super on
release, while LB + D-pad sends only the layer action. Gamepad input is
enabled by default. Desktop startup stays in game mode without a grab while the popup is hidden.
Explicit `enabled = false`, startup mode, and grab settings are preserved.

The focused `niri-xmb-config-studio` window forces navi mode. Its
`gamepad.navi.studio.bindings` table overrides shoulder sets, Holds, and Base.
Unbound buttons inherit their desktop roles. A missing studio table uses the
built-in navigation keys; an empty bindings table inherits all of Base. The
manual popup has priority while it owns keyboard focus. Focus, mode, popup,
and default-controls changes cancel deferred input, release emitted holds,
and require held inputs to return to release or neutral.

`niri-xmb gamepad default-controls on|off|status` controls a runtime recovery
map. It uses built-in bindings, combos, mode toggle, and analog tuning without
rewriting the config. Holding L3 + R3 for ten seconds toggles recovery, with a
countdown on the learning surface after three seconds. Set
`gamepad.rescue_combo = false` to disable the gesture. Recovery forces navi
mode and ends when disabled or when the daemon restarts.

`gamepad.hints` stores `auto`, `xbox`, `playstation`, or `nintendo` independently
of the mapping preset. Status reports `hints_resolved`, `active_device`,
`default_controls`, per-path `readers` with grab ownership and errors, and
`studio_effective` (explicit studio entries over Base at rest).
Automatic hints follow the last deliberately used pad. Startup and ties use
path order. A failed navi grab retries every 250 ms for five seconds.

The current xpad interface exposes standard Xbox controls only. Full Vader 4
paddles and gyro are a follow-up DInput/vendor-HID source; they are not inferred
from the standard axes.

`gamepad.preset` selects `none`, `auto`, `xbox`, `ds4`, or `flydigi` for device
mapping and the Xbox North/West swap. It does not add or change popup bindings.
The studio drawing follows `gamepad.hints` (Auto resolves from the connected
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
hidden or peek through the same desktop `xmb.open` path as a button binding,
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
