//! FlyDigi Vader 4 device page: status, slots, mapping, curves, motion,
//! vibration, macros and lighting.
//!
//! USB work runs on one worker thread. The page only sends a write job after
//! the inline confirmation row's Confirm button is clicked; the sidebar's Hot
//! save mode edits config.toml and is passed in only so the page can say so.
//! Reads happen when the page is first opened and from Refresh / Read slot.

mod curves;
mod derived;
mod fields;
mod io;
pub(crate) mod labels;
mod lighting;
mod macros;
mod mapping;
mod profile;
mod status;
mod tuning;

use crate::widgets::collapse_state_id;
use eframe::egui;
use niri_xmb::flydigi::cli::{read_led_stable, read_stable, write_led, write_slot};
use niri_xmb::flydigi::config::{ControllerConfig, PROFILE_SLOTS};
use niri_xmb::flydigi::led::LedConfigV2;
use niri_xmb::flydigi::protocol::{ConfigReader, FlydigiTransport};
use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};

pub(super) const SECTION_PROFILE: &str = "ui.section.flydigi.profile";
pub(super) const SECTION_MAPPING: &str = "ui.section.flydigi.mapping";
pub(super) const SECTION_STICKS: &str = "ui.section.flydigi.sticks";
pub(super) const SECTION_TRIGGERS: &str = "ui.section.flydigi.triggers";
pub(super) const SECTION_MOTION: &str = "ui.section.flydigi.motion";
pub(super) const SECTION_VIBRATION: &str = "ui.section.flydigi.vibration";
pub(super) const SECTION_MACROS: &str = "ui.section.flydigi.macros";
pub(super) const SECTION_LIGHTING: &str = "ui.section.flydigi.lighting";
pub(super) const SECTION_BACKUPS: &str = "ui.section.flydigi.backups";

const ALL_SECTIONS: &[&str] = &[
    SECTION_PROFILE,
    SECTION_MAPPING,
    SECTION_STICKS,
    SECTION_TRIGGERS,
    SECTION_MOTION,
    SECTION_VIBRATION,
    SECTION_MACROS,
    SECTION_LIGHTING,
    SECTION_BACKUPS,
];

/// Display label from the i18n catalog, with an English fallback.
pub(super) fn t(key: &str, fallback: &'static str) -> &'static str {
    crate::i18n::label_for_key(key, fallback)
}

/// Attach the catalog's opt-in hover tip, if it has one.
pub(super) fn with_tip(response: egui::Response, key: &str) -> egui::Response {
    match crate::i18n::hover_for_key(key) {
        Some(tip) => response.on_hover_text(tip),
        None => response,
    }
}

#[derive(Clone, Default)]
pub(crate) struct SlotSummary {
    pub(crate) name: String,
    pub(crate) version: String,
}

#[derive(Clone, Default)]
pub(crate) struct Summary {
    pub(crate) firmware: String,
    pub(crate) mac: String,
    pub(crate) battery: u8,
    pub(crate) connect: u8,
    pub(crate) active: u8,
    pub(crate) slots: Vec<SlotSummary>,
}

pub(crate) struct SaveReport {
    pub(crate) message: String,
    pub(crate) backup: Option<String>,
}

#[derive(Debug)]
enum Job {
    Refresh(u64),
    Load {
        id: u64,
        slot: usize,
    },
    Save {
        id: u64,
        slot: usize,
        config: Option<Box<ControllerConfig>>,
        led: Option<Box<LedConfigV2>>,
        original: Box<Snapshot>,
    },
}

enum Event {
    Summary {
        id: u64,
        result: Result<Summary, String>,
    },
    Profile {
        id: u64,
        slot: usize,
        result: Result<Box<ControllerConfig>, String>,
    },
    Lighting {
        id: u64,
        slot: usize,
        result: Result<Box<LedConfigV2>, String>,
    },
    Saved {
        id: u64,
        slot: usize,
        result: Result<(SaveReport, Box<Snapshot>), String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Activity {
    Refresh,
    Read(usize),
    Write(usize),
}

impl Activity {
    pub(super) fn label(self) -> String {
        match self {
            Self::Refresh => t("ui.flydigi.refreshing", "Refreshing").to_string(),
            Self::Read(slot) => {
                format!("{} {}", t("ui.flydigi.reading", "Reading Slot"), slot + 1)
            }
            Self::Write(slot) => {
                format!("{} {}", t("ui.flydigi.writing", "Writing Slot"), slot + 1)
            }
        }
    }
}

pub(crate) struct Notice {
    pub(crate) text: String,
    pub(crate) error: bool,
}

impl Notice {
    pub(crate) fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: true,
        }
    }

    fn ok(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: false,
        }
    }
}

