// Dell Digital Jukebox Manager - Shared Utility Functions

export interface Track {
  id: number;
  title: string;
  artist: string;
  album: string;
  genre: string;
  year: number;
  track_nr: number;
  length_sec: number;
  bitrate_kbps: number;
  filesize_bytes: number;
  filename: string;
  codec: string;
}

export interface Playlist {
  id: number;
  name: string;
  track_ids: number[];
}

export interface DeviceStatus {
  connected: boolean;
  model_name: string;
  owner_name: string;
  firmware_version: string;
  /** 0 to 100; null/undefined when the device hasn't reported it */
  battery_percent?: number | null;
  is_charging: boolean;
  /** True while owner/firmware/storage are still being read from connected hardware */
  device_info_loading?: boolean;
  /** Device-reported outside power (USB or AC adapter); null/undefined when not read */
  external_power?: boolean | null;
  total_space_mb: number;
  free_space_mb: number;
  tracks_count: number;
  playlists_count: number;
  is_simulated: boolean;
  connection_mode: string;
  /** USB vendor:product ID of the connected player, e.g. "041E:4111" (absent in the simulator) */
  usb_id?: string | null;
  /** A player is connected but libnjb wasn't found */
  tools_missing?: boolean;
}

/** What Logs / Diagnostics shows (mirrors get_debug_info in commands.rs) */
export interface DebugInfo {
  app_version: string;
  os: string;
  hardware_connected: boolean;
  device: string | null;
  libnjb_loaded: boolean;
  logs: string[];
}

export interface LcdDisplayState {
  screen_mode: string;
  title: string;
  subtitle: string;
  detail: string;
  elapsed_sec: number;
  total_sec: number;
  battery_bars: number;
  is_playing: boolean;
  volume_level: number;
  scroll_index: number;
  menu_items: string[];
}

/** Progress of copying songs from the player to the computer (mirrors the Rust BackupStatus) */
export interface BackupStatus {
  running: boolean;
  dest: string;
  total: number;
  done: number;
  copied: number;
  skipped: number;
  failed: { title: string; error: string }[];
  current: string | null;
  current_percent: number;
  bytes_total: number;
  bytes_done: number;
  bytes_copied: number;
  copy_secs: number;
  cancel_requested: boolean;
  cancelled: boolean;
  stopped_reason: string | null;
  playlists_written: number;
  drm_protected: number;
}

/** A song file found in the files and folders picked to add to the player */
export interface FoundSong {
  path: string;
  size: number;
  title: string;
  artist: string;
  album: string;
  /** For a song that will be converted to MP3, its format, e.g. "FLAC" */
  convert_from: string | null;
  /** Length in seconds, for estimating a converted song's size (0 if unknown) */
  length_sec: number;
}

/** MP3 bitrates songs can be converted at, in kbps, and the default (as in convert.rs) */
export const CONVERT_BITRATES = [128, 192, 256, 320];
export const DEFAULT_CONVERT_BITRATE = 192;

/** Bytes a picked song will take on the player: a converted song's estimated MP3 size */
export function songUploadSize(song: { size: number; convert_from: string | null; length_sec: number }, kbps: number): number {
  if (!song.convert_from || song.length_sec <= 0) return song.size;
  return Math.floor((song.length_sec * kbps * 1000) / 8);
}

/** A playlist file (.m3u or .m3u8) found in what was picked */
export interface FoundPlaylist {
  path: string;
  name: string;
  /** Its songs that can be added, in order, as paths in ScanResult.songs */
  songs: string[];
  /** Entries left out: missing files, songs the player can't play, web addresses */
  missing: number;
}

/** The songs and playlists in what was picked, and what was left out */
export interface ScanResult {
  songs: FoundSong[];
  playlists: FoundPlaylist[];
  other_audio: number;
  other_kinds: string[];
  too_big: number;
}

