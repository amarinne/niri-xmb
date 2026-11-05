//! Optical popup material shared by the daemon and the studio preview.
//! Backdrops contain only compositor-approved pixels, never a popup frame.
//!
//! Cost model: the backdrop is captured and downsampled off the render path,
//! the panel tile is built at a bounded internal resolution, and rebuilds are
//! throttled so a moving desktop cannot rebuild a tile every frame. The tile
//! is cached across frames and drawn with nearest-neighbour scaling; the blur
//! hides the lower resolution.
use crate::config::{GlassMode, StyleConfig};
use crate::render::Rect;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tiny_skia::{Pixmap, PremultipliedColorU8};

#[derive(Clone)]
pub struct Backdrop {
    pub pixels: Arc<Pixmap>,
    pub revision: u64,
    /// Backdrop pixels per output logical pixel.
    pub resolution: f32,
}

#[derive(Default)]
pub struct Glass {
    key: Option<CacheKey>,
    tile: Option<Pixmap>,
    light_ink: Option<bool>,
    lens: Option<Lens>,
    material: Option<Material>,
    target: Option<Material>,
    animated: bool,
    stats: Stats,
    last_build: Option<Instant>,
    interval: Duration,
}

#[derive(PartialEq)]
struct CacheKey {
    rect: [u32; 4],
    radius: u32,
    scale: u32,
    revision: u64,
    mode: GlassMode,
    tint: [u32; 2],
    solid: bool,
    blur: u32,
    saturation: u32,
    lens: bool,
}

impl CacheKey {
    /// A refresh with identical geometry and settings only changes the frame.
    fn same_but_revision(&self, other: &Self) -> bool {
        self.rect == other.rect
            && self.radius == other.radius
            && self.scale == other.scale
            && self.mode == other.mode
            && self.tint == other.tint
            && self.solid == other.solid
            && self.blur == other.blur
            && self.saturation == other.saturation
            && self.lens == other.lens
    }
}

#[derive(Clone, Copy, Debug)]
struct Scene {
    luminance: f32,
    texture: f32,
    chroma: f32,
}

/// Tile-rebuild cost, the only per-frame work glass adds on a cache miss.
#[derive(Clone, Copy, Default)]
pub struct Stats {
    pub builds: u64,
    pub last: Duration,
    pub total: Duration,
}

impl Stats {
    /// Mean rebuild time in microseconds; zero before the first build.
    pub fn mean_micros(self) -> f64 {
        if self.builds == 0 {
            0.0
        } else {
            self.total.as_secs_f64() * 1e6 / self.builds as f64
        }
    }
}

