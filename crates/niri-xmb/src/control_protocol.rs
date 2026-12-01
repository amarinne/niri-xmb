//! Control socket wire protocol and client shared by the daemon, CLI, and
//! Config Studio.
//!
//! Keeping [`ControlCommand`], [`parse_command`], [`serialize_command`], and
//! client socket I/O in one library module ensures every caller speaks the
//! exact same wire format and timeout budget.

use crate::paths;
use anyhow::{Context, Result};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

/// Timeout for reading or writing a short control request frame.
pub const CLIENT_IO_TIMEOUT: Duration = Duration::from_secs(1);

/// Everything a drop is allowed, end to end: the Niri actions, then the
/// wait for the event stream to confirm them.
const DROP_BUDGET_MS: u64 = 2400;

/// The share of the budget reserved for confirmation, measured from when
/// the last Niri action returns.
const DROP_CONFIRM_MS: u64 = 1200;

/// What is left for the actions themselves, measured from submission.
///
/// This is enforced, not merely documented: a transaction whose actions
/// never come back is finished by the daemon when this expires, instead of
/// hanging until the client gives up.
pub const DROP_ACTION_BUDGET: Duration = Duration::from_millis(DROP_BUDGET_MS - DROP_CONFIRM_MS);

/// Maximum wait for the event stream after all Niri actions complete.
pub const DROP_CONFIRM_TIMEOUT: Duration = Duration::from_millis(DROP_CONFIRM_MS);

/// The whole drop budget, as a `Duration`.
#[cfg(test)]
const DROP_BUDGET: Duration = Duration::from_millis(DROP_BUDGET_MS);

/// How long the control socket server waits for the daemon's reply.
///
/// Must strictly outlast the transaction it is waiting on.
pub const DAEMON_REPLY_TIMEOUT: Duration = Duration::from_millis(DROP_BUDGET_MS + 600);

/// How long a client waits on its socket read.
///
/// Strictly longer again than the daemon's own reply wait, so client and daemon
/// cannot expire in the same instant and race over who reports the timeout.
pub const COMMAND_IO_TIMEOUT: Duration = Duration::from_millis(DROP_BUDGET_MS + 1200);

#[derive(Debug, Clone, PartialEq)]
pub enum ControlCommand {
    Show,
    Hide,
    Toggle,
    Status,
    GamepadDefaultControls {
        enabled: Option<bool>,
    },
    Snapshot {
        output: Option<String>,
    },
    FocusWindow {
        window_id: u64,
    },
    FocusWorkspace {
        workspace_id: u64,
    },
    CycleWorkspace {
        output: String,
        delta: i32,
    },
    CycleWindow {
        output: String,
        delta: i32,
    },
    Drop {
        source_window_id: u64,
        target_workspace_id: u64,
        target_window_id: Option<u64>,
        fraction: f32,
        cursor_x: Option<f64>,
        cursor_y: Option<f64>,
    },
    /// Convert this connection into a persistent state stream. Never reaches
    /// the daemon loop; the control worker hands the stream to the hub.
    Subscribe {
        version: u32,
    },
    Quit,
}

