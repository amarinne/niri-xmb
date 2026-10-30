//! Trigger curve shaping, presets, graphs and the point inspector.

use crate::live::GamepadLiveView;
use crate::model::{Consumer, defaults, get_path, set_json_path};
use crate::widgets::{NumericSpec, field_row_path, numeric_slider};
use crate::{
    ACCENT, BORDER, ERROR, FIELD_BG, OK, StudioApp, TEXT_DIM, TEXT_MUTED, WARN, paint_handle, tt,
};
use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::{Value, json};

/// Config path of one consumer's pull-shape field (`deadzone`, `curve`,
/// `points`): `trigger_*` for the pointer, `scroll_trigger_*` for scroll.
pub(crate) fn shape_path(consumer: Consumer, name: &str) -> String {
    let prefix = match consumer {
        Consumer::Pointer => "trigger",
        Consumer::Scroll => "scroll_trigger",
    };
    format!("gamepad.navi.pointer.{prefix}_{name}")
}

impl StudioApp {
    // -- Navi source flow --------------------------------------------------

    pub(crate) fn trigger_points_error(&self, consumer: Consumer) -> Option<String> {
        let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let points = self.trigger_points(consumer);
        if points.len() > 5 {
            return Some("At most five points".to_string());
        }
        let mut previous_pull = deadzone;
        let mut previous_output = 0.0_f32;
        for (index, point) in points.iter().enumerate() {
            if !point.pull.is_finite() || !point.output.is_finite() {
                return Some(format!("Point {} has a non-finite value", index + 1));
            }
            if point.pull <= deadzone || point.pull >= 1.0 {
                return Some(format!(
                    "Point {} pull must be inside the trigger",
                    index + 1
                ));
            }
            if point.pull - previous_pull < 0.10 {
                return Some(format!(
                    "Point {} must be at least 10% after the previous point",
                    index + 1
                ));
            }
            if point.output < previous_output || !(0.0..=1.0).contains(&point.output) {
                return Some(format!(
                    "Point {} shape must stay between 0% and 100% and not decrease",
                    index + 1
                ));
            }
            previous_pull = point.pull;
            previous_output = point.output;
        }
        None
    }

    /// The first invalid shape of any consumer, scroll's marked.
    pub(crate) fn trigger_points_error_any(&self) -> Option<String> {
        Consumer::ALL.into_iter().find_map(|consumer| {
            self.trigger_points_error(consumer)
                .map(|error| match consumer {
                    Consumer::Pointer => error,
                    Consumer::Scroll => format!("Scroll: {error}"),
                })
        })
    }

    /// Shaped decel and accel pull of one consumer's trigger shape.
    pub(crate) fn pedal_shapes(&self, consumer: Consumer, decel: f32, accel: f32) -> (f32, f32) {
        let read = |name: &str, default: f64| {
            get_path(&self.model, &shape_path(consumer, name))
                .and_then(Value::as_f64)
                .unwrap_or(default) as f32
        };
        let deadzone = read("deadzone", defaults::trigger_deadzone());
        let curve = read("curve", defaults::trigger_curve());
        let points = self.trigger_points(consumer);
        (
            trigger_shape(decel, deadzone, curve, &points),
            trigger_shape(accel, deadzone, curve, &points),
        )
    }

