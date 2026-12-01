//! Controller hotspots, template maps and control-name helpers.

use crate::live::GamepadLiveView;
use crate::model::{binding_path, get_path};
use eframe::egui;
use egui::Color32;
use serde_json::Value;
use std::sync::LazyLock;

const XBOX_IMAGE: &[u8] = include_bytes!("../../../../assets/controller-render.png");

const DS4_IMAGE: &[u8] = include_bytes!("../../../../assets/dualshock4-render.png");

const XBOX_ASPECT: f32 = 403.0 / 441.0;

const DS4_ASPECT: f32 = 403.0 / 441.0;

// The Switch shares the Xbox artwork and layout: `artwork.rs` repaints only the
// printed face and centre buttons. No separate image is shipped.
const SWITCH_IMAGE: &[u8] = &[];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HotspotShape {
    Circle,
    Rect { corner_radius: f32 },
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
}

#[derive(Clone, Copy)]
pub(crate) struct Hotspot {
    pub(crate) control: &'static str,
    pub(crate) code: Option<&'static str>,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) shape: HotspotShape,
    pub(crate) label: bool,
}

impl Hotspot {
    pub(crate) fn is_pressed(&self, live: &GamepadLiveView) -> bool {
        match self.control {
            "LT" | "L2" | "ZL" => live.trigger("ABS_Z", "BTN_TL2") > 0.05,
            "RT" | "R2" | "ZR" => live.trigger("ABS_RZ", "BTN_TR2") > 0.05,
            "L STICK" | "L3" => live.button("BTN_THUMBL"),
            "R STICK" | "R3" => live.button("BTN_THUMBR"),
            "D-pad up" | "D-pad Up" => live.dpad("up"),
            "D-pad down" | "D-pad Down" => live.dpad("down"),
            "D-pad left" | "D-pad Left" => live.dpad("left"),
            "D-pad right" | "D-pad Right" => live.dpad("right"),
            _ => self.code.is_some_and(|code| live.button(code)),
        }
    }
}

const XBOX_HOTSPOTS: &[Hotspot] = &[
    Hotspot {
        control: "LT",
        code: Some("BTN_TL2"),
        x: 0.3141,
        y: 0.0583,
        w: 0.0680,
        h: 0.0998,
        shape: HotspotShape::Rect { corner_radius: 6.0 },
        label: false,
    },
    Hotspot {
        control: "RT",
        code: Some("BTN_TR2"),
        x: 0.6882,
        y: 0.0583,
        w: 0.0680,
        h: 0.0998,
        shape: HotspotShape::Rect { corner_radius: 6.0 },
        label: false,
    },
    Hotspot {
        control: "LB",
        code: Some("BTN_TL"),
        x: 0.2993,
        y: 0.1712,
        w: 0.0975,
        h: 0.0385,
        shape: HotspotShape::Rect { corner_radius: 7.0 },
        label: false,
    },
    Hotspot {
        control: "RB",
        code: Some("BTN_TR"),
        x: 0.7029,
        y: 0.1712,
        w: 0.0975,
        h: 0.0385,
        shape: HotspotShape::Rect { corner_radius: 7.0 },
        label: false,
    },
    Hotspot {
        control: "L STICK",
        code: Some("BTN_THUMBL"),
        x: 0.2562,
        y: 0.3970,
        w: 0.1315,
        h: 0.1315,
        shape: HotspotShape::Circle,
        label: true,
    },
    Hotspot {
        control: "R STICK",
        code: Some("BTN_THUMBR"),
        x: 0.6304,
        y: 0.5906,
        w: 0.1315,
        h: 0.1315,
        shape: HotspotShape::Circle,
        label: true,
    },
    Hotspot {
        control: "D-pad up",
        code: Some("BTN_DPAD_UP"),
        x: 0.3764,
        y: 0.5459,
        w: 0.0635,
        h: 0.0499,
        shape: HotspotShape::DpadUp,
        label: false,
    },
    Hotspot {
        control: "D-pad down",
        code: Some("BTN_DPAD_DOWN"),
        x: 0.3764,
        y: 0.6352,
        w: 0.0635,
        h: 0.0499,
        shape: HotspotShape::DpadDown,
        label: false,
    },
    Hotspot {
        control: "D-pad left",
        code: Some("BTN_DPAD_LEFT"),
        x: 0.3356,
        y: 0.5906,
        w: 0.0499,
        h: 0.0635,
        shape: HotspotShape::DpadLeft,
        label: false,
    },
    Hotspot {
        control: "D-pad right",
        code: Some("BTN_DPAD_RIGHT"),
        x: 0.4172,
        y: 0.5906,
        w: 0.0499,
        h: 0.0635,
        shape: HotspotShape::DpadRight,
        label: false,
    },
    Hotspot {
        control: "Y",
        code: Some("BTN_NORTH"),
        x: 0.7460,
        y: 0.3424,
        w: 0.0590,
        h: 0.0590,
        shape: HotspotShape::Circle,
        label: false,
    },
    Hotspot {
        control: "X",
        code: Some("BTN_WEST"),
        x: 0.6961,
        y: 0.3970,
        w: 0.0590,
        h: 0.0590,
        shape: HotspotShape::Circle,
        label: false,
    },
    Hotspot {
        control: "B",
        code: Some("BTN_EAST"),
        x: 0.7959,
        y: 0.3970,
        w: 0.0590,
        h: 0.0590,
        shape: HotspotShape::Circle,
        label: false,
    },
    Hotspot {
        control: "A",
        code: Some("BTN_SOUTH"),
        x: 0.7460,
        y: 0.4516,
        w: 0.0590,
        h: 0.0590,
        shape: HotspotShape::Circle,
        label: false,
    },
    Hotspot {
        control: "SELECT",
        code: Some("BTN_SELECT"),
        x: 0.4195,
        y: 0.4020,
        w: 0.0454,
        h: 0.0454,
        shape: HotspotShape::Circle,
        label: false,
    },
    Hotspot {
        control: "START",
        code: Some("BTN_START"),
        x: 0.5873,
        y: 0.4020,
        w: 0.0454,
        h: 0.0454,
        shape: HotspotShape::Circle,
        label: false,
    },
    Hotspot {
        control: "GUIDE",
        code: Some("BTN_MODE"),
        x: 0.5000,
        y: 0.4020,
        w: 0.0726,
        h: 0.0726,
        shape: HotspotShape::Circle,
        label: false,
    },
];

