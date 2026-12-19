use crate::models::{DeviceStatus, LcdDisplayState, Playlist, TagEdit, Track};
#[cfg(target_os = "windows")]
use crate::protocol::hidden_command;
use crate::protocol::njb::{self, TagValue, TrackTag};
use crate::protocol::simulator::SIMULATOR;
use once_cell::sync::Lazy;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Progress (0-100) of the track currently being copied off the device for playback
static AUDIO_PROGRESS: AtomicU8 = AtomicU8::new(0);

/// Copied tracks kept on disk so replaying (or going back to) a song doesn't copy it again
const AUDIO_CACHE_KEEP: usize = 20;

/// Set while a background thread is reading device info, so status polls never start a second one
static INFO_REFRESH_RUNNING: AtomicBool = AtomicBool::new(false);

/// How long to wait before retrying a device-info read that got nothing back
const DEVICE_INFO_RETRY: Duration = Duration::from_secs(30);

/// Device-info reads per connection before giving up until the device is reconnected
const MAX_INFO_ATTEMPTS: u32 = 3;

/// How often to re-read the battery level while a player is connected
const POWER_REFRESH: Duration = Duration::from_secs(60);

/// How long a listing of the whole library may take
const LISTING_TIMEOUT: Duration = Duration::from_secs(180);

/// How long a small command (owner, delete, playlist change) may take
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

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
    /// Last battery/power read (or attempt), for the once-a-minute refresh
    last_power_read: Option<Instant>,
}

/// Players this app can talk to, from libnjb's device table (src/base.c in libnjb 2.2.7).
/// Dell's jukeboxes were made by Creative, so they use Creative's USB vendor ID (0x041E)
/// and Creative's PDE protocol.
pub const SUPPORTED_DEVICES: &[(u16, u16, &str)] = &[
    (0x041e, 0x4111, "Dell Digital Jukebox"),
    (0x041e, 0x4126, "Dell Digital Jukebox (2nd generation)"),
    (0x041e, 0x4127, "Dell Pocket DJ"),
];

/// Name of a supported player with this USB vendor/product ID
pub fn supported_device_name(vendor_id: u16, product_id: u16) -> Option<&'static str> {
    SUPPORTED_DEVICES
        .iter()
        .find(|(v, p, _)| *v == vendor_id && *p == product_id)
        .map(|(_, _, name)| *name)
}

/// A supported player found on the USB bus
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundDevice {
    pub vendor_id: u16,
    pub product_id: u16,
    pub name: &'static str,
    pub bus: u8,
    pub address: u8,
}

impl FoundDevice {
    /// "041E:4111"
    pub fn usb_id(&self) -> String {
        format!("{:04X}:{:04X}", self.vendor_id, self.product_id)
    }
}

pub const TOOLS_MISSING: &str =
    "libnjb, the library that talks to the player, wasn't found, so the player can't be reached. See the USB Setup Guide.";

/// What the last connection check found, so changes are logged once instead of on every poll
static LAST_DEVICE: Lazy<Mutex<Option<Option<FoundDevice>>>> = Lazy::new(|| Mutex::new(None));
/// A playlist name as the player will hold it (trimmed), or why it can't be one
fn checked_playlist_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a playlist name.".to_string());
    }
    if name.chars().any(char::is_control) {
        return Err("The playlist name can't contain line breaks or tabs.".to_string());
    }
    Ok(name)
}

/// The last connection-check error logged, so one that repeats on every poll is logged once
static LAST_CHECK_ERROR: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));

/// Whether `msg` should be logged: it's not the error logged last time (`last` is updated)
fn is_new_check_error(last: &mut Option<String>, msg: &str) -> bool {
    if last.as_deref() == Some(msg) {
        return false;
    }
    *last = Some(msg.to_string());
    true
}

/// What a failed USB check means for the user. libusb says only "Other error" when Linux has no
/// /dev/bus/usb, as in WSL or a container without USB access; libnjb needs USB too, so a player
/// that's plugged in can't be used.
#[cfg_attr(target_os = "windows", allow(dead_code))]
fn usb_unavailable_message(err: &str, usbfs_exists: bool) -> String {
    let cause = if usbfs_exists {
        String::new()
    } else {
        " because this system has no /dev/bus/usb (as in WSL, or a container without USB access)".to_string()
    };
    format!(
        "device check: can't reach USB devices{} ({}). A Dell DJ plugged in won't be found until USB is available.",
        cause, err
    )
}

/// Log a connection-check error, unless it's the same as the last one
fn log_check_error(msg: String) {
    if is_new_check_error(&mut LAST_CHECK_ERROR.lock().unwrap(), &msg) {
        log_debug(msg);
    }
}

pub struct DjManager;

impl DjManager {
    /// Look for a supported player with libusb. Err only if USB enumeration itself failed.
    /// libusb lists every USB device whatever driver it uses, so this needs no special driver.
    pub fn find_device() -> Result<Option<FoundDevice>, String> {
        use rusb::UsbContext;
        let context = rusb::Context::new().map_err(|e| format!("libusb unavailable: {}", e))?;
        let devices = context.devices().map_err(|e| format!("USB enumeration failed: {}", e))?;
        for device in devices.iter() {
            let Ok(desc) = device.device_descriptor() else { continue };
            if let Some(name) = supported_device_name(desc.vendor_id(), desc.product_id()) {
                return Ok(Some(FoundDevice {
                    vendor_id: desc.vendor_id(),
                    product_id: desc.product_id(),
                    name,
                    bus: device.bus_number(),
                    address: device.address(),
                }));
            }
        }
        Ok(None)
    }

