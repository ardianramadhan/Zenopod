// Section home (Beranda): kode tambahan (dimuat setelah app.js, lihat renderer/DESIGN.md).
// Kartu atas: sapaan + jam, cuaca, chip baterai, volume/kecerahan/Bluetooth.
// Detail: cari, Cuaca, Audio, Layar & Wi-Fi, Bluetooth, Perangkat terhubung, Laptop, Jam dunia,
// Aplikasi, Maskot, Wallpaper. Semua isi dari state app.js; app.js memanggil hmRender() saat state berubah.
'use strict';

const HM_DATE = new Intl.DateTimeFormat('id-ID', { weekday: 'long', day: 'numeric', month: 'short' });
const HM_ICON_OPEN = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z" /></svg>';
const HM_ICON_EJECT = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3 3.5 9h9z" /><path d="M3.5 12.5h9" /></svg>';
const HM_BOLT ='<svg viewBox="0 0 8 12" aria-hidden="true"><path d="M5 0.5 1 7h2.6L2.8 11.5 7 5H4.4z" /></svg>';
const hmEl = (tag, className, text) => {
  const el = document.createElement(tag);
  if (className) el.className = className;
  if (text != null) el.textContent = text;
  return el;
};

// Perubahan beruntun dalam satu event (mis. state + perangkat) cukup digambar sekali.
let hmQueued = false;
function hmRender() {
  if (hmQueued) return;
  hmQueued = true;
  queueMicrotask(() => {
    hmQueued = false;
    hmDraw();
  });
}

function hmDraw() {
  hmRenderNow();
  hmRenderChips();
  hmRenderControls();
  hmRenderAudioOut();
  hmRenderBluetooth();
  hmRenderDevices();
  hmRenderClocks();
  hmRenderApps();
  $('hm-pet-name').textContent = profile.buddyName || 'Zeno';
  if (weatherNow) {
    // Gradasi kartu cuaca mengikuti siang/malam dan hujan (satu titik fokus Beranda).
    $('home-wx').dataset.kind = weatherNow.kind ?? '';
    $('home-wx').dataset.day = String(weatherNow.isDay !== false);
  }
  for (const input of document.querySelectorAll('[data-pane="home"] .hm-range, .sec-home .hm-range')) hmFill(input);
  if (detail && inSection('home')) hmLoadWallpapers();
}

// ---------- Kartu atas ----------

function hmRenderNow() {
  const now = new Date();
  $('hm-now').textContent = `${HM_DATE.format(now)} · ${timeFormat.format(now)}`;
}

// Baterai laptop & perangkat Bluetooth yang melapor baterai (maks. 2), plus pengingat makan maskot.
function hmRenderChips() {
  const box = $('hw-devs');
  const chips = [];
  if (battery && hasBattery) {
    const pct = Math.round(battery.level * 100);
    chips.push({ name: 'Laptop', icon: LAPTOP_ICON, pct, low: pct <= 20 && !battery.charging, charging: battery.charging });
  }
  for (const d of connectedDevices.bluetooth.filter((x) => x.battery != null).slice(0, 2)) {
    const kind = d.kind === 'input' ? 'mouse' : d.kind;
    chips.push({ name: d.name, icon: DEVICE_ICONS[kind] ?? DEVICE_ICONS.other, pct: d.battery, low: d.battery <= 20 });
  }
  const els = chips.map((c) => {
    const chip = hmEl('span', `hm-chip${c.low ? ' low' : ''}${c.charging ? ' charging' : ''}`);
    chip.title = `${c.name}: ${c.pct}%${c.charging ? ', mengisi' : ''}`;
    chip.innerHTML = c.icon;
    chip.append(`${c.pct}%`);
    if (c.charging) chip.insertAdjacentHTML('beforeend', HM_BOLT);
    return chip;
  });
  if (petState && petState.hunger < 25) {
    const feed = hmEl('button', 'hm-chip hm-chip-act', `${profile.buddyName || 'Zeno'} lapar`);
    feed.type = 'button';
    feed.title = 'Beri makan (apel)';
    feed.addEventListener('click', () => window.kapsul.pet('feed', 'apple'));
    els.push(feed);
  }
  box.replaceChildren(...els);
}

const hmDragging = { volume: false, brightness: false };