/// Data source behind the page. The real one opens the controller's vendor
/// interface on the worker thread; tests and the headless fixture render use a
/// stub that never touches usbfs.
pub(crate) trait Source: Send + 'static {
    fn summary(&mut self) -> Result<Summary, String>;
    fn load_profile(&mut self, slot: usize) -> Result<ControllerConfig, String>;
    fn load_lighting(&mut self, slot: usize) -> Result<LedConfigV2, String>;
    fn cancel_load(&mut self) {}
    fn save(
        &mut self,
        slot: usize,
        config: Option<&ControllerConfig>,
        led: Option<&LedConfigV2>,
        original: &Snapshot,
    ) -> Result<SaveReport, String>;
}

#[derive(Default)]
struct UsbSource {
    transport: Option<FlydigiTransport>,
}

impl Source for UsbSource {
    fn summary(&mut self) -> Result<Summary, String> {
        refresh()
    }

    fn load_profile(&mut self, slot: usize) -> Result<ControllerConfig, String> {
        self.transport = None;
        let mut transport = FlydigiTransport::open().map_err(|error| format!("{error:#}"))?;
        let result = read_profile(&mut transport, slot);
        self.transport = Some(transport);
        result
    }

    fn load_lighting(&mut self, slot: usize) -> Result<LedConfigV2, String> {
        let Some(mut transport) = self.transport.take() else {
            return Err("Controller unavailable".to_string());
        };
        read_lighting(&mut transport, slot)
    }

    fn cancel_load(&mut self) {
        self.transport = None;
    }

    fn save(
        &mut self,
        slot: usize,
        config: Option<&ControllerConfig>,
        led: Option<&LedConfigV2>,
        original: &Snapshot,
    ) -> Result<SaveReport, String> {
        let mut transport = FlydigiTransport::open().map_err(|error| format!("{error:#}"))?;
        if let Some(config) = config {
            write_slot(
                &mut transport,
                slot,
                config,
                true,
                original.config.as_ref().map(|config| config.raw()),
            )
            .map_err(|error| format!("{error:#}"))?;
        }
        let mut message = format!("Slot {} saved and verified", slot + 1);
        let mut backup = None;
        if let Some(led) = led {
            let path = write_led(
                &mut transport,
                slot as u8,
                led,
                original.led.as_ref().map(|led| led.raw()),
            )
            .map_err(|error| format!("{error:#}"))?;
            message = format!("{message}; lighting saved");
            backup = Some(path.display().to_string());
        }
        Ok(SaveReport { message, backup })
    }
}

fn worker(
    mut source: Box<dyn Source>,
    jobs: Receiver<Job>,
    events: Sender<Event>,
    latest: std::sync::Arc<std::sync::atomic::AtomicU64>,
) {
    while let Ok(job) = jobs.recv() {
        let event = match job {
            Job::Refresh(id) => Event::Summary {
                id,
                result: source.summary(),
            },
            Job::Load { id, slot } => {
                if id != latest.load(std::sync::atomic::Ordering::Relaxed) {
                    continue;
                }
                let result = source.load_profile(slot).map(Box::new);
                let failed = result.is_err();
                if events.send(Event::Profile { id, slot, result }).is_err() {
                    break;
                }
                if failed || id != latest.load(std::sync::atomic::Ordering::Relaxed) {
                    source.cancel_load();
                    continue;
                }
                Event::Lighting {
                    id,
                    slot,
                    result: source.load_lighting(slot).map(Box::new),
                }
            }
            Job::Save {
                id,
                slot,
                config,
                led,
                original,
            } => Event::Saved {
                id,
                slot,
                result: source
                    .save(slot, config.as_deref(), led.as_deref(), &original)
                    .and_then(|report| {
                        let written = Snapshot {
                            config: config.map(|config| *config),
                            led: led.map(|led| *led),
                        }
                        .normalize()?;
                        Ok((report, Box::new(written)))
                    }),
            },
        };
        if events.send(event).is_err() {
            break;
        }
    }
}

