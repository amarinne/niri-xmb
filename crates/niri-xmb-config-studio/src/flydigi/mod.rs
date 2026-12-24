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
use niri_xmb::flydigi::cli::{
    HardwareWriteError, WriteUncertainty, read_led_stable, read_stable, write_led, write_slot,
};
use niri_xmb::flydigi::config::{ControllerConfig, PROFILE_SLOTS};
use niri_xmb::flydigi::led::LedConfigV2;
use niri_xmb::flydigi::protocol::{
    Battery, ConfigReader, ConnectType, DeviceInfo, FlydigiTransport, RestoreReport, RestoreState,
};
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

#[derive(Clone)]
pub(crate) struct Summary {
    pub(crate) firmware: String,
    /// The protocol's four-byte device UID; not a MAC address.
    pub(crate) uid: String,
    pub(crate) battery: Battery,
    pub(crate) connect: ConnectType,
    pub(crate) active: u8,
    pub(crate) slots: Vec<SlotSummary>,
    /// Which USB transport answered, for example "Flydigi VADER4 on USB 1-8".
    pub(crate) device: String,
}

pub(crate) struct SaveReport {
    pub(crate) message: String,
    pub(crate) backup: Option<String>,
    pub(crate) input: RestoreReport,
    pub(crate) stored: Option<Box<Snapshot>>,
}

/// A failed save keeps what already reached the controller, so the page can
/// say "profile saved, lighting failed" instead of reporting an all-or-nothing
/// result it cannot prove.
pub(crate) struct SaveFailure {
    pub(crate) error: String,
    pub(crate) profile_written: bool,
    pub(crate) lighting_written: bool,
    pub(crate) profile_uncertain: bool,
    pub(crate) lighting_uncertain: bool,
    pub(crate) backup: Option<String>,
    pub(crate) input: Option<RestoreReport>,
    /// The part that did reach the controller, so the page can keep only the
    /// failed part dirty instead of asking the user to resolve a phantom edit.
    pub(crate) written: Option<Box<Snapshot>>,
}

/// One profile plus lighting read from a single claimed interface, and what
/// happened to game input when it was released.
pub(crate) struct SlotLoad {
    pub(crate) slot: usize,
    pub(crate) profile: Result<ControllerConfig, String>,
    pub(crate) lighting: Result<LedConfigV2, String>,
    pub(crate) input: RestoreReport,
}

/// Identity, and optionally the active/selected slot, from one USB session.
pub(crate) struct PageLoad {
    pub(crate) summary: Summary,
    pub(crate) input: RestoreReport,
    pub(crate) slot: Option<SlotLoad>,
}

#[derive(Debug)]
enum Job {
    /// Read identity, and with `Active` also the active slot, in one session.
    Refresh {
        id: u64,
        target: OpenTarget,
    },
    /// Clear the pinned UID and connect to whichever controller now answers.
    SwitchController {
        id: u64,
    },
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

/// What the latest USB session showed about the controller itself.
pub(crate) enum Link {
    /// It answered: battery, connection, and active slot are current.
    Seen(Box<Summary>),
    /// It did not answer, or it left the bus during the session.
    Lost(String),
}

enum Event {
    /// Sent before the result of a slot read or save from the same session.
    Link { id: u64, link: Link },
    Summary {
        id: u64,
        result: Result<Box<PageLoad>, String>,
        /// Slot whose profile and lighting follow from the same session.
        continues: Option<usize>,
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
        input: Option<RestoreReport>,
    },
    Saved {
        id: u64,
        slot: usize,
        result: Result<(SaveReport, Box<Snapshot>), SaveFailure>,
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
    /// One USB session: identity and, depending on `target`, one slot.
    fn open_page(&mut self, target: OpenTarget) -> Result<PageLoad, String>;
    /// Forget the pinned UID and open whichever controller currently answers.
    fn switch_controller(&mut self) -> Result<PageLoad, String>;
    /// One USB session that reads a single slot.
    fn load_slot(&mut self, slot: usize) -> Result<SlotLoad, String>;
    fn save(
        &mut self,
        slot: usize,
        config: Option<&ControllerConfig>,
        led: Option<&LedConfigV2>,
        original: &Snapshot,
    ) -> Result<SaveReport, SaveFailure>;
    /// Take what the last `load_slot` or `save` session learned, if anything.
    fn take_link(&mut self) -> Option<Link> {
        None
    }
}

const DIFFERENT_CONTROLLER_PREFIX: &str = "A different controller answered";

fn is_different_controller_error(error: &str) -> bool {
    error.contains(DIFFERENT_CONTROLLER_PREFIX)
}

fn hardware_error_info(error: &anyhow::Error) -> (bool, Option<String>) {
    match error.downcast_ref::<HardwareWriteError>() {
        Some(hw) => (
            hw.uncertainty != WriteUncertainty::Unchanged,
            hw.backup.as_ref().map(|path| path.display().to_string()),
        ),
        None => (false, None),
    }
}

/// What a page-open refresh should read in its single session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenTarget {
    /// Identity only. Used when the page holds unsaved edits.
    Summary,
    /// Identity plus the controller's active slot.
    Active,
}

#[derive(Default)]
struct UsbSource {
    uid: Option<[u8; 4]>,
    link: Option<Link>,
}

impl UsbSource {
    fn open(&mut self) -> Result<(FlydigiTransport, DeviceInfo), String> {
        self.link = None;
        let (transport, info) = FlydigiTransport::open_and_identify().map_err(|error| {
            let error = format!("{error:#}");
            self.link = Some(Link::Lost(error.clone()));
            error
        })?;
        if self.uid.is_some_and(|uid| uid != info.uid) {
            let input = transport.release();
            return Err(format!(
                "{DIFFERENT_CONTROLLER_PREFIX}; use Switch Controller before editing it; {}",
                input.message()
            ));
        }
        self.link = summary_from(&info, transport.info().describe())
            .ok()
            .map(|summary| Link::Seen(Box::new(summary)));
        Ok((transport, info))
    }

