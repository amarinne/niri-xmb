//! `niri-xmb controller` command family.

use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::config::{
    ControllerConfig, KeyTarget, Macro, PROFILE_BYTES, PROFILE_REVISION_OFFSET, PROFILE_SLOTS,
};
use super::led::{LED_BYTES, LedConfigV2, Rgb};
use super::protocol::{ConfigReader, FlydigiTransport, RestoreReport};

/// Hardware state after a failed profile or lighting write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteUncertainty {
    /// Post-failure readback confirmed the slot still holds the original bytes.
    Unchanged,
    /// Rollback wrote the original bytes and readback verified them.
    Restored,
    /// The write started and neither unchanged state nor rollback could be verified.
    Unknown,
}

/// Error returned when a hardware write fails after transfer begins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareWriteError {
    pub message: String,
    pub uncertainty: WriteUncertainty,
    pub backup: Option<PathBuf>,
}

impl fmt::Display for HardwareWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HardwareWriteError {}

static NEXT_BACKUP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Subcommand)]
pub enum ControllerCommand {
    /// Show the connected controller's identity.
    Status,
    /// List the four profile slots.
    List,
    /// Print one profile as JSON.
    Get {
        #[arg(value_parser = clap::value_parser!(u8).range(0..4))]
        slot: u8,
    },
    /// Export one profile, or all four, as JSON.
    Export {
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..4))]
        slot: Option<u8>,
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Import a JSON profile, a JSON array of profiles, or a raw .bin blob.
    Import {
        file: PathBuf,
        /// Slot for a single profile. Arrays start at this slot.
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..4))]
        slot: Option<u8>,
        /// Parse and validate without writing.
        #[arg(long)]
        dry_run: bool,
        /// Do not save the current slot before overwriting it.
        #[arg(long)]
        no_backup: bool,
    },
    /// Change one physical key mapping.
    SetKey {
        #[arg(value_parser = clap::value_parser!(u8).range(0..4))]
        slot: u8,
        /// Physical key name, for example M1, C, Z, LB.
        key: String,
        /// Target name, for example A, THUMBL, IDENTITY, KEYBOARD_MOUSE.
        map: String,
        /// Burst rate; zero disables burst.
        #[arg(long, default_value_t = 0)]
        turbo: u8,
        #[arg(long, default_value_t = 1)]
        turbo_type: u8,
    },
    /// Rename a profile.
    SetName {
        #[arg(value_parser = clap::value_parser!(u8).range(0..4))]
        slot: u8,
        name: String,
    },
    /// Replace the profile's macro list from a JSON file.
    SetMacros {
        #[arg(value_parser = clap::value_parser!(u8).range(0..4))]
        slot: u8,
        /// JSON array of macros; use "-" to read standard input.
        file: PathBuf,
    },
    /// Change the profile's basic lighting block.
    SetLed {
        #[arg(value_parser = clap::value_parser!(u8).range(0..4))]
        slot: u8,
        #[arg(long)]
        mode: Option<u8>,
        #[arg(long)]
        period: Option<u8>,
        #[arg(long)]
        light: Option<u8>,
        /// Primary color as RRGGBB.
        #[arg(long)]
        rgb0: Option<String>,
        /// Secondary color as RRGGBB.
        #[arg(long)]
        rgb1: Option<String>,
    },
    /// Change a stick response curve.
    SetStick {
        #[arg(value_parser = clap::value_parser!(u8).range(0..4))]
        slot: u8,
        #[arg(value_parser = ["left", "right"])]
        side: String,
        #[arg(long)]
        curve_type: Option<u8>,
        #[arg(long)]
        zero: Option<u8>,
        #[arg(long)]
        p0x: Option<u8>,
        #[arg(long)]
        p0y: Option<u8>,
        #[arg(long)]
        p1x: Option<u8>,
        #[arg(long)]
        p1y: Option<u8>,
        #[arg(long)]
        end: Option<u8>,
        /// Nine comma-separated points.
        #[arg(long)]
        points: Option<String>,
        #[arg(long)]
        round_type: Option<u8>,
        #[arg(long)]
        edge: Option<u8>,
    },
    /// Change a trigger response curve.
    SetTrigger {
        #[arg(value_parser = clap::value_parser!(u8).range(0..4))]
        slot: u8,
        #[arg(value_parser = ["left", "right"])]
        side: String,
        #[arg(long)]
        curve_type: Option<u8>,
        #[arg(long)]
        zero: Option<u8>,
        #[arg(long)]
        p0x: Option<u8>,
        #[arg(long)]
        p0y: Option<u8>,
        #[arg(long)]
        p1x: Option<u8>,
        #[arg(long)]
        p1y: Option<u8>,
        #[arg(long)]
        end: Option<u8>,
        /// Five comma-separated extension bytes.
        #[arg(long)]
        points: Option<String>,
    },
    /// Change motion/gyro settings.
    SetMotion {
        #[arg(value_parser = clap::value_parser!(u8).range(0..4))]
        slot: u8,
        #[arg(long)]
        map_type: Option<u8>,
        #[arg(long)]
        open_key: Option<String>,
        #[arg(long)]
        open_method: Option<u8>,
        #[arg(long)]
        zero: Option<u8>,
        #[arg(long)]
        sensitivity: Option<u8>,
        #[arg(long)]
        sensitivity_y: Option<u8>,
        #[arg(long)]
        mode: Option<u8>,
        #[arg(long)]
        ext_key: Option<String>,
        #[arg(long)]
        curve_zero: Option<u8>,
        #[arg(long)]
        p0x: Option<u8>,
        #[arg(long)]
        p0y: Option<u8>,
        #[arg(long)]
        p1x: Option<u8>,
        #[arg(long)]
        p1y: Option<u8>,
        #[arg(long)]
        end: Option<u8>,
    },
    /// Change body vibration settings.
    SetVibration {
        #[arg(value_parser = clap::value_parser!(u8).range(0..4))]
        slot: u8,
        #[arg(long)]
        main_switch: Option<bool>,
        #[arg(long)]
        left_type: Option<u8>,
        #[arg(long)]
        left_min: Option<u8>,
        #[arg(long)]
        left_max: Option<u8>,
        #[arg(long)]
        left_scale: Option<u8>,
        #[arg(long)]
        right_type: Option<u8>,
        #[arg(long)]
        right_min: Option<u8>,
        #[arg(long)]
        right_max: Option<u8>,
        #[arg(long)]
        right_scale: Option<u8>,
    },
    /// Read the advanced LED configuration.
    LedGet {
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..4), default_value_t = 0)]
        slot: u8,
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Change the advanced LED configuration.
    LedSet {
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..4), default_value_t = 0)]
        slot: u8,
        /// Replace the whole config from a JSON or raw .bin file.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Set every RGB unit to RRGGBB.
        #[arg(long)]
        color: Option<String>,
        #[arg(long)]
        mode: Option<u8>,
        /// Brightness / light scale.
        #[arg(long)]
        brightness: Option<u8>,
        #[arg(long)]
        loop_start: Option<u8>,
        #[arg(long)]
        loop_end: Option<u8>,
        #[arg(long)]
        loop_time: Option<u8>,
    },
    /// Read a raw profile blob as hex.
    Raw {
        #[arg(value_parser = clap::value_parser!(u8).range(0..4))]
        slot: u8,
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Save all four profiles as raw blobs.
    Backup { directory: PathBuf },
    /// Restore raw profiles and lighting written by `backup`.
    Restore {
        directory: PathBuf,
        /// Restore only this slot.
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..4))]
        slot: Option<u8>,
    },
}

#[derive(Debug, Args)]
pub struct ControllerArgs {
    #[command(subcommand)]
    pub command: ControllerCommand,
}

/// Fields shared by the stick, trigger, and motion curve editors.
struct CurveArgs {
    type_: Option<u8>,
    zero: Option<u8>,
    p0x: Option<u8>,
    p0y: Option<u8>,
    p1x: Option<u8>,
    p1y: Option<u8>,
    end: Option<u8>,
}

struct StickArgs {
    curve: CurveArgs,
    points: Option<String>,
    round_type: Option<u8>,
    edge: Option<u8>,
}

struct TriggerArgs {
    curve: CurveArgs,
    points: Option<String>,
}

struct MotionArgs {
    map_type: Option<u8>,
    open_key: Option<String>,
    open_method: Option<u8>,
    zero: Option<u8>,
    sensitivity: Option<u8>,
    sensitivity_y: Option<u8>,
    mode: Option<u8>,
    ext_key: Option<String>,
    curve: CurveArgs,
}

struct VibrationArgs {
    main_switch: Option<bool>,
    left_type: Option<u8>,
    left_min: Option<u8>,
    left_max: Option<u8>,
    left_scale: Option<u8>,
    right_type: Option<u8>,
    right_min: Option<u8>,
    right_max: Option<u8>,
    right_scale: Option<u8>,
}

struct LedSetArgs {
    file: Option<PathBuf>,
    color: Option<String>,
    mode: Option<u8>,
    brightness: Option<u8>,
    loop_start: Option<u8>,
    loop_end: Option<u8>,
    loop_time: Option<u8>,
}

