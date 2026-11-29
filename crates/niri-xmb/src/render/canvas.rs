use super::Renderer;
use super::geometry::{Rect, clamp_rect, edge_fade, visible_hit_rect};
use super::hit::{DragVisual, HitTarget, HitZone, SelectionVisual, push_insert_zone};
use super::icon::IconMetrics;
use super::label::{truncate_label, truncate_label_to_width};
use crate::anim::lerp;
use crate::config::Config;
use crate::draw::{RoundedRect, fill_circle, fill_rounded_rect, stroke_rounded_rect};
use crate::model::{OutputModel, WindowModel, WorkspaceModel};
use crate::surface::SurfaceInfo;
use tiny_skia::{Color, Pixmap};

#[derive(Clone, Copy)]
struct CanvasContext<'a> {
    output: &'a OutputModel,
    canvas: Rect,
    config: &'a Config,
    selection: Option<&'a SelectionVisual>,
    metrics: IconMetrics,
}

#[derive(Clone, Copy)]
struct WindowPlacement {
    center_x: f32,
    center_y: f32,
    base_alpha: f32,
    selected_window: Option<u64>,
}

impl Renderer {
    /// Draw one monitor's cross into `canvas`.
    ///
    /// The focal point is fixed at the centre of the canvas: workspaces run
    /// vertically through it and the selected workspace's windows run
    /// horizontally through it. Changing the selection scrolls the content
    /// rather than moving a cursor, so the eye never has to track the
    /// selection across the panel.
    pub(super) fn draw_output_canvas(
        &mut self,
        pixmap: &mut Pixmap,
        output: &OutputModel,
        canvas: Rect,
        config: &Config,
        selection: Option<&SelectionVisual>,
        zones: &mut Vec<HitZone>,
    ) {
        let metrics = IconMetrics::new(config);
        let ctx = CanvasContext {
            output,
            canvas,
            config,
            selection,
            metrics,
        };
        let focal_x = canvas.x + canvas.width * 0.5;
        let focal_y = canvas.y + canvas.height * 0.5;
        let scroll_y = self.anim.column_scroll(&output.name);
        let workspace_step = metrics.workspace_step(output);
        let content_half = (workspace_step - metrics.workspace_gap.max(0.0)).max(0.0) * 0.5;
        let mut visible_rows: Vec<(usize, f32)> = Vec::new();

        for (index, workspace) in output.workspaces.iter().enumerate() {
            let row_y = focal_y + index as f32 * workspace_step - scroll_y;
            if row_y < canvas.y - workspace_step
                || row_y > canvas.y + canvas.height + workspace_step
            {
                continue;
            }
            visible_rows.push((index, row_y));
            let emphasis = self.anim.workspace(workspace.id);
            let row = Rect {
                x: canvas.x,
                y: row_y - workspace_step * 0.5,
                width: canvas.width,
                height: workspace_step,
            };
            if config.style.workspace_hover_outline && self.workspace_hovered(workspace.id) {
                self.draw_row_highlight(
                    pixmap,
                    clamp_rect(row, canvas),
                    config.style.surface_hover.get(),
                    (0.16, 0.75),
                    config.style.radius,
                );
            }
            if self.drag_source.is_some() && self.drag_target_workspace == Some(workspace.id) {
                self.draw_row_highlight(
                    pixmap,
                    clamp_rect(row, canvas),
                    config.style.selection_border.get(),
                    (0.14, 0.55),
                    config.style.radius,
                );
            }
            zones.push(HitZone {
                rect: clamp_rect(row, canvas),
                target: HitTarget::Workspace {
                    workspace_id: workspace.id,
                },
            });
            zones.push(HitZone {
                rect: clamp_rect(row, canvas),
                target: HitTarget::Canvas {
                    workspace_id: workspace.id,
                    rect: canvas,
                },
            });

            // Every row reads its own animated offset, selected or not, so the
            // focal column always reads as "what you get if you go here".
            let offset = self.anim.row_scroll(workspace.id);
            let stack_offset = self.anim.stack_scroll(workspace.id);
            self.draw_canvas_row(
                pixmap,
                &ctx,
                workspace,
                (focal_x - offset, row_y - stack_offset),
                emphasis,
                zones,
            );
        }

        // Gap zones sit between the icon bands and in the empty space above
        // and below the rows. They are pushed after the row zones so a drop in
        // a gap inserts a workspace instead of landing on the adjacent row.
        let canvas_bottom = canvas.y + canvas.height;
        if let Some(&(first_index, first_y)) = visible_rows.first() {
            let bottom = first_y - content_half;
            push_insert_zone(
                zones,
                canvas.x,
                canvas.y,
                canvas.width,
                bottom.min(canvas_bottom) - canvas.y,
                output,
                first_index + 1,
            );
        }
        for pair in visible_rows.windows(2) {
            let (index, upper_y) = pair[0];
            let (_, lower_y) = pair[1];
            let top = upper_y + content_half;
            let bottom = lower_y - content_half;
            push_insert_zone(
                zones,
                canvas.x,
                top.max(canvas.y),
                canvas.width,
                bottom.min(canvas_bottom) - top.max(canvas.y),
                output,
                index + 2,
            );
        }
        if let Some(&(last_index, last_y)) = visible_rows.last() {
            let top = last_y + content_half;
            push_insert_zone(
                zones,
                canvas.x,
                top.max(canvas.y),
                canvas.width,
                canvas_bottom - top.max(canvas.y),
                output,
                last_index + 2,
            );
        }
        self.draw_insert_indicator(pixmap, output, canvas, config, workspace_step, content_half);
    }

