import test from 'node:test';
import assert from 'node:assert/strict';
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
} from '../../dist-test/utils.js';

test('formatDuration formats seconds correctly', () => {
  assert.equal(formatDuration(0), '00:00');
  assert.equal(formatDuration(45), '00:45');
  assert.equal(formatDuration(60), '01:00');
  assert.equal(formatDuration(216), '03:36');
  assert.equal(formatDuration(3605), '60:05');
  assert.equal(formatDuration(-10), '00:00');
});

test('formatLcdTime formats authentic Dell DJ LCD time with hours/minutes/seconds and negative signs', () => {
  assert.equal(formatLcdTime(19), '00:00:19');
  assert.equal(formatLcdTime(143, true), '-00:02:23');
  assert.equal(formatLcdTime(0, false), '00:00:00');
  assert.equal(formatLcdTime(0, true), '-00:00:00');
  assert.equal(formatLcdTime(3665, false), '01:01:05');
  assert.equal(formatLcdTime(-5, false), '00:00:00');
});

test('formatBytes formats byte sizes in KB and MB', () => {
  assert.equal(formatBytes(0), '0.0 KB');
  assert.equal(formatBytes(500), '0.5 KB');
  assert.equal(formatBytes(1024), '1.0 KB');
  assert.equal(formatBytes(1024 * 1024), '1.0 MB');
  assert.equal(formatBytes(5_200_000), '5.0 MB');
  assert.equal(formatBytes(-100), '0.0 KB');
});

test('escapeHtml escapes dangerous HTML characters', () => {
  assert.equal(escapeHtml('Hello World'), 'Hello World');
  assert.equal(escapeHtml('<script>alert("xss")</script>'), '&lt;script&gt;alert(&quot;xss&quot;)&lt;/script&gt;');
  assert.equal(escapeHtml("Tom & Jerry's"), 'Tom &amp; Jerry&#039;s');
  assert.equal(escapeHtml(''), '');
  assert.equal(escapeHtml(null), '');
  assert.equal(escapeHtml(undefined), '');
});

test('filterTracks filters tracks by title, artist, or album', () => {
  const tracks = [
    {
      id: 1,
      title: 'Sweetness',
      artist: 'Jimmy Eat World',
      album: 'Bleed American',
      genre: 'Rock',
      year: 2001,
      track_nr: 1,
      length_sec: 220,
      bitrate_kbps: 192,
      filesize_bytes: 5_000_000,
      filename: '01 - Sweetness.mp3',
      codec: 'MP3',
    },
    {
      id: 2,
      title: 'The Middle',
      artist: 'Jimmy Eat World',
      album: 'Bleed American',
      genre: 'Rock',
      year: 2001,
      track_nr: 2,
      length_sec: 166,
      bitrate_kbps: 192,
      filesize_bytes: 4_000_000,
      filename: '02 - The Middle.mp3',
      codec: 'MP3',
    },
  ];

  // Empty query returns all tracks
  assert.equal(filterTracks(tracks, '').length, 2);
  assert.equal(filterTracks(tracks, '   ').length, 2);

  // Title match
  const byTitle = filterTracks(tracks, 'middle');
  assert.equal(byTitle.length, 1);
  assert.equal(byTitle[0].id, 2);

  // Artist match
  const byArtist = filterTracks(tracks, 'jimmy');
  assert.equal(byArtist.length, 2);

  // Album match
  const byAlbum = filterTracks(tracks, 'Bleed');
  assert.equal(byAlbum.length, 2);

  // No match
  assert.equal(filterTracks(tracks, 'Nirvana').length, 0);
});

test('calculateStorage correctly breaks down audio, system, and free space', () => {
  const tracks = [
    {
      id: 1,
      title: 'Song 1',
      artist: 'Artist',
      album: 'Album',
      genre: 'Rock',
      year: 2004,
      track_nr: 1,
      length_sec: 200,
      bitrate_kbps: 192,
      filesize_bytes: 10 * 1024 * 1024, // 10 MB
      filename: '01.mp3',
      codec: 'MP3',
    },
    {
      id: 2,
      title: 'Song 2',
      artist: 'Artist',
      album: 'Album',
      genre: 'Rock',
      year: 2004,
      track_nr: 2,
      length_sec: 200,
      bitrate_kbps: 192,
      filesize_bytes: 20 * 1024 * 1024, // 20 MB
      filename: '02.mp3',
      codec: 'MP3',
    },
  ];

  const stats = calculateStorage(tracks, 20_000, 15_000);
  assert.equal(stats.totalMb, 20_000);
  assert.equal(stats.freeMb, 15_000);
  assert.equal(stats.usedMb, 5_000);
  assert.equal(stats.audioMb, 4_650); // usedMb (5000) - systemMb (350)
  assert.equal(stats.systemMb, 350);
  assert.equal(stats.usedPercent, 25);
  assert.equal(Math.round(stats.audioPercent + stats.systemPercent), 25);
  assert.equal(stats.freeGb, '14.6');
  assert.equal(stats.totalGb, '19.5');
  assert.equal(stats.hddLabelGb, 20);

  // 15GB Dell DJ actual capacity test (~14,305 MB, 23% used)
  const stats15Gb = calculateStorage(tracks, 14_305, 11_015);
  assert.equal(stats15Gb.totalMb, 14_305);
  assert.equal(stats15Gb.freeMb, 11_015);
  assert.equal(stats15Gb.usedMb, 3_290);
  assert.equal(stats15Gb.usedPercent, 23);
  assert.equal(stats15Gb.systemMb, 350);
  assert.equal(stats15Gb.audioMb, 2_940); // 3290 - 350
  assert.equal(Math.round(stats15Gb.audioPercent + stats15Gb.systemPercent), 23);
  assert.equal(stats15Gb.hddLabelGb, 15);
  assert.equal(stats15Gb.freeGb, '10.8');
  assert.equal(stats15Gb.totalGb, '14.0');

  // Edge cases
  const edgeStats = calculateStorage([], 0, -10);
  assert.equal(edgeStats.totalMb, 1);
  assert.equal(edgeStats.freeMb, 0);
});