pub fn run(args: ControllerArgs) -> Result<()> {
    match args.command {
        ControllerCommand::Status => status(),
        ControllerCommand::List => list(),
        ControllerCommand::Get { slot } => {
            let config = with_transport(|transport| read_slot(transport, slot))?;
            println!("{}", serde_json::to_string_pretty(&config)?);
            Ok(())
        }
        ControllerCommand::Export { slot, output } => export(slot, output),
        ControllerCommand::Import {
            file,
            slot,
            dry_run,
            no_backup,
        } => import(&file, slot, dry_run, no_backup),
        ControllerCommand::SetKey {
            slot,
            key,
            map,
            turbo,
            turbo_type,
        } => set_key(slot, &key, &map, turbo, turbo_type),
        ControllerCommand::SetName { slot, name } => set_name(slot, &name),
        ControllerCommand::SetMacros { slot, file } => set_macros(slot, &file),
        ControllerCommand::SetLed {
            slot,
            mode,
            period,
            light,
            rgb0,
            rgb1,
        } => set_led(slot, mode, period, light, rgb0, rgb1),
        ControllerCommand::SetStick {
            slot,
            side,
            curve_type,
            zero,
            p0x,
            p0y,
            p1x,
            p1y,
            end,
            points,
            round_type,
            edge,
        } => set_stick(
            slot,
            &side,
            StickArgs {
                curve: CurveArgs {
                    type_: curve_type,
                    zero,
                    p0x,
                    p0y,
                    p1x,
                    p1y,
                    end,
                },
                points,
                round_type,
                edge,
            },
        ),
        ControllerCommand::SetTrigger {
            slot,
            side,
            curve_type,
            zero,
            p0x,
            p0y,
            p1x,
            p1y,
            end,
            points,
        } => set_trigger(
            slot,
            &side,
            TriggerArgs {
                curve: CurveArgs {
                    type_: curve_type,
                    zero,
                    p0x,
                    p0y,
                    p1x,
                    p1y,
                    end,
                },
                points,
            },
        ),
        ControllerCommand::SetMotion {
            slot,
            map_type,
            open_key,
            open_method,
            zero,
            sensitivity,
            sensitivity_y,
            mode,
            ext_key,
            curve_zero,
            p0x,
            p0y,
            p1x,
            p1y,
            end,
        } => set_motion(
            slot,
            MotionArgs {
                map_type,
                open_key,
                open_method,
                zero,
                sensitivity,
                sensitivity_y,
                mode,
                ext_key,
                curve: CurveArgs {
                    type_: curve_zero,
                    zero: None,
                    p0x,
                    p0y,
                    p1x,
                    p1y,
                    end,
                },
            },
        ),
        ControllerCommand::SetVibration {
            slot,
            main_switch,
            left_type,
            left_min,
            left_max,
            left_scale,
            right_type,
            right_min,
            right_max,
            right_scale,
        } => set_vibration(
            slot,
            VibrationArgs {
                main_switch,
                left_type,
                left_min,
                left_max,
                left_scale,
                right_type,
                right_min,
                right_max,
                right_scale,
            },
        ),
        ControllerCommand::LedGet { slot, output } => led_get(slot, output),
        ControllerCommand::LedSet {
            slot,
            file,
            color,
            mode,
            brightness,
            loop_start,
            loop_end,
            loop_time,
        } => led_set(
            slot,
            LedSetArgs {
                file,
                color,
                mode,
                brightness,
                loop_start,
                loop_end,
                loop_time,
            },
        ),
        ControllerCommand::Raw { slot, output } => raw(slot, output),
        ControllerCommand::Backup { directory } => backup(&directory, None),
        ControllerCommand::Restore { directory, slot } => restore(&directory, slot),
    }
}

fn combine_restore_result<T>(result: Result<T>, restore: RestoreReport) -> Result<T> {
    if restore.restored() {
        return result;
    }
    match result {
        Ok(_) => bail!("{}", restore.message()),
        Err(error) => bail!("{error:#}; {}", restore.message()),
    }
}

fn finish_transport<T>(transport: FlydigiTransport, result: Result<T>) -> Result<T> {
    let restore = transport.release();
    combine_restore_result(result, restore)
}

fn with_transport<T>(operation: impl FnOnce(&mut FlydigiTransport) -> Result<T>) -> Result<T> {
    let mut transport = FlydigiTransport::open()?;
    let result = operation(&mut transport);
    finish_transport(transport, result)
}

fn status() -> Result<()> {
    let (transport, info) = FlydigiTransport::open_and_identify()?;
    let device = transport.info().clone();
    println!("device id: {}", info.device_id);
    println!("uid: {}", info.uid_string());
    println!("firmware: {}", info.firmware());
    println!("battery: {}", info.battery().describe());
    println!("cpu: {}", info.cpu_type);
    println!("connect: {}", info.connect().label());
    println!("motion: {}", info.motion);
    println!("selected profile: {}", info.selected_profile);
    println!("usb: {}", device.describe());
    let restore = transport.release();
    println!("input: {}", restore.message());
    if !restore.restored() {
        bail!("{}", restore.message());
    }
    Ok(())
}

fn list() -> Result<()> {
    with_transport(|transport| {
        println!(
            "{:<4} {:<20} {:<8} {:<6} {:<6}",
            "slot", "name", "version", "mapped", "turbo"
        );
        for slot in 0..PROFILE_SLOTS {
            // Listing is read-only; a single read is enough to show the names.
            let blob = transport.read_config(slot as u8)?;
            let config = ControllerConfig::parse(&blob)
                .with_context(|| format!("parse profile slot {slot} ({} bytes)", blob.len()))?;
            let mapped = config
                .keys
                .iter()
                .filter(|key| key.target != KeyTarget::Identity)
                .count();
            let turbo = config.keys.iter().filter(|key| key.turbo > 0).count();
            println!(
                "{:<4} {:<20} {:<8} {:<6} {:<6}",
                slot,
                truncate(config.display_name(), 20),
                format!("{}.{}", config.version[1], config.version[0]),
                mapped,
                turbo
            );
        }
        Ok(())
    })
}

/// Serialize a profile the same way `controller export` writes it.
///
/// The profile is encoded once first so an invalid profile cannot produce a
/// file the importer would later reject.
pub fn encode_profile_json(config: &ControllerConfig) -> Result<String> {
    config.to_bytes()?;
    Ok(serde_json::to_string_pretty(config)?)
}

/// Decode a profile file: JSON (one profile or an array) or a raw 840-byte
/// blob. Shared by `controller import` and the studio's Import Slot action so
/// both accept exactly the same bytes.
pub fn decode_profile_file(bytes: &[u8], source: &str) -> Result<Vec<ControllerConfig>> {
    let looks_json = matches!(
        bytes.iter().find(|byte| !byte.is_ascii_whitespace()),
        Some(b'{' | b'[')
    );
    if looks_json {
        match serde_json::from_slice::<serde_json::Value>(bytes)
            .with_context(|| format!("parse {source} as JSON"))?
        {
            serde_json::Value::Array(values) => values
                .into_iter()
                .map(|value| serde_json::from_value(value).context("parse profile entry"))
                .collect(),
            value => Ok(vec![
                serde_json::from_value(value).context("parse profile")?,
            ]),
        }
    } else {
        if bytes.len() != PROFILE_BYTES {
            bail!(
                "{source} is {} bytes, expected a {PROFILE_BYTES}-byte raw profile or JSON",
                bytes.len()
            );
        }
        Ok(vec![ControllerConfig::parse(bytes)?])
    }
}

fn export(slot: Option<u8>, output: Option<PathBuf>) -> Result<()> {
    let json = with_transport(|transport| match slot {
        Some(slot) => encode_profile_json(&read_slot(transport, slot)?),
        None => {
            let mut profiles = Vec::with_capacity(PROFILE_SLOTS);
            for slot in 0..PROFILE_SLOTS {
                profiles.push(read_slot(transport, slot as u8)?);
            }
            Ok(serde_json::to_string_pretty(&profiles)?)
        }
    })?;
    write_text(output.as_deref(), &json)?;
    Ok(())
}

fn import(file: &Path, slot: Option<u8>, dry_run: bool, no_backup: bool) -> Result<()> {
    let bytes = std::fs::read(file).with_context(|| format!("read {}", file.display()))?;
    let mut profiles = decode_profile_file(&bytes, &file.display().to_string())?;

    if profiles.is_empty() {
        bail!("{} contains no profiles", file.display());
    }
    let start = slot.unwrap_or(0) as usize;
    if start + profiles.len() > PROFILE_SLOTS {
        bail!(
            "{} profiles starting at slot {start} would exceed {} slots",
            profiles.len(),
            PROFILE_SLOTS
        );
    }
    if dry_run {
        for (index, config) in profiles.iter().enumerate() {
            let slot = start + index;
            println!(
                "would write slot {slot}: {} ({}.{}, {} bytes)",
                config.display_name(),
                config.version[1],
                config.version[0],
                config.to_bytes()?.len()
            );
        }
        return Ok(());
    }
    for config in &profiles {
        config.to_bytes()?;
    }

    with_transport(|transport| {
        for (index, config) in profiles.drain(..).enumerate() {
            write_slot(transport, start + index, &config, !no_backup, None)?;
        }
        Ok(())
    })
}