    /// Draw the line where a new workspace would open between rows.
    fn draw_insert_indicator(
        &mut self,
        pixmap: &mut Pixmap,
        output: &OutputModel,
        canvas: Rect,
        config: &Config,
        workspace_step: f32,
        content_half: f32,
    ) {
        let Some(insert) = self
            .drag_insert
            .as_ref()
            .filter(|insert| insert.output == output.name)
        else {
            return;
        };
        if output.workspaces.is_empty() {
            return;
        }
        let index = insert.index.clamp(1, output.workspaces.len());
        let scroll_y = self.anim.column_scroll(&output.name);
        let focal_y = canvas.y + canvas.height * 0.5;
        let y = if index <= 1 {
            focal_y - scroll_y - content_half - config.style.row_gap.max(0.0) * 0.5
        } else {
            focal_y + (index as f32 - 1.5) * workspace_step - scroll_y
        };
        if y < canvas.y || y > canvas.y + canvas.height {
            return;
        }
        let mut color = if self.drag_invalid {
            config.style.urgent.get()
        } else {
            config.style.selection_border.get()
        };
        color.set_alpha(0.9);
        let x = canvas.x + 6.0;
        let width = (canvas.width - 12.0).max(2.0);
        fill_rounded_rect(
            pixmap,
            RoundedRect::new(x, y - 1.0, width, 2.0, 1.0),
            color,
            self.render_scale,
        );
    }

    /// One workspace's windows, laid out rightward from `origin.0`.
    fn draw_canvas_row(
        &mut self,
        pixmap: &mut Pixmap,
        ctx: &CanvasContext<'_>,
        workspace: &WorkspaceModel,
        (start_x, row_y): (f32, f32),
        emphasis: f32,
        zones: &mut Vec<HitZone>,
    ) {
        let selected_window = ctx
            .selection
            .filter(|selection| selection.output == ctx.output.name)
            .and_then(|selection| selection.window_id);
        let base_alpha = lerp(ctx.config.style.dim_alpha.clamp(0.0, 1.0), 1.0, emphasis);

        if workspace.windows().next().is_none() {
            // An empty workspace still occupies a rung on the vertical axis.
            let mut dot = ctx.config.style.border_soft.get();
            dot.set_alpha(dot.alpha() * base_alpha);
            fill_circle(
                pixmap,
                start_x,
                row_y,
                ctx.config.style.empty_dot_radius,
                dot,
                self.render_scale,
            );
            return;
        }

        for (column, windows) in workspace.columns.values().enumerate() {
            for (stack_row, window) in windows.values().enumerate() {
                let (slot_x, slot_y) = self.anim.window_slot(window.id).unwrap_or((
                    column as f32 * ctx.metrics.column_step,
                    stack_row as f32 * ctx.metrics.stack_step,
                ));
                self.draw_canvas_window(
                    pixmap,
                    ctx,
                    workspace,
                    window,
                    WindowPlacement {
                        center_x: start_x + slot_x,
                        center_y: row_y + slot_y,
                        base_alpha,
                        selected_window,
                    },
                    zones,
                );
            }
        }

        let floating_start = workspace.columns.len();
        for (index, window) in workspace.floating.iter().enumerate() {
            let slot_x = self.anim.window_slot(window.id).map_or(
                (floating_start + index) as f32 * ctx.metrics.column_step,
                |slot| slot.0,
            );
            self.draw_canvas_window(
                pixmap,
                ctx,
                workspace,
                window,
                WindowPlacement {
                    center_x: start_x + slot_x,
                    center_y: row_y,
                    base_alpha,
                    selected_window,
                },
                zones,
            );
        }
    }

