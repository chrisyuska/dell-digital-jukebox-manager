use crate::models::{DeviceStatus, LcdDisplayState, Playlist, Track};
use crate::protocol::backup::{self, BackupStatus};
use crate::protocol::dell_dj::{get_debug_logs, DjManager};
use crate::protocol::driver_detector::{DriverDetector, DriverStatus};
use id3::{Tag, TagLike};
use std::path::{Path, PathBuf};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use walkdir::WalkDir;

#[tauri::command]
pub async fn get_device_status(force_simulation: Option<bool>) -> Result<DeviceStatus, String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::get_status(sim))
        .await
        .map_err(|e| format!("Task join error: {}", e))
}

#[tauri::command]
pub async fn get_tracks(force_simulation: Option<bool>) -> Result<Vec<Track>, String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::list_tracks(sim))
        .await
        .map_err(|e| format!("Task join error: {}", e))
}

#[tauri::command]
pub async fn upload_track_file(file_path: String, force_simulation: Option<bool>) -> Result<Track, String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::upload_track(&file_path, sim))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
}

#[tauri::command]
pub async fn delete_track_file(track_id: u32, force_simulation: Option<bool>) -> Result<(), String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::delete_track(track_id, sim))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
}

#[tauri::command]
pub async fn set_device_owner(owner_name: String, force_simulation: Option<bool>) -> Result<(), String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::set_owner_name(&owner_name, sim))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
}

#[tauri::command]
pub async fn get_playlists(force_simulation: Option<bool>) -> Result<Vec<Playlist>, String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::list_playlists(sim))
        .await
        .map_err(|e| format!("Task join error: {}", e))
}

#[tauri::command]
pub async fn create_new_playlist(
    name: String,
    track_ids: Vec<u32>,
    force_simulation: Option<bool>,
) -> Result<Playlist, String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::create_playlist(&name, &track_ids, sim))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
}

#[tauri::command]
pub async fn delete_playlist_by_id(id: u32, force_simulation: Option<bool>) -> Result<(), String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::delete_playlist(id, sim))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
}

// Note: a non-async Tauri command runs on the main (UI) thread, so anything that can touch USB,
// spawn a process or wait on a lock must be async and use spawn_blocking.

#[tauri::command]
pub async fn get_lcd_display() -> Result<LcdDisplayState, String> {
    tokio::task::spawn_blocking(DjManager::get_lcd_state)
        .await
        .map_err(|e| format!("Task join error: {}", e))
}

#[tauri::command]
pub async fn control_lcd(action: String, param: Option<String>) -> Result<LcdDisplayState, String> {
    tokio::task::spawn_blocking(move || DjManager::update_lcd_state(&action, param))
        .await
        .map_err(|e| format!("Task join error: {}", e))
}

#[tauri::command]
pub async fn scan_local_folder(folder_path: String) -> Result<Vec<Track>, String> {
    tokio::task::spawn_blocking(move || {
        let p = Path::new(&folder_path);
        if !p.is_dir() {
            return Err(format!("'{}' is not a directory", folder_path));
        }

        let mut tracks = Vec::new();
        let mut id_counter = 1;

        for entry in WalkDir::new(p).into_iter().filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.is_file() {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();

                if ext == "mp3" || ext == "wma" || ext == "wav" {
                    let filename = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("track")
                        .to_string();

                    let mut title = filename.trim_end_matches(&format!(".{}", ext)).to_string();
                    let mut artist = "Unknown Artist".to_string();
                    let mut album = "Unknown Album".to_string();
                    let mut genre = "Unknown Genre".to_string();
                    let mut year = 2004;
                    let mut track_nr = 1;
                    let mut length_sec = 200;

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

                    let filesize_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);

                    tracks.push(Track {
                        id: id_counter,
                        title,
                        artist,
                        album,
                        genre,
                        year,
                        track_nr,
                        length_sec,
                        bitrate_kbps: 192,
                        filesize_bytes,
                        filename,
                        codec: ext.to_uppercase(),
                    });
                    id_counter += 1;
                }
            }
        }

        Ok(tracks)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
}

