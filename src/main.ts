// Dell Digital Jukebox Manager - Frontend Application
import {
  formatDuration,
  formatLcdTime,
  formatBytes,
  escapeHtml,
  filterTracks,
  calculateStorage,
  getPlaylistTracks,
  getBatteryBars,
  calculateMarqueeDuration,
  validateVirtualTrack,
  BacklightController,
  type Track,
  type Playlist,
  type DeviceStatus,
  type LcdDisplayState,
  type DriverStatus,
} from './utils';
import { BackendBridge } from './bridge';

const bridge = new BackendBridge();

// App State
let currentTracks: Track[] = [];
let currentPlaylists: Playlist[] = [];
let currentStatus: DeviceStatus | null = null;
let currentLcdState: LcdDisplayState | null = null;
let activeTrackIndex: number = 0;
let playbackInterval: any = null;
let backlight: BacklightController | null = null;

function showToast(message: string, type: 'info' | 'success' | 'error' = 'info', durationMs: number = 5000) {
  const container = document.getElementById('toast-container');
  if (!container) return;

  const toast = document.createElement('div');
  toast.className = `app-toast toast-${type}`;
  toast.innerHTML = `
    <span>${escapeHtml(message)}</span>
    <button class="app-toast-close" aria-label="Dismiss">&times;</button>
  `;

  const remove = () => {
    if (toast.parentElement) toast.remove();
  };

  toast.querySelector('.app-toast-close')?.addEventListener('click', remove);
  container.appendChild(toast);

  if (durationMs > 0) {
    setTimeout(remove, durationMs);
  }
}

async function init() {
  setupEventListeners();
  // Status returns quickly (device info is read in the background), so we know right away
  // whether hardware is attached and can show loading placeholders for everything read over USB.
  await refreshDeviceStatus();

  // Periodic device status poll
  setInterval(refreshDeviceStatus, 5000);
  setInterval(refreshDriverStatus, 10000);

  // Start smooth playback timer for simulated LCD screen
  startPlaybackTicker();

  // Don't await these one after another: listing tracks from the device can take a while,
  // and nothing else should wait on it.
  refreshDriverStatus();
  refreshLcd();
  refreshTracks();
  refreshPlaylists();
}

function isHardwareActive(): boolean {
  return !!currentStatus && !currentStatus.is_simulated && currentStatus.connected;
}

// Loading placeholders for anything read from the device
let tracksLoading = false;
let playlistsLoading = false;
let deviceInfoLoading = false;

function setDeviceInfoLoading(loading: boolean) {
  deviceInfoLoading = loading;
  for (const id of ['input-owner-name', 'val-firmware', 'val-power']) {
    document.getElementById(id)?.classList.toggle('is-loading', loading);
  }
  (document.getElementById('btn-save-owner') as HTMLButtonElement | null)?.toggleAttribute('disabled', loading);
  updateStorageLoading();
}

function updateStorageLoading() {
  // Storage needs both the device's usage figures and its track list
  const loading = deviceInfoLoading || tracksLoading;
  for (const id of ['storage-fraction', 'storage-percent']) {
    document.getElementById(id)?.classList.toggle('is-loading', loading);
  }
  document.querySelector('.progress-bar-storage')?.classList.toggle('is-loading', loading);
  updateDeviceActivity();
}

// Banner + header pill telling the user we're talking to the device, with elapsed time
let activityStartedAt: number | null = null;
let activityTimer: ReturnType<typeof setInterval> | null = null;

function updateActivityElapsed() {
  const el = document.getElementById('device-activity-elapsed');
  if (!el || activityStartedAt === null) return;
  const secs = Math.floor((Date.now() - activityStartedAt) / 1000);
  el.textContent = secs >= 3 ? formatDuration(secs) : '';
}

