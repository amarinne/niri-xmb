//! Vector D-pad artwork parsed from the Xbox controller SVG.

use super::hotspots::{HotspotShape, Template};
use crate::StudioApp;
use eframe::egui;
use egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

const CONTROLLER_XBOX_SVG: &str = include_str!("../../../../assets/controller-xbox.svg");

#[derive(Clone, Debug)]
pub(super) struct DpadVectorArtwork {
    pub(super) up_polygon: Vec<Pos2>,
    pub(super) up_arrow: [Pos2; 3],
    pub(super) right_polygon: Vec<Pos2>,
    pub(super) right_arrow: [Pos2; 3],
    pub(super) down_polygon: Vec<Pos2>,
    pub(super) down_arrow: [Pos2; 3],
    pub(super) left_polygon: Vec<Pos2>,
    pub(super) left_arrow: [Pos2; 3],
    pub(super) stroke_color: Color32,
    pub(super) stroke_width: f32,
    pub(super) fill_color: Color32,
    pub(super) arrow_color: Color32,
}

static DPAD_ARTWORK: std::sync::LazyLock<DpadVectorArtwork> =
    std::sync::LazyLock::new(|| DpadVectorArtwork::parse(CONTROLLER_XBOX_SVG));

impl DpadVectorArtwork {
    pub(super) fn global() -> &'static Self {
        &DPAD_ARTWORK
    }

    /// Paint the Switch Pro controller body. The Xbox and DS4 maps use
    /// shipped reference art; this template stays resolution independent by
    /// drawing its silhouette and controls directly in the egui painter.
    pub(super) fn paint_switch(painter: &Painter, rect: Rect) {
        let point = |x: f32, y: f32| {
            Pos2::new(
                rect.min.x + x / 441.0 * rect.width(),
                rect.min.y + y / 403.0 * rect.height(),
            )
        };
        let polygon =
            |points: &[(f32, f32)]| points.iter().map(|&(x, y)| point(x, y)).collect::<Vec<_>>();
        let body_fill = Color32::from_rgba_unmultiplied(24, 31, 42, 245);
        let body_stroke = Stroke::new(2.0_f32, Color32::from_rgb(135, 166, 199));
        let shadow = polygon(&[
            (78.0, 70.0),
            (130.0, 32.0),
            (187.0, 57.0),
            (254.0, 57.0),
            (311.0, 32.0),
            (363.0, 70.0),
            (408.0, 157.0),
            (383.0, 302.0),
            (329.0, 349.0),
            (267.0, 319.0),
            (220.0, 280.0),
            (173.0, 319.0),
            (111.0, 349.0),
            (57.0, 302.0),
            (32.0, 157.0),
        ]);
        let body = polygon(&[
            (78.0, 62.0),
            (130.0, 24.0),
            (187.0, 49.0),
            (254.0, 49.0),
            (311.0, 24.0),
            (363.0, 62.0),
            (408.0, 149.0),
            (383.0, 294.0),
            (329.0, 341.0),
            (267.0, 311.0),
            (220.0, 272.0),
            (173.0, 311.0),
            (111.0, 341.0),
            (57.0, 294.0),
            (32.0, 149.0),
        ]);
        painter.add(egui::Shape::convex_polygon(
            shadow,
            Color32::from_rgba_unmultiplied(0, 0, 0, 90),
            Stroke::NONE,
        ));
        painter.add(egui::Shape::convex_polygon(body, body_fill, body_stroke));

        let shoulder = |x: f32, y: f32, w: f32, h: f32, label: &str| {
            let shoulder_rect = Rect::from_min_max(point(x, y), point(x + w, y + h));
            painter.rect_filled(shoulder_rect, 7.0, Color32::from_rgb(40, 52, 68));
            painter.rect_stroke(
                shoulder_rect,
                7.0,
                Stroke::new(1.0_f32, body_stroke.color),
                StrokeKind::Inside,
            );
            painter.text(
                shoulder_rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::monospace(10.0),
                Color32::from_rgb(193, 215, 238),
            );
        };
        shoulder(92.0, 57.0, 92.0, 25.0, "ZL");
        shoulder(257.0, 57.0, 92.0, 25.0, "ZR");
        shoulder(95.0, 88.0, 82.0, 20.0, "L");
        shoulder(264.0, 88.0, 82.0, 20.0, "R");

        let stick = |center: (f32, f32)| {
            let c = point(center.0, center.1);
            let radius = rect.width() * 0.045;
            painter.circle_filled(c, radius, Color32::from_rgb(54, 69, 88));
            painter.circle_stroke(
                c,
                radius,
                Stroke::new(1.5_f32, Color32::from_rgb(155, 183, 212)),
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - radius * 0.7, c.y),
                    Pos2::new(c.x + radius * 0.7, c.y),
                ],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(193, 215, 238, 65)),
            );
            painter.line_segment(
                [
                    Pos2::new(c.x, c.y - radius * 0.7),
                    Pos2::new(c.x, c.y + radius * 0.7),
                ],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(193, 215, 238, 65)),
            );
        };
        stick((128.0, 161.0));
        stick((311.0, 255.0));

        let dpad = Rect::from_center_size(
            point(132.0, 262.0),
            Vec2::new(rect.width() * 0.14, rect.height() * 0.18),
        );
        painter.rect_filled(dpad, 5.0, Color32::from_rgb(43, 57, 74));
        painter.rect_stroke(
            dpad,
            5.0,
            Stroke::new(1.2_f32, Color32::from_rgb(135, 166, 199)),
            StrokeKind::Inside,
        );
        painter.line_segment(
            [
                Pos2::new(dpad.center().x, dpad.top() + 4.0),
                Pos2::new(dpad.center().x, dpad.bottom() - 4.0),
            ],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(193, 215, 238, 75)),
        );
        painter.line_segment(
            [
                Pos2::new(dpad.left() + 4.0, dpad.center().y),
                Pos2::new(dpad.right() - 4.0, dpad.center().y),
            ],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(193, 215, 238, 75)),
        );

        for (x, y, label) in [
            (309.0, 119.0, "X"),
            (285.0, 143.0, "Y"),
            (333.0, 143.0, "A"),
            (309.0, 167.0, "B"),
        ] {
            let center = point(x, y);
            let radius = rect.width() * 0.022;
            painter.circle_filled(center, radius, Color32::from_rgb(43, 57, 74));
            painter.circle_stroke(
                center,
                radius,
                Stroke::new(1.2_f32, Color32::from_rgb(193, 215, 238)),
            );
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::monospace(10.0),
                Color32::from_rgb(230, 238, 248),
            );
        }
        for (x, y, label) in [
            (180.0, 142.0, "−"),
            (261.0, 142.0, "+"),
            (218.0, 181.0, "CAPTURE"),
            (241.0, 181.0, "HOME"),
        ] {
            let center = point(x, y);
            let radius = rect.width() * if label.len() > 1 { 0.018 } else { 0.016 };
            painter.circle_filled(center, radius, Color32::from_rgb(43, 57, 74));
            painter.circle_stroke(
                center,
                radius,
                Stroke::new(1.0_f32, Color32::from_rgb(135, 166, 199)),
            );
            if label.len() == 1 {
                painter.text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::monospace(10.0),
                    Color32::from_rgb(230, 238, 248),
                );
            } else {
                painter.text(
                    Pos2::new(center.x, center.y + rect.height() * 0.025),
                    egui::Align2::CENTER_TOP,
                    label,
                    egui::FontId::monospace(5.0),
                    Color32::from_rgb(193, 215, 238),
                );
            }
        }
    }

    pub(super) fn parse(svg: &str) -> Self {
        let (stroke_color, stroke_width, fill_color, arrow_color) = Self::parse_style(svg);
        let (up_polygon, up_arrow) = Self::parse_direction(svg, "up");
        let (right_polygon, right_arrow) = Self::parse_direction(svg, "right");
        let (down_polygon, down_arrow) = Self::parse_direction(svg, "down");
        let (left_polygon, left_arrow) = Self::parse_direction(svg, "left");

        Self {
            up_polygon,
            up_arrow,
            right_polygon,
            right_arrow,
            down_polygon,
            down_arrow,
            left_polygon,
            left_arrow,
            stroke_color,
            stroke_width,
            fill_color,
            arrow_color,
        }
    }

    pub(super) fn polygon_for(
        &self,
        template: Template,
        rect: Rect,
        shape: HotspotShape,
    ) -> Option<Vec<Pos2>> {
        let (raw_pts, _) = self.raw_direction(shape)?;
        let (offset_x, offset_y) = match template {
            Template::Xbox => (0.0, 0.0),
            Template::Ds4 => (-53.0, -78.0),
            Template::Switch => (0.0, 0.0),
        };
        let scale_x = rect.width() / 441.0;
        let scale_y = rect.height() / 403.0;
        Some(
            raw_pts
                .iter()
                .map(|p| {
                    Pos2::new(
                        rect.min.x + (p.x + offset_x) * scale_x,
                        rect.min.y + (p.y + offset_y) * scale_y,
                    )
                })
                .collect(),
        )
    }

    pub(super) fn arrow_for(
        &self,
        template: Template,
        rect: Rect,
        shape: HotspotShape,
    ) -> Option<[Pos2; 3]> {
        let (_, raw_arrow) = self.raw_direction(shape)?;
        let (offset_x, offset_y) = match template {
            Template::Xbox => (0.0, 0.0),
            Template::Ds4 => (-53.0, -78.0),
            Template::Switch => (0.0, 0.0),
        };
        let scale_x = rect.width() / 441.0;
        let scale_y = rect.height() / 403.0;
        let map_pt = |p: &Pos2| {
            Pos2::new(
                rect.min.x + (p.x + offset_x) * scale_x,
                rect.min.y + (p.y + offset_y) * scale_y,
            )
        };
        Some([
            map_pt(&raw_arrow[0]),
            map_pt(&raw_arrow[1]),
            map_pt(&raw_arrow[2]),
        ])
    }

    pub(super) fn raw_direction(&self, shape: HotspotShape) -> Option<(&[Pos2], &[Pos2; 3])> {
        match shape {
            HotspotShape::DpadUp => Some((&self.up_polygon, &self.up_arrow)),
            HotspotShape::DpadRight => Some((&self.right_polygon, &self.right_arrow)),
            HotspotShape::DpadDown => Some((&self.down_polygon, &self.down_arrow)),
            HotspotShape::DpadLeft => Some((&self.left_polygon, &self.left_arrow)),
            _ => None,
        }
    }

    fn extract_css_block<'a>(svg: &'a str, selector: &str) -> Option<&'a str> {
        let start = svg.find(selector)?;
        let open = svg[start..].find('{')?;
        let close = svg[start + open..].find('}')?;
        Some(&svg[start + open + 1..start + open + close])
    }

    pub(super) fn parse_style(svg: &str) -> (Color32, f32, Color32, Color32) {
        let mut stroke_color = Color32::from_rgb(193, 215, 238);
        let mut stroke_width = 2.0_f32;
        let mut fill_color = Color32::from_rgba_unmultiplied(193, 215, 238, 46);
        let mut arrow_color = Color32::from_rgb(193, 215, 238);

        if let Some(body) = Self::extract_css_block(svg, ".button") {
            for decl in body.split(';') {
                let parts: Vec<&str> = decl.split(':').map(str::trim).collect();
                if parts.len() == 2 {
                    match parts[0] {
                        "stroke" => {
                            stroke_color = Self::parse_hex_color(parts[1]).unwrap_or(stroke_color);
                        }
                        "stroke-width" => {
                            stroke_width = parts[1].parse::<f32>().unwrap_or(stroke_width);
                        }
                        "fill" => {
                            fill_color = Self::parse_rgba_color(parts[1]).unwrap_or(fill_color);
                        }
                        _ => {}
                    }
                }
            }
        }

        if let Some(body) = Self::extract_css_block(svg, ".arrow") {
            for decl in body.split(';') {
                let parts: Vec<&str> = decl.split(':').map(str::trim).collect();
                if parts.len() == 2 && parts[0] == "fill" {
                    arrow_color = Self::parse_hex_color(parts[1]).unwrap_or(arrow_color);
                }
            }
        }

        (stroke_color, stroke_width, fill_color, arrow_color)
    }

    pub(super) fn parse_direction(svg: &str, dir_id: &str) -> (Vec<Pos2>, [Pos2; 3]) {
        let id_needle = format!("id=\"dpad-{dir_id}\"");
        let start = svg.find(&id_needle).expect("dpad direction id in SVG");
        let path_slice = &svg[start..];

        let d_start = path_slice.find(" d=\"").expect("path d attribute") + 4;
        let d_end = path_slice[d_start..]
            .find('"')
            .expect("path d closing quote")
            + d_start;
        let d_str = &path_slice[d_start..d_end];
        let polygon = Self::sample_svg_path(d_str, 8);

        let arrow_start = path_slice
            .find("points=\"")
            .expect("arrow points attribute")
            + 8;
        let arrow_end = path_slice[arrow_start..]
            .find('"')
            .expect("arrow points closing quote")
            + arrow_start;
        let points_str = &path_slice[arrow_start..arrow_end];
        let arrow = Self::parse_arrow_points(points_str);

        (polygon, arrow)
    }

    pub(super) fn sample_svg_path(d: &str, steps: usize) -> Vec<Pos2> {
        let tokens = Self::tokenize_svg_path(d);
        let mut points = Vec::new();
        let mut current = Pos2::ZERO;
        let mut idx = 0;

        while idx < tokens.len() {
            let cmd = &tokens[idx];
            idx += 1;
            match cmd.as_str() {
                "M" | "L" => {
                    if idx + 1 < tokens.len() {
                        let x = tokens[idx].parse::<f32>().unwrap_or(0.0);
                        let y = tokens[idx + 1].parse::<f32>().unwrap_or(0.0);
                        idx += 2;
                        current = Pos2::new(x, y);
                        points.push(current);
                    }
                }
                "C" => {
                    while idx + 5 < tokens.len()
                        && !tokens[idx].starts_with(|c: char| c.is_ascii_alphabetic())
                    {
                        let x1 = tokens[idx].parse::<f32>().unwrap_or(0.0);
                        let y1 = tokens[idx + 1].parse::<f32>().unwrap_or(0.0);
                        let x2 = tokens[idx + 2].parse::<f32>().unwrap_or(0.0);
                        let y2 = tokens[idx + 3].parse::<f32>().unwrap_or(0.0);
                        let x = tokens[idx + 4].parse::<f32>().unwrap_or(0.0);
                        let y = tokens[idx + 5].parse::<f32>().unwrap_or(0.0);
                        idx += 6;

                        let p0 = current;
                        let p1 = Pos2::new(x1, y1);
                        let p2 = Pos2::new(x2, y2);
                        let p3 = Pos2::new(x, y);

                        for step in 1..=steps {
                            let t = step as f32 / steps as f32;
                            let inv_t = 1.0 - t;
                            let bx = inv_t.powi(3) * p0.x
                                + 3.0 * inv_t.powi(2) * t * p1.x
                                + 3.0 * inv_t * t.powi(2) * p2.x
                                + t.powi(3) * p3.x;
                            let by = inv_t.powi(3) * p0.y
                                + 3.0 * inv_t.powi(2) * t * p1.y
                                + 3.0 * inv_t * t.powi(2) * p2.y
                                + t.powi(3) * p3.y;
                            points.push(Pos2::new(bx, by));
                        }
                        current = p3;
                    }
                }
                "Z" | "z" => {}
                _ => {}
            }
        }
        points
    }

    pub(super) fn parse_arrow_points(points_str: &str) -> [Pos2; 3] {
        let mut coords = Vec::new();
        for item in points_str.split_whitespace() {
            let pair: Vec<&str> = item.split(',').collect();
            if pair.len() == 2 {
                let parsed_x = pair[0].parse::<f32>();
                let parsed_y = pair[1].parse::<f32>();
                if let (Ok(x), Ok(y)) = (parsed_x, parsed_y) {
                    coords.push(Pos2::new(x, y));
                }
            }
        }
        if coords.len() == 3 {
            [coords[0], coords[1], coords[2]]
        } else {
            [Pos2::ZERO, Pos2::ZERO, Pos2::ZERO]
        }
    }

    pub(super) fn tokenize_svg_path(d: &str) -> Vec<String> {
        let mut tokens = Vec::new();
        let mut current = String::new();
        for ch in d.chars() {
            if ch.is_ascii_alphabetic() {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
                tokens.push(ch.to_string());
            } else if ch.is_ascii_whitespace() || ch == ',' {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            } else if ch == '-' || ch == '+' {
                if !current.is_empty() && !current.ends_with('e') && !current.ends_with('E') {
                    tokens.push(std::mem::take(&mut current));
                }
                current.push(ch);
            } else {
                current.push(ch);
            }
        }
        if !current.is_empty() {
            tokens.push(current);
        }
        tokens
    }

    pub(super) fn parse_hex_color(hex: &str) -> Option<Color32> {
        let hex = hex.trim().strip_prefix('#')?;
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Color32::from_rgb(r, g, b))
        } else {
            None
        }
    }

    pub(super) fn parse_rgba_color(s: &str) -> Option<Color32> {
        let inner = s.trim().strip_prefix("rgba(")?.strip_suffix(')')?;
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() == 4 {
            let r: u8 = parts[0].parse().ok()?;
            let g: u8 = parts[1].parse().ok()?;
            let b: u8 = parts[2].parse().ok()?;
            let a: f32 = parts[3].parse().ok()?;
            Some(Color32::from_rgba_unmultiplied(
                r,
                g,
                b,
                (a * 255.0).round() as u8,
            ))
        } else {
            None
        }
    }
}

