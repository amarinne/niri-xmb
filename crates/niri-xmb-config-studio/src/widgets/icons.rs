//! Painted icons for the studio. The studio font lacks most symbol glyphs,
//! so every icon is drawn.
//!
//! Icons must stay legible at low resolution. Every edge is snapped to a
//! physical pixel and every stroke is a whole number of pixels, so a frame
//! has the same crisp border on every side at any scale. Solid fills carry
//! the meaning (the target frame, the active part); thin detail does not.

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// Stroke width in points before snapping. The snapped width is at least
/// one physical pixel.
const STROKE: f32 = 1.4;

fn snap(painter: &Painter, value: f32) -> f32 {
    let ppp = painter.pixels_per_point();
    (value * ppp).round() / ppp
}

/// Stroke width: a whole number of physical pixels, never thinner than one.
pub(crate) fn thickness(painter: &Painter) -> f32 {
    let ppp = painter.pixels_per_point();
    (STROKE * ppp).round().max(1.0) / ppp
}

pub(crate) fn stroke(painter: &Painter, color: Color32) -> Stroke {
    Stroke::new(thickness(painter), color)
}

/// The same colour at a lower opacity, for the quiet parts of an icon.
pub(crate) fn dim(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// A square drawing grid whose origin sits on a physical pixel. Coordinates
/// are in points from the top-left corner; every rect drawn through it is
/// snapped to whole pixels.
#[derive(Clone, Copy)]
pub(crate) struct Grid {
    origin: Pos2,
}

impl Grid {
    /// A grid of `size` points centred on `center`.
    pub(crate) fn centered(painter: &Painter, center: Pos2, size: f32) -> Self {
        Self {
            origin: Pos2::new(
                snap(painter, center.x - size * 0.5),
                snap(painter, center.y - size * 0.5),
            ),
        }
    }

    fn rect(&self, painter: &Painter, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        let min = Pos2::new(
            snap(painter, self.origin.x + x0),
            snap(painter, self.origin.y + y0),
        );
        let max = Pos2::new(
            snap(painter, self.origin.x + x1),
            snap(painter, self.origin.y + y1),
        );
        // Never collapse a part to nothing.
        let step = 1.0 / painter.pixels_per_point();
        Rect::from_min_max(
            min,
            Pos2::new(max.x.max(min.x + step), max.y.max(min.y + step)),
        )
    }

    /// A solid rectangle.
    pub(crate) fn fill(
        &self,
        painter: &Painter,
        (x0, y0, x1, y1): (f32, f32, f32, f32),
        color: Color32,
    ) {
        painter.rect_filled(self.rect(painter, x0, y0, x1, y1), 0.0, color);
    }

    /// A rectangle border drawn inward from the snapped outer edge as four
    /// solid bars.
    pub(crate) fn frame(
        &self,
        painter: &Painter,
        (x0, y0, x1, y1): (f32, f32, f32, f32),
        color: Color32,
    ) {
        let outer = self.rect(painter, x0, y0, x1, y1);
        let t = thickness(painter);
        let bars = [
            Rect::from_min_max(outer.min, Pos2::new(outer.max.x, outer.min.y + t)),
            Rect::from_min_max(Pos2::new(outer.min.x, outer.max.y - t), outer.max),
            Rect::from_min_max(
                Pos2::new(outer.min.x, outer.min.y + t),
                Pos2::new(outer.min.x + t, outer.max.y - t),
            ),
            Rect::from_min_max(
                Pos2::new(outer.max.x - t, outer.min.y + t),
                Pos2::new(outer.max.x, outer.max.y - t),
            ),
        ];
        for bar in bars {
            painter.rect_filled(bar, 0.0, color);
        }
    }

    /// A short thick line, snapped at both ends.
    pub(crate) fn line(
        &self,
        painter: &Painter,
        (x0, y0): (f32, f32),
        (x1, y1): (f32, f32),
        color: Color32,
    ) {
        let point = |x: f32, y: f32| {
            Pos2::new(
                snap(painter, self.origin.x + x),
                snap(painter, self.origin.y + y),
            )
        };
        painter.line_segment([point(x0, y0), point(x1, y1)], stroke(painter, color));
    }

    /// A solid triangle pointing along the unit axis vector `dir`, centred
    /// on `(x, y)`, `size` points across.
    pub(crate) fn arrowhead(
        &self,
        painter: &Painter,
        (x, y): (f32, f32),
        dir: Vec2,
        size: f32,
        color: Color32,
    ) {
        let center = Pos2::new(self.origin.x + x, self.origin.y + y);
        let side = Vec2::new(-dir.y, dir.x);
        let half = size * 0.5;
        painter.add(Shape::convex_polygon(
            vec![
                center + dir * half,
                center - dir * half * 0.8 + side * half,
                center - dir * half * 0.8 - side * half,
            ],
            color,
            Stroke::NONE,
        ));
    }
}

/// An open chevron pointing along `dir` (a unit axis vector), `size` wide.
pub(crate) fn paint_chevron(painter: &Painter, center: Pos2, dir: Vec2, size: f32, color: Color32) {
    let half = size * 0.5;
    let side = Vec2::new(-dir.y, dir.x);
    let tip = center + dir * (half * 0.55);
    let back = center - dir * (half * 0.55);
    let points = [back + side * half, tip, back - side * half]
        .map(|point| Pos2::new(snap(painter, point.x), snap(painter, point.y)));
    painter.add(Shape::line(points.to_vec(), stroke(painter, color)));
}

/// Two stacked pages: the mark for a modifier that opens extra pages.
pub(crate) fn paint_pages(painter: &Painter, rect: Rect, color: Color32) {
    let grid = Grid::centered(painter, rect.center(), 9.0);
    grid.frame(painter, (0.0, 0.0, 6.0, 6.0), dim(color, 170));
    grid.fill(painter, (3.0, 3.0, 9.0, 9.0), color);
}

/// Trash bin: clear the binding.
pub(crate) fn paint_trash(painter: &Painter, rect: Rect, color: Color32) {
    let grid = Grid::centered(painter, rect.center(), 13.0);
    // Lid, handle, then the body with two ribs.
    grid.frame(painter, (2.0, 3.0, 11.0, 4.5), color);
    grid.frame(painter, (5.0, 1.2, 8.0, 3.0), color);
    grid.frame(painter, (3.0, 4.5, 10.0, 12.0), color);
    grid.line(painter, (5.5, 6.0), (5.5, 10.5), color);
    grid.line(painter, (7.5, 6.0), (7.5, 10.5), color);
}

/// Circular arrow: restore a value to its default.
pub(crate) fn paint_refresh(painter: &Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    let radius = (rect.width().min(rect.height()) * 0.32).max(4.0);
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = std::f32::consts::PI * 1.55;
    let mut points = Vec::with_capacity(25);
    for index in 0..=24 {
        let angle = start + sweep * index as f32 / 24.0;
        points.push(Pos2::new(
            snap(painter, center.x + angle.cos() * radius),
            snap(painter, center.y + angle.sin() * radius),
        ));
    }
    let stroke = stroke(painter, color);
    painter.add(Shape::line(points.clone(), stroke));
    let tip = points[points.len() - 1];
    let tangent = Vec2::new(
        (start + sweep).cos() - (start + sweep - 0.1).cos(),
        (start + sweep).sin() - (start + sweep - 0.1).sin(),
    )
    .normalized();
    let side = Vec2::new(-tangent.y, tangent.x);
    let back = tip - tangent * 4.5;
    painter.line_segment([tip, back + side * 3.0], stroke);
    painter.line_segment([tip, back - side * 3.0], stroke);
}

/// Keyboard: the Buttons tab.
pub(crate) fn paint_keyboard(painter: &Painter, rect: Rect, color: Color32) {
    let grid = Grid::centered(painter, rect.center(), 16.0);
    grid.frame(painter, (1.0, 3.5, 15.0, 12.5), color);
    grid.fill(painter, (3.5, 6.0, 5.5, 7.5), color);
    grid.fill(painter, (7.0, 6.0, 9.0, 7.5), color);
    grid.fill(painter, (10.5, 6.0, 12.5, 7.5), color);
    grid.fill(painter, (4.5, 9.0, 11.5, 10.5), color);
}

/// Clock: the Diagnostics tab.
pub(crate) fn paint_clock(painter: &Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    painter.circle_stroke(center, 6.2, stroke(painter, color));
    painter.add(Shape::line(
        vec![
            center + Vec2::new(0.0, -3.6),
            center,
            center + Vec2::new(2.8, 1.6),
        ],
        stroke(painter, color),
    ));
}

/// Gear: the Device Settings tab.
pub(crate) fn paint_gear(painter: &Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    painter.circle_stroke(center, 3.0, stroke(painter, color));
    for index in 0..8 {
        let angle = std::f32::consts::TAU * index as f32 / 8.0;
        let dir = Vec2::new(angle.cos(), angle.sin());
        painter.line_segment(
            [center + dir * 4.8, center + dir * 6.6],
            Stroke::new(thickness(painter) + 0.5, color),
        );
    }
}
