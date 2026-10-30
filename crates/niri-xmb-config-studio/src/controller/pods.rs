//! Pointer/scroll pods, acceleration settings and response graphs.

use super::hotspots::navi_map_for_context;
use crate::curves::{axis_shape, trigger_axis_button, trigger_axis_label, trigger_shape};
use crate::live::GamepadLiveView;
use crate::model::{
    ConflictSeverity, Consumer, ConsumerSource, DirectionBind, apply_consumer_source, binding_path,
    consumer_conflicts, consumer_source, cross_map_direction_binds, defaults, direction_binds,
    direction_replacements, get_path, reset_consumer as reset_consumer_model, set_json_path,
};
use crate::widgets::{conflict_banner, paint_invalid_border, source_selector};
use crate::{
    ACCENT, BORDER, CARD, FIELD_BG, OK, SourcePrompt, StudioApp, TEXT, TEXT_DIM, TEXT_MUTED, WARN,
    draw_cursor_icon, draw_scroll_wheel_icon, i18n, mini_heading, tt,
};
use eframe::egui;
use egui::{
    Align, Align2, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};
use serde_json::Value;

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

/// Small car-gauge glyph used by the detached trigger pedal section. Gas has
/// the needle on the upper right with ticks to its left; brake mirrors it.
fn draw_pedal_gauge_icon(painter: &egui::Painter, rect: Rect, color: Color32, gas: bool) {
    let scale = (rect.width().min(rect.height()) / 18.0).max(0.55);
    let radius = 8.5 * scale;
    let hub = Pos2::new(rect.center().x, rect.max.y - 3.0 * scale);
    let at = |degrees: f32, distance: f32| {
        let angle = degrees.to_radians();
        Pos2::new(
            hub.x + angle.cos() * distance,
            hub.y - angle.sin() * distance,
        )
    };
    let stroke = Stroke::new(1.2 * scale, color);
    let arc = (0..=24)
        .map(|step| at(200.0 - 220.0 * step as f32 / 24.0, radius))
        .collect::<Vec<_>>();
    painter.add(egui::Shape::line(arc, stroke));
    painter.line_segment([at(200.0, radius * 0.84), at(-20.0, radius * 0.84)], stroke);
    let (needle, ticks) = if gas {
        (55.0, [165.0, 135.0, 105.0])
    } else {
        (125.0, [15.0, 45.0, 75.0])
    };
    for tick in ticks {
        painter.line_segment([at(tick, radius * 0.56), at(tick, radius * 0.78)], stroke);
    }
    painter.line_segment(
        [hub, at(needle, radius * 0.78)],
        Stroke::new(1.6 * scale, color),
    );
    painter.circle_filled(hub, 1.5 * scale, color);
}

/// Sections inside a Pointer or Scroll card that need the consumer enabled.
/// A disabled card collapses to its header: icon, title, and enable switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConsumerSections {
    source: bool,
    stick: bool,
    tuning: bool,
}

fn consumer_sections(enabled: bool) -> ConsumerSections {
    ConsumerSections {
        source: enabled,
        stick: enabled,
        tuning: enabled,
    }
}

