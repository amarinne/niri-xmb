//! Controller map body, stage header, paddle strip and diagnostics.

use super::artwork::DpadVectorArtwork;
use super::hotspots::{Hotspot, HotspotShape, Template, requested_hints, template_for_hints};
use crate::bindings::BUTTONS;
use crate::live::{GamepadLiveView, LiveState, axes_list};
use crate::model::set_json_path;
use crate::widgets::{DragAction, DragButton};
use crate::{ACCENT, BORDER, FIELD_BG, StudioApp, TEXT, TEXT_DIM, TEXT_MUTED, metric_chip};
use eframe::egui;
use egui::{
    Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui,
    Vec2,
};

/// What the drawing produced this frame: its box, the selected hotspot, and
/// the hotspot the user just clicked.
pub(crate) struct MapBody {
    pub(crate) rect: Rect,
    pub(crate) clicked: Option<&'static str>,
    /// `(button code, action)` when an action was dropped on a hotspot.
    pub(crate) dropped: Option<(String, String)>,
    /// Hotspot centres on the drawing as `(control, button code, centre)`,
    /// for the lines from the callout rows to the buttons they edit.
    pub(crate) anchors: Vec<(&'static str, Option<&'static str>, Pos2)>,
    /// Drawn hotspot bounds and shapes for shape-matched activator rings.
    pub(crate) anchor_rects: Vec<(&'static str, Option<&'static str>, Rect, HotspotShape)>,
}

/// The controller page is stacked when it is not wide enough for the fixed
/// side-by-side stage. In the wide layout the stage column takes at most
/// 580pt of the central area, while the stacked page loses only its margins,
/// so a card that fills nearly the whole central width is the stacked one.
/// Keep in sync with the breakpoint in `StudioApp::controller_section`.
pub(super) fn stacked_controller_page(ui: &Ui) -> bool {
    let central = ui.ctx().available_rect().width();
    stacked_from_widths(central, ui.available_width())
}

fn stacked_from_widths(central: f32, card: f32) -> bool {
    central > 0.0 && card > central - 300.0
}

/// A painted drop target cannot use `Response::hovered`: it is false while
/// another widget is dragged. Test the payload and the pointer position like
/// the callout and grid slots do. Only hotspots with a button code accept a
/// drop.
fn drop_highlight(ui: &Ui, rect: Rect, accepts: bool) -> bool {
    accepts
        && egui::DragAndDrop::payload::<DragAction>(ui.ctx()).is_some()
        && ui
            .ctx()
            .pointer_interact_pos()
            .is_some_and(|pos| rect.contains(pos))
}

fn diagnostics_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(10.0).strong().color(TEXT_MUTED));
    ui.add_space(4.0);
}

fn button_cell(ui: &mut Ui, label: &str, pressed: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(86.0, 36.0), Sense::hover());
    let fill = if pressed {
        crate::style::with_alpha(crate::style::ACCENT, 70)
    } else {
        FIELD_BG
    };
    ui.painter().rect_filled(rect, 5.0, fill);
    ui.painter().rect_stroke(
        rect,
        5.0,
        Stroke::new(1.0_f32, if pressed { ACCENT } else { BORDER }),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.min + Vec2::new(6.0, 4.0),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(8.5),
        if pressed { TEXT } else { TEXT_MUTED },
    );
    ui.painter().text(
        rect.min + Vec2::new(6.0, 18.0),
        Align2::LEFT_TOP,
        if pressed { "1.00" } else { "0.00" },
        FontId::monospace(10.0),
        if pressed {
            crate::style::WHITE
        } else {
            TEXT_DIM
        },
    );
}

