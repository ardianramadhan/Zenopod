// Perintah suara offline (whisper) + suara Zeno (TTS). main.js: Perintah suara; lib/voice.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Voice;

impl Feature for Voice {
    fn name(&self) -> &'static str {
        "voice"
    }
}

// Ucapkan teks dengan suara Zeno (bila suara aktif).
pub fn speak(_app: &AppHandle, _text: &str) {}

// Tampilkan jawaban atas ucapan pengguna (kartu + suara).
pub fn reply(_app: &AppHandle, _heard: &str, _answer: &str, _mood: &str) {}
