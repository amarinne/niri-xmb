//! Dock picker visuals: a mouse, a miniature keyboard, and the fixed
//! desktop groups. Every item is clickable, draggable onto a controller
//! button, and a drop target for a dragged button.

use super::*;
use crate::keymap;
use crate::widgets::{DragAction, DragButton};
use egui::{Color32, Pos2};

/// A pick in the dock: assign an action to the button the dock is editing,
/// or assign it to another button dropped onto the item.
pub(super) enum DockPick {
    Assign(String),
    AssignTo { code: String, action: String },
}

/// Keep the first pick of a frame; later draws in the same frame are inert.
fn merge_pick(slot: &mut Option<DockPick>, candidate: Option<DockPick>) {
    if slot.is_none() {
        *slot = candidate;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

impl Arrow {
    fn direction(self) -> Vec2 {
        match self {
            Self::Up => Vec2::new(0.0, -1.0),
            Self::Down => Vec2::new(0.0, 1.0),
            Self::Left => Vec2::new(-1.0, 0.0),
            Self::Right => Vec2::new(1.0, 0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IconBase {
    WorkspacePrev,
    WorkspaceNext,
    WindowPrev,
    WindowNext,
    MonitorPrev,
    MonitorNext,
    Overview,
    Close,
}

/// A Desktop / Niri chip icon. The move family reuses a focus base and adds
/// a right-pointing arrow, so the two families stay visually related.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DesktopIcon {
    base: IconBase,
    moved: bool,
}

impl DesktopIcon {
    fn width(self) -> f32 {
        if self.moved { 24.0 } else { 18.0 }
    }
}

/// The icon for a Desktop / Niri action. `None` only for actions outside
/// the painted families; the test keeps `DESKTOP_ACTIONS` fully covered.
fn desktop_icon(action: &str) -> Option<DesktopIcon> {
    let (base, moved) = match action {
        "niri.focus-workspace-prev" => (IconBase::WorkspacePrev, false),
        "niri.focus-workspace-next" => (IconBase::WorkspaceNext, false),
        "niri.focus-window-prev" => (IconBase::WindowPrev, false),
        "niri.focus-window-next" => (IconBase::WindowNext, false),
        "niri.focus-monitor-prev" => (IconBase::MonitorPrev, false),
        "niri.focus-monitor-next" => (IconBase::MonitorNext, false),
        "niri.move-window-workspace-prev" => (IconBase::WorkspacePrev, true),
        "niri.move-window-workspace-next" => (IconBase::WorkspaceNext, true),
        "niri.move-column-left" => (IconBase::WindowPrev, true),
        "niri.move-column-right" => (IconBase::WindowNext, true),
        "niri.move-window-monitor-prev" => (IconBase::MonitorPrev, true),
        "niri.move-window-monitor-next" => (IconBase::MonitorNext, true),
        "niri.toggle-overview" | "xmb.open" => (IconBase::Overview, false),
        "niri.close-window" => (IconBase::Close, false),
        _ => return None,
    };
    Some(DesktopIcon { base, moved })
}

/// An item's painted face: text, a triangle arrow, or a Desktop icon plus
/// its label.
#[derive(Clone, Copy)]
enum Mark<'a> {
    Text(&'a str),
    Arrow(Arrow),
    Icon(DesktopIcon, &'a str),
}

fn paint_arrow(painter: &egui::Painter, rect: Rect, arrow: Arrow, color: Color32) {
    let center = rect.center();
    let radius = rect.size().min_elem() * 0.4;
    let direction = arrow.direction();
    let tip = center + direction * radius;
    let side = Vec2::new(-direction.y, direction.x) * (radius * 0.72);
    let back = center - direction * (radius * 0.55);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, back + side, back - side],
        color,
        Stroke::NONE,
    ));
}

fn paint_desktop_icon(painter: &egui::Painter, rect: Rect, icon: DesktopIcon, color: Color32) {
    let stroke = Stroke::new(1.0_f32, color);
    let base_width = if icon.moved {
        rect.width() - 7.0
    } else {
        rect.width()
    };
    let area = Rect::from_min_size(rect.min, Vec2::new(base_width, rect.height())).shrink(1.0);
    let big_top = Rect::from_center_size(
        Pos2::new(area.center().x, area.top() + area.height() * 0.30),
        Vec2::new(area.width() * 0.95, area.height() * 0.40),
    );
    let small_top = Rect::from_center_size(
        Pos2::new(area.center().x, area.top() + area.height() * 0.30),
        Vec2::new(area.width() * 0.52, area.height() * 0.30),
    );
    let big_bottom = Rect::from_center_size(
        Pos2::new(area.center().x, area.top() + area.height() * 0.70),
        Vec2::new(area.width() * 0.95, area.height() * 0.40),
    );
    let small_bottom = Rect::from_center_size(
        Pos2::new(area.center().x, area.top() + area.height() * 0.70),
        Vec2::new(area.width() * 0.52, area.height() * 0.30),
    );
    match icon.base {
        IconBase::WorkspacePrev => {
            painter.rect_stroke(big_top, 1.0, stroke, StrokeKind::Inside);
            painter.rect_stroke(small_bottom, 1.0, stroke, StrokeKind::Inside);
        }
        IconBase::WorkspaceNext => {
            painter.rect_stroke(small_top, 1.0, stroke, StrokeKind::Inside);
            painter.rect_stroke(big_bottom, 1.0, stroke, StrokeKind::Inside);
        }
        IconBase::MonitorPrev => {
            painter.rect_stroke(big_top, 1.0, stroke, StrokeKind::Inside);
            painter.rect_stroke(small_bottom, 1.0, stroke, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(area.left() + area.width() * 0.12, area.center().y),
                    Pos2::new(area.right() - area.width() * 0.12, area.center().y),
                ],
                stroke,
            );
        }
        IconBase::MonitorNext => {
            painter.rect_stroke(small_top, 1.0, stroke, StrokeKind::Inside);
            painter.rect_stroke(big_bottom, 1.0, stroke, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(area.left() + area.width() * 0.12, area.center().y),
                    Pos2::new(area.right() - area.width() * 0.12, area.center().y),
                ],
                stroke,
            );
        }
        IconBase::WindowPrev => {
            let big = Rect::from_min_size(
                Pos2::new(
                    area.left() + area.width() * 0.02,
                    area.top() + area.height() * 0.16,
                ),
                Vec2::new(area.width() * 0.58, area.height() * 0.68),
            );
            let small = Rect::from_min_size(
                Pos2::new(
                    area.left() + area.width() * 0.68,
                    area.top() + area.height() * 0.33,
                ),
                Vec2::new(area.width() * 0.30, area.height() * 0.34),
            );
            painter.rect_stroke(big, 1.0, stroke, StrokeKind::Inside);
            painter.rect_stroke(small, 1.0, stroke, StrokeKind::Inside);
        }
        IconBase::WindowNext => {
            let small = Rect::from_min_size(
                Pos2::new(
                    area.left() + area.width() * 0.02,
                    area.top() + area.height() * 0.33,
                ),
                Vec2::new(area.width() * 0.30, area.height() * 0.34),
            );
            let big = Rect::from_min_size(
                Pos2::new(
                    area.left() + area.width() * 0.40,
                    area.top() + area.height() * 0.16,
                ),
                Vec2::new(area.width() * 0.58, area.height() * 0.68),
            );
            painter.rect_stroke(small, 1.0, stroke, StrokeKind::Inside);
            painter.rect_stroke(big, 1.0, stroke, StrokeKind::Inside);
        }
        IconBase::Overview => {
            let outer = area.shrink(0.5);
            let inner = Rect::from_center_size(area.center(), area.size() * 0.48);
            painter.rect_stroke(outer, 1.0, stroke, StrokeKind::Inside);
            painter.rect_stroke(inner, 1.0, stroke, StrokeKind::Inside);
        }
        IconBase::Close => {
            let frame = area.shrink(1.0);
            painter.rect_stroke(frame, 1.0, stroke, StrokeKind::Inside);
            let inset = frame.size() * 0.28;
            let corners = [
                (frame.left_top() + inset, frame.right_bottom() - inset),
                (
                    frame.right_top() + Vec2::new(-inset.x, inset.y),
                    frame.left_bottom() + Vec2::new(inset.x, -inset.y),
                ),
            ];
            for (a, b) in corners {
                painter.line_segment([a, b], stroke);
            }
        }
    }
    if icon.moved {
        let tip = Pos2::new(rect.right(), rect.center().y);
        let base = rect.right() - 6.0;
        painter.add(egui::Shape::convex_polygon(
            vec![
                tip,
                Pos2::new(base, rect.center().y - 4.0),
                Pos2::new(base, rect.center().y + 4.0),
            ],
            color,
            Stroke::NONE,
        ));
    }
}

/// Paint one pickable item over `rect` and report a click or a button drop.
fn paint_pick(
    ui: &mut Ui,
    rect: Rect,
    response: &egui::Response,
    action: &str,
    mark: Mark<'_>,
    current: bool,
    font: f32,
) -> Option<DockPick> {
    response.dnd_set_drag_payload(DragAction(action.to_string()));
    let dropped = response
        .dnd_release_payload::<DragButton>()
        .map(|button| DockPick::AssignTo {
            code: button.0.clone(),
            action: action.to_string(),
        });
    let drop_hover = egui::DragAndDrop::payload::<DragButton>(ui.ctx()).is_some()
        && ui
            .ctx()
            .pointer_interact_pos()
            .is_some_and(|pos| rect.contains(pos));
    let boxed = !matches!(mark, Mark::Arrow(_));
    let active = current || drop_hover || response.hovered();
    let painter = ui.painter_at(rect);
    let fill = if current || drop_hover {
        Color32::from_rgba_unmultiplied(116, 162, 255, 42)
    } else if response.hovered() {
        Color32::from_rgba_unmultiplied(116, 162, 255, 18)
    } else if boxed {
        Color32::from_rgb(30, 35, 44)
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if current || drop_hover {
        Stroke::new(1.2_f32, ACCENT)
    } else if response.hovered() {
        Stroke::new(1.0_f32, Color32::from_rgb(96, 108, 128))
    } else if boxed {
        Stroke::new(1.0_f32, BORDER)
    } else {
        Stroke::NONE
    };
    if boxed || active {
        painter.rect(rect, 3.0, fill, stroke, StrokeKind::Inside);
    }
    let text_color = if current { Color32::WHITE } else { TEXT };
    match mark {
        Mark::Text(label) => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(font),
                text_color,
            );
        }
        Mark::Arrow(arrow) => {
            let color = if current || drop_hover {
                Color32::WHITE
            } else if response.hovered() {
                TEXT
            } else {
                TEXT_MUTED
            };
            paint_arrow(&painter, rect, arrow, color);
        }
        Mark::Icon(icon, label) => {
            let icon_rect = Rect::from_min_size(
                Pos2::new(rect.left() + 7.0, rect.center().y - 6.0),
                Vec2::new(icon.width(), 12.0),
            );
            paint_desktop_icon(&painter, icon_rect, icon, text_color);
            painter.text(
                Pos2::new(icon_rect.right() + 5.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(font),
                text_color,
            );
        }
    }
    let response = response.clone().on_hover_text(action_label(action));
    if dropped.is_some() {
        dropped
    } else if response.clicked() {
        Some(DockPick::Assign(action.to_string()))
    } else {
        None
    }
}

/// One pickable item in a flowing layout.
fn chip_pick(
    ui: &mut Ui,
    action: &str,
    label: &str,
    current: &str,
    width: f32,
) -> Option<DockPick> {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click_and_drag());
    paint_pick(
        ui,
        rect,
        &response,
        action,
        Mark::Text(label),
        action == current,
        9.0,
    )
}

