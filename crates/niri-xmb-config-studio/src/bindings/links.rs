//! Modifier buttons and the pages they open.
//!
//! An input that activates a modset is a
//! modifier. Each modifier has one colour. The callout row shows a tag in
//! that colour, and every page it opens carries the same colour on its tab.
//! The optional lines draw those links, and draw a line from each callout
//! row to the button it edits on the controller drawing.

use super::*;
use crate::controller::map::MapBody;
use crate::widgets::pod_geometry;
use egui::Color32;

/// Colour of one modifier button. Buttons that are not a shoulder or trigger
/// share a neutral colour.
pub(super) fn modifier_color(code: &str) -> Color32 {
    match code {
        "BTN_TL" => crate::style::LINK_PALETTE[0],
        "BTN_TR" => crate::style::LINK_PALETTE[1],
        "BTN_TL2" => crate::style::LINK_PALETTE[2],
        "BTN_TR2" => crate::style::LINK_PALETTE[3],
        _ => crate::style::LINK_PALETTE[4],
    }
}

/// Buttons that open this page when they are held.
pub(super) fn page_modifiers(model: &Value, situation: &Situation) -> Vec<&'static str> {
    match situation {
        Situation::Set(set) => BUTTONS
            .iter()
            .map(|(code, _)| *code)
            .filter(|code| super::xhb::selected_activator(model, *set, code))
            .collect(),
        Situation::Desktop => Vec::new(),
    }
}

/// Names of the visible pages a button opens, as the tabs name them.
pub(super) fn modifier_page_names(model: &Value, template: Template, code: &str) -> Vec<String> {
    visible_situations(model)
        .into_iter()
        .filter(|situation| page_modifiers(model, situation).contains(&code))
        .map(|situation| situation.label(template, model))
        .collect()
}

impl StudioApp {
    /// A click on a modifier tag shows the first page its button opens.
    pub(super) fn open_modifier_page(&mut self, code: &str) {
        let first = visible_situations(&self.model)
            .into_iter()
            .find(|situation| page_modifiers(&self.model, situation).contains(&code));
        if let Some(situation) = first {
            self.buttons.situation = situation.clone();
            if let Some(DockTarget::Button { code, .. }) = self.buttons.dock.clone() {
                self.buttons.dock = Some(DockTarget::Button { code, situation });
            }
        }
    }

    /// Whether the button is a modifier that opens at least one modset page.
    pub(super) fn opens_pages(&self, code: &str) -> bool {
        !modifier_page_names(&self.model, self.template, code).is_empty()
    }

    /// Colours under each tab, one per modifier that opens that page.
    pub(super) fn tab_marks(&self, situations: &[Situation]) -> Vec<Vec<Color32>> {
        situations
            .iter()
            .map(|situation| {
                page_modifiers(&self.model, situation)
                    .into_iter()
                    .map(modifier_color)
                    .collect()
            })
            .collect()
    }

