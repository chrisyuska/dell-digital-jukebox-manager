import test from 'node:test';
import assert from 'node:assert/strict';
import { BackendBridge } from '../../dist-test/bridge.js';

test('BackendBridge REST API mode executes expected fetch endpoints', async () => {
  const calls = [];

  // Mock global fetch
  globalThis.fetch = async (url, options = {}) => {
    calls.push({ url, options });

    if (url === '/api/status') {
      return { json: async () => ({ model_name: 'Dell DJ Simulated', connected: true }) };
    }
    if (url === '/api/tracks') {
      return { json: async () => [{ id: 1, title: 'Track 1' }] };
    }
    if (url === '/api/tracks/42' && options.method === 'DELETE') {
      return { json: async () => ({ success: true }) };
    }
    if (url === '/api/tracks/upload') {
      return { json: async () => ({ id: 99, ...JSON.parse(options.body) }) };
    }
    if (url === '/api/owner') {
      return { json: async () => ({ success: true }) };
    }
    if (url === '/api/playlists' && options.method === 'POST') {
      return { json: async () => ({ id: 3, ...JSON.parse(options.body) }) };
    }
    if (url === '/api/playlists') {
      return { json: async () => [{ id: 1, name: 'Road Trip' }] };
    }
    if (url === '/api/playlists/5' && options.method === 'DELETE') {
      return { json: async () => ({ success: true }) };
    }
    if (url === '/api/lcd') {
      return { json: async () => ({ screen_mode: 'now_playing', title: 'Song' }) };
    }
    if (url === '/api/lcd/control') {
      return { json: async () => ({ screen_mode: 'menu', title: 'Menu' }) };
    }
    if (url === '/api/udev') {
      return { text: async () => 'SUBSYSTEM=="usb"' };
    }
    if (url === '/api/driver/status') {
      return { json: async () => ({ os: 'linux', driver_installed: true }) };
    }
    if (url === '/api/driver/install') {
      return { json: async () => ({ success: true, message: 'Driver installed' }) };
    }
    return { json: async () => ({}), text: async () => '' };
  };

  const bridge = new BackendBridge(false); // force REST API mode
  assert.equal(bridge.isTauri, false);

  const status = await bridge.getDeviceStatus();
  assert.equal(status.model_name, 'Dell DJ Simulated');

  const tracks = await bridge.getTracks();
  assert.equal(tracks.length, 1);

  await bridge.deleteTrack(42);
  const delTrackCall = calls.find(c => c.url === '/api/tracks/42');
  assert.ok(delTrackCall);
  assert.equal(delTrackCall.options.method, 'DELETE');

  const uploaded = await bridge.uploadVirtualTrack({ title: 'New Song' });
  assert.equal(uploaded.title, 'New Song');

  await bridge.setOwnerName("User's DJ");
  const ownerCall = calls.find(c => c.url === '/api/owner');
  assert.ok(ownerCall);

  const playlists = await bridge.getPlaylists();
  assert.equal(playlists[0].name, 'Road Trip');

  const createdPl = await bridge.createPlaylist('Favorites', [1, 2]);
  assert.equal(createdPl.name, 'Favorites');

  await bridge.deletePlaylist(5);
  const delPlCall = calls.find(c => c.url === '/api/playlists/5');
  assert.ok(delPlCall);

  const lcd = await bridge.getLcdDisplay();
  assert.equal(lcd.screen_mode, 'now_playing');

  const lcdCtrl = await bridge.controlLcd('scroll_down');
  assert.equal(lcdCtrl.screen_mode, 'menu');

  const udev = await bridge.getUdevRules();
  assert.ok(udev.includes('SUBSYSTEM'));

  const driver = await bridge.checkDriverStatus();
  assert.equal(driver.os, 'linux');

  const installMsg = await bridge.installDriver();
  assert.equal(installMsg, 'Driver installed');
});

test('BackendBridge Tauri mode invokes window.__TAURI__.core.invoke', async () => {
  const invokeCalls = [];

  globalThis.window = {
    __TAURI__: {
      core: {
        invoke: async (cmd, args) => {
          invokeCalls.push({ cmd, args });
          if (cmd === 'get_device_status') return { model_name: 'Dell DJ Tauri', connected: true };
          if (cmd === 'get_tracks') return [{ id: 10, title: 'Tauri Track' }];
          if (cmd === 'delete_track_file') return undefined;
          if (cmd === 'set_device_owner') return undefined;
          if (cmd === 'get_playlists') return [{ id: 2, name: 'Tauri Mix' }];
          if (cmd === 'create_new_playlist') return { id: 7, name: args.name, track_ids: args.trackIds };
          if (cmd === 'delete_playlist_by_id') return undefined;
          if (cmd === 'get_lcd_display') return { screen_mode: 'now_playing' };
          if (cmd === 'control_lcd') return { screen_mode: 'menu' };
          if (cmd === 'generate_udev_rules') return 'SUBSYSTEM=="usb", ATTR{idVendor}=="413c"';
          if (cmd === 'check_driver_status') return { os: 'windows', driver_installed: true };
          if (cmd === 'install_system_driver') return 'Driver installed via Tauri';
          return null;
        },
      },
    },
  };

  const bridge = new BackendBridge(true); // force Tauri mode
  assert.equal(bridge.isTauri, true);

  const status = await bridge.getDeviceStatus();
  assert.equal(status.model_name, 'Dell DJ Tauri');

  const tracks = await bridge.getTracks();
  assert.equal(tracks[0].title, 'Tauri Track');

  await bridge.deleteTrack(10);
  assert.ok(invokeCalls.some(c => c.cmd === 'delete_track_file' && c.args.trackId === 10));

  await bridge.setOwnerName('Tauri Owner');
  assert.ok(invokeCalls.some(c => c.cmd === 'set_device_owner' && c.args.ownerName === 'Tauri Owner'));

  const playlists = await bridge.getPlaylists();
  assert.equal(playlists[0].name, 'Tauri Mix');

  const newPl = await bridge.createPlaylist('New Mix', [10]);
  assert.equal(newPl.name, 'New Mix');

  await bridge.deletePlaylist(7);
  assert.ok(invokeCalls.some(c => c.cmd === 'delete_playlist_by_id' && c.args.id === 7));

  const lcd = await bridge.getLcdDisplay();
  assert.equal(lcd.screen_mode, 'now_playing');

  const lcdCtrl = await bridge.controlLcd('menu_mode');
  assert.equal(lcdCtrl.screen_mode, 'menu');

  const udev = await bridge.getUdevRules();
  assert.ok(udev.includes('413c'));

  const driver = await bridge.checkDriverStatus();
  assert.equal(driver.os, 'windows');

  const installRes = await bridge.installDriver();
  assert.equal(installRes, 'Driver installed via Tauri');
});

test('BackendBridge default constructor infers Tauri status from environment', () => {
  // 1. Without window.__TAURI__
  delete globalThis.window;
  const webBridge = new BackendBridge();
  assert.equal(webBridge.isTauri, false);

  // 2. With window.__TAURI__
  globalThis.window = { __TAURI__: {} };
  const tauriBridge = new BackendBridge();
  assert.equal(tauriBridge.isTauri, true);

  delete globalThis.window;
});

