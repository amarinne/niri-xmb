//! Verb and mouse twins for the interior trigger points.
use super::*;
use crate::focus::{self, FieldKind};
use crate::verbs::Verb;

fn delete_id() -> egui::Id {
    egui::Id::new("curve-point-delete")
}

fn selected_point_id(consumer: Consumer) -> egui::Id {
    egui::Id::new(("curve-selected-point", consumer.label()))
}

#[derive(Clone)]
struct DeletePoint {
    consumer: Consumer,
    index: usize,
    confirm: bool,
    return_to: Option<egui::Id>,
    ui_epoch: u64,
    last_frame: u64,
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
    /// Selected point index for `consumer`, stored per consumer so Pointer and
    /// Scroll curves never clobber each other when Sync is off.
    pub(super) fn selected_point_for(
        &self,
        ctx: &egui::Context,
        consumer: Consumer,
        len: usize,
    ) -> Option<usize> {
        if len == 0 {
            return None;
        }
        if let Some((owner, index)) = self.selected_point
            && owner == consumer
            && index < len
        {
            return Some(index);
        }
        let saved = ctx
            .data(|data| data.get_temp::<(u64, usize)>(selected_point_id(consumer)))
            .filter(|(epoch, _)| *epoch == self.ui_epoch)
            .map(|(_, index)| index);
        Some(saved.unwrap_or(0).min(len - 1))
    }

    pub(super) fn set_selected_point(
        &mut self,
        ctx: &egui::Context,
        consumer: Consumer,
        index: Option<usize>,
    ) {
        if let Some(index) = index {
            self.selected_point = Some((consumer, index));
            ctx.data_mut(|data| {
                data.insert_temp(selected_point_id(consumer), (self.ui_epoch, index))
            });
        } else {
            if self
                .selected_point
                .is_some_and(|(owner, _)| owner == consumer)
            {
                self.selected_point = None;
            }
            ctx.data_mut(|data| data.remove_temp::<(u64, usize)>(selected_point_id(consumer)));
        }
    }

    pub(crate) fn clear_curve_delete(&self, ctx: &egui::Context) {
        ctx.data_mut(|data| data.remove::<DeletePoint>(delete_id()));
    }

    pub(super) fn open_curve_delete(
        &mut self,
        ctx: &egui::Context,
        consumer: Consumer,
        index: usize,
    ) {
        let last_frame = ctx.cumulative_frame_nr();
        let return_to = self.focus.current().map(|node| node.id);
        let ui_epoch = self.ui_epoch;
        ctx.data_mut(|data| {
            data.insert_temp(
                delete_id(),
                DeletePoint {
                    consumer,
                    index,
                    confirm: false,
                    return_to,
                    ui_epoch,
                    last_frame,
                },
            )
        });
    }

    fn curve_delete_is_visible(&self, ctx: &egui::Context, pending: &DeletePoint) -> bool {
        if pending.ui_epoch != self.ui_epoch {
            return false;
        }
        if self.section != crate::Section::Controller
            || self.controller_tab != crate::controller::ControllerTab::Analog
        {
            return false;
        }
        if ctx.cumulative_frame_nr().saturating_sub(pending.last_frame) > 1 {
            return false;
        }
        let card_keys = match pending.consumer {
            Consumer::Pointer => ["pointer-pull-curve", "Pointer-pull-curve"],
            Consumer::Scroll => ["Scroll-pull-curve", "scroll-pull-curve"],
        };
        if card_keys
            .iter()
            .any(|key| self.collapsed.get(*key).copied().unwrap_or(false))
        {
            return false;
        }
        pending.index < self.trigger_points(pending.consumer).len()
    }

