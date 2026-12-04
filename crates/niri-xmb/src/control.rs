//! Control-socket commands: focus, cycling and drop requests.

use crate::daemon_core::{BAR_SCROLL_TARGET_GRACE, DaemonCore, QueuedCycleTarget};
use crate::drop_plan::{DropPoint, DropPolicy, DropRequest, DropTarget, plan_drop};
use crate::gamepad;
use crate::ipc::{ControlCommand, ControlRequest};
use crate::niri::{NiriCommand, NiriRequest};
use crate::panel;
use crate::selection::wrap_index;
use crate::status::{popup_mode_name, snapshot_response};
use crate::subscribe;
use crate::surface_sink::SurfaceSink;
use anyhow::Result;
use niri_xmb::config::{BarConfig, Config};
use niri_xmb::model::Snapshot;
use niri_xmb::render::Renderer;

/// The live sources the status frame reports on, kept together so the control
/// handler does not grow a parameter per source.
pub(super) struct ControlSources<'a> {
    pub(super) gamepad: Option<&'a gamepad::GamepadService>,
    pub(super) subscriptions: &'a subscribe::SubscriptionHub,
}

/// One drop request, as the pointer and control paths express it.
pub(super) struct DropIntent {
    pub(super) source_window_id: u64,
    pub(super) target: DropTarget,
    pub(super) allow_column_join: bool,
    pub(super) preserved_focus: Option<u64>,
    pub(super) restore_cursor: Option<(f64, f64)>,
    pub(super) close_popup_on_confirm: bool,
}

