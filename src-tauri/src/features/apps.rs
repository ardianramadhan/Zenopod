// Peluncur aplikasi & daftar aplikasi terpasang. main.js: launch, installed; lib/apps.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use serde_json::Value;
use tauri::AppHandle;

pub struct Apps;

impl Feature for Apps {
    fn name(&self) -> &'static str {
        "apps"
    }
}

// Daftar aplikasi peluncur untuk island (tanpa detail cara membuka).
pub fn public_items(_app: &AppHandle) -> Vec<Value> {
    Vec::new()
}

// Buka aplikasi peluncur / terpasang yang namanya cocok (dipakai suara & chat). true = ketemu.
pub fn launch_by_name(_app: &AppHandle, _name: &str) -> bool {
    false
}
