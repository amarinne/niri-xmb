//! Exclusive per-device evdev grab workers, dual uinput sinks, mic control
//! executor, verified handover from legacy `tartarus-map`, and guided scanner.

use super::discovery::{
    EvdevDeviceInfo, LOGITECH_B100_PID, LOGITECH_VID, RAZER_VID, TARTARUS_PRO_PID,
    find_b100_pedal_devices, find_tartarus_pro_devices,
};
use super::engine::{MicOp, OutputEvent, PedalEngine, RemapEngine};
use super::model::{
    BTN_MOUSE_MAX, BTN_MOUSE_MIN, EV_KEY, EV_REL, EV_SYN, MOUSE_BUTTON_CODES, MOUSE_REL_CODES,
    SYN_REPORT, TARTARUS_CONTROLS, decode_input_event, load_hardware_scan, load_overrides,
    load_pedal_config, save_hardware_scan,
};
use super::{
    legacy_tartarus_runtime_file, pedal_config_file, peripheral_runtime_dir,
    tartarus_bindings_file, tartarus_scan_file,
};
use anyhow::{Context, Result, bail};
use crossbeam_channel::{Receiver, Sender, unbounded};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, BusType, Device, InputEvent, InputId, KeyCode, RelativeAxisCode};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static WORKER_STOP: AtomicBool = AtomicBool::new(false);
static WORKER_RELOAD: AtomicBool = AtomicBool::new(false);

extern "C" fn on_worker_stop(_sig: libc::c_int) {
    WORKER_STOP.store(true, Ordering::Release);
}

extern "C" fn on_worker_reload(_sig: libc::c_int) {
    WORKER_RELOAD.store(true, Ordering::Release);
}

struct WorkerSignalGuard {
    prev_term: libc::sigaction,
    prev_int: libc::sigaction,
    prev_hup: libc::sigaction,
}

impl WorkerSignalGuard {
    fn install() -> Result<Self> {
        WORKER_STOP.store(false, Ordering::Release);
        WORKER_RELOAD.store(false, Ordering::Release);

        let mut stop_act: libc::sigaction = unsafe { std::mem::zeroed() };
        stop_act.sa_sigaction = on_worker_stop as *const () as usize;
        unsafe { libc::sigemptyset(&mut stop_act.sa_mask) };

        let mut hup_act: libc::sigaction = unsafe { std::mem::zeroed() };
        hup_act.sa_sigaction = on_worker_reload as *const () as usize;
        unsafe { libc::sigemptyset(&mut hup_act.sa_mask) };

        let mut prev_term: libc::sigaction = unsafe { std::mem::zeroed() };
        let mut prev_int: libc::sigaction = unsafe { std::mem::zeroed() };
        let mut prev_hup: libc::sigaction = unsafe { std::mem::zeroed() };

        if unsafe { libc::sigaction(libc::SIGTERM, &stop_act, &mut prev_term) } != 0 {
            return Err(std::io::Error::last_os_error()).context("install SIGTERM handler");
        }
        if unsafe { libc::sigaction(libc::SIGINT, &stop_act, &mut prev_int) } != 0 {
            unsafe { libc::sigaction(libc::SIGTERM, &prev_term, std::ptr::null_mut()) };
            return Err(std::io::Error::last_os_error()).context("install SIGINT handler");
        }
        if unsafe { libc::sigaction(libc::SIGHUP, &hup_act, &mut prev_hup) } != 0 {
            unsafe {
                libc::sigaction(libc::SIGTERM, &prev_term, std::ptr::null_mut());
                libc::sigaction(libc::SIGINT, &prev_int, std::ptr::null_mut());
            }
            return Err(std::io::Error::last_os_error()).context("install SIGHUP handler");
        }
        Ok(Self {
            prev_term,
            prev_int,
            prev_hup,
        })
    }
}

