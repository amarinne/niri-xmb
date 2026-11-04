//! Painted icons for the studio. The studio font lacks most symbol glyphs,
//! so every icon is drawn. One style for all of them: 1.4 pt strokes, round
//! caps, a 16 pt square grid, and a tint fill to mark the active part.

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

/// Stroke width shared by every icon.
pub(crate) const STROKE: f32 = 1.4;

pub(crate) fn stroke(color: Color32) -> Stroke {
    Stroke::new(STROKE, color)
}

/// The same colour at a lower opacity, for the quiet parts of an icon.
pub(crate) fn dim(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// Tint used to fill the active part of an icon.
pub(crate) fn tint(color: Color32) -> Color32 {
    dim(color, 64)
}

/// Round end cap for a stroke that ends in free space.
fn cap(painter: &Painter, at: Pos2, color: Color32) {
    painter.circle_filled(at, STROKE * 0.5, color);
}

fn polyline(painter: &Painter, points: Vec<Pos2>, color: Color32) {
    if let (Some(first), Some(last)) = (points.first().copied(), points.last().copied()) {
        cap(painter, first, color);
        cap(painter, last, color);
    }
    painter.add(Shape::line(points, stroke(color)));
}

/// An open chevron pointing along `dir` (a unit axis vector), `size` wide.
pub(crate) fn paint_chevron(painter: &Painter, center: Pos2, dir: Vec2, size: f32, color: Color32) {
    let half = size * 0.5;
    let side = Vec2::new(-dir.y, dir.x);
    let tip = center + dir * (half * 0.55);
    let back = center - dir * (half * 0.55);
    polyline(
        painter,
        vec![back + side * half, tip, back - side * half],
        color,
    );
}

/// Two stacked pages: the mark for a modifier that opens extra pages.
pub(crate) fn paint_pages(painter: &Painter, rect: Rect, color: Color32) {
    let unit = rect.width().min(rect.height());
    let page = unit * 0.68;
    let origin = rect.center() - Vec2::splat(unit * 0.5);
    let back = Rect::from_min_size(origin, Vec2::splat(page));
    let front = Rect::from_min_size(origin + Vec2::splat(unit - page), Vec2::splat(page));
    polyline(
        painter,
        vec![back.left_bottom(), back.left_top(), back.right_top()],
        dim(color, 170),
    );
    painter.rect_filled(front, 1.5, tint(color));
    painter.rect_stroke(front, 1.5, stroke(color), StrokeKind::Inside);
}

/// A window frame. `titled` adds a title bar line.
pub(crate) fn paint_frame(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    color: Color32,
    filled: bool,
    titled: bool,
) {
    if filled {
        painter.rect_filled(rect, radius, tint(color));
    }
    painter.rect_stroke(rect, radius, stroke(color), StrokeKind::Inside);
    if titled && rect.height() > 7.0 {
        let y = rect.top() + 3.2;
        painter.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            stroke(color),
        );
    }
}

/// Keyboard: the Buttons tab.
pub(crate) fn paint_keyboard(painter: &Painter, rect: Rect, color: Color32) {
    let body = Rect::from_center_size(rect.center(), Vec2::new(14.0, 9.5));
    painter.rect_stroke(body, 2.0, stroke(color), StrokeKind::Inside);
    for row in 0..2 {
        for column in 0..3 {
            painter.circle_filled(
                Pos2::new(
                    body.left() + 3.4 + column as f32 * 3.6,
                    body.top() + 2.9 + row as f32 * 2.2,
                ),
                0.55,
                color,
            );
        }
    }
    painter.line_segment(
        [
            Pos2::new(body.left() + 3.6, body.bottom() - 2.0),
            Pos2::new(body.right() - 3.6, body.bottom() - 2.0),
        ],
        stroke(color),
    );
}

/// Clock: the Diagnostics tab.
pub(crate) fn paint_clock(painter: &Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    painter.circle_stroke(center, 6.2, stroke(color));
    polyline(
        painter,
        vec![
            center + Vec2::new(0.0, -3.6),
            center,
            center + Vec2::new(2.8, 1.6),
        ],
        color,
    );
}

/// Gear: the Device Settings tab.
pub(crate) fn paint_gear(painter: &Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    painter.circle_stroke(center, 3.0, stroke(color));
    for index in 0..8 {
        let angle = std::f32::consts::TAU * index as f32 / 8.0;
        let dir = Vec2::new(angle.cos(), angle.sin());
        painter.line_segment(
            [center + dir * 4.8, center + dir * 6.6],
            Stroke::new(STROKE + 0.4, color),
        );
    }
}
