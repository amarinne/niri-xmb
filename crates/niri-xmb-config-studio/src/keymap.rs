//! Read-only Niri keybind map for the Config Studio dock.
//!
//! Niri keybinds live in the compositor's KDL config, not in niri-xmb's TOML,
//! so the dock reads them directly. Parsing follows Niri's own rules: includes
//! resolve relative to the including file, and a later bind replaces an
//! earlier one with the same key. Two identical keys in one `binds` block are
//! an error that stops Niri from loading the config, so they are flagged.
//!
//! The keyboard geometry is a full-size ANSI layout modeled on NiriMod's
//! keyboard visualizer (MIT). The bind parser and merge rules are derived from
//! Niri's own `niri-config` implementation (GPL-3.0, same as this crate).

use std::collections::HashMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::expand_home;
use kdl::{KdlDocument, KdlEntry, KdlNode, KdlValue};

pub const CONFIG_PATH: &str = "~/.config/niri/config.kdl";
const MAX_INCLUDE_DEPTH: usize = 16;

/// Resolve the Niri config path following XDG precedence:
/// 1. `NIRI_CONFIG` when set and non-empty
/// 2. `$XDG_CONFIG_HOME/niri/config.kdl` when `XDG_CONFIG_HOME` is non-empty and absolute
/// 3. `$HOME/.config/niri/config.kdl` (falling back to `expand_home(CONFIG_PATH)`)
pub fn resolve_niri_config_path() -> PathBuf {
    resolve_niri_config_path_with(|name| env::var_os(name))
}

fn resolve_niri_config_path_with(env_var: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(path) = env_var("NIRI_CONFIG")
        && !path.is_empty()
    {
        return PathBuf::from(path);
    }
    if let Some(xdg) = env_var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        let xdg_path = PathBuf::from(xdg);
        if xdg_path.is_absolute() {
            return xdg_path.join("niri").join("config.kdl");
        }
    }
    if let Some(home) = env_var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join(".config")
            .join("niri")
            .join("config.kdl");
    }
    expand_home(CONFIG_PATH)
}

/// One bind row from the Niri config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NiriBind {
    /// Raw hotkey node name, e.g. `Mod+Shift+Q`.
    pub hotkey: String,
    /// Canonical modifier names: `Mod`, `Ctrl`, `Shift`, `Alt`, `Super`, ...
    pub modifiers: Vec<String>,
    /// Lowercased trigger name, e.g. `q`, `left`, `xf86audiomute`.
    pub trigger: String,
    /// Layout key id when the trigger exists on the drawn keyboard.
    pub key_id: Option<&'static str>,
    pub action: String,
    pub args: Vec<String>,
    pub title: Option<String>,
    /// Path of the file that defined this bind.
    pub file: PathBuf,
    /// A later bind replaced this one. Niri keeps only the later definition.
    pub shadowed: bool,
    /// The same key appears twice in one file; Niri refuses to start.
    pub duplicate: bool,
}

impl NiriBind {
    /// Human-readable action, with arguments for `spawn` and friends.
    pub fn action_text(&self) -> String {
        if self.args.is_empty() {
            self.action.clone()
        } else {
            format!("{} {}", self.action, self.args.join(" "))
        }
    }
}

/// Everything the dock needs from the Niri config.
#[derive(Debug, Default, Clone)]
pub struct NiriKeymap {
    pub binds: Vec<NiriBind>,
    pub files: Vec<PathBuf>,
    pub errors: Vec<String>,
}

impl NiriKeymap {
    /// Load the live Niri config, falling back to XDG config and the standard path.
    pub fn load_default() -> Self {
        let path = resolve_niri_config_path();
        Self::load(&path)
    }

    pub fn load(path: &Path) -> Self {
        let mut loader = Loader::default();
        loader.load_file(path, 0);
        loader.finish()
    }

    /// Binds Niri would actually load, in source order.
    pub fn effective(&self) -> impl Iterator<Item = &NiriBind> {
        self.binds.iter().filter(|bind| !bind.shadowed)
    }

    pub fn effective_count(&self) -> usize {
        self.effective().count()
    }
}

#[derive(Default)]
struct Loader {
    binds: Vec<NiriBind>,
    files: Vec<PathBuf>,
    errors: Vec<String>,
    stack: Vec<PathBuf>,
}

