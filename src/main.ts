// Dell Digital Jukebox Manager - Frontend Application
// Bundled so the app makes no requests to font servers
import '@fontsource-variable/inter';
// The player's LCD font, a pixel font
import '@fontsource/jersey-15';
import {
  formatDuration,
  formatLcdTime,
  formatBytes,
  escapeHtml,
  filterTracks,
  calculateStorage,
  getPlaylistTracks,
  addToPlaylistIds,
  removeFromPlaylistIds,
  getBatteryBars,
  calculateMarqueeDuration,
  formatTrackLength,
  formatBitrate,
  BacklightController,
  compareText,
  groupTracks,
  sortTracksForListing,
  visibleWindow,
  formatTimeLeft,
  markDuplicateSongs,
  markExistingPlaylists,
  isNewerVersion,
  songUploadSize,
  moveItem,
  dropIndex,
  CONVERT_BITRATES,
  DEFAULT_CONVERT_BITRATE,
  playlistSongKeys,
  trackIdsForSongKeys,
  type BackupStatus,
  type FoundPlaylist,
  type FoundSong,
  type UploadStatus,
  type LibraryGroupKey,
  type Track,
  type Playlist,
  type DeviceStatus,
  type LcdDisplayState,
  type DriverStatus,
} from './utils';
import { BackendBridge, NOT_IN_APP } from './bridge';
import { ICONS } from './icons';
import { DEFAULT_CLEANUP, MAX_TAG_CHARS, TAG_FIELDS, proposeFixes } from './tagCleanup';
import type { CaseMode, CleanupOptions, TagEdit, TagField, TagFix } from './tagCleanup';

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

/** Show a message in the corner; returns a function that removes it */
function showToast(message: string, type: 'info' | 'success' | 'error' = 'info', durationMs: number = 5000): () => void {
  const container = document.getElementById('toast-container');
  if (!container) return () => {};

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
  return remove;
}

/**
 * A player command made during a transfer (songs being copied or added) runs once the song in
 * progress is done, which can take a while for a big file: say so if it doesn't answer promptly
 */
async function afterCurrentSong<T>(command: Promise<T>): Promise<T> {
  if (!backupStatus?.running && !uploadStatus?.running) return command;
  let dismiss: (() => void) | null = null;
  const timer = setTimeout(() => {
    dismiss = showToast('Waiting for the song being transferred to finish…', 'info', 0);
  }, 600);
  try {
    return await command;
  } finally {
    clearTimeout(timer);
    dismiss?.();
  }
}

// ---------- Update check ----------
const LATEST_RELEASE_API = 'https://api.github.com/repos/chrisyuska/dell-digital-jukebox-manager/releases/latest';
const UPDATE_CHECK_KEY = 'checkForUpdates';
let appVersion = '';

const CONVERT_BITRATE_KEY = 'convertBitrate';

/** The MP3 bitrate (kbps) songs the player can't play are converted at */
function convertBitrate(): number {
  const saved = Number(localStorage.getItem(CONVERT_BITRATE_KEY));
  return CONVERT_BITRATES.includes(saved) ? saved : DEFAULT_CONVERT_BITRATE;
}

function updateChecksOn(): boolean {
  return localStorage.getItem(UPDATE_CHECK_KEY) !== 'off';
}

/**
 * Ask GitHub for the latest release and show the update banner if it's newer. At startup
 * (`fromUser` false) nothing is said unless there's an update; asked for, it always answers.
 */
async function checkForUpdate(fromUser: boolean) {
  let tag = '';
  try {
    const response = await fetch(LATEST_RELEASE_API, {
      headers: { Accept: 'application/vnd.github+json' },
      signal: AbortSignal.timeout(10000),
    });
    if (!response.ok) throw new Error(`GitHub answered ${response.status}`);
    tag = String((await response.json()).tag_name ?? '');
  } catch (err) {
    console.warn('Update check failed:', err);
    if (fromUser) showToast("Couldn't check for updates. Are you online?", 'error');
    return;
  }
  if (!isNewerVersion(tag, appVersion)) {
    if (fromUser) showToast(`You have the latest version (v${appVersion}).`, 'success', 4000);
    return;
  }
  const msg = document.getElementById('update-msg');
  if (msg) msg.textContent = `Version ${tag.replace(/^v/, '')} is out (you have ${appVersion}).`;
  const banner = document.getElementById('update-banner');
  if (banner) banner.style.display = 'flex';
  const settings = document.getElementById('settings-modal');
  if (fromUser && settings) settings.style.display = 'none';
}

function setupUpdateCheck() {
  const toggles = document.querySelectorAll<HTMLInputElement>('.update-check-toggle');
  toggles.forEach(toggle => {
    toggle.checked = updateChecksOn();
    toggle.addEventListener('change', () => {
      localStorage.setItem(UPDATE_CHECK_KEY, toggle.checked ? 'on' : 'off');
      toggles.forEach(other => (other.checked = toggle.checked));
    });
  });
  document.getElementById('btn-update-download')?.addEventListener('click', () => {
    bridge.openReleasesPage().catch(err => showToast(`Couldn't open the web browser: ${err}`, 'error'));
  });
  document.getElementById('btn-update-dismiss')?.addEventListener('click', () => {
    const banner = document.getElementById('update-banner');
    if (banner) banner.style.display = 'none';
  });
  document.getElementById('btn-check-updates')?.addEventListener('click', () => checkForUpdate(true));
}

// ---------- Menu and Settings ----------

/** The menu button at the top right, for Settings, the USB Setup Guide and Logs / Diagnostics */
function setupAppMenu() {
  const button = document.getElementById('btn-app-menu');
  const list = document.getElementById('app-menu-list');
  if (!button || !list) return;
  const items = () => [...list.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')];
  const setOpen = (open: boolean, focus = false) => {
    list.hidden = !open;
    button.setAttribute('aria-expanded', String(open));
    if (open && focus) items()[0]?.focus();
  };
  button.addEventListener('click', () => setOpen(list.hidden, true));
  // An item opens its screen with its own handler; the menu just closes
  list.addEventListener('click', e => {
    if ((e.target as HTMLElement).closest('[role="menuitem"]')) setOpen(false);
  });
  document.addEventListener('click', e => {
    if (!list.hidden && !(e.target as HTMLElement).closest('.app-menu')) setOpen(false);
  });
  list.addEventListener('keydown', e => {
    const all = items();
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'Escape') {
      setOpen(false);
      button.focus();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const step = e.key === 'ArrowDown' ? 1 : -1;
      all[(at + step + all.length) % all.length]?.focus();
    } else if (e.key === 'Tab') {
      setOpen(false);
    }
  });

  const settings = document.getElementById('settings-modal');
  const closeSettings = () => {
    if (settings) settings.style.display = 'none';
  };
  document.getElementById('btn-show-settings')?.addEventListener('click', () => {
    if (!settings) return;
    settings.style.display = 'flex';
    settings.querySelector<HTMLElement>('input, button:not(.modal-close)')?.focus();
  });
  document.getElementById('btn-close-settings')?.addEventListener('click', closeSettings);
  const bitrate = document.getElementById('settings-convert-bitrate') as HTMLSelectElement | null;
  if (bitrate) {
    bitrate.value = String(convertBitrate());
    bitrate.addEventListener('change', () => localStorage.setItem(CONVERT_BITRATE_KEY, bitrate.value));
  }
  settings?.addEventListener('keydown', e => {
    if (e.key === 'Escape') closeSettings();
  });
}

