# Noctalia v5 port

The Noctalia v5 port lives in [plugins/niri-xmb](plugins/niri-xmb/README.md). Each widget instance targets one Niri output (or the bar's host output when `target_output = ""`), resolves application icons through Noctalia, focuses on click, cycles workspaces on scroll, and routes window operations through the standalone `niri-xmb` daemon.

For full install steps (`setup.sh --noctalia`, RPM, or source checkout) and a minimal single-instance configuration snippet, read [docs/noctalia.md](../../docs/noctalia.md).

## Setup summary

1. Point a Noctalia `[[plugins.source]]` (`kind = "path"`) at your installed `noctalia-v5/plugins` directory (`~/.local/share/niri-xmb/noctalia-v5/plugins`, `/usr/share/niri-xmb/noctalia-v5/plugins`, or `ports/noctalia-v5/plugins`).
2. Add an `amarinne/niri-xmb:workspace-strip` widget with `capsule = false`, `active_indicator_mode = "dot"`, and `target_output = ""` (or explicit connector names from `niri-xmb snapshot`).
3. Validate `~/.config/noctalia/config.toml` before restarting Noctalia:

   ```sh
   noctalia config validate ~/.config/noctalia/config.toml
   ```

4. Once the strip works, set `bars_enabled = false` in `~/.config/niri-xmb/config.toml` (or toggle **Bars** off in `niri-xmb gui`) so native `niri-xmb` bars do not duplicate the Noctalia strip. Keep the `niri-xmb` daemon running for state updates, clicks, wheel cycling, drops, and the workspace Panel.

## Optional: Patched Noctalia fork features

The basic workspace strip works on standard Noctalia v5. Two extra integrations require the patched Noctalia v5 fork:

- **Bar-side declarative drag and drop:** the fork adds bar-side drag/drop, click-without-drag callbacks, and optional drop coordinates passed to `niri-xmb drop`. Window/workspace state and all Niri actions remain in `niri-xmb`.
- **Native Noctalia taskbar middle-click toggle:** on native Noctalia taskbar instances in the fork, set `middle_click_command = "$HOME/.local/bin/niri-xmb toggle"` to toggle the Panel on middle-click instead of closing the window. Leave it empty to keep native close.

The archived Noctalia v4 Quickshell plugin is in [archive/noctalia-v4/](../../archive/noctalia-v4/) as a reference only.
