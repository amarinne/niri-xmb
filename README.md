# niri-xmb

Workspace Panel and per-output workspace bar daemon for [Niri](https://github.com/YaLTeR/niri).
"XMB" refers to its cross-media-bar inspired 2D grid: workspaces run vertically and each workspace's windows run horizontally.

![niri-xmb workspace Panel](assets/niri-xmb.png)

Core features:

- 2D workspace-by-window Panel (`niri-xmb toggle`) with automatic, cursor, centered, or anchored placement
- drag and drop between workspaces, columns, and new-workspace gaps
- native per-output workspace bars (`bars_enabled = true` by default)
- passive workspace peek with optional pointer handover
- themes, window urgency indicators, and a persistent daemon for instant opening
- [Config Studio](CONFIG_STUDIO.md) (`niri-xmb gui`) for visual setup and live Panel preview
- optional add-ons: [Noctalia v5 taskbar plugin](docs/noctalia.md), [gamepad and Navi desktop control](docs/gamepad.md), and [FlyDigi Vader 4 hardware configurator](docs/flydigi.md)

## 1. Install

```sh
curl -fsSL https://raw.githubusercontent.com/amarinne/niri-xmb/main/setup.sh | sh
```

The installer:

- downloads and verifies the latest release (`niri-xmb`, Config Studio, desktop entry, and themes)
- installs binaries in `~/.local/bin` and example config and themes in `~/.config/niri-xmb`
- enables one autostart method automatically (`niri-xmb.service` when `niri.service` is active, otherwise Niri `spawn-at-startup`)
- starts the daemon immediately and prints the `Mod+Z` keybind snippet
- keeps existing config and theme files untouched

Piped `curl | sh` installs clean Panel-first defaults. Running `setup.sh` directly on a TTY offers one prompt for optional add-ons.

Optional flags (`sh -s -- <flags>`):

- `--noctalia` — install the Noctalia v5 workspace-strip plugin to `~/.local/share/niri-xmb/noctalia-v5/plugins/niri-xmb`
- `--gamepad` — install the evdev joystick udev rule and enable gamepad setup
- `--flydigi` — install the FlyDigi Vader 4 USB udev rule
- `--no-studio` — skip Config Studio
- `--autostart=auto|systemd|niri|none` — override automatic autostart selection
- `--init-config` — create a minimal Panel-first `~/.config/niri-xmb/config.toml` (never overwrites an existing file)

**RPM:** [niri-xmb.spec.rpkg](niri-xmb.spec.rpkg) packages `niri-xmb`, Config Studio, `niri-xmb.service`, both udev rules, themes, and the Noctalia v5 plugin under `/usr/share/niri-xmb/noctalia-v5/plugins`.

## 2. Start & bind a key

`setup.sh` starts the daemon during installation. For RPM or source installs, pick **one** autostart method only (do not run both `niri-xmb.service` and `spawn-at-startup`):

- **systemd-managed Niri (`niri.service` active):**

  ```sh
  systemctl --user daemon-reload
  systemctl --user enable --now niri-xmb.service
  ```

- **Niri KDL startup:** add `spawn-at-startup "niri-xmb" "daemon"` to `~/.config/niri/config.kdl`, then run `niri-xmb restart` inside Niri to start it now.

Bind a key in `~/.config/niri/config.kdl` to open and close the Panel:

```kdl
binds {
    Mod+Z { spawn "niri-xmb" "toggle"; }
}
```

Verify the running daemon and Panel:

```sh
niri-xmb status
niri-xmb toggle
```

## 3. Customize

No config file is required. Built-in defaults enable per-output bars (`bars_enabled = true`), detect connected outputs automatically, and keep optional gamepad input off (`gamepad.enabled = false`).

- **Visual editor:** run `niri-xmb gui` or launch **niri-xmb Settings** (**Workspace Panel Settings**) from your app launcher. Opening Studio without a `config.toml` loads built-in defaults directly; the first **Save & Restart** (or **Hot Save**) writes `~/.config/niri-xmb/config.toml`.
- **Manual config:** run `niri-xmb init` to write a minimal Panel-first `config.toml` without overwriting an existing file, or inspect [config/niri-xmb.toml.example](config/niri-xmb.toml.example).
- **Table naming:** `[panel]` is accepted as an alias for `[popup]` in `config.toml`. Unknown top-level TOML keys fail `niri-xmb config-check`.
- **Panel border drag:** press and hold the Panel border, then drag past `behavior.drag_threshold` to move the Panel for the current session (`behavior.border_drag` and `peek.border_drag`, both `true` by default).

## 4. Optional add-ons

| Add-on | Description | Guide |
| --- | --- | --- |
| **Noctalia v5 taskbar plugin** | Per-output workspace strip inside Noctalia v5 bars | [docs/noctalia.md](docs/noctalia.md) |
| **Config Studio** | Native GUI for Panel, Bars, Keyboard, Controller, and FlyDigi settings | [CONFIG_STUDIO.md](CONFIG_STUDIO.md) |
| **Gamepad & Navi control** | Evdev controller input, Panel verbs, modsets, analog speed pedals, and udev/uinput setup | [docs/gamepad.md](docs/gamepad.md) |
| **FlyDigi Vader 4 configurator** | Read, edit, back up, and restore on-device Vader 4 profiles over USB | [docs/flydigi.md](docs/flydigi.md) |

## 5. Update, uninstall & source builds

### Update

```sh
niri-xmb update
```

Downloads the latest verified release, replaces the binary, and restarts the daemon. Use `--yes` to skip confirmation, `--no-restart` to restart later, `--version TAG` for a specific tag, or `--force` to downgrade. Re-running `setup.sh` also updates an existing install.

### Uninstall

```sh
curl -fsSL https://raw.githubusercontent.com/amarinne/niri-xmb/main/setup.sh | sh -s -- uninstall
```

Keeps `~/.config/niri-xmb`. Pass `--purge` to delete config and themes as well.

### Build from source

Requires a Rust toolchain with edition 2024 support and the `xkbcommon` development package.

```sh
cargo build --release --bin niri-xmb --bin niri-xmb-config-studio
install -Dm755 target/release/niri-xmb ~/.local/bin/niri-xmb
scripts/install-config-studio.sh
```

Enable `niri-xmb.service` or add `spawn-at-startup "niri-xmb" "daemon"` to `~/.config/niri/config.kdl` (one autostart only). Run the local test and lint gate before changes:

```sh
scripts/check.sh
```

Rules and targeted commands are listed in [MECHANICAL_RULES.md](MECHANICAL_RULES.md).

## Commands & diagnostics

Default config path: `~/.config/niri-xmb/config.toml` (override with `--config PATH`).

```sh
niri-xmb daemon                              # run the background daemon
niri-xmb init                                # write a minimal Panel-first config.toml
niri-xmb gui                                 # open Config Studio
niri-xmb toggle | show | hide                # control the manual Panel
niri-xmb status                              # inspect daemon, bars, drop, and gamepad state
niri-xmb snapshot [--output NAME]            # inspect detected outputs, workspaces, and windows
niri-xmb config-check                        # validate config.toml without restarting
niri-xmb config-json                         # print effective config after defaults and theme merge
niri-xmb print-default-config                # print the full commented example config
niri-xmb restart                             # validate config and restart the daemon
niri-xmb update                              # update to the latest release
niri-xmb subscribe                           # stream daemon state as NDJSON frames
niri-xmb quit                                # stop the daemon
niri-xmb gamepad default-controls on|off|status
niri-xmb controller <subcommand>             # FlyDigi Vader 4 hardware profile CLI
```

### Daemon lifecycle (`systemd` vs Niri)

`niri-xmb.service` binds to `niri.service` (`BindsTo=niri.service`, `Restart=always`). It starts and stops with Niri and recovers from unexpected exits.

- When `niri-xmb.service` is active or failed, `niri-xmb restart` and `niri-xmb update` validate the unit's config and restart the unit directly without requiring `NIRI_SOCKET`. `niri-xmb quit` is brought back by `Restart=always`; use `systemctl --user stop niri-xmb.service` to keep it stopped.
- Without an active systemd unit, `niri-xmb restart` validates the config, stops the running daemon, and spawns the replacement through `NIRI_SOCKET`.

### State stream (`subscribe`)

`niri-xmb subscribe` streams newline-delimited JSON until interrupted, reconnecting with bounded backoff across daemon restarts. Snapshot and gamepad frames coalesce to the newest state. Studio verb frames use `{"type":"verb","verb":"confirm","seq":N,"window":42}` with a per-subscriber 32-frame FIFO (oldest dropped on overflow; new subscribers do not receive prior input).

### Diagnostics

Check connected outputs and window layout:

```sh
niri-xmb snapshot
niri-xmb config-check
```

Inspect the last drag-and-drop transaction without raising log verbosity:

```sh
niri-xmb status | jq .drop_transaction
```

Raise daemon verbosity (`-v` debug, `-vv` trace including drop plans; `RUST_LOG` overrides flags and verbosity persists across `restart`):

```sh
niri-xmb -v restart
niri-xmb -vv restart
```

When using the Noctalia v5 plugin, filter Noctalia logs for `niri-xmb`:

```sh
tail -F ~/.cache/noctalia/noctalia.log | rg --line-buffered niri-xmb
```
