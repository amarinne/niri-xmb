//! Keyboard page body: Niri keybind table and the live key board.

use crate::keymap;
use crate::widgets::section_card_keyed;
use crate::{ACCENT, BORDER, CARD, ERROR, FIELD_BG, StudioApp, TEXT, TEXT_DIM, TEXT_MUTED, WARN};
use eframe::egui;
use egui::{
    Align, Align2, Color32, CursorIcon, FontId, Layout, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

impl StudioApp {
    pub(crate) fn keyboard_section(&mut self, ui: &mut Ui) {
        self.section_header(ui);
        if self.keymap_at.elapsed() > Duration::from_secs(5) {
            self.reload_keymap();
        }
        let body = ui.available_size();
        self.keyboard_content(ui, body);
    }
}

impl StudioApp {
    pub(crate) fn connected_count(&self) -> usize {
        self.live
            .lock()
            .map(|live| {
                live.status["gamepad"]["connected"]
                    .as_array()
                    .map_or(0, Vec::len)
            })
            .unwrap_or(0)
    }

    pub(crate) fn gamepad_mode_name(&self) -> &'static str {
        let mode = self
            .live
            .lock()
            .ok()
            .and_then(|live| live.status["gamepad"]["mode"].as_str().map(str::to_string));
        match mode.as_deref() {
            Some("navi") => "navi",
            Some("game") => "game",
            _ => "off",
        }
    }

    fn keyboard_content(&mut self, ui: &mut Ui, body: Vec2) {
        let mapped_keys = self
            .keymap
            .effective()
            .filter_map(|bind| bind.key_id)
            .collect::<BTreeSet<_>>()
            .len();
        let extra_keys = self
            .keymap
            .effective()
            .filter(|bind| bind.key_id.is_none())
            .count();
        let duplicates = self
            .keymap
            .binds
            .iter()
            .filter(|bind| bind.duplicate)
            .count();
        section_card_keyed(
            ui,
            "keyboard-search",
            crate::i18n::label_for_key("ui.keyboard.search_group", "Search and Filter"),
            |ui| {
                self.keymap_toolbar(ui, mapped_keys, extra_keys, duplicates);
            },
        );
        ui.add_space(4.0);

        let pressed = pressed_key_ids(ui.ctx());
        let index = keymap_index(&self.keymap);
        let query = self.keymap_search.trim().to_ascii_lowercase();
        let selected = self.keymap_selected.clone();
        let mut filtered: Vec<&keymap::NiriBind> = self
            .keymap
            .binds
            .iter()
            .filter(|bind| selected.as_deref().is_none_or(|id| bind.key_id == Some(id)))
            .filter(|bind| query.is_empty() || keymap_matches(bind, &query))
            .collect();
        filtered.sort_by_key(|bind| bind.shadowed || bind.duplicate);

        let remaining = ui.available_size();
        let mut clicked = None;
        if body.x >= KEYBOARD_WIDE_MIN {
            // Wide layout: board on the left, bind table on the right. Cap the
            // board and reserve the table's minimum first, so the action
            // column gets the spare width instead of truncating.
            let (map_w, list_w) = keyboard_wide_widths(body.x);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(map_w, remaining.y),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_width(map_w);
                        section_card_keyed(
                            ui,
                            "keyboard-drawing",
                            crate::i18n::label_for_key("ui.keyboard.drawing_group", "Key Drawing"),
                            |ui| {
                                let (cap, stops) = Self::keyboard_map(
                                    self.keymap_selected.as_deref(),
                                    ui,
                                    &pressed,
                                    &index,
                                    &query,
                                );
                                clicked = cap;
                                self.content_focus.extend(stops);
                            },
                        );
                    },
                );
                // `add_space` already gets one item gap from the horizontal
                // layout; the split below budgets 14 px all told.
                ui.add_space((14.0 - ui.spacing().item_spacing.x).max(0.0));
                ui.allocate_ui_with_layout(
                    Vec2::new(list_w, remaining.y),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_width(list_w);
                        section_card_keyed(
                            ui,
                            "keyboard-results",
                            crate::i18n::label_for_key("ui.keyboard.results_group", "Results"),
                            |ui| {
                                self.content_focus.extend(keymap_list(
                                    ui,
                                    &filtered,
                                    remaining.y,
                                    &self.focus,
                                ));
                            },
                        );
                    },
                );
            });
        } else {
            // Stacked layout: give the board its natural height so the bind
            // table keeps the rest of the column.
            let cell = keyboard_cell(Vec2::new(remaining.x, remaining.y));
            let map_h = (KEYBOARD_ROWS * cell + 2.0 * KEYBOARD_PAD + 2.0)
                .max(150.0)
                .min(remaining.y * 0.55);
            ui.allocate_ui_with_layout(
                Vec2::new(remaining.x, map_h),
                Layout::top_down(Align::Min),
                |ui| {
                    section_card_keyed(
                        ui,
                        "keyboard-drawing",
                        crate::i18n::label_for_key("ui.keyboard.drawing_group", "Key Drawing"),
                        |ui| {
                            let (cap, stops) = Self::keyboard_map(
                                self.keymap_selected.as_deref(),
                                ui,
                                &pressed,
                                &index,
                                &query,
                            );
                            clicked = cap;
                            self.content_focus.extend(stops);
                        },
                    );
                },
            );
            ui.add_space(6.0);
            let list_h = (remaining.y - map_h - 8.0).max(80.0);
            section_card_keyed(
                ui,
                "keyboard-results",
                crate::i18n::label_for_key("ui.keyboard.results_group", "Results"),
                |ui| {
                    self.content_focus
                        .extend(keymap_list(ui, &filtered, list_h, &self.focus));
                },
            );
        }
        if let Some(id) = clicked {
            self.keymap_selected = if self.keymap_selected.as_deref() == Some(id) {
                None
            } else {
                Some(id.to_string())
            };
        }
    }

    fn keymap_toolbar(
        &mut self,
        ui: &mut Ui,
        mapped_keys: usize,
        extra_keys: usize,
        duplicates: usize,
    ) {
        ui.horizontal(|ui| {
            let label = ui.label("Search");
            crate::focus::mark_row(ui, label.rect, "Search");
            let filter = ui.add(
                egui::TextEdit::singleline(&mut self.keymap_search)
                    .hint_text("Filter action, hotkey, or title")
                    .desired_width(230.0),
            );
            self.text_stops.push((
                self.content_focus.len(),
                crate::osk::OskTarget::KeymapSearch,
            ));
            self.content_focus.push((filter.id, filter.rect));
            if !self.keymap_search.is_empty() {
                let clear = ui.small_button("Clear");
                self.content_focus.push((clear.id, clear.rect));
                if clear.clicked() {
                    self.keymap_search.clear();
                }
            }
            if let Some(selected) = self.keymap_selected.clone() {
                let chip = ui
                    .button(format!("{}  ×", keymap::key_label(&selected)))
                    .on_hover_text("Clear the selected key");
                self.content_focus.push((chip.id, chip.rect));
                if chip.clicked() {
                    self.keymap_selected = None;
                }
            }
            let reload = ui
                .button("Reload")
                .on_hover_text("Re-reads the Niri config and its includes");
            self.content_focus.push((reload.id, reload.rect));
            if reload.clicked() {
                self.reload_keymap();
            }
            let stats = format!(
                "{} binds · {mapped_keys} mapped keys · {extra_keys} extra keys · {} files",
                self.keymap.effective_count(),
                self.keymap.files.len()
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let status = ui.label(RichText::new(&stats).monospace().size(10.0).color(TEXT_DIM));
                let mut warnings = self.keymap.errors.clone();
                if duplicates > 0 {
                    warnings.push(format!("{duplicates} duplicate bindings"));
                }
                crate::widgets::warn_hover(ui, status.rect, warnings.join("\n"));
            });
        });
    }

    fn keyboard_map(
        selected: Option<&str>,
        ui: &mut Ui,
        pressed: &BTreeSet<&'static str>,
        index: &HashMap<&'static str, Vec<&keymap::NiriBind>>,
        query: &str,
    ) -> (Option<&'static str>, Vec<(egui::Id, Rect)>) {
        let avail = ui.available_size();
        let cell = keyboard_cell(avail);
        let board_size = keyboard_board_size(cell);
        if board_size.x > avail.x + 0.5 {
            // Too narrow for the minimum key size: keep the caps readable and
            // let the board scroll instead of squeezing or clipping it.
            let mut clicked = None;
            let mut stops = Vec::new();
            ScrollArea::horizontal()
                .id_salt("keyboard-map-scroll")
                .max_height(board_size.y + 12.0)
                .show(ui, |ui| {
                    ui.set_min_width(board_size.x);
                    let (cap, rows) =
                        Self::keyboard_board(selected, ui, pressed, index, query, cell);
                    clicked = cap;
                    stops = rows;
                });
            return (clicked, stops);
        }
        Self::keyboard_board(selected, ui, pressed, index, query, cell)
    }

    fn keyboard_board(
        selected: Option<&str>,
        ui: &mut Ui,
        pressed: &BTreeSet<&'static str>,
        index: &HashMap<&'static str, Vec<&keymap::NiriBind>>,
        query: &str,
        cell: f32,
    ) -> (Option<&'static str>, Vec<(egui::Id, Rect)>) {
        let legend_h = keyboard_legend_height(ui.available_size());
        let unit = cell / 4.0;
        let board_size = keyboard_board_size(cell);
        let (outer, _) = ui.allocate_exact_size(
            Vec2::new(
                ui.available_width().max(board_size.x),
                board_size.y + legend_h + 6.0,
            ),
            Sense::hover(),
        );
        let board = Rect::from_min_size(
            Pos2::new(outer.center().x - board_size.x / 2.0, outer.min.y),
            board_size,
        );
        let painter = ui.painter_at(outer);
        painter.rect_filled(board, 10.0, FIELD_BG);
        painter.rect_stroke(
            board,
            10.0,
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
        let mut clicked = None;
        let mut stops = Vec::new();
        for (row_index, keys) in keymap::ANSI_ROWS.iter().enumerate() {
            let y = board.min.y + KEYBOARD_PAD + row_index as f32 * cell;
            let mut x = board.min.x + KEYBOARD_PAD;
            for (id, units) in keys.iter() {
                let cap_width = *units as f32 * unit;
                if id.is_empty() {
                    x += cap_width;
                    continue;
                }
                let rows = keymap::TALL_KEYS
                    .iter()
                    .find(|(key, _)| key == id)
                    .map_or(1, |(_, rows)| *rows);
                let cap = crate::widgets::key_cap(Pos2::new(x, y), cell, *units, rows);
                let binds = index.get(id).map(Vec::as_slice).unwrap_or_default();
                let bound = binds.len();
                let is_pressed = pressed.contains(id);
                let is_selected = selected == Some(*id);
                let search_hit =
                    !query.is_empty() && binds.iter().any(|bind| keymap_matches(bind, query));
                let (fill, stroke) = if is_pressed {
                    (
                        Color32::from_rgba_unmultiplied(116, 162, 255, 110),
                        Stroke::new(1.5_f32, Color32::WHITE),
                    )
                } else if is_selected {
                    (Color32::from_rgb(46, 63, 90), Stroke::new(1.4_f32, ACCENT))
                } else if search_hit {
                    (Color32::from_rgb(64, 53, 30), Stroke::new(1.2_f32, WARN))
                } else if bound > 0 {
                    (
                        Color32::from_rgb(38, 50, 70),
                        Stroke::new(1.0_f32, Color32::from_rgb(78, 112, 166)),
                    )
                } else {
                    (
                        Color32::from_rgb(24, 27, 33),
                        Stroke::new(1.0_f32, Color32::from_rgb(35, 40, 48)),
                    )
                };
                painter.rect_filled(cap, 4.0, fill);
                painter.rect_stroke(cap, 4.0, stroke, StrokeKind::Inside);
                if bound > 1 {
                    painter.circle_filled(Pos2::new(cap.max.x - 4.5, cap.max.y - 4.5), 2.0, ACCENT);
                }
                let label = keymap::key_label(id);
                if !label.is_empty() {
                    // Fit wide labels such as "PrtSc" and "Enter" into narrow
                    // caps instead of letting them run past the key edge.
                    let height_size = (cell * 0.31).clamp(7.0, 13.0);
                    let width_size =
                        (cap.width() - 5.0) / (label.chars().count().max(1) as f32 * 0.62);
                    painter.text(
                        cap.center(),
                        Align2::CENTER_CENTER,
                        label,
                        FontId::monospace(height_size.min(width_size).max(6.0)),
                        if is_pressed {
                            Color32::WHITE
                        } else {
                            TEXT_MUTED
                        },
                    );
                }
                let response =
                    ui.interact(cap, ui.id().with(("keyboard-key", *id)), Sense::click());
                stops.push((response.id, response.rect));
                if response.clicked() {
                    clicked = Some(*id);
                }
                if response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    response.on_hover_ui(|ui| {
                        ui.label(RichText::new(keymap::key_label(id)).strong().size(12.0));
                        if binds.is_empty() {
                            ui.label(RichText::new("Unbound").size(10.0).color(TEXT_DIM));
                        }
                        for bind in binds.iter().take(6) {
                            ui.label(
                                RichText::new(format!(
                                    "{}   {}",
                                    bind.hotkey_text(),
                                    bind.action_text()
                                ))
                                .monospace()
                                .size(10.0)
                                .color(if bind.shadowed {
                                    TEXT_DIM
                                } else {
                                    TEXT
                                }),
                            );
                        }
                    });
                }
                x += cap_width;
            }
        }
        (clicked, stops)
    }

    fn reload_keymap(&mut self) {
        self.keymap = keymap::NiriKeymap::load_default();
        self.keymap_at = Instant::now();
    }
}

