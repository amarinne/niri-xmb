//! Buttons page: one controller drawing, one situation switch, and one
//! docked editor below the drawing. Clicking a callout or a painted control
//! opens the dock, where the valid actions for that situation are listed.

use crate::controller::{HINT_OPTIONS, Template, requested_hints};
use crate::focus::{ItemGroup, close_group, open_group, paint_focus_ring};
use crate::live::GamepadLiveView;
use crate::model::{
    defaults, get_path, remove_map_key, set_json_path, set_map_value, template_model,
};
use crate::widgets::{
    Callout, CalloutOutcome, CellMark, CrossCell, CrossGroup, DragAction, DragButton, NumericSpec,
    PickerChoice, Unit, callout_row, chip_button, clear_drag_chip, combo_arrow_step, cross_group,
    drag_chip, numeric_slider_tracked, released_payload, stacked_callout,
};
use crate::{ACCENT, BORDER, OK, StudioApp, TEXT, TEXT_DIM, TEXT_MUTED, i18n, tt};

mod activator;
#[cfg(test)]
mod audit_regression_tests;
mod layer_paint;
use layer_paint::resolved_set_or_base;
mod combo;
mod diff;
mod dock;
mod icons;
mod key_mods;
mod labels;
mod links;
mod nav;
mod page;
pub(crate) mod popup;
pub(crate) mod sources;
mod xhb;
use diff::{DefaultChange, default_changes, reset_bindings_model, revert_change};
use dock::{DockPick, dock_picker};
#[cfg(test)]
use dock::{keyboard_rows, layout_key_actions};
use eframe::egui;
use egui::{Align, ComboBox, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use labels::*;
use niri_xmb::config::{TRIGGER_THRESHOLD_MAX, slider_typical};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Standard gamepad buttons offered by every bindings picker, with the usual
/// Xbox and DualShock labels. Stored values stay evdev names so the TOML also
/// matches the daemon's presets.
pub(crate) const BUTTONS: &[(&str, &str)] = &[
    ("BTN_DPAD_UP", "D-pad Up"),
    ("BTN_DPAD_DOWN", "D-pad Down"),
    ("BTN_DPAD_LEFT", "D-pad Left"),
    ("BTN_DPAD_RIGHT", "D-pad Right"),
    ("BTN_SOUTH", "A / Cross"),
    ("BTN_EAST", "B / Circle"),
    ("BTN_WEST", "X / Square"),
    ("BTN_NORTH", "Y / Triangle"),
    ("BTN_TL", "LB / L1"),
    ("BTN_TR", "RB / R1"),
    ("BTN_TL2", "LT / L2"),
    ("BTN_TR2", "RT / R2"),
    ("BTN_SELECT", "Back / Share"),
    ("BTN_START", "Start / Options"),
    ("BTN_MODE", "Guide / PS"),
    ("BTN_THUMBL", "L3"),
    ("BTN_THUMBR", "R3"),
    ("BTN_TRIGGER_HAPPY1", "Paddle 1"),
    ("BTN_TRIGGER_HAPPY2", "Paddle 2"),
    ("BTN_TRIGGER_HAPPY3", "Paddle 3"),
    ("BTN_TRIGGER_HAPPY4", "Paddle 4"),
];

/// Trigger axes a modset may use. The daemon accepts only these two.
const MODSET_AXES: &[&str] = &["ABS_Z", "ABS_RZ"];

const MOUSE_ACTIONS: &[&str] = &[
    "pointer.left",
    "pointer.right",
    "pointer.middle",
    "pointer.back",
    "pointer.forward",
    "pointer.move-up",
    "pointer.move-down",
    "pointer.move-left",
    "pointer.move-right",
    "pointer.scroll-up",
    "pointer.scroll-down",
    "pointer.scroll-left",
    "pointer.scroll-right",
];

const KEY_ACTIONS: &[&str] = &[
    "key.esc",
    "key.f1",
    "key.f2",
    "key.f3",
    "key.f4",
    "key.f5",
    "key.f6",
    "key.f7",
    "key.f8",
    "key.f9",
    "key.f10",
    "key.f11",
    "key.f12",
    "key.sysrq",
    "key.scrolllock",
    "key.pause",
    "key.grave",
    "key.1",
    "key.2",
    "key.3",
    "key.4",
    "key.5",
    "key.6",
    "key.7",
    "key.8",
    "key.9",
    "key.0",
    "key.minus",
    "key.equal",
    "key.backspace",
    "key.tab",
    "key.q",
    "key.w",
    "key.e",
    "key.r",
    "key.t",
    "key.y",
    "key.u",
    "key.i",
    "key.o",
    "key.p",
    "key.leftbrace",
    "key.rightbrace",
    "key.backslash",
    "key.capslock",
    "key.a",
    "key.s",
    "key.d",
    "key.f",
    "key.g",
    "key.h",
    "key.j",
    "key.k",
    "key.l",
    "key.semicolon",
    "key.apostrophe",
    "key.enter",
    "key.leftshift",
    "key.z",
    "key.x",
    "key.c",
    "key.v",
    "key.b",
    "key.n",
    "key.m",
    "key.comma",
    "key.dot",
    "key.slash",
    "key.rightshift",
    "key.leftctrl",
    "key.leftmeta",
    "key.leftalt",
    "key.space",
    "key.rightalt",
    "key.rightmeta",
    "key.compose",
    "key.rightctrl",
    "key.insert",
    "key.home",
    "key.pageup",
    "key.delete",
    "key.end",
    "key.pagedown",
    "key.up",
    "key.left",
    "key.down",
    "key.right",
    "key.numlock",
    "key.kpslash",
    "key.kpasterisk",
    "key.kpminus",
    "key.kp7",
    "key.kp8",
    "key.kp9",
    "key.kpplus",
    "key.kp4",
    "key.kp5",
    "key.kp6",
    "key.kp1",
    "key.kp2",
    "key.kp3",
    "key.kpenter",
    "key.kp0",
    "key.kpdot",
];

const DESKTOP_ACTIONS: &[&str] = &[
    "niri.focus-workspace-prev",
    "niri.focus-workspace-next",
    "niri.focus-window-prev",
    "niri.focus-window-next",
    "niri.move-window-workspace-prev",
    "niri.move-window-workspace-next",
    "niri.move-column-left",
    "niri.move-column-right",
    "niri.focus-monitor-prev",
    "niri.focus-monitor-next",
    "niri.move-window-monitor-prev",
    "niri.move-window-monitor-next",
    "niri.toggle-overview",
    "niri.close-window",
];

const DESKTOP_GROUPS: &[(&str, &[&str])] = &[
    ("Mouse", MOUSE_ACTIONS),
    ("Keys", KEY_ACTIONS),
    ("Desktop / Niri", DESKTOP_ACTIONS),
    ("Popup", &["xmb.toggle"]),
];

/// The trigger pull at which a held trigger counts as held. The daemon range
/// is 0..=`TRIGGER_THRESHOLD_MAX`; the slider spans the usual tuning range.
const TRIGGER_THRESHOLD_SPEC: NumericSpec<f64> = NumericSpec::new(
    0.0,
    (TRIGGER_THRESHOLD_MAX * 100.0) as f64,
    slider_typical::NAVI_TRIGGER_THRESHOLD,
    1.0,
    Unit::Percent,
);

/// Mirrored callout columns: each holds its trigger, bumper, one cross group,
/// the stick, and the stick click. Shoulders and sticks mirror; Share, PS/Home,
/// and Options sit in the centre strip under the drawing.
const LEFT_SHOULDERS: &[&str] = &["BTN_TL2", "BTN_TL"];
const RIGHT_SHOULDERS: &[&str] = &["BTN_TR2", "BTN_TR"];
/// D-pad and face cells in visual order: up, left, right, down.
const DPAD: [&str; 4] = [
    "BTN_DPAD_UP",
    "BTN_DPAD_LEFT",
    "BTN_DPAD_RIGHT",
    "BTN_DPAD_DOWN",
];
const FACE: [&str; 4] = ["BTN_NORTH", "BTN_WEST", "BTN_EAST", "BTN_SOUTH"];
/// Centre strip under the drawing, left to right.
const CENTRE_STRIP: [&str; 3] = ["BTN_SELECT", "BTN_MODE", "BTN_START"];
const PADDLES: [&str; 4] = [
    "BTN_TRIGGER_HAPPY1",
    "BTN_TRIGGER_HAPPY2",
    "BTN_TRIGGER_HAPPY3",
    "BTN_TRIGGER_HAPPY4",
];

/// The dock below the drawing keeps this height whether or not a control is
/// selected, so selecting or closing a button never moves the page.
pub(crate) const DOCK_HEIGHT: f32 = 324.0;
/// The smallest dock height; a shorter window scrolls the dock contents.
const DOCK_MIN_HEIGHT: f32 = 300.0;
/// Page height below the dock: the gap, the card margin, the card spacing
/// and the section's bottom space.
const PAGE_TAIL: f32 = 50.0;
/// The picker groups size to their chips, so the dock never needs the full
/// page width; cap it to match the controller stage directly above it.
const DOCK_MAX_WIDTH: f32 = 980.0;
/// Above this content width, Layers, Layer details, and utility panels sit in
/// a dedicated left control column beside the controller stage and dock so
/// related controls stay together and opening a panel never pushes the dock.
const SIDEBAR_SPLIT_MIN: f32 = 1320.0;
/// Width of the left control column in the side-by-side workspace. Gives
/// `field_row_tracked` enough room for capped sliders without widening the
/// column when a panel opens.
const SIDEBAR_WIDTH: f32 = 424.0;
/// Horizontal gap between the left control column and the controller workspace.
const SIDEBAR_GAP: f32 = 16.0;
/// Reserved height for the active layer detail block inside the control column,
/// so switching Base and Modsets never shifts the panel toggles below it.
const LAYER_DETAIL_HEIGHT: f32 = 52.0;
/// Height of the visual mouse/keyboard row inside the dock. The desktop
/// groups, one error line, and the inspector fill the rest, so the dock
/// never needs to grow.
const DOCK_VISUAL_HEIGHT: f32 = 128.0;
/// The dock header is one fixed row of fixed slots. None of these widths
/// depend on the selected control, its situation, or its default.
const DOCK_HEADER_HEIGHT: f32 = 24.0;
const DOCK_TITLE_WIDTH: f32 = 156.0;
const DOCK_TITLE_MIN_WIDTH: f32 = 96.0;
const DOCK_SEARCH_MAX_WIDTH: f32 = 200.0;
const DOCK_SEARCH_MIN_WIDTH: f32 = 90.0;
const DOCK_ICON_SIZE: f32 = 24.0;
const DOCK_HEADER_GAP: f32 = 6.0;
const DOCK_ICON_GAP: f32 = 4.0;
const DOCK_CLOSE_WIDTH: f32 = 54.0;
const DOCK_RESET_WIDTH: f32 = 122.0;

/// Fixed positions of the dock header slots inside its row.
struct DockHeaderSlots {
    title: Rect,
    search: Rect,
    trash: Rect,
    refresh: Rect,
    reset: Rect,
    close: Rect,
}

fn dock_header_slots(row: Rect) -> DockHeaderSlots {
    let title_width = (row.width() * 0.16).clamp(DOCK_TITLE_MIN_WIDTH, DOCK_TITLE_WIDTH);
    let title = Rect::from_min_size(row.min, Vec2::new(title_width, row.height()));
    let close = Rect::from_min_size(
        Pos2::new(row.right() - DOCK_CLOSE_WIDTH, row.top()),
        Vec2::new(DOCK_CLOSE_WIDTH, row.height()),
    );
    let search_left = title.right() + DOCK_HEADER_GAP;
    let icons_width = DOCK_ICON_SIZE * 2.0 + DOCK_ICON_GAP;
    let reset_gap = 12.0;
    let search_width = (close.left()
        - DOCK_HEADER_GAP
        - DOCK_RESET_WIDTH
        - reset_gap
        - icons_width
        - DOCK_HEADER_GAP
        - search_left)
        .clamp(DOCK_SEARCH_MIN_WIDTH, DOCK_SEARCH_MAX_WIDTH);
    let search = Rect::from_min_size(
        Pos2::new(search_left, row.top()),
        Vec2::new(search_width, row.height()),
    );
    let trash = Rect::from_min_size(
        Pos2::new(search.right() + DOCK_HEADER_GAP, row.top()),
        Vec2::splat(DOCK_ICON_SIZE),
    );
    let refresh = Rect::from_min_size(
        Pos2::new(trash.right() + DOCK_ICON_GAP, row.top()),
        Vec2::splat(DOCK_ICON_SIZE),
    );
    let reset_left =
        (refresh.right() + reset_gap).min(close.left() - DOCK_HEADER_GAP - DOCK_RESET_WIDTH);
    let reset = Rect::from_min_size(
        Pos2::new(reset_left, row.top()),
        Vec2::new(DOCK_RESET_WIDTH, row.height()),
    );
    DockHeaderSlots {
        title,
        search,
        trash,
        refresh,
        reset,
        close,
    }
}

/// Paint the fixed title slot: a face mark for face buttons, then the one
/// elided line `face · situation`. The slot never grows with the names.
fn paint_dock_title(ui: &Ui, rect: Rect, template: Template, code: &str, situation: &str) {
    let mut left = rect.left() + 2.0;
    let face = matches!(code, "BTN_NORTH" | "BTN_EAST" | "BTN_SOUTH" | "BTN_WEST");
    if face {
        let center = Pos2::new(left + 7.0, rect.center().y);
        face_mark(template, code).paint(ui.painter(), center, 13.0, TEXT);
        left += 19.0;
    }
    // The painted mark already names a face button, so the text never repeats
    // it. Other controls keep their word plus the situation.
    let text = if face {
        situation.to_string()
    } else {
        format!("{} · {situation}", button_face_label(template, code))
    };
    let galley = crate::widgets::elided_galley(
        ui.painter(),
        &text,
        egui::FontId::proportional(11.5),
        TEXT,
        (rect.right() - 2.0 - left).max(1.0),
    );
    ui.painter().galley(
        Pos2::new(left, rect.center().y - galley.size().y * 0.5),
        galley,
        TEXT,
    );
}

/// The fixed search slot: a plain text field, disabled for modset activators
/// whose dock assigns no action.
fn dock_search_field(ui: &mut Ui, rect: Rect, text: &mut String, enabled: bool) -> egui::Response {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
    );
    let response = child.add_enabled(
        enabled,
        egui::TextEdit::singleline(text)
            .hint_text(i18n::label_for_key("ui.buttons.search", "Search Actions"))
            .desired_width(rect.width()),
    );
    crate::focus::mark_local_text(ui, response.id);
    response
}

