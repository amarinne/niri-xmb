//! Dock picker visuals: a mouse, a miniature keyboard, and the fixed
//! desktop groups. Every item is clickable, draggable onto a controller
//! button, and a drop target for a dragged button.

use super::*;
use crate::keymap;
use crate::widgets::{DragAction, DragButton};
use egui::{Color32, Pos2};

/// Below this dock content width the mouse and keyboard stack instead of
/// squeezing the keyboard below its minimum label size.
const NARROW_DOCK: f32 = 760.0;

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
    ColumnPrev,
    ColumnNext,
    MonitorPrev,
    MonitorNext,
    Overview,
    Close,
}

/// Axis of the pair's large rectangle from the small one. Owner
/// direction: workspaces move vertically; windows, columns and outputs
/// lie left/right. Monitor focus is sequential, not directional.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PairAxis {
    Vertical,
    Horizontal,
}

/// The move family draws an open shaft arrow, never the filled triangle used
/// by the mouse zones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrowStyle {
    Shaft,
}

/// A Desktop / Niri chip icon. The move family reuses a focus base and adds
/// a shaft arrow pointing at the larger rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DesktopIcon {
    base: IconBase,
    moved: bool,
}

impl DesktopIcon {
    fn width(self) -> f32 {
        24.0
    }

    fn height(self) -> f32 {
        14.0
    }

    /// Axis the pair is painted on. `None` for the single-frame icons.
    /// `paint_desktop_icon` derives its stacked flag from this, so the
    /// axis test below covers the runtime layout.
    fn axis(self) -> Option<PairAxis> {
        match self.base {
            IconBase::WorkspacePrev | IconBase::WorkspaceNext => Some(PairAxis::Vertical),
            IconBase::WindowPrev
            | IconBase::WindowNext
            | IconBase::ColumnPrev
            | IconBase::ColumnNext
            | IconBase::MonitorPrev
            | IconBase::MonitorNext => Some(PairAxis::Horizontal),
            IconBase::Overview | IconBase::Close => None,
        }
    }

    /// Direction of the large rectangle from the small one.
    fn big_dir(self) -> Option<Arrow> {
        match self.base {
            IconBase::WorkspacePrev => Some(Arrow::Up),
            IconBase::WorkspaceNext => Some(Arrow::Down),
            IconBase::WindowPrev | IconBase::ColumnPrev | IconBase::MonitorPrev => {
                Some(Arrow::Left)
            }
            IconBase::WindowNext | IconBase::ColumnNext | IconBase::MonitorNext => {
                Some(Arrow::Right)
            }
            IconBase::Overview | IconBase::Close => None,
        }
    }

    /// The move arrow lives inside the large rectangle and points the way
    /// it lies. Overview and Close have no move arrow.
    fn arrow(self) -> Option<Arrow> {
        if !self.moved {
            return None;
        }
        self.big_dir()
    }

