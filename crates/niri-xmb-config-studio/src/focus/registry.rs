//! Frame registry: what the shared widgets tell the navigation tree while
//! they draw. Widgets only hold a `Ui`, so the registry lives in egui's
//! temporary data and the studio takes it after the build.
//!
//! - `open_group`/`close_group` bracket a card; the scope stack gives each
//!   card its enclosing card as parent.
//! - `mark_row` records a field row's label and rect, which names the
//!   fields drawn inside it.
//! - `mark_kind` records how confirm acts on a native stop.
//! - `request_step`/`take_step` carry editor steps from the nav pass to the
//!   widget that applies them on the next build.

use super::{FieldKind, NodeId};
use eframe::egui::{self, Id, Rect, Ui};
use std::collections::HashMap;

/// One card the build drew.
#[derive(Clone, Debug)]
pub(crate) struct GroupMark {
    pub id: NodeId,
    /// The enclosing card, if any.
    pub parent: Option<NodeId>,
    pub rect: Rect,
    pub title: String,
    /// The collapse key, so confirm can expand a collapsed card.
    pub key: String,
    pub collapsed: bool,
}

#[derive(Clone, Default, Debug)]
pub(crate) struct FrameMarks {
    pub groups: Vec<GroupMark>,
    scope: Vec<NodeId>,
    /// Row label rects and texts.
    pub rows: Vec<(Rect, String)>,
    pub kinds: HashMap<Id, FieldKind>,
    /// Exact names for fields whose painted label is not row text.
    pub labels: HashMap<Id, String>,
    /// Text inputs that edit local UI state rather than the config model, so
    /// Ctrl+Z/Y stay inside the text box instead of triggering studio history.
    pub local_text: Vec<Id>,
}

fn marks_id() -> Id {
    Id::new("studio-nav-marks")
}

fn steps_id() -> Id {
    Id::new("studio-nav-steps")
}

fn with_marks<R>(ctx: &egui::Context, write: impl FnOnce(&mut FrameMarks) -> R) -> R {
    ctx.data_mut(|data| write(data.get_temp_mut_or_default::<FrameMarks>(marks_id())))
}

/// Start an empty registry for this frame.
pub(crate) fn begin_marks(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(marks_id(), FrameMarks::default()));
}

/// Take the registry the build filled.
pub(crate) fn take_marks(ctx: &egui::Context) -> FrameMarks {
    ctx.data_mut(|data| data.remove_temp::<FrameMarks>(marks_id()))
        .unwrap_or_default()
}

/// Open a card scope. Fields drawn until `close_group` belong to it.
pub(crate) fn open_group(ui: &Ui, key: &str, title: &str, collapsed: bool) -> NodeId {
    let id = Id::new(("studio-nav-group", key));
    with_marks(ui.ctx(), |marks| {
        marks.groups.push(GroupMark {
            id,
            parent: marks.scope.last().copied(),
            rect: Rect::NOTHING,
            title: title.to_string(),
            key: key.to_string(),
            collapsed,
        });
        marks.scope.push(id);
    });
    id
}

/// Close the card scope `id` and record the card's drawn rect.
pub(crate) fn close_group(ui: &Ui, id: NodeId, rect: Rect) {
    with_marks(ui.ctx(), |marks| {
        if let Some(position) = marks.scope.iter().rposition(|open| *open == id) {
            marks.scope.truncate(position);
        }
        if let Some(group) = marks.groups.iter_mut().rev().find(|group| group.id == id) {
            group.rect = rect;
        }
    });
}

/// Name the fields drawn right of the label at `rect`, on its line.
pub(crate) fn mark_row(ui: &Ui, rect: Rect, label: &str) {
    if label.is_empty() {
        return;
    }
    with_marks(ui.ctx(), |marks| marks.rows.push((rect, label.to_string())));
}

/// Record how confirm acts on the native stop `id`.
pub(crate) fn mark_kind(ui: &Ui, id: Id, kind: FieldKind) {
    with_marks(ui.ctx(), |marks| {
        marks.kinds.insert(id, kind);
    });
}

/// Name a native stop whose visible text is painted instead of a row label.
pub(crate) fn mark_label(ui: &Ui, id: Id, label: &str) {
    with_marks(ui.ctx(), |marks| {
        marks.labels.insert(id, label.to_string());
    });
}

/// Mark a text input as local (non-model) so global undo/redo does not steal
/// Ctrl+Z/Y from it or hold back Hot Save.
pub(crate) fn mark_local_text(ui: &Ui, id: Id) {
    with_marks(ui.ctx(), |marks| marks.local_text.push(id));
}

/// Ask the widget `id` to step its value by `delta` on the next build.
pub(crate) fn request_step(ctx: &egui::Context, id: Id, delta: i32) {
    ctx.data_mut(|data| {
        *data
            .get_temp_mut_or_default::<HashMap<Id, i32>>(steps_id())
            .entry(id)
            .or_default() += delta;
    });
}

/// The step the nav pass asked of widget `id`, once.
pub(crate) fn take_step(ui: &Ui, id: Id) -> i32 {
    ui.ctx().data_mut(|data| {
        data.get_temp_mut_or_default::<HashMap<Id, i32>>(steps_id())
            .remove(&id)
            .unwrap_or(0)
    })
}

/// Drop steps no widget took (its field vanished).
pub(crate) fn clear_steps(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove_temp::<HashMap<Id, i32>>(steps_id()));
}
