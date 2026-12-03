use super::*;
use crate::keymap::NiriKeymap;
use crate::shortcuts::{ConflictKind, Inventory};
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
fn clean_machine_omits_absent_optional_sources_from_coverage() {
    let fixture = Fixture::new();
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);
    let ids: Vec<&str> = inventory
        .coverage
        .iter()
        .map(|coverage| coverage.id.as_str())
        .collect();
    assert_eq!(ids, vec!["niri"]);
    assert_eq!(inventory.coverage[0].state, CoverageState::Complete);
}

#[test]
fn active_niri_ctrl_alt_h_overlaps_fcitx_hint_trigger() {
    let fixture = Fixture::new();
    fcitx(&fixture);
    let keymap = niri(
        &fixture,
        "binds { Ctrl+Alt+H { spawn \"notify-send\" \"hi\"; }; }\n",
    );
    let inventory = inventory(&fixture, keymap);
    assert_eq!(inventory.conflicts.len(), 1);
    assert_eq!(inventory.conflicts[0].kind, ConflictKind::Potential);
    let ids = &inventory.conflicts[0].entry_ids;
    assert!(ids.iter().any(|id| id.starts_with("niri:")));
    assert!(ids.iter().any(|id| id.starts_with("fcitx5:")));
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
fn present_corrupt_noctalia_and_detected_portal_and_remaps_are_reported() {
    let fixture = Fixture::new();
    fixture.write(".config/noctalia/settings.json", "{ not json");
    fixture.write(
        ".local/share/xdg-desktop-portal/portals/demo.portal",
        "[portal]\nInterfaces=org.freedesktop.impl.portal.GlobalShortcuts;\n",
    );
    fixture.write(".config/kanata/kanata.kbd", "(defsrc caps)\n");
    let keymap = niri(&fixture, "binds { Mod+Q { close-window; }; }\n");
    let inventory = inventory(&fixture, keymap);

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
            .find(|coverage| coverage.id == "portal")
            .expect("portal coverage")
            .state,
        CoverageState::Partial
    );
    assert_eq!(
        inventory
            .coverage
            .iter()
            .find(|coverage| coverage.id == "remaps")
            .expect("remaps coverage")
            .state,
        CoverageState::ManualImportNeeded
    );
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
fn xkb_comments_noctalia_empty_and_fcitx_hint_default_behave_accurately() {
    let fixture = Fixture::new();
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
    // fcitx5 keyboard addon with EnableHintByDefault=True and candidate navigation.
    fixture.write(
        ".config/fcitx5/conf/keyboard.conf",
        "EnableHintByDefault=True\n[Hint Trigger]\n0=Control+Alt+H\n[PrevCandidate]\n0=Up\n",
    );

    let keymap = niri(
        &fixture,
        "input { keyboard { xkb { file \"~/.config/niri/keymap.xkb\" } } }\nbinds { Mod+Q { close-window; }; }\n",
    );
    let inventory = Inventory::build(keymap, fixture.paths());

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
}
