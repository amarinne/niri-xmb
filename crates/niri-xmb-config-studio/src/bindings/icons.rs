//! Versioned Desktop / Niri icon packs.
//!
//! The packs are the single source of truth for these icons: the dock
//! paints from them and the tests validate them. `dock.rs` used to keep a
//! separate orientation table for tests next to hardcoded paint flags, and
//! the two drifted (window icons stayed stacked while the table said
//! left/right). Nothing outside this module needs the pack schema.
//!
//! Pack layout (`assets/icons/<pack>/desktop.json`) supports stacked,
//! side, screens, grid and close icons. A pair icon draws two frames and
//! fills the `target` frame, the one the action goes to. Move actions reuse
//! the focus spec and add a chevron in the target frame. `titled` frames
//! carry a title bar, which marks a window.

use crate::widgets::icons::{dim, paint_chevron, paint_frame, stroke, tint};
use eframe::egui::{Color32, Painter, Pos2, Rect, StrokeKind, Vec2};
use std::collections::BTreeMap;
use std::sync::OnceLock;

const DEFAULT_PACK: &str = include_str!("../../../../assets/icons/default/desktop.json");

/// Side of the square icon box in a chip.
pub(super) const ICON_BOX: f32 = 16.0;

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
    titled: bool,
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
        let titled = spec["titled"].as_bool().unwrap_or(false);
        specs.insert(
            id.clone(),
            IconSpec {
                layout,
                target,
                titled,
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

/// Frame colour for the frame an action does not go to.
const QUIET: u8 = 150;

/// Two frames laid out on an axis; the target frame is the larger one and is
/// filled. Returns the target frame's rect.
fn paint_pair(painter: &Painter, area: Rect, spec: &IconSpec, color: Color32) -> Rect {
    let target = spec.target.expect("pair specs need a target");
    let quiet = dim(color, QUIET);
    match spec.layout.as_str() {
        "stacked" => {
            // Workspaces: two wide bars, one above the other.
            let height = 5.6;
            let top = Rect::from_min_size(
                Pos2::new(area.left(), area.top() + 1.2),
                Vec2::new(area.width(), height),
            );
            let bottom = Rect::from_min_size(
                Pos2::new(area.left(), area.bottom() - 1.2 - height),
                Vec2::new(area.width(), height),
            );
            let (big, small) = if target == Target::Top {
                (top, bottom)
            } else {
                (bottom, top)
            };
            paint_frame(painter, small, 1.8, quiet, false, false);
            paint_frame(painter, big, 1.8, color, true, false);
            big
        }
        "side" => {
            // Windows and columns: two tall frames side by side.
            let height = area.height() - 2.0;
            let big_width = 7.6;
            let small_width = 4.6;
            let gap = 2.0;
            let width = big_width + small_width + gap;
            let left = area.center().x - width * 0.5;
            let top = area.top() + 1.0;
            let (big, small) = if target == Target::Left {
                (
                    Rect::from_min_size(Pos2::new(left, top), Vec2::new(big_width, height)),
                    Rect::from_min_size(
                        Pos2::new(left + big_width + gap, top),
                        Vec2::new(small_width, height),
                    ),
                )
            } else {
                (
                    Rect::from_min_size(
                        Pos2::new(left + small_width + gap, top),
                        Vec2::new(big_width, height),
                    ),
                    Rect::from_min_size(Pos2::new(left, top), Vec2::new(small_width, height)),
                )
            };
            paint_frame(painter, small, 1.8, quiet, false, spec.titled);
            paint_frame(painter, big, 1.8, color, true, spec.titled);
            big
        }
        "screens" => {
            // Monitors: two screens with a stand each.
            let big_size = Vec2::new(8.6, 6.4);
            let small_size = Vec2::new(5.4, 4.4);
            let gap = 1.8;
            let left = area.center().x - (big_size.x + small_size.x + gap) * 0.5;
            let top = area.top() + 2.0;
            let (big, small) = if target == Target::Left {
                (
                    Rect::from_min_size(Pos2::new(left, top), big_size),
                    Rect::from_min_size(Pos2::new(left + big_size.x + gap, top + 1.0), small_size),
                )
            } else {
                (
                    Rect::from_min_size(Pos2::new(left + small_size.x + gap, top), big_size),
                    Rect::from_min_size(Pos2::new(left, top + 1.0), small_size),
                )
            };
            for (screen, tone, filled) in [(small, quiet, false), (big, color, true)] {
                paint_frame(painter, screen, 1.6, tone, filled, false);
                let base = screen.bottom() + 2.6;
                painter.line_segment(
                    [
                        Pos2::new(screen.center().x, screen.bottom()),
                        Pos2::new(screen.center().x, base),
                    ],
                    stroke(tone),
                );
                let half = (screen.width() * 0.3).max(1.6);
                painter.line_segment(
                    [
                        Pos2::new(screen.center().x - half, base),
                        Pos2::new(screen.center().x + half, base),
                    ],
                    stroke(tone),
                );
            }
            big
        }
        _ => Rect::NOTHING,
    }
}

/// 2x2 grid of rounded squares: every window at once.
fn paint_grid(painter: &Painter, area: Rect, color: Color32) {
    let gap = 2.0;
    let side = (area.width().min(area.height()) - gap - 2.0) * 0.5;
    let origin = area.center() - Vec2::splat(side + gap * 0.5);
    for row in 0..2 {
        for column in 0..2 {
            let min = origin + Vec2::new(column as f32, row as f32) * (side + gap);
            let cell = Rect::from_min_size(min, Vec2::splat(side));
            painter.rect_stroke(cell, 1.6, stroke(color), StrokeKind::Inside);
        }
    }
}

/// A window frame with a cross: close the window.
fn paint_close(painter: &Painter, area: Rect, color: Color32) {
    let frame = area.shrink2(Vec2::new(0.5, 1.5));
    painter.rect_filled(frame, 2.0, tint(color));
    painter.rect_stroke(frame, 2.0, stroke(color), StrokeKind::Inside);
    let center = frame.center();
    let reach = 2.6;
    for (a, b) in [
        (Vec2::new(-reach, -reach), Vec2::new(reach, reach)),
        (Vec2::new(reach, -reach), Vec2::new(-reach, reach)),
    ] {
        painter.line_segment([center + a, center + b], stroke(color));
    }
}

/// Paint a Desktop / Niri action icon in a square `rect`. The move family
/// reuses the focus spec and adds a chevron in the target frame.
pub(super) fn paint(painter: &Painter, rect: Rect, action: &str, color: Color32) {
    let Some((id, moved)) = spec_id(action) else {
        return;
    };
    let Some(spec) = spec(id) else { return };
    let area = Rect::from_center_size(rect.center(), Vec2::splat(ICON_BOX));
    let big = match spec.layout.as_str() {
        "grid" => {
            paint_grid(painter, area, color);
            Rect::NOTHING
        }
        "close" => {
            paint_close(painter, area, color);
            Rect::NOTHING
        }
        _ => paint_pair(painter, area, spec, color),
    };
    if moved && let Some(direction) = big_direction(id) {
        let spot = if spec.titled {
            big.center() + Vec2::new(0.0, 1.6)
        } else {
            big.center()
        };
        paint_chevron(painter, spot, direction, 3.6, color);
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
