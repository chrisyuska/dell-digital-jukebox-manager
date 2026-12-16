use crate::models::{DeviceStatus, LcdDisplayState, Playlist, Track};
use crate::protocol::hidden_command;
use crate::protocol::simulator::SIMULATOR;
use id3::{Tag, TagLike};
use once_cell::sync::Lazy;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Global USB mutex to serialize libnjb command execution and prevent device-busy conflicts
static NJB_MUTEX: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

/// Set when an njb helper timed out. The device is then usually stuck mid-transfer, and every further
/// helper would hang the same way (and be unkillable), so njb commands are paused until the device
/// disconnects. Cleared by `get_status` when it sees the device gone.
static NJB_WEDGED: AtomicBool = AtomicBool::new(false);

/// Progress (0-100) of the track currently being copied off the device for playback
static AUDIO_PROGRESS: AtomicU8 = AtomicU8::new(0);

/// Copied tracks kept on disk so replaying (or going back to) a song doesn't copy it again
const AUDIO_CACHE_KEEP: usize = 20;

/// Set while a background thread is reading device info, so status polls never start a second one
static INFO_REFRESH_RUNNING: AtomicBool = AtomicBool::new(false);

/// How long to wait before retrying a device-info read that got nothing back
const DEVICE_INFO_RETRY: Duration = Duration::from_secs(30);

/// Device-info reads per connection before giving up until the device is reconnected.
/// Each read opens a USB session, which flips the device's screen to "Docked" and back.
const MAX_INFO_ATTEMPTS: u32 = 3;

/// Cached hardware data to avoid repeated USB traffic and allow graceful retry/recovery
static HARDWARE_CACHE: Lazy<Mutex<HardwareCache>> = Lazy::new(|| Mutex::new(HardwareCache::default()));

/// Circular log buffer for debugging USB, hardware commands, and communication
static DEBUG_LOGS: Lazy<Mutex<std::collections::VecDeque<String>>> = Lazy::new(|| {
    Mutex::new(std::collections::VecDeque::with_capacity(200))
});

pub fn log_debug(msg: impl AsRef<str>) {
    let line = format!("[{}] {}", chrono::Local::now().format("%H:%M:%S%.3f"), msg.as_ref());
    println!("{}", line);
    if let Ok(mut logs) = DEBUG_LOGS.lock() {
        if logs.len() >= 200 {
            logs.pop_front();
        }
        logs.push_back(line);
    }
}

pub fn get_debug_logs() -> Vec<String> {
    if let Ok(logs) = DEBUG_LOGS.lock() {
        logs.iter().cloned().collect()
    } else {
        Vec::new()
    }
}

#[derive(Default)]
struct HardwareCache {
    tracks: Vec<Track>,
    playlists: Vec<Playlist>,
    owner_name: Option<String>,
    firmware_version: Option<String>,
    model_name: Option<String>,
    total_space_mb: Option<u64>,
    free_space_mb: Option<u64>,
    battery_percent: Option<u8>,
    is_charging: Option<bool>,
    external_power: Option<bool>,
    /// Device info (handshake/owner/usage) has been read since the device connected
    info_loaded: bool,
    last_info_attempt: Option<Instant>,
    info_attempts: u32,
}

#[allow(dead_code)]
pub const DELL_VENDOR_ID: u16 = 0x413c;
#[allow(dead_code)]
pub const DELL_DJ_1ST_GEN_PID: u16 = 0x4500;
#[allow(dead_code)]
pub const DELL_POCKET_DJ_PID: u16 = 0x4501;

#[allow(dead_code)]
pub const CREATIVE_VENDOR_ID: u16 = 0x041e;
#[allow(dead_code)]
pub const CREATIVE_ZEN_XTRA_PID: u16 = 0x4111;
#[allow(dead_code)]
pub const CREATIVE_ZEN_TOUCH_PID: u16 = 0x411b;
#[allow(dead_code)]
pub const DELL_DJ_2ND_GEN_PID: u16 = 0x4126;
#[allow(dead_code)]
pub const DELL_POCKET_DJ_CREATIVE_PID: u16 = 0x4127;

pub struct DjManager;

impl DjManager {
    /// Checks whether physical Dell DJ hardware is connected via USB
    pub fn is_hardware_connected() -> bool {
        #[cfg(feature = "hardware-usb")]
        {
            use rusb::UsbContext;
            let rusb_result = std::panic::catch_unwind(|| {
                if let Ok(context) = rusb::Context::new() {
                    if let Ok(devices) = context.devices() {
                        let count = devices.iter().count();
                        log_debug(format!("is_hardware_connected: rusb enumerated {} USB devices", count));
                        for device in devices.iter() {
                            if let Ok(desc) = device.device_descriptor() {
                                let vid = desc.vendor_id();
                                let pid = desc.product_id();
                                if (vid == DELL_VENDOR_ID)
                                    || (vid == CREATIVE_VENDOR_ID && (pid & 0xff00) == 0x4100)
                                {
                                    log_debug(format!(
                                        "is_hardware_connected: matched device VID=0x{:04x}, PID=0x{:04x}",
                                        vid, pid
                                    ));
                                    return true;
                                }
                            }
                        }
                    } else {
                        log_debug("is_hardware_connected: rusb context.devices() failed");
                    }
                } else {
                    log_debug("is_hardware_connected: rusb::Context::new() failed");
                }
                false
            });
            match rusb_result {
                Ok(true) => return true,
                Ok(false) => {},
                Err(_) => log_debug("is_hardware_connected: rusb panicked"),
            }
        }

        // Secondary check via lsusb command on Linux
        #[cfg(target_os = "linux")]
        if let Ok(output) = hidden_command("lsusb").output() {
            let stdout_lower = String::from_utf8_lossy(&output.stdout).to_lowercase();
            if stdout_lower.contains("413c:")
                || stdout_lower.contains("041e:41")
                || stdout_lower.contains("dell")
                || stdout_lower.contains("jukebox")
                || stdout_lower.contains("nomad")
            {
                log_debug("is_hardware_connected: matched device via lsusb");
                return true;
            }
        }

        // Secondary check via Windows PnP when WinUSB is not yet bound or libusb cannot enumerate
        #[cfg(target_os = "windows")]
        {
            let check_cmd = r#"
                $devs = @(
                    Get-PnpDevice -PresentOnly -InstanceId "USB\VID_413C*" -ErrorAction SilentlyContinue
                    Get-PnpDevice -PresentOnly -InstanceId "USB\VID_041E&PID_41*" -ErrorAction SilentlyContinue
                ) | Where-Object { $_ -ne $null }
                if ($devs.Count -gt 0) {
                    $names = ($devs | ForEach-Object { "$($_.FriendlyName) [$($_.InstanceId)] Service=$($_.Service) Status=$($_.Status)" }) -join "; "
                    Write-Output "FOUND: $names"
                } else {
                    Write-Output "NONE"
                }
            "#;
            if let Ok(output) = hidden_command("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", check_cmd])
                .output()
            {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let trimmed = stdout.trim();
                if trimmed.starts_with("FOUND:") {
                    log_debug(format!("is_hardware_connected (Windows PnP): {}", trimmed));
                    return true;
                } else {
                    log_debug("is_hardware_connected (Windows PnP): No matching Dell DJ PnP devices found");
                }
            } else {
                log_debug("is_hardware_connected (Windows PnP): powershell invocation failed");
            }
        }

