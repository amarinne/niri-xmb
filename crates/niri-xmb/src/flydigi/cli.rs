//! `niri-xmb controller` command family.

use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::config::{
    ControllerConfig, KeyTarget, Macro, PROFILE_BYTES, PROFILE_REVISION_OFFSET, PROFILE_SLOTS,
};
use super::led::{LED_BYTES, LedConfigV2, Rgb};
use super::protocol::{ConfigReader, FlydigiTransport};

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
            let mut transport = FlydigiTransport::open()?;
            let config = read_slot(&mut transport, slot)?;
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
    let mut transport = FlydigiTransport::open()?;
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
    let mut transport = FlydigiTransport::open()?;
    let json = match slot {
        Some(slot) => encode_profile_json(&read_slot(&mut transport, slot)?)?,
        None => {
            let mut profiles = Vec::with_capacity(PROFILE_SLOTS);
            for slot in 0..PROFILE_SLOTS {
                profiles.push(read_slot(&mut transport, slot as u8)?);
            }
            serde_json::to_string_pretty(&profiles)?
        }
    };
    write_text(output.as_deref(), &json)?;
    Ok(())
}

fn import(file: &Path, slot: Option<u8>, dry_run: bool, no_backup: bool) -> Result<()> {
    let bytes = std::fs::read(file).with_context(|| format!("read {}", file.display()))?;
    let mut profiles = decode_profile_file(&bytes, &file.display().to_string())?;

    if profiles.is_empty() {
        bail!("{} contains no profiles", file.display());
    }
    if dry_run {
        for (index, config) in profiles.iter().enumerate() {
            let slot = slot.unwrap_or(0) as usize + index;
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

    let start = slot.unwrap_or(0) as usize;
    if start + profiles.len() > PROFILE_SLOTS {
        bail!(
            "{} profiles starting at slot {start} would exceed {} slots",
            profiles.len(),
            PROFILE_SLOTS
        );
    }

    let mut transport = FlydigiTransport::open()?;
    for (index, config) in profiles.drain(..).enumerate() {
        write_slot(&mut transport, start + index, &config, !no_backup, None)?;
    }
    Ok(())
}

fn set_key(slot: u8, key: &str, map: &str, turbo: u8, turbo_type: u8) -> Result<()> {
    let target = KeyTarget::parse(map)?;
    let mut transport = FlydigiTransport::open()?;
    let mut config = read_slot(&mut transport, slot)?;
    config.set_key(key, target, turbo)?;
    let index = super::config::KEY_NAMES
        .iter()
        .position(|name| name.eq_ignore_ascii_case(key.trim()))
        .expect("set_key validated the key");
    config.keys[index].turbo_type = turbo_type;
    write_slot(
        &mut transport,
        slot as usize,
        &config,
        true,
        Some(config.raw()),
    )?;
    println!("slot {slot}: {key} -> {target} (turbo {turbo}, type {turbo_type})");
    Ok(())
}

fn set_name(slot: u8, name: &str) -> Result<()> {
    let mut transport = FlydigiTransport::open()?;
    let mut config = read_slot(&mut transport, slot)?;
    config.name = name.to_string();
    // Validate encoding before touching the device.
    config.to_bytes()?;
    write_slot(
        &mut transport,
        slot as usize,
        &config,
        true,
        Some(config.raw()),
    )?;
    println!("slot {slot}: renamed to {name}");
    Ok(())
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
    let mut transport = FlydigiTransport::open()?;
    let mut config = read_slot(&mut transport, slot)?;
    config.macros = macros;
    // Validate the whole record area before touching the device.
    config.to_bytes()?;
    write_slot(
        &mut transport,
        slot as usize,
        &config,
        true,
        Some(config.raw()),
    )?;
    println!("slot {slot}: {} macro(s) saved", config.macros.len());
    Ok(())
}

fn set_led(
    slot: u8,
    mode: Option<u8>,
    period: Option<u8>,
    light: Option<u8>,
    rgb0: Option<String>,
    rgb1: Option<String>,
) -> Result<()> {
    let mut transport = FlydigiTransport::open()?;
    let mut config = read_slot(&mut transport, slot)?;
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
        config.led.rgb0 = parse_rgb(&rgb)?;
    }
    if let Some(rgb) = rgb1 {
        config.led.rgb1 = parse_rgb(&rgb)?;
    }
    write_slot(
        &mut transport,
        slot as usize,
        &config,
        true,
        Some(config.raw()),
    )?;
    println!(
        "slot {slot}: led mode {} period {} light {} rgb0 {} rgb1 {}",
        config.led.mode,
        config.led.period,
        config.led.light,
        hex_rgb(config.led.rgb0),
        hex_rgb(config.led.rgb1)
    );
    Ok(())
}

fn set_stick(slot: u8, side: &str, args: StickArgs) -> Result<()> {
    let StickArgs {
        curve,
        points,
        round_type,
        edge,
    } = args;
    let mut transport = FlydigiTransport::open()?;
    let mut config = read_slot(&mut transport, slot)?;
    let stick = if side == "left" {
        &mut config.sticks.left
    } else {
        &mut config.sticks.right
    };
    apply_curve(&mut stick.curve, curve);
    if let Some(points) = points {
        stick.points = parse_points::<9>(&points)?;
    }
    if let Some(round_type) = round_type {
        stick.round_type = round_type;
    }
    if let Some(edge) = edge {
        stick.edge = edge;
    }
    write_slot(
        &mut transport,
        slot as usize,
        &config,
        true,
        Some(config.raw()),
    )?;
    println!("slot {slot}: {side} stick updated");
    Ok(())
}

fn set_trigger(slot: u8, side: &str, args: TriggerArgs) -> Result<()> {
    let TriggerArgs { curve, points } = args;
    let mut transport = FlydigiTransport::open()?;
    let mut config = read_slot(&mut transport, slot)?;
    let trigger = if side == "left" {
        &mut config.triggers.left
    } else {
        &mut config.triggers.right
    };
    apply_curve(&mut trigger.curve.curve, curve);
    if let Some(points) = points {
        trigger.curve.points = parse_points::<5>(&points)?;
    }
    write_slot(
        &mut transport,
        slot as usize,
        &config,
        true,
        Some(config.raw()),
    )?;
    println!("slot {slot}: {side} trigger updated");
    Ok(())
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
    let mut transport = FlydigiTransport::open()?;
    let mut config = read_slot(&mut transport, slot)?;
    let motion = &mut config.motion;
    if let Some(map_type) = map_type {
        motion.map_type = map_type;
    }
    if let Some(open_key) = open_key {
        motion.open_key_id = KeyTarget::parse(&open_key)?.id();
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
    if let Some(ext_key) = ext_key {
        motion.ext_key_id = KeyTarget::parse(&ext_key)?.id();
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
    write_slot(
        &mut transport,
        slot as usize,
        &config,
        true,
        Some(config.raw()),
    )?;
    println!("slot {slot}: motion settings updated");
    Ok(())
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
    let mut transport = FlydigiTransport::open()?;
    let mut config = read_slot(&mut transport, slot)?;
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
    write_slot(
        &mut transport,
        slot as usize,
        &config,
        true,
        Some(config.raw()),
    )?;
    println!("slot {slot}: vibration settings updated");
    Ok(())
}

fn led_get(slot: u8, output: Option<PathBuf>) -> Result<()> {
    let mut transport = FlydigiTransport::open()?;
    let blob = read_led_stable(&mut transport, slot)?;
    let config = LedConfigV2::parse(&blob)?;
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
    let mut transport = FlydigiTransport::open()?;
    let original = read_led_stable(&mut transport, slot)?;
    let mut config = match file {
        Some(path) => {
            let bytes = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
            let looks_json = matches!(
                bytes.iter().find(|byte| !byte.is_ascii_whitespace()),
                Some(b'{')
            );
            if looks_json {
                serde_json::from_slice::<LedConfigV2>(&bytes)
                    .with_context(|| format!("parse {} as LED JSON", path.display()))?
            } else {
                LedConfigV2::parse(&bytes)
                    .with_context(|| format!("parse {} as a raw LED blob", path.display()))?
            }
        }
        None => LedConfigV2::parse(&original)?,
    };
    if let Some(color) = color {
        let [r, g, b] = parse_rgb(&color)?;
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
    let backup = write_led(&mut transport, slot, &config, Some(&original))?;
    println!(
        "LED config written and verified: mode {} brightness {} (backup {})",
        config.led_mode,
        config.light_scale,
        backup.display()
    );
    Ok(())
}

/// Write and verify the advanced LED configuration, restoring the previous
/// blob if the controller reports different bytes. Returns the backup path.
pub fn write_led(
    transport: &mut FlydigiTransport,
    slot: u8,
    config: &LedConfigV2,
    original: Option<&[u8]>,
) -> Result<PathBuf> {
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
    let mut config = config.clone();
    config.rebase_raw(&LedConfigV2::parse(&original)?);
    let blob = config.to_bytes()?;
    if blob.len() != LED_BYTES {
        bail!(
            "serialized LED config is {} bytes, expected {LED_BYTES}",
            blob.len()
        );
    }
    let backup = led_backup_path();
    if let Some(parent) = backup.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create backup directory {}", parent.display()))?;
    }
    std::fs::write(&backup, &original)
        .with_context(|| format!("write backup {}", backup.display()))?;

    if blob == original {
        return Ok(backup);
    }
    transport.write_led_config(slot, &blob)?;
    // One matching read is strong evidence; only a mismatch needs a second
    // read and a rollback.
    let mut readback = transport.read_led_config(slot)?;
    if readback != blob {
        transport.settle();
        readback = transport.read_led_config(slot)?;
    }
    if readback != blob {
        let differences: Vec<String> = blob
            .iter()
            .zip(&readback)
            .enumerate()
            .filter(|(_, (written, actual))| written != actual)
            .take(12)
            .map(|(offset, (written, actual))| {
                format!("{offset}: wrote {written:02x} read {actual:02x}")
            })
            .collect();
        transport.settle();
        let rollback_note = match transport.write_led_config(slot, &original) {
            Ok(()) => "re-wrote the previous lighting; verify it before playing".to_string(),
            Err(error) => format!("restoring the previous lighting also failed: {error:#}"),
        };
        bail!(
            "LED config did not verify [{}]; {rollback_note}. Backup: {}",
            differences.join(", "),
            backup.display()
        );
    }
    Ok(backup)
}

fn raw(slot: u8, output: Option<PathBuf>) -> Result<()> {
    let mut transport = FlydigiTransport::open()?;
    let blob = read_stable(&mut transport, slot)?;
    if let Some(path) = output {
        std::fs::write(&path, &blob).with_context(|| format!("write {}", path.display()))?;
        println!("slot {slot}: {} bytes -> {}", blob.len(), path.display());
    } else {
        println!("{}", hex_encode(&blob));
    }
    Ok(())
}

fn backup(directory: &Path, only_slot: Option<u8>) -> Result<()> {
    let mut transport = FlydigiTransport::open()?;
    std::fs::create_dir_all(directory)
        .with_context(|| format!("create backup directory {}", directory.display()))?;
    let slots: Vec<u8> = only_slot.map_or_else(|| (0..PROFILE_SLOTS as u8).collect(), |s| vec![s]);
    for slot in &slots {
        let blob = read_stable(&mut transport, *slot)?;
        let path = directory.join(format!("slot{slot}.bin"));
        std::fs::write(&path, &blob).with_context(|| format!("write {}", path.display()))?;
        println!("slot {slot}: {} bytes -> {}", blob.len(), path.display());
    }
    // The advanced LED blob is stored per profile slot.
    for slot in &slots {
        let blob = read_led_stable(&mut transport, *slot)?;
        let path = directory.join(format!("led{slot}.bin"));
        std::fs::write(&path, &blob).with_context(|| format!("write {}", path.display()))?;
        println!(
            "LED slot {slot}: {} bytes -> {}",
            blob.len(),
            path.display()
        );
    }
    Ok(())
}

fn restore(directory: &Path, only_slot: Option<u8>) -> Result<()> {
    let mut transport = FlydigiTransport::open()?;
    let slots: Vec<u8> = only_slot.map_or_else(|| (0..PROFILE_SLOTS as u8).collect(), |s| vec![s]);
    for slot in &slots {
        let Some(path) = led_restore_path(directory, *slot) else {
            continue;
        };
        let blob = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        if blob.len() != LED_BYTES {
            bail!(
                "{} is {} bytes, expected {LED_BYTES}",
                path.display(),
                blob.len()
            );
        }
        let config = LedConfigV2::parse(&blob)?;
        write_led(&mut transport, *slot, &config, None)?;
        println!("LED slot {slot}: restored and verified");
    }
    for slot in &slots {
        let path = directory.join(format!("slot{slot}.bin"));
        let mut blob = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        if blob.len() != PROFILE_BYTES {
            bail!(
                "{} is {} bytes, expected {PROFILE_BYTES}",
                path.display(),
                blob.len()
            );
        }
        ControllerConfig::parse(&blob)?;
        let original = read_stable(&mut transport, *slot)?;
        let revision = ControllerConfig::parse(&original)?.random.wrapping_add(1);
        let offset = super::config::PROFILE_REVISION_OFFSET;
        blob[offset..offset + 2].copy_from_slice(&revision.to_be_bytes());
        write_profile_blob(&mut transport, usize::from(*slot), &blob, &original, true)?;
        println!("slot {slot}: restored and verified");
    }
    Ok(())
}

/// Prefer a per-slot LED backup; older backups stored slot 0 in `led.bin`.
fn led_restore_path(directory: &Path, slot: u8) -> Option<PathBuf> {
    let per_slot = directory.join(format!("led{slot}.bin"));
    if per_slot.is_file() {
        return Some(per_slot);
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

pub fn write_slot(
    transport: &mut FlydigiTransport,
    slot: usize,
    config: &ControllerConfig,
    backup: bool,
    original: Option<&[u8]>,
) -> Result<()> {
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
    let mut config = config.clone();
    config.rebase_raw(&ControllerConfig::parse(&original)?);
    config.random = config.random.wrapping_add(1);
    let blob = config.to_bytes()?;
    if blob.len() != PROFILE_BYTES {
        bail!(
            "serialized profile is {} bytes, expected {PROFILE_BYTES}",
            blob.len()
        );
    }
    write_profile_blob(transport, slot, &blob, &original, backup)?;
    println!(
        "slot {slot}: written and verified ({})",
        config.display_name()
    );
    Ok(())
}

/// Share verification and rollback without normalizing raw recovery padding.
fn write_profile_blob(
    transport: &mut FlydigiTransport,
    slot: usize,
    blob: &[u8],
    original: &[u8],
    backup: bool,
) -> Result<()> {
    if blob == original {
        return Ok(());
    }
    if backup {
        let path = profile_backup_path(slot as u8);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create backup directory {}", parent.display()))?;
        }
        std::fs::write(&path, original)
            .with_context(|| format!("write backup {}", path.display()))?;
        eprintln!("backup: {}", path.display());
    }

    transport
        .write_config(slot as u8, blob)
        .with_context(|| format!("write profile slot {slot}"))?;
    // The controller finishes committing shortly after the last ACK. Require
    // a matching readback; retry a mismatch before restoring the backup.
    let mut readback = transport.read_config(slot as u8)?;
    if !profile_write_matches(blob, &readback) {
        transport.settle();
        readback = transport.read_config(slot as u8)?;
    }
    if !profile_write_matches(blob, &readback) {
        transport.settle();
        let rollback = transport.write_config(slot as u8, original);
        let differences: Vec<String> = blob
            .iter()
            .zip(&readback)
            .enumerate()
            .filter(|(_, (written, actual))| written != actual)
            .take(12)
            .map(|(offset, (written, actual))| {
                format!("{offset}: wrote {written:02x} read {actual:02x}")
            })
            .collect();
        let rollback_note = match rollback {
            Ok(()) => "re-wrote the previous profile; verify the slot before playing".to_string(),
            Err(error) => format!("restoring the previous profile also failed: {error:#}"),
        };
        bail!(
            "profile slot {slot} did not verify: wrote {} bytes but read back {} bytes \
             that differ [{}]; {rollback_note}",
            blob.len(),
            readback.len(),
            differences.join(", ")
        );
    }
    Ok(())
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

/// Where `write_slot` stores the pre-write copy of one slot.
pub fn profile_backup_path(slot: u8) -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    state
        .join("niri-xmb")
        .join("controller-backups")
        .join(seconds.to_string())
        .join(format!("slot{slot}.bin"))
}

fn led_backup_path() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    state
        .join("niri-xmb")
        .join("controller-backups")
        .join(seconds.to_string())
        .join("led.bin")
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
    if value.len() != 6 {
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

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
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
}
