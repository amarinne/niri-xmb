# niri-xmb

Workspace navigator and bar integration for [Niri](https://github.com/YaLTeR/niri).

![niri-xmb workspace navigator](assets/niri-xmb.png)

Features:

- workspace and window navigation
- drag and drop between workspaces and columns
- per-output workspace bars
- cursor-positioned workspace navigator
- passive workspace peek
- themes and window urgency
- optional evdev gamepad buttons for the manual popup
- Noctalia taskbar integration
- persistent daemon for fast panel startup

Popup border drag is enabled by default (`behavior.border_drag = true` for
manual popups, `peek.border_drag = true` for armed peek overlays). Press and
hold the configured border region, then drag past `behavior.drag_threshold`
to move the panel for the current session. Set `behavior.border_drag = false`
or `peek.border_drag = false` in `config.toml` to disable either mode
([example config](config/niri-xmb.toml.example)).

Gamepad input is enabled by default. The `[gamepad]` table selects a built-in
`xbox`, `ds4`, or `flydigi` mapping preset (or `auto` detection). Flydigi
VADER4 devices in Xbox/xpad mode resolve to `xbox`; Sony controllers resolve
to `ds4`. The preset controls device normalization, independently of popup inputs.

Controllers start in **game** mode. Outside the popup and the focused config
studio, games receive normal input without a grab. The mode toggle (`BTN_MODE` + `BTN_START` by default)
switches to **navi** mode, which grabs the controller for desktop navigation.
The manual popup accepts pad input and grabs the controller in either mode.
Closing it restores the current mode's grab policy without changing the mode.
Sticks continue moving the pointer while the popup is open.

The config studio is an ordinary desktop window in **navi** mode. Base bindings
and modsets apply: a button bound to a click clicks, D-pad bindings send their
keys, and the stick moves the pointer. The studio does not force a mode.
In **game** mode, focusing the studio grabs the controller and sends the eight
popup verbs to that window through `subscribe`. Other buttons and analog inputs
have no studio action. The popup takes priority when it owns keyboard focus.
Leaving the studio releases its game-mode grab. The mode stays unchanged.
If the daemon is unreachable, the studio reads the pad directly using the
saved `[gamepad.popup]` buttons and `gamepad.popup_confirm_button`. Unsaved
edits do not change these controls. Buttons without a verb are inert.
The studio has no separate binding table. Configs containing the removed
`[gamepad.navi.studio]` table fail to load; remove it or initialize the config.

`[gamepad.popup]` defines eight verbs: `up`, `down`, `left`, `right`, `confirm`,
`next`, `previous`, and `close`. Each row configures both inputs, for example
`previous = { keys = ["ISO_Left_Tab"], buttons = ["BTN_TL"] }`. Keyboard keys use
one to eight XKB names. ASCII letters ignore case, so `w` also handles
Shift+w and Caps Lock+w. `ISO_Left_Tab` is Shift+Tab. Button lists accept evdev
names or 16-bit codes. Set `gamepad.popup_confirm_button` to `"cross"` (default) or
`"circle"` on any controller layout. Cross (Xbox A / South) confirms by default;
Circle (Xbox B / East) closes. The circle setting reverses those two buttons.
Confirm and Close can use `auto` to follow this setting. Explicit per-verb
button lists override the setting and remain unchanged.

The [example config](config/niri-xmb.toml.example) contains the complete default table. Edit both input lists in the studio's
**Popup → Inputs** tab, separated by commas, for example `Up, w`. Unknown keys
and duplicate keys show errors beside the field and block Save.

In navi mode, analog triggers also shape pointer and scroll speed around the
configured baseline: LT is a precision/deceleration control and RT is a boost.
`trigger_deadzone`, `trigger_curve`, optional bounded `trigger_points`,
`speed_socd`, and the separate `[gamepad.navi.pointer.accel]` /
`scroll_accel` floors, caps, and smoothing values control the response.
Trigger points are piecewise-linear `{ pull, output }` pairs; empty points fall
back to the power curve. `speed_socd` resolves simultaneous LT/RT speed inputs:
`last`, `first`, `cancel` (neither), `multiply`, `prio_decel`, or `prio_accel`.
Trigger bindings and modsets are unaffected.

`gamepad.navi.modset` is a list of binding maps. Each `activator` contains
one to four distinct buttons or trigger axes (`ABS_Z`, `ABS_RZ`). Configure up
to eight entries. All activator inputs must be held, in any order. The largest
matching entry wins; list order breaks ties. An optional `name` wins over the
derived button labels; new entries are named after the button they take (`LB`,
`LB+RB`). Unbound inputs use Base directly. The studio adds, deletes, renames,
and edits entries with inline validation.

`gamepad.navi.xhb` keeps the shared activation settings. `hold`
selects while pressed. `toggle` and `mixed` can latch single-button entries;
composed and trigger entries are hold-only. `tap_ms` defaults to 280 and accepts
150–500 ms. `return_after_action` clears only a latch. Old fixed set keys and
`gamepad.navi.layers` are removed; convert them explicitly before loading.
See [the example config](config/niri-xmb.toml.example) for the full defaults.

`gamepad.open_combo` holds at least two unique buttons together on one
controller to open the manual popup from hidden or peek in navi mode; it is
disabled by default, does nothing when the manual popup is already open, and
suppresses repeats until a combo button is released.

Flydigi paddle events exposed as `BTN_TRIGGER_HAPPY1` through
`BTN_TRIGGER_HAPPY4` can be assigned explicitly in popup or desktop bindings.
Presets do not add popup bindings. Gyro and
vendor-HID mode still require a separate virtual-gamepad path. Each unique
controller identity is recorded in `$XDG_STATE_HOME/niri-xmb/controllers.json`
(or `~/.local/state/niri-xmb/controllers.json`) with first/last seen times and
connection count.

A native config editor is available as `niri-xmb gui`: it edits the controller
and XMB TOML, previews panel/bar geometry and bindings, validates through the
real loader, and saves atomically. Restart is explicit. Install the desktop
entry with `scripts/install-config-studio.sh`; see
[CONFIG_STUDIO.md](CONFIG_STUDIO.md).

The daemon watches `/dev/input/event*` and attaches/detaches controllers live;
no restart is needed after plugging one in. Reading the event device still
requires permission. To avoid the broad `input` group, install the project's
per-gamepad uaccess rule:

```sh
sudo ./scripts/install-udev-rule.sh
```

The rule only grants the active seat user an ACL for joystick devices;
niri-xmb itself still performs all enumeration, reading, decoding, hotplug,
and action handling. The same installer also adds a USB uaccess rule for the
FlyDigi controller's vendor interface.

## FlyDigi Vader 4 configuration

`niri-xmb controller` reads and writes the four profiles stored on the pad, so
Space Station and Windows are not needed. Connect the controller in XInput mode
with a USB cable or its receiver. Configuration access temporarily detaches
`xpad`, which removes the game's input device. Pause gameplay before reading or
writing settings. The driver reattaches after the transfer, but a running game
may need to rediscover the controller. The studio and `controller status`
report when input does not return.

Status shows the selected USB device and prefers a responding wired connection
over a receiver. Battery status uses the controller's discrete level out of five,
with a separate charging state. It is not a percentage.

```sh
niri-xmb controller status
niri-xmb controller list
niri-xmb controller get 0
niri-xmb controller set-key 0 M1 A --turbo 0
niri-xmb controller set-name 0 "Shooter"
niri-xmb controller set-stick 0 left --curve-type 3 --points 0,32,58,71,83,96,109,128,150
niri-xmb controller led-get
niri-xmb controller led-set --color 0074ff --brightness 50
niri-xmb controller set-macros 0 macros.json
niri-xmb controller backup ~/controller-backup
niri-xmb controller restore ~/controller-backup
```

`export` writes JSON profiles and `import` accepts JSON or a raw 840-byte blob.
Every write reads the stored data first and checks the result afterwards. A
stale studio baseline aborts the write. A readback mismatch triggers an attempt
to restore the previous bytes; errors report whether that attempt failed.
Backups are kept under
`$XDG_STATE_HOME/niri-xmb/controller-backups`.

Profile reads temporarily select the requested slot. Operations restore the
previous active slot before releasing USB access. Persistent saves advance a
16-bit configuration revision. Raw restoration retains the backup's settings
and padding, with a new revision for the save.

The studio's **FlyDigi** page offers the same features: slot selection, the
full 32-key mapping table with turbo, stick and trigger curves, motion, body and
trigger vibration, macros, the basic LED block, and the advanced per-unit RGB
lighting blob. **Export Slot** in the slot toolbar writes the editor's profile
to the JSON path in **Profile File**; **Import Slot** loads that JSON (or an
840-byte raw blob) back as an unsaved edit. Neither action touches the
controller: only **Save Slot** writes.

## Installation

```sh
curl -fsSL https://raw.githubusercontent.com/amarinne/niri-xmb/main/setup.sh | sh
```

The script will:
- downloads and verifies the latest release
- installs `niri-xmb` in `~/.local/bin`
- installs the config example and themes in `~/.config/niri-xmb`
- installs `niri-xmb.service` in the user systemd directory (not enabled)
- adds `niri-xmb` to the Niri startup config
- keeps existing config and theme files

Reload Niri, then run `niri-xmb toggle` to open the navigator.

No config file is required. The default config detects connected outputs.

## Autostart with systemd

`niri-xmb.service` ties the daemon to `niri.service` with
`BindsTo=niri.service` and `Restart=always`. It starts with Niri, stops when
Niri stops, and restarts after any other exit. Enable it once:

```sh
systemctl --user daemon-reload
systemctl --user enable --now niri-xmb.service
```

The unit replaces the `spawn-at-startup` line. Remove any
`spawn-at-startup "niri-xmb" "daemon"` line from the Niri config and point
Niri keybinds at the same installed binary, for example
`spawn "niri-xmb" "toggle"`. Do not run both. The unit starts
`niri-xmb daemon` without `--config`, so it uses the default config path.

The daemon exits after 10 seconds when Niri's socket path disappears and
reconnection keeps failing. `BindsTo=niri.service` stops the unit with Niri, so
a dead Niri cannot leave a stale daemon behind. `Restart=always` brings the
daemon back after any other exit, including `niri-xmb quit`; use
`systemctl --user stop niri-xmb.service` to keep it stopped. When the
unit is active, `niri-xmb restart` restarts the unit instead of spawning
through Niri, and `niri-xmb update` follows the same path.

For custom settings, copy the example:

```sh
cp ~/.config/niri-xmb/config.toml.example ~/.config/niri-xmb/config.toml
```

Edit the output names in the copied file. To copy the example during setup:

```sh
curl -fsSL https://raw.githubusercontent.com/amarinne/niri-xmb/main/setup.sh | \
  sh -s -- --init-config
```

## Updating

```sh
niri-xmb update
```

This downloads the latest verified release, replaces the binary, and restarts
the daemon. If a new version exists, the command shows both versions and asks
for confirmation. If the versions match, it exits without downloading anything.

Use `niri-xmb update --yes` to skip the confirmation. Use
`niri-xmb update --no-restart` to restart the daemon later.

The installation command also updates an existing install.

## Uninstalling

```sh
curl -fsSL https://raw.githubusercontent.com/amarinne/niri-xmb/main/setup.sh | \
  sh -s -- uninstall
```

This keeps `~/.config/niri-xmb`. Add `--purge` to remove the config and themes.

## Building from source

Requires a Rust toolchain with edition 2024 support and the xkbcommon development
package for your distribution.

Build and install:

```sh
cargo build --release -p niri-xmb
install -Dm755 target/release/niri-xmb ~/.local/bin/niri-xmb
```

Install the user unit and enable it (see
[Autostart with systemd](#autostart-with-systemd)), or add this line to the
Niri config instead:

```kdl
spawn-at-startup "niri-xmb" "daemon"
```

Optional config:

```sh
mkdir -p ~/.config/niri-xmb
cp config/niri-xmb.toml.example ~/.config/niri-xmb/config.toml
```

## Mechanical rules

```sh
scripts/check.sh
```

See [MECHANICAL_RULES.md](MECHANICAL_RULES.md) for the rule list and targeted
commands.

## Commands

```sh
niri-xmb daemon
niri-xmb toggle
niri-xmb restart
niri-xmb update
niri-xmb status
niri-xmb subscribe
niri-xmb print-default-config
```

`subscribe` streams daemon state as newline-delimited JSON frames until
interrupted, reconnecting with bounded backoff while the daemon restarts.
Snapshot and gamepad state frames coalesce to the newest state. Studio input
frames use `{"type":"verb","verb":"confirm","seq":N,"window":42}`.
`seq` increases for each verb within one daemon instance. Each subscriber has
an independent FIFO of 32 verb frames. Repeated verbs stay separate and ordered;
overflow drops the oldest unsent verb. New subscribers do not receive old input.

The default configuration path is `~/.config/niri-xmb/config.toml`.

`restart` and `update` need `NIRI_SOCKET` to spawn a replacement daemon through
Niri. With an active `niri-xmb.service` they restart the unit instead and need
no Niri socket of their own.

## Diagnostics

Restart with raised verbosity to debug drops. `-v` enables debug logs, `-vv`
enables trace logs including full drop plans; a set `RUST_LOG` always wins:

```sh
niri-xmb -v restart
niri-xmb -vv restart
```

Verbosity is carried through `restart`, so the replacement daemon keeps the
selected level. Follow the daemon's drop lifecycle through the Noctalia log:

```sh
tail -F ~/.cache/noctalia/noctalia.log | rg --line-buffered niri-xmb
```

Inspect the last drop transaction — request id, completed and failed steps,
generations, and outcome — without raising verbosity:

```sh
niri-xmb status | jq .drop_transaction
```
