//! FlyDigi Vader 4 device page: profile slots, input mapping, curves, macros,
//! vibration, and lighting.
//!
//! USB work happens on a worker thread so a detach/reattach cycle never blocks
//! the frame. The worker opens the controller for one request at a time; the
//! vendor interface is released again before the page returns to idle, so the
//! controller keeps working as a normal XInput pad.

use crate::widgets::section_card;
use crate::{ACCENT, CARD, ERROR, OK, TEXT_DIM, TEXT_MUTED, tt};
use eframe::egui;
use egui::{ComboBox, DragValue, RichText, Ui};
use niri_xmb::flydigi::cli::{read_led_stable, read_stable, write_led, write_slot};
use niri_xmb::flydigi::config::{
    AutoTrigger, ControllerConfig, Curve, JOY_TARGETS, KEY_NAMES, KeyTarget, Macro, MacroStep,
    MotionConfig, PROFILE_SLOTS, Trigger, TriggerMotorSet,
};
use niri_xmb::flydigi::led::{LED_GROUPS, LED_UNITS_PER_GROUP, LedConfigV2, Rgb};
use niri_xmb::flydigi::protocol::FlydigiTransport;
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Clone, Default)]
struct SlotSummary {
    name: String,
    version: String,
}

#[derive(Clone, Default)]
struct Summary {
    device: String,
    firmware: String,
    mac: String,
    battery: u8,
    connect: u8,
    active: u8,
    slots: Vec<SlotSummary>,
}

enum Job {
    Refresh,
    Load(usize),
    Save {
        slot: usize,
        config: Box<ControllerConfig>,
        led: Option<Box<LedConfigV2>>,
    },
}

enum Event {
    Summary(Result<Summary, String>),
    Loaded {
        slot: usize,
        config: Result<Box<ControllerConfig>, String>,
        led: Result<Box<LedConfigV2>, String>,
    },
    Saved(Result<String, String>),
}

pub(crate) struct Page {
    jobs: Sender<Job>,
    events: Receiver<Event>,
    summary: Option<Summary>,
    selected: usize,
    config: Option<ControllerConfig>,
    led: Option<LedConfigV2>,
    busy: bool,
    dirty: bool,
    message: Option<(String, bool)>,
    requested_initial: bool,
}

impl Default for Page {
    fn default() -> Self {
        Self::new()
    }
}

impl Page {
    pub(crate) fn new() -> Self {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (event_tx, events) = mpsc::channel::<Event>();
        std::thread::Builder::new()
            .name("flydigi-config".to_string())
            .spawn(move || worker(job_rx, event_tx))
            .ok();
        Self {
            jobs,
            events,
            summary: None,
            selected: 0,
            config: None,
            led: None,
            busy: false,
            dirty: false,
            message: None,
            requested_initial: false,
        }
    }

    fn send(&mut self, job: Job) {
        if self.jobs.send(job).is_ok() {
            self.busy = true;
            self.message = None;
        } else {
            self.message = Some(("Controller worker stopped".to_string(), true));
        }
    }

