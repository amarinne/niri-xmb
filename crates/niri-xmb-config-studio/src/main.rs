//! Native editor for niri-xmb TOML.
//!
//! Left navigation selects a section, the command bar loads, validates and
//! saves, and the popup and keyboard pages show live renderer and Niri keybind
//! state alongside their editors. The controller editor map also reflects live input when available. The
//! editor loads the real schema through
//! `niri-xmb config-json`, writes only changed paths through `toml_edit`,
//! validates with `config-check`, and saves atomically. It does not talk to the
//! daemon except through the existing `restart` command after an explicit Save
//! & Restart.

mod bindings;
mod controller;
mod i18n;
mod keymap;
mod live;
mod model;
mod single_instance;
mod validation;
mod widgets;

use anyhow::{Context, Result};
use eframe::egui;
use egui::{
    Align, Align2, Color32, ColorImage, ComboBox, CursorIcon, FontId, Key, Layout, Modifiers, Pos2,
    Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2,
};
use niri_xmb::config::{Config, ConfigLengthKind};
use niri_xmb::preview::{
    PopupPreview, PreviewFrame, PreviewSelection, PreviewTarget, snapshot_from_json,
};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const DEFAULT_CONFIG: &str = "~/.config/niri-xmb/config.toml";

const BG: Color32 = Color32::from_rgb(16, 18, 22);
const PANEL: Color32 = Color32::from_rgb(20, 23, 28);
const CARD: Color32 = Color32::from_rgb(25, 29, 35);
const FIELD_BG: Color32 = Color32::from_rgb(13, 15, 19);
const BORDER: Color32 = Color32::from_rgb(42, 48, 58);
const NAV_SELECTED: Color32 = Color32::from_rgb(33, 42, 58);
const ACCENT: Color32 = Color32::from_rgb(116, 162, 255);
const TEXT: Color32 = Color32::from_rgb(226, 231, 240);
const TEXT_MUTED: Color32 = Color32::from_rgb(142, 151, 166);
const TEXT_DIM: Color32 = Color32::from_rgb(100, 109, 124);
const OK: Color32 = Color32::from_rgb(118, 196, 146);
const WARN: Color32 = Color32::from_rgb(230, 170, 70);
const ERROR: Color32 = Color32::from_rgb(232, 112, 112);
const WIDGET_INACTIVE_BG: Color32 = Color32::from_rgb(32, 37, 45);
const WIDGET_HOVERED_BG: Color32 = Color32::from_rgb(42, 49, 60);
const WIDGET_ACTIVE_BG: Color32 = Color32::from_rgb(46, 56, 72);

// Keep the common snappy setup easy to reach. Paired text editors still
// accept every value permitted by the daemon validator.
const TIMING_SLIDER_MIN_MS: u64 = 25;
const TIMING_SLIDER_MAX_MS: u64 = 300;
const TIMING_SLIDER_STEP_MS: u64 = 5;
const ANIMATION_SLIDER_MIN_MS: f64 = TIMING_SLIDER_MIN_MS as f64;
const ANIMATION_SLIDER_MAX_MS: f64 = TIMING_SLIDER_MAX_MS as f64;
const ANIMATION_SLIDER_STEP_MS: f64 = TIMING_SLIDER_STEP_MS as f64;

const _: () = {
    assert!(TIMING_SLIDER_MIN_MS <= 50);
    assert!(TIMING_SLIDER_MAX_MS >= 200);
    assert!(ANIMATION_SLIDER_STEP_MS == 5.0);
};

const ACTIONS: &[&str] = &[
    "pointer.left",
    "pointer.right",
    "pointer.middle",
    "pointer.back",
    "pointer.forward",
    "pointer.move-up",
    "pointer.move-down",
    "pointer.move-left",
    "pointer.move-right",
    "pointer.scroll-up",
    "pointer.scroll-down",
    "xmb.open",
    "niri.focus-workspace-prev",
    "niri.focus-workspace-next",
    "niri.focus-window-prev",
    "niri.focus-window-next",
    "niri.move-window-workspace-prev",
    "niri.move-window-workspace-next",
    "niri.move-column-left",
    "niri.move-column-right",
    "niri.focus-monitor-prev",
    "niri.focus-monitor-next",
    "niri.move-window-monitor-prev",
    "niri.move-window-monitor-next",
    "niri.toggle-overview",
    "niri.close-window",
    "key.esc",
    "key.enter",
    "key.space",
    "key.tab",
    "key.leftctrl",
    "key.leftshift",
    "key.leftalt",
    "key.leftmeta",
    "key.backspace",
    "key.delete",
    "key.up",
    "key.down",
    "key.left",
    "key.right",
    "key.f1",
    "key.f2",
    "key.f3",
    "key.f4",
    "key.f5",
    "key.f6",
    "key.f7",
    "key.f8",
    "key.f9",
    "key.f10",
    "key.f11",
    "key.f12",
    "key.a",
    "key.b",
    "key.c",
    "key.d",
    "key.e",
    "key.f",
    "key.g",
    "key.h",
    "key.i",
    "key.j",
    "key.k",
    "key.l",
    "key.m",
    "key.n",
    "key.o",
    "key.p",
    "key.q",
    "key.r",
    "key.s",
    "key.t",
    "key.u",
    "key.v",
    "key.w",
    "key.x",
    "key.y",
    "key.z",
];
const XMB_ACTIONS: &[&str] = &[
    "up", "down", "left", "right", "tab", "back", "confirm", "close", "open",
];

const GEOMETRY_FIELDS: &[(&str, &str, f64, f64, f64)] = &[
    ("style.panel_radius", "Panel radius", 0.0, 64.0, 0.5),
    ("style.radius", "Small radius", 0.0, 64.0, 0.5),
    ("style.border_width", "Border width", 0.0, 8.0, 0.1),
    ("style.dim_alpha", "Dim alpha", 0.0, 1.0, 0.01),
    ("style.panel_padding", "Panel padding", 0.0, 64.0, 0.5),
    ("style.gap", "Gap", 0.0, 64.0, 0.5),
    ("style.canvas_gap", "Canvas gap", 0.0, 64.0, 0.5),
    ("style.column_gap", "Column gap", 0.0, 64.0, 0.5),
    ("style.stack_gap", "Stack gap", 0.0, 64.0, 0.5),
    ("style.row_gap", "Row gap", 0.0, 64.0, 0.5),
    ("style.shadow_offset", "Shadow offset", -32.0, 32.0, 0.5),
    ("style.shadow_spread", "Shadow spread", 0.0, 32.0, 0.5),
    ("style.empty_dot_radius", "Empty dot", 0.0, 16.0, 0.5),
    ("style.label_font_size", "Label size", 1.0, 32.0, 0.5),
    ("style.title_font_size", "Title size", 1.0, 32.0, 0.5),
    ("style.urgent_ring_width", "Urgent ring", 0.0, 8.0, 0.1),
    (
        "style.urgent_ring_padding",
        "Urgent padding",
        0.0,
        16.0,
        0.1,
    ),
    ("style.urgent_glow_spread", "Urgent spread", 0.0, 32.0, 0.1),
    ("style.urgent_glow_alpha", "Urgent alpha", 0.0, 1.0, 0.01),
    ("style.urgent_badge_radius", "Urgent badge", 0.0, 16.0, 0.1),
];

use controller::{ControllerTab, Template};
use live::{GamepadLiveView, LiveState, spawn_live};
use model::{
    COLOR_FIELDS, Consumer, ConsumerSource, DirectionBind, Patch, array_len, compute_patch,
    default_niri_xmb, defaults, expand_home, get_path, load_config, map_len, restart,
    set_json_path, validate_patch,
};
use widgets::{NumericSpec, field_row_path, input_width, numeric_slider, section_card};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Controller,
    Popup,
    Keyboard,
}

