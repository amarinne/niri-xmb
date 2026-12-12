use super::Renderer;
use super::geometry::Rect;
use crate::anim::lerp;
use crate::config::{Config, UrgentIndicator};
use crate::draw::{
    IconBitmap, RoundedRect, blit_icon_alpha, fill_circle, fill_radial_glow, fill_rounded_rect,
    stroke_rounded_rect,
};
use crate::model::{OutputModel, WindowModel, WorkspaceModel};
use tiny_skia::Pixmap;

/// Icon sizing derived from the style config, shared by every popup layout.
#[derive(Debug, Clone, Copy)]
pub(super) struct IconMetrics {
    /// Size of an unselected icon.
    pub(super) base: f32,
    /// Size of the selected icon; emphasis by scale replaces the selection box.
    pub(super) focused: f32,
    /// Horizontal advance between windows in a workspace.
    pub(super) column_step: f32,
    /// Vertical advance between windows joined into one Niri column.
    pub(super) stack_step: f32,
    /// Empty space kept between workspace bands.
    pub(super) workspace_gap: f32,
}

impl IconMetrics {
    pub(super) fn new(config: &Config) -> Self {
        let base = config.style.icon_size.max(16) as f32;
        let focused = (config.style.icon_size_focused as f32).max(base);
        Self {
            base,
            focused,
            column_step: focused + config.style.column_gap,
            stack_step: base + config.style.stack_gap,
            workspace_gap: config.style.row_gap,
        }
    }

    pub(super) fn workspace_step(&self, output: &OutputModel) -> f32 {
        let max_stack = output
            .workspaces
            .iter()
            .map(WorkspaceModel::max_stack)
            .max()
            .unwrap_or(1) as f32;
        self.focused + self.stack_step * (max_stack - 1.0) + self.workspace_gap
    }
}

impl Renderer {
    /// Disc and dashed circular outline behind a floating window icon so it
    /// stands out from tiled windows across dark and light themes.
    pub(super) fn draw_floating_backing(
        &mut self,
        pixmap: &mut Pixmap,
        rect: Rect,
        config: &Config,
        alpha: f32,
    ) {
        let alpha = alpha.clamp(0.0, 1.0);
        let cx = rect.x + rect.width * 0.5;
        let cy = rect.y + rect.height * 0.5;
        let radius = rect.width * 0.56;
        let mut color = config.style.floating_backing.get();
        color.set_alpha(color.alpha() * alpha);
        fill_circle(pixmap, cx, cy, radius, color, self.render_scale);

        let bg = config.style.background.get();
        let ring_base = floating_ring_color(config);
        let ring_alpha = if relative_luminance(bg) > 0.5 {
            0.72
        } else {
            0.78
        };
        let mut ring = ring_base;
        ring.set_alpha(ring.alpha() * ring_alpha * alpha);
        stroke_dashed_circle(pixmap, cx, cy, radius, ring, 1.25, self.render_scale);
    }

