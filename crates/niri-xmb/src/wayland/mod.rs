//! Multi-output wlr-layer-shell surfaces for the niri-xmb bar and popup.

mod panels;
mod shm;
mod wheel;

use crate::config::{Align, BarConfig, Edge};
use anyhow::{Context, Result};
use crossbeam_channel::Sender;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RepeatInfo},
        pointer::{
            AxisScroll, CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec,
            ThemedPointer,
        },
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler,
            LayerSurface as SctLayerSurface, LayerSurfaceConfigure,
        },
    },
    shm::{
        Shm, ShmHandler,
        slot::{Buffer, SlotPool},
    },
};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use wayland_client::{
    Connection, EventQueue, Proxy, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_region, wl_seat, wl_shm, wl_surface},
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

pub use niri_xmb::surface::{DamageRect, PopupInput, SurfaceInfo, SurfaceKind};
pub(crate) use wheel::{AxisFrame, ScrollSource};
#[cfg(test)]
pub(crate) use wheel::{CONTINUOUS_STEP_THRESHOLD, WheelStepAccumulator};
pub use wheel::{ScrollAxis, ScrollTarget};

#[cfg(test)]
pub(crate) use self::shm::copy_rgba_to_argb8888_region;
#[cfg(not(test))]
use self::shm::copy_rgba_to_argb8888_region;
use self::shm::presentation_damage;
use self::wheel::{WheelStepAccumulators, scroll_source};
use crate::wake::WakePipe;

struct SurfaceBuffer {
    buffer: Buffer,
    width: u32,
    height: u32,
    content: Option<DamageRect>,
    /// True when this buffer was allocated from a pool that previously freed
    /// slots, so bytes outside `content` may hold stale pixels from an earlier
    /// size or scale until a full-surface copy overwrites them once.
    needs_full_copy: bool,
}

#[derive(Debug, Clone)]
pub enum UiEventKind {
    Enter,
    Leave,
    Motion,
    Press {
        button: u32,
    },
    Release {
        button: u32,
    },
    /// One or more complete wheel steps. High-resolution packet values are
    /// accumulated before this event reaches the UI.
    Scroll {
        axis: ScrollAxis,
        steps: i32,
        target: ScrollTarget,
    },
    Key {
        keysym: u32,
    },
}

#[derive(Debug, Clone)]
pub struct UiEvent {
    pub surface_id: usize,
    pub kind: SurfaceKind,
    pub output: String,
    pub x: f64,
    pub y: f64,
    pub global_x: f64,
    pub global_y: f64,
    pub event: UiEventKind,
}

#[derive(Debug, Clone)]
enum SurfaceSpecKind {
    Bar { index: usize, config: BarConfig },
    Popup,
}

#[derive(Debug, Clone)]
struct SurfaceSpec {
    output: String,
    kind: SurfaceSpecKind,
}

/// Keep one dormant popup surface specification for every known output.
///
/// Virtual outputs can appear after the daemon starts. The specification must
/// be added when Wayland reports the output so `sync_surfaces` can create the
/// layer surface without a daemon restart.
fn ensure_popup_spec(specs: &mut Vec<SurfaceSpec>, output: &str) -> bool {
    if specs
        .iter()
        .any(|spec| spec.output == output && matches!(&spec.kind, SurfaceSpecKind::Popup))
    {
        return false;
    }
    specs.push(SurfaceSpec {
        output: output.to_string(),
        kind: SurfaceSpecKind::Popup,
    });
    true
}

/// Add a default bar specification for a hotplugged output when automatic bars
/// are active and no bar spec already targets that connector.
fn ensure_auto_bar_spec(specs: &mut Vec<SurfaceSpec>, output: &str, auto_bars: bool) -> bool {
    if !auto_bars {
        return false;
    }
    if specs
        .iter()
        .any(|spec| spec.output == output && matches!(&spec.kind, SurfaceSpecKind::Bar { .. }))
    {
        return false;
    }
    let next_index = specs
        .iter()
        .filter_map(|spec| match &spec.kind {
            SurfaceSpecKind::Bar { index, .. } => Some(*index + 1),
            SurfaceSpecKind::Popup => None,
        })
        .max()
        .unwrap_or(0);
    specs.push(SurfaceSpec {
        output: output.to_string(),
        kind: SurfaceSpecKind::Bar {
            index: next_index,
            config: BarConfig {
                output: output.to_string(),
                ..BarConfig::default()
            },
        },
    });
    true
}

/// Bars whose layer surface the compositor closed, by output and bar index.
///
/// Niri closes every layer surface of an output it is removing, and closes a
/// new one on that output at once. Recreating the bar on each dispatch would
/// loop until the output is gone, so a closed bar waits for the next event
/// about its output.
#[derive(Default)]
struct ClosedBars(HashSet<(String, usize)>);

impl ClosedBars {
    fn close(&mut self, output: &str, kind: SurfaceKind) {
        if let SurfaceKind::Bar(index) = kind {
            self.0.insert((output.to_string(), index));
        }
    }

    fn contains(&self, spec: &SurfaceSpec) -> bool {
        matches!(
            &spec.kind,
            SurfaceSpecKind::Bar { index, .. } if self.0.contains(&(spec.output.clone(), *index))
        )
    }

    fn output_changed(&mut self, output: &str) {
        self.0.retain(|(closed, _)| closed != output);
    }
}