impl Loader {
    fn load_file(&mut self, path: &Path, depth: usize) {
        if depth > MAX_INCLUDE_DEPTH {
            self.errors
                .push(format!("include depth limit reached at {}", path.display()));
            return;
        }
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if self.stack.iter().any(|seen| seen == &canonical) {
            self.errors
                .push(format!("recursive include of {}", path.display()));
            return;
        }
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                self.errors.push(format!("{}: {error}", path.display()));
                return;
            }
        };
        let document = match KdlDocument::parse(&text) {
            Ok(document) => document,
            Err(error) => {
                self.errors.push(format!("{}: {error}", path.display()));
                return;
            }
        };
        if !self
            .files
            .iter()
            .any(|seen| fs::canonicalize(seen).unwrap_or_else(|_| seen.clone()) == canonical)
        {
            self.files.push(path.to_path_buf());
        }
        self.stack.push(canonical);
        self.walk(&document, path, depth);
        self.stack.pop();
    }

    fn walk(&mut self, document: &KdlDocument, file: &Path, depth: usize) {
        let base = file.parent().unwrap_or_else(|| Path::new("."));
        for node in document.nodes() {
            match node.name().value() {
                "include" => self.include(node, base, depth),
                "binds" => self.collect_binds(node, file),
                _ => {}
            }
        }
    }

    fn include(&mut self, node: &KdlNode, base: &Path, depth: usize) {
        let Some(entry) = node.entries().iter().find(|entry| entry.name().is_none()) else {
            self.errors.push("include without a path".into());
            return;
        };
        let Some(path) = entry.value().as_string() else {
            self.errors.push("include path is not a string".into());
            return;
        };
        let optional = node.entries().iter().any(|entry| {
            entry.name().is_some_and(|name| name.value() == "optional")
                && entry.value().as_bool().unwrap_or(false)
        });
        let path = if path.starts_with('~') {
            expand_home(path)
        } else {
            base.join(path)
        };
        if optional && !path.exists() {
            return;
        }
        self.load_file(&path, depth + 1);
    }

    fn collect_binds(&mut self, node: &KdlNode, file: &Path) {
        let Some(children) = node.children() else {
            return;
        };
        let first = self.binds.len();
        for bind in children.nodes() {
            let hotkey = bind.name().value().to_string();
            let (modifiers, trigger) = split_hotkey(&hotkey);
            let key_id = layout_id(&trigger);
            let title = bind
                .entries()
                .iter()
                .find(|entry| {
                    entry
                        .name()
                        .is_some_and(|name| name.value() == "hotkey-overlay-title")
                })
                .and_then(property_string);
            let action_node = bind.children().and_then(|doc| doc.nodes().first());
            let action = action_node
                .map(|node| node.name().value().to_string())
                .unwrap_or_default();
            let args = action_node
                .map(|node| {
                    node.entries()
                        .iter()
                        .filter(|entry| entry.name().is_none())
                        .map(entry_text)
                        .collect()
                })
                .unwrap_or_default();
            self.binds.push(NiriBind {
                hotkey,
                modifiers,
                trigger,
                key_id,
                action,
                args,
                title,
                file: file.to_path_buf(),
                shadowed: false,
                duplicate: false,
            });
        }
        // Niri rejects a repeated key inside one `binds` block. Separate blocks
        // (and included files) merge instead, so only check this block.
        let mut counts: HashMap<(Vec<String>, String), Vec<usize>> = HashMap::new();
        for (index, bind) in self.binds.iter().enumerate().skip(first) {
            counts.entry(bind_lookup_key(bind)).or_default().push(index);
        }
        for indices in counts.values() {
            if indices.len() > 1 {
                for index in indices {
                    self.binds[*index].duplicate = true;
                }
            }
        }
    }

    fn finish(mut self) -> NiriKeymap {
        // Niri replaces an earlier bind with a later one that has the same key.
        // Walk backwards so the surviving bind is the last definition.
        let mut seen: HashMap<(Vec<String>, String), usize> = HashMap::new();
        let mut shadowed = vec![false; self.binds.len()];
        for index in (0..self.binds.len()).rev() {
            let key = bind_lookup_key(&self.binds[index]);
            if seen.insert(key, index).is_some() {
                shadowed[index] = true;
            }
        }
        for (bind, shadowed) in self.binds.iter_mut().zip(shadowed) {
            bind.shadowed = shadowed;
        }
        NiriKeymap {
            binds: self.binds,
            files: self.files,
            errors: self.errors,
        }
    }
}

/// Canonical duplicate/shadow lookup key: sorted deduplicated modifiers plus
/// canonical trigger name so reordered modifiers (`Mod+Shift+Q` vs
/// `Shift+Mod+Q`) and key aliases (`Return`/`Enter`, `Escape`/`Esc`) match.
fn bind_lookup_key(bind: &NiriBind) -> (Vec<String>, String) {
    let mut modifiers = bind.modifiers.clone();
    modifiers.sort();
    modifiers.dedup();
    (modifiers, canonical_trigger(&bind.trigger))
}

fn canonical_trigger(trigger: &str) -> String {
    match trigger.to_ascii_lowercase().as_str() {
        "enter" => "return".to_string(),
        "esc" => "escape".to_string(),
        other => other.to_string(),
    }
}

