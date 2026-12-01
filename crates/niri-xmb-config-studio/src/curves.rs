//! Trigger curve shaping, presets, graphs and the point inspector.

mod points;
use points::{point_seed, pull_after, pull_before};

use crate::live::GamepadLiveView;
use crate::model::{Consumer, defaults, get_path, set_json_path};
use crate::widgets::{
    NumericSpec, Unit, combo_arrow_step, field_row_tracked, numeric_slider_tracked,
};
use crate::{
    ACCENT, BORDER, FIELD_BG, OK, StudioApp, TEXT_DIM, TEXT_MUTED, WARN, paint_handle, tt,
};
use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use niri_xmb::config::slider_typical;
use serde_json::{Value, json};

/// Config path of one consumer's pull-shape field (`deadzone`, `curve`,
/// `points`): `trigger_*` for the pointer, `scroll_trigger_*` for scroll.
pub(crate) fn shape_path(consumer: Consumer, name: &str) -> String {
    match (consumer, name) {
        (Consumer::Pointer, "full_pull") => "gamepad.navi.pointer.full_pull".to_string(),
        (Consumer::Scroll, "full_pull") => "gamepad.navi.pointer.scroll_full_pull".to_string(),
        (Consumer::Pointer, _) => format!("gamepad.navi.pointer.trigger_{name}"),
        (Consumer::Scroll, _) => format!("gamepad.navi.pointer.scroll_trigger_{name}"),
    }
}

impl StudioApp {
    // -- Navi source flow --------------------------------------------------