    /// Configured speed input axis name; the daemon owns the defaults.
    pub(crate) fn trigger_axis(&self, key: &str) -> String {
        get_path(&self.model, &format!("gamepad.navi.pointer.{key}"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| match key {
                "decel_axis" => defaults::decel_axis(),
                _ => defaults::accel_axis(),
            })
    }

    pub(crate) fn trigger_points(&self, consumer: Consumer) -> Vec<CurvePoint> {
        get_path(&self.model, &shape_path(consumer, "points"))
            .and_then(Value::as_array)
            .map(|points| {
                points
                    .iter()
                    .filter_map(|point| {
                        Some(CurvePoint {
                            pull: point.get("pull")?.as_f64()? as f32,
                            output: point.get("output")?.as_f64()? as f32,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn set_trigger_points(&mut self, consumer: Consumer, points: &[CurvePoint]) {
        let mut points = points.to_vec();
        points.sort_by(|a, b| a.pull.total_cmp(&b.pull));
        let values = points
            .iter()
            .map(|point| json!({"pull": point.pull, "output": point.output}))
            .collect::<Vec<_>>();
        set_json_path(
            &mut self.model,
            &shape_path(consumer, "points"),
            Value::Array(values),
        );
        if self
            .selected_point
            .is_some_and(|(owner, index)| owner == consumer && index >= points.len())
        {
            self.selected_point = None;
        }
    }

    fn add_trigger_point(&mut self, consumer: Consumer) {
        let points = self.trigger_points(consumer);
        if points.len() >= 5 {
            return;
        }
        let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let curve = get_path(&self.model, &shape_path(consumer, "curve"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_curve) as f32;
        let Some(pull) = [0.50_f32, 0.60, 0.40, 0.70, 0.30, 0.80]
            .into_iter()
            .find(|pull| {
                *pull > deadzone + 0.10
                    && points
                        .iter()
                        .all(|point| (point.pull - *pull).abs() >= 0.10)
            })
        else {
            return;
        };
        let output = trigger_shape(pull, deadzone, curve, &points);
        let mut next = points;
        next.push(CurvePoint { pull, output });
        next.sort_by(|a, b| a.pull.total_cmp(&b.pull));
        self.selected_point = next
            .iter()
            .position(|point| point.pull == pull)
            .map(|index| (consumer, index));
        self.set_trigger_points(consumer, &next);
    }

    pub(crate) fn trigger_deadzone_field(&mut self, ui: &mut Ui, consumer: Consumer) {
        let deadzone_path = shape_path(consumer, "deadzone");
        let points = self.trigger_points(consumer);
        let max = points
            .first()
            .map(|point| (point.pull - 0.10).max(0.0))
            .unwrap_or(0.9)
            .min(0.9);
        let mut value = get_path(&self.model, &shape_path(consumer, "deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone);
        let changed = field_row_path(ui, Some(&deadzone_path), "Pull deadzone", |ui| {
            numeric_slider(ui, &mut value, NumericSpec::new(0.0, max as f64, 0.01, ""))
        });
        if changed {
            set_json_path(
                &mut self.model,
                &shape_path(consumer, "deadzone"),
                json!(value),
            );
        }
        if value > max as f64 {
            ui.colored_label(ERROR, "deadzone is too close to the first point");
        }
    }

    pub(crate) fn trigger_presets(&mut self, ui: &mut Ui, consumer: Consumer) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Shape").size(10.0).color(TEXT_DIM));
            let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
                .and_then(Value::as_f64)
                .unwrap_or_else(defaults::trigger_deadzone) as f32;
            let curve = get_path(&self.model, &shape_path(consumer, "curve"))
                .and_then(Value::as_f64)
                .unwrap_or_else(defaults::trigger_curve) as f32;
            let current = trigger_preset_index(curve, &self.trigger_points(consumer));
            let mut chosen = None;
            egui::ComboBox::from_id_salt(("trigger-shape-preset", consumer.label()))
                .width(110.0)
                .selected_text(current.map_or("Custom", |index| TRIGGER_PRESETS[index].0))
                .show_ui(ui, |ui| {
                    for (index, (label, key, points)) in TRIGGER_PRESETS.iter().enumerate() {
                        // A preset whose first point sits inside the pull
                        // deadzone would fail validation, so it is offered
                        // only once the deadzone leaves room for it.
                        let fits = points
                            .first()
                            .is_none_or(|(pull, _)| pull - deadzone >= 0.10);
                        let option = ui
                            .add_enabled(
                                fits,
                                egui::Button::selectable(current == Some(index), *label),
                            )
                            .on_disabled_hover_text("Lower the pull deadzone to use this preset");
                        if tt(option, key).clicked() {
                            chosen = Some(index);
                        }
                    }
                });
            if let Some(index) = chosen {
                let points = TRIGGER_PRESETS[index]
                    .2
                    .iter()
                    .map(|&(pull, output)| CurvePoint { pull, output })
                    .collect::<Vec<_>>();
                if points.is_empty() {
                    set_json_path(&mut self.model, &shape_path(consumer, "curve"), json!(1.0));
                }
                self.set_trigger_points(consumer, &points);
            }
            if ui.small_button("+ Point").clicked() {
                self.add_trigger_point(consumer);
            }
            if tt(ui.small_button("Edit as points"), "ui.action.convert_curve").clicked() {
                let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
                    .and_then(Value::as_f64)
                    .unwrap_or_else(defaults::trigger_deadzone)
                    as f32;
                let curve = get_path(&self.model, &shape_path(consumer, "curve"))
                    .and_then(Value::as_f64)
                    .unwrap_or_else(defaults::trigger_curve) as f32;
                let points = [0.25_f32, 0.50, 0.75]
                    .into_iter()
                    .map(|pull| CurvePoint {
                        pull,
                        output: trigger_shape(pull, deadzone, curve, &[]),
                    })
                    .collect::<Vec<_>>();
                self.set_trigger_points(consumer, &points);
            }
            if ui.small_button("Clear").clicked() {
                self.set_trigger_points(consumer, &[]);
            }
        });
    }

    pub(crate) fn point_inspector(&mut self, ui: &mut Ui, consumer: Consumer) {
        let points = self.trigger_points(consumer);
        let Some(index) = self
            .selected_point
            .filter(|(owner, index)| *owner == consumer && *index < points.len())
            .map(|(_, index)| index)
        else {
            return;
        };
        let start = ui.cursor().min;
        let invalid = self.trigger_points_error(consumer);
        let point = points[index];
        let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let curve = get_path(&self.model, &shape_path(consumer, "curve"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_curve) as f32;
        let shape = trigger_shape(point.pull, deadzone, curve, &points);
        let accel_path = match consumer {
            Consumer::Pointer => "gamepad.navi.pointer.accel",
            Consumer::Scroll => "gamepad.navi.pointer.scroll_accel",
        };
        let accel_defaults = match consumer {
            Consumer::Pointer => defaults::pointer_accel(),
            Consumer::Scroll => defaults::scroll_accel(),
        };
        let read = |key: &str, default: f32| {
            get_path(&self.model, &format!("{accel_path}.{key}"))
                .and_then(Value::as_f64)
                .map_or(default, |value| value as f32)
        };
        let floor = read("decel_floor", accel_defaults.decel_floor).clamp(0.0, 1.0);
        let cap = read("boost_cap", accel_defaults.boost_cap).clamp(1.0, 100.0);
        ui.separator();
        let mut delete = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Point {}", index + 1)).strong());
            delete = ui.small_button("Delete point").clicked();
        });
        if delete {
            let mut next = points.clone();
            next.remove(index);
            self.set_trigger_points(consumer, &next);
            self.selected_point = None;
            return;
        }
        let mut pull = point.pull as f64;
        let mut output = point.output as f64;
        let pull_changed = field_row_path(ui, None, "Pull", |ui| {
            numeric_slider(
                ui,
                &mut pull,
                NumericSpec::new((deadzone + 0.001) as f64, 0.999, 0.005, ""),
            )
        });
        let output_changed = field_row_path(ui, None, "Shape", |ui| {
            numeric_slider(ui, &mut output, NumericSpec::new(0.0, 1.0, 0.005, ""))
        });
        if pull_changed || output_changed {
            let mut next = points.clone();
            let previous_pull = index
                .checked_sub(1)
                .map(|previous| next[previous].pull)
                .unwrap_or(deadzone + 0.001);
            let next_pull = next.get(index + 1).map(|next| next.pull).unwrap_or(0.999);
            let previous_output = index
                .checked_sub(1)
                .map(|previous| next[previous].output)
                .unwrap_or(0.0);
            let next_output = next.get(index + 1).map(|next| next.output).unwrap_or(1.0);
            let min_pull = previous_pull + 0.10;
            let max_pull = next_pull - 0.10;
            if min_pull <= max_pull {
                next[index].pull = (pull as f32).clamp(min_pull, max_pull);
            }
            next[index].output = (output as f32).clamp(previous_output, next_output);
            self.set_trigger_points(consumer, &next);
        }
        ui.label(
            RichText::new(format!(
                "Pull {:.0}% → shape {:.0}%",
                point.pull * 100.0,
                shape * 100.0
            ))
            .monospace()
            .size(10.0)
            .color(TEXT_MUTED),
        );
        let (decel, accel) = (decel_multiplier(floor, shape), cap.powf(shape));
        ui.label(
            RichText::new(format!(
                "{}: {} {:.2}× ({:.0}%) · {} {:.2}× ({:.0}%)",
                consumer.label(),
                trigger_axis_label(&self.trigger_axis("decel_axis")),
                decel,
                decel * 100.0,
                trigger_axis_label(&self.trigger_axis("accel_axis")),
                accel,
                accel * 100.0,
            ))
            .monospace()
            .size(10.0)
            .color(TEXT_MUTED),
        );
        if let Some(error) = invalid {
            let rect = Rect::from_min_max(start, ui.min_rect().max).expand(3.0);
            ui.painter()
                .rect_stroke(rect, 5.0, Stroke::new(1.5_f32, ERROR), StrokeKind::Inside);
            ui.colored_label(ERROR, error);
        }
    }

    /// Shared multiplier scale so the pointer and scroll pedal graphs compare.
    /// It follows the gas slider range (up to 10×); a larger typed gas value
    /// runs off the top of the graph instead of flattening the brake curve.
    pub(crate) fn pedal_y_max(&self) -> f32 {
        let cap = |path: &str, default: f32| {
            get_path(&self.model, path)
                .and_then(Value::as_f64)
                .map_or(default, |value| value as f32)
        };
        let pointer_cap = cap(
            "gamepad.navi.pointer.accel.boost_cap",
            defaults::pointer_accel().boost_cap,
        );
        let scroll_cap = cap(
            "gamepad.navi.pointer.scroll_accel.boost_cap",
            defaults::scroll_accel().boost_cap,
        );
        (pointer_cap.max(scroll_cap).min(10.0) * 1.15).max(1.5)
    }

    pub(crate) fn trigger_graph(
        &mut self,
        ui: &mut Ui,
        consumer: Consumer,
        accel_path: &str,
        y_max: f32,
        view: &GamepadLiveView,
    ) {
        let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let deadzone = deadzone.clamp(0.0, 0.9);
        let curve = get_path(&self.model, &shape_path(consumer, "curve"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_curve) as f32;
        let curve = curve.clamp(0.05, 5.0);
        let points = self.trigger_points(consumer);
        let decel_floor = get_path(&self.model, &format!("{accel_path}.decel_floor"))
            .and_then(Value::as_f64)
            .unwrap_or_else(|| f64::from(defaults::pointer_accel().decel_floor))
            as f32;
        let decel_floor = decel_floor.clamp(0.0, 1.0);
        let boost_cap = get_path(&self.model, &format!("{accel_path}.boost_cap"))
            .and_then(Value::as_f64)
            .unwrap_or_else(|| f64::from(defaults::pointer_accel().boost_cap))
            as f32;
        let boost_cap = boost_cap.clamp(1.0, 100.0);
        let enabled = get_path(&self.model, &format!("{accel_path}.enabled"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let decel_axis = self.trigger_axis("decel_axis");
        let accel_axis = self.trigger_axis("accel_axis");
        let decel_label = trigger_axis_label(&decel_axis);
        let accel_label = trigger_axis_label(&accel_axis);

        let width = ui.available_width();
        let height = 194.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let plot = Rect::from_min_max(
            Pos2::new(rect.min.x + 48.0, rect.min.y + 16.0),
            Pos2::new(rect.max.x - 10.0, rect.max.y - 26.0),
        );
        let to_pos = |pull: f32, multiplier: f32| {
            Pos2::new(
                plot.min.x + pull.clamp(0.0, 1.0) * plot.width(),
                plot.max.y - (multiplier / y_max).clamp(0.0, 1.0) * plot.height(),
            )
        };
        let to_multiplier = |y: f32| ((plot.max.y - y) / plot.height() * y_max).clamp(0.0, y_max);
        let painter = ui.painter().clone();
        painter.rect_filled(plot, 5.0, FIELD_BG);
        for (value, label) in [
            (0.0, "0×".to_string()),
            (1.0, "1×".to_string()),
            (y_max, format!("{y_max:.1}×")),
        ] {
            let y = to_pos(0.0, value).y;
            painter.line_segment(
                [Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)],
                Stroke::new(
                    1.0_f32,
                    if value == 1.0 {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 110)
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 32)
                    },
                ),
            );
            painter.text(
                Pos2::new(plot.min.x - 5.0, y),
                Align2::RIGHT_CENTER,
                label,
                FontId::monospace(8.0),
                TEXT_DIM,
            );
        }
        let deadzone_x = to_pos(deadzone, 0.0).x;
        painter.rect_filled(
            Rect::from_min_max(plot.min, Pos2::new(deadzone_x, plot.max.y)),
            0.0,
            Color32::from_rgba_unmultiplied(255, 205, 120, 26),
        );
        painter.line_segment(
            [
                Pos2::new(deadzone_x, plot.min.y),
                Pos2::new(deadzone_x, plot.max.y),
            ],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 205, 120, 90)),
        );
        painter.text(
            Pos2::new(plot.min.x + 3.0, plot.min.y + 2.0),
            Align2::LEFT_TOP,
            "dz",
            FontId::monospace(8.0),
            Color32::from_rgba_unmultiplied(255, 205, 120, 190),
        );
        painter.text(
            Pos2::new(plot.min.x, plot.max.y + 4.0),
            Align2::LEFT_TOP,
            "0",
            FontId::monospace(8.0),
            TEXT_DIM,
        );
        painter.text(
            Pos2::new(plot.center().x, plot.max.y + 4.0),
            Align2::CENTER_TOP,
            "pull 0–100%",
            FontId::monospace(8.0),
            TEXT_DIM,
        );
        painter.text(
            Pos2::new(plot.max.x, plot.max.y + 4.0),
            Align2::RIGHT_TOP,
            "100",
            FontId::monospace(8.0),
            TEXT_DIM,
        );
        painter.line_segment(
            [
                Pos2::new(plot.min.x, plot.max.y),
                Pos2::new(plot.max.x, plot.max.y),
            ],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 70)),
        );
        painter.line_segment(
            [
                Pos2::new(plot.min.x, plot.min.y),
                Pos2::new(plot.min.x, plot.max.y),
            ],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 70)),
        );

        let lt_color = if enabled {
            WARN
        } else {
            Color32::from_rgba_unmultiplied(WARN.r(), WARN.g(), WARN.b(), 110)
        };
        let rt_color = if enabled {
            OK
        } else {
            Color32::from_rgba_unmultiplied(OK.r(), OK.g(), OK.b(), 110)
        };
        // A floor of exactly 0 follows the curve toward 0.01 and drops to a
        // true stop only at full pull.
        let lt_points = (0..=64)
            .map(|index| {
                let pull = index as f32 / 64.0;
                let shape = trigger_shape(pull, deadzone, curve, &points);
                to_pos(pull, decel_multiplier(decel_floor, shape))
            })
            .collect::<Vec<_>>();
        let rt_points = (0..=64)
            .map(|index| {
                let pull = index as f32 / 64.0;
                to_pos(
                    pull,
                    boost_cap.powf(trigger_shape(pull, deadzone, curve, &points)),
                )
            })
            .collect::<Vec<_>>();
        painter.add(egui::Shape::line(lt_points, Stroke::new(2.0_f32, lt_color)));
        painter.add(egui::Shape::line(rt_points, Stroke::new(2.0_f32, rt_color)));

        let lt_pos = to_pos(1.0, decel_floor);
        let rt_pos = to_pos(1.0, boost_cap);
        if view.connected > 0 {
            for (axis, multiplier, color) in [
                (
                    decel_axis.as_str(),
                    decel_multiplier(
                        decel_floor,
                        trigger_shape(pedal_pull(view, &decel_axis), deadzone, curve, &points),
                    ),
                    lt_color,
                ),
                (
                    accel_axis.as_str(),
                    boost_cap.powf(trigger_shape(
                        pedal_pull(view, &accel_axis),
                        deadzone,
                        curve,
                        &points,
                    )),
                    rt_color,
                ),
            ] {
                let pull = pedal_pull(view, axis);
                let x = to_pos(pull, 0.0).x;
                painter.extend(egui::Shape::dashed_line(
                    &[Pos2::new(x, plot.min.y), Pos2::new(x, plot.max.y)],
                    Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 130),
                    ),
                    3.0,
                    3.0,
                ));
                let marker = to_pos(pull, multiplier);
                painter.circle_filled(marker, 3.5, color);
                painter.circle_stroke(marker, 5.5, Stroke::new(1.0_f32, Color32::WHITE));
            }
        }