/// One pickable chip with a painted Desktop icon on its left.
fn icon_chip_pick(
    ui: &mut Ui,
    action: &str,
    label: &str,
    icon: DesktopIcon,
    current: &str,
    width: f32,
) -> Option<DockPick> {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click_and_drag());
    paint_pick(
        ui,
        rect,
        &response,
        action,
        Mark::Icon(icon, label),
        action == current,
        9.0,
    )
}

/// One pickable zone of a visual layout (mouse body, keyboard cap).
fn zone_pick(
    ui: &mut Ui,
    id: &str,
    rect: Rect,
    action: &str,
    mark: Mark<'_>,
    current: &str,
    font: f32,
) -> Option<DockPick> {
    let response = ui.interact(
        rect,
        ui.id().with(("dock-zone", id)),
        Sense::click_and_drag(),
    );
    paint_pick(ui, rect, &response, action, mark, action == current, font)
}

fn panel_box(ui: &mut Ui, rect: Rect, title: &str) {
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        5.0,
        Color32::from_rgb(24, 28, 36),
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.top() + 6.0),
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(8.5),
        TEXT_DIM,
    );
}

/// One zone of the painted mouse. The list order is also the paint order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MouseZone {
    Left,
    Right,
    WheelUp,
    Middle,
    WheelDown,
    Forward,
    Back,
    MoveUp,
    MoveDown,
    MoveLeft,
    MoveRight,
    ScrollLeft,
    ScrollRight,
}