pub(crate) struct Page {
    jobs: Sender<Job>,
    events: Receiver<Event>,
    summary: Option<Summary>,
    summary_error: Option<String>,
    selected: usize,
    pub(crate) config: Option<ControllerConfig>,
    baseline_config: Option<ControllerConfig>,
    led: Option<LedConfigV2>,
    baseline_led: Option<LedConfigV2>,
    activity: Option<Activity>,
    request_id: u64,
    latest: std::sync::Arc<std::sync::atomic::AtomicU64>,
    revision: u64,
    derived: derived::Derived,
    started: Option<std::time::Instant>,
    profile_loading: bool,
    slots: [Option<Snapshot>; PROFILE_SLOTS],
    notice: Option<Notice>,
    requested_initial: bool,
    pending_write: Option<usize>,
    last_backup: Option<String>,
    show_identity: bool,
    /// Identity keys added to the mapping list with "+ Add".
    pinned_keys: std::collections::BTreeSet<usize>,
    /// The LED unit the per-unit editor shows: group, unit.
    led_unit: (usize, usize),
    /// The selected sample of each response curve: left and right stick,
    /// left and right trigger.
    curve_point: [usize; 4],
    /// File the slot toolbar exports to and imports from.
    profile_path: String,
    /// Last Import Slot or Export Slot failure, shown on the path box.
    profile_error: Option<String>,
    collapse: Option<CollapsePlan>,
    /// Content-region stops recorded during `show`, in build order. The
    /// page cannot reach `StudioApp`, so `ui.rs` drains this into the
    /// engine's stop list after the section builds.
    pub(crate) content_stops: ContentStops,
}

/// The page values a cancelled step editor puts back: the profile and the
/// lighting.
#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    config: Option<ControllerConfig>,
    led: Option<LedConfigV2>,
}

impl Snapshot {
    fn normalize(self) -> Result<Self, String> {
        let config = self
            .config
            .map(|config| {
                config
                    .to_bytes()
                    .and_then(|bytes| ControllerConfig::parse(&bytes))
            })
            .transpose()
            .map_err(|error| format!("{error:#}"))?;
        let led = self
            .led
            .map(|led| led.to_bytes().and_then(|bytes| LedConfigV2::parse(&bytes)))
            .transpose()
            .map_err(|error| format!("{error:#}"))?;
        Ok(Self { config, led })
    }
}

impl Page {
    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot {
            config: self.config.clone(),
            led: self.led.clone(),
        }
    }

    pub(crate) fn restore(&mut self, snapshot: Snapshot) {
        self.config = snapshot.config;
        self.led = snapshot.led;
        self.invalidate();
    }

    #[cfg(test)]
    pub(crate) fn led(&self) -> Option<&LedConfigV2> {
        self.led.as_ref()
    }
}

/// Native stops one FlyDigi frame records: widget id plus rect.
pub(super) type ContentStops = Vec<(egui::Id, egui::Rect)>;

impl Default for Page {
    fn default() -> Self {
        Self::new()
    }
}

impl Page {
    pub(crate) fn new() -> Self {
        Self::with_source(UsbSource::default())
    }

    fn with_source(source: impl Source) -> Self {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (event_tx, events) = mpsc::channel::<Event>();
        let latest = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let worker_latest = std::sync::Arc::clone(&latest);
        std::thread::Builder::new()
            .name("flydigi-config".to_string())
            .spawn(move || worker(Box::new(source), job_rx, event_tx, worker_latest))
            .ok();
        Self {
            jobs,
            events,
            summary: None,
            summary_error: None,
            selected: 0,
            config: None,
            baseline_config: None,
            led: None,
            baseline_led: None,
            activity: None,
            request_id: 0,
            latest,
            revision: 0,
            derived: derived::Derived::default(),
            started: None,
            profile_loading: false,
            slots: std::array::from_fn(|_| None),
            notice: None,
            requested_initial: false,
            pending_write: None,
            last_backup: None,
            show_identity: false,
            pinned_keys: std::collections::BTreeSet::new(),
            led_unit: (0, 0),
            curve_point: [0; 4],
            profile_path: io::default_profile_path(0),
            profile_error: None,
            collapse: None,
            content_stops: Vec::new(),
        }
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, hot_save: bool) {
        self.content_stops.clear();
        self.poll();
        self.update_derived();
        if let Some(collapse) = &self.collapse {
            collapse.apply(ui.ctx());
        }
        if !self.requested_initial {
            self.requested_initial = true;
            self.refresh();
        }
        self.header(ui);
        self.status_card(ui, hot_save);
        self.slot_bar(ui);
        self.write_bar(ui);
        self.notice(ui);
        if self.config.is_some() {
            if self.profile_loading || matches!(self.activity, Some(Activity::Write(_))) {
                ui.add_enabled_ui(false, |ui| self.editor(ui));
            } else {
                self.editor(ui);
            }
        }
        if fields::take_edits(ui.ctx()) {
            self.invalidate();
            self.update_derived();
            ui.ctx().request_repaint();
        }
        if self.busy() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        self.profile_card(ui);
        self.mapping_card(ui);
        self.sticks_card(ui);
        self.triggers_card(ui);
        self.motion_card(ui);
        self.vibration_card(ui);
        self.macros_card(ui);
        self.lighting_card(ui);
        self.backups_card(ui);
    }