    fn poll(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.busy = false;
            match event {
                Event::Summary(Ok(summary)) => {
                    self.summary = Some(summary);
                    self.message = None;
                }
                Event::Summary(Err(error)) => {
                    self.summary = None;
                    self.message = Some((error, true));
                }
                Event::Loaded { slot, config, led } => {
                    self.selected = slot;
                    match (config, led) {
                        (Ok(config), Ok(led)) => {
                            self.config = Some(*config);
                            self.led = Some(*led);
                            self.dirty = false;
                            self.message = Some((format!("Slot {slot} read"), false));
                        }
                        (config, led) => {
                            let mut errors = Vec::new();
                            match config {
                                Err(error) => errors.push(format!("profile: {error}")),
                                Ok(config) => self.config = Some(*config),
                            }
                            match led {
                                Err(error) => errors.push(format!("lighting: {error}")),
                                Ok(led) => self.led = Some(*led),
                            }
                            self.message = Some((errors.join("; "), true));
                        }
                    }
                }
                Event::Saved(Ok(message)) => {
                    self.dirty = false;
                    self.message = Some((message, false));
                }
                Event::Saved(Err(error)) => {
                    self.message = Some((error, true));
                }
            }
        }
    }

    pub(crate) fn show(&mut self, ui: &mut Ui) {
        self.poll();
        if !self.requested_initial {
            self.requested_initial = true;
            self.send(Job::Refresh);
            self.send(Job::Load(self.selected));
        }

        self.header(ui);
        self.slot_bar(ui);
        if let Some((text, error)) = &self.message {
            ui.label(
                RichText::new(text)
                    .size(11.5)
                    .color(if *error { ERROR } else { OK }),
            );
            ui.add_space(6.0);
        }
        if self.config.is_some() {
            self.editor(ui);
        } else if !self.busy {
            ui.label(
                RichText::new("Read a slot to load its configuration.")
                    .size(12.5)
                    .color(TEXT_MUTED),
            );
        }
        if self.busy {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("FlyDigi Vader 4").size(20.0).strong());
            ui.add_space(4.0);
            ui.label(
                RichText::new("on-device profiles, mapping, motion and lighting")
                    .size(11.0)
                    .color(TEXT_DIM),
            );
        });
        ui.add_space(8.0);
        section_card(ui, "Controller", |ui| {
            ui.horizontal_wrapped(|ui| {
                if tt(ui.button("Refresh"), "ui.action.load").clicked() {
                    self.send(Job::Refresh);
                }
                if tt(ui.button("Read slot"), "ui.action.load").clicked() {
                    self.send(Job::Load(self.selected));
                }
                if ui
                    .add_enabled(
                        self.config.is_some() && self.dirty,
                        egui::Button::new("Save slot"),
                    )
                    .on_hover_text(
                        "Write this profile back to the selected slot. The previous profile \
                         and lighting are backed up first.",
                    )
                    .clicked()
                    && let Some(config) = &self.config
                {
                    self.send(Job::Save {
                        slot: self.selected,
                        config: Box::new(config.clone()),
                        led: self.led.clone().map(Box::new),
                    });
                }
                if self.busy {
                    ui.spinner();
                }
                if self.dirty {
                    ui.label(RichText::new("unsaved").size(11.0).color(ACCENT));
                }
            });
            match &self.summary {
                Some(summary) => {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} · firmware {} · {} · battery {}% · active slot {}",
                                if summary.device.is_empty() {
                                    "Vader 4"
                                } else {
                                    &summary.device
                                },
                                summary.firmware,
                                summary.mac,
                                summary.battery,
                                summary.active,
                            ))
                            .size(11.5)
                            .color(TEXT_MUTED),
                        );
                        ui.label(
                            RichText::new(format!("connect {}", summary.connect))
                                .size(11.0)
                                .color(TEXT_DIM),
                        );
                    });
                }
                None => {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("No controller connected in XInput mode.")
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                }
            }
        });
    }

    fn slot_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for slot in 0..PROFILE_SLOTS {
                let summary = self
                    .summary
                    .as_ref()
                    .and_then(|summary| summary.slots.get(slot));
                let label = match summary {
                    Some(summary) if !summary.name.is_empty() => {
                        format!("{slot} · {} · {}", summary.name, summary.version)
                    }
                    _ => format!("Slot {slot}"),
                };
                if ui.selectable_label(self.selected == slot, label).clicked() {
                    self.selected = slot;
                    self.send(Job::Load(slot));
                }
            }
        });
        ui.add_space(8.0);
    }

    fn editor(&mut self, ui: &mut Ui) {
        let mut dirty = self.dirty;
        if let Some(config) = self.config.as_mut() {
            dirty |= profile_card(ui, config);
            dirty |= sticks_card(ui, config);
            dirty |= triggers_card(ui, config);
            dirty |= motion_card(ui, config);
            dirty |= vibration_card(ui, config);
            dirty |= macros_card(ui, config);
        }
        if let Some(led) = self.led.as_mut() {
            dirty |= led_card(ui, led);
        }
        self.dirty = dirty;
    }
}

