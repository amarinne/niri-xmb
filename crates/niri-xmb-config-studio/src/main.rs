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
#[cfg(test)]
mod copy_lint;
mod curves;
mod flydigi;
mod focus;
mod i18n;
#[cfg(test)]
mod journey;
mod keymap;
mod layout_scale;
mod live;
mod model;
mod osk;
mod peripherals;
mod prefs;
mod preview;
mod sections;
mod shortcuts;
mod single_instance;
mod style;
mod takeover;
mod tree;
mod ui;
mod validation;
mod verbs;
mod widgets;

use anyhow::{Context, Result};
use eframe::egui;
use egui::{
    Color32, Id, Key, Modifiers, Pos2, Rect, RichText, Sense, Stroke, TextureHandle,
    TextureOptions, Ui,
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
    ACCENT, BORDER, CARD, CARD_RADIUS, ERROR, FIELD_BG, HANDLE_RING, KEY_CAP_BOUND, OK, TEXT,
    TEXT_DIM, TEXT_MUTED, WARN,
};

// Numeric rows cover the daemon's full validated range. Text boxes accept
// every value the validator allows, so typing is never narrower than the slider.
const TIMING_SLIDER_MIN_MS: u64 = 0;
const TIMING_SLIDER_MAX_MS: u64 = niri_xmb::config::MAX_DURATION_MS;
const TIMING_SLIDER_STEP_MS: u64 = 5;
const ANIMATION_SLIDER_MIN_MS: f64 = TIMING_SLIDER_MIN_MS as f64;
const ANIMATION_SLIDER_MAX_MS: f64 = TIMING_SLIDER_MAX_MS as f64;
const ANIMATION_SLIDER_STEP_MS: f64 = TIMING_SLIDER_STEP_MS as f64;
const HOT_SAVE_SETTLE: Duration = Duration::from_millis(150);
const HOT_SAVE_HISTORY_SETTLE: Duration = Duration::from_millis(450);
const HOT_SAVE_TEXT_SETTLE: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum HotSaveWait {
    #[default]
    Default,
    History,
}

const _: () = {
    assert!(TIMING_SLIDER_MIN_MS == 0);
    assert!(TIMING_SLIDER_MAX_MS == niri_xmb::config::MAX_DURATION_MS);
    assert!(ANIMATION_SLIDER_STEP_MS == 5.0);
};

fn revision_cache_stale(cached: u64, current: u64) -> bool {
    cached != current
}

fn hot_save_ready_after(
    pending: bool,
    last_edit_at: Option<Instant>,
    pointer_down: bool,
    now: Instant,
    settle: Duration,
) -> bool {
    pending
        && !pointer_down
        && last_edit_at.is_some_and(|at| now.saturating_duration_since(at) >= settle)
}

#[cfg(test)]
fn hot_save_ready(
    pending: bool,
    last_edit_at: Option<Instant>,
    pointer_down: bool,
    now: Instant,
) -> bool {
    hot_save_ready_after(pending, last_edit_at, pointer_down, now, HOT_SAVE_SETTLE)
}

fn reset_focused_text_edit(ctx: &egui::Context, id: egui::Id) {
    if let Some(mut state) = egui::text_edit::TextEditState::load(ctx, id) {
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(usize::MAX),
            )));
        state.clear_undoer();
        state.store(ctx, id);
    }
}

use controller::{ControllerTab, Template};
use live::{LiveState, StudioInputState, spawn_live};
use model::{
    Consumer, ConsumerSource, DirectionBind, Patch, compute_patch, default_niri_xmb, expand_home,
    get_path, load_config, load_default_config, restart, seed_missing_template_siblings,
    set_json_path, validate_patch,
};
use niri_xmb::config::GamepadPreset;
use preview::PreviewState;
use takeover::{TakeoverController, TakeoverRole};
use ui::{draw_cursor_icon, draw_scroll_wheel_icon, metric_chip};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    Popup,
    Bars,
    Keyboard,
    Controller,
    FlyDigi,
    Tartarus,
}

impl Section {
    const ALL: [(Section, &'static str); 6] = [
        (Self::Popup, "Panel"),
        (Self::Bars, "Bars"),
        (Self::Keyboard, "Keyboard"),
        (Self::Controller, "Controller"),
        (Self::FlyDigi, "FlyDigi"),
        (Self::Tartarus, "Tartarus"),
    ];

    pub(crate) const fn pref_key(self) -> &'static str {
        match self {
            Self::Popup => "panel",
            Self::Bars => "bars",
            Self::Keyboard => "keyboard",
            Self::Controller => "controller",
            Self::FlyDigi => "flydigi",
            Self::Tartarus => "tartarus",
        }
    }

