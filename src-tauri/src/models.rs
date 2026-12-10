use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: u32,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: u16,
    pub track_nr: u16,
    pub length_sec: u32,
    pub bitrate_kbps: u32,
    pub filesize_bytes: u64,
    pub filename: String,
    pub codec: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: u32,
    pub name: String,
    pub track_ids: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceStatus {
    pub connected: bool,
    pub model_name: String,
    pub owner_name: String,
    pub firmware_version: String,
    pub battery_percent: u8,
    pub is_charging: bool,
    pub total_space_mb: u64,
    pub free_space_mb: u64,
    pub tracks_count: usize,
    pub playlists_count: usize,
    pub is_simulated: bool,
    pub connection_mode: String, // "Hardware (libnjb)", "Hardware (Direct USB)", or "Simulated Device"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferProgress {
    pub current_file: String,
    pub current_track_index: usize,
    pub total_tracks: usize,
    pub percent_complete: f32,
    pub bytes_transferred: u64,
    pub total_bytes: u64,
    pub speed_kbps: f32,
    pub status_message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LcdDisplayState {
    pub screen_mode: String, // "now_playing", "menu", "status", "transferring"
    pub title: String,
    pub subtitle: String,
    pub detail: String,
    pub elapsed_sec: u32,
    pub total_sec: u32,
    pub battery_bars: u8, // 0 to 4
    pub is_playing: bool,
    pub volume_level: u8, // 0 to 25
    pub scroll_index: usize,
    pub menu_items: Vec<String>,
}
