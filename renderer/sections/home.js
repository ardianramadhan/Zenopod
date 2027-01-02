// Section home (Beranda): kode tambahan (dimuat setelah app.js, lihat renderer/DESIGN.md).
// Kartu atas: sapaan + tanggal & jam, chip cuaca, kartu Sholat berikutnya & Perangkat tersambung (earbuds diutamakan).
// Detail: cari, Cuaca, Audio, Layar & Wi-Fi, Bluetooth, Perangkat terhubung, Laptop, Jam dunia,
// Aplikasi, Maskot, Wallpaper. Semua isi dari state app.js; app.js memanggil hmRender() saat state berubah.
'use strict';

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
  for (const input of document.querySelectorAll('[data-pane="home"] .hm-range')) hmFill(input);
  if (detail && inSection('home')) hmLoadWallpapers();
}

// ---------- Kartu atas ----------

const HM_DATE = new Intl.DateTimeFormat('id-ID', { weekday: 'long', day: 'numeric', month: 'short' });

function hmRenderNow() {
  const now = new Date();
  $('hm-now').textContent = `${HM_DATE.format(now)} · ${timeFormat.format(now)}`;
  hmRenderPrayer(now);
}

// Kartu Sholat berikutnya: nama, jam, sisa waktu, busur matahari (sunArc dari app.js).
// Jadwal mati = ajakan menyalakannya di Pengaturan.
function hmRenderPrayer(now) {
  const card = $('hm-prayer');
  const next = prayerNow?.enabled ? prayerNow.next : null;
  card.classList.toggle('is-empty', !next);
  if (!next) {
    $('hm-pr-name').textContent = 'Belum aktif';
    $('hm-pr-at').textContent = '';
    $('hm-pr-in').textContent = 'Nyalakan di Pengaturan';
    $('hm-pr-arc').innerHTML = '';
    card.title = '';
    card.setAttribute('aria-label', 'Nyalakan jadwal sholat');
    return;
  }
  $('hm-pr-name').textContent = next.name;
  $('hm-pr-at').textContent = timeFormat.format(next.at);
  $('hm-pr-in').textContent = untilText(next.at);
  $('hm-pr-arc').innerHTML = sunArc(prayerNow.times, now.getTime());
  card.title = prayerNow.city ? `Jadwal ${prayerNow.city}` : '';
  card.setAttribute('aria-label', `${next.name} ${timeFormat.format(next.at)}, ${untilText(next.at)}. Lihat jadwal sholat`);
}

$('hm-prayer').addEventListener('click', () => {
  if (prayerNow?.enabled && prayerNow.next) goToSection('agenda');
  else window.kapsul.openSettings('weather');
});

// Kartu Perangkat tersambung: maks. 2 baris. Urutan: earbuds/headset ber-baterai, perangkat Bluetooth lain
// ber-baterai, laptop, lalu perangkat tersambung tanpa info baterai.
function hmDeviceRows() {
  const rows = [];
  const bt = connectedDevices.bluetooth;
  const withBat = bt.filter((d) => d.battery != null);
  for (const d of [...withBat.filter((d) => d.kind === 'audio'), ...withBat.filter((d) => d.kind !== 'audio')]) {
    const kind = d.kind === 'input' ? 'mouse' : d.kind;
    rows.push({ name: d.name, icon: DEVICE_ICONS[kind] ?? DEVICE_ICONS.other, pct: d.battery, low: d.battery <= 20 });
  }
  if (battery && hasBattery) {
    const pct = Math.round(battery.level * 100);
    rows.push({ name: 'Laptop', icon: LAPTOP_ICON, pct, low: pct <= 20 && !battery.charging, charging: battery.charging });
  }
  for (const d of [...bt.filter((d) => d.battery == null), ...connectedDevices.usb]) {
    const kind = d.kind === 'input' ? 'mouse' : d.kind;
    rows.push({ name: d.name, icon: DEVICE_ICONS[kind] ?? DEVICE_ICONS.other, pct: null });
  }
  return rows;
}