    /// Pull at or above which the trigger counts as fully pulled, kept clear of
    /// the deadzone so the span between them is never empty.
    pub(crate) fn pull_full(&self, consumer: Consumer) -> f32 {
        let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let full = get_path(&self.model, &shape_path(consumer, "full_pull"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::full_pull) as f32;
        full.clamp((deadzone + 0.10).min(1.0), 1.0)
    }

    pub(crate) fn trigger_points_error(&self, consumer: Consumer) -> Option<String> {
        let prefixes: [&str; 2] = match consumer {
            Consumer::Pointer => [
                "gamepad.navi.pointer.trigger_",
                "gamepad.navi.pointer.full_pull",
            ],
            Consumer::Scroll => [
                "gamepad.navi.pointer.scroll_trigger_",
                "gamepad.navi.pointer.scroll_full_pull",
            ],
        };
        self.field_errors
            .iter()
            .find(|error| prefixes.iter().any(|prefix| error.path.starts_with(prefix)))
            .map(|error| error.message.clone())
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
        let full = self.pull_full(consumer);
        let curve = read("curve", defaults::trigger_curve());
        let points = self.trigger_points(consumer);
        (
            trigger_shape(decel, deadzone, full, curve, &points),
            trigger_shape(accel, deadzone, full, curve, &points),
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

    pub(crate) fn add_trigger_point(&mut self, consumer: Consumer) {
        let points = self.trigger_points(consumer);
        if points.len() >= 5 {
            return;
        }
        let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let full = self.pull_full(consumer);
        let curve = get_path(&self.model, &shape_path(consumer, "curve"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_curve) as f32;
        let Some(pull) = point_seed(&points, deadzone, full) else {
            return;
        };
        let output = trigger_shape(pull, deadzone, full, curve, &points);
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
        let full = self.pull_full(consumer);
        let max = points
            .first()
            .map(|point| pull_before(point.pull).max(0.0))
            .unwrap_or(0.9)
            .min(0.9)
            .min((full - 0.10001).max(0.0));
        let mut value = get_path(&self.model, &shape_path(consumer, "deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone);
        let (changed, slider) =
            field_row_tracked(ui, Some(&deadzone_path), "Trigger Deadzone", |ui| {
                numeric_slider_tracked(
                    ui,
                    &mut value,
                    NumericSpec::new(
                        0.0,
                        max as f64 * 100.0,
                        slider_typical::NAVI_DEADZONE,
                        1.0,
                        Unit::Percent,
                    ),
                )
            });
        self.note_content(&slider);
        if changed {
            set_json_path(
                &mut self.model,
                &shape_path(consumer, "deadzone"),
                json!(value),
            );
        }
        self.show_field_error(ui, &deadzone_path);
    }

    /// Full pull: the pull at or above which the trigger counts as 100%, for
    /// triggers that never reach full travel. Bounded by the deadzone and the
    /// last shape point; the daemon rejects anything tighter.
    pub(crate) fn full_pull_field(&mut self, ui: &mut Ui, consumer: Consumer) {
        let path = shape_path(consumer, "full_pull");
        let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone);
        let last = self
            .trigger_points(consumer)
            .last()
            .map_or(0.0, |point| f64::from(point.pull) + 0.02);
        let min = (deadzone + 0.10001).max(last).clamp(0.5, 1.0);
        let mut value = get_path(&self.model, &path)
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::full_pull);
        let (changed, slider) = field_row_tracked(ui, Some(&path), "Full Pull", |ui| {
            numeric_slider_tracked(
                ui,
                &mut value,
                // The default is 100%: triggers that reach full travel need no
                // cap, so the bar spans the whole valid range (documented edge
                // case) and only short-travel triggers move it down.
                NumericSpec::new(min * 100.0, 100.0, min * 100.0..=100.0, 1.0, Unit::Percent),
            )
        });
        self.note_content(&slider);
        if changed {
            set_json_path(&mut self.model, &path, json!(value));
        }
        self.show_field_error(ui, &path);
    }
}

/// Whether every preset point satisfies daemon `validate_trigger_shape`
/// bounds (`point.pull > deadzone`, `point.pull < full`, and spacing >= 0.10).
pub(super) fn preset_fits(points: &[(f32, f32)], deadzone: f32, full: f32) -> bool {
    let mut previous = deadzone;
    for &(pull, _) in points {
        if pull <= deadzone || pull >= full || pull - previous < 0.10 {
            return false;
        }
        previous = pull;
    }
    true
}

/// Clamp and round a dragged `full_pull` cap so it stays strictly above
/// `deadzone + 0.10` and every existing point's pull after rounding.
pub(super) fn clamp_full_pull(raw: f32, deadzone: f32, last_pull: Option<f32>) -> f32 {
    let mut steps = (raw.clamp(0.5, 1.0) * 100.0).round() as i32;
    steps = steps.clamp(50, 100);
    while steps < 100 {
        let candidate = steps as f32 / 100.0;
        let clears_dz = candidate > deadzone + 0.10;
        let clears_last = last_pull.is_none_or(|pull| candidate > pull);
        if clears_dz && clears_last {
            break;
        }
        steps += 1;
    }
    steps as f32 / 100.0
}

/// Compute a daemon-valid pull for double-click insertion on the trigger graph.
pub(super) fn valid_insert_pull(
    raw: f32,
    deadzone: f32,
    full: f32,
    points: &[CurvePoint],
) -> Option<f32> {
    let min_pull = pull_after(deadzone);
    let max_pull = full.next_down();
    if min_pull > max_pull {
        return None;
    }
    let upper = (full - 0.05).clamp(min_pull, max_pull);
    let pull = raw.clamp(min_pull, upper);
    if pull <= deadzone || pull >= full || pull - deadzone < 0.10 {
        return None;
    }
    let spaced = points.iter().all(|point| {
        if point.pull < pull {
            pull - point.pull >= 0.10
        } else {
            point.pull - pull >= 0.10
        }
    });
    spaced.then_some(pull)
}

impl StudioApp {
    pub(crate) fn trigger_presets(&mut self, ui: &mut Ui, consumer: Consumer) {
        ui.horizontal_wrapped(|ui| {
            let shape = ui.label(RichText::new("Shape").size(10.0).color(TEXT_DIM));
            crate::focus::mark_row(ui, shape.rect, "Shape");
            let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
                .and_then(Value::as_f64)
                .unwrap_or_else(defaults::trigger_deadzone) as f32;
            let full = self.pull_full(consumer);
            let curve = get_path(&self.model, &shape_path(consumer, "curve"))
                .and_then(Value::as_f64)
                .unwrap_or_else(defaults::trigger_curve) as f32;
            let existing = self.trigger_points(consumer);
            let current = trigger_preset_index(curve, &existing);
            // Arrow cycle over the presets that fit, like the popup rows.
            let step = combo_arrow_step(ui, ("trigger-shape-preset", consumer.label()));
            if step != 0 {
                let fitting = TRIGGER_PRESETS
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, _, points))| preset_fits(points, deadzone, full))
                    .map(|(index, _)| index)
                    .collect::<Vec<_>>();
                if !fitting.is_empty() {
                    let position = current
                        .and_then(|at| fitting.iter().position(|fit| *fit == at))
                        .map_or(if step > 0 { -1 } else { 0 }, |index| index as isize);
                    let next = fitting
                        [(position + step as isize).rem_euclid(fitting.len() as isize) as usize];
                    self.apply_trigger_preset(consumer, next);
                }
            }
            let mut chosen = None;
            let preset = egui::ComboBox::from_id_salt(("trigger-shape-preset", consumer.label()))
                .width(110.0)
                .selected_text(current.map_or("Custom", |index| TRIGGER_PRESETS[index].0))
                .show_ui(ui, |ui| {
                    for (index, (label, key, points)) in TRIGGER_PRESETS.iter().enumerate() {
                        let fits = preset_fits(points, deadzone, full);
                        let option = ui.add_enabled(
                            fits,
                            egui::Button::selectable(current == Some(index), *label),
                        );
                        if !fits && option.contains_pointer() {
                            let too_high_dz = points.first().is_some_and(|&(pull, _)| {
                                pull <= deadzone || pull - deadzone < 0.10
                            });
                            let too_low_full = points.last().is_some_and(|&(pull, _)| pull >= full);
                            let reason = match (too_high_dz, too_low_full) {
                                (true, true) => {
                                    "Widen trigger deadzone and full pull for this preset"
                                }
                                (false, true) => "Raise full pull to use this preset",
                                _ => "Lower the trigger deadzone to use this preset",
                            };
                            crate::widgets::warn_hover(ui, option.rect, reason);
                        }
                        if tt(option, key).clicked() {
                            chosen = Some(index);
                        }
                    }
                });
            self.note_content(&preset.response);
            if let Some(index) = chosen {
                self.apply_trigger_preset(consumer, index);
            }
            let can_add = point_seed(&existing, deadzone, full).is_some();
            let add_point = ui.add_enabled(
                can_add,
                egui::Button::new(crate::i18n::label_for_key("ui.curve.add", "+ Point")).small(),
            );
            self.note_content(&add_point);
            crate::focus::mark_row(
                ui,
                Rect::from_min_max(
                    add_point.rect.left_top() - Vec2::new(1.0, 0.0),
                    add_point.rect.left_bottom(),
                ),
                "+ Point",
            );
            if add_point.clicked() {
                self.add_trigger_point(consumer);
                if let Some((owner, index)) = self.selected_point
                    && owner == consumer
                {
                    self.set_selected_point(ui.ctx(), consumer, Some(index));
                }
            }
            let convert = tt(ui.small_button("Edit As Points"), "ui.action.convert_curve");
            self.note_content(&convert);
            crate::focus::mark_row(
                ui,
                Rect::from_min_max(
                    convert.rect.left_top() - Vec2::new(1.0, 0.0),
                    convert.rect.left_bottom(),
                ),
                "Edit As Points",
            );
            if convert.clicked() {
                for _ in self.trigger_points(consumer).len()..3 {
                    self.add_trigger_point(consumer);
                }
            }
        });
    }

    /// Apply one trigger-shape preset: empty presets reset the power curve,
    /// the rest write their points. Shared by the popup pick and arrow cycle.
    fn apply_trigger_preset(&mut self, consumer: Consumer, index: usize) {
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
        let full = self.pull_full(consumer);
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

        // Cap the plot so a wide row cannot outgrow its card and clip at the
        // window edge; narrower columns still use their full width.
        let width = ui.available_width().min(512.0);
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
                        crate::style::with_alpha(crate::style::WHITE, 110)
                    } else {
                        crate::style::with_alpha(crate::style::WHITE, 32)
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
        let full_x = to_pos(full, 0.0).x;
        if full < 0.999 {
            // Pull past the cap counts as 100%.
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(full_x, plot.min.y), plot.max),
                0.0,
                crate::style::with_alpha(crate::style::CURVE_DEADZONE, 22),
            );
            painter.line_segment(
                [Pos2::new(full_x, plot.min.y), Pos2::new(full_x, plot.max.y)],
                Stroke::new(
                    1.0_f32,
                    crate::style::with_alpha(crate::style::CURVE_DEADZONE, 90),
                ),
            );
        }
        painter.rect_filled(
            Rect::from_min_max(plot.min, Pos2::new(deadzone_x, plot.max.y)),
            0.0,
            crate::style::with_alpha(crate::style::CURVE_BAND, 26),
        );
        painter.line_segment(
            [
                Pos2::new(deadzone_x, plot.min.y),
                Pos2::new(deadzone_x, plot.max.y),
            ],
            Stroke::new(
                1.0_f32,
                crate::style::with_alpha(crate::style::CURVE_BAND, 90),
            ),
        );
        painter.text(
            Pos2::new(plot.min.x + 3.0, plot.min.y + 2.0),
            Align2::LEFT_TOP,
            "dz",
            FontId::monospace(8.0),
            crate::style::with_alpha(crate::style::CURVE_BAND, 190),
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
            Stroke::new(1.0_f32, crate::style::with_alpha(crate::style::WHITE, 70)),
        );
        painter.line_segment(
            [
                Pos2::new(plot.min.x, plot.min.y),
                Pos2::new(plot.min.x, plot.max.y),
            ],
            Stroke::new(1.0_f32, crate::style::with_alpha(crate::style::WHITE, 70)),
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
                let shape = trigger_shape(pull, deadzone, full, curve, &points);
                to_pos(pull, decel_multiplier(decel_floor, shape))
            })
            .collect::<Vec<_>>();
        let rt_points = (0..=64)
            .map(|index| {
                let pull = index as f32 / 64.0;
                to_pos(
                    pull,
                    boost_cap.powf(trigger_shape(pull, deadzone, full, curve, &points)),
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
                        trigger_shape(
                            pedal_pull(view, &decel_axis),
                            deadzone,
                            full,
                            curve,
                            &points,
                        ),
                    ),
                    lt_color,
                ),
                (
                    accel_axis.as_str(),
                    boost_cap.powf(trigger_shape(
                        pedal_pull(view, &accel_axis),
                        deadzone,
                        full,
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
                painter.circle_stroke(marker, 5.5, Stroke::new(1.0_f32, crate::style::WHITE));
            }
        }

        let shape_x = deadzone + (full - deadzone) * 0.5;
        let shape_multiplier = boost_cap.powf(0.5_f32.powf(curve.max(0.05)));
        let shape_pos = to_pos(shape_x, shape_multiplier);
        let dz_pos = Pos2::new(deadzone_x, plot.max.y - 6.0);
        let cap_pos = Pos2::new(full_x, plot.max.y - 6.0);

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
                .map(|point| pull_before(point.pull).max(0.0))
                .unwrap_or(0.9)
                .min(0.9)
                .min((full - 0.10001).max(0.0));
            let value = ((position.x - plot.min.x) / plot.width()).clamp(0.0, max_deadzone);
            set_json_path(
                &mut self.model,
                &shape_path(consumer, "deadzone"),
                json!(value),
            );
        }
        let cap_response = ui.interact(
            Rect::from_center_size(cap_pos, Vec2::new(16.0, 20.0)),
            ui.id().with((accel_path, "full-pull")),
            Sense::click_and_drag(),
        );
        if cap_response.dragged()
            && let Some(position) = cap_response.interact_pointer_pos()
        {
            let raw = (position.x - plot.min.x) / plot.width();
            let value = clamp_full_pull(raw, deadzone, points.last().map(|point| point.pull));
            set_json_path(
                &mut self.model,
                &shape_path(consumer, "full_pull"),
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
                    .on_hover_cursor(egui::CursorIcon::ResizeVertical);
            }
        }

        painter.circle_filled(
            dz_pos,
            4.5,
            if dz_response.hovered() || dz_response.dragged() {
                crate::style::WHITE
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
        painter.circle_filled(
            cap_pos,
            4.5,
            if cap_response.hovered() || cap_response.dragged() {
                crate::style::WHITE
            } else {
                TEXT_MUTED
            },
        );
        painter.text(
            Pos2::new(cap_pos.x - 8.0, cap_pos.y - 2.0),
            Align2::RIGHT_BOTTOM,
            "cap",
            FontId::monospace(8.0),
            TEXT_DIM,
        );
        if cap_response.hovered() {
            cap_response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        }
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
            dz_response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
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
        let border_color = BORDER;
        painter.rect_stroke(
            plot,
            5.0,
            Stroke::new(1.0_f32, border_color),
            StrokeKind::Inside,
        );
        if let Some(error) = point_error {
            crate::widgets::warn_hover(ui, plot, error);
        }
        let plot_response = ui.interact(
            plot,
            ui.id().with((accel_path, "plot-points")),
            Sense::click(),
        );
        if plot_response.double_clicked()
            && points.len() < 5
            && let Some(position) = plot_response.interact_pointer_pos()
            && let Some(pull) = valid_insert_pull(
                (position.x - plot.min.x) / plot.width(),
                deadzone,
                full,
                &points,
            )
        {
            let output = trigger_shape(pull, deadzone, full, curve, &points);
            let mut next = points.clone();
            next.push(CurvePoint { pull, output });
            next.sort_by(|a, b| a.pull.total_cmp(&b.pull));
            let inserted = next
                .iter()
                .position(|point| (point.pull - pull).abs() < 1e-6);
            self.set_selected_point(ui.ctx(), consumer, inserted);
            self.set_trigger_points(consumer, &next);
        }

        let anchor = ShapeAnchor::new(decel_floor, boost_cap);
        let selected_index = self.selected_point_for(ui.ctx(), consumer, points.len());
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
            let selected = selected_index == Some(index);
            painter.circle_filled(
                point_pos,
                if selected { 5.5 } else { 4.0 },
                if selected {
                    crate::style::WHITE
                } else {
                    ACCENT
                },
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
                let mut pull = ((position.x - plot.min.x) / plot.width())
                    .clamp(deadzone + 0.001, full.next_down());
                let mut output = anchor
                    .shape(to_multiplier(position.y))
                    .map_or(point.output, |shape| (shape / snap).round() * snap);
                pull = (pull / snap).round() * snap;
                output = output.clamp(0.0, 1.0);
                let previous_pull = index
                    .checked_sub(1)
                    .map(|previous| points[previous].pull)
                    .unwrap_or(deadzone);
                let min_pull = pull_after(previous_pull);
                let max_pull = points
                    .get(index + 1)
                    .map_or(full.next_down(), |next| pull_before(next.pull));
                let previous_output = index
                    .checked_sub(1)
                    .map(|previous| points[previous].output)
                    .unwrap_or(0.0);
                let next_output = points.get(index + 1).map(|next| next.output).unwrap_or(1.0);
                if min_pull <= max_pull {
                    next_points[index].pull = pull.clamp(min_pull, max_pull);
                }
                next_points[index].output = output.clamp(previous_output, next_output);
                move_point = true;
            }
            if response.hovered() {
                response.on_hover_text(format!(
                    "P{}: pull {:.0}% -> shape {:.0}% (right-click to delete)",
                    index + 1,
                    point.pull * 100.0,
                    point.output * 100.0
                ));
            }
        }
        if let Some(index) = select {
            self.set_selected_point(ui.ctx(), consumer, Some(index));
        }
        if let Some(index) = remove_point {
            self.set_selected_point(ui.ctx(), consumer, Some(index));
            self.open_curve_delete(ui.ctx(), consumer, index);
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
        "Soft Start",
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

/// Curve point, trigger shaping, axis shaping, and decel multiplier come
/// straight from the daemon's `niri_xmb::config` so the graph cannot drift.
pub(crate) use niri_xmb::config::{
    GamepadTriggerPoint as CurvePoint, decel_factor as decel_multiplier, shape_axis as axis_shape,
    shape_trigger as trigger_shape,
};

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
        assert!(trigger_shape(0.0, 0.08, 1.0, 1.0, &[]).abs() < 1e-6);
        assert!(trigger_shape(0.08, 0.08, 1.0, 1.0, &[]).abs() < 1e-6);
        assert!((trigger_shape(1.0, 0.08, 1.0, 1.0, &[]) - 1.0).abs() < 1e-6);
        assert!((trigger_shape(0.5, 0.0, 1.0, 1.0, &[]) - 0.5).abs() < 1e-6);
        assert!(trigger_shape(0.5, 0.0, 1.0, 2.0, &[]) < 0.5);
        assert!(
            (trigger_shape(0.5, 0.0, 1.0, 0.0, &[]) - trigger_shape(0.5, 0.0, 1.0, 0.05, &[]))
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn pull_cap_counts_as_full_and_rescales_the_span() {
        assert_eq!(trigger_shape(0.97, 0.08, 0.95, 1.0, &[]), 1.0);
        assert_eq!(trigger_shape(0.95, 0.08, 0.95, 1.0, &[]), 1.0);
        assert!((trigger_shape(0.515, 0.08, 0.95, 1.0, &[]) - 0.5).abs() < 1e-6);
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
        assert!((trigger_shape(0.08, 0.08, 1.0, 1.0, &points) - 0.0).abs() < 1e-6);
        assert!((trigger_shape(0.25, 0.08, 1.0, 1.0, &points) - 0.10).abs() < 1e-6);
        assert!((trigger_shape(0.50, 0.08, 1.0, 1.0, &points) - 0.30).abs() < 1e-6);
        assert!((trigger_shape(0.75, 0.08, 1.0, 1.0, &points) - 0.70).abs() < 1e-6);
        assert!((trigger_shape(1.0, 0.08, 1.0, 1.0, &points) - 1.0).abs() < 1e-6);
        assert!(
            (trigger_shape(0.50, 0.08, 1.0, 3.0, &[]) - (0.42_f32 / 0.92).powf(3.0)).abs() < 1e-6
        );
    }

    #[test]
    fn trigger_sliders_keep_their_typical_ranges() {
        use crate::widgets::{assert_slider_typical, assert_slider_typical_edge};
        // With no shape points the deadzone may reach 90%, and the tuned 10%
        // default sits mid-bar.
        let deadzone =
            NumericSpec::new(0.0, 90.0, slider_typical::NAVI_DEADZONE, 1.0, Unit::Percent);
        assert!(deadzone.typical().contains(&10.0));
        assert_slider_typical("Trigger Deadzone", deadzone, defaults::trigger_deadzone());

        // The pull cap defaults to full travel (100%), which is the top of its
        // range: the bar spans the valid envelope instead of a typical band.
        let full_pull = NumericSpec::new(30.0, 100.0, 30.0..=100.0, 1.0, Unit::Percent);
        assert_slider_typical_edge("Full Pull", full_pull, defaults::full_pull());

        // A shape point's output spans 0-100%, its whole meaningful range.
        let shape = NumericSpec::new(0.0, 100.0, 0.0..=100.0, 0.5, Unit::Percent);
        assert_slider_typical("Shape", shape, 0.5);
    }

    #[test]
    fn trigger_preset_cap_and_insert_helpers_satisfy_daemon_validation() {
        // With deadzone=0.10 and full=0.60, presets whose last point >= 0.60 must not fit.
        for (label, _, points) in TRIGGER_PRESETS {
            let fits = preset_fits(points, 0.10, 0.60);
            let mut config = niri_xmb::config::Config::default();
            config.gamepad.navi.pointer.trigger_deadzone = 0.10;
            config.gamepad.navi.pointer.full_pull = 0.60;
            config.gamepad.navi.pointer.trigger_points = points
                .iter()
                .map(|&(pull, output)| niri_xmb::config::GamepadTriggerPoint { pull, output })
                .collect();
            assert_eq!(
                fits,
                config.validate_all().is_empty(),
                "preset {label} fit check must match daemon validation"
            );
        }

        // Dragging full_pull down with deadzone=0.40 must stay strictly above 0.50 after rounding.
        let cap = clamp_full_pull(0.45, 0.40, None);
        assert!(cap > 0.50, "expected cap > 0.50, got {cap}");
        let mut config = niri_xmb::config::Config::default();
        config.gamepad.navi.pointer.trigger_deadzone = 0.40;
        config.gamepad.navi.pointer.full_pull = cap;
        assert!(
            config.validate_all().is_empty(),
            "{:?}",
            config.validate_all()
        );

        // Dragging full_pull with an existing point at 0.85 stays strictly above 0.85.
        let cap_with_point = clamp_full_pull(0.70, 0.10, Some(0.85));
        assert!(cap_with_point > 0.85, "got {cap_with_point}");

        // Double-click insertion in a tight range always satisfies validate_trigger_shape.
        let inserted =
            valid_insert_pull(0.99, 0.40, 0.51, &[]).expect("fits between 0.40 and 0.51");
        config.gamepad.navi.pointer.full_pull = 0.51;
        config.gamepad.navi.pointer.trigger_points = vec![niri_xmb::config::GamepadTriggerPoint {
            pull: inserted,
            output: 0.5,
        }];
        assert!(
            config.validate_all().is_empty(),
            "{:?}",
            config.validate_all()
        );
    }
}