impl Section {
    const ALL: [(Section, &'static str); 3] = [
        (Self::Controller, "Controller"),
        (Self::Popup, "Popup"),
        (Self::Keyboard, "Keyboard"),
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Controller => "Controller",
            Self::Popup => "Popup",
            Self::Keyboard => "Keyboard",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Controller => "Device, pointer, bindings, layers",
            Self::Popup => "Panel, behavior, peek, animation, theme, colors, bars",
            Self::Keyboard => "Niri keybinds and live input",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum PopupTab {
    #[default]
    PanelPlacements,
    BehaviorPeekAnimation,
    Theme,
    Bars,
}

impl PopupTab {
    const ALL: [Self; 4] = [
        Self::PanelPlacements,
        Self::BehaviorPeekAnimation,
        Self::Theme,
        Self::Bars,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::PanelPlacements => "Panel & Placements",
            Self::BehaviorPeekAnimation => "Behavior, Peek & Animation",
            Self::Theme => "Theme & Colors",
            Self::Bars => "Bars",
        }
    }
}

/// A source change waiting for the user to confirm replacing bindings that
/// already hold unrelated actions, or removing binds from other Navi maps.
#[derive(Clone, Debug)]
struct SourcePrompt {
    consumer: Consumer,
    source: ConsumerSource,
    stick: Option<&'static str>,
    map_path: String,
    /// Codes in the active map that would be overwritten and their actions.
    replacements: Vec<DirectionBind>,
    /// Direction binds in other Navi maps (base + layers).
    cross: Vec<DirectionBind>,
}

impl Drop for StudioApp {
    fn drop(&mut self) {
        self.live_stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.live_thread.take() {
            let _ = handle.join();
        }
    }
}

struct StudioApp {
    niri_xmb: PathBuf,
    config_path: String,
    model: Value,
    loaded: Value,
    history_undo: Vec<Value>,
    history_redo: Vec<Value>,
    history_cursor: Value,
    sha256: String,
    section: Section,
    show_changes: bool,
    show_candidate: bool,
    template: Template,
    selected: &'static str,
    context: String,
    controller_tab: ControllerTab,
    popup_tab: PopupTab,
    source_prompt: Option<SourcePrompt>,
    error: String,
    candidate: String,
    hot_save: bool,
    selected_point: Option<usize>,
    live: Arc<Mutex<LiveState>>,
    live_stop: Arc<AtomicBool>,
    live_thread: Option<JoinHandle<()>>,
    xbox_texture: Option<TextureHandle>,
    ds4_texture: Option<TextureHandle>,
    preview: Option<PopupPreview>,
    preview_texture: Option<TextureHandle>,
    preview_frame: Option<PreviewFrame>,
    preview_key: String,
    preview_texture_generation: u64,
    preview_hover: Option<PreviewTarget>,
    preview_selection: Option<PreviewSelection>,
    preview_selection_at: Instant,
    /// Local-only urgent styling simulation for the live preview.
    preview_urgent: bool,
    /// Text buffers keep typed precision and invalid input visible between
    /// frames while the JSON model stores validated numeric values.
    numeric_text: HashMap<String, String>,
    keymap: keymap::NiriKeymap,
    keymap_at: Instant,
    keymap_search: String,
    keymap_selected: Option<String>,
    field_errors: Vec<validation::FieldError>,
    validated_model: Value,
    validated_path: String,
}

impl StudioApp {
    fn new(cc: &eframe::CreationContext<'_>, config: PathBuf, niri_xmb: PathBuf) -> Self {
        configure(&cc.egui_ctx);
        let mut app = Self {
            niri_xmb: niri_xmb.clone(),
            config_path: config.display().to_string(),
            model: Value::Null,
            loaded: Value::Null,
            history_undo: Vec::new(),
            history_redo: Vec::new(),
            history_cursor: Value::Null,
            sha256: String::new(),
            section: Section::Controller,
            show_changes: false,
            show_candidate: false,
            template: Template::Xbox,
            selected: Template::Xbox.default_control(),
            context: "base".to_string(),
            controller_tab: ControllerTab::Bindings,
            popup_tab: PopupTab::PanelPlacements,
            source_prompt: None,
            error: String::new(),
            candidate: String::new(),
            hot_save: false,
            selected_point: None,
            live: Arc::new(Mutex::new(LiveState::default())),
            live_stop: Arc::new(AtomicBool::new(false)),
            live_thread: None,
            xbox_texture: None,
            ds4_texture: None,
            preview: None,
            preview_texture: None,
            preview_frame: None,
            preview_key: String::new(),
            preview_texture_generation: 0,
            preview_hover: None,
            preview_selection: None,
            preview_selection_at: Instant::now(),
            preview_urgent: false,
            numeric_text: HashMap::new(),
            keymap: keymap::NiriKeymap::load_default(),
            keymap_at: Instant::now(),
            keymap_search: String::new(),
            keymap_selected: None,
            field_errors: Vec::new(),
            validated_model: Value::Null,
            validated_path: String::new(),
        };
        app.live_thread = Some(spawn_live(
            cc.egui_ctx.clone(),
            niri_xmb,
            Arc::clone(&app.live),
            Arc::clone(&app.live_stop),
        ));
        app.load();
        app
    }

    fn ensure_textures(&mut self, ctx: &egui::Context) {
        if self.xbox_texture.is_none() {
            self.xbox_texture = load_texture(ctx, Template::Xbox);
        }
        if self.ds4_texture.is_none() {
            self.ds4_texture = load_texture(ctx, Template::Ds4);
        }
    }

    fn load(&mut self) {
        self.source_prompt = None;
        let result = load_config(&self.niri_xmb, &json!({"path": self.config_path}));
        if result["ok"] != true {
            self.model = Value::Null;
            self.loaded = Value::Null;
            self.sha256.clear();
            self.numeric_text.clear();
            self.candidate.clear();
            self.error = result["error"]
                .as_str()
                .unwrap_or("load failed")
                .to_string();
            self.show_changes = false;
            self.show_candidate = false;
            return;
        }
        self.model = result["config"].clone();
        self.loaded = self.model.clone();
        self.history_undo.clear();
        self.history_redo.clear();
        self.history_cursor = self.model.clone();
        self.sha256 = result["sha256"].as_str().unwrap_or("").to_string();
        self.config_path = result["path"]
            .as_str()
            .unwrap_or(&self.config_path)
            .to_string();
        self.error.clear();
        self.numeric_text.clear();
        self.candidate.clear();
        self.show_changes = false;
        self.show_candidate = false;
    }

    fn dirty(&self) -> bool {
        self.model != Value::Null && self.model != self.loaded
    }

    /// Recompute inline field errors from the current model. Runs once per
    /// frame; the daemon validator is the single source of truth.
    fn refresh_validation(&mut self) {
        if self.validated_model == self.model && self.validated_path == self.config_path {
            return;
        }
        self.validated_model = self.model.clone();
        self.validated_path = self.config_path.clone();
        self.field_errors = validation::field_errors(&self.model);
        if let Some(theme) = get_path(&self.model, "theme").and_then(Value::as_str)
            && let Some(message) = validation::theme_error(theme, &self.config_path)
            && !self.field_errors.iter().any(|error| error.path == "theme")
        {
            self.field_errors.push(validation::FieldError {
                path: "theme".to_string(),
                message,
            });
        }
        // Field errors are rendered beside their inputs. Do not repeat them
        // in the global banner, which is reserved for unattributed failures.
        if let Some(error) = self.field_errors.iter().find(|error| error.path.is_empty()) {
            self.error = error.message.clone();
        } else if !self.field_errors.is_empty() {
            self.error.clear();
        }
    }

    fn field_error(&self, path: &str) -> Option<&str> {
        self.field_errors
            .iter()
            .find(|error| error.path == path || error.path.starts_with(&format!("{path}.")))
            .map(|error| error.message.as_str())
    }

    fn show_field_error(&self, ui: &mut Ui, path: &str) {
        if let Some(message) = self.field_error(path) {
            ui.label(RichText::new(message).size(10.0).color(ERROR));
        }
    }

    fn show_exact_field_error(&self, ui: &mut Ui, path: &str) {
        if let Some(error) = self.field_errors.iter().find(|error| error.path == path) {
            ui.label(RichText::new(&error.message).size(10.0).color(ERROR));
        }
    }

    fn show_errors_for_prefix(&self, ui: &mut Ui, path: &str) {
        for error in &self.field_errors {
            if error.path == path || error.path.starts_with(&format!("{path}.")) {
                ui.label(RichText::new(&error.message).size(10.0).color(ERROR));
            }
        }
    }

    /// Gate Validate/Save on inline errors so the daemon validator is a
    /// backstop, not the first place a bad field is reported.
    fn inline_error(&mut self) -> Option<String> {
        self.refresh_validation();
        if self.field_errors.is_empty() {
            return None;
        }
        let first = self.field_errors[0].message.clone();
        Some(if self.field_errors.len() > 1 {
            format!(
                "{first} (+{} more invalid fields)",
                self.field_errors.len() - 1
            )
        } else {
            first
        })
    }

    fn output_seed(&self, list_path: &str) -> String {
        let used = get_path(&self.model, list_path)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("output").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let live_outputs = self
            .live
            .lock()
            .ok()
            .and_then(|live| snapshot_from_json(&live.snapshot))
            .map(|snapshot| snapshot.outputs.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        validation::output_seed(&used, &live_outputs)
    }

    /// Capture one completed UI edit. Field editors mutate `model` directly;
    /// comparing once per frame keeps history centralized and groups a drag
    /// or text edit into a single useful step.
    fn sync_history(&mut self) {
        if self.model != self.history_cursor {
            self.history_undo.push(self.history_cursor.clone());
            if self.history_undo.len() > 50 {
                self.history_undo.remove(0);
            }
            self.history_cursor = self.model.clone();
            self.history_redo.clear();
            if self.hot_save {
                self.save(true);
            }
        }
    }

    fn undo(&mut self) {
        if let Some(previous) = self.history_undo.pop() {
            self.history_redo.push(self.model.clone());
            self.model = previous;
            self.history_cursor = self.model.clone();
            self.candidate.clear();
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.history_redo.pop() {
            self.history_undo.push(self.model.clone());
            self.model = next;
            self.history_cursor = self.model.clone();
            self.candidate.clear();
        }
    }

    fn patch(&self) -> Patch {
        compute_patch(&self.loaded, &self.model)
    }

    fn validate(&mut self) {
        if self.model == Value::Null {
            return;
        }
        if self.inline_error().is_some() {
            return;
        }
        if let Some(error) = self.trigger_points_error() {
            self.error = error;
            return;
        }
        let patch = self.patch();
        if patch.is_empty() {
            self.error.clear();
            self.candidate.clear();
            return;
        }
        let result = validate_patch(
            &self.niri_xmb,
            &json!({
                "path": self.config_path,
                "sha256": self.sha256,
                "patch": patch.to_json()
            }),
            false,
        );
        if result["ok"] == true {
            self.error.clear();
            self.candidate = result["candidate"].as_str().unwrap_or("").to_string();
        } else {
            self.error = result["error"]
                .as_str()
                .unwrap_or("validation failed")
                .to_string();
            self.candidate = result["candidate"].as_str().unwrap_or("").to_string();
        }
    }

    fn save(&mut self, restart_after: bool) {
        if self.model == Value::Null {
            return;
        }
        if self.inline_error().is_some() {
            return;
        }
        if let Some(error) = self.trigger_points_error() {
            self.error = error;
            return;
        }
        let patch = self.patch();
        if patch.is_empty() {
            return;
        }
        let result = validate_patch(
            &self.niri_xmb,
            &json!({
                "path": self.config_path,
                "sha256": self.sha256,
                "patch": patch.to_json()
            }),
            true,
        );
        if result["ok"] != true {
            self.error = result["error"]
                .as_str()
                .unwrap_or("save failed")
                .to_string();
            self.candidate = result["candidate"].as_str().unwrap_or("").to_string();
            return;
        }
        self.loaded = self.model.clone();
        self.sha256 = result["sha256"].as_str().unwrap_or("").to_string();
        self.candidate = result["candidate"].as_str().unwrap_or("").to_string();
        self.error.clear();
        self.show_changes = false;
        self.show_candidate = false;
        if restart_after {
            let result = restart(&self.niri_xmb, &json!({"path": self.config_path}));
            if result["ok"] != true {
                self.error = result["error"]
                    .as_str()
                    .unwrap_or("restart failed")
                    .to_string();
            }
        }
    }

    fn command_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("command-bar")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                let wide = ui.available_width() >= 760.0;
                if wide {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("niri-xmb").size(15.0).strong());
                        ui.label(RichText::new("Config").size(10.5).color(TEXT_DIM));
                        ui.add_space(8.0);
                        let path_width = (ui.available_width() - 390.0).clamp(140.0, 620.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.config_path)
                                .desired_width(path_width)
                                .hint_text("~/.config/niri-xmb/config.toml"),
                        );
                        if tt(ui.button("Load"), "ui.action.load").clicked() {
                            self.load();
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("niri-xmb").size(15.0).strong());
                    });
                    ui.horizontal(|ui| {
                        let path_width = (ui.available_width() - 58.0).max(80.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.config_path)
                                .desired_width(path_width)
                                .hint_text("~/.config/niri-xmb/config.toml"),
                        );
                        if tt(ui.button("Load"), "ui.action.load").clicked() {
                            self.load();
                        }
                    });
                }
            });
    }

    fn action_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("action-bar")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                if ui.available_width() >= 900.0 {
                    ui.horizontal(|ui| {
                        self.action_status(ui);
                        ui.separator();
                        self.action_buttons(ui);
                    });
                } else {
                    self.action_status(ui);
                    ui.horizontal_wrapped(|ui| {
                        self.action_buttons(ui);
                    });
                }
                if self.show_changes {
                    ui.separator();
                    self.changes_drawer(ui);
                }
            });
    }

    fn action_status(&self, ui: &mut Ui) {
        let dot = if !self.error.is_empty() || !self.field_errors.is_empty() {
            ERROR
        } else if !self.patch().is_empty() {
            WARN
        } else {
            OK
        };
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.5, dot);
    }

    fn action_buttons(&mut self, ui: &mut Ui) {
        let dirty = self.dirty() && self.field_errors.is_empty();
        let can_undo = !self.history_undo.is_empty();
        let can_redo = !self.history_redo.is_empty();
        if history_icon_button(ui, can_undo, false, "ui.action.undo").clicked() {
            self.undo();
        }
        if history_icon_button(ui, can_redo, true, "ui.action.redo").clicked() {
            self.redo();
        }
        ui.separator();
        if tt(
            ui.selectable_label(self.show_changes, "☷ Changes"),
            "ui.action.changes",
        )
        .clicked()
        {
            self.show_changes = !self.show_changes;
        }
        if tt(
            ui.add_enabled(self.model != Value::Null, egui::Button::new("✓ Validate")),
            "ui.action.validate",
        )
        .clicked()
        {
            self.validate();
        }
        let hot_save_changed = ui
            .checkbox(&mut self.hot_save, "Hot save")
            .on_hover_text("Automatically save and restart after each valid edit")
            .changed();
        if hot_save_changed && self.hot_save && dirty {
            self.save(true);
        }
        if tt(
            ui.add_enabled(dirty, egui::Button::new("Save")),
            "ui.action.save_restart",
        )
        .clicked()
        {
            self.save(true);
        }
    }

    fn changes_drawer(&mut self, ui: &mut Ui) {
        let patch = self.patch();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Pending changes").size(11.0).strong());
            if !self.candidate.is_empty() {
                if ui
                    .selectable_label(self.show_candidate, "View TOML")
                    .clicked()
                {
                    self.show_candidate = !self.show_candidate;
                }
                if tt(ui.small_button("Copy TOML"), "ui.action.copy_toml").clicked() {
                    ui.ctx().copy_text(self.candidate.clone());
                }
            }
        });
        if !patch.is_empty() {
            ScrollArea::vertical()
                .id_salt("patch-paths")
                .max_height(100.0)
                .show(ui, |ui| {
                    for path in patch.set.keys() {
                        ui.label(
                            RichText::new(format!("set    {path}"))
                                .monospace()
                                .size(9.5),
                        );
                    }
                    for path in &patch.remove {
                        ui.label(
                            RichText::new(format!("remove {path}"))
                                .monospace()
                                .size(9.5),
                        );
                    }
                });
        }
        if self.show_candidate && !self.candidate.is_empty() {
            let mut candidate = self.candidate.clone();
            ui.add(
                egui::TextEdit::multiline(&mut candidate)
                    .code_editor()
                    .desired_rows(10)
                    .interactive(false),
            );
        }
    }

    fn nav_rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("nav-rail")
            .exact_width(184.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(10, 12))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                    ui.painter().rect_filled(rect, 2.0, ACCENT);
                    ui.label(RichText::new("niri-xmb").size(16.0).strong());
                });
                ui.label(RichText::new("Config studio").size(10.5).color(TEXT_DIM));
                ui.add_space(14.0);
                for (section, label) in Section::ALL {
                    if nav_item(ui, self.section == section, label).clicked() {
                        self.section = section;
                    }
                    ui.add_space(2.0);
                }
            });
    }

    fn nav_strip(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("nav-strip")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (section, label) in Section::ALL {
                        if ui
                            .selectable_label(self.section == section, label)
                            .clicked()
                        {
                            self.section = section;
                        }
                    }
                });
            });
    }

    fn error_banner(&mut self, ui: &mut Ui) {
        if self.error.is_empty() {
            return;
        }
        egui::Frame::new()
            .fill(Color32::from_rgb(44, 25, 28))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(94, 44, 50)))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Error").strong().color(ERROR));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if tt(ui.small_button("Dismiss"), "ui.action.dismiss").clicked() {
                            self.error.clear();
                        }
                    });
                });
                ui.label(
                    RichText::new(&self.error)
                        .size(11.5)
                        .color(Color32::from_rgb(240, 190, 190)),
                );
            });
        ui.add_space(8.0);
    }

    fn content(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                self.error_banner(ui);
                ScrollArea::vertical()
                    .id_salt("section-scroll")
                    .scroll_source(egui::containers::scroll_area::ScrollSource {
                        drag: false,
                        ..Default::default()
                    })
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match self.section {
                            Section::Controller => self.controller_section(ui),
                            Section::Popup => self.popup_section(ui),
                            Section::Keyboard => self.keyboard_section(ui),
                        }
                        ui.add_space(24.0);
                    });
            });
    }

    fn section_header(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.section.title()).size(20.0).strong());
            ui.add_space(2.0);
            ui.label(
                RichText::new(self.section.hint())
                    .size(11.0)
                    .color(TEXT_DIM),
            );
        });
        ui.add_space(10.0);
    }

    // -- Navi source flow --------------------------------------------------

    fn trigger_points_error(&self) -> Option<String> {
        let deadzone = get_path(&self.model, "gamepad.navi.pointer.trigger_deadzone")
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let points = self.trigger_points();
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

    /// Configured speed input axis name; the daemon owns the defaults.
    fn trigger_axis(&self, key: &str) -> String {
        get_path(&self.model, &format!("gamepad.navi.pointer.{key}"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| match key {
                "decel_axis" => defaults::decel_axis(),
                _ => defaults::accel_axis(),
            })
    }

    fn trigger_points(&self) -> Vec<CurvePoint> {
        get_path(&self.model, "gamepad.navi.pointer.trigger_points")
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

    fn set_trigger_points(&mut self, points: &[CurvePoint]) {
        let mut points = points.to_vec();
        points.sort_by(|a, b| a.pull.total_cmp(&b.pull));
        let values = points
            .iter()
            .map(|point| json!({"pull": point.pull, "output": point.output}))
            .collect::<Vec<_>>();
        set_json_path(
            &mut self.model,
            "gamepad.navi.pointer.trigger_points",
            Value::Array(values),
        );
        if self
            .selected_point
            .is_some_and(|index| index >= points.len())
        {
            self.selected_point = None;
        }
    }

    fn add_trigger_point(&mut self) {
        let points = self.trigger_points();
        if points.len() >= 5 {
            return;
        }
        let deadzone = get_path(&self.model, "gamepad.navi.pointer.trigger_deadzone")
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let curve = get_path(&self.model, "gamepad.navi.pointer.trigger_curve")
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
        self.selected_point = next.iter().position(|point| point.pull == pull);
        self.set_trigger_points(&next);
    }

    fn trigger_deadzone_field(&mut self, ui: &mut Ui) {
        let points = self.trigger_points();
        let max = points
            .first()
            .map(|point| (point.pull - 0.10).max(0.0))
            .unwrap_or(0.9)
            .min(0.9);
        let mut value = get_path(&self.model, "gamepad.navi.pointer.trigger_deadzone")
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone);
        let changed = field_row_path(
            ui,
            Some("gamepad.navi.pointer.trigger_deadzone"),
            "Pull deadzone",
            |ui| numeric_slider(ui, &mut value, NumericSpec::new(0.0, max as f64, 0.01, "")),
        );
        if changed {
            set_json_path(
                &mut self.model,
                "gamepad.navi.pointer.trigger_deadzone",
                json!(value),
            );
        }
        if value > max as f64 {
            ui.colored_label(ERROR, "deadzone is too close to the first point");
        }
    }

    fn trigger_presets(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Shape").size(10.0).color(TEXT_DIM));
            if ui.small_button("+ Point").clicked() {
                self.add_trigger_point();
            }
            if ui.small_button("Linear").clicked() {
                set_json_path(
                    &mut self.model,
                    "gamepad.navi.pointer.trigger_curve",
                    json!(1.0),
                );
                self.set_trigger_points(&[]);
            }
            for (label, points) in [
                (
                    "Soft start",
                    vec![
                        CurvePoint {
                            pull: 0.35,
                            output: 0.10,
                        },
                        CurvePoint {
                            pull: 0.65,
                            output: 0.40,
                        },
                    ],
                ),
                (
                    "Precise",
                    vec![
                        CurvePoint {
                            pull: 0.35,
                            output: 0.08,
                        },
                        CurvePoint {
                            pull: 0.65,
                            output: 0.30,
                        },
                        CurvePoint {
                            pull: 0.85,
                            output: 0.65,
                        },
                    ],
                ),
                (
                    "Snappy",
                    vec![
                        CurvePoint {
                            pull: 0.35,
                            output: 0.05,
                        },
                        CurvePoint {
                            pull: 0.65,
                            output: 0.55,
                        },
                        CurvePoint {
                            pull: 0.85,
                            output: 0.90,
                        },
                    ],
                ),
            ] {
                if ui.small_button(label).clicked() {
                    self.set_trigger_points(&points);
                }
            }
            if ui.small_button("Convert curve").clicked() {
                let deadzone = get_path(&self.model, "gamepad.navi.pointer.trigger_deadzone")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(defaults::trigger_deadzone)
                    as f32;
                let curve = get_path(&self.model, "gamepad.navi.pointer.trigger_curve")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(defaults::trigger_curve) as f32;
                let points = [0.25_f32, 0.50, 0.75]
                    .into_iter()
                    .map(|pull| CurvePoint {
                        pull,
                        output: trigger_shape(pull, deadzone, curve, &[]),
                    })
                    .collect::<Vec<_>>();
                self.set_trigger_points(&points);
            }
            if ui.small_button("Clear").clicked() {
                self.set_trigger_points(&[]);
            }
        });
    }

    fn point_inspector(&mut self, ui: &mut Ui) {
        let points = self.trigger_points();
        let Some(index) = self.selected_point.filter(|index| *index < points.len()) else {
            return;
        };
        let start = ui.cursor().min;
        let invalid = self.trigger_points_error();
        let point = points[index];
        let deadzone = get_path(&self.model, "gamepad.navi.pointer.trigger_deadzone")
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let curve = get_path(&self.model, "gamepad.navi.pointer.trigger_curve")
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_curve) as f32;
        let shape = trigger_shape(point.pull, deadzone, curve, &points);
        let pointer_floor = get_path(&self.model, "gamepad.navi.pointer.accel.decel_floor")
            .and_then(Value::as_f64)
            .unwrap_or_else(|| f64::from(defaults::pointer_accel().decel_floor))
            as f32;
        let pointer_cap = get_path(&self.model, "gamepad.navi.pointer.accel.boost_cap")
            .and_then(Value::as_f64)
            .unwrap_or_else(|| f64::from(defaults::pointer_accel().boost_cap))
            as f32;
        let scroll_floor = get_path(&self.model, "gamepad.navi.pointer.scroll_accel.decel_floor")
            .and_then(Value::as_f64)
            .unwrap_or_else(|| f64::from(defaults::scroll_accel().decel_floor))
            as f32;
        let scroll_cap = get_path(&self.model, "gamepad.navi.pointer.scroll_accel.boost_cap")
            .and_then(Value::as_f64)
            .unwrap_or_else(|| f64::from(defaults::scroll_accel().boost_cap))
            as f32;
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Point {}", index + 1)).strong());
            let mut pull = point.pull as f64;
            let mut output = point.output as f64;
            let pull_changed = numeric_slider(
                ui,
                &mut pull,
                NumericSpec::new((deadzone + 0.001) as f64, 0.999, 0.005, " pull"),
            );
            let output_changed =
                numeric_slider(ui, &mut output, NumericSpec::new(0.0, 1.0, 0.005, " shape"));
            if ui.small_button("Delete point").clicked() {
                let mut next = points.clone();
                next.remove(index);
                self.set_trigger_points(&next);
                self.selected_point = None;
                return;
            }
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
                self.set_trigger_points(&next);
            }
        });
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
        ui.label(
            RichText::new(format!(
                "Pointer: {} {:.2}× ({:.0}%) · {} {:.2}× ({:.0}%)",
                trigger_axis_label(&self.trigger_axis("decel_axis")),
                pointer_floor.powf(shape),
                pointer_floor.powf(shape) * 100.0,
                trigger_axis_label(&self.trigger_axis("accel_axis")),
                pointer_cap.powf(shape),
                pointer_cap.powf(shape) * 100.0,
            ))
            .monospace()
            .size(10.0)
            .color(TEXT_MUTED),
        );
        ui.label(
            RichText::new(format!(
                "Scroll: {} {:.2}× ({:.0}%) · {} {:.2}× ({:.0}%)",
                trigger_axis_label(&self.trigger_axis("decel_axis")),
                scroll_floor.powf(shape),
                scroll_floor.powf(shape) * 100.0,
                trigger_axis_label(&self.trigger_axis("accel_axis")),
                scroll_cap.powf(shape),
                scroll_cap.powf(shape) * 100.0,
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

    fn trigger_response(&mut self, ui: &mut Ui, view: &GamepadLiveView) {
        let pointer_cap = get_path(&self.model, "gamepad.navi.pointer.accel.boost_cap")
            .and_then(Value::as_f64)
            .unwrap_or_else(|| f64::from(defaults::pointer_accel().boost_cap))
            as f32;
        let scroll_cap = get_path(&self.model, "gamepad.navi.pointer.scroll_accel.boost_cap")
            .and_then(Value::as_f64)
            .unwrap_or_else(|| f64::from(defaults::scroll_accel().boost_cap))
            as f32;
        let shared_y_max = (pointer_cap.max(scroll_cap) * 1.15).max(1.5);
        if ui.available_width() >= 480.0 {
            ui.columns(2, |cols| {
                self.trigger_graph(
                    &mut cols[0],
                    Consumer::Pointer,
                    "gamepad.navi.pointer.accel",
                    shared_y_max,
                    view,
                );
                self.trigger_graph(
                    &mut cols[1],
                    Consumer::Scroll,
                    "gamepad.navi.pointer.scroll_accel",
                    shared_y_max,
                    view,
                );
            });
        } else {
            self.trigger_graph(
                ui,
                Consumer::Pointer,
                "gamepad.navi.pointer.accel",
                shared_y_max,
                view,
            );
            ui.add_space(6.0);
            self.trigger_graph(
                ui,
                Consumer::Scroll,
                "gamepad.navi.pointer.scroll_accel",
                shared_y_max,
                view,
            );
        }
        if let Some(error) = self.trigger_points_error() {
            ui.colored_label(ERROR, error);
        }
        self.point_inspector(ui);
        ui.add_space(4.0);
        ui.label(
            RichText::new("Double-click: add · drag: move · right-click: delete")
                .size(9.5)
                .color(TEXT_DIM),
        );
    }

    fn trigger_graph(
        &mut self,
        ui: &mut Ui,
        consumer: Consumer,
        accel_path: &str,
        y_max: f32,
        view: &GamepadLiveView,
    ) {
        let pointer = "gamepad.navi.pointer";
        let deadzone = get_path(&self.model, &format!("{pointer}.trigger_deadzone"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_deadzone) as f32;
        let deadzone = deadzone.clamp(0.0, 0.9);
        let curve = get_path(&self.model, &format!("{pointer}.trigger_curve"))
            .and_then(Value::as_f64)
            .unwrap_or_else(defaults::trigger_curve) as f32;
        let curve = curve.clamp(0.05, 5.0);
        let points = self.trigger_points();
        let decel_floor = get_path(&self.model, &format!("{accel_path}.decel_floor"))
            .and_then(Value::as_f64)
            .unwrap_or_else(|| f64::from(defaults::pointer_accel().decel_floor))
            as f32;
        let decel_floor = decel_floor.clamp(0.01, 1.0);
        let boost_cap = get_path(&self.model, &format!("{accel_path}.boost_cap"))
            .and_then(Value::as_f64)
            .unwrap_or_else(|| f64::from(defaults::pointer_accel().boost_cap))
            as f32;
        let boost_cap = boost_cap.clamp(1.0, 10.0);
        let enabled = get_path(&self.model, &format!("{accel_path}.enabled"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let decel_axis = self.trigger_axis("decel_axis");
        let accel_axis = self.trigger_axis("accel_axis");
        let decel_label = trigger_axis_label(&decel_axis);
        let accel_label = trigger_axis_label(&accel_axis);

        ui.horizontal(|ui| {
            let (icon_rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
            if consumer == Consumer::Pointer {
                draw_cursor_icon(ui.painter(), icon_rect, ACCENT);
            } else {
                draw_scroll_wheel_icon(ui.painter(), icon_rect, OK);
            }
            ui.label(RichText::new(consumer.label()).size(11.5).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !enabled {
                    ui.label(RichText::new("off").size(10.0).color(WARN));
                }
            });
        });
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
        painter.text(
            Pos2::new(plot.min.x - 44.0, plot.min.y - 4.0),
            Align2::LEFT_BOTTOM,
            "speed ×",
            FontId::monospace(8.0),
            TEXT_DIM,
        );
        let neutral_y = to_pos(0.0, 1.0).y;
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
            Pos2::new(plot.min.x + 6.0, neutral_y - 3.0),
            Align2::LEFT_BOTTOM,
            "×1.0",
            FontId::monospace(8.0),
            Color32::from_rgba_unmultiplied(235, 241, 250, 170),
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
        let lt_points = (0..=64)
            .map(|index| {
                let pull = index as f32 / 64.0;
                to_pos(
                    pull,
                    decel_floor.powf(trigger_shape(pull, deadzone, curve, &points)),
                )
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
        painter.text(
            Pos2::new(plot.max.x - 10.0, lt_pos.y + 7.0),
            Align2::RIGHT_TOP,
            format!("{decel_label} {decel_floor:.2}×"),
            FontId::monospace(9.0),
            lt_color,
        );
        painter.text(
            Pos2::new(plot.max.x - 10.0, rt_pos.y - 7.0),
            Align2::RIGHT_BOTTOM,
            format!("{accel_label} {boost_cap:.2}×"),
            FontId::monospace(9.0),
            rt_color,
        );

        if view.connected > 0 {
            for (axis, multiplier, color) in [
                (
                    decel_axis.as_str(),
                    decel_floor.powf(trigger_shape(
                        view.trigger(&decel_axis, trigger_axis_button(&decel_axis)),
                        deadzone,
                        curve,
                        &points,
                    )),
                    lt_color,
                ),
                (
                    accel_axis.as_str(),
                    boost_cap.powf(trigger_shape(
                        view.trigger(&accel_axis, trigger_axis_button(&accel_axis)),
                        deadzone,
                        curve,
                        &points,
                    )),
                    rt_color,
                ),
            ] {
                let pull = view.trigger(axis, trigger_axis_button(axis));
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
            let value = to_multiplier(position.y).clamp(0.01, 1.0);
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
            let value = to_multiplier(position.y).clamp(1.0, 10.0);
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
                &format!("{pointer}.trigger_deadzone"),
                json!(value),
            );
        }
        if boost_cap > 1.01 {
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
                    &format!("{pointer}.trigger_curve"),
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
                .on_hover_text(format!("Full {decel_label} brake speed multiplier"));
        }
        if rt_response.hovered() {
            rt_response
                .clone()
                .on_hover_cursor(egui::CursorIcon::ResizeVertical)
                .on_hover_text(format!("Full {accel_label} gas speed multiplier"));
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

        let point_error = self.trigger_points_error();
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
                    .position(|point| (point.pull - pull).abs() < 1e-6);
                self.set_trigger_points(&next);
            }
        }

        let mut next_points = points.clone();
        let mut remove_point = None;
        let mut select = None;
        let mut move_point = false;
        for (index, point) in points.iter().enumerate() {
            let point_pos = to_pos(point.pull, point.output);
            let response = ui.interact(
                Rect::from_center_size(point_pos, Vec2::splat(15.0)),
                ui.id().with((accel_path, "point", index)),
                Sense::click_and_drag(),
            );
            let selected = self.selected_point == Some(index);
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
                let mut output = ((plot.max.y - position.y) / plot.height()).clamp(0.0, 1.0);
                pull = (pull / snap).round() * snap;
                output = (output / snap).round() * snap;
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
            self.selected_point = Some(index);
        }
        if let Some(index) = remove_point {
            next_points.remove(index);
            self.set_trigger_points(&next_points);
            self.selected_point = None;
        } else if move_point {
            self.set_trigger_points(&next_points);
        }
    }

    fn behavior_fields(&mut self, ui: &mut Ui) {
        if ui.available_width() >= 900.0 {
            ui.columns(3, |cols| {
                self.behavior_input(&mut cols[0]);
                self.behavior_close(&mut cols[1]);
                self.behavior_drop(&mut cols[2]);
            });
        } else {
            self.behavior_input(ui);
            ui.add_space(8.0);
            self.behavior_close(ui);
            ui.add_space(8.0);
            self.behavior_drop(ui);
        }
    }

    fn behavior_input(&mut self, ui: &mut Ui) {
        mini_heading(ui, "Input");
        self.segmented_field(
            ui,
            "behavior.navigation",
            "Navigation",
            &["deferred", "live"],
        );
        self.bool_field(ui, "behavior.move_popup", "Border drag");
        self.f32_field(
            ui,
            "behavior.popup_grab_region",
            "Grab region",
            0.0,
            96.0,
            1.0,
        );
        self.f32_field(
            ui,
            "behavior.drag_threshold",
            "Drag threshold",
            0.0,
            96.0,
            0.5,
        );
    }

    fn behavior_close(&mut self, ui: &mut Ui) {
        mini_heading(ui, "Close when");
        self.bool_field(ui, "behavior.close_on_outside_click", "Outside click");
        self.bool_field(ui, "behavior.replay_outside_click", "Replay outside");
        self.bool_field(ui, "behavior.close_on_window_click", "Window click");
        self.bool_field(ui, "behavior.close_on_workspace_click", "Workspace click");
        self.bool_field(ui, "behavior.close_on_drop", "Drop");
        self.bool_field(
            ui,
            "behavior.close_on_external_focus_change",
            "External focus",
        );
        self.bool_field(ui, "behavior.close_on_escape", "Escape");
    }

    fn behavior_drop(&mut self, ui: &mut Ui) {
        mini_heading(ui, "Drop behavior");
        self.bool_field(ui, "behavior.empty_drop_floats", "Empty drop floats");
        self.bool_field(ui, "behavior.floating_drop_tiles", "Floating drop tiles");
        self.bool_field(ui, "behavior.focus_after_drop", "Focus after drop");
        self.bool_field(
            ui,
            "behavior.snap_cursor_after_drop",
            "Snap cursor after drop",
        );
    }

    fn popup_section(&mut self, ui: &mut Ui) {
        self.section_header(ui);
        let width = ui.available_width();
        if width >= 960.0 {
            let preview_width = (width * 0.44).clamp(420.0, 680.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(preview_width);
                    self.popup_preview_card(ui);
                });
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    card(ui, |ui| self.popup_tabs_panel(ui));
                });
            });
        } else {
            self.popup_preview_card(ui);
            ui.add_space(8.0);
            card(ui, |ui| self.popup_tabs_panel(ui));
        }
    }

    fn popup_tabs_panel(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for tab in PopupTab::ALL {
                let selected = self.popup_tab == tab;
                let response = ui.selectable_label(selected, tab.label());
                if response.clicked() {
                    self.popup_tab = tab;
                }
            }
        });
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);
        match self.popup_tab {
            PopupTab::PanelPlacements => self.panel_placements_fields(ui),
            PopupTab::BehaviorPeekAnimation => self.behavior_peek_animation_fields(ui),
            PopupTab::Theme => self.style_fields(ui),
            PopupTab::Bars => self.bars_fields(ui),
        }
    }

    fn panel_placements_fields(&mut self, ui: &mut Ui) {
        section_card(ui, "Panel", |ui| self.popup_panel_fields(ui));
        section_card(ui, "Placements", |ui| self.placements_ui(ui));
    }

    fn behavior_peek_animation_fields(&mut self, ui: &mut Ui) {
        section_card(ui, "Behavior", |ui| self.behavior_fields(ui));
        section_card(ui, "Peek", |ui| self.popup_peek_fields(ui));
        section_card(ui, "Animation", |ui| self.popup_animation_fields(ui));
    }

    fn popup_panel_fields(&mut self, ui: &mut Ui) {
        self.show_exact_field_error(ui, "popup");
        ui.label(
            RichText::new(
                "Panel size controls the popup card. Canvas size is used only when Outputs is Combined.",
            )
            .size(10.5)
            .color(TEXT_MUTED),
        );
        ui.add_space(4.0);
        let combined = self.model["popup"]["outputs"]
            .as_str()
            .is_some_and(|outputs| outputs == "combined");
        let wide = ui.available_width() >= 480.0;
        if wide {
            ui.columns(2, |cols| {
                mini_heading(&mut cols[0], "Panel surface");
                self.panel_surface(&mut cols[0]);
                self.panel_timing(&mut cols[0]);
                mini_heading(&mut cols[1], "Placement and canvas");
                self.panel_placement(&mut cols[1], combined);
                self.panel_labels(&mut cols[1]);
            });
        } else {
            self.panel_surface(ui);
            self.panel_placement(ui, combined);
            self.panel_timing(ui);
            self.panel_labels(ui);
        }
    }

    fn panel_surface(&mut self, ui: &mut Ui) {
        self.segmented_field(
            ui,
            "popup.outputs",
            "Outputs",
            &["focused", "all", "combined"],
        );
        self.segmented_field(
            ui,
            "popup.surface_mode",
            "Surface",
            &["fixed", "follow_active", "mirror"],
        );
        self.segmented_field(
            ui,
            "popup.position",
            "Position",
            &["cursor", "fixed", "center", "anchored"],
        );
        self.length_field(
            ui,
            "popup.width",
            ConfigLengthKind::Dimension,
            "Panel width",
        );
        self.length_field(ui, "popup.height", ConfigLengthKind::Dimension, "Height");
    }

    fn panel_timing(&mut self, ui: &mut Ui) {
        self.slider_u64_field(
            ui,
            "popup.follow_delay_ms",
            "Follow delay",
            TIMING_SLIDER_MIN_MS,
            TIMING_SLIDER_MAX_MS,
            TIMING_SLIDER_STEP_MS,
            " ms",
        );
    }

    fn panel_labels(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "popup.show_labels", "Labels");
        self.bool_field(ui, "popup.show_titles", "Titles");
    }

    fn panel_placement(&mut self, ui: &mut Ui, combined: bool) {
        self.length_field(ui, "popup.fixed_x", ConfigLengthKind::Offset, "Fixed X");
        self.length_field(ui, "popup.fixed_y", ConfigLengthKind::Offset, "Fixed Y");
        ui.label(
            RichText::new(if combined {
                "Combined output canvas"
            } else {
                "Combined output canvas (inactive for focused/all)"
            })
            .size(10.0)
            .color(TEXT_DIM),
        );
        ui.add_enabled_ui(combined, |ui| {
            self.length_field(
                ui,
                "popup.canvas_width",
                ConfigLengthKind::Dimension,
                "Canvas width",
            );
            self.length_field(
                ui,
                "popup.canvas_height",
                ConfigLengthKind::Dimension,
                "Canvas height",
            );
        });
    }

    fn popup_peek_fields(&mut self, ui: &mut Ui) {
        let wide = ui.available_width() >= 480.0;
        if wide {
            ui.columns(2, |cols| {
                self.peek_linger(&mut cols[0]);
                self.peek_grace(&mut cols[1]);
            });
        } else {
            self.peek_linger(ui);
            self.peek_grace(ui);
        }
    }

    fn peek_linger(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "peek.enabled", "Enabled");
        self.slider_u64_field(ui, "peek.duration_ms", "Peek linger", 0, 2000, 25, " ms");
        self.bool_field(ui, "peek.pointer_promote", "Pointer promote");
    }

    fn peek_grace(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "peek.move_popup", "Border move");
        self.slider_u64_field(
            ui,
            "peek.arm_grace_ms",
            "Arm grace",
            TIMING_SLIDER_MIN_MS,
            TIMING_SLIDER_MAX_MS,
            TIMING_SLIDER_STEP_MS,
            " ms",
        );
        self.slider_u64_field(
            ui,
            "peek.demote_ms",
            "Demote linger",
            TIMING_SLIDER_MIN_MS,
            500,
            25,
            " ms",
        );
    }

    fn popup_animation_fields(&mut self, ui: &mut Ui) {
        let wide = ui.available_width() >= 480.0;
        if wide {
            ui.columns(2, |cols| {
                self.animation_transition(&mut cols[0]);
                self.animation_scroll(&mut cols[1]);
            });
        } else {
            self.animation_transition(ui);
            self.animation_scroll(ui);
        }
    }

    fn animation_transition(&mut self, ui: &mut Ui) {
        self.bool_field(ui, "animation.enabled", "Enabled");
        self.slider_f32_field(
            ui,
            "animation.panel_ms",
            "Panel transition",
            ANIMATION_SLIDER_MIN_MS,
            ANIMATION_SLIDER_MAX_MS,
            ANIMATION_SLIDER_STEP_MS,
            " ms",
        );
        self.slider_f32_field(
            ui,
            "animation.emphasis_ms",
            "Selection emphasis",
            ANIMATION_SLIDER_MIN_MS,
            ANIMATION_SLIDER_MAX_MS,
            ANIMATION_SLIDER_STEP_MS,
            " ms",
        );
    }

    fn animation_scroll(&mut self, ui: &mut Ui) {
        self.slider_f32_field(
            ui,
            "animation.scroll_ms",
            "Canvas scroll",
            ANIMATION_SLIDER_MIN_MS,
            ANIMATION_SLIDER_MAX_MS,
            ANIMATION_SLIDER_STEP_MS,
            " ms",
        );
        self.slider_f32_field(
            ui,
            "animation.open_scale",
            "Open scale",
            0.1,
            2.0,
            0.01,
            "×",
        );
    }

    fn popup_preview_card(&mut self, ui: &mut Ui) {
        section_card(ui, "Live preview", |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Rendered from the daemon's popup renderer; edits update live.")
                        .size(10.0)
                        .color(TEXT_MUTED),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if self.preview_urgent {
                        "Clear urgent simulation"
                    } else {
                        "Send urgent notice"
                    };
                    if ui.small_button(label).clicked() {
                        self.preview_urgent = !self.preview_urgent;
                        self.preview_key.clear();
                    }
                });
            });
            ui.add_space(6.0);
            let available = ui.available_size();
            let wide = available.x >= 760.0;
            let preview_height = available.y.min(if wide { 360.0 } else { 300.0 }).max(220.0);
            let preview_width = if wide {
                (available.x * 0.62).clamp(280.0, 760.0)
            } else {
                available.x.max(220.0)
            };
            if wide {
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(preview_width, preview_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_min_height(preview_height);
                            self.live_xmb_preview(ui, Vec2::new(preview_width, preview_height));
                        },
                    );
                    ui.add_space(14.0);
                    self.popup_preview_meta(ui);
                });
            } else {
                self.live_xmb_preview(ui, Vec2::new(preview_width, preview_height));
                ui.add_space(10.0);
                self.popup_preview_meta(ui);
            }
        });
    }

    fn popup_preview_meta(&self, ui: &mut Ui) {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Current panel").size(12.0).strong());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                metric_chip(
                    ui,
                    "outputs",
                    self.model["popup"]["outputs"].as_str().unwrap_or("focused"),
                );
                metric_chip(
                    ui,
                    "position",
                    self.model["popup"]["position"].as_str().unwrap_or("cursor"),
                );
                metric_chip(
                    ui,
                    "surface",
                    self.model["popup"]["surface_mode"]
                        .as_str()
                        .unwrap_or("fixed"),
                );
                metric_chip(
                    ui,
                    "labels",
                    on_off(self.model["popup"]["show_labels"].as_bool()),
                );
                metric_chip(
                    ui,
                    "titles",
                    on_off(self.model["popup"]["show_titles"].as_bool()),
                );
                metric_chip(
                    ui,
                    "anim",
                    format!(
                        "{} ms",
                        self.model["animation"]["panel_ms"].as_f64().unwrap_or(0.0)
                    ),
                );
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new("Hover to highlight · click a window or workspace to focus it.")
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
            if self.preview_urgent {
                ui.label(
                    RichText::new("Urgent notice is simulated locally in this preview.")
                        .size(10.0)
                        .color(WARN),
                );
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                metric_chip(ui, "bars", array_len(&self.model["bars"]));
                metric_chip(
                    ui,
                    "placements",
                    array_len(&self.model["popup"]["placements"]),
                );
                metric_chip(
                    ui,
                    "navi binds",
                    map_len(&self.model["gamepad"]["navi"]["bindings"]),
                );
                metric_chip(ui, "xmb binds", map_len(&self.model["gamepad"]["buttons"]));
            });
        });
    }

    fn keyboard_section(&mut self, ui: &mut Ui) {
        self.section_header(ui);
        if self.keymap_at.elapsed() > Duration::from_secs(5) {
            self.reload_keymap();
        }
        section_card(ui, "Keymap", |ui| {
            let body = ui.available_size();
            self.keyboard_content(ui, body);
        });
    }

    fn style_fields(&mut self, ui: &mut Ui) {
        section_card(ui, "Theme", |ui| {
            self.theme_selector(ui);
        });
        section_card(ui, "Colors", |ui| {
            // Two columns need room for label + hex text + swatch per row;
            // below this the rows share one column instead of painting over
            // each other when the window is narrow or zoomed.
            let wide = ui.available_width() >= 720.0;
            two_columns(ui, wide, COLOR_FIELDS, |ui, &(path, label)| {
                self.color_field(ui, path, label)
            });
            self.segmented_field(
                ui,
                "style.urgent_indicator",
                "Urgent indicator",
                &["none", "ring", "glow", "badge"],
            );
        });
        section_card(ui, "Geometry", |ui| {
            let wide = ui.available_width() >= 480.0;
            two_columns(
                ui,
                wide,
                GEOMETRY_FIELDS,
                |ui, &(path, label, min, max, step)| {
                    if matches!(path, "style.dim_alpha" | "style.urgent_glow_alpha") {
                        self.slider_f32_field(ui, path, label, min, max, step, "");
                    } else {
                        self.f32_field(ui, path, label, min, max, step);
                    }
                },
            );
            self.u64_field(ui, "style.icon_size", "Icon size", 1, 128);
            self.u64_field(ui, "style.icon_size_focused", "Focused icon size", 1, 128);
        });
    }

    fn bars_fields(&mut self, ui: &mut Ui) {
        section_card(ui, "Bars", |ui| {
            self.bool_field(ui, "bars_enabled", "Enabled");
            ui.add_space(4.0);
            let count = self.model["bars"].as_array().map_or(0, Vec::len);
            if count == 0 {
                ui.label(RichText::new("No bars").size(11.0).color(TEXT_MUTED));
            }
            let mut remove = None;
            for index in 0..count {
                let label = self.model["bars"][index]["output"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let title = if label.is_empty() {
                    format!("Bar {}", index + 1)
                } else {
                    format!("Bar {} - {label}", index + 1)
                };
                let preview = self.model["bars"][index].clone();
                if index > 0 {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).size(12.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Delete").clicked() {
                            remove = Some(index);
                        }
                    });
                });
                ui.add_space(4.0);
                let base = format!("bars.{index}");
                let edge = self.model["bars"][index]["edge"].as_str().unwrap_or("top");
                let (max_width, max_height) = if matches!(edge, "left" | "right") {
                    (512, 8192)
                } else {
                    (8192, 512)
                };
                let wide = ui.available_width() >= 480.0;
                if wide {
                    ui.columns(2, |cols| {
                        self.bar_identity(&mut cols[0], &base, max_width, max_height);
                        self.bar_display(&mut cols[1], &base);
                    });
                } else {
                    self.bar_identity(ui, &base, max_width, max_height);
                    self.bar_display(ui, &base);
                }
                ui.add_space(6.0);
                self.bar_preview(ui, &preview, ui.available_width());
            }
            if let Some(index) = remove
                && let Some(bars) = self.model["bars"].as_array_mut()
            {
                bars.remove(index);
            }
            if tt(ui.button("Add bar"), "ui.action.add_bar").clicked() {
                let seed = self.output_seed("bars");
                if let Some(bars) = self.model["bars"].as_array_mut() {
                    bars.push(validation::default_bar(seed));
                }
            }
        });
    }

    fn bar_identity(&mut self, ui: &mut Ui, base: &str, max_width: u64, max_height: u64) {
        self.text_field(ui, &format!("{base}.output"), "Output");
        self.combo_field(
            ui,
            &format!("{base}.edge"),
            "Edge",
            &["top", "bottom", "left", "right"],
        );
        self.combo_field(
            ui,
            &format!("{base}.align"),
            "Align",
            &["start", "center", "end"],
        );
        self.u64_field(
            ui,
            &format!("{base}.width"),
            "Width",
            1,
            max_width.min(1920),
        );
        self.u64_field(
            ui,
            &format!("{base}.height"),
            "Height",
            1,
            max_height.min(512),
        );
        self.i64_field(ui, &format!("{base}.margin"), "Margin", 0, 128);
        self.i64_field(ui, &format!("{base}.offset"), "Offset", -256, 256);
        self.bool_field(ui, &format!("{base}.allow_column_join"), "Column join");
    }

    fn bar_display(&mut self, ui: &mut Ui, base: &str) {
        self.bool_field(
            ui,
            &format!("{base}.show_workspace_labels"),
            "Workspace labels",
        );
        self.bool_field(ui, &format!("{base}.hide_empty_workspaces"), "Hide empty");
        self.bool_field(ui, &format!("{base}.show_capsule"), "Capsule");
        self.bool_field(
            ui,
            &format!("{base}.show_active_indicator"),
            "Active indicator",
        );
        self.bool_field(ui, &format!("{base}.scroll_to_switch"), "Wheel switches");
        self.bool_field(ui, &format!("{base}.scroll_wrap"), "Wheel wraps");
        self.bool_field(ui, &format!("{base}.scroll_reverse"), "Reverse wheel");
        self.u64_field(
            ui,
            &format!("{base}.scroll_repeat_ms"),
            "Wheel repeat ms",
            0,
            5_000,
        );
    }

    /// Theme picker: a dropdown of the theme files beside the config when
    /// there is more than one to choose from, the free-text path field, and
    /// a `+` button that creates a new valid theme file and selects it.
    fn theme_selector(&mut self, ui: &mut Ui) {
        let candidates = theme_candidates(&self.config_path);
        if candidates.len() >= 2 {
            let current = get_path(&self.model, "theme")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let normalized = normalize_theme_path(&current, &self.config_path);
            let mut selected = if current.trim().is_empty() {
                String::new()
            } else {
                candidates
                    .iter()
                    .find(|candidate| {
                        normalize_theme_path(candidate, &self.config_path) == normalized
                    })
                    .cloned()
                    .unwrap_or_else(|| current.clone())
            };
            let old = selected.clone();
            field_row_path(ui, Some("theme"), "Theme", |ui| {
                let mut changed = false;
                ComboBox::from_id_salt("theme-selector")
                    .width(input_width(ui).clamp(90.0, 280.0))
                    .selected_text(if selected.is_empty() {
                        "(none)".to_string()
                    } else {
                        theme_display_name(&selected).to_string()
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut selected, String::new(), "(none)")
                            .changed();
                        for candidate in &candidates {
                            changed |= ui
                                .selectable_value(
                                    &mut selected,
                                    candidate.clone(),
                                    theme_display_name(candidate),
                                )
                                .changed();
                        }
                        if !old.is_empty() && !candidates.contains(&old) {
                            changed |= ui
                                .selectable_value(
                                    &mut selected,
                                    old.clone(),
                                    theme_display_name(&old),
                                )
                                .changed();
                        }
                    });
                changed
            });
            if selected != old {
                if selected.trim().is_empty() {
                    set_json_path(&mut self.model, "theme", Value::Null);
                } else {
                    set_json_path(&mut self.model, "theme", Value::String(selected));
                }
            }
        }
        self.text_field(ui, "theme", "Theme file");
        ui.horizontal(|ui| {
            if tt(ui.button("+ New theme"), "ui.action.new_theme").clicked() {
                match create_theme_file(&self.config_path, &self.model) {
                    Some(path) => {
                        set_json_path(&mut self.model, "theme", Value::String(path));
                    }
                    None => {
                        self.error = "Could not create a theme file beside the config".to_string();
                    }
                }
            }
            ui.label(
                RichText::new("Creates themes/custom-N.toml with valid defaults and selects it.")
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
        });
    }

    fn placements_ui(&mut self, ui: &mut Ui) {
        let count = self.model["popup"]["placements"]
            .as_array()
            .map_or(0, Vec::len);
        if count == 0 {
            ui.label(RichText::new("No placements").size(11.0).color(TEXT_MUTED));
        }
        let mut remove = None;
        let mut first = true;
        for index in 0..count {
            let output = self.model["popup"]["placements"][index]["output"]
                .as_str()
                .unwrap_or("")
                .to_string();
            let title = if output.is_empty() {
                format!("Placement {}", index + 1)
            } else {
                format!("Placement {} - {output}", index + 1)
            };
            if !first {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
            }
            first = false;
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(11.5).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Delete").clicked() {
                        remove = Some(index);
                    }
                });
            });
            ui.add_space(4.0);
            let base = format!("popup.placements.{index}");
            let wide = ui.available_width() >= 480.0;
            if wide {
                ui.columns(2, |cols| {
                    self.placement_position(&mut cols[0], &base);
                    self.length_field(
                        &mut cols[1],
                        &format!("{base}.margin"),
                        ConfigLengthKind::Margin,
                        "Margin",
                    );
                });
            } else {
                self.placement_position(ui, &base);
                self.length_field(
                    ui,
                    &format!("{base}.margin"),
                    ConfigLengthKind::Margin,
                    "Margin",
                );
            }
        }
        if let Some(index) = remove
            && let Some(items) = self.model["popup"]["placements"].as_array_mut()
        {
            items.remove(index);
        }
        if tt(ui.button("Add placement"), "ui.action.add_placement").clicked() {
            let seed = self.output_seed("popup.placements");
            if let Some(items) = self.model["popup"]["placements"].as_array_mut() {
                items.push(validation::default_placement(seed));
            }
        }
    }

    fn placement_position(&mut self, ui: &mut Ui, base: &str) {
        self.text_field(ui, &format!("{base}.output"), "Output");
        self.segmented_field(ui, &format!("{base}.x"), "X", &["left", "center", "right"]);
        self.segmented_field(ui, &format!("{base}.y"), "Y", &["top", "center", "bottom"]);
    }

    fn live_xmb_preview(&mut self, ui: &mut Ui, max: Vec2) {
        let live = self
            .live
            .lock()
            .map(|live| live.clone())
            .unwrap_or_default();
        let Some(snapshot) = snapshot_from_json(&live.snapshot) else {
            ui.label(
                RichText::new("Waiting for niri-xmb live snapshot")
                    .size(10.0)
                    .color(TEXT_DIM),
            );
            return;
        };
        if snapshot.outputs.is_empty() {
            ui.label(
                RichText::new("No outputs in live snapshot")
                    .size(10.0)
                    .color(TEXT_DIM),
            );
            return;
        }
        let Ok(config) = serde_json::from_value::<Config>(self.model.clone()) else {
            ui.label(
                RichText::new("Preview cannot read the current config")
                    .size(10.0)
                    .color(ERROR),
            );
            return;
        };
        let live_selection = PreviewSelection::from_live(&live.status, &snapshot);
        let landed = self.preview_selection.as_ref().is_some_and(|pending| {
            live_selection.as_ref().is_some_and(|live| {
                live.output == pending.output
                    && live.workspace_id == pending.workspace_id
                    && pending
                        .window_id
                        .is_none_or(|window| live.window_id == Some(window))
            })
        });
        if landed || self.preview_selection_at.elapsed() > Duration::from_millis(1800) {
            self.preview_selection = None;
        }
        let selection = self.preview_selection.clone().or(live_selection);
        let mode = live.status["mode"].as_str().unwrap_or("hidden");
        let input_active = matches!(mode, "manual" | "peek_armed");
        let key = format!(
            "{}\n{}\n{:?}\n{}\n{input_active}\nurgent={}\nstage={:.0}x{:.0}",
            self.model, live.snapshot, selection, mode, self.preview_urgent, max.x, max.y
        );
        if self.preview.is_none() {
            self.preview = Some(PopupPreview::new());
        }
        if let Some(preview) = self.preview.as_mut() {
            preview.set_input_active(input_active);
        }
        let render_snapshot = if self.preview_urgent {
            let mut snapshot = snapshot.clone();
            Self::mark_preview_urgent(&mut snapshot, selection.as_ref());
            snapshot
        } else {
            snapshot.clone()
        };
        if key != self.preview_key || self.preview_texture.is_none() {
            self.preview_key = key;
            self.invalidate_preview();
            self.render_live_preview(ui.ctx(), &config, &render_snapshot, selection.as_ref());
        }
        let Some(frame) = self.preview_frame.as_ref() else {
            ui.label(
                RichText::new("Popup could not be rendered")
                    .size(10.0)
                    .color(TEXT_DIM),
            );
            return;
        };
        let image_size = Vec2::new(frame.width.max(1) as f32, frame.height.max(1) as f32);
        let Some(size) = preview_image_size(max, image_size) else {
            return;
        };
        let (stage_rect, response) = ui.allocate_exact_size(max, Sense::click());
        let rect = Rect::from_center_size(stage_rect.center(), size);

        let pointer = response.hover_pos().and_then(|pos| {
            rect.contains(pos).then(|| {
                (
                    (pos.x - rect.min.x) / rect.width() * image_size.x,
                    (pos.y - rect.min.y) / rect.height() * image_size.y,
                )
            })
        });
        let target =
            pointer.and_then(|(x, y)| self.preview_frame.as_ref()?.target_at(x, y).cloned());
        if target != self.preview_hover {
            self.preview_hover = target.clone();
            let changed = self
                .preview
                .as_mut()
                .is_some_and(|preview| preview.set_pointer(pointer));
            if changed {
                self.render_live_preview(ui.ctx(), &config, &render_snapshot, selection.as_ref());
            }
        }
        if matches!(
            target,
            Some(PreviewTarget::Window { .. } | PreviewTarget::Workspace { .. })
        ) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        let frame_rect = stage_rect.shrink(1.0);
        ui.painter().rect_stroke(
            frame_rect,
            5.0,
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
        if let Some(texture) = self.preview_texture.clone() {
            ui.painter().with_clip_rect(frame_rect).image(
                texture.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let click = (
                (pos.x - rect.min.x) / rect.width() * image_size.x,
                (pos.y - rect.min.y) / rect.height() * image_size.y,
            );
            let clicked = self
                .preview_frame
                .as_ref()
                .and_then(|frame| frame.target_at(click.0, click.1).cloned());
            if let Some(target) = clicked {
                let output = selection
                    .as_ref()
                    .map(|selection| selection.output.clone())
                    .or_else(|| snapshot.focused_output().map(str::to_string))
                    .or_else(|| snapshot.outputs.keys().next().cloned());
                self.preview_click(target, output);
            }
        }
    }

    fn render_live_preview(
        &mut self,
        ctx: &egui::Context,
        config: &Config,
        snapshot: &niri_xmb::model::Snapshot,
        selection: Option<&PreviewSelection>,
    ) {
        let Some(preview) = self.preview.as_mut() else {
            return;
        };
        let Some(frame) = preview.render(config, snapshot, selection) else {
            self.preview_texture = None;
            self.preview_frame = None;
            return;
        };
        let image = ColorImage::from_rgba_premultiplied(
            [frame.width as usize, frame.height as usize],
            &frame.rgba,
        );
        self.preview_texture = Some(ctx.load_texture(
            format!("xmb-popup-preview-{}", self.preview_texture_generation),
            image,
            TextureOptions::LINEAR,
        ));
        self.preview_frame = Some(frame);
    }

    /// Drop the persistent renderer and image together. The shared renderer
    /// reuses a monitor-sized canvas, so a changed panel size or preview scale
    /// must start from a blank canvas or old pixels can survive outside the new
    /// damage rectangle.
    fn invalidate_preview(&mut self) {
        self.preview = Some(PopupPreview::new());
        self.preview_texture = None;
        self.preview_frame = None;
        self.preview_hover = None;
        self.preview_texture_generation = self.preview_texture_generation.wrapping_add(1);
    }

    fn preview_click(&mut self, target: PreviewTarget, output: Option<String>) {
        match target {
            PreviewTarget::Window {
                workspace_id,
                window_id,
            } => {
                let _ = Command::new(&self.niri_xmb)
                    .args(["focus-window", "--window-id", &window_id.to_string()])
                    .spawn();
                if let Some(output) = output {
                    self.preview_selection = Some(PreviewSelection {
                        output,
                        workspace_id,
                        window_id: Some(window_id),
                    });
                    self.preview_selection_at = Instant::now();
                }
            }
            PreviewTarget::Workspace { workspace_id } => {
                let _ = Command::new(&self.niri_xmb)
                    .args([
                        "focus-workspace",
                        "--workspace-id",
                        &workspace_id.to_string(),
                    ])
                    .spawn();
                if let Some(output) = output {
                    self.preview_selection = Some(PreviewSelection {
                        output,
                        workspace_id,
                        window_id: None,
                    });
                    self.preview_selection_at = Instant::now();
                }
            }
            PreviewTarget::Panel | PreviewTarget::Canvas { .. } => {}
        }
    }

    /// Mark the currently selected window urgent in a private snapshot copy. This
    /// drives the real renderer's urgent ring/glow without sending an urgent hint
    /// to Niri or changing any persisted configuration.
    fn mark_preview_urgent(
        snapshot: &mut niri_xmb::model::Snapshot,
        selection: Option<&PreviewSelection>,
    ) {
        let window_id = selection
            .and_then(|selection| selection.window_id)
            .or(snapshot.focused_window)
            .or_else(|| {
                snapshot
                    .outputs
                    .values()
                    .flat_map(|output| output.workspaces.iter())
                    .find_map(|workspace| workspace.active_window)
            });
        let Some(window_id) = window_id else {
            return;
        };
        for output in snapshot.outputs.values_mut() {
            for workspace in &mut output.workspaces {
                for window in workspace
                    .columns
                    .values_mut()
                    .flat_map(|column| column.values_mut())
                {
                    if window.id == window_id {
                        window.urgent = true;
                    }
                }
                for window in &mut workspace.floating {
                    if window.id == window_id {
                        window.urgent = true;
                    }
                }
            }
        }
    }

    fn bar_preview(&self, ui: &mut Ui, bar: &Value, max_width: f32) {
        let style = &self.model["style"];
        let width = bar["width"]
            .as_f64()
            .unwrap_or(420.0)
            .clamp(200.0, 640.0)
            .min(max_width.max(160.0) as f64) as f32;
        let height = bar["height"].as_f64().unwrap_or(38.0).clamp(18.0, 80.0) as f32;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let painter = ui.painter();
        let background = style_color(style["background"].as_str().unwrap_or(""));
        let border = style_color(style["border"].as_str().unwrap_or(""));
        let surface = style_color(style["surface"].as_str().unwrap_or(""));
        let hover = style_color(style["surface_hover"].as_str().unwrap_or(""));
        let accent = style_color(style["accent"].as_str().unwrap_or(""));
        painter.rect_filled(rect, 8.0, background);
        painter.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        for index in 0..4 {
            let center = Pos2::new(rect.min.x + 18.0 + index as f32 * 24.0, rect.center().y);
            painter.circle_filled(center, 7.0, if index == 0 { hover } else { surface });
            if bar["show_capsule"].as_bool().unwrap_or(false) {
                let capsule = Rect::from_min_size(
                    Pos2::new(rect.max.x - 58.0, rect.center().y - 5.0),
                    Vec2::new(28.0, 10.0),
                );
                painter.rect_filled(capsule, 5.0, accent);
            }
        }
        if bar["show_active_indicator"].as_bool().unwrap_or(false) {
            painter.circle_filled(Pos2::new(rect.max.x - 18.0, rect.center().y), 3.0, accent);
        }
    }
}

// ---------------------------------------------------------------------------
// Live controller and keyboard surfaces
// ---------------------------------------------------------------------------

impl StudioApp {
    fn connected_count(&self) -> usize {
        self.live
            .lock()
            .map(|live| {
                live.status["gamepad"]["connected"]
                    .as_array()
                    .map_or(0, Vec::len)
            })
            .unwrap_or(0)
    }

    fn gamepad_mode_name(&self) -> &'static str {
        let mode = self
            .live
            .lock()
            .ok()
            .and_then(|live| live.status["gamepad"]["mode"].as_str().map(str::to_string));
        match mode.as_deref() {
            Some("navi") => "navi",
            Some("game") => "game",
            _ => "off",
        }
    }

    fn keyboard_content(&mut self, ui: &mut Ui, body: Vec2) {
        let mapped_keys = self
            .keymap
            .effective()
            .filter_map(|bind| bind.key_id)
            .collect::<BTreeSet<_>>()
            .len();
        let extra_keys = self
            .keymap
            .effective()
            .filter(|bind| bind.key_id.is_none())
            .count();
        let duplicates = self
            .keymap
            .binds
            .iter()
            .filter(|bind| bind.duplicate)
            .count();
        self.keymap_toolbar(ui, mapped_keys, extra_keys, duplicates);
        ui.add_space(4.0);

        let pressed = pressed_key_ids(ui.ctx());
        let index = keymap_index(&self.keymap);
        let query = self.keymap_search.trim().to_ascii_lowercase();
        let selected = self.keymap_selected.clone();
        let mut filtered: Vec<&keymap::NiriBind> = self
            .keymap
            .binds
            .iter()
            .filter(|bind| selected.as_deref().is_none_or(|id| bind.key_id == Some(id)))
            .filter(|bind| query.is_empty() || keymap_matches(bind, &query))
            .collect();
        filtered.sort_by_key(|bind| bind.shadowed || bind.duplicate);

        let remaining = ui.available_size();
        let mut clicked = None;
        if body.x >= 880.0 {
            // Wide layout: board on the left, bind table on the right. The board
            // keeps its 15-key width and never stretches to fill the column.
            let cell_by_height = ((remaining.y - 24.0) / 6.0).clamp(12.0, 40.0);
            let map_w = (15.0 * cell_by_height + 18.0).clamp(320.0, 640.0);
            let list_w = (body.x - map_w - 14.0).max(260.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(map_w, remaining.y),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_width(map_w);
                        clicked = self.keyboard_map(ui, &pressed, &index, &query);
                    },
                );
                ui.add_space(14.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(list_w, remaining.y),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_width(list_w);
                        keymap_list(ui, &filtered, remaining.y);
                    },
                );
            });
        } else {
            let map_h = (remaining.y * 0.55).max(150.0);
            ui.allocate_ui_with_layout(
                Vec2::new(remaining.x, map_h),
                Layout::top_down(Align::Min),
                |ui| {
                    clicked = self.keyboard_map(ui, &pressed, &index, &query);
                },
            );
            ui.add_space(6.0);
            let list_h = (remaining.y - map_h - 8.0).max(80.0);
            keymap_list(ui, &filtered, list_h);
        }
        if let Some(id) = clicked {
            self.keymap_selected = if self.keymap_selected.as_deref() == Some(id) {
                None
            } else {
                Some(id.to_string())
            };
        }
    }

    fn keymap_toolbar(
        &mut self,
        ui: &mut Ui,
        mapped_keys: usize,
        extra_keys: usize,
        duplicates: usize,
    ) {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.keymap_search)
                    .hint_text("Filter action, hotkey, or title")
                    .desired_width(230.0),
            );
            if !self.keymap_search.is_empty() && ui.small_button("Clear").clicked() {
                self.keymap_search.clear();
            }
            if let Some(selected) = self.keymap_selected.clone()
                && ui
                    .button(format!("{}  ×", keymap::key_label(&selected)))
                    .on_hover_text("Clear the selected key")
                    .clicked()
            {
                self.keymap_selected = None;
            }
            if ui
                .button("Reload")
                .on_hover_text("Re-read the Niri config and its includes")
                .clicked()
            {
                self.reload_keymap();
            }
            let mut stats = format!(
                "{} binds · {mapped_keys} mapped keys · {extra_keys} extra keys · {} files",
                self.keymap.effective_count(),
                self.keymap.files.len()
            );
            if duplicates > 0 {
                stats.push_str(&format!(" · {duplicates} duplicate"));
            }
            if !self.keymap.errors.is_empty() {
                stats.push_str(&format!(" · {} errors", self.keymap.errors.len()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(error) = self.keymap.errors.first() {
                    ui.label(RichText::new("config error").size(10.0).color(ERROR))
                        .on_hover_text(error);
                } else {
                    ui.label(
                        RichText::new(&stats)
                            .monospace()
                            .size(10.0)
                            .color(if duplicates > 0 { WARN } else { TEXT_DIM }),
                    );
                }
            });
        });
    }

    fn keyboard_map(
        &self,
        ui: &mut Ui,
        pressed: &BTreeSet<&'static str>,
        index: &HashMap<&'static str, Vec<&keymap::NiriBind>>,
        query: &str,
    ) -> Option<&'static str> {
        let avail = ui.available_size();
        let legend_h = keyboard_legend_height(avail);
        let cell = keyboard_cell(avail);
        let unit = cell / 4.0;
        let gap = (unit * 0.18).clamp(1.0, 2.8);
        let board_w = 15.0 * cell + 10.0;
        let board_h = 6.0 * cell + 10.0;
        let (outer, _) =
            ui.allocate_exact_size(Vec2::new(avail.x, board_h + legend_h + 6.0), Sense::hover());
        let board = Rect::from_min_size(
            Pos2::new(outer.center().x - board_w / 2.0, outer.min.y),
            Vec2::new(board_w, board_h),
        );
        let painter = ui.painter_at(outer);
        painter.rect_filled(board, 10.0, FIELD_BG);
        painter.rect_stroke(
            board,
            10.0,
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
        let mut clicked = None;
        for (row_index, keys) in keymap::ANSI_ROWS.iter().enumerate() {
            let y = board.min.y + 5.0 + row_index as f32 * cell;
            let mut x = board.min.x + 5.0;
            for (id, units) in keys.iter() {
                let cap_width = *units as f32 * unit;
                if id.is_empty() {
                    x += cap_width;
                    continue;
                }
                let cap = Rect::from_min_size(
                    Pos2::new(x + gap * 0.5, y + gap * 0.5),
                    Vec2::new(cap_width - gap, cell - gap),
                );
                let binds = index.get(id).map(Vec::as_slice).unwrap_or_default();
                let bound = binds.len();
                let is_pressed = pressed.contains(id);
                let is_selected = self.keymap_selected.as_deref() == Some(*id);
                let search_hit =
                    !query.is_empty() && binds.iter().any(|bind| keymap_matches(bind, query));
                let (fill, stroke) = if is_pressed {
                    (
                        Color32::from_rgba_unmultiplied(116, 162, 255, 110),
                        Stroke::new(1.5_f32, Color32::WHITE),
                    )
                } else if is_selected {
                    (Color32::from_rgb(46, 63, 90), Stroke::new(1.4_f32, ACCENT))
                } else if search_hit {
                    (Color32::from_rgb(64, 53, 30), Stroke::new(1.2_f32, WARN))
                } else if bound > 0 {
                    (
                        Color32::from_rgb(38, 50, 70),
                        Stroke::new(1.0_f32, Color32::from_rgb(78, 112, 166)),
                    )
                } else {
                    (
                        Color32::from_rgb(24, 27, 33),
                        Stroke::new(1.0_f32, Color32::from_rgb(35, 40, 48)),
                    )
                };
                painter.rect_filled(cap, 4.0, fill);
                painter.rect_stroke(cap, 4.0, stroke, StrokeKind::Inside);
                if bound > 1 {
                    painter.circle_filled(Pos2::new(cap.max.x - 4.5, cap.max.y - 4.5), 2.0, ACCENT);
                }
                let label = keymap::key_label(id);
                if !label.is_empty() {
                    painter.text(
                        cap.center(),
                        Align2::CENTER_CENTER,
                        label,
                        FontId::monospace((cell * 0.31).clamp(7.0, 13.0)),
                        if is_pressed {
                            Color32::WHITE
                        } else {
                            TEXT_MUTED
                        },
                    );
                }
                let response =
                    ui.interact(cap, ui.id().with(("keyboard-key", *id)), Sense::click());
                if response.clicked() {
                    clicked = Some(*id);
                }
                if response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    response.on_hover_ui(|ui| {
                        ui.label(RichText::new(keymap::key_label(id)).strong().size(12.0));
                        if binds.is_empty() {
                            ui.label(RichText::new("Unbound").size(10.0).color(TEXT_DIM));
                        }
                        for bind in binds.iter().take(6) {
                            ui.label(
                                RichText::new(format!(
                                    "{}   {}",
                                    bind.hotkey_text(),
                                    bind.action_text()
                                ))
                                .monospace()
                                .size(10.0)
                                .color(if bind.shadowed {
                                    TEXT_DIM
                                } else {
                                    TEXT
                                }),
                            );
                        }
                    });
                }
                x += cap_width;
            }
        }
        clicked
    }

    fn reload_keymap(&mut self) {
        self.keymap = keymap::NiriKeymap::load_default();
        self.keymap_at = Instant::now();
    }
}