    /// Whether this user may open the player (on Linux this needs a udev rule or group membership).
    /// Opening without claiming an interface sends nothing to the device.
    pub fn can_open_device(found: &FoundDevice) -> Result<bool, String> {
        use rusb::UsbContext;
        let context = rusb::Context::new().map_err(|e| e.to_string())?;
        for device in context.devices().map_err(|e| e.to_string())?.iter() {
            if device.bus_number() == found.bus && device.address() == found.address {
                return match device.open() {
                    Ok(_) => Ok(true),
                    Err(rusb::Error::Access) => Ok(false),
                    Err(e) => Err(e.to_string()),
                };
            }
        }
        Err("the player is no longer connected".to_string())
    }

    /// The connected player, if any (logs when that changes)
    pub fn connected_device() -> Option<FoundDevice> {
        let found = match Self::find_device() {
            Ok(found) => {
                // A check that works again means the next error is news
                *LAST_CHECK_ERROR.lock().unwrap() = None;
                found
            }
            Err(err) => {
                // Without libusb, fall back to asking Windows directly
                #[cfg(target_os = "windows")]
                {
                    Self::windows_pnp_device(&err)
                }
                #[cfg(not(target_os = "windows"))]
                {
                    log_check_error(usb_unavailable_message(&err, Path::new("/dev/bus/usb").exists()));
                    None
                }
            }
        };
        let mut last = LAST_DEVICE.lock().unwrap();
        if last.as_ref() != Some(&found) {
            // A player that was unplugged (or swapped) ends its session
            if matches!(last.as_ref(), Some(Some(_))) {
                njb::device_disconnected();
            }
            match &found {
                Some(d) => log_debug(format!("{} connected (USB {})", d.name, d.usb_id())),
                None => log_debug("no Dell DJ connected"),
            }
            *last = Some(found.clone());
        }
        found
    }

    /// Whether the last connection check couldn't reach USB devices at all (libusb failed)
    pub fn usb_unreachable() -> bool {
        LAST_CHECK_ERROR.lock().unwrap().is_some()
    }

    /// Checks whether a supported player is connected via USB
    pub fn is_hardware_connected() -> bool {
        Self::connected_device().is_some()
    }

