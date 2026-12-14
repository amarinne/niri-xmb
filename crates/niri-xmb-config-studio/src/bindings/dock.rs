//! Dock picker visuals: a mouse, a miniature keyboard, and the fixed
//! desktop groups. Every item is clickable, draggable onto a controller
//! button, and a drop target for a dragged button.

mod mouse;

use super::*;
use crate::keymap;
use crate::widgets::{DragAction, DragButton};
use egui::{Color32, Pos2};
use mouse::{MOUSE_WIDTH, mouse_visual};

/// A pick in the dock: assign an action to the button the dock is editing,
/// or assign it to another button dropped onto the item.
pub(super) enum DockPick {
    /// A primary click: show where the action is used, change nothing.
    Explore(String),
    /// A right click: set the action on the button the dock is editing.
    Assign(String),
    AssignTo {
        code: String,
        action: String,
    },
}

impl StudioApp {
    /// The inspector line inside the dock: this control's action in every
    /// situation, then a reset for the control.
    pub(super) fn dock_inspector(&mut self, ui: &mut Ui, code: &str, situation: &Situation) {
        let face = button_face_label(self.template, code);
        let parts = inspector_parts(&self.model, self.template, code);
        let explored = self.buttons.explored.as_ref().map(|action| {
            let users = BUTTONS
                .iter()
                .filter(|(button, _)| {
                    current_action(&self.model, situation, button).as_deref() == Some(action)
                })
                .map(|(button, _)| button_face_label(self.template, button))
                .collect::<Vec<_>>();
            let scope = situation.label(self.template, &self.model);
            if users.is_empty() {
                format!("{}: not bound in {scope}", action_label(action))
            } else {
                format!(
                    "{}: bound to {} in {scope}",
                    action_label(action),
                    users.join(", ")
                )
            }
        });
        let held = pedal_role(&self.model, code);
        let mut assign = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(text) = &explored {
                ui.label(RichText::new(text).size(10.0).color(TEXT));
                ui.label(RichText::new("·").size(9.5).color(TEXT_DIM));
            }
            ui.label(RichText::new(face).size(10.5).strong().color(ACCENT));
            for part in &parts {
                ui.label(RichText::new(part).size(9.5).color(TEXT_MUTED));
            }
            // The one place a pedal input is chosen; the Analog page only
            // shows the result. A pedal always names an input, so the held
            // role has no "off": giving it to another control moves it there.
            ui.label(RichText::new("Speed Pedal").size(9.5).color(TEXT_MUTED));
            for (key, role) in PEDAL_KEYS {
                let active = held == Some(role);
                let chip = chip_button(ui, role, active);
                let chip = if active {
                    chip
                } else {
                    chip.on_hover_text(format!("Move {role} here"))
                };
                self.note_content(&chip);
                record_pick_rect(ui.ctx(), &format!("dock:pedal:{key}"), chip.rect);
                if chip.clicked() && !active {
                    assign = Some(key);
                }
            }
        });
        if let Some(key) = assign {
            assign_pedal(&mut self.model, code, key);
        }
    }
}

/// Temp-data id of the action the dock is exploring, so every item can ring it.
pub(super) fn explored_id() -> egui::Id {
    egui::Id::new("niri-xmb-dock-explored-action")
}

