// Istirahat mata & minum air. main.js: Istirahat mata & minum air.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Wellness;

impl Feature for Wellness {
    fn name(&self) -> &'static str {
        "wellness"
    }
}

pub fn drink(_app: &AppHandle) {}
