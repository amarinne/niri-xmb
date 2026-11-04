//! D6 nav layer: semantic focus regions driven by Tab, arrows, Enter and Esc.
//!
//! The engine owns Tab, arrows, Enter and Esc while it steers, and hands
//! keys to native widgets while one holds focus: Enter on a content stop
//! moves native focus there (editing), Tab then chains through fields, and
//! Esc resumes the engine at the remembered stop. Pointer clicks and Esc
//! from Browse leave keyboard mode, so typing never gets yanked away.

use eframe::egui;
use std::collections::HashMap;

/// A keyboard-navigable region. Tab cycles regions; arrows move within one.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum FocusRegion {
    /// The sidebar section list (Controller, FlyDigi, Popup, Keyboard).
    NavRail,
    /// The Controller page tab strip (Buttons, Analog, Diagnostics, Device).
    ControllerTabs,
    /// The Buttons page situation tabs (Desktop, Popup, sets, Holds).
    Situations,
    /// The clickable button callouts, in draw order. Shoulder-set grids use
    /// their own UI and stay out until they get a region.
    Callouts,
    /// The open dock's pickable items in draw order: Nothing, Default, then
    /// every action the mouse, keyboard and desktop visuals offer.
    Dock,
    /// The shoulder-set grid slots in draw order: one panel's eight slots,
    /// then the other's, then the buttons outside the crosses.
    Grid,
    /// Native widgets in build order: shared fields record their id and
    /// rect while drawing. Enter moves native focus to the stop (editing);
    /// Esc resumes the engine here.
    Content,
}

/// A position inside the registered regions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FocusPosition(pub FocusRegion, pub usize);

/// Per-frame registry of focusable regions plus the keyboard position.
#[derive(Default)]
pub(crate) struct FocusEngine {
    /// Regions registered this frame, in Tab order, with their item counts.
    regions: Vec<(FocusRegion, usize)>,
    /// Current keyboard position. `None` means pointer mode.
    current: Option<FocusPosition>,
    /// Position at `begin`, so a pointer click that hits no registered item
    /// can be told apart from one that syncs the engine.
    previous: Option<FocusPosition>,
    /// Last index per region, so Tab keeps its place when cycling back.
    remembered: HashMap<FocusRegion, usize>,
}

impl FocusEngine {
    /// Snapshot the position and drop last frame's registrations.
    pub(crate) fn begin(&mut self) {
        self.previous = self.current;
        self.regions.clear();
    }

    /// Register a region's item count for this frame, in Tab order.
    pub(crate) fn register(&mut self, region: FocusRegion, items: usize) {
        if let Some(slot) = self.regions.iter_mut().find(|(id, _)| *id == region) {
            slot.1 = items;
        } else {
            self.regions.push((region, items));
        }
    }

    /// Drop the position when its region vanished or shrank past it, so
    /// leaving the page never strands the ring on a stale tab.
    pub(crate) fn end(&mut self) {
        let valid = self.current.is_some_and(|FocusPosition(region, item)| {
            self.count(region).is_some_and(|count| item < count)
        });
        if !valid {
            self.current = None;
        }
    }

    fn count(&self, region: FocusRegion) -> Option<usize> {
        self.regions
            .iter()
            .find(|(id, _)| *id == region)
            .map(|(_, count)| *count)
    }

    fn remembered_index(&self, region: FocusRegion, count: usize) -> usize {
        self.remembered
            .get(&region)
            .copied()
            .unwrap_or(0)
            .min(count.saturating_sub(1))
    }

    pub(crate) fn current(&self) -> Option<FocusPosition> {
        self.current
    }

    pub(crate) fn is_active(&self) -> bool {
        self.current.is_some()
    }

    /// Whether the position moved since `begin`.
    pub(crate) fn position_unchanged(&self) -> bool {
        self.current == self.previous
    }

    pub(crate) fn focused(&self, region: FocusRegion, item: usize) -> bool {
        self.current == Some(FocusPosition(region, item))
    }

