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
        ui.horizontal_wrapped(|ui| {
            if let Some(text) = &explored {
                ui.label(RichText::new(text).size(10.0).color(TEXT));
                ui.label(RichText::new("·").size(9.5).color(TEXT_DIM));
            }
            ui.label(RichText::new(face).size(10.5).strong().color(ACCENT))
                .on_hover_text(format!(
                    "{}  ({code})",
                    button_full_name(self.template, code)
                ));
            for part in &parts {
                ui.label(RichText::new(part).size(9.5).color(TEXT_MUTED));
            }
        });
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
        Color32::from_rgba_unmultiplied(116, 162, 255, 60)
    } else if explored {
        Color32::from_rgba_unmultiplied(116, 162, 255, 30)
    } else if response.hovered() {
        Color32::from_rgba_unmultiplied(116, 162, 255, 18)
    } else if style.boxed {
        Color32::from_rgb(30, 35, 44)
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if current || drop_hover {
        Stroke::new(2.0_f32, ACCENT)
    } else if explored {
        Stroke::new(1.5_f32, Color32::from_rgb(220, 230, 245))
    } else if response.hovered() {
        Stroke::new(1.0_f32, Color32::from_rgb(96, 108, 128))
    } else if style.boxed {
        Stroke::new(1.0_f32, BORDER)
    } else {
        Stroke::NONE
    };
    if style.boxed || active {
        painter.rect(rect, style.radius, fill, stroke, StrokeKind::Inside);
    }
    record_pick_rect(ui.ctx(), &format!("dock:{action}"), rect);
    let text_color = if current { Color32::WHITE } else { TEXT };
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
                Color32::WHITE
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
    let response = response.clone().on_hover_text(format!(
        "{}\nClick: show where it is used. Right-click: set it. Drag onto a button: set it there.",
        style.tooltip
    ));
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
            tooltip: &action_label(action),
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
            tooltip: &action_label(action),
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
        Color32::from_rgb(24, 28, 36),
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.top() + 6.0),
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(8.5),
        TEXT_DIM,
    );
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

/// The dock's own key action for a layout id. Only ids present in
/// `KEY_ACTIONS` become pickable; the rest stay painted but inert.
fn dock_key_action(id: &str) -> Option<&'static str> {
    let action = match id {
        "escape" => "key.esc",
        "return" => "key.enter",
        "ctrlleft" => "key.leftctrl",
        "shiftleft" => "key.leftshift",
        "altleft" => "key.leftalt",
        "superleft" => "key.leftmeta",
        other => {
            return KEY_ACTIONS
                .iter()
                .copied()
                .find(|action| action.strip_prefix("key.") == Some(other));
        }
    };
    KEY_ACTIONS.contains(&action).then_some(action)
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

/// Quarter-unit column where the numeric keypad starts in the shared layout.
const KEYPAD_START: u16 = 74;

