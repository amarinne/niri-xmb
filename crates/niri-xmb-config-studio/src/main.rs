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
mod changes;
mod controller;
mod curves;
mod i18n;
mod keymap;
mod live;
mod model;
mod prefs;
mod preview;
mod sections;
mod single_instance;
mod validation;
mod widgets;

use anyhow::{Context, Result};
use eframe::egui;
use egui::{
    Align, Align2, Color32, FontId, Key, Layout, Modifiers, Pos2, Rect, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2,
};
use niri_xmb::preview::snapshot_from_json;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::env;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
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
const HOT_SAVE_SETTLE: Duration = Duration::from_millis(150);

const _: () = {
    assert!(TIMING_SLIDER_MIN_MS <= 50);
    assert!(TIMING_SLIDER_MAX_MS >= 200);
    assert!(ANIMATION_SLIDER_STEP_MS == 5.0);
};

fn revision_cache_stale(cached: u64, current: u64) -> bool {
    cached != current
}

fn hot_save_ready(
    pending: bool,
    last_edit_at: Option<Instant>,
    pointer_down: bool,
    now: Instant,
) -> bool {
    pending
        && !pointer_down
        && last_edit_at.is_some_and(|at| now.saturating_duration_since(at) >= HOT_SAVE_SETTLE)
}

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
    "pointer.scroll-left",
    "pointer.scroll-right",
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

use controller::{AnalogView, ControllerTab, Template};
use live::{LiveState, spawn_live};
use model::{
    Consumer, ConsumerSource, DirectionBind, Patch, compute_patch, default_niri_xmb, expand_home,
    get_path, load_config, restart, validate_patch,
};
use preview::PreviewState;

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

struct SaveResult {
    generation: u64,
    model: Value,
    result: Value,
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
    model_revision: u64,
    cached_patch_revision: u64,
    cached_patch: Patch,
    is_dirty: bool,
    last_edit_at: Option<Instant>,
    hot_save_pending: bool,
    save_generation: u64,
    save_in_flight: bool,
    save_tx: Sender<SaveResult>,
    save_rx: Receiver<SaveResult>,
    sha256: String,
    section: Section,
    show_changes: bool,
    checked_patch: String,
    template: Template,
    selected: &'static str,
    context: String,
    controller_tab: ControllerTab,
    analog_view: AnalogView,
    popup_tab: PopupTab,
    source_prompt: Option<SourcePrompt>,
    error: String,
    candidate: String,
    hot_save: bool,
    selected_point: Option<(model::Consumer, usize)>,
    live: Arc<Mutex<LiveState>>,
    live_stop: Arc<AtomicBool>,
    live_thread: Option<JoinHandle<()>>,
    xbox_texture: Option<TextureHandle>,
    ds4_texture: Option<TextureHandle>,
    preview: PreviewState,
    /// Text buffers keep typed precision and invalid input visible between
    /// frames while the JSON model stores validated numeric values.
    numeric_text: HashMap<String, String>,
    color_drafts: HashMap<String, (String, Instant)>,
    keymap: keymap::NiriKeymap,
    keymap_at: Instant,
    keymap_search: String,
    keymap_selected: Option<String>,
    field_errors: Vec<validation::FieldError>,
    validated_model: Value,
    validated_model_revision: u64,
    validated_path: String,
    theme_style_keys: HashSet<String>,
    theme_file_name: String,
}

