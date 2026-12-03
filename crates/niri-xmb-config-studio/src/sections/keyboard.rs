//! Keyboard page body: Niri keybind table and the live key board.

use crate::keymap;
use crate::shortcuts::{self, Entry, Inventory, InventoryFilter, ScopeCategory};
use crate::widgets::section_card_keyed;
use crate::{
    ACCENT, BORDER, CARD, ERROR, FIELD_BG, KEY_CAP_BOUND, OK, StudioApp, TEXT, TEXT_DIM,
    TEXT_MUTED, WARN,
};
use eframe::egui;
use egui::{
    Align, Align2, Color32, CursorIcon, FontId, Layout, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

impl StudioApp {
    pub(crate) fn keyboard_section(&mut self, ui: &mut Ui) {
        if !self.shortcuts_loaded {
            self.reload_keymap();
        } else if self.keymap_at.elapsed() > Duration::from_secs(5) {
            // Keep the 5 s niri refresh, but do not rescan every installed
            // component on a timer. Explicit Reload does the full discovery.
            self.reload_keymap_niri();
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
        section_card_keyed(
            ui,
            "keyboard-search",
            crate::i18n::label_for_key("ui.keyboard.search_group", "Search and Filter"),
            |ui| {
                self.keymap_toolbar(ui);
            },
        );
        ui.add_space(4.0);
        section_card_keyed(
            ui,
            "keyboard-coverage",
            crate::i18n::label_for_key("ui.keyboard.coverage_group", "Source Coverage"),
            |ui| {
                coverage_list(ui, &self.shortcuts);
            },
        );
        ui.add_space(4.0);

        let pressed = pressed_key_ids(ui.ctx());
        let index = shortcut_index(&self.shortcuts);
        let query = self.keymap_search.trim().to_ascii_lowercase();
        let selected = self.keymap_selected.clone();
        let filter = InventoryFilter {
            query: &self.keymap_search,
            owner: self.shortcut_owner.as_deref(),
            context: self.shortcut_context,
            conflicts_only: self.shortcut_conflicts_only,
        };
        let filtered: Vec<&Entry> = self
            .shortcuts
            .filtered(&filter)
            .into_iter()
            .filter(|entry| {
                selected
                    .as_deref()
                    .is_none_or(|id| entry.chord.key_id() == Some(id))
            })
            .collect();

        let remaining = ui.available_size();
        let mut clicked = None;
        if body.x >= KEYBOARD_WIDE_MIN {
            let (map_w, list_w) = keyboard_wide_widths(body.x);
            let list_h = remaining.y.max(260.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(map_w, list_h),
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
                                    &self.shortcuts,
                                );
                                clicked = cap;
                                self.content_focus.extend(stops);
                            },
                        );
                    },
                );
                ui.add_space((14.0 - ui.spacing().item_spacing.x).max(0.0));
                ui.allocate_ui_with_layout(
                    Vec2::new(list_w, list_h),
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
                                    list_h,
                                    &self.focus,
                                    &self.shortcuts,
                                ));
                            },
                        );
                    },
                );
            });
        } else {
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
                        &self.shortcuts,
                    );
                    clicked = cap;
                    self.content_focus.extend(stops);
                },
            );
            ui.add_space(6.0);
            let list_h = ui.available_height().max(260.0);
            section_card_keyed(
                ui,
                "keyboard-results",
                crate::i18n::label_for_key("ui.keyboard.results_group", "Results"),
                |ui| {
                    self.content_focus.extend(keymap_list(
                        ui,
                        &filtered,
                        list_h,
                        &self.focus,
                        &self.shortcuts,
                    ));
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

    fn keymap_toolbar(&mut self, ui: &mut Ui) {
        let active: Vec<&Entry> = self
            .shortcuts
            .entries
            .iter()
            .filter(|entry| entry.active_action())
            .collect();
        let mapped_keys = active
            .iter()
            .filter_map(|entry| entry.chord.key_id())
            .collect::<BTreeSet<_>>()
            .len();
        let extra_keys = active
            .iter()
            .filter(|entry| entry.chord.key_id().is_none())
            .count();
        let duplicates = self
            .keymap
            .binds
            .iter()
            .filter(|bind| bind.duplicate)
            .count();
        ui.horizontal(|ui| {
            let label = ui.label("Search");
            crate::focus::mark_row(ui, label.rect, "Search");
            let filter = ui.add(
                egui::TextEdit::singleline(&mut self.keymap_search)
                    .hint_text("Filter chord, action, owner, source, or context")
                    .desired_width(260.0),
            );
            crate::focus::mark_local_text(ui, filter.id);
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
                .on_hover_text("Re-reads every readable shortcut source");
            self.content_focus.push((reload.id, reload.rect));
            if reload.clicked() {
                self.reload_keymap();
            }
        });
        ui.horizontal_wrapped(|ui| {
            let owners = self.shortcuts.owners();
            let owner_step = crate::widgets::combo_arrow_step(ui, "keymap-owner-filter");
            if owner_step != 0 {
                let total = (owners.len() + 1) as isize;
                let current = self
                    .shortcut_owner
                    .as_deref()
                    .and_then(|active| owners.iter().position(|owner| owner == active))
                    .map_or(0_isize, |index| index as isize + 1);
                let next = (current + owner_step as isize).rem_euclid(total) as usize;
                self.shortcut_owner = next.checked_sub(1).and_then(|i| owners.get(i).cloned());
            }
            let owner_label = self.shortcut_owner.as_deref().unwrap_or("All Owners");
            let owner_response = egui::ComboBox::from_id_salt("keymap-owner-filter")
                .width(130.0)
                .selected_text(owner_label)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(self.shortcut_owner.is_none(), "All Owners")
                        .clicked()
                    {
                        self.shortcut_owner = None;
                    }
                    for owner in &owners {
                        if ui
                            .selectable_label(
                                self.shortcut_owner.as_deref() == Some(owner.as_str()),
                                owner,
                            )
                            .clicked()
                        {
                            self.shortcut_owner = Some(owner.clone());
                        }
                    }
                })
                .response;
            self.content_focus
                .push((owner_response.id, owner_response.rect));
            let context_choices = [
                None,
                Some(ScopeCategory::Global),
                Some(ScopeCategory::Mode),
                Some(ScopeCategory::Unknown),
            ];
            let context_step = crate::widgets::combo_arrow_step(ui, "keymap-context-filter");
            if context_step != 0 {
                let total = context_choices.len() as isize;
                let current = context_choices
                    .iter()
                    .position(|choice| *choice == self.shortcut_context)
                    .unwrap_or(0) as isize;
                let next = (current + context_step as isize).rem_euclid(total) as usize;
                self.shortcut_context = context_choices[next];
            }
            let context_label = self
                .shortcut_context
                .map_or("All Contexts", ScopeCategory::label);
            let context_response = egui::ComboBox::from_id_salt("keymap-context-filter")
                .width(120.0)
                .selected_text(context_label)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(self.shortcut_context.is_none(), "All Contexts")
                        .clicked()
                    {
                        self.shortcut_context = None;
                    }
                    for context in [
                        ScopeCategory::Global,
                        ScopeCategory::Mode,
                        ScopeCategory::Unknown,
                    ] {
                        if ui
                            .selectable_label(
                                self.shortcut_context == Some(context),
                                context.label(),
                            )
                            .clicked()
                        {
                            self.shortcut_context = Some(context);
                        }
                    }
                })
                .response;
            self.content_focus
                .push((context_response.id, context_response.rect));
            let conflicts = ui.selectable_label(
                self.shortcut_conflicts_only,
                crate::i18n::label_for_key("ui.keyboard.conflicts_only", "Conflicts Only"),
            );
            self.content_focus.push((conflicts.id, conflicts.rect));
            if conflicts.clicked() {
                self.shortcut_conflicts_only = !self.shortcut_conflicts_only;
            }
            let stats = format!(
                "{} entries · {} active · {} mapped keys · {extra_keys} extra keys · {} conflicts · {} disabled · {} sources",
                self.shortcuts.entries.len(),
                self.shortcuts.active_count(),
                mapped_keys,
                self.shortcuts.conflicts.len(),
                self.shortcuts.disabled_count(),
                self.shortcuts.coverage.len()
            );
            let status = ui.label(RichText::new(&stats).monospace().size(10.0).color(TEXT_DIM));
            let mut warnings = self.keymap.errors.clone();
            if duplicates > 0 {
                warnings.push(format!("{duplicates} duplicate bindings"));
            }
            for coverage in &self.shortcuts.coverage {
                if coverage.state != shortcuts::CoverageState::Complete {
                    warnings.push(format!(
                        "{}: {} ({})",
                        coverage.owner,
                        coverage.state.label(),
                        coverage.detail
                    ));
                }
            }
            crate::widgets::warn_hover(ui, status.rect, warnings.join("\n"));
        });
    }

    fn keyboard_map(
        selected: Option<&str>,
        ui: &mut Ui,
        pressed: &BTreeSet<&'static str>,
        index: &HashMap<&'static str, Vec<&Entry>>,
        query: &str,
        inventory: &Inventory,
    ) -> (Option<&'static str>, Vec<(egui::Id, Rect)>) {
        let avail = ui.available_size();
        // Size from the card width inside the page's vertical ScrollArea so
        // cards above (Search, Source Coverage) never crush the keyboard down
        // to leftover viewport height. KEYBOARD_MAX_KEY caps the maximum size.
        let cell = keyboard_cell(Vec2::new(avail.x, f32::INFINITY));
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
                        Self::keyboard_board(selected, ui, pressed, index, query, inventory, cell);
                    clicked = cap;
                    stops = rows;
                });
            return (clicked, stops);
        }
        Self::keyboard_board(selected, ui, pressed, index, query, inventory, cell)
    }

    fn keyboard_board(
        selected: Option<&str>,
        ui: &mut Ui,
        pressed: &BTreeSet<&'static str>,
        index: &HashMap<&'static str, Vec<&Entry>>,
        query: &str,
        inventory: &Inventory,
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
                let conflicted = binds.iter().any(|bind| !bind.conflicts.is_empty());
                let (fill, stroke) = if is_pressed {
                    (
                        crate::style::with_alpha(crate::style::ACCENT, 110),
                        Stroke::new(1.5_f32, crate::style::WHITE),
                    )
                } else if is_selected {
                    (crate::style::KEY_CAP_HOVER, Stroke::new(1.4_f32, ACCENT))
                } else if search_hit {
                    (crate::style::KEY_CAP_WARN, Stroke::new(1.2_f32, WARN))
                } else if conflicted {
                    (KEY_CAP_BOUND, Stroke::new(1.2_f32, ERROR))
                } else if bound > 0 {
                    (
                        KEY_CAP_BOUND,
                        Stroke::new(1.0_f32, crate::style::KEY_CAP_FOCUS_BORDER),
                    )
                } else {
                    (
                        crate::style::KEY_CAP_IDLE,
                        Stroke::new(1.0_f32, crate::style::KEY_CAP_IDLE_BORDER),
                    )
                };
                painter.rect_filled(cap, 4.0, fill);
                painter.rect_stroke(cap, 4.0, stroke, StrokeKind::Inside);
                if conflicted {
                    painter.circle_filled(Pos2::new(cap.max.x - 4.5, cap.max.y - 4.5), 2.0, ERROR);
                } else if bound > 1 {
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
                            crate::style::WHITE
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
                                    "{}   {}   ({})",
                                    bind.chord.display_text(),
                                    bind.action,
                                    bind.owner
                                ))
                                .monospace()
                                .size(10.0)
                                .color(if bind.active() {
                                    TEXT
                                } else {
                                    TEXT_DIM
                                }),
                            );
                            let conflict = inventory.conflict_text(bind);
                            if !conflict.is_empty() {
                                ui.label(RichText::new(conflict).size(9.5).color(TEXT_MUTED));
                            }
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
        self.shortcuts =
            shortcuts::Inventory::build(self.keymap.clone(), shortcuts::Paths::from_env());
        self.keymap_at = Instant::now();
        self.shortcuts_loaded = true;
    }

    fn reload_keymap_niri(&mut self) {
        self.keymap = keymap::NiriKeymap::load_default();
        self.shortcuts
            .replace_niri(&self.keymap, &shortcuts::Paths::from_env());
        self.keymap_at = Instant::now();
    }
}

