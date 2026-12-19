//! libnjb, loaded at runtime, and the one USB session the app keeps open with the player.
//!
//! `NJB_Open` docks the player (its screen shows "Docked" and its buttons lock) and `NJB_Close`
//! undocks it. So the app opens one session the first time it talks to a connected player and
//! keeps it until the player is unplugged or the app exits, like Dell's own software did.
//!
//! libnjb isn't thread-safe and its session is plain C state, so the session lives on one worker
//! thread and every libnjb call runs there ([`run`]).
//!
//! The library is loaded when first needed rather than linked: `libnjb.dll` from the app's
//! `binaries` folder on Windows (built by `drivers/build-libnjb.ps1`), the distro's `libnjb.so.5`
//! elsewhere. A missing library is then a message in the app, not a failure to start.

use crate::protocol::dell_dj::log_debug;
use libloading::Library;
use once_cell::sync::Lazy;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

// ---- libnjb 2.2.7's public structs (src/libnjb.h); layouts checked in the tests ----

/// `NJB_MAX_DEVICES`: NJB_Discover may fill this many entries
const MAX_DEVICES: usize = 0xFF;
const UC_UTF8: c_int = 1;
const TYPE_STRING: u8 = 0x00;
const TYPE_UINT16: u8 = 0x02;
const TYPE_UINT32: u8 = 0x03;
/// `NJB_PL_END`: add a track at the end of a playlist
const PL_END: c_uint = 0;
/// `NJB_PL_CHTRACKS`: a playlist whose track list changed
/// libnjb's playlist states: renamed, or given a new track list
const PL_CHNAME: c_int = 2;
const PL_CHTRACKS: c_int = 3;

#[repr(C)]
pub struct NjbT {
    device: *mut c_void,
    dev: *mut c_void,
    usb_config: u8,
    usb_interface: u8,
    usb_bulk_in_ep: u8,
    usb_bulk_out_ep: u8,
    device_type: c_int,
    updated: c_int,
    xfersize: u32,
    protocol_state: *mut c_void,
    error_stack: *mut c_void,
}

#[repr(C)]
union FrameData {
    strval: *const c_char,
    u8_val: u8,
    u16_val: u16,
    u32_val: u32,
    u64_val: u64,
}

#[repr(C)]
pub struct SongidFrame {
    label: *const c_char,
    frame_type: u8,
    data: FrameData,
    next: *mut SongidFrame,
}

#[repr(C)]
pub struct Songid {
    trid: u32,
    nframes: u16,
    first: *mut SongidFrame,
    last: *mut SongidFrame,
    cur: *mut SongidFrame,
    next: *mut Songid,
}

#[repr(C)]
pub struct PlaylistTrack {
    trackid: u32,
    prev: *mut PlaylistTrack,
    next: *mut PlaylistTrack,
}

#[repr(C)]
pub struct NjbPlaylist {
    name: *mut c_char,
    state: c_int,
    ntracks: u32,
    plid: u32,
    first: *mut PlaylistTrack,
    last: *mut PlaylistTrack,
    cur: *mut PlaylistTrack,
    nextpl: *mut NjbPlaylist,
}

/// `NJB_Xfer_Callback`: return -1 to stop the transfer
type XferCallback = unsafe extern "C" fn(u64, u64, *const c_char, c_uint, *mut c_void) -> c_int;
type Njb = *mut NjbT;

extern "C" {
    // libnjb returns its owner string from malloc(); on Windows the DLL is built with /MD, so it
    // shares this process's C runtime heap
    fn free(ptr: *mut c_void);
}

/// The libnjb functions the app uses
struct Api {
    set_unicode: unsafe extern "C" fn(c_int),
    discover: unsafe extern "C" fn(*mut NjbT, c_int, *mut c_int) -> c_int,
    open: unsafe extern "C" fn(Njb) -> c_int,
    close: unsafe extern "C" fn(Njb),
    capture: unsafe extern "C" fn(Njb) -> c_int,
    release: unsafe extern "C" fn(Njb) -> c_int,
    error_pending: unsafe extern "C" fn(Njb) -> c_int,
    error_reset_geterror: unsafe extern "C" fn(Njb),
    error_geterror: unsafe extern "C" fn(Njb) -> *const c_char,
    get_device_name: unsafe extern "C" fn(Njb, c_int) -> *const c_char,
    get_firmware_revision: unsafe extern "C" fn(Njb, *mut u8, *mut u8, *mut u8) -> c_int,
    get_disk_usage: unsafe extern "C" fn(Njb, *mut u64, *mut u64) -> c_int,
    get_owner_string: unsafe extern "C" fn(Njb) -> *mut c_char,
    set_owner_string: unsafe extern "C" fn(Njb, *const c_char) -> c_int,
    get_battery_level: unsafe extern "C" fn(Njb) -> c_int,
    get_battery_charging: unsafe extern "C" fn(Njb) -> c_int,
    get_auxpower: unsafe extern "C" fn(Njb) -> c_int,
    get_extended_tags: unsafe extern "C" fn(Njb, c_int),
    reset_get_track_tag: unsafe extern "C" fn(Njb),
    get_track_tag: unsafe extern "C" fn(Njb) -> *mut Songid,
    songid_new: unsafe extern "C" fn() -> *mut Songid,
    songid_destroy: unsafe extern "C" fn(*mut Songid),
    songid_addframe: unsafe extern "C" fn(*mut Songid, *mut SongidFrame),
    frame_new_string: unsafe extern "C" fn(*const c_char, *const c_char) -> *mut SongidFrame,
    frame_new_uint16: unsafe extern "C" fn(*const c_char, u16) -> *mut SongidFrame,
    frame_new_uint32: unsafe extern "C" fn(*const c_char, u32) -> *mut SongidFrame,
    frame_new_codec: unsafe extern "C" fn(*const c_char) -> *mut SongidFrame,
    get_track_fd: unsafe extern "C" fn(Njb, u32, u32, c_int, Option<XferCallback>, *mut c_void) -> c_int,
    send_track: unsafe extern "C" fn(Njb, *const c_char, *mut Songid, Option<XferCallback>, *mut c_void, *mut u32) -> c_int,
    delete_track: unsafe extern "C" fn(Njb, u32) -> c_int,
    replace_track_tag: unsafe extern "C" fn(Njb, u32, *mut Songid) -> c_int,
    reset_get_playlist: unsafe extern "C" fn(Njb),
    get_playlist: unsafe extern "C" fn(Njb) -> *mut NjbPlaylist,
    delete_playlist: unsafe extern "C" fn(Njb, u32) -> c_int,
    update_playlist: unsafe extern "C" fn(Njb, *mut NjbPlaylist) -> c_int,
    playlist_new: unsafe extern "C" fn() -> *mut NjbPlaylist,
    playlist_destroy: unsafe extern "C" fn(*mut NjbPlaylist),
    playlist_addtrack: unsafe extern "C" fn(*mut NjbPlaylist, *mut PlaylistTrack, c_uint),
    playlist_set_name: unsafe extern "C" fn(*mut NjbPlaylist, *const c_char) -> c_int,
    playlist_track_new: unsafe extern "C" fn(u32) -> *mut PlaylistTrack,
    /// Keeps the functions above loaded
    _lib: Library,
}

