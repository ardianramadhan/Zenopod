'use strict';

// Pratinjau island tanpa menjalankan Zenopod: renderer/index.html dibuka di Edge headless dengan
// __TAURI__ palsu (jembatan JS & app.js berjalan apa adanya), event dari fixtures.json dikirim ke halaman,
// lalu island difoto pada ukuran aslinya. Untuk memeriksa desain section dengan cepat.
//
//   node tools/island-preview/preview.js --section home --out home.png
//   node tools/island-preview/preview.js --section music --detail --out music-detail.png
//   node tools/island-preview/preview.js --state pill --out pill.png
//   node tools/island-preview/preview.js --section home --eval "setDetail(true)" --log
// Pilihan: --state pill|open (bawaan open) · --section <id> · --detail · --eval "<js>" (dijalankan setelah siap)
//          --fixtures <file> (bawaan fixtures.json di folder ini, ditambah fixtures-<section>.json) ·
//          --port <cdp> (bawaan 9452) · --size <lebar>x<tinggi> (mis. kartu peek 376x110) · --scale 2 (retina) ·
//          --log (cetak error konsol)

const { spawn, spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');

const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : fallback;
};
const flag = (name) => args.includes(`--${name}`);
const ROOT = path.join(__dirname, '..', '..');
const fixtures = JSON.parse(fs.readFileSync(opt('fixtures', path.join(__dirname, 'fixtures.json')), 'utf8'));
// Data contoh tambahan per section (fixtures-<section>.json) menimpa / menambah event & jawaban invoke.
for (const file of fs.readdirSync(__dirname).filter((f) => /^fixtures-[a-z]+\.json$/.test(f)).sort()) {
  const extra = JSON.parse(fs.readFileSync(path.join(__dirname, file), 'utf8'));
  Object.assign((fixtures.events ??= {}), extra.events ?? {});
  Object.assign((fixtures.invokes ??= {}), extra.invokes ?? {});
}
const state = opt('state', 'open');
const detail = flag('detail');
const size = opt('size')?.split('x').map(Number) ?? (state === 'pill' ? [236, 40] : detail ? [580, 468] : [580, 152]);
const out = path.resolve(opt('out', `island-${opt('section', state)}.png`));
const port = Number(opt('port', '9452'));
// Skala piksel (2 = tajam untuk layar retina / landing page).
const scale = Number(opt('scale', '1'));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

// __TAURI__ palsu: listen = simpan callback per kanal, invoke ipc_invoke = jawaban dari fixtures.invokes.
const STUB = `
  (() => {
    const listeners = {};
    const invokes = ${JSON.stringify(fixtures.invokes ?? {})};
    window.__preview = { listeners, sent: [] };
    window.__preview.emit = (channel, payload) => (listeners[channel] ?? []).forEach((cb) => cb({ payload }));
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, { channel, args } = {}) => {
          if (cmd === 'ipc_send') { window.__preview.sent.push([channel, args]); return null; }
          return channel in invokes ? invokes[channel] : null;
        },
      },
      event: {
        listen: async (channel, cb) => { (listeners[channel] ??= []).push(cb); return () => {}; },
      },
    };
  })();
`;

