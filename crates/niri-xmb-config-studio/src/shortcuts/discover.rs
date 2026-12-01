//! Filesystem adapters for the cross-component shortcut inventory.
//!
//! Every adapter follows an active config chain, ignores backups, and records
//! a coverage row even when it finds no shortcuts. Discovery runs on startup
//! and on an explicit reload; the keyboard page's periodic refresh only
//! replaces the Niri and XKB slices.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::keymap::NiriKeymap;
use kdl::{KdlDocument, KdlNode};

mod fcitx;
mod ffxiv;

use super::{
    Chord, Coverage, CoverageState, Enabled, Entry, EntryKind, PluginState, Provenance, Scope,
    SourceRef,
};

/// Filesystem roots. Tests and the headless harness can point these at a
/// sanitized fixture instead of the live home.
#[derive(Debug, Clone)]
pub struct Paths {
    pub home: PathBuf,
    pub config: PathBuf,
    pub data: PathBuf,
    /// System configuration root, normally `/etc`.
    pub system: PathBuf,
    /// Installed read-only data root, normally `/usr/share`.
    pub share: PathBuf,
    pub xlcore: PathBuf,
}

impl Paths {
    pub fn from_env() -> Self {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let config = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        let data = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"));
        Self {
            xlcore: home.join(".xlcore"),
            home,
            config,
            data,
            system: PathBuf::from("/etc"),
            share: PathBuf::from("/usr/share"),
        }
    }

    #[cfg(test)]
    pub fn from_home(home: impl Into<PathBuf>) -> Self {
        let home = home.into();
        Self {
            config: home.join(".config"),
            data: home.join(".local/share"),
            xlcore: home.join(".xlcore"),
            system: home.join(".system"),
            share: home.join(".system"),
            home,
        }
    }
}

pub(crate) fn load(niri: &NiriKeymap, paths: &Paths) -> (Vec<Entry>, Vec<Coverage>) {
    let mut builder = Builder::default();
    add_niri(&mut builder, niri);
    add_xkb(&mut builder, niri, paths);
    fcitx::add_fcitx(&mut builder, paths);
    add_noctalia(&mut builder, paths);
    add_btt(&mut builder, paths);
    add_eglo(&mut builder, paths);
    add_dalamud(&mut builder, paths);
    ffxiv::add_ffxiv(&mut builder, paths);
    add_terminals(&mut builder, paths);
    add_browsers(&mut builder, paths);
    add_editors(&mut builder, paths);
    add_launchers(&mut builder, paths);
    add_media(&mut builder, paths);
    add_portal(&mut builder, paths);
    add_remaps(&mut builder, paths);
    (builder.entries, builder.coverage)
}

pub(crate) fn niri_and_xkb(niri: &NiriKeymap, paths: &Paths) -> (Vec<Entry>, Vec<Coverage>) {
    let mut builder = Builder::default();
    add_niri(&mut builder, niri);
    add_xkb(&mut builder, niri, paths);
    (builder.entries, builder.coverage)
}

#[derive(Default)]
struct Builder {
    entries: Vec<Entry>,
    coverage: Vec<Coverage>,
}

impl Builder {
    fn add(&mut self, mut entry: Entry) {
        entry.id = format!("{}:{:03}", entry.component, self.entries.len());
        self.entries.push(entry);
    }

    /// Merge identical owner/action/scope/chord rows from two source fields,
    /// keeping both source references.
    fn add_or_merge(&mut self, mut entry: Entry) {
        let key = (
            entry.owner.clone(),
            entry.component.clone(),
            entry.action.clone(),
            entry.scope.clone(),
            entry.chord.canonical_text(),
            entry.enabled,
        );
        if let Some(existing) = self.entries.iter_mut().find(|other| {
            (
                other.owner.clone(),
                other.component.clone(),
                other.action.clone(),
                other.scope.clone(),
                other.chord.canonical_text(),
                other.enabled,
            ) == key
        }) {
            existing.sources.append(&mut entry.sources);
            existing.uncertainty.append(&mut entry.uncertainty);
            return;
        }
        self.add(entry);
    }
}

fn add_niri(builder: &mut Builder, keymap: &NiriKeymap) {
    for bind in &keymap.binds {
        let chord = Chord::from_text(&bind.hotkey);
        let mut uncertainty = Vec::new();
        if chord_has_mod_alias(&chord) {
            uncertainty.push(
                "Niri Mod alias: displayed as Mod, matched as Super for overlap checks".into(),
            );
        }
        if bind.shadowed {
            uncertainty.push("Shadowed by a later niri bind".into());
        }
        if bind.duplicate {
            uncertainty.push("Niri refuses a repeated key in one binds block".into());
        }
        builder.add(Entry {
            id: String::new(),
            owner: "Niri".into(),
            component: "niri".into(),
            kind: EntryKind::Action,
            action: if bind.action.is_empty() {
                "(no action node)".into()
            } else {
                bind.action_text()
            },
            detail: bind.title.clone(),
            chord,
            scope: Scope::Global,
            enabled: if bind.duplicate {
                Enabled::Invalid
            } else {
                Enabled::Yes
            },
            plugin_state: PluginState::NotPlugin,
            shadowed: bind.shadowed,
            duplicate: bind.duplicate,
            provenance: Provenance::Configured,
            sources: vec![SourceRef::new(
                bind.file.clone(),
                format!("binds {}", bind.hotkey),
                "niri KDL",
            )],
            uncertainty,
            conflicts: Vec::new(),
        });
    }
    let state = if keymap.files.is_empty() {
        CoverageState::Unreadable
    } else if keymap.errors.is_empty() {
        CoverageState::Complete
    } else {
        CoverageState::Partial
    };
    let mut detail = if keymap.files.is_empty() {
        "No readable niri config or include".to_string()
    } else {
        format!(
            "{} effective of {} parsed binds from {} files",
            keymap.effective_count(),
            keymap.binds.len(),
            keymap.files.len()
        )
    };
    if !keymap.errors.is_empty() {
        detail.push_str(&format!("; errors: {}", keymap.errors.join(" | ")));
    }
    let mut coverage = Coverage::new("niri", "Niri", state, detail);
    for file in &keymap.files {
        coverage = coverage.source(file.clone());
    }
    coverage = coverage.evidence(format!(
        "{} effective binds; includes resolved relative to the including file",
        keymap.effective_count()
    ));
    builder.coverage.push(coverage);
}

fn chord_has_mod_alias(chord: &Chord) -> bool {
    chord
        .steps
        .iter()
        .any(|step| step.modifiers.iter().any(|modifier| modifier == "Mod"))
}

fn add_xkb(builder: &mut Builder, keymap: &NiriKeymap, paths: &Paths) {
    let mut xkb_files = Vec::new();
    let mut input_files = Vec::new();
    for file in &keymap.files {
        let Ok(text) = fs::read_to_string(file) else {
            continue;
        };
        let Ok(document) = KdlDocument::parse(&text) else {
            continue;
        };
        for path in xkb_paths(&document, file, &paths.home) {
            input_files.push(file.clone());
            if !xkb_files.contains(&path) {
                xkb_files.push(path);
            }
        }
    }
    if xkb_files.is_empty() {
        builder.coverage.push(
            Coverage::new(
                "xkb",
                "XKB",
                CoverageState::Unsupported,
                "No niri xkb file declared; the session layout is not expanded as remaps",
            )
            .evidence("System layout query is outside this read-only inventory"),
        );
        return;
    }
    let mut state = CoverageState::Complete;
    let mut notes: Vec<String> = Vec::new();
    let mut bases = Vec::new();
    let mut sources = Vec::new();
    for file in &xkb_files {
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) => {
                state = CoverageState::Unreadable;
                notes.push(format!("{}: {error}", file.display()));
                continue;
            }
        };
        sources.push(file.clone());
        let (entries, base, unknown) = xkb_entries(&text, file);
        for (trigger, action, key) in entries {
            builder.add(Entry {
                id: String::new(),
                owner: "XKB".into(),
                component: "xkb".into(),
                kind: EntryKind::Remap,
                action: action.into(),
                detail: Some("Output mapping, not an action shortcut".into()),
                chord: Chord::from_parts(&[], trigger),
                scope: Scope::Global,
                enabled: Enabled::Yes,
                plugin_state: PluginState::NotPlugin,
                shadowed: false,
                duplicate: false,
                provenance: Provenance::Configured,
                sources: vec![SourceRef::new(file.clone(), key, "xkb symbols")],
                uncertainty: vec![
                    "Declared XKB option parsed; base symbols and full xkb semantics are not expanded"
                        .into(),
                ],
                conflicts: Vec::new(),
            });
        }
        bases.extend(base);
        if !unknown.is_empty() {
            state = CoverageState::Partial;
            notes.push(format!("unparsed xkb options: {}", unknown.join(", ")));
        }
    }
    let detail = if notes.is_empty() {
        "Declared niri xkb options parsed; base symbols are not expanded".to_string()
    } else {
        format!(
            "Declared niri xkb options parsed; base symbols are not expanded; {}",
            notes.join(" | ")
        )
    };
    let mut coverage = Coverage::new("xkb", "XKB", state, detail);
    for file in sources {
        coverage = coverage.source(file);
    }
    for input in input_files {
        coverage = coverage.source(input);
    }
    if !bases.is_empty() {
        coverage = coverage.evidence(format!("base include: {}", bases.join("+")));
    }
    builder.coverage.push(coverage);
}

