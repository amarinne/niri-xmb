//! Tiny-skia drawing primitives for niri-xmb.

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder, Pixmap,
    Point, RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

/// A colour parsed once, at config load.
///
/// Colours used to live as strings and be reparsed from hex on every
/// frame, with a validator and a parser that disagreed about what was
/// valid: one demanded a leading `#`, the other silently fell back to
/// black. This type can only be built by parsing, so neither is possible.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StyleColor(tiny_skia::Color);

impl StyleColor {
    pub fn get(self) -> tiny_skia::Color {
        self.0
    }

    pub fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self(tiny_skia::Color::from_rgba8(r, g, b, a))
    }

    pub fn to_rgba8(self) -> [u8; 4] {
        [
            (self.0.red() * 255.0).round() as u8,
            (self.0.green() * 255.0).round() as u8,
            (self.0.blue() * 255.0).round() as u8,
            (self.0.alpha() * 255.0).round() as u8,
        ]
    }

    /// Parse `#RRGGBB` or `#AARRGGBB`.
    pub fn parse(value: &str) -> Result<Self, String> {
        let digits = value
            .strip_prefix('#')
            .ok_or_else(|| format!("must use #RRGGBB or #AARRGGBB syntax; got {value:?}"))?;
        if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!(
                "must use #RRGGBB or #AARRGGBB syntax; got {value:?}"
            ));
        }
        let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).unwrap_or(0);
        let color = if digits.len() == 6 {
            tiny_skia::Color::from_rgba8(byte(0), byte(2), byte(4), 255)
        } else {
            tiny_skia::Color::from_rgba8(byte(2), byte(4), byte(6), byte(0))
        };
        Ok(Self(color))
    }
}

impl std::fmt::Display for StyleColor {
    /// Round-trips through `parse`, so a serialised config reloads identically.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [r, g, b, a] = self.to_rgba8();
        write!(formatter, "#{a:02X}{r:02X}{g:02X}{b:02X}")
    }
}

impl serde::Serialize for StyleColor {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for StyleColor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// Fill a solid rectangle.
pub fn fill_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Color, scale: f32) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let Some(rect) = Rect::from_xywh(x, y, w, h) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = false;
    pixmap.fill_rect(rect, &paint, Transform::from_scale(scale, scale), None);
}

#[derive(Debug, Clone, Copy)]
pub struct RoundedRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

impl RoundedRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32, r: f32) -> Self {
        Self { x, y, w, h, r }
    }
}

/// Clamp corner radius to half the shortest edge so rounded primitives never
/// drop rounding or emit self-intersecting segments.
fn clamp_corner_radius(w: f32, h: f32, r: f32) -> f32 {
    if !r.is_finite() {
        return 0.0;
    }
    r.max(0.0).min(w * 0.5).min(h * 0.5)
}

/// Fill a rounded rectangle.
pub fn fill_rounded_rect(pixmap: &mut Pixmap, rect: RoundedRect, color: Color, scale: f32) {
    let RoundedRect { x, y, w, h, r } = rect;
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return;
    }
    let r = clamp_corner_radius(w, h, r);
    if r <= 0.0 {
        fill_rect(pixmap, x, y, w, h, color, scale);
        return;
    }
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    if let Some(path) = rounded_rect_path(x, y, w, h, r) {
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::from_scale(scale, scale),
            None,
        );
    }
}

#[derive(Debug, Clone, Copy)]
pub enum RoundedFill {
    Flat(Color),
    /// CSS-angle linear fill: 180 degrees is top to bottom, 90 is left to right.
    Linear {
        start: Color,
        end: Color,
        angle: f32,
    },
    Radial {
        start: Color,
        end: Color,
    },
}

