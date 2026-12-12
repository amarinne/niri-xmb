//! Pending-changes list: readable before/after values and the "open in the
//! default editor / file manager" actions behind the Changes popover.

use crate::model::{Patch, get_path};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// One edited path with its old and new value as short text, and the file the
/// change is written to.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ChangeRow {
    /// File the change goes to: `config.toml` or the selected theme file.
    pub(super) file: String,
    pub(super) path: String,
    pub(super) before: String,
    pub(super) after: String,
    pub(super) removed: bool,
}

const MAX_VALUE_CHARS: usize = 40;

pub(super) fn change_rows(loaded: &Value, patch: &Patch, file: &str) -> Vec<ChangeRow> {
    let set = patch.set.iter().flat_map(|(path, value)| {
        let before = get_path(loaded, path);
        if path == "gamepad.navi.modset" {
            let mut rows = Vec::new();
            modset_rows(&mut rows, file, path, before, Some(value));
            rows
        } else {
            vec![ChangeRow {
                file: file.to_string(),
                path: path.clone(),
                before: display_value(before),
                after: display_value(Some(value)),
                removed: false,
            }]
        }
    });
    let removed = patch.remove.iter().map(|path| ChangeRow {
        file: file.to_string(),
        path: path.clone(),
        before: display_value(get_path(loaded, path)),
        after: "removed".to_string(),
        removed: true,
    });
    set.chain(removed).collect()
}

/// Saving replaces the ordered list atomically. Review shows its edited leaves
/// so a binding change cannot disappear inside a shortened array value.
fn modset_rows(
    rows: &mut Vec<ChangeRow>,
    file: &str,
    path: &str,
    before: Option<&Value>,
    after: Option<&Value>,
) {
    if before == after {
        return;
    }
    if before.is_some_and(Value::is_object) || after.is_some_and(Value::is_object) {
        let keys: std::collections::BTreeSet<_> = before
            .into_iter()
            .chain(after)
            .filter_map(Value::as_object)
            .flat_map(|map| map.keys())
            .collect();
        for key in keys {
            modset_rows(
                rows,
                file,
                &format!("{path}.{key}"),
                before.and_then(|value| value.get(key)),
                after.and_then(|value| value.get(key)),
            );
        }
    } else if before.is_some_and(Value::is_array) || after.is_some_and(Value::is_array) {
        let count = before
            .into_iter()
            .chain(after)
            .filter_map(Value::as_array)
            .map(Vec::len)
            .max()
            .unwrap_or(0);
        for index in 0..count {
            modset_rows(
                rows,
                file,
                &format!("{path}.{index}"),
                before.and_then(|value| value.get(index)),
                after.and_then(|value| value.get(index)),
            );
        }
    } else {
        rows.push(ChangeRow {
            file: file.into(),
            path: path.into(),
            before: display_value(before),
            after: after.map_or_else(|| "removed".into(), |value| display_value(Some(value))),
            removed: after.is_none(),
        });
    }
}

/// Short, human text for a config value. Floats drop float noise
/// (0.30000000000000004 reads as 0.3); long arrays and tables are cut.
pub(super) fn display_value(value: Option<&Value>) -> String {
    let text = match value {
        None | Some(Value::Null) => "unset".to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => match number.as_f64() {
            Some(float) if number.is_f64() => {
                let text = format!("{float:.4}");
                text.trim_end_matches('0').trim_end_matches('.').to_string()
            }
            _ => number.to_string(),
        },
        Some(Value::String(text)) => format!("\"{text}\""),
        Some(other) => other.to_string(),
    };
    if text.chars().count() > MAX_VALUE_CHARS {
        let cut = text.chars().take(MAX_VALUE_CHARS - 1).collect::<String>();
        format!("{cut}…")
    } else {
        text
    }
}

/// Where the validated candidate TOML is written for the external editor.
pub(super) fn preview_path() -> PathBuf {
    std::env::temp_dir().join("niri-xmb-config-preview.toml")
}

