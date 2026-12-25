use crate::config::PopupVerb;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Protocol version spoken by the state stream.
pub const STREAM_PROTOCOL: u32 = 1;
/// Snapshot schema version carried inside snapshot frames.
pub const SNAPSHOT_SCHEMA: u32 = 1;

const MAX_FRAME_BYTES: usize = 256 * 1024;
const MAX_SUBSCRIBERS: usize = 8;
const INPUT_QUEUE_CAPACITY: usize = 32;
const WRITE_TIMEOUT: Duration = Duration::from_millis(500);
/// Backoff sequence start for the generic client.
const RECONNECT_MIN: Duration = Duration::from_millis(100);
const RECONNECT_MAX: Duration = Duration::from_secs(2);

/// Coalesced state frames and a bounded input FIFO for each live subscriber.
#[derive(Default)]
struct HubState {
    latest: Option<Arc<Published>>,
    /// Increments on every publish.
    ///
    /// Freshness is per-publish, not per generation: a title-only
    /// change moves `content_revision` and deliberately leaves
    /// `generation` alone, and subscribers must still receive it.
    sequence: u64,
    latest_gamepad: Option<Arc<Published>>,
    /// Highest gamepad sequence stored in `latest_gamepad`; independent of
    /// `sequence` so a snapshot publish never hides a pending gamepad frame.
    gamepad_sequence: u64,
    latest_popup: Option<Arc<Published>>,
    /// Highest popup sequence stored in `latest_popup`; independent of
    /// snapshot and gamepad sequences so none can hide another.
    popup_sequence: u64,
    next_subscriber: u64,
    inputs: HashMap<u64, VecDeque<Arc<Published>>>,
}

enum Published {
    /// A complete NDJSON line, newline included.
    Snapshot { line: Arc<String> },
    /// The serialized snapshot exceeded the frame bound.
    Oversize,
}

/// Fanout point for versioned state frames and ordered input events.
///
/// The daemon serializes one frame per generation; every writer sends that
/// shared frame. A slow subscriber skips older generations because each frame
/// is complete on its own. Subscribers free their slots when a write fails,
/// which is the only signal a half-closed local socket reliably provides.
/// Input verbs never coalesce: each subscriber keeps its own last 32 events.
pub struct SubscriptionHub {
    instance: String,
    next_gamepad_sequence: AtomicU64,
    next_popup_sequence: AtomicU64,
    next_input_sequence: AtomicU64,
    state: Mutex<HubState>,
    signal: Condvar,
}

impl SubscriptionHub {
    pub fn new() -> Self {
        Self {
            instance: generate_instance(),
            next_gamepad_sequence: AtomicU64::new(0),
            next_popup_sequence: AtomicU64::new(0),
            next_input_sequence: AtomicU64::new(0),
            state: Mutex::new(HubState::default()),
            signal: Condvar::new(),
        }
    }

    /// Store the newest frame and wake every writer.
    ///
    /// Serialization happens once per generation regardless of how many
    /// subscribers exist.
    pub fn publish(&self, generation: u64, epoch: u64, snapshot_body: &str) {
        // Built by hand because snapshot_body is already serialised JSON;
        // json! would encode it a second time as a string.
        let raw = format!(
            "{{\"type\":\"snapshot\",\"protocol\":{STREAM_PROTOCOL},\"schema\":{SNAPSHOT_SCHEMA},\
             \"instance\":\"{}\",\"epoch\":{epoch},\"generation\":{generation},\"snapshot\":{snapshot_body}}}",
            self.instance
        );
        let published = if raw.len() + 1 > MAX_FRAME_BYTES {
            Published::Oversize
        } else {
            Published::Snapshot {
                line: Arc::new(raw + "\n"),
            }
        };
        let published = Arc::new(published);
        let mut state = self.state.lock().unwrap();
        state.sequence += 1;
        state.latest = Some(published);
        drop(state);
        self.signal.notify_all();
    }

    /// Store the newest live gamepad frame and wake every writer.
    ///
    /// `gamepad_body` is an already-serialised JSON object (the same object
    /// `status` returns under its `gamepad` key). Callers coalesce to about
    /// 60 Hz; the hub keeps only the newest frame, so a slow subscriber
    /// skips intermediate stick positions instead of lagging behind them.
    pub fn publish_gamepad(&self, gamepad_body: &str) {
        let sequence = self.next_gamepad_sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let raw = format!(
            "{{\"type\":\"gamepad\",\"protocol\":{STREAM_PROTOCOL},\
             \"instance\":\"{}\",\"sequence\":{sequence},\"gamepad\":{gamepad_body}}}",
            self.instance
        );
        let published = if raw.len() + 1 > MAX_FRAME_BYTES {
            Published::Oversize
        } else {
            Published::Snapshot {
                line: Arc::new(raw + "\n"),
            }
        };
        let published = Arc::new(published);
        let mut state = self.state.lock().unwrap();
        if sequence > state.gamepad_sequence {
            state.gamepad_sequence = sequence;
            state.latest_gamepad = Some(published);
        }
        drop(state);
        self.signal.notify_all();
    }

