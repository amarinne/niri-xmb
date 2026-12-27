//! Deterministic daemon state machine, decoupled from Wayland and the ambient clock.
//!
//! All time reads arrive via `self.now` (set once per event-loop iteration by
//! `main.rs`) or an explicit `now: Instant` parameter. Surface operations flow
//! through [`SurfaceSink`], allowing seeded deterministic simulation tests to
//! drive the full event loop offline.

use crate::config::{Config, GamepadMode, NavigationMode, PopupOutputs, PopupSurfaceMode};
use crate::drag_preview::DragPreview;
use crate::drop_transaction::{DropOutcome, DropTransactionState};
use crate::focus::{FOCUS_SETTLE, FocusVerdict, FocusWatcher, navigated_between};
use crate::gamepad::GamepadService;
use crate::mirror;
use crate::model::Snapshot;
use crate::niri::{NiriCommand, NiriHealth, NiriRequest, SnapshotUpdate};
use crate::panel::{
    PanelState, PopupMode, PressTarget, gamepad_popup_owns_input, panel_input_active,
};
use crate::render::Renderer;
use crate::selection::{
    Selection, normalize as normalize_selection, reset as reset_selection, selected_window,
    selected_workspace, visual as selection_visual,
};
use crate::status::publish_snapshot;
use crate::subscribe::SubscriptionHub;
use crate::surface_sink::SurfaceSink;
use anyhow::Result;
use niri_xmb::surface::{PopupInput, SurfaceKind};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long after niri-xmb moves focus itself that the resulting snapshot is
/// treated as our own echo rather than as external navigation.
pub(crate) const SELF_FOCUS_GRACE: Duration = Duration::from_millis(400);

/// Time for Niri to report where focus went after a display disappeared.
pub(crate) const POPUP_LOST_GRACE: Duration = Duration::from_millis(500);

/// Keep a bar wheel burst on its queued workspace target while Niri catches
/// up. Without this, each high-resolution packet starts from an old snapshot
/// and can focus the wrong workspace.
pub(crate) const BAR_SCROLL_TARGET_GRACE: Duration = Duration::from_millis(500);

/// Adjacent high-resolution packets identify the free-spinning wheel. A
/// ratchet click arrives after this gap and must not be rate limited.
pub(crate) const FREE_SPIN_PACKET_GAP: Duration = Duration::from_millis(30);

/// Keep free-spin classification briefly after its last rapid packet.
pub(crate) const FREE_SPIN_IDLE: Duration = Duration::from_millis(140);

pub(crate) const BTN_LEFT: u32 = 272;

/// Last workspace or window requested by a rapid control cycle on one output.
#[derive(Debug, Clone, Copy)]
pub(crate) struct QueuedCycleTarget {
    pub(crate) id: u64,
    pub(crate) at: Instant,
}

/// Last workspace requested by wheel input on one output.
#[derive(Default)]
pub(crate) struct BarScrollState {
    pub(crate) target_workspace: Option<u64>,
    pub(crate) last_step_at: Option<Instant>,
    pub(crate) hovered_workspace: Option<u64>,
    pub(crate) last_packet_at: Option<Instant>,
    pub(crate) free_spin_until: Option<Instant>,
}

/// The soonest of everything the loop is waiting for.
///
/// Six hand-written `min` calls used to do this, so a new deadline that
/// forgot to add a seventh produced not a crash but a silent 250 ms
/// latency bug. Register them all here instead.
pub(crate) struct Deadlines {
    wait: Duration,
    now: Instant,
}

impl Deadlines {
    pub(crate) fn new(idle: Duration, now: Instant) -> Self {
        Self { wait: idle, now }
    }

    /// Wait no longer than until `deadline`.
    pub(crate) fn at(&mut self, deadline: Instant) {
        self.wait = self.wait.min(deadline.saturating_duration_since(self.now));
    }

    /// Wait no longer than `total` measured from `since`.
    pub(crate) fn after(&mut self, since: Instant, total: Duration) {
        self.wait = self
            .wait
            .min(total.saturating_sub(self.now.saturating_duration_since(since)));
    }

    pub(crate) fn wait(self) -> Duration {
        self.wait
    }
}

