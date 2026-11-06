//! Callout rows and cross groups beside the controller drawing.

use super::*;
/// What a callout row or cell produced: its response.
pub(crate) struct CalloutOutcome {
    pub response: egui::Response,
}

/// One callout beside the controller drawing: a compact face chip sits on
/// the edge nearest the controller, then a visible gap, then a shorter
/// function box on the far edge. The two boxes read as one control without
/// stretching the function across the whole column. The row is painted
/// because the three columns must align at every width.
pub(crate) struct Callout<'a> {
    pub code: &'a str,
    pub face: &'a str,
    pub main: &'a str,
    pub detail: &'a str,
    pub badge: Option<&'a str>,
    pub dimmed: bool,
    pub accent: bool,
    /// The button is a modifier: pressing it opens extra pages. A pages glyph
    /// in this colour stands where an empty action shows its dash (or leads an
    /// assigned action); a click on it opens the first page.
    pub modifier: Option<Color32>,
    pub selected: bool,
    /// Right column rows mirror the left: face on the left (nearest the
    /// drawing), function on the right.
    pub mirrored: bool,
    pub tooltip: &'a str,
}

/// Where a callout drew its pieces last frame, for the link lines.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PodGeometry {
    pub face: Rect,
    pub tag: Option<Rect>,
}

fn pod_key(key: &str) -> egui::Id {
    egui::Id::new(("niri-xmb-pod-geometry", key))
}

/// Pieces of the callout row recorded under `key` (its button code, or its
/// face text for rows without a code) in the current frame.
pub(crate) fn pod_geometry(ctx: &egui::Context, key: &str) -> Option<PodGeometry> {
    ctx.data(|data| data.get_temp::<PodGeometry>(pod_key(key)))
}