/// Every zone in the mouse, in paint order. The test proves this carries
/// each `MOUSE_ACTIONS` entry exactly once.
const MOUSE_ZONES: [MouseZone; 13] = [
    MouseZone::Left,
    MouseZone::Right,
    MouseZone::WheelUp,
    MouseZone::Middle,
    MouseZone::WheelDown,
    MouseZone::Forward,
    MouseZone::Back,
    MouseZone::MoveUp,
    MouseZone::MoveDown,
    MouseZone::MoveLeft,
    MouseZone::MoveRight,
    MouseZone::ScrollLeft,
    MouseZone::ScrollRight,
];

impl MouseZone {
    fn action(self) -> &'static str {
        match self {
            Self::Left => "pointer.left",
            Self::Right => "pointer.right",
            Self::WheelUp => "pointer.scroll-up",
            Self::Middle => "pointer.middle",
            Self::WheelDown => "pointer.scroll-down",
            Self::Forward => "pointer.forward",
            Self::Back => "pointer.back",
            Self::MoveUp => "pointer.move-up",
            Self::MoveDown => "pointer.move-down",
            Self::MoveLeft => "pointer.move-left",
            Self::MoveRight => "pointer.move-right",
            Self::ScrollLeft => "pointer.scroll-left",
            Self::ScrollRight => "pointer.scroll-right",
        }
    }

    fn mark(self) -> Mark<'static> {
        match self {
            Self::Left => Mark::Text("M1"),
            Self::Right => Mark::Text("M2"),
            Self::Middle => Mark::Text("M3"),
            Self::Forward => Mark::Text("M5"),
            Self::Back => Mark::Text("M4"),
            Self::WheelUp | Self::MoveUp => Mark::Arrow(Arrow::Up),
            Self::WheelDown | Self::MoveDown => Mark::Arrow(Arrow::Down),
            Self::MoveLeft | Self::ScrollLeft => Mark::Arrow(Arrow::Left),
            Self::MoveRight | Self::ScrollRight => Mark::Arrow(Arrow::Right),
        }
    }

    /// Body-relative geometry. Side buttons attach to the upper-left edge,
    /// the wheel sits in the middle column, and the move arrows surround
    /// the body.
    fn rect(self, body: Rect) -> Rect {
        let mid = body.center().x;
        let top = body.top();
        let left = body.left();
        let right = body.right();
        let center_y = body.center().y;
        let size =
            |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        match self {
            Self::Left => Rect::from_min_max(
                Pos2::new(left + 2.0, top + 2.0),
                Pos2::new(mid - 11.0, top + 34.0),
            ),
            Self::Right => Rect::from_min_max(
                Pos2::new(mid + 11.0, top + 2.0),
                Pos2::new(right - 2.0, top + 34.0),
            ),
            Self::WheelUp => size(mid - 11.0, top + 4.0, 22.0, 12.0),
            Self::Middle => size(mid - 11.0, top + 17.0, 22.0, 16.0),
            Self::WheelDown => size(mid - 11.0, top + 34.0, 22.0, 12.0),
            Self::Forward => size(left - 18.0, top + 18.0, 18.0, 22.0),
            Self::Back => size(left - 18.0, top + 42.0, 18.0, 22.0),
            Self::MoveUp => size(mid - 10.0, top - 18.0, 20.0, 16.0),
            Self::MoveDown => size(mid - 10.0, body.bottom() + 2.0, 20.0, 16.0),
            Self::MoveLeft => size(left - 44.0, center_y - 8.0, 20.0, 16.0),
            Self::MoveRight => size(right + 24.0, center_y - 8.0, 20.0, 16.0),
            Self::ScrollLeft => size(left - 60.0, body.bottom() + 14.0, 36.0, 18.0),
            Self::ScrollRight => size(right + 24.0, body.bottom() + 14.0, 36.0, 18.0),
        }
    }
}