/** Progress of adding songs to the player (mirrors the Rust UploadStatus) */
export interface UploadStatus {
  running: boolean;
  total: number;
  done: number;
  /** Whether the current song is being converted to MP3 (rather than sent) */
  converting: boolean;
  sent: number;
  failed: { title: string; error: string }[];
  current: string | null;
  current_percent: number;
  current_bytes: number;
  bytes_total: number;
  bytes_done: number;
  bytes_sent: number;
  send_secs: number;
  cancel_requested: boolean;
  cancelled: boolean;
  stopped_reason: string | null;
  simulated: boolean;
  retry_paths: string[];
}

export interface DriverStatus {
  os: string;
  driver_installed: boolean;
  device_present: boolean;
  needs_action: boolean;
  message: string;
}

export interface StorageStats {
  /** False until the player has reported its capacity: the other numbers are then meaningless */
  known: boolean;
  totalMb: number;
  freeMb: number;
  usedMb: number;
  audioBytes: number;
  audioMb: number;
  systemMb: number;
  audioPercent: number;
  systemPercent: number;
  usedPercent: number;
  freeGb: string;
  totalGb: string;
  hddLabelGb: number;
}

/**
 * Format seconds into mm:ss
 */
export function formatDuration(sec: number): string {
  const safeSec = Math.max(0, Math.floor(sec));
  const m = Math.floor(safeSec / 60);
  const s = Math.floor(safeSec % 60);
  return `${m < 10 ? '0' : ''}${m}:${s < 10 ? '0' : ''}${s}`;
}

/**
 * Format seconds into HH:MM:SS or -HH:MM:SS matching real Dell DJ 1st Gen LCD
 */
export function formatLcdTime(sec: number, isRemaining: boolean = false): string {
  const safeSec = Math.max(0, Math.floor(sec));
  const h = Math.floor(safeSec / 3600);
  const m = Math.floor((safeSec % 3600) / 60);
  const s = Math.floor(safeSec % 60);
  const pad = (n: number) => (n < 10 ? '0' : '') + n;
  const timeStr = `${pad(h)}:${pad(m)}:${pad(s)}`;
  return isRemaining ? `-${timeStr}` : timeStr;
}

/** A track's length for the table; "–" when the player didn't report one */
export function formatTrackLength(sec: number): string {
  return sec > 0 ? formatDuration(sec) : '–';
}

/** A track's bitrate for the table; "–" when it couldn't be worked out */
export function formatBitrate(kbps: number): string {
  return kbps > 0 ? `${kbps} kbps` : '–';
}

/**
 * Format byte count into human-readable KB or MB
 */
export function formatBytes(bytes: number): string {
  if (bytes < 0) return '0.0 KB';
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/**
 * Safely escape HTML characters (works in both DOM and Node environments)
 */
export function escapeHtml(unsafeText: string): string {
  if (!unsafeText) return '';
  return unsafeText
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#039;');
}

/**
 * Filter tracks by title, artist, or album keyword
 */
export function filterTracks(tracks: Track[], query: string): Track[] {
  const q = query.trim().toLowerCase();
  if (!q) return tracks;
  return tracks.filter(
    t =>
      t.title.toLowerCase().includes(q) ||
      t.artist.toLowerCase().includes(q) ||
      t.album.toLowerCase().includes(q)
  );
}

/** "about 1 hr 20 min left", "about 5 min left", "less than a minute left" */
export function formatTimeLeft(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return '';
  if (seconds < 60) return 'less than a minute left';
  const mins = Math.round(seconds / 60);
  if (mins < 60) return `about ${mins} min left`;
  const hrs = Math.floor(mins / 60);
  const rest = mins % 60;
  return rest === 0 ? `about ${hrs} hr left` : `about ${hrs} hr ${rest} min left`;
}

/** Fields the library can be browsed by */
export type LibraryGroupKey = 'artist' | 'album' | 'genre';

export interface LibraryGroup {
  name: string;
  tracks: Track[];
}

const UNKNOWN_LABELS: Record<LibraryGroupKey, string> = {
  artist: 'Unknown Artist',
  album: 'Unknown Album',
  genre: 'Unknown Genre',
};

/** Case-insensitive, number-aware comparison ("Track 2" before "Track 10") */
export function compareText(a: string, b: string): number {
  return a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true });
}

