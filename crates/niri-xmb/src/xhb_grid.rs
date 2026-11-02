//! Shared cross-hotbar geometry and resolved learning-overlay data.
use crate::config::{NaviAction, XhbSet};

/// Positions: top, left, right, bottom; D-pad then face buttons.
pub const CODES: [&str; 8] = [
    "BTN_DPAD_UP",
    "BTN_DPAD_LEFT",
    "BTN_DPAD_RIGHT",
    "BTN_DPAD_DOWN",
    "BTN_NORTH",
    "BTN_WEST",
    "BTN_EAST",
    "BTN_SOUTH",
];
pub const POSITIONS: [(f32, f32); 8] = [
    (1., 0.),
    (0., 1.),
    (2., 1.),
    (1., 2.),
    (4.5, 0.),
    (3.5, 1.),
    (5.5, 1.),
    (4.5, 2.),
];
pub const WIDTH: f32 = 6.5;

#[derive(Debug, Clone, PartialEq)]
pub struct LearningState {
    pub active: Option<XhbSet>,
    pub sides: [[Option<NaviAction>; 8]; 2],
}

impl LearningState {
    pub fn active_side(&self) -> Option<usize> {
        self.active.map(|set| match set {
            XhbSet::L | XhbSet::Ll | XhbSet::RThenL => 0,
            XhbSet::R | XhbSet::Rr | XhbSet::LThenR => 1,
        })
    }
    pub fn side_set(&self, side: usize) -> XhbSet {
        if self.active_side() == Some(side) {
            self.active.unwrap()
        } else if side == 0 {
            XhbSet::L
        } else {
            XhbSet::R
        }
    }
}

/// Compact two-line labels remain readable inside square slots.
pub fn action_label(action: Option<NaviAction>) -> String {
    use crate::config::{NaviNiriAction as N, PointerButton as P};
    use NaviAction::*;
    match action {
        None => "Unbound".into(),
        Some(Pointer(button)) => match button {
            P::Left => "Left click",
            P::Right => "Right click",
            P::Middle => "Middle click",
            P::Side => "Back",
            P::Extra => "Forward",
        }
        .into(),
        Some(Key(code)) => format!("{:?}", evdev::KeyCode(code))
            .trim_start_matches("KEY_")
            .replace('_', " "),
        Some(XmbOpen) => "Open XMB".into(),
        Some(Scroll(v)) => if v < 0 { "Scroll up" } else { "Scroll down" }.into(),
        Some(ScrollH(v)) => if v < 0 { "Scroll left" } else { "Scroll right" }.into(),
        Some(Move(x, y)) => if x < 0 {
            "Pointer left"
        } else if x > 0 {
            "Pointer right"
        } else if y < 0 {
            "Pointer up"
        } else {
            "Pointer down"
        }
        .into(),
        Some(Niri(action)) => match action {
            N::FocusWorkspacePrev => "Workspace prev",
            N::FocusWorkspaceNext => "Workspace next",
            N::FocusWindowPrev => "Window prev",
            N::FocusWindowNext => "Window next",
            N::MoveWindowWorkspacePrev => "Move WS prev",
            N::MoveWindowWorkspaceNext => "Move WS next",
            N::MoveColumnLeft => "Column left",
            N::MoveColumnRight => "Column right",
            N::FocusMonitorPrev => "Monitor prev",
            N::FocusMonitorNext => "Monitor next",
            N::MoveWindowMonitorPrev => "Move mon prev",
            N::MoveWindowMonitorNext => "Move mon next",
            N::ToggleOverview => "Overview",
            N::CloseWindow => "Close window",
        }
        .into(),
    }
}