fn keymap_index(keymap: &keymap::NiriKeymap) -> HashMap<&'static str, Vec<&keymap::NiriBind>> {
    let mut index: HashMap<&'static str, Vec<&keymap::NiriBind>> = HashMap::new();
    for bind in keymap.effective() {
        if let Some(id) = bind.key_id {
            index.entry(id).or_default().push(bind);
        }
    }
    index
}

fn keymap_matches(bind: &keymap::NiriBind, query: &str) -> bool {
    bind.hotkey_text().to_ascii_lowercase().contains(query)
        || bind.action_text().to_ascii_lowercase().contains(query)
        || bind
            .title
            .as_deref()
            .is_some_and(|title| title.to_ascii_lowercase().contains(query))
}

/// Largest 1u key edge. Without the cap a wide layout stretches one key across
/// the panel and the board stops reading as a keyboard.
const KEYBOARD_MAX_KEY: f32 = 40.0;
/// Smallest 1u key edge that still reads as a keyboard in a short layout.
const KEYBOARD_MIN_KEY: f32 = 9.0;

fn keyboard_legend_height(available: Vec2) -> f32 {
    let _ = available;
    0.0
}

/// Fit the 15x6 unit board into the page, bounded by both dimensions so keys
/// stay square however the splitter is dragged.
fn keyboard_cell(available: Vec2) -> f32 {
    ((available.x - 12.0) / 15.0)
        .min((available.y - keyboard_legend_height(available) - 12.0) / 6.0)
        .clamp(KEYBOARD_MIN_KEY, KEYBOARD_MAX_KEY)
}

