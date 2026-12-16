import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const conf = JSON.parse(readFileSync(new URL('../../src-tauri/tauri.conf.json', import.meta.url), 'utf8'));

// The Windows installer finds an existing install under HKCU\Software\<publisher>\<product>.
// Changing the publisher or product name makes upgrading fail at "Uninstall before installing"
// with "Error launching installer" (the old uninstaller is run with an empty install folder).
test('Windows installer keeps finding earlier installs', () => {
  assert.equal(conf.bundle.publisher, 'Chris Yuska');
  assert.equal(conf.identifier, 'com.chrisyuska.delldjmanager');
  assert.equal(conf.productName, 'Dell Digital Jukebox Manager');
});
