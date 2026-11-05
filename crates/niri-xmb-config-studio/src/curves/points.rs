//! Verb and mouse twins for the interior trigger points.
use super::*;
use crate::focus::{self, FieldKind};
use crate::verbs::Verb;

fn delete_id() -> egui::Id {
    egui::Id::new("curve-point-delete")
}

#[derive(Clone)]
struct DeletePoint {
    consumer: Consumer,
    index: usize,
    confirm: bool,
    return_to: Option<egui::Id>,
}

/// Match the daemon's f32 subtraction at the 0.10 boundary.
pub(super) fn pull_after(previous: f32) -> f32 {
    let candidate = previous + 0.10;
    if candidate - previous < 0.10 {
        candidate.next_up()
    } else {
        candidate
    }
}

pub(super) fn pull_before(next: f32) -> f32 {
    let candidate = next - 0.10;
    if next - candidate < 0.10 {
        candidate.next_down()
    } else {
        candidate
    }
}

/// Zero interior points is valid: the daemon then uses the power curve.
pub(super) fn point_seed(points: &[CurvePoint], deadzone: f32, full: f32) -> Option<f32> {
    if points.len() >= 5 {
        return None;
    }
    let mut previous = deadzone;
    let mut gaps = Vec::new();
    for next in points.iter().map(|point| point.pull).chain([full]) {
        let minimum = pull_after(previous);
        let maximum = if next == full {
            full.next_down()
        } else {
            pull_before(next)
        };
        if minimum <= maximum {
            gaps.push((minimum, maximum));
        }
        previous = next;
    }
    gaps.into_iter()
        .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
        .map(|(min, max)| (min + max) * 0.5)
}

impl StudioApp {
    pub(super) fn open_curve_delete(
        &mut self,
        ctx: &egui::Context,
        consumer: Consumer,
        index: usize,
    ) {
        ctx.data_mut(|data| {
            data.insert_temp(
                delete_id(),
                DeletePoint {
                    consumer,
                    index,
                    confirm: false,
                    return_to: self.focus.current().map(|node| node.id),
                },
            )
        });
    }

    /// The dialog owns directions and confirm; close always cancels.
    pub(crate) fn curve_delete_verb(&mut self, ctx: &egui::Context, verb: Verb) -> bool {
        let pending = ctx.data_mut(|data| data.get_temp::<DeletePoint>(delete_id()));
        let Some(mut pending) = pending else {
            return false;
        };
        match verb {
            Verb::Close => {
                if let Some(id) = pending.return_to {
                    self.focus.sync_later(id);
                }
                ctx.data_mut(|data| data.remove::<DeletePoint>(delete_id()));
            }
            Verb::Confirm => {
                if pending.confirm {
                    let mut points = self.trigger_points(pending.consumer);
                    if pending.index < points.len() {
                        points.remove(pending.index);
                    }
                    self.set_trigger_points(pending.consumer, &points);
                    self.selected_point = (!points.is_empty()).then_some((
                        pending.consumer,
                        pending.index.min(points.len().saturating_sub(1)),
                    ));
                }
                if let Some(id) = pending.return_to {
                    self.focus.sync(id);
                }
                ctx.data_mut(|data| data.remove::<DeletePoint>(delete_id()));
            }
            Verb::Right | Verb::Down | Verb::Next => {
                pending.confirm = true;
                ctx.data_mut(|data| data.insert_temp(delete_id(), pending));
            }
            Verb::Left | Verb::Up | Verb::Previous => {
                pending.confirm = false;
                ctx.data_mut(|data| data.insert_temp(delete_id(), pending));
            }
        }
        true
    }

