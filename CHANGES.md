# Changes

## Unreleased

- Fix Config Studio `Ctrl+Z`/`Ctrl+Shift+Z` and `Hot Save` editing: clear cached numeric and colour drafts on undo/redo, coalesce slider drags and typing into single undo steps, keep `Ctrl+Z` local inside non-model text fields, fix `Ctrl+Shift+Z` redo, and batch Hot Save settles across typing and undo bursts without retrying failed saves.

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
