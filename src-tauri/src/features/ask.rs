// Perintah cepat, kalkulator, kontrol cepat, daya. main.js: quickQuery, Daya, Kontrol cepat; lib/commands.js, lib/calc.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Ask;

impl Feature for Ask {
    fn name(&self) -> &'static str {
        "ask"
    }
}

// action: lock | sleep | restart | shutdown | signout (yang berbahaya minta konfirmasi lewat kartu).
pub fn power(_app: &AppHandle, _action: &str) {}
