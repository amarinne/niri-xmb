use crate::config::Config;
use crate::ipc::{self, ControlCommand};
use crate::subscribe;
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::cmp::Ordering;
use std::ffi::{CString, OsStr, OsString};
use std::fmt;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::time::{Duration, Instant};

const DAEMON_START_HINT: &str =
    "start with: niri-xmb restart (inside Niri) or systemctl --user start niri-xmb";
const STUDIO_BINARY_NAME: &str = "niri-xmb-config-studio";
const STUDIO_BIN_ENV: &str = "NIRI_XMB_STUDIO_BIN";
const STUDIO_INSTALL_HINT: &str = "Run setup.sh or scripts/install-config-studio.sh to install niri-xmb-config-studio next to niri-xmb";

/// Returned when the daemon answered a control request with an `error:` line
/// that has already been printed verbatim.
#[derive(Debug)]
pub struct ControlRejectedError;

impl fmt::Display for ControlRejectedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("daemon rejected control command")
    }
}

impl std::error::Error for ControlRejectedError {}

#[derive(Parser)]
#[command(version, about = "Workspace panel and bars for Niri")]
struct Cli {
    /// Path to the TOML config file.
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Raise daemon log verbosity: -v logs debug, -vv logs trace.
    /// A set RUST_LOG always wins over this flag.
    #[arg(short = 'v', long = "verbose", action = clap::ArgAction::Count, global = true)]
    verbose: u8,
    /// Write a minimal starter config without overwriting an existing file.
    #[arg(long = "init-config", hide = true)]
    init_config: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the niri-xmb daemon (default when no subcommand is given).
    Daemon,
    /// Toggle the popup panel.
    Toggle,
    /// Print daemon status as JSON.
    Status,
    /// Create a starter configuration file.
    Init {
        /// Overwrite an existing configuration file.
        #[arg(long)]
        force: bool,
        /// Disable built-in bars (for external bars such as Noctalia).
        #[arg(long = "no-bars", visible_alias = "bars-disabled")]
        no_bars: bool,
        /// Enable gamepad input in the starter configuration.
        #[arg(long)]
        gamepad: bool,
    },
    /// Validate a config file without restarting the daemon.
    ConfigCheck,
    /// Validate config and restart the daemon.
    Restart,
    /// Open Config Studio.
    Gui,
    /// Download, verify, and install a prebuilt release.
    Update {
        /// Install this release tag instead of the latest release.
        #[arg(long)]
        version: Option<String>,
        /// Install the update without restarting the daemon.
        #[arg(long)]
        no_restart: bool,
        /// Install without asking for confirmation.
        #[arg(short, long)]
        yes: bool,
        /// Install the requested version even if it is older than the running binary.
        #[arg(long)]
        force: bool,
    },
    /// Read and write FlyDigi Vader 4 controller profiles.
    Controller {
        #[command(subcommand)]
        action: crate::flydigi::cli::ControllerCommand,
    },
    /// Inspect, map, export, and remap the Razer Tartarus Pro (1532:0244).
    Tartarus {
        #[command(subcommand)]
        action: niri_xmb::peripherals::cli::TartarusCommand,
    },
    /// Configure and remap the Logitech B100 (046d:c077) foot pedal.
    Pedal {
        #[command(subcommand)]
        action: niri_xmb::peripherals::cli::PedalCommand,
    },
    /// Print the current workspace and window snapshot as JSON.
    Snapshot {
        #[arg(long)]
        output: Option<String>,
    },
    /// Stop the running daemon.
    Quit,
    /// Show the popup panel.
    #[command(hide = true)]
    Show,
    /// Hide the popup panel.
    #[command(hide = true)]
    Hide,
    /// Runtime controller recovery controls.
    #[command(hide = true)]
    Gamepad {
        #[command(subcommand)]
        action: GamepadCommand,
    },
    #[command(hide = true)]
    FocusWindow {
        #[arg(long)]
        window_id: u64,
    },
    #[command(hide = true)]
    FocusWorkspace {
        #[arg(long)]
        workspace_id: u64,
    },
    #[command(hide = true)]
    CycleWorkspace {
        #[arg(long)]
        output: String,
        #[arg(long, allow_negative_numbers = true)]
        delta: i32,
    },
    #[command(hide = true)]
    CycleWindow {
        #[arg(long)]
        output: String,
        #[arg(long, allow_negative_numbers = true)]
        delta: i32,
    },
    #[command(hide = true)]
    Drop {
        #[arg(long)]
        source_window_id: u64,
        #[arg(long)]
        target_workspace_id: u64,
        #[arg(long)]
        target_window_id: Option<u64>,
        #[arg(long, default_value_t = 0.5, allow_negative_numbers = true)]
        fraction: f32,
        #[arg(long, allow_negative_numbers = true)]
        cursor_x: Option<f64>,
        #[arg(long, allow_negative_numbers = true)]
        cursor_y: Option<f64>,
    },
    /// Print the full commented reference configuration.
    #[command(hide = true)]
    PrintDefaultConfig,
    /// Print the loaded config as JSON, including defaults and theme merge.
    #[command(hide = true)]
    ConfigJson,
    /// Stream daemon state as NDJSON frames until interrupted.
    #[command(hide = true)]
    Subscribe,
}

