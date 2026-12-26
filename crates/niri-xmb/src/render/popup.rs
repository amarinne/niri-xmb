use super::Renderer;
use super::geometry::{Rect, damage_for_rect};
use super::hit::{HitTarget, HitZone, SelectionVisual};
use crate::anim::lerp;
use crate::config::{AnchorX, AnchorY, BackgroundMode, Config, PopupOutputs, PopupPosition};
use crate::draw::{
    RoundedFill, RoundedRect, ScaleBlit, blit_scaled_premult_to_clear, fill_rect,
    fill_rounded_fill, fill_rounded_rect, perceived_luminance, stroke_rounded_rect,
    stroke_rounded_rect_vertical_gradient,
};
use crate::model::{OutputModel, Snapshot};
use crate::surface::DamageRect;
use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PanelChromeKey {
    width_bits: u32,
    height_bits: u32,
    local_x_bits: u32,
    local_y_bits: u32,
    scale_bits: u32,
    cache_w: u32,
    cache_h: u32,
    panel_input_active: bool,
    panel_radius_bits: u32,
    shadow_offset_bits: u32,
    shadow_spread_bits: u32,
    shadow: [u32; 4],
    background_mode: u8,
    background: [u32; 4],
    background_end: [u32; 4],
    background_angle_bits: u32,
    border: [u32; 4],
    border_width_bits: u32,
    panel_bevel: bool,
}

pub(super) struct CachedPanelChrome {
    key: PanelChromeKey,
    pixmap: Pixmap,
}

fn color_bits(color: Color) -> [u32; 4] {
    [
        color.red().to_bits(),
        color.green().to_bits(),
        color.blue().to_bits(),
        color.alpha().to_bits(),
    ]
}

fn copy_pixmap_opaque_dst(
    dst: &mut Pixmap,
    src: &Pixmap,
    dst_x0: i32,
    dst_y0: i32,
    clear_outside: bool,
) {
    let dst_w = dst.width() as i32;
    let dst_h = dst.height() as i32;
    let src_w = src.width() as i32;
    let src_h = src.height() as i32;

    let x_start = dst_x0.max(0);
    let y_start = dst_y0.max(0);
    let x_end = (dst_x0 + src_w).min(dst_w);
    let y_end = (dst_y0 + src_h).min(dst_h);
    if x_start >= x_end || y_start >= y_end {
        if clear_outside {
            dst.data_mut().fill(0);
        }
        return;
    }

    let copy_cols = (x_end - x_start) as usize * 4;
    let src_x_off = (x_start - dst_x0) as usize * 4;
    let dst_x_off = x_start as usize * 4;
    let src_stride = src.width() as usize * 4;
    let dst_stride = dst.width() as usize * 4;
    let src_data = src.data();
    let dst_data = dst.data_mut();

    if clear_outside && y_start > 0 {
        dst_data[..y_start as usize * dst_stride].fill(0);
    }
    let left_pad = dst_x_off;
    let right_start = dst_x_off + copy_cols;
    for y in y_start..y_end {
        let sy = (y - dst_y0) as usize;
        let dy = y as usize;
        let row_base = dy * dst_stride;
        if clear_outside && left_pad > 0 {
            dst_data[row_base..row_base + left_pad].fill(0);
        }
        let src_start = sy * src_stride + src_x_off;
        dst_data[row_base + dst_x_off..row_base + right_start]
            .copy_from_slice(&src_data[src_start..src_start + copy_cols]);
        if clear_outside && right_start < dst_stride {
            dst_data[row_base + right_start..row_base + dst_stride].fill(0);
        }
    }
    if clear_outside && y_end < dst_h {
        dst_data[y_end as usize * dst_stride..].fill(0);
    }
}

