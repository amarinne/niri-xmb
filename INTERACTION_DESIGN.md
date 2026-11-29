# Peek and drag interaction design

This document defines two interaction changes for `niri-xmb`.
It does not authorize implementation work.

The first change makes peek follow spatial navigation.
The second change adds a live drag preview with an opening gap.

## Design goals

- Peek must report movement of the Niri workspace view.
- Peek must not report a focus change that does not move the view.
- Drag must show the expected result before pointer release.
- The daemon must remain usable without Noctalia.
- All frontends must use the same drop plan and commit rules.
- A failed commit must not leave a false preview on screen.
- The design must not use a fixed delay to hide a race.

## Peek semantics

Peek represents spatial movement. Peek does not represent focus itself.

### Events that must show peek

Show or extend peek after either event:

1. The focused workspace changes up or down on the same output.
2. The scrolling layout view moves left or right in the focused workspace.

A horizontal scroll can occur with or without a focused-window change.
The view movement is the trigger.

### Events that must not show peek

Do not show peek after these events:

- Focus moves between windows while the workspace view stays in one position.
- Focus moves between rows in one stacked column while the view stays in one position.
- Focus moves to or from a floating window while the tiled view stays in one position.
- A window opens, closes, moves, or resizes without navigation.
- Focus moves to another output without a workspace or view movement on the original output.
- XMB performs a focus or drop action.
- Niri overview is open.

These rules replace the idea of `peek.on_window_focus`.
That name describes an input event, not the required visual result.

### Current support

The current daemon triggers peek only on settled workspace focus changes on
one output (`crates/niri-xmb/src/focus.rs`). `WorkspaceActivated` provides the
workspace identity and focused state, and the settled snapshot records the
focused workspace ID.

The horizontal view-scroll detector below is a proposal and is not yet
implemented. Niri IPC 26.4 does not send a workspace view offset or
view-scroll event. It sends `WindowLayoutsChanged` events instead, where each
tiled window can contain `tile_pos_in_workspace_view`.

That data supports a high-confidence inferred detector, but does not resolve
every one-window or layout-change ambiguity.

### Horizontal view detector (proposed)

Run the detector on settled snapshot bursts.
Do not require a focused-window change before the detector runs.

For the focused workspace, compare stable tiled windows in two snapshots.
A stable tiled window has all these properties:

- The window ID is present in both snapshots.
- The workspace ID is unchanged.
- The `pos_in_scrolling_layout` value is unchanged.
- The floating state is unchanged.
- The tile size is unchanged within a small tolerance.
- Both snapshots contain `tile_pos_in_workspace_view`.

For each stable window, calculate this value:

```text
horizontal_delta = current_tile_x - previous_tile_x
```

Classify the burst as a horizontal view scroll only when these rules hold:

- At least one stable tiled window has a material horizontal delta.
- Stable witnesses agree on one horizontal delta within a small tolerance.
- The change is a rigid horizontal translation, not a column reflow.
- No workspace topology change explains the translation.
- No XMB action suppression is active.

Use the median witness delta as the candidate translation.
Ignore vertical tile movement for peek classification.
Ignore all floating-window positions.

Use captured Niri events to set the delta and tolerance values.
Do not expose these detector values as normal user configuration.

### Ambiguous horizontal changes

A single stable tiled window can move because Niri centered or resized it.
That result can look equal to a view scroll in current IPC data.

Use this fallback order:

1. Accept a rigid translation with two or more stable witnesses.
2. Accept one witness only when live tests prove the case unambiguous.
3. Ignore an ambiguous change instead of showing a false peek.

If one-window scroll detection is required, add a small Niri IPC feature.
Expose the workspace view origin or emit a workspace-view-changed event.
Keep all XMB rendering and interaction logic in the daemon.

This IPC extension is different from adding XMB to Niri.
Niri would expose compositor state only.

### Peek state model

Replace `WorkspaceFocusMark` with a spatial navigation mark.
The mark must contain these items:

- Focused output ID.
- Focused workspace ID.
- Stable tiled topology signature.
- View-position witness set.

Classify each settled burst as one result:

- `None`
- `WorkspaceVertical`
- `ViewHorizontal`
- `AcrossOutputs`
- `LayoutMutation`
- `Ambiguous`

Only `WorkspaceVertical` and `ViewHorizontal` must trigger peek.

### Peek configuration

Current user settings in `[peek]`:

- `peek.enabled`
- `peek.duration_ms`
- `peek.pointer_takeover`
- `peek.click_through_delay_ms`
- `peek.pointer_leave_delay_ms`
- `peek.border_drag`

Do not add `peek.on_window_focus`. The schema rejects removed or unknown peek
keys.

