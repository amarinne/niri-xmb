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
    pub(super) fn draw_links(&self, ui: &Ui, map: &MapBody) {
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
        self.draw_page_links(ui);
    }

    /// Tab to modifier row: drop straight down from the tab into an overhead
    /// lane above the drawing, then enter the modifier chip from its outer edge.
    fn draw_page_links(&self, ui: &Ui) {
        let ctx = ui.ctx();
        let painter = ui.painter();
        let tabs = &self.buttons.tab_rects;
        let Some(strip_bottom) = tabs.iter().map(|(_, rect)| rect.bottom()).reduce(f32::max) else {
            return;
        };
        let lanes = self.modifier_lanes();
        let dpad_rect = callout_rect(ctx, "D-pad");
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
                // Route every column's vertical drop through an open corridor
                // so link lines never cut through callout text or cross boxes:
                // left-column modifiers drop past D-pad's outer left edge into
                // the glyph's left side; right-column modifiers drop down the
                // open gutter between the drawing and the right column.
                let left_column = geometry.face.center().x > row.center().x;
                let (gutter_x, end) = if left_column {
                    let outer_left = dpad_rect
                        .map_or(tag.left(), |dpad| dpad.left())
                        .min(tag.left())
                        - 8.0
                        - (lane as f32) * 3.0;
                    (outer_left, Pos2::new(tag.left() - 2.0, tag.center().y))
                } else {
                    let inner_gutter = geometry.face.left() - 4.0 - ((lane % 3) as f32) * 3.0;
                    (
                        inner_gutter,
                        Pos2::new(geometry.face.left(), geometry.face.center().y),
                    )
                };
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