/// The mouse group as a small mouse. M1/M2 are the main buttons, M3 the
/// wheel body, M5 the upper side button and M4 the lower one. The wheel has
/// painted scroll arrows, move arrows surround the body, and two small
/// arrows at the bottom scroll sideways.
fn mouse_visual(ui: &mut Ui, width: f32, current: &str) -> Option<DockPick> {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, DOCK_VISUAL_HEIGHT), Sense::hover());
    panel_box(ui, rect, "MOUSE");
    let body = Rect::from_min_size(
        Pos2::new(rect.left() + 86.0, rect.top() + 30.0),
        Vec2::new(76.0, 78.0),
    );
    let body_painter = ui.painter_at(rect);
    body_painter.rect(
        body,
        10.0,
        Color32::from_rgb(30, 35, 44),
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let mut picked = None;
    for zone in MOUSE_ZONES {
        merge_pick(
            &mut picked,
            zone_pick(
                ui,
                zone.action(),
                zone.rect(body),
                zone.action(),
                zone.mark(),
                current,
                8.5,
            ),
        );
    }
    // Two small sideways-scroll arrows joined by a track line.
    let track_y = body.bottom() + 23.0;
    body_painter.line_segment(
        [
            Pos2::new(body.left() - 24.0, track_y),
            Pos2::new(body.right() + 24.0, track_y),
        ],
        Stroke::new(1.0_f32, BORDER),
    );
    picked
}