fn xkb_paths(document: &KdlDocument, including: &Path, home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for node in document.nodes() {
        walk_xkb_node(node, including, home, &mut out);
    }
    out
}

fn walk_xkb_node(node: &KdlNode, including: &Path, home: &Path, out: &mut Vec<PathBuf>) {
    if node.name().value() == "xkb" {
        let file = kdl_child_string(node, "file").or_else(|| kdl_property_string(node, "file"));
        if let Some(file) = file {
            let path = expand_tilde(PathBuf::from(file), home);
            out.push(if path.is_absolute() {
                path
            } else {
                including
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(path)
            });
        }
    }
    if let Some(children) = node.children() {
        for child in children.nodes() {
            walk_xkb_node(child, including, home, out);
        }
    }
}

fn expand_tilde(path: PathBuf, home: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) => home.join(rest),
        Err(_) => path,
    }
}

fn kdl_property_string(node: &KdlNode, name: &str) -> Option<String> {
    node.entries()
        .iter()
        .find(|entry| entry.name().is_some_and(|key| key.value() == name))
        .and_then(|entry| entry.value().as_string())
        .map(str::to_string)
}

fn kdl_child_string(node: &KdlNode, name: &str) -> Option<String> {
    node.children()?
        .nodes()
        .iter()
        .find(|child| child.name().value() == name)
        .and_then(|child| {
            child
                .entries()
                .iter()
                .find(|entry| entry.name().is_none())
                .and_then(|entry| entry.value().as_string())
        })
        .map(str::to_string)
}

type XkbEntry = (&'static str, &'static str, String);
type XkbEntries = (Vec<XkbEntry>, Vec<String>, Vec<String>);

fn strip_xkb_line_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => in_quotes = !in_quotes,
            b'/' if !in_quotes && i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                return &line[..i];
            }
            _ => {}
        }
        i += 1;
    }
    line
}

fn is_cleared_caps_lock_modifier_map(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("modifier_map") else {
        return false;
    };
    let Some(first_char) = rest.chars().next() else {
        return false;
    };
    if !first_char.is_ascii_whitespace() {
        return false;
    }
    let rest = rest.trim_start();
    let Some((modifier, body)) = rest.split_once('{') else {
        return false;
    };
    modifier.trim().eq_ignore_ascii_case("none")
        && body
            .split('}')
            .next()
            .is_some_and(|keys| keys.contains("Caps_Lock"))
}

fn xkb_entries(text: &str, _file: &Path) -> XkbEntries {
    let mut entries = Vec::new();
    let mut base = Vec::new();
    let mut unknown = Vec::new();
    for line in text.lines() {
        let trimmed = strip_xkb_line_comment(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains("include")
            && trimmed.contains('"')
            && let Some(include) = first_quoted(trimmed)
        {
            for token in include.split('+') {
                match xkb_option(token) {
                    Some((trigger, action)) => {
                        entries.push((trigger, action, format!("xkb_symbols include {token}")));
                        if trigger == "shift_l" {
                            entries.push((
                                "shift_r",
                                action,
                                format!("xkb_symbols include {token}"),
                            ));
                        }
                    }
                    None if xkb_base(token) => base.push(token.to_string()),
                    None => unknown.push(token.to_string()),
                }
            }
        }
        if is_cleared_caps_lock_modifier_map(trimmed) {
            entries.push((
                "caps_lock",
                "Caps Lock modifier map cleared",
                "modifier_map None { Caps_Lock }".to_string(),
            ));
        }
    }
    (entries, base, unknown)
}

fn first_quoted(text: &str) -> Option<&str> {
    let start = text.find('"')? + 1;
    let end = text[start..].find('"')? + start;
    Some(&text[start..end])
}

fn xkb_base(token: &str) -> bool {
    matches!(
        token,
        "pc" | "us" | "inet" | "evdev" | "complete" | "qwerty"
    ) || token.starts_with("inet(")
        || token.starts_with("aliases(")
        || token.starts_with("pc")
}

fn xkb_option(token: &str) -> Option<(&'static str, &'static str)> {
    let normalized = token.replace(':', "(");
    let normalized = if normalized.ends_with(')') {
        normalized
    } else {
        normalized + ")"
    };
    match normalized.as_str() {
        "capslock(super)" | "caps(super)" => Some(("caps_lock", "Caps Lock acts as Super")),
        "capslock(ctrl)" | "caps(ctrl)" => Some(("caps_lock", "Caps Lock acts as Ctrl")),
        "shift(both_capslock)" | "shift(both_capslock_cancel)" => {
            Some(("shift_l", "Either Shift cancels Caps Lock"))
        }
        _ => None,
    }
}

fn add_noctalia(builder: &mut Builder, paths: &Paths) {
    let settings_path = paths.config.join("noctalia/settings.json");
    let plugins_path = paths.config.join("noctalia/plugins.json");
    let Ok(settings) = read_json(&settings_path) else {
        builder.coverage.push(
            Coverage::new(
                "noctalia",
                "Noctalia",
                CoverageState::Unreadable,
                "Noctalia settings.json is absent or not valid JSON",
            )
            .source(&settings_path),
        );
        return;
    };
    let mut settings_version = None;
    let mut walk = |value: &Value, path: &str| {
        if path == "sessionMenu.powerOptions"
            && let Some(options) = value.as_array()
        {
            for (index, option) in options.iter().enumerate() {
                let Some(keybind) = option.get("keybind").and_then(Value::as_str) else {
                    continue;
                };
                if keybind.trim().is_empty() {
                    continue;
                }
                let enabled = option
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let action = option
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("Session action");
                builder.add(Entry {
                    id: String::new(),
                    owner: "Noctalia".into(),
                    component: "noctalia".into(),
                    kind: EntryKind::Action,
                    action: format!("Session menu: {}", humanize(action)),
                    detail: Some(format!("powerOptions[{index}]")),
                    chord: Chord::from_text(keybind),
                    scope: Scope::Mode("Noctalia session menu".into()),
                    enabled: if enabled { Enabled::Yes } else { Enabled::No },
                    plugin_state: PluginState::NotPlugin,
                    shadowed: false,
                    duplicate: false,
                    provenance: Provenance::Configured,
                    sources: vec![SourceRef::new(
                        &settings_path,
                        format!("sessionMenu.powerOptions[{index}].keybind"),
                        "Noctalia settings JSON",
                    )],
                    uncertainty: Vec::new(),
                    conflicts: Vec::new(),
                });
            }
        }
        if path == "general.keybinds"
            && let Some(keybinds) = value.as_object()
        {
            for (action, keys) in keybinds {
                let Some(keys) = keys.as_array() else {
                    continue;
                };
                for key in keys
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|key| !key.trim().is_empty())
                {
                    builder.add_or_merge(Entry {
                        id: String::new(),
                        owner: "Noctalia".into(),
                        component: "noctalia".into(),
                        kind: EntryKind::Action,
                        action: noctalia_action(action),
                        detail: Some(format!("general.keybinds.{action}")),
                        chord: Chord::from_text(key),
                        scope: Scope::Mode("Noctalia dialogs".into()),
                        enabled: Enabled::Yes,
                        plugin_state: PluginState::NotPlugin,
                        shadowed: false,
                        duplicate: false,
                        provenance: Provenance::Configured,
                        sources: vec![SourceRef::new(
                            &settings_path,
                            format!("general.keybinds.{action}"),
                            "Noctalia settings JSON",
                        )],
                        uncertainty: Vec::new(),
                        conflicts: Vec::new(),
                    });
                }
            }
        }
        if path == "settingsVersion" {
            settings_version = value.as_u64();
        }
    };
    walk_json(&settings, "", &mut walk);

    let mut enabled_plugins = Vec::new();
    if let Ok(plugins) = read_json(&plugins_path)
        && let Some(states) = plugins.get("states").and_then(Value::as_object)
    {
        for (name, state) in states {
            if state
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                enabled_plugins.push(name.clone());
            }
        }
    }
    for plugin in &enabled_plugins {
        let plugin_settings = paths
            .config
            .join("noctalia/plugins")
            .join(plugin)
            .join("settings.json");
        let Ok(value) = read_json(&plugin_settings) else {
            continue;
        };
        let mut add_plugin = |value: &Value, path: &str| {
            let Some(keybind) = value.as_str().filter(|key| !key.trim().is_empty()) else {
                return;
            };
            if !(path.ends_with(".keybind") || path.ends_with(".shortcut")) {
                return;
            }
            builder.add(Entry {
                id: String::new(),
                owner: format!("Noctalia plugin {plugin}"),
                component: "noctalia".into(),
                kind: EntryKind::Action,
                action: humanize(path.rsplit('.').next().unwrap_or(path)),
                detail: Some(path.to_string()),
                chord: Chord::from_text(keybind),
                scope: Scope::Mode(format!("Noctalia plugin {plugin}")),
                enabled: Enabled::Unknown,
                plugin_state: PluginState::NotPlugin,
                shadowed: false,
                duplicate: false,
                provenance: Provenance::Configured,
                sources: vec![SourceRef::new(
                    plugin_settings.clone(),
                    path,
                    "Noctalia plugin settings JSON",
                )],
                uncertainty: vec!["Plugin runtime state not asserted".into()],
                conflicts: Vec::new(),
            });
        };
        walk_json(&value, "", &mut add_plugin);
    }
    let state = CoverageState::Partial;
    let detail = format!(
        "settingsVersion {}; shell settings parsed; {} enabled plugins scanned; plugin code shortcuts and built-in defaults are not exported",
        settings_version.map_or_else(|| "?".to_string(), |version| version.to_string()),
        enabled_plugins.len()
    );
    let mut coverage = Coverage::new("noctalia", "Noctalia", state, detail)
        .source(&settings_path)
        .source(&plugins_path);
    for plugin in &enabled_plugins {
        coverage = coverage.source(
            paths
                .config
                .join("noctalia/plugins")
                .join(plugin)
                .join("settings.json"),
        );
    }
    builder.coverage.push(coverage);
}