fn stick_reticle(ui: &mut Ui, title: &str, x_label: &str, x: f32, y_label: &str, y: f32) {
    ui.vertical(|ui| {
        diagnostics_label(ui, title);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                for (label, value) in [(x_label, x), (y_label, y)] {
                    ui.label(RichText::new(label).monospace().size(8.5).color(TEXT_DIM));
                    ui.label(
                        RichText::new(format!("{value:.5}"))
                            .monospace()
                            .size(10.5)
                            .color(TEXT),
                    );
                    ui.add_space(4.0);
                }
            });
            ui.add_space(8.0);
            let size = 108.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
            let center = rect.center();
            let radius = size / 2.0 - 2.0;
            ui.painter()
                .circle_stroke(center, radius, Stroke::new(1.0_f32, BORDER));
            ui.painter().line_segment(
                [
                    Pos2::new(center.x - radius, center.y),
                    Pos2::new(center.x + radius, center.y),
                ],
                Stroke::new(1.0_f32, BORDER),
            );
            ui.painter().line_segment(
                [
                    Pos2::new(center.x, center.y - radius),
                    Pos2::new(center.x, center.y + radius),
                ],
                Stroke::new(1.0_f32, BORDER),
            );
            let dot = Pos2::new(
                center.x + x.clamp(-1.0, 1.0) * radius,
                center.y + y.clamp(-1.0, 1.0) * radius,
            );
            ui.painter().circle_filled(dot, 4.0, ACCENT);
            ui.painter()
                .circle_stroke(dot, 4.0, Stroke::new(1.0_f32, crate::style::WHITE));
        });
    });
}

