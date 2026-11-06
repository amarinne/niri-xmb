//! Transport for the FlyDigi Vader 4 legacy configuration protocol.
//!
//! The controller exposes one vendor-specific interface. In XInput mode the
//! kernel's `xpad` driver owns it; opening the device briefly detaches that
//! driver, sends the request, and reattaches it when the transport is dropped.

use anyhow::{Context, Result, bail};
use nusb::transfer::{Buffer, In, Interrupt, Out, TransferError};
use nusb::{Endpoint, Interface, MaybeFuture};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::config::{PROFILE_BYTES, PROFILE_PACKETS};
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
pub const CMD_WRITE_START_ALT: u8 = 35;
pub const CMD_WRITE_DATA: u8 = 36;
pub const CMD_READ_LED: u8 = 38;
pub const CMD_READ_LED_ACK: u8 = 39;
pub const CMD_WRITE_LED_START: u8 = 42;
pub const CMD_WRITE_LED_DATA: u8 = 41;

const READ_TIMEOUT: Duration = Duration::from_millis(300);
const REPLY_TIMEOUT: Duration = Duration::from_millis(500);
const WRITE_ACK_TIMEOUT: Duration = Duration::from_millis(1000);
const MAX_CONFIG_ATTEMPTS: usize = 3;
const MAX_WRITE_ATTEMPTS: usize = 3;

/// Identity and live status reported by command 16.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub device_id: u8,
    pub mac: [u8; 4],
    pub firmware_major: u8,
    pub firmware_minor: u8,
    pub battery: u8,
    pub cpu_type: u8,
    pub connect_type: u8,
    pub motion: bool,
    pub selected_profile: u8,
}

impl DeviceInfo {
    pub fn firmware(&self) -> String {
        format!("{}.{}", self.firmware_major, self.firmware_minor)
    }

