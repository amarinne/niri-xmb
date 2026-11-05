//! Offline rendering uses the same configuration and popup renderer as the UI.
use crate::config::Config;
use anyhow::{Context, Result};
use niri_xmb::glass::Backdrop;
use niri_xmb::model::Snapshot;
use niri_xmb::preview::{PopupPreview, snapshot_from_json};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

fn backdrop_for(snapshot: &Snapshot, pixels: &Arc<tiny_skia::Pixmap>) -> Vec<(String, Backdrop)> {
    snapshot
        .outputs
        .iter()
        .map(|(name, output)| {
            (
                name.clone(),
                Backdrop {
                    pixels: Arc::clone(pixels),
                    revision: 1,
                    resolution: pixels.width() as f32 / output.width.max(1) as f32,
                },
            )
        })
        .collect()
}

pub fn render(
    config: &Config,
    snapshot: &Path,
    background: Option<&Path>,
    out: &Path,
    scale: u32,
) -> Result<()> {
    let value = serde_json::from_slice(&std::fs::read(snapshot)?)?;
    let snapshot = snapshot_from_json(&value).context("invalid popup snapshot")?;
    if config.style.compositor_glass() {
        println!(
            "note: offline preview stands in for compositor blur with the CPU glass material over the supplied background"
        );
    }
    let mut renderer = PopupPreview::new();
    renderer.set_scale(scale);
    if let Some(path) = background {
        let pixels =
            Arc::new(tiny_skia::Pixmap::load_png(path).context("failed to read background PNG")?);
        for (output, backdrop) in backdrop_for(&snapshot, &pixels) {
            renderer.set_backdrop(output, backdrop);
        }
    }
    let frame = renderer
        .render(config, &snapshot, None)
        .context("snapshot has no renderable output")?;
    tiny_skia::Pixmap::from_vec(
        frame.rgba,
        tiny_skia::IntSize::from_wh(frame.width, frame.height).context("invalid frame size")?,
    )
    .context("invalid popup pixels")?
    .save_png(out)?;
    println!("popup rendered: {}", out.display());
    Ok(())
}

/// Compare frame cost with glass off, cached, and rebuilt every frame.
///
/// The daemon rebuilds a glass tile only when the approved backdrop revision,
/// panel geometry, theme, or tint changes, and coalesces refreshes to
/// `glass_refresh_hz`. "cached" is a still desktop, "refreshed" is a moving
/// desktop with that throttle, and "unthrottled" is the worst case.
pub fn bench(
    config: &Config,
    snapshot: &Path,
    background: &Path,
    iterations: u32,
    scale: u32,
) -> Result<()> {
    let value = serde_json::from_slice(&std::fs::read(snapshot)?)?;
    let snapshot = snapshot_from_json(&value).context("invalid popup snapshot")?;
    let pixels =
        Arc::new(tiny_skia::Pixmap::load_png(background).context("failed to read background PNG")?);
    let outputs = backdrop_for(&snapshot, &pixels);
    let iterations = iterations.max(1);

    let mut rows = Vec::new();
    for (name, glass, refresh, unthrottled) in [
        ("solid (glass off)", false, false, false),
        ("glass cached", true, false, false),
        ("glass refreshed", true, true, false),
        ("glass unthrottled", true, true, true),
    ] {
        let mut run = config.clone();
        run.animation.enabled = false;
        run.style.glass_enabled = glass;
        if unthrottled {
            run.style.glass_refresh_hz = 0.0;
        }
        let mut preview = PopupPreview::new();
        preview.set_scale(scale);
        let mut revision = 1;
        for (output, backdrop) in &outputs {
            preview.set_backdrop(
                output.clone(),
                Backdrop {
                    revision,
                    ..backdrop.clone()
                },
            );
        }
        preview
            .render(&run, &snapshot, None)
            .context("snapshot has no renderable output")?;
        let mut samples = Vec::with_capacity(iterations as usize);
        for _ in 0..iterations {
            if refresh {
                revision += 1;
                for (output, backdrop) in &outputs {
                    preview.set_backdrop(
                        output.clone(),
                        Backdrop {
                            revision,
                            ..backdrop.clone()
                        },
                    );
                }
            }
            let started = Instant::now();
            preview
                .render(&run, &snapshot, None)
                .context("snapshot has no renderable output")?;
            samples.push(started.elapsed().as_secs_f64() * 1e3);
        }
        samples.sort_by(f64::total_cmp);
        let stats = preview.glass_stats();
        rows.push(Row {
            name,
            median: samples[samples.len() / 2],
            max: samples[samples.len() - 1],
            builds: stats.builds,
            tile_ms: stats.mean_micros() / 1e3,
        });
    }

    let solid = rows[0].median;
    println!("Popup frame cost at {scale}x, {iterations} frames per mode (milliseconds):");
    println!(
        "{:<18} {:>9} {:>9} {:>8} {:>13}",
        "mode", "median", "max", "tiles", "tile mean"
    );
    for row in &rows {
        println!(
            "{:<18} {:>9.2} {:>9.2} {:>8} {:>13.2}",
            row.name, row.median, row.max, row.builds, row.tile_ms
        );
    }
    println!(
        "overhead vs solid: cached {:+.2}, refreshed {:+.2}, unthrottled {:+.2} ms/frame",
        rows[1].median - solid,
        rows[2].median - solid,
        rows[3].median - solid
    );
    let (decode_ms, decode_size) = capture_decode_cost(2880, 1800);
    println!(
        "capture decode: {decode_ms:.2} ms for {decode_size} (event loop, throttled with capture)"
    );
    Ok(())
}

/// Time one full-output capture decode, the work that runs when a frame
/// arrives. It is intentionally outside the frame loop and throttled.
fn capture_decode_cost(w: u32, h: u32) -> (f64, String) {
    let mut bytes = vec![0u8; (w * 4 * h) as usize];
    for (y, row) in bytes.chunks_exact_mut(w as usize * 4).enumerate() {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = ((x + y) & 0xff) as u32;
            pixel.copy_from_slice(&(v << 16 | v << 8 | v).to_ne_bytes());
        }
    }
    let mut total = 0.0;
    let mut size = (0, 0);
    for _ in 0..10 {
        let started = Instant::now();
        let image = crate::wayland::backdrop::decode(&bytes, w, h, w * 4, false).expect("decode");
        total += started.elapsed().as_secs_f64() * 1e3;
        size = (image.width(), image.height());
    }
    (total / 10.0, format!("{}x{}", size.0, size.1))
}

struct Row {
    name: &'static str,
    median: f64,
    max: f64,
    builds: u64,
    tile_ms: f64,
}
