// Statistik harian, waktu layar, laporan mingguan. main.js: Statistik harian, Waktu layar; lib/stats.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Stats;

impl Feature for Stats {
    fn name(&self) -> &'static str {
        "stats"
    }
}

// Tambah hitungan statistik hari ini (mis. "reminders", "focus", "songs", "apps").
pub fn add(_app: &AppHandle, _key: &str) {}