    pub(super) fn busy(&self) -> bool {
        self.activity.is_some()
    }

    /// The loaded profile or lighting differs from the slot's stored copy.
    pub(super) fn dirty(&self) -> bool {
        let config_changed = matches!(
            (&self.config, &self.baseline_config),
            (Some(config), Some(baseline)) if config != baseline
        );
        let led_changed = matches!(
            (&self.led, &self.baseline_led),
            (Some(led), Some(baseline)) if led != baseline
        );
        config_changed || led_changed
    }

    pub(crate) fn validation_error(&self) -> Option<String> {
        if let Some(config) = &self.config
            && let Err(error) = config.to_bytes()
        {
            return Some(format!("{error:#}"));
        }
        if let Some(led) = &self.led
            && let Err(error) = led.to_bytes()
        {
            return Some(format!("{error:#}"));
        }
        None
    }

    fn can_request_save(&self) -> bool {
        self.config.is_some()
            && self.dirty()
            && self.validation_error().is_none()
            && self.pending_write.is_none()
            && !self.busy()
    }

    /// Open the inline confirmation row. It never sends a write job.
    pub(super) fn request_save(&mut self) -> bool {
        if !self.can_request_save() {
            return false;
        }
        self.pending_write = Some(self.selected);
        self.notice = None;
        true
    }

    pub(super) fn cancel_save(&mut self) {
        self.pending_write = None;
    }

    /// Send the write only after the explicit Confirm click.
    pub(super) fn confirm_save(&mut self) {
        let Some(slot) = self.pending_write else {
            return;
        };
        if self.busy() {
            return;
        }
        if slot != self.selected || !self.dirty() {
            self.pending_write = None;
            return;
        }
        let Some(config) = &self.config else {
            self.pending_write = None;
            return;
        };
        if let Some(error) = self.validation_error() {
            self.notice = Some(Notice::error(error));
            return;
        }
        let config = (self.config != self.baseline_config).then(|| {
            let mut config = config.clone();
            if let Some(stored) = &self.baseline_config {
                config.rebase_raw(stored);
            }
            Box::new(config)
        });
        let led = (self.led != self.baseline_led)
            .then(|| {
                self.led.clone().map(|mut led| {
                    if let Some(stored) = &self.baseline_led {
                        led.rebase_raw(stored);
                    }
                    Box::new(led)
                })
            })
            .flatten();
        self.pending_write = None;
        self.begin(Activity::Write(slot));
        self.notice = None;
        let job = Job::Save {
            id: self.request_id,
            slot,
            config,
            led,
            original: Box::new(Snapshot {
                config: self.baseline_config.clone(),
                led: self.baseline_led.clone(),
            }),
        };
        if self.jobs.send(job).is_err() {
            self.activity = None;
            self.notice = Some(Notice::error("Controller worker stopped"));
        }
    }

    pub(super) fn refresh(&mut self) {
        if self.busy() {
            return;
        }
        self.begin(Activity::Refresh);
        self.notice = None;
        self.profile_error = None;
        if self.jobs.send(Job::Refresh(self.request_id)).is_err() {
            self.activity = None;
            self.notice = Some(Notice::error("Controller worker stopped"));
        }
    }

    pub(super) fn read_selected(&mut self) {
        self.read_slot(self.selected);
    }

    fn begin(&mut self, activity: Activity) {
        self.request_id += 1;
        self.latest
            .store(self.request_id, std::sync::atomic::Ordering::Relaxed);
        self.activity = Some(activity);
        self.started = Some(std::time::Instant::now());
    }

