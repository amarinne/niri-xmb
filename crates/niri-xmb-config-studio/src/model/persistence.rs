//! Config/theme file persistence, TOML patching, and daemon CLI validation/restart boundary.

use super::patch::expand_home;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn next_scratch_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn non_empty_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn sync_parent_dir(path: &Path) {
    let parent = non_empty_parent(path);
    if let Ok(dir) = fs::File::open(parent) {
        let _ = dir.sync_all();
    }
}

/// Resolve `path` to its canonical target when `path` is a symlink so atomic
/// renames update the target in place instead of replacing the symlink.
fn resolve_write_target(path: &Path) -> Result<PathBuf, String> {
    let meta =
        fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if meta.file_type().is_symlink() {
        fs::canonicalize(path)
            .map_err(|error| format!("{}: broken symlink: {error}", path.display()))
    } else {
        Ok(path.to_path_buf())
    }
}

pub(crate) fn load_config(niri_xmb: &Path, payload: &Value) -> Value {
    let path = payload.get("path").and_then(Value::as_str).unwrap_or("");
    let path = expand_home(path);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return json!({
                "ok": false,
                "missing": true,
                "path": path.display().to_string(),
                "error": format!("{}: {error}", path.display()),
            });
        }
        Err(error) => {
            return json!({
                "ok": false,
                "missing": false,
                "error": format!("{}: {error}", path.display()),
            });
        }
        Ok(meta) if meta.file_type().is_symlink() => {
            if let Err(error) = fs::canonicalize(&path) {
                return json!({
                    "ok": false,
                    "missing": false,
                    "error": format!("{}: broken symlink: {error}", path.display()),
                });
            }
        }
        Ok(_) => {}
    }
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            return json!({
                "ok": false,
                "missing": false,
                "error": format!("{}: {error}", path.display()),
            });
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
                json!({"ok": false, "missing": false, "error": format!("config-json returned invalid JSON: {error}")})
            }
        },
        Err(error) => json!({"ok": false, "missing": false, "error": error}),
    }
}

/// Minimal starter TOML written on the first Save to an absent config path so
/// only edited settings (plus `bars_enabled`) land on disk without dumping
/// hundreds of lines of untouched gamepad boilerplate.
pub(crate) const MINIMAL_STARTER_CONFIG: &str = "\
# niri-xmb configuration.\n\
# Run `niri-xmb config-check` to validate, or `niri-xmb print-default-config` for every option.\n\n\
bars_enabled = true\n";