fn keymap_list(ui: &mut Ui, binds: &[&keymap::NiriBind], height: f32) {
    let width = ui.available_width();
    let source_w = (width * 0.22).clamp(110.0, 170.0);
    let hotkey_w = (width * 0.30).clamp(120.0, 210.0);
    let action_w = (width - hotkey_w - source_w - 18.0).max(80.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        column_header(ui, "Hotkey", hotkey_w);
        column_header(ui, "Action", action_w);
        column_header(ui, "Source", source_w);
    });
    ui.add_space(2.0);
    ui.separator();
    ScrollArea::vertical()
        .id_salt("keymap-bind-list")
        .max_height((height - 32.0).max(40.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(width);
            if binds.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("No matching binds")
                        .size(11.0)
                        .color(TEXT_DIM),
                );
                return;
            }
            for (index, bind) in binds.iter().enumerate() {
                keymap_row(ui, bind, index, hotkey_w, action_w, source_w);
            }
        });
}

/// Fixed-width, left-aligned cell. `Ui::add_sized` centers its widget, which
/// made table columns look ragged; this keeps every row on the same grid.
fn text_cell(ui: &mut Ui, width: f32, height: f32, text: RichText) -> egui::Response {
    ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.set_min_height(height);
            ui.add(egui::Label::new(text).truncate())
        },
    )
    .inner
}

