//! Panel, peek, and drag sessions that automatic behaviour must not override.

use super::*;

fn send_popup_event(
    state: &mut DaemonCore,
    surfaces: &mut FakeSurfaceSink,
    renderer: &mut Renderer,
    config: &Config,
    niri_tx: &crossbeam_channel::Sender<NiriRequest>,
    at: (f64, f64),
    event: UiEventKind,
) {
    let popup = popup_surface(surfaces);
    let event = UiEvent {
        surface_id: popup.id,
        kind: popup.kind,
        output: popup.output.clone(),
        x: at.0,
        y: at.1,
        global_x: popup.global_x + at.0,
        global_y: popup.global_y + at.1,
        event,
    };
    state
        .handle_ui_event(event, surfaces, renderer, config, niri_tx)
        .unwrap();
    state.dirty = true;
    state.draw(surfaces, renderer, config).unwrap();
}

fn popup_surface(surfaces: &FakeSurfaceSink) -> SurfaceInfo {
    surfaces
        .surfaces()
        .into_iter()
        .find(|surface| surface.kind == SurfaceKind::Popup)
        .expect("popup is shown")
}

fn panel_origin(surfaces: &FakeSurfaceSink, renderer: &Renderer) -> (f64, f64) {
    let popup = popup_surface(surfaces);
    renderer
        .panel_input_rect(popup.id, popup.width, popup.height)
        .map(|rect| (f64::from(rect.x), f64::from(rect.y)))
        .expect("panel is drawn")
}

fn small_panel_config() -> Config {
    use crate::config::ConfigLength;

    let mut config = Config::default();
    config.animation.enabled = false;
    config.popup.width = ConfigLength::Pixels(200.0);
    config.popup.height = ConfigLength::Pixels(150.0);
    config
}

/// `focus_after_drop = false` keeps the focus the user has now, not the one
/// from when the panel opened. Clicking a workspace and live navigation both
/// move focus while the panel stays open.
#[test]
fn a_drop_after_navigating_in_the_panel_keeps_the_current_focus() {
    use crate::niri::NiriCommand;

    let mut config = small_panel_config();
    config.popup.outputs = PopupOutputs::Focused;
    let now = Instant::now();
    let (niri_tx, niri_rx) = unbounded();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut snapshot = build_sim_snapshot(1);
    let mut state = DaemonCore::new(snapshot.clone(), now);
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();

    focus_workspace_in_snapshot(&mut snapshot, "DP-1", 2);
    snapshot.focused_window = Some(21);
    state
        .sync_snapshot(snapshot, &config, &mut surfaces, &mut renderer)
        .unwrap();
    state.dirty = true;
    state.draw(&mut surfaces, &mut renderer, &config).unwrap();

    let origin = panel_origin(&surfaces, &renderer);
    let mut press = sim_window_drag();
    if let crate::panel::PressTarget::Window {
        drag: crate::panel::WindowDrag::Dragging {
            preview: Some(preview),
        },
        ..
    } = &mut press.target
    {
        preview.target = DropTarget::Workspace { workspace_id: 3 };
    }
    press.current_x = origin.0 + 60.0;
    press.current_y = origin.1 + 60.0;
    let at = (press.current_x, press.current_y);
    state.panel.begin_press(press);
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        at,
        UiEventKind::Release {
            button: crate::daemon_core::BTN_LEFT,
        },
    );

    let request = niri_rx.try_recv().expect("the drop is dispatched");
    assert!(
        matches!(
            request.command,
            NiriCommand::MoveTiled {
                window_id: 11,
                restore_focus: Some(21),
                ..
            }
        ),
        "focus must return to window 21, got {:?}",
        request.command
    );
}

