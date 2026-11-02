//! Square cross-hotbar slots share their order with the passive runtime guide.
use super::*;
use crate::widgets::DragButton;
use niri_xmb::xhb_grid::{CODES, POSITIONS, WIDTH};

impl StudioApp {
    pub(super) fn set_grid(&mut self, ui: &mut Ui, selected: XhbSet) {
        let active_side = match selected {
            XhbSet::L | XhbSet::Ll | XhbSet::RThenL => 0,
            _ => 1,
        };
        let sets = if active_side == 0 {
            [selected, XhbSet::R]
        } else {
            [XhbSet::L, selected]
        };
        let gap = 22.0;
        let unit = ((ui.available_width() - gap) / (WIDTH * 2.)).min(80.0);
        let width = WIDTH * unit * 2. + gap;
        let (area, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), unit * 3. + 42.),
            Sense::hover(),
        );
        let origin = egui::pos2(area.center().x - width * 0.5, area.top() + 30.);
        let mut picked = None;
        let mut dropped = None;
        for (side, set) in sets.into_iter().enumerate() {
            let left = origin.x + side as f32 * (WIDTH * unit + gap);
            let accent = if side == active_side {
                ACCENT
            } else {
                TEXT_MUTED
            };
            ui.painter().text(
                egui::pos2(left, area.top() + 5.),
                egui::Align2::LEFT_TOP,
                format!(
                    "{}  ·  {}",
                    if side == 0 { "L1" } else { "R1" },
                    set.label()
                ),
                egui::FontId::proportional(13.),
                accent,
            );
            let situation = Situation::Set(set);
            for (index, code) in CODES.into_iter().enumerate() {
                let (col, row) = POSITIONS[index];
                let rect = Rect::from_min_size(
                    egui::pos2(left + col * unit, origin.y + row * unit),
                    Vec2::splat(unit - 5.),
                );
                let view = callout_view(self.template, &self.model, &situation, code);
                let response = ui.interact(
                    rect,
                    ui.id().with(("xhb-slot", set.key(), code)),
                    Sense::click_and_drag(),
                );
                response.dnd_set_drag_payload(DragButton(code.into()));
                let chosen = side == active_side && self.selected_code() == Some(code);
                let stroke = if chosen
                    || response.hovered()
                    || response.dnd_hover_payload::<DragAction>().is_some()
                {
                    ACCENT
                } else {
                    BORDER
                };
                ui.painter().rect(
                    rect,
                    7.,
                    crate::CARD,
                    Stroke::new(if chosen { 2.0_f32 } else { 1.0_f32 }, stroke),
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
                mark.paint(
                    ui.painter(),
                    rect.left_top() + egui::vec2(10., 10.),
                    10.,
                    accent,
                );
                let font = egui::FontId::proportional((unit * 0.15).clamp(9., 12.));
                let mut job = egui::text::LayoutJob::simple(
                    view.main.clone(),
                    font,
                    if view.dimmed { TEXT_MUTED } else { TEXT },
                    rect.width() - 10.,
                );
                job.wrap.max_rows = if unit >= 68. { 3 } else { 2 };
                let galley = ui.painter().layout_job(job);
                ui.painter().galley(
                    rect.center() - galley.size() * 0.5 + egui::vec2(0., 7.),
                    galley,
                    TEXT,
                );
                record_callout_rect(ui.ctx(), &format!("xhb:{}:{code}", set.key()), rect);
                if side == active_side {
                    record_callout_rect(ui.ctx(), code, rect);
                }
                if response.hovered() {
                    set_hover_code(ui.ctx(), code);
                }
                if let Some(action) = response.dnd_release_payload::<DragAction>() {
                    dropped = Some((set, code, PickerChoice::Action(action.0.clone())));
                }
                if let Some(button) = response.dnd_release_payload::<DragButton>()
                    && let Some(action) =
                        current_action(&self.model, &self.buttons.situation, &button.0)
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
            self.select_grid_slot(set, code);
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
            RichText::new(
                "Drag actions from the dock into a slot. Dim labels inherit Hold / Base bindings.",
            )
            .size(10.5)
            .color(TEXT_MUTED),
        );
        // Inputs outside the eight-slot crosses remain editable through the same dock.
        ui.horizontal_wrapped(|ui| {
            for &(code, _) in BUTTONS.iter().filter(|(code, _)| !CODES.contains(code)) {
                if ui
                    .small_button(button_face_label(self.template, code))
                    .clicked()
                {
                    self.handle_code_click(code);
                }
            }
        });
    }

    fn select_grid_slot(&mut self, set: XhbSet, code: &str) {
        self.buttons.situation = Situation::Set(set);
        self.buttons.open_dock_code(code, Situation::Set(set));
        select_code_for(self, code);
    }
}
