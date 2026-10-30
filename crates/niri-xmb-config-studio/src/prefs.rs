//! Studio-only preferences kept between runs, apart from the daemon config.
//! Today that is the Hot save switch, so a restart does not silently turn it
//! off and leave edits unapplied.

use std::path::{Path, PathBuf};

#[cfg(not(test))]
fn path() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
        })?;
    Some(state.join("niri-xmb").join("config-studio.json"))
}

/// Tests never read or write the real file.
#[cfg(test)]
fn path() -> Option<PathBuf> {
    None
}

fn read_hot_save(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| value.get("hot_save").and_then(serde_json::Value::as_bool))
        .unwrap_or(false)
}

fn write_hot_save(path: &Path, on: bool) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, serde_json::json!({ "hot_save": on }).to_string());
}

pub(crate) fn load_hot_save() -> bool {
    path().is_some_and(|path| read_hot_save(&path))
}

pub(crate) fn store_hot_save(on: bool) {
    if let Some(path) = path() {
        write_hot_save(&path, on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hot_save_round_trips_and_defaults_off() {
        let dir = std::env::temp_dir().join(format!("niri-xmb-prefs-{}", std::process::id()));
        let file = dir.join("nested").join("config-studio.json");
        assert!(!read_hot_save(&file), "missing file means off");
        write_hot_save(&file, true);
        assert!(read_hot_save(&file));
        write_hot_save(&file, false);
        assert!(!read_hot_save(&file));
        std::fs::write(&file, "not json").unwrap();
        assert!(!read_hot_save(&file), "a corrupt file means off");
        let _ = std::fs::remove_dir_all(dir);
    }
}