/// Everything the daemon loop carries from one iteration to the next.
///
/// The UI, gamepad and control handlers all read and write the same state, so
/// it travels as one value instead of a dozen arguments that had to be kept in
/// the same order at every call site. Surfaces, the renderer, the config and
/// the Niri command sender stay separate: they are collaborators, not state.
pub(crate) struct DaemonCore {
    pub(crate) subscriptions: Arc<SubscriptionHub>,
    pub(crate) snapshot: Snapshot,
    pub(crate) event_epoch: u64,
    pub(crate) niri_health: NiriHealth,
    pub(crate) drop_transactions: DropTransactionState,
    /// The preview a release committed, kept on screen until Niri confirms
    /// the move so the layout does not snap back and forward again.
    pub(crate) pinned_preview: Option<DragPreview>,
    pub(crate) panel: PanelState,
    /// Since when the open panel has had no surface to show on.
    popup_lost_since: Option<Instant>,
    /// An automatic close that waits for the pressed button to come up.
    close_on_release: bool,
    pub(crate) bar_scrolls: HashMap<String, BarScrollState>,
    pub(crate) cycle_workspace_targets: HashMap<String, QueuedCycleTarget>,
    pub(crate) cycle_window_targets: HashMap<String, QueuedCycleTarget>,
    pub(crate) selection: Selection,
    pub(crate) gamepad_pointer_buttons: HashSet<u16>,
    pub(crate) gamepad_mode: GamepadMode,
    /// Focus changes we caused ourselves must not bounce back as a peek.
    pub(crate) peek_suppressed_until: Instant,
    /// The event loop's clock for this iteration. Core logic reads it here
    /// instead of calling `Instant::now` itself.
    pub(crate) now: Instant,
    pub(crate) focus: FocusWatcher,
    snapshot_publish_pending: bool,
    last_published_popup: Option<String>,
    pub(crate) dirty: bool,
    dirty_surfaces: HashSet<usize>,
    known_surfaces: HashSet<usize>,
    /// Popup surfaces that have shown a frame in this session.
    shown_popups: HashSet<usize>,
    pub(crate) running: bool,
}

impl DaemonCore {
    #[cfg(test)]
    pub(crate) fn new(snapshot: Snapshot, now: Instant) -> Self {
        Self::with_subscriptions(snapshot, Arc::new(SubscriptionHub::new()), now)
    }

    pub(crate) fn with_subscriptions(
        snapshot: Snapshot,
        subscriptions: Arc<SubscriptionHub>,
        now: Instant,
    ) -> Self {
        let focus = FocusWatcher::from_snapshot(&snapshot);
        Self {
            subscriptions,
            snapshot,
            event_epoch: 0,
            niri_health: NiriHealth::default(),
            drop_transactions: DropTransactionState::default(),
            pinned_preview: None,
            panel: PanelState::default(),
            popup_lost_since: None,
            close_on_release: false,
            bar_scrolls: HashMap::new(),
            cycle_workspace_targets: HashMap::new(),
            cycle_window_targets: HashMap::new(),
            selection: Selection::default(),
            gamepad_pointer_buttons: HashSet::new(),
            gamepad_mode: GamepadMode::default(),
            peek_suppressed_until: now,
            now,
            focus,
            snapshot_publish_pending: false,
            last_published_popup: None,
            dirty: true,
            dirty_surfaces: HashSet::new(),
            known_surfaces: HashSet::new(),
            shown_popups: HashSet::new(),
            running: true,
        }
    }

    /// We just moved Niri's focus, so the event it sends back is our own echo.
    pub(crate) fn suppress_peek(&mut self) {
        self.peek_suppressed_until = self.now + SELF_FOCUS_GRACE;
    }

