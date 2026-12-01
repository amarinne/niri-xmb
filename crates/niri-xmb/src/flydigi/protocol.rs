//! Transport for the FlyDigi Vader 4 legacy configuration protocol.
//!
//! The controller exposes one vendor-specific interface. In XInput mode the
//! kernel's `xpad` driver owns it; opening the device briefly detaches that
//! driver, sends the request, and reattaches it when the transport is dropped.

use anyhow::{Context, Result, bail};
use nusb::transfer::{Buffer, In, Interrupt, Out, TransferError};
use nusb::{DeviceInfo as UsbDeviceInfo, Endpoint, Interface, MaybeFuture};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::config::{PROFILE_BYTES, PROFILE_PACKETS, PROFILE_REVISION_OFFSET};
use super::led::{LED_BYTES, LED_PACKETS};

pub const VENDOR_ID: u16 = 0x045E;
pub const PRODUCT_ID: u16 = 0x028E;
pub const INTERFACE: u8 = 0;
pub const ENDPOINT_OUT: u8 = 0x05;
pub const ENDPOINT_IN: u8 = 0x81;
pub const PACKET_BYTES: usize = 15;
pub const PACKET_DATA: usize = 10;

pub const CMD_IDENTIFY: u8 = 16;
pub const CMD_READ_CONFIG: u8 = 33;
pub const CMD_READ_CONFIG_ACK: u8 = 34;
pub const CMD_WRITE_START: u8 = 37;
pub const CMD_WRITE_START_ACK: u8 = 35;
pub const CMD_WRITE_DATA: u8 = 36;
pub const CMD_READ_LED: u8 = 38;
pub const CMD_READ_LED_ACK: u8 = 39;
pub const CMD_WRITE_LED_START: u8 = 42;
pub const CMD_WRITE_LED_DATA: u8 = 41;
const CMD_FLASH: u8 = 80;

const READ_TIMEOUT: Duration = Duration::from_millis(300);
const REPLY_TIMEOUT: Duration = Duration::from_millis(500);
const WRITE_ACK_TIMEOUT: Duration = Duration::from_millis(1000);
const MAX_CONFIG_ATTEMPTS: usize = 3;
const MAX_WRITE_ATTEMPTS: usize = 3;
/// Time the kernel gets to re-bind `xpad` after the vendor interface is
/// released. Long enough for udev to finish, short enough not to block the UI.
const RESTORE_TIMEOUT: Duration = Duration::from_millis(1500);

/// Highest charge level the legacy XInput heartbeat reports. The byte is a
/// 0..=5 level, not a percentage; see [`Battery`].
pub const BATTERY_MAX_LEVEL: u8 = 5;

/// Transport reported by the identify reply (`connect_type`, 1 = cable).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectType {
    Wired,
    Wireless,
    Unknown(u8),
}

impl ConnectType {
    pub fn from_raw(raw: u8) -> Self {
        match raw {
            1 => Self::Wired,
            0 => Self::Wireless,
            other => Self::Unknown(other),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Wired => "wired".to_string(),
            Self::Wireless => "wireless".to_string(),
            Self::Unknown(raw) => format!("unknown ({raw})"),
        }
    }
}

/// Battery as the controller reports it in the identify reply.
///
/// The legacy XInput heartbeat packs the charging flag into the high nibble
/// and a discrete charge level (0..=5) into the low nibble. The pad has no
/// percent figure in any command, so a raw byte must never be printed as a
/// percentage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub raw: u8,
    /// Charge level 0..=5, when the low nibble is inside the documented range.
    pub level: Option<u8>,
    pub charging: bool,
}

impl Battery {
    pub fn from_raw(raw: u8) -> Self {
        let low = raw & 0x0F;
        Self {
            raw,
            level: (raw >> 4 <= 1 && low <= BATTERY_MAX_LEVEL).then_some(low),
            charging: raw >> 4 == 1,
        }
    }

    /// Human-readable state: level out of five, charging, or the raw byte.
    pub fn describe(&self) -> String {
        match (self.charging, self.level) {
            (true, Some(level)) => format!("charging (level {level}/{BATTERY_MAX_LEVEL})"),
            (true, None) => "charging".to_string(),
            (false, Some(level)) => format!("level {level}/{BATTERY_MAX_LEVEL}"),
            (false, None) => format!("unknown (raw 0x{:02X})", self.raw),
        }
    }
}

/// Identity and live status reported by command 16.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub device_id: u8,
    pub uid: [u8; 4],
    /// BCD byte holding major.minor, for example 0x69 is firmware 6.9.
    pub firmware_major: u8,
    /// BCD byte holding patch.build, for example 0x33 is firmware 3.3.
    pub firmware_minor: u8,
    pub battery: u8,
    pub cpu_type: u8,
    pub connect_type: u8,
    pub motion: bool,
    pub selected_profile: u8,
}

impl DeviceInfo {
    /// BCD firmware as four numbers, for example `6.9.3.3`.
    pub fn firmware(&self) -> String {
        format!(
            "{}.{}.{}.{}",
            self.firmware_major >> 4,
            self.firmware_major & 0x0F,
            self.firmware_minor >> 4,
            self.firmware_minor & 0x0F
        )
    }

    /// The four stable identity bytes the protocol calls the device UID.
    /// They are not a MAC address and must not be labelled as one.
    pub fn uid_string(&self) -> String {
        self.uid
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(":")
    }

    pub fn battery(&self) -> Battery {
        Battery::from_raw(self.battery)
    }

    pub fn connect(&self) -> ConnectType {
        ConnectType::from_raw(self.connect_type)
    }
}

/// USB-facing details of the controller the transport selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportInfo {
    pub product: String,
    pub serial: String,
    /// USB bus-port path, for example `1-8`.
    pub usb_path: String,
    pub sysfs: PathBuf,
}

impl TransportInfo {
    pub fn describe(&self) -> String {
        let mut text = format!("{} on USB {}", self.product, self.usb_path);
        if !self.serial.is_empty() {
            text.push_str(&format!(" ({})", self.serial));
        }
        text
    }
}

/// What happened to game input when the transport was released.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreState {
    /// The kernel driver (xpad) is bound again and its input node is back.
    Restored,
    /// The controller left the bus; there is nothing to restore.
    Disconnected,
    /// The interface was released but no kernel driver appeared in time.
    Stalled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreReport {
    pub state: RestoreState,
    pub waited_ms: u64,
    pub detail: String,
}