fn column_header(ui: &mut Ui, label: &str, width: f32) {
    text_cell(
        ui,
        width,
        18.0,
        RichText::new(label).size(10.0).color(TEXT_DIM),
    );
}

fn keymap_row(
    ui: &mut Ui,
    bind: &keymap::NiriBind,
    index: usize,
    hotkey_w: f32,
    action_w: f32,
    source_w: f32,
) {
    let fill = if index % 2 == 1 {
        CARD
    } else {
        Color32::TRANSPARENT
    };
    egui::Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin::symmetric(2, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let hotkey_color = if bind.duplicate {
                    ERROR
                } else if bind.shadowed {
                    TEXT_DIM
                } else {
                    TEXT
                };
                let hotkey = text_cell(
                    ui,
                    hotkey_w,
                    19.0,
                    RichText::new(bind.hotkey_text())
                        .monospace()
                        .size(11.0)
                        .color(hotkey_color),
                );
                let action = text_cell(
                    ui,
                    action_w,
                    19.0,
                    RichText::new(bind.action_text())
                        .monospace()
                        .size(11.0)
                        .color(if bind.shadowed { TEXT_DIM } else { TEXT_MUTED }),
                );
                let source = bind.file.file_name().and_then(|name| name.to_str());
                let detail = text_cell(
                    ui,
                    source_w,
                    19.0,
                    RichText::new(source.unwrap_or(""))
                        .size(10.5)
                        .color(if bind.duplicate {
                            ERROR
                        } else if bind.shadowed {
                            WARN
                        } else {
                            TEXT_DIM
                        }),
                );
                let mut hover = format!(
                    "{}\n{}\n{}\n{}",
                    bind.hotkey_text(),
                    bind.action_text(),
                    bind.title.as_deref().unwrap_or("(no overlay title)"),
                    bind.file.display()
                );
                if bind.duplicate {
                    hover.push_str("\nNiri refuses to start when one binds block repeats a key");
                } else if bind.shadowed {
                    hover.push_str("\nA later bind replaces this one");
                }
                hotkey.on_hover_text(&hover);
                action.on_hover_text(&hover);
                detail.on_hover_text(&hover);
            });
        });
}

