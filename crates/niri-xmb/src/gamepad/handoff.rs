//! Pad mode carried from a stopping daemon to its replacement.
//!
//! A restart, including each Config Studio Hot Save, must not undo the mode
//! the user switched to. The stopping daemon writes its requested mode into
//! the runtime directory; the next daemon takes the file once at start. The
//! record names the Niri session it came from and uses Linux `CLOCK_BOOTTIME`
//! (monotonic across suspend, reset on reboot), so a new login (new Niri
//! socket), a reboot, or a long stop starts in the configured default. A
//! daemon that crashes writes nothing, and the file is consumed on every
//! start, so a stale mode never comes back.

use super::supervisor::DISCONNECT_RESET_GRACE;
use crate::config::GamepadMode;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::time::Duration;

const FILE_NAME: &str = "niri-xmb.pad-mode.json";
/// Maximum stop-to-start gap treated as a daemon restart rather than a fresh
/// start after the daemon was manually stopped.
pub(super) const HANDOFF_MAX_AGE: Duration = Duration::from_secs(30);

/// Where the handoff lives and which Niri session may read it back.
#[derive(Debug, Clone)]
pub struct ModeHandoff {
    path: PathBuf,
    session: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    session: String,
    mode: GamepadMode,
    /// `gamepad.mode.default` when the mode was written.
    default: GamepadMode,
    /// A controller was connected in the stopping daemon, or had been and its
    /// disconnect grace was still running.
    had_pad: bool,
    /// `CLOCK_BOOTTIME` milliseconds when this record was written.
    saved_at_boot_ms: u64,
    /// `CLOCK_BOOTTIME` milliseconds when every controller went away, if the
    /// disconnect grace was running at shutdown.
    away_since_boot_ms: Option<u64>,
}

/// What a replacement daemon restores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Restored {
    pub(super) mode: GamepadMode,
    pub(super) had_pad: bool,
    /// How long every controller had been away, counting the restart.
    pub(super) away_for: Option<Duration>,
}

/// State of the stopping daemon worth carrying over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Outgoing {
    pub(super) mode: GamepadMode,
    pub(super) default: GamepadMode,
    pub(super) had_pad: bool,
    pub(super) away_for: Option<Duration>,
}

fn boottime_ms() -> Option<u64> {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) };
    if rc != 0 || ts.tv_sec < 0 || ts.tv_nsec < 0 {
        return None;
    }
    let sec_ms = (ts.tv_sec as u64).checked_mul(1_000)?;
    let nsec_ms = (ts.tv_nsec as u64) / 1_000_000;
    sec_ms.checked_add(nsec_ms)
}

fn current_euid() -> u32 {
    unsafe { libc::geteuid() }
}

impl ModeHandoff {
    /// The handoff for this login: the runtime directory and the Niri socket
    /// both have to be known, or there is nothing to tie a mode to.
    pub fn from_env() -> Option<Self> {
        let session = std::env::var("NIRI_SOCKET")
            .ok()
            .filter(|socket| !socket.is_empty())?;
        Some(Self::at(
            niri_xmb::paths::runtime_dir()?.join(FILE_NAME),
            session,
        ))
    }

    pub(super) fn at(path: PathBuf, session: String) -> Self {
        Self { path, session }
    }

    /// Delete any leftover handoff record without restoring it.
    pub fn discard(&self) {
        let _ = std::fs::remove_file(&self.path);
    }

    /// Read and delete the record.
    ///
    /// Returns `None` (so the daemon starts in `default`) when:
    /// - no valid owner-owned regular file exists,
    /// - the Niri session changed (new login),
    /// - the boot clock went backwards or more than [`HANDOFF_MAX_AGE`] passed,
    /// - `gamepad.mode.default` itself changed across the restart (the user's
    ///   explicit default-mode edit wins), or
    /// - every pad had already disconnected before shutdown, `reset_on_disconnect`
    ///   is enabled, and the total time away across the restart reached
    ///   [`DISCONNECT_RESET_GRACE`].
    pub(super) fn take(&self, default: GamepadMode, reset_on_disconnect: bool) -> Option<Restored> {
        let now_boot_ms = boottime_ms();
        match now_boot_ms {
            Some(now) => self.take_at(default, reset_on_disconnect, now),
            None => {
                self.discard();
                None
            }
        }
    }

    pub(super) fn take_at(
        &self,
        default: GamepadMode,
        reset_on_disconnect: bool,
        now_boot_ms: u64,
    ) -> Option<Restored> {
        let valid_file = std::fs::symlink_metadata(&self.path)
            .ok()
            .is_some_and(|m| m.file_type().is_file() && m.uid() == current_euid());
        let text = if valid_file {
            std::fs::read_to_string(&self.path).ok()
        } else {
            None
        };
        let _ = std::fs::remove_file(&self.path);
        let record: Record = serde_json::from_str(&text?).ok()?;
        if record.session != self.session || record.default != default {
            return None;
        }
        let restart_age_ms = now_boot_ms.checked_sub(record.saved_at_boot_ms)?;
        if Duration::from_millis(restart_age_ms) > HANDOFF_MAX_AGE {
            return None;
        }
        let away_for = match record.away_since_boot_ms {
            Some(since) => {
                let away_ms = now_boot_ms.checked_sub(since)?;
                let away = Duration::from_millis(away_ms);
                if reset_on_disconnect && away >= DISCONNECT_RESET_GRACE {
                    return None;
                }
                Some(away)
            }
            None => None,
        };
        Some(Restored {
            mode: record.mode,
            had_pad: record.had_pad,
            away_for,
        })
    }