fn noctalia_action(key: &str) -> String {
    match key {
        "keyDown" => "Dialog: Move Down".into(),
        "keyEnter" => "Dialog: Confirm".into(),
        "keyEscape" => "Dialog: Close".into(),
        "keyLeft" => "Dialog: Move Left".into(),
        "keyRemove" => "Dialog: Remove".into(),
        "keyRight" => "Dialog: Move Right".into(),
        "keyUp" => "Dialog: Move Up".into(),
        other => format!("Dialog: {}", humanize(other)),
    }
}

fn add_btt(builder: &mut Builder, paths: &Paths) {
    let config_path = paths
        .xlcore
        .join("pluginConfigs/BilingualTooltips/main.json");
    let legacy_path = paths
        .xlcore
        .join("pluginConfigs/BilingualTooltips.json.old");
    let Ok(value) = read_json(&config_path) else {
        let detail = if legacy_path.is_file() {
            "Current BTT main.json is absent; only a legacy .json.old backup exists, which is not read"
        } else {
            "BTT main.json is absent or not valid JSON"
        };
        builder.coverage.push(
            Coverage::new("btt", "BTT", CoverageState::Unreadable, detail).source(&config_path),
        );
        return;
    };
    let manifest = plugin_manifest(&paths.xlcore, "BilingualTooltips");
    let plugin_state = manifest
        .as_ref()
        .map_or(PluginState::Unknown, ManifestInfo::plugin_state);
    for (enabled_key, hotkey_key, action) in [
        (
            "LookupHistoryHotkeyEnabled",
            "LookupHistoryHotkey",
            "Toggle lookup history",
        ),
        (
            "TooltipShortcutEnabled",
            "TooltipShortcutHotkey",
            "Tooltip shortcut",
        ),
        (
            "TalkDialogueOverlayShortcutEnabled",
            "TalkDialogueOverlayShortcutHotkey",
            "Toggle talk dialogue overlay",
        ),
    ] {
        let Some(codes) = value.get(hotkey_key).and_then(json_u32_array) else {
            continue;
        };
        let Some(chord) = Chord::from_codes(&codes) else {
            continue;
        };
        let enabled =
            value
                .get(enabled_key)
                .and_then(Value::as_bool)
                .map_or(Enabled::Unknown, |enabled| {
                    if enabled { Enabled::Yes } else { Enabled::No }
                });
        let mut uncertainty =
            vec!["BTT key codes mapped from .NET Forms values; left/right is not encoded".into()];
        match plugin_state {
            PluginState::Disabled => uncertainty.push(
                "Installed manifest has Disabled=true: the configured feature toggle does not run"
                    .into(),
            ),
            PluginState::Enabled => uncertainty.push(
                "Installed manifest is enabled; Dalamud runtime hotkey registration is not asserted"
                    .into(),
            ),
            PluginState::Unknown => uncertainty.push(
                "Installed manifest not found: plugin activation is Unknown and is not inferred from this config"
                    .into(),
            ),
            PluginState::NotPlugin => {}
        }
        builder.add(Entry {
            id: String::new(),
            owner: "BTT".into(),
            component: "btt".into(),
            kind: EntryKind::Action,
            action: action.into(),
            detail: Some(format!("{hotkey_key} = {codes:?}")),
            chord,
            scope: Scope::App("FINAL FANTASY XIV".into()),
            enabled,
            plugin_state,
            shadowed: false,
            duplicate: false,
            provenance: Provenance::Configured,
            sources: vec![SourceRef::new(
                &config_path,
                hotkey_key,
                "Dalamud plugin JSON",
            )],
            uncertainty,
            conflicts: Vec::new(),
        });
    }
    let detail = match &manifest {
        Some(manifest) => format!(
            "BTT {} (Dalamud API {}); manifest Disabled={}; current main.json parsed; runtime registration not asserted; legacy .json.old is not read",
            manifest.version,
            manifest.api,
            manifest
                .disabled
                .map_or("unknown".to_string(), |value| value.to_string())
        ),
        None => "BTT main.json parsed; installed manifest not found, so plugin activation is Unknown; legacy .json.old is not read".into(),
    };
    let mut coverage =
        Coverage::new("btt", "BTT", CoverageState::Partial, detail).source(&config_path);
    if let Some(manifest) = &manifest {
        coverage = coverage.source(&manifest.path).evidence(format!(
            "manifest {}: Disabled={}",
            manifest.path.display(),
            manifest
                .disabled
                .map_or("unknown".to_string(), |value| value.to_string())
        ));
    }
    builder.coverage.push(coverage);
}

