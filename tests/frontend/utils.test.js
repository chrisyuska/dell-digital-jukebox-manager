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
  addToPlaylistIds,
  removeFromPlaylistIds,
  getBatteryBars,
  calculateMarqueeDuration,
  formatTrackLength,
  formatBitrate,
  BacklightController,
  compareText,
  groupLabel,
  sortTracksForListing,
  groupTracks,
  visibleWindow,
  formatTimeLeft,
  songKey,
  markDuplicateSongs,
  markExistingPlaylists,
  playlistSongKeys,
  trackIdsForSongKeys,
  isNewerVersion,
  songUploadSize,
  moveItem,
  dropIndex,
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

  assert.equal(stats15Gb.known, true);

  // Capacity not reported yet: flagged as unknown rather than shown as a tiny disk
  const edgeStats = calculateStorage([], 0, -10);
  assert.equal(edgeStats.known, false);
  assert.equal(edgeStats.totalMb, 1);
  assert.equal(edgeStats.freeMb, 0);
});

test('addToPlaylistIds appends new songs in order and skips ones already there', () => {
  assert.deepEqual(addToPlaylistIds([1, 2, 3], [5, 2, 4, 5]), { ids: [1, 2, 3, 5, 4], added: 2 });
  assert.deepEqual(addToPlaylistIds([], [7, 8]), { ids: [7, 8], added: 2 });
  assert.deepEqual(addToPlaylistIds([1], [1]), { ids: [1], added: 0 });
});