fn sync_bar_specs(specs: &[SurfaceSpec], bars: &mut Vec<BarConfig>) {
    for spec in specs {
        let SurfaceSpecKind::Bar { index, config } = &spec.kind else {
            continue;
        };
        if *index == bars.len() {
            bars.push(config.clone());
        } else if *index > bars.len() {
            bars.resize_with(*index + 1, BarConfig::default);
            bars[*index] = config.clone();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaylandIoDisposition {
    Transient,
    Fatal,
}

fn classify_wayland_error(error: &wayland_client::backend::WaylandError) -> WaylandIoDisposition {
    match error {
        wayland_client::backend::WaylandError::Io(io_err)
            if matches!(
                io_err.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
            ) =>
        {
            WaylandIoDisposition::Transient
        }
        _ => WaylandIoDisposition::Fatal,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PollDisposition {
    Idle,
    Read,
    ReadThenHangup,
    Hangup,
}

fn wayland_poll_events(flush_pending: bool) -> rustix::event::PollFlags {
    use rustix::event::PollFlags;
    if flush_pending {
        PollFlags::IN | PollFlags::OUT
    } else {
        PollFlags::IN
    }
}

fn surface_needs_redraw(visible: bool, configured: bool, needs_full_redraw: bool) -> bool {
    visible && configured && needs_full_redraw
}

fn buffer_copy_damage(
    device_width: u32,
    device_height: u32,
    buffer_content: Option<DamageRect>,
    display_damage: DamageRect,
    needs_full_copy: bool,
) -> DamageRect {
    if needs_full_copy {
        return DamageRect {
            x: 0,
            y: 0,
            width: device_width,
            height: device_height,
        };
    }
    buffer_content.map_or(display_damage, |content| content.union(display_damage))
}

fn classify_wayland_poll(revents: rustix::event::PollFlags) -> PollDisposition {
    use rustix::event::PollFlags;
    let has_in = revents.contains(PollFlags::IN);
    let has_err = revents.intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL);
    match (has_in, has_err) {
        (true, false) => PollDisposition::Read,
        (true, true) => PollDisposition::ReadThenHangup,
        (false, true) => PollDisposition::Hangup,
        (false, false) => PollDisposition::Idle,
    }
}

struct OutputRecord {
    output: wl_output::WlOutput,
    name: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    scale_factor: i32,
}

struct SurfaceEntry {
    id: usize,
    kind: SurfaceKind,
    output: String,
    output_x: i32,
    output_y: i32,
    output_width: i32,
    output_height: i32,
    layer_surface: Option<SctLayerSurface>,
    pool: SlotPool,
    width: u32,
    height: u32,
    configured: bool,
    visible: bool,
    input: PopupInput,
    /// Whether pointer input covers the whole output so manual mode can see
    /// clicks outside its panel. This is independent of keyboard focus.
    capture_outside: bool,
    input_rect: Option<DamageRect>,
    frame_ready: bool,
    buffers: Vec<SurfaceBuffer>,
    /// Set once any buffer has been released back to `pool`; SCTK `SlotPool`
    /// reuses freed byte ranges without zeroing them, so subsequent newly
    /// allocated buffers must receive one full-surface copy.
    pool_reused: bool,
    last_damage: Option<DamageRect>,
    scale_factor: i32,
    /// Per-surface `wl_surface.preferred_buffer_scale`, which takes precedence
    /// over `wl_output.scale` until the surface is destroyed or updated again.
    preferred_scale_factor: Option<i32>,
    needs_full_redraw: bool,
}

fn invalidate_surface_resources(surface: &mut SurfaceEntry) {
    if !surface.buffers.is_empty() {
        surface.pool_reused = true;
    }
    surface.buffers.clear();
    surface.last_damage = None;
    surface.input_rect = None;
    surface.needs_full_redraw = true;
}

/// Hide a surface and drop its layer role, which also destroys its
/// `wl_surface`. The SHM pool and buffers stay for a cheap remap.
fn release_layer_role(surface: &mut SurfaceEntry) {
    surface.visible = false;
    surface.input = PopupInput::NONE;
    surface.capture_outside = false;
    surface.input_rect = None;
    surface.configured = false;
    surface.frame_ready = true;
    surface.last_damage = None;
    surface.preferred_scale_factor = None;
    surface.layer_surface.take();
}

fn can_prime_popup_buffer(kind: SurfaceKind, configured: bool, width: u32, height: u32) -> bool {
    kind == SurfaceKind::Popup && configured && width > 0 && height > 0
}

/// Apply a layer-shell configure size with zero-size fallback, returning true
/// when the effective dimensions changed and buffers/redraw state must reset.
fn apply_layer_configure(
    width: &mut u32,
    height: &mut u32,
    configured: &mut bool,
    new_size: (u32, u32),
) -> bool {
    let old_width = *width;
    let old_height = *height;
    let next_width = if new_size.0 > 0 {
        new_size.0
    } else {
        old_width
    };
    let next_height = if new_size.1 > 0 {
        new_size.1
    } else {
        old_height
    };
    *width = next_width;
    *height = next_height;
    *configured = true;
    next_width != old_width || next_height != old_height
}

fn apply_preferred_scale(
    scale_factor: &mut i32,
    preferred_scale_factor: &mut Option<i32>,
    new_factor: i32,
) -> bool {
    let next = new_factor.max(1);
    *preferred_scale_factor = Some(next);
    if *scale_factor == next {
        return false;
    }
    *scale_factor = next;
    true
}

fn apply_output_scale(
    scale_factor: &mut i32,
    preferred_scale_factor: Option<i32>,
    output_scale: i32,
) -> bool {
    let effective = preferred_scale_factor.unwrap_or(output_scale).max(1);
    if *scale_factor == effective {
        return false;
    }
    *scale_factor = effective;
    true
}

/// Pointer and keyboard surface ownership for the seat.
///
/// Kept in one small state machine so surface destruction, layer close, and
/// seat capability removal cannot leave stale focus IDs behind.
#[derive(Default)]
struct SeatFocusState {
    pointer_surface: Option<usize>,
    keyboard_surface: Option<usize>,
}

impl SeatFocusState {
    fn on_pointer_enter(&mut self, surface_id: Option<usize>) {
        self.pointer_surface = surface_id;
    }

    fn on_pointer_leave(&mut self, surface_id: Option<usize>) -> Option<usize> {
        let id = surface_id.or(self.pointer_surface);
        if surface_id.is_none() || self.pointer_surface == surface_id {
            self.pointer_surface = None;
        }
        id
    }

    fn resolve_pointer_surface(&self, surface_id: Option<usize>) -> Option<usize> {
        surface_id.or(self.pointer_surface)
    }

    fn on_keyboard_enter(&mut self, surface_id: Option<usize>) {
        self.keyboard_surface = surface_id;
    }

    fn on_keyboard_leave(&mut self, surface_id: Option<usize>) {
        if surface_id.is_none() || self.keyboard_surface == surface_id {
            self.keyboard_surface = None;
        }
    }

    fn on_surface_removed(&mut self, surface_id: usize) -> bool {
        if self.keyboard_surface == Some(surface_id) {
            self.keyboard_surface = None;
        }
        if self.pointer_surface == Some(surface_id) {
            self.pointer_surface = None;
            true
        } else {
            false
        }
    }

    fn on_pointer_capability_removed(&mut self) -> Option<usize> {
        self.pointer_surface.take()
    }

    fn on_keyboard_capability_removed(&mut self) {
        self.keyboard_surface = None;
    }
}

/// Per-`wl_pointer.frame` axis state. `wl_pointer.axis_source` is defined only
/// for the current pointer frame, so it must never persist across frames.
#[derive(Default)]
struct PointerFrameAxes {
    vertical: AxisFrame,
    horizontal: AxisFrame,
    source: Option<ScrollSource>,
    surface: Option<usize>,
}

impl PointerFrameAxes {
    fn record(
        &mut self,
        surface_id: Option<usize>,
        vertical_scroll: AxisScroll,
        horizontal_scroll: AxisScroll,
        source: Option<wl_pointer::AxisSource>,
    ) {
        if let Some(source) = source {
            self.source = Some(scroll_source(source));
        }
        self.vertical.add(
            vertical_scroll.value120,
            vertical_scroll.discrete,
            vertical_scroll.absolute,
            vertical_scroll.stop,
        );
        self.horizontal.add(
            horizontal_scroll.value120,
            horizontal_scroll.discrete,
            horizontal_scroll.absolute,
            horizontal_scroll.stop,
        );
        self.surface = surface_id.or(self.surface);
    }

    fn is_empty(&self) -> bool {
        self.vertical.is_empty() && self.horizontal.is_empty()
    }

    fn resolve_steps(&self, wheel_steps: &mut WheelStepAccumulators) -> [(ScrollAxis, i32); 2] {
        [
            (
                ScrollAxis::Vertical,
                wheel_steps.steps(ScrollAxis::Vertical, self.vertical, self.source),
            ),
            (
                ScrollAxis::Horizontal,
                wheel_steps.steps(ScrollAxis::Horizontal, self.horizontal, self.source),
            ),
        ]
    }
}

pub struct SurfaceManager {
    queue: EventQueue<WaylandState>,
    state: WaylandState,
}

impl SurfaceManager {
    pub fn new(
        bars: &[BarConfig],
        popup_outputs: &[String],
        auto_bars: bool,
        event_tx: Sender<UiEvent>,
    ) -> Result<Self> {
        let connection = Connection::connect_to_env().context("failed to connect to Wayland")?;
        let (globals, queue) = registry_queue_init::<WaylandState>(&connection)
            .context("failed to initialize Wayland registry")?;
        let qh = queue.handle();

        let compositor = CompositorState::bind(&globals, &qh).context("wl_compositor missing")?;
        let layer_shell = LayerShell::bind(&globals, &qh).context("wlr-layer-shell missing")?;
        let shm = Shm::bind(&globals, &qh).context("wl_shm missing")?;
        let seat_state = SeatState::new(&globals, &qh);
        let virtual_pointer_manager = globals
            .bind::<ZwlrVirtualPointerManagerV1, _, _>(&qh, 1..=2, ())
            .ok();
        let virtual_pointer = virtual_pointer_manager
            .as_ref()
            .map(|manager| manager.create_virtual_pointer(None, &qh, ()));

        let mut specs = Vec::new();
        for (index, config) in bars.iter().cloned().enumerate() {
            specs.push(SurfaceSpec {
                output: config.output.clone(),
                kind: SurfaceSpecKind::Bar { index, config },
            });
        }
        for output in popup_outputs {
            ensure_popup_spec(&mut specs, output);
        }

        let state = WaylandState {
            registry: RegistryState::new(&globals),
            compositor,
            output_state: OutputState::new(&globals, &qh),
            seat_state,
            shm,
            layer_shell,
            specs,
            auto_bars,
            outputs: HashMap::new(),
            surfaces: Vec::new(),
            closed_bars: ClosedBars::default(),
            next_surface_id: 1,
            pointer: None,
            keyboard: None,
            event_tx,
            pointer_x: 0.0,
            pointer_y: 0.0,
            focus: SeatFocusState::default(),
            wheel_steps: WheelStepAccumulators::default(),
            _virtual_pointer_manager: virtual_pointer_manager,
            virtual_pointer,
            started_at: Instant::now(),
        };

        let mut manager = Self { queue, state };
        manager.queue.roundtrip(&mut manager.state)?;
        manager.queue.roundtrip(&mut manager.state)?;
        manager.state.sync_surfaces(&manager.queue.handle());
        // Sizes for the popup buffers come from a configure, so each popup is
        // given its layer role once here and loses it again below.
        for index in 0..manager.state.surfaces.len() {
            manager
                .state
                .map_panel_surface(index, &manager.queue.handle())?;
        }
        manager.queue.roundtrip(&mut manager.state)?;
        manager.prime_popup_buffers()?;
        manager.hide_all_popups()?;
        Ok(manager)
    }

    /// Keep the daemon's bar list aligned with specs added on output hotplug.
    pub fn sync_bars(&self, bars: &mut Vec<BarConfig>) {
        sync_bar_specs(&self.state.specs, bars);
    }

    /// Allocate the two buffers needed by compositor frame pacing before the
    /// first hotkey press. The SHM pages remain untouched until rendered, so
    /// this reserves buffer objects without eagerly faulting full outputs into
    /// resident memory.
    fn prime_popup_buffers(&mut self) -> Result<()> {
        for surface in &mut self.state.surfaces {
            if !can_prime_popup_buffer(
                surface.kind,
                surface.configured,
                surface.width,
                surface.height,
            ) {
                continue;
            }
            while surface.buffers.len() < 2 {
                allocate_surface_buffer(surface)?;
            }
        }
        Ok(())
    }

    pub fn dispatch(&mut self, wake: &WakePipe, timeout: Duration) -> Result<()> {
        let mut flush_pending = false;
        if let Err(error) = self.queue.flush() {
            match classify_wayland_error(&error) {
                WaylandIoDisposition::Transient => {
                    flush_pending = true;
                    tracing::debug!(%error, "Wayland flush deferred");
                }
                WaylandIoDisposition::Fatal => {
                    return Err(error).context("Wayland flush failed");
                }
            }
        }
        let mut hangup = false;
        let mut retry_flush = false;
        if let Some(guard) = self.queue.prepare_read() {
            use rustix::event::{PollFd, PollFlags, poll};
            use rustix::fd::{AsFd, BorrowedFd};
            use rustix::io::Errno;
            use rustix::time::Timespec;
            use std::os::fd::AsRawFd;
            let raw = self.queue.as_fd().as_raw_fd();
            let borrowed = unsafe { BorrowedFd::borrow_raw(raw) };
            let wake_fd = wake.as_fd();
            let mut fds = [
                PollFd::new(&borrowed, wayland_poll_events(flush_pending)),
                PollFd::new(&wake_fd, PollFlags::IN),
            ];
            let timeout = Timespec {
                tv_sec: timeout.as_secs().try_into().unwrap_or(i64::MAX),
                tv_nsec: timeout.subsec_nanos().into(),
            };
            match poll(&mut fds, Some(&timeout)) {
                Ok(_) => {}
                Err(Errno::INTR) => {
                    drop(guard);
                    self.queue.dispatch_pending(&mut self.state)?;
                    self.state.sync_surfaces(&self.queue.handle());
                    return Ok(());
                }
                Err(error) => {
                    drop(guard);
                    return Err(error).context("Wayland poll failed");
                }
            }
            if fds[1].revents().contains(PollFlags::IN) {
                wake.drain();
            }
            let wayland_revents = fds[0].revents();
            retry_flush = flush_pending && wayland_revents.contains(PollFlags::OUT);
            match classify_wayland_poll(wayland_revents) {
                PollDisposition::Read => {
                    if let Err(error) = guard.read()
                        && classify_wayland_error(&error) == WaylandIoDisposition::Fatal
                    {
                        return Err(error).context("Wayland read failed");
                    }
                }
                PollDisposition::ReadThenHangup => {
                    if let Err(error) = guard.read()
                        && classify_wayland_error(&error) == WaylandIoDisposition::Fatal
                    {
                        return Err(error).context("Wayland read failed");
                    }
                    hangup = true;
                }
                PollDisposition::Hangup => {
                    drop(guard);
                    anyhow::bail!("Wayland display connection closed ({wayland_revents:?})");
                }
                PollDisposition::Idle => {
                    drop(guard);
                }
            }
        }
        if retry_flush
            && let Err(error) = self.queue.flush()
            && classify_wayland_error(&error) == WaylandIoDisposition::Fatal
        {
            return Err(error).context("Wayland flush failed");
        }
        self.queue.dispatch_pending(&mut self.state)?;
        if hangup {
            anyhow::bail!("Wayland display connection hung up");
        }
        self.state.sync_surfaces(&self.queue.handle());
        Ok(())
    }

    pub fn surfaces(&self) -> Vec<SurfaceInfo> {
        self.state
            .surfaces
            .iter()
            .filter(|surface| matches!(surface.kind, SurfaceKind::Bar(_)) || surface.visible)
            .map(|surface| {
                let origin = surface_origin(surface, &self.state.specs);
                SurfaceInfo {
                    id: surface.id,
                    kind: surface.kind,
                    output: surface.output.clone(),
                    global_x: surface.output_x as f64 + origin.0,
                    global_y: surface.output_y as f64 + origin.1,
                    width: surface.width,
                    height: surface.height,
                    configured: surface.configured,
                    frame_ready: surface.frame_ready,
                    needs_full_redraw: surface.needs_full_redraw,
                    scale_factor: surface.scale_factor,
                }
            })
            .collect()
    }

    /// A manual popup may be visible while another client owns the keyboard.
    pub fn popup_has_keyboard_focus(&self) -> bool {
        self.state.surfaces.iter().any(|surface| {
            self.state.focus.keyboard_surface == Some(surface.id)
                && surface.kind == SurfaceKind::Popup
                && surface.visible
                && surface.input.keyboard
        })
    }

    pub fn needs_redraw(&self) -> bool {
        self.state.surfaces.iter().any(|surface| {
            surface_needs_redraw(
                surface.visible,
                surface.configured,
                surface.needs_full_redraw,
            )
        })
    }

    pub fn present(
        &mut self,
        surface_id: usize,
        pixels: &[u8],
        current_damage: Option<DamageRect>,
    ) -> Result<bool> {
        let Some(surface) = self
            .state
            .surfaces
            .iter_mut()
            .find(|surface| surface.id == surface_id)
        else {
            return Ok(false);
        };
        if !surface.visible
            || !surface.configured
            || !surface.frame_ready
            || surface.layer_surface.is_none()
            || surface.width == 0
            || surface.height == 0
        {
            return Ok(false);
        }

        let scale = surface.scale_factor.max(1) as u32;
        let device_width = surface.width * scale;
        let device_height = surface.height * scale;

        let Some(display_damage) = presentation_damage(
            device_width,
            device_height,
            surface.last_damage,
            current_damage,
            surface.needs_full_redraw,
        ) else {
            return Ok(false);
        };

        let mut available = None;
        let mut index = 0;
        while index < surface.buffers.len() {
            let size_matches = surface.buffers[index].width == device_width
                && surface.buffers[index].height == device_height;
            let released = surface
                .pool
                .canvas(&surface.buffers[index].buffer)
                .is_some();
            if size_matches && released {
                available = Some(index);
                break;
            }
            if !size_matches && released {
                surface.buffers.swap_remove(index);
                surface.pool_reused = true;
                continue;
            }
            index += 1;
        }

        let (buffer_index, submitted_damage) = if let Some(index) = available {
            let submitted_damage = buffer_copy_damage(
                device_width,
                device_height,
                surface.buffers[index].content,
                display_damage,
                surface.buffers[index].needs_full_copy,
            );
            let canvas = surface
                .pool
                .canvas(&surface.buffers[index].buffer)
                .context("reusable SHM buffer became unavailable")?;
            copy_rgba_to_argb8888_region(canvas, pixels, device_width, submitted_damage);
            surface.buffers[index].content = current_damage;
            surface.buffers[index].needs_full_copy = false;
            (index, submitted_damage)
        } else {
            allocate_surface_buffer(surface)?;
            let index = surface.buffers.len() - 1;
            let submitted_damage = buffer_copy_damage(
                device_width,
                device_height,
                None,
                display_damage,
                surface.buffers[index].needs_full_copy,
            );
            let canvas = surface
                .pool
                .canvas(&surface.buffers[index].buffer)
                .context("new SHM buffer became unavailable")?;
            copy_rgba_to_argb8888_region(canvas, pixels, device_width, submitted_damage);
            surface.buffers[index].content = current_damage;
            surface.buffers[index].needs_full_copy = false;
            (index, submitted_damage)
        };

        let Some(layer_surface) = &surface.layer_surface else {
            return Ok(false);
        };
        let wl_surface = layer_surface.wl_surface();
        wl_surface.frame(&self.queue.handle(), wl_surface.clone());
        wl_surface.set_buffer_scale(scale as i32);
        surface.buffers[buffer_index]
            .buffer
            .attach_to(wl_surface)
            .context("failed to attach SHM buffer")?;
        wl_surface.damage_buffer(
            submitted_damage.x as i32,
            submitted_damage.y as i32,
            submitted_damage.width as i32,
            submitted_damage.height as i32,
        );
        surface.last_damage = current_damage;
        surface.needs_full_redraw = false;
        surface.frame_ready = false;
        layer_surface.commit();
        Ok(true)
    }

    pub fn show_popups(&mut self, outputs: &[String], capture_outside: bool) -> Result<()> {
        self.show_popups_with(outputs, PopupInput::FULL, capture_outside)
    }

    /// Show the popup on `outputs`.
    ///
    /// `input` decides what the surface accepts. `PopupInput::NONE` is what
    /// makes the peek overlay a passive readout, letting the compositor
    /// keybinds the user is pressing continue to reach Niri and clicks pass
    /// through to whatever is underneath.
    pub fn show_popups_with(
        &mut self,
        outputs: &[String],
        input: PopupInput,
        capture_outside: bool,
    ) -> Result<()> {
        self.show_panel_surfaces(SurfaceKind::Popup, outputs, input, capture_outside)
    }

    /// Change what visible popups accept without re-showing them.
    ///
    /// Promotion is the whole point: the surface, its buffers, and its open
    /// animation stay exactly as they are, so handing a peek overlay over to
    /// the pointer or keyboard costs an input region and a commit rather than a
    /// visible close and reopen.
    pub fn set_popup_input(&mut self, input: PopupInput, capture_outside: bool) -> Result<()> {
        let mut changed = false;
        for surface in &mut self.state.surfaces {
            if surface.kind != SurfaceKind::Popup || !surface.visible {
                continue;
            }
            if surface.input == input && surface.capture_outside == capture_outside {
                continue;
            }
            surface.input = input;
            surface.capture_outside = capture_outside;
            apply_input_region(&self.queue.handle(), &self.state.compositor, surface);
            let Some(layer_surface) = &surface.layer_surface else {
                continue;
            };
            layer_surface.set_keyboard_interactivity(if input.keyboard {
                KeyboardInteractivity::Exclusive
            } else {
                KeyboardInteractivity::None
            });
            layer_surface.commit();
            changed = true;
        }
        if changed {
            self.queue
                .flush()
                .context("failed to flush popup input change")?;
        }
        Ok(())
    }

    pub fn set_popup_input_rect(&mut self, surface_id: usize, rect: DamageRect) -> Result<()> {
        let Some(surface) = self
            .state
            .surfaces
            .iter_mut()
            .find(|surface| surface.id == surface_id && surface.kind == SurfaceKind::Popup)
        else {
            return Ok(());
        };
        if surface.input_rect == Some(rect) {
            return Ok(());
        }
        surface.input_rect = Some(rect);
        if surface.visible && surface.input.pointer && !surface.capture_outside {
            apply_input_region(&self.queue.handle(), &self.state.compositor, surface);
            if let Some(layer_surface) = &surface.layer_surface {
                layer_surface.commit();
            }
            self.queue
                .flush()
                .context("failed to flush popup panel input region")?;
        }
        Ok(())
    }

    pub fn hide_all_popups(&mut self) -> Result<()> {
        self.show_popups_with(&[], PopupInput::NONE, false)
    }

    pub fn cursor_restore_available(&self) -> bool {
        self.state.virtual_pointer.is_some()
    }

    /// Send one complete click through the virtual pointer at a global point.
    ///
    /// The caller must hide its input surface first. Wayland processes these
    /// requests in order, so the click reaches the surface below the popup.
    pub fn replay_pointer_click(&mut self, global_x: f64, global_y: f64, button: u32) -> bool {
        let Some(pointer) = &self.state.virtual_pointer else {
            return false;
        };
        let Some(min_x) = self.state.outputs.values().map(|output| output.x).min() else {
            return false;
        };
        let Some(min_y) = self.state.outputs.values().map(|output| output.y).min() else {
            return false;
        };
        let Some(max_x) = self
            .state
            .outputs
            .values()
            .map(|output| output.x + output.width)
            .max()
        else {
            return false;
        };
        let Some(max_y) = self
            .state
            .outputs
            .values()
            .map(|output| output.y + output.height)
            .max()
        else {
            return false;
        };
        let width = (max_x - min_x).max(1) as u32;
        let height = (max_y - min_y).max(1) as u32;
        let x = (global_x - min_x as f64).round().clamp(0.0, width as f64) as u32;
        let y = (global_y - min_y as f64).round().clamp(0.0, height as f64) as u32;
        let time = self.virtual_pointer_time();

        pointer.motion_absolute(time, x, y, width, height);
        pointer.button(time, button, wl_pointer::ButtonState::Pressed);
        pointer.frame();
        pointer.button(
            time.wrapping_add(1),
            button,
            wl_pointer::ButtonState::Released,
        );
        pointer.frame();
        self.queue.flush().is_ok()
    }

    pub fn restore_pointer(&mut self, global_x: f64, global_y: f64) -> bool {
        let Some(pointer) = &self.state.virtual_pointer else {
            return false;
        };
        let Some(min_x) = self.state.outputs.values().map(|output| output.x).min() else {
            return false;
        };
        let Some(min_y) = self.state.outputs.values().map(|output| output.y).min() else {
            return false;
        };
        let Some(max_x) = self
            .state
            .outputs
            .values()
            .map(|output| output.x + output.width)
            .max()
        else {
            return false;
        };
        let Some(max_y) = self
            .state
            .outputs
            .values()
            .map(|output| output.y + output.height)
            .max()
        else {
            return false;
        };
        let width = (max_x - min_x).max(1) as u32;
        let height = (max_y - min_y).max(1) as u32;
        let x = (global_x - min_x as f64).round().clamp(0.0, width as f64) as u32;
        let y = (global_y - min_y as f64).round().clamp(0.0, height as f64) as u32;
        let time = self.virtual_pointer_time();
        pointer.motion_absolute(time, x, y, width, height);
        pointer.frame();
        self.queue.flush().is_ok()
    }

    fn virtual_pointer_time(&self) -> u32 {
        pointer_event_time(self.state.started_at.elapsed())
    }

    /// Move the desktop pointer by a relative amount.
    pub fn pointer_motion(&mut self, dx: f64, dy: f64) -> bool {
        let Some(pointer) = &self.state.virtual_pointer else {
            return false;
        };
        let time = self.virtual_pointer_time();
        pointer.motion(time, dx, dy);
        pointer.frame();
        self.queue.flush().is_ok()
    }

    /// Press or release a desktop pointer button.
    pub fn pointer_button(&mut self, button: u32, pressed: bool) -> bool {
        let Some(pointer) = &self.state.virtual_pointer else {
            return false;
        };
        let time = self.virtual_pointer_time();
        let state = if pressed {
            wl_pointer::ButtonState::Pressed
        } else {
            wl_pointer::ButtonState::Released
        };
        pointer.button(time, button, state);
        pointer.frame();
        self.queue.flush().is_ok()
    }

    /// Scroll the desktop pointer continuously.
    /// Scroll by `vertical` and `horizontal` wheel steps in one frame.
    pub fn pointer_scroll(&mut self, vertical: f64, horizontal: f64) -> bool {
        let Some(pointer) = &self.state.virtual_pointer else {
            return false;
        };
        let time = self.virtual_pointer_time();
        pointer.axis_source(wl_pointer::AxisSource::Continuous);
        for (axis, steps) in [
            (wl_pointer::Axis::VerticalScroll, vertical),
            (wl_pointer::Axis::HorizontalScroll, horizontal),
        ] {
            if steps != 0.0 {
                pointer.axis(time, axis, steps);
            }
        }
        pointer.frame();
        self.queue.flush().is_ok()
    }
}

/// Milliseconds for a Wayland input event. The protocol's 32-bit clock wraps
/// about every 49.7 days, and clients compare events by wrapping difference.
fn pointer_event_time(elapsed: Duration) -> u32 {
    elapsed.as_millis() as u32
}

fn allocate_surface_buffer(surface: &mut SurfaceEntry) -> Result<()> {
    let scale = surface.scale_factor.max(1) as u32;
    let width = surface.width * scale;
    let height = surface.height * scale;
    let stride = width * 4;
    let (buffer, _) = surface
        .pool
        .create_buffer(
            width as i32,
            height as i32,
            stride as i32,
            wl_shm::Format::Argb8888,
        )
        .context("failed to create SHM buffer")?;
    surface.buffers.push(SurfaceBuffer {
        buffer,
        width,
        height,
        content: None,
        needs_full_copy: surface.pool_reused,
    });
    Ok(())
}

fn apply_input_region(
    qh: &QueueHandle<WaylandState>,
    compositor: &CompositorState,
    surface: &SurfaceEntry,
) {
    let Some(layer_surface) = &surface.layer_surface else {
        return;
    };
    if surface.visible && surface.input.pointer && surface.capture_outside {
        layer_surface.wl_surface().set_input_region(None);
        return;
    }
    let region = compositor.wl_compositor().create_region(qh, ());
    if surface.visible
        && surface.input.pointer
        && let Some(rect) = surface.input_rect
    {
        region.add(
            rect.x as i32,
            rect.y as i32,
            rect.width as i32,
            rect.height as i32,
        );
    }
    layer_surface.wl_surface().set_input_region(Some(&region));
    region.destroy();
}

struct WaylandState {
    registry: RegistryState,
    compositor: CompositorState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    layer_shell: LayerShell,
    specs: Vec<SurfaceSpec>,
    auto_bars: bool,
    outputs: HashMap<u32, OutputRecord>,
    surfaces: Vec<SurfaceEntry>,
    closed_bars: ClosedBars,
    next_surface_id: usize,
    pointer: Option<ThemedPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    event_tx: Sender<UiEvent>,
    pointer_x: f64,
    pointer_y: f64,
    /// Pointer and keyboard surface focuses, tracked independently.
    ///
    /// The two focuses move independently: the pointer leaves the panel while
    /// the panel still holds the keyboard. Routing keys by pointer instead
    /// silently dropped them, and an exclusive layer surface holding a keyboard
    /// it then ignores swallows Escape along with everything else.
    focus: SeatFocusState,
    wheel_steps: WheelStepAccumulators,
    _virtual_pointer_manager: Option<ZwlrVirtualPointerManagerV1>,
    virtual_pointer: Option<ZwlrVirtualPointerV1>,
    started_at: Instant,
}

impl WaylandState {
    fn refresh_output(&mut self, output: &wl_output::WlOutput) {
        let Some(info) = self.output_state.info(output) else {
            return;
        };
        let Some(name) = info.name else {
            return;
        };
        if ensure_popup_spec(&mut self.specs, &name) {
            tracing::info!(output = %name, "registered popup surface for connected output");
        }
        if ensure_auto_bar_spec(&mut self.specs, &name, self.auto_bars) {
            tracing::info!(output = %name, "registered automatic bar surface for connected output");
        }
        self.closed_bars.output_changed(&name);
        let (x, y) = info.logical_position.unwrap_or((0, 0));
        let (width, height) = info.logical_size.unwrap_or((1920, 1080));
        let output_scale = info.scale_factor.max(1);
        let output_id = output.id().protocol_id();
        let output_size_changed = self.outputs.get(&output_id).is_some_and(|previous| {
            previous.name == name && (previous.width != width || previous.height != height)
        });
        let mut invalidated_any = false;
        for surface in &mut self.surfaces {
            if surface.output == name {
                surface.output_x = x;
                surface.output_y = y;
                surface.output_width = width;
                surface.output_height = height;
                let scale_changed = apply_output_scale(
                    &mut surface.scale_factor,
                    surface.preferred_scale_factor,
                    output_scale,
                );
                if output_size_changed || scale_changed {
                    invalidate_surface_resources(surface);
                    invalidated_any = true;
                }
            }
        }
        if invalidated_any {
            tracing::info!(
                output = %name,
                width,
                height,
                scale_factor = output_scale,
                "output scale or logical size changed; rebuilding render buffers"
            );
        }
        self.outputs.insert(
            output_id,
            OutputRecord {
                output: output.clone(),
                name,
                x,
                y,
                width,
                height,
                scale_factor: output_scale,
            },
        );
    }

    fn sync_surfaces(&mut self, qh: &QueueHandle<Self>) {
        let specs = self.specs.clone();
        for spec in specs {
            let exists = self.surfaces.iter().any(|surface| {
                surface.output == spec.output
                    && matches!(
                        (&surface.kind, &spec.kind),
                        (SurfaceKind::Popup, SurfaceSpecKind::Popup)
                            | (SurfaceKind::Bar(_), SurfaceSpecKind::Bar { .. })
                    )
                    && match (&surface.kind, &spec.kind) {
                        (SurfaceKind::Bar(existing), SurfaceSpecKind::Bar { index, .. }) => {
                            existing == index
                        }
                        _ => true,
                    }
            });
            if exists || self.closed_bars.contains(&spec) {
                continue;
            }
            let Some(output) = self
                .outputs
                .values()
                .find(|output| output.name == spec.output)
            else {
                continue;
            };

            let Ok(pool) = SlotPool::new(8 * 1024 * 1024, &self.shm) else {
                tracing::warn!(output = %output.name, "failed to create SHM pool");
                continue;
            };
            let (kind, layer_surface) = match &spec.kind {
                SurfaceSpecKind::Bar { index, config } => {
                    let layer_surface = self.layer_shell.create_layer_surface(
                        qh,
                        self.compositor.create_surface(qh),
                        Layer::Overlay,
                        Some("niri-xmb-bar"),
                        Some(&output.output),
                    );
                    configure_bar(&layer_surface, config);
                    layer_surface.commit();
                    (SurfaceKind::Bar(*index), Some(layer_surface))
                }
                // `map_panel_surface` gives a popup its layer role when it is
                // shown; a hidden one has nothing to map.
                SurfaceSpecKind::Popup => (SurfaceKind::Popup, None),
            };
            let id = self.next_surface_id;
            self.next_surface_id += 1;
            self.surfaces.push(SurfaceEntry {
                id,
                kind,
                output: output.name.clone(),
                output_x: output.x,
                output_y: output.y,
                output_width: output.width,
                output_height: output.height,
                layer_surface,
                pool,
                width: 0,
                height: 0,
                configured: false,
                visible: matches!(kind, SurfaceKind::Bar(_)),
                input: PopupInput::NONE,
                capture_outside: false,
                input_rect: None,
                frame_ready: true,
                buffers: Vec::new(),
                pool_reused: false,
                last_damage: None,
                scale_factor: output.scale_factor.max(1),
                preferred_scale_factor: None,
                needs_full_redraw: true,
            });
        }
    }

    fn surface_for_wl(&self, wl_surface: &wl_surface::WlSurface) -> Option<&SurfaceEntry> {
        self.surfaces.iter().find(|surface| {
            surface
                .layer_surface
                .as_ref()
                .is_some_and(|layer_surface| layer_surface.wl_surface() == wl_surface)
        })
    }

    fn clear_surface_focus(&mut self, surface_id: usize) {
        if self.focus.on_surface_removed(surface_id) {
            self.emit(surface_id, UiEventKind::Leave);
        }
    }

    fn emit(&self, surface_id: usize, event: UiEventKind) {
        let Some(surface) = self
            .surfaces
            .iter()
            .find(|surface| surface.id == surface_id)
        else {
            return;
        };
        let origin = surface_origin(surface, &self.specs);
        let _ = self.event_tx.try_send(UiEvent {
            surface_id,
            kind: surface.kind,
            output: surface.output.clone(),
            x: self.pointer_x,
            y: self.pointer_y,
            global_x: surface.output_x as f64 + origin.0 + self.pointer_x,
            global_y: surface.output_y as f64 + origin.1 + self.pointer_y,
            event,
        });
    }

    /// Whether `id` is a configured panel surface that can own wheel input.
    ///
    /// The pointer surface is the authority for hover. A bar or popup that is
    /// not configured yet cannot receive the gesture, so it falls through to
    /// the focused-panel path rather than swallowing the wheel.
    fn is_hovered_target(&self, id: usize) -> bool {
        self.surfaces.iter().any(|surface| {
            surface.id == id
                && surface.configured
                && matches!(surface.kind, SurfaceKind::Bar(_) | SurfaceKind::Popup)
        })
    }

    /// Send a wheel event with no hovered panel. The UI resolves the panel
    /// from the focused output; the sentinel surface fields are never read.
    fn emit_focused_scroll(&self, event: UiEventKind) {
        let _ = self.event_tx.try_send(UiEvent {
            surface_id: usize::MAX,
            kind: SurfaceKind::Popup,
            output: String::new(),
            x: 0.0,
            y: 0.0,
            global_x: 0.0,
            global_y: 0.0,
            event,
        });
    }
}

/// Layer-shell placement of a bar on its output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BarPlacement {
    anchor: Anchor,
    /// Compositor margin in layer-shell order: top, right, bottom, left.
    margin: (i32, i32, i32, i32),
}

impl BarPlacement {
    /// Logical offset of the bar's top-left corner on its output.
    fn origin(self, output_width: i32, output_height: i32, width: i32, height: i32) -> (f64, f64) {
        let (top, right, bottom, left) = self.margin;
        let x = if self.anchor.contains(Anchor::LEFT) {
            left as f64
        } else if self.anchor.contains(Anchor::RIGHT) {
            (output_width - width - right) as f64
        } else {
            (output_width - width) as f64 * 0.5
        };
        let y = if self.anchor.contains(Anchor::TOP) {
            top as f64
        } else if self.anchor.contains(Anchor::BOTTOM) {
            (output_height - height - bottom) as f64
        } else {
            (output_height - height) as f64 * 0.5
        };
        (x, y)
    }
}

fn bar_placement(config: &BarConfig) -> BarPlacement {
    let anchor = match (config.edge, config.align) {
        (Edge::Top, Align::Start) => Anchor::TOP | Anchor::LEFT,
        (Edge::Top, Align::Center) => Anchor::TOP,
        (Edge::Top, Align::End) => Anchor::TOP | Anchor::RIGHT,
        (Edge::Bottom, Align::Start) => Anchor::BOTTOM | Anchor::LEFT,
        (Edge::Bottom, Align::Center) => Anchor::BOTTOM,
        (Edge::Bottom, Align::End) => Anchor::BOTTOM | Anchor::RIGHT,
        (Edge::Left, Align::Start) => Anchor::LEFT | Anchor::TOP,
        (Edge::Left, Align::Center) => Anchor::LEFT,
        (Edge::Left, Align::End) => Anchor::LEFT | Anchor::BOTTOM,
        (Edge::Right, Align::Start) => Anchor::RIGHT | Anchor::TOP,
        (Edge::Right, Align::Center) => Anchor::RIGHT,
        (Edge::Right, Align::End) => Anchor::RIGHT | Anchor::BOTTOM,
    };
    let margin = match (config.edge, config.align) {
        (Edge::Top, Align::Start) => (config.margin, 0, 0, config.offset),
        (Edge::Top, Align::Center) => (config.margin, 0, 0, 0),
        (Edge::Top, Align::End) => (config.margin, config.offset, 0, 0),
        (Edge::Bottom, Align::Start) => (0, 0, config.margin, config.offset),
        (Edge::Bottom, Align::Center) => (0, 0, config.margin, 0),
        (Edge::Bottom, Align::End) => (0, config.offset, config.margin, 0),
        (Edge::Left, Align::Start) => (config.offset, 0, 0, config.margin),
        (Edge::Left, Align::Center) => (0, 0, 0, config.margin),
        (Edge::Left, Align::End) => (0, 0, config.offset, config.margin),
        (Edge::Right, Align::Start) => (config.offset, config.margin, 0, 0),
        (Edge::Right, Align::Center) => (0, config.margin, 0, 0),
        (Edge::Right, Align::End) => (0, config.margin, config.offset, 0),
    };
    BarPlacement { anchor, margin }
}

fn configure_bar(layer_surface: &SctLayerSurface, config: &BarConfig) {
    let placement = bar_placement(config);
    layer_surface.set_anchor(placement.anchor);
    layer_surface.set_size(config.width, config.height);
    layer_surface.set_exclusive_zone(0);
    layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
    let (top, right, bottom, left) = placement.margin;
    layer_surface.set_margin(top, right, bottom, left);
}

fn surface_origin(surface: &SurfaceEntry, specs: &[SurfaceSpec]) -> (f64, f64) {
    let SurfaceKind::Bar(index) = surface.kind else {
        return (0.0, 0.0);
    };
    let Some(config) = specs.iter().find_map(|spec| match &spec.kind {
        SurfaceSpecKind::Bar {
            index: spec_index,
            config,
        } if *spec_index == index => Some(config),
        _ => None,
    }) else {
        return (0.0, 0.0);
    };
    bar_placement(config).origin(
        surface.output_width,
        surface.output_height,
        surface.width as i32,
        surface.height as i32,
    )
}

impl CompositorHandler for WaylandState {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        wl_surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        let Some(surface) = self.surfaces.iter_mut().find(|surface| {
            surface
                .layer_surface
                .as_ref()
                .is_some_and(|layer_surface| layer_surface.wl_surface() == wl_surface)
        }) else {
            return;
        };
        let old_factor = surface.scale_factor;
        if !apply_preferred_scale(
            &mut surface.scale_factor,
            &mut surface.preferred_scale_factor,
            new_factor,
        ) {
            return;
        }
        tracing::info!(
            output = %surface.output,
            old_factor,
            new_factor = surface.scale_factor,
            "Wayland surface scale changed; rebuilding render buffers"
        );
        invalidate_surface_resources(surface);
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        transform: wl_output::Transform,
    ) {
        // Rotated outputs are not supported: every layout number here is
        // computed in unrotated logical space, and the bar anchors to an edge
        // that a transform would move. Rendering would need the transform
        // applied to both the buffer and the anchor, which is a separate
        // change; say so rather than silently drawing the wrong way up.
        tracing::warn!(
            ?transform,
            "output transform changed; niri-xmb does not support rotated outputs"
        );
    }
    fn frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        wl_surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if let Some(surface) = self.surfaces.iter_mut().find(|surface| {
            surface
                .layer_surface
                .as_ref()
                .is_some_and(|layer_surface| layer_surface.wl_surface() == wl_surface)
        }) {
            surface.frame_ready = true;
        }
    }
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for WaylandState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.refresh_output(&output);
        self.sync_surfaces(qh);
    }

    fn update_output(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.refresh_output(&output);
        self.sync_surfaces(qh);
    }

    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        let id = output.id().protocol_id();
        if let Some(record) = self.outputs.remove(&id) {
            self.closed_bars.output_changed(&record.name);
            let removed_ids: Vec<usize> = self
                .surfaces
                .iter()
                .filter(|surface| surface.output == record.name)
                .map(|surface| surface.id)
                .collect();
            for surface_id in removed_ids {
                self.clear_surface_focus(surface_id);
            }
            self.surfaces
                .retain(|surface| surface.output != record.name);
        }
    }
}