/// Keep the first pick of a frame; later draws in the same frame are inert.
fn merge_pick(slot: &mut Option<DockPick>, candidate: Option<DockPick>) {
    if slot.is_none() {
        *slot = candidate;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

impl Arrow {
    fn direction(self) -> Vec2 {
        match self {
            Self::Up => Vec2::new(0.0, -1.0),
            Self::Down => Vec2::new(0.0, 1.0),
            Self::Left => Vec2::new(-1.0, 0.0),
            Self::Right => Vec2::new(1.0, 0.0),
        }
    }
}

/// An item's painted face: text, a triangle arrow, or a pack icon plus
/// its label. The icon action id resolves through the versioned pack in
/// `super::icons`, the single source of truth for these glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark<'a> {
    Text(&'a str),
    Arrow(Arrow),
    Icon(&'a str, &'a str),
}

/// Chevron used by the mouse zones, where the direction is a button itself.
fn paint_arrow(painter: &egui::Painter, rect: Rect, arrow: Arrow, color: Color32) {
    crate::widgets::icons::paint_chevron(
        painter,
        rect.center(),
        arrow.direction(),
        rect.size().min_elem() * 0.5,
        color,
    );
}

/// Paint details that differ between a chip and a zone of a visual layout.
struct PickStyle<'a> {
    font: f32,
    boxed: bool,
    radius: f32,
    tooltip: &'a str,
}

/// Paint one pickable item over `rect` and report a click or a button drop.
fn paint_pick(
    ui: &mut Ui,
    rect: Rect,
    response: &egui::Response,
    action: &str,
    mark: Mark<'_>,
    current: bool,
    style: PickStyle<'_>,
) -> Option<DockPick> {
    response.dnd_set_drag_payload(DragAction(action.to_string()));
    let dropped = response
        .dnd_release_payload::<DragButton>()
        .map(|button| DockPick::AssignTo {
            code: button.0.clone(),
            action: action.to_string(),
        });
    let drop_hover = egui::DragAndDrop::payload::<DragButton>(ui.ctx()).is_some()
        && ui
            .ctx()
            .pointer_interact_pos()
            .is_some_and(|pos| rect.contains(pos));
    let explored = ui
        .ctx()
        .data(|data| data.get_temp::<String>(explored_id()))
        .is_some_and(|explored| explored == action);
    let active = current || drop_hover || response.hovered() || explored;
    let painter = ui.painter_at(rect);
    let fill = if current || drop_hover {
        crate::style::with_alpha(crate::style::ACCENT, 60)
    } else if explored {
        crate::style::with_alpha(crate::style::ACCENT, 30)
    } else if response.hovered() {
        crate::style::with_alpha(crate::style::ACCENT, 18)
    } else if style.boxed {
        crate::style::CONTROL_BG
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if current || drop_hover {
        Stroke::new(2.0_f32, ACCENT)
    } else if explored {
        Stroke::new(1.5_f32, crate::style::TEXT_BRIGHT)
    } else if response.hovered() {
        Stroke::new(1.0_f32, crate::style::CONTROL_BORDER_MUTED)
    } else if style.boxed {
        Stroke::new(1.0_f32, BORDER)
    } else {
        Stroke::NONE
    };
    if style.boxed || active {
        painter.rect(rect, style.radius, fill, stroke, StrokeKind::Inside);
    }
    record_pick_rect(ui.ctx(), &format!("dock:{action}"), rect);
    let text_color = if current { crate::style::WHITE } else { TEXT };
    match mark {
        Mark::Text(label) => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(style.font),
                text_color,
            );
        }
        Mark::Arrow(arrow) => {
            let color = if current || drop_hover {
                crate::style::WHITE
            } else if response.hovered() || explored {
                TEXT
            } else {
                TEXT_MUTED
            };
            paint_arrow(&painter, rect, arrow, color);
        }
        Mark::Icon(action_id, label) => {
            let icon_rect = Rect::from_min_size(
                Pos2::new(
                    rect.left() + 7.0,
                    rect.center().y - super::icons::ICON_BOX * 0.5,
                ),
                Vec2::splat(super::icons::ICON_BOX),
            );
            super::icons::paint(&painter, icon_rect, action_id, text_color);
            painter.text(
                Pos2::new(icon_rect.right() + 5.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(style.font),
                text_color,
            );
        }
    }
    let response = if style.tooltip.is_empty() {
        response.clone()
    } else {
        response.clone().on_hover_text(style.tooltip)
    };
    if dropped.is_some() {
        dropped
    } else if response.secondary_clicked() {
        Some(DockPick::Assign(action.to_string()))
    } else if response.clicked() {
        Some(DockPick::Explore(action.to_string()))
    } else {
        None
    }
}

/// One pickable item in a flowing layout.
fn chip_pick(
    ui: &mut Ui,
    action: &str,
    label: &str,
    current: &str,
    width: f32,
) -> Option<DockPick> {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click_and_drag());
    paint_pick(
        ui,
        rect,
        &response,
        action,
        Mark::Text(label),
        action == current,
        PickStyle {
            font: 9.0,
            boxed: true,
            radius: 3.0,
            tooltip: "",
        },
    )
}

/// One pickable chip with a pack icon on its left.
fn icon_chip_pick(
    ui: &mut Ui,
    action: &str,
    label: &str,
    current: &str,
    width: f32,
) -> Option<DockPick> {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click_and_drag());
    paint_pick(
        ui,
        rect,
        &response,
        action,
        Mark::Icon(action, label),
        action == current,
        PickStyle {
            font: 9.0,
            boxed: true,
            radius: 3.0,
            tooltip: "",
        },
    )
}

/// One pickable zone of a visual layout (mouse body, keyboard cap).
fn zone_pick(
    ui: &mut Ui,
    id: &str,
    rect: Rect,
    action: &str,
    mark: Mark<'_>,
    current: &str,
    style: PickStyle<'_>,
) -> Option<DockPick> {
    let response = ui.interact(
        rect,
        ui.id().with(("dock-zone", id)),
        Sense::click_and_drag(),
    );
    paint_pick(ui, rect, &response, action, mark, action == current, style)
}

fn panel_box(ui: &mut Ui, rect: Rect, title: &str) {
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        5.0,
        crate::style::SURFACE_RAISED,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    if !title.is_empty() {
        painter.text(
            Pos2::new(rect.left() + 8.0, rect.top() + 6.0),
            egui::Align2::LEFT_TOP,
            title,
            egui::FontId::proportional(8.5),
            TEXT_DIM,
        );
    }
}

/// One cap of the dock's miniature ANSI board. Empty ids are layout gaps.
#[derive(Clone, Debug)]
pub(super) struct DockKey {
    pub id: &'static str,
    pub label: String,
    pub action: Option<&'static str>,
    pub units: u8,
    pub tall: u8,
}