/// An overlay held open by the pointer loses that hold when it moves to a
/// display the pointer is not on. It must still time out there.
#[test]
fn a_held_peek_that_moves_to_another_display_still_expires() {
    let mut config = small_panel_config();
    config.popup.outputs = PopupOutputs::Focused;
    config.popup.surface_mode = PopupSurfaceMode::Fixed;
    let (niri_tx, _niri_rx) = unbounded();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut snapshot = build_sim_snapshot(1);
    let mut state = DaemonCore::new(snapshot.clone(), Instant::now());

    let mut navigate = |state: &mut DaemonCore,
                        surfaces: &mut FakeSurfaceSink,
                        renderer: &mut Renderer,
                        output: &str,
                        workspace: u64| {
        focus_workspace_in_snapshot(&mut snapshot, output, workspace);
        state
            .sync_snapshot(snapshot.clone(), &config, surfaces, renderer)
            .unwrap();
        state.now += FOCUS_SETTLE;
        state.raise_peek(&config, surfaces, renderer).unwrap();
        state.expire_peek(surfaces, renderer).unwrap();
    };

    navigate(&mut state, &mut surfaces, &mut renderer, "DP-1", 2);
    assert_eq!(state.panel.mode(), PopupMode::Peek);
    state.now += Duration::from_millis(config.peek.click_through_delay_ms);
    state.take_peek_pointer(&mut surfaces).unwrap();
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        (100.0, 100.0),
        UiEventKind::Motion,
    );
    assert_eq!(state.panel.mode(), PopupMode::PeekArmed);

    navigate(&mut state, &mut surfaces, &mut renderer, "DP-2", 4);
    navigate(&mut state, &mut surfaces, &mut renderer, "DP-2", 5);
    assert_eq!(surfaces.visible_popups, HashSet::from(["DP-2".to_string()]));

    state.now += Duration::from_millis(config.peek.duration_ms);
    state.expire_peek(&mut surfaces, &mut renderer).unwrap();
    assert_eq!(state.panel.mode(), PopupMode::Hidden);
}

/// The panel opens at the cursor once. Crossing back onto its surface later
/// must not pull it away from where it is, or from where the user dragged it.
#[test]
fn a_cursor_panel_does_not_jump_when_the_pointer_comes_back() {
    use crate::config::PopupPosition;

    let mut config = small_panel_config();
    config.popup.position = PopupPosition::Cursor;
    let (niri_tx, _niri_rx) = unbounded();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1"]);
    let mut state = DaemonCore::new(build_sim_snapshot(1), Instant::now());
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    state.draw(&mut surfaces, &mut renderer, &config).unwrap();
    let mut send = |renderer: &mut Renderer, at: (f64, f64), event: UiEventKind| {
        send_popup_event(
            &mut state,
            &mut surfaces,
            renderer,
            &config,
            &niri_tx,
            at,
            event,
        );
        panel_origin(&surfaces, renderer)
    };

    // The surface covers the display, so its first enter is where the cursor
    // was when the panel opened.
    let opened = send(&mut renderer, (180.0, 20.0), UiEventKind::Enter);
    let grab = (opened.0 + 60.0, opened.1 + 1.0);
    let button = crate::daemon_core::BTN_LEFT;
    send(&mut renderer, grab, UiEventKind::Press { button });
    let to = (grab.0 + 60.0, grab.1 + 30.0);
    send(&mut renderer, to, UiEventKind::Motion);
    let dragged = send(&mut renderer, to, UiEventKind::Release { button });
    assert!(dragged.0 > opened.0 && dragged.1 > opened.1);
    send(&mut renderer, to, UiEventKind::Leave);
    let back = send(&mut renderer, (400.0, 200.0), UiEventKind::Enter);
    assert_eq!(back, dragged, "the dragged panel moved by itself");
}

/// Panel-only input makes every enter the pointer reaching for the panel.
#[test]
fn a_cursor_panel_does_not_run_away_from_the_pointer() {
    use crate::config::PopupPosition;

    let mut config = small_panel_config();
    config.popup.position = PopupPosition::Cursor;
    config.behavior.close_on_outside_click = false;
    let (niri_tx, _niri_rx) = unbounded();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1"]);
    let mut state = DaemonCore::new(build_sim_snapshot(1), Instant::now());
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    state.draw(&mut surfaces, &mut renderer, &config).unwrap();
    let before = panel_origin(&surfaces, &renderer);
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        (before.0 + 2.0, before.1 + 40.0),
        UiEventKind::Enter,
    );
    assert_eq!(panel_origin(&surfaces, &renderer), before);
}

/// A panel moved while it was a peek stays there when the hotkey promotes it.
#[test]
fn promoting_a_dragged_peek_keeps_its_place() {
    let config = small_panel_config();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1"]);
    let mut state = DaemonCore::new(build_sim_snapshot(1), Instant::now());
    surfaces.visible_popups = HashSet::from(["DP-1".to_string()]);
    state
        .panel
        .open_peek(HashSet::from(["DP-1".to_string()]), None);
    renderer.move_popup("DP-1", 40.0, 30.0);
    state.draw(&mut surfaces, &mut renderer, &config).unwrap();
    let dragged = panel_origin(&surfaces, &renderer);

    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    state.dirty = true;
    state.draw(&mut surfaces, &mut renderer, &config).unwrap();
    assert_eq!(state.panel.mode(), PopupMode::Manual);
    assert_eq!(panel_origin(&surfaces, &renderer), dragged);
}

