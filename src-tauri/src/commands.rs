use crate::models::{DeviceStatus, LcdDisplayState, Playlist, TagEdit, Track};
use crate::protocol::backup::{self, BackupStatus};
use crate::protocol::dell_dj::{get_debug_logs, DjManager};
use crate::protocol::driver_detector::{DriverDetector, DriverStatus};
use crate::protocol::upload::{self, ScanResult, UploadStatus};
use std::path::{Path, PathBuf};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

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
pub async fn delete_track_file(track_id: u32, force_simulation: Option<bool>) -> Result<(), String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::delete_track(track_id, sim))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
}

/// Change a track's title, artist or album; resolves to the track as changed
#[tauri::command]
pub async fn update_track_tags(track_id: u32, edit: TagEdit, force_simulation: Option<bool>) -> Result<Track, String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::update_track_tags(track_id, &edit, sim))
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
pub async fn set_playlist_tracks(
    id: u32,
    track_ids: Vec<u32>,
    force_simulation: Option<bool>,
) -> Result<Playlist, String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::set_playlist_tracks(id, &track_ids, sim))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
}

/// Rename a playlist and/or change its songs or their order; resolves to the playlist as changed
#[tauri::command]
pub async fn edit_playlist(
    id: u32,
    name: String,
    track_ids: Vec<u32>,
    force_simulation: Option<bool>,
) -> Result<Playlist, String> {
    let sim = force_simulation.unwrap_or(false);
    tokio::task::spawn_blocking(move || DjManager::edit_playlist(id, &name, &track_ids, sim))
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

/// The udev rule that lets Linux users reach the player without sudo (also shipped in the .deb)
pub const UDEV_RULES: &str = include_str!("../linux/60-dell-dj.rules");

#[tauri::command]
pub fn generate_udev_rules() -> String {
    UDEV_RULES.to_string()
}

/// The app's version, as built (the release workflow sets it from the release tag)
#[tauri::command]
pub fn get_app_version(app: tauri::AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
pub async fn get_debug_info() -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(|| {
        let logs = get_debug_logs();
        let device = DjManager::connected_device();
        let libnjb = DjManager::libnjb_available();
        serde_json::json!({
            "app_version": env!("CARGO_PKG_VERSION"),
            "os": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            "hardware_connected": device.is_some(),
            "device": device.map(|d| format!("{} ({})", d.name, d.usb_id())),
            "libnjb_loaded": libnjb,
            "logs": logs
        })
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))
}

// ---------- Copy songs from the player to the computer ----------

/// "Dell DJ Backup" in the user's Music folder (or their home folder if there's no Music folder)
#[tauri::command]
pub fn default_backup_folder(app: tauri::AppHandle) -> String {
    let base = app
        .path()
        .audio_dir()
        .or_else(|_| app.path().home_dir())
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("Dell DJ Backup").display().to_string()
}

/// The system's folder picker, opened at `start` (or the nearest folder above it that exists)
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

/// Show a folder in the file manager. Only folders: handing the system a file path would open
/// (or, for a program, run) it.
#[tauri::command]
pub fn open_folder(app: tauri::AppHandle, path: String) -> Result<(), String> {
    if !Path::new(&path).is_dir() {
        return Err(format!("{} isn't a folder.", path));
    }
    app.opener().open_path(path, None::<String>).map_err(|e| e.to_string())
}

/// Where new versions are published
const RELEASES_PAGE: &str = "https://github.com/chrisyuska/dell-digital-jukebox-manager/releases/latest";

/// Open the page for the latest release in the web browser
#[tauri::command]
pub fn open_releases_page(app: tauri::AppHandle) -> Result<(), String> {
    app.opener().open_url(RELEASES_PAGE, None::<String>).map_err(|e| e.to_string())
}

// ---------- Add songs from the computer to the player ----------

/// The system's file picker, for choosing songs; resolves to the files chosen (none if cancelled)
#[tauri::command]
pub async fn pick_song_files(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Choose songs or playlists to add to the Dell DJ")
            // Songs the player plays, songs converted to MP3, and playlists
            .add_filter(
                "Songs and playlists",
                &[
                    "mp3", "wma", "wav", "flac", "m4a", "m4b", "aac", "ogg", "oga", "aif", "aiff", "aifc", "mp2", "m3u",
                    "m3u8", "MP3", "WMA", "WAV", "FLAC", "M4A", "M4B", "AAC", "OGG", "OGA", "AIF", "AIFF", "AIFC", "MP2",
                    "M3U", "M3U8",
                ],
            )
            .blocking_pick_files()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .map(|p| p.display().to_string())
            .collect()
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))
}

/// The system's folder picker, for choosing folders of songs
#[tauri::command]
pub async fn pick_song_folders(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Choose folders of songs to add to the Dell DJ")
            .blocking_pick_folders()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .map(|p| p.display().to_string())
            .collect()
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))
}

/// The songs in the files and folders given, with their tags
#[tauri::command]
pub async fn scan_songs(paths: Vec<String>) -> Result<ScanResult, String> {
    tokio::task::spawn_blocking(move || upload::scan(&paths))
        .await
        .map_err(|e| format!("Task join error: {}", e))
}

#[tauri::command]
pub async fn start_upload(paths: Vec<String>, bitrate: Option<u16>) -> Result<(), String> {
    let kbps = crate::protocol::convert::checked_bitrate(bitrate);
    tokio::task::spawn_blocking(move || upload::start(paths, kbps))
        .await
        .map_err(|e| format!("Task join error: {}", e))?
}

#[tauri::command]
pub fn get_upload_status() -> UploadStatus {
    upload::status()
}

/// The songs the last run added, as the player lists them
#[tauri::command]
pub fn get_uploaded_tracks() -> Vec<Track> {
    upload::added_tracks()
}

/// Stop after the song being sent (stopping mid-transfer can leave the player stuck)
#[tauri::command]
pub fn cancel_upload() {
    upload::cancel();
}