    pub fn mac_string(&self) -> String {
        self.mac
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(":")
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
    fn identify(&mut self) -> Result<DeviceInfo> {
        FlydigiTransport::identify(self)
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
}

impl FlydigiTransport {
    /// Open the first connected FlyDigi Vader 4.
    pub fn open() -> Result<Self> {
        let devices = nusb::list_devices()
            .wait()
            .context("list USB devices (is usbfs available?)")?;
        let mut found = None;
        for info in devices {
            if info.vendor_id() != VENDOR_ID || info.product_id() != PRODUCT_ID {
                continue;
            }
            let product = info.product_string().unwrap_or_default();
            let manufacturer = info.manufacturer_string().unwrap_or_default();
            let vendor_interface = info
                .interfaces()
                .any(|interface| interface.class() == 0xFF && interface.subclass() == 0x5D);
            let looks_like_flydigi = product.to_ascii_lowercase().contains("vader")
                || product.to_ascii_lowercase().contains("flydigi")
                || manufacturer.to_ascii_lowercase().contains("flydigi")
                || vendor_interface;
            if looks_like_flydigi {
                found = Some(info);
                break;
            }
        }
        let info = found.with_context(|| {
            format!(
                "FlyDigi Vader 4 not found ({VENDOR_ID:04x}:{PRODUCT_ID:04x}); \
                 connect it in XInput mode (USB cable or receiver)"
            )
        })?;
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
        Ok(Self {
            _device: device,
            _interface: interface,
            ep_out,
            ep_in,
            read_deadline: None,
        })
    }

    fn write_packet(&mut self, packet: &[u8; PACKET_BYTES]) -> Result<()> {
        let timeout = remaining_timeout(self.read_deadline, REPLY_TIMEOUT)?;
        self.ep_out
            .transfer_blocking(packet.to_vec().into(), timeout)
            .into_result()
            .map(|_| ())
            .map_err(|error| anyhow::anyhow!("USB write failed: {error}"))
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

    /// Read command 16 and return the controller identity.
    pub fn identify(&mut self) -> Result<DeviceInfo> {
        self.drain_replies();
        self.write_packet(&frame(CMD_IDENTIFY, &[]))?;
        let deadline = Instant::now() + Duration::from_millis(800);
        while Instant::now() < deadline {
            let Some(data) = self.read_reply(REPLY_TIMEOUT)? else {
                continue;
            };
            let Some(reply) = find_reply(&data, CMD_IDENTIFY) else {
                continue;
            };
            if reply.len() < 14 {
                continue;
            }
            return Ok(DeviceInfo {
                device_id: reply[2],
                mac: [reply[3], reply[4], reply[5], reply[6]],
                firmware_minor: reply[7],
                firmware_major: reply[8],
                battery: reply[9],
                cpu_type: reply[10],
                connect_type: reply[11],
                motion: reply[12] != 0,
                selected_profile: reply[13],
            });
        }
        bail!("the controller did not answer the identify request")
    }

    /// Read one profile slot (0..=3) as a raw 840-byte blob.
    pub fn read_config(&mut self, slot: u8) -> Result<Vec<u8>> {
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
        // Start frame: [A5, 37, packetCount, 0xA0, slot]. The controller
        // acknowledges it as chunk 0, then each data packet as chunk 1..=84.
        let start = frame(CMD_WRITE_START, &[packets.len() as u8, 0xA0, slot]);
        if !self.send_with_ack(&start, &[CMD_WRITE_START, CMD_WRITE_START_ALT], 0)? {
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
        self.settle();
        Ok(())
    }

    /// Read the advanced LED configuration for one profile slot.
    pub fn read_led_config(&mut self, slot: u8) -> Result<Vec<u8>> {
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
        self.drain_replies();
        // LED start frame: [A5, 42, slot, packetCount].
        let start = frame(CMD_WRITE_LED_START, &[slot, packets.len() as u8]);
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
        self.settle();
        Ok(())
    }

    fn send_with_ack(
        &mut self,
        packet: &[u8; PACKET_BYTES],
        commands: &[u8],
        min_index: u8,
    ) -> Result<bool> {
        for _ in 0..MAX_WRITE_ATTEMPTS {
            self.write_packet(packet)?;
            if self.wait_for_ack(commands, min_index)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn wait_for_ack(&mut self, commands: &[u8], min_index: u8) -> Result<Option<Vec<u8>>> {
        let deadline = Instant::now() + WRITE_ACK_TIMEOUT;
        while Instant::now() < deadline {
            let Some(data) = self.read_reply(WRITE_ACK_TIMEOUT)? else {
                break;
            };
            for command in commands {
                let Some(reply) = find_reply(&data, *command) else {
                    continue;
                };
                let index = reply.get(2).copied().unwrap_or(0);
                if index >= min_index {
                    return Ok(Some(reply.to_vec()));
                }
            }
        }
        Ok(None)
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
    while Instant::now() < deadline {
        let Some(data) = read_reply(READ_TIMEOUT)? else {
            if last_packet.elapsed() >= READ_TIMEOUT {
                break;
            }
            continue;
        };
        let Some(reply) = find_reply(&data, command) else {
            continue;
        };
        if reply.len() < 13 {
            continue;
        }
        let index = reply[2];
        if usize::from(index) >= packet_count {
            bail!("{description} returned invalid packet index {index}");
        }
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
    let mut packet = [0u8; PACKET_BYTES];
    packet[0] = 0xA5;
    packet[1] = command;
    let count = args.len().min(PACKET_BYTES - 2);
    packet[2..2 + count].copy_from_slice(&args[..count]);
    packet[PACKET_BYTES - 1] = packet[..PACKET_BYTES - 1]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
    packet
}

/// Locate a reply payload and return everything from the `0xA5` marker on.
fn find_reply(data: &[u8], command: u8) -> Option<&[u8]> {
    data.windows(2)
        .position(|pair| pair[0] == 0xA5 && pair[1] == command)
        .map(|index| &data[index..])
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
    fn startup_frame_layout_matches_reference() {
        let packet = frame(CMD_WRITE_START, &[84, 0xA0, 2]);
        assert_eq!(&packet[..5], &[0xA5, 37, 84, 0xA0, 2]);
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
}
