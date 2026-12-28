// Timer cepat. main.js: Timer cepat.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Timers;

impl Feature for Timers {
    fn name(&self) -> &'static str {
        "timers"
    }
}

pub fn start(_app: &AppHandle, _ms: i64, _label: &str) {}