    pub(crate) fn curve_point_selector(&mut self, ui: &mut Ui, consumer: Consumer) {
        let points = self.trigger_points(consumer);
        let memory = ui.id().with(("selected-point", consumer.label()));
        let saved = ui
            .ctx()
            .data_mut(|data| data.get_temp::<usize>(memory))
            .unwrap_or(0);
        let mut plus = ui
            .ctx()
            .data_mut(|data| data.get_temp::<bool>(memory.with("plus")))
            .unwrap_or(false);
        let selected = self
            .selected_point
            .filter(|(owner, index)| *owner == consumer && *index < points.len())
            .map_or(saved.min(points.len().saturating_sub(1)), |(_, index)| {
                index
            });
        self.selected_point = (!points.is_empty()).then_some((consumer, selected));
        ui.ctx().data_mut(|data| data.insert_temp(memory, selected));
        crate::widgets::field_row_path(ui, Some("ui.curve.point"), "Point", |ui| {
            let salt = ("curve-point", consumer.label());
            let delta = combo_arrow_step(ui, salt);
            let mut pick = None;
            if delta != 0 {
                let current = if plus { points.len() } else { selected };
                pick = Some((current as i32 + delta).rem_euclid(points.len() as i32 + 1) as usize);
            }
            let response = egui::ComboBox::from_id_salt(salt)
                .selected_text(if points.is_empty() || plus {
                    "+ Point".to_string()
                } else {
                    format!("Point {}", selected + 1)
                })
                .show_ui(ui, |ui| {
                    for index in 0..points.len() {
                        if ui
                            .selectable_label(index == selected, format!("Point {}", index + 1))
                            .clicked()
                        {
                            pick = Some(index);
                        }
                    }
                    if ui.selectable_label(false, "+ Point").clicked() {
                        pick = Some(points.len());
                    }
                });
            self.note_content(&response.response);
            if let Some(index) = pick {
                if index == points.len() {
                    self.add_trigger_point(consumer);
                    plus = self.trigger_points(consumer).len() == points.len();
                } else {
                    self.selected_point = Some((consumer, index));
                    plus = false;
                }
                if let Some((owner, selected)) = self.selected_point
                    && owner == consumer
                {
                    ui.ctx().data_mut(|data| data.insert_temp(memory, selected));
                }
                ui.ctx()
                    .data_mut(|data| data.insert_temp(memory.with("plus"), plus));
            }
            false
        });
    }

    pub(crate) fn point_inspector(&mut self, ui: &mut Ui, consumer: Consumer) {
        self.curve_point_selector(ui, consumer);
        let points = self.trigger_points(consumer);
        let Some((owner, index)) = self.selected_point else {
            return;
        };
        if owner != consumer || index >= points.len() {
            return;
        }
        let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let full = self.pull_full(consumer);
        let min_pull = pull_after(
            points
                .get(index.wrapping_sub(1))
                .map_or(deadzone, |point| point.pull),
        );
        let max_pull = points
            .get(index + 1)
            .map_or(full.next_down(), |point| pull_before(point.pull));
        let min_output = points
            .get(index.wrapping_sub(1))
            .map_or(0.0, |point| point.output);
        let max_output = points.get(index + 1).map_or(1.0, |point| point.output);
        let mut pull = f64::from(points[index].pull);
        let mut output = f64::from(points[index].output);
        let (pull_changed, response) = field_row_tracked(ui, Some("ui.curve.pull"), "Pull", |ui| {
            numeric_slider_tracked(
                ui,
                &mut pull,
                NumericSpec::new(
                    f64::from(min_pull) * 100.0,
                    f64::from(max_pull.max(min_pull)) * 100.0,
                    f64::from(min_pull) * 100.0..=f64::from(max_pull.max(min_pull)) * 100.0,
                    0.5,
                    Unit::Percent,
                ),
            )
        });
        self.note_content(&response);
        self.show_errors_for_prefix(ui, &shape_path(consumer, "points"));
        let (output_changed, response) =
            field_row_tracked(ui, Some("ui.curve.output"), "Output", |ui| {
                numeric_slider_tracked(
                    ui,
                    &mut output,
                    NumericSpec::new(
                        f64::from(min_output) * 100.0,
                        f64::from(max_output) * 100.0,
                        f64::from(min_output) * 100.0..=f64::from(max_output) * 100.0,
                        0.5,
                        Unit::Percent,
                    ),
                )
            });
        self.note_content(&response);
        self.show_errors_for_prefix(ui, &shape_path(consumer, "points"));
        if pull_changed || output_changed {
            let mut next = points;
            next[index] = CurvePoint {
                pull: pull as f32,
                output: output as f32,
            };
            self.set_trigger_points(consumer, &next);
        }
        let delete = ui.button(crate::i18n::label_for_key(
            "ui.curve.delete",
            "Delete Point",
        ));
        self.note_content(&delete);
        focus::mark_row(
            ui,
            Rect::from_min_max(
                delete.rect.left_top() - Vec2::new(1.0, 0.0),
                delete.rect.left_bottom(),
            ),
            "Delete Point",
        );
        if delete.clicked() {
            self.open_curve_delete(ui.ctx(), consumer, index);
        }
        self.curve_delete_dialog(ui, consumer);
    }

