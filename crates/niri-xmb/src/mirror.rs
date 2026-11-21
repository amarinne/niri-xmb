//! Newest-snapshot mirror file.
//!
//! The Noctalia dock cannot yet consume the `subscribe` stream, so it polls.
//! Polling a file it can read directly costs a stat and a read; polling by
//! forking `niri-xmb snapshot` costs a process, a socket and a full
//! serialisation. This exists so the widget can do the former, and it deletes
//! itself the day the stream lands.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

/// Where the daemon publishes the newest snapshot for pollers.
pub fn mirror_path() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(PathBuf::from(dir).join("niri-xmb.snapshot.json"))
}

#[derive(Default)]
struct MirrorSlot {
    pending: Option<String>,
    writing: bool,
    closed: bool,
}

/// A snapshot file rewritten atomically by a background worker so disk I/O
/// never stalls the daemon event loop.
///
/// Updates coalesce to the latest snapshot: if a burst arrives while the
/// worker is syncing an older frame, intermediate frames are skipped.
pub struct SnapshotMirror {
    path: PathBuf,
    temp: PathBuf,
    shared: Arc<(Mutex<MirrorSlot>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl SnapshotMirror {
    /// `None` when there is no runtime directory to write into, which is not
    /// an error: the daemon simply runs without a mirror and pollers fall back
    /// to the control socket.
    pub fn new() -> Option<Self> {
        let path = mirror_path()?;
        let temp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        Self::at(path, temp)
    }

    fn at(path: PathBuf, temp: PathBuf) -> Option<Self> {
        let shared = Arc::new((Mutex::new(MirrorSlot::default()), Condvar::new()));
        let worker_shared = Arc::clone(&shared);
        let worker_path = path.clone();
        let worker_temp = temp.clone();
        let worker = thread::Builder::new()
            .name("niri-xmb-mirror".into())
            .spawn(move || mirror_worker(worker_shared, worker_path, worker_temp))
            .ok()?;
        Some(Self {
            path,
            temp,
            shared,
            worker: Some(worker),
        })
    }

    /// Queue `body` for the background writer and return without blocking on I/O.
    ///
    /// Replaces any unsent snapshot already waiting in the mailbox so rapid
    /// bursts collapse to the newest frame.
    pub fn write(&self, body: impl Into<String>) {
        let (lock, signal) = &*self.shared;
        let mut slot = lock.lock().unwrap();
        if slot.closed {
            return;
        }
        slot.pending = Some(body.into());
        drop(slot);
        signal.notify_one();
    }

    #[cfg(test)]
    pub(crate) fn flush(&self) {
        let (lock, signal) = &*self.shared;
        let mut slot = lock.lock().unwrap();
        while slot.pending.is_some() || slot.writing {
            slot = signal
                .wait(slot)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

fn mirror_worker(shared: Arc<(Mutex<MirrorSlot>, Condvar)>, path: PathBuf, temp: PathBuf) {
    let (lock, signal) = &*shared;
    loop {
        let body = {
            let mut slot = lock.lock().unwrap();
            loop {
                if slot.closed {
                    return;
                }
                if let Some(body) = slot.pending.take() {
                    slot.writing = true;
                    break body;
                }
                slot = signal
                    .wait(slot)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };
        if let Err(error) = write_atomic(&path, &temp, &body) {
            tracing::debug!(%error, path = %path.display(), "failed to mirror snapshot");
        }
        let mut slot = lock.lock().unwrap();
        slot.writing = false;
        signal.notify_all();
    }
}

/// Write to a private temporary file in the same directory and rename into
/// place, so readers see either the previous complete snapshot or the new one.
/// Mode 0600: a snapshot carries window titles.
fn write_atomic(path: &Path, temp: &Path, body: &str) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(temp)?;
    file.write_all(body.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_data()?;
    drop(file);
    std::fs::rename(temp, path)
}

impl Drop for SnapshotMirror {
    fn drop(&mut self) {
        let (lock, signal) = &*self.shared;
        {
            let mut slot = lock.lock().unwrap();
            slot.closed = true;
            slot.pending = None;
        }
        signal.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let _ = std::fs::remove_file(&self.temp);
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_replaces_its_file_atomically_and_stays_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("niri-xmb-mirror-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mirror = SnapshotMirror::at(dir.join("snapshot.json"), dir.join("snapshot.json.tmp"))
            .expect("spawn mirror worker");

        mirror.write("{\"generation\":1}");
        mirror.flush();
        assert_eq!(
            std::fs::read_to_string(&mirror.path).unwrap().trim(),
            "{\"generation\":1}"
        );

        mirror.write("{\"generation\":2}");
        mirror.flush();
        assert_eq!(
            std::fs::read_to_string(&mirror.path).unwrap().trim(),
            "{\"generation\":2}"
        );

        let mode = std::fs::metadata(&mirror.path)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "a snapshot carries window titles");
        // The temporary name must not be left behind.
        assert!(!mirror.temp.exists());

        drop(mirror);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn mirror_burst_coalesces_to_newest_frame_and_cleans_up_on_drop() {
        let dir =
            std::env::temp_dir().join(format!("niri-xmb-mirror-burst-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("snapshot.json");
        let temp = dir.join("snapshot.json.tmp");
        let mirror = SnapshotMirror::at(path.clone(), temp.clone()).expect("spawn mirror worker");

        for generation in 1..=64 {
            mirror.write(format!("{{\"generation\":{generation}}}"));
        }
        mirror.flush();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap().trim(),
            "{\"generation\":64}"
        );
        assert!(!temp.exists());

        drop(mirror);
        assert!(!path.exists());
        assert!(!temp.exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}
