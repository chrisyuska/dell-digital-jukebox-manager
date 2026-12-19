//! Add songs from the computer to the Dell DJ: find the songs in the files and folders picked,
//! then send them one at a time on a background thread, with progress for the page to show.

use crate::models::Track;
use crate::protocol::audio_file::{self, Codec, Tags};
use crate::protocol::convert;
use crate::protocol::dell_dj::{log_debug, DjManager};
use crate::protocol::njb;
use crate::protocol::simulator::SIMULATOR;
use once_cell::sync::Lazy;
use serde::Serialize;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A song file found in what was picked, with the details the page shows before sending
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FoundSong {
    pub path: String,
    pub size: u64,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// For a song that will be converted to MP3, its format, e.g. "FLAC"
    pub convert_from: Option<String>,
    /// Length in seconds, for estimating a converted song's size (0 if unknown)
    pub length_sec: f64,
}

/// A playlist file (.m3u or .m3u8) found in what was picked
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FoundPlaylist {
    pub path: String,
    pub name: String,
    /// Its songs that can be added, in order, as paths in `ScanResult::songs`
    pub songs: Vec<String>,
    /// Entries left out: missing files, songs the player can't play, web addresses
    pub missing: usize,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct ScanResult {
    pub songs: Vec<FoundSong>,
    pub playlists: Vec<FoundPlaylist>,
    /// Audio files that can't be played or converted (Opus, APE…), and their kinds, e.g. ["OPUS"]
    pub other_audio: usize,
    pub other_kinds: Vec<String>,
    /// Files bigger than the player takes (4 GB)
    pub too_big: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct UploadFailure {
    pub title: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct UploadStatus {
    pub running: bool,
    pub total: usize,
    /// Songs handled so far: sent + failed
    pub done: usize,
    /// Whether the current song is being converted to MP3 (rather than sent)
    pub converting: bool,
    pub sent: usize,
    pub failed: Vec<UploadFailure>,
    /// "Artist – Title" of the song being sent
    pub current: Option<String>,
    pub current_percent: u8,
    /// Size of the song being sent
    pub current_bytes: u64,
    pub bytes_total: u64,
    pub bytes_done: u64,
    /// Bytes actually sent and the seconds that took, for estimating time left
    pub bytes_sent: u64,
    pub send_secs: f64,
    pub cancel_requested: bool,
    pub cancelled: bool,
    /// Why sending stopped early (e.g. the player was unplugged)
    pub stopped_reason: Option<String>,
    /// Whether the songs went to the simulator rather than a player
    pub simulated: bool,
    /// Once finished: the songs that failed or weren't reached, to try again
    pub retry_paths: Vec<String>,
}

static STATUS: Lazy<Mutex<UploadStatus>> = Lazy::new(|| Mutex::new(UploadStatus::default()));
/// The songs added by the last run, for the page to add to its list (not sent with every poll)
static ADDED: Lazy<Mutex<Vec<Track>>> = Lazy::new(|| Mutex::new(Vec::new()));
static CANCEL: AtomicBool = AtomicBool::new(false);

pub fn status() -> UploadStatus {
    STATUS.lock().unwrap().clone()
}

pub fn is_running() -> bool {
    STATUS.lock().unwrap().running
}

pub fn added_tracks() -> Vec<Track> {
    ADDED.lock().unwrap().clone()
}

pub fn cancel() {
    CANCEL.store(true, Ordering::SeqCst);
    STATUS.lock().unwrap().cancel_requested = true;
}

// ---------- Finding songs ----------

/// The songs in `paths` (files, and folders searched with their subfolders), in order: files as
/// given, each folder's contents sorted by name
///
/// Playlist files are read too, and the songs they list are added even if they're outside what
/// was picked, so each playlist can be made whole on the player.
pub fn scan(paths: &[String]) -> ScanResult {
    let mut found = Vec::new();
    for path in paths {
        collect_files(Path::new(path), &mut found);
    }
    let (playlist_files, mut files): (Vec<PathBuf>, Vec<PathBuf>) = found.into_iter().partition(|f| is_playlist_file(f));

    let mut playlists = Vec::new();
    let mut seen_playlists = std::collections::HashSet::new();
    for file in playlist_files {
        if !seen_playlists.insert(path_key(&file)) {
            continue;
        }
        match read_playlist(&file) {
            Ok(playlist) => {
                files.extend(playlist.entries.iter().flatten().filter(|e| e.is_file()).cloned());
                playlists.push((file, playlist));
            }
            Err(e) => log_debug(format!("add songs: couldn't read the playlist {}: {}", file.display(), e)),
        }
    }

    let mut result = ScanResult::default();
    let mut seen = std::collections::HashSet::new();
    for file in files {
        if !seen.insert(path_key(&file)) {
            continue;
        }
        let other_kind = |file: &Path| file.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_uppercase();
        if convert::is_convertible(&file) {
            let Ok(meta) = std::fs::metadata(&file) else { continue };
            match convert::probe(&file) {
                Ok(info) if meta.len() > 0 => {
                    let details = SongDetails::from_tags(&file, info.tags, Codec::Mp3);
                    result.songs.push(FoundSong {
                        path: file.display().to_string(),
                        size: meta.len(),
                        title: details.title,
                        artist: details.artist,
                        album: details.album,
                        convert_from: Some(other_kind(&file)),
                        length_sec: info.length_secs.unwrap_or(0.0),
                    });
                }
                // Not audio after all, or nothing in it: listed with the files left out
                _ => {
                    log_debug(format!("add songs: can't convert {}", file.display()));
                    result.other_audio += 1;
                    let kind = other_kind(&file);
                    if !result.other_kinds.contains(&kind) {
                        result.other_kinds.push(kind);
                    }
                }
            }
            continue;
        }
        let Some(codec) = Codec::from_path(&file) else {
            if audio_file::is_other_audio(&file) {
                result.other_audio += 1;
                let kind = file.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_uppercase();
                if !result.other_kinds.contains(&kind) {
                    result.other_kinds.push(kind);
                }
            }
            continue;
        };
        let Ok(meta) = std::fs::metadata(&file) else { continue };
        if meta.len() == 0 {
            continue;
        }
        if meta.len() > u32::MAX as u64 {
            result.too_big += 1;
            continue;
        }
        let details = SongDetails::read(&file, codec);
        result.songs.push(FoundSong {
            path: file.display().to_string(),
            size: meta.len(),
            title: details.title,
            artist: details.artist,
            album: details.album,
            convert_from: None,
            length_sec: 0.0,
        });
    }

    // Each playlist's entries that turned out to be songs to add, by the path the song is listed under
    let song_paths: std::collections::HashMap<String, &str> =
        result.songs.iter().map(|s| (path_key(Path::new(&s.path)), s.path.as_str())).collect();
    for (file, playlist) in playlists {
        let mut songs: Vec<String> = Vec::new();
        let mut missing = 0;
        for entry in &playlist.entries {
            match entry.as_ref().and_then(|e| song_paths.get(&path_key(e))) {
                // A song listed twice is added to the player's playlist once
                Some(path) => {
                    if !songs.iter().any(|s| s == path) {
                        songs.push(path.to_string());
                    }
                }
                None => missing += 1,
            }
        }
        result.playlists.push(FoundPlaylist { path: file.display().to_string(), name: playlist.name, songs, missing });
    }
    result
}

/// Hidden files are skipped: on drives used with a Mac, every song has a "._Song.mp3" beside it
/// that holds only Finder data
fn is_hidden(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'))
}

fn collect_files(path: &Path, out: &mut Vec<PathBuf>) {
    if is_hidden(path) {
        return;
    }
    // Links to folders aren't followed, so a link back up the tree can't loop forever
    let Ok(meta) = std::fs::symlink_metadata(path) else { return };
    if meta.is_file() || (meta.file_type().is_symlink() && path.is_file()) {
        out.push(path.to_path_buf());
    } else if meta.is_dir() {
        let Ok(entries) = std::fs::read_dir(path) else {
            log_debug(format!("add songs: couldn't read the folder {}", path.display()));
            return;
        };
        let mut children: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        children.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        for child in children {
            collect_files(&child, out);
        }
    }
}

// ---------- Playlist files ----------

fn is_playlist_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"))
}

/// A playlist file as read: its name, and each entry's file (None for one that can't be a file
/// on this computer, such as a web address)
#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistFile {
    pub name: String,
    pub entries: Vec<Option<PathBuf>>,
}

/// Playlist files are small; anything far bigger isn't one
const PLAYLIST_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Read an M3U or M3U8 playlist. Its name is the `#PLAYLIST:` line if it has one (backups
/// write one, as file names can't hold every character), or else the file's name.
pub fn read_playlist(path: &Path) -> Result<PlaylistFile, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > PLAYLIST_MAX_BYTES {
        return Err("it's too big to be a playlist".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let text = decode_playlist_text(&bytes);
    let base = path.parent().unwrap_or(Path::new(""));
    let mut name = None;
    let mut entries = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(directive) = line.strip_prefix("#PLAYLIST:") {
            name = Some(directive.trim().to_string()).filter(|n| !n.is_empty());
        } else if !line.is_empty() && !line.starts_with('#') {
            entries.push(playlist_entry_path(base, line));
        }
    }
    let name = name.unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().trim().to_string()).unwrap_or_default());
    Ok(PlaylistFile { name, entries })
}