fn add_eglo(builder: &mut Builder, paths: &Paths) {
    let config_path = paths.xlcore.join("pluginConfigs/Echoglossian.json");
    let Ok(value) = read_json(&config_path) else {
        builder.coverage.push(
            Coverage::new(
                "eglo",
                "Eglo (Echoglossian)",
                CoverageState::Unsupported,
                "Eglo/Echoglossian config not detected",
            )
            .source(&config_path),
        );
        return;
    };
    let manifest = plugin_manifest(&paths.xlcore, "Echoglossian");
    let plugin_state = manifest
        .as_ref()
        .map_or(PluginState::Unknown, ManifestInfo::plugin_state);
    let config_version = value
        .get("Version")
        .map_or_else(|| "?".to_string(), Value::to_string);
    let mut hotkey_fields = Vec::new();
    collect_hotkey_fields(&value, "", &mut hotkey_fields);
    for (path, field) in &hotkey_fields {
        let Some(codes) = json_u32_array(field) else {
            continue;
        };
        let Some(chord) = Chord::from_codes(&codes) else {
            continue;
        };
        let mut uncertainty = vec![
            "Echoglossian config-only field; built-in and dynamic shortcut registration is not established"
                .into(),
        ];
        match plugin_state {
            PluginState::Disabled => uncertainty
                .push("Installed manifest has Disabled=true: the plugin does not run".into()),
            PluginState::Enabled => uncertainty
                .push("Installed manifest is enabled; runtime registration is not asserted".into()),
            PluginState::Unknown => uncertainty.push(
                "Installed manifest not found: plugin activation is Unknown and is not inferred from config"
                    .into(),
            ),
            PluginState::NotPlugin => {}
        }
        builder.add(Entry {
            id: String::new(),
            owner: "Eglo (Echoglossian)".into(),
            component: "eglo".into(),
            kind: EntryKind::Action,
            action: humanize(path.rsplit('.').next().unwrap_or(path)),
            detail: Some(format!("{path} = {codes:?}")),
            chord,
            scope: Scope::App("FINAL FANTASY XIV".into()),
            enabled: Enabled::Unknown,
            plugin_state,
            shadowed: false,
            duplicate: false,
            provenance: Provenance::Configured,
            sources: vec![SourceRef::new(
                &config_path,
                path.clone(),
                "Dalamud plugin JSON",
            )],
            uncertainty,
            conflicts: Vec::new(),
        });
    }
    let detail = match &manifest {
        Some(manifest) => format!(
            "Echoglossian {} config Version {}; manifest Disabled={}; {} shortcut-like fields parsed config-only; built-in/dynamic shortcuts and runtime registration not established",
            manifest.version,
            config_version,
            manifest
                .disabled
                .map_or("unknown".to_string(), |value| value.to_string()),
            hotkey_fields.len()
        ),
        None => format!(
            "Echoglossian config Version {}; installed manifest not found, so plugin activation is Unknown; {} shortcut-like fields parsed config-only; built-in/dynamic shortcuts and runtime registration not established",
            config_version,
            hotkey_fields.len()
        ),
    };
    let mut coverage = Coverage::new(
        "eglo",
        "Eglo (Echoglossian)",
        CoverageState::Partial,
        detail,
    )
    .source(&config_path);
    if let Some(manifest) = &manifest {
        coverage = coverage
            .source(&manifest.path)
            .evidence("Matched installed Echoglossian plugin manifest/version")
            .evidence(format!(
                "manifest {}: Disabled={}",
                manifest.path.display(),
                manifest
                    .disabled
                    .map_or("unknown".to_string(), |value| value.to_string())
            ));
    }
    builder.coverage.push(coverage);
}

fn add_dalamud(builder: &mut Builder, paths: &Paths) {
    let configs = paths.xlcore.join("pluginConfigs");
    let Ok(read_dir) = fs::read_dir(&configs) else {
        builder.coverage.push(
            Coverage::new(
                "dalamud",
                "Dalamud plugins",
                CoverageState::Unsupported,
                "No Dalamud pluginConfigs directory",
            )
            .source(&configs),
        );
        return;
    };
    let mut scanned = 0;
    let mut skipped = Vec::new();
    let mut sources = Vec::new();
    let mut files: Vec<PathBuf> = read_dir
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|extension| extension == "json")
                && !path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with("BilingualTooltips") || name.starts_with("Echoglossian")
                    })
        })
        .collect();
    files.sort();
    for path in files {
        let size = fs::metadata(&path)
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        if size > 512 * 1024 {
            skipped.push(
                path.file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("?")
                    .to_string(),
            );
            continue;
        }
        let Ok(value) = read_json(&path) else {
            skipped.push(
                path.file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("?")
                    .to_string(),
            );
            continue;
        };
        scanned += 1;
        sources.push(path.clone());
        let plugin = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("Dalamud plugin")
            .to_string();
        let manifest = plugin_manifest(&paths.xlcore, &plugin);
        let plugin_state = manifest
            .as_ref()
            .map_or(PluginState::Unknown, ManifestInfo::plugin_state);
        let mut fields = Vec::new();
        collect_hotkey_fields(&value, "", &mut fields);
        for (field_path, field) in fields {
            let Some(chord) = dalamud_chord(field) else {
                continue;
            };
            let mut uncertainty = vec![
                "Config-only shortcut field; feature toggle and default baseline are not established"
                    .into(),
            ];
            match plugin_state {
                PluginState::Disabled => uncertainty
                    .push("Installed manifest has Disabled=true: the plugin does not run".into()),
                PluginState::Enabled => uncertainty.push(
                    "Installed manifest is enabled; runtime hotkey registration is not asserted"
                        .into(),
                ),
                PluginState::Unknown => uncertainty.push(
                    "Installed manifest not found: plugin activation is Unknown and is not inferred from config"
                        .into(),
                ),
                PluginState::NotPlugin => {}
            }
            builder.add(Entry {
                id: String::new(),
                owner: plugin.clone(),
                component: "dalamud".into(),
                kind: EntryKind::Action,
                action: humanize(field_path.rsplit('.').next().unwrap_or(&field_path)),
                detail: Some(field_path.clone()),
                chord,
                scope: Scope::App("FINAL FANTASY XIV".into()),
                enabled: Enabled::Unknown,
                plugin_state,
                shadowed: false,
                duplicate: false,
                provenance: Provenance::Unknown,
                sources: vec![SourceRef::new(
                    path.clone(),
                    field_path,
                    "Dalamud plugin JSON",
                )],
                uncertainty,
                conflicts: Vec::new(),
            });
        }
    }
    let state = if scanned == 0 {
        CoverageState::Unsupported
    } else {
        CoverageState::Partial
    };
    let detail = format!(
        "Scanned {scanned} top-level plugin JSON configs; {} oversized or unreadable configs skipped; nested/opaque plugin configs not parsed",
        skipped.len()
    );
    let mut coverage = Coverage::new("dalamud", "Dalamud plugins", state, detail)
        .source(&configs)
        .evidence("BTT and Eglo/Echoglossian are covered by their own adapters");
    for source in sources {
        coverage = coverage.source(source);
    }
    builder.coverage.push(coverage);
}

fn dalamud_chord(value: &Value) -> Option<Chord> {
    if let Some(codes) = json_u32_array(value) {
        return Chord::from_codes(&codes);
    }
    let object = value.as_object()?;
    let hotkey = object.get("Hotkey").and_then(Value::as_u64)? as u32;
    if hotkey == 0 {
        return None;
    }
    let mut codes = Vec::new();
    for modifier in ["Modifier1", "Modifier2"] {
        if let Some(code) = object
            .get(modifier)
            .and_then(|value| value.get("Modifier"))
            .and_then(Value::as_u64)
            && code != 0
        {
            codes.push(code as u32);
        }
    }
    codes.push(hotkey);
    Chord::from_codes(&codes)
}

fn collect_hotkey_fields<'a>(value: &'a Value, path: &str, out: &mut Vec<(String, &'a Value)>) {
    match value {
        Value::Object(object) => {
            for (key, child) in object {
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                let lower = key.to_ascii_lowercase();
                if lower.contains("hotkey") || lower.contains("shortcut") {
                    out.push((child_path.clone(), child));
                }
                collect_hotkey_fields(child, &child_path, out);
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                collect_hotkey_fields(child, &format!("{path}[{index}]"), out);
            }
        }
        _ => {}
    }
}

struct DefaultBinding {
    key: &'static str,
    mods: &'static [&'static str],
    action: &'static str,
}

/// Alacritty 0.17.0 non-mode defaults, pinned from the installed
/// `/usr/share/man/man5/alacritty-bindings.5.gz` KEY BINDINGS table. Vi and
/// search modes are opt-in/transient and are reported as a remaining gap.
const ALACRITTY_017_DEFAULTS: &[DefaultBinding] = &[
    DefaultBinding {
        key: "Paste",
        mods: &[],
        action: "Paste",
    },
    DefaultBinding {
        key: "Copy",
        mods: &[],
        action: "Copy",
    },
    DefaultBinding {
        key: "L",
        mods: &["Control"],
        action: "ClearLogNotice",
    },
    DefaultBinding {
        key: "PageUp",
        mods: &["Shift"],
        action: "ScrollPageUp",
    },
    DefaultBinding {
        key: "PageDown",
        mods: &["Shift"],
        action: "ScrollPageDown",
    },
    DefaultBinding {
        key: "Home",
        mods: &["Shift"],
        action: "ScrollToTop",
    },
    DefaultBinding {
        key: "End",
        mods: &["Shift"],
        action: "ScrollToBottom",
    },
    DefaultBinding {
        key: "V",
        mods: &["Control", "Shift"],
        action: "Paste",
    },
    DefaultBinding {
        key: "C",
        mods: &["Control", "Shift"],
        action: "Copy",
    },
    DefaultBinding {
        key: "F",
        mods: &["Control", "Shift"],
        action: "SearchForward",
    },
    DefaultBinding {
        key: "B",
        mods: &["Control", "Shift"],
        action: "SearchBackward",
    },
    DefaultBinding {
        key: "Insert",
        mods: &["Shift"],
        action: "PasteSelection",
    },
    DefaultBinding {
        key: "0",
        mods: &["Control"],
        action: "ResetFontSize",
    },
    DefaultBinding {
        key: "=",
        mods: &["Control"],
        action: "IncreaseFontSize",
    },
    DefaultBinding {
        key: "+",
        mods: &["Control"],
        action: "IncreaseFontSize",
    },
    DefaultBinding {
        key: "NumpadAdd",
        mods: &["Control"],
        action: "IncreaseFontSize",
    },
    DefaultBinding {
        key: "-",
        mods: &["Control"],
        action: "DecreaseFontSize",
    },
    DefaultBinding {
        key: "NumpadSubtract",
        mods: &["Control"],
        action: "DecreaseFontSize",
    },
];