    fn arrow_style(self) -> Option<ArrowStyle> {
        self.moved.then_some(ArrowStyle::Shaft)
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
        "niri.move-column-left" => (IconBase::ColumnPrev, true),
        "niri.move-column-right" => (IconBase::ColumnNext, true),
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark<'a> {
    Text(&'a str),
    Arrow(Arrow),
    Icon(DesktopIcon, &'a str),
}

/// Filled triangle used by the mouse zones, where the direction is a button
/// itself.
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

/// An open shaft arrow: a line plus two head strokes, like `->`. The move
/// icons draw it inside the large rectangle.
fn paint_shaft_arrow(painter: &egui::Painter, rect: Rect, arrow: Arrow, color: Color32) {
    let stroke = Stroke::new(1.0_f32, color);
    let center = rect.center();
    let dir = arrow.direction();
    let half = Vec2::new(
        (rect.width() * 0.5 - 1.0).max(1.0),
        (rect.height() * 0.5 - 1.0).max(1.0),
    );
    let along = Vec2::new(dir.x * half.x, dir.y * half.y);
    let start = center - along;
    let end = center + along;
    let head = (rect.width().min(rect.height()) * 0.32).max(1.5);
    let side = Vec2::new(-dir.y, dir.x) * head;
    painter.line_segment([start, end], stroke);
    painter.line_segment([end, end - dir * head + side * 0.8], stroke);
    painter.line_segment([end, end - dir * head - side * 0.8], stroke);
}

/// The big and small rectangles of a focus pair, plus the separator
/// position. Stacked pairs use the vertical axis; side-by-side pairs use the
/// horizontal one.
fn focus_pair_rects(area: Rect, big_dir: Arrow, stacked: bool) -> (Rect, Rect, Option<Pos2>) {
    if stacked {
        let big_height = area.height() * 0.58;
        let small_height = area.height() * 0.28;
        let small_width = area.width() * 0.56;
        let small_x = area.left() + area.width() * 0.22;
        return match big_dir {
            Arrow::Up => (
                Rect::from_min_size(area.min, Vec2::new(area.width(), big_height)),
                Rect::from_min_size(
                    Pos2::new(small_x, area.bottom() - small_height),
                    Vec2::new(small_width, small_height),
                ),
                None,
            ),
            _ => (
                Rect::from_min_size(
                    Pos2::new(area.left(), area.bottom() - big_height),
                    Vec2::new(area.width(), big_height),
                ),
                Rect::from_min_size(
                    area.min + Vec2::new(area.width() * 0.22, 0.0),
                    Vec2::new(small_width, small_height),
                ),
                None,
            ),
        };
    }
    let big_width = area.width() * 0.58;
    let small_width = area.width() * 0.28;
    let small_height = area.height() * 0.56;
    let small_y = area.top() + area.height() * 0.22;
    let (big, small, separator_x) = match big_dir {
        Arrow::Left => (
            Rect::from_min_size(area.min, Vec2::new(big_width, area.height())),
            Rect::from_min_size(
                Pos2::new(area.right() - small_width, small_y),
                Vec2::new(small_width, small_height),
            ),
            area.left() + big_width + (area.width() - big_width - small_width) * 0.5,
        ),
        _ => (
            Rect::from_min_size(
                Pos2::new(area.right() - big_width, area.top()),
                Vec2::new(big_width, area.height()),
            ),
            Rect::from_min_size(
                Pos2::new(area.left(), small_y),
                Vec2::new(small_width, small_height),
            ),
            area.left() + small_width + (area.width() - big_width - small_width) * 0.5,
        ),
    };
    (big, small, Some(Pos2::new(separator_x, area.center().y)))
}

fn paint_focus_pair(
    painter: &egui::Painter,
    area: Rect,
    big_dir: Arrow,
    stacked: bool,
    stroke: Stroke,
) -> Rect {
    let (big, small, separator) = focus_pair_rects(area, big_dir, stacked);
    painter.rect_stroke(big, 1.0, stroke, StrokeKind::Inside);
    painter.rect_stroke(small, 1.0, stroke, StrokeKind::Inside);
    if let Some(center) = separator {
        painter.line_segment(
            [
                Pos2::new(center.x, area.top()),
                Pos2::new(center.x, area.bottom()),
            ],
            stroke,
        );
    }
    big
}

/// Screen outlines of a monitor pair, side by side. The big screen is the
/// target; `prev` puts it on the left and `next` on the right.
fn monitor_pair_rects(area: Rect, big_dir: Arrow) -> (Rect, Rect) {
    let big_width = area.width() * 0.56;
    let small_width = area.width() * 0.30;
    let big_height = area.height() * 0.62;
    let small_height = area.height() * 0.46;
    let small_y = area.top() + (big_height - small_height) * 0.5;
    match big_dir {
        Arrow::Left => (
            Rect::from_min_size(area.min, Vec2::new(big_width, big_height)),
            Rect::from_min_size(
                Pos2::new(area.right() - small_width, small_y),
                Vec2::new(small_width, small_height),
            ),
        ),
        _ => (
            Rect::from_min_size(
                Pos2::new(area.right() - big_width, area.top()),
                Vec2::new(big_width, big_height),
            ),
            Rect::from_min_size(
                Pos2::new(area.left(), small_y),
                Vec2::new(small_width, small_height),
            ),
        ),
    }
}

/// Two monitor screens with a stand and base line under each. Monitor focus
/// is sequential, so the pair carries no up/down direction.
fn paint_monitor_pair(painter: &egui::Painter, area: Rect, big_dir: Arrow, stroke: Stroke) -> Rect {
    let (big, small) = monitor_pair_rects(area, big_dir);
    let base_y = area.bottom() - 0.5;
    for screen in [big, small] {
        painter.rect_stroke(screen, 1.0, stroke, StrokeKind::Inside);
        let base_width = (screen.width() * 0.52).max(2.0);
        painter.line_segment(
            [
                Pos2::new(screen.center().x, screen.bottom()),
                Pos2::new(screen.center().x, base_y),
            ],
            stroke,
        );
        painter.line_segment(
            [
                Pos2::new(screen.center().x - base_width * 0.5, base_y),
                Pos2::new(screen.center().x + base_width * 0.5, base_y),
            ],
            stroke,
        );
    }
    big
}

/// 2x2 grid of small rectangles, not nested frames.
fn paint_overview(painter: &egui::Painter, area: Rect, stroke: Stroke) {
    let gap = 1.5;
    let cell_width = (area.width() - gap) * 0.5;
    let cell_height = (area.height() - gap) * 0.5;
    for row in 0..2 {
        for column in 0..2 {
            let min = Pos2::new(
                area.left() + column as f32 * (cell_width + gap),
                area.top() + row as f32 * (cell_height + gap),
            );
            painter.rect_stroke(
                Rect::from_min_size(min, Vec2::new(cell_width, cell_height)),
                1.0,
                stroke,
                StrokeKind::Inside,
            );
        }
    }
}

fn paint_desktop_icon(painter: &egui::Painter, rect: Rect, icon: DesktopIcon, color: Color32) {
    let stroke = Stroke::new(1.0_f32, color);
    let area = rect.shrink(1.0);
    let stacked = icon.axis() == Some(PairAxis::Vertical);
    let mut big = Rect::NOTHING;
    match icon.base {
        IconBase::WorkspacePrev | IconBase::WorkspaceNext => {
            big = paint_focus_pair(painter, area, icon.big_dir().unwrap(), stacked, stroke);
        }
        IconBase::WindowPrev | IconBase::WindowNext => {
            // The side-by-side window pair stays narrower than a
            // workspace pair.
            let column = Rect::from_min_max(
                Pos2::new(area.left() + 4.0, area.top()),
                Pos2::new(area.right() - 4.0, area.bottom()),
            );
            big = paint_focus_pair(
                painter,
                column,
                icon.big_dir().unwrap(),
                stacked,
                stroke,
            );
        }
        IconBase::ColumnPrev | IconBase::ColumnNext => {
            big = paint_focus_pair(painter, area, icon.big_dir().unwrap(), stacked, stroke);
        }
        IconBase::MonitorPrev | IconBase::MonitorNext => {
            big = paint_monitor_pair(painter, area, icon.big_dir().unwrap(), stroke);
        }
        IconBase::Overview => paint_overview(painter, area, stroke),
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
    // The move arrow is drawn inside the large rectangle.
    if let (Some(arrow), Some(ArrowStyle::Shaft)) = (icon.arrow(), icon.arrow_style()) {
        paint_shaft_arrow(painter, big.shrink(0.5), arrow, color);
    }
}

/// Paint details that differ between a chip and a zone of a visual layout.
struct PickStyle<'a> {
    font: f32,
    boxed: bool,
    radius: f32,
    tooltip: &'a str,
}

/// Paint one pickable item over `rect` and report a click or a button drop.
fn paint_pick(
    ui: &mut Ui,
    rect: Rect,
    response: &egui::Response,
    action: &str,
    mark: Mark<'_>,
    current: bool,
    style: PickStyle<'_>,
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
    let active = current || drop_hover || response.hovered();
    let painter = ui.painter_at(rect);
    let fill = if current || drop_hover {
        Color32::from_rgba_unmultiplied(116, 162, 255, 60)
    } else if response.hovered() {
        Color32::from_rgba_unmultiplied(116, 162, 255, 18)
    } else if style.boxed {
        Color32::from_rgb(30, 35, 44)
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if current || drop_hover {
        Stroke::new(2.0_f32, ACCENT)
    } else if response.hovered() {
        Stroke::new(1.0_f32, Color32::from_rgb(96, 108, 128))
    } else if style.boxed {
        Stroke::new(1.0_f32, BORDER)
    } else {
        Stroke::NONE
    };
    if style.boxed || active {
        painter.rect(rect, style.radius, fill, stroke, StrokeKind::Inside);
    }
    record_pick_rect(ui.ctx(), &format!("dock:{action}"), rect);
    let text_color = if current { Color32::WHITE } else { TEXT };
    match mark {
        Mark::Text(label) => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(style.font),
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
                Pos2::new(rect.left() + 7.0, rect.center().y - icon.height() * 0.5),
                Vec2::new(icon.width(), icon.height()),
            );
            paint_desktop_icon(&painter, icon_rect, icon, text_color);
            painter.text(
                Pos2::new(icon_rect.right() + 5.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(style.font),
                text_color,
            );
        }
    }
    let response = response.clone().on_hover_text(style.tooltip);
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
        PickStyle {
            font: 9.0,
            boxed: true,
            radius: 3.0,
            tooltip: &action_label(action),
        },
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
        PickStyle {
            font: 9.0,
            boxed: true,
            radius: 3.0,
            tooltip: &action_label(action),
        },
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
    style: PickStyle<'_>,
) -> Option<DockPick> {
    let response = ui.interact(
        rect,
        ui.id().with(("dock-zone", id)),
        Sense::click_and_drag(),
    );
    paint_pick(ui, rect, &response, action, mark, action == current, style)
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
    MouseZone::Back,
    MouseZone::Forward,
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
            Self::Back => Mark::Text("M4"),
            Self::Forward => Mark::Text("M5"),
            Self::WheelUp | Self::MoveUp => Mark::Arrow(Arrow::Up),
            Self::WheelDown | Self::MoveDown => Mark::Arrow(Arrow::Down),
            Self::MoveLeft | Self::ScrollLeft => Mark::Arrow(Arrow::Left),
            Self::MoveRight | Self::ScrollRight => Mark::Arrow(Arrow::Right),
        }
    }

    /// Full hover name, so every painted mark also says where it sits.
    fn description(self) -> &'static str {
        match self {
            Self::Left => "M1 left button",
            Self::Right => "M2 right button",
            Self::Middle => "M3 wheel click",
            Self::Back => "M4 back button",
            Self::Forward => "M5 forward button",
            Self::WheelUp => "Scroll up",
            Self::WheelDown => "Scroll down",
            Self::ScrollLeft => "Scroll left",
            Self::ScrollRight => "Scroll right",
            Self::MoveUp => "Move pointer up",
            Self::MoveDown => "Move pointer down",
            Self::MoveLeft => "Move pointer left",
            Self::MoveRight => "Move pointer right",
        }
    }