pub fn fill_rounded_fill(pixmap: &mut Pixmap, rect: RoundedRect, fill: RoundedFill, scale: f32) {
    let RoundedRect { x, y, w, h, r } = rect;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let (start, end, angle, radial) = match fill {
        RoundedFill::Flat(color) => {
            fill_rounded_rect(pixmap, rect, color, scale);
            return;
        }
        RoundedFill::Linear { start, end, angle } => (start, end, angle, false),
        RoundedFill::Radial { start, end } => (start, end, 0.0, true),
    };
    if start == end {
        fill_rounded_rect(pixmap, rect, start, scale);
        return;
    }
    let center = Point::from_xy(x + w * 0.5, y + h * 0.5);
    let shader = if radial {
        let radius = (w * w + h * h).sqrt() * 0.5;
        RadialGradient::new(
            center,
            center,
            radius,
            vec![GradientStop::new(0.0, start), GradientStop::new(1.0, end)],
            SpreadMode::Pad,
            Transform::identity(),
        )
    } else {
        let radians = angle.rem_euclid(360.0).to_radians();
        let direction = (radians.sin(), -radians.cos());
        let extent = direction.0.abs() * w * 0.5 + direction.1.abs() * h * 0.5;
        LinearGradient::new(
            Point::from_xy(
                center.x - direction.0 * extent,
                center.y - direction.1 * extent,
            ),
            Point::from_xy(
                center.x + direction.0 * extent,
                center.y + direction.1 * extent,
            ),
            vec![GradientStop::new(0.0, start), GradientStop::new(1.0, end)],
            SpreadMode::Pad,
            Transform::identity(),
        )
    };
    let Some(shader) = shader else {
        fill_rounded_rect(pixmap, rect, start, scale);
        return;
    };
    let Some(path) = rounded_rect_path(x, y, w, h, r.max(0.0).min(w * 0.5).min(h * 0.5)) else {
        return;
    };
    let paint = Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    };
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::from_scale(scale, scale),
        None,
    );
}

/// Stroke a rounded rectangle outline.
pub fn stroke_rounded_rect(
    pixmap: &mut Pixmap,
    rect: RoundedRect,
    color: Color,
    width: f32,
    scale: f32,
) {
    let RoundedRect { x, y, w, h, r } = rect;
    if !w.is_finite()
        || !h.is_finite()
        || !width.is_finite()
        || w <= 0.0
        || h <= 0.0
        || width <= 0.0
    {
        return;
    }
    let r = clamp_corner_radius(w, h, r);
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    if let Some(path) = rounded_rect_path(x, y, w, h, r) {
        pixmap.stroke_path(
            &path,
            &paint,
            &stroke,
            Transform::from_scale(scale, scale),
            None,
        );
    }
}

/// Draw a filled circle.
pub fn fill_circle(pixmap: &mut Pixmap, cx: f32, cy: f32, r: f32, color: Color, scale: f32) {
    if r <= 0.0 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.push_circle(cx, cy, r);
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::from_scale(scale, scale),
            None,
        );
    }
}

/// Draw a soft circular glow that fades to transparent at `radius`.
pub fn fill_radial_glow(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    color: Color,
    scale: f32,
) {
    if radius <= 0.0 || color.alpha() <= 0.0 {
        return;
    }
    let mut middle = color;
    middle.set_alpha(color.alpha() * 0.65);
    let mut edge = color;
    edge.set_alpha(0.0);
    let center = Point::from_xy(cx, cy);
    let Some(shader) = RadialGradient::new(
        center,
        center,
        radius,
        vec![
            GradientStop::new(0.0, color),
            GradientStop::new(0.55, middle),
            GradientStop::new(1.0, edge),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };
    let mut path = PathBuilder::new();
    path.push_circle(cx, cy, radius);
    let Some(path) = path.finish() else {
        return;
    };
    pixmap.fill_path(
        &path,
        &Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        },
        FillRule::Winding,
        Transform::from_scale(scale, scale),
        None,
    );
}

