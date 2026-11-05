//! Layer styling over the shared controller layout. Geometry stays in the
//! shared drawing; only the selected layer's marks and text change here.
use super::*;
use egui::{Color32, FontId};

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
        let Situation::Set(index) = self.buttons.situation else {
            return;
        };
        for (control, code, center) in &map.anchors {
            let code = code.or(match *control {
                "LT" | "L2" | "ZL" => Some("BTN_TL2"),
                "RT" | "R2" | "ZR" => Some("BTN_TR2"),
                _ => None,
            });
            if code.is_some_and(|code| xhb::selected_activator(&self.model, index, code)) {
                ui.painter()
                    .circle_stroke(*center, 15., Stroke::new(2_f32, ACCENT));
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
            } else if view.dimmed {
                format!(
                    "{} (Base)",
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
            painter.rect_filled(action.shrink(1.), 3., Color32::from_rgb(30, 35, 44));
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