    fn tooltip(self) -> String {
        format!("{} · {}", self.description(), action_label(self.action()))
    }

    /// Body-relative geometry. The body is a tall rounded oval: M1 and M2
    /// split its top, M3 is the vertical wheel in the centre, M4/M5 stack on
    /// the left edge (M4 above M5), scroll arrows surround the wheel, and the
    /// move arrows sit outside the body on all four sides.
    fn rect(self, body: Rect) -> Rect {
        let mid = body.center().x;
        let top = body.top();
        let left = body.left();
        let right = body.right();
        let bottom = body.bottom();
        let center_y = body.center().y;
        let size =
            |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        match self {
            Self::Left => Rect::from_min_max(
                Pos2::new(left + 8.0, top + 10.0),
                Pos2::new(mid - 8.0, top + 44.0),
            ),
            Self::Right => Rect::from_min_max(
                Pos2::new(mid + 8.0, top + 10.0),
                Pos2::new(right - 8.0, top + 44.0),
            ),
            Self::WheelUp => size(mid - 8.0, top + 6.0, 16.0, 14.0),
            Self::Middle => size(mid - 9.0, top + 24.0, 18.0, 36.0),
            Self::WheelDown => size(mid - 8.0, top + 64.0, 16.0, 14.0),
            Self::Back => size(left - 15.0, top + 36.0, 22.0, 22.0),
            Self::Forward => size(left - 15.0, top + 62.0, 22.0, 22.0),
            Self::MoveUp => size(mid - 10.0, top - 18.0, 20.0, 16.0),
            Self::MoveDown => size(mid - 10.0, bottom + 2.0, 20.0, 16.0),
            Self::MoveLeft => size(left - 46.0, center_y - 8.0, 20.0, 16.0),
            Self::MoveRight => size(right + 26.0, center_y - 8.0, 20.0, 16.0),
            Self::ScrollLeft => size(mid - 22.0, top + 35.0, 10.0, 14.0),
            Self::ScrollRight => size(mid + 12.0, top + 35.0, 10.0, 14.0),
        }
    }
}

