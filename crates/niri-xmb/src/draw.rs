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

/// Approximate perceptual luminance in `0.0..=1.0` for adapting subtle chrome
/// depth cues between dark and light themes.
pub fn perceived_luminance(color: Color) -> f32 {
    (0.2126 * color.red() + 0.7152 * color.green() + 0.0722 * color.blue()).clamp(0.0, 1.0)
}

/// Stroke a rounded rectangle outline with a vertical linear gradient from top
/// (`y`) to bottom (`y + h`).
pub fn stroke_rounded_rect_vertical_gradient(
    pixmap: &mut Pixmap,
    rect: RoundedRect,
    stops: &[(f32, Color)],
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
        || stops.is_empty()
    {
        return;
    }
    let r = clamp_corner_radius(w, h, r);
    let gradient_stops: Vec<GradientStop> = stops
        .iter()
        .map(|&(pos, color)| GradientStop::new(pos.clamp(0.0, 1.0), color))
        .collect();
    let Some(shader) = LinearGradient::new(
        Point::from_xy(x, y),
        Point::from_xy(x, y + h),
        gradient_stops,
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };
    let paint = Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    };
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

#[cfg(test)]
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

#[inline(always)]
fn div255(x: u32) -> u32 {
    // Exact floor(x / 255) for 0 <= x <= 65535.
    (x + 1 + (x >> 8)) >> 8
}