    fn curve_delete_dialog(&mut self, ui: &mut Ui, consumer: Consumer) {
        let Some(pending) = ui
            .ctx()
            .data_mut(|data| data.get_temp::<DeletePoint>(delete_id()))
        else {
            return;
        };
        if pending.consumer != consumer {
            return;
        }
        egui::Modal::new(delete_id()).show(ui.ctx(), |ui| {
            ui.label(format!("Delete point {}?", pending.index + 1));
            let group = focus::open_group(ui, "curve-delete-dialog", "Delete Point?", false);
            let row = ui.horizontal(|ui| {
                for (label, confirm) in [("Keep Point", false), ("Delete Point", true)] {
                    let response = ui.button(label);
                    focus::mark_kind(ui, response.id, FieldKind::Action);
                    self.note_content(&response);
                    focus::mark_row(
                        ui,
                        Rect::from_min_max(
                            response.rect.left_top() - Vec2::new(1.0, 0.0),
                            response.rect.left_bottom(),
                        ),
                        label,
                    );
                    if pending.confirm == confirm {
                        self.focus.sync(response.id);
                        crate::focus::paint_focus_ring(ui, response.rect);
                    }
                    if response.clicked() {
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(
                                delete_id(),
                                DeletePoint {
                                    confirm,
                                    ..pending.clone()
                                },
                            )
                        });
                        self.curve_delete_verb(ui.ctx(), Verb::Confirm);
                    }
                }
            });
            focus::close_group(ui, group, row.response.rect);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_and_numeric_envelopes_match_daemon_point_constraints() {
        for (deadzone, full) in [(0.1, 1.0), (0.39, 0.5), (0.89, 1.0)] {
            let mut points = Vec::new();
            while let Some(pull) = point_seed(&points, deadzone, full) {
                points.push(CurvePoint { pull, output: 0.5 });
                points.sort_by(|a, b| a.pull.total_cmp(&b.pull));
                let mut config = niri_xmb::config::Config::default();
                config.gamepad.navi.pointer.trigger_deadzone = deadzone;
                config.gamepad.navi.pointer.trigger_full_pull = full;
                config.gamepad.navi.pointer.trigger_points = points
                    .iter()
                    .map(|point| niri_xmb::config::GamepadTriggerPoint {
                        pull: point.pull,
                        output: point.output,
                    })
                    .collect();
                assert!(
                    config.validate_all().is_empty(),
                    "{:?}",
                    config.validate_all()
                );
                for (index, point) in points.iter().enumerate() {
                    let previous = points
                        .get(index.wrapping_sub(1))
                        .map_or(deadzone, |p| p.pull);
                    let next = points.get(index + 1).map_or(full, |p| p.pull);
                    assert!(pull_after(previous) - previous >= 0.10);
                    assert!(point.pull >= pull_after(previous));
                    if index + 1 < points.len() {
                        assert!(next - pull_before(next) >= 0.10);
                        assert!(point.pull <= pull_before(next));
                    }
                }
            }
            assert!(points.len() <= 5);
        }
    }
}
