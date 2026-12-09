use crate::subscribe::SubscriptionHub;
use crate::wake::{WakeHandle, WakePipe};
use anyhow::{Context, Result, bail};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TrySendError, bounded};
pub use niri_xmb::control_protocol::{
    CLIENT_IO_TIMEOUT, ControlCommand, DAEMON_REPLY_TIMEOUT, DROP_ACTION_BUDGET,
    DROP_CONFIRM_TIMEOUT, parse_command, send,
};
pub use niri_xmb::paths::control_socket_path as socket_path;
use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;
use rustix::time::Timespec;
use std::fs::{File, OpenOptions, Permissions};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Instant;

const MAX_REQUEST_BYTES: usize = 4096;
const CLIENT_WORKERS: usize = 4;
const CLIENT_QUEUE_CAPACITY: usize = 16;

pub struct ControlRequest {
    pub command: ControlCommand,
    pub reply: Sender<String>,
}

/// Exclusive advisory lock proving this process owns the daemon slot before any
/// Wayland, gamepad, virtual-keyboard, or mirror side effects start.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

/// Owns the pathname and worker threads for one bound control socket.
///
/// The identity check prevents an old daemon from removing a socket that was
/// replaced after external interference. `_instance_lock` is declared last so
/// Rust releases the lock only after threads join and the socket is unlinked.
pub struct ControlServer {
    path: PathBuf,
    device: u64,
    inode: u64,
    shutdown: Arc<AtomicBool>,
    shutdown_wake: WakeHandle,
    listener_handle: Option<thread::JoinHandle<()>>,
    worker_handles: Vec<thread::JoinHandle<()>>,
    _instance_lock: InstanceLock,
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        self.shutdown_wake.wake();
        if let Some(handle) = self.listener_handle.take() {
            let _ = handle.join();
        }
        for handle in self.worker_handles.drain(..) {
            let _ = handle.join();
        }
        let matches_bound_socket = std::fs::symlink_metadata(&self.path).is_ok_and(|metadata| {
            metadata.file_type().is_socket()
                && metadata.dev() == self.device
                && metadata.ino() == self.inode
        });
        if matches_bound_socket
            && let Err(error) = std::fs::remove_file(&self.path)
            && error.kind() != ErrorKind::NotFound
        {
            tracing::debug!(%error, path = %self.path.display(), "failed to remove control socket");
        }
    }
}

/// The version this binary reports, matching `niri-xmb --version`.
pub fn daemon_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// A content hash of the running executable, used to tell two daemons built
/// from different sources apart when they share a version number.
///
/// The value is computed once and cached. Callers that may outlive an install
/// (the daemon) read it at startup so a later in-place replacement cannot
/// rewrite the identity of the process that is already running.
pub fn daemon_build_id() -> &'static str {
    static BUILD_ID: OnceLock<String> = OnceLock::new();
    BUILD_ID.get_or_init(|| {
        let Ok(executable) = std::env::current_exe() else {
            return "unknown".into();
        };
        let Ok(file) = File::open(executable) else {
            return "unknown".into();
        };
        match hash_reader_64(file) {
            Ok(hash) => format!("{hash:016x}"),
            Err(_) => "unknown".into(),
        }
    })
}