/// A fixed square icon button: background, painted icon, and the accessible
/// name the focus tree and pad hints read.
struct DockIconButton {
    response: egui::Response,
    /// True only when the button is enabled and was clicked this frame.
    activated: bool,
}

fn dock_icon_button(
    ui: &mut Ui,
    rect: Rect,
    key: &str,
    enabled: bool,
    label: &str,
    icon: fn(&egui::Painter, Rect, egui::Color32),
) -> DockIconButton {
    let response = ui.interact(rect, ui.id().with(("dock-icon", key)), Sense::click());
    let hovered = enabled && response.hovered();
    let fill = if hovered {
        crate::style::WIDGET_HOVERED_BG
    } else {
        crate::style::WIDGET_INACTIVE_BG
    };
    let stroke = if hovered {
        Stroke::new(1.0_f32, ACCENT)
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    ui.painter()
        .rect(rect, 4.0, fill, stroke, StrokeKind::Inside);
    icon(
        &ui.painter_at(rect),
        rect.shrink(5.0),
        if enabled { TEXT } else { TEXT_DIM },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    crate::focus::mark_label(ui, response.id, label);
    DockIconButton {
        activated: enabled && response.clicked(),
        response,
    }
}

/// The one optional panel under the drawing. At most one is open, and the
/// toolbar remembers the choice for the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ButtonsPanel {
    LayerSettings,
    PressTogether,
    Display,
}

impl ButtonsPanel {
    pub(super) const fn title(self) -> &'static str {
        match self {
            Self::LayerSettings => "Modset Settings",
            Self::PressTogether => "Press Together",
            Self::Display => "Display",
        }
    }

    /// Page-rect key of the toolbar toggle, so headless probes can find it.
    pub(super) const fn pick_key(self) -> &'static str {
        match self {
            Self::LayerSettings => "modset:settings",
            Self::PressTogether => "modset:press-together",
            Self::Display => "display",
        }
    }
}