    /// Store the newest popup mode and selection frame and wake every writer.
    pub fn publish_popup(&self, popup_body: &str) {
        let sequence = self.next_popup_sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let raw = format!(
            "{{\"type\":\"popup\",\"protocol\":{STREAM_PROTOCOL},\
             \"instance\":\"{}\",\"sequence\":{sequence},\"popup\":{popup_body}}}",
            self.instance
        );
        let published = if raw.len() + 1 > MAX_FRAME_BYTES {
            Published::Oversize
        } else {
            Published::Snapshot {
                line: Arc::new(raw + "\n"),
            }
        };
        let published = Arc::new(published);
        let mut state = self.state.lock().unwrap();
        if sequence > state.popup_sequence {
            state.popup_sequence = sequence;
            state.latest_popup = Some(published);
        }
        drop(state);
        self.signal.notify_all();
    }

    /// Queue one verb per subscriber. Overflow drops the oldest unsent verb.
    /// New subscribers receive only input published after they attached.
    pub fn publish_input(&self, verb: PopupVerb, window: u64) {
        let seq = self.next_input_sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let frame = Arc::new(Published::Snapshot {
            line: Arc::new(format!(
                "{{\"type\":\"verb\",\"verb\":\"{}\",\"seq\":{seq},\"window\":{window}}}\n",
                verb.name()
            )),
        });
        let mut state = self.state.lock().unwrap();
        for queue in state.inputs.values_mut() {
            if queue.len() == INPUT_QUEUE_CAPACITY {
                queue.pop_front();
            }
            queue.push_back(Arc::clone(&frame));
        }
        drop(state);
        self.signal.notify_all();
    }

    fn register(&self) -> Option<u64> {
        let mut state = self.state.lock().unwrap();
        if state.inputs.len() >= MAX_SUBSCRIBERS {
            return None;
        }
        state.next_subscriber += 1;
        let subscriber = state.next_subscriber;
        state.inputs.insert(subscriber, VecDeque::new());
        Some(subscriber)
    }

