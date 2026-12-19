// Dell Digital Jukebox Manager - calls into the Rust side of the desktop app (Tauri)
import type { TagEdit } from './tagCleanup';
import type { BackupStatus, DebugInfo, DeviceStatus, DriverStatus, LcdDisplayState, Playlist, ScanResult, Track, UploadStatus } from './utils';

type Invoke = (command: string, args?: Record<string, unknown>) => Promise<any>;

export const NOT_IN_APP = 'This page only works inside the Dell Digital Jukebox Manager app (run it with "npm run tauri dev").';

/** The app's invoke function, or null when the page is opened in a plain browser */
export function findInvoke(): Invoke | null {
  const tauri = (globalThis as any).window?.__TAURI__;
  return typeof tauri?.core?.invoke === 'function' ? tauri.core.invoke : null;
}

export class BackendBridge {
  private readonly invokeFn: Invoke | null;

  /** `invoke` stands in for the app's in tests */
  constructor(invoke?: Invoke) {
    this.invokeFn = invoke ?? findInvoke();
  }

  /** False when the page isn't running inside the app */
  get available(): boolean {
    return this.invokeFn !== null;
  }

  private call<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
    if (!this.invokeFn) return Promise.reject(new Error(NOT_IN_APP));
    return this.invokeFn(command, args);
  }

  getDeviceStatus(): Promise<DeviceStatus> {
    return this.call('get_device_status');
  }

  getTracks(): Promise<Track[]> {
    return this.call('get_tracks');
  }

  deleteTrack(id: number): Promise<void> {
    return this.call('delete_track_file', { trackId: id });
  }

  /** Change a song's title, artist or album; resolves to the song as changed */
  updateTrackTags(id: number, edit: TagEdit): Promise<Track> {
    return this.call('update_track_tags', { trackId: id, edit });
  }

  setOwnerName(newOwner: string): Promise<void> {
    return this.call('set_device_owner', { ownerName: newOwner });
  }

  getPlaylists(): Promise<Playlist[]> {
    return this.call('get_playlists');
  }

  createPlaylist(name: string, trackIds: number[]): Promise<Playlist> {
    return this.call('create_new_playlist', { name, trackIds });
  }

  /** Replace a playlist's songs; resolves to the playlist, whose ID changes on the player */
  setPlaylistTracks(id: number, trackIds: number[]): Promise<Playlist> {
    return this.call('set_playlist_tracks', { id, trackIds });
  }

  /** Rename a playlist and/or set its songs in order; resolves to the playlist, whose ID changes
   * on the player if its songs did */
  editPlaylist(id: number, name: string, trackIds: number[]): Promise<Playlist> {
    return this.call('edit_playlist', { id, name, trackIds });
  }

  deletePlaylist(id: number): Promise<void> {
    return this.call('delete_playlist_by_id', { id });
  }

  getLcdDisplay(): Promise<LcdDisplayState> {
    return this.call('get_lcd_display');
  }

  controlLcd(action: string, param?: string): Promise<LcdDisplayState> {
    return this.call('control_lcd', { action, param });
  }

  getUdevRules(): Promise<string> {
    return this.call('generate_udev_rules');
  }

  checkDriverStatus(): Promise<DriverStatus> {
    return this.call('check_driver_status');
  }

  installDriver(): Promise<string> {
    return this.call('install_system_driver');
  }

  /** Grow the window so `contentHeight` (CSS pixels) fits, as far as the screen allows */
  fitWindowToContent(contentHeight: number): Promise<void> {
    return this.call('fit_window_to_content', { contentHeight });
  }

  getAppVersion(): Promise<string> {
    return this.call('get_app_version');
  }

  /** Open the latest release's page on GitHub in the web browser */
  openReleasesPage(): Promise<void> {
    return this.call('open_releases_page');
  }

  getDebugInfo(): Promise<DebugInfo> {
    return this.call('get_debug_info');
  }

  /** Copy a track off the connected Dell DJ; resolves to the audio file's bytes */
  getTrackAudio(trackId: number): Promise<ArrayBuffer> {
    return this.call('get_track_audio', { trackId });
  }

  /** Percent (0-100) of the current track copy */
  getTrackAudioProgress(): Promise<number> {
    return this.call('get_track_audio_progress');
  }

  // ---------- Copying songs from the player to the computer ----------

  defaultBackupFolder(): Promise<string> {
    return this.call('default_backup_folder');
  }

  /** Opens the system folder picker; resolves null if cancelled */
  pickFolder(start?: string): Promise<string | null> {
    return this.call('pick_folder', { start: start || null });
  }

  startBackup(trackIds: number[], dest: string, exportPlaylists: boolean): Promise<void> {
    return this.call('start_backup', { trackIds, dest, exportPlaylists });
  }

  getBackupStatus(): Promise<BackupStatus> {
    return this.call('get_backup_status');
  }

  cancelBackup(): Promise<void> {
    return this.call('cancel_backup');
  }

  openFolder(path: string): Promise<void> {
    return this.call('open_folder', { path });
  }

  // ---------- Adding songs from the computer to the player ----------

  /** Opens the system file picker for songs; resolves to the files chosen (empty if cancelled) */
  pickSongFiles(): Promise<string[]> {
    return this.call('pick_song_files');
  }

  /** Opens the system folder picker; resolves to the folders chosen (empty if cancelled) */
  pickSongFolders(): Promise<string[]> {
    return this.call('pick_song_folders');
  }

  /** The songs in the given files and folders (folders include their subfolders) */
  scanSongs(paths: string[]): Promise<ScanResult> {
    return this.call('scan_songs', { paths });
  }

  /** Send songs to the player, converting ones it can't play to MP3 at `bitrate` kbps */
  startUpload(paths: string[], bitrate: number): Promise<void> {
    return this.call('start_upload', { paths, bitrate });
  }

  getUploadStatus(): Promise<UploadStatus> {
    return this.call('get_upload_status');
  }

  /** The songs the last run added, as the player lists them */
  getUploadedTracks(): Promise<Track[]> {
    return this.call('get_uploaded_tracks');
  }

  cancelUpload(): Promise<void> {
    return this.call('cancel_upload');
  }
}