pub(crate) fn callout_row(ui: &mut Ui, callout: &Callout<'_>) -> CalloutOutcome {
    const HEIGHT: f32 = 24.0;
    const CHIP_GAP: f32 = 6.0;
    const CHIP_PAD: f32 = 7.0;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), HEIGHT),
        Sense::click_and_drag(),
    );
    if !callout.code.is_empty() {
        response.dnd_set_drag_payload(DragButton(callout.code.to_string()));
    }
    let drop_hover = drag_payload_present(ui.ctx())
        && ui
            .ctx()
            .pointer_interact_pos()
            .is_some_and(|pos| rect.contains(pos));
    let selected = callout.selected;
    let hovered = response.hovered();
    let fill = if selected || drop_hover {
        Color32::from_rgba_unmultiplied(116, 162, 255, 34)
    } else if hovered {
        Color32::from_rgba_unmultiplied(116, 162, 255, 18)
    } else {
        Color32::from_rgb(30, 35, 44)
    };
    let face_fill = if selected || drop_hover || hovered {
        fill
    } else {
        Color32::from_rgb(37, 43, 54)
    };
    let stroke = if selected || drop_hover {
        Stroke::new(1.2_f32, ACCENT)
    } else if hovered {
        Stroke::new(1.0_f32, Color32::from_rgb(96, 108, 128))
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    let text_color = if callout.dimmed {
        TEXT_DIM
    } else if callout.accent {
        ACCENT
    } else {
        TEXT
    };
    // The face is a key-cap sized chip; full text colour keeps it strong
    // without bolding a font the studio does not carry.
    let face_color = if callout.dimmed { TEXT_DIM } else { TEXT };
    let painter = ui.painter_at(rect);
    let face_galley = painter.layout_no_wrap(
        callout.face.to_string(),
        FontId::proportional(10.5),
        face_color,
    );
    let face_width = face_galley.size().x + 12.0;
    let chip_height = HEIGHT - 4.0;
    let chip_y = rect.top() + 2.0;
    let face_rect = if callout.mirrored {
        Rect::from_min_size(
            Pos2::new(rect.left(), chip_y),
            Vec2::new(face_width, chip_height),
        )
    } else {
        Rect::from_min_size(
            Pos2::new(rect.right() - face_width, chip_y),
            Vec2::new(face_width, chip_height),
        )
    };
    // A modifier's pages glyph stands where the em dash would be, and leads
    // an assigned action: it marks that a modset is bound to this button.
    let empty_main = callout.main == "—";
    let lead = match callout.modifier {
        Some(_) if empty_main => MOD_GLYPH,
        Some(_) => MOD_GLYPH + 4.0,
        None => 0.0,
    };
    let main_text = if callout.modifier.is_some() && empty_main {
        ""
    } else {
        callout.main
    };
    let main_galley = painter.layout_no_wrap(
        main_text.to_string(),
        FontId::proportional(11.5),
        text_color,
    );
    let badge_galley = callout
        .badge
        .map(|badge| painter.layout_no_wrap(badge.to_string(), FontId::proportional(9.0), WARN));
    let badge_width = badge_galley
        .as_ref()
        .map_or(0.0, |galley| galley.size().x + 10.0);
    let detail_galley = (!callout.detail.is_empty()).then(|| {
        painter.layout_no_wrap(
            callout.detail.to_string(),
            FontId::proportional(9.5),
            TEXT_DIM,
        )
    });
    // The function box is a short, fixed-cap chip pinned to the face chip.
    // Anchoring the pair keeps the row free of a long empty middle when the
    // text is short, and the cap keeps long Niri names from stretching it.
    const ACTION_MAX_WIDTH: f32 = 164.0;
    let detail_width = detail_galley.as_ref().map_or(0.0, |galley| galley.size().x);
    let far_edge = if callout.mirrored {
        rect.right() - (face_rect.right() + CHIP_GAP)
    } else {
        face_rect.left() - CHIP_GAP - rect.left()
    };
    let action_cap = ACTION_MAX_WIDTH.min(far_edge.max(18.0));
    let badge_extra = lead
        + if callout.badge.is_some() {
            badge_width + 6.0
        } else {
            0.0
        };
    let content_width = |main_width: f32, with_detail: bool| {
        let mut width = main_width + CHIP_PAD * 2.0 + badge_extra;
        if with_detail {
            width += detail_width + 6.0;
        }
        width
    };
    let main_font = FontId::proportional(11.5);
    let mut show_detail = detail_galley.is_some();
    let mut main_galley = main_galley;
    let mut action_width = content_width(main_galley.size().x, show_detail);
    if action_width > action_cap {
        show_detail = false;
        action_width = content_width(main_galley.size().x, false);
    }
    if action_width > action_cap {
        let max_main = (action_cap - CHIP_PAD * 2.0 - badge_extra).max(12.0);
        main_galley = elided_galley(&painter, main_text, main_font, text_color, max_main);
        action_width = content_width(main_galley.size().x, false);
    }
    let min_action_width = 30.0_f32.min(action_cap);
    let action_width = action_width
        .clamp(min_action_width, action_cap.max(min_action_width))
        .min(action_cap.max(1.0));
    let action_rect = if callout.mirrored {
        Rect::from_min_size(
            Pos2::new(face_rect.right() + CHIP_GAP, chip_y),
            Vec2::new(action_width, chip_height),
        )
    } else {
        Rect::from_min_size(
            Pos2::new(face_rect.left() - CHIP_GAP - action_width, chip_y),
            Vec2::new(action_width, chip_height),
        )
    };
    painter.rect(face_rect, 4.0, face_fill, stroke, StrokeKind::Inside);
    painter.galley(
        Pos2::new(
            face_rect.center().x - face_galley.size().x * 0.5,
            face_rect.center().y - face_galley.size().y * 0.5,
        ),
        face_galley,
        face_color,
    );
    painter.rect(action_rect, 4.0, fill, stroke, StrokeKind::Inside);
    let action_painter = painter.with_clip_rect(action_rect.intersect(painter.clip_rect()));
    let baseline_y = |galley: &egui::Galley| action_rect.center().y - galley.size().y * 0.5;
    let glyph_right = if callout.mirrored {
        // Nearest the face: badge, then detail, then the function text at
        // the far end.
        let mut cursor = action_rect.left() + CHIP_PAD;
        if let Some(galley) = &badge_galley {
            let size = galley.size() + Vec2::new(10.0, 3.0);
            let badge_rect = Rect::from_min_size(
                Pos2::new(cursor, action_rect.center().y - size.y * 0.5),
                size,
            );
            action_painter.rect(
                badge_rect,
                7.0,
                Color32::from_rgba_unmultiplied(230, 170, 70, 24),
                Stroke::new(1.0_f32, WARN),
                StrokeKind::Inside,
            );
            action_painter.galley(
                Pos2::new(
                    badge_rect.center().x - galley.size().x * 0.5,
                    badge_rect.center().y - galley.size().y * 0.5,
                ),
                galley.clone(),
                WARN,
            );
            cursor += badge_width + 6.0;
        }
        if show_detail && let Some(galley) = &detail_galley {
            action_painter.galley(
                Pos2::new(cursor, baseline_y(galley)),
                galley.clone(),
                TEXT_DIM,
            );
        }
        action_painter.galley(
            Pos2::new(
                action_rect.right() - CHIP_PAD - main_galley.size().x,
                baseline_y(&main_galley),
            ),
            main_galley.clone(),
            text_color,
        );
        Some(action_rect.right() - CHIP_PAD - main_galley.size().x - lead + MOD_GLYPH)
    } else {
        // Function text at the far end, then detail, then the badge nearest
        // the face.
        action_painter.galley(
            Pos2::new(
                action_rect.left() + CHIP_PAD + lead,
                baseline_y(&main_galley),
            ),
            main_galley.clone(),
            text_color,
        );
        let mut cursor = action_rect.right() - CHIP_PAD;
        if show_detail && let Some(galley) = &detail_galley {
            cursor -= detail_width;
            action_painter.galley(
                Pos2::new(cursor, baseline_y(galley)),
                galley.clone(),
                TEXT_DIM,
            );
            cursor -= 6.0;
        }
        if let Some(galley) = &badge_galley {
            let size = galley.size() + Vec2::new(10.0, 3.0);
            let badge_rect = Rect::from_min_size(
                Pos2::new(cursor - size.x, action_rect.center().y - size.y * 0.5),
                size,
            );
            action_painter.rect(
                badge_rect,
                7.0,
                Color32::from_rgba_unmultiplied(230, 170, 70, 24),
                Stroke::new(1.0_f32, WARN),
                StrokeKind::Inside,
            );
            action_painter.galley(
                Pos2::new(
                    badge_rect.center().x - galley.size().x * 0.5,
                    badge_rect.center().y - galley.size().y * 0.5,
                ),
                galley.clone(),
                WARN,
            );
        }
        Some(action_rect.left() + CHIP_PAD + MOD_GLYPH)
    };
    let tag_key = if callout.code.is_empty() {
        callout.face
    } else {
        callout.code
    };
    // The glyph marks the modifier; a double click on it shows the first page
    // the button opens.
    let tag_rect = callout.modifier.zip(glyph_right).map(|(color, right)| {
        let glyph = Rect::from_center_size(
            Pos2::new(right - MOD_GLYPH * 0.5, action_rect.center().y),
            Vec2::splat(MOD_GLYPH),
        );
        let hit = glyph.expand(3.0).intersect(action_rect);
        // The glyph has no click of its own: a single click selects the row
        // like anywhere else, and a double click on the glyph opens the page.
        let over = ui
            .ctx()
            .pointer_interact_pos()
            .is_some_and(|pos| hit.contains(pos));
        if over && response.double_clicked() {
            ui.ctx()
                .data_mut(|data| data.insert_temp(tag_click_id(), tag_key.to_string()));
        }
        let color = if over && response.hovered() {
            TEXT
        } else {
            color
        };
        super::icons::paint_pages(&painter, glyph, color);
        hit
    });
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            pod_key(if callout.code.is_empty() {
                callout.face
            } else {
                callout.code
            }),
            PodGeometry {
                face: face_rect,
                tag: tag_rect,
            },
        );
    });
    CalloutOutcome {
        response: if callout.tooltip.is_empty() {
            response
        } else {
            response.on_hover_text(callout.tooltip)
        },
    }
}

