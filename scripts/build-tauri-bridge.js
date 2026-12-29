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
      // File tidak membawa path di WebView2: objek File diteruskan apa adanya, lalu shelfAdd mengirimnya
      // ke Rust lewat postMessageWithAdditionalObjects (Rust membaca path aslinya, lihat src-tauri/src/drop.rs).
      .replace(/filePaths: \(files\) => files\.map\(\(file\) => webUtils\.getPathForFile\(file\)\)\.filter\(Boolean\)/, 'filePaths: (files) => [...files]')
      .replace(/shelfAdd: \(paths\) => send\('kapsul:shelf-add', paths\)/, 'shelfAdd: (paths) => shelfAdd(paths)')
      // ArrayBuffer tidak bisa lewat JSON (jadi {}): rekaman suara dikirim sebagai base64.
      .replace(/invoke\('kapsul:audio', wav, mode\)/, "invoke('kapsul:audio', toBase64(wav), mode)")
      // preload-settings memakai pola on: (callback) => ipcRenderer.on('x', ...) langsung.
      .replace(/\(callback\) => ipcRenderer\.on\('([^']+)', \(\) => callback\(\)\)/g, "(callback) => on('$1')(() => callback())")
      .replace(/\(callback\) => ipcRenderer\.on\('([^']+)', \(_event, (\w+)\) => callback\(\2\)\)/g, "(callback) => on('$1')(callback)");
    if (/ipcRenderer|contextBridge|require\(|webUtils/.test(body)) throw new Error(`${file}: pola preload belum didukung`);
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
  // listen() di Tauri async: sinyal "siap" (*:ready) ditahan sampai semua listener terpasang, supaya keadaan
  // awal yang dikirim Rust saat itu (mis. jadwal sholat) tidak lewat sebelum ada yang mendengar.
  const listening = [];
  const send = (channel, ...args) => {
    const go = () => T.core.invoke('ipc_send', { channel, args }).catch((error) => console.warn(channel, error));
    if (!channel.endsWith(':ready')) return go();
    // Skrip yang dimuat setelahnya (renderer/sections/*.js) ikut ditunggu: tunggu halaman selesai diurai dulu.
    const parsed = document.readyState === 'loading' ? new Promise((r) => document.addEventListener('DOMContentLoaded', r, { once: true })) : Promise.resolve();
    parsed.then(() => Promise.allSettled(listening)).then(go);
  };
  const invoke = (channel, ...args) => T.core.invoke('ipc_invoke', { channel, args });
  const on = (channel) => (callback) => {
    listening.push(T.event.listen(channel, (event) => callback(event.payload)));
  };
  const shelfAdd = (items) => {
    const files = items.filter((item) => item instanceof File);
    if (files.length) window.chrome.webview.postMessageWithAdditionalObjects('zenopod:shelf-add', files);
    const paths = items.filter((item) => typeof item === 'string');
    if (paths.length) send('kapsul:shelf-add', paths);
  };
  const toBase64 = (buffer) => {
    const bytes = new Uint8Array(buffer);
    let text = '';
    for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(text);
  };

${objects.join('\n\n')}
})();
`;

fs.writeFileSync(path.join(ROOT, 'renderer', 'tauri-bridge.js'), bridge);
console.log('renderer/tauri-bridge.js dibuat');