        let shape_x = deadzone + (1.0 - deadzone) * 0.5;
        let shape_multiplier = boost_cap.powf(0.5_f32.powf(curve.max(0.05)));
        let shape_pos = to_pos(shape_x, shape_multiplier);
        let dz_pos = Pos2::new(deadzone_x, plot.max.y - 6.0);

        let lt_response = ui.interact(
            Rect::from_center_size(lt_pos, Vec2::splat(16.0)),
            ui.id().with((accel_path, "lt-floor")),
            Sense::click_and_drag(),
        );
        if lt_response.dragged()
            && let Some(position) = lt_response.interact_pointer_pos()
        {
            let value = to_multiplier(position.y).clamp(0.0, 1.0);
            set_json_path(
                &mut self.model,
                &format!("{accel_path}.decel_floor"),
                json!(value),
            );
        }
        let rt_response = ui.interact(
            Rect::from_center_size(rt_pos, Vec2::splat(16.0)),
            ui.id().with((accel_path, "rt-cap")),
            Sense::click_and_drag(),
        );
        if rt_response.dragged()
            && let Some(position) = rt_response.interact_pointer_pos()
        {
            let value = to_multiplier(position.y).clamp(1.0, 100.0);
            set_json_path(
                &mut self.model,
                &format!("{accel_path}.boost_cap"),
                json!(value),
            );
        }
        let dz_response = ui.interact(
            Rect::from_center_size(dz_pos, Vec2::new(16.0, 20.0)),
            ui.id().with((accel_path, "deadzone")),
            Sense::click_and_drag(),
        );
        if dz_response.dragged()
            && let Some(position) = dz_response.interact_pointer_pos()
        {
            let max_deadzone = points
                .first()
                .map(|point| (point.pull - 0.10).max(0.0))
                .unwrap_or(0.9)
                .min(0.9);
            let value = ((position.x - plot.min.x) / plot.width()).clamp(0.0, max_deadzone);
            set_json_path(
                &mut self.model,
                &shape_path(consumer, "deadzone"),
                json!(value),
            );
        }
        // Shape points replace the power curve, so its handle only exists
        // while there are none.
        if boost_cap > 1.01 && points.is_empty() {
            let shape_response = ui.interact(
                Rect::from_center_size(shape_pos, Vec2::splat(16.0)),
                ui.id().with((accel_path, "curve")),
                Sense::click_and_drag(),
            );
            if shape_response.dragged()
                && let Some(position) = shape_response.interact_pointer_pos()
            {
                let multiplier = to_multiplier(position.y).clamp(1.001, boost_cap - 0.001);
                let shaped = (multiplier.ln() / boost_cap.ln()).clamp(0.001, 0.999);
                let value = (shaped.ln() / 0.5_f32.ln()).clamp(0.05, 5.0);
                set_json_path(
                    &mut self.model,
                    &shape_path(consumer, "curve"),
                    json!(value),
                );
            }
            paint_handle(
                &painter,
                shape_pos,
                TEXT_MUTED,
                shape_response.hovered() || shape_response.dragged(),
            );
            painter.text(
                Pos2::new(shape_pos.x + 8.0, shape_pos.y - 2.0),
                Align2::LEFT_BOTTOM,
                "~",
                FontId::monospace(8.0),
                TEXT_DIM,
            );
            if shape_response.hovered() {
                shape_response
                    .clone()
                    .on_hover_cursor(egui::CursorIcon::ResizeVertical)
                    .on_hover_text(
                        "Response curve: 1.0 is linear; higher stays slower until deeper pull",
                    );
            }
        }