fn sample_bilinear_rgba(rgba: &[u8], src_w: u32, src_h: u32, x: f32, y: f32) -> [u8; 4] {
    let x = x.clamp(0.0, src_w.saturating_sub(1) as f32);
    let y = y.clamp(0.0, src_h.saturating_sub(1) as f32);
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(src_w - 1);
    let y1 = (y0 + 1).min(src_h - 1);
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;
    let samples = [
        (x0, y0, (1.0 - tx) * (1.0 - ty)),
        (x1, y0, tx * (1.0 - ty)),
        (x0, y1, (1.0 - tx) * ty),
        (x1, y1, tx * ty),
    ];

    let mut alpha = 0.0;
    let mut premultiplied = [0.0; 3];
    for (sx, sy, weight) in samples {
        let index = ((sy * src_w + sx) * 4) as usize;
        if index + 3 >= rgba.len() {
            continue;
        }
        let sample_alpha = rgba[index + 3] as f32 / 255.0;
        alpha += sample_alpha * weight;
        for channel in 0..3 {
            premultiplied[channel] += rgba[index + channel] as f32 / 255.0 * sample_alpha * weight;
        }
    }

    if alpha <= f32::EPSILON {
        return [0, 0, 0, 0];
    }
    [
        (premultiplied[0] / alpha * 255.0).round() as u8,
        (premultiplied[1] / alpha * 255.0).round() as u8,
        (premultiplied[2] / alpha * 255.0).round() as u8,
        (alpha * 255.0).round() as u8,
    ]
}

/// Unpremultiplied RGBA source bitmap for [`blit_icon_alpha`].
#[derive(Debug, Clone, Copy)]
pub struct IconBitmap<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
}