fn keymap_index(keymap: &keymap::NiriKeymap) -> HashMap<&'static str, Vec<&keymap::NiriBind>> {
    let mut index: HashMap<&'static str, Vec<&keymap::NiriBind>> = HashMap::new();
    for bind in keymap.effective() {
        if let Some(id) = bind.key_id {
            index.entry(id).or_default().push(bind);
        }
    }
    index
}

fn keymap_matches(bind: &keymap::NiriBind, query: &str) -> bool {
    bind.hotkey_text().to_ascii_lowercase().contains(query)
        || bind.action_text().to_ascii_lowercase().contains(query)
        || bind
            .title
            .as_deref()
            .is_some_and(|title| title.to_ascii_lowercase().contains(query))
}

/// The full-size ANSI board is 22.5 keys wide by 6 keys tall.
const KEYBOARD_COLUMNS: f32 = 22.5;
const KEYBOARD_ROWS: f32 = 6.0;
/// Space on each side of the key grid inside the board background.
const KEYBOARD_PAD: f32 = 5.0;
/// Largest 1u key edge. Without the cap a wide layout stretches one key across
/// the panel and the board stops reading as a keyboard.
const KEYBOARD_MAX_KEY: f32 = 40.0;
/// Smallest 1u key edge that still reads as a keyboard in a short layout.
const KEYBOARD_MIN_KEY: f32 = 9.0;
/// Width the bind table needs for its three columns beside the board.
const KEYBOARD_LIST_MIN: f32 = 420.0;
/// Widest board in the side-by-side layout. Above this the bind table gets
/// the extra width, so its action column stops truncating.
const KEYBOARD_BOARD_MAX: f32 = 720.0;
/// Below this page width the board stacks above the table: a full-size board
/// and the table no longer both fit at a readable key size.
const KEYBOARD_WIDE_MIN: f32 = 1080.0;

