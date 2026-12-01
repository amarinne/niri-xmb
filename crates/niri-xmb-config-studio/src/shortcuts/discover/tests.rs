use super::*;
use crate::keymap::NiriKeymap;
use crate::shortcuts::{ConflictKind, Inventory, PluginState, Provenance, ScopeCategory};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "niri-xmb-discovery-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("fixture dir");
        Self { dir }
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        self.write_bytes(name, text.as_bytes())
    }

    fn write_bytes(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("fixture parent");
        }
        fs::write(&path, bytes).expect("fixture write");
        path
    }

    fn paths(&self) -> Paths {
        Paths::from_home(&self.dir)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn fcitx(fixture: &Fixture) {
    fixture.write(
        ".config/fcitx5/config",
        r#"
[Hotkey/TriggerKeys]
0=Super+space
1=Zenkaku_Hankaku
2=Hangul
[Hotkey/AltTriggerKeys]
0=Shift_L
[Hotkey/PrevPage]
0=Up
[Hotkey/NextPage]
0=Down
[Hotkey/PrevCandidate]
0=Shift+Tab
[Hotkey/NextCandidate]
0=Tab
[Hotkey/TogglePreedit]
0=Control+Alt+P
[Behavior/DisabledAddons]
0=clipboard
"#,
    );
    for addon in ["keyboard", "anthy", "unikey", "clipboard"] {
        fixture.write(
            &format!(".system/fcitx5/addon/{addon}.conf"),
            &format!("[Addon]\nName={addon}\nCategory=InputMethod\n"),
        );
    }
    for engine in ["unikey", "anthy"] {
        fixture.write(
            &format!(".system/fcitx5/inputmethod/{engine}.conf"),
            &format!("[InputMethod]\nName={engine}\nAddon={engine}\n"),
        );
    }
    fixture.write(
        ".config/fcitx5/conf/keyboard.conf",
        r#"
PageSize=5
Choose Modifier=Alt
EnableHintByDefault=False
[PrevCandidate]
0=Shift+Tab
[NextCandidate]
0=Tab
[Hint Trigger]
0=Control+Alt+H
[One Time Hint Trigger]
0=Control+Alt+J
"#,
    );
    fixture.write(
        ".config/fcitx5/profile",
        r#"
[Groups/0]
Name=Default
Default Layout=us
DefaultIM=anthy
[Groups/0/Items/0]
Name=keyboard-us
[Groups/0/Items/1]
Name=unikey
[Groups/0/Items/2]
Name=anthy
"#,
    );
}

fn btt(fixture: &Fixture) {
    fixture.write(
        ".xlcore/pluginConfigs/BilingualTooltips/main.json",
        r#"{
  "LookupHistoryHotkeyEnabled": false,
  "LookupHistoryHotkey": [17, 18, 72],
  "TooltipShortcutEnabled": false,
  "TooltipShortcutHotkey": [17, 88],
  "TalkDialogueOverlayShortcutEnabled": true,
  "TalkDialogueOverlayShortcutHotkey": [17, 18, 78]
}"#,
    );
    fixture.write(
        ".xlcore/installedPlugins/BilingualTooltips/1.7.6.0/BilingualTooltips.json",
        r#"{"AssemblyVersion":"1.7.6.0","DalamudApiLevel":15,"Disabled":true}"#,
    );
}

fn niri(fixture: &Fixture, binds: &str) -> NiriKeymap {
    let path = fixture.write(".config/niri/config.kdl", binds);
    NiriKeymap::load(&path)
}

fn inventory(fixture: &Fixture, keymap: NiriKeymap) -> Inventory {
    Inventory::build(keymap, fixture.paths())
}

fn find<'a>(inventory: &'a Inventory, action: &str) -> &'a Entry {
    inventory
        .entries
        .iter()
        .find(|entry| entry.action == action)
        .unwrap_or_else(|| panic!("missing action {action}"))
}