/// The dock's own key action for a layout id. Every key on the shared ANSI
/// board resolves to its evdev `key.*` action.
fn dock_key_action(id: &str) -> Option<&'static str> {
    let action = match id {
        "escape" => "key.esc",
        "print" => "key.sysrq",
        "bracketleft" => "key.leftbrace",
        "bracketright" => "key.rightbrace",
        "quote" => "key.apostrophe",
        "return" => "key.enter",
        "shiftleft" => "key.leftshift",
        "period" => "key.dot",
        "shiftright" => "key.rightshift",
        "ctrlleft" => "key.leftctrl",
        "superleft" => "key.leftmeta",
        "altleft" => "key.leftalt",
        "altright" => "key.rightalt",
        "superright" => "key.rightmeta",
        "menu" => "key.compose",
        "ctrlright" => "key.rightctrl",
        "kpdivide" => "key.kpslash",
        "kpmultiply" => "key.kpasterisk",
        "kpdecimal" => "key.kpdot",
        other => {
            return KEY_ACTIONS
                .iter()
                .copied()
                .find(|action| action.strip_prefix("key.") == Some(other));
        }
    };
    KEY_ACTIONS.contains(&action).then_some(action)
}

/// Compact cap label for the miniature dock keyboard. Most keys use the shared
/// `keymap::key_label`; only 5-character labels on 1u caps shorten so they stay
/// readable without clipping or touching adjacent keys.
fn dock_cap_label(id: &str) -> String {
    match id {
        "print" => "PRT".to_string(),
        "scrolllock" => "SLK".to_string(),
        "pause" => "PAU".to_string(),
        "kpenter" => "ENT".to_string(),
        other => keymap::key_label(other),
    }
}

/// Extra search keywords so users can find keys by common cap abbreviations
/// or everyday names (such as `pgup`, `prtsc`, `numpad`, `period`, `bracket`).
fn key_search_aliases(action: &str) -> &'static str {
    match action {
        "key.sysrq" => "prtsc print screen",
        "key.scrolllock" => "scrlk",
        "key.pause" => "break",
        "key.grave" => "backtick tilde",
        "key.backspace" => "bksp",
        "key.insert" => "ins",
        "key.pageup" => "pgup",
        "key.delete" => "del",
        "key.pagedown" => "pgdn",
        "key.capslock" => "caps",
        "key.numlock" => "num numpad keypad",
        "key.leftbrace" => "bracketleft open bracket",
        "key.rightbrace" => "bracketright close bracket",
        "key.apostrophe" => "quote single",
        "key.dot" => "period",
        "key.compose" => "menu application context",
        "key.kpslash" => "numpad keypad divide",
        "key.kpasterisk" => "numpad keypad multiply",
        "key.kpminus" => "numpad keypad subtract",
        "key.kpplus" => "numpad keypad add",
        "key.kpenter" => "numpad keypad return",
        "key.kpdot" => "numpad keypad decimal period",
        other if other.starts_with("key.kp") => "numpad keypad",
        _ => "",
    }
}

/// Every dock key action the shared ANSI layout can carry, in layout order.
/// The test compares this with `KEY_ACTIONS` so a missing entry cannot hide
/// in the appended fallback row.
#[cfg(test)]
pub(super) fn layout_key_actions() -> Vec<&'static str> {
    keymap::ANSI_ROWS
        .iter()
        .flat_map(|row| row.iter())
        .filter_map(|(id, _)| dock_key_action(id))
        .collect()
}

/// The miniature keyboard's rows, taken from the shared full-size ANSI layout
/// (including the numeric keypad) so it matches the Keyboard page. Together
/// they carry every key action exactly once; any action missing from the layout
/// is appended as a final cap row rather than dropped.
pub(super) fn keyboard_rows() -> Vec<Vec<DockKey>> {
    let mut rows: Vec<Vec<DockKey>> = Vec::new();
    let mut present = std::collections::BTreeSet::new();
    for row in keymap::ANSI_ROWS {
        let caps = row
            .iter()
            .map(|(id, units)| {
                let action = (!id.is_empty()).then(|| dock_key_action(id)).flatten();
                if let Some(action) = action {
                    present.insert(action);
                }
                DockKey {
                    id,
                    label: if id.is_empty() {
                        String::new()
                    } else {
                        dock_cap_label(id)
                    },
                    action,
                    units: *units,
                    tall: keymap::TALL_KEYS
                        .iter()
                        .find(|(key, _)| key == id)
                        .map_or(1, |(_, rows)| *rows),
                }
            })
            .collect();
        rows.push(caps);
    }
    let leftovers = KEY_ACTIONS
        .iter()
        .copied()
        .filter(|action| !present.contains(action))
        .collect::<Vec<_>>();
    if !leftovers.is_empty() {
        rows.push(
            leftovers
                .into_iter()
                .map(|action| DockKey {
                    id: action,
                    label: action_label(action),
                    action: Some(action),
                    units: 4,
                    tall: 1,
                })
                .collect(),
        );
    }
    rows
}

/// The dock uses the same square 1u geometry as the Keyboard page.
fn keyboard_min_width(_ui: &Ui, rows: &[Vec<DockKey>]) -> f32 {
    keyboard_columns(rows) * 16.0 + 20.0
}

fn keyboard_columns(rows: &[Vec<DockKey>]) -> f32 {
    rows.iter()
        .map(|row| row.iter().map(|key| f32::from(key.units) / 4.0).sum())
        .fold(0.0_f32, f32::max)
}

fn fit_cap_font(ui: &Ui, label: &str, cap_width: f32, cell: f32) -> f32 {
    let base = (cell * 0.36).clamp(5.0, 12.5);
    if label.is_empty() {
        return base;
    }
    let measured = ui
        .painter()
        .layout_no_wrap(label.to_string(), egui::FontId::proportional(base), TEXT)
        .size()
        .x;
    let max_width = (cap_width - 3.0).max(1.0);
    if measured > max_width {
        (base * max_width / measured).clamp(4.0, base)
    } else {
        base
    }
}

