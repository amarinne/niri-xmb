//! Authoritative XDG, runtime, and home-expansion paths for `niri-xmb` and its
//! companion tools.
//!
//! Defining these once keeps the daemon, CLI, FlyDigi backup tools, and Config
//! Studio pointing at the same config, state, socket, and snapshot-mirror paths.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Application directory name under XDG config and state roots.
const APP_DIR: &str = "niri-xmb";

/// Default configuration directory (`$XDG_CONFIG_HOME/niri-xmb`, then
/// `$HOME/.config/niri-xmb`, else `./niri-xmb`).
pub fn config_dir() -> PathBuf {
    resolve_xdg_dir(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
        ".config",
    )
    .unwrap_or_else(|| PathBuf::from("."))
    .join(APP_DIR)
}

/// Default configuration file (`<config_dir>/config.toml`).
pub fn default_config_path() -> PathBuf {
    config_dir().join("config.toml")
}

/// Persistent state directory (`$XDG_STATE_HOME/niri-xmb`, then
/// `$HOME/.local/state/niri-xmb`). Returns `None` when neither variable is set.
pub fn state_dir() -> Option<PathBuf> {
    resolve_xdg_dir(
        std::env::var_os("XDG_STATE_HOME"),
        std::env::var_os("HOME"),
        ".local/state",
    )
    .map(|base| base.join(APP_DIR))
}

/// Persistent state directory, falling back to `/tmp/niri-xmb` when no XDG or
/// home directory is available.
pub fn state_dir_or_tmp() -> PathBuf {
    state_dir().unwrap_or_else(|| PathBuf::from("/tmp").join(APP_DIR))
}

/// Directory storing pre-write FlyDigi controller profile and LED backups.
pub fn controller_backups_dir() -> PathBuf {
    state_dir_or_tmp().join("controller-backups")
}

/// Current user's XDG runtime directory, when set.
pub fn runtime_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
}

/// Path to the daemon's Unix domain control socket.
pub fn control_socket_path() -> PathBuf {
    let runtime = runtime_dir()
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() })));
    runtime.join("niri-xmb.sock")
}

/// Path to the daemon's newest-snapshot mirror file, when a runtime directory
/// exists.
pub fn snapshot_mirror_path() -> Option<PathBuf> {
    runtime_dir().map(|dir| dir.join("niri-xmb.snapshot.json"))
}

/// User home directory from `$HOME`, or `.` when unset.
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Expand a leading `~` against `$HOME` for filesystem access.
///
/// Bare `~`, `~/x`, and `~x` expand against [`home_dir`]; anything else is
/// returned unchanged.
pub fn expand_home(path: impl AsRef<Path>) -> PathBuf {
    expand_home_with(path.as_ref(), &home_dir())
}

fn resolve_xdg_dir(
    xdg: Option<OsString>,
    home: Option<OsString>,
    home_suffix: &str,
) -> Option<PathBuf> {
    xdg.map(PathBuf::from)
        .or_else(|| home.map(|home| PathBuf::from(home).join(home_suffix)))
}

fn expand_home_with(path: &Path, home: &Path) -> PathBuf {
    let value = path.to_string_lossy();
    if let Some(rest) = value.strip_prefix('~') {
        home.join(rest.trim_start_matches('/'))
    } else {
        path.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_dir_prefers_explicit_var_over_home() {
        let explicit = resolve_xdg_dir(
            Some(OsString::from("/custom/state")),
            Some(OsString::from("/home/alice")),
            ".local/state",
        );
        assert_eq!(explicit, Some(PathBuf::from("/custom/state")));

        let fallback = resolve_xdg_dir(None, Some(OsString::from("/home/alice")), ".local/state");
        assert_eq!(fallback, Some(PathBuf::from("/home/alice/.local/state")));

        assert_eq!(resolve_xdg_dir(None, None, ".local/state"), None);
    }

    #[test]
    fn expand_home_handles_tilde_and_regular_paths() {
        let home = Path::new("/home/alice");
        assert_eq!(
            expand_home_with(Path::new("~"), home),
            PathBuf::from("/home/alice")
        );
        assert_eq!(
            expand_home_with(Path::new("~/.config/niri-xmb/config.toml"), home),
            PathBuf::from("/home/alice/.config/niri-xmb/config.toml")
        );
        assert_eq!(
            expand_home_with(Path::new("/etc/niri-xmb.toml"), home),
            PathBuf::from("/etc/niri-xmb.toml")
        );
        assert_eq!(
            expand_home_with(Path::new("relative/theme.toml"), home),
            PathBuf::from("relative/theme.toml")
        );
    }
}