fn mouse_body(panel: Rect) -> Rect {
    Rect::from_min_size(
        Pos2::new(panel.left() + 74.0, panel.top() + 22.0),
        Vec2::new(100.0, 106.0),
    )
}

/// The mouse group as a tall rounded mouse. M1/M2 split the top, M3 is the
/// wheel oval straddling that split, M4/M5 are stacked on the left edge (M4
/// above M5), the scroll arrows surround M3, and the move arrows surround
/// the whole body.
fn mouse_visual(ui: &mut Ui, width: f32, current: &str) -> Option<DockPick> {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, DOCK_VISUAL_HEIGHT), Sense::hover());
    panel_box(ui, rect, "MOUSE");
    let body = mouse_body(rect);
    let painter = ui.painter_at(rect);
    let fill = Color32::from_rgb(30, 35, 44);
    let stroke = Stroke::new(1.0_f32, BORDER);
    // The rounded body reads as an oval mouse; the top segments, wheel and
    // side buttons are painted first, then their pick zones sit on top.
    painter.rect(body, 30.0, fill, stroke, StrokeKind::Inside);
    for zone in [MouseZone::Left, MouseZone::Right] {
        painter.rect(
            zone.rect(body),
            14.0,
            Color32::from_rgb(37, 43, 54),
            stroke,
            StrokeKind::Inside,
        );
    }
    let wheel = MouseZone::Middle.rect(body);
    painter.add(egui::Shape::ellipse_filled(
        wheel.center(),
        wheel.size() * 0.5,
        Color32::from_rgb(37, 43, 54),
    ));
    painter.add(egui::Shape::ellipse_stroke(
        wheel.center(),
        wheel.size() * 0.5,
        stroke,
    ));
    for zone in [MouseZone::Back, MouseZone::Forward] {
        painter.rect(
            zone.rect(body),
            8.0,
            Color32::from_rgb(37, 43, 54),
            stroke,
            StrokeKind::Inside,
        );
    }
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
                PickStyle {
                    font: 8.5,
                    boxed: false,
                    radius: if matches!(
                        zone,
                        MouseZone::Left | MouseZone::Right | MouseZone::Back | MouseZone::Forward
                    ) {
                        10.0
                    } else {
                        12.0
                    },
                    tooltip: &zone.tooltip(),
                },
            ),
        );
    }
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