fn worker(jobs: Receiver<Job>, events: Sender<Event>) {
    while let Ok(job) = jobs.recv() {
        let event = match job {
            Job::Refresh => Event::Summary(refresh()),
            Job::Load(slot) => match FlydigiTransport::open() {
                Ok(mut transport) => {
                    let config = read_stable(&mut transport, slot as u8)
                        .map_err(|error| format!("{error:#}"))
                        .and_then(|blob| {
                            ControllerConfig::parse(&blob).map_err(|error| format!("{error:#}"))
                        })
                        .map(Box::new);
                    let led = read_led_stable(&mut transport, slot as u8)
                        .map_err(|error| format!("{error:#}"))
                        .and_then(|blob| {
                            LedConfigV2::parse(&blob).map_err(|error| format!("{error:#}"))
                        })
                        .map(Box::new);
                    Event::Loaded { slot, config, led }
                }
                Err(error) => Event::Loaded {
                    slot,
                    config: Err(format!("{error:#}")),
                    led: Err("controller unavailable".to_string()),
                },
            },
            Job::Save { slot, config, led } => match FlydigiTransport::open() {
                Ok(mut transport) => {
                    let result =
                        write_slot(&mut transport, slot, &config, true, Some(config.raw()))
                            .map_err(|error| format!("{error:#}"))
                            .and_then(|()| match led {
                                Some(led) => {
                                    write_led(&mut transport, slot as u8, &led, Some(led.raw()))
                                        .map(|path| {
                                            format!(
                                                "Slot {slot} saved; lighting saved (backup {})",
                                                path.display()
                                            )
                                        })
                                        .map_err(|error| format!("{error:#}"))
                                }
                                None => Ok(format!("Slot {slot} saved and verified")),
                            });
                    Event::Saved(result)
                }
                Err(error) => Event::Saved(Err(format!("{error:#}"))),
            },
        };
        if events.send(event).is_err() {
            break;
        }
    }
}

fn refresh() -> Result<Summary, String> {
    let mut transport = FlydigiTransport::open().map_err(|error| format!("{error:#}"))?;
    let info = transport.identify().map_err(|error| format!("{error:#}"))?;
    let mut slots = Vec::with_capacity(PROFILE_SLOTS);
    for slot in 0..PROFILE_SLOTS {
        let summary = match transport
            .read_config(slot as u8)
            .and_then(|blob| ControllerConfig::parse(&blob))
        {
            Ok(config) => SlotSummary {
                name: config.name.clone(),
                version: format!("{}.{}", config.version[1], config.version[0]),
            },
            Err(error) => SlotSummary {
                name: format!("unreadable: {error:#}"),
                version: String::new(),
            },
        };
        slots.push(summary);
    }
    Ok(Summary {
        device: "Vader 4".to_string(),
        firmware: info.firmware(),
        mac: info.mac_string(),
        battery: info.battery,
        connect: info.connect_type,
        active: info.selected_profile,
        slots,
    })
}