#[inline(always)]
fn blend_premult_over(
    dst: tiny_skia::PremultipliedColorU8,
    sr_pre: u32,
    sg_pre: u32,
    sb_pre: u32,
    src_a: u32,
) -> tiny_skia::PremultipliedColorU8 {
    let inv_a = 255 - src_a;
    let da = (src_a + div255(dst.alpha() as u32 * inv_a)).min(255);
    let dr = (sr_pre + div255(dst.red() as u32 * inv_a)).min(da);
    let dg = (sg_pre + div255(dst.green() as u32 * inv_a)).min(da);
    let db = (sb_pre + div255(dst.blue() as u32 * inv_a)).min(da);
    tiny_skia::PremultipliedColorU8::from_rgba(dr as u8, dg as u8, db as u8, da as u8)
        .unwrap_or(dst)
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
    let expected_len = (src_w as usize)
        .saturating_mul(src_h as usize)
        .saturating_mul(4);
    if rgba.len() < expected_len {
        return;
    }
    let alpha_scale = (alpha * 255.0).round() as u32;
    if alpha_scale == 0 {
        return;
    }
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let size_i = size as i32;

    let dx_start = (-x).max(0);
    let dy_start = (-y).max(0);
    let dx_end = (pw - x).min(size_i);
    let dy_end = (ph - y).min(size_i);
    if dx_start >= dx_end || dy_start >= dy_end {
        return;
    }

    let pixels = pixmap.pixels_mut();
    let pw_usize = pw as usize;
    let src_w_usize = src_w as usize;
    let src_stride = src_w_usize * 4;

    // 1:1 fast path: exact pixel center match, no bilinear resampling needed.
    if size == src_w && size == src_h {
        for dy in dy_start..dy_end {
            let src_row = &rgba[dy as usize * src_stride..];
            let dst_row = &mut pixels[(y + dy) as usize * pw_usize..];
            for dx in dx_start..dx_end {
                let s_off = dx as usize * 4;
                let sa = src_row[s_off + 3] as u32;
                if sa == 0 {
                    continue;
                }
                let src_a = div255(sa * alpha_scale);
                if src_a == 0 {
                    continue;
                }
                let sr_pre = div255(src_row[s_off] as u32 * src_a);
                let sg_pre = div255(src_row[s_off + 1] as u32 * src_a);
                let sb_pre = div255(src_row[s_off + 2] as u32 * src_a);
                let dst = &mut dst_row[(x + dx) as usize];
                *dst = blend_premult_over(*dst, sr_pre, sg_pre, sb_pre, src_a);
            }
        }
        return;
    }

    // Precompute horizontal sample indices and 8-bit fractional weights once.
    let inv_size = 1.0 / size as f32;
    let src_w_f = src_w as f32;
    let src_h_f = src_h as f32;
    let max_sx = (src_w - 1) as f32;
    let max_sy = (src_h - 1) as f32;
    let max_x_idx = src_w_usize - 1;
    let max_y_idx = src_h as usize - 1;

    let col_count = (dx_end - dx_start) as usize;
    let mut x_table = Vec::with_capacity(col_count);
    for dx in dx_start..dx_end {
        let sx = ((dx as f32 + 0.5) * src_w_f * inv_size - 0.5).clamp(0.0, max_sx);
        let x0 = sx as usize;
        let x1 = (x0 + 1).min(max_x_idx);
        let wx1 = ((sx - x0 as f32) * 256.0 + 0.5) as u32;
        let wx0 = 256 - wx1;
        x_table.push((x0 * 4, x1 * 4, wx0, wx1));
    }

    let dst_x_base = (x + dx_start) as usize;
    for dy in dy_start..dy_end {
        let sy = ((dy as f32 + 0.5) * src_h_f * inv_size - 0.5).clamp(0.0, max_sy);
        let y0 = sy as usize;
        let y1 = (y0 + 1).min(max_y_idx);
        let wy1 = ((sy - y0 as f32) * 256.0 + 0.5) as u32;
        let wy0 = 256 - wy1;

        let row0 = &rgba[y0 * src_stride..(y0 + 1) * src_stride];
        let row1 = &rgba[y1 * src_stride..(y1 + 1) * src_stride];
        let dst_row_start = (y + dy) as usize * pw_usize + dst_x_base;
        let dst_slice = &mut pixels[dst_row_start..dst_row_start + col_count];

        for (dst, &(x0_off, x1_off, wx0, wx1)) in dst_slice.iter_mut().zip(&x_table) {
            let a00 = row0[x0_off + 3] as u32;
            let a10 = row0[x1_off + 3] as u32;
            let a01 = row1[x0_off + 3] as u32;
            let a11 = row1[x1_off + 3] as u32;
            if (a00 | a10 | a01 | a11) == 0 {
                continue;
            }

            let wa00 = (wx0 * wy0) * a00;
            let wa10 = (wx1 * wy0) * a10;
            let wa01 = (wx0 * wy1) * a01;
            let wa11 = (wx1 * wy1) * a11;
            let wa_sum = wa00 + wa10 + wa01 + wa11;
            let sa = (wa_sum + 32768) >> 16;
            if sa == 0 {
                continue;
            }
            let src_a = div255(sa * alpha_scale);
            if src_a == 0 {
                continue;
            }

            // Premultiplied bilinear RGB: sum(w_ij * a_ij * c_ij) <= 65536 * 255 * 255 < u32::MAX.
            let pr = wa00 * row0[x0_off] as u32
                + wa10 * row0[x1_off] as u32
                + wa01 * row1[x0_off] as u32
                + wa11 * row1[x1_off] as u32;
            let pg = wa00 * row0[x0_off + 1] as u32
                + wa10 * row0[x1_off + 1] as u32
                + wa01 * row1[x0_off + 1] as u32
                + wa11 * row1[x1_off + 1] as u32;
            let pb = wa00 * row0[x0_off + 2] as u32
                + wa10 * row0[x1_off + 2] as u32
                + wa01 * row1[x0_off + 2] as u32
                + wa11 * row1[x1_off + 2] as u32;

            // Convert 16.8*8 premultiplied sum to 8-bit premultiplied channel scaled by alpha_scale.
            let sr_pre = div255(div255((pr + 32768) >> 16) * alpha_scale);
            let sg_pre = div255(div255((pg + 32768) >> 16) * alpha_scale);
            let sb_pre = div255(div255((pb + 32768) >> 16) * alpha_scale);

            *dst = blend_premult_over(*dst, sr_pre, sg_pre, sb_pre, src_a);
        }
    }
}