/// Load the daemon's built-in effective defaults and minimal starter text
/// without writing any file at the user's config path.
pub(crate) fn load_default_config(_niri_xmb: &Path) -> Value {
    match serde_json::to_value(niri_xmb::config::Config::default()) {
        Ok(config) => json!({
            "ok": true,
            "text": MINIMAL_STARTER_CONFIG,
            "config": config,
        }),
        Err(error) => {
            json!({"ok": false, "error": format!("default config failed to serialize: {error}")})
        }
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

/// Extract the `[style]` keys and JSON values from patched theme TOML so a
/// partial save can advance the editor's theme baseline without re-reading.
fn theme_style_snapshot(theme_text: &str) -> (Vec<String>, Value) {
    let Ok(parsed) = toml::from_str::<toml::Value>(theme_text) else {
        return (Vec::new(), Value::Object(serde_json::Map::new()));
    };
    let Some(table) = parsed.get("style").and_then(toml::Value::as_table) else {
        return (Vec::new(), Value::Object(serde_json::Map::new()));
    };
    let mut keys: Vec<String> = table.keys().cloned().collect();
    keys.sort();
    let style = serde_json::to_value(table).unwrap_or_else(|_| json!({}));
    (keys, style)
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
    validate_patch_with_hooks(niri_xmb, payload, save, || {}, || {})
}

fn validate_patch_with_hooks(
    niri_xmb: &Path,
    payload: &Value,
    save: bool,
    before_precommit_recheck: impl FnOnce(),
    after_theme_rename: impl FnOnce(),
) -> Value {
    let Some(path) = payload.get("path").and_then(Value::as_str) else {
        return json!({"ok": false, "error": "missing path"});
    };
    let path = expand_home(path);
    let create = payload
        .get("create")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let Some(patch) = payload.get("patch") else {
        return json!({"ok": false, "error": "missing patch"});
    };

    let expected_config_sha = payload.get("sha256").and_then(Value::as_str);
    let (config_target, current, config_edit) = if create {
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() && fs::canonicalize(&path).is_err() => {
                return json!({
                    "ok": false,
                    "error": format!("{}: broken symlink", path.display()),
                });
            }
            Ok(_) => {
                return json!({
                    "ok": false,
                    "conflict": true,
                    "error": format!("{}: file already exists; reload before saving", path.display()),
                });
            }
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return json!({"ok": false, "error": format!("{}: {error}", path.display())});
            }
            Err(_) => {}
        }
        let base_text = payload
            .get("base_text")
            .and_then(Value::as_str)
            .unwrap_or(MINIMAL_STARTER_CONFIG)
            .to_string();
        (path.clone(), base_text, true)
    } else {
        let target = match resolve_write_target(&path) {
            Ok(target) => target,
            Err(error) => return json!({"ok": false, "error": error}),
        };
        let current = match fs::read_to_string(&target) {
            Ok(text) => text,
            Err(error) => {
                return json!({"ok": false, "error": format!("{}: {error}", path.display())});
            }
        };
        if let Some(expected) = expected_config_sha
            && sha256(&current) != expected
        {
            return json!({
                "ok": false,
                "conflict": true,
                "error": "config changed on disk since it was loaded; reload before saving",
            });
        }
        (target, current, !patch_is_empty(patch))
    };

    let candidate = match apply_patch(&current, patch) {
        Ok(candidate) => candidate,
        Err(error) => return json!({"ok": false, "error": error.to_string()}),
    };

    // Read the theme first: its content is merged into the candidate config,
    // so the validator must see the patched file, not the old one.
    struct StagedTheme {
        edit: ThemeEdit,
        target: PathBuf,
        text: String,
    }
    let mut theme_candidate: Option<StagedTheme> = None;
    if let Some(theme) = payload.get("theme") {
        let edit = match read_theme_edit(theme) {
            Ok(edit) => edit,
            Err(error) => return json!({"ok": false, "error": error}),
        };
        let target = match resolve_write_target(&edit.path) {
            Ok(target) => target,
            Err(error) => {
                return json!({"ok": false, "error": format!("theme {error}")});
            }
        };
        let source = match fs::read_to_string(&target) {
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
            Ok(text) => {
                theme_candidate = Some(StagedTheme { edit, target, text });
            }
            Err(error) => {
                return json!({
                    "ok": false,
                    "error": format!("theme {}: {error}", edit.path.display()),
                });
            }
        }
    }
    let theme_result = theme_candidate.as_ref().map_or(Value::Null, |staged| {
        let (keys, style) = theme_style_snapshot(&staged.text);
        json!({
            "path": staged.edit.path.display().to_string(),
            "sha256": sha256(&staged.text),
            "keys": keys,
            "style": style,
        })
    });

    let config_dir = non_empty_parent(&path);
    let validation_dir = if config_dir.is_dir() {
        config_dir.to_path_buf()
    } else {
        std::env::temp_dir()
    };
    let check = if let Some(staged) = &theme_candidate {
        validate_with_theme(
            niri_xmb,
            &validation_dir,
            &path,
            &candidate,
            &staged.edit.path,
            &staged.text,
        )
    } else {
        let val_temp = validation_dir.join(format!(
            ".niri-xmb-studio-val-{}-{}.toml",
            std::process::id(),
            next_scratch_id()
        ));
        let _ = fs::remove_file(&val_temp);
        let res = write_and_validate(niri_xmb, &val_temp, &candidate);
        let _ = fs::remove_file(&val_temp);
        res
    };
    if let Err(error) = check {
        return json!({"ok": false, "error": error, "candidate": candidate});
    }
    if !save {
        return attach_theme(
            json!({"ok": true, "candidate": candidate, "sha256": sha256(&candidate)}),
            &theme_result,
        );
    }

    if create {
        let parent = non_empty_parent(&config_target);
        if let Err(error) = fs::create_dir_all(parent) {
            return json!({
                "ok": false,
                "error": format!("{}: {error}", parent.display()),
                "theme_saved": false,
            });
        }
    }

    // Stage and fsync BOTH temp files in their real targets' directories before
    // rechecking hashes or committing either rename.
    let theme_temp = if let Some(staged) = &theme_candidate {
        let temp = temp_path(&staged.target);
        let _ = fs::remove_file(&temp);
        if let Err(error) = write_text(&temp, &staged.text) {
            let _ = fs::remove_file(&temp);
            return json!({
                "ok": false,
                "error": format!("theme {}: {error}", staged.edit.path.display()),
                "theme_saved": false,
            });
        }
        Some(temp)
    } else {
        None
    };

    let config_temp = if config_edit {
        let temp = temp_path(&config_target);
        let _ = fs::remove_file(&temp);
        if let Err(error) = write_text(&temp, &candidate) {
            let _ = fs::remove_file(&temp);
            if let Some(theme_temp) = &theme_temp {
                let _ = fs::remove_file(theme_temp);
            }
            return json!({"ok": false, "error": error, "theme_saved": false});
        }
        Some(temp)
    } else {
        None
    };

    let cleanup_temps = |theme_temp: &Option<PathBuf>, config_temp: &Option<PathBuf>| {
        if let Some(temp) = theme_temp {
            let _ = fs::remove_file(temp);
        }
        if let Some(temp) = config_temp {
            let _ = fs::remove_file(temp);
        }
    };

    before_precommit_recheck();

    // Pre-commit dual hash recheck immediately before committing either rename.
    if create {
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Ok(_) => {
                cleanup_temps(&theme_temp, &config_temp);
                return json!({
                    "ok": false,
                    "conflict": true,
                    "theme_saved": false,
                    "error": format!("{}: file already exists; reload before saving", path.display()),
                });
            }
            Err(error) => {
                cleanup_temps(&theme_temp, &config_temp);
                return json!({
                    "ok": false,
                    "theme_saved": false,
                    "error": format!("{}: {error}", path.display()),
                });
            }
        }
    } else if let Some(expected) = expected_config_sha {
        match fs::read_to_string(&config_target) {
            Ok(latest) if sha256(&latest) == expected => {}
            Ok(_) => {
                cleanup_temps(&theme_temp, &config_temp);
                return json!({
                    "ok": false,
                    "conflict": true,
                    "theme_saved": false,
                    "error": "config changed on disk since it was loaded; reload before saving",
                });
            }
            Err(error) => {
                cleanup_temps(&theme_temp, &config_temp);
                return json!({
                    "ok": false,
                    "theme_saved": false,
                    "error": format!("{}: {error}", path.display()),
                });
            }
        }
    }
    if let Some(staged) = &theme_candidate
        && !staged.edit.sha256.is_empty()
    {
        match fs::read_to_string(&staged.target) {
            Ok(latest) if sha256(&latest) == staged.edit.sha256 => {}
            Ok(_) => {
                cleanup_temps(&theme_temp, &config_temp);
                return json!({
                    "ok": false,
                    "conflict": true,
                    "theme_saved": false,
                    "error": format!(
                        "theme {} changed on disk since it was loaded; reload before saving",
                        staged.edit.path.display()
                    ),
                });
            }
            Err(error) => {
                cleanup_temps(&theme_temp, &config_temp);
                return json!({
                    "ok": false,
                    "theme_saved": false,
                    "error": format!("theme {}: {error}", staged.edit.path.display()),
                });
            }
        }
    }

    // Commit theme rename first so config never points at unpatched style keys.
    let mut theme_saved = false;
    if let (Some(staged), Some(temp)) = (&theme_candidate, &theme_temp) {
        if let Err(error) = replace_atomically(&staged.target, temp) {
            cleanup_temps(&theme_temp, &config_temp);
            return json!({
                "ok": false,
                "error": format!("theme {}: {error}", staged.edit.path.display()),
                "theme_saved": false,
            });
        }
        theme_saved = true;
        after_theme_rename();
    }

    if !config_edit {
        // Only the theme file changed. config.toml already holds this text.
        let mut response = json!({
            "ok": true,
            "path": path.display().to_string(),
            "sha256": sha256(&current),
            "candidate": candidate,
        });
        if theme_saved {
            response["theme_saved"] = json!(true);
            response["theme_sha256"] = theme_result["sha256"].clone();
        }
        return attach_theme(response, &theme_result);
    }

    let Some(temp) = &config_temp else {
        unreachable!("config_edit implies staged config temp");
    };
    let expected = sha256(&candidate);
    let commit = if create {
        create_atomically(&config_target, temp)
    } else {
        replace_atomically(&config_target, temp)
    };
    match commit {
        Ok(()) => {
            let mut response = json!({
                "ok": true,
                "path": path.display().to_string(),
                "sha256": expected,
                "candidate": candidate,
            });
            if theme_saved {
                response["theme_saved"] = json!(true);
                response["theme_sha256"] = theme_result["sha256"].clone();
            }
            attach_theme(response, &theme_result)
        }
        Err(error) => {
            let _ = fs::remove_file(temp);
            let error_text = error.to_string();
            let conflict = create && error_text.contains("already exists");
            let mut response = json!({
                "ok": false,
                "error": format!("{}: {error}", path.display()),
                "theme_saved": theme_saved,
            });
            if conflict {
                response["conflict"] = json!(true);
            }
            if theme_saved {
                response["theme_sha256"] = theme_result["sha256"].clone();
                attach_theme(response, &theme_result)
            } else {
                response
            }
        }
    }
}

