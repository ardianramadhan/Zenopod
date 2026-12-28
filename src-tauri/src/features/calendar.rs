// Kalender iCal (Google/Outlook) + pengingat rapat. main.js: Kalender; lib/calendar.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use tauri::AppHandle;

pub struct Calendar;

impl Feature for Calendar {
    fn name(&self) -> &'static str {
        "calendar"
    }
}

pub fn open_meeting(_app: &AppHandle, _url: &str) {}
