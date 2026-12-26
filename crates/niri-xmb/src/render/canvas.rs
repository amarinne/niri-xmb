use super::Renderer;
use super::geometry::{Rect, clamp_rect, edge_fade, visible_hit_rect};
use super::hit::{DragVisual, HitTarget, HitZone, SelectionVisual, push_insert_zone};
use super::icon::{IconMetrics, IconVisual};
use super::label::{truncate_label, truncate_label_to_width};
use crate::anim::lerp;
use crate::config::Config;
use crate::draw::{
    RoundedRect, composite_pixmap_over, fill_circle, fill_rounded_rect, stroke_rounded_rect,
};
use crate::model::{OutputModel, WindowModel, WorkspaceModel};
use crate::surface::SurfaceInfo;
use tiny_skia::{Color, Pixmap};

/// Gap between a stacked column's focused icon right edge and its right-side titles.
const STACKED_TITLE_GAP: f32 = 5.0;
/// Maximum reserved horizontal width for right-side titles beside a stacked column.
const STACKED_TITLE_CAP: f32 = 110.0;
/// Minimum horizontal clearance between a stacked title slot and the next column.
const STACKED_TRAILING_GAP_MIN: f32 = 8.0;

#[derive(Clone, Copy)]
struct CanvasContext<'a> {
    output: &'a OutputModel,
    canvas: Rect,
    config: &'a Config,
    selection: Option<&'a SelectionVisual>,
    metrics: IconMetrics,
    insert_y: Option<f32>,
}

#[derive(Clone, Copy, Default)]
struct CanvasOverflow {
    top: bool,
    bottom: bool,
}

impl CanvasOverflow {
    fn record_vertical(&mut self, top: f32, bottom: f32, canvas: Rect) {
        if top < canvas.y - 0.25 {
            self.top = true;
        }
        if bottom > canvas.y + canvas.height + 0.25 {
            self.bottom = true;
        }
    }

    fn merge(&mut self, other: Self) {
        self.top |= other.top;
        self.bottom |= other.bottom;
    }
}

#[derive(Clone, Copy, Default)]
struct RowDrawResult {
    below_title_bottom: Option<f32>,
    overflow: CanvasOverflow,
}

struct WorkspaceColumnLayout {
    /// Cumulative physical X center for each tiled column `0..N`, plus entry `N`
    /// for the first floating window slot.
    column_x: Vec<f32>,
    /// Reserved right-side title slot width per tiled column (`0.0` for
    /// single-window columns or when `show_titles` is false).
    stacked_title_width: Vec<f32>,
}

impl WorkspaceColumnLayout {
    /// Map a uniform `column * column_step` coordinate from `Animator` into the
    /// row's variable-width physical X space. Exact at integer columns and
    /// piecewise-linear between them so scroll and reorder animations stay
    /// centered and continuous.
    fn map_uniform_x(&self, uniform_x: f32, column_step: f32) -> f32 {
        let n = self.stacked_title_width.len();
        if n == 0 || column_step <= 0.0 {
            return uniform_x;
        }
        let u = uniform_x / column_step;
        if u <= 0.0 {
            return uniform_x;
        }
        if u >= n as f32 {
            return self.column_x[n] + (u - n as f32) * column_step;
        }
        let idx = (u.floor() as usize).min(n - 1);
        let frac = u - idx as f32;
        lerp(self.column_x[idx], self.column_x[idx + 1], frac)
    }
}

#[derive(Clone, Copy)]
struct WindowPlacement {
    center_x: f32,
    center_y: f32,
    base_alpha: f32,
    in_vertical_stack: bool,
    stacked_title_slot: Option<f32>,
}