fn metric_chip(ui: &mut Ui, label: &str, value: impl ToString) {
    egui::Frame::new()
        .fill(FIELD_BG)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(8.5).color(TEXT_DIM));
                ui.label(
                    RichText::new(value.to_string())
                        .monospace()
                        .size(9.0)
                        .color(TEXT),
                );
            });
        });
}

fn on_off(value: Option<bool>) -> &'static str {
    if value.unwrap_or(false) { "on" } else { "off" }
}

fn pressed_key_ids(ctx: &egui::Context) -> BTreeSet<&'static str> {
    let mut pressed = BTreeSet::new();
    ctx.input(|input| {
        for key in &input.keys_down {
            if let Some(id) = egui_key_id(*key) {
                pressed.insert(id);
            }
        }
        let modifiers = input.modifiers;
        if modifiers.shift {
            pressed.insert("shiftleft");
        }
        if modifiers.ctrl {
            pressed.insert("ctrlleft");
        }
        if modifiers.alt {
            pressed.insert("altleft");
        }
        if modifiers.mac_cmd {
            pressed.insert("superleft");
        }
    });
    pressed
}

fn egui_key_id(key: egui::Key) -> Option<&'static str> {
    Some(match key {
        egui::Key::A => "a",
        egui::Key::B => "b",
        egui::Key::C => "c",
        egui::Key::D => "d",
        egui::Key::E => "e",
        egui::Key::F => "f",
        egui::Key::G => "g",
        egui::Key::H => "h",
        egui::Key::I => "i",
        egui::Key::J => "j",
        egui::Key::K => "k",
        egui::Key::L => "l",
        egui::Key::M => "m",
        egui::Key::N => "n",
        egui::Key::O => "o",
        egui::Key::P => "p",
        egui::Key::Q => "q",
        egui::Key::R => "r",
        egui::Key::S => "s",
        egui::Key::T => "t",
        egui::Key::U => "u",
        egui::Key::V => "v",
        egui::Key::W => "w",
        egui::Key::X => "x",
        egui::Key::Y => "y",
        egui::Key::Z => "z",
        egui::Key::Num0 => "0",
        egui::Key::Num1 => "1",
        egui::Key::Num2 => "2",
        egui::Key::Num3 => "3",
        egui::Key::Num4 => "4",
        egui::Key::Num5 => "5",
        egui::Key::Num6 => "6",
        egui::Key::Num7 => "7",
        egui::Key::Num8 => "8",
        egui::Key::Num9 => "9",
        egui::Key::ArrowUp => "up",
        egui::Key::ArrowDown => "down",
        egui::Key::ArrowLeft => "left",
        egui::Key::ArrowRight => "right",
        egui::Key::Escape => "escape",
        egui::Key::Tab => "tab",
        egui::Key::Backspace => "backspace",
        egui::Key::Enter => "return",
        egui::Key::Space => "space",
        egui::Key::Insert => "insert",
        egui::Key::Delete => "delete",
        egui::Key::Minus => "minus",
        egui::Key::Equals => "equal",
        egui::Key::Comma => "comma",
        egui::Key::Period => "period",
        egui::Key::Slash => "slash",
        egui::Key::Backslash => "backslash",
        egui::Key::Semicolon => "semicolon",
        egui::Key::Quote => "quote",
        egui::Key::Backtick => "grave",
        egui::Key::OpenBracket => "bracketleft",
        egui::Key::CloseBracket => "bracketright",
        egui::Key::F1 => "f1",
        egui::Key::F2 => "f2",
        egui::Key::F3 => "f3",
        egui::Key::F4 => "f4",
        egui::Key::F5 => "f5",
        egui::Key::F6 => "f6",
        egui::Key::F7 => "f7",
        egui::Key::F8 => "f8",
        egui::Key::F9 => "f9",
        egui::Key::F10 => "f10",
        egui::Key::F11 => "f11",
        egui::Key::F12 => "f12",
        _ => return None,
    })
}

