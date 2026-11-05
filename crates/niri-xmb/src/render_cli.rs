//! Offline rendering uses the same configuration and popup renderer as the UI.
use crate::config::Config;
use anyhow::{Context, Result};
use niri_xmb::glass::Backdrop;
use niri_xmb::preview::{PopupPreview, snapshot_from_json};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

pub fn render(
    config: &Config,
    snapshot: &Path,
    background: Option<&Path>,
    out: &Path,
) -> Result<()> {
    let value = serde_json::from_slice(&std::fs::read(snapshot)?)?;
    let snapshot = snapshot_from_json(&value).context("invalid popup snapshot")?;
    let mut renderer = PopupPreview::new();
    if let Some(path) = background {
        let pixels =
            Arc::new(tiny_skia::Pixmap::load_png(path).context("failed to read background PNG")?);
        for output in snapshot.outputs.keys() {
            renderer.set_backdrop(
                output.clone(),
                Backdrop {
                    pixels: Arc::clone(&pixels),
                    revision: 1,
                },
            );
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
/// The daemon only rebuilds a glass tile when the approved backdrop revision,
/// panel geometry, theme, or tint changes. "cached" is the steady state while
/// the desktop is still; "refreshed" is a moving backdrop (video, scroll).
pub fn bench(config: &Config, snapshot: &Path, background: &Path, iterations: u32) -> Result<()> {
    let value = serde_json::from_slice(&std::fs::read(snapshot)?)?;
    let snapshot = snapshot_from_json(&value).context("invalid popup snapshot")?;
    let pixels =
        Arc::new(tiny_skia::Pixmap::load_png(background).context("failed to read background PNG")?);
    let outputs = snapshot.outputs.keys().cloned().collect::<Vec<_>>();
    let iterations = iterations.max(1);

    let mut rows = Vec::new();
    for (name, glass, refresh) in [
        ("solid (glass off)", false, false),
        ("glass cached", true, false),
        ("glass refreshed", true, true),
    ] {
        let mut run = config.clone();
        run.animation.enabled = false;
        run.style.glass_enabled = glass;
        let mut preview = PopupPreview::new();
        let mut revision = 1;
        for output in &outputs {
            preview.set_backdrop(
                output.clone(),
                Backdrop {
                    pixels: Arc::clone(&pixels),
                    revision,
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
                for output in &outputs {
                    preview.set_backdrop(
                        output.clone(),
                        Backdrop {
                            pixels: Arc::clone(&pixels),
                            revision,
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
    println!("Popup frame cost, {iterations} frames per mode (milliseconds):");
    println!(
        "{:<18} {:>9} {:>9} {:>8} {:>13}",
        "mode", "median", "max", "tiles", "tile median"
    );
    for row in &rows {
        println!(
            "{:<18} {:>9.2} {:>9.2} {:>8} {:>13.2}",
            row.name, row.median, row.max, row.builds, row.tile_ms
        );
    }
    println!(
        "overhead vs solid: cached {:+.2} ms/frame, refreshed {:+.2} ms/frame",
        rows[1].median - solid,
        rows[2].median - solid
    );
    Ok(())
}

struct Row {
    name: &'static str,
    median: f64,
    max: f64,
    builds: u64,
    tile_ms: f64,
}
