//! Versioned Desktop / Niri icon packs.
//!
//! The packs are the single source of truth for these icons: the dock
//! paints from them and the tests validate them. `dock.rs` used to keep a
//! separate orientation table for tests next to hardcoded paint flags, and
//! the two drifted (window icons stayed stacked while the table said
//! left/right). Nothing outside this module needs the pack schema.
//!
//! Pack layout (`assets/icons/<pack>/desktop.json`) supports stacked,
//! side, screens, grid and close pairs. `target` is where the big rectangle
//! lies. Move actions reuse the focus spec and add a shaft arrow inside the
//! big rectangle pointing at it.

use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};
use std::collections::BTreeMap;
use std::sync::OnceLock;

const DEFAULT_PACK: &str = include_str!("../../../../assets/icons/default/desktop.json");

/// Chip icon box width; the painted height is `ICON_BOX * 0.6`, matching the
/// previous hand-rolled geometry so chip widths do not shift.
pub(super) const ICON_BOX: f32 = 24.0;

/// Pair axis, as painted. `None` for the single-frame icons.
/// Test-only observability over the same pack the renderer reads.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PairAxis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Top,
    Bottom,
    Left,
    Right,
}

impl Target {
    fn direction(self) -> Vec2 {
        match self {
            Self::Top => Vec2::new(0.0, -1.0),
            Self::Bottom => Vec2::new(0.0, 1.0),
            Self::Left => Vec2::new(-1.0, 0.0),
            Self::Right => Vec2::new(1.0, 0.0),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct IconSpec {
    layout: String,
    target: Option<Target>,
    padding: f32,
}

struct Pack {
    specs: BTreeMap<String, IconSpec>,
}

fn parse_pack(json: &str) -> Pack {
    let value: serde_json::Value =
        serde_json::from_str(json).expect("icon pack must be valid JSON");
    let mut specs = BTreeMap::new();
    let objects = value["specs"]
        .as_object()
        .expect("icon pack must have a specs object");
    for (id, spec) in objects {
        let layout = spec["layout"].as_str().unwrap_or_default().to_string();
        let target = match spec["target"].as_str().unwrap_or_default() {
            "top" => Some(Target::Top),
            "bottom" => Some(Target::Bottom),
            "left" => Some(Target::Left),
            "right" => Some(Target::Right),
            _ => None,
        };
        let padding = spec["padding"].as_f64().unwrap_or(0.0) as f32;
        specs.insert(
            id.clone(),
            IconSpec {
                layout,
                target,
                padding,
            },
        );
    }
    Pack { specs }
}

fn default_pack() -> &'static Pack {
    static PACK: OnceLock<Pack> = OnceLock::new();
    PACK.get_or_init(|| parse_pack(DEFAULT_PACK))
}

/// The pack spec id for an action, plus whether it is a move action.
/// `None` only for actions outside the painted families.
pub(super) fn spec_id(action: &str) -> Option<(&'static str, bool)> {
    let (id, moved) = match action {
        "niri.focus-workspace-prev" => ("workspace-prev", false),
        "niri.focus-workspace-next" => ("workspace-next", false),
        "niri.focus-window-prev" => ("window-prev", false),
        "niri.focus-window-next" => ("window-next", false),
        "niri.focus-monitor-prev" => ("monitor-prev", false),
        "niri.focus-monitor-next" => ("monitor-next", false),
        "niri.move-window-workspace-prev" => ("workspace-prev", true),
        "niri.move-window-workspace-next" => ("workspace-next", true),
        "niri.move-column-left" => ("column-left", true),
        "niri.move-column-right" => ("column-right", true),
        "niri.move-window-monitor-prev" => ("monitor-prev", true),
        "niri.move-window-monitor-next" => ("monitor-next", true),
        "niri.toggle-overview" | "xmb.open" => ("overview", false),
        "niri.close-window" => ("close", false),
        _ => return None,
    };
    Some((id, moved))
}

pub(super) fn spec(spec_id: &str) -> Option<&'static IconSpec> {
    default_pack().specs.get(spec_id)
}

/// Parse an extra pack (same schema) for validation or future switching.
#[cfg(test)]
pub(super) fn parse_extra_pack(json: &str) -> BTreeMap<String, IconSpec> {
    parse_pack(json).specs
}

/// Axis the pair is painted on, as the renderer lays it out.
#[cfg(test)]
pub(super) fn axis(spec_id: &str) -> Option<PairAxis> {
    match spec(spec_id)?.layout.as_str() {
        "stacked" => Some(PairAxis::Vertical),
        "side" | "screens" => Some(PairAxis::Horizontal),
        _ => None,
    }
}

/// Direction of the large rectangle from the small one.
pub(super) fn big_direction(spec_id: &str) -> Option<Vec2> {
    spec(spec_id)?.target.map(Target::direction)
}

/// An open shaft arrow: a line plus two head strokes, like `->`.
fn paint_shaft_arrow(painter: &Painter, rect: Rect, direction: Vec2, color: Color32) {
    let stroke = Stroke::new(1.0_f32, color);
    let center = rect.center();
    let half = Vec2::new(
        (rect.width() * 0.5 - 1.0).max(1.0),
        (rect.height() * 0.5 - 1.0).max(1.0),
    );
    let along = Vec2::new(direction.x * half.x, direction.y * half.y);
    let start = center - along;
    let end = center + along;
    let head = (rect.width().min(rect.height()) * 0.32).max(1.5);
    let side = Vec2::new(-direction.y, direction.x) * head;
    painter.line_segment([start, end], stroke);
    painter.line_segment([end, end - direction * head + side * 0.8], stroke);
    painter.line_segment([end, end - direction * head - side * 0.8], stroke);
}

fn paint_pair(painter: &Painter, area: Rect, spec: &IconSpec, stroke: Stroke) -> Rect {
    let target = spec.target.expect("pair specs need a target");
    match spec.layout.as_str() {
        "stacked" => {
            let big_height = area.height() * 0.58;
            let small_height = area.height() * 0.28;
            let small_width = area.width() * 0.56;
            let small_x = area.left() + area.width() * 0.22;
            let (big, small) = match target {
                Target::Top => (
                    Rect::from_min_size(area.min, Vec2::new(area.width(), big_height)),
                    Rect::from_min_size(
                        Pos2::new(small_x, area.bottom() - small_height),
                        Vec2::new(small_width, small_height),
                    ),
                ),
                _ => (
                    Rect::from_min_size(
                        Pos2::new(area.left(), area.bottom() - big_height),
                        Vec2::new(area.width(), big_height),
                    ),
                    Rect::from_min_size(
                        area.min + Vec2::new(area.width() * 0.22, 0.0),
                        Vec2::new(small_width, small_height),
                    ),
                ),
            };
            painter.rect_stroke(big, 1.0, stroke, StrokeKind::Inside);
            painter.rect_stroke(small, 1.0, stroke, StrokeKind::Inside);
            big
        }
        "side" => {
            let area = Rect::from_min_max(
                Pos2::new(area.left() + spec.padding, area.top()),
                Pos2::new(area.right() - spec.padding, area.bottom()),
            );
            let big_width = area.width() * 0.58;
            let small_width = area.width() * 0.28;
            let small_height = area.height() * 0.56;
            let small_y = area.top() + area.height() * 0.22;
            let (big, small, separator_x) = match target {
                Target::Left => (
                    Rect::from_min_size(area.min, Vec2::new(big_width, area.height())),
                    Rect::from_min_size(
                        Pos2::new(area.right() - small_width, small_y),
                        Vec2::new(small_width, small_height),
                    ),
                    area.left() + big_width + (area.width() - big_width - small_width) * 0.5,
                ),
                _ => (
                    Rect::from_min_size(
                        Pos2::new(area.right() - big_width, area.top()),
                        Vec2::new(big_width, area.height()),
                    ),
                    Rect::from_min_size(
                        Pos2::new(area.left(), small_y),
                        Vec2::new(small_width, small_height),
                    ),
                    area.left() + small_width + (area.width() - big_width - small_width) * 0.5,
                ),
            };
            painter.rect_stroke(big, 1.0, stroke, StrokeKind::Inside);
            painter.rect_stroke(small, 1.0, stroke, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(separator_x, area.top()),
                    Pos2::new(separator_x, area.bottom()),
                ],
                stroke,
            );
            big
        }
        "screens" => {
            let big_width = area.width() * 0.56;
            let small_width = area.width() * 0.30;
            let big_height = area.height() * 0.62;
            let small_height = area.height() * 0.46;
            let small_y = area.top() + (big_height - small_height) * 0.5;
            let (big, small) = match target {
                Target::Left => (
                    Rect::from_min_size(area.min, Vec2::new(big_width, big_height)),
                    Rect::from_min_size(
                        Pos2::new(area.right() - small_width, small_y),
                        Vec2::new(small_width, small_height),
                    ),
                ),
                _ => (
                    Rect::from_min_size(
                        Pos2::new(area.right() - big_width, area.top()),
                        Vec2::new(big_width, big_height),
                    ),
                    Rect::from_min_size(
                        Pos2::new(area.left(), small_y),
                        Vec2::new(small_width, small_height),
                    ),
                ),
            };
            let base_y = area.bottom() - 0.5;
            for screen in [big, small] {
                painter.rect_stroke(screen, 1.0, stroke, StrokeKind::Inside);
                let base_width = (screen.width() * 0.52).max(2.0);
                painter.line_segment(
                    [
                        Pos2::new(screen.center().x, screen.bottom()),
                        Pos2::new(screen.center().x, base_y),
                    ],
                    stroke,
                );
                painter.line_segment(
                    [
                        Pos2::new(screen.center().x - base_width * 0.5, base_y),
                        Pos2::new(screen.center().x + base_width * 0.5, base_y),
                    ],
                    stroke,
                );
            }
            big
        }
        _ => Rect::NOTHING,
    }
}