fn rewrite_theme_error(error: &str, scratch_label: &str, real_label: &str) -> String {
    const SENTINEL: &str = "\0__NIRI_XMB_THEME_LABEL__\0";
    error
        .replace(scratch_label, SENTINEL)
        .replace("theme.toml", SENTINEL)
        .replace(SENTINEL, real_label)
}

/// Validate a config candidate with its patched theme by pointing a scratch
/// copy's `theme` reference at the staged sibling `theme.toml`. The real files
/// stay untouched.
fn validate_with_theme(
    niri_xmb: &Path,
    config_dir: &Path,
    config_path: &Path,
    candidate_config: &str,
    theme_path: &Path,
    theme_text: &str,
) -> Result<(), String> {
    let id = next_scratch_id();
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
        document["theme"] = toml_edit::value("theme.toml");
        fs::write(&config_file, document.to_string())
            .map_err(|error| format!("{}: {error}", config_file.display()))?;
        run_niri(
            niri_xmb,
            &["--config", &config_file.to_string_lossy(), "config-check"],
        )
        .map(|_| ())
    })();
    let _ = fs::remove_dir_all(&scratch);
    let scratch_config_label = config_file.display().to_string();
    let real_config_label = config_path.display().to_string();
    let scratch_label = theme_file.display().to_string();
    let real_label = theme_path.display().to_string();
    result
        .map_err(|error| {
            rewrite_theme_error(&error, &scratch_label, &real_label)
                .replace(&scratch_config_label, &real_config_label)
        })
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
    sync_parent_dir(path);
    Ok(())
}

/// Publish a staged file at a previously absent path without clobbering a file
/// that appeared concurrently.
fn create_atomically(path: &Path, temp: &Path) -> Result<()> {
    match fs::hard_link(temp, path) {
        Ok(()) => {
            let _ = fs::remove_file(temp);
            sync_parent_dir(path);
            Ok(())
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            anyhow::bail!("file already exists; reload before saving")
        }
        Err(error) if error.kind() == ErrorKind::Unsupported => {
            if fs::symlink_metadata(path).is_ok() {
                anyhow::bail!("file already exists; reload before saving");
            }
            fs::rename(temp, path).with_context(|| format!("{}", path.display()))?;
            sync_parent_dir(path);
            Ok(())
        }
        Err(error) => Err(error).with_context(|| format!("{}", path.display())),
    }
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

/// `popup.` prefix, split so the i18n field-path scan does not treat it as a
/// bare config field path.
const POPUP_PREFIX: &str = concat!("popup", ".");

fn resolve_panel_alias<'a>(path: &'a str, uses_panel_alias: bool) -> std::borrow::Cow<'a, str> {
    if uses_panel_alias {
        if path == "popup" {
            return std::borrow::Cow::Borrowed("panel");
        }
        if let Some(rest) = path.strip_prefix(POPUP_PREFIX) {
            return std::borrow::Cow::Owned(format!("panel.{rest}"));
        }
    }
    std::borrow::Cow::Borrowed(path)
}

/// Tables the daemon reads as a whole: one in the file replaces every built-in
/// entry instead of merging with them.
const WHOLE_TABLES: [&str; 2] = ["gamepad.navi.bindings", "gamepad.popup"];

/// Write out the built-in entries of each whole table that `patch` is about to
/// create, so editing one entry does not drop the others.
fn write_out_default_tables(document: &mut toml_edit::DocumentMut, patch: &Value) -> Result<()> {
    let set = patch.get("set").and_then(Value::as_object);
    let remove = patch.get("remove").and_then(Value::as_array);
    for table in WHOLE_TABLES {
        let edits_entry = |path: &str| {
            path.strip_prefix(table)
                .is_some_and(|rest| rest.starts_with('.'))
        };
        let edited = set.is_some_and(|set| set.keys().any(|path| edits_entry(path)))
            || remove.is_some_and(|paths| paths.iter().filter_map(Value::as_str).any(edits_entry));
        let parts = table.split('.').collect::<Vec<_>>();
        let written = find_table_mut(TableRef::Standard(document.as_table_mut()), &parts).is_some();
        if edited
            && !written
            && let Some(defaults) = super::patch::get_path(super::patch::template_model(), table)
        {
            set_path(document, table, defaults)?;
        }
    }
    Ok(())
}

pub(crate) fn apply_patch(source: &str, patch: &Value) -> Result<String> {
    let mut document = source.parse::<toml_edit::DocumentMut>()?;
    write_out_default_tables(&mut document, patch)?;
    let uses_panel_alias = document.contains_key("panel") && !document.contains_key("popup");
    if let Some(remove) = patch.get("remove").and_then(Value::as_array) {
        for path in remove.iter().filter_map(Value::as_str) {
            let resolved = resolve_panel_alias(path, uses_panel_alias);
            remove_path(&mut document, &resolved);
        }
    }
    let Some(set) = patch.get("set").and_then(Value::as_object) else {
        return Ok(document.to_string());
    };
    for (path, value) in set {
        let resolved = resolve_panel_alias(path, uses_panel_alias);
        set_path(&mut document, &resolved, value)?;
    }
    Ok(document.to_string())
}

