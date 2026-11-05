use super::PopupFrame;
use super::Renderer;
use super::geometry::{Rect, clear_damage, copy_damage, damage_for_rect};
use super::hit::{HitTarget, HitZone, SelectionVisual};
use super::label::truncate_label_to_width;
use crate::anim::lerp;
use crate::config::{AnchorX, AnchorY, BackgroundMode, Config, PopupOutputs, PopupPosition};
use crate::draw::{
    RoundedFill, RoundedRect, fill_rect, fill_rounded_fill, fill_rounded_rect, stroke_rounded_rect,
};
use crate::glass_memory;
use crate::model::{OutputModel, Snapshot};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

/// How the panel body is painted behind content.
pub(super) enum PanelPaint<'a> {
    /// Theme background: flat, linear, or radial.
    Opaque,
    /// Captured and CPU-blurred backdrop tile.
    ClientGlass(&'a Pixmap),
    /// Compositor blur: only a translucent tint, or the opaque material when
    /// the compositor did not advertise the blur capability.
    CompositorGlass { light_ink: bool, blur: bool },
}

/// Tint colour for the compositor backend.
///
/// The tint keeps the theme hue but pushes it toward smoke or frost so text
/// keeps contrast over any desktop. `glass_light_tint` / `glass_dark_tint`
/// scale the density, matching the client material's presets.
fn compositor_tint(style: &crate::config::StyleConfig, light_ink: bool) -> tiny_skia::Color {
    let base = style.background.get();
    let tint = if light_ink {
        style.glass_dark_tint
    } else {
        style.glass_light_tint
    };
    let (red, green, blue) = if light_ink {
        (base.red() * 0.45, base.green() * 0.45, base.blue() * 0.45)
    } else {
        (
            0.55 + 0.45 * base.red(),
            0.55 + 0.45 * base.green(),
            0.55 + 0.45 * base.blue(),
        )
    };
    let alpha = (if light_ink { 0.30 } else { 0.35 }) * tint.clamp(0.0, 1.5);
    tiny_skia::Color::from_rgba(red, green, blue, alpha.clamp(0.0, 0.70))
        .unwrap_or_else(|| tiny_skia::Color::from_rgba8(0, 0, 0, 0))
}

