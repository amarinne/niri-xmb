//! Headless render of the studio window for UI review. Ignored by default;
//! run it explicitly, for example:
//!
//! ```sh
//! SHOT_TAB=pedals SHOT_SEL=RT SHOT_OUT=/tmp/pedals.png \
//!   cargo test -p niri-xmb-config-studio render_studio_png -- --ignored
//! ```
//!
//! Optional variables: `SHOT_CONFIG` (default: the example config),
//! `SHOT_W`/`SHOT_H` (window size, default 1440x920), `SHOT_PPP` (scale),
//! `SHOT_TAB` (bindings | analog | pedals | diagnostics | device),
//! `SHOT_SEL` (control id such as `L STICK` or `RT`), `SHOT_TEMPLATE`
//! (xbox | ds4 | switch), `SHOT_SECTION` (controller | popup),
//! `SHOT_POPUP_TAB` (theme | panel | behavior | bars), `SHOT_SYNC` (0 | 1), `SHOT_HOT` (any value: Hot save mode), `SHOT_CHANGES` (any value: edit a few
//! keys and open the Changes popover), and
//! `SHOT_NIRI_XMB` (daemon binary that loads the config; default: the
//! installed one, which may predate the validator under test).
//! It never starts a window, so a running studio is left alone.

use super::pods::copy_pointer_response_to_scroll;
use super::{AnalogView, ControllerTab, Template};
use crate::model::default_niri_xmb;
use crate::{PopupTab, Section, StudioApp};
use eframe::egui;
use egui_kittest::Harness;
use std::path::PathBuf;

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

#[test]
#[ignore = "renders a PNG for manual review"]
fn render_studio_png() {
    let example = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../config/niri-xmb.toml.example"
    );
    let out = env_or("SHOT_OUT", "/tmp/niri-xmb-studio.png");
    let config = PathBuf::from(env_or("SHOT_CONFIG", example));
    let niri_xmb = PathBuf::from(env_or("SHOT_NIRI_XMB", &default_niri_xmb()));
    let size = [
        env_or("SHOT_W", "1440").parse().expect("SHOT_W"),
        env_or("SHOT_H", "920").parse().expect("SHOT_H"),
    ];
    let mut harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(env_or("SHOT_PPP", "1").parse().expect("SHOT_PPP"))
        .wgpu()
        .build_eframe(|cc| StudioApp::new(cc, config, niri_xmb));
    harness.step();
    let app = harness.state_mut();
    app.section = match env_or("SHOT_SECTION", "controller").as_str() {
        "popup" => Section::Popup,
        _ => Section::Controller,
    };
    if app.section == Section::Popup {
        app.popup_tab = match env_or("SHOT_POPUP_TAB", "theme").as_str() {
            "panel" => PopupTab::PanelPlacements,
            "behavior" => PopupTab::BehaviorPeekAnimation,
            "bars" => PopupTab::Bars,
            _ => PopupTab::Theme,
        };
    }
    app.controller_tab = match env_or("SHOT_TAB", "bindings").as_str() {
        "analog" | "pedals" | "accel" => ControllerTab::Analog,
        "diagnostics" => ControllerTab::Diagnostics,
        "device" => ControllerTab::Device,
        _ => ControllerTab::Bindings,
    };
    app.analog_view = match env_or("SHOT_TAB", "bindings").as_str() {
        "pedals" | "accel" => AnalogView::Acceleration,
        _ => AnalogView::Stick,
    };
    app.template = match env_or("SHOT_TEMPLATE", "xbox").as_str() {
        "ds4" => Template::Ds4,
        "switch" => Template::Switch,
        _ => Template::Xbox,
    };
    if std::env::var_os("SHOT_SEL").is_none() {
        app.selected = app.template.default_control();
    }
    if let Ok(selected) = std::env::var("SHOT_SEL") {
        app.selected = Box::leak(selected.into_boxed_str());
    }
    if let Ok(sync) = std::env::var("SHOT_SYNC") {
        let synced = sync == "1";
        if synced {
            copy_pointer_response_to_scroll(&mut harness.state_mut().model);
        }
        let id = egui::Id::new((
            "analog-sync",
            harness.state().sha256.clone(),
            harness.state().ui_epoch,
        ));
        harness.ctx.data_mut(|data| data.insert_temp(id, synced));
    }
    if std::env::var_os("SHOT_CHANGES").is_some() {
        let app = harness.state_mut();
        app.model["gamepad"]["navi"]["pointer"]["scroll_invert_x"] = serde_json::json!(true);
        app.model["gamepad"]["navi"]["pointer"]["scroll_deadzone"] = serde_json::json!(0.1);
        app.model["popup"]["width"] = serde_json::json!("32%");
        app.model["peek"]["enabled"] = serde_json::json!(false);
        app.show_changes = true;
    }
    if std::env::var_os("SHOT_HOT").is_some() {
        harness.state_mut().hot_save = true;
    }
    for _ in 0..6 {
        harness.step();
    }
    let image = harness.render().expect("render");
    image.save(&out).expect("save png");
}