/// In deferred mode the queued pick belongs to the user until they confirm or
/// navigate Niri themselves. A window taking focus is neither.
#[test]
fn a_window_taking_focus_keeps_the_queued_selection() {
    use crate::config::NavigationMode;
    use crate::selection::selected_workspace;

    let mut config = small_panel_config();
    config.behavior.navigation = NavigationMode::Deferred;
    let (niri_tx, _niri_rx) = unbounded();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut snapshot = build_sim_snapshot(1);
    let mut state = DaemonCore::new(snapshot.clone(), Instant::now());
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        (100.0, 100.0),
        UiEventKind::Key { keysym: 0xff54 },
    );
    let picked = |state: &DaemonCore| selected_workspace(&state.selection, &state.snapshot);
    assert_eq!(picked(&state), Some(2));

    snapshot.generation += 1;
    snapshot.focused_window = Some(909);
    snapshot.outputs.get_mut("DP-1").unwrap().workspaces[0]
        .columns
        .entry(9)
        .or_default()
        .insert(1, sim_window(909, 1, Some(9), false));
    state
        .sync_snapshot(snapshot.clone(), &config, &mut surfaces, &mut renderer)
        .unwrap();
    assert_eq!(picked(&state), Some(2), "a new window moved the selection");

    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    assert_eq!(picked(&state), Some(2), "a repeated show moved it");

    // Navigating Niri itself still brings the panel along.
    focus_workspace_in_snapshot(&mut snapshot, "DP-1", 3);
    state
        .sync_snapshot(snapshot, &config, &mut surfaces, &mut renderer)
        .unwrap();
    assert_eq!(picked(&state), Some(3));
}

/// Niri activates the workspace an opening window lands on before it announces
/// the window. The workspace then names an active window nobody has seen yet.
#[test]
fn a_window_opening_on_another_workspace_keeps_the_queued_selection() {
    use crate::config::NavigationMode;
    use crate::selection::selected_workspace;

    let mut config = small_panel_config();
    config.behavior.navigation = NavigationMode::Deferred;
    let (niri_tx, _niri_rx) = unbounded();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut snapshot = build_sim_snapshot(1);
    let mut state = DaemonCore::new(snapshot.clone(), Instant::now());
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        (100.0, 100.0),
        UiEventKind::Key { keysym: 0xff54 },
    );
    let picked = |state: &DaemonCore| selected_workspace(&state.selection, &state.snapshot);
    assert_eq!(picked(&state), Some(2));

    focus_workspace_in_snapshot(&mut snapshot, "DP-1", 3);
    snapshot.focused_window = None;
    snapshot.outputs.get_mut("DP-1").unwrap().workspaces[2].active_window = Some(909);
    state
        .sync_snapshot(snapshot.clone(), &config, &mut surfaces, &mut renderer)
        .unwrap();
    assert_eq!(picked(&state), Some(2), "the activation moved it");

    snapshot.generation += 1;
    snapshot.focused_window = Some(909);
    snapshot.outputs.get_mut("DP-1").unwrap().workspaces[2]
        .columns
        .entry(1)
        .or_default()
        .insert(1, sim_window(909, 3, Some(1), false));
    state
        .sync_snapshot(snapshot.clone(), &config, &mut surfaces, &mut renderer)
        .unwrap();
    assert_eq!(picked(&state), Some(2), "the window itself moved it");

    focus_workspace_in_snapshot(&mut snapshot, "DP-1", 1);
    state
        .sync_snapshot(snapshot, &config, &mut surfaces, &mut renderer)
        .unwrap();
    assert_eq!(picked(&state), Some(1), "navigation still brings it along");
}

/// In live mode nothing is queued, so showing an open panel again starts from
/// where Niri is, such as after a workspace click in the panel.
#[test]
fn a_repeated_show_follows_niri_in_live_navigation() {
    use crate::selection::selected_workspace;

    let config = small_panel_config();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut snapshot = build_sim_snapshot(1);
    let mut state = DaemonCore::new(snapshot.clone(), Instant::now());
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    state.suppress_peek();
    focus_workspace_in_snapshot(&mut snapshot, "DP-1", 2);
    state
        .sync_snapshot(snapshot, &config, &mut surfaces, &mut renderer)
        .unwrap();
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    assert_eq!(
        selected_workspace(&state.selection, &state.snapshot),
        Some(2)
    );
}

