'use strict';

// Section chat (Tanya Zeno), lihat renderer/DESIGN.md. Menggambar kartu atas & percakapan di detail untuk
// renderChatCard / renderChatLog di app.js. State dari app.js: chatState, pendingFiles, pendingMsg, chatError.

// Saran cepat: label pendek di kartu, kalimat lengkap yang dikirim (atau pemilih file).
const ZC_SUGGESTIONS = [
  { label: 'Ingatkan minum', text: 'Ingatkan aku minum air 30 menit lagi' },
  { label: 'Jadwal hari ini', text: 'Apa jadwalku hari ini?' },
  { label: 'Jelaskan file', text: 'Jelaskan file yang kulampirkan', file: true },
];

let zcFocus = false; // kolom tanya sedang difokus
let zcShown = 0; // jumlah gelembung yang sudah tampil (hanya gelembung baru yang dianimasikan)

function zcState() {
  if (!chatState.ready) return 'setup';
  if (chatState.busy) return 'busy';
  if (chatError) return 'error';
  if (pendingFiles.length) return 'files';
  return 'idle';
}

function zcAsk(item) {
  if (item.file) $('chat-file').click();
  else chatSend(item.text);
}

function zcDots() {
  const dots = document.createElement('span');
  dots.className = 'zc-dots';
  dots.setAttribute('aria-hidden', 'true');
  dots.append(...[0, 1, 2].map(() => document.createElement('i')));
  return dots;
}

function zcRemoveFile(index) {
  pendingFiles.splice(index, 1);
  renderChat();
}

// ---------- Kartu atas ----------

function zcRenderCard() {
  const state = zcState();
  $('zc').dataset.state = state;

  const last = $('chat-last');
  last.replaceChildren();
  last.title = '';
  if (state === 'setup') last.append('Zeno belum terhubung ke AI. Atur dulu di Pengaturan.');
  else if (state === 'busy') last.append('Zeno sedang berpikir', zcDots());
  else if (state === 'error') last.append(chatError);
  else if (state === 'files') last.append(`${pendingFiles.length} file siap. Tulis pertanyaan, atau langsung kirim.`);
  else {
    const answer = [...chatState.messages].reverse().find((m) => m.role === 'assistant');
    const text = answer ? plainText(answer.text).replace(/\s+/g, ' ').trim() : 'Tanya apa saja, atau seret file ke sini supaya dilahap Zeno.';
    last.append(text);
    // Jawaban terakhir terpotong satu baris: teks utuh di tooltip, klik kartu = buka percakapan.
    if (answer) last.title = text;
  }

  const files = $('chat-files');
  files.hidden = state !== 'files';
  files.replaceChildren(...pendingFiles.map((f, i) => fileChip(f, () => zcRemoveFile(i))));

  const chips = $('zc-chips');
  chips.hidden = state === 'files';
  chips.replaceChildren();
  if (state === 'setup') {
    chips.append(actionChip('Buka Pengaturan Chat', () => window.kapsul.openSettings('chat'), { primary: true }));
  } else if (state === 'busy') {
    // Saat menunggu: pertanyaan yang sedang dijawab, supaya jelas apa yang diproses.
    const asked = pendingMsg?.text ?? [...chatState.messages].reverse().find((m) => m.role === 'user')?.text;
    if (asked) {
      const q = document.createElement('span');
      q.className = 'zc-asked';
      q.textContent = `“${asked}”`;
      chips.append(q);
    }
  } else {
    for (const item of ZC_SUGGESTIONS) {
      const chip = actionChip(item.label, () => zcAsk(item), { title: item.text });
      chip.classList.add('zc-chip');
      chips.append(chip);
    }
  }

  $('chat-send').disabled = state === 'busy';
  zcSyncInput();
}

// Siap kirim (ada teks atau file): tombol kirim menyala.
function zcSyncInput() {
  const ready = $('chat-input').value.trim().length > 0 || pendingFiles.length > 0;
  $('chat-form').classList.toggle('has-text', ready && !chatState.busy);
}

// ---------- Percakapan (detail) ----------

function zcEmpty(title, text) {
  const box = document.createElement('div');
  box.className = 'zc-empty';
  const b = document.createElement('b');
  b.textContent = title;
  const p = document.createElement('p');
  p.textContent = text;
  box.append(b, p);
  return box;
}

function zcBubble(m, isNew) {
  const bubble = document.createElement('div');
  bubble.className = `msg ${m.role === 'user' ? 'user' : 'zeno'}${isNew ? ' enter' : ''}`;
  if (m.files?.length) {
    const files = document.createElement('div');
    files.className = 'msg-files';
    files.append(...m.files.map((f) => fileChip(f)));
    bubble.append(files);
  }
  // Aksi yang dijalankan Zeno untuk pesan ini (pengingat, timer, buka aplikasi, …).
  if (m.actions?.length) {
    const list = document.createElement('ul');
    list.className = 'msg-actions';
    for (const a of m.actions) {
      const li = document.createElement('li');
      li.className = a.ok ? 'ok' : 'fail';
      li.innerHTML = a.ok
        ? '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 8.5 6.5 11.5 12.5 4.5" /></svg>'
        : '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4.5 4.5l7 7M11.5 4.5l-7 7" /></svg>';
      const label = document.createElement('span');
      label.textContent = a.label;
      li.append(label);
      list.append(li);
    }
    bubble.append(list);
  }
  const text = document.createElement('div');
  text.className = 'msg-text';
  if (m.role === 'user') text.textContent = m.text;
  else richText(text, m.text);
  bubble.append(text);
  return bubble;
}