/// M3U8 files are UTF-8; older M3U files are often in the Windows code page, read here as
/// Latin-1, which matches it for nearly every letter
fn decode_playlist_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// The file a playlist line points to: a path relative to the playlist, an absolute path, or a
/// file:// URL
fn playlist_entry_path(base: &Path, line: &str) -> Option<PathBuf> {
    let text = if line.len() > 7 && line[..7].eq_ignore_ascii_case("file://") {
        file_url_path(&line[7..])
    } else if line.contains("://") {
        return None;
    } else {
        line.to_string()
    };
    // Playlists made on Windows use backslashes
    let text = if cfg!(windows) { text } else { text.replace('\\', "/") };
    let path = Path::new(&text);
    Some(normalize(&if path.is_absolute() { path.to_path_buf() } else { base.join(path) }))
}

/// The path in a file URL, after "file://": "localhost/..." or "/C:/..." or "/home/..."
fn file_url_path(rest: &str) -> String {
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let path = String::from_utf8_lossy(&out).into_owned();
    // "/C:/Music" is "C:/Music" on Windows
    let drive = path.as_bytes();
    if cfg!(windows) && drive.len() >= 3 && drive[0] == b'/' && drive[1].is_ascii_alphabetic() && drive[2] == b':' {
        return path[1..].to_string();
    }
    path
}