/// Panel background: soft drop shadow, vertical gradient body, hairline edge.
fn draw_panel_chrome(
    pixmap: &mut Pixmap,
    panel: Rect,
    config: &Config,
    panel_input_active: bool,
    scale: f32,
) {
    let radius = config.style.panel_radius;
    let offset = config.style.shadow_offset;
    let spread = config.style.shadow_spread;
    let shadow = config.style.shadow.get();
    // Two offset passes approximate a blur without a real blur pass. The outer
    // one is spread wider and drawn fainter.
    let mut outer = shadow;
    outer.set_alpha(outer.alpha() * 0.6);
    fill_rounded_rect(
        pixmap,
        RoundedRect::new(
            panel.x - spread * 0.5,
            panel.y + offset - spread * 0.5,
            panel.width + spread,
            panel.height + spread,
            radius + spread,
        ),
        outer,
        scale,
    );
    fill_rounded_rect(
        pixmap,
        RoundedRect::new(panel.x, panel.y + offset, panel.width, panel.height, radius),
        shadow,
        scale,
    );
    let panel_rect = RoundedRect::new(panel.x, panel.y, panel.width, panel.height, radius);
    let fill = match config.style.background_mode {
        BackgroundMode::Flat => RoundedFill::Flat(config.style.background.get()),
        BackgroundMode::Linear => RoundedFill::Linear {
            start: config.style.background.get(),
            end: config.style.background_end.get(),
            angle: config.style.background_angle,
        },
        BackgroundMode::Radial => RoundedFill::Radial {
            start: config.style.background.get(),
            end: config.style.background_end.get(),
        },
    };
    fill_rounded_fill(pixmap, panel_rect, fill, scale);
    if config.style.panel_bevel {
        draw_panel_inner_bevel(pixmap, panel, config, scale);
    }
    stroke_rounded_rect(
        pixmap,
        RoundedRect::new(
            panel.x + 0.5,
            panel.y + 0.5,
            panel.width - 1.0,
            panel.height - 1.0,
            radius,
        ),
        if panel_input_active {
            config.style.accent.get()
        } else {
            config.style.border.get()
        },
        config.style.border_width,
        scale,
    );
}

/// Subtle 1 px inner top-edge specular highlight scaled with theme luminance
/// when `style.panel_bevel` is enabled.
fn draw_panel_inner_bevel(pixmap: &mut Pixmap, panel: Rect, config: &Config, scale: f32) {
    let bg = config.style.background.get();
    if bg.alpha() <= 0.05 {
        return;
    }
    let inset = (config.style.border_width.max(0.0) * 0.5 + 1.0).clamp(1.0, 4.0);
    let w = panel.width - inset * 2.0;
    let h = panel.height - inset * 2.0;
    if w <= 2.0 || h <= 2.0 {
        return;
    }
    let radius = (config.style.panel_radius - inset).max(0.0);
    let light_t = ((perceived_luminance(bg) - 0.25) / 0.55).clamp(0.0, 1.0);
    let top_alpha = lerp(0.18, 0.85, light_t) * bg.alpha();
    let mid_alpha = lerp(0.04, 0.18, light_t) * bg.alpha();
    let bottom_alpha = lerp(0.04, 0.08, light_t) * bg.alpha();
    let top = Color::from_rgba(1.0, 1.0, 1.0, top_alpha).unwrap_or(Color::TRANSPARENT);
    let mid = Color::from_rgba(1.0, 1.0, 1.0, mid_alpha).unwrap_or(Color::TRANSPARENT);
    let clear = Color::TRANSPARENT;
    let bottom = Color::from_rgba(0.06, 0.09, 0.14, bottom_alpha).unwrap_or(Color::TRANSPARENT);
    stroke_rounded_rect_vertical_gradient(
        pixmap,
        RoundedRect::new(panel.x + inset, panel.y + inset, w, h, radius),
        &[(0.0, top), (0.34, mid), (0.65, clear), (1.0, bottom)],
        1.0,
        scale,
    );
}

struct PopupLayout<'a> {
    outputs: Vec<&'a OutputModel>,
    panel: Rect,
    /// Where the panel sits without the offset of a border drag.
    configured_origin: (f32, f32),
    padding: f32,
    gap: f32,
    canvas_width: f32,
    canvas_height: f32,
}

