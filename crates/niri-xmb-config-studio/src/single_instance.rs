//! Single running `niri-xmb-config-studio` with unsaved-edit preservation and
//! takeover.
//!
//! A new studio launch coordinates through Linux-local runtime files:
//!
//! * An exclusive [`flock`](libc::flock) on
//!   `$XDG_RUNTIME_DIR/niri-xmb-config-studio.lock` (fallback: temp dir)
//!   serializes starters. The kernel releases the lock when the holder dies,
//!   so a stale lock cannot survive a crash.
//! * The holder writes `<pid> <starttime>` into the lock file (`starttime` is
//!   `/proc/<pid>/stat` field 22, disambiguating PID reuse) and serves a
//!   private Unix domain probe socket beside it.
//! * A starter that finds the lock held verifies the owner is really a studio
//!   process via `/proc/<pid>/cmdline` plus the `starttime` match, then probes
//!   the owner:
//!   - If the owner is responsive and has unsaved edits (config, theme, or
//!     FlyDigi), the starter asks Niri to focus that window and exits without
//!     terminating it. If the window is occluded on an inactive workspace and
//!     paused waiting for Wayland frame callbacks, focusing it first lets its
//!     UI thread tick and confirm it is alive before deciding.
//!   - If the owner has no unsaved edits, or does not answer (hung UI thread,
//!     stopped process, or pre-probe legacy instance), the starter asks it to
//!     exit with `SIGTERM` (escalating to `SIGKILL` after re-verifying
//!     identity) and takes over.
//!
//! Anything that does not look like a studio process is never probed or
//! signalled. Normal window close drops the guard, closing the probe server
//! and releasing the flock.

use anyhow::{Context, Result};
use eframe::egui;
use rustix::event::{PollFd, PollFlags, poll};
use serde_json::Value;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const LOCK_NAME: &str = "niri-xmb-config-studio.lock";
const PROCESS_NAME: &str = "niri-xmb-config-studio";
const TAKEOVER_GRACE: Duration = Duration::from_secs(5);
const KILL_WAIT: Duration = Duration::from_secs(2);
const MAX_TAKEOVER_ROUNDS: usize = 4;
/// How long the probe server waits for a visible UI thread to tick before
/// asking the starter to focus the window (in case Wayland paused frame
/// callbacks on an inactive workspace).
const UI_QUICK_PROBE_WAIT: Duration = Duration::from_millis(200);
/// How long the probe server waits for a UI tick after the starter focuses the
/// window before treating the UI thread as hung.
const UI_CONFIRM_PROBE_WAIT: Duration = Duration::from_millis(1500);
/// Client I/O timeout for the initial probe round-trip.
const PROBE_CLIENT_TIMEOUT: Duration = Duration::from_millis(750);
/// Client I/O timeout when waiting for a focused occluded window to tick.
const PROBE_CONFIRM_TIMEOUT: Duration = Duration::from_millis(2000);
const NIRI_IPC_TIMEOUT: Duration = Duration::from_secs(1);

fn current_euid() -> u32 {
    unsafe { libc::geteuid() }
}

fn proc_uid(pid: u32) -> Option<u32> {
    std::fs::metadata(format!("/proc/{pid}"))
        .ok()
        .map(|meta| meta.uid())
}

/// Absolute lock path for this user session.
pub fn studio_lock_path() -> PathBuf {
    if let Some(dir) = niri_xmb::paths::runtime_dir() {
        return dir.join(LOCK_NAME);
    }
    std::env::temp_dir().join(format!("niri-xmb-config-studio-{}.lock", current_euid()))
}

fn probe_socket_path(lock_path: &Path) -> PathBuf {
    lock_path.with_extension("sock")
}

/// Parse `<pid> <starttime>` written by the lock holder.
pub fn parse_lock_identity(text: &str) -> Option<(u32, u64)> {
    let mut parts = text.split_whitespace();
    let pid: u32 = parts.next()?.parse().ok()?;
    let starttime: u64 = parts.next()?.parse().ok()?;
    if pid == 0 {
        return None;
    }
    Some((pid, starttime))
}

/// Linux process start time (`/proc/<pid>/stat` field 22), used to tell a
/// live owner apart from a recycled PID.
pub fn proc_starttime(pid: u32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let end = text.rfind(')')?;
    let after = &text[end + 1..];
    let fields: Vec<&str> = after.split_whitespace().collect();
    // After `pid (comm)` the next field is state (original field 3), so
    // original field 22 lands at index 19.
    fields.get(19)?.parse().ok()
}

