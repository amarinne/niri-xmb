//! D8 on-screen keyboard for free text.
//!
//! A pad has no physical keyboard, so pad confirm on a free-text stop opens
//! this modal (F9 opens it from the keyboard). It owns the verbs while open,
//! like the F10 menu. Each key edits the field at once, the same way a native
//! text box does, so validation shows under the field while typing.

use crate::focus::{FocusPosition, FocusRegion};
use crate::*;
use eframe::egui;
use egui::{Align2, Stroke, Vec2};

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

/// Character rows, then the control row. Paths, names and device ids need
/// letters, digits and a few separators.
const CHAR_ROWS: [&str; 4] = ["1234567890-_", "qwertyuiop.", "asdfghjkl/", "zxcvbnm~:,"];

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

/// Open keyboard: what it edits, where the selection sits, and Shift.
#[derive(Clone, Debug)]
pub(crate) struct OskState {
    pub target: OskTarget,
    pub row: usize,
    pub col: usize,
    pub shift: bool,
}

impl StudioApp {
    /// The target of the focused Content stop, when it is a free-text box.
    fn osk_target_at_focus(&self) -> Option<OskTarget> {
        let Some(FocusPosition(FocusRegion::Content, index)) = self.focus.current() else {
            return None;
        };
        self.text_stops
            .iter()
            .find(|(stop, _)| *stop == index)
            .map(|(_, target)| target.clone())
    }

    /// F9: open the keyboard on the focused text stop, the colour editor on
    /// a colour stop, or close whichever is open.
    pub(crate) fn toggle_editor(&mut self) {
        if self.osk.take().is_some() || self.colour_edit.take().is_some() {
            return;
        }
        self.open_editor_at_focus();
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
        // Start on a letter row so the first move lands somewhere useful.
        self.osk = Some(OskState {
            target,
            row: 1,
            col: 0,
            shift: false,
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
        }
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
        let mut value = self.osk_value(&state.target);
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
        let current = self.osk_value(&state.target);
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
                ui.label(
                    RichText::new(format!("{current}|"))
                        .monospace()
                        .size(13.0)
                        .color(TEXT),
                );
                ui.add_space(4.0);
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
        for needed in "abcdefghijklmnopqrstuvwxyz0123456789-_./~:".chars() {
            assert!(chars.contains(&needed), "missing key {needed}");
        }
    }
}
