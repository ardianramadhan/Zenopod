'use strict';

// Section Brankas & kerja (lihat renderer/DESIGN.md).
// Kartu atas: dua bagian sejajar, kiri brankas (cari + tambah), kanan status kerja (Claude Code, server, Git).
// Detail: segmen "Brankas | Kerja". Nilai rahasia tidak pernah ada di renderer kecuali diminta lewat
// window.kapsul.vaultReveal (hilang lagi setelah 15 detik, lihat app.js).
window.vaultSection = (() => {
  const $ = (id) => document.getElementById(id);
  const MASK = '••••••••••';

  const KIND_ICONS = {
    api: '<svg viewBox="0 0 16 16"><circle cx="5.5" cy="10.5" r="2.8" /><path d="M7.5 8.5 13 3M11 5l1.8 1.8M9.6 6.4l1.4 1.4" /></svg>',
    login: '<svg viewBox="0 0 16 16"><circle cx="8" cy="5.5" r="2.6" /><path d="M3 13.5c.6-2.6 2.6-4 5-4s4.4 1.4 5 4" /></svg>',
    db: '<svg viewBox="0 0 16 16"><ellipse cx="8" cy="4" rx="5" ry="1.8" /><path d="M3 4v8c0 1 2.2 1.8 5 1.8s5-.8 5-1.8V4M3 8c0 1 2.2 1.8 5 1.8s5-.8 5-1.8" /></svg>',
    server: '<svg viewBox="0 0 16 16"><rect x="2.5" y="2.5" width="11" height="4.5" rx="1.2" /><rect x="2.5" y="9" width="11" height="4.5" rx="1.2" /><path d="M5 4.8h.01M5 11.3h.01" /></svg>',
    env: '<svg viewBox="0 0 16 16"><path d="M4 1.8h5.2L12.5 5v9.2h-8.5z" /><path d="M6.5 8.5h3M6.5 11h3" /></svg>',
    other: '<svg viewBox="0 0 16 16"><rect x="3.5" y="7" width="9" height="7" rx="1.8" /><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" /></svg>',
  };
  const OPEN_ICON = '<svg viewBox="0 0 16 16"><path d="M9 2.5h4.5V7M13.5 2.5 7.5 8.5M12 9.5v3a1 1 0 0 1-1 1H3.5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h3" /></svg>';
  const CODE_ICON = '<svg viewBox="0 0 16 16"><path d="M5.5 4.5 2 8l3.5 3.5M10.5 4.5 14 8l-3.5 3.5" /></svg>';

  let tab = 'safe';
  let lastQuery = '';
  let lastEditing = null;
  let wasActive = false;

  const el = (tag, className, text) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    return node;
  };

  function setTab(next) {
    tab = next;
    for (const b of document.querySelectorAll('[data-vlt]')) b.setAttribute('aria-selected', String(b.dataset.vlt === next));
    for (const view of document.querySelectorAll('[data-vlt-view]')) view.hidden = view.dataset.vltView !== next;
    renderHeadActions();
  }

  function renderHeadActions() {
    const dev = lastDev ?? {};
    // Brankas kosong: tombol tambah sudah ada di keadaan kosong, jangan dobel.
    $('vlt-add2').hidden = tab !== 'safe' || !vaultState.ready || vaultEditing != null || !vaultState.entries.length;
    $('dev-refresh').hidden = tab !== 'work' || !((dev.services ?? []).length || (dev.projects ?? []).length);
  }

  // ---------- Brankas ----------

  function matches(entry, query) {
    return !query || [entry.title, entry.url, VAULT_KINDS[entry.kind], ...entry.fields.map((f) => f.label)].join(' ').toLowerCase().includes(query);
  }

  function fieldRow(entry, field, index) {
    const row = el('div', 'vlt-field');
    const label = el('span', 'vlt-label', field.label || 'Nilai');
    const value = el('code', 'vlt-value', field.secret ? MASK : field.value);
    if (field.secret) value.classList.add('masked');
    const key = `${entry.id}:${index}`;
    const hide = () => {
      value.textContent = MASK;
      value.classList.remove('shown');
      value.classList.add('masked');
    };
    const actions = el('span', 'vlt-field-acts');
    if (field.secret) {
      const eye = vaultButton('eye', `Lihat ${field.label || 'nilai'} (15 detik)`, async () => {
        if (vaultRevealed.has(key)) {
          clearTimeout(vaultRevealed.get(key));
          vaultRevealed.delete(key);
          hide();
          eye.setAttribute('aria-pressed', 'false');
          return;
        }
        const secret = await window.kapsul.vaultReveal(entry.id, index);
        if (secret == null) return;
        value.textContent = secret;
        value.classList.remove('masked');
        value.classList.add('shown');
        eye.setAttribute('aria-pressed', 'true');
        vaultRevealed.set(
          key,
          setTimeout(() => {
            vaultRevealed.delete(key);
            hide();
            eye.setAttribute('aria-pressed', 'false');
          }, 15_000),
        );
      });
      eye.setAttribute('aria-pressed', 'false');
      actions.append(eye);
    }
    actions.append(
      vaultButton('copy', `Salin ${field.label || 'nilai'}`, async () => {
        const result = await window.kapsul.vaultCopy(entry.id, index);
        if (!result?.ok) return;
        row.dataset.copied = field.secret ? `Disalin, hilang dari clipboard dalam ${result.clearIn} dtk` : 'Disalin';
        row.classList.add('copied');
        setTimeout(() => row.classList.remove('copied'), 1800);
      }),
    );
    row.append(label, value, actions);
    return row;
  }

  function card(entry) {
    const li = el('li', 'vlt-card');
    li.dataset.id = entry.id;
    const head = el('div', 'vlt-card-head');
    const kind = el('span', `vlt-kind k-${entry.kind}`);
    kind.innerHTML = KIND_ICONS[entry.kind] ?? KIND_ICONS.other;
    const name = el('span', 'vlt-name');
    const kindLabel = VAULT_KINDS[entry.kind] ?? 'Lainnya';
    name.append(el('b', '', entry.title), el('small', '', entry.url ? `${kindLabel} · ${entry.url}` : kindLabel));
    const acts = el('span', 'vlt-card-acts');
    acts.append(
      vaultButton('edit', `Ubah ${entry.title}`, () => openVaultEditor(entry)),
      vaultButton('remove', `Hapus ${entry.title}`, async () => {
        if (!confirm(`Hapus "${entry.title}" dari brankas?`)) return;
        await window.kapsul.vaultDelete(entry.id);
      }),
    );
    head.append(kind, name, acts);
    li.append(head);
    if (entry.fields.length) {
      const rows = el('div', 'vlt-fields');
      entry.fields.forEach((field, index) => rows.append(fieldRow(entry, field, index)));
      li.append(rows);
    }
    if (entry.note) li.append(el('p', 'vlt-entry-note', entry.note));
    return li;
  }

  function emptyState(title, text, action) {
    const box = $('vt-empty');
    box.replaceChildren(el('b', '', title), el('span', '', text));
    if (action) {
      const b = el('button', 'vlt-btn primary', action.label);
      b.type = 'button';
      b.addEventListener('click', action.run);
      box.append(b);
    }
    box.hidden = false;
  }

  function renderSafe() {
    const { ready, entries } = vaultState;
    const query = $('vt-search').value.trim().toLowerCase();
    // Pencarian baru (diketik atau dari pencarian global) / editor dibuka: tampilkan tab Brankas.
    if ((query && query !== lastQuery) || (vaultEditing != null && vaultEditing !== lastEditing)) setTab('safe');
    lastQuery = query;
    lastEditing = vaultEditing;

    const shown = entries.filter((e) => matches(e, query));
    $('vt-title').textContent = 'Brankas';
    $('vt-sub').textContent = entries.length ? String(entries.length) : '';
    $('vt-sub').hidden = !entries.length;
    $('vt-bar').hidden = !ready;
    $('vt-note').textContent = !ready
      ? 'Enkripsi Windows tidak tersedia'
      : query
        ? shown.length
          ? `${shown.length} cocok · Enter untuk melihat`
          : 'Tidak ada yang cocok'
        : entries.length
          ? 'Terenkripsi dengan akun Windows'
          : 'Simpan API key, password, .env';
    $('vlt-n-safe').textContent = entries.length ? String(entries.length) : '';

    $('vt-editor').hidden = !ready || vaultEditing == null;
    $('vlt-editor-title').textContent = vaultEditing ? 'Ubah credential' : 'Credential baru';
    $('vt-list').replaceChildren(...shown.map(card));
    $('vt-empty').hidden = true;
    if (!ready) {
      emptyState('Brankas tidak bisa dipakai', 'Enkripsi sistem Windows (DPAPI) tidak tersedia di perangkat ini, jadi credential tidak bisa disimpan dengan aman.');
    } else if (!entries.length && vaultEditing == null) {
      emptyState('Belum ada credential', 'Simpan API key, login, database, atau isi file .env. Semua dienkripsi dengan akun Windows-mu.', { label: 'Tambah credential', run: () => openVaultEditor() });
    } else if (entries.length && !shown.length) {
      emptyState('Tidak ada yang cocok', `Tidak ada credential dengan kata "${$('vt-search').value.trim()}".`, {
        label: 'Hapus pencarian',
        run: () => {
          $('vt-search').value = '';
          renderVault();
        },
      });
    }
    renderHeadActions();
  }

  // ---------- Kerja: Claude Code, server, Git ----------

  const servicesOf = () => lastDev?.services ?? [];
  const projectsOf = () => lastDev?.projects ?? [];

  function chip(className, text, title, onClick, iconSvg) {
    const b = el('button', `vlt-chip ${className}`);
    b.type = 'button';
    b.title = title;
    b.setAttribute('aria-label', title);
    if (iconSvg) {
      const i = el('span', 'vlt-chip-icon');
      i.innerHTML = iconSvg;
      b.append(i);
    } else b.append(el('i', 'vlt-sdot'));
    b.append(el('span', '', text));
    b.addEventListener('click', onClick);
    return b;
  }

  const openWork = () => {
    setTab('work');
    setDetail(true);
  };

  function gitSummary(projects) {
    const ok = projects.filter((p) => p.ok);
    const changed = ok.reduce((n, p) => n + (p.changed ?? 0) + (p.untracked ?? 0), 0);
    const ahead = ok.reduce((n, p) => n + (p.ahead ?? 0), 0);
    // short: untuk chip kartu atas yang sempit.
    if (changed) return { text: `${changed} file berubah`, short: `${changed} berubah`, tone: 'warn' };
    if (ahead) return { text: `${ahead} belum di-push`, short: `${ahead} belum push`, tone: 'warn' };
    return { text: ok.length ? 'Git bersih' : 'Git tidak terbaca', short: ok.length ? 'Bersih' : 'Error', tone: ok.length ? 'ok' : 'bad' };
  }

  function renderHero(session) {
    const waiting = session?.state === 'waiting';
    $('vlt-dot').className = `vlt-dot ${session ? (waiting ? 'waiting' : 'live') : 'idle'}`;
    $('vlt-state').textContent = session ? (waiting ? 'Menunggu kamu' : session.state === 'thinking' ? 'Claude berpikir' : 'Claude bekerja') : 'Claude diam';
    const others = claudeState.active.length - 1;
    const todayMs = statsToday?.claudeMs ?? 0;
    $('vlt-time').textContent = session
      ? [session.started ? elapsed(session.started) : '', others > 0 ? `+${others} sesi` : ''].filter(Boolean).join(' · ')
      : todayMs >= 60_000
        ? `${minutesText(todayMs)} hari ini`
        : '';
    const step = $('vlt-step');
    step.replaceChildren();
    if (session) {
      const now = session.activity?.length ? session.activity[session.activity.length - 1] : { label: session.label || 'Berpikir', detail: session.prompt || '' };
      step.append(el('b', '', session.project), el('span', '', ` ${now.label}${now.detail ? ` · ${now.detail}` : ''}`));
    } else {
      const last = claudeState.last;
      step.append(
        last
          ? el('span', '', `${last.failed ? 'Berhenti karena error' : 'Selesai'} ${hm(last.endedAt)} · ${last.project}`)
          : el('span', 'dim', 'Belum ada sesi hari ini'),
      );
    }

    const chips = $('vlt-chips');
    chips.replaceChildren();
    const services = servicesOf();
    const projects = projectsOf();
    if (services.length) {
      const up = services.filter((s) => s.status === 'up').length;
      const down = services.some((s) => s.status === 'down');
      const tone = up === services.length ? 'ok' : down ? 'bad' : 'warn';
      chips.append(chip(tone, `${up}/${services.length} server`, `${up} dari ${services.length} server hidup, lihat detail`, openWork));
    }
    if (projects.length) {
      const g = gitSummary(projects);
      chips.append(chip(`${g.tone} git`, g.short, `Git: ${g.text}, lihat project`, openWork, GIT_ICON));
    }
    if (!services.length && !projects.length) {
      chips.append(chip('muted', 'Atur server & Git', 'Pantau server lokal dan project Git di Pengaturan › Dev', () => window.kapsul.openSettings('dev'), CODE_ICON));
    }
  }

  function renderClaudeBlock(session) {
    const box = $('claude-block');
    box.replaceChildren();
    const head = el('div', 'vlt-claude-head');
    const waiting = session?.state === 'waiting';
    head.append(el('i', `vlt-dot ${session ? (waiting ? 'waiting' : 'live') : 'idle'}`));
    const title = el('span', 'vlt-claude-title');
    if (session) {
      const others = claudeState.active.length - 1;
      title.append(
        el('b', '', session.project),
        el(
          'small',
          '',
          [waiting ? 'Menunggu kamu' : session.state === 'thinking' ? 'Berpikir' : 'Bekerja', session.steps ? `${session.steps} langkah` : '', session.started ? elapsed(session.started) : '', others > 0 ? `+${others} sesi lain` : '']
            .filter(Boolean)
            .join(' · '),
        ),
      );
    } else {
      const last = claudeState.last;
      title.append(
        el('b', '', 'Claude Code sedang diam'),
        el(
          'small',
          '',
          last
            ? `${last.failed ? 'Berhenti karena error' : 'Sesi terakhir selesai'} ${hm(last.endedAt)} · ${last.project}${last.steps ? ` · ${last.steps} langkah` : ''}`
            : 'Jalankan Claude Code di terminal, langkah kerjanya muncul di sini',
        ),
      );
    }
    head.append(title);
    box.append(head);
    if (!session) return;
    if (session.prompt) box.append(el('p', 'vlt-prompt', session.prompt));
    const activity = session.activity?.length ? session.activity : [{ label: session.label || 'Berpikir', detail: '' }];
    const list = el('ol', 'vlt-timeline');
    list.setAttribute('aria-label', 'Langkah terakhir Claude');
    for (const [i, item] of activity.slice(-5).reverse().entries()) {
      const li = el('li', i === 0 ? 'now' : '');
      li.append(el('b', '', item.label));
      if (item.detail) li.append(el('code', '', item.detail));
      list.append(li);
    }
    box.append(list);
  }

  function groupHead(title, extra) {
    const head = el('div', 'vlt-group-head');
    head.append(el('span', '', title));
    if (extra) head.append(el('small', '', extra));
    return head;
  }

  function rowButton(icon, title, onClick) {
    const b = el('button', 'vlt-row-btn');
    b.type = 'button';
    b.title = title;
    b.setAttribute('aria-label', title);
    b.innerHTML = icon;
    b.addEventListener('click', onClick);
    return b;
  }

  function renderDevLists() {
    const services = servicesOf();
    const projects = projectsOf();
    const serviceBox = $('dev-services');
    const projectBox = $('dev-projects');
    serviceBox.replaceChildren();
    projectBox.replaceChildren();

    if (services.length) {
      const up = services.filter((s) => s.status === 'up').length;
      serviceBox.append(groupHead('Server lokal', `${up}/${services.length} hidup`));
      const list = el('div', 'vlt-rows');
      services.forEach((s, i) => {
        const row = el('div', `vlt-row ${s.status ?? ''}`);
        const dot = el('i', `vlt-sdot ${s.status === 'up' ? 'ok' : s.status === 'down' ? 'bad' : s.status === 'error' ? 'warn' : 'muted'}`);
        dot.setAttribute('aria-hidden', 'true');
        const name = el('span', 'vlt-row-name');
        name.append(el('b', '', s.name), el('small', '', String(s.target ?? '').replace(/^https?:\/\//, '')));
        const status = el('span', `vlt-row-status ${s.status === 'down' ? 'bad' : s.status === 'error' ? 'warn' : ''}`, s.detail ?? 'Memeriksa');
        row.append(dot, name, status);
        if (s.type === 'http') row.append(rowButton(OPEN_ICON, `Buka ${s.name} di browser`, () => window.kapsul.devOpen('service', i)));
        else row.append(el('span', 'vlt-row-spacer'));
        list.append(row);
      });
      serviceBox.append(list);
    }

    if (projects.length) {
      const g = gitSummary(projects);
      projectBox.append(groupHead('Project Git', g.text));
      const list = el('div', 'vlt-rows');
      projects.forEach((p, i) => {
        const row = el('div', 'vlt-row');
        const icon = el('span', 'vlt-row-icon');
        icon.innerHTML = GIT_ICON;
        const name = el('span', 'vlt-row-name');
        const sub = el('small', '');
        if (p.branch) sub.append(el('span', 'vlt-branch', p.branch));
        name.append(el('b', '', p.name), sub);
        const parts = p.ok
          ? [p.changed ? `${p.changed} berubah` : '', p.untracked ? `${p.untracked} baru` : '', p.ahead ? `${p.ahead} belum di-push` : '', p.behind ? `${p.behind} tertinggal` : ''].filter(Boolean)
          : [];
        const status = el('span', `vlt-row-status ${!p.ok ? 'bad' : parts.length ? 'warn' : 'ok'}`, p.ok ? parts.join(' · ') || 'Bersih' : p.detail || 'Tidak terbaca');
        row.append(icon, name, status, rowButton(CODE_ICON, `Buka ${p.name} di VS Code`, () => window.kapsul.devOpen('project', i)));
        list.append(row);
      });
      projectBox.append(list);
    }

    if (!services.length && !projects.length) {
      const empty = el('div', 'vlt-empty');
      empty.append(el('b', '', 'Belum ada server atau project yang dipantau'), el('span', '', 'Tambahkan alamat server lokal (mis. localhost:3000) dan folder project Git di Pengaturan › Dev.'));
      const b = el('button', 'vlt-btn', 'Buka Pengaturan Dev');
      b.type = 'button';
      b.addEventListener('click', () => window.kapsul.openSettings('dev'));
      empty.append(b);
      serviceBox.append(empty);
    }
  }

  function renderWork() {
    const session = claudeState.active[0];
    // Claude baru mulai bekerja: detail langsung ke tab Kerja.
    if (session && !wasActive) setTab('work');
    wasActive = Boolean(session);
    renderHero(session);
    renderClaudeBlock(session);
    renderDevLists();
    const down = servicesOf().some((s) => s.status === 'down');
    const dot = $('vlt-seg-dot');
    dot.hidden = !session && !down;
    dot.className = `vlt-seg-dot ${down ? 'bad' : session?.state === 'waiting' ? 'warn' : 'live'}`;
    renderHeadActions();
  }

  // ---------- Interaksi ----------

  for (const b of document.querySelectorAll('[data-vlt]')) b.addEventListener('click', () => setTab(b.dataset.vlt));
  $('vlt-add2').addEventListener('click', () => openVaultEditor());
  $('vlt-claude').addEventListener('click', openWork);
  // Enter / panah bawah di kolom cari kartu atas: buka hasilnya di detail.
  $('vt-search').addEventListener('keydown', (event) => {
    if (event.key !== 'Enter' && event.key !== 'ArrowDown') return;
    event.preventDefault();
    setTab('safe');
    setDetail(true);
  });
  $('vt-search').addEventListener('input', () => setTab('safe'));
  $('vt-add').addEventListener('click', () => setTab('safe'));

  setTab('safe');
  renderSafe();
  renderWork();
  return { renderSafe, renderWork, setTab };
})();
