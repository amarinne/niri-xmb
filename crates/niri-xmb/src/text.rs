//! Dual-font text renderer with glyph rasterization cache.
//! Font 0 = regular text (Inconsolata / DejaVu / Liberation / system sans)
//! Font 1 = Nerd Font for icons (JetBrainsMono NF, FiraCode NF, etc.)
//!
//! draw() and measure() automatically pick the right font per-codepoint:
//! if a glyph is in the private use area (U+E000–U+F8FF) or common NF ranges,
//! it uses the icon font. Everything else uses the text font.

use fontdue::{
    Font, FontSettings,
    layout::{CoordinateSystem, Layout, TextStyle},
};
use std::collections::HashMap;
use tiny_skia::{Color, Pixmap};

/// Bound for the two string-keyed caches.
///
/// Titles change many times a second and every distinct string measured
/// used to stay for the life of the process. `glyph_cache` is deliberately
/// not bounded: it is keyed by (font, char, size), so the charset bounds it.
const STRING_CACHE_CAPACITY: usize = 512;

#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct GlyphKey(u8, char, u16);

struct CachedGlyph {
    width: usize,
    height: usize,
    bitmap: Vec<u8>,
}

struct LayoutEntry {
    glyphs: Vec<(u32, f32, f32)>,
    advance: f32,
}

pub struct TextRenderer {
    fonts: Vec<Font>,
    layout: Layout,
    has_nerd_font: bool,
    glyph_index: HashMap<GlyphKey, u32>,
    glyph_table: Vec<CachedGlyph>,
    /// Keyed by `(size_key -> string)` so lookups borrow `&str` without allocating.
    measure_cache: HashMap<u16, HashMap<Box<str>, (f32, u64)>>,
    measure_cache_count: usize,
    layout_cache: HashMap<u16, HashMap<Box<str>, (LayoutEntry, u64)>>,
    layout_cache_count: usize,
    /// Monotonic tick stamped onto each cache hit, so the cheapest entries
    /// to drop can be found without keeping a second ordering structure.
    cache_clock: u64,
}

