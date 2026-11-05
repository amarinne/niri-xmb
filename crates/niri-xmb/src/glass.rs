//! Optical popup material shared by the daemon and the studio preview.
//! Backdrops contain only compositor-approved pixels, never a popup frame.
use crate::config::{GlassMode, StyleConfig};
use crate::render::Rect;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tiny_skia::{Pixmap, PremultipliedColorU8};

#[derive(Clone)]
pub struct Backdrop {
    pub pixels: Arc<Pixmap>,
    pub revision: u64,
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

#[derive(PartialEq)]
struct CacheKey {
    rect: [u32; 4],
    radius: u32,
    scale: u32,
    revision: u64,
    mode: GlassMode,
    tint: [u32; 2],
    solid: bool,
}

#[derive(Clone, Copy, Debug)]
struct Scene {
    luminance: f32,
    texture: f32,
    chroma: f32,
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
        };
        if self.key.as_ref() != Some(&key) {
            let started = Instant::now();
            let scene = backdrop.map_or(
                Scene {
                    luminance: 0.0,
                    texture: 1.0,
                    chroma: 0.0,
                },
                |b| sample_scene(&b.pixels, rect, scale),
            );
            let light_ink = match style.glass_mode {
                GlassMode::Dark => true,
                GlassMode::Light | GlassMode::Auto if backdrop.is_none() => {
                    style.glass_mode != GlassMode::Light
                }
                GlassMode::Light | GlassMode::Auto => match self.light_ink {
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
                alpha,
                tint,
                chroma: scene.chroma,
                solid,
            };
            let current = self.material.get_or_insert(target);
            // Ink changes at the hysteresis threshold; tint eases without losing contrast.
            if !self.animated || current.solid != solid || current.light_ink != light_ink {
                *current = target;
            }
            current.light_ink = light_ink;
            current.dark_theme = target.dark_theme;
            current.chroma = scene.chroma;
            self.target = Some(target);
            let geometry = [
                rect.width.to_bits(),
                rect.height.to_bits(),
                style.panel_radius.to_bits(),
                scale.to_bits(),
            ];
            if self
                .lens
                .as_ref()
                .is_none_or(|lens| lens.geometry != geometry)
            {
                self.lens = Some(Lens::new(rect, scale, style.panel_radius));
            }
            self.tile = make_tile(rect, scale, backdrop, *current, self.lens.as_ref().unwrap());
            self.key = Some(key);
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
fn sample_scene(pixels: &Pixmap, rect: Rect, scale: f32) -> Scene {
    let mut values = Vec::with_capacity(15);
    let mut chroma = 0.0;
    for row in 0..3 {
        for col in 0..5 {
            let c = sample(
                pixels,
                (rect.x + rect.width * (col as f32 + 0.5) / 5.0) * scale,
                (rect.y + rect.height * (row as f32 + 0.5) / 3.0) * scale,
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
    chroma: f32,
    solid: bool,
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
    split: f32,
    light: f32,
}
struct Lens {
    geometry: [u32; 4],
    points: Vec<LensPoint>,
}
impl Lens {
    fn new(rect: Rect, scale: f32, radius: f32) -> Self {
        let w = (rect.width * scale).ceil().max(1.0) as u32;
        let h = (rect.height * scale).ceil().max(1.0) as u32;
        let width = 44.0f32.min(rect.width.min(rect.height) / 3.5).max(4.0);
        let mut points = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let lx = (x as f32 + 0.5) / scale;
                let ly = (y as f32 + 0.5) / scale;
                let (d, n) = rim(lx, ly, rect.width, rect.height, radius);
                let displacement = if rect.width.min(rect.height) < 32.0 {
                    0.0
                } else {
                    1.1 * width * (1.0 - d / width).clamp(0.0, 1.0).powf(2.6)
                };
                let rim_light = (-d.max(0.0) / 1.1).exp()
                    * (0.45 + 0.55 * ((n[0] + n[1]) * std::f32::consts::FRAC_1_SQRT_2).abs())
                        .clamp(0.0, 1.0);
                let inner_light = (-((d - 3.0) / 2.0).powi(2)).exp() * 0.1;
                let glow = ((1.0 - lx / rect.width).max(0.0) * (1.0 - ly / rect.height).max(0.0))
                    .powi(3)
                    * 0.12;
                points.push(LensPoint {
                    coverage: (d * scale + 0.5).clamp(0.0, 1.0),
                    offset: n.map(|v| v * displacement * scale),
                    split: if n[0].abs() > 0.05 && n[1].abs() > 0.05 {
                        0.06
                    } else {
                        0.15
                    },
                    light: rim_light * 0.8 + inner_light + glow,
                });
            }
        }
        Self {
            geometry: [
                rect.width.to_bits(),
                rect.height.to_bits(),
                radius.to_bits(),
                scale.to_bits(),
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
    // Blur the source before the lens, so refraction stays crisp at the rim.
    let blurred = backdrop
        .filter(|_| !material.solid)
        .map(|b| blur_crop(&b.pixels, rect, scale));
    for y in 0..h {
        for x in 0..w {
            let point = lens.points[(y * w + x) as usize];
            let coverage = point.coverage;
            if coverage == 0.0 {
                continue;
            }
            let mut c = if let Some(ref source) = blurred {
                std::array::from_fn(|channel| {
                    let multiplier = 1.0 + (1.0 - channel as f32) * point.split;
                    sample(
                        source,
                        x as f32 + point.offset[0] * multiplier,
                        y as f32 + point.offset[1] * multiplier,
                    )[channel]
                })
            } else if material.light_ink {
                [20.0 / 255.0, 20.0 / 255.0, 24.0 / 255.0]
            } else {
                [0.97; 3]
            };
            let saturation = if material.dark_theme {
                1.6
            } else if material.light_ink {
                1.7
            } else {
                1.8
            } * (1.0 - 0.75 * material.chroma).max(0.45);
            let brightness = if material.light_ink {
                1.0 - (if material.dark_theme { 0.2 } else { 0.15 }) * material.tint.min(1.0)
            } else {
                1.0 + 0.06 * material.tint.min(1.0)
            };
            let grey = luminance(c);
            for v in &mut c {
                *v = ((grey + (*v - grey) * saturation) * brightness).clamp(0.0, 1.0);
            }
            let tint = if material.light_ink {
                [20.0 / 255.0, 20.0 / 255.0, 24.0 / 255.0]
            } else {
                [1.0; 3]
            };
            let mut alpha = if material.solid { 1.0 } else { material.alpha };
            // Meet WCAG AA against every pixel, including busy imagery between samples.
            while material.tint > 0.0
                && contrast(
                    mix(
                        mix(c, tint, alpha),
                        [1.0; 3],
                        point.light * if material.light_ink { 0.33 } else { 1.0 },
                    ),
                    material.light_ink,
                ) < 4.6
                && alpha < 1.0
            {
                alpha = (alpha + 0.025).min(1.0);
            }
            c = mix(c, tint, alpha);
            let light = point.light * if material.light_ink { 0.33 } else { 1.0 };
            c = mix(c, [1.0; 3], light);
            let a = (coverage * 255.0).round() as u8;
            tile.pixels_mut()[(y * w + x) as usize] = PremultipliedColorU8::from_rgba(
                (c[0] * a as f32).round() as u8,
                (c[1] * a as f32).round() as u8,
                (c[2] * a as f32).round() as u8,
                a,
            )?;
        }
    }
    Some(tile)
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
    // Use the least contrasting secondary ink; primary ink has more contrast.
    let ink = if light_ink { [0.76; 3] } else { [0.30; 3] };
    let a = relative_luminance(c);
    let b = relative_luminance(ink);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Separable moving box filter; allocations and work are limited to the panel.
fn blur_crop(source: &Pixmap, rect: Rect, scale: f32) -> Pixmap {
    let w = (rect.width * scale).ceil().max(1.0) as u32;
    let h = (rect.height * scale).ceil().max(1.0) as u32;
    let radius = (2.0 * scale).round().max(1.0) as i32;
    let mut result = Pixmap::new(w, h).expect("panel dimensions already allocated");
    let mut rows = vec![[0.0f32; 3]; (w * (h + 2 * radius as u32)) as usize];
    let count = (radius * 2 + 1) as f32;
    for y in -radius..h as i32 + radius {
        let mut sum = [0.0; 3];
        for x in -radius..=radius {
            let c = sample(source, rect.x * scale + x as f32, rect.y * scale + y as f32);
            for i in 0..3 {
                sum[i] += c[i];
            }
        }
        for x in 0..w as i32 {
            rows[((y + radius) as u32 * w + x as u32) as usize] = sum.map(|v| v / count);
            let a = sample(
                source,
                rect.x * scale + (x - radius) as f32,
                rect.y * scale + y as f32,
            );
            let b = sample(
                source,
                rect.x * scale + (x + radius + 1) as f32,
                rect.y * scale + y as f32,
            );
            for i in 0..3 {
                sum[i] += b[i] - a[i];
            }
        }
    }
    for x in 0..w {
        let mut sum = [0.0; 3];
        for y in 0..=2 * radius as u32 {
            let c = rows[(y * w + x) as usize];
            for i in 0..3 {
                sum[i] += c[i];
            }
        }
        for y in 0..h {
            result.pixels_mut()[(y * w + x) as usize] = PremultipliedColorU8::from_rgba(
                (sum[0] / count * 255.0).clamp(0.0, 255.0) as u8,
                (sum[1] / count * 255.0).clamp(0.0, 255.0) as u8,
                (sum[2] / count * 255.0).clamp(0.0, 255.0) as u8,
                255,
            )
            .unwrap();
            if y + 1 < h {
                let a = rows[(y * w + x) as usize];
                let b = rows[((y + 2 * radius as u32 + 1) * w + x) as usize];
                for i in 0..3 {
                    sum[i] += b[i] - a[i];
                }
            }
        }
    }
    result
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
    fn backdrop(value: u8, revision: u64) -> Backdrop {
        let mut pixels = Pixmap::new(140, 120).unwrap();
        pixels.fill(tiny_skia::Color::from_rgba8(value, value, value, 255));
        Backdrop {
            pixels: Arc::new(pixels),
            revision,
        }
    }
    #[test]
    fn adapts_with_hysteresis_and_a_new_background_revision() {
        let mut glass = Glass::default();
        let style = StyleConfig::default();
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
            ..Default::default()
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
    fn filters_live_pixels_and_reduced_transparency_discards_them() {
        let mut glass = Glass::default();
        let mut style = StyleConfig {
            glass_mode: GlassMode::Dark,
            ..Default::default()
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
    fn live_rim_splits_channels_and_reuses_geometry() {
        let mut pixels = Pixmap::new(140, 120).unwrap();
        for y in 0..120 {
            for x in 0..140 {
                let v = (x * 255 / 139) as u8;
                pixels.pixels_mut()[(y * 140 + x) as usize] =
                    PremultipliedColorU8::from_rgba(v, v, v, 255).unwrap();
            }
        }
        let mut backdrop = Backdrop {
            pixels: Arc::new(pixels),
            revision: 1,
        };
        let style = StyleConfig {
            glass_mode: GlassMode::Dark,
            glass_dark_tint: 0.0,
            ..Default::default()
        };
        let mut glass = Glass::default();
        let tile = glass.render(rect(), 1.0, &style, Some(&backdrop)).unwrap();
        let edge = tile.pixel(2, 40).unwrap();
        let center = tile.pixel(50, 40).unwrap();
        assert!(
            edge.red() > edge.blue() + 3,
            "rim has RGB dispersion: {edge:?}"
        );
        assert_eq!(center.red(), center.blue(), "flat center has no dispersion");
        let geometry = glass.lens.as_ref().unwrap().points.as_ptr();
        backdrop.revision += 1;
        glass.render(Rect { x: 12.0, ..rect() }, 1.0, &style, Some(&backdrop));
        assert_eq!(
            geometry,
            glass.lens.as_ref().unwrap().points.as_ptr(),
            "moving a panel reuses its lens"
        );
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
            };
            let mut glass = Glass::default();
            let style = StyleConfig {
                glass_mode: mode,
                ..Default::default()
            };
            glass.render(rect(), 1.0, &style, Some(&backdrop));
            for y in 12..68 {
                for x in 12..88 {
                    let c = sample(glass.tile.as_ref().unwrap(), x as f32, y as f32);
                    assert!(
                        contrast(c, glass.light_ink()) >= 4.5,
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
            ..Default::default()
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