/// Automatic closing waits for the button to come up, as an outside press does.
#[test]
fn an_external_focus_change_does_not_cancel_a_drag_in_the_panel() {
    let mut config = small_panel_config();
    config.behavior.close_on_external_focus_change = true;
    let (niri_tx, _niri_rx) = unbounded();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut snapshot = build_sim_snapshot(1);
    let mut state = DaemonCore::new(snapshot.clone(), Instant::now());
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    state.draw(&mut surfaces, &mut renderer, &config).unwrap();
    state.panel.begin_press(sim_window_drag());

    snapshot.focused_window = Some(12);
    snapshot.generation += 1;
    state
        .sync_snapshot(snapshot, &config, &mut surfaces, &mut renderer)
        .unwrap();
    state
        .finish_input_phase(&mut surfaces, &mut renderer, &config)
        .unwrap();
    assert!(state.panel.is_open() && state.panel.is_pressed());

    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        (5.0, 5.0),
        UiEventKind::Release {
            button: crate::daemon_core::BTN_LEFT,
        },
    );
    state
        .finish_input_phase(&mut surfaces, &mut renderer, &config)
        .unwrap();
    assert!(!state.panel.is_open(), "the panel closes after the release");
}

/// `close_on_drop` ends the session the drop was made in: not a later one, and
/// not in the middle of the next drag.
#[test]
fn a_confirmed_drop_closes_only_its_own_idle_session() {
    use crate::control::DropIntent;

    let mut config = small_panel_config();
    config.behavior.close_on_drop = true;
    for reopen in [true, false] {
        let now = Instant::now();
        let (niri_tx, niri_rx) = unbounded();
        let mut renderer = Renderer::new();
        let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
        let mut snapshot = build_sim_snapshot(1);
        let mut state = DaemonCore::new(snapshot.clone(), now);
        state.niri_health.apply(NiriHealthUpdate::EventConnected);
        state
            .show_manual_popup(&mut surfaces, &mut renderer, &config)
            .unwrap();
        let target = DropTarget::Workspace { workspace_id: 2 };
        let plan = plan_drop(
            &snapshot,
            DropRequest {
                source_window_id: 11,
                target: target.clone(),
                policy: crate::control::drop_policy(&config, false),
                preserved_focus: None,
                restore_cursor: None,
            },
        )
        .unwrap();
        assert!(state.dispatch_drop(
            &config,
            &niri_tx,
            DropIntent {
                source_window_id: 11,
                target,
                allow_column_join: false,
                preserved_focus: None,
                restore_cursor: None,
                close_popup_on_confirm: true,
            },
            None,
        ));
        if reopen {
            state.hide(&mut surfaces, &mut renderer).unwrap();
            state
                .show_manual_popup(&mut surfaces, &mut renderer, &config)
                .unwrap();
        } else {
            state.panel.begin_press(sim_window_drag());
        }

        state.drop_transactions.record_action_result(
            ActionTransactionResult {
                request_id: niri_rx.try_recv().unwrap().request_id.unwrap(),
                completed_steps: vec![ActionStep::MoveToWorkspace],
                failure: None,
                focus_restoration: RestorationStatus::NotRequested,
                cursor_restoration: RestorationStatus::NotRequested,
            },
            now,
        );
        assert!(apply_exact_projection(&mut snapshot, &plan.projection));
        snapshot.generation += 1;
        state
            .sync_snapshot(snapshot, &config, &mut surfaces, &mut renderer)
            .unwrap();
        state.reconcile_drops(&mut surfaces, &mut renderer).unwrap();
        assert!(!state.drop_transactions.is_active(), "the drop confirmed");
        assert!(state.panel.is_open(), "reopen={reopen}");

        state.panel.take_press();
        state
            .finish_input_phase(&mut surfaces, &mut renderer, &config)
            .unwrap();
        assert_eq!(state.panel.is_open(), reopen);
    }
}