Treat workspace movement and view scrolling as one product rule.
If separate trigger switches become necessary, use these names:

- `peek.on_workspace_change`
- `peek.on_view_scroll`

Do not expose separate switches before a real use case requires them.

## Live drag preview

The preview must behave like a mobile application grid.
The dragged item lifts from the layout.
Other items move away from the proposed insertion point.
The open gap shows the exact planned result.

### Architecture

Keep drop planning in the Rust daemon core.
Keep pointer hit testing and animation in each frontend.

The daemon core owns these tasks:

- Read canonical Niri state.
- Validate the source and target.
- Apply the configured movement policy.
- Build one projected layout.
- Assign a unique plan ID.
- Commit the plan through Niri IPC.
- Observe the expected postcondition.
- Publish completion or failure.

Each frontend owns these tasks:

- Start and end the pointer drag.
- Draw the drag ghost.
- Detect the current visual drop zone.
- Request a plan when the zone changes.
- Animate actual positions to projected positions.
- Keep an accepted projection visible during commit.
- Animate to canonical state after completion or failure.

The standalone XMB frontend calls the planner in-process.
The Noctalia frontend uses the daemon protocol.
Noctalia must remain an optional frontend.

### Drag session model

Create one drag session after pointer travel exceeds `drag_threshold`.
Give each session a unique `session_id`.

The session must store these items:

- Source window ID.
- Source workspace ID.
- Source column and row.
- Base snapshot generation.
- Frontend capability profile.
- Current target zone.
- Current plan ID.
- Current projected layout.
- Commit state.

The capability profile can disable a feature such as column joining.
The capability profile must not contain movement logic.

### Target zones

Use semantic target zones.
Do not send raw placement rules from a frontend.

Supported zones are:

- Before a tiled column.
- After a tiled column.
- Join a tiled column, when policy permits it.
- Empty tiled workspace.
- Floating workspace area, when policy permits it.

The planner converts a semantic zone into Niri actions.
The planner must also produce the expected final topology.

Do not preview a result that Niri actions cannot reproduce reliably.
Verify joined-column row behavior before enabling a joined-row preview.

### Preview model

A preview response must contain these items:

- `session_id`
- `plan_id`
- `base_generation`
- Source window ID.
- Target workspace ID.
- Validity state and rejection reason.
- Projected columns and rows for affected workspaces.
- Source placeholder state.
- Gap position and gap size.
- Affected window IDs.

Send a new preview only when the semantic target or canonical topology changes.
Do not send every pointer coordinate to the daemon.

The client must move the drag ghost locally on each display frame.
This rule keeps pointer motion independent from IPC latency.

### Visual behavior

When a drag starts, apply these changes:

- Lift the source icon above the layout.
- Reduce the source slot opacity.
- Keep a drag ghost under the pointer.

When the target changes, apply these changes:

- Open a gap with one item width and normal spacing.
- Move affected items from actual positions to projected positions.
- Highlight the destination workspace.
- Show an invalid mark when the planner rejects the target.

For a same-workspace move, the dimmed source keeps its slot (the host cannot animate a lift) while the new gap opens. Dropping onto the source slot is a cancel: the daemon answers `ok: drop leaves the layout unchanged` and changes nothing.
For a cross-workspace move, collapse the source group and expand the target group.

Coalesce pointer updates to one update per display frame.
Restart only the affected item animations when the plan changes.
Do not rebuild unaffected workspace nodes.

### Daemon protocol

Add a versioned persistent protocol for state and drag sessions.
Use one local Unix socket connection per frontend instance.

The protocol needs these client messages:

- `subscribe`
- `drag_begin`
- `drag_hover`
- `drag_commit`
- `drag_cancel`

The protocol needs these daemon messages:

- `snapshot`
- `preview`
- `commit_accepted`
- `commit_complete`
- `commit_failed`
- `session_cancelled`

Send a complete snapshot when a client connects.
Send a new snapshot only when relevant state changes.
Use a latest-value queue for state updates.
Do not let a slow client block the Niri event thread.

Keep preview messages private to the connection that owns the drag session.
Cancel an uncommitted session when its connection closes.

### Commit handshake

Use this sequence on pointer release:

1. The frontend sends `drag_commit` with `session_id` and `plan_id`.
2. The daemon validates the plan against current canonical state.
3. The daemon sends `commit_accepted` before it starts Niri actions.
4. The frontend pins the projected layout.
5. The daemon sends the required Niri actions in order.
6. The daemon watches Niri events for the expected postcondition.
7. The daemon sends `commit_complete` with canonical state.
8. The frontend animates from the pinned preview to canonical state.

