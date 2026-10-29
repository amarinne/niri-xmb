mod cli;
mod drop_plan;
mod drop_transaction;
mod focus;
mod gamepad;
mod ipc;
mod mirror;
mod niri;
mod panel;
mod selection;
mod subscribe;
mod wayland;

use anyhow::{Context, Result};
use config::{
    BarConfig, Config, GamepadAction, GamepadMode, NaviAction, NavigationMode, PopupOutputs,
    PopupPosition, PopupSurfaceMode,
};
use crossbeam_channel::unbounded;
use drop_plan::{DropPoint, DropPolicy, DropRequest, DropTarget, plan_drop};
use drop_transaction::DropTransactionState;
use focus::{FOCUS_SETTLE, FocusVerdict, FocusWatcher};
use gamepad::{GamepadEvent, GamepadStatus, KeyboardEmitter};
use ipc::{ControlCommand, ControlRequest};
use model::Snapshot;
use niri::{NiriCommand, NiriHealth, NiriRequest, spawn as spawn_niri};
use niri_ipc::socket::Socket;
use niri_ipc::{Request, Response};
use niri_xmb::{config, model, render};
use panel::PanelState;
use render::{DragVisual, HitTarget, Renderer};
use selection::{
    Selection, move_output as move_output_selection, move_within as move_selection,
    normalize as normalize_selection, reset as reset_selection, selected_window,
    selected_workspace, visual as selection_visual, wrap_index,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wayland::{
    PopupInput, ScrollAxis, ScrollTarget, SurfaceInfo, SurfaceKind, SurfaceManager, UiEvent,
    UiEventKind, WakePipe,
};

/// How long after niri-xmb moves focus itself that the resulting snapshot is
/// treated as our own echo rather than as external navigation.
const SELF_FOCUS_GRACE: Duration = Duration::from_millis(400);

/// Keep a bar wheel burst on its queued workspace target while Niri catches
/// up. Without this, each high-resolution packet starts from an old snapshot
/// and can focus the wrong workspace.
const BAR_SCROLL_TARGET_GRACE: Duration = Duration::from_millis(500);

/// Adjacent high-resolution packets identify the free-spinning wheel. A
/// ratchet click arrives after this gap and must not be rate limited.
const FREE_SPIN_PACKET_GAP: Duration = Duration::from_millis(30);
const POPUP_MOVE_PRESS: u64 = u64::MAX;

/// Keep free-spin classification briefly after its last rapid packet.
const FREE_SPIN_IDLE: Duration = Duration::from_millis(140);

const BTN_LEFT: u32 = 272;
const KEY_ESCAPE: u32 = 0xff1b;
const KEY_RETURN: u32 = 0xff0d;
const KEY_LEFT: u32 = 0xff51;
const KEY_UP: u32 = 0xff52;
const KEY_RIGHT: u32 = 0xff53;
const KEY_DOWN: u32 = 0xff54;
const KEY_TAB: u32 = 0xff09;
const KEY_SHIFT_TAB: u32 = 0xfe20;

fn drag_threshold_reached(start_x: f64, start_y: f64, x: f64, y: f64, threshold: f64) -> bool {
    (x - start_x).hypot(y - start_y) >= threshold
}

fn main() -> Result<()> {
    cli::run()
}

/// Why the popup is currently on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PopupMode {
    #[default]
    Hidden,
    /// Opened by the user; takes input and stages a selection.
    Manual,
    /// Opened by itself to mirror Niri navigation; takes no input.
    Peek,
    /// A peek overlay the pointer has moved onto.
    ///
    /// Still a peek — no keyboard, no staged session — but it holds itself open
    /// under the pointer and highlights what is under it, so reaching for it and
    /// clicking is one continuous movement instead of a race against expiry.
    PeekArmed,
}

impl PopupMode {
    fn is_peek(self) -> bool {
        matches!(self, Self::Peek | Self::PeekArmed)
    }
}

/// Whether the border must show that XMB has an input path to the panel.
/// Passive peek can be visible but must keep the normal border.
fn panel_input_active(mode: PopupMode, peek_pointer_live: bool) -> bool {
    mode == PopupMode::Manual || (mode == PopupMode::PeekArmed && peek_pointer_live)
}

#[derive(Debug, Clone)]
struct PressState {
    window_id: u64,
    app_id: String,
    start_x: f64,
    start_y: f64,
    current_x: f64,
    current_y: f64,
    dragging: bool,
}

impl PressState {
    fn popup_move(&self) -> bool {
        self.window_id == POPUP_MOVE_PRESS
    }
}

/// Last workspace requested by wheel input on one output.
#[derive(Default)]
struct BarScrollState {
    target_workspace: Option<u64>,
    last_step_at: Option<Instant>,
    hovered_workspace: Option<u64>,
    last_packet_at: Option<Instant>,
    free_spin_until: Option<Instant>,
}

fn snapshot_json(snapshot: &Snapshot, output_filter: Option<&str>) -> String {
    let outputs = snapshot
        .outputs
        .values()
        .filter(|output| output_filter.is_none_or(|name| output.name == name))
        .map(|output| {
            let workspaces = output
                .workspaces
                .iter()
                .map(|workspace| {
                    let windows = workspace
                        .columns
                        .iter()
                        .flat_map(|(column, rows)| {
                            rows.iter().map(move |(row, window)| {
                                serde_json::json!({
                                    "id": window.id,
                                    "workspace_id": window.workspace_id,
                                    "app_id": window.app_id,
                                    "title": window.title,
                                    "focused": window.focused,
                                    "urgent": window.urgent,
                                    "floating": false,
                                    "column": column,
                                    "row": row,
                                    "tile_width": window.tile_width,
                                    "tile_height": window.tile_height,
                                    "x": window.x,
                                    "y": window.y,
                                })
                            })
                        })
                        .chain(workspace.floating.iter().map(|window| {
                            serde_json::json!({
                                "id": window.id,
                                "workspace_id": window.workspace_id,
                                "app_id": window.app_id,
                                "title": window.title,
                                "focused": window.focused,
                                "urgent": window.urgent,
                                "floating": true,
                                "column": null,
                                "row": null,
                                "tile_width": window.tile_width,
                                "tile_height": window.tile_height,
                                "x": window.x,
                                "y": window.y,
                            })
                        }))
                        .collect::<Vec<_>>();
                    serde_json::json!({
                        "id": workspace.id,
                        "index": workspace.index,
                        "name": workspace.name,
                        "label": workspace.label(),
                        "active": workspace.active,
                        "focused": workspace.focused,
                        "urgent": workspace.urgent,
                        "active_window": workspace.active_window,
                        "windows": windows,
                    })
                })
                .collect::<Vec<_>>();
            serde_json::json!({
                "name": output.name,
                "x": output.x,
                "y": output.y,
                "width": output.width,
                "height": output.height,
                "workspaces": workspaces,
            })
        })
        .collect::<Vec<_>>();

    serde_json::json!({
        "generation": snapshot.generation,
        "content_revision": snapshot.content_revision,
        "focused_window": snapshot.focused_window,
        "outputs": outputs,
    })
    .to_string()
}

fn snapshot_response(snapshot: &Snapshot, output_filter: Option<&str>) -> String {
    if output_filter.is_some_and(|name| !snapshot.outputs.contains_key(name)) {
        return "error: unknown output\n".into();
    }
    snapshot_json(snapshot, output_filter) + "\n"
}

fn popup_mode_name(mode: PopupMode) -> &'static str {
    match mode {
        PopupMode::Hidden => "hidden",
        PopupMode::Manual => "manual",
        PopupMode::Peek => "peek",
        PopupMode::PeekArmed => "peek_armed",
    }
}

/// Match configured bars against the connected outputs.
///
/// An empty `[[bars]]` list means "one bar per connected output", which is
/// what a fresh install should get. A non-empty list is filtered down to
/// connectors that actually exist; if that drops every bar the daemon would
/// otherwise start silently bar-less, so name both sides loudly instead.
fn resolve_bars(config: &mut Config, output_names: &[String]) {
    if config.bars_enabled && config.bars.is_empty() {
        config.bars = output_names
            .iter()
            .map(|output| BarConfig {
                output: output.clone(),
                ..BarConfig::default()
            })
            .collect();
        return;
    }

    let configured: Vec<String> = config.bars.iter().map(|bar| bar.output.clone()).collect();
    config.bars.retain(|bar| {
        if output_names.contains(&bar.output) {
            true
        } else {
            tracing::warn!(output = %bar.output, "configured bar output is not connected");
            false
        }
    });

    if config.bars_enabled && config.bars.is_empty() && !configured.is_empty() {
        tracing::error!(
            configured = %configured.join(", "),
            connected = %output_names.join(", "),
            "no configured bar output is connected; starting without any bar"
        );
    }
}

/// Mirror the newest snapshot and keep the latest frame for stream subscribers.
///
/// The hub retains the frame even when nobody is listening yet. A subscriber
/// that connects between publishes must receive the last known state right
/// after hello; gating this call on `subscriber_count` left every new
/// subscriber waiting for the next Niri change.
fn publish_snapshot(
    snapshot: &Snapshot,
    subscriptions: &subscribe::SubscriptionHub,
    mirror: Option<&mirror::SnapshotMirror>,
) {
    let body = snapshot_json(snapshot, None);
    if let Some(mirror) = mirror {
        mirror.write(&body);
    }
    subscriptions.publish(snapshot.generation, &body);
}

/// The soonest of everything the loop is waiting for.
///
/// Six hand-written `min` calls used to do this, so a new deadline that
/// forgot to add a seventh produced not a crash but a silent 250 ms
/// latency bug. Register them all here instead.
struct Deadlines {
    wait: Duration,
    now: Instant,
}

impl Deadlines {
    fn new(idle: Duration, now: Instant) -> Self {
        Self { wait: idle, now }
    }

    /// Wait no longer than until `deadline`.
    fn at(&mut self, deadline: Instant) {
        self.wait = self.wait.min(deadline.saturating_duration_since(self.now));
    }

    /// Wait no longer than `total` measured from `since`.
    fn after(&mut self, since: Instant, total: Duration) {
        self.wait = self
            .wait
            .min(total.saturating_sub(self.now.saturating_duration_since(since)));
    }

    fn wait(self) -> Duration {
        self.wait
    }
}

fn run_daemon(config_path: PathBuf) -> Result<()> {
    let mut config = Config::load(&config_path)?;
    let output_names = connected_outputs()?;
    if output_names.is_empty() {
        anyhow::bail!("Niri reported no connected outputs");
    }
    resolve_bars(&mut config, &output_names);

    let (snapshot_tx, snapshot_rx) = unbounded();
    let (niri_command_tx, niri_command_rx) = unbounded();
    let (cursor_restore_tx, cursor_restore_rx) = unbounded();
    let (niri_health_tx, niri_health_rx) = unbounded();
    let (niri_transaction_tx, niri_transaction_rx) = unbounded();
    let wake = WakePipe::new()?;
    spawn_niri(
        snapshot_tx,
        niri_command_rx,
        cursor_restore_tx,
        niri_health_tx,
        niri_transaction_tx,
        wake.handle(),
    );

    let (ui_tx, ui_rx) = unbounded();
    let surface_bars = if config.bars_enabled {
        config.bars.clone()
    } else {
        Vec::new()
    };
    let mut surfaces = SurfaceManager::new(&surface_bars, &output_names, ui_tx)
        .context("failed to initialize layer-shell surfaces")?;
    let mut renderer = Renderer::new();
    // The hub must exist before the gamepad service starts so its reader
    // threads can push live frames to subscribers from the first event.
    let subscriptions = std::sync::Arc::new(subscribe::SubscriptionHub::new());
    let gamepad = gamepad::GamepadService::start(
        &config.gamepad,
        wake.handle(),
        Some(Arc::clone(&subscriptions)),
    );
    let mut keyboard_emitter = match KeyboardEmitter::new(&config.gamepad) {
        Ok(emitter) => emitter,
        Err(error) => {
            tracing::warn!(%error, "gamepad keyboard bindings unavailable");
            None
        }
    };
    if gamepad.is_none() {
        // No readers will ever notify; subscribers still deserve one
        // (disabled/empty) gamepad frame instead of silence.
        subscriptions.publish_gamepad(&gamepad::gamepad_status_json(None).to_string());
    }

    let (control_tx, control_rx) = unbounded::<ControlRequest>();
    // Dropped with the daemon, which removes the file.
    let mirror = mirror::SnapshotMirror::new();
    let _control_server =
        ipc::serve_with_subscriptions(control_tx, wake.handle(), Arc::clone(&subscriptions))?;

    let mut state = DaemonState::new(wait_for_snapshot(&snapshot_rx).unwrap_or_default());
    publish_snapshot(&state.snapshot, &subscriptions, mirror.as_ref());

    let mut wait_timeout = Duration::ZERO;
    tracing::info!(
        config = %config_path.display(),
        background = %config.style.background,
        accent = %config.style.accent,
        "niri-xmb daemon started"
    );
    while state.running {
        surfaces.dispatch(&wake, wait_timeout)?;
        state.dirty |= surfaces.needs_redraw();

        while let Ok((x, y)) = cursor_restore_rx.try_recv() {
            if !surfaces.restore_pointer(x, y) {
                tracing::warn!("cursor restore requested but virtual-pointer is unavailable");
            }
        }

        while let Ok(update) = niri_health_rx.try_recv() {
            state.niri_health.apply(update);
        }

        while let Ok(next) = snapshot_rx.try_recv() {
            state.sync_snapshot(
                next,
                &config,
                &mut surfaces,
                &subscriptions,
                mirror.as_ref(),
            )?;
        }

        let now = Instant::now();
        while let Ok(result) = niri_transaction_rx.try_recv() {
            state.drop_transactions.record_action_result(result, now);
        }
        state.reconcile_drops();

        state.raise_peek(&config, &mut surfaces, &mut renderer, now)?;
        state.expire_peek(&mut surfaces)?;
        state.take_peek_pointer(&mut surfaces)?;

        while let Ok(request) = control_rx.try_recv() {
            state.handle_control(
                request,
                &mut surfaces,
                &mut renderer,
                &config,
                &niri_command_tx,
                ControlSources {
                    gamepad: gamepad.as_ref(),
                    subscriptions: &subscriptions,
                },
            )?;
        }

        while let Ok(event) = ui_rx.try_recv() {
            state.handle_ui_event(
                event,
                &mut surfaces,
                &mut renderer,
                &config,
                &niri_command_tx,
            )?;
        }

        if let Some(gamepad) = &gamepad {
            state.gamepad_mode = gamepad.mode();
            while let Some(event) = gamepad.try_recv() {
                state.handle_gamepad_event(
                    event,
                    &mut surfaces,
                    &mut renderer,
                    &config,
                    &niri_command_tx,
                    &mut keyboard_emitter,
                )?;
            }
        }

        state.finish_input_phase(&mut surfaces, &mut renderer, &config)?;
        let animating = state.draw(&mut surfaces, &mut renderer, &config)?;
        // Wayland frame callbacks and producer wakeups drive the loop. Timers
        // only provide deadlines for animation/focus/peek state and a safety
        // fallback; settled input does not burn CPU in a fixed sleep loop.
        wait_timeout = state.next_wait(&config, animating, Instant::now());
    }

    surfaces.hide_all_popups()
}