    #[cfg(target_os = "windows")]
    fn windows_pnp_device(libusb_error: &str) -> Option<FoundDevice> {
        let ids: Vec<String> = SUPPORTED_DEVICES
            .iter()
            .map(|(v, p, _)| format!("'USB\\VID_{:04X}&PID_{:04X}*'", v, p))
            .collect();
        let script = format!(
            "foreach ($id in @({})) {{ $d = Get-PnpDevice -PresentOnly -InstanceId $id -ErrorAction SilentlyContinue | Select-Object -First 1; if ($d) {{ Write-Output $d.InstanceId; break }} }}",
            ids.join(",")
        );
        let output = hidden_command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
            .ok()?;
        let instance = String::from_utf8_lossy(&output.stdout).trim().to_uppercase();
        let found = SUPPORTED_DEVICES.iter().find(|(v, p, _)| {
            instance.starts_with(&format!("USB\\VID_{:04X}&PID_{:04X}", v, p))
        });
        if found.is_none() {
            log_check_error(format!(
                "device check: libusb can't list USB devices ({}), and Windows reports no Dell DJ either",
                libusb_error
            ));
        }
        found.map(|(v, p, name)| FoundDevice { vendor_id: *v, product_id: *p, name, bus: 0, address: 0 })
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

    /// Copy a track's file off the device to `out`, reporting percent done
    pub fn copy_track_off_device(
        track: &Track,
        out: &Path,
        mut on_percent: Box<dyn FnMut(u8) + Send>,
    ) -> Result<(), String> {
        use std::io::Write;
        let size = track.filesize_bytes;
        // libnjb needs the exact size to copy a track
        let size32 = u32::try_from(size)
            .ok()
            .filter(|s| *s > 0)
            .ok_or_else(|| "The player didn't report this track's size, so it can't be copied. Try refreshing the tracks.".to_string())?;
        let mut file = std::fs::File::create(out).map_err(|e| format!("Couldn't create {}: {}", out.display(), e))?;
        let track_id = track.id;
        // Allow 30s plus ~150 KB/s of transfer
        let timeout = Duration::from_secs(30 + size / 150_000);

        let result = njb::run(&format!("copy track {}", track_id), timeout, move |device| {
            let mut written: u64 = 0;
            let mut write_error = None;
            let mut last_pct = 255u8;
            device.get_track(track_id, size32, |sent, total, chunk| {
                if let Err(e) = file.write_all(chunk) {
                    write_error = Some(e.to_string());
                    return false;
                }
                written += chunk.len() as u64;
                if let Some(pct) = sent.saturating_mul(100).checked_div(total) {
                    let pct = pct.min(100) as u8;
                    if pct != last_pct {
                        last_pct = pct;
                        on_percent(pct);
                    }
                }
                true
            })?;
            if let Some(e) = write_error {
                return Err(format!("couldn't write the copy: {}", e));
            }
            file.flush().map_err(|e| format!("couldn't write the copy: {}", e))?;
            if written != size {
                return Err(format!("got {} of {} bytes", written, size));
            }
            Ok(())
        });
        if let Err(e) = result {
            let _ = std::fs::remove_file(out);
            return Err(if e.starts_with("The Dell DJ") || e.starts_with("An earlier") {
                e
            } else {
                format!("Couldn't copy the track from the Dell DJ: {}", e)
            });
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
        njb::is_wedged()
    }

    pub fn track_audio_progress() -> u8 {
        AUDIO_PROGRESS.load(Ordering::SeqCst)
    }

    /// Keep only the most recently copied tracks
    fn prune_audio_cache(dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x != "part"))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.0));
        for (_, path) in files.into_iter().skip(AUDIO_CACHE_KEEP) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Whether libnjb, which talks to the player, could be loaded
    pub fn libnjb_available() -> bool {
        njb::available()
    }

    /// Whether an operation goes to the real player (true) or the demo simulator (false).
    /// With a player plugged in, nothing ever falls back to the simulator: a missing libnjb is an
    /// error, not a fake success.
    fn use_hardware(force_simulation: bool) -> Result<bool, String> {
        if force_simulation || !Self::is_hardware_connected() {
            return Ok(false);
        }
        if !Self::libnjb_available() {
            return Err(TOOLS_MISSING.to_string());
        }
        Ok(true)
    }

    /// Forget per-connection state once the device is unplugged, so the next connection
    /// re-reads device info and device commands are allowed again.
    fn reset_connection_state() {
        njb::device_disconnected();
        let mut cache = HARDWARE_CACHE.lock().unwrap();
        cache.info_loaded = false;
        cache.last_info_attempt = None;
        cache.info_attempts = 0;
        cache.last_power_read = None;
    }

    /// Mark device info stale so the next status poll re-reads it (e.g. free space after an upload)
    fn invalidate_device_info() {
        let mut cache = HARDWARE_CACHE.lock().unwrap();
        cache.info_loaded = false;
        cache.last_info_attempt = None;
        cache.info_attempts = 0;
    }

    /// Read the player's name, firmware, owner, storage and power into HARDWARE_CACHE
    fn refresh_device_info() {
        {
            let mut cache = HARDWARE_CACHE.lock().unwrap();
            cache.last_info_attempt = Some(Instant::now());
            cache.info_attempts += 1;
        }

        let info = njb::run("read device info", COMMAND_TIMEOUT, |device| Ok(device.info()));
        let mut cache = HARDWARE_CACHE.lock().unwrap();
        if let Ok(info) = info {
            log_debug(format!(
                "device power: external power {:?}, charging {:?}, battery {:?}%",
                info.external_power, info.charging, info.battery_percent
            ));
            let total_mb = info.total_bytes.map(|b| b / (1024 * 1024));
            let mut model_name = info.product_name;
            // Add the capacity when the player only gives the generic name
            if model_name.as_deref() == Some("Dell Digital Jukebox") {
                if let Some(total) = total_mb {
                    model_name = Some(format!("Dell Digital Jukebox {}GB", if total <= 16_500 { 15 } else { 20 }));
                }
            }
            if model_name.is_some() { cache.model_name = model_name; }
            if info.firmware.is_some() { cache.firmware_version = info.firmware; }
            if info.battery_percent.is_some() { cache.battery_percent = info.battery_percent; }
            if info.charging.is_some() { cache.is_charging = info.charging; }
            if info.external_power.is_some() { cache.external_power = info.external_power; }
            if info.owner.is_some() { cache.owner_name = info.owner; }
            cache.last_power_read = Some(Instant::now());
            if total_mb.is_some() { cache.total_space_mb = total_mb; }
            if let Some(free) = info.free_bytes { cache.free_space_mb = Some(free / (1024 * 1024)); }
        }
        // Any answer counts: a single optional query (e.g. battery level) failing isn't worth a retry
        let got_any = cache.model_name.is_some() || cache.owner_name.is_some() || cache.total_space_mb.is_some();
        cache.info_loaded = got_any;
        log_debug(format!(
            "refresh_device_info: attempt {} {}",
            cache.info_attempts,
            if got_any { "loaded device info" } else { "got nothing back" }
        ));
    }

    /// Re-read only the battery level, charging and outside power
    fn refresh_power() {
        HARDWARE_CACHE.lock().unwrap().last_power_read = Some(Instant::now());
        let power = njb::run("read battery", COMMAND_TIMEOUT, |device| Ok(device.power()));
        if let Ok(power) = power {
            let mut cache = HARDWARE_CACHE.lock().unwrap();
            if power.battery_percent.is_some() { cache.battery_percent = power.battery_percent; }
            if power.charging.is_some() { cache.is_charging = power.charging; }
            if power.external_power.is_some() { cache.external_power = power.external_power; }
        }
    }

    /// Re-read power on a background thread once a minute, but only while nothing else is using
    /// the player: during a long transfer it would only queue behind it
    fn maybe_refresh_power() {
        let due = {
            let cache = HARDWARE_CACHE.lock().unwrap();
            cache.info_loaded && cache.last_power_read.is_none_or(|t| t.elapsed() >= POWER_REFRESH)
        };
        if !due || !njb::is_idle() || njb::is_wedged() {
            return;
        }
        if INFO_REFRESH_RUNNING
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        std::thread::spawn(|| {
            Self::refresh_power();
            INFO_REFRESH_RUNNING.store(false, Ordering::SeqCst);
        });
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
        let device = Self::connected_device();

        if let (Some(device), false) = (&device, force_simulation) {
            // Physical hardware path. Fields stay empty/zero until the device has actually reported
            // them, so the page shows "unknown" instead of made-up values.
            let mut status = DeviceStatus {
                connected: true,
                model_name: device.name.to_string(),
                owner_name: String::new(),
                firmware_version: String::new(),
                battery_percent: None,
                is_charging: false,
                total_space_mb: 0,
                free_space_mb: 0,
                tracks_count: 0,
                playlists_count: 0,
                is_simulated: false,
                connection_mode: "Connected over USB".to_string(),
                device_info_loading: false,
                external_power: None,
                usb_id: Some(device.usb_id()),
                tools_missing: false,
            };

            // Device info is read once per connection (battery again every minute), on a background thread: a status poll must
            // return right away so the UI can show loading placeholders as soon as the device is
            // plugged in. Reading it also opens the session that keeps the player docked.
            status.tools_missing = !Self::libnjb_available();
            if status.tools_missing {
                status.connection_mode = "Connected (libnjb missing)".to_string();
            } else {
                let (should_query, gave_up) = {
                    let cache = HARDWARE_CACHE.lock().unwrap();
                    let gave_up = cache.info_attempts >= MAX_INFO_ATTEMPTS;
                    let should_query = !cache.info_loaded
                        && !gave_up
                        && cache
                            .last_info_attempt
                            .is_none_or(|t| t.elapsed() >= DEVICE_INFO_RETRY);
                    (should_query, gave_up)
                };
                // Not while a song is being sent or copied: it would only wait behind the transfer
                if should_query && njb::is_idle() {
                    Self::spawn_device_info_refresh();
                } else {
                    Self::maybe_refresh_power();
                }

                let cache = HARDWARE_CACHE.lock().unwrap();
                status.device_info_loading = !cache.info_loaded && !gave_up && !njb::is_wedged();
                if let Some(o) = &cache.owner_name { status.owner_name = o.clone(); }
                if let Some(f) = &cache.firmware_version { status.firmware_version = f.clone(); }
                if let Some(m) = &cache.model_name { status.model_name = m.clone(); }
                if let Some(t) = cache.total_space_mb { status.total_space_mb = t; }
                if let Some(fr) = cache.free_space_mb { status.free_space_mb = fr; }
                status.battery_percent = cache.battery_percent;
                if let Some(c) = cache.is_charging { status.is_charging = c; }
                status.external_power = cache.external_power;
                if !cache.tracks.is_empty() { status.tracks_count = cache.tracks.len(); }
                if !cache.playlists.is_empty() { status.playlists_count = cache.playlists.len(); }
            }

            status
        } else {
            if device.is_none() {
                Self::reset_connection_state();
            }
            // Simulator path
            let sim = SIMULATOR.lock().unwrap();
            sim.status.clone()
        }
    }

    /// List all tracks on the device
    pub fn list_tracks(force_simulation: bool) -> Vec<Track> {
        let hardware = Self::use_hardware(force_simulation);

        if hardware != Ok(false) {
            if hardware.is_ok() {
                // Extended tags first; some firmware answers only the basic request
                let result = njb::run("list tracks", LISTING_TIMEOUT, |device| {
                    let tags = device.track_tags(true)?;
                    if tags.is_empty() {
                        return device.track_tags(false);
                    }
                    Ok(tags)
                });
                if let Ok(tags) = result {
                    let tracks: Vec<Track> = tags.into_iter().filter_map(Self::track_from_tag).collect();
                    log_debug(format!("list_tracks: {} tracks", tracks.len()));
                    let mut cache = HARDWARE_CACHE.lock().unwrap();
                    cache.tracks = tracks.clone();
                    return tracks;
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

    /// Whether changes go to the connected player (true) or the simulator (false); an error
    /// when a player is connected but can't be used
    pub fn uses_hardware() -> Result<bool, String> {
        Self::use_hardware(false)
    }

    /// A song just sent to the player, so the cached library has it without re-reading the player
    pub fn add_sent_track(track: Track) {
        HARDWARE_CACHE.lock().unwrap().tracks.push(track);
    }

    /// The player's contents changed: re-read its free space at the next status poll
    pub fn storage_changed() {
        Self::invalidate_device_info();
    }

    /// Average bitrate from a file's size and length, or 0 if either is unknown
    pub fn bitrate_kbps(filesize_bytes: u64, length_sec: u32) -> u32 {
        if length_sec > 0 && filesize_bytes > 0 {
            let calc = (filesize_bytes * 8) / (length_sec as u64 * 1000);
            (calc as u32).clamp(32, 1411)
        } else {
            0
        }
    }

    /// Delete a track by ID
    pub fn delete_track(track_id: u32, force_simulation: bool) -> Result<(), String> {
        if Self::use_hardware(force_simulation)? {
            njb::run("delete track", COMMAND_TIMEOUT, move |device| device.delete_track(track_id))
                .map_err(|e| format!("Couldn't delete the track: {}", e))?;

            Self::invalidate_device_info();
            let mut cache = HARDWARE_CACHE.lock().unwrap();
            cache.tracks.retain(|t| t.id != track_id);
            return Ok(());
        }

        let mut sim = SIMULATOR.lock().unwrap();
        sim.delete_track(track_id)
    }

    /// The longest title, artist or album name the app writes, in characters
    pub const MAX_TAG_CHARS: usize = 250;

    /// The tags to write for an edit, as (player label, trimmed text), checked first
    pub fn validate_tag_edit(edit: &TagEdit) -> Result<Vec<(&'static str, String)>, String> {
        let mut fields = Vec::new();
        for (label, name, value) in [
            ("TITLE", "title", &edit.title),
            ("ARTIST", "artist", &edit.artist),
            ("ALBUM", "album", &edit.album),
        ] {
            let Some(value) = value else { continue };
            let value = value.trim();
            if value.is_empty() {
                return Err(format!("The {} can't be empty.", name));
            }
            if value.chars().any(char::is_control) {
                return Err(format!("The {} can't contain line breaks or tabs.", name));
            }
            if value.chars().count() > Self::MAX_TAG_CHARS {
                return Err(format!("That {} is too long ({} characters at most).", name, Self::MAX_TAG_CHARS));
            }
            fields.push((label, value.to_string()));
        }
        if fields.is_empty() {
            return Err("Nothing to change.".to_string());
        }
        Ok(fields)
    }

    fn apply_tag_edit(track: &mut Track, fields: &[(&str, String)]) {
        for (label, value) in fields {
            match *label {
                "TITLE" => track.title = value.clone(),
                "ARTIST" => track.artist = value.clone(),
                "ALBUM" => track.album = value.clone(),
                _ => {}
            }
        }
    }

    /// Change a track's title, artist or album on the player; returns the track as changed
    pub fn update_track_tags(track_id: u32, edit: &TagEdit, force_simulation: bool) -> Result<Track, String> {
        let fields = Self::validate_tag_edit(edit)?;
        if Self::use_hardware(force_simulation)? {
            let mut track = HARDWARE_CACHE
                .lock()
                .unwrap()
                .tracks
                .iter()
                .find(|t| t.id == track_id)
                .cloned()
                .ok_or("That song isn't on the player any more. Refresh and try again.")?;
            let to_send = fields.clone();
            njb::run("edit track tags", COMMAND_TIMEOUT, move |device| {
                let pairs: Vec<(&str, &str)> = to_send.iter().map(|(l, v)| (*l, v.as_str())).collect();
                device.replace_text_tags(track_id, &pairs)
            })
            .map_err(|e| format!("Couldn't change \"{}\": {}", track.title, e))?;

            Self::apply_tag_edit(&mut track, &fields);
            let mut cache = HARDWARE_CACHE.lock().unwrap();
            if let Some(cached) = cache.tracks.iter_mut().find(|t| t.id == track_id) {
                *cached = track.clone();
            }
            return Ok(track);
        }

        let mut sim = SIMULATOR.lock().unwrap();
        let track = sim
            .tracks
            .iter_mut()
            .find(|t| t.id == track_id)
            .ok_or("That song doesn't exist any more.")?;
        Self::apply_tag_edit(track, &fields);
        Ok(track.clone())
    }

    /// The player keeps about 100 bytes of owner name; 79 leaves room and matches the input box
    pub fn validate_owner_name(name: &str) -> Result<&str, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter an owner name.".to_string());
        }
        if name.chars().any(char::is_control) {
            return Err("The owner name can't contain line breaks or tabs.".to_string());
        }
        if name.len() > 79 {
            return Err("That owner name is too long for the player (79 bytes at most).".to_string());
        }
        Ok(name)
    }

    /// Set owner string on device
    pub fn set_owner_name(new_name: &str, force_simulation: bool) -> Result<(), String> {
        let new_name = Self::validate_owner_name(new_name)?;
        if Self::use_hardware(force_simulation)? {
            let name = new_name.to_string();
            njb::run("set owner", COMMAND_TIMEOUT, move |device| device.set_owner(&name))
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
        let hardware = Self::use_hardware(force_simulation);

        if hardware != Ok(false) {
            if hardware.is_ok() {
                if let Ok(found) = njb::run("list playlists", LISTING_TIMEOUT, |device| device.playlists()) {
                    let playlists: Vec<Playlist> = found
                        .into_iter()
                        .map(|p| Playlist { id: p.id, name: p.name, track_ids: p.track_ids })
                        .collect();
                    let mut cache = HARDWARE_CACHE.lock().unwrap();
                    cache.playlists = playlists.clone();
                    return playlists;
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
        let name = checked_playlist_name(name)?;
        if Self::use_hardware(force_simulation)? {
            // The player lists playlists by name only, so two with one name couldn't be told apart
            if Self::list_playlists(false).iter().any(|p| p.name == name) {
                return Err(format!("There's already a playlist called \"{}\" on the player.", name));
            }
            let (name_s, ids) = (name.to_string(), track_ids.to_vec());
            let id = njb::run("create playlist", COMMAND_TIMEOUT, move |device| device.create_playlist(&name_s, &ids))
                .map_err(|e| format!("Couldn't create the playlist: {}", e))?;

            let playlist = Playlist { id, name: name.to_string(), track_ids: track_ids.to_vec() };
            HARDWARE_CACHE.lock().unwrap().playlists.push(playlist.clone());
            return Ok(playlist);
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

    /// Give a playlist a new name and/or song order. A rename alone keeps the playlist's ID; new
    /// songs or a new order give it a new ID on the player, as for [`Self::set_playlist_tracks`].
    pub fn edit_playlist(id: u32, name: &str, track_ids: &[u32], force_simulation: bool) -> Result<Playlist, String> {
        let name = checked_playlist_name(name)?.to_string();
        let hardware = Self::use_hardware(force_simulation)?;
        let playlists = if hardware { HARDWARE_CACHE.lock().unwrap().playlists.clone() } else { Self::list_playlists(true) };
        let current = playlists
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or("That playlist isn't on the player any more. Refresh and try again.")?;
        // The player lists playlists by name only, so two with one name couldn't be told apart
        if playlists.iter().any(|p| p.id != id && p.name == name) {
            return Err(format!("There's already a playlist called \"{}\" on the player.", name));
        }
        let same_tracks = current.track_ids == track_ids;
        if same_tracks && current.name == name {
            return Ok(current);
        }

        if !hardware {
            let mut sim = SIMULATOR.lock().unwrap();
            let playlist = sim.playlists.iter_mut().find(|p| p.id == id).ok_or("That playlist doesn't exist any more.")?;
            playlist.name = name;
            playlist.track_ids = track_ids.to_vec();
            return Ok(playlist.clone());
        }

        let new_id = if same_tracks {
            let name_s = name.clone();
            njb::run("rename playlist", COMMAND_TIMEOUT, move |device| device.rename_playlist(id, &name_s))
                .map_err(|e| format!("Couldn't rename the playlist: {}", e))?;
            id
        } else {
            // Deleting and recreating it under the new name does both at once
            let (name_s, ids) = (name.clone(), track_ids.to_vec());
            njb::run("update playlist", COMMAND_TIMEOUT, move |device| device.replace_playlist_tracks(id, &name_s, &ids))
                .map_err(|e| format!("Couldn't change the playlist: {}", e))?
        };
        let playlist = Playlist { id: new_id, name, track_ids: track_ids.to_vec() };
        let mut cache = HARDWARE_CACHE.lock().unwrap();
        match cache.playlists.iter_mut().find(|p| p.id == id) {
            Some(cached) => *cached = playlist.clone(),
            None => cache.playlists.push(playlist.clone()),
        }
        Ok(playlist)
    }

    /// Replace a playlist's songs (to add or remove some), keeping its name. On the player the
    /// playlist gets a new ID, so the updated playlist is returned.
    pub fn set_playlist_tracks(id: u32, track_ids: &[u32], force_simulation: bool) -> Result<Playlist, String> {
        if Self::use_hardware(force_simulation)? {
            let name = HARDWARE_CACHE
                .lock()
                .unwrap()
                .playlists
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.name.clone())
                .ok_or("That playlist isn't on the player any more. Refresh and try again.")?;
            let (name_s, ids) = (name.clone(), track_ids.to_vec());
            let result = njb::run("update playlist", COMMAND_TIMEOUT, move |device| {
                device.replace_playlist_tracks(id, &name_s, &ids)
            });
            let mut cache = HARDWARE_CACHE.lock().unwrap();
            return match result {
                Ok(new_id) => {
                    let playlist = Playlist { id: new_id, name, track_ids: track_ids.to_vec() };
                    match cache.playlists.iter_mut().find(|p| p.id == id) {
                        Some(cached) => *cached = playlist.clone(),
                        None => cache.playlists.push(playlist.clone()),
                    }
                    Ok(playlist)
                }
                Err(e) => Err(format!("Couldn't change the playlist: {}", e)),
            };
        }

        let mut sim = SIMULATOR.lock().unwrap();
        let playlist = sim
            .playlists
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("That playlist doesn't exist any more.")?;
        playlist.track_ids = track_ids.to_vec();
        Ok(playlist.clone())
    }

    /// Delete playlist
    pub fn delete_playlist(id: u32, force_simulation: bool) -> Result<(), String> {
        if Self::use_hardware(force_simulation)? {
            njb::run("delete playlist", COMMAND_TIMEOUT, move |device| device.delete_playlist(id))
                .map_err(|e| format!("Couldn't delete the playlist: {}", e))?;

            let mut cache = HARDWARE_CACHE.lock().unwrap();
            cache.playlists.retain(|p| p.id != id);
            return Ok(());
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
            "volume_down"
                if sim.lcd_state.volume_level > 0 => {
                    sim.lcd_state.volume_level -= 1;
                }
            _ => {}
        }
        sim.lcd_state.clone()
    }

    /// A track from the player's tags. Anything it didn't report stays unknown (0 / "Unknown …"),
    /// never a made-up value: copying a track relies on its real size.
    pub fn track_from_tag(tag: TrackTag) -> Option<Track> {
        if tag.id == 0 {
            return None;
        }
        let mut title = None;
        let mut artist = None;
        let mut album = None;
        let mut genre = None;
        let mut filename = None;
        let mut codec = None;
        let mut year = 0u16;
        let mut track_nr = 0u16;
        let mut length_sec = 0u32;
        let mut filesize_bytes = 0u64;

        for (label, value) in tag.fields {
            let number = match &value {
                TagValue::Number(n) => Some(*n),
                TagValue::Text(t) => t.trim().parse::<u32>().ok(),
            };
            let text = match value {
                TagValue::Text(t) if !t.trim().is_empty() => Some(t.trim().to_string()),
                _ => None,
            };
            match label.to_uppercase().as_str() {
                "TITLE" => title = text.or(title),
                "ARTIST" => artist = text.or(artist),
                "ALBUM" => album = text.or(album),
                "GENRE" => genre = text.or(genre),
                "FNAME" => filename = text.or(filename),
                "CODEC" => codec = text.or(codec),
                "YEAR" => year = number.and_then(|n| u16::try_from(n).ok()).unwrap_or(year),
                "TRACK NUM" => track_nr = number.and_then(|n| u16::try_from(n).ok()).unwrap_or(track_nr),
                "LENGTH" => length_sec = number.unwrap_or(length_sec),
                "FILE SIZE" => filesize_bytes = number.map(u64::from).unwrap_or(filesize_bytes),
                _ => {}
            }
        }

        let bitrate_kbps = Self::bitrate_kbps(filesize_bytes, length_sec);

        Some(Track {
            id: tag.id,
            title: title.unwrap_or_else(|| format!("Track {}", tag.id)),
            artist: artist.unwrap_or_else(|| "Unknown Artist".to_string()),
            album: album.unwrap_or_else(|| "Unknown Album".to_string()),
            genre: genre.unwrap_or_else(|| "Unknown Genre".to_string()),
            year,
            track_nr,
            length_sec,
            bitrate_kbps,
            filesize_bytes,
            filename: filename.unwrap_or_default(),
            codec: codec.unwrap_or_else(|| "MP3".to_string()),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::protocol::simulator::sim_lock;

    #[test]
    fn repeated_check_errors_are_logged_once() {
        let mut last = None;
        let e = "device check: libusb unavailable: Other error";
        assert!(super::is_new_check_error(&mut last, e));
        assert!(!super::is_new_check_error(&mut last, e));
        assert!(super::is_new_check_error(&mut last, "device check: USB enumeration failed: Busy"));
        assert!(super::is_new_check_error(&mut last, e));
        // After a check that works, the same error is news again
        last = None;
        assert!(super::is_new_check_error(&mut last, e));
    }

    #[test]
    fn usb_unavailable_message_says_why_and_what_it_means() {
        let msg = super::usb_unavailable_message("libusb unavailable: Other error", false);
        assert!(msg.contains("no /dev/bus/usb (as in WSL"), "{}", msg);
        assert!(msg.contains("(libusb unavailable: Other error)"), "{}", msg);
        assert!(msg.ends_with("won't be found until USB is available."), "{}", msg);
        assert!(!super::usb_unavailable_message("x", true).contains("/dev/bus/usb"));
    }

    use super::*;

    #[test]
    fn test_get_status_simulation() {
        let _sim = sim_lock();
        let status = DjManager::get_status(true);
        assert!(status.is_simulated);
        assert!(status.connected);
        assert_eq!(status.model_name, "Dell Digital Jukebox 20GB (1st Gen)");
    }

    #[test]
    fn test_list_tracks_simulation() {
        let _sim = sim_lock();
        let tracks = DjManager::list_tracks(true);
        assert!(!tracks.is_empty());
        assert!(tracks.iter().any(|t| t.title == "The Middle"));
    }

    #[test]
    fn test_playlist_crud_simulation() {
        let _sim = sim_lock();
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
    fn test_set_playlist_tracks_simulation() {
        let _sim = sim_lock();
        let created = DjManager::create_playlist("Edit Me", &[1, 2, 3], true).unwrap();

        let updated = DjManager::set_playlist_tracks(created.id, &[1, 3, 5], true).unwrap();
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.name, "Edit Me");
        assert_eq!(updated.track_ids, vec![1, 3, 5]);
        let listed = DjManager::list_playlists(true);
        assert_eq!(listed.iter().find(|p| p.id == created.id).unwrap().track_ids, vec![1, 3, 5]);

        let emptied = DjManager::set_playlist_tracks(created.id, &[], true).unwrap();
        assert!(emptied.track_ids.is_empty());

        DjManager::delete_playlist(created.id, true).unwrap();
        assert!(DjManager::set_playlist_tracks(created.id, &[1], true).is_err());
    }

    #[test]
    fn test_edit_playlist_simulation() {
        let _sim = sim_lock();
        let a = DjManager::create_playlist("Road Trip", &[1, 2, 3], true).unwrap();
        let b = DjManager::create_playlist("Gym", &[4], true).unwrap();

        // Rename only, then reorder and rename together
        let renamed = DjManager::edit_playlist(a.id, "  Summer Trip ", &[1, 2, 3], true).unwrap();
        assert_eq!((renamed.id, renamed.name.as_str(), renamed.track_ids.clone()), (a.id, "Summer Trip", vec![1, 2, 3]));
        let both = DjManager::edit_playlist(a.id, "Trip", &[3, 1, 2], true).unwrap();
        assert_eq!((both.name.as_str(), both.track_ids.clone()), ("Trip", vec![3, 1, 2]));
        let listed = DjManager::list_playlists(true);
        assert_eq!(listed.iter().find(|p| p.id == a.id).unwrap().track_ids, vec![3, 1, 2]);

        // Its own name, in another case, is fine; another playlist's name and a blank one aren't
        assert_eq!(DjManager::edit_playlist(a.id, "TRIP", &[3, 1, 2], true).unwrap().name, "TRIP");
        let taken = DjManager::edit_playlist(a.id, "Gym", &[3, 1, 2], true).unwrap_err();
        assert!(taken.contains("already a playlist called \"Gym\""), "{}", taken);
        assert!(DjManager::edit_playlist(a.id, "  ", &[1], true).is_err());

        DjManager::delete_playlist(a.id, true).unwrap();
        DjManager::delete_playlist(b.id, true).unwrap();
        assert!(DjManager::edit_playlist(a.id, "Gone", &[1], true).is_err());
    }

    #[test]
    fn test_lcd_state_play_pause() {
        let _sim = sim_lock();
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
        let _sim = sim_lock();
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
        let _sim = sim_lock();
        let before = DjManager::get_lcd_state();
        let state = DjManager::update_lcd_state("select_track", Some("99999".to_string()));
        assert_eq!(state.title, before.title);
    }

    #[test]
    fn test_lcd_state_scroll() {
        let _sim = sim_lock();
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
        let _sim = sim_lock();
        let m = DjManager::update_lcd_state("menu_mode", None);
        assert_eq!(m.screen_mode, "menu");

        let s = DjManager::update_lcd_state("status_mode", None);
        assert_eq!(s.screen_mode, "status");

        let p = DjManager::update_lcd_state("now_playing_mode", None);
        assert_eq!(p.screen_mode, "now_playing");
    }

    #[test]
    fn test_lcd_volume_control() {
        let _sim = sim_lock();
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
        let _sim = sim_lock();
        let before = DjManager::get_lcd_state();
        let after = DjManager::update_lcd_state("non_existent_action", None);
        assert_eq!(before.screen_mode, after.screen_mode);
        assert_eq!(before.volume_level, after.volume_level);
    }

    #[test]
    fn test_supported_devices_match_libnjb_ids_exactly() {
        assert_eq!(supported_device_name(0x041e, 0x4111), Some("Dell Digital Jukebox"));
        assert_eq!(supported_device_name(0x041e, 0x4127), Some("Dell Pocket DJ"));
        // Other Creative players (Zen Xtra 0x4110) and any Dell-branded USB device aren't ours
        assert_eq!(supported_device_name(0x041e, 0x4110), None);
        assert_eq!(supported_device_name(0x413c, 0x4500), None);
        let found = FoundDevice { vendor_id: 0x041e, product_id: 0x4111, name: "Dell Digital Jukebox", bus: 1, address: 4 };
        assert_eq!(found.usb_id(), "041E:4111");
    }

    #[test]
    fn test_validate_owner_name() {
        assert_eq!(DjManager::validate_owner_name("  Pat's DJ "), Ok("Pat's DJ"));
        assert!(DjManager::validate_owner_name("   ").is_err());
        assert!(DjManager::validate_owner_name("a\nb").is_err());
        assert!(DjManager::validate_owner_name(&"x".repeat(79)).is_ok());
        assert!(DjManager::validate_owner_name(&"x".repeat(80)).is_err());
        // The limit is in bytes: 40 two-byte letters are 80 bytes
        assert!(DjManager::validate_owner_name(&"é".repeat(40)).is_err());
    }

    #[test]
    fn test_validate_tag_edit() {
        let edit = TagEdit { title: Some("  Hey Jude ".into()), artist: None, album: Some("1".into()) };
        assert_eq!(
            DjManager::validate_tag_edit(&edit).unwrap(),
            vec![("TITLE", "Hey Jude".to_string()), ("ALBUM", "1".to_string())]
        );
        assert!(DjManager::validate_tag_edit(&TagEdit::default()).is_err());
        assert!(DjManager::validate_tag_edit(&TagEdit { title: Some("  ".into()), ..Default::default() }).is_err());
        assert!(DjManager::validate_tag_edit(&TagEdit { artist: Some("a\nb".into()), ..Default::default() }).is_err());
        let long = "x".repeat(DjManager::MAX_TAG_CHARS + 1);
        assert!(DjManager::validate_tag_edit(&TagEdit { album: Some(long), ..Default::default() }).is_err());
    }

    #[test]
    fn test_update_track_tags_simulation() {
        let _guard = sim_lock();
        let id = SIMULATOR.lock().unwrap().tracks[0].id;
        let before = SIMULATOR.lock().unwrap().tracks[0].clone();
        let edit = TagEdit { title: Some("New Title".into()), ..Default::default() };
        let track = DjManager::update_track_tags(id, &edit, true).unwrap();
        assert_eq!(track.title, "New Title");
        assert_eq!(track.artist, before.artist);
        assert_eq!(SIMULATOR.lock().unwrap().tracks[0].title, "New Title");
        assert!(DjManager::update_track_tags(u32::MAX, &edit, true).is_err());
        // Put it back for the other tests
        SIMULATOR.lock().unwrap().tracks[0] = before;
    }

    #[test]
    fn test_set_owner_name_simulation() {
        let _sim = sim_lock();
        let res = DjManager::set_owner_name("My DJ New", true);
        assert!(res.is_ok());
        let status = DjManager::get_status(true);
        assert_eq!(status.owner_name, "My DJ New");
    }

    fn tag(id: u32, fields: &[(&str, TagValue)]) -> TrackTag {
        TrackTag { id, fields: fields.iter().map(|(l, v)| (l.to_string(), v.clone())).collect() }
    }

    #[test]
    fn test_track_from_tag() {
        use TagValue::{Number, Text};
        let t = DjManager::track_from_tag(tag(
            101,
            &[
                ("TITLE", Text("All The Small Things".into())),
                ("ARTIST", Text("blink-182".into())),
                ("ALBUM", Text("Enema of the State".into())),
                ("GENRE", Text("Pop Punk".into())),
                ("YEAR", Number(1999)),
                ("TRACK NUM", Number(8)),
                ("LENGTH", Number(168)),
                ("FILE SIZE", Number(4_038_656)),
                ("CODEC", Text("MP3".into())),
                ("FNAME", Text("small things.mp3".into())),
            ],
        ))
        .unwrap();
        assert_eq!(t.id, 101);
        assert_eq!(t.title, "All The Small Things");
        assert_eq!(t.artist, "blink-182");
        assert_eq!(t.album, "Enema of the State");
        assert_eq!(t.genre, "Pop Punk");
        assert_eq!((t.year, t.track_nr, t.length_sec, t.filesize_bytes), (1999, 8, 168, 4_038_656));
        assert_eq!(t.bitrate_kbps, 192);
        assert_eq!(t.codec, "MP3");
        assert_eq!(t.filename, "small things.mp3");
    }

    #[test]
    fn test_track_from_tag_leaves_missing_fields_unknown() {
        let t = DjManager::track_from_tag(tag(7, &[("TITLE", TagValue::Text("Re: Your Brains".into())), ("CODEC", TagValue::Text("WMA".into()))])).unwrap();
        assert_eq!(t.title, "Re: Your Brains");
        assert_eq!(t.codec, "WMA");
        assert_eq!((t.year, t.track_nr, t.length_sec, t.filesize_bytes, t.bitrate_kbps), (0, 0, 0, 0, 0));
        assert_eq!(t.artist, "Unknown Artist");
        // Numbers some firmware sends as text still count; blank text doesn't
        let t = DjManager::track_from_tag(tag(8, &[("YEAR", TagValue::Text(" 2004 ".into())), ("ARTIST", TagValue::Text("  ".into()))])).unwrap();
        assert_eq!(t.year, 2004);
        assert_eq!(t.artist, "Unknown Artist");
        assert_eq!(t.title, "Track 8");
        assert!(DjManager::track_from_tag(tag(0, &[])).is_none());
    }
}
