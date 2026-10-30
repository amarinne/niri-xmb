//! Pointer/scroll pods, acceleration settings and response graphs.

use super::AnalogView;
use super::hotspots::navi_map_for_context;
use crate::curves::{axis_shape, decel_multiplier, pedal_pull, shape_path, trigger_axis_label};
use crate::live::GamepadLiveView;
use crate::model::{
    ConflictSeverity, Consumer, ConsumerSource, DirectionBind, apply_consumer_source, binding_path,
    consumer_conflicts, consumer_source, cross_map_direction_binds, direction_binds,
    direction_replacements, get_path, reset_consumer as reset_consumer_model, set_json_path,
};
use crate::widgets::{conflict_banner, field_row_path, paint_invalid_border, source_selector};
use crate::{
    ACCENT, BORDER, CARD, FIELD_BG, OK, SourcePrompt, StudioApp, TEXT, TEXT_DIM, TEXT_MUTED, WARN,
    draw_cursor_icon, draw_scroll_wheel_icon, tt,
};
use eframe::egui;
use egui::{
    Align, Align2, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};
use serde_json::Value;

/// Rects of the decel and accel input rows, the targets of a trigger's link.
#[derive(Default)]
struct PedalRows {
    decel: Option<Rect>,
    accel: Option<Rect>,
}

/// Picker option for a consumer source; stick options carry the stick value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum SourceChoice {
    Stick(&'static str),
    Dpad,
}

impl SourceChoice {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Stick("left") => "Left Stick",
            Self::Stick(_) => "Right Stick",
            Self::Dpad => "D-pad",
        }
    }
}

/// Sections inside a Pointer or Scroll card that need the consumer enabled.
/// A disabled card collapses to its header: icon, title, and enable switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConsumerSections {
    source: bool,
    tuning: bool,
}

fn consumer_sections(enabled: bool) -> ConsumerSections {
    ConsumerSections {
        source: enabled,
        tuning: enabled,
    }
}

impl StudioApp {
    /// Map the source selector edits: always the Navi base map. The XMB map
    /// holds popup actions only, so a source change is never written there.
    fn active_navi_map(&self) -> Option<String> {
        navi_map_for_context("base")
    }

    fn source_choice(&self, consumer: Consumer) -> SourceChoice {
        match consumer_source(&self.model, consumer) {
            ConsumerSource::Dpad => SourceChoice::Dpad,
            // Legacy `auto` configs show as their stick; the conflict border
            // flags it when digital binds are still live.
            ConsumerSource::Auto | ConsumerSource::Stick => {
                let stick = get_path(&self.model, consumer.stick_path())
                    .and_then(Value::as_str)
                    .unwrap_or("left");
                if stick == "right" {
                    SourceChoice::Stick("right")
                } else {
                    SourceChoice::Stick("left")
                }
            }
        }
    }

    fn source_choice_at(index: usize) -> SourceChoice {
        match index {
            0 => SourceChoice::Stick("left"),
            1 => SourceChoice::Stick("right"),
            _ => SourceChoice::Dpad,
        }
    }

    fn source_choice_index(choice: SourceChoice) -> usize {
        match choice {
            SourceChoice::Stick("left") => 0,
            SourceChoice::Stick(_) => 1,
            SourceChoice::Dpad => 2,
        }
    }

    /// Start a source change. Writes that only touch this consumer's own
    /// direction binds happen immediately (one model mutation = one undo
    /// step); anything that overwrites unrelated actions or touches another
    /// Navi map waits for an explicit Replace/Remove confirmation.
    fn choose_source(&mut self, consumer: Consumer, choice: SourceChoice) {
        let (source, stick) = match choice {
            SourceChoice::Stick(stick) => (ConsumerSource::Stick, Some(stick)),
            SourceChoice::Dpad => (ConsumerSource::Dpad, None),
        };
        let Some(map_path) = self.active_navi_map() else {
            return;
        };
        let (replacements, cross) = match source {
            ConsumerSource::Dpad => (
                direction_replacements(&self.model, &map_path, consumer),
                Vec::new(),
            ),
            ConsumerSource::Stick => {
                // Standard D-pad codes are the consumer's own contract and
                // clear silently; a direction action on any other code is a
                // custom mapping that needs an explicit Replace.
                let custom = direction_binds(&self.model, &map_path, consumer)
                    .into_iter()
                    .filter(|bind| {
                        !consumer
                            .directions()
                            .iter()
                            .any(|(code, _)| *code == bind.code)
                    })
                    .collect::<Vec<_>>();
                (
                    custom,
                    cross_map_direction_binds(&self.model, consumer, &map_path),
                )
            }
            ConsumerSource::Auto => (Vec::new(), Vec::new()),
        };
        if replacements.is_empty() && cross.is_empty() {
            self.apply_source(consumer, source, stick, &map_path, false);
        } else {
            self.source_prompt = Some(SourcePrompt {
                consumer,
                source,
                stick,
                map_path,
                replacements,
                cross,
            });
        }
    }

    fn apply_source(
        &mut self,
        consumer: Consumer,
        source: ConsumerSource,
        stick: Option<&'static str>,
        map_path: &str,
        remove_cross: bool,
    ) {
        apply_consumer_source(
            &mut self.model,
            consumer,
            source,
            stick,
            Some(map_path),
            remove_cross,
        );
        if let Some(stick) = stick {
            self.select_stick(stick);
        }
        if source == ConsumerSource::Dpad {
            self.selected = "D-pad up";
        }
    }

    fn commit_source_prompt(&mut self, remove_cross: bool) {
        if let Some(prompt) = self.source_prompt.take() {
            self.apply_source(
                prompt.consumer,
                prompt.source,
                prompt.stick,
                &prompt.map_path,
                remove_cross,
            );
        }
    }

    fn map_label(path: &str) -> String {
        if path == "gamepad.navi.bindings" {
            "Navi base".to_string()
        } else if let Some(name) = path
            .strip_prefix("gamepad.navi.layers.")
            .and_then(|rest| rest.strip_suffix(".bindings"))
        {
            format!("Layer {name}")
        } else {
            path.to_string()
        }
    }

    fn conflict_keys(binds: &[DirectionBind]) -> Vec<String> {
        binds
            .iter()
            .map(|bind| format!("{}.{}", bind.map_path, bind.code))
            .collect()
    }