/// Hand a file or folder to the desktop's default handler (text editor for a
/// TOML file, file manager for a folder) without waiting for it.
pub(super) fn open_external(path: &Path) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("xdg-open {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::compute_patch;
    use serde_json::json;

    #[test]
    fn modset_binding_and_activator_edits_show_the_exact_changed_fields() {
        let before = json!({"gamepad":{"navi":{"modset":[{"name":"Custom","activator":["BTN_WEST"],"bindings":{"BTN_SOUTH":"key.a"}}]}}});
        let mut after = before.clone();
        after["gamepad"]["navi"]["modset"][0]["bindings"]["BTN_SOUTH"] = json!("key.b");
        after["gamepad"]["navi"]["modset"][0]["activator"] = json!(["ABS_Z"]);
        after["gamepad"]["navi"]["modset"]
            .as_array_mut()
            .unwrap()
            .push(json!({"activator": ["BTN_NORTH"], "bindings": {}}));
        let patch = compute_patch(&before, &after);
        assert_eq!(patch.set.len(), 1);
        let rows = change_rows(&before, &patch, "config.toml");
        assert_eq!(rows.len(), 3);
        let binding = rows
            .iter()
            .find(|row| row.path.ends_with("bindings.BTN_SOUTH"))
            .unwrap();
        assert_eq!(binding.before, "\"key.a\"");
        assert_eq!(binding.after, "\"key.b\"");
        let activator = rows
            .iter()
            .find(|row| row.path.ends_with("activator.0"))
            .unwrap();
        assert_eq!(activator.before, "\"BTN_WEST\"");
        assert_eq!(activator.after, "\"ABS_Z\"");
        let deleted = change_rows(&after, &compute_patch(&after, &before), "config.toml");
        assert!(
            deleted
                .iter()
                .any(|row| row.path.ends_with("modset.1.activator.0") && row.removed)
        );
    }

    #[test]
    fn rows_show_old_and_new_values() {
        let before =
            json!({"gamepad": {"navi": {"pointer": {"scroll_invert_x": false, "speed": 1.5}}}});
        let after = json!({"gamepad": {"navi": {"pointer": {"scroll_invert_x": true, "speed": 1.5, "scroll_invert_y": true}}}});
        let rows = change_rows(&before, &compute_patch(&before, &after), "config.toml");
        assert_eq!(
            rows,
            vec![
                ChangeRow {
                    file: "config.toml".into(),
                    path: "gamepad.navi.pointer.scroll_invert_x".into(),
                    before: "false".into(),
                    after: "true".into(),
                    removed: false,
                },
                ChangeRow {
                    file: "config.toml".into(),
                    path: "gamepad.navi.pointer.scroll_invert_y".into(),
                    before: "unset".into(),
                    after: "true".into(),
                    removed: false,
                },
            ]
        );
    }

    #[test]
    fn rows_name_the_file_each_change_is_written_to() {
        let before = json!({"style": {"background": "#ff112233", "accent": "#ff445566"}});
        let after = json!({"style": {"background": "#ff778899", "accent": "#ff445566"}});
        let rows = change_rows(
            &before,
            &compute_patch(&before, &after),
            "themes/custom-1.toml",
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].file, "themes/custom-1.toml");
        assert_eq!(rows[0].path, "style.background");
    }

    #[test]
    fn rows_list_both_document_targets() {
        let config_loaded = json!({"popup": {"width": "30%"}});
        let config_after = json!({"popup": {"width": "32%"}});
        let theme_loaded = json!({"style": {"background": "#ff112233"}});
        let theme_after = json!({"style": {"background": "#ff778899"}});
        let mut rows = change_rows(
            &config_loaded,
            &compute_patch(&config_loaded, &config_after),
            "config.toml",
        );
        rows.extend(change_rows(
            &theme_loaded,
            &compute_patch(&theme_loaded, &theme_after),
            "themes/custom-1.toml",
        ));
        assert_eq!(
            rows.iter().map(|row| row.file.as_str()).collect::<Vec<_>>(),
            vec!["config.toml", "themes/custom-1.toml"]
        );
    }

    #[test]
    fn removed_keys_keep_their_old_value() {
        let before = json!({"popup": {"width": "30%"}});
        let after = json!({"popup": {}});
        let rows = change_rows(&before, &compute_patch(&before, &after), "config.toml");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].before, "\"30%\"");
        assert!(rows[0].removed);
    }

    #[test]
    fn values_are_short_and_free_of_float_noise() {
        assert_eq!(display_value(Some(&json!(0.30000000000000004))), "0.3");
        assert_eq!(display_value(Some(&json!(96.0))), "96");
        assert_eq!(display_value(Some(&json!(12))), "12");
        let long = json!([0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1]);
        let text = display_value(Some(&long));
        assert_eq!(text.chars().count(), MAX_VALUE_CHARS);
        assert!(text.ends_with('…'));
    }
}