    fn draw_canvas_window(
        &mut self,
        pixmap: &mut Pixmap,
        ctx: &CanvasContext<'_>,
        workspace: &WorkspaceModel,
        window: &WindowModel,
        placement: WindowPlacement,
        zones: &mut Vec<HitZone>,
    ) {
        let WindowPlacement {
            center_x,
            center_y,
            base_alpha,
            selected_window,
        } = placement;
        let canvas = ctx.canvas;
        let config = ctx.config;
        let metrics = ctx.metrics;
        let focus = self.anim.window(window.id);
        let size = lerp(metrics.base, metrics.focused, focus);
        let rect = Rect {
            x: center_x - size * 0.5,
            y: center_y - size * 0.5,
            width: size,
            height: size,
        };
        // Fade rather than clip at the canvas edge, so a partially visible
        // icon reads as "more this way" instead of a cut-off box.
        let alpha =
            base_alpha * edge_fade(rect, canvas, metrics.column_step.max(metrics.stack_step));
        if alpha <= 0.01 {
            return;
        }
        if window.floating {
            self.draw_floating_backing(pixmap, rect, config, alpha);
        }
        if config.style.icon_outline && self.window_hovered(window.id) {
            self.draw_hover_window(pixmap, rect, config);
        }
        if self.drag_source == Some(window.id) {
            // The dragged window's slot is where a release would put it. It
            // stays on screen, dimmed and outlined, so the gap reads as "this
            // is the result" while the ghost follows the pointer.
            self.draw_drag_placeholder(pixmap, rect, window, config, alpha);
        } else {
            self.draw_window_icon(pixmap, rect, window, config, focus, alpha);
        }
        if let Some(hit_rect) = visible_hit_rect(rect, canvas) {
            zones.push(HitZone {
                rect: hit_rect,
                target: HitTarget::Window {
                    workspace_id: workspace.id,
                    window_id: window.id,
                    rect,
                    canvas: Some(canvas),
                },
            });
        }
        let stacked_titles =
            config.popup.show_titles && !window.floating && workspace.max_stack() > 1;
        if stacked_titles {
            // A vertical column needs a label on every row. A label below the
            // icon only describes the selected row and overlaps the next icon
            // on compact portrait-output canvases.
            let label = if window.title.trim().is_empty() {
                self.icons
                    .app_label(&window.app_id)
                    .unwrap_or_else(|| window.app_id.clone())
            } else {
                window.title.clone()
            };
            let size = config.style.title_font_size;
            let x = rect.x + rect.width + 5.0;
            let title = truncate_label_to_width(
                &mut self.text,
                &label,
                (canvas.x + canvas.width - x).max(0.0),
                size,
            );
            let mut color = config.style.text.get();
            color.set_alpha(color.alpha() * alpha);
            self.text.draw(
                pixmap,
                &title,
                x * self.render_scale,
                (center_y - size * 0.42) * self.render_scale,
                size * self.render_scale,
                color,
            );
        } else if config.popup.show_titles && selected_window == Some(window.id) {
            let label = self
                .icons
                .app_label(&window.app_id)
                .unwrap_or_else(|| window.title.clone());
            let size = config.style.title_font_size;
            let capped = truncate_label(&label, 18);
            let title = truncate_label_to_width(
                &mut self.text,
                &capped,
                (canvas.width - 8.0).max(0.0),
                size,
            );
            let width = self.text.measure(&title, size);
            let title_x = clamp_title_x(center_x, width, canvas);
            let mut color = config.style.text.get();
            color.set_alpha(color.alpha() * focus);
            self.text.draw(
                pixmap,
                &title,
                title_x * self.render_scale,
                ((rect.y + rect.height + 4.0).min(canvas.y + canvas.height - size - 1.0))
                    * self.render_scale,
                size * self.render_scale,
                color,
            );
        }
    }

    fn draw_row_highlight(
        &mut self,
        pixmap: &mut Pixmap,
        row: Rect,
        base: Color,
        (fill_alpha, line_alpha): (f32, f32),
        radius: f32,
    ) {
        let mut fill = base;
        fill.set_alpha(fill.alpha() * fill_alpha);
        let mut line = base;
        line.set_alpha(line.alpha() * line_alpha);
        let (x, y, w, h) = (row.x + 2.0, row.y + 2.0, row.width - 4.0, row.height - 4.0);
        fill_rounded_rect(
            pixmap,
            RoundedRect::new(x, y, w, h, radius),
            fill,
            self.render_scale,
        );
        stroke_rounded_rect(
            pixmap,
            RoundedRect::new(x + 0.5, y + 0.5, w - 1.0, h - 1.0, radius),
            line,
            1.0,
            self.render_scale,
        );
    }