fn set_key(slot: u8, key: &str, map: &str, turbo: u8, turbo_type: u8) -> Result<()> {
    let target = KeyTarget::parse(map)?;
    with_transport(|transport| {
        let mut config = read_slot(transport, slot)?;
        config.set_key(key, target, turbo)?;
        let index = super::config::KEY_NAMES
            .iter()
            .position(|name| name.eq_ignore_ascii_case(key.trim()))
            .expect("set_key validated the key");
        config.keys[index].turbo_type = turbo_type;
        write_slot(transport, slot as usize, &config, true, Some(config.raw()))?;
        println!("slot {slot}: {key} -> {target} (turbo {turbo}, type {turbo_type})");
        Ok(())
    })
}

fn set_name(slot: u8, name: &str) -> Result<()> {
    with_transport(|transport| {
        let mut config = read_slot(transport, slot)?;
        config.name = name.to_string();
        // Validate encoding before touching the device.
        config.to_bytes()?;
        write_slot(transport, slot as usize, &config, true, Some(config.raw()))?;
        println!("slot {slot}: renamed to {name}");
        Ok(())
    })
}

fn set_macros(slot: u8, file: &Path) -> Result<()> {
    let bytes = if file == Path::new("-") {
        let mut buffer = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut buffer)?;
        buffer
    } else {
        std::fs::read(file).with_context(|| format!("read {}", file.display()))?
    };
    let macros: Vec<Macro> = serde_json::from_slice(&bytes)
        .with_context(|| format!("parse {} as a JSON macro array", file.display()))?;
    if macros.len() > 5 {
        bail!("a profile can hold at most 5 macros, got {}", macros.len());
    }
    with_transport(|transport| {
        let mut config = read_slot(transport, slot)?;
        let previous_macros = config.macros.clone();
        config.macros = macros;
        config.sync_macro_targets_from(&previous_macros, None);
        // Validate the whole record area before touching the device.
        config.to_bytes()?;
        write_slot(transport, slot as usize, &config, true, Some(config.raw()))?;
        println!("slot {slot}: {} macro(s) saved", config.macros.len());
        Ok(())
    })
}

fn set_led(
    slot: u8,
    mode: Option<u8>,
    period: Option<u8>,
    light: Option<u8>,
    rgb0: Option<String>,
    rgb1: Option<String>,
) -> Result<()> {
    let rgb0 = rgb0.as_deref().map(parse_rgb).transpose()?;
    let rgb1 = rgb1.as_deref().map(parse_rgb).transpose()?;
    with_transport(|transport| {
        let mut config = read_slot(transport, slot)?;
        if let Some(mode) = mode {
            config.led.mode = mode;
        }
        if let Some(period) = period {
            config.led.period = period;
        }
        if let Some(light) = light {
            config.led.light = light;
        }
        if let Some(rgb) = rgb0 {
            config.led.rgb0 = rgb;
        }
        if let Some(rgb) = rgb1 {
            config.led.rgb1 = rgb;
        }
        write_slot(transport, slot as usize, &config, true, Some(config.raw()))?;
        println!(
            "slot {slot}: led mode {} period {} light {} rgb0 {} rgb1 {}",
            config.led.mode,
            config.led.period,
            config.led.light,
            hex_rgb(config.led.rgb0),
            hex_rgb(config.led.rgb1)
        );
        Ok(())
    })
}

fn set_stick(slot: u8, side: &str, args: StickArgs) -> Result<()> {
    let StickArgs {
        curve,
        points,
        round_type,
        edge,
    } = args;
    let points = points.as_deref().map(parse_points::<9>).transpose()?;
    with_transport(|transport| {
        let mut config = read_slot(transport, slot)?;
        let stick = if side == "left" {
            &mut config.sticks.left
        } else {
            &mut config.sticks.right
        };
        apply_curve(&mut stick.curve, curve);
        if let Some(points) = points {
            stick.points = points;
        }
        if let Some(round_type) = round_type {
            stick.round_type = round_type;
        }
        if let Some(edge) = edge {
            stick.edge = edge;
        }
        write_slot(transport, slot as usize, &config, true, Some(config.raw()))?;
        println!("slot {slot}: {side} stick updated");
        Ok(())
    })
}

fn set_trigger(slot: u8, side: &str, args: TriggerArgs) -> Result<()> {
    let TriggerArgs { curve, points } = args;
    let points = points.as_deref().map(parse_points::<5>).transpose()?;
    with_transport(|transport| {
        let mut config = read_slot(transport, slot)?;
        let trigger = if side == "left" {
            &mut config.triggers.left
        } else {
            &mut config.triggers.right
        };
        apply_curve(&mut trigger.curve.curve, curve);
        if let Some(points) = points {
            trigger.curve.points = points;
        }
        write_slot(transport, slot as usize, &config, true, Some(config.raw()))?;
        println!("slot {slot}: {side} trigger updated");
        Ok(())
    })
}

fn set_motion(slot: u8, args: MotionArgs) -> Result<()> {
    let MotionArgs {
        map_type,
        open_key,
        open_method,
        zero,
        sensitivity,
        sensitivity_y,
        mode,
        ext_key,
        curve,
    } = args;
    let open_key_id = open_key
        .as_deref()
        .map(KeyTarget::parse)
        .transpose()?
        .map(|target| target.id());
    let ext_key_id = ext_key
        .as_deref()
        .map(KeyTarget::parse)
        .transpose()?
        .map(|target| target.id());
    with_transport(|transport| {
        let mut config = read_slot(transport, slot)?;
        let motion = &mut config.motion;
        if let Some(map_type) = map_type {
            motion.map_type = map_type;
        }
        if let Some(open_key_id) = open_key_id {
            motion.open_key_id = open_key_id;
        }
        if let Some(open_method) = open_method {
            motion.open_method = open_method;
        }
        if let Some(zero) = zero {
            motion.zero = zero;
        }
        if let Some(sensitivity) = sensitivity {
            motion.sensitivity = sensitivity;
        }
        if let Some(sensitivity_y) = sensitivity_y {
            motion.sensitivity_y = sensitivity_y;
        }
        if let Some(mode) = mode {
            motion.mode = mode;
        }
        if let Some(ext_key_id) = ext_key_id {
            motion.ext_key_id = ext_key_id;
        }
        if let Some(curve_zero) = curve.type_ {
            motion.curve.zero = curve_zero;
        }
        if let Some(p0x) = curve.p0x {
            motion.curve.p0x = p0x;
        }
        if let Some(p0y) = curve.p0y {
            motion.curve.p0y = p0y;
        }
        if let Some(p1x) = curve.p1x {
            motion.curve.p1x = p1x;
        }
        if let Some(p1y) = curve.p1y {
            motion.curve.p1y = p1y;
        }
        if let Some(end) = curve.end {
            motion.curve.end = end;
        }
        write_slot(transport, slot as usize, &config, true, Some(config.raw()))?;
        println!("slot {slot}: motion settings updated");
        Ok(())
    })
}

fn set_vibration(slot: u8, args: VibrationArgs) -> Result<()> {
    let VibrationArgs {
        main_switch,
        left_type,
        left_min,
        left_max,
        left_scale,
        right_type,
        right_min,
        right_max,
        right_scale,
    } = args;
    with_transport(|transport| {
        let mut config = read_slot(transport, slot)?;
        let vibration = &mut config.vibration;
        if let Some(main_switch) = main_switch {
            vibration.main_switch = main_switch;
        }
        if let Some(value) = left_type {
            vibration.left.type_ = value;
        }
        if let Some(value) = left_min {
            vibration.left.min = value;
        }
        if let Some(value) = left_max {
            vibration.left.max = value;
        }
        if let Some(value) = left_scale {
            vibration.left.scale = value;
        }
        if let Some(value) = right_type {
            vibration.right.type_ = value;
        }
        if let Some(value) = right_min {
            vibration.right.min = value;
        }
        if let Some(value) = right_max {
            vibration.right.max = value;
        }
        if let Some(value) = right_scale {
            vibration.right.scale = value;
        }
        write_slot(transport, slot as usize, &config, true, Some(config.raw()))?;
        println!("slot {slot}: vibration settings updated");
        Ok(())
    })
}

fn led_get(slot: u8, output: Option<PathBuf>) -> Result<()> {
    let (blob, config) = with_transport(|transport| {
        let blob = read_led_stable(transport, slot)?;
        let config = LedConfigV2::parse(&blob)?;
        Ok((blob, config))
    })?;
    if let Some(path) = output {
        if path.extension().is_some_and(|extension| extension == "bin") {
            std::fs::write(&path, &blob).with_context(|| format!("write {}", path.display()))?;
        } else {
            let json = serde_json::to_string_pretty(&config)?;
            std::fs::write(&path, json).with_context(|| format!("write {}", path.display()))?;
        }
        println!("LED config -> {}", path.display());
    } else {
        println!("{}", serde_json::to_string_pretty(&config)?);
    }
    Ok(())
}