fn add_terminals(builder: &mut Builder, paths: &Paths) {
    let alacritty = paths.config.join("alacritty/alacritty.toml");
    let ghostty = paths.config.join("ghostty/config");
    let alacritty_doc = paths.share.join("man/man5/alacritty-bindings.5.gz");
    let alacritty_installed =
        alacritty.is_file() || paths.share.join("applications/Alacritty.desktop").is_file();
    let mut detected = Vec::new();
    let mut sources = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut user_chords = Vec::new();
    if alacritty_installed {
        detected.push("Alacritty");
        sources.push(alacritty.clone());
        if alacritty_doc.is_file() {
            sources.push(alacritty_doc.clone());
        }
    }
    if let Ok(text) = fs::read_to_string(&alacritty) {
        match text.parse::<toml::Value>() {
            Ok(value) => {
                if let Some(bindings) = value
                    .get("keyboard")
                    .and_then(|keyboard| keyboard.get("bindings"))
                    .and_then(toml::Value::as_array)
                {
                    for (index, binding) in bindings.iter().enumerate() {
                        let Some(key) = binding.get("key").and_then(toml::Value::as_str) else {
                            continue;
                        };
                        let mods: Vec<&str> = binding
                            .get("mods")
                            .and_then(toml::Value::as_str)
                            .map(|mods| {
                                mods.split([' ', '|'])
                                    .map(str::trim)
                                    .filter(|part| !part.is_empty())
                                    .collect()
                            })
                            .unwrap_or_default();
                        let action = binding
                            .get("chars")
                            .and_then(toml::Value::as_str)
                            .map(|chars| format!("text: {chars:?}"))
                            .or_else(|| {
                                binding
                                    .get("action")
                                    .and_then(toml::Value::as_str)
                                    .map(str::to_string)
                            })
                            .unwrap_or_else(|| "key binding".into());
                        let chord = Chord::from_parts(&mods, key);
                        user_chords.push(chord.clone());
                        builder.add(Entry {
                            id: String::new(),
                            owner: "Alacritty".into(),
                            component: "terminals".into(),
                            kind: EntryKind::Action,
                            action,
                            detail: Some(format!("keyboard.bindings[{index}]")),
                            chord,
                            scope: Scope::App("Alacritty".into()),
                            enabled: Enabled::Yes,
                            plugin_state: PluginState::NotPlugin,
                            shadowed: false,
                            duplicate: false,
                            provenance: Provenance::Override,
                            sources: vec![SourceRef::new(
                                &alacritty,
                                format!("keyboard.bindings[{index}]"),
                                "Alacritty TOML",
                            )],
                            uncertainty: Vec::new(),
                            conflicts: Vec::new(),
                        });
                    }
                }
            }
            Err(error) => notes.push(format!("Alacritty: {error}")),
        }
    }
    if alacritty_installed {
        for default in ALACRITTY_017_DEFAULTS {
            let chord = Chord::from_parts(default.mods, default.key);
            let shadowed = user_chords.iter().any(|user| user.overlaps(&chord));
            let mut uncertainty = vec![
                "Pinned Alacritty 0.17.0 default; mode conditions such as ~Alt are not encoded"
                    .into(),
            ];
            if shadowed {
                uncertainty.push("Shadowed by a matching keyboard.bindings override".into());
            }
            builder.add(Entry {
                id: String::new(),
                owner: "Alacritty".into(),
                component: "terminals".into(),
                kind: EntryKind::Action,
                action: default.action.into(),
                detail: Some("Alacritty 0.17.0 default KEY BINDINGS".into()),
                chord,
                scope: Scope::App("Alacritty".into()),
                enabled: Enabled::Yes,
                plugin_state: PluginState::NotPlugin,
                shadowed,
                duplicate: false,
                provenance: Provenance::BuiltinDefault,
                sources: vec![SourceRef::new(
                    &alacritty_doc,
                    "KEY BINDINGS",
                    "Alacritty 0.17.0 pinned default catalog",
                )],
                uncertainty,
                conflicts: Vec::new(),
            });
        }
        notes.push(
            "Alacritty: 0.17.0 non-mode defaults pinned; Vi/search-mode defaults are not included"
                .into(),
        );
    }
    if let Ok(text) = fs::read_to_string(&ghostty) {
        detected.push("Ghostty");
        sources.push(ghostty.clone());
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((raw, action)) = line.split_once('=') else {
                continue;
            };
            if raw.trim() != "keybind" {
                continue;
            }
            let Some((chord, action)) = action.trim().split_once('=') else {
                continue;
            };
            builder.add(Entry {
                id: String::new(),
                owner: "Ghostty".into(),
                component: "terminals".into(),
                kind: EntryKind::Action,
                action: action.trim().to_string(),
                detail: Some(format!("config line {}", index + 1)),
                chord: Chord::from_text(chord.trim()),
                scope: Scope::App("Ghostty".into()),
                enabled: Enabled::Yes,
                plugin_state: PluginState::NotPlugin,
                shadowed: false,
                duplicate: false,
                provenance: Provenance::Override,
                sources: vec![SourceRef::new(
                    &ghostty,
                    format!("keybind line {}", index + 1),
                    "Ghostty config",
                )],
                uncertainty: Vec::new(),
                conflicts: Vec::new(),
            });
        }
    }
    let state = if detected.is_empty() {
        CoverageState::Unsupported
    } else {
        CoverageState::Partial
    };
    let detail = if detected.is_empty() {
        "No supported terminal config detected; kitty/wezterm/foot are not present".into()
    } else {
        format!(
            "{} detected; user keybinds parsed; Alacritty 0.17.0 defaults pinned from installed alacritty-bindings(5); Ghostty has no installed binary/default catalog; Vi/search-mode defaults remain uncovered{}",
            detected.join(" and "),
            if notes.is_empty() {
                String::new()
            } else {
                format!("; {}", notes.join(" | "))
            }
        )
    };
    let mut coverage = Coverage::new("terminals", "Terminals", state, detail);
    for source in sources {
        coverage = coverage.source(source);
    }
    builder.coverage.push(coverage);
}

fn add_browsers(builder: &mut Builder, paths: &Paths) {
    let mut detected = Vec::new();
    let mut sources = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    for (name, root) in [
        ("Google Chrome", paths.config.join("google-chrome")),
        ("Chromium", paths.config.join("chromium")),
    ] {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        let mut found_profile = false;
        for entry in entries.filter_map(Result::ok) {
            let preferences = entry.path().join("Preferences");
            if !preferences.is_file() {
                continue;
            }
            found_profile = true;
            let Ok(value) = read_json(&preferences) else {
                notes.push(format!("{name}: Preferences unreadable"));
                continue;
            };
            let Some(commands) = value
                .get("extensions")
                .and_then(|extensions| extensions.get("commands"))
                .and_then(Value::as_object)
            else {
                continue;
            };
            sources.push(preferences.clone());
            for (shortcut, command) in commands {
                let shortcut = shortcut
                    .split_once(':')
                    .map_or(shortcut.as_str(), |(_, rest)| rest);
                let extension = command.get("extension").and_then(Value::as_str);
                let name_text = extension
                    .and_then(|id| {
                        value
                            .get("extensions")
                            .and_then(|extensions| extensions.get("settings"))
                            .and_then(|settings| settings.get(id))
                            .and_then(|setting| setting.get("manifest"))
                            .and_then(|manifest| manifest.get("name"))
                            .and_then(Value::as_str)
                    })
                    .unwrap_or("extension");
                let command_name = command
                    .get("command_name")
                    .and_then(Value::as_str)
                    .unwrap_or("command");
                let global = command.get("global").and_then(Value::as_bool);
                let mut uncertainty = vec![
                    "Extension command parsed from browser preferences; extension enable state not asserted"
                        .into(),
                ];
                if global.is_none() {
                    uncertainty.push(
                        "Browser profile omits the global flag, so the command scope is unknown"
                            .into(),
                    );
                }
                builder.add(Entry {
                    id: String::new(),
                    owner: name.into(),
                    component: "browsers".into(),
                    kind: EntryKind::Action,
                    action: format!("{name_text}: {command_name}"),
                    detail: Some(format!("Extensions command {shortcut}")),
                    chord: Chord::from_text(shortcut),
                    scope: match global {
                        Some(true) => Scope::Global,
                        Some(false) => Scope::App(name.into()),
                        None => Scope::Unknown,
                    },
                    enabled: Enabled::Yes,
                    plugin_state: PluginState::NotPlugin,
                    shadowed: false,
                    duplicate: false,
                    provenance: Provenance::Configured,
                    sources: vec![SourceRef::new(
                        &preferences,
                        format!("extensions.commands.{shortcut}"),
                        "Chromium Preferences JSON",
                    )],
                    uncertainty,
                    conflicts: Vec::new(),
                });
            }
        }
        if found_profile {
            detected.push(name);
        }
    }
    let firefox = paths.home.join(".mozilla/firefox");
    if firefox.is_dir() {
        detected.push("Firefox");
        sources.push(firefox);
        notes.push(
            "Firefox: extension shortcuts are not exported from prefs; built-in keymap not parsed"
                .into(),
        );
    }
    let state = if detected.is_empty() {
        CoverageState::Unsupported
    } else {
        CoverageState::Partial
    };
    let detail = if detected.is_empty() {
        "No supported browser profile detected".into()
    } else {
        format!(
            "{} detected; Chromium extension commands parsed; built-in browser keymaps and Firefox extension commands are not exported{}",
            detected.join(", "),
            if notes.is_empty() {
                String::new()
            } else {
                format!("; {}", notes.join(" | "))
            }
        )
    };
    let mut coverage = Coverage::new("browsers", "Browsers", state, detail);
    for source in sources {
        coverage = coverage.source(source);
    }
    builder.coverage.push(coverage);
}