/// Composite a premultiplied `src` pixmap onto `dst` at `(dst_x, dst_y)`
/// using `SourceOver`, skipping fully transparent source pixels and directly
/// copying fully opaque pixels.
pub fn composite_pixmap_over(dst: &mut Pixmap, src: &Pixmap, dst_x: i32, dst_y: i32) {
    let dst_w = dst.width() as i32;
    let dst_h = dst.height() as i32;
    let src_w = src.width() as i32;
    let src_h = src.height() as i32;

    let x_start = dst_x.max(0);
    let y_start = dst_y.max(0);
    let x_end = (dst_x + src_w).min(dst_w);
    let y_end = (dst_y + src_h).min(dst_h);
    if x_start >= x_end || y_start >= y_end {
        return;
    }

    let cols = (x_end - x_start) as usize;
    let src_x_off = (x_start - dst_x) as usize;
    let dst_x_off = x_start as usize;
    let src_stride = src.width() as usize;
    let dst_stride = dst.width() as usize;
    let src_pixels = src.pixels();
    let dst_pixels = dst.pixels_mut();

    for y in y_start..y_end {
        let sy = (y - dst_y) as usize;
        let dy = y as usize;
        let src_row = &src_pixels[sy * src_stride + src_x_off..sy * src_stride + src_x_off + cols];
        let dst_row =
            &mut dst_pixels[dy * dst_stride + dst_x_off..dy * dst_stride + dst_x_off + cols];
        for (d, &s) in dst_row.iter_mut().zip(src_row) {
            let sa = s.alpha();
            if sa == 0 {
                continue;
            }
            if sa == 255 {
                *d = s;
                continue;
            }
            *d = blend_premult_over(
                *d,
                s.red() as u32,
                s.green() as u32,
                s.blue() as u32,
                sa as u32,
            );
        }
    }
}

/// Parameters for [`blit_scaled_premult_to_clear`].
#[derive(Debug, Clone, Copy)]
pub struct ScaleBlit {
    pub src_origin_x: f32,
    pub src_origin_y: f32,
    pub pivot_x: f32,
    pub pivot_y: f32,
    pub scale: f32,
    pub opacity: f32,
}