test('getPlaylistTracks resolves track IDs preserving playlist order and skipping missing tracks', () => {
  const allTracks = [
    { id: 10, title: 'T10' },
    { id: 20, title: 'T20' },
    { id: 30, title: 'T30' },
  ];

  const playlist = {
    id: 1,
    name: 'My Mix',
    track_ids: [30, 999, 10], // 999 does not exist
  };

  const resolved = getPlaylistTracks(playlist, allTracks);
  assert.equal(resolved.length, 2);
  assert.equal(resolved[0].id, 30);
  assert.equal(resolved[1].id, 10);
});

test('getBatteryBars converts percentage to 0-4 bar scale', () => {
  assert.equal(getBatteryBars(0), 0);
  assert.equal(getBatteryBars(5), 0);
  assert.equal(getBatteryBars(15), 1);
  assert.equal(getBatteryBars(25), 1);
  assert.equal(getBatteryBars(40), 2);
  assert.equal(getBatteryBars(50), 2);
  assert.equal(getBatteryBars(70), 3);
  assert.equal(getBatteryBars(75), 3);
  assert.equal(getBatteryBars(90), 4);
  assert.equal(getBatteryBars(100), 4);
});

test('calculateMarqueeDuration clamps between 8 and 24 seconds', () => {
  assert.equal(calculateMarqueeDuration(50), 8);
  assert.equal(calculateMarqueeDuration(220), 10);
  assert.equal(calculateMarqueeDuration(1000), 24);
});

test('validateVirtualTrack validates required fields and value ranges', () => {
  const valid = validateVirtualTrack({
    title: 'Good Title',
    artist: 'Good Artist',
    year: 2003,
    bitrate_kbps: 192,
  });
  assert.equal(valid.valid, true);
  assert.equal(valid.errors.length, 0);

  const missing = validateVirtualTrack({});
  assert.equal(missing.valid, false);
  assert.ok(missing.errors.includes('Track title is required'));
  assert.ok(missing.errors.includes('Artist name is required'));

  const invalidRanges = validateVirtualTrack({
    title: 'T',
    artist: 'A',
    year: 1850,
    bitrate_kbps: -5,
  });
  assert.equal(invalidRanges.valid, false);
  assert.ok(invalidRanges.errors.includes('Year must be between 1900 and 2100'));
  assert.ok(invalidRanges.errors.includes('Bitrate must be greater than 0'));
});

test('BacklightController initializes lit and manages activity timeouts', async () => {
  const mockClasses = new Set();
  const mockElement = {
    classList: {
      add: (cls) => mockClasses.add(cls),
      remove: (cls) => mockClasses.delete(cls),
      contains: (cls) => mockClasses.has(cls),
    },
  };

  let stateChangeNotified = null;
  const ctrl = new BacklightController(30, mockElement, (isLit) => {
    stateChangeNotified = isLit;
  });

  assert.equal(ctrl.isBacklightOn(), true);
  assert.equal(mockClasses.has('backlight-off'), false);

  // Wait for 30ms timeout to fire
  await new Promise((resolve) => setTimeout(resolve, 50));

  assert.equal(ctrl.isBacklightOn(), false);
  assert.equal(mockClasses.has('backlight-off'), true);
  assert.equal(stateChangeNotified, false);

  // Wake up on activity
  ctrl.wake();
  assert.equal(ctrl.isBacklightOn(), true);
  assert.equal(mockClasses.has('backlight-off'), false);
  assert.equal(stateChangeNotified, true);

  // Manual turnOff
  ctrl.turnOff();
  assert.equal(ctrl.isBacklightOn(), false);
  assert.equal(mockClasses.has('backlight-off'), true);

  // setChassisElement sync
  const newClasses = new Set();
  const newElement = {
    classList: {
      add: (cls) => newClasses.add(cls),
      remove: (cls) => newClasses.delete(cls),
      contains: (cls) => newClasses.has(cls),
    },
  };

  ctrl.setChassisElement(newElement);
  assert.equal(newClasses.has('backlight-off'), true);

  ctrl.wake();
  assert.equal(newClasses.has('backlight-off'), false);

  // Clean up
  ctrl.destroy();
});