    fn draw_hover_window(&mut self, pixmap: &mut Pixmap, rect: Rect, config: &Config) {
        let frame = RoundedRect::new(
            rect.x - 3.0,
            rect.y - 3.0,
            rect.width + 6.0,
            rect.height + 6.0,
            config.style.radius,
        );
        let mut fill = config.style.surface_hover.get();
        fill.set_alpha(fill.alpha() * 0.24);
        fill_rounded_rect(pixmap, frame, fill, self.render_scale);
        let mut line = config.style.surface_hover.get();
        line.set_alpha(line.alpha() * 0.9);
        stroke_rounded_rect(pixmap, frame, line, 1.0, self.render_scale);
    }

    fn draw_drag_placeholder(
        &mut self,
        pixmap: &mut Pixmap,
        rect: Rect,
        window: &WindowModel,
        config: &Config,
        alpha: f32,
    ) {
        let mut outline = config.style.selection_border.get();
        outline.set_alpha(outline.alpha() * alpha);
        stroke_rounded_rect(
            pixmap,
            RoundedRect::new(
                rect.x - 3.5,
                rect.y - 3.5,
                rect.width + 7.0,
                rect.height + 7.0,
                config.style.radius,
            ),
            outline,
            1.5,
            self.render_scale,
        );
        self.draw_window_icon(pixmap, rect, window, config, 0.0, alpha * 0.32);
    }

    pub(super) fn render_drag_ghost(
        &mut self,
        pixmap: &mut Pixmap,
        surface: &SurfaceInfo,
        drag: &DragVisual,
        config: &Config,
    ) -> Option<Rect> {
        let x = drag.global_x - surface.global_x;
        let y = drag.global_y - surface.global_y;
        if x < -48.0
            || y < -48.0
            || x > surface.width as f64 + 48.0
            || y > surface.height as f64 + 48.0
        {
            return None;
        }
        let size = config.style.icon_size.max(28) as f32;
        let rect = Rect {
            x: x as f32 - size * 0.5,
            y: y as f32 - size * 0.5,
            width: size,
            height: size,
        };
        let ghost_frame = RoundedRect::new(
            rect.x - 5.0,
            rect.y - 5.0,
            rect.width + 10.0,
            rect.height + 10.0,
            config.style.radius,
        );
        fill_rounded_rect(
            pixmap,
            ghost_frame,
            config.style.floating_backing.get(),
            self.render_scale,
        );
        let ghost_window = WindowModel {
            id: drag.window_id,
            workspace_id: 0,
            app_id: drag.app_id.clone(),
            title: String::new(),
            focused: false,
            urgent: false,
            floating: false,
            column: None,
            tile_width: 0.0,
            tile_height: 0.0,
            x: None,
            y: None,
        };
        self.draw_window_icon(pixmap, rect, &ghost_window, config, 0.0, 1.0);
        if drag.invalid {
            stroke_rounded_rect(
                pixmap,
                ghost_frame,
                config.style.urgent.get(),
                2.0,
                self.render_scale,
            );
        }
        Some(Rect {
            x: rect.x - 5.0,
            y: rect.y - 5.0,
            width: rect.width + 10.0,
            height: rect.height + 10.0,
        })
    }
}

fn clamp_title_x(center_x: f32, width: f32, canvas: Rect) -> f32 {
    let min_x = canvas.x + 4.0;
    let max_x = (canvas.x + canvas.width - width - 4.0).max(min_x);
    (center_x - width * 0.5).clamp(min_x, max_x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::TextRenderer;

    #[test]
    fn narrow_canvas_title_truncates_and_clamps_within_canvas_bounds() {
        let mut text = TextRenderer::new();
        let canvas = Rect {
            x: 20.0,
            y: 10.0,
            width: 56.0,
            height: 120.0,
        };
        let size = 14.0;
        let label = "WideApplicationTitle";
        let capped = truncate_label(label, 18);
        let title =
            truncate_label_to_width(&mut text, &capped, (canvas.width - 8.0).max(0.0), size);
        let width = text.measure(&title, size);
        assert!(
            width <= canvas.width - 8.0 + 0.5,
            "title {title:?} width {width} must fit inside narrow canvas"
        );

        // Near left edge, right edge, and center: title stays inside [canvas.x + 4, canvas.x + canvas.width - 4].
        for center_x in [
            canvas.x + 2.0,
            canvas.x + canvas.width * 0.5,
            canvas.x + canvas.width - 2.0,
        ] {
            let x = clamp_title_x(center_x, width, canvas);
            assert!(x >= canvas.x + 4.0 - 1e-4, "left overflow: {x}");
            assert!(
                x + width <= canvas.x + canvas.width - 4.0 + 0.5,
                "right overflow: {x} + {width} > {}",
                canvas.x + canvas.width - 4.0
            );
        }
    }
}