/// Bilinear-scale a premultiplied `src` pixmap onto a cleared (all-zero) `dst`
/// pixmap around the configured device-pixel pivot.
pub fn blit_scaled_premult_to_clear(dst: &mut Pixmap, src: &Pixmap, params: ScaleBlit) {
    let ScaleBlit {
        src_origin_x,
        src_origin_y,
        pivot_x,
        pivot_y,
        scale,
        opacity,
    } = params;
    let opacity_scale = (opacity.clamp(0.0, 1.0) * 256.0).round() as u32;
    if opacity_scale == 0 || !scale.is_finite() || scale <= 1e-4 {
        return;
    }
    let src_w = src.width() as usize;
    let src_h = src.height() as usize;
    if src_w == 0 || src_h == 0 {
        return;
    }
    let dst_w = dst.width() as i32;
    let dst_h = dst.height() as i32;

    // Forward mapping: dst = pivot + (src_origin + s - pivot) * scale.
    let min_dx = pivot_x + (src_origin_x - pivot_x) * scale;
    let max_dx = pivot_x + (src_origin_x + src_w as f32 - pivot_x) * scale;
    let min_dy = pivot_y + (src_origin_y - pivot_y) * scale;
    let max_dy = pivot_y + (src_origin_y + src_h as f32 - pivot_y) * scale;

    let x_start = min_dx.floor().clamp(0.0, dst_w as f32) as i32;
    let x_end = max_dx.ceil().clamp(0.0, dst_w as f32) as i32;
    let y_start = min_dy.floor().clamp(0.0, dst_h as f32) as i32;
    let y_end = max_dy.ceil().clamp(0.0, dst_h as f32) as i32;
    if x_start >= x_end || y_start >= y_end {
        return;
    }

    let inv_scale = 1.0 / scale;
    let max_sx = (src_w - 1) as f32;
    let max_sy = (src_h - 1) as f32;
    let max_x_idx = src_w - 1;
    let max_y_idx = src_h - 1;

    // Separable 8-bit horizontal + vertical weights (0..=256) pack all 4
    // channels into 16-bit lanes of a single u64: 256 * 255 + 128 = 65408 <= 0xFFFF.
    let cols = (x_end - x_start) as usize;
    let mut x_table = Vec::with_capacity(cols);
    for px in x_start..x_end {
        let sx = ((px as f32 + 0.5 - pivot_x) * inv_scale + pivot_x - src_origin_x - 0.5)
            .clamp(0.0, max_sx);
        let x0 = sx as usize;
        let x1 = (x0 + 1).min(max_x_idx);
        let wx1 = ((sx - x0 as f32) * 256.0 + 0.5) as u64;
        let wx0 = 256 - wx1;
        x_table.push((x0 * 4, x1 * 4, wx0, wx1));
    }

    let dst_stride = dst.width() as usize * 4;
    let src_stride = src_w * 4;
    let src_data = src.data();
    let dst_data = dst.data_mut();
    let dst_x_off = x_start as usize * 4;
    let row_bytes = cols * 4;
    let opacity_scale = opacity_scale as u64;

    const MASK_8: u64 = 0x00FF_00FF_00FF_00FF;
    const ROUND_8: u64 = 0x0080_0080_0080_0080;

    #[inline(always)]
    fn unpack64(row: &[u8], off: usize) -> u64 {
        (row[off] as u64)
            | ((row[off + 1] as u64) << 16)
            | ((row[off + 2] as u64) << 32)
            | ((row[off + 3] as u64) << 48)
    }

    for py in y_start..y_end {
        let sy = ((py as f32 + 0.5 - pivot_y) * inv_scale + pivot_y - src_origin_y - 0.5)
            .clamp(0.0, max_sy);
        let y0 = sy as usize;
        let y1 = (y0 + 1).min(max_y_idx);
        let wy1 = ((sy - y0 as f32) * 256.0 + 0.5) as u64;
        let wy0 = 256 - wy1;

        let row0 = &src_data[y0 * src_stride..(y0 + 1) * src_stride];
        let row1 = &src_data[y1 * src_stride..(y1 + 1) * src_stride];
        let dst_row_start = py as usize * dst_stride + dst_x_off;
        let (dst_chunks, _) =
            dst_data[dst_row_start..dst_row_start + row_bytes].as_chunks_mut::<4>();

        for (d, &(x0, x1, wx0, wx1)) in dst_chunks.iter_mut().zip(&x_table) {
            let p00 = unpack64(row0, x0);
            let p10 = unpack64(row0, x1);
            let p01 = unpack64(row1, x0);
            let p11 = unpack64(row1, x1);
            if (p00 | p10 | p01 | p11) == 0 {
                continue;
            }

            let top = ((p00 * wx0 + p10 * wx1 + ROUND_8) >> 8) & MASK_8;
            let bot = ((p01 * wx0 + p11 * wx1 + ROUND_8) >> 8) & MASK_8;
            let mid = ((top * wy0 + bot * wy1 + ROUND_8) >> 8) & MASK_8;
            let out = ((mid * opacity_scale + ROUND_8) >> 8) & MASK_8;
            *d = [
                out as u8,
                (out >> 16) as u8,
                (out >> 32) as u8,
                (out >> 48) as u8,
            ];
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
    fn fast_compositors_match_tiny_skia_draw_pixmap() {
        let mut src = Pixmap::new(48, 36).unwrap();
        fill_rounded_rect(
            &mut src,
            RoundedRect::new(4.0, 4.0, 40.0, 28.0, 8.0),
            Color::from_rgba8(60, 140, 220, 210),
            1.0,
        );
        fill_circle(
            &mut src,
            24.0,
            18.0,
            8.0,
            Color::from_rgba8(240, 200, 50, 255),
            1.0,
        );

        // 1. composite_pixmap_over vs tiny_skia draw_pixmap(SourceOver)
        let mut dst_fast = Pixmap::new(80, 64).unwrap();
        fill_rect(
            &mut dst_fast,
            0.0,
            0.0,
            80.0,
            64.0,
            Color::from_rgba8(18, 22, 30, 240),
            1.0,
        );
        let mut dst_ref = dst_fast.clone();
        composite_pixmap_over(&mut dst_fast, &src, 12, 10);
        dst_ref.draw_pixmap(
            12,
            10,
            src.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        for (idx, (&a, &e)) in dst_fast.data().iter().zip(dst_ref.data()).enumerate() {
            assert!(
                a.abs_diff(e) <= 1,
                "composite_pixmap_over byte {idx}: fast={a} ref={e}"
            );
        }

        // 2. blit_scaled_premult_to_clear vs tiny_skia draw_pixmap(Bilinear, scale, opacity)
        for (scale, opacity) in [(0.75f32, 0.55f32), (1.15, 0.85)] {
            let mut scaled_fast = Pixmap::new(120, 100).unwrap();
            let mut scaled_ref = Pixmap::new(120, 100).unwrap();
            let origin_x = 30.0;
            let origin_y = 24.0;
            let pivot_x = 54.0;
            let pivot_y = 42.0;
            blit_scaled_premult_to_clear(
                &mut scaled_fast,
                &src,
                ScaleBlit {
                    src_origin_x: origin_x,
                    src_origin_y: origin_y,
                    pivot_x,
                    pivot_y,
                    scale,
                    opacity,
                },
            );
            let transform = Transform::from_translate(pivot_x, pivot_y)
                .pre_scale(scale, scale)
                .pre_translate(-pivot_x, -pivot_y);
            let paint = tiny_skia::PixmapPaint {
                opacity,
                quality: tiny_skia::FilterQuality::Bilinear,
                ..tiny_skia::PixmapPaint::default()
            };
            scaled_ref.draw_pixmap(
                origin_x as i32,
                origin_y as i32,
                src.as_ref(),
                &paint,
                transform,
                None,
            );
            for (idx, (&a, &e)) in scaled_fast.data().iter().zip(scaled_ref.data()).enumerate() {
                assert!(
                    a.abs_diff(e) <= 2,
                    "blit_scaled byte {idx} (scale={scale}, opacity={opacity}): fast={a} ref={e}"
                );
            }
        }
    }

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
    fn fast_blit_icon_alpha_matches_reference_bilinear_within_one_lsb() {
        let src_w = 32u32;
        let src_h = 32u32;
        let mut rgba = vec![0u8; (src_w * src_h * 4) as usize];
        for y in 0..src_h {
            for x in 0..src_w {
                let idx = ((y * src_w + x) * 4) as usize;
                let inside = x >= 2 && y >= 2 && x < src_w - 2 && y < src_h - 2;
                rgba[idx] = (x * 8).min(255) as u8;
                rgba[idx + 1] = (y * 8).min(255) as u8;
                rgba[idx + 2] = ((x + y) * 4).min(255) as u8;
                rgba[idx + 3] = if !inside {
                    0
                } else if x < 6 {
                    128
                } else {
                    255
                };
            }
        }
        let bitmap = IconBitmap {
            rgba: &rgba,
            width: src_w,
            height: src_h,
        };
        for (dst_size, x, y, alpha) in [(20, 4, 4, 0.65), (32, -4, 6, 1.0), (48, 8, -3, 0.4)] {
            let mut actual = Pixmap::new(64, 64).unwrap();
            fill_rect(
                &mut actual,
                0.0,
                0.0,
                64.0,
                64.0,
                Color::from_rgba8(20, 30, 40, 220),
                1.0,
            );
            let mut expected = actual.clone();

            blit_icon_alpha(&mut actual, x, y, dst_size, bitmap, alpha);

            let alpha_scale = (alpha * 255.0).round() as u16;
            let pw = expected.width() as i32;
            let ph = expected.height() as i32;
            let pixels = expected.pixels_mut();
            for dy in 0..dst_size as i32 {
                for dx in 0..dst_size as i32 {
                    let px = x + dx;
                    let py = y + dy;
                    if px < 0 || py < 0 || px >= pw || py >= ph {
                        continue;
                    }
                    let sx = (dx as f32 + 0.5) * src_w as f32 / dst_size as f32 - 0.5;
                    let sy = (dy as f32 + 0.5) * src_h as f32 / dst_size as f32 - 0.5;
                    let [sr, sg, sb, sa] = sample_bilinear_rgba(&rgba, src_w, src_h, sx, sy);
                    if sa == 0 {
                        continue;
                    }
                    let src_a = sa as u16 * alpha_scale / 255;
                    if src_a == 0 {
                        continue;
                    }
                    let inv_a = 255 - src_a;
                    let dst = &mut pixels[(py * pw + px) as usize];
                    let dr = ((sr as u16 * src_a + dst.red() as u16 * inv_a) / 255) as u8;
                    let dg = ((sg as u16 * src_a + dst.green() as u16 * inv_a) / 255) as u8;
                    let db = ((sb as u16 * src_a + dst.blue() as u16 * inv_a) / 255) as u8;
                    let da = src_a.saturating_add(dst.alpha() as u16 * inv_a / 255) as u8;
                    *dst =
                        tiny_skia::PremultipliedColorU8::from_rgba(dr, dg, db, da).unwrap_or(*dst);
                }
            }

            for (idx, (&a, &e)) in actual.data().iter().zip(expected.data()).enumerate() {
                assert!(
                    a.abs_diff(e) <= 2,
                    "byte {idx} differed for size={dst_size} alpha={alpha}: actual={a} expected={e}"
                );
            }
        }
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