    /// Distinct modifiers that open a visible page: one lane each.
    fn modifier_lanes(&self) -> Vec<&'static str> {
        let mut lanes = Vec::new();
        for situation in visible_situations(&self.model) {
            for code in page_modifiers(&self.model, &situation) {
                if !lanes.contains(&code) {
                    lanes.push(code);
                }
            }
        }
        lanes
    }

    /// Space the lane lines need between the tabs and the drawing.
    pub(super) fn lane_space(&self) -> f32 {
        if self.buttons.show_lines {
            4.0 + LANE_STEP * self.modifier_lanes().len() as f32 + 2.0
        } else {
            4.0
        }
    }

    /// Draw the optional lines: callout row to controller button, and page
    /// tab to modifier row.
    pub(super) fn draw_links(&self, ui: &Ui, map: &MapBody, stage_origin: Pos2) {
        if !self.buttons.show_lines {
            return;
        }
        let ctx = ui.ctx();
        let painter = ui.painter();
        let selected = self.selected_code();
        let anchor = |controls: &[&str], code: Option<&str>| -> Option<Pos2> {
            map.anchors
                .iter()
                .find(|(control, hotspot_code, _)| {
                    (code.is_some() && *hotspot_code == code) || controls.contains(control)
                })
                .map(|(_, _, pos)| *pos)
        };
        let centroid = |controls: &[&str]| -> Option<Pos2> {
            let points = map
                .anchors
                .iter()
                .filter(|(control, _, _)| controls.contains(control))
                .map(|(_, _, pos)| pos.to_vec2())
                .collect::<Vec<_>>();
            (!points.is_empty()).then(|| {
                (points.iter().fold(Vec2::ZERO, |sum, point| sum + *point) / points.len() as f32)
                    .to_pos2()
            })
        };
        let leader = |from: Pos2, to: Pos2, color: Color32, strong: bool| {
            let alpha = if strong { 230 } else { 96 };
            let color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
            painter.line_segment(
                [from, to],
                Stroke::new(if strong { 1.5_f32 } else { 1.0_f32 }, color),
            );
            painter.circle_filled(to, 2.4, color);
        };
        let neutral = ACCENT;
        // Rows with a button code. The left column faces right, the right
        // column faces left.
        for (code, controls, left) in [
            ("BTN_TL2", &["LT", "L2", "ZL"][..], true),
            ("BTN_TL", &["LB", "L1", "L"][..], true),
            ("BTN_THUMBL", &["L STICK", "L3"][..], true),
            ("BTN_TR2", &["RT", "R2", "ZR"][..], false),
            ("BTN_TR", &["RB", "R1", "R"][..], false),
            ("BTN_THUMBR", &["R STICK", "R3"][..], false),
        ] {
            let (Some(geometry), Some(target)) =
                (pod_geometry(ctx, code), anchor(controls, Some(code)))
            else {
                continue;
            };
            let from = if left {
                geometry.face.right_center()
            } else {
                geometry.face.left_center()
            };
            let color = if page_modifiers_any(self, code) {
                modifier_color(code)
            } else {
                neutral
            };
            leader(from, target, color, selected == Some(code));
        }
        // Stick rows have no button code of their own.
        for (key, controls, left) in [
            ("L stick", &["L STICK", "L3"][..], true),
            ("R stick", &["R STICK", "R3"][..], false),
        ] {
            let (Some(geometry), Some(target)) = (pod_geometry(ctx, key), anchor(controls, None))
            else {
                continue;
            };
            let from = if left {
                geometry.face.right_center()
            } else {
                geometry.face.left_center()
            };
            leader(from, target, neutral, false);
        }
        // Cross groups point at the middle of their four buttons.
        for (title, controls, left) in [
            (
                "D-pad",
                &[
                    "D-pad up",
                    "D-pad Up",
                    "D-pad down",
                    "D-pad Down",
                    "D-pad left",
                    "D-pad Left",
                    "D-pad right",
                    "D-pad Right",
                ][..],
                true,
            ),
            (
                "Face buttons",
                &["Y", "X", "B", "A", "Triangle", "Circle", "Cross", "Square"][..],
                false,
            ),
        ] {
            let (Some(rect), Some(target)) = (callout_rect(ctx, title), centroid(controls)) else {
                continue;
            };
            let from = if left {
                rect.right_center()
            } else {
                rect.left_center()
            };
            leader(from, target, neutral, false);
        }
        self.draw_page_links(ui, stage_origin);
    }

    /// Tab to modifier row: in stacked layout drop down into an overhead lane
    /// above the drawing; in side-by-side layout exit the right side of the
    /// sidebar card through the column gutter into the overhead lane or row.
    fn draw_page_links(&self, ui: &Ui, stage_origin: Pos2) {
        let ctx = ui.ctx();
        let painter = ui.painter();
        let tabs = &self.buttons.tab_rects;
        let Some(strip_bottom) = tabs.iter().map(|(_, rect)| rect.bottom()).reduce(f32::max) else {
            return;
        };
        let rects = page_rects(ctx);
        let sidebar_toolbar = rects
            .toolbar
            .filter(|toolbar| toolbar.right() < stage_origin.x);
        let lanes = self.modifier_lanes();
        if let Some(toolbar) = sidebar_toolbar {
            let active_codes = page_modifiers(&self.model, &self.buttons.situation);
            let dpad_rect = callout_rect(ctx, "D-pad");
            for (lane, code) in lanes.iter().enumerate() {
                let (Some(geometry), Some(row)) =
                    (pod_geometry(ctx, code), callout_rect(ctx, code))
                else {
                    continue;
                };
                let Some(tag) = geometry.tag else { continue };
                let toward_right = geometry.face.center().x > row.center().x;
                let gutter_x = if toward_right {
                    tag.right() + 10.0
                } else {
                    tag.left() - 10.0
                };
                let end = Pos2::new(
                    if toward_right {
                        tag.right()
                    } else {
                        tag.left()
                    },
                    tag.center().y,
                );
                let active = active_codes.contains(code);
                let color = modifier_color(code);
                let color = Color32::from_rgba_unmultiplied(
                    color.r(),
                    color.g(),
                    color.b(),
                    if active { 255 } else { 150 },
                );
                let stroke = Stroke::new(if active { 1.5_f32 } else { 1.1_f32 }, color);
                // Spread modifier exit points evenly along the right edge of
                // the layer chip band so lines never clump into a single dot.
                let start = Pos2::new(toolbar.right(), toolbar.top() + 14.0 + (lane as f32) * 6.0);
                let channel_x = toolbar.right() + 4.0 + (lane as f32) * 3.0;
                let below_dpad =
                    toward_right && dpad_rect.is_some_and(|dpad| row.top() > dpad.bottom());
                let points = if below_dpad {
                    let target_x = tag.left() - 2.0;
                    vec![
                        start,
                        Pos2::new(channel_x, start.y),
                        Pos2::new(channel_x, end.y),
                        Pos2::new(target_x, end.y),
                    ]
                } else {
                    let lane_y = stage_origin.y - 4.0 - LANE_STEP * (lane as f32);
                    vec![
                        start,
                        Pos2::new(channel_x, start.y),
                        Pos2::new(channel_x, lane_y),
                        Pos2::new(gutter_x, lane_y),
                        Pos2::new(gutter_x, end.y),
                        end,
                    ]
                };
                let tip = *points.last().unwrap_or(&end);
                painter.add(egui::Shape::line(points, stroke));
                painter.circle_filled(start, 2.0, color);
                painter.circle_filled(tip, 2.2, color);
            }
            return;
        }
        for (situation, tab) in tabs {
            let codes = page_modifiers(&self.model, situation);
            let active = *situation == self.buttons.situation;
            for (index, code) in codes.iter().enumerate() {
                let Some(lane) = lanes.iter().position(|lane| lane == code) else {
                    continue;
                };
                let (Some(geometry), Some(row)) =
                    (pod_geometry(ctx, code), callout_rect(ctx, code))
                else {
                    continue;
                };
                let Some(tag) = geometry.tag else { continue };
                // The modifier is the face chip at the controller side of its
                // row: the right end in the left column, the left end in the
                // right one. Lines arrive from the drawing side.
                let toward_right = geometry.face.center().x > row.center().x;
                let gutter_x = if toward_right {
                    tag.right() + 10.0
                } else {
                    tag.left() - 10.0
                };
                let end = Pos2::new(
                    if toward_right {
                        tag.right()
                    } else {
                        tag.left()
                    },
                    tag.center().y,
                );
                let color = modifier_color(code);
                let color = Color32::from_rgba_unmultiplied(
                    color.r(),
                    color.g(),
                    color.b(),
                    if active { 255 } else { 150 },
                );
                let stroke = Stroke::new(if active { 1.5_f32 } else { 1.1_f32 }, color);
                let start_x =
                    tab.center().x + (index as f32 - (codes.len() as f32 - 1.0) * 0.5) * 3.0;
                let lane_y = strip_bottom + 4.0 + LANE_STEP * lane as f32;
                painter.add(egui::Shape::line(
                    vec![
                        Pos2::new(start_x, tab.bottom()),
                        Pos2::new(start_x, lane_y),
                        Pos2::new(gutter_x, lane_y),
                        Pos2::new(gutter_x, end.y),
                        end,
                    ],
                    stroke,
                ));
                painter.circle_filled(Pos2::new(start_x, lane_y), 2.0, color);
                painter.circle_filled(end, 2.2, color);
            }
        }
    }
}

/// Vertical distance between two lane lines.
const LANE_STEP: f32 = 4.0;

fn page_modifiers_any(app: &StudioApp, code: &str) -> bool {
    visible_situations(&app.model)
        .iter()
        .any(|situation| page_modifiers(&app.model, situation).contains(&code))
}

/// Row rect a callout recorded this frame under `name`.
fn callout_rect(ctx: &egui::Context, name: &str) -> Option<Rect> {
    ctx.data(|data| data.get_temp::<PageRects>(egui::Id::new(PAGE_RECTS_KEY)))
        .and_then(|rects| {
            rects
                .callouts
                .iter()
                .find(|(candidate, _)| candidate == name)
                .map(|(_, rect)| *rect)
        })
}
