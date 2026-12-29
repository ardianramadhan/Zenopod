'use strict';

// Section media: Musik & Video dalam satu section (lihat renderer/DESIGN.md). Segmen "Musik | Video" di
// kartu atas memilih isi kartu dan panel detail sekaligus; tidak ada geser di dalam section.
// Memakai state & fungsi app.js: media, yt, placeYouTube, renderIslandLyrics, renderLyrics.

let mediaTab = 'music';

function setMediaTab(tab) {
  mediaTab = tab === 'video' ? 'video' : 'music';
  const video = mediaTab === 'video';
  for (const button of document.querySelectorAll('[data-mx-tab]')) {
    button.setAttribute('aria-selected', String(button.dataset.mxTab === mediaTab));
  }
  $('mx-music').hidden = video;
  $('mx-video').hidden = !video;
  $('mx-pane-music').hidden = video;
  $('mx-pane-video').hidden = !video;
  // Tanpa video, kolom tempel sudah ada di kartu atas; di detail cukup saat video diputar (ganti video).
  $('yt-form').hidden = !yt;
  syncMediaLive();
  // Slot video baru punya ukuran setelah tampil: pindahkan iframe ke sana (atau sembunyikan).
  placeYouTube();
  if (!video) {
    renderIslandLyrics();
    renderLyrics();
  }
}

// Titik kecil di segmen yang tidak dibuka tapi sedang berbunyi (mis. video jalan saat melihat Musik).
function syncMediaLive() {
  $('mx-tab-music').classList.toggle('is-live', mediaTab !== 'music' && Boolean(media.playing));
  $('mx-tab-video').classList.toggle('is-live', mediaTab !== 'video' && Boolean(yt?.playing));
}

for (const button of document.querySelectorAll('[data-mx-tab]')) {
  button.addEventListener('click', () => {
    if (button.dataset.mxTab === mediaTab) return;
    setMediaTab(button.dataset.mxTab);
    sfx('tick');
  });
}

// Video mulai = segmen Video; video ditutup = kembali ke Musik. #yt-mini ditampilkan/disembunyikan oleh
// renderYouTube di app.js, jadi cukup diamati di sini tanpa mengubah alur pemutar.
new MutationObserver(() => setMediaTab($('yt-mini').hidden ? 'music' : 'video')).observe($('yt-mini'), {
  attributes: true,
  attributeFilter: ['hidden'],
});

// Lagu mulai diputar saat tidak ada video: tampilkan Musik.
window.kapsul.onMedia(() => {
  if (media.playing && !yt && mediaTab !== 'music') setMediaTab('music');
  else syncMediaLive();
});

setInterval(() => {
  if (open && inSection('media')) syncMediaLive();
}, 1000);

setMediaTab(yt ? 'video' : 'music');
