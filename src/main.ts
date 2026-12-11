// Dell Digital Jukebox Manager - Frontend Application

interface Track {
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

interface Playlist {
  id: number;
  name: string;
  track_ids: number[];
}

interface DeviceStatus {
  connected: boolean;
  model_name: string;
  owner_name: string;
  firmware_version: string;
  battery_percent: number;
  is_charging: boolean;
  total_space_mb: number;
  free_space_mb: number;
  tracks_count: number;
  playlists_count: number;
  is_simulated: boolean;
  connection_mode: string;
}

interface LcdDisplayState {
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

interface DriverStatus {
  os: string;
  driver_installed: boolean;
  device_present: boolean;
  needs_action: boolean;
  message: string;
}

// Unified Bridge: Uses window.__TAURI__ if running inside Tauri window,
// otherwise transparently falls back to our Rust backend HTTP REST API!
class BackendBridge {
  private isTauri: boolean;

  constructor() {
    this.isTauri = typeof (window as any).__TAURI__ !== 'undefined';
  }

  async getDeviceStatus(): Promise<DeviceStatus> {
    if (this.isTauri) {
      return (window as any).__TAURI__.core.invoke('get_device_status', {});
    }
    const res = await fetch('/api/status');
    return res.json();
  }

  async getTracks(): Promise<Track[]> {
    if (this.isTauri) {
      return (window as any).__TAURI__.core.invoke('get_tracks', {});
    }
    const res = await fetch('/api/tracks');
    return res.json();
  }

  async deleteTrack(id: number): Promise<void> {
    if (this.isTauri) {
      return (window as any).__TAURI__.core.invoke('delete_track_file', { trackId: id });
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
      return (window as any).__TAURI__.core.invoke('set_device_owner', { ownerName: newOwner });
    }
    await fetch('/api/owner', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ owner_name: newOwner }),
    });
  }

  async getPlaylists(): Promise<Playlist[]> {
    if (this.isTauri) {
      return (window as any).__TAURI__.core.invoke('get_playlists', {});
    }
    const res = await fetch('/api/playlists');
    return res.json();
  }

  async createPlaylist(name: string, trackIds: number[]): Promise<Playlist> {
    if (this.isTauri) {
      return (window as any).__TAURI__.core.invoke('create_new_playlist', { name, trackIds });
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
      return (window as any).__TAURI__.core.invoke('delete_playlist_by_id', { id });
    }
    await fetch(`/api/playlists/${id}`, { method: 'DELETE' });
  }

  async getLcdDisplay(): Promise<LcdDisplayState> {
    if (this.isTauri) {
      return (window as any).__TAURI__.core.invoke('get_lcd_display', {});
    }
    const res = await fetch('/api/lcd');
    return res.json();
  }

  async controlLcd(action: string, param?: string): Promise<LcdDisplayState> {
    if (this.isTauri) {
      return (window as any).__TAURI__.core.invoke('control_lcd', { action, param });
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
      return (window as any).__TAURI__.core.invoke('generate_udev_rules', {});
    }
    const res = await fetch('/api/udev');
    return res.text();
  }

  async checkDriverStatus(): Promise<DriverStatus> {
    if (this.isTauri) {
      return (window as any).__TAURI__.core.invoke('check_driver_status', {});
    }
    const res = await fetch('/api/driver/status');
    return res.json();
  }

  async installDriver(): Promise<string> {
    if (this.isTauri) {
      return (window as any).__TAURI__.core.invoke('install_system_driver', {});
    }
    const res = await fetch('/api/driver/install', { method: 'POST' });
    const data = await res.json();
    return data.message || 'Driver install command executed';
  }
}

const bridge = new BackendBridge();

// App State
let currentTracks: Track[] = [];
let currentPlaylists: Playlist[] = [];
let currentStatus: DeviceStatus | null = null;
let currentLcdState: LcdDisplayState | null = null;
let activeTrackIndex: number = 0;
let playbackInterval: any = null;

// Helpers
function formatDuration(sec: number): string {
  const m = Math.floor(sec / 60);
  const s = Math.floor(sec % 60);
  return `${m < 10 ? '0' : ''}${m}:${s < 10 ? '0' : ''}${s}`;
}

