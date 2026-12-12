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
    /// Dark disc behind a floating window icon so it stays readable over the
    /// panel gradient.
    pub(super) fn draw_floating_backing(
        &mut self,
        pixmap: &mut Pixmap,
        rect: Rect,
        config: &Config,
        alpha: f32,
    ) {
        let mut color = config.style.floating_backing.get();
        color.set_alpha(color.alpha() * alpha.clamp(0.0, 1.0));
        fill_circle(
            pixmap,
            rect.x + rect.width * 0.5,
            rect.y + rect.height * 0.5,
            rect.width * 0.56,
            color,
            self.render_scale,
        );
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
