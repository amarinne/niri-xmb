//! Config/theme file persistence, TOML patching, and daemon CLI validation/restart boundary.

use super::patch::expand_home;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn load_config(niri_xmb: &Path, payload: &Value) -> Value {
    let path = payload.get("path").and_then(Value::as_str).unwrap_or("");
    let path = expand_home(path);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            return json!({"ok": false, "error": format!("{}: {error}", path.display())});
        }
    };
    match run_niri(
        niri_xmb,
        &["--config", &path.to_string_lossy(), "config-json"],
    ) {
        Ok(output) => match serde_json::from_str::<Value>(&output) {
            Ok(config) => json!({
                "ok": true,
                "path": path.display().to_string(),
                "text": text,
                "sha256": sha256(&text),
                "config": config,
            }),
            Err(error) => {
                json!({"ok": false, "error": format!("config-json returned invalid JSON: {error}")})
            }
        },
        Err(error) => json!({"ok": false, "error": error}),
    }
}

/// A theme-file edit travelling with a config save.
struct ThemeEdit {
    path: PathBuf,
    sha256: String,
    patch: Value,
}

fn read_theme_edit(theme: &Value) -> Result<ThemeEdit, String> {
    let path = theme
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "theme edit is missing its path".to_string())?;
    Ok(ThemeEdit {
        path: expand_home(path),
        sha256: theme
            .get("sha256")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        patch: theme
            .get("patch")
            .cloned()
            .unwrap_or_else(|| json!({"set": {}, "remove": []})),
    })
}

fn patch_is_empty(patch: &Value) -> bool {
    patch
        .get("set")
        .and_then(Value::as_object)
        .is_none_or(serde_json::Map::is_empty)
        && patch
            .get("remove")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty)
}

/// Attach the saved theme file to a result so the editor can refresh the
/// document it is editing.
fn attach_theme(mut result: Value, theme: &Value) -> Value {
    if !theme.is_null() {
        result["theme"] = theme.clone();
    }
    result
}