test('removeFromPlaylistIds drops the given songs and keeps the order of the rest', () => {
  assert.deepEqual(removeFromPlaylistIds([4, 1, 9, 2], new Set([1, 2])), [4, 9]);
  assert.deepEqual(removeFromPlaylistIds([4, 1], [7]), [4, 1]);
  assert.deepEqual(removeFromPlaylistIds([], [1]), []);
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

test('getBatteryBars converts percentage to the 0-3 bar scale', () => {
  assert.equal(getBatteryBars(0), 0);
  assert.equal(getBatteryBars(5), 0);
  assert.equal(getBatteryBars(6), 1);
  assert.equal(getBatteryBars(33), 1);
  assert.equal(getBatteryBars(34), 2);
  assert.equal(getBatteryBars(66), 2);
  assert.equal(getBatteryBars(67), 3);
  assert.equal(getBatteryBars(100), 3);
});

test('calculateMarqueeDuration clamps between 8 and 24 seconds', () => {
  assert.equal(calculateMarqueeDuration(50), 8);
  assert.equal(calculateMarqueeDuration(220), 10);
  assert.equal(calculateMarqueeDuration(1000), 24);
});

test('formatTrackLength and formatBitrate show a dash for values the player did not report', () => {
  assert.equal(formatTrackLength(216), '03:36');
  assert.equal(formatTrackLength(0), '–');
  assert.equal(formatBitrate(192), '192 kbps');
  assert.equal(formatBitrate(0), '–');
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

const libTrack = (id, title, artist, album, genre, track_nr) => ({
  id, title, artist, album, genre, track_nr, year: 2004, length_sec: 200,
  bitrate_kbps: 192, filesize_bytes: 1, filename: `${id}.mp3`, codec: 'MP3',
});

test('compareText is case-insensitive and number-aware', () => {
  assert.ok(compareText('abba', 'Beck') < 0);
  assert.ok(compareText('Track 2', 'Track 10') < 0);
  assert.equal(compareText('Muse', 'muse'), 0);
});

test('groupLabel falls back to Unknown for blank fields', () => {
  const t = libTrack(1, 'Song', '  ', '', 'Rock', 1);
  assert.equal(groupLabel(t, 'artist'), 'Unknown Artist');
  assert.equal(groupLabel(t, 'album'), 'Unknown Album');
  assert.equal(groupLabel(t, 'genre'), 'Rock');
});

test('sortTracksForListing orders by artist, album, track number, title', () => {
  const tracks = [
    libTrack(1, 'B', 'Zed', 'One', 'Pop', 2),
    libTrack(2, 'A', 'Zed', 'One', 'Pop', 1),
    libTrack(3, 'C', 'abba', 'Gold', 'Pop', 1),
    libTrack(4, 'D', 'Zed', 'Another', 'Pop', 9),
  ];
  assert.deepEqual(sortTracksForListing(tracks).map(t => t.id), [3, 4, 2, 1]);
  // Doesn't mutate the input
  assert.deepEqual(tracks.map(t => t.id), [1, 2, 3, 4]);
});

test('groupTracks groups, sorts names, and puts Unknown last', () => {
  const tracks = [
    libTrack(1, 'x', 'Muse', 'Absolution', 'Rock', 2),
    libTrack(2, 'y', '', 'Loose', 'Pop', 1),
    libTrack(3, 'z', 'beck', 'Odelay', 'Rock', 1),
    libTrack(4, 'w', 'Muse', 'Absolution', 'Rock', 1),
  ];
  const groups = groupTracks(tracks, 'artist');
  assert.deepEqual(groups.map(g => g.name), ['beck', 'Muse', 'Unknown Artist']);
  assert.deepEqual(groups[1].tracks.map(t => t.id), [4, 1]);
  assert.deepEqual(groupTracks(tracks, 'genre').map(g => [g.name, g.tracks.length]), [['Pop', 1], ['Rock', 3]]);
  assert.deepEqual(groupTracks([], 'album'), []);
});

test('visibleWindow keeps the selection in view', () => {
  assert.deepEqual(visibleWindow(3, 1, 5), { start: 0, end: 3 });
  assert.deepEqual(visibleWindow(100, 0, 5), { start: 0, end: 5 });
  assert.deepEqual(visibleWindow(100, 50, 5), { start: 48, end: 53 });
  assert.deepEqual(visibleWindow(100, 99, 5), { start: 95, end: 100 });
  assert.deepEqual(visibleWindow(100, 500, 5), { start: 95, end: 100 });
});

test('formatTimeLeft rounds to friendly units', () => {
  assert.equal(formatTimeLeft(30), 'less than a minute left');
  assert.equal(formatTimeLeft(5 * 60 + 10), 'about 5 min left');
  assert.equal(formatTimeLeft(60 * 60), 'about 1 hr left');
  assert.equal(formatTimeLeft(80 * 60), 'about 1 hr 20 min left');
  assert.equal(formatTimeLeft(-1), '');
  assert.equal(formatTimeLeft(Infinity), '');
});

test('songKey ignores case and spacing', () => {
  assert.equal(
    songKey({ artist: ' Muse', album: 'Absolution ', title: 'Time  Is Running Out' }),
    songKey({ artist: 'muse', album: 'ABSOLUTION', title: 'time is running out' }),
  );
  assert.notEqual(songKey({ artist: 'Muse', album: 'A', title: 'B' }), songKey({ artist: 'Muse', album: 'AB', title: '' }));
});

test('markDuplicateSongs flags songs on the player and songs picked twice', () => {
  const onPlayer = [{ artist: 'Muse', album: 'Absolution', title: 'Hysteria' }];
  const picked = [
    { path: 'a.mp3', artist: 'MUSE', album: 'Absolution', title: 'Hysteria' },
    { path: 'b.mp3', artist: 'Muse', album: 'Absolution', title: 'Butterflies and Hurricanes' },
    { path: 'c/b.mp3', artist: 'Muse', album: 'Absolution', title: 'Butterflies and Hurricanes' },
  ];
  assert.deepEqual(markDuplicateSongs(picked, onPlayer).map(m => [m.song.path, m.duplicate]), [
    ['a.mp3', true],
    ['b.mp3', false],
    ['c/b.mp3', true],
  ]);
  assert.deepEqual(markDuplicateSongs([], onPlayer), []);
});

test('markExistingPlaylists flags names the player has and names picked twice', () => {
  const picked = [{ name: 'Road Trip ' }, { name: 'Gym' }, { name: 'Gym' }, { name: 'road trip' }];
  assert.deepEqual(markExistingPlaylists(picked, [{ name: 'Road Trip' }]).map(m => m.exists), [true, false, true, false]);
});

test('playlistSongKeys and trackIdsForSongKeys find a playlist\'s songs on the player in order', () => {
  const picked = [
    { path: 'a.mp3', size: 1, artist: 'Muse', album: 'Absolution', title: 'Hysteria' },
    { path: 'b.mp3', size: 1, artist: 'Muse', album: 'Absolution', title: 'Time Is Running Out' },
    { path: 'c.mp3', size: 1, artist: 'Muse', album: 'Absolution', title: 'Failed To Send' },
  ];
  const keys = playlistSongKeys({ path: 'p.m3u8', name: 'P', songs: ['b.mp3', 'gone.mp3', 'a.mp3', 'c.mp3'], missing: 0 }, picked);
  assert.equal(keys.length, 3);
  const track = (id, title) => ({ id, title, artist: 'muse', album: 'Absolution' });
  const tracks = [track(7, 'Hysteria'), track(9, 'Time Is Running Out'), track(12, 'Hysteria')];
  assert.deepEqual(trackIdsForSongKeys([...keys, keys[0]], tracks), { ids: [9, 7], missing: 1 });
});

test('isNewerVersion compares release tags with the running version', () => {
  assert.equal(isNewerVersion('v0.9.0', '0.8.0'), true);
  assert.equal(isNewerVersion('v0.10.0', '0.9.3'), true);
  assert.equal(isNewerVersion('v1.0.0', '0.99.99'), true);
  assert.equal(isNewerVersion('v0.8.0', '0.8.0'), false);
  assert.equal(isNewerVersion('v0.7.9', '0.8.0'), false);
  assert.equal(isNewerVersion('v0.8.0', '0.8.0-beta.1'), true);
  assert.equal(isNewerVersion('v0.8.0-beta.2', '0.8.0'), false);
  assert.equal(isNewerVersion('nightly', '0.8.0'), false);
  assert.equal(isNewerVersion('v0.9.0', ''), false);
});

test('songUploadSize estimates converted songs at the chosen bitrate', () => {
  assert.equal(songUploadSize({ size: 5000, convert_from: null, length_sec: 0 }, 192), 5000);
  assert.equal(songUploadSize({ size: 30_000_000, convert_from: 'FLAC', length_sec: 60 }, 192), 1_440_000);
  assert.equal(songUploadSize({ size: 30_000_000, convert_from: 'FLAC', length_sec: 60 }, 320), 2_400_000);
  // Unknown length: the file's own size
  assert.equal(songUploadSize({ size: 30_000_000, convert_from: 'FLAC', length_sec: 0 }, 192), 30_000_000);
});

test('moveItem moves one song within a playlist, leaving the original alone', () => {
  const songs = ['a', 'b', 'c', 'd'];
  assert.deepEqual(moveItem(songs, 0, 2), ['b', 'c', 'a', 'd']);
  assert.deepEqual(moveItem(songs, 3, 0), ['d', 'a', 'b', 'c']);
  assert.deepEqual(moveItem(songs, 1, 99), ['a', 'c', 'd', 'b']);
  assert.deepEqual(moveItem(songs, 2, -5), ['c', 'a', 'b', 'd']);
  assert.deepEqual(moveItem(songs, 9, 0), songs);
  assert.deepEqual(songs, ['a', 'b', 'c', 'd']);
});

test('dropIndex turns the drop line into the position moveItem expects', () => {
  const songs = ['a', 'b', 'c', 'd'];
  const drop = (from, after) => moveItem(songs, from, dropIndex(from, after));
  assert.deepEqual(drop(0, 2), ['b', 'c', 'a', 'd']); // a dropped after c
  assert.deepEqual(drop(0, 3), ['b', 'c', 'd', 'a']); // after the last song
  assert.deepEqual(drop(3, -1), ['d', 'a', 'b', 'c']); // before the first
  assert.deepEqual(drop(3, 0), ['a', 'd', 'b', 'c']); // after a
  assert.deepEqual(drop(1, 0), songs); // just after the song above it: no move
  assert.deepEqual(drop(1, 1), songs); // after itself: no move
});
