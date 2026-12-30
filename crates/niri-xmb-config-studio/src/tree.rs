//! The studio side of the navigation tree: which pages each section has,
//! what confirm does at each level, the Number and Choice step editors, and
//! the breadcrumb.

use crate::controller::ControllerTab;
use crate::focus::{self, Dir, FieldKind, ItemGroup, NodeKind, page_id, paint_ring, section_id};
use crate::verbs::{FieldEdit, FieldEditKind, Verb, VerbSource};
use crate::{PopupTab, Section, StudioApp};
use eframe::egui::{self, Id, Modifiers};

/// Breadcrumb separator. The studio font has U+203A.
pub(crate) const CRUMB: &str = " \u{203a} ";

impl Section {
    pub(crate) fn index(self) -> usize {
        Section::ALL
            .iter()
            .position(|(section, _)| *section == self)
            .unwrap_or(0)
    }

    /// Page tab labels; empty for one-page sections.
    pub(crate) fn pages(self) -> Vec<&'static str> {
        match self {
            Self::Popup => PopupTab::ALL.iter().map(|tab| tab.label()).collect(),
            Self::Controller => ControllerTab::ALL.iter().map(|tab| tab.label()).collect(),
            Self::Tartarus => crate::peripherals::TartarusTab::ALL
                .iter()
                .map(|tab| tab.label())
                .collect(),
            Self::Bars | Self::Keyboard | Self::FlyDigi => Vec::new(),
        }
    }
}

impl StudioApp {
    /// The shown page tab of the current section.
    pub(crate) fn current_page(&self) -> Option<usize> {
        match self.section {
            Section::Popup => PopupTab::ALL.iter().position(|tab| *tab == self.popup_tab),
            Section::Controller if self.gamepad_enabled() => ControllerTab::ALL
                .iter()
                .position(|tab| *tab == self.controller_tab),
            Section::Tartarus => crate::peripherals::TartarusTab::ALL
                .iter()
                .position(|tab| *tab == self.peripherals.tab),
            Section::Controller | Section::Bars | Section::Keyboard | Section::FlyDigi => None,
        }
    }

    /// The node page groups hang from: the shown page, or the section.
    pub(crate) fn content_root_id(&self) -> Id {
        let section = self.section.index();
        self.current_page()
            .map_or_else(|| section_id(section), |page| page_id(section, page))
    }

    fn show_page(&mut self, page: usize) {
        match self.section {
            Section::Popup => {
                if let Some(tab) = PopupTab::ALL.get(page) {
                    self.popup_tab = *tab;
                }
            }
            Section::Controller => {
                if let Some(tab) = ControllerTab::ALL.get(page)
                    && *tab != self.controller_tab
                {
                    self.select_controller_tab(*tab);
                }
            }
            Section::Tartarus => {
                if let Some(tab) = crate::peripherals::TartarusTab::ALL.get(page) {
                    self.peripherals.set_tab(*tab);
                }
            }
            Section::Bars | Section::Keyboard | Section::FlyDigi => {}
        }
    }

    /// Feed this frame's cards and native stops to the tree. `page_len`
    /// splits the stop list into page stops and chrome stops.
    pub(crate) fn register_tree(&mut self, ctx: &egui::Context, page_len: usize) {
        let mut marks = focus::take_marks(ctx);
        self.local_text_ids = std::mem::take(&mut marks.local_text);
        for group in &marks.groups {
            self.focus.register_group(group);
        }
        for (index, _) in &self.text_stops {
            if let Some((id, _)) = self.content_focus.get(*index) {
                marks.kinds.insert(*id, FieldKind::Text);
            }
        }
        for (index, _) in &self.colour_stops {
            if let Some((id, _)) = self.content_focus.get(*index) {
                marks.kinds.insert(*id, FieldKind::Colour);
            }
        }
        // Any egui text box is a Text field, also where its caller records
        // no on-screen keyboard target: confirm must start typing, not click.
        for (id, _) in &self.content_focus {
            if !marks.kinds.contains_key(id)
                && egui::text_edit::TextEditState::load(ctx, *id).is_some()
            {
                marks.kinds.insert(*id, FieldKind::Text);
            }
        }
        let split = page_len.min(self.content_focus.len());
        let (page, chrome) = self.content_focus.split_at(split);
        self.focus.register_fields(page, false, &marks);
        self.focus.register_fields(chrome, true, &marks);
        if let Some(id) = self
            .focus
            .current()
            .and_then(|node| self.focus.replacement_field(node.id))
            && !self.focus.focused(id)
        {
            self.focus.sync(id);
        }
        if let Some(edit) = &mut self.field_edit
            && let Some(id) = self.focus.replacement_field(edit.id)
        {
            edit.id = id;
        }
    }