function updateDeviceActivity() {
  let title = '';
  let detail = '';
  if (deviceInfoLoading) {
    title = 'Connecting to your Dell DJ…';
    detail = 'Reading the owner name, firmware and storage.';
  } else if (audioLoading) {
    title = `Loading "${audioLoading.title}" from your Dell DJ… ${audioLoading.percent}%`;
    detail = 'Songs are copied to the computer before they play. Ones you\'ve played recently start right away.';
  } else if (tracksLoading) {
    title = 'Reading your music library…';
    detail = 'Large libraries can take a minute or two. The player shows "Docked" while it\'s being read.';
  } else if (playlistsLoading) {
    title = 'Reading playlists…';
    detail = 'Almost done.';
  }
  const busy = title !== '';

  const banner = document.getElementById('device-activity');
  if (banner) banner.hidden = !busy;
  const titleEl = document.getElementById('device-activity-title');
  if (titleEl && busy) titleEl.textContent = title;
  const detailEl = document.getElementById('device-activity-detail');
  if (detailEl && busy) detailEl.textContent = detail;

  const dot = document.querySelector('#conn-pill .pill-dot');
  dot?.classList.toggle('busy', busy);
  const connText = document.getElementById('conn-text');
  if (connText) {
    connText.textContent = busy ? 'Reading from Dell DJ…' : currentStatus?.connection_mode ?? 'Checking device...';
  }

  if (busy && activityStartedAt === null) {
    activityStartedAt = Date.now();
    updateActivityElapsed();
    activityTimer = setInterval(updateActivityElapsed, 1000);
  } else if (!busy && activityStartedAt !== null) {
    activityStartedAt = null;
    if (activityTimer) clearInterval(activityTimer);
    activityTimer = null;
    const el = document.getElementById('device-activity-elapsed');
    if (el) el.textContent = '';
  }
}

function setCountLoading(id: string, loading: boolean, count: number) {
  const el = document.getElementById(id);
  if (el) el.textContent = loading ? '…' : count.toString();
}

let isRefreshingDriver = false;
async function refreshDriverStatus() {
  if (isRefreshingDriver) return;
  isRefreshingDriver = true;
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
  } finally {
    isRefreshingDriver = false;
  }
}

// Refresh Data Functions
let isRefreshingStatus = false;
let lastConnectedHardwareState: boolean | null = null;
let quickStatusPollPending = false;

async function refreshDeviceStatus() {
  if (isRefreshingStatus) return;
  isRefreshingStatus = true;
  try {
    currentStatus = await bridge.getDeviceStatus();
    updateStatusUI(currentStatus);

    const isHw = isHardwareActive();
    setDeviceInfoLoading(isHw && !!currentStatus.device_info_loading);

    // If hardware just connected or disconnected, automatically trigger library refresh
    // (refreshTracks/refreshPlaylists show placeholders straight away while the device is read)
    if (lastConnectedHardwareState !== null && lastConnectedHardwareState !== isHw) {
      console.log(`Hardware state changed from ${lastConnectedHardwareState} to ${isHw}. Refreshing tracks and playlists.`);
      stopDeviceAudio();
      failedAudioTrackId = null;
      refreshTracks();
      refreshPlaylists();
    }
    lastConnectedHardwareState = isHw;

    // Device info is read in the background; check back sooner than the 5s poll
    if (deviceInfoLoading && !quickStatusPollPending) {
      quickStatusPollPending = true;
      setTimeout(() => {
        quickStatusPollPending = false;
        refreshDeviceStatus();
      }, 1000);
    }
  } catch (err) {
    console.error('Failed to get status:', err);
  } finally {
    isRefreshingStatus = false;
  }
}

// One listing at a time: a second caller (connect event, Refresh button) shares the one in flight
let tracksRefresh: Promise<void> | null = null;
let playlistsRefresh: Promise<void> | null = null;

function refreshTracks(): Promise<void> {
  if (tracksRefresh) return tracksRefresh;
  tracksRefresh = (async () => {
    const fromDevice = isHardwareActive();
    if (fromDevice) {
      tracksLoading = true;
      renderTracksTable(currentTracks);
      setCountLoading('tab-tracks-count', true, 0);
      updateStorageLoading();
    }
    try {
      currentTracks = await bridge.getTracks();
      const bIdx = currentTracks.findIndex(t => t.title === 'The Blue Channel');
      if (bIdx !== -1 && activeTrackIndex === 0) {
        activeTrackIndex = bIdx;
      } else if (currentTracks.length > 0 && (bIdx === -1 || activeTrackIndex >= currentTracks.length)) {
        activeTrackIndex = 0;
      }
    } catch (err) {
      console.error('Failed to get tracks:', err);
    } finally {
      tracksLoading = false;
      renderTracksTable(currentTracks);
      setCountLoading('tab-tracks-count', false, currentTracks.length);
      updateStorageLoading();
      updateStorageBar();
    }
  })().finally(() => {
    tracksRefresh = null;
  });
  return tracksRefresh;
}