    fn release(&mut self, transport: FlydigiTransport) -> RestoreReport {
        let input = transport.release();
        self.note_release(&input);
        input
    }

    fn note_release(&mut self, input: &RestoreReport) {
        if input.state == RestoreState::Disconnected {
            self.link = Some(Link::Lost(input.message()));
        }
    }
}

impl Source for UsbSource {
    fn open_page(&mut self, target: OpenTarget) -> Result<PageLoad, String> {
        let (mut transport, info) = self.open()?;
        let summary = match summary_from(&info, transport.info().describe()) {
            Ok(summary) => summary,
            Err(error) => {
                let input = transport.release();
                return Err(format!("{error}; {}", input.message()));
            }
        };
        self.uid = Some(info.uid);
        let slot = match target {
            OpenTarget::Summary => None,
            OpenTarget::Active => Some(usize::from(summary.active)),
        };
        let slot_data = slot.map(|slot| {
            (
                slot,
                read_profile(&mut transport, slot),
                read_lighting(&mut transport, slot),
            )
        });
        let input = transport.release();
        Ok(PageLoad {
            summary,
            input: input.clone(),
            slot: slot_data.map(|(slot, profile, lighting)| SlotLoad {
                slot,
                profile,
                lighting,
                input,
            }),
        })
    }

    fn switch_controller(&mut self) -> Result<PageLoad, String> {
        self.uid = None;
        self.open_page(OpenTarget::Active)
    }

    fn load_slot(&mut self, slot: usize) -> Result<SlotLoad, String> {
        let (mut transport, _) = self.open()?;
        let profile = read_profile(&mut transport, slot);
        let lighting = read_lighting(&mut transport, slot);
        let input = self.release(transport);
        Ok(SlotLoad {
            slot,
            profile,
            lighting,
            input,
        })
    }

    fn save(
        &mut self,
        slot: usize,
        config: Option<&ControllerConfig>,
        led: Option<&LedConfigV2>,
        original: &Snapshot,
    ) -> Result<SaveReport, SaveFailure> {
        let failure = |error: String,
                       profile_written: bool,
                       lighting_written: bool,
                       backup: Option<String>,
                       input: Option<RestoreReport>| SaveFailure {
            error,
            profile_written,
            lighting_written,
            profile_uncertain: false,
            lighting_uncertain: false,
            backup,
            input,
            written: None,
        };
        let (mut transport, _) = match self.open() {
            Ok(transport) => transport,
            Err(error) => return Err(failure(error, false, false, None, None)),
        };
        let mut backup = None;
        let mut profile_written = false;
        if let Some(config) = config {
            match write_slot(
                &mut transport,
                slot,
                config,
                true,
                original.config.as_ref().map(|config| config.raw()),
            ) {
                Ok(path) => {
                    profile_written = true;
                    backup = path.map(|path| path.display().to_string());
                }
                Err(error) => {
                    let (profile_uncertain, error_backup) = hardware_error_info(&error);
                    let stored = profile_uncertain
                        .then(|| read_profile(&mut transport, slot).ok())
                        .flatten()
                        .map(|config| Snapshot {
                            config: Some(config),
                            led: None,
                        });
                    let input = self.release(transport);
                    let mut failed = failure(
                        format!("profile: {error:#}"),
                        false,
                        false,
                        error_backup,
                        Some(input),
                    );
                    failed.profile_uncertain = profile_uncertain;
                    failed.written = stored.map(Box::new);
                    return Err(failed);
                }
            }
        }
        let mut lighting_written = false;
        if let Some(led) = led {
            match write_led(
                &mut transport,
                slot as u8,
                led,
                original.led.as_ref().map(|led| led.raw()),
            ) {
                Ok(path) => {
                    lighting_written = true;
                    if let Some(path) = path {
                        backup = Some(path.display().to_string());
                    }
                }
                Err(error) => {
                    let (lighting_uncertain, error_backup) = hardware_error_info(&error);
                    let stored_config = profile_written
                        .then(|| read_profile(&mut transport, slot).ok())
                        .flatten();
                    let stored_led = lighting_uncertain
                        .then(|| read_lighting(&mut transport, slot).ok())
                        .flatten();
                    let stored =
                        (stored_config.is_some() || stored_led.is_some()).then_some(Snapshot {
                            config: stored_config,
                            led: stored_led,
                        });
                    let input = self.release(transport);
                    let mut failed = failure(
                        format!("lighting: {error:#}"),
                        profile_written,
                        false,
                        error_backup.or(backup),
                        Some(input),
                    );
                    failed.lighting_uncertain = lighting_uncertain;
                    failed.written = stored.map(Box::new);
                    return Err(failed);
                }
            }
        }
        let stored = read_saved_sections(&mut transport, slot, profile_written, lighting_written);
        let input = self.release(transport);
        let stored = match stored {
            Ok(stored) => stored,
            Err((error, partial)) => {
                let mut failed = failure(
                    error,
                    profile_written,
                    lighting_written,
                    backup.clone(),
                    Some(input.clone()),
                );
                failed.written = partial;
                return Err(failed);
            }
        };
        let mut message = String::new();
        if profile_written {
            message.push_str(&format!("Slot {} saved and verified", slot + 1));
        }
        if lighting_written {
            if !message.is_empty() {
                message.push_str("; ");
            }
            message.push_str("lighting saved");
        }
        Ok(SaveReport {
            message,
            backup,
            input,
            stored: Some(Box::new(stored)),
        })
    }