impl SeatHandler for WaylandState {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            let cursor_surface = self.compositor.create_surface(qh);
            self.pointer = self
                .seat_state
                .get_pointer_with_theme(
                    qh,
                    &seat,
                    self.shm.wl_shm(),
                    cursor_surface,
                    ThemeSpec::System,
                )
                .ok();
        }
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            self.pointer = None;
            if let Some(surface_id) = self.focus.on_pointer_capability_removed() {
                self.emit(surface_id, UiEventKind::Leave);
            }
        }
        if capability == Capability::Keyboard {
            if let Some(keyboard) = self.keyboard.take() {
                keyboard.release();
            }
            self.focus.on_keyboard_capability_removed();
        }
    }
}

impl PointerHandler for WaylandState {
    fn pointer_frame(
        &mut self,
        connection: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        let mut axes = PointerFrameAxes::default();

        for event in events {
            let surface_id = self
                .surface_for_wl(&event.surface)
                .map(|surface| surface.id);
            match event.kind {
                PointerEventKind::Enter { .. } => {
                    if let Some(pointer) = &self.pointer {
                        let _ = pointer.set_cursor(connection, CursorIcon::Default);
                    }
                    self.pointer_x = event.position.0;
                    self.pointer_y = event.position.1;
                    self.focus.on_pointer_enter(surface_id);
                    if let Some(id) = surface_id {
                        self.emit(id, UiEventKind::Enter);
                    }
                }
                PointerEventKind::Leave { .. } => {
                    if let Some(id) = self.focus.on_pointer_leave(surface_id) {
                        self.emit(id, UiEventKind::Leave);
                    }
                }
                PointerEventKind::Motion { .. } => {
                    self.pointer_x = event.position.0;
                    self.pointer_y = event.position.1;
                    if let Some(id) = self.focus.resolve_pointer_surface(surface_id) {
                        self.emit(id, UiEventKind::Motion);
                    }
                }
                PointerEventKind::Press { button, .. } => {
                    if let Some(id) = self.focus.resolve_pointer_surface(surface_id) {
                        self.emit(id, UiEventKind::Press { button });
                    }
                }
                PointerEventKind::Release { button, .. } => {
                    if let Some(id) = self.focus.resolve_pointer_surface(surface_id) {
                        self.emit(id, UiEventKind::Release { button });
                    }
                }
                PointerEventKind::Axis {
                    horizontal: horizontal_scroll,
                    vertical: vertical_scroll,
                    source,
                    ..
                } => {
                    axes.record(surface_id, vertical_scroll, horizontal_scroll, source);
                }
            }
        }

        if axes.is_empty() {
            return;
        }

        let hovered = self
            .focus
            .resolve_pointer_surface(axes.surface)
            .filter(|id| self.is_hovered_target(*id));
        for (axis, steps) in axes.resolve_steps(&mut self.wheel_steps) {
            if steps == 0 {
                continue;
            }
            let event = UiEventKind::Scroll {
                axis,
                steps,
                target: if hovered.is_some() {
                    ScrollTarget::Hovered
                } else {
                    ScrollTarget::Focused
                },
            };
            match hovered {
                Some(id) => self.emit(id, event),
                None => self.emit_focused_scroll(event),
            }
        }
    }
}

