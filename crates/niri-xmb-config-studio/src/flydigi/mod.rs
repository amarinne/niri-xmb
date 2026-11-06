//! FlyDigi Vader 4 device page: status, slots, mapping, curves, motion,
//! vibration, macros and lighting.
//!
//! USB work runs on one worker thread. The page only sends a write job after
//! the inline confirmation row's Confirm button is clicked; the sidebar's Hot
//! save mode edits config.toml and is passed in only so the page can say so.
//! Reads happen when the page is first opened and from Refresh / Read slot.

mod curves;
mod fields;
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
use niri_xmb::flydigi::protocol::FlydigiTransport;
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
    Refresh,
    Load(usize),
    Save {
        slot: usize,
        config: Box<ControllerConfig>,
        led: Option<Box<LedConfigV2>>,
    },
}

enum Event {
    Summary(Result<Summary, String>),
    Loaded {
        slot: usize,
        config: Result<Box<ControllerConfig>, String>,
        led: Result<Box<LedConfigV2>, String>,
    },
    Saved {
        slot: usize,
        result: Result<SaveReport, String>,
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
    fn load(
        &mut self,
        slot: usize,
    ) -> (
        Result<ControllerConfig, String>,
        Result<LedConfigV2, String>,
    );
    fn save(
        &mut self,
        slot: usize,
        config: &ControllerConfig,
        led: Option<&LedConfigV2>,
    ) -> Result<SaveReport, String>;
}

struct UsbSource;

impl Source for UsbSource {
    fn summary(&mut self) -> Result<Summary, String> {
        refresh()
    }

    fn load(
        &mut self,
        slot: usize,
    ) -> (
        Result<ControllerConfig, String>,
        Result<LedConfigV2, String>,
    ) {
        match FlydigiTransport::open() {
            Ok(mut transport) => {
                let config = read_stable(&mut transport, slot as u8)
                    .map_err(|error| format!("{error:#}"))
                    .and_then(|blob| {
                        ControllerConfig::parse(&blob).map_err(|error| format!("{error:#}"))
                    });
                let led = read_led_stable(&mut transport, slot as u8)
                    .map_err(|error| format!("{error:#}"))
                    .and_then(|blob| {
                        LedConfigV2::parse(&blob).map_err(|error| format!("{error:#}"))
                    });
                (config, led)
            }
            Err(error) => (
                Err(format!("{error:#}")),
                Err("controller unavailable".to_string()),
            ),
        }
    }

