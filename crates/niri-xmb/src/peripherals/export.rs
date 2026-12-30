//! Annotated 620x710 Tartarus Pro PNG exporter.
//!
//! Uses a local reference photo (`pad.png`) when present on the host, and
//! renders a crisp original geometric keypad layout fallback when absent so
//! third-party Razer imagery is never bundled into the public repository.

use super::model::{
    CANVAS_HEIGHT, CANVAS_WIDTH, ControlGroup, ControlSpec, TARTARUS_CONTROLS, control_by_name,
    format_badge,
};
use anyhow::{Context, Result};
use fontdue::{Font, FontSettings};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::OnceLock;
use tiny_skia::{Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};

const FONT_BYTES: &[u8] = include_bytes!("../../fonts/NotoSans-Regular.ttf");

fn export_font() -> &'static Font {
    static FONT: OnceLock<Font> = OnceLock::new();
    FONT.get_or_init(|| {
        Font::from_bytes(FONT_BYTES, FontSettings::default()).expect("bundled NotoSans font parses")
    })
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::from_rgba8(r, g, b, a)
}

fn load_photo_pixmap(photo_path: &Path) -> Option<Pixmap> {
    let file = File::open(photo_path).ok()?;
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];

    let mut rgba_pixels = vec![0u8; (info.width * info.height * 4) as usize];
    match info.color_type {
        png::ColorType::Rgb => {
            for (src, dst) in bytes
                .as_chunks::<3>()
                .0
                .iter()
                .zip(rgba_pixels.as_chunks_mut::<4>().0.iter_mut())
            {
                dst[0] = src[0];
                dst[1] = src[1];
                dst[2] = src[2];
                dst[3] = 255;
            }
        }
        png::ColorType::Rgba => {
            rgba_pixels.copy_from_slice(bytes);
        }
        png::ColorType::Grayscale => {
            for (&g, dst) in bytes
                .iter()
                .zip(rgba_pixels.as_chunks_mut::<4>().0.iter_mut())
            {
                dst[0] = g;
                dst[1] = g;
                dst[2] = g;
                dst[3] = 255;
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for (src, dst) in bytes
                .as_chunks::<2>()
                .0
                .iter()
                .zip(rgba_pixels.as_chunks_mut::<4>().0.iter_mut())
            {
                dst[0] = src[0];
                dst[1] = src[0];
                dst[2] = src[0];
                dst[3] = src[1];
            }
        }
        _ => return None,
    }

    let mut pix = Pixmap::new(CANVAS_WIDTH, CANVAS_HEIGHT)?;
    if info.width == CANVAS_WIDTH && info.height == CANVAS_HEIGHT {
        pix.data_mut().copy_from_slice(&rgba_pixels);
    } else {
        // Nearest-bilinear fit to 620x710 if a user supplies a differently sized local photo.
        let src_w = info.width as usize;
        let src_h = info.height as usize;
        let dst = pix.data_mut();
        for y in 0..CANVAS_HEIGHT as usize {
            let sy = (y * src_h / CANVAS_HEIGHT as usize).min(src_h.saturating_sub(1));
            for x in 0..CANVAS_WIDTH as usize {
                let sx = (x * src_w / CANVAS_WIDTH as usize).min(src_w.saturating_sub(1));
                let si = (sy * src_w + sx) * 4;
                let di = (y * CANVAS_WIDTH as usize + x) * 4;
                dst[di..di + 4].copy_from_slice(&rgba_pixels[si..si + 4]);
            }
        }
    }
    Some(pix)
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let mut pb = PathBuilder::new();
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

#[derive(Clone, Copy)]
struct RectBox {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
}

fn fill_rounded_rect(pix: &mut Pixmap, rect: RectBox, color: Color) {
    if let Some(path) = rounded_rect_path(rect.x, rect.y, rect.w, rect.h, rect.r) {
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        pix.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn stroke_rounded_rect(pix: &mut Pixmap, rect: RectBox, width: f32, color: Color) {
    if let Some(path) = rounded_rect_path(rect.x, rect.y, rect.w, rect.h, rect.r) {
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_line(pix: &mut Pixmap, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y1);
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_circle(
    pix: &mut Pixmap,
    cx: f32,
    cy: f32,
    r: f32,
    fill: Option<Color>,
    stroke_c: Option<(f32, Color)>,
) {
    if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
        if let Some(c) = fill {
            let mut paint = Paint::default();
            paint.set_color(c);
            paint.anti_alias = true;
            pix.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        if let Some((w, c)) = stroke_c {
            let mut paint = Paint::default();
            paint.set_color(c);
            paint.anti_alias = true;
            let stroke = Stroke {
                width: w,
                ..Stroke::default()
            };
            pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
}

fn measure_text(font: &Font, text: &str, px: f32) -> (f32, f32) {
    let mut w = 0.0f32;
    let mut h = 0.0f32;
    for ch in text.chars() {
        let m = font.metrics(ch, px);
        w += m.advance_width;
        h = h.max(m.height as f32);
    }
    (w, h.max(px * 0.72))
}

fn draw_centered_text(
    pix: &mut Pixmap,
    cx: f32,
    cy: f32,
    text: &str,
    px: f32,
    color: (u8, u8, u8),
) {
    let font = export_font();
    let (tw, _th) = measure_text(font, text, px);
    let mut pen_x = cx - tw * 0.5;
    let baseline_y = cy + px * 0.34;
    let pw = pix.width() as i32;
    let ph = pix.height() as i32;
    let data = pix.data_mut();

    for ch in text.chars() {
        let (metrics, bitmap) = font.rasterize(ch, px);
        let gx = pen_x.round() as i32 + metrics.xmin;
        let gy = baseline_y.round() as i32 - metrics.ymin - metrics.height as i32;
        for row in 0..metrics.height {
            let py = gy + row as i32;
            if py < 0 || py >= ph {
                continue;
            }
            for col in 0..metrics.width {
                let px_i = gx + col as i32;
                if px_i < 0 || px_i >= pw {
                    continue;
                }
                let alpha = bitmap[row * metrics.width + col] as u32;
                if alpha == 0 {
                    continue;
                }
                let idx = ((py * pw + px_i) * 4) as usize;
                let inv = 255 - alpha;
                data[idx] = ((color.0 as u32 * alpha + data[idx] as u32 * inv) / 255) as u8;
                data[idx + 1] = ((color.1 as u32 * alpha + data[idx + 1] as u32 * inv) / 255) as u8;
                data[idx + 2] = ((color.2 as u32 * alpha + data[idx + 2] as u32 * inv) / 255) as u8;
                data[idx + 3] = 255;
            }
        }
        pen_x += metrics.advance_width;
    }
}

/// Render an original vector Tartarus Pro layout fallback (620x710) with zero
/// third-party Razer imagery.
pub fn render_original_fallback_base() -> Pixmap {
    let mut pix = Pixmap::new(CANVAS_WIDTH, CANVAS_HEIGHT).expect("allocate 620x710 pixmap");
    pix.fill(rgba(17, 22, 28, 255));

    // Main keypad deck silhouette
    let deck = RectBox {
        x: 38.0,
        y: 48.0,
        w: 412.0,
        h: 366.0,
        r: 22.0,
    };
    fill_rounded_rect(&mut pix, deck, rgba(25, 31, 40, 255));
    stroke_rounded_rect(&mut pix, deck, 2.0, rgba(50, 62, 78, 255));

    // Thumb wing silhouette (generous margin around D-pad and key 20)
    let wing = RectBox {
        x: 454.0,
        y: 238.0,
        w: 164.0,
        h: 388.0,
        r: 24.0,
    };
    fill_rounded_rect(&mut pix, wing, rgba(24, 30, 38, 255));
    stroke_rounded_rect(&mut pix, wing, 2.0, rgba(50, 62, 78, 255));

    // Palm rest silhouette
    let palm = RectBox {
        x: 66.0,
        y: 418.0,
        w: 362.0,
        h: 270.0,
        r: 88.0,
    };
    fill_rounded_rect(&mut pix, palm, rgba(22, 27, 34, 255));
    stroke_rounded_rect(&mut pix, palm, 2.0, rgba(44, 54, 68, 255));

    // Scroll wheel housing (contains all 3 wheel pills cleanly)
    let wheel = RectBox {
        x: 366.0,
        y: 294.0,
        w: 70.0,
        h: 108.0,
        r: 14.0,
    };
    fill_rounded_rect(&mut pix, wheel, rgba(16, 20, 26, 255));
    stroke_rounded_rect(&mut pix, wheel, 1.5, rgba(64, 78, 96, 255));

    // Keycap wells (01..20) sized to contain pills cleanly without adjacent-column overlap
    for c in &TARTARUS_CONTROLS {
        if c.group != ControlGroup::Key {
            continue;
        }
        let kw = if c.name == "20" { 88.0 } else { 65.0 };
        let kh = if c.name == "20" { 78.0 } else { 60.0 };
        let cap = RectBox {
            x: c.x - kw * 0.5,
            y: c.y - kh * 0.43,
            w: kw,
            h: kh,
            r: 10.0,
        };
        fill_rounded_rect(&mut pix, cap, rgba(34, 42, 54, 255));
        stroke_rounded_rect(&mut pix, cap, 1.5, rgba(68, 82, 102, 255));
        draw_centered_text(&mut pix, c.x, c.y - 11.0, c.name, 12.0, (142, 158, 178));
    }

    // D-pad housing recess (disjoint below Thumb well and containing all 4 directional pills)
    if let (Some(up), Some(left)) = (
        control_by_name("Pad \u{2191}"),
        control_by_name("Pad \u{2190}"),
    ) {
        let dpad = RectBox {
            x: up.x - 67.0,
            y: left.y - 47.5,
            w: 134.0,
            h: 98.0,
            r: 24.0,
        };
        fill_rounded_rect(&mut pix, dpad, rgba(20, 26, 34, 255));
        stroke_rounded_rect(&mut pix, dpad, 1.5, rgba(58, 72, 90, 255));
    }

    // Thumb oval button base (strictly disjoint above D-pad recess)
    if let Some(thumb) = control_by_name("Thumb") {
        let thumb_well = RectBox {
            x: thumb.x - 35.0,
            y: thumb.y - 15.5,
            w: 70.0,
            h: 31.0,
            r: 10.0,
        };
        fill_rounded_rect(&mut pix, thumb_well, rgba(34, 42, 54, 255));
        stroke_rounded_rect(&mut pix, thumb_well, 1.5, rgba(68, 82, 102, 255));
    }

    pix
}

fn draw_control_badge(
    pix: &mut Pixmap,
    c: &ControlSpec,
    scan: &BTreeMap<String, String>,
    overrides: &BTreeMap<String, String>,
) {
    let hw_val = scan
        .get(c.name)
        .map(String::as_str)
        .unwrap_or(c.factory_default);
    let override_val = overrides.get(c.name).map(String::as_str);
    let is_remapped = override_val.is_some_and(|v| v != hw_val);
    let eff_val = override_val.unwrap_or(hw_val);
    let is_disabled = eff_val == "NONE";

    let compact = matches!(c.group, ControlGroup::Wheel | ControlGroup::Pad);
    let mut badge = format_badge(eff_val, compact);
    if !c.prefix.is_empty() && is_remapped && !badge.starts_with(c.prefix) {
        badge = format!("{}{badge}", c.prefix);
    }

    let (fg, bg, border) = if is_disabled {
        (
            (123, 136, 150),
            rgba(25, 30, 36, 255),
            rgba(61, 72, 84, 255),
        )
    } else if is_remapped {
        (
            (255, 184, 77),
            rgba(43, 32, 14, 255),
            rgba(212, 136, 30, 255),
        )
    } else {
        ((98, 244, 209), rgba(16, 22, 29, 255), rgba(36, 59, 59, 255))
    };

    let font = export_font();
    let mut sz = match c.group {
        ControlGroup::Key => 17.0f32,
        ControlGroup::Thumb => 14.0f32,
        ControlGroup::Wheel | ControlGroup::Pad => 13.0f32,
    };
    while sz > 10.0 {
        let (tw, _) = measure_text(font, &badge, sz);
        if tw <= c.badge_w - 8.0 {
            break;
        }
        sz -= 1.0;
    }
    let (tw, _) = measure_text(font, &badge, sz);
    let max_w = if c.group == ControlGroup::Key {
        72.0
    } else {
        64.0
    };
    let pw = c.badge_w.max((tw + 12.0).min(max_w));
    let ph = c.badge_h;
    let cx = c.x;
    let cy = c.y + c.badge_dy;
    let x0 = (cx - pw * 0.5).clamp(2.0, CANVAS_WIDTH as f32 - pw - 2.0);
    let y0 = (cy - ph * 0.5).clamp(2.0, CANVAS_HEIGHT as f32 - ph - 2.0);

    let pill = RectBox {
        x: x0,
        y: y0,
        w: pw,
        h: ph,
        r: 6.0,
    };
    fill_rounded_rect(pix, pill, bg);
    stroke_rounded_rect(pix, pill, if is_remapped { 2.0 } else { 1.0 }, border);
    draw_centered_text(pix, x0 + pw * 0.5, y0 + ph * 0.5, &badge, sz, fg);
}

/// Render an annotated 620x710 Tartarus Pro image (using local `photo_path` if
/// present, otherwise the original vector fallback) and save it atomically as PNG.
pub fn export_annotated_png(
    photo_path: Option<&Path>,
    scan: &BTreeMap<String, String>,
    overrides: &BTreeMap<String, String>,
    out_path: &Path,
) -> Result<()> {
    let mut pix = photo_path
        .and_then(load_photo_pixmap)
        .unwrap_or_else(render_original_fallback_base);

    // Subtle D-pad connector cross matching tartarus-map export
    if let (Some(up), Some(down), Some(left), Some(right)) = (
        control_by_name("Pad \u{2191}"),
        control_by_name("Pad \u{2193}"),
        control_by_name("Pad \u{2190}"),
        control_by_name("Pad \u{2192}"),
    ) {
        let cross_c = rgba(36, 51, 64, 255);
        draw_line(&mut pix, up.x, up.y, down.x, down.y, 3.0, cross_c);
        draw_line(&mut pix, left.x, left.y, right.x, right.y, 3.0, cross_c);
        draw_circle(
            &mut pix,
            up.x,
            left.y,
            5.0,
            Some(rgba(26, 38, 48, 255)),
            Some((1.0, rgba(68, 96, 114, 255))),
        );
    }

    for c in &TARTARUS_CONTROLS {
        draw_control_badge(&mut pix, c, scan, overrides);
    }

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create directory {}", parent.display()))?;
    }
    let fname = out_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Tartarus-keys.png");
    let tmp = out_path.with_file_name(format!(".{fname}.{}.tmp", std::process::id()));
    {
        let file = File::create(&tmp).with_context(|| format!("create {}", tmp.display()))?;
        let writer = BufWriter::new(file);
        let mut encoder = png::Encoder::new(writer, CANVAS_WIDTH, CANVAS_HEIGHT);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut png_writer = encoder.write_header().context("write PNG header")?;
        png_writer
            .write_image_data(pix.data())
            .context("write PNG pixels")?;
    }
    std::fs::rename(&tmp, out_path).with_context(|| format!("replace {}", out_path.display()))?;
    Ok(())
}
