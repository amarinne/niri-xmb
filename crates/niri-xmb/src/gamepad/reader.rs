//! Per-device mapping and nonblocking evdev reader.
use super::GamepadEvent;
use super::context::{
    GrabRetry, InputGate, PadContext, QueuedEvent, QueuedItem, RescueHold, VerbTarget,
};
use super::discovery::device_axis_ranges;
use super::navi::{NaviRuntime, NaviTracker};
use super::presets::binding_map_for;
use super::shared::normalize_event_for_preset;
use super::status::{GamepadLive, GamepadReaderStatus, GamepadShared, active_device_in};
use super::xmb::{ComboTracker, HatTracker};
use crate::config::{GamepadConfig, GamepadMode, GamepadPreset, NaviAction, PopupVerb};
use crate::wake::WakePipe;
use crossbeam_channel::Sender;
use evdev::{Device, EventType, InputEvent};
use niri_xmb::gamepad_hat::{dpad_code, hat_axis, hat_direction};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

pub(super) struct PadMapper {
    context: PadContext,
    configured: Arc<NaviRuntime>,
    defaults: Arc<NaviRuntime>,
    pub tracker: NaviTracker,
    popup: HatTracker,
    mode_combo: ComboTracker,
    gate: InputGate,
    ranges: HashMap<u16, (i32, i32)>,
    bindings: HashMap<u16, PopupVerb>,
    default_bindings: HashMap<u16, PopupVerb>,
    rescue: Option<RescueHold>,
}

impl PadMapper {
    pub fn new(
        config: &GamepadConfig,
        context: PadContext,
        ranges: HashMap<u16, (i32, i32)>,
    ) -> Self {
        let configured = Arc::new(NaviRuntime::from_config(config).expect("validated config"));
        let defaults = Arc::new(
            NaviRuntime::from_config(&config.default_controls()).expect("built-in controls"),
        );
        let runtime = if context.default_controls {
            &defaults
        } else {
            &configured
        };
        let tracker = NaviTracker::new(runtime.clone(), ranges.clone());
        Self {
            tracker,
            popup: HatTracker::new(runtime.open_combo.clone(), runtime.mode_toggle.clone()),
            mode_combo: ComboTracker::new(runtime.mode_toggle.clone()),
            configured: configured.clone(),
            defaults: defaults.clone(),
            context,
            gate: InputGate::default(),
            ranges,
            bindings: binding_map_for(config).expect("validated bindings"),
            rescue: config.rescue_combo.then(RescueHold::default),
            default_bindings: binding_map_for(&config.default_controls())
                .expect("built-in bindings"),
        }
    }