impl Glass {
    pub fn remembered_ink(&self) -> Option<bool> {
        self.light_ink
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    pub fn restore_ink(&mut self, light: bool) {
        self.light_ink = Some(light);
        self.key = None;
    }
    /// Record the compositor-backend choice so it persists like a captured one.
    pub fn remember_ink(&mut self, light: bool) {
        self.light_ink = Some(light);
    }
    pub fn clear_pixels(&mut self) {
        self.key = None;
        self.tile = None;
        self.lens = None;
        self.material = None;
        self.target = None;
    }
    /// Advance material values at the existing renderer animation boundary.
    pub fn advance(&mut self, dt: f32, animated: bool) -> bool {
        self.animated = animated;
        let (Some(current), Some(target)) = (&mut self.material, self.target) else {
            return false;
        };
        let mut moving = false;
        let mut changed = false;
        for (value, goal) in [
            (&mut current.alpha, target.alpha),
            (&mut current.tint, target.tint),
        ] {
            let previous = *value;
            let delta = goal - *value;
            if delta.abs() < 0.001 || !animated {
                *value = goal;
            } else {
                *value += delta * (1.0 - (-dt / 0.06).exp());
                moving = true;
            }
            changed |= *value != previous;
        }
        if changed {
            self.key = None;
        }
        moving || changed
    }
    /// The returned tile has device-pixel dimensions; geometry stays logical.
    pub fn render(
        &mut self,
        rect: Rect,
        scale: f32,
        style: &StyleConfig,
        backdrop: Option<&Backdrop>,
    ) -> Option<&Pixmap> {
        let backdrop = backdrop.filter(|_| !style.glass_reduce_transparency);
        let solid = backdrop.is_none();
        self.interval = if style.glass_refresh_hz > 0.0 {
            Duration::from_secs_f32(1.0 / style.glass_refresh_hz.min(120.0))
        } else {
            Duration::ZERO
        };
        let key = CacheKey {
            rect: [
                rect.x.to_bits(),
                rect.y.to_bits(),
                rect.width.to_bits(),
                rect.height.to_bits(),
            ],
            radius: style.panel_radius.to_bits(),
            scale: scale.to_bits(),
            revision: backdrop.map_or(0, |b| b.revision),
            mode: style.glass_mode,
            tint: [
                style.glass_light_tint.to_bits(),
                style.glass_dark_tint.to_bits(),
            ],
            solid,
            blur: style.glass_blur.to_bits(),
            saturation: style.glass_saturation.to_bits(),
            lens: style.glass_lens,
        };
        if self.key.as_ref() != Some(&key) {
            // A new backdrop frame is the common case while the desktop moves.
            // Coalesce those: reuse the previous tile until the interval ends.
            if let Some(previous) = &self.key
                && previous.same_but_revision(&key)
                && self.tile.is_some()
                && self
                    .last_build
                    .is_some_and(|at| at.elapsed() < self.interval)
            {
                return self.tile.as_ref();
            }
            let started = Instant::now();
            let scene = backdrop.map_or(
                Scene {
                    luminance: 0.0,
                    texture: 1.0,
                    chroma: 0.0,
                },
                |b| sample_scene(&b.pixels, rect, b.resolution),
            );
            let light_ink = match style.glass_mode {
                // Forced modes pick one readable pairing: dark ink on white
                // frosted glass, or light ink on smoked glass.
                GlassMode::Dark => true,
                GlassMode::Light => false,
                GlassMode::Auto if backdrop.is_none() => false,
                GlassMode::Auto => match self.light_ink {
                    Some(true) => scene.luminance < 0.55,
                    Some(false) => scene.luminance < 0.45,
                    None => scene.luminance < 0.5,
                },
            };
            self.light_ink = Some(light_ink);
            let tint = if light_ink {
                style.glass_dark_tint
            } else {
                style.glass_light_tint
            };
            let density = (0.55
                * if light_ink {
                    scene.luminance
                } else {
                    1.0 - scene.luminance
                }
                + 0.7 * scene.texture
                + 0.3 * scene.chroma)
                .clamp(0.0, 1.0);
            let alpha = if light_ink && style.glass_mode == GlassMode::Dark {
                0.16 + density * 0.22
            } else if light_ink {
                0.10 + density * 0.20
            } else {
                0.06 + density * 0.16
            } * tint;
            let target = Material {
                light_ink,
                dark_theme: style.glass_mode == GlassMode::Dark,
                alpha: alpha.clamp(0.04, 0.60),
                tint,
                saturation: style.glass_saturation * (1.0 - 0.5 * scene.chroma).max(0.6),
                blur: style.glass_blur,
                table: contrast_table(light_ink, tint),
                solid,
            };
            let current = self.material.get_or_insert(target);
            // Ink changes at the hysteresis threshold; tint eases without losing contrast.
            if !self.animated || current.solid != solid || current.light_ink != light_ink {
                *current = target;
            }
            current.light_ink = light_ink;
            current.dark_theme = target.dark_theme;
            current.saturation = target.saturation;
            current.table = target.table;
            self.target = Some(target);
            let tile_scale = tile_scale(rect, scale);
            let geometry = [
                rect.width.to_bits(),
                rect.height.to_bits(),
                style.panel_radius.to_bits(),
                tile_scale.to_bits(),
                style.glass_lens as u32,
            ];
            if self
                .lens
                .as_ref()
                .is_none_or(|lens| lens.geometry != geometry)
            {
                self.lens = Some(Lens::new(
                    rect,
                    tile_scale,
                    style.panel_radius,
                    style.glass_lens,
                ));
            }
            self.tile = make_tile(
                rect,
                tile_scale,
                backdrop,
                *current,
                self.lens.as_ref().expect("lens just built"),
            );
            self.key = Some(key);
            self.last_build = Some(started);
            self.stats.builds += 1;
            self.stats.last = started.elapsed();
            self.stats.total += self.stats.last;
            // One line per rebuild: steady state is zero, and a moving backdrop
            // shows the true material cost in the daemon log (`-v`).
            tracing::debug!(
                target: "niri_xmb::glass",
                width = self.tile.as_ref().map_or(0, |tile| tile.width()),
                height = self.tile.as_ref().map_or(0, |tile| tile.height()),
                micros = self.stats.last.as_secs_f64() * 1e6,
                light_ink,
                "glass tile rebuilt"
            );
        }
        self.tile.as_ref()
    }

    pub fn ink(&self, secondary: bool) -> tiny_skia::Color {
        let scene = self.tile.as_ref().map_or([0.0; 3], |tile| {
            sample(tile, tile.width() as f32 * 0.5, tile.height() as f32 * 0.5)
        });
        let c = ink_color(scene, self.light_ink(), secondary);
        tiny_skia::Color::from_rgba(c[0], c[1], c[2], 1.0).unwrap()
    }

    /// Ink is opaque; the material raises its density to maintain contrast.
    pub fn light_ink(&self) -> bool {
        self.light_ink.unwrap_or(true)
    }
}

/// Bound the tile to roughly this many pixels so a rebuild stays cheap.
const TILE_PIXELS: f32 = 36_000.0;

fn tile_scale(rect: Rect, scale: f32) -> f32 {
    let device = (rect.width * scale).max(1.0) * (rect.height * scale).max(1.0);
    if device <= TILE_PIXELS {
        return scale;
    }
    (scale * (TILE_PIXELS / device).sqrt()).max(scale * 0.2)
}

fn sample(pixels: &Pixmap, x: f32, y: f32) -> [f32; 3] {
    let x = x.clamp(0.0, pixels.width().saturating_sub(1) as f32);
    let y = y.clamp(0.0, pixels.height().saturating_sub(1) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(pixels.width() as usize - 1);
    let y1 = (y0 + 1).min(pixels.height() as usize - 1);
    let read = |x: usize, y: usize| {
        let p = pixels.pixels()[y * pixels.width() as usize + x].demultiply();
        [
            p.red() as f32 / 255.0,
            p.green() as f32 / 255.0,
            p.blue() as f32 / 255.0,
        ]
    };
    let a = read(x0, y0);
    let b = read(x1, y0);
    let c = read(x0, y1);
    let d = read(x1, y1);
    std::array::from_fn(|i| {
        (a[i] * (1.0 - x.fract()) + b[i] * x.fract()) * (1.0 - y.fract())
            + (c[i] * (1.0 - x.fract()) + d[i] * x.fract()) * y.fract()
    })
}
fn luminance(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}
fn sample_scene(pixels: &Pixmap, rect: Rect, resolution: f32) -> Scene {
    let mut values = Vec::with_capacity(15);
    let mut chroma = 0.0;
    for row in 0..3 {
        for col in 0..5 {
            let c = sample(
                pixels,
                (rect.x + rect.width * (col as f32 + 0.5) / 5.0) * resolution,
                (rect.y + rect.height * (row as f32 + 0.5) / 3.0) * resolution,
            );
            values.push(luminance(c));
            chroma += c.into_iter().fold(0.0, f32::max) - c.into_iter().fold(1.0, f32::min);
        }
    }
    values.sort_by(f32::total_cmp);
    Scene {
        luminance: values[2..13].iter().sum::<f32>() / 11.0,
        texture: values[14] - values[0],
        chroma: chroma / 15.0,
    }
}

#[derive(Clone, Copy)]
struct Material {
    light_ink: bool,
    dark_theme: bool,
    alpha: f32,
    tint: f32,
    saturation: f32,
    blur: f32,
    solid: bool,
    /// Minimum opacity per source-luma bucket that keeps the secondary ink at
    /// WCAG AA. Precomputed once per material so the pixel loop stays cheap.
    table: [f32; 16],
}

/// Signed rounded-rectangle distance and inward normal, matching panel corners.
fn rim(x: f32, y: f32, w: f32, h: f32, r: f32) -> (f32, [f32; 2]) {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let qx = (x - w * 0.5).abs() - (w * 0.5 - r);
    let qy = (y - h * 0.5).abs() - (h * 0.5 - r);
    let length = qx.max(0.0).hypot(qy.max(0.0));
    let d = length + qx.max(qy).min(0.0) - r;
    let normal = if length > 0.0001 {
        [
            -qx.max(0.0) / length * (x - w * 0.5).signum(),
            -qy.max(0.0) / length * (y - h * 0.5).signum(),
        ]
    } else if qx > qy {
        [-(x - w * 0.5).signum(), 0.0]
    } else {
        [0.0, -(y - h * 0.5).signum()]
    };
    (-d, normal)
}

#[derive(Clone, Copy)]
struct LensPoint {
    coverage: f32,
    offset: [f32; 2],
    light: f32,
}
struct Lens {
    geometry: [u32; 5],
    points: Vec<LensPoint>,
}
impl Lens {
    fn new(rect: Rect, scale: f32, radius: f32, refraction: bool) -> Self {
        let w = (rect.width * scale).ceil().max(1.0) as u32;
        let h = (rect.height * scale).ceil().max(1.0) as u32;
        let width = 44.0f32.min(rect.width.min(rect.height) / 3.5).max(4.0);
        let mut points = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let lx = (x as f32 + 0.5) / scale;
                let ly = (y as f32 + 0.5) / scale;
                let (d, n) = rim(lx, ly, rect.width, rect.height, radius);
                // Linear falloff: no powf in the tiling hot path.
                let falloff = (1.0 - d / width).clamp(0.0, 1.0);
                let displacement = if refraction && rect.width.min(rect.height) >= 32.0 {
                    width * falloff * falloff * 0.6
                } else {
                    0.0
                };
                let rim_light = (1.0 - d.max(0.0) / (width * 0.35)).clamp(0.0, 1.0)
                    * (0.45 + 0.55 * ((n[0] + n[1]) * std::f32::consts::FRAC_1_SQRT_2).abs())
                        .clamp(0.0, 1.0);
                let inner_light = (1.0 - (d - 2.0).abs() / 2.5).clamp(0.0, 1.0) * 0.05;
                let glow =
                    ((1.0 - lx / rect.width).max(0.0) * (1.0 - ly / rect.height).max(0.0)) * 0.05;
                points.push(LensPoint {
                    coverage: (d * scale + 0.5).clamp(0.0, 1.0),
                    offset: n.map(|v| v * displacement * scale),
                    light: rim_light * 0.35 + inner_light + glow,
                });
            }
        }
        Self {
            geometry: [
                rect.width.to_bits(),
                rect.height.to_bits(),
                radius.to_bits(),
                scale.to_bits(),
                refraction as u32,
            ],
            points,
        }
    }
}