/** The name a track is filed under for `key`, with blanks shown as "Unknown …" */
export function groupLabel(track: Track, key: LibraryGroupKey): string {
  const value = (track[key] ?? '').trim();
  return value || UNKNOWN_LABELS[key];
}

/** Library order: artist, then album, then track number, then title */
export function sortTracksForListing(tracks: Track[]): Track[] {
  return [...tracks].sort(
    (a, b) =>
      compareText(groupLabel(a, 'artist'), groupLabel(b, 'artist')) ||
      compareText(groupLabel(a, 'album'), groupLabel(b, 'album')) ||
      (a.track_nr || 0) - (b.track_nr || 0) ||
      compareText(a.title, b.title)
  );
}

/** Group tracks by artist, album or genre: groups sorted by name ("Unknown …" last), tracks in library order */
export function groupTracks(tracks: Track[], key: LibraryGroupKey): LibraryGroup[] {
  const groups = new Map<string, Track[]>();
  for (const t of tracks) {
    const name = groupLabel(t, key);
    const list = groups.get(name);
    if (list) list.push(t);
    else groups.set(name, [t]);
  }
  const unknown = UNKNOWN_LABELS[key];
  return [...groups.entries()]
    .sort(([a], [b]) => (a === unknown ? 1 : 0) - (b === unknown ? 1 : 0) || compareText(a, b))
    .map(([name, list]) => ({ name, tracks: sortTracksForListing(list) }));
}

/**
 * Which rows of a list to show in a fixed-height view (e.g. the LCD) so `index` stays visible,
 * keeping the selection off the edges where possible. Returns [start, end) bounds.
 */
export function visibleWindow(length: number, index: number, rows: number): { start: number; end: number } {
  if (length <= rows) return { start: 0, end: length };
  const clamped = Math.min(Math.max(index, 0), length - 1);
  const start = Math.min(Math.max(clamped - Math.floor(rows / 2), 0), length - rows);
  return { start, end: start + rows };
}

/**
 * Calculate Dell DJ storage breakdown stats
 */
export function calculateStorage(tracks: Track[], totalMb: number, freeMb: number): StorageStats {
  const known = totalMb > 0;
  const safeTotalMb = Math.max(1, totalMb);
  const safeFreeMb = Math.min(safeTotalMb, Math.max(0, freeMb));
  const usedMb = safeTotalMb - safeFreeMb;

  const tracksAudioBytes = tracks.reduce((sum, t) => sum + (t.filesize_bytes || 0), 0);
  const tracksAudioMb = Math.round(tracksAudioBytes / (1024 * 1024));

  // Dell DJ system/firmware/DB reservation: max 350 MB, capped by total used space
  const systemMb = Math.min(usedMb, 350);

  // Audio space should reflect actual usage on disk (usedMb minus system reservation)
  // or the sum of tracked audio bytes, whichever is greater.
  const actualAudioMb = Math.max(tracksAudioMb, Math.max(0, usedMb - systemMb));

  // Audio bytes for reporting
  const audioBytes = actualAudioMb === tracksAudioMb && tracksAudioBytes > 0
    ? tracksAudioBytes
    : actualAudioMb * 1024 * 1024;
  const audioMb = actualAudioMb;

  const audioPercent = Math.min(100 - (systemMb / safeTotalMb * 100), Math.max(0, (audioMb / safeTotalMb) * 100));
  const systemPercent = Math.min(100, Math.max(0, (systemMb / safeTotalMb) * 100));
  const usedPercent = Math.round((usedMb / safeTotalMb) * 100);

  const freeGb = (safeFreeMb / 1024).toFixed(1);
  const totalGb = (safeTotalMb / 1024).toFixed(1);
  let hddLabelGb = Math.round(safeTotalMb / 1000);
  if (safeTotalMb >= 13500 && safeTotalMb <= 16500) {
    hddLabelGb = 15;
  } else if (safeTotalMb >= 18500 && safeTotalMb <= 21500) {
    hddLabelGb = 20;
  }

  return {
    known,
    totalMb: safeTotalMb,
    freeMb: safeFreeMb,
    usedMb,
    audioBytes,
    audioMb,
    systemMb,
    audioPercent,
    systemPercent,
    usedPercent,
    freeGb,
    totalGb,
    hddLabelGb,
  };
}

