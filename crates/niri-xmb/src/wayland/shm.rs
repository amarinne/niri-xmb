//! Wayland SHM pixel conversion and surface damage helpers.

use niri_xmb::surface::DamageRect;

pub(super) fn presentation_damage(
    width: u32,
    height: u32,
    previous: Option<DamageRect>,
    current: Option<DamageRect>,
    force_full: bool,
) -> Option<DamageRect> {
    if force_full {
        return Some(DamageRect {
            x: 0,
            y: 0,
            width,
            height,
        });
    }
    match (previous, current) {
        (Some(previous), Some(current)) => Some(previous.union(current)),
        (Some(previous), None) => Some(previous),
        (None, Some(current)) => Some(current),
        (None, None) => None,
    }
}

/// Find the nontransparent bounds of a premultiplied RGBA frame.
#[cfg(test)]
fn alpha_bounds(source: &[u8], width: u32, height: u32) -> Option<DamageRect> {
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0;
    let mut max_y = 0;
    let mut found = false;

    for y in 0..height {
        let row = y as usize * width as usize * 4;
        for x in 0..width {
            let alpha = source.get(row + x as usize * 4 + 3).copied().unwrap_or(0);
            if alpha == 0 {
                continue;
            }
            found = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x + 1);
            max_y = max_y.max(y + 1);
        }
    }

    found.then_some(DamageRect {
        x: min_x,
        y: min_y,
        width: max_x - min_x,
        height: max_y - min_y,
    })
}

/// tiny-skia exposes premultiplied RGBA bytes. Wayland ARGB8888 is BGRA in
/// little-endian memory, so red and blue swap only inside the damaged rows.
pub(super) fn copy_rgba_to_argb8888_region(
    destination: &mut [u8],
    source: &[u8],
    surface_width: u32,
    damage: DamageRect,
) {
    let stride = surface_width as usize * 4;
    let x0 = damage.x as usize * 4;
    let x1 = damage.right() as usize * 4;
    for y in damage.y as usize..damage.bottom() as usize {
        let start = y * stride + x0;
        let end = y * stride + x1;
        let Some(dst_row) = destination.get_mut(start..end) else {
            continue;
        };
        let Some(src_row) = source.get(start..end) else {
            continue;
        };
        let (dst_chunks, _) = dst_row.as_chunks_mut::<4>();
        for (dst, src) in dst_chunks.iter_mut().zip(src_row.as_chunks::<4>().0) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
    }
}

#[cfg(test)]
fn copy_rgba_to_argb8888(destination: &mut [u8], source: &[u8]) {
    let pixels = (source.len() / 4) as u32;
    copy_rgba_to_argb8888_region(
        destination,
        source,
        pixels,
        DamageRect {
            x: 0,
            y: 0,
            width: pixels,
            height: 1,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{
        DamageRect, alpha_bounds, copy_rgba_to_argb8888, copy_rgba_to_argb8888_region,
        presentation_damage,
    };

    #[test]
    fn converts_tiny_skia_rgba_to_wayland_argb8888_memory_order() {
        let source = [0x11, 0x22, 0x33, 0x44, 0xaa, 0xbb, 0xcc, 0xdd];
        let mut destination = [0; 8];
        copy_rgba_to_argb8888(&mut destination, &source);
        assert_eq!(
            destination,
            [0x33, 0x22, 0x11, 0x44, 0xcc, 0xbb, 0xaa, 0xdd]
        );
    }

    #[test]
    fn finds_only_nontransparent_pixel_bounds() {
        let mut source = vec![0; 3 * 2 * 4];
        source[7] = 0xff;
        source[23] = 0x40;

        assert_eq!(
            alpha_bounds(&source, 3, 2),
            Some(DamageRect {
                x: 1,
                y: 0,
                width: 2,
                height: 2,
            })
        );
    }

    #[test]
    fn regional_conversion_leaves_undamaged_pixels_untouched() {
        let source = [1, 2, 3, 4, 10, 20, 30, 40, 5, 6, 7, 8, 50, 60, 70, 80];
        let mut destination = [0xaa; 16];
        copy_rgba_to_argb8888_region(
            &mut destination,
            &source,
            2,
            DamageRect {
                x: 1,
                y: 0,
                width: 1,
                height: 1,
            },
        );

        assert_eq!(&destination[..4], &[0xaa; 4]);
        assert_eq!(&destination[4..8], &[30, 20, 10, 40]);
        assert_eq!(&destination[8..], &[0xaa; 8]);
    }

    #[test]
    fn scale_invalidation_forces_full_surface_damage() {
        let partial = DamageRect {
            x: 10,
            y: 12,
            width: 30,
            height: 40,
        };
        assert_eq!(
            presentation_damage(1920, 1080, Some(partial), Some(partial), true),
            Some(DamageRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            })
        );
        assert_eq!(
            presentation_damage(1920, 1080, None, None, true),
            Some(DamageRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            }),
            "a blank surface still needs a clean buffer after a scale change"
        );
    }
}