fn profile_card(ui: &mut Ui, config: &mut ControllerConfig) -> bool {
    let mut dirty = false;
    section_card(ui, "Profile", |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Name").size(11.5).color(TEXT_MUTED));
            if ui
                .add(egui::TextEdit::singleline(&mut config.name).desired_width(220.0))
                .changed()
            {
                dirty = true;
            }
            ui.label(
                RichText::new(format!(
                    "version {}.{}",
                    config.version[1], config.version[0]
                ))
                .size(11.0)
                .color(TEXT_DIM),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Wheel / lunpan").size(11.0).color(TEXT_DIM));
            dirty |= u8_field(ui, "lunpan-type", "type", &mut config.lunpan.type_, 0..=255);
            dirty |= u8_field(ui, "lunpan-rev", "reverse", &mut config.lunpan.rev, 0..=255);
        });
        ui.add_space(6.0);
        egui::Grid::new("flydigi-key-map")
            .num_columns(4)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Key").size(11.0).color(TEXT_DIM));
                ui.label(RichText::new("Maps to").size(11.0).color(TEXT_DIM));
                ui.label(RichText::new("Turbo").size(11.0).color(TEXT_DIM));
                ui.label(RichText::new("Turbo type").size(11.0).color(TEXT_DIM));
                ui.end_row();
                for (index, key) in config.keys.iter_mut().enumerate() {
                    ui.label(RichText::new(KEY_NAMES[index]).size(11.5));
                    if target_combo(ui, index, &mut key.target) {
                        dirty = true;
                    }
                    if ui
                        .add(DragValue::new(&mut key.turbo).range(0..=255))
                        .changed()
                    {
                        dirty = true;
                    }
                    if ui
                        .add(DragValue::new(&mut key.turbo_type).range(0..=255))
                        .changed()
                    {
                        dirty = true;
                    }
                    ui.end_row();
                }
            });
    });
    dirty
}

fn target_combo(ui: &mut Ui, index: usize, target: &mut KeyTarget) -> bool {
    let mut changed = false;
    let current = *target;
    ComboBox::from_id_salt(("flydigi-target", index))
        .width(120.0)
        .selected_text(current.label())
        .show_ui(ui, |ui| {
            let mut fixed = vec![KeyTarget::Identity, KeyTarget::KeyboardMouse];
            if let KeyTarget::Unknown(id) = current {
                fixed.push(KeyTarget::Unknown(id));
            }
            for option in fixed {
                if ui
                    .selectable_label(current == option, option.label())
                    .clicked()
                    && current != option
                {
                    *target = option;
                    changed = true;
                }
            }
            for (id, name) in KEY_NAMES.iter().enumerate() {
                let option = KeyTarget::Button(id as u8);
                if ui.selectable_label(*target == option, *name).clicked() && *target != option {
                    *target = option;
                    changed = true;
                }
            }
            for (id, name) in JOY_TARGETS {
                let option = KeyTarget::Joy(id);
                if ui.selectable_label(*target == option, name).clicked() && *target != option {
                    *target = option;
                    changed = true;
                }
            }
        });
    changed
}

fn curve_row(ui: &mut Ui, id: &str, curve: &mut Curve) -> bool {
    let mut dirty = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Curve").size(11.0).color(TEXT_DIM));
        dirty |= u8_field(ui, ("curve-type", id), "type", &mut curve.type_, 0..=255);
        dirty |= u8_field(ui, ("curve-zero", id), "zero", &mut curve.zero, 0..=255);
        dirty |= u8_field(ui, ("curve-p0x", id), "p0x", &mut curve.p0x, 0..=255);
        dirty |= u8_field(ui, ("curve-p0y", id), "p0y", &mut curve.p0y, 0..=255);
        dirty |= u8_field(ui, ("curve-p1x", id), "p1x", &mut curve.p1x, 0..=255);
        dirty |= u8_field(ui, ("curve-p1y", id), "p1y", &mut curve.p1y, 0..=255);
        dirty |= u8_field(ui, ("curve-end", id), "end", &mut curve.end, 0..=255);
    });
    dirty
}