impl Api {
    fn load() -> Result<Api, String> {
        let lib = open_library()?;
        macro_rules! sym {
            ($name:literal) => {
                // SAFETY: each type above matches the declaration in libnjb.h
                *unsafe { lib.get($name) }.map_err(|e| format!("libnjb is missing {}: {}", $name, e))?
            };
        }
        let api = Api {
            set_unicode: sym!("NJB_Set_Unicode"),
            discover: sym!("NJB_Discover"),
            open: sym!("NJB_Open"),
            close: sym!("NJB_Close"),
            capture: sym!("NJB_Capture"),
            release: sym!("NJB_Release"),
            error_pending: sym!("NJB_Error_Pending"),
            error_reset_geterror: sym!("NJB_Error_Reset_Geterror"),
            error_geterror: sym!("NJB_Error_Geterror"),
            get_device_name: sym!("NJB_Get_Device_Name"),
            get_firmware_revision: sym!("NJB_Get_Firmware_Revision"),
            get_disk_usage: sym!("NJB_Get_Disk_Usage"),
            get_owner_string: sym!("NJB_Get_Owner_String"),
            set_owner_string: sym!("NJB_Set_Owner_String"),
            get_battery_level: sym!("NJB_Get_Battery_Level"),
            get_battery_charging: sym!("NJB_Get_Battery_Charging"),
            get_auxpower: sym!("NJB_Get_Auxpower"),
            get_extended_tags: sym!("NJB_Get_Extended_Tags"),
            reset_get_track_tag: sym!("NJB_Reset_Get_Track_Tag"),
            get_track_tag: sym!("NJB_Get_Track_Tag"),
            songid_new: sym!("NJB_Songid_New"),
            songid_destroy: sym!("NJB_Songid_Destroy"),
            songid_addframe: sym!("NJB_Songid_Addframe"),
            frame_new_string: sym!("NJB_Songid_Frame_New_String"),
            frame_new_uint16: sym!("NJB_Songid_Frame_New_Uint16"),
            frame_new_uint32: sym!("NJB_Songid_Frame_New_Uint32"),
            frame_new_codec: sym!("NJB_Songid_Frame_New_Codec"),
            get_track_fd: sym!("NJB_Get_Track_fd"),
            send_track: sym!("NJB_Send_Track"),
            delete_track: sym!("NJB_Delete_Track"),
            replace_track_tag: sym!("NJB_Replace_Track_Tag"),
            reset_get_playlist: sym!("NJB_Reset_Get_Playlist"),
            get_playlist: sym!("NJB_Get_Playlist"),
            delete_playlist: sym!("NJB_Delete_Playlist"),
            update_playlist: sym!("NJB_Update_Playlist"),
            playlist_new: sym!("NJB_Playlist_New"),
            playlist_destroy: sym!("NJB_Playlist_Destroy"),
            playlist_addtrack: sym!("NJB_Playlist_Addtrack"),
            playlist_set_name: sym!("NJB_Playlist_Set_Name"),
            playlist_track_new: sym!("NJB_Playlist_Track_New"),
            _lib: lib,
        };
        // Tags, names and the owner string go in and out as UTF-8
        unsafe { (api.set_unicode)(UC_UTF8) };
        Ok(api)
    }
}

/// Where the Windows build looks for libnjb.dll: the installed app's `binaries` folder, then the
/// repo's when running a debug build with `npm run tauri dev`
#[cfg(windows)]
fn library_candidates() -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        paths.push(dir.join("binaries").join("libnjb.dll"));
    }
    if cfg!(debug_assertions) {
        paths.push(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries").join("libnjb.dll"));
    }
    paths
}