/// Stream a reader through 4 independent 64-bit mixing lanes so startup build
/// identity hashing avoids allocating the full binary in RAM or serializing on
/// a byte-by-byte multiply chain.
fn hash_reader_64(mut reader: impl Read) -> std::io::Result<u64> {
    const P1: u64 = 0x9e37_79b1_85eb_ca87;
    const P2: u64 = 0xc2b2_ae3d_27d4_eb4f;
    const P3: u64 = 0x1656_67b1_9e37_79f9;
    const P4: u64 = 0x85eb_ca77_c2b2_ae63;

    let mut s0: u64 = 0xcbf2_9ce4_8422_2325;
    let mut s1: u64 = s0 ^ P1;
    let mut s2: u64 = s0 ^ P2;
    let mut s3: u64 = s0 ^ P3;
    let mut total_len: u64 = 0;

    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        total_len = total_len.wrapping_add(n as u64);
        let slice = &buf[..n];
        let (chunks, rem) = slice.as_chunks::<32>();
        for chunk in chunks {
            let w0 = u64::from_le_bytes(chunk[0..8].try_into().unwrap());
            let w1 = u64::from_le_bytes(chunk[8..16].try_into().unwrap());
            let w2 = u64::from_le_bytes(chunk[16..24].try_into().unwrap());
            let w3 = u64::from_le_bytes(chunk[24..32].try_into().unwrap());
            s0 = (s0 ^ w0).wrapping_mul(P1).rotate_left(31);
            s1 = (s1 ^ w1).wrapping_mul(P2).rotate_left(29);
            s2 = (s2 ^ w2).wrapping_mul(P3).rotate_left(27);
            s3 = (s3 ^ w3).wrapping_mul(P4).rotate_left(23);
        }
        for &byte in rem {
            s0 = (s0 ^ u64::from(byte)).wrapping_mul(P1);
        }
    }

    let mut acc = s0
        ^ s1.rotate_left(13)
        ^ s2.rotate_left(29)
        ^ s3.rotate_left(47)
        ^ total_len.wrapping_mul(P2);
    acc ^= acc >> 33;
    acc = acc.wrapping_mul(0xff51_afd7_ed55_8ccd);
    acc ^= acc >> 33;
    acc = acc.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    acc ^= acc >> 33;
    Ok(acc)
}

pub fn lock_instance_default() -> Result<InstanceLock> {
    lock_instance(&socket_path())
}

pub fn serve_with_subscriptions(
    instance_lock: InstanceLock,
    request_tx: Sender<ControlRequest>,
    wake: WakeHandle,
    subscriptions: Arc<SubscriptionHub>,
) -> Result<ControlServer> {
    serve_at_with_lock(
        socket_path(),
        instance_lock,
        request_tx,
        wake,
        Some(subscriptions),
    )
}

#[cfg(test)]
fn serve_at(
    path: PathBuf,
    request_tx: Sender<ControlRequest>,
    wake: WakeHandle,
    subscriptions: Option<Arc<SubscriptionHub>>,
) -> Result<ControlServer> {
    let instance_lock = lock_instance(&path)?;
    serve_at_with_lock(path, instance_lock, request_tx, wake, subscriptions)
}

fn serve_at_with_lock(
    path: PathBuf,
    instance_lock: InstanceLock,
    request_tx: Sender<ControlRequest>,
    wake: WakeHandle,
    subscriptions: Option<Arc<SubscriptionHub>>,
) -> Result<ControlServer> {
    let listener = bind_listener(&path)?;
    listener
        .set_nonblocking(true)
        .context("failed to configure control listener")?;
    let metadata = std::fs::symlink_metadata(&path)
        .with_context(|| format!("failed to inspect {}", path.display()))?;
    let shutdown_pipe = Arc::new(WakePipe::new()?);
    let shutdown = Arc::new(AtomicBool::new(false));
    let mut server = ControlServer {
        path: path.clone(),
        device: metadata.dev(),
        inode: metadata.ino(),
        shutdown: Arc::clone(&shutdown),
        shutdown_wake: shutdown_pipe.handle(),
        listener_handle: None,
        worker_handles: Vec::with_capacity(CLIENT_WORKERS),
        _instance_lock: instance_lock,
    };
    std::fs::set_permissions(&path, Permissions::from_mode(0o600))
        .with_context(|| format!("failed to protect {}", path.display()))?;

    let (client_tx, client_rx) = bounded::<UnixStream>(CLIENT_QUEUE_CAPACITY);
    for index in 0..CLIENT_WORKERS {
        let request_tx = request_tx.clone();
        let wake = wake.clone();
        let subscriptions = subscriptions.clone();
        let client_rx = client_rx.clone();
        let shutdown = Arc::clone(&shutdown);
        let shutdown_pipe = Arc::clone(&shutdown_pipe);
        let handle = thread::Builder::new()
            .name(format!("niri-xmb-control-{index}"))
            .spawn(move || {
                client_worker(
                    client_rx,
                    request_tx,
                    wake,
                    subscriptions,
                    shutdown,
                    shutdown_pipe,
                );
            })?;
        server.worker_handles.push(handle);
    }

    let listener_handle = thread::Builder::new()
        .name("niri-xmb-control-listener".into())
        .spawn(move || listener_loop(listener, client_tx, shutdown_pipe, shutdown))?;
    server.listener_handle = Some(listener_handle);
    Ok(server)
}

