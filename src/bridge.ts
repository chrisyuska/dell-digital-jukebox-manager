// Dell Digital Jukebox Manager - Backend Bridge
import type { BackupStatus, DeviceStatus, DriverStatus, LcdDisplayState, Playlist, Track } from './utils';

export class BackendBridge {
  public isTauri: boolean;

  constructor(forceTauri?: boolean) {
    if (typeof forceTauri === 'boolean') {
      this.isTauri = forceTauri;
    } else {
      this.isTauri = typeof (globalThis as any).window !== 'undefined' && typeof (globalThis as any).window.__TAURI__ !== 'undefined';
    }
  }

  async getDeviceStatus(): Promise<DeviceStatus> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('get_device_status', {});
    }
    const res = await fetch('/api/status');
    return res.json();
  }

  async getTracks(): Promise<Track[]> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('get_tracks', {});
    }
    const res = await fetch('/api/tracks');
    return res.json();
  }

  async deleteTrack(id: number): Promise<void> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('delete_track_file', { trackId: id });
    }
    await fetch(`/api/tracks/${id}`, { method: 'DELETE' });
  }

  async uploadVirtualTrack(track: Partial<Track>): Promise<Track> {
    const res = await fetch('/api/tracks/upload', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(track),
    });
    return res.json();
  }

  async setOwnerName(newOwner: string): Promise<void> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('set_device_owner', { ownerName: newOwner });
    }
    await fetch('/api/owner', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ owner_name: newOwner }),
    });
  }

  async getPlaylists(): Promise<Playlist[]> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('get_playlists', {});
    }
    const res = await fetch('/api/playlists');
    return res.json();
  }

  async createPlaylist(name: string, trackIds: number[]): Promise<Playlist> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('create_new_playlist', { name, trackIds });
    }
    const res = await fetch('/api/playlists', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ name, track_ids: trackIds }),
    });
    return res.json();
  }

  async deletePlaylist(id: number): Promise<void> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('delete_playlist_by_id', { id });
    }
    await fetch(`/api/playlists/${id}`, { method: 'DELETE' });
  }

  async getLcdDisplay(): Promise<LcdDisplayState> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('get_lcd_display', {});
    }
    const res = await fetch('/api/lcd');
    return res.json();
  }

  async controlLcd(action: string, param?: string): Promise<LcdDisplayState> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('control_lcd', { action, param });
    }
    const res = await fetch('/api/lcd/control', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ action, param }),
    });
    return res.json();
  }

  async getUdevRules(): Promise<string> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('generate_udev_rules', {});
    }
    const res = await fetch('/api/udev');
    return res.text();
  }

  async checkDriverStatus(): Promise<DriverStatus> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('check_driver_status', {});
    }
    const res = await fetch('/api/driver/status');
    return res.json();
  }

  async installDriver(): Promise<string> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('install_system_driver', {});
    }
    const res = await fetch('/api/driver/install', { method: 'POST' });
    const data = await res.json();
    return data.message || 'Driver install command executed';
  }

  async getDebugInfo(): Promise<{ hardware_connected: boolean; has_system_libnjb: boolean; logs: string[] }> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('get_debug_info', {});
    }
    const res = await fetch('/api/debug');
    return res.json();
  }

  /** Copy a track off the connected Dell DJ; resolves to the audio file's bytes (desktop app only) */
  async getTrackAudio(trackId: number): Promise<ArrayBuffer> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('get_track_audio', { trackId });
    }
    throw new Error('Playing device tracks needs the desktop app');
  }

  // ---------- Copying songs from the player to the computer (desktop app only) ----------

  async defaultBackupFolder(): Promise<string> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('default_backup_folder', {});
    }
    return '';
  }

  /** Opens the system folder picker; resolves null if cancelled */
  async pickFolder(start?: string): Promise<string | null> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('pick_folder', { start: start || null });
    }
    return null;
  }

  async startBackup(trackIds: number[], dest: string, exportPlaylists: boolean): Promise<void> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('start_backup', { trackIds, dest, exportPlaylists });
    }
    throw new Error('Copying songs needs the desktop app');
  }

  async getBackupStatus(): Promise<BackupStatus | null> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('get_backup_status', {});
    }
    return null;
  }

  async cancelBackup(): Promise<void> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('cancel_backup', {});
    }
  }

  async openFolder(path: string): Promise<void> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('open_folder', { path });
    }
  }

  /** Percent (0-100) of the current track copy */
  async getTrackAudioProgress(): Promise<number> {
    if (this.isTauri) {
      return (globalThis as any).window.__TAURI__.core.invoke('get_track_audio_progress', {});
    }
    return 0;
  }
}
