//! Panel session and pointer-press state machines for the daemon loop.

use crate::drag_preview::DragPreview;
use crate::drop_plan::DropTarget;
use crate::render::{DragVisual, InsertVisual};
use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Instant;

static EMPTY_OUTPUTS: LazyLock<HashSet<String>> = LazyLock::new(HashSet::new);

/// Why the popup is currently on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopupMode {
    #[default]
    Hidden,
    /// Opened by the user; takes input and stages a selection.
    Manual,
    /// Opened by itself to mirror Niri navigation; takes no input.
    Peek,
    /// A peek overlay the pointer has moved onto.
    ///
    /// Still a peek — no keyboard, no staged session — but it holds itself open
    /// under the pointer and highlights what is under it, so reaching for it and
    /// clicking is one continuous movement instead of a race against expiry.
    PeekArmed,
}

impl PopupMode {
    pub(crate) fn is_peek(self) -> bool {
        matches!(self, Self::Peek | Self::PeekArmed)
    }
}

/// Whether the border must show that XMB has an input path to the panel.
/// Passive peek can be visible but must keep the normal border.
pub(crate) fn panel_input_active(mode: PopupMode, peek_pointer_live: bool) -> bool {
    mode == PopupMode::Manual || (mode == PopupMode::PeekArmed && peek_pointer_live)
}

/// Toggle dismisses an already-manual popup; hidden or peek popups open or
/// promote into manual mode instead.
pub(crate) fn popup_toggle_closes(mode: PopupMode) -> bool {
    mode == PopupMode::Manual
}

/// Whether the popup currently owns gamepad input instead of the desktop or
/// focused application.
pub(crate) fn gamepad_popup_owns_input(mode: PopupMode, keyboard_focused: bool) -> bool {
    mode == PopupMode::Manual && keyboard_focused
}

/// Pointer takeover phase for a peek overlay.
///
/// Replaces separate `pointer_at: Option<Instant>` and `pointer_live: bool`
/// flags so the overlay cannot be simultaneously waiting for its grace period
/// and already claiming the pointer region.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PeekPointerPhase {
    #[default]
    Passive,
    /// Click-through grace period until `Instant`, after which the overlay
    /// claims the panel rectangle.
    GraceUntil(Instant),
    /// The overlay owns the panel pointer rectangle.
    Live,
}

/// Lifecycle stage of an active peek overlay.
///
/// `Armed` carries no expiry deadline: while the pointer rests on the panel,
/// it holds the overlay open until the pointer leaves (`disarm`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeekStage {
    Countdown { deadline: Option<Instant> },
    Armed,
}

/// Typed panel session state.
///
/// Every variant holds only the fields meaningful in that mode, so a hidden
/// panel cannot retain outputs, origin focus, follow candidates, or peek
/// timers, and a manual session can never inherit a peek deadline.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum PanelSession {
    #[default]
    Hidden,
    Peek {
        outputs: HashSet<String>,
        stage: PeekStage,
        pointer: PeekPointerPhase,
    },
    Manual {
        outputs: HashSet<String>,
        origin_focus: Option<u64>,
        follow_candidate: Option<(String, Instant)>,
    },
}

/// Drag progression for a window press.
///
/// A `DragPreview` can exist only once the pointer has crossed the drag
/// threshold, preventing stale previews on click-only presses.
#[derive(Debug, Clone)]
pub enum WindowDrag {
    Pending,
    Dragging { preview: Option<DragPreview> },
}

/// What a tracked pointer press is acting on.
///
/// Replaces the `POPUP_MOVE_PRESS = u64::MAX` sentinel and overloaded `app_id`
/// field so popup movement and window dragging are disjoint by type.
#[derive(Debug, Clone)]
pub enum PressTarget {
    Window {
        window_id: u64,
        app_id: String,
        drag: WindowDrag,
    },
    PopupMove {
        output: String,
        dragging: bool,
    },
}

#[derive(Debug, Clone)]
pub struct PressState {
    pub start_x: f64,
    pub start_y: f64,
    pub current_x: f64,
    pub current_y: f64,
    pub target: PressTarget,
}