impl StudioApp {
    fn new(cc: &eframe::CreationContext<'_>, config: PathBuf, niri_xmb: PathBuf) -> Self {
        configure(&cc.egui_ctx);
        let (save_tx, save_rx) = mpsc::channel();
        let mut app = Self {
            niri_xmb: niri_xmb.clone(),
            config_path: config.display().to_string(),
            model: Value::Null,
            loaded: Value::Null,
            history_undo: Vec::new(),
            history_redo: Vec::new(),
            history_cursor: Value::Null,
            model_revision: 0,
            cached_patch_revision: u64::MAX,
            cached_patch: Patch::default(),
            is_dirty: false,
            last_edit_at: None,
            hot_save_pending: false,
            save_generation: 0,
            save_in_flight: false,
            save_tx,
            save_rx,
            sha256: String::new(),
            section: Section::Controller,
            show_changes: false,
            checked_patch: String::new(),
            template: Template::Xbox,
            selected: Template::Xbox.default_control(),
            context: "base".to_string(),
            controller_tab: ControllerTab::Bindings,
            analog_view: AnalogView::default(),
            popup_tab: PopupTab::PanelPlacements,
            source_prompt: None,
            error: String::new(),
            candidate: String::new(),
            hot_save: prefs::load_hot_save(),
            selected_point: None,
            live: Arc::new(Mutex::new(LiveState::default())),
            live_stop: Arc::new(AtomicBool::new(false)),
            live_thread: None,
            xbox_texture: None,
            ds4_texture: None,
            preview: PreviewState::new(),
            numeric_text: HashMap::new(),
            color_drafts: HashMap::new(),
            keymap: keymap::NiriKeymap::load_default(),
            keymap_at: Instant::now(),
            keymap_search: String::new(),
            keymap_selected: None,
            field_errors: Vec::new(),
            validated_model: Value::Null,
            validated_model_revision: u64::MAX,
            validated_path: String::new(),
            theme_style_keys: HashSet::new(),
            theme_file_name: String::new(),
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
            self.color_drafts.clear();
            self.candidate.clear();
            self.error = result["error"]
                .as_str()
                .unwrap_or("load failed")
                .to_string();
            self.show_changes = false;
            self.checked_patch.clear();
            return;
        }
        self.model = result["config"].clone();
        self.loaded = self.model.clone();
        self.history_undo.clear();
        self.history_redo.clear();
        self.history_cursor = self.model.clone();
        self.model_revision = self.model_revision.wrapping_add(1);
        self.cached_patch_revision = u64::MAX;
        self.is_dirty = false;
        self.last_edit_at = None;
        self.hot_save_pending = false;
        self.sha256 = result["sha256"].as_str().unwrap_or("").to_string();
        self.config_path = result["path"]
            .as_str()
            .unwrap_or(&self.config_path)
            .to_string();
        self.error.clear();
        self.numeric_text.clear();
        self.color_drafts.clear();
        self.candidate.clear();
        self.show_changes = false;
        self.checked_patch.clear();
        self.refresh_theme_info();
    }

    fn dirty(&self) -> bool {
        self.is_dirty && self.model != Value::Null
    }