pub(crate) fn validate_patch(niri_xmb: &Path, payload: &Value, save: bool) -> Value {
    let Some(path) = payload.get("path").and_then(Value::as_str) else {
        return json!({"ok": false, "error": "missing path"});
    };
    let path = expand_home(path);
    let current = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            return json!({"ok": false, "error": format!("{}: {error}", path.display())});
        }
    };
    if let Some(expected) = payload.get("sha256").and_then(Value::as_str)
        && sha256(&current) != expected
    {
        return json!({
            "ok": false,
            "conflict": true,
            "error": "config changed on disk since it was loaded; reload before saving",
        });
    }
    let Some(patch) = payload.get("patch") else {
        return json!({"ok": false, "error": "missing patch"});
    };
    let config_edit = !patch_is_empty(patch);
    let candidate = match apply_patch(&current, patch) {
        Ok(candidate) => candidate,
        Err(error) => return json!({"ok": false, "error": error.to_string()}),
    };

    // Read the theme first: its content is merged into the candidate config,
    // so the validator must see the patched file, not the old one.
    let mut theme_candidate: Option<(PathBuf, String)> = None;
    if let Some(theme) = payload.get("theme") {
        let edit = match read_theme_edit(theme) {
            Ok(edit) => edit,
            Err(error) => return json!({"ok": false, "error": error}),
        };
        let source = match fs::read_to_string(&edit.path) {
            Ok(source) => source,
            Err(error) => {
                return json!({
                    "ok": false,
                    "error": format!("theme {}: {error}", edit.path.display()),
                });
            }
        };
        if !edit.sha256.is_empty() && sha256(&source) != edit.sha256 {
            return json!({
                "ok": false,
                "conflict": true,
                "error": format!(
                    "theme {} changed on disk since it was loaded; reload before saving",
                    edit.path.display()
                ),
            });
        }
        match apply_patch(&source, &edit.patch) {
            Ok(text) => theme_candidate = Some((edit.path.clone(), text)),
            Err(error) => {
                return json!({
                    "ok": false,
                    "error": format!("theme {}: {error}", edit.path.display()),
                });
            }
        }
    }
    let theme_result = theme_candidate.as_ref().map_or(
        Value::Null,
        |(path, text)| json!({"path": path.display().to_string(), "sha256": sha256(text)}),
    );

    let config_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let temp = temp_path(&path);
    let _ = fs::remove_file(&temp);
    let check = if let Some((theme_path, theme_text)) = &theme_candidate {
        validate_with_theme(niri_xmb, config_dir, &candidate, theme_path, theme_text)
    } else {
        write_and_validate(niri_xmb, &temp, &candidate)
    };
    if let Err(error) = check {
        let _ = fs::remove_file(&temp);
        return json!({"ok": false, "error": error, "candidate": candidate});
    }
    if !save {
        let _ = fs::remove_file(&temp);
        return attach_theme(
            json!({"ok": true, "candidate": candidate, "sha256": sha256(&candidate)}),
            &theme_result,
        );
    }

    // The theme is written first: if it fails, config.toml keeps its old
    // content and no half-applied save is reported as success.
    if let Some((theme_path, theme_text)) = &theme_candidate
        && let Err(error) = write_theme(theme_path, theme_text)
    {
        let _ = fs::remove_file(&temp);
        return json!({"ok": false, "error": error, "theme_saved": false});
    }
    if !config_edit {
        // Only the theme file changed. config.toml already holds this text.
        let _ = fs::remove_file(&temp);
        return attach_theme(
            json!({
                "ok": true,
                "path": path.display().to_string(),
                "sha256": sha256(&current),
                "candidate": candidate,
            }),
            &theme_result,
        );
    }
    if !temp.exists()
        && let Err(error) = write_text(&temp, &candidate)
    {
        let _ = fs::remove_file(&temp);
        return attach_theme(
            json!({"ok": false, "error": error, "theme_saved": true}),
            &theme_result,
        );
    }
    let expected = sha256(&candidate);
    match replace_atomically(&path, &temp) {
        Ok(()) => attach_theme(
            json!({
                "ok": true,
                "path": path.display().to_string(),
                "sha256": expected,
                "candidate": candidate,
            }),
            &theme_result,
        ),
        Err(error) => {
            let _ = fs::remove_file(&temp);
            attach_theme(
                json!({
                    "ok": false,
                    "error": format!("{}: {error}", path.display()),
                    "theme_saved": true,
                }),
                &theme_result,
            )
        }
    }
}

/// Write the patched theme file beside the original, preserving its mode.
fn write_theme(path: &Path, text: &str) -> Result<(), String> {
    let temp = temp_path(path);
    let _ = fs::remove_file(&temp);
    write_text(&temp, text).map_err(|error| format!("theme {}: {error}", path.display()))?;
    if let Err(error) = replace_atomically(path, &temp) {
        let _ = fs::remove_file(&temp);
        return Err(format!("theme {}: {error}", path.display()));
    }
    Ok(())
}

/// Validate a config candidate with its patched theme by pointing a scratch
/// copy's `theme` reference at the patched file. The real files stay untouched.
fn validate_with_theme(
    niri_xmb: &Path,
    config_dir: &Path,
    candidate_config: &str,
    theme_path: &Path,
    theme_text: &str,
) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let scratch = config_dir.join(format!(
        ".niri-xmb-studio-check-{}-{id}",
        std::process::id()
    ));
    fs::create_dir(&scratch).map_err(|error| format!("{}: {error}", scratch.display()))?;
    let theme_file = scratch.join("theme.toml");
    let config_file = scratch.join("config.toml");
    let result = (|| {
        fs::write(&theme_file, theme_text)
            .map_err(|error| format!("{}: {error}", theme_file.display()))?;
        let mut document = candidate_config
            .parse::<toml_edit::DocumentMut>()
            .map_err(|error| error.to_string())?;
        document["theme"] = toml_edit::value(theme_file.display().to_string());
        fs::write(&config_file, document.to_string())
            .map_err(|error| format!("{}: {error}", config_file.display()))?;
        run_niri(
            niri_xmb,
            &["--config", &config_file.to_string_lossy(), "config-check"],
        )
        .map(|_| ())
    })();
    let _ = fs::remove_dir_all(&scratch);
    let scratch_label = theme_file.display().to_string();
    let real_label = theme_path.display().to_string();
    result
        .map_err(|error| error.replace(&scratch_label, &real_label))
        .map_err(|error| format!("theme {real_label}: {error}"))
}

