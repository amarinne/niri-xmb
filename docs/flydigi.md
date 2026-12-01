# FlyDigi Vader 4 hardware configurator

`niri-xmb` reads, edits, backs up, and restores the four on-device hardware profiles and lighting stored on a FlyDigi Vader 4 controller over USB, without Space Station or Windows.

Connect the controller in XInput mode using a USB cable or its wireless receiver.

## USB permissions

Install the FlyDigi USB `uaccess` rule so your active seat user can access the controller's vendor interface without running as root:

```sh
sudo ./scripts/install-udev-rule.sh --flydigi
```

Or install it during setup:

```sh
curl -fsSL https://raw.githubusercontent.com/amarinne/niri-xmb/main/setup.sh | sh -s -- --flydigi
```

RPM packages built from [niri-xmb.spec.rpkg](../niri-xmb.spec.rpkg) install `61-niri-xmb-flydigi-usb.rules` automatically.

## Important: `xpad` driver detach during USB transfers

Reading or writing hardware profiles temporarily detaches the Linux `xpad` driver, which removes the controller's game input device while the transfer runs.

- Pause gameplay before reading or writing profiles.
- `niri-xmb` reattaches `xpad` after the transfer finishes, though a running game may need to rediscover the controller.
- Both Config Studio and `niri-xmb controller status` report if input fails to return.

## Connection priority & battery reporting

- `niri-xmb controller status` prints the selected USB device and prefers a responding wired USB connection over a wireless receiver.
- Battery status reports the controller's discrete 0–5 level and a separate charging state. It is not a percentage.

## Config Studio (`niri-xmb gui` → FlyDigi)

Clicking **FlyDigi** in the Config Studio rail never reads USB automatically. Use the explicit **Read Controller** / **Connect** action when ready to detach `xpad` and load the four slots.

Supported editors:

- slot selection (0–3) and profile name
- 32-key mapping table with turbo settings
- stick and trigger response curves
- motion sensing, body vibration, and trigger vibration
- macros and macro steps
- basic LED block (mode, period, brightness, primary and secondary colors)
- advanced 160-unit per-LED RGB lighting blob

Slot toolbar actions:

- **Export Slot:** writes the editor's profile to the JSON path in **Profile File** (does not touch hardware).
- **Import Slot:** loads a JSON profile or raw 840-byte `.bin` blob into the editor as an unsaved edit (does not touch hardware).
- **Save Slot:** prompts for confirmation and writes the active slot to the controller. **Hot Save** never writes to controller hardware.

## CLI (`niri-xmb controller`)

```sh
niri-xmb controller status
niri-xmb controller list
niri-xmb controller get 0
niri-xmb controller set-key 0 M1 A --turbo 0
niri-xmb controller set-name 0 "Shooter"
niri-xmb controller set-stick 0 left --curve-type 3 --points 0,32,58,71,83,96,109,128,150
niri-xmb controller set-trigger 0 left --curve-type 1
niri-xmb controller set-motion 0 --mode 1 --sensitivity 50
niri-xmb controller set-vibration 0 --main-switch true
niri-xmb controller set-led 0 --mode 1 --light 50 --rgb0 0074ff
niri-xmb controller led-get
niri-xmb controller led-set --color 0074ff --brightness 50
niri-xmb controller set-macros 0 macros.json
niri-xmb controller export --slot 0 --output slot0.json
niri-xmb controller import slot0.json --slot 0 --dry-run
niri-xmb controller backup ~/controller-backup
niri-xmb controller restore ~/controller-backup
```

`export` writes one slot (`--slot N`) or all four slots as JSON. `import` accepts a JSON profile, a JSON array of profiles, or a raw 840-byte `.bin` blob (`--dry-run` validates without writing; `--no-backup` skips the pre-write backup). `restore` accepts `--slot N` to restore one slot.

## Safety, backups & revisions

- Every write reads the stored slot first, saves an automatic backup under `$XDG_STATE_HOME/niri-xmb/controller-backups` (default `~/.local/state/niri-xmb/controller-backups`), writes the update, and verifies readback.
- A stale Config Studio baseline aborts the write before touching hardware.
- A readback mismatch triggers an automatic restore of the previous bytes; errors state whether rollback succeeded or failed.
- Profile reads temporarily switch to the requested slot and restore the previous active slot before releasing USB.
- Persistent saves increment the 16-bit configuration revision. Raw restore preserves the backup's settings and padding with a new revision.