/**
 * Resolve playlist track IDs into Track objects preserving playlist order
 */
/**
 * A playlist's track IDs with `add` appended, skipping songs already in it (and repeats in `add`).
 * `added` is how many were new.
 */
export function addToPlaylistIds(trackIds: number[], add: number[]): { ids: number[]; added: number } {
  const ids = [...trackIds];
  const present = new Set(trackIds);
  for (const id of add) {
    if (!present.has(id)) {
      present.add(id);
      ids.push(id);
    }
  }
  return { ids, added: ids.length - trackIds.length };
}

/** A playlist's track IDs without any in `remove` */
export function removeFromPlaylistIds(trackIds: number[], remove: Iterable<number>): number[] {
  const drop = new Set(remove);
  return trackIds.filter(id => !drop.has(id));
}

export function getPlaylistTracks(playlist: Playlist, allTracks: Track[]): Track[] {
  const trackMap = new Map<number, Track>(allTracks.map(t => [t.id, t]));
  const result: Track[] = [];
  for (const id of playlist.track_ids) {
    const found = trackMap.get(id);
    if (found) {
      result.push(found);
    }
  }
  return result;
}

/**
 * Convert battery percentage (0-100) into the player's 0-3 battery bars
 */
export function getBatteryBars(batteryPercent: number): number {
  if (batteryPercent <= 5) return 0;
  if (batteryPercent <= 33) return 1;
  if (batteryPercent <= 66) return 2;
  return 3;
}

/**
 * Calculate marquee animation duration in seconds clamped between 8s and 24s
 */
export function calculateMarqueeDuration(contentWidth: number): number {
  return Math.max(8, Math.min(24, Math.round(contentWidth / 22)));
}

/**
 * BacklightController manages the activity timeout (default 15s) for the Dell DJ
 * screen and button backlights.
 */
export class BacklightController {
  private timeoutMs: number;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private chassisEl: HTMLElement | null = null;
  private isLit: boolean = true;
  private onStateChange?: (isLit: boolean) => void;

  constructor(
    timeoutMs: number = 15000,
    chassisEl: HTMLElement | null = null,
    onStateChange?: (isLit: boolean) => void
  ) {
    this.timeoutMs = timeoutMs;
    this.chassisEl = chassisEl;
    this.onStateChange = onStateChange;
    this.resetTimer();
  }

  public wake(): void {
    if (!this.isLit) {
      this.isLit = true;
      if (this.chassisEl) {
        this.chassisEl.classList.remove('backlight-off');
      }
      if (this.onStateChange) {
        this.onStateChange(true);
      }
    }
    this.resetTimer();
  }

  public turnOff(): void {
    if (this.isLit) {
      this.isLit = false;
      if (this.chassisEl) {
        this.chassisEl.classList.add('backlight-off');
      }
      if (this.onStateChange) {
        this.onStateChange(false);
      }
    }
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
  }

  public resetTimer(): void {
    if (this.timer) {
      clearTimeout(this.timer);
    }
    this.timer = setTimeout(() => {
      this.turnOff();
    }, this.timeoutMs);
  }

  public isBacklightOn(): boolean {
    return this.isLit;
  }

  public setChassisElement(el: HTMLElement | null): void {
    this.chassisEl = el;
    if (this.chassisEl) {
      if (this.isLit) {
        this.chassisEl.classList.remove('backlight-off');
      } else {
        this.chassisEl.classList.add('backlight-off');
      }
    }
  }

  public destroy(): void {
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
  }
}