    /// Close any open popup atomically: hide its Wayland surfaces, drop its
    /// session and tracked press, clear offsets/staging, and suppress peek echo.
    pub(crate) fn close_popup<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        renderer: &mut Renderer,
    ) -> Result<()> {
        let was_open = self.panel.is_open();
        surfaces.hide_all_popups()?;
        self.panel.close();
        self.close_on_release = false;
        self.shown_popups.clear();
        if was_open {
            // A drop still waiting for Niri belongs to the session that ends
            // here, so its confirmation must not close the next one.
            self.drop_transactions.keep_popup_on_confirm();
            renderer.clear_popup_offsets();
            self.selection.clear_session();
            self.suppress_peek();
        }
        Ok(())
    }

    /// Close the popup for a reason other than user input. A press in progress
    /// finishes first: the release resolves the click or drag, then
    /// [`Self::finish_input_phase`] closes.
    fn close_popup_when_idle<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        renderer: &mut Renderer,
    ) -> Result<()> {
        if self.panel.is_open() && self.panel.is_pressed() {
            self.close_on_release = true;
            return Ok(());
        }
        self.close_popup(surfaces, renderer)
    }

    /// Close a popup the user did not close, leaving a bar drag alone.
    ///
    /// A click on a peek overlay promotes it, and a panel that lost its surface
    /// already cancelled its own press, so a window press here is from a bar.
    fn dismiss_popup<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        renderer: &mut Renderer,
    ) -> Result<()> {
        let bar_press = self
            .panel
            .take_press()
            .filter(|press| matches!(press.target, PressTarget::Window { .. }));
        self.close_popup(surfaces, renderer)?;
        if let Some(press) = bar_press {
            self.panel.begin_press(press);
        }
        self.dirty = true;
        Ok(())
    }

    /// Apply one event-stream snapshot update together with its reconnect epoch.
    pub(crate) fn sync_snapshot_update<S: SurfaceSink>(
        &mut self,
        update: SnapshotUpdate,
        config: &Config,
        surfaces: &mut S,
        renderer: &mut Renderer,
    ) -> Result<()> {
        self.event_epoch = update.event_epoch;
        self.sync_snapshot(update.snapshot, config, surfaces, renderer)
    }

    /// Apply a snapshot from Niri and keep the panel in sync with it.
    ///
    /// Publishing is deferred to [`Self::flush_snapshot_publish`] so a burst of
    /// compositor snapshots serializes and mirrors once at the newest frame.
    pub(crate) fn sync_snapshot<S: SurfaceSink>(
        &mut self,
        next: Snapshot,
        config: &Config,
        surfaces: &mut S,
        renderer: &mut Renderer,
    ) -> Result<()> {
        let previous = std::mem::replace(&mut self.snapshot, next);
        self.drop_transactions.observe_snapshot(&self.snapshot);
        self.snapshot_publish_pending = true;
        normalize_selection(&mut self.selection, &self.snapshot);
        let changed = self.focus.observe(&self.snapshot, self.now);
        if changed {
            let external = self.now >= self.peek_suppressed_until;
            if should_close_on_external_focus_change(
                config,
                self.panel.mode(),
                self.now,
                self.peek_suppressed_until,
            ) {
                self.close_popup_when_idle(surfaces, renderer)?;
            }
            if external {
                // Whatever the popup is showing, it now shows where Niri
                // actually is. Peek and the interactive panel behave as one
                // thing here: an external move re-syncs both, so the panel
                // never sits on a stale workspace while Niri has moved on.
                // A pick queued for Enter is the exception: only a workspace
                // switch replaces it, not a window that opened or closed.
                let queued_pick = self.panel.mode() == PopupMode::Manual
                    && config.behavior.navigation == NavigationMode::Deferred
                    && self.selection.is_staged();
                if !queued_pick || navigated_between(&previous, &self.snapshot) {
                    reset_selection(&mut self.selection, &self.snapshot);
                }
                self.cycle_workspace_targets.clear();
                self.cycle_window_targets.clear();
            }
        }
        self.prune_cycle_targets();
        self.dirty = true;
        Ok(())
    }

    fn prune_cycle_targets(&mut self) {
        let now = self.now;
        let snapshot = &self.snapshot;
        self.cycle_workspace_targets.retain(|output, queued| {
            if now.duration_since(queued.at) >= BAR_SCROLL_TARGET_GRACE {
                return false;
            }
            let Some(model) = snapshot.outputs.get(output) else {
                return false;
            };
            let Some(workspace) = model.workspaces.iter().find(|ws| ws.id == queued.id) else {
                return false;
            };
            !workspace.active
        });
        self.cycle_window_targets.retain(|output, queued| {
            if now.duration_since(queued.at) >= BAR_SCROLL_TARGET_GRACE {
                return false;
            }
            let Some(model) = snapshot.outputs.get(output) else {
                return false;
            };
            let Some(workspace) = model
                .workspaces
                .iter()
                .find(|ws| ws.active)
                .or_else(|| model.workspaces.first())
            else {
                return false;
            };
            if !workspace.windows().any(|window| window.id == queued.id) {
                return false;
            }
            snapshot.focused_window != Some(queued.id) && workspace.active_window != Some(queued.id)
        });
    }

    /// Publish the newest synced snapshot once to subscribers and the mirror.
    pub(crate) fn flush_snapshot_publish(
        &mut self,
        subscriptions: &SubscriptionHub,
        mirror: Option<&mirror::SnapshotMirror>,
    ) -> bool {
        if !self.snapshot_publish_pending {
            return false;
        }
        self.snapshot_publish_pending = false;
        publish_snapshot(&self.snapshot, self.event_epoch, subscriptions, mirror);
        true
    }

    /// Publish popup visibility, mode, and selection whenever it changes.
    pub(crate) fn flush_popup_publish(&mut self, subscriptions: &SubscriptionHub) -> bool {
        let body = self.popup_state_json();
        if self.last_published_popup.as_deref() == Some(body.as_str()) {
            return false;
        }
        subscriptions.publish_popup(&body);
        self.last_published_popup = Some(body);
        true
    }

    /// Drop transactions whose confirmation will never arrive, closing the
    /// popup only when a drop with `close_on_drop` confirms.
    pub(crate) fn reconcile_drops<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        renderer: &mut Renderer,
    ) -> Result<()> {
        if let Some(finished) = self.drop_transactions.reconcile(
            &self.snapshot,
            self.niri_health.event_stream_connected,
            self.now,
        ) {
            if self.pinned_preview.take().is_some() {
                self.dirty = true;
            }
            if finished.outcome == DropOutcome::Confirmed
                && finished.close_popup_on_confirm
                && self.panel.is_open()
            {
                self.close_popup_when_idle(surfaces, renderer)?;
                self.dirty = true;
            }
        }
        Ok(())
    }

    /// Raise (or extend) the passive peek overlay after Niri focus moved.
    pub(crate) fn raise_peek<S: SurfaceSink>(
        &mut self,
        config: &Config,
        surfaces: &mut S,
        renderer: &mut Renderer,
    ) -> Result<()> {
        if self.focus.settle(&self.snapshot, self.now) != Some(FocusVerdict::Navigated)
            || self.now < self.peek_suppressed_until
        {
            return Ok(());
        }
        let was_hidden = self.panel.mode() == PopupMode::Hidden;
        if was_hidden {
            renderer.clear_popup_offsets();
        }
        let pointer_live = self.panel.peek_pointer_live();
        self.trigger_peek(surfaces, config, pointer_live)?;
        if was_hidden && self.panel.mode() == PopupMode::Peek && config.peek.pointer_takeover {
            self.panel.arm_peek_pointer(
                self.now + Duration::from_millis(config.peek.click_through_delay_ms),
            );
        }
        self.dirty = true;
        Ok(())
    }

    /// Show the peek overlay for the current focus, if it should show at all.
    ///
    /// A manual popup always wins: peek never steals a session the user is
    /// driving.
    fn trigger_peek<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        config: &Config,
        pointer_live: bool,
    ) -> Result<()> {
        if peek_should_skip(config, &self.snapshot, self.panel.mode())
            || self.now < self.peek_suppressed_until
        {
            return Ok(());
        }
        // The user is moving the overlay by its border. Leave it in the hand.
        if self
            .panel
            .press()
            .is_some_and(|press| matches!(press.target, PressTarget::PopupMove { .. }))
        {
            return Ok(());
        }
        // Showing a surface costs a blocking Wayland roundtrip, so while
        // already peeking only re-show when focus actually moved to a
        // different monitor.
        let targets = popup_output_targets(&self.snapshot, config);
        let same_outputs = targets.len() == self.panel.outputs().len()
            && targets
                .iter()
                .all(|output| self.panel.outputs().contains(output));
        let countdown = self.now + Duration::from_millis(config.peek.duration_ms.max(1));
        // The pointer rests on a surface that is about to go away. It holds
        // nothing on the next display, and no leave will arrive to say so.
        if self
            .panel
            .outputs()
            .iter()
            .any(|output| !targets.contains(output))
        {
            self.panel.disarm_peek(countdown);
        }
        // The pointer owns the countdown while it rests on the panel.
        let deadline = (self.panel.mode() != PopupMode::PeekArmed).then_some(countdown);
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
            let visible = show_popup(surfaces, &self.snapshot, config, input, mode)?;
            self.panel.open_peek(visible, deadline);
        } else {
            self.panel.set_peek_deadline(deadline);
        }
        reset_selection(&mut self.selection, &self.snapshot);
        Ok(())
    }

    /// Take the overlay off screen once its countdown is up, or the overview
    /// opens.
    pub(crate) fn expire_peek<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        renderer: &mut Renderer,
    ) -> Result<()> {
        // Guarded on Peek: a manual session must never inherit this expiry.
        // The overview opening counts as an expiry, so an overlay already up
        // gets out of the way immediately.
        // An armed overlay has no deadline to reach: the pointer resting on it
        // holds it open. The overview still clears it either way.
        if self.panel.mode().is_peek()
            && (self.snapshot.overview_open
                || (self.panel.mode() == PopupMode::Peek
                    && peek_deadline_reached(
                        self.panel.peek_deadline(),
                        self.focus.pending_since(),
                        self.now,
                    )))
        {
            self.dismiss_popup(surfaces, renderer)?;
        }
        Ok(())
    }

    /// Close a panel that no longer has a surface on any of its outputs.
    ///
    /// Unplugging or power-cycling a display destroys the panel's surface. The
    /// session would otherwise stay open unseen: the next toggle would only
    /// close it, and peek would stay off until then. The grace lets a
    /// follow-active panel move to the output focus lands on instead.
    pub(crate) fn close_lost_popup<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        renderer: &mut Renderer,
        config: &Config,
    ) -> Result<()> {
        let on_screen = !self.panel.is_open()
            || surfaces.surfaces().iter().any(|surface| {
                surface.kind == SurfaceKind::Popup && self.panel.outputs().contains(&surface.output)
            });
        if on_screen {
            self.popup_lost_since = None;
            return Ok(());
        }
        let since = *self.popup_lost_since.get_or_insert(self.now);
        if self.now.duration_since(since) >= popup_lost_grace(config) {
            tracing::info!(outputs = ?self.panel.outputs(), "panel lost its outputs; closing it");
            self.popup_lost_since = None;
            self.dismiss_popup(surfaces, renderer)?;
        }
        Ok(())
    }

    /// Hand the overlay to the pointer once the grace has passed. It keeps
    /// the panel rectangle only, and never the keyboard, so everything
    /// outside the panel — and every keybind — behaves as before.
    pub(crate) fn take_peek_pointer<S: SurfaceSink>(&mut self, surfaces: &mut S) -> Result<()> {
        if let Some(at) = self.panel.peek_pointer_at()
            && self.panel.mode().is_peek()
            && self.now >= at
        {
            self.panel.take_peek_pointer();
            surfaces.set_popup_input(PopupInput::POINTER, false)?;
            self.dirty = true;
        }
        Ok(())
    }

    pub(crate) fn release_pointer_buttons<S: SurfaceSink>(&mut self, surfaces: &mut S) {
        for button in self.gamepad_pointer_buttons.drain() {
            surfaces.pointer_button(u32::from(button), false);
        }
    }

    pub(crate) fn show_manual_popup<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        renderer: &mut Renderer,
        config: &Config,
    ) -> Result<()> {
        let was_manual = self.panel.mode() == PopupMode::Manual;
        // A peek the user dragged stays where they put it when promoted.
        if !self.panel.is_open() {
            renderer.clear_popup_offsets();
        }
        self.close_on_release = false;
        let visible = show_popup(
            surfaces,
            &self.snapshot,
            config,
            PopupInput::FULL,
            PopupMode::Manual,
        )?;
        // Showing an open panel again keeps a pick queued for Enter. Otherwise
        // the selection starts from where Niri is.
        let keep_pick = was_manual
            && *self.panel.outputs() == visible
            && config.behavior.navigation == NavigationMode::Deferred
            && self.selection.is_staged();
        // Taking control cancels the peek countdown.
        self.panel.open_manual(visible);
        if !keep_pick {
            reset_selection(&mut self.selection, &self.snapshot);
        }
        Ok(())
    }

    pub(crate) fn hide<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        renderer: &mut Renderer,
    ) -> Result<()> {
        self.close_popup(surfaces, renderer)
    }

    /// Move an open manual panel onto the output focus just landed on, after
    /// the configured delay.
    fn follow_popup<S: SurfaceSink>(&mut self, surfaces: &mut S, config: &Config) -> Result<bool> {
        if !self.panel.is_open()
            || config.popup.surface_mode != PopupSurfaceMode::FollowActive
            || config.popup.outputs == PopupOutputs::All
            || self.panel.is_pressed()
        {
            self.panel.set_follow_candidate(None);
            return Ok(false);
        }

        let Some(active_output) = self.snapshot.focused_output().map(str::to_string) else {
            self.panel.set_follow_candidate(None);
            return Ok(false);
        };
        if self.panel.outputs().contains(&active_output) {
            self.panel.set_follow_candidate(None);
            return Ok(false);
        }

        match self.panel.follow_candidate() {
            Some((output, since)) if output == &active_output => {
                if self.now.duration_since(*since)
                    < Duration::from_millis(config.popup.follow_delay_ms)
                {
                    return Ok(false);
                }
            }
            _ => {
                self.panel
                    .set_follow_candidate(Some((active_output, self.now)));
                return Ok(false);
            }
        }

        let active_output = self
            .panel
            .take_follow_candidate()
            .map(|(output, _)| output)
            .unwrap_or(active_output);
        let capture_outside = popup_capture_outside(config, PopupMode::Manual, PopupInput::FULL);
        surfaces.show_popups(std::slice::from_ref(&active_output), capture_outside)?;
        self.panel.set_manual_output(active_output.clone());
        self.selection.select_output(active_output, &self.snapshot);
        Ok(true)
    }

    /// Run a close that waited for a release, release gamepad pointer state, and
    /// follow focus, once input is drained.
    pub(crate) fn finish_input_phase<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        renderer: &mut Renderer,
        config: &Config,
    ) -> Result<()> {
        if self.close_on_release && !self.panel.is_pressed() {
            self.close_popup(surfaces, renderer)?;
            self.dirty = true;
        }
        if self.panel.mode() == PopupMode::Manual {
            self.release_pointer_buttons(surfaces);
            let dirty = self.follow_popup(surfaces, config)?;
            self.dirty |= dirty;
        }
        Ok(())
    }

    pub(crate) fn sync_gamepad_context<S: SurfaceSink>(
        &self,
        service: &GamepadService,
        surfaces: &S,
    ) {
        let focus = self.snapshot.focused_window.and_then(|id| {
            self.snapshot
                .window(id)
                .map(|window| (id, window.app_id.clone()))
        });
        service.set_context(
            focus,
            gamepad_popup_owns_input(self.panel.mode(), surfaces.popup_has_keyboard_focus()),
        );
    }

    pub(crate) fn handle_default_controls(
        &mut self,
        service: Option<&GamepadService>,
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
    pub(crate) fn draw<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        renderer: &mut Renderer,
        config: &Config,
    ) -> Result<bool> {
        // The accent means XMB has an active input mode. An armed peek has
        // claimed the pointer region, but normal peek remains passive.
        self.dirty |= renderer.set_panel_input_active(panel_input_active(
            self.panel.mode(),
            self.panel.peek_pointer_live(),
        ));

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
            .and_then(|press| press.window_preview())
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
        // In manual mode without outside capture, Wayland restricts pointer
        // input to `input_rect`, so publishing the panel rect keeps pointer
        // events active inside the panel while letting outside clicks pass through.
        let panel_input_rect_wanted = match self.panel.mode() {
            PopupMode::Manual => !config.behavior.close_on_outside_click,
            PopupMode::Peek | PopupMode::PeekArmed => config.peek.pointer_takeover,
            PopupMode::Hidden => false,
        };

        let surface_infos = surfaces.surfaces();
        renderer.retain_surfaces(&surface_infos);
        let live_ids: HashSet<usize> = surface_infos.iter().map(|surface| surface.id).collect();
        self.dirty_surfaces.retain(|id| live_ids.contains(id));
        self.known_surfaces.retain(|id| live_ids.contains(id));
        self.shown_popups.retain(|id| live_ids.contains(id));
        // Niri reports a pointer resting on a new surface before it sends the
        // surface's first frame callback. Once that is back, any enter is the
        // pointer arriving later, and a panel on screen must not move to it.
        for surface in &surface_infos {
            if surface.frame_ready && self.shown_popups.contains(&surface.id) {
                renderer.keep_popup_origin(&surface.output);
            }
        }
        if self.dirty {
            self.dirty_surfaces.extend(live_ids.iter().copied());
            self.dirty = false;
        }
        for surface in &surface_infos {
            if self.known_surfaces.insert(surface.id) {
                self.dirty_surfaces.insert(surface.id);
            }
        }

        if !self.dirty_surfaces.is_empty() {
            let drag = self.panel.press().and_then(|press| press.drag_visual());
            for surface in &surface_infos {
                if !self.dirty_surfaces.contains(&surface.id) {
                    continue;
                }
                if !(surface.configured && surface.frame_ready) {
                    continue;
                }
                // A None result means the surface is already blank.
                // Bars keep the canonical layout; only the popup previews.
                let surface_snapshot = if surface.kind == SurfaceKind::Popup {
                    shown
                } else {
                    &self.snapshot
                };
                let mut presented = true;
                if let Some(frame) = renderer.render(
                    surface,
                    surface_snapshot,
                    config,
                    drag.as_ref(),
                    selection_visual.as_ref(),
                ) {
                    presented = surfaces.present(surface.id, frame.pixels, frame.damage)?;
                    if presented && surface.kind == SurfaceKind::Popup {
                        self.shown_popups.insert(surface.id);
                    }
                }
                if surface.kind == SurfaceKind::Popup
                    && panel_input_rect_wanted
                    && let Some(rect) =
                        renderer.panel_input_rect(surface.id, surface.width, surface.height)
                {
                    surfaces.set_popup_input_rect(surface.id, rect)?;
                }
                if presented {
                    self.dirty_surfaces.remove(&surface.id);
                }
            }
        }
        Ok(animating)
    }

    /// The soonest deadline the loop has to wake for.
    pub(crate) fn next_wait(&self, config: &Config, animating: bool, now: Instant) -> Duration {
        let idle = if animating || self.dirty {
            Duration::from_millis(16)
        } else if !self.niri_health.event_stream_connected {
            Duration::from_millis(250)
        } else {
            Duration::from_secs(60)
        };
        let mut deadlines = Deadlines::new(idle, now);
        if let Some(since) = self.focus.pending_since() {
            deadlines.after(since, FOCUS_SETTLE);
        }
        if let Some(deadline) = self.panel.peek_deadline() {
            deadlines.at(deadline);
        }
        if let Some(at) = self.panel.peek_pointer_at() {
            deadlines.at(at);
        }
        if let Some((_, since)) = self.panel.follow_candidate() {
            deadlines.after(*since, Duration::from_millis(config.popup.follow_delay_ms));
        }
        if let Some(since) = self.popup_lost_since {
            deadlines.after(since, popup_lost_grace(config));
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
    pub(crate) fn follow_selection(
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

/// How long an open panel may go without a surface before it closes.
fn popup_lost_grace(config: &Config) -> Duration {
    let follow = match config.popup.surface_mode {
        PopupSurfaceMode::FollowActive => config.popup.follow_delay_ms,
        _ => 0,
    };
    POPUP_LOST_GRACE + Duration::from_millis(follow)
}

/// Whether a focus change should be ignored rather than raising a peek overlay.
///
/// Peek stays out of the way of anything that already covers the same ground:
/// a session the user is driving, and Niri's own full-screen overview.
pub(crate) fn peek_should_skip(config: &Config, snapshot: &Snapshot, mode: PopupMode) -> bool {
    !config.peek.enabled || mode == PopupMode::Manual || snapshot.overview_open
}

/// Keep an existing peek visible while a focus event burst settles.
///
/// The settled event can extend the peek deadline. Hiding during the settle
/// window causes a visible close-and-reopen flicker between hotkey moves.
pub(crate) fn peek_deadline_reached(
    deadline: Option<Instant>,
    pending_focus_since: Option<Instant>,
    now: Instant,
) -> bool {
    pending_focus_since.is_none() && deadline.is_some_and(|deadline| now >= deadline)
}

/// Outputs the popup should occupy for the current focus and configuration.
pub(crate) fn popup_output_targets(snapshot: &Snapshot, config: &Config) -> Vec<String> {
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

pub(crate) fn should_close_on_external_focus_change(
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
pub(crate) fn popup_capture_outside(config: &Config, mode: PopupMode, input: PopupInput) -> bool {
    config.behavior.close_on_outside_click && mode == PopupMode::Manual && input.pointer
}

pub(crate) fn should_close_manual_outside(
    config: &Config,
    mode: PopupMode,
    press_active: bool,
) -> bool {
    config.behavior.close_on_outside_click && mode == PopupMode::Manual && !press_active
}

pub(crate) fn should_replay_outside_click(config: &Config) -> bool {
    config.behavior.replay_outside_click
}

pub(crate) fn show_popup<S: SurfaceSink>(
    surfaces: &mut S,
    snapshot: &Snapshot,
    config: &Config,
    input: PopupInput,
    mode: PopupMode,
) -> Result<HashSet<String>> {
    let outputs = popup_output_targets(snapshot, config);
    let capture_outside = popup_capture_outside(config, mode, input);
    surfaces.show_popups_with(&outputs, input, capture_outside)?;
    Ok(outputs.into_iter().collect())
}

pub(crate) fn submit_niri_command(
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
    use crate::test_fixtures::snapshot;
    use niri_xmb::surface::{DamageRect, SurfaceInfo};

    struct DualSurfaceSink {
        surfaces: Vec<SurfaceInfo>,
        presented: Vec<usize>,
        input_rects: Vec<(usize, DamageRect)>,
    }

    impl SurfaceSink for DualSurfaceSink {
        fn surfaces(&self) -> Vec<SurfaceInfo> {
            self.surfaces.clone()
        }

        fn popup_has_keyboard_focus(&self) -> bool {
            false
        }

        fn cursor_restore_available(&self) -> bool {
            false
        }

        fn show_popups(&mut self, _outputs: &[String], _capture_outside: bool) -> Result<()> {
            Ok(())
        }

        fn show_popups_with(
            &mut self,
            _outputs: &[String],
            _input: PopupInput,
            _capture_outside: bool,
        ) -> Result<()> {
            Ok(())
        }

        fn set_popup_input(&mut self, _input: PopupInput, _capture_outside: bool) -> Result<()> {
            Ok(())
        }

        fn set_popup_input_rect(&mut self, surface_id: usize, rect: DamageRect) -> Result<()> {
            self.input_rects.push((surface_id, rect));
            Ok(())
        }

        fn hide_all_popups(&mut self) -> Result<()> {
            Ok(())
        }

        fn present(
            &mut self,
            surface_id: usize,
            _pixels: &[u8],
            _current_damage: Option<DamageRect>,
        ) -> Result<bool> {
            self.presented.push(surface_id);
            Ok(true)
        }

        fn replay_pointer_click(&mut self, _global_x: f64, _global_y: f64, _button: u32) -> bool {
            true
        }

        fn pointer_motion(&mut self, _dx: f64, _dy: f64) -> bool {
            true
        }

        fn pointer_button(&mut self, _button: u32, _pressed: bool) -> bool {
            true
        }

        fn pointer_scroll(&mut self, _vertical: f64, _horizontal: f64) -> bool {
            true
        }
    }

    #[test]
    fn stalled_surface_does_not_block_ready_surface_or_spin_idle_wait() {
        let now = Instant::now();
        let mut config = Config::default();
        config.animation.enabled = false;
        config.bars_enabled = true;
        config.bars = vec![
            crate::config::BarConfig {
                output: "DP-1".into(),
                ..Default::default()
            },
            crate::config::BarConfig {
                output: "HDMI-A-1".into(),
                ..Default::default()
            },
        ];

        let mut snap = snapshot();
        let mut second_output = snap.outputs["DP-1"].clone();
        second_output.name = "HDMI-A-1".into();
        snap.outputs.insert("HDMI-A-1".into(), second_output);

        let mut core = DaemonCore::new(snap, now);
        let mut renderer = Renderer::new();
        let mut sink = DualSurfaceSink {
            surfaces: vec![
                SurfaceInfo {
                    id: 1,
                    output: "DP-1".into(),
                    kind: SurfaceKind::Bar(0),
                    width: 600,
                    height: 36,
                    scale_factor: 1,
                    global_x: 0.0,
                    global_y: 0.0,
                    configured: true,
                    frame_ready: true,
                    needs_full_redraw: false,
                },
                SurfaceInfo {
                    id: 2,
                    output: "HDMI-A-1".into(),
                    kind: SurfaceKind::Bar(1),
                    width: 600,
                    height: 36,
                    scale_factor: 1,
                    global_x: 1920.0,
                    global_y: 0.0,
                    configured: true,
                    frame_ready: false,
                    needs_full_redraw: false,
                },
            ],
            presented: Vec::new(),
            input_rects: Vec::new(),
        };

        let mut animating = core.draw(&mut sink, &mut renderer, &config).unwrap();
        assert!(
            sink.presented.contains(&1) && !sink.presented.contains(&2),
            "ready surface must present while the second surface waits on its frame callback: {:?}",
            sink.presented
        );
        // Settle the initial animation tick while surface 2 stays stalled.
        for _ in 0..4 {
            if !animating {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
            animating = core.draw(&mut sink, &mut renderer, &config).unwrap();
        }
        assert!(!animating);
        assert!(
            !sink.presented.contains(&2),
            "stalled surface must not present before frame_ready"
        );
        assert_eq!(
            core.next_wait(&config, animating, now),
            Duration::from_millis(250),
            "waiting on a stalled surface must not spin at 16 ms"
        );

        // Once the stalled surface becomes ready, it draws without needing a new global dirty bit.
        let before_count = sink.presented.len();
        sink.surfaces[1].frame_ready = true;
        let animating = core.draw(&mut sink, &mut renderer, &config).unwrap();
        assert!(!animating);
        assert_eq!(&sink.presented[before_count..], &[2]);
    }

    #[test]
    fn connected_idle_daemon_sleeps_until_deadline_instead_of_polling_at_4hz() {
        let now = Instant::now();
        let config = Config::default();
        let mut core = DaemonCore::new(Snapshot::default(), now);
        core.dirty = false;

        // Disconnected keeps the 250 ms watchdog cadence.
        assert_eq!(
            core.next_wait(&config, false, now),
            Duration::from_millis(250)
        );

        // Connected + settled uses the 60 s safety fallback (event-driven via Wayland + WakePipe).
        core.niri_health
            .apply(crate::niri::NiriHealthUpdate::EventConnected);
        assert_eq!(core.next_wait(&config, false, now), Duration::from_secs(60));

        // Active animation or dirty state still paces at 16 ms.
        assert_eq!(
            core.next_wait(&config, true, now),
            Duration::from_millis(16)
        );
    }

    #[test]
    fn manual_popup_without_outside_capture_publishes_panel_input_rect() {
        let now = Instant::now();
        let mut config = Config::default();
        config.animation.enabled = false;
        config.behavior.close_on_outside_click = false;

        let popup_surface = SurfaceInfo {
            id: 10,
            output: "DP-1".into(),
            kind: SurfaceKind::Popup,
            width: 1920,
            height: 1080,
            scale_factor: 1,
            global_x: 0.0,
            global_y: 0.0,
            configured: true,
            frame_ready: true,
            needs_full_redraw: true,
        };

        let mut core = DaemonCore::new(snapshot(), now);
        core.panel.open_manual(HashSet::from(["DP-1".to_string()]));
        let mut renderer = Renderer::new();
        let mut sink = DualSurfaceSink {
            surfaces: vec![popup_surface.clone()],
            presented: Vec::new(),
            input_rects: Vec::new(),
        };

        core.draw(&mut sink, &mut renderer, &config).unwrap();
        assert_eq!(sink.input_rects.len(), 1);
        let (surface_id, rect) = sink.input_rects[0];
        assert_eq!(surface_id, 10);
        assert!(rect.width > 0 && rect.height > 0);

        // When outside clicks close the manual popup, Wayland captures the whole
        // output via `capture_outside = true` instead of a panel-only input rect.
        config.behavior.close_on_outside_click = true;
        core.dirty = true;
        sink.input_rects.clear();
        core.draw(&mut sink, &mut renderer, &config).unwrap();
        assert!(sink.input_rects.is_empty());
    }
}