impl Default for TextRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl TextRenderer {
    pub fn new() -> Self {
        Self::from_font_paths(
            &[
                "/usr/share/fonts/TTF/Inconsolata-Regular.ttf",
                "/usr/share/fonts/TTF/Inconsolata.ttf",
                "/usr/share/fonts/truetype/inconsolata/Inconsolata-Regular.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ],
            &[
                "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
                "/usr/share/fonts/TTF/JetBrainsMono Nerd Font Regular.ttf",
                "/usr/share/fonts/OTF/JetBrainsMonoNerdFont-Regular.otf",
                "/usr/share/fonts/TTF/FiraCodeNerdFont-Regular.ttf",
                "/usr/share/fonts/TTF/FiraMono-Regular.ttf",
                "/usr/share/fonts/TTF/Hack-Regular.ttf",
                "/usr/share/fonts/TTF/HackNerdFont-Regular.ttf",
                "/usr/share/fonts/TTF/NerdFontsSymbolsOnly.ttf",
                "/usr/share/fonts/TTF/SymbolsNerdFont-Regular.ttf",
                "/usr/share/fonts/TTF/SymbolsNerdFontMono-Regular.ttf",
                "~/.local/share/fonts/JetBrainsMonoNerdFont-Regular.ttf",
                "~/.local/share/fonts/FiraCodeNerdFont-Regular.ttf",
            ],
        )
    }

    fn from_font_paths(text_paths: &[&str], icon_paths: &[&str]) -> Self {
        let text_font = load_font(text_paths).unwrap_or_else(|| {
            Font::from_bytes(
                include_bytes!("../fonts/NotoSans-Regular.ttf").as_slice(),
                font_settings(),
            )
            .expect("embedded text font must parse")
        });

        let icon_font = load_font(icon_paths);
        let has_nerd_font = icon_font.is_some();
        if !has_nerd_font {
            tracing::warn!(
                "No Nerd Font found — icons will show as placeholder boxes. \
                 Install ttf-jetbrains-mono-nerd (CachyOS: sudo pacman -S ttf-jetbrains-mono-nerd)"
            );
        }

        let fonts = match icon_font {
            Some(icon_font) => vec![text_font, icon_font],
            None => vec![text_font],
        };

        Self {
            fonts,
            layout: Layout::new(CoordinateSystem::PositiveYDown),
            has_nerd_font,
            glyph_index: HashMap::with_capacity(256),
            glyph_table: Vec::with_capacity(256),
            measure_cache: HashMap::with_capacity(8),
            measure_cache_count: 0,
            layout_cache: HashMap::with_capacity(8),
            layout_cache_count: 0,
            cache_clock: 0,
        }
    }

    fn ensure_glyph_id(&mut self, key: GlyphKey, size: f32) -> u32 {
        if let Some(&id) = self.glyph_index.get(&key) {
            return id;
        }
        let fi = key.0 as usize;
        let (metrics, bitmap) = self.fonts[fi].rasterize(key.1, size);
        let id = self.glyph_table.len() as u32;
        self.glyph_table.push(CachedGlyph {
            width: metrics.width,
            height: metrics.height,
            bitmap,
        });
        self.glyph_index.insert(key, id);
        id
    }

    /// Draw text, returns advance width in pixels.
    pub fn draw(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        color: Color,
    ) -> f32 {
        if text.is_empty() || size < 1.0 {
            return 0.0;
        }

        let r = (color.red() * 255.0) as u32;
        let g = (color.green() * 255.0) as u32;
        let b = (color.blue() * 255.0) as u32;
        let a = (color.alpha() * 255.0) as u32;
        if a == 0 {
            return 0.0;
        }

        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        let size_key = (size * 2.0).round() as u16;

        self.cache_clock += 1;
        let clock = self.cache_clock;
        let needs_insert = !self
            .layout_cache
            .get(&size_key)
            .is_some_and(|bucket| bucket.contains_key(text));
        if needs_insert {
            let mut raw_glyphs: Vec<(GlyphKey, f32, f32)> = Vec::new();
            let mut advance = 0.0f32;
            let fonts_ref: Vec<&Font> = self.fonts.iter().collect();
            let has_nf = self.has_nerd_font;
            for_each_run(text, has_nf, |run_text, font_idx| {
                let fi = font_idx.min(fonts_ref.len() - 1);
                self.layout.reset(&Default::default());
                self.layout
                    .append(&fonts_ref, &TextStyle::new(run_text, size, fi));
                let base = advance;
                for gl in self.layout.glyphs() {
                    let fi_a = gl.font_index.min(fonts_ref.len() - 1);
                    raw_glyphs.push((GlyphKey(fi_a as u8, gl.parent, size_key), base + gl.x, gl.y));
                }
                let run_w = self
                    .layout
                    .glyphs()
                    .iter()
                    .map(|g| g.x + g.width as f32)
                    .fold(0.0f32, f32::max);
                advance += run_w;
            });
            let mut glyphs = Vec::with_capacity(raw_glyphs.len());
            for (key, gx, gy) in raw_glyphs {
                let id = self.ensure_glyph_id(key, size);
                glyphs.push((id, gx, gy));
            }
            let entry = LayoutEntry { glyphs, advance };
            let bucket = self.layout_cache.entry(size_key).or_default();
            if bucket.insert(text.into(), (entry, clock)).is_none() {
                self.layout_cache_count += 1;
            }
            evict_least_recently_used(
                &mut self.layout_cache,
                &mut self.layout_cache_count,
                STRING_CACHE_CAPACITY,
            );
        }

        let slot = self
            .layout_cache
            .get_mut(&size_key)
            .and_then(|bucket| bucket.get_mut(text))
            .expect("layout entry just inserted");
        slot.1 = clock;
        let entry = &slot.0;
        let advance = entry.advance;
        let glyph_table = &self.glyph_table;
        let rgb_64 = (r as u64) | ((g as u64) << 16) | ((b as u64) << 32) | (255u64 << 48);

        let pixels = pixmap.pixels_mut();
        let pw_usize = pw as usize;
        for &(glyph_id, rel_x, rel_y) in &entry.glyphs {
            let cached = &glyph_table[glyph_id as usize];
            if cached.width == 0 || cached.height == 0 {
                continue;
            }

            let gx = (x + rel_x).round() as i32;
            let gy = (y + rel_y).round() as i32;
            let gw = cached.width as i32;
            let gh = cached.height as i32;

            let col_start = (-gx).max(0) as usize;
            let col_end = (pw - gx).min(gw).max(0) as usize;
            let row_start = (-gy).max(0) as usize;
            let row_end = (ph - gy).min(gh).max(0) as usize;
            if col_start >= col_end || row_start >= row_end {
                continue;
            }

            let dst_x_base = (gx + col_start as i32) as usize;
            let span = col_end - col_start;
            for row in row_start..row_end {
                let bitmap_row =
                    &cached.bitmap[row * cached.width + col_start..row * cached.width + col_end];
                let dst_row_start = (gy + row as i32) as usize * pw_usize + dst_x_base;
                let dst_row = &mut pixels[dst_row_start..dst_row_start + span];
                for (dst, &coverage) in dst_row.iter_mut().zip(bitmap_row) {
                    if coverage == 0 {
                        continue;
                    }
                    let src_a = if a == 255 {
                        coverage as u64
                    } else {
                        div255(coverage as u32 * a) as u64
                    };
                    if src_a == 0 {
                        continue;
                    }
                    let dst_a = dst.alpha();
                    let out = if dst_a == 0 || src_a == 255 {
                        div255_u64(rgb_64 * src_a)
                    } else {
                        let dst_64 = (dst.red() as u64)
                            | ((dst.green() as u64) << 16)
                            | ((dst.blue() as u64) << 32)
                            | ((dst_a as u64) << 48);
                        div255_u64(rgb_64 * src_a + dst_64 * (255 - src_a))
                    };
                    let oa = (out >> 48) as u8;
                    *dst = tiny_skia::PremultipliedColorU8::from_rgba(
                        (out as u8).min(oa),
                        ((out >> 16) as u8).min(oa),
                        ((out >> 32) as u8).min(oa),
                        oa,
                    )
                    .unwrap_or(*dst);
                }
            }
        }

        advance
    }

    /// Measure text width without drawing.
    pub fn measure(&mut self, text: &str, size: f32) -> f32 {
        if text.is_empty() || size < 1.0 {
            return 0.0;
        }
        let size_key = (size * 2.0).round() as u16;
        self.cache_clock += 1;
        if let Some(bucket) = self.measure_cache.get_mut(&size_key)
            && let Some(entry) = bucket.get_mut(text)
        {
            entry.1 = self.cache_clock;
            return entry.0;
        }
        let mut total = 0.0f32;
        let fonts_ref: Vec<&Font> = self.fonts.iter().collect();
        for_each_run(text, self.has_nerd_font, |run_text, font_idx| {
            let fi = font_idx.min(fonts_ref.len() - 1);
            self.layout.reset(&Default::default());
            self.layout
                .append(&fonts_ref, &TextStyle::new(run_text, size, fi));
            let w = self
                .layout
                .glyphs()
                .iter()
                .map(|g| g.x + g.width as f32)
                .fold(0.0f32, f32::max);
            total += w;
        });
        let bucket = self.measure_cache.entry(size_key).or_default();
        if bucket
            .insert(text.into(), (total, self.cache_clock))
            .is_none()
        {
            self.measure_cache_count += 1;
        }
        evict_least_recently_used(
            &mut self.measure_cache,
            &mut self.measure_cache_count,
            STRING_CACHE_CAPACITY,
        );
        total
    }

    /// Number of cached string measurements. Exposed so a test can show the
    /// cache stays bounded under title churn.
    #[cfg(test)]
    pub fn measure_cache_len(&self) -> usize {
        self.measure_cache_count
    }
}

#[inline(always)]
fn div255(x: u32) -> u32 {
    (x + 1 + (x >> 8)) >> 8
}

#[inline(always)]
fn div255_u64(x: u64) -> u64 {
    const ONE_16: u64 = 0x0001_0001_0001_0001;
    const MASK_8: u64 = 0x00FF_00FF_00FF_00FF;
    ((x + ONE_16 + ((x >> 8) & MASK_8)) >> 8) & MASK_8
}

/// Fontdue compiles every glyph outline up front at `scale`. UI labels and
/// titles stay within 10–28 px even at 2× HiDPI, and `TextRenderer` rasterizes
/// codepoints directly rather than using GSUB substitutions.
fn font_settings() -> FontSettings {
    FontSettings {
        scale: 24.0,
        load_substitutions: false,
        ..FontSettings::default()
    }
}

fn for_each_run(text: &str, has_nerd_font: bool, mut f: impl FnMut(&str, usize)) {
    if !has_nerd_font {
        f(text, 0);
        return;
    }
    let mut run_start = 0usize;
    let mut run_fi = 0usize;
    let mut first_char = true;

    for (byte_pos, ch) in text.char_indices() {
        let fi = if is_icon_codepoint(ch) { 1 } else { 0 };
        if first_char {
            run_fi = fi;
            first_char = false;
        } else if fi != run_fi {
            f(&text[run_start..byte_pos], run_fi);
            run_start = byte_pos;
            run_fi = fi;
        }
    }
    if !first_char {
        f(&text[run_start..], run_fi);
    } else {
        f(text, 0);
    }
}

fn is_icon_codepoint(ch: char) -> bool {
    let c = ch as u32;
    matches!(c,
        0xE000..=0xF8FF   |
        0xF0000..=0xFFFFF |
        0x100000..=0x10FFFF
    ) || matches!(c,
        0x2580..=0x259F |
        0x25A0..=0x25FF |
        0x2600..=0x26FF |
        0x2700..=0x27BF |
        0xF200..=0xF2FF
    )
}

fn load_font(paths: &[&str]) -> Option<Font> {
    for path in paths {
        let expanded = if path.starts_with("~/") {
            if let Ok(home) = std::env::var("HOME") {
                format!("{}{}", home, &path[1..])
            } else {
                path.to_string()
            }
        } else {
            path.to_string()
        };
        let Ok(data) = std::fs::read(&expanded) else {
            continue;
        };
        match Font::from_bytes(data.as_slice(), font_settings()) {
            Ok(font) => {
                tracing::info!("font loaded: {}", expanded);
                return Some(font);
            }
            Err(error) => {
                tracing::warn!("ignoring unreadable font {}: {}", expanded, error);
            }
        }
    }
    None
}

/// Drop the least recently used half once a cache passes its bound.
///
/// Evicting in one block rather than one entry per insert keeps the hit
/// path free of bookkeeping beyond a counter bump, at the cost of a scan
/// that only runs when the cache is actually full.
fn evict_least_recently_used<V>(
    cache: &mut HashMap<u16, HashMap<Box<str>, (V, u64)>>,
    count: &mut usize,
    capacity: usize,
) {
    if *count <= capacity {
        return;
    }
    let mut stamps: Vec<u64> = cache
        .values()
        .flat_map(|bucket| bucket.values().map(|(_, used)| *used))
        .collect();
    let keep = capacity / 2;
    stamps.sort_unstable();
    let cutoff = stamps[stamps.len() - keep];
    let mut remaining = 0usize;
    cache.retain(|_, bucket| {
        bucket.retain(|_, (_, used)| *used >= cutoff);
        remaining += bucket.len();
        !bucket.is_empty()
    });
    *count = remaining;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long title used to leave one cache entry per prefix behind, and the
    /// cache never shrank. Churn through far more distinct strings than the
    /// bound and confirm it holds.
    #[test]
    fn measure_cache_stays_bounded_under_title_churn() {
        let mut text = TextRenderer::new();
        for index in 0..(STRING_CACHE_CAPACITY * 4) {
            text.measure(&format!("window title number {index}"), 14.0);
        }
        assert!(
            text.measure_cache_len() <= STRING_CACHE_CAPACITY,
            "measure cache grew to {} with a bound of {STRING_CACHE_CAPACITY}",
            text.measure_cache_len()
        );
    }

    #[test]
    fn unreadable_font_candidates_fall_back_and_keep_nerd_font_flag_accurate() {
        let dir = std::env::temp_dir().join(format!("niri-xmb-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let corrupt = dir.join("corrupt.ttf");
        let valid = dir.join("valid.ttf");
        std::fs::write(&corrupt, b"not a valid font file").unwrap();
        std::fs::write(&valid, include_bytes!("../fonts/NotoSans-Regular.ttf")).unwrap();
        let corrupt_s = corrupt.to_string_lossy().into_owned();
        let valid_s = valid.to_string_lossy().into_owned();

        // Corrupt text and icon fonts skip invalid bytes, fall back to embedded
        // text font, and leave `has_nerd_font == false`.
        let mut fallback = TextRenderer::from_font_paths(&[&corrupt_s], &[&corrupt_s]);
        assert!(!fallback.has_nerd_font);
        assert_eq!(fallback.fonts.len(), 1);
        assert!(fallback.measure("Hello", 14.0) > 0.0);

        // When a valid candidate follows a corrupt one, both text and icon
        // loaders skip the corrupt file and commit the valid one.
        let recovered =
            TextRenderer::from_font_paths(&[&corrupt_s, &valid_s], &[&corrupt_s, &valid_s]);
        assert!(recovered.has_nerd_font);
        assert_eq!(recovered.fonts.len(), 2);

        let _ = std::fs::remove_dir_all(dir);
    }
}
