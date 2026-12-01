//! Derived profile work runs only when an edit or a worker result changes it.
use super::Page;
use niri_xmb::flydigi::config::KeyTarget;

#[derive(Default)]
pub(super) struct Derived {
    revision: Option<u64>,
    #[cfg(test)]
    evaluations: u64,
    pub(super) dirty: bool,
    pub(super) validation: Option<String>,
    pub(super) mapped: usize,
    pub(super) key_changes: usize,
}

impl Page {
    pub(super) fn invalidate(&mut self) {
        self.revision += 1;
    }

    pub(super) fn update_derived(&mut self) {
        if self.derived.revision == Some(self.revision) {
            return;
        }
        self.derived = Derived {
            revision: Some(self.revision),
            #[cfg(test)]
            evaluations: self.derived.evaluations + 1,
            dirty: self.dirty(),
            validation: self.validation_error(),
            mapped: self.config.as_ref().map_or(0, |config| {
                config
                    .keys
                    .iter()
                    .filter(|key| key.target != KeyTarget::Identity)
                    .count()
            }),
            key_changes: self.count_key_changes(),
        };
    }

    pub(super) fn can_request_save_cached(&self) -> bool {
        self.summary.is_some()
            && !self.different_controller
            && !self.pending_switch
            && self.config.is_some()
            && self.derived.dirty
            && self.derived.validation.is_none()
            && self.pending_write.is_none()
            && !self.busy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flydigi::fixture::{FixtureOptions, FixtureState};

    #[test]
    fn derived_work_is_cached_until_an_edit_or_restore_changes_revision() {
        let mut page = Page::fixture(FixtureOptions {
            state: FixtureState::Idle,
            slot: 0,
            focus: None,
        });
        page.update_derived();
        let evaluations = page.derived.evaluations;
        for _ in 0..50 {
            page.update_derived();
        }
        assert_eq!(page.derived.evaluations, evaluations);
        assert!(!page.derived.dirty);
        let snapshot = page.snapshot();
        page.config.as_mut().unwrap().name = "Edited".into();
        page.invalidate();
        page.update_derived();
        assert!(page.derived.dirty);
        assert!(page.can_request_save_cached());
        page.config.as_mut().unwrap().name = "a".repeat(30);
        page.invalidate();
        page.update_derived();
        assert!(page.derived.validation.is_some());
        assert!(!page.can_request_save_cached());
        page.restore(snapshot);
        page.update_derived();
        assert!(!page.derived.dirty);
        assert!(page.derived.validation.is_none());
    }
}
