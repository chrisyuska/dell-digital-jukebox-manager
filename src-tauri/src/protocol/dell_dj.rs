use crate::models::{DeviceStatus, LcdDisplayState, Playlist, Track};
use crate::protocol::hidden_command;
use crate::protocol::simulator::SIMULATOR;
use id3::{Tag, TagLike};
use std::path::Path;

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

pub struct DjManager;

impl DjManager {
    /// Checks whether physical Dell DJ hardware is connected via USB
    pub fn is_hardware_connected() -> bool {
        #[cfg(feature = "hardware-usb")]
        {
            use rusb::UsbContext;
            let rusb_found = std::panic::catch_unwind(|| {
                if let Ok(context) = rusb::Context::new() {
                    if let Ok(devices) = context.devices() {
                        for device in devices.iter() {
                            if let Ok(desc) = device.device_descriptor() {
                                let vid = desc.vendor_id();
                                let pid = desc.product_id();
                                if (vid == DELL_VENDOR_ID && (pid == DELL_DJ_1ST_GEN_PID || pid == DELL_POCKET_DJ_PID))
                                    || (vid == CREATIVE_VENDOR_ID && pid == CREATIVE_ZEN_XTRA_PID)
                                {
                                    return true;
                                }
                            }
                        }
                    }
                }
                false
            }).unwrap_or(false);

            if rusb_found {
                return true;
            }
        }

        // Secondary check via lsusb command on Linux
        #[cfg(target_os = "linux")]
        if let Ok(output) = hidden_command("lsusb").output() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if stdout.contains("413c:4500")
                || stdout.contains("413c:4501")
                || stdout.contains("041e:4111")
                || stdout.contains("Dell Computer")
            {
                return true;
            }
        }

        // Secondary check via Windows PnP when WinUSB is not yet bound or libusb cannot enumerate
        #[cfg(target_os = "windows")]
        {
            let check_cmd = r#"
                $devs = @(
                    Get-PnpDevice -PresentOnly -InstanceId "USB\VID_413C&PID_4500*" -ErrorAction SilentlyContinue
                    Get-PnpDevice -PresentOnly -InstanceId "USB\VID_413C&PID_4501*" -ErrorAction SilentlyContinue
                    Get-PnpDevice -PresentOnly -InstanceId "USB\VID_041E&PID_4111*" -ErrorAction SilentlyContinue
                ) | Where-Object { $_ -ne $null }
                if ($devs.Count -gt 0) { Write-Output "FOUND" }
            "#;
            if let Ok(output) = hidden_command("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", check_cmd])
                .output()
            {
                if String::from_utf8_lossy(&output.stdout).trim() == "FOUND" {
                    return true;
                }
            }
        }

        false
    }

    /// Checks if host has `libnjb-tools` installed
    pub fn has_system_libnjb() -> bool {
        #[cfg(target_os = "windows")]
        {
            false
        }
        #[cfg(not(target_os = "windows"))]
        {
            hidden_command("which")
                .arg("njb-ping")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        }
    }

    /// Get current device status (either physical hardware or simulated)
    pub fn get_status(force_simulation: bool) -> DeviceStatus {
        let hardware_connected = Self::is_hardware_connected();

        if hardware_connected && !force_simulation {
            // Physical hardware path
            let mut status = DeviceStatus {
                connected: true,
                model_name: "Dell Digital Jukebox (Hardware Connected)".to_string(),
                owner_name: "Dell DJ User".to_string(),
                firmware_version: "v1.10.x".to_string(),
                battery_percent: 100,
                is_charging: true,
                total_space_mb: 19_073,
                free_space_mb: 15_000,
                tracks_count: 0,
                playlists_count: 0,
                is_simulated: false,
                connection_mode: "Hardware (USB PDE Protocol)".to_string(),
            };

            // If libnjb-tools is installed, query njb-ping & njb-owner
            if Self::has_system_libnjb() {
                if let Ok(owner_out) = hidden_command("njb-owner").output() {
                    if owner_out.status.success() {
                        let out_str = String::from_utf8_lossy(&owner_out.stdout);
                        if let Some(line) = out_str.lines().find(|l| l.contains("Owner:")) {
                            status.owner_name = line.replace("Owner:", "").trim().to_string();
                        }
                    }
                }
            }

            status
        } else {
            // Simulator path
            let sim = SIMULATOR.lock().unwrap();
            sim.status.clone()
        }
    }

    /// List all tracks on the device
    pub fn list_tracks(force_simulation: bool) -> Vec<Track> {
        let hardware_connected = Self::is_hardware_connected();

        if hardware_connected && !force_simulation && Self::has_system_libnjb() {
            let mut tracks = Vec::new();
            if let Ok(output) = hidden_command("njb-tracks").output() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                // Parse njb-tracks output format
                // Typical format: ID: 123 | Title: ... | Artist: ...
                for line in stdout.lines() {
                    if let Some(parsed) = Self::parse_njb_track_line(line) {
                        tracks.push(parsed);
                    }
                }
            }
            if !tracks.is_empty() {
                return tracks;
            }
        }

        // Fallback or simulated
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
            // Run njb-sendtr:
            // njb-sendtr -t "Title" -a "Artist" -l "Album" -g "Genre" -y "Year" -n "TrackNr" filepath
            let status = hidden_command("njb-sendtr")
                .arg("-t")
                .arg(&title)
                .arg("-a")
                .arg(&artist)
                .arg("-l")
                .arg(&album)
                .arg("-g")
                .arg(&genre)
                .arg("-y")
                .arg(year.to_string())
                .arg("-n")
                .arg(track_nr.to_string())
                .arg(file_path)
                .status()
                .map_err(|e| format!("Failed to run njb-sendtr: {}", e))?;

            if !status.success() {
                return Err("njb-sendtr returned an error during transfer".to_string());
            }

            return Ok(Track {
                id: 999,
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
            let status = hidden_command("njb-delfile")
                .arg(track_id.to_string())
                .status()
                .map_err(|e| format!("Failed to run njb-delfile: {}", e))?;

            if !status.success() {
                return Err("njb-delfile failed to delete track on hardware".to_string());
            }
            return Ok(());
        }

        let mut sim = SIMULATOR.lock().unwrap();
        sim.delete_track(track_id)
    }

    /// Set owner string on device
    pub fn set_owner_name(new_name: &str, force_simulation: bool) -> Result<(), String> {
        let hardware_connected = Self::is_hardware_connected();

        if hardware_connected && !force_simulation && Self::has_system_libnjb() {
            let status = hidden_command("njb-owner")
                .arg(new_name)
                .status()
                .map_err(|e| format!("Failed to set owner on hardware: {}", e))?;

            if !status.success() {
                return Err("Failed to update owner string on device".to_string());
            }
            return Ok(());
        }

        let mut sim = SIMULATOR.lock().unwrap();
        sim.set_owner_name(new_name);
        Ok(())
    }

    /// List playlists
    pub fn list_playlists(_force_simulation: bool) -> Vec<Playlist> {
        let sim = SIMULATOR.lock().unwrap();
        sim.playlists.clone()
    }

    /// Create new playlist
    pub fn create_playlist(name: &str, track_ids: &[u32], _force_simulation: bool) -> Result<Playlist, String> {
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
    pub fn delete_playlist(id: u32, _force_simulation: bool) -> Result<(), String> {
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
                        let found_track = sim.tracks.iter().find(|t| t.id == track_id).cloned();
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

    fn parse_njb_track_line(line: &str) -> Option<Track> {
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
}