pub(crate) fn restart(niri_xmb: &Path, payload: &Value) -> Value {
    let Some(path) = payload.get("path").and_then(Value::as_str) else {
        return json!({"ok": false, "error": "missing path"});
    };
    let path = expand_home(path);
    match run_niri(niri_xmb, &["--config", &path.to_string_lossy(), "restart"]) {
        Ok(output) => json!({"ok": true, "output": output}),
        Err(error) => json!({"ok": false, "error": error}),
    }
}

pub(crate) fn run_niri(niri_xmb: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new(niri_xmb)
        .args(args)
        .output()
        .map_err(|error| format!("{}: {error}", niri_xmb.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if output.status.success() {
        Ok(stdout)
    } else {
        Err(if stderr.is_empty() { stdout } else { stderr })
    }
}

fn write_and_validate(niri_xmb: &Path, temp: &Path, text: &str) -> Result<(), String> {
    write_text(temp, text)?;
    run_niri(
        niri_xmb,
        &["--config", &temp.to_string_lossy(), "config-check"],
    )?;
    Ok(())
}

fn write_text(temp: &Path, text: &str) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp)
        .map_err(|error| format!("{}: {error}", temp.display()))?;
    use std::io::Write;
    file.write_all(text.as_bytes())
        .map_err(|error| format!("{}: {error}", temp.display()))?;
    file.sync_all()
        .map_err(|error| format!("{}: {error}", temp.display()))?;
    Ok(())
}

pub(crate) fn replace_atomically(path: &Path, temp: &Path) -> Result<()> {
    let metadata = fs::metadata(path).with_context(|| format!("{}", path.display()))?;
    fs::set_permissions(temp, metadata.permissions())
        .with_context(|| format!("{}", temp.display()))?;
    fs::rename(temp, path).with_context(|| format!("{}", path.display()))?;
    if let Some(parent) = path.parent()
        && let Ok(dir) = fs::File::open(parent)
    {
        let _ = dir.sync_all();
    }
    Ok(())
}

pub(crate) fn temp_path(path: &Path) -> PathBuf {
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.toml");
    path.with_file_name(format!(".{file}.studio-{}.tmp", std::process::id()))
}

pub(crate) fn sha256(text: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub(crate) fn apply_patch(source: &str, patch: &Value) -> Result<String> {
    let mut document = source.parse::<toml_edit::DocumentMut>()?;
    if let Some(remove) = patch.get("remove").and_then(Value::as_array) {
        for path in remove.iter().filter_map(Value::as_str) {
            remove_path(&mut document, path);
        }
    }
    let Some(set) = patch.get("set").and_then(Value::as_object) else {
        return Ok(document.to_string());
    };
    for (path, value) in set {
        set_path(&mut document, path, value)?;
    }
    Ok(document.to_string())
}

fn set_path(document: &mut toml_edit::DocumentMut, path: &str, value: &Value) -> Result<()> {
    let (parent, key) = split_path(path)?;
    if path == "bars" || path == "popup.placements" || path == "gamepad.navi.modset" {
        let item = array_of_tables(value)?;
        set_table_item(document.as_table_mut(), &parent, key, item)?;
        return Ok(());
    }
    let item = json_item(value)?;
    set_table_item(document.as_table_mut(), &parent, key, item)
}

fn split_path(path: &str) -> Result<(Vec<&str>, &str)> {
    let mut parts = path.split('.').collect::<Vec<_>>();
    let key = parts.pop().context("empty patch path")?;
    if key.is_empty() || parts.iter().any(|part| part.is_empty()) {
        anyhow::bail!("invalid patch path {path:?}");
    }
    Ok((parts, key))
}

fn table_mut<'a>(
    table: &'a mut toml_edit::Table,
    parts: &[&str],
) -> Result<&'a mut toml_edit::Table> {
    let mut current = table;
    for part in parts {
        if !current.contains_key(part) {
            current.insert(part, toml_edit::Item::Table(toml_edit::Table::new()));
        }
        let item = current
            .get_mut(part)
            .with_context(|| format!("missing table {part}"))?;
        current = item
            .as_table_mut()
            .with_context(|| format!("{part} is not a table"))?;
    }
    Ok(current)
}