fn shortcut_index(inventory: &Inventory) -> HashMap<&'static str, Vec<&Entry>> {
    let mut index: HashMap<&'static str, Vec<&Entry>> = HashMap::new();
    for entry in &inventory.entries {
        if let Some(id) = entry.chord.key_id()
            && entry.active_action()
        {
            index.entry(id).or_default().push(entry);
        }
    }
    index
}

fn keymap_matches(entry: &Entry, query: &str) -> bool {
    entry
        .chord
        .display_text()
        .to_ascii_lowercase()
        .contains(query)
        || entry.chord.raw.to_ascii_lowercase().contains(query)
        || entry.action.to_ascii_lowercase().contains(query)
        || entry.owner.to_ascii_lowercase().contains(query)
        || entry.scope.label().to_ascii_lowercase().contains(query)
        || entry
            .sources
            .iter()
            .any(|source| source.display().to_ascii_lowercase().contains(query))
}

fn coverage_list(ui: &mut Ui, inventory: &Inventory) {
    let width = ui.available_width();
    ScrollArea::vertical()
        .id_salt("keyboard-coverage-list")
        .max_height(140.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(width);
            for coverage in &inventory.coverage {
                let state_color = match coverage.state {
                    shortcuts::CoverageState::Complete => OK,
                    shortcuts::CoverageState::Partial
                    | shortcuts::CoverageState::ManualImportNeeded => WARN,
                    shortcuts::CoverageState::Unreadable => ERROR,
                };
                let response = ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(coverage.state.label())
                            .monospace()
                            .size(9.5)
                            .color(state_color),
                    );
                    ui.label(RichText::new(&coverage.owner).size(10.5).color(TEXT_MUTED));
                    ui.label(
                        RichText::new(format!("{} entries", coverage.entries))
                            .size(9.5)
                            .color(TEXT_DIM),
                    );
                    if coverage.state != shortcuts::CoverageState::Complete {
                        ui.label(RichText::new(&coverage.detail).size(9.0).color(TEXT_DIM));
                    }
                });
                let mut hover = coverage.detail.clone();
                for source in &coverage.sources {
                    hover.push('\n');
                    hover.push_str(&source.display().to_string());
                }
                for evidence in &coverage.evidence {
                    hover.push('\n');
                    hover.push_str(evidence);
                }
                response.response.on_hover_text(hover);
            }
        });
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
/// Width the bind table needs for its five columns beside the board.
const KEYBOARD_LIST_MIN: f32 = 620.0;
/// Widest board in the side-by-side layout. Above this the bind table gets
/// the extra width, so its action column stops truncating.
const KEYBOARD_BOARD_MAX: f32 = 700.0;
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
    entries: &[&Entry],
    height: f32,
    focus: &crate::focus::FocusEngine,
    inventory: &Inventory,
) -> Vec<(egui::Id, Rect)> {
    let mut stops = Vec::new();
    let width = ui.available_width();
    let columns = KeymapColumns::for_width(width);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        column_header(ui, "Chord", columns.chord);
        column_header(ui, "Action", columns.action);
        column_header(ui, "Owner", columns.owner);
        column_header(ui, "Context", columns.context);
        column_header(ui, "Source", columns.source);
    });
    ui.add_space(2.0);
    ui.separator();
    ScrollArea::vertical()
        .id_salt("keymap-bind-list")
        .max_height((height - 32.0).max(40.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(width);
            if entries.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("No matching shortcuts")
                        .size(11.0)
                        .color(TEXT_DIM),
                );
                return;
            }
            for (index, entry) in entries.iter().enumerate() {
                let label = entry.chord.display_text();
                let key = format!("keyboard-result-{}-{}-{index}", entry.id, label);
                let group = crate::focus::open_group(ui, &key, &label, false);
                let row = ui.vertical(|ui| {
                    let open = keymap_row(ui, entry, index, columns, inventory);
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
                        &label,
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
                        ui.label(
                            RichText::new(format!("Raw: {}", entry.chord.raw))
                                .monospace()
                                .size(10.0)
                                .color(TEXT_DIM),
                        );
                        ui.label(
                            RichText::new(format!("Canonical: {}", entry.chord.canonical_text()))
                                .monospace()
                                .size(10.0)
                                .color(TEXT_DIM),
                        );
                        ui.label(entry.action.clone());
                        if let Some(detail) = &entry.detail {
                            ui.label(detail.clone());
                        }
                        ui.label(format!(
                            "State: {} · {} · {}",
                            entry.state_label(),
                            entry.provenance.label(),
                            entry.kind.as_str()
                        ));
                        for source in &entry.sources {
                            ui.label(source.display());
                        }
                        for note in &entry.uncertainty {
                            ui.label(RichText::new(note).size(10.0).color(TEXT_DIM));
                        }
                        let conflict = inventory.conflict_text(entry);
                        if !conflict.is_empty() {
                            ui.label(RichText::new(conflict).size(10.0).color(TEXT_MUTED));
                        }
                        if let Some(coverage) = inventory.coverage_for(&entry.component) {
                            ui.label(
                                RichText::new(format!(
                                    "Coverage: {} - {}",
                                    coverage.state.label(),
                                    coverage.detail
                                ))
                                .size(10.0)
                                .color(
                                    if coverage.state == shortcuts::CoverageState::Complete {
                                        OK
                                    } else {
                                        TEXT_MUTED
                                    },
                                ),
                            );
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

#[derive(Clone, Copy)]
struct KeymapColumns {
    chord: f32,
    action: f32,
    owner: f32,
    context: f32,
    source: f32,
}

impl KeymapColumns {
    fn for_width(width: f32) -> Self {
        let chord = (width * 0.22).clamp(130.0, 190.0);
        let owner = (width * 0.13).clamp(80.0, 120.0);
        let context = (width * 0.15).clamp(90.0, 150.0);
        let source = (width * 0.16).clamp(90.0, 150.0);
        let action = (width - chord - owner - context - source - 40.0).max(80.0);
        Self {
            chord,
            action,
            owner,
            context,
            source,
        }
    }
}

fn keymap_row(
    ui: &mut Ui,
    entry: &Entry,
    index: usize,
    columns: KeymapColumns,
    inventory: &Inventory,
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
                let chord_color = if entry.duplicate {
                    ERROR
                } else if entry.shadowed || entry.effective_enabled() == shortcuts::Enabled::No {
                    TEXT_DIM
                } else if !entry.conflicts.is_empty() {
                    WARN
                } else {
                    TEXT
                };
                let chord = ui
                    .allocate_ui_with_layout(
                        Vec2::new(columns.chord, 19.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_min_width(columns.chord);
                            ui.add(
                                egui::Button::new(
                                    RichText::new(entry.chord.display_text())
                                        .monospace()
                                        .size(11.0)
                                        .color(chord_color),
                                )
                                .truncate()
                                .frame(false),
                            )
                        },
                    )
                    .inner;
                let action_text = if entry.active() {
                    entry.action.clone()
                } else {
                    format!("{}  ·  {}", entry.action, entry.state_label())
                };
                let action = text_cell(
                    ui,
                    columns.action,
                    19.0,
                    RichText::new(action_text)
                        .monospace()
                        .size(11.0)
                        .color(if entry.active() { TEXT_MUTED } else { TEXT_DIM }),
                );
                let owner = text_cell(
                    ui,
                    columns.owner,
                    19.0,
                    RichText::new(&entry.owner).size(10.5).color(TEXT_MUTED),
                );
                let context = text_cell(
                    ui,
                    columns.context,
                    19.0,
                    RichText::new(entry.scope.label())
                        .size(10.0)
                        .color(TEXT_DIM),
                );
                let source = text_cell(
                    ui,
                    columns.source,
                    19.0,
                    RichText::new(entry.source_label())
                        .size(10.0)
                        .color(if entry.duplicate {
                            ERROR
                        } else if entry.shadowed
                            || entry.effective_enabled() != shortcuts::Enabled::Yes
                        {
                            WARN
                        } else {
                            TEXT_DIM
                        }),
                );
                let mut hover = format!(
                    "{}\n{}\n{}\n{}",
                    entry.chord.display_text(),
                    entry.action,
                    entry.scope.label(),
                    entry.source_text()
                );
                if let Some(detail) = &entry.detail {
                    hover.push('\n');
                    hover.push_str(detail);
                }
                if entry.effective_enabled() == shortcuts::Enabled::Unknown {
                    hover.push_str("\nEnable state not established");
                }
                for note in &entry.uncertainty {
                    hover.push('\n');
                    hover.push_str(note);
                }
                let conflict = inventory.conflict_text(entry);
                if !conflict.is_empty() {
                    hover.push('\n');
                    hover.push_str(&conflict);
                }
                if entry.duplicate {
                    crate::widgets::warn_hover(
                        ui,
                        chord.rect,
                        "Niri refuses to start when one binds block repeats a key",
                    );
                } else if !entry.conflicts.is_empty() {
                    crate::widgets::warn_hover(ui, chord.rect, &conflict);
                } else if entry.shadowed {
                    crate::widgets::warn_hover(ui, chord.rect, "A later bind replaces this one");
                } else if entry.effective_enabled() == shortcuts::Enabled::No {
                    crate::widgets::warn_hover(ui, chord.rect, "Configured but disabled");
                } else if entry.effective_enabled() == shortcuts::Enabled::Unknown {
                    crate::widgets::warn_hover(ui, chord.rect, "Enable state not established");
                }
                action.on_hover_text(&hover);
                owner.on_hover_text(&hover);
                context.on_hover_text(&hover);
                source.on_hover_text(&hover);
                chord.on_hover_text(&hover)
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

    #[test]
    fn keyboard_owner_and_context_filter_combos_register_choice_and_step() {
        let config = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config/niri-xmb.toml.example"
        ));
        let mut harness = egui_kittest::Harness::builder()
            .with_size([1200.0, 900.0])
            .build_eframe(|cc| StudioApp::new(cc, config, crate::journey::daemon_binary()));
        harness.state_mut().section = crate::Section::Keyboard;
        harness.step();
        harness.step();

        let owner_id = harness
            .state()
            .focus
            .nodes()
            .iter()
            .find(|node| {
                node.field_kind() == Some(crate::focus::FieldKind::Choice)
                    && harness.ctx.read_response(node.id).is_some()
            })
            .expect("owner filter combo registered as FieldKind::Choice")
            .id;
        let choice_ids: Vec<egui::Id> = harness
            .state()
            .focus
            .nodes()
            .iter()
            .filter(|node| node.field_kind() == Some(crate::focus::FieldKind::Choice))
            .map(|node| node.id)
            .collect();
        assert!(
            choice_ids.len() >= 2,
            "both owner and context filter combos must register FieldKind::Choice: {choice_ids:?}"
        );
        let context_id = choice_ids[1];
        let _ = owner_id;

        // Stepping context filter cycles from None ("All Contexts") to Global.
        assert_eq!(harness.state().shortcut_context, None);
        crate::focus::request_step(&harness.ctx, context_id, 1);
        harness.step();
        assert_eq!(
            harness.state().shortcut_context,
            Some(ScopeCategory::Global)
        );
    }

    #[test]
    fn stacked_key_drawing_scales_to_card_width_on_short_viewports() {
        let config = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config/niri-xmb.toml.example"
        ));
        // At 960x600 (fit_zoom 0.8 -> 1200x750 layout points), the body width
        // (~988 pt) stays below KEYBOARD_WIDE_MIN (1080 pt), exercising the
        // stacked Key Drawing layout on a short viewport.
        let mut harness = egui_kittest::Harness::builder()
            .with_size([960.0, 600.0])
            .build_eframe(|cc| StudioApp::new(cc, config, crate::journey::daemon_binary()));
        harness.state_mut().user_zoom = 1.0;
        harness.state_mut().fit_zoom = None;
        harness.state_mut().section = crate::Section::Keyboard;
        harness.step();
        harness.step();

        let key_rects: Vec<Rect> = harness
            .state()
            .content_focus
            .iter()
            .filter_map(|(_, rect)| {
                let is_key = rect.height() >= 30.0
                    && rect.height() <= KEYBOARD_MAX_KEY * 2.0
                    && rect.width() >= 30.0
                    && rect.width() <= KEYBOARD_MAX_KEY * 7.0;
                is_key.then_some(*rect)
            })
            .collect();
        assert!(
            key_rects.len() >= 80,
            "expected full ANSI key caps to be >= 30pt tall (got {} caps)",
            key_rects.len()
        );
        let min_x = key_rects
            .iter()
            .map(|r| r.min.x)
            .fold(f32::INFINITY, f32::min);
        let max_x = key_rects
            .iter()
            .map(|r| r.max.x)
            .fold(f32::NEG_INFINITY, f32::max);
        let span = max_x - min_x;
        assert!(
            span > 750.0,
            "stacked Key Drawing should fill card width instead of shrinking to leftover height (got span {span:.1}px)"
        );
    }
}