fn led_set(slot: u8, args: LedSetArgs) -> Result<()> {
    let LedSetArgs {
        file,
        color,
        mode,
        brightness,
        loop_start,
        loop_end,
        loop_time,
    } = args;
    let color = color.as_deref().map(parse_rgb).transpose()?;
    let file_config = match file {
        Some(path) => {
            let bytes = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
            let looks_json = matches!(
                bytes.iter().find(|byte| !byte.is_ascii_whitespace()),
                Some(b'{')
            );
            Some(if looks_json {
                serde_json::from_slice::<LedConfigV2>(&bytes)
                    .with_context(|| format!("parse {} as LED JSON", path.display()))?
            } else {
                LedConfigV2::parse(&bytes)
                    .with_context(|| format!("parse {} as a raw LED blob", path.display()))?
            })
        }
        None => None,
    };
    with_transport(|transport| {
        let original = read_led_stable(transport, slot)?;
        let mut config = match file_config {
            Some(config) => config,
            None => LedConfigV2::parse(&original)?,
        };
        if let Some([r, g, b]) = color {
            config.set_all(Rgb::new(r, g, b));
        }
        if let Some(mode) = mode {
            config.led_mode = mode;
        }
        if let Some(brightness) = brightness {
            config.light_scale = brightness;
        }
        if let Some(loop_start) = loop_start {
            config.loop_start = loop_start;
        }
        if let Some(loop_end) = loop_end {
            config.loop_end = loop_end;
        }
        if let Some(loop_time) = loop_time {
            config.loop_time = loop_time;
        }
        match write_led(transport, slot, &config, Some(&original))? {
            Some(backup) => println!(
                "LED config written and verified: mode {} brightness {} (backup {})",
                config.led_mode,
                config.light_scale,
                backup.display()
            ),
            None => println!(
                "LED config unchanged: mode {} brightness {}",
                config.led_mode, config.light_scale
            ),
        }
        Ok(())
    })
}

fn prepare_led_write(config: &LedConfigV2, original: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut config = config.clone();
    config.rebase_raw(&LedConfigV2::parse(original)?);
    let blob = config.to_bytes()?;
    if blob.len() != LED_BYTES {
        bail!(
            "serialized LED config is {} bytes, expected {LED_BYTES}",
            blob.len()
        );
    }
    if blob == original {
        return Ok(None);
    }
    Ok(Some(blob))
}

/// Write and verify the advanced LED configuration, restoring the previous
/// blob if the controller reports different bytes. Returns the backup path
/// when a write was made, or `None` when the serialized bytes already matched.
pub fn write_led(
    transport: &mut FlydigiTransport,
    slot: u8,
    config: &LedConfigV2,
    original: Option<&[u8]>,
) -> Result<Option<PathBuf>> {
    // Read the stored lighting now; a cached editor baseline may be stale and
    // must not be used to overwrite fields the editor never showed.
    let fresh = read_led_stable(transport, slot)?;
    if let Some(cached) = original.filter(|blob| blob.len() == LED_BYTES)
        && cached != fresh.as_slice()
    {
        bail!(
            "lighting slot {slot} changed on the controller since it was read; \
             re-read the slot before saving (no write was made)"
        );
    }
    let original = fresh;
    let Some(blob) = prepare_led_write(config, &original)? else {
        return Ok(None);
    };
    let backup = led_backup_path(slot);
    if let Some(parent) = backup.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create backup directory {}", parent.display()))?;
    }
    std::fs::write(&backup, &original)
        .with_context(|| format!("write backup {}", backup.display()))?;

    let mut io = LedIo { transport, slot };
    write_and_verify_blob(
        &mut io,
        &format!("LED slot {slot}"),
        &blob,
        &original,
        Some(backup.clone()),
        |expected, actual| expected == actual,
    )?;
    Ok(Some(backup))
}

fn raw(slot: u8, output: Option<PathBuf>) -> Result<()> {
    let blob = with_transport(|transport| read_stable(transport, slot))?;
    if let Some(path) = output {
        std::fs::write(&path, &blob).with_context(|| format!("write {}", path.display()))?;
        println!("slot {slot}: {} bytes -> {}", blob.len(), path.display());
    } else {
        println!("{}", super::hex_encode(&blob));
    }
    Ok(())
}

fn backup(directory: &Path, only_slot: Option<u8>) -> Result<()> {
    std::fs::create_dir_all(directory)
        .with_context(|| format!("create backup directory {}", directory.display()))?;
    let slots: Vec<u8> = only_slot.map_or_else(|| (0..PROFILE_SLOTS as u8).collect(), |s| vec![s]);
    with_transport(|transport| {
        for slot in &slots {
            let blob = read_stable(transport, *slot)?;
            let path = directory.join(format!("slot{slot}.bin"));
            std::fs::write(&path, &blob).with_context(|| format!("write {}", path.display()))?;
            println!("slot {slot}: {} bytes -> {}", blob.len(), path.display());
        }
        // The advanced LED blob is stored per profile slot.
        for slot in &slots {
            let blob = read_led_stable(transport, *slot)?;
            let path = directory.join(format!("led{slot}.bin"));
            std::fs::write(&path, &blob).with_context(|| format!("write {}", path.display()))?;
            println!(
                "LED slot {slot}: {} bytes -> {}",
                blob.len(),
                path.display()
            );
        }
        Ok(())
    })
}

struct RestorePlan {
    leds: Vec<(u8, LedConfigV2)>,
    profiles: Vec<(u8, Vec<u8>)>,
}

fn preflight_restore(directory: &Path, only_slot: Option<u8>) -> Result<RestorePlan> {
    let slots: Vec<u8> = only_slot.map_or_else(|| (0..PROFILE_SLOTS as u8).collect(), |s| vec![s]);
    let mut leds = Vec::new();
    let mut profiles = Vec::new();
    for slot in &slots {
        if let Some(path) = led_restore_path(directory, *slot) {
            let blob = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
            if blob.len() != LED_BYTES {
                bail!(
                    "{} is {} bytes, expected {LED_BYTES}",
                    path.display(),
                    blob.len()
                );
            }
            let config = LedConfigV2::parse(&blob)?;
            config.to_bytes()?;
            leds.push((*slot, config));
        }
        let path = directory.join(format!("slot{slot}.bin"));
        // The automatic backup made before a lighting write holds only that.
        let lighting_only = only_slot.is_some()
            && !path.exists()
            && led_restore_path(directory, *slot) == Some(led_auto_backup_path(directory, *slot));
        if lighting_only {
            continue;
        }
        let blob = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        if blob.len() != PROFILE_BYTES {
            bail!(
                "{} is {} bytes, expected {PROFILE_BYTES}",
                path.display(),
                blob.len()
            );
        }
        ControllerConfig::parse(&blob)?;
        profiles.push((*slot, blob));
    }
    Ok(RestorePlan { leds, profiles })
}

trait RestoreIo {
    fn write_led_slot(&mut self, slot: u8, config: &LedConfigV2) -> Result<()>;
    fn write_profile_slot(&mut self, slot: u8, blob: Vec<u8>) -> Result<()>;
}

struct TransportRestoreIo<'a> {
    transport: &'a mut FlydigiTransport,
}

impl RestoreIo for TransportRestoreIo<'_> {
    fn write_led_slot(&mut self, slot: u8, config: &LedConfigV2) -> Result<()> {
        write_led(self.transport, slot, config, None)?;
        Ok(())
    }

    fn write_profile_slot(&mut self, slot: u8, mut blob: Vec<u8>) -> Result<()> {
        let original = read_stable(self.transport, slot)?;
        let revision = ControllerConfig::parse(&original)?.random.wrapping_add(1);
        let offset = PROFILE_REVISION_OFFSET;
        blob[offset..offset + 2].copy_from_slice(&revision.to_be_bytes());
        write_profile_blob(self.transport, usize::from(slot), &blob, &original, true)?;
        Ok(())
    }
}

fn format_partial_restore_failure(
    stage: &str,
    error: &anyhow::Error,
    restored_leds: &[u8],
    restored_profiles: &[u8],
) -> anyhow::Error {
    if restored_leds.is_empty() && restored_profiles.is_empty() {
        return anyhow::anyhow!(
            "restore failed at {stage} ({error:#}); no earlier slots were written"
        );
    }
    let mut parts = Vec::new();
    if !restored_leds.is_empty() {
        parts.push(format!("LED slot(s) {restored_leds:?}"));
    }
    if !restored_profiles.is_empty() {
        parts.push(format!("profile slot(s) {restored_profiles:?}"));
    }
    anyhow::anyhow!(
        "partial restore failure at {stage} ({error:#}); already restored: {}",
        parts.join(", ")
    )
}