    pub(crate) fn from_pref_key(key: &str) -> Self {
        match key {
            "panel" | "popup" => Self::Popup,
            "bars" => Self::Bars,
            "keyboard" => Self::Keyboard,
            "controller" => Self::Controller,
            "flydigi" => Self::FlyDigi,
            "tartarus" => Self::Tartarus,
            _ => Self::Popup,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum PopupTab {
    #[default]
    PanelPlacements,
    BehaviorPeekAnimation,
    Theme,
    Inputs,
}

impl PopupTab {
    const ALL: [Self; 4] = [
        Self::PanelPlacements,
        Self::BehaviorPeekAnimation,
        Self::Theme,
        Self::Inputs,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::PanelPlacements => "Placements",
            Self::BehaviorPeekAnimation => "Behavior",
            Self::Theme => "Theme",
            Self::Inputs => "Inputs",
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
    /// Direction binds in other Navi maps (Base + modsets).
    cross: Vec<DirectionBind>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ActionErrorKind {
    Save,
    Restart,
    Load,
    Other,
}

impl ActionErrorKind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Save => "Save failed",
            Self::Restart => "Restart failed",
            Self::Load => "Load failed",
            Self::Other => "Action failed",
        }
    }
}

/// Confirmation prompt shown before Load discards unsaved edits.
#[derive(Clone, Debug)]
pub(crate) struct LoadConfirm {
    pub(crate) target_path: String,
    /// Focused button: 0 = Keep Draft (safe default), 1 = Discard & Load.
    pub(crate) selected: usize,
    pub(crate) focus_default: bool,
    pub(crate) rect: Rect,
}

struct SaveResult {
    generation: u64,
    model: Value,
    result: Value,
}

struct RestartResult {
    generation: u64,
    result: Value,
}

struct ValidateResult {
    generation: u64,
    key: String,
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
    /// Path of the currently loaded or default-backed config; used for save,
    /// validate, `config_dir`, and daemon restart so typing in the command bar
    /// never redirects active operations before Load succeeds.
    loaded_config_path: String,
    /// True when built-in defaults are loaded for an absent config file before
    /// the first Save creates the file on disk.
    create_pending: bool,
    create_base_text: String,
    load_confirm: Option<LoadConfirm>,
    model: Value,
    loaded: Value,
    history_undo: Vec<Value>,
    history_redo: Vec<Value>,
    history_cursor: Value,
    /// Latest observed model value, used to detect per-frame mutations even
    /// while a continuous drag or text edit defers pushing a history step.
    synced_model: Value,
    model_revision: u64,
    cached_patch_revision: u64,
    cached_patch: Patch,
    is_dirty: bool,
    last_edit_at: Option<Instant>,
    hot_save_pending: bool,
    hot_save_wait: HotSaveWait,
    save_generation: u64,
    save_in_flight: bool,
    save_write_lock: Arc<Mutex<()>>,
    save_tx: Sender<SaveResult>,
    save_rx: Receiver<SaveResult>,
    repaint_ctx: Option<egui::Context>,
    local_text_ids: Vec<egui::Id>,
    last_focused_model_text: Option<egui::Id>,
    /// Standalone daemon restart (D9): same `niri-xmb restart` path as
    /// Save & Restart, but without writing pending edits first.
    restart_generation: u64,
    restart_in_flight: bool,
    /// Whether the visible error came from a restart, so a later success
    /// clears only its own failure and never a validation error.
    restart_failed: bool,
    restart_tx: Sender<RestartResult>,
    restart_rx: Receiver<RestartResult>,
    validate_generation: u64,
    validate_in_flight: bool,
    validate_tx: Sender<ValidateResult>,
    validate_rx: Receiver<ValidateResult>,
    candidate_patch_key: String,
    open_pending_after_validate: bool,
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

    popup_tab: PopupTab,
    source_prompt: Option<SourcePrompt>,
    error: String,
    error_kind: Option<ActionErrorKind>,
    candidate: String,
    hot_save: bool,
    collapsed: BTreeMap<String, bool>,
    /// Manual zoom multiplier from Ctrl+plus/minus/0, kept between runs.
    user_zoom: f32,
    /// Fit zoom applied last frame, so a resize inside half a step holds.
    fit_zoom: Option<f32>,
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
    /// Loaded lazily on the first visit to Keyboard or explicit Reload.
    shortcuts: shortcuts::Inventory,
    shortcuts_loaded: bool,
    pub(crate) keymap_search: String,
    pub(crate) keymap_selected: Option<String>,
    pub(crate) shortcut_owner: Option<String>,
    pub(crate) shortcut_context: Option<shortcuts::ScopeCategory>,
    pub(crate) shortcut_conflicts_only: bool,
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
    /// Razer Tartarus Pro and Logitech B100 foot pedal state in the `Tartarus` section.
    pub(crate) peripherals: peripherals::PeripheralsState,
    /// Navigation tree and focus path, driven by the eight verbs.
    focus: focus::FocusEngine,
    /// Whether an egui-native widget held focus after the content build, so
    /// keyboard mode can tell a text edit that owns keys from pointer mode.
    native_focused: bool,
    /// Main menu (close at the rail): Save & Restart, Undo, Redo, Restart
    /// daemon, Changes.
    show_menu: bool,
    /// Bottom status footer showing active input mode and key hints.
    show_hints: bool,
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
    /// Keyboard keys per popup verb, read from the saved config only.
    verb_keys: verbs::VerbKeys,
    /// Snapshot of the nav pass that verbs of this frame read.
    nav_frame: verbs::NavFrame,
    /// Pad verbs that act as their default key on the focused native
    /// widget; queued into the next frame before the content builds.
    native_replay: Vec<egui::Event>,
    /// Events replayed into this frame, so the nav pass never reads them
    /// as keyboard verbs.
    replayed: Vec<egui::Event>,
    /// A field that confirm clicks through native focus this frame; the
    /// nav pass releases the focus afterwards.
    click_pending: Option<Id>,
    /// The open step editor of a Number or Choice field.
    field_edit: Option<verbs::FieldEdit>,
    /// Where the last verb came from, for the hint bar glyphs.
    last_source: verbs::VerbSource,
    /// The native text box an open keyboard typed into last frame.
    osk_native_focus: Option<Id>,
    /// Shared status handle reporting unsaved edits and UI liveness to a
    /// second studio launch.
    instance_status: Option<single_instance::InstanceStatusHandle>,
}

impl StudioApp {
    fn new(cc: &eframe::CreationContext<'_>, config: PathBuf, niri_xmb: PathBuf) -> Self {
        configure(&cc.egui_ctx);
        let (save_tx, save_rx) = mpsc::channel();
        let (restart_tx, restart_rx) = mpsc::channel();
        let (validate_tx, validate_rx) = mpsc::channel();
        let keymap = keymap::NiriKeymap::default();
        let shortcuts = shortcuts::Inventory::default();
        let section = prefs::load_last_section()
            .as_deref()
            .map_or(Section::Popup, Section::from_pref_key);
        let mut app = Self {
            niri_xmb: niri_xmb.clone(),
            config_path: config.display().to_string(),
            loaded_config_path: String::new(),
            create_pending: false,
            create_base_text: String::new(),
            load_confirm: None,
            model: Value::Null,
            loaded: Value::Null,
            history_undo: Vec::new(),
            history_redo: Vec::new(),
            history_cursor: Value::Null,
            synced_model: Value::Null,
            model_revision: 0,
            cached_patch_revision: u64::MAX,
            cached_patch: Patch::default(),
            is_dirty: false,
            last_edit_at: None,
            hot_save_pending: false,
            hot_save_wait: HotSaveWait::Default,
            save_generation: 0,
            save_in_flight: false,
            save_write_lock: Arc::new(Mutex::new(())),
            save_tx,
            save_rx,
            repaint_ctx: None,
            local_text_ids: Vec::new(),
            last_focused_model_text: None,
            restart_generation: 0,
            restart_in_flight: false,
            restart_failed: false,
            restart_tx,
            restart_rx,
            validate_generation: 0,
            validate_in_flight: false,
            validate_tx,
            validate_rx,
            candidate_patch_key: String::new(),
            open_pending_after_validate: false,
            sha256: String::new(),
            section,
            show_changes: false,
            checked_patch: String::new(),
            template: Template::Xbox,
            selected: Template::Xbox.default_control(),
            controller_tab: ControllerTab::Bindings,
            buttons: bindings::PageState::default(),
            peripherals: peripherals::PeripheralsState::default(),
            popup_tab: PopupTab::PanelPlacements,
            source_prompt: None,
            error: String::new(),
            error_kind: None,
            candidate: String::new(),
            hot_save: prefs::load_hot_save(),
            collapsed: prefs::load_collapsed(),
            user_zoom: prefs::load_user_zoom(),
            fit_zoom: None,
            selected_point: None,
            live: Arc::new(Mutex::new(LiveState::default())),
            live_stop: Arc::new(AtomicBool::new(false)),
            live_thread: None,
            xbox_texture: None,
            ds4_texture: None,
            preview: PreviewState::new(),
            numeric_text: HashMap::new(),
            color_drafts: HashMap::new(),
            keymap,
            keymap_at: Instant::now(),
            shortcuts,
            shortcuts_loaded: false,
            keymap_search: String::new(),
            keymap_selected: None,
            shortcut_owner: None,
            shortcut_context: None,
            shortcut_conflicts_only: false,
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
            show_hints: prefs::load_show_hints(),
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
            verb_keys: verbs::VerbKeys::default(),
            nav_frame: verbs::NavFrame::default(),
            native_replay: Vec::new(),
            replayed: Vec::new(),
            click_pending: None,
            field_edit: None,
            last_source: verbs::VerbSource::Keyboard,
            osk_native_focus: None,
            instance_status: None,
        };
        // Headless test builds must never connect to a running user daemon
        // on $XDG_RUNTIME_DIR; tests drive `live` directly instead.
        if !cfg!(test) {
            app.live_thread = Some(spawn_live(
                cc.egui_ctx.clone(),
                niri_xmb,
                Arc::clone(&app.live),
                Arc::clone(&app.live_stop),
            ));
        }
        app.load();
        app
    }

    fn with_instance_status(mut self, status: single_instance::InstanceStatusHandle) -> Self {
        self.instance_status = Some(status);
        self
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
        self.peripherals.cancel_transient_modes();
        self.invalidate_validation_cache();
        self.selected_point = None;
        self.ui_epoch = self.ui_epoch.wrapping_add(1);
    }

    fn invalidate_validation_cache(&mut self) {
        self.checked_patch.clear();
        self.candidate.clear();
        self.candidate_patch_key.clear();
        self.open_pending_after_validate = false;
        self.validate_in_flight = false;
        self.validate_generation = self.validate_generation.wrapping_add(1);
        self.validated_model = Value::Null;
        self.validated_path.clear();
    }

    fn invalidate_in_flight_actions(&mut self) {
        self.save_generation = self.save_generation.wrapping_add(1);
        self.save_in_flight = false;
        self.restart_generation = self.restart_generation.wrapping_add(1);
        self.restart_in_flight = false;
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.save_in_flight || self.restart_in_flight
    }

    pub(crate) fn peripherals_recording(&self) -> bool {
        self.section == Section::Tartarus && self.peripherals.is_recording()
    }

    fn has_modal_overlay(&self) -> bool {
        self.load_confirm.is_some()
            || self.field_edit.is_some()
            || self.colour_edit.is_some()
            || self.osk.is_some()
            || self.show_menu
            || self.source_prompt.is_some()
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

    /// Active config path for save, validate, `config_dir`, and daemon restart.
    pub(crate) fn active_config_path(&self) -> &str {
        if self.loaded_config_path.is_empty() {
            &self.config_path
        } else {
            &self.loaded_config_path
        }
    }

    pub(crate) fn set_action_error(&mut self, kind: ActionErrorKind, message: impl Into<String>) {
        self.error = message.into();
        self.error_kind = Some(kind);
    }

    pub(crate) fn clear_action_error(&mut self) {
        self.error.clear();
        self.error_kind = None;
    }

    /// Trigger Load from the command bar: prompt first when edits are unsaved.
    pub(crate) fn request_load(&mut self) {
        if self.dirty() {
            self.load_confirm = Some(LoadConfirm {
                target_path: self.config_path.clone(),
                selected: 0,
                focus_default: true,
                rect: Rect::NOTHING,
            });
            return;
        }
        let target = self.config_path.clone();
        self.load_path(&target);
    }

    pub(crate) fn cancel_load_confirm(&mut self) {
        self.load_confirm = None;
    }

    pub(crate) fn confirm_load_discard(&mut self) {
        if let Some(confirm) = self.load_confirm.take() {
            self.load_path(&confirm.target_path);
        }
    }

    pub(crate) fn load_confirm_verb(&mut self, verb: verbs::Verb) {
        use verbs::Verb;
        let Some(confirm) = &mut self.load_confirm else {
            return;
        };
        match verb {
            Verb::Close => self.cancel_load_confirm(),
            Verb::Left | Verb::Up | Verb::Previous | Verb::Right | Verb::Down | Verb::Next => {
                confirm.selected = usize::from(confirm.selected == 0);
            }
            Verb::Confirm => {
                if confirm.selected == 0 {
                    self.cancel_load_confirm();
                } else {
                    self.confirm_load_discard();
                }
            }
        }
    }

    fn load(&mut self) {
        let target = self.config_path.clone();
        self.load_path(&target);
    }

    /// Load `path` into a local result before mutating state so any failed load
    /// preserves the current draft, undo/redo stacks, and `loaded_config_path`.
    fn load_path(&mut self, path: &str) {
        let result = load_config(&self.niri_xmb, &json!({"path": path}));
        if result["ok"] != true {
            if self.model == Value::Null {
                if result["missing"] == true {
                    let target = result["path"].as_str().unwrap_or(path).to_string();
                    self.load_default_draft(target);
                    return;
                }
                self.loaded_config_path.clear();
                self.set_action_error(
                    ActionErrorKind::Load,
                    result["error"].as_str().unwrap_or("load failed"),
                );
                self.show_changes = false;
            } else {
                self.set_action_error(
                    ActionErrorKind::Load,
                    result["error"].as_str().unwrap_or("load failed"),
                );
            }
            return;
        }
        let loaded_path = result["path"].as_str().unwrap_or(path).to_string();
        let text = result["text"].as_str().unwrap_or("").to_string();
        let sha256 = result["sha256"].as_str().unwrap_or("").to_string();
        self.apply_loaded_model(loaded_path, result["config"].clone(), text, sha256, false);
    }

    /// Load built-in defaults directly into memory as a clean editable model
    /// when `config.toml` does not exist yet; nothing is written until Save.
    pub(crate) fn load_default_draft(&mut self, target: String) {
        let result = load_default_config(&self.niri_xmb);
        if result["ok"] != true {
            self.set_action_error(
                ActionErrorKind::Load,
                result["error"].as_str().unwrap_or("default load failed"),
            );
            return;
        }
        let base_text = result["text"].as_str().unwrap_or("").to_string();
        self.apply_loaded_model(
            target,
            result["config"].clone(),
            base_text,
            String::new(),
            true,
        );
    }

    fn apply_loaded_model(
        &mut self,
        target: String,
        config: Value,
        source_text: String,
        sha256: String,
        create_pending: bool,
    ) {
        self.invalidate_in_flight_actions();
        self.invalidate_transient_ui();
        self.loaded_config_path = target.clone();
        self.config_path = target;
        self.create_pending = create_pending;
        self.create_base_text = if create_pending {
            source_text.clone()
        } else {
            String::new()
        };
        self.load_confirm = None;
        self.model = config;
        self.loaded = self.model.clone();
        self.verb_keys = verbs::VerbKeys::from_saved(&self.loaded);
        self.takeover.set_saved_config(&self.loaded);
        self.history_undo.clear();
        self.history_redo.clear();
        self.history_cursor = self.model.clone();
        self.synced_model = self.model.clone();
        self.model_revision = self.model_revision.wrapping_add(1);
        self.cached_patch_revision = u64::MAX;
        self.is_dirty = false;
        self.last_edit_at = None;
        self.hot_save_pending = false;
        self.hot_save_wait = HotSaveWait::Default;
        self.sha256 = sha256;
        self.restart_failed = false;
        self.clear_action_error();
        self.numeric_text.clear();
        self.color_drafts.clear();
        self.candidate.clear();
        self.show_changes = false;
        self.checked_patch.clear();
        let config_dir = self.config_dir();
        self.config_base_style = model::config_base_style(&source_text, &config_dir)
            .unwrap_or_else(|| model::template_model()["style"].clone());
        self.theme_style = get_path(&self.model, "style")
            .cloned()
            .unwrap_or(Value::Null);
        self.theme_style_key = model_theme(&self.model).unwrap_or_default();
        self.theme_file = if self.theme_style_key.is_empty() {
            None
        } else {
            model::ThemeFile::load(&self.theme_style_key, &config_dir)
        };
        self.validated_model = Value::Null;
        self.validated_path.clear();
    }

    fn dirty(&self) -> bool {
        self.is_dirty && self.model != Value::Null
    }

    pub(crate) fn can_save(&self) -> bool {
        (self.is_dirty || self.create_pending)
            && self.model != Value::Null
            && self.field_errors.is_empty()
            && !self.is_busy()
    }

    /// Recompute inline field errors from the current model. Runs once per
    /// frame; the daemon validator is the single source of truth.
    fn refresh_validation(&mut self) {
        let active_path = self.active_config_path().to_string();
        if !revision_cache_stale(self.validated_model_revision, self.model_revision)
            && self.validated_path == active_path
        {
            return;
        }
        self.validated_model = self.model.clone();
        self.validated_model_revision = self.model_revision;
        self.validated_path = active_path.clone();
        let expanded_path = expand_home(&active_path);
        let config_dir = expanded_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        self.field_errors = validation::field_errors_with_dir(&self.model, &config_dir);
        if let Some(theme) = get_path(&self.model, "theme").and_then(Value::as_str)
            && let Some(message) = validation::theme_error(theme, &expanded_path.to_string_lossy())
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
            self.set_action_error(ActionErrorKind::Other, error.message.clone());
        } else if !self.field_errors.is_empty() {
            self.clear_action_error();
        }
    }

    fn field_error(&self, path: &str) -> Option<&str> {
        self.field_errors
            .iter()
            .find(|error| error.path == path || error.path.starts_with(&format!("{path}.")))
            .map(|error| error.message.as_str())
    }

    fn config_dir(&self) -> PathBuf {
        expand_home(self.active_config_path())
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn canonical_style_for_theme(
        base: &Value,
        theme: Option<&str>,
        config_dir: &std::path::Path,
    ) -> Value {
        let raw = model::style_for_theme(base, theme, config_dir).unwrap_or_else(|_| base.clone());
        serde_json::from_value::<niri_xmb::config::StyleConfig>(raw.clone())
            .ok()
            .and_then(|style| serde_json::to_string(&style).ok())
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .unwrap_or(raw)
    }

    /// Re-resolve the displayed style and paired `ThemeFile` snapshot only when
    /// the active `theme` reference changed (e.g. undo/redo changing `theme`).
    /// Never reloads `self.theme_file` from disk while `theme` stays unchanged,
    /// so external theme edits are detected as conflicts on Save.
    fn refresh_theme_info(&mut self) {
        let theme = model_theme(&self.model);
        let key = theme.clone().unwrap_or_default();
        if key == self.theme_style_key {
            return;
        }
        let config_dir = self.config_dir();
        self.theme_file = theme
            .as_deref()
            .and_then(|theme| model::ThemeFile::load(theme, &config_dir));
        self.theme_style =
            Self::canonical_style_for_theme(&self.config_base_style, theme.as_deref(), &config_dir);
        self.theme_style_key = key;
        self.cached_patch_revision = u64::MAX;
        self.checked_patch.clear();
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
        let shown = Self::canonical_style_for_theme(&base, next.as_deref(), &config_dir);
        // The baseline stays the reloaded document without session edits, so
        // preserved edits to keys no theme controls remain pending.
        self.theme_style =
            Self::canonical_style_for_theme(&self.config_base_style, next.as_deref(), &config_dir);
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
        self.numeric_text.clear();
        self.color_drafts.clear();
        self.cached_patch_revision = u64::MAX;
        self.invalidate_validation_cache();
    }

    fn show_field_error(&self, ui: &mut Ui, path: &str) {
        if let Some(message) = self.field_error(path) {
            crate::widgets::warn_hover(
                ui,
                self.content_focus
                    .last()
                    .map_or(ui.min_rect(), |(_, rect)| *rect),
                message,
            );
        }
    }

    fn show_exact_field_error(&self, ui: &mut Ui, path: &str) {
        if let Some(error) = self.field_errors.iter().find(|error| error.path == path) {
            crate::widgets::warn_hover(
                ui,
                self.content_focus
                    .last()
                    .map_or(ui.min_rect(), |(_, rect)| *rect),
                &error.message,
            );
        }
    }

    fn show_errors_for_prefix(&self, ui: &mut Ui, path: &str) {
        for error in &self.field_errors {
            if error.path == path || error.path.starts_with(&format!("{path}.")) {
                let rect = error
                    .path
                    .strip_prefix(&format!("{path}."))
                    .filter(|_| path.ends_with(".bindings"))
                    .and_then(|code| {
                        bindings::page_rects(ui.ctx())
                            .callouts
                            .into_iter()
                            .find(|(name, _)| name == code)
                            .map(|(_, rect)| rect)
                    })
                    .unwrap_or_else(|| {
                        self.content_focus
                            .last()
                            .map_or(ui.min_rect(), |(_, rect)| *rect)
                    });
                crate::widgets::warn_hover(ui, rect, &error.message);
            }
        }
    }

    /// Gate saving on field errors so the daemon validator remains a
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

    pub(crate) fn can_undo(&self) -> bool {
        !self.history_undo.is_empty() || self.model != self.history_cursor
    }

    /// Capture one completed UI edit immediately (used by direct tests).
    #[cfg(test)]
    fn sync_history(&mut self) {
        self.sync_model_changes(false);
    }

    /// Track live model edits every frame for preview, validation, and Hot Save
    /// while deferring history commits during continuous drags, text typing, or
    /// step-editor sessions so each gesture lands as one undo step.
    fn sync_model_changes(&mut self, defer_commit: bool) {
        if self.model != self.synced_model {
            // Seed omitted keys in the edited table before recording the step,
            // so one edit writes a complete table and matches what the editor
            // displayed. Skipped when the daemon already supplied every key.
            let patch = compute_patch(&self.history_cursor, &self.model);
            seed_missing_template_siblings(&mut self.model, &self.history_cursor, &patch);
            self.synced_model = self.model.clone();
            self.invalidate_validation_cache();
            self.history_redo.clear();
            self.mark_edited();
        }
        if !defer_commit {
            self.commit_pending_history();
        }
    }

    /// Flush any deferred gesture delta into a single undo entry.
    fn commit_pending_history(&mut self) {
        if self.model != self.history_cursor {
            self.history_undo.push(self.history_cursor.clone());
            if self.history_undo.len() > 50 {
                self.history_undo.remove(0);
            }
            self.history_cursor = self.model.clone();
            self.synced_model = self.model.clone();
            self.history_redo.clear();
        }
    }

    /// Re-sync live tracking after cancelling a step-editor session.
    pub(crate) fn sync_after_cancel(&mut self) {
        self.synced_model = self.model.clone();
        self.invalidate_validation_cache();
        self.refresh_theme_info();
        self.model_revision = self.model_revision.wrapping_add(1);
        self.cached_patch_revision = u64::MAX;
        self.reconcile_dirty_state();
    }

    /// Recompute dirty and Hot Save state against the saved baseline. When an
    /// edit or undo returns `model` to the saved baseline while no save is in
    /// flight, clear dirty and disarm Hot Save instead of writing a no-op.
    fn reconcile_dirty_state(&mut self) {
        if !self.save_in_flight && self.patch().is_empty() && self.theme_patch().is_empty() {
            self.is_dirty = false;
            self.hot_save_pending = false;
            self.last_edit_at = None;
        } else {
            self.is_dirty = true;
            self.last_edit_at = Some(Instant::now());
            self.hot_save_pending = true;
        }
    }

    /// Record that `model` changed: bump the caches, reconcile dirty state, and
    /// arm Hot Save.
    fn mark_edited(&mut self) {
        self.hot_save_wait = HotSaveWait::Default;
        self.model_revision = self.model_revision.wrapping_add(1);
        self.cached_patch_revision = u64::MAX;
        self.reconcile_dirty_state();
    }

    fn mark_history_change(&mut self) {
        self.hot_save_wait = HotSaveWait::History;
        self.model_revision = self.model_revision.wrapping_add(1);
        self.cached_patch_revision = u64::MAX;
        self.reconcile_dirty_state();
    }

    fn hot_save_settle(&self, editing_model_text: bool) -> Duration {
        if self.hot_save_wait == HotSaveWait::History {
            HOT_SAVE_HISTORY_SETTLE
        } else if editing_model_text {
            HOT_SAVE_TEXT_SETTLE
        } else {
            HOT_SAVE_SETTLE
        }
    }

    fn focused_text_kind(&self, ctx: &egui::Context) -> (Option<egui::Id>, bool) {
        let Some(id) = ctx.memory(|memory| memory.focused()) else {
            return (None, false);
        };
        if egui::text_edit::TextEditState::load(ctx, id).is_none() {
            return (None, false);
        }
        if self.local_text_ids.contains(&id) {
            (None, true)
        } else {
            (Some(id), false)
        }
    }

    fn undo(&mut self) {
        // Flush any uncommitted drag/typing gesture so Ctrl+Z undoes it in one
        // step and preserves it on the redo stack.
        self.commit_pending_history();
        if let Some(previous) = self.history_undo.pop() {
            self.history_redo.push(self.model.clone());
            self.model = previous;
            self.synced_model = self.model.clone();
            self.history_cursor = self.model.clone();
            self.numeric_text.clear();
            self.color_drafts.clear();
            self.candidate.clear();
            self.refresh_theme_info();
            self.mark_history_change();
            self.invalidate_transient_ui();
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.history_redo.pop() {
            self.history_undo.push(self.model.clone());
            self.model = next;
            self.synced_model = self.model.clone();
            self.history_cursor = self.model.clone();
            self.numeric_text.clear();
            self.color_drafts.clear();
            self.candidate.clear();
            self.refresh_theme_info();
            self.mark_history_change();
            self.invalidate_transient_ui();
        }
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
        let active_path = self.active_config_path().to_string();
        let mut payload = if self.create_pending {
            json!({
                "path": active_path,
                "create": true,
                "base_text": self.create_base_text,
                "patch": config_patch
            })
        } else {
            json!({
                "path": active_path,
                "sha256": self.sha256,
                "patch": config_patch
            })
        };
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

    pub(crate) fn current_patch_key(&mut self) -> String {
        let patch = self.patch().clone();
        let theme_patch = self.theme_patch().clone();
        format!(
            "{}\n{}\n{}\n{}",
            self.active_config_path(),
            self.create_pending,
            patch.to_json(),
            theme_patch.to_json()
        )
    }

    /// Validate pending edits off the UI thread so the Changes popover and
    /// Open Pending TOML never block rendering on `niri-xmb config-check`.
    pub(crate) fn start_validate(&mut self, key: String, open_after: bool) {
        // A candidate belongs to the exact patch that was checked. Never
        // leave the previous candidate available after a new edit fails.
        self.candidate.clear();
        self.candidate_patch_key.clear();
        self.open_pending_after_validate = open_after;
        self.checked_patch = key.clone();
        if self.model == Value::Null {
            self.open_pending_after_validate = false;
            return;
        }
        if self.inline_error().is_some() {
            self.open_pending_after_validate = false;
            return;
        }
        if let Some(error) = self.trigger_points_error_any() {
            self.set_action_error(ActionErrorKind::Save, error);
            self.open_pending_after_validate = false;
            return;
        }
        if !self.create_pending && self.patch().is_empty() && self.theme_patch().is_empty() {
            self.clear_action_error();
            self.open_pending_after_validate = false;
            return;
        }
        let payload = self.save_payload();
        let niri_xmb = self.niri_xmb.clone();
        let tx = self.validate_tx.clone();
        let repaint_ctx = self.repaint_ctx.clone();
        let generation = self.validate_generation.wrapping_add(1);
        self.validate_generation = generation;
        self.validate_in_flight = true;
        std::thread::spawn(move || {
            let result = validate_patch(&niri_xmb, &payload, false);
            let _ = tx.send(ValidateResult {
                generation,
                key,
                result,
            });
            if let Some(ctx) = repaint_ctx {
                ctx.request_repaint();
            }
        });
    }

    fn poll_validate(&mut self) {
        let mut latest = None;
        while let Ok(result) = self.validate_rx.try_recv() {
            if result.generation == self.validate_generation {
                latest = Some(result);
            }
        }
        let Some(result) = latest else {
            return;
        };
        self.validate_in_flight = false;
        let candidate = result.result["candidate"]
            .as_str()
            .unwrap_or("")
            .to_string();
        if result.result["ok"] == true {
            self.clear_action_error();
            self.candidate = candidate;
            self.candidate_patch_key = result.key;
        } else {
            self.set_action_error(
                ActionErrorKind::Save,
                result.result["error"]
                    .as_str()
                    .unwrap_or("validation failed"),
            );
            self.candidate = candidate;
            self.candidate_patch_key = result.key;
        }
        if std::mem::take(&mut self.open_pending_after_validate) && !self.candidate.is_empty() {
            self.open_pending_preview_file();
        }
    }

    fn save(&mut self, restart_after: bool) -> bool {
        if self.model == Value::Null {
            return false;
        }
        if self.inline_error().is_some() {
            return false;
        }
        if let Some(error) = self.trigger_points_error_any() {
            self.set_action_error(ActionErrorKind::Save, error);
            return false;
        }
        if self.is_busy() {
            return false;
        }
        if !self.create_pending && self.patch().is_empty() && self.theme_patch().is_empty() {
            return false;
        }
        // Every saved checkpoint is a clean undo boundary even when Hot Save
        // fires while a model text box still holds focus.
        self.commit_pending_history();
        let payload = self.save_payload();
        let niri_xmb = self.niri_xmb.clone();
        let model = self.model.clone();
        let tx = self.save_tx.clone();
        let write_lock = Arc::clone(&self.save_write_lock);
        let repaint_ctx = self.repaint_ctx.clone();
        let generation = self.save_generation.wrapping_add(1);
        self.save_generation = generation;
        self.save_in_flight = true;
        std::thread::spawn(move || {
            let _guard = write_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut result = validate_patch(&niri_xmb, &payload, true);
            if result["ok"] == true && restart_after {
                let restart_result = restart(&niri_xmb, &json!({"path": payload["path"]}));
                if restart_result["ok"] != true {
                    result["saved"] = json!(true);
                    result["restart_failed"] = json!(true);
                    result["ok"] = json!(false);
                    result["error"] = restart_result["error"].clone();
                }
            }
            let _ = tx.send(SaveResult {
                generation,
                model,
                result,
            });
            if let Some(ctx) = repaint_ctx {
                ctx.request_repaint();
            }
        });
        true
    }

    /// Apply structured theme-write metadata from `validate_patch` to
    /// `self.theme_file` only when the active `ThemeFile` matches the written
    /// theme path, so a mid-save theme switch never stamps an older theme's
    /// hash or ownership keys onto the newly selected theme.
    fn apply_written_theme_meta(&mut self, theme_meta: &Value, theme_key: &str) -> bool {
        let meta_path = theme_meta["path"].as_str().map(expand_home);
        let sha = theme_meta["sha256"].as_str();
        let keys: Option<std::collections::BTreeSet<String>> =
            theme_meta["keys"].as_array().map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            });
        if let Some(theme) = &mut self.theme_file {
            let matches = match &meta_path {
                Some(path) => expand_home(&theme.path) == *path,
                None => self.theme_style_key == theme_key,
            };
            if !matches {
                return false;
            }
            if let Some(sha) = sha {
                theme.sha256 = sha.to_string();
            }
            if let Some(keys) = keys {
                theme.keys = keys;
            }
            return true;
        }
        if !theme_key.is_empty() && self.theme_style_key == theme_key {
            let config_dir = self.config_dir();
            if let Some(mut loaded) = model::ThemeFile::load(theme_key, &config_dir) {
                if let Some(path) = &meta_path
                    && expand_home(&loaded.path) != *path
                {
                    return false;
                }
                if let Some(sha) = sha {
                    loaded.sha256 = sha.to_string();
                }
                if let Some(keys) = keys {
                    loaded.keys = keys;
                }
                self.theme_file = Some(loaded);
                return true;
            }
        }
        false
    }

    fn poll_save(&mut self) {
        let mut latest = None;
        while let Ok(result) = self.save_rx.try_recv() {
            if result.generation == self.save_generation {
                latest = Some(result);
            }
        }
        let Some(result) = latest else {
            return;
        };
        self.save_in_flight = false;
        let saved = result.result["ok"] == true || result.result["saved"] == true;
        if let Some(candidate) = result.result["candidate"].as_str() {
            self.candidate = candidate.to_string();
            self.candidate_patch_key.clear();
        }
        if saved {
            // Unconditionally advance the saved baseline to what landed on
            // disk, even if the user edited or undid while the save was in
            // flight. Keep `self.model` untouched so `dirty()` stays true when
            // `result.model != self.model`.
            self.loaded = result.model.clone();
            self.verb_keys = verbs::VerbKeys::from_saved(&self.loaded);
            self.takeover.set_saved_config(&self.loaded);
            self.sha256 = result.result["sha256"]
                .as_str()
                .unwrap_or(&self.sha256)
                .to_string();
            self.create_pending = false;
            self.create_base_text.clear();
            self.cached_patch_revision = u64::MAX;
            self.checked_patch.clear();
            self.candidate_patch_key.clear();
            let config_dir = self.config_dir();
            if let Some(base) = result.result["candidate"]
                .as_str()
                .and_then(|candidate| model::config_base_style(candidate, &config_dir))
            {
                self.config_base_style = base;
            }
            let prev_theme_key = self.theme_style_key.clone();
            let saved_theme_key = model_theme(&result.model).unwrap_or_default();
            let active_theme_key = model_theme(&self.model).unwrap_or_default();
            if active_theme_key == saved_theme_key {
                self.theme_style = get_path(&result.model, "style")
                    .cloned()
                    .unwrap_or(Value::Null);
                self.theme_style_key = saved_theme_key.clone();
                if saved_theme_key.is_empty() {
                    self.theme_file = None;
                } else if let Some(theme_meta) = result.result.get("theme").filter(|v| !v.is_null())
                {
                    if !self.apply_written_theme_meta(theme_meta, &saved_theme_key) {
                        self.theme_file = model::ThemeFile::load(&saved_theme_key, &config_dir);
                    }
                } else if saved_theme_key != prev_theme_key || self.theme_file.is_none() {
                    self.theme_file = model::ThemeFile::load(&saved_theme_key, &config_dir);
                }
            } else {
                // The user switched themes while the save was in flight.
                // Rebuild active-theme baseline metadata against the saved
                // config base without stamping the older theme's hash/keys.
                self.theme_style_key = active_theme_key.clone();
                self.theme_style = Self::canonical_style_for_theme(
                    &self.config_base_style,
                    (!active_theme_key.is_empty()).then_some(active_theme_key.as_str()),
                    &config_dir,
                );
                if active_theme_key.is_empty() {
                    self.theme_file = None;
                } else if self
                    .theme_file
                    .as_ref()
                    .is_none_or(|theme| theme.label != active_theme_key)
                {
                    self.theme_file = model::ThemeFile::load(&active_theme_key, &config_dir);
                }
            }
            if result.model == self.model {
                self.is_dirty = false;
                self.hot_save_pending = false;
                self.last_edit_at = None;
                self.show_changes = false;
            } else {
                self.is_dirty = true;
                if self.hot_save {
                    self.hot_save_pending = true;
                    if self.last_edit_at.is_none() {
                        self.last_edit_at = Some(Instant::now());
                    }
                }
            }
        } else if result.result["theme_saved"] == true {
            // Partial save: the theme rename succeeded before config rename
            // failed. Advance the saved theme baseline and hash only if the
            // active theme still matches the file that was written.
            let saved_theme_key = model_theme(&result.model).unwrap_or_default();
            let active_theme_key = model_theme(&self.model).unwrap_or_default();
            let mut theme_meta = result.result.get("theme").cloned().unwrap_or(Value::Null);
            if theme_meta.is_null()
                && let Some(sha) = result.result["theme_sha256"].as_str()
            {
                theme_meta = json!({"sha256": sha});
            }
            let applied = active_theme_key == saved_theme_key
                && !theme_meta.is_null()
                && self.apply_written_theme_meta(&theme_meta, &saved_theme_key);
            if applied {
                let written_keys: Vec<String> = self
                    .theme_file
                    .as_ref()
                    .map(|theme| theme.keys.iter().cloned().collect())
                    .unwrap_or_default();
                if let Some(baseline_style) = self.theme_style.as_object_mut() {
                    let model_style = get_path(&result.model, "style").and_then(Value::as_object);
                    let meta_style = theme_meta.get("style").and_then(Value::as_object);
                    for key in written_keys {
                        if let Some(value) = model_style
                            .and_then(|map| map.get(&key))
                            .or_else(|| meta_style.and_then(|map| map.get(&key)))
                        {
                            baseline_style.insert(key, value.clone());
                        }
                    }
                }
            }
            self.cached_patch_revision = u64::MAX;
            self.checked_patch.clear();
            self.candidate_patch_key.clear();
        }
        if result.result["ok"] != true {
            if result.result["restart_failed"] == true {
                self.restart_failed = true;
                self.set_action_error(
                    ActionErrorKind::Restart,
                    result.result["error"].as_str().unwrap_or("restart failed"),
                );
            } else {
                self.set_action_error(
                    ActionErrorKind::Save,
                    result.result["error"].as_str().unwrap_or("save failed"),
                );
            }
        } else if result.model == self.model
            || matches!(
                self.error_kind,
                Some(ActionErrorKind::Save | ActionErrorKind::Restart)
            )
        {
            self.restart_failed = false;
            self.clear_action_error();
        }
    }

    /// Restart the daemon from the config file on disk, without saving
    /// pending edits. The CLI validates first and leaves a running daemon
    /// alone when the file is invalid.
    fn restart_daemon(&mut self) {
        if self.is_busy() {
            return;
        }
        let niri_xmb = self.niri_xmb.clone();
        let path = self.active_config_path().to_string();
        let tx = self.restart_tx.clone();
        let write_lock = Arc::clone(&self.save_write_lock);
        let repaint_ctx = self.repaint_ctx.clone();
        let generation = self.restart_generation.wrapping_add(1);
        self.restart_generation = generation;
        self.restart_in_flight = true;
        std::thread::spawn(move || {
            let _guard = write_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let result = restart(&niri_xmb, &json!({"path": path}));
            let _ = tx.send(RestartResult { generation, result });
            if let Some(ctx) = repaint_ctx {
                ctx.request_repaint();
            }
        });
    }

    fn poll_restart(&mut self) {
        let mut latest = None;
        while let Ok(result) = self.restart_rx.try_recv() {
            if result.generation == self.restart_generation {
                latest = Some(result);
            }
        }
        let Some(result) = latest else {
            return;
        };
        self.restart_in_flight = false;
        if result.result["ok"] != true {
            self.restart_failed = true;
            self.set_action_error(
                ActionErrorKind::Restart,
                result.result["error"].as_str().unwrap_or("restart failed"),
            );
        } else if self.restart_failed {
            self.restart_failed = false;
            self.clear_action_error();
        }
    }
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
    /// The nav pass, driven by the popup's eight verbs. Keyboard verbs come
    /// from the saved `[gamepad.popup]` keys; pad verbs come from the
    /// daemon's `verb` frames and the D9 fallback. While a native widget
    /// edits text, keys stay native so typing never loses characters, and
    /// only a close key that never types (Esc, a function key) acts.
    fn handle_nav_keys(
        &mut self,
        ctx: &egui::Context,
        native_before: bool,
        popup_before: bool,
        pad: Vec<verbs::PadInput>,
    ) {
        crate::focus::clear_steps(ctx);
        // begin_pass already cleared native focus when this frame carries
        // Esc, so the close ladder reads last frame's state: that is the
        // one that knows editing was underway.
        let editing_last_frame = self.native_focused;
        self.native_focused = ctx.memory(|memory| memory.focused().is_some());
        // Browse (the tree steers) versus editing (native owns keys): the
        // gate reads pre-build focus. A confirm click holds native focus for
        // one frame only and stays in browse.
        let clicking = self.click_pending.take();
        let browse = !native_before || clicking.is_some();
        self.nav_frame = verbs::NavFrame {
            browse,
            editing: editing_last_frame && clicking.is_none(),
            popup_before,
            acted: false,
            requested: false,
        };
        let acting = self.show_menu
            || self.load_confirm.is_some()
            || self.osk.is_some()
            || self.colour_edit.is_some()
            || self.field_edit.is_some()
            || browse;
        let keys = &self.verb_keys;
        let replayed = std::mem::take(&mut self.replayed);
        let pressed = ctx.input_mut(|input| {
            // Replayed keys reach their widget during the build; they are
            // not keyboard verbs.
            for event in replayed.iter().rev() {
                if let Some(position) = input.events.iter().rposition(|e| e == event) {
                    input.events.remove(position);
                }
            }
            // Each event carries the modifiers held at press time, so a
            // Shift+Tab whose Shift was already released still reads as
            // previous. Acting frames consume the verb keys; while typing
            // only close acts, and only from a key that never edits text.
            let mut pressed = Vec::new();
            input.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                let Some((verb, chord)) = keys.lookup(*key, *modifiers) else {
                    return true;
                };
                if acting {
                    pressed.push(verb);
                    return false;
                }
                if verb == verbs::Verb::Close && chord.passes_text_editing() && !modifiers.shift {
                    pressed.push(verb);
                }
                true
            });
            pressed
        });
        if let Some(id) = clicking
            && ctx.memory(|memory| memory.has_focus(id))
        {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
        for verb in pressed {
            if self.load_confirm.is_some() {
                self.last_source = verbs::VerbSource::Keyboard;
                self.load_confirm_verb(verb);
            } else {
                self.apply_verb(ctx, verb, verbs::VerbSource::Keyboard);
            }
        }
        for input in pad {
            let verbs::PadInput::Verb(verb) = input;
            if self.load_confirm.is_some() {
                self.last_source = verbs::VerbSource::Pad;
                self.load_confirm_verb(verb);
            } else {
                self.apply_verb(ctx, verb, verbs::VerbSource::Pad);
            }
        }
        // Native focus moves during the build, before this pass runs, so a
        // post-build consume cannot stop it. On frames where the tree acted,
        // surrender whatever native focus the same key grabbed: the ring
        // owns the screen. A frame that just requested focus keeps it.
        if self.nav_frame.acted
            && !self.nav_frame.requested
            && let Some(id) = ctx.memory(|memory| memory.focused())
        {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
        // A click that synced no registered node hands control to the pointer.
        if ctx.input(|input| input.pointer.any_click()) && self.focus.position_unchanged() {
            self.focus.clear();
            self.field_edit = None;
        }
    }

    /// Switch sidebar sections from a click or confirm, clearing transient UI.
    fn select_section(&mut self, section: Section) {
        if self.section != section {
            self.section = section;
            prefs::store_last_section(section.pref_key());
            self.invalidate_transient_ui();
        }
    }

    /// Record one native widget stop, in build order. Shared fields record
    /// themselves; page-inline widgets call this with their response. The
    /// tree adopts each stop into the card that holds it.
    fn note_content(&mut self, response: &egui::Response) {
        self.content_focus.push((response.id, response.rect));
    }

    /// Whether the draft model enables gamepad input.
    pub(crate) fn gamepad_enabled(&self) -> bool {
        get_path(&self.model, "gamepad.enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Whether the saved config enables gamepad input.
    pub(crate) fn saved_gamepad_enabled(&self) -> bool {
        get_path(&self.loaded, "gamepad.enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Whether saved config allows controller popup verbs to navigate the studio.
    pub(crate) fn studio_navigation_enabled(&self) -> bool {
        get_path(&self.loaded, "gamepad.studio_navigation")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }

    /// Drive the D9 fallback pad once per frame. The daemon owns pads while
    /// it answers; the controller below only opens one once the input state
    /// names the daemon down past the reconnect grace (~1.5 s), the same
    /// signal the banner shows.
    fn poll_takeover(&mut self, ctx: &egui::Context) -> Vec<TakeoverRole> {
        // Journeys run with no daemon; the fallback would grab the real pad.
        if cfg!(test) {
            return Vec::new();
        }
        let focused = ctx.input(|input| input.viewport().focused).unwrap_or(true);
        let nav_enabled = self.saved_gamepad_enabled() && self.studio_navigation_enabled();
        let daemon_live = self
            .live
            .lock()
            .map(|live| live.studio_input_state() != StudioInputState::DaemonDown)
            .unwrap_or(true);
        if (!nav_enabled || daemon_live) && !self.takeover.is_active() {
            return Vec::new();
        }
        let configured: Vec<String> = get_path(&self.loaded, "gamepad.devices")
            .and_then(Value::as_array)
            .map(|devices| {
                devices
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let preset = get_path(&self.loaded, "gamepad.preset")
            .and_then(|value| serde_json::from_value::<GamepadPreset>(value.clone()).ok())
            .unwrap_or_default();
        self.takeover
            .tick_with_ctx(focused, daemon_live, &configured, preset, Some(ctx.clone()))
    }
}

impl eframe::App for StudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // One layout at the authored width: scale it with the window, and
        // keep Ctrl+plus/minus as a multiplier on top of that scale.
        if !self.peripherals_recording()
            && let Some(key) = layout_scale::zoom_key(ctx)
        {
            self.user_zoom = layout_scale::apply_zoom_key(self.user_zoom, key);
            prefs::store_user_zoom(self.user_zoom);
        }
        self.fit_zoom = Some(layout_scale::apply(ctx, self.user_zoom, self.fit_zoom));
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
        // An egui popup that Esc closes during the build must not also make
        // close open the main menu.
        let popup_before = egui::Popup::is_any_open(ctx);
        // Pad verbs replayed as keys reach the focused widget as it builds.
        if !self.native_replay.is_empty() {
            let replay = std::mem::take(&mut self.native_replay);
            ctx.input_mut(|input| input.events.extend(replay.iter().cloned()));
            self.replayed = replay;
        }
        self.keep_osk_focus(ctx);
        self.focus.begin();
        focus::begin_marks(ctx);
        self.focus.set_content_root(self.content_root_id());
        self.repaint_ctx = Some(ctx.clone());
        self.poll_save();
        self.poll_restart();
        self.poll_validate();
        let pointer_down = ctx.input(|input| input.pointer.any_down());
        let (focused_model_text, focused_local_text) = self.focused_text_kind(ctx);
        if focused_model_text != self.last_focused_model_text {
            self.commit_pending_history();
            self.last_focused_model_text = focused_model_text;
        }
        // Capture command-handler and harness edits before derived state is read,
        // without splitting an ongoing drag or focused text-edit gesture.
        self.sync_model_changes(
            pointer_down || focused_model_text.is_some() || self.field_edit.is_some(),
        );
        let (undo, redo, save) = if self.has_modal_overlay() || self.peripherals_recording() {
            (false, false, false)
        } else {
            ctx.input_mut(|input| {
                let redo = !focused_local_text
                    && (input.consume_key(Modifiers::CTRL, Key::Y)
                        || input.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Z));
                let undo = !focused_local_text && input.consume_key(Modifiers::CTRL, Key::Z);
                let save = input.consume_key(Modifiers::CTRL, Key::S);
                (undo, redo, save)
            })
        };
        if redo {
            self.redo();
            if let Some(id) = focused_model_text {
                reset_focused_text_edit(ctx, id);
            }
        } else if undo {
            self.undo();
            if let Some(id) = focused_model_text {
                reset_focused_text_edit(ctx, id);
            }
        } else if save && self.can_save() && self.save(true) {
            self.hot_save_pending = false;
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
        let page_len = self.content_focus.len();
        self.content_focus.extend(chrome);
        self.main_menu(ctx);
        self.load_confirm_dialog(ctx);
        self.osk_window(ctx);
        self.colour_window(ctx);
        self.register_tree(ctx, page_len);
        self.focus.end();
        self.paint_chrome_ring(ctx);
        let mut pad = self.take_pad_verbs(ctx);
        pad.extend(
            self.poll_takeover(ctx)
                .into_iter()
                .map(verbs::PadInput::from),
        );
        if !self.peripherals.take_nav_suppressed() {
            self.handle_nav_keys(ctx, native_before, popup_before, pad);
        }
        let collapsed = ctx
            .data(|data| data.get_temp::<BTreeMap<String, bool>>(widgets::collapse_state_id()))
            .unwrap_or_default();
        if collapsed != self.collapsed {
            self.collapsed = collapsed;
            prefs::store_collapsed(&self.collapsed);
        }
        let (focused_model_text_after, _) = self.focused_text_kind(ctx);
        if focused_model_text_after != self.last_focused_model_text {
            self.commit_pending_history();
            self.last_focused_model_text = focused_model_text_after;
        }
        let pointer_down_after = ctx.input(|input| input.pointer.any_down());
        self.sync_model_changes(
            pointer_down_after || focused_model_text_after.is_some() || self.field_edit.is_some(),
        );
        if self.hot_save && self.hot_save_pending && !self.is_busy() {
            let settle = self.hot_save_settle(focused_model_text_after.is_some());
            let now = Instant::now();
            if hot_save_ready_after(
                self.hot_save_pending,
                self.last_edit_at,
                pointer_down_after,
                now,
                settle,
            ) {
                if self.save(true) || !self.is_busy() {
                    self.hot_save_pending = false;
                }
            } else if !pointer_down_after && let Some(at) = self.last_edit_at {
                let elapsed = now.saturating_duration_since(at);
                if let Some(remaining) = settle.checked_sub(elapsed) {
                    ctx.request_repaint_after(remaining.max(Duration::from_millis(16)));
                }
            }
        }
        if let Some(status) = &self.instance_status {
            status.report_frame(self.dirty() || self.flydigi.dirty(), ctx);
        }
        // Live frames wake egui from the stream thread as they arrive.
        // This slow tick only ages the "last frame" readout and covers the
        // popup/keyboard views, which have no pushed feed of their own.
        if matches!(
            self.section,
            Section::Popup
                | Section::Bars
                | Section::Keyboard
                | Section::Controller
                | Section::FlyDigi
                | Section::Tartarus
        ) {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

fn configure(ctx: &egui::Context) {
    style::apply(ctx);
    // The fit zoom owns the UI zoom. egui's own Ctrl+plus/minus would
    // overwrite it at the end of the pass; the studio handles those keys.
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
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

/// Round a value to the physical pixel grid.
pub(crate) fn snap_to_pixel(painter: &egui::Painter, value: f32) -> f32 {
    let ppp = painter.pixels_per_point();
    (value * ppp).round() / ppp
}

pub(crate) fn snap_pos(painter: &egui::Painter, pos: Pos2) -> Pos2 {
    Pos2::new(snap_to_pixel(painter, pos.x), snap_to_pixel(painter, pos.y))
}

pub(crate) fn snap_pos_center(painter: &egui::Painter, pos: Pos2) -> Pos2 {
    let ppp = painter.pixels_per_point();
    Pos2::new(
        ((pos.x * ppp - 0.5).round() + 0.5) / ppp,
        ((pos.y * ppp - 0.5).round() + 0.5) / ppp,
    )
}

/// Round an icon extent to an even number of physical pixels so a shape
/// centred on a pixel centre has both edges on pixel centres. One-pixel
/// strokes then land on whole pixels instead of blurring across two.
pub(crate) fn snap_even_extent(painter: &egui::Painter, value: f32) -> f32 {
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
pub(crate) fn snap_stroke(painter: &egui::Painter, width: f32) -> f32 {
    let ppp = painter.pixels_per_point();
    (width * ppp).round().max(1.0) / ppp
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

fn style_color(value: &str) -> Color32 {
    match niri_xmb::draw::StyleColor::parse(value) {
        Ok(color) => {
            let [r, g, b, a] = color.to_rgba8();
            Color32::from_rgba_unmultiplied(r, g, b, a)
        }
        Err(_) => Color32::TRANSPARENT,
    }
}

/// Serialise a picked colour back to the daemon's `#AARRGGBB` hex syntax
/// (alpha first), matching `StyleColor`'s display format. Un-premultiplies
/// first: `Color32` stores premultiplied channels, so writing the raw values
/// would darken every translucent colour on each picker edit.
fn color_to_hex(color: Color32) -> String {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    niri_xmb::draw::StyleColor::from_rgba8(r, g, b, a).to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShortcutCommand {
    List,
    Export,
    Coverage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShortcutFormat {
    Human,
    Json,
    Tsv,
}

#[derive(Debug, PartialEq)]
struct ShortcutArgs {
    command: ShortcutCommand,
    format: Option<ShortcutFormat>,
    query: String,
    owner: Option<String>,
    context: Option<shortcuts::ScopeCategory>,
    conflicts_only: bool,
}

fn main() -> Result<()> {
    if env::args().any(|arg| arg == "--print-strings") {
        print!("{}", i18n::en_template_json());
        return Ok(());
    }
    if env::args().nth(1).as_deref() == Some("--shortcuts") {
        return run_shortcuts(env::args().skip(2));
    }
    let (config, niri_xmb) = parse_args()?;
    // Single instance: focus a responsive studio that holds unsaved edits;
    // otherwise take over so duplicate windows and orphaned subscribe streams
    // cannot accumulate. The guard holds the flock and probe socket until exit.
    let instance = match single_instance::acquire_single_instance()? {
        single_instance::AcquireOutcome::Acquired(guard) => guard,
        single_instance::AcquireOutcome::FocusedExisting => return Ok(()),
    };
    let instance_status = instance.status_handle();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("niri-xmb-config-studio")
            .with_inner_size([1440.0, 920.0])
            .with_min_inner_size(layout_scale::MIN_WINDOW),
        ..Default::default()
    };
    eframe::run_native(
        "niri-xmb Config Studio",
        options,
        Box::new(move |cc| {
            Ok(Box::new(
                StudioApp::new(cc, config, niri_xmb).with_instance_status(instance_status),
            ))
        }),
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    drop(instance);
    Ok(())
}

fn parse_args() -> Result<(PathBuf, PathBuf)> {
    let mut config = niri_xmb::paths::default_config_path();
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
                     niri-xmb-config-studio --shortcuts [list|export|coverage] [options]\n\
                     Native TOML editor. Validation and save use the niri-xmb binary.\n\
                     --print-strings prints the English display-text template (locales/en.json) and exits.\n\
                     --shortcuts is a read-only inventory query/export; see --shortcuts --help."
                );
                std::process::exit(0);
            }
            other => anyhow::bail!("unknown argument {other:?}"),
        }
    }
    Ok((expand_home(&config), expand_home(&niri_xmb)))
}

/// Read-only shortcut query/export. Every invocation performs a fresh
/// discovery; no daemon, hook or persistent process is started.
fn run_shortcuts(args: impl Iterator<Item = String>) -> Result<()> {
    let args = parse_shortcut_args(args)?;
    let inventory = shortcuts::Inventory::load_default();
    let filter = shortcuts::InventoryFilter {
        query: &args.query,
        owner: args.owner.as_deref(),
        context: args.context,
        conflicts_only: args.conflicts_only,
    };
    let selected = inventory.filtered(&filter);
    let format = args.format.unwrap_or(match args.command {
        ShortcutCommand::Export => ShortcutFormat::Json,
        _ => ShortcutFormat::Human,
    });
    match (args.command, format) {
        (ShortcutCommand::Coverage, ShortcutFormat::Json) => {
            print!("{}", inventory.export_json_for(&selected));
        }
        (ShortcutCommand::Coverage, _) => print!("{}", inventory.coverage_lines()),
        (ShortcutCommand::Export, ShortcutFormat::Json) => {
            print!("{}", inventory.export_json_for(&selected));
        }
        (ShortcutCommand::Export, ShortcutFormat::Tsv) => {
            print!("{}", inventory.export_tsv_for(&selected));
        }
        (ShortcutCommand::Export, ShortcutFormat::Human) => {
            print!("{}", inventory.human_list(&selected));
        }
        (ShortcutCommand::List, ShortcutFormat::Json) => {
            print!("{}", inventory.export_json_for(&selected));
        }
        (ShortcutCommand::List, ShortcutFormat::Tsv) => {
            print!("{}", inventory.export_tsv_for(&selected));
        }
        (ShortcutCommand::List, ShortcutFormat::Human) => {
            print!("{}", inventory.human_list(&selected));
        }
    }
    Ok(())
}

/// One pending change: the key (parent path dim, key name bold) over
/// `old -> new`.
pub(crate) fn change_row(ui: &mut Ui, row: &changes::ChangeRow) {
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
        let (rect, _) = ui.allocate_exact_size(egui::Vec2::new(14.0, 12.0), Sense::hover());
        let (left, right, mid) = (
            rect.left_center() + egui::Vec2::X,
            rect.right_center() - egui::Vec2::X,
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

fn parse_shortcut_args(args: impl Iterator<Item = String>) -> Result<ShortcutArgs> {
    let mut parsed = ShortcutArgs {
        command: ShortcutCommand::List,
        format: None,
        query: String::new(),
        owner: None,
        context: None,
        conflicts_only: false,
    };
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "list" => parsed.command = ShortcutCommand::List,
            "export" => parsed.command = ShortcutCommand::Export,
            "coverage" => parsed.command = ShortcutCommand::Coverage,
            "--owner" => parsed.owner = Some(args.next().context("--owner needs a value")?),
            "--query" => parsed.query = args.next().context("--query needs a value")?,
            "--context" => {
                let value = args.next().context("--context needs a value")?;
                parsed.context = Some(match value.to_ascii_lowercase().as_str() {
                    "global" => shortcuts::ScopeCategory::Global,
                    "mode" => shortcuts::ScopeCategory::Mode,
                    "unknown" => shortcuts::ScopeCategory::Unknown,
                    other => anyhow::bail!("unknown context {other:?}"),
                });
            }
            "--format" => {
                let value = args.next().context("--format needs a value")?;
                parsed.format = Some(match value.to_ascii_lowercase().as_str() {
                    "human" => ShortcutFormat::Human,
                    "json" => ShortcutFormat::Json,
                    "tsv" => ShortcutFormat::Tsv,
                    other => anyhow::bail!("unknown format {other:?}"),
                });
            }
            "--conflicts" => parsed.conflicts_only = true,
            "-h" | "--help" => {
                println!(
                    "usage: niri-xmb-config-studio --shortcuts [list|export|coverage] [options]\n\
                     --owner NAME      only one owner\n\
                     --context KIND    global | app | mode | unknown\n\
                     --query TEXT      chord, action, owner, context, or source\n\
                     --conflicts       only active conflict groups\n\
                     --format KIND     human | json | tsv (export defaults to json)\n\
                     Each run reloads every readable source and prints to stdout."
                );
                std::process::exit(0);
            }
            other => anyhow::bail!("unknown --shortcuts argument {other:?}"),
        }
    }
    if parsed.command == ShortcutCommand::Coverage && parsed.format == Some(ShortcutFormat::Tsv) {
        anyhow::bail!("coverage has no tsv format");
    }
    Ok(parsed)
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
            ["Placements", "Behavior", "Theme", "Inputs"]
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
        assert_eq!(style_color("#aééa"), Color32::TRANSPARENT);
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
