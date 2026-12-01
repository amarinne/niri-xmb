//! Studio navigation tree: `Section > Page > Group > Field`, driven by the
//! popup's eight verbs.
//!
//! Every frame registers its nodes while it builds: the rail registers the
//! sections, tab strips register pages, cards register groups through the
//! frame registry (see `registry`), and shared fields record their native
//! stops. `end` resolves each native stop to the smallest group whose rect
//! holds it, then checks the path. The path is a stack from the rail to the
//! focused node; every parent remembers its last child, and every page keeps
//! its own path, so leaving and coming back lands where the user left.
//! An empty path means no ring: the pointer drives the studio.

mod registry;
#[cfg(test)]
mod tests;

pub(crate) use registry::{
    FrameMarks, GroupMark, begin_marks, clear_steps, close_group, mark_kind, mark_label,
    mark_local_text, mark_row, open_group, request_step, take_marks, take_step,
};

use eframe::egui::{self, Id, Rect};
use std::collections::HashMap;

pub(crate) type NodeId = Id;

/// Item lists that the Buttons page draws itself instead of as native
/// widgets. Each one is a Group whose children are its items.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ItemGroup {
    /// The layer chips (Base, modsets, "+ Modset").
    Situations,
    /// The clickable button callouts of the controller drawing.
    Callouts,
    /// The open dock's pickable actions.
    Dock,
}

impl ItemGroup {
    pub(crate) fn id(self) -> NodeId {
        Id::new(("studio-nav-items", self))
    }

    pub(crate) fn item_id(self, index: usize) -> NodeId {
        self.id().with(index)
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Situations => "Modsets",
            Self::Callouts => "Drawing",
            Self::Dock => "Dock",
        }
    }
}

/// The two command groups outside the page. They are not spatial
/// neighbours of the page groups: up past the top group reaches the
/// toolbar, down past the bottom group reaches the actions.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Chrome {
    /// Config path and Load.
    Toolbar,
    /// History, Changes, save mode, Save, Restart, and the Changes popover.
    Actions,
}

impl Chrome {
    pub(crate) fn id(self) -> NodeId {
        Id::new(("studio-nav-chrome", self))
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Toolbar => "Toolbar",
            Self::Actions => "Actions",
        }
    }
}

/// How confirm acts on a field.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum FieldKind {
    /// A button, chip, or selectable: confirm runs it like a click.
    Action,
    /// A checkbox: confirm flips it in place.
    Toggle,
    /// A combo: confirm opens the list popover; left/right step it directly.
    Choice,
    /// A number: confirm opens the step editor.
    Number,
    /// Free text: confirm opens the on-screen keyboard (pad) or starts
    /// native editing (keyboard).
    Text,
    /// A colour: confirm opens the colour editor.
    Colour,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum NodeKind {
    /// A rail entry: index into `Section::ALL`.
    Section(usize),
    /// A page tab of the section: index into its tab list.
    Page(usize),
    /// A card. A collapsed card expands on confirm.
    Group { key: String, collapsed: bool },
    /// A Buttons page item list.
    Items(ItemGroup),
    /// A command group outside the page.
    Chrome(Chrome),
    /// A native widget stop.
    Field(FieldKind),
    /// One item of an item list.
    Item(ItemGroup, usize),
}

impl NodeKind {
    fn is_chrome(&self) -> bool {
        matches!(self, Self::Chrome(_))
    }

    /// Groups that adopt the native stops drawn inside their rect.
    fn adopts_fields(&self) -> bool {
        matches!(
            self,
            Self::Group { .. } | Self::Items(ItemGroup::Dock) | Self::Chrome(_)
        )
    }
}

/// The level a node sits at, for the hint bar and the breadcrumb.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Level {
    Rail,
    Page,
    Group,
    Field,
}

#[derive(Clone, Debug)]
pub(crate) struct NavNode {
    pub id: NodeId,
    /// `None` for rail sections.
    pub parent: Option<NodeId>,
    pub rect: Rect,
    pub kind: NodeKind,
    pub label: String,
}