fn keyboard_legend_height(available: Vec2) -> f32 {
    let _ = available;
    0.0
}

/// Board and table widths for the side-by-side layout. The table keeps its
/// minimum when the page can spare it; the board cannot grow past its cap, so
/// wider pages give the spare width to the table.
fn keyboard_wide_widths(body_width: f32) -> (f32, f32) {
    let map_w = (body_width - KEYBOARD_LIST_MIN - 14.0).min(KEYBOARD_BOARD_MAX);
    let list_w = (body_width - map_w - 14.0).max(KEYBOARD_LIST_MIN);
    (map_w, list_w)
}

fn keyboard_board_size(cell: f32) -> Vec2 {
    Vec2::new(
        KEYBOARD_COLUMNS * cell + 2.0 * KEYBOARD_PAD,
        KEYBOARD_ROWS * cell + 2.0 * KEYBOARD_PAD,
    )
}

/// Fit the 22.5x6 unit board into the page, bounded by both dimensions so keys
/// stay square however the splitter is dragged. Below the minimum key size the
/// caller scrolls horizontally instead of clipping the board.
fn keyboard_cell(available: Vec2) -> f32 {
    ((available.x - 2.0 * KEYBOARD_PAD) / KEYBOARD_COLUMNS)
        .min(
            (available.y - keyboard_legend_height(available) - 2.0 * KEYBOARD_PAD - 2.0)
                / KEYBOARD_ROWS,
        )
        .clamp(KEYBOARD_MIN_KEY, KEYBOARD_MAX_KEY)
}

