//! Square cross-hotbar slots share their order with the passive runtime guide.
use super::*;
use crate::widgets::DragButton;
use niri_xmb::xhb_grid::{CODES, POSITIONS, WIDTH};

/// Slots stay compact so the mark and the action label share a small box
/// instead of floating in a mostly empty square.
const SLOT_UNIT_MAX: f32 = 60.0;
const SLOT_GAP: f32 = 5.0;
const BADGE_SIZE: f32 = 15.0;

const _: () = assert!(SLOT_UNIT_MAX <= 60.0);

/// The small icon badge overlaps the slot's top-left corner.
fn slot_badge_rect(slot: Rect) -> Rect {
    Rect::from_min_size(
        slot.left_top() - egui::vec2(3.0, 3.0),
        Vec2::splat(BADGE_SIZE),
    )
}

impl StudioApp {
    pub(super) fn set_grid(&mut self, ui: &mut Ui, selected: usize) {
        let unit = (ui.available_width() / WIDTH).min(SLOT_UNIT_MAX);
        let (area, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), unit * 3. + 42.),
            Sense::hover(),
        );
        let mut picked = None;
        let mut dropped = None;
        for set in [selected] {
            let top = area.top() + 5.;
            let left = area.left();
            let accent = ACCENT;
            ui.painter().text(
                egui::pos2(left, top),
                egui::Align2::LEFT_TOP,
                xhb::set_label(&self.model, set),
                egui::FontId::proportional(13.),
                accent,
            );
            let situation = Situation::Set(set);
            for (index, code) in CODES.into_iter().enumerate() {
                let (col, row) = POSITIONS[index];
                let rect = Rect::from_min_size(
                    egui::pos2(left + col * unit, top + 25. + row * unit),
                    Vec2::splat(unit - SLOT_GAP),
                );
                let view = callout_view(self.template, &self.model, &situation, code);
                // Compact slots use the same short cell labels as the dock
                // chips, so prev/next rows stay distinguishable instead of
                // both eliding to "Move window ...". The resolved raw action
                // keeps inherited fallbacks short too.
                let main = view
                    .raw
                    .as_deref()
                    .map_or_else(|| view.main.clone(), action_cell_label);
                let response = ui.interact(
                    rect,
                    ui.id().with(("xhb-slot", set, code)),
                    Sense::click_and_drag(),
                );
                response.dnd_set_drag_payload(DragButton(code.into()));
                let drop_hover = (egui::DragAndDrop::payload::<DragAction>(ui.ctx()).is_some()
                    || egui::DragAndDrop::payload::<DragButton>(ui.ctx()).is_some())
                    && ui
                        .ctx()
                        .pointer_interact_pos()
                        .is_some_and(|pos| rect.contains(pos));
                let chosen = self.selected_code() == Some(code);
                let stroke = if chosen || response.hovered() || drop_hover {
                    ACCENT
                } else {
                    BORDER
                };
                let fill = if drop_hover {
                    egui::Color32::from_rgba_unmultiplied(116, 162, 255, 60)
                } else if chosen {
                    egui::Color32::from_rgba_unmultiplied(116, 162, 255, 34)
                } else {
                    crate::CARD
                };
                ui.painter().rect(
                    rect,
                    7.,
                    fill,
                    Stroke::new(
                        if chosen || drop_hover {
                            2.0_f32
                        } else {
                            1.0_f32
                        },
                        stroke,
                    ),
                    StrokeKind::Inside,
                );
                let mark = if index < 4 {
                    [
                        CellMark::ArrowUp,
                        CellMark::ArrowLeft,
                        CellMark::ArrowRight,
                        CellMark::ArrowDown,
                    ][index]
                } else {
                    face_mark(self.template, code)
                };
                let badge = slot_badge_rect(rect);
                ui.painter().rect(
                    badge,
                    4.0,
                    egui::Color32::from_rgb(24, 28, 36),
                    Stroke::new(1.0_f32, accent),
                    StrokeKind::Inside,
                );
                mark.paint(ui.painter(), badge.center(), 9.0, accent);
                let font = egui::FontId::proportional((unit * 0.16).clamp(9., 11.5));
                let mut job = egui::text::LayoutJob::simple(
                    main,
                    font,
                    if view.dimmed { TEXT_MUTED } else { TEXT },
                    rect.width() - 6.,
                );
                job.wrap.max_rows = 3;
                let galley = ui.painter().layout_job(job);
                ui.painter().galley(
                    rect.center() - galley.size() * 0.5 + egui::vec2(0., 5.),
                    galley,
                    TEXT,
                );
                record_callout_rect(ui.ctx(), &format!("xhb:{}:{code}", set), rect);
                record_callout_rect(ui.ctx(), code, rect);
                let slot = self.buttons.grid_items.len();
                self.buttons
                    .grid_items
                    .push((Some(set), code.to_string(), rect));
                if self.focus.item_focused(ItemGroup::Grid, slot) {
                    paint_focus_ring(ui, rect);
                }
                if response.hovered() {
                    set_hover_code(ui.ctx(), code);
                }
                // `dnd_release_payload` takes the payload out of the context
                // before downcasting, so check which kind is held instead of
                // asking the same response for one type after the other.
                if egui::DragAndDrop::has_payload_of_type::<DragAction>(ui.ctx()) {
                    if let Some(action) = response.dnd_release_payload::<DragAction>() {
                        dropped = Some((set, code, PickerChoice::Action(action.0.clone())));
                    }
                } else if let Some(button) = response.dnd_release_payload::<DragButton>()
                    && let Some(action) = match &self.buttons.situation {
                        Situation::Set(source) => {
                            resolved_set_action(&self.model, *source, &button.0)
                        }
                        situation => current_action(&self.model, situation, &button.0),
                    }
                {
                    dropped = Some((set, code, PickerChoice::Action(action)));
                }
                if response.clicked() || response.drag_started() {
                    picked = Some((set, code, response.clicked()));
                }
                response.on_hover_text(format!(
                    "{}\n{}\n{}",
                    view.tooltip, view.detail, "Drag an action here, or click to edit."
                ));
            }
        }
        if let Some((set, code, choice)) = dropped {
            apply_picker_choice(&mut self.model, &Situation::Set(set), code, choice);
            // The dock follows the slot the drop wrote, and keeps any filtered
            // action list so the next drop lands in the same search results.
            self.buttons.situation = Situation::Set(set);
            self.buttons.retarget_dock(code, &Situation::Set(set));
            select_code_for(self, code);
        } else if let Some((set, code, clicked)) = picked {
            if clicked && self.buttons.situation == Situation::Set(set) {
                self.handle_code_click(code);
            } else {
                // Starting a button drag must keep the filtered drop targets
                // in place, including when the other side becomes selected.
                let search = std::mem::take(&mut self.buttons.search);
                self.select_grid_slot(set, code);
                if !clicked {
                    self.buttons.search = search;
                }
            }
        }
        ui.label(
            RichText::new(i18n::label_for_key(
                "ui.buttons.grid_help",
                "Drag actions from the dock into a slot. Dim labels inherit Base bindings.",
            ))
            .size(10.5)
            .color(TEXT_MUTED),
        );
        // Inputs outside the eight-slot crosses remain editable through the same dock.
        let mut extra_clicked = None;
        ui.horizontal_wrapped(|ui| {
            for &(code, _) in BUTTONS.iter().filter(|(code, _)| !CODES.contains(code)) {
                let response = ui.small_button(button_face_label(self.template, code));
                let slot = self.buttons.grid_items.len();
                self.buttons
                    .grid_items
                    .push((None, code.to_string(), response.rect));
                if self.focus.item_focused(ItemGroup::Grid, slot) {
                    paint_focus_ring(ui, response.rect);
                }
                if response.clicked() {
                    extra_clicked = Some(code);
                    self.handle_code_click(code);
                }
            }
        });
        let items: Vec<(Rect, String)> = self
            .buttons
            .grid_items
            .iter()
            .map(|(_, code, rect)| (*rect, button_face_label(self.template, code).to_string()))
            .collect();
        self.focus.register_items(ItemGroup::Grid, None, &items);
        if let Some((set, code, clicked)) = picked
            && clicked
            && let Some(index) = self
                .buttons
                .grid_items
                .iter()
                .position(|(panel, slot, _)| *panel == Some(set) && slot == code)
        {
            self.focus.sync_item(ItemGroup::Grid, index);
        }
        if let Some(code) = extra_clicked
            && let Some(index) = self
                .buttons
                .grid_items
                .iter()
                .position(|(panel, slot, _)| panel.is_none() && slot == code)
        {
            self.focus.sync_item(ItemGroup::Grid, index);
        }
    }

    pub(super) fn select_grid_slot(&mut self, set: usize, code: &str) {
        self.buttons.situation = Situation::Set(set);
        self.buttons.open_dock_code(code, Situation::Set(set));
        select_code_for(self, code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xhb_slots_are_small_with_a_corner_badge() {
        let slot = Rect::from_min_size(egui::pos2(100.0, 120.0), Vec2::splat(55.0));
        let badge = slot_badge_rect(slot);
        assert_eq!(badge.size(), Vec2::splat(BADGE_SIZE));
        assert!(badge.left() < slot.left() && badge.top() < slot.top());
        assert!(badge.intersects(slot), "the badge overlays the slot corner");
        assert!(
            badge.right() < slot.center().x && badge.bottom() < slot.center().y,
            "the badge stays in its corner instead of covering the label"
        );
    }

    #[test]
    fn one_grid_fits_narrow_windows() {
        for available in [350.0_f32, 700.0, 1440.0] {
            let unit = (available / WIDTH).min(SLOT_UNIT_MAX);
            assert!(unit * WIDTH <= available);
        }
    }
}