    /// Index of the focused native stop in `content_focus`.
    pub(crate) fn focused_stop(&self) -> Option<usize> {
        let node = self.focus.current()?;
        node.field_kind()?;
        self.content_focus.iter().position(|(id, _)| *id == node.id)
    }

    /// Ring the focused node outside the page: the rail, chrome, and the
    /// popovers. Page nodes ring inside the scroll area (`ui.rs`).
    pub(crate) fn paint_chrome_ring(&self, ctx: &egui::Context) {
        if self.show_menu || self.osk.is_some() || self.colour_edit.is_some() {
            return;
        }
        let Some(node) = self.focus.current() else {
            return;
        };
        let outside = matches!(node.kind, NodeKind::Section(_) | NodeKind::Chrome(_))
            || node.parent.is_some_and(|parent| {
                self.focus
                    .node(parent)
                    .is_some_and(|p| matches!(p.kind, NodeKind::Chrome(_)))
            });
        if outside && !self.native_focused {
            let layer = egui::LayerId::new(egui::Order::Foreground, Id::new("studio-nav-ring"));
            paint_ring(&ctx.layer_painter(layer), node.rect);
        }
    }

    /// Up, down, left, right, confirm, next, and previous on the tree.
    pub(crate) fn tree_verb(&mut self, ctx: &egui::Context, verb: Verb, source: VerbSource) {
        if verb != Verb::Confirm
            || self.focus.current().is_none_or(|node| {
                !matches!(
                    node.kind,
                    NodeKind::Field(_) | NodeKind::Item(ItemGroup::Dock | ItemGroup::Situations, _)
                )
            })
        {
            self.focus.request_scroll();
        }
        if !self.focus.is_active() {
            // The first verb from pointer mode only shows the ring.
            self.focus.ensure(section_id(self.section.index()));
            return;
        }
        let dir = match verb {
            Verb::Up => Dir::Up,
            Verb::Down => Dir::Down,
            Verb::Left => Dir::Left,
            Verb::Right => Dir::Right,
            Verb::Next | Verb::Previous => {
                let delta = if verb == Verb::Next { 1 } else { -1 };
                // In the Buttons Layers group next/previous cycle the layers.
                if self.focus.path().contains(&ItemGroup::Situations.id())
                    && let Some(index) = self.cycle_layer(delta)
                {
                    self.focus.sync_later(ItemGroup::Situations.item_id(index));
                } else {
                    self.step_page(delta);
                }
                return;
            }
            Verb::Confirm => {
                self.tree_confirm(ctx, source);
                return;
            }
            Verb::Close => return,
        };
        // Directions always move, also from a Choice field: a field right
        // of a combo stays reachable. Confirm opens the combo's list.
        if self.focus.move_dir(dir)
            && let Some(NodeKind::Page(page)) = self.focus.current().map(|node| node.kind.clone())
        {
            // A page tab shows its page as soon as the ring reaches it.
            self.show_page(page);
        }
    }

    /// Next/previous: the next page tab of the section, wrapping, at the
    /// same depth.
    fn step_page(&mut self, delta: isize) {
        let count = self.section.pages().len();
        let Some(current) = self.current_page().filter(|_| count > 1) else {
            return;
        };
        let page = (current as isize + delta).rem_euclid(count as isize) as usize;
        self.show_page(page);
        self.focus.switch_page(self.section.index(), page);
    }

    /// Confirm: enter a container, run an item, or act on a field.
    fn tree_confirm(&mut self, ctx: &egui::Context, source: VerbSource) {
        let Some(node) = self.focus.current().cloned() else {
            return;
        };
        match node.kind {
            NodeKind::Section(index) => {
                let section = Section::ALL[index].0;
                self.select_section(section);
                if let Some(page) = self.current_page() {
                    let page = page_id(index, page);
                    if !self.focus.focus_node(page) {
                        self.focus.sync_later(page);
                    }
                } else if !self.focus.enter() {
                    self.focus.enter_later(node.id);
                }
            }
            NodeKind::Page(page) => {
                self.show_page(page);
                if !self.focus.enter() {
                    self.focus.enter_later(node.id);
                }
            }
            NodeKind::Group { key, collapsed } => {
                if collapsed {
                    crate::widgets::expand_section(ctx, &key);
                    self.focus.enter_later(node.id);
                } else if !self.focus.enter() {
                    self.focus.enter_later(node.id);
                }
            }
            NodeKind::Items(_) | NodeKind::Chrome(_) => {
                self.focus.enter();
            }
            NodeKind::Item(group, index) => self.activate_item(group, index),
            NodeKind::Field(kind) => self.confirm_field(ctx, node.id, kind, source),
        }
    }

