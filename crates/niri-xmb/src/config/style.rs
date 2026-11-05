use super::limits::{STYLE_FONT_SIZE_MAX, STYLE_ICON_SIZE_MAX, STYLE_LENGTH_MAX};
use super::validate::{collect, validate_range};
use crate::draw::StyleColor;
use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UrgentIndicator {
    None,
    Ring,
    Glow,
    #[default]
    Badge,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundMode {
    Flat,
    Linear,
    #[default]
    Radial,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GlassMode {
    #[default]
    Auto,
    Light,
    Dark,
}

/// Who renders the optical material behind the popup.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GlassBackend {
    /// Ask the compositor for `ext-background-effect-v1` blur and draw only
    /// tint, rim, shadow, and ink. Falls back to the opaque material when the
    /// compositor does not advertise blur.
    #[default]
    Compositor,
    /// Capture the backdrop with the Niri extension and blur it on the CPU.
    Client,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleConfig {
    /// Apply the optical material to the popup only.
    pub glass_enabled: bool,
    pub glass_mode: GlassMode,
    /// Who blurs the desktop behind the popup.
    pub glass_backend: GlassBackend,
    /// Scale the light and dark material tints independently.
    pub glass_light_tint: f32,
    pub glass_dark_tint: f32,
    /// Use an opaque material without backdrop capture or refraction.
    pub glass_reduce_transparency: bool,
    /// Blur radius in logical pixels applied to the backdrop.
    pub glass_blur: f32,
    /// Backdrop colour boost kept below 1 to avoid a stained material.
    pub glass_saturation: f32,
    /// Opt into the refracted rim. Off by default: lens dispersion adds noise
    /// on sharp content and is the most expensive part of the material.
    pub glass_lens: bool,
    /// Rebuild the blurred tile at most this often. 0 rebuilds every revision.
    pub glass_refresh_hz: f32,
    pub background: StyleColor,
    /// Bottom stop of the popup's vertical background gradient. Set equal to
    /// `background` for a flat panel.
    pub background_end: StyleColor,
    /// Panel fill mode. Linear preserves the original top-to-bottom gradient.
    pub background_mode: BackgroundMode,
    /// CSS-style angle for a linear panel fill, from 0 through 360 degrees.
    pub background_angle: f32,
    pub surface: StyleColor,
    pub surface_hover: StyleColor,
    pub border: StyleColor,
    pub border_soft: StyleColor,
    pub accent: StyleColor,
    pub selection_border: StyleColor,
    pub text: StyleColor,
    pub muted: StyleColor,
    /// Colour used by urgent window indicators and workspace urgency markers.
    pub urgent: StyleColor,
    /// Preset used to mark urgent window icons.
    pub urgent_indicator: UrgentIndicator,
    /// Deprecated compatibility switch. `urgent_indicator` alone controls
    /// urgency rendering. An explicit `false` combined with the `ring` preset
    /// maps to `urgent_indicator = "none"` during load; every other value is
    /// ignored.
    #[serde(default)]
    pub show_urgent_ring: Option<bool>,
    /// Stroke width of the urgent window ring in logical pixels.
    pub urgent_ring_width: f32,
    /// Gap between an urgent window icon and its ring in logical pixels.
    pub urgent_ring_padding: f32,
    /// Distance that the `glow` preset extends behind an icon.
    pub urgent_glow_spread: f32,
    /// Maximum opacity of the `glow` preset from 0.0 to 1.0.
    pub urgent_glow_alpha: f32,
    /// Radius of the top-right dot used by the `badge` preset.
    pub urgent_badge_radius: f32,
    /// Drop shadow behind the popup panel.
    pub shadow: StyleColor,
    /// Disc drawn behind a floating window's icon so it stays legible.
    pub floating_backing: StyleColor,
    pub radius: f32,
    /// Corner radius of the popup panel. Larger than `radius`, which applies to
    /// smaller elements such as the urgency ring.
    pub panel_radius: f32,
    pub border_width: f32,
    pub icon_size: u32,
    /// Size of the selected icon. Emphasis by scale is what replaces the
    /// selection box.
    pub icon_size_focused: u32,
    /// Opacity applied to icons outside the selected workspace.
    pub dim_alpha: f32,
    pub gap: f32,

    // Primary popup layout controls, so a theme can change the overall
    // proportions without touching the renderer.
    /// Inset between the panel edge and the canvases.
    pub panel_padding: f32,
    /// Space between one monitor's canvas and the next.
    pub canvas_gap: f32,
    /// Added to `icon_size_focused` to get the horizontal step between windows.
    pub column_gap: f32,
    /// Added to `icon_size` to get the vertical step inside a stacked column.
    pub stack_gap: f32,
    /// Added to `icon_size_focused` to get the vertical step between workspaces.
    pub row_gap: f32,
    /// How far the shadow is offset down and out from the panel.
    pub shadow_offset: f32,
    /// Extra spread of the outer, softer shadow pass.
    pub shadow_spread: f32,
    /// Draw the hover outline around the workspace row under the pointer.
    pub workspace_hover_outline: bool,
    /// Draw the hover outline around the window icon under the pointer.
    pub icon_outline: bool,
    /// Radius of the dot standing in for an empty workspace.
    pub empty_dot_radius: f32,
    /// Font size for workspace and output names.
    pub label_font_size: f32,
    /// Font size for the selected window's title.
    pub title_font_size: f32,
}

impl Default for StyleConfig {
    fn default() -> Self {
        Self {
            glass_enabled: false,
            glass_mode: GlassMode::Auto,
            glass_backend: GlassBackend::Compositor,
            glass_light_tint: 1.0,
            glass_dark_tint: 1.0,
            glass_reduce_transparency: false,
            glass_blur: 12.0,
            glass_saturation: 1.2,
            glass_lens: false,
            glass_refresh_hz: 12.0,
            background: StyleColor::parse("#f21b2530").expect("built-in colour"),
            background_end: StyleColor::parse("#f20d1117").expect("built-in colour"),
            background_mode: BackgroundMode::Radial,
            background_angle: 180.0,
            surface: StyleColor::parse("#661d2022").expect("built-in colour"),
            surface_hover: StyleColor::parse("#266ed2ff").expect("built-in colour"),
            border: StyleColor::parse("#5c8aa5c0").expect("built-in colour"),
            border_soft: StyleColor::parse("#2a8aa5c0").expect("built-in colour"),
            accent: StyleColor::parse("#ff6ed2ff").expect("built-in colour"),
            selection_border: StyleColor::parse("#666ed2ff").expect("built-in colour"),
            text: StyleColor::parse("#ffe1e2e5").expect("built-in colour"),
            muted: StyleColor::parse("#ffc0c7cd").expect("built-in colour"),
            urgent: StyleColor::parse("#ffffb4ab").expect("built-in colour"),
            urgent_indicator: UrgentIndicator::Badge,
            show_urgent_ring: None,
            urgent_ring_width: 1.5,
            urgent_ring_padding: 4.0,
            urgent_glow_spread: 8.0,
            urgent_glow_alpha: 0.8,
            urgent_badge_radius: 6.0,
            shadow: StyleColor::parse("#4e000000").expect("built-in colour"),
            floating_backing: StyleColor::parse("#be0c1016").expect("built-in colour"),
            radius: 12.0,
            panel_radius: 16.0,
            border_width: 1.5,
            icon_size: 32,
            icon_size_focused: 40,
            dim_alpha: 0.5,
            gap: 10.0,
            panel_padding: 6.0,
            canvas_gap: 12.0,
            column_gap: 10.0,
            stack_gap: 15.0,
            row_gap: 15.0,
            shadow_offset: 0.0,
            shadow_spread: 4.0,
            workspace_hover_outline: true,
            icon_outline: true,
            empty_dot_radius: 1.0,
            label_font_size: 12.0,
            title_font_size: 12.0,
        }
    }
}

impl StyleConfig {
    /// The compositor-blur path is active: translucent tint, no capture.
    ///
    /// `glass_reduce_transparency` keeps its meaning as the opaque
    /// accessibility material, so it also disables this path.
    pub fn compositor_glass(&self) -> bool {
        self.glass_enabled
            && self.glass_backend == GlassBackend::Compositor
            && !self.glass_reduce_transparency
    }

    pub(super) fn validate(&self) -> Result<()> {
        if let Some(error) = self.validate_all().into_iter().next() {
            anyhow::bail!("{error}");
        }
        Ok(())
    }

    pub(super) fn validate_all(&self) -> Vec<String> {
        let mut errors = Vec::new();
        for (field, value) in [
            ("style.urgent_ring_width", self.urgent_ring_width),
            ("style.urgent_ring_padding", self.urgent_ring_padding),
            ("style.urgent_glow_spread", self.urgent_glow_spread),
            ("style.urgent_badge_radius", self.urgent_badge_radius),
            ("style.radius", self.radius),
            ("style.panel_radius", self.panel_radius),
            ("style.border_width", self.border_width),
            ("style.gap", self.gap),
            ("style.panel_padding", self.panel_padding),
            ("style.canvas_gap", self.canvas_gap),
            ("style.column_gap", self.column_gap),
            ("style.stack_gap", self.stack_gap),
            ("style.row_gap", self.row_gap),
            ("style.shadow_spread", self.shadow_spread),
            ("style.empty_dot_radius", self.empty_dot_radius),
        ] {
            collect(
                &mut errors,
                validate_range(field, value, 0.0, STYLE_LENGTH_MAX),
            );
        }
        for result in [
            validate_range("style.glass_light_tint", self.glass_light_tint, 0.0, 1.5),
            validate_range("style.glass_dark_tint", self.glass_dark_tint, 0.0, 1.5),
            validate_range("style.glass_blur", self.glass_blur, 0.0, 64.0),
            validate_range("style.glass_saturation", self.glass_saturation, 0.0, 3.0),
            validate_range("style.glass_refresh_hz", self.glass_refresh_hz, 0.0, 120.0),
            validate_range(
                "style.shadow_offset",
                self.shadow_offset,
                -STYLE_LENGTH_MAX,
                STYLE_LENGTH_MAX,
            ),
            validate_range("style.dim_alpha", self.dim_alpha, 0.0, 1.0),
            validate_range("style.urgent_glow_alpha", self.urgent_glow_alpha, 0.0, 1.0),
            validate_range("style.background_angle", self.background_angle, 0.0, 360.0),
            validate_range(
                "style.label_font_size",
                self.label_font_size,
                1.0,
                STYLE_FONT_SIZE_MAX,
            ),
            validate_range(
                "style.title_font_size",
                self.title_font_size,
                1.0,
                STYLE_FONT_SIZE_MAX,
            ),
            validate_range("style.icon_size", self.icon_size, 1, STYLE_ICON_SIZE_MAX),
            validate_range(
                "style.icon_size_focused",
                self.icon_size_focused,
                1,
                STYLE_ICON_SIZE_MAX,
            ),
        ] {
            collect(&mut errors, result);
        }
        errors
    }
}