#[cfg(windows)]
fn open_library() -> Result<Library, String> {
    use libloading::os::windows::{Library as WinLibrary, LOAD_WITH_ALTERED_SEARCH_PATH};
    let mut tried = Vec::new();
    for path in library_candidates() {
        if !path.is_file() {
            tried.push(format!("{} (not there)", path.display()));
            continue;
        }
        // This flag makes Windows look for libnjb.dll's own dependency, libusb0.dll, beside it
        match unsafe { WinLibrary::load_with_flags(&path, LOAD_WITH_ALTERED_SEARCH_PATH) } {
            Ok(lib) => return Ok(lib.into()),
            Err(e) => tried.push(format!("{} ({})", path.display(), e)),
        }
    }
    Err(format!("libnjb.dll couldn't be loaded: {}", tried.join("; ")))
}

#[cfg(not(windows))]
fn open_library() -> Result<Library, String> {
    let names: &[&str] = if cfg!(target_os = "macos") {
        &["libnjb.5.dylib", "libnjb.dylib"]
    } else {
        &["libnjb.so.5", "libnjb.so"]
    };
    let mut tried = Vec::new();
    for name in names {
        match unsafe { Library::new(*name) } {
            Ok(lib) => return Ok(lib),
            Err(e) => tried.push(e.to_string()),
        }
    }
    Err(format!("libnjb couldn't be loaded: {}", tried.join("; ")))
}

static API: Lazy<Result<Api, String>> = Lazy::new(|| {
    let api = Api::load();
    match &api {
        Ok(_) => log_debug("libnjb loaded"),
        Err(e) => log_debug(e),
    }
    api
});

/// Whether libnjb could be loaded (it's loaded on the first call)
pub fn available() -> bool {
    API.is_ok()
}

// ---- What the session reads from the player ----

/// A tag value as the player stores it
#[derive(Debug, Clone, PartialEq)]
pub enum TagValue {
    Text(String),
    Number(u32),
}

/// One track's tags, as (label, value) pairs such as ("TITLE", Text("…")) or ("LENGTH", Number(168))
#[derive(Debug, Clone, PartialEq)]
pub struct TrackTag {
    pub id: u32,
    pub fields: Vec<(String, TagValue)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistInfo {
    pub id: u32,
    pub name: String,
    pub track_ids: Vec<u32>,
}

/// What the player reports about itself; each field is None if it didn't answer
#[derive(Debug, Clone, Default)]
pub struct DeviceInfo {
    pub product_name: Option<String>,
    pub firmware: Option<String>,
    pub owner: Option<String>,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub battery_percent: Option<u8>,
    pub charging: Option<bool>,
    pub external_power: Option<bool>,
}

/// What the player reports about its battery and power
#[derive(Debug, Default, Clone, Copy)]
pub struct PowerInfo {
    pub battery_percent: Option<u8>,
    pub charging: Option<bool>,
    pub external_power: Option<bool>,
}

/// Tags for a track sent to the player
pub struct NewTrack<'a> {
    pub codec: &'a str,
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub genre: &'a str,
    pub year: u16,
    pub track_nr: u16,
    pub length_sec: u16,
    pub filesize: u32,
    pub filename: &'a str,
}

fn cstring(text: &str) -> Result<CString, String> {
    CString::new(text).map_err(|_| "The text can't contain a NUL character.".to_string())
}

/// Text from libnjb (UTF-8 in the mode the app sets), or None for a null pointer
unsafe fn text(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        Some(CStr::from_ptr(ptr).to_string_lossy().into_owned())
    }
}

/// Passes each transferred chunk to a Rust closure: `(sent, total, data) -> keep going`
unsafe extern "C" fn xfer_trampoline(
    sent: u64,
    total: u64,
    buf: *const c_char,
    len: c_uint,
    data: *mut c_void,
) -> c_int {
    let on_chunk = &mut *(data as *mut &mut dyn FnMut(u64, u64, &[u8]) -> bool);
    let chunk = if buf.is_null() || len == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(buf as *const u8, len as usize)
    };
    if on_chunk(sent, total, chunk) { 0 } else { -1 }
}

/// The player, through the session the worker thread keeps open
pub struct Device {
    api: &'static Api,
    /// NJB_Discover's output; the first entry is the open session. Boxed so it never moves.
    njbs: Box<[NjbT]>,
    open: bool,
}

impl Device {
    fn new(api: &'static Api) -> Device {
        // SAFETY: NjbT is pointers and integers, for which all-zero is valid
        let njbs = (0..MAX_DEVICES).map(|_| unsafe { std::mem::zeroed::<NjbT>() }).collect();
        Device { api, njbs, open: false }
    }

    fn njb(&mut self) -> Njb {
        self.njbs.as_mut_ptr()
    }

    /// Everything on libnjb's error stack, if anything
    fn pending_errors(&mut self) -> Option<String> {
        let api = self.api;
        let njb = self.njb();
        let mut messages = Vec::new();
        unsafe {
            if (api.error_pending)(njb) != 0 {
                (api.error_reset_geterror)(njb);
                while let Some(msg) = text((api.error_geterror)(njb)) {
                    messages.push(msg.trim().to_string());
                }
            }
        }
        if messages.is_empty() { None } else { Some(messages.join("; ")) }
    }

    /// libnjb's errors for a call that failed
    fn errors(&mut self) -> String {
        self.pending_errors().unwrap_or_else(|| "no details from libnjb".to_string())
    }