/// One cap of the dock's miniature ANSI board. Empty ids are layout gaps.
#[derive(Clone, Debug)]
pub(super) struct DockKey {
    pub id: &'static str,
    pub label: String,
    pub action: Option<&'static str>,
    pub units: u8,
    pub tall: u8,
}

/// The dock's own key action for a layout id. Only ids present in
/// `KEY_ACTIONS` become pickable; the rest stay painted but inert.
fn dock_key_action(id: &str) -> Option<&'static str> {
    let action = match id {
        "escape" => "key.esc",
        "return" => "key.enter",
        "ctrlleft" => "key.leftctrl",
        "shiftleft" => "key.leftshift",
        "altleft" => "key.leftalt",
        "superleft" => "key.leftmeta",
        other => {
            return KEY_ACTIONS
                .iter()
                .copied()
                .find(|action| action.strip_prefix("key.") == Some(other));
        }
    };
    KEY_ACTIONS.contains(&action).then_some(action)
}

/// Every dock key action the shared ANSI layout can carry, in layout order.
/// The test compares this with `KEY_ACTIONS` so a missing entry cannot hide
/// in the appended fallback row.
#[cfg(test)]
pub(super) fn layout_key_actions() -> Vec<&'static str> {
    keymap::ANSI_ROWS
        .iter()
        .flat_map(|row| row.iter())
        .filter_map(|(id, _)| dock_key_action(id))
        .collect()
}