/// 2x2 grid of small rectangles, not nested frames.
fn paint_grid(painter: &Painter, area: Rect, stroke: Stroke) {
    let gap = 1.5;
    let cell_width = (area.width() - gap) * 0.5;
    let cell_height = (area.height() - gap) * 0.5;
    for row in 0..2 {
        for column in 0..2 {
            let min = Pos2::new(
                area.left() + column as f32 * (cell_width + gap),
                area.top() + row as f32 * (cell_height + gap),
            );
            painter.rect_stroke(
                Rect::from_min_size(min, Vec2::new(cell_width, cell_height)),
                1.0,
                stroke,
                StrokeKind::Inside,
            );
        }
    }
}

fn paint_close(painter: &Painter, area: Rect, stroke: Stroke) {
    let frame = area.shrink(1.0);
    painter.rect_stroke(frame, 1.0, stroke, StrokeKind::Inside);
    let inset = frame.size() * 0.28;
    let corners = [
        (frame.left_top() + inset, frame.right_bottom() - inset),
        (
            frame.right_top() + Vec2::new(-inset.x, inset.y),
            frame.left_bottom() + Vec2::new(inset.x, -inset.y),
        ),
    ];
    for (a, b) in corners {
        painter.line_segment([a, b], stroke);
    }
}