    /// Recompute inline field errors from the current model. Runs once per
    /// frame; the daemon validator is the single source of truth.
    fn refresh_validation(&mut self) {
        if !revision_cache_stale(self.validated_model_revision, self.model_revision)
            && self.validated_path == self.config_path
        {
            return;
        }
        self.validated_model = self.model.clone();
        self.validated_model_revision = self.model_revision;
        self.validated_path = self.config_path.clone();
        let config_dir = expand_home(&self.config_path)
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        self.field_errors = validation::field_errors_with_dir(&self.model, &config_dir);
        if let Some(theme) = get_path(&self.model, "theme").and_then(Value::as_str)
            && let Some(message) = validation::theme_error(theme, &self.config_path)
            && !self.field_errors.iter().any(|error| error.path == "theme")
        {
            self.field_errors.push(validation::FieldError {
                path: "theme".to_string(),
                message,
            });
        }
        self.refresh_theme_info();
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

    fn refresh_theme_info(&mut self) {
        let theme = get_path(&self.model, "theme")
            .and_then(Value::as_str)
            .filter(|theme| !theme.trim().is_empty());
        let Some(theme) = theme else {
            self.theme_style_keys.clear();
            self.theme_file_name.clear();
            return;
        };
        let config_path = expand_home(&self.config_path);
        let config_dir = config_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."));
        match niri_xmb::config::Config::theme_style_keys(theme, config_dir) {
            Ok((path, keys)) => {
                self.theme_style_keys = keys.into_iter().collect();
                self.theme_file_name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(theme)
                    .to_string();
            }
            Err(_) => {
                self.theme_style_keys.clear();
                self.theme_file_name.clear();
            }
        }
    }

    pub(crate) fn theme_override_note(&self, path: &str) -> Option<String> {
        let key = path.strip_prefix(&["style", ""].join("."))?;
        self.theme_style_keys.contains(key).then(|| {
            format!(
                "Set by theme {}; this value is ignored",
                self.theme_file_name
            )
        })
    }

    fn show_field_error(&self, ui: &mut Ui, path: &str) {
        if let Some(message) = self.field_error(path) {
            ui.label(RichText::new(message).size(10.0).color(ERROR));
        }
    }

    pub(crate) fn show_theme_override(&self, ui: &mut Ui, path: &str) {
        if let Some(note) = self.theme_override_note(path) {
            ui.label(RichText::new(note).size(10.0).color(TEXT_MUTED));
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
            self.model_revision = self.model_revision.wrapping_add(1);
            self.cached_patch_revision = u64::MAX;
            self.is_dirty = true;
            self.last_edit_at = Some(Instant::now());
            self.hot_save_pending = true;
        }
    }

    fn undo(&mut self) {
        if let Some(previous) = self.history_undo.pop() {
            self.history_redo.push(self.model.clone());
            self.model = previous;
            self.history_cursor = self.model.clone();
            self.candidate.clear();
            self.model_revision = self.model_revision.wrapping_add(1);
            self.cached_patch_revision = u64::MAX;
            self.is_dirty = true;
            self.last_edit_at = Some(Instant::now());
            self.hot_save_pending = true;
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.history_redo.pop() {
            self.history_undo.push(self.model.clone());
            self.model = next;
            self.history_cursor = self.model.clone();
            self.candidate.clear();
            self.model_revision = self.model_revision.wrapping_add(1);
            self.cached_patch_revision = u64::MAX;
            self.is_dirty = true;
            self.last_edit_at = Some(Instant::now());
            self.hot_save_pending = true;
        }
    }

    fn patch(&mut self) -> &Patch {
        if revision_cache_stale(self.cached_patch_revision, self.model_revision) {
            self.cached_patch = compute_patch(&self.loaded, &self.model);
            self.cached_patch_revision = self.model_revision;
        }
        &self.cached_patch
    }

    fn validate(&mut self) {
        if self.model == Value::Null {
            return;
        }
        if self.inline_error().is_some() {
            return;
        }
        if let Some(error) = self.trigger_points_error_any() {
            self.error = error;
            return;
        }
        if self.patch().is_empty() {
            self.error.clear();
            self.candidate.clear();
            return;
        }
        let patch = self.patch().to_json();
        let result = validate_patch(
            &self.niri_xmb,
            &json!({
                "path": self.config_path,
                "sha256": self.sha256,
                "patch": patch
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
        if let Some(error) = self.trigger_points_error_any() {
            self.error = error;
            return;
        }
        if self.save_in_flight {
            return;
        }
        if self.patch().is_empty() {
            return;
        }
        let patch = self.patch().to_json();
        let payload = json!({
            "path": self.config_path,
            "sha256": self.sha256,
            "patch": patch
        });
        let niri_xmb = self.niri_xmb.clone();
        let model = self.model.clone();
        let tx = self.save_tx.clone();
        let generation = self.save_generation.wrapping_add(1);
        self.save_generation = generation;
        self.save_in_flight = true;
        std::thread::spawn(move || {
            let mut result = validate_patch(&niri_xmb, &payload, true);
            if result["ok"] == true && restart_after {
                let restart_result = restart(&niri_xmb, &json!({"path": payload["path"]}));
                if restart_result["ok"] != true {
                    result["saved"] = json!(true);
                    result["ok"] = json!(false);
                    result["error"] = restart_result["error"].clone();
                }
            }
            let _ = tx.send(SaveResult {
                generation,
                model,
                result,
            });
        });
    }

    fn poll_save(&mut self) {
        let mut latest = None;
        while let Ok(result) = self.save_rx.try_recv() {
            latest = Some(result);
        }
        let Some(result) = latest else {
            return;
        };
        if result.generation != self.save_generation {
            return;
        }
        self.save_in_flight = false;
        let saved = result.result["ok"] == true || result.result["saved"] == true;
        if let Some(candidate) = result.result["candidate"].as_str() {
            self.candidate = candidate.to_string();
        }
        if saved {
            self.sha256 = result.result["sha256"]
                .as_str()
                .unwrap_or(&self.sha256)
                .to_string();
            if result.model == self.model {
                self.loaded = result.model.clone();
                self.is_dirty = false;
                self.cached_patch_revision = u64::MAX;
                self.hot_save_pending = false;
                self.last_edit_at = None;
                self.show_changes = false;
                self.checked_patch.clear();
            }
        }
        if result.result["ok"] != true {
            self.error = result.result["error"]
                .as_str()
                .unwrap_or("save failed")
                .to_string();
        } else if result.model == self.model {
            self.error.clear();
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

    /// Bottom bar, shown only when the window is too narrow for the sidebar.
    /// It carries the same controls as the sidebar footer, in one row.
    fn action_bar(&mut self, ctx: &egui::Context, wide: bool) {
        if wide {
            return;
        }
        egui::TopBottomPanel::bottom("action-bar")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    self.action_status(ui);
                    self.history_and_changes(ui);
                    ui.separator();
                    self.apply_mode_switch(ui, 78.0);
                    self.save_control(ui, 70.0);
                });
            });
    }

    /// Sidebar footer: status line, undo/redo + Changes, one Manual / Hot save
    /// switch, and the Save button only while saving is manual. Pinned to the
    /// bottom of the rail so the content area keeps its height.
    fn sidebar_actions(&mut self, ui: &mut Ui) {
        egui::Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    self.action_status(ui);
                    ui.add_space(6.0);
                    self.history_and_changes(ui);
                    ui.add_space(8.0);
                    ui.label(RichText::new("Save mode").size(10.0).color(TEXT_DIM));
                    let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                    self.apply_mode_switch(ui, half);
                    ui.add_space(4.0);
                    let width = ui.available_width();
                    self.save_control(ui, width);
                });
            });
    }

    /// Status line: pending count, invalid-field count, or "All saved",
    /// coloured to match. One text, no extra indicator.
    fn action_status(&mut self, ui: &mut Ui) {
        let (text, color) = if !self.error.is_empty() || !self.field_errors.is_empty() {
            (format!("{} to fix", self.field_errors.len().max(1)), ERROR)
        } else if let n @ 1.. = self.pending_count() {
            (format!("{n} unsaved"), WARN)
        } else {
            ("All saved".to_string(), OK)
        };
        ui.label(RichText::new(text).size(11.5).color(color));
    }

    fn pending_count(&mut self) -> usize {
        let patch = self.patch();
        patch.set.len() + patch.remove.len()
    }

    fn history_and_changes(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            // Three controls must fit the 184 px rail without widening it.
            ui.spacing_mut().item_spacing.x = 4.0;
            let can_undo = !self.history_undo.is_empty();
            let can_redo = !self.history_redo.is_empty();
            if history_icon_button(ui, can_undo, false, "ui.action.undo").clicked() {
                self.undo();
            }
            if history_icon_button(ui, can_redo, true, "ui.action.redo").clicked() {
                self.redo();
            }
            if tt(
                ui.selectable_label(self.show_changes, "Changes"),
                "ui.action.changes",
            )
            .clicked()
            {
                self.show_changes = !self.show_changes;
            }
        });
    }

    /// Manual and Hot save are alternatives, so they are one two-way switch.
    /// The choice is stored and survives a restart. Switching to Hot save
    /// applies the edits that are already pending.
    fn apply_mode_switch(&mut self, ui: &mut Ui, width: f32) {
        let before = self.hot_save;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (hot, label, hover) in [
                (false, "Manual", "Edits wait until you press Save (Ctrl+S)."),
                (
                    true,
                    "Hot save",
                    "Save and restart automatically after each valid edit.",
                ),
            ] {
                let button = egui::Button::selectable(self.hot_save == hot, label);
                if ui
                    .add_sized([width, 22.0], button)
                    .on_hover_text(hover)
                    .clicked()
                {
                    self.hot_save = hot;
                }
            }
        });
        if self.hot_save != before {
            prefs::store_hot_save(self.hot_save);
            if self.hot_save && self.dirty() && self.field_errors.is_empty() {
                self.save(true);
            }
        }
    }

    /// Save button in Manual mode; a short note in Hot save mode, where the
    /// button would only duplicate what happens on every edit.
    fn save_control(&mut self, ui: &mut Ui, width: f32) {
        if self.hot_save {
            ui.add_sized(
                [width, 28.0],
                egui::Label::new(
                    RichText::new("Saves after every valid edit")
                        .size(10.5)
                        .color(TEXT_DIM),
                )
                .wrap(),
            );
            return;
        }
        let dirty = self.dirty() && self.field_errors.is_empty();
        let save = egui::Button::new(RichText::new("Save").strong().color(if dirty {
            Color32::WHITE
        } else {
            TEXT_DIM
        }))
        .fill(if dirty {
            ACCENT.gamma_multiply(0.55)
        } else {
            FIELD_BG
        });
        if tt(
            ui.add_enabled(dirty, save.min_size(Vec2::new(width, 28.0))),
            "ui.action.save_restart",
        )
        .clicked()
        {
            self.save(true);
        }
    }

    /// Pending changes as a popover beside the sidebar footer. It floats over
    /// the content instead of taking a dock, and it re-validates (with the
    /// daemon) whenever the edits change, so there is no Validate button.
    fn changes_popover(&mut self, ctx: &egui::Context, wide: bool) {
        if !self.show_changes {
            return;
        }
        let patch = self.patch().clone();
        let key = patch.to_json().to_string();
        let settled = !ctx.input(|input| input.pointer.any_down());
        if settled && self.checked_patch != key {
            self.validate();
            self.checked_patch = key;
        }
        let rows = changes::change_rows(&self.loaded, &patch);
        let offset = if wide { [192.0, -8.0] } else { [8.0, -48.0] };
        let max_list = (ctx.screen_rect().height() * 0.5).max(120.0);
        let mut open = true;
        egui::Window::new("Pending changes")
            .anchor(Align2::LEFT_BOTTOM, offset)
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .min_width(400.0)
            .max_width(400.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Pending changes").size(12.0).strong());
                    ui.label(
                        RichText::new(rows.len().to_string())
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Close").clicked() {
                            open = false;
                        }
                    });
                });
                if rows.is_empty() {
                    ui.label(RichText::new("Nothing to save.").color(TEXT_DIM));
                } else {
                    let (text, color) = if self.error.is_empty() {
                        ("Valid, ready to save".to_string(), OK)
                    } else {
                        (self.error.lines().next().unwrap_or("").to_string(), ERROR)
                    };
                    ui.add(egui::Label::new(RichText::new(text).size(10.5).color(color)).wrap());
                    ui.add_space(4.0);
                    ScrollArea::vertical()
                        .id_salt("patch-paths")
                        .max_height(max_list)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            for row in &rows {
                                change_row(ui, row);
                            }
                        });
                    ui.add_space(4.0);
                    self.open_actions(ui);
                }
            });
        if !open {
            self.show_changes = false;
        }
    }

    /// Open the validated candidate or the live file in the default editor, or
    /// the config folder in the file manager.
    fn open_actions(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if ui
                .small_button("Open preview")
                .on_hover_text("Open the TOML as it will be saved in your default text editor.")
                .clicked()
            {
                if self.candidate.is_empty() {
                    self.validate();
                }
                let path = changes::preview_path();
                let result = std::fs::write(&path, &self.candidate)
                    .map_err(|error| format!("{}: {error}", path.display()))
                    .and_then(|()| changes::open_external(&path));
                if let Err(error) = result {
                    self.error = error;
                }
            }
            if ui
                .small_button("Open config")
                .on_hover_text("Open the saved config file in your default text editor.")
                .clicked()
                && let Err(error) = changes::open_external(&expand_home(&self.config_path))
            {
                self.error = error;
            }
            if ui
                .small_button("Show folder")
                .on_hover_text("Open the config folder in your file manager.")
                .clicked()
                && let Some(folder) = expand_home(&self.config_path).parent()
                && let Err(error) = changes::open_external(folder)
            {
                self.error = error;
            }
        });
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
                // Push the actions card to the bottom of the rail. Its height
                // is measured the frame before, so the spacer follows it.
                let height_id = ui.id().with("actions-height");
                let height: f32 = ui.data(|data| data.get_temp(height_id)).unwrap_or(150.0);
                ui.add_space((ui.available_height() - height).max(8.0));
                let top = ui.cursor().min.y;
                self.sidebar_actions(ui);
                let used = ui.cursor().min.y - top;
                if (used - height).abs() > 0.5 {
                    ui.data_mut(|data| data.insert_temp(height_id, used));
                    ui.ctx().request_repaint();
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
}

