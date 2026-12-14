# Config Studio

Native `egui` settings app for the `niri-xmb` workspace Panel, per-output bars, Niri keybind viewer, and optional gamepad and FlyDigi settings.

## Launch & install

Run from a terminal:

```sh
niri-xmb gui
```

Or open **niri-xmb Settings** (**Workspace Panel Settings**) from your application launcher. Pass `--config PATH` to edit an alternate config file.

- **Zero-config launch:** opening Config Studio with no `config.toml` loads built-in defaults directly (no "Initialize Config" gate). The first **Save & Restart** (or **Hot Save**) creates `~/.config/niri-xmb/config.toml`.
- **Release installer:** `setup.sh` installs Config Studio, its icon, and its desktop entry into `~/.local` by default (pass `--no-studio` to skip).
- **RPM:** [niri-xmb.spec.rpkg](niri-xmb.spec.rpkg) installs `niri-xmb-config-studio`, the icon, and the desktop entry automatically.
- **Source install:** build `niri-xmb-config-studio` and run `scripts/install-config-studio.sh` ([Development & checks](#development--checks)).

## Navigation rail

The left rail (a top strip below 700 px) follows a Panel-first order:

1. **Panel** *(default landing)* — `Placements`, `Behavior`, `Theme`, and `Inputs` tabs beside an always-docked live preview. Maps to `[popup]` (and its TOML alias `[panel]`).
2. **Bars** — top-level section for `bars_enabled` and `[[bars]]`. An empty bar list displays **Automatic** (one bar per connected output).
3. **Keyboard** — read-only Niri keybind viewer with Search and filter, Results, and an ANSI key drawing.
4. *Optional add-ons (below divider):*
   - **Controller** — shows a one-click **Enable** card while `gamepad.enabled = false`. Once enabled, provides `Buttons`, `Analog`, `Diagnostics`, and `Device` tabs.
   - **FlyDigi** — on-device FlyDigi Vader 4 hardware configurator. Requires an explicit **Read Controller** / **Connect** action (with an `xpad`-detach notice) and never reads USB automatically when clicked.

## Sections

### Panel

- **Live preview:** docked beside the editor (stacked above below 960 px). Uses the daemon's own renderer (`crates/niri-xmb`) with the edited config and live status/snapshot, so icons, layout, emphasis, and hit zones match the real Panel. Hovering highlights the same target; clicking a window or workspace dispatches `focus-window` / `focus-workspace`.
- **Placements:** panel outputs, surface mode, anchor/fixed/cursor positioning, panel/canvas sizing, and per-output `[[popup.placements]]` list.
- **Behavior:** grouped into Input, Close when, Drop behavior, Peek, and Animation.
- **Theme:** `Theme file` dropdown listing themes beside the config plus `(none)` and `+ New theme`, colors, and geometry. The selected theme supplies displayed style values; editing a theme-owned style key writes the theme file, and editing a non-theme key writes `config.toml`'s `[style]`. Choosing `(none)` removes the theme reference instead of writing an empty path.
- **Inputs:** eight verb rows (`Up`, `Down`, `Left`, `Right`, `Confirm`, `Next`, `Previous`, `Close`) editing comma-separated keyboard keys and gamepad buttons, plus the **Confirm button** toggle (`Cross` / South default, or `Circle` / East). Keys accept 1–8 XKB names (ASCII letters ignore case; `ISO_Left_Tab` is `Shift+Tab`). Confirm and Close accept `auto`; explicit lists override the toggle. Each row has a **Default** button. Keys the studio cannot read (such as keypad keys) show a hover warning without blocking Save; daemon errors mark the field and block Save.

### Bars

- Controls `bars_enabled` and explicit per-output `[[bars]]` entries.
- When `[[bars]]` is empty, the list shows **Automatic** because the daemon creates one bar per connected output automatically.
- `+ Add bar` seeds an unused live output name (falling back to `eDP-1`, `HDMI-A-1`, …) so new rows are valid immediately.

### Keyboard

- **Search and filter**, **Results**, and **Key drawing** sit in separate groups.
- Search filters hotkeys, actions, or titles (pad confirm opens the on-screen keyboard). Each hotkey opens its full action and source path; bindings remain read-only.
- The ANSI key drawing scales beside Results above 1080 pt and stacks below. Confirming a key filters the list. Bound keys are tinted, held keys light up, and duplicate or overridden binds are flagged.

### Controller (optional)

When `gamepad.enabled = false`, opening **Controller** shows an **Enable** card to turn gamepad support on in one click. Once enabled, a fixed tab strip selects **Buttons**, **Analog**, **Diagnostics**, or **Device** ([Gamepad & Navi guide](docs/gamepad.md)):

- **Buttons:** full-width card. Above 1320 pt, a left control column groups **Base** (`gamepad.navi.bindings`), the **Modsets** chips (`gamepad.navi.modset`, up to 8), the selected layer's fixed-height detail block (**Nothing Held · Modsets Inherit Base** in Base; **Hold**, **Name**, **Delete Modset** with inline confirmation, and **Dimmed Buttons Use Base** in a modset), and the **Modset Settings**, **Press Together**, and **Display · N Changes** toggles directly above the open panel card, keeping related controls in one sightline without shifting the drawing or dock. On narrower windows those controls group together on the left above the drawing. A modset is a bindable modifier key: the dock's **Modsets** group sits beside Mouse and Keyboard and lists **New Modset** and each modset key; binding one to a button (drag, right-click, or pad confirm) makes that button hold it and clears its other bindings. Binding an existing modset to another button moves it, and its chords follow. A modset key reads **Modset** (or its name) on its callout and takes no other action; its dock shows **Edit Modset**, **Delete Modset**, and **Chord With** chips for the other modset keys (a lit chip has its chord; a click opens it, creating it first). Deleting a modset key deletes its chords. Above 820 px the controller drawing sits between mirrored callout columns; Share, PS/Home, and Options sit underneath. A modifier row shows a colored pages glyph matching its tab bar (double-click jumps to its first page; single-click selects). The **Lines** preference chip (off by default) draws callout and modifier lines.
  - **Docked editor:** one reserved-height dock (300–324 pt, matched to the 980 pt controller stage) sits directly below the drawing so selection changes and panel toggles never shift layout. With no control selected it shows every action under **Drag Onto a Button**; clicking a callout or hotspot opens it on that control. Fixed header slots hold face mark and situation, search field, trash (**Nothing** in Base, **Use Base** in a modset), refresh (restores default), **Reset to Defaults** beside refresh, and **Close**. Below sit mouse buttons/arrows, an ANSI keyboard matching the Keyboard page's square key geometry, **Modsets**, and Desktop/Niri + Popup (`open`) actions. The keyboard title row holds **Modifiers** toggles (Ctrl, Shift, Alt, Super): with Ctrl lit, assigning W binds `key.leftctrl+w`. Left-click explores (highlights bound controls); right-click or drag assigns; dragging one callout onto another swaps in one undo step; right-clicking a callout opens a floating clear button.
  - **Utility panels:** open directly below their toggles in the left control column (or below the drawing on narrow windows): **Modset Settings** (`gamepad.navi.xhb`: enable, `hold`/`toggle`/`mixed`, `tap_ms` 150–500 ms, clear latch), **Press Together** (open-Panel combo, game/desktop toggle, shared `trigger_threshold` slider), and **Display · N Changes** (**Reset All**, **Lines**, **Layout** `gamepad.button_glyphs`, and a scrollable diff list with per-item **Revert**).
- **Analog:** left column holds detected controller status, controller map with live highlights, selected-control inspector, and **Analog Response** (brake/boost speed meter, pointer/scroll transfer graphs, shared acceleration graphs plotting 0–100% pull with ×1.0 neutral line, shaded deadzone, and live markers, plus point inspector). Right column holds **Pointer** and **Scroll Wheel** cards (disabling collapses to the header; assigned stick and pedal inputs display as read-only text and are edited on **Buttons**) and shared **Acceleration** (`Sync`, interior trigger points with `+ Point` / `Delete point`, `speed_socd`, and compact Acceleration Lab simulation pedals).
- **Diagnostics:** **Live state** (enter group, use up/down on Scroll live state) and **Discovery** (`Enabled`, `Preset`, detected device paths from `gamepad.live` in `niri-xmb status` and pushed frames).
- **Device:** **Input** (`Enabled`, `Preset`, `Studio Navigation` — turn off to test live detection without moving Studio focus), **Devices** (automatic discovery or selectable `/dev/input/event*` paths with `+ Device path`), and **Rescue and defaults** (`rescue_combo`, startup and disconnect behavior).

### FlyDigi (optional)

- Reads and writes the four on-device Vader 4 profiles over USB ([FlyDigi Vader 4 guide](docs/flydigi.md)).
- **Explicit USB read:** switching to **FlyDigi** never reads USB automatically. Click **Read Controller** / **Connect** when ready; an explicit notice warns that USB transfers temporarily detach `xpad` and interrupt running games. USB I/O runs on a worker thread so the UI never blocks.
- Editors cover slot selection (0–3), profile name, 32-key mapping table with turbo, stick and trigger curves (sample picker + output), motion sensing, body and trigger vibration, macros and steps, basic LED block, and the advanced 160-unit per-LED RGB blob.
- **Export Slot** writes JSON to **Profile File**; **Import Slot** loads JSON or an 840-byte `.bin` blob as an unsaved edit. Neither touches hardware. Only **Save Slot** writes (after confirmation, automatic backup, and readback verification with rollback on mismatch). **Hot Save** never writes to controller hardware.

## Keyboard & pad navigation

Config Studio uses the eight Panel verbs (`up`, `down`, `left`, `right`, `confirm`, `next`, `previous`, `close`) for both keyboard and pad navigation:

- **Keys:** read from saved `[gamepad.popup]` keys (unsaved edits on **Panel → Inputs** apply after saving; missing table falls back to arrows, Return, Tab, Shift+Tab, Escape).
- **Pad verbs:** in **navi** mode, Studio is an ordinary desktop window (Base + modsets apply). In **game** mode (while `gamepad.studio_navigation = true`), the daemon streams verb frames over `subscribe` (`{"type":"verb","verb":"confirm","seq":N,"window":42}`). If the daemon is stopped, Studio reads the pad directly from saved `[gamepad.popup]` buttons and `gamepad.popup_confirm_button`. The manual Panel takes priority when it owns keyboard focus. Studio has no separate binding table; configs with the removed `[gamepad.navi.studio]` table fail validation (remove it from `config.toml`, or back up the file and run `niri-xmb init`).
- **Tree:** rail section → page tab → group (card, toolbar, actions) → field → editor. Arrows move without wrap; left from page edge reaches rail; up/down past page bounds reach toolbar/actions.
- **Confirm & typing:** Confirm enters one level, flips checkboxes, runs buttons, opens combo lists, or opens step/on-screen-keyboard/color editors on pad confirm (keyboard confirm on text/number fields enters native typing where only Escape or close function keys exit).
- **Lists:** Placements, bars, FlyDigi mapping rows, macros, and steps end with `+ Add`; Delete opens a confirmation dialog focused on Cancel.
- **Close, Next, Previous:** Close steps out one level (restoring edited values when canceling an editor) and opens/closes the main menu from the rail. Next/Previous switch section tabs (or layers in Buttons).
- **Breadcrumb, hints & scroll stability:** header shows the focused breadcrumb; a dismissible floating pill (**Hide Key Hints** in the Esc menu) shows active inputs. Pointer clicks, hover, toggles, and opening editors never scroll the page; only verb focus moves reveal off-screen targets.

## Validation & save controls

- **Live validation:** every edit calls the daemon's `Config::validate_all`, keeping limits and wording identical to `niri-xmb config-check`. Errors appear as field borders and hover cards (never inline text that shifts layout; [UX_RULES.md](UX_RULES.md) UX-R-001).
- **Sliders & ranges:** each numeric row pairs a slider spanning a typical range centered on the default with a value box accepting the full daemon-validated range.
- **Command bar & footer:** top bar holds config path and **Load**. The sidebar footer (bottom bar below 700 px) holds save status, **Undo** / **Redo**, **Changes** (popover grouped by target file with `Open preview`, `Open config`, and `Show folder` actions), **Manual** / **Hot Save** switch, **Save & Restart** (Manual mode), **Restart Daemon** / **Start Daemon**, and **Revert**.
- **Atomic writes:** while any field is invalid, Save is disabled and Hot Save waits. Saving rechecks loaded file SHA-256, runs `niri-xmb --config TMP config-check` on patched copies (including patched theme files), writes atomically via same-directory temp files preserving permissions (theme first), and runs `niri-xmb --config PATH restart`. Comments outside edited scalars and unknown tables are preserved.
- **Legacy configs:** old Hold tables, fixed set keys, `gamepad.navi.layers`, and `[gamepad.navi.studio]` are removed. Edit `config.toml` to remove or convert deprecated tables, or back up the file and run `niri-xmb init`.

## Display texts & translations

Every label, heading, button, and status is catalogued in `crates/niri-xmb-config-studio/src/i18n/catalog.rs`. Hover tips are opt-in ([UX_RULES.md](UX_RULES.md) UX-R-043) and carry an explicit reason (`SideEffect`, `SpecialValue`, `Consequence`, `Constraint`, or transitional `Legacy`). `src/copy_lint.rs` and the `ux-copy` mechanical rule enforce copy rules over the catalog and literals. The generated `en.json` template and translation conventions are documented in [crates/niri-xmb-config-studio/locales/README.md](crates/niri-xmb-config-studio/locales/README.md).

`assets/controller-render.png` is the CC0 `Xbox Controller.svg` render from Wikimedia Commons.

## Development & checks

Build and launch directly from a checkout:

```sh
cargo build -p niri-xmb --bin niri-xmb
cargo build -p niri-xmb-config-studio
cargo run -p niri-xmb -- gui --config ~/.config/niri-xmb/config.toml
```

Install the helper binary, icon, and desktop entry from source (`PREFIX=/path` overrides `~/.local`):

```sh
cargo build --release -p niri-xmb-config-studio
scripts/install-config-studio.sh
```

Run Config Studio tests and lints:

```sh
cargo test -p niri-xmb-config-studio
cargo clippy --all-targets -- -D warnings
```

The test suite covers patch generation, comment/unknown-section preservation, array-of-table patches, binding removal, atomic replacement, and `config-check` + atomic save of [config/niri-xmb.toml.example](config/niri-xmb.toml.example).