function hmRenderControls() {
  const q = quick;
  const vol = $('hm-vol');
  vol.disabled = q?.volume == null;
  if (!hmDragging.volume && q?.volume != null) vol.value = String(q.volume);
  $('hm-vol-val').textContent = q?.volume == null ? '–' : q.muted ? 'Bisu' : `${vol.value}%`;
  const mute = $('hm-mute');
  mute.disabled = q?.volume == null;
  mute.classList.toggle('muted', Boolean(q?.muted));
  mute.setAttribute('aria-pressed', String(Boolean(q?.muted)));
  mute.title = q?.muted ? 'Nyalakan suara' : 'Bisukan';
  mute.setAttribute('aria-label', mute.title);
  $('hm-vol-wrap').classList.toggle('muted', Boolean(q?.muted));

  // Monitor tanpa dukungan kecerahan: slider disembunyikan, volume mengisi barisnya.
  $('hm-bri-wrap').hidden = q?.brightness == null;
  if (!hmDragging.brightness && q?.brightness != null) $('hm-bri').value = String(q.brightness);
  $('hm-bri-val').textContent = `${$('hm-bri').value}%`;

  const bt = $('hm-bt');
  bt.hidden = q?.bluetooth == null;
  bt.disabled = q?.bluetooth === 'Disabled';
  bt.setAttribute('aria-pressed', String(q?.bluetooth === 'On'));
  bt.title = q?.bluetooth === 'On' ? 'Matikan Bluetooth' : 'Nyalakan Bluetooth';
  bt.setAttribute('aria-label', bt.title);
}

// Isi bar slider mengikuti nilainya (CSS memakai --v).
function hmFill(input) {
  const min = Number(input.min) || 0;
  const max = Number(input.max) || 100;
  input.style.setProperty('--v', `${((Number(input.value) - min) / (max - min || 1)) * 100}%`);
}

// Geser: kirim paling cepat tiap 120 ms, nilai akhir saat dilepas (sama dengan slider detail di app.js).
for (const [id, what] of [['hm-vol', 'volume'], ['hm-bri', 'brightness']]) {
  const input = $(id);
  let last = 0;
  input.addEventListener('input', () => {
    hmDragging[what] = true;
    hmFill(input);
    $(`${id}-val`).textContent = `${input.value}%`;
    if (Date.now() - last > 120) {
      last = Date.now();
      window.kapsul.quickSet(what, input.value);
    }
  });
  input.addEventListener('change', () => {
    hmDragging[what] = false;
    window.kapsul.quickSet(what, input.value);
  });
}
for (const id of ['quick-volume', 'quick-brightness']) $(id).addEventListener('input', () => hmFill($(id)));
$('hm-mute').addEventListener('click', () => window.kapsul.quickSet('mute', 'toggle'));
$('hm-bt').addEventListener('click', () => window.kapsul.quickSet('bluetooth', quick?.bluetooth === 'On' ? 'off' : 'on'));

// ---------- Detail: perangkat ----------

function hmBattery(pct) {
  const bat = hmEl('span', `hm-batt${pct <= 20 ? ' low' : ''}`);
  const shell = hmEl('i');
  const fill = hmEl('b');
  fill.style.width = `${Math.max(8, Math.min(100, pct))}%`;
  shell.append(fill);
  bat.append(shell, `${pct}%`);
  return bat;
}

function hmItem({ icon, name, sub, extra = [] }) {
  const row = hmEl('div', 'hm-item');
  const i = hmEl('span', 'hm-item-ico');
  i.innerHTML = icon;
  const main = hmEl('span', 'hm-item-main');
  main.append(hmEl('b', null, name));
  if (sub) main.append(hmEl('small', null, sub));
  row.append(i, main, ...extra);
  return row;
}

function hmNote(text, action) {
  const box = hmEl('div', 'hm-empty');
  box.append(hmEl('p', 'hm-note', text));
  if (action) {
    const button = hmEl('button', 'hm-btn', action.label);
    button.type = 'button';
    button.addEventListener('click', action.run);
    box.append(button);
  }
  return box;
}

const hmBtOn = () => quick?.bluetooth === 'On';
const hmTurnBtOn = { label: 'Nyalakan Bluetooth', run: () => window.kapsul.quickSet('bluetooth', 'on') };

// Earbuds = perangkat audio Bluetooth pertama (yang melapor baterai didahulukan).
function hmRenderAudioOut() {
  const box = $('hm-audio-out');
  const audio = connectedDevices.bluetooth.filter((d) => d.kind === 'audio').sort((a, b) => (b.battery != null) - (a.battery != null));
  const d = audio[0];
  if (d) {
    box.replaceChildren(hmItem({ icon: HEADSET_ICON, name: d.name, sub: d.battery != null ? 'Earbuds tersambung' : 'Tersambung', extra: d.battery != null ? [hmBattery(d.battery)] : [] }));
  } else if (quick?.bluetooth === 'Off') {
    box.replaceChildren(hmNote('Bluetooth mati, jadi earbuds tidak tersambung.', hmTurnBtOn));
  } else {
    box.replaceChildren(hmNote('Belum ada earbuds tersambung. Hubungkan lewat Bluetooth Windows.'));
  }
}

