'use strict';

// Section agenda: kartu atas = hari ini sekilas (tugas, minggu ini, sholat berikutnya); detail = segmen
// Hari ini (sholat, acara, pengingat, timer), Tugas, Kalender. Data dari state app.js (todoItems,
// calendarEvents, reminderList, prayerNow, quickTimers); aksi lewat window.kapsul.todo / timer / meeting.
// app.js memanggil renderHero/tickClock/renderPrayer/renderReminders/renderCalendarRange lewat window.agendaSection.
(() => {
  const DATE = new Intl.DateTimeFormat('id-ID', { weekday: 'short', day: 'numeric', month: 'short' });
  const DAY_LETTER = new Intl.DateTimeFormat('id-ID', { weekday: 'narrow' });
  const DAY_LONG = new Intl.DateTimeFormat('id-ID', { weekday: 'long', day: 'numeric', month: 'long' });
  const CHECK = '<svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 6.2l2.3 2.3 4.7-5" /></svg>';
  const TIMER_QUICK = [1, 5, 10, 15, 30];

  const el = (tag, className, text) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    return node;
  };
  const button = (className, text, onClick, title) => {
    const b = el('button', className, text);
    b.type = 'button';
    if (title) b.title = title;
    b.addEventListener('click', onClick);
    return b;
  };
  const hhmm = (ms) => DUE_TIME.format(ms).replace('.', ':');
  const leftText = (at) => {
    const minutes = Math.max(0, Math.round((at - Date.now()) / 60_000));
    if (minutes < 1) return 'sekarang';
    return minutes < 60 ? `${minutes} mnt lagi` : `${Math.floor(minutes / 60)} j ${minutes % 60} mnt lagi`;
  };

  // ---------- Segmen detail ----------

  let tab = 'today';
  try {
    tab = localStorage.getItem('kapsul.agendaTab') || 'today';
  } catch {
    // tanpa penyimpanan
  }

  function setTab(next, { focus = false } = {}) {
    const tabs = [...document.querySelectorAll('[data-ag-tab]')];
    if (!tabs.some((b) => b.dataset.agTab === next)) next = 'today';
    tab = next;
    try {
      localStorage.setItem('kapsul.agendaTab', next);
    } catch {
      // tanpa penyimpanan
    }
    for (const b of tabs) {
      const on = b.dataset.agTab === next;
      b.setAttribute('aria-selected', String(on));
      b.tabIndex = on ? 0 : -1;
      if (on && focus) b.focus();
    }
    for (const panel of document.querySelectorAll('[data-ag-panel]')) panel.hidden = panel.dataset.agPanel !== next;
  }

  // Buka detail di segmen tertentu (dari kartu atas).
  function openTab(next, then) {
    goToSection('agenda', { sound: false });
    setTab(next);
    setDetail(true);
    if (then) setTimeout(then, 260);
  }

  const openTasks = () => openTab('tasks', () => $('todo-input').focus());

  // ---------- Kartu atas ----------

  function renderTasks() {
    const today = dayStart(Date.now());
    const open = todoItems.filter((t) => !t.done).sort(byDue);
    const doneToday = todoItems.filter((t) => t.done && (t.doneAt ?? 0) >= today);
    const total = open.length + doneToday.length;
    $('ag-done').textContent = String(doneToday.length);
    $('ag-total').textContent = `/${total}`;
    $('ag-cap').textContent = total ? 'tugas selesai' : 'tugas hari ini';
    $('ag-progress').style.width = `${total ? ((100 * doneToday.length) / total).toFixed(1) : 0}%`;
    const more = open.length - 2;
    $('ag-more').hidden = more <= 0;
    $('ag-more').textContent = more > 0 ? `+${more} lagi` : '';
    $('ag-more').title = more > 0 ? `${more} tugas lain di detail` : '';
    const count = $('ag-seg-count');
    count.hidden = open.length === 0;
    count.textContent = String(open.length);

    const list = $('ag-next');
    list.replaceChildren();
    if (!open.length) {
      const li = el('li', 'ag-next-empty');
      li.append(el('span', '', total ? 'Semua selesai.' : 'Belum ada tugas.'));
      li.append(button('ag-text-btn', 'Tulis tugas', openTasks, 'Tulis tugas baru'));
      list.append(li);
      return;
    }
    for (const todo of open.slice(0, 2)) {
      const li = el('li');
      const b = el('button', 'ag-task');
      b.type = 'button';
      b.setAttribute('aria-pressed', 'false');
      b.title = todo.due ? `Tenggat ${dueLabel(todo.due).text}. Klik untuk tandai selesai` : 'Klik untuk tandai selesai';
      const box = el('span', 'ag-check');
      box.innerHTML = CHECK;
      b.append(box, el('span', 'ag-task-text', todo.text));
      if (todo.due) {
        const { text, state } = dueLabel(todo.due, { short: true });
        b.append(el('small', `ag-due${state ? ` ${state}` : ''}`, text));
      }
      b.addEventListener('click', () => {
        b.classList.add('done');
        react('happy', 1200);
        sfx('tick');
        window.kapsul.todo('toggle', { id: todo.id });
      });
      li.append(b);
      list.append(li);
    }
  }

  // Minggu ini (Sen sampai Min) sebagai grid tetap: hari ini disorot, titik = ada acara/tenggat/pengingat.
  function renderWeek(now) {
    const box = $('ag-days');
    const today = dayStart(now.getTime());
    const monday = weekStart(today);
    const days = Array.from({ length: 7 }, (_, i) => addDays(monday, i));
    const marks = days.map((d) => calItems(d).length);
    const key = `${today}|${marks.join(',')}`;
    if (box.dataset.key === key) return;
    box.dataset.key = key;
    box.replaceChildren(
      ...days.map((day, i) => {
        const cell = el('button', `ag-day${day === today ? ' today' : ''}${day < today ? ' past' : ''}${marks[i] ? ' mark' : ''}`);
        cell.type = 'button';
        const label = `${DAY_LONG.format(day)}${marks[i] ? `, ${marks[i]} agenda` : ''}`;
        cell.title = label;
        cell.setAttribute('aria-label', label);
        if (day === today) cell.setAttribute('aria-current', 'date');
        cell.append(el('small', '', DAY_LETTER.format(day)), el('b', '', String(new Date(day).getDate())), el('i'));
        cell.addEventListener('click', () => {
          calMonthView = false;
          calSelected = day;
          calMonth = new Date(new Date(day).getFullYear(), new Date(day).getMonth(), 1);
          renderCalendar();
          openTab('calendar');
        });
        return cell;
      }),
    );
  }

  // Tanggal di atas minggu: rapat ≤ 2 jam lagi menggantikan tanggal (klik = gabung / lihat jadwal).
  function renderDate(now) {
    const meeting = nextMeeting(now.getTime());
    const soon = meeting && meeting.start - now.getTime() < 2 * 3_600_000;
    const date = $('ag-date');
    date.classList.toggle('meeting', Boolean(soon));
    date.textContent = soon ? `${meeting.title} · ${eventTime(meeting, now.getTime())}` : DATE.format(now);
    date.title = soon ? (meeting.link ? 'Gabung rapat' : 'Lihat acara hari ini') : `${LONG_DATE.format(now)}${HIJRI ? `, ${HIJRI.format(now)}` : ''}`;
    date.onclick = soon && meeting.link ? () => window.kapsul.meeting(meeting.link) : () => openTab('today');
  }

  function renderHero() {
    const now = new Date();
    renderTasks();
    renderDate(now);
    renderWeek(now);
    renderPrayerHero();
    tickClock(now);
  }

  // Tiap detik saat section terbuka: jam & sisa waktu sholat.
  function tickClock(now = new Date()) {
    const time = `${pad2(now.getHours())}:${pad2(now.getMinutes())}`;
    if ($('ag-time').textContent !== time) $('ag-time').textContent = time;
    const left = $('ag-p-left');
    const next = prayerNow?.next;
    if (left && next && prayerOn()) {
      const text = leftText(next.at);
      if (left.textContent !== text) left.textContent = text;
    }
  }

  // ---------- Sholat ----------

  const prayerOn = () => Boolean(prayerNow?.enabled && prayerNow.times);
  const PRAYER_CELLS = [['fajr', 'Subuh'], ['sunrise', 'Terbit'], ...PRAYER_ROW.slice(1)];

  // Kanan kartu atas: sholat berikutnya; kalau jadwal sholat mati, acara berikutnya; kalau tidak ada, ajakan menyalakan.
  function renderPrayerHero() {
    const box = $('ag-prayer');
    box.replaceChildren();
    box.classList.remove('off', 'event');
    const next = prayerNow?.next;
    if (prayerOn() && next) {
      box.append(el('span', 'ag-p-name', `Sholat ${next.name}`), el('b', 'ag-p-time', hhmm(next.at)));
      const left = el('small', 'ag-p-left', leftText(next.at));
      left.id = 'ag-p-left';
      box.append(left);
      box.title = `Jadwal sholat${prayerNow.city ? ` ${prayerNow.city}` : ''}`;
      box.setAttribute('aria-label', `Sholat berikutnya ${next.name} pukul ${hhmm(next.at)}, ${leftText(next.at)}. Lihat jadwal`);
      box.onclick = () => openTab('today');
      return;
    }
    const meeting = nextMeeting();
    if (meeting) {
      box.classList.add('event');
      box.append(el('span', 'ag-p-name', meeting.title), el('b', 'ag-p-time', meeting.start <= Date.now() ? 'Kini' : hhmm(meeting.start)), el('small', 'ag-p-left', eventTime(meeting)));
      box.title = 'Acara berikutnya';
      box.setAttribute('aria-label', `Acara berikutnya ${meeting.title}, ${eventTime(meeting)}`);
      box.onclick = meeting.link ? () => window.kapsul.meeting(meeting.link) : () => openTab('today');
      return;
    }
    box.classList.add('off');
    box.append(el('span', 'ag-p-name', 'Jadwal sholat'), el('b', 'ag-p-off', 'Belum aktif'), el('small', 'ag-p-left', 'Buka pengaturan'));
    box.title = 'Buka Pengaturan, Cuaca, sholat & baterai';
    box.setAttribute('aria-label', 'Jadwal sholat belum aktif. Buka pengaturan untuk menyalakan');
    box.onclick = () => window.kapsul.openSettings('weather');
  }

  // Detail: 5 waktu sholat + terbit, yang berikutnya disorot dengan sisa waktunya.
  function renderPrayer() {
    renderPrayerHero();
    const on = prayerOn();
    $('prayer-city').textContent = on ? (prayerNow.city ?? '') : '';
    const row = $('prayer-row');
    row.replaceChildren();
    row.classList.toggle('off', !on);
    if (!on) {
      const empty = el('div', 'ag-empty');
      empty.append(el('p', '', 'Jadwal sholat belum aktif. Waktunya dihitung tanpa internet dari kota di pengaturan cuaca.'));
      empty.append(button('ag-link', 'Nyalakan jadwal sholat', () => window.kapsul.openSettings('weather')));
      row.append(empty);
      return;
    }
    const now = Date.now();
    for (const [key, name] of PRAYER_CELLS) {
      const at = prayerNow.times[key];
      if (!at) continue;
      const next = prayerNow.next?.key === key && Math.abs(prayerNow.next.at - at) < 43_200_000;
      const cell = el('div', `ag-pcell${next ? ' next' : ''}${at < now ? ' past' : ''}${key === 'sunrise' ? ' minor' : ''}`);
      cell.append(el('span', '', name), el('b', '', hhmm(at)));
      if (next) cell.append(el('small', '', leftText(at)));
      row.append(cell);
    }
  }

  // ---------- Pengingat ----------

  const REPEAT = { daily: 'Tiap hari', weekdays: 'Hari kerja' };
  function renderReminders() {
    const list = $('ag-reminders');
    list.replaceChildren();
    const items = [...reminderList].filter((r) => r.next).sort((a, b) => a.next - b.next).slice(0, 5);
    if (!items.length) {
      const li = el('li', 'ag-empty');
      li.append(el('p', '', 'Belum ada pengingat. Buat satu di Pengaturan, misalnya minum obat atau telepon.'));
      li.append(button('ag-link', 'Buat pengingat', () => window.kapsul.openSettings('reminders')));
      list.append(li);
      return;
    }
    for (const r of items) {
      const li = el('li');
      li.append(el('b', '', dueLabel(r.next).text.replace('Terlambat · ', '')), el('span', '', r.title));
      if (REPEAT[r.repeat]) li.append(el('small', '', REPEAT[r.repeat]));
      list.append(li);
    }
  }

  // ---------- Kalender ----------

  function calRange() {
    if (!calMonthView) return 'week';
    const now = new Date();
    return calMonth.getFullYear() === now.getFullYear() && calMonth.getMonth() === now.getMonth() ? 'month' : 'next';
  }

  function renderCalendarRange() {
    const range = calRange();
    for (const b of document.querySelectorAll('#ag-cal-range [data-range]')) b.setAttribute('aria-pressed', String(b.dataset.range === range));
  }

  for (const b of document.querySelectorAll('#ag-cal-range [data-range]')) {
    b.addEventListener('click', () => {
      const now = new Date();
      const range = b.dataset.range;
      calMonthView = range !== 'week';
      calMonth = new Date(now.getFullYear(), now.getMonth() + (range === 'next' ? 1 : 0), 1);
      calSelected = range === 'next' ? calMonth.getTime() : dayStart(now.getTime());
      renderCalendar();
    });
  }

  // Kalender belum tersambung: sebut sebabnya + satu aksi.
  function renderCalendarState() {
    const off = calendarEvents === null;
    $('ag-cal-off').hidden = !off;
  }

  // ---------- Timer cepat ----------

  $('ag-timer-presets').replaceChildren(
    ...TIMER_QUICK.map((m) => {
      const b = button('ag-chip', `${m} mnt`, () => {
        sfx('tick');
        window.kapsul.timer('start', { ms: m * 60_000 });
      }, `Mulai timer ${m} menit`);
      return b;
    }),
  );

  // ---------- Kabel ----------

  const segRow = document.querySelector('.ag-seg');
  for (const b of segRow.querySelectorAll('[data-ag-tab]')) b.addEventListener('click', () => setTab(b.dataset.agTab));
  // Panah kiri/kanan berpindah segmen (pola tablist), bukan menggeser isi.
  segRow.addEventListener('keydown', (event) => {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    event.preventDefault();
    event.stopPropagation();
    const ids = [...segRow.querySelectorAll('[data-ag-tab]')].map((b) => b.dataset.agTab);
    const i = ids.indexOf(tab) + (event.key === 'ArrowRight' ? 1 : -1);
    setTab(ids[(i + ids.length) % ids.length], { focus: true });
  });
  $('ag-add').addEventListener('click', openTasks);
  $('ag-cal-connect').addEventListener('click', () => window.kapsul.openSettings('calendar'));
  window.kapsul.onCalendar(() => queueMicrotask(() => {
    renderCalendarState();
    renderHero();
  }));

  window.agendaSection = { renderHero, tickClock, renderPrayer, renderReminders, renderCalendarRange, setTab };

  // app.js sudah memanggil fungsi ini saat dimuat (sebelum file ini ada): gambar sekali sekarang.
  setTab(tab);
  renderHero();
  renderPrayer();
  renderReminders();
  renderCalendarRange();
  renderCalendarState();
})();