    /// Take ownership of an accepted control connection and stream frames.
    ///
    /// The connection must already have sent `subscribe <version>`. Every
    /// rejection path answers with one structured error frame before close.
    pub fn attach(self: &Arc<Self>, stream: UnixStream, version: u32) {
        if version != STREAM_PROTOCOL {
            write_error(
                &stream,
                "unsupported_protocol",
                &format!("unsupported stream protocol {version}"),
                false,
                &self.instance,
            );
            return;
        }
        if !peer_uid_matches(&stream) {
            write_error(
                &stream,
                "forbidden_peer",
                "subscriber uid differs from daemon uid",
                false,
                &self.instance,
            );
            return;
        }
        let mut writer = match stream.try_clone() {
            Ok(writer) => writer,
            Err(_) => return,
        };
        let Some(subscriber) = self.register() else {
            write_error(
                &stream,
                "subscriber_limit",
                "no free subscriber slot",
                true,
                &self.instance,
            );
            return;
        };
        // One release per connection, whichever side notices the client left
        // first: the reader seeing EOF, or a failed write.
        let closed = Arc::new(AtomicBool::new(false));
        let hello = serde_json::json!({
            "type": "hello",
            "protocol": STREAM_PROTOCOL,
            "schema": SNAPSHOT_SCHEMA,
            "instance": self.instance,
        })
        .to_string()
            + "\n";
        let _ = writer.set_write_timeout(Some(WRITE_TIMEOUT));
        if let Err(error) = writer.write_all(hello.as_bytes()) {
            tracing::warn!(%error, "failed to write subscribe hello");
            closed.store(true, Ordering::SeqCst);
            self.release(subscriber);
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        // Watch for the client hanging up. run_writer blocks on the condvar
        // until a newer generation exists, so without this a disconnected
        // subscriber would hold its slot until the next publish -- on an idle
        // desktop, forever.
        let reader = match stream.try_clone() {
            Ok(reader) => reader,
            Err(error) => {
                tracing::warn!(%error, "failed to clone subscription reader socket");
                closed.store(true, Ordering::SeqCst);
                self.release(subscriber);
                let _ = stream.shutdown(Shutdown::Both);
                self.signal.notify_all();
                return;
            }
        };
        // The control server leaves a short request read timeout on the
        // socket. A subscriber sends nothing after its request, so that
        // timeout would fire and look like EOF, disconnecting a healthy
        // stream after one second.
        let _ = reader.set_read_timeout(None);
        let eof_hub = Arc::clone(self);
        let eof_closed = Arc::clone(&closed);
        if let Err(error) = thread::Builder::new()
            .name("niri-xmb-subscribe-eof".into())
            .spawn(move || {
                let mut reader = reader;
                let mut discard = [0u8; 64];
                // Subscribers are not expected to say anything; anything
                // they do send is ignored. Only EOF or a real error matters.
                loop {
                    match reader.read(&mut discard) {
                        Ok(0) => break,
                        Ok(_) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
                if !eof_closed.swap(true, Ordering::SeqCst) {
                    eof_hub.release(subscriber);
                }
                // Wake the writer so it sees `closed` and exits; it is
                // parked waiting for a frame that may never be published.
                eof_hub.signal.notify_all();
                let _ = reader.shutdown(Shutdown::Both);
            })
        {
            tracing::warn!(%error, "failed to spawn subscription reader");
            closed.store(true, Ordering::SeqCst);
            self.release(subscriber);
            let _ = stream.shutdown(Shutdown::Both);
            self.signal.notify_all();
            return;
        }

        let hub = Arc::clone(self);
        let writer_closed = Arc::clone(&closed);
        if let Err(error) = thread::Builder::new()
            .name("niri-xmb-subscribe".into())
            .spawn(move || {
                hub.run_writer(writer, writer_closed, subscriber);
            })
        {
            tracing::warn!(%error, "failed to spawn subscription writer");
            if !closed.swap(true, Ordering::SeqCst) {
                self.release(subscriber);
            }
            let _ = stream.shutdown(Shutdown::Both);
            self.signal.notify_all();
        }
    }

    fn run_writer(&self, writer: UnixStream, closed: Arc<AtomicBool>, subscriber: u64) {
        struct ShutdownOnDrop(UnixStream);
        impl Drop for ShutdownOnDrop {
            fn drop(&mut self) {
                let _ = self.0.shutdown(Shutdown::Both);
            }
        }

        // Shutting down the stream on every exit path unblocks the EOF reader
        // thread immediately even when the peer leaves its socket open.
        let mut writer = ShutdownOnDrop(writer);
        let _ = writer.0.set_write_timeout(Some(WRITE_TIMEOUT));
        let mut last_sent: u64 = 0;
        let mut last_gamepad_sent: u64 = 0;
        let mut last_popup_sent: u64 = 0;
        loop {
            // Collect every pending frame kind; snapshot, gamepad, and popup
            // have independent sequences so none can starve another.
            let pending: Vec<Arc<Published>> = {
                let mut guard = self.state.lock().unwrap();
                loop {
                    // The client hanging up wakes this too, so a writer
                    // whose connection is gone exits instead of parking
                    // here for a publish that may never come.
                    if closed.load(Ordering::SeqCst) || !guard.inputs.contains_key(&subscriber) {
                        return;
                    }
                    let mut pending = Vec::new();
                    if guard.sequence > last_sent
                        && let Some(latest) = guard.latest.as_ref()
                    {
                        pending.push(Arc::clone(latest));
                        last_sent = guard.sequence;
                    }
                    if guard.gamepad_sequence > last_gamepad_sent
                        && let Some(latest) = guard.latest_gamepad.as_ref()
                    {
                        pending.push(Arc::clone(latest));
                        last_gamepad_sent = guard.gamepad_sequence;
                    }
                    if guard.popup_sequence > last_popup_sent
                        && let Some(latest) = guard.latest_popup.as_ref()
                    {
                        pending.push(Arc::clone(latest));
                        last_popup_sent = guard.popup_sequence;
                    }
                    if let Some(input) = guard
                        .inputs
                        .get_mut(&subscriber)
                        .and_then(VecDeque::pop_front)
                    {
                        pending.push(input);
                    }
                    if !pending.is_empty() {
                        break pending;
                    }
                    guard = self
                        .signal
                        .wait(guard)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                }
            };
            for next in pending {
                match next.as_ref() {
                    Published::Snapshot { line } => {
                        if writer.0.write_all(line.as_bytes()).is_err() {
                            if !closed.swap(true, Ordering::SeqCst) {
                                self.release(subscriber);
                            }
                            return;
                        }
                    }
                    Published::Oversize => {
                        write_error(
                            &writer.0,
                            "frame_too_large",
                            &format!("snapshot frame exceeds {MAX_FRAME_BYTES} bytes"),
                            false,
                            &self.instance,
                        );
                        if !closed.swap(true, Ordering::SeqCst) {
                            self.release(subscriber);
                        }
                        return;
                    }
                }
            }
        }
    }

    fn release(&self, subscriber: u64) {
        self.state.lock().unwrap().inputs.remove(&subscriber);
    }

    pub fn subscriber_count(&self) -> usize {
        self.state.lock().unwrap().inputs.len()
    }
}

fn write_error(stream: &UnixStream, code: &str, message: &str, retryable: bool, instance: &str) {
    let line = serde_json::json!({
        "type": "error",
        "protocol": STREAM_PROTOCOL,
        "instance": instance,
        "code": code,
        "message": message,
        "retryable": retryable,
    })
    .to_string()
        + "\n";
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let mut stream = stream;
    let _ = stream.write_all(line.as_bytes());
}

/// Only the user running the daemon may subscribe.
///
/// `UnixStream::peer_cred` is still unstable, so this goes through rustix
/// rather than the hand-rolled `getsockopt` it replaced.
fn peer_uid_matches(stream: &UnixStream) -> bool {
    rustix::net::sockopt::socket_peercred(stream)
        .is_ok_and(|peer| peer.uid == rustix::process::geteuid())
}

fn generate_instance() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("{:x}-{:x}", std::process::id(), nanos)
}

/// Classification of a completed stream session for client reconnect control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamOutcome {
    /// At least one healthy non-error frame was delivered before disconnect.
    Delivered,
    /// Disconnected without a healthy frame or after a retryable error frame.
    RetryableDisconnect,
    /// Received a non-retryable error frame; do not reconnect.
    TerminalError,
    /// Standard output closed (`BrokenPipe`); exit cleanly.
    StdoutClosed,
}

/// Persistent generic client: one NDJSON frame per line on standard output.
///
/// Reconnects with bounded backoff while the daemon restarts and reports one
/// local connection frame per outage. Stops cleanly on terminal error frames
/// (`retryable: false`) or when stdout closes.
pub fn run_subscribe_client() {
    let mut delay = RECONNECT_MIN;
    let mut reported_outage = false;
    let stdout = std::io::stdout();
    loop {
        match UnixStream::connect(niri_xmb::paths::control_socket_path()) {
            Ok(stream) => {
                let outcome = {
                    let mut out = stdout.lock();
                    connect_and_stream_to(stream, &mut out, &mut reported_outage)
                };
                match outcome {
                    StreamOutcome::Delivered => {
                        delay = RECONNECT_MIN;
                        let mut out = stdout.lock();
                        if !report_outage_to(&mut out, &mut reported_outage, "daemon socket closed")
                        {
                            return;
                        }
                    }
                    StreamOutcome::RetryableDisconnect => {
                        let mut out = stdout.lock();
                        if !report_outage_to(&mut out, &mut reported_outage, "daemon socket closed")
                        {
                            return;
                        }
                    }
                    StreamOutcome::TerminalError | StreamOutcome::StdoutClosed => return,
                }
            }
            Err(error) => {
                let mut out = stdout.lock();
                if !report_outage_to(
                    &mut out,
                    &mut reported_outage,
                    &format!("daemon unreachable: {error}"),
                ) {
                    return;
                }
            }
        }
        thread::sleep(jittered(delay));
        delay = (delay * 5 / 2).min(RECONNECT_MAX);
    }
}

/// Add up to ten percent jitter so many clients do not retry in lockstep.
fn jittered(delay: Duration) -> Duration {
    let tenth = delay / 10;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|now| now.subsec_nanos())
        .unwrap_or_default();
    delay + tenth * (nanos % 100) / 100
}