impl StudioApp {
    /// Map the source selector edits. The XMB map holds popup actions only,
    /// so a Navi pointer/scroll source change is never written there.
    fn active_navi_map(&self) -> Option<String> {
        navi_map_for_context(&self.context)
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
        let map_path = binding_path(&self.context);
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
                if matches!(action, Some("pointer.scroll-up" | "pointer.scroll-down")) {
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

    fn response_mirror_path(path: &str) -> Option<&'static str> {
        match path {
            "gamepad.navi.pointer.deadzone" => Some("gamepad.navi.pointer.scroll_deadzone"),
            "gamepad.navi.pointer.scroll_deadzone" => Some("gamepad.navi.pointer.deadzone"),
            "gamepad.navi.pointer.curve" => Some("gamepad.navi.pointer.scroll_curve"),
            "gamepad.navi.pointer.scroll_curve" => Some("gamepad.navi.pointer.curve"),
            "gamepad.navi.pointer.invert_y" => Some("gamepad.navi.pointer.scroll_invert_y"),
            "gamepad.navi.pointer.scroll_invert_y" => Some("gamepad.navi.pointer.invert_y"),
            "gamepad.navi.pointer.accel.enabled" => {
                Some("gamepad.navi.pointer.scroll_accel.enabled")
            }
            "gamepad.navi.pointer.scroll_accel.enabled" => {
                Some("gamepad.navi.pointer.accel.enabled")
            }
            "gamepad.navi.pointer.accel.decel_floor" => {
                Some("gamepad.navi.pointer.scroll_accel.decel_floor")
            }
            "gamepad.navi.pointer.scroll_accel.decel_floor" => {
                Some("gamepad.navi.pointer.accel.decel_floor")
            }
            "gamepad.navi.pointer.accel.boost_cap" => {
                Some("gamepad.navi.pointer.scroll_accel.boost_cap")
            }
            "gamepad.navi.pointer.scroll_accel.boost_cap" => {
                Some("gamepad.navi.pointer.accel.boost_cap")
            }
            "gamepad.navi.pointer.accel.smoothing_ms" => {
                Some("gamepad.navi.pointer.scroll_accel.smoothing_ms")
            }
            "gamepad.navi.pointer.scroll_accel.smoothing_ms" => {
                Some("gamepad.navi.pointer.accel.smoothing_ms")
            }
            _ => None,
        }
    }

    pub(crate) fn set_response_value(&mut self, path: &str, value: Value) {
        set_json_path(&mut self.model, path, value.clone());
        if self.sync_consumer_response
            && let Some(mirror) = Self::response_mirror_path(path)
        {
            set_json_path(&mut self.model, mirror, value);
        }
    }

    fn mirror_response_edit(&mut self, path: &str, before: Option<Value>) {
        if self.sync_consumer_response
            && get_path(&self.model, path).cloned() != before
            && let Some(value) = get_path(&self.model, path).cloned()
        {
            self.set_response_value(path, value);
        }
    }

    fn sync_response_values(&mut self) {
        for (source, mirror) in [
            (
                "gamepad.navi.pointer.deadzone",
                "gamepad.navi.pointer.scroll_deadzone",
            ),
            (
                "gamepad.navi.pointer.curve",
                "gamepad.navi.pointer.scroll_curve",
            ),
            (
                "gamepad.navi.pointer.invert_y",
                "gamepad.navi.pointer.scroll_invert_y",
            ),
            (
                "gamepad.navi.pointer.accel.enabled",
                "gamepad.navi.pointer.scroll_accel.enabled",
            ),
            (
                "gamepad.navi.pointer.accel.decel_floor",
                "gamepad.navi.pointer.scroll_accel.decel_floor",
            ),
            (
                "gamepad.navi.pointer.accel.boost_cap",
                "gamepad.navi.pointer.scroll_accel.boost_cap",
            ),
            (
                "gamepad.navi.pointer.accel.smoothing_ms",
                "gamepad.navi.pointer.scroll_accel.smoothing_ms",
            ),
        ] {
            if let Some(value) = get_path(&self.model, source).cloned() {
                set_json_path(&mut self.model, mirror, value);
            }
        }
    }

    fn sync_toggle(&mut self, ui: &mut Ui) {
        let mut sync = self.sync_consumer_response;
        if ui.checkbox(&mut sync, "Sync response").changed() {
            self.sync_consumer_response = sync;
            if sync {
                self.sync_response_values();
            }
        }
        ui.label(
            RichText::new("Pointer and scroll use the same shaping and pedal response")
                .size(10.0)
                .color(TEXT_DIM),
        );
    }

    /// One merged control area: a Pointer group and a Scroll group, followed
    /// by one detached pedal section. Shared response fields are mirrored
    /// when the session-only sync control is enabled.
    pub(super) fn merged_consumer_controls(&mut self, ui: &mut Ui) -> (Option<Rect>, Option<Rect>) {
        let mut target = None;
        let prompt = self.source_prompt_ui(ui);
        if prompt {
            ui.add_space(4.0);
        }
        ui.horizontal(|ui| {
            self.sync_toggle(ui);
        });
        ui.add_space(6.0);
        let width = ui.available_width();
        if width >= 520.0 {
            ui.columns(2, |cols| {
                let pointer = self.consumer_group(&mut cols[0], Consumer::Pointer);
                let scroll = self.consumer_group(&mut cols[1], Consumer::Scroll);
                target = pointer.or(scroll);
            });
        } else {
            let pointer = self.consumer_group(ui, Consumer::Pointer);
            ui.add_space(6.0);
            let scroll = self.consumer_group(ui, Consumer::Scroll);
            target = pointer.or(scroll);
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        let pedals = Some(self.pedal_controls(ui));
        (target, pedals)
    }

    fn consumer_group(&mut self, ui: &mut Ui, consumer: Consumer) -> Option<Rect> {
        let is_pointer = consumer == Consumer::Pointer;
        let icon_color = if self.consumer_is_active(consumer) {
            ACCENT
        } else {
            TEXT
        };
        let mut target = None;
        let enabled_path = if is_pointer {
            "gamepad.navi.pointer.enabled"
        } else {
            "gamepad.navi.pointer.scroll_enabled"
        };
        let mut enabled = get_path(&self.model, enabled_path)
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let frame = egui::Frame::new()
            .fill(FIELD_BG)
            .stroke(Stroke::new(
                1.0_f32,
                if self.consumer_is_active(consumer) {
                    ACCENT
                } else {
                    BORDER
                },
            ))
            .corner_radius(6.0)
            .inner_margin(egui::Margin::same(8));
        frame.show(ui, |ui| {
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
                    let hint = self.conflict_hint(consumer, &["C1", "C2", "C3"]);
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
                            self.context != "xmb",
                        );
                    });
                    if self.consumer_is_active(consumer) {
                        target = Some(ui.min_rect());
                    }
                    if let Some(index) = response {
                        self.choose_source(consumer, Self::source_choice_at(index));
                    }
                });
            }

            // The stick is parked while the D-pad is the source.
            if sections.stick && consumer_source(&self.model, consumer) != ConsumerSource::Dpad {
                let stick_path = if is_pointer {
                    "gamepad.navi.pointer.stick"
                } else {
                    "gamepad.navi.pointer.scroll_stick"
                };
                let hint = self.conflict_hint(consumer, &["C4"]);
                Self::conflict_marked(ui, hint, |ui| {
                    self.combo_field(ui, stick_path, "Stick", &["left", "right"]);
                });
            }

            if sections.tuning {
                if is_pointer {
                    let before = get_path(&self.model, "gamepad.navi.pointer.deadzone").cloned();
                    self.f32_field(
                        ui,
                        "gamepad.navi.pointer.deadzone",
                        "Deadzone",
                        0.0,
                        1.0,
                        0.01,
                    );
                    self.mirror_response_edit("gamepad.navi.pointer.deadzone", before);
                    let before = get_path(&self.model, "gamepad.navi.pointer.curve").cloned();
                    self.f32_field(ui, "gamepad.navi.pointer.curve", "Curve", 0.25, 3.0, 0.05);
                    self.mirror_response_edit("gamepad.navi.pointer.curve", before);
                    self.f32_field(ui, "gamepad.navi.pointer.speed", "Speed", 0.0, 2400.0, 10.0);
                    self.f32_field(
                        ui,
                        "gamepad.navi.pointer.max_step",
                        "Max step",
                        1.0,
                        96.0,
                        1.0,
                    );
                    let before = get_path(&self.model, "gamepad.navi.pointer.invert_y").cloned();
                    self.bool_field(ui, "gamepad.navi.pointer.invert_y", "Invert Y");
                    self.mirror_response_edit("gamepad.navi.pointer.invert_y", before);
                } else {
                    if self.sync_consumer_response {
                        ui.label(
                            RichText::new("Response follows Pointer")
                                .size(10.0)
                                .color(TEXT_DIM),
                        );
                    } else {
                        self.f32_field(
                            ui,
                            "gamepad.navi.pointer.scroll_deadzone",
                            "Deadzone",
                            0.0,
                            1.0,
                            0.01,
                        );
                        self.f32_field(
                            ui,
                            "gamepad.navi.pointer.scroll_curve",
                            "Curve",
                            0.05,
                            5.0,
                            0.05,
                        );
                    }
                    self.f32_field(
                        ui,
                        "gamepad.navi.pointer.scroll_speed",
                        "Full-stick speed",
                        0.0,
                        30.0,
                        1.0,
                    );
                    if !self.sync_consumer_response {
                        self.bool_field(ui, "gamepad.navi.pointer.scroll_invert_y", "Invert Y");
                    }
                }
            }
        });
        target
    }

    /// Shared trigger shaping and preset editing. Curves and the point
    /// inspector live in the left Analog Response panel. The cursor and wheel
    /// icons mark this group as the speed modulation shared by both consumers.
    fn trigger_controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (cursor_rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
            draw_cursor_icon(ui.painter(), cursor_rect, ACCENT);
            let (wheel_rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
            draw_scroll_wheel_icon(ui.painter(), wheel_rect, OK);
            ui.add_space(2.0);
            let title = ui.label(
                RichText::new(i18n::label_for_path("ui.card.trigger", "Acceleration"))
                    .size(11.0)
                    .strong(),
            );
            tt(title, "ui.card.trigger");
        });
        self.trigger_presets(ui);
        self.trigger_deadzone_field(ui);
        self.combo_field(
            ui,
            "gamepad.navi.pointer.decel_axis",
            "Decel input",
            &["ABS_Z", "ABS_RZ"],
        );
        self.combo_field(
            ui,
            "gamepad.navi.pointer.accel_axis",
            "Accel input",
            &["ABS_Z", "ABS_RZ"],
        );
        self.f32_field(
            ui,
            "gamepad.navi.pointer.trigger_curve",
            "Shape curve",
            0.05,
            5.0,
            0.05,
        );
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
        self.f32_field(
            ui,
            "gamepad.navi.pointer.trigger_threshold",
            "Layer threshold",
            0.0,
            1.0,
            0.01,
        );
        let points = self.trigger_points();
        for (index, point) in points.iter().enumerate() {
            ui.label(
                RichText::new(format!(
                    "P{}  {:.0}% → {:.0}%",
                    index + 1,
                    point.pull * 100.0,
                    point.output * 100.0
                ))
                .monospace()
                .size(9.5)
                .color(TEXT_MUTED),
            );
        }
    }

    fn pedal_controls(&mut self, ui: &mut Ui) -> Rect {
        let frame = egui::Frame::new()
            .fill(FIELD_BG)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(6.0)
            .inner_margin(egui::Margin::same(8));
        let response = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (icon, _) = ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::hover());
                draw_pedal_gauge_icon(ui.painter(), icon, ACCENT, true);
                ui.label(RichText::new("Trigger pedals").size(12.5).strong());
                ui.label(
                    RichText::new(self.accel_group_title())
                        .size(10.0)
                        .color(TEXT_DIM),
                );
            });
            ui.add_space(6.0);
            if self.sync_consumer_response {
                ui.horizontal(|ui| {
                    let (icon, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                    draw_pedal_gauge_icon(ui.painter(), icon, WARN, false);
                    let (icon, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                    draw_pedal_gauge_icon(ui.painter(), icon, OK, true);
                    ui.label(RichText::new("Pointer + Scroll").size(11.0).strong());
                });
                self.accel_settings_group(ui, "gamepad.navi.pointer.accel", "Brake and gas");
            } else if ui.available_width() >= 520.0 {
                ui.columns(2, |cols| {
                    self.pedal_column(&mut cols[0], "Pointer", "gamepad.navi.pointer.accel");
                    self.pedal_column(
                        &mut cols[1],
                        "Scroll Wheel",
                        "gamepad.navi.pointer.scroll_accel",
                    );
                });
            } else {
                self.pedal_column(ui, "Pointer", "gamepad.navi.pointer.accel");
                ui.add_space(6.0);
                self.pedal_column(ui, "Scroll Wheel", "gamepad.navi.pointer.scroll_accel");
            }
        });
        response.response.rect
    }

    fn pedal_column(&mut self, ui: &mut Ui, title: &str, path: &str) {
        ui.horizontal(|ui| {
            let (icon, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
            draw_pedal_gauge_icon(ui.painter(), icon, WARN, false);
            let (icon, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
            draw_pedal_gauge_icon(ui.painter(), icon, OK, true);
            ui.label(RichText::new(title).size(11.0).strong());
        });
        ui.add_space(2.0);
        self.accel_settings_group(ui, path, "Brake and gas");
    }

    /// Left-hand panel: trigger speed meter, pointer/scroll transfer graphs,
    /// shared trigger graphs and the point inspector.
    pub(super) fn analog_response_panel(&mut self, ui: &mut Ui, view: &GamepadLiveView) {
        ui.horizontal(|ui| {
            let (icon_rect, _) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
            draw_cursor_icon(ui.painter(), icon_rect, ACCENT);
            ui.add_space(2.0);
            let title = ui.label(RichText::new("Analog Response").size(13.0).strong());
            tt(title, "ui.card.analog_response");
        });
        ui.add_space(6.0);
        self.speed_meter(ui, view);
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);
        self.trigger_controls(ui);
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);
        if ui.available_width() >= 480.0 {
            if self.sync_consumer_response {
                self.response_graph(ui, Consumer::Pointer, view, true);
            } else {
                ui.columns(2, |cols| {
                    self.response_graph(&mut cols[0], Consumer::Pointer, view, false);
                    self.response_graph(&mut cols[1], Consumer::Scroll, view, false);
                });
            }
        } else {
            self.response_graph(ui, Consumer::Pointer, view, self.sync_consumer_response);
            if !self.sync_consumer_response {
                ui.add_space(6.0);
                self.response_graph(ui, Consumer::Scroll, view, false);
            }
        }
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);
        self.trigger_response(ui, view);
    }

    fn accel_group_title(&self) -> String {
        format!(
            "{} brake · {} gas",
            trigger_axis_label(&self.trigger_axis("decel_axis")),
            trigger_axis_label(&self.trigger_axis("accel_axis"))
        )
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
        let (deadzone, curve, speed, stick_path) = match consumer {
            Consumer::Pointer => (
                read("deadzone", 0.15),
                read("curve", 1.6),
                read("speed", 1200.0),
                format!("{pointer}.stick"),
            ),
            Consumer::Scroll => (
                read("scroll_deadzone", 0.2),
                read("scroll_curve", 1.0),
                read("scroll_speed", 6.0),
                format!("{pointer}.scroll_stick"),
            ),
        };
        let left = get_path(&self.model, &stick_path).and_then(Value::as_str) != Some("right");
        let (x, y) = view.stick(left);
        let input = match consumer {
            Consumer::Pointer => (x * x + y * y).sqrt(),
            Consumer::Scroll => y.abs(),
        };
        speed * axis_shape(input, deadzone, curve)
    }

    fn speed_meter(&mut self, ui: &mut Ui, view: &GamepadLiveView) {
        let pointer = "gamepad.navi.pointer";
        let deadzone = get_path(&self.model, &format!("{pointer}.trigger_deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let curve = get_path(&self.model, &format!("{pointer}.trigger_curve"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_curve) as f32;
        let points = self.trigger_points();
        let decel_axis = self.trigger_axis("decel_axis");
        let accel_axis = self.trigger_axis("accel_axis");
        let lt = view.trigger(&decel_axis, trigger_axis_button(&decel_axis));
        let rt = view.trigger(&accel_axis, trigger_axis_button(&accel_axis));
        let lt_shape = trigger_shape(lt, deadzone, curve, &points);
        let rt_shape = trigger_shape(rt, deadzone, curve, &points);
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
                            let net = if enabled {
                                read("decel_floor", 0.3).powf(lt_shape)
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

    fn response_graph(
        &self,
        ui: &mut Ui,
        consumer: Consumer,
        view: &GamepadLiveView,
        synced: bool,
    ) {
        let pointer = "gamepad.navi.pointer";
        let (deadzone, curve, speed, stick_path, icon_pointer) = match consumer {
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
                format!("{pointer}.stick"),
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
                format!("{pointer}.scroll_stick"),
                false,
            ),
        };
        let stick = get_path(&self.model, &stick_path)
            .and_then(Value::as_str)
            .unwrap_or("left");
        let left = stick != "right";
        let (x, y) = view.stick(left);
        let input = if icon_pointer {
            (x * x + y * y).sqrt()
        } else {
            y.abs()
        }
        .clamp(0.0, 1.0);
        let output = axis_shape(input, deadzone, curve);

        ui.horizontal(|ui| {
            let (icon_rect, _) = ui.allocate_exact_size(Vec2::new(13.0, 13.0), Sense::hover());
            if icon_pointer {
                draw_cursor_icon(ui.painter(), icon_rect, ACCENT);
            } else {
                draw_scroll_wheel_icon(ui.painter(), icon_rect, OK);
            }
            if synced {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::new(13.0, 13.0), Sense::hover());
                draw_scroll_wheel_icon(ui.painter(), icon_rect, OK);
            }
            ui.label(
                RichText::new(format!(
                    "{} · {} Stick",
                    if synced {
                        "Pointer + Scroll"
                    } else {
                        consumer.label()
                    },
                    if left { "Left" } else { "Right" }
                ))
                .size(10.5)
                .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("curve {curve:.2}"))
                        .monospace()
                        .size(9.0)
                        .color(TEXT_DIM),
                );
            });
        });
        let width = ui.available_width();
        let height = 108.0;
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
                    if synced {
                        let scroll_speed = get_path(&self.model, &format!("{pointer}.scroll_speed"))
                            .and_then(Value::as_f64)
                            .unwrap_or(6.0) as f32;
                        format!(
                            "Speed {:.0} px/s · {:.1} steps/s",
                            output * speed,
                            output * scroll_speed
                        )
                    } else {
                        format!("Speed {:.0} px/s", output * speed)
                    }
                } else {
                    format!("Rate {:.1} steps/s", output * speed)
                })
                .monospace()
                .size(9.0)
                .color(TEXT_DIM),
            );
        });
    }

    fn accel_settings_group(&mut self, ui: &mut Ui, base: &str, title: &str) {
        mini_heading(ui, title);
        let path = format!("{base}.enabled");
        let before = get_path(&self.model, &path).cloned();
        self.bool_field(ui, &path, "Enabled");
        self.mirror_response_edit(&path, before);
        let path = format!("{base}.decel_floor");
        let before = get_path(&self.model, &path).cloned();
        self.f32_field(ui, &path, "Brake floor (min ×)", 0.01, 1.0, 0.01);
        self.mirror_response_edit(&path, before);
        let path = format!("{base}.boost_cap");
        let before = get_path(&self.model, &path).cloned();
        self.f32_field(ui, &path, "Gas boost (max ×)", 1.0, 10.0, 0.05);
        self.mirror_response_edit(&path, before);
        let path = format!("{base}.smoothing_ms");
        let before = get_path(&self.model, &path).cloned();
        self.f32_field(ui, &path, "Speed smoothing (ms)", 0.0, 500.0, 1.0);
        self.mirror_response_edit(&path, before);
    }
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
        assert!(!hidden.source && !hidden.stick && !hidden.tuning);
        let shown = consumer_sections(true);
        assert!(shown.source && shown.stick && shown.tuning);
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
}
