//! Studio-only preferences kept between runs, apart from the daemon config.
//! Today that is the Hot save switch, the manual zoom multiplier, which
//! sections the user collapsed, and whether link lines stay visible, so a
//! restart does not silently turn Hot save off, resize the UI, reopen every
//! section, or hide those tabs.

use std::collections::BTreeMap;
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

fn read_document(path: &Path) -> serde_json::Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}))
}

fn write_document(path: &Path, document: &serde_json::Value) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, document.to_string());
}

/// Set one key and leave every other preference, including ones written by a
/// newer studio build, untouched.
fn write_key(path: &Path, key: &str, value: serde_json::Value) {
    let mut document = read_document(path);
    document[key] = value;
    write_document(path, &document);
}

fn read_hot_save(path: &Path) -> bool {
    read_document(path)
        .get("hot_save")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn write_hot_save(path: &Path, on: bool) {
    write_key(path, "hot_save", serde_json::Value::Bool(on));
}

fn read_show_lines(path: &Path) -> bool {
    read_document(path)
        .get("show_lines")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn write_show_lines(path: &Path, on: bool) {
    write_key(path, "show_lines", serde_json::Value::Bool(on));
}

fn read_show_hints(path: &Path) -> bool {
    read_document(path)
        .get("show_hints")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true)
}

fn write_show_hints(path: &Path, on: bool) {
    write_key(path, "show_hints", serde_json::Value::Bool(on));
}

fn read_user_zoom(path: &Path) -> f32 {
    read_document(path)
        .get("user_zoom")
        .and_then(serde_json::Value::as_f64)
        .map(|zoom| zoom as f32)
        .filter(|zoom| zoom.is_finite())
        .map_or(1.0, |zoom| {
            zoom.clamp(
                crate::layout_scale::USER_ZOOM_MIN,
                crate::layout_scale::USER_ZOOM_MAX,
            )
        })
}

fn write_user_zoom(path: &Path, zoom: f32) {
    write_key(path, "user_zoom", serde_json::json!(zoom));
}

fn read_collapsed(path: &Path) -> BTreeMap<String, bool> {
    read_document(path)
        .get("collapsed")
        .and_then(serde_json::Value::as_object)
        .map(|sections| {
            sections
                .iter()
                .filter_map(|(id, collapsed)| collapsed.as_bool().map(|value| (id.clone(), value)))
                .collect()
        })
        .unwrap_or_default()
}

fn write_collapsed(path: &Path, collapsed: &BTreeMap<String, bool>) {
    let sections: serde_json::Map<String, serde_json::Value> = collapsed
        .iter()
        .filter(|(_, value)| **value)
        .map(|(id, value)| (id.clone(), serde_json::Value::Bool(*value)))
        .collect();
    write_key(path, "collapsed", serde_json::Value::Object(sections));
}

pub(crate) fn load_hot_save() -> bool {
    path().is_some_and(|path| read_hot_save(&path))
}

pub(crate) fn store_hot_save(on: bool) {
    if let Some(path) = path() {
        write_hot_save(&path, on);
    }
}

pub(crate) fn load_show_lines() -> bool {
    path().is_some_and(|path| read_show_lines(&path))
}

pub(crate) fn store_show_lines(on: bool) {
    if let Some(path) = path() {
        write_show_lines(&path, on);
    }
}

pub(crate) fn load_show_hints() -> bool {
    path().is_none_or(|path| read_show_hints(&path))
}

pub(crate) fn store_show_hints(on: bool) {
    if let Some(path) = path() {
        write_show_hints(&path, on);
    }
}

pub(crate) fn load_user_zoom() -> f32 {
    path().map_or(1.0, |path| read_user_zoom(&path))
}

pub(crate) fn store_user_zoom(zoom: f32) {
    if let Some(path) = path() {
        write_user_zoom(&path, zoom);
    }
}

pub(crate) fn load_collapsed() -> BTreeMap<String, bool> {
    path().map_or_else(BTreeMap::new, |path| read_collapsed(&path))
}

pub(crate) fn store_collapsed(collapsed: &BTreeMap<String, bool>) {
    if let Some(path) = path() {
        write_collapsed(&path, collapsed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("niri-xmb-prefs-{}-{name}", std::process::id()))
    }

    #[test]
    fn hot_save_round_trips_and_defaults_off() {
        let dir = temp_dir("hot-save");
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

    #[test]
    fn show_lines_round_trips_defaults_off_and_keeps_other_preferences() {
        let dir = temp_dir("show-lines");
        let file = dir.join("nested").join("config-studio.json");
        assert!(!read_show_lines(&file), "missing file means off");
        write_show_lines(&file, true);
        assert!(read_show_lines(&file));
        assert!(read_show_lines(&file), "other writes keep show_lines");
        write_show_lines(&file, false);
        assert!(!read_show_lines(&file));
        std::fs::write(&file, "not json").unwrap();
        assert!(!read_show_lines(&file), "a corrupt file means off");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn user_zoom_round_trips_defaults_to_one_and_keeps_other_preferences() {
        let dir = temp_dir("user-zoom");
        let file = dir.join("nested").join("config-studio.json");
        assert!(
            (read_user_zoom(&file) - 1.0).abs() < 1e-4,
            "missing means 1.0"
        );

        write_hot_save(&file, true);
        write_user_zoom(&file, 1.3);
        assert!((read_user_zoom(&file) - 1.3).abs() < 1e-4);
        assert!(read_hot_save(&file), "the zoom write keeps hot_save");

        write_user_zoom(&file, 99.0);
        assert!(
            (read_user_zoom(&file) - crate::layout_scale::USER_ZOOM_MAX).abs() < 1e-4,
            "out-of-range values clamp to the shortcut limit"
        );

        std::fs::write(&file, "not json").unwrap();
        assert!(
            (read_user_zoom(&file) - 1.0).abs() < 1e-4,
            "corrupt means 1.0"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn collapsed_sections_round_trip_and_keep_other_preferences() {
        let dir = temp_dir("collapsed");
        let file = dir.join("nested").join("config-studio.json");
        assert!(read_collapsed(&file).is_empty(), "missing means expanded");

        write_hot_save(&file, true);
        let mut collapsed = BTreeMap::new();
        collapsed.insert("ui.section.controller.stage".to_string(), true);
        collapsed.insert("ui.section.popup.behavior".to_string(), true);
        write_collapsed(&file, &collapsed);

        assert_eq!(read_collapsed(&file), collapsed);
        assert!(read_hot_save(&file), "collapsed write keeps hot_save");

        write_hot_save(&file, false);
        assert_eq!(read_collapsed(&file), collapsed, "hot save write keeps ids");

        let mut document = read_document(&file);
        document["from_a_newer_build"] = json!({"keep": true});
        write_document(&file, &document);
        assert_eq!(read_collapsed(&file), collapsed);

        collapsed.insert("ui.section.controller.stage".to_string(), false);
        write_collapsed(&file, &collapsed);
        assert!(
            !read_collapsed(&file).contains_key("ui.section.controller.stage"),
            "expanding removes the stored id"
        );
        assert!(
            !read_collapsed(&file).contains_key("a.section.this.build.does.not.know"),
            "unknown ids never become visible state"
        );

        std::fs::write(&file, "not json").unwrap();
        assert!(
            read_collapsed(&file).is_empty(),
            "a corrupt file means expanded"
        );

        let _ = std::fs::remove_dir_all(dir);
    }
}