    /// Draw an app icon at `rect`, dimmed to `alpha`.
    ///
    /// Selection is conveyed by the fixed focal position, scale, and opacity.
    pub(super) fn draw_window_icon(
        &mut self,
        pixmap: &mut Pixmap,
        rect: Rect,
        window: &WindowModel,
        config: &Config,
        emphasis: f32,
        alpha: f32,
    ) {
        // Focus has no halo: position, scale, and opacity show selection.
        // Urgency has a separate configurable indicator.
        let emphasis = emphasis.clamp(0.0, 1.0);
        let urgent_badge = window.urgent && config.style.urgent_indicator == UrgentIndicator::Badge;
        if window.urgent && !urgent_badge {
            self.draw_urgent_indicator(pixmap, rect, config);
        }
        // Emphasis lifts an icon back to full opacity as it eases into focus.
        let alpha = lerp(alpha.clamp(0.0, 1.0), 1.0, emphasis);
        if let Some((width, height, pixels)) = self.icons.get(&window.app_id) {
            let icon_size = rect.width.min(rect.height).round() * self.render_scale;
            blit_icon_alpha(
                pixmap,
                (rect.x * self.render_scale).round() as i32,
                (rect.y * self.render_scale).round() as i32,
                icon_size.round() as u32,
                IconBitmap {
                    rgba: pixels,
                    width: *width,
                    height: *height,
                },
                alpha,
            );
        } else {
            let corner = rect.width * 0.22;
            let plate_rect = RoundedRect::new(rect.x, rect.y, rect.width, rect.height, corner);
            if relative_luminance(config.style.background.get()) > 0.5 {
                let mut plate = config.style.text.get();
                plate.set_alpha(plate.alpha() * 0.09 * alpha);
                fill_rounded_rect(pixmap, plate_rect, plate, self.render_scale);

                let mut outline = config.style.text.get();
                outline.set_alpha(outline.alpha() * 0.22 * alpha);
                stroke_rounded_rect(
                    pixmap,
                    RoundedRect::new(
                        rect.x + 0.5,
                        rect.y + 0.5,
                        rect.width - 1.0,
                        rect.height - 1.0,
                        (corner - 0.5).max(0.0),
                    ),
                    outline,
                    1.0,
                    self.render_scale,
                );
            } else {
                let mut plate = config.style.border.get();
                plate.set_alpha(plate.alpha() * alpha);
                fill_rounded_rect(pixmap, plate_rect, plate, self.render_scale);
            }
            let fallback = window
                .app_id
                .chars()
                .find(|character| character.is_alphanumeric())
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            let mut text_color = config.style.text.get();
            text_color.set_alpha(text_color.alpha() * alpha);
            let font_size = rect.height * 0.55;
            let scale = self.render_scale;
            let text = self.text_mut();
            let text_width = text.measure(&fallback, font_size);
            text.draw(
                pixmap,
                &fallback,
                (rect.x + (rect.width - text_width) * 0.5) * scale,
                (rect.y + rect.height * 0.2) * scale,
                font_size * scale,
                text_color,
            );
        }
        if urgent_badge {
            self.draw_urgent_indicator(pixmap, rect, config);
        }
    }

    pub(super) fn draw_urgent_indicator(&self, pixmap: &mut Pixmap, rect: Rect, config: &Config) {
        let urgent = config.style.urgent.get();
        match config.style.urgent_indicator {
            UrgentIndicator::None => {}
            UrgentIndicator::Ring => {
                let width = config.style.urgent_ring_width.max(0.0);
                let padding = config.style.urgent_ring_padding.max(0.0);
                if width > 0.0 {
                    stroke_rounded_rect(
                        pixmap,
                        RoundedRect::new(
                            rect.x - padding,
                            rect.y - padding,
                            rect.width + padding * 2.0,
                            rect.height + padding * 2.0,
                            config.style.radius + padding,
                        ),
                        urgent,
                        width,
                        self.render_scale,
                    );
                }
            }
            UrgentIndicator::Glow => {
                let spread = config.style.urgent_glow_spread.max(0.0);
                let alpha = config.style.urgent_glow_alpha.clamp(0.0, 1.0);
                if spread <= 0.0 || alpha <= 0.0 {
                    return;
                }
                let mut color = urgent;
                color.set_alpha(color.alpha() * alpha);
                fill_radial_glow(
                    pixmap,
                    rect.x + rect.width * 0.5,
                    rect.y + rect.height * 0.5,
                    rect.width.max(rect.height) * 0.5 + spread,
                    color,
                    self.render_scale,
                );
            }
            UrgentIndicator::Badge => {
                let radius = config.style.urgent_badge_radius.max(0.0);
                if radius <= 0.0 {
                    return;
                }
                let x = rect.x + rect.width - radius * 0.15;
                let y = rect.y + radius * 0.15;
                let mut backing = config.style.background_end.get();
                backing.set_alpha(backing.alpha().max(0.82));
                fill_circle(pixmap, x, y, radius + 1.25, backing, self.render_scale);
                fill_circle(pixmap, x, y, radius, urgent, self.render_scale);
            }
        }
    }
}

