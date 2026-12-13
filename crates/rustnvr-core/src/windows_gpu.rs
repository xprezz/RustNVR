//! Windows graphics adapter discovery via `Win32_VideoController` (CIM).
//!
//! Shared between `rustnvr-api` (system GPU list) and `rustnvr-ai` (Intel
//! graphics chip detection for OpenVINO), queried once per process and
//! cached so periodic system sampling never spawns PowerShell repeatedly.

#[cfg(windows)]
use std::sync::OnceLock;

/// One display adapter reported by Windows (`Win32_VideoController`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsGpu {
    /// Plug-and-Play device identifier (e.g. `PCI\VEN_8086&DEV_4680&...`).
    pub pnp_id: String,
    /// PCI vendor identifier (`0x8086` for Intel, `0x10de` for NVIDIA,
    /// `0x1002` for AMD), if present in `pnp_id`.
    pub vendor_id: Option<u16>,
    /// PCI device identifier, if present in `pnp_id`.
    pub device_id: Option<u16>,
    /// Human-readable adapter name (`Intel(R) UHD Graphics 770`…).
    pub name: String,
    /// Installed driver version, if reported.
    pub driver_version: Option<String>,
    /// Whether Windows reports the adapter as healthy (`Status == "OK"`).
    pub ok: bool,
}

/// Graphics adapters seen on this Windows machine (queried once and cached).
#[cfg(windows)]
pub fn gpus() -> &'static [WindowsGpu] {
    static CACHE: OnceLock<Vec<WindowsGpu>> = OnceLock::new();
    CACHE.get_or_init(query_gpus)
}

#[cfg(windows)]
fn query_gpus() -> Vec<WindowsGpu> {
    use std::os::windows::process::CommandExt as _;
    use std::process::Stdio;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const SCRIPT: &str = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
        Get-CimInstance Win32_VideoController | ForEach-Object { \
            (($_.PNPDeviceID, $_.Name, $_.DriverVersion, $_.Status) | \
             ForEach-Object { ($_ -replace '[\\t\\r\\n]', ' ') }) -join [char]9 \
        }";

    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    match output {
        Ok(out) if out.status.success() => {
            parse_video_controllers(&String::from_utf8_lossy(&out.stdout))
        }
        _ => Vec::new(),
    }
}

/// Extracts a 16-bit hex value following `prefix` (case-insensitive) in a
/// Windows PnP device identifier (`PCI\VEN_8086&DEV_4680&...`).
fn parse_pnp_hex(pnp_id: &str, prefix: &str) -> Option<u16> {
    let upper = pnp_id.to_ascii_uppercase();
    let start = upper.find(prefix)? + prefix.len();
    let hex = upper.get(start..start + 4)?;
    u16::from_str_radix(hex, 16).ok()
}

/// Parses tab-separated `PNPDeviceID\tName\tDriverVersion\tStatus` lines
/// produced by the `Win32_VideoController` query.
pub fn parse_video_controllers(output: &str) -> Vec<WindowsGpu> {
    let mut gpus = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.trim().is_empty() {
            continue;
        }
        let mut parts = trimmed.split('\t');
        let pnp_id = parts.next().unwrap_or("").trim().to_owned();
        let name = parts.next().unwrap_or("").trim().to_owned();
        let driver = parts.next().unwrap_or("").trim();
        let status = parts.next().unwrap_or("").trim();
        if pnp_id.is_empty() && name.is_empty() {
            continue;
        }
        let vendor_id = parse_pnp_hex(&pnp_id, "VEN_");
        let device_id = parse_pnp_hex(&pnp_id, "DEV_");
        let driver_version = (!driver.is_empty()).then(|| driver.to_owned());
        let ok = status.is_empty() || status.eq_ignore_ascii_case("ok");
        gpus.push(WindowsGpu {
            pnp_id,
            vendor_id,
            device_id,
            name,
            driver_version,
            ok,
        });
    }
    gpus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_video_controllers_and_pci_ids() {
        let sample = "\
ROOT\\DISPLAY\\0000\tParsec Virtual Display Adapter\t0.45.0.0\tOK\r\n\
PCI\\VEN_8086&DEV_4680&SUBSYS_86941043&REV_0C\\3&11583659&0&10\tIntel(R) UHD Graphics 770\t32.0.101.5590\tOK\n\
PCI\\VEN_10DE&DEV_2684&SUBSYS_89321043&REV_A1\\4&D0BDF66&0&0009\tNVIDIA GeForce RTX 4090\t32.0.16.2101\tOK\n\
PCI\\VEN_1002&DEV_164E&SUBSYS_D0001458&REV_CB\\4&16012499&0&0041\tAMD Radeon(TM) Graphics\t32.0.21036.18\tError\n";
        let list = parse_video_controllers(sample);
        assert_eq!(list.len(), 4);

        assert_eq!(list[0].vendor_id, None);
        assert_eq!(list[0].device_id, None);
        assert_eq!(list[0].name, "Parsec Virtual Display Adapter");
        assert!(list[0].ok);

        assert_eq!(list[1].vendor_id, Some(0x8086));
        assert_eq!(list[1].device_id, Some(0x4680));
        assert_eq!(list[1].name, "Intel(R) UHD Graphics 770");
        assert_eq!(list[1].driver_version.as_deref(), Some("32.0.101.5590"));
        assert!(list[1].ok);

        assert_eq!(list[2].vendor_id, Some(0x10de));
        assert_eq!(list[2].device_id, Some(0x2684));
        assert!(list[2].ok);

        assert_eq!(list[3].vendor_id, Some(0x1002));
        assert_eq!(list[3].device_id, Some(0x164e));
        assert!(!list[3].ok);
    }

    #[cfg(windows)]
    #[test]
    fn discovers_local_windows_gpus() {
        // Smoke test on Windows: query runs without panicking and parses cleanly.
        let list = gpus();
        for g in list {
            assert!(!g.name.is_empty() || !g.pnp_id.is_empty());
        }
    }
}
