//! Passive cross-hotbar guide. It never owns keyboard or pointer input.
use crate::{
    config::{GamepadMode, GamepadXhbConfig},
    draw::fill_rounded_rect,
    text::TextRenderer,
    xhb_grid::{self, LearningState},
};
use tiny_skia::{Color, Pixmap};

pub fn visible(
    config: &GamepadXhbConfig,
    mode: GamepadMode,
    popup: bool,
    state: Option<&LearningState>,
) -> bool {
    config.enabled
        && config.overlay
        && mode == GamepadMode::Navi
        && !popup
        && state.is_some_and(|state| config.overlay_always || state.active.is_some())
}

#[derive(Default)]
pub struct LearningRenderer {
    text: TextRenderer,
    canvas: Option<Pixmap>,
}

impl LearningRenderer {
    pub fn render_status(
        &mut self,
        width: u32,
        height: u32,
        scale: u32,
        state: Option<&LearningState>,
        rescue: Option<u8>,
    ) -> Option<&Pixmap> {
        let fallback = LearningState {
            active: None,
            sides: [[None; 8]; 2],
        };
        let state = state.or_else(|| rescue.map(|_| &fallback))?;
        self.render(width, height, scale, state)?;
        if let Some(seconds) = rescue {
            let scale = scale.max(1) as f32;
            let unit = (width as f32 / 16.8).min(62.0);
            // Add a countdown above the existing guide without changing its layout.
            let top = height as f32 - 24.0 - unit * 3.0 * 1.18 - 72.0;
            self.text.draw(
                self.canvas.as_mut()?,
                &format!("Default controls: hold L3 + R3  {seconds}/10 s"),
                (width as f32 * 0.5 - 210.0) * scale,
                top * scale,
                17.0 * scale,
                Color::from_rgba8(235, 241, 249, 255),
            );
        }
        self.canvas.as_ref()
    }

    pub fn render(
        &mut self,
        width: u32,
        height: u32,
        scale: u32,
        state: &LearningState,
    ) -> Option<&Pixmap> {
        let scale = scale.max(1);
        let (w, h) = (width * scale, height * scale);
        if self
            .canvas
            .as_ref()
            .is_none_or(|canvas| canvas.width() != w || canvas.height() != h)
        {
            self.canvas = Pixmap::new(w, h);
        }
        let canvas = self.canvas.as_mut()?;
        canvas.fill(Color::TRANSPARENT);
        let zooms = [0, 1].map(|side| {
            if state.active_side() == Some(side) {
                1.18
            } else {
                1.0
            }
        });
        let unit = (width as f32 / 16.8).min(62.0);
        let widths = zooms.map(|zoom| xhb_grid::WIDTH * unit * zoom);
        let gap = unit * 0.65;
        let total = widths[0] + widths[1] + gap;
        let x = (width as f32 - total) * 0.5;
        let bottom = height as f32 - 24.0;
        let panel_top = bottom - unit * 3.0 * 1.18 - 48.0;
        let scale = scale as f32;
        fill_rounded_rect(
            canvas,
            x - 16.,
            panel_top - 10.,
            total + 32.,
            bottom - panel_top + 22.,
            14.,
            Color::from_rgba8(17, 23, 32, 235),
            scale,
        );
        for (side, zoom) in zooms.into_iter().enumerate() {
            let active = state.active_side() == Some(side);
            let accent = if active {
                Color::from_rgba8(123, 214, 255, 255)
            } else {
                Color::from_rgba8(163, 176, 193, 220)
            };
            let cell = unit * zoom;
            let left = if side == 0 { x } else { x + widths[0] + gap };
            let top = bottom - cell * 3.;
            let label = format!(
                "{}  ·  {}{}",
                if side == 0 { "L1" } else { "R1" },
                state.side_set(side).label(),
                if active { "  ACTIVE" } else { "" }
            );
            self.text.draw(
                canvas,
                &label,
                left * scale,
                (top - 30.) * scale,
                15. * scale,
                accent,
            );
            for (index, (col, row)) in xhb_grid::POSITIONS.iter().enumerate() {
                let (cx, cy) = (left + col * cell, top + row * cell);
                fill_rounded_rect(canvas, cx, cy, cell - 4., cell - 4., 7., accent, scale);
                fill_rounded_rect(
                    canvas,
                    cx + 1.5,
                    cy + 1.5,
                    cell - 7.,
                    cell - 7.,
                    6.,
                    Color::from_rgba8(30, 40, 53, 255),
                    scale,
                );
                let mark = ["↑", "←", "→", "↓", "Face ↑", "Face ←", "Face →", "Face ↓"][index];
                self.text.draw(
                    canvas,
                    mark,
                    (cx + 5.) * scale,
                    (cy + 3.) * scale,
                    10. * scale,
                    accent,
                );
                let label = xhb_grid::action_label(state.sides[side][index]);
                // Short words wrap at spaces. Key names with no spaces shrink to fit.
                let words: Vec<_> = label.split_whitespace().collect();
                let lines = if words.len() > 1 {
                    vec![words[0].to_string(), words[1..].join(" ")]
                } else {
                    vec![label]
                };
                for (line, text) in lines.iter().enumerate() {
                    let size =
                        (11.0_f32).min((cell - 10.) / (text.chars().count().max(1) as f32 * 0.62));
                    self.text.draw(
                        canvas,
                        text,
                        (cx + 5.) * scale,
                        (cy + 21. + line as f32 * 13.) * scale,
                        size * scale,
                        Color::from_rgba8(
                            235,
                            241,
                            249,
                            if active || state.active.is_none() {
                                255
                            } else {
                                175
                            },
                        ),
                    );
                }
            }
        }
        Some(canvas)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::XhbSet;
    #[test]
    fn rescue_countdown_reuses_the_existing_guide_and_preserves_normal_rendering() {
        let state = LearningState {
            active: None,
            sides: [[None; 8]; 2],
        };
        let mut renderer = LearningRenderer::default();
        let normal = renderer
            .render(1280, 720, 1, &state)
            .unwrap()
            .data()
            .to_vec();
        assert_eq!(
            renderer
                .render_status(1280, 720, 1, Some(&state), None)
                .unwrap()
                .data(),
            normal
        );
        let rescue = renderer.render_status(1280, 720, 1, None, Some(3)).unwrap();
        assert_ne!(rescue.data(), normal);
        // Only the added caption changes pixels; the guide below it is identical.
        let guide_start = 450 * 1280 * 4;
        assert_eq!(&rescue.data()[guide_start..], &normal[guide_start..]);
        assert!(renderer.render_status(1280, 720, 1, None, None).is_none());
    }

    #[test]
    fn visibility_obeys_settings_mode_popup_and_disconnect() {
        let mut config = GamepadXhbConfig::default();
        let mut state = LearningState {
            active: None,
            sides: [[None; 8]; 2],
        };
        assert!(!visible(&config, GamepadMode::Navi, false, Some(&state)));
        config.overlay_always = true;
        assert!(visible(&config, GamepadMode::Navi, false, Some(&state)));
        config.overlay_always = false;
        state.active = Some(XhbSet::L);
        assert!(visible(&config, GamepadMode::Navi, false, Some(&state)));
        for (mode, popup, live) in [
            (GamepadMode::Game, false, Some(&state)),
            (GamepadMode::Navi, true, Some(&state)),
            (GamepadMode::Navi, false, None),
        ] {
            assert!(!visible(&config, mode, popup, live));
        }
        config.overlay = false;
        assert!(!visible(&config, GamepadMode::Navi, false, Some(&state)));
    }
}