/// Raw `/proc/<pid>/cmdline` with NULs replaced, for identity checks.
pub fn proc_cmdline(pid: u32) -> Option<String> {
    let bytes = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some(
        bytes
            .split(|byte| *byte == 0)
            .filter(|part| !part.is_empty())
            .map(String::from_utf8_lossy)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn proc_executable_name(pid: u32) -> Option<String> {
    std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()?
        .file_name()?
        .to_str()
        .map(str::to_owned)
}

fn is_self(pid: u32) -> bool {
    pid == std::process::id()
}

/// Whether `pid` currently looks like a running studio process owned by the
/// current user.
///
/// When `expected_starttime` is known the `/proc` start time must match, so a
/// recycled PID is treated as unrelated. The current process is never its own
/// predecessor.
pub fn is_studio_process(pid: u32, expected_starttime: Option<u64>) -> bool {
    if is_self(pid) {
        return false;
    }
    if proc_uid(pid) != Some(current_euid()) {
        return false;
    }
    let cmdline = match proc_cmdline(pid) {
        Some(cmdline) => cmdline,
        None => return false,
    };
    // Inspect argv[0] (and the kernel's resolved executable) rather than the
    // whole command line. A shell running `... niri-xmb-config-studio ...`
    // must never be mistaken for the studio itself.
    let argv0_name = cmdline
        .split_whitespace()
        .next()
        .and_then(|arg| Path::new(arg).file_name())
        .and_then(|name| name.to_str());
    let executable = proc_executable_name(pid);
    let executable_name = executable
        .as_deref()
        .map(|name| name.strip_suffix(" (deleted)").unwrap_or(name));
    if argv0_name != Some(PROCESS_NAME) && executable_name != Some(PROCESS_NAME) {
        return false;
    }
    match expected_starttime {
        Some(expected) => proc_starttime(pid).is_some_and(|actual| actual == expected),
        None => true,
    }
}

/// Whether the recorded owner is still the same live process.
pub fn is_owner_alive(pid: u32, starttime: u64) -> bool {
    proc_starttime(pid).is_some_and(|actual| actual == starttime)
}

/// Whether a starter may signal this owner during takeover.
///
/// True only for a live studio process owned by the current user that is not
/// ourselves. Stale PIDs, recycled PIDs, and unrelated processes are never
/// signalled.
pub fn should_terminate_owner(pid: u32, starttime: u64) -> bool {
    is_owner_alive(pid, starttime) && is_studio_process(pid, Some(starttime))
}

fn try_lock_nb(file: &File) -> Result<bool> {
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result == 0 {
        return Ok(true);
    }
    let errno = unsafe { *libc::__errno_location() };
    if errno == libc::EWOULDBLOCK {
        return Ok(false);
    }
    anyhow::bail!("flock on studio lock failed: errno {errno}");
}

fn read_identity_file(path: &Path) -> Option<(u32, u64)> {
    let text = std::fs::read_to_string(path).ok()?;
    parse_lock_identity(&text)
}

fn write_identity(file: &mut File) -> Result<()> {
    let pid = std::process::id();
    let starttime = proc_starttime(pid).context("cannot read own starttime")?;
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    writeln!(file, "{pid} {starttime}")?;
    file.flush()?;
    Ok(())
}

fn terminate_owner(pid: u32) {
    // Best effort: the wait loop below decides success by lock acquisition.
    unsafe {
        libc::kill(pid as i32, libc::SIGTERM);
    }
}

fn kill_owner(pid: u32) {
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

/// Whether `pid` already has `lock_path` open, meaning it participates in the
/// flock takeover protocol rather than being a pre-lock legacy process.
fn process_holds_lock_file_open(pid: u32, lock_path: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    entries
        .filter_map(|entry| entry.ok())
        .any(|entry| std::fs::read_link(entry.path()).ok().as_deref() == Some(lock_path))
}

/// Find pre-lock studio processes owned by the current user that started before
/// this process and do not participate in the lock file protocol.
fn legacy_studio_processes(lock_path: &Path) -> Vec<(u32, u64)> {
    let own_starttime = proc_starttime(std::process::id());
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| is_studio_process(*pid, None))
        .filter(|pid| !process_holds_lock_file_open(*pid, lock_path))
        .filter_map(|pid| proc_starttime(pid).map(|starttime| (pid, starttime)))
        .filter(|(_, starttime)| own_starttime.is_none_or(|own| *starttime < own))
        .collect()
}

/// Terminate compatible pre-lock studio instances after we hold the flock.
fn terminate_legacy_studio_processes(lock_path: &Path) {
    let targets = legacy_studio_processes(lock_path);
    if targets.is_empty() {
        return;
    }
    for (pid, starttime) in &targets {
        if should_terminate_owner(*pid, *starttime) {
            terminate_owner(*pid);
        }
    }

    let started = Instant::now();
    while started.elapsed() < TAKEOVER_GRACE {
        if targets
            .iter()
            .all(|(pid, starttime)| !is_owner_alive(*pid, *starttime))
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    for (pid, starttime) in targets {
        if should_terminate_owner(pid, starttime) {
            kill_owner(pid);
        }
    }
}

/// Shared UI liveness and unsaved-edit status reported by `StudioApp::update`
/// and read by the single-instance probe server.
#[derive(Clone, Default)]
pub struct InstanceStatusHandle {
    inner: Arc<InstanceStatusInner>,
}

#[derive(Default)]
struct InstanceStatusInner {
    dirty: AtomicBool,
    ui_frame: Mutex<u64>,
    ui_tick: Condvar,
    repaint_ctx: Mutex<Option<egui::Context>>,
}

impl InstanceStatusHandle {
    /// Record the current unsaved-edit state and notify any waiting probe that
    /// the UI thread completed a frame.
    pub fn report_frame(&self, dirty: bool, ctx: &egui::Context) {
        self.inner.dirty.store(dirty, Ordering::Release);
        if let Ok(mut guard) = self.inner.repaint_ctx.lock()
            && guard.is_none()
        {
            *guard = Some(ctx.clone());
        }
        self.advance_frame();
    }

    fn advance_frame(&self) {
        let mut frame = self
            .inner
            .ui_frame
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *frame = frame.wrapping_add(1);
        self.inner.ui_tick.notify_all();
    }

    fn is_dirty(&self) -> bool {
        self.inner.dirty.load(Ordering::Acquire)
    }

    fn frame_seq(&self) -> u64 {
        *self
            .inner
            .ui_frame
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn request_repaint(&self) {
        if let Ok(guard) = self.inner.repaint_ctx.lock()
            && let Some(ctx) = guard.as_ref()
        {
            ctx.request_repaint();
        }
    }

    fn wait_for_tick_since(&self, before: u64, timeout: Duration, stop: &AtomicBool) -> bool {
        let deadline = Instant::now() + timeout;
        let mut frame = self
            .inner
            .ui_frame
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while *frame == before {
            if stop.load(Ordering::Acquire) {
                return false;
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            let (guard, result) = self
                .inner
                .ui_tick
                .wait_timeout(frame, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            frame = guard;
            if *frame != before {
                return true;
            }
            if result.timed_out() || stop.load(Ordering::Acquire) {
                return false;
            }
        }
        true
    }

    fn wake_waiters(&self) {
        self.inner.ui_tick.notify_all();
    }
}

struct ProbeServer {
    socket_path: PathBuf,
    socket_identity: (u64, u64),
    stop: Arc<AtomicBool>,
    status: InstanceStatusHandle,
    stop_tx: Option<UnixStream>,
    thread: Option<JoinHandle<()>>,
}

impl ProbeServer {
    fn start(
        socket_path: PathBuf,
        status: InstanceStatusHandle,
        quick_wait: Duration,
        confirm_wait: Duration,
    ) -> Option<Self> {
        let _ = std::fs::remove_file(&socket_path);
        let listener = UnixListener::bind(&socket_path).ok()?;
        let _ = std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600));
        let meta = std::fs::symlink_metadata(&socket_path).ok()?;
        let socket_identity = (meta.dev(), meta.ino());
        if listener.set_nonblocking(true).is_err() {
            let _ = std::fs::remove_file(&socket_path);
            return None;
        }
        let (stop_rx, stop_tx) = UnixStream::pair().ok()?;
        let _ = stop_rx.set_nonblocking(true);
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_status = status.clone();
        let thread = thread::Builder::new()
            .name("niri-xmb-studio-probe".into())
            .spawn(move || {
                probe_server_loop(
                    listener,
                    stop_rx,
                    thread_stop,
                    thread_status,
                    quick_wait,
                    confirm_wait,
                )
            })
            .ok()?;
        Some(Self {
            socket_path,
            socket_identity,
            stop,
            status,
            stop_tx: Some(stop_tx),
            thread: Some(thread),
        })
    }
}

impl Drop for ProbeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.status.wake_waiters();
        if let Some(mut tx) = self.stop_tx.take() {
            let _ = tx.write_all(&[1]);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        let (dev, ino) = self.socket_identity;
        if std::fs::symlink_metadata(&self.socket_path).is_ok_and(|meta| {
            meta.file_type().is_socket() && meta.dev() == dev && meta.ino() == ino
        }) {
            let _ = std::fs::remove_file(&self.socket_path);
        }
    }
}

fn probe_server_loop(
    listener: UnixListener,
    stop_rx: UnixStream,
    stop: Arc<AtomicBool>,
    status: InstanceStatusHandle,
    quick_wait: Duration,
    confirm_wait: Duration,
) {
    while !stop.load(Ordering::Acquire) {
        let listener_fd = listener.as_fd();
        let stop_fd = stop_rx.as_fd();
        let mut fds = [
            PollFd::new(&listener_fd, PollFlags::IN),
            PollFd::new(&stop_fd, PollFlags::IN),
        ];
        if poll(&mut fds, None).is_err() {
            continue;
        }
        if stop.load(Ordering::Acquire)
            || fds[1]
                .revents()
                .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR)
        {
            break;
        }
        if fds[0].revents().contains(PollFlags::IN) {
            loop {
                match listener.accept() {
                    Ok((stream, _)) => {
                        handle_probe_client(stream, &status, &stop, quick_wait, confirm_wait);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
        }
    }
}

fn handle_probe_client(
    mut stream: UnixStream,
    status: &InstanceStatusHandle,
    stop: &AtomicBool,
    quick_wait: Duration,
    confirm_wait: Duration,
) {
    let _ = stream.set_read_timeout(Some(PROBE_CONFIRM_TIMEOUT));
    let _ = stream.set_write_timeout(Some(PROBE_CLIENT_TIMEOUT));
    let Ok(read_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() || line.trim() != "probe" {
        return;
    }
    if !status.is_dirty() {
        let _ = stream.write_all(b"clean\n");
        let _ = stream.flush();
        return;
    }

    let before = status.frame_seq();
    status.request_repaint();
    if status.wait_for_tick_since(before, quick_wait, stop) {
        let reply = if status.is_dirty() {
            b"dirty alive\n".as_slice()
        } else {
            b"clean\n".as_slice()
        };
        let _ = stream.write_all(reply);
        let _ = stream.flush();
        return;
    }
    if stop.load(Ordering::Acquire) {
        return;
    }

    // No frame ticked yet: the window may be occluded on an inactive Wayland
    // workspace (frame callbacks paused) or genuinely hung. Ask the starter to
    // focus it and confirm once more.
    if stream.write_all(b"dirty wait\n").is_err() || stream.flush().is_err() {
        return;
    }
    line.clear();
    if reader.read_line(&mut line).is_err() || line.trim() != "confirm" {
        return;
    }
    status.request_repaint();
    let reply = if status.wait_for_tick_since(before, confirm_wait, stop) {
        if status.is_dirty() {
            b"dirty alive\n".as_slice()
        } else {
            b"clean\n".as_slice()
        }
    } else {
        b"hung\n".as_slice()
    };
    let _ = stream.write_all(reply);
    let _ = stream.flush();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProbeDecision {
    KeepExisting,
    Takeover,
}

fn probe_existing_owner<G>(
    socket_path: &Path,
    pid: u32,
    client_timeout: Duration,
    confirm_timeout: Duration,
    focus_owner: &G,
) -> ProbeDecision
where
    G: Fn(u32) -> bool,
{
    let owned_socket = std::fs::symlink_metadata(socket_path)
        .ok()
        .is_some_and(|meta| meta.file_type().is_socket() && meta.uid() == current_euid());
    if !owned_socket {
        return ProbeDecision::Takeover;
    }
    let Ok(mut stream) = UnixStream::connect(socket_path) else {
        return ProbeDecision::Takeover;
    };
    let _ = stream.set_read_timeout(Some(client_timeout));
    let _ = stream.set_write_timeout(Some(client_timeout));
    if stream.write_all(b"probe\n").is_err() || stream.flush().is_err() {
        return ProbeDecision::Takeover;
    }
    let Ok(read_stream) = stream.try_clone() else {
        return ProbeDecision::Takeover;
    };
    let mut reader = BufReader::new(read_stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return ProbeDecision::Takeover;
    }
    match line.trim() {
        "dirty alive" => {
            let _ = focus_owner(pid);
            ProbeDecision::KeepExisting
        }
        "dirty wait" => {
            // Focus first so an occluded window on another workspace wakes up
            // and receives Wayland frame callbacks.
            let _ = focus_owner(pid);
            let _ = stream.set_read_timeout(Some(confirm_timeout));
            if stream.write_all(b"confirm\n").is_err() || stream.flush().is_err() {
                return ProbeDecision::Takeover;
            }
            line.clear();
            if reader.read_line(&mut line).is_err() {
                return ProbeDecision::Takeover;
            }
            if line.trim() == "dirty alive" {
                ProbeDecision::KeepExisting
            } else {
                ProbeDecision::Takeover
            }
        }
        _ => ProbeDecision::Takeover,
    }
}

/// Ask Niri over `$NIRI_SOCKET` to focus the running studio window owned by
/// `pid`. Returns true when Niri accepted the `FocusWindow` action.
fn focus_studio_window_in_niri(pid: u32) -> bool {
    let Some(socket) = std::env::var_os("NIRI_SOCKET").filter(|s| !s.is_empty()) else {
        return false;
    };
    focus_studio_window_at(Path::new(&socket), pid)
}

fn niri_ipc_request(socket_path: &Path, payload: &str) -> Option<Value> {
    let mut stream = UnixStream::connect(socket_path).ok()?;
    let _ = stream.set_read_timeout(Some(NIRI_IPC_TIMEOUT));
    let _ = stream.set_write_timeout(Some(NIRI_IPC_TIMEOUT));
    stream.write_all(payload.as_bytes()).ok()?;
    stream.write_all(b"\n").ok()?;
    stream.flush().ok()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

fn pick_studio_window_id(windows: &[Value], pid: u32) -> Option<u64> {
    let target_pid = i64::from(pid);
    // Exact match: PID and app_id both match the lock holder.
    if let Some(id) = windows.iter().find_map(|w| {
        (w["pid"].as_i64() == Some(target_pid) && w["app_id"].as_str() == Some(PROCESS_NAME))
            .then(|| w["id"].as_u64())
            .flatten()
    }) {
        return Some(id);
    }
    // Fallback 1: matching PID (app_id not yet published).
    if let Some(id) = windows.iter().find_map(|w| {
        (w["pid"].as_i64() == Some(target_pid))
            .then(|| w["id"].as_u64())
            .flatten()
    }) {
        return Some(id);
    }
    // Fallback 2: unique studio window when compositor omits PIDs.
    let mut by_app_id = windows.iter().filter_map(|w| {
        (w["app_id"].as_str() == Some(PROCESS_NAME))
            .then(|| w["id"].as_u64())
            .flatten()
    });
    let first = by_app_id.next()?;
    by_app_id.next().is_none().then_some(first)
}

fn focus_studio_window_at(socket_path: &Path, pid: u32) -> bool {
    let Some(reply) = niri_ipc_request(socket_path, "\"Windows\"") else {
        return false;
    };
    let Some(windows) = reply.pointer("/Ok/Windows").and_then(Value::as_array) else {
        return false;
    };
    let Some(window_id) = pick_studio_window_id(windows, pid) else {
        return false;
    };
    let req = format!("{{\"Action\":{{\"FocusWindow\":{{\"id\":{window_id}}}}}}}");
    niri_ipc_request(socket_path, &req).is_some_and(|response| response.get("Ok").is_some())
}

/// Holder for the studio lock and its probe server. Dropping it shuts down the
/// probe server and closes the lock file, releasing the flock.
pub struct SingleInstanceGuard {
    _file: File,
    status: InstanceStatusHandle,
    _probe: Option<ProbeServer>,
}

impl SingleInstanceGuard {
    /// Handle for `StudioApp` to report unsaved edits and UI frame ticks.
    pub fn status_handle(&self) -> InstanceStatusHandle {
        self.status.clone()
    }
}

/// Result of attempting to become the single Config Studio instance.
pub enum AcquireOutcome {
    /// This process owns the lock and may open its window.
    Acquired(SingleInstanceGuard),
    /// An existing responsive studio with unsaved edits was focused instead of
    /// replaced; the caller should exit cleanly.
    FocusedExisting,
}

struct AcquireConfig {
    takeover_grace: Duration,
    kill_wait: Duration,
    ui_quick_wait: Duration,
    ui_confirm_wait: Duration,
    probe_client_timeout: Duration,
    probe_confirm_timeout: Duration,
}

impl Default for AcquireConfig {
    fn default() -> Self {
        Self {
            takeover_grace: TAKEOVER_GRACE,
            kill_wait: KILL_WAIT,
            ui_quick_wait: UI_QUICK_PROBE_WAIT,
            ui_confirm_wait: UI_CONFIRM_PROBE_WAIT,
            probe_client_timeout: PROBE_CLIENT_TIMEOUT,
            probe_confirm_timeout: PROBE_CONFIRM_TIMEOUT,
        }
    }
}

/// Acquire the studio lock, focusing a live predecessor that holds unsaved
/// edits or taking over a clean or hung predecessor.
///
/// Unrelated or stale owners are never probed or signalled; if the lock stays
/// held by something else this returns an error instead of killing it.
pub fn acquire_single_instance() -> Result<AcquireOutcome> {
    let path = studio_lock_path();
    let outcome = acquire_single_instance_with(
        &path,
        AcquireConfig::default(),
        should_terminate_owner,
        focus_studio_window_in_niri,
    )?;
    if matches!(outcome, AcquireOutcome::Acquired(_)) {
        // Compatibility path for a studio started before takeover support was
        // installed. Run strictly after acquiring the flock so concurrent
        // modern starters serialize through the lock file instead of killing
        // each other.
        terminate_legacy_studio_processes(&path);
    }
    Ok(outcome)
}

fn finish_acquired(file: File, lock_path: &Path, cfg: &AcquireConfig) -> AcquireOutcome {
    let status = InstanceStatusHandle::default();
    let probe = ProbeServer::start(
        probe_socket_path(lock_path),
        status.clone(),
        cfg.ui_quick_wait,
        cfg.ui_confirm_wait,
    );
    AcquireOutcome::Acquired(SingleInstanceGuard {
        _file: file,
        status,
        _probe: probe,
    })
}

fn acquire_single_instance_with<F, G>(
    path: &Path,
    cfg: AcquireConfig,
    verify_owner: F,
    focus_owner: G,
) -> Result<AcquireOutcome>
where
    F: Fn(u32, u64) -> bool,
    G: Fn(u32) -> bool,
{
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("cannot open studio lock {}", path.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("cannot stat studio lock {}", path.display()))?;
    if !meta.is_file() || meta.uid() != current_euid() {
        anyhow::bail!(
            "studio lock {} is not an owner-owned regular file; refusing takeover",
            path.display()
        );
    }

    if try_lock_nb(&file)? {
        write_identity(&mut file)?;
        return Ok(finish_acquired(file, path, &cfg));
    }

    let sock_path = probe_socket_path(path);
    let mut last_pid = 0u32;
    for _round in 0..MAX_TAKEOVER_ROUNDS {
        // The lock is held. The holder writes its identity right after
        // acquiring, so allow a brief window for a racing starter to publish it.
        let mut owner = read_identity_file(path);
        for _ in 0..10 {
            if owner.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            if try_lock_nb(&file)? {
                write_identity(&mut file)?;
                return Ok(finish_acquired(file, path, &cfg));
            }
            owner = read_identity_file(path);
        }

        // A second quick attempt covers a holder that just exited: the kernel
        // released the lock but we raced the read.
        if try_lock_nb(&file)? {
            write_identity(&mut file)?;
            return Ok(finish_acquired(file, path, &cfg));
        }

        let Some((pid, starttime)) = owner else {
            anyhow::bail!(
                "studio lock {} is held but has no owner identity; not signalling",
                path.display()
            );
        };
        last_pid = pid;
        if !verify_owner(pid, starttime) {
            anyhow::bail!(
                "studio lock {} is held by pid {pid} which is not a live studio process; not signalling",
                path.display()
            );
        }

        // Before terminating a verified studio instance, ask whether it is
        // responsive and holds unsaved edits.
        if probe_existing_owner(
            &sock_path,
            pid,
            cfg.probe_client_timeout,
            cfg.probe_confirm_timeout,
            &focus_owner,
        ) == ProbeDecision::KeepExisting
        {
            return Ok(AcquireOutcome::FocusedExisting);
        }

        terminate_owner(pid);
        let start = Instant::now();
        let mut owner_gone = false;
        loop {
            if try_lock_nb(&file)? {
                write_identity(&mut file)?;
                return Ok(finish_acquired(file, path, &cfg));
            }
            if !is_owner_alive(pid, starttime) {
                owner_gone = true;
                break;
            }
            if start.elapsed() >= cfg.takeover_grace {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        if owner_gone {
            // The verified owner exited, yet another starter may have taken
            // the lock in between. Re-read and re-verify the new owner.
            continue;
        }

        // Grace period expired: re-verify the exact process identity before
        // escalating to SIGKILL so a recycled PID is never signalled.
        if verify_owner(pid, starttime) {
            kill_owner(pid);
        } else {
            continue;
        }
        let start = Instant::now();
        loop {
            if try_lock_nb(&file)? {
                write_identity(&mut file)?;
                return Ok(finish_acquired(file, path, &cfg));
            }
            if !is_owner_alive(pid, starttime) {
                owner_gone = true;
                break;
            }
            if start.elapsed() >= cfg.kill_wait {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        // One last non-blocking attempt before retrying or giving up.
        if try_lock_nb(&file)? {
            write_identity(&mut file)?;
            return Ok(finish_acquired(file, path, &cfg));
        }
        if !owner_gone {
            break;
        }
    }

    if try_lock_nb(&file)? {
        write_identity(&mut file)?;
        return Ok(finish_acquired(file, path, &cfg));
    }
    anyhow::bail!("previous config studio (pid {last_pid}) did not exit; lock still held")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn fast_config() -> AcquireConfig {
        AcquireConfig {
            takeover_grace: Duration::from_secs(2),
            kill_wait: Duration::from_secs(1),
            ui_quick_wait: Duration::from_millis(80),
            ui_confirm_wait: Duration::from_millis(200),
            probe_client_timeout: Duration::from_millis(300),
            probe_confirm_timeout: Duration::from_millis(500),
        }
    }

    #[test]
    fn lock_identity_round_trips() {
        assert_eq!(parse_lock_identity("1234 5678\n"), Some((1234, 5678)));
        assert_eq!(parse_lock_identity("  42   99  "), Some((42, 99)));
    }

    #[test]
    fn lock_identity_rejects_garbage() {
        assert_eq!(parse_lock_identity(""), None);
        assert_eq!(parse_lock_identity("not-a-pid 123"), None);
        assert_eq!(parse_lock_identity("1234"), None);
        assert_eq!(parse_lock_identity("0 123"), None);
    }

    #[test]
    fn stale_owner_is_not_alive() {
        // A PID that almost certainly never exists is stale, never live.
        assert!(!is_owner_alive(4_000_000_000, 12345));
        assert!(!should_terminate_owner(4_000_000_000, 12345));
    }

    #[test]
    fn unrelated_processes_are_never_termination_targets() {
        // PID 1 exists on Linux but is not a studio process.
        assert!(!is_studio_process(1, None));
        assert!(!should_terminate_owner(1, 0));
        // Ourselves are never a takeover target even with a valid starttime.
        let own = std::process::id();
        if let Some(starttime) = proc_starttime(own) {
            assert!(!is_studio_process(own, Some(starttime)));
            assert!(!should_terminate_owner(own, starttime));
        }
    }

    #[test]
    fn live_lock_identity_matches_proc() {
        let own = std::process::id();
        let Some(starttime) = proc_starttime(own) else {
            return;
        };
        // The identity we would write must parse back and describe a live
        // owner (but never a kill target for ourselves).
        let text = format!("{own} {starttime}\n");
        let (pid, parsed_start) = parse_lock_identity(&text).expect("own identity parses");
        assert_eq!(pid, own);
        assert_eq!(parsed_start, starttime);
        assert!(is_owner_alive(pid, parsed_start));
    }

    fn temp_lock_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "niri-xmb-single-instance-{tag}-{}-{}.lock",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn spawn_lock_holder(lock_path: &Path, ignore_sigterm: bool) -> std::process::Child {
        let trap = if ignore_sigterm { "trap '' TERM; " } else { "" };
        let script = format!(
            "{trap}exec 9>\"$1\"; flock -x 9; \
             st=$(awk '{{sub(/.*\\) /, \"\"); print $20}}' /proc/$$/stat); \
             printf '%s %s\\n' \"$$\" \"$st\" >&9; \
             exec sleep 30"
        );
        let mut child = std::process::Command::new("sh")
            .arg("-c")
            .arg(script)
            .arg("sh")
            .arg(lock_path)
            .spawn()
            .expect("spawn disposable lock holder");
        // Wait until the child holds the flock and writes its identity.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Some((pid, _)) = read_identity_file(lock_path)
                && pid == child.id()
            {
                return child;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("lock holder did not publish its identity");
    }

    /// Fake Niri IPC server answering `"Windows"` and recording `FocusWindow`.
    fn spawn_fake_niri_ipc(
        socket_path: PathBuf,
        owner_pid: u32,
        window_id: u64,
        on_focus: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> (mpsc::Receiver<u64>, JoinHandle<()>) {
        let _ = std::fs::remove_file(&socket_path);
        let listener = UnixListener::bind(&socket_path).expect("bind fake niri socket");
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    break;
                }
                let trimmed = line.trim();
                if trimmed == "\"Windows\"" {
                    let reply = serde_json::json!({
                        "Ok": {
                            "Windows": [
                                {"id": 10, "app_id": "firefox", "pid": 999999},
                                {"id": window_id, "app_id": PROCESS_NAME, "pid": owner_pid}
                            ]
                        }
                    });
                    let _ = writeln!(stream, "{reply}");
                } else if let Ok(val) = serde_json::from_str::<Value>(trimmed)
                    && let Some(id) = val
                        .pointer("/Action/FocusWindow/id")
                        .and_then(Value::as_u64)
                {
                    let _ = tx.send(id);
                    if let Some(cb) = &on_focus {
                        cb();
                    }
                    let _ = writeln!(stream, "{{\"Ok\":\"Handled\"}}");
                }
            }
            let _ = std::fs::remove_file(&socket_path);
        });
        (rx, handle)
    }

    #[test]
    fn unrelated_lock_holder_is_refused_and_never_killed() {
        let lock_path = temp_lock_path("unrelated");
        let mut child = spawn_lock_holder(&lock_path, false);
        let pid = child.id();
        let starttime = proc_starttime(pid).expect("child starttime");

        let cfg = AcquireConfig {
            takeover_grace: Duration::from_millis(100),
            kill_wait: Duration::from_millis(100),
            ..fast_config()
        };
        let result =
            acquire_single_instance_with(&lock_path, cfg, should_terminate_owner, |_| false);
        assert!(result.is_err(), "unrelated holder must not be killed");
        assert!(
            is_owner_alive(pid, starttime),
            "unrelated child process must still be alive"
        );

        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(&lock_path);
    }

    #[test]
    fn sigkill_escalation_rechecks_owner_identity_before_signalling() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let lock_path = temp_lock_path("reverify-kill");
        // Child ignores SIGTERM so takeover reaches the SIGKILL escalation path.
        let mut child = spawn_lock_holder(&lock_path, true);
        let pid = child.id();
        let starttime = proc_starttime(pid).expect("child starttime");

        // Verify succeeds on the initial SIGTERM check, then returns false on
        // re-check before SIGKILL (simulating PID recycling or identity loss).
        let calls = AtomicUsize::new(0);
        let cfg = AcquireConfig {
            takeover_grace: Duration::from_millis(120),
            kill_wait: Duration::from_millis(120),
            ..fast_config()
        };
        let result = acquire_single_instance_with(
            &lock_path,
            cfg,
            |p, s| {
                let n = calls.fetch_add(1, Ordering::Relaxed);
                n == 0 && p == pid && s == starttime
            },
            |_| false,
        );
        assert!(
            result.is_err(),
            "escalation without verified identity must abort"
        );
        assert!(
            is_owner_alive(pid, starttime),
            "child must NOT receive SIGKILL when re-verification fails"
        );

        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(&lock_path);
    }

    #[test]
    fn verified_lock_holder_is_replaced_cleanly() {
        let lock_path = temp_lock_path("verified-takeover");
        let mut child = spawn_lock_holder(&lock_path, false);
        let pid = child.id();
        let starttime = proc_starttime(pid).expect("child starttime");

        let outcome = acquire_single_instance_with(
            &lock_path,
            fast_config(),
            |p, s| p == pid && s == starttime && is_owner_alive(p, s),
            |_| false,
        )
        .expect("verified owner should be replaced cleanly");
        let AcquireOutcome::Acquired(guard) = outcome else {
            panic!("expected takeover");
        };

        let _ = child.wait();
        let (holder_pid, _) = read_identity_file(&lock_path).expect("own identity written");
        assert_eq!(holder_pid, std::process::id());
        drop(guard);
        let _ = std::fs::remove_file(&lock_path);
    }

    /// N3: a responsive studio with unsaved edits is focused through Niri and
    /// kept alive instead of being closed.
    #[test]
    fn dirty_responsive_owner_is_focused_and_not_terminated() {
        let lock_path = temp_lock_path("dirty-focus");
        let mut child = spawn_lock_holder(&lock_path, false);
        let pid = child.id();
        let starttime = proc_starttime(pid).expect("child starttime");

        let status = InstanceStatusHandle::default();
        status.inner.dirty.store(true, Ordering::Release);
        let _probe = ProbeServer::start(
            probe_socket_path(&lock_path),
            status.clone(),
            Duration::from_millis(200),
            Duration::from_millis(400),
        )
        .expect("probe server");

        // Simulate a live UI thread ticking frames.
        let tick_stop = Arc::new(AtomicBool::new(false));
        let tick_flag = Arc::clone(&tick_stop);
        let tick_status = status.clone();
        let ticker = thread::spawn(move || {
            while !tick_flag.load(Ordering::Acquire) {
                tick_status.advance_frame();
                thread::sleep(Duration::from_millis(15));
            }
        });

        let niri_sock = lock_path.with_extension("niri.sock");
        let (focused_rx, niri_server) = spawn_fake_niri_ipc(niri_sock.clone(), pid, 77, None);

        let outcome = acquire_single_instance_with(
            &lock_path,
            fast_config(),
            |p, s| p == pid && s == starttime && is_owner_alive(p, s),
            |target_pid| focus_studio_window_at(&niri_sock, target_pid),
        )
        .expect("probe should succeed");

        assert!(
            matches!(outcome, AcquireOutcome::FocusedExisting),
            "dirty responsive instance must be focused, not replaced"
        );
        assert_eq!(
            focused_rx.recv_timeout(Duration::from_secs(1)).ok(),
            Some(77),
            "Niri must receive FocusWindow for the existing studio"
        );
        assert!(
            is_owner_alive(pid, starttime),
            "dirty owner must NOT be signalled"
        );

        tick_stop.store(true, Ordering::Release);
        let _ = ticker.join();
        let _ = niri_server.join();
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(&lock_path);
    }

    /// N3 occluded-window case: a dirty studio on an inactive Wayland workspace
    /// pauses frame callbacks until focused, then ticks and stays open.
    #[test]
    fn dirty_occluded_owner_wakes_after_focus_and_is_kept() {
        let lock_path = temp_lock_path("dirty-occluded");
        let mut child = spawn_lock_holder(&lock_path, false);
        let pid = child.id();
        let starttime = proc_starttime(pid).expect("child starttime");

        let status = InstanceStatusHandle::default();
        status.inner.dirty.store(true, Ordering::Release);
        let _probe = ProbeServer::start(
            probe_socket_path(&lock_path),
            status.clone(),
            Duration::from_millis(60),
            Duration::from_millis(500),
        )
        .expect("probe server");

        // UI thread only ticks once Niri focuses the window.
        let niri_sock = lock_path.with_extension("niri.sock");
        let wake_status = status.clone();
        let (focused_rx, niri_server) = spawn_fake_niri_ipc(
            niri_sock.clone(),
            pid,
            88,
            Some(Arc::new(move || wake_status.advance_frame())),
        );

        let outcome = acquire_single_instance_with(
            &lock_path,
            fast_config(),
            |p, s| p == pid && s == starttime && is_owner_alive(p, s),
            |target_pid| focus_studio_window_at(&niri_sock, target_pid),
        )
        .expect("occluded dirty owner should wake on focus");

        assert!(
            matches!(outcome, AcquireOutcome::FocusedExisting),
            "occluded dirty instance that ticks after focus must be kept"
        );
        assert_eq!(
            focused_rx.recv_timeout(Duration::from_secs(1)).ok(),
            Some(88)
        );
        assert!(is_owner_alive(pid, starttime));

        let _ = niri_server.join();
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(&lock_path);
    }

    /// N3 clean case: with no unsaved edits, takeover replaces the old window.
    #[test]
    fn clean_responsive_owner_is_replaced_by_takeover() {
        let lock_path = temp_lock_path("clean-takeover");
        let mut child = spawn_lock_holder(&lock_path, false);
        let pid = child.id();
        let starttime = proc_starttime(pid).expect("child starttime");

        let status = InstanceStatusHandle::default();
        status.inner.dirty.store(false, Ordering::Release);
        let probe = ProbeServer::start(
            probe_socket_path(&lock_path),
            status,
            Duration::from_millis(80),
            Duration::from_millis(200),
        )
        .expect("probe server");

        let focused = AtomicBool::new(false);
        let outcome = acquire_single_instance_with(
            &lock_path,
            fast_config(),
            |p, s| p == pid && s == starttime && is_owner_alive(p, s),
            |_| {
                focused.store(true, Ordering::Relaxed);
                true
            },
        )
        .expect("clean owner should be replaced");
        let AcquireOutcome::Acquired(guard) = outcome else {
            panic!("clean owner must be replaced by takeover");
        };
        assert!(!focused.load(Ordering::Relaxed));
        let _ = child.wait();
        drop(probe);
        drop(guard);
        let _ = std::fs::remove_file(&lock_path);
    }

    /// N3 hung case: a dirty studio whose UI thread never ticks (even after
    /// focus) is treated as hung and replaced by takeover.
    #[test]
    fn dirty_hung_ui_owner_is_replaced_by_takeover() {
        let lock_path = temp_lock_path("dirty-hung-ui");
        let mut child = spawn_lock_holder(&lock_path, false);
        let pid = child.id();
        let starttime = proc_starttime(pid).expect("child starttime");

        let status = InstanceStatusHandle::default();
        status.inner.dirty.store(true, Ordering::Release);
        // Never calls `advance_frame`, simulating a wedged UI thread.
        let probe = ProbeServer::start(
            probe_socket_path(&lock_path),
            status,
            Duration::from_millis(50),
            Duration::from_millis(120),
        )
        .expect("probe server");

        let outcome = acquire_single_instance_with(
            &lock_path,
            fast_config(),
            |p, s| p == pid && s == starttime && is_owner_alive(p, s),
            |_| true,
        )
        .expect("hung dirty owner must still be replaceable");
        let AcquireOutcome::Acquired(guard) = outcome else {
            panic!("hung dirty owner must be replaced by takeover");
        };
        let _ = child.wait();
        drop(probe);
        drop(guard);
        let _ = std::fs::remove_file(&lock_path);
    }

    /// N3 wedged-socket case: a process whose probe socket stops answering
    /// (e.g. SIGSTOP or full deadlock) times out and is replaced by takeover.
    #[test]
    fn unresponsive_probe_socket_owner_is_replaced_by_takeover() {
        let lock_path = temp_lock_path("unresponsive-sock");
        let mut child = spawn_lock_holder(&lock_path, false);
        let pid = child.id();
        let starttime = proc_starttime(pid).expect("child starttime");

        let sock_path = probe_socket_path(&lock_path);
        let _ = std::fs::remove_file(&sock_path);
        // Bound listener that never accepts/reads.
        let _wedged_listener = UnixListener::bind(&sock_path).expect("bind wedged socket");

        let cfg = AcquireConfig {
            probe_client_timeout: Duration::from_millis(120),
            ..fast_config()
        };
        let outcome = acquire_single_instance_with(
            &lock_path,
            cfg,
            |p, s| p == pid && s == starttime && is_owner_alive(p, s),
            |_| true,
        )
        .expect("wedged owner must still be replaceable");
        let AcquireOutcome::Acquired(guard) = outcome else {
            panic!("wedged owner must be replaced by takeover");
        };
        let _ = child.wait();
        drop(guard);
        let _ = std::fs::remove_file(&lock_path);
        let _ = std::fs::remove_file(&sock_path);
    }
}
