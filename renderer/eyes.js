// Zeno versi island: sepasang mata robot menyala (pengganti badan penuh di kapsul, panel, sampul musik,
// dan kartu peek). Ciri Zeno: mata kotak membulat (squircle) yang melebar dengan gradasi lembut,
// bukan oval tegak polos. Bentuk berganti halus lewat properti CSS `d` (Chromium/WebView2), warna
// ikut suasana (eyes.css). Antarmuka sama dengan createBuddy() di buddy.js.
(() => {
  const NS = 'http://www.w3.org/2000/svg';
  const LEFT = 33;
  const RIGHT = 67;
  const MID = 50;
  let uid = 0;

  // Semua bentuk memakai struktur path yang sama (M + 4 kurva kubik + Z) supaya bisa dianimasikan.
  // k = panjang pegangan kurva: 0,55 = elips, mendekati 1 = kotak membulat.
  function blob(cx, cy, rx, ry, k = 0.55) {
    const p = (x, y) => `${x.toFixed(2)} ${y.toFixed(2)}`;
    return (
      `M ${p(cx, cy - ry)} ` +
      `C ${p(cx + k * rx, cy - ry)} ${p(cx + rx, cy - k * ry)} ${p(cx + rx, cy)} ` +
      `C ${p(cx + rx, cy + k * ry)} ${p(cx + k * rx, cy + ry)} ${p(cx, cy + ry)} ` +
      `C ${p(cx - k * rx, cy + ry)} ${p(cx - rx, cy + k * ry)} ${p(cx - rx, cy)} ` +
      `C ${p(cx - rx, cy - k * ry)} ${p(cx - k * rx, cy - ry)} ${p(cx, cy - ry)} Z`
    );
  }

  // Lengkung "^" (tersenyum): tebal di tengah, ujung turun. up = false untuk lengkung terbalik (sedih).
  function arc(cx, cy, rx, up = true) {
    const s = up ? 1 : -1;
    const p = (x, y) => `${x.toFixed(2)} ${(cy + s * (y - cy)).toFixed(2)}`;
    return (
      `M ${p(cx, cy - 7)} ` +
      `C ${p(cx + 0.7 * rx, cy - 7)} ${p(cx + rx, cy - 1)} ${p(cx + rx, cy + 4)} ` +
      `C ${p(cx + 0.72 * rx, cy + 2.6)} ${p(cx + 0.36 * rx, cy - 1.4)} ${p(cx, cy - 1.4)} ` +
      `C ${p(cx - 0.36 * rx, cy - 1.4)} ${p(cx - 0.72 * rx, cy + 2.6)} ${p(cx - rx, cy + 4)} ` +
      `C ${p(cx - rx, cy - 1)} ${p(cx - 0.7 * rx, cy - 7)} ${p(cx, cy - 7)} Z`
    );
  }

  const SHAPES = {
    open: (cx) => blob(cx, MID, 10, 8.5, 0.86),
    wide: (cx) => blob(cx, MID, 11, 11, 0.8),
    narrow: (cx) => blob(cx, MID + 2, 10.5, 4, 0.9),
    closed: (cx) => blob(cx, MID + 3, 10.5, 1.6, 0.6),
    happy: (cx) => arc(cx, MID + 1, 10.5, true),
    sad: (cx) => arc(cx, MID + 2, 10, false),
    small: (cx) => blob(cx, MID, 6.5, 6, 0.8),
  };

  // Ekspresi: [mata kiri, mata kanan], kemiringan (derajat, + = sisi dalam turun / marah), warna.
  // Warna: white (normal), blue (musik/kerja/dengar), green (senang/berhasil), amber (peringatan),
  // red (baterai lemah/marah), pink (sayang).
  const MOODS = {
    idle: [['open', 'open'], 0, 'white'],
    happy: [['happy', 'happy'], 0, 'white'],
    laugh: [['happy', 'happy'], 0, 'green'],
    love: [['happy', 'happy'], 0, 'pink'],
    kiss: [['closed', 'happy'], 0, 'pink'],
    shy: [['happy', 'happy'], 0, 'pink'],
    wink: [['open', 'happy'], 0, 'white'],
    surprised: [['wide', 'wide'], 0, 'white'],
    alarm: [['wide', 'wide'], 0, 'amber'],
    confused: [['open', 'small'], 0, 'white'],
    smug: [['narrow', 'narrow'], -6, 'white'],
    mischief: [['narrow', 'happy'], -6, 'white'],
    annoyed: [['narrow', 'narrow'], 8, 'amber'],
    angry: [['narrow', 'narrow'], 16, 'red'],
    sulk: [['narrow', 'narrow'], -14, 'white'],
    pout: [['open', 'open'], -12, 'white'],
    cry: [['sad', 'sad'], 0, 'blue'],
    sleep: [['closed', 'closed'], 0, 'white'],
    yawn: [['closed', 'closed'], 0, 'white'],
    stretch: [['happy', 'happy'], 0, 'green'],
    purr: [['happy', 'happy'], 0, 'white'],
    music: [['happy', 'happy'], 0, 'blue'],
    listen: [['open', 'open'], 0, 'blue'],
    hear: [['wide', 'wide'], 0, 'blue'],
    think: [['narrow', 'open'], 0, 'blue'],
    focus: [['narrow', 'narrow'], 0, 'blue'],
    work: [['narrow', 'narrow'], 0, 'blue'],
    typing: [['narrow', 'narrow'], 0, 'blue'],
    clock: [['open', 'open'], 0, 'white'],
    greet: [['happy', 'open'], 0, 'white'],
    starstruck: [['wide', 'wide'], 0, 'green'],
    lowbat: [['narrow', 'narrow'], -8, 'red'],
    charging: [['happy', 'happy'], 0, 'green'],
    unplug: [['open', 'open'], 0, 'amber'],
    paired: [['happy', 'happy'], 0, 'blue'],
    hungry: [['sad', 'sad'], 0, 'amber'],
    eat: [['happy', 'happy'], 0, 'green'],
    dizzy: [['small', 'small'], 0, 'amber'],
    tickle: [['happy', 'happy'], 0, 'pink'],
    squish: [['closed', 'closed'], 0, 'white'],
    boop: [['closed', 'closed'], 0, 'pink'],
  };

  // Ke mana mata melirik untuk ekspresi tertentu (bila look() tidak sedang dipakai kursor).
  const GAZE = { typing: [0, 5], work: [0, 4], think: [4, -4], sulk: [-5, 2], shy: [-4, 3] };

  function el(tag, attrs, parent) {
    const node = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, v);
    if (parent) parent.append(node);
    return node;
  }

  function createEyes() {
    const svg = el('svg', { viewBox: '0 0 100 100', class: 'buddy eyes', 'aria-hidden': 'true' });
    // Gradasi lembut: putih di atas, warna suasana di bawah (warnanya dari CSS, lihat eyes.css).
    const id = `zeno-eye-${++uid}`;
    const defs = el('defs', {}, svg);
    const grad = el('linearGradient', { id, x1: '0', y1: '0', x2: '0', y2: '1' }, defs);
    el('stop', { offset: '0.15', class: 'eye-top' }, grad);
    el('stop', { offset: '1', class: 'eye-bottom' }, grad);
    const gaze = el('g', { class: 'eyes-gaze' }, svg);
    const blink = el('g', { class: 'eyes-blink' }, gaze);
    const left = el('path', { class: 'eye eye-left', fill: `url(#${id})` }, blink);
    const right = el('path', { class: 'eye eye-right', fill: `url(#${id})` }, blink);
    let mood = 'idle';
    let lookX = 0;
    let lookY = 0;
    let holding = false;

    function apply() {
      const [[a, b], tilt, color] = MOODS[holding ? 'squish' : mood] ?? MOODS.idle;
      left.style.d = `path("${SHAPES[a](LEFT)}")`;
      right.style.d = `path("${SHAPES[b](RIGHT)}")`;
      left.style.rotate = `${tilt}deg`;
      right.style.rotate = `${-tilt}deg`;
      svg.dataset.color = color;
      svg.dataset.mood = mood;
      const [gx, gy] = GAZE[mood] ?? [0, 0];
      gaze.style.translate = `${(lookX || gx).toFixed(2)}px ${(lookY || gy).toFixed(2)}px`;
    }

    // Kedip acak tiap 2,5–6 dtk (hanya saat mata terbuka).
    let blinkTimer = null;
    function scheduleBlink() {
      clearTimeout(blinkTimer);
      blinkTimer = setTimeout(() => {
        const [[a]] = MOODS[mood] ?? MOODS.idle;
        if (!document.hidden && (a === 'open' || a === 'wide' || a === 'small')) {
          blink.classList.remove('blinking');
          void blink.getBBox();
          blink.classList.add('blinking');
        }
        scheduleBlink();
      }, 2500 + Math.random() * 3500);
    }
    blink.addEventListener('animationend', () => blink.classList.remove('blinking'));
    scheduleBlink();

    function setMood(next) {
      if (!MOODS[next]) next = 'idle';
      if (next === mood) return;
      mood = next;
      apply();
    }

    // x, y dalam -1..1 (sama dengan buddy.look): mata bergeser sedikit ke arah kursor.
    function look(x, y) {
      lookX = Math.max(-1, Math.min(1, x || 0)) * 6;
      lookY = Math.max(-1, Math.min(1, y || 0)) * 4;
      apply();
    }

    function bump(name, ms) {
      svg.classList.remove(name);
      void svg.getBBox();
      svg.classList.add(name);
      setTimeout(() => svg.classList.remove(name), ms);
    }

    const jump = () => bump('eyes-hop', 520);
    const morph = () => bump('eyes-morph', 700);
    // 'spin' = mata berputar (pusing senang), 'pat' = dielus (tersenyum).
    function play(name) {
      if (name === 'spin') bump('eyes-roll', 900);
      else if (name === 'pat') {
        const before = mood;
        setMood('purr');
        setTimeout(() => mood === 'purr' && setMood(before), 900);
      } else jump();
    }

    function hold(on) {
      holding = Boolean(on);
      apply();
    }

    apply();
    // Kostum, galon air, dan layar hanya ada di Zeno badan penuh.
    const none = () => {};
    return { el: svg, setMood, setCostume: none, setWater: none, setDisplay: none, look, jump, morph, play, hold, get mood() { return mood; }, get shape() { return 'eyes'; } };
  }

  window.createEyes = createEyes;
})();
