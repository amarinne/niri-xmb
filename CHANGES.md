# Changes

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
