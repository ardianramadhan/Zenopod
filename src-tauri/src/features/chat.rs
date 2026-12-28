// Ngobrol dengan Zeno (Claude/ChatGPT/Gemini) + aksi (tool calling). main.js: Ngobrol, Aksi; lib/chat.js, chat-providers.js, zeno-tools.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Chat;

impl Feature for Chat {
    fn name(&self) -> &'static str {
        "chat"
    }
}

// API key penyedia aktif tersedia.
pub fn ready(_app: &AppHandle) -> bool {
    false
}

// Nama pendek penyedia aktif ("Claude", "ChatGPT", "Gemini").
pub fn short_name(_app: &AppHandle) -> String {
    "Claude".into()
}

// Pertanyaan satu kali (dipakai perintah suara sebagai jawaban cadangan). Memblokir thread pemanggil.
pub fn ask(_app: &AppHandle, _question: &str) -> Result<String, String> {
    Err("Chat belum tersedia".into())
}
