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

/// Persistent state directory, falling back to an owner-private runtime or
/// UID-scoped temporary directory when no XDG state or home directory is set.
pub fn state_dir_or_tmp() -> PathBuf {
    state_dir_or_tmp_with(
        std::env::var_os("XDG_STATE_HOME"),
        std::env::var_os("HOME"),
        std::env::var_os("XDG_RUNTIME_DIR"),
        unsafe { libc::geteuid() },
    )
}

fn state_dir_or_tmp_with(
    xdg_state: Option<OsString>,
    home: Option<OsString>,
    xdg_runtime: Option<OsString>,
    uid: libc::uid_t,
) -> PathBuf {
    resolve_xdg_dir(xdg_state, home, ".local/state")
        .map(|base| base.join(APP_DIR))
        .or_else(|| absolute_env_path(xdg_runtime).map(|dir| dir.join(APP_DIR)))
        .unwrap_or_else(|| PathBuf::from(format!("/tmp/{APP_DIR}-{uid}")))
}

/// Directory storing pre-write FlyDigi controller profile and LED backups.
pub fn controller_backups_dir() -> PathBuf {
    state_dir_or_tmp().join("controller-backups")
}

/// Current user's XDG runtime directory, when set to an absolute path.
pub fn runtime_dir() -> Option<PathBuf> {
    absolute_env_path(std::env::var_os("XDG_RUNTIME_DIR"))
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

/// User home directory from `$HOME`, or `.` when unset or empty.
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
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

fn absolute_env_path(value: Option<OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

fn resolve_xdg_dir(
    xdg: Option<OsString>,
    home: Option<OsString>,
    home_suffix: &str,
) -> Option<PathBuf> {
    absolute_env_path(xdg).or_else(|| {
        home.filter(|value| !value.is_empty())
            .map(|home| PathBuf::from(home).join(home_suffix))
    })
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
    fn xdg_dir_ignores_empty_and_relative_xdg_values() {
        let empty_xdg = resolve_xdg_dir(
            Some(OsString::from("")),
            Some(OsString::from("/home/alice")),
            ".config",
        );
        assert_eq!(empty_xdg, Some(PathBuf::from("/home/alice/.config")));

        let relative_xdg = resolve_xdg_dir(
            Some(OsString::from("relative/config")),
            Some(OsString::from("/home/alice")),
            ".config",
        );
        assert_eq!(relative_xdg, Some(PathBuf::from("/home/alice/.config")));

        assert_eq!(
            resolve_xdg_dir(
                Some(OsString::from("")),
                Some(OsString::from("")),
                ".config"
            ),
            None
        );
        assert_eq!(absolute_env_path(Some(OsString::from(""))), None);
        assert_eq!(absolute_env_path(Some(OsString::from("run/user"))), None);
        assert_eq!(
            absolute_env_path(Some(OsString::from("/run/user/1000"))),
            Some(PathBuf::from("/run/user/1000"))
        );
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

    #[test]
    fn state_dir_fallback_prefers_runtime_dir_and_scopes_tmp_by_uid() {
        assert_eq!(
            state_dir_or_tmp_with(
                Some(OsString::from("/custom/state")),
                Some(OsString::from("/home/alice")),
                Some(OsString::from("/run/user/1000")),
                1000,
            ),
            PathBuf::from("/custom/state/niri-xmb")
        );
        assert_eq!(
            state_dir_or_tmp_with(None, None, Some(OsString::from("/run/user/1000")), 1000,),
            PathBuf::from("/run/user/1000/niri-xmb")
        );
        assert_eq!(
            state_dir_or_tmp_with(None, None, Some(OsString::from("relative")), 1042),
            PathBuf::from("/tmp/niri-xmb-1042")
        );
        assert_eq!(
            state_dir_or_tmp_with(None, None, None, 1042),
            PathBuf::from("/tmp/niri-xmb-1042")
        );
    }
}