const MOD_GLYPH: f32 = 9.0;

/// Id of the temp value that holds the code of a clicked modifier tag.
fn tag_click_id() -> egui::Id {
    egui::Id::new("niri-xmb-modifier-tag-click")
}

/// The code of the modifier tag clicked this frame, if any.
pub(crate) fn take_tag_click(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|data| data.remove_temp::<String>(tag_click_id()))
}

/// Trim text to `max_width`, ending with ASCII dots. Long Niri names keep
/// their full form in the row tooltip; the painted box stays short.
pub(crate) fn elided_galley(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let full = painter.layout_no_wrap(text.to_string(), font.clone(), color);
    if full.size().x <= max_width || text.is_empty() {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut low = 0usize;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let candidate = chars[..mid].iter().collect::<String>() + "...";
        if painter
            .layout_no_wrap(candidate, font.clone(), color)
            .size()
            .x
            <= max_width
        {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let candidate = if low == 0 {
        "...".to_string()
    } else {
        chars[..low].iter().collect::<String>() + "..."
    };
    painter.layout_no_wrap(candidate, font, color)
}

/// A compact two-line cell for the strip under the drawing: the button label
/// on top and its function underneath, instead of a face chip beside a box.
pub(crate) fn stacked_callout(ui: &mut Ui, callout: &Callout<'_>) -> CalloutOutcome {
    const HEIGHT: f32 = 30.0;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), HEIGHT),
        Sense::click_and_drag(),
    );
    if !callout.code.is_empty() {
        response.dnd_set_drag_payload(DragButton(callout.code.to_string()));
    }
    let drop_hover = drag_payload_present(ui.ctx())
        && ui
            .ctx()
            .pointer_interact_pos()
            .is_some_and(|pos| rect.contains(pos));
    let fill = if callout.selected || drop_hover {
        Color32::from_rgba_unmultiplied(116, 162, 255, 60)
    } else if response.hovered() {
        Color32::from_rgba_unmultiplied(116, 162, 255, 18)
    } else {
        Color32::from_rgb(30, 35, 44)
    };
    let stroke = if callout.selected || drop_hover {
        Stroke::new(2.0_f32, ACCENT)
    } else if response.hovered() {
        Stroke::new(1.0_f32, Color32::from_rgb(96, 108, 128))
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    let painter = ui.painter_at(rect);
    painter.rect(rect, 4.0, fill, stroke, StrokeKind::Inside);
    let face_color = if callout.dimmed { TEXT_DIM } else { TEXT };
    let main_color = if callout.dimmed {
        TEXT_DIM
    } else if callout.accent {
        ACCENT
    } else {
        TEXT
    };
    painter.text(
        Pos2::new(rect.center().x, rect.top() + 8.5),
        Align2::CENTER_CENTER,
        callout.face,
        FontId::proportional(10.5),
        face_color,
    );
    let main_width = (rect.width() - 10.0).max(12.0);
    let main = elided_galley(
        &painter,
        callout.main,
        FontId::proportional(11.5),
        main_color,
        main_width,
    );
    painter.galley(
        Pos2::new(
            rect.center().x - main.size().x * 0.5,
            rect.top() + 21.0 - main.size().y * 0.5,
        ),
        main,
        main_color,
    );
    CalloutOutcome {
        response: if callout.tooltip.is_empty() {
            response
        } else {
            response.on_hover_text(callout.tooltip)
        },
    }
}