// ---------------------------------------------------------------------------
// Live controller and keyboard surfaces
// ---------------------------------------------------------------------------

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

/// One pending change: the key (parent path dim, key name bold) over
/// `old → new`.
fn change_row(ui: &mut Ui, row: &changes::ChangeRow) {
    let (parent, name) = row.path.rsplit_once('.').unwrap_or(("", &row.path));
    ui.spacing_mut().item_spacing.y = 1.0;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if !parent.is_empty() {
            ui.label(
                RichText::new(format!("{parent}."))
                    .monospace()
                    .size(9.5)
                    .color(TEXT_DIM),
            );
        }
        ui.label(RichText::new(name).monospace().size(10.5).strong());
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.label(
            RichText::new(&row.before)
                .monospace()
                .size(10.5)
                .color(TEXT_MUTED)
                .strikethrough(),
        );
        let (rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 12.0), Sense::hover());
        let (left, right, mid) = (
            rect.left_center() + Vec2::X,
            rect.right_center() - Vec2::X,
            rect.center_top().y.min(rect.center().y - 3.0),
        );
        let stroke = Stroke::new(1.2_f32, TEXT_DIM);
        let painter = ui.painter();
        painter.line_segment([left, right], stroke);
        painter.line_segment([right, Pos2::new(right.x - 3.5, mid)], stroke);
        painter.line_segment(
            [right, Pos2::new(right.x - 3.5, rect.center().y + 3.0)],
            stroke,
        );
        ui.label(
            RichText::new(&row.after)
                .monospace()
                .size(10.5)
                .color(if row.removed { WARN } else { OK }),
        );
    });
    ui.add_space(4.0);
}