fn keymap_list(
    ui: &mut Ui,
    binds: &[&keymap::NiriBind],
    height: f32,
    focus: &crate::focus::FocusEngine,
) -> Vec<(egui::Id, Rect)> {
    let mut stops = Vec::new();
    let width = ui.available_width();
    let source_w = (width * 0.22).clamp(110.0, 170.0);
    let hotkey_w = (width * 0.30).clamp(120.0, 210.0);
    let action_w = (width - hotkey_w - source_w - 18.0).max(80.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        column_header(ui, "Hotkey", hotkey_w);
        column_header(ui, "Action", action_w);
        column_header(ui, "Source", source_w);
    });
    ui.add_space(2.0);
    ui.separator();
    ScrollArea::vertical()
        .id_salt("keymap-bind-list")
        .max_height((height - 32.0).max(40.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(width);
            if binds.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("No matching binds")
                        .size(11.0)
                        .color(TEXT_DIM),
                );
                return;
            }
            for (index, bind) in binds.iter().enumerate() {
                let key = format!(
                    "keyboard-result-{}-{}-{index}",
                    bind.file.display(),
                    bind.hotkey_text()
                );
                let group = crate::focus::open_group(ui, &key, &bind.hotkey_text(), false);
                let row = ui.vertical(|ui| {
                    let open = keymap_row(ui, bind, index, hotkey_w, action_w, source_w);
                    stops.push((open.id, open.rect));
                    crate::focus::reveal_focus(
                        ui,
                        open.rect,
                        focus.focused(open.id) && focus.scroll_pending(),
                    );
                    crate::focus::mark_row(
                        ui,
                        Rect::from_min_max(
                            open.rect.left_top() - Vec2::new(1.0, 0.0),
                            open.rect.left_bottom(),
                        ),
                        &bind.hotkey_text(),
                    );
                    let detail = open.id.with("detail");
                    let mut expanded = ui
                        .ctx()
                        .data_mut(|data| data.get_temp::<bool>(detail))
                        .unwrap_or(false);
                    if open.clicked() {
                        expanded = !expanded;
                    }
                    ui.ctx().data_mut(|data| data.insert_temp(detail, expanded));
                    if expanded {
                        ui.label(bind.action_text());
                        ui.label(bind.file.display().to_string());
                        if let Some(title) = &bind.title {
                            ui.label(title);
                        }
                    }
                });
                crate::focus::close_group(ui, group, row.response.rect);
            }
        });
    stops
}