fn sticks_card(ui: &mut Ui, config: &mut ControllerConfig) -> bool {
    let mut dirty = false;
    section_card(ui, "Sticks", |ui| {
        for (side, stick) in [
            ("Left", &mut config.sticks.left),
            ("Right", &mut config.sticks.right),
        ] {
            ui.label(RichText::new(side).size(12.0).strong());
            dirty |= curve_row(ui, &format!("stick-{side}"), &mut stick.curve);
            dirty |= points_row(ui, &format!("stick-points-{side}"), &mut stick.points);
            ui.horizontal_wrapped(|ui| {
                dirty |= u8_field(
                    ui,
                    ("round-type", side),
                    "round type",
                    &mut stick.round_type,
                    0..=255,
                );
                dirty |= u8_field(ui, ("edge", side), "edge", &mut stick.edge, 0..=255);
            });
            ui.add_space(8.0);
        }
    });
    dirty
}

fn points_row<const N: usize>(ui: &mut Ui, id: &str, points: &mut [u8; N]) -> bool {
    let mut dirty = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Points").size(11.0).color(TEXT_DIM));
        for (index, point) in points.iter_mut().enumerate() {
            if ui
                .add(
                    DragValue::new(point)
                        .range(0..=255)
                        .speed(0.5)
                        .prefix(format!("{}:", index + 1)),
                )
                .changed()
            {
                dirty = true;
            }
        }
        let _ = id;
    });
    dirty
}

fn triggers_card(ui: &mut Ui, config: &mut ControllerConfig) -> bool {
    let mut dirty = false;
    section_card(ui, "Triggers", |ui| {
        dirty |= trigger_editor(
            ui,
            "Left",
            &mut config.triggers.left,
            &mut config.auto_triggers[0],
        );
        dirty |= trigger_editor(
            ui,
            "Right",
            &mut config.triggers.right,
            &mut config.auto_triggers[1],
        );
    });
    dirty
}

fn trigger_editor(ui: &mut Ui, side: &str, trigger: &mut Trigger, auto: &mut AutoTrigger) -> bool {
    let mut dirty = false;
    ui.label(RichText::new(side).size(12.0).strong());
    dirty |= curve_row(ui, &format!("trigger-{side}"), &mut trigger.curve.curve);
    dirty |= points_row(
        ui,
        &format!("trigger-points-{side}"),
        &mut trigger.curve.points,
    );
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Auto trigger").size(11.0).color(TEXT_DIM));
        dirty |= u8_field(ui, ("auto-mode", side), "mode", &mut auto.mode, 0..=255);
        dirty |= u8_field(
            ui,
            ("auto-vib", side),
            "vibration",
            &mut auto.vibration_type,
            0..=255,
        );
        dirty |= u8_field(
            ui,
            ("auto-filter", side),
            "min filter",
            &mut auto.min_filter,
            0..=255,
        );
        dirty |= u8_field(ui, ("auto-scale", side), "scale", &mut auto.scale, 0..=255);
        dirty |= u8_field(
            ui,
            ("auto-border", side),
            "mixed border",
            &mut auto.mixed_border,
            0..=255,
        );
    });
    dirty |= trigger_motor_editor(ui, side, "Line", &mut trigger.motor.line);
    dirty |= trigger_motor_editor(ui, side, "Micro", &mut trigger.motor.micro);
    ui.add_space(8.0);
    dirty
}

fn trigger_motor_editor(ui: &mut Ui, side: &str, kind: &str, motor: &mut TriggerMotorSet) -> bool {
    let mut dirty = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{kind} motor"))
                .size(11.0)
                .color(TEXT_DIM),
        );
        dirty |= u8_field(
            ui,
            ("tm-type", side, kind),
            "type",
            &mut motor.type_,
            0..=255,
        );
        dirty |= u8_field(ui, ("tm-min", side, kind), "min", &mut motor.min, 0..=255);
        dirty |= u8_field(ui, ("tm-max", side, kind), "max", &mut motor.max, 0..=255);
        dirty |= u8_field(
            ui,
            ("tm-filter", side, kind),
            "filter",
            &mut motor.filter,
            0..=255,
        );
        dirty |= u8_field(
            ui,
            ("tm-vibr", side, kind),
            "vibr",
            &mut motor.vibr_limit,
            0..=255,
        );
        dirty |= u8_field(
            ui,
            ("tm-scale", side, kind),
            "scale",
            &mut motor.scale,
            0..=255,
        );
        dirty |= u8_field(
            ui,
            ("tm-time", side, kind),
            "time",
            &mut motor.time_limit,
            0..=255,
        );
    });
    dirty
}

