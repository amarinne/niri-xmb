//! UI, panel, gamepad and wheel input handling.

use crate::control::{self, DropIntent, column_join_allowed, normalized_fraction, step_index};
use crate::daemon_core::{
    BAR_SCROLL_TARGET_GRACE, BTN_LEFT, BarScrollState, DaemonCore, FREE_SPIN_IDLE,
    FREE_SPIN_PACKET_GAP, popup_capture_outside, should_close_manual_outside,
    should_replay_outside_click, submit_niri_command,
};
use crate::drag_preview;
use crate::drop_plan::{DropPoint, DropRequest, DropTarget};
use crate::gamepad::{GamepadEvent, KeyboardEmitter};
use crate::niri::{NiriCommand, NiriRequest};
use crate::panel::{
    PopupMode, PressState, PressTarget, WindowDrag, gamepad_popup_owns_input, popup_toggle_closes,
};
use crate::selection::{
    move_output as move_output_selection, move_within as move_selection, reset as reset_selection,
    selected_window, selected_workspace,
};
use crate::surface_sink::SurfaceSink;
use crate::wayland::{ScrollAxis, ScrollTarget, UiEvent, UiEventKind};
use anyhow::Result;
use niri_xmb::config::{Config, GamepadMode, NaviAction, PopupPosition, PopupVerb};
use niri_xmb::model::Snapshot;
use niri_xmb::render::{self, HitTarget, Renderer};
use niri_xmb::surface::{PopupInput, SurfaceInfo, SurfaceKind};
use std::time::{Duration, Instant};

fn drag_threshold_reached(start_x: f64, start_y: f64, x: f64, y: f64, threshold: f64) -> bool {
    (x - start_x).hypot(y - start_y) >= threshold
}