    /// Confirmation banner for a pending source change. Returns true when it
    /// drew anything.
    fn source_prompt_ui(&mut self, ui: &mut Ui) -> bool {
        let Some(prompt) = self.source_prompt.clone() else {
            return false;
        };
        let map = Self::map_label(&prompt.map_path);
        let has_replacements = !prompt.replacements.is_empty();
        let binds = prompt
            .replacements
            .iter()
            .chain(prompt.cross.iter())
            .cloned()
            .collect::<Vec<_>>();
        let (title, details, actions): (String, String, &[&str]) = if has_replacements {
            (
                format!(
                    "Replace {} binding{} in {map}?",
                    binds.len(),
                    if binds.len() == 1 { "" } else { "s" }
                ),
                format!(
                    "Choosing {} rewrites or removes these codes so the old actions no longer run.",
                    prompt.source.label()
                ),
                &["Replace", "Cancel"],
            )
        } else {
            (
                format!(
                    "{} also drives {} in {} other map{}",
                    prompt.consumer.label(),
                    prompt.consumer.label().to_lowercase(),
                    prompt.cross.len(),
                    if prompt.cross.len() == 1 { "" } else { "s" }
                ),
                "Choosing a stick leaves these layer binds inert unless they are removed now."
                    .to_string(),
                &["Remove them", "Keep them", "Cancel"],
            )
        };
        let keys = Self::conflict_keys(&binds);
        match conflict_banner(ui, &title, &details, &keys, actions) {
            Some(0) => self.commit_source_prompt(true),
            Some(1) if !has_replacements => self.commit_source_prompt(false),
            Some(1) | Some(2) => self.source_prompt = None,
            _ => {}
        }
        true
    }

    /// Hover text for the conflicts that draw a red border on `ids`.
    fn conflict_hint(&self, consumer: Consumer, ids: &[&str]) -> Option<String> {
        let map_path = self.active_navi_map()?;
        let hints = consumer_conflicts(&self.model, consumer, &map_path)
            .into_iter()
            .filter(|conflict| {
                conflict.severity != ConflictSeverity::Info && ids.contains(&conflict.id)
            })
            .map(|conflict| conflict.summary)
            .collect::<Vec<_>>();
        (!hints.is_empty()).then(|| hints.join("\n"))
    }

    /// Red-border `add`'s row when `hint` is set; the hint is the hover text.
    fn conflict_marked(ui: &mut Ui, hint: Option<String>, add: impl FnOnce(&mut Ui)) {
        let response = ui.scope(add).response;
        if let Some(hint) = hint {
            paint_invalid_border(ui, response.rect, true);
            response.on_hover_text(hint);
        }
    }

    fn consumer_is_active(&self, consumer: Consumer) -> bool {
        let enabled_path = if consumer == Consumer::Pointer {
            "gamepad.navi.pointer.enabled"
        } else {
            "gamepad.navi.pointer.scroll_enabled"
        };
        if !get_path(&self.model, enabled_path)
            .and_then(Value::as_bool)
            .unwrap_or(true)
        {
            return false;
        }
        let map_path = binding_path("base");
        let action = self.selected_code().and_then(|code| {
            get_path(&self.model, &map_path)
                .and_then(Value::as_object)
                .and_then(|map| map.get(code))
                .and_then(Value::as_str)
        });
        let source = consumer_source(&self.model, consumer);
        match consumer {
            Consumer::Pointer => {
                if matches!(
                    action,
                    Some(
                        "pointer.left"
                            | "pointer.right"
                            | "pointer.middle"
                            | "pointer.back"
                            | "pointer.forward"
                            | "pointer.move-up"
                            | "pointer.move-down"
                            | "pointer.move-left"
                            | "pointer.move-right"
                    )
                ) {
                    return true;
                }
                source != ConsumerSource::Dpad
                    && get_path(&self.model, consumer.stick_path())
                        .and_then(Value::as_str)
                        .is_some_and(|stick| {
                            (stick == "left" && self.is_left_stick_selected())
                                || (stick == "right" && self.is_right_stick_selected())
                        })
            }
            Consumer::Scroll => {
                if matches!(
                    action,
                    Some(
                        "pointer.scroll-up"
                            | "pointer.scroll-down"
                            | "pointer.scroll-left"
                            | "pointer.scroll-right"
                    )
                ) {
                    return true;
                }
                source != ConsumerSource::Dpad
                    && get_path(&self.model, consumer.stick_path())
                        .and_then(Value::as_str)
                        .is_some_and(|stick| {
                            (stick == "left" && self.is_left_stick_selected())
                                || (stick == "right" && self.is_right_stick_selected())
                        })
            }
        }
    }

