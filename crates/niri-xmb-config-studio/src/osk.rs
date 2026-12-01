//! D8 on-screen keyboard for free text.
//!
//! A pad has no physical keyboard, so pad confirm on a free-text field opens
//! this modal. It owns the verbs while open, like the main menu. Each key edits the field at once, the same way a native
//! text box does, so validation shows under the field while typing.

use crate::StudioApp;
use crate::model::{get_path, set_json_path};
use crate::style::{BORDER, FIELD_BG, PANEL, TEXT};
use eframe::egui;
use egui::{Align2, RichText, Stroke, Vec2};
use serde_json::Value;

/// The text a keyboard edit lands in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum OskTarget {
    /// A text field backed by a model path.
    Model(String),
    /// Comma-separated keyboard or gamepad popup inputs.
    PopupInputs(String),
    /// The config path box in the command bar.
    ConfigPath,
    /// The Keyboard page filter box.
    KeymapSearch,
    /// The Buttons dock search box.
    DockSearch,
    /// Any other egui text box: keys type into it as native text events
    /// while it holds focus.
    Native(egui::Id),
}

/// One key of the grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum OskKey {
    Char(char),
    Shift,
    Space,
    Backspace,
    Clear,
    Done,
}

impl OskKey {
    fn label(self, shift: bool) -> String {
        match self {
            OskKey::Char(ch) if shift => ch.to_ascii_uppercase().to_string(),
            OskKey::Char(ch) => ch.to_string(),
            OskKey::Shift => "Shift".to_string(),
            OskKey::Space => "Space".to_string(),
            OskKey::Backspace => "Backspace".to_string(),
            OskKey::Clear => "Clear".to_string(),
            OskKey::Done => "Done".to_string(),
        }
    }
}

/// Character rows, then the control row. Paths, names, colours, chords and
/// device ids need letters, digits and common separators.
const CHAR_ROWS: [&str; 4] = ["1234567890-_", "qwertyuiop.", "asdfghjkl/", "zxcvbnm~:,+#"];

/// The grid, top to bottom.
pub(crate) fn osk_rows() -> Vec<Vec<OskKey>> {
    let mut rows: Vec<Vec<OskKey>> = CHAR_ROWS
        .iter()
        .map(|row| row.chars().map(OskKey::Char).collect())
        .collect();
    rows.push(vec![
        OskKey::Shift,
        OskKey::Space,
        OskKey::Backspace,
        OskKey::Clear,
        OskKey::Done,
    ]);
    rows
}

/// Open keyboard: what it edits, where the selection sits, Shift, and an
/// optional raw draft string for split-on-comma targets like `PopupInputs`.
#[derive(Clone, Debug)]
pub(crate) struct OskState {
    pub target: OskTarget,
    pub row: usize,
    pub col: usize,
    pub shift: bool,
    pub draft: Option<String>,
}

impl StudioApp {
    /// The target of the focused Content stop, when it is a free-text box.
    fn osk_target_at_focus(&self) -> Option<OskTarget> {
        let index = self.focused_stop()?;
        self.text_stops
            .iter()
            .find(|(stop, _)| *stop == index)
            .map(|(_, target)| target.clone())
            .or_else(|| {
                let node = self.focus.current()?;
                (node.field_kind() == Some(crate::focus::FieldKind::Text))
                    .then_some(OskTarget::Native(node.id))
            })
    }

    /// Open the colour editor on a focused colour stop or the keyboard on a
    /// focused free-text stop. Returns whether one opened.
    pub(crate) fn open_editor_at_focus(&mut self) -> bool {
        if let Some(path) = self.colour_target_at_focus() {
            self.colour_edit = Some(crate::colour_editor::ColourEditState {
                path,
                row: 0,
                swatch: 0,
            });
            return true;
        }
        let Some(target) = self.osk_target_at_focus() else {
            return false;
        };
        let draft = matches!(target, OskTarget::PopupInputs(_)).then(|| self.osk_value(&target));
        // Start on a letter row so the first move lands somewhere useful.
        self.osk = Some(OskState {
            target,
            row: 1,
            col: 0,
            shift: false,
            draft,
        });
        true
    }

    fn osk_value(&self, target: &OskTarget) -> String {
        match target {
            OskTarget::Model(path) => get_path(&self.model, path)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            OskTarget::PopupInputs(path) => crate::bindings::popup::display_value(
                get_path(&self.model, path).unwrap_or(&Value::Null),
            ),
            OskTarget::ConfigPath => self.config_path.clone(),
            OskTarget::KeymapSearch => self.keymap_search.clone(),
            OskTarget::DockSearch => self.buttons.search.clone(),
            OskTarget::Native(_) => String::new(),
        }
    }

