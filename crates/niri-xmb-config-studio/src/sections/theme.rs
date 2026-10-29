//! Theme and colors page body plus theme file discovery and creation.

use crate::model::{COLOR_FIELDS, expand_home, get_path, set_json_path};
use crate::widgets::{field_row_path, input_width, section_card};
use crate::{GEOMETRY_FIELDS, StudioApp, TEXT_MUTED, tt, two_columns};
use eframe::egui;
use egui::{ComboBox, RichText, Ui};
use niri_xmb::config::Config;
use serde_json::Value;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

impl StudioApp {
    pub(super) fn style_fields(&mut self, ui: &mut Ui) {
        section_card(ui, "Theme", |ui| {
            self.theme_selector(ui);
        });
        section_card(ui, "Colors", |ui| {
            // Two columns need room for label + hex text + swatch per row;
            // below this the rows share one column instead of painting over
            // each other when the window is narrow or zoomed.
            let wide = ui.available_width() >= 720.0;
            two_columns(ui, wide, COLOR_FIELDS, |ui, &(path, label)| {
                self.color_field(ui, path, label)
            });
            self.segmented_field(
                ui,
                "style.urgent_indicator",
                "Urgent indicator",
                &["none", "ring", "glow", "badge"],
            );
        });
        section_card(ui, "Geometry", |ui| {
            let wide = ui.available_width() >= 480.0;
            two_columns(
                ui,
                wide,
                GEOMETRY_FIELDS,
                |ui, &(path, label, min, max, step)| {
                    if matches!(path, "style.dim_alpha" | "style.urgent_glow_alpha") {
                        self.slider_f32_field(ui, path, label, min, max, step, "");
                    } else {
                        self.f32_field(ui, path, label, min, max, step);
                    }
                },
            );
            self.u64_field(ui, "style.icon_size", "Icon size", 1, 128);
            self.u64_field(ui, "style.icon_size_focused", "Focused icon size", 1, 128);
        });
    }

    /// Theme picker: a dropdown of the theme files beside the config when
    /// there is more than one to choose from, the free-text path field, and
    /// a `+` button that creates a new valid theme file and selects it.
    fn theme_selector(&mut self, ui: &mut Ui) {
        let candidates = theme_candidates(&self.config_path);
        if candidates.len() >= 2 {
            let current = get_path(&self.model, "theme")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let normalized = normalize_theme_path(&current, &self.config_path);
            let mut selected = if current.trim().is_empty() {
                String::new()
            } else {
                candidates
                    .iter()
                    .find(|candidate| {
                        normalize_theme_path(candidate, &self.config_path) == normalized
                    })
                    .cloned()
                    .unwrap_or_else(|| current.clone())
            };
            let old = selected.clone();
            field_row_path(ui, Some("theme"), "Theme", |ui| {
                let mut changed = false;
                ComboBox::from_id_salt("theme-selector")
                    .width(input_width(ui).clamp(90.0, 280.0))
                    .selected_text(if selected.is_empty() {
                        "(none)".to_string()
                    } else {
                        theme_display_name(&selected).to_string()
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut selected, String::new(), "(none)")
                            .changed();
                        for candidate in &candidates {
                            changed |= ui
                                .selectable_value(
                                    &mut selected,
                                    candidate.clone(),
                                    theme_display_name(candidate),
                                )
                                .changed();
                        }
                        if !old.is_empty() && !candidates.contains(&old) {
                            changed |= ui
                                .selectable_value(
                                    &mut selected,
                                    old.clone(),
                                    theme_display_name(&old),
                                )
                                .changed();
                        }
                    });
                changed
            });
            if selected != old {
                if selected.trim().is_empty() {
                    set_json_path(&mut self.model, "theme", Value::Null);
                } else {
                    set_json_path(&mut self.model, "theme", Value::String(selected));
                }
            }
        }
        self.text_field(ui, "theme", "Theme file");
        ui.horizontal(|ui| {
            if tt(ui.button("+ New theme"), "ui.action.new_theme").clicked() {
                match create_theme_file(&self.config_path, &self.model) {
                    Some(path) => {
                        set_json_path(&mut self.model, "theme", Value::String(path));
                    }
                    None => {
                        self.error = "Could not create a theme file beside the config".to_string();
                    }
                }
            }
            ui.label(
                RichText::new("Creates themes/custom-N.toml with valid defaults and selects it.")
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
        });
    }
}