#[derive(Clone, Copy)]
struct DrawTarget {
    offset: (f32, f32),
    dst_is_clear: bool,
    clear_outside_chrome: bool,
}

#[derive(Clone, Copy)]
pub(super) struct PopupFrameInput<'a> {
    pub host_output: &'a str,
    pub snapshot: &'a Snapshot,
    pub config: &'a Config,
    pub selection: Option<&'a SelectionVisual>,
}

/// Logical padding around the popup panel needed to cover its shadow and border.
pub(super) fn popup_chrome_padding(config: &Config) -> f32 {
    config.style.shadow_spread.max(0.0)
        + config.style.shadow_offset.abs()
        + config.style.border_width.max(0.0)
        + 4.0
}

/// Device-pixel damage covering the popup panel, its shadow, and any open/close
/// animation scale transform (including `open_scale > 1.0` overshoot).
pub(super) fn popup_damage_rect(
    panel: Rect,
    config: &Config,
    progress: f32,
    render_scale: f32,
    device_width: u32,
    device_height: u32,
) -> Option<DamageRect> {
    let padding = popup_chrome_padding(config);
    let device_panel = Rect {
        x: panel.x * render_scale,
        y: panel.y * render_scale,
        width: panel.width * render_scale,
        height: panel.height * render_scale,
    };
    let base = damage_for_rect(
        device_panel,
        padding * render_scale,
        device_width,
        device_height,
    )?;
    if progress >= 0.996 {
        return Some(base);
    }
    let scale = lerp(config.animation.open_scale, 1.0, progress).max(0.0);
    let pivot_x = (panel.x + panel.width * 0.5) * render_scale;
    let pivot_y = (panel.y + panel.height * 0.5) * render_scale;
    let x0 = pivot_x + (base.x as f32 - pivot_x) * scale;
    let y0 = pivot_y + (base.y as f32 - pivot_y) * scale;
    let x1 = pivot_x + ((base.x + base.width) as f32 - pivot_x) * scale;
    let y1 = pivot_y + ((base.y + base.height) as f32 - pivot_y) * scale;
    let transformed = Rect {
        x: x0.min(x1),
        y: y0.min(y1),
        width: (x1 - x0).abs(),
        height: (y1 - y0).abs(),
    };
    damage_for_rect(transformed, 2.0, device_width, device_height)
}

