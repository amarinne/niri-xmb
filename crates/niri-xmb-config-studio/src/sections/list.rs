//! List editors on the Popup and FlyDigi pages: every row is a navigation
//! Group that holds its fields, a final "+ Add" row seeds a valid item, and
//! Delete opens a confirmation on Cancel. Close cancels it (`cancel_delete`
//! in the verb close ladder).
//!
//! The pages that draw lists cannot all reach `StudioApp` (the FlyDigi page
//! holds only its own state), so the open confirmation and the ring moves a
//! list asks for live in egui's temporary data.

use crate::i18n::label_for_key;
use crate::{TEXT_MUTED, focus};
use eframe::egui::{self, Id, Rect, RichText, Ui};

/// Native stops a list records: widget id plus rect.
pub(crate) type Stops = Vec<(Id, Rect)>;

/// The open delete confirmation.
#[derive(Clone, Debug)]
struct OpenDelete {
    key: String,
    /// The Delete button, where the ring returns on Cancel.
    delete: Id,
    /// The pass that last drew the confirmation.
    pass: u64,
    /// Put the ring on Cancel the next time the confirmation draws.
    focus_cancel: bool,
}

fn open_id() -> Id {
    Id::new("studio-list-delete")
}

fn focus_id() -> Id {
    Id::new("studio-list-focus")
}

fn open_delete(ctx: &egui::Context) -> Option<OpenDelete> {
    ctx.data(|data| data.get_temp::<OpenDelete>(open_id()))
}

fn set_open(ctx: &egui::Context, open: Option<OpenDelete>) {
    ctx.data_mut(|data| match open {
        Some(open) => data.insert_temp(open_id(), open),
        None => data.remove::<OpenDelete>(open_id()),
    });
}

/// Ask the studio to put the ring on `id` once a frame builds it.
pub(crate) fn request_focus(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|data| data.insert_temp(focus_id(), id));
    ctx.request_repaint();
}

/// The ring move a list asked for this frame, once.
pub(crate) fn take_focus_request(ctx: &egui::Context) -> Option<Id> {
    ctx.data_mut(|data| {
        let id = data.get_temp::<Id>(focus_id());
        data.remove::<Id>(focus_id());
        id
    })
}

/// The navigation Group id of the list row `key`.
pub(crate) fn row_id(key: &str) -> Id {
    Id::new(("studio-nav-group", group_key(key).as_str()))
}

/// Row groups get their own key space beside the cards.
fn group_key(key: &str) -> String {
    format!("list:{key}")
}

/// Draw one list row as a navigation Group named `title`.
pub(crate) fn row_group<R>(
    ui: &mut Ui,
    key: &str,
    title: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let group = focus::open_group(ui, &group_key(key), title, false);
    let inner = ui.vertical(add);
    focus::close_group(ui, group, inner.response.rect);
    inner.inner
}

/// Name a button field in the tree (breadcrumb and hint bar) by its text:
/// a zero-width row label at its left edge.
fn name(ui: &Ui, response: &egui::Response, text: &str) {
    let rect = response.rect;
    focus::mark_row(
        ui,
        Rect::from_min_max(rect.left_top(), egui::pos2(rect.left(), rect.bottom())),
        text,
    );
}

/// The Delete field of row `key`. It opens (or closes) the confirmation
/// that `delete_confirm` draws.
pub(crate) fn delete_button(ui: &mut Ui, stops: &mut Stops, key: &str) {
    let text = label_for_key("ui.list.delete", "Delete");
    let delete = ui.small_button(text);
    name(ui, &delete, text);
    stops.push((delete.id, delete.rect));
    if delete.clicked() {
        let open = open_delete(ui.ctx()).is_some_and(|open| open.key == key);
        set_open(
            ui.ctx(),
            (!open).then(|| OpenDelete {
                key: key.to_string(),
                delete: delete.id,
                pass: ui.ctx().cumulative_pass_nr(),
                focus_cancel: true,
            }),
        );
    }
}

/// The confirmation of row `key`, when it is open: `question`, Cancel, then
/// Delete. It opens with the ring on Cancel. `true` once Delete is chosen.
pub(crate) fn delete_confirm(ui: &mut Ui, stops: &mut Stops, key: &str, question: &str) -> bool {
    let Some(mut open) = open_delete(ui.ctx()).filter(|open| open.key == key) else {
        return false;
    };
    let mut confirmed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(question).size(11.0).color(TEXT_MUTED));
        let text = label_for_key("ui.list.cancel", "Cancel");
        let cancel = ui.button(text);
        name(ui, &cancel, text);
        stops.push((cancel.id, cancel.rect));
        let text = label_for_key("ui.list.confirm_delete", "Delete");
        let delete = ui.button(text);
        name(ui, &delete, text);
        stops.push((delete.id, delete.rect));
        if open.focus_cancel {
            open.focus_cancel = false;
            request_focus(ui.ctx(), cancel.id);
        }
        open.pass = ui.ctx().cumulative_pass_nr();
        if cancel.clicked() {
            request_focus(ui.ctx(), open.delete);
            set_open(ui.ctx(), None);
        } else if delete.clicked() {
            confirmed = true;
            set_open(ui.ctx(), None);
        } else {
            set_open(ui.ctx(), Some(open.clone()));
        }
    });
    confirmed
}

/// Close while a confirmation shows: cancel it. Returns the Delete button
/// the ring goes back to, or `None` when no confirmation is on screen.
pub(crate) fn cancel_delete(ctx: &egui::Context) -> Option<Id> {
    let open = open_delete(ctx)?;
    set_open(ctx, None);
    // A confirmation whose row is gone no longer draws: it holds no close.
    (open.pass + 2 >= ctx.cumulative_pass_nr()).then_some(open.delete)
}

/// Whether row `key` shows its confirmation.
#[cfg(test)]
pub(crate) fn delete_open(ctx: &egui::Context, key: &str) -> bool {
    open_delete(ctx).is_some_and(|open| open.key == key)
}
