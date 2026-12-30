//! CLI subcommands for Razer Tartarus Pro (`niri-xmb tartarus`) and
//! Logitech B100 foot pedal (`niri-xmb pedal`), providing full CLI parity with
//! Config Studio through the exact same control boundary.

use super::discovery::{
    LOGITECH_B100_PID, LOGITECH_VID, RAZER_VID, TARTARUS_PRO_PID, find_b100_pedal_devices,
    find_tartarus_pro_devices,
};
use super::export::export_annotated_png;
use super::model::{
    PEDAL_SWITCHES, TARTARUS_CONTROLS, effective_bindings, factory_default, format_readable,
    load_hardware_scan, load_overrides, load_pedal_config, parse_binding, resolve_control_name,
    resolve_pedal_switch, save_overrides, save_pedal_config,
};
use super::worker::{
    pedal_remap_status, reload_pedal_remap, reload_tartarus_remap, run_pedal_remap_loop,
    run_tartarus_remap_loop, start_pedal_remap, start_tartarus_remap, stop_pedal_remap,
    stop_tartarus_remap, tartarus_remap_status,
};
use super::{
    default_export_photo, pedal_config_file, tartarus_bindings_file, tartarus_photo_file,
    tartarus_scan_file,
};
use anyhow::{Result, bail};
use clap::Subcommand;
use serde_json::json;
use std::path::PathBuf;

#[derive(Subcommand)]
pub enum TartarusCommand {
    /// Show device connection, scan count, overrides, and remap state.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Print hardware scan JSON (or effective bindings with --effective).
    List {
        #[arg(long)]
        effective: bool,
    },
    /// Show custom remapped overrides.
    Bindings {
        #[arg(long)]
        json: bool,
    },
    /// Inspect one physical control (e.g. 08, "Wheel ↑", Thumb, "Pad →").
    Get { control: String },
    /// Set a custom override binding for one physical control.
    Set {
        control: String,
        #[arg(required = true, num_args = 1..)]
        binding: Vec<String>,
    },
    /// Reset one physical control (or all with --all) to hardware default.
    Reset {
        control: Option<String>,
        #[arg(long)]
        all: bool,
    },
    /// Control the isolated per-device Tartarus Pro (1532:0244) remapper.
    Remap {
        #[command(subcommand)]
        action: RemapSubcommand,
    },
    /// Export annotated 620x710 PNG (default ~/Pictures/Tartarus-keys.png).
    ExportPhoto { path: Option<PathBuf> },
}

#[derive(Subcommand)]
pub enum PedalCommand {
    /// Show Logitech B100 (046d:c077) connection, assignments, and remap state.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// List all 3 B100 foot pedal switches and their current assignments.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Inspect one B100 switch (1/left, 2/right, 3/middle).
    Get { switch: String },
    /// Assign a mic action (`MIC PTT`, `MIC MUTE`, `MIC PTM`), key/combo, mouse, or `NONE`.
    Set {
        switch: String,
        #[arg(required = true, num_args = 1..)]
        binding: Vec<String>,
    },
    /// Reset one B100 switch (or all with --all) to default.
    Reset {
        switch: Option<String>,
        #[arg(long)]
        all: bool,
    },
    /// Control the isolated per-device Logitech B100 (046d:c077) remapper.
    Remap {
        #[command(subcommand)]
        action: RemapSubcommand,
    },
}

#[derive(Subcommand)]
pub enum RemapSubcommand {
    /// Show live remap worker status.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Start the detached per-device remap worker (performs verified handover if needed).
    Start,
    /// Stop the remap worker and release the physical device cleanly.
    Stop,
    /// Hot-reload saved bindings without restarting the remap worker.
    Reload,
    /// Run the foreground remap loop (internal worker entrypoint).
    #[command(hide = true)]
    Run,
}

fn current_exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("niri-xmb"))
}

