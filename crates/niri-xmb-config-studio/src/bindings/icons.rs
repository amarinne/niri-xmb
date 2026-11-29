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
//! the focus spec and add an arrowhead in the target frame. `unequal` side
//! frames have different widths, which marks windows as tiles.

use crate::widgets::icons::{Grid, dim};
use eframe::egui::{Color32, Painter, Rect, Vec2};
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
    unequal: bool,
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
        let unequal = spec["unequal"].as_bool().unwrap_or(false);
        specs.insert(
            id.clone(),
            IconSpec {
                layout,
                target,
                unequal,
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
        "niri.toggle-overview" | "xmb.toggle" => ("overview", false),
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

/// Opacity of the frame an action does not go to.
const QUIET: u8 = 160;
/// Dark ink for marks drawn on a solid frame.
const INK: Color32 = crate::style::SURFACE_TRAY_ALT;

/// A frame in grid coordinates: left, top, right, bottom.
type Bounds = (f32, f32, f32, f32);

fn mirror((x0, y0, x1, y1): Bounds) -> Bounds {
    (16.0 - x1, y0, 16.0 - x0, y1)
}

fn center((x0, y0, x1, y1): Bounds) -> (f32, f32) {
    ((x0 + x1) * 0.5, (y0 + y1) * 0.5)
}

/// Two frames on an axis. The target frame is solid and the other one is an
/// outline, so the direction reads without any detail. Returns the target.
fn paint_pair(painter: &Painter, grid: Grid, spec: &IconSpec, color: Color32) -> Bounds {
    let target = spec.target.expect("pair specs need a target");
    let quiet = dim(color, QUIET);
    match spec.layout.as_str() {
        "stacked" => {
            // Workspaces: two wide bars, one above the other.
            let top = (1.0, 2.0, 15.0, 7.0);
            let bottom = (1.0, 9.0, 15.0, 14.0);
            let (big, small) = if target == Target::Top {
                (top, bottom)
            } else {
                (bottom, top)
            };
            grid.frame(painter, small, quiet);
            grid.fill(painter, big, color);
            big
        }
        "side" => {
            // Windows are tiles of unequal width, columns are equal.
            let (big, small) = if spec.unequal {
                ((2.0, 1.5, 9.0, 14.5), (11.0, 1.5, 14.5, 14.5))
            } else {
                ((1.5, 1.5, 7.0, 14.5), (9.0, 1.5, 14.5, 14.5))
            };
            let (big, small) = if target == Target::Left {
                (big, small)
            } else {
                (mirror(big), mirror(small))
            };
            grid.frame(painter, small, quiet);
            grid.fill(painter, big, color);
            big
        }
        "screens" => {
            // Monitors: a screen over a short base, twice.
            let (big, small) = ((1.0, 2.5, 9.0, 9.5), (10.5, 4.5, 15.0, 9.5));
            let (big, small) = if target == Target::Left {
                (big, small)
            } else {
                (mirror(big), mirror(small))
            };
            for (screen, tone, solid) in [(small, quiet, false), (big, color, true)] {
                if solid {
                    grid.fill(painter, screen, tone);
                } else {
                    grid.frame(painter, screen, tone);
                }
                let (x0, _, x1, y1) = screen;
                let inset = ((x1 - x0) * 0.25).max(1.0);
                grid.fill(painter, (x0 + inset, y1 + 1.5, x1 - inset, y1 + 3.0), tone);
            }
            big
        }
        _ => (0.0, 0.0, 0.0, 0.0),
    }
}

/// Four solid tiles: every window at once.
fn paint_grid(painter: &Painter, grid: Grid, color: Color32) {
    for bounds in [
        (1.5, 1.5, 7.0, 7.0),
        (9.0, 1.5, 14.5, 7.0),
        (1.5, 9.0, 7.0, 14.5),
        (9.0, 9.0, 14.5, 14.5),
    ] {
        grid.fill(painter, bounds, color);
    }
}

/// A window frame with a cross: close the window.
fn paint_close(painter: &Painter, grid: Grid, color: Color32) {
    grid.frame(painter, (1.0, 2.5, 15.0, 13.5), color);
    grid.line(painter, (5.5, 5.5), (10.5, 10.5), color);
    grid.line(painter, (10.5, 5.5), (5.5, 10.5), color);
}

/// Paint a Desktop / Niri action icon in a square `rect`. The move family
/// reuses the focus spec and adds an arrowhead in the target frame.
pub(super) fn paint(painter: &Painter, rect: Rect, action: &str, color: Color32) {
    let Some((id, moved)) = spec_id(action) else {
        return;
    };
    let Some(spec) = spec(id) else { return };
    let grid = Grid::centered(painter, rect.center(), ICON_BOX);
    let target = match spec.layout.as_str() {
        "grid" => {
            paint_grid(painter, grid, color);
            return;
        }
        "close" => {
            paint_close(painter, grid, color);
            return;
        }
        _ => paint_pair(painter, grid, spec, color),
    };
    if moved && let Some(direction) = big_direction(id) {
        grid.arrowhead(painter, center(target), direction, 4.0, INK);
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

    /// Every solid part of every icon must start and end on a physical
    /// pixel, at the scales the studio runs at, wherever the icon sits. A
    /// part on a fractional pixel blurs and makes uneven edges.
    #[test]
    fn icon_parts_land_on_whole_pixels() {
        use eframe::egui::{self, Pos2};
        for ppp in [1.0_f32, 1.2, 1.5, 2.0] {
            for (offset_x, offset_y) in [(0.0_f32, 0.0_f32), (13.37, 7.71)] {
                for action in super::super::DESKTOP_ACTIONS.iter().chain(&["xmb.toggle"]) {
                    let ctx = egui::Context::default();
                    let input = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
                        ..Default::default()
                    };
                    ctx.set_pixels_per_point(ppp);
                    let output = ctx.run(input, |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let rect = Rect::from_min_size(
                                Pos2::new(40.0 + offset_x, 40.0 + offset_y),
                                Vec2::splat(ICON_BOX),
                            );
                            paint(ui.painter(), rect, action, Color32::WHITE);
                        });
                    });
                    let whole = |value: f32| ((value * ppp) - (value * ppp).round()).abs() < 0.01;
                    let mut parts = 0;
                    for clipped in output.shapes {
                        // Only the icon's solid parts are of interest; the
                        // panel background is a rect too, so skip it by size.
                        if let eframe::epaint::Shape::Rect(rect_shape) = clipped.shape {
                            let rect = rect_shape.rect;
                            if rect.width() > 60.0 {
                                continue;
                            }
                            parts += 1;
                            assert!(
                                whole(rect.min.x)
                                    && whole(rect.min.y)
                                    && whole(rect.max.x)
                                    && whole(rect.max.y),
                                "{action} at {ppp}x has a part off the pixel grid: {rect:?}"
                            );
                        }
                    }
                    assert!(parts > 0, "{action} painted no solid part");
                }
            }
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