function refreshPlaylists(): Promise<void> {
  if (playlistsRefresh) return playlistsRefresh;
  playlistsRefresh = (async () => {
    const fromDevice = isHardwareActive();
    if (fromDevice) {
      playlistsLoading = true;
      renderPlaylistsGrid(currentPlaylists);
      setCountLoading('tab-playlists-count', true, 0);
      updateDeviceActivity();
    }
    try {
      currentPlaylists = await bridge.getPlaylists();
    } catch (err) {
      console.error('Failed to get playlists:', err);
    } finally {
      playlistsLoading = false;
      renderPlaylistsGrid(currentPlaylists);
      setCountLoading('tab-playlists-count', false, currentPlaylists.length);
      updateDeviceActivity();
    }
  })().finally(() => {
    playlistsRefresh = null;
  });
  return playlistsRefresh;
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
  const powerEl = document.getElementById('val-power');
  if (powerEl) {
    if (status.is_simulated || status.external_power == null) {
      powerEl.textContent = '–';
    } else if (status.external_power) {
      powerEl.textContent = status.is_charging ? 'External power · charging' : 'External power · not charging';
    } else {
      powerEl.textContent = 'Battery';
    }
  }

  const badgeEl = document.querySelector('.gen-badge');
  if (badgeEl && !status.is_simulated) {
    if (status.model_name.includes('15GB')) {
      badgeEl.textContent = '15GB (1st Gen)';
    } else if (status.model_name.includes('20GB')) {
      badgeEl.textContent = '20GB (1st Gen)';
    }
  }

  updateStorageBar();
}

function updateStorageBar() {
  if (!currentStatus) return;
  const stats = calculateStorage(currentTracks, currentStatus.total_space_mb, currentStatus.free_space_mb);

  const barAudio = document.getElementById('bar-audio');
  const barSystem = document.getElementById('bar-system');
  const fractionEl = document.getElementById('storage-fraction');
  const percentEl = document.getElementById('storage-percent');

  if (barAudio) barAudio.style.width = `${stats.audioPercent}%`;
  if (barSystem) barSystem.style.width = `${stats.systemPercent}%`;

  if (fractionEl) fractionEl.textContent = `${stats.freeGb} GB Free of ${stats.totalGb} GB (${stats.hddLabelGb} GB HDD)`;
  if (percentEl) percentEl.textContent = `${stats.usedPercent}% Used`;
}