fn motion_card(ui: &mut Ui, config: &mut ControllerConfig) -> bool {
    let mut dirty = false;
    section_card(ui, "Motion", |ui| {
        let motion: &mut MotionConfig = &mut config.motion;
        ui.horizontal_wrapped(|ui| {
            dirty |= u8_field(ui, "motion-map", "map type", &mut motion.map_type, 0..=255);
            dirty |= key_field(ui, "motion-open", "open key", &mut motion.open_key_id);
            dirty |= u8_field(
                ui,
                "motion-method",
                "open method",
                &mut motion.open_method,
                0..=255,
            );
            dirty |= u8_field(ui, "motion-zero", "zero", &mut motion.zero, 0..=255);
            dirty |= u8_field(
                ui,
                "motion-sens",
                "sensitivity",
                &mut motion.sensitivity,
                0..=255,
            );
            dirty |= u8_field(
                ui,
                "motion-sens-y",
                "sensitivity Y",
                &mut motion.sensitivity_y,
                0..=255,
            );
            dirty |= u8_field(ui, "motion-mode", "mode", &mut motion.mode, 0..=255);
            dirty |= key_field(ui, "motion-ext", "ext key", &mut motion.ext_key_id);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Curve").size(11.0).color(TEXT_DIM));
            dirty |= u8_field(
                ui,
                "motion-curve-zero",
                "zero",
                &mut motion.curve.zero,
                0..=255,
            );
            dirty |= u8_field(
                ui,
                "motion-curve-p0x",
                "p0x",
                &mut motion.curve.p0x,
                0..=255,
            );
            dirty |= u8_field(
                ui,
                "motion-curve-p0y",
                "p0y",
                &mut motion.curve.p0y,
                0..=255,
            );
            dirty |= u8_field(
                ui,
                "motion-curve-p1x",
                "p1x",
                &mut motion.curve.p1x,
                0..=255,
            );
            dirty |= u8_field(
                ui,
                "motion-curve-p1y",
                "p1y",
                &mut motion.curve.p1y,
                0..=255,
            );
            dirty |= u8_field(
                ui,
                "motion-curve-end",
                "end",
                &mut motion.curve.end,
                0..=255,
            );
        });
    });
    dirty
}

