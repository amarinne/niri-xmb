# Gamepad & Navi desktop control

Gamepad support is optional and disabled by default (`gamepad.enabled = false`).
Enable it to navigate the Panel with a controller or switch into **Navi** mode for full desktop pointer, scroll, keyboard, and Niri control.

## Enable gamepad support

Choose one option:

1. **Installer flag:**

   ```sh
   curl -fsSL https://raw.githubusercontent.com/amarinne/niri-xmb/main/setup.sh | sh -s -- --gamepad
   ```

2. **Config Studio:** run `niri-xmb gui`, open **Controller** in the rail, and click **Enable**.
3. **Manual config:** add the block below to `~/.config/niri-xmb/config.toml` and run `niri-xmb restart`:

   ```toml
   [gamepad]
   enabled = true
   ```

Full defaults live under `# --- Optional: Gamepad & Navi ---` in [config/niri-xmb.toml.example](../config/niri-xmb.toml.example).

## Permissions

Gamepad reading and synthetic keyboard output use two different Linux device interfaces.

### 1. Controller reading (`/dev/input/event*`)

The daemon watches `/dev/input/event*` and attaches or detaches controllers live without a restart. Reading event nodes requires permission. Install the per-gamepad `uaccess` rule to grant the active seat user an ACL for joystick devices without joining the broad `input` group:

```sh
sudo ./scripts/install-udev-rule.sh --gamepad
```

Run `sudo ./scripts/install-udev-rule.sh` with no flags to install both the gamepad and FlyDigi USB rules. RPM installs from [niri-xmb.spec.rpkg](../niri-xmb.spec.rpkg) install both rules automatically. `niri-xmb` handles device discovery, decoding, hotplug, and action dispatch itself.

### 2. Synthetic keyboard bindings (`/dev/uinput`)

Navi `key.*` bindings emit synthetic keyboard events through `/dev/uinput`. Join up to 4 keys with `+` to hold them together, for example `key.leftctrl+w`. Your user needs write access to `/dev/uinput` and the `uinput` kernel module must be loaded.

Most distributions grant this either through a `uinput` group or a `uaccess` udev rule for `KERNEL=="uinput"`:

```sh
# Example udev rule (/etc/udev/rules.d/60-uinput-uaccess.rules):
# KERNEL=="uinput", MODE="0660", TAG+="uaccess"
```

Reload udev rules (`sudo udevadm control --reload-rules && sudo udevadm trigger --name-match=uinput`) or log out and back in if you added your user to a group.

Without `/dev/uinput` access, `key.*` Navi actions are disabled gracefully. Controller discovery, Panel verbs, Niri actions, and Wayland virtual pointer and scroll continue working.

## Presets & device discovery

`[gamepad]` accepts `preset = "auto"` (default), `"xbox"`, `"ds4"`, `"flydigi"`, or `"none"`.

- `preset` normalizes device inputs independently of Panel bindings.
- FlyDigi VADER4 devices in Xbox/`xpad` mode resolve to `xbox`; Sony DualShock and DualSense pads resolve to `ds4`.
- Each unique controller identity is recorded in `$XDG_STATE_HOME/niri-xmb/controllers.json` (default `~/.local/state/niri-xmb/controllers.json`) with first-seen time, last-seen time, and connection count.

## Game mode vs Navi mode

Controllers start in **game** mode. Outside the manual Panel and focused Config Studio, games receive normal ungrabbed input.

- **Mode toggle:** press `BTN_MODE` + `BTN_START` (`gamepad.mode.toggle`) to switch between **game** and **navi** mode. Navi mode grabs the controller for desktop navigation.
- **Manual Panel:** opening the Panel accepts pad input and grabs the controller in either mode. Closing it restores the active mode's grab policy without changing the mode. Sticks keep moving the pointer while the Panel is open.
- **Config Studio:** in **navi** mode, Studio behaves like any desktop window (Base bindings and modsets apply). In **game** mode (while `gamepad.studio_navigation = true`), focusing Studio grabs the pad and routes the eight Panel verbs over `subscribe`; other buttons and analog inputs are inert. If the daemon is unreachable, Studio reads the pad directly using saved `[gamepad.popup]` buttons and `gamepad.popup_confirm_button`. Leaving Studio releases the game-mode grab.
- **Removed legacy table:** Studio has no separate binding table. Configs containing the removed `[gamepad.navi.studio]` table fail validation; delete that table from `config.toml`, or back up the file and run `niri-xmb init`.
- **Runtime recovery:** hold `L3 + R3` for 10 seconds (`gamepad.rescue_combo = true`) or run `niri-xmb gamepad default-controls on|off|status` to activate built-in recovery bindings without modifying `config.toml`.