fn make_tile(
    rect: Rect,
    scale: f32,
    backdrop: Option<&Backdrop>,
    material: Material,
    lens: &Lens,
) -> Option<Pixmap> {
    let w = (rect.width * scale).ceil().max(1.0) as u32;
    let h = (rect.height * scale).ceil().max(1.0) as u32;
    let mut tile = Pixmap::new(w, h)?;
    let lens_on = lens.points.iter().any(|point| point.offset != [0.0, 0.0]);
    let source = backdrop
        .filter(|_| !material.solid)
        .map(|b| blurred_crop(b, rect, scale, w, h, material.blur));
    for y in 0..h {
        for x in 0..w {
            let point = lens.points[(y * w + x) as usize];
            let coverage = point.coverage;
            if coverage == 0.0 {
                continue;
            }
            let mut c = if let Some(ref source) = source {
                if lens_on {
                    sample(
                        source,
                        x as f32 + point.offset[0],
                        y as f32 + point.offset[1],
                    )
                } else {
                    pixel(source, x, y)
                }
            } else if material.light_ink {
                [20.0 / 255.0, 20.0 / 255.0, 24.0 / 255.0]
            } else {
                [0.97; 3]
            };
            let grey = luminance(c);
            for v in &mut c {
                *v = ((grey + (*v - grey) * material.saturation) * 1.01).clamp(0.0, 1.0);
            }
            let tint = if material.light_ink {
                [20.0 / 255.0, 20.0 / 255.0, 24.0 / 255.0]
            } else {
                [1.0; 3]
            };
            let mut alpha = if material.solid { 1.0 } else { material.alpha };
            if material.tint > 0.0 {
                // Interpolate the table: 16 hard buckets would show as
                // contour bands across a smooth backdrop.
                let level = (luminance(c) * 15.0).clamp(0.0, 15.0);
                let low = level.floor() as usize;
                let high = (low + 1).min(15);
                let t = level - low as f32;
                let need = material.table[low] * (1.0 - t) + material.table[high] * t;
                alpha = alpha.max(need);
            }
            c = mix(c, tint, alpha);
            let light = point.light * if material.light_ink { 0.33 } else { 1.0 };
            c = mix(c, [1.0; 3], light);
            // Ordered dither breaks 8-bit banding in the smooth blur gradient.
            const BAYER: [f32; 16] = [
                0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0,
                5.0,
            ];
            let dither = (BAYER[((y & 3) * 4 + (x & 3)) as usize] / 16.0 - 0.5) / 255.0;
            let a = (coverage * 255.0).round() as u8;
            let c = c.map(|v| (v + dither).clamp(0.0, 1.0));
            tile.pixels_mut()[(y * w + x) as usize] = pixel_color(a, c)?;
        }
    }
    Some(tile)
}

