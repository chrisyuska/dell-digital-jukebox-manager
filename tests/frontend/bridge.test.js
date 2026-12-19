import test from 'node:test';
import assert from 'node:assert/strict';
import { BackendBridge, NOT_IN_APP, findInvoke } from '../../dist-test/bridge.js';

/** A stand-in for Tauri's invoke that records calls and answers from `replies` */
function fakeInvoke(replies = {}) {
  const calls = [];
  const invoke = async (cmd, args) => {
    calls.push({ cmd, args });
    const reply = replies[cmd];
    return typeof reply === 'function' ? reply(args) : reply;
  };
  return { invoke, calls };
}

test('every bridge method calls its Rust command with the argument names the commands expect', async () => {
  const { invoke, calls } = fakeInvoke({
    get_device_status: { model_name: 'Dell Digital Jukebox', connected: true },
    get_tracks: [{ id: 10, title: 'Track' }],
    get_playlists: [{ id: 2, name: 'Mix' }],
    create_new_playlist: args => ({ id: 7, name: args.name, track_ids: args.trackIds }),
    generate_udev_rules: 'SUBSYSTEM=="usb", ATTR{idVendor}=="041e"',
    install_system_driver: 'installed',
    pick_folder: null,
  });
  const bridge = new BackendBridge(invoke);
  assert.equal(bridge.available, true);

  assert.equal((await bridge.getDeviceStatus()).model_name, 'Dell Digital Jukebox');
  assert.equal((await bridge.getTracks())[0].title, 'Track');
  assert.equal((await bridge.getPlaylists())[0].name, 'Mix');
  assert.deepEqual(await bridge.createPlaylist('New Mix', [10, 11]), { id: 7, name: 'New Mix', track_ids: [10, 11] });
  assert.ok((await bridge.getUdevRules()).includes('041e'));
  assert.equal(await bridge.installDriver(), 'installed');
  assert.equal(await bridge.pickFolder(), null);

  await bridge.deleteTrack(10);
  await bridge.updateTrackTags(10, { title: 'Yellow' });
  await bridge.setOwnerName("Pat's DJ");
  await bridge.deletePlaylist(7);
  await bridge.setPlaylistTracks(7, [10, 12]);
  await bridge.editPlaylist(7, 'Road Trip', [12, 10]);
  await bridge.controlLcd('menu_mode');
  await bridge.controlLcd('select_track', '10');
  await bridge.getTrackAudio(10);
  await bridge.startBackup([1, 2], '/music/backup', true);
  await bridge.openFolder('/music/backup');
  await bridge.pickFolder('/music');
  await bridge.scanSongs(['/music/a.mp3', '/music/Album']);
  await bridge.startUpload(['/music/a.mp3'], 256);
  await bridge.pickSongFiles();
  await bridge.pickSongFolders();
  await bridge.getUploadStatus();
  await bridge.getUploadedTracks();
  await bridge.cancelUpload();
  await bridge.getAppVersion();

  const sent = name => calls.filter(c => c.cmd === name).map(c => c.args);
  assert.deepEqual(sent('delete_track_file'), [{ trackId: 10 }]);
  assert.deepEqual(sent('update_track_tags'), [{ trackId: 10, edit: { title: 'Yellow' } }]);
  assert.deepEqual(sent('set_device_owner'), [{ ownerName: "Pat's DJ" }]);
  assert.deepEqual(sent('delete_playlist_by_id'), [{ id: 7 }]);
  assert.deepEqual(sent('set_playlist_tracks'), [{ id: 7, trackIds: [10, 12] }]);
  assert.deepEqual(sent('edit_playlist'), [{ id: 7, name: 'Road Trip', trackIds: [12, 10] }]);
  assert.deepEqual(sent('control_lcd'), [{ action: 'menu_mode', param: undefined }, { action: 'select_track', param: '10' }]);
  assert.deepEqual(sent('get_track_audio'), [{ trackId: 10 }]);
  assert.deepEqual(sent('start_backup'), [{ trackIds: [1, 2], dest: '/music/backup', exportPlaylists: true }]);
  assert.deepEqual(sent('open_folder'), [{ path: '/music/backup' }]);
  assert.deepEqual(sent('pick_folder'), [{ start: null }, { start: '/music' }]);
  assert.deepEqual(sent('scan_songs'), [{ paths: ['/music/a.mp3', '/music/Album'] }]);
  assert.deepEqual(sent('start_upload'), [{ paths: ['/music/a.mp3'], bitrate: 256 }]);
  for (const cmd of ['get_app_version', 'pick_song_files', 'pick_song_folders', 'get_upload_status', 'get_uploaded_tracks', 'cancel_upload']) {
    assert.deepEqual(sent(cmd), [{}], cmd);
  }
});

test('the remaining commands are wired to the right names', async () => {
  const { invoke, calls } = fakeInvoke();
  const bridge = new BackendBridge(invoke);
  await bridge.getLcdDisplay();
  await bridge.checkDriverStatus();
  await bridge.getDebugInfo();
  await bridge.getTrackAudioProgress();
  await bridge.defaultBackupFolder();
  await bridge.getBackupStatus();
  await bridge.cancelBackup();
  assert.deepEqual(calls.map(c => c.cmd), [
    'get_lcd_display',
    'check_driver_status',
    'get_debug_info',
    'get_track_audio_progress',
    'default_backup_folder',
    'get_backup_status',
    'cancel_backup',
  ]);
});

test('errors from the app reach the caller', async () => {
  const bridge = new BackendBridge(async () => {
    throw 'The player is busy';
  });
  await assert.rejects(bridge.deleteTrack(1), err => err === 'The player is busy');
});

test('outside the app every call fails with a clear message instead of hanging', async () => {
  delete globalThis.window;
  assert.equal(findInvoke(), null);
  const bridge = new BackendBridge();
  assert.equal(bridge.available, false);
  await assert.rejects(bridge.getTracks(), { message: NOT_IN_APP });
});

test("the app's invoke is found on window.__TAURI__", async () => {
  const { invoke, calls } = fakeInvoke({ get_tracks: [] });
  globalThis.window = { __TAURI__: { core: { invoke } } };
  try {
    assert.equal(findInvoke(), invoke);
    const bridge = new BackendBridge();
    assert.equal(bridge.available, true);
    await bridge.getTracks();
    assert.deepEqual(calls, [{ cmd: 'get_tracks', args: {} }]);

    // A __TAURI__ object without core.invoke isn't the app
    globalThis.window = { __TAURI__: {} };
    assert.equal(findInvoke(), null);
  } finally {
    delete globalThis.window;
  }
});