/// Concrete normal-mode mappings returned by the installed
/// `nvim --clean --headless` 0.12.6 export. `<Plug>`-only entries are omitted
/// because they are not directly pressable shortcuts.
const NVIM_0126_DEFAULTS: &[(&str, &str, &str)] = &[
    ("%", "%", "MatchitNormalForward"),
    ("&", "&", ":&&<CR>"),
    ("Y", "Y", "y$"),
    ("[%", "[%", "MatchitNormalMultiBackward"),
    ("]%", "]%", "MatchitNormalMultiForward"),
    ("g%", "g%", "MatchitNormalBackward"),
    ("<C-W><C-D>", "Ctrl+W Ctrl+D", "<C-W>d"),
    (
        "<C-L>",
        "Ctrl+L",
        ":nohlsearch|diffupdate|normal! <C-L><CR>",
    ),
];

/// Strip JSONC comments (`//`, `/* ... */`) and trailing commas before `]`/`}`
/// while preserving string literals verbatim.
fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut no_comments = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        if in_string {
            let ch = input[i..].chars().next().unwrap();
            no_comments.push(ch);
            if ch == '\\' && i + 1 < bytes.len() {
                i += ch.len_utf8();
                let next = input[i..].chars().next().unwrap();
                no_comments.push(next);
                i += next.len_utf8();
                continue;
            }
            if ch == '"' {
                in_string = false;
            }
            i += ch.len_utf8();
            continue;
        }
        if bytes[i] == b'"' {
            in_string = true;
            no_comments.push('"');
            i += 1;
        } else if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            let ch = input[i..].chars().next().unwrap();
            no_comments.push(ch);
            i += ch.len_utf8();
        }
    }
    let bytes = no_comments.as_bytes();
    let mut out = String::with_capacity(no_comments.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        if in_string {
            let ch = no_comments[i..].chars().next().unwrap();
            out.push(ch);
            if ch == '\\' && i + 1 < bytes.len() {
                i += ch.len_utf8();
                let next = no_comments[i..].chars().next().unwrap();
                out.push(next);
                i += next.len_utf8();
                continue;
            }
            if ch == '"' {
                in_string = false;
            }
            i += ch.len_utf8();
            continue;
        }
        if bytes[i] == b'"' {
            in_string = true;
            out.push('"');
            i += 1;
        } else if bytes[i] == b',' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && matches!(bytes[j], b']' | b'}') {
                i += 1;
            } else {
                out.push(',');
                i += 1;
            }
        } else {
            let ch = no_comments[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn read_jsonc(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let stripped = strip_jsonc(&text);
    serde_json::from_str(&stripped).map_err(|error| error.to_string())
}

/// Translate Vim angle-bracket mapping notation (e.g. `<C-l>`, `<C-W><C-D>`,
/// `<S-Tab>`, `<M-x>`, `<leader>ff`) into canonical `Chord::from_text` syntax.
fn vim_lhs_to_chord_text(lhs: &str) -> String {
    let mut tokens = Vec::new();
    let mut rest = lhs.trim();
    while !rest.is_empty() {
        if let Some(after_open) = rest.strip_prefix('<')
            && let Some(end) = after_open.find('>')
        {
            let inner = &after_open[..end];
            tokens.push(translate_vim_bracket(inner));
            rest = &after_open[end + 1..];
            continue;
        }
        let next_bracket = rest.find('<').unwrap_or(rest.len());
        let plain = rest[..next_bracket].trim();
        if !plain.is_empty() {
            tokens.push(plain.to_string());
        }
        rest = &rest[next_bracket..];
    }
    tokens.join(" ")
}

fn translate_vim_bracket(inner: &str) -> String {
    let mut mods = Vec::new();
    let mut tail = inner;
    while let Some((prefix, rest)) = tail.split_once('-') {
        let mapped = match prefix.to_ascii_uppercase().as_str() {
            "C" => Some("Ctrl"),
            "M" | "A" => Some("Alt"),
            "S" => Some("Shift"),
            "D" => Some("Super"),
            _ => None,
        };
        if let Some(m) = mapped {
            if !mods.contains(&m) {
                mods.push(m);
            }
            tail = rest;
        } else {
            break;
        }
    }
    let key = match tail.to_ascii_lowercase().as_str() {
        "cr" | "enter" | "return" => "Return",
        "esc" | "escape" => "Escape",
        "bs" | "backspace" => "Backspace",
        "space" => "Space",
        "tab" => "Tab",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "del" | "delete" => "Delete",
        "home" => "Home",
        "end" => "End",
        "pageup" => "Page_Up",
        "pagedown" => "Page_Down",
        "leader" | "localleader" => "Leader",
        _ => tail,
    };
    if mods.is_empty() {
        key.to_string()
    } else {
        format!("{}+{key}", mods.join("+"))
    }
}

fn add_editors(builder: &mut Builder, paths: &Paths) {
    let vscode = paths.config.join("Code/User/keybindings.json");
    let nvim = paths.config.join("nvim/lua/mappings.lua");
    let helix = paths.config.join("helix");
    let nvim_runtime = paths.share.join("nvim/runtime");
    let mut detected = Vec::new();
    let mut sources = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut vscode_detected = false;
    if let Ok(value) = read_jsonc(&vscode) {
        vscode_detected = true;
        detected.push("VS Code");
        sources.push(vscode.clone());
        if let Some(bindings) = value.as_array() {
            let mut vscode_entries: Vec<Entry> = Vec::new();
            for (index, binding) in bindings.iter().enumerate() {
                let Some(key) = binding.get("key").and_then(Value::as_str) else {
                    continue;
                };
                if key.trim().is_empty() {
                    continue;
                }
                let command = binding
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or("command");
                let when = binding.get("when").and_then(Value::as_str);
                let chord = Chord::from_text(key);
                if let Some(unbound) = command.strip_prefix('-') {
                    vscode_entries.retain(|existing| {
                        !(existing.action == unbound
                            && existing.chord.overlaps(&chord)
                            && (when.is_none() || existing.detail.as_deref() == when))
                    });
                    continue;
                }
                vscode_entries.push(Entry {
                    id: String::new(),
                    owner: "VS Code".into(),
                    component: "editors".into(),
                    kind: EntryKind::Action,
                    action: command.into(),
                    detail: when.map(str::to_string),
                    chord,
                    scope: when.map_or_else(
                        || Scope::App("VS Code".into()),
                        |condition| Scope::Mode(format!("VS Code when {condition}")),
                    ),
                    enabled: Enabled::Yes,
                    plugin_state: PluginState::NotPlugin,
                    shadowed: false,
                    duplicate: false,
                    provenance: Provenance::Override,
                    sources: vec![SourceRef::new(
                        &vscode,
                        format!("keybindings.json[{index}]"),
                        "VS Code keybindings JSON",
                    )],
                    uncertainty: Vec::new(),
                    conflicts: Vec::new(),
                });
            }
            for entry in vscode_entries {
                builder.add(entry);
            }
        }
    }
    if !vscode_detected && paths.share.join("code").is_dir() {
        detected.push("VS Code");
    }
    notes.push(
        "VS Code: installed build exposes no keymap export; built-in keybindings are not covered"
            .into(),
    );
    let nvim_installed = nvim.is_file() || nvim_runtime.is_dir();
    let mut nvim_user: Vec<(String, Chord)> = Vec::new();
    if nvim_installed {
        detected.push("Neovim");
        sources.push(nvim.clone());
        if nvim_runtime.is_dir() {
            sources.push(nvim_runtime.clone());
        }
    }
    if let Ok(text) = fs::read_to_string(&nvim) {
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            let Some(rest) = line.strip_prefix("map(") else {
                continue;
            };
            let Some(rest) = rest.strip_suffix(")") else {
                continue;
            };
            let parts: Vec<&str> = rest
                .split(',')
                .map(|part| part.trim().trim_matches(|ch| ch == '"' || ch == '\''))
                .collect();
            if parts.len() < 3 {
                continue;
            }
            let chord_text = vim_lhs_to_chord_text(parts[1]);
            let chord = Chord::from_text(&chord_text);
            nvim_user.push((parts[0].to_string(), chord.clone()));
            builder.add(Entry {
                id: String::new(),
                owner: "Neovim".into(),
                component: "editors".into(),
                kind: EntryKind::Action,
                action: parts[2].to_string(),
                detail: Some(format!("mode {}", parts[0])),
                chord,
                scope: Scope::Mode(format!("Neovim {}", parts[0])),
                enabled: Enabled::Yes,
                plugin_state: PluginState::NotPlugin,
                shadowed: false,
                duplicate: false,
                provenance: Provenance::Override,
                sources: vec![SourceRef::new(
                    &nvim,
                    format!("mappings.lua line {}", index + 1),
                    "Neovim Lua subset",
                )],
                uncertainty: vec![
                    "Only literal vim.keymap.set forms are parsed; Lua-computed maps are not read"
                        .into(),
                ],
                conflicts: Vec::new(),
            });
        }
    }
    if nvim_installed {
        for (lhs, chord_text, action) in NVIM_0126_DEFAULTS {
            let chord = Chord::from_text(chord_text);
            let shadowed = nvim_user
                .iter()
                .any(|(mode, user)| mode == "n" && user.overlaps(&chord));
            let mut uncertainty = vec![
                "Exported from installed Neovim 0.12.6 with --clean; built-in plugin defaults included"
                    .into(),
            ];
            if shadowed {
                uncertainty.push("Shadowed by a user normal-mode mapping".into());
            }
            builder.add(Entry {
                id: String::new(),
                owner: "Neovim".into(),
                component: "editors".into(),
                kind: EntryKind::Action,
                action: (*action).to_string(),
                detail: Some(format!("default normal-mode map {lhs}")),
                chord,
                scope: Scope::Mode("Neovim n".into()),
                enabled: Enabled::Yes,
                plugin_state: PluginState::NotPlugin,
                shadowed,
                duplicate: false,
                provenance: Provenance::BuiltinDefault,
                sources: vec![SourceRef::new(
                    &nvim_runtime,
                    format!("nvim_get_keymap('n') {lhs}"),
                    "Neovim 0.12.6 installed default export",
                )],
                uncertainty,
                conflicts: Vec::new(),
            });
        }
        notes.push(
            "Neovim: concrete --clean normal-mode defaults exported; Lua-computed and <Plug>-only maps remain uncovered"
                .into(),
        );
    }
    if helix.is_dir() {
        detected.push("Helix");
        sources.push(helix.clone());
        notes.push("Helix: no installed keymap export and no user keys parsed".into());
    }
    let state = if detected.is_empty() {
        CoverageState::Unsupported
    } else {
        CoverageState::Partial
    };
    let detail = if detected.is_empty() {
        "No supported editor config detected".into()
    } else {
        format!(
            "{} detected; user keybindings parsed; Neovim 0.12.6 defaults exported; VS Code built-in keymap and Helix defaults remain uncovered{}",
            detected.join(", "),
            if notes.is_empty() {
                String::new()
            } else {
                format!("; {}", notes.join(" | "))
            }
        )
    };
    let mut coverage = Coverage::new("editors", "Editors", state, detail);
    for source in sources {
        coverage = coverage.source(source);
    }
    builder.coverage.push(coverage);
}

fn add_launchers(builder: &mut Builder, paths: &Paths) {
    let walker = paths.config.join("walker/config.toml");
    let fuzzel = paths.config.join("fuzzel/fuzzel.ini");
    let fuzzel_defaults = paths.system.join("xdg/fuzzel/fuzzel.ini");
    let mut detected = Vec::new();
    let mut sources = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    if let Ok(text) = fs::read_to_string(&walker) {
        if let Ok(value) = text.parse::<toml::Value>() {
            detected.push("Walker");
            sources.push(walker.clone());
            if let Some(keybinds) = value.get("keybinds").and_then(toml::Value::as_table) {
                for (action, keys) in keybinds {
                    let Some(keys) = keys.as_array() else {
                        continue;
                    };
                    for key in keys.iter().filter_map(toml::Value::as_str) {
                        builder.add(Entry {
                            id: String::new(),
                            owner: "Walker".into(),
                            component: "launchers".into(),
                            kind: EntryKind::Action,
                            action: humanize(action),
                            detail: Some(format!("keybinds.{action}")),
                            chord: Chord::from_text(key),
                            scope: Scope::Mode("Walker launcher".into()),
                            enabled: Enabled::Yes,
                            plugin_state: PluginState::NotPlugin,
                            shadowed: false,
                            duplicate: false,
                            provenance: Provenance::Override,
                            sources: vec![SourceRef::new(
                                &walker,
                                format!("keybinds.{action}"),
                                "Walker TOML",
                            )],
                            uncertainty: Vec::new(),
                            conflicts: Vec::new(),
                        });
                    }
                }
            }
            notes.push(
                "Walker: no packaged default keybind catalog and the patched binary exposes no keybind export; only user keybinds are covered"
                    .into(),
            );
        } else {
            notes.push("Walker: config is not valid TOML".into());
        }
    }

    let mut user_fuzzel: Vec<(String, Vec<String>)> = Vec::new();
    if let Ok(text) = fs::read_to_string(&fuzzel) {
        let mut in_keybindings = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') && line.ends_with(']') {
                in_keybindings = line == "[key-bindings]";
                continue;
            }
            if !in_keybindings || line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((action, values)) = line.split_once('=') else {
                continue;
            };
            let keys: Vec<String> = values
                .split_whitespace()
                .filter(|key| !key.eq_ignore_ascii_case("none"))
                .map(str::to_string)
                .collect();
            if !keys.is_empty() {
                user_fuzzel.push((action.trim().to_string(), keys));
            }
        }
    }
    let fuzzel_detected = fuzzel.is_file() || fuzzel_defaults.is_file();
    let mut user_chords = Vec::new();
    if fuzzel_detected {
        detected.push("Fuzzel");
        sources.push(fuzzel.clone());
        if fuzzel_defaults.is_file() {
            sources.push(fuzzel_defaults.clone());
        }
        for (action, keys) in &user_fuzzel {
            for key in keys {
                let chord = Chord::from_text(key);
                user_chords.push(chord.clone());
                builder.add(Entry {
                    id: String::new(),
                    owner: "Fuzzel".into(),
                    component: "launchers".into(),
                    kind: EntryKind::Action,
                    action: humanize(action),
                    detail: Some(format!("key-bindings.{action}")),
                    chord,
                    scope: Scope::Mode("Fuzzel launcher".into()),
                    enabled: Enabled::Yes,
                    plugin_state: PluginState::NotPlugin,
                    shadowed: false,
                    duplicate: false,
                    provenance: Provenance::Override,
                    sources: vec![SourceRef::new(
                        &fuzzel,
                        format!("key-bindings.{action}"),
                        "Fuzzel INI",
                    )],
                    uncertainty: Vec::new(),
                    conflicts: Vec::new(),
                });
            }
        }
        if let Ok(text) = fs::read_to_string(&fuzzel_defaults) {
            let mut in_keybindings = false;
            let mut default_count = 0usize;
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('[') && line.ends_with(']') {
                    in_keybindings = line == "[key-bindings]";
                    continue;
                }
                if !in_keybindings {
                    continue;
                }
                let Some(rest) = line.strip_prefix('#') else {
                    continue;
                };
                let Some((action, values)) = rest.trim().split_once('=') else {
                    continue;
                };
                let action = action.trim();
                let scope = if action.starts_with("custom-") {
                    Scope::Mode("Fuzzel dmenu".into())
                } else {
                    Scope::Mode("Fuzzel launcher".into())
                };
                for key in values
                    .split_whitespace()
                    .filter(|key| !key.eq_ignore_ascii_case("none"))
                {
                    default_count += 1;
                    let chord = Chord::from_text(key);
                    let shadowed = user_chords.iter().any(|user| user.overlaps(&chord));
                    let mut uncertainty = vec![
                        "Pinned Fuzzel packaged default key binding; mode conditions are not encoded"
                            .into(),
                    ];
                    if shadowed {
                        uncertainty.push("Shadowed by a matching user key-bindings entry".into());
                    }
                    builder.add(Entry {
                        id: String::new(),
                        owner: "Fuzzel".into(),
                        component: "launchers".into(),
                        kind: EntryKind::Action,
                        action: humanize(action),
                        detail: Some(format!("key-bindings.{action} default")),
                        chord,
                        scope: scope.clone(),
                        enabled: Enabled::Yes,
                        plugin_state: PluginState::NotPlugin,
                        shadowed,
                        duplicate: false,
                        provenance: Provenance::BuiltinDefault,
                        sources: vec![SourceRef::new(
                            &fuzzel_defaults,
                            format!("key-bindings.{action}"),
                            "Fuzzel packaged default config",
                        )],
                        uncertainty,
                        conflicts: Vec::new(),
                    });
                }
            }
            notes.push(format!(
                "Fuzzel: {default_count} packaged default bindings parsed from {}",
                fuzzel_defaults.display()
            ));
        } else {
            notes.push(format!(
                "Fuzzel: packaged default config {} is absent; built-in defaults are not covered",
                fuzzel_defaults.display()
            ));
        }
    }
    let state = if detected.is_empty() {
        CoverageState::Unsupported
    } else {
        CoverageState::Partial
    };
    let detail = if detected.is_empty() {
        "No supported launcher config detected".into()
    } else {
        format!(
            "{} detected; user keybinds parsed; Fuzzel packaged defaults parsed; Walker built-in defaults remain uncovered{}",
            detected.join(", "),
            if notes.is_empty() {
                String::new()
            } else {
                format!("; {}", notes.join(" | "))
            }
        )
    };
    let mut coverage = Coverage::new("launchers", "Launchers", state, detail);
    for source in sources {
        coverage = coverage.source(source);
    }
    builder.coverage.push(coverage);
}

