# Changes

## Unreleased

- Add Razer Tartarus Pro visual mapper and Logitech B100 foot pedal mic controls in a dedicated `Tartarus` section with CLI parity (`niri-xmb tartarus`, `niri-xmb pedal`).

## 0.5.0 (2026-12-30)

- Keep the active gamepad mode across a daemon restart (including Config Studio Hot Save) when `gamepad.mode.default` is unchanged; fresh logins, reboots, and explicit default-mode changes start in `gamepad.mode.default`.
- Change `gamepad.mode.reset_on_disconnect` to return to `gamepad.mode.default` instead of always Game, and keep counting the ten-second disconnect grace across a daemon restart.
- Change Config Studio single-instance launch to focus an existing responsive window that holds unsaved edits instead of replacing it, while keeping clean takeover and hung-window replacement.
- Change clicking an empty part of a workspace row in the panel (and Config Studio's live preview) to focus that workspace, move selection to it, and honor `behavior.close_on_workspace_click`.
- Fix a drop from the panel moving focus back to the window that was focused when the panel opened, after you had navigated or clicked somewhere else in it.
- Fix a brief controller disconnect ending Navi mode. `reset_on_disconnect` now waits until every controller has been gone for ten seconds.
- Fix a peek overlay staying on screen when it moved to another display while the pointer was resting on it.
- Fix a panel with `popup.position = "cursor"` jumping when the pointer came back to it or arrived from another display, and moving out of reach when `behavior.close_on_outside_click` is `false`.
- Fix the panel selection staying on the old window after you click another window, or a workspace in the built-in bar, and the panel stays open.
- Fix a dragged peek overlay jumping back when the hotkey turns it into the full panel.
- Fix a window that opens or closes replacing the selection you queued in `deferred` navigation, and a repeated `niri-xmb show` doing the same.
- Fix `close_on_external_focus_change` and `close_on_drop` cancelling a drag in progress, and `close_on_drop` closing a panel that was reopened before the drop finished.
- Reduce idle wakeups of the Noctalia v5 bar strip from about 62 per second to one.
- Fix stale pixels appearing outside the popup after a display resize or scale change when Wayland SHM buffers reuse freed pool slots.
- Fix deferred Wayland flushes waiting on idle poll timeouts instead of retrying as soon as the socket becomes writable, release `wl_keyboard` objects on capability removal, and avoid redrawing every surface while an unconfigured surface awaits its first configure.
- Fix initial Niri event-stream replay publishing an empty-workspace frame when non-window events arrive before `WindowsChanged`.
- Fix thick popup borders clipping during open animations or leaving uncleared trails when shadow spread is small, and redraw the built-in bar when drag-ghost validity changes without cursor movement.
- Speed up popup navigation, open/close animation scaling, built-in bar rendering, icon blitting, text drawing, and snapshot serialization through steady-size premultiplied icon and sprite caches, SSE2 separable animation scaling, SWAR blending, and zero-clone snapshot projection.
- Fix a window drop reporting `drop confirmation timeout` after it worked, when another layout change arrived in the same burst of Niri events.
- Fix the daemon recreating closed bars and hidden panel surfaces in a loop while Niri removes an output.
- Fix the panel not moving at the start of a border drag when an earlier drag had gone past a screen edge.
- Fix gamepad pointer and scroll events repeating one timestamp after the daemon has run for 49.7 days.
- Fix the built-in bar not marking a workspace as urgent when only a window on it is urgent.
- Change `output` in `[[bars]]` and `[[popup.placements]]` to reject names with spaces, such as a monitor's make and model, which never matched an output. Config Studio marks such a name when it is typed; one already in the config file is ignored with a warning.
- Fix the manual panel ignoring clicks, hover, drag, and scroll inside the panel when `behavior.close_on_outside_click` is `false`.
- Fix the Noctalia v5 bar hiding urgent or focused empty workspaces when `hide_empty_workspaces` is enabled, guard poll and mirror JSON decoding against decoder exceptions, and skip wheel cycle commands when the target output is unknown.
- Fix `niri-xmb subscribe` writing a truncated trailing line on mid-frame daemon disconnect that could merge with the following `connection` frame.
- Fix inactive workspaces on the same output keeping stale `focused` state after an unfocused workspace activation.
- Fix FlyDigi macro saves failing readback verification on Vader 4 hardware by syncing macro trigger keys to target `0x20` (`Macro`), showing `Macro` in Config Studio instead of `Unknown ID 32`, and rejecting conflicting `controller set-key` remaps on macro buttons.
- Fix dropping a window between workspaces landing one row off, or reporting a failure after it worked, for users of Niri's `empty-workspace-above-first`.
- Fix an app installed while the daemon runs showing a letter instead of its icon until a restart.
- Fix Config Studio losing every other default binding when the first one was changed in a config without a bindings table, never keeping a cleared default binding, and failing to save a first change to the panel keys: the untouched defaults are now written with the edit.
- Fix a held gamepad button bound to horizontal scrolling moving one step and stopping.
- Fix a modset held with a trigger letting go when the panel opens or closes, so a trigger chord can toggle the panel repeatedly like a button chord; and fix `trigger_threshold = 0` leaving a trigger modset stuck on.
- Fix `niri-xmb update` leaving an installed Noctalia v5 plugin at its old version, and installing Config Studio for users who set it up with `--no-studio`.
- Fix FlyDigi Not Connected status card showing duplicate `Retry` beside `Refresh` and shifting cards below when the controller disconnects.
- Fix urgent windows and workspaces not lighting up in the Noctalia strip or the built-in bar until something else changed: urgency now advances `generation`, so neither discards the update as a repeat.
- Fix the daemon exiting when it starts with every display off or unplugged; it now waits for an output to attach.
- Fix the panel staying open unseen after its display is unplugged or power-cycled, which made the next toggle do nothing and kept peek off.
- Fix a drag surviving the loss of the surface it started on, where a later click could drop the window; and fix a bar drag being cancelled when the peek overlay timed out.
- Fix every workspace showing empty for one frame when the daemon connects or reconnects to Niri.
- Fix a theme file with the deprecated `show_urgent_ring` key stopping the daemon from starting.
- Fix Config Studio showing an old FlyDigi battery level, active slot, and `Connected` state: every slot read and save now refreshes them, and a controller that stopped answering shows as not connected with edits kept.
- Fix FlyDigi saves rewriting stored bytes of settings that were not edited, which could drop macros the editor cannot represent when only a name or key mapping changed.
- Fix `controller restore --slot` rejecting the automatic backup made before a lighting write.
- Change Config Studio `Controller › Buttons` to a full-width single-column workspace: Base, modset chips, utility toggles, and selected-modset Name/Delete sit adjacent in one compact control band; **Modset Settings**, **Press Together**, and **Display · N Changes** open inside the full-width reserved dock without shifting layout; the dock scales its square ANSI keyboard and arranges Mouse, Keyboard, Modsets, and Desktop / Niri across the full width; and redundant explanatory labels are removed.
- Add key combo bindings such as `key.leftctrl+w` and `key.ctrl+shift+t` (up to 4 keys, pressed in order and released in reverse), with **Modifiers** toggles on the Config Studio dock keyboard.
- Change Config Studio modsets into bindable modifier keys: drag **New Modset** (or an existing modset, to move it) from the dock's **Modsets** group onto a button, and that button holds the modset and nothing else. The dock shows every action to drag when no control is selected; a modset key's dock offers **Edit Modset**, **Delete Modset**, and **Chord With**; the row under the layer chips holds the selected modset's **Name** and **Delete Modset**.
- Change modset buttons to hold only their modset: their Base binding no longer taps on release, and the defaults drop LB = mouse Back and RB = mouse Forward. A Base binding left on a modset button logs a warning and never runs.
- Add chord modsets again: an activator may list 2 to 4 modset keys (such as LB+RB), each a modset key of its own; the largest fully held activator wins. Chords whose buttons are not all modset keys are ignored with a warning on load.
- Fix Config Studio failing to load configs that make the daemon log a warning: daemon logs now go to stderr, away from `config-json` output.
- Change the default modsets to LB and RB, each a single modset key.
- Fix popup window titles colliding with neighboring icons, hovered workspace outlines, and drag insertion lines; soften vertical edge fade on narrow scrolled stacks, add contrast-aware light-theme fallback icon tiles, and clarify window hover and floating rings.
- Change Config Studio Panel and Bars pages to pin `Live Preview` while scrolling, mark theme-file-owned style fields with accent dots and a save-target legend, separate bar-only `Surface` and `Gap` into a `Bar Style` card, widen sliders to two-column grids, and gate inactive `Fixed X/Y` and `Follow Delay` fields.
- Change Config Studio first-run setup to reserve a slim centered bottom key-hint bar (eliminating control overlap), center the `Gamepad Off` opt-in card, show Title Case labels in `Preset`, `Default Mode`, and `Theme File` dropdowns, paint crisp vector shoulder/trigger badges with shape-matched activator halos, align `Speed Pedals` with `Pointer Curve`, and put Keyboard search and filters on one toolbar row.
- Add opt-in `style.panel_bevel` and `style.focus_rim` toggles (both default `false`) plus four swappable `*-crisp.toml` theme presets (`liquid-glass-crisp`, `dank-crisp`, `material-3-crisp`, `noctalia-crisp`) selectable under `Panel › Theme › Theme File` while keeping existing theme files unchanged.

## 0.4.0 (2026-12-03)

- Overhaul onboarding to be Panel-first and modular: lead `README.md`, `CONFIG_STUDIO.md`, and `niri-xmb-config-studio.desktop` with the workspace Panel and split optional guides into `docs/{noctalia,gamepad,flydigi}.md`; default `gamepad.enabled` to `false` (skipping `/dev/input` discovery, `/dev/uinput` emitter setup, and Studio pad takeover until enabled); accept `[panel]` as a serde alias for `[popup]` and reject unknown top-level config keys; add `niri-xmb init`, align `config/niri-xmb.toml.example` strictly with built-in defaults, and tighten `--help` and CLI diagnostics.
- Make `setup.sh` modular (`--no-studio`, `--noctalia`, `--gamepad`, `--flydigi`, `--autostart=auto|systemd|niri|none`, with a single interactive prompt on TTY): select one autostart path, start the daemon immediately when in a session, print a ready-to-paste `Mod+Z` toggle bind, fix KDL include/symlink/absent-config handling, bundle the Noctalia v5 plugin in release tarballs, split `scripts/install-udev-rule.sh` flags, update `ports/noctalia-v5/config.toml.example`, and align `bar.luau` default `group_opacity` to `0.95`.
- Reorder Config Studio to **Panel → Bars → Keyboard → Controller → FlyDigi** (landing on Panel with remembered last section), promote **Bars** with a top `bars_enabled` toggle and `"Automatic"` empty-list state, remove the blocking `"Initialize Config"` gate for absent files, show a one-click **Enable Gamepad** card when disabled, require explicit **Read Controller** activation before FlyDigi USB access (avoiding `xpad` detach on rail click), remove the duplicate nav-rail brand header, defer keyboard shortcut scanning until Keyboard is visited, scope shortcut discovery to Niri and detected desktop layers, size Key Drawing from card width, and remove the Source Coverage card and telemetry stats strip from the Keyboard page.
- Fix Config Studio `Ctrl+Z`/`Ctrl+Shift+Z` and `Hot Save` editing: clear cached numeric and colour drafts on undo/redo, coalesce slider drags and typing into single undo steps, keep `Ctrl+Z` local inside non-model text fields, fix `Ctrl+Shift+Z` redo, and batch Hot Save settles across typing and undo bursts without retrying failed saves.
- Harden daemon lifecycle, IPC, Niri drops, and updater: acquire the instance lock before Wayland/gamepad/mirror startup, handle `SIGTERM`/`SIGINT` and `Quit` with fast client shutdown, guard mirror cleanup by `(dev, ino)`, wait for lock release on restart/takeover, use a private temp directory and normalized tag in `update`, redraw per ready surface, enforce per-step Niri drop budgets/timeouts, fix `MoveNewWorkspace` and joined-column drop plans, confirm drops on fresh generations and workspace IDs, seed `FocusWatcher` from the initial snapshot, and harden subscribe error handling and control protocol validation.
- Harden Wayland rendering and icons: decode 1/2/4/16-bit and indexed PNGs safely without panicking, render HiDPI surfaces at physical pixel scale with matched pointer/scroll/touch/hit coordinates, preserve cursor/frame-callback/buffer lifecycle across output hotplug and compositor changes, honor configured bar thickness and preview bounds, and fix animation/text wrapping edge cases.
- Harden gamepad discovery, navigation, and FlyDigi support: decode multi-word Linux evdev bitmaps accurately, keep explicit device paths exact, separate focus/popup latch revisions from scroll ticks, preserve modset overlays across releases, avoid cross-controller input bleed and stale reader threads, release grabbed devices on shutdown, preflight FlyDigi restores before USB writes, fix trigger auto-trigger/motor single-source-of-truth serialization, wait for real USB command replies and restore active slots cleanly, and guard FlyDigi UI saves, backups, macros, and lighting switches.
- Harden Config Studio persistence, undo, validation, widgets, and bindings: rebind theme ownership and canonicalize styles across theme undo/redo, serialize disk writes and fence stale save/restart/validate results by document generation, validate effective drafts and recover partial section errors, preserve inline TOML tables and comments, enforce owner-private atomic writes and `(pid, starttime)` single-instance takeover checks, synchronize evdev takeover grabs, move Changes validation off the UI thread, fix colour/numeric/OSK/focus/curve/shortcut/bindings edge cases, and expand catalog/i18n coverage.
- Harden the Noctalia v5 Luau plugin: fence late and trailing frames on terminal errors or `stream_end`, guard 30s mirror resync and discovery recovery, reconcile `allow_column_join` and multi-row/cross-output/floating drops cleanly, preserve exact touchpad scroll accumulation, and clear transient error/overlay state on timeouts and config changes.
- Harden `setup.sh`, packaging, CI, and mechanical rules: reject corrupted Niri config marker blocks without touching `config.kdl`, normalize and escape KDL paths safely, align RPM/systemd/udev/desktop install scripts, enforce `--locked` CI builds and release asset verification, and close test-module and field-activation bypasses in mechanical rules.

## 0.3.0 (2026-11-29)

- Add `gamepad.studio_navigation` and the Device `Studio Navigation` toggle to inspect controller input without moving Config Studio focus or switching pages.
- Add an inline `Switch Controller` action in FlyDigi settings, allocate unique timestamped backups, and report uncertain hardware writes alongside backup paths.
- Fix Config Studio persistence to keep save–undo baselines synced, preserve config and theme symlinks, verify both file hashes before commit, initialize missing configs on request, and confirm before discarding dirty drafts on `Load`.
- Fix Config Studio layout and live preview to apply unsaved theme edits immediately, retain the last valid preview frame when a draft fails validation, keep `Hot Save` in a fixed sidebar slot, separate Save/Restart/Load errors from field validation counts, and remove the broad Theme write note and duplicate Device button-glyph selector.
- Fix Bars `Edge` and `Align` dropdowns to display Title Case labels while keeping lowercase TOML keys.
- Fix Config Studio controller fallback to honor `gamepad.enabled` and D-pad hat events, keep transient reconnects from dropping live stream status prematurely, resolve Niri keymaps via `NIRI_CONFIG` and `XDG_CONFIG_HOME`, and normalize numeric button binding keys.
- Fix daemon drop deadlines, Niri socket retry safety, `close_on_drop` timing, narrow popup title truncation, output hotplug bar preservation, Wayland cursor/flush reporting, monotonic reconnect stream epochs, and evdev grab gating.
- Fix the Noctalia v5 bar plugin to order frames by stream epoch, keep floating windows out of tiled insertion markers, bound scroll flush intervals, and honor `hide_empty_workspaces` when drag is enabled.
- Fix `setup.sh` and release packaging to bundle `udev/61-niri-xmb-flydigi-usb.rules`, escape install paths cleanly, preserve Niri config symlinks and file modes, and enforce workspace AST lint-ratchet and CI checks.

## 2026-11-13

- FlyDigi status shows battery levels and charging state instead of treating raw values as percentages.
- FlyDigi configuration prefers the wired connection and releases its USB session after each studio operation.
- The studio reports input restoration failures, rejects stale profile writes, and preserves failed parts of partial saves.
- Explicit gamepad paths remain exact; missing devices appear in discovery diagnostics.
- Profile reads and writes restore the previous active slot. Saves commit controller memory and advance its configuration revision.
- Raw profile restoration preserves settings and padding, with a new save revision. The revision is read-only in the studio.
- Profile lighting fields identify their unverified visible effect.
- Advanced lighting saves preserve the profile and support changing colours back after a save.

Wired status, profile and lighting persistence, slot isolation, and restoring the
original settings passed on the controller. The owner confirmed steady magenta
from advanced lighting and wired FFXIV input in Game mode.
Wireless game recognition, transport switching, charge-state changes, and the remaining
physical configuration effects still require acceptance checks.
