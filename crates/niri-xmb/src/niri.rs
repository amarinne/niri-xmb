use crate::config::NaviNiriAction;
use crate::model::{NiriState, Snapshot};
use crate::wake::WakeHandle;
use crossbeam_channel::{Receiver, Sender};
use niri_ipc::socket::Socket;
use niri_ipc::{Action, Event, Request, Response, WorkspaceReferenceArg};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// Upper bound on a single blocking query (`Outputs` / `OverviewState`) over
/// Niri's IPC socket so a stalled compositor cannot permanently wedge the
/// event thread.
const NIRI_QUERY_IO_TIMEOUT: Duration = Duration::from_millis(1000);
/// Upper bound on a single Niri action socket send/receive. Drop transactions
/// further cap each step to the remaining action budget.
const NIRI_ACTION_IO_TIMEOUT: Duration = Duration::from_millis(600);
/// Short bound for compensating focus restoration after a timed-out or failed
/// step.
const RESTORE_FOCUS_IO_TIMEOUT: Duration = Duration::from_millis(200);

/// How long the daemon keeps retrying after Niri's socket path disappears
/// before it shuts itself down. A surviving daemon would otherwise keep a
/// dead `NIRI_SOCKET`, block a replacement on the control socket, and never
/// see the restarted compositor.
pub const NIRI_GONE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NiriHealth {
    pub event_stream_connected: bool,
    pub last_event_error: Option<String>,
    pub last_action_error: Option<String>,
}

