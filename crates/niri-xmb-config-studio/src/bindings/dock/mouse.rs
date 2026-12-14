//! The painted mouse in the dock picker: a mouse with its five buttons, and
//! two arrow clusters for scrolling and for moving the pointer.

use super::*;
use crate::widgets::icons::stroke;
use egui::CornerRadius;

/// One pickable zone of the mouse panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MouseZone {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    WheelUp,
    WheelDown,
    ScrollLeft,
    ScrollRight,
    MoveUp,
    MoveDown,
    MoveLeft,
    MoveRight,
}

/// Every zone in paint order. The test proves this carries each
/// `MOUSE_ACTIONS` entry exactly once.
pub(super) const MOUSE_ZONES: [MouseZone; 13] = [
    MouseZone::Left,
    MouseZone::Right,
    MouseZone::Middle,
    MouseZone::Back,
    MouseZone::Forward,
    MouseZone::WheelUp,
    MouseZone::WheelDown,
    MouseZone::ScrollLeft,
    MouseZone::ScrollRight,
    MouseZone::MoveUp,
    MouseZone::MoveDown,
    MouseZone::MoveLeft,
    MouseZone::MoveRight,
];

/// Width of the mouse panel.
pub(super) const MOUSE_WIDTH: f32 = 248.0;
/// Distance between the centres of two arrow keys in a cluster.
const STEP: f32 = 18.0;
/// Side of one arrow key; the gap keeps neighbouring keys apart.
const KEY: f32 = 16.5;

/// Panel-relative geometry: the mouse body and the centres of the two
/// arrow clusters.
#[derive(Clone, Copy)]
pub(super) struct MouseLayout {
    pub body: Rect,
    pub scroll: Pos2,
    pub motion: Pos2,
}

pub(super) fn mouse_layout(panel: Rect) -> MouseLayout {
    MouseLayout {
        body: Rect::from_min_size(
            Pos2::new(panel.left() + 32.0, panel.top() + 24.0),
            Vec2::new(72.0, 92.0),
        ),
        scroll: Pos2::new(panel.left() + 142.0, panel.top() + 56.0),
        motion: Pos2::new(panel.left() + 208.0, panel.top() + 56.0),
    }
}

impl MouseZone {
    pub(super) fn action(self) -> &'static str {
        match self {
            Self::Left => "pointer.left",
            Self::Right => "pointer.right",
            Self::Middle => "pointer.middle",
            Self::Back => "pointer.back",
            Self::Forward => "pointer.forward",
            Self::WheelUp => "pointer.scroll-up",
            Self::WheelDown => "pointer.scroll-down",
            Self::ScrollLeft => "pointer.scroll-left",
            Self::ScrollRight => "pointer.scroll-right",
            Self::MoveUp => "pointer.move-up",
            Self::MoveDown => "pointer.move-down",
            Self::MoveLeft => "pointer.move-left",
            Self::MoveRight => "pointer.move-right",
        }
    }

    pub(super) fn mark(self) -> Mark<'static> {
        match self {
            Self::Left => Mark::Text("M1"),
            Self::Right => Mark::Text("M2"),
            // The wheel zone paints its own label below the ribs.
            Self::Middle => Mark::Text(""),
            Self::Back => Mark::Text("M4"),
            Self::Forward => Mark::Text("M5"),
            Self::WheelUp | Self::MoveUp => Mark::Arrow(Arrow::Up),
            Self::WheelDown | Self::MoveDown => Mark::Arrow(Arrow::Down),
            Self::ScrollLeft | Self::MoveLeft => Mark::Arrow(Arrow::Left),
            Self::ScrollRight | Self::MoveRight => Mark::Arrow(Arrow::Right),
        }
    }

    /// Full hover name, so every painted mark also says where it sits.
    fn description(self) -> &'static str {
        match self {
            Self::Left => "M1 Left Button",
            Self::Right => "M2 Right Button",
            Self::Middle => "M3 Wheel Click",
            Self::Back => "M4 Back Button",
            Self::Forward => "M5 Forward Button",
            Self::WheelUp => "Scroll Up",
            Self::WheelDown => "Scroll Down",
            Self::ScrollLeft => "Scroll Left",
            Self::ScrollRight => "Scroll Right",
            Self::MoveUp => "Move Pointer Up",
            Self::MoveDown => "Move Pointer Down",
            Self::MoveLeft => "Move Pointer Left",
            Self::MoveRight => "Move Pointer Right",
        }
    }

    /// The hover text names the zone and the action. Arrow keys have no
    /// separate zone name, so the action alone is shown once.
    fn tooltip(self) -> String {
        let action = action_label(self.action());
        if self.description() == action {
            action
        } else {
            format!("{} · {action}", self.description())
        }
    }

    /// Whether the zone is an arrow key in a cluster.
    fn is_arrow(self) -> bool {
        matches!(self.mark(), Mark::Arrow(_))
    }

    pub(super) fn rect(self, layout: MouseLayout) -> Rect {
        let body = layout.body;
        let mid = body.center().x;
        let top = body.top();
        let size =
            |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        let key = |center: Pos2, dx: f32, dy: f32| {
            Rect::from_center_size(center + Vec2::new(dx, dy) * STEP, Vec2::splat(KEY))
        };
        match self {
            Self::Left => Rect::from_min_max(
                Pos2::new(body.left() + 3.0, top + 3.0),
                Pos2::new(mid - 9.5, top + 44.0),
            ),
            Self::Right => Rect::from_min_max(
                Pos2::new(mid + 9.5, top + 3.0),
                Pos2::new(body.right() - 3.0, top + 44.0),
            ),
            Self::Middle => size(mid - 8.0, top + 6.0, 16.0, 50.0),
            Self::Back => size(body.left() - 19.0, top + 38.0, 17.0, 20.0),
            Self::Forward => size(body.left() - 19.0, top + 62.0, 17.0, 20.0),
            Self::WheelUp => key(layout.scroll, 0.0, -1.0),
            Self::WheelDown => key(layout.scroll, 0.0, 1.0),
            Self::ScrollLeft => key(layout.scroll, -1.0, 0.0),
            Self::ScrollRight => key(layout.scroll, 1.0, 0.0),
            Self::MoveUp => key(layout.motion, 0.0, -1.0),
            Self::MoveDown => key(layout.motion, 0.0, 1.0),
            Self::MoveLeft => key(layout.motion, -1.0, 0.0),
            Self::MoveRight => key(layout.motion, 1.0, 0.0),
        }
    }

    /// Corner radius of the hover and selection outline.
    fn radius(self) -> f32 {
        match self {
            Self::Left | Self::Right => 10.0,
            Self::Middle => 8.0,
            _ => 4.0,
        }
    }
}

