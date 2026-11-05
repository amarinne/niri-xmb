mod cli;
mod control;
mod drag_preview;
mod drop_plan;
mod drop_transaction;
mod flydigi;
mod focus;
pub mod gamepad;
mod input;
mod ipc;
mod mirror;
mod niri;
mod panel;
mod render_cli;
mod selection;
mod status;
mod subscribe;
mod wayland;

use anyhow::{Context, Result};
use config::{
    BarConfig, Config, GamepadMode, GlassBackend, NaviAction, NavigationMode, PopupOutputs,
    PopupPosition, PopupSurfaceMode, PopupVerb,
};
use control::ControlSources;
use crossbeam_channel::unbounded;
use drop_plan::{DropPoint, DropPolicy, DropRequest, DropTarget, plan_drop};
use drop_transaction::DropTransactionState;
use focus::{FOCUS_SETTLE, FocusVerdict, FocusWatcher};
use gamepad::{GamepadEvent, GamepadStatus, KeyboardEmitter};
use ipc::{ControlCommand, ControlRequest};
use model::Snapshot;
use niri::{NiriCommand, NiriHealth, NiriLiveness, NiriRequest, NiriWatchdog, spawn as spawn_niri};
use niri_ipc::socket::Socket;
use niri_ipc::{Request, Response};
use niri_xmb::{config, glass_memory, model, render, wire};
use panel::PanelState;
use render::{DragVisual, HitTarget, Renderer};
use selection::{
    Selection, move_output as move_output_selection, move_within as move_selection,
    normalize as normalize_selection, reset as reset_selection, selected_window,
    selected_workspace, visual as selection_visual, wrap_index,
};
use status::publish_snapshot;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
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
    /// What a release at the pointer would do. Lives and dies with the press,
    /// so cancelling a drag can never leave a stale preview behind.
    preview: Option<drag_preview::DragPreview>,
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

/// What a running daemon reports about itself in `status`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DaemonIdentity {
    version: Option<String>,
    build_id: Option<String>,
    event_stream_connected: bool,
}

impl DaemonIdentity {
    fn parse(status: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(status).ok()?;
        // Only a niri-xmb daemon answers with a `niri` health block. Anything
        // else on the socket is not ours to stop.
        value.get("niri")?;
        Some(Self {
            version: value
                .pointer("/daemon/version")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            build_id: value
                .pointer("/daemon/build_id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            event_stream_connected: value
                .pointer("/niri/event_stream_connected")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
        })
    }

    /// Why this daemon has to make way for the newly started binary.
    fn takeover_reason(&self) -> Option<&'static str> {
        if !self.event_stream_connected {
            return Some("its Niri event stream is down");
        }
        if self.version.as_deref() != Some(ipc::daemon_version())
            || self.build_id.as_deref() != Some(ipc::daemon_build_id())
        {
            return Some("it runs a different build");
        }
        None
    }
}

/// Stop a daemon that can no longer serve this Niri session or lacks this
/// binary's build, so the control socket is free for this process.
///
/// A healthy daemon on the same build keeps the socket, and this process
/// exits as a second daemon did before.
fn take_over_stale_daemon() -> Result<()> {
    let socket = ipc::socket_path();
    let status = match ipc::send(ControlCommand::Status) {
        Ok(status) => status,
        // No daemon answered; `serve_at` will clean up any stale socket.
        Err(_) => return Ok(()),
    };
    let Some(identity) = DaemonIdentity::parse(&status) else {
        anyhow::bail!(
            "control socket {} is served by an incompatible process",
            socket.display()
        );
    };
    let Some(reason) = identity.takeover_reason() else {
        anyhow::bail!("niri-xmb daemon is already running ({})", socket.display());
    };

    tracing::info!(reason, "stopping a stale niri-xmb daemon");
    let response = ipc::send(ControlCommand::Quit).context("failed to stop the stale daemon")?;
    if response.trim() != "ok" {
        anyhow::bail!("stale daemon rejected quit: {}", response.trim());
    }
    if !wait_for_path_gone(&socket, Duration::from_secs(3)) {
        anyhow::bail!(
            "stale daemon did not release {} within 3 seconds",
            socket.display()
        );
    }
    tracing::info!(socket = %socket.display(), "stale daemon stopped");
    Ok(())
}