impl PressState {
    pub fn window(window_id: u64, app_id: String, x: f64, y: f64) -> Self {
        Self {
            start_x: x,
            start_y: y,
            current_x: x,
            current_y: y,
            target: PressTarget::Window {
                window_id,
                app_id,
                drag: WindowDrag::Pending,
            },
        }
    }

    pub fn popup_move(output: String, x: f64, y: f64) -> Self {
        Self {
            start_x: x,
            start_y: y,
            current_x: x,
            current_y: y,
            target: PressTarget::PopupMove {
                output,
                dragging: false,
            },
        }
    }

    #[cfg(test)]
    pub fn is_popup_move(&self) -> bool {
        matches!(self.target, PressTarget::PopupMove { .. })
    }

    #[cfg(test)]
    pub fn is_dragging(&self) -> bool {
        match &self.target {
            PressTarget::Window { drag, .. } => matches!(drag, WindowDrag::Dragging { .. }),
            PressTarget::PopupMove { dragging, .. } => *dragging,
        }
    }

    pub fn window_preview(&self) -> Option<&DragPreview> {
        match &self.target {
            PressTarget::Window {
                drag: WindowDrag::Dragging { preview },
                ..
            } => preview.as_ref(),
            _ => None,
        }
    }

    pub fn drag_visual(&self) -> Option<DragVisual> {
        let PressTarget::Window {
            window_id,
            app_id,
            drag: WindowDrag::Dragging { preview },
        } = &self.target
        else {
            return None;
        };
        Some(DragVisual {
            window_id: *window_id,
            app_id: app_id.clone(),
            global_x: self.current_x,
            global_y: self.current_y,
            target_workspace: preview
                .as_ref()
                .and_then(|preview| preview.target_workspace),
            insert: preview.as_ref().and_then(|preview| {
                let DropTarget::WorkspaceInsert { output, index } = &preview.target else {
                    return None;
                };
                Some(InsertVisual {
                    output: output.clone(),
                    index: *index,
                })
            }),
            invalid: preview.as_ref().is_some_and(DragPreview::invalid),
        })
    }
}

/// Panel session plus any active pointer press (which may also originate from
/// a bar while the popup is `Hidden`, or from a `PeekArmed` border drag).
#[derive(Debug, Default)]
pub struct PanelState {
    session: PanelSession,
    press: Option<PressState>,
}

impl PanelState {
    pub fn mode(&self) -> PopupMode {
        match &self.session {
            PanelSession::Hidden => PopupMode::Hidden,
            PanelSession::Peek {
                stage: PeekStage::Countdown { .. },
                ..
            } => PopupMode::Peek,
            PanelSession::Peek {
                stage: PeekStage::Armed,
                ..
            } => PopupMode::PeekArmed,
            PanelSession::Manual { .. } => PopupMode::Manual,
        }
    }

    pub fn outputs(&self) -> &HashSet<String> {
        match &self.session {
            PanelSession::Hidden => &EMPTY_OUTPUTS,
            PanelSession::Peek { outputs, .. } | PanelSession::Manual { outputs, .. } => outputs,
        }
    }

    /// Whether the panel is on screen at all.
    pub fn is_open(&self) -> bool {
        !matches!(self.session, PanelSession::Hidden)
    }

    /// Open or retarget a passive/armed peek overlay on `outputs`.
    ///
    /// Preserves armed state and live pointer ownership across monitor moves.
    pub fn open_peek(&mut self, outputs: HashSet<String>, deadline: Option<Instant>) {
        if outputs.is_empty() {
            self.close();
            return;
        }
        match &mut self.session {
            PanelSession::Peek {
                outputs: current,
                stage,
                ..
            } => {
                *current = outputs;
                if let PeekStage::Countdown { deadline: current } = stage {
                    *current = deadline;
                }
            }
            PanelSession::Hidden | PanelSession::Manual { .. } => {
                self.session = PanelSession::Peek {
                    outputs,
                    stage: PeekStage::Countdown { deadline },
                    pointer: PeekPointerPhase::Passive,
                };
            }
        }
    }

    /// Update the expiry countdown of an active un-armed peek overlay.
    pub fn set_peek_deadline(&mut self, deadline: Option<Instant>) {
        if let PanelSession::Peek {
            stage: PeekStage::Countdown { deadline: current },
            ..
        } = &mut self.session
        {
            *current = deadline;
        }
    }

