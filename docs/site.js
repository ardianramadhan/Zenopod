// Landing page Zenopod: mata Zeno (sama dengan di aplikasi, docs/zeno/eyes.js) yang melirik kursor,
// island hidup yang berganti keadaan (diam, lirik, Claude, Ok Zeno, game), galeri delapan section,
// tema terang/gelap, unduhan langsung dari rilis terbaru, dan animasi muncul saat di-scroll.
(() => {
  const reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const $ = (id) => document.getElementById(id);
  const root = document.documentElement;

  // ---------- Tema: ikut sistem sampai dipilih lewat tombol (pilihan diingat bila bisa) ----------
  const systemDark = window.matchMedia('(prefers-color-scheme: dark)');
  function applyTheme() {
    const active = root.dataset.theme || (systemDark.matches ? 'dark' : 'light');
    root.dataset.themeActive = active;
    $('theme-toggle').setAttribute('aria-label', active === 'dark' ? 'Ganti ke tema terang' : 'Ganti ke tema gelap');
  }
  $('theme-toggle').addEventListener('click', () => {
    const next = root.dataset.themeActive === 'dark' ? 'light' : 'dark';
    root.dataset.theme = next;
    try {
      localStorage.setItem('zenopod-theme', next);
    } catch {}
    applyTheme();
  });
  systemDark.addEventListener('change', applyTheme);
  applyTheme();

  // ---------- Mata Zeno: besar di panggung, kecil di island & footer ----------
  const big = window.createEyes();
  $('hero-zeno').append(big.el);
  big.setMood('greet');
  const small = window.createEyes();
  $('island-eyes').append(small.el);
  small.setMood('idle');
  const foot = window.createEyes();
  $('foot-zeno').append(foot.el);
  foot.setMood('happy');

  const hint = $('hero-hint');
  const HINT = hint.textContent;
  const REACTIONS = [
    ['laugh', 'Hehe!'],
    ['starstruck', 'Wah, halo!'],
    ['wink', 'Hai kamu!'],
    ['love', 'Senang ketemu kamu'],
    ['surprised', 'Eh, kaget!'],
  ];
  let reactTimer = null;
  let sleeping = false;
  let lastMove = Date.now();

  function react(mood, text, ms = 1800) {
    clearTimeout(reactTimer);
    big.setMood(mood);
    big.jump();
    if (text) hint.textContent = text;
    reactTimer = setTimeout(() => {
      big.setMood(STATE_MOODS[state] ?? 'happy');
      hint.textContent = HINT;
    }, ms);
  }

  $('hero-zeno').addEventListener('click', () => {
    const [mood, text] = REACTIONS[Math.floor(Math.random() * REACTIONS.length)];
    react(mood, text);
  });

  // Mata mengikuti kursor; diam 15 detik = tidur, bergerak lagi = bangun.
  window.addEventListener(
    'pointermove',
    (event) => {
      lastMove = Date.now();
      if (sleeping) {
        sleeping = false;
        react('surprised', 'Eh, aku bangun!', 1400);
      }
      if (reduce) return;
      for (const eyes of [big, small, foot]) {
        const r = eyes.el.getBoundingClientRect();
        const dx = (event.clientX - (r.left + r.width / 2)) / (window.innerWidth / 2);
        const dy = (event.clientY - (r.top + r.height / 2)) / (window.innerHeight / 2);
        eyes.look(Math.max(-1, Math.min(1, dx)), Math.max(-1, Math.min(1, dy)));
      }
    },
    { passive: true },
  );
  setInterval(() => {
    if (!sleeping && Date.now() - lastMove > 15000) {
      sleeping = true;
      clearTimeout(reactTimer);
      big.setMood('sleep');
      hint.textContent = 'Zzz… gerakkan kursor untuk membangunkan Zeno.';
    }
  }, 1000);

  // ---------- Island hidup: berganti keadaan sendiri sampai dipilih lewat tombol ----------
  const island = $('island');
  const tabs = [...document.querySelectorAll('.island-tabs button')];
  const STATES = tabs.map((t) => t.dataset.state);
  const STATE_MOODS = { idle: 'happy', lyric: 'music', claude: 'work', voice: 'listen', game: 'focus' };
  const LYRICS = ['Besok kita mulai lagi', 'Dari awal yang sederhana', 'Langkah kecil, tapi pasti', 'Bersama, sampai nanti'];
  let state = 'idle';
  let picked = false;
  let lyricIndex = 0;
  let voiceTimer = null;

  function setState(next) {
    state = next;
    island.dataset.state = next;
    tabs.forEach((t) => t.setAttribute('aria-pressed', String(t.dataset.state === next)));
    if (!sleeping) big.setMood(STATE_MOODS[next]);
    // Ok Zeno: "Yes?" dulu, lalu mendengarkan.
    clearTimeout(voiceTimer);
    if (next === 'voice') {
      $('voice-line').textContent = 'Yes?';
      island.classList.remove('listening');
      voiceTimer = setTimeout(() => {
        $('voice-line').textContent = 'Mendengarkan…';
        island.classList.add('listening');
      }, 1300);
    }
  }
  tabs.forEach((tab) =>
    tab.addEventListener('click', () => {
      picked = true;
      setState(tab.dataset.state);
      big.jump();
    }),
  );

  // Jam & durasi kerja yang berjalan, baris lirik yang berganti.
  const clock = () => new Date().toLocaleTimeString('id-ID', { hour: '2-digit', minute: '2-digit' }).replace('.', ':');
  $('game-clock').textContent = clock();
  let claudeSeconds = 134;
  setInterval(() => {
    claudeSeconds += 1;
    $('claude-time').textContent = `${Math.floor(claudeSeconds / 60)}:${String(claudeSeconds % 60).padStart(2, '0')}`;
    $('game-clock').textContent = clock();
  }, 1000);
  if (!reduce) {
    setInterval(() => {
      if (state !== 'lyric') return;
      lyricIndex = (lyricIndex + 1) % LYRICS.length;
      const line = $('lyric-line');
      line.classList.remove('swap');
      void line.offsetWidth;
      line.textContent = LYRICS[lyricIndex];
      line.classList.add('swap');
    }, 2600);
    setInterval(() => {
      if (document.hidden || picked) return;
      setState(STATES[(STATES.indexOf(state) + 1) % STATES.length]);
    }, 4200);
  }
  setTimeout(() => !sleeping && big.setMood('happy'), 2200);

  // ---------- Delapan section ----------
  const SECTIONS = {
    home: ['Beranda', 'Sapaan, jam, dan cuaca, sholat berikutnya dengan lengkung matahari, serta baterai earbuds dan perangkat tersambung. Status internet selalu terlihat.'],
    media: ['Musik & video', 'Sampul album, kontrol, dan lirik yang tersinkron dari Spotify, YouTube, dan pemutar lain. Video YouTube bisa ditonton langsung di island.'],
    focus: ['Fokus & minum', 'Pomodoro dengan cincin yang bernapas dan tumbler yang terisi setiap kamu minum. Di detailnya ada waktu layar dan kebiasaan harian.'],
    agenda: ['Agenda', 'Tugas hari ini, kalender minggu ini, jadwal sholat, pengingat, dan timer dalam satu tempat.'],
    shelf: ['Kantong file', 'Seret file ke island untuk disimpan sebentar, lalu seret keluar ke aplikasi lain kapan pun kamu butuh.'],
    vault: ['Brankas & kerja', 'API key dan password terenkripsi, langkah Claude Code, server lokal, dan perubahan Git.'],
    chat: ['Tanya Zeno', 'Chat yang bisa beraksi: membuat pengingat, menyalakan timer, membuka aplikasi. Pakai Claude, ChatGPT, atau Gemini.'],
    inbox: ['Notifikasi & klip', 'Notifikasi aplikasi dikelompokkan per aplikasi, dan riwayat clipboard siap ditempel lagi.'],
  };
  const secTabs = [...document.querySelectorAll('.sec-tabs button')];
  const secImg = $('sec-img');
  // Gambar dimuat lebih dulu supaya pergantian tab tidak berkedip.
  for (const id of Object.keys(SECTIONS)) new Image().src = `assets/shots/section-${id}.webp`;
  function showSection(id) {
    const [name, desc] = SECTIONS[id];
    secTabs.forEach((t) => t.setAttribute('aria-selected', String(t.dataset.sec === id)));
    secImg.classList.remove('swap');
    void secImg.offsetWidth;
    secImg.src = `assets/shots/section-${id}.webp`;
    secImg.alt = `Section ${name}`;
    secImg.classList.add('swap');
    $('sec-name').textContent = name;
    $('sec-desc').textContent = desc;
  }
  secTabs.forEach((tab, i) => {
    tab.addEventListener('click', () => showSection(tab.dataset.sec));
    // Panah kiri/kanan berpindah tab (pola tablist).
    tab.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
      const next = secTabs[(i + (e.key === 'ArrowRight' ? 1 : secTabs.length - 1)) % secTabs.length];
      next.focus();
      showSection(next.dataset.sec);
    });
  });

  // ---------- Unduh langsung: berkas dari rilis terbaru di GitHub (tanpa membuka halaman GitHub) ----------
  // Windows: Zenopod-Setup-<versi>.exe. macOS: <versi>-arm64.dmg / -x64.dmg dari rilis terbaru yang memilikinya.
  const API = 'https://api.github.com/repos/ardianramadhan/Zenopod/releases?per_page=12';
  const isMac = /Mac/.test(navigator.userAgentData?.platform ?? navigator.platform ?? '');
  const mb = (bytes) => `${(bytes / 1048576).toLocaleString('id-ID', { maximumFractionDigits: 1 })} MB`;
  const day = (iso) => new Date(iso).toLocaleDateString('id-ID', { day: 'numeric', month: 'long', year: 'numeric' });
  const metaWin = document.querySelector('[data-meta="windows"]');
  const metaMac = document.querySelector('[data-meta="mac"]');
  const heroMeta = $('hero-meta');
  const heroNote = heroMeta.textContent;

  function find(releases, pattern) {
    for (const release of releases) {
      const asset = release.assets.find((a) => pattern.test(a.name));
      if (asset) return { release, asset };
    }
    return null;
  }

  async function releases() {
    try {
      const cached = JSON.parse(sessionStorage.getItem('zenopod-releases') ?? 'null');
      if (cached && Date.now() - cached.at < 10 * 60_000) return cached.list;
    } catch {}
    const response = await fetch(API, { headers: { Accept: 'application/vnd.github+json' } });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const list = (await response.json()).filter((r) => !r.draft && !r.prerelease);
    try {
      sessionStorage.setItem('zenopod-releases', JSON.stringify({ at: Date.now(), list }));
    } catch {}
    return list;
  }

  function setLink(selector, found) {
    for (const link of document.querySelectorAll(selector)) {
      link.href = found.asset.browser_download_url;
      link.removeAttribute('target');
    }
  }

  // Keadaan awal: sedang memeriksa. Tombol tetap bisa dipakai (menuju halaman rilis) bila pemeriksaan gagal.
  metaWin.textContent = 'Memeriksa versi terbaru…';
  metaMac.textContent = 'Memeriksa versi terbaru…';
  releases()
    .then((list) => {
      const win = find(list, /^Zenopod-Setup-.+\.exe$/);
      const arm = find(list, /arm64\.dmg$/);
      const x64 = find(list, /x64\.dmg$/);
      if (win) {
        setLink('[data-dl="windows"]', win);
        metaWin.textContent = `Versi ${win.release.tag_name.replace(/^v/, '')} · ${mb(win.asset.size)} · ${day(win.release.published_at)}`;
      } else {
        metaWin.textContent = 'Installer Windows belum tersedia. Tombol membuka halaman rilis.';
      }
      if (arm) setLink('[data-dl="mac-arm64"]', arm);
      if (x64) setLink('[data-dl="mac-x64"]', x64);
      const mac = arm ?? x64;
      metaMac.textContent = mac
        ? `Versi ${mac.release.tag_name.replace(/^v/, '')} · ${mb(mac.asset.size)} · ${day(mac.release.published_at)}`
        : 'File .dmg belum tersedia. Tombol membuka halaman rilis.';
      // Tombol utama hero: Mac diarahkan ke pilihan chip, selain itu langsung installer Windows.
      const heroButton = $('hero-download');
      if (isMac) {
        heroButton.lastChild.textContent = ' Unduh untuk macOS';
        heroButton.href = '#unduh';
      } else if (win) {
        heroButton.href = win.asset.browser_download_url;
        heroMeta.textContent = `${heroNote} · versi ${win.release.tag_name.replace(/^v/, '')}, ${mb(win.asset.size)}`;
      }
    })
    .catch(() => {
      for (const meta of [metaWin, metaMac]) {
        meta.textContent = 'Versi terbaru tidak bisa diperiksa sekarang. Tombol membuka halaman rilis di GitHub.';
        meta.classList.add('error');
      }
    });

  // ---------- Muncul saat di-scroll ----------
  const items = document.querySelectorAll('[data-reveal], #compare');
  if (reduce || !('IntersectionObserver' in window)) {
    items.forEach((el) => el.classList.add('in'));
  } else {
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (!e.isIntersecting) continue;
          e.target.classList.add('in');
          io.unobserve(e.target);
        }
      },
      { rootMargin: '0px 0px -8% 0px' },
    );
    items.forEach((el) => io.observe(el));
  }

  // ---------- Sholat: pilih negara, kartu adzan ikut berganti ----------
  const flags = document.querySelectorAll('.pr-flag');
  for (const flag of flags) {
    flag.addEventListener('click', () => {
      for (const f of flags) {
        f.classList.toggle('on', f === flag);
        f.setAttribute('aria-pressed', String(f === flag));
      }
      $('pr-city').textContent = flag.dataset.city;
      $('pr-time').textContent = flag.dataset.time;
      $('pr-method').textContent = flag.dataset.method;
    });
  }
})();
