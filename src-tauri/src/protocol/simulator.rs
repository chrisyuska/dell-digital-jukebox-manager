use crate::models::{DeviceStatus, LcdDisplayState, Playlist, Track};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct SimulatedDj {
    pub status: DeviceStatus,
    pub tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub lcd_state: LcdDisplayState,
    pub data_dir: PathBuf,
}

impl SimulatedDj {
    pub fn new() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        let data_dir = PathBuf::from(home).join(".config").join("dell-dj-manager");
        let _ = fs::create_dir_all(&data_dir);

        let mut initial_tracks = Vec::new();
        // Sample vintage 2003-era tracks for initial simulated state
        initial_tracks.push(Track {
            id: 1,
            title: "Clocks".to_string(),
            artist: "Coldplay".to_string(),
            album: "A Rush of Blood to the Head".to_string(),
            genre: "Alternative".to_string(),
            year: 2002,
            track_nr: 5,
            length_sec: 307,
            bitrate_kbps: 192,
            filesize_bytes: 7_372_800,
            filename: "05 - Clocks.mp3".to_string(),
            codec: "MP3".to_string(),
        });
        initial_tracks.push(Track {
            id: 2,
            title: "Seven Nation Army".to_string(),
            artist: "The White Stripes".to_string(),
            album: "Elephant".to_string(),
            genre: "Rock".to_string(),
            year: 2003,
            track_nr: 1,
            length_sec: 232,
            bitrate_kbps: 256,
            filesize_bytes: 7_424_000,
            filename: "01 - Seven Nation Army.mp3".to_string(),
            codec: "MP3".to_string(),
        });
        initial_tracks.push(Track {
            id: 3,
            title: "Hey Ya!".to_string(),
            artist: "OutKast".to_string(),
            album: "Speakerboxxx/The Love Below".to_string(),
            genre: "Hip-Hop".to_string(),
            year: 2003,
            track_nr: 11,
            length_sec: 235,
            bitrate_kbps: 320,
            filesize_bytes: 9_400_000,
            filename: "11 - Hey Ya!.mp3".to_string(),
            codec: "MP3".to_string(),
        });
        initial_tracks.push(Track {
            id: 4,
            title: "Mr. Brightside".to_string(),
            artist: "The Killers".to_string(),
            album: "Hot Fuss".to_string(),
            genre: "Indie Rock".to_string(),
            year: 2004,
            track_nr: 2,
            length_sec: 223,
            bitrate_kbps: 192,
            filesize_bytes: 5_352_000,
            filename: "02 - Mr. Brightside.mp3".to_string(),
            codec: "MP3".to_string(),
        });

        let mut playlists = Vec::new();
        playlists.push(Playlist {
            id: 1,
            name: "Road Trip 2004".to_string(),
            track_ids: vec![1, 2, 3, 4],
        });

        let total_space_mb: u64 = 19_073; // 20GB HDD formatted
        let used_bytes: u64 = initial_tracks.iter().map(|t| t.filesize_bytes).sum();
        let used_mb: u64 = (used_bytes / (1024 * 1024)) + 350; // Plus firmware/OS partition
        let free_space_mb = total_space_mb.saturating_sub(used_mb);

        let status = DeviceStatus {
            connected: true,
            model_name: "Dell Digital Jukebox 20GB (1st Gen)".to_string(),
            owner_name: "Yuska's DJ".to_string(),
            firmware_version: "v1.10.05".to_string(),
            battery_percent: 92,
            is_charging: true,
            total_space_mb,
            free_space_mb,
            tracks_count: initial_tracks.len(),
            playlists_count: playlists.len(),
            is_simulated: true,
            connection_mode: "Simulated Device (Waiting for USB Cable)".to_string(),
        };

        let lcd_state = LcdDisplayState {
            screen_mode: "now_playing".to_string(),
            title: "Seven Nation Army".to_string(),
            subtitle: "The White Stripes".to_string(),
            detail: "Elephant (2003)".to_string(),
            elapsed_sec: 74,
            total_sec: 232,
            battery_bars: 4,
            is_playing: true,
            volume_level: 18,
            scroll_index: 0,
            menu_items: vec![
                "Playlists".to_string(),
                "Albums".to_string(),
                "Artists".to_string(),
                "Genres".to_string(),
                "All Tracks".to_string(),
                "Data Files".to_string(),
                "Settings".to_string(),
            ],
        };

        Self {
            status,
            tracks: initial_tracks,
            playlists,
            lcd_state,
            data_dir,
        }
    }

    pub fn recalculate_space(&mut self) {
        let total_space_mb: u64 = 19_073;
        let used_bytes: u64 = self.tracks.iter().map(|t| t.filesize_bytes).sum();
        let used_mb: u64 = (used_bytes / (1024 * 1024)) + 350;
        self.status.free_space_mb = total_space_mb.saturating_sub(used_mb);
        self.status.tracks_count = self.tracks.len();
        self.status.playlists_count = self.playlists.len();
    }

    pub fn add_track(&mut self, track: Track) {
        self.tracks.push(track);
        self.recalculate_space();
    }

    pub fn delete_track(&mut self, track_id: u32) -> Result<(), String> {
        let before_len = self.tracks.len();
        self.tracks.retain(|t| t.id != track_id);
        if self.tracks.len() == before_len {
            return Err(format!("Track ID {} not found", track_id));
        }
        // Remove from playlists as well
        for pl in &mut self.playlists {
            pl.track_ids.retain(|&id| id != track_id);
        }
        self.recalculate_space();
        Ok(())
    }

    pub fn set_owner_name(&mut self, new_name: &str) {
        self.status.owner_name = new_name.to_string();
    }

    pub fn next_track_id(&self) -> u32 {
        self.tracks.iter().map(|t| t.id).max().unwrap_or(0) + 1
    }
}

pub static SIMULATOR: once_cell::sync::Lazy<Mutex<SimulatedDj>> =
    once_cell::sync::Lazy::new(|| Mutex::new(SimulatedDj::new()));