/// Switch control names for the shared Xbox hit boxes. Linux evdev reports the
/// same codes at the same physical positions; only the printed face differs
/// (X/Y mirrored, L/R shoulders, ZL/ZR triggers, minus/plus and HOME).
fn switch_control(control: &'static str) -> &'static str {
    match control {
        "LT" => "ZL",
        "RT" => "ZR",
        "LB" => "L",
        "RB" => "R",
        "Y" => "X",
        "X" => "Y",
        "B" => "A",
        "A" => "B",
        "SELECT" => "−",
        "START" => "+",
        "GUIDE" => "HOME",
        other => other,
    }
}

/// The Switch shares the Xbox artwork, so it reuses every Xbox hit box and
/// only renames the controls. It adds one capture button below Home.
static SWITCH_HOTSPOTS: LazyLock<Vec<Hotspot>> = LazyLock::new(|| {
    let mut hotspots: Vec<Hotspot> = XBOX_HOTSPOTS
        .iter()
        .map(|hotspot| Hotspot {
            control: switch_control(hotspot.control),
            ..*hotspot
        })
        .collect();
    hotspots.push(Hotspot {
        control: "CAPTURE",
        code: None,
        x: 0.5000,
        y: 0.4880,
        w: 0.0420,
        h: 0.0420,
        shape: HotspotShape::Circle,
        label: false,
    });
    hotspots
});

const DS4_HOTSPOTS: &[Hotspot] = &[
    Hotspot {
        control: "Touchpad",
        code: None,
        x: 0.5000,
        y: 0.3127,
        w: 0.2426,
        h: 0.1315,
        shape: HotspotShape::Rect { corner_radius: 6.0 },
        label: false,
    },
    Hotspot {
        control: "L2",
        code: Some("BTN_TL2"),
        x: 0.3141,
        y: 0.0583,
        w: 0.0680,
        h: 0.0998,
        shape: HotspotShape::Rect { corner_radius: 6.0 },
        label: false,
    },
    Hotspot {
        control: "R2",
        code: Some("BTN_TR2"),
        x: 0.6882,
        y: 0.0583,
        w: 0.0680,
        h: 0.0998,
        shape: HotspotShape::Rect { corner_radius: 6.0 },
        label: false,
    },
    Hotspot {
        control: "L1",
        code: Some("BTN_TL"),
        x: 0.2993,
        y: 0.1712,
        w: 0.0975,
        h: 0.0385,
        shape: HotspotShape::Rect { corner_radius: 7.0 },
        label: false,
    },
    Hotspot {
        control: "R1",
        code: Some("BTN_TR"),
        x: 0.7029,
        y: 0.1712,
        w: 0.0975,
        h: 0.0385,
        shape: HotspotShape::Rect { corner_radius: 7.0 },
        label: false,
    },
    Hotspot {
        control: "Triangle",
        code: Some("BTN_NORTH"),
        x: 0.7460,
        y: 0.3424,
        w: 0.0590,
        h: 0.0590,
        shape: HotspotShape::Circle,
        label: false,
    },
    Hotspot {
        control: "Circle",
        code: Some("BTN_EAST"),
        x: 0.7959,
        y: 0.3970,
        w: 0.0590,
        h: 0.0590,
        shape: HotspotShape::Circle,
        label: false,
    },
    Hotspot {
        control: "Cross",
        code: Some("BTN_SOUTH"),
        x: 0.7460,
        y: 0.4516,
        w: 0.0590,
        h: 0.0590,
        shape: HotspotShape::Circle,
        label: false,
    },
    Hotspot {
        control: "Square",
        code: Some("BTN_WEST"),
        x: 0.6961,
        y: 0.3970,
        w: 0.0590,
        h: 0.0590,
        shape: HotspotShape::Circle,
        label: false,
    },
    Hotspot {
        control: "D-pad up",
        code: Some("BTN_DPAD_UP"),
        x: 0.2562,
        y: 0.3524,
        w: 0.0635,
        h: 0.0499,
        shape: HotspotShape::DpadUp,
        label: false,
    },
    Hotspot {
        control: "D-pad down",
        code: Some("BTN_DPAD_DOWN"),
        x: 0.2562,
        y: 0.4417,
        w: 0.0635,
        h: 0.0499,
        shape: HotspotShape::DpadDown,
        label: false,
    },
    Hotspot {
        control: "D-pad left",
        code: Some("BTN_DPAD_LEFT"),
        x: 0.2154,
        y: 0.3970,
        w: 0.0499,
        h: 0.0635,
        shape: HotspotShape::DpadLeft,
        label: false,
    },
    Hotspot {
        control: "D-pad right",
        code: Some("BTN_DPAD_RIGHT"),
        x: 0.2971,
        y: 0.3970,
        w: 0.0499,
        h: 0.0635,
        shape: HotspotShape::DpadRight,
        label: false,
    },
    Hotspot {
        control: "L3",
        code: Some("BTN_THUMBL"),
        x: 0.3764,
        y: 0.5906,
        w: 0.1315,
        h: 0.1315,
        shape: HotspotShape::Circle,
        label: true,
    },
    Hotspot {
        control: "R3",
        code: Some("BTN_THUMBR"),
        x: 0.6304,
        y: 0.5906,
        w: 0.1315,
        h: 0.1315,
        shape: HotspotShape::Circle,
        label: true,
    },
    Hotspot {
        control: "Share",
        code: Some("BTN_SELECT"),
        x: 0.3560,
        y: 0.2903,
        w: 0.0317,
        h: 0.0544,
        shape: HotspotShape::Rect { corner_radius: 4.0 },
        label: false,
    },
    Hotspot {
        control: "Options",
        code: Some("BTN_START"),
        x: 0.6440,
        y: 0.2903,
        w: 0.0317,
        h: 0.0544,
        shape: HotspotShape::Rect { corner_radius: 4.0 },
        label: false,
    },
    Hotspot {
        control: "PS",
        code: Some("BTN_MODE"),
        x: 0.5000,
        y: 0.5906,
        w: 0.0635,
        h: 0.0635,
        shape: HotspotShape::Circle,
        label: false,
    },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Template {
    Xbox,
    Ds4,
    Switch,
}

/// Layout switch options as (`gamepad.button_glyphs` value, label).
pub(crate) const HINT_OPTIONS: [(&str, &str); 4] = [
    ("auto", "Auto"),
    ("xbox", "Xbox"),
    ("playstation", "PlayStation"),
    ("nintendo", "Nintendo"),
];

/// Requested glyph family from the edited model. Missing or unknown reads
/// as auto; daemon validation still rejects an unknown stored value.
pub(crate) fn requested_hints(model: &Value) -> &'static str {
    match get_path(model, "gamepad.button_glyphs").and_then(Value::as_str) {
        Some("xbox") => "xbox",
        Some("playstation") => "playstation",
        Some("nintendo") => "nintendo",
        _ => "auto",
    }
}

/// Drawing template for a requested family: an explicit choice wins over
/// whatever pad is connected, auto follows the daemon's `hints_resolved`,
/// Xbox when the daemon resolved nothing.
pub(crate) fn template_for_hints(requested: &str, resolved: Option<&str>) -> Template {
    match requested {
        "xbox" => Template::Xbox,
        "playstation" => Template::Ds4,
        "nintendo" => Template::Switch,
        _ => match resolved {
            Some("playstation") => Template::Ds4,
            Some("nintendo") => Template::Switch,
            _ => Template::Xbox,
        },
    }
}

impl Template {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Xbox => "Xbox",
            Self::Ds4 => "DS4",
            Self::Switch => "Switch",
        }
    }

    pub(crate) fn image(self) -> &'static [u8] {
        match self {
            Self::Xbox => XBOX_IMAGE,
            Self::Ds4 => DS4_IMAGE,
            Self::Switch => SWITCH_IMAGE,
        }
    }

    pub(crate) fn texture_name(self) -> &'static str {
        match self {
            Self::Xbox => "controller-xbox",
            Self::Ds4 => "controller-ds4",
            Self::Switch => "controller-switch",
        }
    }

    pub(super) fn aspect(self) -> f32 {
        match self {
            Self::Xbox => XBOX_ASPECT,
            Self::Ds4 => DS4_ASPECT,
            Self::Switch => XBOX_ASPECT,
        }
    }

    pub(crate) fn hotspots(self) -> &'static [Hotspot] {
        match self {
            Self::Xbox => XBOX_HOTSPOTS,
            Self::Ds4 => DS4_HOTSPOTS,
            Self::Switch => SWITCH_HOTSPOTS.as_slice(),
        }
    }

    pub(super) fn backdrop(self) -> Option<Color32> {
        None
    }

    pub(crate) fn default_control(self) -> &'static str {
        match self {
            Self::Xbox => "A",
            Self::Ds4 => "Cross",
            Self::Switch => "B",
        }
    }

    pub(super) fn counterpart(self, control: &str) -> Option<&'static str> {
        match (self, control) {
            (Self::Xbox, "L2") => Some("LT"),
            (Self::Xbox, "L1") => Some("LB"),
            (Self::Xbox, "R2") => Some("RT"),
            (Self::Xbox, "R1") => Some("RB"),
            (Self::Xbox, "Triangle") => Some("Y"),
            (Self::Xbox, "Circle") => Some("B"),
            (Self::Xbox, "Cross") => Some("A"),
            (Self::Xbox, "Square") => Some("X"),
            (Self::Xbox, "Share") => Some("SELECT"),
            (Self::Xbox, "Options") => Some("START"),
            (Self::Xbox, "PS") => Some("GUIDE"),
            (Self::Xbox, "L3") => Some("L STICK"),
            (Self::Xbox, "R3") => Some("R STICK"),
            (Self::Ds4, "LT" | "ZL") => Some("L2"),
            (Self::Ds4, "LB" | "L") => Some("L1"),
            (Self::Ds4, "RT" | "ZR") => Some("R2"),
            (Self::Ds4, "RB" | "R") => Some("R1"),
            (Self::Ds4, "Y") => Some("Triangle"),
            (Self::Ds4, "B") => Some("Circle"),
            (Self::Ds4, "A") => Some("Cross"),
            (Self::Ds4, "X") => Some("Square"),
            (Self::Ds4, "SELECT") => Some("Share"),
            (Self::Ds4, "START") => Some("Options"),
            (Self::Ds4, "GUIDE") => Some("PS"),
            (Self::Ds4, "L STICK") => Some("L3"),
            (Self::Ds4, "R STICK") => Some("R3"),
            (Self::Xbox, "ZL") => Some("LT"),
            (Self::Xbox, "ZR") => Some("RT"),
            (Self::Xbox, "L") => Some("LB"),
            (Self::Xbox, "R") => Some("RB"),
            (Self::Xbox, "−") => Some("SELECT"),
            (Self::Xbox, "+") => Some("START"),
            (Self::Xbox, "HOME") => Some("GUIDE"),
            (Self::Switch, "LT" | "L2") => Some("ZL"),
            (Self::Switch, "RT" | "R2") => Some("ZR"),
            (Self::Switch, "LB" | "L1") => Some("L"),
            (Self::Switch, "RB" | "R1") => Some("R"),
            (Self::Switch, "SELECT") => Some("−"),
            (Self::Switch, "START") => Some("+"),
            (Self::Switch, "GUIDE") => Some("HOME"),
            (Self::Switch, "L3") => Some("L STICK"),
            (Self::Switch, "R3") => Some("R STICK"),
            (Self::Switch, "L STICK") => Some("L STICK"),
            (Self::Switch, "R STICK") => Some("R STICK"),
            (Self::Switch, "Cross") => Some("B"),
            (Self::Switch, "Circle") => Some("A"),
            (Self::Switch, "Square") => Some("Y"),
            (Self::Switch, "Triangle") => Some("X"),
            (_, "D-PAD") => Some("D-pad up"),
            (_, "D-pad up" | "D-pad Up") => Some("D-pad up"),
            (_, "D-pad down" | "D-pad Down") => Some("D-pad down"),
            (_, "D-pad left" | "D-pad Left") => Some("D-pad left"),
            (_, "D-pad right" | "D-pad Right") => Some("D-pad right"),
            _ => None,
        }
    }
}