/// Fixed-width, left-aligned cell. `Ui::add_sized` centers its widget, which
/// made table columns look ragged; this keeps every row on the same grid.
fn text_cell(ui: &mut Ui, width: f32, height: f32, text: RichText) -> egui::Response {
    ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.set_min_height(height);
            ui.add(egui::Label::new(text).truncate())
        },
    )
    .inner
}

fn column_header(ui: &mut Ui, label: &str, width: f32) {
    text_cell(
        ui,
        width,
        18.0,
        RichText::new(label).size(10.0).color(TEXT_DIM),
    );
}

fn keymap_row(
    ui: &mut Ui,
    bind: &keymap::NiriBind,
    index: usize,
    hotkey_w: f32,
    action_w: f32,
    source_w: f32,
) -> egui::Response {
    let fill = if index % 2 == 1 {
        CARD
    } else {
        Color32::TRANSPARENT
    };
    egui::Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin::symmetric(2, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let hotkey_color = if bind.duplicate {
                    ERROR
                } else if bind.shadowed {
                    TEXT_DIM
                } else {
                    TEXT
                };
                let hotkey = ui
                    .allocate_ui_with_layout(
                        Vec2::new(hotkey_w, 19.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_min_width(hotkey_w);
                            ui.add(
                                egui::Button::new(
                                    RichText::new(bind.hotkey_text())
                                        .monospace()
                                        .size(11.0)
                                        .color(hotkey_color),
                                )
                                // A long chord stays inside its column; the
                                // row hover shows the full text.
                                .truncate()
                                .frame(false),
                            )
                        },
                    )
                    .inner;
                let action = text_cell(
                    ui,
                    action_w,
                    19.0,
                    RichText::new(bind.action_text())
                        .monospace()
                        .size(11.0)
                        .color(if bind.shadowed { TEXT_DIM } else { TEXT_MUTED }),
                );
                let source = bind.file.file_name().and_then(|name| name.to_str());
                let detail = text_cell(
                    ui,
                    source_w,
                    19.0,
                    RichText::new(source.unwrap_or(""))
                        .size(10.5)
                        .color(if bind.duplicate {
                            ERROR
                        } else if bind.shadowed {
                            WARN
                        } else {
                            TEXT_DIM
                        }),
                );
                let hover = format!(
                    "{}\n{}\n{}\n{}",
                    bind.hotkey_text(),
                    bind.action_text(),
                    bind.title.as_deref().unwrap_or("(no overlay title)"),
                    bind.file.display()
                );
                if bind.duplicate {
                    crate::widgets::warn_hover(
                        ui,
                        hotkey.rect,
                        "Niri refuses to start when one binds block repeats a key",
                    );
                } else if bind.shadowed {
                    crate::widgets::warn_hover(ui, hotkey.rect, "A later bind replaces this one");
                }
                action.on_hover_text(&hover);
                detail.on_hover_text(&hover);
                hotkey.on_hover_text(&hover)
            })
            .inner
        })
        .inner
}