/// Validate command arguments before serializing to the line-oriented wire
/// format so framing delimiters, empty tokens, and sentinel collisions fail
/// explicitly at the client boundary.
pub fn validate_command(command: &ControlCommand) -> Result<()> {
    match command {
        ControlCommand::Snapshot {
            output: Some(output),
        }
        | ControlCommand::CycleWorkspace { output, .. }
        | ControlCommand::CycleWindow { output, .. } => validate_output_name(output),
        ControlCommand::Drop {
            target_window_id,
            fraction,
            cursor_x,
            cursor_y,
            ..
        } => {
            if *target_window_id == Some(0) {
                anyhow::bail!("--target-window-id must be non-zero");
            }
            if !fraction.is_finite() || !(0.0..=1.0).contains(fraction) {
                anyhow::bail!("--fraction must be a finite number between 0.0 and 1.0");
            }
            if cursor_x.is_some_and(|value| !value.is_finite())
                || cursor_y.is_some_and(|value| !value.is_finite())
            {
                anyhow::bail!("cursor coordinates must be finite");
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn validate_output_name(output: &str) -> Result<()> {
    if output.is_empty()
        || output
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        anyhow::bail!("--output must be a non-empty name without whitespace or control characters");
    }
    Ok(())
}

/// Parse one line-oriented request received on the control socket.
pub fn parse_command(command: &str) -> std::result::Result<ControlCommand, String> {
    let trimmed = command.trim_end_matches(['\r', '\n']);
    if trimmed.chars().any(|ch| ch.is_control() && ch != '\t') {
        return Err("error: invalid command\n".into());
    }
    let input = trimmed.trim();
    let fields = input.split_whitespace().collect::<Vec<_>>();
    match fields.as_slice() {
        ["show"] => Ok(ControlCommand::Show),
        ["hide"] => Ok(ControlCommand::Hide),
        ["toggle"] => Ok(ControlCommand::Toggle),
        ["status"] => Ok(ControlCommand::Status),
        [
            "gamepad",
            "default-controls",
            value @ ("on" | "off" | "status"),
        ] => Ok(ControlCommand::GamepadDefaultControls {
            enabled: match *value {
                "on" => Some(true),
                "off" => Some(false),
                _ => None,
            },
        }),
        ["gamepad", ..] => Err(
            "error: invalid gamepad command; expected gamepad default-controls on|off|status\n"
                .into(),
        ),
        ["snapshot"] => Ok(ControlCommand::Snapshot { output: None }),
        ["snapshot", output] => Ok(ControlCommand::Snapshot {
            output: Some((*output).to_string()),
        }),
        ["focus-window", window_id] => window_id
            .parse()
            .map(|window_id| ControlCommand::FocusWindow { window_id })
            .map_err(|_| "error: invalid focus-window command\n".into()),
        ["focus-workspace", workspace_id] => workspace_id
            .parse()
            .map(|workspace_id| ControlCommand::FocusWorkspace { workspace_id })
            .map_err(|_| "error: invalid focus-workspace command\n".into()),
        ["cycle-workspace", output, delta] => delta
            .parse()
            .map(|delta| ControlCommand::CycleWorkspace {
                output: (*output).to_string(),
                delta,
            })
            .map_err(|_| "error: invalid cycle-workspace command\n".into()),
        ["cycle-window", output, delta] => delta
            .parse()
            .map(|delta| ControlCommand::CycleWindow {
                output: (*output).to_string(),
                delta,
            })
            .map_err(|_| "error: invalid cycle-window command\n".into()),
        ["quit"] => Ok(ControlCommand::Quit),
        ["subscribe", version] => version
            .parse()
            .map(|version| ControlCommand::Subscribe { version })
            .map_err(|_| "error: invalid subscribe command\n".into()),
        ["drop", source, workspace, target, fraction]
        | ["drop", source, workspace, target, fraction, _, _] => {
            let parsed = (|| {
                let source_window_id = source.parse().ok()?;
                let target_workspace_id = workspace.parse().ok()?;
                let target_window_id = match target.parse::<u64>().ok()? {
                    0 => None,
                    id => Some(id),
                };
                let fraction = fraction.parse::<f32>().ok()?;
                if !fraction.is_finite() || !(0.0..=1.0).contains(&fraction) {
                    return None;
                }
                let (cursor_x, cursor_y) = if fields.len() == 7 {
                    let x = parse_optional_coordinate(fields[5])?;
                    let y = parse_optional_coordinate(fields[6])?;
                    (x, y)
                } else {
                    (None, None)
                };
                Some(ControlCommand::Drop {
                    source_window_id,
                    target_workspace_id,
                    target_window_id,
                    fraction,
                    cursor_x,
                    cursor_y,
                })
            })();
            parsed.ok_or_else(|| "error: invalid drop command\n".into())
        }
        ["snapshot", ..] => Err("error: invalid snapshot command\n".into()),
        ["focus-window", ..] => Err("error: invalid focus-window command\n".into()),
        ["focus-workspace", ..] => Err("error: invalid focus-workspace command\n".into()),
        ["cycle-workspace", ..] => Err("error: invalid cycle-workspace command\n".into()),
        ["cycle-window", ..] => Err("error: invalid cycle-window command\n".into()),
        ["drop", ..] => Err("error: invalid drop command\n".into()),
        ["subscribe", ..] => Err("error: invalid subscribe command\n".into()),
        _ => Err("error: unknown command\n".into()),
    }
}

fn parse_optional_coordinate(value: &str) -> Option<Option<f64>> {
    let coordinate = value.parse::<f64>().ok()?;
    if coordinate.is_nan() {
        Some(None)
    } else if coordinate.is_finite() {
        Some(Some(coordinate))
    } else {
        None
    }
}

/// Serialize a [`ControlCommand`] to the control socket wire format.
pub fn serialize_command(command: ControlCommand) -> String {
    match command {
        ControlCommand::Show => "show".into(),
        ControlCommand::Hide => "hide".into(),
        ControlCommand::Toggle => "toggle".into(),
        ControlCommand::Status => "status".into(),
        ControlCommand::GamepadDefaultControls { enabled } => format!(
            "gamepad default-controls {}",
            match enabled {
                Some(true) => "on",
                Some(false) => "off",
                None => "status",
            }
        ),
        ControlCommand::Snapshot { output } => {
            output.map_or_else(|| "snapshot".into(), |name| format!("snapshot {name}"))
        }
        ControlCommand::FocusWindow { window_id } => format!("focus-window {window_id}"),
        ControlCommand::FocusWorkspace { workspace_id } => {
            format!("focus-workspace {workspace_id}")
        }
        ControlCommand::CycleWorkspace { output, delta } => {
            format!("cycle-workspace {output} {delta}")
        }
        ControlCommand::CycleWindow { output, delta } => {
            format!("cycle-window {output} {delta}")
        }
        ControlCommand::Drop {
            source_window_id,
            target_workspace_id,
            target_window_id,
            fraction,
            cursor_x,
            cursor_y,
        } => format!(
            "drop {source_window_id} {target_workspace_id} {} {fraction} {} {}",
            target_window_id.unwrap_or(0),
            cursor_x.map_or_else(|| "nan".into(), |value| value.to_string()),
            cursor_y.map_or_else(|| "nan".into(), |value| value.to_string())
        ),
        ControlCommand::Quit => "quit".into(),
        ControlCommand::Subscribe { version } => format!("subscribe {version}"),
    }
}

/// Send one command to the default daemon control socket and read its reply.
pub fn send(command: ControlCommand) -> Result<String> {
    let path = paths::control_socket_path();
    send_to_with_timeout(&path, command, CLIENT_IO_TIMEOUT, COMMAND_IO_TIMEOUT)
}

/// Send one command to an explicit socket path with bounded write and read
/// timeouts.
pub fn send_to_with_timeout(
    path: &Path,
    command: ControlCommand,
    write_timeout: Duration,
    read_timeout: Duration,
) -> Result<String> {
    if matches!(command, ControlCommand::Subscribe { .. }) {
        anyhow::bail!("subscribe requires a streaming connection, not one-shot control send");
    }
    validate_command(&command)?;
    let mut stream = UnixStream::connect(path)
        .with_context(|| format!("niri-xmb daemon is not running ({})", path.display()))?;
    stream.set_write_timeout(Some(write_timeout))?;
    stream.set_read_timeout(Some(read_timeout))?;
    let wire = serialize_command(command);
    stream.write_all(wire.as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_rejects_trailing_fields_and_invalid_numbers() {
        assert!(parse_command("status extra").is_err());
        assert!(parse_command("cycle-workspace DP-1 1 extra").is_err());
        assert!(parse_command("cycle-window DP-1 nope").is_err());
        assert!(parse_command("drop 1 2 0 NaN").is_err());
        assert!(parse_command("drop 1 2 0 0.5 10").is_err());
        assert!(parse_command("drop 1 2 bogus 0.5").is_err());
        assert!(parse_command("drop 1 2 -1 0.5").is_err());
    }

    #[test]
    fn cycle_commands_accept_negative_deltas() {
        assert_eq!(
            parse_command("cycle-workspace DP-1 -1"),
            Ok(ControlCommand::CycleWorkspace {
                output: "DP-1".into(),
                delta: -1,
            })
        );
        assert_eq!(
            parse_command("cycle-window DP-1 -1"),
            Ok(ControlCommand::CycleWindow {
                output: "DP-1".into(),
                delta: -1,
            })
        );
    }

    #[test]
    fn parser_returns_stable_control_errors() {
        assert_eq!(
            parse_command("bogus"),
            Err("error: unknown command\n".into())
        );
        assert_eq!(
            parse_command("snapshot eDP-1 extra"),
            Err("error: invalid snapshot command\n".into())
        );
        assert_eq!(
            parse_command("focus-window nope"),
            Err("error: invalid focus-window command\n".into())
        );
    }

    #[test]
    fn command_serialization_round_trips() {
        let commands = [
            ControlCommand::Show,
            ControlCommand::Hide,
            ControlCommand::Toggle,
            ControlCommand::Status,
            ControlCommand::GamepadDefaultControls {
                enabled: Some(true),
            },
            ControlCommand::GamepadDefaultControls {
                enabled: Some(false),
            },
            ControlCommand::GamepadDefaultControls { enabled: None },
            ControlCommand::Snapshot { output: None },
            ControlCommand::Snapshot {
                output: Some("eDP-1".into()),
            },
            ControlCommand::FocusWindow { window_id: 42 },
            ControlCommand::FocusWorkspace { workspace_id: 7 },
            ControlCommand::CycleWorkspace {
                output: "HDMI-A-1".into(),
                delta: -3,
            },
            ControlCommand::CycleWindow {
                output: "DP-1".into(),
                delta: -1,
            },
            ControlCommand::Drop {
                source_window_id: 1,
                target_workspace_id: 2,
                target_window_id: None,
                fraction: 0.5,
                cursor_x: None,
                cursor_y: Some(20.0),
            },
            ControlCommand::Drop {
                source_window_id: 9,
                target_workspace_id: 4,
                target_window_id: Some(12),
                fraction: 0.0,
                cursor_x: Some(-1920.5),
                cursor_y: Some(-42.0),
            },
            ControlCommand::Subscribe { version: 1 },
            ControlCommand::Quit,
        ];
        for command in commands {
            assert_eq!(
                parse_command(&serialize_command(command.clone())),
                Ok(command)
            );
        }
    }

    #[test]
    fn seeded_ipc_round_trip_and_malformed_fuzz() {
        fn next_u64(state: &mut u64) -> u64 {
            *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = *state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        let outputs = ["eDP-1", "DP-1", "HDMI-A-2", "Virtual-1"];
        for seed in 0..256u64 {
            let mut rng = seed.wrapping_add(1);
            let output = outputs[(next_u64(&mut rng) as usize) % outputs.len()].to_string();
            let delta = (next_u64(&mut rng) as i32).clamp(-1000, 1000);
            let fraction = ((next_u64(&mut rng) % 1001) as f32) / 1000.0;
            let cursor_x = (!next_u64(&mut rng).is_multiple_of(3))
                .then(|| ((next_u64(&mut rng) as i64 % 8000) - 4000) as f64 * 0.25);
            let cursor_y = (!next_u64(&mut rng).is_multiple_of(3))
                .then(|| ((next_u64(&mut rng) as i64 % 8000) - 4000) as f64 * 0.25);
            let target_window_id = {
                let raw = next_u64(&mut rng) % 500;
                (raw != 0).then_some(raw)
            };
            let command = match next_u64(&mut rng) % 13 {
                0 => ControlCommand::Show,
                1 => ControlCommand::Hide,
                2 => ControlCommand::Toggle,
                3 => ControlCommand::Status,
                4 => ControlCommand::GamepadDefaultControls {
                    enabled: match next_u64(&mut rng) % 3 {
                        0 => Some(true),
                        1 => Some(false),
                        _ => None,
                    },
                },
                5 => ControlCommand::Snapshot {
                    output: next_u64(&mut rng).is_multiple_of(2).then_some(output),
                },
                6 => ControlCommand::FocusWindow {
                    window_id: next_u64(&mut rng),
                },
                7 => ControlCommand::FocusWorkspace {
                    workspace_id: next_u64(&mut rng),
                },
                8 => ControlCommand::CycleWorkspace { output, delta },
                9 => ControlCommand::CycleWindow { output, delta },
                10 => ControlCommand::Drop {
                    source_window_id: next_u64(&mut rng) % 10_000,
                    target_workspace_id: next_u64(&mut rng) % 10_000,
                    target_window_id,
                    fraction,
                    cursor_x,
                    cursor_y,
                },
                11 => ControlCommand::Subscribe {
                    version: (next_u64(&mut rng) % 16) as u32,
                },
                _ => ControlCommand::Quit,
            };
            let wire = serialize_command(command.clone());
            assert_eq!(
                parse_command(&wire),
                Ok(command),
                "round-trip failed for seed {seed} wire={wire:?}"
            );

            let len = (next_u64(&mut rng) % 48) as usize;
            let mut noise = String::with_capacity(len);
            for _ in 0..len {
                let byte = 0x20 + ((next_u64(&mut rng) % 95) as u8);
                noise.push(byte as char);
            }
            let _ = parse_command(&noise);
        }
        for bad in [
            "drop 1 2 0 -0.01",
            "drop 1 2 0 1.01",
            "drop 1 2 0 inf",
            "drop 1 2 0 0.5 inf 0",
            "drop 1 2 0 0.5 0 -inf",
        ] {
            assert!(parse_command(bad).is_err(), "must reject {bad:?}");
        }
    }

    #[test]
    fn the_control_socket_outlasts_the_drop_it_waits_on() {
        assert_eq!(
            DROP_ACTION_BUDGET + DROP_CONFIRM_TIMEOUT,
            DROP_BUDGET,
            "the phases must add up to the budget they are taken from"
        );
        assert!(
            DAEMON_REPLY_TIMEOUT > DROP_BUDGET,
            "the daemon's reply wait must outlast the whole drop"
        );
        assert!(
            COMMAND_IO_TIMEOUT > DAEMON_REPLY_TIMEOUT,
            "the client must outlast the daemon, or they race at the boundary"
        );
    }

    #[test]
    fn default_controls_wire_round_trip_and_rejects_invalid_arguments() {
        for value in ["on", "off", "status"] {
            let wire = format!("gamepad default-controls {value}");
            let command = parse_command(&wire).expect("default-controls command");
            assert_eq!(serialize_command(command.clone()), wire);
            assert_eq!(
                parse_command(&serialize_command(command.clone())),
                Ok(command)
            );
        }
        for wire in [
            "gamepad",
            "gamepad default-controls",
            "gamepad default-controls yes",
            "gamepad default-controls on extra",
        ] {
            assert!(parse_command(wire).is_err());
        }
    }

    #[test]
    fn validate_and_parse_reject_delimiters_empty_output_zero_target_and_subscribe_send() {
        for bad in [
            ControlCommand::Snapshot {
                output: Some(String::new()),
            },
            ControlCommand::Snapshot {
                output: Some("DP-1\nquit".into()),
            },
            ControlCommand::CycleWorkspace {
                output: "DP 1".into(),
                delta: 1,
            },
            ControlCommand::CycleWindow {
                output: "DP-1\r".into(),
                delta: -1,
            },
            ControlCommand::Drop {
                source_window_id: 1,
                target_workspace_id: 2,
                target_window_id: Some(0),
                fraction: 0.5,
                cursor_x: None,
                cursor_y: None,
            },
            ControlCommand::Drop {
                source_window_id: 1,
                target_workspace_id: 2,
                target_window_id: None,
                fraction: -0.1,
                cursor_x: None,
                cursor_y: None,
            },
            ControlCommand::Drop {
                source_window_id: 1,
                target_workspace_id: 2,
                target_window_id: None,
                fraction: f32::NAN,
                cursor_x: None,
                cursor_y: None,
            },
            ControlCommand::Drop {
                source_window_id: 1,
                target_workspace_id: 2,
                target_window_id: None,
                fraction: 0.5,
                cursor_x: Some(f64::INFINITY),
                cursor_y: None,
            },
        ] {
            assert!(validate_command(&bad).is_err(), "must reject {bad:?}");
        }

        assert!(parse_command("snapshot\nDP-1").is_err());
        assert!(parse_command("show\0").is_err());
        assert_eq!(parse_command("show\r\n"), Ok(ControlCommand::Show));

        let err = send_to_with_timeout(
            Path::new("/nonexistent/niri-xmb.sock"),
            ControlCommand::Subscribe { version: 1 },
            CLIENT_IO_TIMEOUT,
            COMMAND_IO_TIMEOUT,
        )
        .expect_err("subscribe must not use one-shot send");
        assert!(err.to_string().contains("subscribe"));
    }
}
