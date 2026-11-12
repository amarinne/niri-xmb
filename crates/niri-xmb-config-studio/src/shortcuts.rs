//! Cross-component shortcut inventory for the Config Studio.
//!
//! The keyboard page used to know only Niri's `binds` block. This module keeps
//! every shortcut source the studio can read in one read-only view: Niri and
//! XKB, fcitx5, Noctalia, FFXIV plugins such as BTT and Eglo/Echoglossian,
//! terminals, browsers, editors, launchers, remap tools and the portal backend.
//!
//! Discovery is intentionally conservative. A source that cannot be read is
//! reported as unreadable, partial or manual-import-needed; it is never turned
//! into an "unbound" claim. Each entry keeps the raw chord, the normalized
//! chord used for comparison, its owner, scope, enabled state, provenance and
//! the exact source field. Context-aware conflicts are computed only between
//! active entries.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use serde_json::json;

use crate::keymap::{self, NiriKeymap};

mod discover;
pub use discover::Paths;

const INVENTORY_SCHEMA: u64 = 1;

/// Whether an entry is an action shortcut or a remap/output mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntryKind {
    Action,
    Remap,
}

impl EntryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Action => "action",
            Self::Remap => "remap",
        }
    }
}

/// Enabled state as the source reports it. `Unknown` entries stay visible but
/// never count as active conflicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Enabled {
    Yes,
    No,
    Unknown,
    Invalid,
}

impl Enabled {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Unknown => "unknown",
            Self::Invalid => "invalid",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Yes => "On",
            Self::No => "Off",
            Self::Unknown => "Unknown",
            Self::Invalid => "Invalid",
        }
    }
}

/// Whether the owning Dalamud plugin (or other plugin host) is active. This is
/// deliberately separate from an entry's configured feature toggle: a shortcut
/// can be configured `On` while its plugin manifest says `Disabled: true`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PluginState {
    /// The source is not a plugin; activation is not a separate concept.
    #[default]
    NotPlugin,
    /// The installed manifest says the plugin is active.
    Enabled,
    /// The installed manifest says `Disabled: true`; configured hotkeys do not run.
    Disabled,
    /// No matching manifest was found; activation is not inferred from config.
    Unknown,
}

impl PluginState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotPlugin => "not-plugin",
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
            Self::Unknown => "unknown",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::NotPlugin => "App",
            Self::Enabled => "Plugin on",
            Self::Disabled => "Plugin off",
            Self::Unknown => "Plugin unknown",
        }
    }
}

/// Press and release triggers are different shortcuts even with one chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TriggerKind {
    Press,
    Release,
}

impl TriggerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Press => "press",
            Self::Release => "release",
        }
    }
}

/// One step of a chord. A normal shortcut has one step; a sequence has more.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChordStep {
    pub modifiers: Vec<String>,
    pub trigger: String,
}

/// A raw chord plus the normalized steps used for comparison.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Chord {
    pub raw: String,
    pub steps: Vec<ChordStep>,
    pub kind: TriggerKind,
}

impl Chord {
    pub fn from_text(text: &str) -> Self {
        let raw = text.trim().to_string();
        let (kind, text) = if let Some(rest) = raw
            .strip_prefix("release+")
            .or_else(|| raw.strip_prefix("release "))
            .or_else(|| raw.strip_prefix("Release+"))
            .or_else(|| raw.strip_prefix("Release "))
        {
            (TriggerKind::Release, rest)
        } else {
            (TriggerKind::Press, raw.as_str())
        };
        let tokens: Vec<&str> = text.split_whitespace().collect();
        let sequence = tokens.len() > 1 && tokens.iter().all(|token| token.contains('+'));
        let steps = if sequence {
            tokens.iter().map(|token| parse_step(token, "")).collect()
        } else {
            vec![parse_step(text, "")]
        };
        Self { raw, steps, kind }
    }

    pub fn from_parts(modifiers: &[&str], trigger: &str) -> Self {
        let raw = {
            let mut parts: Vec<String> = modifiers.iter().map(|m| (*m).to_string()).collect();
            parts.push(trigger.to_string());
            parts.join("+")
        };
        Self {
            raw,
            steps: vec![ChordStep {
                modifiers: normalize_modifiers(modifiers.iter().map(|m| (*m).to_string())),
                trigger: canonical_trigger(trigger),
            }],
            kind: TriggerKind::Press,
        }
    }

    pub fn from_codes(codes: &[u32]) -> Option<Self> {
        let mut modifiers = Vec::new();
        let mut triggers: Vec<String> = Vec::new();
        for code in codes {
            match keycode_name(*code) {
                Some(KeyName::Modifier(name)) => modifiers.push(name.to_string()),
                Some(KeyName::Trigger(name)) => triggers.push(name.to_string()),
                None => triggers.push(format!("key{code}")),
            }
        }
        let trigger = triggers.first()?;
        Some(Self {
            raw: codes
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(","),
            steps: vec![ChordStep {
                modifiers: normalize_modifiers(modifiers),
                trigger: canonical_trigger(trigger),
            }],
            kind: TriggerKind::Press,
        })
    }