fn property_string(entry: &KdlEntry) -> Option<String> {
    match entry.value() {
        KdlValue::String(value) => Some(value.clone()),
        KdlValue::Null => None,
        other => Some(other.to_string()),
    }
}

fn entry_text(entry: &KdlEntry) -> String {
    match entry.value() {
        KdlValue::String(value) => value.clone(),
        other => other.to_string(),
    }
}

fn split_hotkey(hotkey: &str) -> (Vec<String>, String) {
    let (modifiers, trigger) = match hotkey.rsplit_once('+') {
        Some((modifiers, trigger)) => (modifiers, trigger),
        None => ("", hotkey),
    };
    let modifiers = modifiers
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(canonical_modifier)
        .collect();
    (modifiers, trigger.trim().to_ascii_lowercase())
}

fn canonical_modifier(modifier: &str) -> String {
    match modifier.to_ascii_lowercase().as_str() {
        // Niri's Mod alias is the Super (Mod4) modifier on this keymap.
        "mod" => "Super",
        "ctrl" | "control" => "Ctrl",
        "shift" => "Shift",
        "alt" => "Alt",
        "super" | "win" => "Super",
        "iso_level3_shift" | "mod5" => "Mod5",
        "iso_level5_shift" | "mod3" => "Mod3",
        other => other,
    }
    .to_string()
}

/// Resolve a keysym to the key cap that draws it, when there is one.
pub fn layout_id(trigger: &str) -> Option<&'static str> {
    let trigger = trigger.to_ascii_lowercase();
    let trigger = trigger.as_str();
    let id = match trigger {
        "return" | "enter" => "return",
        // The numeric keypad has its own Enter, so a bind lights that cap.
        "kp_enter" => "kpenter",
        "escape" | "esc" => "escape",
        "backspace" => "backspace",
        "tab" => "tab",
        "space" => "space",
        "bracketleft" => "bracketleft",
        "bracketright" => "bracketright",
        "minus" => "minus",
        "equal" => "equal",
        "period" => "period",
        "comma" => "comma",
        "slash" => "slash",
        "backslash" => "backslash",
        "semicolon" => "semicolon",
        "apostrophe" | "quote" => "quote",
        "grave" => "grave",
        "up" => "up",
        "down" => "down",
        "left" => "left",
        "right" => "right",
        "home" => "home",
        "end" => "end",
        "page_up" | "pageup" | "prior" => "pageup",
        "page_down" | "pagedown" | "next" => "pagedown",
        "print" | "print_screen" | "sysrq" | "sys_req" => "print",
        "scroll_lock" | "scrolllock" => "scrolllock",
        "pause" | "break" => "pause",
        "delete" | "del" => "delete",
        "insert" | "ins" => "insert",
        "num_lock" | "numlock" => "numlock",
        // Numpad keysyms. The KP_* aliases are the same physical keys with
        // Num Lock off, so they light the numpad cap that owns that keycode.
        "kp_0" | "kp_insert" | "kp_space" => "kp0",
        "kp_1" | "kp_end" => "kp1",
        "kp_2" | "kp_down" => "kp2",
        "kp_3" | "kp_page_down" => "kp3",
        "kp_4" | "kp_left" => "kp4",
        "kp_5" | "kp_begin" => "kp5",
        "kp_6" | "kp_right" => "kp6",
        "kp_7" | "kp_home" => "kp7",
        "kp_8" | "kp_up" => "kp8",
        "kp_9" | "kp_page_up" => "kp9",
        "kp_decimal" | "kp_delete" | "kp_separator" => "kpdecimal",
        "kp_add" => "kpplus",
        "kp_subtract" => "kpminus",
        "kp_multiply" => "kpmultiply",
        "kp_divide" => "kpdivide",
        "shift_l" => "shiftleft",
        "shift_r" => "shiftright",
        "control_l" => "ctrlleft",
        "control_r" => "ctrlright",
        "alt_l" => "altleft",
        "alt_r" => "altright",
        "super_l" => "superleft",
        "super_r" => "superright",
        "menu" | "application" => "menu",
        "caps_lock" => "capslock",
        "f1" => "f1",
        "f2" => "f2",
        "f3" => "f3",
        "f4" => "f4",
        "f5" => "f5",
        "f6" => "f6",
        "f7" => "f7",
        "f8" => "f8",
        "f9" => "f9",
        "f10" => "f10",
        "f11" => "f11",
        "f12" => "f12",
        "0" => "0",
        "1" => "1",
        "2" => "2",
        "3" => "3",
        "4" => "4",
        "5" => "5",
        "6" => "6",
        "7" => "7",
        "8" => "8",
        "9" => "9",
        letter if letter.len() == 1 && letter.chars().all(|c| c.is_ascii_lowercase()) => {
            // Letters are their own layout ids.
            return ANSI_ROWS
                .iter()
                .flat_map(|row| row.iter())
                .find(|(key, _)| *key == letter)
                .map(|(key, _)| *key);
        }
        _ => return None,
    };
    Some(id)
}