    /// Open (dock) the first player libnjb finds, unless a session is already open
    fn ensure_open(&mut self) -> Result<(), String> {
        if self.open {
            return Ok(());
        }
        let api = self.api;
        for entry in self.njbs.iter_mut() {
            *entry = unsafe { std::mem::zeroed() };
        }
        let mut count: c_int = 0;
        if unsafe { (api.discover)(self.njb(), 0, &mut count) } == -1 {
            return Err("libnjb couldn't search the USB bus.".to_string());
        }
        if count <= 0 {
            return Err("libnjb didn't find the Dell DJ. Check its USB driver in the USB Setup Guide.".to_string());
        }
        if unsafe { (api.open)(self.njb()) } == -1 {
            return Err(format!("Couldn't open the Dell DJ: {}", self.errors()));
        }
        // Does nothing on Dell players (they dock at open), but it's part of libnjb's open sequence
        if unsafe { (api.capture)(self.njb()) } == -1 {
            let err = self.errors();
            unsafe { (api.close)(self.njb()) };
            return Err(format!("Couldn't take control of the Dell DJ: {}", err));
        }
        self.open = true;
        log_debug("opened a USB session with the Dell DJ; it stays docked until it's unplugged or the app closes");
        Ok(())
    }

    /// End the session, which undocks the player
    fn close(&mut self) {
        if !self.open {
            return;
        }
        let api = self.api;
        unsafe {
            (api.release)(self.njb());
            (api.close)(self.njb());
        }
        self.open = false;
        log_debug("closed the USB session with the Dell DJ");
    }

    pub fn info(&mut self) -> DeviceInfo {
        let api = self.api;
        let njb = self.njb();
        let mut info = DeviceInfo::default();
        unsafe {
            info.product_name = text((api.get_device_name)(njb, 1)).filter(|s| !s.trim().is_empty());
            let (mut major, mut minor, mut release) = (0u8, 0u8, 0u8);
            if (api.get_firmware_revision)(njb, &mut major, &mut minor, &mut release) == 0 {
                info.firmware = Some(format!("v{}.{}.{}", major, minor, release));
            }
            let owner = (api.get_owner_string)(njb);
            if !owner.is_null() {
                info.owner = text(owner).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
                free(owner as *mut c_void);
            }
            let (mut total, mut free_bytes) = (0u64, 0u64);
            if (api.get_disk_usage)(njb, &mut total, &mut free_bytes) == 0 && total > 0 {
                info.total_bytes = Some(total);
                info.free_bytes = Some(free_bytes);
            }
        }
        let power = self.power_unchecked();
        info.battery_percent = power.battery_percent;
        info.charging = power.charging;
        info.external_power = power.external_power;
        // Optional queries that fail leave errors behind; don't let them count against the next call
        if let Some(errors) = self.pending_errors() {
            log_debug(format!("device info: some queries failed: {}", errors));
        }
        info
    }

    /// Battery level, charging and outside power only, for refreshing them while connected
    pub fn power(&mut self) -> PowerInfo {
        let power = self.power_unchecked();
        if let Some(errors) = self.pending_errors() {
            log_debug(format!("power status: some queries failed: {}", errors));
        }
        power
    }

    /// Power queries; leaves any libnjb errors for the caller to clear
    fn power_unchecked(&mut self) -> PowerInfo {
        let api = self.api;
        let njb = self.njb();
        let flag = |v: c_int| match v {
            1 => Some(true),
            0 => Some(false),
            _ => None,
        };
        unsafe {
            PowerInfo {
                battery_percent: match (api.get_battery_level)(njb) {
                    level @ 0..=100 => Some(level as u8),
                    _ => None,
                },
                charging: flag((api.get_battery_charging)(njb)),
                external_power: flag((api.get_auxpower)(njb)),
            }
        }
    }

    /// Every track's tags. `extended` asks for more tags (libnjb's -E), which some firmware doesn't answer.
    pub fn track_tags(&mut self, extended: bool) -> Result<Vec<TrackTag>, String> {
        let api = self.api;
        let njb = self.njb();
        let mut tags = Vec::new();
        unsafe {
            (api.get_extended_tags)(njb, extended as c_int);
            (api.reset_get_track_tag)(njb);
            loop {
                let song = (api.get_track_tag)(njb);
                if song.is_null() {
                    break;
                }
                let mut fields = Vec::new();
                let mut frame = (*song).first;
                while !frame.is_null() {
                    let f = &*frame;
                    if let Some(label) = text(f.label) {
                        let value = match f.frame_type {
                            TYPE_STRING => text(f.data.strval).map(TagValue::Text),
                            TYPE_UINT16 => Some(TagValue::Number(f.data.u16_val as u32)),
                            TYPE_UINT32 => Some(TagValue::Number(f.data.u32_val)),
                            _ => None,
                        };
                        if let Some(value) = value {
                            fields.push((label, value));
                        }
                    }
                    frame = f.next;
                }
                tags.push(TrackTag { id: (*song).trid, fields });
                (api.songid_destroy)(song);
            }
        }
        if let Some(errors) = self.pending_errors() {
            if tags.is_empty() {
                return Err(format!("Couldn't read the track list: {}", errors));
            }
            log_debug(format!("track list: libnjb reported: {}", errors));
        }
        Ok(tags)
    }

