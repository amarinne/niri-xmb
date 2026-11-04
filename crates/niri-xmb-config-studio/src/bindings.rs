//! Buttons page: one controller drawing, one situation switch, and one
//! docked editor below the drawing. Clicking a callout or a painted control
//! opens the dock, where the valid actions for that situation are listed.

use crate::controller::{HINT_OPTIONS, Template, requested_hints};
use crate::focus::{FocusPosition, FocusRegion, paint_focus_ring};
use crate::live::GamepadLiveView;
use crate::model::{
    defaults, get_path, remove_map_key, set_json_path, set_map_value, template_model,
};
use crate::widgets::{
    Callout, CellMark, CrossCell, CrossGroup, DragAction, DragButton, ModTag, NumericSpec,
    PickerChoice, Unit, callout_row, chip_button, clear_drag_chip, cross_group, drag_chip,
    numeric_slider, segmented_tabs_marked, stacked_callout,
};
use crate::{
    ACCENT, BORDER, OK, StudioApp, TEXT, TEXT_DIM, TEXT_MUTED, WARN, card_frame, i18n, tt,
};

mod diff;
mod dock;
mod grid;
mod icons;
mod labels;
mod links;
mod studio;
mod xhb;
use diff::{DefaultChange, default_changes, reset_bindings_model, revert_change};
use dock::{DockPick, dock_picker};
#[cfg(test)]
use dock::{keyboard_rows, layout_key_actions};
use eframe::egui;
use egui::{Align, ComboBox, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use labels::*;
use niri_xmb::config::XhbSet;
use niri_xmb::config::{TRIGGER_THRESHOLD_MAX, gamepad_hold_input, slider_typical};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Standard gamepad buttons offered by every bindings picker, with the usual
/// Xbox and DualShock labels. Stored values stay evdev names so the TOML also
/// matches the daemon's presets.
pub(crate) const BUTTONS: &[(&str, &str)] = &[
    ("BTN_DPAD_UP", "D-pad up"),
    ("BTN_DPAD_DOWN", "D-pad down"),
    ("BTN_DPAD_LEFT", "D-pad left"),
    ("BTN_DPAD_RIGHT", "D-pad right"),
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

/// Trigger axes a hold may use. The daemon accepts only these two.
const HOLD_AXES: &[&str] = &["ABS_Z", "ABS_RZ"];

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

/// Popup actions. `open` stays out: the daemon rejects it in this table and
/// opening belongs to Desktop `xmb.open`.
#[cfg(test)]
pub(crate) const XMB_ACTIONS: &[&str] = &[
    "up", "down", "left", "right", "back", "tab", "confirm", "close",
];

const DESKTOP_GROUPS: &[(&str, &[&str])] = &[
    ("Mouse", MOUSE_ACTIONS),
    ("Keys", KEY_ACTIONS),
    ("Desktop / Niri", DESKTOP_ACTIONS),
    ("Popup", &["xmb.open"]),
];

const POPUP_GROUPS: &[(&str, &[&str])] = &[
    ("Move selection", &["up", "down", "left", "right"]),
    ("Output", &["back", "tab"]),
    ("Activate", &["confirm"]),
    ("Close", &["close"]),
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

/// The situation the callouts and picker show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Situation {
    #[default]
    Desktop,
    Popup,
    Hold(String),
    Set(XhbSet),
    Studio,
}

impl Situation {
    fn label(&self, template: Template, model: &Value) -> String {
        match self {
            Self::Desktop => "Base".to_string(),
            Self::Set(set) => set.label().to_string(),
            Self::Popup => "Popup open".to_string(),
            Self::Hold(name) => hold_label(template, &model["gamepad"]["navi"]["layers"][name]),
            Self::Studio => "In the studio".to_string(),
        }
    }

    fn binding_path(&self, code: &str) -> String {
        match self {
            Self::Desktop => format!("gamepad.navi.bindings.{code}"),
            Self::Popup => format!("gamepad.buttons.{code}"),
            Self::Hold(name) => format!("gamepad.navi.layers.{name}.bindings.{code}"),
            Self::Set(set) => format!("gamepad.navi.xhb.{}.{code}", set.key()),
            Self::Studio => format!("gamepad.navi.studio.bindings.{code}"),
        }
    }

    /// The same path relative to the `[gamepad]` table, for defaults lookups.
    fn gamepad_path(&self, code: &str) -> String {
        match self {
            Self::Desktop => format!("navi.bindings.{code}"),
            Self::Popup => format!("buttons.{code}"),
            Self::Hold(name) => format!("navi.layers.{name}.bindings.{code}"),
            Self::Set(set) => format!("navi.xhb.{}.{code}", set.key()),
            Self::Studio => format!("navi.studio.bindings.{code}"),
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
            Self::Open => "Open popup",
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
    dock: Option<DockTarget>,
    search: String,
    scroll_to_dock: bool,
    pub(crate) show_defaults: bool,
    /// Show empty LL/RR/L>R/R<L tabs instead of only sets with bindings.
    pub(crate) show_all_sets: bool,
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
    pub(crate) adding_hold: bool,
    /// Rect of the dock search box in the last frame, for headless probes.
    search_rect: Option<Rect>,
    /// Clickable callouts in draw order with their rects, rebuilt every
    /// frame; the D6 engine focuses and rings them by index.
    callout_rects: Vec<(String, Rect)>,
    /// Callout code clicked this frame, resolved to a focus index once the
    /// order above is complete.
    callout_clicked: Option<String>,
    /// Dock items in draw order with their rects, rebuilt every focus pass;
    /// Enter assigns by index without needing the draw context.
    dock_items: Vec<(String, Rect)>,
    /// Explored action already synced to the engine, so arrows never fight a
    /// click that happened frames ago.
    explored_synced: Option<String>,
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

    pub(crate) fn close_dock(&mut self) {
        self.dock = None;
        self.search.clear();
        self.explored = None;
    }

    pub(crate) fn dock_target(&self) -> Option<&DockTarget> {
        self.dock.as_ref()
    }

    /// Request a minimal page scroll that brings the dock into view. Only a
    /// click that opens the dock does this; the reserved height itself never
    /// changes.
    pub(crate) fn reveal_dock(&mut self) {
        self.scroll_to_dock = true;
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
    /// Page height above the dock and the viewport height, as last measured.
    pub fit: Option<(f32, f32)>,
    /// Content height and visible height of the dock's own scroll area.
    pub dock_scroll: Option<(f32, f32)>,
    pub callouts: Vec<(String, Rect)>,
    pub picks: Vec<(String, Rect)>,
}

const PAGE_RECTS_KEY: &str = "niri-xmb-studio-buttons-page-rects";

/// Review renders can scroll the open dock to the Desktop / Niri groups; the
/// preference is test-only and never affects the running studio.
#[cfg(test)]
const DOCK_DESKTOP_SCROLL_KEY: &str = "niri-xmb-studio-dock-desktop-scroll";

/// Rect the dock scroll area brings into view for keyboard mode. The focus
/// pass sets it when the position moves; the scroll closure consumes it, so a
/// settled focus never fights a manual scroll.
const DOCK_FOCUS_SCROLL_KEY: &str = "niri-xmb-studio-dock-focus-scroll";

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
fn combo_button_menu(
    ui: &mut Ui,
    current: &str,
    blocked: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    let mut picked = None;
    ComboBox::from_id_salt(("combo-button", current))
        .width(180.0)
        .selected_text(RichText::new(current).size(10.5))
        .show_ui(ui, |ui| {
            for (code, label) in BUTTONS {
                if blocked(code) {
                    ui.add_enabled(
                        false,
                        egui::Button::new(
                            RichText::new(format!("{code}   {label}"))
                                .monospace()
                                .size(10.5),
                        ),
                    )
                    .on_disabled_hover_text("The other combo already uses this pair");
                } else if ui
                    .selectable_label(
                        *code == current,
                        RichText::new(format!("{code}   {label}"))
                            .monospace()
                            .size(10.5),
                    )
                    .clicked()
                {
                    picked = Some(*code);
                    ui.close();
                }
            }
        });
    picked
}

/// The face label printed on the controller for a button code in the selected
/// layout. Custom codes return `?`; the raw code stays in the tooltip.
fn button_face_label(template: Template, code: &str) -> &'static str {
    match (template, code) {
        // DS4 face buttons are painted shapes on the page; text labels use the
        // position so no shape name leaks into the UI. Tooltips keep the name.
        (Template::Ds4, "BTN_SOUTH") => "Face bottom",
        (Template::Ds4, "BTN_EAST") => "Face right",
        (Template::Ds4, "BTN_WEST") => "Face left",
        (Template::Ds4, "BTN_NORTH") => "Face top",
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
        (_, "BTN_DPAD_UP") => "D-pad up",
        (_, "BTN_DPAD_DOWN") => "D-pad down",
        (_, "BTN_DPAD_LEFT") => "D-pad left",
        (_, "BTN_DPAD_RIGHT") => "D-pad right",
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
fn button_full_name(template: Template, code: &str) -> &'static str {
    match (template, code) {
        (Template::Ds4, "BTN_NORTH") => "Triangle",
        (Template::Ds4, "BTN_EAST") => "Circle",
        (Template::Ds4, "BTN_SOUTH") => "Cross",
        (Template::Ds4, "BTN_WEST") => "Square",
        _ => button_face_label(template, code),
    }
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

/// The trigger's pedal role when the pointer config drives speed from it.
fn pedal_role(model: &Value, code: &str) -> Option<&'static str> {
    let pointer = &model["gamepad"]["navi"]["pointer"];
    let axis = match code {
        "BTN_TL2" => "ABS_Z",
        "BTN_TR2" => "ABS_RZ",
        _ => return None,
    };
    if pointer["decel_axis"].as_str() == Some(axis) {
        Some("Brake")
    } else if pointer["accel_axis"].as_str() == Some(axis) {
        Some("Boost")
    } else {
        None
    }
}

fn current_action(model: &Value, situation: &Situation, code: &str) -> Option<String> {
    get_path(&model["gamepad"], &situation.gamepad_path(code))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn default_action(situation: &Situation, code: &str) -> Option<String> {
    get_path(&template_model()["gamepad"], &situation.gamepad_path(code))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn hold_names(model: &Value) -> Vec<String> {
    model["gamepad"]["navi"]["layers"]
        .as_object()
        .map(|layers| layers.keys().cloned().collect())
        .unwrap_or_default()
}

fn set_has_bindings(model: &Value, set: XhbSet) -> bool {
    model["gamepad"]["navi"]["xhb"][set.key()]
        .as_object()
        .is_some_and(|bindings| !bindings.is_empty())
}

/// Tabs offered by the situation switch. L and R always show; the double-tap
/// and ordered sets show when they have a binding or the studio preference
/// asks for every set. Legacy Holds always show.
fn visible_situations(model: &Value, show_all_sets: bool) -> Vec<Situation> {
    let mut situations = vec![Situation::Desktop, Situation::Popup];
    for set in XhbSet::ALL {
        if matches!(set, XhbSet::L | XhbSet::R) || show_all_sets || set_has_bindings(model, set) {
            situations.push(Situation::Set(set));
        }
    }
    situations.extend(hold_names(model).into_iter().map(Situation::Hold));
    situations.push(Situation::Studio);
    situations
}

fn member_of(model: &Value, path: &str, code: &str) -> bool {
    codes(get_path(&model["gamepad"], path).unwrap_or(&Value::Null)).contains(code)
}

/// Trigger buttons and their axis share one physical control: a Hold may name
/// either the button code or `ABS_Z`/`ABS_RZ`, and both callouts must agree.
fn hold_aliases(code: &str) -> (&str, Option<&str>) {
    match code {
        "BTN_TL2" => ("BTN_TL2", Some("ABS_Z")),
        "BTN_TR2" => ("BTN_TR2", Some("ABS_RZ")),
        "ABS_Z" => ("ABS_Z", Some("BTN_TL2")),
        "ABS_RZ" => ("ABS_RZ", Some("BTN_TR2")),
        other => (other, None),
    }
}

fn layer_holds_code(layer: &Value, code: &str) -> bool {
    let held = codes(&layer["hold"]);
    let (first, second) = hold_aliases(code);
    held.contains(first) || second.is_some_and(|alias| held.contains(alias))
}

fn layer_binding<'a>(layer: &'a Value, code: &str) -> Option<&'a str> {
    layer["bindings"].get(code).and_then(Value::as_str)
}

/// Everything that differs from `Config::default()`: each situation cell, each
/// hold, and each press-together combo.
/// The combo array inside a `[gamepad]` value.
fn combo_value(gamepad: &Value, kind: ComboKind) -> &Value {
    let path = kind.path().trim_start_matches("gamepad.");
    get_path(gamepad, path).unwrap_or(&Value::Null)
}

fn hold_summary(template: Template, layer: &Value) -> String {
    let actions = layer["bindings"]
        .as_object()
        .map_or(0, serde_json::Map::len);
    let actions = match actions {
        0 => "no actions".to_string(),
        1 => "1 action".to_string(),
        count => format!("{count} actions"),
    };
    format!("{} · {actions}", hold_inputs_label(template, layer))
}

fn combo_names(template: Template, codes: &BTreeSet<String>) -> String {
    if codes.is_empty() {
        return "not set".to_string();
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
    pub changed: bool,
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
    let was = default_action(situation, code);
    let mut view = CalloutView {
        code: code.to_string(),
        face: face.clone(),
        main: now.as_deref().map_or_else(|| "—".to_string(), action_label),
        raw: now.clone(),
        detail: String::new(),
        badge: None,
        changed: now != was,
        dimmed: now.is_none(),
        accent: false,
        tooltip: format!("{face}  ({code})"),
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
                combos.push("open combo");
            }
            if member_of(model, "mode.toggle", code) {
                combos.push("mode toggle");
            }
            if !combos.is_empty() {
                detail.push(format!("tap · {}", combos.join(" + ")));
            }
            view.detail = detail.join(" · ");
        }
        Situation::Set(set) => {
            xhb::set_callout(&mut view, model, *set, code);
            view.raw = resolved_set_action(model, *set, code);
        }
        Situation::Popup => {
            view.tooltip = format!("{face}  ({code})\nPopup open action");
        }
        Situation::Studio => studio::studio_callout(&mut view, model, code),
        Situation::Hold(name) => {
            let layer = &model["gamepad"]["navi"]["layers"][name];
            let default_layer = &template_model()["gamepad"]["navi"]["layers"][name];
            let desktop = current_action(model, &Situation::Desktop, code);
            let desktop_label = || {
                desktop
                    .as_deref()
                    .map_or_else(|| "—".to_string(), action_label)
            };
            let held = layer_holds_code(layer, code);
            let membership_changed = codes(&layer["hold"]) != codes(&default_layer["hold"]);
            let raw_binding = layer_binding(layer, code);
            let binding = raw_binding.map(action_label);
            let default_binding = layer_binding(default_layer, code).map(action_label);
            if held {
                view.badge = Some("Held".to_string());
                view.detail = hold_label(template, layer);
                if let Some(action) = &binding {
                    view.main = action.clone();
                    view.raw = raw_binding.map(str::to_string);
                    view.accent = true;
                } else {
                    view.main = desktop_label();
                    view.raw = desktop.clone();
                    if now.is_none()
                        && let Some(role) = pedal_role(model, code)
                    {
                        view.main = role.to_string();
                        view.raw = None;
                    }
                }
                view.dimmed = binding.is_none() && view.main == "—";
                view.changed = membership_changed || binding != default_binding;
            } else if let Some(action) = &binding {
                view.main = action.clone();
                view.raw = raw_binding.map(str::to_string);
                view.dimmed = false;
                view.accent = true;
                view.detail = hold_label(template, layer);
                view.changed = binding != default_binding;
            } else {
                view.main = desktop_label();
                view.raw = desktop;
                view.detail = "(Desktop)".to_string();
                view.dimmed = true;
                view.changed = membership_changed || default_binding.is_some();
            }
            view.tooltip = format!("{face}  ({code})\n{}", situation.label(template, model));
        }
    }
    if let Some(role) = pedal_role(model, code)
        && matches!(situation, Situation::Popup)
        && now.is_none()
    {
        view.main = role.to_string();
        view.dimmed = false;
    }
    view
}

/// One cell of a cross group after the model is resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CrossCellView {
    pub code: &'static str,
    pub action: String,
    /// Full action and printed name, for the cell tooltip.
    pub tooltip: String,
    pub changed: bool,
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
    let face = button_full_name(template, code);
    let tooltip = if view.main == "—" {
        format!("{face} ({code})\nNo action")
    } else {
        format!("{face} ({code})\n{}", view.main)
    };
    CrossCellView {
        code,
        action: view
            .raw
            .as_deref()
            .map_or_else(|| view.main.clone(), action_cell_label),
        tooltip,
        changed: view.changed,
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
    let summary = dpad_summary(situation, &actions);
    cross_view(template, model, situation, DPAD, summary)
}

/// The face group: same cross geometry as the D-pad, on the opposite side.
pub(crate) fn face_view(template: Template, model: &Value, situation: &Situation) -> CrossView {
    cross_view(template, model, situation, FACE, String::new())
}

fn dpad_summary(situation: &Situation, actions: &[String]) -> String {
    if actions.iter().all(|action| action == "—") {
        return "—".to_string();
    }
    let popup = matches!(situation, Situation::Popup);
    let arrows = if popup {
        ["Select up", "Select left", "Select right", "Select down"]
    } else {
        ["Up", "Left", "Right", "Down"]
    };
    if actions
        .iter()
        .zip(arrows)
        .all(|(action, arrow)| action == arrow)
    {
        return if popup {
            "Select up / down / left / right".to_string()
        } else {
            "Arrow keys".to_string()
        };
    }
    let workspace = [
        "Previous window",
        "Previous workspace",
        "Next workspace",
        "Next window",
    ];
    if actions
        .iter()
        .zip(workspace)
        .all(|(action, expected)| action == expected)
    {
        return "Workspace left / right · Window up / down".to_string();
    }
    let window = [
        "Column left",
        "Move window to previous workspace",
        "Move window to next workspace",
        "Column right",
    ];
    if actions
        .iter()
        .zip(window)
        .all(|(action, expected)| action == expected)
    {
        return "Column up / down · Window to workspace left / right".to_string();
    }
    let monitor = [
        "Move window to previous monitor",
        "Previous monitor",
        "Next monitor",
        "Move window to next monitor",
    ];
    if actions
        .iter()
        .zip(monitor)
        .all(|(action, expected)| action == expected)
    {
        return "Move window up / down · Focus monitor left / right".to_string();
    }
    String::new()
}

/// The action list the dock offers for a situation.
pub(crate) fn picker_groups(
    situation: &Situation,
) -> &'static [(&'static str, &'static [&'static str])] {
    match situation {
        Situation::Popup => POPUP_GROUPS,
        Situation::Desktop | Situation::Hold(_) | Situation::Set(_) | Situation::Studio => {
            DESKTOP_GROUPS
        }
    }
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
        return Some("gamepad.mode.toggle must differ from gamepad.open_combo".to_string());
    }
    None
}

