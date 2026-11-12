use super::*;
use std::path::PathBuf;

fn source(key: &str) -> SourceRef {
    SourceRef::new(PathBuf::from("/tmp/source"), key, "test")
}

fn entry(id: &str, owner: &str, chord: &str, scope: Scope, enabled: Enabled) -> Entry {
    Entry {
        id: id.into(),
        owner: owner.into(),
        component: "test".into(),
        kind: EntryKind::Action,
        action: "Action".into(),
        detail: None,
        chord: Chord::from_text(chord),
        scope,
        enabled,
        plugin_state: PluginState::NotPlugin,
        shadowed: false,
        duplicate: false,
        provenance: Provenance::Configured,
        sources: vec![source("field")],
        uncertainty: Vec::new(),
        conflicts: Vec::new(),
    }
}

fn build(entries: Vec<Entry>) -> Inventory {
    let mut inventory = Inventory {
        entries,
        conflicts: Vec::new(),
        coverage: Vec::new(),
    };
    inventory.finish();
    inventory
}

#[test]
fn canonicalizes_ctrl_aliases_and_modifier_order() {
    let left = Chord::from_text("Control+alt+h");
    let right = Chord::from_text("Alt+Ctrl+H");
    assert_eq!(left.canonical_text(), "Ctrl+Alt+h");
    assert_eq!(right.canonical_text(), "Ctrl+Alt+h");
    assert!(left.overlaps(&right));
    assert_eq!(left.raw, "Control+alt+h");
}

#[test]
fn space_separated_modifiers_are_one_chord() {
    let space = Chord::from_text("ctrl e");
    let plus = Chord::from_text("Control+E");
    assert_eq!(space.canonical_text(), "Ctrl+e");
    assert!(space.overlaps(&plus));

    let sequence = Chord::from_text("Ctrl+K Ctrl+C");
    assert_eq!(sequence.steps.len(), 2);
    let multi_word = Chord::from_text("Show Actions");
    assert_eq!(multi_word.steps.len(), 1);
    assert_eq!(multi_word.steps[0].trigger, "show actions");
}

#[test]
fn altgr_is_not_ctrl_alt() {
    let altgr = Chord::from_text("AltGr+H");
    let ctrl_alt = Chord::from_text("Ctrl+Alt+H");
    assert_eq!(altgr.canonical_text(), "AltGr+h");
    assert!(!altgr.overlaps(&ctrl_alt));
}

#[test]
fn left_right_and_mod_aliases_are_retained() {
    let generic = Chord::from_text("Ctrl+H");
    let left = Chord::from_text("Ctrl_L+H");
    let right = Chord::from_text("Ctrl_R+H");
    assert_eq!(left.canonical_text(), "CtrlL+h");
    assert!(generic.overlaps(&left));
    assert!(generic.overlaps(&right));
    assert!(!left.overlaps(&right));

    let niri = Chord::from_text("Mod+Shift+Q");
    let super_chord = Chord::from_text("Super+Shift+Q");
    assert_eq!(niri.canonical_text(), "Mod+Shift+q");
    assert_eq!(niri.display_text(), "Mod+Shift+Q");
    assert!(niri.overlaps(&super_chord));
}

#[test]
fn sequences_and_release_triggers_are_distinct() {
    let sequence = Chord::from_text("Ctrl+K Ctrl+C");
    let single = Chord::from_text("Ctrl+K");
    assert_eq!(sequence.canonical_text(), "Ctrl+k Ctrl+c");
    assert!(!sequence.overlaps(&single));

    let press = Chord::from_text("Ctrl+H");
    let release = Chord::from_text("release+Ctrl+H");
    assert_eq!(release.kind, TriggerKind::Release);
    assert!(!press.overlaps(&release));
}

#[test]
fn global_vs_app_is_potential_and_same_app_is_direct() {
    let inventory = build(vec![
        entry("a", "One", "Ctrl+Alt+H", Scope::Global, Enabled::Yes),
        entry(
            "b",
            "Two",
            "Control+Alt+H",
            Scope::App("FFXIV".into()),
            Enabled::Yes,
        ),
    ]);
    assert_eq!(inventory.conflicts.len(), 1);
    assert_eq!(inventory.conflicts[0].kind, ConflictKind::Potential);
    assert_eq!(inventory.conflicts[0].entry_ids.len(), 2);

    let inventory = build(vec![
        entry(
            "a",
            "One",
            "Ctrl+Alt+H",
            Scope::App("FFXIV".into()),
            Enabled::Yes,
        ),
        entry(
            "b",
            "Two",
            "Ctrl+Alt+H",
            Scope::App("FFXIV".into()),
            Enabled::Yes,
        ),
    ]);
    assert_eq!(inventory.conflicts.len(), 1);
    assert_eq!(inventory.conflicts[0].kind, ConflictKind::Direct);
}

