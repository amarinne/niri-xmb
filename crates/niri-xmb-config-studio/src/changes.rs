//! Pending-changes list: readable before/after values and the "open in the
//! default editor / file manager" actions behind the Changes popover.

use crate::model::{Patch, get_path};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// One edited config path with its old and new value as short text.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ChangeRow {
    pub(super) path: String,
    pub(super) before: String,
    pub(super) after: String,
    pub(super) removed: bool,
}

const MAX_VALUE_CHARS: usize = 40;

pub(super) fn change_rows(loaded: &Value, patch: &Patch) -> Vec<ChangeRow> {
    let set = patch.set.iter().map(|(path, value)| ChangeRow {
        path: path.clone(),
        before: display_value(get_path(loaded, path)),
        after: display_value(Some(value)),
        removed: false,
    });
    let removed = patch.remove.iter().map(|path| ChangeRow {
        path: path.clone(),
        before: display_value(get_path(loaded, path)),
        after: "removed".to_string(),
        removed: true,
    });
    set.chain(removed).collect()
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
    fn rows_show_old_and_new_values() {
        let before =
            json!({"gamepad": {"navi": {"pointer": {"scroll_invert_x": false, "speed": 1.5}}}});
        let after = json!({"gamepad": {"navi": {"pointer": {"scroll_invert_x": true, "speed": 1.5, "scroll_invert_y": true}}}});
        let rows = change_rows(&before, &compute_patch(&before, &after));
        assert_eq!(
            rows,
            vec![
                ChangeRow {
                    path: "gamepad.navi.pointer.scroll_invert_x".into(),
                    before: "false".into(),
                    after: "true".into(),
                    removed: false,
                },
                ChangeRow {
                    path: "gamepad.navi.pointer.scroll_invert_y".into(),
                    before: "unset".into(),
                    after: "true".into(),
                    removed: false,
                },
            ]
        );
    }

    #[test]
    fn removed_keys_keep_their_old_value() {
        let before = json!({"popup": {"width": "30%"}});
        let after = json!({"popup": {}});
        let rows = change_rows(&before, &compute_patch(&before, &after));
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
