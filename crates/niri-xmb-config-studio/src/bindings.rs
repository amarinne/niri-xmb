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
use crate::{ACCENT, BORDER, OK, StudioApp, TEXT, TEXT_DIM, TEXT_MUTED, card_frame, i18n, tt};

mod activator;
mod layer_paint;
use layer_paint::resolved_set_or_base;
mod combo;
mod diff;
mod dock;
mod icons;
mod labels;
mod links;
mod nav;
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
    "key.enter",
    "key.space",
    "key.tab",
    "key.leftctrl",
    "key.leftshift",
    "key.leftalt",
    "key.leftmeta",
    "key.backspace",
    "key.delete",
    "key.up",
    "key.down",
    "key.left",
    "key.right",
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
    "key.a",
    "key.b",
    "key.c",
    "key.d",
    "key.e",
    "key.f",
    "key.g",
    "key.h",
    "key.i",
    "key.j",
    "key.k",
    "key.l",
    "key.m",
    "key.n",
    "key.o",
    "key.p",
    "key.q",
    "key.r",
    "key.s",
    "key.t",
    "key.u",
    "key.v",
    "key.w",
    "key.x",
    "key.y",
    "key.z",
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
pub(crate) const DOCK_HEIGHT: f32 = 312.0;
/// The smallest dock height; a shorter window scrolls the dock contents.
const DOCK_MIN_HEIGHT: f32 = 300.0;
/// Page height below the dock: the gap, the card margin, the card spacing
/// and the section's bottom space.
const PAGE_TAIL: f32 = 50.0;
/// The picker groups size to their chips, so the dock never needs the full
/// page width; cap it and align it to the left edge of the page.
const DOCK_MAX_WIDTH: f32 = 1360.0;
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
    let reset = Rect::from_min_size(
        Pos2::new(close.left() - DOCK_HEADER_GAP - DOCK_RESET_WIDTH, row.top()),
        Vec2::new(DOCK_RESET_WIDTH, row.height()),
    );
    let search_left = title.right() + DOCK_HEADER_GAP;
    let icons_width = DOCK_ICON_SIZE * 2.0 + DOCK_ICON_GAP;
    let search_width = (reset.left() - DOCK_HEADER_GAP - icons_width - search_left)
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
    child.add_enabled(
        enabled,
        egui::TextEdit::singleline(text)
            .hint_text(i18n::label_for_key("ui.buttons.search", "Search Actions"))
            .desired_width(rect.width()),
    )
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

    fn binding_path(&self, code: &str) -> String {
        match self {
            Self::Desktop => format!("gamepad.navi.bindings.{code}"),
            Self::Set(set) => format!("gamepad.navi.modset.{set}.bindings.{code}"),
        }
    }

    /// The same path relative to the `[gamepad]` table, for defaults lookups.
    fn gamepad_path(&self, code: &str) -> String {
        match self {
            Self::Desktop => format!("navi.bindings.{code}"),
            Self::Set(set) => format!("navi.modset.{set}.bindings.{code}"),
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
        self.search.clear();
        self.explored = None;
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
/// every pickable action. Container rects such as the keyboard board are not
/// pickable and stay out.
fn dock_focus_items(rects: &PageRects) -> Vec<(&str, Rect)> {
    rects
        .picks
        .iter()
        .filter_map(|(name, rect)| name.strip_prefix("dock:").map(|key| (key, *rect)))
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

fn current_action(model: &Value, situation: &Situation, code: &str) -> Option<String> {
    get_path(&model["gamepad"], &situation.gamepad_path(code))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn default_action_for(model: &Value, situation: &Situation, code: &str) -> Option<String> {
    if let Situation::Set(index) = situation {
        return xhb::default_set_action(model, *index, code);
    }
    default_action(situation, code)
}

fn default_action(situation: &Situation, code: &str) -> Option<String> {
    if matches!(situation, Situation::Set(_)) {
        return None;
    }
    get_path(&template_model()["gamepad"], &situation.gamepad_path(code))
        .and_then(Value::as_str)
        .map(str::to_string)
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
    codes(get_path(&model["gamepad"], path).unwrap_or(&Value::Null)).contains(code)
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

/// The daemon's own error for a combo draft, shown under the Second field.
pub(crate) fn combo_draft_error(
    first: &str,
    second: &str,
    other: &BTreeSet<String>,
) -> Option<String> {
    if first.is_empty() || second.is_empty() || first == second {
        return Some("Choose two different buttons".to_string());
    }
    if BTreeSet::from([first.to_string(), second.to_string()]) == *other {
        return Some("Game / Desktop must differ from Open Popup".to_string());
    }
    None
}

/// Two-button seed for a press-together combo that differs from the other one.
fn seed_combo(kind: ComboKind, model: &Value) -> Option<Vec<String>> {
    let other = codes(combo_value(&model["gamepad"], kind.other()));
    let pairs = [
        ["BTN_SELECT", "BTN_START"],
        ["BTN_MODE", "BTN_START"],
        ["BTN_SELECT", "BTN_MODE"],
        ["BTN_TL", "BTN_TR"],
        ["BTN_TL", "BTN_START"],
    ];
    for pair in pairs {
        let set = BTreeSet::from([pair[0].to_string(), pair[1].to_string()]);
        if set != other {
            return Some(pair.iter().map(|code| (*code).to_string()).collect());
        }
    }
    None
}

fn set_or_remove(model: &mut Value, path: &str, code: &str, action: Option<&str>) {
    match action {
        Some(action) => set_map_value(model, path, code, action),
        None => remove_map_key(model, path, code),
    }
}

/// Write the picker result into the model. A callout click plus one picker
/// click is the complete edit, so this is the only place that resolves a
/// situation to its TOML table.
fn apply_picker_choice(model: &mut Value, situation: &Situation, code: &str, choice: PickerChoice) {
    if let Situation::Set(index) = situation
        && set_modifier(model, *index, code)
    {
        return;
    }
    let path = situation.binding_path(code);
    let (table, _) = path.rsplit_once('.').expect("binding paths end in a code");
    match choice {
        PickerChoice::Nothing => remove_map_key(model, table, code),
        PickerChoice::Action(action) => set_map_value(model, table, code, &action),
        PickerChoice::Default => {
            let action = default_action_for(model, situation, code);
            set_or_remove(model, table, code, action.as_deref());
        }
    }
}

/// Swap the assignments of two buttons in the shown situation. Both writes
/// land in one frame, so history records one undo step. Modset activators are
/// not assignments in a layer and are left out.
fn swap_bindings(model: &mut Value, situation: &Situation, from: &str, to: &str) -> bool {
    if from == to || from.is_empty() || to.is_empty() {
        return false;
    }
    if let Situation::Set(set) = situation
        && (set_modifier(model, *set, from) || set_modifier(model, *set, to))
    {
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
    let path = situation.binding_path(to);
    let (table, _) = path.rsplit_once('.').expect("binding paths end in a code");
    let table = table.to_string();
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

impl StudioApp {
    /// The Buttons tab body. It replaces the old stage-plus-cards layout: the
    /// drawing, the situation switch, one docked editor, and the press-together
    /// row share one card. Nothing floats above the drawing.
    pub(super) fn buttons_page(&mut self, ui: &mut Ui, live: &GamepadLiveView) {
        begin_page_rects(ui.ctx());
        begin_hover_frame(ui.ctx());
        self.tick_trash_overlay(ui);
        self.tick_stick_menu(ui);
        self.buttons.callout_rects.clear();
        self.buttons.callout_clicked = None;
        if !self.buttons.lines_loaded {
            self.buttons.show_lines = crate::prefs::load_show_lines();
            self.buttons.lines_loaded = true;
        }
        self.buttons
            .refresh_changes(self.template, self.model_revision, &self.model);
        self.buttons_toolbar(ui);
        self.buttons_stage(ui, live);
        self.callout_trash_overlay(ui);
        self.stick_menu_overlay(ui);
        self.callouts_focus_pass(ui);
        self.buttons_panel(ui);
        if let Some(code) = crate::widgets::take_tag_click(ui.ctx()) {
            self.open_modifier_page(&code);
        }
        ui.add_space(6.0);
        self.buttons_dock(ui);
        self.dock_focus_pass(ui);
        ui.add_space(4.0);
        // Close (any close input) shuts the dock in the verb ladder.
        // The ghost follows the pointer while a button or action is dragged,
        // so the drag is visible on every side of the page.
        let drag_label = if let Some(action) = egui::DragAndDrop::payload::<DragAction>(ui.ctx()) {
            Some(action_label(&action.0))
        } else if let Some(button) = egui::DragAndDrop::payload::<DragButton>(ui.ctx()) {
            Some(binding_drag_label(self.template, &button.0))
        } else {
            None
        };
        if let Some(label) = drag_label {
            drag_chip(ui.ctx(), &label);
        } else {
            clear_drag_chip(ui.ctx());
        }
    }

    /// The one panel under the drawing. The toolbar owns the choice, so this
    /// body only draws the open panel: same left edge, same label column.
    fn buttons_panel(&mut self, ui: &mut Ui) {
        let Some(panel) = self.buttons.panel else {
            return;
        };
        let group = open_group(ui, "buttons-panel", panel.title(), false);
        let width = ui.available_width();
        let frame = card_frame().inner_margin(egui::Margin::symmetric(12, 9));
        let margin = frame.inner_margin.sum().x;
        let response = frame.show(ui, |ui| {
            ui.set_width((width - margin).max(0.0));
            match panel {
                ButtonsPanel::LayerSettings => self.layer_settings_body(ui),
                ButtonsPanel::PressTogether => self.press_together_body(ui),
                ButtonsPanel::Display => self.display_panel(ui),
            }
        });
        close_group(ui, group, response.response.rect);
        record_panel_rect(ui.ctx(), response.response.rect);
        ui.add_space(8.0);
    }

    fn display_panel(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let reset_all = tt(ui.button("Reset All"), "ui.buttons.reset_all");
            self.note_content(&reset_all);
            if reset_all.clicked() {
                reset_bindings_model(&mut self.model);
                self.buttons.situation = Situation::Desktop;
                self.buttons.close_dock();
            }
            let lines = tt(
                chip_button(
                    ui,
                    i18n::label_for_key("ui.buttons.show_lines", "Lines"),
                    self.buttons.show_lines,
                ),
                "ui.buttons.show_lines",
            );
            self.note_content(&lines);
            if lines.clicked() {
                self.buttons.show_lines = !self.buttons.show_lines;
                crate::prefs::store_show_lines(self.buttons.show_lines);
            }
        });
        crate::widgets::field_row_path(ui, Some("gamepad.button_glyphs"), "Layout", |ui| {
            let current = requested_hints(&self.model);
            let selected_label = HINT_OPTIONS
                .iter()
                .find(|(value, _)| *value == current)
                .map(|(_, label)| *label)
                .unwrap_or("Auto");
            let step = combo_arrow_step(ui, "buttons-layout");
            if step != 0 {
                let position = HINT_OPTIONS
                    .iter()
                    .position(|(value, _)| *value == current)
                    .unwrap_or(0);
                let next = (position as isize + step as isize)
                    .rem_euclid(HINT_OPTIONS.len() as isize) as usize;
                self.set_hints(HINT_OPTIONS[next].0);
            }
            let layout = ComboBox::from_id_salt("buttons-layout")
                .width(92.0)
                .selected_text(RichText::new(selected_label).size(10.5))
                .show_ui(ui, |ui| {
                    for (value, label) in HINT_OPTIONS {
                        if ui.selectable_label(current == value, label).clicked() {
                            self.set_hints(value);
                        }
                    }
                });
            self.note_content(&layout.response);
            record_pick_rect(ui.ctx(), "display:layout", layout.response.rect);
            false
        });
        self.defaults_panel(ui);
    }

    /// What the mode-toggle combo does, for its chip tooltip. No combo means
    /// no hover: the chip already says "Not Set".
    fn mode_note(&self) -> String {
        let toggle = combo_label(self.template, &self.model["gamepad"]["mode"]["toggle"]);
        if toggle == "Not Set" {
            String::new()
        } else {
            i18n::label_for_key("ui.buttons.game_mode_only", "Game Mode: Bindings Off").to_string()
        }
    }

    fn defaults_panel(&mut self, ui: &mut Ui) {
        let changes = self.buttons.changes.clone();
        let mut revert = None;
        if changes.is_empty() {
            return;
        }
        ui.add_space(2.0);
        for (index, change) in changes.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&change.label).size(10.5).strong());
                ui.label(
                    RichText::new(&change.current)
                        .size(10.0)
                        .color(TEXT_MUTED)
                        .strikethrough(),
                );
                ui.label(RichText::new("->").size(10.0).color(TEXT_DIM));
                ui.label(RichText::new(&change.default).size(10.0).color(OK));
                let revert_button = ui.small_button("Revert");
                self.note_content(&revert_button);
                record_pick_rect(
                    ui.ctx(),
                    &format!("display:revert:{index}"),
                    revert_button.rect,
                );
                if revert_button.clicked() {
                    revert = Some(index);
                }
            });
        }
        if let Some(index) = revert {
            revert_change(&mut self.model, &changes[index]);
        }
    }

    fn buttons_stage(&mut self, ui: &mut Ui, live: &GamepadLiveView) {
        let origin = ui.cursor().min;
        let width = ui.available_width();
        if width >= 820.0 {
            let gap = 10.0;
            let center = (width * 0.3).clamp(280.0, 340.0);
            let side = ((width - center - gap * 2.0) * 0.5).clamp(240.0, 300.0);
            let mut drawn = None;
            ui.horizontal_top(|ui| {
                // The explicit gaps below are the only spacing: the layout's
                // own item spacing would make the three columns wider than
                // the page at the 900 px minimum window.
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(side, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(side);
                        self.left_column(ui);
                    },
                );
                ui.add_space(gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(center, 0.0),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.set_width(center);
                        let map = self.controller_map_body(ui, live);
                        self.paint_layer_rings(ui, &map);
                        self.handle_map_click(ui.ctx(), &map);
                        drawn = Some(map);
                        ui.add_space(6.0);
                        self.centre_strip(ui);
                    },
                );
                ui.add_space(gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(side, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(side);
                        self.right_column(ui);
                    },
                );
            });
            if let Some(map) = drawn {
                self.draw_links(ui, &map);
            }
        } else {
            ui.vertical_centered(|ui| {
                let map = self.controller_map_body(ui, live);
                self.paint_layer_rings(ui, &map);
                self.handle_map_click(ui.ctx(), &map);
                ui.add_space(6.0);
                self.centre_strip(ui);
            });
            ui.add_space(6.0);
            ui.columns(2, |columns| {
                self.left_column(&mut columns[0]);
                self.right_column(&mut columns[1]);
            });
        }
        record_drawing_rect(
            ui.ctx(),
            Rect::from_min_max(origin, Pos2::new(origin.x + width, ui.cursor().top())),
        );
    }

    /// Left column, top to bottom: trigger, bumper, D-pad group, L stick, L3,
    /// and the paddles when they carry a binding.
    fn left_column(&mut self, ui: &mut Ui) {
        for code in LEFT_SHOULDERS {
            let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
            let outcome = self.draw_callout(ui, &view, false);
            self.record_and_click(ui.ctx(), &outcome, &view.code);
        }
        self.dpad_group(ui);
        self.stick_row(ui, true, false);
        self.stick_click_row(ui, "BTN_THUMBL", false);
        self.paddle_rows(ui);
    }

    /// Right column mirrors the left: trigger, bumper, face group, R stick, R3.
    fn right_column(&mut self, ui: &mut Ui) {
        for code in RIGHT_SHOULDERS {
            let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
            let outcome = self.draw_callout(ui, &view, true);
            self.record_and_click(ui.ctx(), &outcome, &view.code);
        }
        self.face_group(ui);
        self.stick_row(ui, false, true);
        self.stick_click_row(ui, "BTN_THUMBR", true);
    }

    fn stick_click_row(&mut self, ui: &mut Ui, code: &'static str, mirrored: bool) {
        let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
        let outcome = self.draw_callout(ui, &view, mirrored);
        self.record_and_click(ui.ctx(), &outcome, &view.code);
    }

    fn stick_row(&mut self, ui: &mut Ui, left: bool, mirrored: bool) {
        let face = if left { "L Stick" } else { "R Stick" };
        let roles = stick_roles(&self.model, &self.buttons.situation, left);
        let view = CalloutView {
            code: String::new(),
            face: face.to_string(),
            main: roles.main,
            raw: None,
            detail: roles.detail,
            badge: None,
            dimmed: roles.dimmed,
            accent: false,
            tooltip: format!("{face}\n{}", roles.tooltip),
        };
        let outcome = self.draw_callout(ui, &view, mirrored);
        record_callout_rect(ui.ctx(), face, outcome.response.rect);
        let code = if left {
            sources::STICK_LEFT
        } else {
            sources::STICK_RIGHT
        };
        self.buttons
            .callout_rects
            .push((code.to_string(), outcome.response.rect));
        if outcome.response.clicked() {
            self.buttons.callout_clicked = Some(code.to_string());
            self.handle_code_click(code);
        }
    }

    fn paddle_rows(&mut self, ui: &mut Ui) {
        let selected = self.selected_code();
        let situation = self.buttons.situation.clone();
        let paddles = PADDLES
            .iter()
            .copied()
            .filter(|code| {
                resolved_set_or_base(&self.model, &situation, code).is_some()
                    || selected == Some(*code)
                    || links::page_modifiers(&self.model, &situation).contains(code)
            })
            .collect::<Vec<_>>();
        for code in paddles {
            let view = callout_view(self.template, &self.model, &situation, code);
            let outcome = self.draw_callout(ui, &view, false);
            self.record_and_click(ui.ctx(), &outcome, &view.code);
        }
    }

    fn draw_callout(&self, ui: &mut Ui, view: &CalloutView, mirrored: bool) -> CalloutOutcome {
        let selected = if view.code.is_empty() {
            // A stick callout is selected while its menu is open.
            match view.face.as_str() {
                "L Stick" => self.buttons.stick_menu == Some(true),
                "R Stick" => self.buttons.stick_menu == Some(false),
                _ => false,
            }
        } else {
            self.selected_code().is_some_and(|code| code == view.code)
        };
        let modifier = (!view.code.is_empty() && self.opens_pages(&view.code))
            .then(|| links::modifier_color(&view.code));
        let outcome = callout_row(
            ui,
            &Callout {
                code: &view.code,
                face: &view.face,
                main: &view.main,
                detail: &view.detail,
                badge: view.badge.as_deref(),
                dimmed: view.dimmed,
                accent: view.accent,
                modifier,
                selected,
                mirrored,
                tooltip: &view.tooltip,
            },
        );
        if outcome.response.hovered() && !view.code.is_empty() {
            set_hover_code(ui.ctx(), &view.code);
        }
        outcome
    }

    fn record_and_click(&mut self, ctx: &egui::Context, outcome: &CalloutOutcome, code: &str) {
        record_callout_rect(ctx, code, outcome.response.rect);
        self.buttons
            .callout_rects
            .push((code.to_string(), outcome.response.rect));
        if let Some(button) = released_payload::<DragButton>(ctx, &outcome.response) {
            // A button dropped on another callout swaps the two assignments
            // in the shown situation; both writes share one history step.
            let situation = self.buttons.situation.clone();
            if swap_bindings(&mut self.model, &situation, &button.0, code) {
                select_code_for(self, code);
                self.buttons.retarget_dock(code, &situation);
            }
            return;
        }
        if let Some(action) = released_payload::<DragAction>(ctx, &outcome.response) {
            // An action dropped on this callout is assigned to its button.
            let action = action.0.clone();
            let situation = self.buttons.situation.clone();
            apply_picker_choice(
                &mut self.model,
                &situation,
                code,
                PickerChoice::Action(action),
            );
            select_code_for(self, code);
            let situation = self.buttons.situation.clone();
            self.buttons.retarget_dock(code, &situation);
            return;
        }
        if outcome.response.secondary_clicked() {
            if !code.is_empty() {
                self.buttons.open_trash(code, outcome.response.rect);
            }
            return;
        }
        if outcome.response.clicked() {
            self.buttons.callout_clicked = Some(code.to_string());
            self.handle_code_click(code);
        }
    }

    /// Two-click edit: a click opens the dock for that control, and a second
    /// click on the same control closes it. Esc does the same.
    fn handle_code_click(&mut self, code: &str) {
        if let Some(left) = sources::stick_of(code) {
            let open = self.buttons.stick_menu == Some(left);
            self.buttons.stick_menu = (!open).then_some(left);
            self.source_prompt = None;
            return;
        }
        let same = matches!(
            &self.buttons.dock,
            Some(DockTarget::Button { code: open, .. }) if open == code
        );
        if same {
            self.buttons.close_dock();
            self.deselect_control();
            return;
        }
        select_code_for(self, code);
        let situation = self.buttons.situation.clone();
        self.buttons.open_dock_code(code, situation);
    }

    fn handle_map_click(&mut self, ctx: &egui::Context, map: &crate::controller::map::MapBody) {
        record_callout_rect(ctx, "pad", map.rect);
        if let Some((code, action)) = &map.dropped {
            // An action dropped on the pad drawing is assigned there.
            let situation = self.buttons.situation.clone();
            apply_picker_choice(
                &mut self.model,
                &situation,
                code,
                PickerChoice::Action(action.clone()),
            );
            select_code_for(self, code);
            let situation = self.buttons.situation.clone();
            self.buttons.retarget_dock(code, &situation);
            return;
        }
        if map.clicked.is_none() {
            return;
        }
        let Some(code) = self.selected_code() else {
            return;
        };
        let same = matches!(
            &self.buttons.dock,
            Some(DockTarget::Button { code: open, .. }) if open == code
        );
        if same {
            self.buttons.close_dock();
            self.deselect_control();
            return;
        }
        let situation = self.buttons.situation.clone();
        self.buttons.open_dock_code(code, situation);
    }

    fn dpad_group(&mut self, ui: &mut Ui) {
        let view = dpad_view(self.template, &self.model, &self.buttons.situation);
        let marks = [
            CellMark::ArrowUp,
            CellMark::ArrowLeft,
            CellMark::ArrowRight,
            CellMark::ArrowDown,
        ];
        self.draw_cross(ui, "D-pad", &view, &marks, false, DPAD);
    }

    fn face_group(&mut self, ui: &mut Ui) {
        let view = face_view(self.template, &self.model, &self.buttons.situation);
        let marks = FACE.map(|code| face_mark(self.template, code));
        self.draw_cross(ui, "Face Buttons", &view, &marks, true, FACE);
    }

    fn draw_cross(
        &mut self,
        ui: &mut Ui,
        title: &str,
        view: &CrossView,
        marks: &[CellMark; 4],
        mirrored: bool,
        codes: [&'static str; 4],
    ) {
        let selected = self.selected_code();
        let cells = std::array::from_fn(|index| CrossCell {
            code: view.cells[index].code,
            mark: marks[index],
            action: &view.cells[index].action,
            dimmed: view.cells[index].dimmed,
            selected: selected == Some(view.cells[index].code),
        });
        let summary_width = ui
            .painter()
            .layout_no_wrap(
                view.summary.clone(),
                egui::FontId::proportional(9.5),
                TEXT_MUTED,
            )
            .size()
            .x;
        let summary = if summary_width + 80. <= ui.available_width() {
            &view.summary
        } else {
            ""
        };
        let outcome = cross_group(
            ui,
            &CrossGroup {
                title,
                summary,
                cells,
                mirrored,
            },
        );
        record_callout_rect(ui.ctx(), title, outcome.response.rect);
        self.paint_layer_cross(ui, &outcome.cell_rects, codes, mirrored);
        for (index, rect) in outcome.cell_rects.iter().enumerate() {
            record_callout_rect(ui.ctx(), view.cells[index].code, *rect);
            record_cell_id(ui.ctx(), view.cells[index].code, outcome.cell_ids[index]);
            self.buttons
                .callout_rects
                .push((codes[index].to_string(), *rect));
        }
        if let Some((index, button)) = outcome.button_dropped {
            let situation = self.buttons.situation.clone();
            if swap_bindings(&mut self.model, &situation, &button, codes[index]) {
                select_code_for(self, codes[index]);
                self.buttons.retarget_dock(codes[index], &situation);
            }
        } else if let Some((index, action)) = outcome.dropped {
            let situation = self.buttons.situation.clone();
            apply_picker_choice(
                &mut self.model,
                &situation,
                codes[index],
                PickerChoice::Action(action),
            );
            select_code_for(self, codes[index]);
            self.buttons.retarget_dock(codes[index], &situation);
        } else if let Some(index) = outcome.secondary_clicked {
            self.buttons
                .open_trash(codes[index], outcome.cell_rects[index]);
        } else if let Some(index) = outcome.clicked {
            self.buttons.callout_clicked = Some(codes[index].to_string());
            self.handle_code_click(codes[index]);
        }
    }

    /// Share, PS/Home, and Options in one strip under the drawing. The strip
    /// keeps those controls out of the mirrored shoulder columns. Each cell
    /// stacks the button label over its function so the three fit the pad
    /// width without the old side-by-side squeeze.
    fn centre_strip(&mut self, ui: &mut Ui) {
        let situation = self.buttons.situation.clone();
        let ctx = ui.ctx().clone();
        let mut responses = Vec::new();
        ui.columns(3, |columns| {
            for (index, code) in CENTRE_STRIP.iter().enumerate() {
                let view = callout_view(self.template, &self.model, &situation, code);
                let selected = self.selected_code() == Some(*code);
                let mut tooltip = view.tooltip.clone();
                if !view.detail.is_empty() {
                    if !tooltip.is_empty() {
                        tooltip.push('\n');
                    }
                    tooltip.push_str(&view.detail);
                }
                let face = view.badge.as_ref().map_or_else(
                    || view.face.clone(),
                    |badge| format!("{} · {badge}", view.face),
                );
                let main = view.main.clone();
                let outcome = stacked_callout(
                    &mut columns[index],
                    &Callout {
                        code: &view.code,
                        face: &face,
                        main: &main,
                        detail: &view.detail,
                        badge: view.badge.as_deref(),
                        dimmed: view.dimmed,
                        accent: view.accent,
                        modifier: None,
                        selected,
                        mirrored: false,
                        tooltip: &tooltip,
                    },
                );
                if outcome.response.hovered() && !view.code.is_empty() {
                    set_hover_code(&ctx, &view.code);
                }
                responses.push((view.code.clone(), outcome));
            }
        });
        for (code, outcome) in responses {
            self.record_and_click(&ctx, &outcome, &code);
        }
    }

    /// The dock takes the window height left below the page content, within
    /// its limits, so a window of normal height shows the whole page without
    /// scrolling. It depends on the window only, never on the selection.
    fn dock_height(&self, ui: &Ui) -> f32 {
        let used = ui.cursor().top() - self.buttons.page_origin;
        (ui.clip_rect().height() - used - PAGE_TAIL).clamp(DOCK_MIN_HEIGHT, DOCK_HEIGHT)
    }

    /// One reserved box below the drawing. With nothing selected it holds one
    /// instruction line; with a selected control it holds the action groups;
    /// with a combo chip it holds the two-input editor. Its height never
    /// changes, so the drawing and callouts never move.
    fn buttons_dock(&mut self, ui: &mut Ui) {
        let available = ui.available_width();
        let width = available.min(DOCK_MAX_WIDTH);
        let height = self.dock_height(ui);
        record_fit(
            ui.ctx(),
            ui.cursor().top() - self.buttons.page_origin,
            ui.clip_rect().height(),
        );
        let (slot, _) = ui.allocate_exact_size(Vec2::new(available, height), Sense::hover());
        let rect =
            Rect::from_min_size(Pos2::new(slot.left(), slot.top()), Vec2::new(width, height));
        record_dock_rect(ui.ctx(), rect);
        let open = self.buttons.dock.is_some();
        ui.painter().rect(
            rect,
            8.0,
            crate::CARD,
            Stroke::new(
                if open { 1.2_f32 } else { 1.0_f32 },
                if open { ACCENT } else { BORDER },
            ),
            StrokeKind::Inside,
        );
        let inner = rect.shrink2(Vec2::new(12.0, 7.0));
        let target = self.buttons.dock.clone();
        // A plain child UI, not a scope: the reserved rect above already
        // advanced the page cursor by the full dock height.
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
        );
        let scroll = egui::ScrollArea::vertical()
            .id_salt("buttons-dock-content")
            .max_height(inner.height())
            .auto_shrink([false, false])
            .show(&mut child, |child| {
                match target {
                    None => {
                        child.label(
                            RichText::new(i18n::label_for_key(
                                "ui.buttons.select_control",
                                "Select a Control",
                            ))
                            .size(10.5)
                            .color(TEXT_DIM),
                        );
                    }
                    Some(DockTarget::Button { code, situation }) => {
                        self.dock_button(child, &code, &situation);
                    }
                    Some(DockTarget::Combo(kind)) => self.dock_combo(child, kind),
                }
                #[cfg(test)]
                if child
                    .ctx()
                    .data(|data| data.get_temp::<bool>(egui::Id::new(DOCK_DESKTOP_SCROLL_KEY)))
                    .unwrap_or(false)
                    && let Some((_, rect)) = page_rects(child.ctx())
                        .picks
                        .iter()
                        .find(|(name, _)| name == "dock:niri.focus-workspace-prev")
                {
                    crate::focus::reveal_focus(child, *rect, true);
                }
                let target = self.focus.current().and_then(|node| {
                    if let Some((ItemGroup::Dock, index)) = self.focus.current_item() {
                        dock_focus_items(&page_rects(child.ctx()))
                            .get(index)
                            .map(|(_, rect)| *rect)
                    } else if self.focus.path().contains(&ItemGroup::Dock.id()) {
                        self.content_focus
                            .iter()
                            .find(|(id, _)| *id == node.id)
                            .map(|(_, rect)| *rect)
                    } else {
                        None
                    }
                });
                if let Some(rect) = target {
                    crate::focus::reveal_focus(child, rect, self.focus.scroll_pending());
                }
            });
        record_dock_scroll(ui.ctx(), scroll.content_size.y, scroll.inner_rect.height());
    }

    /// Close the floating trash button on Esc or on a click outside it. A
    /// click on the button itself is handled when the overlay is drawn.
    fn tick_trash_overlay(&mut self, ui: &mut Ui) {
        if self.buttons.trash_overlay.is_none() {
            self.buttons.trash_rect = None;
            return;
        }
        let escape = ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape {
            self.buttons.close_trash();
            return;
        }
        let outside = ui.ctx().input(|input| input.pointer.any_click())
            && ui.ctx().pointer_interact_pos().is_some_and(|pos| {
                !self
                    .buttons
                    .trash_rect
                    .is_some_and(|rect| rect.contains(pos))
            });
        if outside {
            self.buttons.close_trash();
        }
    }

    /// The floating trash button beside a right-clicked callout. It sits on a
    /// foreground layer and takes no layout space, so no row moves.
    fn callout_trash_overlay(&mut self, ui: &mut Ui) {
        let Some((code, stored)) = self.buttons.trash_overlay.clone() else {
            return;
        };
        let anchor = self
            .buttons
            .callout_rects
            .iter()
            .rev()
            .find(|(name, _)| name == &code)
            .map(|(_, rect)| *rect)
            .unwrap_or(stored);
        let size = Vec2::splat(22.0);
        let rect = Rect::from_min_size(
            Pos2::new(anchor.right() + 4.0, anchor.center().y - size.y * 0.5),
            size,
        );
        self.buttons.trash_rect = Some(rect);
        let response = egui::Area::new(egui::Id::new("callout-trash-overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(size);
                let response = ui.add(egui::Button::new("").min_size(size));
                crate::widgets::icons::paint_trash(
                    &ui.painter_at(response.rect),
                    response.rect.shrink(4.0),
                    TEXT,
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Remove Binding")
                });
                response
            })
            .inner;
        if response.clicked() {
            let situation = self.buttons.situation.clone();
            apply_picker_choice(&mut self.model, &situation, &code, PickerChoice::Nothing);
            self.buttons.close_trash();
        }
    }

    fn dock_button(&mut self, ui: &mut Ui, code: &str, situation: &Situation) {
        let mut close = false;
        let mut reset = false;
        let selects_sets =
            matches!(situation, Situation::Set(index) if set_modifier(&self.model, *index, code));
        let current = current_action(&self.model, situation, code);
        let default = default_action_for(&self.model, situation, code);
        let mut choice = None;
        // One header row of fixed slots: title, search, trash, refresh, then
        // Reset and Close at the right edge. Every slot sits at the same
        // position for every selected control and every default value, so
        // changing the selection never shifts the row.
        let (header, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), DOCK_HEADER_HEIGHT),
            Sense::hover(),
        );
        let slots = dock_header_slots(header);
        paint_dock_title(
            ui,
            slots.title,
            self.template,
            code,
            &situation.label(self.template, &self.model),
        );
        record_pick_rect(ui.ctx(), "dock:title", slots.title);
        let search = dock_search_field(ui, slots.search, &mut self.buttons.search, !selects_sets);
        self.buttons.search_rect = Some(search.rect);
        if !selects_sets {
            self.text_stops
                .push((self.content_focus.len(), crate::osk::OskTarget::DockSearch));
        }
        self.note_content(&search);
        record_pick_rect(ui.ctx(), "dock:search", search.rect);
        let removal = removal_label(situation);
        let trash = dock_icon_button(
            ui,
            slots.trash,
            "nothing",
            !selects_sets && current.is_some(),
            removal,
            crate::widgets::icons::paint_trash,
        );
        record_pick_label(ui.ctx(), "dock:nothing", removal);
        record_pick_rect(ui.ctx(), "dock:nothing", trash.response.rect);
        self.note_content(&trash.response);
        if trash.activated {
            choice = Some(PickerChoice::Nothing);
        }
        let default_text = default.as_deref().map_or_else(
            || default_removal_label(situation).to_string(),
            |action| format!("Default: {}", action_label(action)),
        );
        let refresh = dock_icon_button(
            ui,
            slots.refresh,
            "default",
            !selects_sets && current != default,
            &default_text,
            crate::widgets::icons::paint_refresh,
        );
        let refresh_hover = refresh.response.clone().on_hover_text(&default_text);
        record_pick_label(ui.ctx(), "dock:default", &default_text);
        record_pick_rect(ui.ctx(), "dock:default", refresh.response.rect);
        self.note_content(&refresh_hover);
        if refresh.activated {
            choice = Some(PickerChoice::Default);
        }
        let close_button = egui::Button::new("Close").min_size(slots.close.size());
        let close_button = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(slots.close)
                    .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                |ui| ui.add(close_button),
            )
            .inner;
        self.note_content(&close_button);
        record_pick_rect(ui.ctx(), "dock:close", close_button.rect);
        if close_button.clicked() {
            close = true;
        }
        let reset_button = egui::Button::new("Reset to Defaults")
            .min_size(slots.reset.size())
            .wrap_mode(egui::TextWrapMode::Truncate);
        let reset_button = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(slots.reset)
                    .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                |ui| ui.add_enabled(!selects_sets, reset_button),
            )
            .inner;
        self.note_content(&reset_button);
        record_pick_rect(ui.ctx(), "dock:reset", reset_button.rect);
        if reset_button.clicked() {
            reset = true;
        }
        ui.add_space(2.0);
        if selects_sets {
            ui.label("Selects modsets; edit its Base tap");
            if close {
                self.buttons.close_dock();
            }
            return;
        }
        if matches!(situation, Situation::Set(_)) {
            let (action, _) = fallback_text(&self.model, self.template, situation, code)
                .unwrap_or_else(|| ("Nothing".to_string(), "Base".to_string()));
            let text = i18n::label_for_key("ui.buttons.falls_back_to", "Fallback: {action}")
                .replace("{action}", &action);
            ui.label(RichText::new(text).size(9.5).color(TEXT_MUTED));
        }
        ui.add_space(2.0);
        let needle = self.buttons.search.trim().to_lowercase();
        let mut assign_to = None;
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                dock::explored_id(),
                self.buttons.explored.clone().unwrap_or_default(),
            );
        });
        match dock_picker(ui, situation, current.as_deref().unwrap_or(""), &needle) {
            Some(DockPick::Explore(action)) => {
                // A plain click only shows where the action is used.
                self.buttons.explored = if self.buttons.explored.as_deref() == Some(&action) {
                    None
                } else {
                    Some(action)
                };
            }
            Some(DockPick::Assign(action)) => choice = Some(PickerChoice::Action(action)),
            Some(DockPick::AssignTo { code, action }) => assign_to = Some((code, action)),
            None => {}
        }
        ui.add_space(4.0);
        let situation_path = situation.binding_path(code);
        self.show_field_error(ui, &situation_path);
        self.dock_inspector(ui, code, situation);
        if reset {
            self.reset_code_to_defaults(code);
        }
        if let Some((target, action)) = assign_to {
            // A button dropped on an item is assigned that item's action in
            // the situation the dock is showing; the dock stays open.
            apply_picker_choice(
                &mut self.model,
                situation,
                &target,
                PickerChoice::Action(action),
            );
            select_code_for(self, &target);
            self.buttons.retarget_dock(&target, situation);
        } else if let Some(choice) = choice {
            // Picking an action changes the binding in place; the dock stays
            // open on the same button so a misclick can be corrected at once.
            apply_picker_choice(&mut self.model, situation, code, choice);
            select_code_for(self, code);
        } else if close {
            self.buttons.close_dock();
            self.deselect_control();
        }
    }

    fn reset_code_to_defaults(&mut self, code: &str) {
        let default = default_action(&Situation::Desktop, code);
        set_or_remove(
            &mut self.model,
            "gamepad.navi.bindings",
            code,
            default.as_deref(),
        );
        popup::reset_button(&mut self.model, code);
        for set in 0..modset_count(&self.model) {
            apply_picker_choice(
                &mut self.model,
                &Situation::Set(set),
                code,
                PickerChoice::Default,
            );
        }
    }

    fn press_together_body(&mut self, ui: &mut Ui) {
        let open = codes(&self.model["gamepad"]["open_combo"]);
        let toggle = codes(&self.model["gamepad"]["mode"]["toggle"]);
        let full = !open.is_empty() && !toggle.is_empty();
        let mut edit = None;
        let mut add = false;
        let mut threshold = self.model["gamepad"]["navi"]["pointer"]["trigger_threshold"]
            .as_f64()
            .unwrap_or(defaults::trigger_threshold());
        let mode_note = self.mode_note();
        // The chips row and the threshold share the panel's width; the
        // threshold label uses the shared field label column below.
        ui.horizontal_wrapped(|ui| {
            for (kind, codes) in [(ComboKind::Open, &open), (ComboKind::Toggle, &toggle)] {
                let text = if codes.is_empty() {
                    format!("{} · Not Set", kind.label())
                } else {
                    format!("{} · {}", kind.label(), combo_names(self.template, codes))
                };
                let chip = chip_button(ui, &text, !codes.is_empty());
                let chip = if kind == ComboKind::Toggle && !mode_note.is_empty() {
                    chip.on_hover_text(&mode_note)
                } else {
                    chip
                };
                self.note_content(&chip);
                record_pick_rect(
                    ui.ctx(),
                    if kind == ComboKind::Open {
                        "combo:open"
                    } else {
                        "combo:toggle"
                    },
                    chip.rect,
                );
                if chip.clicked() {
                    edit = Some(kind);
                }
            }
            let add_button = ui.add_enabled(!full, egui::Button::new("Add Combo"));
            self.note_content(&add_button);
            if add_button.clicked() {
                add = true;
            }
            if full {
                crate::widgets::warn_hover(ui, add_button.rect, "Remove a combo first");
            }
        });
        ui.add_space(2.0);
        let (threshold_changed, slider) = crate::widgets::field_row_tracked(
            ui,
            Some("gamepad.navi.pointer.trigger_threshold"),
            "Trigger Threshold",
            |ui| numeric_slider_tracked(ui, &mut threshold, TRIGGER_THRESHOLD_SPEC),
        );
        self.note_content(&slider);
        record_pick_rect(ui.ctx(), "combo:threshold", slider.rect);
        if threshold_changed {
            set_json_path(
                &mut self.model,
                "gamepad.navi.pointer.trigger_threshold",
                json!(threshold),
            );
        }
        self.show_field_error(ui, "gamepad.navi.pointer.trigger_threshold");
        if let Some(kind) = edit {
            let same = self.buttons.dock_target() == Some(&DockTarget::Combo(kind));
            if same {
                self.buttons.close_dock();
            } else {
                self.deselect_control();
                self.buttons.open_dock_combo(match kind {
                    ComboKind::Open => "open",
                    ComboKind::Toggle => "toggle",
                });
            }
        }
        if add {
            let kind = if open.is_empty() {
                ComboKind::Open
            } else {
                ComboKind::Toggle
            };
            if let Some(seed) = seed_combo(kind, &self.model) {
                set_json_path(&mut self.model, kind.path(), json!(seed));
                self.deselect_control();
                self.buttons.open_dock_combo(match kind {
                    ComboKind::Open => "open",
                    ComboKind::Toggle => "toggle",
                });
            }
        }
    }
}

#[cfg(test)]
mod tests;