/// Full-size ANSI layout: rows of `(key id, width in quarter units)`.
/// An empty id is a gap. Every row spans 90 quarter units (22.5 keys), which
/// keeps the navigation cluster and numeric keypad on their own columns.
pub const ANSI_ROWS: &[&[(&str, u8)]] = &[
    &[
        ("escape", 4),
        ("", 4),
        ("f1", 4),
        ("f2", 4),
        ("f3", 4),
        ("f4", 4),
        ("", 2),
        ("f5", 4),
        ("f6", 4),
        ("f7", 4),
        ("f8", 4),
        ("", 2),
        ("f9", 4),
        ("f10", 4),
        ("f11", 4),
        ("f12", 4),
        ("", 1),
        ("print", 4),
        ("scrolllock", 4),
        ("pause", 4),
        ("", 1),
        ("", 16),
    ],
    &[
        ("grave", 4),
        ("1", 4),
        ("2", 4),
        ("3", 4),
        ("4", 4),
        ("5", 4),
        ("6", 4),
        ("7", 4),
        ("8", 4),
        ("9", 4),
        ("0", 4),
        ("minus", 4),
        ("equal", 4),
        ("backspace", 8),
        ("", 1),
        ("insert", 4),
        ("home", 4),
        ("pageup", 4),
        ("", 1),
        ("numlock", 4),
        ("kpdivide", 4),
        ("kpmultiply", 4),
        ("kpminus", 4),
    ],
    &[
        ("tab", 6),
        ("q", 4),
        ("w", 4),
        ("e", 4),
        ("r", 4),
        ("t", 4),
        ("y", 4),
        ("u", 4),
        ("i", 4),
        ("o", 4),
        ("p", 4),
        ("bracketleft", 4),
        ("bracketright", 4),
        ("backslash", 6),
        ("", 1),
        ("delete", 4),
        ("end", 4),
        ("pagedown", 4),
        ("", 1),
        ("kp7", 4),
        ("kp8", 4),
        ("kp9", 4),
        ("kpplus", 4),
    ],
    &[
        ("capslock", 7),
        ("a", 4),
        ("s", 4),
        ("d", 4),
        ("f", 4),
        ("g", 4),
        ("h", 4),
        ("j", 4),
        ("k", 4),
        ("l", 4),
        ("semicolon", 4),
        ("quote", 4),
        ("return", 9),
        ("", 1),
        ("", 12),
        ("", 1),
        ("kp4", 4),
        ("kp5", 4),
        ("kp6", 4),
        ("", 4),
    ],
    &[
        ("shiftleft", 9),
        ("z", 4),
        ("x", 4),
        ("c", 4),
        ("v", 4),
        ("b", 4),
        ("n", 4),
        ("m", 4),
        ("comma", 4),
        ("period", 4),
        ("slash", 4),
        ("shiftright", 11),
        ("", 1),
        ("", 4),
        ("up", 4),
        ("", 4),
        ("", 1),
        ("kp1", 4),
        ("kp2", 4),
        ("kp3", 4),
        ("kpenter", 4),
    ],
    &[
        ("ctrlleft", 5),
        ("superleft", 5),
        ("altleft", 5),
        ("space", 25),
        ("altright", 5),
        ("superright", 5),
        ("menu", 5),
        ("ctrlright", 5),
        ("", 1),
        ("left", 4),
        ("down", 4),
        ("right", 4),
        ("", 1),
        ("kp0", 8),
        ("kpdecimal", 4),
        ("", 4),
    ],
];

/// Keys that span two rows: the numeric keypad `+` and `Enter`.
pub const TALL_KEYS: &[(&str, u8)] = &[("kpplus", 2), ("kpenter", 2)];

