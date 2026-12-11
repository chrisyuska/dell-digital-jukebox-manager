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
        
        let popular_songs = [
            ("In the End", "Linkin Park", "Hybrid Theory", 2000, 216),
            ("The Middle", "Jimmy Eat World", "Bleed American", 2001, 166),
            ("Sweetness", "Jimmy Eat World", "Bleed American", 2001, 220),
            ("Bleed American", "Jimmy Eat World", "Bleed American", 2001, 182),
            ("All the Small Things", "blink-182", "Enema of the State", 1999, 167),
            ("What's My Age Again?", "blink-182", "Enema of the State", 1999, 148),
            ("First Date", "blink-182", "Take Off Your Pants and Jacket", 2001, 171),
            ("Fat Lip", "Sum 41", "All Killer No Filler", 2001, 178),
            ("In Too Deep", "Sum 41", "All Killer No Filler", 2001, 207),
            ("Drive", "Incubus", "Make Yourself", 1999, 232),
            ("Wish You Were Here", "Incubus", "Morning View", 2001, 212),
            ("Pardon Me", "Incubus", "Make Yourself", 1999, 223),
            ("The Zephyr Song", "Red Hot Chili Peppers", "By the Way", 2002, 232),
            ("By the Way", "Red Hot Chili Peppers", "By the Way", 2002, 217),
            ("Can't Stop", "Red Hot Chili Peppers", "By the Way", 2002, 269),
            ("Seven Nation Army", "The White Stripes", "Elephant", 2003, 232),
            ("Fell In Love With a Girl", "The White Stripes", "White Blood Cells", 2001, 110),
            ("Hardest Button to Button", "The White Stripes", "Elephant", 2003, 212),
            ("Clocks", "Coldplay", "A Rush of Blood to the Head", 2002, 307),
            ("The Scientist", "Coldplay", "A Rush of Blood to the Head", 2002, 309),
            ("Yellow", "Coldplay", "Parachutes", 2000, 269),
            ("In My Place", "Coldplay", "A Rush of Blood to the Head", 2002, 228),
            ("Such Great Heights", "The Postal Service", "Give Up", 2003, 266),
            ("The District Sleeps Alone Tonight", "The Postal Service", "Give Up", 2003, 284),
            ("We Will Become Silhouettes", "The Postal Service", "Give Up", 2003, 300),
            ("Float On", "Modest Mouse", "Good News for People Who Love Bad News", 2004, 208),
            ("Ocean Breathes Salty", "Modest Mouse", "Good News for People Who Love Bad News", 2004, 229),
            ("Mr. Brightside", "The Killers", "Hot Fuss", 2004, 222),
            ("Somebody Told Me", "The Killers", "Hot Fuss", 2004, 197),
            ("Take Me Out", "Franz Ferdinand", "Franz Ferdinand", 2004, 237),
            ("Like a Stone", "Audioslave", "Audioslave", 2002, 294),
            ("Cochise", "Audioslave", "Audioslave", 2002, 222),
            ("Show Me How to Live", "Audioslave", "Audioslave", 2002, 277),
            ("All My Life", "Foo Fighters", "One by One", 2002, 263),
            ("Times Like These", "Foo Fighters", "One by One", 2002, 265),
            ("Somewhere I Belong", "Linkin Park", "Meteora", 2003, 213),
            ("Faint", "Linkin Park", "Meteora", 2003, 162),
            ("Numb", "Linkin Park", "Meteora", 2003, 187),
            ("Cute Without the 'E'", "Taking Back Sunday", "tell all your friends", 2002, 213),
            // Track 40: Matches the user's authentic Dell DJ reference photo
            ("The Blue Channel", "Taking Back Sunday", "tell all your friends", 2002, 162),
            ("Timberwolves at New Jersey", "Taking Back Sunday", "tell all your friends", 2002, 203),
            ("You're So Last Summer", "Taking Back Sunday", "tell all your friends", 2002, 179),
            ("There's No 'I' in Team", "Taking Back Sunday", "tell all your friends", 2002, 228),
            ("Great Romances of the 20th Century", "Taking Back Sunday", "tell all your friends", 2002, 215),
            ("Bike Scene", "Taking Back Sunday", "tell all your friends", 2002, 231),
            ("Ghost Man on Third", "Taking Back Sunday", "tell all your friends", 2002, 239),
            ("Head Club", "Taking Back Sunday", "tell all your friends", 2002, 231),
            ("Hey Ya!", "OutKast", "Speakerboxxx/The Love Below", 2003, 235),
            ("Roses", "OutKast", "Speakerboxxx/The Love Below", 2003, 369),
            ("Stacy's Mom", "Fountains of Wayne", "Welcome Interstate Managers", 2003, 198),
            ("Are You Gonna Be My Girl", "Jet", "Get Born", 2003, 213),
            ("No One Knows", "Queens of the Stone Age", "Songs for the Deaf", 2002, 278),
            ("Go With the Flow", "Queens of the Stone Age", "Songs for the Deaf", 2002, 187),
            ("Bring Me to Life", "Evanescence", "Fallen", 2003, 237),
            ("Going Under", "Evanescence", "Fallen", 2003, 215),
            ("American Idiot", "Green Day", "American Idiot", 2004, 174),
            ("Boulevard of Broken Dreams", "Green Day", "American Idiot", 2004, 260),
            ("Holiday", "Green Day", "American Idiot", 2004, 232),
            ("Wake Me Up When September Ends", "Green Day", "American Idiot", 2004, 285),
            ("Jesus of Suburbia", "Green Day", "American Idiot", 2004, 548),
        ];

        for (idx, song) in popular_songs.iter().enumerate() {
            let id = (idx + 1) as u32;
            let filesize = (song.4 as u64) * 24_000 + 400_000;
            initial_tracks.push(Track {
                id,
                title: song.0.to_string(),
                artist: song.1.to_string(),
                album: song.2.to_string(),
                genre: "Rock / Alternative".to_string(),
                year: song.3,
                track_nr: (idx % 12 + 1) as u16,
                length_sec: song.4,
                bitrate_kbps: 192,
                filesize_bytes: filesize,
                filename: format!("{:02} - {}.mp3", idx % 12 + 1, song.0),
                codec: "MP3".to_string(),
            });
        }

        let mut playlists = Vec::new();
        playlists.push(Playlist {
            id: 1,
            name: "Road Trip 2004".to_string(),
            track_ids: vec![1, 2, 16, 19, 23, 28, 39, 40, 48, 56],
        });
        playlists.push(Playlist {
            id: 2,
            name: "Tell All Your Friends (Full Album)".to_string(),
            track_ids: vec![39, 40, 41, 42, 43, 44, 45, 46, 47],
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
            title: "The Blue Channel".to_string(),
            subtitle: "Taking Back Sunday".to_string(),
            detail: "tell all your friends".to_string(),
            elapsed_sec: 19,
            total_sec: 162,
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