impl StudioApp {
    pub(super) fn controller_paddles_strip(&mut self, ui: &mut Ui, live: &GamepadLiveView) {
        let hover_code = (self.controller_tab == super::ControllerTab::Bindings)
            .then(|| crate::bindings::hovered_code(ui.ctx()))
            .flatten();
        let btn_width = 68.0_f32;
        let btn_height = 22.0_f32;
        let spacing = 8.0_f32;
        let total_width = 4.0 * btn_width + 3.0 * spacing;
        let pad = ((ui.available_width() - total_width) * 0.5).max(0.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            if pad > 0.0 {
                ui.add_space(pad);
            }
            for (name, code) in [
                ("Paddle 1", "BTN_TRIGGER_HAPPY1"),
                ("Paddle 2", "BTN_TRIGGER_HAPPY2"),
                ("Paddle 3", "BTN_TRIGGER_HAPPY3"),
                ("Paddle 4", "BTN_TRIGGER_HAPPY4"),
            ] {
                let is_pressed = live.button(code);
                let is_selected = self.selected == name;
                let is_hovered = hover_code.as_deref() == Some(code);
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(btn_width, btn_height), Sense::click());
                let fill = if is_pressed {
                    crate::style::with_alpha(crate::style::ACCENT, 120)
                } else if is_selected {
                    crate::style::with_alpha(crate::style::ACCENT, 45)
                } else if resp.hovered() || is_hovered {
                    crate::style::with_alpha(crate::style::ACCENT, 20)
                } else {
                    FIELD_BG
                };
                let stroke = if is_pressed {
                    Stroke::new(1.8_f32, crate::style::WHITE)
                } else if is_selected {
                    Stroke::new(1.5_f32, ACCENT)
                } else if resp.hovered() || is_hovered {
                    Stroke::new(1.0_f32, crate::style::TEXT_BRIGHT)
                } else {
                    Stroke::new(1.0_f32, BORDER)
                };
                ui.painter().rect_filled(rect, 4.0, fill);
                ui.painter()
                    .rect_stroke(rect, 4.0, stroke, StrokeKind::Inside);
                let text_color = if is_pressed {
                    crate::style::WHITE
                } else if is_selected {
                    ACCENT
                } else {
                    TEXT_MUTED
                };
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    name,
                    FontId::proportional(9.5),
                    text_color,
                );
                if resp.clicked() {
                    self.select_control(name);
                }
            }
        });
    }

    pub(crate) fn controller_map_body(&mut self, ui: &mut Ui, live: &GamepadLiveView) -> MapBody {
        let template = self.template;
        let hover_code = (self.controller_tab == super::ControllerTab::Bindings)
            .then(|| crate::bindings::hovered_code(ui.ctx()))
            .flatten();
        let width = ui.available_width().min(560.0);
        let mut height = (width * 0.62).clamp(200.0, 340.0);
        if stacked_controller_page(ui) {
            // The stacked page shows the editable Analog cards below this
            // card; keep the drawing from filling the first screen.
            height = height.min(240.0);
        }
        let (box_rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        if let Some(backdrop) = template.backdrop() {
            ui.painter().rect_filled(box_rect, 10.0, backdrop);
            ui.painter().rect_stroke(
                box_rect,
                10.0,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
        }
        let image_size = if width * template.aspect() <= height {
            Vec2::new(width, width * template.aspect())
        } else {
            Vec2::new(height / template.aspect(), height)
        };
        let rect = Rect::from_center_size(box_rect.center(), image_size);
        let texture_id = match template {
            Template::Ds4 => self.ds4_texture.as_ref(),
            Template::Xbox | Template::Switch => self.xbox_texture.as_ref(),
        }
        .map(TextureHandle::id);
        if let Some(texture_id) = texture_id {
            ui.painter().image(
                texture_id,
                rect,
                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                crate::style::WHITE,
            );
        }
        if template == Template::Switch {
            DpadVectorArtwork::paint_switch_overlay(ui.painter(), rect, template.hotspots());
        }
        let mut clicked = None;
        let mut dropped = None;
        let mut anchors = Vec::new();
        let mut anchor_rects = Vec::new();
        for hotspot in template.hotspots() {
            let center = Pos2::new(
                rect.min.x + hotspot.x * rect.width(),
                rect.min.y + hotspot.y * rect.height(),
            );
            let hit = Rect::from_center_size(
                center,
                Vec2::new(hotspot.w * rect.width(), hotspot.h * rect.width()),
            );
            let is_trigger = matches!(hotspot.control, "LT" | "RT" | "L2" | "R2" | "ZL" | "ZR");
            let is_bumper = matches!(hotspot.control, "LB" | "RB" | "L1" | "R1" | "L" | "R");
            let draw_rect = if is_bumper {
                let min_h = 12.0_f32;
                let min_w = 24.0_f32;
                let lift = if hit.height() < min_h { -0.5 } else { 0.0 };
                Rect::from_center_size(
                    Pos2::new(center.x, center.y + lift),
                    Vec2::new(hit.width().max(min_w), hit.height().max(min_h)),
                )
                .expand(0.5)
            } else if is_trigger {
                hit.expand(0.5)
            } else {
                hit
            };
            anchors.push((hotspot.control, hotspot.code, draw_rect.center()));
            anchor_rects.push((hotspot.control, hotspot.code, draw_rect, hotspot.shape));
            let interact_rect = if hotspot.label {
                let well_radius = rect.height() * (37.5 / 403.0);
                hit.union(Rect::from_min_max(
                    Pos2::new(center.x - 30.0, center.y + well_radius),
                    Pos2::new(center.x + 30.0, center.y + well_radius + 20.0),
                ))
            } else {
                draw_rect
            };
            let selected = self.selected == hotspot.control;
            let response = ui.interact(
                interact_rect,
                ui.id().with(("hotspot", template.label(), hotspot.control)),
                Sense::click_and_drag(),
            );
            if let Some(code) = hotspot.code {
                response.dnd_set_drag_payload(DragButton(code.to_string()));
                if let Some(action) = response.dnd_release_payload::<DragAction>() {
                    dropped = Some((code.to_string(), action.0.clone()));
                }
            }
            let is_pressed = self.hotspot_pressed(hotspot, live);
            let hovered = response.hovered()
                || (hotspot.code.is_some() && hover_code.as_deref() == hotspot.code);
            let drop_hover = drop_highlight(ui, interact_rect, hotspot.code.is_some());
            let (shape_fill, shape_stroke) = if drop_hover {
                (
                    crate::style::with_alpha(crate::style::ACCENT, 60),
                    Stroke::new(2.0_f32, ACCENT),
                )
            } else {
                match (is_pressed, selected, hovered) {
                    (true, true, _) => (
                        crate::style::with_alpha(crate::style::ACCENT, 120),
                        Stroke::new(2.5_f32, crate::style::WHITE),
                    ),
                    (true, false, _) => (
                        crate::style::with_alpha(crate::style::ACCENT, 90),
                        Stroke::new(2.0_f32, crate::style::WHITE),
                    ),
                    (false, true, _) => (
                        crate::style::with_alpha(crate::style::ACCENT, 45),
                        Stroke::new(2.0_f32, ACCENT),
                    ),
                    (false, false, true) => (
                        crate::style::with_alpha(crate::style::ACCENT, 25),
                        Stroke::new(1.5_f32, crate::style::TEXT_BRIGHT),
                    ),
                    (false, false, false) => (
                        Color32::TRANSPARENT,
                        Stroke::new(1.0_f32, crate::style::with_alpha(crate::style::ACCENT, 110)),
                    ),
                }
            };

            match hotspot.shape {
                HotspotShape::Circle => {
                    let r = (hotspot.w * rect.width()).min(hotspot.h * rect.width()) / 2.0;
                    if shape_fill != Color32::TRANSPARENT {
                        ui.painter().circle_filled(center, r, shape_fill);
                    }
                    ui.painter().circle_stroke(center, r, shape_stroke);
                    let is_stick = matches!(hotspot.control, "L STICK" | "R STICK" | "L3" | "R3");
                    if is_stick {
                        let cross_stroke = Stroke::new(
                            1.0_f32,
                            crate::style::with_alpha(crate::style::ACCENT, 45),
                        );
                        ui.painter().line_segment(
                            [
                                Pos2::new(center.x - r * 0.75, center.y),
                                Pos2::new(center.x + r * 0.75, center.y),
                            ],
                            cross_stroke,
                        );
                        ui.painter().line_segment(
                            [
                                Pos2::new(center.x, center.y - r * 0.75),
                                Pos2::new(center.x, center.y + r * 0.75),
                            ],
                            cross_stroke,
                        );
                        let is_left = matches!(hotspot.control, "L STICK" | "L3");
                        let (sx, sy) = live.stick(is_left);
                        let puck_radius = (r * 0.32).clamp(3.5, 7.0);
                        let max_travel = (r - puck_radius - 1.0).max(1.0);
                        let puck_pos = Pos2::new(
                            center.x + sx.clamp(-1.0, 1.0) * max_travel,
                            center.y + sy.clamp(-1.0, 1.0) * max_travel,
                        );
                        let puck_color = if is_pressed {
                            crate::style::WHITE
                        } else if sx.abs() > 0.05 || sy.abs() > 0.05 {
                            ACCENT
                        } else {
                            crate::style::with_alpha(crate::style::ACCENT, 140)
                        };
                        ui.painter()
                            .circle_filled(puck_pos, puck_radius, puck_color);
                        ui.painter().circle_stroke(
                            puck_pos,
                            puck_radius,
                            Stroke::new(1.0_f32, crate::style::WHITE),
                        );
                    }
                }
                HotspotShape::Rect { corner_radius } => {
                    let trigger_val = if is_trigger {
                        match hotspot.control {
                            "LT" | "L2" | "ZL" => live.trigger("ABS_Z", "BTN_TL2"),
                            "RT" | "R2" | "ZR" => live.trigger("ABS_RZ", "BTN_TR2"),
                            _ => 0.0,
                        }
                    } else {
                        0.0
                    };
                    let rect_radius: egui::CornerRadius = if is_trigger {
                        let top_r = (draw_rect.width() * 0.5).round().clamp(6.0, 16.0) as u8;
                        let bot_r = (draw_rect.width() * 0.26).round().clamp(4.0, 10.0) as u8;
                        egui::CornerRadius {
                            nw: top_r,
                            ne: top_r,
                            sw: bot_r,
                            se: bot_r,
                        }
                    } else if is_bumper {
                        ((draw_rect.height() * 0.45).round().clamp(4.0, 9.0) as u8).into()
                    } else {
                        (corner_radius as u8).into()
                    };
                    if is_trigger || is_bumper {
                        let base_fill = if is_trigger {
                            crate::style::ARTWORK_BODY
                        } else {
                            crate::style::ARTWORK_BODY_HI
                        };
                        ui.painter().rect_filled(draw_rect, rect_radius, base_fill);
                    }
                    if shape_fill != Color32::TRANSPARENT {
                        ui.painter().rect_filled(draw_rect, rect_radius, shape_fill);
                    }
                    if is_trigger && trigger_val > 0.01 {
                        let fill_h = draw_rect.height() * trigger_val.clamp(0.0, 1.0);
                        let fill_rect = Rect::from_min_max(
                            Pos2::new(draw_rect.min.x, draw_rect.max.y - fill_h),
                            draw_rect.max,
                        );
                        let fill_radius = if trigger_val >= 0.88 {
                            rect_radius
                        } else {
                            let bot_r = (draw_rect.width() * 0.26).round().clamp(4.0, 10.0) as u8;
                            egui::CornerRadius {
                                nw: 0,
                                ne: 0,
                                sw: bot_r,
                                se: bot_r,
                            }
                        };
                        ui.painter().rect_filled(
                            fill_rect,
                            fill_radius,
                            crate::style::with_alpha(crate::style::ACCENT, 160),
                        );
                    }
                    ui.painter().rect_stroke(
                        draw_rect,
                        rect_radius,
                        shape_stroke,
                        StrokeKind::Inside,
                    );
                    if is_trigger || is_bumper {
                        let label_size = if is_bumper {
                            (draw_rect.height() * 0.60).clamp(7.0, 10.0)
                        } else {
                            (draw_rect.width() * 0.40).clamp(7.0, 10.5)
                        };
                        let label_color = if is_pressed || selected || drop_hover {
                            crate::style::WHITE
                        } else {
                            crate::style::ARTWORK_INK
                        };
                        ui.painter().text(
                            draw_rect.center(),
                            Align2::CENTER_CENTER,
                            hotspot.control,
                            FontId::monospace(label_size),
                            label_color,
                        );
                    }
                    if is_trigger && trigger_val > 0.01 {
                        let pct_str = format!("{:.0}%", trigger_val * 100.0);
                        let font_id =
                            FontId::monospace((draw_rect.height() * 0.26).clamp(9.0, 11.0));
                        let galley =
                            ui.painter()
                                .layout_no_wrap(pct_str, font_id, crate::style::WHITE);
                        let pill_rect = Rect::from_min_size(
                            Pos2::new(
                                draw_rect.max.x + 5.0,
                                draw_rect.center().y - galley.size().y * 0.5,
                            ),
                            galley.size(),
                        )
                        .expand2(Vec2::new(3.0, 1.5));
                        ui.painter().rect_filled(
                            pill_rect,
                            3.0,
                            crate::style::with_alpha(crate::style::ARTWORK_BADGE_BG, 210),
                        );
                        ui.painter().rect_stroke(
                            pill_rect,
                            3.0,
                            Stroke::new(
                                1.0_f32,
                                crate::style::with_alpha(crate::style::ACCENT, 120),
                            ),
                            StrokeKind::Inside,
                        );
                        ui.painter().galley(
                            Pos2::new(
                                draw_rect.max.x + 5.0,
                                draw_rect.center().y - galley.size().y * 0.5,
                            ),
                            galley,
                            crate::style::WHITE,
                        );
                    }
                }
                HotspotShape::DpadUp
                | HotspotShape::DpadDown
                | HotspotShape::DpadLeft
                | HotspotShape::DpadRight => {
                    if let Some(pts) = Self::dpad_polygon(template, rect, hotspot.shape) {
                        let scale = rect.width() / 441.0;
                        let art = DpadVectorArtwork::global();
                        let fill = if drop_hover {
                            crate::style::with_alpha(crate::style::ACCENT, 60)
                        } else if is_pressed {
                            crate::style::with_alpha(crate::style::ACCENT, 72)
                        } else if selected {
                            crate::style::with_alpha(crate::style::ACCENT, 30)
                        } else if hovered {
                            crate::style::with_alpha(crate::style::ACCENT, 20)
                        } else {
                            art.fill_color
                        };
                        let shape_stroke = if drop_hover {
                            Stroke::new(2.0_f32, ACCENT)
                        } else if is_pressed {
                            Stroke::new((1.8 * scale).max(1.5), crate::style::WHITE)
                        } else if selected {
                            Stroke::new((2.0 * scale).max(1.5), ACCENT)
                        } else if hovered {
                            Stroke::new((1.5 * scale).max(1.2), crate::style::TEXT_BRIGHT)
                        } else {
                            Stroke::new((art.stroke_width * scale).max(1.0), art.stroke_color)
                        };
                        ui.painter()
                            .add(egui::Shape::convex_polygon(pts, fill, shape_stroke));
                    }
                }
            }

            if let Some(arrow_pts) = Self::dpad_arrow(template, rect, hotspot.shape) {
                let arrow_color = if drop_hover {
                    ACCENT
                } else if is_pressed {
                    crate::style::WHITE
                } else if selected {
                    ACCENT
                } else if hovered {
                    crate::style::TEXT_HIGHLIGHT
                } else {
                    DpadVectorArtwork::global().arrow_color
                };
                ui.painter().add(egui::Shape::convex_polygon(
                    arrow_pts.to_vec(),
                    arrow_color,
                    Stroke::NONE,
                ));
            } else if hotspot.label {
                let well_radius = rect.height() * (37.5 / 403.0);
                let pos = Pos2::new(center.x, center.y + well_radius + 4.0);
                let stick_font = FontId::monospace((rect.width() * 0.022).clamp(9.0, 11.5));
                let text_color = if selected || drop_hover {
                    crate::style::WHITE
                } else {
                    crate::style::ARTWORK_INK
                };
                let galley = ui.painter().layout_no_wrap(
                    hotspot.control.to_string(),
                    stick_font,
                    text_color,
                );
                let text_pos = Pos2::new(center.x - galley.size().x * 0.5, pos.y);
                let pill_rect =
                    Rect::from_min_size(text_pos, galley.size()).expand2(Vec2::new(4.0, 2.0));
                let pill_fill = if selected || drop_hover {
                    crate::style::with_alpha(crate::style::ARTWORK_BADGE_ACTIVE_BG, 230)
                } else {
                    crate::style::with_alpha(crate::style::ARTWORK_BADGE_BG, 220)
                };
                let pill_stroke = if drop_hover {
                    Stroke::new(2.0_f32, ACCENT)
                } else if selected {
                    Stroke::new(1.5_f32, ACCENT)
                } else if hovered {
                    Stroke::new(1.0_f32, crate::style::TEXT_BRIGHT)
                } else {
                    Stroke::new(
                        1.0_f32,
                        crate::style::with_alpha(crate::style::ARTWORK_INK, 70),
                    )
                };
                ui.painter().rect_filled(pill_rect, 3.0, pill_fill);
                ui.painter()
                    .rect_stroke(pill_rect, 3.0, pill_stroke, StrokeKind::Inside);
                ui.painter().galley(text_pos, galley, text_color);
            }
            if response.clicked() {
                self.select_control(hotspot.control);
                clicked = Some(hotspot.control);
            }
        }
        MapBody {
            rect: box_rect,
            clicked,
            dropped,
            anchors,
            anchor_rects,
        }
    }

    pub(super) fn hotspot_pressed(&self, hotspot: &Hotspot, live: &GamepadLiveView) -> bool {
        hotspot.is_pressed(live)
    }

    /// Write the Layout choice to the config model. History, dirty state,
    /// and hot save follow from `sync_history` like any other field edit.
    pub(crate) fn set_hints(&mut self, hints: &str) {
        set_json_path(
            &mut self.model,
            "gamepad.button_glyphs",
            serde_json::Value::String(hints.to_string()),
        );
    }

    /// Resolve the drawing template from the edited `gamepad.button_glyphs` plus the
    /// daemon's live `hints_resolved`. Runs every frame before the controller
    /// page draws, so an auto Layout tracks pad swaps without moving the
    /// selection's button code.
    pub(crate) fn sync_template_from_hints(&mut self, live: &LiveState) {
        let requested = requested_hints(&self.model);
        let resolved = live.status["gamepad"]["hints_resolved"].as_str();
        self.switch_template(template_for_hints(requested, resolved));
    }

    pub(crate) fn switch_template(&mut self, template: Template) {
        if template == self.template {
            return;
        }
        if self.selected.starts_with("Paddle") {
            self.template = template;
            return;
        }
        let code = self
            .template
            .hotspots()
            .iter()
            .find(|hotspot| hotspot.control == self.selected)
            .and_then(|hotspot| hotspot.code);
        let next = code
            .and_then(|code| {
                template
                    .hotspots()
                    .iter()
                    .find(|hotspot| hotspot.code == Some(code))
            })
            .map(|hotspot| hotspot.control)
            .or_else(|| template.counterpart(self.selected))
            .unwrap_or_else(|| template.default_control());
        self.template = template;
        self.select_control(next);
    }

    pub(crate) fn selected_code(&self) -> Option<&'static str> {
        self.template
            .hotspots()
            .iter()
            .find(|hotspot| hotspot.control == self.selected)
            .and_then(|hotspot| hotspot.code)
            .or(match self.selected {
                "Paddle 1" => Some("BTN_TRIGGER_HAPPY1"),
                "Paddle 2" => Some("BTN_TRIGGER_HAPPY2"),
                "Paddle 3" => Some("BTN_TRIGGER_HAPPY3"),
                "Paddle 4" => Some("BTN_TRIGGER_HAPPY4"),
                _ => None,
            })
    }

    /// Tester-style live readout: device identity, every button value,
    /// both stick reticles with raw axis numbers, and the stream rate.
    /// Fed by pushed gamepad frames; renders identically at any width by
    /// wrapping button cells and stacking the stick row when narrow.
    pub(super) fn gamepad_diagnostics_body(
        &self,
        ui: &mut Ui,
        live: &LiveState,
        view: &GamepadLiveView,
    ) {
        let is_connected = view.connected > 0;
        if is_connected && (view.vendor != 0 || view.product != 0) {
            ui.label(
                RichText::new(format!(
                    "Vendor: {:04x}  Product: {:04x}  ·  {}",
                    view.vendor, view.product, view.device_path
                ))
                .monospace()
                .size(9.5)
                .color(TEXT_DIM),
            );
            ui.add_space(6.0);
        } else if is_connected && !view.device_path.is_empty() {
            ui.label(
                RichText::new(&view.device_path)
                    .monospace()
                    .size(9.5)
                    .color(TEXT_DIM),
            );
            ui.add_space(6.0);
        }
        let rate = if live.gamepad_hz > 0.5 {
            format!("{:.0} Hz", live.gamepad_hz)
        } else {
            "Idle".to_string()
        };
        let preset_display = match view.preset.as_str() {
            "none" => "None",
            "auto" => "Auto",
            "xbox" => "Xbox",
            "ds4" => "DS4",
            "flydigi" => "FlyDigi",
            "" | "-" | "—" => "—",
            other => other,
        };
        let mode_display = match self.gamepad_mode_name() {
            "navi" => "Navi",
            "game" => "Game",
            _ => "Off",
        };
        ui.horizontal_wrapped(|ui| {
            metric_chip(ui, "MAPPING", preset_display);
            metric_chip(ui, "MODE", mode_display);
            metric_chip(ui, "DEVICES", view.connected);
            metric_chip(ui, "STREAM", rate);
            metric_chip(ui, "FRAMES", live.gamepad_frames);
        });
        if !is_connected {
            ui.add_space(6.0);
            ui.label(
                RichText::new("Connect a controller to see live buttons, sticks and triggers.")
                    .size(11.0)
                    .color(TEXT_MUTED),
            );
            return;
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        diagnostics_label(ui, "Buttons");
        ui.horizontal_wrapped(|ui| {
            for (code, friendly) in BUTTONS {
                // D-pad may arrive as hat axes rather than BTN_DPAD_*.
                let pressed = match *code {
                    "BTN_DPAD_UP" => view.dpad("up"),
                    "BTN_DPAD_DOWN" => view.dpad("down"),
                    "BTN_DPAD_LEFT" => view.dpad("left"),
                    "BTN_DPAD_RIGHT" => view.dpad("right"),
                    _ => view.button(code),
                };
                let short = friendly.split(" / ").next().unwrap_or(friendly);
                button_cell(ui, short, pressed);
            }
        });
        ui.add_space(8.0);
        let (lx, ly) = view.stick(true);
        let (rx, ry) = view.stick(false);
        if ui.available_width() >= 680.0 {
            ui.horizontal_top(|ui| {
                stick_reticle(ui, "L STICK", "AXIS 0", lx, "AXIS 1", ly);
                ui.add_space(18.0);
                stick_reticle(ui, "R STICK", "AXIS 2", rx, "AXIS 3", ry);
                ui.add_space(18.0);
                ui.vertical(|ui| {
                    diagnostics_label(ui, "Axes & Triggers");
                    axes_list(ui, view);
                });
            });
        } else {
            stick_reticle(ui, "L STICK", "AXIS 0", lx, "AXIS 1", ly);
            ui.add_space(6.0);
            stick_reticle(ui, "R STICK", "AXIS 2", rx, "AXIS 3", ry);
            ui.add_space(6.0);
            diagnostics_label(ui, "Axes & Triggers");
            axes_list(ui, view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DragAction, drop_highlight, stacked_from_widths};
    use eframe::egui::{self, Rect, Vec2};

    #[test]
    fn stacked_page_matches_the_full_width_card() {
        // 900pt window: the stacked page leaves only the margins to the card.
        assert!(stacked_from_widths(700.0, 650.0));
        // 1440pt window: the wide layout gives the stage column at most 580pt.
        assert!(!stacked_from_widths(1250.0, 560.0));
        // Even on an ultrawide window the stage column stays a fraction of the
        // central area, while a stacked card still fills it.
        assert!(!stacked_from_widths(2500.0, 560.0));
        assert!(stacked_from_widths(2500.0, 2450.0));
    }

    #[test]
    fn drag_highlight_follows_the_pointer_and_the_payload() {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .events
            .push(egui::Event::PointerMoved(egui::Pos2::new(10.0, 10.0)));
        let mut with_payload = false;
        let mut outside = true;
        let mut no_code = true;
        let mut without_payload = true;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let hotspot = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(20.0));
                let elsewhere =
                    Rect::from_min_size(egui::Pos2::new(100.0, 100.0), Vec2::splat(20.0));
                egui::DragAndDrop::set_payload(ctx, DragAction("pointer.left".into()));
                with_payload = drop_highlight(ui, hotspot, true);
                outside = drop_highlight(ui, elsewhere, true);
                no_code = drop_highlight(ui, hotspot, false);
                egui::DragAndDrop::clear_payload(ctx);
                without_payload = drop_highlight(ui, hotspot, true);
            });
        });
        assert!(with_payload, "a payload over the hotspot must highlight");
        assert!(!outside, "the pointer is outside the hotspot");
        assert!(!no_code, "a hotspot without a button code accepts no drop");
        assert!(!without_payload, "no dragged action, no highlight");
    }
}