/// Paint the mouse body, its split buttons and its wheel.
fn paint_body(painter: &egui::Painter, layout: MouseLayout) {
    let body = layout.body;
    let outline = Stroke::new(1.2_f32, crate::style::MOUSE_ACCENT_STROKE);
    let body_fill = crate::style::CONTROL_BG;
    let key_fill = crate::style::MOUSE_SHELL;
    let mid = body.center().x;
    let top = body.top();
    painter.rect(
        body,
        CornerRadius {
            nw: 30,
            ne: 30,
            sw: 26,
            se: 26,
        },
        body_fill,
        outline,
        StrokeKind::Inside,
    );
    // The two main buttons are the top of the body split by a seam.
    for (rect, radius) in [
        (
            MouseZone::Left.rect(layout),
            CornerRadius {
                nw: 27,
                ne: 2,
                sw: 5,
                se: 2,
            },
        ),
        (
            MouseZone::Right.rect(layout),
            CornerRadius {
                nw: 2,
                ne: 27,
                sw: 2,
                se: 5,
            },
        ),
    ] {
        painter.rect_filled(rect, radius, key_fill);
    }
    // The wheel is a ribbed pill in the seam.
    let wheel = Rect::from_min_size(Pos2::new(mid - 5.0, top + 8.0), Vec2::new(10.0, 20.0));
    painter.rect(
        wheel,
        5.0,
        crate::style::MOUSE_STROKE,
        stroke(painter, crate::style::MOUSE_GLYPH),
        StrokeKind::Inside,
    );
    for step in 1..4 {
        let y = wheel.top() + 5.5 * step as f32 - 1.0;
        painter.line_segment(
            [
                Pos2::new(wheel.left() + 2.4, y),
                Pos2::new(wheel.right() - 2.4, y),
            ],
            Stroke::new(1.0_f32, crate::style::MOUSE_GLYPH),
        );
    }
    painter.text(
        Pos2::new(mid, top + 40.0),
        egui::Align2::CENTER_CENTER,
        "M3",
        egui::FontId::proportional(8.5),
        TEXT,
    );
}

/// An arrow cluster: four keys around a quiet centre dot.
fn paint_cluster(painter: &egui::Painter, center: Pos2, title: &str) {
    let width = STEP * 3.0;
    let area = Rect::from_center_size(center, Vec2::splat(width));
    painter.rect(
        area,
        9.0,
        crate::style::MOUSE_BODY,
        Stroke::new(1.0_f32, crate::style::MOUSE_DIVIDER),
        StrokeKind::Inside,
    );
    painter.circle_filled(center, 2.0, crate::style::MOUSE_STROKE);
    painter.text(
        Pos2::new(center.x, area.bottom() + 5.0),
        egui::Align2::CENTER_TOP,
        title,
        egui::FontId::proportional(8.5),
        TEXT_DIM,
    );
}