impl Drop for WorkerSignalGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::sigaction(libc::SIGTERM, &self.prev_term, std::ptr::null_mut());
            let _ = libc::sigaction(libc::SIGINT, &self.prev_int, std::ptr::null_mut());
            let _ = libc::sigaction(libc::SIGHUP, &self.prev_hup, std::ptr::null_mut());
        }
    }
}

/// Separate virtual keyboard and virtual mouse uinput devices for guaranteed
/// libinput classification and `BUS_VIRTUAL` exclusion from hardware discovery.
pub struct DualUInputSink {
    kbd: VirtualDevice,
    mouse: VirtualDevice,
}

impl DualUInputSink {
    pub fn new(prefix: &str) -> Result<Self> {
        let mut kbd_keys = AttributeSet::<KeyCode>::new();
        for code in 1..=248u16 {
            kbd_keys.insert(KeyCode(code));
        }
        let kbd = VirtualDevice::builder()
            .context("open /dev/uinput for peripheral keyboard")?
            .name(&format!("{prefix} Keyboard"))
            .input_id(InputId::new(BusType::BUS_VIRTUAL, 0, 0, 1))
            .with_keys(&kbd_keys)
            .context("configure peripheral keyboard keys")?
            .build()
            .context("create peripheral virtual keyboard")?;

        let mut mouse_keys = AttributeSet::<KeyCode>::new();
        for code in MOUSE_BUTTON_CODES {
            mouse_keys.insert(KeyCode(code));
        }
        let mut mouse_rels = AttributeSet::<RelativeAxisCode>::new();
        for code in MOUSE_REL_CODES {
            mouse_rels.insert(RelativeAxisCode(code));
        }
        let mouse = VirtualDevice::builder()
            .context("open /dev/uinput for peripheral mouse")?
            .name(&format!("{prefix} Mouse"))
            .input_id(InputId::new(BusType::BUS_VIRTUAL, 0, 0, 1))
            .with_keys(&mouse_keys)
            .context("configure peripheral mouse buttons")?
            .with_relative_axes(&mouse_rels)
            .context("configure peripheral mouse axes")?
            .build()
            .context("create peripheral virtual mouse")?;

        Ok(Self { kbd, mouse })
    }

    pub fn emit_inputs(&mut self, events: &[OutputEvent]) -> Result<()> {
        let mut kbd_buf = Vec::new();
        let mut mouse_buf = Vec::new();
        for &ev in events {
            let OutputEvent::Input {
                ev_type,
                code,
                value,
            } = ev
            else {
                continue;
            };
            if ev_type == EV_SYN {
                if !kbd_buf.is_empty() {
                    kbd_buf.push(InputEvent::new(EV_SYN, SYN_REPORT, 0));
                }
                if !mouse_buf.is_empty() {
                    mouse_buf.push(InputEvent::new(EV_SYN, SYN_REPORT, 0));
                }
            } else if ev_type == EV_REL
                || (ev_type == EV_KEY && (BTN_MOUSE_MIN..=BTN_MOUSE_MAX).contains(&code))
            {
                mouse_buf.push(InputEvent::new(ev_type, code, value));
            } else {
                kbd_buf.push(InputEvent::new(ev_type, code, value));
            }
        }
        if !kbd_buf.is_empty() {
            self.kbd
                .emit(&kbd_buf)
                .context("emit peripheral keyboard events")?;
        }
        if !mouse_buf.is_empty() {
            self.mouse
                .emit(&mouse_buf)
                .context("emit peripheral mouse events")?;
        }
        Ok(())
    }
}

/// Asynchronous mic command runner so PipeWire/WirePlumber calls never stall
/// the evdev poll loop.
struct MicRunner {
    tx: Option<Sender<MicOp>>,
    handle: Option<JoinHandle<()>>,
}

impl MicRunner {
    fn spawn() -> Self {
        let (tx, rx) = unbounded::<MicOp>();
        let handle = thread::Builder::new()
            .name("niri-xmb-mic".into())
            .spawn(move || {
                while let Ok(op) = rx.recv() {
                    run_mic_op(op);
                }
            })
            .ok();
        Self {
            tx: Some(tx),
            handle,
        }
    }