impl RestoreReport {
    pub fn restored(&self) -> bool {
        self.state == RestoreState::Restored
    }

    /// A one-line result for a CLI or a page notice.
    pub fn message(&self) -> String {
        match self.state {
            RestoreState::Restored => "controller input restored".to_string(),
            RestoreState::Disconnected => "controller disconnected".to_string(),
            RestoreState::Stalled => format!(
                "controller input did not return after {} ms; unplug and reconnect the controller",
                self.waited_ms
            ),
        }
    }
}

/// Read-only boundary shared by device reads and fixture-backed checks.
pub trait ConfigReader {
    /// Bound the whole stable-read operation, including packet retries.
    fn set_read_deadline(&mut self, _deadline: Option<Instant>) {}
    fn identify(&mut self) -> Result<DeviceInfo>;
    fn read_config(&mut self, slot: u8) -> Result<Vec<u8>>;
    fn read_led_config(&mut self, slot: u8) -> Result<Vec<u8>>;
}

impl ConfigReader for FlydigiTransport {
    fn set_read_deadline(&mut self, deadline: Option<Instant>) {
        self.read_deadline = deadline;
    }
    /// Read command 16 and return the controller identity.
    ///
    /// The reply rides inside the 32-byte gamepad input report, so the offsets
    /// are taken from the `0xA5` marker: device type, four UID bytes, two BCD
    /// firmware bytes, battery, chip type, connect type, motion, active slot.
    fn identify(&mut self) -> Result<DeviceInfo> {
        self.drain_replies();
        self.write_packet(&frame(CMD_IDENTIFY, &[]))?;
        identify_from(Duration::from_millis(800), |timeout| {
            self.read_reply(timeout)
        })
    }
    fn read_config(&mut self, slot: u8) -> Result<Vec<u8>> {
        FlydigiTransport::read_config(self, slot)
    }
    fn read_led_config(&mut self, slot: u8) -> Result<Vec<u8>> {
        FlydigiTransport::read_led_config(self, slot)
    }
}

/// An open controller connection.
///
/// Dropping this value releases the vendor interface. `nusb` reattaches the
/// kernel driver that was detached for the transaction.
pub struct FlydigiTransport {
    // Keep the device and interface alive for as long as the endpoints exist.
    _device: nusb::Device,
    _interface: Interface,
    ep_out: Endpoint<Interrupt, Out>,
    ep_in: Endpoint<Interrupt, In>,
    read_deadline: Option<Instant>,
    info: TransportInfo,
}

/// One Xbox-identity device on the bus: the cable pad, the receiver, or both.
fn flydigi_candidates() -> Result<(Vec<UsbDeviceInfo>, usize)> {
    let devices = nusb::list_devices()
        .wait()
        .context("list USB devices (is usbfs available?)")?;
    let mut candidates = Vec::new();
    let mut other_xinput = 0usize;
    for info in devices {
        if info.vendor_id() != VENDOR_ID || info.product_id() != PRODUCT_ID {
            continue;
        }
        if is_flydigi_identity(
            info.manufacturer_string().unwrap_or_default(),
            info.product_string().unwrap_or_default(),
        ) {
            candidates.push(info);
        } else {
            // Any Xbox-compatible pad shares this identity. Never detach xpad
            // from a pad this project did not identify as a FlyDigi.
            other_xinput += 1;
        }
    }
    // Deterministic order independent of enumeration order.
    candidates.sort_by(|a, b| a.sysfs_path().cmp(b.sysfs_path()));
    Ok((candidates, other_xinput))
}

fn is_flydigi_identity(manufacturer: &str, product: &str) -> bool {
    let identity = format!("{manufacturer} {product}").to_ascii_lowercase();
    identity.contains("flydigi") || identity.contains("vader")
}

/// The cable pad and the receiver share one USB identity; only the identify
/// reply says which transport is live. Prefer the wired one (connect type 1)
/// so a plugged-in cable is never shadowed by a stale receiver entry.
fn pick_candidate(connect_types: &[u8]) -> Option<usize> {
    connect_types
        .iter()
        .position(|raw| *raw == 1)
        .or((!connect_types.is_empty()).then_some(0))
}

fn open_candidate(info: &UsbDeviceInfo) -> Result<FlydigiTransport> {
    let product = info.product_string().unwrap_or_default().to_string();
    let serial = info.serial_number().unwrap_or_default().to_string();
    let sysfs = info.sysfs_path().to_path_buf();
    let usb_path = sysfs
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let device = info.open().wait().with_context(|| {
        "open the FlyDigi USB device; install the niri-xmb FlyDigi udev rule \
         so the active seat user gets access"
    })?;
    let interface = device
        .detach_and_claim_interface(INTERFACE)
        .wait()
        .with_context(|| {
            "detach xpad and claim the FlyDigi vendor interface; close games \
             or Steam Input that may be holding the controller"
        })?;
    let ep_out = interface
        .endpoint::<Interrupt, Out>(ENDPOINT_OUT)
        .with_context(|| format!("open interrupt OUT endpoint {ENDPOINT_OUT:#04x}"))?;
    let ep_in = interface
        .endpoint::<Interrupt, In>(ENDPOINT_IN)
        .with_context(|| format!("open interrupt IN endpoint {ENDPOINT_IN:#04x}"))?;
    Ok(FlydigiTransport {
        _device: device,
        _interface: interface,
        ep_out,
        ep_in,
        read_deadline: None,
        info: TransportInfo {
            product,
            serial,
            usb_path,
            sysfs,
        },
    })
}

impl FlydigiTransport {
    /// Open the controller the user is most likely playing with.
    ///
    /// The cable pad and the 2.4 GHz receiver both enumerate as
    /// `045e:028e`. Every FlyDigi candidate is probed read-only and the wired
    /// connection wins; a receiver with no pad behind it cannot answer and is
    /// skipped instead of aborting the whole operation.
    pub fn open() -> Result<Self> {
        Self::open_and_identify().map(|(transport, _)| transport)
    }