#[derive(Subcommand)]
enum GamepadCommand {
    /// Use built-in controls until disabled or the daemon restarts.
    DefaultControls {
        #[arg(value_enum)]
        state: DefaultControlsState,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum DefaultControlsState {
    On,
    Off,
    Status,
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    let filter = match effective_rust_log(std::env::var("RUST_LOG").ok().as_deref()) {
        Some(explicit) => tracing_subscriber::EnvFilter::try_new(explicit)
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(log_filter(cli.verbose))),
        None => tracing_subscriber::EnvFilter::new(log_filter(cli.verbose)),
    };
    // Logs go to stderr: stdout carries machine output such as `config-json`.
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();

    if cli.init_config {
        if cli.command.is_some() {
            anyhow::bail!("--init-config cannot be combined with a subcommand");
        }
        let path = cli.config.unwrap_or_else(Config::default_path);
        return init_config_file(
            &path,
            InitOptions {
                force: false,
                bars_enabled: true,
                gamepad: false,
                allow_existing: true,
            },
            &detect_niri_outputs(),
        );
    }

    match cli.command.unwrap_or(Command::Daemon) {
        Command::Daemon => crate::run_daemon(cli.config.unwrap_or_else(Config::default_path)),
        Command::Init {
            force,
            no_bars,
            gamepad,
        } => {
            let path = cli.config.unwrap_or_else(Config::default_path);
            init_config_file(
                &path,
                InitOptions {
                    force,
                    bars_enabled: !no_bars,
                    gamepad,
                    allow_existing: false,
                },
                &detect_niri_outputs(),
            )
        }
        Command::Gui => launch_gui(cli.config),
        Command::Show => print_control(ControlCommand::Show),
        Command::Hide => print_control(ControlCommand::Hide),
        Command::Toggle => print_control(ControlCommand::Toggle),
        Command::Status => print_control(ControlCommand::Status),
        Command::Gamepad {
            action: GamepadCommand::DefaultControls { state },
        } => print_control(ControlCommand::GamepadDefaultControls {
            enabled: match state {
                DefaultControlsState::On => Some(true),
                DefaultControlsState::Off => Some(false),
                DefaultControlsState::Status => None,
            },
        }),
        Command::Snapshot { output } => print_control(ControlCommand::Snapshot { output }),
        Command::FocusWindow { window_id } => {
            print_control(ControlCommand::FocusWindow { window_id })
        }
        Command::FocusWorkspace { workspace_id } => {
            print_control(ControlCommand::FocusWorkspace { workspace_id })
        }
        Command::CycleWorkspace { output, delta } => {
            print_control(ControlCommand::CycleWorkspace { output, delta })
        }
        Command::CycleWindow { output, delta } => {
            print_control(ControlCommand::CycleWindow { output, delta })
        }
        Command::Drop {
            source_window_id,
            target_workspace_id,
            target_window_id,
            fraction,
            cursor_x,
            cursor_y,
        } => print_control(ControlCommand::Drop {
            source_window_id,
            target_workspace_id,
            target_window_id,
            fraction,
            cursor_x,
            cursor_y,
        }),
        Command::Quit => print_control(ControlCommand::Quit),
        Command::ConfigCheck => {
            let path = cli.config.unwrap_or_else(Config::default_path);
            println!("{}", config_check_message(&path)?);
            Ok(())
        }
        Command::ConfigJson => {
            let path = cli.config.unwrap_or_else(Config::default_path);
            let config = Config::load(&path)?;
            println!("{}", serde_json::to_string_pretty(&config)?);
            Ok(())
        }
        Command::Restart => restart_daemon(cli.config, cli.verbose),
        Command::Update {
            version,
            no_restart,
            yes,
            force,
        } => update_binary(
            version.as_deref(),
            no_restart,
            yes,
            force,
            cli.config,
            cli.verbose,
        ),
        Command::Subscribe => {
            subscribe::run_subscribe_client();
            Ok(())
        }
        Command::PrintDefaultConfig => {
            print!("{}", include_str!("../../../config/niri-xmb.toml.example"));
            Ok(())
        }
        Command::Controller { action } => {
            crate::flydigi::cli::run(crate::flydigi::cli::ControllerArgs { command: action })
        }
        Command::Tartarus { action } => niri_xmb::peripherals::cli::run_tartarus(action),
        Command::Pedal { action } => niri_xmb::peripherals::cli::run_pedal(action),
    }
}

#[derive(Debug, Clone, Copy)]
struct InitOptions {
    force: bool,
    bars_enabled: bool,
    gamepad: bool,
    allow_existing: bool,
}

fn detect_niri_outputs() -> Vec<String> {
    let Ok(output) = ProcessCommand::new("niri")
        .args(["msg", "--json", "outputs"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let Ok(raw) = std::str::from_utf8(&output.stdout) else {
        return Vec::new();
    };
    parse_niri_outputs_json(raw)
}

fn parse_niri_outputs_json(raw: &str) -> Vec<String> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let mut names: Vec<String> = map
        .into_iter()
        .filter(|(name, info)| {
            crate::config::is_output_name(name)
                && info
                    .get("logical")
                    .is_some_and(|logical| !logical.is_null())
        })
        .map(|(name, _)| name)
        .collect();
    names.sort();
    names
}

fn render_starter_config(bars_enabled: bool, gamepad: bool, detected_outputs: &[String]) -> String {
    let fallback = [String::from("DP-1")];
    let outputs: &[String] = if detected_outputs.is_empty() {
        &fallback
    } else {
        detected_outputs
    };

    let mut out = String::new();
    out.push_str("# niri-xmb starter configuration.\n");
    out.push_str("# Run `niri-xmb config-check` to validate, `niri-xmb gui` to edit visually,\n");
    out.push_str("# or `niri-xmb print-default-config` for every option and default.\n\n");
    out.push_str("# Optional theme file (merges its [style] table over defaults):\n");
    out.push_str("# theme = \"themes/dank.toml\"\n\n");
    out.push_str(&format!("bars_enabled = {bars_enabled}\n\n"));

    out.push_str(
        "# Per-monitor bar overrides (leave commented for one bar per connected output):\n",
    );
    for output in outputs {
        let quoted = toml::Value::String(output.clone()).to_string();
        out.push_str("# [[bars]]\n");
        out.push_str(&format!("# output = {quoted}\n"));
        out.push_str("# edge = \"top\"\n");
        out.push_str("# align = \"center\"\n");
    }
    out.push('\n');

    out.push_str("# Panel placement overrides ([panel] is an alias for [popup]):\n");
    for output in outputs {
        let quoted = toml::Value::String(output.clone()).to_string();
        out.push_str("# [[popup.placements]]\n");
        out.push_str(&format!("# output = {quoted}\n"));
        out.push_str("# x = \"center\"\n");
        out.push_str("# y = \"center\"\n");
        out.push_str("# margin = 48.0\n");
    }
    out.push('\n');

    if gamepad {
        out.push_str("[gamepad]\n");
        out.push_str("enabled = true\n");
    } else {
        out.push_str("# Optional gamepad support (disabled by default):\n");
        out.push_str("# [gamepad]\n");
        out.push_str("# enabled = true\n");
    }
    out
}

fn init_config_file(path: &Path, options: InitOptions, detected_outputs: &[String]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create config directory {}", parent.display()))?;
    }
    let content = render_starter_config(options.bars_enabled, options.gamepad, detected_outputs);
    if options.force {
        std::fs::write(path, &content)
            .with_context(|| format!("failed to write {}", path.display()))?;
        println!("created {}", path.display());
        return Ok(());
    }
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => {
            file.write_all(content.as_bytes())
                .with_context(|| format!("failed to write {}", path.display()))?;
            println!("created {}", path.display());
            Ok(())
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            if options.allow_existing {
                println!("kept existing config: {}", path.display());
                Ok(())
            } else {
                anyhow::bail!(
                    "config already exists at {} (pass --force to overwrite)",
                    path.display()
                );
            }
        }
        Err(error) => Err(error).with_context(|| format!("failed to create {}", path.display())),
    }
}