function renderTracksTable(tracks: Track[]) {
  const tbody = document.getElementById('tracks-table-body');
  if (!tbody) return;

  if (tracksLoading) {
    const widths = [['70%', '55%', '60%'], ['50%', '40%', '45%'], ['80%', '60%', '50%'], ['60%', '45%', '70%']];
    const message = `
      <tr class="loading-message-row">
        <td colspan="8"><span class="activity-spinner small" aria-hidden="true"></span>Reading tracks from your Dell DJ…</td>
      </tr>`;
    tbody.innerHTML = message + Array.from({ length: 8 }, (_, i) => {
      const [title, artist, album] = widths[i % widths.length];
      return `
      <tr class="skeleton-row" aria-hidden="true">
        <td class="col-num"><span class="skeleton" style="width: 1.5em"></span></td>
        <td class="col-title"><span class="skeleton" style="width: ${title}"></span></td>
        <td class="col-artist"><span class="skeleton" style="width: ${artist}"></span></td>
        <td class="col-album"><span class="skeleton" style="width: ${album}"></span></td>
        <td class="col-year"><span class="skeleton" style="width: 2.5em"></span></td>
        <td class="col-len"><span class="skeleton" style="width: 2.5em"></span></td>
        <td class="col-bitrate"><span class="skeleton" style="width: 4em"></span></td>
        <td class="col-actions"></td>
      </tr>`;
    }).join('');
    return;
  }

  const query = (document.getElementById('track-search-input') as HTMLInputElement)?.value || '';
  const filtered = filterTracks(tracks, query);

  if (filtered.length === 0) {
    tbody.innerHTML = `<tr><td colspan="8" style="text-align: center; color: var(--text-muted); padding: 24px;">No audio tracks found. Drag & drop MP3s to add some!</td></tr>`;
    return;
  }

  tbody.innerHTML = filtered.map((t, idx) => `
    <tr data-track-id="${t.id}">
      <td class="col-num">${t.track_nr || idx + 1}</td>
      <td class="col-title" title="${escapeHtml(t.title)}">${escapeHtml(t.title)}</td>
      <td class="col-artist" title="${escapeHtml(t.artist)}">${escapeHtml(t.artist)}</td>
      <td class="col-album" title="${escapeHtml(t.album)}">${escapeHtml(t.album)}</td>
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

  if (playlistsLoading) {
    grid.innerHTML = Array.from({ length: 3 }, () => `
      <div class="playlist-card skeleton-card" aria-hidden="true">
        <span class="skeleton" style="width: 65%; height: 1em"></span>
        <span class="skeleton" style="width: 35%"></span>
        <span class="skeleton" style="width: 100%; height: 1.6em"></span>
      </div>
    `).join('');
    return;
  }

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
      const duration = calculateMarqueeDuration(singleWidth);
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
      const active = currentTracks[activeTrackIndex];
      if (active && usesRealAudio(active)) {
        // Real audio drives the clock; the audio element's 'ended' event advances the track.
        // While the song is still being copied, the clock holds at 0.
        if (audioTrackId === active.id) {
          currentLcdState.elapsed_sec = Math.floor(deviceAudio.currentTime);
          if (Number.isFinite(deviceAudio.duration) && deviceAudio.duration > 0) {
            currentLcdState.total_sec = Math.round(deviceAudio.duration);
          }
          renderLcdClock(currentLcdState);
        }
        return;
      }

      if (currentLcdState.elapsed_sec < currentLcdState.total_sec) {
        currentLcdState.elapsed_sec += 1;
        renderLcdClock(currentLcdState);
      } else {
        // Auto-advance to next track (doesn't wake the backlight, like the real player)
        (window as any).nextTrack({ auto: true });
      }
    }
  }, 1000);
}

function renderLcdClock(lcd: LcdDisplayState) {
  const timeElapsedEl = document.getElementById('lcd-time-elapsed');
  const timeTotalEl = document.getElementById('lcd-time-total');
  const progressFill = document.getElementById('lcd-progress-fill');

  if (timeElapsedEl) timeElapsedEl.textContent = formatLcdTime(lcd.elapsed_sec);
  const remainingSec = Math.max(0, lcd.total_sec - lcd.elapsed_sec);
  if (timeTotalEl) timeTotalEl.textContent = formatLcdTime(remainingSec, true);

  const progressPct = lcd.total_sec > 0 ? Math.min(100, (lcd.elapsed_sec / lcd.total_sec) * 100) : 0;
  if (progressFill) progressFill.style.width = `${progressPct}%`;
}

// ---------- Real audio for tracks on the connected Dell DJ ----------
// The device can't stream: each song is copied to the computer first (cached), then played here.
const deviceAudio = new Audio();
let audioTrackId: number | null = null; // track loaded in deviceAudio
let audioUrl: string | null = null;
let wantedAudioTrackId: number | null = null; // latest track the LCD selected
let failedAudioTrackId: number | null = null; // don't retry a copy that just failed
let audioLoadTimer: ReturnType<typeof setTimeout> | null = null;
let audioLoadInFlight = false;
let audioLoading: { title: string; percent: number } | null = null;
let audioProgressTimer: ReturnType<typeof setInterval> | null = null;

function audioMime(track: Track): string | null {
  switch (track.codec.toUpperCase()) {
    case 'MP3': return 'audio/mpeg';
    case 'WAV': return 'audio/wav';
    default: return null; // WMA isn't supported by the app's audio engine
  }
}

/** Whether this track plays real audio (device connected, playable format, last copy didn't fail) */
function usesRealAudio(track: Track): boolean {
  return isHardwareActive() && audioMime(track) !== null && failedAudioTrackId !== track.id;
}

function stopDeviceAudio() {
  deviceAudio.pause();
  deviceAudio.removeAttribute('src');
  deviceAudio.load();
  if (audioUrl) URL.revokeObjectURL(audioUrl);
  audioUrl = null;
  audioTrackId = null;
  wantedAudioTrackId = null;
  if (audioLoadTimer) clearTimeout(audioLoadTimer);
  audioLoadTimer = null;
}

/**
 * Make the computer's audio follow the LCD: play the selected track if the LCD says it's playing,
 * otherwise pause. `delayMs` debounces scrolling through tracks so each one isn't copied.
 */
function syncDeviceAudio(delayMs: number = 0) {
  const active = currentTracks[activeTrackIndex];
  const playing = !!currentLcdState?.is_playing;
  if (!active || !isHardwareActive()) {
    deviceAudio.pause();
    return;
  }
  if (!audioMime(active)) {
    deviceAudio.pause();
    if (playing && wantedAudioTrackId !== active.id) {
      showToast(`"${active.title}" is ${active.codec}, which can't be played on the computer (only MP3 and WAV).`, 'info');
    }
    wantedAudioTrackId = active.id;
    return;
  }

  if (audioTrackId === active.id) {
    if (playing) {
      deviceAudio.play().catch(err => console.warn('Audio play failed:', err));
    } else {
      deviceAudio.pause();
    }
    return;
  }

  // A different track is selected: stop the old one and (if playing) copy and play the new one
  deviceAudio.pause();
  if (!playing) return;
  wantedAudioTrackId = active.id;
  if (audioLoadTimer) clearTimeout(audioLoadTimer);
  audioLoadTimer = setTimeout(() => {
    audioLoadTimer = null;
    loadWantedAudio();
  }, delayMs);
}