impl StudioApp {
    pub(super) fn dpad_polygon(
        template: Template,
        rect: Rect,
        shape: HotspotShape,
    ) -> Option<Vec<Pos2>> {
        DpadVectorArtwork::global().polygon_for(template, rect, shape)
    }

    pub(super) fn dpad_arrow(
        template: Template,
        rect: Rect,
        shape: HotspotShape,
    ) -> Option<[Pos2; 3]> {
        DpadVectorArtwork::global().arrow_for(template, rect, shape)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Vec2;

    #[test]
    fn dpad_polygon_matches_vector_artwork_geometry_and_palette() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(441.0, 403.0));

        let art = DpadVectorArtwork::global();
        let (stroke, fill, stroke_width) = (art.stroke_color, art.fill_color, art.stroke_width);
        assert_eq!(stroke, Color32::from_rgb(193, 215, 238));
        assert_eq!(fill, Color32::from_rgba_unmultiplied(193, 215, 238, 46));
        assert!((stroke_width - 2.0).abs() < 1e-4);
        assert_eq!(art.arrow_color, Color32::from_rgb(193, 215, 238));

        for shape in [
            HotspotShape::DpadUp,
            HotspotShape::DpadDown,
            HotspotShape::DpadLeft,
            HotspotShape::DpadRight,
        ] {
            let pts = StudioApp::dpad_polygon(Template::Xbox, rect, shape).unwrap();
            assert!(
                pts.len() > 20,
                "{shape:?} must have smooth curved boundary points"
            );
            let arrow = StudioApp::dpad_arrow(Template::Xbox, rect, shape).unwrap();
            assert_eq!(
                arrow.len(),
                3,
                "{shape:?} arrow must have 3 triangle vertices"
            );
        }