    fn activate_item(&mut self, group: ItemGroup, index: usize) {
        match group {
            ItemGroup::Situations => self.activate_situation_tab(index),
            ItemGroup::Callouts => {
                let had_dock = self.buttons.dock.is_some();
                self.activate_callout(index);
                // The dock opens as the button's editor: the ring moves in.
                if !had_dock && self.buttons.dock.is_some() {
                    self.focus.sync_later(ItemGroup::Dock.id());
                    self.focus.enter_later(ItemGroup::Dock.id());
                }
            }
            ItemGroup::Dock => self.activate_dock_item(index),
        }
    }

    fn confirm_field(&mut self, ctx: &egui::Context, id: Id, kind: FieldKind, source: VerbSource) {
        match kind {
            FieldKind::Action | FieldKind::Toggle => self.click_field(ctx, id),
            FieldKind::Choice => {
                self.open_field_edit(id, FieldEditKind::Choice);
                egui::Popup::open_id(ctx, id.with("popup"));
            }
            FieldKind::Number if source == VerbSource::Pad => {
                self.open_field_edit(id, FieldEditKind::Number);
            }
            FieldKind::Text | FieldKind::Colour if source == VerbSource::Pad => {
                if !self.open_editor_at_focus() {
                    self.edit_natively(ctx, id);
                }
            }
            FieldKind::Number | FieldKind::Text | FieldKind::Colour => {
                self.edit_natively(ctx, id);
            }
        }
    }

    /// Run a native widget like a click: focus it and replay Enter, which
    /// egui treats as a primary click on a focused widget. The nav pass of
    /// the next frame releases the focus again.
    fn click_field(&mut self, ctx: &egui::Context, id: Id) {
        ctx.memory_mut(|memory| memory.request_focus(id));
        for pressed in [true, false] {
            self.native_replay.push(egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
        }
        self.click_pending = Some(id);
        self.nav_frame.requested = true;
        ctx.request_repaint();
    }

    /// Keyboard editing of text and numbers: native focus owns the keys
    /// until close.
    fn edit_natively(&mut self, ctx: &egui::Context, id: Id) {
        ctx.memory_mut(|memory| memory.request_focus(id));
        self.nav_frame.requested = true;
    }

    fn open_field_edit(&mut self, id: Id, kind: FieldEditKind) {
        self.field_edit = Some(FieldEdit {
            id,
            kind,
            model: self.model.clone(),
            numeric_text: self.numeric_text.clone(),
            flydigi: self.flydigi.snapshot(),
        });
    }

    /// Verbs while a step editor is open. Number: left/right fine step,
    /// up/down and next/previous ten steps. Choice: every direction and
    /// next/previous steps one option. Confirm commits; close restores.
    pub(crate) fn field_edit_verb(&mut self, ctx: &egui::Context, verb: Verb) {
        let Some(edit) = &self.field_edit else {
            return;
        };
        let id = edit.id;
        let coarse = if edit.kind == FieldEditKind::Number {
            10
        } else {
            1
        };
        let step = match verb {
            Verb::Left => -1,
            Verb::Right => 1,
            Verb::Up | Verb::Next => coarse,
            Verb::Down | Verb::Previous => -coarse,
            Verb::Confirm => {
                self.field_edit = None;
                egui::Popup::close_id(ctx, id.with("popup"));
                return;
            }
            Verb::Close => {
                self.cancel_field_edit(ctx);
                return;
            }
        };
        // A list reads top to bottom: down is the next option.
        let step = if edit.kind == FieldEditKind::Choice && matches!(verb, Verb::Up | Verb::Down) {
            -step
        } else {
            step
        };
        focus::request_step(ctx, id, step);
        ctx.request_repaint();
    }

    /// Close in a step editor: put back the value from before editing.
    pub(crate) fn cancel_field_edit(&mut self, ctx: &egui::Context) {
        if let Some(edit) = self.field_edit.take() {
            egui::Popup::close_id(ctx, edit.id.with("popup"));
            self.model = edit.model;
            self.numeric_text = edit.numeric_text;
            self.flydigi.restore(edit.flydigi);
            self.sync_after_cancel();
        }
    }

    /// `Controller › Buttons › Layers › LB`: the shown section and
    /// page, then the focused path below the page.
    pub(crate) fn breadcrumb(&self) -> String {
        let mut parts = vec![Section::ALL[self.section.index()].1.to_string()];
        if let Some(page) = self.current_page() {
            parts.push(self.section.pages()[page].to_string());
        }
        let path = self.focus.path_nodes();
        let shown = path
            .first()
            .is_some_and(|node| node.kind == NodeKind::Section(self.section.index()));
        if shown {
            parts.extend(
                path.iter()
                    .filter(|node| !matches!(node.kind, NodeKind::Section(_) | NodeKind::Page(_)))
                    .map(|node| node.label.clone())
                    .filter(|label| !label.is_empty()),
            );
        }
        if self.field_edit.is_some() {
            parts.push("Edit".to_string());
        }
        parts.join(CRUMB)
    }
}
