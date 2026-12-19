//! Copy songs off the Dell DJ into a folder on the computer, laid out as
//! `Artist/Album/NN - Title.ext`, with the device's details written into each song's tags.
//!
//! A manifest in the destination (`.dell-dj-backup.json`) records which device tracks were
//! copied where, so a stopped or interrupted copy picks up where it left off. File sizes can't be
//! used for that: writing tags changes them.

use crate::models::{Playlist, Track};
use crate::protocol::audio_file;
use crate::protocol::dell_dj::{log_debug, DjManager};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

const MANIFEST_NAME: &str = ".dell-dj-backup.json";

#[derive(Debug, Clone, Serialize)]
pub struct BackupFailure {
    pub title: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct BackupStatus {
    pub running: bool,
    pub dest: String,
    pub total: usize,
    /// Tracks handled so far: copied + skipped + failed
    pub done: usize,
    pub copied: usize,
    pub skipped: usize,
    pub failed: Vec<BackupFailure>,
    /// "Artist – Title" of the song being copied
    pub current: Option<String>,
    pub current_percent: u8,
    /// Device file sizes: all selected tracks, and those handled so far
    pub bytes_total: u64,
    pub bytes_done: u64,
    /// Bytes actually copied and the seconds that took, for estimating time left
    pub bytes_copied: u64,
    pub copy_secs: f64,
    pub cancel_requested: bool,
    pub cancelled: bool,
    /// Why the copy stopped early (e.g. the player was unplugged)
    pub stopped_reason: Option<String>,
    pub playlists_written: usize,
    /// Copied WMA songs that are copy-protected (DRM): saved, but they won't play off the player
    pub drm_protected: usize,
}

static STATUS: Lazy<Mutex<BackupStatus>> = Lazy::new(|| Mutex::new(BackupStatus::default()));
static CANCEL: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Default, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    /// "<track id>-<size>" -> path relative to the destination, with '/' separators
    tracks: BTreeMap<String, String>,
}

fn manifest_key(track: &Track) -> String {
    format!("{}-{}", track.id, track.filesize_bytes)
}

fn load_manifest(dest: &Path) -> Manifest {
    std::fs::read_to_string(dest.join(MANIFEST_NAME))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Manifest { version: 1, tracks: BTreeMap::new() })
}

fn save_manifest(dest: &Path, manifest: &Manifest) -> Result<(), String> {
    let text = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    let tmp = dest.join(format!("{}.tmp", MANIFEST_NAME));
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dest.join(MANIFEST_NAME)).map_err(|e| e.to_string())
}

/// A file or folder name that's valid on Windows, macOS and Linux
pub fn sanitize_component(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    // Windows drops trailing dots and spaces, which would merge "Album." with "Album"
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']).trim();
    let mut out: String = if trimmed.is_empty() { fallback.to_string() } else { trimmed.to_string() };
    // Keep each part short so whole paths stay under Windows' 260-character limit
    if out.chars().count() > 80 {
        out = out.chars().take(80).collect::<String>().trim_end_matches(['.', ' ']).to_string();
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        out.insert(0, '_');
    }
    out
}

/// File extension for a device codec
pub fn codec_extension(codec: &str) -> String {
    match codec.to_ascii_uppercase().as_str() {
        "MP3" => "mp3".to_string(),
        "WMA" => "wma".to_string(),
        "WAV" => "wav".to_string(),
        other => {
            let ext: String = other.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
            if ext.is_empty() { "bin".to_string() } else { ext }
        }
    }
}

/// "Artist/Album/NN - Title.ext" for a track
pub fn track_relative_path(track: &Track) -> String {
    let artist = sanitize_component(&track.artist, "Unknown Artist");
    let album = sanitize_component(&track.album, "Unknown Album");
    let title = sanitize_component(&track.title, &format!("Track {}", track.id));
    let file = if track.track_nr > 0 {
        format!("{:02} - {}", track.track_nr, title)
    } else {
        title
    };
    format!("{}/{}/{}.{}", artist, album, file, codec_extension(&track.codec))
}