    fn save(
        &mut self,
        slot: usize,
        config: &ControllerConfig,
        led: Option<&LedConfigV2>,
    ) -> Result<SaveReport, String> {
        let mut transport = FlydigiTransport::open().map_err(|error| format!("{error:#}"))?;
        write_slot(&mut transport, slot, config, true, Some(config.raw()))
            .map_err(|error| format!("{error:#}"))?;
        let mut message = format!("Slot {} saved and verified", slot + 1);
        let mut backup = None;
        if let Some(led) = led {
            let path = write_led(&mut transport, slot as u8, led, Some(led.raw()))
                .map_err(|error| format!("{error:#}"))?;
            message = format!("{message}; lighting saved");
            backup = Some(path.display().to_string());
        }
        Ok(SaveReport { message, backup })
    }
}

fn worker(mut source: Box<dyn Source>, jobs: Receiver<Job>, events: Sender<Event>) {
    while let Ok(job) = jobs.recv() {
        let event = match job {
            Job::Refresh => Event::Summary(source.summary()),
            Job::Load(slot) => {
                let (config, led) = source.load(slot);
                Event::Loaded {
                    slot,
                    config: config.map(Box::new),
                    led: led.map(Box::new),
                }
            }
            Job::Save { slot, config, led } => Event::Saved {
                slot,
                result: source.save(slot, &config, led.as_deref()),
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
        Self::with_source(UsbSource)
    }

    fn with_source(source: impl Source) -> Self {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (event_tx, events) = mpsc::channel::<Event>();
        std::thread::Builder::new()
            .name("flydigi-config".to_string())
            .spawn(move || worker(Box::new(source), job_rx, event_tx))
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
            notice: None,
            requested_initial: false,
            pending_write: None,
            last_backup: None,
            show_identity: false,
            pinned_keys: std::collections::BTreeSet::new(),
            led_unit: (0, 0),
            curve_point: [0; 4],
            collapse: None,
            content_stops: Vec::new(),
        }
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, hot_save: bool) {
        self.content_stops.clear();
        self.poll();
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
            if matches!(self.activity, Some(Activity::Write(_))) {
                ui.add_enabled_ui(false, |ui| self.editor(ui));
            } else {
                self.editor(ui);
            }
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
        let Some(config) = &self.config else {
            self.pending_write = None;
            return;
        };
        if let Some(error) = self.validation_error() {
            self.notice = Some(Notice::error(error));
            return;
        }
        self.pending_write = None;
        self.activity = Some(Activity::Write(slot));
        self.notice = None;
        let job = Job::Save {
            slot,
            config: Box::new(config.clone()),
            led: self.led.clone().map(Box::new),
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
        self.activity = Some(Activity::Refresh);
        self.notice = None;
        if self.jobs.send(Job::Refresh).is_err() {
            self.activity = None;
            self.notice = Some(Notice::error("Controller worker stopped"));
        }
    }

    pub(super) fn read_selected(&mut self) {
        self.read_slot(self.selected);
    }

    pub(super) fn read_slot(&mut self, slot: usize) {
        if self.busy() {
            return;
        }
        if self.dirty() && slot != self.selected {
            self.notice = Some(Notice::error(t(
                "ui.flydigi.slot_switch_blocked",
                "Save or discard the current slot's edits before switching slots.",
            )));
            return;
        }
        self.activity = Some(Activity::Read(slot));
        self.notice = None;
        if self.jobs.send(Job::Load(slot)).is_err() {
            self.activity = None;
            self.notice = Some(Notice::error("Controller worker stopped"));
        }
    }

    fn poll(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Summary(Ok(summary)) => {
                    self.summary = Some(summary);
                    self.summary_error = None;
                    if self.activity == Some(Activity::Refresh) {
                        self.activity = None;
                        self.notice = None;
                        if self.config.is_none() {
                            self.read_selected();
                        }
                    }
                }
                Event::Summary(Err(error)) => {
                    self.summary = None;
                    self.summary_error = Some(error.clone());
                    // The status card already shows this error and the retry
                    // button, so a second notice banner would only repeat it.
                    self.notice = None;
                    if self.activity == Some(Activity::Refresh) {
                        self.activity = None;
                    }
                }
                Event::Loaded { slot, config, led } => {
                    if self.activity == Some(Activity::Read(slot)) {
                        self.activity = None;
                    }
                    self.selected = slot;
                    self.pinned_keys.clear();
                    let mut errors = Vec::new();
                    match config {
                        Ok(config) => {
                            self.baseline_config = Some(*config.clone());
                            self.config = Some(*config);
                        }
                        Err(error) => {
                            self.config = None;
                            self.baseline_config = None;
                            errors.push(format!("profile: {error}"));
                        }
                    }
                    match led {
                        Ok(led) => {
                            self.baseline_led = Some(*led.clone());
                            self.led = Some(*led);
                        }
                        Err(error) => {
                            self.led = None;
                            self.baseline_led = None;
                            errors.push(format!("lighting: {error}"));
                        }
                    }
                    self.pending_write = None;
                    if errors.is_empty() {
                        self.notice = Some(Notice::ok(format!("Slot {} read", slot + 1)));
                    } else {
                        self.notice = Some(Notice::error(errors.join("; ")));
                    }
                }
                Event::Saved { slot, result } => {
                    if self.activity == Some(Activity::Write(slot)) {
                        self.activity = None;
                    }
                    match result {
                        Ok(report) => {
                            self.baseline_config = self.config.clone();
                            self.baseline_led = self.led.clone();
                            if report.backup.is_some() {
                                self.last_backup = report.backup;
                            }
                            self.notice = Some(Notice::ok(report.message));
                        }
                        Err(error) => self.notice = Some(Notice::error(error)),
                    }
                }
            }
        }
    }
}

fn refresh() -> Result<Summary, String> {
    let mut transport = FlydigiTransport::open().map_err(|error| format!("{error:#}"))?;
    let info = transport.identify().map_err(|error| format!("{error:#}"))?;
    let mut slots = Vec::with_capacity(PROFILE_SLOTS);
    for slot in 0..PROFILE_SLOTS {
        let summary = match transport
            .read_config(slot as u8)
            .and_then(|blob| ControllerConfig::parse(&blob))
        {
            Ok(config) => SlotSummary {
                name: config.name.clone(),
                version: format!("{}.{}", config.version[1], config.version[0]),
            },
            Err(error) => SlotSummary {
                name: format!("unreadable: {error:#}"),
                version: String::new(),
            },
        };
        slots.push(summary);
    }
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
    struct TestSource {
        saves: Arc<AtomicUsize>,
        loads: Arc<AtomicUsize>,
    }

    impl TestSource {
        fn new() -> (Self, Arc<AtomicUsize>, Arc<AtomicUsize>) {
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

        fn load(
            &mut self,
            _slot: usize,
        ) -> (
            Result<ControllerConfig, String>,
            Result<LedConfigV2, String>,
        ) {
            self.loads.fetch_add(1, Ordering::SeqCst);
            (fixture::config(0), fixture::led())
        }

        fn save(
            &mut self,
            slot: usize,
            _config: &ControllerConfig,
            _led: Option<&LedConfigV2>,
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
    fn opening_the_page_loads_the_first_slot_after_identity_refresh() {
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
