'use strict';

// Section Notifikasi & klip (lihat renderer/DESIGN.md).
// Kartu atas: notifikasi terbaru (ikon, aplikasi, judul, isi dua baris, waktu) + jumlah notifikasi & klip.
// Detail: segmen "Notifikasi | Klip"; notifikasi dikelompokkan per aplikasi, klip bisa disalin lagi / dihapus.
window.inboxSection = (() => {
  const $ = (id) => document.getElementById(id);
  const X_ICON = '<svg viewBox="0 0 12 12"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" /></svg>';
  const CLIP_ICON = '<svg viewBox="0 0 16 16"><rect x="3.5" y="3" width="9" height="11" rx="1.6" /><path d="M6 3V2h4v1M6 7h4M6 9.5h4" /></svg>';
  const COPY_ICON = '<svg viewBox="0 0 16 16"><rect x="5.5" y="5.5" width="8" height="8" rx="1.5" /><path d="M10.5 5.5V3.5a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2" /></svg>';

  const el = (tag, className, text) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    return node;
  };
  const noNotifs = () => document.body.dataset.platform === 'darwin'; // macOS tidak bisa membaca notifikasi
  const denied = () => notifs.access !== 'Allowed' && notifs.access !== 'Unknown';
  const oneLine = (text) => String(text ?? '').replace(/\s+/g, ' ').trim();

  function iconButton(className, svg, label, onClick) {
    const b = el('button', className);
    b.type = 'button';
    b.title = label;
    b.setAttribute('aria-label', label);
    b.innerHTML = svg;
    b.addEventListener('click', (event) => {
      event.stopPropagation();
      onClick();
    });
    return b;
  }

  function emptyBox(title, text) {
    const box = el('div', 'ibx-empty');
    box.append(el('b', '', title), el('span', '', text));
    return box;
  }

  function copyClip(item) {
    copiedId = item.id;
    window.kapsul.clip('copy', item.id);
    react('wink', 1200);
    sfx('tick');
    renderClips();
    setTimeout(() => {
      if (copiedId !== item.id) return;
      copiedId = null;
      renderClips();
    }, 1500);
  }

  // ---------- Kartu atas ----------

  function heroCard({ icon, app, time, title, body, label, onClick, onDismiss, dismissLabel, tone = '' }) {
    const box = $('inbox-latest');
    const main = el('button', `ibx-latest-main ${tone}`);
    main.type = 'button';
    if (label) main.setAttribute('aria-label', label);
    if (onClick) main.addEventListener('click', onClick);
    else main.disabled = true;
    const text = el('span', 'ibx-latest-text');
    const head = el('span', 'ibx-latest-head');
    head.append(el('span', 'ibx-app', app));
    if (time) head.append(el('span', 'ibx-time', time));
    text.append(head);
    if (title) text.append(el('b', 'ibx-latest-title', title));
    if (body) text.append(el('span', 'ibx-latest-body', body));
    main.append(icon, text);
    box.replaceChildren(main);
    if (onDismiss) box.append(iconButton('ibx-x ibx-latest-x', X_ICON, dismissLabel, onDismiss));
  }

  function glyph(svg, className = 'ibx-icon') {
    const span = el('span', `${className} ibx-glyph`);
    span.innerHTML = svg;
    return span;
  }

  function renderHero() {
    const count = notifs.items.length;
    const latest = notifs.items[0];
    const clip = clipItems[0];
    $('ibx-n-notifs').textContent = String(count);
    $('ibx-n-clips').textContent = String(clipItems.length);
    $('ibx-go-notifs').hidden = noNotifs();
    $('ibx-go-notifs').classList.toggle('has', count > 0);
    $('ibx-go-clips').classList.toggle('has', clipItems.length > 0);
    $('ibx-tab-notifs').textContent = count ? String(count) : '';
    $('ibx-tab-clips').textContent = clipItems.length ? String(clipItems.length) : '';

    if (latest && !noNotifs()) {
      heroCard({
        icon: iconEl(latest, 'ibx-icon'),
        app: latest.appName || 'Aplikasi',
        time: ago(latest.time),
        title: latest.title || '',
        body: oneLine(latest.body),
        label: `Buka ${latest.appName || 'aplikasi'}: ${latest.title || ''}`,
        onClick: () => window.kapsul.openNotification(latest.id),
        onDismiss: () => window.kapsul.dismissNotification(latest.id),
        dismissLabel: 'Tutup notifikasi ini',
      });
    } else if (!noNotifs() && denied()) {
      heroCard({
        icon: glyph('<svg viewBox="0 0 16 16"><path d="M4 11V7.5a4 4 0 0 1 8 0V11l1 1.5H3z" /><path d="M6.5 14h3M2.5 2.5l11 11" /></svg>'),
        app: 'Notifikasi',
        title: 'Izin notifikasi belum diberikan',
        body: 'Buka Pengaturan Windows › Privasi & keamanan › Notifikasi, lalu izinkan Zenopod.',
        tone: 'warn',
      });
    } else if (clip) {
      const copied = clip.id === copiedId;
      const icon = clip.type === 'image' && clip.thumb ? el('span', 'ibx-icon ibx-thumb') : glyph(CLIP_ICON);
      if (clip.type === 'image' && clip.thumb) {
        const img = el('img');
        img.src = clip.thumb;
        img.alt = '';
        icon.append(img);
      }
      heroCard({
        icon,
        app: copied ? 'Disalin' : 'Klip terakhir',
        time: ago(clip.at),
        title: clip.type === 'image' ? clip.text || 'Gambar' : oneLine(clip.text),
        body: noNotifs() ? 'Klik untuk menyalin lagi' : 'Tidak ada notifikasi baru. Klik untuk menyalin klip ini lagi.',
        label: 'Salin lagi klip terakhir',
        onClick: () => copyClip(clip),
      });
    } else {
      heroCard({
        icon: glyph('<svg viewBox="0 0 16 16"><path d="M3.5 8.5 6.5 11.5 12.5 4.5" /></svg>'),
        app: 'Kotak masuk',
        title: noNotifs() ? 'Belum ada klip' : 'Tidak ada notifikasi baru',
        body: noNotifs() ? 'Teks atau gambar yang kamu salin muncul di sini.' : 'Notifikasi aplikasi dan teks yang kamu salin muncul di sini.',
      });
    }
  }

  // ---------- Detail: notifikasi per aplikasi ----------

  function notifCard(item) {
    const card = el('div', 'ibx-card');
    const main = el('button', 'ibx-card-main');
    main.type = 'button';
    main.title = 'Buka aplikasi';
    main.setAttribute('aria-label', `Buka ${item.appName || 'aplikasi'}: ${item.title || ''}`);
    main.addEventListener('click', () => window.kapsul.openNotification(item.id));
    const top = el('span', 'ibx-card-top');
    top.append(el('b', '', item.title || item.appName || 'Notifikasi'), el('span', 'ibx-time', ago(item.time)));
    main.append(top);
    if (item.body) main.append(el('span', 'ibx-card-body', item.body));
    card.append(main, iconButton('ibx-x', X_ICON, 'Tutup notifikasi', () => window.kapsul.dismissNotification(item.id)));
    return card;
  }

  function renderNotifs() {
    const list = $('notifs');
    if (denied()) {
      list.replaceChildren(emptyBox('Izin notifikasi belum diberikan', 'Zenopod belum diizinkan membaca notifikasi. Buka Pengaturan Windows › Privasi & keamanan › Notifikasi, lalu izinkan.'));
      return;
    }
    if (!notifs.items.length) {
      list.replaceChildren(emptyBox('Belum ada notifikasi', 'Notifikasi dari aplikasi Windows muncul di sini begitu masuk.'));
      return;
    }
    // Urutan grup mengikuti notifikasi terbaru tiap aplikasi (daftar dari main sudah terbaru dulu).
    const groups = new Map();
    for (const item of notifs.items) {
      const key = item.app || item.appName || '?';
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key).push(item);
    }
    const out = [];
    for (const items of groups.values()) {
      const first = items[0];
      const group = el('section', 'ibx-group');
      group.setAttribute('aria-label', `${first.appName || 'Aplikasi'}, ${items.length} notifikasi`);
      const head = el('div', 'ibx-ghead');
      head.append(iconEl(first, 'ibx-gicon'), el('b', '', first.appName || 'Aplikasi'));
      if (items.length > 1) head.append(el('span', 'ibx-gcount', String(items.length)));
      if (items.length > 1) {
        const all = el('button', 'ibx-link small', 'Tutup semua');
        all.type = 'button';
        all.setAttribute('aria-label', `Tutup semua notifikasi ${first.appName || 'aplikasi ini'}`);
        all.addEventListener('click', () => items.forEach((item) => window.kapsul.dismissNotification(item.id)));
        head.append(all);
      }
      group.append(head, ...items.map(notifCard));
      out.push(group);
    }
    list.replaceChildren(...out);
  }

  // ---------- Detail: klip ----------

  function clipRow(item) {
    const copied = item.id === copiedId;
    const row = el('div', `ibx-clip${copied ? ' copied' : ''}${item.type === 'image' ? ' image' : ''}`);
    const main = el('button', 'ibx-clip-main');
    main.type = 'button';
    main.title = 'Klik untuk menyalin lagi';
    main.setAttribute('aria-label', `Salin lagi: ${item.type === 'image' ? item.text || 'gambar' : oneLine(item.text).slice(0, 80)}`);
    main.addEventListener('click', () => copyClip(item));
    if (item.type === 'image' && item.thumb) {
      const img = el('img', 'ibx-clip-thumb');
      img.src = item.thumb;
      img.alt = '';
      main.append(img);
    }
    const text = el('span', 'ibx-clip-text');
    text.append(el('span', 'ibx-clip-body', item.type === 'image' ? item.text || 'Gambar' : item.text));
    const meta = el('span', 'ibx-clip-meta');
    meta.append(el('span', '', copied ? 'Disalin' : `${item.type === 'image' ? 'Gambar' : 'Teks'} · ${ago(item.at)}`));
    const hint = el('span', 'ibx-clip-hint');
    hint.innerHTML = COPY_ICON;
    hint.append(' Salin');
    meta.append(hint);
    text.append(meta);
    main.append(text);
    row.append(main, iconButton('ibx-x', X_ICON, 'Hapus dari riwayat', () => window.kapsul.clip('remove', item.id)));
    return row;
  }

  function renderClipList() {
    const list = $('clips');
    if (!clipItems.length) {
      list.replaceChildren(emptyBox('Belum ada klip', 'Salin teks atau gambar, nanti muncul di sini. Riwayat hanya disimpan selama Zenopod menyala.'));
      return;
    }
    list.replaceChildren(...clipItems.map(clipRow));
  }

  $('ibx-go-notifs').addEventListener('click', () => {
    setInboxMode('notifs');
    setDetail(true);
  });
  $('ibx-go-clips').addEventListener('click', () => {
    setInboxMode('clips');
    setDetail(true);
  });

  renderHero();
  renderNotifs();
  renderClipList();
  return { renderHero, renderNotifs, renderClips: renderClipList };
})();
