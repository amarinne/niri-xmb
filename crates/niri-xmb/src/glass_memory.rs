//! Persist ink decisions, never captured desktop pixels.
use crate::config::{Config, GlassMode, StyleConfig};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Default)]
pub struct GlassMemory {
    path: Option<PathBuf>,
    theme: String,
    themes: HashMap<String, HashMap<String, bool>>,
}
impl GlassMemory {
    pub fn load(config: &Config) -> Self {
        let root = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
            });
        let path = root.map(|root| root.join("niri-xmb/glass-ink.json"));
        let themes = path
            .as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path,
            theme: config.theme.clone().unwrap_or_default(),
            themes,
        }
    }
    pub fn ink(&self) -> HashMap<String, bool> {
        self.themes.get(&self.theme).cloned().unwrap_or_default()
    }
    pub fn save(&mut self, ink: HashMap<String, bool>) {
        if ink.is_empty() || self.themes.get(&self.theme) == Some(&ink) {
            return;
        }
        let mut themes = self.themes.clone();
        themes.insert(self.theme.clone(), ink);
        let Some(path) = &self.path else {
            return;
        };
        let result = (|| -> anyhow::Result<()> {
            std::fs::create_dir_all(path.parent().expect("state path has a parent"))?;
            let temporary = path.with_extension(format!("json.{}", std::process::id()));
            std::fs::write(&temporary, serde_json::to_vec(&themes)?)?;
            std::fs::rename(&temporary, path)?;
            Ok(())
        })();
        if result.is_ok() {
            self.themes = themes;
        }
        if let Err(error) = result {
            tracing::warn!(%error,"could not save glass ink choice");
        }
    }
}

/// Choose light or dark ink without a captured backdrop.
///
/// The compositor backend never samples the desktop, so there is nothing to
/// measure. Forced modes keep their meaning; `auto` reuses the remembered
/// choice for this theme, and seeds it from the theme background luminance on
/// the first run. Remembering the value keeps the material stable instead of
/// re-deciding from a stale capture.
pub fn compositor_ink(style: &StyleConfig, remembered: Option<bool>) -> bool {
    match style.glass_mode {
        GlassMode::Dark => true,
        GlassMode::Light => false,
        GlassMode::Auto => remembered.unwrap_or_else(|| seed_light_ink(style)),
    }
}

/// Dark theme surfaces take light ink; light theme surfaces take dark ink.
fn seed_light_ink(style: &StyleConfig) -> bool {
    let color = style.background.get();
    let luminance = 0.2126 * color.red() + 0.7152 * color.green() + 0.0722 * color.blue();
    luminance < 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(mode: GlassMode) -> StyleConfig {
        StyleConfig {
            glass_mode: mode,
            ..StyleConfig::default()
        }
    }

    #[test]
    fn compositor_ink_keeps_forced_modes_and_remembers_auto() {
        assert!(compositor_ink(&style(GlassMode::Dark), Some(false)));
        assert!(!compositor_ink(&style(GlassMode::Light), Some(true)));
        assert!(!compositor_ink(&style(GlassMode::Auto), Some(false)));
        assert!(compositor_ink(&style(GlassMode::Auto), Some(true)));
    }

    #[test]
    fn compositor_ink_seeds_auto_from_the_theme_background() {
        let dark = StyleConfig::default();
        assert!(
            compositor_ink(&dark, None),
            "the built-in dark background seeds light ink"
        );
        let light = StyleConfig {
            background: crate::draw::StyleColor::parse("#f2f6f8fa").unwrap(),
            ..StyleConfig::default()
        };
        assert!(
            !compositor_ink(&light, None),
            "a light theme background seeds dark ink"
        );
    }
}