    pub(super) fn read_slot(&mut self, slot: usize) {
        if slot >= PROFILE_SLOTS
            || matches!(self.activity, Some(Activity::Write(_) | Activity::Refresh))
        {
            return;
        }
        if self.dirty() && slot != self.selected {
            self.notice = Some(Notice::error(t(
                "ui.flydigi.slot_switch_blocked",
                "Save or discard the current slot's edits before switching slots.",
            )));
            return;
        }
        self.pending_write = None;
        self.profile_error = None;
        if slot != self.selected {
            self.selected = slot;
            let snapshot = self.slots[slot].clone().unwrap_or(Snapshot {
                config: None,
                led: None,
            });
            self.restore(snapshot);
            self.baseline_config = self.config.clone();
            self.baseline_led = self.led.clone();
            if self.config.is_some() {
                // Switching to a clean cached slot needs no device round trip.
                self.request_id += 1;
                self.latest
                    .store(self.request_id, std::sync::atomic::Ordering::Relaxed);
                self.activity = None;
                self.profile_loading = false;
                self.started = None;
                self.notice = None;
                return;
            }
        }
        self.slots[slot] = None;
        self.begin(Activity::Read(slot));
        self.profile_loading = true;
        self.notice = None;
        if self
            .jobs
            .send(Job::Load {
                id: self.request_id,
                slot,
            })
            .is_err()
        {
            self.fail_worker("Controller worker stopped");
        }
    }

    fn fail_worker(&mut self, error: &str) {
        self.activity = None;
        self.started = None;
        self.profile_loading = false;
        self.pending_write = None;
        self.request_id += 1;
        self.latest
            .store(self.request_id, std::sync::atomic::Ordering::Relaxed);
        self.notice = Some(Notice::error(error));
    }

    fn poll(&mut self) {
        loop {
            let event = match self.events.try_recv() {
                Ok(event) => event,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if self.busy() {
                        self.fail_worker("Controller worker stopped");
                    }
                    break;
                }
            };
            match event {
                Event::Summary { id, result } => {
                    if id != self.request_id || self.activity != Some(Activity::Refresh) {
                        continue;
                    }
                    self.activity = None;
                    self.started = None;
                    match result {
                        Ok(mut summary) => {
                            // Keep names already learned from profile reads.
                            if let Some(previous) = &self.summary {
                                summary.slots.clone_from(&previous.slots);
                            }
                            let active = usize::from(summary.active).min(PROFILE_SLOTS - 1);
                            self.slots.fill(None);
                            self.summary = Some(summary);
                            self.summary_error = None;
                            self.notice = None;
                            if self.config.is_none() {
                                self.read_slot(active);
                            }
                        }
                        Err(error) => {
                            self.summary = None;
                            self.summary_error = Some(error);
                            self.notice = None;
                        }
                    }
                }
                Event::Profile { id, slot, result } => {
                    if id != self.request_id
                        || self.activity != Some(Activity::Read(slot))
                        || slot != self.selected
                    {
                        continue;
                    }
                    self.invalidate();
                    self.profile_loading = false;
                    self.pinned_keys.clear();
                    match result {
                        Ok(config) => {
                            if let Some(summary) = self
                                .summary
                                .as_mut()
                                .and_then(|summary| summary.slots.get_mut(slot))
                            {
                                summary.name.clone_from(&config.name);
                                summary.version =
                                    format!("{}.{}", config.version[1], config.version[0]);
                            }
                            self.baseline_config = Some(*config.clone());
                            self.config = Some(*config);
                            // Lighting from an earlier read must not be saved with this profile.
                            self.led = None;
                            self.baseline_led = None;
                        }
                        Err(error) => {
                            self.notice = Some(Notice::error(format!("profile: {error}")))
                        }
                    }
                }
                Event::Lighting { id, slot, result } => {
                    if id != self.request_id
                        || self.activity != Some(Activity::Read(slot))
                        || slot != self.selected
                    {
                        continue;
                    }
                    self.invalidate();
                    self.activity = None;
                    self.started = None;
                    self.profile_loading = false;
                    match result {
                        Ok(led) => {
                            self.baseline_led = Some(*led.clone());
                            self.led = Some(*led);
                            self.slots[slot] = Some(Snapshot {
                                config: self.baseline_config.clone(),
                                led: self.baseline_led.clone(),
                            });
                        }
                        Err(error) => {
                            let message = match self.notice.take() {
                                Some(notice) => format!("{}; lighting: {error}", notice.text),
                                None => format!("lighting: {error}"),
                            };
                            self.notice = Some(Notice::error(message));
                        }
                    }
                }
                Event::Saved { id, slot, result } => {
                    if id != self.request_id
                        || self.activity != Some(Activity::Write(slot))
                        || slot != self.selected
                    {
                        continue;
                    }
                    self.invalidate();
                    self.activity = None;
                    self.started = None;
                    match result {
                        Ok((report, written)) => {
                            // A cancelled field editor can restore earlier edits
                            // while USB is writing. Only the submitted snapshot
                            // becomes stored; keep any intervening UI changes.
                            if let Some(stored) = written.config {
                                if let Some(config) = &mut self.config {
                                    config.rebase_raw(&stored);
                                }
                                self.baseline_config = Some(stored);
                            }
                            if let Some(stored) = written.led {
                                if let Some(led) = &mut self.led {
                                    led.rebase_raw(&stored);
                                }
                                self.baseline_led = Some(stored);
                            }
                            if let Some(config) = &self.baseline_config
                                && let Some(summary) = self
                                    .summary
                                    .as_mut()
                                    .and_then(|summary| summary.slots.get_mut(slot))
                            {
                                summary.name.clone_from(&config.name);
                            }
                            if report.backup.is_some() {
                                self.last_backup = report.backup;
                            }
                            if self.config.is_some() && self.led.is_some() {
                                self.slots[slot] = Some(Snapshot {
                                    config: self.baseline_config.clone(),
                                    led: self.baseline_led.clone(),
                                });
                            }
                            self.notice = Some(Notice::ok(report.message));
                        }
                        Err(error) => self.notice = Some(Notice::error(error)),
                    }
                }
            }
        }
        // A lost/blocked read cannot leave the page spinning forever. Late
        // events carry the old request id and cannot replace newer edits.
        if !matches!(self.activity, Some(Activity::Write(_)))
            && self
                .started
                .is_some_and(|start| start.elapsed() >= std::time::Duration::from_secs(20))
        {
            self.fail_worker("Controller read timed out; retry the read");
        }
    }
}