/// `rel`, or "name (2).ext", "name (3).ext"… if another track already uses that path or
/// `on_disk` says a file is already there (one this app didn't copy, so it's never overwritten).
/// `taken` holds lowercased paths (Windows and macOS file names ignore case).
pub fn unique_relative_path(rel: &str, taken: &HashSet<String>, on_disk: impl Fn(&str) -> bool) -> String {
    let free = |candidate: &str| !taken.contains(&candidate.to_lowercase()) && !on_disk(candidate);
    if free(rel) {
        return rel.to_string();
    }
    let (stem, ext) = match rel.rfind('.') {
        Some(dot) if dot > rel.rfind('/').map_or(0, |s| s + 1) => (&rel[..dot], &rel[dot..]),
        _ => (rel, ""),
    };
    (2..).map(|n| format!("{} ({}){}", stem, n, ext)).find(|c| free(c)).unwrap()
}

/// `dest` joined with a '/'-separated relative path, using this system's separators
fn under(dest: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(dest.to_path_buf(), |path, part| path.join(part))
}

/// Order songs are copied in: artist, album, track number, title
fn sort_for_copy(tracks: &mut [Track]) {
    tracks.sort_by(|a, b| {
        a.artist
            .to_lowercase()
            .cmp(&b.artist.to_lowercase())
            .then_with(|| a.album.to_lowercase().cmp(&b.album.to_lowercase()))
            .then_with(|| a.track_nr.cmp(&b.track_nr))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
}

/// Write the device's details into an MP3's ID3 tag, keeping anything else already in it
fn write_mp3_tags(path: &Path, track: &Track) -> Result<(), String> {
    use id3::{Tag, TagLike, Version};
    // A tag that exists but can't be read is left alone: rewriting it would drop what's in it
    let mut tag = id3::no_tag_ok(Tag::read_from_path(path))
        .map_err(|e| format!("its existing tag couldn't be read ({})", e))?
        .unwrap_or_else(Tag::new);
    let set = |value: &str| !value.trim().is_empty();
    if set(&track.title) {
        tag.set_title(track.title.trim());
    }
    if set(&track.artist) {
        tag.set_artist(track.artist.trim());
    }
    if set(&track.album) {
        tag.set_album(track.album.trim());
    }
    if set(&track.genre) {
        tag.set_genre(track.genre.trim());
    }
    if track.year > 0 {
        tag.set_year(track.year as i32);
    }
    if track.track_nr > 0 {
        tag.set_track(track.track_nr as u32);
    }
    // ID3v2.3 is what older players and Windows read most reliably
    tag.write_to_path(path, Version::Id3v23).map_err(|e| e.to_string())
}

/// The device's details for a song, as tags to write into a WMA or WAV file
fn device_tags(track: &Track) -> audio_file::Tags {
    let text = |value: &str| Some(value.trim().to_string()).filter(|v| !v.is_empty());
    audio_file::Tags {
        title: text(&track.title),
        artist: text(&track.artist),
        album: text(&track.album),
        genre: text(&track.genre),
        year: track.year,
        track_nr: track.track_nr,
    }
}

/// Move a file, falling back to copy + delete across drives
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to).map_err(|e| format!("Couldn't save to {}: {}", to.display(), e))?;
    let _ = std::fs::remove_file(from);
    Ok(())
}

/// Write `Playlists/<name>.m3u8` for each playlist with at least one copied song
fn write_playlists(dest: &Path, playlists: &[Playlist], all_tracks: &[Track], manifest: &Manifest) -> usize {
    let by_id: std::collections::HashMap<u32, &Track> = all_tracks.iter().map(|t| (t.id, t)).collect();
    let dir = dest.join("Playlists");
    let mut written = 0;
    for pl in playlists {
        // The name as it is, since the file's name can't hold every character
        let mut lines = vec!["#EXTM3U".to_string(), format!("#PLAYLIST:{}", pl.name.trim())];
        for id in &pl.track_ids {
            let Some(track) = by_id.get(id) else { continue };
            let Some(rel) = manifest.tracks.get(&manifest_key(track)) else { continue };
            // -1: length unknown (the M3U convention)
            let secs = if track.length_sec > 0 { i64::from(track.length_sec) } else { -1 };
            lines.push(format!("#EXTINF:{},{} - {}", secs, track.artist, track.title));
            // Relative to the Playlists folder, with this system's separators
            let rel_native = rel.replace('/', std::path::MAIN_SEPARATOR_STR);
            lines.push(format!("..{}{}", std::path::MAIN_SEPARATOR, rel_native));
        }
        if lines.len() == 2 {
            continue;
        }
        let name = sanitize_component(&pl.name, &format!("Playlist {}", pl.id));
        let result = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join(format!("{}.m3u8", name)), lines.join("\n") + "\n"));
        match result {
            Ok(()) => written += 1,
            Err(e) => log_debug(format!("backup: couldn't write playlist '{}': {}", pl.name, e)),
        }
    }
    written
}