    /// Analog tab: the two stick consumers as cards (source, stick, speed,
    /// invert: nothing Sync can merge), then one Response panel below them
    /// that switches between the stick curves and the pedals that scale them.
    /// Sync makes scroll follow the pointer's deadzone, curve and pedal
    /// multipliers, so those are edited once in the panel.
    pub(super) fn analog_tab(&mut self, ui: &mut Ui, view: &GamepadLiveView) -> Option<Rect> {
        let synced = self.sync_row(ui);
        if self.source_prompt_ui(ui) {
            ui.add_space(4.0);
        }
        let mut target = None;
        if ui.available_width() >= 520.0 {
            ui.columns(2, |cols| {
                let pointer = self.consumer_card(&mut cols[0], Consumer::Pointer);
                let scroll = self.consumer_card(&mut cols[1], Consumer::Scroll);
                target = pointer.or(scroll);
            });
        } else {
            let pointer = self.consumer_card(ui, Consumer::Pointer);
            ui.add_space(6.0);
            let scroll = self.consumer_card(ui, Consumer::Scroll);
            target = pointer.or(scroll);
        }
        ui.add_space(8.0);
        let pedals = consumer_frame(false)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.response_panel(ui, view, synced)
            })
            .inner;
        self.keep_synced(synced);
        // A clicked trigger links to its pedal input row; a stick to its card.
        if matches!(self.selected, "LT" | "RT" | "L2" | "R2") {
            pedals.or(target)
        } else {
            target
        }
    }

    /// The input row a selected trigger reads: the pedal set to that
    /// trigger's axis. `None` when no pedal uses it.
    fn trigger_link_target(&self, rows: &PedalRows) -> Option<Rect> {
        let axis = match self.selected {
            "LT" | "L2" => "ABS_Z",
            "RT" | "R2" => "ABS_RZ",
            _ => return None,
        };
        if self.trigger_axis("decel_axis") == axis {
            rows.decel
        } else if self.trigger_axis("accel_axis") == axis {
            rows.accel
        } else {
            None
        }
    }

    /// Switch between the stick response and the acceleration settings.
    /// Returns the rect a selected trigger links to while acceleration is
    /// shown: its input row, or the switcher when no pedal reads it.
    fn response_panel(
        &mut self,
        ui: &mut Ui,
        view: &GamepadLiveView,
        synced: bool,
    ) -> Option<Rect> {
        let switcher = ui
            .horizontal(|ui| {
                ui.label(RichText::new("Response").size(12.5).strong());
                ui.add_space(8.0);
                ui.selectable_value(&mut self.analog_view, AnalogView::Stick, "Stick response");
                ui.selectable_value(
                    &mut self.analog_view,
                    AnalogView::Acceleration,
                    "Acceleration",
                );
            })
            .response
            .rect;
        ui.add_space(6.0);
        match self.analog_view {
            AnalogView::Stick => {
                self.stick_response(ui, view, synced);
                None
            }
            AnalogView::Acceleration => {
                let rows = self.acceleration_section(ui, view, synced);
                Some(self.trigger_link_target(&rows).unwrap_or(switcher))
            }
        }
    }

    /// Stick graphs: one per consumer, because each reads its own stick. With
    /// Sync on, deadzone and curve are edited once under both graphs.
    fn stick_response(&mut self, ui: &mut Ui, view: &GamepadLiveView, synced: bool) {
        self.columns_or_stack(ui, |app, ui, column| {
            let consumer = [Consumer::Pointer, Consumer::Scroll][column];
            consumer_label(ui, consumer);
            app.response_graph(ui, consumer, view);
            if !synced {
                let (deadzone, curve, curve_min, curve_max) = match consumer {
                    Consumer::Pointer => (
                        "gamepad.navi.pointer.deadzone",
                        "gamepad.navi.pointer.curve",
                        0.25,
                        3.0,
                    ),
                    Consumer::Scroll => (
                        "gamepad.navi.pointer.scroll_deadzone",
                        "gamepad.navi.pointer.scroll_curve",
                        0.05,
                        5.0,
                    ),
                };
                app.f32_field(ui, deadzone, "Deadzone", 0.0, 1.0, 0.01);
                app.f32_field(ui, curve, "Curve", curve_min, curve_max, 0.05);
            }
        });
        if synced {
            ui.add_space(6.0);
            self.shared_stick_response(ui);
        }
    }

    /// Sync is view state inferred from the config: on when scroll already
    /// matches the pointer. Turning it on copies the pointer's values.
    fn sync_row(&mut self, ui: &mut Ui) -> bool {
        let sync_id = egui::Id::new(("analog-sync", self.sha256.clone()));
        let mut synced = ui
            .data(|data| data.get_temp::<bool>(sync_id))
            .unwrap_or_else(|| responses_match(&self.model));
        let toggle = ui
            .checkbox(&mut synced, "Sync pointer and scroll")
            .on_hover_text(
                "Scroll uses the pointer's deadzone, curve and pedal multipliers. \
                 Source, stick, speed and invert stay separate.",
            );
        if toggle.changed() && synced {
            copy_pointer_response_to_scroll(&mut self.model);
        }
        ui.data_mut(|data| data.insert_temp(sync_id, synced));
        ui.add_space(6.0);
        synced
    }

    fn keep_synced(&mut self, synced: bool) {
        if synced && !responses_match(&self.model) {
            copy_pointer_response_to_scroll(&mut self.model);
        }
    }

    /// The one Deadzone/Curve pair both consumers follow while Sync is on.
    fn shared_stick_response(&mut self, ui: &mut Ui) {
        self.columns_or_stack(ui, |app, ui, column| {
            if column == 0 {
                app.f32_field(
                    ui,
                    "gamepad.navi.pointer.deadzone",
                    "Deadzone",
                    0.0,
                    1.0,
                    0.01,
                );
            } else {
                app.f32_field(ui, "gamepad.navi.pointer.curve", "Curve", 0.25, 3.0, 0.05);
            }
        });
    }

    fn consumer_card(&mut self, ui: &mut Ui, consumer: Consumer) -> Option<Rect> {
        let is_pointer = consumer == Consumer::Pointer;
        let active = self.consumer_is_active(consumer);
        // The consumer's own colour, matching the same icon elsewhere; the
        // frame border shows which card is active.
        let icon_color = if is_pointer { ACCENT } else { OK };
        let mut target = None;
        let enabled_path = if is_pointer {
            "gamepad.navi.pointer.enabled"
        } else {
            "gamepad.navi.pointer.scroll_enabled"
        };
        let mut enabled = get_path(&self.model, enabled_path)
            .and_then(Value::as_bool)
            .unwrap_or(true);
        consumer_frame(active).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                if is_pointer {
                    draw_cursor_icon(ui.painter(), icon_rect, icon_color);
                } else {
                    draw_scroll_wheel_icon(ui.painter(), icon_rect, icon_color);
                }
                ui.add_space(2.0);
                let title = ui.label(
                    RichText::new(if is_pointer {
                        "Pointer"
                    } else {
                        "Scroll Wheel"
                    })
                    .size(12.5)
                    .strong(),
                );
                tt(
                    title,
                    if is_pointer {
                        "ui.card.pointer"
                    } else {
                        "ui.card.scroll"
                    },
                );
                if ui.checkbox(&mut enabled, "").changed() {
                    set_json_path(&mut self.model, enabled_path, Value::Bool(enabled));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if enabled {
                        let reset = ui.small_button("↺").on_hover_text(format!(
                            "Restore {} defaults, keeping the chosen source",
                            consumer.label().to_lowercase()
                        ));
                        let clicked = reset.clicked();
                        tt(reset, "ui.action.reset_consumer");
                        if clicked {
                            reset_consumer_model(&mut self.model, consumer);
                            self.source_prompt = None;
                        }
                    }
                });
            });

            ui.add_space(2.0);
            let sections = consumer_sections(enabled);
            if sections.source {
                let choice = self.source_choice(consumer);
                ui.horizontal(|ui| {
                    let options = ["Left Stick", "Right Stick", "D-pad"];
                    let hint = self.conflict_hint(consumer, &["C1", "C2", "C3", "C4"]);
                    let mut response = None;
                    Self::conflict_marked(ui, hint, |ui| {
                        response = source_selector(
                            ui,
                            if is_pointer {
                                "pointer-source-dropdown"
                            } else {
                                "scroll-source-dropdown"
                            },
                            choice.label(),
                            &options,
                            Self::source_choice_index(choice),
                            true,
                        );
                    });
                    if active {
                        target = Some(ui.min_rect());
                    }
                    if let Some(index) = response {
                        self.choose_source(consumer, Self::source_choice_at(index));
                    }
                });
            }

            if sections.tuning {
                ui.add_space(4.0);
                if is_pointer {
                    self.slider_f32_field(
                        ui,
                        "gamepad.navi.pointer.speed",
                        "Speed",
                        0.0,
                        2400.0,
                        10.0,
                        " px/s",
                    );
                    self.slider_f32_field(
                        ui,
                        "gamepad.navi.pointer.max_step",
                        "Max step",
                        1.0,
                        96.0,
                        1.0,
                        " px",
                    );
                    self.bool_field(ui, "gamepad.navi.pointer.invert_x", "Invert X");
                    self.bool_field(ui, "gamepad.navi.pointer.invert_y", "Invert Y");
                } else {
                    self.slider_f32_field(
                        ui,
                        "gamepad.navi.pointer.scroll_speed",
                        "Full-stick speed",
                        0.0,
                        30.0,
                        1.0,
                        " steps/s",
                    );
                    self.bool_field(ui, "gamepad.navi.pointer.scroll_invert_x", "Invert X");
                    self.bool_field(ui, "gamepad.navi.pointer.scroll_invert_y", "Invert Y");
                }
            }
        });
        target
    }

    /// Acceleration: controls first, graph beside or below them. With Sync
    /// on, one block holds Enabled, both inputs with their multipliers, and
    /// the shared graph. With Sync off, a "Shared" frame holds everything both
    /// consumers read (inputs, SOCD, threshold, pull shape) and each consumer
    /// gets its own frame of Enabled, multipliers and graph.
    fn acceleration_section(
        &mut self,
        ui: &mut Ui,
        view: &GamepadLiveView,
        synced: bool,
    ) -> PedalRows {
        let y_max = self.pedal_y_max();
        let bases = [
            (Consumer::Pointer, "gamepad.navi.pointer.accel"),
            (Consumer::Scroll, "gamepad.navi.pointer.scroll_accel"),
        ];
        let mut rows = PedalRows::default();
        if synced {
            // The pedals are shared hardware, so Sync gives one graph; its
            // multipliers are written to scroll as well.
            let (_, base) = bases[0];
            self.pedal_header(ui, base, None);
            self.columns_or_stack(ui, |app, ui, column| {
                if column == 0 {
                    consumer_frame(false).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        rows.decel = Some(app.pedal_input_row(ui, "decel_axis"));
                        app.pedal_fields(ui, base, 0..1);
                        rows.accel = Some(app.pedal_input_row(ui, "accel_axis"));
                        app.pedal_fields(ui, base, 1..3);
                        app.speed_socd_row(ui);
                        app.layer_threshold_field(ui);
                    });
                } else {
                    app.trigger_presets(ui, Consumer::Pointer);
                    ui.add_space(4.0);
                    app.trigger_graph(ui, Consumer::Pointer, base, y_max, view);
                    app.pull_shape_fields(ui, Consumer::Pointer);
                }
            });
            return rows;
        }
        consumer_frame(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Shared by Pointer and Scroll")
                    .size(11.5)
                    .strong(),
            );
            ui.add_space(2.0);
            self.columns_or_stack(ui, |app, ui, column| {
                if column == 0 {
                    rows.decel = Some(app.pedal_input_row(ui, "decel_axis"));
                    rows.accel = Some(app.pedal_input_row(ui, "accel_axis"));
                } else {
                    app.speed_socd_row(ui);
                    app.layer_threshold_field(ui);
                }
            });
        });
        ui.add_space(6.0);
        self.columns_or_stack(ui, |app, ui, column| {
            let (consumer, base) = bases[column];
            consumer_frame(false).show(ui, |ui| {
                ui.set_width(ui.available_width());
                app.pedal_header(ui, base, Some(consumer));
                app.pedal_fields(ui, base, 0..3);
                ui.add_space(4.0);
                app.trigger_presets(ui, consumer);
                ui.add_space(4.0);
                app.trigger_graph(ui, consumer, base, y_max, view);
                app.pull_shape_fields(ui, consumer);
            });
        });
        rows
    }

    /// Shape errors, the selected point's fields, and the pull deadzone and
    /// power curve of one consumer. Both pedals of that consumer share them.
    fn pull_shape_fields(&mut self, ui: &mut Ui, consumer: Consumer) {
        if let Some(error) = self.trigger_points_error(consumer) {
            ui.colored_label(crate::ERROR, error);
        }
        self.point_inspector(ui, consumer);
        ui.add_space(4.0);
        self.trigger_deadzone_field(ui, consumer);
        self.trigger_full_pull_field(ui, consumer);
        // Shape points replace the power curve; its slider only applies
        // while there are none.
        if self.trigger_points(consumer).is_empty() {
            self.f32_field(
                ui,
                &shape_path(consumer, "curve"),
                "Shape curve",
                0.05,
                5.0,
                0.05,
            );
        }
    }

    fn layer_threshold_field(&mut self, ui: &mut Ui) {
        self.f32_field(
            ui,
            "gamepad.navi.pointer.trigger_threshold",
            "Layer threshold",
            0.0,
            1.0,
            0.01,
        );
    }

    /// Header of one acceleration block: the Enabled tick first, since it
    /// switches the whole block, then whose block it is.
    fn pedal_header(&mut self, ui: &mut Ui, base: &str, consumer: Option<Consumer>) {
        let path = format!("{base}.enabled");
        let mut enabled = get_path(&self.model, &path)
            .and_then(Value::as_bool)
            .unwrap_or(true);
        ui.horizontal(|ui| {
            let mut check = ui.checkbox(&mut enabled, "Enabled");
            if let Some(hover) = crate::i18n::hover_for(Some(&path), "Enabled") {
                check = check.on_hover_text(hover);
            }
            if check.changed() {
                set_json_path(&mut self.model, &path, Value::Bool(enabled));
            }
            ui.add_space(8.0);
            for own in [Consumer::Pointer, Consumer::Scroll] {
                if consumer.is_some_and(|c| c != own) {
                    continue;
                }
                let (icon, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                match own {
                    Consumer::Pointer => draw_cursor_icon(ui.painter(), icon, ACCENT),
                    Consumer::Scroll => draw_scroll_wheel_icon(ui.painter(), icon, OK),
                }
            }
            ui.label(
                RichText::new(consumer.map_or("Pointer and Scroll", Consumer::label))
                    .size(11.5)
                    .strong(),
            );
        });
        ui.add_space(4.0);
    }

    /// Decel or accel input picker. The two analog triggers come first, then
    /// every controller button, which the daemon reads as a binary 0/1 pedal.
    /// The other pedal's input is disabled so the pair cannot collide.
    fn pedal_input_combo(&mut self, ui: &mut Ui, key: &str) -> Rect {
        let path = format!("gamepad.navi.pointer.{key}");
        let other_key = if key == "decel_axis" {
            "accel_axis"
        } else {
            "decel_axis"
        };
        let other = self.trigger_axis(other_key);
        let current = self.trigger_axis(key);
        let mut value = current.clone();
        let combo = egui::ComboBox::from_id_salt(&path)
            .width(120.0)
            .selected_text(trigger_axis_label(&current))
            .show_ui(ui, |ui| {
                let analog = [("ABS_Z", "LT (analog)"), ("ABS_RZ", "RT (analog)")];
                let buttons = crate::bindings::BUTTONS
                    .iter()
                    .map(|(code, label)| (*code, *label));
                for (code, label) in analog.into_iter().chain(buttons) {
                    ui.add_enabled_ui(code != other, |ui| {
                        ui.selectable_value(&mut value, code.to_string(), label);
                    });
                }
            });
        if value != current {
            set_json_path(&mut self.model, &path, Value::String(value));
        }
        combo.response.rect
    }

    /// One input row: a gauge in the colour of its line on the graph, then
    /// the label and picker. Returns the row's rect, the target of a trigger's link.
    fn pedal_input_row(&mut self, ui: &mut Ui, key: &str) -> Rect {
        let path = format!("gamepad.navi.pointer.{key}");
        let (label, color, accel) = if key == "decel_axis" {
            ("Decel input", WARN, false)
        } else {
            ("Accel input", OK, true)
        };
        let start = ui.cursor().min;
        let mut combo = Rect::NOTHING;
        field_row_path(ui, Some(&path), label, |ui| {
            combo = self.pedal_input_combo(ui, key);
            false
        });
        // The gauge sits in the label column's free left edge, so it reads
        // as the line's key before the label.
        let icon = Rect::from_center_size(
            Pos2::new(start.x + 14.0, combo.center().y),
            Vec2::new(20.0, 16.0),
        );
        draw_gauge_icon(ui.painter(), icon, color, accel);
        self.show_field_error(ui, &path);
        Rect::from_min_max(Pos2::new(start.x, combo.top()), combo.right_bottom())
    }

    fn speed_socd_row(&mut self, ui: &mut Ui) {
        self.combo_field(
            ui,
            "gamepad.navi.pointer.speed_socd",
            "Speed SOCD",
            &[
                "last",
                "first",
                "cancel",
                "multiply",
                "prio_decel",
                "prio_accel",
            ],
        );
    }

    /// Full decel, Full accel and Smoothing rows of one pedal block, limited
    /// to `rows`. The sliders cover the everyday range; the typed value may
    /// go to the daemon limits (decel 0 to 1, accel 1–100). A decel of 0 is
    /// a full stop at full pull.
    fn pedal_fields(&mut self, ui: &mut Ui, base: &str, rows: std::ops::Range<usize>) {
        for row in rows {
            match row {
                0 => self.slider_f32_field(
                    ui,
                    &format!("{base}.decel_floor"),
                    "Full decel",
                    0.0,
                    1.0,
                    0.01,
                    " ×",
                ),
                1 => self.slider_f32_field(
                    ui,
                    &format!("{base}.boost_cap"),
                    "Full accel",
                    1.0,
                    10.0,
                    0.05,
                    " ×",
                ),
                _ => self.slider_f32_field(
                    ui,
                    &format!("{base}.smoothing_ms"),
                    "Smoothing",
                    0.0,
                    500.0,
                    1.0,
                    " ms",
                ),
            }
        }
    }

    /// Two side-by-side columns, or one stacked column when the card is too
    /// narrow for two label + slider rows.
    fn columns_or_stack(&mut self, ui: &mut Ui, mut add: impl FnMut(&mut Self, &mut Ui, usize)) {
        if ui.available_width() >= 520.0 {
            ui.columns(2, |cols| {
                for (column, ui) in cols.iter_mut().enumerate() {
                    add(self, ui, column);
                }
            });
        } else {
            add(self, ui, 0);
            add(self, ui, 1);
        }
    }

    /// Speed in the daemon's own unit (pointer px/s, scroll steps/s) at the
    /// live stick deflection, before trigger modulation.
    fn consumer_base_rate(&self, consumer: Consumer, view: &GamepadLiveView) -> f32 {
        let pointer = "gamepad.navi.pointer";
        let read = |key: &str, default: f32| {
            get_path(&self.model, &format!("{pointer}.{key}"))
                .and_then(Value::as_f64)
                .map_or(default, |value| value as f32)
        };
        let (deadzone, curve, speed) = match consumer {
            Consumer::Pointer => (
                read("deadzone", 0.15),
                read("curve", 1.6),
                read("speed", 1200.0),
            ),
            Consumer::Scroll => (
                read("scroll_deadzone", 0.2),
                read("scroll_curve", 1.0),
                read("scroll_speed", 6.0),
            ),
        };
        speed
            * axis_shape(
                consumer_stick_input(&self.model, consumer, view),
                deadzone,
                curve,
            )
    }

    pub(super) fn speed_meter(&mut self, ui: &mut Ui, view: &GamepadLiveView) {
        let pointer = "gamepad.navi.pointer";
        let decel_axis = self.trigger_axis("decel_axis");
        let accel_axis = self.trigger_axis("accel_axis");
        let lt = pedal_pull(view, &decel_axis);
        let rt = pedal_pull(view, &accel_axis);
        let (lt_shape, rt_shape) = self.pedal_shapes(Consumer::Pointer, lt, rt);
        let bar_width = (ui.available_width() - 160.0).clamp(60.0, 260.0);

        egui::Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(5.0)
            .inner_margin(egui::Margin::same(7))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("trigger-meter")
                    .num_columns(3)
                    .spacing(Vec2::new(8.0, 4.0))
                    .show(ui, |ui| {
                        Self::meter_row(
                            ui,
                            trigger_axis_label(&decel_axis),
                            lt,
                            lt_shape,
                            bar_width,
                            WARN,
                        );
                        Self::meter_row(
                            ui,
                            trigger_axis_label(&accel_axis),
                            rt,
                            rt_shape,
                            bar_width,
                            OK,
                        );
                    });
                ui.add_space(4.0);
                egui::Grid::new("rate-meter")
                    .num_columns(5)
                    .spacing(Vec2::new(8.0, 4.0))
                    .show(ui, |ui| {
                        for consumer in Consumer::ALL {
                            let accel = match consumer {
                                Consumer::Pointer => format!("{pointer}.accel"),
                                Consumer::Scroll => format!("{pointer}.scroll_accel"),
                            };
                            let read = |key: &str, default: f32| {
                                get_path(&self.model, &format!("{accel}.{key}"))
                                    .and_then(Value::as_f64)
                                    .map_or(default, |value| value as f32)
                            };
                            let enabled = get_path(&self.model, &format!("{accel}.enabled"))
                                .and_then(Value::as_bool)
                                .unwrap_or(true);
                            let (lt_shape, rt_shape) = self.pedal_shapes(consumer, lt, rt);
                            let net = if enabled {
                                decel_multiplier(read("decel_floor", 0.3), lt_shape)
                                    * read("boost_cap", 2.5).powf(rt_shape)
                            } else {
                                1.0
                            };
                            let base = self.consumer_base_rate(consumer, view);
                            let (precision, unit) = match consumer {
                                Consumer::Pointer => (0, "px/s"),
                                Consumer::Scroll => (1, "steps/s"),
                            };
                            let (icon, _) =
                                ui.allocate_exact_size(Vec2::new(13.0, 13.0), Sense::hover());
                            match consumer {
                                Consumer::Pointer => draw_cursor_icon(ui.painter(), icon, ACCENT),
                                Consumer::Scroll => {
                                    draw_scroll_wheel_icon(ui.painter(), icon, OK);
                                }
                            }
                            let value = |ui: &mut Ui, rate: f32, color: Color32| {
                                ui.label(
                                    RichText::new(format!("{rate:>7.precision$} {unit:<7}"))
                                        .monospace()
                                        .size(10.0)
                                        .color(color),
                                );
                            };
                            value(ui, base, TEXT_MUTED);
                            ui.label(RichText::new("→").size(10.0).color(TEXT_DIM));
                            let changed = (net - 1.0).abs() > 0.01;
                            value(ui, base * net, if changed { ACCENT } else { TEXT });
                            ui.label(
                                RichText::new(format!("×{net:.2}"))
                                    .monospace()
                                    .size(10.0)
                                    .color(if changed { ACCENT } else { TEXT_DIM }),
                            );
                            ui.end_row();
                        }
                    });
            });
    }

    /// One trigger row: label, pull bar, then pull → shaped percentages in
    /// fixed-width columns so rows line up.
    fn meter_row(ui: &mut Ui, label: &str, pull: f32, shape: f32, width: f32, color: Color32) {
        ui.label(RichText::new(label).size(10.0).strong().color(TEXT_MUTED));
        let (bar, _) = ui.allocate_exact_size(Vec2::new(width, 7.0), Sense::hover());
        ui.painter().rect_filled(bar, 3.0, FIELD_BG);
        let filled = Rect::from_min_size(
            bar.min,
            Vec2::new(bar.width() * pull.clamp(0.0, 1.0), bar.height()),
        );
        ui.painter().rect_filled(filled, 3.0, color);
        ui.label(
            RichText::new(format!("{:>3.0}% → {:>3.0}%", pull * 100.0, shape * 100.0))
                .monospace()
                .size(9.5)
                .color(TEXT_DIM),
        );
        ui.end_row();
    }

    fn response_graph(&self, ui: &mut Ui, consumer: Consumer, view: &GamepadLiveView) {
        let pointer = "gamepad.navi.pointer";
        let (deadzone, curve, speed, icon_pointer) = match consumer {
            Consumer::Pointer => (
                get_path(&self.model, &format!("{pointer}.deadzone"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.15) as f32,
                get_path(&self.model, &format!("{pointer}.curve"))
                    .and_then(Value::as_f64)
                    .unwrap_or(1.6) as f32,
                get_path(&self.model, &format!("{pointer}.speed"))
                    .and_then(Value::as_f64)
                    .unwrap_or(1200.0) as f32,
                true,
            ),
            Consumer::Scroll => (
                get_path(&self.model, &format!("{pointer}.scroll_deadzone"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.2) as f32,
                get_path(&self.model, &format!("{pointer}.scroll_curve"))
                    .and_then(Value::as_f64)
                    .unwrap_or(1.0) as f32,
                get_path(&self.model, &format!("{pointer}.scroll_speed"))
                    .and_then(Value::as_f64)
                    .unwrap_or(6.0) as f32,
                false,
            ),
        };
        let input = consumer_stick_input(&self.model, consumer, view);
        let output = axis_shape(input, deadzone, curve);

        let width = ui.available_width();
        let height = 140.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let plot = Rect::from_min_max(
            Pos2::new(rect.min.x + 24.0, rect.min.y + 4.0),
            Pos2::new(rect.max.x - 6.0, rect.max.y - 18.0),
        );
        let painter = ui.painter().clone();
        painter.rect_filled(plot, 4.0, FIELD_BG);
        for fraction in [0.25_f32, 0.5, 0.75] {
            painter.line_segment(
                [
                    Pos2::new(plot.min.x, plot.min.y + plot.height() * fraction),
                    Pos2::new(plot.max.x, plot.min.y + plot.height() * fraction),
                ],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 18)),
            );
        }
        let deadzone_x = plot.min.x + plot.width() * deadzone.clamp(0.0, 1.0);
        painter.rect_filled(
            Rect::from_min_max(plot.min, Pos2::new(deadzone_x, plot.max.y)),
            0.0,
            Color32::from_rgba_unmultiplied(WARN.r(), WARN.g(), WARN.b(), 22),
        );
        let color = if icon_pointer { ACCENT } else { OK };
        let curve_points = (0..=64)
            .map(|index| {
                let value = index as f32 / 64.0;
                Pos2::new(
                    plot.min.x + value * plot.width(),
                    plot.max.y - axis_shape(value, deadzone, curve) * plot.height(),
                )
            })
            .collect::<Vec<_>>();
        painter.add(egui::Shape::line(curve_points, Stroke::new(2.0_f32, color)));
        let marker = Pos2::new(
            plot.min.x + input * plot.width(),
            plot.max.y - output * plot.height(),
        );
        painter.circle_filled(marker, 4.0, Color32::from_rgb(236, 72, 153));
        painter.circle_stroke(marker, 6.0, Stroke::new(1.0_f32, color));
        painter.text(
            Pos2::new(plot.min.x, plot.max.y + 3.0),
            Align2::LEFT_TOP,
            "0%",
            FontId::monospace(8.0),
            TEXT_DIM,
        );
        painter.text(
            Pos2::new(plot.max.x, plot.max.y + 3.0),
            Align2::RIGHT_TOP,
            "100%",
            FontId::monospace(8.0),
            TEXT_DIM,
        );
        painter.rect_stroke(plot, 4.0, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("In {:.0}%", input * 100.0))
                    .monospace()
                    .size(9.0)
                    .color(TEXT_MUTED),
            );
            ui.label(
                RichText::new(format!("Out {:.0}%", output * 100.0))
                    .monospace()
                    .size(9.0)
                    .color(color),
            );
            ui.label(
                RichText::new(if icon_pointer {
                    format!("Speed {:.0} px/s", output * speed)
                } else {
                    format!("Rate {:.1} steps/s", output * speed)
                })
                .monospace()
                .size(9.0)
                .color(TEXT_DIM),
            );
        });
    }
}

