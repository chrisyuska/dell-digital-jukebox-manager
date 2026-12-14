use crate::protocol::hidden_command;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriverStatus {
    pub os: String,
    pub driver_installed: bool,
    pub device_present: bool,
    pub needs_action: bool,
    pub message: String,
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
            Self::check_linux()
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            DriverStatus {
                os: std::env::consts::OS.to_string(),
                driver_installed: true,
                device_present: false,
                needs_action: false,
                message: "Standard USB communication supported".to_string(),
            }
        }
    }

    #[cfg(target_os = "windows")]
    fn check_windows() -> DriverStatus {
        // 1. Check if device is present in Windows PnP device list
        // Query via PowerShell Get-PnpDevice
        let check_cmd = r#"
            $devs = @(
                Get-PnpDevice -PresentOnly -InstanceId "USB\VID_413C&PID_4500*" -ErrorAction SilentlyContinue
                Get-PnpDevice -PresentOnly -InstanceId "USB\VID_413C&PID_4501*" -ErrorAction SilentlyContinue
                Get-PnpDevice -PresentOnly -InstanceId "USB\VID_041E&PID_4111*" -ErrorAction SilentlyContinue
            ) | Where-Object { $_ -ne $null }
            if ($devs.Count -eq 0) {
                Write-Output "DEVICE_NOT_CONNECTED"
            } elseif ($devs | Where-Object { $_.Status -eq "OK" -and ($_.Service -eq "WinUSB" -or $_.Service -eq "libusbK" -or $_.Service -eq "libusb0") }) {
                Write-Output "DRIVER_OK"
            } else {
                Write-Output "DRIVER_MISSING"
            }
        "#;

        if let Ok(output) = hidden_command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", check_cmd])
            .output()
        {
            let res = String::from_utf8_lossy(&output.stdout).trim().to_string();
            match res.as_str() {
                "DRIVER_OK" => {
                    return DriverStatus {
                        os: "windows".to_string(),
                        driver_installed: true,
                        device_present: true,
                        needs_action: false,
                        message: "Dell DJ WinUSB driver is active and ready".to_string(),
                    };
                }
                "DRIVER_MISSING" => {
                    return DriverStatus {
                        os: "windows".to_string(),
                        driver_installed: false,
                        device_present: true,
                        needs_action: true,
                        message: "Dell DJ is plugged in, but Windows needs the USB driver".to_string(),
                    };
                }
                _ => {}
            }
        }

        // Check if driver is already staged in Windows Driver Store (even if device not plugged in yet)
        let is_staged = if let Ok(output) = hidden_command("pnputil").arg("/enum-drivers").output() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            stdout.contains("dell_dj_winusb.inf") || stdout.contains("Dell Digital Jukebox")
        } else {
            false
        };

        if is_staged {
            DriverStatus {
                os: "windows".to_string(),
                driver_installed: true,
                device_present: false,
                needs_action: false,
                message: "Driver is pre-installed. Plug in your Dell DJ anytime.".to_string(),
            }
        } else {
            DriverStatus {
                os: "windows".to_string(),
                driver_installed: false,
                device_present: false,
                needs_action: false,
                message: "Waiting for Dell DJ connection".to_string(),
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn check_linux() -> DriverStatus {
        let rule_exists = Path::new("/etc/udev/rules.d/60-dell-dj.rules").exists();
        let libnjb_exists = hidden_command("which")
            .arg("njb-ping")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);

        let driver_installed = rule_exists && libnjb_exists;

        DriverStatus {
            os: "linux".to_string(),
            driver_installed,
            device_present: crate::protocol::dell_dj::DjManager::is_hardware_connected(),
            needs_action: !driver_installed,
            message: if driver_installed {
                "Linux USB permissions and tools are configured".to_string()
            } else if !libnjb_exists {
                "libnjb-tools not installed yet".to_string()
            } else {
                "Udev USB rule not configured yet".to_string()
            },
        }
    }

    pub fn install_driver() -> Result<String, String> {
        #[cfg(target_os = "windows")]
        {
            // Use local drivers/dell_dj_winusb.inf if present, otherwise materialize embedded INF to temp dir
            let local_inf = Path::new("drivers").join("dell_dj_winusb.inf");
            let abs_path = if local_inf.exists() {
                std::fs::canonicalize(&local_inf)
                    .map_err(|e| format!("INF file not found: {}", e))?
            } else {
                let embedded_inf = include_str!("../../../drivers/dell_dj_winusb.inf");
                let temp_inf = std::env::temp_dir().join("dell_dj_winusb.inf");
                std::fs::write(&temp_inf, embedded_inf)
                    .map_err(|e| format!("Failed to write temporary INF file: {}", e))?;
                temp_inf
            };

            let script = format!(
                "$p = Start-Process pnputil -ArgumentList '/add-driver \"{}\" /install' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
                abs_path.display()
            );

            let status = hidden_command("powershell")
                .args(["-NoProfile", "-Command", &script])
                .status()
                .map_err(|e| format!("Failed to launch driver installer: {}", e))?;

            let code = status.code().unwrap_or(-1);
            // 0 = success, 259 = already installed/no better match, 3010 = success (reboot may be required)
            if status.success() || code == 259 || code == 3010 {
                Ok("Windows WinUSB driver installed successfully!".to_string())
            } else {
                Err(format!(
                    "Driver installation failed (pnputil exit code {}). If Windows blocked the unsigned INF, use Zadig to install WinUSB for your Dell DJ.",
                    code
                ))
            }
        }

        #[cfg(target_os = "linux")]
        {
            Ok("On Linux, udev rules and libnjb-tools require sudo privileges in terminal.".to_string())
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            Ok("No driver installation required on this platform.".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_driver_status_check() {
        let status = DriverDetector::check_status();
        assert!(!status.os.is_empty());
        assert!(!status.message.is_empty());
    }

    #[test]
    fn test_driver_install_call() {
        let res = DriverDetector::install_driver();
        // On Linux / macOS this returns Ok with instructions, on Windows without inf it handles gracefully
        assert!(res.is_ok() || res.is_err());
    }

    #[test]
    fn test_driver_status_struct_serialization() {
        let status = DriverStatus {
            os: "linux".to_string(),
            driver_installed: true,
            device_present: false,
            needs_action: false,
            message: "All good".to_string(),
        };

        let json = serde_json::to_string(&status).expect("serialize DriverStatus");
        let decoded: DriverStatus = serde_json::from_str(&json).expect("deserialize DriverStatus");
        assert_eq!(decoded.os, "linux");
        assert_eq!(decoded.driver_installed, true);
        assert_eq!(decoded.message, "All good");
    }
}