/// A path with its "." and ".." parts worked out, without looking at the disk
fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(".."),
            },
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// What two paths to the same file have in common: Windows paths ignore case
fn path_key(path: &Path) -> String {
    let text = normalize(path).display().to_string();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

/// What the player will be told about a song: its tags, with the file name standing in for a
/// missing title
#[derive(Debug, Clone, PartialEq)]
pub struct SongDetails {
    pub codec: Codec,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: u16,
    pub track_nr: u16,
}

impl SongDetails {
    pub fn read(path: &Path, codec: Codec) -> SongDetails {
        Self::from_tags(path, audio_file::read_tags(path, codec), codec)
    }

    /// Details from tags already read, with the file's name standing in for a missing title
    pub fn from_tags(path: &Path, tags: Tags, codec: Codec) -> SongDetails {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let (name_track, name_title) = split_track_number(&stem);
        SongDetails {
            codec,
            title: tags.title.unwrap_or(name_title),
            artist: tags.artist.unwrap_or_else(|| "Unknown Artist".to_string()),
            album: tags.album.unwrap_or_else(|| "Unknown Album".to_string()),
            genre: tags.genre.unwrap_or_else(|| "Unknown Genre".to_string()),
            year: tags.year,
            track_nr: if tags.track_nr > 0 { tags.track_nr } else { name_track },
        }
    }
}

/// "03 - Title" or "03. Title" -> (3, "Title"); anything else is all title
pub fn split_track_number(stem: &str) -> (u16, String) {
    let digits: String = stem.chars().take_while(|c| c.is_ascii_digit()).collect();
    if (1..=3).contains(&digits.len()) {
        let rest = stem[digits.len()..].trim_start();
        let title = rest.trim_start_matches(['-', '.', '_', ')']).trim();
        if title.len() < rest.len() && !title.is_empty() {
            return (digits.parse().unwrap_or(0), title.to_string());
        }
    }
    (0, stem.trim().to_string())
}

// ---------- Sending ----------

/// How many bytes a song will take on the player: a converted song's estimated MP3 size
fn upload_size(path: &Path, kbps: u16) -> u64 {
    let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if !convert::is_convertible(path) {
        return file_size;
    }
    match convert::probe(path).ok().and_then(|i| i.length_secs) {
        Some(secs) => convert::estimated_mp3_size(secs, kbps),
        // Unknown length: the original's size is a safe overestimate for lossless files
        None => file_size,
    }
}

/// Start sending the song files at `paths` on a background thread, converting songs the player
/// can't play to MP3 at `kbps`
pub fn start(paths: Vec<String>, kbps: u16) -> Result<(), String> {
    if paths.is_empty() {
        return Err("There are no songs to add.".to_string());
    }
    if crate::protocol::backup::status().running {
        return Err("Wait for the copy to the computer to finish first.".to_string());
    }
    let hardware = DjManager::uses_hardware()?;
    if hardware && DjManager::is_device_wedged() {
        return Err(njb::STUCK.to_string());
    }
    let sizes: Vec<u64> = paths.iter().map(|p| upload_size(Path::new(p), kbps)).collect();
    let bytes_total: u64 = sizes.iter().sum();
    let status = DjManager::get_status(false);
    // Free space is only known once the player has reported it
    if status.total_space_mb > 0 && bytes_total / (1024 * 1024) >= status.free_space_mb {
        return Err(format!(
            "These songs need {} MB, but the player only has {} MB free. Add fewer songs, or delete some from the player first.",
            bytes_total.div_ceil(1024 * 1024),
            status.free_space_mb
        ));
    }

    {
        let mut status = STATUS.lock().unwrap();
        if status.running {
            return Err("Songs are already being added.".to_string());
        }
        *status = UploadStatus {
            running: true,
            total: paths.len(),
            bytes_total,
            simulated: !hardware,
            ..Default::default()
        };
    }
    ADDED.lock().unwrap().clear();
    CANCEL.store(false, Ordering::SeqCst);

    std::thread::spawn(move || {
        run(paths, sizes, hardware, kbps);
        if hardware {
            DjManager::storage_changed();
        }
        let mut status = STATUS.lock().unwrap();
        status.running = false;
        status.current = None;
    });
    Ok(())
}

fn run(paths: Vec<String>, sizes: Vec<u64>, hardware: bool, kbps: u16) {
    log_debug(format!("add songs: sending {} songs to the {}", paths.len(), if hardware { "player" } else { "simulator" }));
    let staging = std::env::temp_dir().join("dell-dj-manager").join("upload");

    let mut retry: Vec<String> = Vec::new();
    for (i, (path_text, size)) in paths.iter().zip(sizes).enumerate() {
        if CANCEL.load(Ordering::SeqCst) {
            STATUS.lock().unwrap().cancelled = true;
            retry.extend_from_slice(&paths[i..]);
            break;
        }
        let path = Path::new(path_text);
        let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let started = Instant::now();
        let result = if convert::is_convertible(path) {
            convert_and_send(path, size, kbps, hardware, &staging)
        } else {
            Codec::from_path(path)
                .ok_or_else(|| "the player only plays MP3, WMA and WAV files".to_string())
                .and_then(|codec| {
                    let details = SongDetails::read(path, codec);
                    show_current(&details, size, false);
                    if hardware {
                        send_to_player(path, &details, &staging)
                    } else {
                        add_to_simulator(path, &details)
                    }
                })
        };

        match result {
            Ok(track) => {
                log_debug(format!("add songs: added '{}' as track {}", file_name, track.id));
                ADDED.lock().unwrap().push(track);
                let mut status = STATUS.lock().unwrap();
                status.sent += 1;
                status.bytes_sent += size;
                status.send_secs += started.elapsed().as_secs_f64();
            }
            Err(error) => {
                log_debug(format!("add songs: failed '{}': {}", path.display(), error));
                retry.push(path_text.clone());
                let mut status = STATUS.lock().unwrap();
                let title = status.current.clone().unwrap_or(file_name);
                status.failed.push(UploadFailure { title, error });
                // Every remaining song would fail the same way: stop instead
                if hardware && DjManager::is_device_wedged() {
                    status.stopped_reason = Some(
                        "The Dell DJ stopped responding. Unplug it, plug it back in, and add the rest again.".to_string(),
                    );
                } else if hardware && !DjManager::is_hardware_connected() {
                    status.stopped_reason =
                        Some("The Dell DJ was disconnected. Plug it back in and add the rest again.".to_string());
                }
                if status.stopped_reason.is_some() {
                    status.done += 1;
                    status.bytes_done += size;
                    retry.extend_from_slice(&paths[i + 1..]);
                    break;
                }
            }
        }
        let mut status = STATUS.lock().unwrap();
        status.done += 1;
        status.bytes_done += size;
    }
    let _ = std::fs::remove_dir_all(&staging);

    let mut status = STATUS.lock().unwrap();
    status.retry_paths = retry;
    log_debug(format!(
        "add songs: finished: {} added, {} failed{}",
        status.sent,
        status.failed.len(),
        if status.cancelled { " (stopped)" } else { "" }
    ));
}

/// Show the song being handled, from the start
fn show_current(details: &SongDetails, size: u64, converting: bool) {
    let mut status = STATUS.lock().unwrap();
    status.current = Some(format!("{} – {}", details.artist, details.title));
    status.current_percent = 0;
    status.current_bytes = size;
    status.converting = converting;
}

/// Convert a song to MP3 in the staging folder, then send that
fn convert_and_send(path: &Path, size: u64, kbps: u16, hardware: bool, staging: &Path) -> Result<Track, String> {
    let not_converted = |e: String| format!("couldn't convert it to MP3: {}", e);
    let info = convert::probe(path).map_err(not_converted)?;
    let details = SongDetails::from_tags(path, info.tags, Codec::Mp3);
    show_current(&details, size, true);
    let folder = staging.join("converted");
    std::fs::create_dir_all(&folder).map_err(|e| format!("couldn't create a temporary folder: {}", e))?;
    // Named after the original, as the player keeps each song's file name
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "song".to_string());
    let mp3 = folder.join(format!("{}.mp3", stem));
    let result = convert::to_mp3(path, &mp3, kbps, |pct| STATUS.lock().unwrap().current_percent = pct)
        .map_err(not_converted)
        .and_then(|()| {
        show_current(&details, size, false);
        if hardware {
            send_to_player(&mp3, &details, staging)
        } else {
            add_to_simulator(&mp3, &details)
        }
    });
    let _ = std::fs::remove_file(&mp3);
    result
}

