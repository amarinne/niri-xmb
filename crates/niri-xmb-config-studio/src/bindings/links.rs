//! Modifier buttons and the pages they open.
//!
//! A shoulder or trigger that opens a shoulder set or a legacy Hold is a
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
        "BTN_TL" => Color32::from_rgb(116, 162, 255),
        "BTN_TR" => Color32::from_rgb(190, 150, 245),
        "BTN_TL2" => Color32::from_rgb(236, 172, 84),
        "BTN_TR2" => Color32::from_rgb(84, 204, 178),
        _ => Color32::from_rgb(150, 170, 190),
    }
}

/// Buttons that open this page when they are held.
pub(super) fn page_modifiers(model: &Value, situation: &Situation) -> Vec<&'static str> {
    match situation {
        Situation::Set(set) => match set {
            XhbSet::L | XhbSet::Ll => vec!["BTN_TL"],
            XhbSet::R | XhbSet::Rr => vec!["BTN_TR"],
            XhbSet::LThenR | XhbSet::RThenL => vec!["BTN_TL", "BTN_TR"],
        },
        Situation::Hold(name) => {
            let layer = &model["gamepad"]["navi"]["layers"][name];
            BUTTONS
                .iter()
                .map(|(code, _)| *code)
                .filter(|code| layer_holds_code(layer, code))
                .collect()
        }
        Situation::Desktop | Situation::Popup | Situation::Studio => Vec::new(),
    }
}

/// Names of the visible pages a button opens, as the tabs name them.
pub(super) fn modifier_page_names(
    model: &Value,
    template: Template,
    show_all_sets: bool,
    code: &str,
) -> Vec<String> {
    visible_situations(model, show_all_sets)
        .into_iter()
        .filter(|situation| page_modifiers(model, situation).contains(&code))
        .map(|situation| situation.label(template, model))
        .collect()
}

impl StudioApp {
    /// A click on a modifier tag shows the first page its button opens.
    pub(super) fn open_modifier_page(&mut self, code: &str) {
        let first = visible_situations(&self.model, self.buttons.show_all_sets)
            .into_iter()
            .find(|situation| page_modifiers(&self.model, situation).contains(&code));
        if let Some(situation) = first {
            self.buttons.situation = situation.clone();
            self.buttons.adding_hold = false;
            if let Some(DockTarget::Button { code, .. }) = self.buttons.dock.clone() {
                self.buttons.dock = Some(DockTarget::Button { code, situation });
            }
        }
    }

    /// Tag text for a callout row: the names of the pages the button opens,
    /// or `None` when it opens none.
    pub(super) fn modifier_tag(&self, code: &str) -> Option<String> {
        let names =
            modifier_page_names(&self.model, self.template, self.buttons.show_all_sets, code);
        (!names.is_empty()).then(|| names.join(" · "))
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
        for situation in visible_situations(&self.model, self.buttons.show_all_sets) {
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
            ("BTN_TL2", &["LT", "L2"][..], true),
            ("BTN_TL", &["LB", "L1"][..], true),
            ("BTN_THUMBL", &["L STICK", "L3"][..], true),
            ("BTN_TR2", &["RT", "R2"][..], false),
            ("BTN_TR", &["RB", "R1"][..], false),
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

    /// Tab to modifier row: down from the tab to the modifier's lane, along
    /// the lane to the gutter beside the callout column, then to the tag.
    fn draw_page_links(&self, ui: &Ui) {
        let ctx = ui.ctx();
        let painter = ui.painter();
        let tabs = &self.buttons.tab_rects;
        let Some(strip_bottom) = tabs.iter().map(|(_, rect)| rect.bottom()).reduce(f32::max) else {
            return;
        };
        let lanes = self.modifier_lanes();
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
                // The face chip sits at the controller side of its row: the
                // right end in the left column, the left end in the right one.
                let left = geometry.face.center().x > row.center().x;
                let start_x =
                    tab.center().x + (index as f32 - (codes.len() as f32 - 1.0) * 0.5) * 3.0;
                let lane_y = strip_bottom + 4.0 + LANE_STEP * lane as f32;
                let gutter_x = if left {
                    tag.left() - 10.0
                } else {
                    tag.right() + 10.0
                };
                let end = Pos2::new(if left { tag.left() } else { tag.right() }, tag.center().y);
                let color = modifier_color(code);
                let color = Color32::from_rgba_unmultiplied(
                    color.r(),
                    color.g(),
                    color.b(),
                    if active { 255 } else { 150 },
                );
                let stroke = Stroke::new(if active { 1.5_f32 } else { 1.1_f32 }, color);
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
    visible_situations(&app.model, app.buttons.show_all_sets)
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
