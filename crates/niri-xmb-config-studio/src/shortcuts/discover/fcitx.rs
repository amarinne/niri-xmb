use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use super::*;

pub(super) fn add_fcitx(builder: &mut Builder, paths: &Paths) {
    let fcitx_dir = paths.config.join("fcitx5");
    let config_path = fcitx_dir.join("config");
    let keyboard_path = fcitx_dir.join("conf/keyboard.conf");
    let profile_path = fcitx_dir.join("profile");
    if !fcitx_dir.exists()
        && !config_path.exists()
        && !keyboard_path.exists()
        && !profile_path.exists()
    {
        return;
    }
    let config_text = fs::read_to_string(&config_path).ok();
    let keyboard_text = fs::read_to_string(&keyboard_path).ok();
    let profile_text = fs::read_to_string(&profile_path).ok();
    let config = config_text.as_deref().map(parse_ini).unwrap_or_default();
    let keyboard = keyboard_text.as_deref().map(parse_ini).unwrap_or_default();
    let profile = profile_text.as_deref().map(parse_ini).unwrap_or_default();
    let owner = "fcitx5";
    let mut add_section = |section: &str, action: &str, scope: Scope, detail: Option<&str>| {
        let Some(values) = config.get(section) else {
            return;
        };
        for (key, value) in values {
            if value.trim().is_empty() {
                continue;
            }
            let mut entry = Entry {
                id: String::new(),
                owner: owner.into(),
                component: "fcitx5".into(),
                kind: EntryKind::Action,
                action: action.into(),
                detail: detail.map(str::to_string),
                chord: Chord::from_text(value),
                scope: scope.clone(),
                enabled: Enabled::Yes,
                shadowed: false,
                duplicate: false,
                provenance: Provenance::Configured,
                sources: vec![SourceRef::new(
                    &config_path,
                    format!("{section}/{key}"),
                    "fcitx5 ini",
                )],
                uncertainty: vec![
                    "Registered in fcitx5 config; active only while fcitx5 runs".into(),
                ],
                conflicts: Vec::new(),
            };
            if section.contains("Hint") {
                entry.uncertainty.push(
                    "EnableHintByDefault=False: hints start off, this trigger still toggles them"
                        .into(),
                );
            }
            builder.add_or_merge(entry);
        }
    };
    add_section(
        "Hotkey/TriggerKeys",
        "Switch input method",
        Scope::Global,
        None,
    );
    add_section(
        "Hotkey/AltTriggerKeys",
        "Switch input method (alternate)",
        Scope::Global,
        None,
    );
    add_section(
        "Hotkey/ActivateKeys",
        "Activate input method",
        Scope::Global,
        None,
    );
    add_section(
        "Hotkey/DeactivateKeys",
        "Deactivate input method",
        Scope::Global,
        None,
    );
    add_section(
        "Hotkey/EnumerateForwardKeys",
        "Enumerate input methods forward",
        Scope::Global,
        None,
    );
    add_section(
        "Hotkey/EnumerateBackwardKeys",
        "Enumerate input methods backward",
        Scope::Global,
        None,
    );
    add_section(
        "Hotkey/EnumerateGroupForwardKeys",
        "Enumerate input method groups forward",
        Scope::Global,
        None,
    );
    add_section(
        "Hotkey/EnumerateGroupBackwardKeys",
        "Enumerate input method groups backward",
        Scope::Global,
        None,
    );
    let candidate = || Scope::Mode("fcitx candidate list".into());
    add_section(
        "Hotkey/PrevPage",
        "Previous candidate page",
        candidate(),
        None,
    );
    add_section("Hotkey/NextPage", "Next candidate page", candidate(), None);
    add_section(
        "Hotkey/PrevCandidate",
        "Previous candidate",
        candidate(),
        None,
    );
    add_section("Hotkey/NextCandidate", "Next candidate", candidate(), None);
    add_section(
        "Hotkey/TogglePreedit",
        "Toggle preedit",
        Scope::Mode("fcitx preedit".into()),
        None,
    );
    let hint = || Scope::Mode("fcitx keyboard hints".into());
    let candidate_scope = || Scope::Mode("fcitx candidate list".into());
    let hint_default_note = match ini_value(&keyboard, "EnableHintByDefault") {
        Some(value) if value.eq_ignore_ascii_case("true") => {
            Some("EnableHintByDefault=True: hints start on".to_string())
        }
        Some(value) if value.eq_ignore_ascii_case("false") => Some(
            "EnableHintByDefault=False: hints start off, this trigger still toggles them"
                .to_string(),
        ),
        _ => None,
    };
    let mut add_keyboard_section =
        |section: &str, action: &str, scope: Scope, detail: &str, include_hint_note: bool| {
            let Some(values) = keyboard.get(section) else {
                return;
            };
            for (key, value) in values {
                if value.trim().is_empty() {
                    continue;
                }
                let mut uncertainty =
                    vec!["Registered in fcitx5 config; active only while fcitx5 runs".into()];
                if include_hint_note && let Some(note) = &hint_default_note {
                    uncertainty.push(note.clone());
                }
                builder.add_or_merge(Entry {
                    id: String::new(),
                    owner: owner.into(),
                    component: "fcitx5".into(),
                    kind: EntryKind::Action,
                    action: action.into(),
                    detail: Some(detail.into()),
                    chord: Chord::from_text(value),
                    scope: scope.clone(),
                    enabled: Enabled::Yes,
                    shadowed: false,
                    duplicate: false,
                    provenance: Provenance::Configured,
                    sources: vec![SourceRef::new(
                        &keyboard_path,
                        format!("{section}/{key}"),
                        "fcitx5 keyboard addon ini",
                    )],
                    uncertainty,
                    conflicts: Vec::new(),
                });
            }
        };
    add_keyboard_section(
        "Hint Trigger",
        "Toggle keyboard word hints",
        hint(),
        "Keyboard addon hint trigger",
        true,
    );
    add_keyboard_section(
        "One Time Hint Trigger",
        "Show one-time keyboard word hints",
        hint(),
        "Keyboard addon hint trigger",
        true,
    );
    add_keyboard_section(
        "PrevCandidate",
        "Previous candidate",
        candidate_scope(),
        "Keyboard addon candidate navigation",
        false,
    );
    add_keyboard_section(
        "NextCandidate",
        "Next candidate",
        candidate_scope(),
        "Keyboard addon candidate navigation",
        false,
    );

    let addon_dir = paths.share.join("fcitx5/addon");
    let inputmethod_dir = paths.share.join("fcitx5/inputmethod");
    let mut addon_paths: Vec<(String, PathBuf)> = fs::read_dir(&addon_dir)
        .ok()
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let path = entry.path();
                    let id = path.file_stem()?.to_str()?.to_string();
                    path.extension()
                        .is_some_and(|extension| extension == "conf")
                        .then_some((id, path))
                })
                .collect()
        })
        .unwrap_or_default();
    addon_paths.sort_by(|left, right| left.0.cmp(&right.0));
    let mut disabled_addons: BTreeSet<String> = BTreeSet::new();
    if let Some(values) = config.get("Behavior/DisabledAddons") {
        for (_, value) in values {
            for item in value
                .split([',', ' ', '\t'])
                .map(str::trim)
                .filter(|item| !item.is_empty())
            {
                disabled_addons.insert(item.to_string());
            }
        }
    }
    if let Some(values) = config.get("Behavior") {
        for (_, value) in values.iter().filter(|(key, _)| key == "DisabledAddons") {
            for item in value
                .split([',', ' ', '\t'])
                .map(str::trim)
                .filter(|item| !item.is_empty())
            {
                disabled_addons.insert(item.to_string());
            }
        }
    }
    let all_addons_disabled = disabled_addons.contains("ALL");
    let enabled_addons: Vec<&(String, PathBuf)> = addon_paths
        .iter()
        .filter(|(id, _)| !all_addons_disabled && !disabled_addons.contains(id))
        .collect();

    // Addon-local hotkey fields are readable in user conf files even though the
    // addon registry itself does not publish them. Parse them conservatively.
    for (addon, _) in &enabled_addons {
        if addon == "keyboard" {
            continue;
        }
        let user_conf = paths.config.join(format!("fcitx5/conf/{addon}.conf"));
        let Ok(text) = fs::read_to_string(&user_conf) else {
            continue;
        };
        for (section, values) in parse_ini(&text) {
            for (key, value) in values {
                let lower = key.to_ascii_lowercase();
                if !(lower.contains("hotkey")
                    || lower.contains("trigger")
                    || lower.contains("shortcut"))
                {
                    continue;
                }
                if value.trim().is_empty() || value.eq_ignore_ascii_case("none") {
                    continue;
                }
                let scope = if section.to_ascii_lowercase().contains("hotkey") {
                    Scope::Global
                } else {
                    Scope::Unknown
                };
                builder.add(Entry {
                    id: String::new(),
                    owner: owner.into(),
                    component: "fcitx5".into(),
                    kind: EntryKind::Action,
                    action: format!("{addon}: {key}"),
                    detail: Some(format!("addon {addon} section {section}")),
                    chord: Chord::from_text(&value),
                    scope,
                    enabled: Enabled::Yes,
                    shadowed: false,
                    duplicate: false,
                    provenance: Provenance::Configured,
                    sources: vec![SourceRef::new(
                        &user_conf,
                        format!("{section}/{key}"),
                        "fcitx5 addon ini",
                    )],
                    uncertainty: vec![
                        "Addon-defined hotkey; registration and context are not asserted".into(),
                    ],
                    conflicts: Vec::new(),
                });
            }
        }
    }

    let state = if config_text.is_none() && keyboard_text.is_none() {
        CoverageState::Unreadable
    } else {
        CoverageState::Partial
    };
    let mut detail = String::from(
        "Global hotkeys and keyboard addon triggers parsed; enabled engine/addon shortcut surfaces are code-defined and not fully readable; runtime input state not asserted",
    );
    if config_text.is_none() {
        detail.push_str("; config unreadable");
    }
    if keyboard_text.is_none() {
        detail.push_str("; keyboard.conf unreadable");
    }
    if profile_text.is_none() {
        detail.push_str("; profile unreadable");
    }
    let mut coverage = Coverage::new("fcitx5", "fcitx5", state, detail)
        .source(&config_path)
        .source(&keyboard_path)
        .source(&profile_path);
    if let Some(values) = keyboard.get("Hint Trigger") {
        coverage = coverage.evidence(format!(
            "Hint Trigger: {}",
            values
                .iter()
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let page_size = ini_value(&keyboard, "PageSize");
    let choose = ini_value(&keyboard, "Choose Modifier");
    let hint_default = ini_value(&keyboard, "EnableHintByDefault");
    if page_size.is_some() || choose.is_some() || hint_default.is_some() {
        coverage = coverage.evidence(format!(
            "PageSize={}; Choose Modifier={}; EnableHintByDefault={}",
            page_size.unwrap_or("?"),
            choose.unwrap_or("?"),
            hint_default.unwrap_or("?")
        ));
    }
    let default_im = profile
        .get("Groups/0")
        .and_then(|values| {
            values
                .iter()
                .find(|(key, _)| key == "DefaultIM")
                .map(|(_, value)| value.clone())
        })
        .unwrap_or_else(|| "?".into());
    let engines: Vec<String> = profile
        .get("Groups/0/Items/0")
        .map(|_| {
            let mut names = Vec::new();
            for index in 0.. {
                let section = format!("Groups/0/Items/{index}");
                let Some(values) = profile.get(&section) else {
                    break;
                };
                if let Some((_, name)) = values.iter().find(|(key, _)| key == "Name") {
                    names.push(name.clone());
                }
            }
            names
        })
        .unwrap_or_default();
    if !engines.is_empty() {
        coverage = coverage.evidence(format!(
            "profile default={default_im}; engines={}",
            engines.join(", ")
        ));
    }
    let enabled_names: Vec<&str> = enabled_addons.iter().map(|(id, _)| id.as_str()).collect();
    coverage = coverage.evidence(format!(
        "{} enabled addons of {}: {}",
        enabled_names.len(),
        addon_paths.len(),
        if enabled_names.is_empty() {
            "none".to_string()
        } else {
            enabled_names.join(", ")
        }
    ));
    if !disabled_addons.is_empty() {
        coverage = coverage.evidence(format!(
            "Behavior/DisabledAddons: {}",
            disabled_addons
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    builder.coverage.push(coverage);

    // Engine names are profile selections, not bindings. Each readable engine
    // is reported separately as Partial because its key handling lives in code.
    for engine in &engines {
        let input_conf = inputmethod_dir.join(format!("{engine}.conf"));
        let input_note = if input_conf.is_file() {
            format!(
                "installed {} declares no shortcut fields",
                input_conf.display()
            )
        } else {
            "installed inputmethod conf not found".to_string()
        };
        let detail = format!(
            "Engine listed in profile; {input_note}; engine-local key handling is code-defined and not exported"
        );
        let mut row = Coverage::new(
            format!("fcitx5-engine-{engine}"),
            format!("fcitx5 engine {engine}"),
            CoverageState::Partial,
            detail,
        )
        .source(&profile_path);
        if input_conf.is_file() {
            row = row.source(input_conf);
        }
        builder.coverage.push(row);
    }

    let mut addon_row = Coverage::new(
        "fcitx5-addons",
        "fcitx5 addons",
        CoverageState::Partial,
        format!(
            "{} enabled addons: {}; installed addon confs declare no shortcut fields; addon-code hotkeys, their scopes and runtime registration are not exported",
            enabled_names.len(),
            if enabled_names.is_empty() {
                "none".to_string()
            } else {
                enabled_names.join(", ")
            }
        ),
    )
    .source(&addon_dir)
    .source(&config_path)
    .evidence("Addon set derives from installed addon confs minus Behavior/DisabledAddons");
    if addon_paths.is_empty() {
        addon_row = addon_row.evidence("No installed fcitx5 addon conf directory found");
    }
    builder.coverage.push(addon_row);
}

fn parse_ini(text: &str) -> BTreeMap<String, Vec<(String, String)>> {
    let mut sections: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut current = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current = line[1..line.len() - 1].to_string();
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            sections
                .entry(current.clone())
                .or_default()
                .push((key.trim().to_string(), value.trim().to_string()));
        }
    }
    sections
}

fn ini_value<'a>(
    sections: &'a BTreeMap<String, Vec<(String, String)>>,
    key: &str,
) -> Option<&'a str> {
    sections
        .values()
        .flat_map(|values| values.iter())
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}