impl DaemonCore {
    /// Handle one UI event, including what a pointer event means to a live
    /// peek overlay.
    pub(super) fn handle_ui_event<S: SurfaceSink>(
        &mut self,
        event: UiEvent,
        surfaces: &mut S,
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
                        && config.peek.border_drag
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
                        self.panel.promote_in_place();
                        renderer.keep_popup_origin(&event.output);
                        reset_selection(&mut self.selection, &self.snapshot);
                        self.dirty = true;
                    }
                }
                PeekPointer::Arm => {
                    if self.panel.mode() != PopupMode::PeekArmed {
                        self.dirty = true;
                    }
                    self.panel.arm_peek();
                }
                PeekPointer::Disarm => {
                    if self.panel.mode() == PopupMode::PeekArmed {
                        self.panel.disarm_peek(
                            self.now
                                + Duration::from_millis(config.peek.pointer_leave_delay_ms.max(1)),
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
        let dirty = self.handle_panel_event(event, surfaces, renderer, config, niri_tx)?;
        self.dirty |= dirty;
        Ok(())
    }

    /// What releasing the dragged window at `pointer` would do, for the live
    /// preview. See [`drag_preview::preview_for`].
    fn drag_preview_at<S: SurfaceSink>(
        &self,
        renderer: &Renderer,
        surfaces: &S,
        config: &Config,
        window_id: u64,
        pointer: (f64, f64),
        previous: Option<&drag_preview::DragPreview>,
    ) -> Option<drag_preview::DragPreview> {
        let infos = surfaces.surfaces();
        let (_, target, local_x, local_y) =
            renderer.hit_test_global(&infos, pointer.0, pointer.1)?;
        let (target, allow_column_join) =
            drop_target_from_hit(target, local_x, local_y, &self.snapshot, config);
        drag_preview::preview_for(
            &self.snapshot,
            DropRequest {
                source_window_id: window_id,
                target,
                policy: control::drop_policy(config, allow_column_join),
                preserved_focus: None,
                restore_cursor: None,
            },
            previous,
        )
    }

    /// Turn one UI event into panel, renderer and Niri actions.
    fn handle_panel_event<S: SurfaceSink>(
        &mut self,
        event: UiEvent,
        surfaces: &mut S,
        renderer: &mut Renderer,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> Result<bool> {
        // An enter before the first frame callback of a surface that covers its
        // display tells where the cursor was when the panel opened; `draw`
        // settles the panel after that. With panel-only input an enter is the
        // pointer reaching the panel, which must then stay put.
        if matches!(event.kind, SurfaceKind::Popup)
            && config.popup.position == PopupPosition::Cursor
            && matches!(event.event, UiEventKind::Enter)
            && popup_capture_outside(config, self.panel.mode(), PopupInput::FULL)
            && renderer.set_popup_cursor_origin(&event.output, event.x, event.y)
        {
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
                                self.panel.begin_press(PressState::window(
                                    window_id,
                                    window.app_id.clone(),
                                    event.global_x,
                                    event.global_y,
                                ));
                            }
                        }
                        // A panel row's empty part is a `Canvas` zone over the
                        // row's `Workspace` zone; a press on either focuses it.
                        HitTarget::Workspace { workspace_id, .. }
                        | HitTarget::Canvas { workspace_id, .. } => {
                            let submitted = submit_niri_command(
                                niri_tx,
                                NiriCommand::FocusWorkspace(workspace_id),
                            );
                            if submitted {
                                self.selection
                                    .select_workspace(workspace_id, &self.snapshot);
                                self.suppress_peek();
                            }
                            if submitted
                                && matches!(event.kind, SurfaceKind::Popup)
                                && config.behavior.close_on_workspace_click
                            {
                                self.close_popup(surfaces, renderer)?;
                            }
                        }
                        HitTarget::WorkspaceInsert { .. } => {}
                        HitTarget::Panel => {
                            let can_move = self.panel.mode() == PopupMode::Manual
                                && config.behavior.border_drag
                                || self.panel.mode() == PopupMode::PeekArmed
                                    && config.peek.border_drag;
                            if can_move
                                && matches!(event.kind, SurfaceKind::Popup)
                                && renderer.panel_grab_hit(
                                    event.surface_id,
                                    event.x,
                                    event.y,
                                    config.behavior.popup_grab_region,
                                )
                            {
                                if let Some(surface) = surfaces
                                    .surfaces()
                                    .iter()
                                    .find(|surface| surface.id == event.surface_id)
                                {
                                    renderer.settle_popup_offset(
                                        &event.output,
                                        (surface.width, surface.height),
                                        &self.snapshot,
                                        config,
                                    );
                                }
                                self.panel.begin_press(PressState::popup_move(
                                    event.output.clone(),
                                    event.global_x,
                                    event.global_y,
                                ));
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
                    self.close_popup(surfaces, renderer)?;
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
                    let dx = press.current_x - press.start_x;
                    let dy = press.current_y - press.start_y;
                    let crossed = drag_threshold_reached(
                        press.start_x,
                        press.start_y,
                        press.current_x,
                        press.current_y,
                        config.behavior.drag_threshold,
                    );
                    let current_x = press.current_x;
                    let current_y = press.current_y;
                    let mut drag = None;
                    match &mut press.target {
                        PressTarget::PopupMove { output, dragging } => {
                            let was_dragging = *dragging;
                            if crossed {
                                *dragging = true;
                            }
                            if *dragging {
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
                                renderer.move_popup(output, moved_x, moved_y);
                            }
                        }
                        PressTarget::Window {
                            window_id,
                            drag: window_drag,
                            ..
                        } => {
                            if crossed && matches!(window_drag, WindowDrag::Pending) {
                                *window_drag = WindowDrag::Dragging { preview: None };
                            }
                            if let WindowDrag::Dragging { preview } = window_drag {
                                drag = Some((*window_id, current_x, current_y, preview.take()));
                            }
                        }
                    }
                    if let Some((window_id, x, y, previous)) = drag {
                        let next_preview = self.drag_preview_at(
                            renderer,
                            surfaces,
                            config,
                            window_id,
                            (x, y),
                            previous.as_ref(),
                        );
                        if let Some(press) = self.panel.press_mut()
                            && let PressTarget::Window {
                                drag: WindowDrag::Dragging { preview },
                                ..
                            } = &mut press.target
                        {
                            *preview = next_preview;
                        }
                    }
                    return Ok(true);
                }
                Ok(renderer.update_hover(event.surface_id, event.x, event.y))
            }
            UiEventKind::Enter => Ok(renderer.update_hover(event.surface_id, event.x, event.y)),
            UiEventKind::Leave => {
                // The compositor keeps the pointer on the pressed surface until
                // the button comes up. A leave during a press means the surface
                // or the pointer is gone, and the release with it.
                let cancelled = self.panel.take_press().is_some();
                Ok(renderer.clear_hover(event.surface_id) || cancelled)
            }
            UiEventKind::Release { button } if button == BTN_LEFT => {
                let Some(released) = self.panel.take_press() else {
                    return Ok(false);
                };
                match released.target {
                    PressTarget::PopupMove { .. } => {
                        // Moving the panel is session state only and never
                        // dispatches a Niri focus or window action, even below the
                        // threshold.
                    }
                    PressTarget::Window {
                        window_id,
                        drag: WindowDrag::Dragging { preview },
                        ..
                    } => {
                        let surface_infos = surfaces.surfaces();
                        if let Some((_surface, target, local_x, local_y)) = renderer
                            .hit_test_global(&surface_infos, released.current_x, released.current_y)
                        {
                            let (drop_target, allow_column_join) = match &preview {
                                Some(preview) => {
                                    (preview.target.clone(), preview.allow_column_join)
                                }
                                None => drop_target_from_hit(
                                    target,
                                    local_x,
                                    local_y,
                                    &self.snapshot,
                                    config,
                                ),
                            };
                            let close_popup_on_confirm =
                                config.behavior.close_on_drop && self.panel.is_open();
                            let dropped = self.dispatch_drop(
                                config,
                                niri_tx,
                                DropIntent {
                                    source_window_id: window_id,
                                    target: drop_target,
                                    allow_column_join,
                                    // The planner restores the focus Niri has
                                    // now, wherever the panel moved it to.
                                    preserved_focus: None,
                                    restore_cursor: if config.behavior.snap_cursor_after_drop {
                                        None
                                    } else {
                                        Some((released.current_x, released.current_y))
                                    },
                                    close_popup_on_confirm,
                                },
                                None,
                            );
                            if dropped {
                                self.suppress_peek();
                                // Keep showing the move until Niri confirms it.
                                self.pinned_preview = preview;
                            }
                        }
                    }
                    PressTarget::Window {
                        window_id,
                        drag: WindowDrag::Pending,
                        ..
                    } => {
                        let submitted =
                            submit_niri_command(niri_tx, NiriCommand::FocusWindow(window_id));
                        if submitted {
                            self.selection.select_window(window_id, &self.snapshot);
                            self.suppress_peek();
                        }
                        if submitted
                            && matches!(event.kind, SurfaceKind::Popup)
                            && config.behavior.close_on_window_click
                        {
                            self.close_popup(surfaces, renderer)?;
                        }
                    }
                }
                Ok(true)
            }
            UiEventKind::Key { keysym } if matches!(event.kind, SurfaceKind::Popup) => {
                self.handle_popup_keysym(keysym, surfaces, renderer, config, niri_tx)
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
        let now = self.now;
        let scroll = self.bar_scrolls.entry(output_name.to_string()).or_default();
        let Some(workspace_id) = queue_workspace_scroll(
            &self.snapshot,
            output_name,
            hovered_workspace,
            delta,
            BarScrollPolicy { wrap, repeat },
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
    fn handle_popup_keysym<S: SurfaceSink>(
        &mut self,
        keysym: u32,
        surfaces: &mut S,
        renderer: &mut Renderer,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> Result<bool> {
        let Some(verb) = crate::config::popup_verb_for_keysym(&config.gamepad.popup, keysym) else {
            return Ok(false);
        };
        self.handle_popup_verb(verb, surfaces, renderer, config, niri_tx)
    }

    fn handle_popup_verb<S: SurfaceSink>(
        &mut self,
        verb: PopupVerb,
        surfaces: &mut S,
        renderer: &mut Renderer,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    ) -> Result<bool> {
        match verb {
            PopupVerb::Close => {
                if config.behavior.close_on_escape {
                    self.close_popup(surfaces, renderer)?;
                }
            }
            PopupVerb::Left => {
                move_selection(&mut self.selection, &self.snapshot, 0, -1);
                self.follow_selection(config, niri_tx);
            }
            PopupVerb::Right => {
                move_selection(&mut self.selection, &self.snapshot, 0, 1);
                self.follow_selection(config, niri_tx);
            }
            PopupVerb::Up => {
                move_selection(&mut self.selection, &self.snapshot, -1, 0);
                self.follow_selection(config, niri_tx);
            }
            PopupVerb::Down => {
                move_selection(&mut self.selection, &self.snapshot, 1, 0);
                self.follow_selection(config, niri_tx);
            }
            PopupVerb::Next => {
                move_output_selection(&mut self.selection, &self.snapshot, 1);
                self.follow_selection(config, niri_tx);
            }
            PopupVerb::Previous => {
                move_output_selection(&mut self.selection, &self.snapshot, -1);
                self.follow_selection(config, niri_tx);
            }
            PopupVerb::Confirm => {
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
                    self.close_popup(surfaces, renderer)?;
                }
            }
        }
        Ok(true)
    }

    /// A toggle closes a manual popup and opens it from hidden or peek.
    fn toggle_manual_popup<S: SurfaceSink>(
        &mut self,
        surfaces: &mut S,
        renderer: &mut Renderer,
        config: &Config,
        keyboard_emitter: &mut Option<KeyboardEmitter>,
    ) -> Result<bool> {
        if popup_toggle_closes(self.panel.mode()) {
            self.hide(surfaces, renderer)?;
            return Ok(true);
        }
        // Opening drops keys that are still held: only popup actions run
        // while it is open, and a press must not stick in the focused app.
        self.show_manual_popup(surfaces, renderer, config)?;
        self.release_keys_without_popup(keyboard_emitter)?;
        Ok(true)
    }

    fn release_keys_without_popup(
        &self,
        keyboard_emitter: &mut Option<KeyboardEmitter>,
    ) -> Result<()> {
        if let Some(emitter) = keyboard_emitter.as_mut() {
            emitter.release_all()?;
        }
        Ok(())
    }

    fn publish_studio_verb(
        &self,
        verb: PopupVerb,
        window: u64,
        popup_owns_input: bool,
        studio_navigation: bool,
    ) {
        // A queued verb keeps its original recipient and cannot cross
        // a focus, mode, or popup transition in the daemon loop.
        if studio_navigation
            && self.gamepad_mode == GamepadMode::Game
            && !popup_owns_input
            && self.snapshot.focused_window == Some(window)
            && self
                .snapshot
                .window(window)
                .is_some_and(|focused| focused.app_id == "niri-xmb-config-studio")
        {
            self.subscriptions.publish_input(verb, window);
        }
    }

    pub(super) fn handle_gamepad_event<S: SurfaceSink>(
        &mut self,
        event: GamepadEvent,
        surfaces: &mut S,
        renderer: &mut Renderer,
        config: &Config,
        niri_tx: &crossbeam_channel::Sender<NiriRequest>,
        keyboard_emitter: &mut Option<KeyboardEmitter>,
    ) -> Result<()> {
        let popup_owns_input =
            gamepad_popup_owns_input(self.panel.mode(), surfaces.popup_has_keyboard_focus());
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
            GamepadEvent::Popup(verb) => {
                if self.panel.mode() == PopupMode::Manual {
                    self.dirty |=
                        self.handle_popup_verb(verb, surfaces, renderer, config, niri_tx)?;
                }
            }
            GamepadEvent::Studio { verb, window } => {
                self.publish_studio_verb(
                    verb,
                    window,
                    popup_owns_input,
                    config.gamepad.studio_navigation,
                );
            }
            GamepadEvent::Navi(action) => {
                if self.gamepad_mode != GamepadMode::Navi {
                    return Ok(());
                }
                match action {
                    NaviAction::XmbToggle => {
                        self.dirty |=
                            self.toggle_manual_popup(surfaces, renderer, config, keyboard_emitter)?;
                    }
                    NaviAction::Niri(action) => {
                        if popup_owns_input {
                            return Ok(());
                        }
                        // Previous/next window walk the workspace's windows one
                        // by one; Niri's own up/down only moves inside a column.
                        let step = match action {
                            crate::config::NaviNiriAction::FocusWindowPrev => Some(-1),
                            crate::config::NaviNiriAction::FocusWindowNext => Some(1),
                            _ => None,
                        };
                        let command = step
                            .and_then(|delta| self.snapshot.adjacent_window(delta))
                            .map_or(NiriCommand::Navi(action), NiriCommand::FocusWindow);
                        if submit_niri_command(niri_tx, command) {
                            self.suppress_peek();
                        }
                    }
                    NaviAction::Scroll(direction) => {
                        if !popup_owns_input {
                            surfaces.pointer_scroll(f64::from(direction), 0.0);
                        }
                    }
                    NaviAction::ScrollH(direction) => {
                        if !popup_owns_input {
                            surfaces.pointer_scroll(0.0, f64::from(direction));
                        }
                    }
                    NaviAction::Pointer(_) | NaviAction::Move(..) | NaviAction::Key(_) => {}
                }
            }
            GamepadEvent::PointerMotion { dx, dy } => {
                if self.gamepad_mode == GamepadMode::Navi || popup_owns_input {
                    surfaces.pointer_motion(f64::from(dx), f64::from(dy));
                }
            }
            GamepadEvent::PointerButton { button, pressed } => {
                if pressed && self.gamepad_mode != GamepadMode::Navi {
                    return Ok(());
                }
                if popup_owns_input {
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
            GamepadEvent::PointerScroll { steps, horizontal } => {
                if self.gamepad_mode == GamepadMode::Navi && !popup_owns_input {
                    surfaces.pointer_scroll(f64::from(steps), f64::from(horizontal));
                }
            }
            GamepadEvent::Keyboard { code, pressed } => {
                // While the popup is manual it owns the keyboard. Drop new
                // presses; releases still pass so no key can stick.
                if gamepad_keyboard_passes(
                    self.gamepad_mode,
                    if popup_owns_input {
                        PopupMode::Manual
                    } else {
                        PopupMode::Hidden
                    },
                    pressed,
                ) && let Some(emitter) = keyboard_emitter.as_mut()
                {
                    emitter.emit(code, pressed)?;
                }
            }
        }
        Ok(())
    }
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

/// While the manual popup owns the keyboard, drop new gamepad keys so a
/// Desktop press cannot also reach the focused app. Releases still pass, so a
/// key that was held when the popup opened cannot stick.
fn gamepad_keyboard_passes(mode: GamepadMode, panel: PopupMode, pressed: bool) -> bool {
    !pressed || (mode == GamepadMode::Navi && panel != PopupMode::Manual)
}

/// Wrapping and free-spin repeat limits for bar workspace wheel scrolling.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BarScrollPolicy {
    pub(crate) wrap: bool,
    pub(crate) repeat: Duration,
}

/// Resolve wheel input against the last target requested by this bar, rather
/// than the last workspace Niri has reported. High-resolution wheel packets
/// arrive faster than compositor snapshots, so snapshot-only routing sends a
/// later packet to the wrong row.
pub(crate) fn queue_workspace_scroll(
    snapshot: &Snapshot,
    output_name: &str,
    hovered_workspace: Option<u64>,
    delta: i32,
    policy: BarScrollPolicy,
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
            .is_some_and(|last| now.duration_since(last) < policy.repeat)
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
    let next = step_index(current, delta, count, policy.wrap);
    scroll.target_workspace = Some(output.workspaces[next].id);
    scroll.last_step_at = Some(now);
    (next != current).then_some(output.workspaces[next].id)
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
        HitTarget::WorkspaceInsert { output, index } => (
            DropTarget::WorkspaceInsert {
                output: output.clone(),
                index: *index,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::OutputModel;
    use crate::subscribe;
    use crate::test_fixtures::{protocol_snapshot, snapshot, workspace};
    use std::collections::HashSet;
    use std::sync::Arc;

    #[test]
    fn studio_verbs_publish_only_for_the_current_game_mode_recipient() {
        use std::io::{BufRead, BufReader};
        use std::os::unix::net::UnixStream;
        let hub = Arc::new(subscribe::SubscriptionHub::new());
        let mut snapshot = protocol_snapshot();
        snapshot.outputs.get_mut("eDP-1").unwrap().workspaces[0]
            .columns
            .get_mut(&2)
            .unwrap()
            .get_mut(&3)
            .unwrap()
            .app_id = "niri-xmb-config-studio".into();
        let mut state = DaemonCore::with_subscriptions(snapshot, Arc::clone(&hub), Instant::now());
        let (client, server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        hub.attach(server, subscribe::STREAM_PROTOCOL);
        let mut reader = BufReader::new(client);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&line).unwrap()["type"],
            "hello"
        );

        state.gamepad_mode = GamepadMode::Navi;
        state.publish_studio_verb(PopupVerb::Confirm, 42, false, true);
        state.gamepad_mode = GamepadMode::Game;
        state.publish_studio_verb(PopupVerb::Confirm, 42, false, false);
        state.publish_studio_verb(PopupVerb::Confirm, 99, false, true);
        state
            .panel
            .open_manual(HashSet::from(["eDP-1".to_string()]));
        state.publish_studio_verb(PopupVerb::Confirm, 42, true, true);
        state.panel.close();
        state.snapshot.focused_window = None;
        state.publish_studio_verb(PopupVerb::Confirm, 42, false, true);
        state.snapshot.focused_window = Some(42);
        let studio = state.snapshot.clone();
        state.snapshot = protocol_snapshot(); // Ordinary focused app.
        state.publish_studio_verb(PopupVerb::Confirm, 42, false, true);
        state.snapshot = studio;
        for (index, verb) in PopupVerb::ALL.into_iter().enumerate() {
            state.publish_studio_verb(verb, 42, false, true);
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&line).unwrap(),
                serde_json::json!({"type": "verb", "verb": verb.name(), "seq": index + 1, "window": 42})
            );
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
    fn gamepad_keyboard_presses_are_dropped_while_the_popup_is_manual() {
        assert!(!gamepad_keyboard_passes(
            GamepadMode::Navi,
            PopupMode::Manual,
            true
        ));
        assert!(gamepad_keyboard_passes(
            GamepadMode::Navi,
            PopupMode::Manual,
            false
        ));
        assert!(gamepad_keyboard_passes(
            GamepadMode::Navi,
            PopupMode::Hidden,
            true
        ));
        assert!(!gamepad_keyboard_passes(
            GamepadMode::Game,
            PopupMode::Hidden,
            true
        ));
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
    fn popup_toggle_closes_only_a_manual_popup() {
        assert!(popup_toggle_closes(PopupMode::Manual));
        assert!(!popup_toggle_closes(PopupMode::Hidden));
        assert!(!popup_toggle_closes(PopupMode::Peek));
        assert!(!popup_toggle_closes(PopupMode::PeekArmed));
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

    #[test]
    fn bar_scroll_advances_from_the_last_queued_workspace_target() {
        let snapshot = snapshot();
        let now = Instant::now();
        let policy = BarScrollPolicy {
            wrap: true,
            repeat: Duration::from_millis(75),
        };
        let mut scroll = BarScrollState::default();

        // Niri has not sent a newer snapshot yet. A second wheel packet must
        // still advance from workspace 2 to 3, not re-target workspace 2.
        assert_eq!(
            queue_workspace_scroll(&snapshot, "DP-1", Some(1), 1, policy, &mut scroll, now),
            Some(2)
        );
        assert_eq!(
            queue_workspace_scroll(
                &snapshot,
                "DP-1",
                Some(1),
                1,
                policy,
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
                policy,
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
        let policy = BarScrollPolicy {
            wrap: true,
            repeat: Duration::from_millis(75),
        };

        // Workspace 1 is active, but the pointer is over workspace 2. Scroll
        // from the hovered row, not from the active row.
        assert_eq!(
            queue_workspace_scroll(&snapshot, "DP-1", Some(2), 1, policy, &mut scroll, now),
            Some(3)
        );
    }

    #[test]
    fn popup_move_uses_the_existing_drag_threshold() {
        assert!(!drag_threshold_reached(0.0, 0.0, 3.0, 4.0, 7.0));
        assert!(drag_threshold_reached(0.0, 0.0, 5.0, 5.0, 7.0));
    }

    #[test]
    fn popup_move_press_cannot_be_treated_as_a_window_drag() {
        let mut press = PressState::popup_move("DP-1".into(), 10.0, 10.0);
        press.current_x = 30.0;
        press.current_y = 30.0;
        if let PressTarget::PopupMove { dragging, .. } = &mut press.target {
            *dragging = true;
        }
        assert!(press.is_popup_move());
        assert!(press.is_dragging());
        assert!(press.drag_visual().is_none());
    }
}

#[cfg(test)]
mod context_release_tests {
    use super::*;
    #[test]
    fn context_releases_pass_after_returning_to_game() {
        assert!(gamepad_keyboard_passes(
            GamepadMode::Game,
            PopupMode::Hidden,
            false
        ));
        assert!(!gamepad_keyboard_passes(
            GamepadMode::Game,
            PopupMode::Hidden,
            true
        ));
    }
}

#[cfg(test)]
mod popup_pad_focus_tests {
    use crate::panel::{PopupMode, gamepad_popup_owns_input};
    #[test]
    fn popup_pad_precedence_requires_manual_mode_and_actual_keyboard_focus() {
        assert!(!gamepad_popup_owns_input(PopupMode::Manual, false));
        assert!(gamepad_popup_owns_input(PopupMode::Manual, true));
        assert!(!gamepad_popup_owns_input(PopupMode::Peek, true));
        assert!(!gamepad_popup_owns_input(PopupMode::Hidden, true));
    }
}
