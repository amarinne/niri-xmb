//! Optional live capture on the surface connection: self-exclusion prevents feedback.
use super::*;
use niri_xmb::glass::Backdrop;
use smithay_client_toolkit::shm::raw::RawPool;
use wayland_client::{
    Dispatch, WEnum,
    globals::GlobalList,
    protocol::{wl_buffer, wl_shm},
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

mod protocol {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    use wayland_client::{self, backend as wayland_backend};
    use wayland_protocols_wlr::screencopy::v1::client::*;
    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        use wayland_protocols_wlr::screencopy::v1::client::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../protocols/niri-screencopy-backdrop-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("../../protocols/niri-screencopy-backdrop-v1.xml");
}
use protocol::niri_screencopy_backdrop_v1::NiriScreencopyBackdropV1;

pub(super) struct Captures {
    managers: HashMap<String, ZwlrScreencopyManagerV1>,
    extension: NiriScreencopyBackdropV1,
    pending: HashMap<String, Pending>,
    completed: HashMap<String, Backdrop>,
    revision: u64,
    failed: bool,
    invalidated: std::collections::HashSet<String>,
}
struct Pending {
    frame: ZwlrScreencopyFrameV1,
    pool: Option<RawPool>,
    buffer: Option<wl_buffer::WlBuffer>,
    width: u32,
    height: u32,
    stride: u32,
    flipped: bool,
    complete: bool,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.frame.destroy();
        if let Some(buffer) = self.buffer.take() {
            buffer.destroy();
        }
    }
}
impl Captures {
    pub(super) fn invalidate(&mut self, output: &str) {
        self.invalidated.insert(output.to_owned());
        self.pending.remove(output);
        self.completed.remove(output);
        if let Some(manager) = self.managers.remove(output) {
            manager.destroy();
        }
    }
    pub(super) fn bind(globals: &GlobalList, qh: &QueueHandle<WaylandState>) -> Option<Self> {
        // Never fall back to ordinary capture: that includes our popup.
        let extension = globals
            .bind::<NiriScreencopyBackdropV1, _, _>(qh, 1..=1, ())
            .ok()?;
        Some(Self {
            managers: HashMap::new(),
            extension,
            pending: HashMap::new(),
            completed: HashMap::new(),
            revision: 0,
            failed: false,
            invalidated: Default::default(),
        })
    }
}
impl Drop for Captures {
    fn drop(&mut self) {
        self.pending.clear();
        for (_, manager) in self.managers.drain() {
            manager.destroy();
        }
        self.extension.destroy();
    }
}

impl SurfaceManager {
    pub fn invalidated_backdrops(&mut self) -> Vec<String> {
        self.state
            .captures
            .as_mut()
            .map(|captures| captures.invalidated.drain().collect())
            .unwrap_or_default()
    }
    /// Only visible optical popups hold capture buffers. Hide/disable releases them.
    pub fn backdrops_available(&self) -> bool {
        self.state
            .captures
            .as_ref()
            .is_some_and(|captures| !captures.failed)
    }

