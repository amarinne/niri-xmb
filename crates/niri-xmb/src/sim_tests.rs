//! Seeded Deterministic Simulation Tests (DST) for the daemon core loop,
//! integrated drop planning + transaction reconciliation, and Wayland wheel
//! accumulation + bar workspace scrolling.
//!
//! Uses a zero-dependency splitmix64 PRNG. Every assertion prints the failing
//! seed and step trace so failures replay deterministically. Set
//! `NIRI_XMB_SIM_SEEDS` to widen the sweep locally.

use crate::config::{Config, GamepadMode, PopupOutputs, PopupSurfaceMode, PopupVerb};
use crate::control::ControlSources;
use crate::daemon_core::{BAR_SCROLL_TARGET_GRACE, BarScrollState, DaemonCore};
use crate::drop_plan::{DropPoint, DropPolicy, DropProjection, DropRequest, DropTarget, plan_drop};
use crate::drop_transaction::{DROP_FAILURE_RECONCILE, DropTransactionState};
use crate::focus::FOCUS_SETTLE;
use crate::gamepad::GamepadEvent;
use crate::input::{BarScrollPolicy, queue_workspace_scroll};
use crate::ipc::{self, ControlCommand, ControlRequest};
use crate::model::{OutputModel, Snapshot, WindowModel, WorkspaceModel};
use crate::niri::{
    ActionStep, ActionStepFailure, ActionTransactionResult, NiriHealthUpdate, NiriRequest,
    RestorationStatus,
};
use crate::panel::PopupMode;
use crate::render::Renderer;
use crate::subscribe::SubscriptionHub;
use crate::surface_sink::SurfaceSink;
use crate::wayland::{
    AxisFrame, CONTINUOUS_STEP_THRESHOLD, DamageRect, PopupInput, ScrollAxis, ScrollSource,
    ScrollTarget, SurfaceInfo, SurfaceKind, UiEvent, UiEventKind, WheelStepAccumulator,
};
use anyhow::Result;
use crossbeam_channel::{bounded, unbounded};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct SimRng(u64);

impl SimRng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9e37_79b9_7f4a_7c15))
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn range_usize(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next_u64() as usize) % upper
        }
    }

    fn range_i32(&mut self, min: i32, max: i32) -> i32 {
        let span = (i64::from(max) - i64::from(min) + 1) as u64;
        (i64::from(min) + (self.next_u64() % span) as i64) as i32
    }

    fn chance(&mut self, numerator: u64, denominator: u64) -> bool {
        (self.next_u64() % denominator) < numerator
    }
}

