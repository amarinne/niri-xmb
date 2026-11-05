use crate::surface::DamageRect;
use tiny_skia::Pixmap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x as f64
            && y >= self.y as f64
            && x < (self.x + self.width) as f64
            && y < (self.y + self.height) as f64
    }
}

/// Fade an icon out as it approaches the canvas edge.
///
/// The canvas is smaller than its content, so something has to give at the
/// boundary; fading reads as "more content this way", a hard clip reads as a
/// rendering bug.
pub(super) fn edge_fade(rect: Rect, canvas: Rect, margin: f32) -> f32 {
    let margin = margin.max(1.0);
    let left = (rect.x + rect.width - canvas.x) / margin;
    let right = (canvas.x + canvas.width - rect.x) / margin;
    let top = (rect.y + rect.height - canvas.y) / margin;
    let bottom = (canvas.y + canvas.height - rect.y) / margin;
    left.min(right).min(top).min(bottom).clamp(0.0, 1.0)
}

/// Trim a rect to the canvas bounds, returning a zero-size rect when outside.
pub(super) fn clamp_rect(rect: Rect, canvas: Rect) -> Rect {
    let x0 = rect.x.max(canvas.x);
    let y0 = rect.y.max(canvas.y);
    let x1 = (rect.x + rect.width).min(canvas.x + canvas.width);
    let y1 = (rect.y + rect.height).min(canvas.y + canvas.height);
    Rect {
        x: x0,
        y: y0,
        width: (x1 - x0).max(0.0),
        height: (y1 - y0).max(0.0),
    }
}

pub(super) fn visible_hit_rect(rect: Rect, canvas: Rect) -> Option<Rect> {
    let visible = clamp_rect(rect, canvas);
    (visible.width > 0.0 && visible.height > 0.0).then_some(visible)
}

pub(super) fn damage_for_rect(
    rect: Rect,
    padding: f32,
    width: u32,
    height: u32,
) -> Option<DamageRect> {
    let x0 = (rect.x - padding).floor().max(0.0) as u32;
    let y0 = (rect.y - padding).floor().max(0.0) as u32;
    let x1 = (rect.x + rect.width + padding)
        .ceil()
        .clamp(0.0, width as f32) as u32;
    let y1 = (rect.y + rect.height + padding)
        .ceil()
        .clamp(0.0, height as f32) as u32;
    (x1 > x0 && y1 > y0).then_some(DamageRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

pub(super) fn clear_damage(pixmap: &mut Pixmap, damage: DamageRect) {
    let width = pixmap.width() as usize;
    let x0 = damage.x.min(pixmap.width()) as usize * 4;
    let x1 = damage.x.saturating_add(damage.width).min(pixmap.width()) as usize * 4;
    let y0 = damage.y.min(pixmap.height()) as usize;
    let y1 = damage.y.saturating_add(damage.height).min(pixmap.height()) as usize;
    let stride = width * 4;
    for y in y0..y1 {
        pixmap.data_mut()[y * stride + x0..y * stride + x1].fill(0);
    }
}
pub(super) fn copy_damage(source: &Pixmap, destination: &mut Pixmap, damage: DamageRect) {
    let source_stride = source.width() as usize * 4;
    let destination_stride = destination.width() as usize * 4;
    let x = damage.x as usize * 4;
    let width = damage.width as usize * 4;
    for row in 0..damage.height as usize {
        let source_start = (damage.y as usize + row) * source_stride + x;
        let destination_start = row * destination_stride;
        destination.data_mut()[destination_start..destination_start + width]
            .copy_from_slice(&source.data()[source_start..source_start + width]);
    }
}