impl NavNode {
    pub(crate) fn level(&self) -> Level {
        match self.kind {
            NodeKind::Section(_) => Level::Rail,
            NodeKind::Page(_) => Level::Page,
            NodeKind::Group { .. } | NodeKind::Items(_) | NodeKind::Chrome(_) => Level::Group,
            NodeKind::Field(_) | NodeKind::Item(..) => Level::Field,
        }
    }

    pub(crate) fn field_kind(&self) -> Option<FieldKind> {
        match self.kind {
            NodeKind::Field(kind) => Some(kind),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// Work that needs nodes the next frame builds.
#[derive(Clone, Debug, PartialEq)]
enum Pending {
    /// Enter the remembered child of this node once it has children.
    Descend(NodeId),
    /// Restore a page's own path, down to `depth` nodes.
    Restore {
        page: NodeId,
        depth: usize,
        saved: Option<Vec<NodeId>>,
    },
    /// Focus the node a pointer click hit.
    Sync(NodeId),
}

/// Frames a pending step waits for its nodes before it is dropped.
const PENDING_FRAMES: u8 = 4;

/// The rail's key in the child memory.
fn rail_key() -> NodeId {
    Id::new("studio-nav-rail")
}

pub(crate) fn section_id(index: usize) -> NodeId {
    Id::new(("studio-nav-section", index))
}

pub(crate) fn page_id(section: usize, page: usize) -> NodeId {
    Id::new(("studio-nav-page", section, page))
}

/// Per-frame tree plus the focus path. `Clone` lets journeys plan verbs on
/// a copy of the real engine.
#[derive(Default, Clone)]
pub(crate) struct FocusEngine {
    /// The last completed tree. Reads during a build (the hint bar, the
    /// breadcrumb, the rings) see this one.
    nodes: Vec<NavNode>,
    index: HashMap<NodeId, usize>,
    /// The tree this frame is building; `end` makes it current.
    building: Vec<NavNode>,
    building_index: HashMap<NodeId, usize>,
    /// Parent of page groups and loose page fields: the current page, or
    /// the section when it has one page.
    content_root: Option<NodeId>,
    /// Rail node first, focused node last. Empty: pointer mode.
    path: Vec<NodeId>,
    /// Path at `begin`, so a click that hits no node can be told apart.
    previous: Vec<NodeId>,
    /// Last non-empty path, restored when a verb arrives in pointer mode.
    last_path: Vec<NodeId>,
    /// Last child per parent (the rail uses `rail_key`).
    memory: HashMap<NodeId, NodeId>,
    /// Each page's own path, for next/previous.
    page_paths: HashMap<NodeId, Vec<NodeId>>,
    /// The path that left to the rail with left; right goes back to it.
    rail_return: Option<Vec<NodeId>>,
    pending: Vec<(Pending, u8)>,
    /// Only a verb may request a reveal; pointer sync and layout changes cannot.
    scroll_origin: Option<Vec<NodeId>>,
}

/// Reveal a focus target only after a verb move and only outside the viewport.
/// Tall groups reveal their heading rather than jumping to the group's bottom.
pub(crate) fn reveal_focus(ui: &egui::Ui, rect: Rect, moved_by_verb: bool) {
    let target = Rect::from_min_size(rect.min, egui::vec2(rect.width(), rect.height().min(80.0)));
    if moved_by_verb && !ui.clip_rect().contains_rect(target) {
        ui.scroll_to_rect_animation(target, None, egui::style::ScrollAnimation::none());
    }
}

impl FocusEngine {
    pub(crate) fn request_scroll(&mut self) {
        self.scroll_origin = Some(self.path.clone());
    }

    pub(crate) fn scroll_pending(&self) -> bool {
        self.scroll_origin
            .as_ref()
            .is_some_and(|origin| *origin != self.path)
    }

    pub(crate) fn cancel_scroll(&mut self) {
        self.scroll_origin = None;
    }

    /// Snapshot the path and drop last frame's nodes.
    pub(crate) fn begin(&mut self) {
        self.previous = self.path.clone();
        self.building.clear();
        self.building_index.clear();
        self.content_root = None;
    }

    fn add(&mut self, node: NavNode) {
        if self.building_index.contains_key(&node.id) {
            return;
        }
        self.building_index.insert(node.id, self.building.len());
        self.building.push(node);
    }

    pub(crate) fn node(&self, id: NodeId) -> Option<&NavNode> {
        self.index.get(&id).map(|index| &self.nodes[*index])
    }

    #[cfg(test)]
    pub(crate) fn nodes(&self) -> &[NavNode] {
        &self.nodes
    }

    /// The node page groups hang from, for this frame.
    pub(crate) fn set_content_root(&mut self, id: NodeId) {
        self.content_root = Some(id);
    }

    #[cfg(test)]
    pub(crate) fn content_root(&self) -> Option<NodeId> {
        self.content_root
    }

    pub(crate) fn register_section(&mut self, index: usize, rect: Rect, label: &str) {
        self.add(NavNode {
            id: section_id(index),
            parent: None,
            rect,
            kind: NodeKind::Section(index),
            label: label.to_string(),
        });
    }

    pub(crate) fn register_page(&mut self, section: usize, page: usize, rect: Rect, label: &str) {
        self.add(NavNode {
            id: page_id(section, page),
            parent: Some(section_id(section)),
            rect,
            kind: NodeKind::Page(page),
            label: label.to_string(),
        });
    }

    /// A card from the frame registry. `parent` is the enclosing card.
    pub(crate) fn register_group(&mut self, mark: &GroupMark) {
        let Some(parent) = mark.parent.or(self.content_root) else {
            return;
        };
        self.add(NavNode {
            id: mark.id,
            parent: Some(parent),
            rect: mark.rect,
            kind: NodeKind::Group {
                key: mark.key.clone(),
                collapsed: mark.collapsed,
            },
            label: mark.title.clone(),
        });
    }

    /// A Buttons page item list and its items, in draw order. The group
    /// rect is `area` when given, else the union of the items.
    pub(crate) fn register_items(
        &mut self,
        group: ItemGroup,
        area: Option<Rect>,
        items: &[(Rect, String)],
    ) {
        let Some(parent) = self.content_root else {
            return;
        };
        if items.is_empty() {
            return;
        }
        let rect = area.unwrap_or_else(|| {
            items
                .iter()
                .fold(Rect::NOTHING, |acc, (rect, _)| acc.union(*rect))
        });
        self.add(NavNode {
            id: group.id(),
            parent: Some(parent),
            rect,
            kind: NodeKind::Items(group),
            label: group.label().to_string(),
        });
        for (index, (rect, label)) in items.iter().enumerate() {
            self.add(NavNode {
                id: group.item_id(index),
                parent: Some(group.id()),
                rect: *rect,
                kind: NodeKind::Item(group, index),
                label: label.clone(),
            });
        }
    }

    pub(crate) fn register_chrome(&mut self, chrome: Chrome, rect: Rect) {
        let Some(parent) = self.content_root else {
            return;
        };
        self.add(NavNode {
            id: chrome.id(),
            parent: Some(parent),
            rect,
            kind: NodeKind::Chrome(chrome),
            label: chrome.label().to_string(),
        });
    }

    /// Register native stops. Each one joins the smallest adopting group
    /// whose rect holds its centre; page stops never join a chrome group
    /// and chrome stops never join a page group.
    pub(crate) fn register_fields(
        &mut self,
        stops: &[(Id, Rect)],
        chrome: bool,
        marks: &FrameMarks,
    ) {
        for (id, rect) in stops {
            if self.building_index.contains_key(id) || !rect.is_finite() || rect.area() <= 0.0 {
                continue;
            }
            let centre = rect.center();
            let parent = self
                .building
                .iter()
                .filter(|node| {
                    node.kind.adopts_fields()
                        && node.kind.is_chrome() == chrome
                        && node.rect.contains(centre)
                })
                .min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()))
                .map(|node| node.id)
                .or_else(|| {
                    if chrome {
                        [Chrome::Actions, Chrome::Toolbar]
                            .into_iter()
                            .map(Chrome::id)
                            .find(|id| self.building_index.contains_key(id))
                    } else {
                        None
                    }
                })
                .or(self.content_root);
            let Some(parent) = parent else {
                continue;
            };
            // The row label nearest on the left, on the same line.
            let label = marks.labels.get(id).cloned().unwrap_or_else(|| {
                marks
                    .rows
                    .iter()
                    .filter(|(label, _)| {
                        label.y_range().intersects(rect.y_range())
                            && label.max.x <= rect.min.x + 2.0
                    })
                    .max_by(|a, b| a.0.max.x.total_cmp(&b.0.max.x))
                    .map(|(_, label)| label.clone())
                    .unwrap_or_default()
            });
            let kind = marks.kinds.get(id).copied().unwrap_or(FieldKind::Action);
            self.add(NavNode {
                id: *id,
                parent: Some(parent),
                rect: *rect,
                kind: NodeKind::Field(kind),
                label,
            });
        }
    }

    /// Native auto-ids can change when a banner or responsive layout moves.
    /// Rebind only an unambiguous labelled field in the same stable group.
    pub(crate) fn replacement_field(&self, old: NodeId) -> Option<NodeId> {
        let previous = self.node(old)?;
        if previous.label.is_empty() || !matches!(previous.kind, NodeKind::Field(_)) {
            return None;
        }
        let mut matches = self.building.iter().filter(|node| {
            node.parent == previous.parent
                && node.kind == previous.kind
                && node.label == previous.label
        });
        let replacement = matches.next()?;
        matches.next().is_none().then_some(replacement.id)
    }

    /// Check the path against this frame's tree, then run pending steps.
    pub(crate) fn end(&mut self) {
        std::mem::swap(&mut self.nodes, &mut self.building);
        std::mem::swap(&mut self.index, &mut self.building_index);
        self.adopt_item_groups();
        self.drop_shadowed_items();
        let keep = self.valid_prefix(&self.path);
        if keep < self.path.len() {
            let path = self.path[..keep].to_vec();
            self.set(path);
        }
        let pending = std::mem::take(&mut self.pending);
        for (step, frames) in pending {
            if !self.run_pending(&step) && frames > 1 {
                self.pending.push((step, frames - 1));
            }
        }
    }

    /// Item lists drawn inside a card belong to that card.
    fn adopt_item_groups(&mut self) {
        for index in 0..self.nodes.len() {
            if !matches!(self.nodes[index].kind, NodeKind::Items(_))
                || self.nodes[index].parent != self.content_root
            {
                continue;
            }
            let centre = self.nodes[index].rect.center();
            let card = self
                .nodes
                .iter()
                .filter(|node| {
                    matches!(node.kind, NodeKind::Group { .. }) && node.rect.contains(centre)
                })
                .min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()))
                .map(|node| node.id);
            if card.is_some() {
                self.nodes[index].parent = card;
            }
        }
    }

    /// An item drawn as a native button too (the dock's Nothing and
    /// Default) is one stop: the native field stays.
    fn drop_shadowed_items(&mut self) {
        let fields: Vec<Rect> = self
            .nodes
            .iter()
            .filter(|node| matches!(node.kind, NodeKind::Field(_)))
            .map(|node| node.rect)
            .collect();
        let before = self.nodes.len();
        self.nodes.retain(|node| {
            !(matches!(node.kind, NodeKind::Item(..)) && fields.contains(&node.rect))
        });
        if self.nodes.len() != before {
            self.index = self
                .nodes
                .iter()
                .enumerate()
                .map(|(index, node)| (node.id, index))
                .collect();
        }
    }

    /// Run one pending step; `false` keeps it for a later frame.
    fn run_pending(&mut self, step: &Pending) -> bool {
        match step {
            Pending::Sync(id) => {
                let chain = self.chain(*id);
                if chain.is_empty() {
                    return false;
                }
                self.set(chain);
                true
            }
            Pending::Descend(id) => {
                if self.node(*id).is_none() {
                    return false;
                }
                if self.path.last() != Some(id) {
                    return true;
                }
                self.enter()
            }
            Pending::Restore { page, depth, saved } => {
                if self.path.get(1) != Some(page) {
                    return true;
                }
                // Wait until the target page has rendered its nodes.
                if self.children(*page).is_empty() {
                    return false;
                }
                let mut path = saved
                    .clone()
                    .or_else(|| self.page_paths.get(page).cloned())
                    .unwrap_or_else(|| self.path.clone());
                path.truncate(self.valid_prefix(&path).max(2).min(*depth));
                if self.valid_prefix(&path) < path.len() {
                    path = self.path[..2].to_vec();
                }
                self.set(path);
                while self.path.len() < *depth && self.enter() {}
                // Target page has built; clear Restore even if the page is
                // shallower than `depth` so later manual navigation is never
                // hijacked on subsequent frames.
                true
            }
        }
    }

    /// Length of the prefix of `path` whose nodes exist under their parents.
    fn valid_prefix(&self, path: &[NodeId]) -> usize {
        let mut parent = None;
        for (index, id) in path.iter().enumerate() {
            match self.node(*id) {
                Some(node) if node.parent == parent => parent = Some(*id),
                _ => return index,
            }
        }
        path.len()
    }

    /// The path from the rail to `id`, or empty when it is not registered.
    pub(crate) fn chain(&self, id: NodeId) -> Vec<NodeId> {
        let mut chain = Vec::new();
        let mut cursor = Some(id);
        while let Some(id) = cursor {
            let Some(node) = self.node(id) else {
                return Vec::new();
            };
            chain.push(id);
            cursor = node.parent;
            if chain.len() > 16 {
                return Vec::new();
            }
        }
        chain.reverse();
        chain
    }

    /// Replace the path and record the memories it implies.
    fn set(&mut self, path: Vec<NodeId>) {
        if let Some(first) = path.first() {
            self.memory.insert(rail_key(), *first);
        }
        // Chrome groups are never remembered: entering a page lands on
        // the page, and leaving a bar returns to the group it left.
        for pair in path.windows(2) {
            if !self.node(pair[1]).is_some_and(|node| node.kind.is_chrome()) {
                self.memory.insert(pair[0], pair[1]);
            }
        }
        if let Some(page) = path.get(1)
            && matches!(self.node(*page).map(|n| &n.kind), Some(NodeKind::Page(_)))
        {
            self.page_paths.insert(*page, path.clone());
        }
        if !path.is_empty() {
            self.last_path = path.clone();
        }
        self.path = path;
    }

    pub(crate) fn path(&self) -> &[NodeId] {
        &self.path
    }

    /// The nodes on the path, rail first.
    pub(crate) fn path_nodes(&self) -> Vec<&NavNode> {
        self.path.iter().filter_map(|id| self.node(*id)).collect()
    }

    pub(crate) fn current(&self) -> Option<&NavNode> {
        self.path.last().and_then(|id| self.node(*id))
    }

    pub(crate) fn current_id(&self) -> Option<NodeId> {
        self.path.last().copied()
    }

    pub(crate) fn is_active(&self) -> bool {
        !self.path.is_empty()
    }

    pub(crate) fn focused(&self, id: NodeId) -> bool {
        self.path.last() == Some(&id)
    }

    /// Whether the focused item of `group` is item `index`.
    pub(crate) fn item_focused(&self, group: ItemGroup, index: usize) -> bool {
        self.focused(group.item_id(index))
    }

    /// The focused item list entry, if the ring is on one.
    pub(crate) fn current_item(&self) -> Option<(ItemGroup, usize)> {
        match self.current()?.kind {
            NodeKind::Item(group, index) => Some((group, index)),
            _ => None,
        }
    }

    /// Whether the path changed since `begin`.
    pub(crate) fn position_unchanged(&self) -> bool {
        self.path == self.previous
    }

    pub(crate) fn clear(&mut self) {
        self.path.clear();
        self.pending.clear();
    }

    /// Focus the node a pointer click hit, once this frame's tree is known.
    pub(crate) fn sync(&mut self, id: NodeId) {
        self.pending
            .retain(|(step, _)| !matches!(step, Pending::Sync(_)));
        self.pending.push((Pending::Sync(id), 1));
    }

    /// Focus `id` once a later frame builds it.
    pub(crate) fn sync_later(&mut self, id: NodeId) {
        self.pending
            .retain(|(step, _)| !matches!(step, Pending::Sync(_)));
        self.pending.push((Pending::Sync(id), PENDING_FRAMES));
    }

    /// Focus the item a pointer click hit.
    pub(crate) fn sync_item(&mut self, group: ItemGroup, index: usize) {
        self.sync(group.item_id(index));
    }

    /// Show the ring again from pointer mode: the last path where it is
    /// still valid, else `fallback` on the rail.
    pub(crate) fn ensure(&mut self, fallback: NodeId) {
        if !self.path.is_empty() {
            return;
        }
        let mut path = self.last_path.clone();
        path.truncate(self.valid_prefix(&path));
        if path.is_empty() && self.node(fallback).is_some() {
            path = vec![fallback];
        }
        self.set(path);
    }

    /// Children of `parent` in reading order: top to bottom, then left to
    /// right. Chrome groups come last.
    pub(crate) fn children(&self, parent: NodeId) -> Vec<&NavNode> {
        let mut children: Vec<&NavNode> = self
            .nodes
            .iter()
            .filter(|node| node.parent == Some(parent))
            .collect();
        children.sort_by(|a, b| {
            a.kind
                .is_chrome()
                .cmp(&b.kind.is_chrome())
                .then(
                    (a.rect.min.y / 4.0)
                        .floor()
                        .total_cmp(&(b.rect.min.y / 4.0).floor()),
                )
                .then(a.rect.min.x.total_cmp(&b.rect.min.x))
        });
        children
    }

    /// The remembered child of `parent`, else its first child.
    fn landing(&self, parent: NodeId) -> Option<NodeId> {
        let children = self.children(parent);
        self.memory
            .get(&parent)
            .filter(|id| children.iter().any(|child| child.id == **id))
            .copied()
            .or_else(|| children.first().map(|child| child.id))
    }

    fn cancel_restore(&mut self) {
        self.pending
            .retain(|(step, _)| !matches!(step, Pending::Restore { .. }));
    }

    /// Confirm on a container: enter its remembered child. `false` when it
    /// has no children (yet).
    pub(crate) fn enter(&mut self) -> bool {
        self.cancel_restore();
        let Some(current) = self.current_id() else {
            return false;
        };
        let Some(child) = self.landing(current) else {
            return false;
        };
        let mut path = self.path.clone();
        path.push(child);
        self.set(path);
        true
    }

    /// Enter `id`'s remembered child once the next frames build it, for
    /// containers whose children appear only after the confirm acts.
    pub(crate) fn enter_later(&mut self, id: NodeId) {
        self.pending
            .retain(|(step, _)| !matches!(step, Pending::Descend(_)));
        self.pending.push((Pending::Descend(id), PENDING_FRAMES));
    }

    /// Close: go out one level. `false` at the rail (and in pointer mode).
    pub(crate) fn leave(&mut self) -> bool {
        self.cancel_restore();
        if self.path.len() <= 1 {
            return false;
        }
        let mut path = self.path.clone();
        path.pop();
        self.set(path);
        true
    }

    /// Put the ring on `id` (a registered node) with its whole chain.
    pub(crate) fn focus_node(&mut self, id: NodeId) -> bool {
        self.cancel_restore();
        let chain = self.chain(id);
        if chain.is_empty() {
            return false;
        }
        self.set(chain);
        true
    }

    /// Next/previous: show another page of the section and keep the depth.
    /// The page's own path comes back once its nodes build.
    pub(crate) fn switch_page(&mut self, section: usize, page: usize) {
        let depth = self.path.len();
        let page = page_id(section, page);
        let section = section_id(section);
        if depth <= 1 {
            // On the rail the ring stays there; the page still remembers.
            return;
        }
        let saved = self.page_paths.get(&page).cloned();
        self.set(vec![section, page]);
        if let Some(saved_path) = saved.clone() {
            self.page_paths.insert(page, saved_path);
        }
        self.pending
            .retain(|(step, _)| !matches!(step, Pending::Restore { .. } | Pending::Descend(_)));
        if depth > 2 {
            self.pending
                .push((Pending::Restore { page, depth, saved }, PENDING_FRAMES));
        }
    }

    /// Move to the nearest sibling in `dir`, without wrap. Past the page's
    /// left edge the rail takes the ring; past its top and bottom the
    /// toolbar and actions do. Right on the rail goes back into the page.
    pub(crate) fn move_dir(&mut self, dir: Dir) -> bool {
        self.cancel_restore();
        let Some(current) = self.current().cloned() else {
            return false;
        };
        if let NodeKind::Chrome(bar) = current.kind {
            return match (bar, dir) {
                (_, Dir::Left) => {
                    self.rail_return = Some(self.path.clone());
                    let rail = self.path[0];
                    self.set(vec![rail]);
                    true
                }
                (Chrome::Toolbar, Dir::Down) | (Chrome::Actions, Dir::Up) => {
                    let Some(target) = current
                        .parent
                        .and_then(|parent| self.landing(parent))
                        .filter(|id| !self.node(*id).is_some_and(|node| node.kind.is_chrome()))
                    else {
                        return false;
                    };
                    let mut path = self.path.clone();
                    path.pop();
                    path.push(target);
                    self.set(path);
                    true
                }
                _ => false,
            };
        }
        let target = self
            .nodes
            .iter()
            .filter(|node| {
                node.parent == current.parent && node.id != current.id && !node.kind.is_chrome()
            })
            .filter_map(|node| score(current.rect, node.rect, dir).map(|score| (score, node.id)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id);
        if let Some(target) = target {
            let mut path = self.path.clone();
            path.pop();
            path.push(target);
            self.set(path);
            return true;
        }
        match (current.level(), dir) {
            (Level::Rail, Dir::Right) => {
                if let Some(back) = self.rail_return.take()
                    && back.first() == Some(&current.id)
                    && self.valid_prefix(&back) == back.len()
                {
                    self.set(back);
                    return true;
                }
                self.enter()
            }
            (Level::Rail, _) => false,
            (_, Dir::Left) => {
                self.rail_return = Some(self.path.clone());
                let rail = self.path[0];
                self.set(vec![rail]);
                true
            }
            (_, Dir::Up | Dir::Down) => {
                let bar = if dir == Dir::Up {
                    Chrome::Toolbar
                } else {
                    Chrome::Actions
                };
                let bar = bar.id();
                if self
                    .node(bar)
                    .is_some_and(|node| node.parent == current.parent)
                {
                    let mut path = self.path.clone();
                    path.pop();
                    path.push(bar);
                    self.set(path);
                    return true;
                }
                false
            }
            _ => false,
        }
    }
}

