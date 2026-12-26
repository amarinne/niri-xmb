use super::Renderer;
use super::geometry::Rect;
use super::hit::{HitTarget, HitZone};
use super::icon::IconVisual;
use crate::config::{BarConfig, Config, Edge};
use crate::draw::{
    RoundedRect, composite_pixmap_over, fill_circle, fill_rounded_rect, stroke_rounded_rect,
};
use crate::model::{OutputModel, WorkspaceModel};
use tiny_skia::{Color, Pixmap};

const BAR_CAPSULE_CACHE_LIMIT: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct BarCapsuleKey {
    width_bits: u32,
    height_bits: u32,
    local_x_bits: u32,
    local_y_bits: u32,
    scale_bits: u32,
    cache_w: u32,
    cache_h: u32,
    radius_bits: u32,
    show_capsule: bool,
    fill: [u32; 4],
    stroke: [u32; 4],
    stroke_width_bits: u32,
    dot: Option<[u32; 4]>,
}

fn color_bits(color: Color) -> [u32; 4] {
    [
        color.red().to_bits(),
        color.green().to_bits(),
        color.blue().to_bits(),
        color.alpha().to_bits(),
    ]
}

fn format_u8_label(value: u8, buf: &mut [u8; 3]) -> &str {
    let mut n = value;
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10);
        n /= 10;
        if n == 0 {
            break;
        }
    }
    // SAFETY: `buf[i..]` contains only ASCII digits `'0'..='9'`.
    unsafe { std::str::from_utf8_unchecked(&buf[i..]) }
}

impl Renderer {
    pub(super) fn render_bar(
        &mut self,
        pixmap: &mut Pixmap,
        output: &OutputModel,
        bar: &BarConfig,
        config: &Config,
        zones: &mut Vec<HitZone>,
    ) -> Option<Rect> {
        let horizontal = matches!(bar.edge, Edge::Top | Edge::Bottom);
        let logical_width = pixmap.width() as f32 / self.render_scale;
        let logical_height = pixmap.height() as f32 / self.render_scale;
        let length = if horizontal {
            logical_width
        } else {
            logical_height
        };
        let cross = if horizontal {
            logical_height
        } else {
            logical_width
        };
        let gap = config.style.gap;
        let icon_size = config
            .style
            .icon_size
            .min(22)
            .min((cross - 10.0).max(12.0) as u32);
        let label_font = 10.0;
        let workspaces = output
            .workspaces
            .iter()
            .filter(|workspace| {
                !bar.hide_empty_workspaces
                    || workspace.active
                    || workspace.focused
                    || workspace.urgent
                    || workspace.windows().next().is_some()
            })
            .collect::<Vec<_>>();
        if workspaces.is_empty() {
            return None;
        }
        let mut cell_metrics: Vec<(f32, f32)> = Vec::with_capacity(workspaces.len());
        let mut content_length = 0.0f32;
        for (idx, workspace) in workspaces.iter().enumerate() {
            let mut label_buf = [0u8; 3];
            let label_text_w = if bar.show_workspace_labels {
                let label = format_u8_label(workspace.index, &mut label_buf);
                self.text_mut().measure(label, label_font)
            } else {
                0.0
            };
            let label_width = if bar.show_workspace_labels {
                label_text_w + 7.0
            } else {
                0.0
            };
            let icon_count = workspace.windows().count();
            let icons_width = if icon_count == 0 {
                0.0
            } else {
                icon_count as f32 * icon_size as f32 + icon_count.saturating_sub(1) as f32 * 4.0
            };
            let cell_length =
                (12.0 + label_width + icons_width).max(if bar.show_workspace_labels {
                    30.0
                } else {
                    26.0
                });
            if idx > 0 {
                content_length += gap;
            }
            content_length += cell_length;
            cell_metrics.push((cell_length, label_text_w));
        }
        let mut main = ((length - content_length) * 0.5).max(0.0);
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;

        for (index, workspace) in workspaces.into_iter().enumerate() {
            let (raw_cell_length, label_text_w) = cell_metrics[index];
            let cell_length = raw_cell_length.min((length - main).max(24.0));
            let cell_cross = (icon_size as f32 + 8.0).min(cross - 2.0).max(20.0);
            let rect = if horizontal {
                Rect {
                    x: main,
                    y: (cross - cell_cross) * 0.5,
                    width: cell_length,
                    height: cell_cross,
                }
            } else {
                Rect {
                    x: (cross - cell_cross) * 0.5,
                    y: main,
                    width: cell_cross,
                    height: cell_length,
                }
            };
            min_x = min_x.min(rect.x);
            min_y = min_y.min(rect.y);
            max_x = max_x.max(rect.x + rect.width);
            max_y = max_y.max(rect.y + rect.height);
            self.draw_bar_workspace_background(pixmap, rect, workspace, bar, config);
            zones.push(HitZone {
                rect,
                target: HitTarget::Workspace {
                    workspace_id: workspace.id,
                },
            });

            let label_width = if bar.show_workspace_labels {
                label_text_w + 7.0
            } else {
                0.0
            };
            let icon_start = 6.0 + label_width;
            for (window_index, window) in workspace.windows().enumerate() {
                let offset = icon_start + window_index as f32 * (icon_size as f32 + 4.0);
                let icon_rect = if horizontal {
                    Rect {
                        x: rect.x + offset,
                        y: rect.y + (rect.height - icon_size as f32) * 0.5,
                        width: icon_size as f32,
                        height: icon_size as f32,
                    }
                } else {
                    Rect {
                        x: rect.x + (rect.width - icon_size as f32) * 0.5,
                        y: rect.y + offset,
                        width: icon_size as f32,
                        height: icon_size as f32,
                    }
                };
                self.draw_window_icon(
                    pixmap,
                    icon_rect,
                    window,
                    config,
                    IconVisual {
                        emphasis: 0.0,
                        selected: false,
                        hover_outline: false,
                        alpha: 1.0,
                    },
                );
                zones.push(HitZone {
                    rect: icon_rect,
                    target: HitTarget::Window {
                        workspace_id: workspace.id,
                        window_id: window.id,
                        rect: icon_rect,
                        canvas: None,
                    },
                });
            }

            if bar.show_workspace_labels {
                let mut label_buf = [0u8; 3];
                let label = format_u8_label(workspace.index, &mut label_buf);
                let color = if workspace.active || workspace.focused {
                    config.style.text.get()
                } else {
                    config.style.muted.get()
                };
                let (label_x, label_y) = if horizontal {
                    (rect.x + 6.0, rect.y + (rect.height - label_font) * 0.5)
                } else {
                    (rect.x + (rect.width - label_text_w) * 0.5, rect.y + 6.0)
                };
                let scale = self.render_scale;
                self.text_mut().draw(
                    pixmap,
                    label,
                    label_x * scale,
                    label_y * scale,
                    label_font * scale,
                    color,
                );
            }
            main += cell_length + gap;
        }
        (max_x > min_x && max_y > min_y).then_some(Rect {
            x: min_x,
            y: min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        })
    }

