//! Display-text catalog and translation template.
//!
//! egui has no built-in internationalisation. The Rust ecosystem offers
//! Mozilla Fluent (via `i18n-embed` / `fluent-templates`, `.ftl` files) and
//! gettext (`.po` files); both add a runtime and a dependency this app does
//! not need yet, because no translation exists. This module is the
//! convention until one does:
//!
//! * Every user-visible string has a stable key here. Field keys are the
//!   config path itself (`gamepad.navi.pointer.deadzone`); everything else
//!   lives under `ui.` (`ui.action.save`, `ui.card.pointer`, …).
//! * [`CATALOG`] is the English source of truth. The field helpers resolve
//!   their displayed label and hover text from it by config path, so the
//!   text on screen and the text in the template cannot drift apart.
//! * [`en_template_json`] renders the catalog as `locales/en.json`, in the
//!   same `{ label, description }` shape as the Noctalia plugin's
//!   `translations/en.json` in this repo. A test keeps the file in sync;
//!   regenerate it with `UPDATE_LOCALES=1 cargo test -p
//!   niri-xmb-config-studio i18n` or `--print-strings`.
//! * To translate later: copy `locales/en.json` to `locales/<lang>.json`,
//!   translate the values, keep the keys. A runtime loader then only has
//!   to look keys up in that file with English fallback — or the same
//!   stable keys can be moved into Fluent `.ftl` files mechanically.
//!
//! `description` is the hover text shown in the UI and the translator's
//! context note. Keep it one sentence: what it does, its unit or range,
//! and what a higher or lower value does, where that is not obvious.

use serde_json::{Map, Value, json};