fn listener_loop(
    listener: UnixListener,
    client_tx: Sender<UnixStream>,
    shutdown_pipe: Arc<WakePipe>,
    shutdown: Arc<AtomicBool>,
) {
    while !shutdown.load(Ordering::Acquire) {
        let listener_fd = listener.as_fd();
        let shutdown_fd = shutdown_pipe.as_fd();
        let mut fds = [
            PollFd::new(&listener_fd, PollFlags::IN),
            PollFd::new(&shutdown_fd, PollFlags::IN),
        ];
        match poll(&mut fds, None) {
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            Err(error) => {
                tracing::warn!(%error, "control socket poll failed");
                break;
            }
        }
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        if fds[1].revents().contains(PollFlags::IN) {
            shutdown_pipe.drain();
        }
        if fds[0].revents().contains(PollFlags::IN) {
            loop {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        match client_tx.try_send(stream) {
                            Ok(()) => {}
                            Err(TrySendError::Full(mut stream)) => {
                                configure_stream(&stream);
                                let _ = stream.write_all(b"error: daemon busy\n");
                            }
                            Err(TrySendError::Disconnected(_)) => return,
                        }
                    }
                    Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(error) => {
                        tracing::warn!(%error, "failed to accept control client");
                        break;
                    }
                }
            }
        }
    }
}

pub fn lock_instance(socket_path: &Path) -> Result<InstanceLock> {
    let lock_path = socket_path.with_extension("lock");
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&lock_path)
        .with_context(|| format!("failed to open instance lock {}", lock_path.display()))?;
    file.set_permissions(Permissions::from_mode(0o600))
        .with_context(|| format!("failed to protect instance lock {}", lock_path.display()))?;
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result == 0 {
        Ok(InstanceLock { _file: file })
    } else {
        let error = std::io::Error::last_os_error();
        if error.kind() == ErrorKind::WouldBlock {
            bail!(
                "niri-xmb daemon is already running ({})",
                socket_path.display()
            );
        }
        Err(error).with_context(|| format!("failed to lock {}", lock_path.display()))
    }
}

/// True when the advisory instance lock for `socket_path` is not currently held
/// by another process.
pub fn instance_lock_free(socket_path: &Path) -> bool {
    let lock_path = socket_path.with_extension("lock");
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&lock_path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return true,
        Err(_) => return false,
    };
    unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
}

/// True when the previous daemon has both unlinked its control socket and
/// released its instance lock.
pub fn daemon_ownership_released(socket_path: &Path) -> bool {
    !socket_path.exists() && instance_lock_free(socket_path)
}

fn bind_listener(path: &Path) -> Result<UnixListener> {
    for _ in 0..3 {
        match UnixListener::bind(path) {
            Ok(listener) => return Ok(listener),
            Err(error) if error.kind() == ErrorKind::AddrInUse => {}
            Err(error) => {
                return Err(error).with_context(|| format!("failed to bind {}", path.display()));
            }
        }

        let metadata = match std::fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("failed to inspect {}", path.display()));
            }
        };
        if !metadata.file_type().is_socket() {
            bail!(
                "refusing to replace non-socket control path {}",
                path.display()
            );
        }

        match UnixStream::connect(path) {
            Ok(_) => bail!("niri-xmb daemon is already running ({})", path.display()),
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::ConnectionRefused | ErrorKind::NotFound
                ) =>
            {
                match std::fs::remove_file(path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => {
                        return Err(error).with_context(|| {
                            format!("failed to remove stale control socket {}", path.display())
                        });
                    }
                }
            }
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("cannot verify existing control socket {}", path.display())
                });
            }
        }
    }
    bail!("failed to claim control socket {}", path.display())
}