/// The miniature keyboard's rows, taken from the shared ANSI layout so it
/// matches the Keyboard page. Together they carry every key action exactly
/// once; any action missing from the layout is appended as a final cap row
/// rather than dropped.
pub(super) fn keyboard_rows() -> Vec<Vec<DockKey>> {
    let mut rows: Vec<Vec<DockKey>> = Vec::new();
    let mut present = std::collections::BTreeSet::new();
    for row in keymap::ANSI_ROWS {
        let caps = row
            .iter()
            .map(|(id, units)| {
                let action = (!id.is_empty()).then(|| dock_key_action(id)).flatten();
                if let Some(action) = action {
                    present.insert(action);
                }
                DockKey {
                    id,
                    label: if id.is_empty() {
                        String::new()
                    } else {
                        keymap::key_label(id)
                    },
                    action,
                    units: *units,
                    tall: keymap::TALL_KEYS
                        .iter()
                        .find(|(key, _)| key == id)
                        .map_or(1, |(_, rows)| *rows),
                }
            })
            .collect();
        rows.push(caps);
    }
    let leftovers = KEY_ACTIONS
        .iter()
        .copied()
        .filter(|action| !present.contains(action))
        .collect::<Vec<_>>();
    if !leftovers.is_empty() {
        rows.push(
            leftovers
                .into_iter()
                .map(|action| DockKey {
                    id: action,
                    label: action_label(action),
                    action: Some(action),
                    units: 4,
                    tall: 1,
                })
                .collect(),
        );
    }
    rows
}

/// The Keys group as a miniature ANSI board, scaled to the dock row.
fn keyboard_visual(ui: &mut Ui, width: f32, current: &str) -> Option<DockPick> {
    const PAD: f32 = 4.0;
    const GAP: f32 = 2.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, DOCK_VISUAL_HEIGHT), Sense::hover());
    panel_box(ui, rect, "KEYBOARD");
    let rows = keyboard_rows();
    let board = Rect::from_min_max(
        Pos2::new(rect.left() + 6.0, rect.top() + 20.0),
        Pos2::new(rect.right() - 6.0, rect.bottom() - 6.0),
    );
    let painter = ui.painter_at(rect);
    painter.rect(
        board,
        6.0,
        Color32::from_rgb(21, 24, 30),
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let columns = rows
        .iter()
        .map(|row| row.iter().map(|key| key.units as f32).sum::<f32>())
        .fold(0.0_f32, f32::max);
    let row_count = rows.len() as f32;
    let unit = (board.width() - PAD * 2.0) / columns.max(1.0);
    let cell = (board.height() - PAD * 2.0) / row_count.max(1.0);
    let mut picked = None;
    for (row_index, row) in rows.iter().enumerate() {
        let row_units: f32 = row.iter().map(|key| key.units as f32).sum();
        let mut x = board.left() + PAD + (columns - row_units) * unit * 0.5;
        let y = board.top() + PAD + row_index as f32 * cell;
        for key in row {
            let cap_width = key.units as f32 * unit;
            if key.id.is_empty() {
                x += cap_width;
                continue;
            }
            let cap = Rect::from_min_size(
                Pos2::new(x + GAP * 0.5, y + GAP * 0.5),
                Vec2::new(
                    (cap_width - GAP).max(1.0),
                    (key.tall as f32 * cell - GAP).max(1.0),
                ),
            );
            match key.action {
                Some(action) => {
                    let font = (cell * 0.38)
                        .min((cap.width() - 4.0) / (key.label.chars().count().max(1) as f32 * 0.62))
                        .clamp(5.5, 9.5);
                    merge_pick(
                        &mut picked,
                        zone_pick(
                            ui,
                            &format!("{}-{row_index}", key.id),
                            cap,
                            action,
                            Mark::Text(&key.label),
                            current,
                            font,
                        ),
                    );
                }
                None => {
                    painter.rect_filled(cap, 2.0, Color32::from_rgb(22, 25, 31));
                    painter.rect_stroke(
                        cap,
                        2.0,
                        Stroke::new(1.0_f32, Color32::from_rgb(33, 38, 46)),
                        StrokeKind::Inside,
                    );
                    if !key.label.is_empty() {
                        let font = (cell * 0.34)
                            .min(
                                (cap.width() - 4.0)
                                    / (key.label.chars().count().max(1) as f32 * 0.62),
                            )
                            .clamp(5.0, 8.5);
                        painter.text(
                            cap.center(),
                            egui::Align2::CENTER_CENTER,
                            &key.label,
                            egui::FontId::monospace(font),
                            TEXT_DIM,
                        );
                    }
                }
            }
            x += cap_width;
        }
    }
    picked
}