/** Artist, album and title, ignoring case and spacing: two songs with the same key are the same song */
export function songKey(song: { artist: string; album: string; title: string }): string {
  return [song.artist, song.album, song.title].map(s => s.trim().toLowerCase().replace(/\s+/g, ' ')).join('\u0000');
}

/**
 * Songs picked to add, each marked `duplicate` if the player already has it or it was picked
 * earlier in the list (e.g. the same song in two folders)
 */
export function markDuplicateSongs<T extends { artist: string; album: string; title: string }>(
  picked: T[],
  onPlayer: { artist: string; album: string; title: string }[],
): { song: T; duplicate: boolean }[] {
  const seen = new Set(onPlayer.map(songKey));
  return picked.map(song => {
    const key = songKey(song);
    const duplicate = seen.has(key);
    seen.add(key);
    return { song, duplicate };
  });
}

/**
 * Playlists picked to add, each marked `exists` if the player has one with its name or one
 * picked earlier has it: the player can't hold two playlists with one name
 */
export function markExistingPlaylists<T extends { name: string }>(
  picked: T[],
  onPlayer: { name: string }[],
): { playlist: T; exists: boolean }[] {
  const seen = new Set(onPlayer.map(p => p.name.trim()));
  return picked.map(playlist => {
    const name = playlist.name.trim();
    const exists = seen.has(name);
    seen.add(name);
    return { playlist, exists };
  });
}

/** A picked playlist's songs as song keys, in order, to find them on the player once they're added */
export function playlistSongKeys(playlist: FoundPlaylist, picked: FoundSong[]): string[] {
  const byPath = new Map(picked.map(s => [s.path, s]));
  return playlist.songs.flatMap(path => {
    const song = byPath.get(path);
    return song ? [songKey(song)] : [];
  });
}

/**
 * The player's tracks for songs given by key, in order and each once, and how many aren't on the
 * player (e.g. a song that couldn't be added)
 */
export function trackIdsForSongKeys(keys: string[], tracks: Track[]): { ids: number[]; missing: number } {
  const byKey = new Map<string, number>();
  for (const t of tracks) {
    const key = songKey(t);
    if (!byKey.has(key)) byKey.set(key, t.id);
  }
  const ids: number[] = [];
  let missing = 0;
  for (const key of keys) {
    const id = byKey.get(key);
    if (id === undefined) missing++;
    else if (!ids.includes(id)) ids.push(id);
  }
  return { ids, missing };
}

/** "v1.2.3" or "1.2.3-beta.1" -> [1, 2, 3] and whether it's a pre-release, or null */
function parseVersion(text: string): { parts: number[]; pre: boolean } | null {
  const match = /^v?(\d+)\.(\d+)\.(\d+)(-[0-9A-Za-z.-]+)?$/.exec(text.trim());
  if (!match) return null;
  return { parts: match.slice(1, 4).map(Number), pre: match[4] !== undefined };
}

/** Whether release `latest` is newer than the running version `current`; false if either can't be read */
export function isNewerVersion(latest: string, current: string): boolean {
  const a = parseVersion(latest);
  const b = parseVersion(current);
  if (!a || !b) return false;
  for (let i = 0; i < 3; i++) {
    if (a.parts[i] !== b.parts[i]) return a.parts[i] > b.parts[i];
  }
  // 1.0.0 comes after 1.0.0-beta
  return b.pre && !a.pre;
}

/** A copy of `items` with the item at `from` moved to index `to` (both clamped to the list) */
export function moveItem<T>(items: T[], from: number, to: number): T[] {
  const out = [...items];
  if (from < 0 || from >= out.length) return out;
  const [item] = out.splice(from, 1);
  out.splice(Math.max(0, Math.min(to, out.length)), 0, item);
  return out;
}

/**
 * Where a song dragged from index `from` lands when dropped on the line after song `after`
 * (-1: before the first song), counted as moveItem counts: in the list without the song
 */
export function dropIndex(from: number, after: number): number {
  const insertAt = after + 1;
  return insertAt > from ? insertAt - 1 : insertAt;
}