impl NiriHealth {
    pub fn apply(&mut self, update: NiriHealthUpdate) {
        match update {
            NiriHealthUpdate::EventConnected => self.event_stream_connected = true,
            NiriHealthUpdate::EventDisconnected(error) => {
                self.event_stream_connected = false;
                self.last_event_error = Some(error);
            }
            NiriHealthUpdate::ActionFailed(error) => self.last_action_error = Some(error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NiriHealthUpdate {
    EventConnected,
    EventDisconnected(String),
    ActionFailed(String),
}

/// Whether the Niri this daemon belongs to can still come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NiriLiveness {
    Alive,
    Gone,
}

/// Decide whether a lost event stream means the Niri session is gone.
///
/// The socket path is authoritative: while it exists, a dropped event stream
/// is a compositor hiccup and the event thread reconnects. Only after the
/// path is gone and reconnection has failed for the whole timeout does this
/// daemon exit, so a replacement cannot start against a stale control socket.
pub fn niri_liveness(
    event_stream_connected: bool,
    niri_socket_exists: bool,
    failing_for: Option<Duration>,
) -> NiriLiveness {
    if event_stream_connected || niri_socket_exists {
        return NiriLiveness::Alive;
    }
    match failing_for {
        Some(elapsed) if elapsed >= NIRI_GONE_TIMEOUT => NiriLiveness::Gone,
        _ => NiriLiveness::Alive,
    }
}

/// Tracks how long the event stream has been down.
///
/// A successful reconnect clears the start time, so the timeout always
/// measures one continuous failure and a recovered stream never carries an
/// old countdown into the next failure.
#[derive(Debug, Default)]
pub struct NiriWatchdog {
    failing_since: Option<Instant>,
}

impl NiriWatchdog {
    pub fn observe(&mut self, event_stream_connected: bool, now: Instant) {
        if event_stream_connected {
            self.failing_since = None;
        } else if self.failing_since.is_none() {
            self.failing_since = Some(now);
        }
    }

    pub fn failing_for(&self, now: Instant) -> Option<Duration> {
        self.failing_since
            .map(|since| now.saturating_duration_since(since))
    }

    pub fn verdict(
        &self,
        event_stream_connected: bool,
        niri_socket_exists: bool,
        now: Instant,
    ) -> NiriLiveness {
        niri_liveness(
            event_stream_connected,
            niri_socket_exists,
            self.failing_for(now),
        )
    }
}

/// Whether the socket path Niri exported in `NIRI_SOCKET` still exists.
pub fn socket_exists() -> bool {
    std::env::var_os(niri_ipc::socket::SOCKET_PATH_ENV)
        .map(PathBuf::from)
        .is_some_and(|path| path.exists())
}

#[derive(Debug, Clone)]
pub enum NiriCommand {
    FocusWindow(u64),
    FocusWorkspace(u64),
    MoveTiled {
        window_id: u64,
        source_workspace_id: u64,
        workspace_id: u64,
        column: usize,
        join: Option<JoinDirection>,
        source_joined: bool,
        restore_focus: Option<u64>,
        restore_cursor: Option<(f64, f64)>,
    },
    MoveFloating {
        window_id: u64,
        source_workspace_id: u64,
        workspace_id: u64,
        x: f64,
        y: f64,
        make_floating: bool,
        restore_focus: Option<u64>,
        restore_cursor: Option<(f64, f64)>,
    },
    /// Put a window into a new workspace at `insert_index`.
    MoveNewWorkspace {
        window_id: u64,
        holder_workspace_id: u64,
        insert_index: usize,
        source_joined: bool,
        restore_focus: Option<u64>,
        restore_cursor: Option<(f64, f64)>,
    },
    Navi(NaviNiriAction),
}

/// One snapshot delivered by the Niri event thread together with its stream
/// epoch so subscribers can distinguish reconnect boundaries.
#[derive(Debug, Clone, Default)]
pub struct SnapshotUpdate {
    pub snapshot: Snapshot,
    pub event_epoch: u64,
}

/// One request to restore pointer coordinates on the Wayland thread.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CursorRestoreRequest {
    pub request_id: Option<u64>,
    pub x: f64,
    pub y: f64,
}

/// One command for the action worker.
#[derive(Debug, Clone)]
pub struct NiriRequest {
    /// Set when the caller is waiting for a structured result -- a drop
    /// transaction. `None` is fire-and-forget: run it and log any failure.
    pub request_id: Option<u64>,
    /// Skip execution once the clock reaches this instant so a timed-out drop
    /// cannot mutate layout after the daemon has already replied.
    pub deadline: Option<Instant>,
    pub command: NiriCommand,
}

impl From<NiriCommand> for NiriRequest {
    fn from(command: NiriCommand) -> Self {
        Self {
            request_id: None,
            deadline: None,
            command,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionStep {
    FocusWindow,
    FocusWorkspace,
    DetachJoinedSource,
    MoveToTiling,
    MoveToFloating,
    MoveToWorkspace,
    FocusMovedWindow,
    MoveColumn,
    MoveWorkspaceToIndex,
    JoinLeft,
    MoveFloatingWindow,
    RestoreFocus,
    Navi,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionStepFailure {
    pub step: ActionStep,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestorationStatus {
    NotRequested,
    Queued,
    Completed,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionTransactionResult {
    pub request_id: u64,
    pub completed_steps: Vec<ActionStep>,
    pub failure: Option<ActionStepFailure>,
    pub focus_restoration: RestorationStatus,
    pub cursor_restoration: RestorationStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinDirection {
    Left,
}

pub fn spawn(
    snapshot_tx: Sender<SnapshotUpdate>,
    command_rx: Receiver<NiriRequest>,
    cursor_restore_tx: Sender<CursorRestoreRequest>,
    health_tx: Sender<NiriHealthUpdate>,
    transaction_tx: Sender<ActionTransactionResult>,
    wake: WakeHandle,
) {
    let event_wake = wake.clone();
    let event_health_tx = health_tx.clone();
    thread::Builder::new()
        .name("niri-xmb-events".into())
        .spawn(move || run_events(snapshot_tx, event_health_tx, event_wake))
        .expect("failed to spawn niri IPC thread");
    thread::Builder::new()
        .name("niri-xmb-actions".into())
        .spawn(move || {
            while let Ok(request) = command_rx.recv() {
                let mut transport = SocketActionTransport::default();
                handle_action_request(
                    request,
                    Instant::now(),
                    &mut transport,
                    &cursor_restore_tx,
                    &health_tx,
                    &transaction_tx,
                    &wake,
                );
            }
        })
        .expect("failed to spawn niri action thread");
}

fn handle_action_request<T: ActionTransport>(
    request: NiriRequest,
    now: Instant,
    transport: &mut T,
    cursor_restore_tx: &Sender<CursorRestoreRequest>,
    health_tx: &Sender<NiriHealthUpdate>,
    transaction_tx: &Sender<ActionTransactionResult>,
    wake: &WakeHandle,
) {
    let mut first = true;
    handle_action_request_with_clock(
        request,
        &mut || {
            if first {
                first = false;
                now
            } else {
                Instant::now()
            }
        },
        transport,
        cursor_restore_tx,
        health_tx,
        transaction_tx,
        wake,
    );
}

fn handle_action_request_with_clock<T: ActionTransport>(
    request: NiriRequest,
    clock: &mut impl FnMut() -> Instant,
    transport: &mut T,
    cursor_restore_tx: &Sender<CursorRestoreRequest>,
    health_tx: &Sender<NiriHealthUpdate>,
    transaction_tx: &Sender<ActionTransactionResult>,
    wake: &WakeHandle,
) {
    let NiriRequest {
        request_id,
        deadline,
        command,
    } = request;
    let started_at = clock();
    if deadline.is_some_and(|limit| started_at >= limit) {
        tracing::warn!(request_id = ?request_id, "skipping expired Niri action");
        if let Some(request_id) = request_id {
            let _ = transaction_tx.send(ActionTransactionResult {
                request_id,
                completed_steps: Vec::new(),
                failure: Some(ActionStepFailure {
                    step: ActionStep::FocusWindow,
                    error: "drop action expired before execution".into(),
                }),
                focus_restoration: RestorationStatus::NotRequested,
                cursor_restoration: RestorationStatus::NotRequested,
            });
        }
        wake.wake();
        return;
    }

    let restore_cursor = command.restore_cursor();
    let mut execution = execute_command_with_deadline(command, deadline, clock, transport);
    let expired_after = deadline.is_some_and(|limit| clock() >= limit);
    if !expired_after {
        restore_cursor_position(
            request_id,
            restore_cursor,
            cursor_restore_tx,
            &mut execution.cursor_restoration,
            wake,
        );
    } else if restore_cursor.is_some() {
        execution.cursor_restoration =
            RestorationStatus::Failed("cursor restoration skipped after action timeout".into());
    }
    if let Some(failure) = &execution.failure {
        tracing::warn!(
            request_id = ?request_id,
            step = ?failure.step,
            error = %failure.error,
            "Niri action failed"
        );
        let _ = health_tx.send(NiriHealthUpdate::ActionFailed(failure.error.clone()));
    }
    // Only a transaction has someone waiting on a structured result.
    if let Some(request_id) = request_id {
        let _ = transaction_tx.send(ActionTransactionResult {
            request_id,
            completed_steps: execution.completed_steps,
            failure: execution.failure,
            focus_restoration: execution.focus_restoration,
            cursor_restoration: execution.cursor_restoration,
        });
    }
    wake.wake();
}

/// Connect and start the event stream.
///
/// `None` means the attempt failed; the reason has already been logged and
/// published as a health update, and the caller should back off and retry.
fn connect_event_stream(health_tx: &Sender<NiriHealthUpdate>, wake: &WakeHandle) -> Option<Socket> {
    let mut socket = match Socket::connect() {
        Ok(socket) => socket,
        Err(_) => {
            tracing::warn!("cannot connect to Niri IPC; retrying");
            publish_health(
                health_tx,
                wake,
                NiriHealthUpdate::EventDisconnected("cannot connect to Niri IPC".into()),
            );
            return None;
        }
    };
    match socket.send(Request::EventStream) {
        Ok(Ok(Response::Handled)) => {}
        Ok(Err(error)) => {
            tracing::warn!(%error, "Niri rejected event stream");
            publish_health(
                health_tx,
                wake,
                NiriHealthUpdate::EventDisconnected(format!("Niri rejected event stream: {error}")),
            );
            return None;
        }
        Ok(Ok(response)) => {
            tracing::warn!(?response, "unexpected Niri event-stream response");
            publish_health(
                health_tx,
                wake,
                NiriHealthUpdate::EventDisconnected(format!(
                    "unexpected Niri event-stream response: {response:?}"
                )),
            );
            return None;
        }
        Err(error) => {
            tracing::warn!(%error, "failed to start Niri event stream");
            publish_health(
                health_tx,
                wake,
                NiriHealthUpdate::EventDisconnected(format!(
                    "failed to start Niri event stream: {error}"
                )),
            );
            return None;
        }
    }
    Some(socket)
}

/// Read events until the stream drops, pushing a snapshot after any event
/// that changed something.
///
/// Niri replays its state on connect, workspaces first. That one event is held
/// back until the next so nobody sees every workspace empty for a frame.
fn pump_event_stream(
    socket: Socket,
    state: &mut NiriState,
    query: &mut QuerySocket,
    snapshot_tx: &Sender<SnapshotUpdate>,
    health_tx: &Sender<NiriHealthUpdate>,
    wake: &WakeHandle,
) {
    let mut read_event = socket.read_events();
    let mut replaying = true;
    let mut held_back = false;
    loop {
        let event = match read_event() {
            Ok(event) => event,
            // Newer Niri releases add event variants (e.g. TouchpadToggled) that the
            // pinned niri-ipc cannot decode. Skip them instead of dropping the stream.
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                tracing::debug!(%error, "skipping undecodable Niri event");
                continue;
            }
            Err(error) => {
                tracing::warn!(%error, "Niri event stream disconnected");
                publish_health(
                    health_tx,
                    wake,
                    NiriHealthUpdate::EventDisconnected(format!(
                        "Niri event stream disconnected: {error}"
                    )),
                );
                break;
            }
        };
        replaying &= matches!(event, Event::WorkspacesChanged { .. });
        let refresh = apply_event(state, event, query) || held_back;
        held_back = refresh && replaying;
        if refresh
            && !held_back
            && snapshot_tx
                .try_send(SnapshotUpdate {
                    snapshot: state.snapshot(),
                    event_epoch: state.event_epoch(),
                })
                .is_ok()
        {
            wake.wake();
        }
    }
}

fn run_events(
    snapshot_tx: Sender<SnapshotUpdate>,
    health_tx: Sender<NiriHealthUpdate>,
    wake: WakeHandle,
) {
    let mut query = QuerySocket::default();
    let mut state = NiriState::default();
    loop {
        refresh_outputs(&mut state, &mut query);

        let Some(socket) = connect_event_stream(&health_tx, &wake) else {
            query.reset();
            thread::sleep(Duration::from_secs(2));
            continue;
        };

        publish_health(&health_tx, &wake, NiriHealthUpdate::EventConnected);
        pump_event_stream(
            socket,
            &mut state,
            &mut query,
            &snapshot_tx,
            &health_tx,
            &wake,
        );
        state.reset_for_reconnect();
        query.reset();
        thread::sleep(Duration::from_millis(500));
    }
}

fn publish_health(
    health_tx: &Sender<NiriHealthUpdate>,
    wake: &WakeHandle,
    update: NiriHealthUpdate,
) {
    if health_tx.send(update).is_ok() {
        wake.wake();
    }
}

/// Blocking Niri IPC socket with bounded read and write timeouts.
struct TimedNiriSocket {
    stream: BufReader<UnixStream>,
}

impl TimedNiriSocket {
    fn connect(path: Option<&Path>, timeout: Duration) -> std::io::Result<Self> {
        let stream = match path {
            Some(path) => UnixStream::connect(path)?,
            None => {
                let socket_path =
                    std::env::var_os(niri_ipc::socket::SOCKET_PATH_ENV).ok_or_else(|| {
                        std::io::Error::new(
                            std::io::ErrorKind::NotFound,
                            format!(
                                "{} is not set, are you running this within niri?",
                                niri_ipc::socket::SOCKET_PATH_ENV
                            ),
                        )
                    })?;
                UnixStream::connect(socket_path)?
            }
        };
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        Ok(Self {
            stream: BufReader::new(stream),
        })
    }

    fn set_timeout(&mut self, timeout: Duration) -> std::io::Result<()> {
        let stream = self.stream.get_mut();
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        Ok(())
    }

    fn send(&mut self, request: Request) -> std::io::Result<niri_ipc::Reply> {
        let mut buf = serde_json::to_string(&request)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        buf.push('\n');
        self.stream.get_mut().write_all(buf.as_bytes())?;

        buf.clear();
        let read = self.stream.read_line(&mut buf)?;
        if read == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "Niri IPC socket closed before reply",
            ));
        }
        serde_json::from_str(&buf)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }
}

/// Persistent Niri IPC query socket held by the event thread.
///
/// Reuses one connection across `Outputs` and `OverviewState` refreshes and
/// transparently reconnects once on any I/O error so compositor restarts
/// recover without dropping state.
#[derive(Default)]
struct QuerySocket {
    path: Option<PathBuf>,
    socket: Option<TimedNiriSocket>,
    timeout: Option<Duration>,
}

impl QuerySocket {
    #[cfg(test)]
    fn for_path(path: PathBuf) -> Self {
        Self {
            path: Some(path),
            socket: None,
            timeout: None,
        }
    }

    #[cfg(test)]
    fn for_path_with_timeout(path: PathBuf, timeout: Duration) -> Self {
        Self {
            path: Some(path),
            socket: None,
            timeout: Some(timeout),
        }
    }

    fn reset(&mut self) {
        self.socket = None;
    }

    fn io_timeout(&self) -> Duration {
        self.timeout.unwrap_or(NIRI_QUERY_IO_TIMEOUT)
    }

    fn connect(&self) -> std::io::Result<TimedNiriSocket> {
        TimedNiriSocket::connect(self.path.as_deref(), self.io_timeout())
    }

    fn send_once(&mut self, request: Request) -> std::io::Result<niri_ipc::Reply> {
        let socket = match self.socket {
            Some(ref mut socket) => socket,
            None => self.socket.insert(self.connect()?),
        };
        socket.send(request)
    }

    fn send(&mut self, request: Request) -> std::io::Result<niri_ipc::Reply> {
        match self.send_once(request.clone()) {
            Ok(reply) => Ok(reply),
            Err(error) => {
                tracing::debug!(%error, "retrying Niri query on a fresh socket");
                self.socket = None;
                let result = self.send_once(request);
                if result.is_err() {
                    self.socket = None;
                }
                result
            }
        }
    }
}

/// Re-read the output layout and the overview flag.
///
/// Uses the event thread's persistent [`QuerySocket`] rather than dialing a
/// new Unix socket on every workspace change, reconnecting automatically if
/// the connection drops.
fn refresh_outputs(state: &mut NiriState, query: &mut QuerySocket) {
    if let Ok(Ok(Response::Outputs(outputs))) = query.send(Request::Outputs) {
        state.replace_outputs(outputs);
    }
    // Overview state only arrives as an event on change, so seed it here. Niri
    // sends ConfigLoaded on connect, which brings us through this path.
    if let Ok(Ok(Response::OverviewState(overview))) = query.send(Request::OverviewState) {
        state.set_overview_open(overview.is_open);
    }
}

fn apply_event(state: &mut NiriState, event: Event, query: &mut QuerySocket) -> bool {
    match event {
        Event::WorkspacesChanged { workspaces } => {
            state.replace_workspaces(workspaces);
            refresh_outputs(state, query);
            true
        }
        Event::WorkspaceUrgencyChanged { id, urgent } => state.set_workspace_urgent(id, urgent),
        Event::WorkspaceActivated { id, focused } => {
            state.activate_workspace(id, focused);
            true
        }
        Event::WorkspaceActiveWindowChanged {
            workspace_id,
            active_window_id,
        } => {
            state.set_workspace_active_window(workspace_id, active_window_id);
            true
        }
        Event::WindowsChanged { windows } => {
            state.replace_windows(windows);
            true
        }
        Event::WindowOpenedOrChanged { window } => state.upsert_window(window),
        Event::WindowClosed { id } => {
            state.remove_window(id);
            true
        }
        Event::WindowFocusChanged { id } => {
            state.set_focused_window(id);
            true
        }
        Event::WindowFocusTimestampChanged {
            id,
            focus_timestamp,
        } => {
            if let Some(window) = state.window_mut(id) {
                window.focus_timestamp = focus_timestamp;
            }
            false
        }
        Event::WindowUrgencyChanged { id, urgent } => state.set_window_urgent(id, urgent),
        Event::WindowLayoutsChanged { changes } => {
            let mut changed = false;
            for (id, layout) in changes {
                changed = state.set_window_layout(id, layout) || changed;
            }
            changed
        }
        Event::OverviewOpenedOrClosed { is_open } => {
            state.set_overview_open(is_open);
            true
        }
        Event::ConfigLoaded { .. } => {
            refresh_outputs(state, query);
            true
        }
        _ => false,
    }
}

impl NiriCommand {
    fn restore_cursor(&self) -> Option<(f64, f64)> {
        match self {
            Self::MoveTiled { restore_cursor, .. }
            | Self::MoveFloating { restore_cursor, .. }
            | Self::MoveNewWorkspace { restore_cursor, .. } => *restore_cursor,
            Self::FocusWindow(_) | Self::FocusWorkspace(_) | Self::Navi(_) => None,
        }
    }

    /// The window a move acts on, if the command moves one.
    fn window_id(&self) -> Option<u64> {
        match self {
            Self::MoveTiled { window_id, .. }
            | Self::MoveFloating { window_id, .. }
            | Self::MoveNewWorkspace { window_id, .. } => Some(*window_id),
            Self::FocusWindow(_) | Self::FocusWorkspace(_) | Self::Navi(_) => None,
        }
    }

    /// The window focus should return to if the move fails partway.
    fn restore_focus(&self) -> Option<u64> {
        match self {
            Self::MoveTiled { restore_focus, .. }
            | Self::MoveFloating { restore_focus, .. }
            | Self::MoveNewWorkspace { restore_focus, .. } => *restore_focus,
            Self::FocusWindow(_) | Self::FocusWorkspace(_) | Self::Navi(_) => None,
        }
    }
}

trait ActionTransport {
    fn send(&mut self, action: Action) -> anyhow::Result<()>;

    fn send_with_timeout(
        &mut self,
        action: Action,
        _timeout: Option<Duration>,
    ) -> anyhow::Result<()> {
        self.send(action)
    }
}

/// A Niri action socket held open across the steps of one command.
///
/// A tiled move issues up to six actions and reconnected for each one. Niri
/// serves many requests per connection, so keep one and rebuild it only on
/// error -- that way a compositor restart still recovers on the next action.
///
/// This is tidying, not a latency fix: measured against a live compositor a
/// connect costs about 0.024 ms against 0.047 ms for the query itself, and a
/// whole five-step move completes in about 4 ms. The drop that reported
/// failure for a successful move was caused by the two timeouts inverting,
/// not by socket setup.
enum ActionSendError {
    Transport(std::io::Error),
    Rejected(String),
}

/// Only absolute, repeatable Niri actions are safe to replay on a fresh socket
/// if a reused connection breaks before its reply arrives.
fn action_is_idempotent(action: &Action) -> bool {
    matches!(
        action,
        Action::FocusWindow { .. }
            | Action::FocusWorkspace { .. }
            | Action::MoveWindowToTiling { .. }
            | Action::MoveWindowToFloating { .. }
            | Action::MoveWindowToWorkspace { .. }
            | Action::MoveColumnToIndex { .. }
            | Action::MoveWorkspaceToIndex { .. }
            | Action::MoveFloatingWindow {
                x: niri_ipc::PositionChange::SetFixed(_),
                y: niri_ipc::PositionChange::SetFixed(_),
                ..
            }
    )
}

#[derive(Default)]
struct SocketActionTransport {
    path: Option<PathBuf>,
    socket: Option<TimedNiriSocket>,
    default_timeout: Option<Duration>,
}

impl SocketActionTransport {
    #[cfg(test)]
    fn for_path(path: PathBuf) -> Self {
        Self {
            path: Some(path),
            socket: None,
            default_timeout: None,
        }
    }

    #[cfg(test)]
    fn for_path_with_timeout(path: PathBuf, timeout: Duration) -> Self {
        Self {
            path: Some(path),
            socket: None,
            default_timeout: Some(timeout),
        }
    }

    fn effective_timeout(&self, timeout: Option<Duration>) -> Duration {
        let base = self.default_timeout.unwrap_or(NIRI_ACTION_IO_TIMEOUT);
        timeout
            .map(|limit| limit.min(base).max(Duration::from_millis(1)))
            .unwrap_or(base)
    }

    fn connect(&self, timeout: Duration) -> std::io::Result<TimedNiriSocket> {
        TimedNiriSocket::connect(self.path.as_deref(), timeout)
    }

    /// Send on the existing connection, opening one if there is none.
    fn send_once(
        &mut self,
        action: Action,
        timeout: Duration,
    ) -> std::result::Result<(), ActionSendError> {
        let socket = match self.socket {
            Some(ref mut socket) => {
                socket
                    .set_timeout(timeout)
                    .map_err(ActionSendError::Transport)?;
                socket
            }
            None => self
                .socket
                .insert(self.connect(timeout).map_err(ActionSendError::Transport)?),
        };
        match socket
            .send(Request::Action(action))
            .map_err(ActionSendError::Transport)?
        {
            Ok(Response::Handled) => Ok(()),
            Ok(response) => Err(ActionSendError::Rejected(format!(
                "unexpected Niri response: {response:?}"
            ))),
            Err(error) => Err(ActionSendError::Rejected(error)),
        }
    }
}

impl ActionTransport for SocketActionTransport {
    fn send(&mut self, action: Action) -> anyhow::Result<()> {
        self.send_with_timeout(action, None)
    }

    fn send_with_timeout(
        &mut self,
        action: Action,
        timeout: Option<Duration>,
    ) -> anyhow::Result<()> {
        let io_timeout = self.effective_timeout(timeout);
        let had_existing = self.socket.is_some();
        match self.send_once(action.clone(), io_timeout) {
            Ok(()) => Ok(()),
            Err(ActionSendError::Rejected(error)) => anyhow::bail!("{error}"),
            Err(ActionSendError::Transport(error)) => {
                self.socket = None;
                let is_timeout = matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                );
                if had_existing && !is_timeout && action_is_idempotent(&action) {
                    tracing::debug!(%error, "retrying idempotent Niri action on a fresh socket");
                    match self.send_once(action, io_timeout) {
                        Ok(()) => Ok(()),
                        Err(ActionSendError::Rejected(retry_error)) => {
                            anyhow::bail!("{retry_error}")
                        }
                        Err(ActionSendError::Transport(retry_error)) => {
                            self.socket = None;
                            Err(retry_error.into())
                        }
                    }
                } else if had_existing && !is_timeout {
                    anyhow::bail!(
                        "reused Niri action socket failed after sending non-idempotent action; outcome is uncertain: {error}"
                    );
                } else {
                    Err(error.into())
                }
            }
        }
    }
}

struct CommandExecution {
    completed_steps: Vec<ActionStep>,
    failure: Option<ActionStepFailure>,
    focus_restoration: RestorationStatus,
    cursor_restoration: RestorationStatus,
}

impl CommandExecution {
    fn new(command: &NiriCommand) -> Self {
        let focus_restoration = if command
            .restore_focus()
            .is_some_and(|id| Some(id) != command.window_id())
        {
            RestorationStatus::Failed("focus restoration did not run".into())
        } else {
            RestorationStatus::NotRequested
        };
        let cursor_restoration = if command.restore_cursor().is_some() {
            RestorationStatus::Failed("cursor restoration did not run".into())
        } else {
            RestorationStatus::NotRequested
        };
        Self {
            completed_steps: Vec::new(),
            failure: None,
            focus_restoration,
            cursor_restoration,
        }
    }
}

fn run_step<T: ActionTransport>(
    transport: &mut T,
    execution: &mut CommandExecution,
    step: ActionStep,
    action: Action,
    timeout: Option<Duration>,
) -> bool {
    match transport.send_with_timeout(action, timeout) {
        Ok(()) => {
            execution.completed_steps.push(step);
            if step == ActionStep::RestoreFocus {
                execution.focus_restoration = RestorationStatus::Completed;
            }
            true
        }
        Err(error) => {
            let message = error.to_string();
            if step == ActionStep::RestoreFocus {
                execution.focus_restoration = RestorationStatus::Failed(message.clone());
            }
            execution.failure = Some(ActionStepFailure {
                step,
                error: message,
            });
            false
        }
    }
}

fn restore_focus_after_failure<T: ActionTransport>(
    transport: &mut T,
    execution: &mut CommandExecution,
    window_id: u64,
    restore_focus: Option<u64>,
) {
    let Some(id) = restore_focus.filter(|id| *id != window_id) else {
        return;
    };
    if execution
        .completed_steps
        .contains(&ActionStep::RestoreFocus)
        || execution
            .failure
            .as_ref()
            .is_some_and(|failure| failure.step == ActionStep::RestoreFocus)
    {
        return;
    }
    execution.focus_restoration = match transport
        .send_with_timeout(Action::FocusWindow { id }, Some(RESTORE_FOCUS_IO_TIMEOUT))
    {
        Ok(()) => RestorationStatus::Completed,
        Err(error) => RestorationStatus::Failed(error.to_string()),
    };
}

fn restore_cursor_position(
    request_id: Option<u64>,
    position: Option<(f64, f64)>,
    cursor_restore_tx: &Sender<CursorRestoreRequest>,
    status: &mut RestorationStatus,
    wake: &WakeHandle,
) {
    let Some((x, y)) = position else {
        return;
    };
    *status = if cursor_restore_tx
        .send(CursorRestoreRequest { request_id, x, y })
        .is_ok()
    {
        wake.wake();
        RestorationStatus::Queued
    } else {
        RestorationStatus::Failed("cursor restore channel is unavailable".into())
    };
}

/// The ordered actions a command turns into.
///
/// Deciding the whole sequence up front is what lets the failure path --
/// run the compensating focus restore, then stop -- be written once in
/// `execute_command` instead of at every step boundary.
fn navi_niri_action(action: NaviNiriAction) -> Action {
    match action {
        NaviNiriAction::FocusWorkspacePrev => Action::FocusWorkspaceUp {},
        NaviNiriAction::FocusWorkspaceNext => Action::FocusWorkspaceDown {},
        // Previous/next window walk the workspace in reading order: up in the
        // column, then on into the neighbouring column. Plain up/down stops
        // at the column edge, so it does nothing on one-window columns.
        NaviNiriAction::FocusWindowPrev => Action::FocusWindowUpOrColumnLeft {},
        NaviNiriAction::FocusWindowNext => Action::FocusWindowDownOrColumnRight {},
        // Every move action leaves the moved window focused. Niri's workspace
        // move already focuses the target workspace and window with `focus:
        // true`; without it focus stays behind and the window disappears.
        NaviNiriAction::MoveWindowWorkspacePrev => Action::MoveWindowToWorkspaceUp { focus: true },
        NaviNiriAction::MoveWindowWorkspaceNext => {
            Action::MoveWindowToWorkspaceDown { focus: true }
        }
        NaviNiriAction::MoveColumnLeft => Action::MoveColumnLeft {},
        NaviNiriAction::MoveColumnRight => Action::MoveColumnRight {},
        NaviNiriAction::FocusMonitorPrev => Action::FocusMonitorPrevious {},
        NaviNiriAction::FocusMonitorNext => Action::FocusMonitorNext {},
        NaviNiriAction::MoveWindowMonitorPrev => Action::MoveWindowToMonitorPrevious {},
        NaviNiriAction::MoveWindowMonitorNext => Action::MoveWindowToMonitorNext {},
        NaviNiriAction::ToggleOverview => Action::ToggleOverview {},
        NaviNiriAction::CloseWindow => Action::CloseWindow { id: None },
    }
}

fn command_steps(command: &NiriCommand) -> Vec<(ActionStep, Action)> {
    match command {
        NiriCommand::FocusWindow(id) => {
            vec![(ActionStep::FocusWindow, Action::FocusWindow { id: *id })]
        }
        NiriCommand::FocusWorkspace(id) => vec![(
            ActionStep::FocusWorkspace,
            Action::FocusWorkspace {
                reference: WorkspaceReferenceArg::Id(*id),
            },
        )],
        NiriCommand::Navi(action) => vec![(ActionStep::Navi, navi_niri_action(*action))],
        NiriCommand::MoveTiled {
            window_id,
            source_workspace_id,
            workspace_id,
            column,
            join,
            source_joined,
            restore_focus,
            restore_cursor: _,
        } => {
            let window_id = *window_id;
            let mut steps = Vec::with_capacity(7);
            if *source_joined {
                steps.push((
                    ActionStep::DetachJoinedSource,
                    Action::ConsumeOrExpelWindowLeft {
                        id: Some(window_id),
                    },
                ));
            }
            steps.push((
                ActionStep::MoveToTiling,
                Action::MoveWindowToTiling {
                    id: Some(window_id),
                },
            ));
            if source_workspace_id != workspace_id {
                steps.push((
                    ActionStep::MoveToWorkspace,
                    Action::MoveWindowToWorkspace {
                        window_id: Some(window_id),
                        reference: WorkspaceReferenceArg::Id(*workspace_id),
                        focus: false,
                    },
                ));
            }
            steps.push((
                ActionStep::FocusMovedWindow,
                Action::FocusWindow { id: window_id },
            ));
            steps.push((
                ActionStep::MoveColumn,
                Action::MoveColumnToIndex {
                    index: (*column).max(1),
                },
            ));
            if let Some(direction) = join {
                let action = match direction {
                    JoinDirection::Left => Action::ConsumeOrExpelWindowLeft {
                        id: Some(window_id),
                    },
                };
                steps.push((ActionStep::JoinLeft, action));
            }
            if let Some(id) = restore_focus.filter(|id| *id != window_id) {
                steps.push((ActionStep::RestoreFocus, Action::FocusWindow { id }));
            }
            steps
        }
        NiriCommand::MoveFloating {
            window_id,
            source_workspace_id,
            workspace_id,
            x,
            y,
            make_floating,
            restore_focus,
            restore_cursor: _,
        } => {
            let window_id = *window_id;
            let mut steps = Vec::with_capacity(4);
            if *make_floating {
                steps.push((
                    ActionStep::MoveToFloating,
                    Action::MoveWindowToFloating {
                        id: Some(window_id),
                    },
                ));
            }
            if source_workspace_id != workspace_id {
                steps.push((
                    ActionStep::MoveToWorkspace,
                    Action::MoveWindowToWorkspace {
                        window_id: Some(window_id),
                        reference: WorkspaceReferenceArg::Id(*workspace_id),
                        focus: false,
                    },
                ));
            }
            steps.push((
                ActionStep::MoveFloatingWindow,
                Action::MoveFloatingWindow {
                    id: Some(window_id),
                    x: niri_ipc::PositionChange::SetFixed(*x),
                    y: niri_ipc::PositionChange::SetFixed(*y),
                },
            ));
            if let Some(id) = restore_focus.filter(|id| *id != window_id) {
                steps.push((ActionStep::RestoreFocus, Action::FocusWindow { id }));
            }
            steps
        }
        NiriCommand::MoveNewWorkspace {
            window_id,
            holder_workspace_id,
            insert_index,
            source_joined,
            restore_focus,
            restore_cursor: _,
        } => {
            let window_id = *window_id;
            let mut steps = Vec::with_capacity(6);
            if *source_joined {
                steps.push((
                    ActionStep::DetachJoinedSource,
                    Action::ConsumeOrExpelWindowLeft {
                        id: Some(window_id),
                    },
                ));
            }
            steps.push((
                ActionStep::MoveToTiling,
                Action::MoveWindowToTiling {
                    id: Some(window_id),
                },
            ));
            // Niri keeps an empty workspace at the end of each output. Move the
            // window into that holder, focus the moved window so any emptied
            // active source row is no longer active, then reorder twice:
            // Niri's `move_workspace_to_idx` reorders before running
            // `clean_up_workspaces()` (canceling any active switch animation).
            // Pass 1 guarantees cleanup removes an emptied active source row;
            // pass 2 places the holder at the exact post-cleanup index (and is
            // a no-op when no row above the target vanished during pass 1).
            steps.push((
                ActionStep::MoveToWorkspace,
                Action::MoveWindowToWorkspace {
                    window_id: Some(window_id),
                    reference: WorkspaceReferenceArg::Id(*holder_workspace_id),
                    focus: false,
                },
            ));
            steps.push((
                ActionStep::FocusMovedWindow,
                Action::FocusWindow { id: window_id },
            ));
            let target_index = (*insert_index).max(1);
            steps.push((
                ActionStep::MoveWorkspaceToIndex,
                Action::MoveWorkspaceToIndex {
                    index: target_index,
                    reference: Some(WorkspaceReferenceArg::Id(*holder_workspace_id)),
                },
            ));
            steps.push((
                ActionStep::MoveWorkspaceToIndex,
                Action::MoveWorkspaceToIndex {
                    index: target_index,
                    reference: Some(WorkspaceReferenceArg::Id(*holder_workspace_id)),
                },
            ));
            if let Some(id) = restore_focus.filter(|id| *id != window_id) {
                steps.push((ActionStep::RestoreFocus, Action::FocusWindow { id }));
            }
            steps
        }
    }
}

#[cfg(test)]
fn execute_command<T: ActionTransport>(
    command: NiriCommand,
    transport: &mut T,
) -> CommandExecution {
    execute_command_with_deadline(command, None, &mut Instant::now, transport)
}

fn execute_command_with_deadline<T: ActionTransport>(
    command: NiriCommand,
    deadline: Option<Instant>,
    clock: &mut impl FnMut() -> Instant,
    transport: &mut T,
) -> CommandExecution {
    let mut execution = CommandExecution::new(&command);
    let window_id = command.window_id();
    let restore_focus = command.restore_focus();
    for (step, action) in command_steps(&command) {
        let step_timeout = if let Some(limit) = deadline {
            let now = clock();
            if now >= limit {
                execution.failure = Some(ActionStepFailure {
                    step,
                    error: "drop action budget expired".into(),
                });
                if let Some(window_id) = window_id {
                    restore_focus_after_failure(
                        transport,
                        &mut execution,
                        window_id,
                        restore_focus,
                    );
                }
                break;
            }
            Some(limit.saturating_duration_since(now))
        } else {
            None
        };
        if run_step(transport, &mut execution, step, action, step_timeout) {
            continue;
        }
        // A move that stops partway leaves focus wherever it landed, so put
        // it back. restore_focus_after_failure is a no-op when the step that
        // failed was the restore itself.
        if let Some(window_id) = window_id {
            restore_focus_after_failure(transport, &mut execution, window_id, restore_focus);
        }
        break;
    }
    execution
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn previous_and_next_window_continue_into_the_neighbouring_column() {
        assert!(matches!(
            navi_niri_action(NaviNiriAction::FocusWindowPrev),
            Action::FocusWindowUpOrColumnLeft {}
        ));
        assert!(matches!(
            navi_niri_action(NaviNiriAction::FocusWindowNext),
            Action::FocusWindowDownOrColumnRight {}
        ));
    }

    fn single_navi_action(command: NaviNiriAction) -> Action {
        let steps = command_steps(&NiriCommand::Navi(command));
        assert_eq!(steps.len(), 1, "a navi action is one Niri action");
        assert_eq!(steps[0].0, ActionStep::Navi);
        steps[0].1.clone()
    }

    /// Niri's `MoveWindowToWorkspaceUp/Down` only takes the focused window
    /// along when `focus` is true; false leaves focus on the old workspace.
    #[test]
    fn moving_a_window_to_the_previous_workspace_keeps_focus_with_it() {
        assert!(matches!(
            single_navi_action(NaviNiriAction::MoveWindowWorkspacePrev),
            Action::MoveWindowToWorkspaceUp { focus: true }
        ));
    }

    #[test]
    fn moving_a_window_to_the_next_workspace_keeps_focus_with_it() {
        assert!(matches!(
            single_navi_action(NaviNiriAction::MoveWindowWorkspaceNext),
            Action::MoveWindowToWorkspaceDown { focus: true }
        ));
    }

    /// Niri moves the active column and its focused window together, so a
    /// column move needs no follow-up FocusWindow.
    #[test]
    fn moving_a_column_left_keeps_focus_with_the_moved_window() {
        assert!(matches!(
            single_navi_action(NaviNiriAction::MoveColumnLeft),
            Action::MoveColumnLeft {}
        ));
    }

    #[test]
    fn moving_a_column_right_keeps_focus_with_the_moved_window() {
        assert!(matches!(
            single_navi_action(NaviNiriAction::MoveColumnRight),
            Action::MoveColumnRight {}
        ));
    }

    /// Niri's monitor move passes `ActivateWindow::Smart` for the focused
    /// window and focuses the target output, so the window stays focused.
    #[test]
    fn moving_a_window_to_the_previous_monitor_keeps_focus_with_it() {
        assert!(matches!(
            single_navi_action(NaviNiriAction::MoveWindowMonitorPrev),
            Action::MoveWindowToMonitorPrevious {}
        ));
    }

    #[test]
    fn moving_a_window_to_the_next_monitor_keeps_focus_with_it() {
        assert!(matches!(
            single_navi_action(NaviNiriAction::MoveWindowMonitorNext),
            Action::MoveWindowToMonitorNext {}
        ));
    }

    #[test]
    fn health_keeps_last_errors_across_reconnects() {
        let mut health = NiriHealth::default();
        health.apply(NiriHealthUpdate::EventDisconnected("lost stream".into()));
        health.apply(NiriHealthUpdate::ActionFailed("focus failed".into()));
        health.apply(NiriHealthUpdate::EventConnected);

        assert!(health.event_stream_connected);
        assert_eq!(health.last_event_error.as_deref(), Some("lost stream"));
        assert_eq!(health.last_action_error.as_deref(), Some("focus failed"));
    }

    #[test]
    fn an_existing_niri_socket_never_ends_the_session() {
        assert_eq!(
            niri_liveness(false, true, Some(NIRI_GONE_TIMEOUT)),
            NiriLiveness::Alive
        );
        assert_eq!(
            niri_liveness(false, true, Some(NIRI_GONE_TIMEOUT * 6)),
            NiriLiveness::Alive
        );
        assert_eq!(niri_liveness(true, false, None), NiriLiveness::Alive);
    }

    #[test]
    fn a_missing_socket_ends_the_session_only_after_the_timeout() {
        assert_eq!(
            niri_liveness(
                false,
                false,
                Some(NIRI_GONE_TIMEOUT - Duration::from_millis(1))
            ),
            NiriLiveness::Alive
        );
        assert_eq!(
            niri_liveness(false, false, Some(NIRI_GONE_TIMEOUT)),
            NiriLiveness::Gone
        );
        assert_eq!(
            niri_liveness(
                false,
                false,
                Some(NIRI_GONE_TIMEOUT + Duration::from_secs(1))
            ),
            NiriLiveness::Gone
        );
        assert_eq!(niri_liveness(false, false, None), NiriLiveness::Alive);
    }

    #[test]
    fn a_reconnect_resets_the_failure_timer() {
        let started = Instant::now();
        let mut watchdog = NiriWatchdog::default();

        watchdog.observe(false, started);
        assert_eq!(
            watchdog.failing_for(started + Duration::from_secs(5)),
            Some(Duration::from_secs(5))
        );

        watchdog.observe(true, started + Duration::from_secs(6));
        assert_eq!(watchdog.failing_for(started + Duration::from_secs(6)), None);

        watchdog.observe(false, started + Duration::from_secs(7));
        assert_eq!(
            watchdog.failing_for(started + Duration::from_secs(16)),
            Some(Duration::from_secs(9)),
            "the second failure counts from its own start, not from the first"
        );
        assert_eq!(
            watchdog.verdict(false, false, started + Duration::from_secs(16)),
            NiriLiveness::Alive
        );
        assert_eq!(
            watchdog.verdict(false, false, started + Duration::from_secs(17)),
            NiriLiveness::Gone
        );
    }

    /// The decision reads the real filesystem: a fake Niri socket keeps the
    /// daemon alive, and removing it starts the countdown.
    #[test]
    fn a_fake_niri_socket_keeps_the_session_alive_until_it_is_removed() {
        use crate::test_fixtures::SocketTestDir;
        use std::os::unix::net::UnixListener;

        let dir = SocketTestDir::new("wd");
        let path = dir.join("niri.sock");

        let listener = match UnixListener::bind(&path) {
            Ok(listener) => listener,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                return;
            }
            Err(error) => panic!("failed to bind fake Niri socket: {error}"),
        };

        assert_eq!(
            niri_liveness(false, path.exists(), Some(NIRI_GONE_TIMEOUT)),
            NiriLiveness::Alive
        );

        drop(listener);
        std::fs::remove_file(&path).unwrap();

        assert_eq!(
            niri_liveness(
                false,
                path.exists(),
                Some(NIRI_GONE_TIMEOUT - Duration::from_secs(1))
            ),
            NiriLiveness::Alive
        );
        assert_eq!(
            niri_liveness(false, path.exists(), Some(NIRI_GONE_TIMEOUT)),
            NiriLiveness::Gone
        );
    }

    /// Records every action it is handed, and fails the next send once when
    /// `fail_next` is set.
    #[derive(Default)]
    struct FlakyTransport {
        sent: RefCell<Vec<Action>>,
        fail_next: RefCell<bool>,
    }

    impl ActionTransport for FlakyTransport {
        fn send(&mut self, action: Action) -> anyhow::Result<()> {
            self.sent.borrow_mut().push(action);
            if *self.fail_next.borrow() {
                *self.fail_next.borrow_mut() = false;
                anyhow::bail!("transport is down");
            }
            Ok(())
        }
    }

    #[test]
    fn a_failed_step_records_the_failure_and_stops() {
        let mut transport = FlakyTransport::default();
        *transport.fail_next.borrow_mut() = true;
        let execution = execute_command(NiriCommand::FocusWindow(1), &mut transport);
        assert!(execution.failure.is_some());
        assert!(execution.completed_steps.is_empty());
    }

    #[test]
    fn a_successful_step_is_recorded() {
        let mut transport = FlakyTransport::default();
        let execution = execute_command(NiriCommand::FocusWindow(1), &mut transport);
        assert!(execution.failure.is_none());
        assert_eq!(execution.completed_steps, vec![ActionStep::FocusWindow]);
    }

    /// The exact action sequence for a cross-workspace tiled move, in order.
    /// This is the shape the compositor sees; changing it changes behaviour.
    #[test]
    fn a_cross_workspace_tiled_move_runs_its_steps_in_order() {
        let steps = command_steps(&NiriCommand::MoveTiled {
            window_id: 5,
            source_workspace_id: 1,
            workspace_id: 2,
            column: 3,
            join: None,
            source_joined: true,
            restore_focus: Some(9),
            restore_cursor: None,
        });

        let order: Vec<ActionStep> = steps.iter().map(|(step, _)| *step).collect();
        assert_eq!(
            order,
            vec![
                ActionStep::DetachJoinedSource,
                ActionStep::MoveToTiling,
                ActionStep::MoveToWorkspace,
                ActionStep::FocusMovedWindow,
                ActionStep::MoveColumn,
                ActionStep::RestoreFocus,
            ]
        );
    }

    /// A new-workspace insert fills Niri's trailing empty workspace, focuses it
    /// so an emptied active source row becomes eligible for cleanup, and runs
    /// two idempotent reorders so animation-delayed cleanup still lands at the
    /// exact target index.
    #[test]
    fn a_new_workspace_insert_reorders_the_filled_holder() {
        let steps = command_steps(&NiriCommand::MoveNewWorkspace {
            window_id: 5,
            holder_workspace_id: 9,
            insert_index: 2,
            source_joined: false,
            restore_focus: Some(9),
            restore_cursor: None,
        });

        let order: Vec<ActionStep> = steps.iter().map(|(step, _)| *step).collect();
        assert_eq!(
            order,
            vec![
                ActionStep::MoveToTiling,
                ActionStep::MoveToWorkspace,
                ActionStep::FocusMovedWindow,
                ActionStep::MoveWorkspaceToIndex,
                ActionStep::MoveWorkspaceToIndex,
                ActionStep::RestoreFocus,
            ]
        );
        assert!(matches!(
            steps[1].1,
            Action::MoveWindowToWorkspace {
                reference: WorkspaceReferenceArg::Id(9),
                ..
            }
        ));
        assert!(matches!(steps[2].1, Action::FocusWindow { id: 5 }));
        assert!(matches!(
            steps[3].1,
            Action::MoveWorkspaceToIndex {
                index: 2,
                reference: Some(WorkspaceReferenceArg::Id(9)),
            }
        ));
        assert!(matches!(
            steps[4].1,
            Action::MoveWorkspaceToIndex {
                index: 2,
                reference: Some(WorkspaceReferenceArg::Id(9)),
            }
        ));
    }

    /// A move that stays on its own workspace skips the workspace hop, and a
    /// restore target equal to the moved window is not a restore at all.
    #[test]
    fn a_same_workspace_move_skips_the_workspace_step() {
        let steps = command_steps(&NiriCommand::MoveTiled {
            window_id: 5,
            source_workspace_id: 1,
            workspace_id: 1,
            column: 1,
            join: None,
            source_joined: false,
            restore_focus: Some(5),
            restore_cursor: None,
        });

        let order: Vec<ActionStep> = steps.iter().map(|(step, _)| *step).collect();
        assert_eq!(
            order,
            vec![
                ActionStep::MoveToTiling,
                ActionStep::FocusMovedWindow,
                ActionStep::MoveColumn,
            ]
        );
    }

    #[test]
    fn query_socket_reuses_one_connection_and_reconnects_after_drop() {
        use crate::test_fixtures::SocketTestDir;
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = SocketTestDir::new("qr");
        let path = dir.join("niri.sock");
        let listener = match UnixListener::bind(&path) {
            Ok(listener) => listener,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                return;
            }
            Err(error) => panic!("failed to bind fake Niri query socket: {error}"),
        };
        let accepts = Arc::new(AtomicUsize::new(0));
        let server_accepts = Arc::clone(&accepts);
        let server = thread::spawn(move || {
            // Connection 1: serve two refresh_outputs cycles (4 requests), then drop.
            let (stream1, _) = listener.accept().unwrap();
            server_accepts.fetch_add(1, Ordering::SeqCst);
            let mut reader = BufReader::new(stream1.try_clone().unwrap());
            let mut writer = stream1;
            let mut line = String::new();
            for _ in 0..4 {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let reply = if line.contains("Outputs") {
                    r#"{"Ok":{"Outputs":{}}}"#
                } else {
                    r#"{"Ok":{"OverviewState":{"is_open":false}}}"#
                };
                writeln!(writer, "{reply}").unwrap();
                writer.flush().unwrap();
            }
            drop(writer);
            drop(reader);

            // Connection 2: serve one more refresh_outputs cycle (2 requests) after drop.
            let (stream2, _) = listener.accept().unwrap();
            server_accepts.fetch_add(1, Ordering::SeqCst);
            let mut reader = BufReader::new(stream2.try_clone().unwrap());
            let mut writer = stream2;
            for _ in 0..2 {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let reply = if line.contains("Outputs") {
                    r#"{"Ok":{"Outputs":{}}}"#
                } else {
                    r#"{"Ok":{"OverviewState":{"is_open":true}}}"#
                };
                writeln!(writer, "{reply}").unwrap();
                writer.flush().unwrap();
            }
        });

        let mut query = QuerySocket::for_path(path);
        let mut state = NiriState::default();
        refresh_outputs(&mut state, &mut query);
        refresh_outputs(&mut state, &mut query);
        assert_eq!(accepts.load(Ordering::SeqCst), 1);
        assert!(!state.snapshot().overview_open);

        // Connection 1 has closed; the next refresh must transparently reconnect.
        refresh_outputs(&mut state, &mut query);
        assert_eq!(accepts.load(Ordering::SeqCst), 2);
        assert!(state.snapshot().overview_open);

        server.join().unwrap();
    }

    #[test]
    fn expired_action_request_skips_execution_and_reports_failure() {
        use crate::wake::WakePipe;
        use crossbeam_channel::unbounded;

        let (cursor_tx, cursor_rx) = unbounded();
        let (health_tx, _health_rx) = unbounded();
        let (tx_tx, tx_rx) = unbounded();
        let wake = WakePipe::new().unwrap();
        let mut transport = FlakyTransport::default();
        let now = Instant::now();

        handle_action_request(
            NiriRequest {
                request_id: Some(77),
                deadline: Some(now),
                command: NiriCommand::MoveTiled {
                    window_id: 5,
                    source_workspace_id: 1,
                    workspace_id: 2,
                    column: 1,
                    join: None,
                    source_joined: false,
                    restore_focus: Some(9),
                    restore_cursor: Some((12.0, 34.0)),
                },
            },
            now,
            &mut transport,
            &cursor_tx,
            &health_tx,
            &tx_tx,
            &wake.handle(),
        );

        assert!(
            transport.sent.borrow().is_empty(),
            "expired drop must not execute any Niri action"
        );
        assert!(cursor_rx.try_recv().is_err());
        let result = tx_rx.try_recv().expect("expired transaction result");
        assert_eq!(result.request_id, 77);
        assert!(result.completed_steps.is_empty());
        assert_eq!(
            result.failure,
            Some(ActionStepFailure {
                step: ActionStep::FocusWindow,
                error: "drop action expired before execution".into(),
            })
        );
        assert_eq!(result.focus_restoration, RestorationStatus::NotRequested);
        assert_eq!(result.cursor_restoration, RestorationStatus::NotRequested);
    }

    #[test]
    fn cursor_restore_reports_queued_with_request_id() {
        use crate::wake::WakePipe;
        use crossbeam_channel::unbounded;

        let (cursor_tx, cursor_rx) = unbounded();
        let (health_tx, _health_rx) = unbounded();
        let (tx_tx, tx_rx) = unbounded();
        let wake = WakePipe::new().unwrap();
        let mut transport = FlakyTransport::default();
        let now = Instant::now();

        handle_action_request(
            NiriRequest {
                request_id: Some(88),
                deadline: Some(now + Duration::from_secs(5)),
                command: NiriCommand::MoveFloating {
                    window_id: 5,
                    source_workspace_id: 1,
                    workspace_id: 1,
                    x: 10.0,
                    y: 20.0,
                    make_floating: false,
                    restore_focus: None,
                    restore_cursor: Some((320.5, 480.25)),
                },
            },
            now,
            &mut transport,
            &cursor_tx,
            &health_tx,
            &tx_tx,
            &wake.handle(),
        );

        assert_eq!(
            cursor_rx.try_recv().unwrap(),
            CursorRestoreRequest {
                request_id: Some(88),
                x: 320.5,
                y: 480.25,
            }
        );
        let result = tx_rx.try_recv().unwrap();
        assert_eq!(result.cursor_restoration, RestorationStatus::Queued);
    }

    #[test]
    fn action_idempotency_separates_absolute_from_relative_actions() {
        assert!(action_is_idempotent(&Action::FocusWindow { id: 1 }));
        assert!(action_is_idempotent(&Action::FocusWorkspace {
            reference: WorkspaceReferenceArg::Id(1),
        }));
        assert!(action_is_idempotent(&Action::MoveColumnToIndex {
            index: 2
        }));
        assert!(action_is_idempotent(&Action::MoveFloatingWindow {
            id: Some(1),
            x: niri_ipc::PositionChange::SetFixed(10.0),
            y: niri_ipc::PositionChange::SetFixed(20.0),
        }));

        assert!(!action_is_idempotent(&Action::MoveColumnRight {}));
        assert!(!action_is_idempotent(&Action::MoveColumnLeft {}));
        assert!(!action_is_idempotent(&Action::ConsumeOrExpelWindowLeft {
            id: Some(1),
        }));
        assert!(!action_is_idempotent(&Action::FocusWorkspaceUp {}));
        assert!(!action_is_idempotent(&Action::ToggleOverview {}));
        assert!(!action_is_idempotent(&Action::CloseWindow { id: None }));
    }

    #[test]
    fn socket_action_transport_never_retries_rejection_or_lost_relative_reply_and_retries_idempotent_once()
     {
        use crate::test_fixtures::SocketTestDir;
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        // 1. Rejection on an idempotent action must NOT be retried.
        {
            let dir = SocketTestDir::new("act-rej");
            let path = dir.join("niri.sock");
            let listener = UnixListener::bind(&path).expect("bind fake Niri action socket");
            let requests = Arc::new(AtomicUsize::new(0));
            let server_requests = Arc::clone(&requests);
            let server = thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut writer = stream;
                let mut line = String::new();
                // First action succeeds to establish a reused socket.
                reader.read_line(&mut line).unwrap();
                server_requests.fetch_add(1, Ordering::SeqCst);
                writeln!(writer, r#"{{"Ok":"Handled"}}"#).unwrap();
                writer.flush().unwrap();
                // Second action is rejected by Niri.
                line.clear();
                reader.read_line(&mut line).unwrap();
                server_requests.fetch_add(1, Ordering::SeqCst);
                writeln!(writer, r#"{{"Err":"window not found"}}"#).unwrap();
                writer.flush().unwrap();
            });

            let mut transport = SocketActionTransport::for_path(path);
            transport.send(Action::FocusWindow { id: 1 }).unwrap();
            let err = transport
                .send(Action::FocusWindow { id: 999 })
                .expect_err("Niri rejection must return error");
            assert!(err.to_string().contains("window not found"), "{err}");
            server.join().unwrap();
            assert_eq!(
                requests.load(Ordering::SeqCst),
                2,
                "rejection must not retry"
            );
        }

        // 2. Lost reply on MoveColumnRight (non-idempotent) on a reused socket must NOT be retried.
        {
            let dir = SocketTestDir::new("act-rel");
            let path = dir.join("niri.sock");
            let listener = UnixListener::bind(&path).expect("bind fake Niri action socket");
            let accepts = Arc::new(AtomicUsize::new(0));
            let server_accepts = Arc::clone(&accepts);
            let server = thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                server_accepts.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut writer = stream;
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                writeln!(writer, r#"{{"Ok":"Handled"}}"#).unwrap();
                writer.flush().unwrap();
                // Read MoveColumnRight and close without replying.
                line.clear();
                reader.read_line(&mut line).unwrap();
            });

            let mut transport = SocketActionTransport::for_path(path);
            transport.send(Action::FocusWindow { id: 1 }).unwrap();
            let err = transport
                .send(Action::MoveColumnRight {})
                .expect_err("lost reply on relative action must fail without retry");
            assert!(
                err.to_string().contains("uncertain"),
                "expected uncertain outcome error, got: {err}"
            );
            server.join().unwrap();
            assert_eq!(accepts.load(Ordering::SeqCst), 1);
        }

        // 3. Broken reused socket on FocusWindow (idempotent) retries once and succeeds.
        {
            let dir = SocketTestDir::new("act-idem");
            let path = dir.join("niri.sock");
            let listener = UnixListener::bind(&path).expect("bind fake Niri action socket");
            let accepts = Arc::new(AtomicUsize::new(0));
            let server_accepts = Arc::clone(&accepts);
            let server = thread::spawn(move || {
                // Connection 1: handle first request, then drop before second reply.
                let (stream1, _) = listener.accept().unwrap();
                server_accepts.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(stream1.try_clone().unwrap());
                let mut writer = stream1;
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                writeln!(writer, r#"{{"Ok":"Handled"}}"#).unwrap();
                writer.flush().unwrap();
                line.clear();
                let _ = reader.read_line(&mut line);
                drop(writer);
                drop(reader);

                // Connection 2: accept retry and succeed.
                let (stream2, _) = listener.accept().unwrap();
                server_accepts.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(stream2.try_clone().unwrap());
                let mut writer = stream2;
                line.clear();
                reader.read_line(&mut line).unwrap();
                writeln!(writer, r#"{{"Ok":"Handled"}}"#).unwrap();
                writer.flush().unwrap();
            });

            let mut transport = SocketActionTransport::for_path(path);
            transport.send(Action::FocusWindow { id: 1 }).unwrap();
            transport.send(Action::FocusWindow { id: 2 }).unwrap();
            server.join().unwrap();
            assert_eq!(accepts.load(Ordering::SeqCst), 2);
        }
    }

    #[test]
    fn restore_focus_self_is_not_requested_and_restore_failure_records_error() {
        let mut transport = FlakyTransport::default();
        let execution = execute_command(
            NiriCommand::MoveTiled {
                window_id: 5,
                source_workspace_id: 1,
                workspace_id: 2,
                column: 1,
                join: None,
                source_joined: false,
                restore_focus: Some(5),
                restore_cursor: None,
            },
            &mut transport,
        );
        assert!(execution.failure.is_none());
        assert_eq!(execution.focus_restoration, RestorationStatus::NotRequested);

        struct FailRestoreTransport;
        impl ActionTransport for FailRestoreTransport {
            fn send(&mut self, action: Action) -> anyhow::Result<()> {
                if matches!(action, Action::FocusWindow { id: 9 }) {
                    anyhow::bail!("restore target vanished");
                }
                Ok(())
            }
        }
        let mut fail_restore = FailRestoreTransport;
        let execution = execute_command(
            NiriCommand::MoveTiled {
                window_id: 5,
                source_workspace_id: 1,
                workspace_id: 2,
                column: 1,
                join: None,
                source_joined: false,
                restore_focus: Some(9),
                restore_cursor: None,
            },
            &mut fail_restore,
        );
        assert_eq!(
            execution.failure,
            Some(ActionStepFailure {
                step: ActionStep::RestoreFocus,
                error: "restore target vanished".into(),
            })
        );
        assert_eq!(
            execution.focus_restoration,
            RestorationStatus::Failed("restore target vanished".into())
        );
    }

    #[test]
    fn mid_sequence_deadline_stops_remaining_steps_and_skips_cursor_restore() {
        use crate::wake::WakePipe;
        use crossbeam_channel::unbounded;
        use std::cell::Cell;

        let base = Instant::now();
        let deadline = base + Duration::from_millis(100);
        let tick = Cell::new(0u32);
        let mut clock = || {
            let step = tick.get();
            tick.set(step + 1);
            match step {
                0 => base,                                // pre-check
                1 => base + Duration::from_millis(10),    // step 1 allowed
                _ => deadline + Duration::from_millis(5), // step 2 expired
            }
        };

        let mut transport = FlakyTransport::default();
        let (cursor_tx, cursor_rx) = unbounded();
        let (health_tx, _health_rx) = unbounded();
        let (tx_tx, tx_rx) = unbounded();
        let wake = WakePipe::new().unwrap();

        handle_action_request_with_clock(
            NiriRequest {
                request_id: Some(91),
                deadline: Some(deadline),
                command: NiriCommand::MoveTiled {
                    window_id: 5,
                    source_workspace_id: 1,
                    workspace_id: 2,
                    column: 1,
                    join: None,
                    source_joined: false,
                    restore_focus: Some(9),
                    restore_cursor: Some((10.0, 20.0)),
                },
            },
            &mut clock,
            &mut transport,
            &cursor_tx,
            &health_tx,
            &tx_tx,
            &wake.handle(),
        );

        let result = tx_rx.try_recv().expect("transaction result");
        assert_eq!(result.completed_steps, vec![ActionStep::MoveToTiling]);
        assert_eq!(
            result.failure,
            Some(ActionStepFailure {
                step: ActionStep::MoveToWorkspace,
                error: "drop action budget expired".into(),
            })
        );
        assert_eq!(result.focus_restoration, RestorationStatus::Completed);
        assert!(
            cursor_rx.try_recv().is_err(),
            "expired drop must not warp cursor"
        );
        assert!(matches!(
            result.cursor_restoration,
            RestorationStatus::Failed(_)
        ));
    }

    #[test]
    fn socket_action_and_query_transports_time_out_on_stalled_niri() {
        use crate::test_fixtures::SocketTestDir;
        use std::os::unix::net::UnixListener;

        let dir = SocketTestDir::new("niri-to");
        let path = dir.join("niri.sock");
        let listener = UnixListener::bind(&path).expect("bind silent fake Niri socket");
        let server = thread::spawn(move || {
            let mut held = Vec::new();
            for _ in 0..2 {
                if let Ok((stream, _)) = listener.accept() {
                    held.push(stream);
                }
            }
            thread::sleep(Duration::from_millis(250));
            drop(held);
        });

        let timeout = Duration::from_millis(40);
        let started = Instant::now();
        let mut transport = SocketActionTransport::for_path_with_timeout(path.clone(), timeout);
        assert!(transport.send(Action::FocusWindow { id: 1 }).is_err());
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "action transport must time out promptly"
        );

        let started = Instant::now();
        let mut query = QuerySocket::for_path_with_timeout(path, timeout);
        assert!(query.send(Request::Outputs).is_err());
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "query socket must time out promptly"
        );

        server.join().unwrap();
    }

    /// Faithfully mirrors Niri's `Monitor` workspace cleanup, animation deferral,
    /// and `move_workspace_to_idx` ordering (`niri/src/layout/monitor.rs`) across
    /// active/inactive source rows, named/unnamed rows, animations on/off, and
    /// every insertion slot.
    #[test]
    fn move_new_workspace_lands_at_planned_index_under_niri_monitor_semantics() {
        use crate::drop_plan::{DropPolicy, DropRequest, DropTarget, plan_drop};
        use crate::model::{OutputModel, WindowModel, WorkspaceModel};
        use std::collections::BTreeMap;

        #[derive(Clone)]
        struct SimWs {
            id: u64,
            name: Option<String>,
            windows: Vec<u64>,
        }

        struct SimMonitor {
            workspaces: Vec<SimWs>,
            active_idx: usize,
            workspace_switch_animating: bool,
            animations_enabled: bool,
            next_ws_id: u64,
        }

        impl SimMonitor {
            fn clean_up_workspaces(&mut self) {
                assert!(!self.workspace_switch_animating);
                for idx in (0..self.workspaces.len() - 1).rev() {
                    if self.active_idx == idx {
                        continue;
                    }
                    if self.workspaces[idx].windows.is_empty()
                        && self.workspaces[idx].name.is_none()
                    {
                        self.workspaces.remove(idx);
                        if self.active_idx > idx {
                            self.active_idx -= 1;
                        }
                    }
                }
            }

            fn apply(&mut self, action: &Action) {
                match action {
                    Action::MoveWindowToWorkspace {
                        window_id: Some(win),
                        reference: WorkspaceReferenceArg::Id(target_id),
                        focus,
                    } => {
                        let src_idx = self
                            .workspaces
                            .iter()
                            .position(|ws| ws.windows.contains(win))
                            .unwrap();
                        let dst_idx = self
                            .workspaces
                            .iter()
                            .position(|ws| ws.id == *target_id)
                            .unwrap();
                        self.workspaces[src_idx].windows.retain(|id| id != win);
                        self.workspaces[dst_idx].windows.push(*win);
                        if dst_idx == self.workspaces.len() - 1 {
                            let id = self.next_ws_id;
                            self.next_ws_id += 1;
                            self.workspaces.push(SimWs {
                                id,
                                name: None,
                                windows: Vec::new(),
                            });
                        }
                        if *focus && self.active_idx != dst_idx {
                            self.active_idx = dst_idx;
                            if self.animations_enabled {
                                self.workspace_switch_animating = true;
                            }
                        }
                        if !self.workspace_switch_animating {
                            self.clean_up_workspaces();
                        }
                    }
                    Action::FocusWindow { id: win } => {
                        let dst_idx = self
                            .workspaces
                            .iter()
                            .position(|ws| ws.windows.contains(win))
                            .unwrap();
                        if self.active_idx != dst_idx {
                            self.active_idx = dst_idx;
                            if self.animations_enabled {
                                self.workspace_switch_animating = true;
                            } else {
                                self.clean_up_workspaces();
                            }
                        }
                    }
                    Action::MoveWorkspaceToIndex {
                        index,
                        reference: Some(WorkspaceReferenceArg::Id(target_id)),
                    } => {
                        let old_idx = self
                            .workspaces
                            .iter()
                            .position(|ws| ws.id == *target_id)
                            .unwrap();
                        let new_idx = index.saturating_sub(1).clamp(0, self.workspaces.len() - 1);
                        if old_idx == new_idx {
                            return;
                        }
                        let ws = self.workspaces.remove(old_idx);
                        self.workspaces.insert(new_idx, ws);
                        if self.active_idx == old_idx {
                            self.active_idx = new_idx;
                        } else if new_idx <= self.active_idx && old_idx > self.active_idx {
                            self.active_idx += 1;
                        } else if new_idx >= self.active_idx && old_idx < self.active_idx {
                            self.active_idx = self.active_idx.saturating_sub(1);
                        }
                        self.workspace_switch_animating = false;
                        self.clean_up_workspaces();
                    }
                    _ => {}
                }
            }

            fn snapshot(&self, generation: u64) -> Snapshot {
                let workspaces = self
                    .workspaces
                    .iter()
                    .enumerate()
                    .map(|(i, ws)| WorkspaceModel {
                        id: ws.id,
                        index: (i + 1) as u8,
                        name: ws.name.clone(),
                        active: i == self.active_idx,
                        focused: i == self.active_idx,
                        urgent: false,
                        active_window: ws.windows.first().copied(),
                        columns: ws
                            .windows
                            .iter()
                            .enumerate()
                            .map(|(c, &id)| {
                                (
                                    c + 1,
                                    BTreeMap::from([(
                                        1,
                                        WindowModel {
                                            id,
                                            workspace_id: ws.id,
                                            app_id: "app".into(),
                                            title: String::new(),
                                            focused: i == self.active_idx && c == 0,
                                            urgent: false,
                                            floating: false,
                                            column: Some(c + 1),
                                            tile_width: 400.0,
                                            tile_height: 300.0,
                                            x: None,
                                            y: None,
                                        },
                                    )]),
                                )
                            })
                            .collect(),
                        floating: Vec::new(),
                    })
                    .collect();
                Snapshot {
                    outputs: BTreeMap::from([(
                        "DP-1".into(),
                        OutputModel {
                            name: "DP-1".into(),
                            x: 0,
                            y: 0,
                            width: 1920,
                            height: 1080,
                            workspaces,
                        },
                    )]),
                    focused_window: self.workspaces[self.active_idx].windows.first().copied(),
                    overview_open: false,
                    generation,
                    content_revision: 0,
                }
            }
        }

        for animations_enabled in [false, true] {
            for active_idx in [0usize, 1, 2] {
                for source_named in [false, true] {
                    for extra_window_on_source in [false, true] {
                        for requested_index in 1..=5usize {
                            let mut source_windows = vec![11];
                            if extra_window_on_source {
                                source_windows.push(12);
                            }
                            let mut monitor = SimMonitor {
                                workspaces: vec![
                                    SimWs {
                                        id: 1,
                                        name: source_named.then(|| "main".into()),
                                        windows: source_windows,
                                    },
                                    SimWs {
                                        id: 2,
                                        name: None,
                                        windows: vec![21, 22],
                                    },
                                    SimWs {
                                        id: 3,
                                        name: None,
                                        windows: vec![31],
                                    },
                                    SimWs {
                                        id: 4,
                                        name: None,
                                        windows: Vec::new(),
                                    },
                                ],
                                active_idx,
                                workspace_switch_animating: false,
                                animations_enabled,
                                next_ws_id: 5,
                            };

                            let before = monitor.snapshot(1);
                            let plan = plan_drop(
                                &before,
                                DropRequest {
                                    source_window_id: 11,
                                    target: DropTarget::WorkspaceInsert {
                                        output: "DP-1".into(),
                                        index: requested_index,
                                    },
                                    policy: DropPolicy {
                                        allow_column_join: false,
                                        empty_drop_floats: false,
                                        floating_drop_tiles: true,
                                        focus_after_drop: true,
                                    },
                                    preserved_focus: None,
                                    restore_cursor: None,
                                },
                            )
                            .unwrap();

                            let cmd = plan.clone().into_command();
                            for (_, action) in command_steps(&cmd) {
                                monitor.apply(&action);
                            }
                            // Also simulate animation finishing afterwards, if still animating.
                            if monitor.workspace_switch_animating {
                                monitor.workspace_switch_animating = false;
                                monitor.clean_up_workspaces();
                            }

                            let after = monitor.snapshot(2);
                            assert!(
                                plan.postcondition_matches(&after),
                                "mismatch for anim={animations_enabled} active={active_idx} \
                                 named={source_named} extra={extra_window_on_source} \
                                 req={requested_index}: plan={:?}, after_ws={:?}",
                                plan.confirmation,
                                monitor
                                    .workspaces
                                    .iter()
                                    .map(|ws| (ws.id, &ws.windows))
                                    .collect::<Vec<_>>()
                            );
                        }
                    }
                }
            }
        }
    }

    /// Subscribers order frames by `(epoch, generation, content_revision)`, so
    /// an urgency change that moves neither counter is dropped as a repeat.
    #[test]
    fn urgency_changes_advance_the_content_revision_only() {
        use crate::test_fixtures::SocketTestDir;

        let dir = SocketTestDir::new("urg");
        let mut query = QuerySocket::for_path(dir.join("absent.sock"));
        let mut state = NiriState::default();
        for event in seed_events() {
            apply_event(&mut state, event, &mut query);
        }

        for event in [
            Event::WindowUrgencyChanged {
                id: 10,
                urgent: true,
            },
            Event::WorkspaceUrgencyChanged {
                id: 1,
                urgent: true,
            },
            Event::WorkspaceUrgencyChanged {
                id: 1,
                urgent: false,
            },
            Event::WindowUrgencyChanged {
                id: 10,
                urgent: false,
            },
        ] {
            let before = state.snapshot();
            assert!(apply_event(&mut state, event.clone(), &mut query));
            let after = state.snapshot();
            assert_eq!(after.generation, before.generation, "{event:?}");
            assert_eq!(
                after.content_revision,
                before.content_revision + 1,
                "{event:?} must reach subscribers"
            );
            // Repeating the same state is not a change.
            assert!(!apply_event(&mut state, event, &mut query));
            assert_eq!(state.snapshot().content_revision, after.content_revision);
        }
    }

    fn seed_events() -> [Event; 2] {
        let workspace = serde_json::json!({
            "id": 1, "idx": 1, "name": null, "output": "DP-1", "is_urgent": false,
            "is_active": true, "is_focused": true, "active_window_id": 10
        });
        let window = serde_json::json!({
            "id": 10, "title": "t", "app_id": "a", "pid": 1, "workspace_id": 1,
            "is_focused": true, "is_floating": false, "is_urgent": false,
            "layout": {
                "pos_in_scrolling_layout": [1, 1], "tile_size": [800.0, 600.0],
                "window_size": [800, 600], "tile_pos_in_workspace_view": null,
                "window_offset_in_tile": [0.0, 0.0]
            },
            "focus_timestamp": null
        });
        [
            Event::WorkspacesChanged {
                workspaces: vec![serde_json::from_value(workspace).unwrap()],
            },
            Event::WindowsChanged {
                windows: vec![serde_json::from_value(window).unwrap()],
            },
        ]
    }

    /// Niri replays its state on connect as workspaces first, then windows.
    /// Publishing between the two shows every workspace empty.
    #[test]
    fn a_new_event_stream_never_publishes_workspaces_without_their_windows() {
        use crate::test_fixtures::SocketTestDir;
        use std::os::unix::net::UnixListener;

        let dir = SocketTestDir::new("seed");
        let path = dir.join("niri.sock");
        let listener = match UnixListener::bind(&path) {
            Ok(listener) => listener,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
            Err(error) => panic!("failed to bind fake Niri socket: {error}"),
        };
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            for event in seed_events() {
                writeln!(stream, "{}", serde_json::to_string(&event).unwrap()).unwrap();
            }
        });

        let mut state = NiriState::default();
        state.replace_outputs(
            serde_json::from_value(serde_json::json!({ "DP-1": {
                "name": "DP-1", "make": "", "model": "", "serial": null,
                "physical_size": null, "modes": [], "current_mode": null,
                "is_custom_mode": false, "vrr_supported": false, "vrr_enabled": false,
                "logical": {
                    "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.0,
                    "transform": "Normal"
                }
            }}))
            .unwrap(),
        );
        let mut query = QuerySocket::for_path(dir.join("absent.sock"));
        let (snapshot_tx, snapshot_rx) = crossbeam_channel::unbounded();
        let (health_tx, _health_rx) = crossbeam_channel::unbounded();
        let wake = crate::wake::WakePipe::new().unwrap();
        pump_event_stream(
            Socket::connect_to(&path).unwrap(),
            &mut state,
            &mut query,
            &snapshot_tx,
            &health_tx,
            &wake.handle(),
        );
        server.join().unwrap();

        let windows: Vec<usize> = snapshot_rx
            .try_iter()
            .map(|update| {
                update.snapshot.outputs["DP-1"].workspaces[0]
                    .windows()
                    .count()
            })
            .collect();
        assert_eq!(windows, vec![1], "one complete first frame");
    }
}