    fn send(&self, op: MicOp) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(op);
        }
    }

    fn emit_from(&self, events: &[OutputEvent]) {
        for &ev in events {
            if let OutputEvent::Mic(op) = ev {
                self.send(op);
            }
        }
    }
}

impl Drop for MicRunner {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Execute one microphone mute state operation via WirePlumber (`wpctl`), with
/// PulseAudio (`pactl`) fallback when `wpctl` is unavailable.
pub fn run_mic_op(op: MicOp) {
    let wpctl_arg = match op {
        MicOp::ToggleMute => "toggle",
        MicOp::SetMute(true) => "1",
        MicOp::SetMute(false) => "0",
    };
    let status = Command::new("wpctl")
        .args(["set-mute", "@DEFAULT_AUDIO_SOURCE@", wpctl_arg])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if status.is_ok_and(|s| s.success()) {
        return;
    }
    let _ = Command::new("pactl")
        .args(["set-source-mute", "@DEFAULT_SOURCE@", wpctl_arg])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

// ── Runtime State & Safe Handover ───────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemapStatus {
    pub active: bool,
    pub pid: Option<u32>,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub device_usb: Option<String>,
    #[serde(default)]
    pub devices: Vec<String>,
    #[serde(default)]
    pub overrides: usize,
    #[serde(default)]
    pub started_at: Option<String>,
}

pub fn tartarus_runtime_file() -> PathBuf {
    peripheral_runtime_dir().join("tartarus-remap.json")
}

pub fn pedal_runtime_file() -> PathBuf {
    peripheral_runtime_dir().join("pedal-remap.json")
}

fn pid_matches_cmdline(pid: u32, needle: &str) -> bool {
    if pid == 0 {
        return false;
    }
    let alive = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0
        || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
    if !alive {
        return false;
    }
    let cmdline_path = PathBuf::from(format!("/proc/{pid}/cmdline"));
    let Ok(bytes) = std::fs::read(&cmdline_path) else {
        return false;
    };
    let cmd = String::from_utf8_lossy(&bytes);
    cmd.contains(needle)
}

fn read_live_state(
    path: &Path,
    expected_cmdline: &str,
    default_owner: &str,
) -> Option<RemapStatus> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut info: RemapStatus = serde_json::from_str(&text).ok()?;
    let pid = info.pid.unwrap_or(0);
    if !pid_matches_cmdline(pid, expected_cmdline) {
        let _ = std::fs::remove_file(path);
        return None;
    }
    info.active = true;
    if info.owner.is_none() {
        info.owner = Some(default_owner.to_string());
    }
    Some(info)
}

/// Inspect active Tartarus Pro remap state, checking both the native `niri-xmb`
/// worker and any legacy `tartarus-map` worker so they never compete for grabs.
pub fn tartarus_remap_status() -> RemapStatus {
    if let Some(st) = read_live_state(&tartarus_runtime_file(), "niri-xmb", "niri-xmb") {
        return st;
    }
    if let Some(st) = read_live_state(
        &legacy_tartarus_runtime_file(),
        "tartarus-map",
        "tartarus-map",
    ) {
        return st;
    }
    RemapStatus::default()
}

/// Inspect active Logitech B100 foot pedal remap state.
pub fn pedal_remap_status() -> RemapStatus {
    read_live_state(&pedal_runtime_file(), "niri-xmb", "niri-xmb").unwrap_or_default()
}

fn write_state_atomic(path: &Path, status: &RemapStatus) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create runtime dir {}", parent.display()))?;
    }
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("remap.json");
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let text = serde_json::to_string_pretty(status).context("serialize remap state")?;
    std::fs::write(&tmp, format!("{text}\n"))
        .with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

fn remove_state_if_owned(path: &Path, my_pid: u32) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    if let Ok(info) = serde_json::from_str::<RemapStatus>(&text)
        && info.pid == Some(my_pid)
    {
        let _ = std::fs::remove_file(path);
    }
}