fn set_table_item(
    root: &mut toml_edit::Table,
    parent: &[&str],
    key: &str,
    item: toml_edit::Item,
) -> Result<()> {
    table_mut(root, parent)?.insert(key, item);
    Ok(())
}

fn remove_path(document: &mut toml_edit::DocumentMut, path: &str) {
    let Ok((parent, key)) = split_path(path) else {
        return;
    };
    let Some(root) = find_table_mut(document.as_table_mut(), &parent) else {
        return;
    };
    root.remove(key);
}

fn find_table_mut<'a>(
    table: &'a mut toml_edit::Table,
    parts: &[&str],
) -> Option<&'a mut toml_edit::Table> {
    let mut current = table;
    for part in parts {
        current = current.get_mut(part)?.as_table_mut()?;
    }
    Some(current)
}

fn json_item(value: &Value) -> Result<toml_edit::Item> {
    Ok(match value {
        Value::Object(_) => toml_edit::Item::Table(json_table(value)?),
        Value::Array(_) => toml_edit::Item::Value(json_value(value)?),
        _ => toml_edit::Item::Value(json_value(value)?),
    })
}

fn json_table(value: &Value) -> Result<toml_edit::Table> {
    let object = value.as_object().context("expected object")?;
    let mut table = toml_edit::Table::new();
    for (key, value) in object {
        if value.is_object() {
            table.insert(key, toml_edit::Item::Table(json_table(value)?));
        } else {
            table.insert(key, toml_edit::Item::Value(json_value(value)?));
        }
    }
    Ok(table)
}

fn json_value(value: &Value) -> Result<toml_edit::Value> {
    Ok(match value {
        Value::Null => anyhow::bail!("null is not a TOML value"),
        Value::Bool(value) => (*value).into(),
        Value::Number(value) => {
            if let Some(integer) = value.as_i64() {
                integer.into()
            } else {
                value.as_f64().context("invalid number")?.into()
            }
        }
        Value::String(value) => value.as_str().into(),
        Value::Array(values) => {
            let mut array = toml_edit::Array::new();
            for value in values {
                if value.is_object() {
                    array.push(toml_edit::Value::InlineTable(json_inline_table(value)?));
                } else {
                    array.push(json_value(value)?);
                }
            }
            toml_edit::Value::Array(array)
        }
        Value::Object(_) => toml_edit::Value::InlineTable(json_inline_table(value)?),
    })
}

fn json_inline_table(value: &Value) -> Result<toml_edit::InlineTable> {
    let object = value.as_object().context("expected object")?;
    let mut table = toml_edit::InlineTable::new();
    for (key, value) in object {
        table.insert(key, json_value(value)?);
    }
    Ok(table)
}

fn array_of_tables(value: &Value) -> Result<toml_edit::Item> {
    let values = value.as_array().context("expected array")?;
    if values.is_empty() {
        return json_item(value);
    }
    let mut tables = toml_edit::ArrayOfTables::new();
    for value in values {
        tables.push(json_table(value)?);
    }
    Ok(toml_edit::Item::ArrayOfTables(tables))
}