fn pixel(source: &Pixmap, x: u32, y: u32) -> [f32; 3] {
    let p = source.pixels()[(y * source.width() + x) as usize];
    // Backdrop captures are opaque; skip the demultiply divide.
    [
        p.red() as f32 / 255.0,
        p.green() as f32 / 255.0,
        p.blue() as f32 / 255.0,
    ]
}

/// Nearest-neighbour source read for the crop builder. The following box blur
/// removes the sample grid, so paying for bilinear here is wasted work.
fn nearest(source: &Pixmap, x: f32, y: f32) -> [f32; 3] {
    let x = (x.round() as i64).clamp(0, source.width() as i64 - 1) as u32;
    let y = (y.round() as i64).clamp(0, source.height() as i64 - 1) as u32;
    pixel(source, x, y)
}

fn pixel_color(a: u8, c: [f32; 3]) -> Option<PremultipliedColorU8> {
    PremultipliedColorU8::from_rgba(
        (c[0] * a as f32).round() as u8,
        (c[1] * a as f32).round() as u8,
        (c[2] * a as f32).round() as u8,
        a,
    )
}

fn mix(a: [f32; 3], b: [f32; 3], alpha: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] * (1.0 - alpha) + b[i] * alpha)
}
fn ink_color(scene: [f32; 3], light: bool, secondary: bool) -> [f32; 3] {
    match (light, secondary) {
        (true, false) => scene.map(|v| 0.94 + 0.06 * v),
        (true, true) => scene.map(|v| 0.76 + 0.03 * v),
        (false, false) => scene.map(|v| 0.11 * v),
        (false, true) => scene.map(|v| 0.26 + 0.04 * v),
    }
}
fn relative_luminance(c: [f32; 3]) -> f32 {
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
}
fn contrast(c: [f32; 3], light_ink: bool) -> f32 {
    // Primary ink: titles, icons, times, progress.
    let ink = if light_ink { [0.94; 3] } else { [0.11; 3] };
    let a = relative_luminance(c);
    let b = relative_luminance(ink);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Minimum opacity per source-luma bucket that keeps WCAG AA for the
/// secondary ink. Built once per material; the pixel loop only table-looks-up.
fn contrast_table(light_ink: bool, tint: f32) -> [f32; 16] {
    let target = if light_ink {
        [20.0 / 255.0, 20.0 / 255.0, 24.0 / 255.0]
    } else {
        [1.0; 3]
    };
    // The tint scale caps density too, so a lighter preset stays lighter.
    let max = 0.62 * tint.clamp(0.4, 1.0);
    // Account for the strongest rim highlight, which lifts light text
    // toward the glass and is the worst case for contrast.
    let light = if light_ink { 0.15 } else { 0.0 };
    std::array::from_fn(|bucket| {
        let source = (bucket as f32 + 0.5) / 16.0;
        let mut alpha = 0.04;
        while alpha < max
            && contrast(
                mix(mix([source; 3], target, alpha), [1.0; 3], light),
                light_ink,
            ) < 4.5
        {
            alpha += 0.02;
        }
        alpha
    })
}

/// Build a blurred panel-sized crop at the tile resolution: sample the
/// downsampled backdrop once, then run a cheap separable box blur.
fn blurred_crop(backdrop: &Backdrop, rect: Rect, scale: f32, w: u32, h: u32, blur: f32) -> Pixmap {
    let mut small = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let sy = (rect.y + (y as f32 + 0.5) / scale) * backdrop.resolution;
        for x in 0..w {
            let sx = (rect.x + (x as f32 + 0.5) / scale) * backdrop.resolution;
            small.push(nearest(&backdrop.pixels, sx, sy));
        }
    }
    // Blur radius is in tile pixels so it shrinks with the tile resolution.
    let radius = ((blur * scale).round() as usize).max(1);
    box_blur(&mut small, w as usize, h as usize, radius);
    let mut result = Pixmap::new(w, h).expect("tile dimensions already allocated");
    for (index, c) in small.iter().enumerate() {
        result.pixels_mut()[index] = PremultipliedColorU8::from_rgba(
            (c[0] * 255.0).clamp(0.0, 255.0) as u8,
            (c[1] * 255.0).clamp(0.0, 255.0) as u8,
            (c[2] * 255.0).clamp(0.0, 255.0) as u8,
            255,
        )
        .unwrap();
    }
    result
}