fn wait_for_path_gone(path: &Path, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if !path.exists() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn run_daemon(config_path: PathBuf) -> Result<()> {
    let mut config = Config::load(&config_path)?;
    // Freeze this process's build id before an install can replace the file
    // it was read from; a replacement daemon compares it against this one.
    let _ = ipc::daemon_build_id();
    take_over_stale_daemon()?;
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
    renderer.set_compositor_blur(surfaces.glass_blur_supported());
    if config.style.compositor_glass() && !surfaces.glass_blur_supported() {
        tracing::info!(
            target: "niri_xmb::glass",
            available = surfaces.glass_background_effect_available(),
            "compositor blur unavailable; glass falls back to the opaque material"
        );
    }
    let mut glass_memory = glass_memory::GlassMemory::load(&config);
    renderer.restore_ink(glass_memory.ink());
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
    let control_server =
        ipc::serve_with_subscriptions(control_tx, wake.handle(), Arc::clone(&subscriptions))?;

    let mut state = DaemonState::with_subscriptions(
        wait_for_snapshot(&snapshot_rx).unwrap_or_default(),
        Arc::clone(&subscriptions),
    );
    if let Some(service) = &gamepad {
        state.sync_gamepad_context(service, &surfaces);
    }
    publish_snapshot(&state.snapshot, &subscriptions, mirror.as_ref());

    let mut wait_timeout = Duration::ZERO;
    let mut niri_watchdog = NiriWatchdog::default();
    tracing::info!(
        config = %config_path.display(),
        background = %config.style.background,
        accent = %config.style.accent,
        "niri-xmb daemon started"
    );
    while state.running {
        if let Err(error) = surfaces.dispatch(&wake, wait_timeout) {
            tracing::warn!(%error, "Wayland dispatch failed");
            // Niri is the compositor too. Without its socket there is
            // nothing to reconnect to, so exit cleanly for the unit rather
            // than as a failure it would retry.
            if !niri::socket_exists() {
                state.running = false;
                break;
            }
            return Err(error).context("Wayland dispatch failed");
        }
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
            if let Some(service) = &gamepad {
                state.sync_gamepad_context(service, &surfaces);
            }
        }

        let now = Instant::now();
        state.now = now;
        niri_watchdog.observe(state.niri_health.event_stream_connected, now);
        if niri_watchdog.verdict(
            state.niri_health.event_stream_connected,
            niri::socket_exists(),
            now,
        ) == NiriLiveness::Gone
        {
            tracing::info!("Niri is gone; shutting down");
            state.running = false;
            break;
        }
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
            state.sync_gamepad_context(gamepad, &surfaces);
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
                state.sync_gamepad_context(gamepad, &surfaces);
            }
        }

        state.finish_input_phase(&mut surfaces, &mut renderer, &config)?;
        let animating = state.draw(&mut surfaces, &mut renderer, &config)?;
        if state.panel.mode() == PopupMode::Hidden && config.style.glass_enabled {
            glass_memory.save(renderer.remembered_ink());
            let stats = renderer.glass_stats();
            tracing::debug!(
                builds = stats.builds,
                mean_us = stats.mean_micros(),
                last_us = stats.last.as_secs_f64() * 1e6,
                "glass tile cost this session"
            );
        }
        // Wayland frame callbacks and producer wakeups drive the loop. Timers
        // only provide deadlines for animation/focus/peek state and a safety
        // fallback; settled input does not burn CPU in a fixed sleep loop.
        wait_timeout = state.next_wait(&config, animating, Instant::now());
    }

    // Niri may already be gone, so hiding is best effort: the control socket
    // and pad grab still have to be released, and the exit must stay success
    // for `Restart=on-failure` to leave the daemon stopped.
    if let Err(error) = surfaces.hide_all_popups() {
        tracing::debug!(%error, "failed to hide popups during shutdown");
    }
    // Hand a replacement daemon a clean device: release the pad grab before
    // the control socket disappears, or two daemons briefly own the pad.
    drop(keyboard_emitter);
    drop(gamepad);
    drop(control_server);
    Ok(())
}