fn keyboard_visual(
    ui: &mut Ui,
    width: f32,
    avail_height: f32,
    current: &str,
    mods: &mut Vec<&'static str>,
) -> Option<DockPick> {
    let rows = keyboard_rows();
    let cols = keyboard_columns(&rows).max(1.0);
    let cell_w = (width.min(900.0) - 20.0) / cols;
    let cell_h = (avail_height - 34.0) / rows.len().max(1) as f32;
    let cell = cell_w.min(cell_h).clamp(16.0, 28.0);
    let board_w = (cols * cell + 20.0).min(width);
    keyboard_visual_rows(ui, board_w, current, &rows, mods)
}

fn keyboard_visual_rows(
    ui: &mut Ui,
    width: f32,
    current: &str,
    rows: &[Vec<DockKey>],
    mods: &mut Vec<&'static str>,
) -> Option<DockPick> {
    const PAD: f32 = 4.0;
    let columns = keyboard_columns(rows);
    let cell = ((width - 20.0) / columns.max(1.0)).max(1.0);
    let height = rows.len() as f32 * cell + 34.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    panel_box(ui, rect, "");
    record_pick_rect(ui.ctx(), "keyboard-board", rect);
    super::key_mods::modifier_toggles(
        ui,
        Rect::from_min_max(
            Pos2::new(rect.left() + 8.0, rect.top() + 3.0),
            Pos2::new(rect.right() - 6.0, rect.top() + 18.0),
        ),
        mods,
    );
    let board = Rect::from_min_max(
        Pos2::new(rect.left() + 6.0, rect.top() + 20.0),
        Pos2::new(rect.right() - 6.0, rect.bottom() - 6.0),
    );
    let painter = ui.painter_at(rect);
    painter.rect(
        board,
        6.0,
        crate::style::SURFACE_WELL,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let columns = columns * 4.0;
    let unit = cell / 4.0;
    let mut picked = None;
    for (row_index, row) in rows.iter().enumerate() {
        let row_units: f32 = row.iter().map(|key| key.units as f32).sum();
        let mut x = board.left() + PAD + (columns - row_units) * unit * 0.5;
        let y = board.top() + PAD + row_index as f32 * cell;
        for key in row {
            let cap_width = key.units as f32 * unit;
            if key.id.is_empty() {
                x += cap_width;
                continue;
            }
            let cap = crate::widgets::key_cap(Pos2::new(x, y), cell, key.units, key.tall);
            match key.action {
                Some(action) => {
                    let action = super::key_mods::with_modifiers(mods, action);
                    let action = action.as_str();
                    let font = fit_cap_font(ui, &key.label, cap.width(), cell);
                    let full = action_label(action);
                    let tooltip = if full.eq_ignore_ascii_case(&key.label) {
                        ""
                    } else {
                        full.as_str()
                    };
                    merge_pick(
                        &mut picked,
                        zone_pick(
                            ui,
                            &format!("{}-{row_index}", key.id),
                            cap,
                            action,
                            match key.id {
                                "up" => Mark::Arrow(Arrow::Up),
                                "down" => Mark::Arrow(Arrow::Down),
                                "left" => Mark::Arrow(Arrow::Left),
                                "right" => Mark::Arrow(Arrow::Right),
                                _ => Mark::Text(&key.label),
                            },
                            current,
                            PickStyle {
                                font,
                                boxed: true,
                                radius: 2.0,
                                tooltip,
                            },
                        ),
                    );
                }
                None => {
                    painter.rect_filled(cap, 2.0, crate::style::SURFACE_TRAY);
                    painter.rect_stroke(
                        cap,
                        2.0,
                        Stroke::new(1.0_f32, crate::style::SURFACE_TRAY_BORDER),
                        StrokeKind::Inside,
                    );
                    if !key.label.is_empty() {
                        let font = (cell * 0.34)
                            .min(
                                (cap.width() - 4.0)
                                    / (key.label.chars().count().max(1) as f32 * 0.62),
                            )
                            .clamp(6.0, 10.0);
                        painter.text(
                            cap.center(),
                            egui::Align2::CENTER_CENTER,
                            &key.label,
                            egui::FontId::monospace(font),
                            TEXT_DIM,
                        );
                    }
                }
            }
            x += cap_width;
        }
    }
    picked
}

fn chip_width(ui: &Ui, label: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(label.to_string(), egui::FontId::proportional(9.0), TEXT)
        .size()
        .x
        + 18.0
}

/// Width one Desktop / Niri chip needs, icon included. The groups and the
/// panel use it so the dock sizes to its content instead of the page.
fn action_chip_width(ui: &Ui, action: &str, label: &str) -> f32 {
    if super::icons::spec_id(action).is_some() {
        let text_width = ui
            .painter()
            .layout_no_wrap(label.to_string(), egui::FontId::proportional(9.0), TEXT)
            .size()
            .x;
        (text_width + super::icons::ICON_BOX + 5.0 + 14.0).max(72.0)
    } else {
        chip_width(ui, label).max(70.0)
    }
}

/// A Desktop / Niri chip, with its pack icon when the action has one.
fn action_chip(ui: &mut Ui, action: &str, label: &str, current: &str) -> Option<DockPick> {
    if super::icons::spec_id(action).is_some() {
        let width = action_chip_width(ui, action, label);
        icon_chip_pick(ui, action, label, current, width)
    } else {
        let width = action_chip_width(ui, action, label);
        chip_pick(ui, action, label, current, width)
    }
}

/// Width of the group name at the start of a Desktop / Niri row.
const GROUP_LABEL: f32 = 34.0;

fn group_label(ui: &mut Ui, title: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(GROUP_LABEL - 3.0, 22.0), Sense::hover());
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(8.5),
        TEXT_DIM,
    );
}