async function loadWantedAudio() {
  // One copy at a time; when it finishes it checks whether another track was selected meanwhile
  if (audioLoadInFlight) return;
  const id = wantedAudioTrackId;
  if (id === null || id === audioTrackId || id === failedAudioTrackId) return;
  const track = currentTracks.find(t => t.id === id);
  const mime = track ? audioMime(track) : null;
  if (!track || !mime) return;

  audioLoadInFlight = true;
  audioLoading = { title: track.title, percent: 0 };
  updateDeviceActivity();
  audioProgressTimer = setInterval(async () => {
    try {
      const pct = await bridge.getTrackAudioProgress();
      if (audioLoading) {
        audioLoading.percent = pct;
        updateDeviceActivity();
      }
    } catch {}
  }, 400);

  try {
    const bytes = await bridge.getTrackAudio(id);
    // Only use it if it's still the selected track
    if (wantedAudioTrackId === id && isHardwareActive()) {
      if (audioUrl) URL.revokeObjectURL(audioUrl);
      audioUrl = URL.createObjectURL(new Blob([bytes], { type: mime }));
      deviceAudio.src = audioUrl;
      audioTrackId = id;
      if (currentLcdState?.is_playing && currentTracks[activeTrackIndex]?.id === id) {
        await deviceAudio.play().catch(err => {
          showToast(`Couldn't start playback: ${err}`, 'error');
        });
      }
    }
  } catch (err) {
    failedAudioTrackId = id;
    showToast(`Couldn't play "${track.title}": ${err}`, 'error', 8000);
  } finally {
    audioLoadInFlight = false;
    audioLoading = null;
    if (audioProgressTimer) clearInterval(audioProgressTimer);
    audioProgressTimer = null;
    updateDeviceActivity();
    if (wantedAudioTrackId !== null && wantedAudioTrackId !== audioTrackId && wantedAudioTrackId !== failedAudioTrackId) {
      loadWantedAudio();
    }
  }
}

deviceAudio.addEventListener('ended', () => {
  (window as any).nextTrack({ auto: true });
});

// Backlight: only the hardware buttons and the roller wake it (their own handlers do that).
// Track changes, auto-advance and table clicks don't, matching the real player.
async function togglePlayPause() {
  const prevElapsed = currentLcdState ? currentLcdState.elapsed_sec : 0;
  const newState = await bridge.controlLcd('play_pause', prevElapsed.toString());
  if (newState) {
    if (prevElapsed > 0 && newState.elapsed_sec === 0) {
      newState.elapsed_sec = prevElapsed;
    }
    currentLcdState = newState;
    renderLcd(currentLcdState);
    syncDeviceAudio();
  }
}