    /// Normalized chord used for equality and export.
    pub fn canonical_text(&self) -> String {
        self.steps
            .iter()
            .map(step_text)
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Human-facing chord: canonical ordering with friendly key names.
    pub fn display_text(&self) -> String {
        self.steps
            .iter()
            .map(|step| {
                let mut parts = step.modifiers.clone();
                parts.push(keymap::trigger_label(&step.trigger));
                parts.join("+")
            })
            .collect::<Vec<_>>()
            .join(" then ")
    }

    pub fn key_id(&self) -> Option<&'static str> {
        if self.steps.len() != 1 {
            return None;
        }
        keymap::layout_id(&self.steps[0].trigger)
    }

    /// Two active chords overlap when every step matches. `Ctrl` matches
    /// either side, `CtrlL` only the left one, and `Mod` resolves to Super for
    /// matching without changing the displayed spelling.
    pub fn overlaps(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.steps.len() == other.steps.len()
            && self
                .steps
                .iter()
                .zip(&other.steps)
                .all(|(left, right)| step_overlaps(left, right))
    }
}

fn step_text(step: &ChordStep) -> String {
    let mut parts = step.modifiers.clone();
    parts.push(step.trigger.clone());
    parts.join("+")
}

fn step_overlaps(left: &ChordStep, right: &ChordStep) -> bool {
    if left.trigger != right.trigger {
        return false;
    }
    left.modifiers.iter().all(|modifier| {
        right
            .modifiers
            .iter()
            .any(|other| modifiers_match(modifier, other))
    }) && right.modifiers.iter().all(|modifier| {
        left.modifiers
            .iter()
            .any(|other| modifiers_match(modifier, other))
    })
}

fn parse_step(token: &str, _source: &str) -> ChordStep {
    let token = token.trim();
    let (mods, trigger) = match token.rsplit_once('+') {
        Some((mods, trigger)) => (mods.to_string(), trigger),
        None => {
            // Some tools write modifier chords with spaces (`ctrl e`) instead
            // of `Ctrl+E`. Recognise that form only when every leading word is
            // a known modifier, so ordinary multi-word names stay triggers.
            let words: Vec<&str> = token.split_whitespace().collect();
            if words.len() > 1
                && modifier_rank(&normalize_modifier(words[0])) < 10
                && words[..words.len() - 1]
                    .iter()
                    .all(|word| modifier_rank(&normalize_modifier(word)) < 10)
            {
                (words[..words.len() - 1].join("+"), words[words.len() - 1])
            } else {
                (String::new(), token)
            }
        }
    };
    let modifiers: Vec<String> = mods
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    ChordStep {
        modifiers: normalize_modifiers(modifiers),
        trigger: canonical_trigger(trigger),
    }
}

fn normalize_modifiers(modifiers: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut modifiers: Vec<String> = modifiers
        .into_iter()
        .map(|modifier| normalize_modifier(&modifier))
        .collect();
    modifiers.sort_by_key(|modifier| modifier_rank(modifier));
    modifiers.dedup();
    modifiers
}

fn modifier_rank(modifier: &str) -> u8 {
    match modifier {
        "Mod" => 0,
        "Ctrl" | "CtrlL" | "CtrlR" => 1,
        "Alt" | "AltL" | "AltR" => 2,
        "Shift" | "ShiftL" | "ShiftR" => 3,
        "Super" | "SuperL" | "SuperR" => 4,
        "AltGr" => 5,
        "Mod5" => 6,
        "Mod3" => 7,
        "Hyper" => 8,
        "Meta" => 9,
        _ => 10,
    }
}

fn normalize_modifier(raw: &str) -> String {
    let cleaned = raw.trim().replace([' ', '-'], "_").to_ascii_lowercase();
    match cleaned.as_str() {
        "mod" => "Mod".into(),
        "ctrl" | "control" => "Ctrl".into(),
        "ctrl_l" | "control_l" | "lctrl" | "left_ctrl" | "left_control" => "CtrlL".into(),
        "ctrl_r" | "control_r" | "rctrl" | "right_ctrl" | "right_control" => "CtrlR".into(),
        "alt" | "mod1" => "Alt".into(),
        "alt_l" | "lalt" | "left_alt" => "AltL".into(),
        "alt_r" | "ralt" | "right_alt" => "AltR".into(),
        "shift" => "Shift".into(),
        "shift_l" | "lshift" | "left_shift" => "ShiftL".into(),
        "shift_r" | "rshift" | "right_shift" => "ShiftR".into(),
        "super" | "win" | "windows" | "cmd" | "command" | "meta" | "mod4" => "Super".into(),
        "super_l" | "win_l" | "left_super" | "left_win" => "SuperL".into(),
        "super_r" | "win_r" | "right_super" | "right_win" => "SuperR".into(),
        "altgr" | "iso_level3_shift" | "level3" | "mode_switch" => "AltGr".into(),
        "mod5" => "Mod5".into(),
        "mod3" | "iso_level5_shift" => "Mod3".into(),
        "hyper" => "Hyper".into(),
        other => other.to_string(),
    }
}

