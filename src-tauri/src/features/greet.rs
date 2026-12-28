// Sapaan (pagi/siang/ulang tahun/pertama kali). main.js: Sapaan.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Greet;

impl Feature for Greet {
    fn name(&self) -> &'static str {
        "greet"
    }
}

// Sapaan saat aplikasi dibuka / setelah perkenalan pertama.
pub fn greet(_app: &AppHandle) {}
