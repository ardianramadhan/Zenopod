// Kartu peek (notifikasi): suasana & ikon bergerak per jenis kartu (lihat renderer/DESIGN.md).
// Dimuat setelah app.js; renderPeek() memanggil window.peekDecor(peek) untuk memilih:
//   tone  = latar gradasi (data-tone di .peek, gaya di sections/peek.css)
//   html  = ikon SVG di .peek-glyph (bagian bergerak diberi kelas g-*); icon = gambar ikon aplikasi
//   eyes  = true: mata Zeno tetap tampil (kartu yang memang Zeno yang bicara)
//   device = true: lencana cincin baterai Bluetooth / USB (renderPeekDevice di app.js)
//   time  = teks di kanan kartu (mis. persen baterai); vars = variabel CSS untuk ikon (mis. --lvl)
'use strict';

const PEEK_SVG = (inner, extra = '') => `<svg viewBox="0 0 24 24" aria-hidden="true"${extra}>${inner}</svg>`;

const PEEK_ICONS = {
  sunrise: PEEK_SVG(
    '<g class="g-rays"><path d="M12 4.5v2M5.4 7.9l1.4 1.4M18.6 7.9l-1.4 1.4M3 13.5h2M19 13.5h2" /></g>' +
      '<path class="g-rise g-fill" d="M7 16.5a5 5 0 0 1 10 0z" /><path d="M2.5 16.5h19" /><path class="g-faint" d="M7.5 19.5h9" />',
  ),
  sun: PEEK_SVG(
    '<g class="g-rays"><path d="M12 2.5v2.4M12 19.1v2.4M2.5 12h2.4M19.1 12h2.4M5.3 5.3l1.7 1.7M17 17l1.7 1.7M5.3 18.7 7 17M17 7l1.7-1.7" /></g>' +
      '<circle class="g-fill" cx="12" cy="12" r="4.4" />',
  ),
  sunset: PEEK_SVG(
    '<path class="g-set g-fill" d="M7 15.5a5 5 0 0 1 10 0z" /><path d="M2.5 15.5h19" /><path class="g-faint" d="M6 18.5h12M9 21h6" />' +
      '<path class="g-down" d="M12 3.5v5M9.8 6.5 12 8.7l2.2-2.2" />',
  ),
  moon: PEEK_SVG(
    '<path class="g-moon g-fill" d="M18.5 14.6A7.6 7.6 0 1 1 9.4 5.5a6 6 0 0 0 9.1 9.1z" />' +
      '<path class="g-star s1 g-fill" d="M18 3.5l.6 1.4 1.4.6-1.4.6-.6 1.4-.6-1.4-1.4-.6 1.4-.6z" />' +
      '<path class="g-star s2 g-fill" d="M21 9l.4.9.9.4-.9.4-.4.9-.4-.9-.9-.4.9-.4z" />',
  ),
  bell: PEEK_SVG(
    '<g class="g-bell"><path d="M6 16.5h12l-1.5-2.2V10a4.5 4.5 0 0 0-9 0v4.3z" /><path d="M10.2 19.2a1.9 1.9 0 0 0 3.6 0" /></g>' +
      '<path class="g-wave w1" d="M3.6 9.8a8.6 8.6 0 0 1 2.1-4.3" /><path class="g-wave w2" d="M20.4 9.8a8.6 8.6 0 0 0-2.1-4.3" />',
  ),
  stopwatch: PEEK_SVG('<circle cx="12" cy="13.5" r="7" /><path d="M10 2.8h4M12 2.8v3.7M18.2 7.3l1.2-1.2" /><path class="g-hand" d="M12 13.5V9.3" /><circle class="g-fill" cx="12" cy="13.5" r="1" />'),
  calendar: PEEK_SVG('<rect x="3.5" y="5" width="17" height="15" rx="3" /><path d="M3.5 9.5h17M8 3v4M16 3v4" /><circle class="g-dot g-fill" cx="15.5" cy="14.5" r="1.8" />'),
  call: PEEK_SVG('<path d="M5 13v-1a7 7 0 0 1 14 0v1" /><rect x="3.5" y="13" width="4" height="6" rx="1.6" /><rect x="16.5" y="13" width="4" height="6" rx="1.6" /><path class="g-wave w1" d="M9.5 16.5h.01M12 16.5h.01M14.5 16.5h.01" />'),
  drop: PEEK_SVG(
    '<path class="g-drop g-fill" d="M12 3c2.6 3.3 4.8 5.9 4.8 8.6a4.8 4.8 0 0 1-9.6 0C7.2 8.9 9.4 6.3 12 3z" />' +
      '<ellipse class="g-ripple r1" cx="12" cy="20.5" rx="6.5" ry="1.4" /><ellipse class="g-ripple r2" cx="12" cy="20.5" rx="6.5" ry="1.4" />',
  ),
  breath: PEEK_SVG('<circle class="g-breath b1" cx="12" cy="12" r="8.5" /><circle class="g-breath b2 g-fill" cx="12" cy="12" r="3.6" />'),
  check: PEEK_SVG('<circle cx="12" cy="12" r="8.5" /><path class="g-draw" pathLength="100" d="M8 12.3l2.7 2.7L16.2 9.5" />'),
  list: PEEK_SVG('<path d="M10 7h9M10 12h9M10 17h6" /><path class="g-draw" pathLength="100" d="M4 7l1.3 1.3L7.6 6" /><circle cx="5.6" cy="12" r="1.3" /><circle cx="5.6" cy="17" r="1.3" />'),
  sparkle: PEEK_SVG(
    '<path class="g-spark g-fill" d="M12 3.5l1.9 5.1 5.1 1.9-5.1 1.9L12 17.5l-1.9-5.1L5 10.5l5.1-1.9z" />' +
      '<path class="g-star s1 g-fill" d="M18.5 15.5l.6 1.4 1.4.6-1.4.6-.6 1.4-.6-1.4-1.4-.6 1.4-.6z" />',
  ),
  cross: PEEK_SVG('<circle cx="12" cy="12" r="8.5" /><path class="g-draw" pathLength="100" d="M9 9l6 6M15 9l-6 6" />'),
  shield: PEEK_SVG('<path d="M12 3l7 2.8v5.4c0 4.4-3 7.8-7 9.3-4-1.5-7-4.9-7-9.3V5.8z" /><path d="M10 10a2 2 0 1 1 2.6 1.9c-.4.2-.6.5-.6.9v.7" /><circle class="g-dot g-fill" cx="12" cy="16" r="1" />'),
  battery: PEEK_SVG('<rect x="2.5" y="7" width="17" height="10" rx="2.6" /><path d="M21.5 10.5v3" /><rect class="g-batfill g-fill" x="4.6" y="9.1" width="3.4" height="5.8" rx="1" />'),
  download: PEEK_SVG('<path d="M4 15v2.5A2.5 2.5 0 0 0 6.5 20h11a2.5 2.5 0 0 0 2.5-2.5V15" /><g class="g-arrow"><path d="M12 3.5v11M7.8 10.5 12 14.7l4.2-4.2" /></g>'),
  update: PEEK_SVG('<circle cx="12" cy="12" r="8.5" /><g class="g-up"><path d="M12 16.5v-9M8.2 11 12 7.2l3.8 3.8" /></g>'),
  server: PEEK_SVG('<rect x="4" y="4" width="16" height="7" rx="2" /><rect x="4" y="13" width="16" height="7" rx="2" /><path d="M7.5 7.5h4M7.5 16.5h4" /><circle class="g-dot g-fill" cx="16.5" cy="16.5" r="1.4" />'),
  chart: PEEK_SVG('<path d="M3.5 20.5h17" /><rect class="g-bar b1" x="5" y="12" width="3.2" height="7" rx="1" /><rect class="g-bar b2" x="10.4" y="7" width="3.2" height="12" rx="1" /><rect class="g-bar b3" x="15.8" y="10" width="3.2" height="9" rx="1" />'),
  scan: PEEK_SVG('<path d="M4 8.5V6a2 2 0 0 1 2-2h2.5M15.5 4H18a2 2 0 0 1 2 2v2.5M20 15.5V18a2 2 0 0 1-2 2h-2.5M8.5 20H6a2 2 0 0 1-2-2v-2.5" /><path class="g-scan" d="M6.5 12h11" />'),
  power: PEEK_SVG('<path d="M12 3.5v7.5" /><path class="g-draw" pathLength="100" d="M7.3 6.6a7.5 7.5 0 1 0 9.4 0" />'),
  usb: PEEK_SVG('<g class="g-plug"><path d="M9 3.5h6v5H9z" /><path d="M7.5 8.5h9v4.5a4.5 4.5 0 0 1-9 0z" /><path d="M12 17.5v3" /></g><path d="M10.5 5.5h.01M13.5 5.5h.01" />'),
  bluetooth: PEEK_SVG('<path d="M7 7.5l10 9-5 4.5V3l5 4.5-10 9" />'),
  // Charger: isi baterai (skala --lvl) mengalir sampai penuh berulang-ulang, petir berdenyut.
  charge: PEEK_SVG(
    '<rect x="2.5" y="7" width="17" height="10" rx="2.6" /><path d="M21.5 10.5v3" />' +
      '<rect class="g-level g-fill" x="4.6" y="9.1" width="12.8" height="5.8" rx="1.1" />' +
      '<path class="g-bolt" d="M12.6 4.8 8 12.6h3.6l-1.3 6.6 5.2-8.6h-3.7z" />',
  ),
  // Charger dicabut: isi baterai diam di persen sekarang, steker lepas.
  unplug: PEEK_SVG(
    '<rect x="2.5" y="7" width="17" height="10" rx="2.6" /><path d="M21.5 10.5v3" />' +
      '<rect class="g-level g-fill" x="4.6" y="9.1" width="12.8" height="5.8" rx="1.1" />',
  ),
};

