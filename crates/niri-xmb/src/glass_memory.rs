//! Persist ink decisions, never captured desktop pixels.
use crate::config::Config;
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
