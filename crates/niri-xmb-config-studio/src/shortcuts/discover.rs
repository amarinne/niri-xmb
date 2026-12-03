//! Filesystem adapters for the desktop/compositor shortcut inventory.
//!
//! Niri is always reported. Optional desktop layers (XKB files, fcitx5,
//! Noctalia settings, portal GlobalShortcuts, and remap tools) are reported
//! only when detected on the current machine. Discovery runs lazily when
//! Keyboard is opened and on explicit reload; periodic refreshes update only
//! Niri and XKB.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::keymap::NiriKeymap;
use kdl::{KdlDocument, KdlNode};

mod fcitx;

use super::{
    Chord, Coverage, CoverageState, Enabled, Entry, EntryKind, Provenance, Scope, SourceRef,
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
    if !settings_path.exists() {
        return;
    }
    let Ok(settings) = read_json(&settings_path) else {
        builder.coverage.push(
            Coverage::new(
                "noctalia",
                "Noctalia",
                CoverageState::Unreadable,
                "Noctalia settings.json is not valid JSON",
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
    if !global_shortcuts {
        return;
    }
    let mut coverage = Coverage::new(
        "portal",
        "Global shortcut portal",
        CoverageState::Partial,
        "GlobalShortcuts backend registered; registrations are session-only and not persisted; Niri trigger binds carry activation",
    );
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