/// Desktop / Niri actions: the Focus and Move groups on the left, and a
/// column with the Popup and Other actions on the right.
fn desktop_visual(ui: &mut Ui, current: &str) -> Option<DockPick> {
    let groups: [(&str, &[&str]); 2] = [
        (
            "Focus",
            &[
                "niri.focus-workspace-prev",
                "niri.focus-workspace-next",
                "niri.focus-window-prev",
                "niri.focus-window-next",
                "niri.focus-monitor-prev",
                "niri.focus-monitor-next",
                "niri.toggle-overview",
            ],
        ),
        (
            "Move",
            &[
                "niri.move-window-workspace-prev",
                "niri.move-window-workspace-next",
                "niri.move-column-left",
                "niri.move-column-right",
                "niri.move-window-monitor-prev",
                "niri.move-window-monitor-next",
            ],
        ),
    ];
    let side: [(&str, &str, &str); 2] = [
        ("Popup", "xmb.toggle", "Toggle Popup"),
        ("Other", "niri.close-window", "Close Window"),
    ];
    let row_width = |actions: &[&str]| {
        actions
            .iter()
            .map(|action| action_chip_width(ui, action, &action_cell_label(action)))
            .sum::<f32>()
            + 3.0 * (actions.len().saturating_sub(1)) as f32
    };
    let groups_width = groups
        .iter()
        .map(|(_, actions)| row_width(actions))
        .fold(0.0_f32, f32::max)
        + GROUP_LABEL;
    let side_width = side
        .iter()
        .map(|(_, action, label)| action_chip_width(ui, action, label))
        .fold(112.0_f32, f32::max)
        + GROUP_LABEL
        + 16.0;
    let available = ui.available_width();
    let width = (groups_width + side_width + 26.0).min(available);
    let wrapped = groups_width + 26.0 > width - side_width;
    let height = if wrapped { 118.0 } else { 78.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    panel_box(ui, rect, "DESKTOP / NIRI");
    let mut picked = None;
    let groups_rect = Rect::from_min_max(
        rect.min + Vec2::new(8.0, 20.0),
        Pos2::new(rect.right() - side_width - 8.0, rect.bottom() - 4.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(groups_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    for (title, actions) in groups {
        child.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
            group_label(ui, title);
            for action in actions {
                let label = action_cell_label(action);
                merge_pick(&mut picked, action_chip(ui, action, &label, current));
            }
        });
        child.add_space(1.0);
    }
    let side_rect = Rect::from_min_max(
        Pos2::new(rect.right() - side_width, rect.top() + 20.0),
        Pos2::new(rect.right() - 8.0, rect.bottom() - 4.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(side_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    for (title, action, label) in side {
        child.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
            group_label(ui, title);
            merge_pick(&mut picked, action_chip(ui, action, label, current));
        });
        child.add_space(1.0);
    }
    picked
}

/// Desktop / Niri panel sized for the right column of the wide 3-column dock:
/// Focus, Move, and Popup/Other wrap cleanly inside `width` and stretch to
/// align bottom-to-bottom with the Mouse and Keyboard panels.
fn desktop_visual_column(
    ui: &mut Ui,
    width: f32,
    min_height: f32,
    current: &str,
) -> Option<DockPick> {
    let groups: [(&str, &[&str]); 2] = [
        (
            "Focus",
            &[
                "niri.focus-workspace-prev",
                "niri.focus-workspace-next",
                "niri.focus-window-prev",
                "niri.focus-window-next",
                "niri.focus-monitor-prev",
                "niri.focus-monitor-next",
                "niri.toggle-overview",
            ],
        ),
        (
            "Move",
            &[
                "niri.move-window-workspace-prev",
                "niri.move-window-workspace-next",
                "niri.move-column-left",
                "niri.move-column-right",
                "niri.move-window-monitor-prev",
                "niri.move-window-monitor-next",
            ],
        ),
    ];
    let inner = (width - 16.0).max(120.0);
    let wrapped_rows = |actions: &[&str]| -> usize {
        let mut rows = 1usize;
        let mut used = GROUP_LABEL;
        for action in actions {
            let chip = action_chip_width(ui, action, &action_cell_label(action));
            if used > 0.0 && used + 3.0 + chip > inner {
                rows += 1;
                used = chip;
            } else {
                used += if used > 0.0 { 3.0 + chip } else { chip };
            }
        }
        rows
    };
    let total_rows = wrapped_rows(groups[0].1) + wrapped_rows(groups[1].1) + 1;
    let needed = 24.0 + total_rows as f32 * 25.0 + 6.0;
    let height = needed.max(min_height);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    panel_box(ui, rect, "DESKTOP / NIRI");
    let mut picked = None;
    let body = Rect::from_min_max(
        rect.min + Vec2::new(8.0, 20.0),
        rect.max - Vec2::new(8.0, 4.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body)
            .layout(Layout::top_down(Align::Min)),
    );
    for (title, actions) in groups {
        child.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
            group_label(ui, title);
            for action in actions {
                let label = action_cell_label(action);
                merge_pick(&mut picked, action_chip(ui, action, &label, current));
            }
        });
        child.add_space(3.0);
    }
    child.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
        group_label(ui, "Popup");
        merge_pick(
            &mut picked,
            action_chip(ui, "xmb.toggle", "Toggle Popup", current),
        );
        ui.add_space(8.0);
        group_label(ui, "Other");
        merge_pick(
            &mut picked,
            action_chip(ui, "niri.close-window", "Close Window", current),
        );
    });
    picked
}