fn config_check_message(path: &Path) -> Result<String> {
    Config::load(path)?;
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(format!(
            "config valid (using built-in defaults; no file at {})",
            path.display()
        )),
        _ => Ok(format!("config valid: {}", path.display())),
    }
}

fn check_control_reply(reply: &str) -> Result<()> {
    if reply.trim_start().starts_with("error:") {
        return Err(ControlRejectedError.into());
    }
    Ok(())
}

fn annotate_control_error(error: anyhow::Error) -> anyhow::Error {
    let headline = error.to_string();
    if headline.contains("daemon is not running") {
        match error.source() {
            Some(source) => anyhow::anyhow!("{headline}\n{DAEMON_START_HINT}\nCause: {source}"),
            None => anyhow::anyhow!("{headline}\n{DAEMON_START_HINT}"),
        }
    } else {
        error
    }
}

fn print_control(command: ControlCommand) -> Result<()> {
    let reply = ipc::send(command).map_err(annotate_control_error)?;
    print!("{reply}");
    check_control_reply(&reply)
}

fn resolve_studio_binary(executable: &Path, env_override: Option<&OsStr>) -> Result<PathBuf> {
    if let Some(raw) = env_override
        && !raw.is_empty()
    {
        let override_path = PathBuf::from(raw);
        if override_path.is_file() {
            return Ok(override_path);
        }
        anyhow::bail!(
            "{STUDIO_BIN_ENV} points to a missing file: {}",
            override_path.display()
        );
    }

    if let Some(directory) = executable.parent() {
        for candidate in [
            directory.join(STUDIO_BINARY_NAME),
            directory.join("bin").join(STUDIO_BINARY_NAME),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    let expected = executable
        .parent()
        .map(|directory| directory.join(STUDIO_BINARY_NAME))
        .unwrap_or_else(|| PathBuf::from(STUDIO_BINARY_NAME));
    anyhow::bail!(
        "{STUDIO_BINARY_NAME} not found at {}. {STUDIO_INSTALL_HINT}",
        expected.display()
    );
}

fn launch_gui(config: Option<PathBuf>) -> Result<()> {
    let executable = std::env::current_exe().context("failed to locate niri-xmb executable")?;
    let env_override = std::env::var_os(STUDIO_BIN_ENV);
    let studio = resolve_studio_binary(&executable, env_override.as_deref())?;
    let mut command = ProcessCommand::new(&studio);
    if let Some(config) = config {
        command.arg("--config").arg(config);
    }
    command.arg("--niri-xmb").arg(executable);
    let status = command
        .status()
        .with_context(|| format!("failed to launch {}", studio.display()))?;
    if status.success() {
        Ok(())
    } else {
        anyhow::bail!("config studio exited with {status}");
    }
}

/// The log filter a daemon runs at for the given `-v` count. A set RUST_LOG
/// overrides this, so the mapping only has to cover the flag's own levels.
fn log_filter(verbosity: u8) -> String {
    let level = match verbosity {
        0 => "info",
        1 => "debug",
        _ => "trace",
    };
    format!("niri_xmb={level}")
}

/// An explicit RUST_LOG value, or None when it is unset or blank.
///
/// A blank-but-set RUST_LOG parses as an empty filter and silences every
/// level, so an environment that clears the variable must not also defeat
/// `-v`/`-vv`.
fn effective_rust_log(rust_log: Option<&str>) -> Option<String> {
    rust_log
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Arguments for the daemon Niri is asked to spawn.
///
/// Verbosity must travel with the restart, or the replacement daemon silently
/// drops back to info no matter how the old one was running.
fn daemon_spawn_args(config_path: &std::path::Path, verbosity: u8) -> Vec<String> {
    let mut args = vec!["--config".to_string(), config_path.display().to_string()];
    for _ in 0..verbosity.min(2) {
        args.push("-v".to_string());
    }
    args.push("daemon".to_string());
    args
}

/// The user unit that owns the daemon when it is installed.
const SYSTEMD_UNIT: &str = "niri-xmb.service";

/// Which launcher owns the daemon lifecycle for `restart`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RestartTarget {
    /// The systemd user unit is active and restarts its own process.
    UserUnit,
    /// Spawn a fresh process through Niri, as before.
    Niri,
}

fn restart_target(user_unit_active: bool) -> RestartTarget {
    if user_unit_active {
        RestartTarget::UserUnit
    } else {
        RestartTarget::Niri
    }
}

/// The unit owns the daemon while it runs and also while it is failed (for
/// example after the start limit): a failed unit must be reset and started,
/// never bypassed with a daemon that systemd does not know about.
fn user_unit_active(unit: &str) -> bool {
    ["is-active", "is-failed"].iter().any(|query| {
        ProcessCommand::new("systemctl")
            .args(["--user", query, "--quiet", unit])
            .status()
            .is_ok_and(|status| status.success())
    })
}

fn restart_user_unit() -> Result<()> {
    // A unit that hit the start limit refuses `restart` until it is reset.
    let _ = ProcessCommand::new("systemctl")
        .args(["--user", "reset-failed", SYSTEMD_UNIT])
        .status();
    let output = ProcessCommand::new("systemctl")
        .args(["--user", "restart", SYSTEMD_UNIT])
        .output()
        .with_context(|| format!("failed to restart {SYSTEMD_UNIT}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!(
            "systemctl could not restart {SYSTEMD_UNIT}: {}",
            stderr.trim()
        );
    }
    println!("restarted {SYSTEMD_UNIT}");

    let Some(status) = wait_for_daemon(true, Duration::from_secs(5)) else {
        anyhow::bail!(
            "daemon did not become ready within 5 seconds after restarting {SYSTEMD_UNIT}"
        );
    };
    println!("daemon started");
    println!("{}", status.trim());
    Ok(())
}

/// Extract an explicit `--config` path from `systemctl --user show --property=ExecStart --value`.
fn parse_unit_exec_start_config(raw: &str) -> Option<PathBuf> {
    for line in raw.lines() {
        let Some(after) = line.split_once("argv[]=").map(|(_, rest)| rest) else {
            continue;
        };
        let argv_slice = after
            .split_once(" ; ")
            .map(|(head, _)| head)
            .unwrap_or(after)
            .trim_end_matches('}')
            .trim();
        let tokens = tokenize_systemd_argv(argv_slice);
        let mut iter = tokens.into_iter().skip(1);
        while let Some(token) = iter.next() {
            if token == "--" {
                break;
            }
            if token == "--config" {
                let value = iter.next()?;
                if !value.is_empty() {
                    return Some(PathBuf::from(value));
                }
            } else if let Some(value) = token.strip_prefix("--config=")
                && !value.is_empty()
            {
                return Some(PathBuf::from(value));
            }
        }
    }
    None
}

fn tokenize_systemd_argv(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    let mut has_token = false;

    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        if let Some(quote) = in_quote {
            if ch == '\\' && quote == '"' {
                escaped = true;
            } else if ch == quote {
                in_quote = None;
            } else {
                current.push(ch);
            }
            has_token = true;
            continue;
        }
        match ch {
            '\\' => {
                escaped = true;
                has_token = true;
            }
            '"' | '\'' => {
                in_quote = Some(ch);
                has_token = true;
            }
            ch if ch.is_whitespace() => {
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            _ => {
                current.push(ch);
                has_token = true;
            }
        }
    }
    if has_token {
        tokens.push(current);
    }
    tokens
}

fn user_unit_config_path(unit: &str) -> Result<PathBuf> {
    let output = ProcessCommand::new("systemctl")
        .args(["--user", "show", "--property=ExecStart", "--value", unit])
        .output()
        .with_context(|| format!("failed to inspect {unit} ExecStart"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!(
            "systemctl could not inspect {unit} ExecStart: {}",
            stderr.trim()
        );
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    Ok(parse_unit_exec_start_config(&raw).unwrap_or_else(Config::default_path))
}

fn resolve_absolute_path(path: PathBuf) -> Result<PathBuf> {
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(std::env::current_dir()
            .context("failed to resolve the config path")?
            .join(path))
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn resolve_path_for_compare(path: &Path) -> Result<PathBuf> {
    let absolute = resolve_absolute_path(path.to_path_buf())?;
    if let Ok(canonical) = std::fs::canonicalize(&absolute) {
        return Ok(canonical);
    }
    let mut prefix = absolute.clone();
    let mut suffix = Vec::new();
    while !prefix.exists() {
        let Some(name) = prefix.file_name() else {
            return Ok(normalize_lexical(&absolute));
        };
        suffix.push(name.to_os_string());
        if !prefix.pop() {
            return Ok(normalize_lexical(&absolute));
        }
    }
    let mut resolved = std::fs::canonicalize(&prefix).unwrap_or(prefix);
    for part in suffix.into_iter().rev() {
        resolved.push(part);
    }
    Ok(normalize_lexical(&resolved))
}

fn validate_user_unit_config_match(
    explicit_config: Option<&Path>,
    unit_config: &Path,
) -> Result<()> {
    let Some(supplied) = explicit_config else {
        return Ok(());
    };
    let supplied_abs = resolve_absolute_path(supplied.to_path_buf())?;
    let unit_abs = resolve_absolute_path(unit_config.to_path_buf())?;
    let supplied_resolved = resolve_path_for_compare(&supplied_abs)?;
    let unit_resolved = resolve_path_for_compare(&unit_abs)?;
    if supplied_resolved != unit_resolved {
        anyhow::bail!(
            "config validation failed: --config {} does not match {SYSTEMD_UNIT} config {}; \
             the running daemon was not stopped",
            supplied_abs.display(),
            unit_abs.display()
        );
    }
    Ok(())
}

fn restart_daemon(explicit_config: Option<PathBuf>, verbosity: u8) -> Result<()> {
    // Decide the owner before loading config so a systemd-managed daemon
    // validates the file its unit will actually load.
    if restart_target(user_unit_active(SYSTEMD_UNIT)) == RestartTarget::UserUnit {
        let unit_config_path = resolve_absolute_path(user_unit_config_path(SYSTEMD_UNIT)?)?;
        validate_user_unit_config_match(explicit_config.as_deref(), &unit_config_path)?;
        Config::load(&unit_config_path)
            .with_context(|| "config validation failed; the running daemon was not stopped")?;
        println!("config valid: {}", unit_config_path.display());
        return restart_user_unit();
    }

    let config_path = resolve_absolute_path(explicit_config.unwrap_or_else(Config::default_path))?;
    Config::load(&config_path)
        .with_context(|| "config validation failed; the running daemon was not stopped")?;
    println!("config valid: {}", config_path.display());

    if daemon_status().is_some() {
        let response = ipc::send(ControlCommand::Quit).context("failed to stop the daemon")?;
        if response.trim() != "ok" {
            anyhow::bail!("daemon rejected restart: {}", response.trim());
        }
        if wait_for_daemon(false, Duration::from_secs(3)).is_none() {
            anyhow::bail!("daemon did not stop within 3 seconds");
        }
        println!("daemon stopped");
    } else {
        println!("daemon was not running");
    }

    let executable = std::env::current_exe().context("failed to locate niri-xmb executable")?;
    let output = ProcessCommand::new("niri")
        .args(["msg", "action", "spawn", "--"])
        .arg(&executable)
        .args(daemon_spawn_args(&config_path, verbosity))
        .output()
        .context("failed to ask Niri to launch the daemon")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("Niri rejected daemon launch: {}", stderr.trim());
    }

    let Some(status) = wait_for_daemon(true, Duration::from_secs(5)) else {
        anyhow::bail!("daemon did not become ready within 5 seconds");
    };
    println!("daemon started");
    println!("{}", status.trim());
    Ok(())
}

fn update_binary(
    version: Option<&str>,
    no_restart: bool,
    yes: bool,
    force: bool,
    explicit_config: Option<PathBuf>,
    verbosity: u8,
) -> Result<()> {
    let target_version = match version {
        Some(version) => version.to_string(),
        None => latest_release_version()?,
    };
    let current_version = env!("CARGO_PKG_VERSION");
    match plan_update(current_version, &target_version, force)? {
        UpdatePlan::AlreadyCurrent => {
            println!("niri-xmb {current_version} is already up to date");
            return Ok(());
        }
        UpdatePlan::Upgrade => println!(
            "New niri-xmb version available: {current_version} -> {}",
            normalized_version(&target_version)
        ),
        UpdatePlan::ForcedDowngrade => println!(
            "Downgrading niri-xmb: {current_version} -> {}",
            normalized_version(&target_version)
        ),
    }
    if !yes {
        print!("Install update? [y/N] ");
        io::stdout()
            .flush()
            .context("failed to show update prompt")?;
        let mut answer = String::new();
        io::stdin()
            .read_line(&mut answer)
            .context("failed to read update confirmation")?;
        if !confirmation_is_yes(&answer) {
            println!("update canceled");
            return Ok(());
        }
    }

    let executable = std::env::current_exe().context("failed to locate niri-xmb executable")?;
    let install_dir = executable
        .parent()
        .context("niri-xmb executable has no parent directory")?;
    let custom_setup_url = std::env::var("NIRI_XMB_SETUP_URL").ok();
    let setup_url = custom_setup_url
        .as_deref()
        .unwrap_or("https://raw.githubusercontent.com/amarinne/niri-xmb/main/setup.sh");
    let temp_dir = PrivateTempDir::new("niri-xmb-update")?;
    let setup_path = temp_dir.path().join("setup.sh");
    let version_tag = release_tag(&target_version);

    let mut curl = ProcessCommand::new("curl");
    curl.args(["--fail", "--location", "--silent", "--show-error"]);
    if custom_setup_url.is_none() {
        curl.args(["--proto", "=https", "--tlsv1.2"]);
    }
    let download = curl
        .arg("--output")
        .arg(&setup_path)
        .arg(setup_url)
        .status()
        .context("failed to run curl; install curl before updating")?;
    if !download.success() {
        anyhow::bail!("failed to download update setup script");
    }

    let mut setup = ProcessCommand::new("sh");
    setup
        .arg(&setup_path)
        .args(["update", "--install-dir"])
        .arg(install_dir)
        .args(["--no-niri-config", "--no-service"])
        .args(["--version", &version_tag]);
    let install = setup
        .status()
        .context("failed to run update setup script")?;
    drop(temp_dir);
    if !install.success() {
        anyhow::bail!("update setup script failed");
    }

    println!("update installed: {}", executable.display());
    if no_restart {
        println!("daemon restart skipped");
        return Ok(());
    }
    let mut restart = ProcessCommand::new(&executable);
    if let Some(config_path) = explicit_config {
        restart.arg("--config").arg(config_path);
    }
    for _ in 0..verbosity.min(2) {
        restart.arg("-v");
    }
    let status = restart
        .arg("restart")
        .status()
        .context("failed to restart the updated daemon")?;
    if !status.success() {
        anyhow::bail!("updated binary could not restart the daemon");
    }
    Ok(())
}

fn latest_release_version() -> Result<String> {
    if let Ok(version) = std::env::var("NIRI_XMB_LATEST_VERSION") {
        let version = version.trim();
        if !version.is_empty() {
            return Ok(version.to_string());
        }
    }

    let output = ProcessCommand::new("curl")
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--output",
            "/dev/null",
            "--write-out",
            "%{url_effective}",
            "https://github.com/amarinne/niri-xmb/releases/latest",
        ])
        .output()
        .context("failed to run curl; install curl before updating")?;
    if !output.status.success() {
        anyhow::bail!("failed to check the latest niri-xmb release");
    }
    let url = String::from_utf8(output.stdout).context("latest release URL was not UTF-8")?;
    let version = url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|version| !version.is_empty())
        .context("latest release URL had no version tag")?;
    Ok(version.to_string())
}

struct PrivateTempDir {
    path: PathBuf,
}

impl PrivateTempDir {
    fn new(prefix: &str) -> Result<Self> {
        let base = niri_xmb::paths::runtime_dir()
            .filter(|dir| dir.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        Self::new_in(&base, prefix)
    }

    fn new_in(base: &Path, prefix: &str) -> Result<Self> {
        let template_path = base.join(format!("{prefix}.XXXXXX"));
        let template = CString::new(template_path.as_os_str().as_bytes())
            .context("temporary directory path contains an interior NUL byte")?;
        let mut bytes = template.into_bytes_with_nul();
        let created = unsafe { libc::mkdtemp(bytes.as_mut_ptr().cast::<libc::c_char>()) };
        if created.is_null() {
            return Err(std::io::Error::last_os_error()).with_context(|| {
                format!(
                    "failed to create private temporary directory in {}",
                    base.display()
                )
            });
        }
        bytes.pop();
        Ok(Self {
            path: PathBuf::from(OsString::from_vec(bytes)),
        })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PrivateTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn normalized_version(version: &str) -> &str {
    version.trim().strip_prefix('v').unwrap_or(version.trim())
}

fn release_tag(version: &str) -> String {
    format!("v{}", normalized_version(version))
}

/// What `update` should do about a requested target version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpdatePlan {
    /// The target is the version already running; nothing to install.
    AlreadyCurrent,
    /// The target is newer than the running binary.
    Upgrade,
    /// The target is older, and the user asked for it explicitly.
    ForcedDowngrade,
}

/// Order the running version against a requested release tag. Refuses to
/// go backwards unless `force` is set, so a mistyped `--version` cannot
/// silently replace a newer build with an older one.
fn plan_update(current: &str, target: &str, force: bool) -> Result<UpdatePlan> {
    let running = semver::Version::parse(normalized_version(current))
        .with_context(|| format!("could not parse the running version {current:?}"))?;
    let requested = semver::Version::parse(normalized_version(target))
        .with_context(|| format!("could not parse the requested version {target:?}"))?;
    match requested.cmp(&running) {
        Ordering::Equal => Ok(UpdatePlan::AlreadyCurrent),
        Ordering::Greater => Ok(UpdatePlan::Upgrade),
        Ordering::Less if force => Ok(UpdatePlan::ForcedDowngrade),
        Ordering::Less => anyhow::bail!(
            "refusing to install {} over the running {}; pass --force to downgrade",
            normalized_version(target),
            normalized_version(current)
        ),
    }
}

fn confirmation_is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Wait for the control socket to enter the requested state. When waiting for
/// startup, return the first healthy status response. When waiting for
/// shutdown, wait until both status stops answering and the daemon releases its
/// socket and instance lock.
fn wait_for_daemon(running: bool, timeout: Duration) -> Option<String> {
    wait_for_daemon_at(&ipc::socket_path(), running, timeout, daemon_status)
}

fn wait_for_daemon_at(
    socket_path: &Path,
    running: bool,
    timeout: Duration,
    mut status_probe: impl FnMut() -> Option<String>,
) -> Option<String> {
    let deadline = Instant::now() + timeout;
    loop {
        let status = status_probe();
        if running {
            if status.is_some() {
                return status;
            }
        } else if status.is_none() && ipc::daemon_ownership_released(socket_path) {
            return Some(String::new());
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn daemon_status() -> Option<String> {
    ipc::send(ControlCommand::Status)
        .ok()
        .filter(|response| !response.trim_start().starts_with("error:"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_check_and_json_are_cli_subcommands() {
        assert!(matches!(
            Cli::try_parse_from(["niri-xmb", "config-check"])
                .unwrap()
                .command,
            Some(Command::ConfigCheck)
        ));
        assert!(matches!(
            Cli::try_parse_from(["niri-xmb", "config-json"])
                .unwrap()
                .command,
            Some(Command::ConfigJson)
        ));
    }

    #[test]
    fn gui_is_available_as_a_cli_subcommand() {
        let cli = Cli::try_parse_from(["niri-xmb", "gui"]).unwrap();
        assert!(matches!(cli.command, Some(Command::Gui)));

        let cli =
            Cli::try_parse_from(["niri-xmb", "gui", "--config", "/tmp/niri-xmb.toml"]).unwrap();
        assert!(matches!(cli.command, Some(Command::Gui)));
        assert_eq!(cli.config, Some(PathBuf::from("/tmp/niri-xmb.toml")));
    }

    #[test]
    fn restart_is_available_as_a_cli_subcommand() {
        let cli = Cli::try_parse_from(["niri-xmb", "restart"]).unwrap();
        assert!(matches!(cli.command, Some(Command::Restart)));
    }

    #[test]
    fn restart_uses_the_active_user_unit_instead_of_spawning_through_niri() {
        assert_eq!(restart_target(true), RestartTarget::UserUnit);
        assert_eq!(restart_target(false), RestartTarget::Niri);
        assert_eq!(SYSTEMD_UNIT, "niri-xmb.service");
    }

    #[test]
    fn update_parses_version_restart_policy_and_confirmation() {
        let cli = Cli::try_parse_from([
            "niri-xmb",
            "update",
            "--version",
            "v0.2.0",
            "--no-restart",
            "--yes",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Update {
                version: Some(ref version),
                no_restart: true,
                yes: true,
                force: false,
            }) if version == "v0.2.0"
        ));
    }

    #[test]
    fn update_version_comparison_accepts_v_prefix() {
        assert_eq!(
            plan_update("0.1.2", "v0.1.2", false).unwrap(),
            UpdatePlan::AlreadyCurrent
        );
        assert_eq!(
            plan_update("0.1.2", "0.1.2", false).unwrap(),
            UpdatePlan::AlreadyCurrent
        );
        assert_eq!(
            plan_update("0.1.1", "v0.1.2", false).unwrap(),
            UpdatePlan::Upgrade
        );
        assert_eq!(release_tag(" 0.3.1 \n"), "v0.3.1");
        assert_eq!(release_tag("  v0.3.1  "), "v0.3.1");
    }

    #[test]
    fn private_temp_dir_is_owner_only_and_cleans_up_on_drop() {
        use std::os::unix::fs::PermissionsExt;

        let base = std::env::temp_dir();
        let path = {
            let dir = PrivateTempDir::new_in(&base, "niri-xmb-test").unwrap();
            let path = dir.path().to_path_buf();
            let mode = std::fs::symlink_metadata(&path)
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700, "updater temp dir must be 0700");
            std::fs::write(path.join("setup.sh"), "#!/bin/sh\n").unwrap();
            path
        };
        assert!(
            !path.exists(),
            "private temp dir and downloaded script must be removed on drop"
        );
    }

    #[test]
    fn update_refuses_downgrade() {
        let error = plan_update("0.1.2", "v0.1.1", false)
            .unwrap_err()
            .to_string();
        assert!(error.contains("--force"), "unexpected error: {error}");
        assert_eq!(
            plan_update("0.1.2", "v0.1.1", true).unwrap(),
            UpdatePlan::ForcedDowngrade
        );
        // Ordering is numeric, not lexicographic: 0.1.10 is newer than 0.1.9.
        assert_eq!(
            plan_update("0.1.9", "v0.1.10", false).unwrap(),
            UpdatePlan::Upgrade
        );
        assert!(plan_update("0.1.2", "not-a-version", false).is_err());
    }

    #[test]
    fn update_confirmation_accepts_only_explicit_yes() {
        assert!(confirmation_is_yes("y"));
        assert!(confirmation_is_yes(" YES \n"));
        assert!(!confirmation_is_yes(""));
        assert!(!confirmation_is_yes("no"));
    }

    #[test]
    fn verbosity_count_maps_to_log_filters() {
        assert_eq!(log_filter(0), "niri_xmb=info");
        assert_eq!(log_filter(1), "niri_xmb=debug");
        assert_eq!(log_filter(2), "niri_xmb=trace");
        assert_eq!(log_filter(9), "niri_xmb=trace");
    }

    #[test]
    fn only_a_non_empty_rust_log_overrides_verbosity() {
        assert_eq!(effective_rust_log(Some("trace")), Some("trace".into()));
        assert_eq!(
            effective_rust_log(Some("  niri_xmb=debug  ")),
            Some("niri_xmb=debug".into())
        );
        assert_eq!(effective_rust_log(None), None);
        assert_eq!(effective_rust_log(Some("")), None);
        assert_eq!(effective_rust_log(Some("   ")), None);
    }

    #[test]
    fn cli_parses_repeated_verbosity_before_and_after_the_subcommand() {
        let cli = Cli::try_parse_from(["niri-xmb", "-vv", "restart"]).unwrap();
        assert_eq!(cli.verbose, 2);
        let cli = Cli::try_parse_from(["niri-xmb", "restart", "-v"]).unwrap();
        assert_eq!(cli.verbose, 1);
        let cli = Cli::try_parse_from(["niri-xmb"]).unwrap();
        assert_eq!(cli.verbose, 0);
    }

    #[test]
    fn restart_arguments_carry_config_and_verbosity_to_the_daemon() {
        let path = std::path::Path::new("/tmp/niri-xmb.toml");
        assert_eq!(
            daemon_spawn_args(path, 0),
            vec!["--config", "/tmp/niri-xmb.toml", "daemon"]
        );
        assert_eq!(
            daemon_spawn_args(path, 1),
            vec!["--config", "/tmp/niri-xmb.toml", "-v", "daemon"]
        );
        // Levels past trace collapse so a long flag chain cannot grow the
        // spawned command line without bound.
        assert_eq!(
            daemon_spawn_args(path, 7),
            vec!["--config", "/tmp/niri-xmb.toml", "-v", "-v", "daemon"]
        );
    }

    #[test]
    fn drop_cli_accepts_negative_cursor_coordinates_and_fraction() {
        let cli = Cli::try_parse_from([
            "niri-xmb",
            "drop",
            "--source-window-id",
            "11",
            "--target-workspace-id",
            "22",
            "--fraction",
            "-0.25",
            "--cursor-x",
            "-1920.5",
            "--cursor-y",
            "-42.25",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Drop {
                source_window_id: 11,
                target_workspace_id: 22,
                target_window_id: None,
                fraction,
                cursor_x: Some(x),
                cursor_y: Some(y),
            }) if (fraction + 0.25).abs() < 1e-6
                && (x + 1920.5).abs() < 1e-6
                && (y + 42.25).abs() < 1e-6
        ));
    }

    #[test]
    fn parse_unit_exec_start_config_handles_flag_forms_and_defaults() {
        let default_unit = "{ path=/home/ez/.local/bin/niri-xmb ; argv[]=/home/ez/.local/bin/niri-xmb daemon ; ignore_errors=no ; }";
        assert_eq!(parse_unit_exec_start_config(default_unit), None);

        let separate = "{ path=/usr/bin/niri-xmb ; argv[]=/usr/bin/niri-xmb --config /etc/niri-xmb/prod.toml daemon ; ignore_errors=no ; }";
        assert_eq!(
            parse_unit_exec_start_config(separate),
            Some(PathBuf::from("/etc/niri-xmb/prod.toml"))
        );

        let equals = "{ path=/usr/bin/niri-xmb ; argv[]=/usr/bin/niri-xmb --config=/etc/niri-xmb/alt.toml -v daemon ; ignore_errors=no ; }";
        assert_eq!(
            parse_unit_exec_start_config(equals),
            Some(PathBuf::from("/etc/niri-xmb/alt.toml"))
        );

        let quoted = "{ path=/usr/bin/niri-xmb ; argv[]=/usr/bin/niri-xmb --config \"/tmp/my config.toml\" daemon ; ignore_errors=no ; }";
        assert_eq!(
            parse_unit_exec_start_config(quoted),
            Some(PathBuf::from("/tmp/my config.toml"))
        );
    }

    #[test]
    fn user_unit_restart_rejects_mismatched_explicit_config_path() {
        let unit_cfg = PathBuf::from("/tmp/unit-config.toml");
        let other_cfg = PathBuf::from("/tmp/other-config.toml");

        assert!(validate_user_unit_config_match(None, &unit_cfg).is_ok());
        assert!(validate_user_unit_config_match(Some(&unit_cfg), &unit_cfg).is_ok());

        let err = validate_user_unit_config_match(Some(&other_cfg), &unit_cfg)
            .expect_err("different explicit config path must fail");
        let message = format!("{err:#}");
        assert!(message.contains("config validation failed"), "{message}");
        assert!(message.contains("/tmp/other-config.toml"), "{message}");
        assert!(message.contains("/tmp/unit-config.toml"), "{message}");
    }

    #[test]
    fn control_error_reply_returns_control_rejected_error() {
        assert!(check_control_reply("ok\n").is_ok());
        assert!(check_control_reply("{\"visible\":true}\n").is_ok());

        for reply in ["error: unknown window\n", "  error: drop rejected\n"] {
            let err = check_control_reply(reply).expect_err("error reply must fail");
            assert!(
                err.is::<ControlRejectedError>(),
                "expected ControlRejectedError, got {err:?}"
            );
        }
    }

    #[test]
    fn wait_for_daemon_shutdown_waits_for_instance_lock_release() {
        let dir = PrivateTempDir::new_in(&std::env::temp_dir(), "niri-xmb-wait").unwrap();
        let socket = dir.path().join("niri-xmb.sock");
        let lock = ipc::lock_instance(&socket).unwrap();

        // Even when status fails, a held instance lock means the old daemon is still tearing down.
        assert_eq!(
            wait_for_daemon_at(&socket, false, Duration::from_millis(60), || None),
            None
        );

        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            drop(lock);
        });
        assert_eq!(
            wait_for_daemon_at(&socket, false, Duration::from_secs(1), || None),
            Some(String::new())
        );
        releaser.join().unwrap();
    }

    #[test]
    fn init_and_init_config_cli_flags_parse() {
        let cli = Cli::try_parse_from(["niri-xmb", "init"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Init {
                force: false,
                no_bars: false,
                gamepad: false,
            })
        ));

        let cli =
            Cli::try_parse_from(["niri-xmb", "init", "--force", "--no-bars", "--gamepad"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Init {
                force: true,
                no_bars: true,
                gamepad: true,
            })
        ));

        let cli = Cli::try_parse_from(["niri-xmb", "init", "--bars-disabled"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Init {
                force: false,
                no_bars: true,
                gamepad: false,
            })
        ));

        let cli =
            Cli::try_parse_from(["niri-xmb", "--config", "/tmp/x.toml", "--init-config"]).unwrap();
        assert!(cli.init_config);
        assert!(cli.command.is_none());
        assert_eq!(cli.config, Some(PathBuf::from("/tmp/x.toml")));
    }

    #[test]
    fn parse_niri_outputs_json_filters_disabled_and_sorts_active() {
        let raw = r#"{
            "HDMI-A-1": { "name": "HDMI-A-1", "logical": { "x": 1920, "y": 0 } },
            "DP-1": { "name": "DP-1", "logical": { "x": 0, "y": 0 } },
            "DP-2": { "name": "DP-2", "logical": null }
        }"#;
        assert_eq!(parse_niri_outputs_json(raw), vec!["DP-1", "HDMI-A-1"]);
        assert!(parse_niri_outputs_json("not json").is_empty());
    }

    #[test]
    fn starter_config_variants_parse_and_respect_flags_and_outputs() {
        let default_text = render_starter_config(true, false, &[]);
        assert!(default_text.contains("output = \"DP-1\""));
        assert!(default_text.contains("# [gamepad]"));
        let default_cfg = Config::from_toml_str(&default_text, Path::new(".")).unwrap();
        assert_eq!(
            serde_json::to_value(&default_cfg).unwrap(),
            serde_json::to_value(Config::default()).unwrap()
        );

        let noctalia_gamepad =
            render_starter_config(false, true, &["DP-3".to_string(), "eDP-1".to_string()]);
        assert!(noctalia_gamepad.contains("output = \"DP-3\""));
        assert!(noctalia_gamepad.contains("output = \"eDP-1\""));
        assert!(!noctalia_gamepad.contains("output = \"DP-1\""));
        let parsed = Config::from_toml_str(&noctalia_gamepad, Path::new(".")).unwrap();
        assert!(!parsed.bars_enabled);
        assert!(parsed.gamepad.enabled);
    }

    #[test]
    fn init_config_file_protects_existing_files_unless_forced() {
        let dir = PrivateTempDir::new_in(&std::env::temp_dir(), "niri-xmb-init").unwrap();
        let path = dir.path().join("nested").join("config.toml");

        init_config_file(
            &path,
            InitOptions {
                force: false,
                bars_enabled: true,
                gamepad: false,
                allow_existing: false,
            },
            &["DP-2".to_string()],
        )
        .unwrap();
        let created = std::fs::read_to_string(&path).unwrap();
        assert!(created.contains("bars_enabled = true"));
        assert!(created.contains("output = \"DP-2\""));

        // `init` without --force refuses to overwrite.
        let err = init_config_file(
            &path,
            InitOptions {
                force: false,
                bars_enabled: false,
                gamepad: true,
                allow_existing: false,
            },
            &[],
        )
        .unwrap_err();
        assert!(err.to_string().contains("--force"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), created);

        // `--init-config` (allow_existing = true) keeps the existing file without failing.
        init_config_file(
            &path,
            InitOptions {
                force: false,
                bars_enabled: false,
                gamepad: true,
                allow_existing: true,
            },
            &[],
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), created);

        // `init --force` overwrites cleanly.
        init_config_file(
            &path,
            InitOptions {
                force: true,
                bars_enabled: false,
                gamepad: true,
                allow_existing: false,
            },
            &[],
        )
        .unwrap();
        let overwritten = std::fs::read_to_string(&path).unwrap();
        assert!(overwritten.contains("bars_enabled = false"));
        assert!(overwritten.contains("[gamepad]\nenabled = true"));
    }

    #[test]
    fn help_orders_primary_commands_and_hides_internal_commands() {
        use clap::CommandFactory;

        let help = Cli::command().render_help().to_string();
        let commands_section = help
            .split("Commands:")
            .nth(1)
            .expect("help lists Commands section");

        let primary = [
            "daemon",
            "toggle",
            "status",
            "init",
            "config-check",
            "restart",
            "gui",
            "update",
            "controller",
            "snapshot",
            "quit",
        ];
        let mut last_pos = 0;
        for name in primary {
            let needle = format!("\n  {name}");
            let pos = commands_section
                .find(&needle)
                .unwrap_or_else(|| panic!("missing primary command {name:?} in help:\n{help}"));
            assert!(
                pos >= last_pos,
                "command {name:?} appeared out of order in help:\n{help}"
            );
            last_pos = pos;
        }

        for hidden in [
            "drop",
            "cycle-window",
            "cycle-workspace",
            "focus-window",
            "focus-workspace",
            "subscribe",
            "print-default-config",
            "config-json",
            "show",
            "hide",
            "gamepad",
        ] {
            let needle = format!("\n  {hidden} ");
            assert!(
                !commands_section.contains(&needle)
                    && !commands_section.contains(&format!("\n  {hidden}\n")),
                "internal command {hidden:?} must be hidden from top-level --help:\n{help}"
            );
        }

        // Hidden commands remain 100% functional.
        for args in [
            vec!["niri-xmb", "show"],
            vec!["niri-xmb", "hide"],
            vec!["niri-xmb", "subscribe"],
            vec!["niri-xmb", "print-default-config"],
            vec!["niri-xmb", "config-json"],
            vec!["niri-xmb", "focus-window", "--window-id", "1"],
            vec!["niri-xmb", "focus-workspace", "--workspace-id", "1"],
            vec![
                "niri-xmb",
                "cycle-window",
                "--output",
                "DP-1",
                "--delta",
                "1",
            ],
            vec![
                "niri-xmb",
                "cycle-workspace",
                "--output",
                "DP-1",
                "--delta",
                "-1",
            ],
            vec![
                "niri-xmb",
                "drop",
                "--source-window-id",
                "1",
                "--target-workspace-id",
                "2",
            ],
            vec!["niri-xmb", "gamepad", "default-controls", "status"],
        ] {
            Cli::try_parse_from(&args)
                .unwrap_or_else(|err| panic!("hidden command {args:?} failed to parse: {err}"));
        }
    }

    #[test]
    fn config_check_distinguishes_existing_and_missing_files() {
        let dir = PrivateTempDir::new_in(&std::env::temp_dir(), "niri-xmb-check").unwrap();
        let missing = dir.path().join("absent.toml");
        let msg = config_check_message(&missing).unwrap();
        assert_eq!(
            msg,
            format!(
                "config valid (using built-in defaults; no file at {})",
                missing.display()
            )
        );

        let present = dir.path().join("present.toml");
        std::fs::write(&present, "bars_enabled = false\n").unwrap();
        let msg = config_check_message(&present).unwrap();
        assert_eq!(msg, format!("config valid: {}", present.display()));

        let invalid = dir.path().join("invalid.toml");
        std::fs::write(&invalid, "bar_enabled = false\n").unwrap();
        assert!(config_check_message(&invalid).is_err());
    }

    #[test]
    fn control_error_appends_start_hint_only_when_daemon_is_not_running() {
        let down = annotate_control_error(anyhow::anyhow!(
            "niri-xmb daemon is not running (/run/user/1000/niri-xmb.sock)"
        ));
        let msg = down.to_string();
        assert!(msg.contains("daemon is not running"), "{msg}");
        assert!(msg.contains(DAEMON_START_HINT), "{msg}");

        let other = annotate_control_error(anyhow::anyhow!("--output must be non-empty"));
        assert_eq!(other.to_string(), "--output must be non-empty");
    }

    #[test]
    fn resolve_studio_binary_requires_sibling_or_override_without_path_fallback() {
        let dir = PrivateTempDir::new_in(&std::env::temp_dir(), "niri-xmb-gui").unwrap();
        let exe = dir.path().join("niri-xmb");
        std::fs::write(&exe, "").unwrap();

        // Missing sibling returns clear install error (no PATH fallback).
        let err = resolve_studio_binary(&exe, None).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains(STUDIO_INSTALL_HINT), "{msg}");

        // Env override resolves explicit binary and errors on missing path.
        let missing_override = dir.path().join("no-such-studio");
        assert!(resolve_studio_binary(&exe, Some(missing_override.as_os_str())).is_err());

        let custom = dir.path().join("custom-studio");
        std::fs::write(&custom, "").unwrap();
        assert_eq!(
            resolve_studio_binary(&exe, Some(custom.as_os_str())).unwrap(),
            custom
        );

        // Release layout `bin/niri-xmb-config-studio` works.
        let bin_dir = dir.path().join("bin");
        std::fs::create_dir(&bin_dir).unwrap();
        let bin_studio = bin_dir.join(STUDIO_BINARY_NAME);
        std::fs::write(&bin_studio, "").unwrap();
        assert_eq!(resolve_studio_binary(&exe, None).unwrap(), bin_studio);

        // Direct sibling next to `niri-xmb` takes precedence.
        let sibling = dir.path().join(STUDIO_BINARY_NAME);
        std::fs::write(&sibling, "").unwrap();
        assert_eq!(resolve_studio_binary(&exe, None).unwrap(), sibling);
    }
}

#[cfg(test)]
mod controller_studio_cli_tests {
    use super::*;
    #[test]
    fn default_controls_cli_accepts_only_on_off_status() {
        for value in ["on", "off", "status"] {
            assert!(
                Cli::try_parse_from(["niri-xmb", "gamepad", "default-controls", value]).is_ok()
            );
        }
        for args in [
            vec!["niri-xmb", "gamepad", "default-controls"],
            vec!["niri-xmb", "gamepad", "default-controls", "yes"],
        ] {
            assert!(Cli::try_parse_from(args).is_err());
        }
    }
}