/// Ask Windows not to sleep while a long copy runs (cleared when the copying thread ends)
#[cfg(windows)]
fn keep_awake() {
    extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }
    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    unsafe {
        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
    }
}

#[cfg(not(windows))]
fn keep_awake() {}

pub fn status() -> BackupStatus {
    STATUS.lock().unwrap().clone()
}

pub fn cancel() {
    CANCEL.store(true, Ordering::SeqCst);
    STATUS.lock().unwrap().cancel_requested = true;
}

/// Start copying `to_copy` into `dest` on a background thread.
/// `all_tracks` and `playlists` are the whole device library, for writing playlist files.
pub fn start(
    to_copy: Vec<Track>,
    all_tracks: Vec<Track>,
    playlists: Vec<Playlist>,
    dest: PathBuf,
    export_playlists: bool,
) -> Result<(), String> {
    if to_copy.is_empty() {
        return Err("There are no songs to copy.".to_string());
    }
    if crate::protocol::upload::is_running() {
        return Err("Wait for the songs being added to the player to finish first.".to_string());
    }
    std::fs::create_dir_all(&dest).map_err(|e| format!("Couldn't create {}: {}", dest.display(), e))?;

    {
        let mut status = STATUS.lock().unwrap();
        if status.running {
            return Err("A copy is already running.".to_string());
        }
        *status = BackupStatus {
            running: true,
            dest: dest.display().to_string(),
            total: to_copy.len(),
            bytes_total: to_copy.iter().map(|t| t.filesize_bytes).sum(),
            ..Default::default()
        };
    }
    CANCEL.store(false, Ordering::SeqCst);

    std::thread::spawn(move || {
        keep_awake();
        run(to_copy, all_tracks, playlists, dest, export_playlists);
        let mut status = STATUS.lock().unwrap();
        status.running = false;
        status.current = None;
    });
    Ok(())
}