/// Live deflection of the stick `consumer` reads: the pointer's radial
/// magnitude, or the scroll stick's vertical axis. Each graph's readout
/// uses its own consumer's stick, so it never shows the other's motion.
fn consumer_stick_input(model: &Value, consumer: Consumer, view: &GamepadLiveView) -> f32 {
    let left = get_path(model, consumer.stick_path()).and_then(Value::as_str) != Some("right");
    let (x, y) = view.stick(left);
    match consumer {
        Consumer::Pointer => (x * x + y * y).sqrt(),
        Consumer::Scroll => y.abs(),
    }
    .clamp(0.0, 1.0)
}

/// Small icon + name row above a per-consumer graph.
fn consumer_label(ui: &mut Ui, consumer: Consumer) {
    ui.horizontal(|ui| {
        let (icon, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        match consumer {
            Consumer::Pointer => draw_cursor_icon(ui.painter(), icon, ACCENT),
            Consumer::Scroll => draw_scroll_wheel_icon(ui.painter(), icon, OK),
        }
        ui.label(RichText::new(consumer.label()).size(12.0));
    });
    ui.add_space(2.0);
}

fn consumer_frame(active: bool) -> egui::Frame {
    egui::Frame::new()
        .fill(FIELD_BG)
        .stroke(Stroke::new(1.0_f32, if active { ACCENT } else { BORDER }))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(8))
}

