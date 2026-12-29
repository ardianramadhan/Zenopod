'use strict';

// Section Kantong file (lihat renderer/DESIGN.md).
// Kartu atas: zona lepas + tiga file terbaru sebagai ubin. Detail: grid file (buka, tampilkan di folder,
// keluarkan, seret keluar). Saat file diseret dari luar ke island, zona melebar dan bernapas, mata
// melirik ke atas; setelah dilepas, ubin file baru terbang masuk ke tempatnya.
window.shelfSection = (() => {
  const $ = (id) => document.getElementById(id);
  const HERO_TILES = 3; // + satu ubin "Semua" supaya muat di samping zona lepas

  const ICONS = {
    open: '<svg viewBox="0 0 16 16"><path d="M9 2.5h4.5V7M13.5 2.5 7.5 8.5M12 9.5v3a1 1 0 0 1-1 1H3.5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h3" /></svg>',
    folder: '<svg viewBox="0 0 16 16"><path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z" /></svg>',
    remove: '<svg viewBox="0 0 16 16"><path d="M4.5 4.5l7 7M11.5 4.5l-7 7" /></svg>',
    stack: '<svg viewBox="0 0 16 16"><rect x="4.5" y="4.5" width="9" height="9" rx="1.8" /><path d="M2.5 10.5v-7a1 1 0 0 1 1-1h7" /></svg>',
    doc: '<svg viewBox="0 0 24 24"><path d="M6.5 2.8h7.6l4.4 4.4v14h-12z" /><path d="M13.8 2.8v4.6h4.7" /></svg>',
    dir: '<svg viewBox="0 0 24 24"><path d="M3 7a1.5 1.5 0 0 1 1.5-1.5h4.6l2.2 2.2h8.2A1.5 1.5 0 0 1 21 9.2v8.3a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5z" /></svg>',
  };

  const seen = new Set(); // id yang sudah pernah tampil (yang baru = dianimasikan masuk)
  let primed = false;
  let pending = 0; // jumlah file yang baru dilepas, menunggu kabar dari main
  let pendingTimer = null;
  let over = false;
  let overCount = 0;
  let depth = 0;
  let watchdog = null;

  const ext = (name) => {
    const m = /\.([a-z0-9]{1,5})$/i.exec(name || '');
    return m ? m[1].toUpperCase() : '';
  };
  const typeOf = (item) => (item.dir ? 'Folder' : ext(item.name) || 'File');
  const metaOf = (item) => (item.dir ? 'Folder' : `${typeOf(item)} · ${fileSize(item.size)}`);

  // Ikon shell dari Windows bila ada; cadangan: kertas dengan label jenis (PDF, ZIP, ...).
  function icon(item, className) {
    const box = document.createElement('span');
    box.className = className;
    if (item.icon) {
      const img = document.createElement('img');
      img.src = item.icon;
      img.alt = '';
      img.draggable = false;
      box.append(img);
    } else {
      box.classList.add('shf-glyph');
      box.innerHTML = item.dir ? ICONS.dir : ICONS.doc;
      const label = ext(item.name);
      if (!item.dir && label) {
        const tag = document.createElement('i');
        tag.textContent = label.slice(0, 4);
        box.append(tag);
      }
    }
    return box;
  }

  // Seret keluar ke folder / aplikasi: seret bawaan browser dibatalkan, main memulai seret OS.
  function dragOut(el, ids) {
    el.draggable = true;
    el.addEventListener('dragstart', (event) => {
      event.preventDefault();
      window.kapsul.shelfDrag(ids());
    });
  }

  // Keluar dengan animasi singkat dulu, baru minta main membuang dari daftar.
  function removeItem(el, id) {
    el.classList.add('is-leaving');
    setTimeout(() => window.kapsul.shelfRemove([id]), 160);
  }

  function actButton(kind, title, name, onClick) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'shf-act';
    b.title = title;
    b.setAttribute('aria-label', `${title}: ${name}`);
    b.innerHTML = ICONS[kind];
    b.addEventListener('click', (event) => {
      event.stopPropagation();
      onClick();
    });
    return b;
  }

  function heroTile(item, index, fresh) {
    const tile = document.createElement('button');
    tile.type = 'button';
    tile.className = 'shf-tile';
    tile.title = `${item.name}\nKlik untuk membuka, seret ke folder atau aplikasi`;
    tile.setAttribute('aria-label', `Buka ${item.name}`);
    tile.addEventListener('click', () => window.kapsul.shelfOpen(item.id));
    dragOut(tile, () => [item.id]);
    const name = document.createElement('span');
    name.className = 'shf-tile-name';
    name.textContent = item.name;
    tile.append(icon(item, 'shf-tile-icon'), name);
    if (fresh.has(item.id)) {
      tile.classList.add('is-new');
      tile.style.setProperty('--i', String(index));
    }
    return tile;
  }

  function allTile(count) {
    const tile = document.createElement('button');
    tile.type = 'button';
    tile.className = 'shf-tile shf-all';
    tile.title = 'Klik untuk melihat semua, seret untuk memindahkan semua file sekaligus';
    tile.setAttribute('aria-label', `Lihat semua ${count} file di kantong`);
    tile.addEventListener('click', () => setDetail(true));
    dragOut(tile, () => shelfItems.map((item) => item.id));
    const glyph = document.createElement('span');
    glyph.className = 'shf-tile-icon shf-glyph shf-all-icon';
    glyph.innerHTML = ICONS.stack;
    const n = document.createElement('b');
    n.textContent = String(count);
    glyph.append(n);
    const name = document.createElement('span');
    name.className = 'shf-tile-name';
    name.textContent = 'Semua';
    tile.append(glyph, name);
    return tile;
  }

  function card(item, index, fresh) {
    const li = document.createElement('li');
    li.className = 'shf-card';
    li.dataset.id = item.id;
    li.tabIndex = 0;
    li.title = `${item.name}\nSeret ke folder atau aplikasi`;
    li.setAttribute('aria-label', `${item.name}, ${metaOf(item)}. Enter untuk membuka, Delete untuk mengeluarkan.`);
    dragOut(li, () => [item.id]);
    li.addEventListener('dblclick', () => window.kapsul.shelfOpen(item.id));
    li.addEventListener('keydown', (event) => {
      if (event.target !== li) return;
      if (event.key === 'Enter') window.kapsul.shelfOpen(item.id);
      else if (event.key === 'Delete') removeItem(li, item.id);
    });
    const info = document.createElement('span');
    info.className = 'shf-info';
    const name = document.createElement('b');
    name.textContent = item.name;
    const meta = document.createElement('small');
    meta.textContent = metaOf(item);
    info.append(name, meta);
    const acts = document.createElement('span');
    acts.className = 'shf-acts';
    acts.append(
      actButton('open', 'Buka', item.name, () => window.kapsul.shelfOpen(item.id)),
      actButton('folder', 'Tampilkan di folder', item.name, () => window.kapsul.shelfReveal(item.id)),
      actButton('remove', 'Keluarkan dari kantong', item.name, () => removeItem(li, item.id)),
    );
    li.append(icon(item, 'shf-icon'), info, acts);
    if (fresh.has(item.id)) {
      li.classList.add('is-new');
      li.style.setProperty('--i', String(index));
    }
    return li;
  }

  function renderZone() {
    const count = shelfItems.length;
    const total = shelfItems.reduce((n, item) => n + (item.size ?? 0), 0);
    let title;
    let sub;
    if (over) {
      title = 'Lepas untuk menitip';
      sub = overCount > 0 ? `${overCount} file siap masuk kantong` : 'File siap masuk kantong';
    } else if (pending) {
      title = `Menitip ${pending} file`;
      sub = 'Sebentar, sedang dicatat';
    } else if (count) {
      // Zona sempit (ada ubin di sampingnya): teks pendek supaya tidak terpotong.
      title = total ? `${count} file · ${fileSize(total)}` : `${count} file`;
      sub = 'Lepas file lain di sini';
    } else {
      title = 'Kantong kosong';
      sub = 'Seret file dari Explorer ke sini untuk dititip sementara';
    }
    $('sh-count').textContent = title;
    $('sh-sub').textContent = sub;
  }

  function render({ initial = false } = {}) {
    const count = shelfItems.length;
    // Yang baru masuk sejak tampilan terakhir (bukan saat daftar pertama kali dimuat).
    const fresh = new Set(primed ? shelfItems.filter((item) => !seen.has(item.id)).map((item) => item.id) : []);
    for (const item of shelfItems) seen.add(item.id);
    if (!initial) primed = true;
    if (fresh.size || (pending && !initial)) {
      pending = 0;
      clearTimeout(pendingTimer);
    }

    const hero = $('shf-hero');
    hero.classList.toggle('is-empty', count === 0);
    hero.classList.toggle('is-pending', pending > 0);
    renderZone();

    const newest = shelfItems.slice(-HERO_TILES).reverse();
    const tiles = newest.map((item, i) => heroTile(item, i, fresh));
    if (count >= 2) tiles.push(allTile(count));
    $('sh-strip').replaceChildren(...tiles);

    const total = shelfItems.reduce((n, item) => n + (item.size ?? 0), 0);
    $('shelf-title').textContent = count ? `${count} file${total ? ` · ${fileSize(total)}` : ''}` : 'Kantong';
    $('shelf-clear').hidden = count === 0;
    $('shelf-drag-all').hidden = count < 2;
    $('shelf-hint').hidden = count > 0;
    // Terbaru di depan, sama dengan urutan ubin di kartu atas.
    const ordered = [...shelfItems].reverse();
    $('shelf-list').replaceChildren(...ordered.map((item, i) => card(item, i, fresh)));
  }

  // ---------- File diseret dari luar ke island ----------

  const hasFiles = (event) => [...(event.dataTransfer?.types ?? [])].includes('Files');
  const fileCount = (event) => [...(event.dataTransfer?.items ?? [])].filter((i) => i.kind === 'file').length;

  function setOver(on, count = 0) {
    if (over === on) return;
    over = on;
    overCount = count;
    $('shf-hero').classList.toggle('is-over', on);
    document.querySelector('[data-pane="shelf"]')?.classList.toggle('is-over', on);
    shell.classList.toggle('shelf-drop', on);
    // Mata: terbuka lebar dan melirik ke atas, ke arah file yang datang.
    if (on) {
      react('surprised', 60_000);
      bigBuddy.look(0, -1);
    } else {
      clearTimeout(reactionTimer);
      reaction = null;
      bigBuddy.look(0, 0);
      renderBuddy();
    }
    renderZone();
  }

  function stopOver() {
    depth = 0;
    clearTimeout(watchdog);
    setOver(false);
  }

  // dragleave kadang tidak datang (mis. seret dibatalkan dengan Esc di luar island): dragover berhenti = selesai.
  function keepAlive() {
    clearTimeout(watchdog);
    watchdog = setTimeout(stopOver, 700);
  }

  document.addEventListener('dragenter', (event) => {
    if (!hasFiles(event) || !inSection('shelf')) return;
    depth++;
    keepAlive();
    if (depth === 1) setOver(true, fileCount(event));
  });
  document.addEventListener('dragover', (event) => {
    if (over && hasFiles(event)) keepAlive();
  });
  document.addEventListener('dragleave', (event) => {
    if (!hasFiles(event) || !depth) return;
    depth = Math.max(0, depth - 1);
    if (!depth) stopOver();
  });
  // app.js sudah meneruskan file ke kantong (window.kapsul.shelfAdd); di sini cukup animasi "ditelan".
  document.addEventListener('drop', (event) => {
    if (!hasFiles(event)) return;
    const wasOver = over;
    stopOver();
    const count = event.dataTransfer.files.length;
    if (!wasOver || !open || !inSection('shelf') || !count) return;
    pending = count;
    react('eat', 900);
    const hero = $('shf-hero');
    hero.classList.remove('is-gulp');
    void hero.offsetWidth;
    hero.classList.add('is-gulp');
    hero.classList.add('is-pending');
    renderZone();
    // File tidak ada / sudah ada di kantong: main tidak mengirim apa pun yang baru.
    clearTimeout(pendingTimer);
    pendingTimer = setTimeout(() => {
      pending = 0;
      hero.classList.remove('is-pending');
      renderZone();
    }, 4000);
  });
  $('shf-hero').addEventListener('animationend', (event) => {
    if (event.animationName === 'shf-gulp') $('shf-hero').classList.remove('is-gulp');
  });

  render({ initial: true });
  return { render };
})();