#[test]
fn ctrl_alt_h_is_fcitx_active_and_btt_disabled_without_a_false_collision() {
    let fixture = Fixture::new();
    fcitx(&fixture);
    btt(&fixture);
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);

    let hint = find(&inventory, "Toggle keyboard word hints");
    assert_eq!(hint.chord.canonical_text(), "Ctrl+Alt+h");
    assert_eq!(hint.enabled, Enabled::Yes);
    assert!(hint.active());
    assert_eq!(hint.scope.category(), ScopeCategory::Mode);

    let lookup = find(&inventory, "Toggle lookup history");
    assert_eq!(lookup.chord.canonical_text(), "Ctrl+Alt+h");
    assert_eq!(lookup.enabled, Enabled::No);
    assert_eq!(lookup.plugin_state, PluginState::Disabled);
    assert!(!lookup.active());

    let talk = find(&inventory, "Toggle talk dialogue overlay");
    assert_eq!(talk.enabled, Enabled::Yes, "feature toggle stays visible");
    assert_eq!(talk.plugin_state, PluginState::Disabled);
    assert_eq!(talk.effective_enabled(), Enabled::No);
    assert!(!talk.active(), "disabled plugin suppresses its feature");

    assert!(
        inventory.conflicts.is_empty(),
        "a disabled BTT shortcut must not count as an active collision: {:?}",
        inventory.conflicts
    );
    assert_eq!(
        inventory
            .coverage
            .iter()
            .find(|coverage| coverage.id == "fcitx5")
            .expect("fcitx coverage")
            .state,
        CoverageState::Partial
    );
    assert_eq!(
        inventory
            .coverage
            .iter()
            .find(|coverage| coverage.id == "btt")
            .expect("btt coverage")
            .state,
        CoverageState::Partial
    );
    assert!(
        inventory
            .coverage
            .iter()
            .find(|coverage| coverage.id == "btt")
            .expect("btt coverage")
            .detail
            .contains("1.7.6.0")
    );
}

#[test]
fn active_niri_ctrl_alt_h_is_a_potential_overlap_with_fcitx_not_disabled_btt() {
    let fixture = Fixture::new();
    fcitx(&fixture);
    btt(&fixture);
    let keymap = niri(
        &fixture,
        "binds { Ctrl+Alt+H { screenshot; }; Mod+Q { close-window; }; }\n",
    );
    let inventory = inventory(&fixture, keymap);
    let conflict = inventory
        .conflicts
        .iter()
        .find(|conflict| conflict.chord == "Ctrl+Alt+h")
        .expect("CtrlAltH conflict");
    assert_eq!(conflict.kind, ConflictKind::Potential);
    assert_eq!(conflict.entry_ids.len(), 2);
    let ids: Vec<&str> = conflict.entry_ids.iter().map(String::as_str).collect();
    assert!(ids.iter().any(|id| id.starts_with("niri:")));
    assert!(ids.iter().any(|id| id.starts_with("fcitx5:")));
    assert!(!ids.iter().any(|id| id.starts_with("btt:")));
}

#[test]
fn fcitx_keeps_global_candidate_and_preedit_contexts_distinct() {
    let fixture = Fixture::new();
    fcitx(&fixture);
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let switch = find(&inventory, "Switch input method");
    assert_eq!(switch.chord.canonical_text(), "Super+space");
    assert_eq!(switch.scope.label(), "Global");
    let alternate = find(&inventory, "Switch input method (alternate)");
    assert_eq!(alternate.chord.canonical_text(), "shift_l");
    let preedit = find(&inventory, "Toggle preedit");
    assert_eq!(preedit.scope.label(), "Mode: fcitx preedit");
    let candidate = find(&inventory, "Previous candidate");
    assert_eq!(candidate.scope.label(), "Mode: fcitx candidate list");
    assert_eq!(
        candidate.sources.len(),
        2,
        "config and keyboard addon merged"
    );
    let coverage = inventory
        .coverage
        .iter()
        .find(|coverage| coverage.id == "fcitx5")
        .expect("fcitx coverage");
    assert!(
        coverage
            .evidence
            .iter()
            .any(|line| line.contains("PageSize=5"))
    );
    assert!(coverage.evidence.iter().any(|line| line.contains("anthy")));
}

