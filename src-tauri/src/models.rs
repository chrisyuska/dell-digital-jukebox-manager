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
    /// True while device info (owner, firmware, storage) is still being read from connected hardware
    #[serde(default)]
    pub device_info_loading: bool,
    /// What the device reports about outside power (USB or AC adapter): Some(true) when on it,
    /// Some(false) when on battery, None when not read (simulator, or handshake failed)
    #[serde(default)]
    pub external_power: Option<bool>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_track_serialization_roundtrip() {
        let track = Track {
            id: 42,
            title: "Test Song".to_string(),
            artist: "Test Artist".to_string(),
            album: "Test Album".to_string(),
            genre: "Rock".to_string(),
            year: 2003,
            track_nr: 3,
            length_sec: 215,
            bitrate_kbps: 192,
            filesize_bytes: 5_160_000,
            filename: "03 - Test Song.mp3".to_string(),
            codec: "MP3".to_string(),
        };

        let json = serde_json::to_string(&track).expect("failed to serialize Track");
        let deserialized: Track = serde_json::from_str(&json).expect("failed to deserialize Track");

        assert_eq!(deserialized.id, 42);
        assert_eq!(deserialized.title, "Test Song");
        assert_eq!(deserialized.artist, "Test Artist");
        assert_eq!(deserialized.album, "Test Album");
        assert_eq!(deserialized.genre, "Rock");
        assert_eq!(deserialized.year, 2003);
        assert_eq!(deserialized.track_nr, 3);
        assert_eq!(deserialized.length_sec, 215);
        assert_eq!(deserialized.bitrate_kbps, 192);
        assert_eq!(deserialized.filesize_bytes, 5_160_000);
        assert_eq!(deserialized.filename, "03 - Test Song.mp3");
        assert_eq!(deserialized.codec, "MP3");
    }

    #[test]
    fn test_playlist_serialization_roundtrip() {
        let playlist = Playlist {
            id: 1,
            name: "Awesome Mix Vol. 1".to_string(),
            track_ids: vec![10, 20, 30],
        };

        let json = serde_json::to_string(&playlist).expect("failed to serialize Playlist");
        let deserialized: Playlist = serde_json::from_str(&json).expect("failed to deserialize Playlist");

        assert_eq!(deserialized.id, 1);
        assert_eq!(deserialized.name, "Awesome Mix Vol. 1");
        assert_eq!(deserialized.track_ids, vec![10, 20, 30]);
    }

    #[test]
    fn test_device_status_serialization_roundtrip() {
        let status = DeviceStatus {
            connected: true,
            model_name: "Dell Digital Jukebox 20GB (1st Gen)".to_string(),
            owner_name: "My DJ".to_string(),
            firmware_version: "v1.10.05".to_string(),
            battery_percent: 85,
            is_charging: false,
            total_space_mb: 19_073,
            free_space_mb: 14_200,
            tracks_count: 60,
            playlists_count: 2,
            is_simulated: true,
            connection_mode: "Simulated Device".to_string(),
            device_info_loading: false,
            external_power: None,
        };

        let json = serde_json::to_string(&status).expect("failed to serialize DeviceStatus");
        let deserialized: DeviceStatus = serde_json::from_str(&json).expect("failed to deserialize DeviceStatus");

        assert_eq!(deserialized.connected, true);
        assert_eq!(deserialized.model_name, "Dell Digital Jukebox 20GB (1st Gen)");
        assert_eq!(deserialized.owner_name, "My DJ");
        assert_eq!(deserialized.firmware_version, "v1.10.05");
        assert_eq!(deserialized.battery_percent, 85);
        assert_eq!(deserialized.is_charging, false);
        assert_eq!(deserialized.total_space_mb, 19_073);
        assert_eq!(deserialized.free_space_mb, 14_200);
        assert_eq!(deserialized.tracks_count, 60);
        assert_eq!(deserialized.playlists_count, 2);
        assert_eq!(deserialized.is_simulated, true);
        assert_eq!(deserialized.connection_mode, "Simulated Device");
    }

    #[test]
    fn test_transfer_progress_serialization_roundtrip() {
        let progress = TransferProgress {
            current_file: "01 - The Middle.mp3".to_string(),
            current_track_index: 1,
            total_tracks: 10,
            percent_complete: 25.5,
            bytes_transferred: 1_200_000,
            total_bytes: 4_800_000,
            speed_kbps: 1024.0,
            status_message: "Transferring track 1 of 10...".to_string(),
        };

        let json = serde_json::to_string(&progress).expect("failed to serialize TransferProgress");
        let deserialized: TransferProgress = serde_json::from_str(&json).expect("failed to deserialize TransferProgress");

        assert_eq!(deserialized.current_file, "01 - The Middle.mp3");
        assert_eq!(deserialized.current_track_index, 1);
        assert_eq!(deserialized.total_tracks, 10);
        assert!((deserialized.percent_complete - 25.5).abs() < f32::EPSILON);
        assert_eq!(deserialized.bytes_transferred, 1_200_000);
        assert_eq!(deserialized.total_bytes, 4_800_000);
        assert!((deserialized.speed_kbps - 1024.0).abs() < f32::EPSILON);
        assert_eq!(deserialized.status_message, "Transferring track 1 of 10...");
    }

    #[test]
    fn test_lcd_display_state_serialization_roundtrip() {
        let lcd = LcdDisplayState {
            screen_mode: "now_playing".to_string(),
            title: "The Blue Channel".to_string(),
            subtitle: "Taking Back Sunday".to_string(),
            detail: "tell all your friends".to_string(),
            elapsed_sec: 19,
            total_sec: 162,
            battery_bars: 4,
            is_playing: true,
            volume_level: 18,
            scroll_index: 0,
            menu_items: vec!["Playlists".to_string(), "Albums".to_string()],
        };

        let json = serde_json::to_string(&lcd).expect("failed to serialize LcdDisplayState");
        let deserialized: LcdDisplayState = serde_json::from_str(&json).expect("failed to deserialize LcdDisplayState");

        assert_eq!(deserialized.screen_mode, "now_playing");
        assert_eq!(deserialized.title, "The Blue Channel");
        assert_eq!(deserialized.subtitle, "Taking Back Sunday");
        assert_eq!(deserialized.detail, "tell all your friends");
        assert_eq!(deserialized.elapsed_sec, 19);
        assert_eq!(deserialized.total_sec, 162);
        assert_eq!(deserialized.battery_bars, 4);
        assert_eq!(deserialized.is_playing, true);
        assert_eq!(deserialized.volume_level, 18);
        assert_eq!(deserialized.scroll_index, 0);
        assert_eq!(deserialized.menu_items.len(), 2);
    }
}
