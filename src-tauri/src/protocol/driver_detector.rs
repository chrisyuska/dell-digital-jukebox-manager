//! Whether this computer is set up to talk to the player, and (on Windows) installing the driver.
//!
//! The libnjb.dll the app loads is built against libusb-win32 on Windows, so the player must use
//! the libusb0 driver there: WinUSB or libusbK (what Zadig usually installs) won't work with it.

#[allow(unused_imports)]
use crate::protocol::dell_dj::{DjManager, FoundDevice, SUPPORTED_DEVICES};
#[allow(unused_imports)]
use crate::protocol::hidden_command;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DriverStatus {
    pub os: String,
    pub driver_installed: bool,
    pub device_present: bool,
    pub needs_action: bool,
    pub message: String,
}

fn status(os: &str, driver_installed: bool, device_present: bool, needs_action: bool, message: impl Into<String>) -> DriverStatus {
    DriverStatus { os: os.to_string(), driver_installed, device_present, needs_action, message: message.into() }
}

/// Windows: what the player's current driver means for the app
pub fn windows_driver_verdict(device_name: &str, pnp_status: &str, service: &str) -> DriverStatus {
    let service_lc = service.trim().to_ascii_lowercase();
    if service_lc == "libusb0" && pnp_status.trim().eq_ignore_ascii_case("OK") {
        return status("windows", true, true, false, format!("{} is connected and ready", device_name));
    }
    if service_lc == "libusb0" {
        return status(
            "windows",
            true,
            true,
            true,
            format!("{} has the right driver, but Windows reports a problem with it ({}). Try unplugging it and plugging it back in.", device_name, pnp_status.trim()),
        );
    }
    let message = match service_lc.as_str() {
        "winusb" | "libusbk" => format!(
            "{} is using the {} driver (Zadig's usual choice), but this app needs the libusb-win32 driver. Click Install Driver to switch it.",
            device_name,
            service.trim()
        ),
        _ => format!("{} is plugged in, but Windows needs a USB driver for it.", device_name),
    };
    status("windows", false, true, true, message)
}

/// Windows: whether `pnputil /enum-drivers` lists a driver package this app (or its installer) added
pub fn pnputil_lists_our_driver(enum_drivers_output: &str) -> bool {
    enum_drivers_output.lines().any(|l| {
        let l = l.to_ascii_lowercase();
        l.contains("dell_dj") || l.contains("dell_pocket_dj")
    })
}

/// Whether this system lets the app reach USB devices at all
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UsbAccess {
    Ok,
    /// libusb failed; `usbfs` is whether /dev/bus/usb exists (WSL and containers often lack it)
    Unreachable { usbfs: bool },
}

/// Linux: USB reachable? libnjb installed? player plugged in? can this user open it?
pub fn linux_verdict(usb: UsbAccess, tools: bool, device: Option<&str>, can_open: Option<bool>) -> DriverStatus {
    let present = device.is_some();
    // Nothing else can help until this is fixed
    if let UsbAccess::Unreachable { usbfs } = usb {
        let message = if usbfs {
            "This system can't reach USB devices, so the Dell DJ can't be found. Logs / Diagnostics shows the error."
        } else {
            "This system can't reach USB devices (there's no /dev/bus/usb), so the Dell DJ can't be found. In WSL, use the Windows version of the app instead."
        };
        return status("linux", tools, present, true, message);
    }
    if !tools {
        return status(
            "linux",
            false,
            present,
            true,
            "libnjb isn't installed. On Debian or Ubuntu: sudo apt install libnjb5",
        );
    }
    if can_open == Some(false) {
        return status(
            "linux",
            false,
            true,
            true,
            format!("{} is plugged in, but this user isn't allowed to use it. Install the udev rule from the USB Setup Guide.", device.unwrap_or("The player")),
        );
    }
    match device {
        Some(name) => status("linux", true, true, false, format!("{} is connected and ready", name)),
        None => status("linux", true, false, false, "Waiting for a Dell DJ to be plugged in"),
    }
}