fn now_epoch_string() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("{secs}")
}

fn open_grabbed_nonblocking(infos: &[EvdevDeviceInfo]) -> Result<Vec<Device>> {
    let mut opened = Vec::with_capacity(infos.len());
    for info in infos {
        let mut dev =
            Device::open(&info.real_path).with_context(|| format!("open {}", info.real_path))?;
        let fd = dev.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags >= 0 {
            let _ = unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) };
        }
        dev.grab().with_context(|| {
            format!(
                "grab {} exclusively (another tool may hold it)",
                info.real_path
            )
        })?;
        opened.push(dev);
    }
    Ok(opened)
}

struct GrabGuard {
    devices: Vec<Device>,
    state_file: PathBuf,
    pid: u32,
}

impl Drop for GrabGuard {
    fn drop(&mut self) {
        for dev in &mut self.devices {
            let _ = dev.ungrab();
        }
        remove_state_if_owned(&self.state_file, self.pid);
    }
}

fn poll_devices(devices: &[Device], timeout_ms: i64) -> Result<Vec<usize>> {
    let mut pfds: Vec<PollFd<'_>> = devices
        .iter()
        .map(|d| PollFd::new(d, PollFlags::IN))
        .collect();
    let ts = Timespec {
        tv_sec: timeout_ms / 1000,
        tv_nsec: (timeout_ms % 1000) * 1_000_000,
    };
    match poll(&mut pfds, Some(&ts)) {
        Ok(_) => {}
        Err(rustix::io::Errno::INTR) => return Ok(Vec::new()),
        Err(err) => return Err(anyhow::anyhow!("poll error: {err}")),
    }
    let mut ready = Vec::new();
    for (idx, pfd) in pfds.iter().enumerate() {
        let rev = pfd.revents();
        if rev.contains(PollFlags::ERR)
            || rev.contains(PollFlags::HUP)
            || rev.contains(PollFlags::NVAL)
        {
            bail!("device disconnected");
        }
        if rev.contains(PollFlags::IN) {
            ready.push(idx);
        }
    }
    Ok(ready)
}