/// The track the player will list for a song, once it has its ID
fn new_track(id: u32, path: &Path, details: &SongDetails, length_sec: u32, size: u64) -> Track {
    Track {
        id,
        title: details.title.clone(),
        artist: details.artist.clone(),
        album: details.album.clone(),
        genre: details.genre.clone(),
        year: details.year,
        track_nr: details.track_nr,
        length_sec,
        bitrate_kbps: DjManager::bitrate_kbps(size, length_sec),
        filesize_bytes: size,
        filename: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        codec: details.codec.device_name().to_string(),
    }
}

fn send_to_player(path: &Path, details: &SongDetails, staging: &Path) -> Result<Track, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("couldn't read it: {}", e))?.len();
    let filesize = u32::try_from(size).map_err(|_| "it's too big for the player (4 GB at most)".to_string())?;
    // libnjb refuses a length of 0, which a clip under half a second would round to
    let length_sec = audio_file::read_length(path, details.codec)?.max(1);
    let (device_path, staged) = libnjb_path(path, staging)?;

    let track = new_track(0, path, details, length_sec, size);
    let tags = track.clone();
    // Allow 30s plus ~150 KB/s of transfer
    let timeout = Duration::from_secs(30 + size / 150_000);
    let result = njb::run("send track", timeout, move |device| {
        let mut last_pct = 255u8;
        device.send_track(
            &device_path,
            &njb::NewTrack {
                codec: &tags.codec,
                title: &tags.title,
                artist: &tags.artist,
                album: &tags.album,
                genre: &tags.genre,
                year: tags.year,
                track_nr: tags.track_nr,
                length_sec: tags.length_sec.min(u16::MAX as u32) as u16,
                filesize,
                filename: &tags.filename,
            },
            |sent, total| {
                if let Some(pct) = sent.saturating_mul(100).checked_div(total) {
                    let pct = pct.min(100) as u8;
                    if pct != last_pct {
                        last_pct = pct;
                        STATUS.lock().unwrap().current_percent = pct;
                    }
                }
            },
        )
    });
    if let Some(staged) = staged {
        let _ = std::fs::remove_file(staged);
    }
    let id = result?;
    let track = Track { id, ..track };
    DjManager::add_sent_track(track.clone());
    Ok(track)
}