/// The dock picker. Search keeps a flat filtered list; otherwise wide docks
/// arrange Mouse | Keyboard | (Modsets + Desktop / Niri) across the full card,
/// scaling square keycaps to fit both width and height with zero dock scroll.
pub(super) fn dock_picker(
    ui: &mut Ui,
    situation: &Situation,
    current: &str,
    needle: &str,
    mods: &mut Vec<&'static str>,
    modsets: &[(String, String)],
    avail_height: f32,
) -> Option<DockPick> {
    let mut picked = None;
    if !needle.is_empty() {
        let columns = dock_columns(situation);
        egui::ScrollArea::vertical()
            .id_salt("dock-actions-search")
            .max_height(avail_height.max(180.0))
            .show(ui, |ui| {
                for (title, items) in &columns {
                    let items: Vec<_> = items
                        .iter()
                        .filter(|(action, label)| {
                            action.to_lowercase().contains(needle)
                                || label.to_lowercase().contains(needle)
                                || key_search_aliases(action).contains(needle)
                        })
                        .collect();
                    if items.is_empty() {
                        continue;
                    }
                    ui.label(RichText::new(*title).size(8.5).color(TEXT_DIM));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                        for (action, label) in items {
                            let combo = super::key_mods::with_modifiers(mods, action);
                            let label = if combo == *action {
                                label.clone()
                            } else {
                                action_label(&combo)
                            };
                            merge_pick(&mut picked, action_chip(ui, &combo, &label, current));
                        }
                    });
                }
            });
        return picked;
    }
    let width = ui.available_width();
    let rows = keyboard_rows();
    let cols = keyboard_columns(&rows).max(1.0);
    let board_min = keyboard_min_width(ui, &rows);
    let modset_width = modset_panel_width(ui, modsets);
    // Wide 3-column bento: Mouse | full-scale ANSI Keyboard | Modsets + Desktop/Niri.
    const BENTO_MIN_WIDTH: f32 = 1340.0;
    const BENTO_RIGHT_MIN: f32 = 436.0;
    if width >= BENTO_MIN_WIDTH && avail_height >= 230.0 {
        const GAP: f32 = 8.0;
        let kb_max_w = (width - MOUSE_WIDTH - BENTO_RIGHT_MIN - GAP * 2.0).min(900.0);
        let cell_w = (kb_max_w - 20.0) / cols;
        let cell_h = (avail_height - 34.0) / rows.len().max(1) as f32;
        let cell = cell_w.min(cell_h).clamp(16.0, 36.0);
        let board_w = (cols * cell + 20.0).min(kb_max_w);
        let row_h = (rows.len() as f32 * cell + 34.0).max(DOCK_VISUAL_HEIGHT);
        let right_w = (width - MOUSE_WIDTH - board_w - GAP * 2.0).max(BENTO_RIGHT_MIN);
        let modset_h = modset_visual_height(ui, modsets, right_w);
        let desktop_min_h = (row_h - modset_h - 6.0).max(120.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            merge_pick(&mut picked, mouse_visual(ui, MOUSE_WIDTH, row_h, current));
            merge_pick(
                &mut picked,
                keyboard_visual_rows(ui, board_w, current, &rows, mods),
            );
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, row_h),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(right_w);
                    merge_pick(
                        &mut picked,
                        modset_visual(ui, modsets, current, right_w, modset_h),
                    );
                    ui.add_space(6.0);
                    merge_pick(
                        &mut picked,
                        desktop_visual_column(ui, right_w, desktop_min_h, current),
                    );
                },
            );
        });
        return picked;
    }
    let modsets_on_top_row = width >= MOUSE_WIDTH + 6.0 + board_min + 6.0 + modset_width;
    if modsets_on_top_row {
        let kb_avail_w = (width - MOUSE_WIDTH - modset_width - 12.0).min(900.0);
        let kb_avail_h = (avail_height - 84.0).max(130.0);
        let cell_w = (kb_avail_w - 20.0) / cols;
        let cell_h = (kb_avail_h - 34.0) / rows.len().max(1) as f32;
        let cell = cell_w.min(cell_h).clamp(16.0, 30.0);
        let board_width = (cols * cell + 20.0).min(kb_avail_w);
        let top_row_height = (rows.len() as f32 * cell + 34.0).max(DOCK_VISUAL_HEIGHT);
        let right_modset_w = (width - MOUSE_WIDTH - board_width - 12.0).max(modset_width);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            merge_pick(
                &mut picked,
                mouse_visual(ui, MOUSE_WIDTH, top_row_height, current),
            );
            merge_pick(
                &mut picked,
                keyboard_visual_rows(ui, board_width, current, &rows, mods),
            );
            merge_pick(
                &mut picked,
                modset_visual(ui, modsets, current, right_modset_w, top_row_height),
            );
        });
        ui.add_space(6.0);
        merge_pick(&mut picked, desktop_visual(ui, current));
        return picked;
    }
    if width < MOUSE_WIDTH + 6.0 + board_min {
        merge_pick(
            &mut picked,
            mouse_visual(ui, width.min(MOUSE_WIDTH), DOCK_VISUAL_HEIGHT, current),
        );
        ui.add_space(4.0);
        merge_pick(
            &mut picked,
            keyboard_visual(ui, ui.available_width(), avail_height, current, mods),
        );
    } else {
        let kb_avail_h = (avail_height - 84.0).max(130.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let rest = (width - MOUSE_WIDTH - 6.0).max(board_min);
            let cell_w = (rest.min(900.0) - 20.0) / cols;
            let cell_h = (kb_avail_h - 34.0) / rows.len().max(1) as f32;
            let cell = cell_w.min(cell_h).clamp(16.0, 26.0);
            let board_w = (cols * cell + 20.0).min(rest);
            let row_h = (rows.len() as f32 * cell + 34.0).max(DOCK_VISUAL_HEIGHT);
            merge_pick(&mut picked, mouse_visual(ui, MOUSE_WIDTH, row_h, current));
            merge_pick(
                &mut picked,
                keyboard_visual_rows(ui, board_w, current, &rows, mods),
            );
        });
    }
    ui.add_space(6.0);
    // Modsets sit beside Desktop / Niri when the row has room for both.
    let available = ui.available_width();
    if available >= modset_width + 6.0 + DESKTOP_MIN_WIDTH {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let desktop = available - modset_width - 6.0;
            ui.allocate_ui(Vec2::new(desktop, DESKTOP_MAX_HEIGHT), |ui| {
                merge_pick(&mut picked, desktop_visual(ui, current));
            });
            merge_pick(
                &mut picked,
                modset_visual(ui, modsets, current, modset_width, 78.0),
            );
        });
    } else {
        merge_pick(&mut picked, desktop_visual(ui, current));
        ui.add_space(6.0);
        merge_pick(
            &mut picked,
            modset_visual(ui, modsets, current, available.min(modset_width), 78.0),
        );
    }
    picked
}