/// Foreground isolated per-device remapper loop for the Tartarus Pro (1532:0244).
pub fn run_tartarus_remap_loop() -> Result<()> {
    let scan_path = tartarus_scan_file();
    let bindings_path = tartarus_bindings_file();
    let state_file = tartarus_runtime_file();
    let infos = find_tartarus_pro_devices()?;
    if infos.is_empty() {
        bail!("No Razer Tartarus Pro (1532:0244) connected.");
    }

    let _sig = WorkerSignalGuard::install()?;
    let scan = load_hardware_scan(&scan_path);
    let overrides = load_overrides(&bindings_path);
    let mut engine = RemapEngine::from_config(&scan, &overrides);
    let mut sink = DualUInputSink::new("niri-xmb Tartarus Pro")?;
    let mic = MicRunner::spawn();
    let devices = open_grabbed_nonblocking(&infos)?;
    let my_pid = std::process::id();
    let started_at = now_epoch_string();
    let mut guard = GrabGuard {
        devices,
        state_file: state_file.clone(),
        pid: my_pid,
    };

    let device_paths: Vec<String> = infos.iter().map(|d| d.real_path.clone()).collect();
    let write_status = |override_count: usize| -> Result<()> {
        write_state_atomic(
            &state_file,
            &RemapStatus {
                active: true,
                pid: Some(my_pid),
                owner: Some("niri-xmb".to_string()),
                device_usb: Some(format!("{RAZER_VID:04x}:{TARTARUS_PRO_PID:04x}")),
                devices: device_paths.clone(),
                overrides: override_count,
                started_at: Some(started_at.clone()),
            },
        )
    };
    write_status(overrides.len())?;

    while !WORKER_STOP.load(Ordering::Acquire) {
        if WORKER_RELOAD.swap(false, Ordering::AcqRel) {
            let released = engine.release_all();
            let _ = sink.emit_inputs(&released);
            mic.emit_from(&released);
            let new_scan = load_hardware_scan(&scan_path);
            let new_overrides = load_overrides(&bindings_path);
            engine = RemapEngine::from_config(&new_scan, &new_overrides);
            let _ = write_status(new_overrides.len());
        }

        let ready = match poll_devices(&guard.devices, 250) {
            Ok(list) => list,
            Err(_) => break,
        };
        let mut disconnected = false;
        for idx in ready {
            loop {
                match guard.devices[idx].fetch_events() {
                    Ok(events) => {
                        for ev in events {
                            let emitted =
                                engine.process_event(ev.event_type().0, ev.code(), ev.value());
                            if !emitted.is_empty() {
                                let _ = sink.emit_inputs(&emitted);
                                mic.emit_from(&emitted);
                            }
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(err)
                        if matches!(err.raw_os_error(), Some(libc::ENODEV) | Some(libc::EIO)) =>
                    {
                        disconnected = true;
                        break;
                    }
                    Err(_) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                break;
            }
        }
        if disconnected {
            break;
        }
    }

    let released = engine.release_all();
    let _ = sink.emit_inputs(&released);
    mic.emit_from(&released);
    drop(guard);
    Ok(())
}

/// Foreground isolated per-device remapper loop for the Logitech B100 (046d:c077).
pub fn run_pedal_remap_loop() -> Result<()> {
    let cfg_path = pedal_config_file();
    let state_file = pedal_runtime_file();
    let infos = find_b100_pedal_devices()?;
    if infos.is_empty() {
        bail!("No Logitech B100 foot pedal (046d:c077) connected.");
    }

    let _sig = WorkerSignalGuard::install()?;
    let cfg = load_pedal_config(&cfg_path);
    let mut engine = PedalEngine::from_config(&cfg);
    let mut sink = DualUInputSink::new("niri-xmb Foot Pedal")?;
    let mic = MicRunner::spawn();
    let devices = open_grabbed_nonblocking(&infos)?;
    let my_pid = std::process::id();
    let started_at = now_epoch_string();
    let mut guard = GrabGuard {
        devices,
        state_file: state_file.clone(),
        pid: my_pid,
    };

    let device_paths: Vec<String> = infos.iter().map(|d| d.real_path.clone()).collect();
    let write_status = |active_count: usize| -> Result<()> {
        write_state_atomic(
            &state_file,
            &RemapStatus {
                active: true,
                pid: Some(my_pid),
                owner: Some("niri-xmb".to_string()),
                device_usb: Some(format!("{LOGITECH_VID:04x}:{LOGITECH_B100_PID:04x}")),
                devices: device_paths.clone(),
                overrides: active_count,
                started_at: Some(started_at.clone()),
            },
        )
    };
    write_status(cfg.active_count())?;

    while !WORKER_STOP.load(Ordering::Acquire) {
        if WORKER_RELOAD.swap(false, Ordering::AcqRel) {
            let released = engine.release_all();
            let _ = sink.emit_inputs(&released);
            mic.emit_from(&released);
            let new_cfg = load_pedal_config(&cfg_path);
            engine = PedalEngine::from_config(&new_cfg);
            let _ = write_status(new_cfg.active_count());
        }

        let ready = match poll_devices(&guard.devices, 250) {
            Ok(list) => list,
            Err(_) => break,
        };
        let mut disconnected = false;
        for idx in ready {
            loop {
                match guard.devices[idx].fetch_events() {
                    Ok(events) => {
                        for ev in events {
                            let emitted =
                                engine.process_event(ev.event_type().0, ev.code(), ev.value());
                            if !emitted.is_empty() {
                                let _ = sink.emit_inputs(&emitted);
                                mic.emit_from(&emitted);
                            }
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                break;
            }
        }
        if disconnected {
            break;
        }
    }

    let released = engine.release_all();
    let _ = sink.emit_inputs(&released);
    mic.emit_from(&released);
    drop(guard);
    Ok(())
}

fn wait_pid_exit(pid: u32, needle: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !pid_matches_cmdline(pid, needle) {
            return true;
        }
        thread::sleep(Duration::from_millis(40));
    }
    !pid_matches_cmdline(pid, needle)
}

fn spawn_detached_worker(
    exe: &Path,
    args: &[&str],
    log_path: &Path,
) -> Result<std::process::Child> {
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create log dir {}", parent.display()))?;
    }
    let logf = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .with_context(|| format!("open {}", log_path.display()))?;
    let logf_err = logf.try_clone().context("clone worker log handle")?;

    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(logf))
        .stderr(Stdio::from(logf_err));
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    cmd.spawn()
        .with_context(|| format!("spawn {} {}", exe.display(), args.join(" ")))
}

/// Start the detached `niri-xmb` Tartarus Pro remapper.
///
/// If a legacy `tartarus-map` worker currently owns the device, pre-flight
/// checks `/dev/uinput` and device presence first, then performs a clean
/// verified handover (SIGTERM legacy -> wait release -> start `niri-xmb` ->
/// verify active state).
pub fn start_tartarus_remap(exe: &Path) -> Result<RemapStatus> {
    let cur = tartarus_remap_status();
    if cur.active && cur.owner.as_deref() == Some("niri-xmb") {
        return Ok(cur);
    }

    // Pre-flight checks before disturbing any existing active remapper.
    let devices = find_tartarus_pro_devices()?;
    if devices.is_empty() {
        bail!("No Razer Tartarus Pro (1532:0244) connected.");
    }
    OpenOptions::new()
        .write(true)
        .open("/dev/uinput")
        .context("cannot open /dev/uinput for remapping")?;

    // Verified handover from legacy Python `tartarus-map` worker if running.
    if cur.active && cur.owner.as_deref() == Some("tartarus-map") {
        let legacy_pid = cur.pid.unwrap_or(0);
        if legacy_pid > 0 {
            let _ = unsafe { libc::kill(legacy_pid as libc::pid_t, libc::SIGTERM) };
            if !wait_pid_exit(legacy_pid, "tartarus-map", Duration::from_secs(3)) {
                bail!(
                    "Legacy tartarus-map worker (PID {legacy_pid}) did not release the device in time."
                );
            }
            let _ = std::fs::remove_file(legacy_tartarus_runtime_file());
        }
    }

    let log_path = peripheral_runtime_dir().join("tartarus-remap.log");
    let mut child = spawn_detached_worker(exe, &["tartarus", "remap", "run"], &log_path)?;

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(st) = read_live_state(&tartarus_runtime_file(), "niri-xmb", "niri-xmb") {
            return Ok(st);
        }
        if let Ok(Some(_)) = child.try_wait() {
            let tail = std::fs::read_to_string(&log_path)
                .unwrap_or_default()
                .lines()
                .rev()
                .take(3)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ");
            bail!("Tartarus remap worker failed to start: {tail}");
        }
        thread::sleep(Duration::from_millis(40));
    }
    bail!("Timed out waiting for Tartarus Pro remap worker to grab device.")
}

/// Stop whichever Tartarus Pro remap worker (`niri-xmb` or legacy `tartarus-map`) is active.
pub fn stop_tartarus_remap() -> bool {
    let st = tartarus_remap_status();
    if !st.active {
        return false;
    }
    let Some(pid) = st.pid else {
        return false;
    };
    let needle = if st.owner.as_deref() == Some("tartarus-map") {
        "tartarus-map"
    } else {
        "niri-xmb"
    };
    let _ = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
    let _ = wait_pid_exit(pid, needle, Duration::from_secs(3));
    if st.owner.as_deref() == Some("tartarus-map") {
        let _ = std::fs::remove_file(legacy_tartarus_runtime_file());
    } else {
        let _ = std::fs::remove_file(tartarus_runtime_file());
    }
    true
}

/// Hot-reload whichever Tartarus Pro remap worker (`niri-xmb` or legacy `tartarus-map`) is active.
pub fn reload_tartarus_remap() -> bool {
    let st = tartarus_remap_status();
    if !st.active {
        return false;
    }
    let Some(pid) = st.pid else {
        return false;
    };
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGHUP) == 0 }
}