fn relative_luminance(color: tiny_skia::Color) -> f32 {
    fn to_linear(channel: f32) -> f32 {
        let value = channel.clamp(0.0, 1.0);
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * to_linear(color.red())
        + 0.7152 * to_linear(color.green())
        + 0.0722 * to_linear(color.blue())
}

fn contrast_ratio(a: tiny_skia::Color, b: tiny_skia::Color) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn floating_ring_color(config: &Config) -> tiny_skia::Color {
    let bg = config.style.background.get();
    let accent = config.style.accent.get();
    if contrast_ratio(accent, bg) >= 3.5 {
        accent
    } else {
        config.style.text.get()
    }
}

fn stroke_dashed_circle(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    color: tiny_skia::Color,
    width: f32,
    scale: f32,
) {
    if !radius.is_finite()
        || !width.is_finite()
        || radius <= 0.0
        || width <= 0.0
        || color.alpha() <= 0.0
    {
        return;
    }
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_circle(cx, cy, radius);
    let Some(path) = pb.finish() else {
        return;
    };
    let segments = if radius < 12.0 { 8.0 } else { 12.0 };
    let period = (std::f32::consts::TAU * radius / segments).max(4.0);
    let dash = (period * 0.46).max(1.0);
    let gap = (period - dash).max(1.5);
    let mut paint = tiny_skia::Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let stroke = tiny_skia::Stroke {
        width,
        line_cap: tiny_skia::LineCap::Round,
        dash: tiny_skia::StrokeDash::new(vec![dash, gap], 0.0),
        ..tiny_skia::Stroke::default()
    };
    pixmap.stroke_path(
        &path,
        &paint,
        &stroke,
        tiny_skia::Transform::from_scale(scale, scale),
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::StyleColor;

    #[test]
    fn floating_backing_draws_contrast_ring_and_preserves_backing_fill() {
        let mut renderer = Renderer::new();
        let rect = Rect {
            x: 24.0,
            y: 24.0,
            width: 32.0,
            height: 32.0,
        };

        // Dark default theme: ring uses high-contrast accent and fill reflects floating_backing.
        let dark = Config::default();
        let mut dark_perturbed = dark.clone();
        dark_perturbed.style.floating_backing = StyleColor::parse("#ffff00aa").unwrap();

        let mut pm_a = Pixmap::new(80, 80).unwrap();
        renderer.draw_floating_backing(&mut pm_a, rect, &dark, 1.0);
        let mut pm_b = Pixmap::new(80, 80).unwrap();
        renderer.draw_floating_backing(&mut pm_b, rect, &dark_perturbed, 1.0);
        assert_ne!(
            pm_a.data(),
            pm_b.data(),
            "floating_backing fill must remain visible"
        );

        // Light theme with low-contrast accent falls back to high-contrast text color.
        let mut light = Config::default();
        light.style.background = StyleColor::parse("#f2f6f8fa").unwrap();
        light.style.accent = StyleColor::parse("#ffe8eef2").unwrap();
        light.style.text = StyleColor::parse("#ff1c1c1e").unwrap();
        light.style.floating_backing = StyleColor::parse("#00ffffff").unwrap();
        assert!(contrast_ratio(floating_ring_color(&light), light.style.background.get()) >= 4.5);

        let mut pm_light = Pixmap::new(80, 80).unwrap();
        renderer.draw_floating_backing(&mut pm_light, rect, &light, 1.0);
        assert!(
            pm_light.data().iter().any(|&b| b != 0),
            "dashed ring must remain visible even when floating_backing is transparent"
        );
    }
}