If current state changed, re-plan before commit acceptance.
Accept the old request only when the projected result is unchanged.
If the projected result changed, return a replacement preview.
Require the frontend to render and commit the replacement plan.

Reject a stale plan when the source or target no longer exists.
Reject a stale plan when its meaning changed.

This handshake removes the `sleep 0.016` workaround.
The preview is already visible before pointer release.
The frontend does not need one extra frame before the daemon starts the move.

### Failure and rollback

Do not send blind inverse Niri actions after a partial failure.
An inverse action can move a different window after state changes.

Use these failure rules:

- Cancel before commit acceptance: close the preview gap.
- Reject before the first Niri action: restore canonical state exactly.
- Fail after a partial mutation: read live state and reconcile the frontend.
- Time out while waiting for events: refresh state and reconcile the frontend.
- Lose the event stream: stop the transaction and report degraded state.

The daemon must include the failed action step in `commit_failed`.
The frontend must show a short error state on the affected workspace.
The frontend must then animate to the canonical layout.

### State push and responsibility

Daemon state push improves this design.
It removes repeated `niri-xmb snapshot` processes from Noctalia.
It also gives the frontend transaction results without polling.

State push does not make the daemon own frontend rendering.
The responsibility split remains clear:

- The daemon publishes canonical and projected state.
- The frontend publishes pointer intent.
- The frontend renders and animates the result.

Start with complete snapshots because XMB state is small.
Add delta messages only after measurement proves a need.

### Implementation phases

Implement the design in this order:

1. Extract a pure drop planner from `main.rs`.
2. Add projected layout types and planner tests.
3. Add live preview to the standalone XMB surfaces.
4. Add transaction IDs and event-confirmed commit state.
5. Add the persistent frontend protocol.
6. Port Noctalia to state push and live preview.
7. Remove snapshot polling, local optimistic drop logic, and `sleep 0.016`.

Do not make Noctalia support a prerequisite for phases 1 through 4.

## Acceptance criteria

Peek is complete when these tests pass:

- Workspace up shows peek once.
- Workspace down shows peek once.
- View scroll left shows peek once.
- View scroll right shows peek once.
- Continued spatial movement extends the existing peek.
- Focus within a stationary tiled view does not show peek.
- Focus within a stationary stack does not show peek.
- Floating-window focus does not show peek.
- Window lifecycle events do not show peek.
- Layout reflow does not show peek.
- XMB-generated focus changes do not show peek.

Live drag preview is complete when these tests pass:

- A valid target opens the correct gap before pointer release.
- A changed target moves the gap without moving a Niri window.
- Cancel closes the gap and performs no Niri action.
- Commit pins the preview until canonical state arrives.
- A stale plan cannot move the wrong window.
- A partial failure reconciles to live Niri state.
- Standalone XMB drag works when Noctalia is not installed.
- Noctalia uses no fixed sleep for drop ordering.
- Noctalia starts no snapshot process during steady state.

Run live peek tests at integer and fractional output scales.
Run drag tests on one output and across outputs.
Capture Niri event traces for every acceptance case.


## Config studio controller input

The studio is an ordinary desktop window in navi mode. Base bindings and modsets
apply. A button bound to a click clicks. D-pad bindings send their configured
keys, and the stick moves the pointer. Studio focus never forces navi mode.

In game mode, the focused studio is a verb target. The daemon grabs the pad and
resolves the eight verbs from the buttons in `[gamepad.popup]`. This includes
`auto` and `gamepad.popup_confirm_button`. Other buttons are inert, except the
mode toggle and rescue gesture. Analog input produces no desktop output.
Leaving the studio releases its game-mode grab. The mode stays Game.

The manual popup takes priority while it owns keyboard focus, in either mode.
It keeps its existing pointer behavior. A target change resets deferred input
and requires held inputs to return to release or neutral. Ordinary navi focus
changes, including studio focus, keep held-stick motion and clear toggle latches.

Studio verbs travel through `subscribe` as newline-delimited JSON:
`{"type":"verb","verb":"confirm","seq":N,"window":42}`. The window value is
the focused studio ID. Each daemon instance increases the sequence per verb.
Each subscriber keeps an independent FIFO of 32 verb frames. Repeated verbs
stay separate. Overflow drops the oldest unsent verb. New subscribers receive
only new input. Snapshot and gamepad state frames still coalesce.

The studio has no separate binding table, controls card, or situation tab.
Configs containing `[gamepad.navi.studio]` fail with an unknown-field error.
Remove the table or initialize the config.

When the daemon is unreachable, the studio reads the pad directly. Buttons
use the saved popup verb table, including `auto` and
`gamepad.popup_confirm_button`. Unsaved edits do not change input. Buttons
without a verb are inert.

## Config studio navigation tree