fn refresh() -> Result<Summary, String> {
    let mut transport = FlydigiTransport::open().map_err(|error| format!("{error:#}"))?;
    read_summary(&mut transport)
}

fn read_profile(
    transport: &mut impl ConfigReader,
    slot: usize,
) -> Result<ControllerConfig, String> {
    read_stable(transport, slot as u8)
        .and_then(|blob| ControllerConfig::parse(&blob))
        .map_err(|error| format!("{error:#}"))
}

fn read_lighting(transport: &mut impl ConfigReader, slot: usize) -> Result<LedConfigV2, String> {
    read_led_stable(transport, slot as u8)
        .and_then(|blob| LedConfigV2::parse(&blob))
        .map_err(|error| format!("{error:#}"))
}

fn read_summary(transport: &mut impl ConfigReader) -> Result<Summary, String> {
    let info = transport.identify().map_err(|error| format!("{error:#}"))?;
    if usize::from(info.selected_profile) >= PROFILE_SLOTS {
        return Err(format!(
            "Controller reported invalid active slot {}",
            info.selected_profile
        ));
    }
    let slots = vec![SlotSummary::default(); PROFILE_SLOTS];
    Ok(Summary {
        firmware: info.firmware(),
        mac: info.mac_string(),
        battery: info.battery,
        connect: info.connect_type,
        active: info.selected_profile,
        slots,
    })
}

#[derive(Clone)]
struct CollapsePlan {
    /// `None` collapses every card; `Some(id)` leaves that card expanded.
    expand: Option<&'static str>,
    /// Leave every card expanded and ignore `expand`.
    expand_all: bool,
}

impl CollapsePlan {
    fn apply(&self, ctx: &egui::Context) {
        let mut sections = ctx
            .data(|data| data.get_temp::<BTreeMap<String, bool>>(collapse_state_id()))
            .unwrap_or_default();
        for id in ALL_SECTIONS {
            let collapsed = !self.expand_all && self.expand.is_none_or(|expand| expand != *id);
            sections.insert((*id).to_string(), collapsed);
        }
        ctx.data_mut(|data| data.insert_temp(collapse_state_id(), sections));
    }
}

#[cfg(test)]
pub(crate) mod fixture;

#[cfg(test)]
mod tests {
    use super::*;
    use niri_xmb::flydigi::config::{KeyTarget, Macro, MacroStep};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Source stub: returns the captured slot 0 data and counts save jobs.
    pub(super) struct TestSource {
        saves: Arc<AtomicUsize>,
        loads: Arc<AtomicUsize>,
    }