/// The mouse panel. M1/M2 split the top of the body, M3 is the wheel, M4/M5
/// are the side buttons (M4 above M5), and the two clusters carry the scroll
/// and pointer-move directions.
pub(super) fn mouse_visual(
    ui: &mut Ui,
    width: f32,
    height: f32,
    current: &str,
) -> Option<DockPick> {
    let box_width = width.min(MOUSE_WIDTH);
    let box_height = height.max(DOCK_VISUAL_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(box_width, box_height), Sense::hover());
    panel_box(ui, rect, "");
    let content = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.center().y - 4.0),
        Vec2::new(box_width, DOCK_VISUAL_HEIGHT),
    );
    let layout = mouse_layout(content);
    let painter = ui.painter_at(rect);
    paint_body(&painter, layout);
    paint_cluster(&painter, layout.scroll, "SCROLL");
    paint_cluster(&painter, layout.motion, "MOVE");
    let mut picked = None;
    for zone in MOUSE_ZONES {
        let boxed = zone.is_arrow() || matches!(zone, MouseZone::Back | MouseZone::Forward);
        merge_pick(
            &mut picked,
            zone_pick(
                ui,
                zone.action(),
                zone.rect(layout),
                zone.action(),
                zone.mark(),
                current,
                PickStyle {
                    font: 8.5,
                    boxed,
                    radius: zone.radius(),
                    tooltip: &zone.tooltip(),
                },
            ),
        );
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
    fn hover_text_names_an_action_only_once() {
        for zone in MOUSE_ZONES {
            let tip = zone.tooltip();
            let action = action_label(zone.action());
            assert_eq!(
                tip.matches(&action).count(),
                1,
                "{zone:?} repeats its action in {tip:?}"
            );
        }
        assert_eq!(MouseZone::ScrollLeft.tooltip(), "Scroll Left");
        assert_eq!(MouseZone::Left.tooltip(), "M1 Left Button · Left Click");
    }

    #[test]
    fn mouse_panel_keeps_the_buttons_in_their_places() {
        let panel = Rect::from_min_size(
            Pos2::new(10.0, 20.0),
            Vec2::new(MOUSE_WIDTH, DOCK_VISUAL_HEIGHT),
        );
        let layout = mouse_layout(panel);
        let rect = |zone: MouseZone| zone.rect(layout);
        let body = layout.body;
        assert!(
            body.width() < body.height(),
            "the mouse is taller than wide"
        );
        // M1 and M2 split the top around the wheel.
        assert!(rect(MouseZone::Left).right() < body.center().x);
        assert!(rect(MouseZone::Right).left() > body.center().x);
        assert_eq!(rect(MouseZone::Left).top(), rect(MouseZone::Right).top());
        let wheel = rect(MouseZone::Middle);
        assert!((wheel.center().x - body.center().x).abs() < 0.01);
        assert!(body.contains_rect(wheel));
        // M4 is the upper side button and M5 the lower one, both left of
        // the body and not touching each other.
        let back = rect(MouseZone::Back);
        let forward = rect(MouseZone::Forward);
        assert!(back.bottom() < forward.top());
        assert!(back.right() <= body.left() && forward.right() <= body.left());
        assert!(back.left() >= panel.left() && forward.left() >= panel.left());
        // Each cluster is a plus: up above down, left before right.
        for (up, down, left, right) in [
            (
                MouseZone::WheelUp,
                MouseZone::WheelDown,
                MouseZone::ScrollLeft,
                MouseZone::ScrollRight,
            ),
            (
                MouseZone::MoveUp,
                MouseZone::MoveDown,
                MouseZone::MoveLeft,
                MouseZone::MoveRight,
            ),
        ] {
            assert!(rect(up).bottom() <= rect(down).top());
            assert!(rect(left).right() <= rect(right).left());
            assert!((rect(up).center().x - rect(down).center().x).abs() < 0.01);
            assert!((rect(left).center().y - rect(right).center().y).abs() < 0.01);
        }
        // Nothing overlaps and everything stays inside the panel.
        for (index, a) in MOUSE_ZONES.iter().enumerate() {
            assert!(panel.contains_rect(rect(*a)), "{a:?} leaves the panel");
            for b in &MOUSE_ZONES[index + 1..] {
                assert!(!rect(*a).intersects(rect(*b)), "{a:?} overlaps {b:?}");
            }
        }
        assert_eq!(MouseZone::Back.mark(), Mark::Text("M4"));
        assert_eq!(MouseZone::Forward.mark(), Mark::Text("M5"));
    }
}