/// Start the detached `niri-xmb` Logitech B100 foot pedal remapper.
pub fn start_pedal_remap(exe: &Path) -> Result<RemapStatus> {
    let cur = pedal_remap_status();
    if cur.active {
        return Ok(cur);
    }
    let devices = find_b100_pedal_devices()?;
    if devices.is_empty() {
        bail!("No Logitech B100 foot pedal (046d:c077) connected.");
    }
    OpenOptions::new()
        .write(true)
        .open("/dev/uinput")
        .context("cannot open /dev/uinput for foot pedal remapping")?;

    let log_path = peripheral_runtime_dir().join("pedal-remap.log");
    let mut child = spawn_detached_worker(exe, &["pedal", "remap", "run"], &log_path)?;

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(st) = read_live_state(&pedal_runtime_file(), "niri-xmb", "niri-xmb") {
            return Ok(st);
        }
        if let Ok(Some(_)) = child.try_wait() {
            let tail = std::fs::read_to_string(&log_path)
                .unwrap_or_default()
                .lines()
                .rev()
                .take(3)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ");
            bail!("Foot pedal worker failed to start: {tail}");
        }
        thread::sleep(Duration::from_millis(40));
    }
    bail!("Timed out waiting for B100 foot pedal worker to initialize.")
}

/// Stop the active Logitech B100 foot pedal remapper.
pub fn stop_pedal_remap() -> bool {
    let st = pedal_remap_status();
    if !st.active {
        return false;
    }
    let Some(pid) = st.pid else {
        return false;
    };
    let _ = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
    let _ = wait_pid_exit(pid, "niri-xmb", Duration::from_secs(3));
    let _ = std::fs::remove_file(pedal_runtime_file());
    true
}

