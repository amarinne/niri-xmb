# Noctalia v5 plugin (`amarinne/niri-xmb`)

Native Noctalia v5 workspace-strip plugin (`plugin_api = 23`, `min_noctalia = "5.0.0"`). Each widget instance displays one Niri output while the standalone `niri-xmb` daemon owns state tracking, Niri actions, and the workspace Panel.

For installation paths (`setup.sh --noctalia`, RPM, and source) and onboarding steps, read [docs/noctalia.md](../../../../docs/noctalia.md).

## Minimal configuration

```toml
[plugins]
enabled = ["amarinne/niri-xmb"]

[[plugins.source]]
name = "niri-xmb-local"
kind = "path"
location = "/home/YOUR_USER/.local/share/niri-xmb/noctalia-v5/plugins"

[bar.main]
start = ["niri-xmb-main"]

[widget.niri-xmb-main]
type = "amarinne/niri-xmb:workspace-strip"
target_output = "" # automatic host output, or explicit connector name like "eDP-1"
capsule = false
active_indicator_mode = "dot" # "dot", "underline", or "none"
backend_command = "niri-xmb"
allow_drag = true
allow_column_join = false
preserve_cursor_after_drag = true
hide_empty_workspaces = false
hide_when_output_missing = false
icon_size = 22
group_opacity = 0.95
poll_interval_ms = 250
```

- Set `capsule = false` on the widget instance: the plugin draws and resizes one capsule per Niri workspace; a bar-level capsule would wrap the entire strip.
- After confirming the strip works, set `bars_enabled = false` in `~/.config/niri-xmb/config.toml` so native bars do not duplicate it. Keep the `niri-xmb` daemon running for snapshots, event streaming, clicks, wheel cycling, drops, and the Panel.

## Optional: Patched Noctalia fork host extensions

Bar-side declarative drag and drop (distinguishing click from drag and passing release coordinates to `niri-xmb drop` for cursor restoration) relies on host plugin API extensions in the patched Noctalia v5 fork. Standard Noctalia v5 supports display, icon resolution, click-to-focus, wheel cycling, and event streaming.

## Application icons

The plugin sends multiple identity candidates to Noctalia's application icon resolver: explicit desktop metadata, Niri `app_id`, common terminal-class suffixes, and stable icon-like window titles (so a class such as `btop-terminal` resolves `btop.desktop`). Noctalia owns desktop-entry matching and icon-theme lookup.

## State transport

When Noctalia provides `runStream()`, the widget starts one `niri-xmb subscribe` child and consumes the daemon's NDJSON state stream without spawning per-tick `snapshot` or `status` processes during normal updates.

- Frames are decoded as they arrive and applied at most once per update tick. Repeated generations collapse to the newest complete frame; an older generation or `content_revision` never replaces a newer one.
- The strip ticks every 16 ms while frames or input arrive and once a second when nothing changes. A new frame, wheel step, click, or drop restores the fast tick at once.
- Title-only updates preserve `generation` and bump `content_revision`.
- Pointer, press/release, drag-threshold, and keyboard callbacks stay immediate; state application and icon resolution wait for the tick.
- The stream appends a private `stream_end` frame so an exited child triggers bounded relaunch with backoff (capped at three launches per runtime).
- If `runStream()` is absent, rejected, or hits a non-retryable error, the widget falls back to mirror/process polling controlled by `poll_interval_ms`.
- Noctalia drops a single `runStream` line above 64 KiB while the daemon allows 256 KiB frames. If the initial snapshot is oversized, polling stays active. A healthy stream also re-reads the mirror every 30 seconds as a safety net.

Noctalia has no stop handle for `runStream()` at API level 23, so one child persists per widget instance until the entry reloads. The daemon bounds active subscribers at eight; keep widget instances below that limit.

## Wheel input

`onScroll` keeps complete signed host steps (for example a free-spin burst of `5`) and accumulates only sub-step fractions per axis. A fraction must reach one host step before queuing a workspace or window move. One callback adds at most one fractional step; a direction change, new gesture, config change, or pure whole-step wheel event clears the remainder. Coalescing stays at 40 ms, with independent vertical and horizontal accumulators.

## Checks

Run the deterministic Luau test harness (mocks the Noctalia host to test stream framing, batching, fallback polling, focus/cycle intents, and drop callbacks):

```sh
luajit ports/noctalia-v5/plugins/niri-xmb/tests/run.lua
```

Verify live Noctalia delivery and input behavior inside a running Niri + Noctalia session.