fn set_path(document: &mut toml_edit::DocumentMut, path: &str, value: &Value) -> Result<()> {
    let (parent, key) = split_path(path)?;
    let array_table_key = path == "bars"
        || path == "popup.placements"
        || path == "panel.placements"
        || path == "gamepad.navi.modset";
    match table_mut(TableRef::Standard(document.as_table_mut()), &parent)? {
        TableRef::Standard(table) => {
            let item = if array_table_key {
                array_of_tables(value)?
            } else {
                json_item(value)?
            };
            if !array_table_key && table.is_implicit() {
                table.set_implicit(false);
            }
            insert_preserving_decor(table, key, item);
        }
        TableRef::Inline(table) => {
            let mut new_val = json_value(value)?;
            if let Some(old_val) = table.get_mut(key) {
                *new_val.decor_mut() = old_val.decor().clone();
                *old_val = new_val;
            } else {
                table.insert(key, new_val);
            }
        }
    }
    Ok(())
}

fn split_path(path: &str) -> Result<(Vec<&str>, &str)> {
    let mut parts = path.split('.').collect::<Vec<_>>();
    let key = parts.pop().context("empty patch path")?;
    if key.is_empty() || parts.iter().any(|part| part.is_empty()) {
        anyhow::bail!("invalid patch path {path:?}");
    }
    Ok((parts, key))
}

enum TableRef<'a> {
    Standard(&'a mut toml_edit::Table),
    Inline(&'a mut toml_edit::InlineTable),
}

fn table_mut<'a>(mut current: TableRef<'a>, parts: &[&str]) -> Result<TableRef<'a>> {
    for part in parts {
        current = match current {
            TableRef::Standard(table) => {
                if !table.contains_key(part) {
                    let mut child = toml_edit::Table::new();
                    child.set_implicit(true);
                    table.insert(part, toml_edit::Item::Table(child));
                }
                let item = table
                    .get_mut(part)
                    .with_context(|| format!("missing table {part}"))?;
                match item {
                    toml_edit::Item::Table(sub) => TableRef::Standard(sub),
                    toml_edit::Item::Value(toml_edit::Value::InlineTable(sub)) => {
                        TableRef::Inline(sub)
                    }
                    _ => anyhow::bail!("{part} is not a table"),
                }
            }
            TableRef::Inline(table) => {
                if !table.contains_key(part) {
                    table.insert(
                        *part,
                        toml_edit::Value::InlineTable(toml_edit::InlineTable::new()),
                    );
                }
                let val = table
                    .get_mut(part)
                    .with_context(|| format!("missing table {part}"))?;
                match val {
                    toml_edit::Value::InlineTable(sub) => TableRef::Inline(sub),
                    _ => anyhow::bail!("{part} is not a table"),
                }
            }
        };
    }
    Ok(current)
}

fn insert_preserving_decor(table: &mut toml_edit::Table, key: &str, item: toml_edit::Item) {
    if let toml_edit::Item::Value(mut new_val) = item {
        if let Some(existing) = table.get_mut(key)
            && let toml_edit::Item::Value(old_val) = existing
        {
            *new_val.decor_mut() = old_val.decor().clone();
            *existing = toml_edit::Item::Value(new_val);
            return;
        }
        table.insert(key, toml_edit::Item::Value(new_val));
        return;
    }
    table.insert(key, item);
}

fn remove_path(document: &mut toml_edit::DocumentMut, path: &str) {
    let Ok((parent, key)) = split_path(path) else {
        return;
    };
    let Some(root) = find_table_mut(TableRef::Standard(document.as_table_mut()), &parent) else {
        return;
    };
    match root {
        TableRef::Standard(table) => {
            table.remove(key);
        }
        TableRef::Inline(table) => {
            table.remove(key);
        }
    }
}

