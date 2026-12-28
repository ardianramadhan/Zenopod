// Aktivitas live: privasi mic/kamera, rapat, unduhan, Bluetooth, USB/drive, presentasi, internet. main.js: Aktivitas live, Bluetooth, USB, Mode presentasi, Kecepatan internet.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Live;

impl Feature for Live {
    fn name(&self) -> &'static str {
        "live"
    }
}

// Sedang presentasi / berbagi layar: kartu tidak penting ditahan.
pub fn presenting() -> bool {
    false
}

// Notifikasi yang ditahan selama presentasi (diringkas setelah selesai).
pub fn hold_notification() {}

pub fn set_mic_muted(_app: &AppHandle, _muted: bool) {}

pub fn open_drive(_app: &AppHandle, _letter: &str) {}

pub fn eject_drive(_app: &AppHandle, _letter: &str) {}
