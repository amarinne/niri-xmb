use super::Renderer;
use super::geometry::{Rect, clear_damage, copy_damage, damage_for_rect};
use super::hit::{HitTarget, HitZone, SelectionVisual};
use super::label::truncate_label_to_width;
use crate::anim::lerp;
use crate::config::{AnchorX, AnchorY, BackgroundMode, Config, PopupOutputs, PopupPosition};
use crate::draw::{
    RoundedFill, RoundedRect, fill_rect, fill_rounded_fill, fill_rounded_rect, stroke_rounded_rect,
};
use crate::model::{OutputModel, Snapshot};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

/// Panel background: soft drop shadow, vertical gradient body, hairline edge.
fn draw_panel_chrome(
    pixmap: &mut Pixmap,
    panel: Rect,
    config: &Config,
    panel_input_active: bool,
    scale: f32,
    glass: Option<&Pixmap>,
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
        panel.x - spread * 0.5,
        panel.y + offset - spread * 0.5,
        panel.width + spread,
        panel.height + spread,
        radius + spread,
        outer,
        scale,
    );
    fill_rounded_rect(
        pixmap,
        panel.x,
        panel.y + offset,
        panel.width,
        panel.height,
        radius,
        shadow,
        scale,
    );
    if let Some(tile) = glass {
        // The tile is built at a bounded internal resolution; map it onto the
        // panel's device rect. Nearest-neighbour is cheap and the blur hides
        // the pixel edges.
        let (px, py) = (panel.x * scale, panel.y * scale);
        let pw = (panel.width * scale).max(1.0);
        let ph = (panel.height * scale).max(1.0);
        let sx = pw / tile.width().max(1) as f32;
        let sy = ph / tile.height().max(1) as f32;
        let shader = tiny_skia::Pattern::new(
            tile.as_ref(),
            tiny_skia::SpreadMode::Pad,
            FilterQuality::Nearest,
            1.0,
            Transform::from_row(sx, 0.0, 0.0, sy, px, py),
        );
        if let Some(rect) = tiny_skia::Rect::from_xywh(px, py, pw, ph) {
            pixmap.fill_rect(
                rect,
                &tiny_skia::Paint {
                    shader,
                    anti_alias: false,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
    } else {
        match config.style.background_mode {
            BackgroundMode::Flat => fill_rounded_fill(
                pixmap,
                RoundedRect {
                    x: panel.x,
                    y: panel.y,
                    w: panel.width,
                    h: panel.height,
                    r: radius,
                },
                RoundedFill::Flat(config.style.background.get()),
                scale,
            ),
            BackgroundMode::Linear => fill_rounded_fill(
                pixmap,
                RoundedRect {
                    x: panel.x,
                    y: panel.y,
                    w: panel.width,
                    h: panel.height,
                    r: radius,
                },
                RoundedFill::Linear {
                    start: config.style.background.get(),
                    end: config.style.background_end.get(),
                    angle: config.style.background_angle,
                },
                scale,
            ),
            BackgroundMode::Radial => fill_rounded_fill(
                pixmap,
                RoundedRect {
                    x: panel.x,
                    y: panel.y,
                    w: panel.width,
                    h: panel.height,
                    r: radius,
                },
                RoundedFill::Radial {
                    start: config.style.background.get(),
                    end: config.style.background_end.get(),
                },
                scale,
            ),
        }
    }
    stroke_rounded_rect(
        pixmap,
        panel.x + 0.5,
        panel.y + 0.5,
        panel.width - 1.0,
        panel.height - 1.0,
        radius,
        if panel_input_active {
            config.style.accent.get()
        } else {
            config.style.border.get()
        },
        config.style.border_width,
        scale,
    );
}

impl Renderer {
    /// Draw the popup, applying the open/close transition.
    ///
    /// While the transition is running the panel is composed through an
    /// offscreen layer so it can be scaled and faded as a whole; once it has
    /// settled it is drawn straight into the surface.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_popup_layer(
        &mut self,
        pixmap: &mut Pixmap,
        layer: &mut Option<Pixmap>,
        host_output: &str,
        snapshot: &Snapshot,
        config: &Config,
        selection: Option<&SelectionVisual>,
        progress: f32,
        zones: &mut Vec<HitZone>,
    ) -> Option<Rect> {
        if progress >= 0.996 {
            return self.render_popup(pixmap, host_output, snapshot, config, selection, zones);
        }
        // Draw once into the reusable surface canvas, then copy only the
        // panel-sized region into the animation layer. Scaling a full-monitor
        // transparent pixmap was the dominant opening-frame cost.
        let panel = self.render_popup(pixmap, host_output, snapshot, config, selection, zones)?;
        let padding = config.style.shadow_spread + config.style.shadow_offset.abs() + 4.0;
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
        copy_damage(pixmap, &mut animation_layer, damage);
        clear_damage(pixmap, damage);
        // Grow into place from slightly small, pivoting on the panel centre.
        let scale = lerp(config.animation.open_scale, 1.0, progress);
        let pivot_x = panel.x + panel.width * 0.5;
        let pivot_y = panel.y + panel.height * 0.5;
        let transform = Transform::from_translate(pivot_x, pivot_y)
            .pre_scale(scale, scale)
            .pre_translate(-pivot_x, -pivot_y);
        let paint = PixmapPaint {
            opacity: progress.clamp(0.0, 1.0),
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        pixmap.draw_pixmap(
            damage.x as i32,
            damage.y as i32,
            animation_layer.as_ref(),
            &paint,
            transform,
            None,
        );
        *layer = Some(animation_layer);
        Some(panel)
    }

    /// Lay out one canvas per output, side by side, and return the panel rect.
    pub(super) fn render_popup(
        &mut self,
        pixmap: &mut Pixmap,
        host_output: &str,
        snapshot: &Snapshot,
        config: &Config,
        selection: Option<&SelectionVisual>,
        zones: &mut Vec<HitZone>,
    ) -> Option<Rect> {
        let outputs = self.popup_outputs(host_output, snapshot, config);
        if outputs.is_empty() {
            return None;
        }

        let padding = config.style.panel_padding;
        let gap = config.style.canvas_gap;
        let count = outputs.len() as f32;
        let logical_width = pixmap.width() as f32 / self.render_scale;
        let logical_height = pixmap.height() as f32 / self.render_scale;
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
        let output_canvas_height_limit = logical_height - 64.0;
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

        let (mut panel_x, mut panel_y) = match config.popup.position {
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
        panel_x = panel_x.clamp(12.0, (logical_width - panel_width - 12.0).max(12.0));
        panel_y = panel_y.clamp(12.0, (logical_height - panel_height - 12.0).max(12.0));
        if let Some((offset_x, offset_y)) = self.popup_offsets.get(host_output).copied() {
            panel_x =
                (panel_x + offset_x).clamp(12.0, (logical_width - panel_width - 12.0).max(12.0));
            panel_y =
                (panel_y + offset_y).clamp(12.0, (logical_height - panel_height - 12.0).max(12.0));
        }
        let panel = Rect {
            x: panel_x,
            y: panel_y,
            width: panel_width,
            height: panel_height,
        };

        let backdrop = self.backdrops.get(host_output);
        let material = self.glass.entry(host_output.to_owned()).or_default();
        let tile = if config.style.glass_enabled {
            material.render(panel, self.render_scale, &config.style, backdrop)
        } else {
            None
        };
        draw_panel_chrome(
            pixmap,
            panel,
            config,
            self.panel_input_active,
            self.render_scale,
            tile,
        );
        self.glass_ink = config
            .style
            .glass_enabled
            .then(|| [material.ink(false), material.ink(true)]);
        zones.push(HitZone {
            rect: panel,
            target: HitTarget::Panel,
        });

        for (index, output) in outputs.iter().enumerate() {
            let origin_x = panel_x + padding + index as f32 * (canvas_width + gap);
            let origin_y = panel_y + padding;
            if index > 0 {
                fill_rect(
                    pixmap,
                    (origin_x - gap * 0.5).round(),
                    origin_y + 6.0,
                    1.0,
                    (canvas_height - 12.0).max(0.0),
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
                    width: canvas_width,
                    height: canvas_height,
                },
                config,
                selection,
                zones,
            );
            if config.popup.show_labels {
                // Overlay the name in the canvas corner instead of reserving a
                // header row, so toggling labels never shifts the content.
                let size = config.style.label_font_size;
                let label = truncate_label_to_width(
                    &mut self.text,
                    &output.name,
                    (canvas_width - 12.0).max(0.0),
                    size,
                );
                self.text.draw(
                    pixmap,
                    &label,
                    (origin_x + 6.0) * self.render_scale,
                    (origin_y + 4.0) * self.render_scale,
                    size * self.render_scale,
                    self.secondary_ink(config.style.muted),
                );
            }
        }
        Some(panel)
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
}