    pub fn playlists(&mut self) -> Result<Vec<PlaylistInfo>, String> {
        let api = self.api;
        let njb = self.njb();
        let mut playlists = Vec::new();
        unsafe {
            (api.reset_get_playlist)(njb);
            loop {
                let pl = (api.get_playlist)(njb);
                if pl.is_null() {
                    break;
                }
                let mut track_ids = Vec::new();
                let mut track = (*pl).first;
                while !track.is_null() {
                    track_ids.push((*track).trackid);
                    track = (*track).next;
                }
                playlists.push(PlaylistInfo {
                    id: (*pl).plid,
                    name: text((*pl).name).unwrap_or_default(),
                    track_ids,
                });
                (api.playlist_destroy)(pl);
            }
        }
        if let Some(errors) = self.pending_errors() {
            if playlists.is_empty() {
                return Err(format!("Couldn't read the playlists: {}", errors));
            }
            log_debug(format!("playlists: libnjb reported: {}", errors));
        }
        Ok(playlists)
    }

    /// Copy a track off the player, passing each chunk to `on_chunk(sent, total, data)`, which
    /// returns false to stop. The app writes the file itself, so any path works (libnjb's own
    /// file writing uses the ANSI C runtime on Windows).
    pub fn get_track(
        &mut self,
        track_id: u32,
        size: u32,
        mut on_chunk: impl FnMut(u64, u64, &[u8]) -> bool,
    ) -> Result<(), String> {
        let api = self.api;
        let mut callback: &mut dyn FnMut(u64, u64, &[u8]) -> bool = &mut on_chunk;
        let data = &mut callback as *mut &mut dyn FnMut(u64, u64, &[u8]) -> bool as *mut c_void;
        // NJB_Get_Track_fd with fd -1 hands the data only to the callback. (NJB_Get_Track would
        // call unlink(NULL) on failure, which crashes on Windows.)
        let rc = unsafe { (api.get_track_fd)(self.njb(), track_id, size, -1, Some(xfer_trampoline), data) };
        if rc == -1 {
            return Err(self.errors());
        }
        Ok(())
    }

    /// Send a file to the player, returning its new track ID. `on_progress(sent, total)` is
    /// called as the file goes.
    ///
    /// libnjb opens `path` itself with the C runtime's `open()`, which on Windows only accepts
    /// paths in the system code page (see `upload::libnjb_path`).
    pub fn send_track(
        &mut self,
        path: &CStr,
        tags: &NewTrack,
        mut on_progress: impl FnMut(u64, u64),
    ) -> Result<u32, String> {
        let api = self.api;
        let strings = [
            ("TITLE", tags.title),
            ("ALBUM", tags.album),
            ("ARTIST", tags.artist),
            ("GENRE", tags.genre),
            ("FNAME", tags.filename),
        ]
        .iter()
        .map(|(label, value)| Ok((cstring(label)?, cstring(value)?)))
        .collect::<Result<Vec<_>, String>>()?;
        let codec = cstring(tags.codec)?;
        let numbers16 = [("YEAR", tags.year), ("TRACK NUM", tags.track_nr), ("LENGTH", tags.length_sec)]
            .map(|(label, value)| (CString::new(label).unwrap(), value));
        let size_label = CString::new("FILE SIZE").unwrap();

        let mut on_chunk = |sent: u64, total: u64, _: &[u8]| {
            on_progress(sent, total);
            true
        };
        let mut callback: &mut dyn FnMut(u64, u64, &[u8]) -> bool = &mut on_chunk;
        let data = &mut callback as *mut &mut dyn FnMut(u64, u64, &[u8]) -> bool as *mut c_void;

        let mut track_id: u32 = 0;
        let rc = unsafe {
            let song = (api.songid_new)();
            if song.is_null() {
                return Err("libnjb couldn't allocate a track tag.".to_string());
            }
            (api.songid_addframe)(song, (api.frame_new_codec)(codec.as_ptr()));
            (api.songid_addframe)(song, (api.frame_new_uint32)(size_label.as_ptr(), tags.filesize));
            for (label, value) in &strings {
                (api.songid_addframe)(song, (api.frame_new_string)(label.as_ptr(), value.as_ptr()));
            }
            for (label, value) in &numbers16 {
                (api.songid_addframe)(song, (api.frame_new_uint16)(label.as_ptr(), *value));
            }
            let rc = (api.send_track)(self.njb(), path.as_ptr(), song, Some(xfer_trampoline), data, &mut track_id);
            (api.songid_destroy)(song);
            rc
        };
        if rc == -1 {
            return Err(self.errors());
        }
        Ok(track_id)
    }

    pub fn delete_track(&mut self, track_id: u32) -> Result<(), String> {
        if unsafe { (self.api.delete_track)(self.njb(), track_id) } == -1 {
            return Err(self.errors());
        }
        Ok(())
    }

    /// Change some of a track's text tags, such as ("TITLE", "…"). On the Dell DJ libnjb sends
    /// only the frames given, so the track's other tags stay as they are.
    pub fn replace_text_tags(&mut self, track_id: u32, fields: &[(&str, &str)]) -> Result<(), String> {
        if fields.is_empty() {
            return Ok(());
        }
        let api = self.api;
        let frames = fields
            .iter()
            .map(|(label, value)| Ok((cstring(label)?, cstring(value)?)))
            .collect::<Result<Vec<_>, String>>()?;
        let rc = unsafe {
            let song = (api.songid_new)();
            if song.is_null() {
                return Err("libnjb couldn't allocate a track tag.".to_string());
            }
            for (label, value) in &frames {
                (api.songid_addframe)(song, (api.frame_new_string)(label.as_ptr(), value.as_ptr()));
            }
            let rc = (api.replace_track_tag)(self.njb(), track_id, song);
            (api.songid_destroy)(song);
            rc
        };
        if rc == -1 {
            return Err(self.errors());
        }
        Ok(())
    }