The studio drives every control from the eight popup verbs. The keyboard
sends the verbs of the saved `[gamepad.popup]` keys; the pad sends them as
`verb` frames in game mode. Both reach one entry point.

Every frame registers a tree: rail section, page tab, group, and field.
Cards register their groups as they draw. Fields join the smallest card whose
rect holds them. The Buttons Layers chips, drawing callouts, and dock are item
groups. The toolbar and the actions bar are groups past the page's top and
bottom edges.

- Up, down, left, and right move to the nearest sibling in the same row or
  column first, without wrap. Left past the page edge selects the rail.
- Confirm enters one level and lands on the remembered child. A collapsed card
  expands. A checkbox flips and a button runs. A combo opens its list. A
  number opens the step editor on a pad confirm. Text and colour fields open
  the on-screen keyboard and colour editor on a pad confirm, and native
  editing on a keyboard confirm.
- Close goes out one level. In an editor, close cancels and restores the
  value. At the rail, close opens the main menu; close again shuts it.
- Next and previous switch the page tab and keep the depth. Each page keeps
  its own path. In the Layers group, they cycle the layers.
- The ring is the only verb focus indicator. Pointer hover stays plain hover.
  A click on a field moves the ring there.
- The breadcrumb shows the focused path. The hint bar shows each verb's first
  input and its meaning at the current level.

Every registered field has a non-pointer activation. The mechanical rule
`studio-field-activation` and a journey over every page enforce it.

### Analog, Keyboard, and devices

Analog curve groups expose a Point list, Pull and Output percentages,
Delete point, Pull deadzone, Pull cap, and Shape curve. The point list cycles
through every point and + Point. New points use a valid gap. Deletion opens
on Cancel; close cancels. Zero interior points restores the power curve.
Mouse graph dragging edits the same values.

Keyboard separates Search and filter, Results, and Key drawing. Confirm on
Search opens the on-screen keyboard. Each result is a group with a hotkey
button that opens its action and source details. The keymap is read-only.
Confirm on a drawing key filters the results.

Device Settings separates Input, Devices, and Rescue and defaults. Device
rows toggle paths independently. Automatic discovery clears the selection.
Custom paths use individual text fields with hover validation. Diagnostics
separates Live state and Discovery. Up and down on Scroll live state scroll
the read-only view; close returns to its group.

### Popup and FlyDigi lists

A list is a group of row groups. Each row holds its fields and a Delete field.
Delete opens a dialog on Cancel; close cancels and returns the ring to Delete.
A final + Add field adds a valid row and moves the ring onto it. Popup lists
are placements and bars; new rows get an unused live output name. Popup
Inputs is one group with a row group per verb.

FlyDigi cards are groups. Key mapping rows, macros, and macro steps are list
rows. "+ Add" in a key column lists its next unchanged key, mapped to itself.
Delete on a key maps it to itself and turns turbo off. Curves have a fixed
sample count: each curve group has a Sample choice and its Output number.
Each LED group is a row of ten swatches; confirm selects a unit, and the
selected unit's group edits it by picker or by Red, Green, and Blue. A
cancelled step editor restores the profile and the lighting.

## Gamepad modsets

The Buttons page selects Base or a modset from the Layers chips.
Every layer uses the same controller drawing and binding dock.
Overrides use the accent colour. Inherited actions show “(Base)” in dim text.
Activators have a ring and an Activator badge. Trigger axes show “Activator · pull”.
Composed layers inherit Base directly, without inheriting component bindings.
The selected layer shows hold, toggle, mixed, or hold only for composed and trigger inputs.
The collapsed Layer settings group edits activation, name, and activator chips.
The daemon validator prevents invalid chip selections and supplies field messages.
Delete requires confirmation, with Cancel first. The Display chip opens Layout,
Lines, and defaults. The modset cross-grid view and learning overlay are removed.
Modsets affect desktop input without creating a separate Wayland surface.
The rescue hold toggles default controls after ten seconds.

## Config studio viewport and warning stability

Pointer clicks, hover, toggles, and opening a dock, editor, or dialog keep the page scroll position.
A verb or keyboard focus move reveals its target only when it is outside the viewport.
Explicit wheel, PageUp, PageDown, and Diagnostics scroll commands remain available.

Warnings, validation messages, and conflicts use one shared `widgets::warn_hover` helper.
The helper paints a field border and shows hover text without allocating layout space.
Save errors and daemon input status use fixed markers beside the breadcrumb.
Showing or clearing a warning must preserve every control rectangle on the page.
Save remains blocked while invalid, and the action bar counts invalid fields.

The binding dock and Keyboard page use the same key geometry.
Ordinary keys remain square, and the dock board fits its container at every window width.
