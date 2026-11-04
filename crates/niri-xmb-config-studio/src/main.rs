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
mod colour_editor;
mod controller;
mod curves;
mod flydigi;
mod focus;
mod i18n;
#[cfg(test)]
mod journey;
mod keymap;
mod live;
mod migration;
mod model;
mod osk;
mod prefs;
mod preview;
mod sections;
mod single_instance;
mod style;
mod takeover;
mod ui;
mod validation;
mod widgets;

use anyhow::{Context, Result};
use eframe::egui;
use egui::{
    Align2, Color32, FontId, Id, Key, Modifiers, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, Vec2,
};
use niri_xmb::preview::snapshot_from_json;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::env;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use style::{
    ACCENT, BG, BORDER, CARD, CARD_RADIUS, ERROR, FIELD_BG, HANDLE_RING, NAV_BAR_RADIUS,
    NAV_RADIUS, NAV_SELECTED, NAV_TEXT, NAV_TEXT_SELECTED, OK, PANEL, TEXT, TEXT_DIM, TEXT_MUTED,
    WARN,
};

const DEFAULT_CONFIG: &str = "~/.config/niri-xmb/config.toml";

// Numeric rows cover the daemon's full validated range. Text boxes accept
// every value the validator allows, so typing is never narrower than the slider.
const TIMING_SLIDER_MIN_MS: u64 = 0;
const TIMING_SLIDER_MAX_MS: u64 = niri_xmb::config::MAX_DURATION_MS;
const TIMING_SLIDER_STEP_MS: u64 = 5;
const ANIMATION_SLIDER_MIN_MS: f64 = TIMING_SLIDER_MIN_MS as f64;
const ANIMATION_SLIDER_MAX_MS: f64 = TIMING_SLIDER_MAX_MS as f64;
const ANIMATION_SLIDER_STEP_MS: f64 = TIMING_SLIDER_STEP_MS as f64;
const HOT_SAVE_SETTLE: Duration = Duration::from_millis(150);
/// The studio opens at a readable size instead of making the owner press
/// Ctrl+plus on first launch. Ctrl+plus/minus still change it from here.
const DEFAULT_UI_ZOOM: f32 = 1.2;

const _: () = {
    assert!(TIMING_SLIDER_MIN_MS == 0);
    assert!(TIMING_SLIDER_MAX_MS == niri_xmb::config::MAX_DURATION_MS);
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

use controller::{ControllerTab, Template};
use live::{LiveState, StudioInputState, spawn_live};
use model::{
    Consumer, ConsumerSource, DirectionBind, Patch, compute_patch, default_niri_xmb, expand_home,
    get_path, load_config, restart, seed_missing_template_siblings, set_json_path, validate_patch,
};
use niri_xmb::config::GamepadPreset;
use preview::PreviewState;
use takeover::{TakeoverController, TakeoverRole};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    Controller,
    FlyDigi,
    Popup,
    Keyboard,
}