impl eframe::App for StudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let (undo, redo, save) = ctx.input_mut(|input| {
            let ctrl = input.modifiers.matches_logically(Modifiers::CTRL);
            (
                ctrl && !input.modifiers.shift && input.consume_key(Modifiers::CTRL, Key::Z),
                ctrl && (input.consume_key(Modifiers::CTRL, Key::Y)
                    || (input.modifiers.shift && input.consume_key(Modifiers::CTRL, Key::Z))),
                ctrl && input.consume_key(Modifiers::CTRL, Key::S),
            )
        });
        if redo {
            self.redo();
        } else if undo {
            self.undo();
        } else if save && self.dirty() {
            self.save(true);
        }
        self.refresh_validation();
        self.ensure_textures(ctx);
        self.command_bar(ctx);
        self.action_bar(ctx);
        if ctx.screen_rect().width() >= 700.0 {
            self.nav_rail(ctx);
        } else {
            self.nav_strip(ctx);
        }
        self.content(ctx);
        self.sync_history();
        // Live frames wake egui from the stream thread as they arrive.
        // This slow tick only ages the "last frame" readout and covers the
        // popup/keyboard views, which have no pushed feed of their own.
        if matches!(
            self.section,
            Section::Controller | Section::Popup | Section::Keyboard
        ) {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

fn configure(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.extreme_bg_color = FIELD_BG;
    visuals.faint_bg_color = CARD;
    visuals.text_edit_bg_color = Some(FIELD_BG);
    visuals.selection.bg_fill =
        Color32::from_rgba_unmultiplied(ACCENT.r(), ACCENT.g(), ACCENT.b(), 80);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.inactive.bg_fill = WIDGET_INACTIVE_BG;
    visuals.widgets.inactive.weak_bg_fill = WIDGET_INACTIVE_BG;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.hovered.bg_fill = WIDGET_HOVERED_BG;
    visuals.widgets.hovered.weak_bg_fill = WIDGET_HOVERED_BG;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.bg_fill = WIDGET_ACTIVE_BG;
    visuals.widgets.active.weak_bg_fill = WIDGET_ACTIVE_BG;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 4.0);
    style.spacing.interact_size.y = 22.0;
    ctx.set_style(style);
}

fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let response = egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
    ui.add_space(10.0);
    response.inner
}

fn load_texture(ctx: &egui::Context, template: Template) -> Option<TextureHandle> {
    let image = image::load_from_memory(template.image()).ok()?;
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let pixels = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(template.texture_name(), pixels, TextureOptions::LINEAR))
}

fn preview_image_size(max: Vec2, image: Vec2) -> Option<Vec2> {
    let inner = max - Vec2::splat(2.0);
    let scale = (inner.x / image.x).min(inner.y / image.y).min(1.0);
    (scale > 0.0).then_some(image * scale)
}

/// Attach the catalog hover text for a `ui.*` key to a widget response.
fn tt(response: egui::Response, key: &str) -> egui::Response {
    match i18n::hover_for_key(key) {
        Some(hover) => response.on_hover_text(hover),
        None => response,
    }
}

/// Draw the history controls as vector icons instead of relying on a font's
/// Unicode arrow coverage. This keeps the buttons visible across systems.
fn history_icon_button(ui: &mut Ui, enabled: bool, redo: bool, key: &str) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("").min_size(Vec2::new(28.0, 24.0)),
    );
    let rect = response.rect.shrink2(Vec2::new(7.0, 5.0));
    let color = if enabled { TEXT } else { TEXT_DIM };
    let stroke = Stroke::new(1.7_f32, color);
    let center = rect.center();
    let radius = (rect.width().min(rect.height()) * 0.48).max(3.0);
    let arc_rect = Rect::from_center_size(
        Pos2::new(center.x, center.y),
        Vec2::new(radius * 2.0, radius * 1.65),
    );
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = std::f32::consts::PI * 1.5;
    let mut points = Vec::with_capacity(25);
    for index in 0..=24 {
        let angle = start + sweep * index as f32 / 24.0;
        let unit = Vec2::new(angle.cos(), angle.sin());
        let point = Pos2::new(
            if redo {
                arc_rect.center().x - unit.x * arc_rect.width() * 0.5
            } else {
                arc_rect.center().x + unit.x * arc_rect.width() * 0.5
            },
            arc_rect.center().y + unit.y * arc_rect.height() * 0.5,
        );
        points.push(point);
    }
    ui.painter().add(egui::Shape::line(points.clone(), stroke));
    let tip = points[points.len() - 1];
    let direction = if redo { 1.0 } else { -1.0 };
    ui.painter()
        .line_segment([tip, tip + Vec2::new(-direction * 4.0, -3.0)], stroke);
    ui.painter()
        .line_segment([tip, tip + Vec2::new(-direction * 4.0, 3.0)], stroke);
    tt(response, key)
}

/// Directory containing the config file, with `~` expanded.
fn theme_config_dir(config_path: &str) -> PathBuf {
    let expanded = expand_home(config_path.trim());
    expanded
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Collapse an absolute path under `$HOME` back to `~/...`, matching the
/// stored theme style.
fn collapse_home(path: &Path) -> String {
    if let Some(home) = env::var_os("HOME") {
        let home = PathBuf::from(home);
        if let Ok(rest) = path.strip_prefix(&home) {
            return format!("~/{}", rest.display());
        }
    }
    path.display().to_string()
}

/// Resolve a stored theme value the same way the daemon does: `~/` against
/// `$HOME`, absolute as-is, relative against the config directory.
fn normalize_theme_path(value: &str, config_path: &str) -> PathBuf {
    let expanded = expand_home(value.trim());
    if expanded.is_absolute() {
        expanded
    } else {
        theme_config_dir(config_path).join(expanded)
    }
}

fn theme_display_name(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

/// Theme files beside the config (`themes/*.toml` and `*.toml`, excluding
/// the config itself), collapsed to `~/...` and sorted. Only existing files
/// are ever offered, so the dropdown can never select an invalid path.
fn theme_candidates(config_path: &str) -> Vec<String> {
    let dir = theme_config_dir(config_path);
    let config_file = expand_home(config_path.trim())
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string();
    let mut candidates = Vec::new();
    for scan in [dir.join("themes"), dir.clone()] {
        let Ok(entries) = fs::read_dir(&scan) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                continue;
            }
            if scan == dir
                && path.file_name().and_then(|name| name.to_str()) == Some(config_file.as_str())
            {
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let collapsed = collapse_home(&path);
            if !candidates.contains(&collapsed) {
                candidates.push(collapsed);
            }
        }
    }
    candidates.sort();
    candidates
}

/// Seed content for a new theme file: a `[style]` table with the currently
/// edited background/accent/text (or built-in defaults), which always
/// passes the daemon theme validator.
fn theme_seed(model: &Value) -> String {
    let pick =
        |key: &str, fallback: &str| model["style"][key].as_str().unwrap_or(fallback).to_string();
    format!(
        "# Created by niri-xmb Config Studio. Every key under [style] is\n\
         # optional; delete a line to fall back to the built-in default.\n\
         [style]\n\
         background = \"{}\"\n\
         accent = \"{}\"\n\
         text = \"{}\"\n",
        pick("background", "#f2141218"),
        pick("accent", "#ffd0bcff"),
        pick("text", "#ffe6e1e5"),
    )
}

/// Create `themes/custom-N.toml` beside the config with valid seeded
/// defaults and return its collapsed path. The file is validated before it
/// is handed back, so an invalid path is never installed as a placeholder.
fn create_theme_file(config_path: &str, model: &Value) -> Option<String> {
    let dir = theme_config_dir(config_path);
    let themes = dir.join("themes");
    fs::create_dir_all(&themes).ok()?;
    let expanded_config = expand_home(config_path.trim());
    for index in 1..1000 {
        let candidate = themes.join(format!("custom-{index}.toml"));
        if candidate.exists() {
            continue;
        }
        fs::write(&candidate, theme_seed(model)).ok()?;
        let collapsed = collapse_home(&candidate);
        if Config::validate_theme_reference(&collapsed, &expanded_config).is_err() {
            fs::remove_file(&candidate).ok()?;
            return None;
        }
        return Some(collapsed);
    }
    None
}

fn draw_cursor_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let size = rect.width().min(rect.height()).clamp(14.0, 20.0);
    let origin = rect.center() - Vec2::new(size * 0.45, size * 0.50);
    let pts = [
        origin + Vec2::new(0.0, 0.0),
        origin + Vec2::new(size * 0.82, size * 0.60),
        origin + Vec2::new(size * 0.48, size * 0.60),
        origin + Vec2::new(size * 0.70, size * 1.02),
        origin + Vec2::new(size * 0.52, size * 1.08),
        origin + Vec2::new(size * 0.32, size * 0.68),
        origin + Vec2::new(0.0, size * 0.85),
    ];
    painter.add(egui::Shape::convex_polygon(
        pts.to_vec(),
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 45),
        Stroke::new(1.4_f32, color),
    ));
}