fn execute_restore(plan: RestorePlan, io: &mut impl RestoreIo) -> Result<()> {
    let mut restored_leds = Vec::new();
    let mut restored_profiles = Vec::new();
    for (slot, config) in plan.leds {
        if let Err(error) = io.write_led_slot(slot, &config) {
            return Err(format_partial_restore_failure(
                &format!("LED slot {slot}"),
                &error,
                &restored_leds,
                &restored_profiles,
            ));
        }
        restored_leds.push(slot);
        println!("LED slot {slot}: restored and verified");
    }
    for (slot, blob) in plan.profiles {
        if let Err(error) = io.write_profile_slot(slot, blob) {
            return Err(format_partial_restore_failure(
                &format!("profile slot {slot}"),
                &error,
                &restored_leds,
                &restored_profiles,
            ));
        }
        restored_profiles.push(slot);
        println!("slot {slot}: restored and verified");
    }
    Ok(())
}

fn restore(directory: &Path, only_slot: Option<u8>) -> Result<()> {
    let plan = preflight_restore(directory, only_slot)?;
    with_transport(|transport| {
        let mut io = TransportRestoreIo { transport };
        execute_restore(plan, &mut io)
    })
}

/// Prefer a per-slot LED backup (`ledN.bin` from `backup`, then `slotN-led.bin`
/// from pre-write auto-backups); older backups stored slot 0 in `led.bin`.
fn led_restore_path(directory: &Path, slot: u8) -> Option<PathBuf> {
    let per_slot = directory.join(format!("led{slot}.bin"));
    if per_slot.is_file() {
        return Some(per_slot);
    }
    let auto_backup = led_auto_backup_path(directory, slot);
    if auto_backup.is_file() {
        return Some(auto_backup);
    }
    if slot == 0 {
        let legacy = directory.join("led.bin");
        if legacy.is_file() {
            return Some(legacy);
        }
    }
    None
}

fn read_slot(transport: &mut FlydigiTransport, slot: u8) -> Result<ControllerConfig> {
    let blob = read_stable(transport, slot)?;
    ControllerConfig::parse(&blob)
        .with_context(|| format!("parse profile slot {slot} ({} bytes)", blob.len()))
}

/// Read a profile twice and require identical bytes. A single read can be
/// unreliable while the controller is still committing the previous write.
pub fn read_stable(transport: &mut impl ConfigReader, slot: u8) -> Result<Vec<u8>> {
    // Retry limits alone multiply into nearly a minute on incomplete streams.
    // Keep read failures bounded without changing write or rollback timeouts.
    transport.set_read_deadline(Some(Instant::now() + Duration::from_secs(8)));
    let result = (|| {
        let mut previous = transport.read_config(slot)?;
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(120));
            let next = transport.read_config(slot)?;
            if next == previous {
                return Ok(previous);
            }
            previous = next;
        }
        bail!("profile slot {slot} did not return a stable read; nothing was written")
    })();
    transport.set_read_deadline(None);
    result
}

/// Read the advanced LED blob twice and require identical bytes.
pub fn read_led_stable(transport: &mut impl ConfigReader, slot: u8) -> Result<Vec<u8>> {
    // Retry limits alone multiply into nearly a minute on incomplete streams.
    // Keep read failures bounded without changing write or rollback timeouts.
    transport.set_read_deadline(Some(Instant::now() + Duration::from_secs(8)));
    let result = (|| {
        let mut previous = transport.read_led_config(slot)?;
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(120));
            let next = transport.read_led_config(slot)?;
            if next == previous {
                return Ok(previous);
            }
            previous = next;
        }
        bail!("LED slot {slot} did not return a stable read; nothing was written")
    })();
    transport.set_read_deadline(None);
    result
}

fn prepare_profile_write(config: &ControllerConfig, original: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut config = config.clone();
    config.rebase_raw(&ControllerConfig::parse(original)?);
    // Vader 4 firmware forces 0x20 (KeyTarget::Macro) onto every macro trigger
    // button at flash commit; match that before serializing so readback passes.
    config.sync_macro_targets();
    let unchanged = config.to_bytes()?;
    if unchanged.len() != PROFILE_BYTES {
        bail!(
            "serialized profile is {} bytes, expected {PROFILE_BYTES}",
            unchanged.len()
        );
    }
    if unchanged == original {
        return Ok(None);
    }
    config.random = config.random.wrapping_add(1);
    let blob = config.to_bytes()?;
    if blob.len() != PROFILE_BYTES {
        bail!(
            "serialized profile is {} bytes, expected {PROFILE_BYTES}",
            blob.len()
        );
    }
    Ok(Some(blob))
}

pub fn write_slot(
    transport: &mut FlydigiTransport,
    slot: usize,
    config: &ControllerConfig,
    backup: bool,
    original: Option<&[u8]>,
) -> Result<Option<PathBuf>> {
    if slot >= PROFILE_SLOTS {
        bail!("profile slot {slot} is out of range");
    }
    // Always read the slot as it is now. A cached editor baseline can be stale
    // after another tool, a reconnect, or a slot switch on the controller, and
    // rebasing against stale bytes would clobber fields the editor never showed.
    let fresh = read_stable(transport, slot as u8)?;
    if let Some(cached) = original.filter(|blob| blob.len() == PROFILE_BYTES)
        && cached != fresh
    {
        bail!(
            "profile slot {slot} changed on the controller since it was read; \
             re-read the slot before saving (no write was made)"
        );
    }
    let original = fresh;
    let Some(blob) = prepare_profile_write(config, &original)? else {
        println!("slot {slot}: unchanged ({})", config.display_name());
        return Ok(None);
    };
    let backup_path = write_profile_blob(transport, slot, &blob, &original, backup)?;
    println!(
        "slot {slot}: written and verified ({})",
        config.display_name()
    );
    Ok(backup_path)
}

trait BlobIo {
    fn settle(&mut self);
    fn read(&mut self) -> Result<Vec<u8>>;
    fn write(&mut self, blob: &[u8]) -> Result<()>;
}

struct ProfileIo<'a> {
    transport: &'a mut FlydigiTransport,
    slot: u8,
}

impl BlobIo for ProfileIo<'_> {
    fn settle(&mut self) {
        self.transport.settle();
    }
    fn read(&mut self) -> Result<Vec<u8>> {
        self.transport.read_config(self.slot)
    }
    fn write(&mut self, blob: &[u8]) -> Result<()> {
        self.transport.write_config(self.slot, blob)
    }
}

struct LedIo<'a> {
    transport: &'a mut FlydigiTransport,
    slot: u8,
}

impl BlobIo for LedIo<'_> {
    fn settle(&mut self) {
        self.transport.settle();
    }
    fn read(&mut self) -> Result<Vec<u8>> {
        self.transport.read_led_config(self.slot)
    }
    fn write(&mut self, blob: &[u8]) -> Result<()> {
        self.transport.write_led_config(self.slot, blob)
    }
}