    pub fn set_owner(&mut self, name: &str) -> Result<(), String> {
        let name = cstring(name)?;
        if unsafe { (self.api.set_owner_string)(self.njb(), name.as_ptr()) } == -1 {
            return Err(self.errors());
        }
        Ok(())
    }

    /// Create a playlist, returning the ID the player gave it
    pub fn create_playlist(&mut self, name: &str, track_ids: &[u32]) -> Result<u32, String> {
        self.write_playlist(name, track_ids, None)
    }

    /// Give a playlist a new track list, returning its new ID: on the Dell DJ libnjb deletes the
    /// playlist and creates it again with the same name
    pub fn replace_playlist_tracks(&mut self, playlist_id: u32, name: &str, track_ids: &[u32]) -> Result<u32, String> {
        self.write_playlist(name, track_ids, Some(playlist_id))
    }

    fn write_playlist(&mut self, name: &str, track_ids: &[u32], replace: Option<u32>) -> Result<u32, String> {
        let api = self.api;
        let name = cstring(name)?;
        unsafe {
            let pl = (api.playlist_new)();
            if pl.is_null() {
                return Err("libnjb couldn't allocate a playlist.".to_string());
            }
            let mut result = Ok(());
            if (api.playlist_set_name)(pl, name.as_ptr()) == -1 {
                result = Err("libnjb couldn't set the playlist's name.".to_string());
            }
            for id in track_ids {
                if result.is_err() {
                    break;
                }
                let track = (api.playlist_track_new)(*id);
                if track.is_null() {
                    result = Err("libnjb couldn't allocate a playlist entry.".to_string());
                } else {
                    (api.playlist_addtrack)(pl, track, PL_END);
                }
            }
            if let Some(id) = replace {
                (*pl).plid = id;
                (*pl).state = PL_CHTRACKS;
            }
            if result.is_ok() && (api.update_playlist)(self.njb(), pl) == -1 {
                result = Err(self.errors());
            }
            let id = (*pl).plid;
            (api.playlist_destroy)(pl);
            result.map(|_| id)
        }
    }

    /// Rename a playlist in place: unlike changing its tracks, it keeps its ID
    pub fn rename_playlist(&mut self, playlist_id: u32, name: &str) -> Result<(), String> {
        let api = self.api;
        let name = cstring(name)?;
        unsafe {
            let pl = (api.playlist_new)();
            if pl.is_null() {
                return Err("libnjb couldn't allocate a playlist.".to_string());
            }
            let mut result = Ok(());
            if (api.playlist_set_name)(pl, name.as_ptr()) == -1 {
                result = Err("libnjb couldn't set the playlist's name.".to_string());
            }
            (*pl).plid = playlist_id;
            (*pl).state = PL_CHNAME;
            if result.is_ok() && (api.update_playlist)(self.njb(), pl) == -1 {
                result = Err(self.errors());
            }
            (api.playlist_destroy)(pl);
            result
        }
    }

    pub fn delete_playlist(&mut self, playlist_id: u32) -> Result<(), String> {
        if unsafe { (self.api.delete_playlist)(self.njb(), playlist_id) } == -1 {
            return Err(self.errors());
        }
        Ok(())
    }
}

// ---- The worker thread that owns the session ----

type Job = Box<dyn FnOnce(&mut Device) + Send>;

enum Msg {
    Run(Job),
    /// End the session; the sender, if any, is told when it's done
    Close(Option<mpsc::SyncSender<()>>),
}

static WORKER: Lazy<Mutex<Option<mpsc::Sender<Msg>>>> = Lazy::new(|| Mutex::new(None));

/// Set when a call to the player didn't come back in time. The worker is then usually stuck in a
/// USB transfer until the player is unplugged, so further calls fail straight away instead of
/// queueing behind it. Cleared when the player disconnects.
static WEDGED: AtomicBool = AtomicBool::new(false);
/// Jobs sent to the worker that haven't finished yet
static PENDING: AtomicUsize = AtomicUsize::new(0);

pub const STUCK: &str = "An earlier command to the Dell DJ got stuck. Unplug the player, plug it back in, and try again.";

/// Nothing is waiting for or using the player, so a background read won't queue behind a long transfer
pub fn is_idle() -> bool {
    PENDING.load(Ordering::SeqCst) == 0
}

pub fn is_wedged() -> bool {
    WEDGED.load(Ordering::SeqCst)
}

fn worker_sender() -> Result<mpsc::Sender<Msg>, String> {
    let api: &'static Api = API.as_ref().map_err(|e| e.clone())?;
    let mut worker = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(tx) = worker.as_ref() {
        return Ok(tx.clone());
    }
    let (tx, rx) = mpsc::channel::<Msg>();
    std::thread::Builder::new()
        .name("dell-dj-usb".to_string())
        .spawn(move || {
            let mut device = Device::new(api);
            for msg in rx {
                match msg {
                    Msg::Run(job) => job(&mut device),
                    Msg::Close(done) => {
                        device.close();
                        if let Some(done) = done {
                            let _ = done.send(());
                        }
                    }
                }
            }
        })
        .map_err(|e| format!("Couldn't start the USB thread: {}", e))?;
    *worker = Some(tx.clone());
    Ok(tx)
}

