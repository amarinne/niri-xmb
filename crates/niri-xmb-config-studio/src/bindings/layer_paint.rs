//! Layer styling over the shared controller layout. Geometry stays in the
//! shared drawing; only the selected layer's marks and text change here.
use super::*;
use egui::FontId;

pub(super) fn resolved_set_or_base(
    model: &Value,
    situation: &Situation,
    code: &str,
) -> Option<String> {
    match situation {
        Situation::Set(set) => resolved_set_action(model, *set, code),
        Situation::Desktop => current_action(model, situation, code),
    }
}

impl StudioApp {
    pub(super) fn paint_layer_rings(&self, ui: &Ui, map: &crate::controller::map::MapBody) {
        use crate::controller::HotspotShape;
        let Situation::Set(index) = self.buttons.situation else {
            return;
        };
        let stroke = Stroke::new(2.0_f32, ACCENT);
        for (control, code, rect, shape) in &map.anchor_rects {
            let code = code.or(match *control {
                "LT" | "L2" | "ZL" => Some("BTN_TL2"),
                "RT" | "R2" | "ZR" => Some("BTN_TR2"),
                _ => None,
            });
            if !code.is_some_and(|code| xhb::selected_activator(&self.model, index, code)) {
                continue;
            }
            match shape {
                HotspotShape::Rect { corner_radius } => {
                    let is_trigger = matches!(*control, "LT" | "RT" | "L2" | "R2" | "ZL" | "ZR");
                    let is_bumper = matches!(*control, "LB" | "RB" | "L1" | "R1" | "L" | "R");
                    let expanded = rect.expand(2.0);
                    let radius: egui::CornerRadius = if is_trigger {
                        let top_r = (expanded.width() * 0.5).round().clamp(7.0, 18.0) as u8;
                        let bot_r = (expanded.width() * 0.28).round().clamp(5.0, 12.0) as u8;
                        egui::CornerRadius {
                            nw: top_r,
                            ne: top_r,
                            sw: bot_r,
                            se: bot_r,
                        }
                    } else if is_bumper {
                        ((expanded.height() * 0.48).round().clamp(5.0, 11.0) as u8).into()
                    } else {
                        ((corner_radius + 2.0).round() as u8).into()
                    };
                    ui.painter()
                        .rect_stroke(expanded, radius, stroke, StrokeKind::Outside);
                }
                HotspotShape::Circle => {
                    let r = rect.width().min(rect.height()) * 0.5 + 3.0;
                    ui.painter().circle_stroke(rect.center(), r, stroke);
                }
                HotspotShape::DpadUp
                | HotspotShape::DpadDown
                | HotspotShape::DpadLeft
                | HotspotShape::DpadRight => {
                    ui.painter().circle_stroke(rect.center(), 11.0, stroke);
                }
            }
        }
    }

    pub(super) fn paint_layer_cross(
        &self,
        ui: &Ui,
        rects: &[Rect; 4],
        codes: [&str; 4],
        mirrored: bool,
    ) {
        let Situation::Set(index) = self.buttons.situation else {
            return;
        };
        for (rect, code) in rects.iter().zip(codes) {
            let view = callout_view(self.template, &self.model, &self.buttons.situation, code);
            // These are the shared cross row's physical-mark and action boxes.
            let action = if mirrored {
                Rect::from_min_max(rect.min + Vec2::new(28., 0.), rect.max)
            } else {
                Rect::from_min_max(rect.min, rect.max - Vec2::new(28., 0.))
            };
            let label = if xhb::selected_activator(&self.model, index, code) {
                format!(
                    "{}\n{}",
                    i18n::label_for_key("ui.modset.activator", "Activator"),
                    view.raw
                        .as_deref()
                        .map_or_else(|| view.main.clone(), action_cell_label)
                )
            } else {
                view.raw
                    .as_deref()
                    .map_or_else(|| view.main.clone(), action_cell_label)
            };
            let color = if view.accent { ACCENT } else { TEXT_DIM };
            let painter = ui.painter_at(*rect);
            painter.rect_filled(action.shrink(1.), 3., crate::style::CONTROL_BG);
            if view.accent {
                painter.rect_stroke(*rect, 4., Stroke::new(1_f32, ACCENT), StrokeKind::Inside);
            }
            let galley = painter.layout(
                label,
                FontId::proportional(9.5),
                color,
                action.width() - 10.,
            );
            painter.galley(
                Pos2::new(
                    action.left() + 5.,
                    action.center().y - galley.size().y * 0.5,
                ),
                galley,
                color,
            );
        }
    }
}