        // Inward tapering toward D-pad center (166, 238)
        let up = StudioApp::dpad_polygon(Template::Xbox, rect, HotspotShape::DpadUp).unwrap();
        let up_outer: Vec<_> = up.iter().filter(|p| p.y < 215.0).collect();
        let up_inner: Vec<_> = up.iter().filter(|p| p.y > 225.0).collect();
        let up_outer_width = up_outer
            .iter()
            .map(|p| p.x)
            .fold(f32::NEG_INFINITY, f32::max)
            - up_outer.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
        let up_inner_width = up_inner
            .iter()
            .map(|p| p.x)
            .fold(f32::NEG_INFINITY, f32::max)
            - up_inner.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
        assert!(
            up_outer_width > up_inner_width,
            "DpadUp must taper inward toward center: outer={up_outer_width}, inner={up_inner_width}"
        );

        let down = StudioApp::dpad_polygon(Template::Xbox, rect, HotspotShape::DpadDown).unwrap();
        let down_outer: Vec<_> = down.iter().filter(|p| p.y > 260.0).collect();
        let down_inner: Vec<_> = down.iter().filter(|p| p.y < 250.0).collect();
        let down_outer_width = down_outer
            .iter()
            .map(|p| p.x)
            .fold(f32::NEG_INFINITY, f32::max)
            - down_outer.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
        let down_inner_width = down_inner
            .iter()
            .map(|p| p.x)
            .fold(f32::NEG_INFINITY, f32::max)
            - down_inner.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
        assert!(
            down_outer_width > down_inner_width,
            "DpadDown must taper inward toward center: outer={down_outer_width}, inner={down_inner_width}"
        );