fn add_media(builder: &mut Builder, paths: &Paths) {
    let mut sources = Vec::new();
    for path in [
        paths.config.join("mpv"),
        paths.config.join("vlc"),
        paths.config.join("swappy"),
        paths.config.join("cliphist"),
    ] {
        if path.exists() {
            sources.push(path);
        }
    }
    let mut coverage = Coverage::new(
        "media",
        "Media, screenshot, clipboard",
        CoverageState::Partial,
        "Niri binds invoke Noctalia media, screenshot, OCR, dictation and clipboard actions; VLC, mpv, swappy and cliphist do not publish readable shortcut registries",
    );
    for source in sources {
        coverage = coverage.source(source);
    }
    builder.coverage.push(coverage);
}

fn add_portal(builder: &mut Builder, paths: &Paths) {
    let portal_dir = paths.data.join("xdg-desktop-portal/portals");
    let mut sources = Vec::new();
    let mut global_shortcuts = false;
    if let Ok(entries) = fs::read_dir(&portal_dir) {
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "portal")
            {
                sources.push(path.clone());
                if fs::read_to_string(&path)
                    .ok()
                    .is_some_and(|text| text.contains("GlobalShortcuts"))
                {
                    global_shortcuts = true;
                }
            }
        }
    }
    let state = if global_shortcuts {
        CoverageState::Partial
    } else {
        CoverageState::Unsupported
    };
    let detail = if global_shortcuts {
        "GlobalShortcuts backend registered; registrations are session-only and not persisted; Niri trigger binds carry activation"
    } else {
        "No GlobalShortcuts portal backend detected"
    };
    let mut coverage = Coverage::new("portal", "Global shortcut portal", state, detail);
    for source in sources {
        coverage = coverage.source(source);
    }
    builder.coverage.push(coverage);
}