        painter.circle_filled(
            dz_pos,
            4.5,
            if dz_response.hovered() || dz_response.dragged() {
                Color32::WHITE
            } else {
                TEXT_MUTED
            },
        );
        painter.text(
            Pos2::new(dz_pos.x + 8.0, dz_pos.y - 2.0),
            Align2::LEFT_BOTTOM,
            "dz",
            FontId::monospace(8.0),
            TEXT_DIM,
        );
        if lt_response.hovered() {
            lt_response
                .clone()
                .on_hover_cursor(egui::CursorIcon::ResizeVertical)
                .on_hover_text(format!("Full {decel_label} decel speed multiplier"));
        }
        if rt_response.hovered() {
            rt_response
                .clone()
                .on_hover_cursor(egui::CursorIcon::ResizeVertical)
                .on_hover_text(format!("Full {accel_label} accel speed multiplier"));
        }
        if dz_response.hovered() {
            dz_response
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                .on_hover_text("Initial trigger travel ignored");
        }
        paint_handle(
            &painter,
            lt_pos,
            lt_color,
            lt_response.hovered() || lt_response.dragged(),
        );
        paint_handle(
            &painter,
            rt_pos,
            rt_color,
            rt_response.hovered() || rt_response.dragged(),
        );

        let point_error = self.trigger_points_error(consumer);
        let border_color = if point_error.is_some() { ERROR } else { BORDER };
        painter.rect_stroke(
            plot,
            5.0,
            Stroke::new(1.0_f32, border_color),
            StrokeKind::Inside,
        );
        let plot_response = ui.interact(
            plot,
            ui.id().with((accel_path, "plot-points")),
            Sense::click(),
        );
        if plot_response.double_clicked()
            && points.len() < 5
            && let Some(position) = plot_response.interact_pointer_pos()
        {
            let pull = ((position.x - plot.min.x) / plot.width()).clamp(deadzone + 0.10, 0.90);
            if points.iter().all(|point| (point.pull - pull).abs() >= 0.10) {
                let output = trigger_shape(pull, deadzone, curve, &points);
                let mut next = points.clone();
                next.push(CurvePoint { pull, output });
                next.sort_by(|a, b| a.pull.total_cmp(&b.pull));
                self.selected_point = next
                    .iter()
                    .position(|point| (point.pull - pull).abs() < 1e-6)
                    .map(|index| (consumer, index));
                self.set_trigger_points(consumer, &next);
            }
        }