function hmRenderBluetooth() {
  const list = $('bt-list');
  const devices = connectedDevices.bluetooth;
  if (devices.length) {
    list.replaceChildren(
      ...devices.map((d) => {
        const kind = d.kind === 'input' ? 'mouse' : d.kind;
        return hmItem({ icon: DEVICE_ICONS[kind] ?? DEVICE_ICONS.other, name: d.name, sub: 'Tersambung', extra: d.battery != null ? [hmBattery(d.battery)] : [] });
      }),
    );
  } else if (quick?.bluetooth === 'Off') {
    list.replaceChildren(hmNote('Bluetooth sedang mati. Nyalakan untuk menyambung earbuds atau mouse.', hmTurnBtOn));
  } else if (quick && quick.bluetooth == null) {
    list.replaceChildren(hmNote('Adaptor Bluetooth tidak terdeteksi. Periksa di Pengaturan Windows.'));
  } else {
    list.replaceChildren(hmNote('Belum ada perangkat tersambung. Pasangkan dari Pengaturan Bluetooth Windows.'));
  }
}

// USB & flashdisk: flashdisk bisa dibuka atau dikeluarkan dengan aman.
function hmRenderDevices() {
  const list = $('device-list');
  const drives = connectedDevices.drives;
  const usb = connectedDevices.usb.filter((d) => d.kind !== 'storage');
  const total = drives.length + usb.length;
  $('device-count').textContent = total ? `${total} perangkat` : '';
  if (!total) {
    list.replaceChildren(hmNote('Tidak ada USB atau flashdisk. Colokkan perangkat untuk membukanya dari sini.'));
    return;
  }
  const rows = drives.map((d) => {
    const name = d.label || `Drive ${d.letter}`;
    // Tombol ikon (dengan label teks untuk pembaca layar) supaya nama & sisa ruang tetap terbaca di kartu setengah lebar.
    const actions = [
      [HM_ICON_OPEN, `Buka ${name}`, () => window.kapsul.openDrive(d.letter)],
      [HM_ICON_EJECT, `Keluarkan ${name} dengan aman`, () => window.kapsul.ejectDrive(d.letter)],
    ].map(([icon, title, run]) => {
      const b = hmEl('button', 'hm-ibtn');
      b.type = 'button';
      b.innerHTML = icon;
      b.title = title;
      b.setAttribute('aria-label', title);
      b.addEventListener('click', run);
      return b;
    });
    const sub = `${d.letter} · ${bytesText(d.free)} kosong`;
    return hmItem({ icon: DEVICE_ICONS.storage, name, sub, extra: actions });
  });
  for (const d of usb) {
    rows.push(hmItem({ icon: DEVICE_ICONS[d.kind] ?? DEVICE_ICONS.other, name: d.name, sub: 'USB', extra: d.battery != null ? [hmBattery(d.battery)] : [] }));
  }
  list.replaceChildren(...rows);
}

// ---------- Detail: jam dunia ----------

const HM_TZ = (() => {
  try {
    return new Intl.DateTimeFormat('id-ID', { timeZoneName: 'short' }).formatToParts(new Date()).find((p) => p.type === 'timeZoneName')?.value ?? '';
  } catch {
    return '';
  }
})();

function hmRenderClocks() {
  const now = new Date();
  $('hm-local').textContent = HM_TZ ? `Selisih dari ${HM_TZ}` : '';
  $('hm-clocks').replaceChildren(
    ...WORLD_CLOCKS.map((city) => {
      const hour = hourIn(city.tz, now);
      const day = hour >= 6 && hour < 18;
      const diff = offsetMinutes(city.tz, now) / 60;
      const diffText = diff === 0 ? 'Sama' : `${diff > 0 ? '+' : '−'}${Math.abs(diff).toLocaleString('id-ID')} jam`;
      const row = hmItem({ icon: day ? WD_ICONS.sun : WD_ICONS.moon, name: city.name, sub: `${diffText} · ${day ? 'siang' : 'malam'}`, extra: [hmEl('b', 'hm-clock-time', clockIn(city.tz, now))] });
      row.classList.add('hm-clock');
      return row;
    }),
  );
}

// Jam & jam dunia cukup diperbarui saat menit berganti, hanya ketika Beranda terbuka.
let hmMinute = -1;
setInterval(() => {
  const minute = new Date().getMinutes();
  if (minute === hmMinute || !open || !inSection('home')) return;
  hmMinute = minute;
  hmRenderNow();
  hmRenderClocks();
}, 5000);

// ---------- Detail: aplikasi ----------