/// Everything the daemon loop carries from one iteration to the next.
///
/// The UI, gamepad and control handlers all read and write the same state, so
/// it travels as one value instead of a dozen arguments that had to be kept in
/// the same order at every call site. Surfaces, the renderer, the config and
/// the Niri command sender stay separate: they are collaborators, not state.
struct DaemonState {
    snapshot: Snapshot,
    niri_health: NiriHealth,
    drop_transactions: DropTransactionState,
    panel: PanelState,
    bar_scrolls: HashMap<String, BarScrollState>,
    selection: Selection,
    gamepad_pointer_buttons: HashSet<u16>,
    gamepad_mode: GamepadMode,
    popup_was_open: bool,
    /// Focus changes we caused ourselves must not bounce back as a peek.
    peek_suppressed_until: Instant,
    focus: FocusWatcher,
    dirty: bool,
    running: bool,
}

/// The live sources the status frame reports on, kept together so the control
/// handler does not grow a parameter per source.
struct ControlSources<'a> {
    gamepad: Option<&'a gamepad::GamepadService>,
    subscriptions: &'a subscribe::SubscriptionHub,
}

/// One drop request, as the pointer and control paths express it.
struct DropIntent {
    source_window_id: u64,
    target: DropTarget,
    allow_column_join: bool,
    preserved_focus: Option<u64>,
    restore_cursor: Option<(f64, f64)>,
}

impl DaemonState {
    fn new(snapshot: Snapshot) -> Self {
        Self {
            snapshot,
            niri_health: NiriHealth::default(),
            drop_transactions: DropTransactionState::default(),
            panel: PanelState::default(),
            bar_scrolls: HashMap::new(),
            selection: Selection::default(),
            gamepad_pointer_buttons: HashSet::new(),
            gamepad_mode: GamepadMode::default(),
            popup_was_open: false,
            peek_suppressed_until: Instant::now(),
            focus: FocusWatcher::default(),
            dirty: true,
            running: true,
        }
    }

    /// We just moved Niri's focus, so the event it sends back is our own echo.
    fn suppress_peek(&mut self) {
        self.peek_suppressed_until = Instant::now() + SELF_FOCUS_GRACE;
    }

    /// Apply a snapshot from Niri and keep the panel in sync with it.
    fn sync_snapshot(
        &mut self,
        next: Snapshot,
        config: &Config,
        surfaces: &mut SurfaceManager,
        subscriptions: &subscribe::SubscriptionHub,
        mirror: Option<&mirror::SnapshotMirror>,
    ) -> Result<()> {
        self.snapshot = next;
        publish_snapshot(&self.snapshot, subscriptions, mirror);
        normalize_selection(&mut self.selection, &self.snapshot);
        let now = Instant::now();
        let changed = self.focus.observe(&self.snapshot, now);
        if changed {
            if should_close_on_external_focus_change(
                config,
                self.panel.mode(),
                now,
                self.peek_suppressed_until,
            ) {
                surfaces.hide_all_popups()?;
                self.panel.close();
            }
            if Instant::now() >= self.peek_suppressed_until {
                // Whatever the popup is showing, it now shows where Niri
                // actually is. Peek and the interactive panel behave as one
                // thing here: an external move re-syncs both, so the panel
                // never sits on a stale workspace while Niri has moved on.
                self.selection.clear_session();
                reset_selection(&mut self.selection, &self.snapshot);
            }
        }
        self.dirty = true;
        Ok(())
    }

    /// Drop transactions whose confirmation will never arrive.
    fn reconcile_drops(&mut self) {
        self.drop_transactions.reconcile(
            &self.snapshot,
            self.niri_health.event_stream_connected,
            Instant::now(),
        );
    }

    /// Raise (or extend) the passive peek overlay after Niri focus moved.
    fn raise_peek(
        &mut self,
        config: &Config,
        surfaces: &mut SurfaceManager,
        renderer: &mut Renderer,
        now: Instant,
    ) -> Result<()> {
        if self.focus.settle(&self.snapshot, now) != Some(FocusVerdict::Navigated)
            || now < self.peek_suppressed_until
        {
            return Ok(());
        }
        let was_hidden = self.panel.mode() == PopupMode::Hidden;
        if was_hidden {
            renderer.clear_popup_offsets();
        }
        let pointer_live = self.panel.peek().pointer_live();
        let deadline = self.trigger_peek(surfaces, config, pointer_live)?;
        self.panel.peek_mut().set_deadline(deadline);
        if was_hidden && self.panel.mode() == PopupMode::Peek && config.peek.pointer_promote {
            self.panel
                .peek_mut()
                .arm_pointer(Instant::now() + Duration::from_millis(config.peek.arm_grace_ms));
        }
        self.dirty = true;
        Ok(())
    }

    /// Show the peek overlay for the current focus, if it should show at all.
    ///
    /// Returns the new expiry, or `None` when peek should not be showing. A
    /// manual popup always wins: peek never steals a session the user is
    /// driving.
    fn trigger_peek(
        &mut self,
        surfaces: &mut SurfaceManager,
        config: &Config,
        pointer_live: bool,
    ) -> Result<Option<Instant>> {
        if peek_should_skip(config, &self.snapshot, self.panel.mode())
            || Instant::now() < self.peek_suppressed_until
        {
            return Ok(None);
        }
        // Showing a surface costs a blocking Wayland roundtrip, so while
        // already peeking only re-show when focus actually moved to a
        // different monitor.
        let targets = popup_output_targets(&self.snapshot, config);
        let same_outputs = targets.len() == self.panel.outputs().len()
            && targets
                .iter()
                .all(|output| self.panel.outputs().contains(output));
        let armed = self.panel.mode() == PopupMode::PeekArmed;
        if self.panel.mode() == PopupMode::Hidden || !same_outputs {
            // An overlay that already claimed the panel rectangle keeps it
            // across the move. Re-showing it as passive would silently drop
            // the region, and nothing would hand it back until the overlay
            // hid and rose again.
            let input = if pointer_live {
                PopupInput::POINTER
            } else {
                PopupInput::NONE
            };
            let mode = self.panel.mode();
            show_popup(
                surfaces,
                &self.snapshot,
                config,
                self.panel.outputs_mut(),
                input,
                mode,
            )?;
            if !armed {
                self.panel.set_mode(PopupMode::Peek);
            }
        }
        reset_selection(&mut self.selection, &self.snapshot);
        if armed {
            // The pointer owns the countdown while it rests on the panel.
            return Ok(None);
        }
        Ok(Some(
            Instant::now() + Duration::from_millis(config.peek.duration_ms.max(1)),
        ))
    }

    /// Take the overlay off screen once its countdown is up, or the overview
    /// opens.
    fn expire_peek(&mut self, surfaces: &mut SurfaceManager) -> Result<()> {
        // Guarded on Peek: a manual session must never inherit this expiry.
        // The overview opening counts as an expiry, so an overlay already up
        // gets out of the way immediately.
        // An armed overlay has no deadline to reach: the pointer resting on it
        // holds it open. The overview still clears it either way.
        if self.panel.mode().is_peek()
            && (self.snapshot.overview_open
                || (self.panel.mode() == PopupMode::Peek
                    && peek_deadline_reached(
                        self.panel.peek().deadline(),
                        self.focus.pending_since(),
                        Instant::now(),
                    )))
        {
            surfaces.hide_all_popups()?;
            self.panel.close();
            self.dirty = true;
        }
        Ok(())
    }

    /// Hand the overlay to the pointer once the grace has passed. It keeps
    /// the panel rectangle only, and never the keyboard, so everything
    /// outside the panel — and every keybind — behaves as before.
    fn take_peek_pointer(&mut self, surfaces: &mut SurfaceManager) -> Result<()> {
        if let Some(at) = self.panel.peek().pointer_at()
            && self.panel.mode().is_peek()
            && Instant::now() >= at
        {
            self.panel.peek_mut().take_pointer();
            surfaces.set_popup_input(PopupInput::POINTER, false)?;
            self.dirty = true;
        }
        Ok(())
    }

    /// Answer one control-socket request.
    ///
    /// A drop returns before the reply is sent: its answer arrives through
    /// the transaction that `dispatch_drop` stages.
    fn handle_control(
        &mut self,
        request: ControlRequest,
        surfaces: &mut SurfaceManager,
        renderer: &mut Renderer,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
        sources: ControlSources<'_>,
    ) -> Result<()> {
        let response = match request.command {
            ControlCommand::Show => {
                self.show_manual_popup(surfaces, renderer, config)?;
                self.dirty = true;
                "ok\n".into()
            }
            ControlCommand::Hide => {
                self.hide(surfaces)?;
                self.dirty = true;
                "ok\n".into()
            }
            ControlCommand::Toggle => {
                // A peek overlay is promoted rather than dismissed: the
                // keybind means "let me drive this", not "hide it".
                if self.panel.mode() == PopupMode::Manual {
                    self.hide(surfaces)?;
                } else {
                    renderer.clear_popup_offsets();
                    let origin_focus = self.snapshot.focused_window;
                    show_popup(
                        surfaces,
                        &self.snapshot,
                        config,
                        self.panel.outputs_mut(),
                        PopupInput::FULL,
                        PopupMode::Manual,
                    )?;
                    self.panel.promote(origin_focus);
                    reset_selection(&mut self.selection, &self.snapshot);
                }
                self.dirty = true;
                "ok\n".into()
            }
            ControlCommand::Status => self.status_response(
                surfaces.cursor_restore_available(),
                sources.gamepad.map(|gamepad| gamepad.status()),
                sources.subscriptions.subscriber_count(),
            ),
            ControlCommand::Snapshot { output } => {
                snapshot_response(&self.snapshot, output.as_deref())
            }
            ControlCommand::FocusWindow { window_id } => self.focus_window(window_id, niri_tx),
            ControlCommand::FocusWorkspace { workspace_id } => {
                self.focus_workspace(workspace_id, niri_tx)
            }
            ControlCommand::CycleWorkspace { output, delta } => {
                self.cycle_workspace(&output, delta, config, niri_tx)
            }
            ControlCommand::CycleWindow { output, delta } => {
                self.cycle_window(&output, delta, config, niri_tx)
            }
            ControlCommand::Drop {
                source_window_id,
                target_workspace_id,
                target_window_id,
                fraction,
                cursor_x,
                cursor_y,
            } => {
                // The planner owns every rejection reason, so the target is
                // built unconditionally and an unknown workspace surfaces
                // as its own exact error instead of a generic refusal.
                let fraction = clamp_fraction(fraction);
                let target = match target_window_id {
                    Some(window_id) => DropTarget::Window {
                        workspace_id: target_workspace_id,
                        window_id,
                        fraction,
                        canvas_point: None,
                    },
                    None => DropTarget::Canvas {
                        workspace_id: target_workspace_id,
                        point: DropPoint {
                            x: fraction,
                            y: 0.5,
                        },
                    },
                };
                let allow_column_join = target_window_id.is_some()
                    && column_join_allowed(&self.snapshot, config, target_workspace_id);
                // A drop is answered by its transaction, not here: the reply
                // is staged until Niri confirms the move, the action fails, or
                // the confirmation times out. Rejections before a transaction
                // exists also go out through that channel.
                self.dispatch_drop(
                    config,
                    niri_tx,
                    DropIntent {
                        source_window_id,
                        target,
                        allow_column_join,
                        preserved_focus: None,
                        restore_cursor: if config.behavior.snap_cursor_after_drop {
                            None
                        } else {
                            cursor_x
                                .zip(cursor_y)
                                .filter(|(x, y)| x.is_finite() && y.is_finite())
                        },
                    },
                    Some(request.reply),
                );
                return Ok(());
            }
            // Subscribe connections never reach the daemon loop: the control
            // worker hands them straight to the hub.
            ControlCommand::Subscribe { .. } => {
                unreachable!("subscribe requests are handled by the control worker")
            }
            ControlCommand::Quit => {
                self.running = false;
                "ok\n".into()
            }
        };
        let _ = request.reply.send(response);
        Ok(())
    }