fn vibration_card(ui: &mut Ui, config: &mut ControllerConfig) -> bool {
    let mut dirty = false;
    section_card(ui, "Vibration", |ui| {
        if ui
            .checkbox(&mut config.vibration.main_switch, "Motors enabled")
            .changed()
        {
            dirty = true;
        }
        for (side, motor) in [
            ("Left", &mut config.vibration.left),
            ("Right", &mut config.vibration.right),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(side).size(11.0).color(TEXT_DIM));
                dirty |= u8_field(ui, ("vib-type", side), "type", &mut motor.type_, 0..=255);
                dirty |= u8_field(ui, ("vib-min", side), "min", &mut motor.min, 0..=255);
                dirty |= u8_field(ui, ("vib-max", side), "max", &mut motor.max, 0..=255);
                dirty |= u8_field(ui, ("vib-scale", side), "scale", &mut motor.scale, 0..=255);
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Trigger motors").size(11.0).color(TEXT_DIM));
            if ui
                .checkbox(
                    &mut config.trigger_motors.main_switch,
                    "Trigger motors enabled",
                )
                .changed()
            {
                dirty = true;
            }
        });
        for (side, motor) in [
            ("Left", &mut config.trigger_motors.left),
            ("Right", &mut config.trigger_motors.right),
        ] {
            for (kind, set) in [("Line", &mut motor.line), ("Micro", &mut motor.micro)] {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("{side} {kind}"))
                            .size(11.0)
                            .color(TEXT_DIM),
                    );
                    dirty |= u8_field(
                        ui,
                        ("vib-tm-type", side, kind),
                        "type",
                        &mut set.type_,
                        0..=255,
                    );
                    dirty |= u8_field(ui, ("vib-tm-min", side, kind), "min", &mut set.min, 0..=255);
                    dirty |= u8_field(ui, ("vib-tm-max", side, kind), "max", &mut set.max, 0..=255);
                    dirty |= u8_field(
                        ui,
                        ("vib-tm-filter", side, kind),
                        "filter",
                        &mut set.filter,
                        0..=255,
                    );
                    dirty |= u8_field(
                        ui,
                        ("vib-tm-vibr", side, kind),
                        "vibr",
                        &mut set.vibr_limit,
                        0..=255,
                    );
                    dirty |= u8_field(
                        ui,
                        ("vib-tm-scale", side, kind),
                        "scale",
                        &mut set.scale,
                        0..=255,
                    );
                    dirty |= u8_field(
                        ui,
                        ("vib-tm-time", side, kind),
                        "time",
                        &mut set.time_limit,
                        0..=255,
                    );
                });
            }
        }
    });
    dirty
}

fn macros_card(ui: &mut Ui, config: &mut ControllerConfig) -> bool {
    let mut dirty = false;
    section_card(ui, "Macros", |ui| {
        let mut remove = None;
        for (index, macro_) in config.macros.iter_mut().enumerate() {
            egui::Frame::new()
                .fill(CARD)
                .stroke(egui::Stroke::new(1.0_f32, crate::BORDER))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(format!("Macro {}", index + 1)).strong());
                        dirty |= key_field(ui, ("macro-btn", index), "button", &mut macro_.button);
                        dirty |= u8_field(
                            ui,
                            ("macro-trigger", index),
                            "trigger",
                            &mut macro_.trigger_type,
                            0..=255,
                        );
                        if ui.small_button("Remove").clicked() {
                            remove = Some(index);
                        }
                    });
                    let mut remove_step = None;
                    for (step_index, step) in macro_.steps.iter_mut().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("{}.", step_index + 1))
                                    .size(11.0)
                                    .color(TEXT_DIM),
                            );
                            dirty |= u16_field(
                                ui,
                                ("macro-step-time", index, step_index),
                                "time ms",
                                &mut step.time_ms,
                                0..=u16::MAX,
                            );
                            dirty |= key_field(
                                ui,
                                ("macro-step-btn", index, step_index),
                                "key",
                                &mut step.button,
                            );
                            let mut pressed = step.state != 0;
                            if ui.checkbox(&mut pressed, "press").changed() {
                                step.state = u8::from(pressed);
                                dirty = true;
                            }
                            if ui.small_button("x").clicked() {
                                remove_step = Some(step_index);
                            }
                        });
                    }
                    if let Some(step_index) = remove_step {
                        macro_.steps.remove(step_index);
                        dirty = true;
                    }
                    if ui.small_button("Add step").clicked() {
                        macro_.steps.push(MacroStep {
                            time_ms: 50,
                            button: 4,
                            state: 1,
                        });
                        dirty = true;
                    }
                });
            ui.add_space(6.0);
        }
        if let Some(index) = remove {
            config.macros.remove(index);
            dirty = true;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(config.macros.len() < 5, egui::Button::new("Add macro"))
                .clicked()
            {
                config.macros.push(Macro {
                    button: 18,
                    trigger_type: 1,
                    steps: Vec::new(),
                });
                dirty = true;
            }
            if config.macros.is_empty() {
                ui.label(
                    RichText::new("No macros on this profile.")
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
            }
        });
    });
    dirty
}

