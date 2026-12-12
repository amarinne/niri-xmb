//! Pointer/scroll pods, acceleration settings and response graphs.

use super::hotspots::navi_map_for_context;
use super::map::stacked_controller_page;
use crate::curves::{axis_shape, decel_multiplier, pedal_pull, shape_path, trigger_axis_label};
use crate::live::GamepadLiveView;
use crate::model::{
    ConflictSeverity, Consumer, ConsumerSource, DirectionBind, apply_consumer_source,
    consumer_conflicts, consumer_source, cross_map_direction_binds, direction_binds,
    direction_replacements, get_path, reset_consumer as reset_consumer_model, set_json_path,
};
use crate::widgets::{
    NumericSpec, SectionId, Unit, collapsible_frame, combo_arrow_step, conflict_banner,
    field_row_path, responsive_group_columns, responsive_group_columns_min,
};
use crate::{
    ACCENT, BORDER, FIELD_BG, OK, SourcePrompt, StudioApp, TEXT, TEXT_DIM, TEXT_MUTED, WARN,
    draw_cursor_icon, draw_scroll_wheel_icon, tt,
};
use eframe::egui;
use egui::{
    Align, Align2, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};
use niri_xmb::config::{
    ACCEL_BOOST_MAX, ACCEL_DECEL_MAX, ACCEL_DECEL_MIN, ACCEL_SMOOTHING_MAX, POINTER_CURVE_MAX,
    POINTER_CURVE_MIN, POINTER_MAX_STEP_MAX, POINTER_SPEED_MAX, SCROLL_SPEED_MAX, SpeedSocd,
    slider_typical,
};
use serde_json::Value;

// Sliders span the typical range; their boxes still accept the daemon range.
const DEADZONE_SPEC: NumericSpec<f64> = NumericSpec::new(
    0.0,
    100.0,
    slider_typical::NAVI_DEADZONE,
    1.0,
    Unit::Percent,
);
const CURVE_SPEC: NumericSpec<f64> = NumericSpec::new(
    POINTER_CURVE_MIN as f64,
    POINTER_CURVE_MAX as f64,
    slider_typical::NAVI_CURVE,
    0.05,
    Unit::X,
);
const TRIGGER_CURVE_SPEC: NumericSpec<f64> = NumericSpec::new(
    POINTER_CURVE_MIN as f64,
    POINTER_CURVE_MAX as f64,
    slider_typical::NAVI_TRIGGER_CURVE,
    0.05,
    Unit::X,
);
const SPEED_SPEC: NumericSpec<f64> = NumericSpec::new(
    0.0,
    POINTER_SPEED_MAX as f64,
    slider_typical::NAVI_SPEED,
    10.0,
    Unit::PxPerSecond,
);
const MAX_STEP_SPEC: NumericSpec<f64> = NumericSpec::new(
    0.0,
    POINTER_MAX_STEP_MAX as f64,
    slider_typical::NAVI_MAX_STEP,
    1.0,
    Unit::Px,
);
const SCROLL_SPEED_SPEC: NumericSpec<f64> = NumericSpec::new(
    0.0,
    SCROLL_SPEED_MAX as f64,
    slider_typical::NAVI_SCROLL_SPEED,
    1.0,
    Unit::StepsPerSecond,
);
const DECEL_FLOOR_SPEC: NumericSpec<f64> = NumericSpec::new(
    ACCEL_DECEL_MIN as f64,
    ACCEL_DECEL_MAX as f64,
    slider_typical::NAVI_DECEL_FLOOR,
    0.01,
    Unit::X,
);
const BOOST_CAP_SPEC: NumericSpec<f64> = NumericSpec::new(
    1.0,
    ACCEL_BOOST_MAX as f64,
    slider_typical::NAVI_BOOST_CAP,
    0.05,
    Unit::X,
);
const SMOOTHING_SPEC: NumericSpec<f64> = NumericSpec::new(
    0.0,
    ACCEL_SMOOTHING_MAX as f64,
    slider_typical::NAVI_SMOOTHING,
    1.0,
    Unit::Ms,
);

/// Rects of the decel and accel input rows, the targets of a trigger's link.
#[derive(Default)]
struct PedalRows {
    decel: Option<Rect>,
    accel: Option<Rect>,
}

