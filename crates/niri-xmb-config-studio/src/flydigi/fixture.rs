//! Fixture-backed FlyDigi state for the headless render test.
//!
//! The bytes are the captured blobs in `crates/niri-xmb/tests/fixtures/`;
//! the identity values are the captured controller's status reply. Nothing
//! here opens usbfs: the page's worker uses [`FixtureSource`], a stub that
//! returns these values.

use crate::flydigi::{
    Activity, Battery, CollapsePlan, ConnectType, ControllerConfig, Event, LedConfigV2, Link,
    OpenTarget, Page, PageLoad, SECTION_BACKUPS, SECTION_LIGHTING, SECTION_MACROS, SECTION_MAPPING,
    SECTION_MOTION, SECTION_PROFILE, SECTION_STICKS, SECTION_TRIGGERS, SECTION_VIBRATION,
    SaveFailure, SaveReport, SlotLoad, SlotSummary, Source, Summary, with_stalled_input,
};
use niri_xmb::flydigi::config::{KeyTarget, PROFILE_SLOTS};
use niri_xmb::flydigi::protocol::{RestoreReport, RestoreState};

const SLOT_BLOBS: [&[u8]; PROFILE_SLOTS] = [
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../niri-xmb/tests/fixtures/flydigi/slot0.bin"
    )),
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../niri-xmb/tests/fixtures/flydigi/slot1.bin"
    )),
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../niri-xmb/tests/fixtures/flydigi/slot2.bin"
    )),
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../niri-xmb/tests/fixtures/flydigi/slot3.bin"
    )),
];

const LED_BLOB: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../niri-xmb/tests/fixtures/flydigi/led0.bin"
));

const IDENTITY_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/flydigi/identity.json"
));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FixtureState {
    Idle,
    Busy,
    ProfileReady,
    Disconnected,
    Dirty,
    Confirm,
    /// A slot read found no controller while edits were unsaved.
    Lost,
    /// Save Slot was confirmed after the controller was unplugged.
    SaveLost,
    /// The controller was unplugged in the middle of a slot read.
    ReadCut,
    /// The controller was unplugged in the middle of a save.
    SaveCut,
    /// The same controller answered again after `ReadCut`.
    Recovered,
    /// A slot read reported a new battery level and connection.
    Refreshed,
}

impl FixtureState {
    pub(crate) fn parse(value: &str) -> Self {
        match value {
            "busy" => Self::Busy,
            "profile-ready" => Self::ProfileReady,
            "disconnected" => Self::Disconnected,
            "dirty" => Self::Dirty,
            "confirm" => Self::Confirm,
            "lost" => Self::Lost,
            "save-lost" => Self::SaveLost,
            "read-cut" => Self::ReadCut,
            "save-cut" => Self::SaveCut,
            "recovered" => Self::Recovered,
            "refreshed" => Self::Refreshed,
            _ => Self::Idle,
        }
    }
}

pub(crate) struct FixtureOptions {
    pub(crate) state: FixtureState,
    pub(crate) slot: usize,
    pub(crate) focus: Option<String>,
}

pub(crate) fn config(slot: usize) -> Result<ControllerConfig, String> {
    let blob = SLOT_BLOBS
        .get(slot)
        .ok_or_else(|| format!("fixture slot {slot} is out of range"))?;
    ControllerConfig::parse(blob).map_err(|error| format!("{error:#}"))
}

pub(crate) fn led() -> Result<LedConfigV2, String> {
    LedConfigV2::parse(LED_BLOB).map_err(|error| format!("{error:#}"))
}