    impl TestSource {
        pub(super) fn new() -> (Self, Arc<AtomicUsize>, Arc<AtomicUsize>) {
            let saves = Arc::new(AtomicUsize::new(0));
            let loads = Arc::new(AtomicUsize::new(0));
            (
                Self {
                    saves: Arc::clone(&saves),
                    loads: Arc::clone(&loads),
                },
                saves,
                loads,
            )
        }
    }

    impl Source for TestSource {
        fn summary(&mut self) -> Result<Summary, String> {
            fixture::summary()
        }

        fn load_profile(&mut self, slot: usize) -> Result<ControllerConfig, String> {
            self.loads.fetch_add(1, Ordering::SeqCst);
            fixture::config(slot)
        }

        fn load_lighting(&mut self, _slot: usize) -> Result<LedConfigV2, String> {
            fixture::led()
        }

        fn save(
            &mut self,
            slot: usize,
            _config: Option<&ControllerConfig>,
            _led: Option<&LedConfigV2>,
            _original: &Snapshot,
        ) -> Result<SaveReport, String> {
            self.saves.fetch_add(1, Ordering::SeqCst);
            Ok(SaveReport {
                message: format!("Slot {} saved", slot + 1),
                backup: None,
            })
        }
    }

    fn test_page() -> (Page, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let (source, saves, loads) = TestSource::new();
        let page = Page::with_source(source);
        (page, saves, loads)
    }

    fn seed_loaded(page: &mut Page) {
        let config = fixture::config(0).expect("fixture profile");
        let led = fixture::led().expect("fixture lighting");
        page.selected = 0;
        page.summary = Some(fixture::summary().expect("fixture summary"));
        page.baseline_config = Some(config.clone());
        page.config = Some(config);
        page.baseline_led = Some(led.clone());
        page.led = Some(led);
    }