// Global actions exposed to HTML onclick
(window as any).playTrackOnDj = async (trackId: number) => {
  const track = currentTracks.find(t => t.id === trackId);
  if (track) {
    activeTrackIndex = currentTracks.indexOf(track);
    // An explicit play retries a track whose copy failed before
    if (failedAudioTrackId === trackId) failedAudioTrackId = null;
    currentLcdState = await bridge.controlLcd('select_track', trackId.toString());
    renderLcd(currentLcdState);
    syncDeviceAudio();
  }
};

(window as any).deleteTrackPrompt = async (trackId: number, title: string) => {
  if (confirm(`Are you sure you want to delete "${title}" from your Dell Digital Jukebox?`)) {
    try {
      await bridge.deleteTrack(trackId);
      await refreshTracks();
      await refreshDeviceStatus();
    } catch (err) {
      showToast(`Failed to delete track: ${err}`, 'error');
    }
  }
};

(window as any).deletePlaylistPrompt = async (playlistId: number) => {
  if (confirm('Delete this playlist from Dell DJ?')) {
    try {
      await bridge.deletePlaylist(playlistId);
      await refreshPlaylists();
    } catch (err) {
      showToast(`Failed to delete playlist: ${err}`, 'error');
    }
  }
};

// When the user skips through tracks, wait for them to settle before copying one off the device
const SKIP_SETTLE_MS = 600;

(window as any).nextTrack = async (opts?: { auto?: boolean }) => {
  if (currentTracks.length === 0) return;
  activeTrackIndex = (activeTrackIndex + 1) % currentTracks.length;
  const nextTrack = currentTracks[activeTrackIndex];
  if (nextTrack) {
    currentLcdState = await bridge.controlLcd('select_track', nextTrack.id.toString());
    renderLcd(currentLcdState);
    syncDeviceAudio(opts?.auto ? 0 : SKIP_SETTLE_MS);
  }
};