/// What the worker tells a caller about its job
enum Reply<T> {
    Started,
    Done(Result<T, String>),
}

/// A job's state, settled with compare-and-swap so a job can't start just as its caller gives up
const QUEUED: u8 = 0;
const RUNNING: u8 = 1;
const ABANDONED: u8 = 2;

/// How often a caller whose job is still queued checks whether the job ahead of it got stuck
const QUEUE_CHECK: Duration = Duration::from_millis(250);

#[derive(Debug, PartialEq)]
enum Waited<T> {
    Done(Result<T, String>),
    /// No answer within the timeout after the job started
    TimedOut,
    /// Gave up while queued, because a job ahead of it got stuck
    Stuck,
    /// The worker thread is gone
    Gone,
}

/// Wait for a job's answer. The timeout counts from when the job starts, so a short command
/// queued behind a long transfer isn't taken for a stuck player. While it's queued it waits as
/// long as the jobs ahead of it take, unless one of them gets stuck (`wedged`).
fn wait_for<T>(rx: &mpsc::Receiver<Reply<T>>, state: &AtomicU8, timeout: Duration, wedged: impl Fn() -> bool) -> Waited<T> {
    let mut deadline: Option<Instant> = None;
    loop {
        let wait = match deadline {
            Some(d) => d.saturating_duration_since(Instant::now()),
            None => QUEUE_CHECK,
        };
        match rx.recv_timeout(wait) {
            Ok(Reply::Started) => deadline = Some(Instant::now() + timeout),
            Ok(Reply::Done(result)) => return Waited::Done(result),
            Err(mpsc::RecvTimeoutError::Timeout) => match deadline {
                Some(d) if Instant::now() >= d => return Waited::TimedOut,
                Some(_) => {}
                None => {
                    // Give up only if the job hasn't started meanwhile; if it has, wait for it
                    if wedged() && state.compare_exchange(QUEUED, ABANDONED, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                        return Waited::Stuck;
                    }
                }
            },
            Err(mpsc::RecvTimeoutError::Disconnected) => return Waited::Gone,
        }
    }
}

/// Run `f` with the player, opening (docking) the session first if needed. Waits up to `timeout`
/// for the answer once `f` starts; until then it waits behind earlier calls. If `f` fails, the
/// session is closed so the next call starts a fresh one.
pub fn run<T: Send + 'static>(
    what: &str,
    timeout: Duration,
    f: impl FnOnce(&mut Device) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    if is_wedged() {
        return Err(STUCK.to_string());
    }
    let tx = worker_sender()?;
    let (reply_tx, reply_rx) = mpsc::sync_channel(2);
    let state = Arc::new(AtomicU8::new(QUEUED));
    let job_state = state.clone();
    let job_what = what.to_string();
    // Counts the job as pending until the worker has run or skipped it (or dropped it unsent)
    struct Pending;
    impl Drop for Pending {
        fn drop(&mut self) {
            PENDING.fetch_sub(1, Ordering::SeqCst);
        }
    }
    PENDING.fetch_add(1, Ordering::SeqCst);
    let pending = Pending;
    let job: Job = Box::new(move |device: &mut Device| {
        let _pending = pending;
        // The caller gave up while this waited behind a stuck call: don't change the player now
        if job_state.compare_exchange(QUEUED, RUNNING, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            log_debug(format!("{}: skipped, the request had already been given up", job_what));
            return;
        }
        let _ = reply_tx.send(Reply::Started);
        let started = Instant::now();
        let result = device.ensure_open().and_then(|_| f(device));
        match &result {
            Ok(_) => log_debug(format!("{}: done in {} ms", job_what, started.elapsed().as_millis())),
            Err(e) => {
                log_debug(format!("{}: failed: {}", job_what, e));
                device.close();
            }
        }
        let _ = reply_tx.send(Reply::Done(result));
    });
    let queued = Instant::now();
    tx.send(Msg::Run(job)).map_err(|_| "The USB thread has stopped. Restart the app.".to_string())?;
    match wait_for(&reply_rx, &state, timeout, is_wedged) {
        Waited::Done(result) => {
            let waited = queued.elapsed();
            if waited > timeout {
                log_debug(format!("{}: waited {}s behind earlier commands", what, waited.as_secs()));
            }
            result
        }
        Waited::TimedOut => {
            WEDGED.store(true, Ordering::SeqCst);
            log_debug(format!(
                "{}: no answer after {}s; pausing device commands until the player is reconnected",
                what,
                timeout.as_secs()
            ));
            Err("The Dell DJ stopped responding. Unplug the player, plug it back in, and try again.".to_string())
        }
        Waited::Stuck => {
            log_debug(format!("{}: given up, an earlier command got stuck", what));
            Err(STUCK.to_string())
        }
        Waited::Gone => Err("The USB thread has stopped. Restart the app.".to_string()),
    }
}

/// The player went away (or changed): end the session and allow commands again
pub fn device_disconnected() {
    if WEDGED.swap(false, Ordering::SeqCst) {
        log_debug("device disconnected: resuming device commands");
    }
    if let Some(tx) = WORKER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = tx.send(Msg::Close(None));
    }
}