function zcRenderTray() {
  const tray = $('zc-tray');
  tray.hidden = !pendingFiles.length || !chatState.ready;
  tray.replaceChildren();
  if (tray.hidden) return;
  const label = document.createElement('span');
  label.className = 'zc-tray-label';
  label.textContent = 'Ikut pertanyaan berikutnya';
  tray.append(label);
  const row = document.createElement('div');
  row.className = 'zc-tray-row';
  for (const [i, f] of pendingFiles.entries()) {
    if (f.kind === 'image' && f.data) {
      // Pratinjau lewat data URL (CSP island mengizinkan gambar data:).
      const thumb = document.createElement('span');
      thumb.className = 'zc-thumb';
      const img = document.createElement('img');
      img.alt = f.name;
      img.src = `data:${f.mime};base64,${f.data}`;
      const x = document.createElement('button');
      x.type = 'button';
      x.title = `Batalkan ${f.name}`;
      x.setAttribute('aria-label', `Batalkan ${f.name}`);
      x.textContent = '×';
      x.addEventListener('click', () => zcRemoveFile(i));
      thumb.append(img, x);
      row.append(thumb);
    } else row.append(fileChip(f, () => zcRemoveFile(i)));
  }
  tray.append(row);
}

function zcRenderLog() {
  $('chat-head').textContent = chatState.ready ? chatState.provider : '';
  $('chat-head').hidden = !chatState.ready;
  $('chat-new').hidden = !chatState.ready || (!chatState.messages.length && !chatError);
  zcRenderTray();

  const log = $('chat-log');
  const before = log.childElementCount;
  log.replaceChildren();
  if (!chatState.ready) {
    zcShown = 0;
    const box = zcEmpty('Zeno belum punya otak AI', 'Pilih Claude, ChatGPT, atau Gemini di Pengaturan › Chat, lalu tempel API key-mu.');
    box.append(actionChip('Buka Pengaturan Chat', () => window.kapsul.openSettings('chat'), { primary: true }));
    log.append(box);
    return;
  }
  const messages = [...chatState.messages, ...(pendingMsg ? [pendingMsg] : [])];
  if (messages.length < zcShown) zcShown = 0; // obrolan baru
  if (!messages.length && !chatState.busy) {
    const box = zcEmpty('Mulai obrolan', 'Tanya apa saja, atau lampirkan gambar, PDF, dan file teks. Coba salah satu:');
    const list = document.createElement('div');
    list.className = 'zc-suggest';
    for (const item of ZC_SUGGESTIONS) {
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = item.text;
      b.addEventListener('click', () => zcAsk(item));
      list.append(b);
    }
    box.append(list);
    log.append(box);
  }
  for (const [i, m] of messages.entries()) log.append(zcBubble(m, i >= zcShown));
  const grew = messages.length > zcShown;
  zcShown = messages.length;

  if (chatState.busy) {
    const typing = document.createElement('div');
    typing.className = 'msg zeno typing-bubble';
    typing.setAttribute('role', 'status');
    typing.setAttribute('aria-label', 'Zeno sedang berpikir');
    const label = document.createElement('span');
    label.textContent = 'Zeno berpikir';
    typing.append(zcDots(), label);
    log.append(typing);
  }
  if (chatError) {
    const err = document.createElement('div');
    err.className = 'msg zeno error enter';
    err.setAttribute('role', 'alert');
    err.textContent = chatError;
    log.append(err);
  }
  // Isi baru: gulir halus ke bawah; render ulang biasa: langsung (tanpa gerak yang tidak perlu).
  log.scrollTo({ top: log.scrollHeight, behavior: grew || log.childElementCount !== before ? 'smooth' : 'auto' });
}

// ---------- Mata & kolom tanya ----------

function zcMood() {
  if (!zcFocus) return 'happy';
  return $('chat-input').value.trim() ? 'typing' : 'listen';
}

function zcEyes() {
  if (inSection('chat')) renderBuddy();
}

$('chat-input').addEventListener('focus', () => {
  zcFocus = true;
  zcEyes();
});
$('chat-input').addEventListener('blur', () => {
  zcFocus = false;
  zcEyes();
});
$('chat-input').addEventListener('input', () => {
  zcSyncInput();
  zcEyes();
});

window.zenoChat = { renderCard: zcRenderCard, renderLog: zcRenderLog, mood: zcMood };
renderChat();