/// Directory containing the config file, with `~` expanded.
fn theme_config_dir(config_path: &str) -> PathBuf {
    let expanded = expand_home(config_path.trim());
    expanded
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Collapse an absolute path under `$HOME` back to `~/...`, matching the
/// stored theme style.
fn collapse_home(path: &Path) -> String {
    if let Some(home) = env::var_os("HOME") {
        let home = PathBuf::from(home);
        if let Ok(rest) = path.strip_prefix(&home) {
            return format!("~/{}", rest.display());
        }
    }
    path.display().to_string()
}

/// Resolve a stored theme value the same way the daemon does: `~/` against
/// `$HOME`, absolute as-is, relative against the config directory.
fn normalize_theme_path(value: &str, config_path: &str) -> PathBuf {
    let expanded = expand_home(value.trim());
    if expanded.is_absolute() {
        expanded
    } else {
        theme_config_dir(config_path).join(expanded)
    }
}

fn theme_display_name(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

/// Theme files beside the config (`themes/*.toml` and `*.toml`, excluding
/// the config itself), collapsed to `~/...` and sorted. Only existing files
/// are ever offered, so the dropdown can never select an invalid path.
fn theme_candidates(config_path: &str) -> Vec<String> {
    let dir = theme_config_dir(config_path);
    let config_file = expand_home(config_path.trim())
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string();
    let mut candidates = Vec::new();
    for scan in [dir.join("themes"), dir.clone()] {
        let Ok(entries) = fs::read_dir(&scan) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                continue;
            }
            if scan == dir
                && path.file_name().and_then(|name| name.to_str()) == Some(config_file.as_str())
            {
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let collapsed = collapse_home(&path);
            if !candidates.contains(&collapsed) {
                candidates.push(collapsed);
            }
        }
    }
    candidates.sort();
    candidates
}

/// Seed content for a new theme file: a `[style]` table with the currently
/// edited background/accent/text (or built-in defaults), which always
/// passes the daemon theme validator.
fn theme_seed(model: &Value) -> String {
    let pick =
        |key: &str, fallback: &str| model["style"][key].as_str().unwrap_or(fallback).to_string();
    format!(
        "# Created by niri-xmb Config Studio. Every key under [style] is\n\
         # optional; delete a line to fall back to the built-in default.\n\
         [style]\n\
         background = \"{}\"\n\
         accent = \"{}\"\n\
         text = \"{}\"\n",
        pick("background", "#f2141218"),
        pick("accent", "#ffd0bcff"),
        pick("text", "#ffe6e1e5"),
    )
}

/// Create `themes/custom-N.toml` beside the config with valid seeded
/// defaults and return its collapsed path. The file is validated before it
/// is handed back, so an invalid path is never installed as a placeholder.
fn create_theme_file(config_path: &str, model: &Value) -> Option<String> {
    let dir = theme_config_dir(config_path);
    let themes = dir.join("themes");
    fs::create_dir_all(&themes).ok()?;
    let expanded_config = expand_home(config_path.trim());
    for index in 1..1000 {
        let candidate = themes.join(format!("custom-{index}.toml"));
        if candidate.exists() {
            continue;
        }
        fs::write(&candidate, theme_seed(model)).ok()?;
        let collapsed = collapse_home(&candidate);
        if Config::validate_theme_reference(&collapsed, &expanded_config).is_err() {
            fs::remove_file(&candidate).ok()?;
            return None;
        }
        return Some(collapsed);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn theme_seed_passes_daemon_validation() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-theme-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("themes")).unwrap();
        let config_path = dir.join("config.toml");
        fs::write(&config_path, "[popup]\n").unwrap();
        for model in [
            json!({}),
            json!({"style": {"background": "#f2141218", "accent": "#ffd0bcff"}}),
        ] {
            let seed_path = dir.join("themes").join("seed.toml");
            fs::write(&seed_path, theme_seed(&model)).unwrap();
            Config::validate_theme_reference("themes/seed.toml", &config_path)
                .expect("seeded theme must validate");
            fs::remove_file(&seed_path).ok();
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn theme_discovery_lists_files_and_creation_selects_valid_file() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/niri-xmb-studio-theme-new-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("themes")).unwrap();
        let config_path = dir.join("config.toml");
        fs::write(&config_path, "[popup]\n").unwrap();
        fs::write(dir.join("themes").join("a.toml"), "[style]\n").unwrap();
        fs::write(dir.join("themes").join("b.toml"), "[style]\n").unwrap();
        let config_str = config_path.display().to_string();
        let candidates = theme_candidates(&config_str);
        assert_eq!(candidates.len(), 2, "{candidates:?}");
        assert!(candidates.iter().all(|path| path.ends_with(".toml")));
        // The config file itself is never offered, even though it is TOML.
        assert!(!candidates.iter().any(|path| path.ends_with("config.toml")));

        let created = create_theme_file(&config_str, &json!({})).expect("create theme");
        assert!(created.ends_with("custom-1.toml"), "{created}");
        assert!(
            normalize_theme_path(&created, &config_str).is_file(),
            "created file must exist"
        );
        Config::validate_theme_reference(&created, &expand_home(&config_str))
            .expect("created theme must validate");
        let again = theme_candidates(&config_str);
        assert_eq!(again.len(), 3, "{again:?}");
        let second = create_theme_file(&config_str, &json!({})).expect("create again");
        assert_ne!(created, second);
        fs::remove_dir_all(&dir).ok();
    }
}