fn modifiers_match(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    let sides = |modifier: &str| match modifier {
        "Ctrl" => vec!["CtrlL", "CtrlR"],
        "Alt" => vec!["AltL", "AltR"],
        "Shift" => vec!["ShiftL", "ShiftR"],
        "Super" => vec!["Super", "SuperL", "SuperR"],
        // Niri's Mod is context-sensitive. On this setup it resolves to
        // Super; matching it that way never rewrites the displayed chord.
        "Mod" => vec!["Super", "SuperL", "SuperR"],
        _ => Vec::new(),
    };
    sides(left).contains(&right) || sides(right).contains(&left)
}

fn canonical_trigger(trigger: &str) -> String {
    let raw = trigger.trim().to_ascii_lowercase();
    match raw.as_str() {
        "esc" => "escape".into(),
        "enter" => "return".into(),
        "quote" => "apostrophe".into(),
        "page_up" | "pageup" | "prior" => "pageup".into(),
        "page_down" | "pagedown" | "next" => "pagedown".into(),
        "print_screen" | "print" | "sysrq" | "sys_req" => "print".into(),
        "scroll_lock" | "scrolllock" => "scrolllock".into(),
        "num_lock" | "numlock" => "numlock".into(),
        "delete" | "del" => "delete".into(),
        "insert" | "ins" => "insert".into(),
        "break" | "pause" => "pause".into(),
        "application" | "menu" => "menu".into(),
        "ctrl_l" => "control_l".into(),
        "ctrl_r" => "control_r".into(),
        "shift_l" => "shift_l".into(),
        "shift_r" => "shift_r".into(),
        "alt_l" => "alt_l".into(),
        "alt_r" => "alt_r".into(),
        "super_l" => "super_l".into(),
        "super_r" => "super_r".into(),
        other => other.to_string(),
    }
}

enum KeyName {
    Modifier(&'static str),
    Trigger(&'static str),
}

/// .NET Forms key codes used by Dalamud plugin configs.
fn keycode_name(code: u32) -> Option<KeyName> {
    let name = match code {
        8 => KeyName::Trigger("backspace"),
        9 => KeyName::Trigger("tab"),
        13 => KeyName::Trigger("return"),
        16 => KeyName::Modifier("Shift"),
        17 => KeyName::Modifier("Ctrl"),
        18 => KeyName::Modifier("Alt"),
        19 => KeyName::Trigger("pause"),
        20 => KeyName::Trigger("caps_lock"),
        27 => KeyName::Trigger("escape"),
        32 => KeyName::Trigger("space"),
        33 => KeyName::Trigger("pageup"),
        34 => KeyName::Trigger("pagedown"),
        35 => KeyName::Trigger("end"),
        36 => KeyName::Trigger("home"),
        37 => KeyName::Trigger("left"),
        38 => KeyName::Trigger("up"),
        39 => KeyName::Trigger("right"),
        40 => KeyName::Trigger("down"),
        45 => KeyName::Trigger("insert"),
        46 => KeyName::Trigger("delete"),
        48..=57 => KeyName::Trigger(match code {
            48 => "0",
            49 => "1",
            50 => "2",
            51 => "3",
            52 => "4",
            53 => "5",
            54 => "6",
            55 => "7",
            56 => "8",
            _ => "9",
        }),
        65..=90 => KeyName::Trigger(match code {
            65 => "a",
            66 => "b",
            67 => "c",
            68 => "d",
            69 => "e",
            70 => "f",
            71 => "g",
            72 => "h",
            73 => "i",
            74 => "j",
            75 => "k",
            76 => "l",
            77 => "m",
            78 => "n",
            79 => "o",
            80 => "p",
            81 => "q",
            82 => "r",
            83 => "s",
            84 => "t",
            85 => "u",
            86 => "v",
            87 => "w",
            88 => "x",
            89 => "y",
            _ => "z",
        }),
        91 => KeyName::Modifier("Super"),
        92 => KeyName::Modifier("Super"),
        112..=123 => KeyName::Trigger(match code {
            112 => "f1",
            113 => "f2",
            114 => "f3",
            115 => "f4",
            116 => "f5",
            117 => "f6",
            118 => "f7",
            119 => "f8",
            120 => "f9",
            121 => "f10",
            122 => "f11",
            _ => "f12",
        }),
        186 => KeyName::Trigger("semicolon"),
        187 => KeyName::Trigger("equal"),
        188 => KeyName::Trigger("comma"),
        189 => KeyName::Trigger("minus"),
        190 => KeyName::Trigger("period"),
        191 => KeyName::Trigger("slash"),
        192 => KeyName::Trigger("grave"),
        219 => KeyName::Trigger("bracketleft"),
        220 => KeyName::Trigger("backslash"),
        221 => KeyName::Trigger("bracketright"),
        222 => KeyName::Trigger("apostrophe"),
        _ => return None,
    };
    Some(name)
}

/// Where a shortcut can be active.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    Global,
    App(String),
    Mode(String),
    Unknown,
}

impl Scope {
    pub fn label(&self) -> String {
        match self {
            Self::Global => "Global".into(),
            Self::App(app) => format!("App: {app}"),
            Self::Mode(mode) => format!("Mode: {mode}"),
            Self::Unknown => "Unknown".into(),
        }
    }