fn client_worker(
    client_rx: Receiver<UnixStream>,
    request_tx: Sender<ControlRequest>,
    wake: WakeHandle,
    subscriptions: Option<Arc<SubscriptionHub>>,
    shutdown: Arc<AtomicBool>,
    shutdown_pipe: Arc<WakePipe>,
) {
    while let Ok(mut stream) = client_rx.recv() {
        configure_stream(&stream);
        if shutdown.load(Ordering::Acquire) {
            let _ = stream.write_all(b"error: daemon unavailable\n");
            continue;
        }
        if let Err(error) = handle_client(
            &mut stream,
            &request_tx,
            &wake,
            subscriptions.as_ref(),
            &shutdown,
            &shutdown_pipe,
        ) {
            tracing::debug!(%error, "control client failed");
        }
    }
}

fn configure_stream(stream: &UnixStream) {
    if let Err(error) = stream.set_read_timeout(Some(CLIENT_IO_TIMEOUT)) {
        tracing::debug!(%error, "failed to set control read timeout");
    }
    if let Err(error) = stream.set_write_timeout(Some(CLIENT_IO_TIMEOUT)) {
        tracing::debug!(%error, "failed to set control write timeout");
    }
}

fn handle_client(
    stream: &mut UnixStream,
    request_tx: &Sender<ControlRequest>,
    wake: &WakeHandle,
    subscriptions: Option<&Arc<SubscriptionHub>>,
    shutdown: &AtomicBool,
    shutdown_pipe: &WakePipe,
) -> Result<()> {
    let input = match read_request(stream, shutdown, shutdown_pipe) {
        Ok(input) => input,
        Err(error) => {
            let response = if error.kind() == ErrorKind::ConnectionAborted {
                "error: daemon unavailable\n"
            } else if error.kind() == ErrorKind::InvalidData {
                "error: request too large or invalid\n"
            } else if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) {
                "error: request timeout\n"
            } else {
                "error: failed to read request\n"
            };
            let _ = stream.write_all(response.as_bytes());
            return Err(error).context("failed to read control request");
        }
    };
    let command = match parse_command(&input) {
        Ok(command) => command,
        Err(response) => {
            stream.write_all(response.as_bytes())?;
            return Ok(());
        }
    };

    if shutdown.load(Ordering::Acquire) {
        stream.write_all(b"error: daemon unavailable\n")?;
        return Ok(());
    }

    // A subscription never returns to the request/reply path: the connection
    // becomes a one-way frame stream owned by the hub.
    if let ControlCommand::Subscribe { version } = command {
        return match subscriptions {
            Some(hub) => {
                hub.attach(stream.try_clone()?, version);
                Ok(())
            }
            None => {
                stream.write_all(b"error: subscriptions unavailable\n")?;
                Ok(())
            }
        };
    }

    let (reply_tx, reply_rx) = bounded(1);
    if request_tx
        .send(ControlRequest {
            command,
            reply: reply_tx,
        })
        .is_err()
    {
        stream.write_all(b"error: daemon unavailable\n")?;
        return Ok(());
    }
    wake.wake();
    let response = match reply_rx.recv_timeout(DAEMON_REPLY_TIMEOUT) {
        Ok(response) => response,
        Err(RecvTimeoutError::Disconnected) => "error: daemon unavailable\n".into(),
        Err(RecvTimeoutError::Timeout) => "error: daemon timeout\n".into(),
    };
    stream.write_all(response.as_bytes())?;
    Ok(())
}