#[test]
fn scoped_binds_only_conflict_inside_their_own_scope() {
    let inventory = build(vec![
        entry(
            "a",
            "One",
            "Ctrl+C",
            Scope::App("FFXIV".into()),
            Enabled::Yes,
        ),
        entry(
            "b",
            "Two",
            "Ctrl+C",
            Scope::Mode("Launcher".into()),
            Enabled::Yes,
        ),
        entry("c", "Three", "Ctrl+C", Scope::Unknown, Enabled::Yes),
    ]);
    assert!(inventory.conflicts.is_empty());
    let inventory = build(vec![
        entry("a", "One", "Ctrl+C", Scope::Unknown, Enabled::Yes),
        entry("b", "Two", "Ctrl+C", Scope::Global, Enabled::Yes),
    ]);
    assert_eq!(inventory.conflicts.len(), 1);
}

#[test]
fn different_apps_and_different_modes_are_disjoint() {
    let apps = build(vec![
        entry("a", "One", "Ctrl+H", Scope::App("A".into()), Enabled::Yes),
        entry("b", "Two", "Ctrl+H", Scope::App("B".into()), Enabled::Yes),
    ]);
    assert!(apps.conflicts.is_empty());
    let modes = build(vec![
        entry("c", "One", "Ctrl+H", Scope::Mode("m1".into()), Enabled::Yes),
        entry("d", "Two", "Ctrl+H", Scope::Mode("m2".into()), Enabled::Yes),
    ]);
    assert!(modes.conflicts.is_empty());
}

#[test]
fn disabled_shadowed_and_duplicate_entries_never_collide() {
    let mut disabled = entry("a", "One", "Ctrl+H", Scope::Global, Enabled::No);
    disabled.uncertainty.push("off".into());
    let mut shadowed = entry("b", "Two", "Ctrl+H", Scope::Global, Enabled::Yes);
    shadowed.shadowed = true;
    let inventory = build(vec![
        disabled,
        shadowed,
        entry("c", "Three", "Ctrl+H", Scope::Global, Enabled::Unknown),
    ]);
    assert!(inventory.conflicts.is_empty());
    assert_eq!(inventory.disabled_count(), 1);
    assert_eq!(
        inventory
            .entries
            .iter()
            .filter(|entry| entry.duplicate || entry.shadowed)
            .count(),
        1
    );
}

#[test]
fn filters_by_owner_context_conflict_and_query() {
    let inventory = build(vec![
        entry("a", "One", "Ctrl+H", Scope::Global, Enabled::Yes),
        entry(
            "b",
            "Two",
            "Ctrl+H",
            Scope::App("FFXIV".into()),
            Enabled::Yes,
        ),
        entry(
            "c",
            "One",
            "Alt+J",
            Scope::Mode("hints".into()),
            Enabled::No,
        ),
    ]);
    let owners = inventory.owners();
    assert_eq!(owners, vec!["One", "Two"]);
    let filter = InventoryFilter {
        query: "ctrl+h",
        owner: None,
        context: None,
        conflicts_only: true,
    };
    let rows = inventory.filtered(&filter);
    assert_eq!(rows.len(), 2);
    let filter = InventoryFilter {
        query: "",
        owner: Some("One"),
        context: Some(ScopeCategory::Mode),
        conflicts_only: false,
    };
    assert_eq!(inventory.filtered(&filter).len(), 1);
}