    pub fn peek_deadline(&self) -> Option<Instant> {
        match &self.session {
            PanelSession::Peek {
                stage: PeekStage::Countdown { deadline },
                ..
            } => *deadline,
            _ => None,
        }
    }

    pub fn peek_pointer_at(&self) -> Option<Instant> {
        match &self.session {
            PanelSession::Peek {
                pointer: PeekPointerPhase::GraceUntil(at),
                ..
            } => Some(*at),
            _ => None,
        }
    }

    pub fn peek_pointer_live(&self) -> bool {
        matches!(
            self.session,
            PanelSession::Peek {
                pointer: PeekPointerPhase::Live,
                ..
            }
        )
    }

    /// Start the click-through grace period for a peek overlay.
    pub fn arm_peek_pointer(&mut self, at: Instant) {
        if let PanelSession::Peek { pointer, .. } = &mut self.session
            && *pointer == PeekPointerPhase::Passive
        {
            *pointer = PeekPointerPhase::GraceUntil(at);
        }
    }

    /// The grace period has passed: the peek overlay claims its pointer rect.
    pub fn take_peek_pointer(&mut self) {
        if let PanelSession::Peek { pointer, .. } = &mut self.session {
            *pointer = PeekPointerPhase::Live;
        }
    }

    /// The pointer came to rest on a peek overlay: hold it open.
    pub fn arm_peek(&mut self) {
        if let PanelSession::Peek { stage, .. } = &mut self.session {
            *stage = PeekStage::Armed;
        }
    }

    /// The pointer left an armed overlay. Moving away is a refusal, so it
    /// leaves sooner than the countdown it never started would.
    pub fn disarm_peek(&mut self, deadline: Instant) {
        if let PanelSession::Peek { stage, .. } = &mut self.session
            && *stage == PeekStage::Armed
        {
            *stage = PeekStage::Countdown {
                deadline: Some(deadline),
            };
        }
    }

    /// Open a manual session on `outputs`, or promote an existing overlay into
    /// manual mode. Cancels any peek countdown and follow candidate.
    pub fn open_manual(&mut self, outputs: HashSet<String>, origin_focus: Option<u64>) {
        if outputs.is_empty() {
            self.close();
            return;
        }
        self.session = PanelSession::Manual {
            outputs,
            origin_focus,
            follow_candidate: None,
        };
    }

    /// Promote the currently visible peek overlay into manual mode in place,
    /// keeping its visible outputs.
    pub fn promote_in_place(&mut self, origin_focus: Option<u64>) {
        let outputs = match std::mem::take(&mut self.session) {
            PanelSession::Peek { outputs, .. } | PanelSession::Manual { outputs, .. } => outputs,
            PanelSession::Hidden => HashSet::new(),
        };
        self.open_manual(outputs, origin_focus);
    }

    /// Replace the visible outputs of an already-open manual panel (follow-active).
    pub fn set_manual_output(&mut self, output: String) {
        if let PanelSession::Manual {
            outputs,
            follow_candidate,
            ..
        } = &mut self.session
        {
            outputs.clear();
            outputs.insert(output);
            *follow_candidate = None;
        }
    }

    pub fn origin_focus(&self) -> Option<u64> {
        match &self.session {
            PanelSession::Manual { origin_focus, .. } => *origin_focus,
            _ => None,
        }
    }

    pub fn follow_candidate(&self) -> Option<&(String, Instant)> {
        match &self.session {
            PanelSession::Manual {
                follow_candidate, ..
            } => follow_candidate.as_ref(),
            _ => None,
        }
    }

    pub fn set_follow_candidate(&mut self, candidate: Option<(String, Instant)>) {
        if let PanelSession::Manual {
            follow_candidate, ..
        } = &mut self.session
        {
            *follow_candidate = candidate;
        }
    }

    pub fn take_follow_candidate(&mut self) -> Option<(String, Instant)> {
        match &mut self.session {
            PanelSession::Manual {
                follow_candidate, ..
            } => follow_candidate.take(),
            _ => None,
        }
    }

    pub fn is_pressed(&self) -> bool {
        self.press.is_some()
    }

    pub fn press(&self) -> Option<&PressState> {
        self.press.as_ref()
    }

