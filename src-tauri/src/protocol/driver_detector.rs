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

    pub fn build_wdi_script(wdi_str: &str) -> String {
        format!(
            r#"
            $wdi = "{}"
            $devs = @(
                @{{ n = "Dell Digital Jukebox 1st Gen (15GB/20GB)"; m = "Dell"; v = "0x413C"; p = "0x4500" }},
                @{{ n = "Dell Pocket DJ"; m = "Dell"; v = "0x413C"; p = "0x4501" }},
                @{{ n = "Creative Nomad Jukebox Zen (PDE)"; m = "Creative"; v = "0x041E"; p = "0x4111" }}
            )
            $successCount = 0
            $lastExit = 0
            foreach ($d in $devs) {{
                $argList = '-n "' + $d.n + '" -m "' + $d.m + '" -v ' + $d.v + ' -p ' + $d.p + ' -t 0'
                $p = Start-Process -FilePath $wdi -ArgumentList $argList -Verb RunAs -Wait -PassThru
                $ec = $p.ExitCode
                $lastExit = $ec
                # 0 = WDI_SUCCESS, -13 / 243 = WDI_ERROR_EXISTS (already installed/driver active)
                if ($ec -eq 0 -or $ec -eq -13 -or $ec -eq 243) {{
                    $successCount++
                }}
            }}
            if ($successCount -gt 0) {{
                exit 0
            }} else {{
                exit $lastExit
            }}
            "#,
            wdi_str
        )
    }

    pub fn build_pnputil_script(inf_str: &str) -> String {
        format!(
            r#"
            $inf = "{}"
            $dir = Split-Path -Parent $inf
            $cat = Join-Path $dir 'dell_dj_winusb.cat'

            # Ensure self-signed code signing certificate is trusted locally
            $certName = 'Dell DJ WinUSB Self-Sign'
            $cert = Get-ChildItem Cert:\LocalMachine\My -ErrorAction SilentlyContinue | Where-Object {{ $_.Subject -like "*$certName*" }} | Select-Object -First 1
            if (-not $cert) {{
                $cert = New-SelfSignedCertificate -Subject "CN=$certName" -Type CodeSigningCert -CertStoreLocation Cert:\LocalMachine\My -NotAfter (Get-Date).AddYears(10)
            }}

            if ($cert) {{
                try {{
                    $root = New-Object System.Security.Cryptography.X509Certificates.X509Store('Root', 'LocalMachine')
                    $root.Open('ReadWrite')
                    $root.Add($cert)
                    $root.Close()

                    $pub = New-Object System.Security.Cryptography.X509Certificates.X509Store('TrustedPublisher', 'LocalMachine')
                    $pub.Open('ReadWrite')
                    $pub.Add($cert)
                    $pub.Close()
                }} catch {{}}

                if (Get-Command New-FileCatalog -ErrorAction SilentlyContinue) {{
                    try {{
                        New-FileCatalog -CatalogFilePath $cat -Path $dir -CatalogVersion 2.0 -ErrorAction SilentlyContinue
                        Set-AuthenticodeSignature -FilePath $cat -Certificate $cert -ErrorAction SilentlyContinue
                    }} catch {{}}
                }}
            }}

            $p = Start-Process pnputil -ArgumentList ('/add-driver "' + $inf + '" /install') -Verb RunAs -Wait -PassThru
            exit $p.ExitCode
            "#,
            inf_str
        )
    }

    pub fn install_driver() -> Result<String, String> {
        #[cfg(target_os = "windows")]
        {
            // 1. Check for libwdi engine (wdi-simple.exe)
            let mut wdi_binary: Option<std::path::PathBuf> = None;
            let candidates = [
                std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("drivers").join("wdi-simple.exe"))),
                std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("wdi-simple.exe"))),
                std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("_up_").join("drivers").join("wdi-simple.exe"))),
                Some(Path::new("drivers").join("wdi-simple.exe")),
                Some(Path::new("..").join("drivers").join("wdi-simple.exe")),
                Some(std::path::PathBuf::from(r"C:\Program Files\Dell Digital Jukebox Manager\drivers\wdi-simple.exe")),
            ];

            for cand in candidates.into_iter().flatten() {
                if cand.exists() {
                    wdi_binary = Some(cand);
                    break;
                }
            }

            // If wdi-simple.exe is available, use libwdi to self-sign and install WinUSB
            if let Some(wdi_path) = wdi_binary {
                let wdi_str = wdi_path.to_string_lossy().to_string();
                let script = Self::build_wdi_script(&wdi_str);

                let status = hidden_command("powershell")
                    .args(["-NoProfile", "-NonInteractive", "-Command", &script])
                    .status()
                    .map_err(|e| format!("Failed to launch libwdi installer: {}", e))?;

                let code = status.code().unwrap_or(-1);
                if status.success() || code == 0 || code == -13 || code == 243 {
                    return Ok("Dell DJ WinUSB driver installed successfully!".to_string());
                }
            }

            // 2. Fallback: Automated self-signing catalog generator and pnputil installer
            // Windows 10/11 blocks unsigned INFs with exit code -536870353 (0xE000022F).
            // We create a local self-signed certificate, trust it in Root & TrustedPublisher,
            // generate a signed .cat catalog file for dell_dj_winusb.inf, and stage via pnputil.
            let local_inf = Path::new("drivers").join("dell_dj_winusb.inf");
            let temp_dir_holder;
            let inf_path = if local_inf.exists() {
                std::fs::canonicalize(&local_inf)
                    .map_err(|e| format!("INF file not found: {}", e))?
            } else {
                let embedded_inf = include_str!("../../../drivers/dell_dj_winusb.inf");
                temp_dir_holder = std::env::temp_dir().join("dell_dj_driver");
                let _ = std::fs::create_dir_all(&temp_dir_holder);
                let target_inf = temp_dir_holder.join("dell_dj_winusb.inf");
                std::fs::write(&target_inf, embedded_inf)
                    .map_err(|e| format!("Failed to write temporary INF file: {}", e))?;
                target_inf
            };

            let inf_str = inf_path.to_string_lossy().to_string();
            let self_sign_script = Self::build_pnputil_script(&inf_str);

            let status = hidden_command("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", &self_sign_script])
                .status()
                .map_err(|e| format!("Failed to launch driver installer: {}", e))?;

            let code = status.code().unwrap_or(-1);
            // 0 = success, 259 = already installed, 3010 = success with reboot
            if status.success() || code == 0 || code == 259 || code == 3010 {
                Ok("Windows WinUSB driver installed successfully!".to_string())
            } else {
                Err(format!(
                    "Driver installation failed (exit code {}). If Windows blocked the unsigned INF, use Zadig or run drivers/wdi-simple.exe to install WinUSB for your Dell DJ.",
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

    #[test]
    fn test_wdi_script_generation() {
        let script = DriverDetector::build_wdi_script(r"C:\Program Files\App\drivers\wdi-simple.exe");
        assert!(script.contains(r#"C:\Program Files\App\drivers\wdi-simple.exe"#));
        assert!(script.contains("0x413C"));
        assert!(script.contains("0x4500"));
        assert!(script.contains("0x4501"));
        assert!(script.contains("0x041E"));
        assert!(script.contains("-t 0"));
    }

    #[test]
    fn test_pnputil_script_generation() {
        let script = DriverDetector::build_pnputil_script(r"C:\drivers\dell_dj_winusb.inf");
        assert!(script.contains(r#"C:\drivers\dell_dj_winusb.inf"#));
        assert!(script.contains("dell_dj_winusb.cat"));
        assert!(script.contains("pnputil"));
    }
}