impl Renderer {
    /// Draw the popup, applying the open/close transition.
    ///
    /// While the transition is running the panel is rendered directly into a
    /// panel-sized offscreen layer and composited once onto the surface with
    /// scale and opacity; once settled it is drawn straight into the surface.
    pub(super) fn render_popup_layer(
        &mut self,
        pixmap: &mut Pixmap,
        layer: &mut Option<Pixmap>,
        input: PopupFrameInput<'_>,
        progress: f32,
        zones: &mut Vec<HitZone>,
    ) -> Option<Rect> {
        let PopupFrameInput {
            host_output,
            snapshot,
            config,
            selection,
        } = input;
        let logical_width = pixmap.width() as f32 / self.render_scale;
        let logical_height = pixmap.height() as f32 / self.render_scale;
        let layout =
            self.popup_layout(logical_width, logical_height, host_output, snapshot, config)?;
        if progress >= 0.996 {
            self.draw_popup_layout(
                pixmap,
                &layout,
                DrawTarget {
                    offset: (0.0, 0.0),
                    dst_is_clear: true,
                    clear_outside_chrome: false,
                },
                config,
                selection,
                zones,
            );
            return Some(layout.panel);
        }
        let panel = layout.panel;
        let padding = popup_chrome_padding(config);
        let s = self.render_scale;
        let device_panel = Rect {
            x: panel.x * s,
            y: panel.y * s,
            width: panel.width * s,
            height: panel.height * s,
        };
        let damage = damage_for_rect(device_panel, padding * s, pixmap.width(), pixmap.height())?;
        let reusable = layer
            .as_ref()
            .is_some_and(|layer| layer.width() == damage.width && layer.height() == damage.height);
        if !reusable {
            *layer = Pixmap::new(damage.width, damage.height);
        }
        let mut animation_layer = layer.take()?;
        // Render directly into the panel-sized layer shifted by the damage
        // origin, letting `blit_panel_chrome` overwrite the panel interior and
        // zero only the thin margin strips around it instead of clearing the
        // entire layer first.
        let origin_x = damage.x as f32 / s;
        let origin_y = damage.y as f32 / s;
        let zone_start = zones.len();
        self.draw_popup_layout(
            &mut animation_layer,
            &layout,
            DrawTarget {
                offset: (-origin_x, -origin_y),
                dst_is_clear: true,
                clear_outside_chrome: reusable,
            },
            config,
            selection,
            zones,
        );
        for zone in &mut zones[zone_start..] {
            zone.translate(origin_x, origin_y);
        }
        // Grow into place from slightly small, pivoting on the panel centre
        // in device pixels to match `animation_layer` and `damage`.
        let scale = lerp(config.animation.open_scale, 1.0, progress);
        let pivot_x = (panel.x + panel.width * 0.5) * s;
        let pivot_y = (panel.y + panel.height * 0.5) * s;
        blit_scaled_premult_to_clear(
            pixmap,
            &animation_layer,
            ScaleBlit {
                src_origin_x: damage.x as f32,
                src_origin_y: damage.y as f32,
                pivot_x,
                pivot_y,
                scale,
                opacity: progress.clamp(0.0, 1.0),
            },
        );
        *layer = Some(animation_layer);
        Some(panel)
    }

    #[cfg(test)]
    pub(super) fn render_popup(
        &mut self,
        pixmap: &mut Pixmap,
        host_output: &str,
        snapshot: &Snapshot,
        config: &Config,
        selection: Option<&SelectionVisual>,
        zones: &mut Vec<HitZone>,
    ) -> Option<Rect> {
        let logical_width = pixmap.width() as f32 / self.render_scale;
        let logical_height = pixmap.height() as f32 / self.render_scale;
        let layout =
            self.popup_layout(logical_width, logical_height, host_output, snapshot, config)?;
        self.draw_popup_layout(
            pixmap,
            &layout,
            DrawTarget {
                offset: (0.0, 0.0),
                dst_is_clear: false,
                clear_outside_chrome: false,
            },
            config,
            selection,
            zones,
        );
        Some(layout.panel)
    }

    /// Drop the part of the drag offset that the screen edges hid, so a new
    /// drag starts from where the panel is drawn.
    ///
    /// Within one drag the excess stays: it keeps the panel under the point
    /// the pointer grabbed when the pointer comes back from beyond an edge.
    pub fn settle_popup_offset(
        &mut self,
        output: &str,
        logical_size: (u32, u32),
        snapshot: &Snapshot,
        config: &Config,
    ) {
        if !self.popup_offsets.contains_key(output) {
            return;
        }
        let (width, height) = (logical_size.0 as f32, logical_size.1 as f32);
        let Some(settled) = self
            .popup_layout(width, height, output, snapshot, config)
            .map(|layout| {
                (
                    layout.panel.x - layout.configured_origin.0,
                    layout.panel.y - layout.configured_origin.1,
                )
            })
        else {
            return;
        };
        self.popup_offsets.insert(output.to_owned(), settled);
    }