async function init() {
  if (!bridge.available) {
    // Opened with "npm run dev" in a browser: there's no backend to talk to
    const conn = document.getElementById('conn-text');
    if (conn) conn.textContent = 'Not running in the app';
    showToast(NOT_IN_APP, 'error', 0);
    return;
  }
  setupEventListeners();
  setupUpdateCheck();
  setupAppMenu();
  bridge.getAppVersion().then(version => {
    appVersion = version;
    for (const id of ['app-version', 'settings-version']) {
      const el = document.getElementById(id);
      if (el) el.textContent = `v${version}`;
    }
    if (updateChecksOn()) checkForUpdate(false);
  }).catch(() => {});
  // Status returns quickly (device info is read in the background), so we know right away
  // whether hardware is attached and can show loading placeholders for everything read over USB.
  await refreshDeviceStatus();

  // The startup size is a guess: once laid out, grow the window if the page needs a few more pixels
  requestAnimationFrame(() => {
    const overflow = document.documentElement.scrollHeight - window.innerHeight;
    if (overflow > 0) bridge.fitWindowToContent(document.documentElement.scrollHeight).catch(() => {});
  });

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

  // A copy to the computer, or songs being added, keep going if the page reloads: pick their progress back up
  bridge.getBackupStatus().then(status => {
    if (status?.running) {
      backupStatus = status;
      startBackupPolling();
    }
  }).catch(() => {});
  bridge.getUploadStatus().then(status => {
    if (status?.running) {
      uploadStatus = status;
      startUploadPolling();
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
  } else if (uploadStatus?.running) {
    const u = uploadStatus;
    const where = u.simulated ? 'the simulated player' : 'your Dell DJ';
    title = u.cancel_requested
      ? 'Stopping after this song…'
      : `Adding songs to ${where}… ${Math.min(u.done + 1, u.total).toLocaleString()} of ${u.total.toLocaleString()}`;
    const parts: string[] = [];
    if (u.current) parts.push(`${u.converting ? 'Converting ' : ''}${u.current} (${u.current_percent}%)`);
    if (u.send_secs > 5 && u.bytes_sent > 0) {
      const rate = u.bytes_sent / u.send_secs;
      parts.push(formatTimeLeft((u.bytes_total - u.bytes_done) / rate));
    }
    detail = parts.join(' · ');
  } else if (tracksLoading) {
    title = 'Reading your music library…';
    detail = 'Large libraries can take a minute or two.';
  } else if (playlistsLoading) {
    title = 'Reading playlists…';
    detail = 'Almost done.';
  }
  const busy = title !== '';
  // A long transfer (copy to the computer, or songs being added): progress bar and Stop button
  const transfer = backupStatus?.running ? backupStatus : uploadStatus?.running ? uploadStatus : null;
  const copying = !!transfer && !deviceInfoLoading && !audioLoading;

  const banner = document.getElementById('device-activity');
  if (banner) banner.hidden = !busy;
  const progress = document.getElementById('device-activity-progress');
  if (progress) progress.hidden = !copying;
  const fill = document.getElementById('device-activity-progress-fill');
  if (fill && copying && transfer) {
    // Within the song being sent too, so a few big files still show movement
    // (Converting moves nothing to the player yet)
    const current = transfer === uploadStatus && !uploadStatus.converting
      ? transfer.current_bytes * (transfer.current_percent / 100)
      : 0;
    const pct = transfer.bytes_total > 0 ? ((transfer.bytes_done + current) / transfer.bytes_total) * 100 : 0;
    fill.style.width = `${Math.min(100, pct)}%`;
  }
  const stopBtn = document.getElementById('device-activity-stop');
  if (stopBtn) stopBtn.hidden = !copying || !!transfer?.cancel_requested;
  const titleEl = document.getElementById('device-activity-title');
  if (titleEl && busy) titleEl.textContent = title;
  const detailEl = document.getElementById('device-activity-detail');
  if (detailEl && busy) detailEl.textContent = detail;

  const dot = document.querySelector('#conn-pill .pill-dot');
  dot?.classList.toggle('busy', busy);
  const connText = document.getElementById('conn-text');
  if (connText) {
    const sending = transfer === uploadStatus && !!transfer && !transfer.simulated;
    connText.textContent = sending ? 'Sending to Dell DJ…' : busy ? 'Reading from Dell DJ…' : currentStatus?.connection_mode ?? 'Checking device...';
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
let driverOs = '';
let dismissedDriverMessage: string | null = null;
let driverInstalling = false;

/** Windows can install the driver from here; elsewhere the button opens the setup steps */
function installButtonLabel(): string {
  return driverOs === 'windows' ? 'Install Driver' : 'Show Setup Steps';
}

async function refreshDriverStatus() {
  if (isRefreshingDriver) return;
  isRefreshingDriver = true;
  try {
    const driver = await bridge.checkDriverStatus();
    const banner = document.getElementById('driver-alert-banner');
    const titleEl = document.getElementById('driver-alert-title');
    const msgEl = document.getElementById('driver-alert-msg');
    const btnInstall = document.getElementById('btn-install-driver-banner');

    driverOs = driver.os;
    // Don't bring back a banner the user dismissed until its message changes
    const show = driver.needs_action && driver.message !== dismissedDriverMessage;
    if (banner && show) {
      banner.style.display = 'flex';
      if (titleEl) {
        titleEl.textContent = driver.os === 'windows' ? 'USB Driver Needed' : 'Setup Needed';
      }
      if (msgEl) {
        msgEl.textContent = driver.message;
      }
      if (btnInstall && !driverInstalling) {
        btnInstall.textContent = installButtonLabel();
      }
    } else if (banner) {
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
      currentTracks = await afterCurrentSong(bridge.getTracks());
      if (playQueue) {
        // Re-point the queue at the fresh track objects, dropping any that are gone
        const byId = new Map(currentTracks.map(t => [t.id, t]));
        playQueue = playQueue.map(t => byId.get(t.id)).filter((t): t is Track => !!t);
        if (playQueue.length === 0) playQueue = null;
      }
      const queue = queueTracks();
      const playingIdx = playingId === undefined ? -1 : queue.findIndex(t => t.id === playingId);
      // The simulator's demo starts on the song its LCD shows
      const bIdx = currentStatus?.is_simulated ? currentTracks.findIndex(t => t.title === 'The Blue Channel') : -1;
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
      currentPlaylists = await afterCurrentSong(bridge.getPlaylists());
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
    firmwareEl.textContent = status.firmware_version || '–';
  }
  const usbEl = document.getElementById('val-usb-id');
  if (usbEl) {
    usbEl.textContent = status.is_simulated ? 'Simulator (no player connected)' : status.usb_id || '–';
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
  if (badgeEl) badgeEl.textContent = modelBadge(status);

  updateStorageBar();
}

/** The header badge: which player this is */
function modelBadge(status: DeviceStatus): string {
  if (status.is_simulated) return 'Simulator';
  const size = status.model_name.match(/\b(\d+)GB\b/)?.[1];
  if (status.usb_id === '041E:4127') return 'Pocket DJ';
  if (status.usb_id === '041E:4126') return size ? `${size}GB (2nd Gen)` : '2nd Generation';
  return size ? `${size}GB (1st Gen)` : '1st Generation';
}

function updateStorageBar() {
  if (!currentStatus) return;
  const stats = calculateStorage(currentTracks, currentStatus.total_space_mb, currentStatus.free_space_mb);

  const barAudio = document.getElementById('bar-audio');
  const barSystem = document.getElementById('bar-system');
  const fractionEl = document.getElementById('storage-fraction');
  const percentEl = document.getElementById('storage-percent');

  if (!stats.known) {
    // The player hasn't reported its capacity (still reading, or the tools are missing)
    if (barAudio) barAudio.style.width = '0%';
    if (barSystem) barSystem.style.width = '0%';
    if (fractionEl) fractionEl.textContent = 'Storage unknown';
    if (percentEl) percentEl.textContent = '';
    return;
  }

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
// Ticked songs, in the order they were ticked. Kept while browsing, so songs from several
// artists or albums can be gathered into one playlist.
const selectedTrackIds = new Set<number>();
let selectionAnchorId: number | null = null; // the last ticked row, for shift-click ranges

/** The playlist the table is showing, if it's showing one */
function viewedPlaylist(): Playlist | undefined {
  if (browseKey !== 'playlist' || browseSelection === null) return undefined;
  return currentPlaylists.find(p => String(p.id) === browseSelection);
}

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
  renderTracksRows();
  updateSelectionUi();
}

function renderTracksRows() {
  const tbody = document.getElementById('tracks-table-body');
  if (!tbody) return;

  if (tracksLoading) {
    const widths = [['70%', '55%', '60%'], ['50%', '40%', '45%'], ['80%', '60%', '50%'], ['60%', '45%', '70%']];
    const message = `
      <tr class="loading-message-row">
        <td colspan="9"><span class="activity-spinner small" aria-hidden="true"></span>Reading tracks from your Dell DJ…</td>
      </tr>`;
    tbody.innerHTML = message + Array.from({ length: 8 }, (_, i) => {
      const [title, artist, album] = widths[i % widths.length];
      return `
      <tr class="skeleton-row" aria-hidden="true">
        <td class="col-select"></td>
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
      ? (currentStatus?.tools_missing ? "Can't read the player: see USB Setup Guide in the menu." : 'No tracks on the player.')
      : 'No tracks match.';
    tbody.innerHTML = `<tr><td colspan="9" style="text-align: center; color: var(--text-muted); padding: 24px;">${message}</td></tr>`;
    return;
  }

  // In a playlist the row button takes the song out of the playlist instead of off the player
  const playlist = viewedPlaylist();
  const rowButton = (t: Track) => playlist
    ? `<button type="button" class="btn-table-action delete" title="Remove from this playlist (the song stays on the player)" aria-label="Remove ${escapeHtml(t.title)} from the playlist" data-action="remove" data-id="${t.id}">${ICONS.close}</button>`
    : `<button type="button" class="btn-table-action delete" title="Delete from the player" aria-label="Delete ${escapeHtml(t.title)}" data-action="delete" data-id="${t.id}">${ICONS.trash}</button>`;

  tbody.innerHTML = filtered.map((t, idx) => {
    const selected = selectedTrackIds.has(t.id);
    return `
    <tr data-track-id="${t.id}" class="${selected ? 'selected' : ''}">
      <td class="col-select"><input type="checkbox" data-id="${t.id}" aria-label="Select ${escapeHtml(t.title)}" ${selected ? 'checked' : ''} /></td>
      <td class="col-num">${t.track_nr || idx + 1}</td>
      <td class="col-title" title="${escapeHtml(t.title)}">${escapeHtml(t.title)}</td>
      <td class="col-artist" title="${escapeHtml(t.artist)}">${escapeHtml(t.artist)}</td>
      <td class="col-album" title="${escapeHtml(t.album)}">${escapeHtml(t.album)}</td>
      <td class="col-year">${t.year || '-'}</td>
      <td class="col-len">${formatTrackLength(t.length_sec)}</td>
      <td class="col-bitrate">${formatBitrate(t.bitrate_kbps)}</td>
      <td class="col-actions">
        <button type="button" class="btn-table-action" title="Play" aria-label="Play ${escapeHtml(t.title)}" data-action="play" data-id="${t.id}">${ICONS.play}</button>
        ${rowButton(t)}
      </td>
    </tr>`;
  }).join('');
}

/** Ticked songs that are still on the player, in the order they were ticked */
function selectedTracks(): Track[] {
  const byId = new Map(currentTracks.map(t => [t.id, t]));
  return [...selectedTrackIds].map(id => byId.get(id)).filter((t): t is Track => !!t);
}

function clearSelection() {
  selectedTrackIds.clear();
  selectionAnchorId = null;
  renderTracksTable();
}

/** The header checkbox and the actions for the ticked songs */
function updateSelectionUi() {
  if (!tracksLoading) {
    // Forget songs that have left the player
    const onPlayer = new Set(currentTracks.map(t => t.id));
    for (const id of selectedTrackIds) if (!onPlayer.has(id)) selectedTrackIds.delete(id);
  }

  const all = document.getElementById('select-all-tracks') as HTMLInputElement | null;
  if (all) {
    const shown = tracksLoading ? 0 : lastRenderedTracks.filter(t => selectedTrackIds.has(t.id)).length;
    all.disabled = tracksLoading || lastRenderedTracks.length === 0;
    all.checked = shown > 0 && shown === lastRenderedTracks.length;
    all.indeterminate = shown > 0 && shown < lastRenderedTracks.length;
  }

  const count = tracksLoading ? 0 : selectedTrackIds.size;
  const bar = document.getElementById('selection-actions');
  if (bar) bar.hidden = count === 0;
  const label = document.getElementById('selection-count');
  if (label) {
    const hidden = count - lastRenderedTracks.filter(t => selectedTrackIds.has(t.id)).length;
    label.textContent = `${plural(count, 'song')} selected` + (hidden > 0 ? ` (${hidden.toLocaleString()} not shown)` : '');
  }
  const playlist = viewedPlaylist();
  const editViewed = document.getElementById('btn-edit-viewed-playlist');
  if (editViewed) editViewed.hidden = !playlist || count > 0;
  const remove = document.getElementById('btn-remove-from-playlist') as HTMLButtonElement | null;
  if (remove) {
    const inPlaylist = playlist ? playlist.track_ids.filter(id => selectedTrackIds.has(id)).length : 0;
    remove.hidden = inPlaylist === 0;
    remove.textContent = inPlaylist === count ? 'Remove from Playlist' : `Remove ${inPlaylist.toLocaleString()} from Playlist`;
  }
}

/** A click on a row's checkbox (already toggled); with Shift, the rows since the last click follow it */
function toggleTrackSelection(trackId: number, checked: boolean, range: boolean) {
  const ids = lastRenderedTracks.map(t => t.id);
  const from = range && selectionAnchorId !== null ? ids.indexOf(selectionAnchorId) : -1;
  const to = ids.indexOf(trackId);
  const span = from !== -1 && to !== -1 ? ids.slice(Math.min(from, to), Math.max(from, to) + 1) : [trackId];
  setRowsSelected(span, checked);
  selectionAnchorId = trackId;
}

/** Tick or untick rows without redrawing the table (which would lose keyboard focus) */
function setRowsSelected(ids: number[], selected: boolean) {
  const tbody = document.getElementById('tracks-table-body');
  for (const id of ids) {
    if (selected) selectedTrackIds.add(id);
    else selectedTrackIds.delete(id);
    const row = tbody?.querySelector<HTMLTableRowElement>(`tr[data-track-id="${id}"]`);
    row?.classList.toggle('selected', selected);
    const box = row?.querySelector<HTMLInputElement>('.col-select input');
    if (box) box.checked = selected;
  }
  updateSelectionUi();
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
    grid.innerHTML = `<div style="color: var(--text-muted); padding: 16px;">No playlists on the player.</div>`;
    return;
  }

  grid.innerHTML = playlists.map(pl => `
    <div class="playlist-card">
      <h5>${escapeHtml(pl.name)}</h5>
      <span>${pl.track_ids.length} Tracks</span>
      <div style="margin-top: 8px; display: flex; justify-content: space-between;">
        <button type="button" class="btn btn-secondary btn-xs" data-action="view" data-id="${pl.id}">View Tracks</button>
        <button type="button" class="btn btn-secondary btn-xs" data-action="edit" data-id="${pl.id}">Edit</button>
        <button type="button" class="btn btn-secondary btn-xs" style="color: var(--accent-danger);" data-action="delete" data-id="${pl.id}">Delete</button>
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

  // Battery: a connected player's own reading; the simulator's value otherwise
  const batteryEl = document.getElementById('lcd-battery');
  const batterySegments = document.querySelectorAll('#lcd-battery .bat-seg');
  const percent = currentStatus?.battery_percent;
  let filledBars: number;
  if (isHardwareActive()) {
    filledBars = percent == null ? 0 : getBatteryBars(percent);
    if (batteryEl) batteryEl.title = percent == null ? 'Battery: not read yet' : `Battery: ${percent}%`;
  } else {
    filledBars = Math.min(3, Math.max(0, lcd.battery_bars ?? 3));
    if (batteryEl) batteryEl.title = percent == null ? 'Battery' : `Battery: ${percent}%`;
  }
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
      playIcon.innerHTML = lcd.is_playing ? ICONS.play : ICONS.pause;
      playIcon.style.opacity = '1';
    }
  } else if (lcd.screen_mode === 'menu') {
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
  run?: () => Promise<void>; // anything else, e.g. going to Now Playing
}
interface MenuLevel {
  title: string;
  items: MenuItem[];
  index: number;
}

const LCD_MENU_ROWS = 6; // rows that fit on the 180px screen under the header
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
function musicLibraryLevel(): MenuLevel {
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
  ]);
}

/** The player's top-level menu. Play Mode, Voice Recordings and Settings aren't emulated yet. */
function rootMenu(): MenuLevel {
  return level('Menu', [
    { label: 'Music Library', open: musicLibraryLevel },
    { label: 'Now Playing', run: showNowPlaying },
    { label: 'Play Mode', open: () => level('Play Mode', []) },
    { label: 'Voice Recordings', open: () => level('Voice Recordings', []) },
    { label: 'Settings', open: () => level('Settings', []) },
    {
      label: 'Information',
      open: () => level('Information', [
        { label: `Owner: ${currentStatus?.owner_name ?? '–'}` },
        { label: `Firmware: ${currentStatus?.firmware_version ?? '–'}` },
        { label: `Tracks: ${currentTracks.length}` },
      ]),
    },
  ]);
}

async function showNowPlaying() {
  currentLcdState = await bridge.controlLcd('now_playing_mode');
  renderLcd(currentLcdState);
}

function currentMenu(): MenuLevel {
  if (menuStack.length === 0) menuStack = [rootMenu()];
  return menuStack[menuStack.length - 1];
}

function renderLcdMenu() {
  const menu = currentMenu();
  // Each list is titled in the screen's header: "Menu" at the top, then the item opened
  const modeLabel = document.getElementById('lcd-mode-label');
  if (modeLabel) modeLabel.textContent = menu.title;
  const list = document.getElementById('lcd-menu-list');
  if (!list) return;
  const { start, end } = visibleWindow(menu.items.length, menu.index, LCD_MENU_ROWS);
  // The selected row is shown inverted, like the player: no carets
  list.innerHTML = menu.items.slice(start, end).map((item, i) => `
      <li class="${start + i === menu.index ? 'selected' : ''}">
        <span class="lcd-menu-label">${escapeHtml(item.label)}</span>
      </li>`).join('');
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
  } else if (item.run) {
    await item.run();
  }
}

async function menuBack() {
  if (menuStack.length > 1) {
    menuStack.pop();
    renderLcdMenu();
  } else {
    await showNowPlaying();
  }
}

// Playback Ticker Simulation
function startPlaybackTicker() {
  if (playbackInterval) clearInterval(playbackInterval);

  playbackInterval = setInterval(() => {
    if (isScanning()) return; // the scan moves the clock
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
        nextTrack({ auto: true });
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
// The next song, copied while the current one finishes so it starts straight away
const PREFETCH_BEFORE_END_SEC = 10;
let prefetched: { id: number; bytes: Promise<ArrayBuffer>; state: 'copying' | 'ready' | 'failed' } | null = null;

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
  prefetched = null;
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

  // Use the copy made ahead of time, if this is the song that was prefetched
  const early = prefetched?.id === id && prefetched.state !== 'failed' ? prefetched : null;
  if (early) prefetched = null;

  audioLoadInFlight = true;
  if (early?.state !== 'ready') {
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
  }

  try {
    const bytes = await (early
      // A failed prefetch gets one more try, which reports the error if it fails again
      ? early.bytes.catch(() => afterCurrentSong(bridge.getTrackAudio(id)))
      : afterCurrentSong(bridge.getTrackAudio(id)));
    // Only use it if it's still the selected track
    if (wantedAudioTrackId === id && isHardwareActive()) {
      if (audioUrl) URL.revokeObjectURL(audioUrl);
      audioUrl = URL.createObjectURL(new Blob([bytes], { type: mime }));
      deviceAudio.src = audioUrl;
      audioTrackId = id;
      // Start where the clock is, in case the song was scanned forward while it was copying
      if (activeTrack()?.id === id && currentLcdState && currentLcdState.elapsed_sec > 0) {
        deviceAudio.currentTime = currentLcdState.elapsed_sec;
      }
      if (isScanning()) return; // the scan's end starts playback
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
  nextTrack({ auto: true });
});

/**
 * Near the end of a song, copy the next one in the queue off the player, so it starts as soon as
 * this one ends instead of after a few seconds of copying. One song is kept ahead, in memory.
 */
function prefetchNextSong() {
  if (!isHardwareActive() || audioLoadInFlight || backupStatus?.running || uploadStatus?.running) return;
  if (audioTrackId === null || activeTrack()?.id !== audioTrackId) return;
  if (!Number.isFinite(deviceAudio.duration)
    || deviceAudio.duration - deviceAudio.currentTime > PREFETCH_BEFORE_END_SEC) return;
  const queue = queueTracks();
  const next = queue[(activeTrackIndex + 1) % queue.length];
  if (!next || next.id === audioTrackId || next.id === failedAudioTrackId || !audioMime(next)) return;
  // Already done or tried, or another copy is still going (the player does one thing at a time)
  if (prefetched?.id === next.id || prefetched?.state === 'copying') return;

  const entry: NonNullable<typeof prefetched> = { id: next.id, bytes: bridge.getTrackAudio(next.id), state: 'copying' };
  prefetched = entry;
  entry.bytes.then(
    () => { entry.state = 'ready'; },
    err => {
      entry.state = 'failed';
      console.warn(`Couldn't copy "${next.title}" ahead of time:`, err);
    },
  );
}
deviceAudio.addEventListener('timeupdate', prefetchNextSong);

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
async function playTrackOnDj(trackId: number) {
  const queue = [...lastRenderedTracks];
  const index = queue.findIndex(t => t.id === trackId);
  if (index !== -1) await playFromQueue(queue, index);
}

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
    if (uploadStatus?.running) {
      await bridge.cancelUpload();
      pollUpload();
    } else {
      await bridge.cancelBackup();
      pollBackup();
    }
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

// ---------- Add songs from the computer to the player ----------
let uploadStatus: UploadStatus | null = null;
let uploadPollTimer: ReturnType<typeof setInterval> | null = null;
/** Songs picked so far in the Add Songs dialog, and what was left out */
let pickedSongs: FoundSong[] = [];
/** Playlist files picked (or found in folders picked) in the Add Songs dialog */
let pickedPlaylists: FoundPlaylist[] = [];
/** Playlists to make once the songs being added are on the player: their songs by song key */
let pendingPlaylists: { name: string; keys: string[] }[] = [];
let pickedLeftOut = { otherAudio: 0, otherKinds: [] as string[], tooBig: 0 };
let scanningSongs = false;

/** Songs listed in the dialog; more are summed up in one line */
const ADD_SONGS_LIST_MAX = 200;

/** The picked songs that will be sent, after skipping ones the player has (if that's ticked) */
function songsToAdd(): FoundSong[] {
  const skip = (document.getElementById('add-songs-skip-dupes') as HTMLInputElement | null)?.checked ?? true;
  return markDuplicateSongs(pickedSongs, currentTracks)
    .filter(p => !(skip && p.duplicate))
    .map(p => p.song);
}

/** The picked playlists that will be made: ones whose name the player doesn't have, with songs */
function playlistsToAdd(): FoundPlaylist[] {
  return markExistingPlaylists(pickedPlaylists, currentPlaylists)
    .filter(p => !p.exists && p.playlist.songs.length > 0)
    .map(p => p.playlist);
}

/** "12 songs and 2 playlists" */
function songsAndPlaylists(songs: number, playlists: number): string {
  const parts = [];
  if (songs > 0 || playlists === 0) parts.push(plural(songs, 'song'));
  if (playlists > 0) parts.push(plural(playlists, 'playlist'));
  return parts.join(' and ');
}

function openAddSongsDialog() {
  if (uploadStatus?.running) {
    showToast('Songs are already being added; their progress is shown at the top.', 'info');
    return;
  }
  if (backupStatus?.running) {
    showToast('Wait for the copy to the computer to finish first.', 'info');
    return;
  }
  if (currentStatus?.tools_missing) {
    showToast("Can't reach the player: see USB Setup Guide in the menu.", 'error');
    return;
  }
  if (tracksLoading) {
    showToast("Wait for the player's songs to finish loading first.", 'info');
    return;
  }
  pickedSongs = [];
  pickedPlaylists = [];
  pickedLeftOut = { otherAudio: 0, otherKinds: [], tooBig: 0 };
  const title = document.getElementById('add-songs-title');
  if (title) title.textContent = isHardwareActive() ? 'Add songs to your Dell DJ' : 'Add songs to the simulated Dell DJ';
  renderAddSongs();
  const modal = document.getElementById('add-songs-modal');
  if (modal) modal.style.display = 'flex';
  document.getElementById('add-songs-files')?.focus();
}

function closeAddSongsDialog() {
  const modal = document.getElementById('add-songs-modal');
  if (modal) modal.style.display = 'none';
}

/** Look for songs in what was just picked and add them to the dialog's list */
async function addPickedPaths(paths: string[]) {
  if (paths.length === 0) return;
  scanningSongs = true;
  renderAddSongs();
  try {
    const result = await bridge.scanSongs(paths);
    const known = new Set(pickedSongs.map(s => s.path));
    pickedSongs.push(...result.songs.filter(s => !known.has(s.path)));
    const knownPlaylists = new Set(pickedPlaylists.map(p => p.path));
    pickedPlaylists.push(...result.playlists.filter(p => !knownPlaylists.has(p.path)));
    pickedLeftOut.otherAudio += result.other_audio;
    pickedLeftOut.tooBig += result.too_big;
    for (const kind of result.other_kinds) {
      if (!pickedLeftOut.otherKinds.includes(kind)) pickedLeftOut.otherKinds.push(kind);
    }
  } catch (err) {
    showToast(`Couldn't look for songs: ${err}`, 'error', 8000);
  } finally {
    scanningSongs = false;
    renderAddSongs();
  }
}

function renderAddSongs() {
  const count = document.getElementById('add-songs-count');
  const clear = document.getElementById('add-songs-clear');
  const list = document.getElementById('add-songs-list');
  const notes = document.getElementById('add-songs-notes');
  const start = document.getElementById('add-songs-start') as HTMLButtonElement | null;
  const skip = (document.getElementById('add-songs-skip-dupes') as HTMLInputElement | null)?.checked ?? true;
  if (!count || !clear || !list || !notes || !start) return;

  const marked = markDuplicateSongs(pickedSongs, currentTracks);
  const toAdd = songsToAdd();
  const kbps = convertBitrate();
  const bytes = toAdd.reduce((sum, s) => sum + songUploadSize(s, kbps), 0);
  const converting = toAdd.filter(s => s.convert_from).length;
  const duplicates = marked.filter(m => m.duplicate).length;
  const markedPlaylists = markExistingPlaylists(pickedPlaylists, currentPlaylists);
  const playlists = playlistsToAdd();
  const nothingPicked = pickedSongs.length === 0 && pickedPlaylists.length === 0;

  if (scanningSongs) {
    count.textContent = 'Looking for songs…';
  } else if (pickedSongs.length === 0 && playlists.length === 0) {
    count.textContent = pickedLeftOut.otherAudio > 0 || pickedPlaylists.length > 0
      ? 'No songs the Dell DJ can play were found'
      : 'No songs chosen yet';
  } else {
    count.textContent = `${songsAndPlaylists(toAdd.length, playlists.length)} to add, ${formatBytes(bytes)}`;
  }
  clear.hidden = nothingPicked || scanningSongs;

  list.hidden = nothingPicked;
  const playlistItems = markedPlaylists.map(({ playlist, exists }) => {
    const n = playlist.songs.length;
    const tag = exists ? 'playlist already on the player, skipped'
      : n === 0 ? 'playlist with no songs found, skipped'
      : `playlist of ${plural(n, 'song')}`;
    return `<li class="${exists || n === 0 ? 'skipped' : ''}" title="${escapeHtml(playlist.path)}">
      <span>${escapeHtml(playlist.name)}</span>
      <span class="add-songs-tag">${escapeHtml(tag)}</span>
    </li>`;
  }).join('');
  const shown = marked.slice(0, ADD_SONGS_LIST_MAX);
  list.innerHTML = playlistItems + shown.map(({ song, duplicate }) => {
    const size = formatBytes(songUploadSize(song, kbps));
    const tag = duplicate ? (skip ? 'already on the player, skipped' : 'already on the player')
      : song.convert_from ? `${song.convert_from} → MP3, about ${size}`
      : size;
    return `<li class="${duplicate && skip ? 'skipped' : ''}" title="${escapeHtml(song.path)}">
      <span>${escapeHtml(song.artist)} – ${escapeHtml(song.title)}</span>
      <span class="add-songs-tag">${escapeHtml(tag)}</span>
    </li>`;
  }).join('') + (marked.length > shown.length
    ? `<li><span class="add-songs-tag">…and ${(marked.length - shown.length).toLocaleString()} more</span></li>`
    : '');

  const lines: string[] = [];
  if (duplicates > 0) {
    lines.push(`${plural(duplicates, 'song')} ${duplicates === 1 ? 'is' : 'are'} already on the player${skip ? ' and will be skipped' : ''}.`);
  }
  if (converting > 0) {
    lines.push(`${plural(converting, 'song')} will be converted to MP3 at ${kbps} kbps (change this in Settings).`);
  }
  const playlistsOnPlayer = markedPlaylists.filter(p => p.exists).length;
  if (playlistsOnPlayer > 0) {
    lines.push(`${plural(playlistsOnPlayer, 'playlist')} with ${playlistsOnPlayer === 1 ? 'that name is' : 'those names are'} already on the player and will be skipped.`);
  }
  const missingFromPlaylists = playlists.reduce((sum, p) => sum + p.missing, 0);
  if (missingFromPlaylists > 0) {
    lines.push(`${plural(missingFromPlaylists, 'song')} listed in playlists couldn't be found or can't be played, and will be left out of them.`);
  }
  if (pickedLeftOut.otherAudio > 0) {
    const kinds = pickedLeftOut.otherKinds.join(', ');
    lines.push(`${plural(pickedLeftOut.otherAudio, 'file')} left out: the Dell DJ can't play ${kinds} files.`);
  }
  if (pickedLeftOut.tooBig > 0) {
    lines.push(`${plural(pickedLeftOut.tooBig, 'file')} left out: bigger than the player takes (4 GB).`);
  }
  const freeMb = currentStatus?.total_space_mb ? currentStatus.free_space_mb : null;
  const tooFull = freeMb !== null && bytes / (1024 * 1024) >= freeMb;
  if (tooFull) {
    lines.push(`<span class="add-songs-warning">That's more than the ${freeMb!.toLocaleString()} MB free on the player.</span>`);
  }
  notes.hidden = lines.length === 0;
  notes.innerHTML = lines.map(l => (l.startsWith('<span') ? l : escapeHtml(l))).join('<br />');

  const nothingToAdd = toAdd.length === 0 && playlists.length === 0;
  start.disabled = scanningSongs || nothingToAdd || tooFull;
  start.textContent = nothingToAdd ? 'Add songs' : `Add ${songsAndPlaylists(toAdd.length, playlists.length)}`;
}

async function startUpload(paths: string[]) {
  try {
    await bridge.startUpload(paths, convertBitrate());
    startUploadPolling();
    return true;
  } catch (err) {
    showToast(`${err}`, 'error', 8000);
    return false;
  }
}

function setupAddSongsDialog() {
  document.getElementById('btn-add-songs')?.addEventListener('click', () => openAddSongsDialog());
  document.getElementById('add-songs-close')?.addEventListener('click', closeAddSongsDialog);
  document.getElementById('add-songs-cancel')?.addEventListener('click', closeAddSongsDialog);
  document.getElementById('add-songs-modal')?.addEventListener('keydown', e => {
    if (e.key === 'Escape') closeAddSongsDialog();
  });
  document.getElementById('add-songs-skip-dupes')?.addEventListener('change', renderAddSongs);
  document.getElementById('add-songs-clear')?.addEventListener('click', () => {
    pickedSongs = [];
    pickedPlaylists = [];
    pickedLeftOut = { otherAudio: 0, otherKinds: [], tooBig: 0 };
    renderAddSongs();
  });

  const pick = (picker: () => Promise<string[]>) => async () => {
    if (scanningSongs) return;
    try {
      await addPickedPaths(await picker());
    } catch (err) {
      showToast(`Couldn't open the file picker: ${err}`, 'error');
    }
  };
  document.getElementById('add-songs-files')?.addEventListener('click', pick(() => bridge.pickSongFiles()));
  document.getElementById('add-songs-folders')?.addEventListener('click', pick(() => bridge.pickSongFolders()));

  document.getElementById('add-songs-start')?.addEventListener('click', async () => {
    const paths = songsToAdd().map(s => s.path);
    const playlists = playlistsToAdd();
    if (paths.length === 0 && playlists.length === 0) return;
    // Songs already on the player are found by their key too, so a playlist can use them
    pendingPlaylists = playlists.map(p => ({ name: p.name.trim(), keys: playlistSongKeys(p, pickedSongs) }));
    if (paths.length > 0) {
      if (await startUpload(paths)) closeAddSongsDialog();
      else pendingPlaylists = [];
      return;
    }
    closeAddSongsDialog();
    const made = await createPendingPlaylists();
    reportPlaylistsMade(made, made.created > 0
      ? `Added ${plural(made.created, 'playlist')} to ${isHardwareActive() ? 'your Dell DJ' : 'the simulated player'}.`
      : null);
  });
}

/** Make the playlists picked with the songs just added, from the songs now on the player */
async function createPendingPlaylists(): Promise<{ created: number; problems: string[] }> {
  const pending = pendingPlaylists;
  pendingPlaylists = [];
  let created = 0;
  const problems: string[] = [];
  for (const pl of pending) {
    const { ids, missing } = trackIdsForSongKeys(pl.keys, currentTracks);
    if (ids.length === 0) {
      problems.push(`The playlist "${pl.name}" wasn't made: none of its songs are on the player.`);
      continue;
    }
    try {
      await afterCurrentSong(bridge.createPlaylist(pl.name, ids));
      created++;
      if (missing > 0) {
        problems.push(`The playlist "${pl.name}" is missing ${plural(missing, 'song')} that couldn't be added.`);
      }
    } catch (err) {
      problems.push(`The playlist "${pl.name}" wasn't made: ${err}`);
    }
  }
  if (pending.length > 0) await refreshPlaylists();
  return { created, problems };
}

/** Say how making playlists went, after `success` (if any) */
function reportPlaylistsMade(made: { problems: string[] }, success: string | null) {
  if (success) showToast(success, 'success', 4000);
  if (made.problems.length > 0) showToast(made.problems.join(' '), 'error', 10000);
}

function startUploadPolling() {
  if (uploadPollTimer) return;
  pollUpload();
  uploadPollTimer = setInterval(pollUpload, 1000);
}

async function pollUpload() {
  let status: UploadStatus | null = null;
  try {
    status = await bridge.getUploadStatus();
  } catch {
    return;
  }
  if (!status) return;
  uploadStatus = status;
  updateDeviceActivity();
  if (!status.running && uploadPollTimer) {
    clearInterval(uploadPollTimer);
    uploadPollTimer = null;
    await finishUpload(status);
  }
}

/** Show the new songs in the list, then say how it went */
async function finishUpload(u: UploadStatus) {
  uploadStatus = null;
  updateDeviceActivity();

  if (u.sent > 0) {
    if (isHardwareActive() && !u.simulated) {
      // Add them locally rather than re-reading the whole library from the player
      try {
        const added = await bridge.getUploadedTracks();
        const known = new Set(currentTracks.map(t => t.id));
        currentTracks = [...currentTracks, ...added.filter(t => !known.has(t.id))];
        renderTracksTable();
        renderLibraryBrowser();
        setCountLoading('tab-tracks-count', false, currentTracks.length);
        updateStorageBar();
      } catch {
        await refreshTracks();
      }
    } else {
      await refreshTracks();
    }
    await refreshDeviceStatus();
  }

  const where = u.simulated ? 'the simulated player' : 'your Dell DJ';
  if (u.failed.length === 0 && !u.cancelled && !u.stopped_reason) {
    const made = await createPendingPlaylists();
    reportPlaylistsMade(made, `Added ${songsAndPlaylists(u.sent, made.created)} to ${where}.`);
    return;
  }

  const lines: string[] = [];
  lines.push(u.sent > 0 ? `Added ${plural(u.sent, 'song')} to ${where}.` : 'No songs were added.');
  if (u.failed.length > 0) {
    lines.push('', `${plural(u.failed.length, 'song')} couldn't be added:`);
    u.failed.slice(0, 5).forEach(f => lines.push(`• ${f.title}: ${f.error}`));
    if (u.failed.length > 5) lines.push(`…and ${u.failed.length - 5} more (see Logs).`);
  }
  if (u.stopped_reason) lines.push('', u.stopped_reason);

  const title = u.stopped_reason ? 'Adding songs interrupted' : u.cancelled ? 'Stopped adding songs' : 'Some songs weren\'t added';
  const retryLabel = u.cancelled && u.failed.length === 0 ? 'Add the rest' : 'Try again';
  const retry = u.retry_paths.length > 0 && await confirmDialog({
    title,
    message: lines.join('\n'),
    confirmLabel: `${retryLabel} (${u.retry_paths.length.toLocaleString()})`,
    confirmClass: 'btn-primary',
    cancelLabel: 'Close',
  });
  // Playlists wait for the songs being tried again; otherwise they're made with the songs added
  if (retry && await startUpload(u.retry_paths)) return;
  const made = await createPendingPlaylists();
  reportPlaylistsMade(made, made.created > 0 ? `Added ${plural(made.created, 'playlist')} to ${where}.` : null);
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

async function deleteTrackPrompt(trackId: number) {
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
      await afterCurrentSong(bridge.deleteTrack(trackId));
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
}

async function deletePlaylistPrompt(playlistId: number) {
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
      await afterCurrentSong(bridge.deletePlaylist(playlistId));
      await refreshPlaylists();
    } catch (err) {
      showToast(`Couldn't delete the playlist: ${err}`, 'error', 8000);
    }
  }
}

/** "View Tracks" on a playlist card: show its songs in the Tracks tab */
function viewPlaylistTracks(playlistId: number) {
  browseKey = 'playlist';
  browseSelection = String(playlistId);
  const search = document.getElementById('track-search-input') as HTMLInputElement | null;
  if (search) search.value = '';
  showTab('tab-tracks');
  renderLibraryBrowser();
  renderTracksTable();
  document.querySelector('#browse-list .browse-item.selected')?.scrollIntoView({ block: 'nearest' });
  document.querySelector('#tab-tracks .table-wrapper')?.scrollTo({ top: 0 });
}

// When the user skips through tracks, wait for them to settle before copying one off the device
const SKIP_SETTLE_MS = 600;

async function nextTrack(opts?: { auto?: boolean }) {
  const queue = queueTracks();
  if (queue.length === 0) return;
  activeTrackIndex = (activeTrackIndex + 1) % queue.length;
  const nextTrack = queue[activeTrackIndex];
  if (nextTrack) {
    currentLcdState = await bridge.controlLcd('select_track', nextTrack.id.toString());
    renderLcd(currentLcdState);
    syncDeviceAudio(opts?.auto ? 0 : SKIP_SETTLE_MS);
  }
}

async function prevTrack() {
  const queue = queueTracks();
  if (queue.length === 0) return;
  activeTrackIndex = (activeTrackIndex - 1 + queue.length) % queue.length;
  const prevTrack = queue[activeTrackIndex];
  if (prevTrack) {
    currentLcdState = await bridge.controlLcd('select_track', prevTrack.id.toString());
    renderLcd(currentLcdState);
    syncDeviceAudio(SKIP_SETTLE_MS);
  }
}

// ---------- Holding fast-forward or rewind scans through the song, like the real player ----------
// A tap skips to the next/previous song. Held, playback pauses and the clock scans faster and
// faster until it's let go. Forward stops at 10 seconds left, rewind at 0:00, and the clock waits
// there until the button is let go. Then the song plays from that spot, even if it was paused.
const SCAN_HOLD_MS = 500; // how long a press counts as a hold
const SCAN_TICK_MS = 100;
const SCAN_STOP_BEFORE_END_SEC = 10;
let scanTimer: ReturnType<typeof setInterval> | null = null;
let scanHoldTimer: ReturnType<typeof setTimeout> | null = null;
let scanPos = 0; // seconds into the song, kept fractional while scanning
let scanStartedAt = 0;
let scanHeld = false; // the press became a hold, so its click doesn't skip

/** Song seconds per real second: 4x, doubling every second of holding, up to 64x (a 3-minute song takes ~6 s) */
function scanRate(heldMs: number): number {
  return Math.min(64, 4 * 2 ** Math.floor(heldMs / 1000));
}

function isScanning(): boolean {
  return scanTimer !== null;
}

function startScan(direction: 1 | -1) {
  const lcd = currentLcdState;
  const track = activeTrack();
  if (!lcd || !track || lcd.screen_mode !== 'now_playing') return;
  scanHeld = true;
  scanPos = audioTrackId === track.id ? deviceAudio.currentTime : lcd.elapsed_sec;
  // Forward stops 10 seconds from the end (or where it is, if already past that)
  const limit = direction > 0 ? Math.max(scanPos, lcd.total_sec - SCAN_STOP_BEFORE_END_SEC) : 0;
  scanStartedAt = Date.now();
  deviceAudio.pause();
  scanTimer = setInterval(() => {
    const state = currentLcdState;
    if (!state || activeTrack()?.id !== track.id) {
      stopScan(false);
      return;
    }
    const step = direction * scanRate(Date.now() - scanStartedAt) * (SCAN_TICK_MS / 1000);
    scanPos = direction > 0 ? Math.min(limit, scanPos + step) : Math.max(limit, scanPos + step);
    state.elapsed_sec = Math.floor(scanPos);
    renderLcdClock(state);
  }, SCAN_TICK_MS);
}

/** End a scan when the button is let go, and play on from there (`resume` false: the song changed) */
async function stopScan(resume = true) {
  if (scanHoldTimer) clearTimeout(scanHoldTimer);
  scanHoldTimer = null;
  if (!scanTimer) return;
  clearInterval(scanTimer);
  scanTimer = null;
  if (!resume) return;
  const track = activeTrack();
  if (track && audioTrackId === track.id) deviceAudio.currentTime = scanPos;
  if (currentLcdState?.is_playing) {
    syncDeviceAudio();
  } else {
    await togglePlayPause();
  }
}

/** A tap does `onTap`; a hold scans in `direction` */
function setupScanButton(btn: HTMLElement, direction: 1 | -1, onTap: () => void) {
  btn.addEventListener('pointerdown', (e: PointerEvent) => {
    if (e.button !== 0) return;
    btn.setPointerCapture(e.pointerId);
    scanHeld = false;
    stopScan();
    scanHoldTimer = setTimeout(() => {
      scanHoldTimer = null;
      startScan(direction);
    }, SCAN_HOLD_MS);
  });
  for (const ev of ['pointerup', 'pointercancel', 'lostpointercapture']) {
    btn.addEventListener(ev, () => stopScan());
  }
  btn.addEventListener('click', () => {
    if (scanHeld) {
      scanHeld = false;
      return;
    }
    onTap();
  });
}

function showTab(tabId: string) {
  document.querySelectorAll('.tab-btn').forEach(b => b.classList.toggle('active', b.getAttribute('data-tab') === tabId));
  document.querySelectorAll('.tab-content').forEach(c => c.classList.toggle('active', c.id === tabId));
}

// Event Listeners
// ---------- Fix song info (titles, artists, albums) ----------

let fixScope: Track[] = [];
let fixList: TagFix[] = [];
/** Songs the user unticked, and values they typed (keyed "id:field"), kept while options change */
const fixUnticked = new Set<number>();
const fixTyped = new Map<string, string>();
let fixSaving = false;
let fixStopRequested = false;
/** What the last save changed, to put back with Undo */
let fixUndo: { id: number; edit: TagEdit }[] = [];

const FIX_FIELD_LABEL: Record<TagField, string> = { title: 'title', artist: 'artist', album: 'album' };

function readFixOptions(): CleanupOptions {
  const checked = (id: string) => (document.getElementById(id) as HTMLInputElement | null)?.checked ?? true;
  const fields = { ...DEFAULT_CLEANUP.fields };
  document.querySelectorAll<HTMLInputElement>('#fix-tags-options input[data-fix-field]').forEach(box => {
    fields[box.dataset.fixField as TagField] = box.checked;
  });
  const caseMode = ((document.getElementById('fix-tags-case') as HTMLSelectElement | null)?.value ?? 'fix-shouting') as CaseMode;
  return {
    fields,
    caseMode,
    removeJunk: checked('fix-tags-junk'),
    removeLabels: checked('fix-tags-labels'),
    splitArtist: checked('fix-tags-split'),
  };
}

/** The value a field will be saved with: what the user typed, else the proposal */
function fixValue(fix: TagFix, field: TagField): string {
  return fixTyped.get(`${fix.track.id}:${field}`) ?? fix.after[field];
}

/** The ticked songs and the fields that really change, plus any value that can't be saved */
function pendingFixes(): { edits: { track: Track; edit: TagEdit }[]; problem: string | null } {
  const edits: { track: Track; edit: TagEdit }[] = [];
  let problem: string | null = null;
  for (const fix of fixList) {
    if (fixUnticked.has(fix.track.id)) continue;
    const edit: TagEdit = {};
    for (const field of fix.changed) {
      const value = fixValue(fix, field).trim();
      if (!value) problem ??= `A ${FIX_FIELD_LABEL[field]} can't be empty.`;
      else if (value.length > MAX_TAG_CHARS) problem ??= `A ${FIX_FIELD_LABEL[field]} is too long (${MAX_TAG_CHARS} characters at most).`;
      if (value !== fix.track[field]) edit[field] = value;
    }
    if (Object.keys(edit).length > 0) edits.push({ track: fix.track, edit });
  }
  return { edits, problem };
}

function renderFixPreview() {
  const body = document.getElementById('fix-tags-body');
  if (!body) return;
  fixList = proposeFixes(fixScope, readFixOptions());
  if (fixList.length === 0) {
    body.innerHTML = `<tr><td colspan="4" class="fix-tags-empty">Nothing to fix with these settings.</td></tr>`;
  } else {
    body.innerHTML = fixList.map(fix => {
      const id = fix.track.id;
      const cells = TAG_FIELDS.map(field => {
        if (!fix.changed.includes(field)) return `<td><span class="fix-same">${escapeHtml(fix.track[field])}</span></td>`;
        return `<td>
          <div class="fix-old" title="${escapeHtml(fix.track[field])}">${escapeHtml(fix.track[field])}</div>
          <input type="text" class="fix-new" spellcheck="false" maxlength="${MAX_TAG_CHARS}" data-id="${id}" data-field="${field}"
                 value="${escapeHtml(fixValue(fix, field))}" aria-label="New ${FIX_FIELD_LABEL[field]} for ${escapeHtml(fix.track.title)}" />
        </td>`;
      }).join('');
      const ticked = !fixUnticked.has(id);
      return `<tr data-id="${id}" class="${ticked ? '' : 'unticked'}">
        <td class="fix-col-select"><input type="checkbox" data-id="${id}" ${ticked ? 'checked' : ''} aria-label="Fix ${escapeHtml(fix.track.title)}" /></td>
        ${cells}
      </tr>`;
    }).join('');
  }
  updateFixSummary();
}

/** Counts, the select-all box and the Save button, without redrawing the rows */
function updateFixSummary() {
  const ticked = fixList.filter(f => !fixUnticked.has(f.track.id)).length;
  const count = document.getElementById('fix-tags-count');
  if (count) {
    count.textContent = fixList.length === 0
      ? 'No changes'
      : ticked === fixList.length
        ? `${plural(fixList.length, 'song')} to fix`
        : `${ticked.toLocaleString()} of ${plural(fixList.length, 'song')} to fix`;
  }
  const all = document.getElementById('fix-tags-all') as HTMLInputElement | null;
  if (all) {
    all.disabled = fixSaving || fixList.length === 0;
    all.checked = fixList.length > 0 && ticked === fixList.length;
    all.indeterminate = ticked > 0 && ticked < fixList.length;
  }
  const { edits, problem } = pendingFixes();
  const apply = document.getElementById('fix-tags-apply') as HTMLButtonElement | null;
  if (apply) {
    apply.disabled = fixSaving || edits.length === 0 || problem !== null;
    apply.textContent = edits.length > 0 ? `Save changes to ${plural(edits.length, 'song')}` : 'Save changes';
    apply.title = problem ?? '';
  }
}

function setFixProgress(text: string | null, done = 0, total = 0) {
  const box = document.getElementById('fix-tags-progress');
  if (box) box.hidden = text === null;
  const label = document.getElementById('fix-tags-progress-text');
  if (label) label.textContent = text ?? '';
  const fill = document.getElementById('fix-tags-progress-fill');
  if (fill) fill.style.width = total > 0 ? `${Math.round((done / total) * 100)}%` : '0';
}

/** Lock the options and rows while saving; the Cancel button stops instead */
function setFixSaving(saving: boolean) {
  fixSaving = saving;
  document.querySelectorAll<HTMLInputElement | HTMLSelectElement>(
    '#fix-tags-options input, #fix-tags-options select, #fix-tags-body input',
  ).forEach(el => { el.disabled = saving; });
  const cancel = document.getElementById('fix-tags-cancel');
  if (cancel) cancel.textContent = saving ? 'Stop' : 'Cancel';
  updateFixSummary();
}

/** Put a song's new tags into the library the page shows */
function applyTrackUpdate(updated: Track) {
  for (const list of [currentTracks, fixScope, playQueue ?? []]) {
    const track = list.find(t => t.id === updated.id);
    if (track) Object.assign(track, { title: updated.title, artist: updated.artist, album: updated.album });
  }
}

/**
 * Send edits to the player one song at a time, stopping at the first error or when asked.
 * Returns the edits that undo what was saved.
 */
async function saveTagEdits(edits: { track: Track; edit: TagEdit }[], verb: string): Promise<{ undo: { id: number; edit: TagEdit }[]; error: string | null; stopped: boolean }> {
  const undo: { id: number; edit: TagEdit }[] = [];
  fixStopRequested = false;
  setFixSaving(true);
  let error: string | null = null;
  try {
    for (const [i, { track, edit }] of edits.entries()) {
      if (fixStopRequested) break;
      setFixProgress(`${verb} ${(i + 1).toLocaleString()} of ${plural(edits.length, 'song')}: ${track.title}`, i, edits.length);
      const before: TagEdit = {};
      for (const field of Object.keys(edit) as TagField[]) before[field] = track[field];
      try {
        applyTrackUpdate(await afterCurrentSong(bridge.updateTrackTags(track.id, edit)));
        undo.push({ id: track.id, edit: before });
      } catch (err) {
        error = `${err}`;
        break;
      }
    }
  } finally {
    setFixSaving(false);
    setFixProgress(null);
    renderTracksTable();
    renderLibraryBrowser();
  }
  return { undo, error, stopped: fixStopRequested && error === null && undo.length < edits.length };
}

function openFixTagsDialog() {
  if (tracksLoading || currentTracks.length === 0) {
    showToast("Wait for the player's songs to finish loading first.", 'info');
    return;
  }
  const selected = selectedTracks();
  fixScope = selected.length > 0 ? selected : lastRenderedTracks.length > 0 ? [...lastRenderedTracks] : [...currentTracks];
  const scope = document.getElementById('fix-tags-scope');
  if (scope) {
    scope.textContent = selected.length > 0
      ? `Checking the ${plural(selected.length, 'song')} you selected.`
      : `Checking ${plural(fixScope.length, 'song')}: ${describeCurrentView()}. Select songs in the track list first to check only those.`;
  }
  fixUnticked.clear();
  fixTyped.clear();
  fixUndo = [];
  const undo = document.getElementById('fix-tags-undo');
  if (undo) undo.hidden = true;
  setFixProgress(null);
  setFixSaving(false);
  renderFixPreview();
  const modal = document.getElementById('fix-tags-modal');
  if (modal) modal.style.display = 'flex';
  document.getElementById('fix-tags-apply')?.focus();
}

function closeFixTagsDialog() {
  if (fixSaving) {
    fixStopRequested = true;
    return;
  }
  const modal = document.getElementById('fix-tags-modal');
  if (modal) modal.style.display = 'none';
}

function setupFixTagsDialog() {
  document.getElementById('btn-fix-tags')?.addEventListener('click', openFixTagsDialog);
  document.getElementById('fix-tags-close')?.addEventListener('click', closeFixTagsDialog);
  document.getElementById('fix-tags-cancel')?.addEventListener('click', closeFixTagsDialog);
  document.getElementById('fix-tags-modal')?.addEventListener('keydown', e => {
    if (e.key === 'Escape') closeFixTagsDialog();
  });
  document.getElementById('fix-tags-options')?.addEventListener('change', () => {
    const undo = document.getElementById('fix-tags-undo');
    if (undo) undo.hidden = true;
    renderFixPreview();
  });

  document.getElementById('fix-tags-all')?.addEventListener('change', e => {
    const tick = (e.target as HTMLInputElement).checked;
    for (const fix of fixList) {
      if (tick) fixUnticked.delete(fix.track.id);
      else fixUnticked.add(fix.track.id);
    }
    document.querySelectorAll<HTMLInputElement>('#fix-tags-body .fix-col-select input').forEach(box => {
      box.checked = tick;
      box.closest('tr')?.classList.toggle('unticked', !tick);
    });
    updateFixSummary();
  });

  const body = document.getElementById('fix-tags-body');
  body?.addEventListener('change', e => {
    const box = (e.target as HTMLElement).closest<HTMLInputElement>('.fix-col-select input');
    if (!box) return;
    const id = Number(box.dataset.id);
    if (box.checked) fixUnticked.delete(id);
    else fixUnticked.add(id);
    box.closest('tr')?.classList.toggle('unticked', !box.checked);
    updateFixSummary();
  });
  body?.addEventListener('input', e => {
    const input = (e.target as HTMLElement).closest<HTMLInputElement>('input.fix-new');
    if (!input) return;
    const id = Number(input.dataset.id);
    const field = input.dataset.field as TagField;
    const fix = fixList.find(f => f.track.id === id);
    if (!fix) return;
    if (input.value === fix.after[field]) fixTyped.delete(`${id}:${field}`);
    else fixTyped.set(`${id}:${field}`, input.value);
    input.classList.toggle('invalid', !input.value.trim());
    // Typing in a row means it should be saved
    if (fixUnticked.delete(id)) {
      const box = input.closest('tr')?.querySelector<HTMLInputElement>('.fix-col-select input');
      if (box) box.checked = true;
      input.closest('tr')?.classList.remove('unticked');
    }
    updateFixSummary();
  });

  document.getElementById('fix-tags-apply')?.addEventListener('click', async () => {
    const { edits, problem } = pendingFixes();
    if (problem || edits.length === 0 || fixSaving) return;
    const { undo, error, stopped } = await saveTagEdits(edits, 'Saving');
    fixUndo = undo;
    // Songs left unticked stay unticked, so a second Save doesn't change them by surprise
    fixTyped.clear();
    renderFixPreview();
    const undoBtn = document.getElementById('fix-tags-undo');
    if (undoBtn) undoBtn.hidden = undo.length === 0;
    const saved = `Saved changes to ${plural(undo.length, 'song')}`;
    if (error) showToast(`${undo.length > 0 ? `${saved}, then stopped. ` : ''}${error}`, 'error', 10000);
    else if (stopped) showToast(`${saved}, then stopped.`, 'info');
    else showToast(`${saved}.`, 'success', 4000);
  });

  document.getElementById('fix-tags-undo')?.addEventListener('click', async () => {
    if (fixSaving || fixUndo.length === 0) return;
    const byId = new Map(currentTracks.map(t => [t.id, t]));
    const edits = fixUndo
      .map(u => ({ track: byId.get(u.id), edit: u.edit }))
      .filter((u): u is { track: Track; edit: TagEdit } => !!u.track);
    const { undo, error } = await saveTagEdits(edits, 'Undoing');
    const restored = new Set(undo.map(u => u.id));
    fixUndo = fixUndo.filter(u => !restored.has(u.id));
    const undoBtn = document.getElementById('fix-tags-undo');
    if (undoBtn) undoBtn.hidden = fixUndo.length === 0;
    renderFixPreview();
    if (error) showToast(`Put back ${plural(undo.length, 'song')}, then stopped. ${error}`, 'error', 10000);
    else showToast(`Put back ${plural(undo.length, 'song')} as they were.`, 'success', 4000);
  });
}

function setupEventListeners() {
  // Tabs Navigation
  // Switching tabs doesn't re-read the player (that takes a while); Refresh does
  document.querySelectorAll('.tab-btn').forEach(btn => {
    btn.addEventListener('click', () => {
      const tabId = btn.getAttribute('data-tab');
      if (tabId) showTab(tabId);
    });
  });

  // Row buttons (one listener each instead of inline handlers, which the page's security policy blocks)
  document.getElementById('tracks-table-body')?.addEventListener('click', e => {
    const box = (e.target as HTMLElement).closest<HTMLInputElement>('.col-select input');
    if (box) {
      toggleTrackSelection(Number(box.dataset.id), box.checked, e.shiftKey);
      return;
    }
    const btn = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-action]');
    const id = Number(btn?.dataset.id);
    if (!btn || !Number.isFinite(id)) return;
    if (btn.dataset.action === 'play') playTrackOnDj(id);
    else if (btn.dataset.action === 'delete') deleteTrackPrompt(id);
    else if (btn.dataset.action === 'remove') removeFromViewedPlaylist([id]);
  });
  document.getElementById('playlists-grid')?.addEventListener('click', e => {
    const btn = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-action]');
    const id = Number(btn?.dataset.id);
    if (!btn || !Number.isFinite(id)) return;
    if (btn.dataset.action === 'view') viewPlaylistTracks(id);
    else if (btn.dataset.action === 'edit') openEditPlaylistDialog(id);
    else if (btn.dataset.action === 'delete') deletePlaylistPrompt(id);
  });

  // Track Search & Refresh
  document.getElementById('btn-refresh-tracks')?.addEventListener('click', async () => {
    await Promise.all([refreshTracks(), refreshPlaylists()]);
  });

  const searchInput = document.getElementById('track-search-input');
  searchInput?.addEventListener('input', () => {
    renderTracksTable();
    renderLibraryBrowser();
  });

  setupLibraryBrowser();
  setupBackupDialog();
  setupFixTagsDialog();
  setupAddSongsDialog();

  // Hardware Physical Buttons
  document.getElementById('hw-btn-play')?.addEventListener('click', async () => {
    await togglePlayPause();
  });

  const nextBtn = document.getElementById('hw-btn-next');
  if (nextBtn) setupScanButton(nextBtn, 1, () => nextTrack());
  const prevBtn = document.getElementById('hw-btn-prev');
  if (prevBtn) setupScanButton(prevBtn, -1, () => prevTrack());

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
    dismissedDriverMessage = document.getElementById('driver-alert-msg')?.textContent ?? null;
  });

  // 1-Click Install Driver in Banner and Modal
  const handleDriverInstall = async (btn: HTMLButtonElement | null) => {
    if (driverOs !== 'windows') {
      openSetupGuide();
      return;
    }

    const label = btn?.textContent ?? '';
    try {
      driverInstalling = true;
      if (btn) {
        btn.disabled = true;
        btn.textContent = 'Installing…';
      }
      const msg = await bridge.installDriver();
      showToast(msg, 'success', 10000);
      await refreshDriverStatus();
    } catch (err) {
      showToast(`${err}`, 'error', 10000);
    } finally {
      driverInstalling = false;
      if (btn) {
        btn.disabled = false;
        btn.textContent = label;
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
  const saveOwner = async () => {
    const input = document.getElementById('input-owner-name') as HTMLInputElement | null;
    const btn = document.getElementById('btn-save-owner') as HTMLButtonElement | null;
    const name = input?.value.trim() ?? '';
    if (!name) {
      showToast('Enter an owner name first.', 'info');
      return;
    }
    if (btn) btn.disabled = true;
    try {
      await afterCurrentSong(bridge.setOwnerName(name));
      showToast(`Owner name set to "${name}".`, 'success', 3000);
      input?.blur();
      await refreshDeviceStatus();
    } catch (err) {
      showToast(`${err}`, 'error', 8000);
    } finally {
      if (btn) btn.disabled = deviceInfoLoading;
    }
  };
  document.getElementById('btn-save-owner')?.addEventListener('click', saveOwner);
  document.getElementById('input-owner-name')?.addEventListener('keydown', e => {
    if (e.key === 'Enter') saveOwner();
  });

  // Setup Guide Modal
  const modal = document.getElementById('setup-modal');
  document.getElementById('btn-show-setup')?.addEventListener('click', () => openSetupGuide());
  document.getElementById('btn-close-modal')?.addEventListener('click', () => {
    if (modal) modal.style.display = 'none';
  });
  modal?.addEventListener('keydown', e => {
    if (e.key === 'Escape') modal.style.display = 'none';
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
        njbBadge.textContent = debugInfo.libnjb_loaded ? 'libnjb: LOADED' : 'libnjb: MISSING';
        njbBadge.style.color = debugInfo.libnjb_loaded ? '#4ade80' : '#f87171';
      }
      if (logsPre) {
        // The header line makes a pasted bug report self-explanatory
        const header = `Dell Digital Jukebox Manager ${debugInfo.app_version} on ${debugInfo.os}; ` +
          `player: ${debugInfo.device ?? 'none detected'}; libnjb: ${debugInfo.libnjb_loaded ? 'loaded' : 'missing'}`;
        const body = debugInfo.logs && debugInfo.logs.length > 0
          ? debugInfo.logs.join('\n')
          : 'No hardware logs recorded yet. Is the device plugged in?';
        logsPre.textContent = `${header}\n\n${body}`;
        logsPre.parentElement?.scrollTo({ top: logsPre.parentElement.scrollHeight, behavior: 'smooth' });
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
      copyText(logsPre.textContent, 'Logs copied.');
    }
  });

  document.getElementById('btn-copy-udev')?.addEventListener('click', () => {
    const code = document.getElementById('udev-code-block')?.textContent;
    if (code) copyText(code, 'Commands copied.');
  });

  setupPlaylistDialog();
  setupAddToPlaylistDialog();
  setupEditPlaylistDialog();

  // Nothing here takes dropped files: stop a drop from opening the file in place of the app
  ['dragover', 'drop'].forEach(type => document.addEventListener(type, e => e.preventDefault()));
}

function copyText(text: string, done: string) {
  navigator.clipboard.writeText(text).then(
    () => showToast(done, 'success', 2500),
    err => showToast(`Couldn't copy: ${err}`, 'error'),
  );
}

/** The USB Setup Guide, with this computer's section first and the Linux commands from the app */
async function openSetupGuide() {
  const modal = document.getElementById('setup-modal');
  if (!modal) return;
  const os = driverOs || (navigator.userAgent.includes('Windows') ? 'windows' : 'linux');
  document.querySelectorAll<HTMLElement>('#setup-modal .guide-section').forEach(section => {
    const mine = section.dataset.os === os;
    section.classList.toggle('guide-current', mine);
    if (mine) section.parentElement?.prepend(section);
  });
  modal.style.display = 'flex';
  const block = document.getElementById('udev-code-block');
  if (block && !block.dataset.loaded) {
    try {
      const rules = (await bridge.getUdevRules()).trim();
      block.textContent = [
        '# Debian / Ubuntu: the library the app uses to talk to the player',
        'sudo apt install libnjb5',
        '',
        '# Let the logged-in user reach the player without sudo',
        '# (the .deb package of this app installs this rule for you)',
        "sudo tee /etc/udev/rules.d/60-dell-dj.rules > /dev/null <<'EOF'",
        rules,
        'EOF',
        'sudo udevadm control --reload-rules && sudo udevadm trigger',
      ].join('\n');
      block.dataset.loaded = 'true';
    } catch (err) {
      block.textContent = `Couldn't load the udev rule: ${err}`;
    }
  }
}

// ---------- Changing playlists ----------
let playlistWriteBusy = false;

/** Give a playlist a new song list. On the player the playlist gets a new ID, which the
 * library browser follows if it's showing that playlist. */
async function savePlaylistTracks(playlist: Playlist, trackIds: number[]): Promise<boolean> {
  if (playlistWriteBusy) {
    showToast('Wait for the last playlist change to finish.', 'info');
    return false;
  }
  playlistWriteBusy = true;
  try {
    const updated = await afterCurrentSong(bridge.setPlaylistTracks(playlist.id, trackIds));
    currentPlaylists = currentPlaylists.map(p => (p.id === playlist.id ? updated : p));
    if (browseKey === 'playlist' && browseSelection === String(playlist.id)) browseSelection = String(updated.id);
    renderPlaylistsGrid(currentPlaylists);
    renderLibraryBrowser();
    renderTracksTable();
    return true;
  } catch (err) {
    showToast(`${err}`, 'error', 8000);
    // A change that failed partway can leave the player's playlist different: read them again
    if (isHardwareActive()) await refreshPlaylists();
    return false;
  } finally {
    playlistWriteBusy = false;
  }
}

/** Take songs out of the playlist the table shows; they stay on the player */
async function removeFromViewedPlaylist(trackIds: number[]) {
  const playlist = viewedPlaylist();
  if (!playlist) return;
  const remove = trackIds.filter(id => playlist.track_ids.includes(id));
  if (remove.length === 0) return;
  if (!(await savePlaylistTracks(playlist, removeFromPlaylistIds(playlist.track_ids, remove)))) return;
  remove.forEach(id => selectedTrackIds.delete(id));
  renderTracksTable();
  const title = currentTracks.find(t => t.id === remove[0])?.title;
  const what = remove.length === 1 && title ? `"${title}"` : plural(remove.length, 'song');
  showToast(`Removed ${what} from "${playlist.name}". ${remove.length === 1 ? 'It stays' : 'They stay'} on the player.`, 'success', 4000);
}

// ---------- Edit a playlist: rename it, reorder or remove its songs ----------
/** The playlist being edited and its songs as they stand in the dialog */
let editingPlaylist: Playlist | null = null;
let editingTrackIds: number[] = [];

function editPlaylistChanged(): boolean {
  if (!editingPlaylist) return false;
  const name = (document.getElementById('edit-playlist-name') as HTMLInputElement | null)?.value.trim() ?? '';
  return name !== editingPlaylist.name || editingTrackIds.join(',') !== editingPlaylist.track_ids.join(',');
}

function openEditPlaylistDialog(playlistId: number) {
  if (tracksLoading) {
    showToast("Wait for the player's songs to finish loading first.", 'info');
    return;
  }
  const playlist = currentPlaylists.find(p => p.id === playlistId);
  if (!playlist) return;
  editingPlaylist = playlist;
  editingTrackIds = [...playlist.track_ids];
  const name = document.getElementById('edit-playlist-name') as HTMLInputElement | null;
  if (name) name.value = playlist.name;
  renderEditPlaylist();
  const modal = document.getElementById('edit-playlist-modal');
  if (modal) modal.style.display = 'flex';
  name?.focus();
  name?.select();
}

async function closeEditPlaylistDialog(askFirst: boolean) {
  if (askFirst && editPlaylistChanged()) {
    const discard = await confirmDialog({
      title: 'Discard changes?',
      message: `Your changes to "${editingPlaylist?.name}" haven't been saved.`,
      confirmLabel: 'Discard',
      cancelLabel: 'Keep editing',
    });
    if (!discard) return;
  }
  const modal = document.getElementById('edit-playlist-modal');
  if (modal) modal.style.display = 'none';
  editingPlaylist = null;
}

/** Draw the song list; `focusIndex` keeps the keyboard on a song that just moved */
function renderEditPlaylist(focusIndex?: number) {
  const list = document.getElementById('edit-playlist-list');
  const count = document.getElementById('edit-playlist-count');
  if (!list) return;
  if (count) count.textContent = plural(editingTrackIds.length, 'song');
  const byId = new Map(currentTracks.map(t => [t.id, t]));
  const last = editingTrackIds.length - 1;
  list.innerHTML = editingTrackIds.map((id, i) => {
    const t = byId.get(id);
    const title = t ? t.title : `Unknown song (ID ${id})`;
    return `<li data-index="${i}" tabindex="0" aria-label="${i + 1}. ${escapeHtml(title)}">
      <span class="edit-playlist-handle" title="Drag to move">${ICONS.grip}</span>
      <span class="edit-playlist-pos">${i + 1}</span>
      <span class="edit-playlist-song">${escapeHtml(title)}${t ? ` <span class="edit-playlist-artist">– ${escapeHtml(t.artist)}</span>` : ''}</span>
      <button type="button" class="btn-table-action" data-move="up" title="Move up (Alt+Up)" aria-label="Move ${escapeHtml(title)} up" ${i === 0 ? 'disabled' : ''}>${ICONS.up}</button>
      <button type="button" class="btn-table-action" data-move="down" title="Move down (Alt+Down)" aria-label="Move ${escapeHtml(title)} down" ${i === last ? 'disabled' : ''}>${ICONS.down}</button>
      <button type="button" class="btn-table-action delete" data-move="remove" title="Remove from this playlist (Delete)" aria-label="Remove ${escapeHtml(title)} from the playlist">${ICONS.close}</button>
    </li>`;
  }).join('');
  if (editingTrackIds.length === 0) {
    list.innerHTML = '<li><span class="edit-playlist-song edit-playlist-artist">No songs. Saving keeps the playlist, empty.</span></li>';
  }
  if (focusIndex !== undefined) {
    const items = list.querySelectorAll<HTMLElement>('li[data-index]');
    const item = items[Math.min(focusIndex, items.length - 1)];
    item?.focus();
    item?.scrollIntoView({ block: 'nearest' });
  }
}

function moveEditedSong(from: number, to: number) {
  if (to < 0 || to >= editingTrackIds.length || from === to) return;
  editingTrackIds = moveItem(editingTrackIds, from, to);
  renderEditPlaylist(to);
}

function removeEditedSong(index: number) {
  editingTrackIds = editingTrackIds.filter((_, i) => i !== index);
  renderEditPlaylist(index);
}

async function saveEditedPlaylist() {
  const playlist = editingPlaylist;
  const nameInput = document.getElementById('edit-playlist-name') as HTMLInputElement | null;
  if (!playlist || !nameInput) return;
  const name = nameInput.value.trim();
  if (!name) {
    showToast('Enter a playlist name.', 'error');
    nameInput.focus();
    return;
  }
  if (currentPlaylists.some(p => p.id !== playlist.id && p.name === name)) {
    showToast(`There's already a playlist called "${name}" on the player.`, 'error');
    nameInput.focus();
    return;
  }
  if (!editPlaylistChanged()) {
    closeEditPlaylistDialog(false);
    return;
  }
  if (playlistWriteBusy) {
    showToast('Wait for the last playlist change to finish.', 'info');
    return;
  }
  const save = document.getElementById('edit-playlist-save') as HTMLButtonElement | null;
  if (save) save.disabled = true;
  playlistWriteBusy = true;
  try {
    const updated = await afterCurrentSong(bridge.editPlaylist(playlist.id, name, editingTrackIds));
    currentPlaylists = currentPlaylists.map(p => (p.id === playlist.id ? updated : p));
    // Changing the songs gives the playlist a new ID on the player: follow it
    if (browseKey === 'playlist' && browseSelection === String(playlist.id)) browseSelection = String(updated.id);
    closeEditPlaylistDialog(false);
    renderPlaylistsGrid(currentPlaylists);
    renderLibraryBrowser();
    renderTracksTable();
    showToast(`Saved "${updated.name}".`, 'success', 3000);
  } catch (err) {
    showToast(`${err}`, 'error', 8000);
    // A change that failed partway can leave the player's playlist different: read them again
    if (isHardwareActive()) await refreshPlaylists();
  } finally {
    playlistWriteBusy = false;
    if (save) save.disabled = false;
  }
}

/** Dragging a song by its handle: pointer events rather than HTML drag and drop, which the
 * app's window takes over on Windows for dropping files */
function setupEditPlaylistDrag(list: HTMLElement) {
  let from = -1;
  let target = -1; // index the song will move to
  const items = () => [...list.querySelectorAll<HTMLElement>('li[data-index]')];
  const clearMarks = () => items().forEach(li => li.classList.remove('drop-before', 'drop-after', 'dragging'));

  list.addEventListener('pointerdown', e => {
    const handle = (e.target as HTMLElement).closest('.edit-playlist-handle');
    const li = handle?.closest<HTMLElement>('li[data-index]');
    if (!handle || !li || e.button !== 0) return;
    e.preventDefault();
    from = Number(li.dataset.index);
    target = from;
    li.classList.add('dragging');
    list.classList.add('is-dragging');
    try {
      list.setPointerCapture(e.pointerId);
    } catch {
      // Without capture, moves outside the list just aren't followed
    }
  });
  list.addEventListener('pointermove', e => {
    if (from < 0) return;
    // Scroll the list when dragging near its top or bottom edge
    const box = list.getBoundingClientRect();
    if (e.clientY < box.top + 24) list.scrollTop -= 12;
    else if (e.clientY > box.bottom - 24) list.scrollTop += 12;
    const all = items();
    let over = all.length - 1;
    for (let i = 0; i < all.length; i++) {
      const r = all[i].getBoundingClientRect();
      if (e.clientY < r.top + r.height / 2) {
        over = i - 1;
        break;
      }
      over = i;
    }
    // The line goes after `over` (or before the first song); the index is as if the song were already lifted out
    all.forEach(li => li.classList.remove('drop-before', 'drop-after'));
    if (over < 0) all[0]?.classList.add('drop-before');
    else all[over]?.classList.add('drop-after');
    target = dropIndex(from, over);
  });
  const finish = (commit: boolean) => {
    if (from < 0) return;
    const [a, b] = [from, target];
    from = -1;
    list.classList.remove('is-dragging');
    clearMarks();
    if (commit && a !== b) moveEditedSong(a, b);
  };
  list.addEventListener('pointerup', () => finish(true));
  list.addEventListener('pointercancel', () => finish(false));
}

function setupEditPlaylistDialog() {
  document.getElementById('btn-edit-viewed-playlist')?.addEventListener('click', () => {
    const playlist = viewedPlaylist();
    if (playlist) openEditPlaylistDialog(playlist.id);
  });
  document.getElementById('edit-playlist-close')?.addEventListener('click', () => closeEditPlaylistDialog(true));
  document.getElementById('edit-playlist-cancel')?.addEventListener('click', () => closeEditPlaylistDialog(true));
  document.getElementById('edit-playlist-save')?.addEventListener('click', saveEditedPlaylist);
  document.getElementById('edit-playlist-name')?.addEventListener('keydown', e => {
    if (e.key === 'Enter') saveEditedPlaylist();
  });
  document.getElementById('edit-playlist-modal')?.addEventListener('keydown', e => {
    if (e.key === 'Escape' && document.getElementById('confirm-modal')?.style.display !== 'flex') {
      closeEditPlaylistDialog(true);
    }
  });

  const list = document.getElementById('edit-playlist-list');
  if (!list) return;
  list.addEventListener('click', e => {
    const btn = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-move]');
    const index = Number(btn?.closest<HTMLElement>('li')?.dataset.index);
    if (!btn || !Number.isFinite(index)) return;
    if (btn.dataset.move === 'up') moveEditedSong(index, index - 1);
    else if (btn.dataset.move === 'down') moveEditedSong(index, index + 1);
    else if (btn.dataset.move === 'remove') removeEditedSong(index);
  });
  // On a focused song: Alt+Up/Down moves it, Up/Down moves between songs, Delete removes it
  list.addEventListener('keydown', e => {
    const li = (e.target as HTMLElement).closest<HTMLElement>('li[data-index]');
    if (!li || e.target !== li) return;
    const index = Number(li.dataset.index);
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault();
      const to = index + (e.key === 'ArrowUp' ? -1 : 1);
      if (e.altKey) moveEditedSong(index, to);
      else list.querySelector<HTMLElement>(`li[data-index="${to}"]`)?.focus();
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      removeEditedSong(index);
    }
  });
  setupEditPlaylistDrag(list);
}

// ---------- Add the ticked songs to a playlist ----------
function openAddToPlaylistDialog() {
  const modal = document.getElementById('add-to-playlist-modal');
  const songs = document.getElementById('add-to-playlist-songs');
  const list = document.getElementById('add-to-playlist-list');
  if (!modal || !songs || !list) return;
  const tracks = selectedTracks();
  if (tracksLoading || tracks.length === 0) return;

  songs.textContent = `Add the ${plural(tracks.length, 'selected song')} to which playlist? Songs already in it are skipped.`;
  if (playlistsLoading) {
    list.innerHTML = '<li class="playlist-pick-empty">Reading playlists…</li>';
  } else if (currentPlaylists.length === 0) {
    list.innerHTML = '<li class="playlist-pick-empty">No playlists on the player yet. Make one with "New playlist…".</li>';
  } else {
    list.innerHTML = [...currentPlaylists]
      .sort((a, b) => compareText(a.name, b.name))
      .map(pl => `
        <li>
          <button type="button" class="playlist-pick" data-id="${pl.id}">
            <span class="playlist-pick-name">${escapeHtml(pl.name)}</span>
            <span class="playlist-pick-count">${plural(pl.track_ids.length, 'song')}</span>
          </button>
        </li>`).join('');
  }
  modal.style.display = 'flex';
  (list.querySelector<HTMLButtonElement>('.playlist-pick') ?? document.getElementById('add-to-playlist-new'))?.focus();
}

function closeAddToPlaylistDialog() {
  const modal = document.getElementById('add-to-playlist-modal');
  if (modal) modal.style.display = 'none';
}

async function addSelectionToPlaylist(playlistId: number) {
  const playlist = currentPlaylists.find(p => p.id === playlistId);
  const tracks = selectedTracks();
  if (!playlist || tracks.length === 0) return;
  const { ids, added } = addToPlaylistIds(playlist.track_ids, tracks.map(t => t.id));
  const skipped = tracks.length - added;
  if (added === 0) {
    showToast(`${tracks.length === 1 ? "It's" : "They're all"} already in "${playlist.name}".`, 'info');
    return;
  }
  const buttons = document.querySelectorAll<HTMLButtonElement>('#add-to-playlist-list .playlist-pick');
  buttons.forEach(b => (b.disabled = true));
  const saved = await savePlaylistTracks(playlist, ids);
  buttons.forEach(b => (b.disabled = false));
  if (!saved) return;
  closeAddToPlaylistDialog();
  clearSelection();
  showToast(
    `Added ${plural(added, 'song')} to "${playlist.name}".` + (skipped > 0 ? ` ${plural(skipped, 'song')} ${skipped === 1 ? 'was' : 'were'} already in it.` : ''),
    'success',
    4000,
  );
}

function setupAddToPlaylistDialog() {
  document.getElementById('btn-add-to-playlist')?.addEventListener('click', openAddToPlaylistDialog);
  document.getElementById('btn-remove-from-playlist')?.addEventListener('click', () => removeFromViewedPlaylist([...selectedTrackIds]));
  document.getElementById('btn-clear-selection')?.addEventListener('click', clearSelection);
  document.getElementById('select-all-tracks')?.addEventListener('change', e => {
    setRowsSelected(lastRenderedTracks.map(t => t.id), (e.target as HTMLInputElement).checked);
    selectionAnchorId = null;
  });

  document.getElementById('add-to-playlist-close')?.addEventListener('click', closeAddToPlaylistDialog);
  document.getElementById('add-to-playlist-cancel')?.addEventListener('click', closeAddToPlaylistDialog);
  document.getElementById('add-to-playlist-new')?.addEventListener('click', () => {
    closeAddToPlaylistDialog();
    openPlaylistDialog();
  });
  document.getElementById('add-to-playlist-modal')?.addEventListener('keydown', e => {
    if (e.key === 'Escape') closeAddToPlaylistDialog();
  });
  document.getElementById('add-to-playlist-list')?.addEventListener('click', e => {
    const btn = (e.target as HTMLElement).closest<HTMLButtonElement>('.playlist-pick');
    if (btn && !btn.disabled) addSelectionToPlaylist(Number(btn.dataset.id));
  });
}

// ---------- New playlist ----------
/** The ticked songs if there are any, otherwise what the Tracks tab shows */
function playlistDialogTracks(): Track[] {
  return selectedTrackIds.size > 0 ? selectedTracks() : lastRenderedTracks;
}

function openPlaylistDialog() {
  const modal = document.getElementById('playlist-modal');
  const input = document.getElementById('playlist-name-input') as HTMLInputElement | null;
  const songs = document.getElementById('playlist-songs');
  const create = document.getElementById('playlist-create') as HTMLButtonElement | null;
  if (!modal || !input || !songs || !create) return;
  if (tracksLoading) {
    showToast("Wait for the player's songs to finish loading first.", 'info');
    return;
  }
  const tracks = playlistDialogTracks();
  songs.textContent = selectedTrackIds.size > 0
    ? `It will hold the ${plural(tracks.length, 'song')} selected in the Tracks tab.`
    : tracks.length > 0
      ? `It will hold the ${plural(tracks.length, 'song')} shown in the Tracks tab: ${describeCurrentView()}. ` +
        'To use other songs, tick them there, or pick an artist, album or genre (or search) first.'
      : 'The Tracks tab shows no songs right now, so the playlist will be empty. ' +
        'To fill it, tick songs there, or pick an artist, album or genre (or search) first.';
  input.value = '';
  create.disabled = false;
  modal.style.display = 'flex';
  input.focus();
}

function closePlaylistDialog() {
  const modal = document.getElementById('playlist-modal');
  if (modal) modal.style.display = 'none';
}

function setupPlaylistDialog() {
  document.getElementById('btn-new-playlist')?.addEventListener('click', openPlaylistDialog);
  document.getElementById('playlist-close')?.addEventListener('click', closePlaylistDialog);
  document.getElementById('playlist-cancel')?.addEventListener('click', closePlaylistDialog);
  const modal = document.getElementById('playlist-modal');
  modal?.addEventListener('keydown', e => {
    if (e.key === 'Escape') closePlaylistDialog();
  });

  const create = async () => {
    const input = document.getElementById('playlist-name-input') as HTMLInputElement | null;
    const btn = document.getElementById('playlist-create') as HTMLButtonElement | null;
    const name = input?.value.trim() ?? '';
    if (!name) {
      showToast('Enter a name for the playlist.', 'info');
      input?.focus();
      return;
    }
    if (btn) btn.disabled = true;
    try {
      const fromSelection = selectedTrackIds.size > 0;
      const ids = playlistDialogTracks().map(t => t.id);
      await afterCurrentSong(bridge.createPlaylist(name, ids));
      closePlaylistDialog();
      if (fromSelection) clearSelection();
      showToast(`Created the playlist "${name}" with ${plural(ids.length, 'song')}.`, 'success', 4000);
      await refreshPlaylists();
    } catch (err) {
      showToast(`${err}`, 'error', 8000);
    } finally {
      if (btn) btn.disabled = false;
    }
  };
  document.getElementById('playlist-create')?.addEventListener('click', create);
  document.getElementById('playlist-name-input')?.addEventListener('keydown', e => {
    if (e.key === 'Enter') create();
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
        await nextTrack();
      } else {
        await prevTrack();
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

// Start app
window.addEventListener('DOMContentLoaded', init);