/// The miniature keyboard's rows, taken from the shared ANSI layout so it
/// matches the Keyboard page. Together they carry every key action exactly
/// once; any action missing from the layout is appended as a final cap row
/// rather than dropped.
pub(super) fn keyboard_rows() -> Vec<Vec<DockKey>> {
    let mut rows: Vec<Vec<DockKey>> = Vec::new();
    let mut present = std::collections::BTreeSet::new();
    for row in keymap::ANSI_ROWS {
        // The numeric keypad has no pickable action. Leaving it out keeps the
        // board narrow enough to show without a scrollbar.
        let mut start = 0u16;
        let caps = row
            .iter()
            .take_while(|(_, units)| {
                let inside = start < KEYPAD_START;
                start += *units as u16;
                inside
            })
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
                        keymap::key_label(id)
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

/// Width the keyboard needs for every printed cap label to stay at 9pt.
fn keyboard_min_width(ui: &Ui, rows: &[Vec<DockKey>]) -> f32 {
    const PAD: f32 = 4.0;
    const GAP: f32 = 2.0;
    let columns = rows
        .iter()
        .map(|row| row.iter().map(|key| key.units as f32).sum::<f32>())
        .fold(0.0_f32, f32::max);
    let painter = ui.painter();
    let mut unit = 0.0_f32;
    for key in rows.iter().flatten().filter(|key| !key.label.is_empty()) {
        let label = painter
            .layout_no_wrap(key.label.clone(), egui::FontId::proportional(9.0), TEXT)
            .size()
            .x;
        unit = unit.max((label + GAP + 4.0) / key.units.max(1) as f32);
    }
    unit * columns + PAD * 2.0 + 12.0
}

/// The Keys group as a miniature ANSI board, scaled to the dock row. Labels
/// keep at least 9pt; a narrow dock scrolls the board sideways instead.
fn keyboard_visual(ui: &mut Ui, width: f32, current: &str) -> Option<DockPick> {
    let rows = keyboard_rows();
    let min_width = keyboard_min_width(ui, &rows);
    if width + 0.5 < min_width {
        return egui::ScrollArea::horizontal()
            .id_salt("dock-keyboard-scroll")
            .max_height(DOCK_VISUAL_HEIGHT + 14.0)
            .show(ui, |ui| keyboard_visual_rows(ui, min_width, current, &rows))
            .inner;
    }
    // Keys keep their shape: a wide dock does not stretch the board.
    keyboard_visual_rows(ui, width.min(min_width * 1.12), current, &rows)
}

fn keyboard_visual_rows(
    ui: &mut Ui,
    width: f32,
    current: &str,
    rows: &[Vec<DockKey>],
) -> Option<DockPick> {
    const PAD: f32 = 4.0;
    const GAP: f32 = 2.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, DOCK_VISUAL_HEIGHT), Sense::hover());
    panel_box(ui, rect, "KEYBOARD");
    record_pick_rect(ui.ctx(), "keyboard-board", rect);
    let board = Rect::from_min_max(
        Pos2::new(rect.left() + 6.0, rect.top() + 20.0),
        Pos2::new(rect.right() - 6.0, rect.bottom() - 6.0),
    );
    let painter = ui.painter_at(rect);
    painter.rect(
        board,
        6.0,
        Color32::from_rgb(21, 24, 30),
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let columns = rows
        .iter()
        .map(|row| row.iter().map(|key| key.units as f32).sum::<f32>())
        .fold(0.0_f32, f32::max);
    let row_count = rows.len() as f32;
    let unit = (board.width() - PAD * 2.0) / columns.max(1.0);
    let cell = (board.height() - PAD * 2.0) / row_count.max(1.0);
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
            let cap = Rect::from_min_size(
                Pos2::new(x + GAP * 0.5, y + GAP * 0.5),
                Vec2::new(
                    (cap_width - GAP).max(1.0),
                    (key.tall as f32 * cell - GAP).max(1.0),
                ),
            );
            match key.action {
                Some(action) => {
                    let font = (cell * 0.38)
                        .min((cap.width() - 4.0) / (key.label.chars().count().max(1) as f32 * 0.62))
                        .clamp(9.0, 11.0);
                    merge_pick(
                        &mut picked,
                        zone_pick(
                            ui,
                            &format!("{}-{row_index}", key.id),
                            cap,
                            action,
                            Mark::Text(&key.label),
                            current,
                            PickStyle {
                                font,
                                boxed: true,
                                radius: 2.0,
                                tooltip: &action_label(action),
                            },
                        ),
                    );
                }
                None => {
                    painter.rect_filled(cap, 2.0, Color32::from_rgb(22, 25, 31));
                    painter.rect_stroke(
                        cap,
                        2.0,
                        Stroke::new(1.0_f32, Color32::from_rgb(33, 38, 46)),
                        StrokeKind::Inside,
                    );
                    if !key.label.is_empty() {
                        let font = (cell * 0.34)
                            .min(
                                (cap.width() - 4.0)
                                    / (key.label.chars().count().max(1) as f32 * 0.62),
                            )
                            .clamp(9.0, 10.0);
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
        ("Popup", "xmb.open", "Open popup"),
        ("Other", "niri.close-window", "Close window"),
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

/// The dock picker. Search keeps a flat filtered list; otherwise the
/// groups are visual: a mouse, a keyboard, and fixed desktop groups.
pub(super) fn dock_picker(
    ui: &mut Ui,
    situation: &Situation,
    current: &str,
    needle: &str,
) -> Option<DockPick> {
    let mut picked = None;
    if !needle.is_empty() {
        let columns = dock_columns(situation);
        egui::ScrollArea::vertical()
            .id_salt("dock-actions-search")
            .max_height(DOCK_VISUAL_HEIGHT + 126.0)
            .show(ui, |ui| {
                for (title, items) in &columns {
                    let items: Vec<_> = items
                        .iter()
                        .filter(|(action, label)| {
                            action.to_lowercase().contains(needle)
                                || label.to_lowercase().contains(needle)
                        })
                        .collect();
                    if items.is_empty() {
                        continue;
                    }
                    ui.label(RichText::new(*title).size(8.5).color(TEXT_DIM));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                        for (action, label) in items {
                            merge_pick(&mut picked, action_chip(ui, action, label, current));
                        }
                    });
                }
            });
        return picked;
    }
    match situation {
        Situation::Popup => {
            let columns = dock_columns(situation);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (title, items) in &columns {
                    let column_width = items
                        .iter()
                        .map(|(action, label)| action_chip_width(ui, action, label))
                        .fold(70.0_f32, f32::max);
                    ui.allocate_ui_with_layout(
                        Vec2::new(column_width, DOCK_VISUAL_HEIGHT),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(column_width);
                            ui.label(RichText::new(*title).size(8.5).color(TEXT_DIM));
                            for (action, label) in items {
                                merge_pick(&mut picked, action_chip(ui, action, label, current));
                                ui.add_space(3.0);
                            }
                        },
                    );
                }
            });
        }
        Situation::Desktop | Situation::Hold(_) | Situation::Set(_) | Situation::Studio => {
            let width = ui.available_width();
            let board_min = keyboard_min_width(ui, &keyboard_rows());
            if width < MOUSE_WIDTH + 6.0 + board_min {
                merge_pick(
                    &mut picked,
                    mouse_visual(ui, width.min(MOUSE_WIDTH), current),
                );
                ui.add_space(4.0);
                merge_pick(
                    &mut picked,
                    keyboard_visual(ui, ui.available_width(), current),
                );
            } else {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    merge_pick(&mut picked, mouse_visual(ui, MOUSE_WIDTH, current));
                    let rest = ui.available_width();
                    merge_pick(&mut picked, keyboard_visual(ui, rest, current));
                });
            }
            ui.add_space(6.0);
            merge_pick(&mut picked, desktop_visual(ui, current));
        }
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
        // The popup opener shares the overview glyph.
        assert_eq!(
            icons::spec_id("xmb.open").map(|(id, _)| id),
            icons::spec_id("niri.toggle-overview").map(|(id, _)| id)
        );
    }
}