#[test]
fn noctalia_session_and_dialog_keys_stay_mode_scoped() {
    let fixture = Fixture::new();
    fixture.write(
        ".config/noctalia/settings.json",
        r#"{
  "settingsVersion": 59,
  "sessionMenu": {
    "powerOptions": [
      {"action": "lock", "keybind": "1", "enabled": true},
      {"action": "suspend", "keybind": "2", "enabled": false}
    ]
  },
  "general": {
    "keybinds": {
      "keyDown": ["Down"],
      "keyEnter": ["Return", "Enter"]
    }
  }
}"#,
    );
    fixture.write(
        ".config/noctalia/plugins.json",
        r#"{"states":{"catwalk":{"enabled":true},"off":{"enabled":false}}}"#,
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let lock = find(&inventory, "Session menu: Lock");
    assert_eq!(lock.scope.label(), "Mode: Noctalia session menu");
    assert_eq!(lock.enabled, Enabled::Yes);
    let suspend = find(&inventory, "Session menu: Suspend");
    assert_eq!(suspend.enabled, Enabled::No);
    let confirm = find(&inventory, "Dialog: Confirm");
    assert_eq!(confirm.sources.len(), 2, "Return and Enter merge");
    assert!(
        inventory
            .coverage
            .iter()
            .find(|coverage| coverage.id == "noctalia")
            .expect("noctalia coverage")
            .detail
            .contains("settingsVersion 59")
    );
}

#[test]
fn chrome_extension_command_is_an_app_scoped_entry() {
    let fixture = Fixture::new();
    fixture.write(
        ".config/google-chrome/Default/Preferences",
        r#"{
  "extensions": {
    "commands": {
      "linux:Ctrl+Shift+Period": {
        "command_name": "_execute_action",
        "extension": "abcdef",
        "global": false
      }
    },
    "settings": {
      "abcdef": {"manifest": {"name": "ChatGPT"}}
    }
  }
}"#,
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let entry = find(&inventory, "ChatGPT: _execute_action");
    assert_eq!(entry.chord.canonical_text(), "Ctrl+Shift+period");
    assert_eq!(entry.scope.label(), "App: Google Chrome");
    assert!(entry.sources[0].key.contains("extensions.commands"));
}

#[test]
fn disabled_plugin_suppresses_enabled_feature_collision() {
    let fixture = Fixture::new();
    fcitx(&fixture);
    fixture.write(
        ".xlcore/pluginConfigs/BilingualTooltips/main.json",
        r#"{
  "LookupHistoryHotkeyEnabled": false,
  "LookupHistoryHotkey": [17, 18, 72],
  "TooltipShortcutEnabled": false,
  "TooltipShortcutHotkey": [17, 88],
  "TalkDialogueOverlayShortcutEnabled": true,
  "TalkDialogueOverlayShortcutHotkey": [17, 18, 72]
}"#,
    );
    fixture.write(
        ".xlcore/installedPlugins/BilingualTooltips/1.7.6.0/BilingualTooltips.json",
        r#"{"AssemblyVersion":"1.7.6.0","DalamudApiLevel":15,"Disabled":true}"#,
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let talk = find(&inventory, "Toggle talk dialogue overlay");
    assert_eq!(talk.chord.canonical_text(), "Ctrl+Alt+h");
    assert_eq!(talk.enabled, Enabled::Yes);
    assert_eq!(talk.plugin_state, PluginState::Disabled);
    assert_eq!(talk.effective_enabled(), Enabled::No);
    assert!(!talk.active());
    assert!(
        inventory.conflicts.is_empty(),
        "disabled plugin must suppress an enabled feature collision: {:?}",
        inventory.conflicts
    );
}

#[test]
fn missing_manifest_marks_plugin_unknown_without_inventing_activation() {
    let fixture = Fixture::new();
    fcitx(&fixture);
    fixture.write(
        ".xlcore/pluginConfigs/BilingualTooltips/main.json",
        r#"{
  "LookupHistoryHotkeyEnabled": false,
  "LookupHistoryHotkey": [17, 18, 72],
  "TooltipShortcutEnabled": false,
  "TooltipShortcutHotkey": [17, 88],
  "TalkDialogueOverlayShortcutEnabled": true,
  "TalkDialogueOverlayShortcutHotkey": [17, 18, 72]
}"#,
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let talk = find(&inventory, "Toggle talk dialogue overlay");
    assert_eq!(talk.plugin_state, PluginState::Unknown);
    assert_eq!(talk.effective_enabled(), Enabled::Unknown);
    assert!(!talk.active());
    assert!(inventory.conflicts.is_empty());
    let coverage = inventory
        .coverage
        .iter()
        .find(|coverage| coverage.id == "btt")
        .expect("btt coverage");
    assert_eq!(coverage.state, CoverageState::Partial);
    assert!(coverage.detail.contains("activation is Unknown"));
}

