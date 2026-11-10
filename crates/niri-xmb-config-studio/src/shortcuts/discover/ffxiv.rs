use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use super::*;

const FFXIV_KEYBIND_TYPE: u32 = 0x0065_0003;
const FFXIV_KEYBIND_MASK: u8 = 0x73;
const FFXIV_KEYBIND_HEADER: usize = 17;

pub(super) fn add_ffxiv(builder: &mut Builder, paths: &Paths) {
    let config_root = paths.xlcore.join("ffxivConfig");
    let mut keybinds: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    if let Ok(characters) = fs::read_dir(&config_root) {
        for character in characters.filter_map(Result::ok) {
            let path = character.path().join("KEYBIND.DAT");
            if !path.is_file() {
                continue;
            }
            let modified = fs::metadata(&path)
                .and_then(|metadata| metadata.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            keybinds.push((path, modified));
        }
    }
    keybinds.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| right.0.cmp(&left.0)));
    if keybinds.is_empty() {
        builder.coverage.push(Coverage::new(
            "ffxiv",
            "FFXIV game",
            CoverageState::Unsupported,
            "No FFXIV KEYBIND.DAT detected under the configured game config path",
        ));
        return;
    }
    let others = keybinds.len() - 1;
    let path = keybinds[0].0.clone();
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            builder.coverage.push(
                Coverage::new(
                    "ffxiv",
                    "FFXIV game",
                    CoverageState::Unreadable,
                    format!("Newest KEYBIND.DAT could not be read: {error}"),
                )
                .source(&path),
            );
            return;
        }
    };
    let (pairs, parse_notes) = match parse_ffxiv_keybind(&bytes) {
        Ok(parsed) => parsed,
        Err(error) => {
            builder.coverage.push(
                Coverage::new(
                    "ffxiv",
                    "FFXIV game",
                    CoverageState::Unreadable,
                    format!("KEYBIND.DAT header/format validation failed: {error}"),
                )
                .source(&path),
            );
            return;
        }
    };
    let mut commands = 0usize;
    let mut chords = 0usize;
    let mut unknown_keys = BTreeSet::new();
    let mut notes = parse_notes;
    for (command, raw_keys) in &pairs {
        let mut parsed_any = false;
        for (index, part) in raw_keys.split(',').take(2).enumerate() {
            match ffxiv_key(part) {
                Ok(Some(key)) => {
                    parsed_any = true;
                    chords += 1;
                    if let Some(note) = key.note {
                        notes.push(format!("{command} key{}: {note}", index + 1));
                        if let Some(hex) = note
                            .strip_prefix("unknown virtual-key code ")
                            .and_then(|rest| rest.split_whitespace().next())
                        {
                            unknown_keys.insert(hex.to_string());
                        }
                    }
                    let performance = command.starts_with("PERFORMANCE_MODE");
                    let performance_ex = command.starts_with("PERFORMANCE_MODE_EX");
                    let mut uncertainty = vec![
                        "KEYBIND.DAT stores effective game binds; default-vs-user provenance is not encoded"
                            .into(),
                        format!(
                            "Active character unverified: shown from the most recently modified of {} character KEYBIND.DAT file(s)",
                            others + 1
                        ),
                    ];
                    if performance {
                        uncertainty.push(
                            "Bard performance-mode bind; active only while the performance UI is open"
                                .into(),
                        );
                    }
                    builder.add(Entry {
                        id: String::new(),
                        owner: "FFXIV".into(),
                        component: "ffxiv".into(),
                        kind: EntryKind::Action,
                        action: humanize(command),
                        detail: Some(format!("{command} key{}: {part}", index + 1)),
                        chord: key.chord,
                        scope: if performance_ex {
                            Scope::Mode("FFXIV performance EX".into())
                        } else if performance {
                            Scope::Mode("FFXIV performance".into())
                        } else {
                            Scope::App("FINAL FANTASY XIV".into())
                        },
                        enabled: Enabled::Yes,
                        plugin_state: PluginState::NotPlugin,
                        shadowed: false,
                        duplicate: false,
                        provenance: Provenance::Unknown,
                        sources: vec![SourceRef::new(
                            &path,
                            format!("{command}.key{}", index + 1),
                            "FFXIV KEYBIND.DAT (XOR 0x73 section stream)",
                        )],
                        uncertainty,
                        conflicts: Vec::new(),
                    });
                }
                Ok(None) => {}
                Err(error) => notes.push(format!("{command} key{}: {error}", index + 1)),
            }
        }
        if parsed_any {
            commands += 1;
        }
    }
    if commands == 0 {
        builder.coverage.push(
            Coverage::new(
                "ffxiv",
                "FFXIV game",
                CoverageState::Unreadable,
                format!(
                    "KEYBIND.DAT passed header checks but yielded no readable key chords ({})",
                    notes.join(" | ")
                ),
            )
            .source(&path),
        );
        return;
    }
    let detail = format!(
        "Parsed {commands} commands / {chords} keyboard chords from the most recently modified KEYBIND.DAT (active character unverified); controller/PAD binds, remaining game sub-contexts and default-vs-user provenance are not represented; {} parser notes; {others} other character KEYBIND.DAT files were not read",
        notes.len()
    );
    let mut coverage =
        Coverage::new("ffxiv", "FFXIV game", CoverageState::Partial, detail).source(&path);
    coverage = coverage.evidence(
        "Reader: 17-byte DAT header, type 0x00650003, content XOR 0x73, 3-byte tagged sections; format cross-checked against carriejv/libxivdat and Nviee/FFXIV_DAT_Editor",
    );
    coverage = coverage.evidence(format!(
        "Selected most recently modified of {} character files by mtime as a guess; XIVLauncher does not record which character is active, and unread character files are not opened",
        others + 1
    ));
    if !unknown_keys.is_empty() {
        coverage = coverage.evidence(format!(
            "Unknown virtual-key codes kept as vkNN: {}",
            unknown_keys.iter().cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    if !notes.is_empty() {
        let shown = notes
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join(" | ");
        coverage = coverage.evidence(format!("Parser notes: {shown}"));
    }
    builder.coverage.push(coverage);
}

struct FfxivKey {
    chord: Chord,
    note: Option<String>,
}

type FfxivKeybindParse = Result<(Vec<(String, String)>, Vec<String>), String>;

fn parse_ffxiv_keybind(bytes: &[u8]) -> FfxivKeybindParse {
    if bytes.len() < FFXIV_KEYBIND_HEADER + 16 {
        return Err(format!(
            "file is {} bytes, shorter than the 17-byte header plus padding",
            bytes.len()
        ));
    }
    let file_type = u32::from_le_bytes(bytes[0..4].try_into().expect("4 bytes"));
    if file_type != FFXIV_KEYBIND_TYPE {
        return Err(format!(
            "unexpected DAT type 0x{file_type:08x}, expected KEYBIND type 0x{FFXIV_KEYBIND_TYPE:08x}"
        ));
    }
    let max_size = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes")) as usize;
    if max_size + 32 != bytes.len() {
        return Err(format!(
            "header max size {max_size} + 32 does not match file size {}",
            bytes.len()
        ));
    }
    let content_field = u32::from_le_bytes(bytes[8..12].try_into().expect("4 bytes")) as usize;
    let content_end = content_field
        .checked_add(16)
        .ok_or_else(|| "content size overflow".to_string())?;
    if content_end < FFXIV_KEYBIND_HEADER || content_end > bytes.len() {
        return Err(format!(
            "content end {content_end} is outside the {}-byte file",
            bytes.len()
        ));
    }
    let mut offset = FFXIV_KEYBIND_HEADER;
    let mut pending: Option<String> = None;
    let mut pairs = Vec::new();
    let mut notes = Vec::new();
    while offset < content_end {
        if offset + 3 > content_end {
            notes.push(format!("truncated section header at offset {offset}"));
            break;
        }
        let tag = bytes[offset] ^ FFXIV_KEYBIND_MASK;
        let size = u16::from_le_bytes([
            bytes[offset + 1] ^ FFXIV_KEYBIND_MASK,
            bytes[offset + 2] ^ FFXIV_KEYBIND_MASK,
        ]) as usize;
        let data_start = offset + 3;
        let data_end = match data_start.checked_add(size) {
            Some(end) => end,
            None => {
                notes.push(format!("section size overflow at offset {offset}"));
                break;
            }
        };
        if size == 0 || data_end > content_end {
            notes.push(format!(
                "section at offset {offset} has invalid size {size}"
            ));
            break;
        }
        let mut data: Vec<u8> = bytes[data_start..data_end]
            .iter()
            .map(|byte| byte ^ FFXIV_KEYBIND_MASK)
            .collect();
        if data.last() != Some(&0) {
            notes.push(format!("section at offset {offset} is not null-terminated"));
        } else {
            data.pop();
        }
        let content = String::from_utf8_lossy(&data).to_string();
        match tag {
            b'T' => {
                if pending.is_some() {
                    notes.push(format!(
                        "command section at offset {offset} replaces an unpaired command"
                    ));
                }
                pending = Some(content);
            }
            b'C' => match pending.take() {
                Some(command) => pairs.push((command, content)),
                None => notes.push(format!("key section at offset {offset} has no command")),
            },
            other => notes.push(format!(
                "unexpected section tag 0x{other:02x} at offset {offset}"
            )),
        }
        offset = data_end;
    }
    if let Some(command) = pending {
        notes.push(format!("command {command} has no key section"));
    }
    Ok((pairs, notes))
}

fn ffxiv_key(part: &str) -> Result<Option<FfxivKey>, String> {
    let part = part.trim();
    if part.is_empty() {
        return Ok(None);
    }
    let (vk_text, modifier_text) = part
        .split_once('.')
        .ok_or_else(|| format!("{part:?} is not VK.modifier"))?;
    let vk = u8::from_str_radix(vk_text, 16)
        .map_err(|_| format!("{vk_text:?} is not a hexadecimal virtual-key code"))?;
    let modifier = u8::from_str_radix(modifier_text, 16)
        .map_err(|_| format!("{modifier_text:?} is not a hexadecimal modifier mask"))?;
    if vk == 0 {
        return Ok(None);
    }
    let mut notes = Vec::new();
    let trigger = match ffxiv_trigger(vk) {
        Some(trigger) => trigger.to_string(),
        None => {
            let trigger = format!("vk{vk:02x}");
            notes.push(format!(
                "unknown virtual-key code 0x{vk:02x} kept as {trigger}"
            ));
            trigger
        }
    };
    let mut modifiers = Vec::new();
    if modifier & 0x01 != 0 {
        modifiers.push("Shift".to_string());
    }
    if modifier & 0x02 != 0 {
        modifiers.push("Ctrl".to_string());
    }
    if modifier & 0x04 != 0 {
        modifiers.push("Alt".to_string());
    }
    let unknown_bits = modifier & !0x07;
    if unknown_bits != 0 {
        // Keep each unknown bit as its own modifier so the chord stays
        // distinct from the known-modifier chord on the same key.
        for bit in (0..8)
            .map(|shift| 1u8 << shift)
            .filter(|bit| unknown_bits & bit != 0)
        {
            modifiers.push(format!("unknown0x{bit:02x}"));
        }
        notes.push(format!(
            "unknown modifier bits 0x{unknown_bits:02x} kept as separate modifiers"
        ));
    }
    let modifier_refs: Vec<&str> = modifiers.iter().map(String::as_str).collect();
    Ok(Some(FfxivKey {
        chord: Chord::from_parts(&modifier_refs, &trigger),
        note: (!notes.is_empty()).then(|| notes.join("; ")),
    }))
}

fn ffxiv_trigger(vk: u8) -> Option<&'static str> {
    Some(match vk {
        0x08 => "backspace",
        0x09 => "tab",
        0x0D => "return",
        0x13 => "pause",
        0x1B => "escape",
        0x20 => "space",
        0x21 => "pageup",
        0x22 => "pagedown",
        0x23 => "end",
        0x24 => "home",
        0x25 => "left",
        0x26 => "up",
        0x27 => "right",
        0x28 => "down",
        0x2C => "print",
        0x2D => "insert",
        0x2E => "delete",
        0x30 => "0",
        0x31 => "1",
        0x32 => "2",
        0x33 => "3",
        0x34 => "4",
        0x35 => "5",
        0x36 => "6",
        0x37 => "7",
        0x38 => "8",
        0x39 => "9",
        0x41 => "a",
        0x42 => "b",
        0x43 => "c",
        0x44 => "d",
        0x45 => "e",
        0x46 => "f",
        0x47 => "g",
        0x48 => "h",
        0x49 => "i",
        0x4A => "j",
        0x4B => "k",
        0x4C => "l",
        0x4D => "m",
        0x4E => "n",
        0x4F => "o",
        0x50 => "p",
        0x51 => "q",
        0x52 => "r",
        0x53 => "s",
        0x54 => "t",
        0x55 => "u",
        0x56 => "v",
        0x57 => "w",
        0x58 => "x",
        0x59 => "y",
        0x5A => "z",
        0x60 => "numpad0",
        0x61 => "numpad1",
        0x62 => "numpad2",
        0x63 => "numpad3",
        0x64 => "numpad4",
        0x65 => "numpad5",
        0x66 => "numpad6",
        0x67 => "numpad7",
        0x68 => "numpad8",
        0x69 => "numpad9",
        0x6A => "numpad_multiply",
        0x6B => "numpad_add",
        0x6D => "numpad_subtract",
        0x6E => "numpad_decimal",
        0x6F => "numpad_divide",
        0x70 => "f1",
        0x71 => "f2",
        0x72 => "f3",
        0x73 => "f4",
        0x74 => "f5",
        0x75 => "f6",
        0x76 => "f7",
        0x77 => "f8",
        0x78 => "f9",
        0x79 => "f10",
        0x7A => "f11",
        0x7B => "f12",
        0x90 => "num_lock",
        0x91 => "scroll_lock",
        0xBA => "semicolon",
        0xBB => "equal",
        0xBC => "comma",
        0xBD => "minus",
        0xBE => "period",
        0xBF => "slash",
        0xC0 => "grave",
        0xDB => "bracketleft",
        0xDC => "backslash",
        0xDD => "bracketright",
        0xDE => "apostrophe",
        0xA0 => "shift_l",
        0xA1 => "shift_r",
        0xA2 => "control_l",
        0xA3 => "control_r",
        0xA4 => "alt_l",
        0xA5 => "alt_r",
        _ => return None,
    })
}