let hmAppsKey = null;
function hmRenderApps() {
  const box = $('hm-apps');
  const key = launcherApps.map((a) => `${a.index}:${a.name}:${a.icon ? 1 : 0}:${a.color ?? ''}`).join('|');
  if (key === hmAppsKey) return;
  hmAppsKey = key;
  if (!launcherApps.length) {
    box.replaceChildren(hmNote('Belum ada aplikasi favorit di panel.', { label: 'Tambah aplikasi', run: () => window.kapsul.openSettings('apps') }));
    return;
  }
  box.replaceChildren(
    ...launcherApps.map((item) => {
      const button = hmEl('button', 'hm-app');
      button.type = 'button';
      // Tombol 1–9 juga membuka aplikasi yang sama (lihat keydown di app.js).
      button.title = item.index < 9 ? `${item.name} (tombol ${item.index + 1})` : item.name;
      button.setAttribute('aria-label', `Buka ${item.name}`);
      const icon = hmEl('span', 'hm-app-icon');
      if (item.icon) {
        const img = hmEl('img');
        img.src = item.icon;
        img.alt = '';
        icon.append(img);
      } else {
        icon.textContent = initials(item.name);
        icon.style.background = item.color ?? 'var(--surface-hover)';
      }
      button.append(icon, hmEl('span', 'hm-app-name', item.name));
      button.addEventListener('click', () => launch(item.index));
      return button;
    }),
  );
}

// ---------- Detail: wallpaper ----------
// Koleksi wallpaper (sama dengan Pengaturan > Wallpaper): klik gambar = pasang, Tambah = pilih file.

const HM_WP_MAX = 6;
let hmWallState = null;
let hmWallLoadedAt = 0;

async function hmLoadWallpapers(force = false) {
  if (!force && Date.now() - hmWallLoadedAt < 15_000) return;
  hmWallLoadedAt = Date.now();
  try {
    hmRenderWallpapers(await window.settings.wallpapers());
  } catch {
    hmRenderWallpapers({ items: [], error: 'Koleksi wallpaper tidak bisa dibuka.' });
  }
}

async function hmWallAction(run) {
  try {
    const state = await run();
    if (state) hmRenderWallpapers(state);
  } catch {
    hmRenderWallpapers({ ...(hmWallState ?? { items: [] }), error: 'Wallpaper gagal diganti. Coba lagi.' });
  }
}

function hmRenderWallpapers(state) {
  hmWallState = state ?? { items: [] };
  const w = hmWallState;
  const box = $('hm-wp');
  const items = w.items ?? [];
  $('hm-wp-restore').hidden = !w.hasOriginal || !w.current;
  if (!items.length) {
    box.replaceChildren(hmNote(w.error ?? 'Belum ada gambar di koleksi wallpaper.', { label: 'Tambah gambar', run: () => hmWallAction(() => window.settings.wallpaperPick()) }));
    return;
  }
  const cells = items.slice(-HM_WP_MAX).reverse().map((item) => {
    const on = item.id === w.current;
    const cell = hmEl('button', `hm-wp-item${on ? ' on' : ''}`);
    cell.type = 'button';
    cell.setAttribute('aria-pressed', String(on));
    cell.setAttribute('aria-label', on ? 'Wallpaper terpasang' : 'Pasang wallpaper ini');
    cell.title = cell.getAttribute('aria-label');
    if (item.thumb) cell.style.backgroundImage = `url("${item.thumb}")`;
    if (!on) cell.addEventListener('click', () => hmWallAction(() => window.settings.wallpaperUse(item.id)));
    return cell;
  });
  const extra = [];
  if (w.error) extra.push(hmEl('p', 'hm-note hm-wp-error', w.error));
  if (items.length > HM_WP_MAX) {
    const more = hmEl('button', 'hm-link hm-wp-more', `${items.length - HM_WP_MAX} lainnya di Pengaturan`);
    more.type = 'button';
    more.addEventListener('click', () => window.kapsul.openSettings('wallpaper'));
    extra.push(more);
  }
  const grid = hmEl('div', 'hm-wp-grid');
  grid.append(...cells);
  box.replaceChildren(grid, ...extra);
}

$('hm-wp-add').addEventListener('click', () => hmWallAction(() => window.settings.wallpaperPick()));
$('hm-wp-restore').addEventListener('click', () => hmWallAction(() => window.settings.wallpaperUse('original')));
$('hm-wx-setup').addEventListener('click', () => window.kapsul.openSettings('weather'));

// Kartu Beranda yang bergantung pada keadaan mikrofon, Wi-Fi & Bluetooth ikut diperbarui.
window.kapsul.onQuickState(() => hmRender());
window.kapsul.onStats(() => hmRender());
window.kapsul.onWeather(() => hmRender());

hmRender();