    pub fn press_mut(&mut self) -> Option<&mut PressState> {
        self.press.as_mut()
    }

    pub fn begin_press(&mut self, press: PressState) {
        self.press = Some(press);
    }

    pub fn take_press(&mut self) -> Option<PressState> {
        self.press.take()
    }

    /// End the session. Everything that only means something while the panel
    /// is up goes at once -- including the tracked press, so a drag the user
    /// cancelled cannot be completed by the release that follows.
    pub fn close(&mut self) {
        self.session = PanelSession::Hidden;
        self.press = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn drag_press() -> PressState {
        PressState {
            start_x: 0.0,
            start_y: 0.0,
            current_x: 400.0,
            current_y: 400.0,
            target: PressTarget::Window {
                window_id: 7,
                app_id: "firefox".to_string(),
                drag: WindowDrag::Dragging { preview: None },
            },
        }
    }

    #[test]
    fn peek_pointer_transitions_cleanly_from_grace_to_live_and_clears_on_close() {
        let now = Instant::now();
        let mut panel = PanelState::default();
        panel.open_peek(
            HashSet::from(["DP-1".to_string()]),
            Some(now + Duration::from_millis(50)),
        );
        panel.arm_peek_pointer(now + Duration::from_millis(20));
        assert!(panel.peek_pointer_at().is_some());
        assert!(!panel.peek_pointer_live());

        panel.take_peek_pointer();
        assert_eq!(panel.peek_pointer_at(), None);
        assert!(panel.peek_pointer_live());

        panel.close();
        assert_eq!(panel.mode(), PopupMode::Hidden);
        assert!(!panel.is_open());
        assert_eq!(panel.peek_deadline(), None);
        assert_eq!(panel.peek_pointer_at(), None);
        assert!(!panel.peek_pointer_live());
    }

    #[test]
    fn arming_peek_drops_deadline_and_disarming_restores_one() {
        let now = Instant::now();
        let mut panel = PanelState::default();
        panel.open_peek(
            HashSet::from(["DP-1".to_string()]),
            Some(now + Duration::from_millis(500)),
        );
        panel.arm_peek();
        assert_eq!(panel.mode(), PopupMode::PeekArmed);
        assert_eq!(panel.peek_deadline(), None);

        let leave = now + Duration::from_millis(120);
        panel.disarm_peek(leave);
        assert_eq!(panel.mode(), PopupMode::Peek);
        assert_eq!(panel.peek_deadline(), Some(leave));
    }

    /// Escape during a drag used to leave `press` behind, so the release that
    /// followed dispatched the drop the user had just cancelled. Closing the
    /// panel must consume the press.
    #[test]
    fn closing_the_panel_cancels_a_drag_in_progress() {
        let mut panel = PanelState::default();
        panel.open_manual(HashSet::from(["DP-1".to_string()]), Some(3));
        panel.begin_press(drag_press());
        assert!(panel.is_pressed());

        panel.close();

        assert!(
            panel.take_press().is_none(),
            "a cancelled drag must not survive to be dropped on release"
        );
        assert_eq!(panel.origin_focus(), None);
    }

    #[test]
    fn promote_drops_peek_timers_and_close_clears_every_session_field() {
        let now = Instant::now();
        let mut panel = PanelState::default();
        panel.open_peek(
            HashSet::from(["DP-1".to_string()]),
            Some(now + Duration::from_millis(500)),
        );
        panel.arm_peek_pointer(now);
        panel.take_peek_pointer();
        panel.promote_in_place(Some(1));
        assert_eq!(panel.mode(), PopupMode::Manual);
        assert_eq!(panel.peek_deadline(), None);
        assert!(!panel.peek_pointer_live());
        panel.set_follow_candidate(Some(("DP-2".to_string(), now)));
        panel.begin_press(drag_press());

        panel.close();

        assert_eq!(panel.mode(), PopupMode::Hidden);
        assert!(!panel.is_open());
        assert!(panel.outputs().is_empty());
        assert_eq!(panel.origin_focus(), None);
        assert!(panel.follow_candidate().is_none());
        assert!(!panel.is_pressed());
        assert!(!panel.peek_pointer_live());
        assert_eq!(panel.peek_deadline(), None);
    }
}