    /// Open the controller and return its identify reply, using one probe.
    pub fn open_and_identify() -> Result<(Self, DeviceInfo)> {
        let (candidates, other_xinput) = flydigi_candidates()?;
        if candidates.is_empty() {
            let suffix = if other_xinput > 0 {
                format!(
                    "; {other_xinput} other Xbox-compatible pad(s) are present and were left alone"
                )
            } else {
                String::new()
            };
            bail!(
                "FlyDigi Vader 4 not found ({VENDOR_ID:04x}:{PRODUCT_ID:04x}); \
                 connect it in XInput mode (USB cable or receiver){suffix}"
            );
        }
        let mut probed = Vec::new();
        let mut failures = Vec::new();
        for info in candidates {
            let product = info.product_string().unwrap_or_default().to_string();
            match open_candidate(&info) {
                Ok(mut transport) => match transport.identify() {
                    Ok(identity) => {
                        probed.push((transport, identity));
                    }
                    Err(error) => {
                        let restore = transport.release();
                        failures.push(format!("{product}: {error:#}; {}", restore.message()));
                    }
                },
                Err(error) => failures.push(format!("{product}: {error:#}")),
            }
        }
        if probed.is_empty() {
            bail!(
                "the FlyDigi controller(s) did not answer the identify request: {}",
                failures.join("; ")
            );
        }
        let connect_types: Vec<u8> = probed.iter().map(|(_, info)| info.connect_type).collect();
        let index = pick_candidate(&connect_types).unwrap_or(0);
        let selected = probed.swap_remove(index);
        for (transport, _) in probed {
            let restore = transport.release();
            if !restore.restored() {
                let selected_restore = selected.0.release();
                bail!(
                    "{}; selected {}",
                    restore.message(),
                    selected_restore.message()
                );
            }
        }
        Ok(selected)
    }

    pub fn info(&self) -> &TransportInfo {
        &self.info
    }

    /// Release the vendor interface and wait for game input to come back.
    ///
    /// Use this instead of dropping the transport when the caller can report
    /// the result: a controller whose `xpad` binding never returns is not
    /// usable by a game even though the configuration operation finished.
    pub fn release(self) -> RestoreReport {
        let interface_dir = interface_sysfs_dir(&self.info.sysfs, INTERFACE);
        drop(self);
        wait_for_restore(&interface_dir, RESTORE_TIMEOUT)
    }

    fn write_packet(&mut self, packet: &[u8; PACKET_BYTES]) -> Result<()> {
        let timeout = remaining_timeout(self.read_deadline, REPLY_TIMEOUT)?;
        let completion = self
            .ep_out
            .transfer_blocking(packet.to_vec().into(), timeout);
        completion
            .status
            .map_err(|error| anyhow::anyhow!("USB write failed: {error}"))?;
        check_write_len(completion.actual_len)
    }

    fn read_reply(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let timeout = remaining_timeout(self.read_deadline, timeout)?;
        let completion = self.ep_in.transfer_blocking(Buffer::new(64), timeout);
        match completion.status {
            Ok(()) => {
                let mut data = completion.buffer.to_vec();
                data.truncate(completion.actual_len);
                Ok(Some(data))
            }
            Err(TransferError::Cancelled) => Ok(None),
            Err(error) => bail!("USB read failed: {error}"),
        }
    }

    /// Discard stale replies left over from the previous transaction and give
    /// the controller a moment to finish committing a write.
    fn drain_replies(&mut self) {
        for _ in 0..32 {
            match self.read_reply(Duration::from_millis(15)) {
                Ok(Some(_)) => {}
                _ => break,
            }
        }
    }

    /// Wait for the controller to finish a commit, then discard its duplicate
    /// acknowledgements.
    pub fn settle(&mut self) {
        std::thread::sleep(Duration::from_millis(180));
        self.drain_replies();
    }

    /// Read one profile slot (0..=3) as a raw 840-byte blob.
    pub fn read_config(&mut self, slot: u8) -> Result<Vec<u8>> {
        self.with_slot(slot, |transport| transport.read_config_selected(slot))
    }

    fn read_config_selected(&mut self, slot: u8) -> Result<Vec<u8>> {
        if slot >= 4 {
            bail!("profile slot must be 0..=3, got {slot}");
        }
        let mut last_error = None;
        for attempt in 1..=MAX_CONFIG_ATTEMPTS {
            match self.read_config_once(slot) {
                Ok(blob) if blob.len() == PROFILE_BYTES => return Ok(blob),
                Ok(blob) => {
                    last_error = Some(anyhow::anyhow!(
                        "profile slot {slot} returned {} bytes, expected {PROFILE_BYTES}",
                        blob.len()
                    ));
                }
                Err(error) => last_error = Some(error),
            }
            if attempt < MAX_CONFIG_ATTEMPTS {
                std::thread::sleep(Duration::from_millis(80));
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow::anyhow!("failed to read profile slot {slot}")))
    }

    fn read_config_once(&mut self, slot: u8) -> Result<Vec<u8>> {
        self.drain_replies();
        self.write_packet(&frame(CMD_READ_CONFIG, &[slot]))?;
        collect_packets(
            CMD_READ_CONFIG_ACK,
            PROFILE_PACKETS,
            PROFILE_BYTES,
            &format!("slot {slot}"),
            |timeout| self.read_reply(timeout),
        )
    }

    /// Write one profile slot. The blob must be exactly 840 bytes.
    pub fn write_config(&mut self, slot: u8, blob: &[u8]) -> Result<()> {
        self.with_slot(slot, |transport| {
            transport.write_config_selected(slot, blob)
        })
    }

    fn write_config_selected(&mut self, slot: u8, blob: &[u8]) -> Result<()> {
        self.stage_config_selected(slot, blob)?;
        let revision = u16::from_be_bytes([
            blob[PROFILE_REVISION_OFFSET],
            blob[PROFILE_REVISION_OFFSET + 1],
        ]);
        self.commit_flash(revision.wrapping_add(1).to_be_bytes())
    }

    fn stage_config_selected(&mut self, slot: u8, blob: &[u8]) -> Result<()> {
        if slot >= 4 {
            bail!("profile slot must be 0..=3, got {slot}");
        }
        if blob.len() != PROFILE_BYTES {
            bail!(
                "refusing to write {} bytes; a profile must be {PROFILE_BYTES} bytes",
                blob.len()
            );
        }
        let packets = blob.as_chunks::<PACKET_DATA>().0;
        if packets.len() != PROFILE_PACKETS {
            bail!(
                "profile has {} packets, expected {PROFILE_PACKETS}",
                packets.len()
            );
        }

        self.drain_replies();
        let start = profile_write_start(slot);
        if !self.send_with_ack(&start, &[CMD_WRITE_START, CMD_WRITE_START_ACK], 0)? {
            bail!("controller did not acknowledge the profile write start");
        }

        for (index, packet) in packets.iter().enumerate() {
            let mut payload = [0u8; PACKET_DATA];
            payload.copy_from_slice(packet);
            let mut args = Vec::with_capacity(12);
            args.extend_from_slice(&payload);
            args.push(0xA0);
            args.push(index as u8);
            let packet = frame(CMD_WRITE_DATA, &args);
            if !self.send_with_ack(&packet, &[CMD_WRITE_DATA], index as u8 + 1)? {
                bail!("controller did not acknowledge config packet {index}");
            }
        }
        Ok(())
    }

