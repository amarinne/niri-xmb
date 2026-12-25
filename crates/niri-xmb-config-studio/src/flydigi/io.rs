//! Slot profile import and export.
//!
//! Export writes the editor's current profile as the JSON `niri-xmb
//! controller export` writes; Import decodes the same files that `controller
//! import` accepts (JSON or a raw 840-byte blob) and installs the profile as
//! an unsaved edit. Neither action opens the controller: the normal Save Slot
//! confirmation is still the only write path.

use super::{Notice, Page};
use crate::model::expand_home;
use niri_xmb::flydigi::cli::{decode_profile_file, encode_profile_json};
use niri_xmb::flydigi::config::ControllerConfig;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Upper bound on imported profile files (a valid JSON profile is ~15 KiB; a
/// raw blob is 840 bytes).
const MAX_PROFILE_FILE_BYTES: u64 = 1024 * 1024;

/// Export files live beside the controller backups in the state directory.
/// The default name follows the selected slot.
pub(super) fn default_profile_path(slot: usize) -> String {
    let path = profiles_root().join(format!("slot{}.json", slot + 1));
    if let Some(home) = std::env::var_os("HOME")
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}

fn profiles_root() -> PathBuf {
    super::status::backup_root().with_file_name("controller-profiles")
}

fn target_path(page: &Page) -> Result<PathBuf, String> {
    let raw = page.profile_path.trim();
    if raw.is_empty() {
        return Err("Enter a Profile File path".to_string());
    }
    if raw.ends_with('/') || raw.ends_with(std::path::MAIN_SEPARATOR) {
        return Err(format!("{raw} is not a file path"));
    }
    let path = expand_home(raw);
    if path.file_name().is_none() || path.is_dir() {
        return Err(format!("{} is not a file path", path.display()));
    }
    Ok(path)
}

/// Write one profile as JSON. Creates the parent directory; an existing file
/// is replaced, the same as the CLI export.
pub(super) fn write_profile(path: &Path, config: &ControllerConfig) -> Result<(), String> {
    let json = encode_profile_json(config).map_err(|error| format!("{error:#}"))?;
    if let Some(parent) = path.parent().filter(|path| !path.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("create {}: {error}", parent.display()))?;
    }
    std::fs::write(path, json).map_err(|error| format!("write {}: {error}", path.display()))
}

/// Read one profile from a JSON export or a raw 840-byte blob. A multi-profile
/// array is rejected: the studio imports into the selected slot only.
pub(super) fn read_profile(path: &Path) -> Result<ControllerConfig, String> {
    let meta =
        std::fs::metadata(path).map_err(|error| format!("read {}: {error}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    if meta.len() > MAX_PROFILE_FILE_BYTES {
        return Err(format!(
            "{} is too large ({} bytes, maximum {MAX_PROFILE_FILE_BYTES})",
            path.display(),
            meta.len()
        ));
    }
    let file =
        std::fs::File::open(path).map_err(|error| format!("read {}: {error}", path.display()))?;
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_PROFILE_FILE_BYTES) as usize);
    file.take(MAX_PROFILE_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("read {}: {error}", path.display()))?;
    if bytes.len() as u64 > MAX_PROFILE_FILE_BYTES {
        return Err(format!(
            "{} is too large (maximum {MAX_PROFILE_FILE_BYTES} bytes)",
            path.display()
        ));
    }
    let mut profiles = decode_profile_file(&bytes, &path.display().to_string())
        .map_err(|error| format!("{error:#}"))?;
    let mut config = match profiles.len() {
        1 => profiles.remove(0),
        0 => return Err(format!("{} contains no profiles", path.display())),
        count => {
            return Err(format!(
                "{} contains {count} profiles; Import Slot reads one profile",
                path.display()
            ));
        }
    };
    config.sync_macro_targets();
    // A parsed profile can still fail to encode (for example an over-long
    // name). Reject it before the editor is touched.
    config
        .to_bytes()
        .map_err(|error| format!("{} cannot be imported: {error:#}", path.display()))?;
    Ok(config)
}

impl Page {
    /// The slot toolbar can act only on a loaded profile with no USB job in
    /// flight, so an import has a stored baseline to become dirty against.
    pub(super) fn can_io_profile(&self) -> bool {
        self.config.is_some() && !self.busy()
    }

    /// Write the editor's profile. Unsaved edits are exported as they are;
    /// an invalid profile reports on the path box and writes nothing.
    pub(super) fn export_slot(&mut self) {
        self.notice = None;
        if self.busy() {
            self.profile_error = Some("Wait for the current read or write".to_string());
            return;
        }
        let Some(config) = self.config.clone() else {
            self.profile_error = Some("Read a Slot before exporting".to_string());
            return;
        };
        let path = match target_path(self) {
            Ok(path) => path,
            Err(error) => {
                self.profile_error = Some(error);
                return;
            }
        };
        match write_profile(&path, &config) {
            Ok(()) => {
                self.profile_error = None;
                let which = if self.dirty() {
                    "editor profile (unsaved changes)"
                } else {
                    "stored profile"
                };
                self.notice = Some(Notice::ok(format!(
                    "Slot {} {which} written to {}",
                    self.selected + 1,
                    path.display()
                )));
            }
            Err(error) => self.profile_error = Some(error),
        }
    }

    /// Replace the editor's profile with a file's profile. The stored slot is
    /// untouched, so this becomes an unsaved change until Save Slot.
    pub(super) fn import_slot(&mut self) {
        self.notice = None;
        if self.busy() {
            self.profile_error = Some("Wait for the current read or write".to_string());
            return;
        }
        if self.config.is_none() {
            self.profile_error = Some("Read a Slot before importing".to_string());
            return;
        }
        let path = match target_path(self) {
            Ok(path) => path,
            Err(error) => {
                self.profile_error = Some(error);
                return;
            }
        };
        match read_profile(&path) {
            Ok(config) => {
                self.config = Some(config);
                self.imported_profile = true;
                self.pending_write = None;
                self.pending_switch = false;
                self.pinned_keys.clear();
                self.profile_error = None;
                self.macro_error = None;
                self.notice = Some(Notice::ok(format!(
                    "Slot {} profile loaded from {}; not written",
                    self.selected + 1,
                    path.display()
                )));
                self.invalidate();
                self.update_derived();
            }
            Err(error) => self.profile_error = Some(error),
        }
    }

    /// Let the path text settle on a valid path while the page still has a
    /// loaded profile. The banner above the slot bar reports nothing.
    pub(super) fn clear_profile_error(&mut self) {
        self.profile_error = None;
    }

    pub(super) fn profile_error(&self) -> Option<&str> {
        self.profile_error.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn set_profile_path(&mut self, path: impl Into<String>) {
        self.profile_path = path.into();
        self.profile_error = None;
    }
}