    /// Sync the engine to a pointer click. Out-of-range items are ignored.
    pub(crate) fn focus(&mut self, region: FocusRegion, item: usize) {
        if self.count(region).is_some_and(|count| item < count) {
            self.current = Some(FocusPosition(region, item));
            self.remembered.insert(region, item);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.current = None;
    }

    /// Enter the first region at its remembered index, without activating.
    pub(crate) fn ensure(&mut self) {
        if self.current.is_none()
            && let Some((region, count)) = self.regions.iter().find(|(_, count)| *count > 0)
        {
            let index = self.remembered_index(*region, *count);
            self.current = Some(FocusPosition(*region, index));
        }
    }

    /// Move to the next (or previous) region, restoring its kept place.
    pub(crate) fn tab_next(&mut self, back: bool) {
        if let Some(FocusPosition(region, item)) = self.current {
            self.remembered.insert(region, item);
        }
        let usable: Vec<(FocusRegion, usize)> = self
            .regions
            .iter()
            .copied()
            .filter(|(_, count)| *count > 0)
            .collect();
        if usable.is_empty() {
            self.current = None;
            return;
        }
        let next = match self.current {
            None => {
                if back {
                    usable.last()
                } else {
                    usable.first()
                }
            }
            Some(FocusPosition(region, _)) => match usable.iter().position(|(id, _)| *id == region)
            {
                Some(index) => {
                    let next = if back {
                        (index + usable.len() - 1) % usable.len()
                    } else {
                        (index + 1) % usable.len()
                    };
                    usable.get(next)
                }
                None => {
                    if back {
                        usable.last()
                    } else {
                        usable.first()
                    }
                }
            },
        };
        if let Some((region, count)) = next {
            let index = self.remembered_index(*region, *count);
            self.current = Some(FocusPosition(*region, index));
        }
    }

    /// Move within the region, wrapping at the ends. From pointer mode the
    /// landing is directional: Right and Down enter at the first item, Left
    /// and Up at the last, like a radio group with no selection.
    pub(crate) fn move_within(&mut self, delta: isize) {
        match self.current {
            Some(FocusPosition(region, item)) => {
                if let Some(count) = self.count(region).filter(|count| *count > 0) {
                    let next = (item as isize + delta).rem_euclid(count as isize) as usize;
                    self.current = Some(FocusPosition(region, next));
                    self.remembered.insert(region, next);
                }
            }
            None => {
                if let Some((region, count)) = self.regions.iter().find(|(_, count)| *count > 0) {
                    let index = if delta < 0 { count - 1 } else { 0 };
                    self.current = Some(FocusPosition(*region, index));
                    self.remembered.insert(*region, index);
                }
            }
        }
    }
}

/// Paint the keyboard-mode ring around a focused item.
pub(crate) fn paint_focus_ring(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_stroke(
        rect.expand(2.0),
        6.0,
        egui::Stroke::new(2.0_f32, crate::ACCENT),
        egui::StrokeKind::Outside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine_with_tabs(items: usize) -> FocusEngine {
        let mut engine = FocusEngine::default();
        engine.begin();
        engine.register(FocusRegion::Situations, items);
        engine.end();
        engine
    }

    #[test]
    fn cold_tab_enters_first_region_at_zero() {
        let mut engine = engine_with_tabs(4);
        assert!(!engine.is_active());
        engine.tab_next(false);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::Situations, 0))
        );
    }

    #[test]
    fn tab_keeps_position_within_a_single_region() {
        let mut engine = engine_with_tabs(4);
        engine.tab_next(false);
        engine.move_within(1);
        engine.move_within(1);
        engine.tab_next(false);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::Situations, 2))
        );
    }

    #[test]
    fn arrows_wrap_within_the_region() {
        let mut engine = engine_with_tabs(3);
        engine.tab_next(false);
        engine.move_within(-1);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::Situations, 2))
        );
        engine.move_within(1);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::Situations, 0))
        );
    }

    #[test]
    fn cold_arrows_land_directionally() {
        let mut right = engine_with_tabs(3);
        right.move_within(1);
        assert_eq!(
            right.current(),
            Some(FocusPosition(FocusRegion::Situations, 0))
        );
        let mut left = engine_with_tabs(3);
        left.move_within(-1);
        assert_eq!(
            left.current(),
            Some(FocusPosition(FocusRegion::Situations, 2))
        );
    }

    #[test]
    fn end_clears_positions_outside_the_registered_regions() {
        let mut engine = engine_with_tabs(3);
        engine.tab_next(false);
        engine.begin();
        engine.end();
        assert_eq!(engine.current(), None);
    }

    #[test]
    fn focus_rejects_out_of_range_items() {
        let mut engine = engine_with_tabs(2);
        engine.focus(FocusRegion::Situations, 9);
        assert_eq!(engine.current(), None);
        engine.focus(FocusRegion::Situations, 1);
        assert!(engine.focused(FocusRegion::Situations, 1));
    }

    #[test]
    fn ensure_restores_the_remembered_index() {
        let mut engine = engine_with_tabs(4);
        engine.tab_next(false);
        engine.move_within(1);
        engine.move_within(1);
        engine.clear();
        assert!(!engine.is_active());
        engine.ensure();
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::Situations, 2))
        );
    }

    fn engine_with_three_regions() -> FocusEngine {
        let mut engine = FocusEngine::default();
        engine.begin();
        engine.register(FocusRegion::NavRail, 4);
        engine.register(FocusRegion::ControllerTabs, 4);
        engine.register(FocusRegion::Situations, 3);
        engine.end();
        engine
    }

    #[test]
    fn tab_cycles_regions_in_registration_order() {
        let mut engine = engine_with_three_regions();
        engine.tab_next(false);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::NavRail, 0))
        );
        engine.tab_next(false);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::ControllerTabs, 0))
        );
        engine.tab_next(false);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::Situations, 0))
        );
        engine.tab_next(false);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::NavRail, 0))
        );
    }

    #[test]
    fn back_tab_restores_each_regions_kept_place() {
        let mut engine = engine_with_three_regions();
        engine.tab_next(false);
        engine.tab_next(false);
        engine.move_within(1);
        engine.move_within(1);
        engine.tab_next(false);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::Situations, 0))
        );
        engine.tab_next(true);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::ControllerTabs, 2))
        );
        engine.tab_next(true);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::NavRail, 0))
        );
    }

    #[test]
    fn tab_skips_empty_regions() {
        let mut engine = FocusEngine::default();
        engine.begin();
        engine.register(FocusRegion::NavRail, 0);
        engine.register(FocusRegion::ControllerTabs, 4);
        engine.end();
        engine.tab_next(false);
        assert_eq!(
            engine.current(),
            Some(FocusPosition(FocusRegion::ControllerTabs, 0))
        );
    }

    #[test]
    fn begin_snapshots_the_previous_position() {
        let mut engine = engine_with_tabs(3);
        engine.tab_next(false);
        engine.begin();
        engine.register(FocusRegion::Situations, 3);
        assert!(engine.position_unchanged());
        engine.move_within(1);
        assert!(!engine.position_unchanged());
    }
}