    /// The dialog owns directions and confirm; close always cancels.
    pub(crate) fn curve_delete_verb(&mut self, ctx: &egui::Context, verb: Verb) -> bool {
        let pending = ctx.data_mut(|data| data.get_temp::<DeletePoint>(delete_id()));
        let Some(mut pending) = pending else {
            return false;
        };
        if !self.curve_delete_is_visible(ctx, &pending) {
            ctx.data_mut(|data| data.remove::<DeletePoint>(delete_id()));
            return false;
        }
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
                    let next = (!points.is_empty())
                        .then_some(pending.index.min(points.len().saturating_sub(1)));
                    self.set_selected_point(ctx, pending.consumer, next);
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
        let selected = self.selected_point_for(ui.ctx(), consumer, points.len());
        if let Some(index) = selected {
            ui.ctx().data_mut(|data| {
                data.insert_temp(selected_point_id(consumer), (self.ui_epoch, index))
            });
        }
        crate::widgets::field_row_path(ui, Some("ui.curve.point"), "Point", |ui| {
            let salt = ("curve-point", consumer.label());
            let delta = combo_arrow_step(ui, salt);
            let mut pick = None;
            if delta != 0 && !points.is_empty() {
                let current = selected.unwrap_or(0);
                pick = Some((current as i32 + delta).rem_euclid(points.len() as i32) as usize);
            }
            let response = egui::ComboBox::from_id_salt(salt)
                .selected_text(match selected {
                    Some(index) => format!("Point {}", index + 1),
                    None => "None".to_string(),
                })
                .show_ui(ui, |ui| {
                    if points.is_empty() {
                        ui.label(RichText::new("No points").color(TEXT_DIM));
                    }
                    for index in 0..points.len() {
                        if ui
                            .selectable_label(
                                selected == Some(index),
                                format!("Point {}", index + 1),
                            )
                            .clicked()
                        {
                            pick = Some(index);
                        }
                    }
                });
            self.note_content(&response.response);
            if let Some(index) = pick {
                self.set_selected_point(ui.ctx(), consumer, Some(index));
            }
            false
        });
    }

    pub(crate) fn point_inspector(&mut self, ui: &mut Ui, consumer: Consumer) {
        self.curve_point_selector(ui, consumer);
        let points = self.trigger_points(consumer);
        let Some(index) = self.selected_point_for(ui.ctx(), consumer, points.len()) else {
            return;
        };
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
        let Some(mut pending) = ui
            .ctx()
            .data_mut(|data| data.get_temp::<DeletePoint>(delete_id()))
        else {
            return;
        };
        if pending.consumer != consumer {
            return;
        }
        if pending.ui_epoch != self.ui_epoch {
            ui.ctx()
                .data_mut(|data| data.remove::<DeletePoint>(delete_id()));
            return;
        }
        pending.last_frame = ui.ctx().cumulative_frame_nr();
        ui.ctx()
            .data_mut(|data| data.insert_temp(delete_id(), pending.clone()));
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
                config.gamepad.navi.pointer.full_pull = full;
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

    #[test]
    fn selected_point_is_tracked_per_consumer_and_hidden_delete_dialog_does_not_hijack_verbs() {
        let config = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config/niri-xmb.toml.example"
        ));
        let mut harness = egui_kittest::Harness::builder()
            .with_size([1200.0, 900.0])
            .build_eframe(|cc| StudioApp::new(cc, config, crate::journey::daemon_binary()));
        harness.step();
        let ctx = egui::Context::default();
        let app = harness.state_mut();
        app.model["gamepad"]["enabled"] = serde_json::json!(true);
        app.section = crate::Section::Controller;
        app.controller_tab = crate::controller::ControllerTab::Analog;
        app.set_trigger_points(
            Consumer::Pointer,
            &[
                CurvePoint {
                    pull: 0.30,
                    output: 0.25,
                },
                CurvePoint {
                    pull: 0.60,
                    output: 0.75,
                },
            ],
        );
        app.set_trigger_points(
            Consumer::Scroll,
            &[
                CurvePoint {
                    pull: 0.35,
                    output: 0.30,
                },
                CurvePoint {
                    pull: 0.65,
                    output: 0.80,
                },
            ],
        );

        // Select Point 2 on Pointer, then render Scroll's selector: Pointer must keep Point 2.
        app.set_selected_point(&ctx, Consumer::Pointer, Some(1));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.curve_point_selector(ui, Consumer::Pointer);
                app.curve_point_selector(ui, Consumer::Scroll);
            });
        });
        assert_eq!(app.selected_point_for(&ctx, Consumer::Pointer, 2), Some(1));
        assert_eq!(app.selected_point_for(&ctx, Consumer::Scroll, 2), Some(0));

        // Open delete modal for Pointer, then switch tabs: verb must NOT be intercepted
        // and must NOT delete the point.
        app.open_curve_delete(&ctx, Consumer::Pointer, 0);
        app.select_controller_tab(crate::controller::ControllerTab::Bindings);
        assert!(!app.curve_delete_verb(&ctx, Verb::Right));
        assert!(!app.curve_delete_verb(&ctx, Verb::Confirm));
        assert_eq!(app.trigger_points(Consumer::Pointer).len(), 2);

        // Open delete modal on Analog, then collapse the card: verb must NOT be intercepted.
        app.select_controller_tab(crate::controller::ControllerTab::Analog);
        app.open_curve_delete(&ctx, Consumer::Pointer, 0);
        app.collapsed.insert("pointer-pull-curve".to_string(), true);
        assert!(!app.curve_delete_verb(&ctx, Verb::Confirm));
        assert_eq!(app.trigger_points(Consumer::Pointer).len(), 2);
    }
}
