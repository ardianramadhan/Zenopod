// Pengingat terjadwal. main.js: Pengingat; lib/schedule.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use serde_json::Value;
use tauri::AppHandle;

pub struct Reminders;

impl Feature for Reminders {
    fn name(&self) -> &'static str {
        "reminders"
    }
}

// Tambah pengingat { title, date: "YYYY-MM-DD", time: "HH:MM", repeat, note }; hasilnya pengingat tersimpan.
pub fn add(_app: &AppHandle, reminder: Value) -> Value {
    reminder
}