/// Map the source selector may edit for a studio context. XMB edits popup
/// actions only, so a Navi source change must never fall back to the Navi
/// base map there.
pub(super) fn navi_map_for_context(context: &str) -> Option<String> {
    (context != "xmb").then(|| binding_path(context))
}

pub(super) fn is_left_stick(control: &str) -> bool {
    matches!(control, "L STICK" | "L3")
}

pub(super) fn is_right_stick(control: &str) -> bool {
    matches!(control, "R STICK" | "R3")
}

pub(super) fn stick_control_for_template(template: Template, stick: &str) -> &'static str {
    match (stick, template) {
        ("left", Template::Ds4) => "L3",
        ("left", Template::Xbox) => "L STICK",
        ("left", Template::Switch) => "L STICK",
        ("right", Template::Ds4) => "R3",
        ("right", Template::Xbox) => "R STICK",
        ("right", Template::Switch) => "R STICK",
        _ => "L STICK",
    }
}

#[cfg(test)]
pub(super) fn control_name_for_code_and_template(template: Template, code: &str) -> &'static str {
    if let Some(control) = template
        .hotspots()
        .iter()
        .find(|h| h.code == Some(code))
        .map(|h| h.control)
    {
        return control;
    }
    match code {
        "BTN_TRIGGER_HAPPY1" => "Paddle 1",
        "BTN_TRIGGER_HAPPY2" => "Paddle 2",
        "BTN_TRIGGER_HAPPY3" => "Paddle 3",
        "BTN_TRIGGER_HAPPY4" => "Paddle 4",
        "BTN_DPAD_UP" => "D-pad up",
        "BTN_DPAD_DOWN" => "D-pad down",
        "BTN_DPAD_LEFT" => "D-pad left",
        "BTN_DPAD_RIGHT" => "D-pad right",
        "BTN_SOUTH" => {
            if template == Template::Ds4 {
                "Cross"
            } else {
                "A"
            }
        }
        "BTN_EAST" => {
            if template == Template::Ds4 {
                "Circle"
            } else {
                "B"
            }
        }
        "BTN_WEST" => {
            if template == Template::Ds4 {
                "Square"
            } else {
                "X"
            }
        }
        "BTN_NORTH" => {
            if template == Template::Ds4 {
                "Triangle"
            } else {
                "Y"
            }
        }
        "BTN_TL" => {
            if template == Template::Ds4 {
                "L1"
            } else {
                "LB"
            }
        }
        "BTN_TR" => {
            if template == Template::Ds4 {
                "R1"
            } else {
                "RB"
            }
        }
        "BTN_TL2" => {
            if template == Template::Ds4 {
                "L2"
            } else {
                "LT"
            }
        }
        "BTN_TR2" => {
            if template == Template::Ds4 {
                "R2"
            } else {
                "RT"
            }
        }
        "BTN_THUMBL" => {
            if template == Template::Ds4 {
                "L3"
            } else {
                "L STICK"
            }
        }
        "BTN_THUMBR" => {
            if template == Template::Ds4 {
                "R3"
            } else {
                "R STICK"
            }
        }
        _ => "Button",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::pods::SourceChoice;
    use crate::model::{Consumer, ConsumerSource};
    use std::fs;
    use std::path::PathBuf;
    #[test]
    fn ds4_hotspots_map_linux_button_codes() {
        let hotspots = Template::Ds4.hotspots();
        for (control, code) in [
            ("Cross", "BTN_SOUTH"),
            ("Circle", "BTN_EAST"),
            ("Square", "BTN_WEST"),
            ("Triangle", "BTN_NORTH"),
            ("L1", "BTN_TL"),
            ("R1", "BTN_TR"),
            ("L2", "BTN_TL2"),
            ("R2", "BTN_TR2"),
            ("Share", "BTN_SELECT"),
            ("Options", "BTN_START"),
            ("PS", "BTN_MODE"),
            ("L3", "BTN_THUMBL"),
            ("R3", "BTN_THUMBR"),
            ("D-pad up", "BTN_DPAD_UP"),
            ("D-pad down", "BTN_DPAD_DOWN"),
            ("D-pad left", "BTN_DPAD_LEFT"),
            ("D-pad right", "BTN_DPAD_RIGHT"),
        ] {
            let hotspot = hotspots
                .iter()
                .find(|hotspot| hotspot.control == control)
                .unwrap_or_else(|| panic!("missing {control}"));
            assert_eq!(hotspot.code, Some(code), "{control}");
        }
        assert!(
            hotspots
                .iter()
                .any(|hotspot| hotspot.control == "Touchpad" && hotspot.code.is_none())
        );
    }

    #[test]
    fn xbox_hotspots_map_linux_button_codes_and_separate_dpad() {
        let hotspots = Template::Xbox.hotspots();
        for (control, code) in [
            ("A", "BTN_SOUTH"),
            ("B", "BTN_EAST"),
            ("X", "BTN_WEST"),
            ("Y", "BTN_NORTH"),
            ("LB", "BTN_TL"),
            ("RB", "BTN_TR"),
            ("SELECT", "BTN_SELECT"),
            ("START", "BTN_START"),
            ("GUIDE", "BTN_MODE"),
            ("D-pad up", "BTN_DPAD_UP"),
            ("D-pad down", "BTN_DPAD_DOWN"),
            ("D-pad left", "BTN_DPAD_LEFT"),
            ("D-pad right", "BTN_DPAD_RIGHT"),
        ] {
            let hotspot = hotspots
                .iter()
                .find(|hotspot| hotspot.control == control)
                .unwrap_or_else(|| panic!("missing {control}"));
            assert_eq!(hotspot.code, Some(code), "{control}");
        }
    }

    #[test]
    fn every_template_stick_click_hotspot_carries_linux_button_code() {
        for template in [Template::Xbox, Template::Ds4, Template::Switch] {
            let left = template
                .hotspots()
                .iter()
                .find(|hotspot| matches!(hotspot.control, "L STICK" | "L3"))
                .unwrap_or_else(|| panic!("missing left stick in {}", template.label()));
            let right = template
                .hotspots()
                .iter()
                .find(|hotspot| matches!(hotspot.control, "R STICK" | "R3"))
                .unwrap_or_else(|| panic!("missing right stick in {}", template.label()));
            assert_eq!(
                left.code,
                Some("BTN_THUMBL"),
                "{} left stick",
                template.label()
            );
            assert_eq!(
                right.code,
                Some("BTN_THUMBR"),
                "{} right stick",
                template.label()
            );
        }
    }

    #[test]
    fn template_switch_maps_equivalent_controls() {
        assert_eq!(Template::Xbox.default_control(), "A");
        assert_eq!(Template::Ds4.default_control(), "Cross");
        assert_eq!(Template::Switch.default_control(), "B");
        assert_eq!(Template::Xbox.counterpart("L2"), Some("LT"));
        assert_eq!(Template::Xbox.counterpart("L3"), Some("L STICK"));
        assert_eq!(Template::Ds4.counterpart("A"), Some("Cross"));
        assert_eq!(Template::Ds4.counterpart("L STICK"), Some("L3"));
        assert_eq!(Template::Switch.counterpart("LT"), Some("ZL"));
        assert_eq!(Template::Switch.counterpart("Triangle"), Some("X"));
        assert_eq!(Template::Ds4.counterpart("D-pad up"), Some("D-pad up"));
        assert_eq!(Template::Xbox.counterpart("D-pad down"), Some("D-pad down"));
        assert_eq!(Template::Ds4.counterpart("D-pad left"), Some("D-pad left"));
        assert_eq!(
            Template::Xbox.counterpart("D-pad right"),
            Some("D-pad right")
        );
    }

    #[test]
    fn switch_hotspots_reuse_the_xbox_geometry() {
        let xbox = Template::Xbox.hotspots();
        let switch = Template::Switch.hotspots();
        assert_eq!(switch.len(), xbox.len() + 1, "capture button");
        for (xbox, switch) in xbox.iter().zip(switch) {
            assert_eq!(switch.control, switch_control(xbox.control));
            assert_eq!(switch.code, xbox.code, "{}", xbox.control);
            assert_eq!(
                (switch.x, switch.y, switch.w, switch.h),
                (xbox.x, xbox.y, xbox.w, xbox.h),
                "{}",
                xbox.control
            );
            assert_eq!(switch.shape, xbox.shape, "{}", xbox.control);
            assert_eq!(switch.label, xbox.label, "{}", xbox.control);
        }
        let capture = switch.last().expect("capture");
        assert_eq!(capture.control, "CAPTURE");
        assert_eq!(capture.code, None);
        assert_eq!((capture.x, capture.y), (0.5000, 0.4880));
    }

    #[test]
    fn vector_assets_and_dpad_hotspot_coverage() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let xbox_svg = fs::read_to_string(manifest_dir.join("../../assets/controller-xbox.svg"))
            .expect("controller-xbox.svg missing");
        let ds4_svg = fs::read_to_string(manifest_dir.join("../../assets/controller-ds4.svg"))
            .expect("controller-ds4.svg missing");

        for id in ["dpad-up", "dpad-down", "dpad-left", "dpad-right"] {
            assert!(xbox_svg.contains(id), "xbox svg missing {id}");
            assert!(ds4_svg.contains(id), "ds4 svg missing {id}");
        }

        assert!(
            !xbox_svg.contains(">LS<"),
            "xbox svg should not have clashing LS text"
        );
        assert!(
            !xbox_svg.contains(">RS<"),
            "xbox svg should not have clashing RS text"
        );
        assert!(
            !ds4_svg.contains(">L3<"),
            "ds4 svg should not have clashing L3 text"
        );
        assert!(
            !ds4_svg.contains(">R3<"),
            "ds4 svg should not have clashing R3 text"
        );

        let xbox_hs = Template::Xbox.hotspots();
        let ds4_hs = Template::Ds4.hotspots();
        let switch_hs = Template::Switch.hotspots();
        assert!(xbox_hs.iter().any(|h| h.control == "L STICK" && h.label));
        assert!(xbox_hs.iter().any(|h| h.control == "R STICK" && h.label));
        assert!(ds4_hs.iter().any(|h| h.control == "L3" && h.label));
        assert!(ds4_hs.iter().any(|h| h.control == "R3" && h.label));
        assert!(switch_hs.iter().any(|h| h.control == "L STICK" && h.label));
        assert!(switch_hs.iter().any(|h| h.control == "R STICK" && h.label));

        for template in [Template::Xbox, Template::Ds4] {
            let hotspots = template.hotspots();
            let dpad_directions = ["D-pad up", "D-pad down", "D-pad left", "D-pad right"];
            for dir in dpad_directions {
                let hs = hotspots
                    .iter()
                    .find(|h| h.control == dir)
                    .unwrap_or_else(|| panic!("{:?} missing {}", template.label(), dir));
                assert!(
                    hs.code.is_some(),
                    "dpad hotspot {dir} must have a button code"
                );
                assert!(
                    hs.w > 0.02 && hs.h > 0.02,
                    "dpad hotspot {dir} must have non-zero size"
                );
            }
        }
    }

    #[test]
    fn ds4_artwork_has_no_visible_touchpad_text_but_keeps_hotspot() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let ds4_svg = fs::read_to_string(manifest_dir.join("../../assets/controller-ds4.svg"))
            .expect("controller-ds4.svg missing");

        // The touchpad rectangle element must remain present for layout and hotspot alignment
        assert!(
            ds4_svg.contains("id=\"Touchpad\""),
            "Touchpad rect must exist"
        );
        // But visible text must not be rendered in the controller artwork
        assert!(
            !ds4_svg.contains(">TOUCHPAD<") && !ds4_svg.contains(">Touchpad<"),
            "DS4 artwork must not display visible Touchpad text"
        );

        // Hotspot selection and behavior remains intact
        let ds4_hotspots = Template::Ds4.hotspots();
        let touchpad_hs = ds4_hotspots
            .iter()
            .find(|h| h.control == "Touchpad")
            .expect("Touchpad hotspot must exist in DS4 template");
        assert_eq!(touchpad_hs.code, None);
        assert!(!touchpad_hs.label);
    }

    #[test]
    fn pointer_and_scroll_navigation_pods_and_stick_controls() {
        // Stick detection on Xbox
        assert!(is_left_stick("L STICK"));
        assert!(!is_right_stick("L STICK"));

        assert!(!is_left_stick("R STICK"));
        assert!(is_right_stick("R STICK"));

        // Stick detection on DS4
        assert!(is_left_stick("L3"));
        assert!(!is_right_stick("L3"));

        assert!(!is_left_stick("R3"));
        assert!(is_right_stick("R3"));

        // Stick template mapping
        assert_eq!(stick_control_for_template(Template::Ds4, "left"), "L3");
        assert_eq!(stick_control_for_template(Template::Ds4, "right"), "R3");
        assert_eq!(
            stick_control_for_template(Template::Xbox, "left"),
            "L STICK"
        );
        assert_eq!(
            stick_control_for_template(Template::Xbox, "right"),
            "R STICK"
        );

        // Control source labels
        assert_eq!(ConsumerSource::Auto.label(), "Stick");
        assert_eq!(ConsumerSource::Stick.label(), "Stick");
        assert_eq!(ConsumerSource::Dpad.label(), "D-pad");
        assert_eq!(Consumer::Pointer.label(), "Pointer");
        assert_eq!(Consumer::Scroll.label(), "Scroll");
        assert_eq!(SourceChoice::Stick("left").label(), "Left Stick");
        assert_eq!(SourceChoice::Dpad.label(), "D-pad");

        // Control name for code
        assert_eq!(
            control_name_for_code_and_template(Template::Xbox, "BTN_SOUTH"),
            "A"
        );
        assert_eq!(
            control_name_for_code_and_template(Template::Xbox, "BTN_DPAD_UP"),
            "D-pad up"
        );
        assert_eq!(
            control_name_for_code_and_template(Template::Xbox, "BTN_TRIGGER_HAPPY1"),
            "Paddle 1"
        );
        assert_eq!(
            control_name_for_code_and_template(Template::Ds4, "BTN_SOUTH"),
            "Cross"
        );
        assert_eq!(
            control_name_for_code_and_template(Template::Ds4, "BTN_TL"),
            "L1"
        );
    }

    #[test]
    fn requested_hints_defaults_to_auto() {
        use serde_json::json;
        assert_eq!(requested_hints(&json!({})), "auto");
        assert_eq!(requested_hints(&json!({"gamepad": {}})), "auto");
        for value in ["auto", "xbox", "playstation", "nintendo"] {
            assert_eq!(
                requested_hints(&json!({"gamepad": {"button_glyphs": value}})),
                value
            );
        }
        // A hand-edited unknown value reads as auto; daemon validation
        // still rejects it at save.
        assert_eq!(
            requested_hints(&json!({"gamepad": {"button_glyphs": "ps"}})),
            "auto"
        );
    }

    #[test]
    fn explicit_hints_win_and_auto_follows_the_live_pad() {
        // Explicit choices ignore whatever pad is connected.
        for resolved in [None, Some("xbox"), Some("playstation"), Some("nintendo")] {
            assert_eq!(template_for_hints("xbox", resolved), Template::Xbox);
            assert_eq!(template_for_hints("playstation", resolved), Template::Ds4);
            assert_eq!(template_for_hints("nintendo", resolved), Template::Switch);
        }
        // Auto follows the daemon's resolved family, Xbox when unknown.
        assert_eq!(template_for_hints("auto", None), Template::Xbox);
        assert_eq!(template_for_hints("auto", Some("xbox")), Template::Xbox);
        assert_eq!(
            template_for_hints("auto", Some("playstation")),
            Template::Ds4
        );
        assert_eq!(
            template_for_hints("auto", Some("nintendo")),
            Template::Switch
        );
        assert_eq!(template_for_hints("auto", Some("ps")), Template::Xbox);
    }
}