pub fn key_label(id: &str) -> String {
    let label = match id {
        "escape" => "Esc",
        "backspace" => "Bksp",
        "tab" => "Tab",
        "capslock" => "Caps",
        "return" => "Enter",
        "shiftleft" | "shiftright" => "Shift",
        "ctrlleft" | "ctrlright" => "Ctrl",
        "superleft" | "superright" => "Super",
        "altleft" | "altright" => "Alt",
        "space" => "",
        "print" => "PrtSc",
        "scrolllock" => "ScrLk",
        "pause" => "Pause",
        "insert" => "Ins",
        "home" => "Home",
        "pageup" => "PgUp",
        "delete" => "Del",
        "end" => "End",
        "pagedown" => "PgDn",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "numlock" => "Num",
        "menu" => "Menu",
        "kp0" => "0",
        "kp1" => "1",
        "kp2" => "2",
        "kp3" => "3",
        "kp4" => "4",
        "kp5" => "5",
        "kp6" => "6",
        "kp7" => "7",
        "kp8" => "8",
        "kp9" => "9",
        "kpdecimal" => ".",
        "kpdivide" => "/",
        "kpmultiply" => "*",
        "kpminus" => "-",
        "kpplus" => "+",
        "kpenter" => "Enter",
        "grave" => "`",
        "minus" => "-",
        "equal" => "=",
        "bracketleft" => "[",
        "bracketright" => "]",
        "backslash" => "\\",
        "semicolon" => ";",
        "quote" => "'",
        "comma" => ",",
        "period" => ".",
        "slash" => "/",
        "f1" | "f2" | "f3" | "f4" | "f5" | "f6" | "f7" | "f8" | "f9" | "f10" | "f11" | "f12" => {
            return id.to_ascii_uppercase();
        }
        other => other,
    };
    label.to_ascii_uppercase()
}