/// Hot-reload the active Logitech B100 foot pedal remapper.
pub fn reload_pedal_remap() -> bool {
    let st = pedal_remap_status();
    if !st.active {
        return false;
    }
    let Some(pid) = st.pid else {
        return false;
    };
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGHUP) == 0 }
}

// ── Background Guided Scanner (for Config Studio) ───────────────────────────

#[derive(Debug, Clone)]
pub enum ScanUpdate {
    Prompt {
        control: &'static str,
        index: usize,
    },
    Captured {
        control: &'static str,
        value: String,
    },
    Finished {
        message: String,
        completed: bool,
    },
}

enum ScanCmd {
    Skip,
    Stop,
}

/// Dedicated background thread that exclusively grabs ONLY the Tartarus Pro
/// (1532:0244) during guided identification and always releases grabs on drop.
pub struct TartarusScanner {
    cmd_tx: Sender<ScanCmd>,
    updates_rx: Receiver<ScanUpdate>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    pub paused_remap: bool,
}

impl TartarusScanner {
    pub fn start(initial_scan: BTreeMap<String, String>) -> Result<Self> {
        let was_active = tartarus_remap_status().active;
        if was_active {
            stop_tartarus_remap();
        }
        let infos = find_tartarus_pro_devices()?;
        if infos.is_empty() {
            bail!("Connect one Razer Tartarus Pro (1532:0244) and retry.");
        }
        let devices = open_grabbed_nonblocking(&infos)?;
        let (cmd_tx, cmd_rx) = unbounded::<ScanCmd>();
        let (updates_tx, updates_rx) = unbounded::<ScanUpdate>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let scan_path = tartarus_scan_file();

        let handle = thread::Builder::new()
            .name("niri-xmb-tartarus-scan".into())
            .spawn(move || {
                let mut devs = devices;
                let mut scan = initial_scan;
                let mut idx: usize = 0;
                let mut batch: Vec<String> = Vec::new();
                let mut last_ev: Option<Instant> = None;
                let mut deadline = Instant::now() + Duration::from_secs(90);

                let _ = updates_tx.send(ScanUpdate::Prompt {
                    control: TARTARUS_CONTROLS[0].name,
                    index: 0,
                });

                let mut finish_msg = "Scan stopped. Tartarus Pro released.".to_string();
                let mut completed = false;

                'outer: while !stop_thread.load(Ordering::Acquire) {
                    while let Ok(cmd) = cmd_rx.try_recv() {
                        match cmd {
                            ScanCmd::Stop => break 'outer,
                            ScanCmd::Skip => {
                                batch.clear();
                                last_ev = None;
                                idx += 1;
                                if idx >= TARTARUS_CONTROLS.len() {
                                    finish_msg =
                                        "Scan complete. Tartarus Pro released.".to_string();
                                    completed = true;
                                    break 'outer;
                                }
                                deadline = Instant::now() + Duration::from_secs(90);
                                let _ = updates_tx.send(ScanUpdate::Prompt {
                                    control: TARTARUS_CONTROLS[idx].name,
                                    index: idx,
                                });
                            }
                        }
                    }

                    match poll_devices(&devs, 25) {
                        Ok(ready) => {
                            for di in ready {
                                loop {
                                    match devs[di].fetch_events() {
                                        Ok(events) => {
                                            for ev in events {
                                                if let Some(tok) = decode_input_event(
                                                    ev.event_type().0,
                                                    ev.code(),
                                                    ev.value(),
                                                ) {
                                                    if !batch.contains(&tok) {
                                                        batch.push(tok);
                                                    }
                                                    last_ev = Some(Instant::now());
                                                }
                                            }
                                        }
                                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                            break;
                                        }
                                        Err(_) => {
                                            finish_msg = "Scan interrupted. Device disconnected."
                                                .to_string();
                                            break 'outer;
                                        }
                                    }
                                }
                            }
                        }
                        Err(_) => {
                            finish_msg = "Scan interrupted. Device disconnected.".to_string();
                            break 'outer;
                        }
                    }

                    if !batch.is_empty()
                        && last_ev.is_some_and(|t| t.elapsed() >= Duration::from_millis(320))
                    {
                        let value = batch.join(" + ");
                        let cname = TARTARUS_CONTROLS[idx].name;
                        scan.insert(cname.to_string(), value.clone());
                        let _ = save_hardware_scan(&scan, &scan_path);
                        let _ = updates_tx.send(ScanUpdate::Captured {
                            control: cname,
                            value,
                        });
                        batch.clear();
                        last_ev = None;
                        idx += 1;
                        if idx >= TARTARUS_CONTROLS.len() {
                            finish_msg = "Scan complete. Tartarus Pro released.".to_string();
                            completed = true;
                            break 'outer;
                        }
                        deadline = Instant::now() + Duration::from_secs(90);
                        let _ = updates_tx.send(ScanUpdate::Prompt {
                            control: TARTARUS_CONTROLS[idx].name,
                            index: idx,
                        });
                    }

                    if Instant::now() > deadline {
                        finish_msg = "Scan timed out. Tartarus Pro released.".to_string();
                        break 'outer;
                    }
                }

                for d in &mut devs {
                    let _ = d.ungrab();
                }
                let _ = updates_tx.send(ScanUpdate::Finished {
                    message: finish_msg,
                    completed,
                });
            })
            .context("spawn Tartarus Pro scanner thread")?;

        Ok(Self {
            cmd_tx,
            updates_rx,
            stop,
            handle: Some(handle),
            paused_remap: was_active,
        })
    }

    pub fn skip(&self) {
        let _ = self.cmd_tx.send(ScanCmd::Skip);
    }

    pub fn drain_updates(&self) -> Vec<ScanUpdate> {
        let mut out = Vec::new();
        while let Ok(ev) = self.updates_rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.cmd_tx.send(ScanCmd::Stop);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for TartarusScanner {
    fn drop(&mut self) {
        self.stop();
    }
}