    pub fn sync(&mut self, context: PadContext) -> Vec<GamepadEvent> {
        if context.revision == self.context.revision
            && context.generation == self.context.generation
        {
            return Vec::new();
        }
        // Focus moving between ordinary windows keeps held buttons, a held
        // stick, and the input gate: only toggle-set latches clear, so a
        // stick that pushes the pointer across a window or monitor edge keeps
        // moving it. Verb-target, bypass, and mode changes reset fully.
        if self.context.means_same_as(&context) {
            self.tracker.clear_latches();
            self.context = context;
            return Vec::new();
        }
        let released = self.tracker.reset();
        // Opening or closing the popup in navi mode is not a break in the
        // chord: a modset activator that is held stays held, so L1 + X can
        // toggle the popup again and again.
        let popup_flip =
            |target: Option<VerbTarget>| matches!(target, None | Some(VerbTarget::Popup));
        let keeps_chord = self.context.mode() == GamepadMode::Navi
            && context.mode() == GamepadMode::Navi
            && self.context.default_controls == context.default_controls
            && popup_flip(self.context.verb_target())
            && popup_flip(context.verb_target());
        let (carried, pulled) = if keeps_chord {
            let runtime = self.tracker_runtime();
            (
                self.gate.held_among(runtime.mod_buttons()),
                self.gate.pulled_among(&runtime.mod_triggers()),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        self.gate.transition();
        self.context = context;
        let runtime = if self.context.default_controls {
            &self.defaults
        } else {
            &self.configured
        };
        self.tracker = NaviTracker::new(runtime.clone(), self.ranges.clone());
        for code in carried {
            self.gate.unblock(code);
            self.tracker.carry_held(code);
        }
        for (code, pull) in pulled {
            self.gate.unblock_axis(code);
            self.tracker.carry_trigger(code, pull);
        }
        self.popup.reset();
        self.popup = HatTracker::new(runtime.open_combo.clone(), runtime.mode_toggle.clone());
        self.mode_combo = ComboTracker::new(runtime.mode_toggle.clone());
        released
    }

    fn tracker_runtime(&self) -> &NaviRuntime {
        if self.context.default_controls {
            &self.defaults
        } else {
            &self.configured
        }
    }

    pub fn rescue_feed(&mut self, event: &InputEvent, now: Instant) {
        if let Some(rescue) = &mut self.rescue {
            rescue.feed(event, now);
        }
    }

    pub fn rescue_activate(&mut self, now: Instant) -> bool {
        self.rescue
            .as_mut()
            .is_some_and(|rescue| rescue.activate(now))
    }

    pub fn wants_grab(&self) -> bool {
        self.context.verb_target().is_some()
            || (self.context.mode() == GamepadMode::Navi
                && if self.context.default_controls {
                    self.defaults.grab_in_navi
                } else {
                    self.configured.grab_in_navi
                })
    }

    pub fn feed(
        &mut self,
        event: &InputEvent,
        timestamp: Duration,
        owns_pad: bool,
    ) -> (bool, Vec<GamepadEvent>) {
        if !self.gate.feed(event, &self.ranges) {
            return (false, Vec::new());
        }
        if event.event_type() == EventType::KEY && self.mode_combo.feed(event.code(), event.value())
        {
            return (true, Vec::new());
        }
        if !owns_pad {
            return (false, Vec::new());
        }
        let bindings = if self.context.default_controls {
            &self.default_bindings
        } else {
            &self.bindings
        };
        if let Some(target) = self.context.verb_target() {
            let popup = target == VerbTarget::Popup;
            // Only the popup keeps desktop analog state. Verb buttons never
            // arm desktop sets, holds, clicks, or virtual keyboard keys.
            let analog = popup
                && event.event_type() == EventType::ABSOLUTE
                && hat_axis(event.code()).is_none();
            if analog {
                self.tracker.update_at(event, timestamp);
            }
            // The popup keeps its input table, but a toggle binding still
            // closes it. The tracker keeps seeing buttons while the popup is
            // open so a held modset activator stays held, and only its toggle
            // output is kept. A toggle on a button of the held modset wins over
            // a popup verb on the same button: holding the activator keeps its
            // binds in force, so L1 + X toggles again and again. A Base toggle
            // on a button that is also a popup verb leaves the verb in charge.
            let navi = popup && !analog && self.context.mode() == GamepadMode::Navi;
            let modset_toggle = navi
                && event_button_code(event).is_some_and(|code| {
                    self.tracker.modset_action(code) == Some(NaviAction::XmbToggle)
                });
            let toggles = if navi {
                self.tracker.update_popup_at(event, timestamp)
            } else {
                Vec::new()
            };
            if modset_toggle {
                return (false, toggles);
            }
            let mut events = self
                .popup
                .update(event, bindings)
                .into_iter()
                .filter_map(|event| match (target, event) {
                    (VerbTarget::Popup, GamepadEvent::Popup(verb)) => {
                        Some(GamepadEvent::Popup(verb))
                    }
                    (VerbTarget::Studio(window), GamepadEvent::Popup(verb)) => {
                        Some(GamepadEvent::Studio { verb, window })
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            if navi && !popup_owns_event(event, bindings) {
                events.extend(toggles);
            }
            return (false, events);
        }
        if self.context.mode() != GamepadMode::Navi {
            return (false, Vec::new());
        }
        let mut events = self.tracker.update_at(event, timestamp);
        // The desktop path consumes only the open combo, never popup bindings.
        if self.popup.update(event, &HashMap::new())
            == Some(GamepadEvent::Navi(NaviAction::XmbToggle))
        {
            events.push(GamepadEvent::Navi(NaviAction::XmbToggle));
        }
        (false, events)
    }

    pub fn tick(&mut self, now: Instant, owns_pad: bool) -> Vec<GamepadEvent> {
        if !owns_pad {
            self.tracker.clear_tick_clock();
            return Vec::new();
        }
        if (self.context.mode() == GamepadMode::Navi || self.context.popup)
            && self.tracker.needs_tick()
        {
            self.tracker.tick(now)
        } else {
            self.tracker.clear_tick_clock();
            Vec::new()
        }
    }

    pub fn needs_tick(&self, owns_pad: bool) -> bool {
        owns_pad
            && (self.context.mode() == GamepadMode::Navi || self.context.popup)
            && self.tracker.needs_tick()
    }

    pub fn rescue_deadline(&self) -> Option<Instant> {
        self.rescue.as_ref().and_then(RescueHold::next_deadline)
    }
}

const READER_ACTIVE_POLL: Duration = Duration::from_millis(8);
const READER_DELIBERATE_POLL: Duration = Duration::from_millis(50);
const READER_IDLE_FALLBACK: Duration = Duration::from_secs(60);

/// Compute the next poll timeout for a controller reader thread.
///
/// Active analog/button motion keeps the 8 ms cadence; pending rescue, grab
/// retry, or deliberate-input checks wake on their exact deadlines; an idle
/// controller with a WakePipe sleeps up to 60 s instead of polling at 20–125 Hz.
pub(super) fn reader_poll_timeout(
    needs_tick: bool,
    deliberate_pending: bool,
    rescue_deadline: Option<Instant>,
    grab_retry_deadline: Option<Instant>,
    has_wake_pipe: bool,
    now: Instant,
) -> Duration {
    if needs_tick {
        return READER_ACTIVE_POLL;
    }
    let mut wait = if has_wake_pipe {
        READER_IDLE_FALLBACK
    } else {
        READER_DELIBERATE_POLL
    };
    if deliberate_pending {
        wait = wait.min(READER_DELIBERATE_POLL);
    }
    if let Some(deadline) = rescue_deadline {
        wait = wait.min(
            deadline
                .saturating_duration_since(now)
                .max(Duration::from_millis(5)),
        );
    }
    if let Some(deadline) = grab_retry_deadline {
        wait = wait.min(
            deadline
                .saturating_duration_since(now)
                .max(Duration::from_millis(5)),
        );
    }
    wait
}

/// Normalize key and hat events into the same button code space for popup precedence.
fn event_button_code(event: &InputEvent) -> Option<u16> {
    match event.event_type() {
        EventType::KEY => Some(event.code()),
        EventType::ABSOLUTE => hat_axis(event.code())
            .and_then(|axis| hat_direction(axis, event.value()))
            .map(dpad_code),
        _ => None,
    }
}

/// Whether the popup verb table owns this input, in which case a navi toggle
/// binding on the same button does not run while the popup is open.
fn popup_owns_event(event: &InputEvent, bindings: &HashMap<u16, PopupVerb>) -> bool {
    event_button_code(event).is_some_and(|code| bindings.contains_key(&code))
}

pub(super) fn apply_mode_toggle(shared: &GamepadShared) {
    let mut state = shared.state.lock().unwrap();
    state.context.toggle();
    shared.publish_context(&state.context);
    state.wake_all_readers();
    drop(state);
    let _ = shared.live_notify.try_send(());
    shared.wake.wake();
}

pub(super) fn reconcile_grab_with(
    path: &Path,
    wants_grab: bool,
    grab_retry: &mut GrabRetry,
    reader: &mut GamepadReaderStatus,
    now: Instant,
    mut set_grab: impl FnMut(bool) -> std::io::Result<()>,
) {
    if wants_grab && !reader.grabbed && grab_retry.due(now) {
        match set_grab(true) {
            Ok(()) => {
                reader.grabbed = true;
                reader.grab_error = None;
            }
            Err(error) => {
                reader.grab_error = Some(error.to_string());
                tracing::warn!(path = %path.display(), %error, "cannot grab gamepad; retrying for five seconds");
            }
        }
        grab_retry.attempted(now, reader.grabbed);
    } else if !wants_grab && reader.grabbed {
        match set_grab(false) {
            Ok(()) => {
                reader.grabbed = false;
                reader.grab_error = None;
            }
            Err(error) => {
                reader.grab_error = Some(error.to_string());
            }
        }
    }
    if !wants_grab && !reader.grabbed {
        reader.grab_error = None;
    }
    reader.owns_pad = !wants_grab || reader.grabbed;
}

fn reconcile_grab(
    device: &mut Device,
    path: &Path,
    wants_grab: bool,
    grab_retry: &mut GrabRetry,
    reader: &mut GamepadReaderStatus,
    now: Instant,
) {
    reconcile_grab_with(path, wants_grab, grab_retry, reader, now, |grab| {
        if grab { device.grab() } else { device.ungrab() }
    });
}

// This entry point owns one already-open device and its complete shutdown path.
pub(super) struct ReaderLoopArgs {
    pub path: PathBuf,
    pub device: Device,
    pub preset: GamepadPreset,
    pub config: GamepadConfig,
    pub stop: Arc<AtomicBool>,
    pub tx: Sender<QueuedItem>,
    pub wake_pipe: Option<WakePipe>,
}

pub(super) fn reader_loop(args: ReaderLoopArgs, shared: &GamepadShared) {
    let ReaderLoopArgs {
        path,
        mut device,
        preset,
        config,
        stop,
        tx,
        wake_pipe,
    } = args;
    let ranges = device_axis_ranges(&device);
    let source = path.display().to_string();
    let mut context = shared.state.lock().unwrap().context.clone();
    let mut mapper = PadMapper::new(&config, context.clone(), ranges.clone());
    // The first context also requires held inputs to be released after reconnect.
    if let Ok(keys) = device.get_key_state() {
        for key in keys.iter() {
            let event =
                normalize_event_for_preset(&InputEvent::new(EventType::KEY.0, key.0, 1), preset);
            mapper.gate.feed(&event, &ranges);
        }
    }
    if let Ok(axes) = device.get_abs_state() {
        for code in ranges.keys() {
            mapper.gate.feed(
                &InputEvent::new(EventType::ABSOLUTE.0, *code, axes[*code as usize].value),
                &ranges,
            );
        }
    }
    mapper.gate.transition();
    let mut grab_retry = GrabRetry::default();
    grab_retry.reset(Instant::now());
    let mut reader = GamepadReaderStatus {
        path: source.clone(),
        owns_pad: false,
        grabbed: false,
        grab_error: None,
    };
    let send = |generation, events: Vec<GamepadEvent>| {
        let sent = !events.is_empty();
        for event in events {
            if tx
                .send(QueuedItem::Event(QueuedEvent {
                    source: source.clone(),
                    generation,
                    event,
                }))
                .is_err()
            {
                return;
            }
        }
        if sent {
            shared.wake.wake();
        }
    };
    loop {
        if stop.load(Ordering::Relaxed) || shared.stop.load(Ordering::Relaxed) {
            break;
        }
        let now = Instant::now();
        if mapper.rescue_activate(now) {
            let mut state = shared.state.lock().unwrap();
            let enabled = !state.context.default_controls;
            state.context.defaults(enabled);
            shared.publish_context(&state.context);
            state.wake_all_readers();
            drop(state);
            let _ = shared.live_notify.try_send(());
            shared.wake.wake();
        }
        if shared.revision() != context.revision || shared.generation() != context.generation {
            let next = shared.state.lock().unwrap().context.clone();
            if next.revision != context.revision || next.generation != context.generation {
                let generation_changed = next.generation != context.generation;
                send(context.generation, mapper.sync(next.clone()));
                context = next;
                if generation_changed {
                    grab_retry.reset(now);
                    send(
                        context.generation,
                        vec![GamepadEvent::ModeChanged(context.mode())],
                    );
                }
            }
        }
        let was_owned = reader.owns_pad;
        reconcile_grab(
            &mut device,
            &path,
            mapper.wants_grab(),
            &mut grab_retry,
            &mut reader,
            now,
        );
        if !was_owned && reader.owns_pad {
            mapper.gate.transition();
        }
        let mut notify_live = false;
        let mut wake_daemon = false;
        let mut deliberate_pending = false;
        if let Ok(mut state) = shared.state.lock() {
            if state.readers.get(&source) != Some(&reader) {
                state.readers.insert(source.clone(), reader.clone());
                notify_live = true;
            }
            let prev_active = active_device_in(&state);
            let deliberate_updated = state
                .live
                .get_mut(&source)
                .is_some_and(|live| live.deliberate_tick(now));
            deliberate_pending = state
                .live
                .get(&source)
                .is_some_and(GamepadLive::deliberate_pending);
            if deliberate_updated && active_device_in(&state) != prev_active {
                notify_live = true;
                wake_daemon = true;
            }
        }
        if notify_live {
            let _ = shared.live_notify.try_send(());
        }
        if wake_daemon {
            shared.wake.wake();
        }
        send(context.generation, mapper.tick(now, reader.owns_pad));
        let wait = reader_poll_timeout(
            mapper.needs_tick(reader.owns_pad),
            deliberate_pending,
            mapper.rescue_deadline(),
            grab_retry.next_deadline(mapper.wants_grab(), reader.grabbed, now),
            wake_pipe.is_some(),
            now,
        );
        let timeout = Timespec {
            tv_sec: wait.as_secs().try_into().unwrap_or(i64::MAX),
            tv_nsec: wait.subsec_nanos().into(),
        };
        let ready = if let Some(pipe) = &wake_pipe {
            let pipe_fd = pipe.as_fd();
            let mut fds = [
                PollFd::new(&device, PollFlags::IN),
                PollFd::new(&pipe_fd, PollFlags::IN),
            ];
            match poll(&mut fds, Some(&timeout)) {
                Ok(0) => continue,
                Ok(_) => {
                    if fds[1].revents().contains(PollFlags::IN) {
                        pipe.drain();
                    }
                    fds[0].revents()
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    tracing::warn!(%error, "gamepad poll failed");
                    break;
                }
            }
        } else {
            let mut fds = [PollFd::new(&device, PollFlags::IN)];
            match poll(&mut fds, Some(&timeout)) {
                Ok(0) => continue,
                Ok(_) => fds[0].revents(),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    tracing::warn!(%error, "gamepad poll failed");
                    break;
                }
            }
        };
        if ready.intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL) {
            break;
        }
        if !ready.contains(PollFlags::IN) {
            continue;
        }
        let events = match device.fetch_events() {
            Ok(events) => events.collect::<Vec<_>>(),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(error) => {
                tracing::warn!(%error, "gamepad read failed");
                break;
            }
        };
        let batch_now = Instant::now();
        for raw in events {
            // Do not map a batch with a context superseded during the poll.
            if shared.revision() != context.revision || shared.generation() != context.generation {
                let next = shared.state.lock().unwrap().context.clone();
                if next.revision != context.revision || next.generation != context.generation {
                    let generation_changed = next.generation != context.generation;
                    send(context.generation, mapper.sync(next.clone()));
                    context = next;
                    if generation_changed {
                        grab_retry.reset(batch_now);
                        let was_owned = reader.owns_pad;
                        reconcile_grab(
                            &mut device,
                            &path,
                            mapper.wants_grab(),
                            &mut grab_retry,
                            &mut reader,
                            batch_now,
                        );
                        if !was_owned && reader.owns_pad {
                            mapper.gate.transition();
                        }
                        if let Ok(mut state) = shared.state.lock()
                            && state.readers.get(&source) != Some(&reader)
                        {
                            state.readers.insert(source.clone(), reader.clone());
                            drop(state);
                            let _ = shared.live_notify.try_send(());
                        }
                        send(
                            context.generation,
                            vec![GamepadEvent::ModeChanged(context.mode())],
                        );
                    }
                }
            }
            let event = normalize_event_for_preset(&raw, preset);
            // Recovery observes physical input before any configurable resolver.
            mapper.rescue_feed(&event, batch_now);
            if let Ok(mut state) = shared.state.lock()
                && let Some(live) = state.live.get_mut(&source)
                && live.record(&event, &ranges, batch_now)
            {
                drop(state);
                let _ = shared.live_notify.try_send(());
            }
            let timestamp = raw
                .timestamp()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            let (toggle, events) = mapper.feed(&event, timestamp, reader.owns_pad);
            if toggle {
                apply_mode_toggle(shared);
                continue;
            }
            send(context.generation, events);
        }
    }
    send(context.generation, mapper.tracker.reset());
}