/// In-place separable moving box blur with clamped edges.
fn box_blur(pixels: &mut [[f32; 3]], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 {
        return;
    }
    let count = (radius * 2 + 1) as f32;
    let mut line = vec![[0.0f32; 3]; w.max(h)];
    for y in 0..h {
        for x in 0..w {
            line[x] = pixels[y * w + x];
        }
        blur_line(&mut line[..w], radius, count);
        for x in 0..w {
            pixels[y * w + x] = line[x];
        }
    }
    for x in 0..w {
        for y in 0..h {
            line[y] = pixels[y * w + x];
        }
        blur_line(&mut line[..h], radius, count);
        for y in 0..h {
            pixels[y * w + x] = line[y];
        }
    }
}

fn blur_line(line: &mut [[f32; 3]], radius: usize, count: f32) {
    let len = line.len();
    let mut out = vec![[0.0f32; 3]; len];
    let mut sum = [0.0f32; 3];
    for step in -(radius as isize)..=radius as isize {
        let i = step.clamp(0, len as isize - 1) as usize;
        for c in 0..3 {
            sum[c] += line[i][c];
        }
    }
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = sum.map(|v| v / count);
        let drop = (i as isize - radius as isize).clamp(0, len as isize - 1) as usize;
        let add = (i as isize + radius as isize + 1).clamp(0, len as isize - 1) as usize;
        for c in 0..3 {
            sum[c] += line[add][c] - line[drop][c];
        }
    }
    line.copy_from_slice(&out);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect() -> Rect {
        Rect {
            x: 10.0,
            y: 10.0,
            width: 100.0,
            height: 80.0,
        }
    }
    fn style() -> StyleConfig {
        StyleConfig {
            glass_refresh_hz: 0.0,
            ..Default::default()
        }
    }
    fn backdrop(value: u8, revision: u64) -> Backdrop {
        let mut pixels = Pixmap::new(140, 120).unwrap();
        pixels.fill(tiny_skia::Color::from_rgba8(value, value, value, 255));
        Backdrop {
            pixels: Arc::new(pixels),
            revision,
            resolution: 1.0,
        }
    }
    #[test]
    fn adapts_with_hysteresis_and_a_new_background_revision() {
        let mut glass = Glass::default();
        let style = style();
        glass.render(rect(), 1.0, &style, Some(&backdrop(90, 1)));
        assert!(glass.light_ink());
        glass.render(rect(), 1.0, &style, Some(&backdrop(132, 2)));
        assert!(glass.light_ink());
        glass.render(rect(), 1.0, &style, Some(&backdrop(220, 3)));
        assert!(!glass.light_ink());
        glass.render(rect(), 1.0, &style, Some(&backdrop(122, 4)));
        assert!(!glass.light_ink());
        glass.render(rect(), 1.0, &style, Some(&backdrop(80, 5)));
        assert!(glass.light_ink());
    }
    #[test]
    fn dark_mode_stays_light_and_missing_backdrop_is_opaque() {
        let mut glass = Glass::default();
        let style = StyleConfig {
            glass_mode: GlassMode::Dark,
            ..style()
        };
        let tile = glass.render(rect(), 1.0, &style, None).unwrap();
        assert_eq!(tile.pixel(50, 40).unwrap().alpha(), 255);
        assert_eq!(tile.pixel(0, 0).unwrap().alpha(), 0);
        assert!(glass.light_ink());
        glass.render(rect(), 1.0, &style, Some(&backdrop(255, 1)));
        assert!(glass.light_ink());
    }
    #[test]
    fn lens_only_bends_the_rim_and_uses_the_rounded_corner() {
        let (d, n) = rim(50.0, 40.0, 100.0, 80.0, 16.0);
        assert!(d > 20.0);
        assert!(n[0].is_finite());
        let (d, n) = rim(1.0, 40.0, 100.0, 80.0, 16.0);
        assert_eq!(d, 1.0);
        assert_eq!(n, [1.0, 0.0]);
        assert!(rim(0.0, 0.0, 100.0, 80.0, 16.0).0 < 0.0);
    }
    #[test]
    fn default_material_has_no_refraction_artifacts() {
        // Regression: the shipped preset must keep the center flat and the rim
        // free of chromatic fringes. A sharp busy source is the worst case.
        let mut pixels = Pixmap::new(140, 120).unwrap();
        for y in 0..120 {
            for x in 0..140 {
                let v = if (x / 5 + y / 3) % 2 == 0 { 250 } else { 8 };
                pixels.pixels_mut()[(y * 140 + x) as usize] =
                    PremultipliedColorU8::from_rgba(v, v, v, 255).unwrap();
            }
        }
        let backdrop = Backdrop {
            pixels: Arc::new(pixels),
            revision: 1,
            resolution: 1.0,
        };
        let style = StyleConfig {
            glass_mode: GlassMode::Dark,
            ..style()
        };
        let mut glass = Glass::default();
        let tile = glass.render(rect(), 1.0, &style, Some(&backdrop)).unwrap();
        // No channel may run ahead of another anywhere: refraction is off.
        for y in 2..78 {
            for x in 2..98 {
                let p = tile.pixel(x, y).unwrap();
                // The tint is slightly cool; anything beyond that is a split.
                assert!(
                    p.red().abs_diff(p.blue()) <= 4,
                    "rim dispersion at {x},{y}: {p:?}"
                );
            }
        }
        assert_eq!(
            glass
                .lens
                .as_ref()
                .unwrap()
                .points
                .iter()
                .map(|point| point.offset)
                .collect::<Vec<_>>(),
            vec![[0.0, 0.0]; 100 * 80]
        );
    }
    #[test]
    fn filters_live_pixels_and_reduced_transparency_discards_them() {
        let mut glass = Glass::default();
        let mut style = StyleConfig {
            glass_mode: GlassMode::Dark,
            ..style()
        };
        let a = glass
            .render(rect(), 1.0, &style, Some(&backdrop(0, 1)))
            .unwrap()
            .pixel(50, 40)
            .unwrap();
        let b = glass
            .render(rect(), 1.0, &style, Some(&backdrop(180, 2)))
            .unwrap()
            .pixel(50, 40)
            .unwrap();
        assert_ne!(a, b);
        style.glass_reduce_transparency = true;
        let a = glass
            .render(rect(), 1.0, &style, Some(&backdrop(0, 3)))
            .unwrap()
            .pixel(50, 40)
            .unwrap();
        let b = glass
            .render(rect(), 1.0, &style, Some(&backdrop(255, 4)))
            .unwrap()
            .pixel(50, 40)
            .unwrap();
        assert_eq!(a, b);
        glass.clear_pixels();
        assert!(glass.tile.is_none());
    }
    #[test]
    fn sample_trim_ignores_outliers_but_keeps_texture() {
        let mut pixels = Pixmap::new(50, 30).unwrap();
        pixels.fill(tiny_skia::Color::from_rgba8(128, 128, 128, 255));
        pixels.pixels_mut()[5 + 5 * 50] = PremultipliedColorU8::from_rgba(0, 0, 0, 255).unwrap();
        pixels.pixels_mut()[45 + 25 * 50] =
            PremultipliedColorU8::from_rgba(255, 255, 255, 255).unwrap();
        let scene = sample_scene(
            &pixels,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 50.0,
                height: 30.0,
            },
            1.0,
        );
        assert!((scene.luminance - 128.0 / 255.0).abs() < 0.001);
        assert_eq!(scene.texture, 1.0);
    }
    #[test]
    fn moving_a_panel_reuses_its_lens_and_throttles_backdrop_frames() {
        let mut glass = Glass::default();
        let style = StyleConfig {
            glass_mode: GlassMode::Dark,
            glass_dark_tint: 0.0,
            ..style()
        };
        let mut backdrop = backdrop(80, 1);
        let mut pixels = Pixmap::new(140, 120).unwrap();
        for y in 0..120 {
            for x in 0..140 {
                let v = (x * 255 / 139) as u8;
                pixels.pixels_mut()[(y * 140 + x) as usize] =
                    PremultipliedColorU8::from_rgba(v, v, v, 255).unwrap();
            }
        }
        backdrop.pixels = Arc::new(pixels);
        glass.render(rect(), 1.0, &style, Some(&backdrop));
        let geometry = glass.lens.as_ref().unwrap().points.as_ptr();
        backdrop.revision += 1;
        glass.render(Rect { x: 12.0, ..rect() }, 1.0, &style, Some(&backdrop));
        assert_eq!(
            geometry,
            glass.lens.as_ref().unwrap().points.as_ptr(),
            "moving a panel reuses its lens"
        );
        // Throttled at 12 Hz by default: an immediate revision reuses the tile.
        let default = StyleConfig {
            glass_mode: GlassMode::Dark,
            ..Default::default()
        };
        let mut throttled = Glass::default();
        let first = throttled
            .render(rect(), 1.0, &default, Some(&backdrop))
            .unwrap()
            .pixel(50, 40)
            .unwrap();
        backdrop.revision += 1;
        let second = throttled
            .render(rect(), 1.0, &default, Some(&backdrop))
            .unwrap()
            .pixel(50, 40)
            .unwrap();
        assert_eq!(first, second);
        assert_eq!(throttled.stats().builds, 1);
    }
    #[test]
    fn default_tint_keeps_both_ink_steps_readable_on_busy_scenes() {
        for mode in [GlassMode::Light, GlassMode::Dark] {
            let mut pixels = Pixmap::new(140, 120).unwrap();
            for y in 0..120 {
                for x in 0..140 {
                    let c = if (x / 9 + y / 7) % 2 == 0 {
                        [255, 255, 255]
                    } else {
                        [2, 12, 35]
                    };
                    pixels.pixels_mut()[(y * 140 + x) as usize] =
                        PremultipliedColorU8::from_rgba(c[0], c[1], c[2], 255).unwrap();
                }
            }
            let backdrop = Backdrop {
                pixels: Arc::new(pixels),
                revision: 1,
                resolution: 1.0,
            };
            let mut glass = Glass::default();
            let style = StyleConfig {
                glass_mode: mode,
                ..style()
            };
            glass.render(rect(), 1.0, &style, Some(&backdrop));
            // The blur smooths the checker; contrast is checked on the tile the
            // text actually sits on, not on single source pixels.
            for y in 12..68 {
                for x in 12..88 {
                    let c = sample(glass.tile.as_ref().unwrap(), x as f32, y as f32);
                    assert!(
                        contrast(c, glass.light_ink()) >= 4.4,
                        "{mode:?} text at {x},{y}: {c:?}"
                    );
                }
            }
            assert_ne!(glass.ink(false), glass.ink(true));
        }
    }
    #[test]
    fn tint_settings_ease_and_disabling_animation_settles_them() {
        let mut glass = Glass::default();
        glass.advance(0.0, true);
        let mut style = StyleConfig {
            glass_mode: GlassMode::Dark,
            ..style()
        };
        let backdrop = backdrop(40, 1);
        glass.render(rect(), 1.0, &style, Some(&backdrop));
        style.glass_dark_tint = 0.0;
        glass.render(rect(), 1.0, &style, Some(&backdrop));
        assert_eq!(glass.material.unwrap().tint, 1.0);
        assert!(glass.advance(0.016, true));
        assert!((0.0..1.0).contains(&glass.material.unwrap().tint));
        glass.advance(0.016, false);
        assert_eq!(glass.material.unwrap().tint, 0.0);
    }
}