fn add_remaps(builder: &mut Builder, paths: &Paths) {
    let mut found = Vec::new();
    for (name, path) in [
        ("keyd", paths.system.join("keyd")),
        ("keyd", paths.config.join("keyd")),
        ("xremap", paths.config.join("xremap")),
        ("kanata", paths.config.join("kanata")),
        ("kmonad", paths.config.join("kmonad")),
        ("interception", paths.system.join("interception")),
    ] {
        if path.exists() {
            found.push((name, path));
        }
    }
    if found.is_empty() {
        builder.coverage.push(Coverage::new(
            "remaps",
            "Remap tools",
            CoverageState::Unsupported,
            "keyd, xremap, kanata, kmonad and interception are not detected; XKB remaps are covered separately",
        ));
        return;
    }
    let mut coverage = Coverage::new(
        "remaps",
        "Remap tools",
        CoverageState::ManualImportNeeded,
        "Remap tool config detected; no parser is implemented, so its output mappings need manual import",
    );
    for (_, path) in found {
        coverage = coverage.source(path);
    }
    builder.coverage.push(coverage);
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    serde_json::from_str(&text).map_err(|error| error.to_string())
}

fn json_u32_array(value: &Value) -> Option<Vec<u32>> {
    let array = value.as_array()?;
    let mut out = Vec::new();
    for item in array {
        out.push(u32::try_from(item.as_u64()?).ok()?);
    }
    Some(out)
}

#[derive(Debug, Clone)]
struct ManifestInfo {
    path: PathBuf,
    version: String,
    api: u64,
    disabled: Option<bool>,
}

impl ManifestInfo {
    fn plugin_state(&self) -> PluginState {
        match self.disabled {
            Some(true) => PluginState::Disabled,
            Some(false) => PluginState::Enabled,
            None => PluginState::Unknown,
        }
    }
}

fn version_sort_key(path: &Path) -> (Vec<u64>, String) {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_string();
    let numeric = name
        .split('.')
        .map(|part| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u64>().unwrap_or(0)
        })
        .collect();
    (numeric, name)
}

/// Read an installed Dalamud plugin manifest. A missing or unreadable manifest
/// returns `None`; callers report `PluginState::Unknown` instead of assuming
/// the plugin is active.
fn plugin_manifest(xlcore: &Path, plugin: &str) -> Option<ManifestInfo> {
    let root = xlcore.join("installedPlugins").join(plugin);
    let mut versions: Vec<PathBuf> = fs::read_dir(&root)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    versions.sort_by_key(|path| version_sort_key(path));
    for version in versions.into_iter().rev() {
        let manifest = version.join(format!("{plugin}.json"));
        let Ok(value) = read_json(&manifest) else {
            continue;
        };
        return Some(ManifestInfo {
            path: manifest,
            version: value
                .get("AssemblyVersion")
                .and_then(Value::as_str)
                .unwrap_or("?")
                .to_string(),
            api: value
                .get("DalamudApiLevel")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            disabled: value.get("Disabled").and_then(Value::as_bool),
        });
    }
    None
}

fn walk_json(value: &Value, path: &str, visit: &mut impl FnMut(&Value, &str)) {
    visit(value, path);
    match value {
        Value::Object(object) => {
            for (key, child) in object {
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                walk_json(child, &child_path, visit);
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                walk_json(child, &format!("{path}[{index}]"), visit);
            }
        }
        _ => {}
    }
}

fn humanize(value: &str) -> String {
    let mut out = String::new();
    let mut previous_was_lower = false;
    for (index, ch) in value.chars().enumerate() {
        if index == 0 && ch.is_lowercase() {
            out.extend(ch.to_uppercase());
            previous_was_lower = true;
        } else if ch == '_' || ch == '-' {
            out.push(' ');
            previous_was_lower = false;
        } else if ch.is_uppercase() {
            if index > 0 && previous_was_lower && !out.ends_with(' ') {
                out.push(' ');
            }
            out.push(ch);
            previous_was_lower = false;
        } else {
            out.push(ch);
            previous_was_lower = ch.is_lowercase() || ch.is_numeric();
        }
    }
    out
}

#[cfg(test)]
mod tests;