impl Section {
    const ALL: [(Section, &'static str); 4] = [
        (Self::Controller, "Controller"),
        (Self::FlyDigi, "FlyDigi"),
        (Self::Popup, "Popup"),
        (Self::Keyboard, "Keyboard"),
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Controller => "Controller",
            Self::FlyDigi => "FlyDigi Vader 4",
            Self::Popup => "Popup",
            Self::Keyboard => "Keyboard",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Controller => "Buttons, pointer, triggers, device",
            Self::FlyDigi => "On-device profiles, mapping, curves, macros, lighting",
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
    /// Standalone daemon restart (D9): same `niri-xmb restart` path as
    /// Save & Restart, but without writing pending edits first.
    restart_in_flight: bool,
    /// Whether the visible error came from a restart, so a later success
    /// clears only its own failure and never a validation error.
    restart_failed: bool,
    restart_tx: Sender<Value>,
    restart_rx: Receiver<Value>,
    sha256: String,
    section: Section,
    show_changes: bool,
    checked_patch: String,
    template: Template,
    selected: &'static str,
    controller_tab: ControllerTab,
    /// Page-local state for the Buttons tab: situation, open popover, cached
    /// defaults diff.
    buttons: bindings::PageState,
    /// Notes from the daemon's bindings migration, shown in Changes until the
    /// next save or until the user reverts the migration.
    migration_notes: Vec<String>,
    /// The `[gamepad]` value as it was on disk before migration.
    migration_base: Option<Value>,
    popup_tab: PopupTab,
    source_prompt: Option<SourcePrompt>,
    error: String,
    candidate: String,
    hot_save: bool,
    collapsed: BTreeMap<String, bool>,
    selected_point: Option<(model::Consumer, usize)>,
    live: Arc<Mutex<LiveState>>,
    live_stop: Arc<AtomicBool>,
    live_thread: Option<JoinHandle<()>>,
    xbox_texture: Option<TextureHandle>,
    ds4_texture: Option<TextureHandle>,
    pub(crate) preview: PreviewState,
    /// Text buffers keep typed precision and invalid input visible between
    /// frames while the JSON model stores validated numeric values.
    numeric_text: HashMap<String, String>,
    color_drafts: HashMap<String, (String, Instant)>,
    keymap: keymap::NiriKeymap,
    keymap_at: Instant,
    pub(crate) keymap_search: String,
    pub(crate) keymap_selected: Option<String>,
    field_errors: Vec<validation::FieldError>,
    validated_model: Value,
    validated_model_revision: u64,
    validated_path: String,
    /// The theme file the style fields write to when it sets the key.
    theme_file: Option<model::ThemeFile>,
    /// The config's own `[style]`, resolved without the theme reference.
    config_base_style: Value,
    /// Merged style shown for the current theme selection; the style patch
    /// diffs against it so switching themes never looks like an edit.
    theme_style: Value,
    /// `theme` value `theme_style` was resolved for.
    theme_style_key: String,
    cached_theme_patch: Patch,
    /// Generation for UI-local state whose meaning depends on the loaded model.
    ui_epoch: u64,
    /// FlyDigi device page; talks to the controller over USB on a worker thread.
    flydigi: flydigi::Page,
    /// D6 keyboard-mode engine: Tab cycles regions, arrows move within one.
    focus: focus::FocusEngine,
    /// Whether an egui-native widget held focus after the content build, so
    /// keyboard mode can tell a text edit that owns keys from pointer mode.
    native_focused: bool,
    /// F10 main menu: Save & Restart, Undo, Redo, Restart daemon, Changes.
    show_menu: bool,
    /// Selected menu row. Always an enabled one; arrows skip disabled rows.
    menu_index: usize,
    /// Menu window rect last frame, so a click outside it closes the menu.
    menu_rect: Rect,
    /// D8 on-screen keyboard, open on a free-text stop.
    osk: Option<osk::OskState>,
    /// Keyboard window rect last frame, so a click outside it closes it.
    osk_rect: Rect,
    /// Free-text stops this frame as (Content stop index, what edits it).
    text_stops: Vec<(usize, osk::OskTarget)>,
    /// D8 colour editor, open on a colour stop.
    colour_edit: Option<colour_editor::ColourEditState>,
    /// Colour editor window rect last frame, so a click outside closes it.
    colour_rect: Rect,
    /// Colour stops this frame as (Content stop index, model path).
    colour_stops: Vec<(usize, String)>,
    /// D9 fallback takeover: drives the focus engine from a self-opened pad
    /// while the daemon is unreachable.
    takeover: TakeoverController,
    /// Native widget stops recorded this frame, in build order: shared
    /// fields push their id and rect while drawing. Backs the Content
    /// region; Enter hands native focus to the stop's id.
    content_focus: Vec<(Id, Rect)>,
    /// Command bar, footer and popover stops, collected while they draw
    /// (before the page) and appended after the page stops, so Tab lands
    /// on page fields first and the chrome trails the Content region.
    chrome_stops: Vec<(Id, Rect)>,
    /// The content ScrollArea's id, visible height, and maximum vertical
    /// offset last frame, for key scrolling and journey scroll assertions.
    content_scroll_id: Option<Id>,
    content_visible_height: f32,
    content_scroll_max: f32,
}

impl StudioApp {
    fn new(cc: &eframe::CreationContext<'_>, config: PathBuf, niri_xmb: PathBuf) -> Self {
        configure(&cc.egui_ctx);
        let (save_tx, save_rx) = mpsc::channel();
        let (restart_tx, restart_rx) = mpsc::channel();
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
            restart_in_flight: false,
            restart_failed: false,
            restart_tx,
            restart_rx,
            sha256: String::new(),
            section: Section::Controller,
            show_changes: false,
            checked_patch: String::new(),
            template: Template::Xbox,
            selected: Template::Xbox.default_control(),
            controller_tab: ControllerTab::Bindings,
            buttons: {
                let mut buttons = bindings::PageState::default();
                buttons.show_all_sets = prefs::load_show_all_sets();
                buttons
            },
            migration_notes: Vec::new(),
            migration_base: None,
            popup_tab: PopupTab::PanelPlacements,
            source_prompt: None,
            error: String::new(),
            candidate: String::new(),
            hot_save: prefs::load_hot_save(),
            collapsed: prefs::load_collapsed(),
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
            theme_file: None,
            config_base_style: Value::Null,
            theme_style: Value::Null,
            theme_style_key: String::new(),
            cached_theme_patch: Patch::default(),
            ui_epoch: 0,
            flydigi: flydigi::Page::new(),
            focus: focus::FocusEngine::default(),
            native_focused: false,
            show_menu: false,
            menu_index: 0,
            menu_rect: Rect::NOTHING,
            osk: None,
            osk_rect: Rect::NOTHING,
            text_stops: Vec::new(),
            colour_edit: None,
            colour_rect: Rect::NOTHING,
            colour_stops: Vec::new(),
            takeover: TakeoverController::default(),
            content_focus: Vec::new(),
            chrome_stops: Vec::new(),
            content_scroll_id: None,
            content_visible_height: 0.0,
            content_scroll_max: 0.0,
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

    /// Clear state that belongs to a model or selection which may no longer exist.
    /// The next frame derives validation and link targets from the current model.
    pub(crate) fn invalidate_transient_ui(&mut self) {
        self.source_prompt = None;
        self.invalidate_validation_cache();
        self.selected_point = None;
        self.ui_epoch = self.ui_epoch.wrapping_add(1);
    }

    fn invalidate_validation_cache(&mut self) {
        self.checked_patch.clear();
        self.candidate.clear();
        self.validated_model = Value::Null;
        self.validated_path.clear();
    }

    pub(crate) fn select_control(&mut self, control: &'static str) {
        if self.selected != control {
            self.selected = control;
            self.selected_point = None;
        }
    }

    /// Clear the drawing selection. Closing the dock content also clears the
    /// ring, so "nothing selected" means no dock content and no highlighted
    /// control.
    pub(crate) fn deselect_control(&mut self) {
        if !self.selected.is_empty() {
            self.selected = "";
            self.selected_point = None;
        }
    }

    fn load(&mut self) {
        self.invalidate_transient_ui();
        let result = load_config(&self.niri_xmb, &json!({"path": self.config_path}));
        if result["ok"] != true {
            self.model = Value::Null;
            self.loaded = Value::Null;
            self.history_undo.clear();
            self.history_redo.clear();
            self.history_cursor = Value::Null;
            self.sha256.clear();
            self.numeric_text.clear();
            self.color_drafts.clear();
            self.candidate.clear();
            self.field_errors.clear();
            self.validated_model = Value::Null;
            self.validated_path.clear();
            self.theme_file = None;
            self.config_base_style = Value::Null;
            self.theme_style = Value::Null;
            self.theme_style_key.clear();
            self.cached_theme_patch = Patch::default();
            self.error = result["error"]
                .as_str()
                .unwrap_or("load failed")
                .to_string();
            self.show_changes = false;
            return;
        }
        self.model = result["config"].clone();
        self.loaded = self.model.clone();
        self.history_undo.clear();
        self.history_redo.clear();
        self.history_cursor = self.model.clone();
        self.migration_notes.clear();
        self.migration_base = None;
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
        let config_dir = self.config_dir();
        self.config_base_style =
            model::config_base_style(result["text"].as_str().unwrap_or(""), &config_dir)
                .unwrap_or_else(|| model::template_model()["style"].clone());
        self.theme_style = get_path(&self.model, "style")
            .cloned()
            .unwrap_or(Value::Null);
        self.theme_style_key = model_theme(&self.model).unwrap_or_default();
        self.refresh_theme_info();
        self.show_changes = false;
        self.validated_model = Value::Null;
        self.validated_path.clear();
        // The daemon migrated the bindings before returning config-json. Rebuild
        // the pre-migration gamepad from the raw TOML so the editor can list the
        // notes and undo the whole migration as one step.
        if let Some((before, notes)) = migration::migrated_gamepad(
            result["text"].as_str().unwrap_or(""),
            &self.model["gamepad"],
        ) && !notes.is_empty()
        {
            let mut original = self.model.clone();
            original["gamepad"] = before;
            self.loaded = original.clone();
            self.history_undo.push(original);
            self.history_cursor = self.model.clone();
            self.migration_notes = notes;
            self.migration_base = Some(self.loaded["gamepad"].clone());
            self.is_dirty = true;
        }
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

    fn config_dir(&self) -> PathBuf {
        expand_home(&self.config_path)
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// Refresh the theme file being edited, and re-resolve the displayed style
    /// when the theme reference changed outside the selector (undo, reload).
    fn refresh_theme_info(&mut self) {
        let config_dir = self.config_dir();
        let theme = model_theme(&self.model);
        self.theme_file = theme
            .as_deref()
            .and_then(|theme| model::ThemeFile::load(theme, &config_dir));
        if theme.clone().unwrap_or_default() == self.theme_style_key {
            return;
        }
        self.theme_style =
            model::style_for_theme(&self.config_base_style, theme.as_deref(), &config_dir)
                .unwrap_or_else(|_| self.config_base_style.clone());
        self.theme_style_key = theme.unwrap_or_default();
    }

    /// Select a theme and show the values a reload would show. Pending edits
    /// to keys no theme controls are kept; pending edits that belonged to the
    /// old theme file are dropped with it.
    pub(crate) fn change_theme(&mut self, next: Option<String>) {
        let config_dir = self.config_dir();
        let old_keys = self
            .theme_file
            .as_ref()
            .map(|theme| theme.keys.clone())
            .unwrap_or_default();
        let base =
            model::theme_switch_base(&self.config_base_style, &self.model["style"], &old_keys);
        let shown = model::style_for_theme(&base, next.as_deref(), &config_dir).unwrap_or(base);
        // The baseline stays the reloaded document without session edits, so
        // preserved edits to keys no theme controls remain pending.
        self.theme_style =
            model::style_for_theme(&self.config_base_style, next.as_deref(), &config_dir)
                .unwrap_or_else(|_| self.config_base_style.clone());
        self.theme_style_key = next.clone().unwrap_or_default();
        set_json_path(
            &mut self.model,
            "theme",
            next.map_or(Value::Null, Value::String),
        );
        set_json_path(&mut self.model, "style", shown);
        self.theme_file = if self.theme_style_key.is_empty() {
            None
        } else {
            model::ThemeFile::load(&self.theme_style_key, &config_dir)
        };
        self.invalidate_validation_cache();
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

    /// Gate saving on inline errors so the daemon validator remains a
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
        validation::output_seed(&used, &self.live_output_names())
    }

    /// Output names the running daemon reports, for pickers and seeds.
    pub(crate) fn live_output_names(&self) -> Vec<String> {
        self.live
            .lock()
            .ok()
            .and_then(|live| snapshot_from_json(&live.snapshot))
            .map(|snapshot| snapshot.outputs.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default()
    }

    /// Capture one completed UI edit. Field editors mutate `model` directly;
    /// comparing once per frame keeps history centralized and groups a drag
    /// or text edit into a single useful step.
    fn sync_history(&mut self) {
        if self.model != self.history_cursor {
            // Seed omitted keys in the edited table before recording the step,
            // so one edit writes a complete table and matches what the editor
            // displayed. Skipped when the daemon already supplied every key.
            let patch = compute_patch(&self.history_cursor, &self.model);
            seed_missing_template_siblings(&mut self.model, &self.history_cursor, &patch);
            self.invalidate_validation_cache();
            self.history_undo.push(self.history_cursor.clone());
            if self.history_undo.len() > 50 {
                self.history_undo.remove(0);
            }
            self.history_cursor = self.model.clone();
            self.history_redo.clear();
            self.mark_edited();
        }
    }

    /// Record that `model` changed: bump the caches, mark the file dirty, and
    /// arm the hot save.
    fn mark_edited(&mut self) {
        self.model_revision = self.model_revision.wrapping_add(1);
        self.cached_patch_revision = u64::MAX;
        self.is_dirty = true;
        self.last_edit_at = Some(Instant::now());
        self.hot_save_pending = true;
    }

    fn undo(&mut self) {
        if let Some(previous) = self.history_undo.pop() {
            self.history_redo.push(self.model.clone());
            self.model = previous;
            self.history_cursor = self.model.clone();
            self.candidate.clear();
            self.mark_edited();
            self.invalidate_transient_ui();
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.history_redo.pop() {
            self.history_undo.push(self.model.clone());
            self.model = next;
            self.history_cursor = self.model.clone();
            self.candidate.clear();
            self.mark_edited();
            self.invalidate_transient_ui();
        }
    }

    /// Put the on-disk `[gamepad]` table back and drop the migration notes. The
    /// caller sees one regular history step, so the revert is undoable.
    fn revert_migration(&mut self) {
        let Some(base) = self.migration_base.take() else {
            return;
        };
        self.model["gamepad"] = base;
        self.migration_notes.clear();
        self.invalidate_validation_cache();
    }

    /// Config-file edits: style keys the selected theme sets are moved to the
    /// theme patch, so they are written where the daemon actually reads them.
    fn patch(&mut self) -> &Patch {
        if revision_cache_stale(self.cached_patch_revision, self.model_revision) {
            let (config, theme) = model::document_patches(
                &self.loaded,
                &self.theme_style,
                &self.model,
                self.theme_file.as_ref(),
            );
            self.cached_patch = config;
            self.cached_theme_patch = theme;
            self.cached_patch_revision = self.model_revision;
        }
        &self.cached_patch
    }

    fn theme_patch(&mut self) -> &Patch {
        let _ = self.patch();
        &self.cached_theme_patch
    }

    /// The value the theme file held for the pending theme edits, so the
    /// Changes list can show each change's old value.
    fn theme_baseline(&self) -> Value {
        json!({"style": self.theme_style})
    }

    /// Save payload: the config patch plus, when style edits belong to the
    /// selected theme, the theme file's path, hash and patch.
    fn save_payload(&mut self) -> Value {
        let config_patch = self.patch().to_json();
        let theme_patch = self.theme_patch().clone();
        let mut payload = json!({
            "path": self.config_path,
            "sha256": self.sha256,
            "patch": config_patch
        });
        if let Some(theme) = &self.theme_file
            && !theme_patch.is_empty()
        {
            payload["theme"] = json!({
                "path": theme.path.display().to_string(),
                "sha256": theme.sha256,
                "patch": theme_patch.to_json()
            });
        }
        payload
    }

    fn validate(&mut self) {
        // A candidate belongs to the exact patch that was checked. Never
        // leave the previous candidate available after a new edit fails.
        self.candidate.clear();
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
        if self.patch().is_empty() && self.theme_patch().is_empty() {
            self.error.clear();
            self.candidate.clear();
            return;
        }
        let payload = self.save_payload();
        let result = validate_patch(&self.niri_xmb, &payload, false);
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
        if self.patch().is_empty() && self.theme_patch().is_empty() {
            return;
        }
        let payload = self.save_payload();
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
        // The theme file was written, fully or before a config failure;
        // re-read it so a retry compares against the new content.
        if result.result.get("theme").is_some() {
            let config_dir = self.config_dir();
            self.theme_file = model_theme(&self.model)
                .and_then(|theme| model::ThemeFile::load(&theme, &config_dir));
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
                self.migration_notes.clear();
                self.migration_base = None;
                self.theme_style = get_path(&self.model, "style")
                    .cloned()
                    .unwrap_or(Value::Null);
                self.theme_style_key = model_theme(&self.model).unwrap_or_default();
                let config_dir = self.config_dir();
                if let Some(base) = result.result["candidate"]
                    .as_str()
                    .and_then(|candidate| model::config_base_style(candidate, &config_dir))
                {
                    self.config_base_style = base;
                }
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

    /// Restart the daemon from the config file on disk, without saving
    /// pending edits. The CLI validates first and leaves a running daemon
    /// alone when the file is invalid.
    fn restart_daemon(&mut self) {
        if self.restart_in_flight || self.save_in_flight {
            return;
        }
        let niri_xmb = self.niri_xmb.clone();
        let path = self.config_path.clone();
        let tx = self.restart_tx.clone();
        self.restart_in_flight = true;
        std::thread::spawn(move || {
            let result = restart(&niri_xmb, &json!({"path": path}));
            let _ = tx.send(result);
        });
    }

    fn poll_restart(&mut self) {
        let mut latest = None;
        while let Ok(result) = self.restart_rx.try_recv() {
            latest = Some(result);
        }
        let Some(result) = latest else {
            return;
        };
        self.restart_in_flight = false;
        if result["ok"] != true {
            self.restart_failed = true;
            self.error = result["error"]
                .as_str()
                .unwrap_or("restart failed")
                .to_string();
        } else if self.restart_failed {
            self.restart_failed = false;
            self.error.clear();
        }
    }
}

fn metric_chip(ui: &mut Ui, label: &str, value: impl ToString) {
    struct Chip {
        label: String,
        value: String,
    }

    impl egui::Widget for Chip {
        fn ui(self, ui: &mut Ui) -> egui::Response {
            let label =
                ui.painter()
                    .layout_no_wrap(self.label, FontId::proportional(8.5), TEXT_DIM);
            let value = ui
                .painter()
                .layout_no_wrap(self.value, FontId::monospace(9.0), TEXT);
            let padding = 6.0;
            let gap = 4.0;
            let size = Vec2::new(padding * 2.0 + label.size().x + gap + value.size().x, 18.0);
            let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
            ui.painter().rect(
                rect,
                4.0,
                FIELD_BG,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
            let label_pos = Pos2::new(
                rect.left() + padding,
                rect.center().y - label.size().y * 0.5,
            );
            let value_pos = Pos2::new(
                rect.left() + padding + label.size().x + gap,
                rect.center().y - value.size().y * 0.5,
            );
            ui.painter().galley(label_pos, label, TEXT_DIM);
            ui.painter().galley(value_pos, value, TEXT);
            response
        }
    }

    ui.add(Chip {
        label: label.to_string(),
        value: value.to_string(),
    });
}

/// One pending change: the key (parent path dim, key name bold) over
/// `old -> new`.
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

/// The selected theme reference, or `None` when the field is empty.
fn model_theme(model: &Value) -> Option<String> {
    get_path(model, "theme")
        .and_then(Value::as_str)
        .filter(|theme| !theme.trim().is_empty())
        .map(str::to_string)
}

impl StudioApp {
    /// D6 keyboard mode. Tab enters and cycles regions, arrows move within
    /// the region, Enter activates, Esc backs out one level. Enter on a
    /// content stop hands native focus to that widget (editing): the engine
    /// keeps its position but stops steering, Tab chains through fields, and
    /// Esc resumes the engine at the remembered stop. Esc from Browse, and a
    /// pointer click that syncs nothing, return to the void. F10 toggles the
    /// modal main menu, which owns the nav keys while open.
    fn handle_nav_keys(&mut self, ctx: &egui::Context, native_before: bool) {
        // begin_pass already cleared native focus when this frame carries
        // Esc, so the Esc ladder reads last frame's state: that is the one
        // that knows editing was underway.
        let editing_last_frame = self.native_focused;
        self.native_focused = ctx.memory(|memory| memory.focused().is_some());
        let active = self.focus.is_active();
        // Browse (engine steers) versus editing (native owns keys): the gate
        // reads pre-build focus, because this frame's own Tab already moved
        // native focus during the build. While editing the engine keeps its
        // position but freezes, and keys stay unconsumed so Tab chains
        // through fields, arrows move the cursor, Enter activates natively,
        // and Esc leaves the field. F10 always toggles the menu.
        let browse = !native_before;
        let acting = self.show_menu || self.osk.is_some() || self.colour_edit.is_some() || browse;
        let mut acted = false;
        let mut requested = false;
        let (keys, f10, f9) = ctx.input_mut(|input| {
            // Tab reads come from the events themselves: `consume_key`
            // matches current modifiers, so a Shift+Tab whose Shift was
            // already released reads as a plain Tab. The event carries the
            // modifiers held at press time.
            let mut tab = false;
            let mut back_tab = false;
            for event in input.events.iter() {
                if let egui::Event::Key {
                    key: Key::Tab,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                {
                    if modifiers.shift {
                        back_tab = true;
                    } else {
                        tab = true;
                    }
                }
            }
            let take = |input: &mut egui::InputState, modifiers: Modifiers, key: Key| {
                if acting {
                    input.consume_key(modifiers, key)
                } else {
                    !input.modifiers.shift && input.key_pressed(key)
                }
            };
            if acting {
                input.consume_key(Modifiers::SHIFT, Key::Tab);
                input.consume_key(Modifiers::NONE, Key::Tab);
            }
            let keys = (
                tab,
                back_tab,
                take(input, Modifiers::NONE, Key::ArrowLeft),
                take(input, Modifiers::NONE, Key::ArrowRight),
                take(input, Modifiers::NONE, Key::ArrowUp),
                take(input, Modifiers::NONE, Key::ArrowDown),
                take(input, Modifiers::NONE, Key::Enter),
                take(input, Modifiers::NONE, Key::Escape),
            );
            let f10 = input.consume_key(Modifiers::NONE, Key::F10);
            // F9 belongs to the keyboard only while the engine or the
            // keyboard itself owns keys; a native text edit keeps its own.
            let f9 = acting && input.consume_key(Modifiers::NONE, Key::F9);
            (keys, f10, f9)
        });
        let (tab, back_tab, left, right, up, down, enter, esc) = keys;
        if f10 {
            self.toggle_menu();
        }
        if f9 && !self.show_menu {
            self.toggle_editor();
            acted = true;
        }
        if self.show_menu {
            if tab || back_tab {
                self.menu_move(if back_tab && !tab { -1 } else { 1 });
            }
            if left || up {
                self.menu_move(-1);
            }
            if right || down {
                self.menu_move(1);
            }
            if enter {
                self.menu_activate();
            }
        } else if self.colour_edit.is_some() {
            if tab || back_tab {
                self.colour_move_row(if back_tab && !tab { -1 } else { 1 });
            }
            if left {
                self.colour_adjust(-1);
            }
            if right {
                self.colour_adjust(1);
            }
            if up {
                self.colour_move_row(-1);
            }
            if down {
                self.colour_move_row(1);
            }
            if enter {
                self.colour_activate();
            }
        } else if self.osk.is_some() {
            if tab || back_tab {
                self.osk_move(if back_tab && !tab { -1 } else { 1 }, 0);
            }
            if left {
                self.osk_move(-1, 0);
            }
            if right {
                self.osk_move(1, 0);
            }
            if up {
                self.osk_move(0, -1);
            }
            if down {
                self.osk_move(0, 1);
            }
            if enter {
                self.osk_activate();
            }
        } else if browse {
            if tab || back_tab {
                self.focus.tab_next(back_tab && !tab);
                acted = true;
            }
            if left || up {
                self.focus.move_within(-1);
                acted = true;
            }
            if right || down {
                self.focus.move_within(1);
                acted = true;
            }
            if enter {
                acted = true;
                if let Some(id) = self.nav_confirm() {
                    ctx.memory_mut(|memory| memory.request_focus(id));
                    requested = true;
                }
            }
        }
        // The menu tops the Esc ladder, then the dock (which consumes Esc
        // itself while open and no menu stands above it), the Hold panel,
        // then keyboard mode. Esc while editing only resumes the engine at
        // the remembered stop; Esc from Browse returns to the void.
        if esc {
            self.nav_back(active, editing_last_frame);
        }
        // Native focus moves during the build, before this pass runs, so a
        // post-build consume cannot stop it. On frames where the engine
        // acted, surrender whatever native focus the same key grabbed: the
        // engine owns the screen. Editing, menu and click frames never act,
        // so their native focus stands, and a frame that just requested
        // focus keeps its handoff.
        if acted
            && !requested
            && let Some(id) = ctx.memory(|memory| memory.focused())
        {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
        // A click that synced no registered item hands control to the pointer.
        if ctx.input(|input| input.pointer.any_click()) && self.focus.position_unchanged() {
            self.focus.clear();
        }
    }

    /// Run the focused item. Content stops return their widget id so the
    /// caller can hand native focus to it; every other region acts directly.
    fn activate_focused(&mut self) -> Option<Id> {
        match self.focus.current() {
            Some(focus::FocusPosition(focus::FocusRegion::Situations, index)) => {
                self.activate_situation_tab(index);
                None
            }
            Some(focus::FocusPosition(focus::FocusRegion::NavRail, index)) => {
                if let Some((section, _)) = Section::ALL.get(index) {
                    self.select_section(*section);
                }
                None
            }
            Some(focus::FocusPosition(focus::FocusRegion::ControllerTabs, index)) => {
                if let Some(tab) = ControllerTab::ALL.get(index) {
                    self.select_controller_tab(*tab);
                }
                None
            }
            Some(focus::FocusPosition(focus::FocusRegion::Callouts, index)) => {
                self.activate_callout(index);
                None
            }
            Some(focus::FocusPosition(focus::FocusRegion::Dock, index)) => {
                self.activate_dock_item(index);
                None
            }
            Some(focus::FocusPosition(focus::FocusRegion::Grid, index)) => {
                self.activate_grid_slot(index);
                None
            }
            Some(focus::FocusPosition(focus::FocusRegion::Content, index)) => {
                self.content_focus.get(index).map(|(id, _)| *id)
            }
            None => None,
        }
    }

    /// Switch sidebar sections from a click or Enter, clearing transient UI.
    fn select_section(&mut self, section: Section) {
        if self.section != section {
            self.section = section;
            self.invalidate_transient_ui();
        }
    }

    /// Record one native widget stop for the Content region, in build
    /// order. Shared fields record themselves; page-inline widgets call
    /// this with their response.
    fn note_content(&mut self, response: &egui::Response) {
        self.content_focus.push((response.id, response.rect));
    }

    /// Enter: run the focused item, or enter keyboard mode from the void.
    /// Returns a native focus request for content stops; the caller applies
    /// it so the pad path shares the handoff.
    fn nav_confirm(&mut self) -> Option<Id> {
        if self.focus.current().is_some() {
            self.activate_focused()
        } else {
            self.focus.ensure();
            None
        }
    }

    /// Esc ladder: close the menu, resume a suspended engine while editing,
    /// clear the Hold panel, or leave keyboard mode. `active` is the frame's
    /// keyboard-mode snapshot so a key handled earlier in the same pass
    /// cannot change what Esc sees.
    fn nav_back(&mut self, active: bool, editing: bool) {
        if self.show_menu {
            self.show_menu = false;
        } else if self.osk.is_some() {
            self.osk = None;
        } else if self.colour_edit.is_some() {
            self.colour_edit = None;
        } else if editing {
            // Native focus already left the field; the engine resumes where
            // editing started.
        } else if active {
            if self.buttons.adding_hold {
                self.buttons.adding_hold = false;
            } else {
                self.focus.clear();
            }
        }
    }

    /// Apply one fallback-pad verb exactly as its keyboard twin behaves:
    /// arrows/Tab drive the open menu while one stands, otherwise the engine
    /// when `keyboard` (no native widget owns keys) allows. Menu and Back
    /// stay live while typing, like F10 and Esc. Returns a native focus
    /// request for content Confirm; the caller applies it.
    fn apply_takeover_role(&mut self, role: TakeoverRole, keyboard: bool) -> Option<Id> {
        use TakeoverRole as Role;
        match role {
            Role::Menu => {
                self.toggle_menu();
                None
            }
            Role::Keyboard => {
                if keyboard && !self.show_menu {
                    self.toggle_editor();
                }
                None
            }
            Role::Back => {
                self.nav_back(self.focus.is_active(), !keyboard);
                None
            }
            _ if self.show_menu => {
                match role {
                    Role::Next | Role::Right | Role::Down => self.menu_move(1),
                    Role::Prev | Role::Left | Role::Up => self.menu_move(-1),
                    Role::Confirm => self.menu_activate(),
                    Role::Menu | Role::Back | Role::Keyboard => {}
                }
                None
            }
            _ if self.colour_edit.is_some() => {
                match role {
                    Role::Next | Role::Down => self.colour_move_row(1),
                    Role::Prev | Role::Up => self.colour_move_row(-1),
                    Role::Left => self.colour_adjust(-1),
                    Role::Right => self.colour_adjust(1),
                    Role::Confirm => self.colour_activate(),
                    Role::Menu | Role::Back | Role::Keyboard => {}
                }
                None
            }
            _ if self.osk.is_some() => {
                match role {
                    Role::Next => self.osk_move(1, 0),
                    Role::Prev => self.osk_move(-1, 0),
                    Role::Left => self.osk_move(-1, 0),
                    Role::Right => self.osk_move(1, 0),
                    Role::Up => self.osk_move(0, -1),
                    Role::Down => self.osk_move(0, 1),
                    Role::Confirm => self.osk_activate(),
                    Role::Menu | Role::Back | Role::Keyboard => {}
                }
                None
            }
            _ if !keyboard => None,
            Role::Next => {
                self.focus.tab_next(false);
                None
            }
            Role::Prev => {
                self.focus.tab_next(true);
                None
            }
            Role::Up | Role::Left => {
                self.focus.move_within(-1);
                None
            }
            Role::Down | Role::Right => {
                self.focus.move_within(1);
                None
            }
            Role::Confirm => self.nav_confirm(),
        }
    }

    /// Drive the D9 fallback pad once per frame. The daemon owns pads while
    /// it answers; the controller below only opens one once the input state
    /// names the daemon down past the reconnect grace (~1.5 s), the same
    /// signal the banner shows.
    fn poll_takeover(&mut self, ctx: &egui::Context, native_before: bool) {
        let focused = ctx.input(|input| input.viewport().focused).unwrap_or(true);
        let daemon_live = self
            .live
            .lock()
            .map(|live| live.studio_input_state() != StudioInputState::DaemonDown)
            .unwrap_or(true);
        if daemon_live && !self.takeover.is_active() {
            return;
        }
        let configured: Vec<String> = get_path(&self.model, "gamepad.devices")
            .and_then(Value::as_array)
            .map(|devices| {
                devices
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let preset = get_path(&self.model, "gamepad.preset")
            .and_then(|value| serde_json::from_value::<GamepadPreset>(value.clone()).ok())
            .unwrap_or_default();
        let keyboard = !native_before;
        let roles = self
            .takeover
            .tick(focused, daemon_live, &configured, preset);
        for role in roles {
            if let Some(id) = self.apply_takeover_role(role, keyboard) {
                ctx.memory_mut(|memory| memory.request_focus(id));
            }
        }
    }
}

impl eframe::App for StudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Section headers read and write this temp map while drawing; the
        // studio owns the values so a toggle can be persisted after the frame.
        ctx.data_mut(|data| {
            data.insert_temp(widgets::collapse_state_id(), self.collapsed.clone());
        });
        // D6 regions register while the content builds; the nav pass runs
        // after it so native edits consume the keys they own first.
        // Snapshot native focus first: this frame's own Tab moves it during
        // the build, which would make the nav gate always see it as owned.
        let native_before = ctx.memory(|memory| memory.focused().is_some());
        self.focus.begin();
        self.poll_save();
        self.poll_restart();
        // Capture command-handler and harness edits before derived state is read.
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
        self.hint_bar(ctx);
        let wide = ctx.screen_rect().width() >= 700.0;
        self.action_bar(ctx, wide);
        self.changes_popover(ctx, wide);
        if wide {
            self.nav_rail(ctx);
        } else {
            self.nav_strip(ctx);
        }
        self.content(ctx);
        let chrome = std::mem::take(&mut self.chrome_stops);
        // The config path box is the first chrome stop.
        if !chrome.is_empty() {
            self.text_stops
                .push((self.content_focus.len(), osk::OskTarget::ConfigPath));
        }
        self.content_focus.extend(chrome);
        self.main_menu(ctx);
        self.osk_window(ctx);
        self.colour_window(ctx);
        self.focus.end();
        self.handle_nav_keys(ctx, native_before);
        self.poll_takeover(ctx, native_before);
        let collapsed = ctx
            .data(|data| data.get_temp::<BTreeMap<String, bool>>(widgets::collapse_state_id()))
            .unwrap_or_default();
        if collapsed != self.collapsed {
            self.collapsed = collapsed;
            prefs::store_collapsed(&self.collapsed);
        }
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
            Section::Controller | Section::FlyDigi | Section::Popup | Section::Keyboard
        ) {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

fn configure(ctx: &egui::Context) {
    style::apply(ctx);
    ctx.set_zoom_factor(DEFAULT_UI_ZOOM);
}

/// Shared surface for every card in the studio, so nested sections, page
/// cards and popup cards share one border, radius and inset.
pub(crate) fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CARD_RADIUS)
        .inner_margin(egui::Margin::same(10))
}

fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let frame = card_frame();
    let margin = frame.inner_margin.sum().x;
    let response = frame.show(ui, |ui| {
        ui.set_width((ui.available_width() - margin).max(0.0));
        add(ui)
    });
    ui.add_space(8.0);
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
    let stroke = Stroke::new(snap_stroke(ui.painter(), 1.7_f32), color);
    let center = snap_pos_center(ui.painter(), rect.center());
    let radius = snap_to_pixel(
        ui.painter(),
        (rect.width().min(rect.height()) * 0.48).max(3.0),
    );
    let arc_rect = Rect::from_center_size(center, Vec2::new(radius * 2.0, radius * 1.65));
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
        points.push(snap_pos(ui.painter(), point));
    }
    ui.painter().add(egui::Shape::line(points.clone(), stroke));
    let tip = points[points.len() - 1];
    let direction = if redo { 1.0 } else { -1.0 };
    let arrow = |dx: f32, dy: f32| snap_pos(ui.painter(), tip + Vec2::new(-direction * dx, dy));
    ui.painter().line_segment([tip, arrow(4.0, -3.0)], stroke);
    ui.painter().line_segment([tip, arrow(4.0, 3.0)], stroke);
    tt(response, key)
}

/// Round a value to the physical pixel grid.
fn snap_to_pixel(painter: &egui::Painter, value: f32) -> f32 {
    let ppp = painter.pixels_per_point();
    (value * ppp).round() / ppp
}

fn snap_pos(painter: &egui::Painter, pos: Pos2) -> Pos2 {
    Pos2::new(snap_to_pixel(painter, pos.x), snap_to_pixel(painter, pos.y))
}

fn snap_pos_center(painter: &egui::Painter, pos: Pos2) -> Pos2 {
    let ppp = painter.pixels_per_point();
    Pos2::new(
        ((pos.x * ppp - 0.5).round() + 0.5) / ppp,
        ((pos.y * ppp - 0.5).round() + 0.5) / ppp,
    )
}

/// Round an icon extent to an even number of physical pixels so a shape
/// centred on a pixel centre has both edges on pixel centres. One-pixel
/// strokes then land on whole pixels instead of blurring across two.
fn snap_even_extent(painter: &egui::Painter, value: f32) -> f32 {
    let ppp = painter.pixels_per_point();
    let pixels = (value * ppp).round().max(1.0);
    let pixels = if (pixels as u32).is_multiple_of(2) {
        pixels
    } else {
        pixels + 1.0
    };
    pixels / ppp
}

/// Stroke width in whole physical pixels, never thinner than one pixel.
fn snap_stroke(painter: &egui::Painter, width: f32) -> f32 {
    let ppp = painter.pixels_per_point();
    (width * ppp).round().max(1.0) / ppp
}

/// Both consumer icons scale with the rect's shorter side so a pair on one
/// line (pointer and wheel) has the same height and the same centre line.
fn draw_cursor_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let center = snap_pos_center(painter, rect.center());
    let size = snap_even_extent(painter, rect.width().min(rect.height()) * 0.9);
    // The arrow's bounding box centre is (0.41, 0.54) of `size`; centre that,
    // not the polygon origin, so it sits level with the wheel.
    let origin = snap_pos(painter, center - Vec2::new(size * 0.41, size * 0.54));
    let pts = [
        origin + Vec2::new(0.0, 0.0),
        origin + Vec2::new(size * 0.82, size * 0.60),
        origin + Vec2::new(size * 0.48, size * 0.60),
        origin + Vec2::new(size * 0.70, size * 1.02),
        origin + Vec2::new(size * 0.52, size * 1.08),
        origin + Vec2::new(size * 0.32, size * 0.68),
        origin + Vec2::new(0.0, size * 0.85),
    ]
    .map(|point| snap_pos(painter, point));
    painter.add(egui::Shape::convex_polygon(
        pts.to_vec(),
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 45),
        Stroke::new(snap_stroke(painter, 1.4_f32), color),
    ));
}

fn draw_scroll_wheel_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let center = snap_pos_center(painter, rect.center());
    let h = snap_even_extent(painter, rect.width().min(rect.height()) * 0.96);
    let w = snap_even_extent(painter, h * 0.62);
    let body_rect = Rect::from_center_size(center, Vec2::new(w, h));
    let stroke = snap_stroke(painter, 1.3_f32);
    painter.rect_filled(
        body_rect,
        w * 0.42,
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30),
    );
    painter.rect_stroke(
        body_rect,
        w * 0.42,
        Stroke::new(stroke, color),
        StrokeKind::Inside,
    );
    // Upper centre wheel capsule
    let wheel_center = snap_pos_center(painter, Pos2::new(center.x, center.y - h * 0.18));
    let wheel_rect = Rect::from_center_size(
        wheel_center,
        Vec2::new(
            snap_even_extent(painter, w * 0.25),
            snap_even_extent(painter, h * 0.33),
        ),
    );
    painter.rect_filled(wheel_rect, w * 0.125, color);
    // Subtle tick line below the wheel
    let tick_top = snap_pos_center(painter, Pos2::new(center.x, center.y + h * 0.14));
    let tick_bottom = snap_pos_center(painter, Pos2::new(center.x, center.y + h * 0.31));
    painter.line_segment(
        [tick_top, tick_bottom],
        Stroke::new(
            snap_stroke(painter, 1.0_f32),
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 120),
        ),
    );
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
    painter.circle_stroke(center, radius + 1.0, Stroke::new(1.0_f32, HANDLE_RING));
}

fn nav_item(ui: &mut Ui, selected: bool, label: &str) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, NAV_RADIUS, NAV_SELECTED);
        let bar = Rect::from_min_max(
            Pos2::new(rect.min.x, rect.min.y + 9.0),
            Pos2::new(rect.min.x + 3.0, rect.max.y - 9.0),
        );
        ui.painter().rect_filled(bar, NAV_BAR_RADIUS, ACCENT);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, NAV_RADIUS, style::nav_hovered());
    }
    ui.painter().text(
        Pos2::new(rect.min.x + 13.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        if selected {
            NAV_TEXT_SELECTED
        } else {
            NAV_TEXT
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