(async () => {
  const edgeCandidates = [
    'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
    'C:/Program Files/Microsoft/Edge/Application/msedge.exe',
  ];
  const edgePath = edgeCandidates.find((p) => fs.existsSync(p));
  if (!edgePath) throw new Error('Microsoft Edge tidak ditemukan');
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'island-preview-'));
  const edge = spawn(edgePath, ['--headless=new', `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, `--force-device-scale-factor=${scale}`, 'about:blank']);
  try {
    let target;
    for (let i = 0; i < 40 && !target; i++) {
      await wait(150);
      try {
        target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === 'page');
      } catch {}
    }
    if (!target) throw new Error('Edge headless tidak merespons');
    const ws = new WebSocket(target.webSocketDebuggerUrl);
    await new Promise((r) => ws.addEventListener('open', r));
    let id = 0;
    const pending = new Map();
    const errors = [];
    ws.addEventListener('message', (m) => {
      const msg = JSON.parse(m.data);
      if (pending.has(msg.id)) {
        pending.get(msg.id)(msg);
        pending.delete(msg.id);
      }
      if (msg.method === 'Runtime.exceptionThrown') errors.push(msg.params.exceptionDetails.exception?.description?.split('\n').slice(0, 2).join(' '));
      if (msg.method === 'Runtime.consoleAPICalled' && msg.params.type === 'error') errors.push(msg.params.args.map((a) => a.value ?? a.description).join(' '));
    });
    const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
    const evaluate = async (expression) => {
      const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
      if (r.result.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description ?? 'eval gagal');
      return r.result.result?.value;
    };

    await send('Page.enable');
    await send('Runtime.enable');
    await send('Emulation.setDeviceMetricsOverride', { width: size[0], height: size[1], deviceScaleFactor: scale, mobile: false });
    await send('Emulation.setDefaultBackgroundColorOverride', { color: { r: 0, g: 0, b: 0, a: 0 } });
    await send('Page.addScriptToEvaluateOnNewDocument', { source: STUB });
    // Tanpa jejak sesi sebelumnya (section terakhir disimpan di localStorage).
    await send('Page.navigate', { url: 'file:///' + path.join(ROOT, 'renderer', 'index.html').replace(/\\/g, '/') });
    await wait(1200);

    // Kirim semua event contoh, lalu buka island (seperti main process).
    await evaluate(`(() => {
      const events = ${JSON.stringify(fixtures.events)};
      for (const [channel, payload] of Object.entries(events)) window.__preview.emit(channel, payload);
      return Object.keys(window.__preview.listeners).length;
    })()`);
    if (state !== 'pill') {
      await evaluate(`window.__preview.emit('kapsul:expanded', true); 1`);
      await wait(400);
    }
    const section = opt('section');
    if (section) await evaluate(`goToSection(${JSON.stringify(section)}, { sound: false }); 1`);
    if (detail) await evaluate(`setDetail(true); 1`);
    const extra = opt('eval');
    if (extra) await evaluate(`(async () => { ${extra}; return 1; })()`);
    await wait(900);
    const shot = await send('Page.captureScreenshot', { format: 'png' });
    fs.writeFileSync(out, Buffer.from(shot.result.data, 'base64'));
    console.log(`${out} (${size[0]}x${size[1]})`);
    if (flag('log') || errors.length) console.log(errors.length ? 'error konsol:\n  ' + errors.join('\n  ') : 'tanpa error konsol');
    ws.close();
  } finally {
    // Proses peluncur Edge keluar setelah menyalakan browser yang sebenarnya, jadi edge.kill() / taskkill /T
    // tidak mengenainya. Minta browser menutup dirinya (Browser.close), lalu sapu sisa proses milik profil ini.
    try {
      const { webSocketDebuggerUrl } = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
      const browser = new WebSocket(webSocketDebuggerUrl);
      await new Promise((r, j) => {
        browser.addEventListener('open', r);
        browser.addEventListener('error', j);
      });
      browser.send(JSON.stringify({ id: 1, method: 'Browser.close' }));
      await wait(600);
    } catch {}
    edge.kill();
    if (process.platform === 'win32') {
      const name = path.basename(profile).replace(/'/g, '');
      spawnSync('powershell', ['-NoProfile', '-Command', `Get-CimInstance Win32_Process -Filter "Name='msedge.exe'" | Where-Object { $_.CommandLine -like '*${name}*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }`], { stdio: 'ignore' });
    }
    // Edge butuh sesaat untuk melepas folder profilnya; gagal dihapus tidak apa-apa (folder sementara).
    setTimeout(() => {
      try {
        fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
      } catch {}
    }, 500);
  }
})().catch((e) => {
  console.error(String(e));
  process.exit(1);
});