fn write_stream_line(out: &mut impl Write, line: &str) -> std::io::Result<()> {
    out.write_all(line.as_bytes())?;
    out.flush()
}

fn connect_and_stream_to(
    stream: UnixStream,
    out: &mut impl Write,
    reported_outage: &mut bool,
) -> StreamOutcome {
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(_) => return StreamOutcome::RetryableDisconnect,
    };
    let _ = stream.set_read_timeout(None);
    let _ = writer.set_write_timeout(Some(Duration::from_secs(1)));
    if writer.write_all(b"subscribe 1\n").is_err() {
        return StreamOutcome::RetryableDisconnect;
    }
    let _ = writer.flush();
    // Keep the write half open. The server now reads one request line, and
    // its EOF watcher treats a read EOF as a disconnected subscriber; closing
    // this half after the request would kill the stream right after hello.
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let mut delivered_healthy = false;
    let mut saw_error = false;
    let mut terminal_error = false;
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if !line.ends_with('\n') {
                    // Drop a partial trailing line when the daemon disconnects
                    // mid-frame so the next connection frame stays valid NDJSON.
                    break;
                }
                if let Err(error) = write_stream_line(out, &line) {
                    if error.kind() == std::io::ErrorKind::BrokenPipe {
                        return StreamOutcome::StdoutClosed;
                    }
                    break;
                }
                match classify_frame(&line) {
                    FrameStatus::Healthy => {
                        if !delivered_healthy {
                            // A healthy frame marks the connection active
                            // again, so a later disconnect reports a fresh outage.
                            *reported_outage = false;
                            delivered_healthy = true;
                        }
                    }
                    FrameStatus::RetryableError => {
                        saw_error = true;
                    }
                    FrameStatus::TerminalError => {
                        saw_error = true;
                        terminal_error = true;
                    }
                    FrameStatus::Unknown => {}
                }
            }
        }
    }
    if terminal_error {
        StreamOutcome::TerminalError
    } else if delivered_healthy && !saw_error {
        StreamOutcome::Delivered
    } else {
        StreamOutcome::RetryableDisconnect
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameStatus {
    Healthy,
    RetryableError,
    TerminalError,
    Unknown,
}

fn classify_frame(line: &str) -> FrameStatus {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
        return FrameStatus::Unknown;
    };
    match value.get("type").and_then(serde_json::Value::as_str) {
        Some("error") => {
            if value
                .get("retryable")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
            {
                FrameStatus::RetryableError
            } else {
                FrameStatus::TerminalError
            }
        }
        Some(_) => FrameStatus::Healthy,
        None => FrameStatus::Unknown,
    }
}