/// The toolbar keeps one height whatever panel is open.
const TOOLBAR_HEIGHT: f32 = 30.0;
/// Below this page width the toolbar wraps the panel toggles onto a second
/// row. Six modset chips plus the toggles need about 960 points at the
/// 1920-point baseline; 1000 leaves the row a gap instead of an overlap.
const TOOLBAR_WIDE_MIN: f32 = 1000.0;

/// The situation the callouts and picker show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Situation {
    #[default]
    Desktop,
    Set(usize),
}

impl Situation {
    fn label(&self, template: Template, model: &Value) -> String {
        match self {
            Self::Desktop => "Base".to_string(),
            Self::Set(set) => xhb::set_label(template, model, *set),
        }
    }

    fn binding_table_path(&self) -> String {
        match self {
            Self::Desktop => "gamepad.navi.bindings".to_string(),
            Self::Set(set) => format!("gamepad.navi.modset.{set}.bindings"),
        }
    }

    /// The same table path relative to the `[gamepad]` table.
    fn gamepad_table_path(&self) -> String {
        match self {
            Self::Desktop => "navi.bindings".to_string(),
            Self::Set(set) => format!("navi.modset.{set}.bindings"),
        }
    }

    fn binding_path(&self, code: &str) -> String {
        match self {
            Self::Desktop => format!("gamepad.navi.bindings.{code}"),
            Self::Set(set) => format!("gamepad.navi.modset.{set}.bindings.{code}"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ComboKind {
    Open,
    Toggle,
}

impl ComboKind {
    fn label(self) -> &'static str {
        match self {
            Self::Open => "Open Popup",
            Self::Toggle => "Game / Desktop",
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Open => "gamepad.open_combo",
            Self::Toggle => "gamepad.mode.toggle",
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Open => Self::Toggle,
            Self::Toggle => Self::Open,
        }
    }
}

/// What the dock currently edits. Both editors use the same reserved box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DockTarget {
    Button { code: String, situation: Situation },
    Combo(ComboKind),
}

/// Page-local state: the selected situation, the dock target, and the cached
/// defaults diff.
#[derive(Default)]
pub(crate) struct PageState {
    pub(crate) situation: Situation,
    pub(crate) dock: Option<DockTarget>,
    pub(crate) search: String,
    /// The open settings panel, remembered for this session.
    pub(crate) panel: Option<ButtonsPanel>,
    /// Draw the link lines. Loaded from the studio preferences on the first
    /// frame; `lines_loaded` keeps a headless render from being overwritten.
    pub(crate) show_lines: bool,
    pub(crate) lines_loaded: bool,
    /// Rect of every situation tab in the last frame, for the link lines.
    tab_rects: Vec<(Situation, Rect)>,
    /// Top of the scrolling page content, so the dock can take exactly the
    /// height the window has left and the page never scrolls.
    pub(crate) page_origin: f32,
    /// Action picked with a plain click in the dock: it is only highlighted,
    /// and its users are listed. Nothing is bound by a plain click.
    explored: Option<String>,
    changes_revision: u64,
    changes_template: Option<Template>,
    changes: Vec<DefaultChange>,
    /// Rect of the dock search box in the last frame, for headless probes.
    search_rect: Option<Rect>,
    /// Clickable callouts in draw order with their rects, rebuilt every
    /// frame; the D6 engine focuses and rings them by index. Journeys read
    /// it to find a button's callout index without hard-coding layout.
    pub(crate) callout_rects: Vec<(String, Rect)>,
    /// Reset pills on changed callouts, in draw order. They follow the
    /// callouts in the tree so pad focus can reach a Reset for the shown
    /// situation.
    /// Callout code clicked this frame, resolved to a focus index once the
    /// order above is complete.
    callout_clicked: Option<String>,
    /// Dock items in draw order with their rects, rebuilt every focus pass;
    /// Enter assigns by index without needing the draw context.
    dock_items: Vec<(String, Rect)>,
    /// Explored action already synced to the engine, so arrows never fight a
    /// click that happened frames ago.
    explored_synced: Option<String>,
    delete_layer: Option<usize>,
    /// Delete was just pressed: the confirmation rings its safe choice.
    row_focus_pending: bool,
    /// Modifiers lit on the dock keyboard, in stored order, and the control
    /// they were last synced to.
    key_mods: Vec<&'static str>,
    key_mods_for: Option<(String, Situation)>,
    /// The combo dock's First/Second draft. Frame-locals would rebuild it
    /// from the model every frame and eat picks before Apply runs.
    combo_draft: Option<ComboDraft>,
    /// Right-clicked callout: the code and its row rect. The floating trash
    /// button clears that binding; it never takes layout space.
    pub(crate) trash_overlay: Option<(String, Rect)>,
    /// Rect of the floating trash button in the last frame.
    pub(crate) trash_rect: Option<Rect>,
    /// Stick whose Pointer/Scroll menu is open (`true` is the left stick).
    pub(crate) stick_menu: Option<bool>,
    /// Rect of the open stick menu in the last frame.
    stick_menu_rect: Option<Rect>,
    /// True right after keyboard/pad opens `stick_menu` so focus lands inside it.
    stick_menu_focus_pending: bool,
    /// `StudioApp::ui_epoch` when an anchored overlay (`stick_menu` / `trash_overlay`) opened.
    pub(crate) overlay_epoch: Option<u64>,
}

/// First/Second draft for one combo dock target.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ComboDraft {
    kind: ComboKind,
    first: String,
    second: String,
}

impl PageState {
    /// Open the dock for a button without scrolling. Used by tests and the
    /// headless render, which cannot click.
    pub(crate) fn open_dock_code(&mut self, code: &str, target: Situation) {
        self.dock = Some(DockTarget::Button {
            code: code.to_string(),
            situation: target,
        });
        self.search.clear();
        self.explored = None;
    }

