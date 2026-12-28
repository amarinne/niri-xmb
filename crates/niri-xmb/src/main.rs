mod cli;
mod control;
mod daemon_core;
mod drag_preview;
mod drop_plan;
mod drop_transaction;
mod focus;
pub mod gamepad;
mod input;
mod ipc;
mod mirror;
mod niri;
mod panel;
mod selection;
#[cfg(test)]
mod sim_tests;
mod status;
mod subscribe;
mod surface_sink;
#[cfg(test)]
mod test_fixtures;
mod wake;
mod wayland;

use anyhow::{Context, Result};
use config::{BarConfig, Config};
use control::ControlSources;
use crossbeam_channel::unbounded;
use daemon_core::DaemonCore;
use gamepad::KeyboardEmitter;
use ipc::{ControlCommand, ControlRequest};
use niri::{NiriLiveness, NiriWatchdog, SnapshotUpdate, spawn as spawn_niri};
use niri_ipc::socket::Socket;
use niri_ipc::{Request, Response};
use niri_xmb::{config, flydigi, model, render};
use render::Renderer;
use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;
use status::publish_snapshot;
use std::collections::HashMap;
use std::io::Read;
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use wake::{WakeHandle, WakePipe};
use wayland::SurfaceManager;

static SHUTDOWN_SIGNAL: AtomicI32 = AtomicI32::new(0);
static SIGNAL_PIPE_WRITER_FD: AtomicI32 = AtomicI32::new(-1);
static SIGNAL_PIPE: OnceLock<(UnixStream, UnixStream)> = OnceLock::new();

extern "C" fn handle_shutdown_signal(signal: libc::c_int) {
    SHUTDOWN_SIGNAL.store(signal, Ordering::Release);
    let fd = SIGNAL_PIPE_WRITER_FD.load(Ordering::Acquire);
    if fd >= 0 {
        let byte: u8 = 1;
        unsafe {
            let _ = libc::write(fd, (&byte as *const u8).cast(), 1);
        }
    }
}

fn shutdown_signal() -> Option<i32> {
    match SHUTDOWN_SIGNAL.load(Ordering::Acquire) {
        0 => None,
        signal => Some(signal),
    }
}

fn signal_pipe() -> Result<&'static (UnixStream, UnixStream)> {
    if let Some(pair) = SIGNAL_PIPE.get() {
        return Ok(pair);
    }
    let (reader, writer) = UnixStream::pair().context("failed to create signal wake pipe")?;
    reader
        .set_nonblocking(true)
        .context("failed to configure signal pipe reader")?;
    writer
        .set_nonblocking(true)
        .context("failed to configure signal pipe writer")?;
    let _ = SIGNAL_PIPE.set((reader, writer));
    Ok(SIGNAL_PIPE.get().expect("signal pipe initialized"))
}

struct SignalGuard {
    prev_term: libc::sigaction,
    prev_int: libc::sigaction,
    stop: Arc<AtomicBool>,
    stop_wake: WakeHandle,
    relay: Option<thread::JoinHandle<()>>,
}