/// End the session before the app exits, so the player undocks. Waits up to `timeout`, since the
/// worker may be busy (or stuck) with a transfer.
pub fn close_session(timeout: Duration) {
    let Some(tx) = WORKER.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let (done_tx, done_rx) = mpsc::sync_channel(1);
    if tx.send(Msg::Close(Some(done_tx))).is_ok() {
        let _ = done_rx.recv_timeout(timeout);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    /// Sizes and offsets from compiling libnjb.h (2.2.7) on x86_64; Windows x64 lays these out
    /// the same way, since none of the fields is a `long`
    #[test]
    fn struct_layouts_match_libnjb_h() {
        assert_eq!(size_of::<NjbT>(), 48);
        assert_eq!(offset_of!(NjbT, device_type), 20);
        assert_eq!(offset_of!(NjbT, xfersize), 28);
        assert_eq!(offset_of!(NjbT, protocol_state), 32);
        assert_eq!(offset_of!(NjbT, error_stack), 40);

        assert_eq!(size_of::<SongidFrame>(), 32);
        assert_eq!(offset_of!(SongidFrame, frame_type), 8);
        assert_eq!(offset_of!(SongidFrame, data), 16);
        assert_eq!(offset_of!(SongidFrame, next), 24);

        assert_eq!(size_of::<Songid>(), 40);
        assert_eq!(offset_of!(Songid, nframes), 4);
        assert_eq!(offset_of!(Songid, first), 8);
        assert_eq!(offset_of!(Songid, next), 32);

        assert_eq!(size_of::<PlaylistTrack>(), 24);
        assert_eq!(offset_of!(PlaylistTrack, prev), 8);
        assert_eq!(offset_of!(PlaylistTrack, next), 16);

        assert_eq!(size_of::<NjbPlaylist>(), 56);
        assert_eq!(offset_of!(NjbPlaylist, state), 8);
        assert_eq!(offset_of!(NjbPlaylist, ntracks), 12);
        assert_eq!(offset_of!(NjbPlaylist, plid), 16);
        assert_eq!(offset_of!(NjbPlaylist, first), 24);
        assert_eq!(offset_of!(NjbPlaylist, nextpl), 48);
    }

    /// Needs libnjb installed (e.g. `sudo apt install libnjb5`); run with `cargo test -- --ignored`.
    /// Loads every function, then looks for a player: with none plugged in, opening must fail cleanly.
    #[test]
    #[ignore]
    fn loads_libnjb_and_reports_no_player() {
        let api = API.as_ref().expect("libnjb should load");
        let mut device = Device::new(api);
        let err = device.ensure_open().unwrap_err();
        assert!(err.contains("didn't find"), "{}", err);
    }

    #[test]
    fn timeout_counts_from_when_the_job_starts() {
        let (tx, rx) = mpsc::sync_channel(2);
        let state = AtomicU8::new(QUEUED);
        let worker = std::thread::spawn(move || {
            // Queued behind a long transfer for longer than the job's own timeout
            std::thread::sleep(Duration::from_millis(400));
            tx.send(Reply::Started).unwrap();
            std::thread::sleep(Duration::from_millis(50));
            tx.send(Reply::Done(Ok(7))).unwrap();
        });
        assert_eq!(wait_for(&rx, &state, Duration::from_millis(200), || false), Waited::Done(Ok(7)));
        worker.join().unwrap();
    }

    #[test]
    fn a_started_job_that_runs_too_long_times_out() {
        let (tx, rx) = mpsc::sync_channel::<Reply<u32>>(2);
        let state = AtomicU8::new(RUNNING);
        tx.send(Reply::Started).unwrap();
        let started = Instant::now();
        assert_eq!(wait_for(&rx, &state, Duration::from_millis(100), || false), Waited::TimedOut);
        assert!(started.elapsed() >= Duration::from_millis(100));
        drop(tx);
    }

    #[test]
    fn a_queued_job_gives_up_when_the_job_ahead_gets_stuck() {
        let (tx, rx) = mpsc::sync_channel::<Reply<u32>>(2);
        let state = AtomicU8::new(QUEUED);
        assert_eq!(wait_for(&rx, &state, Duration::from_secs(60), || true), Waited::Stuck);
        // The worker then skips it rather than changing the player for a caller that's gone
        assert_eq!(state.load(Ordering::SeqCst), ABANDONED);
        drop(tx);
    }

    #[test]
    fn a_job_that_already_started_is_waited_for_even_if_another_got_stuck() {
        let (tx, rx) = mpsc::sync_channel(2);
        // Started, but the Started message hasn't been read yet
        let state = AtomicU8::new(RUNNING);
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            tx.send(Reply::Started).unwrap();
            tx.send(Reply::Done(Ok(1))).unwrap();
        });
        assert_eq!(wait_for(&rx, &state, Duration::from_secs(5), || true), Waited::Done(Ok(1)));
        worker.join().unwrap();
    }

    #[test]
    fn xfer_trampoline_passes_chunks_and_stops_on_false() {
        let mut seen = Vec::new();
        let mut on_chunk = |sent: u64, total: u64, data: &[u8]| {
            seen.push((sent, total, data.to_vec()));
            sent < total
        };
        let mut callback: &mut dyn FnMut(u64, u64, &[u8]) -> bool = &mut on_chunk;
        let data = &mut callback as *mut &mut dyn FnMut(u64, u64, &[u8]) -> bool as *mut c_void;
        let bytes = b"abc";
        unsafe {
            assert_eq!(xfer_trampoline(3, 6, bytes.as_ptr() as *const c_char, 3, data), 0);
            assert_eq!(xfer_trampoline(6, 6, std::ptr::null(), 0, data), -1);
        }
        assert_eq!(seen, vec![(3, 6, b"abc".to_vec()), (6, 6, Vec::new())]);
    }
}