function hmRenderChips() {
  const rows = hmDeviceRows();
  const box = $('hm-dev-rows');
  const card = $('hm-devcard');
  card.classList.toggle('is-empty', !rows.length);
  card.dataset.count = String(Math.min(rows.length, 2));
  if (!rows.length) {
    box.replaceChildren(hmEl('span', 'hm-card-sub', 'Belum ada perangkat'), hmEl('small', 'hm-card-foot', 'Sambungkan lewat Bluetooth'));
    card.setAttribute('aria-label', 'Belum ada perangkat tersambung. Lihat Bluetooth');
  } else {
    box.replaceChildren(
      ...rows.slice(0, 2).map((r) => {
        const row = hmEl('span', `hm-dev-row${r.low ? ' low' : ''}${r.charging ? ' charging' : ''}`);
        const icon = hmEl('span', 'hm-dev-ico');
        icon.innerHTML = r.icon;
        row.append(icon, hmEl('span', 'hm-dev-name', r.name));
        if (r.pct != null) {
          const bat = hmEl('span', 'hm-dev-bat');
          bat.style.setProperty('--hm-bat', String(r.pct));
          bat.append(hmEl('i'));
          row.append(hmEl('b', 'hm-dev-pct', `${r.pct}%`), bat);
          if (r.charging) row.querySelector('.hm-dev-pct').insertAdjacentHTML('beforeend', HM_BOLT);
        } else row.append(hmEl('small', 'hm-dev-pct off', 'Tersambung'));
        return row;
      }),
    );
    card.setAttribute('aria-label', `${rows.slice(0, 2).map((r) => (r.pct != null ? `${r.name} ${r.pct}%` : r.name)).join(', ')}. Lihat perangkat tersambung`);
  }
  card.title = rows.length > 2 ? `+${rows.length - 2} perangkat lain` : '';

  hmRenderNet();
}

// Chip internet di baris atas: tersambung + kecepatan unduh sekarang, atau "Offline" (merah).
const HM_NET_ICON = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 6.2a9 9 0 0 1 12 0M4.2 8.6a5.8 5.8 0 0 1 7.6 0M6.4 11a2.6 2.6 0 0 1 3.2 0" /><circle cx="8" cy="13" r="0.6" /></svg>';
const HM_OFF_ICON = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 6.2a9 9 0 0 1 4-2.2M10.5 4.3a9 9 0 0 1 3.5 1.9M6.4 11a2.6 2.6 0 0 1 3.2 0M2.5 2.5l11 11" /></svg>';
function hmRenderNet() {
  const chips = $('hw-devs');
  const online = navigator.onLine !== false;
  let chip = chips.querySelector('.hm-net');
  if (!chip) {
    chip = hmEl('span', 'hm-chip hm-net');
    chips.replaceChildren(chip);
  }
  chip.classList.toggle('off', !online);
  const down = netNow?.down ?? 0;
  const text = !online ? 'Offline' : down >= 1024 ? `↓ ${speedText(down)}` : 'Online';
  const key = `${online}|${text}`;
  if (chip.dataset.key === key) return;
  chip.dataset.key = key;
  chip.innerHTML = online ? HM_NET_ICON : HM_OFF_ICON;
  chip.append(text);
  chip.title = online ? `Internet tersambung · unduh ${speedText(down)}, unggah ${speedText(netNow?.up ?? 0)}` : 'Internet tidak tersambung';
}
window.hmNet = hmRenderNet;
window.addEventListener('online', hmRenderNet);
window.addEventListener('offline', hmRenderNet);

$('hm-devcard').addEventListener('click', () => {
  setDetail(true);
  setTimeout(() => $('bt-list').closest('.hm-tile')?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }), 260);
});

// Isi bar slider mengikuti nilainya (CSS memakai --v).
function hmFill(input) {
  const min = Number(input.min) || 0;
  const max = Number(input.max) || 100;
  input.style.setProperty('--v', `${((Number(input.value) - min) / (max - min || 1)) * 100}%`);
}

for (const id of ['quick-volume', 'quick-brightness']) $(id).addEventListener('input', () => hmFill($(id)));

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