    /// Move an open dock to the button a drop just edited. The situation and
    /// the search text stay as they are, so the dock keeps the same view.
    pub(crate) fn retarget_dock(&mut self, code: &str, situation: &Situation) {
        self.dock = Some(DockTarget::Button {
            code: code.to_string(),
            situation: situation.clone(),
        });
    }

    /// Open the combo editor dock from `"open"` or `"toggle"`.
    pub(crate) fn open_dock_combo(&mut self, kind: &str) {
        let kind = match kind {
            "toggle" => ComboKind::Toggle,
            _ => ComboKind::Open,
        };
        self.dock = Some(DockTarget::Combo(kind));
        self.search.clear();
    }

    #[cfg(test)]
    pub(crate) fn open_panel(&mut self, panel: ButtonsPanel) {
        self.panel = Some(panel);
    }

    /// Click a toolbar toggle: opening a panel closes the other one.
    fn toggle_panel(&mut self, panel: ButtonsPanel) {
        self.panel = (self.panel != Some(panel)).then_some(panel);
    }

    pub(crate) fn close_dock(&mut self) {
        self.dock = None;
        self.combo_draft = None;
        self.key_mods_for = None;
        self.search.clear();
        self.explored = None;
    }

    pub(crate) fn close_overlays(&mut self) {
        self.close_trash();
        self.stick_menu = None;
        self.stick_menu_rect = None;
        self.stick_menu_focus_pending = false;
        self.overlay_epoch = None;
    }

    /// Show the floating trash button beside a callout.
    pub(crate) fn open_trash(&mut self, code: &str, anchor: Rect) {
        self.trash_overlay = Some((code.to_string(), anchor));
        self.trash_rect = None;
    }

    pub(crate) fn close_trash(&mut self) {
        self.trash_overlay = None;
        self.trash_rect = None;
    }

    pub(crate) fn dock_target(&self) -> Option<&DockTarget> {
        self.dock.as_ref()
    }

    fn refresh_changes(&mut self, template: Template, revision: u64, model: &Value) {
        if self.changes_revision == revision && self.changes_template == Some(template) {
            return;
        }
        self.changes = default_changes(template, model);
        self.changes_revision = revision;
        self.changes_template = Some(template);
    }
}

/// Rects recorded during the last Buttons frame, for the no-shift check. All
/// coordinates are screen coordinates, so the test must keep the scroll offset
/// constant.
#[derive(Clone, Debug, Default)]
pub(crate) struct PageRects {
    pub dock: Option<Rect>,
    /// The Layers/toggle row above the drawing.
    pub toolbar: Option<Rect>,
    /// The controller drawing block.
    pub drawing: Option<Rect>,
    /// The open settings panel below the drawing.
    pub panel: Option<Rect>,
    /// Page height above the dock and the viewport height, as last measured.
    pub fit: Option<(f32, f32)>,
    /// Content height and visible height of the dock's own scroll area.
    pub dock_scroll: Option<(f32, f32)>,
    pub callouts: Vec<(String, Rect)>,
    pub picks: Vec<(String, Rect)>,
    /// Accessible names for picks that are painted icons instead of text.
    pub pick_labels: Vec<(String, String)>,
    /// Cross-cell response ids, so a probe can prove a cell opens no tooltip.
    pub cell_ids: Vec<(String, egui::Id)>,
}

const PAGE_RECTS_KEY: &str = "niri-xmb-studio-buttons-page-rects";

/// Review renders can scroll the open dock to the Desktop / Niri groups; the
/// preference is test-only and never affects the running studio.
#[cfg(test)]
const DOCK_DESKTOP_SCROLL_KEY: &str = "niri-xmb-studio-dock-desktop-scroll";

/// Focusable dock items in draw order: the header's Nothing and Default plus
/// every pickable action. Static titles, header chrome, and container rects
/// stay out so keyboard/pad confirm can never write a non-action key.
fn dock_focus_items(rects: &PageRects) -> Vec<(&str, Rect)> {
    rects
        .picks
        .iter()
        .filter_map(|(name, rect)| name.strip_prefix("dock:").map(|key| (key, *rect)))
        .filter(|(key, _)| !matches!(*key, "title" | "search" | "reset" | "close"))
        .collect()
}

#[cfg(test)]
pub(crate) fn request_dock_desktop_scroll(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::new(DOCK_DESKTOP_SCROLL_KEY), true);
    });
}

fn begin_page_rects(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::new(PAGE_RECTS_KEY), PageRects::default());
    });
}

fn record_callout_rect(ctx: &egui::Context, name: &str, rect: Rect) {
    ctx.data_mut(|data| {
        let mut rects = data
            .get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY))
            .unwrap_or_default();
        rects.callouts.push((name.to_string(), rect));
        data.insert_temp(egui::Id::new(PAGE_RECTS_KEY), rects);
    });
}

/// Picker items are page-local dock chips, not controller callouts, so they
/// stay out of the no-shift comparison.
fn record_pick_rect(ctx: &egui::Context, name: &str, rect: Rect) {
    ctx.data_mut(|data| {
        let mut rects = data
            .get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY))
            .unwrap_or_default();
        rects.picks.push((name.to_string(), rect));
        data.insert_temp(egui::Id::new(PAGE_RECTS_KEY), rects);
    });
}

/// Record the words a painted icon button stands for, so the focus tree and
/// pad hints read a name instead of the icon key.
fn record_cell_id(ctx: &egui::Context, code: &str, id: egui::Id) {
    ctx.data_mut(|data| {
        let mut rects = data
            .get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY))
            .unwrap_or_default();
        rects.cell_ids.push((code.to_string(), id));
        data.insert_temp(egui::Id::new(PAGE_RECTS_KEY), rects);
    });
}

fn record_pick_label(ctx: &egui::Context, name: &str, label: &str) {
    ctx.data_mut(|data| {
        let mut rects = data
            .get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY))
            .unwrap_or_default();
        rects
            .pick_labels
            .push((name.to_string(), label.to_string()));
        data.insert_temp(egui::Id::new(PAGE_RECTS_KEY), rects);
    });
}

fn record_toolbar_rect(ctx: &egui::Context, rect: Rect) {
    ctx.data_mut(|data| {
        let mut rects = data
            .get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY))
            .unwrap_or_default();
        rects.toolbar = Some(rect);
        data.insert_temp(egui::Id::new(PAGE_RECTS_KEY), rects);
    });
}

fn record_drawing_rect(ctx: &egui::Context, rect: Rect) {
    ctx.data_mut(|data| {
        let mut rects = data
            .get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY))
            .unwrap_or_default();
        rects.drawing = Some(rect);
        data.insert_temp(egui::Id::new(PAGE_RECTS_KEY), rects);
    });
}

fn record_panel_rect(ctx: &egui::Context, rect: Rect) {
    ctx.data_mut(|data| {
        let mut rects = data
            .get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY))
            .unwrap_or_default();
        rects.panel = Some(rect);
        data.insert_temp(egui::Id::new(PAGE_RECTS_KEY), rects);
    });
}

fn record_fit(ctx: &egui::Context, above_dock: f32, viewport: f32) {
    ctx.data_mut(|data| {
        let mut rects = data
            .get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY))
            .unwrap_or_default();
        rects.fit = Some((above_dock, viewport));
        data.insert_temp(egui::Id::new(PAGE_RECTS_KEY), rects);
    });
}

