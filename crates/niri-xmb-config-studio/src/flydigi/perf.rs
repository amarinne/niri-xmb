//! Repeatable CPU-only page measurement. No USB or live daemon is used.
use super::{
    Page,
    fixture::{FixtureOptions, FixtureState},
};
use eframe::egui;
use std::time::Instant;

#[test]
#[ignore = "fixture performance measurement"]
fn measure_flydigi_frames() {
    for state in [FixtureState::Idle, FixtureState::Dirty, FixtureState::Busy] {
        let mut page = Page::fixture(FixtureOptions {
            state,
            slot: 0,
            focus: Some("all".to_string()),
        });
        let ctx = egui::Context::default();
        let mut samples = Vec::new();
        for frame in 0..220 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1920.0, 1080.0),
                )),
                time: Some(frame as f64 / 60.0),
                ..Default::default()
            };
            let start = Instant::now();
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| page.show(ui, false));
            });
            std::hint::black_box(output);
            if frame >= 20 {
                samples.push(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
        samples.sort_by(f64::total_cmp);
        println!(
            "FlyDigi {state:?}, 200 warmed frames: median {:.3} ms, p95 {:.3} ms, range {:.3}..{:.3} ms",
            samples[100], samples[190], samples[0], samples[199]
        );
        assert!(page.config.is_some());
    }
}