fn run(mut to_copy: Vec<Track>, all_tracks: Vec<Track>, playlists: Vec<Playlist>, dest: PathBuf, export_playlists: bool) {
    log_debug(format!("backup: copying {} songs to {}", to_copy.len(), dest.display()));
    sort_for_copy(&mut to_copy);
    let mut manifest = load_manifest(&dest);
    let mut taken: HashSet<String> = manifest.tracks.values().map(|p| p.to_lowercase()).collect();

    let tmp_dir = std::env::temp_dir().join("dell-dj-manager").join("backup");
    if let Err(e) = std::fs::create_dir_all(&tmp_dir) {
        STATUS.lock().unwrap().stopped_reason = Some(format!("Couldn't create a temporary folder: {}", e));
        return;
    }

    for track in &to_copy {
        if CANCEL.load(Ordering::SeqCst) {
            STATUS.lock().unwrap().cancelled = true;
            break;
        }
        let label = format!("{} – {}", track.artist, track.title);
        let key = manifest_key(track);

        // Already copied here, and still there: skip
        if let Some(rel) = manifest.tracks.get(&key) {
            if under(&dest, rel).exists() {
                let mut status = STATUS.lock().unwrap();
                status.skipped += 1;
                status.done += 1;
                status.bytes_done += track.filesize_bytes;
                continue;
            }
        }

        let rel = match manifest.tracks.get(&key) {
            Some(rel) => rel.clone(), // copied before but since deleted: put it back in the same place
            None => {
                let rel = unique_relative_path(&track_relative_path(track), &taken, |c| under(&dest, c).exists());
                taken.insert(rel.to_lowercase());
                rel
            }
        };

        {
            let mut status = STATUS.lock().unwrap();
            status.current = Some(label.clone());
            status.current_percent = 0;
        }

        let started = Instant::now();
        let tmp = tmp_dir.join(format!("{}.part", track.id));
        let result = DjManager::copy_track_off_device(
            track,
            &tmp,
            Box::new(|pct| STATUS.lock().unwrap().current_percent = pct),
        )
        .and_then(|()| {
            let tagged = match track.codec.to_ascii_uppercase().as_str() {
                "MP3" => write_mp3_tags(&tmp, track),
                "WMA" if crate::protocol::wma::file_is_drm_protected(&tmp) => {
                    // Changing a copy-protected file's header would break it
                    log_debug(format!("backup: '{}' is copy-protected (DRM)", label));
                    STATUS.lock().unwrap().drm_protected += 1;
                    Ok(())
                }
                "WMA" => audio_file::write_wma_tags(&tmp, &device_tags(track)),
                "WAV" => audio_file::write_wav_tags(&tmp, &device_tags(track)),
                _ => Ok(()),
            };
            if let Err(e) = tagged {
                // The song itself is fine; keep it untagged rather than fail
                log_debug(format!("backup: couldn't tag '{}': {}", label, e));
            }
            let final_path = under(&dest, &rel);
            if let Some(parent) = final_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("Couldn't create {}: {}", parent.display(), e))?;
            }
            move_file(&tmp, &final_path)
        });

        match result {
            Ok(()) => {
                manifest.tracks.insert(key, rel);
                if let Err(e) = save_manifest(&dest, &manifest) {
                    log_debug(format!("backup: couldn't save progress file: {}", e));
                }
                let mut status = STATUS.lock().unwrap();
                status.copied += 1;
                status.bytes_copied += track.filesize_bytes;
                status.copy_secs += started.elapsed().as_secs_f64();
            }
            Err(error) => {
                let _ = std::fs::remove_file(&tmp);
                log_debug(format!("backup: failed '{}': {}", label, error));
                STATUS.lock().unwrap().failed.push(BackupFailure { title: label.clone(), error });
                // Every remaining song would fail the same way: stop instead
                if DjManager::is_device_wedged() {
                    let mut status = STATUS.lock().unwrap();
                    status.done += 1;
                    status.bytes_done += track.filesize_bytes;
                    status.stopped_reason = Some(
                        "The Dell DJ stopped responding. Unplug it, plug it back in, and start the copy again: songs already copied will be skipped.".to_string(),
                    );
                    break;
                }
                if !DjManager::is_hardware_connected() {
                    let mut status = STATUS.lock().unwrap();
                    status.done += 1;
                    status.bytes_done += track.filesize_bytes;
                    status.stopped_reason = Some(
                        "The Dell DJ was disconnected. Plug it back in and start the copy again: songs already copied will be skipped.".to_string(),
                    );
                    break;
                }
            }
        }

        let mut status = STATUS.lock().unwrap();
        status.done += 1;
        status.bytes_done += track.filesize_bytes;
    }

    if export_playlists {
        let written = write_playlists(&dest, &playlists, &all_tracks, &manifest);
        STATUS.lock().unwrap().playlists_written = written;
    }

    let status = STATUS.lock().unwrap();
    log_debug(format!(
        "backup: finished: {} copied, {} already there, {} failed, {} playlists{}",
        status.copied,
        status.skipped,
        status.failed.len(),
        status.playlists_written,
        if status.cancelled { " (stopped by user)" } else { "" }
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u32, title: &str, artist: &str, album: &str, nr: u16, codec: &str) -> Track {
        Track {
            id,
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            genre: "Rock".into(),
            year: 2004,
            track_nr: nr,
            length_sec: 200,
            bitrate_kbps: 192,
            filesize_bytes: 1000 + id as u64,
            filename: String::new(),
            codec: codec.into(),
        }
    }

    #[test]
    fn sanitize_component_makes_names_safe() {
        assert_eq!(sanitize_component("AC/DC", "x"), "AC_DC");
        assert_eq!(sanitize_component("What?: <Live>", "x"), "What__ _Live_");
        assert_eq!(sanitize_component("Album...  ", "x"), "Album");
        assert_eq!(sanitize_component("   ", "Unknown Artist"), "Unknown Artist");
        assert_eq!(sanitize_component("con", "x"), "_con");
        assert_eq!(sanitize_component("COM1.mp3", "x"), "_COM1.mp3");
        assert_eq!(sanitize_component("Compilation", "x"), "Compilation");
        assert_eq!(sanitize_component("Björk", "x"), "Björk");
        assert_eq!(sanitize_component(&"a".repeat(120), "x").chars().count(), 80);
    }

    #[test]
    fn track_relative_path_uses_artist_album_number_title() {
        let t = track(7, "Hysteria", "Muse", "Absolution", 8, "MP3");
        assert_eq!(track_relative_path(&t), "Muse/Absolution/08 - Hysteria.mp3");
        let untitled = track(9, "", "", "", 0, "WMA");
        assert_eq!(track_relative_path(&untitled), "Unknown Artist/Unknown Album/Track 9.wma");
    }

    #[test]
    fn unique_relative_path_numbers_clashes() {
        let none = |_: &str| false;
        let mut taken = HashSet::new();
        assert_eq!(unique_relative_path("A/B/01 - X.mp3", &taken, none), "A/B/01 - X.mp3");
        taken.insert("a/b/01 - x.mp3".to_string());
        assert_eq!(unique_relative_path("A/B/01 - X.mp3", &taken, none), "A/B/01 - X (2).mp3");
        taken.insert("a/b/01 - x (2).mp3".to_string());
        assert_eq!(unique_relative_path("A/B/01 - X.mp3", &taken, none), "A/B/01 - X (3).mp3");
        // A dot in a folder name isn't an extension
        taken.insert("a.b/c".to_string());
        assert_eq!(unique_relative_path("a.b/c", &taken, none), "a.b/c (2)");
        // A file the app didn't copy is never overwritten
        let on_disk = |c: &str| c == "M/A/01 - Y.mp3";
        assert_eq!(unique_relative_path("M/A/01 - Y.mp3", &HashSet::new(), on_disk), "M/A/01 - Y (2).mp3");
    }

    #[test]
    fn codec_extension_maps_device_codecs() {
        assert_eq!(codec_extension("MP3"), "mp3");
        assert_eq!(codec_extension("wma"), "wma");
        assert_eq!(codec_extension(""), "bin");
    }

    #[test]
    fn mp3_tags_are_written_from_device_details() {
        let dir = std::env::temp_dir().join(format!("dj-backup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("song.mp3");
        // Not real audio; the tag writer only needs a file to prepend to
        std::fs::write(&path, [0xFFu8, 0xFB, 0x90, 0x00]).unwrap();
        let t = track(3, "Hysteria", "Muse", "Absolution", 8, "MP3");
        write_mp3_tags(&path, &t).unwrap();

        use id3::TagLike;
        let tag = id3::Tag::read_from_path(&path).unwrap();
        assert_eq!(tag.title(), Some("Hysteria"));
        assert_eq!(tag.artist(), Some("Muse"));
        assert_eq!(tag.album(), Some("Absolution"));
        assert_eq!(tag.track(), Some(8));
        assert_eq!(tag.year(), Some(2004));

        // An unreadable tag is left as it is
        let bad = dir.join("bad.mp3");
        let mut bytes = b"ID3\x03\x00\x00\x00\x00\x00\x7f".to_vec();
        bytes.extend([0u8; 20]);
        std::fs::write(&bad, &bytes).unwrap();
        if write_mp3_tags(&bad, &t).is_err() {
            assert_eq!(std::fs::read(&bad).unwrap(), bytes);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn playlists_point_at_copied_songs_only() {
        let dir = std::env::temp_dir().join(format!("dj-backup-pl-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = track(1, "One", "Muse", "Absolution", 1, "MP3");
        let b = track(2, "Two", "Muse", "Absolution", 2, "MP3");
        let mut manifest = Manifest { version: 1, tracks: BTreeMap::new() };
        manifest.tracks.insert(manifest_key(&a), "Muse/Absolution/01 - One.mp3".into());
        let playlists = vec![
            Playlist { id: 1, name: "Road/Trip".into(), track_ids: vec![1, 2] },
            Playlist { id: 2, name: "Nothing copied".into(), track_ids: vec![2] },
        ];
        assert_eq!(write_playlists(&dir, &playlists, &[a, b], &manifest), 1);
        let text = std::fs::read_to_string(dir.join("Playlists").join("Road_Trip.m3u8")).unwrap();
        let sep = std::path::MAIN_SEPARATOR;
        assert!(text.starts_with("#EXTM3U\n#PLAYLIST:Road/Trip\n#EXTINF:200,Muse - One\n"));
        assert!(text.contains(&format!("..{sep}Muse{sep}Absolution{sep}01 - One.mp3")));
        assert!(!text.contains("Two"));
        // Adding the backup's folder to a player reads it back under its own name
        let read = crate::protocol::upload::read_playlist(&dir.join("Playlists").join("Road_Trip.m3u8")).unwrap();
        assert_eq!(read.name, "Road/Trip");
        assert_eq!(read.entries, vec![Some(dir.join("Muse").join("Absolution").join("01 - One.mp3"))]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