fn read_request(
    stream: &mut UnixStream,
    shutdown: &AtomicBool,
    shutdown_pipe: &WakePipe,
) -> std::io::Result<String> {
    let deadline = Instant::now() + CLIENT_IO_TIMEOUT;
    let mut bytes = Vec::with_capacity(128);
    let mut chunk = [0u8; 256];
    // Read one line instead of waiting for the peer to close its write half.
    // A subscriber keeps that half open for the life of the stream, and the
    // subscription's EOF watcher treats a read EOF as a disconnect. Polling
    // alongside the server shutdown pipe lets idle clients fail fast on exit.
    loop {
        if shutdown.load(Ordering::Acquire) {
            return Err(std::io::Error::new(
                ErrorKind::ConnectionAborted,
                "control server shutting down",
            ));
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(std::io::Error::new(
                ErrorKind::TimedOut,
                "control request timed out",
            ));
        }
        let remaining = deadline - now;
        let timeout = Timespec {
            tv_sec: remaining.as_secs().try_into().unwrap_or(i64::MAX),
            tv_nsec: remaining.subsec_nanos().into(),
        };
        let stream_fd = stream.as_fd();
        let shutdown_fd = shutdown_pipe.as_fd();
        let mut fds = [
            PollFd::new(&stream_fd, PollFlags::IN),
            PollFd::new(&shutdown_fd, PollFlags::IN),
        ];
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    ErrorKind::TimedOut,
                    "control request timed out",
                ));
            }
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            Err(error) => return Err(std::io::Error::from_raw_os_error(error.raw_os_error())),
        }
        if shutdown.load(Ordering::Acquire) {
            return Err(std::io::Error::new(
                ErrorKind::ConnectionAborted,
                "control server shutting down",
            ));
        }
        if !fds[0]
            .revents()
            .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR)
        {
            continue;
        }
        let remaining_cap = (MAX_REQUEST_BYTES + 1).saturating_sub(bytes.len());
        let to_read = remaining_cap.min(chunk.len());
        let read = match stream.read(&mut chunk[..to_read]) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if let Some(newline) = chunk[..read].iter().position(|&byte| byte == b'\n') {
            bytes.extend_from_slice(&chunk[..=newline]);
            break;
        }
        bytes.extend_from_slice(&chunk[..read]);
        if bytes.len() > MAX_REQUEST_BYTES {
            return Err(std::io::Error::new(
                ErrorKind::InvalidData,
                "control request exceeds size limit",
            ));
        }
    }
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "control request exceeds size limit",
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| std::io::Error::new(ErrorKind::InvalidData, "control request is not UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::SocketTestDir;
    use crate::wake::WakePipe;
    use crossbeam_channel::unbounded;
    use std::io::BufRead;
    use std::time::Duration;

    struct TestDir(SocketTestDir);

    impl TestDir {
        fn new() -> Self {
            Self(SocketTestDir::new("ipc"))
        }

        fn socket(&self) -> PathBuf {
            self.0.join("control.sock")
        }
    }

    fn raw_request(path: &Path, request: &[u8]) -> String {
        let mut stream = UnixStream::connect(path).unwrap();
        stream.write_all(request).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn active_socket_cannot_be_taken_over() {
        let directory = TestDir::new();
        let path = directory.socket();
        let first = bind_listener(&path).expect("bind initial control listener");

        let error = bind_listener(&path).unwrap_err();

        assert!(error.to_string().contains("already running"));
        drop(first);
    }

    #[test]
    fn instance_lock_prevents_concurrent_start() {
        let directory = TestDir::new();
        let path = directory.socket();
        let first = lock_instance(&path).unwrap();

        let error = lock_instance(&path).unwrap_err();

        assert!(error.to_string().contains("already running"));
        drop(first);
        assert!(lock_instance(&path).is_ok());
    }

    #[test]
    fn stale_socket_is_removed_before_bind() {
        let directory = TestDir::new();
        let path = directory.socket();
        let stale = UnixListener::bind(&path).expect("bind stale socket");
        drop(stale);

        let listener = bind_listener(&path).unwrap();

        assert!(path.exists());
        drop(listener);
    }

    #[test]
    fn non_socket_path_is_not_removed() {
        let directory = TestDir::new();
        let path = directory.socket();
        std::fs::write(&path, "keep").unwrap();

        let error = bind_listener(&path).expect_err("non-socket path must not be replaced");

        assert!(error.to_string().contains("non-socket"));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "keep");
    }

    #[test]
    fn stalled_client_does_not_block_next_request() {
        let directory = TestDir::new();
        let path = directory.socket();
        let (request_tx, request_rx) = unbounded();
        let wake = WakePipe::new().unwrap();
        let _server =
            serve_at(path.clone(), request_tx, wake.handle(), None).expect("start control server");
        let _stalled = UnixStream::connect(&path).unwrap();

        let requester = thread::spawn({
            let path = path.clone();
            move || raw_request(&path, b"status")
        });
        let request = request_rx.recv_timeout(Duration::from_millis(500)).unwrap();
        assert_eq!(request.command, ControlCommand::Status);
        request.reply.send("ok\n".into()).unwrap();

        assert_eq!(requester.join().unwrap(), "ok\n");
    }

    #[test]
    fn oversized_request_is_rejected_without_dispatch() {
        let directory = TestDir::new();
        let path = directory.socket();
        let (request_tx, request_rx) = unbounded();
        let wake = WakePipe::new().unwrap();
        let _server =
            serve_at(path.clone(), request_tx, wake.handle(), None).expect("start control server");

        let response = raw_request(&path, &vec![b'x'; MAX_REQUEST_BYTES + 1]);

        assert_eq!(response, "error: request too large or invalid\n");
        assert!(request_rx.try_recv().is_err());
    }

    #[test]
    fn dropping_control_server_joins_threads_and_removes_socket() {
        let directory = TestDir::new();
        let path = directory.socket();
        let (request_tx, request_rx) = unbounded();
        let wake = WakePipe::new().unwrap();
        let server =
            serve_at(path.clone(), request_tx, wake.handle(), None).expect("start control server");

        let requester = thread::spawn({
            let path = path.clone();
            move || raw_request(&path, b"status")
        });
        let request = request_rx.recv_timeout(Duration::from_millis(500)).unwrap();
        request.reply.send("ok\n".into()).unwrap();
        assert_eq!(requester.join().unwrap(), "ok\n");

        drop(server);
        assert!(
            !path.exists(),
            "control socket must be removed after server threads join"
        );
        // Immediate re-bind confirms the lock and listener thread are gone.
        let (request_tx2, _request_rx2) = unbounded();
        let server2 = serve_at(path.clone(), request_tx2, wake.handle(), None)
            .expect("rebind control server after clean drop");
        drop(server2);
        assert!(!path.exists());
    }

    #[test]
    fn daemon_identity_reports_the_crate_version_and_a_build_hash() {
        assert_eq!(daemon_version(), env!("CARGO_PKG_VERSION"));
        let build_id = daemon_build_id();
        assert_eq!(build_id.len(), 16, "build id is a 64-bit hash");
        assert!(
            build_id.chars().all(|digit| digit.is_ascii_hexdigit()),
            "build id must be hex, got {build_id}"
        );
        assert_eq!(build_id, daemon_build_id(), "build id is cached");
        assert_ne!(
            hash_reader_64(b"build-a-binary-payload-0123456789abcdef".as_slice()).unwrap(),
            hash_reader_64(b"build-b-binary-payload-0123456789abcdef".as_slice()).unwrap(),
            "distinct executable bytes must produce distinct hashes"
        );
    }

    #[test]
    fn subscribe_request_becomes_a_frame_stream() {
        let directory = TestDir::new();
        let path = directory.socket();
        let (request_tx, _request_rx) = unbounded();
        let wake = WakePipe::new().unwrap();
        let subscriptions = Arc::new(SubscriptionHub::new());
        let _server = serve_at(
            path.clone(),
            request_tx,
            wake.handle(),
            Some(subscriptions.clone()),
        )
        .expect("start control server");

        let mut stream = UnixStream::connect(&path).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        stream.write_all(b"subscribe 1\n").unwrap();
        // Keep the write half open. `niri-xmb subscribe` does the same now;
        // half-closing after the request used to make the server's EOF watcher
        // disconnect a healthy subscriber right after hello.
        let mut reader = std::io::BufReader::new(&mut stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let frame: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(frame["type"], "hello");
        assert_eq!(frame["protocol"], 1);

        // The request path leaves CLIENT_IO_TIMEOUT on the socket. A healthy
        // subscriber sends nothing after its request; sitting past that
        // timeout must not be mistaken for a disconnect.
        std::thread::sleep(CLIENT_IO_TIMEOUT + std::time::Duration::from_millis(250));

        subscriptions.publish(7, 0, r#"{"generation":7}"#);
        line.clear();
        reader.read_line(&mut line).unwrap();
        let frame: serde_json::Value = serde_json::from_str(&line)
            .expect("a subscriber that keeps its write half open must still receive frames");
        assert_eq!(frame["type"], "snapshot");
        assert_eq!(frame["generation"], 7);
    }

    #[test]
    fn unsupported_subscribe_version_gets_an_error_frame() {
        let directory = TestDir::new();
        let path = directory.socket();
        let (request_tx, _request_rx) = unbounded();
        let wake = WakePipe::new().unwrap();
        let subscriptions = Arc::new(SubscriptionHub::new());
        let _server = serve_at(path.clone(), request_tx, wake.handle(), Some(subscriptions))
            .expect("start control server");

        let mut stream = UnixStream::connect(&path).unwrap();
        stream.write_all(b"subscribe 7\n").unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();

        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(&mut stream), &mut line).unwrap();
        let frame: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(frame["type"], "error");
        assert_eq!(frame["code"], "unsupported_protocol");
    }

    #[test]
    fn shutdown_cancels_idle_and_queued_clients_without_waiting_for_timeouts() {
        let directory = TestDir::new();
        let path = directory.socket();
        let (request_tx, request_rx) = unbounded();
        let wake = WakePipe::new().unwrap();
        let server =
            serve_at(path.clone(), request_tx, wake.handle(), None).expect("start control server");

        // Hold one idle connection and connect 6 request clients before shutdown
        // so connections are already in flight across workers and the queue.
        let mut idle = UnixStream::connect(&path).unwrap();
        idle.set_read_timeout(Some(Duration::from_secs(2))).unwrap();

        let mut streams = Vec::new();
        for _ in 0..6 {
            let mut stream = UnixStream::connect(&path).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            stream.write_all(b"status\n").unwrap();
            stream.shutdown(std::net::Shutdown::Write).unwrap();
            streams.push(stream);
        }

        // Wait until at least one request reaches the daemon channel (proving
        // workers are actively waiting on reply_rx).
        let first = request_rx.recv_timeout(Duration::from_secs(1)).unwrap();

        let requesters: Vec<_> = streams
            .into_iter()
            .map(|mut stream| {
                thread::spawn(move || {
                    let mut response = String::new();
                    let _ = stream.read_to_string(&mut response);
                    response
                })
            })
            .collect();

        let started = Instant::now();
        drop(request_rx);
        drop(first);
        drop(server);
        let elapsed = started.elapsed();

        assert!(
            elapsed < Duration::from_millis(500),
            "control server shutdown must fail fast, took {elapsed:?}"
        );
        assert!(daemon_ownership_released(&path));

        let mut saw_unavailable = 0usize;
        for handle in requesters {
            let reply = handle.join().unwrap();
            if reply == "error: daemon unavailable\n" {
                saw_unavailable += 1;
            } else {
                assert!(
                    reply.is_empty(),
                    "shutdown client must get daemon unavailable or clean close, got {reply:?}"
                );
            }
        }
        assert!(
            saw_unavailable >= 1,
            "at least the in-flight request must receive daemon unavailable"
        );
        let mut idle_reply = String::new();
        let _ = idle.read_to_string(&mut idle_reply);
        assert!(
            idle_reply.is_empty() || idle_reply == "error: daemon unavailable\n",
            "unexpected idle reply: {idle_reply:?}"
        );
    }

    #[test]
    fn instance_lock_free_reflects_live_lock_ownership() {
        let directory = TestDir::new();
        let path = directory.socket();
        assert!(instance_lock_free(&path));
        assert!(daemon_ownership_released(&path));

        let lock = lock_instance(&path).unwrap();
        assert!(!instance_lock_free(&path));
        assert!(!daemon_ownership_released(&path));

        drop(lock);
        assert!(instance_lock_free(&path));
        assert!(daemon_ownership_released(&path));
    }
}