        let anchor = ShapeAnchor::new(decel_floor, boost_cap);
        let mut next_points = points.clone();
        let mut remove_point = None;
        let mut select = None;
        let mut move_point = false;
        for (index, point) in points.iter().enumerate() {
            let point_pos = to_pos(point.pull, anchor.multiplier(point.output));
            let response = ui.interact(
                Rect::from_center_size(point_pos, Vec2::splat(15.0)),
                ui.id().with((accel_path, "point", index)),
                Sense::click_and_drag(),
            );
            let selected = self.selected_point == Some((consumer, index));
            painter.circle_filled(
                point_pos,
                if selected { 5.5 } else { 4.0 },
                if selected { Color32::WHITE } else { ACCENT },
            );
            painter.circle_stroke(
                point_pos,
                if selected { 7.5 } else { 6.0 },
                Stroke::new(1.0_f32, ACCENT),
            );
            painter.text(
                Pos2::new(point_pos.x + 8.0, point_pos.y - 4.0),
                Align2::LEFT_BOTTOM,
                format!("P{}", index + 1),
                FontId::monospace(8.0),
                TEXT_DIM,
            );
            if response.clicked() {
                select = Some(index);
            }
            if response.secondary_clicked() {
                remove_point = Some(index);
            }
            if response.dragged()
                && let Some(position) = response.interact_pointer_pos()
            {
                let snap = if ui.input(|input| input.modifiers.alt) {
                    0.001
                } else {
                    0.01
                };
                let mut pull =
                    ((position.x - plot.min.x) / plot.width()).clamp(deadzone + 0.001, 0.999);
                let mut output = anchor
                    .shape(to_multiplier(position.y))
                    .map_or(point.output, |shape| (shape / snap).round() * snap);
                pull = (pull / snap).round() * snap;
                output = output.clamp(0.0, 1.0);
                let previous_pull = index
                    .checked_sub(1)
                    .map(|previous| points[previous].pull)
                    .unwrap_or(deadzone);
                let next_pull = points.get(index + 1).map(|next| next.pull).unwrap_or(1.0);
                let previous_output = index
                    .checked_sub(1)
                    .map(|previous| points[previous].output)
                    .unwrap_or(0.0);
                let next_output = points.get(index + 1).map(|next| next.output).unwrap_or(1.0);
                if next_pull - previous_pull >= 0.20 {
                    next_points[index].pull = pull.clamp(previous_pull + 0.10, next_pull - 0.10);
                }
                next_points[index].output = output.clamp(previous_output, next_output);
                move_point = true;
            }
            if response.hovered() {
                response.on_hover_text(format!(
                    "P{}: pull {:.0}% → shape {:.0}% (right-click to delete)",
                    index + 1,
                    point.pull * 100.0,
                    point.output * 100.0
                ));
            }
        }
        if let Some(index) = select {
            self.selected_point = Some((consumer, index));
        }
        if let Some(index) = remove_point {
            next_points.remove(index);
            self.set_trigger_points(consumer, &next_points);
            self.selected_point = None;
        } else if move_point {
            self.set_trigger_points(consumer, &next_points);
        }
    }
}

