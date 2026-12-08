#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-scanner-backend: SANE scanner backend.
//!
//! Real implementation: `scanimage` device discovery and image
//! acquisition, layered over the in-memory SANE-style model in
//! `sigmascanner`. Backend binary is `SIGMAOS_SCANIMAGE` or `scanimage`.

/// SANE-style scanner management module.
pub mod sigmascanner;

use std::io;
use std::process::{Command, Stdio};
use std::time::Duration;

/// A scanner device discovered via `scanimage -L`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannerDevice {
    /// Backend URI, e.g. `escl:https://192.168.1.91:443` or `airscan:e1:...`.
    pub uri: String,
    /// Human description from scanimage (vendor/model/type text).
    pub description: String,
}

/// Where the scanimage binary lives.
fn scanimage_bin() -> String {
    std::env::var("SIGMAOS_SCANIMAGE")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "scanimage".to_string())
}

/// Parse `scanimage -L` output:
/// `device \`URI' is a DESCRIPTION`
pub fn parse_device_list(out: &str) -> Vec<ScannerDevice> {
    let mut devs = Vec::new();
    for line in out.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("device `") else {
            continue;
        };
        let Some((uri, desc)) = rest.split_once("' is a ") else {
            continue;
        };
        devs.push(ScannerDevice {
            uri: uri.to_string(),
            description: desc.trim().to_string(),
        });
    }
    devs
}

/// Enumerate scanner devices via `scanimage -L`.
pub fn list_devices() -> io::Result<Vec<ScannerDevice>> {
    let out = Command::new(scanimage_bin())
        .arg("-L")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Ok(Vec::new());
    }
    Ok(parse_device_list(&String::from_utf8_lossy(&out.stdout)))
}

/// Output formats scanimage supports for `--format`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanFormat {
    Pnm,
    Tiff,
    Png,
    Jpeg,
    Pdf,
}

impl ScanFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pnm => "pnm",
            Self::Tiff => "tiff",
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Pdf => "pdf",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "pnm" => Some(Self::Pnm),
            "tiff" | "tif" => Some(Self::Tiff),
            "png" => Some(Self::Png),
            "jpeg" | "jpg" => Some(Self::Jpeg),
            "pdf" => Some(Self::Pdf),
            _ => None,
        }
    }
}

/// Options for one acquisition.
#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Device URI from `list_devices` (required).
    pub device: String,
    /// Output path scanimage writes to.
    pub output: String,
    /// DPI resolution (0 = device default).
    pub resolution: u32,
    /// Output format.
    pub format: ScanFormat,
    /// Acquisition timeout for the child process.
    pub timeout: Duration,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            device: String::new(),
            output: String::new(),
            resolution: 0,
            format: ScanFormat::Pnm,
            timeout: Duration::from_secs(300),
        }
    }
}

/// Run one scan. Returns the output path on success. Fails fast when the
/// device is empty or the binary is missing.
pub fn scan(opts: &ScanOptions) -> io::Result<String> {
    if opts.device.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "scan: empty device URI",
        ));
    }
    if opts.output.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "scan: empty output path",
        ));
    }
    let mut cmd = Command::new(scanimage_bin());
    cmd.arg(format!("--device-name={}", opts.device))
        .arg(format!("--format={}", opts.format.as_str()))
        .arg(&opts.output)
        .stdin(Stdio::null());
    if opts.resolution > 0 {
        cmd.arg(format!("--resolution={}", opts.resolution));
    }
    let mut child = cmd.spawn()?;
    // Bounded wait: scanimage has no timeout flag of its own.
    let deadline = std::time::Instant::now() + opts.timeout;
    loop {
        match child.try_wait()? {
            Some(status) => {
                if status.success() {
                    return Ok(opts.output.clone());
                }
                return Err(io::Error::other(format!("scanimage exited with {status}")));
            }
            None => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "scan timed out"));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_real_scanimage_output() {
        let out = "device `escl:https://192.168.1.91:443' is a Canon MF240 platen,adf scanner\n\
                   device `airscan:e1:Canon MF240' is a eSCL Canon MF240 ip=192.168.1.91\n\
                   some unrelated warning line\n";
        let devs = parse_device_list(out);
        assert_eq!(devs.len(), 2);
        assert_eq!(devs[0].uri, "escl:https://192.168.1.91:443");
        assert!(devs[0].description.contains("Canon MF240"));
        assert_eq!(devs[1].uri, "airscan:e1:Canon MF240");
    }

    #[test]
    fn format_parse() {
        assert_eq!(ScanFormat::parse("TIFF"), Some(ScanFormat::Tiff));
        assert_eq!(ScanFormat::parse("jpg"), Some(ScanFormat::Jpeg));
        assert_eq!(ScanFormat::parse("bogus"), None);
    }

    #[test]
    fn scan_rejects_empty_device() {
        let opts = ScanOptions {
            output: "/tmp/x.pnm".into(),
            ..Default::default()
        };
        assert!(scan(&opts).is_err());
    }

    #[test]
    fn list_devices_with_stub() {
        // Point SIGMAOS_SCANIMAGE at a stub that prints canned output.
        let dir = std::env::temp_dir().join(format!("sigscan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stub = dir.join("scanimage");
        std::fs::write(
            &stub,
            "#!/bin/sh\necho \"device \\`fake:scanner' is a Test Scanner 3000\"\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::env::set_var("SIGMAOS_SCANIMAGE", &stub);
        let devs = list_devices().unwrap();
        std::env::remove_var("SIGMAOS_SCANIMAGE");
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].uri, "fake:scanner");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
