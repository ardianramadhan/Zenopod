// Landing page Zenopod: Zeno hidup (pakai maskot asli dari aplikasi, docs/zeno/buddy.js),
// island yang bisa dipilih keadaannya, tema terang/gelap, unduhan langsung dari rilis terbaru,
// dan animasi muncul saat di-scroll.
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

  // ---------- Zeno di hero ----------
  const hero = window.createBuddy();
  $('hero-zeno').append(hero.el);
  hero.setMood('greet');

  const REACTIONS = [
    ['laugh', 'Hehe, geli!'],
    ['starstruck', 'Wah, halo!'],
    ['wink', 'Hai kamu!'],
    ['love', 'Aku suka kamu'],
    ['surprised', 'Eh, kaget!'],
    ['smug', 'Keren, kan?'],
  ];
  let reactTimer = null;
  let sleeping = false;
  let lastMove = Date.now();
  const hint = $('hero-hint');

  function react(mood, text, ms = 1800) {
    clearTimeout(reactTimer);
    hero.setMood(mood);
    hero.jump();
    if (text) hint.textContent = text;
    reactTimer = setTimeout(() => {
      hero.setMood('happy');
      hint.textContent = 'Klik Zeno, atau diamkan kursormu.';
    }, ms);
  }

  $('hero-zeno').addEventListener('click', () => {
    const [mood, text] = REACTIONS[Math.floor(Math.random() * REACTIONS.length)];
    if (Math.random() < 0.3) hero.play('spin');
    react(mood, text);
  });
  $('hero-zeno').addEventListener('mouseenter', () => !sleeping && react('love', 'Dielus, senangnya', 1200));

  // Mata mengikuti kursor; diam 12 detik = tidur, bergerak lagi = bangun sambil menguap.
  window.addEventListener('pointermove', (event) => {
    lastMove = Date.now();
    if (sleeping) {
      sleeping = false;
      react('yawn', 'Hoaam, aku bangun!', 1400);
    }
    if (reduce) return;
    const r = hero.el.getBoundingClientRect();
    const dx = (event.clientX - (r.left + r.width / 2)) / (window.innerWidth / 2);
    const dy = (event.clientY - (r.top + r.height / 2)) / (window.innerHeight / 2);
    hero.look(Math.max(-1, Math.min(1, dx)), Math.max(-1, Math.min(1, dy)));
  }, { passive: true });
  setInterval(() => {
    if (!sleeping && Date.now() - lastMove > 12000) {
      sleeping = true;
      clearTimeout(reactTimer);
      hero.setMood('sleep');
      hint.textContent = 'Zzz… gerakkan kursor untuk membangunkan Zeno.';
    }
  }, 1000);
  setTimeout(() => !sleeping && hero.setMood('happy'), 2200);

  // ---------- Island hero: diam, jam, musik, Claude (berganti sendiri sampai dipilih lewat tombol) ----------
  const pills = [...document.querySelectorAll('.island img')];
  const pillTabs = [...document.querySelectorAll('.island-tabs button')];
  const pillMoods = ['happy', 'smug', 'music', 'work'];
  let pillIndex = 0;
  let pillPicked = false;
  function showPill(index) {
    pills[pillIndex].classList.remove('on');
    pillIndex = index;
    pills[pillIndex].classList.add('on');
    pillTabs.forEach((tab, i) => tab.setAttribute('aria-pressed', String(i === index)));
    // Zeno ikut menyesuaikan dengan isi kapsul (kecuali sedang bereaksi atau tidur).
    if (!sleeping && !document.querySelector('#hero-zeno .buddy.jump')) hero.setMood(pillMoods[pillIndex]);
  }
  pillTabs.forEach((tab, i) =>
    tab.addEventListener('click', () => {
      pillPicked = true;
      showPill(i);
      hero.jump();
    }),
  );
  if (!reduce) {
    setInterval(() => {
      if (document.hidden || pillPicked) return;
      showPill((pillIndex + 1) % pills.length);
    }, 3200);
  }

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
        heroButton.textContent = 'Unduh untuk macOS';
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

  // ---------- Kenalan dengan Zeno: coba ekspresi & kostum ----------
  const play = window.createBuddy();
  $('play-zeno').append(play.el);
  play.setMood('happy');

  const MOODS = [
    ['happy', 'Senang'], ['laugh', 'Tertawa'], ['wink', 'Kedip'], ['starstruck', 'Kagum'],
    ['love', 'Jatuh cinta'], ['surprised', 'Kaget'], ['think', 'Berpikir'], ['work', 'Bekerja'],
    ['music', 'Musik'], ['focus', 'Fokus'], ['sleep', 'Tidur'], ['angry', 'Marah'],
  ];
  const COSTUMES = [
    [null, 'Tanpa'], ['peci', 'Peci'], ['merahputih', 'Merah putih'], ['party', 'Pesta'], ['sunglasses', 'Kacamata'],
    ['ninja', 'Ninja'], ['tentara', 'Tentara'], ['natal', 'Natal'], ['koki', 'Koki'], ['wisuda', 'Wisuda'],
    ['proyek', 'Proyek'], ['polisi', 'Polisi'], ['dokter', 'Dokter'], ['pilot', 'Pilot'], ['pemadam', 'Pemadam'],
    ['lebaran', 'Lebaran'], ['umbrella', 'Payung'],
  ];

  function chips(box, list, current, onPick) {
    for (const [value, label] of list) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'chip';
      b.textContent = label;
      b.setAttribute('aria-pressed', String(value === current));
      b.addEventListener('click', () => {
        for (const other of box.children) other.setAttribute('aria-pressed', 'false');
        b.setAttribute('aria-pressed', 'true');
        onPick(value);
        play.jump();
      });
      box.append(b);
    }
  }
  chips($('mood-chips'), MOODS, 'happy', (mood) => play.setMood(mood));
  chips($('costume-chips'), COSTUMES, null, (costume) => play.setCostume(costume));

  // ---------- Zeno kecil di footer ----------
  const foot = window.createBuddy();
  $('foot-zeno').append(foot.el);
  foot.setMood('work');

  // ---------- Muncul saat di-scroll ----------
  const items = document.querySelectorAll('[data-reveal], #compare');
  if (reduce || !('IntersectionObserver' in window)) {
    items.forEach((el) => el.classList.add('in'));
  } else {
    const io = new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        e.target.classList.add('in');
        io.unobserve(e.target);
      }
    }, { rootMargin: '0px 0px -8% 0px' });
    items.forEach((el) => io.observe(el));
  }

  // ---------- Sholat: pilih negara, kartu adzan ikut berganti (jam Maghrib asli 27 Okt 2026) ----------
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