#[cfg(test)]
mod persistence_tests {
    use super::super::*;
    use super::*;
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn numeric_editor_values_keep_precision_and_invalid_text() {
        assert_eq!(parse_number_value("0.0"), json!(0.0));
        assert_eq!(parse_number_value("0.125"), json!(0.125));
        assert_eq!(parse_number_value("not-a-number"), json!("not-a-number"));
        assert_eq!(parse_unsigned_value("-1"), json!("-1"));
        assert_eq!(parse_signed_value("-1"), json!(-1));
    }
    #[test]
    fn numeric_model_and_slider_values_use_compact_integer_text() {
        assert_eq!(numeric_value_text(&json!(1.0)), "1");
        assert_eq!(numeric_value_text(&json!(1)), "1");
        assert_eq!(numeric_value_text(&json!(1.25)), "1.25");
        assert_eq!(format_f64_editor_value(1.0), "1");
        assert_eq!(format_f64_editor_value(1.25), "1.25");
    }
    #[test]
    fn numeric_editor_preserves_intermediate_decimal_text() {
        assert_eq!(parse_number_value("."), json!("."));
        assert_eq!(parse_number_value("1."), json!(1.0));
        assert_eq!(numeric_value_text(&Value::String("1.".into())), "1.");
        assert!(is_intermediate_numeric("."));
        assert!(!is_intermediate_numeric("1."));
        assert!(!is_intermediate_numeric(".1"));
    }
    #[test]
    fn patch_only_changes_edited_leaves_and_binding_entries() {
        let before = json!({
            "popup": {"width": 920, "height": 250},
            "gamepad": {"preset": "auto", "navi": {"bindings": {"BTN_SOUTH": "pointer.left"}}}
        });
        let mut after = before.clone();
        after["popup"]["width"] = json!("15%");
        after["gamepad"]["preset"] = json!("xbox");
        after["gamepad"]["navi"]["bindings"]["BTN_EAST"] = json!("pointer.right");
        after["gamepad"]["navi"]["bindings"]
            .as_object_mut()
            .unwrap()
            .remove("BTN_SOUTH");
        let patch = compute_patch(&before, &after);
        assert_eq!(patch.set["popup.width"], "15%");
        assert_eq!(patch.set["gamepad.preset"], "xbox");
        assert_eq!(patch.set["gamepad.navi.bindings.BTN_EAST"], "pointer.right");
        assert_eq!(patch.remove, vec!["gamepad.navi.bindings.BTN_SOUTH"]);
        assert!(!patch.set.contains_key("popup.height"));
    }
    #[test]
    fn patch_sets_modsets_as_whole_values_and_preserves_toml_comments() {
        let before = template_model().clone();
        let mut after = before.clone();
        after["gamepad"]["navi"]["modset"][0]["name"] = json!("Navigation");
        after["gamepad"]["navi"]["modset"][2]["bindings"]["BTN_SOUTH"] = json!("key.q");
        let patch = compute_patch(&before, &after);
        assert_eq!(
            patch.set["gamepad.navi.modset"],
            after["gamepad"]["navi"]["modset"]
        );
        assert_eq!(patch.set.len(), 1);
        let saved = apply_patch("# keep comment\n", &patch.to_json()).unwrap();
        assert!(saved.contains("# keep comment"));
        let restored = niri_xmb::config::Config::from_toml_str(&saved, Path::new(".")).unwrap();
        assert_eq!(
            serde_json::to_value(restored.gamepad.navi.modset).unwrap(),
            after["gamepad"]["navi"]["modset"]
        );
        after["gamepad"]["navi"]["modset"] = json!([]);
        let patch = compute_patch(&before, &after);
        let source = toml::to_string(&niri_xmb::config::Config::default()).unwrap();
        let saved = apply_patch(&source, &patch.to_json()).unwrap();
        let restored = niri_xmb::config::Config::from_toml_str(&saved, Path::new(".")).unwrap();
        assert!(
            restored.gamepad.navi.modset.is_empty(),
            "deleting all entries must not restore defaults on reload"
        );
    }
    #[test]
    fn patch_is_empty_for_unchanged_model_and_removes_nulls() {
        let before = json!({"theme": "theme.toml", "gamepad": {"enabled": true}});
        assert!(compute_patch(&before, &before).is_empty());
        let mut after = before.clone();
        after["theme"] = Value::Null;
        let patch = compute_patch(&before, &after);
        assert_eq!(patch.remove, vec!["theme"]);
        assert!(patch.set.is_empty());
    }
    #[test]
    fn patch_preserves_comments_unknown_fields_and_unrelated_tables() {
        let source = r#"# top comment
[popup]
width = 920 # keep this comment
height = 250
unknown_popup_field = "keep me"

[peek]
on_window_focus = true # unknown to the current Rust schema

[gamepad]
enabled = true
preset = "auto"
unknown_gamepad_field = 7
"#;
        let patch = json!({"set": {"popup.width": "15%", "gamepad.preset": "xbox"}, "remove": []});
        let output = apply_patch(source, &patch).unwrap();
        assert!(output.contains("unknown_popup_field = \"keep me\""));
        assert!(output.contains("on_window_focus = true"));
        assert!(output.contains("unknown_gamepad_field = 7"));
        assert!(output.contains("width = \"15%\""));
        assert!(output.contains("preset = \"xbox\""));
        assert!(output.contains("# top comment"));
    }
    #[test]
    fn patch_sets_bars_and_placements_as_tables() {
        let source = "[popup]\nwidth = 920\n";
        let patch = json!({
            "set": {
                "bars": [{"output": "eDP-1", "edge": "top", "align": "start", "width": 420, "height": 38}],
                "popup.placements": [{"output": "HDMI-A-1", "x": "center", "y": "top", "margin": "4%"}]
            },
            "remove": []
        });
        let output = apply_patch(source, &patch).unwrap();
        assert!(output.contains("[[bars]]"));
        assert!(output.contains("[[popup.placements]]"));
        assert!(output.contains("margin = \"4%\""));
    }
    #[test]
    fn patch_removes_binding_without_creating_parent_tables() {
        let source = "[gamepad.navi.bindings]\nBTN_SOUTH = \"pointer.left\"\n";
        let patch =
            json!({"set": {}, "remove": ["gamepad.navi.bindings.BTN_SOUTH", "missing.table.key"]});
        let output = apply_patch(source, &patch).unwrap();
        assert!(!output.contains("BTN_SOUTH"));
        assert!(!output.contains("[missing.table]"));
    }
    #[test]
    fn theme_owned_style_edits_leave_the_config_patch() {
        let keys = ["background", "accent"]
            .into_iter()
            .map(str::to_string)
            .collect::<BTreeSet<_>>();
        let mut patch = Patch::default();
        patch
            .set
            .insert("style.background".into(), json!("#FF112233"));
        patch.set.insert("style.panel_radius".into(), json!(20.0));
        patch
            .set
            .insert("theme".into(), json!("themes/custom-1.toml"));
        let (config, theme) = split_theme_patch(patch, &keys);
        assert_eq!(theme.set["style.background"], json!("#FF112233"));
        assert!(!config.set.contains_key("style.background"));
        assert_eq!(config.set["style.panel_radius"], json!(20.0));
        assert_eq!(config.set["theme"], json!("themes/custom-1.toml"));
    }

