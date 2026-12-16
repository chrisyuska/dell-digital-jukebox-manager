//! Add songs from the computer to the Dell DJ: find the songs in the files and folders picked,
//! then send them one at a time on a background thread, with progress for the page to show.

use crate::models::Track;
use crate::protocol::audio_file::{self, Codec};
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
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct ScanResult {
    pub songs: Vec<FoundSong>,
    /// Audio files the player can't play (FLAC, AAC…), and their kinds, e.g. ["FLAC"]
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
pub fn scan(paths: &[String]) -> ScanResult {
    let mut files = Vec::new();
    for path in paths {
        collect_files(Path::new(path), &mut files);
    }
    let mut result = ScanResult::default();
    let mut seen = std::collections::HashSet::new();
    for file in files {
        if !seen.insert(file.clone()) {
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
        });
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
        let tags = audio_file::read_tags(path, codec);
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

/// Start sending the song files at `paths` on a background thread
pub fn start(paths: Vec<String>) -> Result<(), String> {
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
    let sizes: Vec<u64> = paths.iter().map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).collect();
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
        run(paths, sizes, hardware);
        if hardware {
            DjManager::storage_changed();
        }
        let mut status = STATUS.lock().unwrap();
        status.running = false;
        status.current = None;
    });
    Ok(())
}

fn run(paths: Vec<String>, sizes: Vec<u64>, hardware: bool) {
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
        let result = Codec::from_path(path)
            .ok_or_else(|| "the player only plays MP3, WMA and WAV files".to_string())
            .and_then(|codec| {
                let details = SongDetails::read(path, codec);
                {
                    let mut status = STATUS.lock().unwrap();
                    status.current = Some(format!("{} – {}", details.artist, details.title));
                    status.current_percent = 0;
                    status.current_bytes = size;
                }
                if hardware {
                    send_to_player(path, &details, &staging)
                } else {
                    add_to_simulator(path, &details)
                }
            });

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