    /// Read the advanced LED configuration for one profile slot.
    pub fn read_led_config(&mut self, slot: u8) -> Result<Vec<u8>> {
        self.with_slot(slot, |transport| transport.read_led_selected(slot))
    }

    fn read_led_selected(&mut self, slot: u8) -> Result<Vec<u8>> {
        if slot >= 4 {
            bail!("LED slot must be 0..=3, got {slot}");
        }
        let mut last_error = None;
        for attempt in 1..=MAX_CONFIG_ATTEMPTS {
            match self.read_led_once(slot) {
                Ok(blob) if blob.len() == LED_BYTES => return Ok(blob),
                Ok(blob) => {
                    last_error = Some(anyhow::anyhow!(
                        "LED config returned {} bytes, expected {LED_BYTES}",
                        blob.len()
                    ));
                }
                Err(error) => last_error = Some(error),
            }
            if attempt < MAX_CONFIG_ATTEMPTS {
                std::thread::sleep(Duration::from_millis(80));
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow::anyhow!("failed to read the LED config")))
    }

    fn read_led_once(&mut self, slot: u8) -> Result<Vec<u8>> {
        self.drain_replies();
        self.write_packet(&frame(CMD_READ_LED, &[slot]))?;
        collect_packets(
            CMD_READ_LED_ACK,
            LED_PACKETS,
            LED_BYTES,
            "LED config",
            |timeout| self.read_reply(timeout),
        )
    }

    /// Write the advanced LED configuration for one profile slot.
    pub fn write_led_config(&mut self, slot: u8, blob: &[u8]) -> Result<()> {
        self.with_slot(slot, |transport| transport.write_led_selected(slot, blob))
    }

    fn write_led_selected(&mut self, slot: u8, blob: &[u8]) -> Result<()> {
        if slot >= 4 {
            bail!("LED slot must be 0..=3, got {slot}");
        }
        if blob.len() != LED_BYTES {
            bail!(
                "refusing to write {} LED bytes; expected {LED_BYTES}",
                blob.len()
            );
        }
        let packets = blob.as_chunks::<PACKET_DATA>().0;
        if packets.len() != LED_PACKETS {
            bail!(
                "LED config has {} packets, expected {LED_PACKETS}",
                packets.len()
            );
        }
        let profile = self.read_config_selected(slot)?;
        let revision = u16::from_be_bytes([
            profile[PROFILE_REVISION_OFFSET],
            profile[PROFILE_REVISION_OFFSET + 1],
        ]);
        // Full lighting writes do not erase old flash bits. Start a full slot
        // transfer with its unchanged profile, then send lighting before save.
        // Writing lighting alone was observed to store old & requested bytes.
        self.stage_config_selected(slot, &profile)?;
        self.drain_replies();
        let start = led_write_start(slot);
        if !self.send_with_ack(&start, &[CMD_WRITE_LED_START], 0)? {
            bail!("controller did not acknowledge the LED write start");
        }
        for (index, packet) in packets.iter().enumerate() {
            let mut payload = [0u8; PACKET_DATA];
            payload.copy_from_slice(packet);
            let mut args = Vec::with_capacity(12);
            args.extend_from_slice(&payload);
            args.push(0xA0);
            args.push(index as u8);
            let packet = frame(CMD_WRITE_LED_DATA, &args);
            if !self.send_with_ack(&packet, &[CMD_WRITE_LED_DATA], index as u8 + 1)? {
                bail!("controller did not acknowledge LED packet {index}");
            }
        }
        self.commit_flash(revision.wrapping_add(1).to_be_bytes())
    }

    fn commit_flash(&mut self, random_id: [u8; 2]) -> Result<()> {
        // Data acknowledgements only confirm staging. Flash save uses the next
        // revision as its token; readback determines the stored revision.
        self.write_packet(&frame(CMD_FLASH, &[3, random_id[0], random_id[1]]))?;
        let reply = self
            .wait_for_ack(&[CMD_FLASH], AckMatch::ExactSubcommand(3))?
            .context("controller did not acknowledge flash save; persistence is unknown")?;
        if reply.get(2) != Some(&3) || reply.get(3) != Some(&1) {
            bail!("controller rejected flash save; persistence is unknown");
        }
        // Space Station waits 500 ms before checking a save. Switching slots
        // immediately after the acknowledgement can reload the previous data.
        std::thread::sleep(Duration::from_millis(500));
        self.settle();
        Ok(())
    }

    fn switch_slot(&mut self, slot: u8) -> Result<()> {
        self.drain_replies();
        self.write_packet(&frame(CMD_FLASH, &[5, slot]))?;
        let reply = self
            .wait_for_ack(&[CMD_FLASH], AckMatch::ExactSubcommand(5))?
            .context("controller did not acknowledge the active slot change")?;
        if reply.get(2) != Some(&5) {
            bail!("controller returned an unrelated slot-change reply");
        }
        self.settle();
        if self.identify()?.selected_profile != slot {
            bail!("controller did not select slot {slot}; reply {reply:02X?}");
        }
        Ok(())
    }

    fn with_slot<T>(
        &mut self,
        slot: u8,
        operation: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        if slot >= 4 {
            bail!("profile slot must be 0..=3, got {slot}");
        }
        let active = self.identify()?.selected_profile;
        if active >= 4 {
            bail!("controller reported invalid active slot {active}; nothing was written");
        }
        if active == slot {
            return operation(self);
        }
        let result = self.switch_slot(slot).and_then(|()| operation(self));
        let deadline = self.read_deadline.take();
        let restored = self.switch_slot(active);
        self.read_deadline = deadline;
        if let Err(error) = restored {
            let detail = result
                .as_ref()
                .err()
                .map(|error| format!("; operation failed: {error:#}"))
                .unwrap_or_default();
            bail!("restoring active slot {active} failed: {error:#}{detail}");
        }
        result
    }