    fn popup_layout<'a>(
        &self,
        logical_width: f32,
        logical_height: f32,
        host_output: &str,
        snapshot: &'a Snapshot,
        config: &Config,
    ) -> Option<PopupLayout<'a>> {
        if !logical_width.is_finite()
            || !logical_height.is_finite()
            || logical_width <= 0.0
            || logical_height <= 0.0
        {
            return None;
        }
        let outputs = self.popup_outputs(host_output, snapshot, config);
        if outputs.is_empty() {
            return None;
        }

        let padding = config.style.panel_padding;
        let gap = config.style.canvas_gap;
        let count = outputs.len() as f32;
        let output_width = logical_width;
        let output_height = logical_height;
        // A configured canvas can be larger than the panel maximum. Fit the
        // canvas inside the final panel so its focal point stays centred and
        // content never extends beyond the panel chrome.
        let max_panel_width = config
            .popup
            .width
            .resolve(output_width)
            .min(logical_width - 24.0)
            .max(1.0);
        let max_panel_height = config
            .popup
            .height
            .resolve(output_height)
            .min(logical_height - 24.0)
            .max(1.0);
        let canvas_width_limit =
            ((max_panel_width - padding * 2.0 - gap * (count - 1.0)) / count).max(1.0);
        let canvas_height_limit = (max_panel_height - padding * 2.0).max(1.0);
        let output_canvas_width_limit = ((logical_width - 64.0) / count).max(1.0);
        let output_canvas_height_limit = (logical_height - 64.0).max(1.0);
        let canvas_width = config
            .popup
            .canvas_width
            .resolve(output_width)
            .max(120.0)
            .min(output_canvas_width_limit)
            .min(canvas_width_limit);
        let canvas_height = config
            .popup
            .canvas_height
            .resolve(output_height)
            .max(90.0)
            .min(output_canvas_height_limit)
            .min(canvas_height_limit);
        let panel_width = padding * 2.0 + canvas_width * count + gap * (count - 1.0);
        let panel_height = padding * 2.0 + canvas_height;

        let (configured_x, configured_y) = match config.popup.position {
            PopupPosition::Center => (
                (logical_width - panel_width) * 0.5,
                (logical_height - panel_height) * 0.5,
            ),
            PopupPosition::Fixed => (
                config.popup.fixed_x.resolve(output_width),
                config.popup.fixed_y.resolve(output_height),
            ),
            PopupPosition::Cursor => self
                .popup_origins
                .get(host_output)
                .copied()
                .map(|(x, y)| (x - panel_width * 0.5, y + 18.0))
                .unwrap_or(((logical_width - panel_width) * 0.5, 80.0)),
            PopupPosition::Anchored => {
                let placement = config.popup.placement(host_output);
                let free_x = logical_width - panel_width;
                let free_y = logical_height - panel_height;
                let margin_x = placement.margin.resolve(output_width);
                let margin_y = placement.margin.resolve(output_height);
                (
                    match placement.x {
                        AnchorX::Left => margin_x,
                        AnchorX::Center => free_x * 0.5,
                        AnchorX::Right => free_x - margin_x,
                    },
                    match placement.y {
                        AnchorY::Top => margin_y,
                        AnchorY::Center => free_y * 0.5,
                        AnchorY::Bottom => free_y - margin_y,
                    },
                )
            }
        };
        let on_screen = |x: f32, y: f32| {
            (
                x.clamp(12.0, (logical_width - panel_width - 12.0).max(12.0)),
                y.clamp(12.0, (logical_height - panel_height - 12.0).max(12.0)),
            )
        };
        let configured_origin = on_screen(configured_x, configured_y);
        let (offset_x, offset_y) = self
            .popup_offsets
            .get(host_output)
            .copied()
            .unwrap_or_default();
        let (panel_x, panel_y) = on_screen(
            configured_origin.0 + offset_x,
            configured_origin.1 + offset_y,
        );
        Some(PopupLayout {
            outputs,
            panel: Rect {
                x: panel_x,
                y: panel_y,
                width: panel_width,
                height: panel_height,
            },
            configured_origin,
            padding,
            gap,
            canvas_width,
            canvas_height,
        })
    }

    fn draw_popup_layout(
        &mut self,
        pixmap: &mut Pixmap,
        layout: &PopupLayout<'_>,
        target: DrawTarget,
        config: &Config,
        selection: Option<&SelectionVisual>,
        zones: &mut Vec<HitZone>,
    ) {
        let panel = Rect {
            x: layout.panel.x + target.offset.0,
            y: layout.panel.y + target.offset.1,
            width: layout.panel.width,
            height: layout.panel.height,
        };
        self.blit_panel_chrome(
            pixmap,
            panel,
            config,
            target.dst_is_clear,
            target.clear_outside_chrome,
        );
        zones.push(HitZone {
            rect: panel,
            target: HitTarget::Panel,
        });

        for (index, output) in layout.outputs.iter().enumerate() {
            let origin_x =
                panel.x + layout.padding + index as f32 * (layout.canvas_width + layout.gap);
            let origin_y = panel.y + layout.padding;
            if index > 0 {
                fill_rect(
                    pixmap,
                    (origin_x - layout.gap * 0.5).round(),
                    origin_y + 6.0,
                    1.0,
                    (layout.canvas_height - 12.0).max(0.0),
                    config.style.border_soft.get(),
                    self.render_scale,
                );
            }
            self.draw_output_canvas(
                pixmap,
                output,
                Rect {
                    x: origin_x,
                    y: origin_y,
                    width: layout.canvas_width,
                    height: layout.canvas_height,
                },
                config,
                selection,
                zones,
            );
        }
    }

    /// Outputs shown in the popup: every monitor in combined mode, otherwise
    /// just the one hosting the surface.
    fn popup_outputs<'a>(
        &self,
        host_output: &str,
        snapshot: &'a Snapshot,
        config: &Config,
    ) -> Vec<&'a OutputModel> {
        if config.popup.outputs == PopupOutputs::Combined {
            snapshot.outputs.values().collect()
        } else {
            snapshot.outputs.get(host_output).into_iter().collect()
        }
    }

    fn blit_panel_chrome(
        &mut self,
        pixmap: &mut Pixmap,
        panel: Rect,
        config: &Config,
        dst_is_clear: bool,
        clear_outside_chrome: bool,
    ) {
        let scale = self.render_scale;
        let spread = config.style.shadow_spread.max(0.0);
        let offset = config.style.shadow_offset;
        let border_w = config.style.border_width.max(0.0);
        let pad_x = (spread * 0.5 + border_w + 2.0).ceil();
        let pad_top = ((spread * 0.5 - offset).max(0.0) + border_w + 2.0).ceil();
        let pad_bottom = ((spread * 0.5 + offset).max(0.0) + border_w + 2.0).ceil();

        let dst_x0 = ((panel.x - pad_x) * scale).floor() as i32;
        let dst_y0 = ((panel.y - pad_top) * scale).floor() as i32;
        let dst_x1 = ((panel.x + panel.width + pad_x) * scale).ceil() as i32;
        let dst_y1 = ((panel.y + panel.height + pad_bottom) * scale).ceil() as i32;
        if dst_x1 <= dst_x0 || dst_y1 <= dst_y0 {
            if clear_outside_chrome {
                pixmap.data_mut().fill(0);
            }
            return;
        }
        let cache_w = (dst_x1 - dst_x0) as u32;
        let cache_h = (dst_y1 - dst_y0) as u32;
        let local_x = panel.x - (dst_x0 as f32 / scale);
        let local_y = panel.y - (dst_y0 as f32 / scale);

        let border_color = if self.panel_input_active {
            config.style.accent.get()
        } else {
            config.style.border.get()
        };
        let key = PanelChromeKey {
            width_bits: panel.width.to_bits(),
            height_bits: panel.height.to_bits(),
            local_x_bits: local_x.to_bits(),
            local_y_bits: local_y.to_bits(),
            scale_bits: scale.to_bits(),
            cache_w,
            cache_h,
            panel_input_active: self.panel_input_active,
            panel_radius_bits: config.style.panel_radius.to_bits(),
            shadow_offset_bits: offset.to_bits(),
            shadow_spread_bits: config.style.shadow_spread.to_bits(),
            shadow: color_bits(config.style.shadow.get()),
            background_mode: match config.style.background_mode {
                BackgroundMode::Flat => 0,
                BackgroundMode::Linear => 1,
                BackgroundMode::Radial => 2,
            },
            background: color_bits(config.style.background.get()),
            background_end: color_bits(config.style.background_end.get()),
            background_angle_bits: config.style.background_angle.to_bits(),
            border: color_bits(border_color),
            border_width_bits: config.style.border_width.to_bits(),
            panel_bevel: config.style.panel_bevel,
        };

        let hit = self
            .panel_chrome
            .as_ref()
            .is_some_and(|cached| cached.key == key);
        if !hit {
            let mut cached = self
                .panel_chrome
                .take()
                .map(|entry| entry.pixmap)
                .filter(|pm| pm.width() == cache_w && pm.height() == cache_h)
                .or_else(|| Pixmap::new(cache_w, cache_h));
            let Some(mut pm) = cached.take() else {
                if clear_outside_chrome {
                    pixmap.data_mut().fill(0);
                }
                draw_panel_chrome(pixmap, panel, config, self.panel_input_active, scale);
                return;
            };
            pm.data_mut().fill(0);
            draw_panel_chrome(
                &mut pm,
                Rect {
                    x: local_x,
                    y: local_y,
                    width: panel.width,
                    height: panel.height,
                },
                config,
                self.panel_input_active,
                scale,
            );
            self.panel_chrome = Some(CachedPanelChrome { key, pixmap: pm });
        }

        if let Some(cached) = &self.panel_chrome {
            if dst_is_clear {
                copy_pixmap_opaque_dst(
                    pixmap,
                    &cached.pixmap,
                    dst_x0,
                    dst_y0,
                    clear_outside_chrome,
                );
            } else {
                pixmap.draw_pixmap(
                    dst_x0,
                    dst_y0,
                    cached.pixmap.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_panel_chrome_matches_direct_draw_pixel_for_pixel() {
        for mode in [
            BackgroundMode::Flat,
            BackgroundMode::Linear,
            BackgroundMode::Radial,
        ] {
            for active in [false, true] {
                let mut config = Config::default();
                config.style.background_mode = mode;
                config.style.shadow_offset = 3.0;
                config.style.shadow_spread = 6.0;
                let panel = Rect {
                    x: 41.25,
                    y: 29.5,
                    width: 220.5,
                    height: 120.25,
                };
                let scale = 2.0;

                let mut direct = Pixmap::new(640, 400).unwrap();
                draw_panel_chrome(&mut direct, panel, &config, active, scale);

                let mut renderer = Renderer::new();
                renderer.render_scale = scale;
                renderer.panel_input_active = active;

                // First call populates cache; second call exercises cache hit.
                let mut first = Pixmap::new(640, 400).unwrap();
                renderer.blit_panel_chrome(&mut first, panel, &config, true, false);
                let mut second = Pixmap::new(640, 400).unwrap();
                renderer.blit_panel_chrome(&mut second, panel, &config, true, false);

                assert_eq!(first.data(), direct.data(), "mode={mode:?} active={active}");
                assert_eq!(
                    second.data(),
                    direct.data(),
                    "mode={mode:?} active={active}"
                );
            }
        }
    }

    #[test]
    fn popup_damage_covers_thick_border_when_shadow_is_zero() {
        let mut config = Config::default();
        config.style.shadow_spread = 0.0;
        config.style.shadow_offset = 0.0;
        config.style.border_width = 16.0;
        let panel = Rect {
            x: 100.0,
            y: 100.0,
            width: 200.0,
            height: 120.0,
        };

        let mut pixmap = Pixmap::new(400, 320).unwrap();
        let mut renderer = Renderer::new();
        renderer.render_scale = 1.0;
        renderer.blit_panel_chrome(&mut pixmap, panel, &config, true, false);

        let damage = popup_damage_rect(panel, &config, 1.0, 1.0, 400, 320).unwrap();
        super::super::geometry::clear_damage(&mut pixmap, damage);
        assert!(
            pixmap.data().iter().all(|&b| b == 0),
            "popup_damage_rect must cover thick border_width without leaving trails"
        );
    }
}