pub fn run_tartarus(cmd: TartarusCommand) -> Result<()> {
    let scan_path = tartarus_scan_file();
    let bindings_path = tartarus_bindings_file();

    match cmd {
        TartarusCommand::Status { json: as_json } => {
            let scan = load_hardware_scan(&scan_path);
            let overrides = load_overrides(&bindings_path);
            let (devs, dev_err) = match find_tartarus_pro_devices() {
                Ok(d) => (d, None),
                Err(e) => (Vec::new(), Some(e.to_string())),
            };
            let rst = tartarus_remap_status();
            let payload = json!({
                "device_usb": format!("{RAZER_VID:04x}:{TARTARUS_PRO_PID:04x}"),
                "connected": !devs.is_empty(),
                "event_nodes": devs.iter().map(|d| &d.real_path).collect::<Vec<_>>(),
                "device_error": dev_err,
                "scanned_controls": scan.len(),
                "custom_overrides": overrides.len(),
                "remap": rst,
            });
            if as_json {
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                let dev_state = if !devs.is_empty() {
                    format!("connected ({} nodes)", devs.len())
                } else {
                    dev_err.unwrap_or_else(|| "not connected".to_string())
                };
                let rem_state = if rst.active {
                    format!(
                        "active (PID {}, owner {})",
                        rst.pid.unwrap_or(0),
                        rst.owner.as_deref().unwrap_or("niri-xmb")
                    )
                } else {
                    "off".to_string()
                };
                println!("Device:    Tartarus Pro 1532:0244 ({dev_state})");
                println!(
                    "Scan:      {}/28 controls in {}",
                    scan.len(),
                    scan_path.display()
                );
                println!(
                    "Overrides: {} custom in {}",
                    overrides.len(),
                    bindings_path.display()
                );
                println!("Remap:     {rem_state}");
            }
            Ok(())
        }
        TartarusCommand::List { effective } => {
            let scan = load_hardware_scan(&scan_path);
            if effective {
                let overrides = load_overrides(&bindings_path);
                let eff = effective_bindings(&scan, &overrides);
                let mut ordered = serde_json::Map::new();
                for c in &TARTARUS_CONTROLS {
                    if let Some(v) = eff.get(c.name) {
                        ordered.insert(c.name.to_string(), json!(v));
                    }
                }
                println!("{}", serde_json::to_string_pretty(&ordered)?);
            } else {
                let mut ordered = serde_json::Map::new();
                for c in &TARTARUS_CONTROLS {
                    if let Some(v) = scan.get(c.name) {
                        ordered.insert(c.name.to_string(), json!(v));
                    }
                }
                println!("{}", serde_json::to_string_pretty(&ordered)?);
            }
            Ok(())
        }
        TartarusCommand::Bindings { json: as_json } => {
            let overrides = load_overrides(&bindings_path);
            if as_json {
                let mut ordered = serde_json::Map::new();
                for c in &TARTARUS_CONTROLS {
                    if let Some(v) = overrides.get(c.name) {
                        ordered.insert(c.name.to_string(), json!(v));
                    }
                }
                println!("{}", serde_json::to_string_pretty(&ordered)?);
            } else if overrides.is_empty() {
                println!("No custom overrides (all controls at hardware default).");
            } else {
                let scan = load_hardware_scan(&scan_path);
                for c in &TARTARUS_CONTROLS {
                    if let Some(v) = overrides.get(c.name) {
                        let hw = scan
                            .get(c.name)
                            .map(String::as_str)
                            .unwrap_or(c.factory_default);
                        println!(
                            "{:<12} {:<12} -> {} ({})",
                            c.name,
                            format_readable(hw),
                            format_readable(v),
                            v
                        );
                    }
                }
            }
            Ok(())
        }
        TartarusCommand::Get { control } => {
            let name = resolve_control_name(&control)?;
            let scan = load_hardware_scan(&scan_path);
            let overrides = load_overrides(&bindings_path);
            let hw = scan
                .get(name)
                .map(String::as_str)
                .or_else(|| factory_default(name))
                .unwrap_or("-");
            let ovr = overrides.get(name);
            let eff = ovr.map(String::as_str).unwrap_or(hw);
            let payload = json!({
                "control": name,
                "hardware": hw,
                "override": ovr,
                "effective": eff,
                "readable": format_readable(eff),
            });
            println!("{}", serde_json::to_string_pretty(&payload)?);
            Ok(())
        }
        TartarusCommand::Set { control, binding } => {
            let name = resolve_control_name(&control)?;
            let spec = parse_binding(&binding.join(" "))?;
            let scan = load_hardware_scan(&scan_path);
            let mut overrides = load_overrides(&bindings_path);
            let hw = scan
                .get(name)
                .map(String::as_str)
                .or_else(|| factory_default(name));
            if Some(spec.canonical.as_str()) == hw {
                overrides.remove(name);
            } else {
                overrides.insert(name.to_string(), spec.canonical.clone());
            }
            save_overrides(&overrides, &bindings_path)?;
            let reloaded = reload_tartarus_remap();
            let note = if reloaded {
                " (reloaded live remap)"
            } else {
                " (saved; remap is off)"
            };
            println!(
                "{name}: {} [{}]{note}",
                format_readable(&spec.canonical),
                spec.canonical
            );
            Ok(())
        }
        TartarusCommand::Reset { control, all } => {
            let mut overrides = load_overrides(&bindings_path);
            if all {
                overrides.clear();
                save_overrides(&overrides, &bindings_path)?;
                let reloaded = reload_tartarus_remap();
                println!(
                    "All overrides cleared.{}",
                    if reloaded {
                        " Reloaded live remap."
                    } else {
                        ""
                    }
                );
                return Ok(());
            }
            let Some(query) = control else {
                bail!("Specify a control name or --all");
            };
            let name = resolve_control_name(&query)?;
            let removed = overrides.remove(name);
            save_overrides(&overrides, &bindings_path)?;
            let reloaded = reload_tartarus_remap();
            if removed.is_none() {
                println!("{name}: already at hardware default.");
            } else {
                println!(
                    "{name}: reset to hardware default.{}",
                    if reloaded {
                        " Reloaded live remap."
                    } else {
                        ""
                    }
                );
            }
            Ok(())
        }
        TartarusCommand::Remap { action } => match action {
            RemapSubcommand::Status { json: as_json } => {
                let st = tartarus_remap_status();
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&st)?);
                } else if st.active {
                    println!(
                        "Active (PID {}, owner {}, {} nodes, {} overrides)",
                        st.pid.unwrap_or(0),
                        st.owner.as_deref().unwrap_or("niri-xmb"),
                        st.devices.len(),
                        st.overrides
                    );
                } else {
                    println!("Off");
                }
                Ok(())
            }
            RemapSubcommand::Run => run_tartarus_remap_loop(),
            RemapSubcommand::Start => {
                let st = start_tartarus_remap(&current_exe())?;
                println!(
                    "Remap active (PID {}, owner {}, Tartarus Pro 1532:0244 only).",
                    st.pid.unwrap_or(0),
                    st.owner.as_deref().unwrap_or("niri-xmb")
                );
                Ok(())
            }
            RemapSubcommand::Stop => {
                if stop_tartarus_remap() {
                    println!("Remap stopped. Tartarus Pro released.");
                } else {
                    println!("Remap already off.");
                }
                Ok(())
            }
            RemapSubcommand::Reload => {
                if reload_tartarus_remap() {
                    println!("Reloaded live remap.");
                    Ok(())
                } else {
                    bail!("Remap is off.")
                }
            }
        },
        TartarusCommand::ExportPhoto { path } => {
            let out_path = path
                .map(crate::paths::expand_home)
                .unwrap_or_else(default_export_photo);
            let scan = load_hardware_scan(&scan_path);
            let overrides = load_overrides(&bindings_path);
            let photo = tartarus_photo_file();
            let photo_opt = photo.is_file().then_some(photo.as_path());
            export_annotated_png(photo_opt, &scan, &overrides, &out_path)?;
            println!("{}", out_path.display());
            Ok(())
        }
    }
}