/// Effective values of the fields Sync shares: stick deadzone and curve, the
/// pedal block (enabled, full decel, full accel, smoothing), then the pull
/// shape's deadzone, curve and cap. Shape points are compared separately.
fn shared_response(model: &Value, scroll: bool) -> [f64; 9] {
    let defaults = niri_xmb::config::GamepadPointerConfig::default();
    let (prefix, deadzone, curve, accel, pull_deadzone, pull_curve, pull_full) = if scroll {
        (
            "scroll_",
            defaults.scroll_deadzone,
            defaults.scroll_curve,
            defaults.scroll_accel,
            defaults.scroll_trigger_deadzone,
            defaults.scroll_trigger_curve,
            defaults.scroll_trigger_full_pull,
        )
    } else {
        (
            "",
            defaults.deadzone,
            defaults.curve,
            defaults.accel,
            defaults.trigger_deadzone,
            defaults.trigger_curve,
            defaults.trigger_full_pull,
        )
    };
    // f32 defaults are rounded so a copied default stays a short TOML number.
    let number = |key: String, default: f32| {
        get_path(model, &format!("gamepad.navi.pointer.{key}"))
            .and_then(Value::as_f64)
            .unwrap_or_else(|| (f64::from(default) * 1e4).round() / 1e4)
    };
    let enabled = get_path(
        model,
        &format!("gamepad.navi.pointer.{prefix}accel.enabled"),
    )
    .and_then(Value::as_bool)
    .unwrap_or(accel.enabled);
    [
        number(format!("{prefix}deadzone"), deadzone),
        number(format!("{prefix}curve"), curve),
        f64::from(u8::from(enabled)),
        number(format!("{prefix}accel.decel_floor"), accel.decel_floor),
        number(format!("{prefix}accel.boost_cap"), accel.boost_cap),
        number(format!("{prefix}accel.smoothing_ms"), accel.smoothing_ms),
        number(format!("{prefix}trigger_deadzone"), pull_deadzone),
        number(format!("{prefix}trigger_curve"), pull_curve),
        number(format!("{prefix}trigger_full_pull"), pull_full),
    ]
}