/// A peek is already on screen when the hotkey promotes it, so the pointer
/// entering the panel's display afterwards must not move it.
#[test]
fn a_cursor_peek_promoted_by_hotkey_does_not_jump_to_the_pointer() {
    use crate::config::PopupPosition;

    let mut config = small_panel_config();
    config.popup.position = PopupPosition::Cursor;
    let (niri_tx, _niri_rx) = unbounded();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1"]);
    let mut state = DaemonCore::new(build_sim_snapshot(1), Instant::now());
    surfaces.visible_popups = HashSet::from(["DP-1".to_string()]);
    state
        .panel
        .open_peek(HashSet::from(["DP-1".to_string()]), None);
    for _ in 0..2 {
        state.dirty = true;
        state.draw(&mut surfaces, &mut renderer, &config).unwrap();
    }
    let raised = panel_origin(&surfaces, &renderer);

    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    assert_eq!(state.panel.mode(), PopupMode::Manual);
    for (at, event) in [
        ((479.0, 100.0), UiEventKind::Leave),
        ((400.0, 200.0), UiEventKind::Enter),
    ] {
        send_popup_event(
            &mut state,
            &mut surfaces,
            &mut renderer,
            &config,
            &niri_tx,
            at,
            event,
        );
    }
    assert_eq!(panel_origin(&surfaces, &renderer), raised);
}

/// Niri reports the pointer on a new surface before that surface's first frame
/// callback. A later enter is the pointer arriving from another display.
#[test]
fn a_cursor_panel_stays_put_when_the_pointer_arrives_from_another_display() {
    use crate::config::PopupPosition;

    for on_this_display in [true, false] {
        let mut config = small_panel_config();
        config.popup.position = PopupPosition::Cursor;
        let (niri_tx, _niri_rx) = unbounded();
        let mut renderer = Renderer::new();
        let mut surfaces = FakeSurfaceSink::new(&["DP-1"]);
        let mut state = DaemonCore::new(build_sim_snapshot(1), Instant::now());
        // A second session starts over, so the panel opens at the cursor again.
        for session in 0..2 {
            state
                .show_manual_popup(&mut surfaces, &mut renderer, &config)
                .unwrap();
            state.dirty = true;
            state.draw(&mut surfaces, &mut renderer, &config).unwrap();
            let opened = panel_origin(&surfaces, &renderer);
            if !on_this_display {
                // The first frame callback is back and nothing has entered.
                state.dirty = true;
                state.draw(&mut surfaces, &mut renderer, &config).unwrap();
            }
            send_popup_event(
                &mut state,
                &mut surfaces,
                &mut renderer,
                &config,
                &niri_tx,
                (300.0 - 80.0 * f64::from(session), 30.0),
                UiEventKind::Enter,
            );
            let now = panel_origin(&surfaces, &renderer);
            assert_eq!(now != opened, on_this_display, "session {session}");
            state.hide(&mut surfaces, &mut renderer).unwrap();
            state.draw(&mut surfaces, &mut renderer, &config).unwrap();
        }
    }
}

/// A click focuses its target in Niri. While the panel stays open, the
/// selection has to go there too, or the next arrow key starts elsewhere.
#[test]
fn clicking_a_target_moves_the_selection_to_it() {
    use crate::config::{BarConfig, NavigationMode};
    use crate::render::HitTarget;
    use crate::selection::{selected_window, selected_workspace};

    let button = crate::daemon_core::BTN_LEFT;
    for navigation in [NavigationMode::Live, NavigationMode::Deferred] {
        // A window icon in the panel, then an empty workspace in the bar.
        for in_panel in [true, false] {
            let mut config = small_panel_config();
            config.behavior.navigation = navigation;
            config.behavior.close_on_window_click = false;
            config.behavior.close_on_outside_click = false;
            config.bars_enabled = true;
            config.bars = vec![BarConfig {
                output: "DP-1".into(),
                ..BarConfig::default()
            }];
            let (niri_tx, niri_rx) = unbounded();
            let mut renderer = Renderer::new();
            let mut surfaces = FakeSurfaceSink::new(&["DP-1"]);
            let mut state = DaemonCore::new(build_sim_snapshot(1), Instant::now());
            state
                .show_manual_popup(&mut surfaces, &mut renderer, &config)
                .unwrap();
            state.draw(&mut surfaces, &mut renderer, &config).unwrap();
            let surface = surfaces
                .surfaces()
                .into_iter()
                .find(|surface| (surface.kind == SurfaceKind::Popup) == in_panel)
                .unwrap();
            let rect = renderer
                .hit_zones(surface.id)
                .iter()
                .find(|zone| match &zone.target {
                    HitTarget::Window { window_id, .. } => in_panel && *window_id == 22,
                    HitTarget::Workspace { workspace_id } => !in_panel && *workspace_id == 3,
                    _ => false,
                })
                .expect("the target is on screen")
                .rect;
            let (x, y) = (
                f64::from(rect.x + rect.width / 2.0),
                f64::from(rect.y + rect.height / 2.0),
            );
            for event in [
                UiEventKind::Press { button },
                UiEventKind::Release { button },
            ] {
                let event = UiEvent {
                    surface_id: surface.id,
                    kind: surface.kind,
                    output: surface.output.clone(),
                    x,
                    y,
                    global_x: x,
                    global_y: y,
                    event,
                };
                state
                    .handle_ui_event(event, &mut surfaces, &mut renderer, &config, &niri_tx)
                    .unwrap();
            }
            assert!(niri_rx.try_recv().is_ok(), "the click reaches Niri");
            assert!(state.panel.is_open());
            assert_eq!(
                (
                    selected_workspace(&state.selection, &state.snapshot),
                    selected_window(&state.selection, &state.snapshot),
                ),
                if in_panel {
                    (Some(2), Some(22))
                } else {
                    (Some(3), None)
                },
                "{navigation:?} in_panel={in_panel}"
            );
            assert!(!state.selection.is_staged(), "nothing is left to confirm");
        }
    }
}

