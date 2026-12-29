# Desain island Zenopod

Panduan untuk delapan section island (renderer/index.html, app.js, sections/*). Arah dari pemilik: biru
Zenopod + abu, elegan, kompak, profesional, tenang. Maskot di island adalah sepasang mata robot
(`createEyes()` di eyes.js), bukan Zeno badan penuh.

Dibaca sebagai: island desktop (Dynamic Island) untuk pengguna Windows yang bekerja seharian, gaya gelap
monokrom biru, dial ENERGY 2 / RHYTHM 2 / MOTION 2.

## Bentuk island

- Lebar jendela 580 px. Kapsul tertutup 236 × 40.
- **Terbuka (kartu atas saja)**: 580 × 152. Isi section berada di `.media .page.section` (kartu atas).
- **Detail**: 580 × 468: baris tab, kartu atas, lalu panel bawah (`.deck-track > .pane.section-pane`).
- Tiap section = kartu atas + panel detail, keduanya bergeser bersama saat pindah section.

## Aturan

1. **Tidak ada geser di dalam section.** Section sendiri yang digeser; di dalamnya tidak boleh ada carousel,
   strip yang bisa digeser ke samping, atau panah kiri/kanan. Panel detail hanya boleh gulir vertikal.
   Pilihan di dalam section memakai segmen/tab kecil yang diklik, bukan digeser.
2. **Data nyata saja.** Semua isi dari state yang sudah ada (event `kapsul:*`). Tidak ada angka atau isi contoh
   di tampilan. Keadaan kosong menyebut sebabnya dan satu aksi berikutnya.
3. **Setiap tombol berfungsi** lewat API `window.kapsul.*` yang sudah ada. Tidak ada tombol hiasan.
4. **Pencarian global tetap ada** (kolom cari + Alt+Shift+X di Beranda).

## Token

| Token | Nilai | Pakai untuk |
|---|---|---|
| island | `#000` | latar island (sudah dari style.css) |
| surface | `#151518` | kartu |
| surface-2 | `#1b1b1f` | kartu hover / isian |
| line | `rgba(255,255,255,0.07)` | garis tipis kartu (inset 1px) |
| text | `#f4f4f5` | teks utama |
| muted | `#a1a1aa` | teks kedua (kontras ≥ 4.5:1 di surface) |
| accent | `#3987e5` | satu aksen: tombol utama, progres, keadaan aktif |
| accent-text | `#7cb4f5` | teks/ikon aksen di latar gelap |
| ok / warn / bad | `#34c759` / `#ffb340` / `#ff453a` | status saja, jangan hiasan |

- Radius: kartu 18 px, elemen dalam 12 px, chip/toggle boleh bulat penuh. Jangan semua bulat penuh.
- Bayangan: tidak ada bayangan besar; kedalaman dari surface + garis tipis.
- Gradasi hanya untuk satu titik fokus per section (mis. kartu cuaca), bukan latar umum.

## Tipografi

Huruf sistem (Segoe UI Variable, sama dengan aplikasi).

- Angka besar 28–34 px tebal, `font-variant-numeric: tabular-nums`.
- Judul kartu 14–16 px tebal.
- Isi 12.5–13 px.
- Label 11 px muted. Tanpa label huruf kapital berjarak lebar sebagai hiasan.

## Gerak

- 150–350 ms, ease-out, dengan tujuan jelas: masuk/keluar, berganti keadaan, umpan balik klik.
- Loop tanpa henti hanya untuk keadaan yang memang sedang berlangsung (musik diputar, fokus berjalan, Zeno
  berpikir). Selain itu diam.
- Semua animasi dimatikan di `@media (prefers-reduced-motion: reduce)`.

## Aksesibilitas

- Tombol bisa dicapai Tab, `:focus-visible` terlihat, `aria-label` untuk tombol ikon.
- Target klik minimal 28 px (island dipakai dengan mouse), aksi utama 32 px ke atas.

## File

- Gaya tiap section di `renderer/sections/<id>.css`, JavaScript tambahan di `renderer/sections/<id>.js`
  (dimuat setelah app.js, bisa memakai fungsi & state app.js).
- Section: `home`, `media`, `focus`, `agenda`, `shelf`, `vault`, `chat`, `inbox`.
- Cek tampilan dengan `node tools/island-preview/preview.js --section <id> [--detail]`.