fn pressed_key_ids(ctx: &egui::Context) -> BTreeSet<&'static str> {
    let mut pressed = BTreeSet::new();
    ctx.input(|input| {
        for key in &input.keys_down {
            if let Some(id) = egui_key_id(*key) {
                pressed.insert(id);
            }
        }
        let modifiers = input.modifiers;
        if modifiers.shift {
            pressed.insert("shiftleft");
        }
        if modifiers.ctrl {
            pressed.insert("ctrlleft");
        }
        if modifiers.alt {
            pressed.insert("altleft");
        }
        if modifiers.mac_cmd {
            pressed.insert("superleft");
        }
    });
    pressed
}

fn egui_key_id(key: egui::Key) -> Option<&'static str> {
    Some(match key {
        egui::Key::A => "a",
        egui::Key::B => "b",
        egui::Key::C => "c",
        egui::Key::D => "d",
        egui::Key::E => "e",
        egui::Key::F => "f",
        egui::Key::G => "g",
        egui::Key::H => "h",
        egui::Key::I => "i",
        egui::Key::J => "j",
        egui::Key::K => "k",
        egui::Key::L => "l",
        egui::Key::M => "m",
        egui::Key::N => "n",
        egui::Key::O => "o",
        egui::Key::P => "p",
        egui::Key::Q => "q",
        egui::Key::R => "r",
        egui::Key::S => "s",
        egui::Key::T => "t",
        egui::Key::U => "u",
        egui::Key::V => "v",
        egui::Key::W => "w",
        egui::Key::X => "x",
        egui::Key::Y => "y",
        egui::Key::Z => "z",
        egui::Key::Num0 => "0",
        egui::Key::Num1 => "1",
        egui::Key::Num2 => "2",
        egui::Key::Num3 => "3",
        egui::Key::Num4 => "4",
        egui::Key::Num5 => "5",
        egui::Key::Num6 => "6",
        egui::Key::Num7 => "7",
        egui::Key::Num8 => "8",
        egui::Key::Num9 => "9",
        egui::Key::ArrowUp => "up",
        egui::Key::ArrowDown => "down",
        egui::Key::ArrowLeft => "left",
        egui::Key::ArrowRight => "right",
        egui::Key::Escape => "escape",
        egui::Key::Tab => "tab",
        egui::Key::Backspace => "backspace",
        egui::Key::Enter => "return",
        egui::Key::Space => "space",
        egui::Key::Insert => "insert",
        egui::Key::Delete => "delete",
        egui::Key::Minus => "minus",
        egui::Key::Equals => "equal",
        egui::Key::Comma => "comma",
        egui::Key::Period => "period",
        egui::Key::Slash => "slash",
        egui::Key::Backslash => "backslash",
        egui::Key::Semicolon => "semicolon",
        egui::Key::Quote => "quote",
        egui::Key::Backtick => "grave",
        egui::Key::OpenBracket => "bracketleft",
        egui::Key::CloseBracket => "bracketright",
        egui::Key::F1 => "f1",
        egui::Key::F2 => "f2",
        egui::Key::F3 => "f3",
        egui::Key::F4 => "f4",
        egui::Key::F5 => "f5",
        egui::Key::F6 => "f6",
        egui::Key::F7 => "f7",
        egui::Key::F8 => "f8",
        egui::Key::F9 => "f9",
        egui::Key::F10 => "f10",
        egui::Key::F11 => "f11",
        egui::Key::F12 => "f12",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_layout_reserves_the_action_table() {
        // At the breakpoint the table gets its minimum; the board yields.
        let (map, list) = keyboard_wide_widths(KEYBOARD_WIDE_MIN);
        assert!(map <= KEYBOARD_BOARD_MAX);
        assert!(list >= KEYBOARD_LIST_MIN);
        // Wider pages grow the table, not the board, past the cap.
        let (wide_map, wide_list) = keyboard_wide_widths(1800.0);
        assert_eq!(wide_map, KEYBOARD_BOARD_MAX);
        assert_eq!(wide_list, 1800.0 - KEYBOARD_BOARD_MAX - 14.0);
        assert!(wide_list > list);
        // Columns plus the gap fit the page exactly.
        assert!((map + list + 14.0 - KEYBOARD_WIDE_MIN).abs() < 0.5);
    }

    #[test]
    fn keyboard_cell_keeps_key_proportions() {
        // Wide layouts must not stretch one key across the panel.
        let wide = keyboard_cell(Vec2::new(1800.0, 400.0));
        assert_eq!(wide, KEYBOARD_MAX_KEY);

        // Short layouts are height-bound, so keys shrink with them.
        let tall = keyboard_cell(Vec2::new(1800.0, 300.0));
        let short = keyboard_cell(Vec2::new(1800.0, 120.0));
        assert!(short < tall);
        assert!(KEYBOARD_ROWS * short <= 120.0);
    }

    #[test]
    fn keyboard_cell_fits_the_dock_budget() {
        for height in [90.0_f32, 120.0, 215.0, 360.0, 700.0] {
            let available = Vec2::new(1200.0, height);
            let cell = keyboard_cell(available);
            let board =
                keyboard_board_size(cell) + Vec2::new(0.0, keyboard_legend_height(available));
            assert!(
                board.x <= available.x,
                "{height}: board wider than the dock"
            );
            assert!(
                board.y <= available.y,
                "{height}: board taller than the dock"
            );
        }
        // Width-bound layouts still respect the column budget.
        let narrow = keyboard_cell(Vec2::new(240.0, 400.0));
        assert!(keyboard_board_size(narrow).x <= 240.0);
    }

    #[test]
    fn full_size_board_stays_readable_at_studio_widths() {
        for width in [660.0_f32, 900.0, 1200.0] {
            let cell = keyboard_cell(Vec2::new(width, 600.0));
            assert!(cell >= 20.0, "{width}: key is too small at {cell}");
            assert!(keyboard_board_size(cell).x <= width + 0.5);
        }
    }

    #[test]
    fn keyboard_scrolls_instead_of_clipping_below_the_minimum() {
        let narrow = Vec2::new(180.0, 400.0);
        let cell = keyboard_cell(narrow);
        assert_eq!(cell, KEYBOARD_MIN_KEY);
        assert!(keyboard_board_size(cell).x > narrow.x);
    }
}
