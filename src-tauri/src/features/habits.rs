// Kebiasaan harian (streak). main.js: Kebiasaan; lib/habits.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Habits;

impl Feature for Habits {
    fn name(&self) -> &'static str {
        "habits"
    }
}

pub fn done(_app: &AppHandle, _id: &str, _done: bool) {}
