// Zeno peliharaan (lapar, makan, main). main.js: Zeno peliharaan.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Pet;

impl Feature for Pet {
    fn name(&self) -> &'static str {
        "pet"
    }
}

// food: cookie | apple | rice
pub fn feed(_app: &AppHandle, _food: &str) {}