    fn focus_window(
        &mut self,
        window_id: u64,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> String {
        if self.snapshot.window(window_id).is_none() {
            return "error: unknown window\n".into();
        }
        // IPC focus commands come from external controls such as the Noctalia
        // taskbar. `send_focus` marks them as self-focus before the worker can
        // deliver the focus event back to us.
        self.send_focus(NiriCommand::FocusWindow(window_id), niri_tx)
    }

    fn focus_workspace(
        &mut self,
        workspace_id: u64,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> String {
        if self.snapshot.workspace(workspace_id).is_none() {
            return "error: unknown workspace\n".into();
        }
        self.send_focus(NiriCommand::FocusWorkspace(workspace_id), niri_tx)
    }

    /// Queue a focus move and treat the resulting event as our own echo.
    fn send_focus(
        &mut self,
        command: NiriCommand,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> String {
        self.suppress_peek();
        if niri_tx.send(command.into()).is_ok() {
            "ok\n".into()
        } else {
            "error: Niri command worker unavailable\n".into()
        }
    }

    fn cycle_workspace(
        &mut self,
        output: &str,
        delta: i32,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> String {
        let wrap = scroll_wrap_for(config, output);
        let target = self.snapshot.outputs.get(output).and_then(|model| {
            if model.workspaces.is_empty() {
                return None;
            }
            let current = model
                .workspaces
                .iter()
                .position(|workspace| workspace.active)
                .unwrap_or(0);
            let next = step_index(current, delta, model.workspaces.len(), wrap);
            Some(model.workspaces[next].id)
        });
        match target {
            Some(workspace_id) => {
                self.send_focus(NiriCommand::FocusWorkspace(workspace_id), niri_tx)
            }
            None => "error: unknown output or no workspaces\n".into(),
        }
    }

    fn cycle_window(
        &mut self,
        output: &str,
        delta: i32,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> String {
        let wrap = scroll_wrap_for(config, output);
        let target = self.snapshot.outputs.get(output).and_then(|model| {
            let workspace = model
                .workspaces
                .iter()
                .find(|workspace| workspace.active)
                .or_else(|| model.workspaces.first())?;
            let windows: Vec<u64> = workspace.windows().map(|window| window.id).collect();
            if windows.is_empty() {
                return None;
            }
            let current = windows
                .iter()
                .position(|id| Some(*id) == self.snapshot.focused_window)
                .or_else(|| {
                    windows
                        .iter()
                        .position(|id| Some(*id) == workspace.active_window)
                })
                .unwrap_or(0);
            let next = step_index(current, delta, windows.len(), wrap);
            Some(windows[next])
        });
        match target {
            Some(window_id) => self.send_focus(NiriCommand::FocusWindow(window_id), niri_tx),
            None => "error: unknown output or no windows\n".into(),
        }
    }

    /// Plan a drop and stage its reply on the transaction.
    fn dispatch_drop(
        &mut self,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
        intent: DropIntent,
        reply: Option<crossbeam_channel::Sender<String>>,
    ) -> bool {
        let DropIntent {
            source_window_id,
            target,
            allow_column_join,
            preserved_focus,
            restore_cursor,
        } = intent;
        tracing::info!(
            source = source_window_id,
            target = %target.describe(),
            generation = self.snapshot.generation,
            panel = %popup_mode_name(self.panel.mode()),
            panel_visible = self.panel.is_open(),
            "drop requested"
        );
        let request = DropRequest {
            source_window_id,
            target,
            policy: DropPolicy {
                allow_column_join,
                empty_drop_floats: config.behavior.empty_drop_floats,
                floating_drop_tiles: config.behavior.floating_drop_tiles,
                focus_after_drop: config.behavior.focus_after_drop,
            },
            preserved_focus,
            restore_cursor,
        };
        let outcome = match plan_drop(&self.snapshot, request) {
            Ok(plan) => {
                // The full plan is a trace-level structure dump; ids and
                // columns only, never titles.
                tracing::debug!(
                    plan = ?plan,
                    postcondition = %plan.confirmation.describe(),
                    "drop plan built"
                );
                self.drop_transactions
                    .submit(plan, &self.snapshot, reply.clone(), niri_tx)
                    .map_err(|error| {
                        tracing::warn!(%error, "drop transaction rejected");
                        format!("error: {error}\n")
                    })
            }
            Err(error) => {
                tracing::info!(source = source_window_id, reason = %error, "drop rejected");
                Err(format!("error: drop rejected: {error}\n"))
            }
        };
        // A reply staged for the transaction outcome must still arrive when the
        // drop never became a transaction.
        if let Some(reply) = reply
            && let Err(response) = &outcome
        {
            let _ = reply.send(response.clone());
        }
        outcome.is_ok()
    }

    /// Handle one UI event, including what a pointer event means to a live
    /// peek overlay.
    fn handle_ui_event(
        &mut self,
        event: UiEvent,
        surfaces: &mut SurfaceManager,
        renderer: &mut Renderer,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> Result<()> {
        // A peek overlay decides what a pointer event means to it before
        // the event is handled as panel input, so the click that promotes
        // it is also the click that acts.
        if self.panel.mode().is_peek() {
            match classify_peek_pointer(&event) {
                PeekPointer::Promote => {
                    if self.panel.mode() == PopupMode::PeekArmed
                        && config.peek.move_popup
                        && matches!(event.kind, SurfaceKind::Popup)
                        && renderer.panel_grab_hit(
                            event.surface_id,
                            event.x,
                            event.y,
                            config.behavior.popup_grab_region,
                        )
                    {
                        // An armed peek with movement enabled keeps a
                        // border press local: it moves instead of
                        // promoting into a focus-owning session. Passive
                        // peek still promotes when it is configured to
                        // accept the pointer.
                    } else {
                        let capture =
                            popup_capture_outside(config, PopupMode::Manual, PopupInput::FULL);
                        surfaces.set_popup_input(PopupInput::FULL, capture)?;
                        self.panel.promote(self.snapshot.focused_window);
                        reset_selection(&mut self.selection, &self.snapshot);
                        self.dirty = true;
                    }
                }
                PeekPointer::Arm => {
                    if self.panel.mode() != PopupMode::PeekArmed {
                        self.dirty = true;
                    }
                    self.panel.arm();
                }
                PeekPointer::Disarm => {
                    if self.panel.mode() == PopupMode::PeekArmed {
                        self.panel.disarm(
                            Instant::now() + Duration::from_millis(config.peek.demote_ms.max(1)),
                        );
                        self.dirty = true;
                    }
                }
                PeekPointer::Ignore => {}
            }
            // The pointer region going live produces an enter, and a
            // cursor-positioned panel re-anchors itself on one. An overlay
            // that jumped out from under the hand reaching for it would
            // undo the whole point, so peek ignores enter entirely.
            if self.panel.mode().is_peek()
                && matches!(event.kind, SurfaceKind::Popup)
                && matches!(event.event, UiEventKind::Enter)
            {
                return Ok(());
            }
        }
        let popup_origin_focus = self.panel.origin_focus();
        let dirty = self.handle_panel_event(
            event,
            surfaces,
            renderer,
            config,
            niri_tx,
            popup_origin_focus,
        )?;
        self.dirty |= dirty;
        Ok(())
    }

    /// Turn one UI event into panel, renderer and Niri actions.
    fn handle_panel_event(
        &mut self,
        event: UiEvent,
        surfaces: &mut SurfaceManager,
        renderer: &mut Renderer,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
        popup_origin_focus: Option<u64>,
    ) -> Result<bool> {
        if matches!(event.kind, SurfaceKind::Popup)
            && config.popup.position == PopupPosition::Cursor
            && matches!(event.event, UiEventKind::Enter)
        {
            renderer.set_popup_cursor_origin(&event.output, event.x, event.y);
            return Ok(true);
        }

        match event.event {
            UiEventKind::Press { button } if button == BTN_LEFT => {
                let target = renderer
                    .hit_test(event.surface_id, event.x, event.y)
                    .cloned();
                if let Some(target) = target {
                    match target {
                        HitTarget::Window { window_id, .. } => {
                            if let Some(window) = self.snapshot.window(window_id) {
                                self.panel.begin_press(PressState {
                                    window_id,
                                    app_id: window.app_id.clone(),
                                    start_x: event.global_x,
                                    start_y: event.global_y,
                                    current_x: event.global_x,
                                    current_y: event.global_y,
                                    dragging: false,
                                });
                            }
                        }
                        HitTarget::Workspace { workspace_id, .. } => {
                            let submitted = submit_niri_command(
                                niri_tx,
                                NiriCommand::FocusWorkspace(workspace_id),
                            );
                            if submitted {
                                self.suppress_peek();
                            }
                            if submitted
                                && matches!(event.kind, SurfaceKind::Popup)
                                && config.behavior.close_on_workspace_click
                            {
                                surfaces.hide_all_popups()?;
                                self.panel.outputs_mut().clear();
                            }
                        }
                        HitTarget::Canvas { .. } => {}
                        HitTarget::Panel => {
                            let can_move = self.panel.mode() == PopupMode::Manual
                                && config.behavior.move_popup
                                || self.panel.mode() == PopupMode::PeekArmed
                                    && config.peek.move_popup;
                            if can_move
                                && matches!(event.kind, SurfaceKind::Popup)
                                && renderer.panel_grab_hit(
                                    event.surface_id,
                                    event.x,
                                    event.y,
                                    config.behavior.popup_grab_region,
                                )
                            {
                                self.panel.begin_press(PressState {
                                    window_id: POPUP_MOVE_PRESS,
                                    app_id: event.output.clone(),
                                    start_x: event.global_x,
                                    start_y: event.global_y,
                                    current_x: event.global_x,
                                    current_y: event.global_y,
                                    dragging: false,
                                });
                            }
                        }
                    }
                } else if matches!(event.kind, SurfaceKind::Popup)
                    && should_close_manual_outside(
                        config,
                        self.panel.mode(),
                        self.panel.is_pressed(),
                    )
                {
                    surfaces.hide_all_popups()?;
                    self.panel.outputs_mut().clear();
                    if should_replay_outside_click(config) {
                        surfaces.replay_pointer_click(event.global_x, event.global_y, button);
                    }
                }
                Ok(true)
            }
            UiEventKind::Motion => {
                if let Some(press) = self.panel.press_mut() {
                    let previous_x = press.current_x;
                    let previous_y = press.current_y;
                    press.current_x = event.global_x;
                    press.current_y = event.global_y;
                    let was_dragging = press.dragging;
                    let dx = press.current_x - press.start_x;
                    let dy = press.current_y - press.start_y;
                    if drag_threshold_reached(
                        press.start_x,
                        press.start_y,
                        press.current_x,
                        press.current_y,
                        config.behavior.drag_threshold,
                    ) {
                        press.dragging = true;
                    }
                    if press.dragging && press.popup_move() {
                        let moved_x = if was_dragging {
                            event.global_x - previous_x
                        } else {
                            dx
                        };
                        let moved_y = if was_dragging {
                            event.global_y - previous_y
                        } else {
                            dy
                        };
                        renderer.move_popup(&press.app_id, moved_x, moved_y);
                    }
                    return Ok(true);
                }
                Ok(renderer.update_hover(event.surface_id, event.x, event.y))
            }
            UiEventKind::Enter => Ok(renderer.update_hover(event.surface_id, event.x, event.y)),
            UiEventKind::Leave => Ok(renderer.clear_hover(event.surface_id)),
            UiEventKind::Release { button } if button == BTN_LEFT => {
                let Some(released) = self.panel.take_press() else {
                    return Ok(false);
                };
                if released.popup_move() {
                    // Moving the panel is session state only and never
                    // dispatches a Niri focus or window action, even below the
                    // threshold.
                } else if released.dragging {
                    let surface_infos = surfaces.surfaces();
                    if let Some((_surface, target, local_x, local_y)) = renderer.hit_test_global(
                        &surface_infos,
                        released.current_x,
                        released.current_y,
                    ) {
                        let is_open = self.panel.is_open();
                        let (drop_target, allow_column_join) =
                            drop_target_from_hit(target, local_x, local_y, &self.snapshot, config);
                        let dropped = self.dispatch_drop(
                            config,
                            niri_tx,
                            DropIntent {
                                source_window_id: released.window_id,
                                target: drop_target,
                                allow_column_join,
                                preserved_focus: if !is_open { None } else { popup_origin_focus },
                                restore_cursor: if config.behavior.snap_cursor_after_drop {
                                    None
                                } else {
                                    Some((released.current_x, released.current_y))
                                },
                            },
                            None,
                        );
                        if dropped {
                            self.suppress_peek();
                        }
                        if dropped && config.behavior.close_on_drop && self.panel.is_open() {
                            surfaces.hide_all_popups()?;
                            self.panel.outputs_mut().clear();
                        }
                    }
                } else {
                    let submitted =
                        submit_niri_command(niri_tx, NiriCommand::FocusWindow(released.window_id));
                    if submitted {
                        self.suppress_peek();
                    }
                    if submitted
                        && matches!(event.kind, SurfaceKind::Popup)
                        && config.behavior.close_on_window_click
                    {
                        surfaces.hide_all_popups()?;
                        self.panel.outputs_mut().clear();
                    }
                }
                Ok(true)
            }
            UiEventKind::Key { keysym } if matches!(event.kind, SurfaceKind::Popup) => {
                self.handle_popup_keysym(keysym, surfaces, config, niri_tx)
            }
            UiEventKind::Scroll {
                axis,
                steps,
                target,
            } => {
                let surface_infos = surfaces.surfaces();
                let hovered = match target {
                    ScrollTarget::Hovered => surface_infos
                        .iter()
                        .find(|surface| surface.id == event.surface_id),
                    ScrollTarget::Focused => None,
                };
                let Some(wheel_target) = resolve_wheel_target(
                    hovered,
                    self.snapshot.focused_output(),
                    &surface_infos,
                    self.panel.is_open(),
                ) else {
                    return Ok(true);
                };
                match wheel_target {
                    WheelTarget::Bar {
                        index,
                        output,
                        surface_id,
                    } => {
                        if axis != ScrollAxis::Vertical {
                            return Ok(true);
                        }
                        if let Some(bar) = config.bars.get(index).filter(|bar| bar.scroll_to_switch)
                        {
                            let mut delta = steps;
                            if bar.scroll_reverse {
                                delta = -delta;
                            }
                            let hovered_workspace = surface_id
                                .and_then(|id| renderer.workspace_at(id, event.x, event.y));
                            let wrap = bar.scroll_wrap;
                            let repeat = Duration::from_millis(bar.scroll_repeat_ms);
                            if self.scroll_bar_workspace(
                                &output,
                                hovered_workspace,
                                delta,
                                wrap,
                                repeat,
                                niri_tx,
                            ) {
                                // Bar wheel input is routed through niri-xmb.
                                // It is a direct widget command, not external
                                // workspace navigation that should raise a
                                // passive peek.
                                self.suppress_peek();
                            }
                        }
                    }
                    WheelTarget::Popup { output } => {
                        // Keep the staged selection when the target panel is
                        // unchanged; only a panel/output transition starts from
                        // that output's live state.
                        self.selection.ensure_output(&output, &self.snapshot);
                        let (workspace_delta, window_delta) = scroll_deltas(axis, steps);
                        move_selection(
                            &mut self.selection,
                            &self.snapshot,
                            workspace_delta,
                            window_delta,
                        );
                        self.follow_selection(config, niri_tx);
                    }
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Step the bar's workspace target by one wheel notch.
    fn scroll_bar_workspace(
        &mut self,
        output_name: &str,
        hovered_workspace: Option<u64>,
        delta: i32,
        wrap: bool,
        repeat: Duration,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> bool {
        let now = Instant::now();
        let scroll = self.bar_scrolls.entry(output_name.to_string()).or_default();
        let Some(workspace_id) = queue_workspace_scroll(
            &self.snapshot,
            output_name,
            hovered_workspace,
            delta,
            wrap,
            repeat,
            scroll,
            now,
        ) else {
            return false;
        };
        niri_tx
            .send(NiriCommand::FocusWorkspace(workspace_id).into())
            .is_ok()
    }

    /// Map a popup key onto selection movement and Niri focus.
    fn handle_popup_keysym(
        &mut self,
        keysym: u32,
        surfaces: &mut SurfaceManager,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> Result<bool> {
        match keysym {
            KEY_ESCAPE => {
                if config.behavior.close_on_escape {
                    surfaces.hide_all_popups()?;
                    self.panel.outputs_mut().clear();
                }
            }
            KEY_LEFT => {
                move_selection(&mut self.selection, &self.snapshot, 0, -1);
                self.follow_selection(config, niri_tx);
            }
            KEY_RIGHT => {
                move_selection(&mut self.selection, &self.snapshot, 0, 1);
                self.follow_selection(config, niri_tx);
            }
            KEY_UP => {
                move_selection(&mut self.selection, &self.snapshot, -1, 0);
                self.follow_selection(config, niri_tx);
            }
            KEY_DOWN => {
                move_selection(&mut self.selection, &self.snapshot, 1, 0);
                self.follow_selection(config, niri_tx);
            }
            KEY_TAB => {
                move_output_selection(&mut self.selection, &self.snapshot, 1);
                self.follow_selection(config, niri_tx);
            }
            KEY_SHIFT_TAB => {
                move_output_selection(&mut self.selection, &self.snapshot, -1);
                self.follow_selection(config, niri_tx);
            }
            KEY_RETURN => {
                let (submitted, close) =
                    if let Some(window_id) = selected_window(&self.selection, &self.snapshot) {
                        (
                            submit_niri_command(niri_tx, NiriCommand::FocusWindow(window_id)),
                            config.behavior.close_on_window_click,
                        )
                    } else if let Some(workspace_id) =
                        selected_workspace(&self.selection, &self.snapshot)
                    {
                        (
                            submit_niri_command(niri_tx, NiriCommand::FocusWorkspace(workspace_id)),
                            config.behavior.close_on_workspace_click,
                        )
                    } else {
                        (false, false)
                    };
                if submitted {
                    // The queued move is resolved after successful submission.
                    // If the worker is unavailable, preserve the staged
                    // selection so the user can retry.
                    self.selection.clear_session();
                    self.suppress_peek();
                }
                if submitted && close {
                    surfaces.hide_all_popups()?;
                    self.panel.outputs_mut().clear();
                }
            }
            _ => {}
        }
        Ok(true)
    }

    /// Map a gamepad action onto the popup keyboard controls.
    fn handle_gamepad_action(
        &mut self,
        action: GamepadAction,
        renderer: &mut Renderer,
        surfaces: &mut SurfaceManager,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> Result<bool> {
        if action == GamepadAction::Open {
            if !gamepad_open_allowed(self.panel.mode()) {
                return Ok(false);
            }
            self.show_manual_popup(surfaces, renderer, config)?;
            return Ok(true);
        }
        if self.panel.mode() != PopupMode::Manual {
            return Ok(false);
        }
        let Some(keysym) = gamepad_keysym(action) else {
            return Ok(false);
        };
        self.handle_popup_keysym(keysym, surfaces, config, niri_tx)
    }

    fn handle_gamepad_event(
        &mut self,
        event: GamepadEvent,
        surfaces: &mut SurfaceManager,
        renderer: &mut Renderer,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
        keyboard_emitter: &mut Option<KeyboardEmitter>,
    ) -> Result<()> {
        match event {
            GamepadEvent::ModeChanged(next) => {
                if next == GamepadMode::Game {
                    self.release_pointer_buttons(surfaces);
                    if let Some(emitter) = keyboard_emitter.as_mut() {
                        let _ = emitter.release_all();
                    }
                }
                self.gamepad_mode = next;
                self.dirty = true;
            }
            GamepadEvent::Xmb(action) => {
                if self.gamepad_mode != GamepadMode::Navi {
                    return Ok(());
                }
                let dirty =
                    self.handle_gamepad_action(action, renderer, surfaces, config, niri_tx)?;
                self.dirty |= dirty;
            }
            GamepadEvent::Navi(action) => {
                if self.gamepad_mode != GamepadMode::Navi {
                    return Ok(());
                }
                match action {
                    NaviAction::XmbOpen => {
                        if self.panel.mode() == PopupMode::Manual {
                            return Ok(());
                        }
                        let dirty = self.handle_gamepad_action(
                            GamepadAction::Open,
                            renderer,
                            surfaces,
                            config,
                            niri_tx,
                        )?;
                        self.dirty |= dirty;
                    }
                    NaviAction::Niri(action) => {
                        if self.panel.mode() == PopupMode::Manual {
                            return Ok(());
                        }
                        if submit_niri_command(niri_tx, NiriCommand::Navi(action)) {
                            self.suppress_peek();
                        }
                    }
                    NaviAction::Scroll(direction) => {
                        if self.panel.mode() != PopupMode::Manual {
                            surfaces.pointer_scroll(f64::from(direction));
                        }
                    }
                    NaviAction::Pointer(_) | NaviAction::Move(..) | NaviAction::Key(_) => {}
                }
            }
            GamepadEvent::PointerMotion { dx, dy } => {
                if self.gamepad_mode == GamepadMode::Navi {
                    surfaces.pointer_motion(f64::from(dx), f64::from(dy));
                }
            }
            GamepadEvent::PointerButton { button, pressed } => {
                if self.gamepad_mode != GamepadMode::Navi {
                    return Ok(());
                }
                if self.panel.mode() == PopupMode::Manual {
                    if !pressed && self.gamepad_pointer_buttons.remove(&button) {
                        surfaces.pointer_button(u32::from(button), false);
                    }
                    return Ok(());
                }
                surfaces.pointer_button(u32::from(button), pressed);
                if pressed {
                    self.gamepad_pointer_buttons.insert(button);
                } else {
                    self.gamepad_pointer_buttons.remove(&button);
                }
            }
            GamepadEvent::PointerScroll { steps } => {
                if self.gamepad_mode == GamepadMode::Navi && self.panel.mode() != PopupMode::Manual
                {
                    surfaces.pointer_scroll(f64::from(steps));
                }
            }
            GamepadEvent::Keyboard { code, pressed } => {
                if self.gamepad_mode == GamepadMode::Navi
                    && let Some(emitter) = keyboard_emitter.as_mut()
                {
                    emitter.emit(code, pressed)?;
                }
            }
        }
        Ok(())
    }

    fn release_pointer_buttons(&mut self, surfaces: &mut SurfaceManager) {
        for button in self.gamepad_pointer_buttons.drain() {
            surfaces.pointer_button(u32::from(button), false);
        }
    }

    fn show_manual_popup(
        &mut self,
        surfaces: &mut SurfaceManager,
        renderer: &mut Renderer,
        config: &Config,
    ) -> Result<()> {
        if self.panel.mode() != PopupMode::Manual {
            renderer.clear_popup_offsets();
            self.panel.set_origin_focus(self.snapshot.focused_window);
        }
        let origin_focus = self.panel.origin_focus();
        show_popup(
            surfaces,
            &self.snapshot,
            config,
            self.panel.outputs_mut(),
            PopupInput::FULL,
            PopupMode::Manual,
        )?;
        // Taking control cancels the peek countdown.
        self.panel.promote(origin_focus);
        reset_selection(&mut self.selection, &self.snapshot);
        Ok(())
    }

    fn hide(&mut self, surfaces: &mut SurfaceManager) -> Result<()> {
        surfaces.hide_all_popups()?;
        self.panel.close();
        Ok(())
    }

    /// Move an open manual panel onto the output focus just landed on, after
    /// the configured delay.
    fn follow_popup(&mut self, surfaces: &mut SurfaceManager, config: &Config) -> Result<bool> {
        if !self.panel.is_open()
            || config.popup.surface_mode != PopupSurfaceMode::FollowActive
            || config.popup.outputs == PopupOutputs::All
            || self.panel.is_pressed()
        {
            *self.panel.follow_candidate_mut() = None;
            return Ok(false);
        }

        let Some(active_output) = self.snapshot.focused_output().map(str::to_string) else {
            *self.panel.follow_candidate_mut() = None;
            return Ok(false);
        };
        if self.panel.outputs().contains(&active_output) {
            *self.panel.follow_candidate_mut() = None;
            return Ok(false);
        }

        let now = Instant::now();
        match self.panel.follow_candidate() {
            Some((output, since)) if output == &active_output => {
                if now.duration_since(*since) < Duration::from_millis(config.popup.follow_delay_ms)
                {
                    return Ok(false);
                }
            }
            _ => {
                *self.panel.follow_candidate_mut() = Some((active_output, now));
                return Ok(false);
            }
        }

        let active_output = self
            .panel
            .follow_candidate_mut()
            .take()
            .map(|(output, _)| output)
            .unwrap_or(active_output);
        surfaces.show_popups(std::slice::from_ref(&active_output), true)?;
        self.panel.outputs_mut().clear();
        self.panel.outputs_mut().insert(active_output.clone());
        self.selection.select_output(active_output, &self.snapshot);
        Ok(true)
    }

    /// Release gamepad pointer state and follow focus, once input is drained.
    fn finish_input_phase(
        &mut self,
        surfaces: &mut SurfaceManager,
        renderer: &mut Renderer,
        config: &Config,
    ) -> Result<()> {
        if self.panel.mode() == PopupMode::Manual {
            self.release_pointer_buttons(surfaces);
            let dirty = self.follow_popup(surfaces, config)?;
            self.dirty |= dirty;
        }

        // Catch every way the popup can close — Escape, outside click, a
        // confirmed pick, IPC — in one place, and end the staging session.
        let popup_open = self.panel.is_open();
        if self.popup_was_open && !popup_open {
            renderer.clear_popup_offsets();
            self.selection.clear_session();
            // Escape and outside clicks land here with a press still
            // tracked; closing must cancel it, or the release that follows
            // completes a drop the user just cancelled.
            self.panel.close();
            // Confirming a pick moves Niri's focus, which would otherwise come
            // straight back as a peek for the move just made.
            self.suppress_peek();
        }
        self.popup_was_open = popup_open;
        Ok(())
    }

    /// Redraw what changed, and report whether anything is still animating.
    fn draw(
        &mut self,
        surfaces: &mut SurfaceManager,
        renderer: &mut Renderer,
        config: &Config,
    ) -> Result<bool> {
        // The accent means XMB has an active input mode. An armed peek has
        // claimed the pointer region, but normal peek remains passive.
        self.dirty |= renderer.set_panel_input_active(panel_input_active(
            self.panel.mode(),
            self.panel.peek().pointer_live(),
        ));

        // Animation targets are recomputed every iteration, not only on
        // redraw, so a settled UI stops requesting frames entirely.
        let selection_visual = selection_visual(&self.selection, &self.snapshot);
        let animating = renderer.update_animations(
            &self.snapshot,
            config,
            selection_visual.as_ref(),
            self.panel.outputs(),
        );
        self.dirty |= animating;

        // The panel rectangle is what a pointer region is built from. A peek
        // overlay needs it too, and needs it before the pointer arrives, so it
        // is published from the same place whichever mode asks for it.
        let panel_input_rect_wanted = match self.panel.mode() {
            PopupMode::Manual => false,
            PopupMode::Peek | PopupMode::PeekArmed => config.peek.pointer_promote,
            PopupMode::Hidden => false,
        };

        if self.dirty {
            let surface_infos = surfaces.surfaces();
            renderer.retain_surfaces(&surface_infos);
            let all_ready = surface_infos
                .iter()
                .all(|surface| surface.configured && surface.frame_ready);
            if all_ready {
                let drag = self
                    .panel
                    .press()
                    .filter(|press| press.dragging)
                    .and_then(|press| {
                        (!press.popup_move()).then_some(DragVisual {
                            window_id: press.window_id,
                            app_id: press.app_id.clone(),
                            global_x: press.current_x,
                            global_y: press.current_y,
                        })
                    });
                for surface in &surface_infos {
                    // A None result means the surface is already blank.
                    if let Some(frame) = renderer.render(
                        surface,
                        &self.snapshot,
                        config,
                        drag.as_ref(),
                        selection_visual.as_ref(),
                    ) {
                        surfaces.present(surface.id, frame.pixels, frame.damage)?;
                    }
                    if surface.kind == SurfaceKind::Popup
                        && panel_input_rect_wanted
                        && let Some(rect) =
                            renderer.panel_input_rect(surface.id, surface.width, surface.height)
                    {
                        surfaces.set_popup_input_rect(surface.id, rect)?;
                    }
                }
                self.dirty = false;
            }
        }
        Ok(animating)
    }

    /// The soonest deadline the loop has to wake for.
    fn next_wait(&self, config: &Config, animating: bool, now: Instant) -> Duration {
        let idle = if animating || self.dirty {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(250)
        };
        let mut deadlines = Deadlines::new(idle, now);
        if let Some(since) = self.focus.pending_since() {
            deadlines.after(since, FOCUS_SETTLE);
        }
        if let Some(deadline) = self.panel.peek().deadline() {
            deadlines.at(deadline);
        }
        if let Some(at) = self.panel.peek().pointer_at() {
            deadlines.at(at);
        }
        if let Some((_, since)) = self.panel.follow_candidate() {
            deadlines.after(*since, Duration::from_millis(config.popup.follow_delay_ms));
        }
        if let Some(deadline) = self.drop_transactions.next_deadline() {
            deadlines.at(deadline);
        }
        deadlines.wait()
    }

    /// The status frame shared by one-shot requests and pushed frames.
    fn status_response(
        &self,
        cursor_restore: bool,
        gamepad: Option<GamepadStatus>,
        subscribers: usize,
    ) -> String {
        serde_json::json!({
            "visible": !self.panel.outputs().is_empty(),
            "mode": popup_mode_name(self.panel.mode()),
            // Live pressed buttons, axes, and discovery diagnostics for the Config Studio overlay.
            // The shared serializer keeps one-shot status and pushed stream frames identical.
            "gamepad": gamepad::gamepad_status_json(gamepad.as_ref()),
            "selection": selection_visual(&self.selection, &self.snapshot).map(|visual| {
                serde_json::json!({
                    "output": visual.output,
                    "workspace_id": visual.workspace_id,
                    "window_id": visual.window_id,
                })
            }),
            "outputs": self.panel.outputs(),
            "generation": self.snapshot.generation,
            "socket": ipc::socket_path(),
            // The dock polls this file instead of forking a process per tick; it
            // cannot read the environment, so the path is published here.
            "snapshot_mirror": mirror::mirror_path(),
            "cursor_restore": cursor_restore,
            "niri": {
                "event_stream_connected": self.niri_health.event_stream_connected,
                "last_event_error": self.niri_health.last_event_error,
                "last_action_error": self.niri_health.last_action_error,
            },
            "drop_transaction": self.drop_transactions.status_json(),
            "subscribers": subscribers,
        })
        .to_string()
            + "\n"
    }

    /// In live mode, apply the selection to Niri as soon as it moves.
    ///
    /// In deferred mode this does nothing: the move stays queued in the popup
    /// until Enter or a click confirms it.
    fn follow_selection(
        &mut self,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) {
        if config.behavior.navigation != NavigationMode::Live {
            return;
        }
        let submitted = if let Some(window_id) = selected_window(&self.selection, &self.snapshot) {
            submit_niri_command(niri_tx, NiriCommand::FocusWindow(window_id))
        } else if let Some(workspace_id) = selected_workspace(&self.selection, &self.snapshot) {
            // An empty workspace has nothing to focus, but is still reachable.
            submit_niri_command(niri_tx, NiriCommand::FocusWorkspace(workspace_id))
        } else {
            return;
        };
        if submitted {
            self.suppress_peek();
        }
    }
}

fn connected_outputs() -> Result<Vec<String>> {
    let mut socket = Socket::connect().context("NIRI_SOCKET is unavailable")?;
    match socket.send(Request::Outputs)? {
        Ok(Response::Outputs(outputs)) => {
            let mut names: Vec<_> = outputs.into_keys().collect();
            names.sort();
            Ok(names)
        }
        Ok(response) => anyhow::bail!("unexpected Niri response: {response:?}"),
        Err(error) => anyhow::bail!(error),
    }
}

fn wait_for_snapshot(receiver: &crossbeam_channel::Receiver<Snapshot>) -> Option<Snapshot> {
    receiver.recv_timeout(Duration::from_secs(2)).ok()
}

/// Whether a focus change should be ignored rather than raising a peek overlay.
///
/// Peek stays out of the way of anything that already covers the same ground:
/// a session the user is driving, and Niri's own full-screen overview.
fn peek_should_skip(config: &Config, snapshot: &Snapshot, mode: PopupMode) -> bool {
    !config.peek.enabled || mode == PopupMode::Manual || snapshot.overview_open
}

/// Keep an existing peek visible while a focus event burst settles.
///
/// The settled event can extend the peek deadline. Hiding during the settle
/// window causes a visible close-and-reopen flicker between hotkey moves.
fn peek_deadline_reached(
    deadline: Option<Instant>,
    pending_focus_since: Option<Instant>,
    now: Instant,
) -> bool {
    pending_focus_since.is_none() && deadline.is_some_and(|deadline| now >= deadline)
}

/// What a pointer event over a peek overlay means for the overlay itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeekPointer {
    /// The pointer is on the panel: hold the overlay open under it.
    Arm,
    /// The pointer left the panel: hand the countdown back.
    Disarm,
    /// The pointer clicked the panel: the user wants to drive it.
    Promote,
    Ignore,
}

/// Read a UI event as an intention towards the peek overlay.
///
/// Motion is the arming signal rather than enter: the input region becoming
/// live under a resting pointer also produces an enter, and an overlay that
/// pinned itself open merely because it appeared under the cursor would never
/// go away on its own.
fn classify_peek_pointer(event: &UiEvent) -> PeekPointer {
    if !matches!(event.kind, SurfaceKind::Popup) {
        return PeekPointer::Ignore;
    }
    match event.event {
        UiEventKind::Motion
        | UiEventKind::Scroll {
            target: ScrollTarget::Hovered,
            ..
        } => PeekPointer::Arm,
        UiEventKind::Leave => PeekPointer::Disarm,
        UiEventKind::Press { button } if button == BTN_LEFT => PeekPointer::Promote,
        _ => PeekPointer::Ignore,
    }
}

/// Outputs the popup should occupy for the current focus and configuration.
fn popup_output_targets(snapshot: &Snapshot, config: &Config) -> Vec<String> {
    match (config.popup.outputs, config.popup.surface_mode) {
        (PopupOutputs::All, _) | (_, PopupSurfaceMode::Mirror) => {
            snapshot.outputs.keys().cloned().collect::<Vec<_>>()
        }
        (PopupOutputs::Focused | PopupOutputs::Combined, _) => snapshot
            .focused_output()
            .map(|output| vec![output.to_string()])
            .or_else(|| {
                snapshot
                    .outputs
                    .keys()
                    .next()
                    .map(|output| vec![output.clone()])
            })
            .unwrap_or_default(),
    }
}

fn should_close_on_external_focus_change(
    config: &Config,
    popup_mode: PopupMode,
    now: Instant,
    self_focus_suppressed_until: Instant,
) -> bool {
    config.behavior.close_on_external_focus_change
        && popup_mode == PopupMode::Manual
        && now >= self_focus_suppressed_until
}

/// Whether a visible popup should swallow the whole output to catch outside
/// clicks. Manual mode captures only when `close_on_outside_click` is set,
/// including pointer-only capture; peek remains panel-only so it never
/// becomes modal.
fn popup_capture_outside(config: &Config, mode: PopupMode, input: PopupInput) -> bool {
    config.behavior.close_on_outside_click && mode == PopupMode::Manual && input.pointer
}

fn should_close_manual_outside(config: &Config, mode: PopupMode, press_active: bool) -> bool {
    config.behavior.close_on_outside_click && mode == PopupMode::Manual && !press_active
}

fn should_replay_outside_click(config: &Config) -> bool {
    config.behavior.replay_outside_click
}

fn show_popup(
    surfaces: &mut SurfaceManager,
    snapshot: &Snapshot,
    config: &Config,
    visible: &mut HashSet<String>,
    input: PopupInput,
    mode: PopupMode,
) -> Result<()> {
    let outputs = popup_output_targets(snapshot, config);
    let capture_outside = popup_capture_outside(config, mode, input);
    surfaces.show_popups_with(&outputs, input, capture_outside)?;
    visible.clear();
    visible.extend(outputs);
    Ok(())
}

/// A resolved wheel target.
///
/// A hovered bar keeps the surface id so the existing row-under-pointer target
/// still starts the gesture. The focused fallback has no pointer row.
#[derive(Debug, Clone, PartialEq, Eq)]
enum WheelTarget {
    Bar {
        index: usize,
        output: String,
        surface_id: Option<usize>,
    },
    Popup {
        output: String,
    },
}

fn wheel_target_from_surface(surface: &SurfaceInfo, hovered: bool) -> WheelTarget {
    match surface.kind {
        SurfaceKind::Bar(index) => WheelTarget::Bar {
            index,
            output: surface.output.clone(),
            surface_id: hovered.then_some(surface.id),
        },
        SurfaceKind::Popup => WheelTarget::Popup {
            output: surface.output.clone(),
        },
    }
}

/// Pick the panel that owns wheel input.
///
/// The surface under the pointer always wins. Without one, the open panel is
/// the focused panel: prefer its surface on the focused output, then any
/// visible popup (a fixed panel can sit on another output). With no open
/// popup, use the bar on the focused output. `keyboard_surface` is never
/// consulted because it moves independently from the pointer.
fn resolve_wheel_target(
    hovered: Option<&SurfaceInfo>,
    focused_output: Option<&str>,
    surfaces: &[SurfaceInfo],
    popup_open: bool,
) -> Option<WheelTarget> {
    if let Some(surface) = hovered.filter(|surface| surface.configured) {
        return Some(wheel_target_from_surface(surface, true));
    }
    if popup_open {
        let popup = surfaces
            .iter()
            .find(|surface| {
                surface.configured
                    && matches!(surface.kind, SurfaceKind::Popup)
                    && Some(surface.output.as_str()) == focused_output
            })
            .or_else(|| {
                surfaces.iter().find(|surface| {
                    surface.configured && matches!(surface.kind, SurfaceKind::Popup)
                })
            });
        if let Some(popup) = popup {
            return Some(wheel_target_from_surface(popup, false));
        }
    }
    let focused_output = focused_output?;
    let bar = surfaces.iter().find(|surface| {
        surface.configured
            && matches!(surface.kind, SurfaceKind::Bar(_))
            && surface.output.as_str() == focused_output
    })?;
    Some(wheel_target_from_surface(bar, false))
}

fn scroll_deltas(axis: ScrollAxis, steps: i32) -> (i32, i32) {
    match axis {
        ScrollAxis::Vertical => (steps, 0),
        ScrollAxis::Horizontal => (0, steps),
    }
}

/// Map a gamepad action onto the popup keyboard controls.
///
/// `Back` is previous output (Shift+Tab); `Close` is Escape and therefore
/// follows `close_on_escape`. The mapping is applied only while a manual
/// popup is open, matching keyboard focus. `Open` has no keysym; it is
/// handled before this mapping.
fn gamepad_keysym(action: GamepadAction) -> Option<u32> {
    match action {
        GamepadAction::Up => Some(KEY_UP),
        GamepadAction::Down => Some(KEY_DOWN),
        GamepadAction::Left => Some(KEY_LEFT),
        GamepadAction::Right => Some(KEY_RIGHT),
        GamepadAction::Tab => Some(KEY_TAB),
        GamepadAction::Back => Some(KEY_SHIFT_TAB),
        GamepadAction::Confirm => Some(KEY_RETURN),
        GamepadAction::Close => Some(KEY_ESCAPE),
        GamepadAction::Open => None,
    }
}

fn gamepad_open_allowed(mode: PopupMode) -> bool {
    mode != PopupMode::Manual
}

/// Step an index by `delta`, wrapping at the ends or stopping there.
///
/// The bar honoured `scroll_wrap` while the control socket hard-coded
/// wrapping, so the dock and the CLI ignored the setting and the same
/// gesture behaved differently depending on which surface received it.
/// Every path goes through here.
fn step_index(current: usize, delta: i32, count: usize, wrap: bool) -> usize {
    if count == 0 {
        return 0;
    }
    if wrap {
        wrap_index(current, delta, count)
    } else {
        (current as i32 + delta).clamp(0, count.saturating_sub(1) as i32) as usize
    }
}

/// The wheel wrap policy for `output`, taken from its bar.
///
/// An output with no configured bar keeps the default, which is what the
/// control socket did for every output before this.
fn scroll_wrap_for(config: &Config, output: &str) -> bool {
    config
        .bars
        .iter()
        .find(|bar| bar.output == output)
        .map_or_else(|| BarConfig::default().scroll_wrap, |bar| bar.scroll_wrap)
}

/// Resolve wheel input against the last target requested by this bar, rather
/// than the last workspace Niri has reported. High-resolution wheel packets
/// arrive faster than compositor snapshots, so snapshot-only routing sends a
/// later packet to the wrong row.
#[allow(clippy::too_many_arguments)]
fn queue_workspace_scroll(
    snapshot: &Snapshot,
    output_name: &str,
    hovered_workspace: Option<u64>,
    delta: i32,
    wrap: bool,
    repeat: Duration,
    scroll: &mut BarScrollState,
    now: Instant,
) -> Option<u64> {
    if delta == 0 {
        return None;
    }
    if scroll.hovered_workspace != hovered_workspace {
        // Moving to another workspace cell starts a new gesture from that
        // cell. Do not let the prior bar target steer this scroll.
        scroll.target_workspace = hovered_workspace;
        scroll.last_step_at = None;
        scroll.hovered_workspace = hovered_workspace;
    }
    let rapid_packet = scroll
        .last_packet_at
        .is_some_and(|last| now.duration_since(last) < FREE_SPIN_PACKET_GAP);
    scroll.last_packet_at = Some(now);
    if rapid_packet {
        scroll.free_spin_until = Some(now + FREE_SPIN_IDLE);
    }
    let free_spinning = scroll.free_spin_until.is_some_and(|until| now < until);
    if free_spinning
        && scroll
            .last_step_at
            .is_some_and(|last| now.duration_since(last) < repeat)
    {
        return None;
    }
    let output = snapshot.outputs.get(output_name)?;
    let count = output.workspaces.len();
    if count == 0 {
        return None;
    }
    let gesture_start = scroll.last_step_at.is_none().then(|| {
        hovered_workspace.and_then(|workspace_id| {
            output
                .workspaces
                .iter()
                .position(|workspace| workspace.id == workspace_id)
        })
    });
    let pending_current = scroll
        .last_step_at
        .filter(|last| now.duration_since(*last) < BAR_SCROLL_TARGET_GRACE)
        .and(scroll.target_workspace)
        .and_then(|workspace_id| {
            output
                .workspaces
                .iter()
                .position(|workspace| workspace.id == workspace_id)
        });
    let current = gesture_start
        .flatten()
        .or(pending_current)
        .unwrap_or_else(|| {
            output
                .workspaces
                .iter()
                .position(|workspace| workspace.focused || workspace.active)
                .unwrap_or(0)
        });
    let next = step_index(current, delta, count, wrap);
    scroll.target_workspace = Some(output.workspaces[next].id);
    scroll.last_step_at = Some(now);
    (next != current).then_some(output.workspaces[next].id)
}

/// Whether the bar showing this workspace lets a centre drop join a column.
fn column_join_allowed(snapshot: &Snapshot, config: &Config, workspace_id: u64) -> bool {
    snapshot
        .outputs
        .values()
        .find(|output| {
            output
                .workspaces
                .iter()
                .any(|workspace| workspace.id == workspace_id)
        })
        .and_then(|output| config.bars.iter().find(|bar| bar.output == output.name))
        .is_some_and(|bar| bar.allow_column_join)
}

/// Turn a pointer hit into a drop target.
///
/// Only the pointer has pixels to convert. The control socket already
/// speaks in fractions and builds its target directly, rather than
/// inventing a unit rectangle for `normalized_fraction` to undo.
fn drop_target_from_hit(
    target: &HitTarget,
    local_x: f64,
    local_y: f64,
    snapshot: &Snapshot,
    config: &Config,
) -> (DropTarget, bool) {
    match target {
        HitTarget::Panel => (DropTarget::Panel, false),
        HitTarget::Workspace { workspace_id, .. } => (
            DropTarget::Workspace {
                workspace_id: *workspace_id,
            },
            false,
        ),
        HitTarget::Canvas {
            workspace_id, rect, ..
        } => (
            DropTarget::Canvas {
                workspace_id: *workspace_id,
                point: normalized_drop_point(*rect, local_x, local_y),
            },
            false,
        ),
        HitTarget::Window {
            workspace_id,
            window_id,
            rect,
            canvas,
            ..
        } => (
            DropTarget::Window {
                workspace_id: *workspace_id,
                window_id: *window_id,
                fraction: normalized_fraction(local_x as f32, rect.x, rect.width),
                canvas_point: canvas.map(|canvas| normalized_drop_point(canvas, local_x, local_y)),
            },
            column_join_allowed(snapshot, config, *workspace_id),
        ),
    }
}

fn normalized_drop_point(rect: render::Rect, local_x: f64, local_y: f64) -> DropPoint {
    DropPoint {
        x: normalized_fraction(local_x as f32, rect.x, rect.width),
        y: normalized_fraction(local_y as f32, rect.y, rect.height),
    }
}

/// Hold a fraction inside the unit range, leaving a non-finite value alone
/// so the planner rejects it rather than silently reading it as an edge.
fn clamp_fraction(fraction: f32) -> f32 {
    if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        fraction
    }
}

fn normalized_fraction(value: f32, origin: f32, length: f32) -> f32 {
    clamp_fraction((value - origin) / length.max(1.0))
}

fn submit_niri_command(
    niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    command: NiriCommand,
) -> bool {
    if niri_tx.send(command.into()).is_ok() {
        true
    } else {
        tracing::error!("Niri action worker unavailable");
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{OutputModel, WindowModel, WorkspaceModel};
    use std::collections::BTreeMap;

    #[test]
    fn a_new_subscriber_receives_the_last_snapshot_published_while_idle() {
        use std::io::{BufRead, BufReader};
        use std::os::unix::net::UnixStream;

        let subscriptions = Arc::new(subscribe::SubscriptionHub::new());
        let snapshot = protocol_snapshot();
        publish_snapshot(&snapshot, &subscriptions, None);

        let (client, server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        subscriptions.attach(server, subscribe::STREAM_PROTOCOL);
        let mut reader = BufReader::new(client);
        let mut line = String::new();

        reader.read_line(&mut line).expect("hello frame");
        let hello: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(hello["type"], "hello");

        line.clear();
        reader
            .read_line(&mut line)
            .expect("a new subscriber must receive the last published snapshot");
        let frame: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(frame["type"], "snapshot");
        assert_eq!(frame["generation"], snapshot.generation);
    }

    fn protocol_snapshot() -> Snapshot {
        let window = WindowModel {
            id: 42,
            workspace_id: 7,
            app_id: "org.example.App".into(),
            title: "Example".into(),
            focused: true,
            urgent: false,
            floating: false,
            column: Some(2),
            tile_width: 800.0,
            tile_height: 600.0,
            x: Some(10.0),
            y: Some(20.0),
        };
        Snapshot {
            outputs: BTreeMap::from([(
                "eDP-1".into(),
                OutputModel {
                    name: "eDP-1".into(),
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    workspaces: vec![WorkspaceModel {
                        id: 7,
                        index: 1,
                        name: Some("main".into()),
                        active: true,
                        focused: true,
                        urgent: false,
                        active_window: Some(42),
                        columns: BTreeMap::from([(2, BTreeMap::from([(3, window)]))]),
                        floating: Vec::new(),
                    }],
                },
            )]),
            focused_window: Some(42),
            overview_open: false,
            generation: 9,
            content_revision: 0,
        }
    }

    #[test]
    fn snapshot_json_schema_is_stable() {
        let value: serde_json::Value =
            serde_json::from_str(&snapshot_json(&protocol_snapshot(), None)).unwrap();

        assert_eq!(value["generation"], 9);
        assert_eq!(value["content_revision"], 0);
        assert_eq!(value["focused_window"], 42);
        assert_eq!(value["outputs"][0]["name"], "eDP-1");
        assert_eq!(value["outputs"][0]["workspaces"][0]["label"], "main");
        assert_eq!(value["outputs"][0]["workspaces"][0]["windows"][0]["id"], 42);
        assert_eq!(
            value["outputs"][0]["workspaces"][0]["windows"][0]["column"],
            2
        );
        assert_eq!(value["outputs"][0]["workspaces"][0]["windows"][0]["row"], 3);
        assert_eq!(
            value.as_object().unwrap().keys().collect::<Vec<_>>(),
            vec![
                "content_revision",
                "focused_window",
                "generation",
                "outputs"
            ]
        );
    }

    #[test]
    fn snapshot_filter_rejects_unknown_output() {
        let snapshot = protocol_snapshot();
        assert_eq!(
            snapshot_response(&snapshot, Some("missing")),
            "error: unknown output\n"
        );
        let value: serde_json::Value =
            serde_json::from_str(&snapshot_response(&snapshot, Some("eDP-1"))).unwrap();
        assert_eq!(value["outputs"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn status_response_reports_niri_health_additively() {
        let mut state = DaemonState::new(protocol_snapshot());
        state
            .niri_health
            .apply(niri::NiriHealthUpdate::EventDisconnected(
                "stream lost".into(),
            ));
        state
            .niri_health
            .apply(niri::NiriHealthUpdate::ActionFailed("focus failed".into()));
        let value: serde_json::Value =
            serde_json::from_str(&state.status_response(true, None, 0)).unwrap();

        assert_eq!(value["visible"], false);
        assert_eq!(value["mode"], "hidden");
        assert_eq!(value["cursor_restore"], true);
        assert_eq!(value["niri"]["event_stream_connected"], false);
        assert_eq!(value["niri"]["last_event_error"], "stream lost");
        assert_eq!(value["niri"]["last_action_error"], "focus failed");

        // The dock discovers the mirror through status; without this it would
        // have to keep forking a process every tick.
        assert!(
            value.get("snapshot_mirror").is_some(),
            "status must publish where the snapshot mirror lives"
        );
    }

    #[test]
    fn status_response_reports_gamepad_mode() {
        let state = DaemonState::new(protocol_snapshot());
        let value: serde_json::Value = serde_json::from_str(&state.status_response(
            true,
            Some(GamepadStatus {
                mode: GamepadMode::Navi,
                preset: crate::config::GamepadPreset::Auto,
                open_combo: true,
                devices: 1,
                connected: vec![gamepad::GamepadDeviceStatus {
                    path: "/dev/input/event10".into(),
                    name: "Flydigi VADER4".into(),
                    preset: crate::config::GamepadPreset::Xbox,
                    vendor: 0x37d7,
                    product: 0x2401,
                }],
                live: vec![gamepad::GamepadDeviceLive {
                    path: "/dev/input/event10".into(),
                    buttons: [evdev::KeyCode::BTN_SOUTH.0].into_iter().collect(),
                    axes: [(evdev::AbsoluteAxisCode::ABS_Z.0, 0.5)]
                        .into_iter()
                        .collect(),
                }],
                discovery: None,
            }),
            0,
        ))
        .unwrap();

        assert_eq!(value["gamepad"]["enabled"], true);
        assert_eq!(value["gamepad"]["mode"], "navi");
        assert_eq!(value["gamepad"]["preset"], "auto");
        assert_eq!(value["gamepad"]["open_combo"], true);
        assert_eq!(value["gamepad"]["devices"], 1);
        assert_eq!(value["gamepad"]["connected"][0]["name"], "Flydigi VADER4");
        assert_eq!(value["gamepad"]["connected"][0]["vendor"], 0x37d7);
        assert_eq!(value["gamepad"]["connected"][0]["product"], 0x2401);
        assert_eq!(value["gamepad"]["live"][0]["buttons"][0], "BTN_SOUTH");
        assert_eq!(value["gamepad"]["live"][0]["axes"]["ABS_Z"], 0.5);
    }

    #[test]
    fn rejected_drop_reply_names_the_exact_reason() {
        let snapshot = protocol_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let mut state = DaemonState::new(snapshot);

        let submitted = state.dispatch_drop(
            &Config::default(),
            &niri_tx,
            DropIntent {
                source_window_id: 42,
                target: DropTarget::Window {
                    workspace_id: 7,
                    window_id: 999,
                    fraction: normalized_fraction(10.0, 0.0, 100.0),
                    canvas_point: None,
                },
                allow_column_join: false,
                preserved_focus: None,
                restore_cursor: None,
            },
            Some(reply_tx),
        );

        assert!(!submitted);
        assert_eq!(
            reply_rx.try_recv().unwrap(),
            "error: drop rejected: missing target window\n"
        );
    }

    #[test]
    fn unknown_workspace_drop_reply_names_the_workspace() {
        let snapshot = protocol_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let mut state = DaemonState::new(snapshot);

        let submitted = state.dispatch_drop(
            &Config::default(),
            &niri_tx,
            DropIntent {
                source_window_id: 42,
                target: DropTarget::Canvas {
                    workspace_id: 999,
                    point: DropPoint {
                        x: normalized_fraction(0.5, 0.0, 1.0),
                        y: normalized_fraction(0.5, 0.0, 1.0),
                    },
                },
                allow_column_join: false,
                preserved_focus: None,
                restore_cursor: None,
            },
            Some(reply_tx),
        );

        assert!(!submitted);
        assert_eq!(
            reply_rx.try_recv().unwrap(),
            "error: drop rejected: unknown workspace\n"
        );
    }

    /// Manual capture follows `close_on_outside_click`, and replay remains
    /// an independent post-dismissal option.
    #[test]
    fn manual_outside_capture_follows_close_and_replay_settings() {
        let mut config = Config::default();
        config.behavior.close_on_outside_click = true;

        config.behavior.replay_outside_click = true;
        assert!(popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::FULL
        ));
        assert!(popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::POINTER
        ));
        assert!(should_close_manual_outside(
            &config,
            PopupMode::Manual,
            false
        ));
        assert!(!should_close_manual_outside(
            &config,
            PopupMode::Manual,
            true
        ));
        assert!(should_replay_outside_click(&config));

        config.behavior.replay_outside_click = false;
        assert!(popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::FULL
        ));
        assert!(popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::POINTER
        ));
        assert!(!should_replay_outside_click(&config));

        config.behavior.close_on_outside_click = false;
        assert!(!popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::FULL
        ));
        assert!(!popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::POINTER
        ));
        assert!(!should_close_manual_outside(
            &config,
            PopupMode::Manual,
            false
        ));
    }

    #[test]
    fn external_focus_close_ignores_xmb_focus_echoes() {
        let mut config = Config::default();
        config.behavior.close_on_external_focus_change = true;
        let now = Instant::now();

        assert!(should_close_on_external_focus_change(
            &config,
            PopupMode::Manual,
            now,
            now
        ));
        assert!(!should_close_on_external_focus_change(
            &config,
            PopupMode::Manual,
            now,
            now + SELF_FOCUS_GRACE
        ));
        assert!(!should_close_on_external_focus_change(
            &config,
            PopupMode::Peek,
            now,
            now
        ));
    }

    #[test]
    fn pending_focus_holds_expired_peek_open() {
        let now = Instant::now();
        let expired = Some(now - Duration::from_millis(1));

        assert!(!peek_deadline_reached(expired, Some(now), now));
        assert!(peek_deadline_reached(expired, None, now));
        assert!(!peek_deadline_reached(None, None, now));
    }

    #[test]
    fn empty_bar_list_auto_detects_every_connected_output() {
        let mut config = Config {
            bars_enabled: true,
            bars: vec![],
            ..Default::default()
        };

        resolve_bars(&mut config, &["eDP-1".to_string(), "DP-3".to_string()]);

        let outputs: Vec<&str> = config.bars.iter().map(|bar| bar.output.as_str()).collect();
        assert_eq!(outputs, vec!["eDP-1", "DP-3"]);
    }

    /// The shipped example is what the README tells a new user to copy, so it
    /// has to produce bars on hardware that is not the author's.
    #[test]
    fn shipped_example_auto_detects_bars_on_unfamiliar_outputs() {
        let source = include_str!("../../../config/niri-xmb.toml.example");
        let mut config: Config = toml::from_str(source).unwrap();
        config.validate().unwrap();

        resolve_bars(&mut config, &["eDP-1".to_string(), "DP-3".to_string()]);

        let outputs: Vec<&str> = config.bars.iter().map(|bar| bar.output.as_str()).collect();
        assert_eq!(outputs, vec!["eDP-1", "DP-3"]);
    }

    #[test]
    fn bars_naming_disconnected_outputs_are_dropped() {
        let mut config = Config {
            bars_enabled: true,
            bars: vec![
                BarConfig {
                    output: "HDMI-A-1".to_string(),
                    ..BarConfig::default()
                },
                BarConfig {
                    output: "eDP-1".to_string(),
                    ..BarConfig::default()
                },
            ],
            ..Default::default()
        };

        resolve_bars(&mut config, &["eDP-1".to_string()]);

        let outputs: Vec<&str> = config.bars.iter().map(|bar| bar.output.as_str()).collect();
        assert_eq!(outputs, vec!["eDP-1"]);

        // Every bar disconnected must not silently re-auto-detect.
        config.bars = vec![BarConfig {
            output: "HDMI-A-1".to_string(),
            ..BarConfig::default()
        }];
        resolve_bars(&mut config, &["eDP-1".to_string()]);
        assert!(config.bars.is_empty());
    }

    /// The loop sleeps until the soonest thing it is waiting for, and an
    /// already-passed deadline means do not sleep at all.
    #[test]
    fn deadlines_take_the_soonest_wait() {
        let now = Instant::now();

        // Nothing registered: the idle wait stands.
        let deadlines = Deadlines::new(Duration::from_millis(250), now);
        assert_eq!(deadlines.wait(), Duration::from_millis(250));

        // The soonest of several wins, whichever order they arrive in.
        let mut deadlines = Deadlines::new(Duration::from_millis(250), now);
        deadlines.at(now + Duration::from_millis(90));
        deadlines.at(now + Duration::from_millis(30));
        deadlines.at(now + Duration::from_millis(60));
        assert_eq!(deadlines.wait(), Duration::from_millis(30));

        // A longer deadline never extends the wait.
        let mut deadlines = Deadlines::new(Duration::from_millis(250), now);
        deadlines.at(now + Duration::from_secs(5));
        assert_eq!(deadlines.wait(), Duration::from_millis(250));

        // `after` measures a total from a start instant.
        let mut deadlines = Deadlines::new(Duration::from_millis(250), now);
        deadlines.after(now - Duration::from_millis(80), Duration::from_millis(120));
        assert_eq!(deadlines.wait(), Duration::from_millis(40));

        // Anything already due means return immediately.
        let mut deadlines = Deadlines::new(Duration::from_millis(250), now);
        deadlines.at(now - Duration::from_millis(5));
        assert_eq!(deadlines.wait(), Duration::ZERO);
    }
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    use crate::focus::live_window_ids;
    use crate::model::{OutputModel, Snapshot, WindowModel, WorkspaceModel};
    use std::collections::BTreeMap;

    fn window(id: u64, column: usize) -> WindowModel {
        WindowModel {
            id,
            workspace_id: 0,
            app_id: "app".into(),
            title: String::new(),
            focused: false,
            urgent: false,
            floating: false,
            column: Some(column),
            tile_width: 100.0,
            tile_height: 100.0,
            x: None,
            y: None,
        }
    }

    /// `active` is the index of the window Niri would focus on this workspace.
    fn workspace(id: u64, count: usize, active: usize) -> WorkspaceModel {
        let mut columns: BTreeMap<usize, BTreeMap<usize, WindowModel>> = BTreeMap::new();
        for index in 0..count {
            columns
                .entry(index)
                .or_default()
                .insert(0, window(id * 100 + index as u64, index));
        }
        WorkspaceModel {
            id,
            index: id as u8,
            name: None,
            active: id == 1,
            focused: id == 1,
            urgent: false,
            active_window: Some(id * 100 + active as u64),
            columns,
            floating: Vec::new(),
        }
    }

    fn snapshot() -> Snapshot {
        let mut outputs = BTreeMap::new();
        outputs.insert(
            "DP-1".to_string(),
            OutputModel {
                name: "DP-1".into(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                // Each workspace's active window sits at a different index.
                workspaces: vec![workspace(1, 4, 2), workspace(2, 3, 1), workspace(3, 5, 4)],
            },
        );
        Snapshot {
            outputs,
            focused_window: None,
            overview_open: false,
            generation: 1,
            content_revision: 0,
        }
    }

    fn focused_dp2_snapshot() -> Snapshot {
        let mut snapshot = snapshot();
        snapshot.outputs.get_mut("DP-1").unwrap().workspaces[0].focused = false;
        let mut dp2_workspace = workspace(4, 2, 1);
        dp2_workspace.active = true;
        dp2_workspace.focused = true;
        snapshot.outputs.insert(
            "DP-2".into(),
            OutputModel {
                name: "DP-2".into(),
                x: 2560,
                y: 0,
                width: 1920,
                height: 1080,
                workspaces: vec![dp2_workspace],
            },
        );
        snapshot
    }

    fn surface_info(id: usize, kind: SurfaceKind, output: &str, configured: bool) -> SurfaceInfo {
        SurfaceInfo {
            id,
            kind,
            output: output.into(),
            global_x: 0.0,
            global_y: 0.0,
            width: 1920,
            height: 1080,
            configured,
            frame_ready: true,
            needs_full_redraw: false,
            scale_factor: 1,
        }
    }

    #[test]
    fn a_hovered_panel_wins_over_the_focused_output() {
        let snapshot = focused_dp2_snapshot();
        let surfaces = vec![
            surface_info(1, SurfaceKind::Bar(0), "DP-2", true),
            surface_info(2, SurfaceKind::Popup, "DP-1", true),
        ];
        assert_eq!(
            resolve_wheel_target(
                Some(&surfaces[1]),
                snapshot.focused_output(),
                &surfaces,
                true
            ),
            Some(WheelTarget::Popup {
                output: "DP-1".into()
            })
        );
    }

    #[test]
    fn pointer_away_falls_back_to_the_focused_output_bar() {
        let snapshot = focused_dp2_snapshot();
        let surfaces = vec![
            surface_info(1, SurfaceKind::Popup, "DP-1", true),
            surface_info(2, SurfaceKind::Bar(1), "DP-2", true),
        ];
        assert_eq!(
            resolve_wheel_target(None, snapshot.focused_output(), &surfaces, false),
            Some(WheelTarget::Bar {
                index: 1,
                output: "DP-2".into(),
                surface_id: None,
            })
        );
    }

    #[test]
    fn pointer_away_prefers_the_open_panel_on_the_focused_output() {
        let snapshot = focused_dp2_snapshot();
        let surfaces = vec![
            surface_info(1, SurfaceKind::Popup, "DP-1", true),
            surface_info(2, SurfaceKind::Popup, "DP-2", true),
        ];
        assert_eq!(
            resolve_wheel_target(None, snapshot.focused_output(), &surfaces, true),
            Some(WheelTarget::Popup {
                output: "DP-2".into()
            })
        );
    }

    #[test]
    fn pointer_away_uses_a_fixed_popup_when_the_focused_output_has_no_panel() {
        let snapshot = focused_dp2_snapshot();
        let surfaces = vec![
            surface_info(1, SurfaceKind::Popup, "DP-1", true),
            surface_info(2, SurfaceKind::Bar(1), "DP-2", true),
        ];
        // The open panel is the focused panel even when Niri focus moved on.
        assert_eq!(
            resolve_wheel_target(None, snapshot.focused_output(), &surfaces, true),
            Some(WheelTarget::Popup {
                output: "DP-1".into()
            })
        );
    }

    #[test]
    fn panel_transitions_switch_the_wheel_target_output() {
        let snapshot = focused_dp2_snapshot();
        let surfaces = vec![
            surface_info(1, SurfaceKind::Bar(0), "DP-1", true),
            surface_info(2, SurfaceKind::Bar(1), "DP-2", true),
        ];
        assert_eq!(
            resolve_wheel_target(
                Some(&surfaces[0]),
                snapshot.focused_output(),
                &surfaces,
                false
            ),
            Some(WheelTarget::Bar {
                index: 0,
                output: "DP-1".into(),
                surface_id: Some(1),
            })
        );
        assert_eq!(
            resolve_wheel_target(
                Some(&surfaces[1]),
                snapshot.focused_output(),
                &surfaces,
                false
            ),
            Some(WheelTarget::Bar {
                index: 1,
                output: "DP-2".into(),
                surface_id: Some(2),
            })
        );
        assert_eq!(
            resolve_wheel_target(None, snapshot.focused_output(), &surfaces, false),
            Some(WheelTarget::Bar {
                index: 1,
                output: "DP-2".into(),
                surface_id: None,
            })
        );
    }

    #[test]
    fn an_unconfigured_hovered_panel_falls_back_to_focus() {
        let snapshot = focused_dp2_snapshot();
        let surfaces = vec![
            surface_info(1, SurfaceKind::Popup, "DP-1", false),
            surface_info(2, SurfaceKind::Bar(0), "DP-2", true),
        ];
        assert_eq!(
            resolve_wheel_target(
                Some(&surfaces[0]),
                snapshot.focused_output(),
                &surfaces,
                true
            ),
            Some(WheelTarget::Bar {
                index: 0,
                output: "DP-2".into(),
                surface_id: None,
            })
        );
    }

    #[test]
    fn no_panel_means_no_wheel_target() {
        let snapshot = focused_dp2_snapshot();
        let surfaces = vec![surface_info(1, SurfaceKind::Popup, "DP-1", true)];
        assert_eq!(
            resolve_wheel_target(None, snapshot.focused_output(), &surfaces, false),
            None
        );
    }

    #[test]
    fn wheel_axes_keep_their_existing_deltas() {
        assert_eq!(scroll_deltas(ScrollAxis::Vertical, 3), (3, 0));
        assert_eq!(scroll_deltas(ScrollAxis::Horizontal, -2), (0, -2));
    }

    #[test]
    fn gamepad_actions_map_to_popup_keyboard_controls() {
        assert_eq!(gamepad_keysym(GamepadAction::Up), Some(KEY_UP));
        assert_eq!(gamepad_keysym(GamepadAction::Down), Some(KEY_DOWN));
        assert_eq!(gamepad_keysym(GamepadAction::Left), Some(KEY_LEFT));
        assert_eq!(gamepad_keysym(GamepadAction::Right), Some(KEY_RIGHT));
        assert_eq!(gamepad_keysym(GamepadAction::Tab), Some(KEY_TAB));
        assert_eq!(gamepad_keysym(GamepadAction::Back), Some(KEY_SHIFT_TAB));
        assert_eq!(gamepad_keysym(GamepadAction::Confirm), Some(KEY_RETURN));
        assert_eq!(gamepad_keysym(GamepadAction::Close), Some(KEY_ESCAPE));
        assert_eq!(gamepad_keysym(GamepadAction::Open), None);
    }

    #[test]
    fn gamepad_open_is_ignored_when_already_manual() {
        assert!(gamepad_open_allowed(PopupMode::Hidden));
        assert!(gamepad_open_allowed(PopupMode::Peek));
        assert!(gamepad_open_allowed(PopupMode::PeekArmed));
        assert!(!gamepad_open_allowed(PopupMode::Manual));
    }

    /// A peek overlay would only duplicate Niri's own overview, so navigation
    /// while the overview is open must not raise one.
    #[test]
    fn peek_is_suppressed_while_the_overview_is_open() {
        let mut config = Config::default();
        config.peek.enabled = true;
        let mut snapshot = snapshot();
        snapshot.overview_open = true;

        assert!(
            peek_should_skip(&config, &snapshot, PopupMode::Hidden),
            "overview open must suppress peek"
        );
        snapshot.overview_open = false;
        assert!(
            !peek_should_skip(&config, &snapshot, PopupMode::Hidden),
            "with the overview closed peek should be allowed"
        );
    }

    fn popup_event(event: UiEventKind) -> UiEvent {
        UiEvent {
            surface_id: 1,
            kind: SurfaceKind::Popup,
            output: "DP-1".into(),
            x: 10.0,
            y: 10.0,
            global_x: 10.0,
            global_y: 10.0,
            event,
        }
    }

    /// The input region becoming live under a resting pointer produces an
    /// enter. Arming on that would pin the overlay open for a pointer that
    /// never moved, so only real movement counts as reaching for it.
    #[test]
    fn a_resting_pointer_does_not_arm_the_peek_overlay() {
        assert_eq!(
            classify_peek_pointer(&popup_event(UiEventKind::Enter)),
            PeekPointer::Ignore
        );
        assert_eq!(
            classify_peek_pointer(&popup_event(UiEventKind::Motion)),
            PeekPointer::Arm
        );
    }

    #[test]
    fn a_focused_scroll_does_not_arm_the_peek_overlay() {
        assert_eq!(
            classify_peek_pointer(&popup_event(UiEventKind::Scroll {
                axis: ScrollAxis::Vertical,
                steps: 1,
                target: ScrollTarget::Hovered,
            })),
            PeekPointer::Arm
        );
        assert_eq!(
            classify_peek_pointer(&popup_event(UiEventKind::Scroll {
                axis: ScrollAxis::Vertical,
                steps: 1,
                target: ScrollTarget::Focused,
            })),
            PeekPointer::Ignore
        );
    }

    #[test]
    fn input_border_tracks_armed_input_not_passive_peek_visibility() {
        assert!(!panel_input_active(PopupMode::Hidden, false));
        assert!(!panel_input_active(PopupMode::Peek, true));
        assert!(!panel_input_active(PopupMode::PeekArmed, false));
        assert!(panel_input_active(PopupMode::PeekArmed, true));
        assert!(panel_input_active(PopupMode::Manual, false));
    }

    #[test]
    fn pointer_intent_maps_to_overlay_transitions() {
        assert_eq!(
            classify_peek_pointer(&popup_event(UiEventKind::Leave)),
            PeekPointer::Disarm
        );
        assert_eq!(
            classify_peek_pointer(&popup_event(UiEventKind::Press { button: BTN_LEFT })),
            PeekPointer::Promote
        );
        assert_eq!(
            classify_peek_pointer(&popup_event(UiEventKind::Press {
                button: BTN_LEFT + 1
            })),
            PeekPointer::Ignore
        );
        let mut bar = popup_event(UiEventKind::Motion);
        bar.kind = SurfaceKind::Bar(0);
        assert_eq!(classify_peek_pointer(&bar), PeekPointer::Ignore);
    }

    /// Full-output click capture is limited to manual mode with
    /// `close_on_outside_click` set. Peek and peek armed remain panel-only,
    /// including their pointer-only input.
    #[test]
    fn only_a_manual_session_may_capture_the_whole_output() {
        let mut config = Config::default();
        config.behavior.replay_outside_click = false;
        config.behavior.close_on_outside_click = true;

        assert!(popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::FULL
        ));
        assert!(popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::POINTER
        ));
        assert!(!popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::NONE
        ));
        assert!(!popup_capture_outside(
            &config,
            PopupMode::Peek,
            PopupInput::POINTER
        ));
        assert!(!popup_capture_outside(
            &config,
            PopupMode::PeekArmed,
            PopupInput::POINTER
        ));
        assert!(!popup_capture_outside(
            &config,
            PopupMode::Peek,
            PopupInput::NONE
        ));

        config.behavior.close_on_outside_click = false;
        assert!(!popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::FULL
        ));
    }

    #[test]
    fn outside_click_closes_manual_mode_but_waits_for_an_active_press() {
        let mut config = Config::default();
        config.behavior.close_on_outside_click = true;
        assert!(should_close_manual_outside(
            &config,
            PopupMode::Manual,
            false
        ));
        assert!(!should_close_manual_outside(
            &config,
            PopupMode::Manual,
            true
        ));
        assert!(!should_close_manual_outside(
            &config,
            PopupMode::Peek,
            false
        ));
        assert!(!should_close_manual_outside(
            &config,
            PopupMode::PeekArmed,
            false
        ));
        config.behavior.close_on_outside_click = false;
        assert!(!should_close_manual_outside(
            &config,
            PopupMode::Manual,
            false
        ));
    }

    #[test]
    fn manual_capture_applies_when_the_popup_has_multiple_output_surfaces() {
        let mut config = Config::default();
        config.popup.outputs = PopupOutputs::All;
        let mut snapshot = snapshot();
        snapshot.outputs.insert(
            "HDMI-A-1".into(),
            OutputModel {
                name: "HDMI-A-1".into(),
                x: 2560,
                y: 0,
                width: 1920,
                height: 1080,
                workspaces: Vec::new(),
            },
        );

        assert_eq!(
            popup_output_targets(&snapshot, &config),
            ["DP-1", "HDMI-A-1"]
        );
        assert!(popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::FULL
        ));
        assert!(popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::POINTER
        ));
    }

    #[test]
    fn peek_never_takes_over_a_manual_session() {
        let mut config = Config::default();
        config.peek.enabled = true;
        let snapshot = snapshot();
        assert!(
            peek_should_skip(&config, &snapshot, PopupMode::Manual),
            "a session the user is driving must win"
        );
    }

    #[test]
    fn bar_scroll_advances_from_the_last_queued_workspace_target() {
        let snapshot = snapshot();
        let now = Instant::now();
        let repeat = Duration::from_millis(75);
        let mut scroll = BarScrollState::default();

        // Niri has not sent a newer snapshot yet. A second wheel packet must
        // still advance from workspace 2 to 3, not re-target workspace 2.
        assert_eq!(
            queue_workspace_scroll(
                &snapshot,
                "DP-1",
                Some(1),
                1,
                true,
                repeat,
                &mut scroll,
                now,
            ),
            Some(2)
        );
        assert_eq!(
            queue_workspace_scroll(
                &snapshot,
                "DP-1",
                Some(1),
                1,
                true,
                repeat,
                &mut scroll,
                now + Duration::from_millis(12),
            ),
            None,
            "free-spin packets inside the repeat limit must not flood Niri"
        );
        assert_eq!(
            queue_workspace_scroll(
                &snapshot,
                "DP-1",
                Some(1),
                1,
                true,
                repeat,
                &mut scroll,
                now + Duration::from_millis(80),
            ),
            Some(3)
        );
    }

    #[test]
    fn bar_scroll_starts_from_the_hovered_workspace() {
        let snapshot = snapshot();
        let now = Instant::now();
        let mut scroll = BarScrollState::default();

        // Workspace 1 is active, but the pointer is over workspace 2. Scroll
        // from the hovered row, not from the active row.
        assert_eq!(
            queue_workspace_scroll(
                &snapshot,
                "DP-1",
                Some(2),
                1,
                true,
                Duration::from_millis(75),
                &mut scroll,
                now,
            ),
            Some(3)
        );
    }

    /// A file picker or dialog appearing takes focus without the user
    /// navigating, so the window set changing must be detectable.
    #[test]
    fn a_window_opening_or_closing_changes_the_live_window_set() {
        let snapshot = snapshot();
        let before = live_window_ids(&snapshot);
        assert!(!before.is_empty());

        // A dialog appears on the focused workspace.
        let mut opened = snapshot.clone();
        let workspace = &mut opened.outputs.get_mut("DP-1").unwrap().workspaces[0];
        workspace
            .columns
            .entry(99)
            .or_default()
            .insert(0, window(9999, 99));
        let after_open = live_window_ids(&opened);
        assert_ne!(before, after_open);
        assert!(after_open.contains(&9999));

        // ...and closing one is likewise visible.
        let mut closed = snapshot.clone();
        closed.outputs.get_mut("DP-1").unwrap().workspaces[0]
            .columns
            .remove(&0);
        assert_ne!(before, live_window_ids(&closed));
    }

    #[test]
    fn an_unchanged_window_set_compares_equal() {
        let snapshot = snapshot();
        assert_eq!(
            live_window_ids(&snapshot),
            live_window_ids(&snapshot.clone())
        );
    }

    #[test]
    fn peek_is_off_unless_enabled() {
        let config = Config::default();
        let snapshot = snapshot();
        assert!(!config.peek.enabled, "peek must default to off");
        assert!(peek_should_skip(&config, &snapshot, PopupMode::Hidden));
    }

    #[test]
    fn stacked_windows_keep_their_column_and_row_slots() {
        let mut workspace = workspace(9, 0, 0);
        workspace.columns.clear();
        workspace
            .columns
            .entry(4)
            .or_default()
            .insert(2, window(901, 4));
        workspace
            .columns
            .entry(4)
            .or_default()
            .insert(7, window(902, 4));
        workspace
            .columns
            .entry(8)
            .or_default()
            .insert(1, window(903, 8));

        assert_eq!(
            workspace.window_slot(901),
            Some(crate::model::WindowSlot { column: 0, row: 0 })
        );
        assert_eq!(
            workspace.window_slot(902),
            Some(crate::model::WindowSlot { column: 0, row: 1 })
        );
        assert_eq!(
            workspace.window_slot(903),
            Some(crate::model::WindowSlot { column: 1, row: 0 })
        );
        assert_eq!(workspace.max_stack(), 2);
    }

    /// The bar and the control socket must agree about what happens at the
    /// end of the list; the socket used to always wrap regardless of config.
    #[test]
    fn stepping_honours_the_wrap_setting_at_both_ends() {
        // Wrapping.
        assert_eq!(step_index(2, 1, 3, true), 0);
        assert_eq!(step_index(0, -1, 3, true), 2);
        // Stopping.
        assert_eq!(step_index(2, 1, 3, false), 2);
        assert_eq!(step_index(0, -1, 3, false), 0);
        // Interior moves are the same either way.
        assert_eq!(step_index(0, 1, 3, true), 1);
        assert_eq!(step_index(0, 1, 3, false), 1);
        // Multi-step deltas, which the dock now sends after coalescing.
        assert_eq!(step_index(0, 2, 3, false), 2);
        assert_eq!(step_index(0, 5, 3, false), 2);
        assert_eq!(step_index(0, 4, 3, true), 1);
        // An empty list must not panic.
        assert_eq!(step_index(0, 1, 0, true), 0);
        assert_eq!(step_index(0, 1, 0, false), 0);
    }

    /// An output with a bar follows that bar's setting; one without keeps the
    /// default, which is what every output used to get.
    #[test]
    fn wrap_policy_comes_from_the_bar_for_that_output() {
        let config = Config {
            bars: vec![
                BarConfig {
                    output: "eDP-1".into(),
                    scroll_wrap: false,
                    ..BarConfig::default()
                },
                BarConfig {
                    output: "DP-2".into(),
                    scroll_wrap: true,
                    ..BarConfig::default()
                },
            ],
            ..Config::default()
        };

        assert!(!scroll_wrap_for(&config, "eDP-1"));
        assert!(scroll_wrap_for(&config, "DP-2"));
        assert_eq!(
            scroll_wrap_for(&config, "HDMI-A-9"),
            BarConfig::default().scroll_wrap
        );
    }
}
#[test]
fn popup_move_uses_the_existing_drag_threshold() {
    assert!(!drag_threshold_reached(0.0, 0.0, 3.0, 4.0, 7.0));
    assert!(drag_threshold_reached(0.0, 0.0, 5.0, 5.0, 7.0));
}

#[test]
fn popup_move_press_cannot_be_treated_as_a_window_drag() {
    let press = PressState {
        window_id: POPUP_MOVE_PRESS,
        app_id: "DP-1".into(),
        start_x: 10.0,
        start_y: 10.0,
        current_x: 30.0,
        current_y: 30.0,
        dragging: true,
    };
    assert!(press.popup_move());
}
