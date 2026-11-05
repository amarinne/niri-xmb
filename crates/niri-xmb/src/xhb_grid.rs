//! Cross-grid geometry used by the config studio modset editor.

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