// Sapaan: suasana & ikon mengikuti waktu (pagi terbit, siang matahari, sore terbenam, malam bulan).
function peekTimeOfDay() {
  const period = periodNow();
  if (period === 'pagi') return { tone: 'dawn', icon: 'sunrise' };
  if (period === 'siang') return { tone: 'day', icon: 'sun' };
  if (period === 'sore') return { tone: 'dusk', icon: 'sunset' };
  return { tone: 'night', icon: 'moon' };
}

// Kartu cuaca: ilustrasi cuaca bergerak yang sama dengan Beranda (weatherSvg di app.js).
function peekWeather() {
  const w = weatherNow;
  if (!w) return { tone: 'rain', icon: 'sparkle' };
  const day = w.isDay !== false;
  const tone = ['rain', 'storm', 'fog', 'cloud'].includes(w.kind) ? 'rain' : day ? 'day' : 'night';
  return { tone, html: weatherSvg(w.kind, { day, mini: true }) };
}

function peekDecor(peek) {
  const kind = peek.kind || '';
  const mood = peek.mood || '';
  const pick = (tone, icon) => ({ tone, html: PEEK_ICONS[icon], glyph: icon });
  switch (kind) {
    case 'greeting': {
      const t = peekTimeOfDay();
      return pick(t.tone, t.icon);
    }
    case 'prayer':
      return peek.glyph === 'sun' ? pick('day', 'sun') : pick(/maghrib/i.test(peek.title) ? 'dusk' : 'night', 'moon');
    case 'reminder':
      return pick('amber', 'bell');
    case 'timer':
      return pick('amber', 'stopwatch');
    case 'todo':
      return mood === 'alarm' ? pick('warn', 'list') : pick('amber', 'list');
    case 'meeting':
      return /panggilan/i.test(peek.app || '') ? pick('blue', 'call') : pick('blue', 'calendar');
    case 'water':
      return pick('water', 'drop');
    case 'focus':
    case 'wellness':
      return pick('calm', 'breath');
    case 'habit':
      return pick('calm', 'check');
    case 'claude':
      return mood === 'cry' ? pick('warn', 'cross') : pick('claude', 'sparkle');
    case 'permission':
      return pick('amber', 'shield');
    case 'notification':
      // Ikon aplikasi pengirim di dalam ubin; tanpa ikon = lonceng.
      return peek.icon ? { tone: 'blue', icon: peek.icon, glyph: 'app' } : pick('blue', 'bell');
    case 'bluetooth':
      return peek.device != null ? { tone: peek.connected === false ? 'blue' : 'water', device: true, glyph: 'device' } : pick('blue', 'bluetooth');
    case 'usb':
      return peek.device != null ? { tone: peek.connected === false ? 'blue' : 'water', device: true, glyph: 'device' } : pick('blue', 'usb');
    case 'drive':
      return pick('blue', 'usb');
    case 'charging': {
      const pct = Number.isFinite(peek.battery) ? Math.max(0, Math.min(100, peek.battery)) : 50;
      const time = Number.isFinite(peek.battery) ? `${peek.battery}%` : undefined;
      const vars = { '--lvl': String(Math.max(0.08, pct / 100)) };
      return peek.charging === false
        ? { tone: pct <= 20 ? 'warn' : 'blue', html: PEEK_ICONS.unplug, glyph: 'unplug', time, vars }
        : { tone: 'calm', html: PEEK_ICONS.charge, glyph: 'charge', time, vars };
    }
    case 'battery':
      return pick('warn', 'battery');
    case 'dev':
      return pick('warn', 'server');
    case 'download':
      return pick('blue', 'download');
    case 'update':
      return pick('blue', 'update');
    case 'stats':
    case 'weekly':
      return pick('blue', 'chart');
    case 'ocr':
      return pick('blue', 'scan');
    case 'power':
      return pick('warn', 'power');
    case 'weather': {
      const w = peekWeather();
      return w.html ? { tone: w.tone, html: w.html, glyph: 'weather' } : pick(w.tone, w.icon);
    }
    case 'system':
      return pick('blue', 'sparkle');
    default:
      // Tanya Zeno, suara, peliharaan, dan lainnya: Zeno sendiri yang bicara.
      return { tone: 'blue', eyes: true };
  }
}

window.peekDecor = peekDecor;
