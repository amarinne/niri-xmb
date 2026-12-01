//! Pointer and Scroll source: a click on a stick callout opens a small menu
//! that assigns Pointer or Scroll to that stick, or turns it off. This is an
//! input assignment, so it lives on the Buttons page with the others; the
//! Analog page only shows the result.

use super::*;
use crate::controller::SourceChoice;
use crate::model::Consumer;

pub(super) const STICK_LEFT: &str = "STICK_L";
pub(super) const STICK_RIGHT: &str = "STICK_R";

/// `Some(true)` for the left stick callout code, `Some(false)` for the right.
pub(crate) fn stick_of(code: &str) -> Option<bool> {
    match code {
        STICK_LEFT => Some(true),
        STICK_RIGHT => Some(false),
        _ => None,
    }
}

impl StudioApp {
    fn stick_has(&self, consumer: Consumer, side: &'static str) -> bool {
        get_path(&self.model, consumer.enabled_path())
            .and_then(Value::as_bool)
            .unwrap_or(true)
            && self.source_choice(consumer) == SourceChoice::Stick(side)
    }

    /// Close the menu on Esc or a click outside it and the stick callouts.
    pub(super) fn tick_stick_menu(&mut self, ui: &mut Ui) {
        if self.buttons.stick_menu.is_none() {
            self.buttons.stick_menu_rect = None;
            return;
        }
        if self
            .buttons
            .overlay_epoch
            .is_some_and(|epoch| epoch != self.ui_epoch)
        {
            self.buttons.stick_menu = None;
            self.buttons.stick_menu_rect = None;
            self.buttons.stick_menu_focus_pending = false;
            self.source_prompt = None;
            return;
        }
        let escape = ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let outside = ui.ctx().input(|input| input.pointer.any_click())
            && ui.ctx().pointer_interact_pos().is_some_and(|pos| {
                !self
                    .buttons
                    .stick_menu_rect
                    .is_some_and(|rect| rect.contains(pos))
                    && !self
                        .buttons
                        .callout_rects
                        .iter()
                        .any(|(code, rect)| stick_of(code).is_some() && rect.contains(pos))
            });
        if escape || outside {
            self.buttons.stick_menu = None;
            self.buttons.stick_menu_rect = None;
            self.buttons.stick_menu_focus_pending = false;
            self.source_prompt = None;
        }
    }

    /// The floating menu under the clicked stick callout. It takes no layout
    /// space, so no row moves.
    pub(super) fn stick_menu_overlay(&mut self, ui: &mut Ui) {
        let Some(left) = self.buttons.stick_menu else {
            return;
        };
        let code = if left { STICK_LEFT } else { STICK_RIGHT };
        let Some(anchor) = self
            .buttons
            .callout_rects
            .iter()
            .rev()
            .find(|(name, _)| name == code)
            .map(|(_, rect)| *rect)
        else {
            return;
        };
        let side = if left { "left" } else { "right" };
        let (pos, pivot) = if left {
            (anchor.left_bottom(), egui::Align2::LEFT_TOP)
        } else {
            (anchor.right_bottom(), egui::Align2::RIGHT_TOP)
        };
        let mut pick = None;
        let mut first_chip = None;
        let response = egui::Area::new(egui::Id::new("stick-menu"))
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(pos + Vec2::new(0.0, 2.0))
            .show(ui.ctx(), |ui| {
                let frame = egui::Frame::popup(ui.style()).show(ui, |ui| {
                    let group = crate::focus::open_group(ui, "stick-menu", "Stick Source", false);
                    let row = ui.horizontal(|ui| {
                        for consumer in Consumer::ALL {
                            let active = self.stick_has(consumer, side);
                            let chip = chip_button(ui, consumer.label(), active);
                            crate::focus::mark_label(ui, chip.id, consumer.label());
                            self.note_content(&chip);
                            if first_chip.is_none() {
                                first_chip = Some(chip.id);
                            }
                            if chip.clicked() {
                                pick = Some((consumer, active));
                            }
                        }
                    });
                    self.source_prompt_ui(ui);
                    crate::focus::close_group(ui, group, ui.min_rect().union(row.response.rect));
                });
                frame.response
            })
            .response;
        self.buttons.stick_menu_rect = Some(response.rect);
        if self.buttons.stick_menu_focus_pending {
            self.buttons.stick_menu_focus_pending = false;
            if let Some(id) = first_chip {
                self.focus.sync(id);
            }
        }
        match pick {
            Some((consumer, true)) => {
                set_json_path(&mut self.model, consumer.enabled_path(), Value::Bool(false));
            }
            Some((consumer, false)) => self.choose_source(consumer, SourceChoice::Stick(side)),
            None => {}
        }
    }
}