pub fn run_pedal(cmd: PedalCommand) -> Result<()> {
    let cfg_path = pedal_config_file();

    match cmd {
        PedalCommand::Status { json: as_json } => {
            let cfg = load_pedal_config(&cfg_path);
            let (devs, dev_err) = match find_b100_pedal_devices() {
                Ok(d) => (d, None),
                Err(e) => (Vec::new(), Some(e.to_string())),
            };
            let rst = pedal_remap_status();
            let payload = json!({
                "device_usb": format!("{LOGITECH_VID:04x}:{LOGITECH_B100_PID:04x}"),
                "connected": !devs.is_empty(),
                "event_nodes": devs.iter().map(|d| &d.real_path).collect::<Vec<_>>(),
                "device_error": dev_err,
                "config_path": cfg_path.display().to_string(),
                "active_switches": cfg.active_count(),
                "switches": cfg.switches,
                "remap": rst,
            });
            if as_json {
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                let dev_state = if !devs.is_empty() {
                    format!("connected ({} nodes)", devs.len())
                } else {
                    dev_err.unwrap_or_else(|| "not connected".to_string())
                };
                let rem_state = if rst.active {
                    format!("active (PID {})", rst.pid.unwrap_or(0))
                } else {
                    "off".to_string()
                };
                println!("Device:  Logitech B100 Foot Pedal 046d:c077 ({dev_state})");
                println!("Config:  {}", cfg_path.display());
                println!("Remap:   {rem_state}");
                for sw in &PEDAL_SWITCHES {
                    let eff = cfg.effective(sw.id);
                    println!(
                        "  {:<8} ({:<13}) -> {} [{}]",
                        sw.label,
                        sw.switch_hint,
                        format_readable(&eff),
                        eff
                    );
                }
            }
            Ok(())
        }
        PedalCommand::List { json: as_json } => {
            let cfg = load_pedal_config(&cfg_path);
            if as_json {
                println!("{}", serde_json::to_string_pretty(&cfg.switches)?);
            } else {
                for sw in &PEDAL_SWITCHES {
                    let eff = cfg.effective(sw.id);
                    println!(
                        "{:<8} {:<14} {} [{}]",
                        sw.label,
                        sw.switch_hint,
                        format_readable(&eff),
                        eff
                    );
                }
            }
            Ok(())
        }
        PedalCommand::Get { switch } => {
            let sw = resolve_pedal_switch(&switch)?;
            let cfg = load_pedal_config(&cfg_path);
            let eff = cfg.effective(sw.id);
            let payload = json!({
                "id": sw.id,
                "label": sw.label,
                "switch": sw.switch_hint,
                "effective": eff,
                "readable": format_readable(&eff),
            });
            println!("{}", serde_json::to_string_pretty(&payload)?);
            Ok(())
        }
        PedalCommand::Set { switch, binding } => {
            let sw = resolve_pedal_switch(&switch)?;
            let spec = parse_binding(&binding.join(" "))?;
            let mut cfg = load_pedal_config(&cfg_path);
            cfg.switches
                .insert(sw.id.to_string(), spec.canonical.clone());
            save_pedal_config(&cfg, &cfg_path)?;
            let reloaded = reload_pedal_remap();
            let note = if reloaded {
                " (reloaded live pedal remap)"
            } else {
                " (saved; pedal remap is off)"
            };
            println!(
                "{}: {} [{}]{note}",
                sw.label,
                format_readable(&spec.canonical),
                spec.canonical
            );
            Ok(())
        }
        PedalCommand::Reset { switch, all } => {
            let mut cfg = load_pedal_config(&cfg_path);
            if all {
                cfg = Default::default();
                save_pedal_config(&cfg, &cfg_path)?;
                let reloaded = reload_pedal_remap();
                println!(
                    "All pedal switches reset to default.{}",
                    if reloaded {
                        " Reloaded live pedal remap."
                    } else {
                        ""
                    }
                );
                return Ok(());
            }
            let Some(query) = switch else {
                bail!("Specify a switch (1, 2, 3) or --all");
            };
            let sw = resolve_pedal_switch(&query)?;
            cfg.switches
                .insert(sw.id.to_string(), sw.default_binding.to_string());
            save_pedal_config(&cfg, &cfg_path)?;
            let reloaded = reload_pedal_remap();
            println!(
                "{}: reset to {} [{}].{}",
                sw.label,
                format_readable(sw.default_binding),
                sw.default_binding,
                if reloaded {
                    " Reloaded live pedal remap."
                } else {
                    ""
                }
            );
            Ok(())
        }
        PedalCommand::Remap { action } => match action {
            RemapSubcommand::Status { json: as_json } => {
                let st = pedal_remap_status();
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&st)?);
                } else if st.active {
                    println!(
                        "Active (PID {}, {} nodes, {} assigned switches)",
                        st.pid.unwrap_or(0),
                        st.devices.len(),
                        st.overrides
                    );
                } else {
                    println!("Off");
                }
                Ok(())
            }
            RemapSubcommand::Run => run_pedal_remap_loop(),
            RemapSubcommand::Start => {
                let st = start_pedal_remap(&current_exe())?;
                println!(
                    "Foot pedal remap active (PID {}, Logitech B100 046d:c077 only).",
                    st.pid.unwrap_or(0)
                );
                Ok(())
            }
            RemapSubcommand::Stop => {
                if stop_pedal_remap() {
                    println!("Foot pedal remap stopped. Logitech B100 released.");
                } else {
                    println!("Foot pedal remap already off.");
                }
                Ok(())
            }
            RemapSubcommand::Reload => {
                if reload_pedal_remap() {
                    println!("Reloaded live foot pedal remap.");
                    Ok(())
                } else {
                    bail!("Foot pedal remap is off.")
                }
            }
        },
    }
}