/// Width the keyboard needs for every printed cap label to stay at 9pt.
fn keyboard_min_width(ui: &Ui, rows: &[Vec<DockKey>]) -> f32 {
    const PAD: f32 = 4.0;
    const GAP: f32 = 2.0;
    let columns = rows
        .iter()
        .map(|row| row.iter().map(|key| key.units as f32).sum::<f32>())
        .fold(0.0_f32, f32::max);
    let painter = ui.painter();
    let mut unit = 0.0_f32;
    for key in rows.iter().flatten().filter(|key| !key.label.is_empty()) {
        let label = painter
            .layout_no_wrap(key.label.clone(), egui::FontId::proportional(9.0), TEXT)
            .size()
            .x;
        unit = unit.max((label + GAP + 4.0) / key.units.max(1) as f32);
    }
    unit * columns + PAD * 2.0 + 12.0
}

/// The Keys group as a miniature ANSI board, scaled to the dock row. Labels
/// keep at least 9pt; a narrow dock scrolls the board sideways instead.
fn keyboard_visual(ui: &mut Ui, width: f32, current: &str) -> Option<DockPick> {
    let rows = keyboard_rows();
    let min_width = keyboard_min_width(ui, &rows);
    if width + 0.5 < min_width {
        return egui::ScrollArea::horizontal()
            .id_salt("dock-keyboard-scroll")
            .max_height(DOCK_VISUAL_HEIGHT + 14.0)
            .show(ui, |ui| keyboard_visual_rows(ui, min_width, current, &rows))
            .inner;
    }
    keyboard_visual_rows(ui, width, current, &rows)
}