## Panel verbs (`[gamepad.popup]`)

`[gamepad.popup]` defines eight verbs: `up`, `down`, `left`, `right`, `confirm`, `next`, `previous`, and `close`.
Each row configures both keyboard keys and gamepad buttons, for example:

```toml
[gamepad.popup]
previous = { keys = ["ISO_Left_Tab"], buttons = ["BTN_TL"] }
```

- **Keys:** 1–8 XKB keysym names per verb. ASCII letters ignore case (`w` matches `Shift+w` and `Caps Lock+w`). `ISO_Left_Tab` is `Shift+Tab`.
- **Buttons:** evdev names or 16-bit codes.
- **Confirm/Close toggle:** set `gamepad.popup_confirm_button` to `"cross"` (default: Cross / South / Xbox A confirms, Circle / East / Xbox B closes) or `"circle"` (reverses those two). `confirm` and `close` accept `"auto"` to follow this setting; explicit button lists override it.
- Edit both input lists in Config Studio under **Panel → Inputs** (comma-separated, for example `Up, w`). Unknown or duplicate entries mark the field and block Save.

## Analog trigger speed & `speed_socd`

In Navi mode, analog triggers scale pointer and scroll speed around the baseline: LT brakes (`decel_axis = "ABS_Z"`) and RT boosts (`accel_axis = "ABS_RZ"`).

- Response settings: `trigger_deadzone`, `trigger_curve`, optional piecewise-linear `trigger_points` (`{ pull, output }` pairs; empty falls back to the power curve), `full_pull` / `scroll_full_pull`, `speed_socd`, and `[gamepad.navi.pointer.accel]` / `scroll_accel` floors, caps, and smoothing.
- `speed_socd` resolves simultaneous LT/RT inputs: `last`, `first`, `cancel` (neither), `multiply`, `prio_decel`, or `prio_accel`.
- Trigger bindings and modsets are unaffected.

## Modsets (`gamepad.navi.modset` & `gamepad.navi.xhb`)

`gamepad.navi.modset` holds up to eight binding maps layered over Base (`gamepad.navi.bindings`):

- Each entry defines an `activator` list, an optional `name` (overrides the derived label such as `LB` or `LT Pull`), and a `bindings` table.
- A one-input activator (a button, or trigger axis `ABS_Z`/`ABS_RZ`) makes that input a modset key. A modset key only holds its modset: a Base binding on it never runs, and the daemon logs a warning on load.
- A chord activator lists 2 to 4 modset keys, such as `["BTN_TL", "BTN_TR"]`. Each input must be a modset key of its own. Chords are hold-only.
- When several activators are held, the largest fully held one wins (a chord over its keys); config list order breaks ties. Unbound inputs fall back directly to Base.
- `gamepad.navi.xhb` holds shared activation settings:
  - `enabled` (default `true`)
  - `activation`: `"hold"` (active while pressed), `"toggle"`, or `"mixed"` (latches single-button taps; trigger activators and chords are always hold-only)
  - `tap_ms`: default `280`, range `150`–`500` ms
  - `return_after_action`: clears latched modsets only (held activators stay active)
- Removed legacy keys (old fixed set keys and `gamepad.navi.layers`) fail validation; edit `config.toml` to remove or convert them, or back up the file and run `niri-xmb init`.

## Open combo (`gamepad.open_combo`)

`gamepad.open_combo` holds at least two unique buttons pressed together on one controller to open the manual Panel from hidden or peek in Navi mode. It is empty (disabled) by default, does nothing while the manual Panel is already open, and suppresses repeats until a combo button is released.

## FlyDigi paddles

FlyDigi paddles exposed as `BTN_TRIGGER_HAPPY1` through `BTN_TRIGGER_HAPPY4` can be assigned explicitly in Panel or Navi bindings. Presets do not add Panel bindings. Gyro and vendor-HID mode require a separate virtual-gamepad path.

On-device FlyDigi Vader 4 hardware profile and LED editing is covered in [FlyDigi Vader 4 hardware configurator](flydigi.md).