/// Panel background: soft drop shadow, body, hairline edge.
fn draw_panel_chrome(
    pixmap: &mut Pixmap,
    panel: Rect,
    config: &Config,
    panel_input_active: bool,
    scale: f32,
    paint: PanelPaint<'_>,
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
    match paint {
        PanelPaint::ClientGlass(tile) => {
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
        }
        PanelPaint::CompositorGlass {
            light_ink,
            blur: true,
        } => {
            fill_rounded_fill(
                pixmap,
                RoundedRect {
                    x: panel.x,
                    y: panel.y,
                    w: panel.width,
                    h: panel.height,
                    r: radius,
                },
                RoundedFill::Flat(compositor_tint(&config.style, light_ink)),
                scale,
            );
            // Soft inner highlight: a thin ring just inside the rim.
            stroke_rounded_rect(
                pixmap,
                panel.x + 2.0,
                panel.y + 2.0,
                (panel.width - 4.0).max(1.0),
                (panel.height - 4.0).max(1.0),
                (radius - 2.0).max(0.0),
                tiny_skia::Color::from_rgba(1.0, 1.0, 1.0, 0.10).expect("built-in colour"),
                1.0,
                scale,
            );
        }
        PanelPaint::CompositorGlass { blur: false, .. } | PanelPaint::Opaque => {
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

/// Shadow margin around the panel: the same padding the animation layer and
/// damage use, so the panel-sized surface never clips its own shadow.
pub fn popup_shadow_margin(style: &crate::config::StyleConfig) -> f32 {
    style.shadow_spread + style.shadow_offset.abs() + 4.0
}

/// Logical rect of the panel-sized visual surface, clamped to the output.
pub fn popup_visual_rect(
    panel: Rect,
    style: &crate::config::StyleConfig,
    output_width: f32,
    output_height: f32,
) -> Rect {
    let padding = popup_shadow_margin(style);
    let output_width = output_width.max(1.0);
    let output_height = output_height.max(1.0);
    let left = (panel.x - padding).floor().clamp(0.0, output_width);
    let top = (panel.y - padding).floor().clamp(0.0, output_height);
    let right = (panel.x + panel.width + padding)
        .ceil()
        .clamp(left + 1.0, output_width);
    let bottom = (panel.y + panel.height + padding)
        .ceil()
        .clamp(top + 1.0, output_height);
    Rect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

/// Panel geometry in output logical coordinates, shared by the daemon layout
/// and the offline renderer.
pub(crate) struct PopupLayout {
    pub panel: Rect,
    pub canvas_width: f32,
    pub canvas_height: f32,
    pub padding: f32,
    pub gap: f32,
}

pub(crate) fn popup_layout(
    host_output: &str,
    output_width: f32,
    output_height: f32,
    count: usize,
    config: &Config,
    cursor: Option<(f32, f32)>,
    offset: Option<(f32, f32)>,
) -> PopupLayout {
    let padding = config.style.panel_padding;
    let gap = config.style.canvas_gap;
    let count = count.max(1) as f32;
    let logical_width = output_width.max(1.0);
    let logical_height = output_height.max(1.0);
    let output_canvas_width_limit = ((logical_width - 64.0) / count).max(1.0);
    let output_canvas_height_limit = logical_height - 64.0;
    // A configured canvas can be larger than the panel maximum. Fit the
    // canvas inside the final panel so its focal point stays centred and
    // content never extends beyond the panel chrome.
    let max_panel_width = config
        .popup
        .width
        .resolve(logical_width)
        .min(logical_width - 24.0)
        .max(1.0);
    let max_panel_height = config
        .popup
        .height
        .resolve(logical_height)
        .min(logical_height - 24.0)
        .max(1.0);
    let canvas_width_limit =
        ((max_panel_width - padding * 2.0 - gap * (count - 1.0)) / count).max(1.0);
    let canvas_height_limit = (max_panel_height - padding * 2.0).max(1.0);
    let canvas_width = config
        .popup
        .canvas_width
        .resolve(logical_width)
        .max(120.0)
        .min(output_canvas_width_limit)
        .min(canvas_width_limit);
    let canvas_height = config
        .popup
        .canvas_height
        .resolve(logical_height)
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
            config.popup.fixed_x.resolve(logical_width),
            config.popup.fixed_y.resolve(logical_height),
        ),
        PopupPosition::Cursor => cursor
            .map(|(x, y)| (x - panel_width * 0.5, y + 18.0))
            .unwrap_or(((logical_width - panel_width) * 0.5, 80.0)),
        PopupPosition::Anchored => {
            let placed = config.popup.placement(host_output);
            let free_x = logical_width - panel_width;
            let free_y = logical_height - panel_height;
            let margin_x = placed.margin.resolve(logical_width);
            let margin_y = placed.margin.resolve(logical_height);
            (
                match placed.x {
                    AnchorX::Left => margin_x,
                    AnchorX::Center => free_x * 0.5,
                    AnchorX::Right => free_x - margin_x,
                },
                match placed.y {
                    AnchorY::Top => margin_y,
                    AnchorY::Center => free_y * 0.5,
                    AnchorY::Bottom => free_y - margin_y,
                },
            )
        }
    };
    panel_x = panel_x.clamp(12.0, (logical_width - panel_width - 12.0).max(12.0));
    panel_y = panel_y.clamp(12.0, (logical_height - panel_height - 12.0).max(12.0));
    if let Some((offset_x, offset_y)) = offset {
        panel_x = (panel_x + offset_x).clamp(12.0, (logical_width - panel_width - 12.0).max(12.0));
        panel_y =
            (panel_y + offset_y).clamp(12.0, (logical_height - panel_height - 12.0).max(12.0));
    }
    PopupLayout {
        panel: Rect {
            x: panel_x,
            y: panel_y,
            width: panel_width,
            height: panel_height,
        },
        canvas_width,
        canvas_height,
        padding,
        gap,
    }
}

impl Renderer {
    /// Panel and panel-sized visual geometry for one output, in logical output
    /// coordinates. `None` when the host output is not in the snapshot.
    pub fn popup_frame(
        &self,
        host_output: &str,
        snapshot: &Snapshot,
        config: &Config,
    ) -> Option<PopupFrame> {
        let output = snapshot.outputs.get(host_output)?;
        let count = if config.popup.outputs == PopupOutputs::Combined {
            snapshot.outputs.len()
        } else {
            1
        };
        let (width, height) = (output.width as f32, output.height as f32);
        let layout = popup_layout(
            host_output,
            width.max(1.0),
            height.max(1.0),
            count,
            config,
            self.popup_origins.get(host_output).copied(),
            self.popup_offsets.get(host_output).copied(),
        );
        Some(PopupFrame {
            panel: layout.panel,
            visual: popup_visual_rect(layout.panel, &config.style, width.max(1.0), height.max(1.0)),
        })
    }

    /// Draw the popup, applying the open/close transition.
    ///
    /// While the transition is running the panel is composed through an
    /// offscreen layer so it can be scaled and faded as a whole; once it has
    /// settled it is drawn straight into the surface. `view` is the surface
    /// origin in logical output coordinates; `None` renders a full-output
    /// surface, `Some` renders the panel-sized visual surface.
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
        view: Option<(f32, f32)>,
    ) -> Option<Rect> {
        self.popup_view = view;
        if progress >= 0.996 {
            return self.render_popup_at(pixmap, host_output, snapshot, config, selection, zones);
        }
        // Draw once into the reusable surface canvas, then copy only the
        // panel-sized region into the animation layer. Scaling a full-monitor
        // transparent pixmap was the dominant opening-frame cost.
        let panel =
            self.render_popup_at(pixmap, host_output, snapshot, config, selection, zones)?;
        let padding = popup_shadow_margin(&config.style);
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
        self.popup_view = None;
        self.render_popup_at(pixmap, host_output, snapshot, config, selection, zones)
    }

    fn render_popup_at(
        &mut self,
        pixmap: &mut Pixmap,
        host_output: &str,
        snapshot: &Snapshot,
        config: &Config,
        selection: Option<&SelectionVisual>,
        zones: &mut Vec<HitZone>,
    ) -> Option<Rect> {
        let view = self.popup_view;
        let outputs = self.popup_outputs(host_output, snapshot, config);
        if outputs.is_empty() {
            return None;
        }
        let (logical_width, logical_height) = match view {
            Some(_) => {
                let output = snapshot.outputs.get(host_output)?;
                (output.width as f32, output.height as f32)
            }
            None => (
                pixmap.width() as f32 / self.render_scale,
                pixmap.height() as f32 / self.render_scale,
            ),
        };
        let layout = popup_layout(
            host_output,
            logical_width.max(1.0),
            logical_height.max(1.0),
            outputs.len(),
            config,
            self.popup_origins.get(host_output).copied(),
            self.popup_offsets.get(host_output).copied(),
        );
        let (view_x, view_y) = view.unwrap_or((0.0, 0.0));
        let panel = Rect {
            x: layout.panel.x - view_x,
            y: layout.panel.y - view_y,
            width: layout.panel.width,
            height: layout.panel.height,
        };
        let padding = layout.padding;
        let gap = layout.gap;
        let canvas_width = layout.canvas_width;
        let canvas_height = layout.canvas_height;
        let panel_x = panel.x;
        let panel_y = panel.y;

        let compositor = view.is_some() && config.style.compositor_glass();
        let material = self.glass.entry(host_output.to_owned()).or_default();
        if compositor {
            // No captured scene: the remembered theme choice keeps the tint
            // stable across popup sessions.
            let light_ink = glass_memory::compositor_ink(&config.style, material.remembered_ink());
            material.remember_ink(light_ink);
            self.glass_ink = None;
            draw_panel_chrome(
                pixmap,
                panel,
                config,
                self.panel_input_active,
                self.render_scale,
                PanelPaint::CompositorGlass {
                    light_ink,
                    blur: self.compositor_blur,
                },
            );
        } else {
            let backdrop = self.backdrops.get(host_output);
            let tile = if config.style.glass_enabled {
                material.render(panel, self.render_scale, &config.style, backdrop)
            } else {
                None
            };
            let paint = match tile {
                Some(tile) => PanelPaint::ClientGlass(tile),
                None => PanelPaint::Opaque,
            };
            draw_panel_chrome(
                pixmap,
                panel,
                config,
                self.panel_input_active,
                self.render_scale,
                paint,
            );
            self.glass_ink = config
                .style
                .glass_enabled
                .then(|| [material.ink(false), material.ink(true)]);
        }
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