    /// Write the record atomically, readable by this user only.
    pub(super) fn store(&self, outgoing: Outgoing) {
        if let Some(now) = boottime_ms() {
            self.store_at(outgoing, now);
        }
    }

    pub(super) fn store_at(&self, outgoing: Outgoing, now_boot_ms: u64) {
        let record = Record {
            session: self.session.clone(),
            mode: outgoing.mode,
            default: outgoing.default,
            had_pad: outgoing.had_pad,
            saved_at_boot_ms: now_boot_ms,
            away_since_boot_ms: outgoing.away_for.map(|away| {
                let away_ms: u64 = away.as_millis().try_into().unwrap_or(u64::MAX);
                now_boot_ms.saturating_sub(away_ms)
            }),
        };
        let Ok(body) = serde_json::to_string(&record) else {
            return;
        };
        let temp = self
            .path
            .with_extension(format!("json.{}.tmp", std::process::id()));
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temp)
            .and_then(|mut file| file.write_all(body.as_bytes()))
            .and_then(|()| std::fs::rename(&temp, &self.path));
        if let Err(error) = written {
            let _ = std::fs::remove_file(&temp);
            tracing::debug!(%error, path = %self.path.display(), "cannot keep the pad mode for the next daemon");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!(
            "niri-xmb-handoff-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn outgoing(mode: GamepadMode) -> Outgoing {
        Outgoing {
            mode,
            default: GamepadMode::Game,
            had_pad: true,
            away_for: None,
        }
    }

    #[test]
    fn a_restart_in_the_same_session_keeps_the_mode_once() {
        let dir = temp_dir("same");
        let handoff = ModeHandoff::at(dir.0.join(FILE_NAME), "niri.1.sock".into());
        handoff.store_at(outgoing(GamepadMode::Navi), 50_000);
        let restored = handoff
            .take_at(GamepadMode::Game, true, 50_500)
            .expect("restored");
        assert_eq!(restored.mode, GamepadMode::Navi);
        assert!(restored.had_pad);
        assert_eq!(restored.away_for, None);
        // Consumed: a crash after this start must not bring Navi back.
        assert_eq!(handoff.take_at(GamepadMode::Game, true, 51_000), None);
        assert!(!dir.0.join(FILE_NAME).exists());
    }

    #[test]
    fn a_new_login_reboot_stale_record_or_new_default_starts_in_the_default() {
        let dir = temp_dir("fresh");
        let path = dir.0.join(FILE_NAME);

        // New login (different NIRI_SOCKET).
        ModeHandoff::at(path.clone(), "niri.1.sock".into())
            .store_at(outgoing(GamepadMode::Navi), 50_000);
        let next_login = ModeHandoff::at(path.clone(), "niri.2.sock".into());
        assert_eq!(next_login.take_at(GamepadMode::Game, true, 51_000), None);
        assert!(!path.exists(), "another session's record is dropped");

        // Reboot (boot clock smaller than saved_at_boot_ms).
        let handoff = ModeHandoff::at(path.clone(), "niri.1.sock".into());
        handoff.store_at(outgoing(GamepadMode::Navi), 500_000);
        assert_eq!(handoff.take_at(GamepadMode::Game, true, 12_000), None);
        assert!(!path.exists());

        // Long manual stop (past HANDOFF_MAX_AGE).
        handoff.store_at(outgoing(GamepadMode::Navi), 50_000);
        assert_eq!(
            handoff.take_at(
                GamepadMode::Game,
                true,
                50_000 + HANDOFF_MAX_AGE.as_millis() as u64 + 1,
            ),
            None
        );

        // Changed gamepad.mode.default wins over the carried mode.
        handoff.store_at(outgoing(GamepadMode::Navi), 50_000);
        assert_eq!(
            handoff.take_at(GamepadMode::Navi, true, 50_500),
            None,
            "a changed gamepad.mode.default wins over the carried mode"
        );

        // Corrupt file is discarded safely.
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(handoff.take_at(GamepadMode::Game, true, 50_500), None);
        assert!(!path.exists());
    }

    #[test]
    fn time_away_counts_across_the_restart_and_expires_at_grace() {
        let dir = temp_dir("away");
        let handoff = ModeHandoff::at(dir.0.join(FILE_NAME), "niri.1.sock".into());

        // Gone 4 s before stop, restart takes 1 s -> 5 s away, still in grace.
        handoff.store_at(
            Outgoing {
                away_for: Some(Duration::from_secs(4)),
                ..outgoing(GamepadMode::Navi)
            },
            100_000,
        );
        let restored = handoff
            .take_at(GamepadMode::Game, true, 101_000)
            .expect("within grace");
        assert_eq!(restored.mode, GamepadMode::Navi);
        assert_eq!(restored.away_for, Some(Duration::from_secs(5)));

        // Gone 8 s before stop, restart takes 3 s -> 11 s away >= 10 s grace -> resets to default.
        handoff.store_at(
            Outgoing {
                away_for: Some(Duration::from_secs(8)),
                ..outgoing(GamepadMode::Navi)
            },
            200_000,
        );
        assert_eq!(
            handoff.take_at(GamepadMode::Game, true, 203_000),
            None,
            "expired disconnect grace across restart falls back to default"
        );

        // With reset_on_disconnect = false, 11 s away still preserves the mode.
        handoff.store_at(
            Outgoing {
                away_for: Some(Duration::from_secs(8)),
                ..outgoing(GamepadMode::Navi)
            },
            200_000,
        );
        let kept = handoff
            .take_at(GamepadMode::Game, false, 203_000)
            .expect("reset_on_disconnect=false keeps mode");
        assert_eq!(kept.mode, GamepadMode::Navi);
    }
}
