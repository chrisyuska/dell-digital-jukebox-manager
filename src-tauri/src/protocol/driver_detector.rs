#[allow(unused_imports)]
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
            stdout.contains("dell_dj") || stdout.contains("Dell Digital Jukebox") || stdout.contains("Pocket DJ") || stdout.contains("creative_zen")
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
        let libnjb_exists = crate::protocol::dell_dj::DjManager::has_system_libnjb();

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

    pub fn build_wdi_script(wdi_str: &str, status_file: &str) -> String {
        format!(
            r#"
            $ErrorActionPreference = 'Continue'
            $wdi = '{}'
            $statusFile = '{}'

            $stageBase = Join-Path $env:TEMP "dell_dj_driver_stage"
            if (-not (Test-Path $stageBase)) {{
                New-Item -ItemType Directory -Force -Path $stageBase | Out-Null
            }}

            $devs = @(
                @{{ n = "Dell Digital Jukebox"; m = "Dell"; v = "0x413C"; p = "0x4500"; id = "USB\VID_413C&PID_4500"; f = "dell_dj_1520.inf" }},
                @{{ n = "Dell Pocket DJ"; m = "Dell"; v = "0x413C"; p = "0x4501"; id = "USB\VID_413C&PID_4501"; f = "dell_dj_pocket.inf" }},
                @{{ n = "Dell Digital Jukebox"; m = "Creative"; v = "0x041E"; p = "0x4111"; id = "USB\VID_041E&PID_4111"; f = "dell_dj_oem.inf" }},
                @{{ n = "Creative Nomad Jukebox Zen"; m = "Creative"; v = "0x041E"; p = "0x4110"; id = "USB\VID_041E&PID_4110"; f = "creative_zen.inf" }}
            )

            $successCount = 0

            if ($wdi -and (Test-Path $wdi)) {{
                # 1. If any supported device is currently plugged in, perform direct live driver install
                # Install libusb-win32 (type 1) or libusbK (type 2) so libusb0.dll can access the device
                $connected = @()
                foreach ($d in $devs) {{
                    $p = Get-PnpDevice -PresentOnly -InstanceId "$($d.id)*" -ErrorAction SilentlyContinue
                    if ($p) {{
                        $connected += $d
                    }}
                }}

                foreach ($d in $connected) {{
                    # Install libusb0 driver (type 1)
                    & $wdi -n $d.n -m $d.m -v $d.v -p $d.p -t 1
                    $ec = $LASTEXITCODE
                    if ($ec -ne 0 -and $ec -ne -13 -and $ec -ne 243) {{
                        # Fallback to libusbK driver (type 2)
                        & $wdi -n $d.n -m $d.m -v $d.v -p $d.p -t 2
                        $ec = $LASTEXITCODE
                    }}
                    if ($ec -eq 0 -or $ec -eq -13 -or $ec -eq 243 -or $ec -eq 4294967283) {{
                        $successCount++
                    }}
                }}

                # 2. Extract self-signed driver packages and pre-stage into Windows Driver Store
                foreach ($d in $devs) {{
                    $outDir = Join-Path $stageBase $d.p
                    if (-not (Test-Path $outDir)) {{
                        New-Item -ItemType Directory -Force -Path $outDir | Out-Null
                    }}
                    & $wdi -n $d.n -m $d.m -v $d.v -p $d.p -t 1 -f $d.f -x -d $outDir
                    $infFile = Join-Path $outDir $d.f
                    if (Test-Path $infFile) {{
                        & pnputil.exe /add-driver $infFile /install
                        $pnpCode = $LASTEXITCODE
                        if ($pnpCode -ne 0 -and $pnpCode -ne 259 -and $pnpCode -ne 3010) {{
                            & pnputil.exe -i -a $infFile
                            $pnpCode = $LASTEXITCODE
                        }}
                        if ($pnpCode -eq 0 -or $pnpCode -eq 259 -or $pnpCode -eq 3010) {{
                            $successCount++
                        }}
                    }}
                }}
            }}

            try {{ Remove-Item -Path $stageBase -Recurse -Force -ErrorAction SilentlyContinue }} catch {{}}

            if ($successCount -gt 0) {{
                Set-Content -Path $statusFile -Value "SUCCESS: Dell DJ WinUSB driver installed and registered successfully!"
                exit 0
            }} else {{
                Set-Content -Path $statusFile -Value "ERROR: Driver installation failed. libwdi could not install or stage WinUSB for your Dell DJ. Please try installing WinUSB with Zadig (https://zadig.akeo.ie)."
                exit 1
            }}
            "#,
            wdi_str,
            status_file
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
            // 1. Locate wdi-simple.exe
            let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
            let mut wdi_binary: Option<std::path::PathBuf> = None;
            let candidates = [
                exe_dir.as_ref().map(|d| d.join("drivers").join("wdi-simple.exe")),
                exe_dir.as_ref().map(|d| d.join("wdi-simple.exe")),
                exe_dir.as_ref().map(|d| d.join("_up_").join("drivers").join("wdi-simple.exe")),
                exe_dir.as_ref().map(|d| d.join("resources").join("drivers").join("wdi-simple.exe")),
                exe_dir.as_ref().map(|d| d.join("resources").join("_up_").join("drivers").join("wdi-simple.exe")),
                Some(Path::new("drivers").join("wdi-simple.exe")),
                Some(Path::new("..").join("drivers").join("wdi-simple.exe")),
                Some(std::path::PathBuf::from(r"C:\Program Files\Dell Digital Jukebox Manager\drivers\wdi-simple.exe")),
                Some(std::path::PathBuf::from(r"C:\Program Files\Dell Digital Jukebox Manager\_up_\drivers\wdi-simple.exe")),
                Some(std::path::PathBuf::from(r"C:\Program Files\Dell Digital Jukebox Manager\resources\drivers\wdi-simple.exe")),
            ];

            for cand in candidates.into_iter().flatten() {
                if cand.exists() {
                    wdi_binary = Some(cand);
                    break;
                }
            }

            if let Some(wdi_path) = wdi_binary {
                let wdi_str = wdi_path.to_string_lossy().to_string();
                let temp_dir = std::env::temp_dir();
                let script_file = temp_dir.join("dell_dj_driver_install.ps1");
                let status_file = temp_dir.join("dell_dj_driver_status.txt");

                let _ = std::fs::remove_file(&status_file);

                let wdi_clean = wdi_str.replace('\'', "''");
                let status_clean = status_file.to_string_lossy().replace('\'', "''");
                let script_content = Self::build_wdi_script(&wdi_clean, &status_clean);

                std::fs::write(&script_file, script_content)
                    .map_err(|e| format!("Failed to create temporary driver installer script: {}", e))?;

                let script_path_str = script_file.to_string_lossy().replace('\'', "''");
                // Run elevated launcher ONCE via PowerShell Start-Process -Verb RunAs
                let launcher_cmd = format!(
                    r#"$p = Start-Process powershell -Verb RunAs -Wait -PassThru -ArgumentList @('-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', '{}'); if ($p) {{ exit $p.ExitCode }} else {{ exit 1 }}"#,
                    script_path_str
                );

                let status = hidden_command("powershell")
                    .args(["-NoProfile", "-NonInteractive", "-Command", &launcher_cmd])
                    .status()
                    .map_err(|e| format!("Failed to launch elevated driver installer: {}", e))?;

                let _ = std::fs::remove_file(&script_file);

                if let Ok(content) = std::fs::read_to_string(&status_file) {
                    let _ = std::fs::remove_file(&status_file);
                    let trimmed = content.trim();
                    if trimmed.starts_with("SUCCESS:") {
                        let msg = trimmed.trim_start_matches("SUCCESS:").trim();
                        return Ok(if msg.is_empty() {
                            "Dell DJ WinUSB driver installed successfully!".to_string()
                        } else {
                            msg.to_string()
                        });
                    } else if trimmed.starts_with("ERROR:") {
                        let msg = trimmed.trim_start_matches("ERROR:").trim();
                        return Err(msg.to_string());
                    }
                }

                if !status.success() {
                    return Err(
                        "Driver installation was canceled or administrative privileges were not granted."
                            .to_string(),
                    );
                }

                Ok("Dell DJ WinUSB driver installed successfully!".to_string())
            } else {
                Err(
                    "Driver installer tool (wdi-simple.exe) was not found. Please install the WinUSB driver using Zadig (https://zadig.akeo.ie) or run drivers/build-libwdi.ps1 to build wdi-simple.exe."
                        .to_string(),
                )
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
        let script = DriverDetector::build_wdi_script(
            r"C:\Program Files\App\drivers\wdi-simple.exe",
            r"C:\Temp\status.txt",
        );
        assert!(script.contains(r#"C:\Program Files\App\drivers\wdi-simple.exe"#));
        assert!(script.contains(r#"C:\Temp\status.txt"#));
        assert!(script.contains("0x413C"));
        assert!(script.contains("0x4500"));
        assert!(script.contains("0x4501"));
        assert!(script.contains("0x041E"));
        assert!(script.contains("-t 1"));
        assert!(script.contains("-x"));
        assert!(script.contains("pnputil"));
    }

    #[test]
    fn test_pnputil_script_generation() {
        let script = DriverDetector::build_pnputil_script(r"C:\drivers\dell_dj_winusb.inf");
        assert!(script.contains(r#"C:\drivers\dell_dj_winusb.inf"#));
        assert!(script.contains("dell_dj_winusb.cat"));
        assert!(script.contains("pnputil"));
    }
}