/// Other systems: everything depends on libnjb being installed
pub fn other_os_verdict(os: &str, tools: bool, device: Option<&str>) -> DriverStatus {
    if !tools {
        return status(
            os,
            false,
            device.is_some(),
            true,
            "libnjb wasn't found. See the USB Setup Guide.",
        );
    }
    match device {
        Some(name) => status(os, true, true, false, format!("{} is connected and ready", name)),
        None => status(os, true, false, false, "Waiting for a Dell DJ to be plugged in"),
    }
}

/// The elevated PowerShell script that installs the libusb-win32 driver with libwdi's wdi-simple:
/// it adds a self-signed driver package for each supported player to the driver store (so Windows
/// uses it whenever one is plugged in) and switches any player plugged in right now.
pub fn build_install_script(wdi_path: &str) -> String {
    let wdi = wdi_path.replace('\'', "''");
    let devices: Vec<String> = SUPPORTED_DEVICES
        .iter()
        .map(|(v, p, name)| {
            let inf = match *p {
                0x4111 => "dell_dj_oem.inf",
                0x4127 => "dell_pocket_dj.inf",
                _ => "dell_dj2.inf",
            };
            format!(
                "  @{{ n = '{}'; v = '0x{:04X}'; p = '0x{:04X}'; id = 'USB\\VID_{:04X}&PID_{:04X}*'; f = '{}' }}",
                name.replace('\'', "''"),
                v,
                p,
                v,
                p,
                inf
            )
        })
        .collect();
    format!(
        r#"$ErrorActionPreference = 'Continue'
$wdi = '{wdi}'
$devices = @(
{devices}
)
$stage = Join-Path $env:TEMP ('dell_dj_driver_' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $stage | Out-Null
$ok = 0
foreach ($d in $devices) {{
  # Add the driver package to the driver store (type 1 = libusb-win32)
  $dir = Join-Path $stage $d.f
  New-Item -ItemType Directory -Force -Path $dir | Out-Null
  & $wdi -n $d.n -m 'Dell' -v $d.v -p $d.p -t 1 -f $d.f -x -d $dir | Out-Null
  $inf = Join-Path $dir $d.f
  if (Test-Path $inf) {{
    & pnputil.exe /add-driver $inf /install | Out-Null
    if ($LASTEXITCODE -in 0, 259, 3010) {{ $ok++ }}
  }}
  # Switch a player that's plugged in right now
  if (Get-PnpDevice -PresentOnly -InstanceId $d.id -ErrorAction SilentlyContinue) {{
    & $wdi -n $d.n -m 'Dell' -v $d.v -p $d.p -t 1 | Out-Null
    # -13 = the driver was already installed
    if ($LASTEXITCODE -in 0, -13, 243, 4294967283) {{ $ok++ }}
  }}
}}
Remove-Item -Path $stage -Recurse -Force -ErrorAction SilentlyContinue
if ($ok -gt 0) {{ exit 0 }} else {{ exit 3 }}
"#,
        wdi = wdi,
        devices = devices.join(",\n")
    )
}

/// A script as PowerShell's -EncodedCommand wants it: base64 of its UTF-16LE text
pub fn encode_powershell(script: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(target_os = "windows")]
mod windows_state {
    use super::DriverStatus;
    use once_cell::sync::Lazy;
    use std::sync::Mutex;

    /// Whether our driver package is in the driver store (asked once per run, or after an install)
    pub static STAGED: Lazy<Mutex<Option<bool>>> = Lazy::new(|| Mutex::new(None));
    /// The verdict for the connected player (asked once per connection, or after an install)
    pub static CONNECTED: Lazy<Mutex<Option<(String, DriverStatus)>>> = Lazy::new(|| Mutex::new(None));
}

pub struct DriverDetector;

impl DriverDetector {
    pub fn check_status() -> DriverStatus {
        #[cfg(target_os = "windows")]
        {
            Self::check_windows()
        }

        #[cfg(target_os = "linux")]
        {
            let device = DjManager::connected_device();
            let usb = if DjManager::usb_unreachable() {
                UsbAccess::Unreachable { usbfs: std::path::Path::new("/dev/bus/usb").exists() }
            } else {
                UsbAccess::Ok
            };
            let can_open = device.as_ref().and_then(|d| DjManager::can_open_device(d).ok());
            linux_verdict(usb, DjManager::libnjb_available(), device.map(|d| d.name), can_open)
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            let device = DjManager::connected_device();
            other_os_verdict(std::env::consts::OS, DjManager::libnjb_available(), device.map(|d| d.name))
        }
    }

    /// Only runs PowerShell when a player is plugged in (once per connection): this is polled
    #[cfg(target_os = "windows")]
    fn check_windows() -> DriverStatus {
        use windows_state::{CONNECTED, STAGED};

        let Some(device) = DjManager::connected_device() else {
            *CONNECTED.lock().unwrap() = None;
            let staged = *STAGED.lock().unwrap().get_or_insert_with(|| {
                hidden_command("pnputil")
                    .arg("/enum-drivers")
                    .output()
                    .map(|o| pnputil_lists_our_driver(&String::from_utf8_lossy(&o.stdout)))
                    .unwrap_or(false)
            });
            return status(
                "windows",
                staged,
                false,
                false,
                if staged {
                    "The driver is installed. Plug in your Dell DJ any time."
                } else {
                    "Waiting for a Dell DJ to be plugged in"
                },
            );
        };

        if let Some((id, verdict)) = CONNECTED.lock().unwrap().as_ref() {
            if *id == device.usb_id() {
                return verdict.clone();
            }
        }

        let script = format!(
            "$d = Get-PnpDevice -PresentOnly -InstanceId 'USB\\VID_{:04X}&PID_{:04X}*' -ErrorAction SilentlyContinue | Select-Object -First 1; if ($d) {{ \"$($d.Status)|$($d.Service)\" }}",
            device.vendor_id, device.product_id
        );
        let answer = hidden_command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let (pnp_status, service) = answer.split_once('|').unwrap_or(("", ""));
        let verdict = windows_driver_verdict(device.name, pnp_status, service);
        crate::protocol::dell_dj::log_debug(format!(
            "driver check: {} status '{}', driver '{}'",
            device.usb_id(),
            pnp_status,
            service
        ));
        *CONNECTED.lock().unwrap() = Some((device.usb_id(), verdict.clone()));
        verdict
    }

    /// Where the installer put wdi-simple.exe (Tauri bundles ../drivers/ resources under _up_\drivers)
    #[cfg(target_os = "windows")]
    fn find_wdi_simple() -> Option<std::path::PathBuf> {
        let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let mut candidates = vec![
            exe_dir.join("_up_").join("drivers").join("wdi-simple.exe"),
            exe_dir.join("drivers").join("wdi-simple.exe"),
            exe_dir.join("resources").join("_up_").join("drivers").join("wdi-simple.exe"),
        ];
        if cfg!(debug_assertions) {
            candidates.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("drivers").join("wdi-simple.exe"));
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    pub fn install_driver() -> Result<String, String> {
        #[cfg(target_os = "windows")]
        {
            let wdi = Self::find_wdi_simple().ok_or_else(|| {
                "The driver installer (wdi-simple.exe) is missing from the app's folder. Try reinstalling the app.".to_string()
            })?;
            let encoded = encode_powershell(&build_install_script(&wdi.to_string_lossy()));
            // The script goes to the elevated PowerShell inline, never through a file a non-admin
            // program could change first. 1223 = the user said no to the administrator prompt.
            let launcher = format!(
                "try {{ $p = Start-Process powershell -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand','{}'; exit $p.ExitCode }} catch {{ exit 1223 }}",
                encoded
            );
            let code = hidden_command("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", &launcher])
                .status()
                .map_err(|e| format!("Couldn't start the driver installer: {}", e))?
                .code()
                .unwrap_or(-1);

            *windows_state::STAGED.lock().unwrap() = None;
            *windows_state::CONNECTED.lock().unwrap() = None;
            crate::protocol::dell_dj::log_debug(format!("driver install finished with code {}", code));
            match code {
                0 => Ok("The Dell DJ driver is installed. If your player is plugged in, unplug it and plug it back in.".to_string()),
                1223 => Err("The driver wasn't installed: Windows needs administrator permission for it.".to_string()),
                _ => Err(format!(
                    "The driver couldn't be installed (code {}). Open Logs / Diagnostics for details.",
                    code
                )),
            }
        }

        #[cfg(not(target_os = "windows"))]
        {
            Err("Only Windows needs a driver; see the USB Setup Guide for this system.".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_status_reports_this_os() {
        // Safe anywhere: with no player plugged in it only looks, never installs
        let status = DriverDetector::check_status();
        assert_eq!(status.os, if cfg!(windows) { "windows" } else { std::env::consts::OS });
        assert!(!status.message.is_empty());
    }

    #[test]
    fn windows_verdict_needs_the_libusb0_driver() {
        assert!(!windows_driver_verdict("Dell Digital Jukebox", "OK", "libusb0").needs_action);
        let winusb = windows_driver_verdict("Dell Digital Jukebox", "OK", "WinUSB");
        assert!(winusb.needs_action && !winusb.driver_installed);
        assert!(winusb.message.contains("WinUSB"), "{}", winusb.message);
        assert!(windows_driver_verdict("Dell Digital Jukebox", "Error", "").needs_action);
        let problem = windows_driver_verdict("Dell Digital Jukebox", "Error", "libusb0");
        assert!(problem.needs_action && problem.driver_installed);
    }

    #[test]
    fn pnputil_output_is_matched_on_our_package_names() {
        let listed = "Published Name:     oem42.inf\nOriginal Name:      dell_dj_oem.inf\nProvider Name:      libusb-win32\n";
        assert!(pnputil_lists_our_driver(listed));
        assert!(!pnputil_lists_our_driver("Original Name:      dell_wireless_mouse.inf\n"));
    }

    #[test]
    fn linux_verdict_covers_tools_access_and_presence() {
        let ok = UsbAccess::Ok;
        assert!(linux_verdict(ok, false, None, None).needs_action);
        let denied = linux_verdict(ok, true, Some("Dell Digital Jukebox"), Some(false));
        assert!(denied.needs_action && denied.message.contains("udev"));
        assert!(!linux_verdict(ok, true, Some("Dell Digital Jukebox"), Some(true)).needs_action);
        let waiting = linux_verdict(ok, true, None, None);
        assert!(!waiting.needs_action && !waiting.device_present);
    }

    #[test]
    fn linux_verdict_reports_unreachable_usb_first() {
        // Even with libnjb missing too: installing it wouldn't help yet
        let wsl = linux_verdict(UsbAccess::Unreachable { usbfs: false }, false, None, None);
        assert!(wsl.needs_action && !wsl.device_present);
        assert!(wsl.message.contains("/dev/bus/usb") && wsl.message.contains("WSL"), "{}", wsl.message);
        let other = linux_verdict(UsbAccess::Unreachable { usbfs: true }, true, None, None);
        assert!(other.needs_action && other.message.contains("Logs / Diagnostics"), "{}", other.message);
    }

    #[test]
    fn other_os_verdict_needs_libnjb() {
        assert!(other_os_verdict("macos", false, None).needs_action);
        assert!(!other_os_verdict("macos", true, Some("Dell Digital Jukebox")).needs_action);
    }

    #[test]
    fn install_script_covers_every_supported_player() {
        let script = build_install_script(r"C:\Program Files\It's App\_up_\drivers\wdi-simple.exe");
        assert!(script.contains(r"$wdi = 'C:\Program Files\It''s App\_up_\drivers\wdi-simple.exe'"));
        for (v, p, _) in SUPPORTED_DEVICES {
            assert!(script.contains(&format!("v = '0x{:04X}'; p = '0x{:04X}'", v, p)));
            assert!(script.contains(&format!(r"USB\VID_{:04X}&PID_{:04X}*", v, p)));
        }
        assert!(script.contains("-t 1"), "must install libusb-win32, not WinUSB");
        assert!(!script.contains("-t 0") && !script.contains("-t 2"));
        assert!(script.contains("exit 3"));
    }

    #[test]
    fn encode_powershell_matches_what_powershell_expects() {
        // [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes('dir'))
        assert_eq!(encode_powershell("dir"), "ZABpAHIA");
        assert_eq!(encode_powershell("ab"), "YQBiAA==");
        assert_eq!(encode_powershell(""), "");
    }
}
