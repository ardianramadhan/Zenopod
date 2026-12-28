// Ambil teks dari layar (OCR). main.js: Ambil teks dari layar.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Snip;

impl Feature for Snip {
    fn name(&self) -> &'static str {
        "snip"
    }
}

pub fn start_snip(_app: &AppHandle) {}