/// Clicking the empty part of a workspace row in the panel focuses that
/// workspace, moves selection to it, and honors `close_on_workspace_click`,
/// while leaving window drag-to-row, border drag, and outside clicks intact.
#[test]
fn clicking_an_empty_panel_workspace_row_focuses_it_and_keeps_gestures_working() {
    use crate::config::NavigationMode;
    use crate::niri::NiriCommand;
    use crate::render::HitTarget;
    use crate::selection::{selected_window, selected_workspace};

    let button = crate::daemon_core::BTN_LEFT;

    for close_on_click in [false, true] {
        for navigation in [NavigationMode::Live, NavigationMode::Deferred] {
            for target_ws in [2u64, 3u64] {
                let mut config = small_panel_config();
                config.popup.height = crate::config::ConfigLength::Pixels(360.0);
                config.popup.canvas_height = crate::config::ConfigLength::Pixels(340.0);
                config.behavior.navigation = navigation;
                config.behavior.close_on_workspace_click = close_on_click;
                config.behavior.close_on_outside_click = true;
                let (niri_tx, niri_rx) = unbounded();
                let mut renderer = Renderer::new();
                let mut surfaces = FakeSurfaceSink::new(&["DP-1"]);
                let mut state = DaemonCore::new(build_sim_snapshot(1), Instant::now());
                state
                    .show_manual_popup(&mut surfaces, &mut renderer, &config)
                    .unwrap();
                state.draw(&mut surfaces, &mut renderer, &config).unwrap();
                let surface = surfaces
                    .surfaces()
                    .into_iter()
                    .find(|surface| surface.kind == SurfaceKind::Popup)
                    .unwrap();

                // Pick a point on the workspace row that hits Canvas (not a window icon or gap).
                let row = renderer
                    .hit_zones(surface.id)
                    .iter()
                    .find(|zone| {
                        matches!(
                            zone.target,
                            HitTarget::Canvas { workspace_id, .. } if workspace_id == target_ws
                        )
                    })
                    .expect("workspace canvas zone exists")
                    .rect;
                let click_x = f64::from(row.x + 8.0);
                let click_y = f64::from(row.y + row.height * 0.5);
                assert!(
                    matches!(
                        renderer.hit_test(surface.id, click_x, click_y),
                        Some(HitTarget::Canvas { workspace_id, .. }) if *workspace_id == target_ws
                    ),
                    "click point must hit the empty part of workspace {target_ws}"
                );

                send_popup_event(
                    &mut state,
                    &mut surfaces,
                    &mut renderer,
                    &config,
                    &niri_tx,
                    (click_x, click_y),
                    UiEventKind::Press { button },
                );
                if state.panel.is_open() {
                    send_popup_event(
                        &mut state,
                        &mut surfaces,
                        &mut renderer,
                        &config,
                        &niri_tx,
                        (click_x, click_y),
                        UiEventKind::Release { button },
                    );
                }

                let sent = niri_rx
                    .try_recv()
                    .expect("clicking empty row must send FocusWorkspace to Niri");
                assert!(
                    matches!(sent.command, NiriCommand::FocusWorkspace(id) if id == target_ws),
                    "expected FocusWorkspace({target_ws}), got {:?}",
                    sent.command
                );
                assert_eq!(state.panel.is_open(), !close_on_click);
                if !close_on_click {
                    assert_eq!(
                        selected_workspace(&state.selection, &state.snapshot),
                        Some(target_ws),
                        "selection must follow the clicked workspace row"
                    );
                    let expected_win = if target_ws == 2 { Some(21) } else { None };
                    assert_eq!(
                        selected_window(&state.selection, &state.snapshot),
                        expected_win
                    );
                    assert!(!state.selection.is_staged());
                }
            }
        }
    }

    // Dragging a window onto a workspace row, dragging the panel border, and
    // clicking outside the panel must all still work.
    let mut config = small_panel_config();
    config.popup.height = crate::config::ConfigLength::Pixels(360.0);
    config.popup.canvas_height = crate::config::ConfigLength::Pixels(340.0);
    config.behavior.border_drag = true;
    config.behavior.close_on_drop = false;
    config.behavior.close_on_outside_click = true;
    config.behavior.close_on_workspace_click = false;
    let (niri_tx, niri_rx) = unbounded();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1"]);
    let mut state = DaemonCore::new(build_sim_snapshot(1), Instant::now());
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    state.draw(&mut surfaces, &mut renderer, &config).unwrap();
    let surface = surfaces
        .surfaces()
        .into_iter()
        .find(|surface| surface.kind == SurfaceKind::Popup)
        .unwrap();

    // 1. Window drag onto empty part of workspace 3 row.
    let win_rect = renderer
        .hit_zones(surface.id)
        .iter()
        .find(|zone| matches!(zone.target, HitTarget::Window { window_id: 11, .. }))
        .unwrap()
        .rect;
    let ws3_rect = renderer
        .hit_zones(surface.id)
        .iter()
        .find(|zone| {
            matches!(
                zone.target,
                HitTarget::Canvas {
                    workspace_id: 3,
                    ..
                }
            )
        })
        .unwrap()
        .rect;
    let start = (
        f64::from(win_rect.x + win_rect.width * 0.5),
        f64::from(win_rect.y + win_rect.height * 0.5),
    );
    let drop_at = (
        f64::from(ws3_rect.x + 8.0),
        f64::from(ws3_rect.y + ws3_rect.height * 0.5),
    );
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        start,
        UiEventKind::Press { button },
    );
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        drop_at,
        UiEventKind::Motion,
    );
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        drop_at,
        UiEventKind::Release { button },
    );
    let mut saw_move = false;
    while let Ok(req) = niri_rx.try_recv() {
        if matches!(
            req.command,
            NiriCommand::MoveTiled {
                window_id: 11,
                workspace_id: 3,
                ..
            }
        ) {
            saw_move = true;
        }
    }
    assert!(
        saw_move,
        "window drag onto workspace row must still dispatch MoveTiled"
    );

    // 2. Panel border drag moves the panel without focusing a workspace.
    let before_origin = panel_origin(&surfaces, &renderer);
    let panel_rect = renderer
        .hit_zones(surface.id)
        .iter()
        .find(|zone| matches!(zone.target, HitTarget::Panel))
        .unwrap()
        .rect;
    let border_start = (f64::from(panel_rect.x + 2.0), f64::from(panel_rect.y + 2.0));
    let border_end = (border_start.0 + 30.0, border_start.1 + 20.0);
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        border_start,
        UiEventKind::Press { button },
    );
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        border_end,
        UiEventKind::Motion,
    );
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        border_end,
        UiEventKind::Release { button },
    );
    state.dirty = true;
    state.draw(&mut surfaces, &mut renderer, &config).unwrap();
    assert_ne!(
        panel_origin(&surfaces, &renderer),
        before_origin,
        "border drag must still move the panel"
    );
    assert!(
        niri_rx.try_recv().is_err(),
        "border drag must not send a workspace focus command"
    );

    // 3. Outside click closes the panel.
    send_popup_event(
        &mut state,
        &mut surfaces,
        &mut renderer,
        &config,
        &niri_tx,
        (2.0, 2.0),
        UiEventKind::Press { button },
    );
    assert!(
        !state.panel.is_open(),
        "outside click must still close the panel"
    );
}
