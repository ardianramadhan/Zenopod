'use strict';

// Siapkan dist-release untuk rilis Windows versi Tauri: salin installer NSIS hasil `npx tauri build`
// dengan nama lama (Zenopod-Setup-<versi>.exe) dan tulis latest.yml, supaya pembaruan otomatis
// versi Electron (electron-updater) ikut memasangnya. Installer-nya sendiri memindahkan pengguna dari
// Electron (lihat src-tauri/windows/hooks.nsh). Tanpa blockmap: electron-updater mengunduh utuh.
//   npx tauri build && node scripts/prepare-release.js

const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

const ROOT = path.join(__dirname, '..');
const version = require(path.join(ROOT, 'package.json')).version;
const source = path.join(ROOT, 'src-tauri', 'target', 'release', 'bundle', 'nsis', `Zenopod_${version}_x64-setup.exe`);
if (!fs.existsSync(source)) throw new Error(`${source} tidak ada. Jalankan dulu: npx tauri build`);

const name = `Zenopod-Setup-${version}.exe`;
const dir = path.join(ROOT, 'dist-release');
fs.mkdirSync(dir, { recursive: true });
fs.copyFileSync(source, path.join(dir, name));

const bytes = fs.readFileSync(path.join(dir, name));
const sha512 = crypto.createHash('sha512').update(bytes).digest('base64');
const yml = `version: ${version}
files:
  - url: ${name}
    sha512: ${sha512}
    size: ${bytes.length}
path: ${name}
sha512: ${sha512}
releaseDate: '${new Date().toISOString()}'
`;
fs.writeFileSync(path.join(dir, 'latest.yml'), yml);
console.log(`dist-release/${name} (${(bytes.length / 1048576).toFixed(1)} MB) + latest.yml`);