fn format_outage_frame(reason: &str) -> String {
    serde_json::json!({
        "type": "connection",
        "protocol": STREAM_PROTOCOL,
        "connected": false,
        "reason": reason,
    })
    .to_string()
        + "\n"
}

fn report_outage_to(out: &mut impl Write, reported: &mut bool, reason: &str) -> bool {
    if *reported {
        return true;
    }
    *reported = true;
    let frame = format_outage_frame(reason);
    !matches!(
        write_stream_line(out, &frame),
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;

    fn hub() -> Arc<SubscriptionHub> {
        Arc::new(SubscriptionHub::new())
    }

    /// Attach through a socket pair and return a line reader over the client
    /// half. The reader must outlive every read so buffering is preserved.
    fn attach_pair(hub: &Arc<SubscriptionHub>) -> (UnixStream, impl FnMut() -> String + '_) {
        let (client, server) = UnixStream::pair().unwrap();
        hub.attach(server, STREAM_PROTOCOL);
        let mut reader = BufReader::new(client);
        (reader.get_ref().try_clone().unwrap(), move || {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            line
        })
    }

    /// Read frames, keeping the latest of each type, until `done`.
    fn read_until(
        read_frame: &mut impl FnMut() -> String,
        done: impl Fn(&HashMap<String, serde_json::Value>) -> bool,
    ) -> HashMap<String, serde_json::Value> {
        let mut frames = HashMap::new();
        while !done(&frames) {
            let frame: serde_json::Value = serde_json::from_str(&read_frame()).unwrap();
            frames.insert(frame["type"].as_str().unwrap().to_string(), frame);
        }
        frames
    }

    /// Read snapshots until `newest`. The writer may send any generation it
    /// sees between publishes, but never an older one after a newer one.
    fn read_until_generation(
        read_frame: &mut impl FnMut() -> String,
        newest: u64,
    ) -> serde_json::Value {
        let mut last = 0;
        loop {
            let frame: serde_json::Value = serde_json::from_str(&read_frame()).unwrap();
            assert_eq!(frame["type"], "snapshot");
            let generation = frame["generation"].as_u64().unwrap();
            assert!(generation > last, "{generation} after {last}");
            if generation == newest {
                return frame;
            }
            last = generation;
        }
    }

    #[test]
    fn subscriber_receives_hello_then_newest_snapshot() {
        let hub = hub();
        let (_client, mut read_frame) = attach_pair(&hub);
        hub.publish(9, 1, r#"{"generation":9}"#);
        hub.publish(10, 2, r#"{"generation":10}"#);

        let hello: serde_json::Value = serde_json::from_str(&read_frame()).unwrap();
        assert_eq!(hello["type"], "hello");
        assert_eq!(hello["protocol"], 1);
        assert_eq!(hello["schema"], 1);
        assert!(hello["instance"].is_string());

        let frame = read_until_generation(&mut read_frame, 10);
        assert_eq!(frame["epoch"], 2);
        assert_eq!(frame["snapshot"]["generation"], 10);
    }

    #[test]
    fn later_generations_replace_older_unsent_frames() {
        let hub = hub();
        let (_client, mut read_frame) = attach_pair(&hub);
        hub.publish(41, 0, r#"{}"#);
        hub.publish(42, 0, r#"{}"#);
        hub.publish(43, 0, r#"{}"#);

        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&read_frame()).unwrap()["type"],
            "hello"
        );
        read_until_generation(&mut read_frame, 43);
    }

    #[test]
    fn subscriber_receives_gamepad_frames_independent_of_snapshots() {
        let hub = hub();
        let (_client, mut read_frame) = attach_pair(&hub);
        hub.publish_gamepad(r#"{"live":[]}"#);
        hub.publish(7, 0, r#"{"generation":7}"#);
        hub.publish_gamepad(r#"{"live":[{"path":"/dev/input/event0"}]}"#);

        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&read_frame()).unwrap()["type"],
            "hello"
        );
        // Snapshot and gamepad sequences are independent: both newest
        // frames arrive, neither publish hides the other.
        let frames = read_until(&mut read_frame, |frames| {
            frames.contains_key("snapshot")
                && frames
                    .get("gamepad")
                    .is_some_and(|frame| frame["sequence"] == 2)
        });
        let gamepad = &frames["gamepad"];
        assert_eq!(gamepad["gamepad"]["live"][0]["path"], "/dev/input/event0");
    }

    #[test]
    fn subscriber_receives_popup_frames_independent_of_snapshots_and_gamepad() {
        let hub = hub();
        let (_client, mut read_frame) = attach_pair(&hub);
        hub.publish(7, 0, r#"{"generation":7}"#);
        hub.publish_gamepad(r#"{"live":[]}"#);
        hub.publish_popup(r#"{"visible":false,"mode":"hidden","selection":null}"#);
        hub.publish_popup(
            r#"{"visible":true,"mode":"manual","selection":{"output":"DP-1","workspace_id":1,"window_id":42}}"#,
        );

        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&read_frame()).unwrap()["type"],
            "hello"
        );
        let frames = read_until(&mut read_frame, |frames| {
            frames.contains_key("snapshot")
                && frames.contains_key("gamepad")
                && frames
                    .get("popup")
                    .is_some_and(|frame| frame["sequence"] == 2)
        });
        let popup = &frames["popup"];
        assert_eq!(popup["protocol"], STREAM_PROTOCOL);
        assert!(popup["instance"].is_string());
        assert_eq!(popup["popup"]["visible"], true);
        assert_eq!(popup["popup"]["mode"], "manual");
        assert_eq!(popup["popup"]["selection"]["window_id"], 42);
    }

    #[test]
    fn unsupported_version_gets_structured_error() {
        let hub = hub();
        let (client, server) = UnixStream::pair().unwrap();
        hub.attach(server, 99);

        let frame: serde_json::Value = serde_json::from_str(&read_one_line(client)).unwrap();
        assert_eq!(frame["type"], "error");
        assert_eq!(frame["code"], "unsupported_protocol");
        assert_eq!(frame["retryable"], false);
    }

    #[test]
    fn oversized_snapshot_reports_frame_too_large_and_shuts_down_stream() {
        let hub = hub();
        let (client, server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        hub.attach(server, STREAM_PROTOCOL);
        let mut reader = BufReader::new(client);

        let body = format!("\"{}\"", "x".repeat(MAX_FRAME_BYTES));
        hub.publish(1, 0, &body);

        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&line).unwrap()["type"],
            "hello"
        );
        line.clear();
        reader.read_line(&mut line).unwrap();
        let frame: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(frame["type"], "error");
        assert_eq!(frame["code"], "frame_too_large");

        // Even while the client keeps its handle open, the server must shut down
        // the stream so the client sees EOF and the subscriber slot is freed.
        line.clear();
        assert_eq!(
            reader.read_line(&mut line).unwrap(),
            0,
            "oversized frame must close the stream promptly"
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while hub.subscriber_count() != 0 && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(hub.subscriber_count(), 0);
    }

    #[test]
    fn failed_writes_release_the_subscriber_slot() {
        let hub = hub();
        assert_eq!(hub.subscriber_count(), 0);
        let (mut client, server) = UnixStream::pair().unwrap();
        hub.attach(server, STREAM_PROTOCOL);
        hub.publish(1, 0, r#"{}"#);

        let mut line = String::new();
        BufRead::read_line(&mut BufReader::new(&mut client), &mut line).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&line).unwrap()["type"],
            "hello"
        );
        // Dropping the only client handle makes further writes fail, which is
        // how a local socket reports a vanished subscriber.
        drop(client);
        for generation in 2.. {
            hub.publish(generation, 0, r#"{}"#);
            if hub.subscriber_count() == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
            assert!(generation < 100, "subscriber slot was never released");
        }
        assert_eq!(hub.subscriber_count(), 0);
    }

    /// A subscriber that hangs up while the daemon is idle must not keep its
    /// slot. run_writer is blocked on the condvar in that state, so only the
    /// read side can notice.
    #[test]
    fn a_disconnected_subscriber_releases_its_slot_without_a_publish() {
        let hub = hub();
        let (client, server) = UnixStream::pair().unwrap();
        hub.attach(server, STREAM_PROTOCOL);
        assert_eq!(hub.subscriber_count(), 1);

        // The client goes away, and nothing is ever published afterwards.
        drop(client);

        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while hub.subscriber_count() != 0 && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            hub.subscriber_count(),
            0,
            "an idle daemon must still reclaim the slot of a client that hung up"
        );
    }

    fn read_one_line(mut stream: UnixStream) -> String {
        let mut line = String::new();
        BufReader::new(Read::by_ref(&mut stream))
            .read_line(&mut line)
            .unwrap();
        line
    }

    /// Hand-escaping covered backslash and quote only, so a control character
    /// in an error message produced a frame the client could not parse.
    #[test]
    fn error_frames_escape_control_characters() {
        let (client, server) = UnixStream::pair().unwrap();
        write_error(
            &server,
            "bad_request",
            "line one\nline two\ttabbed \u{1} and a \"quote\" and a \\ backslash",
            true,
            "test-instance",
        );
        drop(server);

        let mut raw = String::new();
        {
            let mut client = client;
            client.read_to_string(&mut raw).unwrap();
        }
        let frame: serde_json::Value =
            serde_json::from_str(raw.trim()).expect("error frame must be valid JSON");
        assert_eq!(frame["type"], "error");
        assert_eq!(frame["code"], "bad_request");
        assert_eq!(frame["retryable"], true);
        assert_eq!(
            frame["message"],
            "line one\nline two\ttabbed \u{1} and a \"quote\" and a \\ backslash"
        );
    }

    /// A writer parked waiting for a frame must exit when its client hangs
    /// up. It used to stay parked forever, leaking one thread per connection.
    #[test]
    fn a_disconnected_subscriber_does_not_leave_its_writer_parked() {
        let hub = Arc::new(SubscriptionHub::new());
        let before = thread_count();

        for _ in 0..8 {
            let (client, server) = UnixStream::pair().unwrap();
            hub.attach(server, STREAM_PROTOCOL);
            // Let the writer reach the condvar and park BEFORE hanging up.
            // Dropping immediately lets it see `closed` on its first check,
            // which never exercises the wake and hides the leak.
            thread::sleep(Duration::from_millis(60));
            drop(client);
        }

        // Slots come back...
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while hub.subscriber_count() != 0 && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(hub.subscriber_count(), 0);

        // ...and so do the threads, without anything being published.
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while thread_count() > before + 2 && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        let after = thread_count();
        assert!(
            after <= before + 2,
            "writer threads leaked: {before} before, {after} after eight connect/disconnect cycles"
        );
    }

    /// A title-only change moves content_revision and deliberately leaves
    /// generation alone. Freshness used to key on generation, so the frame was
    /// silently never sent. Read with a timeout so a regression fails rather
    /// than hangs.
    #[test]
    fn a_title_only_publish_reaches_a_subscriber() {
        use std::io::BufRead;

        let hub = Arc::new(SubscriptionHub::new());
        let (client, server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        hub.attach(server, STREAM_PROTOCOL);

        let mut reader = std::io::BufReader::new(client);
        let mut hello = String::new();
        reader.read_line(&mut hello).expect("hello frame");
        assert!(hello.contains("\"type\":\"hello\""), "{hello}");

        hub.publish(7, 0, r#"{"generation":7,"content_revision":1}"#);
        let mut first = String::new();
        assert!(
            reader.read_line(&mut first).unwrap_or(0) > 0,
            "the first snapshot frame must arrive"
        );

        // Same generation, higher content_revision: the title-only case.
        hub.publish(7, 0, r#"{"generation":7,"content_revision":2}"#);
        let mut second = String::new();
        let read = reader.read_line(&mut second).unwrap_or(0);
        assert!(
            read > 0,
            "a title-only publish at an unchanged generation must still be delivered"
        );
        assert!(
            second.contains("\"content_revision\":2"),
            "expected the newer revision, got: {second}"
        );
    }

    // Delay writer startup until the burst is queued. This makes overflow
    // deterministic without depending on socket buffer sizes or thread timing.
    fn start_input_reader(hub: &Arc<SubscriptionHub>, subscriber: u64) -> BufReader<UnixStream> {
        let (client, server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let hub = Arc::clone(hub);
        thread::spawn(move || hub.run_writer(server, Arc::new(AtomicBool::new(false)), subscriber));
        BufReader::new(client)
    }

    fn read_json(reader: &mut BufReader<UnixStream>) -> serde_json::Value {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        serde_json::from_str(&line).unwrap()
    }

    #[test]
    fn input_fifo_keeps_order_repeated_verbs_and_independent_subscribers() {
        use crate::config::PopupVerb;
        let hub = hub();
        let first = hub.register().unwrap();
        hub.publish_input(PopupVerb::Confirm, 42);
        let second = hub.register().unwrap();
        hub.publish_input(PopupVerb::Confirm, 42);
        hub.publish_input(PopupVerb::Close, 43);
        hub.publish(7, 0, "{}");
        hub.publish_gamepad("{}");
        for (subscriber, expected) in [(first, vec![1, 2, 3]), (second, vec![2, 3])] {
            let mut reader = start_input_reader(&hub, subscriber);
            let mut inputs = Vec::new();
            let mut kinds = Vec::new();
            for _ in 0..expected.len() + 2 {
                let frame = read_json(&mut reader);
                if frame["type"] == "verb" {
                    inputs.push(frame);
                } else {
                    kinds.push(frame["type"].clone());
                }
            }
            assert!(kinds.contains(&serde_json::json!("snapshot")));
            assert!(kinds.contains(&serde_json::json!("gamepad")));
            assert_eq!(
                inputs
                    .iter()
                    .map(|frame| frame["seq"].as_u64().unwrap())
                    .collect::<Vec<_>>(),
                expected
            );
            for frame in inputs {
                let seq = frame["seq"].as_u64().unwrap();
                assert_eq!(
                    frame,
                    serde_json::json!({"type": "verb", "verb": if seq == 3 { "close" } else { "confirm" }, "seq": seq, "window": if seq == 3 { 43 } else { 42 }})
                );
            }
            hub.release(subscriber);
            hub.signal.notify_all();
        }
    }

    #[test]
    fn input_fifo_drops_only_the_oldest_at_33_per_subscriber() {
        use crate::config::PopupVerb;
        let hub = hub();
        let first = hub.register().unwrap();
        for _ in 0..32 {
            hub.publish_input(PopupVerb::Confirm, 42);
        }
        let second = hub.register().unwrap();
        hub.publish_input(PopupVerb::Close, 42);
        let mut reader = start_input_reader(&hub, first);
        for seq in 2..=33 {
            let frame = read_json(&mut reader);
            assert_eq!(frame["seq"], seq);
            assert_eq!(frame["verb"], if seq == 33 { "close" } else { "confirm" });
        }
        let mut other = start_input_reader(&hub, second);
        assert_eq!(read_json(&mut other)["seq"], 33);
        hub.release(first);
        hub.release(second);
        hub.signal.notify_all();
    }

    /// Threads in this process, read from /proc.
    fn thread_count() -> usize {
        std::fs::read_dir("/proc/self/task")
            .map(|entries| entries.count())
            .unwrap_or(0)
    }

    #[test]
    fn outage_frame_serializes_control_characters_as_valid_ndjson() {
        let mut out = Vec::new();
        let mut reported = false;
        assert!(report_outage_to(
            &mut out,
            &mut reported,
            "line1\nline2\t\"quoted\"\\\u{0007}"
        ));
        assert!(reported);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().count(), 1);
        let frame: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(frame["type"], "connection");
        assert_eq!(frame["connected"], false);
        assert_eq!(frame["reason"], "line1\nline2\t\"quoted\"\\\u{0007}");
    }

    #[test]
    fn client_distinguishes_terminal_retryable_healthy_and_broken_pipe() {
        struct BrokenPipeWriter;
        impl Write for BrokenPipeWriter {
            fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "pipe closed",
                ))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        // Terminal error right after hello (e.g. oversize snapshot) stops reconnects.
        let (client, mut server) = UnixStream::pair().unwrap();
        let writer_thread = thread::spawn(move || {
            let mut req = String::new();
            let _ = BufReader::new(&mut server).read_line(&mut req);
            let _ = server.write_all(
                b"{\"type\":\"hello\",\"protocol\":1,\"schema\":1,\"instance\":\"i\"}\n\
                  {\"type\":\"error\",\"protocol\":1,\"instance\":\"i\",\"code\":\"frame_too_large\",\"message\":\"too big\",\"retryable\":false}\n",
            );
        });
        let mut out = Vec::new();
        let mut reported = true;
        assert_eq!(
            connect_and_stream_to(client, &mut out, &mut reported),
            StreamOutcome::TerminalError
        );
        writer_thread.join().unwrap();

        // Retryable error (subscriber_limit) does not count as Delivered and keeps backoff.
        let (client, mut server) = UnixStream::pair().unwrap();
        let writer_thread = thread::spawn(move || {
            let mut req = String::new();
            let _ = BufReader::new(&mut server).read_line(&mut req);
            let _ = server.write_all(
                b"{\"type\":\"error\",\"protocol\":1,\"instance\":\"i\",\"code\":\"subscriber_limit\",\"message\":\"full\",\"retryable\":true}\n",
            );
        });
        let mut out = Vec::new();
        let mut reported = true;
        assert_eq!(
            connect_and_stream_to(client, &mut out, &mut reported),
            StreamOutcome::RetryableDisconnect
        );
        assert!(reported, "retryable error must not clear reported_outage");
        writer_thread.join().unwrap();

        // BrokenPipe on stdout returns StdoutClosed cleanly without panicking.
        let (client, mut server) = UnixStream::pair().unwrap();
        let writer_thread = thread::spawn(move || {
            let mut req = String::new();
            let _ = BufReader::new(&mut server).read_line(&mut req);
            let _ = server.write_all(
                b"{\"type\":\"hello\",\"protocol\":1,\"schema\":1,\"instance\":\"i\"}\n",
            );
        });
        let mut reported = false;
        assert_eq!(
            connect_and_stream_to(client, &mut BrokenPipeWriter, &mut reported),
            StreamOutcome::StdoutClosed
        );
        writer_thread.join().unwrap();
    }

    #[test]
    fn connect_and_stream_drops_truncated_frame_without_corrupting_outage_ndjson() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let writer_thread = thread::spawn(move || {
            let mut req = String::new();
            let _ = BufReader::new(&mut server).read_line(&mut req);
            let _ = server.write_all(
                b"{\"type\":\"hello\",\"protocol\":1,\"schema\":1,\"instance\":\"i\"}\n\
                  {\"type\":\"snapshot\",\"partial\":",
            );
        });
        let mut out = Vec::new();
        let mut reported = false;
        assert_eq!(
            connect_and_stream_to(client, &mut out, &mut reported),
            StreamOutcome::Delivered
        );
        writer_thread.join().unwrap();

        assert!(report_outage_to(
            &mut out,
            &mut reported,
            "daemon socket closed"
        ));
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let first: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        let second: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(first["type"], "hello");
        assert_eq!(second["type"], "connection");
        assert_eq!(second["connected"], false);
    }
}
