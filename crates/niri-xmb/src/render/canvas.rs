use super::Renderer;
use super::geometry::{Rect, clamp_rect, edge_fade, visible_hit_rect};
use super::hit::{DragVisual, HitTarget, HitZone, SelectionVisual, push_insert_zone};
use super::icon::IconMetrics;
use super::label::{truncate_label, truncate_label_to_width};
use crate::anim::lerp;
use crate::config::Config;
use crate::draw::{
    RoundedRect, composite_pixmap_over, fill_circle, fill_rounded_rect, stroke_rounded_rect,
};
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
    in_vertical_stack: bool,
}

struct DrawnWindow<'a> {
    window: &'a WindowModel,
    rect: Rect,
    center_x: f32,
    center_y: f32,
    focus: f32,
    alpha: f32,
    in_vertical_stack: bool,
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
        let s = self.render_scale;
        let clip_x0 = (canvas.x * s).round().clamp(0.0, pixmap.width() as f32) as u32;
        let clip_y0 = (canvas.y * s).round().clamp(0.0, pixmap.height() as f32) as u32;
        let clip_x1 = ((canvas.x + canvas.width) * s)
            .round()
            .clamp(0.0, pixmap.width() as f32) as u32;
        let clip_y1 = ((canvas.y + canvas.height) * s)
            .round()
            .clamp(0.0, pixmap.height() as f32) as u32;
        if clip_x1 <= clip_x0 || clip_y1 <= clip_y0 {
            return;
        }
        let clip_w = clip_x1 - clip_x0;
        let clip_h = clip_y1 - clip_y0;
        let reusable = self
            .canvas_scratch
            .as_ref()
            .is_some_and(|buf| buf.width() == clip_w && buf.height() == clip_h);
        if !reusable {
            self.canvas_scratch = Pixmap::new(clip_w, clip_h);
        }
        let Some(mut scratch) = self.canvas_scratch.take() else {
            return;
        };
        scratch.data_mut().fill(0);

        let origin_x = clip_x0 as f32 / s;
        let origin_y = clip_y0 as f32 / s;
        let local_canvas = Rect {
            x: canvas.x - origin_x,
            y: canvas.y - origin_y,
            width: canvas.width,
            height: canvas.height,
        };
        let zone_start = zones.len();

        let metrics = IconMetrics::new(config);
        let ctx = CanvasContext {
            output,
            canvas: local_canvas,
            config,
            selection,
            metrics,
        };
        let focal_x = local_canvas.x + local_canvas.width * 0.5;
        let focal_y = local_canvas.y + local_canvas.height * 0.5;
        let scroll_y = self.anim.column_scroll(&output.name);
        let workspace_step = metrics.workspace_step(output);
        let half_gap = metrics.workspace_gap.max(0.0) * 0.5;
        let content_half = (workspace_step - metrics.workspace_gap.max(0.0)).max(0.0) * 0.5;
        let mut visible_rows: Vec<(usize, f32, f32)> = Vec::new();
        let mut window_zones: Vec<HitZone> = Vec::new();
        let label_bottom = if config.popup.show_labels {
            local_canvas.y + config.style.label_font_size + 6.0
        } else {
            local_canvas.y + 2.0
        };
        let mut prev_band_bottom: Option<f32> = None;
        let mut prev_title_bottom: Option<f32> = None;

        for (index, workspace) in output.workspaces.iter().enumerate() {
            let row_y = focal_y + index as f32 * workspace_step - scroll_y;
            if row_y < local_canvas.y - workspace_step
                || row_y > local_canvas.y + local_canvas.height + workspace_step
            {
                continue;
            }
            let stack_offset = self.anim.stack_scroll(workspace.id);
            let stack_span = workspace.max_stack().saturating_sub(1) as f32 * metrics.stack_step;
            let band_top = row_y - stack_offset - metrics.focused * 0.5;
            let band_bottom = row_y - stack_offset + stack_span + metrics.focused * 0.5;
            visible_rows.push((index, band_top, band_bottom));

            let emphasis = self.anim.workspace(workspace.id);
            let row = Rect {
                x: local_canvas.x,
                y: band_top - half_gap,
                width: local_canvas.width,
                height: (band_bottom - band_top) + half_gap * 2.0,
            };
            let highlight_top =
                prev_title_bottom.map_or(band_top, |bottom| band_top.max(bottom + 2.0));
            let highlight_row = Rect {
                x: local_canvas.x,
                y: highlight_top,
                width: local_canvas.width,
                height: (band_bottom - highlight_top).max(0.0),
            };
            if config.style.workspace_hover_outline && self.workspace_hovered(workspace.id) {
                self.draw_row_highlight(
                    &mut scratch,
                    clamp_rect(highlight_row, local_canvas),
                    config.style.surface_hover.get(),
                    (0.16, 0.75),
                    config.style.radius,
                );
            }
            if self.drag_source.is_some() && self.drag_target_workspace == Some(workspace.id) {
                self.draw_row_highlight(
                    &mut scratch,
                    clamp_rect(highlight_row, local_canvas),
                    config.style.selection_border.get(),
                    (0.14, 0.55),
                    config.style.radius,
                );
            }
            zones.push(HitZone {
                rect: clamp_rect(row, local_canvas),
                target: HitTarget::Workspace {
                    workspace_id: workspace.id,
                },
            });
            zones.push(HitZone {
                rect: clamp_rect(row, local_canvas),
                target: HitTarget::Canvas {
                    workspace_id: workspace.id,
                    rect: local_canvas,
                },
            });

            // Every row reads its own animated offset, selected or not, so the
            // focal column always reads as "what you get if you go here".
            let offset = self.anim.row_scroll(workspace.id);
            let upper_clear_y = prev_band_bottom
                .into_iter()
                .chain(prev_title_bottom)
                .fold(label_bottom, |acc, bottom| acc.max(bottom + 2.0));
            let below_title_bottom = self.draw_canvas_row(
                &mut scratch,
                &ctx,
                workspace,
                (focal_x - offset, row_y - stack_offset),
                (emphasis, upper_clear_y),
                &mut window_zones,
            );
            prev_band_bottom = Some(band_bottom);
            prev_title_bottom = below_title_bottom;
        }

        // Gap zones sit between the actual per-row icon bands and in the empty
        // space above and below the rows. Push them after row background zones
        // (so drops in a gap insert a workspace) but before window icon zones
        // (so stacked icons always take hit precedence over gap zones).
        let canvas_bottom = local_canvas.y + local_canvas.height;
        if let Some(&(first_index, first_top, _)) = visible_rows.first() {
            push_insert_zone(
                zones,
                local_canvas.x,
                local_canvas.y,
                local_canvas.width,
                first_top.min(canvas_bottom) - local_canvas.y,
                output,
                first_index + 1,
            );
        }
        for pair in visible_rows.windows(2) {
            let (index, _, upper_bottom) = pair[0];
            let (_, lower_top, _) = pair[1];
            let top = upper_bottom.max(local_canvas.y);
            let bottom = lower_top.min(canvas_bottom);
            push_insert_zone(
                zones,
                local_canvas.x,
                top,
                local_canvas.width,
                bottom - top,
                output,
                index + 2,
            );
        }
        if let Some(&(last_index, _, last_bottom)) = visible_rows.last() {
            let top = last_bottom.max(local_canvas.y);
            push_insert_zone(
                zones,
                local_canvas.x,
                top,
                local_canvas.width,
                canvas_bottom - top,
                output,
                last_index + 2,
            );
        }
        zones.extend(window_zones);

        self.draw_insert_indicator(
            &mut scratch,
            output,
            local_canvas,
            config,
            workspace_step,
            content_half,
        );
        if config.popup.show_labels {
            // Overlay the name in the canvas corner instead of reserving a
            // header row, so toggling labels never shifts the content.
            let size = config.style.label_font_size;
            let text = self.text_mut();
            let label = truncate_label_to_width(
                text,
                &output.name,
                (local_canvas.width - 12.0).max(0.0),
                size,
            );
            text.draw(
                &mut scratch,
                &label,
                (local_canvas.x + 6.0) * s,
                (local_canvas.y + 4.0) * s,
                size * s,
                config.style.muted.get(),
            );
        }

        for zone in &mut zones[zone_start..] {
            zone.translate(origin_x, origin_y);
        }
        composite_pixmap_over(pixmap, &scratch, clip_x0 as i32, clip_y0 as i32);
        self.canvas_scratch = Some(scratch);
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
    /// Returns the bottom Y of any below-icon title drawn in this row.
    fn draw_canvas_row(
        &mut self,
        pixmap: &mut Pixmap,
        ctx: &CanvasContext<'_>,
        workspace: &WorkspaceModel,
        (start_x, row_y): (f32, f32),
        (emphasis, upper_clear_y): (f32, f32),
        zones: &mut Vec<HitZone>,
    ) -> Option<f32> {
        let selected_window = ctx
            .selection
            .filter(|selection| selection.output == ctx.output.name)
            .and_then(|selection| selection.window_id);
        let base_alpha = lerp(ctx.config.style.dim_alpha.clamp(0.0, 1.0), 1.0, emphasis);

        if workspace.windows().next().is_none() {
            // An empty workspace still occupies a rung on the vertical axis.
            let radius = ctx.config.style.empty_dot_radius;
            let dot_rect = Rect {
                x: start_x - radius,
                y: row_y - radius,
                width: radius * 2.0,
                height: radius * 2.0,
            };
            visible_hit_rect(dot_rect, ctx.canvas)?;
            let alpha = base_alpha
                * edge_fade(
                    dot_rect,
                    ctx.canvas,
                    ctx.metrics.column_step.max(ctx.metrics.stack_step),
                );
            if alpha <= 0.01 {
                return None;
            }
            let mut dot = ctx.config.style.border_soft.get();
            dot.set_alpha(dot.alpha() * alpha);
            fill_circle(pixmap, start_x, row_y, radius, dot, self.render_scale);
            return None;
        }

        let mut drawn: Vec<DrawnWindow<'_>> = Vec::new();
        for (column, windows) in workspace.columns.values().enumerate() {
            let in_vertical_stack = windows.len() > 1;
            for (stack_row, window) in windows.values().enumerate() {
                let (slot_x, slot_y) = self.anim.window_slot(window.id).unwrap_or((
                    column as f32 * ctx.metrics.column_step,
                    stack_row as f32 * ctx.metrics.stack_step,
                ));
                if let Some(placed) = self.draw_canvas_window_icon(
                    pixmap,
                    ctx,
                    workspace,
                    window,
                    WindowPlacement {
                        center_x: start_x + slot_x,
                        center_y: row_y + slot_y,
                        base_alpha,
                        in_vertical_stack,
                    },
                    zones,
                ) {
                    drawn.push(placed);
                }
            }
        }

        let floating_start = workspace.columns.len();
        for (index, window) in workspace.floating.iter().enumerate() {
            let slot_x = self.anim.window_slot(window.id).map_or(
                (floating_start + index) as f32 * ctx.metrics.column_step,
                |slot| slot.0,
            );
            if let Some(placed) = self.draw_canvas_window_icon(
                pixmap,
                ctx,
                workspace,
                window,
                WindowPlacement {
                    center_x: start_x + slot_x,
                    center_y: row_y,
                    base_alpha,
                    in_vertical_stack: false,
                },
                zones,
            ) {
                drawn.push(placed);
            }
        }

        if !ctx.config.popup.show_titles {
            return None;
        }
        self.draw_canvas_row_titles(pixmap, ctx, &drawn, selected_window, upper_clear_y)
    }

    fn draw_canvas_window_icon<'a>(
        &mut self,
        pixmap: &mut Pixmap,
        ctx: &CanvasContext<'_>,
        workspace: &WorkspaceModel,
        window: &'a WindowModel,
        placement: WindowPlacement,
        zones: &mut Vec<HitZone>,
    ) -> Option<DrawnWindow<'a>> {
        let WindowPlacement {
            center_x,
            center_y,
            base_alpha,
            in_vertical_stack,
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
            return None;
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
        Some(DrawnWindow {
            window,
            rect,
            center_x,
            center_y,
            focus,
            alpha,
            in_vertical_stack,
        })
    }

    fn draw_canvas_row_titles(
        &mut self,
        pixmap: &mut Pixmap,
        ctx: &CanvasContext<'_>,
        drawn: &[DrawnWindow<'_>],
        selected_window: Option<u64>,
        upper_clear_y: f32,
    ) -> Option<f32> {
        let canvas = ctx.canvas;
        let config = ctx.config;
        let size = config.style.title_font_size;
        let scale = self.render_scale;
        let min_readable = (size * 2.4).max(24.0);
        let mut above_spans: Vec<(f32, f32)> = Vec::new();
        let mut below_title_bottom: Option<f32> = None;

        for entry in drawn {
            if entry.in_vertical_stack {
                // Only vertical stacks place titles to the right; check sibling
                // icons in the same vertical band so text never touches an
                // adjacent column's icon.
                let label = if entry.window.title.trim().is_empty() {
                    self.icons
                        .app_label(&entry.window.app_id)
                        .unwrap_or_else(|| entry.window.app_id.clone())
                } else {
                    entry.window.title.clone()
                };
                let right_x = entry.rect.x + entry.rect.width + 5.0;
                let right_y = entry.center_y - size * 0.42;
                let (max_right, blocked_by_neighbor) =
                    right_title_bound(drawn, entry, right_x, right_y, size, canvas);
                let available_right = (max_right - right_x).max(0.0);

                if !blocked_by_neighbor || available_right >= min_readable {
                    let text = self.text_mut();
                    let title = truncate_label_to_width(text, &label, available_right, size);
                    if !title.is_empty() {
                        let mut color = config.style.text.get();
                        color.set_alpha(color.alpha() * entry.alpha);
                        text.draw(
                            pixmap,
                            &title,
                            right_x * scale,
                            right_y * scale,
                            size * scale,
                            color,
                        );
                    }
                    continue;
                }

                // When a neighbor column occupies the row immediately beside
                // this stacked row, place the title cleanly above the icon if
                // vertical clearance exists instead of colliding or stubbing.
                let above_y = entry.rect.y - size - 4.0;
                if above_y >= upper_clear_y {
                    let (span_min, span_max) = clear_horizontal_span(
                        drawn,
                        &above_spans,
                        entry.center_x,
                        above_y,
                        size,
                        canvas,
                    );
                    let avail_above = (span_max - span_min).max(0.0);
                    if avail_above >= min_readable {
                        let text = self.text_mut();
                        let title = truncate_label_to_width(text, &label, avail_above, size);
                        if !title.is_empty() {
                            let width = text.measure(&title, size);
                            let title_x = (entry.center_x - width * 0.5)
                                .clamp(span_min, (span_max - width).max(span_min));
                            let mut color = config.style.text.get();
                            color.set_alpha(color.alpha() * entry.alpha);
                            text.draw(
                                pixmap,
                                &title,
                                title_x * scale,
                                above_y * scale,
                                size * scale,
                                color,
                            );
                            above_spans.push((title_x - 4.0, title_x + width + 4.0));
                        }
                    }
                }
            } else if selected_window == Some(entry.window.id) {
                let label = self
                    .icons
                    .app_label(&entry.window.app_id)
                    .unwrap_or_else(|| entry.window.title.clone());
                let capped = truncate_label(&label, 18);
                let title_y = (entry.rect.y + entry.rect.height + 2.0)
                    .min(canvas.y + canvas.height - size - 1.0);
                let (span_min, span_max) =
                    clear_horizontal_span(drawn, &[], entry.center_x, title_y, size, canvas);
                let avail_below = (span_max - span_min).max(0.0);
                let text = self.text_mut();
                let title = truncate_label_to_width(text, &capped, avail_below, size);
                if !title.is_empty() {
                    let width = text.measure(&title, size);
                    let title_x = (entry.center_x - width * 0.5)
                        .clamp(span_min, (span_max - width).max(span_min));
                    let mut color = config.style.text.get();
                    color.set_alpha(color.alpha() * entry.focus);
                    text.draw(
                        pixmap,
                        &title,
                        title_x * scale,
                        title_y * scale,
                        size * scale,
                        color,
                    );
                    let bottom = title_y + size;
                    below_title_bottom =
                        Some(below_title_bottom.map_or(bottom, |prev| prev.max(bottom)));
                }
            }
        }

        below_title_bottom
    }

    fn draw_row_highlight(
        &mut self,
        pixmap: &mut Pixmap,
        row: Rect,
        base: Color,
        (fill_alpha, line_alpha): (f32, f32),
        radius: f32,
    ) {
        let (x, y, w, h) = (row.x + 2.0, row.y, row.width - 4.0, row.height);
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        let mut fill = base;
        fill.set_alpha(fill.alpha() * fill_alpha);
        let mut line = base;
        line.set_alpha(line.alpha() * line_alpha);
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

fn rects_overlap_y(rect: Rect, y_min: f32, y_max: f32) -> bool {
    rect.y < y_max && rect.y + rect.height > y_min
}

fn right_title_bound(
    drawn: &[DrawnWindow<'_>],
    entry: &DrawnWindow<'_>,
    right_x: f32,
    title_y: f32,
    size: f32,
    canvas: Rect,
) -> (f32, bool) {
    let mut max_right = canvas.x + canvas.width - 4.0;
    let mut blocked = false;
    let y_min = title_y - 2.0;
    let y_max = title_y + size + 2.0;
    for other in drawn {
        if other.window.id == entry.window.id {
            continue;
        }
        if !rects_overlap_y(other.rect, y_min, y_max) {
            continue;
        }
        if other.rect.x >= entry.rect.x && other.rect.x + other.rect.width > right_x - 5.0 {
            let limit = other.rect.x - 4.0;
            if limit < max_right {
                max_right = limit;
                blocked = true;
            }
        }
    }
    (max_right, blocked)
}

fn clear_horizontal_span(
    drawn: &[DrawnWindow<'_>],
    occupied_spans: &[(f32, f32)],
    center_x: f32,
    title_y: f32,
    size: f32,
    canvas: Rect,
) -> (f32, f32) {
    let mut min_x = canvas.x + 4.0;
    let mut max_x = canvas.x + canvas.width - 4.0;
    let y_min = title_y - 1.0;
    let y_max = title_y + size + 2.0;

    for other in drawn {
        if !rects_overlap_y(other.rect, y_min, y_max) {
            continue;
        }
        let left = other.rect.x - 4.0;
        let right = other.rect.x + other.rect.width + 4.0;
        if left <= center_x && right >= center_x {
            return (0.0, 0.0);
        }
        if right <= center_x {
            min_x = min_x.max(right);
        } else if left >= center_x {
            max_x = max_x.min(left);
        }
    }

    for &(sx0, sx1) in occupied_spans {
        if sx0 <= center_x && sx1 >= center_x {
            return (0.0, 0.0);
        }
        if sx1 <= center_x {
            min_x = min_x.max(sx1);
        } else if sx0 >= center_x {
            max_x = max_x.min(sx0);
        }
    }

    (min_x, max_x)
}

#[cfg(test)]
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

    fn test_window(id: u64) -> WindowModel {
        WindowModel {
            id,
            workspace_id: 1,
            app_id: format!("app-{id}"),
            title: format!("Window {id}"),
            focused: false,
            urgent: false,
            floating: false,
            column: None,
            tile_width: 400.0,
            tile_height: 300.0,
            x: None,
            y: None,
        }
    }

    #[test]
    fn stacked_right_title_bound_stops_before_neighbor_and_frees_lower_rows() {
        let canvas = Rect {
            x: 0.0,
            y: 0.0,
            width: 368.0,
            height: 244.0,
        };
        let w_top = test_window(2);
        let w_bottom = test_window(3);
        let w_next = test_window(4);
        let drawn = [
            DrawnWindow {
                window: &w_top,
                rect: Rect {
                    x: 168.0,
                    y: 58.0,
                    width: 32.0,
                    height: 32.0,
                },
                center_x: 184.0,
                center_y: 74.0,
                focus: 0.0,
                alpha: 1.0,
                in_vertical_stack: true,
            },
            DrawnWindow {
                window: &w_bottom,
                rect: Rect {
                    x: 164.0,
                    y: 102.0,
                    width: 40.0,
                    height: 40.0,
                },
                center_x: 184.0,
                center_y: 122.0,
                focus: 1.0,
                alpha: 1.0,
                in_vertical_stack: true,
            },
            DrawnWindow {
                window: &w_next,
                rect: Rect {
                    x: 218.0,
                    y: 58.0,
                    width: 32.0,
                    height: 32.0,
                },
                center_x: 234.0,
                center_y: 74.0,
                focus: 0.0,
                alpha: 1.0,
                in_vertical_stack: false,
            },
        ];

        // Row 0 is blocked by column 2's row-0 icon.
        let (max_right_top, blocked_top) = right_title_bound(
            &drawn,
            &drawn[0],
            drawn[0].rect.x + drawn[0].rect.width + 5.0,
            drawn[0].center_y - 12.0 * 0.42,
            12.0,
            canvas,
        );
        assert!(blocked_top);
        assert!((max_right_top - 214.0).abs() < 1e-3);

        // Row 1 has no icon in column 2 at its vertical band, so it gets the full canvas width.
        let (max_right_bottom, blocked_bottom) = right_title_bound(
            &drawn,
            &drawn[1],
            drawn[1].rect.x + drawn[1].rect.width + 5.0,
            drawn[1].center_y - 12.0 * 0.42,
            12.0,
            canvas,
        );
        assert!(!blocked_bottom);
        assert!((max_right_bottom - (canvas.width - 4.0)).abs() < 1e-3);

        // Above row 0 is clear across the canvas, whereas above row 1 is occupied by row 0's icon.
        let (min_above_top, max_above_top) =
            clear_horizontal_span(&drawn, &[], drawn[0].center_x, 42.0, 12.0, canvas);
        assert!(max_above_top - min_above_top > 300.0);

        let (min_above_bottom, max_above_bottom) =
            clear_horizontal_span(&drawn, &[], drawn[1].center_x, 86.0, 12.0, canvas);
        assert_eq!((min_above_bottom, max_above_bottom), (0.0, 0.0));
    }
}