fn chip_width(ui: &Ui, label: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(label.to_string(), egui::FontId::proportional(9.0), TEXT)
        .size()
        .x
        + 18.0
}

/// A Desktop / Niri chip, with its painted icon when the action has one.
fn action_chip(ui: &mut Ui, action: &str, label: &str, current: &str) -> Option<DockPick> {
    match desktop_icon(action) {
        Some(icon) => {
            let text_width = ui
                .painter()
                .layout_no_wrap(label.to_string(), egui::FontId::proportional(9.0), TEXT)
                .size()
                .x;
            let width = (text_width + icon.width() + 5.0 + 14.0).max(72.0);
            icon_chip_pick(ui, action, label, icon, current, width)
        }
        None => {
            let width = chip_width(ui, label).max(70.0);
            chip_pick(ui, action, label, current, width)
        }
    }
}

/// Desktop / Niri actions in two fixed groups with even chips, and the
/// single Popup action in its own box on the right.
fn desktop_visual(ui: &mut Ui, current: &str) -> Option<DockPick> {
    let width = ui.available_width();
    // Narrow docks wrap both action groups. Reserve their full height so the
    // inspector follows the chips; the dock scrolls within its fixed frame.
    let height = if width < 850.0 { 196.0 } else { 126.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    panel_box(ui, rect, "DESKTOP / NIRI");
    let mut picked = None;
    let groups: [(&str, &[&str]); 2] = [
        (
            "Focus",
            &[
                "niri.focus-workspace-prev",
                "niri.focus-workspace-next",
                "niri.focus-window-prev",
                "niri.focus-window-next",
                "niri.focus-monitor-prev",
                "niri.focus-monitor-next",
                "niri.toggle-overview",
            ],
        ),
        (
            "Move",
            &[
                "niri.move-window-workspace-prev",
                "niri.move-window-workspace-next",
                "niri.move-column-left",
                "niri.move-column-right",
                "niri.move-window-monitor-prev",
                "niri.move-window-monitor-next",
                "niri.close-window",
            ],
        ),
    ];
    let groups_rect = Rect::from_min_max(
        rect.min + Vec2::new(8.0, 20.0),
        Pos2::new(rect.right() - 178.0, rect.bottom() - 6.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(groups_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    for (title, actions) in groups {
        child.label(RichText::new(title).size(8.5).color(TEXT_DIM));
        child.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
            for action in actions {
                let label = action_cell_label(action);
                merge_pick(&mut picked, action_chip(ui, action, &label, current));
            }
        });
        child.add_space(2.0);
    }
    let popup_rect = Rect::from_min_max(
        Pos2::new(rect.right() - 170.0, rect.top() + 20.0),
        Pos2::new(rect.right() - 8.0, rect.bottom() - 6.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(popup_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.label(RichText::new("Popup").size(8.5).color(TEXT_DIM));
    let width = child.available_width();
    merge_pick(
        &mut picked,
        chip_pick(&mut child, "xmb.open", "Open popup", current, width),
    );
    child.label(
        RichText::new("Only while on the Desktop.")
            .size(8.0)
            .color(TEXT_DIM),
    );
    picked
}

/// The dock picker. Search keeps a flat filtered list; otherwise the
/// groups are visual: a mouse, a keyboard, and fixed desktop groups.
pub(super) fn dock_picker(
    ui: &mut Ui,
    situation: &Situation,
    current: &str,
    needle: &str,
) -> Option<DockPick> {
    let mut picked = None;
    if !needle.is_empty() {
        let columns = dock_columns(situation);
        egui::ScrollArea::vertical()
            .id_salt("dock-actions-search")
            .max_height(DOCK_VISUAL_HEIGHT + 126.0)
            .show(ui, |ui| {
                for (title, items) in &columns {
                    let items: Vec<_> = items
                        .iter()
                        .filter(|(action, label)| {
                            action.to_lowercase().contains(needle)
                                || label.to_lowercase().contains(needle)
                        })
                        .collect();
                    if items.is_empty() {
                        continue;
                    }
                    ui.label(RichText::new(*title).size(8.5).color(TEXT_DIM));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                        for (action, label) in items {
                            merge_pick(&mut picked, action_chip(ui, action, label, current));
                        }
                    });
                }
            });
        return picked;
    }
    match situation {
        Situation::Popup => {
            let columns = dock_columns(situation);
            let column_width = ui.available_width() / columns.len() as f32;
            ui.horizontal_top(|ui| {
                for (title, items) in &columns {
                    ui.allocate_ui_with_layout(
                        Vec2::new(column_width, DOCK_VISUAL_HEIGHT),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(column_width - 6.0);
                            ui.label(RichText::new(*title).size(8.5).color(TEXT_DIM));
                            for (action, label) in items {
                                let width = ui.available_width();
                                merge_pick(
                                    &mut picked,
                                    chip_pick(ui, action, label, current, width),
                                );
                                ui.add_space(3.0);
                            }
                        },
                    );
                }
            });
        }
        Situation::Desktop | Situation::Hold(_) | Situation::Set(_) => {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                merge_pick(&mut picked, mouse_visual(ui, 248.0, current));
                let rest = ui.available_width();
                merge_pick(&mut picked, keyboard_visual(ui, rest, current));
            });
            ui.add_space(6.0);
            merge_pick(&mut picked, desktop_visual(ui, current));
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mouse_action_is_reachable_exactly_once() {
        let mut actions: Vec<&str> = MOUSE_ZONES.iter().map(|zone| zone.action()).collect();
        actions.sort_unstable();
        let mut expected = MOUSE_ACTIONS.to_vec();
        expected.sort_unstable();
        assert_eq!(actions, expected);
    }

    #[test]
    fn every_desktop_action_has_a_painted_icon() {
        for action in DESKTOP_ACTIONS {
            assert!(
                desktop_icon(action).is_some(),
                "{action} has no painted icon"
            );
        }
        // The move family reuses the matching focus base plus an arrow.
        assert_eq!(
            desktop_icon("niri.move-window-workspace-prev"),
            Some(DesktopIcon {
                base: IconBase::WorkspacePrev,
                moved: true
            })
        );
        assert_eq!(
            desktop_icon("niri.move-window-workspace-next"),
            Some(DesktopIcon {
                base: IconBase::WorkspaceNext,
                moved: true
            })
        );
        assert_eq!(
            desktop_icon("niri.move-column-left"),
            Some(DesktopIcon {
                base: IconBase::WindowPrev,
                moved: true
            })
        );
        assert_eq!(
            desktop_icon("niri.move-column-right"),
            Some(DesktopIcon {
                base: IconBase::WindowNext,
                moved: true
            })
        );
        assert_eq!(
            desktop_icon("niri.move-window-monitor-prev"),
            Some(DesktopIcon {
                base: IconBase::MonitorPrev,
                moved: true
            })
        );
        assert_eq!(
            desktop_icon("niri.move-window-monitor-next"),
            Some(DesktopIcon {
                base: IconBase::MonitorNext,
                moved: true
            })
        );
        assert_eq!(
            desktop_icon("xmb.open"),
            desktop_icon("niri.toggle-overview")
        );
    }
}