impl SignalGuard {
    fn install(wake: WakeHandle) -> Result<Self> {
        let (reader, writer) = signal_pipe()?;
        SIGNAL_PIPE_WRITER_FD.store(writer.as_raw_fd(), Ordering::Release);
        SHUTDOWN_SIGNAL.store(0, Ordering::Release);
        drain_nonblocking(reader);

        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = handle_shutdown_signal as *const () as usize;
        unsafe {
            libc::sigemptyset(&mut action.sa_mask);
        }
        action.sa_flags = 0;

        let mut prev_term: libc::sigaction = unsafe { std::mem::zeroed() };
        let mut prev_int: libc::sigaction = unsafe { std::mem::zeroed() };
        if unsafe { libc::sigaction(libc::SIGTERM, &action, &mut prev_term) } != 0 {
            return Err(std::io::Error::last_os_error())
                .context("failed to install SIGTERM handler");
        }
        if unsafe { libc::sigaction(libc::SIGINT, &action, &mut prev_int) } != 0 {
            let error = std::io::Error::last_os_error();
            unsafe {
                let _ = libc::sigaction(libc::SIGTERM, &prev_term, std::ptr::null_mut());
            }
            return Err(error).context("failed to install SIGINT handler");
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_pipe = WakePipe::new()?;
        let stop_wake = stop_pipe.handle();
        let relay_stop = Arc::clone(&stop);
        let relay = thread::Builder::new()
            .name("niri-xmb-signal".into())
            .spawn(move || {
                let Some((sig_reader, _)) = SIGNAL_PIPE.get() else {
                    return;
                };
                while !relay_stop.load(Ordering::Acquire) {
                    let sig_fd = sig_reader.as_fd();
                    let stop_fd = stop_pipe.as_fd();
                    let mut fds = [
                        PollFd::new(&sig_fd, PollFlags::IN),
                        PollFd::new(&stop_fd, PollFlags::IN),
                    ];
                    match poll(&mut fds, None) {
                        Ok(_) => {}
                        Err(Errno::INTR) => continue,
                        Err(_) => break,
                    }
                    if relay_stop.load(Ordering::Acquire) {
                        break;
                    }
                    if fds[0].revents().contains(PollFlags::IN) {
                        drain_nonblocking(sig_reader);
                        wake.wake();
                    }
                    if fds[1].revents().contains(PollFlags::IN) {
                        stop_pipe.drain();
                    }
                }
            })
            .context("failed to spawn signal relay thread")?;

        Ok(Self {
            prev_term,
            prev_int,
            stop,
            stop_wake,
            relay: Some(relay),
        })
    }
}

impl Drop for SignalGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::sigaction(libc::SIGTERM, &self.prev_term, std::ptr::null_mut());
            let _ = libc::sigaction(libc::SIGINT, &self.prev_int, std::ptr::null_mut());
        }
        self.stop.store(true, Ordering::Release);
        self.stop_wake.wake();
        if let Some(relay) = self.relay.take() {
            let _ = relay.join();
        }
    }
}

fn drain_nonblocking(mut reader: &UnixStream) {
    let mut bytes = [0u8; 64];
    loop {
        match reader.read(&mut bytes) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn main() -> ExitCode {
    match cli::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.is::<cli::ControlRejectedError>() => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("Error: {error:?}");
            ExitCode::FAILURE
        }
    }
}

/// Match configured bars against the connected outputs.
///
/// An empty `[[bars]]` list means "one bar per connected output", which is
/// what a fresh install should get. An explicit list keeps entries for
/// disconnected connectors so their bar appears automatically when the
/// display attaches later, while warning loudly when connectors are offline.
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

    let mut connected_count = 0usize;
    for bar in &config.bars {
        if output_names.contains(&bar.output) {
            connected_count += 1;
        } else {
            tracing::warn!(output = %bar.output, "configured bar output is not connected");
        }
    }

    if config.bars_enabled && connected_count == 0 && !config.bars.is_empty() {
        let configured: Vec<&str> = config.bars.iter().map(|bar| bar.output.as_str()).collect();
        tracing::error!(
            configured = %configured.join(", "),
            connected = %output_names.join(", "),
            "no configured bar output is connected; waiting for a configured output to attach"
        );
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
    if !wait_for_daemon_released(&socket, Duration::from_secs(3)) {
        anyhow::bail!(
            "stale daemon did not release {} within 3 seconds",
            socket.display()
        );
    }
    tracing::info!(socket = %socket.display(), "stale daemon stopped");
    Ok(())
}

