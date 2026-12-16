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
  compareText,
  groupTracks,
  sortTracksForListing,
  visibleWindow,
  formatTimeLeft,
  type BackupStatus,
  type LibraryGroupKey,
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
let activeTrackIndex: number = 0; // index into queueTracks()
// What next/previous step through: the list a song was started from (an album, artist, playlist,
// the table's current view…). null means the whole library in device order.
let playQueue: Track[] | null = null;

function queueTracks(): Track[] {
  return playQueue ?? currentTracks;
}

function activeTrack(): Track | undefined {
  return queueTracks()[activeTrackIndex];
}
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

  // A copy to the computer keeps running if the page reloads: pick its progress back up
  bridge.getBackupStatus().then(status => {
    if (status?.running) {
      backupStatus = status;
      startBackupPolling();
    }
  }).catch(() => {});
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
    detail = 'Reading the owner name, firmware, and storage.';
  } else if (audioLoading) {
    title = `Loading "${audioLoading.title}" from your Dell DJ… ${audioLoading.percent}%`;
    detail = 'Songs are copied to the computer before they play. Ones you\'ve played recently start right away.';
  } else if (backupStatus?.running) {
    const b = backupStatus;
    title = b.cancel_requested
      ? 'Stopping after this song…'
      : `Copying songs to your computer… ${b.done.toLocaleString()} of ${b.total.toLocaleString()}`;
    const parts: string[] = [];
    if (b.current) parts.push(`${b.current} (${b.current_percent}%)`);
    if (b.copy_secs > 5 && b.bytes_copied > 0) {
      const rate = b.bytes_copied / b.copy_secs;
      parts.push(formatTimeLeft((b.bytes_total - b.bytes_done) / rate));
    }
    detail = parts.join(' · ');
  } else if (tracksLoading) {
    title = 'Reading your music library…';
    detail = 'Large libraries can take a minute or two. The player shows "Docked" while it\'s being read.';
  } else if (playlistsLoading) {
    title = 'Reading playlists…';
    detail = 'Almost done.';
  }
  const busy = title !== '';
  const copying = !!backupStatus?.running && !deviceInfoLoading && !audioLoading;

  const banner = document.getElementById('device-activity');
  if (banner) banner.hidden = !busy;
  const progress = document.getElementById('device-activity-progress');
  if (progress) progress.hidden = !copying;
  const fill = document.getElementById('device-activity-progress-fill');
  if (fill && copying && backupStatus) {
    const pct = backupStatus.bytes_total > 0 ? (backupStatus.bytes_done / backupStatus.bytes_total) * 100 : 0;
    fill.style.width = `${Math.min(100, pct)}%`;
  }
  const stopBtn = document.getElementById('device-activity-stop');
  if (stopBtn) stopBtn.hidden = !copying || !!backupStatus?.cancel_requested;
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
      renderTracksTable();
      renderLibraryBrowser();
      setCountLoading('tab-tracks-count', true, 0);
      updateStorageLoading();
    }
    try {
      const playingId = activeTrack()?.id;
      currentTracks = await bridge.getTracks();
      if (playQueue) {
        // Re-point the queue at the fresh track objects, dropping any that are gone
        const byId = new Map(currentTracks.map(t => [t.id, t]));
        playQueue = playQueue.map(t => byId.get(t.id)).filter((t): t is Track => !!t);
        if (playQueue.length === 0) playQueue = null;
      }
      const queue = queueTracks();
      const playingIdx = playingId === undefined ? -1 : queue.findIndex(t => t.id === playingId);
      const bIdx = currentTracks.findIndex(t => t.title === 'The Blue Channel');
      if (playingIdx !== -1) {
        activeTrackIndex = playingIdx;
      } else if (!playQueue && bIdx !== -1 && activeTrackIndex === 0) {
        activeTrackIndex = bIdx;
      } else if (activeTrackIndex >= queue.length) {
        activeTrackIndex = 0;
      }
    } catch (err) {
      console.error('Failed to get tracks:', err);
    } finally {
      tracksLoading = false;
      renderTracksTable();
      renderLibraryBrowser();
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
      renderLibraryBrowser();
      if (browseKey === 'playlist') renderTracksTable();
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

// ---------- Library browser (manager side): Artists / Albums / Playlists / Genres / All Tracks ----------
type BrowseKey = LibraryGroupKey | 'playlist' | 'all';
let browseKey: BrowseKey = 'artist';
let browseSelection: string | null = null; // group name or playlist id; null = everything
let lastRenderedTracks: Track[] = []; // the table's rows, in order: ▶ queues this list

interface BrowseEntry {
  id: string;
  label: string;
  sub?: string;
  tracks: Track[];
}

const BROWSE_ALL_LABELS: Record<Exclude<BrowseKey, 'all'>, string> = {
  artist: 'All Artists',
  album: 'All Albums',
  playlist: 'All Playlists',
  genre: 'All Genres',
};

function browseEntries(): BrowseEntry[] {
  if (browseKey === 'all') return [];
  if (browseKey === 'playlist') {
    return [...currentPlaylists]
      .sort((a, b) => compareText(a.name, b.name))
      .map(pl => ({ id: String(pl.id), label: pl.name, tracks: getPlaylistTracks(pl, currentTracks) }));
  }
  return groupTracks(currentTracks, browseKey).map(g => {
    let sub: string | undefined;
    if (browseKey === 'album') {
      const artists = new Set(g.tracks.map(t => t.artist));
      sub = artists.size === 1 ? g.tracks[0].artist : 'Various Artists';
    }
    return { id: g.name, label: g.name, sub, tracks: g.tracks };
  });
}

/** Tracks for the current browser selection, before the search box is applied */
function browseBaseTracks(): Track[] {
  if (browseKey === 'all') return currentTracks;
  if (browseSelection !== null) {
    const entry = browseEntries().find(e => e.id === browseSelection);
    if (entry) return entry.tracks;
    browseSelection = null; // the selected artist/playlist is gone
  }
  // "All Playlists": every track that's in at least one playlist, each once
  return sortTracksForListing(browseKey === 'playlist' ? tracksInAnyPlaylist() : currentTracks);
}

function renderLibraryBrowser() {
  document.querySelectorAll<HTMLButtonElement>('.browse-btn').forEach(btn => {
    const active = btn.dataset.browse === browseKey;
    btn.classList.toggle('active', active);
    btn.setAttribute('aria-selected', String(active));
  });

  const layout = document.getElementById('library-layout');
  layout?.classList.toggle('no-list', browseKey === 'all');
  const list = document.getElementById('browse-list');
  if (!list || browseKey === 'all') return;

  if (tracksLoading) {
    list.innerHTML = Array.from({ length: 10 }, (_, i) => `
      <li aria-hidden="true"><span class="browse-skeleton"><span class="skeleton" style="width: ${[70, 50, 85, 60][i % 4]}%"></span></span></li>
    `).join('');
    return;
  }

  // The search box narrows the list too: only names with matching tracks, counted by matches
  const query = (document.getElementById('track-search-input') as HTMLInputElement)?.value || '';
  const entries = browseEntries()
    .map(e => ({ ...e, count: filterTracks(e.tracks, query).length }))
    .filter(e => !query.trim() || e.count > 0 || e.id === browseSelection);
  const total = filterTracks(browseKey === 'playlist' ? tracksInAnyPlaylist() : currentTracks, query).length;

  const item = (id: string | null, label: string, count: number, sub?: string, extraClass = '') => `
    <li>
      <button type="button" class="browse-item ${extraClass} ${browseSelection === id ? 'selected' : ''}"
              data-id="${id === null ? '' : escapeHtml(id)}" data-all="${id === null}" title="${escapeHtml(label)}">
        <span class="browse-item-text">
          <span class="browse-item-label">${escapeHtml(label)}</span>
          ${sub ? `<span class="browse-item-sub">${escapeHtml(sub)}</span>` : ''}
        </span>
        <span class="browse-item-count">${count}</span>
      </button>
    </li>`;

  const allLabel = BROWSE_ALL_LABELS[browseKey];
  list.innerHTML =
    item(null, allLabel, total, undefined, 'browse-all') +
    (entries.length === 0
      ? `<li class="browse-empty">${query.trim() ? 'No matches' : 'Nothing here yet'}</li>`
      : entries.map(e => item(e.id, e.label, e.count, e.sub)).join(''));
}

function tracksInAnyPlaylist(): Track[] {
  const ids = new Set(currentPlaylists.flatMap(pl => pl.track_ids));
  return currentTracks.filter(t => ids.has(t.id));
}

function setupLibraryBrowser() {
  document.querySelectorAll<HTMLButtonElement>('.browse-btn').forEach(btn => {
    btn.addEventListener('click', () => {
      const key = btn.dataset.browse as BrowseKey;
      if (key === browseKey) return;
      browseKey = key;
      browseSelection = null;
      renderLibraryBrowser();
      renderTracksTable();
      const list = document.getElementById('browse-list');
      if (list) list.scrollTop = 0;
    });
  });

  document.getElementById('browse-list')?.addEventListener('click', e => {
    const btn = (e.target as HTMLElement).closest<HTMLButtonElement>('.browse-item');
    if (!btn) return;
    browseSelection = btn.dataset.all === 'true' ? null : btn.dataset.id ?? null;
    renderLibraryBrowser();
    renderTracksTable();
    document.querySelector('#tab-tracks .table-wrapper')?.scrollTo({ top: 0 });
  });
}

function renderTracksTable() {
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
  const filtered = filterTracks(browseBaseTracks(), query);
  lastRenderedTracks = filtered;

  if (filtered.length === 0) {
    const message = currentTracks.length === 0
      ? 'No audio tracks found. Drag & drop MP3s to add some!'
      : 'No tracks match.';
    tbody.innerHTML = `<tr><td colspan="8" style="text-align: center; color: var(--text-muted); padding: 24px;">${message}</td></tr>`;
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
        <button class="btn-table-action delete" title="Delete from Dell DJ" onclick="deleteTrackPrompt(${t.id})">🗑</button>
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
      const queue = queueTracks();
      const total = Math.max(1, queue.length);
      const current = activeTrackIndex >= 0 && activeTrackIndex < queue.length ? activeTrackIndex + 1 : 1;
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

    renderLcdMenu();
  } else if (lcd.screen_mode === 'transferring') {
    if (modeLabel) modeLabel.textContent = 'USB Transfer';
    viewPlaying?.classList.add('lcd-view-hidden');
    viewMenu?.classList.add('lcd-view-hidden');
    viewSync?.classList.remove('lcd-view-hidden');
  }
}

// ---------- Virtual player menu: drill down by category, like the real Dell DJ ----------
interface MenuItem {
  label: string;
  open?: () => MenuLevel; // a sub-list
  play?: { queue: Track[]; index: number }; // a song
}
interface MenuLevel {
  title: string;
  items: MenuItem[];
  index: number;
}

const LCD_MENU_ROWS = 5; // rows that fit on the 180px screen under the header
let menuStack: MenuLevel[] = [];

function level(title: string, items: MenuItem[]): MenuLevel {
  return { title, items: items.length ? items : [{ label: '(Empty)' }], index: 0 };
}

function tracksLevel(title: string, tracks: Track[]): MenuLevel {
  return level(title, tracks.map((t, i) => ({ label: t.title, play: { queue: tracks, index: i } })));
}

/** One artist's songs: all of them, then by album */
function artistLevel(name: string, tracks: Track[]): MenuLevel {
  const albums = groupTracks(tracks, 'album');
  return level(name, [
    { label: 'All Tracks', open: () => tracksLevel(name, tracks) },
    ...albums.map(a => ({ label: a.name, open: () => tracksLevel(a.name, a.tracks) })),
  ]);
}

function artistsLevel(title: string, tracks: Track[]): MenuLevel {
  return level(title, groupTracks(tracks, 'artist').map(g => ({
    label: g.name,
    open: () => artistLevel(g.name, g.tracks),
  })));
}

// Device order: Playlists first (the manager's browser leads with Artists instead)
function rootMenu(): MenuLevel {
  return level('Music Library', [
    {
      label: 'Playlists',
      open: () => level('Playlists', [...currentPlaylists]
        .sort((a, b) => compareText(a.name, b.name))
        .map(pl => ({ label: pl.name, open: () => tracksLevel(pl.name, getPlaylistTracks(pl, currentTracks)) }))),
    },
    {
      label: 'Albums',
      open: () => level('Albums', groupTracks(currentTracks, 'album')
        .map(g => ({ label: g.name, open: () => tracksLevel(g.name, g.tracks) }))),
    },
    { label: 'Artists', open: () => artistsLevel('Artists', currentTracks) },
    {
      label: 'Genres',
      open: () => level('Genres', groupTracks(currentTracks, 'genre')
        .map(g => ({ label: g.name, open: () => artistsLevel(g.name, g.tracks) }))),
    },
    {
      label: 'All Tracks',
      open: () => tracksLevel('All Tracks', [...currentTracks].sort((a, b) => compareText(a.title, b.title))),
    },
    {
      label: 'Settings',
      open: () => level('Settings', [
        { label: `Owner: ${currentStatus?.owner_name ?? '–'}` },
        { label: `Firmware: ${currentStatus?.firmware_version ?? '–'}` },
        { label: `Tracks: ${currentTracks.length}` },
      ]),
    },
  ]);
}

function currentMenu(): MenuLevel {
  if (menuStack.length === 0) menuStack = [rootMenu()];
  return menuStack[menuStack.length - 1];
}

function renderLcdMenu() {
  const menu = currentMenu();
  const header = document.getElementById('lcd-menu-header');
  if (header) {
    const pos = menu.items.length > LCD_MENU_ROWS ? `${menu.index + 1}/${menu.items.length}` : '';
    header.innerHTML = `<span class="lcd-menu-title">${escapeHtml(menu.title)}</span><span class="lcd-menu-pos">${pos}</span>`;
  }
  const list = document.getElementById('lcd-menu-list');
  if (!list) return;
  const { start, end } = visibleWindow(menu.items.length, menu.index, LCD_MENU_ROWS);
  list.innerHTML = menu.items.slice(start, end).map((item, i) => {
    const selected = start + i === menu.index;
    return `
      <li class="${selected ? 'selected' : ''}">
        <span class="lcd-menu-label">${selected ? '&gt; ' : '&nbsp;&nbsp;'}${escapeHtml(item.label)}</span>
        ${item.open ? '<span class="lcd-menu-arrow">›</span>' : ''}
      </li>`;
  }).join('');
}

/** Show the menu: at the top level, or (from Now Playing) the list you were last browsing */
async function openMenu(toRoot: boolean) {
  if (toRoot) menuStack = [];
  currentMenu();
  currentLcdState = await bridge.controlLcd('menu_mode');
  renderLcd(currentLcdState);
}

function menuMove(delta: number) {
  const menu = currentMenu();
  menu.index = Math.min(Math.max(menu.index + delta, 0), menu.items.length - 1);
  renderLcdMenu();
}

/** Jump to the next item starting with `letter` (wraps), for typing on the roller */
function menuJumpToLetter(letter: string) {
  const menu = currentMenu();
  const n = menu.items.length;
  const l = letter.toLowerCase();
  for (let step = 1; step <= n; step++) {
    const i = (menu.index + step) % n;
    if (menu.items[i].label.trim().toLowerCase().startsWith(l)) {
      menu.index = i;
      renderLcdMenu();
      return;
    }
  }
}

async function menuSelect() {
  const menu = currentMenu();
  const item = menu.items[menu.index];
  if (!item) return;
  if (item.open) {
    menuStack.push(item.open());
    renderLcdMenu();
  } else if (item.play) {
    await playFromQueue(item.play.queue, item.play.index);
  }
}

async function menuBack() {
  if (menuStack.length > 1) {
    menuStack.pop();
    renderLcdMenu();
  } else {
    currentLcdState = await bridge.controlLcd('now_playing_mode');
    renderLcd(currentLcdState);
  }
}

// Playback Ticker Simulation
function startPlaybackTicker() {
  if (playbackInterval) clearInterval(playbackInterval);

  playbackInterval = setInterval(() => {
    if (currentLcdState && currentLcdState.is_playing && currentLcdState.screen_mode === 'now_playing') {
      const active = activeTrack();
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
    case 'WMA': return 'audio/wav'; // the app's audio engine can't play WMA, so the backend converts it to WAV
    default: return null;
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
  const active = activeTrack();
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
      if (currentLcdState?.is_playing && activeTrack()?.id === id) {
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
/** Start `queue[index]` and make `queue` what next/previous step through */
async function playFromQueue(queue: Track[], index: number) {
  const track = queue[index];
  if (!track) return;
  playQueue = queue;
  activeTrackIndex = index;
  // An explicit play retries a track whose copy failed before
  if (failedAudioTrackId === track.id) failedAudioTrackId = null;
  currentLcdState = await bridge.controlLcd('select_track', track.id.toString());
  renderLcd(currentLcdState);
  syncDeviceAudio();
}

// ▶ in the table: queue the rows as shown (the selected album/artist/playlist, after search)
(window as any).playTrackOnDj = async (trackId: number) => {
  const queue = [...lastRenderedTracks];
  const index = queue.findIndex(t => t.id === trackId);
  if (index !== -1) await playFromQueue(queue, index);
};

// ---------- Copy songs from the player to a folder on the computer ----------
let backupStatus: BackupStatus | null = null;
let backupPollTimer: ReturnType<typeof setInterval> | null = null;
const BACKUP_DEST_KEY = 'dellDj.backupDest';

function plural(n: number, word: string): string {
  return `${n.toLocaleString()} ${word}${n === 1 ? '' : 's'}`;
}

function totalSize(tracks: Track[]): number {
  return tracks.reduce((sum, t) => sum + (t.filesize_bytes || 0), 0);
}

/** e.g. 'Artist "Muse"', 'All tracks matching "live"' */
function describeCurrentView(): string {
  const query = ((document.getElementById('track-search-input') as HTMLInputElement)?.value || '').trim();
  let view = 'All tracks';
  if (browseKey !== 'all' && browseSelection !== null) {
    const kind = { artist: 'Artist', album: 'Album', genre: 'Genre', playlist: 'Playlist' }[browseKey];
    const label = browseKey === 'playlist'
      ? currentPlaylists.find(p => String(p.id) === browseSelection)?.name ?? browseSelection
      : browseSelection;
    view = `${kind} "${label}"`;
  } else if (browseKey === 'playlist') {
    view = 'Songs in any playlist';
  }
  return query ? `${view} matching "${query}"` : view;
}

async function openBackupDialog() {
  if (!isHardwareActive()) {
    showToast('Connect your Dell DJ to copy songs from it.', 'info');
    return;
  }
  if (tracksLoading || currentTracks.length === 0) {
    showToast("Wait for the player's songs to finish loading first.", 'info');
    return;
  }
  if (backupStatus?.running) {
    showToast('A copy is already running; its progress is shown at the top.', 'info');
    return;
  }

  const modal = document.getElementById('backup-modal');
  const viewRadio = document.querySelector<HTMLInputElement>('input[name="backup-scope"][value="view"]');
  const allRadio = document.querySelector<HTMLInputElement>('input[name="backup-scope"][value="all"]');
  const viewLabel = document.getElementById('backup-scope-view');
  const allLabel = document.getElementById('backup-scope-all');
  const destInput = document.getElementById('backup-dest-input') as HTMLInputElement | null;
  if (!modal || !viewRadio || !allRadio || !destInput) return;

  const shown = lastRenderedTracks;
  if (viewLabel) {
    viewLabel.textContent = shown.length > 0
      ? `${describeCurrentView()}: ${plural(shown.length, 'song')}, ${formatBytes(totalSize(shown))}`
      : 'Nothing is shown in the track list right now';
  }
  if (allLabel) allLabel.textContent = `${plural(currentTracks.length, 'song')}, ${formatBytes(totalSize(currentTracks))}`;
  viewRadio.disabled = shown.length === 0;
  if (shown.length === 0) allRadio.checked = true;

  if (!destInput.value.trim()) {
    destInput.value = localStorage.getItem(BACKUP_DEST_KEY) || (await bridge.defaultBackupFolder());
  }
  modal.style.display = 'flex';
  document.getElementById('backup-start')?.focus();
}

function closeBackupDialog() {
  const modal = document.getElementById('backup-modal');
  if (modal) modal.style.display = 'none';
}

function setupBackupDialog() {
  document.getElementById('btn-copy-to-computer')?.addEventListener('click', () => openBackupDialog());
  document.getElementById('backup-close')?.addEventListener('click', closeBackupDialog);
  document.getElementById('backup-cancel')?.addEventListener('click', closeBackupDialog);
  document.getElementById('backup-modal')?.addEventListener('keydown', e => {
    if (e.key === 'Escape') closeBackupDialog();
  });

  document.getElementById('backup-browse')?.addEventListener('click', async () => {
    const destInput = document.getElementById('backup-dest-input') as HTMLInputElement | null;
    try {
      const picked = await bridge.pickFolder(destInput?.value.trim());
      if (picked && destInput) destInput.value = picked;
    } catch (err) {
      showToast(`Couldn't open the folder picker: ${err}`, 'error');
    }
  });

  document.getElementById('backup-start')?.addEventListener('click', async () => {
    const destInput = document.getElementById('backup-dest-input') as HTMLInputElement | null;
    const dest = destInput?.value.trim() ?? '';
    if (!dest) {
      showToast('Choose a folder to save the songs in.', 'info');
      return;
    }
    const scope = document.querySelector<HTMLInputElement>('input[name="backup-scope"]:checked')?.value;
    const tracks = scope === 'all' ? currentTracks : lastRenderedTracks;
    const exportPlaylists = (document.getElementById('backup-playlists') as HTMLInputElement | null)?.checked ?? true;
    try {
      await bridge.startBackup(tracks.map(t => t.id), dest, exportPlaylists);
      localStorage.setItem(BACKUP_DEST_KEY, dest);
      closeBackupDialog();
      startBackupPolling();
    } catch (err) {
      showToast(`${err}`, 'error', 8000);
    }
  });

  document.getElementById('device-activity-stop')?.addEventListener('click', async () => {
    await bridge.cancelBackup();
    pollBackup();
  });
}

function startBackupPolling() {
  if (backupPollTimer) return;
  pollBackup();
  backupPollTimer = setInterval(pollBackup, 1000);
}

async function pollBackup() {
  let status: BackupStatus | null = null;
  try {
    status = await bridge.getBackupStatus();
  } catch {
    return;
  }
  if (!status) return;
  backupStatus = status;
  updateDeviceActivity();
  if (!status.running && backupPollTimer) {
    clearInterval(backupPollTimer);
    backupPollTimer = null;
    await showBackupSummary(status);
  }
}

async function showBackupSummary(b: BackupStatus) {
  const lines: string[] = [];
  lines.push(b.copied > 0
    ? `Copied ${plural(b.copied, 'song')} to ${b.dest}.`
    : `No new songs were copied to ${b.dest}.`);
  if (b.skipped > 0) lines.push(`${plural(b.skipped, 'song')} ${b.skipped === 1 ? 'was' : 'were'} already there.`);
  if (b.playlists_written > 0) lines.push(`Saved ${plural(b.playlists_written, 'playlist')}.`);
  if (b.drm_protected > 0) {
    lines.push('', `${plural(b.drm_protected, 'WMA song')} ${b.drm_protected === 1 ? 'is' : 'are'} copy-protected (DRM), like songs bought from online stores at the time. ${b.drm_protected === 1 ? "It was" : "They were"} saved, but probably won't play anywhere except the Dell DJ.`);
  }
  if (b.failed.length > 0) {
    lines.push('', `${plural(b.failed.length, 'song')} couldn't be copied:`);
    b.failed.slice(0, 5).forEach(f => lines.push(`• ${f.title}: ${f.error}`));
    if (b.failed.length > 5) lines.push(`…and ${b.failed.length - 5} more (see Logs).`);
  }
  if (b.stopped_reason) lines.push('', b.stopped_reason);
  else if (b.cancelled) lines.push('', 'Start the copy again any time to pick up where it stopped.');

  const title = b.stopped_reason ? 'Copy interrupted' : b.cancelled ? 'Copy stopped' : 'Copy finished';
  backupStatus = null;
  updateDeviceActivity();
  const open = await confirmDialog({
    title,
    message: lines.join('\n'),
    confirmLabel: 'Open folder',
    confirmClass: 'btn-primary',
    cancelLabel: 'Close',
  });
  if (open) {
    bridge.openFolder(b.dest).catch(err => showToast(`Couldn't open the folder: ${err}`, 'error'));
  }
}

/**
 * In-app confirmation dialog. Cancel has focus, so Enter or Esc never confirms by accident;
 * clicking outside the dialog also cancels. Resolves true only for the confirm button.
 */
function confirmDialog(opts: {
  title: string;
  message: string;
  confirmLabel: string;
  confirmClass?: string; // default 'btn-danger'
  cancelLabel?: string; // default 'Cancel'
}): Promise<boolean> {
  const modal = document.getElementById('confirm-modal');
  const titleEl = document.getElementById('confirm-title');
  const messageEl = document.getElementById('confirm-message');
  const okBtn = document.getElementById('confirm-ok') as HTMLButtonElement | null;
  const cancelBtn = document.getElementById('confirm-cancel') as HTMLButtonElement | null;
  if (!modal || !titleEl || !messageEl || !okBtn || !cancelBtn) {
    return Promise.resolve(false);
  }

  titleEl.textContent = opts.title;
  messageEl.textContent = opts.message;
  okBtn.textContent = opts.confirmLabel;
  okBtn.className = `btn ${opts.confirmClass ?? 'btn-danger'}`;
  cancelBtn.textContent = opts.cancelLabel ?? 'Cancel';
  const previousFocus = document.activeElement as HTMLElement | null;
  modal.style.display = 'flex';
  cancelBtn.focus();

  return new Promise(resolve => {
    const finish = (result: boolean) => {
      modal.style.display = 'none';
      okBtn.removeEventListener('click', onOk);
      cancelBtn.removeEventListener('click', onCancel);
      modal.removeEventListener('click', onBackdrop);
      document.removeEventListener('keydown', onKey, true);
      previousFocus?.focus?.();
      resolve(result);
    };
    const onOk = () => finish(true);
    const onCancel = () => finish(false);
    const onBackdrop = (e: MouseEvent) => {
      if (e.target === modal) finish(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        finish(false);
      } else if (e.key === 'Tab') {
        // Keep focus inside the dialog
        e.preventDefault();
        (document.activeElement === cancelBtn ? okBtn : cancelBtn).focus();
      }
    };
    okBtn.addEventListener('click', onOk);
    cancelBtn.addEventListener('click', onCancel);
    modal.addEventListener('click', onBackdrop);
    document.addEventListener('keydown', onKey, true);
  });
}

(window as any).deleteTrackPrompt = async (trackId: number) => {
  const track = currentTracks.find(t => t.id === trackId);
  const name = track ? `"${track.title}"${track.artist ? ` by ${track.artist}` : ''}` : 'this track';
  const onDevice = isHardwareActive();
  const confirmed = await confirmDialog({
    title: onDevice ? 'Delete from your Dell DJ?' : 'Delete from the simulated player?',
    message: onDevice
      ? `${name} will be permanently removed from the player's hard drive.\n\nThis can't be undone, and the player has no trash to restore it from.`
      : `${name} will be removed from the simulated Dell DJ.`,
    confirmLabel: 'Delete track',
  });
  if (confirmed) {
    try {
      await bridge.deleteTrack(trackId);
      if (onDevice) {
        // Drop it locally rather than re-reading the whole library from the device
        const playingId = activeTrack()?.id;
        currentTracks = currentTracks.filter(t => t.id !== trackId);
        if (playQueue) {
          playQueue = playQueue.filter(t => t.id !== trackId);
          if (playQueue.length === 0) playQueue = null;
        }
        const queue = queueTracks();
        const idx = playingId === undefined ? -1 : queue.findIndex(t => t.id === playingId);
        activeTrackIndex = idx !== -1 ? idx : Math.min(activeTrackIndex, Math.max(queue.length - 1, 0));
        renderTracksTable();
        renderLibraryBrowser();
        setCountLoading('tab-tracks-count', false, currentTracks.length);
        updateStorageBar();
      } else {
        await refreshTracks();
      }
      await refreshDeviceStatus();
      showToast(`Deleted ${name}.`, 'success', 3000);
    } catch (err) {
      showToast(`${err}`, 'error', 8000);
    }
  }
};

(window as any).deletePlaylistPrompt = async (playlistId: number) => {
  const playlist = currentPlaylists.find(p => p.id === playlistId);
  const name = playlist ? `"${playlist.name}"` : 'This playlist';
  const onDevice = isHardwareActive();
  const confirmed = await confirmDialog({
    title: onDevice ? 'Delete playlist from your Dell DJ?' : 'Delete playlist?',
    message: onDevice
      ? `The playlist ${name} will be permanently removed from the player. The songs in it stay on the player.\n\nThis can't be undone.`
      : `The playlist ${name} will be removed from the simulated Dell DJ. The songs in it stay.`,
    confirmLabel: 'Delete playlist',
  });
  if (confirmed) {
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
  const queue = queueTracks();
  if (queue.length === 0) return;
  activeTrackIndex = (activeTrackIndex + 1) % queue.length;
  const nextTrack = queue[activeTrackIndex];
  if (nextTrack) {
    currentLcdState = await bridge.controlLcd('select_track', nextTrack.id.toString());
    renderLcd(currentLcdState);
    syncDeviceAudio(opts?.auto ? 0 : SKIP_SETTLE_MS);
  }
};

(window as any).prevTrack = async () => {
  const queue = queueTracks();
  if (queue.length === 0) return;
  activeTrackIndex = (activeTrackIndex - 1 + queue.length) % queue.length;
  const prevTrack = queue[activeTrackIndex];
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
    renderTracksTable();
    renderLibraryBrowser();
  });

  setupLibraryBrowser();
  setupBackupDialog();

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

  // Home: top of the menu. Back: up one level, or from Now Playing to the list you came from.
  document.getElementById('hw-btn-home')?.addEventListener('click', async () => {
    await openMenu(true);
  });

  document.getElementById('hw-btn-back')?.addEventListener('click', async () => {
    if (currentLcdState?.screen_mode === 'menu') {
      await menuBack();
    } else {
      await openMenu(false);
    }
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
    } else if (currentLcdState?.screen_mode === 'menu') {
      // Spinning quickly speeds up: steps within 120ms of each other move further
      const now = Date.now();
      rollerStreak = now - lastRollerStep < 120 ? rollerStreak + 1 : 0;
      lastRollerStep = now;
      const stride = rollerStreak > 12 ? 10 : rollerStreak > 5 ? 3 : 1;
      menuMove(direction === 'down' ? stride : -stride);
    }
  };
  let lastRollerStep = 0;
  let rollerStreak = 0;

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
      await menuSelect();
    } else {
      await togglePlayPause();
    }
  });

  // 4. Keyboard Navigation (Arrow Keys + Enter/Space; letters jump through menu lists)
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
        await menuSelect();
      } else {
        await togglePlayPause();
      }
    } else if (e.key === 'Backspace' || e.key === 'Escape') {
      e.preventDefault();
      if (currentLcdState?.screen_mode === 'menu') await menuBack();
    } else if (/^[a-z0-9]$/i.test(e.key) && currentLcdState?.screen_mode === 'menu') {
      e.preventDefault();
      menuJumpToLetter(e.key);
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
