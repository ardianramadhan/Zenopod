// Fokus Pomodoro. main.js: Fokus; lib/focus.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Focus;

impl Feature for Focus {
    fn name(&self) -> &'static str {
        "focus"
    }
}

// Sedang sesi fokus (bukan istirahat).
pub fn focusing() -> bool {
    false
}

// action: sama dengan kanal kapsul:focus (start, pause, resume, stop, ...); minutes opsional.
pub fn command(_app: &AppHandle, _action: &str, _minutes: Option<f64>) {}