/// One consumer's pull-shape points as stored; missing means none.
fn shape_points(model: &Value, scroll: bool) -> Value {
    let consumer = if scroll {
        Consumer::Scroll
    } else {
        Consumer::Pointer
    };
    get_path(model, &shape_path(consumer, "points"))
        .filter(|points| points.as_array().is_some_and(|points| !points.is_empty()))
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()))
}

fn responses_match(model: &Value) -> bool {
    shared_response(model, false)
        .iter()
        .zip(shared_response(model, true))
        .all(|(pointer, scroll)| (pointer - scroll).abs() < 1e-6)
        && shape_points(model, false) == shape_points(model, true)
}

/// Scroll takes the pointer's deadzone, curve, pedal multipliers and pull
/// shape.
pub(super) fn copy_pointer_response_to_scroll(model: &mut Value) {
    let [
        deadzone,
        curve,
        enabled,
        decel_floor,
        boost_cap,
        smoothing_ms,
        pull_deadzone,
        pull_curve,
        pull_full,
    ] = shared_response(model, false);
    let points = shape_points(model, false);
    let pointer = "gamepad.navi.pointer";
    set_json_path(
        model,
        &format!("{pointer}.scroll_deadzone"),
        serde_json::json!(deadzone),
    );
    set_json_path(
        model,
        &format!("{pointer}.scroll_curve"),
        serde_json::json!(curve),
    );
    set_json_path(
        model,
        &shape_path(Consumer::Scroll, "deadzone"),
        serde_json::json!(pull_deadzone),
    );
    set_json_path(
        model,
        &shape_path(Consumer::Scroll, "curve"),
        serde_json::json!(pull_curve),
    );
    set_json_path(
        model,
        &shape_path(Consumer::Scroll, "full_pull"),
        serde_json::json!(pull_full),
    );
    set_json_path(model, &shape_path(Consumer::Scroll, "points"), points);
    set_json_path(
        model,
        &format!("{pointer}.scroll_accel"),
        serde_json::json!({
            "enabled": enabled > 0.5,
            "decel_floor": decel_floor,
            "boost_cap": boost_cap,
            "smoothing_ms": smoothing_ms,
        }),
    );
}