struct DrawnWindow<'a> {
    window: &'a WindowModel,
    rect: Rect,
    center_x: f32,
    center_y: f32,
    focus: f32,
    alpha: f32,
    in_vertical_stack: bool,
    stacked_title_slot: Option<f32>,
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
        let focal_x = local_canvas.x + local_canvas.width * 0.5;
        let focal_y = local_canvas.y + local_canvas.height * 0.5;
        let scroll_y = self.anim.column_scroll(&output.name);
        let workspace_step = metrics.workspace_step(output);
        let half_gap = metrics.workspace_gap.max(0.0) * 0.5;
        let content_half = (workspace_step - metrics.workspace_gap.max(0.0)).max(0.0) * 0.5;
        let insert_y =
            self.insert_indicator_y(output, local_canvas, config, workspace_step, content_half);
        let ctx = CanvasContext {
            output,
            canvas: local_canvas,
            config,
            selection,
            metrics,
            insert_y,
        };
        let mut visible_rows: Vec<(usize, f32, f32)> = Vec::new();
        let mut window_zones: Vec<HitZone> = Vec::new();
        let mut prev_title_bottom: Option<f32> = None;
        let mut overflow = CanvasOverflow::default();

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
            let is_selected_ws = selection
                .is_some_and(|sel| sel.output == output.name && sel.workspace_id == workspace.id);
            let highlight_inset = if is_selected_ws {
                0.0
            } else {
                ((metrics.focused - metrics.base) * 0.25).clamp(0.0, 2.0)
            };
            let base_highlight_top = band_top + highlight_inset;
            let highlight_bottom = (band_bottom - highlight_inset).max(base_highlight_top);
            let highlight_top = prev_title_bottom.map_or(base_highlight_top, |bottom| {
                base_highlight_top.max(bottom + 4.0)
            });
            let highlight_row = Rect {
                x: local_canvas.x,
                y: highlight_top,
                width: local_canvas.width,
                height: (highlight_bottom - highlight_top).max(0.0),
            };
            if config.style.workspace_hover_outline && self.workspace_hovered(workspace.id) {
                let base = config.style.surface_hover.get();
                let fill_alpha = (base.alpha() * 0.45).min(0.14);
                let line_alpha = (base.alpha() * 2.4).min(0.48);
                self.draw_row_highlight(
                    &mut scratch,
                    clamp_rect(highlight_row, local_canvas),
                    base,
                    (fill_alpha, line_alpha),
                    config.style.radius,
                );
            }
            if self.drag_source.is_some() && self.drag_target_workspace == Some(workspace.id) {
                let base = config.style.selection_border.get();
                let fill_alpha = (base.alpha() * 0.22).min(0.14);
                let line_alpha = (base.alpha() * 1.1).min(0.62);
                self.draw_row_highlight(
                    &mut scratch,
                    clamp_rect(highlight_row, local_canvas),
                    base,
                    (fill_alpha, line_alpha),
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
            let row_result = self.draw_canvas_row(
                &mut scratch,
                &ctx,
                workspace,
                (focal_x, row_y - stack_offset),
                emphasis,
                &mut window_zones,
            );
            overflow.merge(row_result.overflow);
            prev_title_bottom = row_result.below_title_bottom;
        }

        if overflow.top || overflow.bottom {
            let fade_logical = 14.0_f32.min(local_canvas.height * 0.16);
            apply_vertical_edge_fade(&mut scratch, overflow, fade_logical, s);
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

        self.draw_insert_indicator(&mut scratch, local_canvas, config, insert_y);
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

    fn insert_indicator_y(
        &self,
        output: &OutputModel,
        canvas: Rect,
        config: &Config,
        workspace_step: f32,
        content_half: f32,
    ) -> Option<f32> {
        let insert = self
            .drag_insert
            .as_ref()
            .filter(|insert| insert.output == output.name)?;
        if output.workspaces.is_empty() {
            return None;
        }
        let index = insert.index.clamp(1, output.workspaces.len());
        let scroll_y = self.anim.column_scroll(&output.name);
        let focal_y = canvas.y + canvas.height * 0.5;
        let y = if index <= 1 {
            focal_y - scroll_y - content_half - config.style.row_gap.max(0.0) * 0.5
        } else {
            focal_y + (index as f32 - 1.5) * workspace_step - scroll_y
        };
        (y >= canvas.y && y <= canvas.y + canvas.height).then_some(y)
    }

    /// Draw the line where a new workspace would open between rows.
    fn draw_insert_indicator(
        &mut self,
        pixmap: &mut Pixmap,
        canvas: Rect,
        config: &Config,
        insert_y: Option<f32>,
    ) {
        let Some(y) = insert_y else {
            return;
        };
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

    fn workspace_column_layout(
        &mut self,
        workspace: &WorkspaceModel,
        config: &Config,
        metrics: IconMetrics,
    ) -> WorkspaceColumnLayout {
        let col_count = workspace.columns.len();
        let mut column_x = Vec::with_capacity(col_count + 1);
        let mut stacked_title_width = Vec::with_capacity(col_count);
        let mut cursor_x = 0.0_f32;
        let show_titles = config.popup.show_titles;
        let title_size = config.style.title_font_size;
        let trailing_gap = config.style.column_gap.max(STACKED_TRAILING_GAP_MIN);

        for windows in workspace.columns.values() {
            column_x.push(cursor_x);
            if show_titles && windows.len() > 1 {
                let mut max_title_w = 0.0_f32;
                for window in windows.values() {
                    let text = self.text.get_or_insert_with(crate::text::TextRenderer::new);
                    let label = if window.title.trim().is_empty() {
                        self.icons
                            .app_label_str(&window.app_id)
                            .unwrap_or(&window.app_id)
                    } else {
                        window.title.as_str()
                    };
                    let width = text.measure(label, title_size);
                    max_title_w = max_title_w.max(width);
                }
                let slot_w = max_title_w.ceil().clamp(0.0, STACKED_TITLE_CAP);
                stacked_title_width.push(slot_w);
                let advance = if slot_w > 0.0 {
                    (metrics.focused + STACKED_TITLE_GAP + slot_w + trailing_gap)
                        .max(metrics.column_step)
                } else {
                    metrics.column_step
                };
                cursor_x += advance;
            } else {
                stacked_title_width.push(0.0);
                cursor_x += metrics.column_step;
            }
        }
        column_x.push(cursor_x);
        WorkspaceColumnLayout {
            column_x,
            stacked_title_width,
        }
    }

    /// One workspace's windows, laid out rightward from `focal_x` after
    /// applying the row's scroll offset.
    /// Returns the bottom Y of any below-icon title drawn in this row and
    /// whether drawn content extended beyond the top or bottom canvas edge.
    fn draw_canvas_row(
        &mut self,
        pixmap: &mut Pixmap,
        ctx: &CanvasContext<'_>,
        workspace: &WorkspaceModel,
        (focal_x, row_y): (f32, f32),
        emphasis: f32,
        zones: &mut Vec<HitZone>,
    ) -> RowDrawResult {
        let selected_window = ctx
            .selection
            .filter(|selection| selection.output == ctx.output.name)
            .and_then(|selection| selection.window_id);
        let base_alpha = lerp(ctx.config.style.dim_alpha.clamp(0.0, 1.0), 1.0, emphasis);
        let mut overflow = CanvasOverflow::default();
        let raw_row_scroll = self.anim.row_scroll(workspace.id);

        if workspace.windows().next().is_none() {
            let start_x = focal_x - raw_row_scroll;
            // An empty workspace still occupies a rung on the vertical axis.
            let radius = ctx.config.style.empty_dot_radius;
            let dot_rect = Rect {
                x: start_x - radius,
                y: row_y - radius,
                width: radius * 2.0,
                height: radius * 2.0,
            };
            if visible_hit_rect(dot_rect, ctx.canvas).is_none() {
                return RowDrawResult::default();
            }
            let alpha = base_alpha
                * edge_fade(
                    dot_rect,
                    ctx.canvas,
                    ctx.metrics.column_step.max(ctx.metrics.stack_step),
                );
            if alpha <= 0.01 {
                return RowDrawResult::default();
            }
            overflow.record_vertical(dot_rect.y, dot_rect.y + dot_rect.height, ctx.canvas);
            let mut dot = ctx.config.style.border_soft.get();
            dot.set_alpha(dot.alpha() * alpha);
            fill_circle(pixmap, start_x, row_y, radius, dot, self.render_scale);
            return RowDrawResult {
                below_title_bottom: None,
                overflow,
            };
        }

        let col_layout = self.workspace_column_layout(workspace, ctx.config, ctx.metrics);
        let mapped_scroll = col_layout.map_uniform_x(raw_row_scroll, ctx.metrics.column_step);
        let start_x = focal_x - mapped_scroll;
        let col_count = workspace.columns.len();
        let has_floating = !workspace.floating.is_empty();

        let mut drawn: Vec<DrawnWindow<'_>> = Vec::new();
        for (column, windows) in workspace.columns.values().enumerate() {
            let in_vertical_stack = windows.len() > 1;
            let slot_w = col_layout.stacked_title_width[column];
            let has_following_column = column + 1 < col_count || has_floating;
            let stacked_title_slot =
                (in_vertical_stack && has_following_column && slot_w > 0.0).then_some(slot_w);
            for (stack_row, window) in windows.values().enumerate() {
                let (raw_slot_x, slot_y) = self.anim.window_slot(window.id).unwrap_or((
                    column as f32 * ctx.metrics.column_step,
                    stack_row as f32 * ctx.metrics.stack_step,
                ));
                let slot_x = col_layout.map_uniform_x(raw_slot_x, ctx.metrics.column_step);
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
                        stacked_title_slot,
                    },
                    zones,
                ) {
                    let extra = if placed.window.floating {
                        placed.rect.width * 0.06 + 1.0
                    } else {
                        0.0
                    };
                    overflow.record_vertical(
                        placed.rect.y - extra,
                        placed.rect.y + placed.rect.height + extra,
                        ctx.canvas,
                    );
                    drawn.push(placed);
                }
            }
        }

        let floating_start = workspace.columns.len();
        for (index, window) in workspace.floating.iter().enumerate() {
            let raw_slot_x = self.anim.window_slot(window.id).map_or(
                (floating_start + index) as f32 * ctx.metrics.column_step,
                |slot| slot.0,
            );
            let slot_x = col_layout.map_uniform_x(raw_slot_x, ctx.metrics.column_step);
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
                    stacked_title_slot: None,
                },
                zones,
            ) {
                let extra = placed.rect.width * 0.06 + 1.0;
                overflow.record_vertical(
                    placed.rect.y - extra,
                    placed.rect.y + placed.rect.height + extra,
                    ctx.canvas,
                );
                drawn.push(placed);
            }
        }

        let below_title_bottom = if ctx.config.popup.show_titles {
            self.draw_canvas_row_titles(pixmap, ctx, &drawn, selected_window)
        } else {
            None
        };
        RowDrawResult {
            below_title_bottom,
            overflow,
        }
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
            stacked_title_slot,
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
        let hover_outline = config.style.icon_outline && self.window_hovered(window.id);
        if hover_outline {
            self.draw_hover_window(pixmap, rect, config);
        }
        if self.drag_source == Some(window.id) {
            // The dragged window's slot is where a release would put it. It
            // stays on screen, dimmed and outlined, so the gap reads as "this
            // is the result" while the ghost follows the pointer.
            self.draw_drag_placeholder(pixmap, rect, window, config, alpha);
        } else {
            let selected = ctx
                .selection
                .and_then(|selection| selection.window_id)
                .is_some_and(|id| id == window.id);
            self.draw_window_icon(
                pixmap,
                rect,
                window,
                config,
                IconVisual {
                    emphasis: focus,
                    selected,
                    hover_outline,
                    alpha,
                },
            );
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
            stacked_title_slot,
        })
    }

    fn draw_canvas_row_titles(
        &mut self,
        pixmap: &mut Pixmap,
        ctx: &CanvasContext<'_>,
        drawn: &[DrawnWindow<'_>],
        selected_window: Option<u64>,
    ) -> Option<f32> {
        let canvas = ctx.canvas;
        let config = ctx.config;
        let size = config.style.title_font_size;
        let scale = self.render_scale;
        let mut below_title_bottom: Option<f32> = None;

        for entry in drawn {
            let is_selected = selected_window == Some(entry.window.id);
            if entry.in_vertical_stack {
                // Vertical stacks always place every visible window's title on
                // the right inside the column's reserved horizontal title slot,
                // clamped strictly before any neighbor icon and the canvas edge.
                let right_x = entry.center_x + ctx.metrics.focused * 0.5 + STACKED_TITLE_GAP;
                let right_y = entry.center_y - size * 0.42;
                if overlaps_insert_zone(ctx.insert_y, right_y, size, config) {
                    continue;
                }
                let mut max_right = right_title_bound(drawn, entry, right_x, right_y, size, canvas);
                if let Some(slot_w) = entry.stacked_title_slot {
                    max_right = max_right.min(right_x + slot_w + 1.0);
                }
                let available_right = (max_right - right_x).max(0.0);
                let text = self.text.get_or_insert_with(crate::text::TextRenderer::new);
                let label = if entry.window.title.trim().is_empty() {
                    self.icons
                        .app_label_str(&entry.window.app_id)
                        .unwrap_or(&entry.window.app_id)
                } else {
                    entry.window.title.as_str()
                };
                let title = truncate_label_to_width(text, label, available_right, size);
                if !title.is_empty() {
                    let mut color = if is_selected {
                        config.style.text.get()
                    } else {
                        config.style.muted.get()
                    };
                    let weight = if is_selected { 1.0 } else { 0.82 };
                    color.set_alpha(color.alpha() * entry.alpha * weight);
                    text.draw(
                        pixmap,
                        &title,
                        right_x * scale,
                        right_y * scale,
                        size * scale,
                        color,
                    );
                }
            } else if is_selected {
                let below_pad = if entry.window.floating {
                    entry.rect.width * 0.06 + 4.0
                } else {
                    2.0
                };
                let title_y = (entry.rect.y + entry.rect.height + below_pad)
                    .min(canvas.y + canvas.height - size - 1.0);
                if overlaps_insert_zone(ctx.insert_y, title_y, size, config) {
                    continue;
                }
                let (span_min, span_max) =
                    clear_horizontal_span(drawn, entry.center_x, title_y, size, canvas);
                let avail_below = (span_max - span_min).max(0.0);
                let text = self.text.get_or_insert_with(crate::text::TextRenderer::new);
                let label = self
                    .icons
                    .app_label_str(&entry.window.app_id)
                    .unwrap_or(&entry.window.title);
                let capped = truncate_label(label, 18);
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
        fill.set_alpha(fill_alpha.clamp(0.0, 1.0));
        let mut line = base;
        line.set_alpha(line_alpha.clamp(0.0, 1.0));
        fill_rounded_rect(
            pixmap,
            RoundedRect::new(x, y, w, h, radius),
            fill,
            self.render_scale,
        );
        stroke_rounded_rect(
            pixmap,
            RoundedRect::new(x + 0.625, y + 0.625, w - 1.25, h - 1.25, radius),
            line,
            1.25,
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
        fill.set_alpha((fill.alpha() * 0.65).clamp(0.0, 0.14));
        fill_rounded_rect(pixmap, frame, fill, self.render_scale);
        let mut line = config.style.selection_border.get();
        let line_alpha = (line.alpha() * 1.35).clamp(0.0, 0.62);
        line.set_alpha(line_alpha);
        stroke_rounded_rect(pixmap, frame, line, 1.5, self.render_scale);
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
        self.draw_window_icon(
            pixmap,
            rect,
            window,
            config,
            IconVisual {
                emphasis: 0.0,
                selected: false,
                hover_outline: false,
                alpha: alpha * 0.32,
            },
        );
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
        self.draw_window_icon(
            pixmap,
            rect,
            &ghost_window,
            config,
            IconVisual {
                emphasis: 0.0,
                selected: false,
                hover_outline: false,
                alpha: 1.0,
            },
        );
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

fn apply_vertical_edge_fade(
    pixmap: &mut Pixmap,
    overflow: CanvasOverflow,
    fade_logical_px: f32,
    scale: f32,
) {
    let height = pixmap.height() as usize;
    let width = pixmap.width() as usize;
    if height == 0 || width == 0 {
        return;
    }
    let fade_px = ((fade_logical_px * scale).round() as usize).min(height / 3);
    if fade_px == 0 {
        return;
    }
    let pixels = pixmap.pixels_mut();
    if overflow.top {
        for y in 0..fade_px {
            let t = y as f32 / fade_px as f32;
            let factor = t * t * (3.0 - 2.0 * t);
            scale_pixmap_row(&mut pixels[y * width..(y + 1) * width], factor);
        }
    }
    if overflow.bottom {
        for i in 0..fade_px {
            let y = height - 1 - i;
            let t = i as f32 / fade_px as f32;
            let factor = t * t * (3.0 - 2.0 * t);
            scale_pixmap_row(&mut pixels[y * width..(y + 1) * width], factor);
        }
    }
}

fn scale_pixmap_row(row: &mut [tiny_skia::PremultipliedColorU8], factor: f32) {
    let scale = (factor.clamp(0.0, 1.0) * 256.0).round() as u32;
    if scale >= 256 {
        return;
    }
    if scale == 0 {
        row.fill(tiny_skia::PremultipliedColorU8::TRANSPARENT);
        return;
    }
    for px in row {
        let a = px.alpha() as u32;
        if a == 0 {
            continue;
        }
        let na = ((a * scale + 128) >> 8).min(255) as u8;
        let nr = ((px.red() as u32 * scale + 128) >> 8).min(na as u32) as u8;
        let ng = ((px.green() as u32 * scale + 128) >> 8).min(na as u32) as u8;
        let nb = ((px.blue() as u32 * scale + 128) >> 8).min(na as u32) as u8;
        if let Some(scaled) = tiny_skia::PremultipliedColorU8::from_rgba(nr, ng, nb, na) {
            *px = scaled;
        }
    }
}

fn overlaps_insert_zone(insert_y: Option<f32>, title_y: f32, size: f32, config: &Config) -> bool {
    let Some(insert_y) = insert_y else {
        return false;
    };
    let half_band = config.style.icon_size.max(28) as f32 * 0.5 + 8.0;
    title_y < insert_y + half_band && title_y + size > insert_y - half_band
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
) -> f32 {
    let mut max_right = canvas.x + canvas.width - 4.0;
    let y_min = title_y - 2.0;
    let y_max = title_y + size + 2.0;
    for other in drawn {
        if other.window.id == entry.window.id {
            continue;
        }
        if !rects_overlap_y(other.rect, y_min, y_max) {
            continue;
        }
        if other.rect.x >= entry.rect.x
            && other.rect.x + other.rect.width > right_x - STACKED_TITLE_GAP
        {
            let limit = other.rect.x - 5.0;
            if limit < max_right {
                max_right = limit;
            }
        }
    }
    max_right
}

fn clear_horizontal_span(
    drawn: &[DrawnWindow<'_>],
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
                stacked_title_slot: None,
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
                stacked_title_slot: None,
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
                stacked_title_slot: None,
            },
        ];

        // Row 0 stops 5 px before column 2's row-0 icon.
        let max_right_top = right_title_bound(
            &drawn,
            &drawn[0],
            drawn[0].center_x + 20.0 + STACKED_TITLE_GAP,
            drawn[0].center_y - 12.0 * 0.42,
            12.0,
            canvas,
        );
        assert!((max_right_top - 213.0).abs() < 1e-3);

        // Row 1 has no icon in column 2 at its vertical band, so it gets the full canvas width.
        let max_right_bottom = right_title_bound(
            &drawn,
            &drawn[1],
            drawn[1].center_x + 20.0 + STACKED_TITLE_GAP,
            drawn[1].center_y - 12.0 * 0.42,
            12.0,
            canvas,
        );
        assert!((max_right_bottom - (canvas.width - 4.0)).abs() < 1e-3);

        // Above row 0 is clear across the canvas, whereas above row 1 is occupied by row 0's icon.
        let (min_above_top, max_above_top) =
            clear_horizontal_span(&drawn, drawn[0].center_x, 42.0, 12.0, canvas);
        assert!(max_above_top - min_above_top > 300.0);

        let (min_above_bottom, max_above_bottom) =
            clear_horizontal_span(&drawn, drawn[1].center_x, 86.0, 12.0, canvas);
        assert_eq!((min_above_bottom, max_above_bottom), (0.0, 0.0));
    }

    #[test]
    fn variable_column_layout_maps_uniform_slots_and_preserves_centering() {
        let layout = WorkspaceColumnLayout {
            column_x: vec![0.0, 50.0, 210.0, 260.0],
            stacked_title_width: vec![0.0, 104.0, 0.0],
        };
        assert!((layout.map_uniform_x(0.0, 50.0) - 0.0).abs() < 1e-4);
        assert!((layout.map_uniform_x(50.0, 50.0) - 50.0).abs() < 1e-4);
        assert!((layout.map_uniform_x(75.0, 50.0) - 130.0).abs() < 1e-4);
        assert!((layout.map_uniform_x(100.0, 50.0) - 210.0).abs() < 1e-4);
        assert!((layout.map_uniform_x(150.0, 50.0) - 260.0).abs() < 1e-4);
        assert!((layout.map_uniform_x(200.0, 50.0) - 310.0).abs() < 1e-4);
    }

    #[test]
    fn vertical_edge_fade_dissolves_overflow_edges_and_preserves_interior() {
        let mut pm = Pixmap::new(16, 48).unwrap();
        let solid = tiny_skia::PremultipliedColorU8::from_rgba(120, 180, 240, 240).unwrap();
        pm.pixels_mut().fill(solid);

        apply_vertical_edge_fade(
            &mut pm,
            CanvasOverflow {
                top: true,
                bottom: true,
            },
            14.0,
            1.0,
        );

        let row_alpha = |y: usize| pm.pixels()[y * 16].alpha();
        assert_eq!(row_alpha(0), 0, "top clipped edge must dissolve to zero");
        assert_eq!(
            row_alpha(47),
            0,
            "bottom clipped edge must dissolve to zero"
        );
        assert!(row_alpha(7) > 0 && row_alpha(7) < 240);
        assert_eq!(row_alpha(24), 240, "interior rows must stay untouched");
    }

    #[test]
    fn insert_zone_overlap_detects_colliding_title_band() {
        let config = Config::default();
        assert!(!overlaps_insert_zone(None, 100.0, 12.0, &config));
        assert!(overlaps_insert_zone(Some(106.0), 100.0, 12.0, &config));
        assert!(!overlaps_insert_zone(Some(180.0), 100.0, 12.0, &config));
    }
}