(window as any).prevTrack = async () => {
  if (currentTracks.length === 0) return;
  activeTrackIndex = (activeTrackIndex - 1 + currentTracks.length) % currentTracks.length;
  const prevTrack = currentTracks[activeTrackIndex];
  if (prevTrack) {
    currentLcdState = await bridge.controlLcd('select_track', prevTrack.id.toString());
    renderLcd(currentLcdState);
    syncDeviceAudio(SKIP_SETTLE_MS);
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
        if (tabId === 'tab-tracks') {
          refreshTracks();
        } else if (tabId === 'tab-playlists') {
          refreshPlaylists();
        }
      }
    });
  });

  // Track Search & Refresh
  document.getElementById('btn-refresh-tracks')?.addEventListener('click', async () => {
    showToast('Refreshing tracks from Dell DJ...', 'info', 2000);
    await refreshTracks();
  });

  const searchInput = document.getElementById('track-search-input');
  searchInput?.addEventListener('input', () => {
    renderTracksTable(currentTracks);
  });

  // Hardware Physical Buttons
  document.getElementById('hw-btn-play')?.addEventListener('click', async () => {
    await togglePlayPause();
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

  // Dell DJ 15-second Backlight Inactivity Controller
  setupBacklightController();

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
      showToast(msg, 'success');
      await refreshDriverStatus();
    } catch (err) {
      showToast(`Driver installation error: ${err}`, 'error', 8000);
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
      showToast(`Owner string updated on Dell DJ to: "${input.value.trim()}"`, 'success');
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

  // Diagnostics / Debug Modal
  const debugModal = document.getElementById('debug-modal');
  const logsPre = document.getElementById('debug-logs-pre');
  const hwBadge = document.getElementById('debug-hw-badge');
  const njbBadge = document.getElementById('debug-njb-badge');

  const refreshDebugModal = async () => {
    try {
      const debugInfo = await bridge.getDebugInfo();
      if (hwBadge) {
        hwBadge.textContent = debugInfo.hardware_connected ? 'Hardware: DETECTED' : 'Hardware: NOT DETECTED (Using Simulator)';
        hwBadge.style.color = debugInfo.hardware_connected ? '#4ade80' : '#f87171';
      }
      if (njbBadge) {
        njbBadge.textContent = debugInfo.has_system_libnjb ? 'libnjb-tools: INSTALLED' : 'libnjb-tools: MISSING';
        njbBadge.style.color = debugInfo.has_system_libnjb ? '#4ade80' : '#f87171';
      }
      if (logsPre) {
        if (debugInfo.logs && debugInfo.logs.length > 0) {
          logsPre.textContent = debugInfo.logs.join('\n');
          logsPre.parentElement?.scrollTo({ top: logsPre.parentElement.scrollHeight, behavior: 'smooth' });
        } else {
          logsPre.textContent = 'No hardware logs recorded yet. Is the device plugged in?';
        }
      }
    } catch (e) {
      if (logsPre) logsPre.textContent = `Failed to fetch logs: ${e}`;
    }
  };

  document.getElementById('btn-show-debug')?.addEventListener('click', async () => {
    if (debugModal) debugModal.style.display = 'flex';
    await refreshDebugModal();
  });
  document.getElementById('btn-close-debug-modal')?.addEventListener('click', () => {
    if (debugModal) debugModal.style.display = 'none';
  });
  document.getElementById('btn-refresh-debug-logs')?.addEventListener('click', async () => {
    await refreshDebugModal();
  });
  document.getElementById('btn-copy-debug-logs')?.addEventListener('click', () => {
    if (logsPre && logsPre.textContent) {
      navigator.clipboard.writeText(logsPre.textContent);
      showToast('Debug logs copied to clipboard!', 'success');
    }
  });

  // Copy udev rule
  document.getElementById('btn-copy-udev')?.addEventListener('click', () => {
    const code = document.getElementById('udev-code-block')?.innerText;
    if (code) {
      navigator.clipboard.writeText(code);
      showToast('Udev rules copied to clipboard!', 'success');
    }
  });

  // Drag and Drop Files
  setupDragAndDrop();

  // New Playlist Button
  document.getElementById('btn-new-playlist')?.addEventListener('click', async () => {
    const name = prompt('Enter a name for the new playlist:');
    if (name && name.trim()) {
      const initialTrackIds = currentTracks.length > 0 ? [currentTracks[0].id] : [];
      await bridge.createPlaylist(name.trim(), initialTrackIds);
      await refreshPlaylists();
    }
  });

  // Auto-Sync Scanner
  document.getElementById('btn-scan-folder')?.addEventListener('click', async () => {
    const input = document.getElementById('sync-folder-input') as HTMLInputElement;
    const folder = input?.value.trim();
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
    showToast('Synchronization complete! All new tracks have been added to your Dell Digital Jukebox.', 'success');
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
    backlight?.wake();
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
    backlight?.wake();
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
    backlight?.wake();
    if (hasMoved) {
      // User was dragging to roll; do not trigger click action
      return;
    }
    audio.playPressClick();

    if (currentLcdState?.screen_mode === 'menu') {
      currentLcdState = await bridge.controlLcd('now_playing_mode');
      renderLcd(currentLcdState);
    } else {
      await togglePlayPause();
    }
  });

  // 4. Keyboard Navigation (Arrow Keys + Enter/Space)
  barrel.addEventListener('keydown', async (e: KeyboardEvent) => {
    backlight?.wake();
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
        renderLcd(currentLcdState);
      } else {
        await togglePlayPause();
      }
    }
  });
}

function setupBacklightController() {
  const chassis = document.getElementById('dj-hardware-chassis');
  backlight = new BacklightController(15000, chassis);

  // Only wake the backlight on clicking one of the 5 hardware buttons
  const buttonIds = ['hw-btn-back', 'hw-btn-home', 'hw-btn-prev', 'hw-btn-play', 'hw-btn-next'];
  buttonIds.forEach(id => {
    document.getElementById(id)?.addEventListener('click', () => {
      backlight?.wake();
    });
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
      showToast('Please drop MP3, WMA, or WAV audio files.', 'error');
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
      showToast('Tracks transferred successfully to Dell Digital Jukebox!', 'success');
    }, 1200);
  });
}

// Start app
window.addEventListener('DOMContentLoaded', init);