/// Everything the daemon loop carries from one iteration to the next.
///
/// The UI, gamepad and control handlers all read and write the same state, so
/// it travels as one value instead of a dozen arguments that had to be kept in
/// the same order at every call site. Surfaces, the renderer, the config and
/// the Niri command sender stay separate: they are collaborators, not state.
struct DaemonState {
    subscriptions: Arc<subscribe::SubscriptionHub>,
    snapshot: Snapshot,
    niri_health: NiriHealth,
    drop_transactions: DropTransactionState,
    /// The preview a release committed, kept on screen until Niri confirms
    /// the move so the layout does not snap back and forward again.
    pinned_preview: Option<drag_preview::DragPreview>,
    panel: PanelState,
    bar_scrolls: HashMap<String, BarScrollState>,
    selection: Selection,
    gamepad_pointer_buttons: HashSet<u16>,
    gamepad_mode: GamepadMode,
    popup_was_open: bool,
    /// Focus changes we caused ourselves must not bounce back as a peek.
    peek_suppressed_until: Instant,
    /// The event loop's clock for this iteration. Core logic reads it here
    /// instead of calling `Instant::now` itself.
    now: Instant,
    focus: FocusWatcher,
    dirty: bool,
    running: bool,
}

impl DaemonState {
    #[cfg(test)]
    fn new(snapshot: Snapshot) -> Self {
        Self::with_subscriptions(snapshot, Arc::new(subscribe::SubscriptionHub::new()))
    }