        let left = StudioApp::dpad_polygon(Template::Xbox, rect, HotspotShape::DpadLeft).unwrap();
        let left_outer: Vec<_> = left.iter().filter(|p| p.x < 142.0).collect();
        let left_inner: Vec<_> = left.iter().filter(|p| p.x > 152.0).collect();
        let left_outer_height = left_outer
            .iter()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max)
            - left_outer.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        let left_inner_height = left_inner
            .iter()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max)
            - left_inner.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        assert!(
            left_outer_height > left_inner_height,
            "DpadLeft must taper inward toward center: outer={left_outer_height}, inner={left_inner_height}"
        );

        let right = StudioApp::dpad_polygon(Template::Xbox, rect, HotspotShape::DpadRight).unwrap();
        let right_outer: Vec<_> = right.iter().filter(|p| p.x > 190.0).collect();
        let right_inner: Vec<_> = right.iter().filter(|p| p.x < 180.0).collect();
        let right_outer_height = right_outer
            .iter()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max)
            - right_outer
                .iter()
                .map(|p| p.y)
                .fold(f32::INFINITY, f32::min);
        let right_inner_height = right_inner
            .iter()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max)
            - right_inner
                .iter()
                .map(|p| p.y)
                .fold(f32::INFINITY, f32::min);
        assert!(
            right_outer_height > right_inner_height,
            "DpadRight must taper inward toward center: outer={right_outer_height}, inner={right_inner_height}"
        );

        // Invariant: DS4 geometry is translated by (-53, -78) relative to Xbox geometry
        for shape in [
            HotspotShape::DpadUp,
            HotspotShape::DpadDown,
            HotspotShape::DpadLeft,
            HotspotShape::DpadRight,
        ] {
            let xbox_pts = StudioApp::dpad_polygon(Template::Xbox, rect, shape).unwrap();
            let ds4_pts = StudioApp::dpad_polygon(Template::Ds4, rect, shape).unwrap();
            assert_eq!(xbox_pts.len(), ds4_pts.len());
            for (p_xbox, p_ds4) in xbox_pts.iter().zip(ds4_pts.iter()) {
                assert!(
                    (p_xbox.x - 53.0 - p_ds4.x).abs() < 1e-3,
                    "DS4 x mismatch for {shape:?}: xbox={}, ds4={}",
                    p_xbox.x,
                    p_ds4.x
                );
                assert!(
                    (p_xbox.y - 78.0 - p_ds4.y).abs() < 1e-3,
                    "DS4 y mismatch for {shape:?}: xbox={}, ds4={}",
                    p_xbox.y,
                    p_ds4.y
                );
            }
        }
    }
}
