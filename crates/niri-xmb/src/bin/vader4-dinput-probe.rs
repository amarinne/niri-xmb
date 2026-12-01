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
use std::os::unix::fs::FileTypeExt;
use std::process::ExitCode;

const MAX_REPORT_READ: usize = 64;

fn read_packet<R: Read>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut buf = [0u8; MAX_REPORT_READ];
    loop {
        match reader.read(&mut buf) {
            Ok(n) => return Ok(buf[..n].to_vec()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}

fn read_stream_bounded<R: Read>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    reader
        .take((MAX_REPORT_READ + 1) as u64)
        .read_to_end(&mut buf)?;
    Ok(buf)
}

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

    let report = if path == "-" {
        read_stream_bounded(&mut io::stdin())
    } else {
        let mut file = File::open(&path).map_err(|error| format!("{path}: {error}"))?;
        let is_char_device = file
            .metadata()
            .map(|meta| meta.file_type().is_char_device())
            .unwrap_or(false);
        if is_char_device {
            read_packet(&mut file)
        } else {
            read_stream_bounded(&mut file)
        }
    }
    .map_err(|error| format!("{path}: {error}"))?;

    let state = Vader4State::parse(&report).map_err(|error| format!("{path}: {error}"))?;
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

    struct PacketReader {
        packets: std::collections::VecDeque<Vec<u8>>,
    }

    impl Read for PacketReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let Some(packet) = self.packets.pop_front() else {
                return Ok(0);
            };
            let n = packet.len().min(buf.len());
            buf[..n].copy_from_slice(&packet[..n]);
            Ok(n)
        }
    }

    fn valid_report() -> [u8; VADER4_DINPUT_REPORT_LEN] {
        let mut report = [0u8; VADER4_DINPUT_REPORT_LEN];
        report[0] = 0x04;
        report[1] = 0xfe;
        report
    }

    #[test]
    fn packet_read_does_not_coalesce_short_reports_or_truncate_oversized() {
        // Two 16-byte packets must never be stitched into one 32-byte report.
        let mut short_reader = PacketReader {
            packets: std::collections::VecDeque::from([vec![0x04; 16], vec![0xfe; 16]]),
        };
        let short = read_packet(&mut short_reader).unwrap();
        assert_eq!(short.len(), 16);
        assert!(Vader4State::parse(&short).is_err());

        // An oversized 40-byte HID report is read intact and rejected as wrong length.
        let mut oversized_reader = PacketReader {
            packets: std::collections::VecDeque::from([vec![0x04; 40]]),
        };
        let oversized = read_packet(&mut oversized_reader).unwrap();
        assert_eq!(oversized.len(), 40);
        assert!(Vader4State::parse(&oversized).is_err());

        // A valid 32-byte packet parses cleanly.
        let mut ok_reader = PacketReader {
            packets: std::collections::VecDeque::from([valid_report().to_vec()]),
        };
        let ok = read_packet(&mut ok_reader).unwrap();
        assert_eq!(ok.len(), VADER4_DINPUT_REPORT_LEN);
        assert!(Vader4State::parse(&ok).is_ok());
    }

    #[test]
    fn fixture_mode_accepts_exact_length_and_rejects_short_or_oversized() {
        let root =
            std::env::temp_dir().join(format!("niri-xmb-vader4-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let exact = root.join("exact.bin");
        std::fs::write(&exact, valid_report()).unwrap();
        assert!(run_args(args(&["probe", &exact.display().to_string()])).is_ok());

        let short = root.join("short.bin");
        std::fs::write(&short, &valid_report()[..20]).unwrap();
        let short_err = run_args(args(&["probe", &short.display().to_string()]))
            .unwrap_err()
            .to_string();
        assert!(short_err.contains("20"), "{short_err}");

        let oversized = root.join("oversized.bin");
        let mut extra = valid_report().to_vec();
        extra.push(0x99);
        std::fs::write(&oversized, extra).unwrap();
        let oversized_err = run_args(args(&["probe", &oversized.display().to_string()]))
            .unwrap_err()
            .to_string();
        assert!(oversized_err.contains("33"), "{oversized_err}");

        let _ = std::fs::remove_dir_all(&root);
    }
}