#[test]
fn export_keeps_raw_canonical_sources_and_coverage() {
    let mut inventory = build(vec![entry(
        "a",
        "One",
        "Control+Alt+H",
        Scope::Global,
        Enabled::No,
    )]);
    inventory.coverage.push(
        Coverage::new("test", "Test", CoverageState::Complete, "fixture").source("/tmp/source"),
    );
    inventory.finish();
    let selected: Vec<&Entry> = inventory.entries.iter().collect();
    let json: serde_json::Value =
        serde_json::from_str(&inventory.export_json_for(&selected)).expect("valid json");
    let entry = &json["entries"][0];
    assert_eq!(entry["raw_chord"], "Control+Alt+H");
    assert_eq!(entry["canonical_chord"], "Ctrl+Alt+h");
    assert_eq!(entry["enabled"], "no");
    assert_eq!(entry["sources"][0]["key"], "field");
    assert_eq!(json["coverage"][0]["state"], "complete");
    assert!(
        inventory
            .export_tsv_for(&selected)
            .contains("chord\traw_chord\towner")
    );
}

#[test]
fn niri_only_keeps_includes_and_shadow_state() {
    let unique = std::process::id();
    let dir = std::env::temp_dir().join(format!("niri-xmb-shortcuts-{unique}"));
    std::fs::create_dir_all(&dir).expect("dir");
    let included = dir.join("extra.kdl");
    std::fs::write(&included, "binds { Mod+Q { close-window; }; }\n").expect("write");
    let root = dir.join("config.kdl");
    std::fs::write(
        &root,
        "include \"extra.kdl\"\nbinds { Mod+Q { quit; }; Mod+W { screenshot; }; }\n",
    )
    .expect("write");
    let keymap = crate::keymap::NiriKeymap::load(&root);
    let inventory = Inventory::niri_only(&keymap);
    assert_eq!(inventory.entries.len(), 3);
    let first = &inventory.entries[0];
    assert!(first.shadowed);
    assert_eq!(first.sources[0].file, included);
    assert!(first.sources[0].key.contains("Mod+Q"));
    assert_eq!(inventory.coverage[0].state, CoverageState::Complete);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn filtered_export_keeps_only_related_conflicts_and_sources() {
    let mut first = entry("a", "One", "Ctrl+H", Scope::Global, Enabled::Yes);
    first.component = "one".into();
    let mut second = entry("b", "Two", "Ctrl+H", Scope::Global, Enabled::Yes);
    second.component = "two".into();
    let mut third = entry(
        "c",
        "Three",
        "Ctrl+J",
        Scope::Mode("dialog".into()),
        Enabled::Yes,
    );
    third.component = "three".into();
    let mut fourth = entry(
        "d",
        "Four",
        "Ctrl+J",
        Scope::Mode("dialog".into()),
        Enabled::Yes,
    );
    fourth.component = "four".into();
    let mut inventory = build(vec![first, second, third, fourth]);
    for component in ["one", "two", "three", "four"] {
        inventory.coverage.push(
            Coverage::new(component, component, CoverageState::Complete, "fixture")
                .source("/tmp/source"),
        );
    }
    inventory.finish();
    assert_eq!(inventory.conflicts.len(), 2);

    let selected: Vec<&Entry> = inventory
        .entries
        .iter()
        .filter(|entry| entry.id == "a")
        .collect();
    let json: serde_json::Value =
        serde_json::from_str(&inventory.export_json_for(&selected)).expect("valid json");
    assert_eq!(json["summary"]["entries"], 1);
    assert_eq!(json["summary"]["active"], 1);
    assert_eq!(json["summary"]["conflicts"], 1);
    assert_eq!(json["summary"]["sources"], 1);
    assert_eq!(json["entries"].as_array().expect("entries").len(), 1);
    assert_eq!(json["conflicts"].as_array().expect("conflicts").len(), 1);
    assert_eq!(json["conflicts"][0]["chord"], "Ctrl+h");
    assert_eq!(json["coverage"].as_array().expect("coverage").len(), 1);
    assert_eq!(json["coverage"][0]["id"], "one");
    assert!(
        inventory
            .human_list(&selected)
            .contains("1 entries, 1 active, 0 disabled, 1 conflicts, 1 sources")
    );

    let all: Vec<&Entry> = inventory.entries.iter().collect();
    let json: serde_json::Value =
        serde_json::from_str(&inventory.export_json_for(&all)).expect("valid json");
    assert_eq!(json["summary"]["entries"], 4);
    assert_eq!(json["summary"]["conflicts"], 2);
    assert_eq!(json["summary"]["sources"], 4);
    assert_eq!(json["coverage"].as_array().expect("coverage").len(), 4);
}