/// Blit an icon with its alpha scaled by `alpha` (0.0..=1.0).
///
/// Dimming unfocused icons is what lets the focused one read as the focal
/// point without drawing a container around it.
pub fn blit_icon_alpha(
    pixmap: &mut Pixmap,
    x: i32,
    y: i32,
    size: u32,
    bitmap: IconBitmap<'_>,
    alpha: f32,
) {
    let IconBitmap {
        rgba,
        width: src_w,
        height: src_h,
    } = bitmap;
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.0 || size == 0 || src_w == 0 || src_h == 0 {
        return;
    }
    let alpha_scale = (alpha * 255.0).round() as u16;
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let pixels = pixmap.pixels_mut();

    for dy in 0..size as i32 {
        for dx in 0..size as i32 {
            let px = x + dx;
            let py = y + dy;
            if px < 0 || py < 0 || px >= pw || py >= ph {
                continue;
            }

            let source_x = (dx as f32 + 0.5) * src_w as f32 / size as f32 - 0.5;
            let source_y = (dy as f32 + 0.5) * src_h as f32 / size as f32 - 0.5;
            let [sr, sg, sb, sa] = sample_bilinear_rgba(rgba, src_w, src_h, source_x, source_y);
            if sa == 0 {
                continue;
            }

            let idx = (py * pw + px) as usize;
            let dst = &mut pixels[idx];
            let src_a = sa as u16 * alpha_scale / 255;
            if src_a == 0 {
                continue;
            }
            let inv_a = 255u16 - src_a;
            let dr = ((sr as u16 * src_a + dst.red() as u16 * inv_a) / 255) as u8;
            let dg = ((sg as u16 * src_a + dst.green() as u16 * inv_a) / 255) as u8;
            let db = ((sb as u16 * src_a + dst.blue() as u16 * inv_a) / 255) as u8;
            let da = src_a.saturating_add(dst.alpha() as u16 * inv_a / 255) as u8;
            *dst = tiny_skia::PremultipliedColorU8::from_rgba(dr, dg, db, da).unwrap_or(*dst);
        }
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0
    {
        return None;
    }
    let r = clamp_corner_radius(w, h, r);
    let mut pb = PathBuilder::new();
    if r <= 0.0 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilinear_sampling_blends_high_resolution_pixels() {
        let rgba = [255, 0, 0, 255, 0, 0, 255, 255];

        let [red, green, blue, alpha] = sample_bilinear_rgba(&rgba, 2, 1, 0.5, 0.0);

        assert!((127..=128).contains(&red));
        assert_eq!(green, 0);
        assert!((127..=128).contains(&blue));
        assert_eq!(alpha, 255);
    }

    #[test]
    fn radial_glow_fades_toward_its_edge() {
        let mut pixmap = Pixmap::new(25, 25).unwrap();
        fill_radial_glow(
            &mut pixmap,
            12.0,
            12.0,
            10.0,
            Color::from_rgba8(255, 0, 0, 128),
            1.0,
        );

        let center = pixmap.pixel(12, 12).unwrap().alpha();
        let middle = pixmap.pixel(17, 12).unwrap().alpha();
        let edge = pixmap.pixel(21, 12).unwrap().alpha();
        assert!(center > middle);
        assert!(middle > edge);
    }

    /// #RRGGBB is opaque; #AARRGGBB puts alpha first. Display round-trips.
    #[test]
    fn style_colours_parse_and_round_trip() {
        let opaque = StyleColor::parse("#1E1E2E").unwrap();
        assert_eq!(opaque.get().alpha(), 1.0);
        assert_eq!((opaque.get().red() * 255.0).round() as u8, 0x1E);
        assert_eq!((opaque.get().blue() * 255.0).round() as u8, 0x2E);

        let with_alpha = StyleColor::parse("#801E1E2E").unwrap();
        assert_eq!((with_alpha.get().alpha() * 255.0).round() as u8, 0x80);
        assert_eq!((with_alpha.get().red() * 255.0).round() as u8, 0x1E);

        assert_eq!(StyleColor::parse(&opaque.to_string()).unwrap(), opaque);
        assert_eq!(
            StyleColor::parse(&with_alpha.to_string()).unwrap(),
            with_alpha
        );

        assert!(StyleColor::parse("1e1e2e").is_err());
        assert!(StyleColor::parse("#xyzxyz").is_err());
    }

    #[test]
    fn rounded_rect_primitives_clamp_excessive_radius_and_guard_stroke_width() {
        let color = Color::from_rgba8(240, 80, 90, 255);

        // Fill with radius exceeding min(w, h)/2 clamps to a pill/circle instead
        // of falling back to a sharp square.
        let mut clamped_fill = Pixmap::new(32, 32).unwrap();
        fill_rounded_rect(
            &mut clamped_fill,
            RoundedRect::new(2.0, 2.0, 28.0, 28.0, 50.0),
            color,
            1.0,
        );
        let mut exact_fill = Pixmap::new(32, 32).unwrap();
        fill_rounded_rect(
            &mut exact_fill,
            RoundedRect::new(2.0, 2.0, 28.0, 28.0, 14.0),
            color,
            1.0,
        );
        assert_eq!(clamped_fill.data(), exact_fill.data());
        assert_eq!(
            clamped_fill.pixel(2, 2).unwrap().alpha(),
            0,
            "excessive radius must stay rounded, not fall back to square corners"
        );

        // Stroke with radius > min(w, h)/2 (e.g. default urgent ring 30x30 with r=16)
        // clamps to half-dimension instead of constructing a self-intersecting bowtie.
        let mut clamped_stroke = Pixmap::new(40, 40).unwrap();
        stroke_rounded_rect(
            &mut clamped_stroke,
            RoundedRect::new(5.0, 5.0, 30.0, 30.0, 16.0),
            color,
            2.0,
            1.0,
        );
        let mut exact_stroke = Pixmap::new(40, 40).unwrap();
        stroke_rounded_rect(
            &mut exact_stroke,
            RoundedRect::new(5.0, 5.0, 30.0, 30.0, 15.0),
            color,
            2.0,
            1.0,
        );
        assert_eq!(clamped_stroke.data(), exact_stroke.data());
        assert_eq!(
            clamped_stroke.pixel(20, 20).unwrap().alpha(),
            0,
            "clamped stroke must keep its interior clear"
        );

        // Zero or negative stroke width paints nothing.
        let mut empty = Pixmap::new(20, 20).unwrap();
        stroke_rounded_rect(
            &mut empty,
            RoundedRect::new(2.0, 2.0, 16.0, 16.0, 4.0),
            color,
            0.0,
            1.0,
        );
        stroke_rounded_rect(
            &mut empty,
            RoundedRect::new(2.0, 2.0, 16.0, 16.0, 4.0),
            color,
            -3.0,
            1.0,
        );
        assert!(empty.data().iter().all(|&b| b == 0));
    }
}
