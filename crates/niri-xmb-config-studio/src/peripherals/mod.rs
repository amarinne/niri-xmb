//! Shared Config Studio state and background device monitor for the
//! dedicated `Tartarus` section (Razer Tartarus Pro visual mapper and
//! Logitech B100 foot pedal).
//!
//! Device presence and runtime remap status are polled strictly on a low-rate
//! background thread so UI clicks, hovers, and key selections never touch
//! `/sys/class/input` or `/dev/input`.

pub(crate) mod key_record;
mod pedal_ui;
mod tartarus_ui;
#[cfg(test)]
mod tests;

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use niri_xmb::peripherals::discovery::{
    LOGITECH_B100_PID, LOGITECH_VID, RAZER_VID, TARTARUS_PRO_PID, sysfs_usb_input_present,
};
use niri_xmb::peripherals::export::render_original_fallback_base;
use niri_xmb::peripherals::model::{
    CANVAS_HEIGHT, CANVAS_WIDTH, PEDAL_SWITCHES, PedalConfig, TARTARUS_CONTROLS, factory_default,
    load_hardware_scan, load_overrides, load_pedal_config, parse_binding, save_overrides,
    save_pedal_config,
};
use niri_xmb::peripherals::worker::{
    RemapStatus, ScanUpdate, TartarusScanner, pedal_remap_status, reload_pedal_remap,
    reload_tartarus_remap, start_pedal_remap, start_tartarus_remap, stop_pedal_remap,
    stop_tartarus_remap, tartarus_remap_status,
};
use niri_xmb::peripherals::{
    default_export_photo, pedal_config_file, tartarus_bindings_file, tartarus_photo_file,
    tartarus_scan_file,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const NOTICE_TTL: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum TartarusTab {
    #[default]
    TartarusPro,
    FootPedal,
}

impl TartarusTab {
    pub(crate) const ALL: [Self; 2] = [Self::TartarusPro, Self::FootPedal];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::TartarusPro => "Tartarus Pro",
            Self::FootPedal => "Foot Pedal",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TartarusActionTarget {
    Scan,
    Export,
    Remap,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MonitorSnapshot {
    pub(crate) tartarus_connected: bool,
    pub(crate) tartarus_remap: RemapStatus,
    pub(crate) pedal_connected: bool,
    pub(crate) pedal_remap: RemapStatus,
}

fn probe_monitor_snapshot() -> MonitorSnapshot {
    let sysfs = Path::new("/sys/class/input");
    let t_nodes = sysfs_usb_input_present(sysfs, RAZER_VID, TARTARUS_PRO_PID);
    let p_nodes = sysfs_usb_input_present(sysfs, LOGITECH_VID, LOGITECH_B100_PID);
    MonitorSnapshot {
        tartarus_connected: !t_nodes.is_empty(),
        tartarus_remap: tartarus_remap_status(),
        pedal_connected: !p_nodes.is_empty(),
        pedal_remap: pedal_remap_status(),
    }
}

pub(crate) struct PeripheralsState {
    pub(crate) tab: TartarusTab,
    loaded: bool,
    fixture_mode: bool,
    nav_suppressed: bool,

    // Tartarus Pro state
    pub(crate) scan: BTreeMap<String, String>,
    pub(crate) overrides: BTreeMap<String, String>,
    pub(crate) selected_control: String,
    pub(crate) hovered_control: Option<String>,
    pub(crate) tartarus_draft: String,
    pub(crate) tartarus_recording: bool,
    tartarus_notice: Option<(String, Option<Instant>)>,
    pub(crate) tartarus_input_feedback: String,
    pub(crate) tartarus_action_feedback: Option<(TartarusActionTarget, String)>,
    pub(crate) scan_active_control: Option<String>,
    scanner: Option<TartarusScanner>,
    pad_texture: Option<TextureHandle>,
    pad_uses_photo: bool,

    // Logitech B100 Foot Pedal state
    pub(crate) pedal: PedalConfig,
    pub(crate) selected_pedal: String,
    pub(crate) pedal_draft: String,
    pub(crate) pedal_recording: bool,
    pedal_notice: Option<(String, Option<Instant>)>,
    pub(crate) pedal_input_feedback: String,
    pub(crate) pedal_action_feedback: String,

    // Background device/status monitor (off the interaction path)
    monitor_snapshot: Arc<Mutex<MonitorSnapshot>>,
    monitor_stop: Arc<AtomicBool>,
    monitor_wake: Arc<AtomicBool>,
    monitor_thread: Option<JoinHandle<()>>,
}

impl Default for PeripheralsState {
    fn default() -> Self {
        Self {
            tab: TartarusTab::TartarusPro,
            loaded: false,
            fixture_mode: false,
            nav_suppressed: false,
            scan: BTreeMap::new(),
            overrides: BTreeMap::new(),
            selected_control: "08".to_string(),
            hovered_control: None,
            tartarus_draft: "W".to_string(),
            tartarus_recording: false,
            tartarus_notice: None,
            tartarus_input_feedback: String::new(),
            tartarus_action_feedback: None,
            scan_active_control: None,
            scanner: None,
            pad_texture: None,
            pad_uses_photo: false,
            pedal: PedalConfig::default(),
            selected_pedal: PEDAL_SWITCHES[0].id.to_string(),
            pedal_draft: PEDAL_SWITCHES[0].default_binding.to_string(),
            pedal_recording: false,
            pedal_notice: None,
            pedal_input_feedback: String::new(),
            pedal_action_feedback: String::new(),
            monitor_snapshot: Arc::new(Mutex::new(MonitorSnapshot::default())),
            monitor_stop: Arc::new(AtomicBool::new(false)),
            monitor_wake: Arc::new(AtomicBool::new(false)),
            monitor_thread: None,
        }
    }
}

impl Drop for PeripheralsState {
    fn drop(&mut self) {
        if let Some(mut scanner) = self.scanner.take() {
            scanner.stop();
        }
        self.monitor_stop.store(true, Ordering::Release);
        if let Some(handle) = self.monitor_thread.take() {
            let _ = handle.join();
        }
    }
}

impl PeripheralsState {
    pub(crate) fn is_recording(&self) -> bool {
        self.tartarus_recording || self.pedal_recording
    }

    pub(crate) fn cancel_transient_modes(&mut self) {
        self.tartarus_recording = false;
        self.pedal_recording = false;
        if self.scanner.is_some() || self.scan_active_control.is_some() {
            self.stop_scan();
        }
    }

    pub(crate) fn set_tab(&mut self, tab: TartarusTab) {
        if self.tab != tab {
            self.cancel_transient_modes();
            self.tab = tab;
        }
    }

    pub(crate) fn suppress_nav_for_frame(&mut self) {
        self.nav_suppressed = true;
    }

    pub(crate) fn take_nav_suppressed(&mut self) -> bool {
        std::mem::take(&mut self.nav_suppressed)
    }

    pub(crate) fn post_tartarus_notice(&mut self, msg: impl Into<String>) {
        let expires = (!self.fixture_mode).then(|| Instant::now() + NOTICE_TTL);
        self.tartarus_notice = Some((msg.into(), expires));
    }

    pub(crate) fn active_tartarus_notice(&mut self) -> Option<&str> {
        if let Some((_, Some(exp))) = &self.tartarus_notice
            && Instant::now() >= *exp
        {
            self.tartarus_notice = None;
        }
        self.tartarus_notice.as_ref().map(|(s, _)| s.as_str())
    }

    pub(crate) fn post_pedal_notice(&mut self, msg: impl Into<String>) {
        let expires = (!self.fixture_mode).then(|| Instant::now() + NOTICE_TTL);
        self.pedal_notice = Some((msg.into(), expires));
    }

    pub(crate) fn active_pedal_notice(&mut self) -> Option<&str> {
        if let Some((_, Some(exp))) = &self.pedal_notice
            && Instant::now() >= *exp
        {
            self.pedal_notice = None;
        }
        self.pedal_notice.as_ref().map(|(s, _)| s.as_str())
    }

    /// Load saved JSON data and start the low-rate background monitor lazily
    /// when the user first visits Tartarus Pro or Foot Pedal.
    pub(crate) fn ensure_loaded(&mut self, ctx: &egui::Context) {
        if !self.loaded {
            self.loaded = true;
            if !self.fixture_mode {
                self.scan = load_hardware_scan(&tartarus_scan_file());
                self.overrides = load_overrides(&tartarus_bindings_file());
                self.pedal = load_pedal_config(&pedal_config_file());
            }
            self.sync_tartarus_draft();
            self.sync_pedal_draft();
        }
        if !self.fixture_mode && self.monitor_thread.is_none() {
            let snap = Arc::clone(&self.monitor_snapshot);
            let stop = Arc::clone(&self.monitor_stop);
            let wake = Arc::clone(&self.monitor_wake);
            let repaint_ctx = ctx.clone();
            if let Ok(handle) = thread::Builder::new()
                .name("niri-xmb-periph-mon".into())
                .spawn(move || {
                    while !stop.load(Ordering::Acquire) {
                        let fresh = probe_monitor_snapshot();
                        if let Ok(mut guard) = snap.lock() {
                            *guard = fresh;
                        }
                        repaint_ctx.request_repaint();
                        for _ in 0..40 {
                            if stop.load(Ordering::Acquire) || wake.swap(false, Ordering::AcqRel) {
                                break;
                            }
                            thread::sleep(Duration::from_millis(50));
                        }
                    }
                })
            {
                self.monitor_thread = Some(handle);
            }
        }
    }

    pub(crate) fn snapshot(&self) -> MonitorSnapshot {
        self.monitor_snapshot
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    pub(crate) fn request_monitor_refresh(&self) {
        self.monitor_wake.store(true, Ordering::Release);
    }

    /// Seed deterministic offline state for headless proof screenshots and tests.
    #[cfg(test)]
    pub(crate) fn seed_fixture(
        &mut self,
        scan: BTreeMap<String, String>,
        overrides: BTreeMap<String, String>,
        pedal: PedalConfig,
        snapshot: MonitorSnapshot,
        use_local_photo: bool,
    ) {
        self.fixture_mode = true;
        self.loaded = true;
        self.scan = scan;
        self.overrides = overrides;
        self.pedal = pedal;
        self.pad_texture = None;
        self.pad_uses_photo = use_local_photo;
        self.tartarus_notice = None;
        self.pedal_notice = None;
        self.tartarus_input_feedback.clear();
        self.tartarus_action_feedback = None;
        self.pedal_input_feedback.clear();
        self.pedal_action_feedback.clear();
        if let Ok(mut guard) = self.monitor_snapshot.lock() {
            *guard = snapshot;
        }
        self.sync_tartarus_draft();
        self.sync_pedal_draft();
    }

    pub(crate) fn ensure_pad_texture(&mut self, ctx: &egui::Context) -> &TextureHandle {
        if self.pad_texture.is_none() {
            let photo_path = tartarus_photo_file();
            let allow_photo = !self.fixture_mode || self.pad_uses_photo;
            let loaded = if allow_photo && photo_path.is_file() {
                load_local_photo_image(&photo_path)
            } else {
                None
            };
            let (image, is_photo) = match loaded {
                Some(img) => (img, true),
                None => {
                    let pix = render_original_fallback_base();
                    let img = ColorImage::from_rgba_unmultiplied(
                        [CANVAS_WIDTH as usize, CANVAS_HEIGHT as usize],
                        pix.data(),
                    );
                    (img, false)
                }
            };
            self.pad_uses_photo = is_photo;
            self.pad_texture =
                Some(ctx.load_texture("tartarus-pro-canvas", image, TextureOptions::LINEAR));
        }
        self.pad_texture.as_ref().expect("pad texture initialized")
    }

    pub(crate) fn tartarus_hw(&self, name: &str) -> String {
        self.scan
            .get(name)
            .cloned()
            .or_else(|| factory_default(name).map(str::to_string))
            .unwrap_or_else(|| "-".to_string())
    }

    pub(crate) fn tartarus_effective(&self, name: &str) -> String {
        self.overrides
            .get(name)
            .cloned()
            .unwrap_or_else(|| self.tartarus_hw(name))
    }

    pub(crate) fn tartarus_is_remapped(&self, name: &str) -> bool {
        let hw = self.tartarus_hw(name);
        self.overrides.get(name).is_some_and(|v| v != &hw)
    }

    pub(crate) fn tartarus_custom_count(&self) -> usize {
        TARTARUS_CONTROLS
            .iter()
            .filter(|c| self.tartarus_is_remapped(c.name))
            .count()
    }

    pub(crate) fn select_control(&mut self, name: &str) {
        self.tartarus_recording = false;
        self.tartarus_input_feedback.clear();
        self.tartarus_action_feedback = None;
        self.tartarus_notice = None;
        self.selected_control = name.to_string();
        self.sync_tartarus_draft();
    }

    pub(crate) fn sync_tartarus_draft(&mut self) {
        self.tartarus_draft = self.tartarus_effective(&self.selected_control);
    }

    pub(crate) fn apply_tartarus_override(&mut self, control: &str, raw: Option<&str>) {
        let hw = self.tartarus_hw(control);
        match raw {
            None => {
                self.overrides.remove(control);
            }
            Some(text) => match parse_binding(text) {
                Ok(spec) => {
                    if spec.canonical == hw {
                        self.overrides.remove(control);
                    } else {
                        self.overrides.insert(control.to_string(), spec.canonical);
                    }
                }
                Err(err) => {
                    self.tartarus_input_feedback = err.to_string();
                    return;
                }
            },
        }
        self.tartarus_input_feedback.clear();
        self.tartarus_action_feedback = None;
        if !self.fixture_mode {
            if let Err(err) = save_overrides(&self.overrides, &tartarus_bindings_file()) {
                self.tartarus_input_feedback = err.to_string();
                return;
            }
            let reloaded = reload_tartarus_remap();
            if reloaded {
                self.post_tartarus_notice(format!("Saved {control} · Remap Reloaded"));
            } else {
                self.post_tartarus_notice(format!("Saved {control}"));
            }
            self.request_monitor_refresh();
        } else {
            self.post_tartarus_notice(format!("Saved {control}"));
        }
        self.sync_tartarus_draft();
    }

    pub(crate) fn reset_all_tartarus(&mut self) {
        self.tartarus_recording = false;
        self.tartarus_input_feedback.clear();
        self.tartarus_action_feedback = None;
        if self.tartarus_custom_count() == 0 {
            return;
        }
        self.overrides.clear();
        if !self.fixture_mode {
            if let Err(err) = save_overrides(&self.overrides, &tartarus_bindings_file()) {
                self.tartarus_action_feedback =
                    Some((TartarusActionTarget::Remap, err.to_string()));
                return;
            }
            let reloaded = reload_tartarus_remap();
            if reloaded {
                self.post_tartarus_notice("All Overrides Cleared · Remap Reloaded");
            } else {
                self.post_tartarus_notice("All Overrides Cleared");
            }
            self.request_monitor_refresh();
        } else {
            self.post_tartarus_notice("All Overrides Cleared");
        }
        self.sync_tartarus_draft();
    }

    pub(crate) fn export_tartarus_png(&mut self) {
        self.tartarus_action_feedback = None;
        if self.fixture_mode {
            self.post_tartarus_notice("Exported PNG");
            return;
        }
        let out = default_export_photo();
        let photo = tartarus_photo_file();
        let photo_opt = photo.is_file().then_some(photo.as_path());
        match niri_xmb::peripherals::export::export_annotated_png(
            photo_opt,
            &self.scan,
            &self.overrides,
            &out,
        ) {
            Ok(()) => {
                self.post_tartarus_notice(format!("Exported {}", out.display()));
            }
            Err(err) => {
                self.tartarus_action_feedback =
                    Some((TartarusActionTarget::Export, err.to_string()));
            }
        }
    }

    pub(crate) fn toggle_tartarus_remap(&mut self, niri_xmb_exe: &Path) {
        if self.scanner.is_some() {
            self.stop_scan();
        }
        self.tartarus_action_feedback = None;
        if self.fixture_mode {
            if let Ok(mut snap) = self.monitor_snapshot.lock() {
                snap.tartarus_remap.active = !snap.tartarus_remap.active;
            }
            return;
        }
        let st = tartarus_remap_status();
        if st.active && st.owner.as_deref() == Some("niri-xmb") {
            stop_tartarus_remap();
            self.post_tartarus_notice("Remap Stopped");
        } else {
            match start_tartarus_remap(niri_xmb_exe) {
                Ok(_) => {
                    self.post_tartarus_notice("Remap Started");
                }
                Err(err) => {
                    self.tartarus_action_feedback =
                        Some((TartarusActionTarget::Remap, err.to_string()));
                }
            }
        }
        self.request_monitor_refresh();
    }

    pub(crate) fn stop_tartarus_remap_any(&mut self) {
        self.tartarus_action_feedback = None;
        if self.fixture_mode {
            if let Ok(mut snap) = self.monitor_snapshot.lock() {
                snap.tartarus_remap.active = false;
            }
            return;
        }
        stop_tartarus_remap();
        self.post_tartarus_notice("Remap Stopped");
        self.request_monitor_refresh();
    }

    pub(crate) fn start_or_stop_scan(&mut self) {
        if self.scanner.is_some() || self.scan_active_control.is_some() {
            self.stop_scan();
            return;
        }
        self.tartarus_recording = false;
        self.tartarus_input_feedback.clear();
        self.tartarus_action_feedback = None;
        if self.fixture_mode {
            self.scan_active_control = Some("01".to_string());
            self.selected_control = "01".to_string();
            self.sync_tartarus_draft();
            self.tartarus_notice = None;
            return;
        }
        match TartarusScanner::start(self.scan.clone()) {
            Ok(scanner) => {
                self.scanner = Some(scanner);
                self.scan_active_control = Some(TARTARUS_CONTROLS[0].name.to_string());
                self.selected_control = TARTARUS_CONTROLS[0].name.to_string();
                self.sync_tartarus_draft();
                self.tartarus_notice = None;
                self.request_monitor_refresh();
            }
            Err(err) => {
                self.tartarus_action_feedback = Some((TartarusActionTarget::Scan, err.to_string()));
            }
        }
    }

    pub(crate) fn skip_scan_control(&mut self) {
        if let Some(scanner) = &self.scanner {
            scanner.skip();
        }
    }

    pub(crate) fn stop_scan(&mut self) {
        if let Some(mut scanner) = self.scanner.take() {
            scanner.stop();
        }
        self.scan_active_control = None;
        self.post_tartarus_notice("Scan Stopped");
        self.request_monitor_refresh();
    }

    pub(crate) fn poll_scanner(&mut self, ctx: &egui::Context) {
        let Some(scanner) = &self.scanner else {
            return;
        };
        let updates = scanner.drain_updates();
        let mut finished = false;
        for upd in updates {
            match upd {
                ScanUpdate::Prompt { control, .. } => {
                    self.scan_active_control = Some(control.to_string());
                    self.selected_control = control.to_string();
                    self.sync_tartarus_draft();
                }
                ScanUpdate::Captured { control, value } => {
                    self.scan.insert(control.to_string(), value);
                    self.sync_tartarus_draft();
                }
                ScanUpdate::Finished { message, .. } => {
                    self.post_tartarus_notice(message);
                    self.scan_active_control = None;
                    finished = true;
                }
            }
        }
        if finished {
            if let Some(mut scanner) = self.scanner.take() {
                scanner.stop();
            }
            self.request_monitor_refresh();
        } else {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    // ── Foot Pedal Helpers ──────────────────────────────────────────────────

    pub(crate) fn select_pedal(&mut self, id: &str) {
        self.pedal_recording = false;
        self.pedal_input_feedback.clear();
        self.pedal_action_feedback.clear();
        self.pedal_notice = None;
        self.selected_pedal = id.to_string();
        self.sync_pedal_draft();
    }

    pub(crate) fn sync_pedal_draft(&mut self) {
        self.pedal_draft = self.pedal.effective(&self.selected_pedal);
    }

    pub(crate) fn apply_pedal_binding(&mut self, switch_id: &str, raw: &str) {
        let spec = match parse_binding(raw) {
            Ok(s) => s,
            Err(err) => {
                self.pedal_input_feedback = err.to_string();
                return;
            }
        };
        self.pedal
            .switches
            .insert(switch_id.to_string(), spec.canonical);
        self.pedal_input_feedback.clear();
        self.pedal_action_feedback.clear();
        if !self.fixture_mode {
            if let Err(err) = save_pedal_config(&self.pedal, &pedal_config_file()) {
                self.pedal_input_feedback = err.to_string();
                return;
            }
            let reloaded = reload_pedal_remap();
            if reloaded {
                self.post_pedal_notice("Saved · Remap Reloaded");
            } else {
                self.post_pedal_notice("Saved");
            }
            self.request_monitor_refresh();
        } else {
            self.post_pedal_notice("Saved");
        }
        self.sync_pedal_draft();
    }

    pub(crate) fn reset_all_pedals(&mut self) {
        self.pedal_recording = false;
        self.pedal_input_feedback.clear();
        self.pedal_action_feedback.clear();
        if self.pedal == PedalConfig::default() {
            return;
        }
        self.pedal = PedalConfig::default();
        if !self.fixture_mode {
            if let Err(err) = save_pedal_config(&self.pedal, &pedal_config_file()) {
                self.pedal_action_feedback = err.to_string();
                return;
            }
            let reloaded = reload_pedal_remap();
            if reloaded {
                self.post_pedal_notice("Reset to Defaults · Remap Reloaded");
            } else {
                self.post_pedal_notice("Reset to Defaults");
            }
            self.request_monitor_refresh();
        } else {
            self.post_pedal_notice("Reset to Defaults");
        }
        self.sync_pedal_draft();
    }

    pub(crate) fn toggle_pedal_remap(&mut self, niri_xmb_exe: &Path) {
        self.pedal_action_feedback.clear();
        if self.fixture_mode {
            if let Ok(mut snap) = self.monitor_snapshot.lock() {
                snap.pedal_remap.active = !snap.pedal_remap.active;
            }
            return;
        }
        if pedal_remap_status().active {
            stop_pedal_remap();
            self.post_pedal_notice("Remap Stopped");
        } else {
            match start_pedal_remap(niri_xmb_exe) {
                Ok(_) => {
                    self.post_pedal_notice("Remap Started");
                }
                Err(err) => {
                    self.pedal_action_feedback = err.to_string();
                }
            }
        }
        self.request_monitor_refresh();
    }
}

fn load_local_photo_image(path: &Path) -> Option<ColorImage> {
    let bytes = std::fs::read(path).ok()?;
    let dyn_img = image::load_from_memory(&bytes).ok()?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some(ColorImage::from_rgba_unmultiplied(
        [w as usize, h as usize],
        rgba.as_raw(),
    ))
}

/// Resolve the `niri-xmb` executable path used to spawn detached workers.
pub(crate) fn resolve_niri_xmb_bin(configured: &Path) -> PathBuf {
    if configured.is_file() {
        return configured.to_path_buf();
    }
    PathBuf::from("niri-xmb")
}