/// One display string: stable key, English label, hover/context text.
pub struct Entry {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

macro_rules! e {
    ($key:expr, $label:expr, $desc:expr) => {
        Entry {
            key: $key,
            label: $label,
            description: $desc,
        }
    };
}

/// Every catalogued display string. Field entries come first, keyed by
/// config path (dynamic segments written `*`), then `ui.*` entries.
pub static CATALOG: &[Entry] = &[
    // -- Controller: device -------------------------------------------------
    e!(
        "gamepad.enabled",
        "Enabled",
        "Master switch for gamepad input. Off: the daemon ignores controllers entirely."
    ),
    e!(
        "gamepad.preset",
        "Preset",
        "Built-in button layout: none (only your explicit bindings), auto (detect Xbox/DS4/Flydigi per device), xbox, or ds4."
    ),
    e!(
        "gamepad.devices",
        "Devices",
        "evdev device paths to read, comma-separated. Empty: auto-discover /dev/input/by-id/*-event-joystick and *-event-gamepad."
    ),
    e!(
        "gamepad.open_combo",
        "Open combo",
        "Buttons held together (at least two) to open the XMB popup. Empty disables the combo."
    ),
    e!(
        "gamepad.mode.default",
        "Default mode",
        "Mode at startup: game (input passes through to games) or navi (controller drives the desktop)."
    ),
    e!(
        "gamepad.mode.toggle",
        "Mode toggle",
        "Buttons held together (at least two) to switch between game and navi mode. Empty disables the toggle."
    ),
    e!(
        "gamepad.mode.grab_in_navi",
        "Grab in navi",
        "Grab the controller exclusively in navi mode so games do not also receive the input."
    ),
    e!(
        "gamepad.mode.reset_on_disconnect",
        "Reset on disconnect",
        "Return to game mode when the last controller disconnects."
    ),
    // -- Controller: pointer (motion) ---------------------------------------
    e!(
        "gamepad.navi.pointer.enabled",
        "Enabled",
        "Use an analog stick to move the desktop pointer in navi mode."
    ),
    e!(
        "gamepad.navi.pointer.source",
        "Source",
        "What drives pointer motion: the left stick, the right stick, or the D-pad. The daemon ignores the other input."
    ),
    e!(
        "gamepad.navi.pointer.stick",
        "Stick",
        "Which analog stick moves the pointer, left or right. The other stick can scroll."
    ),
    e!(
        "gamepad.navi.pointer.deadzone",
        "Deadzone",
        "Stick tilt below this percentage is ignored, so a resting or drifting stick does not move the pointer. Higher needs a bigger push to start."
    ),
    e!(
        "gamepad.navi.pointer.curve",
        "Curve",
        "Pointer response exponent applied after the deadzone. 1.0 is linear; higher keeps small tilts slower for precision and reaches full speed only near full tilt; lower reacts faster early."
    ),
    e!(
        "gamepad.navi.pointer.speed",
        "Speed",
        "Pointer speed in logical pixels per second at full stick deflection, before trigger speed modulation."
    ),
    e!(
        "gamepad.navi.pointer.max_step",
        "Max step",
        "Largest pointer movement emitted in a single frame, in logical pixels. Caps bursts and lag spikes; 0 disables the cap."
    ),
    e!(
        "gamepad.navi.pointer.invert_x",
        "Invert X",
        "Flip horizontal pointer movement: push the stick left to move the pointer right, and vice versa."
    ),
    e!(
        "gamepad.navi.pointer.invert_y",
        "Invert Y",
        "Flip vertical pointer movement: push the stick up to move the pointer down, and vice versa."
    ),
    // -- Controller: pointer (scroll) ---------------------------------------
    e!(
        "gamepad.navi.pointer.scroll_enabled",
        "Scroll enabled",
        "Enable scrolling via the analog scroll stick or scroll buttons in navi mode."
    ),
    e!(
        "gamepad.navi.pointer.scroll_source",
        "Source",
        "What drives scrolling: the left stick, the right stick, or the D-pad. The daemon ignores the other input."
    ),
    e!(
        "gamepad.navi.pointer.scroll_invert_x",
        "Invert X",
        "Invert horizontal scrolling: push the stick left to scroll right, and vice versa."
    ),
    e!(
        "gamepad.navi.pointer.scroll_invert_y",
        "Invert Y",
        "Invert scroll direction: push the stick up to scroll down, and vice versa."
    ),
    e!(
        "gamepad.navi.pointer.scroll_stick",
        "Scroll stick",
        "Which analog stick scrolls, left or right. Pick the stick not used for pointer motion."
    ),
    e!(
        "gamepad.navi.pointer.scroll_deadzone",
        "Scroll deadzone",
        "Stick tilt below this percentage is ignored for scrolling, so a resting stick does not scroll. Higher needs a bigger push to start."
    ),
    e!(
        "gamepad.navi.pointer.scroll_speed",
        "Full-stick speed",
        "Scroll rate in wheel steps per second at full stick deflection."
    ),
    e!(
        "gamepad.navi.pointer.scroll_curve",
        "Curve",
        "Scroll response exponent applied after the deadzone. 1.0 is linear; higher keeps small tilts slower."
    ),
    // -- Trigger Lab ----------------------------------------------------------
    e!(
        "gamepad.navi.pointer.trigger_deadzone",
        "Pull deadzone",
        "Initial analog-trigger travel ignored before LT/RT speed modulation starts, as a percentage of full pull."
    ),
    e!(
        "gamepad.navi.pointer.trigger_full_pull",
        "Pull cap",
        "Trigger pull at or above this counts as fully pulled (100%), for triggers that cannot reach full travel. Must be above the pull deadzone and every shape point."
    ),
    e!(
        "gamepad.navi.pointer.scroll_trigger_full_pull",
        "Pull cap",
        "Scroll's trigger pull at or above this counts as fully pulled (100%), for triggers that cannot reach full travel. Must be above the pull deadzone and every shape point."
    ),
    e!(
        "gamepad.navi.pointer.trigger_curve",
        "Shape curve",
        "Trigger response exponent when no custom points are set. 1.0 is linear; higher stays slower until a deeper pull."
    ),
    e!(
        "gamepad.navi.pointer.scroll_trigger_deadzone",
        "Pull deadzone",
        "Initial analog-trigger travel ignored before LT/RT scroll-speed modulation starts, as a percentage of full pull. Scroll's own; Sync copies the pointer's."
    ),
    e!(
        "gamepad.navi.pointer.scroll_trigger_curve",
        "Shape curve",
        "Scroll's trigger response exponent when no custom points are set. 1.0 is linear; higher stays slower until a deeper pull."
    ),
    e!(
        "gamepad.navi.pointer.speed_socd",
        "Speed SOCD",
        "How simultaneous LT decel and RT accel resolve (SOCD): last/first pressed wins, both cancel, both multiply, or decel/accel wins. Affects speed only, not bindings or layers."
    ),
    e!(
        "gamepad.navi.pointer.trigger_threshold",
        "Trigger counts as held at",
        "Trigger pull, in percent, at which a trigger input counts as held for every Hold."
    ),
    e!(
        "gamepad.navi.pointer.decel_axis",
        "Decel input",
        "Input that decelerates pointer and scroll speed: an analog trigger (ABS_Z left, ABS_RZ right) or any button, which acts as a binary 0/1 pedal. Smoothing ramps a button press. Must differ from the accel input."
    ),
    e!(
        "gamepad.navi.pointer.accel_axis",
        "Accel input",
        "Input that accelerates pointer and scroll speed: an analog trigger (ABS_Z left, ABS_RZ right) or any button, which acts as a binary 0/1 pedal. Smoothing ramps a button press. Must differ from the decel input."
    ),
    e!(
        "gamepad.navi.pointer.accel.enabled",
        "Enabled",
        "Let the triggers modulate pointer speed: LT decelerates, RT accelerates."
    ),
    e!(
        "gamepad.navi.pointer.accel.decel_floor",
        "Full decel",
        "Pointer speed multiplier at full brake. 0 stops the pointer; 1 keeps baseline speed. Range 0–1, shown in x."
    ),
    e!(
        "gamepad.navi.pointer.accel.boost_cap",
        "Full accel",
        "Pointer speed multiplier at full gas. 1 keeps baseline speed; values above 1 speed the pointer up. Range 1–100, shown in x."
    ),
    e!(
        "gamepad.navi.pointer.accel.smoothing_ms",
        "Smoothing",
        "How fast the pointer speed multiplier eases toward its target, in milliseconds. Higher is smoother and laggier; 0 is instant."
    ),
    e!(
        "gamepad.navi.pointer.scroll_accel.enabled",
        "Enabled",
        "Let the triggers modulate scroll speed: LT decelerates, RT accelerates."
    ),
    e!(
        "gamepad.navi.pointer.scroll_accel.decel_floor",
        "Full decel",
        "Scroll speed multiplier at full brake. 0 stops scrolling; 1 keeps baseline speed. Range 0–1, shown in x."
    ),
    e!(
        "gamepad.navi.pointer.scroll_accel.boost_cap",
        "Full accel",
        "Scroll speed multiplier at full gas. 1 keeps baseline speed; values above 1 speed scrolling up. Range 1–100, shown in x."
    ),
    e!(
        "gamepad.navi.pointer.scroll_accel.smoothing_ms",
        "Smoothing",
        "How fast the scroll speed multiplier eases toward its target, in milliseconds. Higher is smoother and laggier; 0 is instant."
    ),
    // -- Popup: behavior ------------------------------------------------------
    e!(
        "behavior.navigation",
        "Navigation",
        "deferred: move a selection in the popup and apply it only on confirm. live: move Niri focus with every step, alt-tab style."
    ),
    e!(
        "behavior.move_popup",
        "Border drag",
        "Allow moving the manual popup by pressing and holding its border."
    ),
    e!(
        "behavior.popup_grab_region",
        "Grab region",
        "Border inset in logical pixels that starts a popup-move press when Border drag is on."
    ),
    e!(
        "behavior.drag_threshold",
        "Drag threshold",
        "Pointer travel in logical pixels before a press counts as a drag instead of a click."
    ),
    e!(
        "behavior.close_on_outside_click",
        "Outside click",
        "Close the manual popup when a click lands outside it. When off, outside clicks pass through without closing."
    ),
    e!(
        "behavior.replay_outside_click",
        "Replay outside",
        "Replay a captured outside click to what is underneath after the popup closes, so the click still lands."
    ),
    e!(
        "behavior.close_on_window_click",
        "Window click",
        "Close the popup when a window inside it is clicked."
    ),
    e!(
        "behavior.close_on_workspace_click",
        "Workspace click",
        "Close the popup when a workspace inside it is clicked."
    ),
    e!(
        "behavior.close_on_drop",
        "Drop",
        "Close the popup after a drag-and-drop completes."
    ),
    e!(
        "behavior.close_on_external_focus_change",
        "External focus",
        "Close the popup when Niri focus changes for a reason outside the popup itself."
    ),
    e!(
        "behavior.close_on_escape",
        "Escape",
        "Close the popup with Escape (and the gamepad close action)."
    ),
    e!(
        "behavior.empty_drop_floats",
        "Empty drop floats",
        "Dropping a window onto empty popup space makes it floating instead of tiled."
    ),
    e!(
        "behavior.floating_drop_tiles",
        "Floating drop tiles",
        "Dropping a floating window onto the popup tiles it instead of keeping it floating."
    ),
    e!(
        "behavior.focus_after_drop",
        "Focus after drop",
        "Focus the dropped window after a drop completes."
    ),
    e!(
        "behavior.snap_cursor_after_drop",
        "Snap cursor after drop",
        "Move the pointer onto the dropped window after a drop, so it stays under the cursor."
    ),
    // -- Popup: panel ---------------------------------------------------------
    e!(
        "popup.outputs",
        "Outputs",
        "Which monitors the popup covers: focused only, all separately, or all combined into one canvas."
    ),
    e!(
        "popup.surface_mode",
        "Surface",
        "fixed: one surface. follow_active: the surface follows the active output. mirror: mirrored surfaces per output."
    ),
    e!(
        "popup.position",
        "Position",
        "Where the popup appears: at the cursor, at fixed coordinates, centered, or anchored to an edge placement."
    ),
    e!(
        "popup.width",
        "Panel width",
        "Width of the popup panel in logical pixels, or a percentage such as 80%."
    ),
    e!(
        "popup.height",
        "Height",
        "Popup height in logical pixels, or a percentage such as 80%."
    ),
    e!(
        "popup.follow_delay_ms",
        "Follow delay",
        "Delay in milliseconds before a follow_active surface moves to the newly active output."
    ),
    e!(
        "popup.fixed_x",
        "Fixed X",
        "Horizontal position in logical pixels when Position is fixed."
    ),
    e!(
        "popup.fixed_y",
        "Fixed Y",
        "Vertical position in logical pixels when Position is fixed."
    ),
    e!(
        "popup.canvas_width",
        "Canvas width",
        "Width of each output canvas in logical pixels; active only when Outputs is Combined."
    ),
    e!(
        "popup.canvas_height",
        "Canvas height",
        "Height of each output canvas in logical pixels; active only when Outputs is Combined."
    ),
    e!(
        "popup.show_labels",
        "Labels",
        "Overlay the output name in the corner of each monitor canvas."
    ),
    e!(
        "popup.show_titles",
        "Titles",
        "Show window titles in the popup."
    ),
    e!(
        "popup.placements.*.output",
        "Output",
        "Niri output name this placement applies to, e.g. DP-1. Empty matches any output."
    ),
    e!(
        "popup.placements.*.x",
        "X",
        "Horizontal anchoring for this placement: left, center, or right."
    ),
    e!(
        "popup.placements.*.y",
        "Y",
        "Vertical anchoring for this placement: top, center, or bottom."
    ),
    e!(
        "popup.placements.*.margin",
        "Margin",
        "Distance in logical pixels from the anchored edge."
    ),
    // -- Popup: peek ------------------------------------------------------------
    e!(
        "peek.enabled",
        "Enabled",
        "Show the passive peek overlay while navigating with Niri keybinds. It mirrors focus, takes no input, and hides when navigation stops."
    ),
    e!(
        "peek.duration_ms",
        "Peek linger",
        "How long peek lingers after the last focus change, in milliseconds."
    ),
    e!(
        "peek.pointer_promote",
        "Pointer promote",
        "Let the pointer take peek over: moving onto it holds it open and clicking turns it into a full manual session. Off keeps peek click-through."
    ),
    e!(
        "peek.move_popup",
        "Border move",
        "Allow moving an armed peek by its border. Off keeps peek passive."
    ),
    e!(
        "peek.arm_grace_ms",
        "Arm grace",
        "How long peek stays click-through after appearing, in milliseconds."
    ),
    e!(
        "peek.demote_ms",
        "Demote linger",
        "How long peek lingers after the pointer leaves it, in milliseconds."
    ),
    // -- Popup: animation ---------------------------------------------------------
    e!(
        "animation.enabled",
        "Enabled",
        "Animate popup open, close, and movement."
    ),
    e!(
        "animation.panel_ms",
        "Panel transition",
        "Panel open and close duration, in milliseconds."
    ),
    e!(
        "animation.emphasis_ms",
        "Selection emphasis",
        "Hover and selection emphasis duration, in milliseconds."
    ),
    e!(
        "animation.scroll_ms",
        "Canvas scroll",
        "Popup scroll duration, in milliseconds."
    ),
    e!(
        "animation.open_scale",
        "Open scale",
        "Scale the popup starts from when opening, shown in x. 0.94 starts at 94%; 1 disables the zoom."
    ),
    // -- Popup appearance (theme, colors, geometry, bars) --------------------------
    e!(
        "theme",
        "Theme file",
        "Theme file edited by this page. Its [style] values override the config's own, so a field it sets is written to this file."
    ),
    e!(
        "style.urgent_indicator",
        "Urgent indicator",
        "How a workspace demanding attention is marked: none, a ring, a glow, or a badge."
    ),
    e!(
        "style.icon_size",
        "Icon size",
        "Window icon size in logical pixels for unfocused workspaces."
    ),
    e!(
        "style.workspace_hover_outline",
        "Workspace hover outline",
        "Draw an outline around the workspace row under the pointer."
    ),
    e!(
        "style.icon_outline",
        "Icon outline",
        "Draw an outline around the window icon under the pointer."
    ),
    e!(
        "style.icon_size_focused",
        "Focused icon size",
        "Window icon size in logical pixels for the focused workspace."
    ),
    e!(
        "bars_enabled",
        "Enabled",
        "Master switch for the built-in workspace bars. The Noctalia dock plugin is separate and unaffected."
    ),
    // -- Bars (dynamic index written *) ---------------------------------------------
    e!(
        "bars.*.output",
        "Output",
        "Niri output name this bar sits on, e.g. DP-1. Empty uses the focused output."
    ),
    e!(
        "bars.*.edge",
        "Edge",
        "Screen edge the bar attaches to: top, bottom, left, or right."
    ),
    e!(
        "bars.*.align",
        "Align",
        "Alignment of the bar contents along its edge: start, center, or end."
    ),
    e!("bars.*.width", "Width", "Bar width in logical pixels."),
    e!("bars.*.height", "Height", "Bar height in logical pixels."),
    e!(
        "bars.*.margin",
        "Margin",
        "Distance in logical pixels from the screen edge."
    ),
    e!(
        "bars.*.offset",
        "Offset",
        "Shift along the edge in logical pixels, after alignment and margin."
    ),
    e!(
        "bars.*.allow_column_join",
        "Column join",
        "Treat drops nearest a window as joining its column instead of inserting left or right."
    ),
    e!(
        "bars.*.show_workspace_labels",
        "Workspace labels",
        "Show workspace name labels in the bar."
    ),
    e!(
        "bars.*.hide_empty_workspaces",
        "Hide empty",
        "Hide workspaces with no windows, except the active one."
    ),
    e!(
        "bars.*.show_capsule",
        "Capsule",
        "Draw a capsule (pill) background behind the active workspace indicator."
    ),
    e!(
        "bars.*.show_active_indicator",
        "Active indicator",
        "Mark the active window with an indicator dot."
    ),
    e!(
        "bars.*.scroll_to_switch",
        "Wheel switches",
        "Mouse wheel over the bar switches workspaces."
    ),
    e!(
        "bars.*.scroll_wrap",
        "Wheel wraps",
        "Wheel switching wraps from the last workspace back to the first, and vice versa."
    ),
    e!(
        "bars.*.scroll_reverse",
        "Reverse wheel",
        "Reverse the wheel direction for workspace switching."
    ),
    e!(
        "bars.*.scroll_repeat_ms",
        "Wheel repeat",
        "Minimum milliseconds between wheel-triggered workspace switches. Higher stops one scroll flick skipping several workspaces."
    ),
    // -- Layers -----------------------------------------------------------------------
    e!(
        "gamepad.navi.layers.*.hold",
        "Hold buttons",
        "Buttons that must all be held to activate this layer. While held, the layer's bindings replace the base navi bindings."
    ),
    // -- Style colors ------------------------------------------------------------------
    e!(
        "style.background",
        "Background",
        "Popup background color (hex, e.g. #101216)."
    ),
    e!(
        "style.background_mode",
        "Panel fill",
        "Panel background: flat, a linear gradient, or a radial gradient."
    ),
    e!(
        "style.background_angle",
        "Angle",
        "Direction of a linear panel gradient in degrees; 180 is top to bottom and 90 is left to right."
    ),
    e!(
        "style.background_end",
        "Background end",
        "Second color of the popup background gradient."
    ),
    e!(
        "style.surface",
        "Surface",
        "Workspace and window tile background color."
    ),
    e!(
        "style.surface_hover",
        "Surface hover",
        "Tile background color under the pointer."
    ),
    e!("style.border", "Border", "Panel and tile border color."),
    e!(
        "style.border_soft",
        "Soft border",
        "Subtler border color used inside tiles."
    ),
    e!(
        "style.accent",
        "Accent",
        "Accent color for selection and active indicators."
    ),
    e!(
        "style.selection_border",
        "Selection",
        "Border color of the selected tile."
    ),
    e!("style.text", "Text", "Primary label text color."),
    e!(
        "style.muted",
        "Muted",
        "Secondary, de-emphasized text color."
    ),
    e!(
        "style.urgent",
        "Urgent",
        "Colour used for urgent (attention-demanding) workspaces."
    ),
    e!(
        "style.shadow",
        "Shadow",
        "Popup drop-shadow color, usually with alpha."
    ),
    e!(
        "style.floating_backing",
        "Floating backing",
        "Backing color behind floating windows in the popup."
    ),
    // -- Style geometry -------------------------------------------------------------------
    e!(
        "style.panel_radius",
        "Panel radius",
        "Corner radius of the popup panel in logical pixels."
    ),
    e!(
        "style.radius",
        "Small radius",
        "Corner radius of tiles and small elements in logical pixels."
    ),
    e!(
        "style.border_width",
        "Border width",
        "Border thickness in logical pixels."
    ),
    e!(
        "style.dim_alpha",
        "Dim alpha",
        "Opacity of the dimmed backdrop behind the popup, in percent. 0 is transparent, 100 is solid."
    ),
    e!(
        "style.panel_padding",
        "Panel padding",
        "Inner padding of the popup panel in logical pixels."
    ),
    e!(
        "style.gap",
        "Gap",
        "General gap between popup elements in logical pixels."
    ),
    e!(
        "style.canvas_gap",
        "Canvas gap",
        "Gap between output canvases in logical pixels when Outputs is combined."
    ),
    e!(
        "style.column_gap",
        "Column gap",
        "Gap between window columns in logical pixels."
    ),
    e!(
        "style.stack_gap",
        "Stack gap",
        "Gap between stacked windows in a column, in logical pixels."
    ),
    e!(
        "style.row_gap",
        "Row gap",
        "Gap between workspace rows in logical pixels."
    ),
    e!(
        "style.shadow_offset",
        "Shadow offset",
        "Vertical drop-shadow offset in logical pixels. Negative moves the shadow up."
    ),
    e!(
        "style.shadow_spread",
        "Shadow spread",
        "Drop-shadow blur/spread radius in logical pixels."
    ),
    e!(
        "style.empty_dot_radius",
        "Empty dot",
        "Radius of the dot marking an empty workspace, in logical pixels."
    ),
    e!(
        "style.label_font_size",
        "Label size",
        "Workspace label font size in logical pixels."
    ),
    e!(
        "style.title_font_size",
        "Title size",
        "Window title font size in logical pixels."
    ),
    e!(
        "style.urgent_ring_width",
        "Urgent ring",
        "Urgent ring thickness in logical pixels (Urgent indicator: ring)."
    ),
    e!(
        "style.urgent_ring_padding",
        "Urgent padding",
        "Gap between a tile and its urgent ring, in logical pixels."
    ),
    e!(
        "style.urgent_glow_spread",
        "Urgent spread",
        "Urgent glow spread radius in logical pixels (Urgent indicator: glow)."
    ),
    e!(
        "style.urgent_glow_alpha",
        "Urgent alpha",
        "Urgent glow opacity in percent."
    ),
    e!(
        "style.urgent_badge_radius",
        "Urgent badge",
        "Urgent badge radius in logical pixels (Urgent indicator: badge)."
    ),
    e!(
        "ui.buttons.show_defaults",
        "Show",
        "List every binding, Hold, and combo that differs from the daemon defaults."
    ),
    e!(
        "ui.buttons.reset_all",
        "Reset all",
        "Replace all bindings, Holds, and press-together combos with the daemon defaults."
    ),
    e!(
        "ui.buttons.layout",
        "Layout",
        "Face labels and controller drawing used by the page. It does not change stored bindings."
    ),
    e!(
        "ui.buttons.game_mode_off",
        "Game mode: controller input goes to games",
        "The pad is in Game mode, so only the mode toggle reaches the desktop."
    ),
    e!(
        "ui.buttons.game_mode_only",
        "Game mode: only",
        "The pad is in Desktop mode, so the bindings on this page apply."
    ),
    e!(
        "ui.buttons.select_control",
        "Select a control on the drawing to see its actions.",
        "Click a button or stick on the controller to edit its binding."
    ),
    e!(
        "ui.buttons.search",
        "Search actions",
        "Filter the action list by name."
    ),
    e!(
        "ui.bindings.navi_base",
        "Navi base",
        "Bindings used on the desktop in navi mode when no hold layer is active: pointer clicks, scroll, xmb.open, and niri.* actions."
    ),
    e!(
        "ui.bindings.layer",
        "Bindings",
        "Bindings in this layer, used instead of Navi base while the layer is held."
    ),
    e!(
        "ui.bindings.hint",
        "Select a control on the controller to highlight its rows in every card.",
        "Each card marks the selected button where that situation binds it."
    ),
    e!(
        "ui.bindings.popup_open",
        "Popup open",
        "These bindings apply while the XMB popup is open."
    ),
    e!(
        "ui.bindings.pointer_mode",
        "Pointer mode",
        "These bindings apply while the popup is closed and the pad drives the pointer."
    ),
    e!(
        "ui.bindings.used",
        "Used",
        "Buttons bound in this situation. Click one to highlight it on the controller."
    ),
    e!(
        "ui.bindings.not_bound",
        "Not bound here",
        "The selected controller button has no binding in this situation."
    ),
    e!(
        "ui.bindings.hold_layers",
        "Hold layers",
        "Layers that apply while their hold buttons or axes are held."
    ),
    e!(
        "ui.bindings.while_holding",
        "While holding",
        "This layer applies while its hold buttons or axes are active."
    ),
    e!(
        "ui.bindings.chord",
        "Chord",
        "A chord layer holds more than one button or axis at the same time."
    ),
    e!(
        "ui.bindings.layer_statement",
        "Overrides pointer mode",
        "The layer bindings replace the pointer mode bindings while the hold is active."
    ),
    e!(
        "ui.card.controller_map",
        "Controller map",
        "Click a control on the controller picture to edit its binding in the inspector."
    ),
    e!(
        "ui.card.model",
        "Model",
        "Counts from the edited config model."
    ),
    // -- Sections, cards, headings ---------------------------------------------------------
    e!(
        "ui.section.controller",
        "Controller",
        "Gamepad device, pointer, bindings, and layers."
    ),
    e!(
        "ui.section.popup",
        "Popup",
        "XMB popup panel, behavior, peek, animation, theme, colors, and bars."
    ),
    e!(
        "ui.section.preview",
        "Preview",
        "Live daemon snapshot rendered with the edited config."
    ),
    e!(
        "ui.card.device",
        "Device",
        "Which controllers are read and how game/navi mode works."
    ),
    e!(
        "ui.card.pointer",
        "Pointer",
        "Stick-driven pointer motion and scrolling in navi mode."
    ),
    e!(
        "ui.card.scroll",
        "Scroll Wheel",
        "Stick or D-pad scrolling in navi mode, with its own deadzone, curve, speed, and trigger speed range."
    ),
    e!(
        "ui.card.trigger",
        "Acceleration",
        "Shared trigger shaping used by pointer and scroll speed modulation: which trigger decelerates or accelerates, presets, deadzone, curve, SOCD, and custom points."
    ),
    e!(
        "ui.card.bindings",
        "Bindings",
        "Button-to-action maps. XMB buttons apply while the popup is open; Navi base applies on the desktop."
    ),
    e!(
        "ui.card.layers",
        "Layers",
        "Extra binding maps active only while their hold buttons or axes are held, like a modifier key."
    ),
    e!(
        "ui.card.response",
        "Response",
        "Trigger response graph: pull on the horizontal axis, shaped output on the vertical. Double-click to add a point, drag to move, right-click to delete."
    ),
    e!(
        "ui.card.stick_response",
        "Stick response",
        "Pointer and scroll stick response: live deflection, deadzone, and curve, with the trigger-modulated pointer and scroll rates above."
    ),
    e!(
        "ui.card.panel",
        "Panel",
        "Popup size, position, and which outputs it covers."
    ),
    e!(
        "ui.card.placements",
        "Placements",
        "Per-output anchored positions, overriding Position for listed outputs."
    ),
    e!(
        "ui.card.behavior",
        "Behavior",
        "Popup input, closing, and drag-and-drop behavior."
    ),
    e!(
        "ui.card.peek",
        "Peek",
        "Passive overlay shown during Niri keybind navigation."
    ),
    e!(
        "ui.card.animation",
        "Animation",
        "Popup animation durations and opening scale."
    ),
    e!(
        "ui.card.theme",
        "Theme",
        "External theme file merged over the built-in style."
    ),
    e!(
        "ui.card.colors",
        "Colors",
        "Style colors as hex values. The square shows the parsed color."
    ),
    e!(
        "ui.card.bars",
        "Bars",
        "Built-in per-output workspace bars. Disabled in many setups, where the Noctalia dock plugin draws the strip instead."
    ),
    e!(
        "ui.heading.scroll",
        "Scroll",
        "Settings for scrolling with an analog stick."
    ),
    e!(
        "ui.heading.trigger",
        "Trigger",
        "Shared LT/RT trigger shaping used by both pointer and scroll speed modulation."
    ),
    e!(
        "ui.heading.input",
        "Input",
        "How popup navigation and dragging behave."
    ),
    e!(
        "ui.heading.close_when",
        "Close when",
        "Events that close the manual popup."
    ),
    e!(
        "ui.heading.drop_behavior",
        "Drop behavior",
        "What happens when a window is dropped in the popup."
    ),
    // -- Actions, statuses, misc UI ------------------------------------------------------------
    e!(
        "ui.action.load",
        "Load",
        "Load the TOML file at the path above, discarding the in-memory model."
    ),
    e!(
        "ui.action.changes",
        "Changes",
        "Show what changed: each pending config key with its old and new value, plus buttons to open the TOML in your editor."
    ),
    e!(
        "ui.action.preview",
        "Preview",
        "Go to the Preview section with the live popup render."
    ),
    e!(
        "ui.action.save_restart",
        "Save & Restart",
        "Validate and write the config file, then restart the daemon so it takes effect."
    ),
    e!(
        "ui.action.dismiss",
        "Dismiss",
        "Hide this error message. The error itself is not fixed by dismissing it."
    ),
    e!(
        "ui.action.add_binding",
        "Add binding",
        "Bind another standard button in this map. Only unbound buttons are offered."
    ),
    e!(
        "ui.action.reset_consumer",
        "Reset",
        "Restore this consumer's deadzone, curve, speed, invert, and trigger speed fields to their defaults, keeping the chosen source and the trigger speed switch."
    ),
    e!(
        "ui.action.add_layer",
        "Add layer",
        "Add a hold-to-activate binding layer."
    ),
    e!(
        "ui.action.add_chord",
        "Add chord",
        "Add a layer held by two inputs: Start plus another button, or one button plus a trigger."
    ),
    e!(
        "ui.action.reset_bindings",
        "Reset bindings to template",
        "Replace the popup, pointer mode, and layer bindings with the daemon's default template."
    ),
    e!(
        "ui.action.add_hold_axis",
        "Add hold axis",
        "Add an analog axis (e.g. a trigger) that must be pulled past its threshold to hold this layer."
    ),
    e!(
        "ui.action.add_placement",
        "Add placement",
        "Add a per-output anchored popup position."
    ),
    e!(
        "ui.action.add_bar",
        "Add bar",
        "Add a built-in workspace bar."
    ),
    e!(
        "ui.action.new_theme",
        "+ New theme",
        "Create a new valid theme file beside the config with seeded defaults and select it."
    ),
    e!(
        "ui.action.delete",
        "Delete",
        "Delete this entry. The change is only written on Save."
    ),
    e!(
        "ui.action.remove",
        "Remove",
        "Remove this button from the list."
    ),
    e!("ui.action.cancel", "Cancel", "Close without saving."),
    e!(
        "ui.action.add_point",
        "+ Point",
        "Add a response point to the trigger graph (at most five)."
    ),
    e!(
        "ui.action.linear",
        "Linear",
        "Reset the trigger response to a straight line (curve 1.0, no custom points)."
    ),
    e!(
        "ui.action.convert_curve",
        "Edit as points",
        "Turn the smooth Shape curve into three draggable points (at 25%, 50% and 75% pull) that keep its current shape, so you can bend it by hand. Clear goes back to the curve."
    ),
    e!(
        "ui.action.clear_points",
        "Clear",
        "Remove all custom response points and use the curve exponent again."
    ),
    e!(
        "ui.action.delete_point",
        "Delete point",
        "Remove this response point from the graph."
    ),
    e!(
        "ui.action.reset_sim",
        "Reset",
        "Reset the simulated trigger pedals to rest."
    ),
    e!(
        "ui.inspector.context",
        "Context",
        "Which binding map the Action below edits: base (desktop navi), xmb (popup open), or a named hold layer."
    ),
    e!(
        "ui.inspector.action",
        "Action",
        "What the selected button does in this context. unbound removes the binding."
    ),
    e!(
        "ui.status.no_bindings",
        "No bindings",
        "This map is empty. Add a binding below."
    ),
    e!("ui.status.no_bars", "No bars", "No built-in bars defined."),
    e!(
        "ui.status.no_placements",
        "No placements",
        "No per-output placements. The popup uses Position for every output."
    ),
    e!(
        "ui.status.not_detected",
        "not detected",
        "No controller was found by the daemon."
    ),
    e!(
        "ui.status.connected",
        "connected",
        "A controller is connected and visible to the daemon."
    ),
    e!(
        "ui.status.waiting_snapshot",
        "Waiting for niri-xmb live snapshot",
        "The preview polls the daemon about once a second."
    ),
    e!(
        "ui.app.name",
        "niri-xmb",
        "Application name. Do not translate."
    ),
    e!(
        "ui.app.config",
        "Config",
        "Short subtitle of the config studio window."
    ),
    e!(
        "ui.app.config_studio",
        "Config studio",
        "Name of this editor, shown in the navigation rail."
    ),
    e!(
        "ui.status.error",
        "Error",
        "Heading of the error banner. The message below it is a daemon or validation error, shown untranslated."
    ),
    e!(
        "ui.status.pending_changes",
        "Pending changes",
        "Config paths changed since load. set means written on Save; remove means deleted from the file."
    ),
    e!(
        "ui.status.all_buttons_bound",
        "All standard buttons are bound",
        "Every standard button already has a binding in this map."
    ),
    e!(
        "ui.status.no_outputs",
        "No outputs in live snapshot",
        "The daemon snapshot lists no monitors, so there is nothing to render."
    ),
    e!(
        "ui.status.popup_render_failed",
        "Popup could not be rendered",
        "The offline renderer returned no frame for the current config and snapshot."
    ),
    e!(
        "ui.status.preview_config_error",
        "Preview cannot read the current config",
        "The edited model does not parse as a valid config, so the preview cannot render. The error banner shows the cause."
    ),
    e!(
        "ui.trigger.shape",
        "Shape",
        "Trigger response shaping presets. + Point edits the graph freely; the named presets set ready-made point sets."
    ),
    e!(
        "ui.status.off",
        "off",
        "Shown next to a disabled trigger-accel group: its multipliers are not applied."
    ),
    e!(
        "ui.dialog.confirm",
        "Confirm",
        "Title of the save confirmation dialog."
    ),
    e!(
        "ui.preset.soft_start",
        "Soft start",
        "Trigger preset: gentle response early, catching up later. Two points at 35% to 10% and 65% to 40%."
    ),
    e!(
        "ui.preset.precise",
        "Precise",
        "Trigger preset: very gentle early response for fine speed control, still reaching full pull."
    ),
    e!(
        "ui.preset.snappy",
        "Snappy",
        "Trigger preset: stays gentle briefly, then rises fast to near-full output."
    ),
    // -- FlyDigi page -------------------------------------------------------
    e!(
        "ui.flydigi.title",
        "FlyDigi Vader 4",
        "The controller stores four profiles; this page edits them over USB."
    ),
    e!(
        "ui.flydigi.hint",
        "On-device profiles, mapping, curves, macros and lighting",
        "Every edit stays in the studio until an explicit write is confirmed."
    ),
    e!(
        "ui.flydigi.connect_type",
        "Connect type",
        "Firmware connection-type byte shown only when it is nonzero."
    ),
    e!(
        "ui.flydigi.connected",
        "Connected",
        "The controller answered its identity request over USB."
    ),
    e!(
        "ui.flydigi.not_connected",
        "Not connected",
        "No FlyDigi Vader 4 answered on the vendor USB interface."
    ),
    e!(
        "ui.flydigi.no_controller",
        "Connect the controller in XInput mode with a USB cable or its receiver.",
        "The vendor interface appears in XInput mode; close games or Steam Input that hold it."
    ),
    e!(
        "ui.flydigi.retry",
        "Retry",
        "Read the controller identity and the selected slot again."
    ),
    e!(
        "ui.flydigi.refresh",
        "Refresh",
        "Read the controller identity and the four stored slot names."
    ),
    e!(
        "ui.flydigi.refresh_hover",
        "Reads the identity, firmware, battery and every slot name.",
        "Reads only; the controller configuration is not changed."
    ),
    e!(
        "ui.flydigi.read_slot",
        "Read slot",
        "Read the selected slot's profile and lighting from the controller."
    ),
    e!(
        "ui.flydigi.read_slot_hover",
        "Loads the selected slot and replaces the edits in this page.",
        "Unsaved edits are discarded; save or revert them first."
    ),
    e!(
        "ui.flydigi.save_slot",
        "Save slot",
        "Ask to write this profile back to the selected controller slot."
    ),
    e!(
        "ui.flydigi.save_hover",
        "Opens an inline confirmation row; nothing is sent until Confirm.",
        "The previous profile and lighting are backed up and read back first."
    ),
    e!(
        "ui.flydigi.save_disabled",
        "Save needs loaded, changed, valid edits and no running transfer.",
        "Make an edit or read a slot first, then confirm the write."
    ),
    e!(
        "ui.flydigi.discard",
        "Discard edits",
        "Read the selected slot again and drop the edits in this page."
    ),
    e!(
        "ui.flydigi.discard_hover",
        "Reads the slot again; the stored controller profile is not written.",
        "This is a read, so it never changes the controller."
    ),
    e!(
        "ui.flydigi.hot_save",
        "Hot save: config only",
        "Hot save writes config.toml automatically and never writes the controller."
    ),
    e!(
        "ui.flydigi.hot_save_hover",
        "Hot save applies to config.toml only; controller writes need Confirm.",
        "No hot save path reaches the USB worker."
    ),
    e!(
        "ui.flydigi.firmware",
        "Firmware",
        "Firmware version reported by the controller's identity reply."
    ),
    e!(
        "ui.flydigi.active_slot",
        "Active slot",
        "Profile slot the controller has selected; the studio does not change it."
    ),
    e!(
        "ui.flydigi.active_slot_hover",
        "The controller's own selected profile, shown as a one-based slot.",
        "Writing another slot does not switch the controller to it."
    ),
    e!(
        "ui.flydigi.battery",
        "Battery",
        "Battery percentage reported by the controller's identity reply."
    ),
    e!(
        "ui.flydigi.mac",
        "MAC",
        "Four-byte controller identifier reported by the identity reply."
    ),
    e!(
        "ui.flydigi.connect_hover",
        "Firmware connection-type byte; its wired/receiver mapping is not documented.",
        "The byte is shown only when it is nonzero."
    ),
    e!(
        "ui.flydigi.read_to_load",
        "Read a slot to load its profile.",
        "Use Read slot or click a slot tab to fetch it from the controller."
    ),
    e!(
        "ui.flydigi.unsaved",
        "Unsaved edits",
        "The page differs from the slot's stored profile or lighting."
    ),
    e!(
        "ui.flydigi.stored",
        "Matches the controller's stored profile",
        "No profile or lighting field differs from the loaded slot."
    ),
    e!(
        "ui.flydigi.stored_value",
        "Stored",
        "Prefix for the stored value shown in a tooltip or menu."
    ),
    e!(
        "ui.flydigi.group_buttons",
        "Buttons",
        "Group heading in the mapping target picker for controller buttons."
    ),
    e!(
        "ui.flydigi.group_centre",
        "Centre buttons",
        "Mapping group for the centre button cluster."
    ),
    e!(
        "ui.flydigi.group_dpad",
        "D-pad",
        "Mapping group for the four directional pad buttons."
    ),
    e!(
        "ui.flydigi.group_extra",
        "Extra buttons",
        "Mapping group for the remaining extra buttons."
    ),
    e!(
        "ui.flydigi.group_face",
        "Face buttons",
        "Mapping group for the A B X Y face buttons."
    ),
    e!(
        "ui.flydigi.group_joystick",
        "Joystick targets",
        "Group heading in the target picker for virtual joystick directions."
    ),
    e!(
        "ui.flydigi.group_mapping",
        "Mapping",
        "Group heading in the target picker for identity and keyboard mouse."
    ),
    e!(
        "ui.flydigi.group_paddles",
        "Paddles M1-M4",
        "Mapping group for the four rear paddle buttons."
    ),
    e!(
        "ui.flydigi.group_shoulders",
        "Shoulders and triggers",
        "Mapping group for the shoulder buttons and analog triggers."
    ),
    e!(
        "ui.flydigi.group_sticks",
        "Sticks",
        "Mapping group for the two stick-click buttons."
    ),
    e!(
        "ui.flydigi.unnamed",
        "unnamed",
        "Fallback name for a slot whose stored name cannot be drawn."
    ),
    e!(
        "ui.flydigi.version",
        "Version",
        "Profile format version stored in the slot."
    ),
    e!(
        "ui.flydigi.mapped",
        "keys mapped",
        "Keys whose target is not the identity mapping."
    ),
    e!(
        "ui.flydigi.slot_switch_blocked",
        "Save or discard the current slot's edits before switching slots.",
        "A different slot would replace the current unsaved edits."
    ),
    e!(
        "ui.flydigi.write_title",
        "Write slot",
        "Inline confirmation before a controller write."
    ),
    e!(
        "ui.flydigi.write_backup",
        "A backup of the current profile and lighting is stored first, then both are read back.",
        "A failed readback restores the previous bytes on the controller."
    ),
    e!(
        "ui.flydigi.change",
        "key change",
        "One physical key differs from the slot's stored mapping."
    ),
    e!(
        "ui.flydigi.changes",
        "key changes",
        "Physical keys that differ from the slot's stored mapping."
    ),
    e!(
        "ui.flydigi.confirm_write",
        "Confirm write",
        "Write the profile and lighting to the selected controller slot."
    ),
    e!(
        "ui.flydigi.cancel",
        "Cancel",
        "Close the confirmation row without writing anything."
    ),
    e!(
        "ui.flydigi.changes_from_stored",
        "changes from the slot's stored profile",
        "Count of keys whose target or turbo differs from the loaded slot."
    ),
    e!(
        "ui.flydigi.change_from_stored",
        "change from the slot's stored profile",
        "One key differs from the loaded slot."
    ),
    e!(
        "ui.flydigi.matches",
        "Matches the slot's stored profile",
        "No key differs from the loaded slot."
    ),
    e!(
        "ui.flydigi.chip_hover",
        "Click to show or hide keys that still use their stored identity mapping.",
        "Identity keys are unchanged and keep their original button."
    ),
    e!(
        "ui.flydigi.revert",
        "Revert",
        "Restore this key's stored target, turbo rate and turbo type."
    ),
    e!(
        "ui.flydigi.revert_all",
        "Revert all",
        "Restore every key to the loaded slot's stored mapping."
    ),
    e!(
        "ui.flydigi.unchanged",
        "Unchanged",
        "Keys that still use the identity mapping."
    ),
    e!(
        "ui.flydigi.show_unchanged",
        "Show unchanged keys",
        "Also show the identity keys in each mapping group."
    ),
    e!(
        "ui.flydigi.hide_unchanged",
        "Hide unchanged keys",
        "Hide identity rows and keep only mapped or changed keys visible."
    ),
    e!(
        "ui.flydigi.turbo",
        "Turbo",
        "Enable or disable the burst repeat for this key."
    ),
    e!(
        "ui.flydigi.turbo_rate",
        "Turbo rate",
        "Stored burst value from 1 to 255; zero turns turbo off."
    ),
    e!(
        "ui.flydigi.turbo_rate_hover",
        "Stored burst value, 1-255. Zero turns turbo off; the firmware rate scale is not documented.",
        "The box accepts any byte; the bar spans the common 1-30 range."
    ),
    e!(
        "ui.flydigi.turbo_type",
        "Turbo type",
        "Stored turbo mode byte; type 1 is the value Space Station writes."
    ),
    e!(
        "ui.flydigi.stored_byte",
        "Stored byte",
        "A legacy profile byte with no documented physical meaning."
    ),
    e!(
        "ui.flydigi.no_stored",
        "No stored value",
        "The slot has not been loaded, so there is no value to restore."
    ),
    e!(
        "ui.flydigi.advanced",
        "Advanced",
        "Stored bytes and firmware values that are not part of normal editing."
    ),
    e!(
        "ui.flydigi.raw_note",
        "Stored firmware bytes; their physical scale is not documented.",
        "These values are kept so a round trip preserves what the controller sent."
    ),
    e!(
        "ui.flydigi.response_hover",
        "Stored response samples, left to right, from 0 to 255 output.",
        "The diagonal line is the linear reference."
    ),
    e!(
        "ui.flydigi.section.profile",
        "Slot profile",
        "Stored name, format version and legacy wheel bytes for the slot."
    ),
    e!(
        "ui.flydigi.profile_name",
        "Name",
        "Profile name stored as UTF-16 on the controller."
    ),
    e!(
        "ui.flydigi.name_hover",
        "Stored as UTF-16; the controller accepts at most 10 units.",
        "Longer names are rejected before anything is written."
    ),
    e!(
        "ui.flydigi.name_warning",
        "The stored name has characters the studio cannot draw.",
        "The slot tab shows a printable fallback instead of raw bytes."
    ),
    e!(
        "ui.flydigi.use_printable",
        "Use printable name",
        "Replace the name with its printable ASCII characters."
    ),
    e!(
        "ui.flydigi.clear_name",
        "Clear name",
        "Store an empty name, which the slot tab shows as unnamed."
    ),
    e!(
        "ui.flydigi.wheel_type",
        "Wheel (lunpan) type",
        "Legacy wheel type byte stored in the profile."
    ),
    e!(
        "ui.flydigi.wheel_reverse",
        "Wheel (lunpan) reverse",
        "Legacy wheel direction byte stored in the profile."
    ),
    e!(
        "ui.flydigi.section.mapping",
        "Key mapping",
        "One target and turbo setting per physical controller key."
    ),
    e!(
        "ui.flydigi.section.sticks",
        "Stick response",
        "Nine sampled response points for each analog stick."
    ),
    e!(
        "ui.flydigi.left_stick",
        "Left stick",
        "Response samples and stored curve bytes for the left stick."
    ),
    e!(
        "ui.flydigi.right_stick",
        "Right stick",
        "Response samples and stored curve bytes for the right stick."
    ),
    e!(
        "ui.flydigi.left",
        "Left",
        "The left-hand item of this pair."
    ),
    e!(
        "ui.flydigi.right",
        "Right",
        "The right-hand item of this pair."
    ),
    e!(
        "ui.flydigi.point",
        "Point",
        "One sampled output value of the response curve."
    ),
    e!(
        "ui.flydigi.curve_type",
        "Curve type",
        "Stored legacy curve-type byte."
    ),
    e!("ui.flydigi.curve_zero", "Zero", "Stored curve zero byte."),
    e!(
        "ui.flydigi.curve_p0x",
        "Point 0 X",
        "First legacy curve control point, horizontal byte."
    ),
    e!(
        "ui.flydigi.curve_p0y",
        "Point 0 Y",
        "First legacy curve control point, vertical byte."
    ),
    e!(
        "ui.flydigi.curve_p1x",
        "Point 1 X",
        "Second legacy curve control point, horizontal byte."
    ),
    e!(
        "ui.flydigi.curve_p1y",
        "Point 1 Y",
        "Second legacy curve control point, vertical byte."
    ),
    e!("ui.flydigi.curve_end", "End", "Stored curve end byte."),
    e!(
        "ui.flydigi.round_type",
        "Round type",
        "Stored stick-shape byte from the Vader 4 extension."
    ),
    e!(
        "ui.flydigi.edge",
        "Edge",
        "Stored stick-edge byte from the Vader 4 extension."
    ),
    e!(
        "ui.flydigi.section.triggers",
        "Trigger response",
        "Five sampled response points and stored trigger bytes."
    ),
    e!(
        "ui.flydigi.response_raw",
        "Response bytes",
        "Legacy trigger curve bytes kept for a lossless round trip."
    ),
    e!(
        "ui.flydigi.auto_trigger",
        "Auto trigger",
        "Stored automatic-trigger bytes for this trigger."
    ),
    e!(
        "ui.flydigi.auto_mode",
        "Mode",
        "Stored auto-trigger mode byte."
    ),
    e!(
        "ui.flydigi.auto_vibration",
        "Vibration type",
        "Stored auto-trigger vibration-type byte."
    ),
    e!(
        "ui.flydigi.auto_filter",
        "Minimum filter",
        "Stored auto-trigger minimum-filter byte."
    ),
    e!(
        "ui.flydigi.auto_border",
        "Mixed border",
        "Stored auto-trigger mixed-border byte."
    ),
    e!(
        "ui.flydigi.motor_type",
        "Motor type",
        "Stored vibration-motor type byte."
    ),
    e!(
        "ui.flydigi.motor_min",
        "Minimum",
        "Stored minimum motor level byte."
    ),
    e!(
        "ui.flydigi.motor_max",
        "Maximum",
        "Stored maximum motor level byte."
    ),
    e!(
        "ui.flydigi.motor_filter",
        "Filter",
        "Stored motor filter byte."
    ),
    e!(
        "ui.flydigi.motor_vibr",
        "Vibration limit",
        "Stored motor vibration limit byte."
    ),
    e!(
        "ui.flydigi.motor_scale",
        "Scale",
        "Stored motor scale byte."
    ),
    e!(
        "ui.flydigi.motor_time",
        "Time limit",
        "Stored motor time-limit byte."
    ),
    e!(
        "ui.flydigi.motor_line",
        "Line motor",
        "Stored line-motor bytes for this trigger."
    ),
    e!(
        "ui.flydigi.motor_micro",
        "Micro motor",
        "Stored micro-motor bytes for this trigger."
    ),
    e!(
        "ui.flydigi.motor_line_short",
        "Line",
        "Line-motor levels for this trigger."
    ),
    e!(
        "ui.flydigi.motor_micro_short",
        "Micro",
        "Micro-motor levels for this trigger."
    ),
    e!(
        "ui.flydigi.section.motion",
        "Motion (gyro)",
        "Motion sensitivity, activation keys and stored response bytes."
    ),
    e!(
        "ui.flydigi.sensitivity",
        "Sensitivity",
        "Motion response levels for each axis."
    ),
    e!(
        "ui.flydigi.sensitivity_x",
        "Horizontal",
        "Stored horizontal motion-sensitivity byte."
    ),
    e!(
        "ui.flydigi.sensitivity_y",
        "Vertical",
        "Stored vertical motion-sensitivity byte."
    ),
    e!(
        "ui.flydigi.motion_zero",
        "Zero",
        "Stored motion dead-zone byte."
    ),
    e!(
        "ui.flydigi.motion_buttons",
        "Activation",
        "Physical keys that open or extend motion output."
    ),
    e!(
        "ui.flydigi.open_key",
        "Open key",
        "Physical key that enables motion output."
    ),
    e!(
        "ui.flydigi.ext_key",
        "Extra key",
        "Stored extra motion key id."
    ),
    e!(
        "ui.flydigi.map_type",
        "Map type",
        "Stored motion map-type byte."
    ),
    e!(
        "ui.flydigi.open_method",
        "Open method",
        "Stored motion open-method byte."
    ),
    e!("ui.flydigi.motion_mode", "Mode", "Stored motion mode byte."),
    e!(
        "ui.flydigi.motion_curve",
        "Response curve",
        "Stored six-byte motion response curve."
    ),
    e!(
        "ui.flydigi.section.vibration",
        "Vibration",
        "Body and trigger vibration motors."
    ),
    e!(
        "ui.flydigi.motors_enabled",
        "Body motors enabled",
        "Switch for both body vibration motors."
    ),
    e!(
        "ui.flydigi.trigger_motors_enabled",
        "Trigger motors enabled",
        "Switch for both trigger vibration motors."
    ),
    e!(
        "ui.flydigi.left_motor",
        "Left motor",
        "Level bytes for the left body motor."
    ),
    e!(
        "ui.flydigi.right_motor",
        "Right motor",
        "Level bytes for the right body motor."
    ),
    e!(
        "ui.flydigi.left_trigger_motor",
        "Left trigger motors",
        "Line and micro motor bytes for the left trigger."
    ),
    e!(
        "ui.flydigi.right_trigger_motor",
        "Right trigger motors",
        "Line and micro motor bytes for the right trigger."
    ),
    e!(
        "ui.flydigi.section.macros",
        "Macros",
        "Recorded button sequences stored with the profile."
    ),
    e!(
        "ui.flydigi.macro",
        "Macro",
        "One recorded macro assigned to a physical button."
    ),
    e!(
        "ui.flydigi.macro_button",
        "Button",
        "Physical button that starts this macro."
    ),
    e!(
        "ui.flydigi.macro_trigger",
        "Trigger mode",
        "Stored macro trigger-mode byte."
    ),
    e!(
        "ui.flydigi.macro_step",
        "Step",
        "One press or release inside the macro."
    ),
    e!(
        "ui.flydigi.macro_time",
        "Delay",
        "Delay before this step, stored in 10 ms units."
    ),
    e!(
        "ui.flydigi.macro_key",
        "Key",
        "Target key this macro step presses or releases."
    ),
    e!(
        "ui.flydigi.macro_state",
        "State",
        "Whether the step presses or releases the key."
    ),
    e!(
        "ui.flydigi.press",
        "Press",
        "Key goes down when this macro step runs."
    ),
    e!(
        "ui.flydigi.release",
        "Release",
        "Key comes up when this macro step runs."
    ),
    e!(
        "ui.flydigi.add_step",
        "Add step",
        "Append a 50 ms press of A; the change is checked before it applies."
    ),
    e!(
        "ui.flydigi.add_macro",
        "Add macro",
        "Add a macro seeded with one valid step."
    ),
    e!(
        "ui.flydigi.remove_macro",
        "Remove macro",
        "Remove this macro from the profile."
    ),
    e!(
        "ui.flydigi.remove_step",
        "Remove",
        "Remove this step from the macro."
    ),
    e!(
        "ui.flydigi.no_steps",
        "No steps yet.",
        "A macro with no steps does nothing."
    ),
    e!(
        "ui.flydigi.no_macros",
        "No macros on this profile.",
        "Add a macro to record a button sequence."
    ),
    e!(
        "ui.flydigi.macro_limit",
        "A profile can hold at most 5 macros.",
        "The limit comes from the profile's 540-byte macro area."
    ),
    e!(
        "ui.flydigi.section.lighting",
        "Advanced lighting",
        "Per-slot LED levels and 160 RGB units."
    ),
    e!(
        "ui.flydigi.lighting_separate",
        "Lighting is stored separately for this profile slot.",
        "It is read and written with its own command and backup."
    ),
    e!(
        "ui.flydigi.lighting_missing",
        "The lighting blob could not be read; saving writes the profile only.",
        "Read the slot again to retry the lighting read."
    ),
    e!(
        "ui.flydigi.led_type",
        "Blob type",
        "Stored lighting blob type byte."
    ),
    e!("ui.flydigi.led_mode", "Mode", "Stored lighting mode byte."),
    e!(
        "ui.flydigi.brightness",
        "Brightness",
        "Stored lighting brightness byte."
    ),
    e!(
        "ui.flydigi.loop_start",
        "Loop start",
        "First unit in the lighting loop."
    ),
    e!(
        "ui.flydigi.loop_end",
        "Loop end",
        "Last unit in the lighting loop."
    ),
    e!(
        "ui.flydigi.loop_time",
        "Loop time",
        "Stored loop timing byte."
    ),
    e!(
        "ui.flydigi.all_units",
        "All units",
        "One colour applied to all 160 RGB units."
    ),
    e!(
        "ui.flydigi.all_units_hover",
        "Picking a colour writes it to all 160 units.",
        "Use the per-unit grid below to set one unit at a time."
    ),
    e!(
        "ui.flydigi.per_unit",
        "Per-unit colours",
        "Sixteen groups of ten RGB units, in blob order."
    ),
    e!(
        "ui.flydigi.rgb_count",
        "RGB unit count",
        "Stored count of active RGB units."
    ),
    e!(
        "ui.flydigi.reserve",
        "Reserved",
        "Reserved lighting header bytes shown as hexadecimal."
    ),
    e!(
        "ui.flydigi.section.backups",
        "Backups",
        "Where the controller's previous profiles are stored."
    ),
    e!(
        "ui.flydigi.backup_note",
        "Every write stores the previous profile and lighting first, then reads both back and restores them on a mismatch.",
        "Backups are written by the daemon's FlyDigi writer, not by the studio."
    ),
    e!(
        "ui.flydigi.backup_folder",
        "Backup folder",
        "Directory that holds one subfolder per controller write."
    ),
    e!(
        "ui.flydigi.last_backup",
        "Last backup",
        "Path reported by the most recent verified write."
    ),
    e!(
        "ui.flydigi.no_backup",
        "No backup from this session yet.",
        "A write confirmation reports the backup path after it succeeds."
    ),
    e!(
        "ui.flydigi.show_folder",
        "Show folder",
        "Open the backup folder in the file manager."
    ),
    e!(
        "ui.flydigi.reading",
        "Reading slot",
        "A slot read is running on the worker thread."
    ),
    e!(
        "ui.flydigi.writing",
        "Writing slot",
        "A confirmed write is running on the worker thread."
    ),
    e!(
        "ui.flydigi.refreshing",
        "Refreshing",
        "The controller identity and slot names are being read."
    ),
];

/// Replace dynamic path segments with `*`: numeric indices and layer names.
pub fn normalize_path(path: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for part in path.split('.') {
        let dynamic =
            part.parse::<usize>().is_ok() || out.last().map(String::as_str) == Some("layers");
        out.push(if dynamic {
            "*".into()
        } else {
            part.to_string()
        });
    }
    out.join(".")
}

/// Catalog entry for a config path, dynamic segments allowed.
pub fn entry_for_path(path: &str) -> Option<&'static Entry> {
    let normalized = normalize_path(path);
    CATALOG.iter().find(|entry| entry.key == normalized)
}