/// A hold seeded from one input, or `None` when that single-input hold already
/// exists (the daemon rejects equal hold sets).
pub(crate) fn new_hold_seed(model: &Value, code: &str) -> Option<(String, Value)> {
    if hold_names(model).iter().any(|name| {
        codes(&model["gamepad"]["navi"]["layers"][name]["hold"])
            == BTreeSet::from([code.to_string()])
    }) {
        return None;
    }
    if gamepad_hold_input(code).is_err() {
        return None;
    }
    let mut name = "hold".to_string();
    let mut suffix = 1;
    while model["gamepad"]["navi"]["layers"]
        .as_object()
        .is_some_and(|layers| layers.contains_key(&name))
    {
        name = format!("hold{suffix}");
        suffix += 1;
    }
    Some((
        name,
        json!({ "hold": [code], "hold_axes": [], "bindings": {} }),
    ))
}

fn hold_input_options(model: &Value) -> Vec<(&'static str, String)> {
    let mut options = Vec::new();
    for (code, label) in BUTTONS {
        if new_hold_seed(model, code).is_some() {
            options.push((*code, (*label).to_string()));
        }
    }
    for axis in HOLD_AXES {
        if new_hold_seed(model, axis).is_some() {
            options.push((*axis, axis_label(Template::Xbox, axis)));
        }
    }
    options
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
    if matches!(situation, Situation::Set(_)) && matches!(code, "BTN_TL" | "BTN_TR") {
        return;
    }
    let path = situation.binding_path(code);
    let (table, _) = path.rsplit_once('.').expect("binding paths end in a code");
    match choice {
        PickerChoice::Nothing => remove_map_key(model, table, code),
        PickerChoice::Action(action) => set_map_value(model, table, code, &action),
        PickerChoice::Default => {
            let action = default_action(situation, code);
            set_or_remove(model, table, code, action.as_deref());
        }
    }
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
        self.buttons.callout_rects.clear();
        self.buttons.callout_clicked = None;
        if !self.buttons.lines_loaded {
            self.buttons.show_lines = crate::prefs::load_show_lines();
            self.buttons.lines_loaded = true;
        }
        self.buttons
            .refresh_changes(self.template, self.model_revision, &self.model);
        self.buttons_header(ui);
        self.press_together_row(ui);
        self.situation_switch(ui);
        self.buttons_stage(ui, live);
        self.callouts_focus_pass(ui);
        if let Some(code) = crate::widgets::take_tag_click(ui.ctx()) {
            self.open_modifier_page(&code);
        }
        ui.add_space(6.0);
        self.buttons_dock(ui);
        self.dock_focus_pass(ui);
        ui.add_space(4.0);
        // Consumed, not just pressed: Esc backs out one level per press, so a
        // dock close must not also cancel the Hold panel or keyboard mode.
        if self.buttons.dock.is_some()
            && ui
                .ctx()
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            let was_button = matches!(self.buttons.dock, Some(DockTarget::Button { .. }));
            self.buttons.close_dock();
            if was_button {
                self.deselect_control();
            }
        }
        // The ghost follows the pointer while a button or action is dragged,
        // so the drag is visible on every side of the page.
        let drag_label = if let Some(action) = egui::DragAndDrop::payload::<DragAction>(ui.ctx()) {
            Some(action_label(&action.0))
        } else if let Some(button) = egui::DragAndDrop::payload::<DragButton>(ui.ctx()) {
            Some(format!(
                "{} · {}",
                button_face_label(self.template, &button.0),
                button_full_name(self.template, &button.0)
            ))
        } else {
            None
        };
        if let Some(label) = drag_label {
            drag_chip(ui.ctx(), &label);
        } else {
            clear_drag_chip(ui.ctx());
        }
    }

    fn buttons_header(&mut self, ui: &mut Ui) {
        let count = self.buttons.changes.len();
        let title = match count {
            0 => "Defaults · 0 changes".to_string(),
            1 => "Defaults · 1 change".to_string(),
            count => format!("Defaults · {count} changes"),
        };
        ui.horizontal(|ui| {
            if chip_button(ui, &title, count > 0).clicked() {
                self.buttons.show_defaults = !self.buttons.show_defaults;
            }
            if tt(ui.button("Show"), "ui.buttons.show_defaults").clicked() {
                self.buttons.show_defaults = !self.buttons.show_defaults;
            }
            if tt(ui.button("Reset all"), "ui.buttons.reset_all").clicked() {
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
            if lines.clicked() {
                self.buttons.show_lines = !self.buttons.show_lines;
                crate::prefs::store_show_lines(self.buttons.show_lines);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let current = requested_hints(&self.model);
                let selected_label = HINT_OPTIONS
                    .iter()
                    .find(|(value, _)| *value == current)
                    .map(|(_, label)| *label)
                    .unwrap_or("Auto");
                ComboBox::from_id_salt("buttons-layout")
                    .width(92.0)
                    .selected_text(RichText::new(selected_label).size(10.5))
                    .show_ui(ui, |ui| {
                        for (value, label) in HINT_OPTIONS {
                            if ui.selectable_label(current == value, label).clicked() {
                                self.set_hints(value);
                            }
                        }
                    });
                ui.label(
                    RichText::new(i18n::label_for_key("ui.buttons.layout", "Layout"))
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
            });
        });
        if self.buttons.show_defaults {
            self.defaults_panel(ui);
        }
        ui.add_space(2.0);
    }

    /// What the mode-toggle combo does, for its chip tooltip.
    fn mode_note(&self) -> String {
        let toggle = combo_label(self.template, &self.model["gamepad"]["mode"]["toggle"]);
        if toggle == "not set" {
            i18n::label_for_key(
                "ui.buttons.game_mode_off",
                "No mode switch set: the pad always uses these Desktop bindings.",
            )
            .to_string()
        } else {
            format!(
                "{}: in Game mode the pad controls the game and these bindings are off; press it again for Desktop mode.",
                i18n::label_for_key(
                    "ui.buttons.game_mode_only",
                    "Press {toggle} together to switch mode",
                )
                .replace("{toggle}", &toggle)
            )
        }
    }

    fn defaults_panel(&mut self, ui: &mut Ui) {
        let changes = self.buttons.changes.clone();
        let mut revert = None;
        let frame = card_frame().inner_margin(egui::Margin::symmetric(10, 8));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            if changes.is_empty() {
                ui.label(
                    RichText::new("All bindings, holds, and combos match the defaults.")
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
                return;
            }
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
                    if ui.small_button("Revert").clicked() {
                        revert = Some(index);
                    }
                });
            }
        });
        if let Some(index) = revert {
            revert_change(&mut self.model, &changes[index]);
        }
    }

    /// Select a situation tab by index, from a pointer click or Enter on a
    /// focused tab. Out-of-range indices are ignored.
    pub(crate) fn activate_situation_tab(&mut self, index: usize) {
        let situations = visible_situations(&self.model, self.buttons.show_all_sets);
        if let Some(situation) = situations.get(index) {
            self.buttons.situation = situation.clone();
            self.buttons.adding_hold = false;
        }
        self.follow_dock_to_situation();
    }

    /// The dock follows the visible situation instead of keeping the one
    /// that was active when it opened.
    fn follow_dock_to_situation(&mut self) {
        if let Some(DockTarget::Button { code, .. }) = self.buttons.dock.clone() {
            self.buttons.dock = Some(DockTarget::Button {
                code,
                situation: self.buttons.situation.clone(),
            });
        }
    }

    fn situation_switch(&mut self, ui: &mut Ui) {
        self.xhb_controls(ui);
        let situations = visible_situations(&self.model, self.buttons.show_all_sets);
        if !situations.contains(&self.buttons.situation) {
            // A set tab disappears when its last binding is removed or
            // "Show all sets" turns off. Return the page to Base.
            self.buttons.situation = Situation::Desktop;
            if let Some(DockTarget::Button { code, .. }) = self.buttons.dock.clone() {
                self.buttons.dock = Some(DockTarget::Button {
                    code,
                    situation: Situation::Desktop,
                });
            }
        }
        let mut labels = situations
            .iter()
            .map(|situation| situation.label(self.template, &self.model))
            .collect::<Vec<_>>();
        let mut tooltips = situations
            .iter()
            .map(|situation| match situation {
                Situation::Desktop => {
                    "Desktop bindings used when no popup or shoulder set is active.".to_string()
                }
                Situation::Popup => "Actions used while the popup is open.".to_string(),
                Situation::Studio => {
                    "Bindings used while the config studio window is focused.".to_string()
                }
                Situation::Set(set) => match set {
                    XhbSet::L => "Hold L1.",
                    XhbSet::R => "Hold R1.",
                    XhbSet::Ll => "Tap L1, release, then hold L1.",
                    XhbSet::Rr => "Tap R1, release, then hold R1.",
                    XhbSet::LThenR => "Hold L1, then R1.",
                    XhbSet::RThenL => "Hold R1, then L1.",
                }
                .to_string(),
                Situation::Hold(name) => {
                    let layer = &self.model["gamepad"]["navi"]["layers"][name];
                    format!(
                        "Legacy Hold: {}. A shoulder set overrides it.",
                        hold_label(self.template, layer)
                    )
                }
            })
            .collect::<Vec<_>>();
        labels.push("+ Hold".to_string());
        tooltips.push("Create a Hold from one input.".to_string());
        let selected = situations
            .iter()
            .position(|situation| *situation == self.buttons.situation)
            .unwrap_or(0);
        let mut group_starts = vec![2];
        if let Some(index) = situations
            .iter()
            .position(|situation| matches!(situation, Situation::Hold(_)))
        {
            group_starts.push(index);
        }
        let mut marks = self.tab_marks(&situations);
        marks.push(Vec::new());
        let (clicked, rects) = segmented_tabs_marked(
            ui,
            "buttons-situation",
            &labels,
            selected,
            &group_starts,
            &tooltips,
            &marks,
        );
        self.buttons.tab_rects = situations.iter().cloned().zip(rects).collect();
        self.focus
            .register(FocusRegion::Situations, situations.len());
        for (item, situation) in situations.iter().enumerate() {
            if self.focus.focused(FocusRegion::Situations, item)
                && let Some((_, rect)) = self
                    .buttons
                    .tab_rects
                    .iter()
                    .find(|(tab, _)| tab == situation)
            {
                paint_focus_ring(ui, *rect);
                break;
            }
        }
        if let Some(index) = clicked {
            if index == labels.len() - 1 {
                self.buttons.adding_hold = true;
                self.follow_dock_to_situation();
            } else {
                self.focus.focus(FocusRegion::Situations, index);
                self.activate_situation_tab(index);
            }
        }
        if self.buttons.adding_hold {
            let options = hold_input_options(&self.model);
            let mut seeded = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("First hold input")
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
                ui.menu_button("Choose input", |ui| {
                    if options.is_empty() {
                        ui.label(
                            RichText::new("Every input already holds a single-input Hold")
                                .size(10.5)
                                .color(TEXT_MUTED),
                        );
                    }
                    for (code, label) in &options {
                        if ui
                            .button(
                                RichText::new(format!("{label}   {code}"))
                                    .size(10.5)
                                    .monospace(),
                            )
                            .clicked()
                        {
                            seeded = Some(*code);
                            ui.close();
                        }
                    }
                });
                if ui.small_button("Cancel").clicked() {
                    self.buttons.adding_hold = false;
                }
            });
            if let Some(code) = seeded
                && let Some((name, layer)) = new_hold_seed(&self.model, code)
            {
                set_json_path(
                    &mut self.model,
                    &format!("gamepad.navi.layers.{name}"),
                    layer,
                );
                self.buttons.situation = Situation::Hold(name);
                self.buttons.adding_hold = false;
            }
        }
        if let Situation::Hold(name) = &self.buttons.situation {
            self.show_errors_for_prefix(ui, &format!("gamepad.navi.layers.{name}"));
        } else if matches!(self.buttons.situation, Situation::Studio) {
            self.show_errors_for_prefix(ui, "gamepad.navi.studio");
        } else {
            self.show_errors_for_prefix(ui, "gamepad.buttons");
        }
        self.studio_header(ui);
        ui.add_space(self.lane_space());
    }

    fn buttons_stage(&mut self, ui: &mut Ui, live: &GamepadLiveView) {
        if let Situation::Set(set) = self.buttons.situation {
            self.set_grid(ui, set);
            return;
        }
        let width = ui.available_width();
        if width >= 820.0 {
            let gap = 10.0;
            let center = (width * 0.3).clamp(280.0, 340.0);
            let side = ((width - center - gap * 2.0) * 0.5).clamp(240.0, 300.0);
            let mut drawn = None;
            ui.horizontal_top(|ui| {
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
    }

    /// Left column, top to bottom: trigger, bumper, D-pad group, L stick, L3,
    /// and the paddles when they carry a binding.
    fn left_column(&mut self, ui: &mut Ui) {
        for code in LEFT_SHOULDERS {
            let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
            let response = self.draw_callout(ui, &view, false);
            self.record_and_click(ui.ctx(), &response, &view.code);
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
            let response = self.draw_callout(ui, &view, true);
            self.record_and_click(ui.ctx(), &response, &view.code);
        }
        self.face_group(ui);
        self.stick_row(ui, false, true);
        self.stick_click_row(ui, "BTN_THUMBR", true);
    }

    fn stick_click_row(&mut self, ui: &mut Ui, code: &'static str, mirrored: bool) {
        let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
        let response = self.draw_callout(ui, &view, mirrored);
        self.record_and_click(ui.ctx(), &response, &view.code);
    }

    fn stick_row(&mut self, ui: &mut Ui, left: bool, mirrored: bool) {
        let face = if left { "L stick" } else { "R stick" };
        let roles = stick_roles(&self.model, &self.buttons.situation, left);
        let view = CalloutView {
            code: String::new(),
            face: face.to_string(),
            main: roles.main,
            raw: None,
            detail: roles.detail,
            badge: None,
            changed: false,
            dimmed: roles.dimmed,
            accent: false,
            tooltip: format!("{face}\n{}", roles.tooltip),
        };
        let response = self.draw_callout(ui, &view, mirrored);
        record_callout_rect(ui.ctx(), face, response.rect);
    }

    fn paddle_rows(&mut self, ui: &mut Ui) {
        let selected = self.selected_code();
        let situation = self.buttons.situation.clone();
        let paddles = PADDLES
            .iter()
            .copied()
            .filter(|code| {
                current_action(&self.model, &situation, code).is_some() || selected == Some(*code)
            })
            .collect::<Vec<_>>();
        for code in paddles {
            let view = callout_view(self.template, &self.model, &situation, code);
            let response = self.draw_callout(ui, &view, false);
            self.record_and_click(ui.ctx(), &response, &view.code);
        }
    }

    fn draw_callout(&self, ui: &mut Ui, view: &CalloutView, mirrored: bool) -> egui::Response {
        let selected = self.selected_code().is_some_and(|code| code == view.code);
        let tag = (!view.code.is_empty())
            .then(|| self.modifier_tag(&view.code))
            .flatten();
        let color = links::modifier_color(&view.code);
        let response = callout_row(
            ui,
            &Callout {
                code: &view.code,
                face: &view.face,
                main: &view.main,
                detail: &view.detail,
                badge: view.badge.as_deref(),
                changed: view.changed,
                dimmed: view.dimmed,
                accent: view.accent,
                modifier: tag.as_deref().map(|text| ModTag { text, color }),
                selected,
                mirrored,
                tooltip: &view.tooltip,
            },
        );
        if response.hovered() && !view.code.is_empty() {
            set_hover_code(ui.ctx(), &view.code);
        }
        response
    }

    fn record_and_click(&mut self, ctx: &egui::Context, response: &egui::Response, code: &str) {
        record_callout_rect(ctx, code, response.rect);
        self.buttons
            .callout_rects
            .push((code.to_string(), response.rect));
        if let Some(action) = response.dnd_release_payload::<DragAction>() {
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
        if response.clicked() {
            self.buttons.callout_clicked = Some(code.to_string());
            self.handle_code_click(code);
        }
    }

    /// Register the callouts drawn this frame, sync a click to its index, and
    /// ring the focused one. Runs after the stage so the order is complete.
    fn callouts_focus_pass(&mut self, ui: &mut Ui) {
        self.focus
            .register(FocusRegion::Callouts, self.buttons.callout_rects.len());
        if let Some(code) = self.buttons.callout_clicked.clone()
            && let Some(index) = self
                .buttons
                .callout_rects
                .iter()
                .position(|(drawn, _)| drawn == &code)
        {
            self.focus.focus(FocusRegion::Callouts, index);
        }
        for (index, (_, rect)) in self.buttons.callout_rects.iter().enumerate() {
            if self.focus.focused(FocusRegion::Callouts, index) {
                paint_focus_ring(ui, *rect);
                break;
            }
        }
    }

    /// Open or close the dock for the callout at `index`, like a click.
    pub(crate) fn activate_callout(&mut self, index: usize) {
        if let Some((code, _)) = self.buttons.callout_rects.get(index) {
            let code = code.clone();
            self.handle_code_click(&code);
        }
    }

    /// Register the dock items drawn this frame, sync a fresh explore to its
    /// index, and ring the focused one. Runs after the dock so the recorded
    /// order is complete.
    fn dock_focus_pass(&mut self, ui: &mut Ui) {
        let rects = page_rects(ui.ctx());
        let items = dock_focus_items(&rects);
        self.focus.register(FocusRegion::Dock, items.len());
        self.buttons.dock_items = items
            .iter()
            .map(|(key, rect)| (key.to_string(), *rect))
            .collect();
        if self.buttons.explored != self.buttons.explored_synced {
            self.buttons.explored_synced = self.buttons.explored.clone();
            if let Some(explored) = &self.buttons.explored
                && let Some(index) = items.iter().position(|(key, _)| key == explored)
            {
                self.focus.focus(FocusRegion::Dock, index);
            }
        }
        if let Some(FocusPosition(FocusRegion::Dock, index)) = self.focus.current()
            && let Some((_, rect)) = items.get(index)
        {
            // The ring paints outside the dock's scroll area, so skip it while
            // the item is scrolled out of the dock box.
            let visible = rects.dock.is_some_and(|dock| dock.intersects(*rect));
            if visible {
                paint_focus_ring(ui, *rect);
                if !self.focus.position_unchanged() {
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(egui::Id::new(DOCK_FOCUS_SCROLL_KEY), Some(*rect));
                    });
                }
            }
        }
    }

    /// Assign the dock item at `index`, like a right-click: Nothing and
    /// Default run their header choice, an action assigns it. The dock stays
    /// open, like a pick. Button docks only; anything else has no items.
    pub(crate) fn activate_dock_item(&mut self, index: usize) {
        let Some(DockTarget::Button { code, situation }) = self.buttons.dock.clone() else {
            return;
        };
        let Some((key, _)) = self.buttons.dock_items.get(index) else {
            return;
        };
        let choice = match key.as_str() {
            "nothing" => PickerChoice::Nothing,
            "default" => PickerChoice::Default,
            action => PickerChoice::Action(action.to_string()),
        };
        apply_picker_choice(&mut self.model, &situation, &code, choice);
        select_code_for(self, &code);
    }

    /// Two-click edit: a click opens the dock for that control, and a second
    /// click on the same control closes it. Esc does the same.
    fn handle_code_click(&mut self, code: &str) {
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
        self.buttons.reveal_dock();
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
        self.buttons.reveal_dock();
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
        self.draw_cross(ui, "Face buttons", &view, &marks, true, FACE);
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
            tooltip: &view.cells[index].tooltip,
            changed: view.cells[index].changed,
            dimmed: view.cells[index].dimmed,
            selected: selected == Some(view.cells[index].code),
        });
        let outcome = cross_group(
            ui,
            &CrossGroup {
                title,
                summary: &view.summary,
                cells,
                mirrored,
            },
        );
        record_callout_rect(ui.ctx(), title, outcome.response.rect);
        for (index, rect) in outcome.cell_rects.iter().enumerate() {
            record_callout_rect(ui.ctx(), view.cells[index].code, *rect);
        }
        if let Some((index, action)) = outcome.dropped {
            let situation = self.buttons.situation.clone();
            apply_picker_choice(
                &mut self.model,
                &situation,
                codes[index],
                PickerChoice::Action(action),
            );
            select_code_for(self, codes[index]);
            self.buttons.retarget_dock(codes[index], &situation);
        } else if let Some(index) = outcome.clicked {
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
                let tooltip = if view.detail.is_empty() {
                    view.tooltip.clone()
                } else {
                    format!("{}\n{}", view.tooltip, view.detail)
                };
                let response = stacked_callout(
                    &mut columns[index],
                    &Callout {
                        code: &view.code,
                        face: &view.face,
                        main: &view.main,
                        detail: &view.detail,
                        badge: view.badge.as_deref(),
                        changed: view.changed,
                        dimmed: view.dimmed,
                        accent: view.accent,
                        modifier: None,
                        selected,
                        mirrored: false,
                        tooltip: &tooltip,
                    },
                );
                if response.hovered() && !view.code.is_empty() {
                    set_hover_code(&ctx, &view.code);
                }
                responses.push((view.code.clone(), response));
            }
        });
        for (code, response) in responses {
            self.record_and_click(&ctx, &response, &code);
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
                                "Select a control on the drawing to see its actions.",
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
                    child.scroll_to_rect(*rect, None);
                }
                if let Some(rect) = child.ctx().data_mut(|data| {
                    data.remove_temp::<Option<Rect>>(egui::Id::new(DOCK_FOCUS_SCROLL_KEY))
                        .flatten()
                }) {
                    child.scroll_to_rect(rect, None);
                }
            });
        record_dock_scroll(ui.ctx(), scroll.content_size.y, scroll.inner_rect.height());
        if self.buttons.scroll_to_dock {
            ui.scroll_to_rect(rect, None);
            self.buttons.scroll_to_dock = false;
        }
    }

    fn dock_button(&mut self, ui: &mut Ui, code: &str, situation: &Situation) {
        let face = button_face_label(self.template, code);
        let full = button_full_name(self.template, code);
        let mut close = false;
        let mut reset = false;
        let selects_sets =
            matches!(situation, Situation::Set(_)) && matches!(code, "BTN_TL" | "BTN_TR");
        let current = current_action(&self.model, situation, code);
        let default = default_action(situation, code);
        let mut choice = None;
        let mut make_hold = false;
        let can_hold =
            matches!(situation, Situation::Desktop) && new_hold_seed(&self.model, code).is_some();
        // One header row: the control, the search box and the three standing
        // choices on the left, Reset and Close on the right.
        ui.horizontal(|ui| {
            let is_face = matches!(code, "BTN_NORTH" | "BTN_EAST" | "BTN_SOUTH" | "BTN_WEST");
            if is_face {
                // One painted mark only: the printed face letter would repeat
                // the mark for Xbox and Switch layouts.
                let (mark_rect, mark_response) =
                    ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                face_mark(self.template, code).paint(ui.painter(), mark_rect.center(), 13.0, TEXT);
                mark_response.on_hover_text(format!("{full}  ({code})"));
            } else {
                ui.label(RichText::new(face).size(12.0).strong())
                    .on_hover_text(format!("{full}  ({code})"));
            }
            ui.label(
                RichText::new(situation.label(self.template, &self.model))
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
            if !selects_sets {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.buttons.search)
                        .hint_text(i18n::label_for_key("ui.buttons.search", "Search actions"))
                        .desired_width(180.0),
                );
                self.buttons.search_rect = Some(search.rect);
                let nothing = ui.button(removal_label(situation));
                record_pick_rect(ui.ctx(), "dock:nothing", nothing.rect);
                if nothing.clicked() {
                    choice = Some(PickerChoice::Nothing);
                }
                let default_text = default.as_deref().map_or_else(
                    || default_removal_label(situation).to_string(),
                    |action| format!("Default: {}", action_label(action)),
                );
                let default_button = ui.button(RichText::new(default_text).size(10.5));
                record_pick_rect(ui.ctx(), "dock:default", default_button.rect);
                if default_button.clicked() {
                    choice = Some(PickerChoice::Default);
                }
                if can_hold
                    && ui
                        .button("Use as Hold…")
                        .on_hover_text("Creates a Hold with this button as its input")
                        .clicked()
                {
                    make_hold = true;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Close").clicked() {
                    close = true;
                }
                if !selects_sets
                    && ui
                        .small_button(format!("Reset {face} to defaults"))
                        .clicked()
                {
                    reset = true;
                }
            });
        });
        ui.add_space(2.0);
        if selects_sets {
            ui.label("This button selects sets. Edit its unused tap in Base.");
            if close {
                self.buttons.close_dock();
            }
            return;
        }
        if matches!(
            situation,
            Situation::Set(_) | Situation::Hold(_) | Situation::Studio
        ) {
            let (action, source) = fallback_text(&self.model, self.template, situation, code)
                .unwrap_or_else(|| ("nothing".to_string(), "Base".to_string()));
            let text = i18n::label_for_key(
                "ui.buttons.falls_back_to",
                "Falls back to: {action} ({source})",
            )
            .replace("{action}", &action)
            .replace("{source}", &source);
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
        if let Situation::Hold(name) = situation {
            self.show_errors_for_prefix(ui, &format!("gamepad.navi.layers.{name}"));
        }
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
        } else if make_hold && let Some((name, layer)) = new_hold_seed(&self.model, code) {
            set_json_path(
                &mut self.model,
                &format!("gamepad.navi.layers.{name}"),
                layer,
            );
            self.buttons.situation = Situation::Hold(name.clone());
            let situation = self.buttons.situation.clone();
            self.buttons.open_dock_code(code, situation);
            self.buttons.reveal_dock();
        } else if close {
            self.buttons.close_dock();
            self.deselect_control();
        }
    }

    fn dock_combo(&mut self, ui: &mut Ui, kind: ComboKind) {
        let other = codes(combo_value(&self.model["gamepad"], kind.other()));
        let codes = combo_value(&self.model["gamepad"], kind)
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut first = codes
            .first()
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut second = codes
            .get(1)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut close = false;
        let mut clear = false;
        let mut apply = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(kind.label()).size(12.0).strong());
            ui.label(
                RichText::new("Both buttons pressed together")
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Close").clicked() {
                    close = true;
                }
            });
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("First").size(10.5).color(TEXT_MUTED));
            let current = first.clone();
            let partner = second.clone();
            if let Some(code) = combo_button_menu(ui, &current, |candidate| {
                !partner.is_empty()
                    && BTreeSet::from([candidate.to_string(), partner.clone()]) == other
            }) {
                first = code.to_string();
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Second").size(10.5).color(TEXT_MUTED));
            let current = second.clone();
            let partner = first.clone();
            if let Some(code) = combo_button_menu(ui, &current, |candidate| {
                !partner.is_empty()
                    && BTreeSet::from([candidate.to_string(), partner.clone()]) == other
            }) {
                second = code.to_string();
            }
        });
        let error = combo_draft_error(&first, &second, &other);
        if let Some(error) = &error {
            ui.label(RichText::new(error).size(10.0).color(WARN));
        } else {
            ui.add_space(14.0);
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(error.is_none(), egui::Button::new("Apply"))
                .clicked()
            {
                apply = true;
            }
            if ui.button("Cancel").clicked() {
                close = true;
            }
            if ui.small_button("Clear").clicked() {
                clear = true;
            }
        });
        if clear {
            set_json_path(&mut self.model, kind.path(), json!([]));
            self.buttons.close_dock();
        } else if apply {
            set_json_path(&mut self.model, kind.path(), json!([first, second]));
            self.buttons.close_dock();
        } else if close {
            self.buttons.close_dock();
        }
    }

    fn reset_code_to_defaults(&mut self, code: &str) {
        for situation in [Situation::Desktop, Situation::Popup] {
            let default = default_action(&situation, code);
            set_or_remove(
                &mut self.model,
                match &situation {
                    Situation::Desktop => "gamepad.navi.bindings",
                    Situation::Popup => "gamepad.buttons",
                    Situation::Hold(_) | Situation::Set(_) | Situation::Studio => unreachable!(),
                },
                code,
                default.as_deref(),
            );
        }
        for set in XhbSet::ALL {
            apply_picker_choice(
                &mut self.model,
                &Situation::Set(set),
                code,
                PickerChoice::Default,
            );
        }
        apply_picker_choice(
            &mut self.model,
            &Situation::Studio,
            code,
            PickerChoice::Default,
        );
        let names = hold_names(&self.model);
        for name in names {
            let default = get_path(
                &template_model()["gamepad"]["navi"]["layers"][&name]["bindings"],
                code,
            )
            .and_then(Value::as_str)
            .map(str::to_string);
            let path = format!("gamepad.navi.layers.{name}.bindings");
            set_or_remove(&mut self.model, &path, code, default.as_deref());
        }
    }

    fn press_together_row(&mut self, ui: &mut Ui) {
        let open = codes(&self.model["gamepad"]["open_combo"]);
        let toggle = codes(&self.model["gamepad"]["mode"]["toggle"]);
        let full = !open.is_empty() && !toggle.is_empty();
        let mut edit = None;
        let mut add = false;
        let mut threshold = self.model["gamepad"]["navi"]["pointer"]["trigger_threshold"]
            .as_f64()
            .unwrap_or(defaults::trigger_threshold());
        let mut threshold_changed = false;
        let mode_note = self.mode_note();
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Press together")
                    .size(11.0)
                    .strong()
                    .color(TEXT_MUTED),
            );
            for (kind, codes) in [(ComboKind::Open, &open), (ComboKind::Toggle, &toggle)] {
                let text = if codes.is_empty() {
                    format!("{} · not set", kind.label())
                } else {
                    format!("{} · {}", combo_names(self.template, codes), kind.label())
                };
                let chip = chip_button(ui, &text, !codes.is_empty());
                let chip = if kind == ComboKind::Toggle {
                    chip.on_hover_text(&mode_note)
                } else {
                    chip
                };
                if chip.clicked() {
                    edit = Some(kind);
                }
            }
            let add_button = ui.add_enabled(!full, egui::Button::new("+ Add"));
            if add_button.clicked() {
                add = true;
            }
            if full {
                add_button.on_disabled_hover_text("Both combos are set");
            }
            ui.separator();
            ui.label(
                RichText::new(i18n::label_for_path(
                    "gamepad.navi.pointer.trigger_threshold",
                    "Trigger counts as held at",
                ))
                .size(10.5)
                .color(TEXT_MUTED),
            );
            threshold_changed = numeric_slider(ui, &mut threshold, TRIGGER_THRESHOLD_SPEC);
        });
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
                self.buttons.reveal_dock();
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
                self.buttons.reveal_dock();
            }
        }
    }
}

#[cfg(test)]
mod tests;