/// Painted mark on one arm of a cross callout. The studio font lacks the
/// DualShock shape glyphs (`△ ○ ✕ □`) and the D-pad arrows, so both are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CellMark {
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Triangle,
    Circle,
    Cross,
    Square,
    Letter(&'static str),
}

impl CellMark {
    /// The painted extent of this mark around its centre, inside the nominal
    /// square. Tests use it to keep every shape inside its cell.
    #[cfg(test)]
    pub(crate) fn bounds(self, center: Pos2, size: f32) -> Rect {
        let r = size * 0.5;
        let (half_w, half_h) = match self {
            Self::ArrowUp | Self::ArrowDown | Self::ArrowLeft | Self::ArrowRight => (r, r),
            Self::Triangle => (r, r * 0.9),
            Self::Circle => (r * 0.82, r * 0.82),
            Self::Cross => (r * 0.75, r * 0.75),
            Self::Square => (r * 0.8, r * 0.8),
            Self::Letter(_) => (r * 0.6, r * 0.85),
        };
        Rect::from_center_size(center, Vec2::new(half_w * 2.0, half_h * 2.0))
    }

    pub(crate) fn paint(self, painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
        let stroke = super::icons::stroke(painter, color);
        let r = size * 0.5;
        match self {
            Self::ArrowUp | Self::ArrowDown | Self::ArrowLeft | Self::ArrowRight => {
                let dir = match self {
                    Self::ArrowUp => Vec2::new(0.0, -1.0),
                    Self::ArrowDown => Vec2::new(0.0, 1.0),
                    Self::ArrowLeft => Vec2::new(-1.0, 0.0),
                    _ => Vec2::new(1.0, 0.0),
                };
                super::icons::paint_chevron(painter, center, dir, size * 0.78, color);
            }
            Self::Triangle => {
                let pts = vec![
                    center + Vec2::new(0.0, -r),
                    center + Vec2::new(r, r * 0.8),
                    center + Vec2::new(-r, r * 0.8),
                ];
                painter.add(egui::Shape::closed_line(pts, stroke));
            }
            Self::Circle => {
                painter.circle_stroke(center, r * 0.82, stroke);
            }
            Self::Cross => {
                let d = r * 0.68;
                painter.line_segment(
                    [center + Vec2::new(-d, -d), center + Vec2::new(d, d)],
                    stroke,
                );
                painter.line_segment(
                    [center + Vec2::new(d, -d), center + Vec2::new(-d, d)],
                    stroke,
                );
            }
            Self::Square => {
                painter.rect_stroke(
                    Rect::from_center_size(center, Vec2::splat(r * 1.55)),
                    1.5,
                    stroke,
                    StrokeKind::Inside,
                );
            }
            Self::Letter(letter) => {
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    letter,
                    FontId::proportional((size * 0.82).max(8.0)),
                    color,
                );
            }
        }
    }
}