fn add_to_simulator(path: &Path, details: &SongDetails) -> Result<Track, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("couldn't read it: {}", e))?.len();
    let length_sec = audio_file::read_length(path, details.codec)?;
    // A moment per song, so the progress shows as it would with a player
    if !cfg!(test) {
        std::thread::sleep(Duration::from_millis(300));
    }
    let mut sim = SIMULATOR.lock().unwrap();
    let track = new_track(sim.next_track_id(), path, details, length_sec, size);
    sim.add_track(track.clone());
    Ok(track)
}

/// The path to give libnjb, which opens the file itself with the C runtime's `open()`, plus a
/// temporary copy to delete afterwards, if one was needed.
///
/// On Windows `open()` reads the path in the system's ANSI code page, so only plain ASCII paths
/// are safe. Others go by their short (8.3) name if the drive has those, or else as a copy in the
/// temp folder.
#[cfg(windows)]
fn libnjb_path(path: &Path, staging: &Path) -> Result<(CString, Option<PathBuf>), String> {
    let ascii = |p: &str| p.is_ascii().then(|| CString::new(p).ok()).flatten();
    if let Some(p) = path.to_str().and_then(ascii) {
        return Ok((p, None));
    }
    if let Some(p) = short_path(path).as_deref().and_then(ascii) {
        return Ok((p, None));
    }
    std::fs::create_dir_all(staging).map_err(|e| format!("couldn't create a temporary folder: {}", e))?;
    let ext = path.extension().and_then(|e| e.to_str()).filter(|e| e.is_ascii()).unwrap_or("mp3");
    let copy = staging.join(format!("song.{}", ext));
    std::fs::copy(path, &copy).map_err(|e| format!("couldn't make a temporary copy: {}", e))?;
    let copy_path = copy.to_str().and_then(ascii).or_else(|| short_path(&copy).as_deref().and_then(ascii));
    match copy_path {
        Some(p) => Ok((p, Some(copy))),
        None => {
            let _ = std::fs::remove_file(&copy);
            Err("its folder name has characters the player's USB library can't open. Move it to a folder with a plain name and try again.".to_string())
        }
    }
}