        false
    }

    /// Resolves the absolute path to an njb tool (checks bundled app directory first, then system PATH)
    pub fn resolve_njb_tool(program: &str) -> Option<std::path::PathBuf> {
        let exe_name = if cfg!(target_os = "windows") && !program.ends_with(".exe") {
            format!("{}.exe", program)
        } else {
            program.to_string()
        };

        // 1. Check next to the running executable
        if let Ok(current_exe) = std::env::current_exe() {
            if let Some(parent) = current_exe.parent() {
                let candidate = parent.join(&exe_name);
                if candidate.is_file() {
                    return Some(candidate);
                }
                // Check in binaries/ subfolder
                let sub_candidate = parent.join("binaries").join(&exe_name);
                if sub_candidate.is_file() {
                    return Some(sub_candidate);
                }
            }
        }

        // 2. Check in src-tauri/binaries/ during local dev
        let dev_candidate = std::path::Path::new("src-tauri").join("binaries").join(&exe_name);
        if dev_candidate.is_file() {
            return Some(dev_candidate);
        }

        // 3. Fall back to system PATH
        #[cfg(target_os = "windows")]
        let which_check = hidden_command("where").arg(&exe_name).output();
        #[cfg(not(target_os = "windows"))]
        let which_check = hidden_command("which").arg(&exe_name).output();

        if let Ok(output) = which_check {
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                if let Some(first_line) = stdout.lines().next() {
                    let p = std::path::PathBuf::from(first_line.trim());
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }

        None
    }

    /// How long an njb helper may run before it is killed. Listing a large library takes a while;
    /// everything else is a handful of small USB transactions.
    fn njb_timeout(program: &str) -> Duration {
        match program {
            "njb-tracks" | "njb-playlists" => Duration::from_secs(180),
            _ => Duration::from_secs(15),
        }
    }

    /// Run a command, capturing its output, and kill it if it runs past `timeout`.
    /// Returns Ok(None) on timeout.
    /// `on_stdout` sees stdout as it arrives (for progress output); the full output is still returned.
    /// `stdin_text`, if given, is written to the child's stdin (for tools that prompt, like setowner).
    fn output_with_timeout(
        mut cmd: std::process::Command,
        timeout: Duration,
        mut on_stdout: Option<Box<dyn FnMut(&str) + Send>>,
        stdin_text: Option<String>,
    ) -> std::io::Result<Option<std::process::Output>> {
        use std::io::{Read, Write};
        use std::process::Stdio;

        let stdin_mode = if stdin_text.is_some() { Stdio::piped() } else { Stdio::null() };
        cmd.stdin(stdin_mode).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn()?;

        // Write on a thread and close the pipe, so a child that never reads can't block us
        if let (Some(text), Some(mut stdin)) = (stdin_text, child.stdin.take()) {
            std::thread::spawn(move || {
                let _ = stdin.write_all(text.as_bytes());
            });
        }

        // Drain both pipes on their own threads so a chatty child can't block on a full pipe
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let out_reader = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(s) = stdout.as_mut() {
                let mut chunk = [0u8; 4096];
                loop {
                    match s.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(cb) = on_stdout.as_mut() {
                                cb(&String::from_utf8_lossy(&chunk[..n]));
                            }
                        }
                    }
                }
            }
            buf
        });
        let err_reader = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(s) = stderr.as_mut() {
                let _ = s.read_to_end(&mut buf);
            }
            buf
        });

        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = child.try_wait()? {
                let stdout = out_reader.join().unwrap_or_default();
                let stderr = err_reader.join().unwrap_or_default();
                return Ok(Some(std::process::Output { status, stdout, stderr }));
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                // Don't block on wait(): a helper stuck inside a USB driver call can't exit until the
                // device is unplugged. Reap it in the background instead (the reader threads end with it).
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Run an njb command with NJB_MUTEX held and UTF-8 environment variable set
    fn run_njb(program: &str, args: &[&str]) -> Option<std::process::Output> {
        Self::run_njb_with(program, args, Self::njb_timeout(program), None, None)
    }

    /// `run_njb` with an explicit timeout, an optional stdout callback and optional stdin text
    fn run_njb_with(
        program: &str,
        args: &[&str],
        timeout: Duration,
        on_stdout: Option<Box<dyn FnMut(&str) + Send>>,
        stdin_text: Option<String>,
    ) -> Option<std::process::Output> {
        let tool_path = Self::resolve_njb_tool(program)?;
        let _guard = NJB_MUTEX.lock().unwrap();
        let full_cmd = format!("{} {}", program, args.join(" "));
        if NJB_WEDGED.load(Ordering::SeqCst) {
            log_debug(format!(
                "run_njb '{}' skipped: an earlier njb command hung; unplug and reconnect the device",
                full_cmd
            ));
            return None;
        }
        // Give the USB bus 50ms to settle between commands
        std::thread::sleep(Duration::from_millis(50));
        let mut cmd = hidden_command(tool_path.to_str().unwrap_or(program));
        cmd.env("LANG", "en_US.UTF-8");
        for arg in args {
            cmd.arg(arg);
        }
        match Self::output_with_timeout(cmd, timeout, on_stdout, stdin_text) {
            Ok(None) => {
                NJB_WEDGED.store(true, Ordering::SeqCst);
                log_debug(format!(
                    "run_njb '{}' timed out after {}s and was killed; pausing njb commands until the device is reconnected",
                    full_cmd,
                    timeout.as_secs()
                ));
                None
            }
            Ok(Some(output)) => {
                let stdout_preview = String::from_utf8_lossy(&output.stdout);
                let stderr_preview = String::from_utf8_lossy(&output.stderr);
                let preview = |text: &str| -> String {
                    let line = text.lines().next().unwrap_or("<empty>").trim();
                    let line = line.rsplit('\r').next().unwrap_or(line);
                    line.chars().take(160).collect()
                };
                let first_stdout = preview(&stdout_preview);
                let first_stderr = preview(&stderr_preview);
                log_debug(format!(
                    "run_njb '{}' -> status: {}, stdout_lines: {}, stdout[0]: '{}', stderr[0]: '{}'",
                    full_cmd,
                    output.status,
                    stdout_preview.lines().count(),
                    first_stdout,
                    first_stderr
                ));
                Some(output)
            }
            Err(e) => {
                log_debug(format!("run_njb '{}' failed to spawn: {}", full_cmd, e));
                None
            }
        }
    }
    /// Copy a track off the device so the computer can play it, returning the file's bytes.
    /// Copies are cached in the temp folder, keyed by track id and size.
    pub fn fetch_track_audio(track_id: u32) -> Result<Vec<u8>, String> {
        let track = HARDWARE_CACHE
            .lock()
            .unwrap()
            .tracks
            .iter()
            .find(|t| t.id == track_id)
            .cloned()
            .ok_or_else(|| "That track isn't in the device's track list. Try refreshing the tracks.".to_string())?;

        let ext = match track.codec.to_uppercase().as_str() {
            "MP3" => "mp3",
            "WAV" => "wav",
            // Converted to WAV below with Windows' own decoder
            "WMA" if crate::protocol::wma::CAN_DECODE => "wma",
            "WMA" => return Err(crate::protocol::wma::CANT_DECODE_HERE.to_string()),
            other => {
                return Err(format!(
                    "{} tracks can't be played on the computer; only MP3, WMA and WAV can.",
                    other
                ))
            }
        };

        let cache_dir = std::env::temp_dir().join("dell-dj-manager").join("audio");
        std::fs::create_dir_all(&cache_dir)
            .map_err(|e| format!("Couldn't create the audio cache folder: {}", e))?;
        let size = track.filesize_bytes;
        let final_path = cache_dir.join(format!("{}-{}.{}", track_id, size, ext));

        let cached_ok = size > 0
            && std::fs::metadata(&final_path).map(|m| m.len() == size).unwrap_or(false);
        if !cached_ok {
            let part_path = final_path.with_extension("part");
            AUDIO_PROGRESS.store(0, Ordering::SeqCst);
            Self::copy_track_off_device(
                &track,
                &part_path,
                Box::new(|pct| AUDIO_PROGRESS.store(pct, Ordering::SeqCst)),
            )?;
            std::fs::rename(&part_path, &final_path)
                .map_err(|e| format!("Couldn't save the copied track: {}", e))?;
            Self::prune_audio_cache(&cache_dir);
        }

        let bytes = if ext == "wma" {
            // The cache keeps the small WMA; it's decoded (a second or so) each time it plays
            if crate::protocol::wma::file_is_drm_protected(&final_path) {
                return Err(
                    "it's copy-protected (DRM), like songs bought from online stores at the time, so it can only play on the Dell DJ itself."
                        .to_string(),
                );
            }
            crate::protocol::wma::decode_to_wav(&final_path)?
        } else {
            std::fs::read(&final_path).map_err(|e| format!("Couldn't read the copied track: {}", e))?
        };
        AUDIO_PROGRESS.store(100, Ordering::SeqCst);
        Ok(bytes)
    }

    /// Copy a track's file off the device to `out` with njb-gettr, reporting percent done.
    ///
    /// libnjb opens `out` with the ANSI `open()`, so on Windows it must be a plain path (the temp
    /// folder); callers move the file to its real destination afterwards with Unicode-safe calls.
    pub fn copy_track_off_device(
        track: &Track,
        out: &Path,
        mut on_percent: Box<dyn FnMut(u8) + Send>,
    ) -> Result<(), String> {
        let _ = std::fs::remove_file(out);
        let out_str = out
            .to_str()
            .ok_or_else(|| "The temporary copy path isn't valid text.".to_string())?
            .to_string();

        let on_stdout: Box<dyn FnMut(&str) + Send> = Box::new(move |chunk: &str| {
            if let Some(pct) = Self::parse_gettr_progress(chunk) {
                on_percent(pct);
            }
        });

        // Allow 30s plus ~150 KB/s of transfer; a stalled copy wedges like any other njb call
        let size = track.filesize_bytes;
        let timeout = Duration::from_secs(30 + size / 150_000);
        let id_str = track.id.to_string();
        let size_str = size.to_string();
        let mut args: Vec<&str> = Vec::new();
        if size > 0 {
            // Passing the size skips gettr's scan of the whole library
            args.extend(["-s", size_str.as_str()]);
        }
        args.extend([id_str.as_str(), out_str.as_str()]);

        let output = Self::run_njb_with("njb-gettr", &args, timeout, Some(on_stdout), None).ok_or_else(|| {
            if NJB_WEDGED.load(Ordering::SeqCst) {
                "The Dell DJ stopped responding.".to_string()
            } else {
                "Couldn't copy the track from the Dell DJ (see Logs).".to_string()
            }
        })?;

        // gettr exits 0 even when the copy fails, so check what actually landed on disk
        let got = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
        if got == 0 || (size > 0 && got != size) {
            let _ = std::fs::remove_file(out);
            let err = String::from_utf8_lossy(&output.stderr);
            let reason = err.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("incomplete copy");
            return Err(format!("Couldn't copy the track from the Dell DJ: {}", reason));
        }
        Ok(())
    }

    /// Tracks and playlists as last read from the connected device
    pub fn cached_hardware_library() -> (Vec<Track>, Vec<Playlist>) {
        let cache = HARDWARE_CACHE.lock().unwrap();
        (cache.tracks.clone(), cache.playlists.clone())
    }

    /// True once a device command has hung (cleared when the device is reconnected)
    pub fn is_device_wedged() -> bool {
        NJB_WEDGED.load(Ordering::SeqCst)
    }

    /// Latest percentage in a chunk of gettr output, which prints
    /// "Progress: <sent> of <total> (<pct>%)\r" repeatedly as it copies
    pub fn parse_gettr_progress(chunk: &str) -> Option<u8> {
        chunk.split('\r').rev().find_map(|line| {
            let open = line.rfind('(')?;
            let rest = &line[open + 1..];
            let pct = rest.split('%').next()?;
            if !rest.contains('%') {
                return None;
            }
            pct.trim().parse::<u8>().ok().map(|p| p.min(100))
        })
    }

    pub fn track_audio_progress() -> u8 {
        AUDIO_PROGRESS.load(Ordering::SeqCst)
    }

    /// Keep only the most recently copied tracks
    fn prune_audio_cache(dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().map_or(false, |x| x != "part"))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        files.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, path) in files.into_iter().skip(AUDIO_CACHE_KEEP) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Run a helper that changes the device (upload, delete, owner, playlists).
    ///
    /// libnjb's sample tools often exit 0 even when the device refused the change, and report the
    /// failure only on stderr (deltr, pl and sendtr all do), so any stderr output counts as failure.
    fn run_njb_write(
        program: &str,
        args: &[&str],
        timeout: Duration,
        stdin_text: Option<String>,
    ) -> Result<std::process::Output, String> {
        if Self::resolve_njb_tool(program).is_none() {
            return Err(format!("{} wasn't found in the app's install folder. Try reinstalling.", program));
        }
        if NJB_WEDGED.load(Ordering::SeqCst) {
            return Err("An earlier command to the Dell DJ got stuck. Unplug the player, plug it back in, and try again.".to_string());
        }
        let output = Self::run_njb_with(program, args, timeout, None, stdin_text).ok_or_else(|| {
            if NJB_WEDGED.load(Ordering::SeqCst) {
                "The Dell DJ stopped responding. Unplug the player, plug it back in, and try again.".to_string()
            } else {
                format!("Couldn't run {} (see Logs).", program)
            }
        })?;
        Self::check_njb_write_output(&output)?;
        Ok(output)
    }

    /// The failure text from a write helper's output, if it failed
    fn check_njb_write_output(output: &std::process::Output) -> Result<(), String> {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let errors: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if !errors.is_empty() {
            return Err(format!("The Dell DJ reported: {}", errors.join("; ")));
        }
        if !output.status.success() {
            return Err(format!("The command failed ({}).", output.status));
        }
        Ok(())
    }

    /// Track id from sendtr's "NJB track ID:    <id>" success line
    fn parse_sendtr_track_id(stdout: &str) -> Option<u32> {
        stdout
            .lines()
            .find_map(|l| l.trim().strip_prefix("NJB track ID:"))
            .and_then(|rest| rest.trim().parse().ok())
    }

    pub fn has_system_libnjb() -> bool {
        Self::resolve_njb_tool("njb-handshake").is_some()
            || Self::resolve_njb_tool("njb-tracks").is_some()
            || Self::resolve_njb_tool("njb-getowner").is_some()
    }

    /// Forget per-connection state once the device is unplugged, so the next connection
    /// re-reads device info and njb commands are allowed again.
    fn reset_connection_state() {
        if NJB_WEDGED.swap(false, Ordering::SeqCst) {
            log_debug("device disconnected: resuming njb commands");
        }
        let mut cache = HARDWARE_CACHE.lock().unwrap();
        cache.info_loaded = false;
        cache.last_info_attempt = None;
        cache.info_attempts = 0;
    }

    /// Mark device info stale so the next status poll re-reads it (e.g. free space after an upload)
    fn invalidate_device_info() {
        let mut cache = HARDWARE_CACHE.lock().unwrap();
        cache.info_loaded = false;
        cache.last_info_attempt = None;
        cache.info_attempts = 0;
    }

    /// Read handshake, owner and usage from the device into HARDWARE_CACHE
    fn refresh_device_info() {
        {
            let mut cache = HARDWARE_CACHE.lock().unwrap();
            cache.last_info_attempt = Some(Instant::now());
            cache.info_attempts += 1;
        }

        let mut model_name = None;
        let mut firmware = None;
        let mut battery = None;
        let mut charging = None;
        let mut external_power = None;
        if let Some(hs_out) = Self::run_njb("njb-handshake", &[]) {
            let hs_str = String::from_utf8_lossy(&hs_out.stdout);
            // Power lines straight from the device, for diagnosing charging
            for line in hs_str.lines().map(str::trim) {
                if line.contains("auxiliary power") || line.contains("auxilary power") || line.contains("charging") || line.starts_with("Battery level") {
                    log_debug(format!("njb-handshake: {}", line));
                }
                if line.contains("is on auxiliary power") {
                    external_power = Some(true);
                } else if line.contains("disconnected from auxiliary power") {
                    external_power = Some(false);
                }
            }
            let (prod, fw, bat, chg) = Self::parse_handshake_output(&hs_str);
            model_name = prod.map(|p| format!("{} (Hardware Connected)", p));
            firmware = fw;
            battery = bat;
            charging = chg;
        }

        let owner = Self::run_njb("njb-getowner", &[]).and_then(|out| {
            Self::extract_owner_from_getowner_output(&String::from_utf8_lossy(&out.stdout))
        });

        let mut total_mb = None;
        let mut free_mb = None;
        if let Some(usage_out) = Self::run_njb("njb-getusage", &[]) {
            for line in String::from_utf8_lossy(&usage_out.stdout).lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("Total bytes on jukebox:") {
                    total_mb = Self::extract_mb_from_usage_line(trimmed);
                } else if trimmed.starts_with("Free bytes on jukebox:") {
                    free_mb = Self::extract_mb_from_usage_line(trimmed);
                }
            }
        }

        // Pick a capacity-specific name when the handshake only gave the generic one
        if model_name.as_deref() == Some("Dell Digital Jukebox (Hardware Connected)") {
            if let Some(total) = total_mb {
                model_name = Some(if total <= 16_500 {
                    "Dell Digital Jukebox 15GB (Hardware Connected)".to_string()
                } else {
                    "Dell Digital Jukebox 20GB (Hardware Connected)".to_string()
                });
            }
        }

        let mut cache = HARDWARE_CACHE.lock().unwrap();
        if model_name.is_some() { cache.model_name = model_name; }
        if firmware.is_some() { cache.firmware_version = firmware; }
        if battery.is_some() { cache.battery_percent = battery; }
        if charging.is_some() { cache.is_charging = charging; }
        if external_power.is_some() { cache.external_power = external_power; }
        if owner.is_some() { cache.owner_name = owner; }
        if total_mb.is_some() { cache.total_space_mb = total_mb; }
        if free_mb.is_some() { cache.free_space_mb = free_mb; }
        // Any answer counts: njb-handshake exits non-zero if a single optional query (e.g. battery level)
        // fails, and retrying it just re-docks the device every 30s.
        let got_any = cache.model_name.is_some() || cache.owner_name.is_some() || cache.total_space_mb.is_some();
        cache.info_loaded = got_any;
        log_debug(format!(
            "refresh_device_info: attempt {} {}",
            cache.info_attempts,
            if got_any { "loaded device info" } else { "got nothing back" }
        ));
    }

    /// Read device info on a background thread unless one is already running
    fn spawn_device_info_refresh() {
        if INFO_REFRESH_RUNNING
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        std::thread::spawn(|| {
            Self::refresh_device_info();
            INFO_REFRESH_RUNNING.store(false, Ordering::SeqCst);
        });
    }

    /// Get current device status (either physical hardware or simulated)
    pub fn get_status(force_simulation: bool) -> DeviceStatus {
        let hardware_connected = Self::is_hardware_connected();

        if hardware_connected && !force_simulation {
            // Physical hardware path
            let mut status = DeviceStatus {
                connected: true,
                model_name: "Dell Digital Jukebox 15GB (Hardware Connected)".to_string(),
                owner_name: "Dell DJ User".to_string(),
                firmware_version: "v1.10.x".to_string(),
                battery_percent: 100,
                is_charging: false,
                total_space_mb: 14_305,
                free_space_mb: 11_000,
                tracks_count: 0,
                playlists_count: 0,
                is_simulated: false,
                connection_mode: "Hardware (USB PDE Protocol)".to_string(),
                device_info_loading: false,
                external_power: None,
            };

            // Device info (handshake/owner/usage) is read once per connection, on a background thread:
            // each njb call is a USB session, and a status poll must return right away so the UI
            // can show loading placeholders as soon as the device is plugged in.
            if Self::has_system_libnjb() {
                let (should_query, gave_up) = {
                    let cache = HARDWARE_CACHE.lock().unwrap();
                    let gave_up = cache.info_attempts >= MAX_INFO_ATTEMPTS;
                    let should_query = !cache.info_loaded
                        && !gave_up
                        && cache
                            .last_info_attempt
                            .map_or(true, |t| t.elapsed() >= DEVICE_INFO_RETRY);
                    (should_query, gave_up)
                };
                if should_query {
                    Self::spawn_device_info_refresh();
                }

                let cache = HARDWARE_CACHE.lock().unwrap();
                status.device_info_loading = !cache.info_loaded
                    && !gave_up
                    && !NJB_WEDGED.load(Ordering::SeqCst);
                if let Some(o) = &cache.owner_name { status.owner_name = o.clone(); }
                if let Some(f) = &cache.firmware_version { status.firmware_version = f.clone(); }
                if let Some(m) = &cache.model_name { status.model_name = m.clone(); }
                if let Some(t) = cache.total_space_mb { status.total_space_mb = t; }
                if let Some(fr) = cache.free_space_mb { status.free_space_mb = fr; }
                if let Some(b) = cache.battery_percent { status.battery_percent = b; }
                if let Some(c) = cache.is_charging { status.is_charging = c; }
                status.external_power = cache.external_power;
                if !cache.tracks.is_empty() { status.tracks_count = cache.tracks.len(); }
                if !cache.playlists.is_empty() { status.playlists_count = cache.playlists.len(); }
            }

            status
        } else {
            if !hardware_connected {
                Self::reset_connection_state();
            }
            // Simulator path
            let sim = SIMULATOR.lock().unwrap();
            sim.status.clone()
        }
    }

    /// List all tracks on the device
    pub fn list_tracks(force_simulation: bool) -> Vec<Track> {
        let hardware_connected = Self::is_hardware_connected();

        if hardware_connected && !force_simulation {
            if Self::has_system_libnjb() {
                // Pass -E to request extended tags from libnjb
                if let Some(output) = Self::run_njb("njb-tracks", &["-E"]) {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    let parsed = Self::parse_njb_tracks_output(&stdout);
                    log_debug(format!(
                        "list_tracks: njb-tracks -E returned {} stdout bytes, parsed {} tracks",
                        output.stdout.len(),
                        parsed.len()
                    ));
                    if !parsed.is_empty() {
                        let mut cache = HARDWARE_CACHE.lock().unwrap();
                        cache.tracks = parsed.clone();
                        return parsed;
                    }
                }
                // Fallback to standard njb-tracks without -E if -E returned no tracks
                if let Some(output) = Self::run_njb("njb-tracks", &[]) {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    let parsed = Self::parse_njb_tracks_output(&stdout);
                    log_debug(format!(
                        "list_tracks: njb-tracks fallback returned {} stdout bytes, parsed {} tracks",
                        output.stdout.len(),
                        parsed.len()
                    ));
                    if !parsed.is_empty() {
                        let mut cache = HARDWARE_CACHE.lock().unwrap();
                        cache.tracks = parsed.clone();
                        return parsed;
                    }
                }
            }
            // Return cached tracks if available rather than wiping the table on a transient glitch
            let cache = HARDWARE_CACHE.lock().unwrap();
            return cache.tracks.clone();
        }

        // Only simulated mode returns simulated placeholder tracks
        let sim = SIMULATOR.lock().unwrap();
        sim.tracks.clone()
    }

    /// Upload an audio track from the local computer to the Dell DJ
    pub fn upload_track(file_path: &str, force_simulation: bool) -> Result<Track, String> {
        let path = Path::new(file_path);
        if !path.exists() {
            return Err(format!("File does not exist: {}", file_path));
        }

        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("track.mp3")
            .to_string();

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        let codec = match ext.as_str() {
            "mp3" => "MP3",
            "wma" => "WMA",
            "wav" => "WAV",
            _ => "MP3",
        };

        // Extract metadata using ID3 tag reader
        let mut title = filename.trim_end_matches(&format!(".{}", ext)).to_string();
        let mut artist = "Unknown Artist".to_string();
        let mut album = "Unknown Album".to_string();
        let mut genre = "Unknown Genre".to_string();
        let mut year = 2004;
        let mut track_nr = 1;
        let mut length_sec = 210;
        let bitrate_kbps = 192;

        if let Ok(tag) = Tag::read_from_path(path) {
            if let Some(t) = tag.title() {
                title = t.to_string();
            }
            if let Some(a) = tag.artist() {
                artist = a.to_string();
            }
            if let Some(al) = tag.album() {
                album = al.to_string();
            }
            if let Some(g) = tag.genre() {
                genre = g.to_string();
            }
            if let Some(y) = tag.year() {
                year = y as u16;
            }
            if let Some(tr) = tag.track() {
                track_nr = tr as u16;
            }
            if let Some(dur) = tag.duration() {
                length_sec = dur / 1000;
            }
        }

        let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
        let filesize_bytes = metadata.len();

        let hardware_connected = Self::is_hardware_connected();

        if hardware_connected && !force_simulation && Self::has_system_libnjb() {
            let track_nr_str = track_nr.to_string();
            let length_str = length_sec.to_string();
            // Allow 30s plus ~150 KB/s of transfer
            let timeout = Duration::from_secs(30 + filesize_bytes / 150_000);
            let output = Self::run_njb_write(
                "njb-sendtr",
                &[
                    "-q", "-t", &title, "-a", &artist, "-l", &album, "-c", codec, "-g", &genre,
                    "-n", &track_nr_str, "-d", &length_str, file_path,
                ],
                timeout,
                None,
            )
            .map_err(|e| format!("Couldn't send the track: {}", e))?;

            // sendtr exits 0 even when the device refuses the track; only this line means it worked
            let new_id = Self::parse_sendtr_track_id(&String::from_utf8_lossy(&output.stdout))
                .ok_or_else(|| "Couldn't send the track: the Dell DJ didn't confirm it (see Logs).".to_string())?;

            // Invalidate track cache to force fresh reload
            Self::invalidate_device_info();
            let mut cache = HARDWARE_CACHE.lock().unwrap();
            cache.tracks.clear();

            return Ok(Track {
                id: new_id,
                title,
                artist,
                album,
                genre,
                year,
                track_nr,
                length_sec,
                bitrate_kbps,
                filesize_bytes,
                filename,
                codec: codec.to_string(),
            });
        }

        // Simulator path
        let mut sim = SIMULATOR.lock().unwrap();
        let new_id = sim.next_track_id();
        let track = Track {
            id: new_id,
            title,
            artist,
            album,
            genre,
            year,
            track_nr,
            length_sec,
            bitrate_kbps,
            filesize_bytes,
            filename,
            codec: codec.to_string(),
        };
        sim.add_track(track.clone());
        Ok(track)
    }

    /// Delete a track by ID
    pub fn delete_track(track_id: u32, force_simulation: bool) -> Result<(), String> {
        let hardware_connected = Self::is_hardware_connected();

        if hardware_connected && !force_simulation && Self::has_system_libnjb() {
            let id_str = track_id.to_string();
            Self::run_njb_write("njb-deltr", &[&id_str], Duration::from_secs(30), None)
                .map_err(|e| format!("Couldn't delete the track: {}", e))?;

            Self::invalidate_device_info();
            let mut cache = HARDWARE_CACHE.lock().unwrap();
            cache.tracks.retain(|t| t.id != track_id);
            return Ok(());
        }

        let mut sim = SIMULATOR.lock().unwrap();
        sim.delete_track(track_id)
    }

    /// Set owner string on device
    pub fn set_owner_name(new_name: &str, force_simulation: bool) -> Result<(), String> {
        let hardware_connected = Self::is_hardware_connected();

        if hardware_connected && !force_simulation && Self::has_system_libnjb() {
            // setowner prompts for the new name on stdin
            Self::run_njb_write("njb-setowner", &[], Duration::from_secs(15), Some(format!("{}\n", new_name)))
                .map_err(|e| format!("Couldn't change the owner name: {}", e))?;

            let mut cache = HARDWARE_CACHE.lock().unwrap();
            cache.owner_name = Some(new_name.to_string());
            return Ok(());
        }

        let mut sim = SIMULATOR.lock().unwrap();
        sim.set_owner_name(new_name);
        Ok(())
    }

    /// List playlists
    pub fn list_playlists(force_simulation: bool) -> Vec<Playlist> {
        let hardware_connected = Self::is_hardware_connected();

        if hardware_connected && !force_simulation {
            if Self::has_system_libnjb() {
                if let Some(output) = Self::run_njb("njb-playlists", &[]) {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    let parsed = Self::parse_njb_playlists_output(&stdout);
                    if !parsed.is_empty() {
                        let mut cache = HARDWARE_CACHE.lock().unwrap();
                        cache.playlists = parsed.clone();
                        return parsed;
                    }
                }
            }
            let cache = HARDWARE_CACHE.lock().unwrap();
            return cache.playlists.clone();
        }

        let sim = SIMULATOR.lock().unwrap();
        sim.playlists.clone()
    }

    /// Create new playlist
    pub fn create_playlist(name: &str, track_ids: &[u32], force_simulation: bool) -> Result<Playlist, String> {
        let hardware_connected = Self::is_hardware_connected();

        if hardware_connected && !force_simulation && Self::has_system_libnjb() {
            let id_strs: Vec<String> = track_ids.iter().map(|t| t.to_string()).collect();
            let mut args: Vec<&str> = vec!["-c", name];
            args.extend(id_strs.iter().map(String::as_str));
            Self::run_njb_write("njb-pl", &args, Duration::from_secs(30), None)
                .map_err(|e| format!("Couldn't create the playlist: {}", e))?;

            let playlists = Self::list_playlists(false);
            if let Some(pl) = playlists.iter().find(|p| p.name == name) {
                return Ok(pl.clone());
            }

            let next_id = playlists.iter().map(|p| p.id).max().unwrap_or(0) + 1;
            return Ok(Playlist {
                id: next_id,
                name: name.to_string(),
                track_ids: track_ids.to_vec(),
            });
        }

        let mut sim = SIMULATOR.lock().unwrap();
        let next_id = sim.playlists.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        let playlist = Playlist {
            id: next_id,
            name: name.to_string(),
            track_ids: track_ids.to_vec(),
        };
        sim.playlists.push(playlist.clone());
        sim.recalculate_space();
        Ok(playlist)
    }

    /// Delete playlist
    pub fn delete_playlist(id: u32, force_simulation: bool) -> Result<(), String> {
        let hardware_connected = Self::is_hardware_connected();

        if hardware_connected && !force_simulation && Self::has_system_libnjb() {
            let playlists = Self::list_playlists(false);
            if let Some(pl) = playlists.iter().find(|p| p.id == id) {
                Self::run_njb_write("njb-pl", &["-d", &pl.name], Duration::from_secs(30), None)
                    .map_err(|e| format!("Couldn't delete the playlist: {}", e))?;

                let mut cache = HARDWARE_CACHE.lock().unwrap();
                cache.playlists.retain(|p| p.id != id);
                return Ok(());
            }
        }

        let mut sim = SIMULATOR.lock().unwrap();
        sim.playlists.retain(|p| p.id != id);
        sim.recalculate_space();
        Ok(())
    }

    /// Get current LCD display state
    pub fn get_lcd_state() -> LcdDisplayState {
        let sim = SIMULATOR.lock().unwrap();
        sim.lcd_state.clone()
    }

    /// Update simulated LCD state (e.g. user toggles play/pause, changes track or scrolls menu)
    pub fn update_lcd_state(action: &str, param: Option<String>) -> LcdDisplayState {
        let mut sim = SIMULATOR.lock().unwrap();
        match action {
            "play_pause" => {
                sim.lcd_state.is_playing = !sim.lcd_state.is_playing;
                if let Some(ref elapsed_str) = param {
                    if let Ok(elapsed) = elapsed_str.parse::<u32>() {
                        sim.lcd_state.elapsed_sec = elapsed;
                    }
                }
            }
            "select_track" => {
                if let Some(track_id_str) = param {
                    if let Ok(track_id) = track_id_str.parse::<u32>() {
                        // Prefer the device's tracks (already listed); never start a USB listing from
                        // an LCD control, it docks the device and can take minutes.
                        let found_track = HARDWARE_CACHE
                            .lock()
                            .unwrap()
                            .tracks
                            .iter()
                            .find(|t| t.id == track_id)
                            .cloned()
                            .or_else(|| sim.tracks.iter().find(|t| t.id == track_id).cloned());
                        if let Some(t) = found_track {
                            sim.lcd_state.screen_mode = "now_playing".to_string();
                            sim.lcd_state.title = t.title;
                            sim.lcd_state.subtitle = t.artist;
                            sim.lcd_state.detail = t.album;
                            sim.lcd_state.elapsed_sec = 0;
                            sim.lcd_state.total_sec = t.length_sec;
                            sim.lcd_state.is_playing = true;
                        }
                    }
                }
            }
            "scroll_up" => {
                if sim.lcd_state.scroll_index > 0 {
                    sim.lcd_state.scroll_index -= 1;
                }
            }
            "scroll_down" => {
                if sim.lcd_state.scroll_index + 1 < sim.lcd_state.menu_items.len() {
                    sim.lcd_state.scroll_index += 1;
                }
            }
            "menu_mode" => {
                sim.lcd_state.screen_mode = "menu".to_string();
            }
            "now_playing_mode" => {
                sim.lcd_state.screen_mode = "now_playing".to_string();
            }
            "status_mode" => {
                sim.lcd_state.screen_mode = "status".to_string();
            }
            "volume_up" => {
                if sim.lcd_state.volume_level < 25 {
                    sim.lcd_state.volume_level += 1;
                }
            }
            "volume_down" => {
                if sim.lcd_state.volume_level > 0 {
                    sim.lcd_state.volume_level -= 1;
                }
            }
            _ => {}
        }
        sim.lcd_state.clone()
    }

    /// Extract megabytes from njb-getusage output line
    pub fn extract_mb_from_usage_line(line: &str) -> Option<u64> {
        let trimmed = line.trim();
        if let Some(start) = trimmed.rfind('(') {
            if let Some(end) = trimmed[start..].find(" MB") {
                let mb_str = &trimmed[start + 1..start + end];
                if let Ok(mb) = mb_str.trim().parse::<u64>() {
                    return Some(mb);
                }
            }
        }
        if let Some(colon) = trimmed.find(':') {
            let rest = trimmed[colon + 1..].trim();
            let bytes_str = rest.split_whitespace().next().unwrap_or("");
            if let Ok(bytes) = bytes_str.parse::<u64>() {
                return Some(bytes / (1024 * 1024));
            }
        }
        None
    }

    /// Extract owner string from njb-getowner output
    pub fn extract_owner_from_getowner_output(stdout: &str) -> Option<String> {
        for line in stdout.lines() {
            let trimmed = line.trim();
            // Handle "Owner string: Name" as well as case-insensitive "owner:" or "owner string:"
            if let Some(pos) = trimmed.to_lowercase().find("owner string:") {
                let owner = trimmed[pos + "owner string:".len()..].trim();
                if !owner.is_empty() {
                    return Some(owner.to_string());
                }
            } else if let Some(pos) = trimmed.to_lowercase().find("owner:") {
                let owner = trimmed[pos + "owner:".len()..].trim();
                if !owner.is_empty() {
                    return Some(owner.to_string());
                }
            }
        }
        None
    }

    /// Parse handshake output for product name, firmware, battery level, charging status
    pub fn parse_handshake_output(stdout: &str) -> (Option<String>, Option<String>, Option<u8>, Option<bool>) {
        let mut product = None;
        let mut firmware = None;
        let mut battery = None;
        let mut charging = None;

        for line in stdout.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("Product name:") {
                let p = trimmed["Product name:".len()..].trim();
                if !p.is_empty() {
                    product = Some(p.to_string());
                }
            } else if trimmed.starts_with("Firmware:") {
                let fw = trimmed["Firmware:".len()..].trim();
                if !fw.is_empty() {
                    firmware = Some(format!("v{}", fw));
                }
            } else if trimmed.starts_with("Battery level:") {
                let bat = trimmed["Battery level:".len()..].trim().trim_end_matches('%');
                if let Ok(pct) = bat.parse::<u8>() {
                    battery = Some(pct);
                }
            } else if trimmed.contains("Battery is charging") {
                charging = Some(true);
            } else if trimmed.contains("Battery is not charging") {
                charging = Some(false);
            }
        }

        (product, firmware, battery, charging)
    }

    /// Parse njb-tracks output into list of Track items
    pub fn parse_njb_tracks_output(stdout: &str) -> Vec<Track> {
        let mut tracks = Vec::new();

        #[derive(Default)]
        struct RawTrack {
            id: u32,
            title: Option<String>,
            artist: Option<String>,
            album: Option<String>,
            genre: Option<String>,
            year: Option<u16>,
            track_nr: Option<u16>,
            length_sec: Option<u32>,
            filesize_bytes: Option<u64>,
            codec: Option<String>,
            filename: Option<String>,
        }

        impl RawTrack {
            fn finalize(self) -> Option<Track> {
                if self.id == 0 {
                    return None;
                }
                let title = self.title.unwrap_or_else(|| format!("Track {}", self.id));
                let artist = self.artist.unwrap_or_else(|| "Unknown Artist".to_string());
                let album = self.album.unwrap_or_else(|| "Unknown Album".to_string());
                let genre = self.genre.unwrap_or_else(|| "Unknown Genre".to_string());
                let year = self.year.unwrap_or(2004);
                let track_nr = self.track_nr.unwrap_or(1);
                let length_sec = self.length_sec.unwrap_or(180);
                let filesize_bytes = self.filesize_bytes.unwrap_or(4_000_000);
                let codec = self.codec.unwrap_or_else(|| "MP3".to_string());
                let filename = self.filename.unwrap_or_else(|| format!("{}.mp3", title));

                let bitrate_kbps = if length_sec > 0 && filesize_bytes > 0 {
                    let calc = (filesize_bytes * 8) / (length_sec as u64 * 1000);
                    (calc as u32).clamp(64, 320)
                } else {
                    192
                };

                Some(Track {
                    id: self.id,
                    title,
                    artist,
                    album,
                    genre,
                    year,
                    track_nr,
                    length_sec,
                    bitrate_kbps,
                    filesize_bytes,
                    filename,
                    codec,
                })
            }
        }

        let mut current: Option<RawTrack> = None;

        for line in stdout.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            let upper = trimmed.to_uppercase();
            if upper.starts_with("ID:") || upper.starts_with("TRACK ID:") || upper.starts_with("TRACK ID ") {
                if let Some(prev) = current.take() {
                    if let Some(t) = prev.finalize() {
                        tracks.push(t);
                    }
                }
                let mut raw = RawTrack::default();
                if let Some(colon) = trimmed.find(':') {
                    let id_str = trimmed[colon + 1..].trim();
                    let num_str = id_str.split_whitespace().next().unwrap_or("0");
                    raw.id = num_str.parse::<u32>().unwrap_or(0);
                } else if let Some(last_token) = trimmed.split_whitespace().last() {
                    raw.id = last_token.parse::<u32>().unwrap_or(0);
                }
                if raw.id > 0 {
                    current = Some(raw);
                }
                continue;
            }

            if trimmed.starts_with("---") {
                if let Some(prev) = current.take() {
                    if let Some(t) = prev.finalize() {
                        tracks.push(t);
                    }
                }
                continue;
            }

            if trimmed.starts_with("In total:") {
                break;
            }

            if let Some(ref mut raw) = current {
                if let Some(colon) = trimmed.find(':') {
                    let key = trimmed[..colon].trim().to_uppercase();
                    let val = trimmed[colon + 1..].trim().to_string();

                    match key.as_str() {
                        "TITLE" | "UNI_TITLE" => {
                            if !val.is_empty() { raw.title = Some(val); }
                        }
                        "ARTIST" | "UNI_ARTIST" => {
                            if !val.is_empty() { raw.artist = Some(val); }
                        }
                        "ALBUM" | "UNI_ALBUM" => {
                            if !val.is_empty() { raw.album = Some(val); }
                        }
                        "GENRE" | "UNI_GENRE" => {
                            if !val.is_empty() { raw.genre = Some(val); }
                        }
                        "FNAME" | "UNI_FNAME" => {
                            if !val.is_empty() { raw.filename = Some(val); }
                        }
                        "TRACK NUM" | "TRACK" | "TRACK NUMBER" => {
                            if let Ok(nr) = val.parse::<u16>() { raw.track_nr = Some(nr); }
                        }
                        "YEAR" => {
                            if let Ok(y) = val.parse::<u16>() { raw.year = Some(y); }
                        }
                        "LENGTH" | "DURATION" => {
                            if let Ok(l) = val.parse::<u32>() { raw.length_sec = Some(l); }
                        }
                        "FILE SIZE" | "FILESIZE" | "SIZE" => {
                            if let Ok(s) = val.parse::<u64>() { raw.filesize_bytes = Some(s); }
                        }
                        "CODEC" => {
                            if !val.is_empty() { raw.codec = Some(val); }
                        }
                        "BITRATE" => {
                            // Can be used if present
                        }
                        _ => {}
                    }
                }
            }
        }

        if let Some(prev) = current.take() {
            if let Some(t) = prev.finalize() {
                tracks.push(t);
            }
        }

        tracks
    }

    /// Parse njb-playlists output into list of Playlist items
    pub fn parse_njb_playlists_output(stdout: &str) -> Vec<Playlist> {
        let mut playlists = Vec::new();
        let mut current_id: u32 = 0;
        let mut current_name = String::new();
        let mut current_track_ids = Vec::new();

        for line in stdout.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("Playlist:") {
                if current_id > 0 || !current_name.is_empty() {
                    playlists.push(Playlist {
                        id: if current_id > 0 { current_id } else { (playlists.len() + 1) as u32 },
                        name: current_name.clone(),
                        track_ids: current_track_ids.clone(),
                    });
                    current_track_ids.clear();
                }
                current_name = trimmed["Playlist:".len()..].trim().to_string();
                current_id = 0;
            } else if trimmed.starts_with("ID:") {
                let id_str = trimmed["ID:".len()..].trim();
                current_id = id_str.parse::<u32>().unwrap_or(0);
            } else if trimmed.contains("- track ID") {
                if let Some(id_part) = trimmed.split("- track ID").nth(1) {
                    if let Ok(tid) = id_part.trim().parse::<u32>() {
                        current_track_ids.push(tid);
                    }
                }
            } else if trimmed.starts_with("---") {
                if current_id > 0 || !current_name.is_empty() {
                    playlists.push(Playlist {
                        id: if current_id > 0 { current_id } else { (playlists.len() + 1) as u32 },
                        name: current_name.clone(),
                        track_ids: current_track_ids.clone(),
                    });
                    current_id = 0;
                    current_name.clear();
                    current_track_ids.clear();
                }
            }
        }

        if current_id > 0 || !current_name.is_empty() {
            playlists.push(Playlist {
                id: if current_id > 0 { current_id } else { (playlists.len() + 1) as u32 },
                name: current_name,
                track_ids: current_track_ids,
            });
        }

        playlists
    }

    #[allow(dead_code)]
    pub fn parse_njb_track_line(line: &str) -> Option<Track> {
        // Fallback line parser if njb-tracks is formatted as:
        // id: 1 title: "Foo" artist: "Bar" album: "Baz" ...
        if !line.contains("Title:") && !line.contains("title") {
            return None;
        }
        Some(Track {
            id: 1,
            title: line.to_string(),
            artist: "Device Track".to_string(),
            album: "Unknown".to_string(),
            genre: "Unknown".to_string(),
            year: 2004,
            track_nr: 1,
            length_sec: 180,
            bitrate_kbps: 192,
            filesize_bytes: 4_000_000,
            filename: "track.mp3".to_string(),
            codec: "MP3".to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_parse_sendtr_track_id() {
        use super::DjManager;
        let ok = "Title:     Song\nProgress: 100 of 100 (100%)\r\nNJB track ID:    4321\n\n";
        assert_eq!(DjManager::parse_sendtr_track_id(ok), Some(4321));
        assert_eq!(DjManager::parse_sendtr_track_id("Title:     Song\n\n"), None);
    }

    #[test]
    fn test_check_njb_write_output() {
        use super::DjManager;
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt;
        let out = |code: u32, stderr: &str| std::process::Output {
            #[cfg(unix)]
            status: std::process::ExitStatus::from_raw((code as i32) << 8),
            #[cfg(windows)]
            status: std::process::ExitStatus::from_raw(code),
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
        };
        assert!(DjManager::check_njb_write_output(&out(0, "")).is_ok());
        // deltr/pl exit 0 when the device refuses; stderr is the only sign
        let err = DjManager::check_njb_write_output(&out(0, "Track not found\n")).unwrap_err();
        assert!(err.contains("Track not found"), "{}", err);
        assert!(DjManager::check_njb_write_output(&out(1, "")).is_err());
    }

    #[test]
    fn test_parse_gettr_progress() {
        use super::DjManager;
        assert_eq!(DjManager::parse_gettr_progress("Progress: 100 of 400 (25%)\r"), Some(25));
        // Several updates in one chunk: the last one wins
        assert_eq!(
            DjManager::parse_gettr_progress("Progress: 100 of 400 (25%)\rProgress: 300 of 400 (75%)\r"),
            Some(75)
        );
        // A chunk cut mid-update falls back to the last complete one
        assert_eq!(DjManager::parse_gettr_progress("Progress: 100 of 400 (25%)\rProgress: 3"), Some(25));
        assert_eq!(DjManager::parse_gettr_progress("Progress: 300 of 400 (7"), None);
        assert_eq!(DjManager::parse_gettr_progress("Locating track 12\n"), None);
    }

    use super::*;
    use std::io::Write;

    #[test]
    fn test_get_status_simulation() {
        let status = DjManager::get_status(true);
        assert!(status.is_simulated);
        assert_eq!(status.connected, true);
        assert_eq!(status.model_name, "Dell Digital Jukebox 20GB (1st Gen)");
    }

    #[test]
    fn test_list_tracks_simulation() {
        let tracks = DjManager::list_tracks(true);
        assert!(!tracks.is_empty());
        assert!(tracks.iter().any(|t| t.title == "The Middle"));
    }

    #[test]
    fn test_playlist_crud_simulation() {
        let initial_playlists = DjManager::list_playlists(true);
        let initial_count = initial_playlists.len();

        let created = DjManager::create_playlist("Test Playlist", &[1, 2, 3], true)
            .expect("failed to create playlist");
        assert_eq!(created.name, "Test Playlist");
        assert_eq!(created.track_ids, vec![1, 2, 3]);

        let after_create = DjManager::list_playlists(true);
        assert_eq!(after_create.len(), initial_count + 1);

        let delete_res = DjManager::delete_playlist(created.id, true);
        assert!(delete_res.is_ok());

        let after_delete = DjManager::list_playlists(true);
        assert_eq!(after_delete.len(), initial_count);
    }

    #[test]
    fn test_lcd_state_play_pause() {
        let initial = DjManager::get_lcd_state();
        let was_playing = initial.is_playing;

        let toggled = DjManager::update_lcd_state("play_pause", None);
        assert_eq!(toggled.is_playing, !was_playing);

        // Toggle back with elapsed position preserved
        let restored = DjManager::update_lcd_state("play_pause", Some("45".to_string()));
        assert_eq!(restored.is_playing, was_playing);
        assert_eq!(restored.elapsed_sec, 45);
    }

    #[test]
    fn test_lcd_state_select_track() {
        // Select track 1: "The Middle" by "Jimmy Eat World"
        let state = DjManager::update_lcd_state("select_track", Some("1".to_string()));
        assert_eq!(state.screen_mode, "now_playing");
        assert_eq!(state.title, "The Middle");
        assert_eq!(state.subtitle, "Jimmy Eat World");
        assert_eq!(state.detail, "Bleed American");
        assert_eq!(state.elapsed_sec, 0);
        assert_eq!(state.total_sec, 166);
        assert!(state.is_playing);
    }

    #[test]
    fn test_lcd_state_select_track_invalid() {
        let before = DjManager::get_lcd_state();
        let state = DjManager::update_lcd_state("select_track", Some("99999".to_string()));
        assert_eq!(state.title, before.title);
    }

    #[test]
    fn test_lcd_state_scroll() {
        // Reset to 0
        while DjManager::get_lcd_state().scroll_index > 0 {
            DjManager::update_lcd_state("scroll_up", None);
        }
        assert_eq!(DjManager::get_lcd_state().scroll_index, 0);

        // Scroll up at 0 does nothing
        let s0 = DjManager::update_lcd_state("scroll_up", None);
        assert_eq!(s0.scroll_index, 0);

        // Scroll down
        let s1 = DjManager::update_lcd_state("scroll_down", None);
        assert_eq!(s1.scroll_index, 1);

        // Scroll up
        let s2 = DjManager::update_lcd_state("scroll_up", None);
        assert_eq!(s2.scroll_index, 0);
    }

    #[test]
    fn test_lcd_screen_modes() {
        let m = DjManager::update_lcd_state("menu_mode", None);
        assert_eq!(m.screen_mode, "menu");

        let s = DjManager::update_lcd_state("status_mode", None);
        assert_eq!(s.screen_mode, "status");

        let p = DjManager::update_lcd_state("now_playing_mode", None);
        assert_eq!(p.screen_mode, "now_playing");
    }

    #[test]
    fn test_lcd_volume_control() {
        let state = DjManager::get_lcd_state();
        let initial_vol = state.volume_level;

        let v_up = DjManager::update_lcd_state("volume_up", None);
        if initial_vol < 25 {
            assert_eq!(v_up.volume_level, initial_vol + 1);
        }

        let v_down = DjManager::update_lcd_state("volume_down", None);
        assert_eq!(v_down.volume_level, initial_vol);
    }

    #[test]
    fn test_lcd_unknown_action() {
        let before = DjManager::get_lcd_state();
        let after = DjManager::update_lcd_state("non_existent_action", None);
        assert_eq!(before.screen_mode, after.screen_mode);
        assert_eq!(before.volume_level, after.volume_level);
    }

    #[test]
    fn test_parse_njb_track_line() {
        assert!(DjManager::parse_njb_track_line("Some random line with no matching field").is_none());
        let parsed = DjManager::parse_njb_track_line("Track 1 | Title: My Song | Artist: Me");
        assert!(parsed.is_some());
        let track = parsed.unwrap();
        assert_eq!(track.artist, "Device Track");
    }

    #[test]
    fn test_upload_track_missing_file() {
        let res = DjManager::upload_track("/path/to/definitely/nonexistent/song.mp3", true);
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("File does not exist"));
    }

    #[test]
    fn test_upload_track_simulation_path() {
        let temp_dir = std::env::temp_dir();
        let test_file = temp_dir.join("test_upload_track.mp3");
        let mut file = std::fs::File::create(&test_file).expect("failed to create temp file");
        file.write_all(b"ID3 dummy audio content").expect("failed to write temp file");

        let res = DjManager::upload_track(test_file.to_str().unwrap(), true);
        assert!(res.is_ok());
        let track = res.unwrap();
        assert_eq!(track.filename, "test_upload_track.mp3");
        assert_eq!(track.codec, "MP3");

        let _ = std::fs::remove_file(&test_file);
    }

    #[test]
    fn test_set_owner_name_simulation() {
        let res = DjManager::set_owner_name("My DJ New", true);
        assert!(res.is_ok());
        let status = DjManager::get_status(true);
        assert_eq!(status.owner_name, "My DJ New");
    }

    #[test]
    fn test_extract_mb_from_usage_line() {
        assert_eq!(
            DjManager::extract_mb_from_usage_line("Total bytes on jukebox: 15000000000 (14305 MB)"),
            Some(14305)
        );
        assert_eq!(
            DjManager::extract_mb_from_usage_line("Free bytes on jukebox: 11000000000 (10490 MB)"),
            Some(10490)
        );
        assert_eq!(
            DjManager::extract_mb_from_usage_line("Total bytes on jukebox: 20000000000 (19073 MB)"),
            Some(19073)
        );
        assert_eq!(
            DjManager::extract_mb_from_usage_line("Total bytes on jukebox: 15000000000"),
            Some(14305)
        );
        assert_eq!(DjManager::extract_mb_from_usage_line("Random error text"), None);
    }

    #[test]
    fn test_extract_owner_from_getowner_output() {
        let stdout = "Owner string: Chris Yuska\n";
        assert_eq!(
            DjManager::extract_owner_from_getowner_output(stdout),
            Some("Chris Yuska".to_string())
        );

        let failure = "could not locate any jukeboxes\n";
        assert_eq!(DjManager::extract_owner_from_getowner_output(failure), None);
    }

    #[test]
    fn test_parse_handshake_output() {
        let stdout = r#"
            Device 1:
                Product name: Dell Digital Jukebox
                Firmware: 1.10.05
                Battery level: 92%
                Battery is charging
        "#;
        let (prod, fw, bat, chg) = DjManager::parse_handshake_output(stdout);
        assert_eq!(prod, Some("Dell Digital Jukebox".to_string()));
        assert_eq!(fw, Some("v1.10.05".to_string()));
        assert_eq!(bat, Some(92));
        assert_eq!(chg, Some(true));
    }

    #[test]
    fn test_parse_njb_tracks_output() {
        let stdout = r#"
ID: 101
TITLE: All The Small Things
ARTIST: blink-182
ALBUM: Enema of the State
GENRE: Pop Punk
YEAR: 1999
TRACK NUM: 8
LENGTH: 168
FILE SIZE: 4038656
CODEC: MP3
----------------------------------
ID: 102
UNI_TITLE: What's My Age Again?
UNI_ARTIST: blink-182
UNI_ALBUM: Enema of the State
UNI_GENRE: Pop Punk
YEAR: 1999
TRACK NUM: 5
LENGTH: 148
FILE SIZE: 3550000
CODEC: MP3
----------------------------------
In total: 2 tracks.
"#;
        let tracks = DjManager::parse_njb_tracks_output(stdout);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].id, 101);
        assert_eq!(tracks[0].title, "All The Small Things");
        assert_eq!(tracks[0].artist, "blink-182");
        assert_eq!(tracks[0].album, "Enema of the State");
        assert_eq!(tracks[0].year, 1999);
        assert_eq!(tracks[0].track_nr, 8);
        assert_eq!(tracks[0].length_sec, 168);
        assert_eq!(tracks[0].filesize_bytes, 4038656);
        assert_eq!(tracks[0].codec, "MP3");

        assert_eq!(tracks[1].id, 102);
        assert_eq!(tracks[1].title, "What's My Age Again?");
        assert_eq!(tracks[1].artist, "blink-182");
    }

    #[test]
    fn test_parse_njb_playlists_output() {
        let stdout = r#"
Playlist: 90s Hits
ID:       1
Tracks:   2
State:    0
    1 - track ID 101
    2 - track ID 102
----------------------------------
Playlist: Road Trip
ID:       2
Tracks:   1
State:    0
    1 - track ID 101
----------------------------------
Total: 2 playlists
"#;
        let playlists = DjManager::parse_njb_playlists_output(stdout);
        assert_eq!(playlists.len(), 2);
        assert_eq!(playlists[0].id, 1);
        assert_eq!(playlists[0].name, "90s Hits");
        assert_eq!(playlists[0].track_ids, vec![101, 102]);

        assert_eq!(playlists[1].id, 2);
        assert_eq!(playlists[1].name, "Road Trip");
        assert_eq!(playlists[1].track_ids, vec![101]);
    }
}