    fn render(page: &mut Page, hot_save: bool) {
        let ctx = egui::Context::default();
        ctx.set_zoom_factor(1.0);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                page.show(ui, hot_save);
            });
        });
    }

    fn wait_for(counter: &AtomicUsize, expected: usize) {
        for _ in 0..200 {
            if counter.load(Ordering::SeqCst) >= expected {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!(
            "expected {expected} job(s), saw {}",
            counter.load(Ordering::SeqCst)
        );
    }

    #[test]
    fn hot_save_never_queues_a_controller_write() {
        let (mut page, saves, _loads) = test_page();
        seed_loaded(&mut page);
        // Make the page dirty exactly as an edit would.
        page.config.as_mut().expect("config").keys[18].target = KeyTarget::Button(6);
        assert!(page.dirty());
        // Hot save active: render several frames; no write job may exist.
        render(&mut page, true);
        render(&mut page, true);
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(
            saves.load(Ordering::SeqCst),
            0,
            "hot save wrote the controller"
        );
        // Opening the confirmation row still writes nothing.
        assert!(page.request_save());
        assert_eq!(page.pending_write, Some(0));
        render(&mut page, true);
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(
            saves.load(Ordering::SeqCst),
            0,
            "opening the confirmation row wrote the controller"
        );
    }

    #[test]
    fn confirm_before_write_state_machine() {
        let (mut page, saves, _loads) = test_page();
        seed_loaded(&mut page);
        page.config.as_mut().expect("config").name = "Shooter".to_string();
        assert!(page.dirty());
        assert!(page.request_save());
        // Cancel leaves the stored profile untouched and keeps the edits.
        page.cancel_save();
        assert_eq!(page.pending_write, None);
        assert_eq!(saves.load(Ordering::SeqCst), 0);
        assert!(page.dirty());
        // Confirm sends exactly one write.
        assert!(page.request_save());
        page.confirm_save();
        wait_for(&saves, 1);
        // The worker counts the write before it sends its reply; poll until
        // the reply has arrived instead of racing it.
        for _ in 0..200 {
            page.poll();
            if !page.dirty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(saves.load(Ordering::SeqCst), 1);
        assert!(
            !page.dirty(),
            "a verified write refreshes the stored baseline"
        );
    }

    #[test]
    fn reads_do_not_write() {
        let (mut page, saves, loads) = test_page();
        seed_loaded(&mut page);
        page.refresh();
        for _ in 0..200 {
            page.poll();
            if !page.busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!page.busy(), "identity refresh did not finish");
        page.read_slot(0);
        wait_for(&loads, 1);
        assert_eq!(saves.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn opening_the_page_loads_the_active_slot_after_identity_refresh() {
        let (mut page, saves, loads) = test_page();
        render(&mut page, false);
        for _ in 0..200 {
            render(&mut page, false);
            if page.config.is_some() && !page.busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(page.summary.is_some(), "identity refresh completed");
        assert!(
            page.config.is_some(),
            "the first slot must load without a second click"
        );
        assert!(page.led.is_some());
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert_eq!(saves.load(Ordering::SeqCst), 0);
        assert!(!page.dirty());
    }

    #[test]
    fn invalid_name_blocks_the_confirmation_row() {
        let (mut page, saves, _loads) = test_page();
        seed_loaded(&mut page);
        page.config.as_mut().expect("config").name = "aaaaaaaaaaaaaaaaaaaa".to_string();
        assert!(page.dirty());
        assert!(!page.request_save());
        assert_eq!(page.pending_write, None);
        page.confirm_save();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(saves.load(Ordering::SeqCst), 0);
        assert!(
            page.validation_error()
                .expect("name error")
                .contains("profile name is too long")
        );
    }

    #[test]
    fn slot_switch_is_blocked_while_dirty() {
        let (mut page, _saves, loads) = test_page();
        seed_loaded(&mut page);
        page.config.as_mut().expect("config").name = "Shooter".to_string();
        page.read_slot(1);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(loads.load(Ordering::SeqCst), 0);
        assert_eq!(page.selected, 0);
        assert!(page.notice.as_ref().is_some_and(|notice| notice.error));
    }

    #[test]
    fn collapse_plan_expands_or_collapses_every_card() {
        let ctx = egui::Context::default();
        CollapsePlan {
            expand: None,
            expand_all: true,
        }
        .apply(&ctx);
        let all_open = ctx
            .data(|data| data.get_temp::<BTreeMap<String, bool>>(collapse_state_id()))
            .expect("collapse state");
        assert_eq!(all_open.len(), ALL_SECTIONS.len());
        assert!(all_open.values().all(|collapsed| !*collapsed));
        CollapsePlan {
            expand: Some(SECTION_MAPPING),
            expand_all: false,
        }
        .apply(&ctx);
        let one_open = ctx
            .data(|data| data.get_temp::<BTreeMap<String, bool>>(collapse_state_id()))
            .expect("collapse state");
        assert!(!one_open[SECTION_MAPPING]);
        assert!(one_open[SECTION_PROFILE]);
    }

    #[test]
    fn disconnected_fixture_relies_on_the_status_card() {
        let page = Page::fixture(fixture::FixtureOptions {
            state: fixture::FixtureState::Disconnected,
            slot: 0,
            focus: Some("all".to_string()),
        });
        assert!(page.summary.is_none());
        assert!(page.summary_error.is_some());
        assert!(
            page.notice.is_none(),
            "the status card already carries the connection error"
        );
        assert!(page.config.is_none());
    }

    #[test]
    fn fixture_page_uses_sanitised_slot_labels_and_fixture_data() {
        let page = Page::fixture(fixture::FixtureOptions {
            state: fixture::FixtureState::Idle,
            slot: 1,
            focus: None,
        });
        let summary = page.summary.as_ref().expect("summary");
        assert_eq!(summary.slots.len(), 4);
        assert_eq!(
            labels::slot_label(1, &summary.slots[1].name),
            "Slot 2 · Unnamed"
        );
        assert!(page.config.is_some());
        assert!(!page.dirty());
    }

    #[test]
    fn macro_edits_are_validated_before_they_are_applied() {
        let (mut page, _saves, _loads) = test_page();
        seed_loaded(&mut page);
        {
            let config = page.config.as_mut().expect("config");
            config.macros = vec![Macro {
                button: 18,
                trigger_type: 1,
                steps: vec![MacroStep {
                    time_ms: 50,
                    button: 4,
                    state: 1,
                }],
            }];
        }
        assert!(page.validation_error().is_none());
        {
            // 5 macros is the limit; the sixth must not silently encode.
            let config = page.config.as_mut().expect("config");
            config.macros = (0..5)
                .map(|button| Macro {
                    button,
                    trigger_type: 0,
                    steps: Vec::new(),
                })
                .collect();
        }
        assert!(page.validation_error().is_none());
        page.config.as_mut().expect("config").macros.push(Macro {
            button: 1,
            trigger_type: 0,
            steps: Vec::new(),
        });
        assert!(
            page.validation_error()
                .expect("macro limit")
                .contains("at most 5 macros")
        );
    }
}

#[cfg(test)]
mod perf;

#[cfg(test)]
mod state_tests;