fn record_dock_scroll(ctx: &egui::Context, content: f32, visible: f32) {
    ctx.data_mut(|data| {
        let mut rects = data
            .get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY))
            .unwrap_or_default();
        rects.dock_scroll = Some((content, visible));
        data.insert_temp(egui::Id::new(PAGE_RECTS_KEY), rects);
    });
}

fn record_dock_rect(ctx: &egui::Context, rect: Rect) {
    ctx.data_mut(|data| {
        let mut rects = data
            .get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY))
            .unwrap_or_default();
        rects.dock = Some(rect);
        data.insert_temp(egui::Id::new(PAGE_RECTS_KEY), rects);
    });
}

/// Recorded page rects. The D6 dock focus pass reads the pick order from
/// here every frame; headless probes read it for assertions and scrolling.
pub(crate) fn page_rects(ctx: &egui::Context) -> PageRects {
    ctx.data(|data| data.get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY)))
        .unwrap_or_default()
}

/// egui temp-data key for the callout under the pointer, so the drawing rings
/// the same button. The drawing is painted before the callout rows, so it
/// reads the value collected on the previous frame.
const HOVER_CODE_KEY: &str = "niri-xmb-studio-binding-hover-code";
const HOVER_PREV_KEY: &str = "niri-xmb-studio-binding-hover-prev";

/// Rotate the collected hover into the previous-frame slot and start a new
/// collection. A frame with no hovered callout leaves the next drawing empty
/// instead of keeping a stale ring.
pub(super) fn begin_hover_frame(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        let current = data.remove_temp::<String>(egui::Id::new(HOVER_CODE_KEY));
        match current {
            Some(code) => {
                data.insert_temp(egui::Id::new(HOVER_PREV_KEY), code);
            }
            None => {
                data.remove::<String>(egui::Id::new(HOVER_PREV_KEY));
            }
        }
    });
}

pub(super) fn set_hover_code(ctx: &egui::Context, code: &str) {
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::new(HOVER_CODE_KEY), code.to_string());
    });
}

#[cfg(test)]
pub(super) fn clear_hover_code(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.remove_temp::<String>(egui::Id::new(HOVER_CODE_KEY));
        data.remove_temp::<String>(egui::Id::new(HOVER_PREV_KEY));
    });
}

pub(super) fn hovered_code(ctx: &egui::Context) -> Option<String> {
    ctx.data(|data| data.get_temp::<String>(egui::Id::new(HOVER_PREV_KEY)))
}

/// Menu of every standard button, including ones already bound elsewhere.
/// `disabled` entries are hidden because picking them would make the combo
/// equal the other combo, which the daemon rejects.
/// The face label printed on the controller for a button code in the selected
/// layout. Custom codes return `?`; the raw code stays in the tooltip.
fn button_face_label(template: Template, code: &str) -> &'static str {
    match (template, code) {
        // PlayStation names (UX-R-053); the painted faces match them.
        (Template::Ds4, "BTN_SOUTH") => "Cross",
        (Template::Ds4, "BTN_EAST") => "Circle",
        (Template::Ds4, "BTN_WEST") => "Square",
        (Template::Ds4, "BTN_NORTH") => "Triangle",
        (Template::Ds4, "BTN_TL") => "L1",
        (Template::Ds4, "BTN_TR") => "R1",
        (Template::Ds4, "BTN_TL2") => "L2",
        (Template::Ds4, "BTN_TR2") => "R2",
        (Template::Ds4, "BTN_SELECT") => "Share",
        (Template::Ds4, "BTN_START") => "Options",
        (Template::Ds4, "BTN_MODE") => "PS",
        (Template::Switch, "BTN_SOUTH") => "B",
        (Template::Switch, "BTN_EAST") => "A",
        (Template::Switch, "BTN_WEST") => "Y",
        (Template::Switch, "BTN_NORTH") => "X",
        (Template::Switch, "BTN_TL") => "L",
        (Template::Switch, "BTN_TR") => "R",
        (Template::Switch, "BTN_TL2") => "ZL",
        (Template::Switch, "BTN_TR2") => "ZR",
        (Template::Switch, "BTN_SELECT") => "-",
        (Template::Switch, "BTN_START") => "+",
        (Template::Switch, "BTN_MODE") => "Home",
        (_, "BTN_SOUTH") => "A",
        (_, "BTN_EAST") => "B",
        (_, "BTN_WEST") => "X",
        (_, "BTN_NORTH") => "Y",
        (_, "BTN_TL") => "LB",
        (_, "BTN_TR") => "RB",
        (_, "BTN_TL2") => "LT",
        (_, "BTN_TR2") => "RT",
        (_, "BTN_SELECT") => "Select",
        (_, "BTN_START") => "Start",
        (_, "BTN_MODE") => "Guide",
        (_, "BTN_DPAD_UP") => "D-pad Up",
        (_, "BTN_DPAD_DOWN") => "D-pad Down",
        (_, "BTN_DPAD_LEFT") => "D-pad Left",
        (_, "BTN_DPAD_RIGHT") => "D-pad Right",
        (_, "BTN_THUMBL") => "L3",
        (_, "BTN_THUMBR") => "R3",
        (_, "BTN_TRIGGER_HAPPY1") => "P1",
        (_, "BTN_TRIGGER_HAPPY2") => "P2",
        (_, "BTN_TRIGGER_HAPPY3") => "P3",
        (_, "BTN_TRIGGER_HAPPY4") => "P4",
        _ => "?",
    }
}

/// The printed shape name, for tooltips only.
pub(crate) fn button_full_name(template: Template, code: &str) -> &'static str {
    match (template, code) {
        (Template::Ds4, "BTN_NORTH") => "Triangle",
        (Template::Ds4, "BTN_EAST") => "Circle",
        (Template::Ds4, "BTN_SOUTH") => "Cross",
        (Template::Ds4, "BTN_WEST") => "Square",
        _ => button_face_label(template, code),
    }
}

/// The label on the ghost while a button callout is dragged. One name only:
/// the layout already tells the shape apart, and the ghost never repeats it.
pub(crate) fn binding_drag_label(template: Template, code: &str) -> String {
    button_full_name(template, code).to_string()
}

/// Painted face mark for one button in the selected layout. DualShock uses
/// vector shapes because the studio font has no △ ○ ✕ □ glyphs; the other
/// layouts print their letters.
pub(crate) fn face_mark(template: Template, code: &str) -> CellMark {
    match (template, code) {
        (Template::Ds4, "BTN_NORTH") => CellMark::Triangle,
        (Template::Ds4, "BTN_EAST") => CellMark::Circle,
        (Template::Ds4, "BTN_SOUTH") => CellMark::Cross,
        (Template::Ds4, "BTN_WEST") => CellMark::Square,
        (Template::Switch, "BTN_NORTH") => CellMark::Letter("X"),
        (Template::Switch, "BTN_WEST") => CellMark::Letter("Y"),
        (Template::Switch, "BTN_EAST") => CellMark::Letter("A"),
        (Template::Switch, "BTN_SOUTH") => CellMark::Letter("B"),
        (_, "BTN_NORTH") => CellMark::Letter("Y"),
        (_, "BTN_WEST") => CellMark::Letter("X"),
        (_, "BTN_EAST") => CellMark::Letter("B"),
        (_, "BTN_SOUTH") => CellMark::Letter("A"),
        _ => CellMark::Letter("?"),
    }
}

