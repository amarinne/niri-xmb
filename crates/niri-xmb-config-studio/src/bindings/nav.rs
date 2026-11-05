//! D6 keyboard-mode passes for the Buttons page regions: register the drawn
//! items, sync pointer clicks to focus indices, ring the focused item, and
//! run Enter activation exactly like the matching click.

use super::*;

impl StudioApp {
    /// Select a situation tab by index, from a pointer click or Enter on a
    /// focused tab. The trailing "+ Modset" tab creates a valid modset. Out-of-range indices are ignored.
    pub(crate) fn activate_situation_tab(&mut self, index: usize) {
        self.cancel_layer_delete();
        let situations = visible_situations(&self.model);
        if index == situations.len() {
            self.add_modset();
        } else if let Some(situation) = situations.get(index) {
            self.buttons.situation = if self.buttons.situation == *situation {
                Situation::Desktop
            } else {
                situation.clone()
            };
        }
        self.follow_dock_to_situation();
    }

    /// Next/previous in the Layers group: select the next layer, wrapping
    /// over Base and the modsets ("+ Modset" is not a layer). Returns the
    /// chip index of the new layer.
    pub(crate) fn cycle_layer(&mut self, delta: isize) -> Option<usize> {
        let situations = visible_situations(&self.model);
        let current = situations
            .iter()
            .position(|situation| *situation == self.buttons.situation)?;
        let next = (current as isize + delta).rem_euclid(situations.len() as isize) as usize;
        self.activate_situation_tab(next);
        Some(next)
    }

    /// The dock follows the visible situation instead of keeping the one
    /// that was active when it opened.
    pub(super) fn follow_dock_to_situation(&mut self) {
        if let Some(DockTarget::Button { code, .. }) = self.buttons.dock.clone() {
            self.buttons.dock = Some(DockTarget::Button {
                code,
                situation: self.buttons.situation.clone(),
            });
        }
    }

    /// Register the callouts drawn this frame, sync a click to its index, and
    /// ring the focused one. Runs after the stage so the order is complete.
    pub(super) fn callouts_focus_pass(&mut self, ui: &mut Ui) {
        let normal = self.buttons.callout_rects.len();
        let mut items: Vec<(Rect, String)> = self
            .buttons
            .callout_rects
            .iter()
            .map(|(code, rect)| (*rect, button_face_label(self.template, code).to_string()))
            .collect();
        // A changed control offers Reset as its own tree field, after the
        // callout it belongs to, so pad verbs can restore the default.
        items.extend(self.buttons.callout_resets.iter().map(|(code, rect)| {
            (
                *rect,
                format!("Reset {}", button_face_label(self.template, code)),
            )
        }));
        self.focus.register_items(ItemGroup::Callouts, None, &items);
        if let Some(code) = self.buttons.callout_clicked.clone()
            && let Some(index) = self
                .buttons
                .callout_rects
                .iter()
                .position(|(drawn, _)| drawn == &code)
        {
            self.focus.sync_item(ItemGroup::Callouts, index);
        }
        if let Some((ItemGroup::Callouts, index)) = self.focus.current_item() {
            if let Some((_, rect)) = self.buttons.callout_rects.get(index) {
                paint_focus_ring(ui, *rect);
            } else if let Some((_, rect)) = self
                .buttons
                .callout_resets
                .get(index.saturating_sub(normal))
            {
                paint_focus_ring(ui, *rect);
            }
        }
    }

    /// Open or close the dock for the callout at `index`, like a click. A
    /// Reset field restores the shown situation's default instead.
    pub(crate) fn activate_callout(&mut self, index: usize) {
        let normal = self.buttons.callout_rects.len();
        if let Some((code, _)) = self
            .buttons
            .callout_resets
            .get(index.saturating_sub(normal))
            .filter(|_| index >= normal)
        {
            let code = code.clone();
            self.reset_code_in_situation(&code);
        } else if let Some((code, _)) = self.buttons.callout_rects.get(index) {
            let code = code.clone();
            self.handle_code_click(&code);
        }
    }

    /// Register the dock items drawn this frame, sync a fresh explore to its
    /// index, and ring the focused one. Runs after the dock so the recorded
    /// order is complete.
    pub(super) fn dock_focus_pass(&mut self, ui: &mut Ui) {
        let rects = page_rects(ui.ctx());
        let items = dock_focus_items(&rects);
        let entries: Vec<(Rect, String)> = items
            .iter()
            .map(|(key, rect)| (*rect, key.to_string()))
            .collect();
        self.focus
            .register_items(ItemGroup::Dock, rects.dock, &entries);
        self.buttons.dock_items = items
            .iter()
            .map(|(key, rect)| (key.to_string(), *rect))
            .collect();
        if self.buttons.explored != self.buttons.explored_synced {
            self.buttons.explored_synced = self.buttons.explored.clone();
            if let Some(explored) = &self.buttons.explored
                && let Some(index) = items.iter().position(|(key, _)| key == explored)
            {
                self.focus.sync_item(ItemGroup::Dock, index);
            }
        }
        if let Some((ItemGroup::Dock, index)) = self.focus.current_item()
            && let Some((_, rect)) = items.get(index)
        {
            // The ring paints outside the dock's scroll area, so skip it while
            // the item is scrolled out of the dock box.
            let visible = rects.dock.is_some_and(|dock| dock.intersects(*rect));
            if visible {
                paint_focus_ring(ui, *rect);
            }
        }
    }

    /// Assign the dock item at `index`, like a right-click: Nothing and
    /// Default run their header choice, an action assigns it. The dock stays
    /// open, like a pick. Button docks only; anything else has no items.
    pub(crate) fn activate_dock_item(&mut self, index: usize) {
        let Some(DockTarget::Button { code, situation }) = self.buttons.dock.clone() else {
            return;
        };
        let Some((key, _)) = self.buttons.dock_items.get(index) else {
            return;
        };
        let choice = match key.as_str() {
            "nothing" => PickerChoice::Nothing,
            "default" => PickerChoice::Default,
            action => PickerChoice::Action(action.to_string()),
        };
        apply_picker_choice(&mut self.model, &situation, &code, choice);
        select_code_for(self, &code);
    }
}
