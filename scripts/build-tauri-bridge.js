'use strict';

// Membuat renderer/tauri-bridge.js dari preload Electron: window.kapsul / window.settings / window.snip
// yang sama, tetapi memanggil perintah Rust (src-tauri) lewat __TAURI__. Jalankan ulang setelah preload berubah:
//   npm run build:bridge

const fs = require('node:fs');
const path = require('node:path');

const ROOT = path.join(__dirname, '..');

// Isi objek di exposeInMainWorld('<nama>', { ... }) dari satu file preload.
function exposed(file) {
  const src = fs.readFileSync(path.join(ROOT, file), 'utf8');
  const out = [];
  const re = /contextBridge\.exposeInMainWorld\('(\w+)', \{([\s\S]*?)\n\}\);/g;
  for (const m of src.matchAll(re)) {
    const body = m[2]
      .replace(/ipcRenderer\.send\(/g, 'send(')
      .replace(/ipcRenderer\.invoke\(/g, 'invoke(')
      .replace(/webUtils\.getPathForFile\(file\)/g, 'dropPath(file)')
      // preload-settings memakai pola on: (callback) => ipcRenderer.on('x', ...) langsung.
      .replace(/\(callback\) => ipcRenderer\.on\('([^']+)', \(\) => callback\(\)\)/g, "(callback) => on('$1')(() => callback())")
      .replace(/\(callback\) => ipcRenderer\.on\('([^']+)', \(_event, (\w+)\) => callback\(\2\)\)/g, "(callback) => on('$1')(callback)");
    if (/ipcRenderer|contextBridge|require\(/.test(body)) throw new Error(`${file}: pola preload belum didukung`);
    out.push(`  window.${m[1]} = {${body}\n  };`);
  }
  return out;
}

const objects = ['preload.js', 'preload-settings.js', 'preload-snip.js'].flatMap(exposed);

const bridge = `'use strict';

// Dibuat otomatis oleh scripts/build-tauri-bridge.js dari preload*.js — jangan diubah manual.
// Di Zenopod versi Rust (Tauri), API window.kapsul / window.settings / window.snip dibuat di sini dan
// meneruskan pesan ke src-tauri. Di Electron, preload sudah menyediakannya, jadi file ini tidak berbuat apa-apa.
(() => {
  const T = window.__TAURI__;
  if (!T || window.kapsul || window.settings) return;
  const send = (channel, ...args) => {
    T.core.invoke('ipc_send', { channel, args }).catch((error) => console.warn(channel, error));
  };
  const invoke = (channel, ...args) => T.core.invoke('ipc_invoke', { channel, args });
  const on = (channel) => (callback) => {
    T.event.listen(channel, (event) => callback(event.payload));
  };
  // Path file yang dilepas ke jendela: dicatat dari event drag-drop Tauri (File tidak membawa path).
  let dropped = [];
  T.event.listen('tauri://drag-drop', (event) => {
    dropped = event.payload?.paths ?? [];
  });
  const dropPath = (file) => dropped.find((p) => p.split(/[\\\\/]/).pop() === file.name) ?? '';

${objects.join('\n\n')}
})();
`;

fs.writeFileSync(path.join(ROOT, 'renderer', 'tauri-bridge.js'), bridge);
console.log('renderer/tauri-bridge.js dibuat');