/// Copy a track off the device and return its raw bytes (sent to the page as an ArrayBuffer)
#[tauri::command]
pub async fn get_track_audio(track_id: u32) -> Result<tauri::ipc::Response, String> {
    let bytes = tokio::task::spawn_blocking(move || DjManager::fetch_track_audio(track_id))
        .await
        .map_err(|e| format!("Task join error: {}", e))??;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub fn get_track_audio_progress() -> u8 {
    DjManager::track_audio_progress()
}

#[tauri::command]
pub async fn check_driver_status() -> Result<DriverStatus, String> {
    tokio::task::spawn_blocking(DriverDetector::check_status)
        .await
        .map_err(|e| format!("Task join error: {}", e))
}

#[tauri::command]
pub async fn install_system_driver() -> Result<String, String> {
    tokio::task::spawn_blocking(DriverDetector::install_driver)
        .await
        .map_err(|e| format!("Task join error: {}", e))?
}

#[tauri::command]
pub fn generate_udev_rules() -> String {
    r#"# Dell Digital Jukebox (1st Generation 15GB & 20GB)
# Place in: /etc/udev/rules.d/60-dell-dj.rules
# Reload with: sudo udevadm control --reload-rules && sudo udevadm trigger

# Dell DJ 1st Gen (15GB/20GB) & Pocket DJ
SUBSYSTEM=="usb", ATTR{idVendor}=="413c", ATTR{idProduct}=="4500", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="413c", ATTR{idProduct}=="4501", MODE="0666", GROUP="plugdev"

# Creative OEM Fallback (Zen NX / Xtra)
SUBSYSTEM=="usb", ATTR{idVendor}=="041e", ATTR{idProduct}=="4111", MODE="0666", GROUP="plugdev"
"#
    .to_string()
}

#[tauri::command]
pub async fn get_debug_info() -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(|| {
        let logs = get_debug_logs();
        let hardware_connected = DjManager::is_hardware_connected();
        let has_njb = DjManager::has_system_libnjb();
        serde_json::json!({
            "hardware_connected": hardware_connected,
            "has_system_libnjb": has_njb,
            "logs": logs
        })
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))
}

// ---------- Copy songs from the player to the computer ----------

/// Music\Dell DJ Backup (or the home folder if there's no Music folder)
#[tauri::command]
pub fn default_backup_folder(app: tauri::AppHandle) -> String {
    let base = app
        .path()
        .audio_dir()
        .or_else(|_| app.path().home_dir())
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("Dell DJ Backup").display().to_string()
}

/// Windows' folder picker, opened at `start` (or the nearest folder above it that exists)
#[tauri::command]
pub async fn pick_folder(app: tauri::AppHandle, start: Option<String>) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || {
        let mut picker = app.dialog().file().set_title("Choose where to save the songs");
        if let Some(existing) = start
            .as_deref()
            .map(Path::new)
            .and_then(|dir| dir.ancestors().find(|p| p.is_dir()))
        {
            picker = picker.set_directory(existing);
        }
        picker
            .blocking_pick_folder()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.display().to_string())
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))
}

#[tauri::command]
pub async fn start_backup(track_ids: Vec<u32>, dest: String, export_playlists: bool) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let dest = PathBuf::from(dest.trim());
        if !dest.is_absolute() {
            return Err("Choose a folder to save the songs in.".to_string());
        }
        let (all_tracks, playlists) = DjManager::cached_hardware_library();
        if all_tracks.is_empty() {
            return Err("Connect your Dell DJ and wait for its songs to load first.".to_string());
        }
        let wanted: std::collections::HashSet<u32> = track_ids.into_iter().collect();
        let to_copy: Vec<Track> = all_tracks.iter().filter(|t| wanted.contains(&t.id)).cloned().collect();
        backup::start(to_copy, all_tracks, playlists, dest, export_playlists)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
}

#[tauri::command]
pub fn get_backup_status() -> BackupStatus {
    backup::status()
}

/// Stop after the song being copied (stopping mid-transfer can leave the player stuck)
#[tauri::command]
pub fn cancel_backup() {
    backup::cancel();
}

#[tauri::command]
pub fn open_folder(app: tauri::AppHandle, path: String) -> Result<(), String> {
    app.opener().open_path(path, None::<String>).map_err(|e| e.to_string())
}
