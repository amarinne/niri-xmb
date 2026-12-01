# Noctalia v5 taskbar plugin

`niri-xmb` includes a native Noctalia v5 workspace-strip plugin (`amarinne/niri-xmb:workspace-strip`). Each widget instance targets one Niri output, resolves application icons through Noctalia, focuses workspaces and windows on click, cycles workspaces on scroll, and routes window operations through the running `niri-xmb` daemon.

## 1. Install the plugin

Pick the plugin path that matches your install method:

- **Release installer (`setup.sh`):**

  ```sh
  curl -fsSL https://raw.githubusercontent.com/amarinne/niri-xmb/main/setup.sh | sh -s -- --noctalia
  ```

  Installs to `~/.local/share/niri-xmb/noctalia-v5/plugins/niri-xmb` (source directory: `~/.local/share/niri-xmb/noctalia-v5/plugins`).

- **RPM package ([niri-xmb.spec.rpkg](../niri-xmb.spec.rpkg)):** installed at `/usr/share/niri-xmb/noctalia-v5/plugins/niri-xmb` (source directory: `/usr/share/niri-xmb/noctalia-v5/plugins`).
- **Source checkout:** point directly at `<repo>/ports/noctalia-v5/plugins`.

## 2. Add the widget to Noctalia

Merge the snippet below into `~/.config/noctalia/config.toml` (replace `location` with your install path above; expand `~` to your full home path if Noctalia requires an absolute path):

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
target_output = ""
capsule = false
active_indicator_mode = "dot"
backend_command = "niri-xmb"
```

Key settings:

- `target_output = ""` follows the bar's host output automatically. Set an explicit connector name from `niri-xmb snapshot` (for example `"HDMI-A-1"`) to pin a strip to a specific monitor or place multiple strips on one bar.
- `capsule = false` disables Noctalia's outer widget capsule so the plugin draws one capsule per workspace.
- `active_indicator_mode` accepts `"dot"`, `"underline"`, or `"none"`.

Validate your Noctalia config before reloading Noctalia:

```sh
noctalia config validate ~/.config/noctalia/config.toml
```

Keep the `niri-xmb` daemon running: it provides snapshots, the state stream, focus and wheel actions, drops, and the workspace Panel.

## 3. Disable native `niri-xmb` bars

Once you confirm the Noctalia workspace strip renders and clicks switch windows, disable `niri-xmb`'s built-in bars so you do not have duplicate strips:

- **Config Studio:** run `niri-xmb gui`, open **Bars**, turn off **Bars Enabled**, and click **Save & Restart**.
- **Manual config:** set `bars_enabled = false` in `~/.config/niri-xmb/config.toml` and run `niri-xmb restart`.

## Transport, icons & troubleshooting

- **State stream:** when Noctalia provides `runStream()`, each widget opens one `niri-xmb subscribe` child and updates on events rather than polling, with a 30-second mirror safety refresh and automatic fallback to polling (`poll_interval_ms`, default `250`) if streaming is unavailable. The daemon caps concurrent subscribers at 8.
- **Application icons:** Noctalia resolves desktop entries and icon themes from candidate identities sent by the plugin.
- **Logs:** follow plugin and daemon messages with `tail -F ~/.cache/noctalia/noctalia.log | rg --line-buffered niri-xmb`.

Detailed transport, wheel-accumulation, and Luau test harness notes live in [ports/noctalia-v5/plugins/niri-xmb/README.md](../ports/noctalia-v5/plugins/niri-xmb/README.md).

## Optional: Patched Noctalia fork features

The basic workspace strip (display, icons, click-to-focus, wheel cycling, and event streaming) works on standard Noctalia v5 (`min_noctalia = "5.0.0"`, `plugin_api = 23`). Two extra integrations require the patched Noctalia v5 fork's host extensions:

1. **Bar-side declarative drag-and-drop with cursor restoration:** dragging window icons directly on the Noctalia bar strip and restoring the cursor after `niri-xmb drop` requires the fork's bar-side drag/drop callbacks and drop-coordinate host API.
2. **Native Noctalia taskbar middle-click Panel toggle:** on native Noctalia taskbar widget instances in the patched fork, set:

   ```toml
   middle_click_command = "$HOME/.local/bin/niri-xmb toggle"
   ```

   Leave `middle_click_command` empty to keep native middle-click window close.

The archived Quickshell Noctalia v4 plugin remains in [archive/noctalia-v4/](../archive/noctalia-v4/) as a reference only.