fn wait_for_daemon_released(socket_path: &Path, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if ipc::daemon_ownership_released(socket_path) {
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
    // Claim exclusive daemon ownership before touching Wayland surfaces,
    // gamepad devices, the virtual keyboard, or the snapshot mirror.
    let instance_lock = ipc::lock_instance_default()?;

    let output_names = connected_outputs()?;
    if output_names.is_empty() {
        // Every display can be off or unplugged at login. Surfaces are added as
        // outputs connect; exiting here would use up the unit's restart limit.
        tracing::warn!("Niri reported no connected outputs; waiting for one to attach");
    }
    let auto_bars = config.bars_enabled && config.bars.is_empty();
    resolve_bars(&mut config, &output_names);

    let (snapshot_tx, snapshot_rx) = unbounded();
    let (niri_command_tx, niri_command_rx) = unbounded();
    let (cursor_restore_tx, cursor_restore_rx) = unbounded();
    let (niri_health_tx, niri_health_rx) = unbounded();
    let (niri_transaction_tx, niri_transaction_rx) = unbounded();
    let wake = WakePipe::new()?;
    let _signals = SignalGuard::install(wake.handle())?;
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
    let mut surfaces = SurfaceManager::new(&surface_bars, &output_names, auto_bars, ui_tx)
        .context("failed to initialize layer-shell surfaces")?;
    if config.bars_enabled {
        surfaces.sync_bars(&mut config.bars);
    }
    let mut renderer = Renderer::new();
    // The hub must exist before the gamepad service starts so its reader
    // threads can push live frames to subscribers from the first event.
    let subscriptions = std::sync::Arc::new(subscribe::SubscriptionHub::new());
    let mode_handoff = gamepad::ModeHandoff::from_env();
    let mut gamepad = gamepad::GamepadService::start_with_handoff(
        &config.gamepad,
        wake.handle(),
        Some(Arc::clone(&subscriptions)),
        mode_handoff.as_ref(),
    );
    let mut keyboard_emitter = init_keyboard_emitter(&config.gamepad, KeyboardEmitter::new);
    if gamepad.is_none() {
        // No readers will ever notify; subscribers still deserve one
        // (disabled/empty) gamepad frame instead of silence.
        subscriptions.publish_gamepad(&gamepad::gamepad_status_json(None).to_string());
    }

    let (control_tx, control_rx) = unbounded::<ControlRequest>();
    let control_server = ipc::serve_with_subscriptions(
        instance_lock,
        control_tx,
        wake.handle(),
        Arc::clone(&subscriptions),
    )?;
    // Created after the control server owns the socket and instance lock, and
    // dropped before the control server releases them.
    let mirror = mirror::SnapshotMirror::new();

    let initial_update = wait_for_snapshot(&snapshot_rx).unwrap_or_default();
    let mut state = DaemonCore::with_subscriptions(
        initial_update.snapshot,
        Arc::clone(&subscriptions),
        Instant::now(),
    );
    state.event_epoch = initial_update.event_epoch;
    if let Some(service) = &gamepad {
        state.sync_gamepad_context(service, &surfaces);
    }
    publish_snapshot(
        &state.snapshot,
        state.event_epoch,
        &subscriptions,
        mirror.as_ref(),
    );
    state.flush_popup_publish(&subscriptions);

    let mut wait_timeout = Duration::ZERO;
    let mut niri_watchdog = NiriWatchdog::default();
    let mut niri_gone = false;
    tracing::info!(
        config = %config_path.display(),
        background = %config.style.background,
        accent = %config.style.accent,
        "niri-xmb daemon started"
    );
    let loop_result: Result<()> = (|| {
        while state.running && shutdown_signal().is_none() {
            if let Err(error) = surfaces.dispatch(&wake, wait_timeout) {
                tracing::warn!(%error, "Wayland dispatch failed");
                // Niri is the compositor too. Without its socket there is
                // nothing to reconnect to, so exit cleanly for the unit rather
                // than as a failure it would retry.
                if !niri::socket_exists() {
                    niri_gone = true;
                    state.running = false;
                    break;
                }
                return Err(error).context("Wayland dispatch failed");
            }
            if let Some(signal) = shutdown_signal() {
                tracing::info!(signal, "received shutdown signal; shutting down");
                state.running = false;
                break;
            }
            if config.bars_enabled {
                surfaces.sync_bars(&mut config.bars);
            }
            state.dirty |= surfaces.needs_redraw();
            let now = Instant::now();
            state.now = now;

            while let Ok(request) = cursor_restore_rx.try_recv() {
                let outcome = if surfaces.restore_pointer(request.x, request.y) {
                    niri::RestorationStatus::Completed
                } else {
                    tracing::warn!("cursor restore requested but virtual-pointer is unavailable");
                    niri::RestorationStatus::Failed(
                        "virtual-pointer or output geometry unavailable".into(),
                    )
                };
                if let Some(request_id) = request.request_id {
                    state
                        .drop_transactions
                        .record_cursor_restoration(request_id, outcome);
                }
            }

            while let Ok(update) = niri_health_rx.try_recv() {
                state.niri_health.apply(update);
            }

            let mut synced_snapshot = false;
            while let Ok(next) = snapshot_rx.try_recv() {
                state.sync_snapshot_update(next, &config, &mut surfaces, &mut renderer)?;
                synced_snapshot = true;
            }
            if synced_snapshot {
                state.flush_snapshot_publish(&subscriptions, mirror.as_ref());
                if let Some(service) = &gamepad {
                    state.sync_gamepad_context(service, &surfaces);
                }
            }

            niri_watchdog.observe(state.niri_health.event_stream_connected, now);
            if niri_watchdog.verdict(
                state.niri_health.event_stream_connected,
                niri::socket_exists(),
                now,
            ) == NiriLiveness::Gone
            {
                tracing::info!("Niri is gone; shutting down");
                niri_gone = true;
                state.running = false;
                break;
            }
            while let Ok(result) = niri_transaction_rx.try_recv() {
                state.drop_transactions.record_action_result(result, now);
            }
            state.reconcile_drops(&mut surfaces, &mut renderer)?;

            state.raise_peek(&config, &mut surfaces, &mut renderer)?;
            state.expire_peek(&mut surfaces, &mut renderer)?;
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
                if !state.running || shutdown_signal().is_some() {
                    state.running = false;
                    break;
                }
            }
            if !state.running || shutdown_signal().is_some() {
                state.running = false;
                break;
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
            state.close_lost_popup(&mut surfaces, &mut renderer, &config)?;
            state.flush_popup_publish(&subscriptions);
            let animating = state.draw(&mut surfaces, &mut renderer, &config)?;
            // Wayland frame callbacks and producer wakeups drive the loop. Timers
            // only provide deadlines for animation/focus/peek state and a safety
            // fallback; settled input does not burn CPU in a fixed sleep loop.
            wait_timeout = state.next_wait(&config, animating, Instant::now());
        }
        Ok(())
    })();

    // Niri may already be gone, so hiding is best effort: drop control receivers
    // and state before the server joins workers, remove the mirror before the
    // instance lock releases, and drop pad grabs before exiting.
    if let Err(error) = surfaces.hide_all_popups() {
        tracing::debug!(%error, "failed to hide popups during shutdown");
    }
    if let Some(handoff) = mode_handoff.as_ref() {
        if !niri_gone && loop_result.is_ok() && niri::socket_exists() {
            if let Some(service) = gamepad.as_mut() {
                service.save_handoff(handoff);
            } else {
                handoff.discard();
            }
        } else {
            handoff.discard();
        }
    }
    drop(control_rx);
    drop(state);
    drop(mirror);
    drop(keyboard_emitter);
    drop(gamepad);
    drop(control_server);
    loop_result
}

/// Initialize the virtual keyboard emitter only when gamepad input is enabled.
///
/// Panel-only installs skip `/dev/uinput` altogether so no open attempts or
/// warnings occur unless the user opts into gamepad navigation.
fn init_keyboard_emitter(
    config: &config::GamepadConfig,
    open: impl FnOnce(&config::GamepadConfig) -> Result<Option<KeyboardEmitter>>,
) -> Option<KeyboardEmitter> {
    if !config.enabled {
        return None;
    }
    match open(config) {
        Ok(emitter) => emitter,
        Err(error) => {
            tracing::warn!(%error, "gamepad keyboard bindings unavailable");
            None
        }
    }
}

fn connected_outputs() -> Result<Vec<String>> {
    let mut socket = Socket::connect().context("NIRI_SOCKET is unavailable")?;
    match socket.send(Request::Outputs)? {
        Ok(Response::Outputs(outputs)) => Ok(active_output_names(&outputs)),
        Ok(response) => anyhow::bail!("unexpected Niri response: {response:?}"),
        Err(error) => anyhow::bail!(error),
    }
}

fn active_output_names(outputs: &HashMap<String, niri_ipc::Output>) -> Vec<String> {
    let mut names: Vec<_> = outputs
        .iter()
        .filter(|(_, output)| output.logical.is_some())
        .map(|(name, _)| name.clone())
        .collect();
    names.sort();
    names
}

fn wait_for_snapshot(
    receiver: &crossbeam_channel::Receiver<SnapshotUpdate>,
) -> Option<SnapshotUpdate> {
    receiver.recv_timeout(Duration::from_secs(2)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PopupOutputs;
    use crate::daemon_core::{
        Deadlines, SELF_FOCUS_GRACE, peek_deadline_reached, peek_should_skip,
        popup_capture_outside, popup_output_targets, should_close_manual_outside,
        should_close_on_external_focus_change, should_replay_outside_click,
    };
    use crate::focus::live_window_ids;
    use crate::model::OutputModel;
    use crate::panel::{PopupMode, panel_input_active};
    use crate::test_fixtures::{snapshot, window, workspace};
    use crate::wayland::PopupInput;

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
    fn bars_naming_disconnected_outputs_are_preserved() {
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
        assert_eq!(outputs, vec!["HDMI-A-1", "eDP-1"]);

        // Every explicit bar offline must stay retained and must not trigger auto-detect.
        config.bars = vec![BarConfig {
            output: "HDMI-A-1".to_string(),
            ..BarConfig::default()
        }];
        resolve_bars(&mut config, &["eDP-1".to_string()]);
        let outputs: Vec<&str> = config.bars.iter().map(|bar| bar.output.as_str()).collect();
        assert_eq!(outputs, vec!["HDMI-A-1"]);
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

        let deadlines = Deadlines::new(Duration::from_millis(250), now);
        assert_eq!(deadlines.wait(), Duration::from_millis(250));

        let mut deadlines = Deadlines::new(Duration::from_millis(250), now);
        deadlines.at(now + Duration::from_millis(90));
        deadlines.at(now + Duration::from_millis(30));
        deadlines.at(now + Duration::from_millis(60));
        assert_eq!(deadlines.wait(), Duration::from_millis(30));

        let mut deadlines = Deadlines::new(Duration::from_millis(250), now);
        deadlines.at(now + Duration::from_secs(5));
        assert_eq!(deadlines.wait(), Duration::from_millis(250));

        let mut deadlines = Deadlines::new(Duration::from_millis(250), now);
        deadlines.after(now - Duration::from_millis(80), Duration::from_millis(120));
        assert_eq!(deadlines.wait(), Duration::from_millis(40));

        let mut deadlines = Deadlines::new(Duration::from_millis(250), now);
        deadlines.at(now - Duration::from_millis(5));
        assert_eq!(deadlines.wait(), Duration::ZERO);
    }

    #[test]
    fn popup_capture_and_targets_cover_multi_output_and_peek_rules() {
        let mut config = Config::default();
        config.peek.enabled = true;
        config.popup.outputs = PopupOutputs::All;
        config.behavior.close_on_outside_click = true;
        let mut snap = snapshot();
        snap.outputs.insert(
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

        assert_eq!(popup_output_targets(&snap, &config), ["DP-1", "HDMI-A-1"]);
        assert!(popup_capture_outside(
            &config,
            PopupMode::Manual,
            PopupInput::FULL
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
        assert!(peek_should_skip(&config, &snap, PopupMode::Manual));
        assert!(!panel_input_active(PopupMode::Peek, true));
        assert!(panel_input_active(PopupMode::PeekArmed, true));
    }

    /// A file picker or dialog appearing takes focus without the user
    /// navigating, so the window set changing must be detectable.
    #[test]
    fn a_window_opening_or_closing_changes_the_live_window_set() {
        let snap = snapshot();
        let before = live_window_ids(&snap);
        assert!(!before.is_empty());

        let mut opened = snap.clone();
        let ws = &mut opened.outputs.get_mut("DP-1").unwrap().workspaces[0];
        ws.columns
            .entry(99)
            .or_default()
            .insert(0, window(9999, 99));
        let after_open = live_window_ids(&opened);
        assert_ne!(before, after_open);
        assert!(after_open.contains(&9999));

        let mut closed = snap.clone();
        closed.outputs.get_mut("DP-1").unwrap().workspaces[0]
            .columns
            .remove(&0);
        assert_ne!(before, live_window_ids(&closed));
    }

    #[test]
    fn stacked_windows_keep_their_column_and_row_slots() {
        let mut ws = workspace(9, 0, 0);
        ws.columns.clear();
        ws.columns.entry(4).or_default().insert(2, window(901, 4));
        ws.columns.entry(4).or_default().insert(7, window(902, 4));
        ws.columns.entry(8).or_default().insert(1, window(903, 8));

        assert_eq!(
            ws.window_slot(901),
            Some(crate::model::WindowSlot { column: 0, row: 0 })
        );
        assert_eq!(
            ws.window_slot(902),
            Some(crate::model::WindowSlot { column: 0, row: 1 })
        );
        assert_eq!(
            ws.window_slot(903),
            Some(crate::model::WindowSlot { column: 1, row: 0 })
        );
        assert_eq!(ws.max_stack(), 2);
    }

    #[test]
    fn active_output_names_skips_disabled_outputs_without_logical_geometry() {
        let mut outputs = HashMap::new();
        outputs.insert(
            "DP-1".into(),
            niri_ipc::Output {
                name: "DP-1".into(),
                make: String::new(),
                model: String::new(),
                serial: None,
                physical_size: None,
                modes: Vec::new(),
                current_mode: None,
                is_custom_mode: false,
                vrr_supported: false,
                vrr_enabled: false,
                logical: Some(niri_ipc::LogicalOutput {
                    x: 0,
                    y: 0,
                    width: 2560,
                    height: 1440,
                    scale: 1.0,
                    transform: niri_ipc::Transform::Normal,
                }),
            },
        );
        outputs.insert(
            "HDMI-A-1".into(),
            niri_ipc::Output {
                name: "HDMI-A-1".into(),
                make: String::new(),
                model: String::new(),
                serial: None,
                physical_size: None,
                modes: Vec::new(),
                current_mode: None,
                is_custom_mode: false,
                vrr_supported: false,
                vrr_enabled: false,
                logical: None,
            },
        );

        assert_eq!(active_output_names(&outputs), vec!["DP-1"]);
    }

    #[test]
    fn signal_guard_catches_sigterm_and_wakes_event_loop() {
        let wake = WakePipe::new().unwrap();
        let guard = SignalGuard::install(wake.handle()).unwrap();
        assert_eq!(shutdown_signal(), None);

        unsafe {
            assert_eq!(libc::raise(libc::SIGTERM), 0);
        }

        let wake_fd = wake.as_fd();
        let mut fds = [PollFd::new(&wake_fd, PollFlags::IN)];
        let timeout = rustix::time::Timespec {
            tv_sec: 1,
            tv_nsec: 0,
        };
        let ready = poll(&mut fds, Some(&timeout)).unwrap();
        assert!(ready > 0, "signal relay must wake the daemon wake pipe");
        assert_eq!(shutdown_signal(), Some(libc::SIGTERM));

        drop(guard);
        SHUTDOWN_SIGNAL.store(0, Ordering::Release);
    }

    #[test]
    fn keyboard_emitter_is_skipped_when_gamepad_is_disabled() {
        let default_config = Config::default();
        assert!(!default_config.gamepad.enabled);
        let emitter = init_keyboard_emitter(&default_config.gamepad, |_| {
            panic!("must not attempt to open /dev/uinput when gamepad.enabled is false");
        });
        assert!(emitter.is_none());

        let mut enabled_config = Config::default();
        enabled_config.gamepad.enabled = true;
        let mut called = false;
        let emitter = init_keyboard_emitter(&enabled_config.gamepad, |_| {
            called = true;
            Err(anyhow::anyhow!("simulated /dev/uinput error"))
        });
        assert!(called, "opener must run when gamepad.enabled is true");
        assert!(emitter.is_none());
    }

    #[test]
    fn keyboard_popup_verbs_work_when_gamepad_is_disabled() {
        let config = Config::default();
        assert!(!config.gamepad.enabled);
        for (keysym, expected) in [
            (0xff52, crate::config::PopupVerb::Up),
            (0xff54, crate::config::PopupVerb::Down),
            (0xff51, crate::config::PopupVerb::Left),
            (0xff53, crate::config::PopupVerb::Right),
            (0xff0d, crate::config::PopupVerb::Confirm),
            (0xff09, crate::config::PopupVerb::Next),
            (0xfe20, crate::config::PopupVerb::Previous),
            (0xff1b, crate::config::PopupVerb::Close),
        ] {
            assert_eq!(
                crate::config::popup_verb_for_keysym(&config.gamepad.popup, keysym),
                Some(expected)
            );
        }
    }
}