/// Paint a Desktop / Niri action icon. The move family reuses the focus
/// spec and adds a shaft arrow inside the big rectangle.
pub(super) fn paint(painter: &Painter, rect: Rect, action: &str, color: Color32) {
    let Some((id, moved)) = spec_id(action) else {
        return;
    };
    let Some(spec) = spec(id) else { return };
    let stroke = Stroke::new(1.0_f32, color);
    let area = rect.shrink(1.0);
    let big = match spec.layout.as_str() {
        "grid" => {
            paint_grid(painter, area, stroke);
            Rect::NOTHING
        }
        "close" => {
            paint_close(painter, area, stroke);
            Rect::NOTHING
        }
        _ => paint_pair(painter, area, spec, stroke),
    };
    // The move arrow is drawn inside the large rectangle.
    if moved && let Some(direction) = big_direction(id) {
        paint_shaft_arrow(painter, big.shrink(2.5), direction, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_covers_every_painted_action_and_nothing_else() {
        let actions = super::super::DESKTOP_ACTIONS;
        let specs = parse_extra_pack(DEFAULT_PACK);
        for action in actions {
            let (id, _) = spec_id(action).unwrap_or_else(|| panic!("{action} has no pack spec"));
            assert!(
                specs.contains_key(id),
                "{action} maps to missing pack spec {id}"
            );
        }
        for id in specs.keys() {
            assert!(
                actions
                    .iter()
                    .any(|action| spec_id(action).is_some_and(|(mapped, _)| mapped == id.as_str())),
                "pack spec {id} is unused"
            );
        }
    }

    #[test]
    fn pair_specs_carry_a_target_and_valid_layout() {
        for (id, spec) in parse_extra_pack(DEFAULT_PACK) {
            assert!(
                matches!(
                    spec.layout.as_str(),
                    "stacked" | "side" | "screens" | "grid" | "close"
                ),
                "{id} has an unknown layout"
            );
            let needs_target = matches!(spec.layout.as_str(), "stacked" | "side" | "screens");
            assert_eq!(
                spec.target.is_some(),
                needs_target,
                "{id} target presence must match its layout"
            );
        }
    }

    #[test]
    fn windows_and_columns_lie_left_right() {
        for action in [
            "niri.focus-window-prev",
            "niri.focus-window-next",
            "niri.move-column-left",
            "niri.move-column-right",
        ] {
            let (id, _) = spec_id(action).unwrap();
            assert_eq!(axis(id), Some(PairAxis::Horizontal), "{action} axis");
        }
        let (prev, _) = spec_id("niri.focus-window-prev").unwrap();
        let (next, _) = spec_id("niri.focus-window-next").unwrap();
        assert_eq!(big_direction(prev), Some(Vec2::new(-1.0, 0.0)));
        assert_eq!(big_direction(next), Some(Vec2::new(1.0, 0.0)));
    }

    #[test]
    fn monitors_have_no_up_down_direction() {
        for action in [
            "niri.focus-monitor-prev",
            "niri.focus-monitor-next",
            "niri.move-window-monitor-prev",
            "niri.move-window-monitor-next",
        ] {
            let (id, _) = spec_id(action).unwrap();
            assert_eq!(axis(id), Some(PairAxis::Horizontal), "{action} axis");
            assert!(
                !matches!(big_direction(id), Some(direction) if direction.y != 0.0),
                "{action} must not point up or down"
            );
        }
    }
}