fn codes(value: &Value) -> BTreeSet<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The pedal input a control feeds: the analog axis for a trigger, the
/// button's own code for any other control (the daemon reads it as 0/1).
pub(crate) fn pedal_input_for(code: &str) -> &str {
    match code {
        "BTN_TL2" => "ABS_Z",
        "BTN_TR2" => "ABS_RZ",
        other => other,
    }
}

const PEDAL_KEYS: [(&str, &str); 2] = [("decel_axis", "Decel"), ("accel_axis", "Accel")];

/// The control's speed-pedal role when the pointer config drives speed from it.
pub(crate) fn pedal_role(model: &Value, code: &str) -> Option<&'static str> {
    let pointer = &model["gamepad"]["navi"]["pointer"];
    let input = pedal_input_for(code);
    PEDAL_KEYS.iter().find_map(|(key, role)| {
        let stored = pointer[*key].as_str()?;
        (pedal_input_for(stored) == input).then_some(*role)
    })
}

/// The control that currently holds a pedal role (`decel_axis` or `accel_axis`).
pub(crate) fn pedal_control(model: &Value, key: &str) -> String {
    let stored = model["gamepad"]["navi"]["pointer"][key]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| match key {
            "decel_axis" => defaults::decel_axis(),
            _ => defaults::accel_axis(),
        });
    match stored.as_str() {
        "ABS_Z" => "BTN_TL2".to_string(),
        "ABS_RZ" => "BTN_TR2".to_string(),
        _ => stored,
    }
}

/// Give `code` the pedal role `key`. A pedal always names an input and the two
/// must differ, so a control that held the other role swaps with this one.
pub(crate) fn assign_pedal(model: &mut Value, code: &str, key: &str) {
    let other_key = if key == "decel_axis" {
        "accel_axis"
    } else {
        "decel_axis"
    };
    let input = pedal_input_for(code).to_string();
    let previous = pedal_control(model, key);
    if pedal_input_for(&pedal_control(model, other_key)) == input {
        set_json_path(
            model,
            &format!("gamepad.navi.pointer.{other_key}"),
            Value::String(pedal_input_for(&previous).to_string()),
        );
    }
    set_json_path(
        model,
        &format!("gamepad.navi.pointer.{key}"),
        Value::String(input),
    );
}

fn button_numeric_code(name: &str) -> Option<u16> {
    niri_xmb::config::gamepad_button_code(name)
        .ok()
        .or_else(|| niri_xmb::config::gamepad_button_code(&name.to_ascii_uppercase()).ok())
}

fn same_button_identity(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (button_numeric_code(a), button_numeric_code(b)) {
        (Some(lhs), Some(rhs)) => lhs == rhs,
        _ => false,
    }
}

fn canonical_button_key(code: &str) -> &str {
    let Some(target) = button_numeric_code(code) else {
        return code;
    };
    BUTTONS
        .iter()
        .find_map(|(canonical, _)| {
            (button_numeric_code(canonical) == Some(target)).then_some(*canonical)
        })
        .unwrap_or(code)
}

fn resolve_map_key<'a>(map: &'a serde_json::Map<String, Value>, code: &str) -> Option<&'a str> {
    if let Some((key, _)) = map.get_key_value(code) {
        return Some(key.as_str());
    }
    let target = button_numeric_code(code)?;
    map.keys()
        .find(|key| button_numeric_code(key) == Some(target))
        .map(String::as_str)
}

fn remove_matching_map_keys(model: &mut Value, path: &str, code: &str) {
    let to_remove: Vec<String> = get_path(model, path)
        .and_then(Value::as_object)
        .map(|map| {
            map.keys()
                .filter(|key| same_button_identity(key, code))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    for key in to_remove {
        remove_map_key(model, path, &key);
    }
}

fn current_action(model: &Value, situation: &Situation, code: &str) -> Option<String> {
    let table = get_path(&model["gamepad"], &situation.gamepad_table_path())?.as_object()?;
    let key = resolve_map_key(table, code)?;
    table.get(key).and_then(Value::as_str).map(str::to_string)
}

fn default_action_for(model: &Value, situation: &Situation, code: &str) -> Option<String> {
    let canonical = canonical_button_key(code);
    if let Situation::Set(index) = situation {
        return xhb::default_set_action(model, *index, canonical);
    }
    default_action(situation, canonical)
}

fn default_action(situation: &Situation, code: &str) -> Option<String> {
    if matches!(situation, Situation::Set(_)) {
        return None;
    }
    let table = get_path(
        &template_model()["gamepad"],
        &situation.gamepad_table_path(),
    )?
    .as_object()?;
    let key = resolve_map_key(table, code)?;
    table.get(key).and_then(Value::as_str).map(str::to_string)
}

fn modset_count(model: &Value) -> usize {
    model["gamepad"]["navi"]["modset"]
        .as_array()
        .map_or(0, Vec::len)
}

fn visible_situations(model: &Value) -> Vec<Situation> {
    let mut situations = vec![Situation::Desktop];
    situations.extend((0..modset_count(model)).map(Situation::Set));
    situations
}

fn member_of(model: &Value, path: &str, code: &str) -> bool {
    codes(get_path(&model["gamepad"], path).unwrap_or(&Value::Null))
        .iter()
        .any(|entry| same_button_identity(entry, code))
}

/// Trigger buttons and their axis share one physical control: a modset may name
/// either the button code or `ABS_Z`/`ABS_RZ`, and both callouts must agree.
fn input_aliases(code: &str) -> (&str, Option<&str>) {
    match code {
        "BTN_TL2" => ("BTN_TL2", Some("ABS_Z")),
        "BTN_TR2" => ("BTN_TR2", Some("ABS_RZ")),
        "ABS_Z" => ("ABS_Z", Some("BTN_TL2")),
        "ABS_RZ" => ("ABS_RZ", Some("BTN_TR2")),
        other => (other, None),
    }
}

/// Everything that differs from `Config::default()`: each situation cell, each
/// modset, and each press-together combo.
/// The combo array inside a `[gamepad]` value.
fn combo_value(gamepad: &Value, kind: ComboKind) -> &Value {
    let path = kind.path().trim_start_matches("gamepad.");
    get_path(gamepad, path).unwrap_or(&Value::Null)
}

fn combo_names(template: Template, codes: &BTreeSet<String>) -> String {
    if codes.is_empty() {
        return "Not Set".to_string();
    }
    codes
        .iter()
        .map(|code| combo_face_label(template, code).to_string())
        .collect::<Vec<_>>()
        .join(" + ")
}

/// One callout's display state, derived from the model without any UI work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CalloutView {
    pub code: String,
    pub face: String,
    pub main: String,
    /// Resolved raw action id, kept unformatted so compact cells can apply
    /// their short labels exactly once.
    pub raw: Option<String>,
    pub detail: String,
    pub badge: Option<String>,
    pub dimmed: bool,
    pub accent: bool,
    pub tooltip: String,
}

pub(crate) fn callout_view(
    template: Template,
    model: &Value,
    situation: &Situation,
    code: &str,
) -> CalloutView {
    let face = button_face_label(template, code).to_string();
    let now = current_action(model, situation, code);
    let mut view = CalloutView {
        code: code.to_string(),
        face: face.clone(),
        main: now.as_deref().map_or_else(|| "—".to_string(), action_label),
        raw: now.clone(),
        detail: String::new(),
        badge: None,
        dimmed: now.is_none(),
        accent: false,
        tooltip: String::new(),
    };
    match situation {
        Situation::Desktop => {
            if now.is_none()
                && let Some(role) = pedal_role(model, code)
            {
                view.main = role.to_string();
                view.dimmed = false;
            }
            // The pages a modifier opens are named by the row's modifier tag.
            let mut detail = Vec::new();
            let mut combos = Vec::new();
            if member_of(model, "open_combo", code) {
                combos.push("Open Combo");
            }
            if member_of(model, "mode.toggle", code) {
                combos.push("Mode Toggle");
            }
            if !combos.is_empty() {
                detail.push(format!("Tap · {}", combos.join(" + ")));
            }
            view.detail = detail.join(" · ");
        }
        Situation::Set(set) => {
            xhb::set_callout(&mut view, template, model, *set, code);
            view.raw = resolved_set_action(model, *set, code);
        }
    }
    // A modset key reads as its modset in every layer: lit in Base and in
    // its own layer, dimmed in the others.
    if let Some(set) = activator::modset_key(model, code) {
        view.main = xhb::hold_target(model, set);
        view.raw = Some(activator::modset_action(set));
        view.accent = true;
        // Lit where it is held: Base, its own layer, and its chords' layers.
        view.dimmed = matches!(
            situation,
            Situation::Set(shown) if !xhb::selected_activator(model, *shown, code)
        );
        view.tooltip.clear();
        match situation {
            // A layer it holds keeps the Activator badge from `set_callout`.
            Situation::Set(shown) if xhb::selected_activator(model, *shown, code) => {
                view.detail = xhb::activation_badge(model, *shown);
            }
            _ => {
                view.badge = None;
                view.detail = pedal_role(model, code).unwrap_or_default().to_string();
            }
        }
    }
    view
}

/// One cell of a cross group after the model is resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CrossCellView {
    pub code: &'static str,
    pub action: String,
    pub dimmed: bool,
}