impl DaemonCore {
    /// Answer one control-socket request.
    ///
    /// A drop returns before the reply is sent: its answer arrives through
    /// the transaction that `dispatch_drop` stages.
    pub(super) fn handle_control<S: SurfaceSink>(
        &mut self,
        request: ControlRequest,
        surfaces: &mut S,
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
                self.hide(surfaces, renderer)?;
                self.dirty = true;
                "ok\n".into()
            }
            ControlCommand::Toggle => {
                // A peek overlay is promoted rather than dismissed: the
                // keybind means "let me drive this", not "hide it".
                if panel::popup_toggle_closes(self.panel.mode()) {
                    self.hide(surfaces, renderer)?;
                } else {
                    self.show_manual_popup(surfaces, renderer, config)?;
                }
                self.dirty = true;
                "ok\n".into()
            }
            ControlCommand::GamepadDefaultControls { enabled } => {
                self.handle_default_controls(sources.gamepad, enabled)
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
                        close_popup_on_confirm: false,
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
                tracing::info!("quit requested over the control socket");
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
        self.cycle_workspace_targets.clear();
        self.cycle_window_targets.clear();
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
        self.cycle_workspace_targets.clear();
        self.cycle_window_targets.clear();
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
        let pending = self
            .cycle_workspace_targets
            .get(output)
            .filter(|queued| self.now.duration_since(queued.at) < BAR_SCROLL_TARGET_GRACE)
            .map(|queued| queued.id);
        let target = self.snapshot.outputs.get(output).and_then(|model| {
            if model.workspaces.is_empty() {
                return None;
            }
            let current = pending
                .and_then(|target_id| {
                    model
                        .workspaces
                        .iter()
                        .position(|workspace| workspace.id == target_id)
                })
                .or_else(|| {
                    model
                        .workspaces
                        .iter()
                        .position(|workspace| workspace.active)
                })
                .unwrap_or(0);
            let next = step_index(current, delta, model.workspaces.len(), wrap);
            Some(model.workspaces[next].id)
        });
        match target {
            Some(workspace_id) => {
                let response = self.send_focus(NiriCommand::FocusWorkspace(workspace_id), niri_tx);
                if response == "ok\n" {
                    self.cycle_workspace_targets.insert(
                        output.to_string(),
                        QueuedCycleTarget {
                            id: workspace_id,
                            at: self.now,
                        },
                    );
                    self.cycle_window_targets.remove(output);
                }
                response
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
        let pending = self
            .cycle_window_targets
            .get(output)
            .filter(|queued| self.now.duration_since(queued.at) < BAR_SCROLL_TARGET_GRACE)
            .map(|queued| queued.id);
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
            let current = pending
                .and_then(|target_id| windows.iter().position(|id| *id == target_id))
                .or_else(|| {
                    windows
                        .iter()
                        .position(|id| Some(*id) == self.snapshot.focused_window)
                })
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
            Some(window_id) => {
                let response = self.send_focus(NiriCommand::FocusWindow(window_id), niri_tx);
                if response == "ok\n" {
                    self.cycle_window_targets.insert(
                        output.to_string(),
                        QueuedCycleTarget {
                            id: window_id,
                            at: self.now,
                        },
                    );
                }
                response
            }
            None => "error: unknown output or no windows\n".into(),
        }
    }

    /// Plan a drop and stage its reply on the transaction.
    pub(super) fn dispatch_drop(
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
            close_popup_on_confirm,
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
            policy: drop_policy(config, allow_column_join),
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
                    .submit(
                        plan,
                        &self.snapshot,
                        reply.clone(),
                        niri_tx,
                        self.now,
                        close_popup_on_confirm,
                    )
                    .map_err(|error| {
                        tracing::warn!(%error, "drop transaction rejected");
                        format!("error: {error}\n")
                    })
            }
            Err(error) if error.is_noop() => {
                tracing::debug!(source = source_window_id, reason = %error, "drop ignored");
                Err("ok: drop leaves the layout unchanged\n".to_string())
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
        if outcome.is_ok() {
            self.suppress_peek();
            true
        } else {
            false
        }
    }
}

/// The planner policy for a drop. The drag preview and the commit share it,
/// so what the preview shows is what a release plans.
pub(super) fn drop_policy(config: &Config, allow_column_join: bool) -> DropPolicy {
    DropPolicy {
        allow_column_join,
        empty_drop_floats: config.behavior.empty_drop_floats,
        floating_drop_tiles: config.behavior.floating_drop_tiles,
        focus_after_drop: config.behavior.focus_after_drop,
    }
}

/// Step an index by `delta`, wrapping at the ends or stopping there.
///
/// The bar honoured `scroll_wrap` while the control socket hard-coded
/// wrapping, so the dock and the CLI ignored the setting and the same
/// gesture behaved differently depending on which surface received it.
/// Every path goes through here.
pub(super) fn step_index(current: usize, delta: i32, count: usize, wrap: bool) -> usize {
    if count == 0 {
        return 0;
    }
    if wrap {
        wrap_index(current, delta, count)
    } else {
        let max_index = i64::try_from(count.saturating_sub(1)).unwrap_or(i64::MAX);
        let cur = i64::try_from(current).unwrap_or(max_index);
        cur.saturating_add(i64::from(delta)).clamp(0, max_index) as usize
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

/// Whether the bar showing this workspace lets a centre drop join a column.
pub(super) fn column_join_allowed(snapshot: &Snapshot, config: &Config, workspace_id: u64) -> bool {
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

/// Hold a fraction inside the unit range, leaving a non-finite value alone
/// so the planner rejects it rather than silently reading it as an edge.
fn clamp_fraction(fraction: f32) -> f32 {
    if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        fraction
    }
}

pub(super) fn normalized_fraction(value: f32, origin: f32, length: f32) -> f32 {
    clamp_fraction((value - origin) / length.max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::protocol_snapshot;
    use std::time::Instant;

    #[test]
    fn rejected_drop_reply_names_the_exact_reason() {
        let snapshot = protocol_snapshot();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let mut state = DaemonCore::new(snapshot, Instant::now());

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
                close_popup_on_confirm: false,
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
        let mut state = DaemonCore::new(snapshot, Instant::now());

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
                close_popup_on_confirm: false,
            },
            Some(reply_tx),
        );

        assert!(!submitted);
        assert_eq!(
            reply_rx.try_recv().unwrap(),
            "error: drop rejected: unknown workspace\n"
        );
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

    #[test]
    fn rapid_cli_workspace_and_window_cycles_step_from_queued_target() {
        use crate::test_fixtures::snapshot;
        use std::time::Duration;

        let snap = snapshot();
        let ws_ids: Vec<u64> = snap.outputs["DP-1"]
            .workspaces
            .iter()
            .map(|ws| ws.id)
            .collect();
        assert!(ws_ids.len() >= 3);
        let active_ws = snap.outputs["DP-1"]
            .workspaces
            .iter()
            .find(|ws| ws.active)
            .unwrap();
        let win_ids: Vec<u64> = active_ws.windows().map(|w| w.id).collect();
        assert!(win_ids.len() >= 3);

        let now = Instant::now();
        let config = Config::default();
        let (niri_tx, niri_rx) = crossbeam_channel::unbounded();
        let mut state = DaemonCore::new(snap.clone(), now);

        // Consecutive +1 CycleWorkspace without any intervening snapshot must
        // advance ws[0] -> ws[1] -> ws[2] instead of repeating ws[1].
        assert_eq!(state.cycle_workspace("DP-1", 1, &config, &niri_tx), "ok\n");
        state.now = now + Duration::from_millis(20);
        assert_eq!(state.cycle_workspace("DP-1", 1, &config, &niri_tx), "ok\n");

        let first = niri_rx.try_recv().unwrap().command;
        let second = niri_rx.try_recv().unwrap().command;
        assert!(
            matches!(first, NiriCommand::FocusWorkspace(id) if id == ws_ids[1]),
            "expected {}, got {first:?}",
            ws_ids[1]
        );
        assert!(
            matches!(second, NiriCommand::FocusWorkspace(id) if id == ws_ids[2]),
            "expected {}, got {second:?}",
            ws_ids[2]
        );

        // Explicit focus clears queued workspace targets.
        assert_eq!(state.focus_workspace(ws_ids[0], &niri_tx), "ok\n");
        let _ = niri_rx.try_recv().unwrap();
        assert!(state.cycle_workspace_targets.is_empty());

        // Consecutive +1 CycleWindow without intervening snapshot must advance
        // from the active window through consecutive windows.
        let mut snap_with_focus = snap;
        snap_with_focus.focused_window = Some(win_ids[0]);
        let mut state = DaemonCore::new(snap_with_focus, now);
        assert_eq!(state.cycle_window("DP-1", 1, &config, &niri_tx), "ok\n");
        state.now = now + Duration::from_millis(20);
        assert_eq!(state.cycle_window("DP-1", 1, &config, &niri_tx), "ok\n");

        let first = niri_rx.try_recv().unwrap().command;
        let second = niri_rx.try_recv().unwrap().command;
        assert!(
            matches!(first, NiriCommand::FocusWindow(id) if id == win_ids[1]),
            "expected {}, got {first:?}",
            win_ids[1]
        );
        assert!(
            matches!(second, NiriCommand::FocusWindow(id) if id == win_ids[2]),
            "expected {}, got {second:?}",
            win_ids[2]
        );
    }

    #[test]
    fn step_index_handles_extreme_deltas_without_overflow() {
        assert_eq!(step_index(0, 1, 0, false), 0);
        assert_eq!(step_index(2, i32::MAX, 5, false), 4);
        assert_eq!(step_index(2, i32::MIN, 5, false), 0);
        assert_eq!(
            step_index(2, i32::MAX, 5, true),
            (2i64 + i64::from(i32::MAX)).rem_euclid(5) as usize
        );
    }

    #[test]
    fn control_drop_suppresses_peek_on_success_and_leaves_it_alone_on_rejection() {
        use crate::daemon_core::SELF_FOCUS_GRACE;
        use crate::test_fixtures::snapshot;

        let snap = snapshot();
        let now = Instant::now();
        let config = Config::default();
        let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
        let mut state = DaemonCore::new(snap.clone(), now);
        assert_eq!(state.peek_suppressed_until, now);

        // Rejected drop (unknown source window) must not suppress peek.
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        assert!(!state.dispatch_drop(
            &config,
            &niri_tx,
            DropIntent {
                source_window_id: 99999,
                target: DropTarget::Workspace { workspace_id: 1 },
                allow_column_join: false,
                preserved_focus: None,
                restore_cursor: None,
                close_popup_on_confirm: false,
            },
            Some(reply_tx),
        ));
        assert!(reply_rx.try_recv().unwrap().starts_with("error:"));
        assert_eq!(state.peek_suppressed_until, now);

        // Accepted CLI/dock drop suppresses peek for SELF_FOCUS_GRACE.
        let ws1 = &snap.outputs["DP-1"].workspaces[0];
        let ws2 = &snap.outputs["DP-1"].workspaces[1];
        let src_id = ws1.windows().next().unwrap().id;
        let (reply_tx, _reply_rx) = crossbeam_channel::bounded(1);
        assert!(state.dispatch_drop(
            &config,
            &niri_tx,
            DropIntent {
                source_window_id: src_id,
                target: DropTarget::Workspace {
                    workspace_id: ws2.id,
                },
                allow_column_join: false,
                preserved_focus: None,
                restore_cursor: None,
                close_popup_on_confirm: false,
            },
            Some(reply_tx),
        ));
        assert_eq!(state.peek_suppressed_until, now + SELF_FOCUS_GRACE);
    }

    #[test]
    fn focus_control_commands_suppress_peek_with_self_focus_grace() {
        use crate::daemon_core::SELF_FOCUS_GRACE;
        use crate::test_fixtures::snapshot;

        let snap = snapshot();
        let now = Instant::now();
        let config = Config::default();
        let ws1 = &snap.outputs["DP-1"].workspaces[0];
        let ws2 = &snap.outputs["DP-1"].workspaces[1];
        let win_id = ws1.windows().next().unwrap().id;

        // Unknown targets must not suppress peek.
        {
            let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
            let mut state = DaemonCore::new(snap.clone(), now);
            assert!(state.focus_window(99_999, &niri_tx).starts_with("error:"));
            assert_eq!(state.peek_suppressed_until, now);
            assert!(
                state
                    .focus_workspace(99_999, &niri_tx)
                    .starts_with("error:")
            );
            assert_eq!(state.peek_suppressed_until, now);
            assert!(
                state
                    .cycle_workspace("NO-SUCH-OUTPUT", 1, &config, &niri_tx)
                    .starts_with("error:")
            );
            assert_eq!(state.peek_suppressed_until, now);
            assert!(
                state
                    .cycle_window("NO-SUCH-OUTPUT", 1, &config, &niri_tx)
                    .starts_with("error:")
            );
            assert_eq!(state.peek_suppressed_until, now);
        }

        // Every accepted focus-changing control command suppresses peek for SELF_FOCUS_GRACE.
        type FocusAction = fn(
            &mut DaemonCore,
            &Config,
            &crossbeam_channel::Sender<NiriRequest>,
            u64,
            u64,
        ) -> String;
        let cases: &[(&str, FocusAction)] = &[
            ("focus_window", |s, _cfg, tx, win, _ws| {
                s.focus_window(win, tx)
            }),
            ("focus_workspace", |s, _cfg, tx, _win, ws| {
                s.focus_workspace(ws, tx)
            }),
            ("cycle_workspace", |s, cfg, tx, _win, _ws| {
                s.cycle_workspace("DP-1", 1, cfg, tx)
            }),
            ("cycle_window", |s, cfg, tx, _win, _ws| {
                s.cycle_window("DP-1", 1, cfg, tx)
            }),
        ];
        for (label, action) in cases {
            let (niri_tx, _niri_rx) = crossbeam_channel::unbounded();
            let mut state = DaemonCore::new(snap.clone(), now);
            let reply = action(&mut state, &config, &niri_tx, win_id, ws2.id);
            assert_eq!(reply, "ok\n", "{label} failed: {reply}");
            assert_eq!(
                state.peek_suppressed_until,
                now + SELF_FOCUS_GRACE,
                "{label} did not suppress peek for SELF_FOCUS_GRACE"
            );
        }
    }
}
