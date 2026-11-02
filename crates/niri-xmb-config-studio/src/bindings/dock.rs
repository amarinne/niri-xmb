//! Dock picker visuals: a mouse, a miniature keyboard, and the fixed
//! desktop groups. Every item is clickable, draggable onto a controller
//! button, and a drop target for a dragged button.

use super::*;
use crate::widgets::{DragAction, DragButton};
use egui::{Color32, Pos2};

/// A pick in the dock: assign an action to the button the dock is editing,
/// or assign it to another button dropped onto the item.
pub(super) enum DockPick {
    Assign(String),
    AssignTo { code: String, action: String },
}

/// Keep the first pick of a frame; later draws in the same frame are inert.
fn merge_pick(slot: &mut Option<DockPick>, candidate: Option<DockPick>) {
    if slot.is_none() {
        *slot = candidate;
    }
}

/// Paint one pickable item over `rect` and report a click or a button drop.
fn paint_pick(
    ui: &mut Ui,
    rect: Rect,
    response: &egui::Response,
    action: &str,
    label: &str,
    current: bool,
    font: f32,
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
    let painter = ui.painter_at(rect);
    let fill = if current || drop_hover {
        Color32::from_rgba_unmultiplied(116, 162, 255, 42)
    } else if response.hovered() {
        Color32::from_rgba_unmultiplied(116, 162, 255, 18)
    } else {
        Color32::from_rgb(30, 35, 44)
    };
    let stroke = if current || drop_hover {
        Stroke::new(1.2_f32, ACCENT)
    } else if response.hovered() {
        Stroke::new(1.0_f32, Color32::from_rgb(96, 108, 128))
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    painter.rect(rect, 3.0, fill, stroke, StrokeKind::Inside);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(font),
        if current { Color32::WHITE } else { TEXT },
    );
    let response = response.clone().on_hover_text(action_label(action));
    if dropped.is_some() {
        dropped
    } else if response.clicked() {
        Some(DockPick::Assign(action.to_string()))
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
    paint_pick(ui, rect, &response, action, label, action == current, 9.0)
}

/// One pickable zone of a visual layout (mouse body, keyboard cap).
fn zone_pick(
    ui: &mut Ui,
    id: &str,
    rect: Rect,
    action: &str,
    label: &str,
    current: &str,
) -> Option<DockPick> {
    let response = ui.interact(
        rect,
        ui.id().with(("dock-zone", id)),
        Sense::click_and_drag(),
    );
    paint_pick(ui, rect, &response, action, label, action == current, 8.5)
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

/// The mouse group as a small mouse: left/right buttons, a three-part
/// wheel (scroll up, middle click, scroll down), side buttons, and the
/// move/scroll direction actions beside it.
fn mouse_visual(ui: &mut Ui, width: f32, current: &str) -> Option<DockPick> {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, DOCK_VISUAL_HEIGHT), Sense::hover());
    panel_box(ui, rect, "MOUSE");
    let mut picked = None;
    let body = Rect::from_min_size(
        Pos2::new(rect.left() + 18.0, rect.top() + 28.0),
        Vec2::new(84.0, 106.0),
    );
    ui.painter_at(body).rect(
        body,
        10.0,
        Color32::from_rgb(30, 35, 44),
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let mid = body.center().x;
    let top = body.top();
    let zones: [(Rect, &str, &str); 7] = [
        (
            Rect::from_min_max(
                Pos2::new(body.left() + 2.0, top + 2.0),
                Pos2::new(mid - 11.0, top + 40.0),
            ),
            "pointer.left",
            "L",
        ),
        (
            Rect::from_min_max(
                Pos2::new(mid + 11.0, top + 2.0),
                Pos2::new(body.right() - 2.0, top + 40.0),
            ),
            "pointer.right",
            "R",
        ),
        (
            Rect::from_min_max(
                Pos2::new(mid - 10.0, top + 2.0),
                Pos2::new(mid + 10.0, top + 14.0),
            ),
            "pointer.scroll-up",
            "up",
        ),
        (
            Rect::from_min_max(
                Pos2::new(mid - 10.0, top + 15.0),
                Pos2::new(mid + 10.0, top + 29.0),
            ),
            "pointer.middle",
            "M",
        ),
        (
            Rect::from_min_max(
                Pos2::new(mid - 10.0, top + 30.0),
                Pos2::new(mid + 10.0, top + 42.0),
            ),
            "pointer.scroll-down",
            "dn",
        ),
        (
            Rect::from_min_max(
                Pos2::new(body.left() - 8.0, top + 46.0),
                Pos2::new(body.left() + 8.0, top + 68.0),
            ),
            "pointer.back",
            "B",
        ),
        (
            Rect::from_min_max(
                Pos2::new(body.left() - 8.0, top + 70.0),
                Pos2::new(body.left() + 8.0, top + 92.0),
            ),
            "pointer.forward",
            "F",
        ),
    ];
    for (zone, action, label) in zones {
        merge_pick(
            &mut picked,
            zone_pick(ui, action, zone, action, label, current),
        );
    }
    // Move and sideways scroll, as a small cross beside the mouse.
    let cx = rect.left() + 152.0;
    let cy = rect.top() + 62.0;
    let cell = Vec2::new(34.0, 21.0);
    let moves: [(Pos2, &str, &str); 4] = [
        (
            Pos2::new(cx - cell.x * 0.5, cy - 26.0),
            "pointer.move-up",
            "up",
        ),
        (
            Pos2::new(cx - cell.x * 1.6, cy - 2.0),
            "pointer.move-left",
            "left",
        ),
        (
            Pos2::new(cx + cell.x * 0.6, cy - 2.0),
            "pointer.move-right",
            "right",
        ),
        (
            Pos2::new(cx - cell.x * 0.5, cy + 22.0),
            "pointer.move-down",
            "down",
        ),
    ];
    ui.painter_at(rect).text(
        Pos2::new(cx, rect.top() + 22.0),
        egui::Align2::CENTER_TOP,
        "Move pointer",
        egui::FontId::proportional(8.0),
        TEXT_DIM,
    );
    for (pos, action, label) in moves {
        let zone = Rect::from_min_size(pos, cell);
        merge_pick(
            &mut picked,
            zone_pick(ui, action, zone, action, label, current),
        );
    }
    let scroll_y = rect.bottom() - 24.0;
    for (dx, action, label) in [
        (-38.0, "pointer.scroll-left", "left"),
        (2.0, "pointer.scroll-right", "right"),
    ] {
        let zone = Rect::from_min_size(Pos2::new(cx + dx, scroll_y), Vec2::new(36.0, 18.0));
        merge_pick(
            &mut picked,
            zone_pick(ui, action, zone, action, label, current),
        );
    }
    ui.painter_at(rect).text(
        Pos2::new(cx, scroll_y - 13.0),
        egui::Align2::CENTER_TOP,
        "Scroll sideways",
        egui::FontId::proportional(8.0),
        TEXT_DIM,
    );
    picked
}

/// One keyboard row: `(action, cap label, width in cap units)`.
type KeyRow = Vec<(&'static str, &'static str, f32)>;

fn key_row(actions: &[&'static str], labels: &[&'static str]) -> KeyRow {
    actions
        .iter()
        .zip(labels.iter())
        .map(|(action, label)| (*action, *label, 1.0))
        .collect()
}

/// The miniature keyboard's rows, in QWERTY order. Together they carry
/// every key action exactly once.
pub(super) fn keyboard_rows() -> Vec<KeyRow> {
    let mut rows: Vec<KeyRow> = Vec::new();
    let mut first: KeyRow = vec![("key.esc", "Esc", 1.0)];
    for (action, label) in [
        ("key.f1", "F1"),
        ("key.f2", "F2"),
        ("key.f3", "F3"),
        ("key.f4", "F4"),
        ("key.f5", "F5"),
        ("key.f6", "F6"),
        ("key.f7", "F7"),
        ("key.f8", "F8"),
        ("key.f9", "F9"),
        ("key.f10", "F10"),
        ("key.f11", "F11"),
        ("key.f12", "F12"),
    ] {
        first.push((action, label, 1.0));
    }
    rows.push(first);
    rows.push(key_row(
        &[
            "key.q",
            "key.w",
            "key.e",
            "key.r",
            "key.t",
            "key.y",
            "key.u",
            "key.i",
            "key.o",
            "key.p",
            "key.backspace",
        ],
        &["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "Bksp"],
    ));
    rows.push(key_row(
        &[
            "key.tab",
            "key.a",
            "key.s",
            "key.d",
            "key.f",
            "key.g",
            "key.h",
            "key.j",
            "key.k",
            "key.l",
            "key.enter",
        ],
        &["Tab", "A", "S", "D", "F", "G", "H", "J", "K", "L", "Enter"],
    ));
    rows.push(key_row(
        &[
            "key.leftshift",
            "key.z",
            "key.x",
            "key.c",
            "key.v",
            "key.b",
            "key.n",
            "key.m",
            "key.up",
            "key.delete",
        ],
        &["Shift", "Z", "X", "C", "V", "B", "N", "M", "Up", "Del"],
    ));
    rows.push(vec![
        ("key.leftctrl", "Ctrl", 1.2),
        ("key.leftalt", "Alt", 1.0),
        ("key.leftmeta", "Super", 1.3),
        ("key.space", "Space", 3.2),
        ("key.left", "Left", 1.0),
        ("key.down", "Down", 1.0),
        ("key.right", "Right", 1.0),
    ]);
    rows
}

/// The Keys group as a miniature keyboard in QWERTY order.
fn keyboard_visual(ui: &mut Ui, width: f32, current: &str) -> Option<DockPick> {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, DOCK_VISUAL_HEIGHT), Sense::hover());
    panel_box(ui, rect, "KEYBOARD");
    let rows = keyboard_rows();
    let inner = rect.shrink2(Vec2::new(8.0, 0.0));
    let units = rows
        .iter()
        .map(|row| row.iter().map(|(_, _, unit)| *unit).sum::<f32>())
        .fold(0.0_f32, f32::max);
    let gap = 3.0;
    let cap_h = 21.0;
    let mut picked = None;
    for (row_index, row) in rows.iter().enumerate() {
        let row_units: f32 = row.iter().map(|(_, _, unit)| *unit).sum();
        let unit_w = (inner.width() - gap * (units - 1.0)) / units;
        let mut x = inner.left() + (units - row_units) * (unit_w + gap) * 0.5;
        let y = rect.top() + 24.0 + row_index as f32 * (cap_h + gap);
        for (action, label, unit) in row {
            let zone = Rect::from_min_size(
                Pos2::new(x, y),
                Vec2::new(unit_w * unit + gap * (unit - 1.0), cap_h),
            );
            merge_pick(
                &mut picked,
                zone_pick(
                    ui,
                    &format!("{action}-{row_index}"),
                    zone,
                    action,
                    label,
                    current,
                ),
            );
            x += zone.width() + gap;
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

/// Desktop / Niri actions in two fixed groups with even chips, and the
/// single Popup action in its own box on the right.
fn desktop_visual(ui: &mut Ui, current: &str) -> Option<DockPick> {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 126.0), Sense::hover());
    panel_box(ui, rect, "DESKTOP / NIRI");
    let mut picked = None;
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
                "niri.close-window",
            ],
        ),
    ];
    let groups_rect = Rect::from_min_max(
        rect.min + Vec2::new(8.0, 20.0),
        Pos2::new(rect.right() - 178.0, rect.bottom() - 6.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(groups_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    for (title, actions) in groups {
        child.label(RichText::new(title).size(8.5).color(TEXT_DIM));
        child.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
            for action in actions {
                let label = action_cell_label(action);
                let width = chip_width(ui, &label).max(86.0);
                merge_pick(&mut picked, chip_pick(ui, action, &label, current, width));
            }
        });
        child.add_space(2.0);
    }
    let popup_rect = Rect::from_min_max(
        Pos2::new(rect.right() - 170.0, rect.top() + 20.0),
        Pos2::new(rect.right() - 8.0, rect.bottom() - 6.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(popup_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.label(RichText::new("Popup").size(8.5).color(TEXT_DIM));
    let width = child.available_width();
    merge_pick(
        &mut picked,
        chip_pick(&mut child, "xmb.open", "Open popup", current, width),
    );
    child.label(
        RichText::new("Only while on the Desktop.")
            .size(8.0)
            .color(TEXT_DIM),
    );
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
                            let width = chip_width(ui, label).max(70.0);
                            merge_pick(&mut picked, chip_pick(ui, action, label, current, width));
                        }
                    });
                }
            });
        return picked;
    }
    match situation {
        Situation::Popup => {
            let columns = dock_columns(situation);
            let column_width = ui.available_width() / columns.len() as f32;
            ui.horizontal_top(|ui| {
                for (title, items) in &columns {
                    ui.allocate_ui_with_layout(
                        Vec2::new(column_width, DOCK_VISUAL_HEIGHT),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(column_width - 6.0);
                            ui.label(RichText::new(*title).size(8.5).color(TEXT_DIM));
                            for (action, label) in items {
                                let width = ui.available_width();
                                merge_pick(
                                    &mut picked,
                                    chip_pick(ui, action, label, current, width),
                                );
                                ui.add_space(3.0);
                            }
                        },
                    );
                }
            });
        }
        Situation::Desktop | Situation::Hold(_) => {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                merge_pick(&mut picked, mouse_visual(ui, 248.0, current));
                let rest = ui.available_width();
                merge_pick(&mut picked, keyboard_visual(ui, rest, current));
            });
            ui.add_space(6.0);
            merge_pick(&mut picked, desktop_visual(ui, current));
        }
    }
    picked
}