/// Desktop / Niri wraps its rows below this width.
const DESKTOP_MIN_WIDTH: f32 = 420.0;
/// The tallest Desktop / Niri box, wrapped.
const DESKTOP_MAX_HEIGHT: f32 = 118.0;

fn modset_panel_width(ui: &Ui, modsets: &[(String, String)]) -> f32 {
    let chips = modsets
        .iter()
        .map(|(action, label)| action_chip_width(ui, action, label))
        .sum::<f32>()
        + 3.0 * modsets.len().saturating_sub(1) as f32;
    (chips + 16.0).clamp(140.0, 260.0)
}

fn modset_visual_height(ui: &Ui, modsets: &[(String, String)], width: f32) -> f32 {
    let inner = (width - 16.0).max(60.0);
    let mut rows = 1usize;
    let mut used = 0.0_f32;
    for (action, label) in modsets {
        let chip = action_chip_width(ui, action, label);
        if used > 0.0 && used + 3.0 + chip > inner {
            rows += 1;
            used = 0.0;
        }
        used += chip + 3.0;
    }
    24.0 + rows as f32 * 25.0
}

/// Modsets are bindable like any action: each existing modset (binding it
/// moves the modset to that button) and New Modset.
fn modset_visual(
    ui: &mut Ui,
    modsets: &[(String, String)],
    current: &str,
    width: f32,
    min_height: f32,
) -> Option<DockPick> {
    let height = modset_visual_height(ui, modsets, width).max(min_height);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    panel_box(ui, rect, "MODSETS");
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_max(
                rect.min + Vec2::new(8.0, 20.0),
                rect.max - Vec2::new(8.0, 4.0),
            ))
            .layout(Layout::left_to_right(Align::Min).with_main_wrap(true)),
    );
    child.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
    let mut picked = None;
    for (action, label) in modsets {
        merge_pick(&mut picked, action_chip(&mut child, action, label, current));
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_desktop_action_resolves_through_the_pack() {
        use super::super::icons;
        for action in DESKTOP_ACTIONS {
            assert!(
                icons::spec_id(action).is_some(),
                "{action} has no pack icon"
            );
        }
        // Window focus is horizontal and must not reuse the column spec.
        let (window, _) = icons::spec_id("niri.focus-window-prev").unwrap();
        let (column, _) = icons::spec_id("niri.move-column-left").unwrap();
        assert_ne!(window, column);
        assert_eq!(icons::axis(window), Some(icons::PairAxis::Horizontal));
        // Move actions carry the arrow; focus actions do not.
        let (_, window_moved) = icons::spec_id("niri.focus-window-prev").unwrap();
        let (_, column_moved) = icons::spec_id("niri.move-column-left").unwrap();
        assert!(!window_moved);
        assert!(column_moved);
        // The popup toggle shares the overview glyph.
        assert_eq!(
            icons::spec_id("xmb.toggle").map(|(id, _)| id),
            icons::spec_id("niri.toggle-overview").map(|(id, _)| id)
        );
    }

    #[test]
    fn every_ansi_key_is_pickable_and_parses_to_evdev_keycode() {
        let rows = keyboard_rows();
        let keys: Vec<&DockKey> = rows
            .iter()
            .flatten()
            .filter(|key| !key.id.is_empty())
            .collect();
        assert_eq!(keys.len(), 104, "all 104 ANSI keys must appear in the dock");
        let mut seen = std::collections::BTreeSet::new();
        for key in keys {
            let action = key
                .action
                .unwrap_or_else(|| panic!("ANSI key {:?} must be pickable", key.id));
            assert!(seen.insert(action), "duplicate key action {action}");
            let parsed = niri_xmb::config::parse_navi_action(action)
                .unwrap_or_else(|err| panic!("{action} failed daemon parse: {err}"));
            assert!(
                matches!(parsed, niri_xmb::config::NaviAction::Key(_)),
                "{action} did not parse as a keyboard key"
            );
            let label = action_label(action);
            assert!(!label.is_empty(), "{action} has empty label");
            assert_ne!(label, action, "{action} fell back to raw id");
        }
        assert_eq!(seen.len(), KEY_ACTIONS.len());
    }

    #[test]
    fn extended_key_labels_and_search_aliases_cover_navigation_and_keypad() {
        for (action, expected) in [
            ("key.home", "Home"),
            ("key.end", "End"),
            ("key.pageup", "Page Up"),
            ("key.pagedown", "Page Down"),
            ("key.insert", "Insert"),
            ("key.sysrq", "Print Screen"),
            ("key.scrolllock", "Scroll Lock"),
            ("key.pause", "Pause"),
            ("key.capslock", "Caps Lock"),
            ("key.numlock", "Num Lock"),
            ("key.compose", "Menu"),
            ("key.rightshift", "Right Shift"),
            ("key.rightctrl", "Right Ctrl"),
            ("key.rightalt", "Right Alt"),
            ("key.rightmeta", "Right Super"),
            ("key.kpenter", "KP Enter"),
            ("key.kpplus", "KP +"),
            ("key.kpdot", "KP ."),
            ("key.grave", "`"),
            ("key.leftbrace", "["),
            ("key.apostrophe", "'"),
            ("key.dot", "."),
        ] {
            assert_eq!(action_label(action), expected, "{action}");
        }
        assert!(key_search_aliases("key.pageup").contains("pgup"));
        assert!(key_search_aliases("key.pagedown").contains("pgdn"));
        assert!(key_search_aliases("key.sysrq").contains("prtsc"));
        assert!(key_search_aliases("key.kp5").contains("numpad"));
        assert!(key_search_aliases("key.dot").contains("period"));
    }

    #[test]
    fn dock_lets_user_pick_and_drag_navigation_and_keypad_keys() {
        let niri = crate::journey::daemon_binary();
        if !niri.is_file() {
            return;
        }
        let config = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config/niri-xmb.toml.example"
        ));
        let mut harness = egui_kittest::Harness::builder()
            .with_size([1440.0, 1020.0])
            .build_eframe(|cc| StudioApp::new(cc, config, niri));
        harness.step();
        {
            let app = harness.state_mut();
            app.model["gamepad"]["enabled"] = serde_json::json!(true);
            app.section = crate::Section::Controller;
            app.controller_tab = crate::controller::ControllerTab::Bindings;
            app.buttons
                .open_dock_code("BTN_DPAD_UP", Situation::Desktop);
        }
        harness.step();
        harness.step();

        let rects = page_rects(&harness.ctx);
        for action in KEY_ACTIONS {
            let pick_key = format!("dock:{action}");
            assert!(
                rects.picks.iter().any(|(name, _)| name == &pick_key),
                "missing rendered dock key {pick_key}"
            );
        }
        let find_center = |rects: &PageRects, name: &str| {
            rects
                .picks
                .iter()
                .chain(rects.callouts.iter())
                .find(|(key, _)| key == name)
                .map(|(_, rect)| rect.center())
                .unwrap_or_else(|| panic!("missing rect {name}"))
        };

        // Right-clicking Home assigns it to the currently edited control (D-pad Up).
        let home = find_center(&rects, "dock:key.home");
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(home));
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: home,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: home,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
        assert_eq!(
            harness.state().model["gamepad"]["navi"]["bindings"]["BTN_DPAD_UP"],
            serde_json::json!("key.home")
        );

        // Dragging Page Down and KP Enter onto callouts assigns them directly.
        for (action, button) in [
            ("key.pagedown", "BTN_DPAD_DOWN"),
            ("key.pageup", "BTN_DPAD_LEFT"),
            ("key.end", "BTN_DPAD_RIGHT"),
            ("key.kpenter", "BTN_SOUTH"),
        ] {
            let rects = page_rects(&harness.ctx);
            let from = find_center(&rects, &format!("dock:{action}"));
            let to = find_center(&rects, button);
            harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(from));
            harness.input_mut().events.push(egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            harness.step();
            harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(from + Vec2::new(10.0, 0.0)));
            harness.step();
            harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(to));
            harness.step();
            harness.input_mut().events.push(egui::Event::PointerButton {
                pos: to,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            harness.step();
            assert_eq!(
                harness.state().model["gamepad"]["navi"]["bindings"][button],
                serde_json::json!(action),
                "dragging {action} onto {button}"
            );
        }
    }
}