    fn draw_bar_workspace_background(
        &mut self,
        pixmap: &mut Pixmap,
        rect: Rect,
        workspace: &WorkspaceModel,
        bar: &BarConfig,
        config: &Config,
    ) {
        let hovered = self.workspace_hovered(workspace.id);
        let urgent = workspace.wants_attention();
        let show_dot =
            bar.show_active_indicator && (workspace.active || workspace.focused || urgent);
        if !bar.show_capsule && !show_dot {
            return;
        }
        let scale = self.render_scale;
        let fill_color = if workspace.active || workspace.focused || hovered {
            config.style.surface_hover.get()
        } else {
            config.style.surface.get()
        };
        let stroke_color = if urgent {
            config.style.urgent.get()
        } else if workspace.active || workspace.focused {
            config.style.selection_border.get()
        } else {
            config.style.border_soft.get()
        };
        let stroke_width = if workspace.active || workspace.focused {
            1.25
        } else {
            config.style.border_width
        };
        let dot_color = show_dot.then(|| {
            if urgent {
                config.style.urgent.get()
            } else {
                config.style.accent.get()
            }
        });
        let pad = (stroke_width.max(0.0) + 3.0).ceil();
        let dst_x0 = ((rect.x - pad) * scale).floor() as i32;
        let dst_y0 = ((rect.y - pad) * scale).floor() as i32;
        let dst_x1 = ((rect.x + rect.width + pad) * scale).ceil() as i32;
        let dst_y1 = ((rect.y + rect.height + pad) * scale).ceil() as i32;
        if dst_x1 <= dst_x0 || dst_y1 <= dst_y0 {
            return;
        }
        let cache_w = (dst_x1 - dst_x0) as u32;
        let cache_h = (dst_y1 - dst_y0) as u32;
        let local_x = rect.x - (dst_x0 as f32 / scale);
        let local_y = rect.y - (dst_y0 as f32 / scale);
        let key = BarCapsuleKey {
            width_bits: rect.width.to_bits(),
            height_bits: rect.height.to_bits(),
            local_x_bits: local_x.to_bits(),
            local_y_bits: local_y.to_bits(),
            scale_bits: scale.to_bits(),
            cache_w,
            cache_h,
            radius_bits: config.style.radius.to_bits(),
            show_capsule: bar.show_capsule,
            fill: color_bits(fill_color),
            stroke: color_bits(stroke_color),
            stroke_width_bits: stroke_width.to_bits(),
            dot: dot_color.map(color_bits),
        };
        if !self.bar_capsules.contains_key(&key) {
            if self.bar_capsules.len() >= BAR_CAPSULE_CACHE_LIMIT {
                self.bar_capsules.clear();
            }
            if let Some(mut sprite) = Pixmap::new(cache_w, cache_h) {
                if bar.show_capsule {
                    fill_rounded_rect(
                        &mut sprite,
                        RoundedRect::new(
                            local_x,
                            local_y,
                            rect.width,
                            rect.height,
                            config.style.radius,
                        ),
                        fill_color,
                        scale,
                    );
                    stroke_rounded_rect(
                        &mut sprite,
                        RoundedRect::new(
                            local_x + 0.5,
                            local_y + 0.5,
                            rect.width - 1.0,
                            rect.height - 1.0,
                            config.style.radius,
                        ),
                        stroke_color,
                        stroke_width,
                        scale,
                    );
                }
                if let Some(dot) = dot_color {
                    let diameter = 4.0;
                    fill_circle(
                        &mut sprite,
                        local_x + rect.width * 0.5,
                        local_y + rect.height - 2.5,
                        diameter * 0.5,
                        dot,
                        scale,
                    );
                }
                self.bar_capsules.insert(key, sprite);
            }
        }
        if let Some(sprite) = self.bar_capsules.get(&key) {
            composite_pixmap_over(pixmap, sprite, dst_x0, dst_y0);
        }
    }
}