/// Picker option for a consumer source; stick options carry the stick value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SourceChoice {
    Stick(&'static str),
    Dpad,
}

impl SourceChoice {
    pub(crate) fn label(self) -> &'static str {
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

    pub(crate) fn source_choice(&self, consumer: Consumer) -> SourceChoice {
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

    /// Start a source change. Writes that only touch this consumer's own
    /// direction binds happen immediately (one model mutation = one undo
    /// step); anything that overwrites unrelated actions or touches another
    /// Navi map waits for an explicit Replace/Remove confirmation.
    pub(crate) fn choose_source(&mut self, consumer: Consumer, choice: SourceChoice) {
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
        set_json_path(&mut self.model, consumer.enabled_path(), Value::Bool(true));
        if let Some(stick) = stick {
            self.select_stick(stick);
        }
        if source == ConsumerSource::Dpad {
            self.select_control("D-pad up");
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
            .strip_prefix("gamepad.navi.modset.")
            .and_then(|rest| rest.strip_suffix(".bindings"))
        {
            format!("Modset {name}")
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
    pub(crate) fn source_prompt_ui(&mut self, ui: &mut Ui) -> bool {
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
                "Choosing a stick leaves these modset bindings inert unless they are removed now."
                    .to_string(),
                &["Remove them", "Keep them", "Cancel"],
            )
        };
        let keys = Self::conflict_keys(&binds);
        let (clicked, responses) = conflict_banner(ui, &title, &details, &keys, actions);
        for response in &responses {
            self.note_content(response);
        }
        match clicked {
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
            crate::widgets::warn_hover(ui, response.rect, hint);
        }
    }

    /// Whether the selected control is one this consumer's card edits: the
    /// stick the consumer reads. Buttons never link to a card, even when they
    /// are bound to a pointer action; those are edited on the Buttons tab.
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
        consumer_source(&self.model, consumer) != ConsumerSource::Dpad
            && get_path(&self.model, consumer.stick_path())
                .and_then(Value::as_str)
                .is_some_and(|stick| {
                    (stick == "left" && self.is_left_stick_selected())
                        || (stick == "right" && self.is_right_stick_selected())
                })
    }

    /// Analog tab: the two stick consumers as cards (source, stick, speed,
    /// invert: nothing Sync can merge), then the trigger acceleration that
    /// scales their speed. The stick curves and live readout share one panel
    /// beside the map, so this card no longer needs its own tab strip.
    pub(super) fn analog_tab(&mut self, ui: &mut Ui, view: &GamepadLiveView) -> Option<Rect> {
        let synced = self.sync_row(ui);
        let mut target = None;
        responsive_group_columns(self, ui, 2, 2, |app, ui, group| {
            let consumer = [Consumer::Pointer, Consumer::Scroll][group];
            let rect = app.consumer_card(ui, consumer);
            if rect.is_some() {
                target = rect;
            }
        });
        ui.add_space(8.0);
        if stacked_controller_page(ui) {
            // The stacked page shows the editable cards first; the response
            // graphs they tune follow instead of filling the first screen.
            self.stick_response(ui, view, synced);
            ui.add_space(8.0);
        }
        let rows = self.acceleration_section(ui, view, synced);
        self.keep_synced(synced);
        // A clicked trigger links to its pedal input row; a stick to its card.
        if matches!(self.selected, "LT" | "RT" | "L2" | "R2" | "ZL" | "ZR") {
            self.trigger_link_target(&rows).or(target)
        } else {
            target
        }
    }

    /// The input row a selected trigger reads: the pedal set to that
    /// trigger's axis. `None` when no pedal uses it.
    fn trigger_link_target(&self, rows: &PedalRows) -> Option<Rect> {
        let axis = match self.selected {
            "LT" | "L2" | "ZL" => "ABS_Z",
            "RT" | "R2" | "ZR" => "ABS_RZ",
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

    /// Live numbers and the stick curves in one panel: trigger pull and the
    /// pointer/scroll rate it produces, then the two response graphs with
    /// their deadzone and curve. The graph captions keep In/Out; the rates
    /// above carry the speed values so they are not repeated under each plot.
    pub(super) fn stick_live_panel(&mut self, ui: &mut Ui, view: &GamepadLiveView, synced: bool) {
        self.live_readout(ui, view);
        if stacked_controller_page(ui) {
            // `analog_tab` redraws the stick graphs after its editable cards,
            // so this card keeps only the live meters in the stacked page.
            return;
        }
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);
        self.stick_response(ui, view, synced);
    }

    /// Stick graphs: one per consumer, because each reads its own stick. With
    /// Sync on, deadzone and curve are edited once under both graphs.
    fn stick_response(&mut self, ui: &mut Ui, view: &GamepadLiveView, synced: bool) {
        self.columns_or_stack(ui, |app, ui, column| {
            let consumer = [Consumer::Pointer, Consumer::Scroll][column];
            consumer_label(ui, consumer);
            app.response_graph(ui, consumer, view);
            if !synced {
                let (deadzone, curve) = match consumer {
                    Consumer::Pointer => (
                        "gamepad.navi.pointer.deadzone",
                        "gamepad.navi.pointer.curve",
                    ),
                    Consumer::Scroll => (
                        "gamepad.navi.pointer.scroll_deadzone",
                        "gamepad.navi.pointer.scroll_curve",
                    ),
                };
                app.numeric_field(ui, deadzone, "Deadzone", DEADZONE_SPEC);
                app.numeric_field(ui, curve, "Curve", CURVE_SPEC);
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
        let mut synced = self.analog_sync_state(ui);
        let toggle = ui
            .checkbox(&mut synced, "Sync Pointer and Scroll")
            .on_hover_text("Scroll shares the pointer's deadzone, curve and pedals");
        self.note_content(&toggle);
        if toggle.changed() && synced {
            copy_pointer_response_to_scroll(&mut self.model);
            self.clear_curve_delete(ui.ctx());
        }
        let sync_id = egui::Id::new(("analog-sync", self.sha256.clone(), self.ui_epoch));
        ui.data_mut(|data| data.insert_temp(sync_id, synced));
        ui.add_space(6.0);
        synced
    }

    /// The Sync checkbox lives in the Acceleration card, but the stick panel
    /// is drawn first; read the same frame state without drawing a second box.
    pub(super) fn analog_sync_state(&self, ui: &Ui) -> bool {
        let sync_id = egui::Id::new(("analog-sync", self.sha256.clone(), self.ui_epoch));
        ui.data(|data| data.get_temp::<bool>(sync_id))
            .unwrap_or_else(|| responses_match(&self.model))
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
                app.numeric_field(
                    ui,
                    "gamepad.navi.pointer.deadzone",
                    "Deadzone",
                    DEADZONE_SPEC,
                );
            } else {
                app.numeric_field(ui, "gamepad.navi.pointer.curve", "Curve", CURVE_SPEC);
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
        let id = if is_pointer {
            SectionId::ControllerPointer.key()
        } else {
            SectionId::ControllerScroll.key()
        };
        let title = if is_pointer { "Pointer" } else { "Scroll" };
        collapsible_frame(ui, consumer_frame(active), id, title, |ui| {
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                if is_pointer {
                    draw_cursor_icon(ui.painter(), icon_rect, icon_color);
                } else {
                    draw_scroll_wheel_icon(ui.painter(), icon_rect, icon_color);
                }
                ui.add_space(2.0);
                let toggle = ui.checkbox(&mut enabled, "Enabled");
                let toggle =
                    if let Some(hover) = crate::i18n::hover_for(Some(enabled_path), "Enabled") {
                        toggle.on_hover_text(hover)
                    } else {
                        toggle
                    };
                self.note_content(&toggle);
                if toggle.changed() {
                    set_json_path(&mut self.model, enabled_path, Value::Bool(enabled));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if enabled {
                        let reset = ui.small_button("Reset");
                        self.note_content(&reset);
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
                let source_path = if is_pointer {
                    "gamepad.navi.pointer.source"
                } else {
                    "gamepad.navi.pointer.scroll_source"
                };
                // Read-only: the source is assigned on the Buttons page,
                // with every other input assignment.
                let hint = self.conflict_hint(consumer, &["C1", "C2", "C3", "C4"]);
                field_row_path(ui, Some(source_path), "Source", |ui| {
                    Self::conflict_marked(ui, hint, |ui| {
                        ui.label(RichText::new(choice.label()).strong());
                    });
                    if active {
                        target = Some(ui.min_rect());
                    }
                    false
                });
            }

            if sections.tuning {
                ui.add_space(4.0);
                if is_pointer {
                    self.numeric_field(ui, "gamepad.navi.pointer.speed", "Speed", SPEED_SPEC);
                    self.numeric_field(
                        ui,
                        "gamepad.navi.pointer.max_step",
                        "Max Step",
                        MAX_STEP_SPEC,
                    );
                    self.bool_field(ui, "gamepad.navi.pointer.invert_x", "Invert X");
                    self.bool_field(ui, "gamepad.navi.pointer.invert_y", "Invert Y");
                } else {
                    self.numeric_field(
                        ui,
                        "gamepad.navi.pointer.scroll_speed",
                        "Speed",
                        SCROLL_SPEED_SPEC,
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
    /// the shared graph. With Sync off, a "Speed Pedals" frame holds everything both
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
            ui.separator();
            ui.add_space(4.0);
            ui.label(RichText::new("Speed Pedals").size(11.5).strong());
            ui.add_space(2.0);
            self.pedal_meters(ui, view);
            self.pedal_header(ui, base, None);
            self.acceleration_columns(ui, |app, ui, column| {
                if column == 0 {
                    consumer_frame(false).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        rows.decel = Some(app.pedal_input_row(ui, "decel_axis"));
                        app.pedal_fields(ui, base, 0..1);
                        rows.accel = Some(app.pedal_input_row(ui, "accel_axis"));
                        app.pedal_fields(ui, base, 1..3);
                        app.speed_socd_row(ui);
                    });
                } else {
                    crate::widgets::section_card_keyed(
                        ui,
                        "pointer-pull-curve",
                        "Pointer Curve",
                        |ui| {
                            app.trigger_presets(ui, Consumer::Pointer);
                            ui.add_space(4.0);
                            app.trigger_graph(ui, Consumer::Pointer, base, y_max, view);
                            app.pull_shape_fields(ui, Consumer::Pointer);
                        },
                    );
                }
            });
            return rows;
        }
        consumer_frame(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Speed Pedals").size(11.5).strong());
            ui.add_space(2.0);
            self.pedal_meters(ui, view);
            self.acceleration_columns(ui, |app, ui, column| {
                if column == 0 {
                    rows.decel = Some(app.pedal_input_row(ui, "decel_axis"));
                    rows.accel = Some(app.pedal_input_row(ui, "accel_axis"));
                } else {
                    app.speed_socd_row(ui);
                }
            });
        });
        ui.add_space(6.0);
        self.acceleration_columns(ui, |app, ui, column| {
            let (consumer, base) = bases[column];
            consumer_frame(false).show(ui, |ui| {
                ui.set_width(ui.available_width());
                app.pedal_header(ui, base, Some(consumer));
                app.pedal_fields(ui, base, 0..3);
                ui.add_space(4.0);
                crate::widgets::section_card_keyed(
                    ui,
                    &format!("{}-pull-curve", consumer.label()),
                    &format!("{} Curve", consumer.label()),
                    |ui| {
                        app.trigger_presets(ui, consumer);
                        ui.add_space(4.0);
                        app.trigger_graph(ui, consumer, base, y_max, view);
                        app.pull_shape_fields(ui, consumer);
                    },
                );
            });
        });
        rows
    }

    /// Shape errors, the selected point's fields, and the pull deadzone and
    /// power curve of one consumer. Both pedals of that consumer share them.
    fn pull_shape_fields(&mut self, ui: &mut Ui, consumer: Consumer) {
        if let Some(error) = self.trigger_points_error(consumer) {
            crate::widgets::warn_hover(ui, ui.min_rect(), error);
        }
        self.point_inspector(ui, consumer);
        ui.add_space(4.0);
        self.trigger_deadzone_field(ui, consumer);
        self.full_pull_field(ui, consumer);
        // Points take precedence; the stored exponent applies again once
        // the last interior point is removed.
        self.numeric_field(
            ui,
            &shape_path(consumer, "curve"),
            "Trigger Curve",
            TRIGGER_CURVE_SPEC,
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
            self.note_content(&check);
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

    /// One input row: a gauge in the colour of its line on the graph, then
    /// the label and picker. Returns the row's rect, the target of a trigger's link.
    fn pedal_input_row(&mut self, ui: &mut Ui, key: &str) -> Rect {
        let path = format!("gamepad.navi.pointer.{key}");
        let (label, color, accel) = if key == "decel_axis" {
            ("Decel Input", WARN, false)
        } else {
            ("Accel Input", OK, true)
        };
        let start = ui.cursor().min;
        let mut combo = Rect::NOTHING;
        field_row_path(ui, Some(&path), label, |ui| {
            // Read-only: the input is assigned on the Buttons page.
            let code = crate::bindings::pedal_control(&self.model, key);
            let input = crate::bindings::pedal_input_for(&code);
            combo = ui
                .label(RichText::new(trigger_axis_label(input)).strong())
                .rect;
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
        // The stored values are the daemon's enum names; show plain words.
        const OPTIONS: [(&str, &str); 6] = [
            ("last", "Last"),
            ("first", "First"),
            ("cancel", "Cancel"),
            ("multiply", "Multiply"),
            ("prio_decel", "Decel Wins"),
            ("prio_accel", "Accel Wins"),
        ];
        let path = "gamepad.navi.pointer.speed_socd";
        // A config that omits the key uses the daemon default, Last.
        let mut value = get_path(&self.model, path)
            .and_then(Value::as_str)
            .unwrap_or("last")
            .to_string();
        let old = value.clone();
        let slots = &mut self.content_focus;
        let changed = field_row_path(ui, Some(path), "Speed SOCD", |ui| {
            let mut changed = false;
            // Up/Down cycles the stored values while the button holds focus.
            let step = combo_arrow_step(ui, path);
            if step != 0 {
                let current = OPTIONS.iter().position(|(code, _)| *code == value);
                let next = current.map_or(0, |index| {
                    (index as isize + step as isize).rem_euclid(OPTIONS.len() as isize) as usize
                });
                if OPTIONS[next].0 != value {
                    value = OPTIONS[next].0.to_string();
                    changed = true;
                }
            }
            let display = OPTIONS
                .iter()
                .find(|(code, _)| *code == value)
                .map_or(value.as_str(), |(_, label)| *label);
            let output = egui::ComboBox::from_id_salt(path)
                .width(120.0)
                .selected_text(display)
                .show_ui(ui, |ui| {
                    for (code, label) in OPTIONS {
                        changed |= ui
                            .selectable_value(&mut value, code.to_string(), label)
                            .changed();
                    }
                });
            slots.push((output.response.id, output.response.rect));
            changed
        });
        if changed || value != old {
            set_json_path(&mut self.model, path, Value::String(value));
        }
        self.show_field_error(ui, path);
    }

    /// Full decel, Full accel and Smoothing rows of one pedal block, limited
    /// to `rows`. Every row covers the full daemon range. A decel of 0 is a
    /// full stop at full pull.
    fn pedal_fields(&mut self, ui: &mut Ui, base: &str, rows: std::ops::Range<usize>) {
        for row in rows {
            match row {
                0 => self.numeric_field(
                    ui,
                    &format!("{base}.decel_floor"),
                    "Full Decel",
                    DECEL_FLOOR_SPEC,
                ),
                1 => self.numeric_field(
                    ui,
                    &format!("{base}.boost_cap"),
                    "Full Accel",
                    BOOST_CAP_SPEC,
                ),
                _ => self.numeric_field(
                    ui,
                    &format!("{base}.smoothing_ms"),
                    "Smoothing",
                    SMOOTHING_SPEC,
                ),
            }
        }
    }

    /// Two side-by-side columns, or one stacked column when the shared
    /// minimum field width does not fit twice.
    fn columns_or_stack(&mut self, ui: &mut Ui, add: impl FnMut(&mut Self, &mut Ui, usize)) {
        responsive_group_columns(self, ui, 2, 2, add);
    }

    /// Acceleration controls need room for a plot beside them; below this the
    /// graph stacks under its controls instead of clipping.
    fn acceleration_columns(&mut self, ui: &mut Ui, add: impl FnMut(&mut Self, &mut Ui, usize)) {
        responsive_group_columns_min(self, ui, 2, 2, 600.0, add);
    }

    /// Speed in the daemon's own unit (pointer px/s, scroll steps/s) at the
    /// live stick deflection, before trigger modulation.
    fn consumer_base_rate(&self, consumer: Consumer, view: &GamepadLiveView) -> f32 {
        let (deadzone, curve, speed, _) = self.stick_response_settings(consumer);
        speed
            * axis_shape(
                consumer_stick_input(&self.model, consumer, view),
                deadzone,
                curve,
            )
    }

    /// Live trigger pull and the shaped percentage each pedal produces. It
    /// sits in the pedal block, beside the inputs it measures.
    fn pedal_meters(&mut self, ui: &mut Ui, view: &GamepadLiveView) {
        let decel_axis = self.trigger_axis("decel_axis");
        let accel_axis = self.trigger_axis("accel_axis");
        let lt = pedal_pull(view, &decel_axis);
        let rt = pedal_pull(view, &accel_axis);
        let (lt_shape, rt_shape) = self.pedal_shapes(Consumer::Pointer, lt, rt);
        let bar_width = (ui.available_width() - 160.0).clamp(60.0, 260.0);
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
    }

    /// The pointer and scroll rates the sticks and pedals produce. Drawn in
    /// the response panel so the numbers and curves share one frame.
    pub(super) fn live_readout(&mut self, ui: &mut Ui, view: &GamepadLiveView) {
        let pointer = "gamepad.navi.pointer";
        let lt = pedal_pull(view, &self.trigger_axis("decel_axis"));
        let rt = pedal_pull(view, &self.trigger_axis("accel_axis"));
        let speed_socd = self.configured_speed_socd();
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
                    let deadzone = get_path(&self.model, &shape_path(consumer, "deadzone"))
                        .and_then(Value::as_f64)
                        .unwrap_or_else(crate::model::defaults::trigger_deadzone)
                        as f32;
                    let socd_id = egui::Id::new(("live-speed-socd", consumer.label()));
                    let mut memory = ui
                        .ctx()
                        .data(|data| data.get_temp::<LiveSpeedSocdState>(socd_id))
                        .unwrap_or_default();
                    let (eff_lt, eff_rt) =
                        resolve_speed_socd(speed_socd, deadzone, lt, rt, &mut memory);
                    ui.ctx().data_mut(|data| data.insert_temp(socd_id, memory));
                    let (lt_shape, rt_shape) = self.pedal_shapes(consumer, eff_lt, eff_rt);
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
                    let (icon, _) = ui.allocate_exact_size(Vec2::new(13.0, 13.0), Sense::hover());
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
                    ui.label(RichText::new("->").size(10.0).color(TEXT_DIM));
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
    }

    /// One trigger row: label, pull bar, then pull to shaped percentages in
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
            RichText::new(format!("{:>3.0}% -> {:>3.0}%", pull * 100.0, shape * 100.0))
                .monospace()
                .size(9.5)
                .color(TEXT_DIM),
        );
        ui.end_row();
    }

    /// Read the consumer-specific stick fields once for both the rate meter
    /// and response graph. The layout stays shared; only paths and defaults vary.
    fn stick_response_settings(&self, consumer: Consumer) -> (f32, f32, f32, Color32) {
        let (
            deadzone_key,
            curve_key,
            speed_key,
            color,
            deadzone_default,
            curve_default,
            speed_default,
        ) = match consumer {
            Consumer::Pointer => ("deadzone", "curve", "speed", ACCENT, 0.15, 1.6, 1200.0),
            Consumer::Scroll => (
                "scroll_deadzone",
                "scroll_curve",
                "scroll_speed",
                OK,
                0.2,
                1.0,
                6.0,
            ),
        };
        let read = |key: &str, default: f32| {
            get_path(&self.model, &format!("gamepad.navi.pointer.{key}"))
                .and_then(Value::as_f64)
                .map_or(default, |value| value as f32)
        };
        (
            read(deadzone_key, deadzone_default),
            read(curve_key, curve_default),
            read(speed_key, speed_default),
            color,
        )
    }

    fn response_graph(&self, ui: &mut Ui, consumer: Consumer, view: &GamepadLiveView) {
        let (deadzone, curve, _speed, color) = self.stick_response_settings(consumer);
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
                Stroke::new(1.0_f32, crate::style::with_alpha(crate::style::WHITE, 18)),
            );
        }
        let deadzone_x = plot.min.x + plot.width() * deadzone.clamp(0.0, 1.0);
        painter.rect_filled(
            Rect::from_min_max(plot.min, Pos2::new(deadzone_x, plot.max.y)),
            0.0,
            Color32::from_rgba_unmultiplied(WARN.r(), WARN.g(), WARN.b(), 22),
        );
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
        painter.circle_filled(marker, 4.0, crate::style::LIVE_MARKER);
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
    let full_pull_key = if scroll {
        "gamepad.navi.pointer.scroll_full_pull"
    } else {
        "gamepad.navi.pointer.full_pull"
    };
    let (prefix, deadzone, curve, accel, pull_deadzone, pull_curve, pull_full) = if scroll {
        (
            "scroll_",
            defaults.scroll_deadzone,
            defaults.scroll_curve,
            defaults.scroll_accel,
            defaults.scroll_trigger_deadzone,
            defaults.scroll_trigger_curve,
            defaults.scroll_full_pull,
        )
    } else {
        (
            "",
            defaults.deadzone,
            defaults.curve,
            defaults.accel,
            defaults.trigger_deadzone,
            defaults.trigger_curve,
            defaults.full_pull,
        )
    };
    // f32 defaults are rounded so a copied default stays a short TOML number.
    let rounded = |default: f32| (f64::from(default) * 1e4).round() / 1e4;
    let number = |key: String, default: f32| {
        get_path(model, &format!("gamepad.navi.pointer.{key}"))
            .and_then(Value::as_f64)
            .unwrap_or_else(|| rounded(default))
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
        get_path(model, full_pull_key)
            .and_then(Value::as_f64)
            .unwrap_or_else(|| rounded(pull_full)),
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

impl StudioApp {
    fn configured_speed_socd(&self) -> SpeedSocd {
        get_path(&self.model, "gamepad.navi.pointer.speed_socd")
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or(SpeedSocd::Last)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LiveSpeedSide {
    Left,
    Right,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct LiveSpeedSocdState {
    prev_left: bool,
    prev_right: bool,
    last: Option<LiveSpeedSide>,
    first: Option<LiveSpeedSide>,
}

/// Resolve simultaneous decel/accel trigger pulls using the daemon's
/// `SpeedSocd` rules against the given consumer's deadzone.
fn resolve_speed_socd(
    policy: SpeedSocd,
    deadzone: f32,
    lt: f32,
    rt: f32,
    state: &mut LiveSpeedSocdState,
) -> (f32, f32) {
    let lt_active = lt > deadzone;
    let rt_active = rt > deadzone;
    if !lt_active && !rt_active {
        *state = LiveSpeedSocdState::default();
        return (0.0, 0.0);
    }
    if lt_active != rt_active {
        let side = if lt_active {
            LiveSpeedSide::Left
        } else {
            LiveSpeedSide::Right
        };
        state.prev_left = lt_active;
        state.prev_right = rt_active;
        state.last = Some(side);
        state.first = Some(side);
        return if lt_active { (lt, 0.0) } else { (0.0, rt) };
    }
    let fallback = if lt >= rt {
        LiveSpeedSide::Left
    } else {
        LiveSpeedSide::Right
    };
    let last = if !state.prev_left && state.prev_right {
        LiveSpeedSide::Left
    } else if state.prev_left && !state.prev_right {
        LiveSpeedSide::Right
    } else {
        state.last.unwrap_or(fallback)
    };
    let first = state.first.unwrap_or(last);
    state.prev_left = true;
    state.prev_right = true;
    state.last = Some(last);
    state.first = Some(first);
    let pick = |side: LiveSpeedSide| match side {
        LiveSpeedSide::Left => (lt, 0.0),
        LiveSpeedSide::Right => (0.0, rt),
    };
    match policy {
        SpeedSocd::Last => pick(last),
        SpeedSocd::First => pick(first),
        SpeedSocd::Cancel => (0.0, 0.0),
        SpeedSocd::Multiply => (lt, rt),
        SpeedSocd::PrioDecel => (lt, 0.0),
        SpeedSocd::PrioAccel => (0.0, rt),
    }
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
    let radius = crate::snap_to_pixel(painter, 10.0 * scale);
    let width = radius * (1.0 + TO.to_radians().cos());
    let hub = crate::snap_pos_center(
        painter,
        Pos2::new(
            rect.center().x - width / 2.0 + radius,
            rect.min.y + 13.5 * scale,
        ),
    );
    let at = |degrees: f32, distance: f32| {
        let angle = degrees.to_radians();
        crate::snap_pos_center(
            painter,
            Pos2::new(
                hub.x + angle.cos() * distance,
                hub.y - angle.sin() * distance,
            ),
        )
    };
    let line = Stroke::new(crate::snap_stroke(painter, 1.4 * scale), color);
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
        Stroke::new(crate::snap_stroke(painter, 1.8 * scale), color),
    );
    painter.circle_filled(
        hub,
        crate::snap_to_pixel(painter, 1.6 * scale).max(1.0),
        color,
    );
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
            "full_pull": 0.9,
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
            navi_map_for_context("0").as_deref(),
            Some("gamepad.navi.modset.0.bindings")
        );
        assert_eq!(binding_path("xmb"), "gamepad.popup");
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

    #[test]
    fn analog_sliders_centre_their_daemon_defaults() {
        let defaults = niri_xmb::config::GamepadPointerConfig::default();
        let accel = niri_xmb::config::GamepadPointerAccelConfig::default();
        for (label, spec, default) in [
            ("Deadzone", DEADZONE_SPEC, f64::from(defaults.deadzone)),
            ("Curve", CURVE_SPEC, f64::from(defaults.curve)),
            ("Speed", SPEED_SPEC, f64::from(defaults.speed)),
            ("Max Step", MAX_STEP_SPEC, f64::from(defaults.max_step)),
            ("Speed", SCROLL_SPEED_SPEC, f64::from(defaults.scroll_speed)),
            (
                "Trigger Curve",
                TRIGGER_CURVE_SPEC,
                f64::from(defaults.trigger_curve),
            ),
            ("Full Decel", DECEL_FLOOR_SPEC, f64::from(accel.decel_floor)),
            ("Full Accel", BOOST_CAP_SPEC, f64::from(accel.boost_cap)),
            ("Smoothing", SMOOTHING_SPEC, f64::from(accel.smoothing_ms)),
        ] {
            crate::widgets::assert_slider_typical(label, spec, default);
        }
    }

    #[test]
    fn live_speed_socd_matches_daemon_policies_and_consumer_deadzones() {
        // Left held first, then right pulled: Last picks right, First picks left,
        // Cancel outputs (0, 0), Multiply keeps both, PrioDecel picks left, PrioAccel picks right.
        for (policy, expected) in [
            (SpeedSocd::Last, (0.0, 0.8)),
            (SpeedSocd::First, (0.6, 0.0)),
            (SpeedSocd::Cancel, (0.0, 0.0)),
            (SpeedSocd::Multiply, (0.6, 0.8)),
            (SpeedSocd::PrioDecel, (0.6, 0.0)),
            (SpeedSocd::PrioAccel, (0.0, 0.8)),
        ] {
            let mut state = LiveSpeedSocdState::default();
            assert_eq!(
                resolve_speed_socd(policy, 0.1, 0.6, 0.0, &mut state),
                (0.6, 0.0)
            );
            assert_eq!(
                resolve_speed_socd(policy, 0.1, 0.6, 0.8, &mut state),
                expected,
                "policy {policy:?}"
            );
        }

        // Different deadzones for Pointer (0.1) vs Scroll (0.5): lt=0.3 is active for
        // Pointer but inactive for Scroll.
        let mut ptr_state = LiveSpeedSocdState::default();
        let mut scr_state = LiveSpeedSocdState::default();
        assert_eq!(
            resolve_speed_socd(SpeedSocd::Cancel, 0.1, 0.3, 0.7, &mut ptr_state),
            (0.0, 0.0)
        );
        assert_eq!(
            resolve_speed_socd(SpeedSocd::Cancel, 0.5, 0.3, 0.7, &mut scr_state),
            (0.0, 0.7)
        );
    }
}