    fn take_link(&mut self) -> Option<Link> {
        self.link.take()
    }
}

/// Report the session's link ahead of its result. False once the page is gone.
fn send_link(id: u64, source: &mut dyn Source, events: &Sender<Event>) -> bool {
    source
        .take_link()
        .is_none_or(|link| events.send(Event::Link { id, link }).is_ok())
}

/// Add that game input did not come back. A controller that left the bus is
/// reported through [`Link::Lost`] instead.
fn with_stalled_input(error: String, input: &RestoreReport) -> String {
    match input.state {
        RestoreState::Stalled => format!("{error}; {}", input.message()),
        RestoreState::Restored | RestoreState::Disconnected => error,
    }
}

fn send_page_load(
    id: u64,
    result: Result<PageLoad, String>,
    events: &Sender<Event>,
    latest: &std::sync::atomic::AtomicU64,
) -> bool {
    match result {
        Ok(load) => {
            let continues = load.slot.as_ref().map(|slot| slot.slot);
            if events
                .send(Event::Summary {
                    id,
                    result: Ok(Box::new(PageLoad {
                        summary: load.summary,
                        input: load.input,
                        slot: None,
                    })),
                    continues,
                })
                .is_err()
            {
                return false;
            }
            let Some(slot) = load.slot else { return true };
            if id != latest.load(std::sync::atomic::Ordering::Relaxed) {
                return true;
            }
            let failed = slot.profile.is_err();
            if events
                .send(Event::Profile {
                    id,
                    slot: slot.slot,
                    result: slot
                        .profile
                        .map(Box::new)
                        .map_err(|error| with_stalled_input(error, &slot.input)),
                })
                .is_err()
            {
                return false;
            }
            if failed {
                return true;
            }
            events
                .send(Event::Lighting {
                    id,
                    slot: slot.slot,
                    result: slot.lighting.map(Box::new),
                    input: Some(slot.input),
                })
                .is_ok()
        }
        Err(error) => events
            .send(Event::Summary {
                id,
                result: Err(error),
                continues: None,
            })
            .is_ok(),
    }
}

fn worker(
    mut source: Box<dyn Source>,
    jobs: Receiver<Job>,
    events: Sender<Event>,
    latest: std::sync::Arc<std::sync::atomic::AtomicU64>,
) {
    while let Ok(job) = jobs.recv() {
        match job {
            Job::Refresh { id, target } => {
                if id != latest.load(std::sync::atomic::Ordering::Relaxed) {
                    continue;
                }
                if !send_page_load(id, source.open_page(target), &events, &latest) {
                    break;
                }
            }
            Job::SwitchController { id } => {
                if id != latest.load(std::sync::atomic::Ordering::Relaxed) {
                    continue;
                }
                if !send_page_load(id, source.switch_controller(), &events, &latest) {
                    break;
                }
            }
            Job::Load { id, slot } => {
                if id != latest.load(std::sync::atomic::Ordering::Relaxed) {
                    continue;
                }
                let load = source.load_slot(slot);
                if !send_link(id, source.as_mut(), &events) {
                    break;
                }
                match load {
                    Ok(load) => {
                        let failed = load.profile.is_err();
                        if events
                            .send(Event::Profile {
                                id,
                                slot: load.slot,
                                result: load
                                    .profile
                                    .map(Box::new)
                                    .map_err(|error| with_stalled_input(error, &load.input)),
                            })
                            .is_err()
                        {
                            break;
                        }
                        if failed {
                            continue;
                        }
                        if events
                            .send(Event::Lighting {
                                id,
                                slot: load.slot,
                                result: load.lighting.map(Box::new),
                                input: Some(load.input),
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(error) => {
                        if events
                            .send(Event::Profile {
                                id,
                                slot,
                                result: Err(error),
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
            Job::Save {
                id,
                slot,
                config,
                led,
                original,
            } => {
                let submitted = Snapshot {
                    config: config.as_deref().cloned(),
                    led: led.as_deref().cloned(),
                };
                let saved = source.save(slot, config.as_deref(), led.as_deref(), &original);
                if !send_link(id, source.as_mut(), &events) {
                    break;
                }
                let result = match saved {
                    Ok(mut report) => match report
                        .stored
                        .take()
                        .map_or_else(|| submitted.normalize(), |stored| Ok(*stored))
                    {
                        Ok(written) => Ok((report, Box::new(written))),
                        Err(error) => Err(SaveFailure {
                            error,
                            profile_written: config.is_some(),
                            lighting_written: led.is_some(),
                            profile_uncertain: false,
                            lighting_uncertain: false,
                            backup: report.backup,
                            input: Some(report.input),
                            written: None,
                        }),
                    },
                    Err(mut failure) => {
                        let mut written =
                            failure.written.map(|stored| *stored).unwrap_or(Snapshot {
                                config: None,
                                led: None,
                            });
                        if written.config.is_none() && failure.profile_written {
                            written.config = config.as_deref().cloned().and_then(|config| {
                                config
                                    .to_bytes()
                                    .and_then(|bytes| ControllerConfig::parse(&bytes))
                                    .ok()
                            });
                        }
                        if written.led.is_none() && failure.lighting_written {
                            written.led = led.as_deref().cloned().and_then(|led| {
                                led.to_bytes()
                                    .and_then(|bytes| LedConfigV2::parse(&bytes))
                                    .ok()
                            });
                        }
                        failure.written = (written.config.is_some() || written.led.is_some())
                            .then(|| Box::new(written));
                        Err(failure)
                    }
                };
                if events.send(Event::Saved { id, slot, result }).is_err() {
                    break;
                }
            }
        }
    }
}

pub(crate) struct Page {
    pending_source: Option<Box<dyn Source>>,
    jobs: Option<Sender<Job>>,
    events: Option<Receiver<Event>>,
    hardware_opted_in: bool,
    summary: Option<Summary>,
    summary_error: Option<String>,
    /// UID and slot labels of a controller that stopped answering, for when
    /// the same one comes back. Its identity reply does not carry them.
    lost_slots: Option<(String, Vec<SlotSummary>)>,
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
    pending_write: Option<usize>,
    pub(super) different_controller: bool,
    pub(super) pending_switch: bool,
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
    /// Last `+ Add Macro` / `+ Add Step` encode failure, kept until edited or retried.
    macro_error: Option<String>,
    /// Whether the editor holds a file imported via Import Slot awaiting Save or Discard.
    imported_profile: bool,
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

    #[cfg(test)]
    pub(crate) fn set_different_controller(&mut self, value: bool) {
        self.different_controller = value;
    }

    #[cfg(test)]
    pub(crate) fn pending_switch(&self) -> bool {
        self.pending_switch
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
    /// Start in an idle state with no USB worker spawned. Clicking the rail
    /// item shows the explicit Read Controller gate; USB I/O starts only when
    /// the user opts in via [`Self::connect_hardware`].
    pub(crate) fn new() -> Self {
        Self::lazy_with_source(UsbSource::default())
    }

    /// Build a page that defers worker spawn and USB access until explicit
    /// opt-in. Used by production (`UsbSource`) and tests verifying zero
    /// automatic USB I/O.
    pub(crate) fn lazy_with_source(source: impl Source) -> Self {
        Self {
            pending_source: Some(Box::new(source)),
            jobs: None,
            events: None,
            hardware_opted_in: false,
            summary: None,
            summary_error: None,
            lost_slots: None,
            selected: 0,
            config: None,
            baseline_config: None,
            led: None,
            baseline_led: None,
            activity: None,
            request_id: 0,
            latest: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            revision: 0,
            derived: derived::Derived::default(),
            started: None,
            profile_loading: false,
            slots: std::array::from_fn(|_| None),
            notice: None,
            pending_write: None,
            different_controller: false,
            pending_switch: false,
            last_backup: None,
            show_identity: false,
            pinned_keys: std::collections::BTreeSet::new(),
            led_unit: (0, 0),
            curve_point: [0; 4],
            profile_path: io::default_profile_path(0),
            profile_error: None,
            macro_error: None,
            imported_profile: false,
            collapse: None,
            content_stops: Vec::new(),
        }
    }

    #[cfg(test)]
    fn with_source(source: impl Source) -> Self {
        let mut page = Self::lazy_with_source(source);
        page.hardware_opted_in = true;
        page.ensure_worker();
        page
    }

    #[cfg(test)]
    pub(crate) fn worker_spawned(&self) -> bool {
        self.jobs.is_some()
    }

    #[cfg(test)]
    pub(crate) fn hardware_opted_in(&self) -> bool {
        self.hardware_opted_in
    }

    fn ensure_worker(&mut self) -> bool {
        if self.jobs.is_some() {
            return true;
        }
        let Some(source) = self.pending_source.take() else {
            return false;
        };
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (event_tx, events) = mpsc::channel::<Event>();
        let worker_latest = std::sync::Arc::clone(&self.latest);
        if std::thread::Builder::new()
            .name("flydigi-config".to_string())
            .spawn(move || worker(source, job_rx, event_tx, worker_latest))
            .is_err()
        {
            return false;
        }
        self.jobs = Some(jobs);
        self.events = Some(events);
        true
    }

    fn send_job(&mut self, job: Job) -> bool {
        if !self.ensure_worker() {
            return false;
        }
        self.jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(job).is_ok())
    }

    /// Explicit opt-in from the Read Controller card: spawn the worker lazily
    /// and read identity plus the active slot.
    pub(crate) fn connect_hardware(&mut self) {
        self.hardware_opted_in = true;
        self.refresh();
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, hot_save: bool) {
        self.content_stops.clear();
        self.poll();
        self.update_derived();
        if let Some(collapse) = &self.collapse {
            collapse.apply(ui.ctx());
        }
        self.header(ui);
        if !self.hardware_opted_in {
            self.connect_card(ui);
            return;
        }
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
            (Some(config), Some(baseline))
                if self.imported_profile || !config.same_settings(baseline)
        );
        let led_changed = matches!(
            (&self.led, &self.baseline_led),
            (Some(led), Some(baseline)) if led != baseline
        );
        config_changed || led_changed
    }

    /// Short description of which sections differ from the stored slot, for the
    /// inline write confirmation hover card.
    pub(super) fn write_summary(&self) -> String {
        let mut parts = Vec::new();
        let mut lighting_changed = matches!(
            (&self.led, &self.baseline_led),
            (Some(led), Some(baseline)) if led != baseline
        );
        if let (Some(config), Some(baseline)) = (&self.config, &self.baseline_config) {
            let key_changes = self.key_changes();
            if key_changes > 0 {
                let word = if key_changes == 1 {
                    "key change"
                } else {
                    "key changes"
                };
                parts.push(format!("{key_changes} {word}"));
            }
            if config.name != baseline.name
                || config.lunpan != baseline.lunpan
                || config.version != baseline.version
                || config.reserved_hex != baseline.reserved_hex
            {
                parts.push("profile".to_string());
            }
            if config.sticks != baseline.sticks {
                parts.push("sticks".to_string());
            }
            if config.triggers != baseline.triggers
                || config.auto_triggers != baseline.auto_triggers
            {
                parts.push("triggers".to_string());
            }
            if config.motion != baseline.motion {
                parts.push("motion".to_string());
            }
            if config.vibration != baseline.vibration
                || config.trigger_motors != baseline.trigger_motors
            {
                parts.push("vibration".to_string());
            }
            if config.macros != baseline.macros {
                parts.push("macros".to_string());
            }
            if config.led != baseline.led {
                lighting_changed = true;
            }
        }
        if lighting_changed {
            parts.push("lighting".to_string());
        }
        if parts.is_empty() && self.imported_profile {
            parts.push("imported profile".to_string());
        }
        if parts.is_empty() {
            "profile".to_string()
        } else {
            parts.join(", ")
        }
    }

    /// Restore in-memory baselines without touching USB. Works offline and
    /// after a controller swap.
    pub(super) fn discard_edits(&mut self) {
        if self.busy() {
            return;
        }
        if let Some(baseline) = self.baseline_config.clone() {
            self.config = Some(baseline);
        }
        if let Some(baseline) = self.baseline_led.clone() {
            self.led = Some(baseline);
        }
        self.imported_profile = false;
        self.pending_write = None;
        self.pending_switch = false;
        self.pinned_keys.clear();
        self.profile_error = None;
        self.macro_error = None;
        self.notice = None;
        self.invalidate();
        self.update_derived();
    }

    pub(super) fn select_slot(&mut self, slot: usize) {
        let previous = self.selected;
        if slot != previous {
            if self.profile_path == io::default_profile_path(previous) {
                self.profile_path = io::default_profile_path(slot);
            }
            self.selected = slot;
        }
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
        self.summary.is_some()
            && !self.different_controller
            && !self.pending_switch
            && self.config.is_some()
            && self.dirty()
            && self.validation_error().is_none()
            && self.pending_write.is_none()
            && !self.busy()
    }

    /// Why Save is disabled, in the order the checks run.
    pub(super) fn save_block_reason(&self) -> String {
        if self.different_controller {
            return "Switch Controller before saving".to_string();
        }
        if self.summary.is_none() {
            return "Controller disconnected".to_string();
        }
        if self.config.is_none() {
            return t("ui.flydigi.read_to_load", "Read a Slot to Edit").to_string();
        }
        if let Some(error) = self.validation_error() {
            return error;
        }
        if !self.dirty() {
            return t("ui.flydigi.stored", "Matches Stored Profile").to_string();
        }
        t("ui.flydigi.save_disabled", "Make Valid Edits First").to_string()
    }

    /// Open the inline confirmation row. It never sends a write job.
    pub(super) fn request_save(&mut self) -> bool {
        if !self.can_request_save() {
            return false;
        }
        self.pending_switch = false;
        self.pending_write = Some(self.selected);
        self.notice = None;
        true
    }

    pub(super) fn cancel_save(&mut self) {
        self.pending_write = None;
    }

    /// Start switching to a newly connected controller. If the current slot
    /// has unsaved edits, open the inline confirmation row instead of sending
    /// the job immediately.
    pub(super) fn request_switch_controller(&mut self) -> bool {
        if self.busy() || (!self.different_controller && self.summary.is_none()) {
            return false;
        }
        self.pending_write = None;
        if self.dirty() {
            self.pending_switch = true;
            self.notice = None;
            return true;
        }
        self.dispatch_switch_controller()
    }

    pub(super) fn cancel_switch_controller(&mut self) {
        self.pending_switch = false;
    }

    pub(super) fn confirm_switch_controller(&mut self) {
        if !self.pending_switch || self.busy() {
            return;
        }
        self.pending_switch = false;
        self.dispatch_switch_controller();
    }

    fn dispatch_switch_controller(&mut self) -> bool {
        if self.busy() {
            return false;
        }
        self.pending_write = None;
        self.pending_switch = false;
        self.slots.fill(None);
        self.summary = None;
        self.summary_error = None;
        self.lost_slots = None;
        self.config = None;
        self.baseline_config = None;
        self.led = None;
        self.baseline_led = None;
        self.pinned_keys.clear();
        self.notice = None;
        self.profile_error = None;
        self.macro_error = None;
        self.imported_profile = false;
        self.invalidate();
        self.begin(Activity::Refresh);
        if !self.send_job(Job::SwitchController {
            id: self.request_id,
        }) {
            self.activity = None;
            self.notice = Some(Notice::error("Controller worker stopped"));
            return false;
        }
        true
    }

    /// Send the write only after the explicit Confirm click.
    pub(super) fn confirm_save(&mut self) {
        let Some(slot) = self.pending_write else {
            return;
        };
        if self.busy() {
            return;
        }
        if self.summary.is_none()
            || self.different_controller
            || self.pending_switch
            || slot != self.selected
            || !self.dirty()
        {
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
        let config_dirty = self.imported_profile
            || self
                .baseline_config
                .as_ref()
                .is_none_or(|baseline| !config.same_settings(baseline));
        let config = config_dirty.then(|| {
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
        if !self.send_job(job) {
            self.activity = None;
            self.notice = Some(Notice::error("Controller worker stopped"));
        }
    }

    pub(super) fn refresh(&mut self) {
        if self.busy() {
            return;
        }
        self.pending_write = None;
        self.pending_switch = false;
        self.begin(Activity::Refresh);
        self.notice = None;
        self.profile_error = None;
        // A page with no loaded profile can fill itself in one session; with
        // edits present, refresh must not replace them.
        let target = if self.config.is_some() {
            OpenTarget::Summary
        } else {
            OpenTarget::Active
        };
        if !self.send_job(Job::Refresh {
            id: self.request_id,
            target,
        }) {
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
        self.pending_switch = false;
        self.profile_error = None;
        self.macro_error = None;
        self.imported_profile = false;
        if slot != self.selected {
            self.select_slot(slot);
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
        if !self.send_job(Job::Load {
            id: self.request_id,
            slot,
        }) {
            self.fail_worker("Controller worker stopped");
        }
    }

    fn fail_worker(&mut self, error: &str) {
        if let Some(Activity::Write(slot)) = self.activity
            && slot < PROFILE_SLOTS
        {
            // A timed-out or interrupted write may still have reached hardware.
            self.slots[slot] = None;
        }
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
        while let Some(recv) = self.events.as_ref().map(mpsc::Receiver::try_recv) {
            let event = match recv {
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
                Event::Link { id, link } => {
                    if id == self.request_id {
                        self.apply_link(link);
                    }
                }
                Event::Summary {
                    id,
                    result,
                    continues,
                } => {
                    if id != self.request_id || self.activity != Some(Activity::Refresh) {
                        continue;
                    }
                    match result {
                        Ok(load) => {
                            let active = usize::from(load.summary.active).min(PROFILE_SLOTS - 1);
                            self.slots.fill(None);
                            self.different_controller = false;
                            self.pending_switch = false;
                            self.apply_link(Link::Seen(Box::new(load.summary)));
                            self.notice = self.input_problem(&load.input).map(Notice::error);
                            if let Some(slot) = continues {
                                let slot = slot.min(PROFILE_SLOTS - 1);
                                if slot != self.selected || self.config.is_none() {
                                    self.select_slot(slot);
                                    self.restore(Snapshot {
                                        config: None,
                                        led: None,
                                    });
                                    self.baseline_config = None;
                                    self.baseline_led = None;
                                    self.macro_error = None;
                                    self.imported_profile = false;
                                }
                                // The same session's profile and lighting
                                // follow; the page stays busy until they do.
                                self.activity = Some(Activity::Read(slot));
                                self.profile_loading = true;
                                self.started = Some(std::time::Instant::now());
                            } else {
                                self.activity = None;
                                self.started = None;
                                if self.config.is_none() {
                                    self.read_slot(active);
                                }
                            }
                        }
                        Err(error) => {
                            self.activity = None;
                            self.started = None;
                            if is_different_controller_error(&error) {
                                self.different_controller = true;
                            }
                            self.apply_link(Link::Lost(error));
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
                    self.macro_error = None;
                    match result {
                        Ok(config) => {
                            self.different_controller = false;
                            self.imported_profile = false;
                            if let Some(summary) = self.slot_summary_mut(slot) {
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
                            // A failed profile read is terminal: the worker
                            // sends no lighting event after it, so the page
                            // must stop waiting here instead of hitting the
                            // watchdog.
                            self.activity = None;
                            self.started = None;
                            if is_different_controller_error(&error) {
                                self.different_controller = true;
                                self.pending_write = None;
                            }
                            self.report_failure("profile: ", error);
                        }
                    }
                }
                Event::Lighting {
                    id,
                    slot,
                    result,
                    input,
                } => {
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
                    let mut failed = None;
                    match result {
                        Ok(led) => {
                            self.baseline_led = Some(*led.clone());
                            self.led = Some(*led);
                            self.slots[slot] = Some(Snapshot {
                                config: self.baseline_config.clone(),
                                led: self.baseline_led.clone(),
                            });
                        }
                        Err(error) => failed = Some(error),
                    }
                    let input = input.and_then(|report| self.input_problem(&report));
                    match (failed, input) {
                        (Some(error), Some(input)) => {
                            self.report_failure("lighting: ", format!("{error}; {input}"));
                        }
                        (Some(error), None) => self.report_failure("lighting: ", error),
                        (None, Some(input)) => self.notice = Some(Notice::error(input)),
                        (None, None) => {}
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
                            self.different_controller = false;
                            self.imported_profile = false;
                            self.macro_error = None;
                            self.apply_written_slot(slot, *written);
                            if report.backup.is_some() {
                                self.last_backup = report.backup;
                            }
                            if self.config.is_some() && self.led.is_some() {
                                self.slots[slot] = Some(Snapshot {
                                    config: self.baseline_config.clone(),
                                    led: self.baseline_led.clone(),
                                });
                            }
                            let message = report.message;
                            self.notice = Some(match self.input_problem(&report.input) {
                                Some(input) => Notice::error(format!("{message}; {input}")),
                                None => Notice::ok(message),
                            });
                        }
                        Err(failure) => {
                            if is_different_controller_error(&failure.error) {
                                self.different_controller = true;
                                self.pending_write = None;
                            }
                            if failure.profile_written
                                || failure.lighting_written
                                || failure.profile_uncertain
                                || failure.lighting_uncertain
                            {
                                self.slots[slot] = None;
                            }
                            if failure.profile_written {
                                self.imported_profile = false;
                            }
                            // Keep only the part that did not reach the
                            // controller dirty, so a retry does not trip the
                            // fresh-baseline check on the part that succeeded.
                            if let Some(written) = failure.written {
                                self.apply_written_slot(slot, *written);
                            }
                            let backup_path = failure.backup.clone();
                            if failure.backup.is_some() {
                                self.last_backup = failure.backup;
                            }
                            let mut saved_parts = Vec::new();
                            if failure.profile_written {
                                saved_parts.push("profile saved");
                            }
                            if failure.lighting_written {
                                saved_parts.push("lighting saved");
                            }
                            // What reached the controller is news even when the
                            // status card already explains the failure.
                            let reached_controller = !saved_parts.is_empty()
                                || failure.profile_uncertain
                                || failure.lighting_uncertain;
                            let mut message = if saved_parts.is_empty() {
                                failure.error
                            } else {
                                format!("{}; {}", saved_parts.join(", "), failure.error)
                            };
                            if failure.profile_uncertain || failure.lighting_uncertain {
                                let part =
                                    match (failure.profile_uncertain, failure.lighting_uncertain) {
                                        (true, true) => "profile and lighting",
                                        (true, false) => "profile",
                                        (false, true) => "lighting",
                                        (false, false) => "",
                                    };
                                let backup_note = backup_path
                                    .as_deref()
                                    .filter(|path| !message.contains(path))
                                    .map(|path| format!("; backup {path}"))
                                    .unwrap_or_default();
                                message = format!(
                                    "{message}; {part} device state unknown — re-read slot before retrying{backup_note}"
                                );
                            }
                            if let Some(input) =
                                failure.input.and_then(|input| self.input_problem(&input))
                            {
                                message.push_str(&format!("; {input}"));
                            }
                            if reached_controller {
                                self.notice = Some(Notice::error(message));
                            } else {
                                self.report_failure("", message);
                            }
                        }
                    }
                }
            }
        }
        // A lost/blocked read cannot leave the page spinning forever. Late
        // events carry the old request id and cannot replace newer edits.
        let timeout = if matches!(self.activity, Some(Activity::Write(_))) {
            std::time::Duration::from_secs(120)
        } else {
            std::time::Duration::from_secs(20)
        };
        if self.started.is_some_and(|start| start.elapsed() >= timeout) {
            self.fail_worker(if matches!(self.activity, Some(Activity::Write(_))) {
                "Controller write timed out; check the controller before retrying"
            } else {
                "Controller read timed out; retry the read"
            });
        }
    }

    /// Show why an operation failed, in one place: on the status card while the
    /// controller is not connected, otherwise in the notice strip.
    fn report_failure(&mut self, part: &str, error: String) {
        let text = format!("{part}{error}");
        match (&self.summary, &mut self.summary_error) {
            (None, Some(card)) if is_different_controller_error(&error) => *card = text,
            (None, Some(card)) => {
                if *card != error {
                    *card = format!("{text}; {card}");
                }
            }
            _ => self.notice = Some(Notice::error(text)),
        }
    }

    /// Take in how a session ended and return what the notice strip should add.
    /// A controller that left the bus belongs on the status card.
    fn input_problem(&mut self, input: &RestoreReport) -> Option<String> {
        match input.state {
            RestoreState::Restored => None,
            RestoreState::Stalled => Some(input.message()),
            RestoreState::Disconnected => {
                if self.summary.is_some() {
                    self.apply_link(Link::Lost(input.message()));
                }
                None
            }
        }
    }

    /// Slot labels of the connected controller, or of the one that just left.
    fn slot_summary_mut(&mut self, slot: usize) -> Option<&mut SlotSummary> {
        match &mut self.summary {
            Some(summary) => summary.slots.get_mut(slot),
            None => self.lost_slots.as_mut()?.1.get_mut(slot),
        }
    }

    /// Keep the status card on what the controller last said, so it cannot show
    /// an old battery level or stay connected after a failed session.
    fn apply_link(&mut self, link: Link) {
        self.invalidate();
        if let Some(previous) = self.summary.take() {
            self.lost_slots = Some((previous.uid, previous.slots));
        }
        match link {
            Link::Seen(mut summary) => {
                if let Some((uid, slots)) = self.lost_slots.take()
                    && uid == summary.uid
                {
                    summary.slots = slots;
                }
                self.summary = Some(*summary);
                self.summary_error = None;
            }
            Link::Lost(error) => {
                self.summary_error = Some(error);
                self.pending_write = None;
            }
        }
    }

    /// Record the part of a save that is now stored on the controller and keep
    /// the slot tab summary in sync when the profile baseline advances.
    fn apply_written_slot(&mut self, slot: usize, written: Snapshot) {
        let updated_profile = written.config.is_some();
        self.apply_written(written);
        if updated_profile
            && let Some(name) = self
                .baseline_config
                .as_ref()
                .map(|config| config.name.clone())
            && let Some(summary) = self.slot_summary_mut(slot)
        {
            summary.name = name;
        }
    }

    /// Record the part of a save that is now stored on the controller.
    fn apply_written(&mut self, written: Snapshot) {
        // A cancelled field editor can restore earlier edits while USB is
        // writing. Only the submitted snapshot becomes stored; keep any
        // intervening UI changes.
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
    }
}

/// Read back only the sections that were written during a save so lighting-only
/// writes never perform redundant profile USB reads.
fn read_saved_sections(
    transport: &mut impl ConfigReader,
    slot: usize,
    profile_written: bool,
    lighting_written: bool,
) -> Result<Snapshot, (String, Option<Box<Snapshot>>)> {
    let config = if profile_written {
        match read_profile(transport, slot) {
            Ok(config) => Some(config),
            Err(error) => return Err((error, None)),
        }
    } else {
        None
    };
    let led = if lighting_written {
        match read_lighting(transport, slot) {
            Ok(led) => Some(led),
            Err(error) => {
                let partial = config.map(|config| {
                    Box::new(Snapshot {
                        config: Some(config),
                        led: None,
                    })
                });
                return Err((error, partial));
            }
        }
    } else {
        None
    };
    Ok(Snapshot { config, led })
}

fn summary_from(info: &DeviceInfo, device: String) -> Result<Summary, String> {
    if usize::from(info.selected_profile) >= PROFILE_SLOTS {
        return Err(format!(
            "Controller reported invalid active slot {}",
            info.selected_profile
        ));
    }
    Ok(Summary {
        firmware: info.firmware(),
        uid: info.uid_string(),
        battery: info.battery(),
        connect: info.connect(),
        active: info.selected_profile,
        slots: vec![SlotSummary::default(); PROFILE_SLOTS],
        device,
    })
}

#[cfg(test)]
fn read_summary(transport: &mut impl ConfigReader) -> Result<Summary, String> {
    let info = transport.identify().map_err(|error| format!("{error:#}"))?;
    summary_from(&info, String::new())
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
        fn open_page(&mut self, target: OpenTarget) -> Result<PageLoad, String> {
            let summary = fixture::summary()?;
            let slot = match target {
                OpenTarget::Summary => None,
                OpenTarget::Active => Some(usize::from(summary.active)),
            };
            let slot = slot.map(|slot| {
                self.loads.fetch_add(1, Ordering::SeqCst);
                SlotLoad {
                    slot,
                    profile: fixture::config(slot),
                    lighting: fixture::led(),
                    input: fixture::restored_input(),
                }
            });
            Ok(PageLoad {
                summary,
                slot,
                input: fixture::restored_input(),
            })
        }

        fn switch_controller(&mut self) -> Result<PageLoad, String> {
            self.open_page(OpenTarget::Active)
        }

        fn load_slot(&mut self, slot: usize) -> Result<SlotLoad, String> {
            self.loads.fetch_add(1, Ordering::SeqCst);
            Ok(SlotLoad {
                slot,
                profile: fixture::config(slot),
                lighting: fixture::led(),
                input: fixture::restored_input(),
            })
        }

        fn save(
            &mut self,
            slot: usize,
            _config: Option<&ControllerConfig>,
            _led: Option<&LedConfigV2>,
            _original: &Snapshot,
        ) -> Result<SaveReport, SaveFailure> {
            self.saves.fetch_add(1, Ordering::SeqCst);
            Ok(SaveReport {
                message: format!("Slot {} saved", slot + 1),
                backup: None,
                input: fixture::restored_input(),
                stored: None,
            })
        }
    }

    fn test_page() -> (Page, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let (source, saves, loads) = TestSource::new();
        let page = Page::with_source(source);
        (page, saves, loads)
    }

    fn seed_loaded(page: &mut Page) {
        page.hardware_opted_in = true;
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
        let (source, saves, loads) = TestSource::new();
        let mut page = Page::lazy_with_source(source);
        // Rendering before explicit Read Controller opt-in triggers zero USB I/O.
        render(&mut page, false);
        assert!(!page.worker_spawned());
        assert_eq!(loads.load(Ordering::SeqCst), 0);

        // Explicit Read Controller opt-in spawns the worker and loads identity + active slot.
        page.connect_hardware();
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