fn sim_seed_count(default: u64) -> u64 {
    std::env::var("NIRI_XMB_SIM_SEEDS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|count| *count > 0)
        .unwrap_or(default)
}

/// Deterministic in-memory `SurfaceSink` recording popup visibility, input
/// modes, and virtual-pointer events without touching Wayland.
struct FakeSurfaceSink {
    outputs: Vec<String>,
    visible_popups: HashSet<String>,
    popup_input: PopupInput,
    capture_outside: bool,
    keyboard_focus: bool,
    held_pointer_buttons: HashSet<u32>,
    presented_frames: usize,
}

impl FakeSurfaceSink {
    fn new(outputs: &[&str]) -> Self {
        Self {
            outputs: outputs.iter().map(|name| (*name).to_string()).collect(),
            visible_popups: HashSet::new(),
            popup_input: PopupInput::NONE,
            capture_outside: false,
            keyboard_focus: false,
            held_pointer_buttons: HashSet::new(),
            presented_frames: 0,
        }
    }
}

impl SurfaceSink for FakeSurfaceSink {
    fn surfaces(&self) -> Vec<SurfaceInfo> {
        let mut list = Vec::new();
        for (index, output) in self.outputs.iter().enumerate() {
            list.push(SurfaceInfo {
                id: index + 1,
                kind: SurfaceKind::Bar(index),
                output: output.clone(),
                global_x: (index as f64) * 480.0,
                global_y: 0.0,
                width: 480,
                height: 28,
                configured: true,
                frame_ready: true,
                needs_full_redraw: false,
                scale_factor: 1,
            });
            if self.visible_popups.contains(output) {
                list.push(SurfaceInfo {
                    id: 100 + index,
                    kind: SurfaceKind::Popup,
                    output: output.clone(),
                    global_x: (index as f64) * 480.0,
                    global_y: 0.0,
                    width: 480,
                    height: 270,
                    configured: true,
                    frame_ready: true,
                    needs_full_redraw: false,
                    scale_factor: 1,
                });
            }
        }
        list
    }

    fn popup_has_keyboard_focus(&self) -> bool {
        self.keyboard_focus && !self.visible_popups.is_empty() && self.popup_input.keyboard
    }

    fn cursor_restore_available(&self) -> bool {
        true
    }

    fn show_popups(&mut self, outputs: &[String], capture_outside: bool) -> Result<()> {
        self.show_popups_with(outputs, PopupInput::FULL, capture_outside)
    }

    fn show_popups_with(
        &mut self,
        outputs: &[String],
        input: PopupInput,
        capture_outside: bool,
    ) -> Result<()> {
        self.visible_popups = outputs.iter().cloned().collect();
        self.popup_input = input;
        self.capture_outside = capture_outside;
        self.keyboard_focus = input.keyboard && !self.visible_popups.is_empty();
        Ok(())
    }

    fn set_popup_input(&mut self, input: PopupInput, capture_outside: bool) -> Result<()> {
        if !self.visible_popups.is_empty() {
            self.popup_input = input;
            self.capture_outside = capture_outside;
            self.keyboard_focus = input.keyboard;
        }
        Ok(())
    }

    fn set_popup_input_rect(&mut self, _surface_id: usize, _rect: DamageRect) -> Result<()> {
        Ok(())
    }

    fn hide_all_popups(&mut self) -> Result<()> {
        self.visible_popups.clear();
        self.popup_input = PopupInput::NONE;
        self.capture_outside = false;
        self.keyboard_focus = false;
        Ok(())
    }

    fn present(
        &mut self,
        _surface_id: usize,
        _pixels: &[u8],
        _current_damage: Option<DamageRect>,
    ) -> Result<bool> {
        self.presented_frames += 1;
        Ok(true)
    }

    fn replay_pointer_click(&mut self, _global_x: f64, _global_y: f64, _button: u32) -> bool {
        true
    }

    fn pointer_motion(&mut self, _dx: f64, _dy: f64) -> bool {
        true
    }

    fn pointer_button(&mut self, button: u32, pressed: bool) -> bool {
        if pressed {
            self.held_pointer_buttons.insert(button);
        } else {
            self.held_pointer_buttons.remove(&button);
        }
        true
    }

    fn pointer_scroll(&mut self, _vertical: f64, _horizontal: f64) -> bool {
        true
    }
}

fn sim_window(id: u64, workspace_id: u64, column: Option<usize>, floating: bool) -> WindowModel {
    WindowModel {
        id,
        workspace_id,
        app_id: format!("app-{id}"),
        title: format!("Window {id}"),
        focused: false,
        urgent: false,
        floating,
        column,
        tile_width: 400.0,
        tile_height: 300.0,
        x: floating.then_some(120.0),
        y: floating.then_some(120.0),
    }
}

/// Two outputs (`DP-1`, `DP-2`), each with populated workspaces plus a trailing
/// empty workspace (matching Niri's layout model).
fn build_sim_snapshot(generation: u64) -> Snapshot {
    let make_ws = |id: u64, index: u8, active: bool, focused: bool, win_ids: &[u64]| {
        let mut columns: BTreeMap<usize, BTreeMap<usize, WindowModel>> = BTreeMap::new();
        for (col_idx, &wid) in win_ids.iter().enumerate() {
            let mut w = sim_window(wid, id, Some(col_idx + 1), false);
            w.focused = focused && col_idx == 0;
            columns.entry(col_idx + 1).or_default().insert(1, w);
        }
        WorkspaceModel {
            id,
            index,
            name: None,
            active,
            focused,
            urgent: false,
            active_window: win_ids.first().copied(),
            columns,
            floating: Vec::new(),
        }
    };

    let outputs = BTreeMap::from([
        (
            "DP-1".to_string(),
            OutputModel {
                name: "DP-1".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                workspaces: vec![
                    make_ws(1, 1, true, true, &[11, 12, 13]),
                    make_ws(2, 2, false, false, &[21, 22]),
                    make_ws(3, 3, false, false, &[]),
                ],
            },
        ),
        (
            "DP-2".to_string(),
            OutputModel {
                name: "DP-2".into(),
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
                workspaces: vec![
                    make_ws(4, 1, true, false, &[41, 42]),
                    make_ws(5, 2, false, false, &[]),
                ],
            },
        ),
    ]);

    Snapshot {
        outputs,
        focused_window: Some(11),
        overview_open: false,
        generation,
        content_revision: 0,
    }
}

fn focus_workspace_in_snapshot(snapshot: &mut Snapshot, target_output: &str, target_ws_id: u64) {
    snapshot.generation += 1;
    let mut next_focused_window = None;
    for (name, output) in &mut snapshot.outputs {
        let on_target_output = name == target_output;
        for ws in &mut output.workspaces {
            let is_target = on_target_output && ws.id == target_ws_id;
            if on_target_output {
                ws.active = is_target;
            }
            ws.focused = is_target;
            for col in ws.columns.values_mut() {
                for w in col.values_mut() {
                    w.focused = false;
                }
            }
            for w in &mut ws.floating {
                w.focused = false;
            }
            if is_target {
                next_focused_window = ws
                    .active_window
                    .or_else(|| ws.windows().next().map(|w| w.id));
                if let Some(fid) = next_focused_window {
                    for col in ws.columns.values_mut() {
                        for w in col.values_mut() {
                            if w.id == fid {
                                w.focused = true;
                            }
                        }
                    }
                }
            }
        }
    }
    snapshot.focused_window = next_focused_window;
}

fn assert_daemon_invariants(
    seed: u64,
    step: usize,
    trace: &[String],
    state: &DaemonCore,
    surfaces: &FakeSurfaceSink,
    config: &Config,
    animating: bool,
) {
    let ctx = || format!("seed={seed} step={step} trace={trace:?}");

    // 1. PanelSession and FakeSurfaceSink visibility must never diverge.
    let mode = state.panel.mode();
    assert_eq!(
        mode == PopupMode::Hidden,
        !state.panel.is_open(),
        "Hidden/is_open mismatch: {}",
        ctx()
    );
    assert_eq!(
        state.panel.is_open(),
        !state.panel.outputs().is_empty(),
        "is_open/outputs mismatch: {}",
        ctx()
    );
    assert_eq!(
        state.panel.outputs(),
        &surfaces.visible_popups,
        "panel outputs diverged from SurfaceSink: {}",
        ctx()
    );

    // 2. Peek invariants: Hidden and Manual carry no peek timers or live pointer flag.
    if !mode.is_peek() {
        assert_eq!(
            state.panel.peek_deadline(),
            None,
            "non-peek mode kept peek deadline: {}",
            ctx()
        );
        assert_eq!(
            state.panel.peek_pointer_at(),
            None,
            "non-peek mode kept peek pointer grace: {}",
            ctx()
        );
        assert!(
            !state.panel.peek_pointer_live(),
            "non-peek mode kept peek pointer live: {}",
            ctx()
        );
    }
    if mode == PopupMode::PeekArmed {
        assert_eq!(
            state.panel.peek_deadline(),
            None,
            "armed peek must not carry a deadline: {}",
            ctx()
        );
    }

    // 3. Overview suppresses active peek overlays.
    if state.snapshot.overview_open {
        assert!(!mode.is_peek(), "overview_open must clear peek: {}", ctx());
    }

    // 4. Pinned preview clears as soon as no drop transaction is active (post-draw).
    if !state.drop_transactions.is_active() {
        assert!(
            state.pinned_preview.is_none(),
            "pinned_preview outlived drop transaction: {}",
            ctx()
        );
    }

    // 5. Gamepad pointer buttons never stay held while Manual popup is open.
    if mode == PopupMode::Manual {
        assert!(
            state.gamepad_pointer_buttons.is_empty(),
            "gamepad pointer buttons stuck in manual mode: {}",
            ctx()
        );
    }

    // 6. next_wait must wake at or before every pending deadline.
    let wait = state.next_wait(config, animating, state.now);
    let check_at = |label: &str, deadline: Instant| {
        let expected = deadline.saturating_duration_since(state.now);
        assert!(
            wait <= expected,
            "next_wait ({wait:?}) overshot {label} ({expected:?}): {}",
            ctx()
        );
    };
    if let Some(since) = state.focus.pending_since() {
        check_at("focus_settle", since + FOCUS_SETTLE);
    }
    if let Some(deadline) = state.panel.peek_deadline() {
        check_at("peek_deadline", deadline);
    }
    if let Some(at) = state.panel.peek_pointer_at() {
        check_at("peek_pointer_at", at);
    }
    if let Some((_, since)) = state.panel.follow_candidate() {
        check_at(
            "follow_candidate",
            *since + Duration::from_millis(config.popup.follow_delay_ms),
        );
    }
    if let Some(deadline) = state.drop_transactions.next_deadline() {
        check_at("drop_transaction", deadline);
    }
}

#[test]
fn daemon_core_seeded_dst() {
    let seeds = sim_seed_count(128);
    let base_now = Instant::now();
    // Share one font-loaded Renderer across seeds and clear per-seed offsets.
    let mut renderer = Renderer::new();

    for seed in 0..seeds {
        renderer.clear_popup_offsets();
        let mut rng = SimRng::new(seed);
        let mut config = Config::default();
        config.peek.enabled = true;
        config.peek.pointer_takeover = rng.chance(3, 4);
        config.peek.border_drag = rng.chance(1, 2);
        config.peek.duration_ms = 300;
        config.peek.click_through_delay_ms = 50;
        config.peek.pointer_leave_delay_ms = 80;
        config.behavior.close_on_external_focus_change = rng.chance(1, 2);
        config.behavior.close_on_outside_click = rng.chance(3, 4);
        config.behavior.close_on_escape = true;
        config.behavior.close_on_drop = rng.chance(1, 2);
        config.behavior.border_drag = rng.chance(1, 2);
        config.popup.outputs = if rng.chance(1, 3) {
            PopupOutputs::All
        } else {
            PopupOutputs::Focused
        };
        config.popup.surface_mode = if rng.chance(1, 2) {
            PopupSurfaceMode::FollowActive
        } else {
            PopupSurfaceMode::Fixed
        };
        config.popup.follow_delay_ms = 100;
        config.animation.enabled = false;

        let mut world_snapshot = build_sim_snapshot(1);
        let hub = Arc::new(SubscriptionHub::new());
        let mut state =
            DaemonCore::with_subscriptions(world_snapshot.clone(), Arc::clone(&hub), base_now);
        state.niri_health.apply(NiriHealthUpdate::EventConnected);
        let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
        let (niri_tx, niri_rx) = unbounded::<NiriRequest>();
        let mut keyboard_emitter = None;
        let mut trace: Vec<String> = Vec::new();
        let mut in_flight_drop_ids: Vec<u64> = Vec::new();

        for step in 0..120usize {
            // Advance virtual clock either to exact next deadline or random step.
            let dt = if rng.chance(1, 3) {
                state.next_wait(&config, false, state.now)
            } else {
                Duration::from_millis(rng.range_i32(0, 350) as u64)
            };
            state.now += dt;

            // Inject 1..=3 random events per tick.
            let events_this_tick = 1 + rng.range_usize(3);
            for _ in 0..events_this_tick {
                match rng.range_usize(10) {
                    0 => {
                        // Switch workspace on DP-1 or DP-2.
                        let (out, ws_id) = match rng.range_usize(4) {
                            0 => ("DP-1", 1),
                            1 => ("DP-1", 2),
                            2 => ("DP-1", 3),
                            _ => ("DP-2", 4),
                        };
                        focus_workspace_in_snapshot(&mut world_snapshot, out, ws_id);
                        trace.push(format!("snap({out},ws={ws_id})"));
                        state
                            .sync_snapshot(
                                world_snapshot.clone(),
                                &config,
                                &mut surfaces,
                                &mut renderer,
                            )
                            .unwrap();
                    }
                    1 => {
                        // Toggle overview.
                        world_snapshot.overview_open = !world_snapshot.overview_open;
                        world_snapshot.generation += 1;
                        trace.push(format!("overview({})", world_snapshot.overview_open));
                        state
                            .sync_snapshot(
                                world_snapshot.clone(),
                                &config,
                                &mut surfaces,
                                &mut renderer,
                            )
                            .unwrap();
                    }
                    2 => {
                        // Window open/close lifecycle churn (incidental focus).
                        let ws = &mut world_snapshot.outputs.get_mut("DP-1").unwrap().workspaces[0];
                        if ws.columns.contains_key(&9) {
                            ws.columns.remove(&9);
                            trace.push("win_close(909)".into());
                        } else {
                            ws.columns
                                .entry(9)
                                .or_default()
                                .insert(1, sim_window(909, 1, Some(9), false));
                            trace.push("win_open(909)".into());
                        }
                        world_snapshot.generation += 1;
                        state
                            .sync_snapshot(
                                world_snapshot.clone(),
                                &config,
                                &mut surfaces,
                                &mut renderer,
                            )
                            .unwrap();
                    }
                    3 => {
                        // Control command.
                        let cmd = match rng.range_usize(7) {
                            0 => ControlCommand::Show,
                            1 => ControlCommand::Hide,
                            2 => ControlCommand::Toggle,
                            3 => ControlCommand::CycleWorkspace {
                                output: "DP-1".into(),
                                delta: if rng.chance(1, 2) { 1 } else { -1 },
                            },
                            4 => ControlCommand::FocusWindow { window_id: 12 },
                            5 => ControlCommand::Drop {
                                source_window_id: 11,
                                target_workspace_id: 2,
                                target_window_id: Some(21),
                                fraction: 0.1,
                                cursor_x: Some(-50.0),
                                cursor_y: Some(100.0),
                            },
                            _ => ControlCommand::Status,
                        };
                        trace.push(format!("ctrl({cmd:?})"));
                        let (reply_tx, _reply_rx) = bounded(1);
                        state
                            .handle_control(
                                ControlRequest {
                                    command: cmd,
                                    reply: reply_tx,
                                },
                                &mut surfaces,
                                &mut renderer,
                                &config,
                                &niri_tx,
                                ControlSources {
                                    gamepad: None,
                                    subscriptions: &hub,
                                },
                            )
                            .unwrap();
                    }
                    4..=6 => {
                        // UI pointer / key / scroll event.
                        let surface_id = 100;
                        let kind = if rng.chance(4, 5) {
                            SurfaceKind::Popup
                        } else {
                            SurfaceKind::Bar(0)
                        };
                        let ui_kind = match rng.range_usize(7) {
                            0 => UiEventKind::Enter,
                            1 => UiEventKind::Motion,
                            2 => UiEventKind::Leave,
                            3 => UiEventKind::Press { button: 272 },
                            4 => UiEventKind::Release { button: 272 },
                            5 => UiEventKind::Key {
                                keysym: if rng.chance(1, 2) { 0xff1b } else { 0xff0d },
                            },
                            _ => UiEventKind::Scroll {
                                axis: ScrollAxis::Vertical,
                                steps: if rng.chance(1, 2) { 1 } else { -1 },
                                target: if rng.chance(1, 2) {
                                    ScrollTarget::Hovered
                                } else {
                                    ScrollTarget::Focused
                                },
                            },
                        };
                        let x = rng.range_i32(0, 479) as f64;
                        let y = rng.range_i32(0, 269) as f64;
                        trace.push(format!("ui({kind:?},{ui_kind:?})"));
                        state
                            .handle_ui_event(
                                UiEvent {
                                    surface_id,
                                    kind,
                                    output: "DP-1".into(),
                                    x,
                                    y,
                                    global_x: x,
                                    global_y: y,
                                    event: ui_kind,
                                },
                                &mut surfaces,
                                &mut renderer,
                                &config,
                                &niri_tx,
                            )
                            .unwrap();
                    }
                    7 => {
                        // Gamepad event.
                        let gp = match rng.range_usize(5) {
                            0 => GamepadEvent::ModeChanged(if rng.chance(1, 2) {
                                GamepadMode::Navi
                            } else {
                                GamepadMode::Game
                            }),
                            1 => GamepadEvent::Popup(PopupVerb::Close),
                            2 => GamepadEvent::Popup(PopupVerb::Down),
                            3 => GamepadEvent::PointerButton {
                                button: 272,
                                pressed: rng.chance(1, 2),
                            },
                            _ => GamepadEvent::Navi(crate::config::NaviAction::XmbToggle),
                        };
                        trace.push(format!("gp({gp:?})"));
                        state
                            .handle_gamepad_event(
                                gp,
                                &mut surfaces,
                                &mut renderer,
                                &config,
                                &niri_tx,
                                &mut keyboard_emitter,
                            )
                            .unwrap();
                    }
                    8 => {
                        // Deliver an action transaction result (valid or orphan).
                        while let Ok(req) = niri_rx.try_recv() {
                            if let Some(id) = req.request_id {
                                in_flight_drop_ids.push(id);
                            }
                        }
                        if let Some(id) = in_flight_drop_ids.pop() {
                            let failed = rng.chance(1, 3);
                            trace.push(format!("tx_result(id={id},failed={failed})"));
                            state.drop_transactions.record_action_result(
                                ActionTransactionResult {
                                    request_id: id,
                                    completed_steps: vec![ActionStep::MoveToWorkspace],
                                    failure: failed.then(|| ActionStepFailure {
                                        step: ActionStep::MoveColumn,
                                        error: "simulated".into(),
                                    }),
                                    focus_restoration: RestorationStatus::Completed,
                                    cursor_restoration: RestorationStatus::NotRequested,
                                },
                                state.now,
                            );
                        }
                    }
                    _ => {
                        // Niri event stream flap.
                        let up = rng.chance(3, 4);
                        state.niri_health.apply(if up {
                            NiriHealthUpdate::EventConnected
                        } else {
                            NiriHealthUpdate::EventDisconnected("sim drop".into())
                        });
                        trace.push(format!("stream({up})"));
                    }
                }
            }

            // Standard tick lifecycle (mirrors run_daemon).
            state.flush_snapshot_publish(&hub, None);
            state.reconcile_drops(&mut surfaces, &mut renderer).unwrap();
            let mode_before_peek = state.panel.mode();
            state
                .raise_peek(&config, &mut surfaces, &mut renderer)
                .unwrap();
            if mode_before_peek == PopupMode::Manual {
                assert_eq!(
                    state.panel.mode(),
                    PopupMode::Manual,
                    "peek stole a manual session: seed={seed} step={step} trace={trace:?}"
                );
            }
            state.expire_peek(&mut surfaces, &mut renderer).unwrap();
            state.take_peek_pointer(&mut surfaces).unwrap();
            state
                .finish_input_phase(&mut surfaces, &mut renderer, &config)
                .unwrap();
            state
                .close_lost_popup(&mut surfaces, &mut renderer, &config)
                .unwrap();
            let animating = state.draw(&mut surfaces, &mut renderer, &config).unwrap();

            assert_daemon_invariants(seed, step, &trace, &state, &surfaces, &config, animating);
            if trace.len() > 24 {
                trace.drain(0..trace.len() - 24);
            }
        }
    }
}

/// Apply an exact drop projection to a snapshot so our mock Niri can confirm
/// real planned moves deterministically.
fn apply_exact_projection(snapshot: &mut Snapshot, projection: &DropProjection) -> bool {
    let DropProjection::Exact(workspaces) = projection else {
        return false;
    };
    let all_windows: BTreeMap<u64, WindowModel> = snapshot
        .outputs
        .values()
        .flat_map(|o| o.workspaces.iter())
        .flat_map(|w| w.windows())
        .map(|w| (w.id, w.clone()))
        .collect();
    for expected in workspaces {
        for output in snapshot.outputs.values_mut() {
            for ws in &mut output.workspaces {
                if ws.id != expected.workspace_id {
                    continue;
                }
                ws.columns = expected
                    .columns
                    .iter()
                    .enumerate()
                    .map(|(col_idx, ids)| {
                        let col = ids
                            .iter()
                            .enumerate()
                            .filter_map(|(row_idx, id)| {
                                let mut w = all_windows.get(id)?.clone();
                                w.workspace_id = ws.id;
                                w.floating = false;
                                w.column = Some(col_idx + 1);
                                Some((row_idx + 1, w))
                            })
                            .collect::<BTreeMap<_, _>>();
                        (col_idx + 1, col)
                    })
                    .filter(|(_, col)| !col.is_empty())
                    .collect();
                ws.floating = expected
                    .floating
                    .iter()
                    .filter_map(|id| {
                        let mut w = all_windows.get(id)?.clone();
                        w.workspace_id = ws.id;
                        w.floating = true;
                        w.column = None;
                        Some(w)
                    })
                    .collect();
            }
        }
    }
    snapshot.generation += 1;
    true
}

#[test]
fn drop_plan_and_transaction_seeded_dst() {
    let seeds = sim_seed_count(200);
    let base_now = Instant::now();

    for seed in 0..seeds {
        let mut rng = SimRng::new(seed ^ 0x55aa_55aa_1234_5678);
        let mut snapshot = build_sim_snapshot(10);
        let mut tx_state = DropTransactionState::default();
        let (niri_tx, niri_rx) = unbounded::<NiriRequest>();
        let mut now = base_now;

        for op_idx in 0..25usize {
            // Collect live windows and workspaces.
            let win_ids: Vec<u64> = snapshot
                .outputs
                .values()
                .flat_map(|o| o.workspaces.iter())
                .flat_map(|w| w.windows())
                .map(|w| w.id)
                .collect();
            let ws_ids: Vec<u64> = snapshot
                .outputs
                .values()
                .flat_map(|o| o.workspaces.iter())
                .map(|w| w.id)
                .collect();
            let source_window_id = win_ids[rng.range_usize(win_ids.len())];
            let target_ws = ws_ids[rng.range_usize(ws_ids.len())];
            let target = match rng.range_usize(4) {
                0 => DropTarget::Workspace {
                    workspace_id: target_ws,
                },
                1 => {
                    let tw = win_ids[rng.range_usize(win_ids.len())];
                    let tw_ws = snapshot.window(tw).unwrap().workspace_id;
                    DropTarget::Window {
                        workspace_id: tw_ws,
                        window_id: tw,
                        fraction: if rng.chance(1, 2) { 0.1 } else { 0.9 },
                        canvas_point: None,
                    }
                }
                2 => DropTarget::Canvas {
                    workspace_id: target_ws,
                    point: DropPoint { x: 0.5, y: 0.5 },
                },
                _ => DropTarget::WorkspaceInsert {
                    output: if rng.chance(1, 2) { "DP-1" } else { "DP-2" }.into(),
                    index: 1 + rng.range_usize(2),
                },
            };
            let policy = DropPolicy {
                allow_column_join: false,
                empty_drop_floats: rng.chance(1, 3),
                floating_drop_tiles: rng.chance(2, 3),
                focus_after_drop: rng.chance(1, 2),
            };
            let plan = match plan_drop(
                &snapshot,
                DropRequest {
                    source_window_id,
                    target,
                    policy,
                    preserved_focus: snapshot.focused_window,
                    restore_cursor: None,
                },
            ) {
                Ok(plan) => plan,
                Err(_) => continue,
            };

            // Verify stale generation is always rejected.
            if rng.chance(1, 5) {
                let mut stale_plan = plan.clone();
                stale_plan.base_generation = snapshot.generation.saturating_sub(1);
                assert_eq!(
                    tx_state.submit(stale_plan, &snapshot, None, &niri_tx, now, false),
                    Err("stale drop plan"),
                    "seed={seed} op={op_idx}"
                );
            }

            let (reply_tx, reply_rx) = bounded(1);
            let req_id = tx_state
                .submit(
                    plan.clone(),
                    &snapshot,
                    Some(reply_tx),
                    &niri_tx,
                    now,
                    false,
                )
                .unwrap_or_else(|e| panic!("seed={seed} op={op_idx} submit failed: {e}"));
            assert!(niri_rx.try_recv().is_ok());
            assert!(tx_state.is_active());
            assert_eq!(tx_state.status_json()["state"], "executing");
            assert!(tx_state.next_deadline().is_some());

            // Overlapping submit must always be rejected while active.
            assert_eq!(
                tx_state.submit(plan.clone(), &snapshot, None, &niri_tx, now, false),
                Err("drop transaction already active"),
                "seed={seed} op={op_idx}"
            );

            // Inject orphan/wrong-id result occasionally; must never corrupt active tx.
            if rng.chance(1, 4) {
                tx_state.record_action_result(
                    ActionTransactionResult {
                        request_id: req_id.wrapping_add(99),
                        completed_steps: vec![ActionStep::FocusWindow],
                        failure: None,
                        focus_restoration: RestorationStatus::Completed,
                        cursor_restoration: RestorationStatus::NotRequested,
                    },
                    now,
                );
                assert_eq!(tx_state.status_json()["state"], "executing");
            }

            // Simulate one of 5 Niri execution paths.
            let scenario = rng.range_usize(5);
            let mut stream_up = true;
            match scenario {
                0 => {
                    // Action completes and exact projection lands in snapshot.
                    now += Duration::from_millis(rng.range_i32(1, 200) as u64);
                    tx_state.record_action_result(
                        ActionTransactionResult {
                            request_id: req_id,
                            completed_steps: vec![ActionStep::MoveToWorkspace],
                            failure: None,
                            focus_restoration: RestorationStatus::Completed,
                            cursor_restoration: RestorationStatus::NotRequested,
                        },
                        now,
                    );
                    assert_eq!(tx_state.status_json()["state"], "confirming");
                    let applied = apply_exact_projection(&mut snapshot, &plan.projection);
                    tx_state.reconcile(&snapshot, stream_up, now);
                    if !applied {
                        // Unsupported projection (e.g., NewWorkspace) times out cleanly.
                        now += ipc::DROP_CONFIRM_TIMEOUT + Duration::from_millis(1);
                        tx_state.reconcile(&snapshot, stream_up, now);
                    }
                }
                1 => {
                    // Action fails partway; must hold for DROP_FAILURE_RECONCILE.
                    now += Duration::from_millis(10);
                    tx_state.record_action_result(
                        ActionTransactionResult {
                            request_id: req_id,
                            completed_steps: vec![ActionStep::MoveToWorkspace],
                            failure: Some(ActionStepFailure {
                                step: ActionStep::MoveColumn,
                                error: "sim rejected".into(),
                            }),
                            focus_restoration: RestorationStatus::Completed,
                            cursor_restoration: RestorationStatus::NotRequested,
                        },
                        now,
                    );
                    tx_state.reconcile(&snapshot, true, now + Duration::from_millis(1));
                    assert!(
                        reply_rx.try_recv().is_err(),
                        "failure replied before reconcile window: seed={seed} op={op_idx}"
                    );
                    now += DROP_FAILURE_RECONCILE + Duration::from_millis(1);
                    tx_state.reconcile(&snapshot, true, now);
                }
                2 => {
                    // Action worker stalls past DROP_ACTION_BUDGET.
                    now += ipc::DROP_ACTION_BUDGET + Duration::from_millis(1);
                    tx_state.reconcile(&snapshot, true, now);
                    assert_eq!(
                        tx_state.submit(plan.clone(), &snapshot, None, &niri_tx, now, false),
                        Err("previous drop still settling"),
                        "seed={seed} op={op_idx}"
                    );
                    tx_state.record_action_result(
                        ActionTransactionResult {
                            request_id: req_id,
                            completed_steps: Vec::new(),
                            failure: Some(ActionStepFailure {
                                step: ActionStep::FocusWindow,
                                error: "drop action expired before execution".into(),
                            }),
                            focus_restoration: RestorationStatus::NotRequested,
                            cursor_restoration: RestorationStatus::NotRequested,
                        },
                        now,
                    );
                }
                3 => {
                    // Event stream drops during confirmation.
                    now += Duration::from_millis(10);
                    tx_state.record_action_result(
                        ActionTransactionResult {
                            request_id: req_id,
                            completed_steps: vec![ActionStep::MoveToWorkspace],
                            failure: None,
                            focus_restoration: RestorationStatus::Completed,
                            cursor_restoration: RestorationStatus::NotRequested,
                        },
                        now,
                    );
                    stream_up = false;
                    tx_state.reconcile(&snapshot, stream_up, now);
                }
                _ => {
                    // Action returns ok but snapshot never matches -> confirmation timeout.
                    now += Duration::from_millis(10);
                    tx_state.record_action_result(
                        ActionTransactionResult {
                            request_id: req_id,
                            completed_steps: vec![ActionStep::MoveToWorkspace],
                            failure: None,
                            focus_restoration: RestorationStatus::Completed,
                            cursor_restoration: RestorationStatus::NotRequested,
                        },
                        now,
                    );
                    now += ipc::DROP_CONFIRM_TIMEOUT + Duration::from_millis(1);
                    tx_state.reconcile(&snapshot, true, now);
                }
            }

            assert!(
                !tx_state.is_active(),
                "transaction stayed active after deadline: seed={seed} op={op_idx} scenario={scenario}"
            );
            assert!(tx_state.next_deadline().is_none());
            let reply = reply_rx
                .try_recv()
                .unwrap_or_else(|_| panic!("missing reply: seed={seed} op={op_idx}"));
            assert!(
                reply_rx.try_recv().is_err(),
                "duplicate reply: seed={seed} op={op_idx}"
            );
            if reply == "ok\n" {
                assert!(
                    plan.postcondition_matches(&snapshot),
                    "ok reply without matching postcondition: seed={seed} op={op_idx}"
                );
            } else if !stream_up && !plan.postcondition_matches(&snapshot) {
                assert_eq!(
                    reply, "error: Niri event stream unavailable\n",
                    "disconnected stream with unmatched postcondition must report unavailable: seed={seed} op={op_idx}"
                );
            }
        }
    }
}

#[test]
fn wheel_and_bar_scroll_seeded_dst() {
    let seeds = sim_seed_count(256);
    let snapshot = build_sim_snapshot(1);
    let ws_ids: Vec<u64> = snapshot.outputs["DP-1"]
        .workspaces
        .iter()
        .map(|w| w.id)
        .collect();
    let base_now = Instant::now();

    for seed in 0..seeds {
        let mut rng = SimRng::new(seed ^ 0xdead_beef_cafe_babe);

        // Part A: Pure value120 conservation across partial packets, reversals,
        // and axis_stop events.
        let mut v120_wheel = WheelStepAccumulator::default();
        let mut total_v120: i64 = 0;
        let mut total_steps: i64 = 0;
        for step in 0..80usize {
            let mut frame = AxisFrame::default();
            if rng.chance(1, 6) {
                let rem_before = v120_wheel.value120_remainder();
                frame.add(0, 0, 0.0, true);
                let s = v120_wheel.steps(frame, Some(ScrollSource::Wheel));
                assert_eq!(s, 0, "stop frame emitted step: seed={seed} step={step}");
                assert_eq!(
                    v120_wheel.value120_remainder(),
                    rem_before,
                    "axis_stop must preserve value120 remainder: seed={seed} step={step}"
                );
                assert_eq!(v120_wheel.continuous_remainder(), 0.0);
                continue;
            }
            let packet = match rng.range_usize(6) {
                0 => 15,
                1 => -15,
                2 => 30,
                3 => -30,
                4 => rng.range_i32(-360, 360),
                _ => 120,
            };
            frame.add(packet, packet / 120, f64::from(packet) / 8.0, false);
            total_v120 += i64::from(packet);
            let emitted = v120_wheel.steps(frame, Some(ScrollSource::Wheel));
            total_steps += i64::from(emitted);
            assert!(
                v120_wheel.value120_remainder().abs() < 120,
                "remainder out of bounds: seed={seed} step={step}"
            );
            assert_eq!(
                total_steps * 120 + v120_wheel.value120_remainder(),
                total_v120,
                "value120 conservation violated: seed={seed} step={step}"
            );
        }

        // Part B: Continuous (touchpad) + integrated BarScrollState invariants.
        let mut cont_wheel = WheelStepAccumulator::default();
        let mut bar_scroll = BarScrollState::default();
        let repeat = Duration::from_millis(75);
        let wrap = rng.chance(1, 2);
        let mut now = base_now;
        let mut last_emitted_at: Option<Instant> = None;
        let mut last_ws_idx: Option<usize> = None;
        let mut hovered = Some(ws_ids[0]);

        for step in 0..80usize {
            let gap = if rng.chance(1, 2) {
                Duration::from_millis(rng.range_i32(5, 25) as u64)
            } else {
                Duration::from_millis(rng.range_i32(35, 300) as u64)
            };
            now += gap;

            if rng.chance(1, 8) {
                hovered = Some(ws_ids[rng.range_usize(ws_ids.len())]);
                last_ws_idx = None;
            }

            let mut frame = AxisFrame::default();
            let stop = rng.chance(1, 7);
            let source = if rng.chance(1, 2) {
                let delta = rng.range_i32(-60, 60) as f64;
                frame.add(0, 0, delta, stop);
                Some(ScrollSource::Finger)
            } else {
                let v120 = rng.range_i32(-240, 240);
                frame.add(v120, 0, 0.0, stop);
                Some(ScrollSource::Wheel)
            };
            let steps = cont_wheel.steps(frame, source);
            if source == Some(ScrollSource::Finger) {
                assert!(
                    steps.abs() <= 1,
                    "continuous frame jumped >1 step: seed={seed} step={step} steps={steps}"
                );
                assert!(
                    cont_wheel.continuous_remainder().abs() < CONTINUOUS_STEP_THRESHOLD,
                    "continuous remainder exceeded threshold: seed={seed} step={step}"
                );
                if stop {
                    assert_eq!(cont_wheel.continuous_remainder(), 0.0);
                }
            }

            if steps == 0 {
                continue;
            }
            let was_free_spinning = bar_scroll.free_spin_until.is_some_and(|until| now < until);
            let effective_current =
                if bar_scroll.hovered_workspace != hovered || bar_scroll.last_step_at.is_none() {
                    hovered
                        .and_then(|id| ws_ids.iter().position(|&wid| wid == id))
                        .unwrap_or(0)
                } else if bar_scroll
                    .last_step_at
                    .is_some_and(|last| now.duration_since(last) < BAR_SCROLL_TARGET_GRACE)
                {
                    bar_scroll
                        .target_workspace
                        .and_then(|id| ws_ids.iter().position(|&wid| wid == id))
                        .unwrap_or(0)
                } else {
                    0
                };
            if let Some(target_id) = queue_workspace_scroll(
                &snapshot,
                "DP-1",
                hovered,
                steps,
                BarScrollPolicy { wrap, repeat },
                &mut bar_scroll,
                now,
            ) {
                let idx = ws_ids
                    .iter()
                    .position(|&id| id == target_id)
                    .unwrap_or_else(|| {
                        panic!("invalid workspace id {target_id}: seed={seed} step={step}")
                    });
                if was_free_spinning
                    && let Some(prev) = last_emitted_at
                    && last_ws_idx.is_some()
                {
                    assert!(
                        now.duration_since(prev) >= repeat,
                        "free-spin violated repeat limit: seed={seed} step={step}"
                    );
                }
                assert_ne!(
                    idx, effective_current,
                    "scroll emitted no-op target: current={effective_current} seed={seed} step={step}"
                );
                if !wrap {
                    if steps > 0 {
                        assert!(
                            idx > effective_current,
                            "non-wrap positive step wrapped: current={effective_current} next={idx} seed={seed} step={step}"
                        );
                    } else {
                        assert!(
                            idx < effective_current,
                            "non-wrap negative step wrapped: current={effective_current} next={idx} seed={seed} step={step}"
                        );
                    }
                }
                last_emitted_at = Some(now);
                last_ws_idx = Some(idx);
            }
        }
    }
}

fn build_100_window_snapshot() -> Snapshot {
    let mut outputs = BTreeMap::new();
    let mut next_wid = 1u64;
    for (out_idx, name) in ["DP-1", "DP-2"].into_iter().enumerate() {
        let mut workspaces = Vec::new();
        for ws_i in 0..5usize {
            let ws_id = (out_idx * 10 + ws_i + 1) as u64;
            let mut columns: BTreeMap<usize, BTreeMap<usize, WindowModel>> = BTreeMap::new();
            for col in 1..=10usize {
                let mut w = sim_window(next_wid, ws_id, Some(col), false);
                w.focused = out_idx == 0 && ws_i == 0 && col == 1;
                columns.entry(col).or_default().insert(1, w);
                next_wid += 1;
            }
            workspaces.push(WorkspaceModel {
                id: ws_id,
                index: (ws_i + 1) as u8,
                name: None,
                active: ws_i == 0,
                focused: out_idx == 0 && ws_i == 0,
                urgent: false,
                active_window: Some(next_wid - 10),
                columns,
                floating: Vec::new(),
            });
        }
        outputs.insert(
            name.to_string(),
            OutputModel {
                name: name.to_string(),
                x: (out_idx as i32) * 1920,
                y: 0,
                width: 1920,
                height: 1080,
                workspaces,
            },
        );
    }
    Snapshot {
        outputs,
        focused_window: Some(1),
        overview_open: false,
        generation: 1,
        content_revision: 0,
    }
}

#[test]
#[ignore]
fn bench_slice3_snapshot_burst_and_render() {
    use std::hint::black_box;

    // 1. Snapshot burst drain (64 snapshots with live SnapshotMirror + SubscriptionHub).
    let dir = std::env::temp_dir().join(format!("niri-xmb-bench-burst-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let prev_xdg = std::env::var_os("XDG_RUNTIME_DIR");
    // SAFETY: single-threaded ignored microbenchmark invocation.
    unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir) };
    let mirror = crate::mirror::SnapshotMirror::new().expect("mirror");
    let hub = Arc::new(SubscriptionHub::new());
    let config = Config::default();
    let base_snap = build_100_window_snapshot();
    let mut state =
        DaemonCore::with_subscriptions(base_snap.clone(), Arc::clone(&hub), Instant::now());
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut renderer = Renderer::new();
    let burst: Vec<Snapshot> = (1..=64u64)
        .map(|g| {
            let mut s = base_snap.clone();
            s.generation = g;
            s
        })
        .collect();

    let t0 = Instant::now();
    for snap in burst {
        state
            .sync_snapshot(snap, &config, &mut surfaces, &mut renderer)
            .unwrap();
    }
    state.flush_snapshot_publish(&hub, Some(&mirror));
    let burst_elapsed = t0.elapsed();
    mirror.flush();
    drop(mirror);
    if let Some(val) = prev_xdg {
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", val) };
    } else {
        unsafe { std::env::remove_var("XDG_RUNTIME_DIR") };
    }
    std::fs::remove_dir_all(&dir).ok();

    // 2. 100-window animation frame: update_animations + opening-transition render.
    let mut renderer = Renderer::new();
    let mut anim_config = Config::default();
    anim_config.animation.enabled = true;
    anim_config.animation.panel_ms = 5000.0; // keep progress mid-transition (<0.996)
    let open_outputs = HashSet::from(["DP-1".to_string()]);
    // Warm up slots and panel track once.
    let _ = renderer.update_animations(&base_snap, &anim_config, None, &open_outputs);
    let surface = SurfaceInfo {
        id: 100,
        kind: SurfaceKind::Popup,
        output: "DP-1".into(),
        global_x: 0.0,
        global_y: 0.0,
        width: 1920,
        height: 1080,
        configured: true,
        frame_ready: true,
        needs_full_redraw: false,
        scale_factor: 1,
    };
    let _ = renderer.render(&surface, &base_snap, &anim_config, None, None);

    let anim_iters = 500usize;
    let t1 = Instant::now();
    for _ in 0..anim_iters {
        black_box(renderer.update_animations(&base_snap, &anim_config, None, &open_outputs));
    }
    let anim_elapsed = t1.elapsed();

    // Ensure progress is actively in opening transition (0.004 < progress < 0.996).
    std::thread::sleep(Duration::from_millis(25));
    let _ = renderer.update_animations(&base_snap, &anim_config, None, &open_outputs);
    let render_iters = 100usize;
    let t2 = Instant::now();
    for _ in 0..render_iters {
        let frame = renderer.render(&surface, &base_snap, &anim_config, None, None);
        black_box(frame.as_ref().map(|f| f.pixels.len()));
    }
    let render_elapsed = t2.elapsed();

    println!(
        "BENCH_SLICE3 snapshot_burst_64={:.3}ms update_anim_100w_per_frame={:.3}us render_popup_100w_opening_per_frame={:.3}us",
        burst_elapsed.as_secs_f64() * 1_000.0,
        anim_elapsed.as_secs_f64() * 1_000_000.0 / anim_iters as f64,
        render_elapsed.as_secs_f64() * 1_000_000.0 / render_iters as f64,
    );
}

#[test]
fn close_on_drop_waits_for_confirmation_and_stays_open_on_failure() {
    use crate::control::DropIntent;

    let mut config = Config::default();
    config.behavior.close_on_drop = true;
    let now = Instant::now();
    let (niri_tx, niri_rx) = unbounded();
    let mut renderer = Renderer::new();

    // Case 1: popup stays open while pending and closes once confirmed.
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut snapshot = build_sim_snapshot(1);
    let mut state = DaemonCore::new(snapshot.clone(), now);
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    assert!(state.panel.is_open());

    let plan_request = DropRequest {
        source_window_id: 11,
        target: DropTarget::Window {
            workspace_id: 2,
            window_id: 21,
            fraction: 0.1,
            canvas_point: None,
        },
        policy: DropPolicy {
            allow_column_join: false,
            empty_drop_floats: config.behavior.empty_drop_floats,
            floating_drop_tiles: config.behavior.floating_drop_tiles,
            focus_after_drop: config.behavior.focus_after_drop,
        },
        preserved_focus: None,
        restore_cursor: None,
    };
    let plan = plan_drop(&snapshot, plan_request).unwrap();
    assert!(state.dispatch_drop(
        &config,
        &niri_tx,
        DropIntent {
            source_window_id: 11,
            target: DropTarget::Window {
                workspace_id: 2,
                window_id: 21,
                fraction: 0.1,
                canvas_point: None,
            },
            allow_column_join: false,
            preserved_focus: None,
            restore_cursor: None,
            close_popup_on_confirm: true,
        },
        None,
    ));
    let req = niri_rx.try_recv().unwrap();
    let req_id = req.request_id.unwrap();

    // Still pending: popup must remain open.
    state.reconcile_drops(&mut surfaces, &mut renderer).unwrap();
    assert!(
        state.panel.is_open(),
        "popup must stay open while drop is executing"
    );

    // Worker succeeds and snapshot confirms the move -> popup closes.
    state.drop_transactions.record_action_result(
        ActionTransactionResult {
            request_id: req_id,
            completed_steps: vec![ActionStep::MoveToWorkspace, ActionStep::MoveColumn],
            failure: None,
            focus_restoration: RestorationStatus::NotRequested,
            cursor_restoration: RestorationStatus::NotRequested,
        },
        now + Duration::from_millis(5),
    );
    assert!(apply_exact_projection(&mut snapshot, &plan.projection));
    state.snapshot = snapshot;
    state.niri_health.apply(NiriHealthUpdate::EventConnected);
    state.now = now + Duration::from_millis(10);
    state.reconcile_drops(&mut surfaces, &mut renderer).unwrap();
    assert!(
        !state.panel.is_open(),
        "popup must close once drop confirms"
    );

    // Case 2: failed drop must leave the popup open so the user can recover.
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let snapshot = build_sim_snapshot(1);
    let mut state = DaemonCore::new(snapshot, now);
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    assert!(state.dispatch_drop(
        &config,
        &niri_tx,
        DropIntent {
            source_window_id: 11,
            target: DropTarget::Window {
                workspace_id: 2,
                window_id: 21,
                fraction: 0.1,
                canvas_point: None,
            },
            allow_column_join: false,
            preserved_focus: None,
            restore_cursor: None,
            close_popup_on_confirm: true,
        },
        None,
    ));
    let req_id = niri_rx.try_recv().unwrap().request_id.unwrap();
    state.drop_transactions.record_action_result(
        ActionTransactionResult {
            request_id: req_id,
            completed_steps: vec![ActionStep::MoveToWorkspace],
            failure: Some(ActionStepFailure {
                step: ActionStep::MoveColumn,
                error: "rejected".into(),
            }),
            focus_restoration: RestorationStatus::NotRequested,
            cursor_restoration: RestorationStatus::NotRequested,
        },
        now + Duration::from_millis(5),
    );
    state.now = now + Duration::from_millis(5) + DROP_FAILURE_RECONCILE + Duration::from_millis(1);
    state.reconcile_drops(&mut surfaces, &mut renderer).unwrap();
    assert!(
        state.panel.is_open(),
        "popup must stay open when drop fails"
    );
}

/// The loop drains every queued snapshot before it reads action results and
/// reconciles, so a later change can already hide the drop's result.
#[test]
fn a_drop_confirms_when_a_later_snapshot_in_the_burst_hides_its_result() {
    use crate::control::DropIntent;

    let config = Config::default();
    let now = Instant::now();
    let target = DropTarget::Window {
        workspace_id: 2,
        window_id: 21,
        fraction: 0.1,
        canvas_point: None,
    };
    let base = build_sim_snapshot(1);
    let plan = plan_drop(
        &base,
        DropRequest {
            source_window_id: 11,
            target: target.clone(),
            policy: DropPolicy {
                allow_column_join: false,
                empty_drop_floats: config.behavior.empty_drop_floats,
                floating_drop_tiles: config.behavior.floating_drop_tiles,
                focus_after_drop: config.behavior.focus_after_drop,
            },
            preserved_focus: None,
            restore_cursor: None,
        },
    )
    .unwrap();
    let mut moved = base.clone();
    assert!(apply_exact_projection(&mut moved, &plan.projection));
    moved.generation = base.generation + 1;
    // The next event puts the window somewhere else.
    let mut later = base.clone();
    later.generation = base.generation + 2;
    assert!(plan.postcondition_matches(&moved));
    assert!(!plan.postcondition_matches(&later));

    // The result can be read after the burst or before it.
    for result_first in [false, true] {
        let (niri_tx, niri_rx) = unbounded();
        let (reply_tx, reply_rx) = bounded(1);
        let mut renderer = Renderer::new();
        let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
        let mut state = DaemonCore::new(base.clone(), now);
        state.niri_health.apply(NiriHealthUpdate::EventConnected);
        assert!(state.dispatch_drop(
            &config,
            &niri_tx,
            DropIntent {
                source_window_id: 11,
                target: target.clone(),
                allow_column_join: false,
                preserved_focus: None,
                restore_cursor: None,
                close_popup_on_confirm: false,
            },
            Some(reply_tx),
        ));
        let result = ActionTransactionResult {
            request_id: niri_rx.try_recv().unwrap().request_id.unwrap(),
            completed_steps: vec![ActionStep::MoveToWorkspace, ActionStep::MoveColumn],
            failure: None,
            focus_restoration: RestorationStatus::NotRequested,
            cursor_restoration: RestorationStatus::NotRequested,
        };
        if result_first {
            state
                .drop_transactions
                .record_action_result(result.clone(), now);
            state.reconcile_drops(&mut surfaces, &mut renderer).unwrap();
            assert!(state.drop_transactions.is_active());
        }
        for next in [&moved, &later] {
            state
                .sync_snapshot(next.clone(), &config, &mut surfaces, &mut renderer)
                .unwrap();
        }
        if !result_first {
            state.drop_transactions.record_action_result(result, now);
        }
        state.reconcile_drops(&mut surfaces, &mut renderer).unwrap();
        assert_eq!(
            reply_rx.try_recv().as_deref(),
            Ok("ok\n"),
            "result_first={result_first}"
        );
    }
}

/// Dragging the panel past a screen edge must not leave travel behind that the
/// next drag has to undo before the panel moves.
#[test]
fn a_new_border_drag_moves_the_panel_at_once_after_an_overshoot() {
    use crate::config::ConfigLength;

    const LEFT: u32 = 0x110;
    let mut config = Config::default();
    config.animation.enabled = false;
    config.behavior.border_drag = true;
    config.popup.width = ConfigLength::Pixels(200.0);
    config.popup.height = ConfigLength::Pixels(150.0);
    let now = Instant::now();
    let (niri_tx, _niri_rx) = unbounded();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1"]);
    let mut state = DaemonCore::new(build_sim_snapshot(1), now);
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    let popup = surfaces
        .surfaces()
        .into_iter()
        .find(|surface| surface.kind == SurfaceKind::Popup)
        .expect("popup is shown");

    let mut send = |renderer: &mut Renderer, x: f64, y: f64, event: UiEventKind| {
        let event = UiEvent {
            surface_id: popup.id,
            kind: popup.kind,
            output: popup.output.clone(),
            x,
            y,
            global_x: x,
            global_y: y,
            event,
        };
        state
            .handle_ui_event(event, &mut surfaces, renderer, &config, &niri_tx)
            .unwrap();
        state.dirty = true;
        state.draw(&mut surfaces, renderer, &config).unwrap();
        renderer
            .panel_input_rect(popup.id, popup.width, popup.height)
            .map(|rect| (f64::from(rect.x), f64::from(rect.y)))
            .expect("panel is drawn")
    };

    let start = send(&mut renderer, 0.0, 0.0, UiEventKind::Motion);
    // Grab the top border, throw the panel past the right and bottom edges.
    let grab = (start.0 + 100.0, start.1 + 1.0);
    send(
        &mut renderer,
        grab.0,
        grab.1,
        UiEventKind::Press { button: LEFT },
    );
    send(
        &mut renderer,
        grab.0 + 900.0,
        grab.1 + 700.0,
        UiEventKind::Motion,
    );
    let edge = send(
        &mut renderer,
        grab.0 + 900.0,
        grab.1 + 700.0,
        UiEventKind::Release { button: LEFT },
    );
    assert!(edge.0 > start.0 && edge.1 > start.1, "{start:?} {edge:?}");

    // One drag keeps the panel under the point it grabbed, even after going
    // past the edge; a second drag starts from where the panel is drawn.
    let grab = (edge.0 + 100.0, edge.1 + 1.0);
    send(
        &mut renderer,
        grab.0,
        grab.1,
        UiEventKind::Press { button: LEFT },
    );
    send(&mut renderer, grab.0 + 500.0, grab.1, UiEventKind::Motion);
    let back = send(
        &mut renderer,
        grab.0 - 30.0,
        grab.1 - 20.0,
        UiEventKind::Motion,
    );
    assert!(
        (edge.0 - back.0 - 30.0).abs() <= 1.0 && (edge.1 - back.1 - 20.0).abs() <= 1.0,
        "edge {edge:?}, after moving back by (30, 20): {back:?}"
    );
}

/// Binary-internal performance scoreboard for daemon loop, idle wakeups,
/// SHM swizzle, and startup identity hash.
///
/// Run with:
///   cargo test --locked --release --bin niri-xmb perf_daemon_scoreboard -- --ignored --nocapture
#[test]
#[ignore]
fn perf_daemon_scoreboard() {
    use std::hint::black_box;

    let stats = |samples: &[f64]| -> (f64, f64, f64, f64, f64) {
        let mut sorted = samples.to_vec();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let n = sorted.len() as f64;
        let median = if sorted.len().is_multiple_of(2) {
            (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) * 0.5
        } else {
            sorted[sorted.len() / 2]
        };
        let mean = sorted.iter().sum::<f64>() / n;
        let var = sorted.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
        let cv = if mean > 0.0 {
            (var.sqrt() / mean) * 100.0
        } else {
            0.0
        };
        (median, mean, sorted[0], sorted[sorted.len() - 1], cv)
    };
    let print_row = |name: &str, unit: &str, samples: &[f64]| {
        let (median, mean, min, max, cv) = stats(samples);
        println!(
            "{:<34} {:>8.3}{:<3} {:>8.3}{:<3} {:>8.3}{:<3} {:>8.3}{:<3} {:>6.1}% {:>5}",
            name,
            median,
            unit,
            mean,
            unit,
            min,
            unit,
            max,
            unit,
            cv,
            samples.len()
        );
    };

    println!(
        "{:<34} {:>11} {:>11} {:>11} {:>11} {:>7} {:>5}",
        "daemon benchmark", "median", "mean", "min", "max", "cv%", "runs"
    );
    println!("{}", "-".repeat(96));

    // 1. Idle wakeup rate from DaemonCore::next_wait when connected and settled.
    let now = Instant::now();
    let config = Config::default();
    let mut state = DaemonCore::new(build_sim_snapshot(1), now);
    state.niri_health.apply(NiriHealthUpdate::EventConnected);
    state.dirty = false;
    let idle_wait = state.next_wait(&config, false, now);
    let wakeups_per_sec = if idle_wait.as_secs_f64() > 0.0 {
        1.0 / idle_wait.as_secs_f64()
    } else {
        f64::INFINITY
    };
    println!(
        "{:<34} {:>8.1}ms  (idle_wakeups_per_sec = {:.3})",
        "daemon_idle_next_wait",
        idle_wait.as_secs_f64() * 1000.0,
        wakeups_per_sec
    );

    // 2. Settled daemon loop tick cost (flush_popup_publish + draw, x100).
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut renderer = Renderer::new();
    let subs = Arc::new(SubscriptionHub::new());
    let _ = state.draw(&mut surfaces, &mut renderer, &config).unwrap();
    let _ = state.flush_popup_publish(&subs);
    let mut tick_samples = Vec::with_capacity(9);
    for _ in 0..9 {
        let start = Instant::now();
        for _ in 0..100 {
            let published = state.flush_popup_publish(&subs);
            let anim = state.draw(&mut surfaces, &mut renderer, &config).unwrap();
            black_box((published, anim));
        }
        tick_samples.push(start.elapsed().as_secs_f64() * 1000.0 / 100.0);
    }
    print_row("daemon_idle_tick (ms/iter)", "ms", &tick_samples);

    // 3. Wayland SHM RGBA->ARGB8888 panel damage copy (1560x760 in 5120x2880).
    let surface_w = 5120u32;
    let surface_h = 2880u32;
    let src = vec![0x7fu8; (surface_w * surface_h * 4) as usize];
    let mut dst = vec![0u8; (surface_w * surface_h * 4) as usize];
    let damage = DamageRect {
        x: 1780,
        y: 1060,
        width: 1560,
        height: 760,
    };
    crate::wayland::copy_rgba_to_argb8888_region(&mut dst, &src, surface_w, damage);
    let mut shm_samples = Vec::with_capacity(9);
    for _ in 0..9 {
        let start = Instant::now();
        for _ in 0..20 {
            crate::wayland::copy_rgba_to_argb8888_region(&mut dst, &src, surface_w, damage);
            black_box(dst[1060 * surface_w as usize * 4 + 1780 * 4]);
        }
        shm_samples.push(start.elapsed().as_secs_f64() * 1000.0 / 20.0);
    }
    print_row("shm_copy_2x_panel (1560x760)", "ms", &shm_samples);

    // 4. Startup daemon_build_id hash cost.
    let start = Instant::now();
    let id = ipc::daemon_build_id();
    let build_id_ms = start.elapsed().as_secs_f64() * 1000.0;
    black_box(id);
    println!(
        "{:<34} {:>8.3}ms (1 run)",
        "startup_daemon_build_id", build_id_ms
    );
}

fn sim_ui_event(kind: SurfaceKind, output: &str, event: UiEventKind) -> UiEvent {
    UiEvent {
        surface_id: 1,
        kind,
        output: output.into(),
        x: 5.0,
        y: 5.0,
        global_x: 5.0,
        global_y: 5.0,
        event,
    }
}

fn sim_window_drag() -> crate::panel::PressState {
    let mut press = crate::panel::PressState::window(11, "app-11".into(), 5.0, 5.0);
    press.target = crate::panel::PressTarget::Window {
        window_id: 11,
        app_id: "app-11".into(),
        drag: crate::panel::WindowDrag::Dragging {
            preview: Some(crate::drag_preview::DragPreview {
                target: DropTarget::Workspace { workspace_id: 2 },
                allow_column_join: false,
                target_workspace: Some(2),
                outcome: crate::drag_preview::PreviewOutcome::Unchanged,
            }),
        },
    };
    press
}

/// The release that ends a drag never arrives once the pointer has left the
/// pressed surface, such as when its output is unplugged. The next release
/// belongs to another click and must not drop the window.
#[test]
fn losing_the_pressed_surface_cancels_the_drag() {
    let config = Config::default();
    let (niri_tx, niri_rx) = unbounded();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut state = DaemonCore::new(build_sim_snapshot(1), Instant::now());
    state.panel.begin_press(sim_window_drag());

    for event in [
        UiEventKind::Leave,
        UiEventKind::Release {
            button: crate::daemon_core::BTN_LEFT,
        },
    ] {
        state
            .handle_ui_event(
                sim_ui_event(SurfaceKind::Bar(0), "DP-1", event),
                &mut surfaces,
                &mut renderer,
                &config,
                &niri_tx,
            )
            .unwrap();
        assert!(!state.panel.is_pressed(), "the drag outlived its surface");
    }
    assert!(niri_rx.try_recv().is_err(), "no window may move");
}

/// A bar drag has nothing to do with the peek overlay, so the overlay timing
/// out must not cancel it.
#[test]
fn a_bar_drag_survives_the_peek_overlay_expiring() {
    let now = Instant::now();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut state = DaemonCore::new(build_sim_snapshot(1), now);
    let outputs = HashSet::from(["DP-1".to_string()]);
    surfaces.visible_popups = outputs.clone();
    state
        .panel
        .open_peek(outputs, Some(now + Duration::from_millis(100)));
    state.panel.begin_press(sim_window_drag());

    state.now = now + Duration::from_millis(101);
    state.expire_peek(&mut surfaces, &mut renderer).unwrap();
    assert_eq!(state.panel.mode(), PopupMode::Hidden);
    assert!(state.panel.is_pressed(), "the bar drag was cancelled");

    // A border drag moves the overlay itself, so it ends with the overlay.
    state.panel.open_peek(
        HashSet::from(["DP-1".to_string()]),
        Some(now + Duration::from_millis(200)),
    );
    state
        .panel
        .begin_press(crate::panel::PressState::popup_move(
            "DP-1".into(),
            5.0,
            5.0,
        ));
    state.now = now + Duration::from_millis(201);
    state.expire_peek(&mut surfaces, &mut renderer).unwrap();
    assert!(!state.panel.is_pressed());
}

/// A display power cycle destroys the panel's surface and brings the output
/// back without it. The session must end, or the next toggle does nothing.
#[test]
fn a_panel_whose_output_vanished_closes_instead_of_staying_open_unseen() {
    let now = Instant::now();
    let mut renderer = Renderer::new();
    for mode in [
        PopupSurfaceMode::Mirror,
        PopupSurfaceMode::Fixed,
        PopupSurfaceMode::FollowActive,
    ] {
        let mut config = Config::default();
        config.popup.surface_mode = mode;
        let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
        let mut state = DaemonCore::new(build_sim_snapshot(1), now);
        state.niri_health.apply(NiriHealthUpdate::EventConnected);
        state.dirty = false;
        state
            .show_manual_popup(&mut surfaces, &mut renderer, &config)
            .unwrap();
        state
            .close_lost_popup(&mut surfaces, &mut renderer, &config)
            .unwrap();
        assert!(state.panel.is_open(), "a visible panel stays open");

        surfaces.visible_popups.clear();
        state
            .close_lost_popup(&mut surfaces, &mut renderer, &config)
            .unwrap();
        assert!(state.panel.is_open(), "follow-active gets time to move");
        let grace = state.next_wait(&config, false, state.now);
        assert!(
            grace <= Duration::from_secs(1),
            "the loop must wake: {grace:?}"
        );

        state.now += grace;
        state
            .close_lost_popup(&mut surfaces, &mut renderer, &config)
            .unwrap();
        assert_eq!(state.panel.mode(), PopupMode::Hidden, "{mode:?}");
    }
}

/// The panel's display going away has nothing to do with a drag on a bar that
/// is still there.
#[test]
fn a_bar_drag_survives_the_panel_losing_its_output() {
    let config = Config::default();
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut state = DaemonCore::new(build_sim_snapshot(1), Instant::now());
    state
        .panel
        .open_peek(HashSet::from(["DP-2".to_string()]), None);
    state.panel.begin_press(sim_window_drag());
    for _ in 0..2 {
        state
            .close_lost_popup(&mut surfaces, &mut renderer, &config)
            .unwrap();
        state.now += Duration::from_secs(1);
    }
    assert_eq!(state.panel.mode(), PopupMode::Hidden);
    assert!(state.panel.is_pressed(), "the bar drag was cancelled");
}

/// Follow-active moves to the output that took focus rather than closing.
#[test]
fn a_follow_active_panel_moves_when_its_output_vanishes() {
    let mut config = Config::default();
    config.popup.surface_mode = PopupSurfaceMode::FollowActive;
    config.popup.outputs = PopupOutputs::Focused;
    let mut renderer = Renderer::new();
    let mut surfaces = FakeSurfaceSink::new(&["DP-1", "DP-2"]);
    let mut state = DaemonCore::new(build_sim_snapshot(1), Instant::now());
    state
        .show_manual_popup(&mut surfaces, &mut renderer, &config)
        .unwrap();
    assert!(state.panel.outputs().contains("DP-1"));

    surfaces.visible_popups.clear();
    for step in 0..80 {
        if step == 10 {
            state.snapshot.outputs.remove("DP-1");
            focus_workspace_in_snapshot(&mut state.snapshot, "DP-2", 4);
        }
        state
            .finish_input_phase(&mut surfaces, &mut renderer, &config)
            .unwrap();
        state
            .close_lost_popup(&mut surfaces, &mut renderer, &config)
            .unwrap();
        state.now += Duration::from_millis(16);
    }
    assert_eq!(state.panel.mode(), PopupMode::Manual);
    assert_eq!(surfaces.visible_popups, HashSet::from(["DP-2".to_string()]));
}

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