/// Distance score of `to` from `from` in `dir`, or `None` when `to` is not
/// in that direction. A neighbour in the same row or column wins over any
/// diagonal one; the gap along the direction picks among them, and
/// start-edge alignment breaks near ties, so down from a field lands on
/// the field under it, not on its neighbour.
fn score(from: Rect, to: Rect, dir: Dir) -> Option<f32> {
    let (a, b) = (from.center(), to.center());
    let (along, gap, across, align) = match dir {
        Dir::Right => (
            b.x - a.x,
            to.min.x - from.max.x,
            span_gap(from.y_range(), to.y_range()),
            (to.min.y - from.min.y).abs(),
        ),
        Dir::Left => (
            a.x - b.x,
            from.min.x - to.max.x,
            span_gap(from.y_range(), to.y_range()),
            (to.min.y - from.min.y).abs(),
        ),
        Dir::Down => (
            b.y - a.y,
            to.min.y - from.max.y,
            span_gap(from.x_range(), to.x_range()),
            (to.min.x - from.min.x).abs(),
        ),
        Dir::Up => (
            a.y - b.y,
            from.min.y - to.max.y,
            span_gap(from.x_range(), to.x_range()),
            (to.min.x - from.min.x).abs(),
        ),
    };
    // Siblings in the beam (overlapping across the direction) always win;
    // outside it the offset across counts three times.
    let beam = if across > 0.5 { 100_000.0 } else { 0.0 };
    (along > 0.5).then(|| beam + gap.max(0.0) + across * 3.0 + align * 0.1 + along * 0.01)
}

fn span_gap(a: egui::Rangef, b: egui::Rangef) -> f32 {
    (b.min - a.max).max(a.min - b.max).max(0.0)
}

/// Paint the verb-mode ring around a focused node.
pub(crate) fn paint_focus_ring(ui: &egui::Ui, rect: Rect) {
    paint_ring(ui.painter(), rect);
}

pub(crate) fn paint_ring(painter: &egui::Painter, rect: Rect) {
    painter.rect_stroke(
        rect.expand(2.0),
        6.0,
        egui::Stroke::new(2.0_f32, crate::ACCENT),
        egui::StrokeKind::Outside,
    );
}
