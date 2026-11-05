//! `ext-background-effect-v1` bindings and rounded blur regions.
//!
//! The compositor blurs the desktop behind a surface; the client only supplies
//! a region. The protocol has no corner radius, so a rounded panel is
//! approximated with a stack of horizontal rects.
use super::WaylandState;
use wayland_client::globals::GlobalList;
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    protocol::{wl_region, wl_surface},
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::{self, Capability, ExtBackgroundEffectManagerV1},
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};

pub(super) struct BackgroundEffect {
    manager: ExtBackgroundEffectManagerV1,
    /// The compositor advertised the blur capability.
    blur: bool,
    /// Capabilities have arrived at least once.
    capabilities_seen: bool,
}

impl BackgroundEffect {
    pub(super) fn bind(globals: &GlobalList, qh: &QueueHandle<WaylandState>) -> Option<Self> {
        let manager = globals
            .bind::<ExtBackgroundEffectManagerV1, _, _>(qh, 1..=1, ())
            .ok()?;
        Some(Self {
            manager,
            blur: false,
            capabilities_seen: false,
        })
    }

    pub(super) fn has_blur(&self) -> bool {
        self.blur
    }

    pub(super) fn capabilities_seen(&self) -> bool {
        self.capabilities_seen
    }

    /// Create the per-surface effect object. `None` when blur is unsupported.
    pub(super) fn create(
        &self,
        surface: &wl_surface::WlSurface,
        qh: &QueueHandle<WaylandState>,
    ) -> Option<ExtBackgroundEffectSurfaceV1> {
        self.blur
            .then(|| self.manager.get_background_effect(surface, qh, ()))
    }
}

impl Drop for BackgroundEffect {
    fn drop(&mut self) {
        self.manager.destroy();
    }
}

impl Dispatch<ExtBackgroundEffectManagerV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &ExtBackgroundEffectManagerV1,
        event: ext_background_effect_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_background_effect_manager_v1::Event::Capabilities { flags } = event {
            let wayland_client::WEnum::Value(flags) = flags else {
                return;
            };
            let blur = flags.contains(Capability::Blur);
            let Some(effect) = &mut state.background_effect else {
                return;
            };
            effect.capabilities_seen = true;
            if blur != effect.blur {
                if blur {
                    tracing::info!(
                        target: "niri_xmb::glass",
                        "compositor advertises ext-background-effect blur"
                    );
                } else {
                    tracing::info!(
                        target: "niri_xmb::glass",
                        "compositor withdrew ext-background-effect blur; using the opaque material"
                    );
                }
            }
            effect.blur = blur;
        }
    }
}

wayland_client::delegate_noop!(WaylandState: ignore ExtBackgroundEffectSurfaceV1);

/// One horizontal band of a rounded rectangle, in surface-local logical
/// pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Approximate a rounded rectangle with horizontal bands.
///
/// Coordinates are surface-local logical pixels, which is what
/// `set_blur_region` expects; buffer scale does not change them. Bands are
/// clipped to the surface and conservative (`ceil` inner edge, `floor` outer
/// edge) so the blur never spills past the panel.
pub fn rounded_region_rects(
    panel: crate::render::Rect,
    radius: f32,
    surface_width: u32,
    surface_height: u32,
) -> Vec<RegionRect> {
    let clip_w = surface_width as f32;
    let clip_h = surface_height as f32;
    if panel.width <= 0.0 || panel.height <= 0.0 || clip_w <= 0.0 || clip_h <= 0.0 {
        return Vec::new();
    }
    let left = panel.x.max(0.0);
    let top = panel.y.max(0.0);
    let right = (panel.x + panel.width).min(clip_w);
    let bottom = (panel.y + panel.height).min(clip_h);
    if right <= left || bottom <= top {
        return Vec::new();
    }
    let x_left = left.ceil() as i32;
    let x_right = right.floor() as i32;
    let y_top = top.ceil() as i32;
    let y_bottom = bottom.floor() as i32;
    if x_right <= x_left || y_bottom <= y_top {
        return Vec::new();
    }
    let mut rects = Vec::new();
    let radius = radius
        .max(0.0)
        .min((right - left) * 0.5)
        .min((bottom - top) * 0.5);
    if radius < 1.0 {
        push_rect(&mut rects, x_left, y_top, x_right, y_bottom);
        return rects;
    }

    // One band per pixel row keeps the vertical curve smooth without creating
    // sub-pixel bands that integer rounding would discard.
    let rows = (radius.ceil() as i32).min((y_bottom - y_top) / 2);
    if rows <= 0 {
        push_rect(&mut rects, x_left, y_top, x_right, y_bottom);
        return rects;
    }

    for row in 0..rows {
        let y = y_top + row;
        // Use the nearest edge of the row so the region stays inside the
        // rounded tint instead of spilling past the corner.
        let inset = corner_inset(radius, (y as f32 - top).max(0.0));
        push_inset_rect(&mut rects, left, right, y, y + 1, inset);
    }
    let middle_top = y_top + rows;
    let middle_bottom = y_bottom - rows;
    if middle_bottom > middle_top {
        push_rect(&mut rects, x_left, middle_top, x_right, middle_bottom);
    }
    for row in 0..rows {
        let y = y_bottom - row;
        let inset = corner_inset(radius, (bottom - y as f32).max(0.0));
        push_inset_rect(&mut rects, left, right, y - 1, y, inset);
    }
    rects
}