/// The line the shape handles ride on: the accel line when it rises, else the
/// decel line, so a handle sits on a curve the pedal really follows. Both lines
/// are functions of the same shape value.
#[derive(Clone, Copy)]
enum ShapeAnchor {
    Accel(f32),
    Decel(f32),
    Flat,
}

impl ShapeAnchor {
    fn new(decel_floor: f32, boost_cap: f32) -> Self {
        if boost_cap > 1.01 && boost_cap - 1.0 >= 1.0 - decel_floor {
            Self::Accel(boost_cap)
        } else if decel_floor < 0.99 {
            Self::Decel(decel_floor)
        } else {
            Self::Flat
        }
    }

    fn multiplier(self, shape: f32) -> f32 {
        match self {
            Self::Accel(cap) => cap.powf(shape),
            Self::Decel(floor) => decel_multiplier(floor, shape),
            Self::Flat => 1.0,
        }
    }

    /// Shape value under a dragged multiplier; `None` on a flat line.
    fn shape(self, multiplier: f32) -> Option<f32> {
        match self {
            Self::Accel(cap) => Some((multiplier.max(1.0).ln() / cap.ln()).clamp(0.0, 1.0)),
            Self::Decel(floor) => {
                // A zero floor rides the 0.01 curve (see `decel_factor`).
                let floor = floor.max(0.01);
                Some((multiplier.clamp(floor, 1.0).ln() / floor.ln()).clamp(0.0, 1.0))
            }
            Self::Flat => None,
        }
    }
}