/// A cross group's derived state: the four cells in visual order (up, left,
/// right, down) and the summary line when they form a known set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CrossView {
    pub summary: String,
    pub cells: Vec<CrossCellView>,
}

fn cross_cell(
    template: Template,
    model: &Value,
    situation: &Situation,
    code: &'static str,
) -> CrossCellView {
    let view = callout_view(template, model, situation, code);
    CrossCellView {
        code,
        action: view
            .raw
            .as_deref()
            .map_or_else(|| view.main.clone(), action_cell_label),
        dimmed: view.dimmed,
    }
}

/// Build the four cells of a cross and the shared dimming rule.
fn cross_view(
    template: Template,
    model: &Value,
    situation: &Situation,
    codes: [&'static str; 4],
    summary: String,
) -> CrossView {
    let cells = codes
        .into_iter()
        .map(|code| cross_cell(template, model, situation, code))
        .collect::<Vec<_>>();
    CrossView { summary, cells }
}

/// The D-pad group: four directions plus one summary line when the four form
/// a known set (arrow keys, monitor focus, workspace, …).
pub(crate) fn dpad_view(template: Template, model: &Value, situation: &Situation) -> CrossView {
    let actions = DPAD.map(|code| callout_view(template, model, situation, code).main.clone());
    let summary = dpad_summary(&actions);
    cross_view(template, model, situation, DPAD, summary)
}

/// The face group: same cross geometry as the D-pad, on the opposite side.
pub(crate) fn face_view(template: Template, model: &Value, situation: &Situation) -> CrossView {
    cross_view(template, model, situation, FACE, String::new())
}

fn dpad_summary(actions: &[String]) -> String {
    if actions.iter().all(|action| action == "—") {
        return "—".to_string();
    }
    if actions
        .iter()
        .zip(["Up", "Left", "Right", "Down"])
        .all(|(action, arrow)| action == arrow)
    {
        return "Arrow Keys".to_string();
    }
    let workspace = [
        "Previous Window",
        "Previous Workspace",
        "Next Workspace",
        "Next Window",
    ];
    if actions
        .iter()
        .zip(workspace)
        .all(|(action, expected)| action == expected)
    {
        return "Workspace Left / Right · Window Up / Down".to_string();
    }
    let window = [
        "Column Left",
        "Move Window to Previous Workspace",
        "Move Window to Next Workspace",
        "Column Right",
    ];
    if actions
        .iter()
        .zip(window)
        .all(|(action, expected)| action == expected)
    {
        return "Column Up / Down · Window to Workspace Left / Right".to_string();
    }
    let monitor = [
        "Move Window to Previous Monitor",
        "Previous Monitor",
        "Next Monitor",
        "Move Window to Next Monitor",
    ];
    if actions
        .iter()
        .zip(monitor)
        .all(|(action, expected)| action == expected)
    {
        return "Move Window Up / Down · Focus Monitor Left / Right".to_string();
    }
    String::new()
}

/// The action list the dock offers for a situation.
pub(crate) fn picker_groups(
    _situation: &Situation,
) -> &'static [(&'static str, &'static [&'static str])] {
    DESKTOP_GROUPS
}

/// The dock's action columns: the same valid actions as the picker, labelled
/// for compact cells.
pub(crate) fn dock_columns(
    situation: &Situation,
) -> Vec<(&'static str, Vec<(&'static str, String)>)> {
    picker_groups(situation)
        .iter()
        .map(|(title, items)| {
            (
                *title,
                items
                    .iter()
                    .map(|action| (*action, action_cell_label(action)))
                    .collect(),
            )
        })
        .collect()
}

/// Normalized button set keyed by evdev code when parseable, falling back to
/// raw string so aliases like `BTN_A`/`BTN_SOUTH` and `0x13a`/`BTN_SELECT`
/// compare equal.
fn button_identity_set<S: AsRef<str>>(
    inputs: impl IntoIterator<Item = S>,
) -> BTreeSet<Result<u16, String>> {
    inputs
        .into_iter()
        .map(|entry| {
            let text = entry.as_ref();
            button_numeric_code(text).ok_or_else(|| text.to_string())
        })
        .collect()
}

/// The daemon's own error for a combo draft, shown under the Second field.
pub(crate) fn combo_draft_error(
    first: &str,
    second: &str,
    other: &BTreeSet<String>,
) -> Option<String> {
    if first.is_empty() || second.is_empty() || same_button_identity(first, second) {
        return Some("Choose two different buttons".to_string());
    }
    if button_identity_set([first, second]) == button_identity_set(other) {
        return Some("Game / Desktop must differ from Open Popup".to_string());
    }
    None
}

/// Two-button seed for a press-together combo that differs from the other one.
fn seed_combo(kind: ComboKind, model: &Value) -> Option<Vec<String>> {
    let other = button_identity_set(codes(combo_value(&model["gamepad"], kind.other())));
    let pairs = [
        ["BTN_SELECT", "BTN_START"],
        ["BTN_MODE", "BTN_START"],
        ["BTN_SELECT", "BTN_MODE"],
        ["BTN_TL", "BTN_TR"],
        ["BTN_TL", "BTN_START"],
    ];
    for pair in pairs {
        if button_identity_set(pair) != other {
            return Some(pair.iter().map(|code| (*code).to_string()).collect());
        }
    }
    None
}

fn set_or_remove(model: &mut Value, path: &str, code: &str, action: Option<&str>) {
    remove_matching_map_keys(model, path, code);
    if let Some(action) = action {
        set_map_value(model, path, canonical_button_key(code), action);
    }
}

