'use strict';

// Section focus: kartu atas = Pomodoro + Minum; detail = laporan fokus, minum, kebiasaan, waktu layar.
// Semua isi dari state app.js (focusState, focusSettings, statsToday/statsWeek, waterSettings, habitItems,
// screenState); tombol memakai window.kapsul.focus / timer / drink / waterSettings / habit.
// app.js memanggil renderHero/tick/renderStats/renderWater/renderHabits lewat window.focusSection.
(() => {
  const ICON = {
    play: '<svg viewBox="0 0 16 16" aria-hidden="true"><path class="fill" d="M5.2 3.3v9.4L12.6 8z" /></svg>',
    pause: '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M5.5 3.8v8.4M10.5 3.8v8.4" /></svg>',
    stop: '<svg viewBox="0 0 16 16" aria-hidden="true"><rect class="fill" x="4.3" y="4.3" width="7.4" height="7.4" rx="1.6" /></svg>',
    skip: '<svg viewBox="0 0 16 16" aria-hidden="true"><path class="fill" d="M3.8 3.8v8.4L9.6 8z" /><path d="M12.2 3.8v8.4" /></svg>',
    reset: '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.2 8a4.8 4.8 0 1 0 1.4-3.4" /><path d="M4.2 2.2v2.6h2.6" /></svg>',
    check: '<svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 6.2l2.3 2.3 4.7-5" /></svg>',
  };

  const el = (tag, className, text) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    return node;
  };

  // Tombol bulat kecil (ikon saja): selalu dengan aria-label & title.
  function iconButton(icon, label, onClick, extra = '') {
    const b = el('button', `fx-btn${extra ? ` ${extra}` : ''}`);
    b.type = 'button';
    b.innerHTML = ICON[icon];
    b.title = label;
    b.setAttribute('aria-label', label);
    b.addEventListener('click', onClick);
    return b;
  }

  function textButton(text, label, onClick, extra = '') {
    const b = el('button', `fx-chip${extra ? ` ${extra}` : ''}`, text);
    b.type = 'button';
    b.title = label;
    b.addEventListener('click', onClick);
    return b;
  }

  const cyclesCount = () => Math.max(1, focusSettings.cycles || 4);
  const dailyGoal = () => Math.max(1, focusSettings.focusMinutes * cyclesCount());

  // ---------- Kartu atas: Pomodoro ----------

  // Status kartu dihitung sekali per render (dipakai judul, tombol, & cincin).
  function heroState() {
    const { phase, running } = focusState;
    const timer = activeTimer();
    const total = focusTotal();
    const remaining = Math.max(0, focusRemaining());
    // Fase sudah ada tapi belum dimulai (mis. istirahat menunggu) beda dengan dijeda di tengah.
    const waiting = Boolean(phase) && !running && remaining >= total - 1000;
    return { phase, running, timer, waiting, rest: phase === 'break' || phase === 'long' };
  }

  let heroKey = null;

  function renderHero() {
    const s = heroState();
    const { phase, running, timer, waiting, rest } = s;
    const card = $('focus-island');
    card.classList.toggle('idle', !phase && !timer);
    card.classList.toggle('running', Boolean((phase && running) || timer));
    card.classList.toggle('rest', rest);
    card.classList.toggle('paused', Boolean(phase) && !running);

    const cycles = cyclesCount();
    $('focus-sum-title').textContent = timer
      ? timer.label
      : !phase
        ? 'Siap fokus'
        : waiting
          ? phase === 'focus'
            ? 'Siap fokus lagi'
            : `${PHASE[phase]} menunggu`
          : `${PHASE[phase]}${running ? '' : ' dijeda'}`;
    tick();

    // Tombol dibangun ulang hanya saat statusnya berubah (bukan tiap frame).
    const key = `${phase}|${running}|${waiting}|${pickedMinutes()}|${timer?.id ?? ''}|${focusState.cycle}|${cycles}`;
    if (key === heroKey) return;
    heroKey = key;

    const act = (action, minutes) => () => window.kapsul.focus(action, minutes);
    const main = $('fx-main');
    let mainIcon = 'play';
    let mainLabel = `Mulai fokus ${pickedMinutes()} menit`;
    let mainClick = act('focus', pickedMinutes());
    if (timer) {
      mainIcon = 'stop';
      mainLabel = 'Batalkan timer';
      mainClick = () => window.kapsul.timer('cancel', { id: timer.id });
    } else if (phase && running) {
      mainIcon = 'pause';
      mainLabel = 'Jeda';
      mainClick = act('pause');
    } else if (phase) {
      mainLabel = waiting ? `Mulai ${PHASE[phase].toLowerCase()}` : 'Lanjutkan';
      mainClick = act('start');
    }
    main.innerHTML = ICON[mainIcon];
    main.title = mainLabel;
    main.setAttribute('aria-label', mainLabel);
    main.onclick = () => {
      sfx('tick');
      mainClick();
    };

    const row = $('focus-card-actions');
    row.replaceChildren();
    if (timer) {
      row.append(
        textButton('Ulang', 'Ulang timer dari awal', () => {
          window.kapsul.timer('cancel', { id: timer.id });
          window.kapsul.timer('start', { ms: timer.total, label: timer.label });
        }),
        textButton(`Fokus ${pickedMinutes()} mnt`, `Mulai fokus ${pickedMinutes()} menit`, act('focus', pickedMinutes())),
      );
      return;
    }
    if (!phase) {
      // Pilih lama fokus dulu (angka besar ikut berubah), mulai lewat tombol di tengah cincin.
      const seg = el('div', 'fx-presets');
      seg.setAttribute('role', 'group');
      seg.setAttribute('aria-label', 'Lama fokus');
      for (const m of FOCUS_PRESETS) {
        const b = textButton(String(m), `Fokus ${m} menit`, () => {
          focusPick = m;
          try {
            localStorage.setItem('kapsul.focusPick', String(m));
          } catch {
            // tanpa penyimpanan
          }
          renderHero();
        });
        b.setAttribute('aria-pressed', String(m === pickedMinutes()));
        seg.append(b);
      }
      row.append(seg, el('span', 'fx-unit', 'mnt'));
      return;
    }
    if (running || !waiting) row.append(textButton('+5', 'Tambah 5 menit', act('extend', 5), 'round'));
    row.append(iconButton('skip', 'Lewati ke fase berikutnya', act('skip')), iconButton('stop', 'Berhenti', act('stop')));
    // Posisi di siklus: satu garis per sesi (selesai = terisi, berjalan = sedang terisi).
    const dots = el('div', 'fx-cycle-mini');
    dots.id = 'fx-cycle-mini';
    dots.setAttribute('role', 'img');
    dots.setAttribute('aria-label', `Sesi ${Math.min(cycles, focusState.cycle)} dari ${cycles}`);
    dots.title = dots.getAttribute('aria-label');
    for (let i = 0; i < cycles; i++) dots.append(el('i'));
    row.append(dots);
  }

  // Tiap frame selama sesi berjalan (dan tiap detik saat diam): angka, cincin, subjudul.
  function tick() {
    const t = statsToday ?? {};
    const { phase, running } = focusState;
    const timer = activeTimer();
    const timerLeft = timer ? Math.max(0, timer.endsAt - Date.now()) : 0;
    const total = phase ? focusTotal() : timer ? timer.total || timerLeft || 1 : pickedMinutes() * 60_000;
    const remaining = phase ? Math.max(0, focusRemaining()) : timer ? timerLeft : total;
    const done = phase || timer ? Math.max(0, Math.min(1, 1 - remaining / total)) : 0;

    const bar = $('fx-ring-bar');
    bar.style.strokeDashoffset = (100 - done * 100).toFixed(2);
    // Ujung garis bulat tetap menggambar titik di 0%: sembunyikan sampai ada progres.
    bar.style.opacity = done > 0.002 ? '1' : '0';
    $('focus-island').classList.toggle('final', phase === 'focus' && running && remaining < 60_000);

    const time = phase || timer ? clock(remaining) : `${pickedMinutes()}:00`;
    const timeEl = $('focus-sum-time');
    if (timeEl.textContent !== time) timeEl.textContent = time;

    const cycles = cyclesCount();
    const sub = timer
      ? `selesai ${endTime.format(timer.endsAt)}`
      : !phase
        ? `${t.focus ?? 0} sesi hari ini`
        : running
          ? `${phase === 'focus' ? `sesi ${Math.min(cycles, focusState.cycle)}/${cycles} · ` : ''}selesai ${endTime.format(Date.now() + remaining)}`
          : phase === 'focus'
            ? `sesi ${Math.min(cycles, focusState.cycle)}/${cycles}`
            : '';
    const subEl = $('focus-sum-sub');
    if (subEl.textContent !== sub) subEl.textContent = sub;

    const mini = $('fx-cycle-mini');
    if (mini) {
      const finished = phase === 'focus' ? focusState.cycle - 1 : focusState.cycle;
      [...mini.children].forEach((seg, i) => {
        const fill = i < finished ? 1 : phase === 'focus' && i === finished ? done : 0;
        seg.style.setProperty('--fill', `${(fill * 100).toFixed(1)}%`);
      });
    }
  }

  // ---------- Grafik 7 hari (HTML, teks tetap tajam di lebar berapa pun) ----------

  // days: lama → baru (hari terakhir = hari ini). goal: garis target tipis (opsional).
  function weekBars(box, days, { value, text, tip, goal = 0, floor = 1 }) {
    const values = days.map(value);
    const max = Math.max(floor, goal, ...values);
    const best = values.indexOf(Math.max(...values));
    box.replaceChildren();
    box.setAttribute('role', 'img');
    box.setAttribute('aria-label', days.map((d, i) => `${dayName(d.key)}: ${tip(d, values[i])}`).join(', '));
    days.forEach((d, i) => {
      const today = i === days.length - 1;
      const v = values[i];
      const col = el('div', `fx-bar${today ? ' today' : ''}${v ? '' : ' zero'}`);
      col.title = `${today ? 'Hari ini' : dayName(d.key)}: ${tip(d, v)}`;
      // Angka hanya untuk hari ini & hari terbaik supaya grafik tetap tenang.
      col.append(el('small', '', v && (today || i === best) ? text(v) : ''));
      const track = el('div', 'fx-bar-track');
      const fill = el('span');
      fill.style.height = `${v ? Math.max(4, (100 * v) / max) : 0}%`;
      track.append(fill);
      col.append(track, el('span', 'fx-bar-day', today || !d.key ? 'Hari ini' : WEEKDAY.format(new Date(`${d.key}T12:00`))));
      box.append(col);
    });
    if (goal) {
      const line = el('i', 'fx-bar-goal');
      line.style.setProperty('--at', String(goal / max));
      box.append(line);
    }
  }

  // ---------- Detail: Fokus ----------

  function renderStats() {
    const t = statsToday ?? {};
    const { phase, cycle } = focusState;
    const cycles = cyclesCount();
    const goal = dailyGoal();
    const minutes = Math.round((t.focusMs ?? 0) / 60_000);
    $('fx-k-min').textContent = String(minutes);
    $('fx-k-goal').textContent = `/ ${goal} mnt`;
    $('fx-k-meter').style.width = `${Math.min(100, (100 * minutes) / goal).toFixed(1)}%`;
    $('fx-k-sessions').textContent = String(t.focus ?? 0);

    const days = statsWeek.length ? statsWeek : [{ key: '', focus: t.focus ?? 0, focusMs: t.focusMs ?? 0 }];
    const perDay = days.map((d) => Math.round((d.focusMs ?? 0) / 60_000));
    const total = perDay.reduce((a, b) => a + b, 0);
    const avg = total / days.length;
    $('fx-k-week').textContent = String(total);
    $('fx-focus-avg').textContent = total ? `rata-rata ${Math.round(avg)} mnt/hari` : '';
    weekBars($('fx-focus-bars'), days, {
      value: (d) => Math.round((d.focusMs ?? 0) / 60_000),
      text: (n) => String(n),
      tip: (d, n) => `${n} menit, ${d.focus ?? 0} sesi`,
      goal,
      floor: 30,
    });
    const today = perDay[perDay.length - 1] ?? 0;
    const best = perDay.indexOf(Math.max(...perDay));
    $('fx-focus-note').textContent = !total
      ? 'Belum ada sesi fokus minggu ini. Pilih lama fokus di kartu atas lalu tekan mulai.'
      : today >= goal
        ? 'Target fokus hari ini tercapai.'
        : `Kurang ${goal - today} menit ke target hari ini. Terbaik minggu ini: ${best === perDay.length - 1 ? 'hari ini' : dayName(days[best].key)}.`;

    // Siklus: satu kotak per sesi + keterangan langkah berikutnya.
    const box = $('fx-cycle');
    box.replaceChildren();
    for (let i = 1; i <= cycles; i++) {
      const cell = el('i');
      if (i < cycle || (i === cycle && phase && phase !== 'focus')) cell.className = 'done';
      else if (i === cycle && phase === 'focus') cell.className = 'now';
      box.append(cell);
    }
    $('fx-cycle-text').textContent = !phase ? `${cycles} sesi = 1 siklus` : phase === 'focus' ? `Sesi ${cycle} dari ${cycles}` : PHASE[phase];
    const left = cycles - cycle;
    $('fx-cycle-note').textContent = !phase
      ? `Fokus ${focusSettings.focusMinutes} mnt, istirahat ${focusSettings.breakMinutes ?? 5} mnt, istirahat panjang ${focusSettings.longBreakMinutes ?? 15} mnt.`
      : phase === 'focus'
        ? left > 0
          ? `${left} sesi lagi sebelum istirahat panjang.`
          : 'Sesi terakhir di siklus ini, berikutnya istirahat panjang.'
        : 'Regangkan badan dan minum air dulu.';
  }

  // ---------- Kartu atas & detail: Minum ----------

  function renderWater() {
    const t = statsToday ?? {};
    const drank = t.waterMl ?? 0;
    const target = Math.max(1, waterSettings.target);
    const ratio = drank / target;
    const pct = Math.round(ratio * 100);
    $('wt-now').textContent = waterLiters(drank);
    $('wt-goal').textContent = `/ ${waterLiters(target)} L`;
    $('wt-sub').textContent = ratio >= 1 ? 'tercapai' : `${pct}%`;
    const left = Math.max(0, Math.ceil((target - drank) / waterSettings.ml));
    $('fx-water').title = ratio >= 1 ? `Target minum hari ini tercapai (${pct}%)` : `${pct}% dari target, ${left} kali minum lagi`;
    $('fx-water').classList.toggle('full', ratio >= 1);
    // Permukaan air di dalam tumbler (tinggi dalam 46 unit, dasar di y = 60).
    const level = 60 - Math.min(1, ratio) * 46;
    const fill = $('fx-water-fill');
    fill.style.transform = `translateY(${level.toFixed(2)}px)`;
    fill.style.opacity = drank > 0 ? '1' : '0';
    $('wt-drink-text').textContent = `${waterSettings.ml} ml`;
    $('wt-drink').title = `Catat minum ${waterSettings.ml} ml`;
    $('wt-drink').setAttribute('aria-label', `Catat minum ${waterSettings.ml} ml`);
    const bell = $('wt-remind');
    const on = waterSettings.remind !== false;
    bell.setAttribute('aria-checked', String(on));
    bell.title = on ? `Pengingat minum nyala, tiap ${waterSettings.minutes ?? 60} menit` : 'Pengingat minum mati';
    bell.setAttribute('aria-label', bell.title);

    // Detail Minum.
    $('fx-w-now').textContent = waterLiters(drank);
    $('fx-w-goal').textContent = `/ ${waterLiters(target)} L`;
    $('fx-w-meter').style.width = `${Math.min(100, ratio * 100).toFixed(1)}%`;
    $('fx-w-count').textContent = String(t.water ?? 0);
    const days = statsWeek.length ? statsWeek : [{ key: '', waterMl: drank }];
    const avg = days.reduce((n, d) => n + (d.waterMl ?? 0), 0) / days.length;
    $('fx-w-avg').textContent = waterLiters(avg);
    const hit = days.filter((d) => (d.waterMl ?? 0) >= target).length;
    $('fx-w-hit').textContent = `target tercapai ${hit} dari ${days.length} hari`;
    weekBars($('fx-water-bars'), days, {
      value: (d) => d.waterMl ?? 0,
      text: (n) => waterLiters(n),
      tip: (d) => `${waterLiters(d.waterMl ?? 0)} L`,
      goal: target,
    });
    const pick = (id, value) => {
      const select = $(id);
      if (![...select.options].some((o) => Number(o.value) === Number(value))) select.add(new Option(String(value), String(value)));
      select.value = String(value);
    };
    pick('wt-ml', waterSettings.ml);
    pick('wt-target', waterSettings.target);
    pick('wt-every', waterSettings.remind === false ? 0 : waterSettings.minutes ?? 60);
  }

  // ---------- Detail: Kebiasaan ----------

  function renderHabits() {
    const list = $('habit-chips');
    list.replaceChildren();
    const today = habitItems.filter((h) => h.scheduled);
    const done = today.filter((h) => h.done).length;
    $('habits-kicker').textContent = !habitItems.length ? 'Kebiasaan' : today.length ? `Kebiasaan hari ini, ${done} dari ${today.length}` : 'Hari ini libur kebiasaan';
    $('fx-habit-meter').style.width = today.length ? `${((100 * done) / today.length).toFixed(1)}%` : '0';
    $('fx-habit-meter').parentElement.hidden = !today.length;
    if (!habitItems.length) {
      const li = el('li', 'fx-empty');
      li.append(el('p', '', 'Belum ada kebiasaan yang dipantau. Tambahkan, misalnya jalan kaki atau membaca, lalu centang di sini tiap hari.'));
      const go = textButton('Tambah kebiasaan', 'Buka Pengaturan, Kebiasaan', () => window.kapsul.openSettings('habits'), 'primary');
      li.append(go);
      list.append(li);
      return;
    }
    // Yang dijadwalkan hari ini dulu, yang belum selesai paling atas.
    const sorted = [...habitItems].sort((a, b) => Number(b.scheduled) - Number(a.scheduled) || Number(a.done) - Number(b.done));
    for (const h of sorted) {
      const li = el('li');
      const b = el('button', `fx-habit${h.done ? ' done' : ''}${h.scheduled ? '' : ' off'}`);
      b.type = 'button';
      b.setAttribute('aria-pressed', String(Boolean(h.done)));
      b.title = h.done ? 'Batal centang' : h.scheduled ? 'Tandai selesai' : 'Bukan jadwal hari ini, tetap bisa dicentang';
      const box = el('span', 'fx-check');
      box.innerHTML = ICON.check;
      b.append(box, el('span', 'fx-habit-name', h.name));
      b.append(el('small', '', h.streak ? `${h.streak} hari berturut` : h.scheduled ? '' : 'libur'));
      b.addEventListener('click', () => {
        if (!h.done) sfx('tick');
        window.kapsul.habit(h.id, !h.done);
      });
      li.append(b);
      list.append(li);
    }
  }

  // ---------- Detail: Waktu layar ----------

  function renderScreen() {
    const s = screenState ?? { today: { totalMs: 0, apps: [] }, week: [], lastWeek: null };
    const total = s.today?.totalMs ?? 0;
    $('fx-s-total').textContent = total >= 60_000 ? minutesText(total) : '';
    const list = $('fx-s-apps');
    list.replaceChildren();
    const apps = (s.today?.apps ?? []).filter((a) => a.ms >= 60_000);
    if (!apps.length) {
      const li = el('li', 'fx-empty');
      li.append(el('p', '', 'Belum ada waktu layar tercatat hari ini. Zeno mencatat aplikasi yang aktif (tanpa saat idle atau terkunci), datanya hanya di laptop ini.'));
      li.append(textButton('Atur di Pengaturan', 'Buka Pengaturan, Sistem & layar', () => window.kapsul.openSettings('system')));
      list.append(li);
    } else {
      const top = apps.slice(0, 4);
      const rest = total - top.reduce((n, a) => n + a.ms, 0);
      const rows = rest >= 60_000 ? [...top, { name: 'Lainnya', ms: rest, other: true }] : top;
      const max = Math.max(...rows.map((r) => r.ms));
      for (const app of rows) {
        const li = el('li', app.other ? 'other' : '');
        const name = el('span', 'fx-app-name', app.name);
        name.title = app.name;
        const bar = el('i', 'fx-app-bar');
        const fill = el('span');
        fill.style.width = `${((100 * app.ms) / max).toFixed(1)}%`;
        bar.append(fill);
        li.append(name, bar, el('b', '', minutesText(app.ms)));
        list.append(li);
      }
    }

    const days = s.week?.length ? s.week : [{ key: '', ms: total }];
    const sum = days.reduce((n, d) => n + (d.ms ?? 0), 0);
    $('fx-s-avg').textContent = sum >= 60_000 ? `rata-rata ${minutesText(sum / days.length)}/hari` : '';
    weekBars($('fx-s-bars'), days, {
      value: (d) => Math.round((d.ms ?? 0) / 60_000),
      text: (n) => (n >= 60 ? `${(n / 60).toLocaleString('id-ID', { maximumFractionDigits: 1 })} j` : `${n} m`),
      tip: (d) => `${minutesText(d.ms ?? 0)} waktu layar`,
      floor: 60,
    });

    const w = s.lastWeek;
    $('fx-s-weekly').hidden = !w;
    if (w) {
      $('fx-s-range').textContent = `${shortDate.format(new Date(`${w.from}T12:00`))} sampai ${shortDate.format(new Date(`${w.to}T12:00`))}`;
      const trio = $('fx-s-trio');
      trio.replaceChildren();
      for (const [value, label] of [
        [w.screenMs, 'layar'],
        [w.focusMs, 'fokus'],
        [w.listenMs, 'musik'],
      ]) {
        const cell = el('div');
        cell.append(el('b', '', value >= 60_000 ? minutesText(value) : '0 m'), el('span', '', label));
        trio.append(cell);
      }
      $('fx-s-change').textContent = [w.change ? `Waktu layar ${w.change}.` : '', w.apps?.[0] ? `Paling lama di ${w.apps[0].name}.` : ''].filter(Boolean).join(' ');
    }
  }

  // ---------- Segmen detail ----------

  let tab = 'focus';
  try {
    tab = localStorage.getItem('kapsul.focusTab') || 'focus';
  } catch {
    // tanpa penyimpanan
  }

  function setTab(next, { focus = false } = {}) {
    const tabs = [...document.querySelectorAll('[data-fx-tab]')];
    if (!tabs.some((b) => b.dataset.fxTab === next)) next = 'focus';
    tab = next;
    try {
      localStorage.setItem('kapsul.focusTab', next);
    } catch {
      // tanpa penyimpanan
    }
    for (const b of tabs) {
      const on = b.dataset.fxTab === next;
      b.setAttribute('aria-selected', String(on));
      b.tabIndex = on ? 0 : -1;
      if (on && focus) b.focus();
    }
    for (const panel of document.querySelectorAll('[data-fx-panel]')) panel.hidden = panel.dataset.fxPanel !== next;
    if (next === 'screen') renderScreen();
  }

  const segRow = document.querySelector('.fx-seg');
  for (const b of segRow.querySelectorAll('[data-fx-tab]')) b.addEventListener('click', () => setTab(b.dataset.fxTab));
  // Panah kiri/kanan berpindah segmen (pola tablist), bukan menggeser isi.
  segRow.addEventListener('keydown', (event) => {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    event.preventDefault();
    event.stopPropagation();
    const ids = [...segRow.querySelectorAll('[data-fx-tab]')].map((b) => b.dataset.fxTab);
    const i = ids.indexOf(tab) + (event.key === 'ArrowRight' ? 1 : -1);
    setTab(ids[(i + ids.length) % ids.length], { focus: true });
  });

  $('fx-focus-settings').addEventListener('click', () => window.kapsul.openSettings('focus'));
  $('fx-habit-settings').addEventListener('click', () => window.kapsul.openSettings('habits'));
  // Waktu layar baru: perbarui segmennya (app.js menggambar ringkasan Beranda sendiri).
  window.kapsul.onScreen(() => queueMicrotask(renderScreen));

  window.focusSection = { renderHero, tick, renderStats, renderWater, renderHabits, renderScreen, setTab };

  // app.js sudah memanggil fungsi ini saat dimuat (sebelum file ini ada): gambar sekali sekarang.
  setTab(tab);
  renderHero();
  renderStats();
  renderWater();
  renderHabits();
  renderScreen();
})();