    pub fn refresh_backdrops(&mut self, enabled: bool) -> Vec<(String, Backdrop)> {
        let Some(captures) = self.state.captures.as_mut() else {
            return Vec::new();
        };
        let wanted: HashMap<_, _> =
            self.state
                .surfaces
                .iter()
                .filter(|s| enabled && s.visible && s.kind == SurfaceKind::Popup)
                .filter_map(|s| {
                    self.state
                        .outputs
                        .values()
                        .find(|o| {
                            o.name == s.output
                                && self.state.output_state.info(&o.output).is_some_and(|info| {
                                    info.transform == wl_output::Transform::Normal
                                })
                        })
                        .map(|o| (s.output.clone(), o.output.clone()))
                })
                .collect();
        captures.invalidated.extend(
            captures
                .pending
                .keys()
                .filter(|name| !wanted.contains_key(*name))
                .cloned(),
        );
        captures.pending.retain(|name, _| wanted.contains_key(name));
        captures
            .completed
            .retain(|name, _| wanted.contains_key(name));
        captures.managers.retain(|name, manager| {
            let keep = wanted.contains_key(name);
            if !keep {
                manager.destroy();
            }
            keep
        });
        if captures.failed {
            captures.pending.clear();
            captures.completed.clear();
            for (_, manager) in captures.managers.drain() {
                manager.destroy();
            }
            return Vec::new();
        }
        let frames = captures.completed.drain().collect();
        if !captures.failed {
            for (name, output) in wanted {
                let needs = captures.pending.get(&name).is_none_or(|p| p.complete);
                if needs {
                    let first = !captures.pending.contains_key(&name);
                    let old = captures.pending.remove(&name);
                    if !captures.managers.contains_key(&name) {
                        let Ok(manager) = self
                            .state
                            .registry
                            .bind_one::<ZwlrScreencopyManagerV1, _, _>(
                                &self.queue.handle(),
                                3..=3,
                                (),
                            )
                        else {
                            captures.failed = true;
                            break;
                        };
                        captures.extension.exclude_own_surfaces(&manager);
                        captures.managers.insert(name.clone(), manager);
                    }
                    let frame = captures.managers[&name].capture_output(
                        0,
                        &output,
                        &self.queue.handle(),
                        (name.clone(), first),
                    );
                    let mut next = Pending {
                        frame,
                        pool: None,
                        buffer: None,
                        width: 0,
                        height: 0,
                        stride: 0,
                        flipped: false,
                        complete: false,
                    };
                    if let Some(mut previous) = old {
                        next.pool = previous.pool.take();
                        next.buffer = previous.buffer.take();
                        next.width = previous.width;
                        next.height = previous.height;
                        next.stride = previous.stride;
                    }
                    captures.pending.insert(name, next);
                }
            }
        }
        if captures.failed {
            captures.pending.clear();
            captures.completed.clear();
            for (_, manager) in captures.managers.drain() {
                manager.destroy();
            }
            return Vec::new();
        }
        frames
    }
}
impl Dispatch<ZwlrScreencopyFrameV1, (String, bool)> for WaylandState {
    fn event(
        state: &mut Self,
        frame: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        data: &(String, bool),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let Some(captures) = state.captures.as_mut() else {
            return;
        };
        let Some(pending) = captures
            .pending
            .get_mut(&data.0)
            .filter(|p| p.frame == *frame)
        else {
            return;
        };
        match event {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format: WEnum::Value(wl_shm::Format::Xrgb8888),
                width,
                height,
                stride,
            } => {
                let len = (stride as usize).checked_mul(height as usize);
                if width == 0
                    || height == 0
                    || width > 16384
                    || height > 16384
                    || stride != width.saturating_mul(4)
                    || len.is_none_or(|len| len > 128 * 1024 * 1024)
                {
                    captures.failed = true;
                    return;
                }
                if pending.width == width
                    && pending.height == height
                    && pending.stride == stride
                    && pending.buffer.is_some()
                {
                    return;
                }
                if let Some(buffer) = pending.buffer.take() {
                    buffer.destroy();
                }
                match RawPool::new(len.unwrap(), &state.shm) {
                    Ok(mut pool) => {
                        pending.buffer = Some(pool.create_buffer(
                            0,
                            width as i32,
                            height as i32,
                            stride as i32,
                            wl_shm::Format::Xrgb8888,
                            (),
                            qh,
                        ));
                        pending.pool = Some(pool);
                        pending.width = width;
                        pending.height = height;
                        pending.stride = stride;
                    }
                    Err(error) => {
                        tracing::warn!(%error,"glass backdrop allocation failed");
                        captures.failed = true;
                    }
                }
            }
            zwlr_screencopy_frame_v1::Event::BufferDone => {
                if let Some(buffer) = &pending.buffer {
                    if data.1 {
                        frame.copy(buffer);
                    } else {
                        frame.copy_with_damage(buffer);
                    }
                } else {
                    captures.failed = true;
                }
            }
            zwlr_screencopy_frame_v1::Event::Flags {
                flags: WEnum::Value(flags),
            } => pending.flipped = flags.contains(zwlr_screencopy_frame_v1::Flags::YInvert),
            zwlr_screencopy_frame_v1::Event::Ready { .. } => {
                if let Some(pool) = &mut pending.pool
                    && let Some(pixels) = decode(
                        pool.mmap(),
                        pending.width,
                        pending.height,
                        pending.stride,
                        pending.flipped,
                    )
                {
                    captures.revision = captures.revision.wrapping_add(1);
                    captures.completed.insert(
                        data.0.clone(),
                        Backdrop {
                            pixels: Arc::new(pixels),
                            revision: captures.revision,
                        },
                    );
                }
                pending.complete = true;
            }
            zwlr_screencopy_frame_v1::Event::Failed => {
                captures.failed = true;
                captures.completed.clear();
                tracing::warn!("glass backdrop capture failed; using solid material");
            }
            _ => {}
        }
    }
}
fn decode(bytes: &[u8], w: u32, h: u32, stride: u32, flipped: bool) -> Option<tiny_skia::Pixmap> {
    let mut pixels = tiny_skia::Pixmap::new(w, h)?;
    for y in 0..h {
        let sy = if flipped { h - 1 - y } else { y };
        for x in 0..w {
            let at = (sy * stride + x * 4) as usize;
            let data = bytes.get(at..at + 4)?;
            let rgb = u32::from_ne_bytes(data.try_into().ok()?);
            let dst = ((y * w + x) * 4) as usize;
            pixels.data_mut()[dst..dst + 4].copy_from_slice(&[
                (rgb >> 16) as u8,
                (rgb >> 8) as u8,
                rgb as u8,
                255,
            ]);
        }
    }
    Some(pixels)
}
wayland_client::delegate_noop!(WaylandState: ignore ZwlrScreencopyManagerV1);
wayland_client::delegate_noop!(WaylandState: ignore NiriScreencopyBackdropV1);
wayland_client::delegate_noop!(WaylandState: ignore wl_buffer::WlBuffer);

#[cfg(test)]
mod tests {
    use super::decode;
    #[test]
    fn capture_pixels_handle_native_xrgb_and_vertical_flip() {
        let bytes: Vec<u8> = [0x00112233u32, 0x00445566]
            .into_iter()
            .flat_map(u32::to_ne_bytes)
            .collect();
        let image = decode(&bytes, 1, 2, 4, true).unwrap();
        assert_eq!(
            image.data(),
            &[0x44, 0x55, 0x66, 255, 0x11, 0x22, 0x33, 255]
        );
        assert!(decode(&bytes[..3], 1, 2, 4, false).is_none());
    }
}
