'use strict';

// Dibuat otomatis oleh scripts/build-tauri-bridge.js dari preload*.js — jangan diubah manual.
// Di Zenopod versi Rust (Tauri), API window.kapsul / window.settings / window.snip dibuat di sini dan
// meneruskan pesan ke src-tauri. Di Electron, preload sudah menyediakannya, jadi file ini tidak berbuat apa-apa.
(() => {
  const T = window.__TAURI__;
  if (!T || window.kapsul || window.settings) return;
  // listen() di Tauri async: sinyal "siap" (*:ready) ditahan sampai semua listener terpasang, supaya keadaan
  // awal yang dikirim Rust saat itu (mis. jadwal sholat) tidak lewat sebelum ada yang mendengar.
  const listening = [];
  const send = (channel, ...args) => {
    const go = () => T.core.invoke('ipc_send', { channel, args }).catch((error) => console.warn(channel, error));
    if (!channel.endsWith(':ready')) return go();
    // Skrip yang dimuat setelahnya (renderer/sections/*.js) ikut ditunggu: tunggu halaman selesai diurai dulu.
    const parsed = document.readyState === 'loading' ? new Promise((r) => document.addEventListener('DOMContentLoaded', r, { once: true })) : Promise.resolve();
    parsed.then(() => Promise.allSettled(listening)).then(go);
  };
  const invoke = (channel, ...args) => T.core.invoke('ipc_invoke', { channel, args });
  const on = (channel) => (callback) => {
    listening.push(T.event.listen(channel, (event) => callback(event.payload)));
  };
  const shelfAdd = (items) => {
    const files = items.filter((item) => item instanceof File);
    if (files.length) window.chrome.webview.postMessageWithAdditionalObjects('zenopod:shelf-add', files);
    const paths = items.filter((item) => typeof item === 'string');
    if (paths.length) send('kapsul:shelf-add', paths);
  };
  const toBase64 = (buffer) => {
    const bytes = new Uint8Array(buffer);
    let text = '';
    for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(text);
  };

  window.kapsul = {
  ready: () => send('kapsul:ready'),
  expand: (next, focus = false) => send('kapsul:expand', next, focus),
  pin: (on) => send('kapsul:pin', on),
  // Kapsul lirik: lebar jendela yang dibutuhkan baris lirik (versi Rust saja; Electron mengabaikannya).
  pillWidth: (width) => send('kapsul:pill-width', width),
  onPinned: on('kapsul:pinned'),
  launch: (index) => send('kapsul:launch', index),
  media: (command) => send('kapsul:media', command),
  seek: (ms) => send('kapsul:seek', ms),
  openSettings: (section) => send('kapsul:settings', section),
  setPosition: (position) => send('kapsul:position', position),
  dragStart: () => send('kapsul:drag-start'),
  dragMove: (dx, dy) => send('kapsul:drag-move', dx, dy),
  dragEnd: () => send('kapsul:drag-end'),
  power: (action) => send('kapsul:power', action),
  installedApps: () => invoke('kapsul:installed'),
  launchInstalled: (key) => send('kapsul:launch-installed', key),
  openNotification: (id) => send('kapsul:notif-open', id),
  dismissNotification: (id) => send('kapsul:notif-dismiss', id),
  clearNotifications: () => send('kapsul:notif-clear'),
  peekAction: (id, action) => send('kapsul:peek-action', id, action),
  peekClick: (id) => send('kapsul:peek-click', id),
  focus: (action, minutes) => send('kapsul:focus', action, minutes),
  onFocus: on('kapsul:focus'),
  clip: (action, id) => send('kapsul:clip', action, id),
  todo: (action, payload) => send('kapsul:todo', action, payload),
  onClips: on('kapsul:clips'),
  devOpen: (kind, index) => send('kapsul:dev-open', kind, index),
  devRefresh: () => send('kapsul:dev-refresh'),
  onDev: on('kapsul:dev'),
  battery: (state) => send('kapsul:battery', state),
  onWeather: on('kapsul:weather'),
  onCostume: on('kapsul:costume'),
  sendAudio: (wav, mode) => invoke('kapsul:audio', toBase64(wav), mode),
  chatSend: (text, files, options) => invoke('kapsul:chat-send', text, files, options),
  chatReset: () => send('kapsul:chat-reset'),
  onChat: on('kapsul:chat'),
  onListen: on('kapsul:listen'),
  onSpeech: on('kapsul:speech'),
  onTodos: on('kapsul:todos'),
  onStats: on('kapsul:stats'),
  ask: (question) => invoke('kapsul:ask', question),
  quickSet: (what, value) => send('kapsul:quick-set', what, value),
  onQuickState: on('kapsul:quick-state'),
  onTyping: on('kapsul:typing'),
  onLocks: on('kapsul:locks'),
  pet: (action, food) => send('kapsul:pet', action, food),
  drink: () => send('kapsul:drink'),
  ytInfo: (id) => invoke('kapsul:yt-info', id),
  ytOpen: (id, seconds) => send('kapsul:yt-open', id, seconds),
  theater: (on) => send('kapsul:theater', on),
  theaterResize: (phase, dx) => send('kapsul:theater-resize', phase, dx),
  theaterMove: (phase, dx, dy, moved) => send('kapsul:theater-move', phase, dx, dy, moved),
  onTheater: on('kapsul:theater'),
  onPrayer: on('kapsul:prayer'),
  onNet: on('kapsul:net'),
  onPresenting: on('kapsul:presenting'),
  onGaming: on('kapsul:gaming'),
  // Panggilan "Ok Zeno": teks jawaban (segera) lalu suaranya (WAV) untuk diputar dengan efek robot.
  onWake: on('kapsul:wake'),
  onWakeReply: on('kapsul:wake-reply'),
  // Perintah suara gagal dipahami: island mendengarkan lagi supaya bisa diulang.
  onVoiceRetry: on('kapsul:voice-retry'),
  onShelf: on('kapsul:shelf'),
  onVault: on('kapsul:vault'),
  vaultSave: (entry) => invoke('vault:save', entry),
  vaultDelete: (id) => invoke('vault:delete', id),
  vaultReveal: (id, index) => invoke('vault:reveal', id, index),
  vaultCopy: (id, index) => invoke('vault:copy', id, index),
  // Path file yang dilepas ke island (File.path sudah tidak ada sejak Electron 32).
  filePaths: (files) => [...files],
  shelfAdd: (paths) => shelfAdd(paths),
  shelfRemove: (ids) => send('kapsul:shelf-remove', ids),
  shelfClear: () => send('kapsul:shelf-clear'),
  shelfOpen: (id) => send('kapsul:shelf-open', id),
  shelfReveal: (id) => send('kapsul:shelf-reveal', id),
  shelfDrag: (ids) => send('kapsul:shelf-drag', ids),
  waterSettings: (patch) => send('kapsul:water-settings', patch),
  onPetEvent: on('kapsul:pet-event'),
  quick: (query) => invoke('kapsul:quick', query),
  copy: (text) => send('kapsul:copy', text),
  timer: (action, payload) => send('kapsul:timer', action, payload),
  onTimers: on('kapsul:timers'),
  onCalendar: on('kapsul:calendar'),
  meeting: (url) => send('kapsul:meeting', url),
  onSystem: on('kapsul:system'),
  onHabits: on('kapsul:habits'),
  habit: (id, done) => send('kapsul:habit', id, done),
  snip: () => send('kapsul:snip'),
  onState: on('kapsul:state'),
  onMedia: on('kapsul:media'),
  onLyrics: on('kapsul:lyrics'),
  onDevice: on('kapsul:device'),
  onDevices: on('kapsul:devices'),
  onLive: on('kapsul:live'),
  onScreen: on('kapsul:screen'),
  wallpaperAdd: (dataUrl) => invoke('kapsul:wallpaper-add', dataUrl),
  micMute: (muted) => send('kapsul:mic-mute', muted),
  detail: (value) => send('kapsul:detail', Boolean(value)),
  openDrive: (letter) => send('kapsul:drive', 'open', letter),
  ejectDrive: (letter) => send('kapsul:drive', 'eject', letter),
  onIslandPreview: on('kapsul:island-preview'),
  onCursor: on('kapsul:cursor'),
  onExpanded: on('kapsul:expanded'),
  onNotifications: on('kapsul:notifications'),
  onPeek: on('kapsul:peek'),
  onClaude: on('kapsul:claude'),
  onReminders: on('kapsul:reminders'),
  };

  window.settings = {
  get: () => invoke('settings:get'),
  save: (patch) => invoke('settings:save', patch),
  installedApps: () => invoke('settings:installed-apps'),
  hooks: (action) => invoke('settings:hooks', action),
  autostart: (enabled) => invoke('settings:autostart', enabled),
  preview: (kind) => invoke('settings:preview', kind),
  pickFolder: () => invoke('settings:pick-folder'),
  checkUpdate: () => invoke('settings:check-update'),
  chatKey: (key, provider) => invoke('settings:chat-key', key, provider),
  chatTest: () => invoke('settings:chat-test'),
  chatModels: (provider) => invoke('settings:chat-models', provider),
  calendarAdd: (name, url) => invoke('settings:calendar-add', name, url),
  calendarRefresh: () => invoke('settings:calendar-refresh'),
  habitDone: (id, done) => invoke('settings:habit-done', id, done),
  searchCity: (name) => invoke('settings:search-city', name),
  voiceDownload: (what) => invoke('settings:voice-download', what),
  voiceTest: (text) => invoke('settings:voice-test', text),
  onVoiceStatus: (callback) => on('settings:voice-status')(callback),
  wallpapers: () => invoke('kapsul:wallpapers'),
  wallpaperPick: () => invoke('kapsul:wallpaper-pick'),
  wallpaperUse: (id) => invoke('kapsul:wallpaper-use', id),
  wallpaperRemove: (id) => invoke('kapsul:wallpaper-remove', id),
  wallpaperSlideshow: (minutes, shuffle) => invoke('kapsul:wallpaper-slideshow', minutes, shuffle),
  onChanged: (callback) => on('settings:changed')(() => callback()),
  onSection: (callback) => on('settings:section')(callback),
  };

  window.snip = {
  onImage: (callback) => on('snip:image')(callback),
  done: (rect) => send('snip:done', rect),
  };
})();