    pub fn category(&self) -> ScopeCategory {
        match self {
            Self::Global => ScopeCategory::Global,
            Self::App(_) => ScopeCategory::App,
            Self::Mode(_) => ScopeCategory::Mode,
            Self::Unknown => ScopeCategory::Unknown,
        }
    }

    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::App(_) => "app",
            Self::Mode(_) => "mode",
            Self::Unknown => "unknown",
        }
    }

    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Global | Self::Unknown => None,
            Self::App(name) | Self::Mode(name) => Some(name),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScopeCategory {
    Global,
    App,
    Mode,
    Unknown,
}

impl ScopeCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::App => "App",
            Self::Mode => "Mode",
            Self::Unknown => "Unknown",
        }
    }
}

/// A value read from the active config, an explicit user override, a pinned
/// built-in default catalog, or an unestablished baseline. Defaults are only
/// added from an installed-version export or a pinned documented catalog;
/// sources that do not publish them are marked partial in coverage instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Provenance {
    Configured,
    Override,
    BuiltinDefault,
    Unknown,
}

impl Provenance {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Configured => "configured",
            Self::Override => "override",
            Self::BuiltinDefault => "builtin-default",
            Self::Unknown => "unknown",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Configured => "Configured",
            Self::Override => "Override",
            Self::BuiltinDefault => "Built-in default",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRef {
    pub file: PathBuf,
    pub key: String,
    pub api: String,
}

impl SourceRef {
    pub fn new(file: impl Into<PathBuf>, key: impl Into<String>, api: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            key: key.into(),
            api: api.into(),
        }
    }

    pub fn display(&self) -> String {
        format!("{} [{}]", self.file.display(), self.key)
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub id: String,
    pub owner: String,
    pub component: String,
    pub kind: EntryKind,
    pub action: String,
    pub detail: Option<String>,
    pub chord: Chord,
    pub scope: Scope,
    /// The configured feature toggle exactly as the source reports it.
    pub enabled: Enabled,
    /// Whether the owning plugin is active, independent of the feature toggle.
    pub plugin_state: PluginState,
    pub shadowed: bool,
    pub duplicate: bool,
    pub provenance: Provenance,
    pub sources: Vec<SourceRef>,
    pub uncertainty: Vec<String>,
    pub conflicts: Vec<String>,
}

impl Entry {
    /// The feature toggle after plugin activation is applied. A disabled plugin
    /// always wins; an unknown plugin never silently becomes active.
    pub fn effective_enabled(&self) -> Enabled {
        match self.plugin_state {
            PluginState::Disabled => Enabled::No,
            PluginState::Unknown if self.enabled == Enabled::Yes => Enabled::Unknown,
            _ => self.enabled,
        }
    }

    pub fn active(&self) -> bool {
        self.effective_enabled() == Enabled::Yes && !self.shadowed && !self.duplicate
    }

    pub fn active_action(&self) -> bool {
        self.kind == EntryKind::Action && self.active()
    }

    pub fn state_label(&self) -> &'static str {
        if self.duplicate {
            "Duplicate"
        } else if self.shadowed {
            "Shadowed"
        } else if self.plugin_state == PluginState::Disabled {
            "Plugin off"
        } else if self.effective_enabled() == Enabled::Unknown && self.enabled == Enabled::Yes {
            "Plugin unknown"
        } else {
            self.enabled.label()
        }
    }

    pub fn source_label(&self) -> String {
        let Some(source) = self.sources.first() else {
            return "(none)".into();
        };
        let file = source
            .file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("source");
        if self.sources.len() > 1 {
            format!("{file} +{}", self.sources.len() - 1)
        } else {
            file.to_string()
        }
    }