    fn with_subscriptions(
        snapshot: Snapshot,
        subscriptions: Arc<subscribe::SubscriptionHub>,
    ) -> Self {
        Self {
            subscriptions,
            snapshot,
            niri_health: NiriHealth::default(),
            drop_transactions: DropTransactionState::default(),
            pinned_preview: None,
            panel: PanelState::default(),
            bar_scrolls: HashMap::new(),
            selection: Selection::default(),
            gamepad_pointer_buttons: HashSet::new(),
            gamepad_mode: GamepadMode::default(),
            popup_was_open: false,
            peek_suppressed_until: Instant::now(),
            now: Instant::now(),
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
        let deadline = self.trigger_peek(surfaces, renderer, config, pointer_live)?;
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
        renderer: &Renderer,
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
                renderer,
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
            renderer,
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
    fn follow_popup(
        &mut self,
        surfaces: &mut SurfaceManager,
        renderer: &Renderer,
        config: &Config,
    ) -> Result<bool> {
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
        let outputs = [active_output.clone()];
        let layouts = popup_layouts(renderer, &self.snapshot, config, &outputs);
        surfaces.show_popups_with(&outputs, PopupInput::FULL, true, &config.style, &layouts)?;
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
            let dirty = self.follow_popup(surfaces, renderer, config)?;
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

    fn sync_gamepad_context(&self, service: &gamepad::GamepadService, surfaces: &SurfaceManager) {
        let focus = self.snapshot.focused_window.and_then(|id| {
            self.snapshot
                .window(id)
                .map(|window| (id, window.app_id.clone()))
        });
        service.set_context(
            focus,
            input::gamepad_popup_owns_input(self.panel.mode(), surfaces.popup_has_keyboard_focus()),
        );
    }

    fn handle_default_controls(
        &mut self,
        service: Option<&gamepad::GamepadService>,
        enabled: Option<bool>,
    ) -> String {
        let Some(service) = service else {
            return "error: controller input is off\n".into();
        };
        let active = service.default_controls(enabled);
        self.gamepad_mode = service.mode();
        if enabled.is_some() {
            self.suppress_peek();
        }
        serde_json::json!({ "gamepad": { "default_controls": active } }).to_string() + "\n"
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
        self.dirty |= renderer.set_compositor_blur(surfaces.glass_blur_supported());

        // Animation targets are recomputed every iteration, not only on
        // redraw, so a settled UI stops requesting frames entirely.
        // The popup shows the move a release would make, or has just made and
        // Niri has yet to confirm, instead of the layout as it stands.
        if !self.drop_transactions.is_active() && self.pinned_preview.take().is_some() {
            self.dirty = true;
        }
        let live_preview = self
            .panel
            .press()
            .filter(|press| press.dragging)
            .and_then(|press| press.preview.as_ref())
            .or(self.pinned_preview.as_ref());
        let previewed = live_preview.and_then(|preview| preview.projected(&self.snapshot));
        let shown = previewed.as_ref().unwrap_or(&self.snapshot);
        let selection_visual = selection_visual(&self.selection, shown);
        let animating = renderer.update_animations(
            shown,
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

        let optical = config.style.glass_enabled
            && !config.style.glass_reduce_transparency
            && config.style.glass_backend == GlassBackend::Client;
        let frames = surfaces.refresh_backdrops(
            optical,
            if config.style.glass_refresh_hz > 0.0 {
                std::time::Duration::from_secs_f32(1.0 / config.style.glass_refresh_hz.min(120.0))
            } else {
                std::time::Duration::ZERO
            },
        );
        for output in surfaces.invalidated_backdrops() {
            self.dirty |= renderer.clear_backdrop(&output);
        }
        if !optical || self.panel.mode() == PopupMode::Hidden || !surfaces.backdrops_available() {
            self.dirty |= renderer.clear_backdrops();
        }
        for (output, backdrop) in frames {
            renderer.set_backdrop(output, backdrop);
            self.dirty = true;
        }
        // A dragged panel or a cursor re-anchor moves the panel-sized visual
        // surface without reopening it.
        if config.style.compositor_glass() && !self.panel.outputs().is_empty() {
            let mut layouts = HashMap::new();
            for output in self.panel.outputs() {
                if let Some(frame) = renderer.popup_frame(output, &self.snapshot, config) {
                    layouts.insert(output.clone(), frame);
                }
            }
            surfaces.set_popup_layouts(&layouts)?;
        }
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
                            target_workspace: press
                                .preview
                                .as_ref()
                                .and_then(|preview| preview.target_workspace),
                            insert: press.preview.as_ref().and_then(|preview| {
                                let DropTarget::WorkspaceInsert { output, index } = &preview.target
                                else {
                                    return None;
                                };
                                Some(render::InsertVisual {
                                    output: output.clone(),
                                    index: *index,
                                })
                            }),
                            invalid: press
                                .preview
                                .as_ref()
                                .is_some_and(|preview| preview.invalid()),
                        })
                    });
                for surface in &surface_infos {
                    // A None result means the surface is already blank.
                    // Bars keep the canonical layout; only the popup previews.
                    let surface_snapshot = match surface.kind {
                        SurfaceKind::Popup | SurfaceKind::PopupVisual(_) => shown,
                        SurfaceKind::Bar(_) => &self.snapshot,
                    };
                    if let Some(frame) = renderer.render(
                        surface,
                        surface_snapshot,
                        config,
                        drag.as_ref(),
                        selection_visual.as_ref(),
                    ) {
                        surfaces.present(surface.id, frame.pixels, frame.damage)?;
                    }
                }
                if panel_input_rect_wanted {
                    // Visual surfaces own the hit zones; publish the input
                    // region after every surface has rendered this frame.
                    for surface in &surface_infos {
                        if surface.kind != SurfaceKind::Popup {
                            continue;
                        }
                        if let Some(rect) =
                            renderer.panel_input_rect(surface.id, surface.width, surface.height)
                        {
                            surfaces.set_popup_input_rect(surface.id, rect)?;
                        }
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
    renderer: &Renderer,
    visible: &mut HashSet<String>,
    input: PopupInput,
    mode: PopupMode,
) -> Result<()> {
    let outputs = popup_output_targets(snapshot, config);
    let capture_outside = popup_capture_outside(config, mode, input);
    let layouts = popup_layouts(renderer, snapshot, config, &outputs);
    surfaces.show_popups_with(&outputs, input, capture_outside, &config.style, &layouts)?;
    visible.clear();
    visible.extend(outputs);
    Ok(())
}

/// Panel-sized visual geometry for every output about to be shown.
fn popup_layouts(
    renderer: &Renderer,
    snapshot: &Snapshot,
    config: &Config,
    outputs: &[String],
) -> HashMap<String, crate::render::PopupFrame> {
    if !config.style.compositor_glass() {
        return HashMap::new();
    }
    outputs
        .iter()
        .filter_map(|output| {
            renderer
                .popup_frame(output, snapshot, config)
                .map(|frame| (output.clone(), frame))
        })
        .collect()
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

    pub(crate) fn protocol_snapshot() -> Snapshot {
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

    #[test]
    fn a_healthy_daemon_on_the_same_build_is_left_running() {
        let status = serde_json::json!({
            "daemon": {
                "version": ipc::daemon_version(),
                "build_id": ipc::daemon_build_id(),
            },
            "niri": { "event_stream_connected": true },
        })
        .to_string();

        let identity = DaemonIdentity::parse(&status).expect("daemon status");
        assert_eq!(identity.takeover_reason(), None);
    }

    #[test]
    fn a_daemon_with_a_lost_event_stream_is_replaced() {
        let status = serde_json::json!({
            "daemon": {
                "version": ipc::daemon_version(),
                "build_id": ipc::daemon_build_id(),
            },
            "niri": { "event_stream_connected": false },
        })
        .to_string();

        let identity = DaemonIdentity::parse(&status).expect("daemon status");
        assert_eq!(
            identity.takeover_reason(),
            Some("its Niri event stream is down")
        );
    }

    #[test]
    fn a_daemon_from_another_build_is_replaced() {
        let status = serde_json::json!({
            "daemon": {
                "version": "0.0.0",
                "build_id": "0000000000000000",
            },
            "niri": { "event_stream_connected": true },
        })
        .to_string();

        let identity = DaemonIdentity::parse(&status).expect("daemon status");
        assert_eq!(
            identity.takeover_reason(),
            Some("it runs a different build")
        );

        // A pre-identity daemon reports no build at all; it is not current.
        let status = serde_json::json!({
            "niri": { "event_stream_connected": true },
        })
        .to_string();
        let identity = DaemonIdentity::parse(&status).expect("daemon status");
        assert_eq!(
            identity.takeover_reason(),
            Some("it runs a different build")
        );
    }

    #[test]
    fn a_non_daemon_status_is_not_parsed() {
        assert!(DaemonIdentity::parse("not json").is_none());
        assert!(DaemonIdentity::parse("{}").is_none());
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

    pub(crate) fn window(id: u64, column: usize) -> WindowModel {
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
    pub(crate) fn workspace(id: u64, count: usize, active: usize) -> WorkspaceModel {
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

    pub(crate) fn snapshot() -> Snapshot {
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

    #[test]
    fn input_border_tracks_armed_input_not_passive_peek_visibility() {
        assert!(!panel_input_active(PopupMode::Hidden, false));
        assert!(!panel_input_active(PopupMode::Peek, true));
        assert!(!panel_input_active(PopupMode::PeekArmed, false));
        assert!(panel_input_active(PopupMode::PeekArmed, true));
        assert!(panel_input_active(PopupMode::Manual, false));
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
    fn peek_defaults_on_and_respects_enabled() {
        let mut config = Config::default();
        let snapshot = snapshot();
        assert!(config.peek.enabled, "peek defaults on");
        assert!(!peek_should_skip(&config, &snapshot, PopupMode::Hidden));
        config.peek.enabled = false;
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
}