    #[test]
    fn editing_through_the_document_split_writes_the_right_file() {
        let loaded = json!({
            "theme": "themes/t.toml",
            "style": {
                "background": "#FF111111",
                "accent": "#FF445566",
                "panel_radius": 12.0
            }
        });
        let theme = ThemeFile {
            keys: ["background".to_string()].into_iter().collect(),
            ..ThemeFile::default()
        };
        let mut model = loaded.clone();
        model["style"]["background"] = json!("#FFAABBCC");
        let (config, theme_patch) =
            document_patches(&loaded, &loaded["style"], &model, Some(&theme));
        assert!(config.set.is_empty(), "{config:?}");
        assert_eq!(theme_patch.set["style.background"], "#FFAABBCC");

        model["style"]["panel_radius"] = json!(18.0);
        let (config, theme_patch) =
            document_patches(&loaded, &loaded["style"], &model, Some(&theme));
        assert!(!config.set.contains_key("style.background"));
        assert_eq!(config.set["style.panel_radius"], json!(18.0));
        assert_eq!(theme_patch.set["style.background"], "#FFAABBCC");

        // Undo returns the model to the loaded values: nothing is pending.
        let (config, theme_patch) =
            document_patches(&loaded, &loaded["style"], &loaded, Some(&theme));
        assert!(config.is_empty(), "{config:?}");
        assert!(theme_patch.is_empty(), "{theme_patch:?}");
    }