/// Write the picker result into the model. A callout click plus one picker
/// click is the complete edit, so this is the only place that resolves a
/// situation to its TOML table.
fn apply_picker_choice(model: &mut Value, situation: &Situation, code: &str, choice: PickerChoice) {
    // A modset key holds its modset and nothing else, in every layer.
    if activator::modset_key(model, code).is_some() {
        return;
    }
    let table = situation.binding_table_path();
    match choice {
        PickerChoice::Nothing => set_or_remove(model, &table, code, None),
        PickerChoice::Action(action) => set_or_remove(model, &table, code, Some(&action)),
        PickerChoice::Default => {
            let action = default_action_for(model, situation, code);
            set_or_remove(model, &table, code, action.as_deref());
        }
    }
}

/// Swap the assignments of two buttons in the shown situation. Both writes
/// land in one frame, so history records one undo step. Modset activators are
/// not assignments in a layer and are left out.
fn swap_bindings(model: &mut Value, situation: &Situation, from: &str, to: &str) -> bool {
    if same_button_identity(from, to) || from.is_empty() || to.is_empty() {
        return false;
    }
    if activator::modset_key(model, from).is_some() || activator::modset_key(model, to).is_some() {
        return false;
    }
    let action = |code: &str| match situation {
        Situation::Desktop => current_action(model, situation, code),
        Situation::Set(set) => resolved_set_action(model, *set, code),
    };
    let from_action = action(from);
    let to_action = action(to);
    if from_action == to_action {
        return false;
    }
    let table = situation.binding_table_path();
    set_or_remove(model, &table, from, to_action.as_deref());
    set_or_remove(model, &table, to, from_action.as_deref());
    true
}

/// Select the controller hotspot that carries `code`, if the layout has one.
fn select_code_for(app: &mut StudioApp, code: &str) {
    if let Some(control) = app
        .template
        .hotspots()
        .iter()
        .find(|hotspot| hotspot.code == Some(code))
        .map(|hotspot| hotspot.control)
    {
        app.select_control(control);
        return;
    }
    if let Some(name) = match code {
        "BTN_TRIGGER_HAPPY1" => Some("Paddle 1"),
        "BTN_TRIGGER_HAPPY2" => Some("Paddle 2"),
        "BTN_TRIGGER_HAPPY3" => Some("Paddle 3"),
        "BTN_TRIGGER_HAPPY4" => Some("Paddle 4"),
        _ => None,
    } {
        app.select_control(name);
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod numeric_identity_tests {
    use super::*;

    fn model_with_desktop_bindings(bindings: Value) -> Value {
        let mut model = template_model().clone();
        model["gamepad"]["navi"]["bindings"] = bindings;
        model
    }

    #[test]
    fn numeric_and_alias_keys_resolve_in_lookup_and_callout() {
        let model = model_with_desktop_bindings(json!({
            "304": "pointer.left",
            "btn_east": "pointer.right",
            "0x133": "key.space",
        }));
        assert_eq!(
            current_action(&model, &Situation::Desktop, "BTN_SOUTH").as_deref(),
            Some("pointer.left")
        );
        assert_eq!(
            current_action(&model, &Situation::Desktop, "BTN_EAST").as_deref(),
            Some("pointer.right")
        );
        assert_eq!(
            current_action(&model, &Situation::Desktop, "BTN_NORTH").as_deref(),
            Some("key.space")
        );
        let view = callout_view(Template::Xbox, &model, &Situation::Desktop, "BTN_SOUTH");
        assert_eq!(view.raw.as_deref(), Some("pointer.left"));
        assert!(!view.dimmed);
    }

    #[test]
    fn edit_and_clear_replace_alias_keys_without_duplicates() {
        let mut model = model_with_desktop_bindings(json!({
            "304": "pointer.left",
            "btn_east": "pointer.right",
        }));
        apply_picker_choice(
            &mut model,
            &Situation::Desktop,
            "BTN_SOUTH",
            PickerChoice::Action("key.enter".to_string()),
        );
        let map = model["gamepad"]["navi"]["bindings"].as_object().unwrap();
        assert_eq!(
            map.get("BTN_SOUTH").and_then(Value::as_str),
            Some("key.enter")
        );
        assert!(!map.contains_key("304"));
        assert_eq!(
            map.keys()
                .filter(|k| same_button_identity(k, "BTN_SOUTH"))
                .count(),
            1
        );

        apply_picker_choice(
            &mut model,
            &Situation::Desktop,
            "BTN_EAST",
            PickerChoice::Nothing,
        );
        let map = model["gamepad"]["navi"]["bindings"].as_object().unwrap();
        assert!(!map.contains_key("btn_east"));
        assert!(!map.contains_key("BTN_EAST"));
        assert_eq!(
            current_action(&model, &Situation::Desktop, "BTN_EAST"),
            None
        );
    }

    #[test]
    fn swap_and_reset_handle_numeric_and_alias_keys_cleanly() {
        let mut model = model_with_desktop_bindings(json!({
            "304": "key.a",
            "btn_east": "key.b",
        }));
        assert!(!swap_bindings(
            &mut model,
            &Situation::Desktop,
            "304",
            "BTN_SOUTH"
        ));
        assert!(swap_bindings(
            &mut model,
            &Situation::Desktop,
            "BTN_SOUTH",
            "BTN_EAST"
        ));
        let map = model["gamepad"]["navi"]["bindings"].as_object().unwrap();
        assert_eq!(map.len(), 2);
        assert_eq!(
            current_action(&model, &Situation::Desktop, "BTN_SOUTH").as_deref(),
            Some("key.b")
        );
        assert_eq!(
            current_action(&model, &Situation::Desktop, "BTN_EAST").as_deref(),
            Some("key.a")
        );

        // Reset via PickerChoice::Default replaces alias key cleanly with default.
        model["gamepad"]["navi"]["bindings"] = json!({"304": "key.z"});
        apply_picker_choice(
            &mut model,
            &Situation::Desktop,
            "BTN_SOUTH",
            PickerChoice::Default,
        );
        let expected = default_action(&Situation::Desktop, "BTN_SOUTH");
        assert_eq!(
            current_action(&model, &Situation::Desktop, "BTN_SOUTH"),
            expected
        );
        let map = model["gamepad"]["navi"]["bindings"].as_object().unwrap();
        assert!(!map.contains_key("304"));
        assert_eq!(
            map.keys()
                .filter(|k| same_button_identity(k, "BTN_SOUTH"))
                .count(),
            usize::from(expected.is_some())
        );
    }

    #[test]
    fn modset_numeric_alias_lookup_edit_and_clear() {
        let mut model = template_model().clone();
        model["gamepad"]["navi"]["modset"][0]["bindings"] = json!({
            "304": "key.f1"
        });
        assert_eq!(
            current_action(&model, &Situation::Set(0), "BTN_SOUTH").as_deref(),
            Some("key.f1")
        );
        apply_picker_choice(
            &mut model,
            &Situation::Set(0),
            "BTN_SOUTH",
            PickerChoice::Action("key.f2".to_string()),
        );
        let map = model["gamepad"]["navi"]["modset"][0]["bindings"]
            .as_object()
            .unwrap();
        assert!(!map.contains_key("304"));
        assert_eq!(map.get("BTN_SOUTH").and_then(Value::as_str), Some("key.f2"));
        set_or_remove(&mut model, "gamepad.navi.modset.0.bindings", "304", None);
        assert_eq!(
            current_action(&model, &Situation::Set(0), "BTN_SOUTH"),
            None
        );
    }
}