#[test]
fn fcitx_engine_and_addon_surfaces_are_individually_partial() {
    let fixture = Fixture::new();
    fcitx(&fixture);
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    for engine in ["keyboard-us", "unikey", "anthy"] {
        let row = inventory
            .coverage
            .iter()
            .find(|coverage| coverage.id == format!("fcitx5-engine-{engine}"))
            .unwrap_or_else(|| panic!("missing engine row {engine}"));
        assert_eq!(row.state, CoverageState::Partial);
        assert!(row.detail.contains("not exported"));
    }
    let addons = inventory
        .coverage
        .iter()
        .find(|coverage| coverage.id == "fcitx5-addons")
        .expect("fcitx addon row");
    assert_eq!(addons.state, CoverageState::Partial);
    assert!(addons.detail.contains("anthy"));
    assert!(addons.detail.contains("keyboard"));
    assert!(
        !addons.detail.contains("clipboard"),
        "DisabledAddons must be excluded: {}",
        addons.detail
    );
    let main = inventory
        .coverage
        .iter()
        .find(|coverage| coverage.id == "fcitx5")
        .expect("fcitx coverage");
    assert_eq!(main.state, CoverageState::Partial);
}

#[test]
fn eglo_is_config_only_partial_with_manifest_state() {
    let fixture = Fixture::new();
    fixture.write(
        ".xlcore/pluginConfigs/Echoglossian.json",
        r#"{"Version":16}"#,
    );
    fixture.write(
        ".xlcore/installedPlugins/Echoglossian/4.2601.1031.2017/Echoglossian.json",
        r#"{"AssemblyVersion":"4.2601.1031.2017","DalamudApiLevel":15,"Disabled":true}"#,
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let coverage = inventory
        .coverage
        .iter()
        .find(|coverage| coverage.id == "eglo")
        .expect("eglo coverage");
    assert_eq!(coverage.state, CoverageState::Partial);
    assert!(coverage.detail.contains("config Version 16"));
    assert!(coverage.detail.contains("config-only"));
    assert!(
        coverage
            .evidence
            .iter()
            .any(|line| line.contains("Disabled=true"))
    );
}

#[test]
fn alacritty_pinned_defaults_shadow_on_user_override() {
    let fixture = Fixture::new();
    fixture.write(
        ".config/alacritty/alacritty.toml",
        r#"
[[keyboard.bindings]]
key = "V"
mods = "Control|Shift"
action = "PasteOverride"
"#,
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let default_paste = inventory
        .entries
        .iter()
        .find(|entry| {
            entry.component == "terminals"
                && entry.provenance == Provenance::BuiltinDefault
                && entry.chord.canonical_text() == "Ctrl+Shift+v"
        })
        .expect("default CtrlShiftV");
    assert!(default_paste.shadowed);
    assert_eq!(default_paste.action, "Paste");
    let override_entry = inventory
        .entries
        .iter()
        .find(|entry| entry.action == "PasteOverride")
        .expect("user override");
    assert_eq!(override_entry.provenance, Provenance::Override);
    assert!(override_entry.active());
    let default_copy = inventory
        .entries
        .iter()
        .find(|entry| {
            entry.component == "terminals"
                && entry.provenance == Provenance::BuiltinDefault
                && entry.chord.canonical_text() == "Ctrl+Shift+c"
        })
        .expect("default CtrlShiftC");
    assert!(!default_copy.shadowed);
    assert!(default_copy.active());
}

#[test]
fn fuzzel_packaged_defaults_are_read_and_shadowed_by_user_config() {
    let fixture = Fixture::new();
    fixture.write(
        ".system/xdg/fuzzel/fuzzel.ini",
        r#"
[key-bindings]
# execute=Return
# cancel=Escape
"#,
    );
    fixture.write(
        ".config/fuzzel/fuzzel.ini",
        r#"
[key-bindings]
cancel=Escape
execute=Control+y
"#,
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let default_enter = inventory
        .entries
        .iter()
        .find(|entry| {
            entry.component == "launchers"
                && entry.provenance == Provenance::BuiltinDefault
                && entry.chord.canonical_text() == "return"
        })
        .expect("default Return");
    assert!(default_enter.active());
    let default_escape = inventory
        .entries
        .iter()
        .find(|entry| {
            entry.component == "launchers"
                && entry.provenance == Provenance::BuiltinDefault
                && entry.chord.canonical_text() == "escape"
        })
        .expect("default Escape");
    assert!(default_escape.shadowed);
    assert!(
        inventory.entries.iter().any(|entry| {
            entry.component == "launchers"
                && entry.provenance == Provenance::Override
                && entry.chord.canonical_text() == "Ctrl+y"
        }),
        "user Fuzzel override"
    );
}

#[test]
fn xkb_options_become_remaps_not_action_shortcuts() {
    let fixture = Fixture::new();
    fixture.write(
        ".config/niri/input.kdl",
        "input { keyboard { xkb { file \"keymap.xkb\" } } }\n",
    );
    fixture.write(
        ".config/niri/keymap.xkb",
        r#"
xkb_keymap {
    xkb_symbols {
        include "pc+us+inet(evdev)+capslock(super)+shift(both_capslock_cancel)"
        modifier_map None { Caps_Lock };
    };
};
"#,
    );
    let keymap = niri(
        &fixture,
        "include \"input.kdl\"\nbinds { Mod+Q { close-window; }; }\n",
    );
    let inventory = inventory(&fixture, keymap);
    let remaps: Vec<&Entry> = inventory
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::Remap)
        .collect();
    assert_eq!(remaps.len(), 4);
    assert!(
        remaps
            .iter()
            .any(|entry| entry.action == "Caps Lock acts as Super")
    );
    assert!(
        remaps
            .iter()
            .any(|entry| entry.action == "Either Shift cancels Caps Lock")
    );
    assert!(
        inventory.conflicts.is_empty(),
        "remaps never become action conflicts"
    );
    assert_eq!(
        inventory
            .coverage
            .iter()
            .find(|coverage| coverage.id == "xkb")
            .expect("xkb coverage")
            .state,
        CoverageState::Complete
    );
}

#[test]
fn missing_and_corrupt_sources_are_reported_not_inferred_as_unbound() {
    let fixture = Fixture::new();
    fixture.write(
        ".config/fcitx5/config",
        "[Hotkey/TriggerKeys\n0=Super+space\n",
    );
    fixture.write(
        ".xlcore/pluginConfigs/BilingualTooltips/main.json",
        "{ not json",
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    assert_eq!(
        inventory
            .coverage
            .iter()
            .find(|coverage| coverage.id == "btt")
            .expect("btt coverage")
            .state,
        CoverageState::Unreadable
    );
    assert_eq!(
        inventory
            .coverage
            .iter()
            .find(|coverage| coverage.id == "noctalia")
            .expect("noctalia coverage")
            .state,
        CoverageState::Unreadable
    );
    assert_eq!(
        inventory
            .coverage
            .iter()
            .find(|coverage| coverage.id == "ffxiv")
            .expect("ffxiv coverage")
            .state,
        CoverageState::Unsupported
    );
}

fn ffxiv_dat(entries: &[(&str, &str)]) -> Vec<u8> {
    fn push_section(out: &mut Vec<u8>, tag: u8, text: &str) {
        let size = (text.len() + 1) as u16;
        let mut raw = vec![tag];
        raw.extend_from_slice(&size.to_le_bytes());
        raw.extend_from_slice(text.as_bytes());
        raw.push(0);
        out.extend(raw.iter().map(|byte| byte ^ 0x73));
    }
    let mut content = Vec::new();
    for (command, keys) in entries {
        push_section(&mut content, b'T', command);
        push_section(&mut content, b'C', keys);
    }
    let max_size = ((content.len() as u32 + 31) / 16) * 16;
    let file_size = max_size as usize + 32;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0x0065_0003u32.to_le_bytes());
    bytes.extend_from_slice(&max_size.to_le_bytes());
    bytes.extend_from_slice(&(content.len() as u32 + 1).to_le_bytes());
    bytes.extend_from_slice(&[0u8; 4]);
    bytes.push(0xff);
    bytes.extend(content);
    bytes.resize(file_size, 0);
    bytes
}

#[test]
fn ffxiv_keybind_dat_reader_parses_newest_file_as_partial() {
    let fixture = Fixture::new();
    fixture.write_bytes(
        ".xlcore/ffxivConfig/FFXIV_CHR0000000000000001/KEYBIND.DAT",
        &ffxiv_dat(&[
            ("MOVE_FORE", "57.00,00.00,"),
            ("MENU_SCALE", "24.02,00.00,"),
            ("HOTBAR_1_1", "31.00,00.00,"),
            ("OK", "60.00,A4.00,"),
        ]),
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let coverage = inventory
        .coverage
        .iter()
        .find(|coverage| coverage.id == "ffxiv")
        .expect("ffxiv coverage");
    assert_eq!(
        coverage.state,
        CoverageState::Partial,
        "detail: {}",
        coverage.detail
    );
    assert!(coverage.detail.contains("Parsed 4 commands"));
    assert!(!coverage.detail.contains("not claimed"));
    let forward = inventory
        .entries
        .iter()
        .find(|entry| entry.component == "ffxiv" && entry.action == "MOVE FORE")
        .unwrap_or_else(|| {
            panic!(
                "MOVE_FORE entry; ffxiv actions: {:?}",
                inventory
                    .entries
                    .iter()
                    .filter(|entry| entry.component == "ffxiv")
                    .map(|entry| (&entry.action, entry.chord.canonical_text()))
                    .collect::<Vec<_>>()
            )
        });
    assert_eq!(forward.chord.canonical_text(), "w");
    let scale = inventory
        .entries
        .iter()
        .find(|entry| entry.component == "ffxiv" && entry.action == "MENU SCALE")
        .expect("MENU_SCALE entry");
    assert_eq!(scale.chord.canonical_text(), "Ctrl+home");
    assert_eq!(scale.provenance, Provenance::Unknown);
    assert!(
        coverage
            .evidence
            .iter()
            .any(|line| line.contains("libxivdat"))
    );
}

#[test]
fn ffxiv_unknown_modifier_bits_keep_the_chord_distinct() {
    let fixture = Fixture::new();
    fixture.write_bytes(
        ".xlcore/ffxivConfig/FFXIV_CHR0000000000000001/KEYBIND.DAT",
        &ffxiv_dat(&[("KNOWN_CMD", "24.02,00.00,"), ("ODD_CMD", "24.0A,00.00,")]),
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let chord = |action: &str| {
        inventory
            .entries
            .iter()
            .find(|entry| entry.component == "ffxiv" && entry.action == action)
            .unwrap_or_else(|| panic!("{action} entry"))
            .chord
            .canonical_text()
    };
    assert_eq!(chord("KNOWN CMD"), "Ctrl+home");
    assert_ne!(chord("ODD CMD"), chord("KNOWN CMD"));
    assert!(chord("ODD CMD").contains("unknown0x08"));
}

#[test]
fn ffxiv_entries_say_the_active_character_is_unverified() {
    let fixture = Fixture::new();
    for character in ["FFXIV_CHR0000000000000001", "FFXIV_CHR0000000000000002"] {
        fixture.write_bytes(
            &format!(".xlcore/ffxivConfig/{character}/KEYBIND.DAT"),
            &ffxiv_dat(&[("MOVE_FORE", "57.00,00.00,")]),
        );
    }
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let entry = inventory
        .entries
        .iter()
        .find(|entry| entry.component == "ffxiv")
        .expect("ffxiv entry");
    assert!(
        entry
            .uncertainty
            .iter()
            .any(|line| line.contains("Active character unverified") && line.contains("2 "))
    );
    let coverage = inventory
        .coverage
        .iter()
        .find(|coverage| coverage.id == "ffxiv")
        .expect("ffxiv coverage");
    assert!(coverage.detail.contains("active character unverified"));
}

#[test]
fn ffxiv_invalid_header_is_unreadable_not_guessed() {
    let fixture = Fixture::new();
    fixture.write(
        ".xlcore/ffxivConfig/FFXIV_CHR0000000000000001/KEYBIND.DAT",
        "opaque",
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let coverage = inventory
        .coverage
        .iter()
        .find(|coverage| coverage.id == "ffxiv")
        .expect("ffxiv coverage");
    assert_eq!(coverage.state, CoverageState::Unreadable);
    assert!(coverage.detail.contains("header/format"));
}

#[test]
fn xkb_tilde_file_resolves_against_the_inventory_home() {
    let fixture = Fixture::new();
    fixture.write(
        ".config/niri/keymap.xkb",
        "xkb_keymap {\n    xkb_symbols { include \"pc+us+capslock(super)\" };\n};\n",
    );
    let keymap = niri(
        &fixture,
        "input {\n    keyboard {\n        xkb { file \"~/.config/niri/keymap.xkb\" }\n    }\n}\n",
    );
    let inventory = Inventory::build(keymap, fixture.paths());
    let coverage = inventory
        .coverage
        .iter()
        .find(|coverage| coverage.id == "xkb")
        .expect("xkb coverage");
    assert_eq!(coverage.state, CoverageState::Complete);
    assert!(!coverage.sources.is_empty());
    let caps = inventory
        .entries
        .iter()
        .find(|entry| entry.component == "xkb" && entry.action.contains("Super"))
        .expect("caps lock remap");
    assert_eq!(caps.kind, EntryKind::Remap);
}

#[test]
fn neovim_mappings_parse_without_mode_prefix_and_shadow_builtin_defaults() {
    let fixture = Fixture::new();
    fixture.write(
        ".config/nvim/lua/mappings.lua",
        "map(\"n\", \"<C-l>\", \"<cmd>NoiceDismiss<CR>\")\nmap('n', '<M-j>', ':m .+1<CR>')\n",
    );
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let user_cl = inventory
        .entries
        .iter()
        .find(|entry| entry.owner == "Neovim" && entry.action.contains("NoiceDismiss"))
        .expect("user <C-l> mapping");
    assert_eq!(user_cl.chord.steps.len(), 1);
    assert_eq!(user_cl.chord.steps[0].modifiers, vec!["Ctrl".to_string()]);
    assert_eq!(user_cl.chord.steps[0].trigger, "l");
    assert_eq!(user_cl.scope, Scope::Mode("Neovim n".into()));

    let builtin_cl = inventory
        .entries
        .iter()
        .find(|entry| {
            entry.owner == "Neovim"
                && entry
                    .detail
                    .as_deref()
                    .is_some_and(|detail| detail.contains("<C-L>"))
        })
        .expect("built-in <C-L> default");
    assert!(
        builtin_cl.shadowed,
        "user normal-mode <C-l> must shadow built-in <C-L>"
    );
}

#[test]
fn vscode_jsonc_and_unbinds_xkb_comments_noctalia_empty_eglo_fcitx_and_version_sort() {
    let fixture = Fixture::new();
    // VS Code JSONC with line/block comments, trailing comma, and -command unbind.
    fixture.write(
        ".config/Code/User/keybindings.json",
        r#"
// VS Code user bindings
[
    /* custom bind */
    { "key": "ctrl+k", "command": "workbench.action.clear" },
    { "key": "ctrl+k", "command": "-workbench.action.clear" },
    { "key": "ctrl+p", "command": "workbench.action.quickOpen", },
]
"#,
    );
    // XKB with commented include and non-cleared modifier_map Lock { Caps_Lock }.
    fixture.write(
        ".config/niri/keymap.xkb",
        r#"
xkb_keymap {
    // include "pc+us+capslock(ctrl_modifier)"
    xkb_symbols {
        include "pc+us"
        modifier_map Lock { Caps_Lock };
    };
};
"#,
    );
    // Noctalia with empty keybind strings.
    fixture.write(
        ".config/noctalia/settings.json",
        r#"{ "general": { "keybinds": { "confirm": ["", "Return"] } } }"#,
    );
    fixture.write(
        ".config/noctalia/plugins.json",
        r#"{ "states": { "demo": { "enabled": true } } }"#,
    );
    fixture.write(
        ".config/noctalia/plugins/demo/settings.json",
        r#"{ "toggle": { "keybind": "" } }"#,
    );
    // Echoglossian config with NO installed manifest.
    fixture.write(
        ".xlcore/pluginConfigs/Echoglossian.json",
        r#"{ "Version": 1, "ToggleKey": 0 }"#,
    );
    // fcitx5 keyboard addon with EnableHintByDefault=True and candidate navigation.
    fixture.write(
        ".config/fcitx5/conf/keyboard.conf",
        "EnableHintByDefault=True\n[Hint Trigger]\n0=Control+Alt+H\n[PrevCandidate]\n0=Up\n",
    );
    // Installed plugin version directories where 1.10.0 > 1.2.0 numerically.
    fixture.write(
        ".xlcore/installedPlugins/DemoPlugin/1.2.0/DemoPlugin.json",
        r#"{ "AssemblyVersion": "1.2.0", "DalamudApiLevel": 10, "Disabled": false }"#,
    );
    fixture.write(
        ".xlcore/installedPlugins/DemoPlugin/1.10.0/DemoPlugin.json",
        r#"{ "AssemblyVersion": "1.10.0", "DalamudApiLevel": 11, "Disabled": false }"#,
    );

    let keymap = niri(
        &fixture,
        "input { keyboard { xkb { file \"~/.config/niri/keymap.xkb\" } } }\nbinds { Mod+Q { close-window; }; }\n",
    );
    let inventory = Inventory::build(keymap, fixture.paths());

    // VS Code: JSONC parsed, -command unbind removed ctrl+k and was not emitted as an active bind.
    let vscode_actions: Vec<&str> = inventory
        .entries
        .iter()
        .filter(|entry| entry.owner == "VS Code")
        .map(|entry| entry.action.as_str())
        .collect();
    assert_eq!(vscode_actions, vec!["workbench.action.quickOpen"]);

    // XKB: commented include and `modifier_map Lock { Caps_Lock }` must not emit false entries.
    assert!(
        inventory
            .entries
            .iter()
            .all(|entry| entry.component != "xkb"),
        "unexpected xkb entries: {:?}",
        inventory
            .entries
            .iter()
            .filter(|entry| entry.component == "xkb")
            .collect::<Vec<_>>()
    );

    // Noctalia: empty binds skipped.
    assert!(
        inventory
            .entries
            .iter()
            .filter(|entry| entry.component == "noctalia")
            .all(|entry| !entry.chord.raw.trim().is_empty())
    );

    // Echoglossian: without manifest, evidence must not claim matched manifest.
    let eglo = inventory
        .coverage
        .iter()
        .find(|coverage| coverage.id == "eglo")
        .expect("eglo coverage");
    assert!(
        eglo.evidence
            .iter()
            .all(|item| !item.contains("Matched installed Echoglossian")),
        "unexpected eglo evidence: {:?}",
        eglo.evidence
    );

    // fcitx5: reflects EnableHintByDefault=True and accurate candidate detail.
    let hint_entry = inventory
        .entries
        .iter()
        .find(|entry| entry.owner == "fcitx5" && entry.action.contains("word hints"))
        .expect("fcitx hint trigger");
    assert!(
        hint_entry
            .uncertainty
            .iter()
            .any(|note| note.contains("EnableHintByDefault=True")),
        "got {:?}",
        hint_entry.uncertainty
    );
    let prev_entry = inventory
        .entries
        .iter()
        .find(|entry| entry.owner == "fcitx5" && entry.action == "Previous candidate")
        .expect("fcitx PrevCandidate");
    assert_eq!(
        prev_entry.detail.as_deref(),
        Some("Keyboard addon candidate navigation")
    );
    assert!(
        prev_entry
            .uncertainty
            .iter()
            .all(|note| !note.contains("EnableHintByDefault"))
    );

    // Numeric version sort selects 1.10.0 over 1.2.0.
    let manifest = plugin_manifest(&fixture.paths().xlcore, "DemoPlugin").expect("manifest");
    assert_eq!(manifest.version, "1.10.0");
}