    pub fn source_text(&self) -> String {
        self.sources
            .iter()
            .map(SourceRef::display)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConflictKind {
    Direct,
    Potential,
}

impl ConflictKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Potential => "potential",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Direct => "Direct",
            Self::Potential => "Potential",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Conflict {
    pub id: String,
    pub chord: String,
    pub kind: ConflictKind,
    pub entry_ids: Vec<String>,
    pub explanation: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CoverageState {
    Complete,
    Partial,
    Unsupported,
    ManualImportNeeded,
    Unreadable,
}

impl CoverageState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Complete => "Complete",
            Self::Partial => "Partial",
            Self::Unsupported => "Unsupported",
            Self::ManualImportNeeded => "Manual Import",
            Self::Unreadable => "Unreadable",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::Unsupported => "unsupported",
            Self::ManualImportNeeded => "manual-import-needed",
            Self::Unreadable => "unreadable",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Coverage {
    pub id: String,
    pub owner: String,
    pub state: CoverageState,
    pub detail: String,
    pub sources: Vec<PathBuf>,
    pub evidence: Vec<String>,
    pub entries: usize,
}

impl Coverage {
    pub fn new(
        id: impl Into<String>,
        owner: impl Into<String>,
        state: CoverageState,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            owner: owner.into(),
            state,
            detail: detail.into(),
            sources: Vec::new(),
            evidence: Vec::new(),
            entries: 0,
        }
    }

    pub fn source(mut self, path: impl Into<PathBuf>) -> Self {
        self.sources.push(path.into());
        self
    }

    pub fn evidence(mut self, text: impl Into<String>) -> Self {
        self.evidence.push(text.into());
        self
    }
}

#[derive(Debug, Default, Clone)]
pub struct Inventory {
    pub entries: Vec<Entry>,
    pub conflicts: Vec<Conflict>,
    pub coverage: Vec<Coverage>,
}

impl Inventory {
    pub fn load_default() -> Self {
        let keymap = NiriKeymap::load_default();
        Self::build(keymap, Paths::from_env())
    }

    pub fn build(keymap: NiriKeymap, paths: Paths) -> Self {
        let (entries, coverage) = discover::load(&keymap, &paths);
        let mut inventory = Self {
            entries,
            conflicts: Vec::new(),
            coverage,
        };
        inventory.finish();
        inventory
    }

    /// Deterministic inventory for tests and harnesses: Niri and XKB only.
    #[cfg(test)]
    pub fn niri_only(keymap: &NiriKeymap) -> Self {
        let (entries, coverage) = discover::niri_and_xkb(keymap, &Paths::from_home("/"));
        let mut inventory = Self {
            entries,
            conflicts: Vec::new(),
            coverage,
        };
        inventory.finish();
        inventory
    }

    /// Refresh only the Niri and XKB slices, keeping the cached discovery for
    /// every other component. Called by the page's periodic Niri reload so a
    /// running studio never rescans the whole system per frame.
    pub fn replace_niri(&mut self, keymap: &NiriKeymap, paths: &Paths) {
        self.entries
            .retain(|entry| entry.component != "niri" && entry.component != "xkb");
        self.coverage
            .retain(|coverage| coverage.id != "niri" && coverage.id != "xkb");
        let (entries, coverage) = discover::niri_and_xkb(keymap, paths);
        self.entries.extend(entries);
        self.coverage.extend(coverage);
        self.finish();
    }

    fn finish(&mut self) {
        for coverage in &mut self.coverage {
            coverage.entries = self
                .entries
                .iter()
                .filter(|entry| entry.component == coverage.id)
                .count();
        }
        self.coverage
            .sort_by_key(|coverage| coverage_rank(&coverage.id));
        self.recompute_conflicts();
    }

    fn recompute_conflicts(&mut self) {
        for entry in &mut self.entries {
            entry.conflicts.clear();
        }
        let active: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.active_action())
            .map(|(index, _)| index)
            .collect();
        let mut parent: Vec<usize> = (0..active.len()).collect();
        let mut direct: Vec<bool> = vec![false; active.len()];
        for left in 0..active.len() {
            for right in left + 1..active.len() {
                let left_entry = &self.entries[active[left]];
                let right_entry = &self.entries[active[right]];
                if !left_entry.chord.overlaps(&right_entry.chord) {
                    continue;
                }
                let Some(kind) = scope_conflict(&left_entry.scope, &right_entry.scope) else {
                    continue;
                };
                union(&mut parent, left, right);
                if kind == ConflictKind::Direct {
                    let root = find(&mut parent, left);
                    direct[root] = true;
                }
            }
        }
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for index in 0..active.len() {
            let root = find(&mut parent, index);
            groups.entry(root).or_default().push(index);
        }
        let mut conflicts = Vec::new();
        for members in groups.into_values() {
            if members.len() < 2 {
                continue;
            }
            let direct_group = members.iter().any(|index| direct[*index]);
            let kind = if direct_group {
                ConflictKind::Direct
            } else {
                ConflictKind::Potential
            };
            let mut entry_indices: Vec<usize> =
                members.iter().map(|index| active[*index]).collect();
            entry_indices
                .sort_by(|left, right| self.entries[*left].id.cmp(&self.entries[*right].id));
            let entry_ids: Vec<String> = entry_indices
                .iter()
                .map(|index| self.entries[*index].id.clone())
                .collect();
            let chord = self.entries[entry_indices[0]].chord.canonical_text();
            let scopes: Vec<String> = entry_indices
                .iter()
                .map(|index| {
                    let entry = &self.entries[*index];
                    format!("{} ({})", entry.scope.label(), entry.owner)
                })
                .collect();
            let explanation = if kind == ConflictKind::Direct {
                format!(
                    "{chord}: direct overlap inside a shared scope ({}). Delivery precedence is not inferred",
                    scopes.join(", ")
                )
            } else {
                format!(
                    "{chord}: scopes can be active together ({}). Actual delivery depends on focus and the owning component",
                    scopes.join(", ")
                )
            };
            conflicts.push(Conflict {
                id: String::new(),
                chord,
                kind,
                entry_ids,
                explanation,
            });
        }
        conflicts.sort_by(|left, right| {
            left.chord
                .cmp(&right.chord)
                .then_with(|| left.entry_ids.cmp(&right.entry_ids))
        });
        for (index, conflict) in conflicts.iter_mut().enumerate() {
            conflict.id = format!("conflict-{:03}", index + 1);
            for entry_id in &conflict.entry_ids {
                if let Some(entry) = self.entries.iter_mut().find(|entry| &entry.id == entry_id) {
                    entry.conflicts.push(conflict.id.clone());
                }
            }
        }
        self.conflicts = conflicts;
    }

    pub fn active_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.active_action())
            .count()
    }

    pub fn disabled_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.effective_enabled() == Enabled::No)
            .count()
    }

    pub fn owners(&self) -> Vec<String> {
        let owners: BTreeSet<&str> = self
            .entries
            .iter()
            .map(|entry| entry.owner.as_str())
            .collect();
        owners.into_iter().map(str::to_string).collect()
    }

    pub fn coverage_for(&self, component: &str) -> Option<&Coverage> {
        self.coverage
            .iter()
            .find(|coverage| coverage.id == component)
    }

    pub fn conflict_text(&self, entry: &Entry) -> String {
        entry
            .conflicts
            .iter()
            .filter_map(|id| self.conflicts.iter().find(|conflict| &conflict.id == id))
            .map(|conflict| format!("{}: {}", conflict.kind.label(), conflict.explanation))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn filtered<'a>(&'a self, filter: &InventoryFilter<'_>) -> Vec<&'a Entry> {
        let query = filter.query.trim().to_ascii_lowercase();
        let mut entries: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|entry| filter.owner.is_none_or(|owner| entry.owner == owner))
            .filter(|entry| {
                filter
                    .context
                    .is_none_or(|context| entry.scope.category() == context)
            })
            .filter(|entry| !filter.conflicts_only || !entry.conflicts.is_empty())
            .filter(|entry| query.is_empty() || entry_matches(entry, &query))
            .collect();
        entries.sort_by(|left, right| {
            let left_rank = (
                left.conflicts.is_empty(),
                !left.active(),
                &left.owner,
                &left.chord.raw,
            );
            let right_rank = (
                right.conflicts.is_empty(),
                !right.active(),
                &right.owner,
                &right.chord.raw,
            );
            left_rank.cmp(&right_rank)
        });
        entries
    }

    /// Summary for one selected view. A filtered export must not claim that
    /// unrelated conflicts or sources belong to the rows it returned.
    fn summary_json_for(&self, selected: &[&Entry]) -> serde_json::Value {
        let selected_ids: BTreeSet<&str> = selected.iter().map(|entry| entry.id.as_str()).collect();
        let conflicts = self
            .conflicts
            .iter()
            .filter(|conflict| {
                conflict
                    .entry_ids
                    .iter()
                    .any(|id| selected_ids.contains(id.as_str()))
            })
            .count();
        let coverage = self.coverage_for_selection(selected);
        json!({
            "entries": selected.len(),
            "active": selected.iter().filter(|entry| entry.active_action()).count(),
            "disabled": selected
                .iter()
                .filter(|entry| entry.effective_enabled() == Enabled::No)
                .count(),
            "invalid": selected
                .iter()
                .filter(|entry| entry.duplicate || entry.shadowed)
                .count(),
            "remaps": selected
                .iter()
                .filter(|entry| entry.kind == EntryKind::Remap)
                .count(),
            "conflicts": conflicts,
            "sources": coverage.len(),
        })
    }

    /// Coverage rows that describe the selected view. The unfiltered view
    /// keeps every row, including zero-entry unsupported/absent sources.
    fn coverage_for_selection<'a>(&'a self, selected: &[&Entry]) -> Vec<&'a Coverage> {
        let filtered = selected.len() != self.entries.len();
        self.coverage
            .iter()
            .filter(|coverage| {
                !filtered || selected.iter().any(|entry| entry.component == coverage.id)
            })
            .collect()
    }

    pub fn export_json_for(&self, selected: &[&Entry]) -> String {
        let entries: Vec<serde_json::Value> =
            selected.iter().map(|entry| entry_json(entry)).collect();
        let selected_ids: BTreeSet<&str> = selected.iter().map(|entry| entry.id.as_str()).collect();
        let conflicts: Vec<serde_json::Value> = self
            .conflicts
            .iter()
            .filter(|conflict| {
                conflict
                    .entry_ids
                    .iter()
                    .any(|id| selected_ids.contains(id.as_str()))
            })
            .map(|conflict| {
                json!({
                    "id": conflict.id,
                    "chord": conflict.chord,
                    "kind": conflict.kind.as_str(),
                    "entries": conflict.entry_ids,
                    "explanation": conflict.explanation,
                })
            })
            .collect();
        let coverage: Vec<serde_json::Value> = self
            .coverage_for_selection(selected)
            .into_iter()
            .map(|coverage| {
                json!({
                    "id": coverage.id,
                    "owner": coverage.owner,
                    "state": coverage.state.as_str(),
                    "detail": coverage.detail,
                    "files": coverage.sources.iter().map(|path| path.display().to_string()).collect::<Vec<_>>(),
                    "evidence": coverage.evidence,
                    "entries": coverage.entries,
                })
            })
            .collect();
        let document = json!({
            "tool": "niri-xmb-config-studio",
            "schema": INVENTORY_SCHEMA,
            "summary": self.summary_json_for(selected),
            "entries": entries,
            "conflicts": conflicts,
            "coverage": coverage,
        });
        serde_json::to_string_pretty(&document).expect("inventory serializes") + "\n"
    }

    pub fn export_tsv_for(&self, selected: &[&Entry]) -> String {
        let mut out = String::from(
            "chord\traw_chord\towner\taction\tcontext\tenabled\tplugin_state\teffective_enabled\tactive\tkind\tprovenance\tconflicts\tsources\tcoverage\n",
        );
        for entry in selected {
            let coverage = self
                .coverage
                .iter()
                .find(|coverage| coverage.id == entry.component)
                .map(|coverage| format!("{}: {}", coverage.state.as_str(), coverage.detail))
                .unwrap_or_else(|| "unreported".into());
            let row = [
                entry.chord.display_text(),
                entry.chord.raw.clone(),
                entry.owner.clone(),
                entry.action.clone(),
                entry.scope.label(),
                entry.state_label().to_string(),
                entry.plugin_state.as_str().to_string(),
                entry.effective_enabled().as_str().to_string(),
                entry.active().to_string(),
                entry.kind.as_str().to_string(),
                entry.provenance.label().to_string(),
                entry.conflicts.join(","),
                entry
                    .sources
                    .iter()
                    .map(SourceRef::display)
                    .collect::<Vec<_>>()
                    .join(" | "),
                coverage,
            ];
            out.push_str(&row.map(|field| tsv_field(&field)).join("\t"));
            out.push('\n');
        }
        out
    }

    pub fn human_list(&self, entries: &[&Entry]) -> String {
        let mut out = String::new();
        writeln!(
            out,
            "{:<30} {:<12} {:<28} {:<10} Context",
            "Chord", "Owner", "Action", "State"
        )
        .expect("string");
        for entry in entries {
            let action = truncate(&entry.action, 28);
            writeln!(
                out,
                "{:<30} {:<12} {:<28} {:<10} {}",
                truncate(&entry.chord.display_text(), 30),
                truncate(&entry.owner, 12),
                action,
                entry.state_label(),
                entry.scope.label()
            )
            .expect("string");
        }
        let summary = self.summary_json_for(entries);
        writeln!(
            out,
            "\n{} entries, {} active, {} disabled, {} conflicts, {} sources",
            summary["entries"],
            summary["active"],
            summary["disabled"],
            summary["conflicts"],
            summary["sources"]
        )
        .expect("string");
        out
    }

    pub fn coverage_lines(&self) -> String {
        let mut out = String::new();
        for coverage in &self.coverage {
            writeln!(
                out,
                "{:<14} {:<18} {:>4}  {}",
                coverage.owner,
                coverage.state.label(),
                coverage.entries,
                coverage.detail
            )
            .expect("string");
        }
        out
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct InventoryFilter<'a> {
    pub query: &'a str,
    pub owner: Option<&'a str>,
    pub context: Option<ScopeCategory>,
    pub conflicts_only: bool,
}

