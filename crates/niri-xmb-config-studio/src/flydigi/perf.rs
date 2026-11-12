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

/// Counts requests at the same read boundary as USB, with captured bytes.
/// This models request count and stable-read sleeps, not USB transfer latency.
struct CountingReader {
    requests: [usize; 3],
}
impl super::ConfigReader for CountingReader {
    fn identify(&mut self) -> anyhow::Result<niri_xmb::flydigi::protocol::DeviceInfo> {
        self.requests[0] += 1;
        Ok(niri_xmb::flydigi::protocol::DeviceInfo {
            device_id: 85,
            uid: [0; 4],
            firmware_major: 0x69,
            firmware_minor: 0x33,
            battery: 4,
            cpu_type: 0,
            connect_type: 0,
            motion: false,
            selected_profile: 3,
        })
    }
    fn read_config(&mut self, slot: u8) -> anyhow::Result<Vec<u8>> {
        self.requests[1] += 1;
        Ok(super::fixture::config(usize::from(slot))
            .map_err(anyhow::Error::msg)?
            .raw()
            .to_vec())
    }
    fn read_led_config(&mut self, _slot: u8) -> anyhow::Result<Vec<u8>> {
        self.requests[2] += 1;
        Ok(super::fixture::led()
            .map_err(anyhow::Error::msg)?
            .raw()
            .to_vec())
    }
}

#[test]
#[ignore = "fixture transaction measurement"]
fn measure_flydigi_transactions() {
    let mut reader = CountingReader { requests: [0; 3] };
    // Replay the request sequence in 5476848's refresh/load helpers. The
    // packet collector benchmark separately measures the original tail waits.
    super::ConfigReader::identify(&mut reader).unwrap();
    for slot in 0..4 {
        super::ConfigReader::read_config(&mut reader, slot).unwrap();
    }
    super::read_profile(&mut reader, 0).unwrap();
    super::read_lighting(&mut reader, 0).unwrap();
    assert_eq!(reader.requests, [1, 6, 2]);
    println!(
        "baseline open request sequence replay {:?}",
        reader.requests
    );
    reader.requests = [0; 3];
    super::ConfigReader::identify(&mut reader).unwrap();
    for slot in 0..4 {
        super::ConfigReader::read_config(&mut reader, slot).unwrap();
    }
    assert_eq!(reader.requests, [1, 4, 0]);
    println!(
        "baseline Refresh request sequence replay {:?}",
        reader.requests
    );
    reader.requests = [0; 3];
    let start = Instant::now();
    let summary = super::read_summary(&mut reader).unwrap();
    let config = super::read_profile(&mut reader, usize::from(summary.active)).unwrap();
    let profile_ms = start.elapsed().as_secs_f64() * 1000.0;
    let led = super::read_lighting(&mut reader, usize::from(summary.active)).unwrap();
    assert_eq!(config, super::fixture::config(3).unwrap());
    assert_eq!(led, super::fixture::led().unwrap());
    println!(
        "page open [identify, profile, LED] requests {:?}; profile ready {profile_ms:.3} ms, lighting ready {:.3} ms (fake USB, stable-read sleeps included)",
        reader.requests,
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(reader.requests, [1, 2, 2]);
    reader.requests = [0; 3];
    super::read_summary(&mut reader).unwrap();
    println!("Refresh requests {:?}", reader.requests);
    assert_eq!(reader.requests, [1, 0, 0]);
    reader.requests = [0; 3];
    super::read_profile(&mut reader, 1).unwrap();
    super::read_lighting(&mut reader, 1).unwrap();
    println!(
        "Read Slot / uncached slot switch requests {:?}",
        reader.requests
    );
    assert_eq!(reader.requests, [0, 2, 2]);
}