fn format_byte_diffs(written: &[u8], actual: &[u8]) -> String {
    written
        .iter()
        .zip(actual)
        .enumerate()
        .filter(|(_, (expected, got))| expected != got)
        .take(12)
        .map(|(offset, (expected, got))| format!("{offset}: wrote {expected:02x} read {got:02x}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn attempt_rollback(
    io: &mut impl BlobIo,
    original: &[u8],
    matches: fn(&[u8], &[u8]) -> bool,
) -> (WriteUncertainty, String) {
    io.settle();
    match io.write(original) {
        Ok(()) => {
            let verify = match io.read() {
                Ok(readback) if matches(original, &readback) => Ok(true),
                Ok(_) | Err(_) => {
                    io.settle();
                    io.read().map(|readback| matches(original, &readback))
                }
            };
            match verify {
                Ok(true) => (
                    WriteUncertainty::Restored,
                    "restored and verified the previous state".to_string(),
                ),
                Ok(false) => (
                    WriteUncertainty::Unknown,
                    "re-wrote the previous state, but readback did not verify; device state is unknown"
                        .to_string(),
                ),
                Err(error) => (
                    WriteUncertainty::Unknown,
                    format!(
                        "re-wrote the previous state, but verification read failed ({error:#}); device state is unknown"
                    ),
                ),
            }
        }
        Err(error) => (
            WriteUncertainty::Unknown,
            format!("restoring the previous state failed ({error:#}); device state is unknown"),
        ),
    }
}

fn write_and_verify_blob(
    io: &mut impl BlobIo,
    label: &str,
    blob: &[u8],
    original: &[u8],
    backup: Option<PathBuf>,
    matches: fn(&[u8], &[u8]) -> bool,
) -> Result<()> {
    let backup_note = backup
        .as_ref()
        .map(|path| format!(". Backup: {}", path.display()))
        .unwrap_or_default();

    // Once the transfer starts, treat the hardware slot as uncertain until
    // readback confirms either the new bytes, unchanged original bytes, or a
    // verified rollback.
    if let Err(write_error) = io.write(blob) {
        io.settle();
        let (uncertainty, message) = match io.read() {
            Ok(readback) if readback == original => (
                WriteUncertainty::Unchanged,
                format!(
                    "write {label} failed ({write_error:#}); verified controller slot is unchanged{backup_note}"
                ),
            ),
            Ok(readback) => {
                let (uncertainty, rollback_note) = attempt_rollback(io, original, matches);
                (
                    uncertainty,
                    format!(
                        "write {label} failed ({write_error:#}); readback differed from original ({} bytes); {rollback_note}{backup_note}",
                        readback.len()
                    ),
                )
            }
            Err(read_error) => (
                WriteUncertainty::Unknown,
                format!(
                    "write {label} failed ({write_error:#}); verification read failed ({read_error:#}); device state is unknown{backup_note}"
                ),
            ),
        };
        return Err(anyhow::Error::new(HardwareWriteError {
            message,
            uncertainty,
            backup,
        }));
    }

    // One matching read is strong evidence; retry once after settle on either
    // a mismatch or a readback I/O error before rolling back.
    if matches!(io.read(), Ok(readback) if matches(blob, &readback)) {
        return Ok(());
    }
    io.settle();
    match io.read() {
        Ok(readback) if matches(blob, &readback) => Ok(()),
        Ok(readback) => {
            let diffs = format_byte_diffs(blob, &readback);
            let (uncertainty, rollback_note) = attempt_rollback(io, original, matches);
            Err(anyhow::Error::new(HardwareWriteError {
                message: format!(
                    "{label} did not verify: wrote {} bytes but read back {} bytes that differ [{diffs}]; {rollback_note}{backup_note}",
                    blob.len(),
                    readback.len()
                ),
                uncertainty,
                backup,
            }))
        }
        Err(read_error) => {
            let (uncertainty, rollback_note) = attempt_rollback(io, original, matches);
            Err(anyhow::Error::new(HardwareWriteError {
                message: format!(
                    "{label} readback failed ({read_error:#}); {rollback_note}{backup_note}"
                ),
                uncertainty,
                backup,
            }))
        }
    }
}

/// Share verification and rollback without normalizing raw recovery padding.
fn write_profile_blob(
    transport: &mut FlydigiTransport,
    slot: usize,
    blob: &[u8],
    original: &[u8],
    backup: bool,
) -> Result<Option<PathBuf>> {
    if blob == original {
        return Ok(None);
    }
    let backup_path = if backup {
        let path = profile_backup_path(slot as u8);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create backup directory {}", parent.display()))?;
        }
        std::fs::write(&path, original)
            .with_context(|| format!("write backup {}", path.display()))?;
        eprintln!("backup: {}", path.display());
        Some(path)
    } else {
        None
    };

    let mut io = ProfileIo {
        transport,
        slot: slot as u8,
    };
    write_and_verify_blob(
        &mut io,
        &format!("profile slot {slot}"),
        blob,
        original,
        backup_path.clone(),
        profile_write_matches,
    )?;
    Ok(backup_path)
}

// Hardware can retain the staged revision or replace it with the flash-save
// token. Both have been observed on Vader 4. Every setting byte must match.
fn profile_write_matches(expected: &[u8], actual: &[u8]) -> bool {
    if expected.len() != PROFILE_BYTES || actual.len() != PROFILE_BYTES {
        return false;
    }
    let offset = PROFILE_REVISION_OFFSET;
    let revision = u16::from_be_bytes([expected[offset], expected[offset + 1]]);
    let stored = u16::from_be_bytes([actual[offset], actual[offset + 1]]);
    (stored == revision || stored == revision.wrapping_add(1))
        && expected[..offset] == actual[..offset]
        && expected[offset + 2..] == actual[offset + 2..]
}

fn timestamped_backup_path(file_name: &str) -> PathBuf {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let seq = NEXT_BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
    crate::paths::controller_backups_dir()
        .join(format!("{seconds}-{}-{seq}", std::process::id()))
        .join(file_name)
}

/// Where `write_slot` stores the pre-write copy of one slot.
pub fn profile_backup_path(slot: u8) -> PathBuf {
    timestamped_backup_path(&format!("slot{slot}.bin"))
}

fn led_auto_backup_path(directory: &Path, slot: u8) -> PathBuf {
    directory.join(format!("slot{slot}-led.bin"))
}

fn led_backup_path(slot: u8) -> PathBuf {
    timestamped_backup_path(&format!("slot{slot}-led.bin"))
}

fn apply_curve(curve: &mut super::config::Curve, args: CurveArgs) {
    let CurveArgs {
        type_,
        zero,
        p0x,
        p0y,
        p1x,
        p1y,
        end,
    } = args;
    if let Some(value) = type_ {
        curve.type_ = value;
    }
    if let Some(value) = zero {
        curve.zero = value;
    }
    if let Some(value) = p0x {
        curve.p0x = value;
    }
    if let Some(value) = p0y {
        curve.p0y = value;
    }
    if let Some(value) = p1x {
        curve.p1x = value;
    }
    if let Some(value) = p1y {
        curve.p1y = value;
    }
    if let Some(value) = end {
        curve.end = value;
    }
}

fn parse_rgb(value: &str) -> Result<[u8; 3]> {
    let value = value.trim().trim_start_matches('#');
    if value.len() != 6 || !value.is_ascii() {
        bail!("color {value:?} must be six hexadecimal digits (RRGGBB)");
    }
    let byte = |range: std::ops::Range<usize>| -> Result<u8> {
        u8::from_str_radix(&value[range], 16).with_context(|| format!("invalid color {value:?}"))
    };
    Ok([byte(0..2)?, byte(2..4)?, byte(4..6)?])
}

fn hex_rgb(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

fn parse_points<const N: usize>(value: &str) -> Result<[u8; N]> {
    let values: Vec<u8> = value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(|item| {
            item.parse::<u8>()
                .with_context(|| format!("invalid point {item:?}"))
        })
        .collect::<Result<Vec<_>>>()?;
    if values.len() != N {
        bail!("expected {N} points, got {}", values.len());
    }
    Ok(std::array::from_fn(|index| values[index]))
}

fn write_text(path: Option<&Path>, text: &str) -> Result<()> {
    match path {
        Some(path) => {
            std::fs::write(path, text).with_context(|| format!("write {}", path.display()))?;
            eprintln!("wrote {}", path.display());
        }
        None => println!("{text}"),
    }
    Ok(())
}

fn truncate(value: &str, width: usize) -> String {
    let count = value.chars().count();
    if count <= width {
        return value.to_string();
    }
    let mut out: String = value.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_verification_accepts_only_observed_save_revisions_and_exact_settings() {
        let mut expected = vec![0; PROFILE_BYTES];
        let offset = PROFILE_REVISION_OFFSET;
        expected[offset..offset + 2].copy_from_slice(&0xffffu16.to_be_bytes());
        assert!(profile_write_matches(&expected, &expected));
        let mut actual = expected.clone();
        actual[offset..offset + 2].copy_from_slice(&0u16.to_be_bytes());
        assert!(profile_write_matches(&expected, &actual));
        actual[100] = 1;
        assert!(!profile_write_matches(&expected, &actual));
        actual[100] = 0;
        actual[offset + 1] = 1;
        assert!(!profile_write_matches(&expected, &actual));
        assert!(!profile_write_matches(&expected, &actual[..839]));
    }

    struct BudgetReader {
        fail: bool,
        deadline: Option<Instant>,
        deadlines: Vec<bool>,
    }

    impl ConfigReader for BudgetReader {
        fn set_read_deadline(&mut self, deadline: Option<Instant>) {
            self.deadline = deadline;
            self.deadlines.push(deadline.is_some());
        }
        fn identify(&mut self) -> Result<super::super::protocol::DeviceInfo> {
            unreachable!("read-only fake")
        }
        fn read_config(&mut self, _slot: u8) -> Result<Vec<u8>> {
            assert!(self.deadline.is_some());
            if self.fail {
                bail!("disconnected");
            }
            Ok(vec![0; PROFILE_BYTES])
        }
        fn read_led_config(&mut self, slot: u8) -> Result<Vec<u8>> {
            self.read_config(slot)
        }
    }

    #[test]
    fn stable_read_budget_is_removed_on_success_and_failure() {
        for fail in [false, true] {
            for led in [false, true] {
                let mut reader = BudgetReader {
                    fail,
                    deadline: None,
                    deadlines: Vec::new(),
                };
                let result = if led {
                    read_led_stable(&mut reader, 0)
                } else {
                    read_stable(&mut reader, 0)
                };
                assert_eq!(result.is_err(), fail);
                assert!(
                    reader.deadline.is_none(),
                    "no deadline may leak into a later write or rollback"
                );
                assert_eq!(reader.deadlines, [true, false]);
            }
        }
    }

    fn fixture(name: &str) -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/flydigi")
            .join(name);
        std::fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
    }

    #[test]
    fn profile_json_round_trips_captured_bytes() {
        let raw = fixture("slot0.bin");
        let config = ControllerConfig::parse(&raw).unwrap();
        let json = encode_profile_json(&config).unwrap();
        let decoded = decode_profile_file(json.as_bytes(), "export.json").unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].name, config.name);
        // JSON has no raw bytes, so writing it keeps the target slot's
        // unknown/padding bytes, exactly as `write_slot` rebases them.
        let mut rebased = decoded[0].clone();
        rebased.rebase_raw(&config);
        assert_eq!(
            rebased.to_bytes().unwrap(),
            raw,
            "a JSON export encodes back to the captured profile"
        );
        let array = serde_json::to_vec_pretty(&[&config, &config]).unwrap();
        assert_eq!(
            decode_profile_file(&array, "all.json").unwrap().len(),
            2,
            "an array export decodes every entry"
        );
    }

    #[test]
    fn profile_decode_rejects_short_and_wrong_packet_count_blobs() {
        let short = vec![0_u8; PROFILE_BYTES - 1];
        let error = decode_profile_file(&short, "short.bin").unwrap_err();
        assert!(
            error
                .to_string()
                .contains("expected a 840-byte raw profile"),
            "{error:#}"
        );

        let mut wrong_version = fixture("slot0.bin");
        wrong_version[2] = 83;
        let error = decode_profile_file(&wrong_version, "f3.bin").unwrap_err();
        assert!(
            error.to_string().contains("unexpected packet count"),
            "{error:#}"
        );
    }

    #[test]
    fn parses_rgb_with_and_without_hash() {
        assert_eq!(parse_rgb("00ff80").unwrap(), [0, 255, 128]);
        assert_eq!(parse_rgb("#102030").unwrap(), [16, 32, 48]);
        assert!(parse_rgb("12345").is_err());
        assert!(parse_rgb("zz0000").is_err());
        // Six-byte UTF-8 input must fail cleanly without slicing mid-character.
        assert!(parse_rgb("车手").is_err());
    }

    #[test]
    fn parses_exact_point_counts() {
        assert_eq!(parse_points::<3>("1, 2,3").unwrap(), [1, 2, 3]);
        assert!(parse_points::<3>("1,2").is_err());
    }

    #[test]
    fn truncates_unicode_on_boundaries() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("车手配置", 3), "车手…");
    }

    #[test]
    fn backup_paths_allocate_unique_directories_and_slot_led_names() {
        let p0 = profile_backup_path(0);
        let p1 = profile_backup_path(0);
        assert_ne!(p0, p1, "consecutive profile backups must not collide");
        assert_eq!(p0.file_name().and_then(|n| n.to_str()), Some("slot0.bin"));
        assert_ne!(p0.parent(), p1.parent());

        let l0 = led_backup_path(0);
        let l1 = led_backup_path(1);
        assert_ne!(l0, l1);
        assert_eq!(
            l0.file_name().and_then(|n| n.to_str()),
            Some("slot0-led.bin")
        );
        assert_eq!(
            l1.file_name().and_then(|n| n.to_str()),
            Some("slot1-led.bin")
        );
    }

    #[test]
    fn combine_restore_result_surfaces_failed_input_restore() {
        use super::super::protocol::RestoreState;

        let restored = RestoreReport {
            state: RestoreState::Restored,
            waited_ms: 10,
            detail: "ok".into(),
        };
        let stalled = RestoreReport {
            state: RestoreState::Stalled,
            waited_ms: 1500,
            detail: "no driver".into(),
        };
        let disconnected = RestoreReport {
            state: RestoreState::Disconnected,
            waited_ms: 5,
            detail: "left bus".into(),
        };

        assert_eq!(
            combine_restore_result(Ok(42), restored.clone()).unwrap(),
            42
        );
        let err = combine_restore_result::<()>(Err(anyhow::anyhow!("read failed")), restored)
            .unwrap_err();
        assert!(err.to_string().contains("read failed"), "{err:#}");

        let ok_stalled = combine_restore_result(Ok(()), stalled.clone()).unwrap_err();
        assert!(
            ok_stalled.to_string().contains("input did not return"),
            "{ok_stalled:#}"
        );

        let err_stalled =
            combine_restore_result::<()>(Err(anyhow::anyhow!("slot 0 timeout")), stalled)
                .unwrap_err();
        let text = format!("{err_stalled:#}");
        assert!(text.contains("slot 0 timeout"), "{text}");
        assert!(text.contains("input did not return"), "{text}");

        let ok_disc = combine_restore_result(Ok(()), disconnected).unwrap_err();
        assert!(
            ok_disc.to_string().contains("controller disconnected"),
            "{ok_disc:#}"
        );
    }

    struct MockBlobIo {
        writes: std::collections::VecDeque<Result<()>>,
        reads: std::collections::VecDeque<Result<Vec<u8>>>,
        written: Vec<Vec<u8>>,
        settles: usize,
    }

    impl MockBlobIo {
        fn new(writes: Vec<Result<()>>, reads: Vec<Result<Vec<u8>>>) -> Self {
            Self {
                writes: writes.into(),
                reads: reads.into(),
                written: Vec::new(),
                settles: 0,
            }
        }
    }

    impl BlobIo for MockBlobIo {
        fn settle(&mut self) {
            self.settles += 1;
        }
        fn read(&mut self) -> Result<Vec<u8>> {
            self.reads
                .pop_front()
                .unwrap_or_else(|| bail!("unexpected read"))
        }
        fn write(&mut self, blob: &[u8]) -> Result<()> {
            self.written.push(blob.to_vec());
            self.writes
                .pop_front()
                .unwrap_or_else(|| bail!("unexpected write"))
        }
    }

    fn exact_match(a: &[u8], b: &[u8]) -> bool {
        a == b
    }

    #[test]
    fn write_failure_verifies_unchanged_restored_or_unknown() {
        let original = vec![1, 2, 3, 4];
        let target = vec![9, 9, 9, 9];
        let backup = Some(PathBuf::from("/tmp/backup/slot0.bin"));

        // Write fails, readback confirms original bytes -> Unchanged.
        let mut io = MockBlobIo::new(
            vec![Err(anyhow::anyhow!("ack timeout"))],
            vec![Ok(original.clone())],
        );
        let err = write_and_verify_blob(
            &mut io,
            "profile slot 0",
            &target,
            &original,
            backup.clone(),
            exact_match,
        )
        .unwrap_err();
        let hw = err.downcast_ref::<HardwareWriteError>().expect("hw error");
        assert_eq!(hw.uncertainty, WriteUncertainty::Unchanged);
        assert_eq!(hw.backup, backup);
        assert_eq!(io.written.len(), 1);

        // Write fails, readback differs, rollback succeeds and verifies -> Restored.
        let mut io = MockBlobIo::new(
            vec![Err(anyhow::anyhow!("lost commit ack")), Ok(())],
            vec![Ok(vec![5, 5, 5, 5]), Ok(original.clone())],
        );
        let err = write_and_verify_blob(
            &mut io,
            "profile slot 0",
            &target,
            &original,
            backup.clone(),
            exact_match,
        )
        .unwrap_err();
        let hw = err.downcast_ref::<HardwareWriteError>().expect("hw error");
        assert_eq!(hw.uncertainty, WriteUncertainty::Restored);
        assert_eq!(hw.backup, backup);
        assert_eq!(io.written, vec![target.clone(), original.clone()]);

        // Write fails, readback fails -> Unknown with backup path preserved.
        let mut io = MockBlobIo::new(
            vec![Err(anyhow::anyhow!("disconnected"))],
            vec![Err(anyhow::anyhow!("no device"))],
        );
        let err = write_and_verify_blob(
            &mut io,
            "profile slot 0",
            &target,
            &original,
            backup.clone(),
            exact_match,
        )
        .unwrap_err();
        let hw = err.downcast_ref::<HardwareWriteError>().expect("hw error");
        assert_eq!(hw.uncertainty, WriteUncertainty::Unknown);
        assert_eq!(hw.backup, backup);
    }

    #[test]
    fn readback_io_failure_retries_then_attempts_rollback() {
        let original = vec![1, 2, 3, 4];
        let target = vec![9, 9, 9, 9];
        let backup = Some(PathBuf::from("/tmp/backup/slot0-led.bin"));

        // First read fails transiently, retry matches -> Ok.
        let mut io = MockBlobIo::new(
            vec![Ok(())],
            vec![Err(anyhow::anyhow!("transient")), Ok(target.clone())],
        );
        write_and_verify_blob(
            &mut io,
            "LED slot 0",
            &target,
            &original,
            backup.clone(),
            exact_match,
        )
        .expect("retry readback succeeds");
        assert_eq!(io.settles, 1);

        // Both reads fail -> attempts rollback and verifies -> Restored.
        let mut io = MockBlobIo::new(
            vec![Ok(()), Ok(())],
            vec![
                Err(anyhow::anyhow!("read 1")),
                Err(anyhow::anyhow!("read 2")),
                Ok(original.clone()),
            ],
        );
        let err = write_and_verify_blob(
            &mut io,
            "LED slot 0",
            &target,
            &original,
            backup.clone(),
            exact_match,
        )
        .unwrap_err();
        let hw = err.downcast_ref::<HardwareWriteError>().expect("hw error");
        assert_eq!(hw.uncertainty, WriteUncertainty::Restored);
        assert_eq!(hw.backup, backup);

        // Both reads fail and rollback fails -> Unknown.
        let mut io = MockBlobIo::new(
            vec![Ok(()), Err(anyhow::anyhow!("usb gone"))],
            vec![
                Err(anyhow::anyhow!("read 1")),
                Err(anyhow::anyhow!("read 2")),
            ],
        );
        let err = write_and_verify_blob(
            &mut io,
            "LED slot 0",
            &target,
            &original,
            backup.clone(),
            exact_match,
        )
        .unwrap_err();
        let hw = err.downcast_ref::<HardwareWriteError>().expect("hw error");
        assert_eq!(hw.uncertainty, WriteUncertainty::Unknown);
        assert_eq!(hw.backup, backup);
    }

    #[test]
    fn readback_mismatch_rollback_success_and_failure() {
        let original = vec![1, 2, 3, 4];
        let target = vec![9, 9, 9, 9];
        let corrupt = vec![7, 7, 7, 7];
        let backup = Some(PathBuf::from("/tmp/backup/slot0.bin"));

        // Mismatch after retry, rollback writes and verifies -> Restored.
        let mut io = MockBlobIo::new(
            vec![Ok(()), Ok(())],
            vec![
                Ok(corrupt.clone()),
                Ok(corrupt.clone()),
                Ok(original.clone()),
            ],
        );
        let err = write_and_verify_blob(
            &mut io,
            "profile slot 0",
            &target,
            &original,
            backup.clone(),
            exact_match,
        )
        .unwrap_err();
        let hw = err.downcast_ref::<HardwareWriteError>().expect("hw error");
        assert_eq!(hw.uncertainty, WriteUncertainty::Restored);
        assert_eq!(hw.backup, backup);

        // Mismatch after retry, rollback write succeeds but verify read still mismatches -> Unknown.
        let mut io = MockBlobIo::new(
            vec![Ok(()), Ok(())],
            vec![
                Ok(corrupt.clone()),
                Ok(corrupt.clone()),
                Ok(corrupt.clone()),
                Ok(corrupt.clone()),
            ],
        );
        let err = write_and_verify_blob(
            &mut io,
            "profile slot 0",
            &target,
            &original,
            backup.clone(),
            exact_match,
        )
        .unwrap_err();
        let hw = err.downcast_ref::<HardwareWriteError>().expect("hw error");
        assert_eq!(hw.uncertainty, WriteUncertainty::Unknown);
        assert_eq!(hw.backup, backup);

        // Mismatch after retry, rollback write fails -> Unknown.
        let mut io = MockBlobIo::new(
            vec![Ok(()), Err(anyhow::anyhow!("rollback failed"))],
            vec![Ok(corrupt.clone()), Ok(corrupt)],
        );
        let err = write_and_verify_blob(
            &mut io,
            "profile slot 0",
            &target,
            &original,
            backup.clone(),
            exact_match,
        )
        .unwrap_err();
        let hw = err.downcast_ref::<HardwareWriteError>().expect("hw error");
        assert_eq!(hw.uncertainty, WriteUncertainty::Unknown);
        assert_eq!(hw.backup, backup);
    }

    struct MockRestoreIo {
        led_results: std::collections::VecDeque<Result<()>>,
        profile_results: std::collections::VecDeque<Result<()>>,
        led_writes: Vec<u8>,
        profile_writes: Vec<u8>,
    }

    impl RestoreIo for MockRestoreIo {
        fn write_led_slot(&mut self, slot: u8, _config: &LedConfigV2) -> Result<()> {
            self.led_writes.push(slot);
            self.led_results
                .pop_front()
                .unwrap_or_else(|| bail!("unexpected LED write"))
        }

        fn write_profile_slot(&mut self, slot: u8, _blob: Vec<u8>) -> Result<()> {
            self.profile_writes.push(slot);
            self.profile_results
                .pop_front()
                .unwrap_or_else(|| bail!("unexpected profile write"))
        }
    }

    #[test]
    fn restore_preflight_validates_all_files_and_supports_auto_led_backup_names() {
        let root = std::env::temp_dir().join(format!(
            "niri-xmb-restore-preflight-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        // A full backup that lost its profile file must fail in preflight
        // before any write.
        let led_raw = fixture("led0.bin");
        let slot0_raw = fixture("slot0.bin");
        std::fs::write(root.join("led0.bin"), &led_raw).unwrap();
        let err = preflight_restore(&root, Some(0))
            .err()
            .expect("missing slot0.bin must fail preflight");
        assert!(err.to_string().contains("slot0.bin"), "{err:#}");
        std::fs::remove_file(root.join("led0.bin")).unwrap();

        // The automatic backup made before a lighting write holds lighting
        // only, and is what a failed write tells the user to restore.
        std::fs::write(root.join("slot0-led.bin"), &led_raw).unwrap();
        assert_eq!(
            led_restore_path(&root, 0).as_deref(),
            Some(root.join("slot0-led.bin").as_path())
        );
        let plan = preflight_restore(&root, Some(0)).expect("lighting-only backup restores");
        assert_eq!(plan.leds.len(), 1);
        assert!(plan.profiles.is_empty());
        // Without a slot the caller asked for all four, which are not there.
        assert!(preflight_restore(&root, None).is_err());

        // Corrupt profile file also fails preflight before any hardware write.
        std::fs::write(root.join("slot0.bin"), vec![0u8; 10]).unwrap();
        let err = preflight_restore(&root, Some(0))
            .err()
            .expect("short slot0.bin must fail preflight");
        assert!(err.to_string().contains("expected 840"), "{err:#}");

        // Valid slot0.bin + slot0-led.bin passes preflight and reports partial transport failure.
        std::fs::write(root.join("slot0.bin"), &slot0_raw).unwrap();
        let plan = preflight_restore(&root, Some(0)).expect("valid preflight");
        assert_eq!(plan.leds.len(), 1);
        assert_eq!(plan.profiles.len(), 1);

        let mut io = MockRestoreIo {
            led_results: vec![Ok(())].into(),
            profile_results: vec![Err(anyhow::anyhow!("usb timeout"))].into(),
            led_writes: Vec::new(),
            profile_writes: Vec::new(),
        };
        let err = execute_restore(plan, &mut io).unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("partial restore failure"), "{text}");
        assert!(text.contains("profile slot 0"), "{text}");
        assert!(text.contains("LED slot(s) [0]"), "{text}");
        assert_eq!(io.led_writes, vec![0]);
        assert_eq!(io.profile_writes, vec![0]);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prepare_write_skips_unchanged_profile_and_led_without_bumping_revision() {
        let profile_raw = fixture("slot0.bin");
        let mut profile = ControllerConfig::parse(&profile_raw).unwrap();
        assert!(
            prepare_profile_write(&profile, &profile_raw)
                .unwrap()
                .is_none(),
            "unchanged profile must short-circuit without bumping revision"
        );
        let old_rev = profile.random;
        profile.name = "Changed".to_string();
        let blob = prepare_profile_write(&profile, &profile_raw)
            .unwrap()
            .expect("changed profile produces a blob");
        assert_eq!(
            ControllerConfig::parse(&blob).unwrap().random,
            old_rev.wrapping_add(1)
        );

        let led_raw = fixture("led0.bin");
        let mut led = LedConfigV2::parse(&led_raw).unwrap();
        assert!(
            prepare_led_write(&led, &led_raw).unwrap().is_none(),
            "unchanged LED config must short-circuit before creating a backup"
        );
        led.light_scale ^= 1;
        assert!(prepare_led_write(&led, &led_raw).unwrap().is_some());
    }

    #[test]
    fn prepare_profile_write_aligns_macro_trigger_key_to_macro_target() {
        let profile_raw = fixture("slot1.bin");
        let mut profile = ControllerConfig::parse(&profile_raw).unwrap();
        assert_eq!(profile.keys[22].target, KeyTarget::Identity);
        profile.macros.push(Macro {
            button: 22,
            trigger_type: 1,
            steps: vec![super::super::config::MacroStep {
                time_ms: 50,
                button: 4,
                state: 1,
            }],
        });
        let blob = prepare_profile_write(&profile, &profile_raw)
            .unwrap()
            .expect("adding a macro writes a new blob");
        let parsed = ControllerConfig::parse(&blob).unwrap();
        assert_eq!(parsed.keys[22].target, KeyTarget::Macro);
        assert_eq!(blob[13 + 22 * 3], 0x20);
        assert_eq!(parsed.macros.len(), 1);
    }

    #[test]
    fn import_dry_run_rejects_slot_overflow() {
        let path = std::env::temp_dir().join(format!(
            "niri-xmb-import-overflow-{}-{:?}.json",
            std::process::id(),
            std::thread::current().id()
        ));
        let config = ControllerConfig::parse(&fixture("slot0.bin")).unwrap();
        let payload = serde_json::to_vec(&[&config, &config, &config, &config]).unwrap();
        std::fs::write(&path, payload).unwrap();
        let err = import(&path, Some(2), true, true).unwrap_err();
        assert!(
            err.to_string().contains("would exceed 4 slots"),
            "dry-run must validate slot bounds: {err:#}"
        );
        let _ = std::fs::remove_file(&path);
    }
}