fn entry_matches(entry: &Entry, query: &str) -> bool {
    entry
        .chord
        .display_text()
        .to_ascii_lowercase()
        .contains(query)
        || entry.chord.raw.to_ascii_lowercase().contains(query)
        || entry
            .chord
            .canonical_text()
            .to_ascii_lowercase()
            .contains(query)
        || entry.action.to_ascii_lowercase().contains(query)
        || entry.owner.to_ascii_lowercase().contains(query)
        || entry.scope.label().to_ascii_lowercase().contains(query)
        || entry
            .sources
            .iter()
            .any(|source| source.display().to_ascii_lowercase().contains(query))
        || entry
            .detail
            .as_deref()
            .is_some_and(|detail| detail.to_ascii_lowercase().contains(query))
        || entry
            .uncertainty
            .iter()
            .any(|note| note.to_ascii_lowercase().contains(query))
}

fn entry_json(entry: &Entry) -> serde_json::Value {
    json!({
        "id": entry.id,
        "owner": entry.owner,
        "component": entry.component,
        "kind": entry.kind.as_str(),
        "action": entry.action,
        "detail": entry.detail,
        "raw_chord": entry.chord.raw,
        "canonical_chord": entry.chord.canonical_text(),
        "display_chord": entry.chord.display_text(),
        "trigger_kind": entry.chord.kind.as_str(),
        "steps": entry.chord.steps.iter().map(|step| json!({
            "modifiers": step.modifiers,
            "trigger": step.trigger,
        })).collect::<Vec<_>>(),
        "key": entry.chord.key_id(),
        "scope": {"kind": entry.scope.kind_str(), "name": entry.scope.name()},
        "context": entry.scope.label(),
        "enabled": entry.enabled.as_str(),
        "plugin_state": entry.plugin_state.as_str(),
        "effective_enabled": entry.effective_enabled().as_str(),
        "active": entry.active(),
        "shadowed": entry.shadowed,
        "duplicate": entry.duplicate,
        "provenance": entry.provenance.as_str(),
        "sources": entry.sources.iter().map(|source| json!({
            "file": source.file.display().to_string(),
            "key": source.key,
            "api": source.api,
        })).collect::<Vec<_>>(),
        "uncertainty": entry.uncertainty,
        "conflicts": entry.conflicts,
    })
}