/// One arm of a cross callout: its painted mark, short action, and state.
pub(crate) struct CrossCell<'a> {
    pub code: &'a str,
    pub mark: CellMark,
    pub action: &'a str,
    pub dimmed: bool,
    pub selected: bool,
}

/// A D-pad or face-button group: a four-cell cross with a painted mark and
/// the short action inside each cell, plus one summary line when the four
/// directions form a known set. The D-pad and the face group share this
/// geometry, so the two columns mirror each other.
pub(crate) struct CrossGroup<'a> {
    /// Group name, for example "D-pad" or "Face buttons".
    pub title: &'a str,
    /// Known-set summary; empty leaves the header to the title only.
    pub summary: &'a str,
    /// Visual order: up, left, right, down.
    pub cells: [CrossCell<'a>; 4],
    /// Right column groups put the painted mark on the left of each cell
    /// (nearest the drawing) and the action on the right; left groups mirror.
    pub mirrored: bool,
}

/// What a cross group produced: its response, the four cell rects in
/// visual order, the clicked cell index, and any payload dropped on a cell.
pub(crate) struct CrossOutcome {
    pub response: egui::Response,
    pub cell_rects: [Rect; 4],
    pub cell_ids: [egui::Id; 4],
    pub clicked: Option<usize>,
    pub dropped: Option<(usize, String)>,
    /// A button callout dropped on a cell; swaps the two assignments.
    pub button_dropped: Option<(usize, String)>,
    pub secondary_clicked: Option<usize>,
}

/// A button or an action is being dragged: both read as a drop target.
fn drag_payload_present(ctx: &egui::Context) -> bool {
    egui::DragAndDrop::payload::<DragAction>(ctx).is_some()
        || egui::DragAndDrop::payload::<DragButton>(ctx).is_some()
}