fn led_card(ui: &mut Ui, led: &mut LedConfigV2) -> bool {
    let mut dirty = false;
    section_card(ui, "Lighting", |ui| {
        ui.label(
            RichText::new("Advanced lighting is stored separately for this profile slot.")
                .size(11.0)
                .color(TEXT_MUTED),
        );
        ui.horizontal_wrapped(|ui| {
            dirty |= u8_field(ui, "led-mode", "mode", &mut led.led_mode, 0..=255);
            dirty |= u8_field(
                ui,
                "led-bright",
                "brightness",
                &mut led.light_scale,
                0..=255,
            );
            dirty |= u8_field(
                ui,
                "led-loop-start",
                "loop start",
                &mut led.loop_start,
                0..=255,
            );
            dirty |= u8_field(ui, "led-loop-end", "loop end", &mut led.loop_end, 0..=255);
            dirty |= u8_field(
                ui,
                "led-loop-time",
                "loop time",
                &mut led.loop_time,
                0..=255,
            );
        });
        let mut set_all = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("All units").size(11.0).color(TEXT_DIM));
            let mut color = [
                led.groups[0].units[0].r,
                led.groups[0].units[0].g,
                led.groups[0].units[0].b,
            ];
            if ui.color_edit_button_srgb(&mut color).changed() {
                set_all = Some(Rgb::new(color[0], color[1], color[2]));
            }
        });
        if let Some(color) = set_all {
            led.set_all(color);
            dirty = true;
        }
        egui::CollapsingHeader::new("Per-unit colors")
            .id_salt("flydigi-led-units")
            .show(ui, |ui| {
                for group in 0..LED_GROUPS {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{group:02}"))
                                .size(10.0)
                                .color(TEXT_DIM),
                        );
                        for unit in 0..LED_UNITS_PER_GROUP {
                            let rgb = &mut led.groups[group].units[unit];
                            let mut color = [rgb.r, rgb.g, rgb.b];
                            if ui
                                .color_edit_button_srgb(&mut color)
                                .on_hover_text(format!("Group {group}, unit {unit}"))
                                .changed()
                            {
                                *rgb = Rgb::new(color[0], color[1], color[2]);
                                dirty = true;
                            }
                        }
                    });
                }
            });
    });
    dirty
}

fn key_field(ui: &mut Ui, id: impl std::hash::Hash, label: &str, value: &mut u8) -> bool {
    let mut changed = false;
    ui.label(RichText::new(label).size(11.0).color(TEXT_DIM));
    ComboBox::from_id_salt(id)
        .width(90.0)
        .selected_text(key_label(*value))
        .show_ui(ui, |ui| {
            for (index, name) in KEY_NAMES.iter().enumerate() {
                if ui.selectable_label(*value == index as u8, *name).clicked()
                    && *value != index as u8
                {
                    *value = index as u8;
                    changed = true;
                }
            }
        });
    changed
}

fn key_label(id: u8) -> String {
    KEY_NAMES
        .get(id as usize)
        .map(|name| (*name).to_string())
        .unwrap_or_else(|| format!("ID {id}"))
}

fn u8_field(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    label: &str,
    value: &mut u8,
    range: std::ops::RangeInclusive<u8>,
) -> bool {
    ui.label(RichText::new(label).size(11.0).color(TEXT_DIM));
    ui.push_id(id, |ui| {
        ui.add(DragValue::new(value).range(range.clone()).speed(0.4))
            .changed()
    })
    .inner
}

fn u16_field(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    label: &str,
    value: &mut u16,
    range: std::ops::RangeInclusive<u16>,
) -> bool {
    ui.label(RichText::new(label).size(11.0).color(TEXT_DIM));
    ui.push_id(id, |ui| {
        ui.add(DragValue::new(value).range(range.clone()).speed(1.0))
            .changed()
    })
    .inner
}