/// A shape preset: label, i18n key, and its (pull, output) points.
type TriggerPreset = (&'static str, &'static str, &'static [(f32, f32)]);

/// An empty point list is the linear preset, which also resets the curve
/// exponent to 1.0.
const TRIGGER_PRESETS: [TriggerPreset; 4] = [
    ("Linear", "ui.action.linear", &[]),
    (
        "Soft start",
        "ui.preset.soft_start",
        &[(0.35, 0.10), (0.65, 0.40)],
    ),
    (
        "Precise",
        "ui.preset.precise",
        &[(0.35, 0.08), (0.65, 0.30), (0.85, 0.65)],
    ),
    (
        "Snappy",
        "ui.preset.snappy",
        &[(0.35, 0.05), (0.65, 0.55), (0.85, 0.90)],
    ),
];

/// The preset the current shape equals, if any; a tweaked shape is custom.
fn trigger_preset_index(curve: f32, points: &[CurvePoint]) -> Option<usize> {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
    TRIGGER_PRESETS.iter().position(|(_, _, preset)| {
        if preset.is_empty() {
            points.is_empty() && close(curve, 1.0)
        } else {
            points.len() == preset.len()
                && points
                    .iter()
                    .zip(preset.iter())
                    .all(|(point, &(pull, output))| {
                        close(point.pull, pull) && close(point.output, output)
                    })
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CurvePoint {
    pub(crate) pull: f32,
    pub(crate) output: f32,
}

/// Decel multiplier, computed by the daemon's own function so the chart
/// cannot drift from it.
pub(crate) fn decel_multiplier(floor: f32, shape: f32) -> f32 {
    niri_xmb::config::decel_factor(floor, shape)
}

pub(crate) fn trigger_shape(value: f32, deadzone: f32, curve: f32, points: &[CurvePoint]) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= deadzone {
        return 0.0;
    }
    if points.is_empty() {
        let normalized = ((value - deadzone) / (1.0 - deadzone).max(0.001)).clamp(0.0, 1.0);
        return normalized.powf(curve.max(0.05));
    }
    let mut previous_pull = deadzone;
    let mut previous_output = 0.0_f32;
    for point in points {
        if value <= point.pull {
            let span = (point.pull - previous_pull).max(0.001);
            let t = ((value - previous_pull) / span).clamp(0.0, 1.0);
            return previous_output + (point.output - previous_output) * t;
        }
        previous_pull = point.pull;
        previous_output = point.output;
    }
    let span = (1.0 - previous_pull).max(0.001);
    previous_output + (1.0 - previous_output) * ((value - previous_pull) / span).clamp(0.0, 1.0)
}

/// Deadzone then shape for one normalized axis/cursor magnitude. Matches the
/// daemon's pointer (`apply_radial_deadzone` + `shape`) and scroll
/// (`apply_deadzone` + `shape(scroll_curve)`) math for a single value.
pub(crate) fn axis_shape(input: f32, deadzone: f32, curve: f32) -> f32 {
    let input = input.clamp(0.0, 1.0);
    if input <= deadzone {
        return 0.0;
    }
    let normalized = ((input - deadzone) / (1.0 - deadzone).max(0.001)).clamp(0.0, 1.0);
    normalized.powf(curve.max(0.05))
}

/// Short on-screen name for a configured speed input: LT/RT for the analog
/// triggers, the controller label for a button, else the raw name.
pub(crate) fn trigger_axis_label(axis: &str) -> &str {
    match axis {
        "ABS_Z" => "LT",
        "ABS_RZ" => "RT",
        other => crate::bindings::BUTTONS
            .iter()
            .find(|(code, _)| *code == other)
            .map_or(other, |(_, label)| *label),
    }
}

/// Live pull of a speed pedal: the analog trigger value, or 0/1 for a button
/// pedal, as the daemon reads it.
pub(crate) fn pedal_pull(view: &GamepadLiveView, input: &str) -> f32 {
    if input.starts_with("BTN_") {
        f32::from(u8::from(view.button(input)))
    } else {
        view.trigger(input, trigger_axis_button(input))
    }
}

/// Digital fallback button for an analog trigger axis in live telemetry.
pub(crate) fn trigger_axis_button(axis: &str) -> &'static str {
    match axis {
        "ABS_RZ" => "BTN_TR2",
        _ => "BTN_TL2",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_dropdown_names_only_an_untouched_preset() {
        let soft = [
            CurvePoint {
                pull: 0.35,
                output: 0.10,
            },
            CurvePoint {
                pull: 0.65,
                output: 0.40,
            },
        ];
        assert_eq!(trigger_preset_index(1.0, &[]), Some(0));
        assert_eq!(trigger_preset_index(1.8, &[]), None);
        assert_eq!(trigger_preset_index(1.8, &soft), Some(1));
        let mut tweaked = soft;
        tweaked[1].output = 0.45;
        assert_eq!(trigger_preset_index(1.0, &tweaked), None);
    }

    #[test]
    fn decel_multiplier_follows_the_curve_and_reaches_zero_only_at_full_pull_for_a_zero_floor() {
        assert_eq!(decel_multiplier(0.0, 0.0), 1.0);
        assert!((decel_multiplier(0.0, 0.5) - 0.1).abs() < 1e-6);
        assert!(decel_multiplier(0.0, 0.99) > 0.0);
        assert_eq!(decel_multiplier(0.0, 1.0), 0.0);
        assert!((decel_multiplier(0.3, 0.5) - 0.3_f32.sqrt()).abs() < 1e-6);
    }

    #[test]
    fn trigger_shape_matches_daemon_math() {
        assert!(trigger_shape(0.0, 0.08, 1.0, &[]).abs() < 1e-6);
        assert!(trigger_shape(0.08, 0.08, 1.0, &[]).abs() < 1e-6);
        assert!((trigger_shape(1.0, 0.08, 1.0, &[]) - 1.0).abs() < 1e-6);
        assert!((trigger_shape(0.5, 0.0, 1.0, &[]) - 0.5).abs() < 1e-6);
        assert!(trigger_shape(0.5, 0.0, 2.0, &[]) < 0.5);
        assert!(
            (trigger_shape(0.5, 0.0, 0.0, &[]) - trigger_shape(0.5, 0.0, 0.05, &[])).abs() < 1e-6
        );
    }

    #[test]
    fn trigger_points_interpolate_and_fall_back() {
        let points = [
            CurvePoint {
                pull: 0.25,
                output: 0.10,
            },
            CurvePoint {
                pull: 0.50,
                output: 0.30,
            },
            CurvePoint {
                pull: 0.75,
                output: 0.70,
            },
        ];
        assert!((trigger_shape(0.08, 0.08, 1.0, &points) - 0.0).abs() < 1e-6);
        assert!((trigger_shape(0.25, 0.08, 1.0, &points) - 0.10).abs() < 1e-6);
        assert!((trigger_shape(0.50, 0.08, 1.0, &points) - 0.30).abs() < 1e-6);
        assert!((trigger_shape(0.75, 0.08, 1.0, &points) - 0.70).abs() < 1e-6);
        assert!((trigger_shape(1.0, 0.08, 1.0, &points) - 1.0).abs() < 1e-6);
        assert!((trigger_shape(0.50, 0.08, 3.0, &[]) - (0.42_f32 / 0.92).powf(3.0)).abs() < 1e-6);
    }
}