pub(crate) fn summary() -> Result<Summary, String> {
    let identity: serde_json::Value = serde_json::from_str(IDENTITY_JSON)
        .map_err(|error| format!("identity fixture: {error}"))?;
    let field = |name: &str| {
        identity
            .get(name)
            .and_then(serde_json::Value::as_u64)
            .unwrap_or_default() as u8
    };
    let text = |name: &str| {
        identity
            .get(name)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let mut slots = Vec::with_capacity(PROFILE_SLOTS);
    for slot in 0..PROFILE_SLOTS {
        match config(slot) {
            Ok(config) => slots.push(SlotSummary {
                name: config.name.clone(),
                version: format!("{}.{}", config.version[1], config.version[0]),
            }),
            Err(error) => slots.push(SlotSummary {
                name: format!("unreadable: {error}"),
                version: String::new(),
            }),
        }
    }
    Ok(Summary {
        firmware: text("firmware"),
        uid: text("uid"),
        battery: niri_xmb::flydigi::protocol::Battery::from_raw(field("battery")),
        connect: niri_xmb::flydigi::protocol::ConnectType::from_raw(field("connect")),
        active: field("active"),
        slots,
        device: text("device"),
    })
}

/// A restored input report for fixture sessions that never open USB.
pub(crate) fn restored_input() -> RestoreReport {
    RestoreReport {
        state: niri_xmb::flydigi::protocol::RestoreState::Restored,
        waited_ms: 0,
        detail: "fixture".to_string(),
    }
}

struct FixtureSource;

impl Source for FixtureSource {
    fn open_page(&mut self, target: OpenTarget) -> Result<PageLoad, String> {
        let summary = summary()?;
        let slot = match target {
            OpenTarget::Summary => None,
            OpenTarget::Active => Some(usize::from(summary.active)),
        };
        let slot = slot.map(|slot| SlotLoad {
            slot,
            profile: config(slot),
            lighting: led(),
            input: restored_input(),
        });
        Ok(PageLoad {
            summary,
            slot,
            input: restored_input(),
        })
    }

    fn switch_controller(&mut self) -> Result<PageLoad, String> {
        self.open_page(OpenTarget::Active)
    }

    fn load_slot(&mut self, slot: usize) -> Result<SlotLoad, String> {
        Ok(SlotLoad {
            slot,
            profile: config(slot),
            lighting: led(),
            input: restored_input(),
        })
    }

    fn save(
        &mut self,
        slot: usize,
        _config: Option<&ControllerConfig>,
        _led: Option<&LedConfigV2>,
        _original: &super::Snapshot,
    ) -> Result<SaveReport, SaveFailure> {
        Ok(SaveReport {
            message: format!(
                "Slot {} saved and verified (fixture stub; no device write)",
                slot + 1
            ),
            backup: None,
            input: restored_input(),
            stored: None,
        })
    }
}

impl Page {
    /// Build a page from the captured fixtures with no USB worker. The state
    /// presets drive the same rendering code as the live page.
    pub(crate) fn fixture(options: FixtureOptions) -> Self {
        let mut page = Page::with_source(FixtureSource);
        page.select_slot(options.slot.min(PROFILE_SLOTS - 1));
        match options.state {
            FixtureState::Disconnected => {
                page.summary = None;
                page.summary_error = Some(
                    "FlyDigi Vader 4 not found (045e:028e); connect it in XInput mode \
                     (USB cable or receiver)"
                        .to_string(),
                );
                page.config = None;
                page.baseline_config = None;
                page.led = None;
                page.baseline_led = None;
            }
            state => {
                page.summary = summary().ok();
                if let Ok(config) = config(page.selected) {
                    page.baseline_config = Some(config.clone());
                    page.config = Some(config);
                }
                if let Ok(led) = led() {
                    page.baseline_led = Some(led.clone());
                    page.led = Some(led);
                }
                match state {
                    FixtureState::Busy => {
                        page.activity = Some(Activity::Read(page.selected));
                    }
                    FixtureState::ProfileReady => {
                        // The active profile arrived; lighting is still pending.
                        page.activity = Some(Activity::Read(page.selected));
                        page.led = None;
                        page.baseline_led = None;
                        if let Some(summary) = &mut page.summary {
                            summary.active = page.selected as u8;
                            for (slot, summary) in summary.slots.iter_mut().enumerate() {
                                if slot != page.selected {
                                    *summary = SlotSummary::default();
                                }
                            }
                        }
                    }
                    FixtureState::Dirty => apply_sample_edits(&mut page),
                    FixtureState::Confirm => {
                        apply_sample_edits(&mut page);
                        page.pending_write = Some(page.selected);
                    }
                    FixtureState::Lost
                    | FixtureState::SaveLost
                    | FixtureState::ReadCut
                    | FixtureState::SaveCut
                    | FixtureState::Recovered => {
                        apply_sample_edits(&mut page);
                        replay_lost_controller(&mut page, state);
                    }
                    FixtureState::Refreshed => {
                        if let Some(mut fresh) = page.summary.clone() {
                            fresh.battery = Battery::from_raw(0x12);
                            fresh.connect = ConnectType::Wireless;
                            page.apply_link(Link::Seen(Box::new(fresh)));
                        }
                    }
                    FixtureState::Idle | FixtureState::Disconnected => {}
                }
            }
        }
        page.collapse = Some(CollapsePlan {
            expand: options.focus.as_deref().and_then(section_key),
            expand_all: options.focus.as_deref() == Some("all"),
        });
        if page.config.is_some() && page.led.is_some() {
            page.slots[page.selected] = Some(super::Snapshot {
                config: page.baseline_config.clone(),
                led: page.baseline_led.clone(),
            });
        }
        // The fixture page never sends its opening read jobs.
        page
    }
}

/// Send the page the events a failed session produces, through its own handler.
fn replay_lost_controller(page: &mut Page, state: FixtureState) {
    let saving = matches!(state, FixtureState::SaveLost | FixtureState::SaveCut);
    let absent = matches!(state, FixtureState::Lost | FixtureState::SaveLost);
    let gone = RestoreReport {
        state: RestoreState::Disconnected,
        waited_ms: 0,
        detail: String::new(),
    };
    let (link, error) = if absent {
        let error = "FlyDigi Vader 4 not found (045e:028e); connect it in XInput mode \
                     (USB cable or receiver)";
        (error.to_string(), error)
    } else {
        (gone.message(), "USB write failed: device disconnected")
    };
    let (events, received) = std::sync::mpsc::channel();
    page.events = Some(received);
    let slot = page.selected;
    page.begin(if saving {
        Activity::Write(slot)
    } else {
        Activity::Read(slot)
    });
    let id = page.request_id;
    let link = Link::Lost(link);
    let _ = events.send(Event::Link { id, link });
    let _ = events.send(if saving {
        Event::Saved {
            id,
            slot,
            result: Err(SaveFailure {
                error: if absent {
                    error.to_string()
                } else {
                    format!("profile: {error}")
                },
                profile_written: false,
                lighting_written: false,
                profile_uncertain: false,
                lighting_uncertain: false,
                backup: None,
                input: (!absent).then_some(gone),
                written: None,
            }),
        }
    } else {
        let input = if absent { restored_input() } else { gone };
        Event::Profile {
            id,
            slot,
            result: Err(with_stalled_input(error.to_string(), &input)),
        }
    });
    page.poll();
    if state == FixtureState::Recovered
        && let Ok(mut summary) = summary()
    {
        // An identity reply carries no slot labels.
        summary.slots = vec![SlotSummary::default(); PROFILE_SLOTS];
        page.begin(Activity::Refresh);
        let _ = events.send(Event::Summary {
            id: page.request_id,
            result: Ok(Box::new(PageLoad {
                summary,
                input: restored_input(),
                slot: None,
            })),
            continues: None,
        });
        page.poll();
    }
    // Stay idle once the sender is dropped.
    page.events = None;
}

fn apply_sample_edits(page: &mut Page) {
    let Some(config) = page.config.as_mut() else {
        return;
    };
    let mut changed = false;
    if let Some(key) = config
        .keys
        .iter_mut()
        .find(|key| matches!(key.target, KeyTarget::Button(id) if id != 6))
    {
        key.target = KeyTarget::Button(6);
        changed = true;
    }
    if let Some(key) = config
        .keys
        .iter_mut()
        .find(|key| key.turbo > 0 && key.target != KeyTarget::Button(6))
    {
        key.turbo = 0;
        changed = true;
    }
    if !changed {
        config.name = "Edited".to_string();
    }
}

fn section_key(name: &str) -> Option<&'static str> {
    match name {
        "profile" => Some(SECTION_PROFILE),
        "mapping" => Some(SECTION_MAPPING),
        "sticks" | "curves" => Some(SECTION_STICKS),
        "triggers" => Some(SECTION_TRIGGERS),
        "motion" => Some(SECTION_MOTION),
        "vibration" => Some(SECTION_VIBRATION),
        "macros" => Some(SECTION_MACROS),
        "lighting" => Some(SECTION_LIGHTING),
        "backups" => Some(SECTION_BACKUPS),
        _ => None,
    }
}