    #[test]
    fn theme_switch_shows_the_theme_values_over_the_config_style() {
        let dir = test_dir("theme-display");
        fs::create_dir_all(dir.join("themes")).unwrap();
        let source = r##"theme = "themes/t.toml"
[style]
background = "#FF000000"
accent = "#FF445566"
panel_radius = 20.0
"##;
        fs::write(
            dir.join("themes/t.toml"),
            "[style]\nbackground = \"#FF778899\"\n",
        )
        .unwrap();
        let base = config_base_style(source, &dir).expect("base style");
        assert_eq!(base["background"], json!("#FF000000"));
        let merged = style_for_theme(&base, Some("themes/t.toml"), &dir).expect("merged style");
        assert_eq!(merged["background"], json!("#FF778899"));
        assert_eq!(merged["accent"], json!("#FF445566"));
        assert_eq!(merged["panel_radius"], json!(20.0));
        let plain = style_for_theme(&base, None, &dir).expect("base style");
        assert_eq!(plain["background"], json!("#FF000000"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn theme_switch_keeps_edits_the_old_theme_did_not_own() {
        let base = json!({"background": "#FF000000", "accent": "#FF111111", "radius": 12.0});
        let current = json!({"background": "#FFAAAAAA", "accent": "#FF222222", "radius": 30.0});
        let old_keys = ["background".to_string()].into_iter().collect();
        let switched = theme_switch_base(&base, &current, &old_keys);
        // The old theme's background is replaced by the config's own value.
        assert_eq!(switched["background"], "#FF000000");
        // Edits to keys no theme controls survive the switch.
        assert_eq!(switched["accent"], "#FF222222");
        assert_eq!(switched["radius"], json!(30.0));
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A config plus theme pair as the studio edits it: `[style].background`
    /// is theme-owned, `[style].panel_radius` is not.
    fn theme_documents(dir: &Path) -> (String, String) {
        fs::create_dir_all(dir.join("themes")).unwrap();
        let config = "# keep me\n[style]\nbackground = \"#FF000000\"\naccent = \"#FF445566\"\npanel_radius = 12.0\n# theme comment stays\n";
        let theme = "# theme comment\n[style]\nbackground = \"#FF111111\"\n";
        fs::write(dir.join("config.toml"), config).unwrap();
        fs::write(dir.join("themes/t.toml"), theme).unwrap();
        (config.to_string(), theme.to_string())
    }

    #[test]
    fn saving_writes_theme_owned_fields_to_the_theme_file_only() {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("theme-save");
        let (config_body, _theme_before) = theme_documents(&dir);
        let config_path = dir.join("config.toml");
        let config_source = format!("theme = \"themes/t.toml\"\n{}", config_body.trim_end());
        fs::write(&config_path, &config_source).unwrap();
        let theme = ThemeFile::load("themes/t.toml", &dir).expect("theme file");
        assert!(theme.keys.contains("background"));

        let loaded = load_config(&niri, &json!({"path": config_path.display().to_string()}));
        assert_eq!(loaded["ok"], true, "{loaded}");
        assert_eq!(loaded["config"]["style"]["background"], "#FF111111");

        let mut model = loaded["config"].clone();
        model["style"]["background"] = json!("#FFAABBCC");
        model["style"]["panel_radius"] = json!(18.0);
        let patch = compute_patch(&loaded["config"].clone(), &model);
        let (config_patch, theme_patch) = split_theme_patch(patch, &theme.keys);
        assert_eq!(theme_patch.set["style.background"], "#FFAABBCC");
        assert_eq!(config_patch.set["style.panel_radius"], 18.0);
        assert!(!config_patch.set.contains_key("style.background"));

        let result = validate_patch(
            &niri,
            &json!({
                "path": config_path.display().to_string(),
                "sha256": sha256(&config_source),
                "patch": config_patch.to_json(),
                "theme": {
                    "path": theme.path.display().to_string(),
                    "sha256": theme.sha256,
                    "patch": theme_patch.to_json()
                }
            }),
            true,
        );
        assert_eq!(result["ok"], true, "{result}");
        let saved_config = fs::read_to_string(&config_path).unwrap();
        let saved_theme = fs::read_to_string(dir.join("themes/t.toml")).unwrap();
        assert!(
            saved_theme.contains("background = \"#FFAABBCC\""),
            "theme file kept the old value:\n{saved_theme}"
        );
        assert!(saved_theme.contains("# theme comment"));
        assert!(
            saved_config.contains("background = \"#FF000000\""),
            "config [style] was touched:\n{saved_config}"
        );
        assert!(saved_config.contains("panel_radius = 18.0"));
        assert!(saved_config.contains("accent = \"#FF445566\""));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_theme_only_save_does_not_rewrite_config_toml() {
        use std::os::unix::fs::MetadataExt;
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("theme-only");
        let (config_body, _) = theme_documents(&dir);
        let config_path = dir.join("config.toml");
        let config_source = format!("theme = \"themes/t.toml\"\n{}", config_body.trim_end());
        fs::write(&config_path, &config_source).unwrap();
        let theme = ThemeFile::load("themes/t.toml", &dir).expect("theme file");
        let inode = fs::metadata(&config_path).unwrap().ino();

        let result = validate_patch(
            &niri,
            &json!({
                "path": config_path.display().to_string(),
                "sha256": sha256(&config_source),
                "patch": {"set": {}, "remove": []},
                "theme": {
                    "path": theme.path.display().to_string(),
                    "sha256": theme.sha256,
                    "patch": {"set": {"style.background": "#FFAABBCC"}, "remove": []}
                }
            }),
            true,
        );
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(fs::metadata(&config_path).unwrap().ino(), inode);
        assert_eq!(fs::read_to_string(&config_path).unwrap(), config_source);
        assert!(
            fs::read_to_string(dir.join("themes/t.toml"))
                .unwrap()
                .contains("#FFAABBCC")
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_failed_theme_write_is_reported_and_config_is_untouched() {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("theme-fail");
        theme_documents(&dir);
        let config_path = dir.join("config.toml");
        let config_source = format!(
            "theme = \"themes/t.toml\"\n{}",
            fs::read_to_string(&config_path).unwrap().trim_end()
        );
        fs::write(&config_path, &config_source).unwrap();
        let theme_path = dir.join("themes/t.toml");
        let theme = ThemeFile::load("themes/t.toml", &dir).expect("theme file");
        // Block the theme temp file so the atomic write cannot start.
        fs::create_dir(temp_path(&theme_path)).unwrap();

        let result = validate_patch(
            &niri,
            &json!({
                "path": config_path.display().to_string(),
                "sha256": sha256(&config_source),
                "patch": {"set": {"style.panel_radius": 18.0}, "remove": []},
                "theme": {
                    "path": theme.path.display().to_string(),
                    "sha256": theme.sha256,
                    "patch": {"set": {"style.background": "#FFAABBCC"}, "remove": []}
                }
            }),
            true,
        );
        assert_eq!(result["ok"], false, "{result}");
        let error = result["error"].as_str().unwrap_or("");
        assert!(error.contains("theme"), "{error}");
        assert_eq!(fs::read_to_string(&config_path).unwrap(), config_source);
        assert_eq!(
            fs::read_to_string(&theme_path).unwrap(),
            "# theme comment\n[style]\nbackground = \"#FF111111\"\n"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn real_schema_accepts_a_patched_example() {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-real-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(
            &path,
            include_str!("../../../../config/niri-xmb.toml.example"),
        )
        .unwrap();
        let loaded = load_config(&niri, &json!({"path": path.display().to_string()}));
        assert_eq!(loaded["ok"], true, "{loaded}");
        let before = fs::read_to_string(&path).unwrap();
        let result = validate_patch(
            &niri,
            &json!({
                "path": path.display().to_string(),
                "sha256": sha256(&before),
                "patch": {"set": {"popup.width": "15%", "style.accent": "#ff112233"}, "remove": []}
            }),
            true,
        );
        assert_eq!(result["ok"], true, "{result}");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("width = \"15%\""));
        assert!(saved.contains("accent = \"#ff112233\""));
        fs::remove_dir_all(&dir).ok();
    }
    #[test]
    fn atomic_replace_swaps_file_contents() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("config.toml");
        fs::write(&target, "old\n").unwrap();
        let temp = temp_path(&target);
        fs::write(&temp, "new\n").unwrap();
        replace_atomically(&target, &temp).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "new\n");
        assert!(!temp.exists());
        fs::remove_dir_all(&dir).ok();
    }
}
