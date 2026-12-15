#![forbid(unsafe_code)]
//! SigmaOS-scanner-backend — SANE scanner CLI.
//!
//! Commands:
//!   list                          — enumerate devices (scanimage -L)
//!   scan <device-uri> <out-path> [--res DPI] [--format FMT]
//!   formats                       — list supported output formats

use std::process::ExitCode;
use std::time::Duration;

use scanner_backend::{list_devices, scan, ScanFormat, ScanOptions};

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("sigmaos-scanner-backend: {msg}");
    ExitCode::FAILURE
}

const USAGE: &str = "usage: sigmaos-scanner-backend <command>\n\
         \n\
         commands:\n\
         \x20 list\n\
         \x20 scan <device-uri> <output> [--res DPI] [--format pnm|tiff|png|jpeg|pdf]\n\
         \x20 formats";

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2);
}

fn help() -> ! {
    println!("{USAGE}");
    std::process::exit(0);
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        help();
    }
    let Some((cmd, rest)) = args.split_first() else {
        usage();
    };
    match cmd.as_str() {
        "list" => match list_devices() {
            Ok(devs) => {
                if devs.is_empty() {
                    println!("no scanner devices found");
                }
                for d in &devs {
                    println!("{}\t{}", d.uri, d.description);
                }
                ExitCode::SUCCESS
            }
            Err(e) => fail(format!("scanimage -L failed: {e}")),
        },
        "formats" => {
            for f in [
                ScanFormat::Pnm,
                ScanFormat::Tiff,
                ScanFormat::Png,
                ScanFormat::Jpeg,
                ScanFormat::Pdf,
            ] {
                println!("{}", f.as_str());
            }
            ExitCode::SUCCESS
        }
        "scan" => {
            let (Some(device), Some(output)) = (rest.first(), rest.get(1)) else {
                return fail("usage: scan <device-uri> <output> [--res DPI] [--format FMT]");
            };
            let mut opts = ScanOptions {
                device: device.clone(),
                output: output.clone(),
                timeout: Duration::from_secs(600),
                ..Default::default()
            };
            let mut i = 2;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--res" | "--resolution" => {
                        let Some(v) = rest.get(i + 1).and_then(|s| s.parse().ok()) else {
                            return fail("scan: --res needs a DPI value");
                        };
                        opts.resolution = v;
                        i += 2;
                    }
                    "--format" => {
                        let Some(v) = rest.get(i + 1).and_then(|s| ScanFormat::parse(s)) else {
                            return fail("scan: --format needs pnm|tiff|png|jpeg|pdf");
                        };
                        opts.format = v;
                        i += 2;
                    }
                    other => return fail(format!("scan: unknown option {other}")),
                }
            }
            match scan(&opts) {
                Ok(path) => {
                    println!("scanned -> {path}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(format!("scan failed: {e}")),
            }
        }
        _ => usage(),
    }
}