/// Horizontal inset of a circle of `radius` at distance `from_edge` from the
/// nearest horizontal edge.
fn corner_inset(radius: f32, from_edge: f32) -> f32 {
    let d = from_edge.clamp(0.0, radius);
    radius
        - (radius * radius - (radius - d) * (radius - d))
            .max(0.0)
            .sqrt()
}

fn push_inset_rect(
    rects: &mut Vec<RegionRect>,
    left: f32,
    right: f32,
    top: i32,
    bottom: i32,
    inset: f32,
) {
    let x0 = (left + inset).ceil() as i32;
    let x1 = (right - inset).floor() as i32;
    push_rect(rects, x0, top, x1, bottom);
}

fn push_rect(rects: &mut Vec<RegionRect>, x0: i32, y0: i32, x1: i32, y1: i32) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let rect = RegionRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    };
    // Adjacent bands often share a width; merge them.
    if let Some(last) = rects.last_mut()
        && last.x == rect.x
        && last.width == rect.width
        && last.y + last.height == rect.y
    {
        last.height += rect.height;
        return;
    }
    rects.push(rect);
}

/// Copy the region onto a fresh `wl_region` and install it as the surface's
/// blur region. The region object is destroyed immediately; the request takes
/// a copy.
pub(super) fn set_blur_region(
    compositor: &smithay_client_toolkit::compositor::CompositorState,
    qh: &QueueHandle<WaylandState>,
    _surface: &wl_surface::WlSurface,
    effect: &ExtBackgroundEffectSurfaceV1,
    rects: &[RegionRect],
) {
    let region: wl_region::WlRegion = compositor.wl_compositor().create_region(qh, ());
    for rect in rects {
        region.add(rect.x, rect.y, rect.width, rect.height);
    }
    effect.set_blur_region(Some(&region));
    region.destroy();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> crate::render::Rect {
        crate::render::Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn rounded_region_approximates_corners_and_clips_to_the_surface() {
        let rects = rounded_region_rects(rect(6.0, 6.0, 200.0, 100.0), 16.0, 220, 120);
        assert!(!rects.is_empty());
        // One band per radius row in each corner plus the middle band.
        assert!(rects.len() <= 16 * 4 + 8, "{} rects", rects.len());
        // The middle band spans the full panel width.
        let middle = rects
            .iter()
            .find(|rect| rect.y <= 60 && rect.y + rect.height >= 80)
            .expect("middle band");
        assert_eq!((middle.x, middle.width), (6, 200));
        // The top band is narrower than the middle because of the corner.
        let first = rects.first().unwrap();
        assert!(first.x > middle.x);
        // Nothing leaves the surface or the panel bounds.
        for rect in &rects {
            assert!(rect.x >= 6 && rect.y >= 6);
            assert!(rect.x + rect.width <= 206);
            assert!(rect.y + rect.height <= 106);
            assert!(rect.width > 0 && rect.height > 0);
        }
    }

    #[test]
    fn zero_radius_is_one_rect_and_empty_panels_produce_nothing() {
        assert_eq!(
            rounded_region_rects(rect(2.0, 3.0, 10.0, 4.0), 0.0, 20, 20),
            vec![RegionRect {
                x: 2,
                y: 3,
                width: 10,
                height: 4,
            }]
        );
        assert!(rounded_region_rects(rect(2.0, 3.0, 0.0, 4.0), 8.0, 20, 20).is_empty());
        assert!(rounded_region_rects(rect(50.0, 3.0, 10.0, 4.0), 8.0, 20, 20).is_empty());
    }

    #[test]
    fn region_is_independent_of_buffer_scale() {
        // The protocol speaks surface-local logical pixels; a 2x buffer does
        // not change the region. A device-pixel panel at scale 2 maps back to
        // the same logical rects.
        let logical = rounded_region_rects(rect(6.0, 6.0, 200.0, 100.0), 16.0, 220, 120);
        let device = rounded_region_rects(
            rect(
                6.0 * 2.0 / 2.0,
                6.0 * 2.0 / 2.0,
                200.0 * 2.0 / 2.0,
                100.0 * 2.0 / 2.0,
            ),
            16.0 * 2.0 / 2.0,
            440,
            240,
        );
        assert_eq!(logical, device);
    }
}