/// First catalog entry with this exact English label.
pub fn entry_for_label(label: &str) -> Option<&'static Entry> {
    CATALOG.iter().find(|entry| entry.label == label)
}

/// Displayed label for a field: catalog by path, else the fallback literal.
pub fn label_for_path<'a>(path: &str, fallback: &'a str) -> &'a str {
    entry_for_path(path).map_or(fallback, |entry| entry.label)
}

/// Displayed label for a `ui.*` key, else the fallback literal.
pub fn label_for_key<'a>(key: &str, fallback: &'a str) -> &'a str {
    CATALOG
        .iter()
        .find(|entry| entry.key == key)
        .map_or(fallback, |entry| entry.label)
}

/// Hover text for a widget: catalog by config path first, then by label.
pub fn hover_for(path: Option<&str>, label: &str) -> Option<&'static str> {
    path.and_then(entry_for_path)
        .or_else(|| entry_for_label(label))
        .map(|entry| entry.description)
}

/// Hover text by stable `ui.*` key, for non-field widgets.
pub fn hover_for_key(key: &str) -> Option<&'static str> {
    CATALOG
        .iter()
        .find(|entry| entry.key == key)
        .map(|entry| entry.description)
}

/// Render the English translation template (`locales/en.json`).
pub fn en_template_json() -> String {
    let messages: Map<String, Value> = CATALOG
        .iter()
        .map(|entry| {
            (
                entry.key.to_string(),
                json!({"label": entry.label, "description": entry.description}),
            )
        })
        .collect();
    let doc = json!({
        "locale": "en",
        "fallback": "en",
        "messages": Value::Object(messages),
    });
    serde_json::to_string_pretty(&doc).expect("template serializes") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn catalog_keys_are_unique_and_complete() {
        let mut seen = BTreeSet::new();
        for entry in CATALOG {
            assert!(seen.insert(entry.key), "duplicate key {}", entry.key);
            assert!(!entry.label.is_empty(), "empty label for {}", entry.key);
            assert!(
                entry.description.len() > 20 && entry.description.ends_with('.'),
                "description for {} must be a full sentence: {:?}",
                entry.key,
                entry.description
            );
        }
    }

    #[test]
    fn screenshot_pointer_terms_have_hover_text() {
        // The terms called out as not immediately understandable.
        for (path, label) in [
            ("gamepad.navi.pointer.stick", "Stick"),
            ("gamepad.navi.pointer.deadzone", "Deadzone"),
            ("gamepad.navi.pointer.curve", "Curve"),
            ("gamepad.navi.pointer.speed", "Speed"),
            ("gamepad.navi.pointer.max_step", "Max step"),
            ("gamepad.navi.pointer.invert_x", "Invert X"),
            ("gamepad.navi.pointer.invert_y", "Invert Y"),
        ] {
            let entry = entry_for_path(path).expect(path);
            assert_eq!(entry.label, label, "{path}");
            assert_eq!(hover_for(Some(path), label), Some(entry.description));
        }
    }

    #[test]
    fn dynamic_paths_normalize_to_catalog_keys() {
        assert_eq!(normalize_path("bars.2.output"), "bars.*.output");
        assert_eq!(
            normalize_path("gamepad.navi.layers.monitor.hold"),
            "gamepad.navi.layers.*.hold"
        );
        assert!(entry_for_path("bars.0.scroll_repeat_ms").is_some());
        assert!(entry_for_path("popup.placements.1.margin").is_some());
    }

    #[test]
    fn catalog_covers_field_paths_used_in_studio_sources() {
        // Scan every crate source file so a widget moved into its own module
        // can never silently drop catalog coverage. Locale data is generated
        // from the catalog and i18n.rs holds the catalog itself, so both are
        // skipped.
        fn rust_sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("read studio src dir") {
                let path = entry.expect("read studio src entry").path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|name| name == "locales") {
                        continue;
                    }
                    rust_sources(&path, out);
                } else if path.extension().is_some_and(|ext| ext == "rs")
                    && path.file_name().is_some_and(|name| name != "i18n.rs")
                {
                    out.push(path);
                }
            }
        }
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut paths = Vec::new();
        rust_sources(&src_dir, &mut paths);
        paths.sort();
        assert!(
            paths.len() > 1,
            "expected several studio sources: {paths:?}"
        );
        let src = paths
            .iter()
            .map(|path| std::fs::read_to_string(path).expect("read studio source"))
            .collect::<Vec<_>>()
            .join("\n");
        // Non-field paths that share a config prefix (maps, model indexing).
        const NON_FIELD: &[&str] = &[
            "gamepad.buttons",
            "gamepad.navi.bindings",
            "gamepad.navi.layers",
            "gamepad.navi.layers.",
            "gamepad.navi.layers.workspace.bindings",
            "gamepad.navi.pointer",
            "gamepad.navi.pointer.trigger_points",
            "gamepad.navi.pointer.trigger_deadzone",
            "gamepad.navi.pointer.accel",
            "gamepad.navi.pointer.scroll_accel",
            "popup.placements",
            "gamepad.mode",
            // A layer name from a patch test fixture, not a field.
            "gamepad.navi.layers.workspace",
            "gamepad.navi.layers.one",
            // Path-prefix literals used when building longer paths.
            "gamepad.",
        ];
        let mut missing = Vec::new();
        let mut i = 0;
        let bytes = src.as_bytes();
        while i < bytes.len() {
            if bytes[i] == b'"' {
                let start = i + 1;
                let mut j = start;
                while j < bytes.len() && bytes[j] != b'"' {
                    j += 1;
                }
                let literal = &src[start..j];
                let is_path = literal.contains('.')
                    && !literal.contains(['{', ' ', '/'])
                    && literal.split('.').all(|p| {
                        p.chars()
                            .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit())
                    });
                let fieldish = [
                    "gamepad.",
                    "behavior.",
                    "popup.",
                    "peek.",
                    "animation.",
                    "style.",
                ]
                .iter()
                .any(|prefix| literal.starts_with(prefix))
                    || literal == "theme"
                    || literal == "bars_enabled";
                if is_path && fieldish && !NON_FIELD.contains(&literal) {
                    // Trigger paths are covered concretely, not by format base.
                    if entry_for_path(literal).is_none() {
                        missing.push(literal.to_string());
                    }
                }
                i = j;
            }
            i += 1;
        }
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "field paths missing from i18n catalog: {missing:?}"
        );
    }

    #[test]
    fn descriptions_state_function_not_slider_design_notes() {
        // Owner guidance: tooltips say what a setting does. Tuning notes,
        // "snappy" ranges and design rationale belong in the design process,
        // not in the shipped UI.
        const BANNED: &[&str] = &[
            "slider is tuned",
            "slider is centered",
            "slider keeps",
            "slider covers",
            "tuned for",
            "easy to reach",
            "still being tuned",
            "working principle",
            "design principle",
            "snappy 50",
        ];
        for entry in CATALOG {
            let description = entry.description.to_lowercase();
            for phrase in BANNED {
                assert!(
                    !description.contains(phrase),
                    "{} description contains design-rationale wording: {phrase:?}",
                    entry.key
                );
            }
        }
    }

    #[test]
    fn locales_en_json_matches_catalog() {
        let path = format!("{}/locales/en.json", env!("CARGO_MANIFEST_DIR"));
        let expected = en_template_json();
        if std::env::var_os("UPDATE_LOCALES").is_some() {
            std::fs::create_dir_all(format!("{}/locales", env!("CARGO_MANIFEST_DIR")))
                .expect("create locales dir");
            std::fs::write(&path, &expected).expect("write locales/en.json");
            return;
        }
        let actual = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("read {path}: {error}; regenerate with UPDATE_LOCALES=1 cargo test -p niri-xmb-config-studio i18n")
        });
        assert_eq!(
            actual, expected,
            "locales/en.json is stale; regenerate with UPDATE_LOCALES=1 cargo test -p niri-xmb-config-studio i18n"
        );
    }
}