impl KeyboardHandler for WaylandState {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        let surface_id = self.surface_for_wl(surface).map(|surface| surface.id);
        self.focus.on_keyboard_enter(surface_id);
    }
    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        let surface_id = self.surface_for_wl(surface).map(|surface| surface.id);
        self.focus.on_keyboard_leave(surface_id);
    }
    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        if let Some(id) = self.focus.keyboard_surface {
            self.emit(
                id,
                UiEventKind::Key {
                    keysym: event.keysym.raw(),
                },
            );
        }
    }
    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }
    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: Modifiers,
        _: smithay_client_toolkit::seat::keyboard::RawModifiers,
        _: u32,
    ) {
    }
    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        if let Some(id) = self.focus.keyboard_surface {
            self.emit(
                id,
                UiEventKind::Key {
                    keysym: event.keysym.raw(),
                },
            );
        }
    }
    fn update_repeat_info(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: RepeatInfo,
    ) {
    }
}

impl LayerShellHandler for WaylandState {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer_surface: &SctLayerSurface) {
        let closed_ids: Vec<usize> = self
            .surfaces
            .iter()
            .filter(|surface| {
                surface
                    .layer_surface
                    .as_ref()
                    .is_some_and(|candidate| candidate == layer_surface)
            })
            .map(|surface| surface.id)
            .collect();
        for surface_id in closed_ids {
            self.clear_surface_focus(surface_id);
        }
        let closed_bars = &mut self.closed_bars;
        self.surfaces.retain_mut(|surface| {
            if surface.layer_surface.as_ref() != Some(layer_surface) {
                return true;
            }
            tracing::debug!(output = %surface.output, kind = ?surface.kind, "layer surface closed");
            closed_bars.close(&surface.output, surface.kind);
            // A closed popup stays as a hidden entry for the next show.
            release_layer_role(surface);
            surface.kind == SurfaceKind::Popup
        });
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer_surface: &SctLayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(surface) = self.surfaces.iter_mut().find(|surface| {
            surface
                .layer_surface
                .as_ref()
                .is_some_and(|candidate| candidate == layer_surface)
        }) {
            let old_width = surface.width;
            let old_height = surface.height;
            if apply_layer_configure(
                &mut surface.width,
                &mut surface.height,
                &mut surface.configured,
                configure.new_size,
            ) {
                tracing::debug!(
                    output = %surface.output,
                    old_width,
                    old_height,
                    width = surface.width,
                    height = surface.height,
                    "layer surface size changed"
                );
                invalidate_surface_resources(surface);
            }
        }
    }
}