fn keyboard_visual_rows(
    ui: &mut Ui,
    width: f32,
    current: &str,
    rows: &[Vec<DockKey>],
) -> Option<DockPick> {
    const PAD: f32 = 4.0;
    const GAP: f32 = 2.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, DOCK_VISUAL_HEIGHT), Sense::hover());
    panel_box(ui, rect, "KEYBOARD");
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
                        .clamp(9.0, 11.0);
                    merge_pick(
                        &mut picked,
                        zone_pick(
                            ui,
                            &format!("{}-{row_index}", key.id),
                            cap,
                            action,
                            Mark::Text(&key.label),
                            current,
                            PickStyle {
                                font,
                                boxed: true,
                                radius: 2.0,
                                tooltip: &action_label(action),
                            },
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
                            .clamp(9.0, 10.0);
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

/// Width one Desktop / Niri chip needs, icon included. The groups and the
/// panel use it so the dock sizes to its content instead of the page.
fn action_chip_width(ui: &Ui, action: &str, label: &str) -> f32 {
    match desktop_icon(action) {
        Some(icon) => {
            let text_width = ui
                .painter()
                .layout_no_wrap(label.to_string(), egui::FontId::proportional(9.0), TEXT)
                .size()
                .x;
            (text_width + icon.width() + 5.0 + 14.0).max(72.0)
        }
        None => chip_width(ui, label).max(70.0),
    }
}

/// A Desktop / Niri chip, with its painted icon when the action has one.
fn action_chip(ui: &mut Ui, action: &str, label: &str, current: &str) -> Option<DockPick> {
    match desktop_icon(action) {
        Some(icon) => {
            let width = action_chip_width(ui, action, label);
            icon_chip_pick(ui, action, label, icon, current, width)
        }
        None => {
            let width = action_chip_width(ui, action, label);
            chip_pick(ui, action, label, current, width)
        }
    }
}

/// Desktop / Niri actions in three fixed groups with even chips, and the
/// single Popup action in its own compact column.
fn desktop_visual(ui: &mut Ui, current: &str) -> Option<DockPick> {
    let groups: [(&str, &[&str]); 3] = [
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
            ],
        ),
        ("Other", &["niri.close-window"]),
    ];
    let row_width = |actions: &[&str]| {
        actions
            .iter()
            .map(|action| action_chip_width(ui, action, &action_cell_label(action)))
            .sum::<f32>()
            + 3.0 * (actions.len().saturating_sub(1)) as f32
    };
    let groups_width = groups
        .iter()
        .map(|(_, actions)| row_width(actions))
        .fold(0.0_f32, f32::max);
    let popup_width = action_chip_width(ui, "xmb.open", "Open popup").max(112.0) + 16.0;
    let available = ui.available_width();
    let width = (groups_width + popup_width + 26.0).min(available);
    let height = if groups_width + 26.0 > width - popup_width {
        226.0
    } else {
        156.0
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    panel_box(ui, rect, "DESKTOP / NIRI");
    let mut picked = None;
    let groups_rect = Rect::from_min_max(
        rect.min + Vec2::new(8.0, 20.0),
        Pos2::new(rect.right() - popup_width - 8.0, rect.bottom() - 6.0),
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
        Pos2::new(rect.right() - popup_width, rect.top() + 20.0),
        Pos2::new(rect.right() - 8.0, rect.bottom() - 6.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(popup_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.label(RichText::new("Popup").size(8.5).color(TEXT_DIM));
    merge_pick(
        &mut picked,
        action_chip(&mut child, "xmb.open", "Open popup", current),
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
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (title, items) in &columns {
                    let column_width = items
                        .iter()
                        .map(|(action, label)| action_chip_width(ui, action, label))
                        .fold(70.0_f32, f32::max);
                    ui.allocate_ui_with_layout(
                        Vec2::new(column_width, DOCK_VISUAL_HEIGHT),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(column_width);
                            ui.label(RichText::new(*title).size(8.5).color(TEXT_DIM));
                            for (action, label) in items {
                                merge_pick(&mut picked, action_chip(ui, action, label, current));
                                ui.add_space(3.0);
                            }
                        },
                    );
                }
            });
        }
        Situation::Desktop | Situation::Hold(_) | Situation::Set(_) => {
            let width = ui.available_width();
            if width < NARROW_DOCK {
                merge_pick(&mut picked, mouse_visual(ui, width.min(248.0), current));
                ui.add_space(4.0);
                merge_pick(
                    &mut picked,
                    keyboard_visual(ui, ui.available_width(), current),
                );
            } else {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    merge_pick(&mut picked, mouse_visual(ui, 248.0, current));
                    let rest = ui.available_width();
                    merge_pick(&mut picked, keyboard_visual(ui, rest, current));
                });
            }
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
    fn mouse_body_matches_the_owner_sketch() {
        let body = mouse_body(Rect::from_min_size(
            Pos2::new(10.0, 20.0),
            Vec2::new(248.0, DOCK_VISUAL_HEIGHT),
        ));
        assert!(
            body.width() < body.height(),
            "the mouse is taller than wide"
        );
        let rect = MouseZone::rect;
        // M1 and M2 split the top around the centre wheel.
        assert!(rect(MouseZone::Left, body).right() < body.center().x);
        assert!(rect(MouseZone::Right, body).left() > body.center().x);
        assert_eq!(
            rect(MouseZone::Left, body).top(),
            rect(MouseZone::Right, body).top()
        );
        // M3 straddles that split, with scroll arrows all around it.
        let wheel = rect(MouseZone::Middle, body);
        assert!((wheel.center().x - body.center().x).abs() < 0.01);
        assert!(rect(MouseZone::WheelUp, body).bottom() < wheel.top());
        assert!(rect(MouseZone::WheelDown, body).top() > wheel.bottom());
        assert!(rect(MouseZone::ScrollLeft, body).right() < wheel.left());
        assert!(rect(MouseZone::ScrollRight, body).left() > wheel.right());
        // M4 is the upper side button and M5 the lower one.
        let back = rect(MouseZone::Back, body);
        let forward = rect(MouseZone::Forward, body);
        assert!(back.top() < forward.top());
        assert!(back.bottom() < forward.top());
        assert_eq!(MouseZone::Back.action(), "pointer.back");
        assert_eq!(MouseZone::Forward.action(), "pointer.forward");
        assert_eq!(MouseZone::Back.mark(), Mark::Text("M4"));
        assert_eq!(MouseZone::Forward.mark(), Mark::Text("M5"));
        assert!(back.center().x < body.left());
        assert!(forward.center().x < body.left());
        // Move arrows surround the body on the outside.
        assert!(rect(MouseZone::MoveUp, body).bottom() <= body.top());
        assert!(rect(MouseZone::MoveDown, body).top() >= body.bottom());
        assert!(rect(MouseZone::MoveLeft, body).right() <= body.left());
        assert!(rect(MouseZone::MoveRight, body).left() >= body.right());
    }

    #[test]
    fn every_desktop_action_has_an_axis_correct_painted_icon() {
        for action in DESKTOP_ACTIONS {
            assert!(
                desktop_icon(action).is_some(),
                "{action} has no painted icon"
            );
        }
        // Owner direction: workspaces move vertically, windows and columns
        // lie left/right. Monitor focus is sequential and has no up/down
        // direction. The move family adds its shaft arrow inside the big
        // rectangle.
        for (action, base, axis, side, arrow) in [
            (
                "niri.focus-workspace-prev",
                IconBase::WorkspacePrev,
                PairAxis::Vertical,
                Some(Arrow::Up),
                None,
            ),
            (
                "niri.focus-workspace-next",
                IconBase::WorkspaceNext,
                PairAxis::Vertical,
                Some(Arrow::Down),
                None,
            ),
            (
                "niri.focus-window-prev",
                IconBase::WindowPrev,
                PairAxis::Horizontal,
                Some(Arrow::Left),
                None,
            ),
            (
                "niri.focus-window-next",
                IconBase::WindowNext,
                PairAxis::Horizontal,
                Some(Arrow::Right),
                None,
            ),
            (
                "niri.focus-monitor-prev",
                IconBase::MonitorPrev,
                PairAxis::Horizontal,
                Some(Arrow::Left),
                None,
            ),
            (
                "niri.focus-monitor-next",
                IconBase::MonitorNext,
                PairAxis::Horizontal,
                Some(Arrow::Right),
                None,
            ),
            (
                "niri.move-window-workspace-prev",
                IconBase::WorkspacePrev,
                PairAxis::Vertical,
                Some(Arrow::Up),
                Some(Arrow::Up),
            ),
            (
                "niri.move-window-workspace-next",
                IconBase::WorkspaceNext,
                PairAxis::Vertical,
                Some(Arrow::Down),
                Some(Arrow::Down),
            ),
            (
                "niri.move-column-left",
                IconBase::ColumnPrev,
                PairAxis::Horizontal,
                Some(Arrow::Left),
                Some(Arrow::Left),
            ),
            (
                "niri.move-column-right",
                IconBase::ColumnNext,
                PairAxis::Horizontal,
                Some(Arrow::Right),
                Some(Arrow::Right),
            ),
            (
                "niri.move-window-monitor-prev",
                IconBase::MonitorPrev,
                PairAxis::Horizontal,
                Some(Arrow::Left),
                Some(Arrow::Left),
            ),
            (
                "niri.move-window-monitor-next",
                IconBase::MonitorNext,
                PairAxis::Horizontal,
                Some(Arrow::Right),
                Some(Arrow::Right),
            ),
            (
                "niri.toggle-overview",
                IconBase::Overview,
                PairAxis::Horizontal,
                None,
                None,
            ),
            (
                "niri.close-window",
                IconBase::Close,
                PairAxis::Horizontal,
                None,
                None,
            ),
        ] {
            let icon = desktop_icon(action).unwrap();
            assert_eq!(icon.base, base, "{action} base");
            assert_eq!(icon.big_dir(), side, "{action} big direction");
            assert_eq!(icon.arrow(), arrow, "{action} arrow direction");
            let expected_axis = if matches!(icon.base, IconBase::Overview | IconBase::Close) {
                None
            } else {
                Some(axis)
            };
            assert_eq!(icon.axis(), expected_axis, "{action} axis");
            assert_eq!(
                icon.arrow_style(),
                icon.moved.then_some(ArrowStyle::Shaft),
                "{action} arrow style"
            );
            assert_eq!(
                icon.arrow().is_some(),
                icon.moved,
                "{action} move arrow presence"
            );
        }
        // Window focus is horizontal and must not reuse the column pair.
        let window = desktop_icon("niri.focus-window-prev").unwrap();
        let column = desktop_icon("niri.move-column-left").unwrap();
        assert_ne!(window.base, column.base);
        assert_eq!(window.axis(), Some(PairAxis::Horizontal));
        assert_eq!(column.axis(), Some(PairAxis::Horizontal));
        // Monitor focus and monitor move stay horizontal and never point
        // up or down.
        for action in [
            "niri.focus-monitor-prev",
            "niri.focus-monitor-next",
            "niri.move-window-monitor-prev",
            "niri.move-window-monitor-next",
        ] {
            let icon = desktop_icon(action).unwrap();
            assert_eq!(icon.axis(), Some(PairAxis::Horizontal), "{action} axis");
            assert!(
                !matches!(icon.big_dir(), Some(Arrow::Up | Arrow::Down)),
                "{action} must not have an up/down direction"
            );
        }
        assert_eq!(
            desktop_icon("xmb.open"),
            desktop_icon("niri.toggle-overview")
        );
    }

    #[test]
    fn pair_geometry_puts_the_big_rectangle_on_the_axis() {
        let area = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(24.0, 10.0));
        let (big, small, _) = focus_pair_rects(area, Arrow::Up, true);
        assert!(big.center().y < small.center().y);
        let (big, small, _) = focus_pair_rects(area, Arrow::Down, true);
        assert!(big.center().y > small.center().y);
        let (big, small, _) = focus_pair_rects(area, Arrow::Left, false);
        assert!(big.center().x < small.center().x);
        let (big, small, _) = focus_pair_rects(area, Arrow::Right, false);
        assert!(big.center().x > small.center().x);
        let (big, small) = monitor_pair_rects(area, Arrow::Left);
        assert!(big.center().x < small.center().x);
        assert!(big.height() > small.height());
        let (big, small) = monitor_pair_rects(area, Arrow::Right);
        assert!(big.center().x > small.center().x);
    }
}