    fn send_with_ack(
        &mut self,
        packet: &[u8; PACKET_BYTES],
        commands: &[u8],
        min_index: u8,
    ) -> Result<bool> {
        for _ in 0..MAX_WRITE_ATTEMPTS {
            self.write_packet(packet)?;
            if self
                .wait_for_ack(commands, AckMatch::MinIndex(min_index))?
                .is_some()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn wait_for_ack(&mut self, commands: &[u8], matcher: AckMatch) -> Result<Option<Vec<u8>>> {
        wait_for_ack_from(commands, matcher, WRITE_ACK_TIMEOUT, |timeout| {
            self.read_reply(timeout)
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AckMatch {
    /// Monotonic packet index (or 0 for write-start ACKs): `reply[2] >= min`.
    MinIndex(u8),
    /// Exact subcommand opcode (used by `CMD_FLASH` subcommands): `reply[2] == expected`.
    ExactSubcommand(u8),
}

impl AckMatch {
    fn matches(self, byte: u8) -> bool {
        match self {
            Self::MinIndex(min) => byte >= min,
            Self::ExactSubcommand(expected) => byte == expected,
        }
    }
}

fn check_write_len(actual_len: usize) -> Result<()> {
    if actual_len != PACKET_BYTES {
        bail!("short USB write: sent {actual_len} of {PACKET_BYTES} bytes");
    }
    Ok(())
}

fn is_bcd(byte: u8) -> bool {
    (byte >> 4) <= 9 && (byte & 0x0F) <= 9
}

fn parse_identify_reply(reply: &[u8]) -> Option<DeviceInfo> {
    if reply.len() < 14 {
        return None;
    }
    if reply[2] == 0
        || !is_bcd(reply[7])
        || !is_bcd(reply[8])
        || reply[12] > 1
        || usize::from(reply[13]) >= super::config::PROFILE_SLOTS
    {
        return None;
    }
    Some(DeviceInfo {
        device_id: reply[2],
        uid: [reply[3], reply[4], reply[5], reply[6]],
        firmware_minor: reply[7],
        firmware_major: reply[8],
        battery: reply[9],
        cpu_type: reply[10],
        connect_type: reply[11],
        motion: reply[12] != 0,
        selected_profile: reply[13],
    })
}

fn identify_from(
    timeout: Duration,
    mut read_reply: impl FnMut(Duration) -> Result<Option<Vec<u8>>>,
) -> Result<DeviceInfo> {
    let deadline = Instant::now() + timeout;
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        if remaining.is_zero() {
            break;
        }
        let Some(data) = read_reply(REPLY_TIMEOUT.min(remaining))? else {
            continue;
        };
        if let Some(reply) = find_reply_matching(&data, CMD_IDENTIFY, 14, |reply| {
            parse_identify_reply(reply).is_some()
        }) && let Some(info) = parse_identify_reply(reply)
        {
            return Ok(info);
        }
    }
    bail!("the controller did not answer the identify request")
}

fn wait_for_ack_from(
    commands: &[u8],
    matcher: AckMatch,
    timeout: Duration,
    mut read_reply: impl FnMut(Duration) -> Result<Option<Vec<u8>>>,
) -> Result<Option<Vec<u8>>> {
    let deadline = Instant::now() + timeout;
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        if remaining.is_zero() {
            break;
        }
        let Some(data) = read_reply(remaining)? else {
            break;
        };
        for &command in commands {
            let min_len = if command == CMD_FLASH { 4 } else { 3 };
            if let Some(reply) =
                find_reply_matching(&data, command, min_len, |reply| matcher.matches(reply[2]))
            {
                return Ok(Some(reply.to_vec()));
            }
        }
    }
    Ok(None)
}

fn profile_write_start(slot: u8) -> [u8; PACKET_BYTES] {
    frame(CMD_WRITE_START, &[PROFILE_PACKETS as u8, 0xA0, slot])
}

fn led_write_start(slot: u8) -> [u8; PACKET_BYTES] {
    frame(CMD_WRITE_LED_START, &[slot, LED_PACKETS as u8])
}

fn interface_sysfs_dir(sysfs: &Path, interface: u8) -> PathBuf {
    let name = sysfs
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    // Sysfs names interfaces as device:configuration.interface. The legacy
    // Xbox-compatible controller exposes configuration 1, interface 0.
    sysfs.join(format!("{name}:1.{interface}"))
}

/// `None` means "not yet"; the caller keeps waiting until the deadline.
fn probe_restore(interface_dir: &Path) -> Option<RestoreState> {
    if !interface_dir.exists() {
        return Some(RestoreState::Disconnected);
    }
    // A bound driver is not usable input until it registers its input node.
    // Check the node rather than the driver name so a kernel that binds a
    // different gamepad driver still counts as restored.
    let has_input = std::fs::read_dir(interface_dir.join("input"))
        .map(|entries| {
            entries
                .flatten()
                .any(|entry| entry.file_name().to_string_lossy().starts_with("input"))
        })
        .unwrap_or(false);
    has_input.then_some(RestoreState::Restored)
}

fn wait_for_restore(interface_dir: &Path, timeout: Duration) -> RestoreReport {
    let started = Instant::now();
    loop {
        if let Some(state) = probe_restore(interface_dir) {
            let waited_ms = started.elapsed().as_millis() as u64;
            let detail = match state {
                RestoreState::Restored => {
                    format!("kernel driver re-bound after {waited_ms} ms")
                }
                RestoreState::Disconnected => "controller left the USB bus".to_string(),
                RestoreState::Stalled => String::new(),
            };
            return RestoreReport {
                state,
                waited_ms,
                detail,
            };
        }
        if started.elapsed() >= timeout {
            return RestoreReport {
                state: RestoreState::Stalled,
                waited_ms: started.elapsed().as_millis() as u64,
                detail: format!(
                    "no kernel driver on {} after {} ms",
                    interface_dir.display(),
                    timeout.as_millis()
                ),
            };
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn remaining_timeout(deadline: Option<Instant>, requested: Duration) -> Result<Duration> {
    match deadline {
        Some(deadline) => {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("controller read timed out; nothing was written");
            }
            Ok(requested.min(remaining))
        }
        None => Ok(requested),
    }
}

/// Receive a complete blob from the interrupt packet stream.
fn collect_packets(
    command: u8,
    packet_count: usize,
    byte_count: usize,
    description: &str,
    mut read_reply: impl FnMut(Duration) -> Result<Option<Vec<u8>>>,
) -> Result<Vec<u8>> {
    let mut packets: BTreeMap<u8, Vec<u8>> = BTreeMap::new();
    let mut last_packet = Instant::now();
    let deadline = last_packet + Duration::from_secs(3);
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        if remaining.is_zero() {
            break;
        }
        let Some(data) = read_reply(READ_TIMEOUT.min(remaining))? else {
            if last_packet.elapsed() >= READ_TIMEOUT {
                break;
            }
            continue;
        };
        let reply = if let Some(reply) = find_reply_matching(&data, command, 13, |reply| {
            usize::from(reply[2]) < packet_count
        }) {
            reply
        } else if let Some(reply) = find_reply_matching(&data, command, 13, |reply| {
            usize::from(reply[2]) >= packet_count
                && (reply.len() == data.len() || has_valid_checksum(reply))
        }) {
            bail!("{description} returned invalid packet index {}", reply[2]);
        } else {
            continue;
        };
        let index = reply[2];
        packets.insert(index, reply[3..13].to_vec());
        if packets.len() == packet_count {
            break;
        }
        last_packet = Instant::now();
    }
    if packets.is_empty() {
        bail!("no config packets received for {description}");
    }
    let count = *packets.keys().next_back().unwrap_or(&0) as usize + 1;
    if count != packet_count {
        bail!("{description} reported {count} config packets, expected {packet_count}");
    }
    let missing: Vec<u8> = (0..packet_count as u8)
        .filter(|index| !packets.contains_key(index))
        .collect();
    if !missing.is_empty() {
        bail!("{description} is missing config packets {missing:?}");
    }
    let mut blob = Vec::with_capacity(byte_count);
    for index in 0..packet_count as u8 {
        blob.extend_from_slice(&packets[&index]);
    }
    Ok(blob)
}

/// Build a 15-byte legacy packet with a trailing checksum.
pub fn frame(command: u8, args: &[u8]) -> [u8; PACKET_BYTES] {
    debug_assert!(
        args.len() <= PACKET_BYTES - 3,
        "frame args length {} exceeds payload capacity {}",
        args.len(),
        PACKET_BYTES - 3
    );
    let mut packet = [0u8; PACKET_BYTES];
    packet[0] = 0xA5;
    packet[1] = command;
    let count = args.len().min(PACKET_BYTES - 3);
    packet[2..2 + count].copy_from_slice(&args[..count]);
    packet[PACKET_BYTES - 1] = packet[..PACKET_BYTES - 1]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
    packet
}

fn has_valid_checksum(reply: &[u8]) -> bool {
    if reply.len() < PACKET_BYTES {
        return false;
    }
    let sum = reply[..PACKET_BYTES - 1]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
    reply[PACKET_BYTES - 1] == sum
}

/// Locate a reply payload whose opcode-specific predicate matches.
///
/// Input reports carry live gamepad bytes before the reply, so every `[0xA5,
/// command]` candidate is checked rather than stopping at the first prefix
/// match. A checksum-valid 15-byte frame takes precedence, and otherwise the
/// rightmost matching candidate wins over any earlier prefix bytes.
fn find_reply_matching<'a>(
    data: &'a [u8],
    command: u8,
    min_len: usize,
    mut predicate: impl FnMut(&[u8]) -> bool,
) -> Option<&'a [u8]> {
    let min_len = min_len.max(2);
    if data.len() < min_len {
        return None;
    }
    let mut best_checksum: Option<&'a [u8]> = None;
    let mut best_plain: Option<&'a [u8]> = None;
    for index in 0..=data.len() - min_len {
        if data[index] != 0xA5 || data[index + 1] != command {
            continue;
        }
        let candidate = &data[index..];
        if !predicate(candidate) {
            continue;
        }
        if has_valid_checksum(candidate) {
            best_checksum = Some(candidate);
        } else {
            best_plain = Some(candidate);
        }
    }
    best_checksum.or(best_plain)
}

#[cfg(test)]
/// Locate a reply payload and return everything from the `0xA5` marker on.
fn find_reply(data: &[u8], command: u8) -> Option<&[u8]> {
    find_reply_matching(data, command, 2, |_| true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_have_marker_and_checksum() {
        let packet = frame(CMD_READ_CONFIG, &[0]);
        assert_eq!(packet[0], 0xA5);
        assert_eq!(packet[1], CMD_READ_CONFIG);
        assert_eq!(packet[2], 0);
        let sum = packet[..14]
            .iter()
            .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        assert_eq!(packet[14], sum);
    }

    #[test]
    fn finds_reply_after_report_prefix() {
        let mut data = vec![0u8; 15];
        data.extend_from_slice(&[0xA5, CMD_IDENTIFY, 85]);
        let reply = find_reply(&data, CMD_IDENTIFY).expect("reply");
        assert_eq!(reply, &[0xA5, CMD_IDENTIFY, 85]);
    }

    #[test]
    fn profile_and_lighting_starts_use_their_distinct_layouts() {
        // Full profile and lighting transfers have different starts.
        for slot in 0..4 {
            let profile = profile_write_start(slot);
            assert_eq!(&profile[..5], &[0xA5, 37, 84, 0xA0, slot]);
            assert_eq!(profile[14], 0xBE + slot);
            let led = led_write_start(slot);
            assert_eq!(&led[..4], &[0xA5, 42, slot, 50]);
            assert_eq!(led[14], 1 + slot);
        }
    }

    #[test]
    fn battery_is_a_five_level_scale_with_a_charging_nibble() {
        // Captured reply byte 4 is level 4 of 5, not four percent.
        let level = Battery::from_raw(4);
        assert_eq!(level.level, Some(4));
        assert!(!level.charging);
        assert_eq!(level.describe(), "level 4/5");

        // High nibble 1 is the charging flag the SDK turns into level 6.
        let charging = Battery::from_raw(0x14);
        assert!(charging.charging);
        assert_eq!(charging.level, Some(4));
        assert_eq!(charging.describe(), "charging (level 4/5)");

        // A value outside the documented 0..=5 scale stays unknown.
        let unknown = Battery::from_raw(0x0F);
        assert_eq!(unknown.level, None);
        assert_eq!(unknown.describe(), "unknown (raw 0x0F)");
        assert_eq!(Battery::from_raw(0x24).level, None);
        assert_eq!(Battery::from_raw(0x24).describe(), "unknown (raw 0x24)");
    }

    #[test]
    fn firmware_prints_bcd_nibbles() {
        let info = DeviceInfo {
            device_id: 85,
            uid: [0x8F, 0x89, 0x90, 0x38],
            firmware_major: 0x69,
            firmware_minor: 0x33,
            battery: 4,
            cpu_type: 0,
            connect_type: 1,
            motion: false,
            selected_profile: 0,
        };
        assert_eq!(info.firmware(), "6.9.3.3");
        assert_eq!(info.uid_string(), "8F:89:90:38");
        assert_eq!(info.connect(), ConnectType::Wired);
        assert_eq!(ConnectType::from_raw(0).label(), "wireless");
        assert_eq!(
            ConnectType::from_raw(7).label(),
            "unknown (7)",
            "an unknown transport is reported, not mapped to wired"
        );
    }

    #[test]
    fn wired_candidate_wins_over_a_receiver() {
        assert_eq!(pick_candidate(&[0, 1]), Some(1));
        assert_eq!(pick_candidate(&[2, 1, 0]), Some(1));
        assert_eq!(pick_candidate(&[0]), Some(0));
        assert_eq!(pick_candidate(&[]), None);
    }

    #[test]
    fn non_flydigi_xbox_pads_are_never_selected() {
        assert!(is_flydigi_identity("Flydigi", "Flydigi VADER4"));
        assert!(is_flydigi_identity("", "VADER4"));
        assert!(!is_flydigi_identity("Microsoft", "Xbox 360 Controller"));
        assert!(!is_flydigi_identity("", ""));
    }

    #[test]
    fn restore_uses_configuration_then_interface_in_sysfs_path() {
        assert_eq!(
            interface_sysfs_dir(Path::new("/sys/bus/usb/devices/1-8"), 0),
            Path::new("/sys/bus/usb/devices/1-8/1-8:1.0")
        );
    }

    #[test]
    fn restore_wait_reports_restored_disconnected_and_stalled() {
        let root = std::env::temp_dir().join(format!(
            "niri-xmb-restore-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let interface = root.join("1-8:1.0");
        std::fs::create_dir_all(interface.join("input/input7")).unwrap();

        // A bound driver with its input node is the restored state.
        let report = wait_for_restore(&interface, Duration::from_millis(50));
        assert_eq!(report.state, RestoreState::Restored);
        assert!(report.restored());
        assert_eq!(report.message(), "controller input restored");

        // Removing the whole device is a disconnect, not a stall.
        std::fs::remove_dir_all(&root).unwrap();
        let report = wait_for_restore(&interface, Duration::from_millis(50));
        assert_eq!(report.state, RestoreState::Disconnected);
        assert_eq!(report.message(), "controller disconnected");

        // A released interface with no input node never reports success.
        std::fs::create_dir_all(&interface).unwrap();
        let report = wait_for_restore(&interface, Duration::from_millis(40));
        assert_eq!(report.state, RestoreState::Stalled);
        assert!(report.message().contains("did not return"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod perf {
    use super::*;

    #[test]
    #[ignore = "fixture packet performance measurement"]
    fn measure_flydigi_packets() {
        for (command, blob) in [
            (
                CMD_READ_CONFIG_ACK,
                include_bytes!("../../tests/fixtures/flydigi/slot0.bin").as_slice(),
            ),
            (
                CMD_READ_LED_ACK,
                include_bytes!("../../tests/fixtures/flydigi/led0.bin").as_slice(),
            ),
        ] {
            let mut samples = Vec::new();
            for _ in 0..5 {
                let mut replies =
                    blob.as_chunks::<PACKET_DATA>()
                        .0
                        .iter()
                        .enumerate()
                        .map(|(index, bytes)| {
                            let mut args = vec![index as u8];
                            args.extend_from_slice(bytes);
                            frame(command, &args).to_vec()
                        });
                let mut timeouts = 0;
                let started = Instant::now();
                let result = collect_packets(
                    command,
                    blob.len() / PACKET_DATA,
                    blob.len(),
                    "fixture",
                    |timeout| {
                        if let Some(reply) = replies.next() {
                            return Ok(Some(reply));
                        }
                        timeouts += 1;
                        std::thread::sleep(timeout);
                        Ok(None)
                    },
                )
                .expect("complete fixture");
                samples.push(started.elapsed().as_secs_f64() * 1000.0);
                assert_eq!(result, blob);
                println!(
                    "command {command}: {} packets, {timeouts} terminal timeouts",
                    blob.len() / PACKET_DATA
                );
            }
            samples.sort_by(f64::total_cmp);
            println!(
                "command {command}: 5 samples median {:.3} ms, range {:.3}..{:.3} ms",
                samples[2], samples[0], samples[4]
            );
        }
    }
}

#[cfg(test)]
mod packet_tests {
    use super::*;

    fn packets(command: u8, blob: &[u8]) -> Vec<Vec<u8>> {
        blob.as_chunks::<PACKET_DATA>()
            .0
            .iter()
            .enumerate()
            .map(|(index, bytes)| {
                let mut args = vec![index as u8];
                args.extend_from_slice(bytes);
                frame(command, &args).to_vec()
            })
            .collect()
    }

    #[test]
    fn complete_profile_and_led_return_without_a_terminal_timeout() {
        for (command, blob) in [
            (
                CMD_READ_CONFIG_ACK,
                include_bytes!("../../tests/fixtures/flydigi/slot0.bin").as_slice(),
            ),
            (
                CMD_READ_LED_ACK,
                include_bytes!("../../tests/fixtures/flydigi/led0.bin").as_slice(),
            ),
        ] {
            let mut replies = packets(command, blob);
            replies.reverse(); // Arrival order does not affect assembly.
            replies.insert(1, replies[0].clone()); // Duplicates do not complete a blob early.
            let mut replies = replies.into_iter();
            let result = collect_packets(
                command,
                blob.len() / PACKET_DATA,
                blob.len(),
                "fixture",
                |_| {
                    Ok(Some(replies.next().expect(
                        "must finish when every unique packet has arrived",
                    )))
                },
            )
            .unwrap();
            assert_eq!(result, blob);
        }
    }

    #[test]
    fn missing_malformed_and_wrong_command_packets_never_form_a_profile() {
        let blob = include_bytes!("../../tests/fixtures/flydigi/slot0.bin");
        let mut replies = packets(CMD_READ_CONFIG_ACK, blob);
        replies.remove(30);
        replies.insert(0, vec![0xA5, CMD_READ_CONFIG_ACK, 30]);
        replies.insert(0, frame(CMD_READ_LED_ACK, &[30; 11]).to_vec());
        let mut replies = replies.into_iter();
        let result = collect_packets(
            CMD_READ_CONFIG_ACK,
            PROFILE_PACKETS,
            PROFILE_BYTES,
            "fixture",
            |timeout| {
                if let Some(reply) = replies.next() {
                    return Ok(Some(reply));
                }
                std::thread::sleep(timeout);
                Ok(None)
            },
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("missing config packets [30]")
        );
    }

    #[test]
    fn out_of_range_packet_and_disconnect_fail_without_panicking() {
        let error = collect_packets(
            CMD_READ_CONFIG_ACK,
            PROFILE_PACKETS,
            PROFILE_BYTES,
            "fixture",
            |_| Ok(Some(frame(CMD_READ_CONFIG_ACK, &[255; 11]).to_vec())),
        )
        .unwrap_err();
        assert!(error.to_string().contains("invalid packet index 255"));
        let error = collect_packets(CMD_READ_LED_ACK, LED_PACKETS, LED_BYTES, "fixture", |_| {
            bail!("disconnected")
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "disconnected");
    }
}

#[cfg(test)]
mod deadline_tests {
    use super::*;
    #[test]
    fn read_deadline_caps_transfers_and_does_not_change_unbounded_writes() {
        assert_eq!(
            remaining_timeout(None, WRITE_ACK_TIMEOUT).unwrap(),
            WRITE_ACK_TIMEOUT
        );
        let timeout = remaining_timeout(
            Some(Instant::now() + Duration::from_millis(50)),
            READ_TIMEOUT,
        )
        .unwrap();
        assert!(timeout <= Duration::from_millis(50));
        assert!(
            remaining_timeout(Some(Instant::now() - Duration::from_secs(1)), READ_TIMEOUT).is_err()
        );
    }

    #[test]
    fn prefix_noise_is_skipped_for_identify_packets_and_acks() {
        // Real identify reply after a 15-byte joystick prefix that contains a
        // coincidental [0xA5, CMD_IDENTIFY] with invalid BCD/slot bytes.
        let mut report = vec![
            0x00,
            0x01,
            0xA5,
            CMD_IDENTIFY,
            85,
            1,
            2,
            3,
            4,
            0xFF, // invalid BCD
            0xFF, // invalid BCD
            4,
            0,
            1,
            0,
        ];
        let valid_identify = frame(
            CMD_IDENTIFY,
            &[85, 0x8F, 0x89, 0x90, 0x38, 0x33, 0x69, 4, 0, 1, 0, 2],
        );
        report.extend_from_slice(&valid_identify);
        let mut reports = vec![report].into_iter();
        let info = identify_from(Duration::from_millis(200), |_| Ok(reports.next())).unwrap();
        assert_eq!(info.device_id, 85);
        assert_eq!(info.firmware(), "6.9.3.3");
        assert_eq!(info.selected_profile, 2);

        // collect_packets skips coincidental [0xA5, CMD_READ_CONFIG_ACK, 255]
        // in the joystick prefix and accepts the real packet at offset 15.
        let blob = include_bytes!("../../tests/fixtures/flydigi/slot0.bin");
        let mut replies: Vec<Vec<u8>> = blob
            .as_chunks::<PACKET_DATA>()
            .0
            .iter()
            .enumerate()
            .map(|(index, bytes)| {
                let mut buf = vec![0u8; 15];
                buf[2] = 0xA5;
                buf[3] = CMD_READ_CONFIG_ACK;
                buf[4] = 255; // bogus prefix index
                let mut args = vec![index as u8];
                args.extend_from_slice(bytes);
                buf.extend_from_slice(&frame(CMD_READ_CONFIG_ACK, &args));
                buf
            })
            .collect();
        // Also prepend a report that contains ONLY prefix noise (no valid packet).
        let mut noise_only = vec![0u8; 32];
        noise_only[4] = 0xA5;
        noise_only[5] = CMD_READ_CONFIG_ACK;
        noise_only[6] = 255;
        replies.insert(0, noise_only);
        let mut replies = replies.into_iter();
        let assembled = collect_packets(
            CMD_READ_CONFIG_ACK,
            PROFILE_PACKETS,
            PROFILE_BYTES,
            "fixture",
            |_| Ok(replies.next()),
        )
        .expect("prefix noise must not corrupt or abort packet reads");
        assert_eq!(assembled, blob);
    }

    #[test]
    fn wait_for_ack_matches_exact_flash_subcommand_and_bounds_remaining_timeout() {
        // A stale CMD_FLASH subcommand 5 (slot switch) must not satisfy
        // commit_flash's ExactSubcommand(3) wait.
        let stale_switch = frame(CMD_FLASH, &[5, 0]).to_vec();
        let commit_ok = frame(CMD_FLASH, &[3, 1]).to_vec();
        let mut replies = vec![stale_switch, commit_ok].into_iter();
        let mut observed_timeouts = Vec::new();
        let reply = wait_for_ack_from(
            &[CMD_FLASH],
            AckMatch::ExactSubcommand(3),
            Duration::from_millis(120),
            |timeout| {
                observed_timeouts.push(timeout);
                std::thread::sleep(Duration::from_millis(15));
                Ok(replies.next())
            },
        )
        .unwrap()
        .expect("must keep waiting past stale subcommand 5");
        assert_eq!(reply[2], 3);
        assert_eq!(reply[3], 1);
        assert_eq!(observed_timeouts.len(), 2);
        assert!(
            observed_timeouts[1] < observed_timeouts[0],
            "second wait must use remaining time: {observed_timeouts:?}"
        );
        assert!(observed_timeouts[0] <= Duration::from_millis(120));
    }

    #[test]
    fn write_length_check_rejects_short_writes_and_frame_preserves_checksum() {
        assert!(check_write_len(PACKET_BYTES).is_ok());
        let err = check_write_len(PACKET_BYTES - 1).unwrap_err();
        assert!(err.to_string().contains("short USB write"), "{err}");

        let args = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0xA0, 12];
        let packet = frame(CMD_WRITE_DATA, &args);
        assert_eq!(&packet[2..14], &args);
        assert!(has_valid_checksum(&packet));
    }
}
