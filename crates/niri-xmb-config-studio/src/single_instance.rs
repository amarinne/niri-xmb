//! Single running `niri-xmb-config-studio` with takeover.
//!
//! A new studio launch reliably finds and terminates the old instance, then
//! becomes the active one. The mechanism is Linux-local:
//!
//! * An exclusive [`flock`](libc::flock) on
//!   `$XDG_RUNTIME_DIR/niri-xmb-config-studio.lock` (fallback: temp dir)
//!   serializes starters. The kernel releases the lock when the holder dies,
//!   so a stale lock cannot survive a crash.
//! * The holder writes `<pid> <starttime>` into the lock file. `starttime`
//!   is `/proc/<pid>/stat` field 22, which disambiguates PID reuse.
//! * A starter that finds the lock held reads that identity, verifies the
//!   owner is really a studio process via `/proc/<pid>/cmdline` plus the
//!   `starttime` match, then asks it to exit with `SIGTERM` (escalating to
//!   `SIGKILL`) and waits for the lock. Anything that does not look like a
//!   studio process is never signalled.
//!
//! Terminating the old process also closes its daemon subscribe stream, so
//! the daemon frees that subscriber slot and the new instance's live feed
//! starts clean: no duplicate windows, no stale binaries, no orphaned live
//! subscriptions. Normal window close just drops the guard, which closes the
//! file and releases the lock.

use anyhow::{Context, Result};
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LOCK_NAME: &str = "niri-xmb-config-studio.lock";
const PROCESS_NAME: &str = "niri-xmb-config-studio";
const TAKEOVER_GRACE: Duration = Duration::from_secs(5);
const KILL_WAIT: Duration = Duration::from_secs(2);
const MAX_TAKEOVER_ROUNDS: usize = 4;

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

/// Holder for the studio lock. Dropping it closes the file, which releases
/// the flock. The lock file itself is left in place (unlocked) for the next
/// starter; a crash releases it the same way via the kernel.
pub struct SingleInstanceGuard {
    _file: File,
}

/// Acquire the studio lock, terminating a live predecessor first.
///
/// At most one studio holds the lock. A starter that finds it held verifies
/// the recorded owner is a live studio process, asks it to exit, waits for the
/// lock, re-verifies identity before escalating once, then becomes the active
/// instance. Unrelated or stale owners are never signalled; if the lock stays
/// held by something else this returns an error instead of killing it.
pub fn acquire_single_instance() -> Result<SingleInstanceGuard> {
    let path = studio_lock_path();
    let guard =
        acquire_single_instance_at(&path, TAKEOVER_GRACE, KILL_WAIT, should_terminate_owner)?;
    // Compatibility path for a studio started before takeover support was
    // installed. Run strictly after acquiring the flock so concurrent modern
    // starters serialize through the lock file instead of killing each other.
    terminate_legacy_studio_processes(&path);
    Ok(guard)
}

fn acquire_single_instance_at<F>(
    path: &Path,
    takeover_grace: Duration,
    kill_wait: Duration,
    verify_owner: F,
) -> Result<SingleInstanceGuard>
where
    F: Fn(u32, u64) -> bool,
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
        return Ok(SingleInstanceGuard { _file: file });
    }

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
                return Ok(SingleInstanceGuard { _file: file });
            }
            owner = read_identity_file(path);
        }

        // A second quick attempt covers a holder that just exited: the kernel
        // released the lock but we raced the read.
        if try_lock_nb(&file)? {
            write_identity(&mut file)?;
            return Ok(SingleInstanceGuard { _file: file });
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

        terminate_owner(pid);
        let start = Instant::now();
        let mut owner_gone = false;
        loop {
            if try_lock_nb(&file)? {
                write_identity(&mut file)?;
                return Ok(SingleInstanceGuard { _file: file });
            }
            if !is_owner_alive(pid, starttime) {
                owner_gone = true;
                break;
            }
            if start.elapsed() >= takeover_grace {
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
                return Ok(SingleInstanceGuard { _file: file });
            }
            if !is_owner_alive(pid, starttime) {
                owner_gone = true;
                break;
            }
            if start.elapsed() >= kill_wait {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        // One last non-blocking attempt before retrying or giving up.
        if try_lock_nb(&file)? {
            write_identity(&mut file)?;
            return Ok(SingleInstanceGuard { _file: file });
        }
        if !owner_gone {
            break;
        }
    }

    if try_lock_nb(&file)? {
        write_identity(&mut file)?;
        return Ok(SingleInstanceGuard { _file: file });
    }
    anyhow::bail!("previous config studio (pid {last_pid}) did not exit; lock still held")
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn unrelated_lock_holder_is_refused_and_never_killed() {
        let lock_path = temp_lock_path("unrelated");
        let mut child = spawn_lock_holder(&lock_path, false);
        let pid = child.id();
        let starttime = proc_starttime(pid).expect("child starttime");

        let result = acquire_single_instance_at(
            &lock_path,
            Duration::from_millis(100),
            Duration::from_millis(100),
            should_terminate_owner,
        );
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
        let result = acquire_single_instance_at(
            &lock_path,
            Duration::from_millis(120),
            Duration::from_millis(120),
            |p, s| {
                let n = calls.fetch_add(1, Ordering::Relaxed);
                n == 0 && p == pid && s == starttime
            },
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

        let guard = acquire_single_instance_at(
            &lock_path,
            Duration::from_secs(2),
            Duration::from_secs(1),
            |p, s| p == pid && s == starttime && is_owner_alive(p, s),
        )
        .expect("verified owner should be replaced cleanly");

        let _ = child.wait();
        let (holder_pid, _) = read_identity_file(&lock_path).expect("own identity written");
        assert_eq!(holder_pid, std::process::id());
        drop(guard);
        let _ = std::fs::remove_file(&lock_path);
    }
}