/// The short (8.3) form of a path, which uses only ASCII when the drive has short names
#[cfg(windows)]
fn short_path(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn GetShortPathNameW(long_path: *const u16, short_path: *mut u16, len: u32) -> u32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    String::from_utf16(&buf[..n]).ok()
}

/// Elsewhere libnjb takes the path's bytes as they are
#[cfg(not(windows))]
fn libnjb_path(path: &Path, _staging: &Path) -> Result<(CString, Option<PathBuf>), String> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(path.as_os_str().as_bytes())
        .map(|p| (p, None))
        .map_err(|_| "its path can't be passed to the player's USB library".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::simulator::sim_lock;

    #[test]
    fn splits_track_numbers_off_file_names() {
        assert_eq!(split_track_number("03 - Song"), (3, "Song".to_string()));
        assert_eq!(split_track_number("12. Song Name"), (12, "Song Name".to_string()));
        assert_eq!(split_track_number("7_Song"), (7, "Song".to_string()));
        assert_eq!(split_track_number("1999"), (0, "1999".to_string()));
        assert_eq!(split_track_number("99 Luftballons"), (0, "99 Luftballons".to_string()));
        assert_eq!(split_track_number("Song"), (0, "Song".to_string()));
    }

    /// A folder of test files, removed when dropped
    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir = std::env::temp_dir().join(format!("dj-upload-test-{}-{}", name, std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// One second of MPEG-1 Layer III frames (128 kbps, 44.1 kHz)
    fn mp3_bytes() -> Vec<u8> {
        let mut out = Vec::new();
        for _ in 0..39 {
            out.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
            out.resize(out.len() + 413, 0);
        }
        out
    }

    #[test]
    fn scans_folders_for_songs() {
        let dir = TempDir::new("scan");
        let album = dir.0.join("Band").join("Album");
        std::fs::create_dir_all(&album).unwrap();
        std::fs::write(album.join("02 - Second.mp3"), mp3_bytes()).unwrap();
        std::fs::write(album.join("01 - First.MP3"), mp3_bytes()).unwrap();
        std::fs::write(album.join("._01 - First.MP3"), b"finder data").unwrap();
        std::fs::write(album.join("03 - Third.flac"), b"fLaC").unwrap();
        std::fs::write(album.join("cover.jpg"), b"jpeg").unwrap();
        std::fs::write(album.join("empty.mp3"), b"").unwrap();
        let loose = dir.0.join("loose.wma");
        std::fs::write(&loose, b"not really wma").unwrap();

        let paths = vec![dir.0.display().to_string(), loose.display().to_string()];
        let result = scan(&paths);
        let titles: Vec<&str> = result.songs.iter().map(|s| s.title.as_str()).collect();
        // The loose file is listed once, though it's also inside the folder
        assert_eq!(titles, vec!["First", "Second", "loose"]);
        assert_eq!(result.songs[0].artist, "Unknown Artist");
        assert_eq!(result.other_audio, 1);
        assert_eq!(result.other_kinds, vec!["FLAC"]);
    }

    #[test]
    fn scans_playlists_with_their_songs() {
        let dir = TempDir::new("playlists");
        let album = dir.0.join("Music").join("Band").join("Album");
        std::fs::create_dir_all(&album).unwrap();
        std::fs::write(album.join("01 - First.mp3"), mp3_bytes()).unwrap();
        std::fs::write(album.join("02 - Second.mp3"), mp3_bytes()).unwrap();
        std::fs::write(album.join("03 - Third.flac"), b"fLaC").unwrap();
        // A song outside the folder picked, which only the playlist lists
        let elsewhere = dir.0.join("Elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("Outside.mp3"), mp3_bytes()).unwrap();

        let lists = dir.0.join("Music").join("Playlists");
        std::fs::create_dir_all(&lists).unwrap();
        let outside = elsewhere.join("Outside.mp3");
        let text = format!(
            "\u{FEFF}#EXTM3U\n#PLAYLIST:Road/Trip\n#EXTINF:1,Band - Second\n../Band/Album/02 - Second.mp3\r\n\
             ..\\Band\\Album\\01 - First.mp3\n./../Band/Album/02 - Second.mp3\n../Band/Album/03 - Third.flac\n\
             ../Band/Album/Gone.mp3\nhttp://radio.example/stream\n{}\n",
            outside.display()
        );
        std::fs::write(lists.join("Road_Trip.m3u8"), text).unwrap();
        // An older playlist in the Windows code page, named by its file: "Café" in Latin-1
        std::fs::write(lists.join("Caf\u{e9}.M3U"), b"# Caf\xe9\n../Band/Album/01 - First.mp3\n").unwrap();

        let result = scan(&[dir.0.join("Music").display().to_string()]);
        let titles: Vec<&str> = result.songs.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, vec!["First", "Second", "Outside"]);
        assert_eq!(result.other_audio, 1);

        let path_of = |title: &str| result.songs.iter().find(|s| s.title == title).unwrap().path.clone();
        assert_eq!(result.playlists.len(), 2);
        let cafe = &result.playlists[0];
        assert_eq!((cafe.name.as_str(), cafe.songs.clone(), cafe.missing), ("Café", vec![path_of("First")], 0));
        let road = &result.playlists[1];
        assert_eq!(road.name, "Road/Trip");
        // Second is listed twice but kept once; the FLAC, the missing file and the web address are left out
        assert_eq!(road.songs, vec![path_of("Second"), path_of("First"), path_of("Outside")]);
        assert_eq!(road.missing, 3);
    }

    #[test]
    fn reads_file_urls_in_playlists() {
        let base = Path::new("/music/lists");
        if cfg!(windows) {
            assert_eq!(playlist_entry_path(base, "file:///C:/My%20Music/a.mp3"), Some(PathBuf::from("C:/My Music/a.mp3")));
        } else {
            assert_eq!(playlist_entry_path(base, "file:///home/me/My%20Music/a.mp3"), Some(PathBuf::from("/home/me/My Music/a.mp3")));
            assert_eq!(playlist_entry_path(base, "file://localhost/x/b%C3%A9.mp3"), Some(PathBuf::from("/x/bé.mp3")));
            assert_eq!(playlist_entry_path(base, "../a/./b.mp3"), Some(PathBuf::from("/music/a/b.mp3")));
        }
        assert_eq!(playlist_entry_path(base, "https://example.com/a.mp3"), None);
        assert_eq!(file_url_path("/a%2"), "/a%2");
    }

    /// A second of a 16-bit stereo 44.1 kHz tone as an AIFF file
    fn aiff_bytes() -> Vec<u8> {
        let frames = 44_100u32;
        let mut ssnd = vec![0u8; 8];
        for i in 0..frames {
            let v = ((i as f32 * 440.0 * std::f32::consts::TAU / 44_100.0).sin() * 8000.0) as i16;
            ssnd.extend_from_slice(&v.to_be_bytes());
            ssnd.extend_from_slice(&v.to_be_bytes());
        }
        let mut comm = 2i16.to_be_bytes().to_vec();
        comm.extend_from_slice(&frames.to_be_bytes());
        comm.extend_from_slice(&16i16.to_be_bytes());
        // 44100 as an 80-bit extended float
        comm.extend_from_slice(&[0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]);
        let mut body = b"AIFF".to_vec();
        for (id, data) in [(b"COMM", comm), (b"SSND", ssnd)] {
            body.extend_from_slice(id);
            body.extend_from_slice(&(data.len() as u32).to_be_bytes());
            body.extend(data);
        }
        let mut out = b"FORM".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn converts_songs_the_player_cant_play() {
        let _sim = sim_lock();
        let dir = TempDir::new("convert");
        let song = dir.0.join("05 - Tone.aiff");
        std::fs::write(&song, aiff_bytes()).unwrap();
        std::fs::write(dir.0.join("voice.opus"), b"OggS").unwrap();

        let result = scan(&[dir.0.display().to_string()]);
        assert_eq!(result.songs.len(), 1);
        let found = &result.songs[0];
        assert_eq!((found.title.as_str(), found.convert_from.as_deref()), ("Tone", Some("AIFF")));
        assert!((found.length_sec - 1.0).abs() < 0.01, "{}", found.length_sec);
        // Opus can't be converted: it's left out
        assert_eq!((result.other_audio, result.other_kinds.clone()), (1, vec!["OPUS".to_string()]));
        assert_eq!(upload_size(&song, 128), 16_000);

        *STATUS.lock().unwrap() = UploadStatus::default();
        ADDED.lock().unwrap().clear();
        run(vec![song.display().to_string()], vec![16_000], false, 128);
        let status = status();
        assert!(status.failed.is_empty(), "{:?}", status.failed);
        let added = added_tracks();
        assert_eq!(added.len(), 1);
        let track = &added[0];
        assert_eq!((track.codec.as_str(), track.filename.as_str(), track.track_nr), ("MP3", "05 - Tone.mp3", 5));
        assert_eq!(track.length_sec, 1);
        assert!((120..=140).contains(&track.bitrate_kbps), "{}", track.bitrate_kbps);
        SIMULATOR.lock().unwrap().delete_track(track.id).unwrap();
    }

    #[test]
    fn adds_songs_to_the_simulator() {
        let _sim = sim_lock();
        let dir = TempDir::new("send");
        let good = dir.0.join("04 - Test Song.mp3");
        std::fs::write(&good, mp3_bytes()).unwrap();
        let bad = dir.0.join("broken.mp3");
        std::fs::write(&bad, b"not audio").unwrap();

        let before = SIMULATOR.lock().unwrap().tracks.len();
        *STATUS.lock().unwrap() = UploadStatus::default();
        ADDED.lock().unwrap().clear();
        run(
            vec![good.display().to_string(), bad.display().to_string()],
            vec![39 * 417, 9],
            false,
            192,
        );
        let added = added_tracks();
        assert_eq!(added.len(), 1);
        let track = &added[0];
        assert_eq!((track.title.as_str(), track.track_nr, track.length_sec), ("Test Song", 4, 1));
        assert_eq!(track.codec, "MP3");
        let status = status();
        assert_eq!((status.sent, status.done, status.failed.len()), (1, 2, 1));
        assert!(status.failed[0].error.contains("doesn't look like an MP3"), "{}", status.failed[0].error);
        assert_eq!(status.retry_paths, vec![bad.display().to_string()]);

        let mut sim = SIMULATOR.lock().unwrap();
        assert_eq!(sim.tracks.len(), before + 1);
        sim.delete_track(track.id).unwrap();
    }
}