/// Chip label for keys that are not on the drawn keyboard.
pub fn trigger_label(trigger: &str) -> String {
    match trigger {
        "xf86audioraisevolume" => "Vol +".into(),
        "xf86audiolowervolume" => "Vol -".into(),
        "xf86audiomute" => "Mute".into(),
        "xf86audiomicmute" => "Mic Mute".into(),
        "xf86audioplay" => "Play".into(),
        "xf86audiostop" => "Stop".into(),
        "xf86audioprev" => "Prev".into(),
        "xf86audionext" => "Next".into(),
        "xf86monbrightnessup" => "Bright +".into(),
        "xf86monbrightnessdown" => "Bright -".into(),
        "mouseleft" => "Mouse Left".into(),
        "mouseright" => "Mouse Right".into(),
        "mousemiddle" => "Mouse Middle".into(),
        "wheelscrollup" => "Wheel Up".into(),
        "wheelscrolldown" => "Wheel Down".into(),
        "touchpadscrollup" => "Touchpad Up".into(),
        "touchpadscrolldown" => "Touchpad Down".into(),
        "page_up" | "pageup" | "prior" => "Page Up".into(),
        "page_down" | "pagedown" | "next" => "Page Down".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "space" => "Space".into(),
        "return" | "enter" => "Enter".into(),
        "kp_enter" => "KP Enter".into(),
        "num_lock" | "numlock" => "Num Lock".into(),
        "scroll_lock" | "scrolllock" => "Scroll Lock".into(),
        "pause" | "break" => "Pause".into(),
        "kp_add" => "KP +".into(),
        "kp_subtract" => "KP -".into(),
        "kp_multiply" => "KP *".into(),
        "kp_divide" => "KP /".into(),
        "kp_decimal" | "kp_delete" | "kp_separator" => "KP .".into(),
        "kp_insert" | "kp_space" => "KP 0".into(),
        "escape" | "esc" => "Esc".into(),
        "tab" => "Tab".into(),
        "backspace" => "Backspace".into(),
        "delete" | "del" => "Del".into(),
        "insert" | "ins" => "Ins".into(),
        "slash" => "/".into(),
        "backslash" => "\\".into(),
        "semicolon" => ";".into(),
        "apostrophe" | "quote" => "'".into(),
        "comma" => ",".into(),
        "period" => ".".into(),
        "minus" => "-".into(),
        "equal" => "=".into(),
        "bracketleft" => "[".into(),
        "bracketright" => "]".into(),
        "grave" => "`".into(),
        "up" => "Up".into(),
        "down" => "Down".into(),
        "left" => "Left".into(),
        "right" => "Right".into(),
        "print" | "print_screen" | "sysrq" | "sys_req" => "PrtSc".into(),
        "f1" | "f2" | "f3" | "f4" | "f5" | "f6" | "f7" | "f8" | "f9" | "f10" | "f11" | "f12" => {
            trigger.to_ascii_uppercase()
        }
        "shift_l" => "Shift".into(),
        "shift_r" => "Shift".into(),
        "control_l" => "Ctrl".into(),
        "control_r" => "Ctrl".into(),
        "super_l" => "Super".into(),
        "super_r" => "Super".into(),
        "alt_l" => "Alt".into(),
        "alt_r" => "Alt".into(),
        "menu" | "application" => "Menu".into(),
        "caps_lock" => "Caps".into(),
        other if other.starts_with("kp_") => other.to_ascii_uppercase().replace('_', " "),
        other if other.len() == 1 => other.to_ascii_uppercase(),
        other => other.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Fixture {
        dir: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let unique = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir =
                env::temp_dir().join(format!("niri-xmb-keymap-{}-{unique}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self { dir }
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.dir.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn parses_binds_and_actions() {
        let fixture = Fixture::new();
        let path = fixture.write(
            "config.kdl",
            r#"
binds {
    Mod+Shift+Q hotkey-overlay-title="Close" { close-window; }
    Mod+T { spawn "kitty" "-e" "htop"; }
}
"#,
        );
        let keymap = NiriKeymap::load(&path);
        assert!(keymap.errors.is_empty(), "{:?}", keymap.errors);
        assert_eq!(keymap.binds.len(), 2);
        let first = &keymap.binds[0];
        assert_eq!(first.hotkey, "Mod+Shift+Q");
        assert_eq!(first.modifiers, vec!["Super", "Shift"]);
        assert_eq!(first.trigger, "q");
        assert_eq!(first.key_id, Some("q"));
        assert_eq!(first.action, "close-window");
        assert_eq!(first.title.as_deref(), Some("Close"));
        assert_eq!(keymap.binds[1].action_text(), "spawn kitty -e htop");
    }

    #[test]
    fn follows_includes_in_order_and_marks_shadowed_binds() {
        let fixture = Fixture::new();
        fixture.write(
            "config.d/10-binds.kdl",
            r#"
binds {
    Mod+T { spawn "kitty"; }
    Mod+Y { spawn "yazi"; }
}
"#,
        );
        let path = fixture.write(
            "config.kdl",
            r#"
include "config.d/10-binds.kdl"
binds {
    Mod+T { spawn "ghostty"; }
}
include "config.d/optional.kdl" optional=true
"#,
        );
        let keymap = NiriKeymap::load(&path);
        assert!(keymap.errors.is_empty(), "{:?}", keymap.errors);
        assert_eq!(keymap.binds.len(), 3);
        assert!(keymap.binds[0].shadowed, "first Mod+T is replaced");
        assert!(!keymap.binds[1].shadowed);
        assert!(!keymap.binds[2].shadowed);
        assert_eq!(keymap.effective_count(), 2);
        let tee = keymap
            .effective()
            .find(|bind| bind.hotkey == "Mod+T")
            .unwrap();
        assert_eq!(tee.action, "spawn");
        assert_eq!(tee.args, vec!["ghostty"]);
        assert_eq!(keymap.files.len(), 2);
    }

    #[test]
    fn tilde_include_loads_from_home_instead_of_the_working_directory() {
        let home = expand_home("~");
        let name = format!(".niri-xmb-keymap-tilde-test-{}", std::process::id());
        let fixture = Fixture {
            dir: home.join(&name),
        };
        let included = fixture.write("binds.kdl", "binds { Mod+Q { close-window; }; }\n");
        let root = fixture.write("config.kdl", &format!("include \"~/{name}/binds.kdl\"\n"));
        let keymap = NiriKeymap::load(&root);
        assert!(keymap.errors.is_empty(), "{:?}", keymap.errors);
        assert_eq!(keymap.effective_count(), 1);
        assert_eq!(keymap.binds[0].file, included);
        assert_eq!(keymap.binds[0].action, "close-window");
    }

    #[test]
    fn flags_duplicate_keys_in_one_file() {
        let fixture = Fixture::new();
        let path = fixture.write(
            "config.kdl",
            r#"
binds {
    Mod+Q { close-window; }
    Mod+Q { quit; }
}
"#,
        );
        let keymap = NiriKeymap::load(&path);
        assert!(keymap.binds.iter().all(|bind| bind.duplicate));
        assert!(keymap.binds[0].shadowed);
    }

    #[test]
    fn separate_binds_blocks_replace_instead_of_conflicting() {
        let fixture = Fixture::new();
        let path = fixture.write(
            "config.kdl",
            r#"
binds {
    Mod+Q { close-window; }
}
binds {
    Mod+Q { quit; }
}
"#,
        );
        let keymap = NiriKeymap::load(&path);
        assert_eq!(keymap.binds.len(), 2);
        assert!(keymap.binds.iter().all(|bind| !bind.duplicate));
        assert!(keymap.binds[0].shadowed);
        assert!(!keymap.binds[1].shadowed);
    }

    #[test]
    fn reports_parse_errors_without_losing_the_file_list() {
        let fixture = Fixture::new();
        let path = fixture.write("config.kdl", "binds { Mod+Q { close-window; } ");
        let keymap = NiriKeymap::load(&path);
        assert!(!keymap.errors.is_empty());
        assert!(keymap.binds.is_empty());
    }

    #[test]
    fn maps_common_keysyms_to_the_ansi_layout() {
        assert_eq!(layout_id("return"), Some("return"));
        assert_eq!(layout_id("enter"), Some("return"));
        assert_eq!(layout_id("shift_l"), Some("shiftleft"));
        assert_eq!(layout_id("super_l"), Some("superleft"));
        assert_eq!(layout_id("a"), Some("a"));
        assert_eq!(layout_id("xf86audiomute"), None);
        assert_eq!(key_label("f5"), "F5");
    }

    #[derive(Debug)]
    struct LayoutSlot {
        id: &'static str,
        x0: u16,
        y0: u16,
        x1: u16,
        y1: u16,
    }

    fn layout_slots() -> Vec<LayoutSlot> {
        let mut slots = Vec::new();
        for (row_index, row) in ANSI_ROWS.iter().enumerate() {
            let mut x = 0u16;
            for (id, width) in row.iter() {
                if !id.is_empty() {
                    let rows = TALL_KEYS
                        .iter()
                        .find(|(key, _)| key == id)
                        .map_or(1u16, |(_, rows)| *rows as u16);
                    slots.push(LayoutSlot {
                        id,
                        x0: x,
                        y0: row_index as u16,
                        x1: x + *width as u16,
                        y1: row_index as u16 + rows,
                    });
                }
                x += *width as u16;
            }
            assert_eq!(x, 90, "row {row_index} spans {x} quarter units");
        }
        slots
    }

    #[test]
    fn full_size_layout_has_unique_keys_without_overlap() {
        let slots = layout_slots();
        assert_eq!(slots.len(), 104, "full-size ANSI has 104 keys");
        let mut ids = std::collections::BTreeSet::new();
        for slot in &slots {
            assert!(ids.insert(slot.id), "duplicate key id {}", slot.id);
        }
        for (index, first) in slots.iter().enumerate() {
            for second in &slots[index + 1..] {
                let overlap = first.x0 < second.x1
                    && second.x0 < first.x1
                    && first.y0 < second.y1
                    && second.y0 < first.y1;
                assert!(
                    !overlap,
                    "{} overlaps {}: {first:?} / {second:?}",
                    first.id, second.id
                );
            }
        }
    }

    #[test]
    fn maps_numpad_and_navigation_keysyms() {
        for (trigger, expected) in [
            ("KP_0", "kp0"),
            ("KP_1", "kp1"),
            ("KP_2", "kp2"),
            ("KP_3", "kp3"),
            ("KP_4", "kp4"),
            ("KP_5", "kp5"),
            ("KP_6", "kp6"),
            ("KP_7", "kp7"),
            ("KP_8", "kp8"),
            ("KP_9", "kp9"),
            ("KP_Add", "kpplus"),
            ("KP_Subtract", "kpminus"),
            ("KP_Multiply", "kpmultiply"),
            ("KP_Divide", "kpdivide"),
            ("KP_Enter", "kpenter"),
            ("KP_Decimal", "kpdecimal"),
            ("KP_Insert", "kp0"),
            ("KP_Delete", "kpdecimal"),
            ("KP_Home", "kp7"),
            ("KP_End", "kp1"),
            ("KP_Page_Up", "kp9"),
            ("KP_Page_Down", "kp3"),
            ("KP_Up", "kp8"),
            ("KP_Down", "kp2"),
            ("KP_Left", "kp4"),
            ("KP_Right", "kp6"),
            ("Num_Lock", "numlock"),
            ("Scroll_Lock", "scrolllock"),
            ("Pause", "pause"),
            ("Print", "print"),
            ("Home", "home"),
            ("End", "end"),
            ("Page_Up", "pageup"),
            ("Page_Down", "pagedown"),
        ] {
            assert_eq!(layout_id(trigger), Some(expected), "{trigger}");
        }
        let slots = layout_slots();
        for id in [
            "kp0",
            "kp1",
            "kp2",
            "kp3",
            "kp4",
            "kp5",
            "kp6",
            "kp7",
            "kp8",
            "kp9",
            "kpdecimal",
            "kpdivide",
            "kpmultiply",
            "kpminus",
            "kpplus",
            "kpenter",
            "numlock",
            "scrolllock",
            "pause",
            "print",
            "home",
            "end",
            "pageup",
            "pagedown",
        ] {
            assert!(slots.iter().any(|slot| slot.id == id), "missing {id}");
        }
        assert_eq!(key_label("kp7"), "7");
        assert_eq!(key_label("kpenter"), "ENTER");
        assert_eq!(key_label("scrolllock"), "SCRLK");
    }

    #[test]
    fn splits_modifiers_case_insensitively() {
        let (modifiers, trigger) = split_hotkey("mod+SHIFT+Left");
        assert_eq!(modifiers, vec!["Super", "Shift"]);
        assert_eq!(trigger, "left");
    }

    #[test]
    fn resolves_niri_config_path_by_xdg_precedence() {
        let env_from = |pairs: &[(&str, &str)]| {
            let map: HashMap<String, OsString> = pairs
                .iter()
                .map(|(k, v)| ((*k).to_string(), OsString::from(v)))
                .collect();
            move |key: &str| map.get(key).cloned()
        };

        // 1. Non-empty NIRI_CONFIG wins over XDG_CONFIG_HOME and HOME.
        assert_eq!(
            resolve_niri_config_path_with(env_from(&[
                ("NIRI_CONFIG", "/custom/niri.kdl"),
                ("XDG_CONFIG_HOME", "/xdg"),
                ("HOME", "/home/user"),
            ])),
            PathBuf::from("/custom/niri.kdl")
        );

        // 2. Empty NIRI_CONFIG falls through to absolute XDG_CONFIG_HOME.
        assert_eq!(
            resolve_niri_config_path_with(env_from(&[
                ("NIRI_CONFIG", ""),
                ("XDG_CONFIG_HOME", "/xdg/config"),
                ("HOME", "/home/user"),
            ])),
            PathBuf::from("/xdg/config/niri/config.kdl")
        );

        // 3. Unset NIRI_CONFIG with absolute XDG_CONFIG_HOME uses XDG_CONFIG_HOME.
        assert_eq!(
            resolve_niri_config_path_with(env_from(&[
                ("XDG_CONFIG_HOME", "/etc/xdg-custom"),
                ("HOME", "/home/user"),
            ])),
            PathBuf::from("/etc/xdg-custom/niri/config.kdl")
        );

        // 4. Relative XDG_CONFIG_HOME is ignored and falls back to $HOME/.config/niri/config.kdl.
        assert_eq!(
            resolve_niri_config_path_with(env_from(&[
                ("XDG_CONFIG_HOME", "relative/config"),
                ("HOME", "/home/user"),
            ])),
            PathBuf::from("/home/user/.config/niri/config.kdl")
        );

        // 5. Empty XDG_CONFIG_HOME falls back to $HOME/.config/niri/config.kdl.
        assert_eq!(
            resolve_niri_config_path_with(env_from(&[
                ("XDG_CONFIG_HOME", ""),
                ("HOME", "/home/user"),
            ])),
            PathBuf::from("/home/user/.config/niri/config.kdl")
        );

        // 6. Unset NIRI_CONFIG and XDG_CONFIG_HOME fall back to $HOME/.config/niri/config.kdl.
        assert_eq!(
            resolve_niri_config_path_with(env_from(&[("HOME", "/home/user")])),
            PathBuf::from("/home/user/.config/niri/config.kdl")
        );
    }

    #[test]
    fn reordered_modifiers_and_trigger_aliases_detect_duplicates_and_shadowing() {
        let dir = std::env::temp_dir().join(format!(
            "niri-xmb-keymap-dup-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.kdl");
        fs::write(
            &file,
            r#"
binds {
    Mod+Shift+Q { close-window; }
    Shift+Mod+Q { quit; }
    Mod+Return { spawn "alacritty"; }
    Mod+Enter { spawn "foot"; }
}
binds {
    Mod+Escape { toggle-overview; }
}
binds {
    Mod+Esc { show-hotkey-overlay; }
}
"#,
        )
        .unwrap();
        let keymap = NiriKeymap::load(&file);
        assert!(keymap.binds[0].duplicate && keymap.binds[1].duplicate);
        assert!(keymap.binds[0].shadowed && !keymap.binds[1].shadowed);
        assert!(keymap.binds[2].duplicate && keymap.binds[3].duplicate);
        assert!(keymap.binds[2].shadowed && !keymap.binds[3].shadowed);
        assert!(!keymap.binds[4].duplicate && keymap.binds[4].shadowed);
        assert!(!keymap.binds[5].duplicate && !keymap.binds[5].shadowed);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn relative_include_cycle_is_detected_on_canonical_path() {
        let dir = std::env::temp_dir().join(format!(
            "niri-xmb-keymap-cycle-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let sub = dir.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let a = dir.join("config.kdl");
        let b = sub.join("other.kdl");
        fs::write(
            &a,
            "include \"./sub/other.kdl\"\nbinds { Mod+Q { close-window; } }\n",
        )
        .unwrap();
        fs::write(&b, "include \"../config.kdl\"\n").unwrap();
        let keymap = NiriKeymap::load(&a);
        assert_eq!(keymap.binds.len(), 1, "cycle must not duplicate binds");
        assert!(
            keymap
                .errors
                .iter()
                .any(|e| e.contains("recursive include")),
            "expected recursive include error, got {:?}",
            keymap.errors
        );
        assert!(
            !keymap.errors.iter().any(|e| e.contains("depth limit")),
            "must catch cycle before hitting depth limit: {:?}",
            keymap.errors
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
