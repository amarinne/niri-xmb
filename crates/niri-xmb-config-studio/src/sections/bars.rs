//! Bars page body and the small bar preview.

use super::list;
use crate::model::{array_len, set_json_path};
use crate::widgets::{
    NumericSpec, SectionId, Unit, field_row_path, responsive_group_columns_min, right_label,
    section_card_keyed, stable_label_width,
};
use crate::{StudioApp, TEXT_MUTED, i18n, mini_heading, style_color, tt, validation};
use eframe::egui;
use egui::{
    Align, Align2, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use niri_xmb::config::{
    MAX_BAR_SCROLL_REPEAT_MS, MAX_BAR_THICKNESS_PX, MAX_LOGICAL_DIMENSION_PX, slider_typical,
};
use serde_json::Value;

const BAR_EDGE_OPTIONS: &[(&str, &str)] = &[
    ("top", "Top"),
    ("bottom", "Bottom"),
    ("left", "Left"),
    ("right", "Right"),
];

const BAR_ALIGN_OPTIONS: &[(&str, &str)] =
    &[("start", "Start"), ("center", "Center"), ("end", "End")];

impl StudioApp {
    pub(crate) fn bars_section(&mut self, ui: &mut Ui) {
        section_card_keyed(ui, SectionId::PopupBars.key(), "Bars", |ui| {
            let mut bars_enabled = self.model["bars_enabled"].as_bool().unwrap_or(true);
            let slots = &mut self.content_focus;
            let changed = field_row_path(ui, Some("bars_enabled"), "Enabled", |ui| {
                let toggle = ui.checkbox(&mut bars_enabled, "");
                slots.push((toggle.id, toggle.rect));
                crate::focus::mark_kind(ui, toggle.id, crate::focus::FieldKind::Toggle);
                toggle.changed()
            });
            if changed {
                set_json_path(&mut self.model, "bars_enabled", Value::Bool(bars_enabled));
            }
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
            let count = array_len(&self.model["bars"]);
            if count == 0 {
                if bars_enabled {
                    let automatic = tt(
                        ui.label(
                            RichText::new(i18n::label_for_key("ui.bars.automatic", "Automatic"))
                                .size(12.0)
                                .strong(),
                        ),
                        "ui.bars.automatic",
                    );
                    let _ = automatic;
                    ui.label(
                        RichText::new(
                            "One bar per connected output. Adding a bar lists only configured outputs.",
                        )
                        .size(11.0)
                        .color(TEXT_MUTED),
                    );
                } else {
                    ui.label(
                        RichText::new(i18n::label_for_key("ui.bars.disabled", "Native Bars Off"))
                            .size(12.0)
                            .strong()
                            .color(TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new("Enable native bars above, or use the Noctalia bar plugin.")
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                }
            }
            let mut remove = None;
            for index in 0..count {
                let label = self.model["bars"][index]["output"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let title = if label.is_empty() {
                    format!("Bar {}", index + 1)
                } else {
                    format!("Bar {} - {label}", index + 1)
                };
                let preview = self.model["bars"][index].clone();
                if index > 0 {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                }
                let base = format!("bars.{index}");
                list::row_group(ui, &base, &title, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&title).size(12.0).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            list::delete_button(ui, &mut self.content_focus, &base);
                        });
                    });
                    if list::delete_confirm(
                        ui,
                        &mut self.content_focus,
                        &base,
                        i18n::label_for_key("ui.list.delete_bar", "Delete This Bar?"),
                    ) {
                        remove = Some(index);
                    }
                    ui.add_space(4.0);
                    let edge = self.model["bars"][index]["edge"].as_str().unwrap_or("top");
                    let (max_width, max_height) = if matches!(edge, "left" | "right") {
                        (
                            u64::from(MAX_BAR_THICKNESS_PX),
                            u64::from(MAX_LOGICAL_DIMENSION_PX),
                        )
                    } else {
                        (
                            u64::from(MAX_LOGICAL_DIMENSION_PX),
                            u64::from(MAX_BAR_THICKNESS_PX),
                        )
                    };
                    // Identity carries the Output row; give it a full
                    // column when the panel is too narrow for two.
                    responsive_group_columns_min(self, ui, 2, 2, 340.0, |app, ui, group| {
                        if group == 0 {
                            mini_heading(ui, "Geometry & Output");
                            app.bar_identity(ui, &base, max_width, max_height);
                        } else {
                            mini_heading(ui, "Display & Scroll");
                            app.bar_display(ui, &base);
                        }
                    });
                    ui.add_space(8.0);
                    let label_width = stable_label_width(ui);
                    let spacing = ui.spacing().item_spacing.x;
                    let preview_max = (ui.available_width() - label_width - spacing).max(160.0);
                    ui.horizontal(|ui| {
                        right_label(ui, label_width, "Preview");
                        self.bar_preview(ui, &preview, preview_max);
                    });
                });
            }
            if let Some(index) = remove
                && let Some(bars) = self.model["bars"].as_array_mut()
            {
                bars.remove(index);
                crate::widgets::clear_indexed_numeric_text(
                    &mut self.numeric_text,
                    &["bars"],
                    index,
                );
            }
            ui.add_space(6.0);
            let add = tt(
                ui.button(i18n::label_for_key("ui.action.add_bar", "+ Add Bar")),
                "ui.action.add_bar",
            );
            self.content_focus.push((add.id, add.rect));
            if add.clicked() {
                let seed = self.output_seed("bars");
                if let Some(bars) = self.model["bars"].as_array_mut() {
                    bars.push(validation::default_bar(seed));
                    // The new row takes the ring.
                    let row = format!("bars.{}", bars.len() - 1);
                    list::request_focus(ui.ctx(), list::row_id(&row));
                }
            }
        });
        // Keep the last bar control row clear of the floating shortcut hint pill.
        ui.add_space(44.0);
    }

    fn bar_identity(&mut self, ui: &mut Ui, base: &str, max_width: u64, max_height: u64) {
        self.output_field(ui, &format!("{base}.output"), "Output");
        self.combo_labeled_field(ui, &format!("{base}.edge"), "Edge", BAR_EDGE_OPTIONS);
        self.combo_labeled_field(ui, &format!("{base}.align"), "Align", BAR_ALIGN_OPTIONS);
        self.numeric_field(
            ui,
            &format!("{base}.width"),
            "Width",
            NumericSpec::new(1, max_width, slider_typical::BAR_WIDTH, 1.0, Unit::Px),
        );
        self.numeric_field(
            ui,
            &format!("{base}.height"),
            "Height",
            NumericSpec::new(1, max_height, slider_typical::BAR_HEIGHT, 1.0, Unit::Px),
        );
        self.numeric_field(
            ui,
            &format!("{base}.margin"),
            "Margin",
            NumericSpec::new(
                0,
                MAX_LOGICAL_DIMENSION_PX as i64,
                slider_typical::BAR_MARGIN,
                1.0,
                Unit::Px,
            ),
        );
        self.numeric_field(
            ui,
            &format!("{base}.offset"),
            "Offset",
            NumericSpec::new(
                -(MAX_LOGICAL_DIMENSION_PX as i64),
                MAX_LOGICAL_DIMENSION_PX as i64,
                slider_typical::BAR_OFFSET,
                1.0,
                Unit::Px,
            ),
        );
        self.bool_field(
            ui,
            &format!("{base}.allow_column_join"),
            "Allow Column Join",
        );
    }

    fn bar_display(&mut self, ui: &mut Ui, base: &str) {
        self.bool_field(
            ui,
            &format!("{base}.show_workspace_labels"),
            "Show Workspace Labels",
        );
        self.bool_field(
            ui,
            &format!("{base}.hide_empty_workspaces"),
            "Hide Empty Workspaces",
        );
        self.bool_field(ui, &format!("{base}.show_capsule"), "Show Capsule");
        self.bool_field(
            ui,
            &format!("{base}.show_active_indicator"),
            "Show Active Indicator",
        );
        self.bool_field(ui, &format!("{base}.scroll_to_switch"), "Scroll To Switch");
        self.bool_field(ui, &format!("{base}.scroll_wrap"), "Scroll Wrap");
        self.bool_field(ui, &format!("{base}.scroll_reverse"), "Scroll Reverse");
        self.numeric_field(
            ui,
            &format!("{base}.scroll_repeat_ms"),
            "Scroll Repeat",
            NumericSpec::new(
                0,
                MAX_BAR_SCROLL_REPEAT_MS,
                slider_typical::BAR_SCROLL_REPEAT,
                1.0,
                Unit::Ms,
            ),
        );
    }

    fn bar_preview(&self, ui: &mut Ui, bar: &Value, max_width: f32) {
        let style = &self.model["style"];
        let width = bar["width"]
            .as_f64()
            .unwrap_or(420.0)
            .clamp(200.0, 640.0)
            .min(max_width.max(160.0) as f64) as f32;
        let height = bar["height"].as_f64().unwrap_or(38.0).clamp(18.0, 80.0) as f32;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let painter = ui.painter();
        let background = style_color(style["background"].as_str().unwrap_or(""));
        let border = style_color(style["border"].as_str().unwrap_or(""));
        let surface = style_color(style["surface"].as_str().unwrap_or(""));
        let hover = style_color(style["surface_hover"].as_str().unwrap_or(""));
        let accent = style_color(style["accent"].as_str().unwrap_or(""));
        let text = style_color(style["text"].as_str().unwrap_or(""));
        let gap = style["gap"].as_f64().unwrap_or(6.0).clamp(2.0, 16.0) as f32;
        let show_labels = bar["show_workspace_labels"].as_bool().unwrap_or(true);
        let radius = (height * 0.25).clamp(5.0, 12.0);
        painter.rect_filled(rect, radius, background);
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        let step = 14.0 + gap;
        for index in 0..4 {
            let center = Pos2::new(rect.min.x + 18.0 + index as f32 * step, rect.center().y);
            if center.x + 10.0 > rect.max.x - 68.0 {
                break;
            }
            painter.circle_filled(center, 7.0, if index == 0 { hover } else { surface });
            if show_labels {
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    format!("{}", index + 1),
                    FontId::proportional(9.0),
                    text,
                );
            }
        }
        if bar["show_capsule"].as_bool().unwrap_or(false) {
            let capsule = Rect::from_min_size(
                Pos2::new(rect.max.x - 58.0, rect.center().y - 5.0),
                Vec2::new(28.0, 10.0),
            );
            painter.rect_filled(capsule, 5.0, accent);
        }
        if bar["show_active_indicator"].as_bool().unwrap_or(false) {
            painter.circle_filled(Pos2::new(rect.max.x - 18.0, rect.center().y), 3.0, accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{assert_slider_typical, assert_slider_typical_edge};

    #[test]
    fn bar_sliders_centre_their_daemon_defaults() {
        let defaults = niri_xmb::config::BarConfig::default();
        let spec = |max: u64, typical| NumericSpec::new(1, max, typical, 1.0, Unit::Px);
        // A horizontal bar: its width may use the whole screen, its height is
        // a bar thickness.
        assert_slider_typical(
            "Width",
            spec(
                u64::from(MAX_LOGICAL_DIMENSION_PX),
                slider_typical::BAR_WIDTH,
            ),
            f64::from(defaults.width),
        );
        assert_slider_typical(
            "Height",
            spec(u64::from(MAX_BAR_THICKNESS_PX), slider_typical::BAR_HEIGHT),
            f64::from(defaults.height),
        );
        // A vertical bar swaps the roles, and the tuned 420 px width sits near
        // the thickness limit: a documented edge case.
        assert_slider_typical_edge(
            "Width (vertical bar)",
            spec(u64::from(MAX_BAR_THICKNESS_PX), slider_typical::BAR_WIDTH),
            f64::from(defaults.width),
        );
        assert_slider_typical(
            "Height (vertical bar)",
            spec(
                u64::from(MAX_LOGICAL_DIMENSION_PX),
                slider_typical::BAR_HEIGHT,
            ),
            f64::from(defaults.height),
        );
    }

    #[test]
    fn bar_offset_and_wheel_sliders_centre_their_daemon_defaults() {
        let defaults = niri_xmb::config::BarConfig::default();
        assert_slider_typical(
            "Margin",
            NumericSpec::new(
                0,
                MAX_LOGICAL_DIMENSION_PX as i64,
                slider_typical::BAR_MARGIN,
                1.0,
                Unit::Px,
            ),
            f64::from(defaults.margin),
        );
        assert_slider_typical(
            "Offset",
            NumericSpec::new(
                -(MAX_LOGICAL_DIMENSION_PX as i64),
                MAX_LOGICAL_DIMENSION_PX as i64,
                slider_typical::BAR_OFFSET,
                1.0,
                Unit::Px,
            ),
            f64::from(defaults.offset),
        );
        assert_slider_typical(
            "Scroll Repeat",
            NumericSpec::new(
                0,
                MAX_BAR_SCROLL_REPEAT_MS,
                slider_typical::BAR_SCROLL_REPEAT,
                1.0,
                Unit::Ms,
            ),
            defaults.scroll_repeat_ms as f64,
        );
    }

    #[test]
    fn bar_combo_options_use_title_case_labels_and_lowercase_toml_values() {
        assert_eq!(
            BAR_EDGE_OPTIONS,
            &[
                ("top", "Top"),
                ("bottom", "Bottom"),
                ("left", "Left"),
                ("right", "Right"),
            ]
        );
        assert_eq!(
            BAR_ALIGN_OPTIONS,
            &[("start", "Start"), ("center", "Center"), ("end", "End")]
        );
        for &(edge, edge_label) in BAR_EDGE_OPTIONS {
            assert_eq!(edge, edge.to_ascii_lowercase());
            assert!(edge_label.starts_with(char::is_uppercase));
            for &(align, align_label) in BAR_ALIGN_OPTIONS {
                assert_eq!(align, align.to_ascii_lowercase());
                assert!(align_label.starts_with(char::is_uppercase));
                let mut bar = validation::default_bar("DP-1".to_string());
                bar["edge"] = serde_json::json!(edge);
                bar["align"] = serde_json::json!(align);
                let model = serde_json::json!({ "bars": [bar] });
                niri_xmb::config::Config::from_json_value(&model, std::path::Path::new("."))
                    .unwrap_or_else(|err| {
                        panic!("daemon rejected edge={edge:?}, align={align:?}: {err}")
                    });
            }
        }
    }

    #[test]
    fn bar_combos_display_title_case_and_persist_lowercase_values() {
        use crate::Section;
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        fn collect_texts_in(shapes: &[egui::epaint::Shape], rect: Rect, out: &mut Vec<String>) {
            for shape in shapes {
                match shape {
                    egui::epaint::Shape::Text(text) => {
                        let bounds = Rect::from_min_size(text.pos, text.galley.size());
                        if rect.intersects(bounds) {
                            out.push(text.galley.text().to_string());
                        }
                    }
                    egui::epaint::Shape::Vec(nested) => collect_texts_in(nested, rect, out),
                    _ => {}
                }
            }
        }

        fn painted_texts_in(harness: &Harness<StudioApp>, rect: Rect) -> Vec<String> {
            let mut out = Vec::new();
            for clipped in &harness.output().shapes {
                collect_texts_in(std::slice::from_ref(&clipped.shape), rect, &mut out);
            }
            out
        }

        fn pointer_click(harness: &mut Harness<StudioApp>, pos: Pos2) {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            harness
                .input_mut()
                .events
                .push(egui::Event::PointerMoved(pos));
            harness.input_mut().events.push(button(true));
            harness.step();
            harness.input_mut().events.push(button(false));
            harness.step();
            harness.step();
        }

        let niri = crate::journey::daemon_binary();
        assert!(
            niri.is_file(),
            "test needs debug daemon binary: run cargo build -p niri-xmb first"
        );
        let config = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../config/niri-xmb.toml.example");
        let mut harness = Harness::builder()
            .with_size([1920.0, 1080.0])
            .build_eframe(|cc| StudioApp::new(cc, config, niri));
        harness.step();
        {
            let app = harness.state_mut();
            app.section = Section::Bars;
            app.model["bars"] = serde_json::json!([validation::default_bar("DP-1".to_string())]);
        }
        harness.step();
        harness.step();

        let stop_for = |harness: &Harness<StudioApp>, label: &str| {
            let id = crate::journey::node_labelled(harness, label, |node| {
                matches!(node.kind, crate::focus::NodeKind::Field(_))
            });
            harness
                .state()
                .content_focus
                .iter()
                .position(|(stop_id, _)| *stop_id == id)
                .unwrap_or_else(|| panic!("content stop for {label}"))
        };
        let edge_stop = stop_for(&harness, "Edge");
        let align_stop = stop_for(&harness, "Align");
        let edge_rect = harness.state().content_focus[edge_stop].1;
        let align_rect = harness.state().content_focus[align_stop].1;

        // Default bar values stay lowercase in the model while rendering Title Case.
        assert_eq!(
            harness.state().model["bars"][0]["edge"],
            serde_json::json!("top")
        );
        assert_eq!(
            harness.state().model["bars"][0]["align"],
            serde_json::json!("start")
        );
        assert_eq!(painted_texts_in(&harness, edge_rect), vec!["Top"]);
        assert_eq!(painted_texts_in(&harness, align_rect), vec!["Start"]);

        // Pointer selection via the Edge combo popup displays Title Case and stores lowercase.
        pointer_click(&mut harness, edge_rect.center());
        for &(_, display) in BAR_EDGE_OPTIONS {
            assert!(
                harness.query_by_label(display).is_some(),
                "Edge popup should display {display:?}"
            );
        }
        for &(raw, _) in BAR_EDGE_OPTIONS {
            assert!(
                harness.query_by_label(raw).is_none(),
                "Edge popup should not display raw {raw:?}"
            );
        }
        harness.get_by_label("Right").click();
        harness.step();
        harness.step();
        assert_eq!(
            harness.state().model["bars"][0]["edge"],
            serde_json::json!("right")
        );
        assert_eq!(painted_texts_in(&harness, edge_rect), vec!["Right"]);

        // Pointer selection via the Align combo popup displays Title Case and stores lowercase.
        pointer_click(&mut harness, align_rect.center());
        for &(_, display) in BAR_ALIGN_OPTIONS {
            assert!(
                harness.query_by_label(display).is_some(),
                "Align popup should display {display:?}"
            );
        }
        for &(raw, _) in BAR_ALIGN_OPTIONS {
            assert!(
                harness.query_by_label(raw).is_none(),
                "Align popup should not display raw {raw:?}"
            );
        }
        harness.get_by_label("End").click();
        harness.step();
        harness.step();
        assert_eq!(
            harness.state().model["bars"][0]["align"],
            serde_json::json!("end")
        );
        assert_eq!(painted_texts_in(&harness, align_rect), vec!["End"]);

        // Keyboard/controller verb stepping cycles every Edge and Align option
        // while keeping persisted values lowercase and rendered labels Title Case.
        crate::journey::goto_stop(&mut harness, edge_stop);
        for &(raw, display) in BAR_EDGE_OPTIONS {
            crate::journey::step(&mut harness, 1);
            assert_eq!(
                harness.state().model["bars"][0]["edge"],
                serde_json::json!(raw)
            );
            assert_eq!(
                painted_texts_in(&harness, edge_rect),
                vec![display],
                "Edge stop should display {display:?} for raw {raw:?}"
            );
        }
        crate::journey::key(&mut harness, egui::Key::Escape);
        crate::journey::goto_stop(&mut harness, align_stop);
        for &(raw, display) in BAR_ALIGN_OPTIONS {
            crate::journey::step(&mut harness, 1);
            assert_eq!(
                harness.state().model["bars"][0]["align"],
                serde_json::json!(raw)
            );
            assert_eq!(
                painted_texts_in(&harness, align_rect),
                vec![display],
                "Align stop should display {display:?} for raw {raw:?}"
            );
        }
    }
}