/// Take a released payload of type `T`. egui's take call consumes whatever
/// payload is held before trying to downcast it, so check the type first:
/// otherwise probing for `DragAction` silently eats a `DragButton`.
pub(crate) fn released_payload<T: 'static + Send + Sync>(
    ctx: &egui::Context,
    response: &egui::Response,
) -> Option<std::sync::Arc<T>> {
    if !response.contains_pointer()
        || !ctx.input(|input| input.pointer.any_released())
        || !egui::DragAndDrop::has_payload_of_type::<T>(ctx)
    {
        return None;
    }
    egui::DragAndDrop::take_payload::<T>(ctx)
}

/// Draw the group and report what the user did with it.
pub(crate) fn cross_group(ui: &mut Ui, group: &CrossGroup<'_>) -> CrossOutcome {
    const HEADER: f32 = 15.0;
    const ROW: f32 = 25.0;
    const GAP: f32 = 5.0;
    const PAD: f32 = 6.0;
    const CENTRE: f32 = 10.0;
    // The group is content-sized and sits against the controller side of its
    // column, like the callout rows, instead of stretching across it.
    const CELL_W: f32 = 112.0;
    /// Width of the mark button and the gap before the function button.
    const MARK_W: f32 = 24.0;
    const MARK_GAP: f32 = 4.0;
    let available = ui.available_width();
    let width = (CELL_W * 2.0 + CENTRE + PAD * 2.0).min(available);
    let height = HEADER + ROW * 3.0 + GAP * 2.0;
    let (row, _) = ui.allocate_exact_size(Vec2::new(available, height), Sense::hover());
    let rect = if group.mirrored {
        Rect::from_min_size(row.min, Vec2::new(width, height))
    } else {
        Rect::from_min_size(
            Pos2::new(row.right() - width, row.top()),
            Vec2::new(width, height),
        )
    };
    let group_response = ui.interact(
        rect,
        ui.id().with(("cross-group", group.title)),
        Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        5.0,
        FIELD_BG,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(rect.left() + PAD, rect.top() + 4.0),
        Align2::LEFT_TOP,
        group.title,
        FontId::proportional(9.5),
        TEXT_MUTED,
    );
    if !group.summary.is_empty() {
        painter.text(
            Pos2::new(rect.right() - PAD, rect.top() + 4.0),
            Align2::RIGHT_TOP,
            group.summary,
            FontId::proportional(9.5),
            TEXT_DIM,
        );
    }
    let cell_w = ((width - PAD * 2.0 - CENTRE) * 0.5).max(60.0);
    let left_x = rect.left() + PAD;
    let right_x = rect.right() - PAD - cell_w;
    let top_y = rect.top() + HEADER;
    let middle_y = top_y + ROW + GAP;
    let bottom_y = middle_y + ROW + GAP;
    let cell_rects = [
        Rect::from_min_size(
            Pos2::new(rect.center().x - cell_w * 0.5, top_y),
            Vec2::new(cell_w, ROW),
        ),
        Rect::from_min_size(Pos2::new(left_x, middle_y), Vec2::new(cell_w, ROW)),
        Rect::from_min_size(Pos2::new(right_x, middle_y), Vec2::new(cell_w, ROW)),
        Rect::from_min_size(
            Pos2::new(rect.center().x - cell_w * 0.5, bottom_y),
            Vec2::new(cell_w, ROW),
        ),
    ];
    let mut clicked = None;
    let mut dropped = None;
    let mut button_dropped = None;
    let mut secondary_clicked = None;
    let mut cell_ids = [egui::Id::NULL; 4];
    for (index, (cell, cell_rect)) in group.cells.iter().zip(cell_rects.iter()).enumerate() {
        let response = ui.interact(
            *cell_rect,
            ui.id().with(("cross-cell", group.title, index)),
            Sense::click_and_drag(),
        );
        cell_ids[index] = response.id;
        if !cell.code.is_empty() {
            response.dnd_set_drag_payload(DragButton(cell.code.to_string()));
        }
        if let Some(action) = released_payload::<DragAction>(ui.ctx(), &response) {
            dropped = Some((index, action.0.clone()));
        } else if let Some(button) = released_payload::<DragButton>(ui.ctx(), &response) {
            button_dropped = Some((index, button.0.clone()));
        }
        let drop_hover = drag_payload_present(ui.ctx())
            && ui
                .ctx()
                .pointer_interact_pos()
                .is_some_and(|pos| cell_rect.contains(pos));
        let selected = cell.selected;
        // Two separate buttons, as in the callout rows: the mark of the
        // physical button on the controller side, a gap, then the function
        // assigned to it. One hit rect covers both.
        let lit = selected || drop_hover;
        let hovered = response.hovered();
        let stroke = if lit {
            Stroke::new(1.2_f32, ACCENT)
        } else if hovered {
            Stroke::new(1.0_f32, Color32::from_rgb(220, 230, 245))
        } else {
            Stroke::new(1.0_f32, BORDER)
        };
        let box_fill = |base: Color32| {
            if lit {
                Color32::from_rgba_unmultiplied(116, 162, 255, 34)
            } else if hovered {
                Color32::from_rgba_unmultiplied(116, 162, 255, 18)
            } else {
                base
            }
        };
        let (mark_rect, action_rect) = if group.mirrored {
            (
                Rect::from_min_size(cell_rect.min, Vec2::new(MARK_W, ROW)),
                Rect::from_min_max(
                    Pos2::new(cell_rect.left() + MARK_W + MARK_GAP, cell_rect.top()),
                    cell_rect.max,
                ),
            )
        } else {
            (
                Rect::from_min_size(
                    Pos2::new(cell_rect.right() - MARK_W, cell_rect.top()),
                    Vec2::new(MARK_W, ROW),
                ),
                Rect::from_min_max(
                    cell_rect.min,
                    Pos2::new(cell_rect.right() - MARK_W - MARK_GAP, cell_rect.bottom()),
                ),
            )
        };
        let cell_painter = ui.painter_at(*cell_rect);
        cell_painter.rect(
            mark_rect,
            4.0,
            box_fill(Color32::from_rgb(37, 43, 54)),
            stroke,
            StrokeKind::Inside,
        );
        cell_painter.rect(
            action_rect,
            4.0,
            box_fill(Color32::from_rgb(30, 35, 44)),
            stroke,
            StrokeKind::Inside,
        );
        let text_color = if cell.dimmed {
            TEXT_DIM
        } else if selected {
            Color32::WHITE
        } else {
            TEXT
        };
        cell.mark
            .paint(&cell_painter, mark_rect.center(), 13.0, text_color);
        let text_width = (action_rect.width() - 12.0).max(8.0);
        let galley = elided_galley(
            &cell_painter,
            cell.action,
            FontId::proportional(9.5),
            text_color,
            text_width,
        );
        cell_painter.galley(
            Pos2::new(
                action_rect.left() + 6.0,
                action_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_color,
        );
        if response.clicked() {
            clicked = Some(index);
        }
        if response.secondary_clicked() {
            secondary_clicked = Some(index);
        }
    }
    CrossOutcome {
        response: group_response,
        cell_rects,
        cell_ids,
        clicked,
        dropped,
        button_dropped,
        secondary_clicked,
    }
}

#[cfg(test)]
mod cross_group_tests {
    use super::*;

    #[test]
    fn every_painted_mark_stays_inside_its_cell_box() {
        let center = Pos2::new(100.0, 50.0);
        for mark in [
            CellMark::ArrowUp,
            CellMark::ArrowDown,
            CellMark::ArrowLeft,
            CellMark::ArrowRight,
            CellMark::Triangle,
            CellMark::Circle,
            CellMark::Cross,
            CellMark::Square,
            CellMark::Letter("Y"),
        ] {
            let bounds = mark.bounds(center, 13.0);
            assert_eq!(bounds.center(), center, "{mark:?} is not centred");
            // A 26 px cell leaves the mark 6.5 px of margin on each side.
            assert!(
                bounds.width() <= 13.0 && bounds.height() <= 13.0,
                "{mark:?} overflows its mark square: {bounds:?}"
            );
            assert!(bounds.width() > 3.0 && bounds.height() > 3.0);
        }
    }
}