/// Only a global grab can take a key from another scope. App and mode binds
/// live in their own windows, so two different scoped binds never collide,
/// and an unknown-scope bind can only matter against a global one.
fn scope_conflict(left: &Scope, right: &Scope) -> Option<ConflictKind> {
    match (left, right) {
        (Scope::Global, Scope::Global) => Some(ConflictKind::Direct),
        (Scope::App(left), Scope::App(right)) | (Scope::Mode(left), Scope::Mode(right))
            if left == right =>
        {
            Some(ConflictKind::Direct)
        }
        (Scope::Global, _) | (_, Scope::Global) => Some(ConflictKind::Potential),
        _ => None,
    }
}

fn find(parent: &mut [usize], index: usize) -> usize {
    if parent[index] != index {
        parent[index] = find(parent, parent[index]);
    }
    parent[index]
}

fn union(parent: &mut [usize], left: usize, right: usize) {
    let left = find(parent, left);
    let right = find(parent, right);
    if left != right {
        parent[right] = left;
    }
}

fn coverage_rank(id: &str) -> u8 {
    match id {
        "niri" => 0,
        "xkb" => 1,
        "fcitx5" => 2,
        "noctalia" => 3,
        "btt" => 4,
        "eglo" => 5,
        "dalamud" => 6,
        "ffxiv" => 7,
        "terminals" => 8,
        "browsers" => 9,
        "editors" => 10,
        "launchers" => 11,
        "media" => 12,
        "portal" => 13,
        "remaps" => 14,
        // fcitx5 engine/addon sub-surfaces are detailed under the main row.
        id if id.starts_with("fcitx5-") => 15,
        _ => 16,
    }
}

fn tsv_field(text: &str) -> String {
    text.replace(['\t', '\n'], " ")
}

fn truncate(text: &str, width: usize) -> String {
    let mut out: String = text.chars().take(width).collect();
    if text.chars().count() > width {
        out.push('~');
    }
    out
}

#[cfg(test)]
mod tests;