fn find_table_mut<'a>(mut current: TableRef<'a>, parts: &[&str]) -> Option<TableRef<'a>> {
    for part in parts {
        current = match current {
            TableRef::Standard(table) => match table.get_mut(part)? {
                toml_edit::Item::Table(sub) => TableRef::Standard(sub),
                toml_edit::Item::Value(toml_edit::Value::InlineTable(sub)) => TableRef::Inline(sub),
                _ => return None,
            },
            TableRef::Inline(table) => match table.get_mut(part)? {
                toml_edit::Value::InlineTable(sub) => TableRef::Inline(sub),
                _ => return None,
            },
        };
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
        if value.is_null() {
            continue;
        }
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
        if value.is_null() {
            continue;
        }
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
        after["gamepad"]["navi"]["modset"][1]["bindings"]["BTN_SOUTH"] = json!("key.q");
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
        assert!(output.contains("width = \"15%\" # keep this comment"));
        assert!(output.contains("preset = \"xbox\""));
        assert!(output.contains("# top comment"));
    }

    #[test]
    fn patch_updates_and_removes_keys_inside_toml_inline_tables() {
        let source = r#"[gamepad.navi]
pointer = { enabled = true, speed = 1200 }
bindings = { BTN_SOUTH = "pointer.left", BTN_EAST = "pointer.right" }
"#;
        let patch = json!({
            "set": {
                "gamepad.navi.pointer.speed": 2400,
                "gamepad.navi.bindings.BTN_NORTH": "key.enter"
            },
            "remove": ["gamepad.navi.bindings.BTN_SOUTH"]
        });
        let output = apply_patch(source, &patch).expect("inline table patch succeeds");
        let parsed: toml::Value = toml::from_str(&output).expect("patched TOML parses");
        assert_eq!(
            parsed["gamepad"]["navi"]["pointer"]["speed"].as_integer(),
            Some(2400)
        );
        assert_eq!(
            parsed["gamepad"]["navi"]["pointer"]["enabled"].as_bool(),
            Some(true)
        );
        let bindings = parsed["gamepad"]["navi"]["bindings"]
            .as_table()
            .expect("bindings table");
        assert!(
            !bindings.contains_key("BTN_SOUTH"),
            "removed key must be gone"
        );
        assert_eq!(
            bindings.get("BTN_EAST").and_then(toml::Value::as_str),
            Some("pointer.right")
        );
        assert_eq!(
            bindings.get("BTN_NORTH").and_then(toml::Value::as_str),
            Some("key.enter")
        );
        // Inline representation is preserved rather than failing or corrupting structure.
        assert!(output.contains("pointer = {"), "{output}");
        assert!(output.contains("bindings = {"), "{output}");
    }

    #[test]
    fn patch_omits_null_optional_fields_in_whole_table_objects_and_implicit_parents() {
        let style = serde_json::to_value(niri_xmb::config::StyleConfig::default()).unwrap();
        assert!(style.get("show_urgent_ring").is_some_and(Value::is_null));
        let patch = json!({
            "set": {
                "style": style,
                "gamepad.navi.pointer.speed": 1500
            },
            "remove": []
        });
        let output = apply_patch("", &patch).expect("whole-table patch with null field succeeds");
        assert!(!output.contains("show_urgent_ring"));
        assert!(
            !output.contains("[gamepad]\n"),
            "must not emit empty [gamepad] header:\n{output}"
        );
        assert!(
            !output.contains("[gamepad.navi]\n"),
            "must not emit empty [gamepad.navi] header:\n{output}"
        );
        assert!(output.contains("[gamepad.navi.pointer]"), "{output}");
        let parsed = niri_xmb::config::Config::from_toml_str(&output, Path::new("."))
            .expect("patched config validates");
        assert_eq!(parsed.gamepad.navi.pointer.speed, 1500.0);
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

    #[test]
    fn relative_config_and_theme_validation_succeeds_and_rewrites_error_paths() {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("relative-theme-val");
        let (config_body, _) = theme_documents(&dir);
        let config_abs = dir.join("config.toml");
        let config_source = format!("theme = \"themes/t.toml\"\n{}", config_body.trim_end());
        fs::write(&config_abs, &config_source).unwrap();

        let cwd = std::env::current_dir().expect("cwd");
        let rel_dir = dir
            .strip_prefix(&cwd)
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from("../../target").join(dir.file_name().expect("dir name"))
            });
        let rel_config = rel_dir.join("config.toml");
        assert!(
            !rel_config.is_absolute(),
            "expected relative path: {rel_config:?}"
        );
        assert!(
            rel_config.is_file(),
            "relative path must resolve: {rel_config:?}"
        );
        let rel_theme = rel_dir.join("themes/t.toml");
        let theme = ThemeFile::load("themes/t.toml", &rel_dir).expect("load relative theme");

        let ok = validate_patch(
            &niri,
            &json!({
                "path": rel_config.display().to_string(),
                "sha256": sha256(&config_source),
                "patch": {"set": {}, "remove": []},
                "theme": {
                    "path": rel_theme.display().to_string(),
                    "sha256": theme.sha256,
                    "patch": {"set": {"style.background": "#FFAABBCC"}, "remove": []}
                }
            }),
            false,
        );
        assert_eq!(ok["ok"], true, "relative theme validation failed: {ok}");

        let bad = validate_patch(
            &niri,
            &json!({
                "path": rel_config.display().to_string(),
                "sha256": sha256(&config_source),
                "patch": {"set": {}, "remove": []},
                "theme": {
                    "path": rel_theme.display().to_string(),
                    "sha256": theme.sha256,
                    "patch": {"set": {"style.background": "not-a-color"}, "remove": []}
                }
            }),
            false,
        );
        assert_eq!(bad["ok"], false, "{bad}");
        let err = bad["error"].as_str().unwrap_or("");
        assert!(
            err.contains(&rel_theme.display().to_string()),
            "error must reference real theme label: {err}"
        );
        assert!(
            !err.contains(".niri-xmb-studio-check"),
            "scratch dir leaked into error: {err}"
        );
        assert!(
            !err.contains("theme.toml"),
            "staged theme.toml leaked into error: {err}"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn saving_preserves_config_and_theme_symlinks_and_rejects_broken_symlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("symlinks");
        let real_dir = dir.join("real");
        let link_dir = dir.join("links");
        fs::create_dir_all(real_dir.join("themes")).unwrap();
        fs::create_dir_all(link_dir.join("themes")).unwrap();

        let real_config = real_dir.join("config.toml");
        let real_theme = real_dir.join("themes/t.toml");
        let config_source =
            "theme = \"themes/t.toml\"\n[style]\nbackground = \"#FF000000\"\npanel_radius = 12.0\n";
        let theme_source = "[style]\nbackground = \"#FF111111\"\n";
        fs::write(&real_config, config_source).unwrap();
        fs::write(&real_theme, theme_source).unwrap();
        fs::set_permissions(&real_config, fs::Permissions::from_mode(0o640)).unwrap();
        fs::set_permissions(&real_theme, fs::Permissions::from_mode(0o640)).unwrap();

        let link_config = link_dir.join("config.toml");
        let link_theme = link_dir.join("themes/t.toml");
        symlink(&real_config, &link_config).unwrap();
        symlink(&real_theme, &link_theme).unwrap();

        let saved = validate_patch(
            &niri,
            &json!({
                "path": link_config.display().to_string(),
                "sha256": sha256(config_source),
                "patch": {"set": {"style.panel_radius": 20.0}, "remove": []},
                "theme": {
                    "path": link_theme.display().to_string(),
                    "sha256": sha256(theme_source),
                    "patch": {"set": {"style.background": "#FFAABBCC"}, "remove": []}
                }
            }),
            true,
        );
        assert_eq!(saved["ok"], true, "{saved}");
        assert!(
            fs::symlink_metadata(&link_config)
                .unwrap()
                .file_type()
                .is_symlink(),
            "config symlink was replaced by a regular file"
        );
        assert!(
            fs::symlink_metadata(&link_theme)
                .unwrap()
                .file_type()
                .is_symlink(),
            "theme symlink was replaced by a regular file"
        );
        assert!(
            fs::read_to_string(&real_config)
                .unwrap()
                .contains("panel_radius = 20.0")
        );
        assert!(
            fs::read_to_string(&real_theme)
                .unwrap()
                .contains("#FFAABBCC")
        );
        assert_eq!(
            fs::metadata(&real_config).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(
            fs::metadata(&real_theme).unwrap().permissions().mode() & 0o777,
            0o640
        );

        // Broken config symlink fails cleanly on both load and save (never treated as missing).
        let broken_config = link_dir.join("broken-config.toml");
        symlink(real_dir.join("missing-config.toml"), &broken_config).unwrap();
        let broken_load = load_config(&niri, &json!({"path": broken_config.display().to_string()}));
        assert_eq!(broken_load["ok"], false, "{broken_load}");
        assert_eq!(
            broken_load["missing"], false,
            "broken symlink must not be treated as missing: {broken_load}"
        );
        let broken_save = validate_patch(
            &niri,
            &json!({
                "path": broken_config.display().to_string(),
                "sha256": "",
                "patch": {"set": {"style.panel_radius": 18.0}, "remove": []}
            }),
            true,
        );
        assert_eq!(broken_save["ok"], false, "{broken_save}");
        assert!(
            broken_save["error"]
                .as_str()
                .unwrap_or("")
                .contains("broken symlink"),
            "{broken_save}"
        );

        // Broken theme symlink fails cleanly without touching config.
        let broken_theme = link_dir.join("themes/broken.toml");
        symlink(real_dir.join("themes/missing.toml"), &broken_theme).unwrap();
        let cur_config = fs::read_to_string(&real_config).unwrap();
        let broken_theme_save = validate_patch(
            &niri,
            &json!({
                "path": link_config.display().to_string(),
                "sha256": sha256(&cur_config),
                "patch": {"set": {"style.panel_radius": 24.0}, "remove": []},
                "theme": {
                    "path": broken_theme.display().to_string(),
                    "sha256": "",
                    "patch": {"set": {"style.background": "#FF123456"}, "remove": []}
                }
            }),
            true,
        );
        assert_eq!(broken_theme_save["ok"], false, "{broken_theme_save}");
        assert!(
            broken_theme_save["error"]
                .as_str()
                .unwrap_or("")
                .contains("broken symlink"),
            "{broken_theme_save}"
        );
        assert_eq!(fs::read_to_string(&real_config).unwrap(), cur_config);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn precommit_dual_hash_recheck_aborts_before_either_rename() {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("precommit-conflict");
        let (config_body, theme_before) = theme_documents(&dir);
        let config_path = dir.join("config.toml");
        let theme_path = dir.join("themes/t.toml");
        let config_source = format!("theme = \"themes/t.toml\"\n{}", config_body.trim_end());
        fs::write(&config_path, &config_source).unwrap();

        // Mutate config.toml after staging both temp files, before commit recheck.
        let external_config = format!("{config_source}\n# external config edit\n");
        let config_for_hook = config_path.clone();
        let external_for_hook = external_config.clone();
        let res = validate_patch_with_hooks(
            &niri,
            &json!({
                "path": config_path.display().to_string(),
                "sha256": sha256(&config_source),
                "patch": {"set": {"style.panel_radius": 22.0}, "remove": []},
                "theme": {
                    "path": theme_path.display().to_string(),
                    "sha256": sha256(&theme_before),
                    "patch": {"set": {"style.background": "#FFAABBCC"}, "remove": []}
                }
            }),
            true,
            move || {
                fs::write(&config_for_hook, &external_for_hook).unwrap();
            },
            || {},
        );
        assert_eq!(res["ok"], false, "{res}");
        assert_eq!(res["conflict"], true, "{res}");
        assert_eq!(res["theme_saved"], false, "{res}");
        assert_eq!(fs::read_to_string(&config_path).unwrap(), external_config);
        assert_eq!(
            fs::read_to_string(&theme_path).unwrap(),
            theme_before,
            "theme must not be renamed when config conflicts pre-commit"
        );
        assert!(!temp_path(&config_path).exists());
        assert!(!temp_path(&theme_path).exists());

        // Now mutate theme.toml after staging both temp files, before commit recheck.
        let external_theme = format!("{theme_before}# external theme edit\n");
        let theme_for_hook = theme_path.clone();
        let ext_theme_for_hook = external_theme.clone();
        let res = validate_patch_with_hooks(
            &niri,
            &json!({
                "path": config_path.display().to_string(),
                "sha256": sha256(&external_config),
                "patch": {"set": {"style.panel_radius": 22.0}, "remove": []},
                "theme": {
                    "path": theme_path.display().to_string(),
                    "sha256": sha256(&theme_before),
                    "patch": {"set": {"style.background": "#FFAABBCC"}, "remove": []}
                }
            }),
            true,
            move || {
                fs::write(&theme_for_hook, &ext_theme_for_hook).unwrap();
            },
            || {},
        );
        assert_eq!(res["ok"], false, "{res}");
        assert_eq!(res["conflict"], true, "{res}");
        assert_eq!(res["theme_saved"], false, "{res}");
        assert_eq!(fs::read_to_string(&config_path).unwrap(), external_config);
        assert_eq!(fs::read_to_string(&theme_path).unwrap(), external_theme);
        assert!(!temp_path(&config_path).exists());
        assert!(!temp_path(&theme_path).exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn partial_save_reports_updated_theme_hash_and_keys_when_config_rename_fails() {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("partial-save");
        let (config_body, theme_before) = theme_documents(&dir);
        let config_path = dir.join("config.toml");
        let theme_path = dir.join("themes/t.toml");
        let config_source = format!("theme = \"themes/t.toml\"\n{}", config_body.trim_end());
        fs::write(&config_path, &config_source).unwrap();

        let staged_config = temp_path(&config_path);
        let res = validate_patch_with_hooks(
            &niri,
            &json!({
                "path": config_path.display().to_string(),
                "sha256": sha256(&config_source),
                "patch": {"set": {"style.panel_radius": 22.0}, "remove": []},
                "theme": {
                    "path": theme_path.display().to_string(),
                    "sha256": sha256(&theme_before),
                    "patch": {"set": {"style.background": "#FFAABBCC"}, "remove": []}
                }
            }),
            true,
            || {},
            move || {
                // Simulate config rename failing after theme rename succeeded.
                let _ = fs::remove_file(&staged_config);
            },
        );
        assert_eq!(res["ok"], false, "{res}");
        assert_eq!(res["theme_saved"], true, "{res}");
        let saved_theme = fs::read_to_string(&theme_path).unwrap();
        assert!(saved_theme.contains("#FFAABBCC"), "{saved_theme}");
        assert_eq!(res["theme_sha256"], json!(sha256(&saved_theme)));
        assert_eq!(res["theme"]["sha256"], json!(sha256(&saved_theme)));
        assert_eq!(res["theme"]["keys"], json!(["background"]));
        assert_eq!(res["theme"]["style"]["background"], json!("#FFAABBCC"));
        assert_eq!(fs::read_to_string(&config_path).unwrap(), config_source);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_config_detection_create_and_concurrent_creation_failure() {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("missing-create");
        let nested = dir.join("nested/sub/config.toml");

        let missing = load_config(&niri, &json!({"path": nested.display().to_string()}));
        assert_eq!(missing["ok"], false, "{missing}");
        assert_eq!(missing["missing"], true, "{missing}");

        let defaults = load_default_config(&niri);
        assert_eq!(defaults["ok"], true, "{defaults}");
        assert!(defaults["config"].is_object());
        assert!(!nested.exists(), "load_default_config must not touch disk");

        // Concurrent creation race: file appears right before commit.
        let race_path = dir.join("race/config.toml");
        let race_for_hook = race_path.clone();
        let race_res = validate_patch_with_hooks(
            &niri,
            &json!({
                "path": race_path.display().to_string(),
                "create": true,
                "base_text": defaults["text"],
                "patch": {"set": {"popup.height": 420}, "remove": []}
            }),
            true,
            move || {
                fs::write(&race_for_hook, "# concurrent creator\n").unwrap();
            },
            || {},
        );
        assert_eq!(race_res["ok"], false, "{race_res}");
        assert_eq!(race_res["conflict"], true, "{race_res}");
        assert_eq!(
            fs::read_to_string(&race_path).unwrap(),
            "# concurrent creator\n"
        );

        // Clean creation creates parent directories and writes patched default config.
        let created = validate_patch(
            &niri,
            &json!({
                "path": nested.display().to_string(),
                "create": true,
                "base_text": defaults["text"],
                "patch": {"set": {"popup.height": 420}, "remove": []}
            }),
            true,
        );
        assert_eq!(created["ok"], true, "{created}");
        assert!(nested.is_file());
        let written = fs::read_to_string(&nested).unwrap();
        assert!(written.contains("height = 420"), "{written}");

        // Second create on the now-existing path fails cleanly as conflict.
        let dup = validate_patch(
            &niri,
            &json!({
                "path": nested.display().to_string(),
                "create": true,
                "base_text": defaults["text"],
                "patch": {"set": {}, "remove": []}
            }),
            true,
        );
        assert_eq!(dup["ok"], false, "{dup}");
        assert_eq!(dup["conflict"], true, "{dup}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn panel_alias_loads_and_saves_without_duplicating_popup_table() {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            eprintln!("skipping real-schema test: build target/debug/niri-xmb first");
            return;
        }
        let dir = test_dir("panel-alias");
        let path = dir.join("config.toml");
        fs::write(
            &path,
            "# keep my comment\n[panel]\noutputs = \"focused\"\nheight = 360\n",
        )
        .unwrap();

        let loaded = load_config(&niri, &json!({"path": path.display().to_string()}));
        assert_eq!(loaded["ok"], true, "{loaded}");
        assert_eq!(loaded["config"]["popup"]["outputs"], json!("focused"));
        assert_eq!(loaded["config"]["popup"]["height"], json!(360));

        // Patching popup.* scalars and popup.placements must target [panel]
        // and never emit a second [popup] table.
        let saved = validate_patch(
            &niri,
            &json!({
                "path": path.display().to_string(),
                "sha256": loaded["sha256"],
                "patch": {
                    "set": {
                        "popup.height": 420,
                        "popup.placements": [
                            {"output": "DP-1", "x": "right", "y": "center", "margin": 32.0}
                        ]
                    },
                    "remove": []
                }
            }),
            true,
        );
        assert_eq!(saved["ok"], true, "{saved}");
        let written = fs::read_to_string(&path).unwrap();
        assert!(written.contains("# keep my comment"), "{written}");
        assert!(written.contains("[panel]"), "{written}");
        assert!(written.contains("height = 420"), "{written}");
        assert!(written.contains("[[panel.placements]]"), "{written}");
        assert!(
            !written.contains("[popup]") && !written.contains("[[popup.placements]]"),
            "must not duplicate [popup] alongside [panel]:\n{written}"
        );

        // Reloading the saved file via daemon config-json succeeds cleanly.
        let reloaded = load_config(&niri, &json!({"path": path.display().to_string()}));
        assert_eq!(reloaded["ok"], true, "{reloaded}");
        assert_eq!(reloaded["config"]["popup"]["height"], json!(420));
        assert_eq!(
            reloaded["config"]["popup"]["placements"][0]["output"],
            json!("DP-1")
        );

        // Also verify a file with ONLY [[panel.placements]] (implicit [panel]).
        let implicit_path = dir.join("implicit-panel.toml");
        fs::write(
            &implicit_path,
            "[[panel.placements]]\noutput = \"HDMI-A-1\"\nx = \"left\"\ny = \"center\"\nmargin = 24.0\n",
        )
        .unwrap();
        let loaded_implicit =
            load_config(&niri, &json!({"path": implicit_path.display().to_string()}));
        assert_eq!(loaded_implicit["ok"], true, "{loaded_implicit}");
        let saved_implicit = validate_patch(
            &niri,
            &json!({
                "path": implicit_path.display().to_string(),
                "sha256": loaded_implicit["sha256"],
                "patch": {"set": {"popup.height": 400}, "remove": []}
            }),
            true,
        );
        assert_eq!(saved_implicit["ok"], true, "{saved_implicit}");
        let implicit_written = fs::read_to_string(&implicit_path).unwrap();
        assert!(
            implicit_written.contains("height = 400"),
            "{implicit_written}"
        );
        assert!(
            !implicit_written.contains("[popup]"),
            "implicit [panel] must not emit [popup]:\n{implicit_written}"
        );
        fs::remove_dir_all(&dir).ok();
    }

    /// Load `source`, apply `edit` to the model as the editor does, save, and
    /// return what the daemon loads afterwards.
    fn edit_and_reload(name: &str, source: &str, edit: impl FnOnce(&mut Value)) -> Value {
        let niri = crate::journey::daemon_binary();
        let dir = test_dir(name);
        let path = dir.join("config.toml");
        fs::write(&path, source).unwrap();
        let payload = json!({"path": path.display().to_string()});
        let loaded = load_config(&niri, &payload);
        assert_eq!(loaded["ok"], true, "{loaded}");
        let mut model = loaded["config"].clone();
        edit(&mut model);
        let saved = validate_patch(
            &niri,
            &json!({
                "path": path.display().to_string(),
                "sha256": loaded["sha256"],
                "patch": compute_patch(&loaded["config"], &model).to_json(),
            }),
            true,
        );
        assert_eq!(saved["ok"], true, "{saved}");
        let reloaded = load_config(&niri, &payload);
        assert_eq!(reloaded["ok"], true, "{reloaded}");
        assert_eq!(
            reloaded["config"], model,
            "the saved file must hold what the editor showed"
        );
        fs::remove_dir_all(dir).unwrap();
        reloaded["config"].clone()
    }

    /// A binding table in the file replaces every built-in binding, so the
    /// first edit has to write the ones the user did not touch as well.
    #[test]
    fn the_first_binding_edit_keeps_every_other_default_binding() {
        const MINIMAL: &str = "[gamepad]\nenabled = true\n";
        let base = "gamepad.navi.bindings";

        let config = edit_and_reload("first-binding", MINIMAL, |model| {
            set_map_value(model, base, "BTN_WEST", "key.f5");
        });
        let bindings = get_path(&config, base).unwrap();
        assert_eq!(bindings["BTN_WEST"], "key.f5");
        assert_eq!(bindings["BTN_SOUTH"], "pointer.left");

        // Clearing a built-in binding has to survive the reload too.
        let config = edit_and_reload("clear-binding", MINIMAL, |model| {
            remove_map_key(model, base, "BTN_NORTH");
        });
        assert!(get_path(&config, base).unwrap().get("BTN_NORTH").is_none());

        edit_and_reload("first-popup-key", MINIMAL, |model| {
            set_json_path(model, "gamepad.popup.up.keys", json!(["Up", "w"]));
        });
    }

    #[test]
    fn an_existing_binding_table_gains_no_defaults() {
        let source = "[gamepad]\nenabled = true\n[gamepad.navi.bindings]\nBTN_WEST = \"key.f5\"\n";
        let config = edit_and_reload("own-bindings", source, |model| {
            set_map_value(model, "gamepad.navi.bindings", "BTN_EAST", "key.f6");
        });
        let bindings = get_path(&config, "gamepad.navi.bindings").unwrap();
        assert_eq!(map_len(bindings), 2, "{bindings}");
    }

    fn leaves(value: &Value, path: &str, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    let child = if path.is_empty() {
                        key.clone()
                    } else {
                        format!("{path}.{key}")
                    };
                    leaves(value, &child, out);
                }
            }
            Value::Array(items) if items.iter().any(Value::is_object) => {
                for (index, value) in items.iter().enumerate() {
                    leaves(value, &format!("{path}.{index}"), out);
                }
            }
            _ => out.push(path.to_string()),
        }
    }

    /// Other values to try for a leaf. The daemon's validator drops bad ones.
    fn alternatives(value: &Value) -> Vec<Value> {
        match value {
            Value::Bool(on) => vec![json!(!on)],
            Value::Number(number) => {
                let number = number.as_f64().unwrap();
                [
                    number + 1.0,
                    number - 1.0,
                    number + 0.05,
                    number - 0.05,
                    0.5,
                ]
                .into_iter()
                .flat_map(|next| [json!(next), json!(next.round() as i64)])
                .collect()
            }
            Value::String(_) => ["key.f7", "BTN_THUMBL", "#ff112233", "25%", "none", "left"]
                .map(|text| json!(text))
                .to_vec(),
            Value::Array(_) => vec![
                json!([]),
                json!(["BTN_THUMBL", "BTN_THUMBR"]),
                json!(["F7"]),
            ],
            _ => Vec::new(),
        }
    }

    /// Whatever the file looks like, a saved edit reloads as the editor
    /// showed it: the edit is there and nothing else moved.
    #[test]
    fn every_setting_reloads_as_edited_from_every_config_style() {
        let dir = Path::new(".");
        let load = |source: &str| {
            let config = niri_xmb::config::Config::from_toml_str(source, dir)?;
            anyhow::Ok(serde_json::to_value(config)?)
        };
        let sources = [
            ("empty", ""),
            ("starter", MINIMAL_STARTER_CONFIG),
            ("minimal gamepad", "[gamepad]\nenabled = true\n"),
            (
                "panel alias",
                "[panel]\nwidth = 900\n[[bars]]\noutput = \"DP-1\"\n",
            ),
            (
                "inline tables",
                "popup = { width = 900 }\ngamepad = { enabled = true, navi = { pointer = { speed = 900.0 } } }\n",
            ),
            (
                "dotted keys",
                "gamepad.enabled = true\ngamepad.navi.pointer.speed = 900.0\nstyle.radius = 8.0\n",
            ),
            (
                "example",
                include_str!("../../../../config/niri-xmb.toml.example"),
            ),
        ];
        let mut failures = Vec::new();
        for (name, source) in sources {
            let before = load(source).unwrap();
            let mut paths = Vec::new();
            leaves(&before, "", &mut paths);
            let mut tried = 0;
            for path in paths {
                for next in alternatives(get_path(&before, &path).unwrap()) {
                    let mut model = before.clone();
                    set_json_path(&mut model, &path, next.clone());
                    // Only edits the daemon accepts can be saved.
                    let Ok(expected) = niri_xmb::config::Config::from_effective_json_value(&model)
                    else {
                        continue;
                    };
                    let expected = serde_json::to_value(expected).unwrap();
                    if expected == before {
                        continue;
                    }
                    tried += 1;
                    let patch = compute_patch(&before, &expected).to_json();
                    let result = apply_patch(source, &patch).and_then(|text| load(&text));
                    match result {
                        Ok(after) if after == expected => {}
                        Ok(after) => failures.push(format!(
                            "{name}: {path} = {next}: also changed {:?}",
                            compute_patch(&expected, &after).to_json()
                        )),
                        Err(error) => {
                            failures.push(format!("{name}: {path} = {next}: {error:#}"));
                        }
                    }
                    break;
                }
            }
            assert!(tried > 60, "{name}: only {tried} settings were tried");
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
