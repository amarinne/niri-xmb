//! Scoped probe for the Vader 4 DInput report spike.
//!
//! This binary deliberately does not start the gamepad service, grab a device,
//! create a virtual gamepad, or touch navi state. It reads one 32-byte report
//! from a fixture or hidraw node and prints the decoded state.

use niri_xmb::dinput::{
    VADER4_DINPUT_PID, VADER4_DINPUT_REPORT_LEN, VADER4_DINPUT_VID, Vader4State,
};
use std::env;
use std::fs::File;
use std::io::{self, Read};
use std::process::ExitCode;

fn usage(program: &str) -> String {
    format!(
        "usage: {program} <fixture.bin|/dev/hidrawN|->\n\
         reads one {VADER4_DINPUT_REPORT_LEN}-byte Vader 4 DInput report (- reads stdin)\n\
         device IDs: {VADER4_DINPUT_VID:04x}:{VADER4_DINPUT_PID:04x}, report 0x04"
    )
}

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help(String),
    Probe(String),
}

fn parse_args<I>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = String>,
{
    let mut args = args.into_iter();
    let program = args.next().unwrap_or_else(|| "vader4-dinput-probe".into());
    let Some(path) = args.next() else {
        return Err(usage(&program));
    };
    if args.next().is_some() {
        return Err(usage(&program));
    }
    if path == "-h" || path == "--help" {
        return Ok(Command::Help(usage(&program)));
    }
    Ok(Command::Probe(path))
}

fn run_args<I>(args: I) -> Result<(), Box<dyn std::error::Error>>
where
    I: IntoIterator<Item = String>,
{
    let path = match parse_args(args) {
        Ok(Command::Help(text)) => {
            println!("{text}");
            return Ok(());
        }
        Ok(Command::Probe(path)) => path,
        Err(text) => return Err(text.into()),
    };

    let mut file = if path == "-" {
        Box::new(io::stdin()) as Box<dyn Read>
    } else {
        Box::new(File::open(&path).map_err(|error| format!("{path}: {error}"))?) as Box<dyn Read>
    };
    let mut report = [0u8; VADER4_DINPUT_REPORT_LEN];
    file.read_exact(&mut report)
        .map_err(|error| format!("{path}: expected {VADER4_DINPUT_REPORT_LEN} bytes: {error}"))?;

    let state = Vader4State::parse(&report)?;
    println!("source: {path}");
    println!("device: {VADER4_DINPUT_VID:04x}:{VADER4_DINPUT_PID:04x}");
    println!("{}", serde_json::to_string_pretty(&state)?);
    Ok(())
}

fn main() -> ExitCode {
    match run_args(env::args()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn help_flags_succeed_and_list_stdin() {
        for flag in ["-h", "--help"] {
            let parsed = parse_args(args(&["probe", flag])).expect("help succeeds");
            let Command::Help(text) = parsed else {
                panic!("expected help command for {flag}");
            };
            assert!(text.contains("<fixture.bin|/dev/hidrawN|->"), "{text}");
            assert!(text.contains("stdin"), "{text}");
            assert!(run_args(args(&["probe", flag])).is_ok());
        }
    }

    #[test]
    fn missing_and_extra_args_fail_with_usage() {
        for bad in [
            args(&["probe"]),
            args(&["probe", "a", "b"]),
            args(&["probe", "--help", "extra"]),
            args(&["probe", "-h", "extra"]),
        ] {
            let err = parse_args(bad).unwrap_err();
            assert!(err.contains("<fixture.bin|/dev/hidrawN|->"), "{err}");
        }
    }

    #[test]
    fn single_path_or_stdin_parses_as_probe() {
        assert_eq!(
            parse_args(args(&["probe", "-"])),
            Ok(Command::Probe("-".to_string()))
        );
        assert_eq!(
            parse_args(args(&["probe", "/dev/hidraw0"])),
            Ok(Command::Probe("/dev/hidraw0".to_string()))
        );
    }
}