fn on_off(value: Option<bool>) -> &'static str {
    if value.unwrap_or(false) { "on" } else { "off" }
}

impl eframe::App for StudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_save();
        // Capture changes made by test harnesses or command handlers before
        // derived state is read. Normal field edits are captured again after
        // the form is painted below.
        self.sync_history();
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
        let wide = ctx.screen_rect().width() >= 700.0;
        self.action_bar(ctx, wide);
        self.changes_popover(ctx, wide);
        if wide {
            self.nav_rail(ctx);
        } else {
            self.nav_strip(ctx);
        }
        self.content(ctx);
        self.sync_history();
        if hot_save_ready(
            self.hot_save_pending,
            self.last_edit_at,
            ctx.input(|input| input.pointer.any_down()),
            Instant::now(),
        ) && self.hot_save
        {
            self.save(true);
            self.hot_save_pending = self.save_in_flight;
        }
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

/// Both consumer icons scale with the rect's shorter side so a pair on one
/// line (pointer and wheel) has the same height and the same centre line.
fn draw_cursor_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let size = rect.width().min(rect.height()) * 0.9;
    // The arrow's bounding box centre is (0.41, 0.54) of `size`; centre that,
    // not the polygon origin, so it sits level with the wheel.
    let origin = rect.center() - Vec2::new(size * 0.41, size * 0.54);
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
    let h = rect.width().min(rect.height()) * 0.96;
    let w = h * 0.62;
    let body_rect = Rect::from_center_size(center, Vec2::new(w, h));
    painter.rect_filled(
        body_rect,
        w * 0.42,
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30),
    );
    painter.rect_stroke(
        body_rect,
        w * 0.42,
        Stroke::new(1.3_f32, color),
        StrokeKind::Inside,
    );
    // Upper centre wheel capsule
    let wheel_rect = Rect::from_center_size(
        Pos2::new(center.x, center.y - h * 0.18),
        Vec2::new(w * 0.25, h * 0.33),
    );
    painter.rect_filled(wheel_rect, w * 0.125, color);
    // Subtle tick line below the wheel
    painter.line_segment(
        [
            Pos2::new(center.x, center.y + h * 0.14),
            Pos2::new(center.x, center.y + h * 0.31),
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
    fn derived_caches_invalidate_only_after_a_revision_change() {
        assert!(!revision_cache_stale(7, 7));
        assert!(revision_cache_stale(7, 8));
    }

    #[test]
    fn hot_save_waits_for_pointer_release_and_quiet_period() {
        let at = Instant::now();
        assert!(!hot_save_ready(true, Some(at), true, at + HOT_SAVE_SETTLE));
        assert!(!hot_save_ready(
            true,
            Some(at),
            false,
            at + HOT_SAVE_SETTLE / 2
        ));
        assert!(hot_save_ready(true, Some(at), false, at + HOT_SAVE_SETTLE));
        assert!(!hot_save_ready(
            false,
            Some(at),
            false,
            at + HOT_SAVE_SETTLE
        ));
    }
}
