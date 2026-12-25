use super::Renderer;
use super::geometry::Rect;
use super::hit::{HitTarget, HitZone};
use super::icon::IconVisual;
use crate::config::{BarConfig, Config, Edge};
use crate::draw::{RoundedRect, fill_circle, fill_rounded_rect, stroke_rounded_rect};
use crate::model::{OutputModel, WorkspaceModel};
use tiny_skia::Pixmap;

impl Renderer {
    pub(super) fn render_bar(
        &mut self,
        pixmap: &mut Pixmap,
        output: &OutputModel,
        bar: &BarConfig,
        config: &Config,
        zones: &mut Vec<HitZone>,
    ) {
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
        let cell_lengths = workspaces
            .iter()
            .map(|workspace| {
                let label = workspace.index.to_string();
                let label_width = if bar.show_workspace_labels {
                    self.text_mut().measure(&label, label_font) + 7.0
                } else {
                    0.0
                };
                let icon_count = workspace.windows().count();
                let icons_width = if icon_count == 0 {
                    0.0
                } else {
                    icon_count as f32 * icon_size as f32 + icon_count.saturating_sub(1) as f32 * 4.0
                };
                (12.0 + label_width + icons_width).max(if bar.show_workspace_labels {
                    30.0
                } else {
                    26.0
                })
            })
            .collect::<Vec<_>>();
        let content_length =
            cell_lengths.iter().sum::<f32>() + gap * cell_lengths.len().saturating_sub(1) as f32;
        let mut main = ((length - content_length) * 0.5).max(0.0);

        for (index, workspace) in workspaces.into_iter().enumerate() {
            let cell_length = cell_lengths[index].min((length - main).max(24.0));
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
            self.draw_bar_workspace_background(pixmap, rect, workspace, bar, config);
            zones.push(HitZone {
                rect,
                target: HitTarget::Workspace {
                    workspace_id: workspace.id,
                },
            });

            let windows: Vec<_> = workspace.windows().collect();
            let label = workspace.index.to_string();
            let label_width = if bar.show_workspace_labels {
                self.text_mut().measure(&label, label_font) + 7.0
            } else {
                0.0
            };
            let icon_start = 6.0 + label_width;
            for (window_index, window) in windows.into_iter().enumerate() {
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
                let color = if workspace.active || workspace.focused {
                    config.style.text.get()
                } else {
                    config.style.muted.get()
                };
                let (label_x, label_y) = if horizontal {
                    (rect.x + 6.0, rect.y + (rect.height - label_font) * 0.5)
                } else {
                    (
                        rect.x + (rect.width - self.text_mut().measure(&label, label_font)) * 0.5,
                        rect.y + 6.0,
                    )
                };
                let scale = self.render_scale;
                self.text_mut().draw(
                    pixmap,
                    &label,
                    label_x * scale,
                    label_y * scale,
                    label_font * scale,
                    color,
                );
            }
            main += cell_length + gap;
        }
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
        if bar.show_capsule {
            fill_rounded_rect(
                pixmap,
                RoundedRect::new(rect.x, rect.y, rect.width, rect.height, config.style.radius),
                if workspace.active || workspace.focused || hovered {
                    config.style.surface_hover.get()
                } else {
                    config.style.surface.get()
                },
                self.render_scale,
            );
            stroke_rounded_rect(
                pixmap,
                RoundedRect::new(
                    rect.x + 0.5,
                    rect.y + 0.5,
                    rect.width - 1.0,
                    rect.height - 1.0,
                    config.style.radius,
                ),
                if urgent {
                    config.style.urgent.get()
                } else if workspace.active || workspace.focused {
                    config.style.selection_border.get()
                } else {
                    config.style.border_soft.get()
                },
                if workspace.active || workspace.focused {
                    1.25
                } else {
                    config.style.border_width
                },
                self.render_scale,
            );
        }
        if bar.show_active_indicator && (workspace.active || workspace.focused || urgent) {
            let diameter = 4.0;
            fill_circle(
                pixmap,
                rect.x + rect.width * 0.5,
                rect.y + rect.height - 2.5,
                diameter * 0.5,
                if urgent {
                    config.style.urgent.get()
                } else {
                    config.style.accent.get()
                },
                self.render_scale,
            );
        }
    }
}