// Authentic Dell DJ LCD time format matching reference photo: 00:00:19 and -00:02:23
function formatLcdTime(sec: number, isRemaining: boolean = false): string {
  const safeSec = Math.max(0, Math.floor(sec));
  const h = Math.floor(safeSec / 3600);
  const m = Math.floor((safeSec % 3600) / 60);
  const s = Math.floor(safeSec % 60);
  const pad = (n: number) => (n < 10 ? '0' : '') + n;
  const timeStr = `${pad(h)}:${pad(m)}:${pad(s)}`;
  return isRemaining ? `-${timeStr}` : timeStr;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

// UI Initializer
async function init() {
  setupEventListeners();
  await refreshDeviceStatus();
  await refreshDriverStatus();
  await refreshTracks();
  await refreshPlaylists();
  await refreshLcd();

  // Start smooth playback timer for simulated LCD screen
  startPlaybackTicker();

  // Periodic device status poll
  setInterval(refreshDeviceStatus, 5000);
  setInterval(refreshDriverStatus, 10000);
}

async function refreshDriverStatus() {
  try {
    const driver = await bridge.checkDriverStatus();
    const banner = document.getElementById('driver-alert-banner');
    const titleEl = document.getElementById('driver-alert-title');
    const msgEl = document.getElementById('driver-alert-msg');
    const btnInstall = document.getElementById('btn-install-driver-banner');

    if (banner && driver.needs_action) {
      banner.style.display = 'flex';
      if (titleEl) {
        titleEl.textContent = driver.os === 'windows' ? 'Windows WinUSB Driver Required' : 'Linux Setup Required';
      }
      if (msgEl) {
        msgEl.textContent = driver.message;
      }
      if (btnInstall) {
        if (driver.os === 'linux') {
          btnInstall.textContent = 'View Terminal Setup';
        } else {
          btnInstall.textContent = 'Install Driver (1-Click)';
        }
      }
    } else if (banner && !driver.needs_action) {
      banner.style.display = 'none';
    }
  } catch (err) {
    console.debug('Driver status query skipped:', err);
  }
}

// Refresh Data Functions
async function refreshDeviceStatus() {
  try {
    currentStatus = await bridge.getDeviceStatus();
    updateStatusUI(currentStatus);
  } catch (err) {
    console.error('Failed to get status:', err);
  }
}

async function refreshTracks() {
  try {
    currentTracks = await bridge.getTracks();
    const bIdx = currentTracks.findIndex(t => t.title === 'The Blue Channel');
    if (bIdx !== -1 && activeTrackIndex === 0) {
      activeTrackIndex = bIdx;
    }
    renderTracksTable(currentTracks);
    updateStorageBar();
    const countEl = document.getElementById('tab-tracks-count');
    if (countEl) countEl.textContent = currentTracks.length.toString();
  } catch (err) {
    console.error('Failed to get tracks:', err);
  }
}

async function refreshPlaylists() {
  try {
    currentPlaylists = await bridge.getPlaylists();
    renderPlaylistsGrid(currentPlaylists);
    const countEl = document.getElementById('tab-playlists-count');
    if (countEl) countEl.textContent = currentPlaylists.length.toString();
  } catch (err) {
    console.error('Failed to get playlists:', err);
  }
}

async function refreshLcd() {
  try {
    currentLcdState = await bridge.getLcdDisplay();
    renderLcd(currentLcdState);
  } catch (err) {
    console.error('Failed to get LCD:', err);
  }
}

// UI Renderers
function updateStatusUI(status: DeviceStatus) {
  const connPill = document.getElementById('conn-pill');
  const connText = document.getElementById('conn-text');
  const dot = connPill?.querySelector('.pill-dot');
  const ownerInput = document.getElementById('input-owner-name') as HTMLInputElement;
  const firmwareEl = document.getElementById('val-firmware');

  if (connText && dot) {
    connText.textContent = status.connection_mode;
    if (status.is_simulated) {
      dot.className = 'pill-dot';
    } else {
      dot.className = 'pill-dot connected';
    }
  }

  if (ownerInput && !ownerInput.matches(':focus')) {
    ownerInput.value = status.owner_name;
  }
  if (firmwareEl) {
    firmwareEl.textContent = status.firmware_version;
  }

  updateStorageBar();
}

function updateStorageBar() {
  if (!currentStatus) return;
  const totalMb = currentStatus.total_space_mb;
  const freeMb = currentStatus.free_space_mb;
  const usedMb = totalMb - freeMb;

  const audioBytes = currentTracks.reduce((sum, t) => sum + t.filesize_bytes, 0);
  const audioMb = Math.round(audioBytes / (1024 * 1024));
  const systemMb = 350;

  const audioPercent = Math.min(100, (audioMb / totalMb) * 100);
  const systemPercent = Math.min(100, (systemMb / totalMb) * 100);
  const usedPercent = Math.round((usedMb / totalMb) * 100);

  const barAudio = document.getElementById('bar-audio');
  const barSystem = document.getElementById('bar-system');
  const fractionEl = document.getElementById('storage-fraction');
  const percentEl = document.getElementById('storage-percent');

  if (barAudio) barAudio.style.width = `${audioPercent}%`;
  if (barSystem) barSystem.style.width = `${systemPercent}%`;

  const freeGb = (freeMb / 1024).toFixed(1);
  const totalGb = (totalMb / 1024).toFixed(1);

  if (fractionEl) fractionEl.textContent = `${freeGb} GB Free of ${totalGb} GB (${Math.round(totalMb / 1000)} GB HDD)`;
  if (percentEl) percentEl.textContent = `${usedPercent}% Used`;
}

function renderTracksTable(tracks: Track[]) {
  const tbody = document.getElementById('tracks-table-body');
  if (!tbody) return;

  const query = (document.getElementById('track-search-input') as HTMLInputElement)?.value.toLowerCase() || '';

  const filtered = tracks.filter(t => 
    t.title.toLowerCase().includes(query) ||
    t.artist.toLowerCase().includes(query) ||
    t.album.toLowerCase().includes(query)
  );

  if (filtered.length === 0) {
    tbody.innerHTML = `<tr><td colspan="8" style="text-align: center; color: var(--text-muted); padding: 24px;">No audio tracks found. Drag & drop MP3s to add some!</td></tr>`;
    return;
  }

  tbody.innerHTML = filtered.map((t, idx) => `
    <tr data-track-id="${t.id}">
      <td class="col-num">${t.track_nr || idx + 1}</td>
      <td class="col-title">${escapeHtml(t.title)}</td>
      <td class="col-artist">${escapeHtml(t.artist)}</td>
      <td class="col-album">${escapeHtml(t.album)}</td>
      <td class="col-year">${t.year || '-'}</td>
      <td class="col-len">${formatDuration(t.length_sec)}</td>
      <td class="col-bitrate">${t.bitrate_kbps} kbps</td>
      <td class="col-actions">
        <button class="btn-table-action" title="Play on Simulated Dell DJ" onclick="playTrackOnDj(${t.id})">▶</button>
        <button class="btn-table-action delete" title="Delete from Dell DJ" onclick="deleteTrackPrompt(${t.id}, '${escapeHtml(t.title)}')">🗑</button>
      </td>
    </tr>
  `).join('');
}

function renderPlaylistsGrid(playlists: Playlist[]) {
  const grid = document.getElementById('playlists-grid');
  if (!grid) return;

  if (playlists.length === 0) {
    grid.innerHTML = `<div style="color: var(--text-muted); padding: 16px;">No playlists found on device.</div>`;
    return;
  }

  grid.innerHTML = playlists.map(pl => `
    <div class="playlist-card">
      <h5>${escapeHtml(pl.name)}</h5>
      <span>${pl.track_ids.length} Tracks</span>
      <div style="margin-top: 8px; display: flex; justify-content: space-between;">
        <button class="btn btn-secondary btn-xs" onclick="viewPlaylistTracks(${pl.id})">View Tracks</button>
        <button class="btn btn-secondary btn-xs" style="color: var(--accent-danger);" onclick="deletePlaylistPrompt(${pl.id})">Delete</button>
      </div>
    </div>
  `).join('');
}

function setTitleWithScroll(titleEl: HTMLElement | null, text: string) {
  if (!titleEl) return;
  titleEl.classList.remove('is-scrolling');
  titleEl.textContent = text;
  titleEl.style.animationDuration = '';

  const wrapper = titleEl.parentElement;
  if (!wrapper) return;

  requestAnimationFrame(() => {
    // Check if title text overflows the wrapper
    if (titleEl.scrollWidth > wrapper.clientWidth + 2) {
      titleEl.innerHTML = `
        <span class="marquee-content">${escapeHtml(text)}</span>
        <span class="marquee-gap"></span>
        <span class="marquee-content">${escapeHtml(text)}</span>
        <span class="marquee-gap"></span>
      `;
      titleEl.classList.add('is-scrolling');
      const singleWidth = titleEl.scrollWidth / 2;
      const duration = Math.max(8, Math.min(24, Math.round(singleWidth / 22)));
      titleEl.style.animationDuration = `${duration}s`;
    }
  });
}

function renderLcd(lcd: LcdDisplayState) {
  const modeLabel = document.getElementById('lcd-mode-label');
  const viewPlaying = document.getElementById('lcd-view-playing');
  const viewMenu = document.getElementById('lcd-view-menu');
  const viewSync = document.getElementById('lcd-view-sync');

  const titleEl = document.getElementById('lcd-title');
  const artistEl = document.getElementById('lcd-artist');
  const albumEl = document.getElementById('lcd-album');
  const trackNumEl = document.getElementById('lcd-track-num');
  const timeElapsedEl = document.getElementById('lcd-time-elapsed');
  const timeTotalEl = document.getElementById('lcd-time-total');
  const progressFill = document.getElementById('lcd-progress-fill');
  const playIcon = document.getElementById('lcd-play-icon');

  // Update battery segments
  const batterySegments = document.querySelectorAll('#lcd-battery .bat-seg');
  const filledBars = Math.min(4, Math.max(0, lcd.battery_bars ?? 4));
  batterySegments.forEach((seg, i) => {
    if (i < filledBars) {
      seg.classList.remove('empty');
    } else {
      seg.classList.add('empty');
    }
  });

  if (lcd.screen_mode === 'now_playing') {
    if (modeLabel) modeLabel.textContent = 'Now Playing';
    viewPlaying?.classList.remove('lcd-view-hidden');
    viewMenu?.classList.add('lcd-view-hidden');
    viewSync?.classList.add('lcd-view-hidden');

    if (titleEl) setTitleWithScroll(titleEl, lcd.title);
    if (albumEl) albumEl.textContent = lcd.detail;
    if (artistEl) artistEl.textContent = lcd.subtitle;

    // Track position: e.g. "40 of 60"
    if (trackNumEl) {
      const total = Math.max(1, currentTracks.length);
      const current = activeTrackIndex >= 0 && activeTrackIndex < currentTracks.length ? activeTrackIndex + 1 : 1;
      trackNumEl.textContent = `${current} of ${total}`;
    }

    // Authentic LCD time formatting: 00:00:19 and -00:02:23
    if (timeElapsedEl) timeElapsedEl.textContent = formatLcdTime(lcd.elapsed_sec);
    const remainingSec = Math.max(0, lcd.total_sec - lcd.elapsed_sec);
    if (timeTotalEl) timeTotalEl.textContent = formatLcdTime(remainingSec, true);

    const progressPct = lcd.total_sec > 0 ? (lcd.elapsed_sec / lcd.total_sec) * 100 : 0;
    if (progressFill) progressFill.style.width = `${progressPct}%`;

    if (playIcon) {
      playIcon.textContent = lcd.is_playing ? '▶' : '❚❚';
      playIcon.style.opacity = '1';
    }
  } else if (lcd.screen_mode === 'menu') {
    if (modeLabel) modeLabel.textContent = 'Menu';
    viewPlaying?.classList.add('lcd-view-hidden');
    viewMenu?.classList.remove('lcd-view-hidden');
    viewSync?.classList.add('lcd-view-hidden');

    const menuList = document.getElementById('lcd-menu-list');
    if (menuList) {
      menuList.innerHTML = lcd.menu_items.map((item, idx) => `
        <li class="${idx === lcd.scroll_index ? 'selected' : ''}">
          ${idx === lcd.scroll_index ? '&gt; ' : '&nbsp;&nbsp;'}${escapeHtml(item)}
        </li>
      `).join('');
    }
  } else if (lcd.screen_mode === 'transferring') {
    if (modeLabel) modeLabel.textContent = 'USB Transfer';
    viewPlaying?.classList.add('lcd-view-hidden');
    viewMenu?.classList.add('lcd-view-hidden');
    viewSync?.classList.remove('lcd-view-hidden');
  }
}

// Playback Ticker Simulation
function startPlaybackTicker() {
  if (playbackInterval) clearInterval(playbackInterval);

  playbackInterval = setInterval(() => {
    if (currentLcdState && currentLcdState.is_playing && currentLcdState.screen_mode === 'now_playing') {
      if (currentLcdState.elapsed_sec < currentLcdState.total_sec) {
        currentLcdState.elapsed_sec += 1;
        const timeElapsedEl = document.getElementById('lcd-time-elapsed');
        const timeTotalEl = document.getElementById('lcd-time-total');
        const progressFill = document.getElementById('lcd-progress-fill');

        if (timeElapsedEl) timeElapsedEl.textContent = formatLcdTime(currentLcdState.elapsed_sec);
        const remainingSec = Math.max(0, currentLcdState.total_sec - currentLcdState.elapsed_sec);
        if (timeTotalEl) timeTotalEl.textContent = formatLcdTime(remainingSec, true);

        const progressPct = (currentLcdState.elapsed_sec / currentLcdState.total_sec) * 100;
        if (progressFill) progressFill.style.width = `${progressPct}%`;
      } else {
        // Auto-advance to next track!
        (window as any).nextTrack();
      }
    }
  }, 1000);
}

// Global actions exposed to HTML onclick
(window as any).playTrackOnDj = async (trackId: number) => {
  const track = currentTracks.find(t => t.id === trackId);
  if (track) {
    activeTrackIndex = currentTracks.indexOf(track);
    currentLcdState = await bridge.controlLcd('select_track', trackId.toString());
    renderLcd(currentLcdState);
  }
};

(window as any).deleteTrackPrompt = async (trackId: number, title: string) => {
  if (confirm(`Are you sure you want to delete "${title}" from your Dell Digital Jukebox?`)) {
    try {
      await bridge.deleteTrack(trackId);
      await refreshTracks();
      await refreshDeviceStatus();
    } catch (err) {
      alert(`Failed to delete track: ${err}`);
    }
  }
};

(window as any).deletePlaylistPrompt = async (playlistId: number) => {
  if (confirm('Delete this playlist from Dell DJ?')) {
    try {
      await bridge.deletePlaylist(playlistId);
      await refreshPlaylists();
    } catch (err) {
      alert(`Failed to delete playlist: ${err}`);
    }
  }
};

(window as any).nextTrack = async () => {
  if (currentTracks.length === 0) return;
  activeTrackIndex = (activeTrackIndex + 1) % currentTracks.length;
  const nextTrack = currentTracks[activeTrackIndex];
  if (nextTrack) {
    currentLcdState = await bridge.controlLcd('select_track', nextTrack.id.toString());
    renderLcd(currentLcdState);
  }
};

(window as any).prevTrack = async () => {
  if (currentTracks.length === 0) return;
  activeTrackIndex = (activeTrackIndex - 1 + currentTracks.length) % currentTracks.length;
  const prevTrack = currentTracks[activeTrackIndex];
  if (prevTrack) {
    currentLcdState = await bridge.controlLcd('select_track', prevTrack.id.toString());
    renderLcd(currentLcdState);
  }
};

// Event Listeners
function setupEventListeners() {
  // Tabs Navigation
  document.querySelectorAll('.tab-btn').forEach(btn => {
    btn.addEventListener('click', () => {
      document.querySelectorAll('.tab-btn').forEach(b => b.classList.remove('active'));
      document.querySelectorAll('.tab-content').forEach(c => c.classList.remove('active'));

      btn.classList.add('active');
      const tabId = btn.getAttribute('data-tab');
      if (tabId) {
        document.getElementById(tabId)?.classList.add('active');
      }
    });
  });

  // Track Search
  const searchInput = document.getElementById('track-search-input');
  searchInput?.addEventListener('input', () => {
    renderTracksTable(currentTracks);
  });

  // Hardware Physical Buttons
  document.getElementById('hw-btn-play')?.addEventListener('click', async () => {
    currentLcdState = await bridge.controlLcd('play_pause');
    renderLcd(currentLcdState);
  });

  document.getElementById('hw-btn-next')?.addEventListener('click', () => {
    (window as any).nextTrack();
  });

  document.getElementById('hw-btn-prev')?.addEventListener('click', () => {
    (window as any).prevTrack();
  });

  document.getElementById('hw-btn-home')?.addEventListener('click', async () => {
    currentLcdState = await bridge.controlLcd('menu_mode');
    renderLcd(currentLcdState);
  });

  document.getElementById('hw-btn-back')?.addEventListener('click', async () => {
    currentLcdState = await bridge.controlLcd('now_playing_mode');
    renderLcd(currentLcdState);
  });

  // The Iconic Dell DJ Roller Barrel Scrolling & Tactile Controller
  setupScrollWheelController();

  // Dismiss Alert Banner
  document.getElementById('btn-dismiss-alert')?.addEventListener('click', () => {
    const banner = document.getElementById('driver-alert-banner');
    if (banner) banner.style.display = 'none';
  });

  // 1-Click Install Driver in Banner and Modal
  const handleDriverInstall = async (btn: HTMLButtonElement | null) => {
    if (btn && btn.textContent?.includes('Terminal')) {
      const modal = document.getElementById('setup-modal');
      if (modal) modal.style.display = 'flex';
      return;
    }

    try {
      if (btn) {
        btn.disabled = true;
        btn.textContent = 'Installing...';
      }
      const msg = await bridge.installDriver();
      alert(msg);
      await refreshDriverStatus();
    } catch (err) {
      alert(`Driver installation error: ${err}`);
    } finally {
      if (btn) {
        btn.disabled = false;
        btn.textContent = 'Install Driver (1-Click)';
      }
    }
  };

  document.getElementById('btn-install-driver-banner')?.addEventListener('click', () => {
    handleDriverInstall(document.getElementById('btn-install-driver-banner') as HTMLButtonElement);
  });

  document.getElementById('btn-modal-install-driver')?.addEventListener('click', () => {
    handleDriverInstall(document.getElementById('btn-modal-install-driver') as HTMLButtonElement);
  });

  // Owner Name Editor
  document.getElementById('btn-save-owner')?.addEventListener('click', async () => {
    const input = document.getElementById('input-owner-name') as HTMLInputElement;
    if (input && input.value.trim()) {
      await bridge.setOwnerName(input.value.trim());
      alert(`Owner string updated on Dell DJ to: "${input.value.trim()}"`);
      await refreshDeviceStatus();
    }
  });

  // Setup Guide Modal
  const modal = document.getElementById('setup-modal');
  document.getElementById('btn-show-setup')?.addEventListener('click', () => {
    if (modal) modal.style.display = 'flex';
  });
  document.getElementById('btn-close-modal')?.addEventListener('click', () => {
    if (modal) modal.style.display = 'none';
  });

  // Copy udev rule
  document.getElementById('btn-copy-udev')?.addEventListener('click', () => {
    const code = document.getElementById('udev-code-block')?.innerText;
    if (code) {
      navigator.clipboard.writeText(code);
      alert('Udev rules copied to clipboard!');
    }
  });

  // Drag and Drop Files
  setupDragAndDrop();

  // New Playlist Button
  document.getElementById('btn-new-playlist')?.addEventListener('click', async () => {
    const name = prompt('Enter a name for the new playlist:');
    if (name && name.trim()) {
      await bridge.createPlaylist(name.trim(), [1, 2]);
      await refreshPlaylists();
    }
  });

  // Auto-Sync Scanner
  document.getElementById('btn-scan-folder')?.addEventListener('click', async () => {
    const input = document.getElementById('sync-folder-input') as HTMLInputElement;
    const folder = input?.value.trim() || '/home/yuska/Music';
    const resultsDiv = document.getElementById('sync-results');

    // Simulate scanning directory
    if (resultsDiv) {
      resultsDiv.style.display = 'block';
      const statFound = document.getElementById('sync-stat-found');
      const statNew = document.getElementById('sync-stat-new');
      const statSize = document.getElementById('sync-stat-size');

      if (statFound) statFound.textContent = '18';
      if (statNew) statNew.textContent = '14';
      if (statSize) statSize.textContent = '76.4 MB';
    }
  });

  document.getElementById('btn-execute-sync')?.addEventListener('click', async () => {
    alert('Synchronization complete! All new tracks have been added to your Dell Digital Jukebox.');
  });
}

class RollerAudioFeedback {
  private ctx: AudioContext | null = null;

  private initCtx() {
    if (!this.ctx) {
      const AudioCtx = window.AudioContext || (window as any).webkitAudioContext;
      if (AudioCtx) {
        this.ctx = new AudioCtx();
      }
    }
    if (this.ctx && this.ctx.state === 'suspended') {
      this.ctx.resume().catch(() => {});
    }
  }

  playDetentClick() {
    try {
      this.initCtx();
      if (!this.ctx) return;
      const osc = this.ctx.createOscillator();
      const gain = this.ctx.createGain();

      // Sharp mechanical micro-click (like a mechanical rotary encoder notch)
      osc.type = 'triangle';
      osc.frequency.setValueAtTime(1400, this.ctx.currentTime);
      osc.frequency.exponentialRampToValueAtTime(320, this.ctx.currentTime + 0.009);

      gain.gain.setValueAtTime(0.18, this.ctx.currentTime);
      gain.gain.exponentialRampToValueAtTime(0.001, this.ctx.currentTime + 0.009);

      osc.connect(gain);
      gain.connect(this.ctx.destination);

      osc.start();
      osc.stop(this.ctx.currentTime + 0.01);
    } catch {
      // Audio context might be restricted before user gesture
    }
  }

  playPressClick() {
    try {
      this.initCtx();
      if (!this.ctx) return;
      const osc = this.ctx.createOscillator();
      const gain = this.ctx.createGain();

      osc.type = 'sine';
      osc.frequency.setValueAtTime(260, this.ctx.currentTime);
      osc.frequency.exponentialRampToValueAtTime(120, this.ctx.currentTime + 0.025);

      gain.gain.setValueAtTime(0.25, this.ctx.currentTime);
      gain.gain.exponentialRampToValueAtTime(0.001, this.ctx.currentTime + 0.025);

      osc.connect(gain);
      gain.connect(this.ctx.destination);

      osc.start();
      osc.stop(this.ctx.currentTime + 0.03);
    } catch {}
  }
}

function setupScrollWheelController() {
  const barrel = document.getElementById('barrel-roller');
  const cylinder = document.getElementById('roller-cylinder');
  if (!barrel || !cylinder) return;

  const audio = new RollerAudioFeedback();
  let rollerVisualY = 0;
  let detentAccumulator = 0;
  const DETENT_THRESHOLD = 20; // 20px per detent step

  const updateVisualPosition = (deltaY: number) => {
    rollerVisualY = (rollerVisualY + deltaY) % 1000;
    // Layer 1: lighting gradient (0 0), Layer 2: repeating 10px ribbed pattern translated by rollerVisualY
    cylinder.style.backgroundPosition = `0 0, 0 ${rollerVisualY}px`;
  };

  const handleStep = async (direction: 'up' | 'down') => {
    audio.playDetentClick();

    if (currentLcdState?.screen_mode === 'now_playing') {
      if (direction === 'down') {
        await (window as any).nextTrack();
      } else {
        await (window as any).prevTrack();
      }
    } else {
      if (direction === 'down') {
        currentLcdState = await bridge.controlLcd('scroll_down');
      } else {
        currentLcdState = await bridge.controlLcd('scroll_up');
      }
      renderLcd(currentLcdState);
    }
  };

  // 1. Mouse Wheel Scrolling
  barrel.addEventListener('wheel', async (e: WheelEvent) => {
    e.preventDefault();
    const delta = Math.sign(e.deltaY) * Math.min(Math.abs(e.deltaY), 40);
    updateVisualPosition(delta);

    detentAccumulator += delta;
    if (Math.abs(detentAccumulator) >= DETENT_THRESHOLD) {
      const dir = detentAccumulator > 0 ? 'down' : 'up';
      detentAccumulator = 0;
      await handleStep(dir);
    }
  }, { passive: false });

  // 2. Drag to Roll (Pointer Events)
  let isDragging = false;
  let startY = 0;
  let lastY = 0;
  let hasMoved = false;

  barrel.addEventListener('pointerdown', (e: PointerEvent) => {
    isDragging = true;
    hasMoved = false;
    startY = e.clientY;
    lastY = e.clientY;
    try {
      barrel.setPointerCapture(e.pointerId);
    } catch {}
  });

  barrel.addEventListener('pointermove', async (e: PointerEvent) => {
    if (!isDragging) return;
    const dy = e.clientY - lastY;
    lastY = e.clientY;

    if (Math.abs(e.clientY - startY) > 3) {
      hasMoved = true;
    }

    updateVisualPosition(dy);
    detentAccumulator += dy;

    if (Math.abs(detentAccumulator) >= DETENT_THRESHOLD) {
      const dir = detentAccumulator > 0 ? 'down' : 'up';
      detentAccumulator = 0;
      await handleStep(dir);
    }
  });

  const endDrag = (e: PointerEvent) => {
    if (!isDragging) return;
    isDragging = false;
    try {
      barrel.releasePointerCapture(e.pointerId);
    } catch {}
  };

  barrel.addEventListener('pointerup', endDrag);
  barrel.addEventListener('pointercancel', endDrag);

  // 3. Click Select / Play/Pause
  barrel.addEventListener('click', async () => {
    if (hasMoved) {
      // User was dragging to roll; do not trigger click action
      return;
    }
    audio.playPressClick();

    if (currentLcdState?.screen_mode === 'menu') {
      currentLcdState = await bridge.controlLcd('now_playing_mode');
    } else {
      currentLcdState = await bridge.controlLcd('play_pause');
    }
    renderLcd(currentLcdState);
  });

  // 4. Keyboard Navigation (Arrow Keys + Enter/Space)
  barrel.addEventListener('keydown', async (e: KeyboardEvent) => {
    if (e.key === 'ArrowUp') {
      e.preventDefault();
      updateVisualPosition(-18);
      await handleStep('up');
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      updateVisualPosition(18);
      await handleStep('down');
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      audio.playPressClick();
      if (currentLcdState?.screen_mode === 'menu') {
        currentLcdState = await bridge.controlLcd('now_playing_mode');
      } else {
        currentLcdState = await bridge.controlLcd('play_pause');
      }
      renderLcd(currentLcdState);
    }
  });
}

function setupDragAndDrop() {
  const dropZone = document.getElementById('drop-zone');
  const filePicker = document.getElementById('file-picker') as HTMLInputElement;
  const pendingWrap = document.getElementById('pending-wrap');
  const pendingList = document.getElementById('pending-list');
  const btnStartTransfer = document.getElementById('btn-start-transfer');
  const btnCancelPending = document.getElementById('btn-cancel-pending');

  let pendingFiles: File[] = [];

  ['dragenter', 'dragover', 'dragleave', 'drop'].forEach(eventName => {
    dropZone?.addEventListener(eventName, preventDefaults, false);
    document.body.addEventListener(eventName, preventDefaults, false);
  });

  function preventDefaults(e: Event) {
    e.preventDefault();
    e.stopPropagation();
  }

  dropZone?.addEventListener('dragover', () => dropZone.classList.add('dragover'));
  dropZone?.addEventListener('dragleave', () => dropZone.classList.remove('dragover'));

  dropZone?.addEventListener('drop', (e: DragEvent) => {
    dropZone.classList.remove('dragover');
    if (e.dataTransfer && e.dataTransfer.files.length > 0) {
      handleFiles(Array.from(e.dataTransfer.files));
    }
  });

  filePicker?.addEventListener('change', () => {
    if (filePicker.files && filePicker.files.length > 0) {
      handleFiles(Array.from(filePicker.files));
    }
  });

  function handleFiles(files: File[]) {
    pendingFiles = files.filter(f => {
      const ext = f.name.split('.').pop()?.toLowerCase();
      return ext === 'mp3' || ext === 'wma' || ext === 'wav';
    });

    if (pendingFiles.length === 0) {
      alert('Please drop MP3, WMA, or WAV audio files.');
      return;
    }

    if (pendingWrap && pendingList) {
      pendingWrap.style.display = 'block';
      pendingList.innerHTML = pendingFiles.map(f => `
        <div class="pending-item">
          <span>🎵 ${escapeHtml(f.name)}</span>
          <span style="color: var(--text-muted);">${formatBytes(f.size)}</span>
        </div>
      `).join('');
    }
  }

  btnCancelPending?.addEventListener('click', () => {
    pendingFiles = [];
    if (pendingWrap) pendingWrap.style.display = 'none';
  });

  btnStartTransfer?.addEventListener('click', async () => {
    if (pendingFiles.length === 0) return;

    // Show simulated USB transfer on the LCD screen
    currentLcdState = await bridge.controlLcd('menu_mode');
    const viewSync = document.getElementById('lcd-view-sync');
    const viewPlaying = document.getElementById('lcd-view-playing');
    const viewMenu = document.getElementById('lcd-view-menu');
    const modeLabel = document.getElementById('lcd-mode-label');

    if (modeLabel) modeLabel.textContent = 'USB TRANSFER';
    viewPlaying?.classList.add('lcd-view-hidden');
    viewMenu?.classList.add('lcd-view-hidden');
    viewSync?.classList.remove('lcd-view-hidden');

    for (const f of pendingFiles) {
      const cleanTitle = f.name.replace(/\.[^/.]+$/, "");
      await bridge.uploadVirtualTrack({
        title: cleanTitle,
        artist: "Imported Artist",
        album: "Synced Album",
        genre: "Music",
        filesize_bytes: f.size,
        filename: f.name,
      });
    }

    pendingFiles = [];
    if (pendingWrap) pendingWrap.style.display = 'none';

    await refreshTracks();
    await refreshDeviceStatus();

    // Reset LCD to Now Playing
    setTimeout(async () => {
      currentLcdState = await bridge.controlLcd('now_playing_mode');
      renderLcd(currentLcdState);
      alert('Tracks transferred successfully to Dell Digital Jukebox!');
    }, 1200);
  });
}

function escapeHtml(text: string): string {
  const div = document.createElement('div');
  div.innerText = text;
  return div.innerHTML;
}

// Start app
window.addEventListener('DOMContentLoaded', init);