/// Car-gauge glyph for the pedals: a dial wedge from 9:00 over the top to
/// about 2:00, pivoting at the right end of its flat base. Decel points the
/// needle low-left with the ticks to its right; accel points it up-right with
/// the ticks to its left. The needle reaches a little past the dial.
pub(crate) fn draw_gauge_icon(painter: &egui::Painter, rect: Rect, color: Color32, accel: bool) {
    const FROM: f32 = 180.0;
    const TO: f32 = 35.0;
    let scale = rect.height() / 16.0;
    let radius = 10.0 * scale;
    let width = radius * (1.0 + TO.to_radians().cos());
    let hub = Pos2::new(
        rect.center().x - width / 2.0 + radius,
        rect.min.y + 13.5 * scale,
    );
    let at = |degrees: f32, distance: f32| {
        let angle = degrees.to_radians();
        Pos2::new(
            hub.x + angle.cos() * distance,
            hub.y - angle.sin() * distance,
        )
    };
    let line = Stroke::new(1.4 * scale, color);
    let mut wedge: Vec<Pos2> = (0..=24)
        .map(|step| at(FROM + (TO - FROM) * step as f32 / 24.0, radius))
        .collect();
    wedge.push(hub);
    painter.add(egui::Shape::convex_polygon(
        wedge,
        color.gamma_multiply(0.12),
        line,
    ));
    let (needle, ticks) = if accel {
        (63.0_f32, [125.0_f32, 90.0])
    } else {
        (160.0, [125.0, 90.0])
    };
    for tick in ticks {
        painter.line_segment([at(tick, radius * 0.6), at(tick, radius * 0.82)], line);
    }
    painter.line_segment(
        [hub, at(needle, radius * 1.2)],
        Stroke::new(1.8 * scale, color),
    );
    painter.circle_filled(hub, 1.6 * scale, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::hotspots::navi_map_for_context;
    use crate::curves::{trigger_axis_button, trigger_axis_label};
    use crate::model::binding_path;
    #[test]
    fn disabled_consumer_cards_show_only_their_header() {
        let hidden = consumer_sections(false);
        assert!(!hidden.source && !hidden.tuning);
        let shown = consumer_sections(true);
        assert!(shown.source && shown.tuning);
    }

    #[test]
    fn sync_copies_the_pull_shape_and_a_differing_scroll_shape_turns_it_off() {
        let mut model = serde_json::json!({"gamepad": {"navi": {"pointer": {
            "trigger_deadzone": 0.11,
            "trigger_full_pull": 0.9,
            "trigger_curve": 2.0,
            "trigger_points": [{"pull": 0.5, "output": 0.2}],
        }}}});
        assert!(!responses_match(&model));
        copy_pointer_response_to_scroll(&mut model);
        assert!(responses_match(&model));
        let scroll = |name: &str| get_path(&model, &shape_path(Consumer::Scroll, name)).cloned();
        assert_eq!(scroll("deadzone"), Some(serde_json::json!(0.11)));
        assert_eq!(scroll("curve"), Some(serde_json::json!(2.0)));
        assert_eq!(scroll("full_pull"), Some(serde_json::json!(0.9)));
        assert_eq!(
            scroll("points"),
            Some(serde_json::json!([{"pull": 0.5, "output": 0.2}]))
        );
        set_json_path(
            &mut model,
            &shape_path(Consumer::Scroll, "points"),
            serde_json::json!([]),
        );
        assert!(!responses_match(&model));
    }

    #[test]
    fn speed_input_labels_follow_the_configured_axes() {
        assert_eq!(trigger_axis_label("ABS_Z"), "LT");
        assert_eq!(trigger_axis_label("ABS_RZ"), "RT");
        assert_eq!(trigger_axis_button("ABS_Z"), "BTN_TL2");
        assert_eq!(trigger_axis_button("ABS_RZ"), "BTN_TR2");
    }

    #[test]
    fn xmb_source_switch_writes_gamepad_buttons() {
        // XMB edits popup actions; the source selector must not fall back to
        // the Navi base map from that context.
        assert_eq!(navi_map_for_context("xmb"), None);
        assert_eq!(
            navi_map_for_context("base").as_deref(),
            Some("gamepad.navi.bindings")
        );
        assert_eq!(
            navi_map_for_context("workspace").as_deref(),
            Some("gamepad.navi.layers.workspace.bindings")
        );
        assert_eq!(binding_path("xmb"), "gamepad.buttons");
    }

    #[test]
    fn sync_copies_pointer_response_and_keeps_scroll_speed() {
        let mut model = serde_json::json!({"gamepad": {"navi": {"pointer": {
            "deadzone": 0.16, "curve": 2.45, "scroll_deadzone": 0.2, "scroll_curve": 1.0,
            "scroll_speed": 300.0,
            "accel": {"enabled": true, "decel_floor": 0.0, "boost_cap": 2.25, "smoothing_ms": 100.0},
            "scroll_accel": {"enabled": false, "decel_floor": 0.5, "boost_cap": 1.5, "smoothing_ms": 0.0}
        }}}});
        assert!(!responses_match(&model));
        copy_pointer_response_to_scroll(&mut model);
        assert!(responses_match(&model));
        let pointer = &model["gamepad"]["navi"]["pointer"];
        assert_eq!(pointer["scroll_deadzone"], 0.16);
        assert_eq!(pointer["scroll_curve"], 2.45);
        assert_eq!(pointer["scroll_accel"]["boost_cap"], 2.25);
        assert_eq!(pointer["scroll_accel"]["enabled"], true);
        assert_eq!(pointer["scroll_accel"]["decel_floor"], 0.0);
        assert_eq!(pointer["scroll_speed"], 300.0, "speed stays per consumer");
    }

    #[test]
    fn each_graph_reads_its_own_consumers_stick() {
        // Pointer on the left stick, scroll on the right: a left-stick push
        // moves only the pointer graph, a right-stick push only the scroll one.
        let model = serde_json::json!({"gamepad": {"navi": {"pointer": {
            "stick": "left", "scroll_stick": "right"
        }}}});
        let mut view = GamepadLiveView::default();
        view.axes.insert("ABS_X".into(), 0.6);
        view.axes.insert("ABS_Y".into(), 0.8);
        assert!((consumer_stick_input(&model, Consumer::Pointer, &view) - 1.0).abs() < 1e-6);
        assert_eq!(consumer_stick_input(&model, Consumer::Scroll, &view), 0.0);

        let mut view = GamepadLiveView::default();
        view.axes.insert("ABS_RY".into(), -0.5);
        assert_eq!(consumer_stick_input(&model, Consumer::Pointer, &view), 0.0);
        assert!((consumer_stick_input(&model, Consumer::Scroll, &view) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn copied_defaults_deserialize_as_daemon_config() {
        let mut model = serde_json::json!({"gamepad": {"navi": {"pointer": {}}}});
        copy_pointer_response_to_scroll(&mut model);
        let pointer: niri_xmb::config::GamepadPointerConfig =
            serde_json::from_value(model["gamepad"]["navi"]["pointer"].clone())
                .expect("copied defaults deserialize");
        let defaults = niri_xmb::config::GamepadPointerConfig::default();
        assert!((pointer.scroll_curve - defaults.curve).abs() < 1e-4);
        assert!((pointer.scroll_accel.boost_cap - defaults.accel.boost_cap).abs() < 1e-4);
    }
}