impl ShmHandler for WaylandState {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl wayland_client::Dispatch<wl_region::WlRegion, ()> for WaylandState {
    fn event(
        _: &mut Self,
        _: &wl_region::WlRegion,
        _: wl_region::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl ProvidesRegistryState for WaylandState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

smithay_client_toolkit::delegate_compositor!(WaylandState);
smithay_client_toolkit::delegate_output!(WaylandState);
smithay_client_toolkit::delegate_seat!(WaylandState);
smithay_client_toolkit::delegate_keyboard!(WaylandState);
smithay_client_toolkit::delegate_pointer!(WaylandState);
smithay_client_toolkit::delegate_layer!(WaylandState);
smithay_client_toolkit::delegate_shm!(WaylandState);
smithay_client_toolkit::delegate_registry!(WaylandState);
wayland_client::delegate_noop!(WaylandState: ignore ZwlrVirtualPointerManagerV1);
wayland_client::delegate_noop!(WaylandState: ignore ZwlrVirtualPointerV1);

#[cfg(test)]
mod tests {
    use super::{
        Anchor, AxisScroll, ClosedBars, PointerFrameAxes, PollDisposition, ScrollAxis,
        SeatFocusState, SurfaceKind, SurfaceSpec, SurfaceSpecKind, WaylandIoDisposition,
        WheelStepAccumulators, apply_layer_configure, apply_output_scale, apply_preferred_scale,
        bar_placement, can_prime_popup_buffer, classify_wayland_error, classify_wayland_poll,
        ensure_auto_bar_spec, ensure_popup_spec, pointer_event_time, sync_bar_specs,
    };

    #[test]
    fn popup_spec_is_added_once_for_hotplugged_output() {
        let mut specs = Vec::new();

        assert!(ensure_popup_spec(&mut specs, "Virtual-1"));
        assert!(!ensure_popup_spec(&mut specs, "Virtual-1"));
        assert!(ensure_popup_spec(&mut specs, "HDMI-A-1"));

        let popup_outputs = specs
            .iter()
            .filter(|spec| matches!(&spec.kind, SurfaceSpecKind::Popup))
            .map(|spec| spec.output.as_str())
            .collect::<Vec<_>>();
        assert_eq!(popup_outputs, ["Virtual-1", "HDMI-A-1"]);
        assert_eq!(specs.len(), 2);
    }

    #[test]
    fn a_closed_bar_waits_for_an_event_about_its_output() {
        let bar = |output: &str, index| SurfaceSpec {
            output: output.into(),
            kind: SurfaceSpecKind::Bar {
                index,
                config: crate::config::BarConfig::default(),
            },
        };
        let popup = SurfaceSpec {
            output: "DP-1".into(),
            kind: SurfaceSpecKind::Popup,
        };
        let mut closed = ClosedBars::default();
        closed.close("DP-1", SurfaceKind::Bar(0));
        closed.close("DP-1", SurfaceKind::Popup);
        closed.close("DP-2", SurfaceKind::Bar(1));

        assert!(closed.contains(&bar("DP-1", 0)));
        assert!(!closed.contains(&bar("DP-1", 2)));
        assert!(!closed.contains(&popup));

        closed.output_changed("DP-1");
        assert!(!closed.contains(&bar("DP-1", 0)));
        assert!(closed.contains(&bar("DP-2", 1)));
    }

    #[test]
    fn pointer_event_time_wraps_instead_of_stopping() {
        use std::time::Duration;

        let last = Duration::from_millis(u64::from(u32::MAX));
        assert_eq!(pointer_event_time(last), u32::MAX);
        assert_eq!(pointer_event_time(last + Duration::from_millis(1)), 0);
        assert_eq!(pointer_event_time(last + Duration::from_millis(251)), 250);
    }

    #[test]
    fn bar_placement_matches_layer_shell_geometry_for_every_edge_and_align() {
        use crate::config::{Align, BarConfig, Edge};

        let output_width = 1920;
        let output_height = 1080;
        let cases = [
            (
                Edge::Top,
                Align::Start,
                Anchor::TOP | Anchor::LEFT,
                (4, 0, 0, 17),
                (17.0, 4.0),
            ),
            (
                Edge::Top,
                Align::Center,
                Anchor::TOP,
                (4, 0, 0, 0),
                (750.0, 4.0),
            ),
            (
                Edge::Top,
                Align::End,
                Anchor::TOP | Anchor::RIGHT,
                (4, 17, 0, 0),
                (1483.0, 4.0),
            ),
            (
                Edge::Bottom,
                Align::Start,
                Anchor::BOTTOM | Anchor::LEFT,
                (0, 0, 4, 17),
                (17.0, 1038.0),
            ),
            (
                Edge::Bottom,
                Align::Center,
                Anchor::BOTTOM,
                (0, 0, 4, 0),
                (750.0, 1038.0),
            ),
            (
                Edge::Bottom,
                Align::End,
                Anchor::BOTTOM | Anchor::RIGHT,
                (0, 17, 4, 0),
                (1483.0, 1038.0),
            ),
            (
                Edge::Left,
                Align::Start,
                Anchor::LEFT | Anchor::TOP,
                (17, 0, 0, 4),
                (4.0, 17.0),
            ),
            (
                Edge::Left,
                Align::Center,
                Anchor::LEFT,
                (0, 0, 0, 4),
                (4.0, 521.0),
            ),
            (
                Edge::Left,
                Align::End,
                Anchor::LEFT | Anchor::BOTTOM,
                (0, 0, 17, 4),
                (4.0, 1025.0),
            ),
            (
                Edge::Right,
                Align::Start,
                Anchor::RIGHT | Anchor::TOP,
                (17, 4, 0, 0),
                (1496.0, 17.0),
            ),
            (
                Edge::Right,
                Align::Center,
                Anchor::RIGHT,
                (0, 4, 0, 0),
                (1496.0, 521.0),
            ),
            (
                Edge::Right,
                Align::End,
                Anchor::RIGHT | Anchor::BOTTOM,
                (0, 4, 17, 0),
                (1496.0, 1025.0),
            ),
        ];
        for (edge, align, anchor, margin, origin) in cases {
            let config = BarConfig {
                edge,
                align,
                margin: 4,
                offset: 17,
                ..BarConfig::default()
            };
            let placement = bar_placement(&config);
            assert_eq!(placement.anchor, anchor, "{edge:?}/{align:?}");
            assert_eq!(placement.margin, margin, "{edge:?}/{align:?}");
            assert_eq!(
                placement.origin(output_width, output_height, 420, 38),
                origin,
                "{edge:?}/{align:?}"
            );
        }
    }

    #[test]
    fn auto_bar_spec_is_created_on_hotplug_and_synced_to_config_bars() {
        use crate::config::BarConfig;

        let mut bars = vec![BarConfig {
            output: "eDP-1".into(),
            ..BarConfig::default()
        }];
        let mut specs = vec![SurfaceSpec {
            output: "eDP-1".into(),
            kind: SurfaceSpecKind::Bar {
                index: 0,
                config: bars[0].clone(),
            },
        }];

        // Explicit bar mode (`auto_bars = false`) does not invent bars for new outputs.
        assert!(!ensure_auto_bar_spec(&mut specs, "HDMI-A-1", false));
        assert_eq!(specs.len(), 1);

        // Auto bar mode creates a bar spec once for a hotplugged output and ignores duplicates.
        assert!(!ensure_auto_bar_spec(&mut specs, "eDP-1", true));
        assert!(ensure_auto_bar_spec(&mut specs, "HDMI-A-1", true));
        assert!(!ensure_auto_bar_spec(&mut specs, "HDMI-A-1", true));

        sync_bar_specs(&specs, &mut bars);
        let outputs: Vec<&str> = bars.iter().map(|bar| bar.output.as_str()).collect();
        assert_eq!(outputs, vec!["eDP-1", "HDMI-A-1"]);
    }

    #[test]
    fn wayland_dispatch_error_and_poll_classification_propagates_fatal_states() {
        use rustix::event::PollFlags;
        use std::io;
        use wayland_client::backend::{WaylandError, protocol::ProtocolError};

        assert_eq!(
            classify_wayland_error(&WaylandError::Io(io::Error::from(
                io::ErrorKind::WouldBlock
            ))),
            WaylandIoDisposition::Transient
        );
        assert_eq!(
            classify_wayland_error(&WaylandError::Io(io::Error::from(
                io::ErrorKind::Interrupted
            ))),
            WaylandIoDisposition::Transient
        );
        assert_eq!(
            classify_wayland_error(&WaylandError::Io(io::Error::from(
                io::ErrorKind::BrokenPipe
            ))),
            WaylandIoDisposition::Fatal
        );
        assert_eq!(
            classify_wayland_error(&WaylandError::Protocol(ProtocolError {
                code: 1,
                object_id: 2,
                object_interface: "wl_surface".into(),
                message: "invalid buffer".into(),
            })),
            WaylandIoDisposition::Fatal
        );

        assert_eq!(
            classify_wayland_poll(PollFlags::empty()),
            PollDisposition::Idle
        );
        assert_eq!(classify_wayland_poll(PollFlags::IN), PollDisposition::Read);
        assert_eq!(
            classify_wayland_poll(PollFlags::IN | PollFlags::HUP),
            PollDisposition::ReadThenHangup
        );
        assert_eq!(
            classify_wayland_poll(PollFlags::HUP),
            PollDisposition::Hangup
        );
        assert_eq!(
            classify_wayland_poll(PollFlags::ERR),
            PollDisposition::Hangup
        );
        assert_eq!(
            classify_wayland_poll(PollFlags::NVAL),
            PollDisposition::Hangup
        );
    }

    #[test]
    fn seat_focus_clears_on_surface_removal_capability_loss_and_prefers_live_surface() {
        let mut focus = SeatFocusState::default();
        focus.on_pointer_enter(Some(1));
        focus.on_keyboard_enter(Some(1));

        // Removing an unrelated surface keeps ownership intact.
        assert!(!focus.on_surface_removed(2));
        assert_eq!(focus.pointer_surface, Some(1));
        assert_eq!(focus.keyboard_surface, Some(1));

        // Removing the owned surface (output_destroyed / closed) clears both
        // focuses and reports that a Leave event should be emitted.
        assert!(focus.on_surface_removed(1));
        assert_eq!(focus.pointer_surface, None);
        assert_eq!(focus.keyboard_surface, None);

        // Capability loss clears pointer and keyboard focus independently.
        focus.on_pointer_enter(Some(3));
        focus.on_keyboard_enter(Some(3));
        assert_eq!(focus.on_pointer_capability_removed(), Some(3));
        assert_eq!(focus.pointer_surface, None);
        assert_eq!(focus.keyboard_surface, Some(3));
        focus.on_keyboard_capability_removed();
        assert_eq!(focus.keyboard_surface, None);

        // Live event surface ID takes precedence over any cached pointer surface.
        focus.on_pointer_enter(Some(4));
        assert_eq!(focus.resolve_pointer_surface(Some(5)), Some(5));
        assert_eq!(focus.resolve_pointer_surface(None), Some(4));
    }

    #[test]
    fn pointer_frame_axis_source_resets_between_frames() {
        use wayland_client::protocol::wl_pointer::AxisSource;

        let mut accumulators = WheelStepAccumulators::default();

        // Frame 1: touchpad Finger event with 15.0 continuous units -> 1 step.
        let mut finger_frame = PointerFrameAxes::default();
        finger_frame.record(
            Some(1),
            AxisScroll {
                absolute: 15.0,
                ..AxisScroll::default()
            },
            AxisScroll::default(),
            Some(AxisSource::Finger),
        );
        assert_eq!(
            finger_frame.resolve_steps(&mut accumulators),
            [(ScrollAxis::Vertical, 1), (ScrollAxis::Horizontal, 0)]
        );

        // Frame 2: legacy wheel omits `axis_source` (`None`) and reports a small
        // delta (1.0). Must default to Wheel (1 step) instead of inheriting Finger (0 steps).
        let mut legacy_frame = PointerFrameAxes::default();
        legacy_frame.record(
            Some(1),
            AxisScroll {
                absolute: 1.0,
                ..AxisScroll::default()
            },
            AxisScroll::default(),
            None,
        );
        assert_eq!(
            legacy_frame.resolve_steps(&mut accumulators),
            [(ScrollAxis::Vertical, 1), (ScrollAxis::Horizontal, 0)]
        );
    }

    #[test]
    fn configure_resize_scale_invalidation_and_zero_size_fallback_stay_distinct() {
        // Initial configure(0, 0) keeps 0x0 and is skipped by popup buffer priming.
        let (mut width, mut height, mut configured) = (0, 0, false);
        assert!(!apply_layer_configure(
            &mut width,
            &mut height,
            &mut configured,
            (0, 0),
        ));
        assert!(configured);
        assert_eq!((width, height), (0, 0));
        assert!(!can_prime_popup_buffer(
            SurfaceKind::Popup,
            configured,
            width,
            height,
        ));

        // First real configure resizes and enables priming.
        assert!(apply_layer_configure(
            &mut width,
            &mut height,
            &mut configured,
            (1920, 1080),
        ));
        assert_eq!((width, height), (1920, 1080));
        assert!(can_prime_popup_buffer(
            SurfaceKind::Popup,
            configured,
            width,
            height,
        ));

        // Subsequent configure(0, 0) preserves current dimensions without spurious invalidation.
        assert!(!apply_layer_configure(
            &mut width,
            &mut height,
            &mut configured,
            (0, 0),
        ));
        assert_eq!((width, height), (1920, 1080));

        // Actual resize triggers invalidation / full redraw.
        assert!(apply_layer_configure(
            &mut width,
            &mut height,
            &mut configured,
            (2560, 1440),
        ));
        assert_eq!((width, height), (2560, 1440));

        // Preferred buffer scale overrides wl_output scale and survives output refresh.
        let mut scale = 1;
        let mut preferred = None;
        assert!(apply_preferred_scale(&mut scale, &mut preferred, 2));
        assert_eq!(scale, 2);
        assert_eq!(preferred, Some(2));
        assert!(!apply_output_scale(&mut scale, preferred, 1));
        assert_eq!(scale, 2);

        // Without preferred scale, wl_output scale changes update and invalidate.
        let mut fallback_scale = 1;
        assert!(apply_output_scale(&mut fallback_scale, None, 2));
        assert_eq!(fallback_scale, 2);
        assert!(!apply_output_scale(&mut fallback_scale, None, 2));
    }

    #[test]
    fn reused_shm_buffer_forces_full_copy_to_clear_stale_pool_bytes() {
        use super::{DamageRect, buffer_copy_damage, copy_rgba_to_argb8888_region};

        let partial = DamageRect {
            x: 1,
            y: 1,
            width: 1,
            height: 1,
        };
        // Fresh pool memory (OS-zeroed) only needs the damaged rectangle.
        assert_eq!(buffer_copy_damage(4, 4, None, partial, false), partial);

        // A buffer allocated after SlotPool freed earlier slots must overwrite
        // the entire surface once so pixels outside `partial` cannot leak.
        let full = buffer_copy_damage(4, 4, None, partial, true);
        assert_eq!(
            full,
            DamageRect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            }
        );

        let mut reused_canvas = vec![0xdd; 4 * 4 * 4];
        let mut clean_frame = vec![0u8; 4 * 4 * 4];
        clean_frame[(4 + 1) * 4..][..4].copy_from_slice(&[10, 20, 30, 255]);
        copy_rgba_to_argb8888_region(&mut reused_canvas, &clean_frame, 4, full);
        assert_eq!(&reused_canvas[..4], &[0, 0, 0, 0]);
        assert_eq!(&reused_canvas[(4 + 1) * 4..][..4], &[30, 20, 10, 255]);
        assert_eq!(&reused_canvas[15 * 4..], &[0, 0, 0, 0]);
    }

    #[test]
    fn deferred_wayland_flush_polls_for_writability_and_unconfigured_surfaces_do_not_spin_redraw() {
        use super::{surface_needs_redraw, wayland_poll_events};
        use rustix::event::PollFlags;

        assert_eq!(wayland_poll_events(false), PollFlags::IN);
        assert_eq!(wayland_poll_events(true), PollFlags::IN | PollFlags::OUT);

        assert!(!surface_needs_redraw(true, false, true));
        assert!(!surface_needs_redraw(false, true, true));
        assert!(!surface_needs_redraw(true, true, false));
        assert!(surface_needs_redraw(true, true, true));
    }
}