    fn osk_preview(&self, state: &OskState) -> Option<String> {
        match &state.target {
            OskTarget::Native(_) => None,
            OskTarget::PopupInputs(_) => Some(
                state
                    .draft
                    .clone()
                    .unwrap_or_else(|| self.osk_value(&state.target)),
            ),
            target => Some(self.osk_value(target)),
        }
    }

    fn osk_set(&mut self, target: &OskTarget, value: String) {
        match target {
            OskTarget::Model(path) => self.set_text_path(path, value),
            OskTarget::PopupInputs(path) => set_json_path(
                &mut self.model,
                path,
                crate::bindings::popup::input_list(&value),
            ),
            OskTarget::ConfigPath => self.config_path = value,
            OskTarget::KeymapSearch => self.keymap_search = value,
            OskTarget::DockSearch => self.buttons.search = value,
            OskTarget::Native(_) => {}
        }
    }

    /// A key for a native text box, as the events a keyboard would send. The
    /// box holds focus while the keyboard is open (`keep_osk_focus`).
    fn osk_native(&mut self, key: OskKey, shift: bool) {
        let press = |key: egui::Key, modifiers: egui::Modifiers| {
            [true, false].map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            })
        };
        match key {
            OskKey::Char(ch) => {
                let ch = if shift { ch.to_ascii_uppercase() } else { ch };
                self.native_replay.push(egui::Event::Text(ch.to_string()));
            }
            OskKey::Space => self.native_replay.push(egui::Event::Text(" ".into())),
            OskKey::Backspace => self
                .native_replay
                .extend(press(egui::Key::Backspace, egui::Modifiers::NONE)),
            OskKey::Clear => {
                self.native_replay
                    .extend(press(egui::Key::A, egui::Modifiers::COMMAND));
                self.native_replay
                    .extend(press(egui::Key::Backspace, egui::Modifiers::NONE));
            }
            OskKey::Shift | OskKey::Done => {}
        }
    }

    /// Keep native focus on the box a native-target keyboard types into,
    /// and drop it once the keyboard closes. Runs before the build.
    pub(crate) fn keep_osk_focus(&mut self, ctx: &egui::Context) {
        let target = match &self.osk {
            Some(OskState {
                target: OskTarget::Native(id),
                ..
            }) => Some(*id),
            _ => None,
        };
        if let Some(id) = target {
            ctx.memory_mut(|memory| memory.request_focus(id));
        } else if let Some(id) = self.osk_native_focus
            && ctx.memory(|memory| memory.has_focus(id))
        {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
        self.osk_native_focus = target;
    }

    /// Move the selection one key, wrapping inside the row; vertical moves
    /// keep the column when the next row is long enough.
    pub(crate) fn osk_move(&mut self, dx: isize, dy: isize) {
        let rows = osk_rows();
        let Some(state) = self.osk.as_mut() else {
            return;
        };
        if dy != 0 {
            let len = rows.len() as isize;
            state.row = (state.row as isize + dy).rem_euclid(len) as usize;
            state.col = state.col.min(rows[state.row].len() - 1);
        }
        if dx != 0 {
            let len = rows[state.row].len() as isize;
            state.col = (state.col as isize + dx).rem_euclid(len) as usize;
        }
    }

    /// Press the selected key.
    pub(crate) fn osk_activate(&mut self) {
        let rows = osk_rows();
        let Some(state) = self.osk.clone() else {
            return;
        };
        self.osk_press(rows[state.row][state.col]);
    }

    pub(crate) fn osk_press(&mut self, key: OskKey) {
        let Some(state) = self.osk.clone() else {
            return;
        };
        if let OskTarget::Native(_) = state.target
            && !matches!(key, OskKey::Shift | OskKey::Done)
        {
            self.osk_native(key, state.shift);
            if let (OskKey::Char(_), Some(open)) = (key, self.osk.as_mut()) {
                open.shift = false;
            }
            return;
        }
        let mut value = if matches!(state.target, OskTarget::PopupInputs(_)) {
            state
                .draft
                .clone()
                .unwrap_or_else(|| self.osk_value(&state.target))
        } else {
            self.osk_value(&state.target)
        };
        match key {
            OskKey::Char(ch) => {
                value.push(if state.shift {
                    ch.to_ascii_uppercase()
                } else {
                    ch
                });
                // Shift is one-shot, like a phone keyboard.
                if let Some(open) = self.osk.as_mut() {
                    open.shift = false;
                }
            }
            OskKey::Space => value.push(' '),
            OskKey::Backspace => {
                value.pop();
            }
            OskKey::Clear => value.clear(),
            OskKey::Shift => {
                if let Some(open) = self.osk.as_mut() {
                    open.shift = !open.shift;
                }
                return;
            }
            OskKey::Done => {
                self.osk = None;
                return;
            }
        }
        if matches!(state.target, OskTarget::PopupInputs(_))
            && let Some(open) = self.osk.as_mut()
        {
            open.draft = Some(value.clone());
        }
        self.osk_set(&state.target, value);
    }

    /// The keyboard window. A click outside it closes it, judged by last
    /// frame's rect so the opening click never counts.
    pub(crate) fn osk_window(&mut self, ctx: &egui::Context) {
        let Some(state) = self.osk.clone() else {
            return;
        };
        if ctx.input(|input| {
            input.pointer.primary_clicked()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !self.osk_rect.contains(pos))
        }) {
            self.osk = None;
            return;
        }
        let rows = osk_rows();
        let current = self.osk_preview(&state);
        let mut pressed = None;
        let response = egui::Window::new("on-screen-keyboard")
            .anchor(Align2::CENTER_BOTTOM, [0.0, -40.0])
            .resizable(false)
            .collapsible(false)
            .title_bar(false)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ctx, |ui| {
                if let Some(current) = &current {
                    ui.label(
                        RichText::new(format!("{current}|"))
                            .monospace()
                            .size(13.0)
                            .color(TEXT),
                    );
                    ui.add_space(4.0);
                }
                for (row_index, row) in rows.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                        for (col_index, key) in row.iter().enumerate() {
                            let selected = state.row == row_index && state.col == col_index;
                            let lit = *key == OskKey::Shift && state.shift;
                            let width = match key {
                                OskKey::Char(_) => 30.0,
                                OskKey::Space => 120.0,
                                _ => 76.0,
                            };
                            let label = key.label(state.shift);
                            let button = if selected || lit {
                                egui::Button::selectable(true, label)
                            } else {
                                egui::Button::new(label)
                                    .fill(FIELD_BG)
                                    .stroke(Stroke::new(1.0_f32, BORDER))
                            }
                            .min_size(Vec2::new(width, 28.0));
                            let response = ui.add(button);
                            if response.clicked() {
                                pressed = Some((row_index, col_index, *key));
                            }
                        }
                    });
                }
            });
        if let Some(response) = response {
            self.osk_rect = response.response.rect;
        }
        if let Some((row, col, key)) = pressed {
            if let Some(open) = self.osk.as_mut() {
                open.row = row;
                open.col = col;
            }
            self.osk_press(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_rows_are_non_empty_and_end_with_controls() {
        let rows = osk_rows();
        assert!(rows.iter().all(|row| !row.is_empty()));
        assert_eq!(
            rows.last().expect("control row"),
            &vec![
                OskKey::Shift,
                OskKey::Space,
                OskKey::Backspace,
                OskKey::Clear,
                OskKey::Done
            ]
        );
    }

    #[test]
    fn every_character_a_path_needs_has_a_key() {
        let chars: Vec<char> = osk_rows()
            .iter()
            .flatten()
            .filter_map(|key| match key {
                OskKey::Char(ch) => Some(*ch),
                _ => None,
            })
            .collect();
        for needed in "abcdefghijklmnopqrstuvwxyz0123456789-_./~:,+#".chars() {
            assert!(chars.contains(&needed), "missing key {needed}");
        }
    }

    #[test]
    fn popup_inputs_osk_backspace_passes_comma_delimiter_and_native_hides_blank_preview() {
        let config = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config/niri-xmb.toml.example"
        ));
        let mut harness = egui_kittest::Harness::builder()
            .with_size([1200.0, 900.0])
            .build_eframe(|cc| StudioApp::new(cc, config, crate::journey::daemon_binary()));
        harness.step();
        let app = harness.state_mut();
        let path = "gamepad.popup.up.keys";
        set_json_path(&mut app.model, path, serde_json::json!(["Up", "w"]));
        app.osk = Some(OskState {
            target: OskTarget::PopupInputs(path.to_string()),
            row: 1,
            col: 0,
            shift: false,
            draft: Some("Up, w".to_string()),
        });

        // Backspace through 'w', ' ', ',', 'p', 'U' without getting trapped at ", ".
        for expected_draft in ["Up, ", "Up,", "Up", "U", ""] {
            app.osk_press(OskKey::Backspace);
            let draft = app
                .osk
                .as_ref()
                .and_then(|state| state.draft.as_deref())
                .unwrap();
            assert_eq!(draft, expected_draft);
        }
        assert_eq!(get_path(&app.model, path), Some(&serde_json::json!([])));

        let native = OskState {
            target: OskTarget::Native(egui::Id::new("native-test")),
            row: 1,
            col: 0,
            shift: false,
            draft: None,
        };
        assert_eq!(app.osk_preview(&native), None);
    }
}