fn draw_scroll_wheel_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    let w = 12.0_f32;
    let h = 18.0_f32;
    let body_rect = Rect::from_center_size(center, Vec2::new(w, h));
    painter.rect_filled(
        body_rect,
        5.0,
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30),
    );
    painter.rect_stroke(
        body_rect,
        5.0,
        Stroke::new(1.3_f32, color),
        StrokeKind::Inside,
    );
    // Upper center wheel capsule
    let wheel_rect =
        Rect::from_center_size(Pos2::new(center.x, center.y - 3.2), Vec2::new(3.0, 6.0));
    painter.rect_filled(wheel_rect, 1.5, color);
    // Subtle tick line below wheel
    painter.line_segment(
        [
            Pos2::new(center.x, center.y + 2.5),
            Pos2::new(center.x, center.y + 5.5),
        ],
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 120),
        ),
    );
}

/// Lay a fixed field table out in two columns when `wide`, else in one, so a
/// wide and a narrow layout share a single copy of the list.
fn two_columns<T>(ui: &mut Ui, wide: bool, items: &[T], mut add: impl FnMut(&mut Ui, &T)) {
    if wide {
        let left = items.len().div_ceil(2);
        ui.columns(2, |cols| {
            for (index, item) in items.iter().enumerate() {
                add(&mut cols[usize::from(index >= left)], item);
            }
        });
    } else {
        for item in items {
            add(ui, item);
        }
    }
}

fn mini_heading(ui: &mut Ui, text: &str) {
    let response = ui.add(
        egui::Label::new(RichText::new(text).size(10.5).strong().color(TEXT_DIM))
            .sense(Sense::hover()),
    );
    if let Some(hover) = i18n::hover_for(None, text) {
        response.on_hover_text(hover);
    }
    ui.add_space(2.0);
}

/// Clickable disclosure heading with the same vector chevron the telemetry
/// header uses. Returns true exactly once per click so the caller can flip its
/// own state field.
fn paint_handle(painter: &egui::Painter, center: Pos2, color: Color32, active: bool) {
    let radius = if active { 6.5 } else { 5.0 };
    painter.circle_filled(center, radius, color);
    painter.circle_stroke(
        center,
        radius + 1.0,
        Stroke::new(1.0_f32, Color32::from_rgb(240, 244, 250)),
    );
}

fn nav_item(ui: &mut Ui, selected: bool, label: &str) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, 7.0, NAV_SELECTED);
        let bar = Rect::from_min_max(
            Pos2::new(rect.min.x, rect.min.y + 9.0),
            Pos2::new(rect.min.x + 3.0, rect.max.y - 9.0),
        );
        ui.painter().rect_filled(bar, 1.5, ACCENT);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, 7.0, Color32::from_rgba_unmultiplied(255, 255, 255, 8));
    }
    ui.painter().text(
        Pos2::new(rect.min.x + 13.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        if selected {
            Color32::from_rgb(236, 241, 250)
        } else {
            Color32::from_rgb(190, 198, 211)
        },
    );
    if response.hovered() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CurvePoint {
    pull: f32,
    output: f32,
}

fn trigger_shape(value: f32, deadzone: f32, curve: f32, points: &[CurvePoint]) -> f32 {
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
fn axis_shape(input: f32, deadzone: f32, curve: f32) -> f32 {
    let input = input.clamp(0.0, 1.0);
    if input <= deadzone {
        return 0.0;
    }
    let normalized = ((input - deadzone) / (1.0 - deadzone).max(0.001)).clamp(0.0, 1.0);
    normalized.powf(curve.max(0.05))
}

/// Short on-screen name for a configured speed input axis.
fn trigger_axis_label(axis: &str) -> &str {
    match axis {
        "ABS_Z" => "LT",
        "ABS_RZ" => "RT",
        other => other,
    }
}

/// Digital fallback button for an analog trigger axis in live telemetry.
fn trigger_axis_button(axis: &str) -> &'static str {
    match axis {
        "ABS_RZ" => "BTN_TR2",
        _ => "BTN_TL2",
    }
}

fn style_color(value: &str) -> Color32 {
    let digits = value.strip_prefix('#').unwrap_or("");
    let parse = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).unwrap_or(0);
    match digits.len() {
        6 => Color32::from_rgb(parse(0), parse(2), parse(4)),
        8 => Color32::from_rgba_unmultiplied(parse(2), parse(4), parse(6), parse(0)),
        _ => Color32::TRANSPARENT,
    }
}

/// Serialise a picked colour back to the daemon's `#AARRGGBB` hex syntax
/// (alpha first), matching `StyleColor`'s display format. Un-premultiplies
/// first: `Color32` stores premultiplied channels, so writing the raw values
/// would darken every translucent colour on each picker edit.
fn color_to_hex(color: Color32) -> String {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    format!("#{a:02X}{r:02X}{g:02X}{b:02X}")
}

fn main() -> Result<()> {
    if env::args().any(|arg| arg == "--print-strings") {
        print!("{}", i18n::en_template_json());
        return Ok(());
    }
    let (config, niri_xmb) = parse_args()?;
    // Single instance with takeover: a new launch terminates the old studio
    // and becomes active, so duplicate windows and orphaned subscribe streams
    // cannot accumulate. The guard holds the flock until process exit.
    let _instance = single_instance::acquire_single_instance()?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("niri-xmb-config-studio")
            .with_inner_size([1440.0, 920.0])
            .with_min_inner_size([1180.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native(
        "niri-xmb config",
        options,
        Box::new(move |cc| Ok(Box::new(StudioApp::new(cc, config, niri_xmb)))),
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    Ok(())
}

fn parse_args() -> Result<(PathBuf, PathBuf)> {
    let mut config = PathBuf::from(DEFAULT_CONFIG);
    let mut niri_xmb = PathBuf::from(default_niri_xmb());
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => config = PathBuf::from(args.next().context("--config needs a path")?),
            "--niri-xmb" => {
                niri_xmb = PathBuf::from(args.next().context("--niri-xmb needs a path")?)
            }
            "-h" | "--help" => {
                println!(
                    "usage: niri-xmb-config-studio [--config PATH] [--niri-xmb PATH] [--print-strings]\n\
                     Native TOML editor. Validation and save use the niri-xmb binary.\n\
                     --print-strings prints the English display-text template (locales/en.json) and exits."
                );
                std::process::exit(0);
            }
            other => anyhow::bail!("unknown argument {other:?}"),
        }
    }
    Ok((expand_home(&config), expand_home(&niri_xmb)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use widgets::segmented_option_label;

    #[test]
    fn popup_tabs_keep_the_popup_sections_in_order() {
        assert_eq!(PopupTab::ALL.len(), 4);
        assert_eq!(
            PopupTab::ALL.map(PopupTab::label),
            [
                "Panel & Placements",
                "Behavior, Peek & Animation",
                "Theme & Colors",
                "Bars",
            ]
        );
        assert_eq!(segmented_option_label("follow_active"), "Follow Active");
        assert_eq!(segmented_option_label("center"), "Center");
    }

    #[test]
    fn urgent_preview_marks_only_the_selected_window_in_a_copy() {
        let mut snapshot = snapshot_from_json(&json!({
            "outputs": [{
                "name": "DP-1",
                "width": 1920,
                "height": 1080,
                "workspaces": [{
                    "id": 7,
                    "index": 1,
                    "focused": true,
                    "windows": [
                        {"id": 11, "workspace_id": 7, "app_id": "one", "title": "One", "column": 0, "row": 0},
                        {"id": 12, "workspace_id": 7, "app_id": "two", "title": "Two", "column": 1, "row": 0}
                    ]
                }]
            }],
            "focused_window": 11
        }))
        .expect("snapshot parses");
        let selection = PreviewSelection {
            output: "DP-1".to_string(),
            workspace_id: 7,
            window_id: Some(12),
        };
        StudioApp::mark_preview_urgent(&mut snapshot, Some(&selection));
        assert!(!snapshot.window(11).expect("window 11").urgent);
        assert!(snapshot.window(12).expect("window 12").urgent);
    }

    #[test]
    fn preview_image_stays_inside_a_large_stage() {
        let size = preview_image_size(Vec2::new(1600.0, 900.0), Vec2::new(640.0, 240.0))
            .expect("large preview stage should have room");
        assert!(size.x <= 1598.0 && size.y <= 898.0);
        assert!((size.x / size.y - 640.0 / 240.0).abs() < 0.01);
    }

    #[test]
    fn theme_seed_passes_daemon_validation() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-theme-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("themes")).unwrap();
        let config_path = dir.join("config.toml");
        fs::write(&config_path, "[popup]\n").unwrap();
        for model in [
            json!({}),
            json!({"style": {"background": "#f2141218", "accent": "#ffd0bcff"}}),
        ] {
            let seed_path = dir.join("themes").join("seed.toml");
            fs::write(&seed_path, theme_seed(&model)).unwrap();
            Config::validate_theme_reference("themes/seed.toml", &config_path)
                .expect("seeded theme must validate");
            fs::remove_file(&seed_path).ok();
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn theme_discovery_lists_files_and_creation_selects_valid_file() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-theme-new-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("themes")).unwrap();
        let config_path = dir.join("config.toml");
        fs::write(&config_path, "[popup]\n").unwrap();
        fs::write(dir.join("themes").join("a.toml"), "[style]\n").unwrap();
        fs::write(dir.join("themes").join("b.toml"), "[style]\n").unwrap();
        let config_str = config_path.display().to_string();
        let candidates = theme_candidates(&config_str);
        assert_eq!(candidates.len(), 2, "{candidates:?}");
        assert!(candidates.iter().all(|path| path.ends_with(".toml")));
        // The config file itself is never offered, even though it is TOML.
        assert!(!candidates.iter().any(|path| path.ends_with("config.toml")));

        let created = create_theme_file(&config_str, &json!({})).expect("create theme");
        assert!(created.ends_with("custom-1.toml"), "{created}");
        assert!(
            normalize_theme_path(&created, &config_str).is_file(),
            "created file must exist"
        );
        Config::validate_theme_reference(&created, &expand_home(&config_str))
            .expect("created theme must validate");
        let again = theme_candidates(&config_str);
        assert_eq!(again.len(), 3, "{again:?}");
        let second = create_theme_file(&config_str, &json!({})).expect("create again");
        assert_ne!(created, second);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn color_hex_round_trips_through_picker_format() {
        // Opaque `#RRGGBB` parses to full alpha and writes back explicitly.
        assert_eq!(color_to_hex(style_color("#E9E1E0")), "#FFE9E1E0");
        // Translucent `#AARRGGBB` survives a picker edit within one step per
        // channel (`Color32` stores premultiplied values) and is stable:
        // a second edit changes nothing further.
        for hex in ["#B8221D1D", "#FFDEBFC2", "#36000000"] {
            let once = color_to_hex(style_color(hex));
            let twice = color_to_hex(style_color(&once));
            assert_eq!(once, twice, "picker edit should be stable for {hex}");
            for (got, expected) in
                once.chars()
                    .skip(1)
                    .zip(hex.chars().skip(1))
                    .map(|(got, expected)| {
                        (
                            u8::from_str_radix(&got.to_string(), 16).unwrap() as i16,
                            u8::from_str_radix(&expected.to_string(), 16).unwrap() as i16,
                        )
                    })
            {
                assert!(
                    (got - expected).abs() <= 1,
                    "picker edit of {hex} drifted to {once}"
                );
            }
        }
        // Invalid input never panics; it previews as transparent.
        assert_eq!(style_color("not a colour"), Color32::TRANSPARENT);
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

    #[test]
    fn keyboard_cell_keeps_key_proportions() {
        // Wide layouts must not stretch one key across the panel.
        let wide = keyboard_cell(Vec2::new(1800.0, 400.0));
        assert_eq!(wide, KEYBOARD_MAX_KEY);

        // Short layouts are height-bound, so keys shrink with them.
        let tall = keyboard_cell(Vec2::new(1800.0, 300.0));
        let short = keyboard_cell(Vec2::new(1800.0, 120.0));
        assert!(short < tall);
        assert!(6.0 * short <= 120.0);
    }

    #[test]
    fn keyboard_cell_fits_the_dock_budget() {
        for height in [90.0_f32, 120.0, 215.0, 360.0, 700.0] {
            let available = Vec2::new(1200.0, height);
            let cell = keyboard_cell(available);
            let board = Vec2::new(
                15.0 * cell + 10.0,
                6.0 * cell + 10.0 + keyboard_legend_height(available),
            );
            assert!(
                board.x <= available.x,
                "{height}: board wider than the dock"
            );
            assert!(
                board.y <= available.y,
                "{height}: board taller than the dock"
            );
        }
        // Width-bound layouts still respect the column budget.
        let narrow = keyboard_cell(Vec2::new(240.0, 400.0));
        assert!(15.0 * narrow + 10.0 <= 240.0);
    }
}
