// Sapaan (pagi/siang/sore/malam) saat dibuka dan sekali di awal tiap bagian hari. main.js: Sapaan; lib/schedule.js.

use super::Feature;
use crate::core;
use chrono::{DateTime, Local, Timelike};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::Duration;
use tauri::AppHandle;

pub struct Greet;

impl Feature for Greet {
    fn name(&self) -> &'static str {
        "greet"
    }

    fn start(&self, app: &AppHandle) {
        let config = core::config(app);
        let named = !text(&config["user"]["name"]).is_empty();
        let first = app.clone();
        std::thread::spawn(move || {
            if named {
                // Sapa setelah island tampil.
                std::thread::sleep(Duration::from_millis(2500));
                if core::config(&first)["greetings"] == json!(true) {
                    greet(&first);
                }
            } else {
                // Pertama kali: kenalan dulu di Pengaturan.
                std::thread::sleep(Duration::from_millis(1500));
                super::settings::open(&first, "intro");
            }
        });
        let app = app.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(60));
            let config = core::config(&app);
            if config["greetings"] != json!(true) || text(&config["user"]["name"]).is_empty() {
                continue;
            }
            let changed = LAST_PERIOD.lock().unwrap().as_deref() != Some(period(&Local::now()));
            if changed && idle_ms() < 2 * 60_000 {
                greet(&app);
            }
        });
    }
}

// Bagian hari dari sapaan terakhir.
static LAST_PERIOD: Mutex<Option<&'static str>> = Mutex::new(None);

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

// Pagi 04.00–10.59, siang 11.00–14.59, sore 15.00–17.59, malam 18.00–03.59.
pub fn period(date: &DateTime<Local>) -> &'static str {
    match date.hour() {
        4..=10 => "pagi",
        11..=14 => "siang",
        15..=17 => "sore",
        _ => "malam",
    }
}

fn lines(period: &str) -> [&'static str; 3] {
    match period {
        "pagi" => ["Semangat memulai hari!", "Sudah sarapan belum?", "Hari baru, cerita baru."],
        "siang" => ["Jangan lupa makan siang ya.", "Istirahat sebentar juga penting.", "Tetap semangat sampai sore!"],
        "sore" => ["Sedikit lagi, kerjaan hampir beres.", "Jangan lupa minum air.", "Sore yang pas buat menuntaskan tugas."],
        _ => ["Jangan begadang terlalu larut ya.", "Waktunya santai sejenak.", "Terima kasih sudah kerja keras hari ini."],
    }
}

// (bagian hari, judul, kalimat acak)
pub fn greeting(user_name: &str, date: &DateTime<Local>) -> (&'static str, String, &'static str) {
    let p = period(date);
    let title = if user_name.is_empty() { format!("Selamat {p}!") } else { format!("Selamat {p}, {user_name}!") };
    let mut seed = [0u8; 1];
    let _ = getrandom::getrandom(&mut seed);
    (p, title, lines(p)[seed[0] as usize % 3])
}

// Sapaan saat aplikasi dibuka / setelah perkenalan pertama.
pub fn greet(app: &AppHandle) {
    let config = core::config(app);
    let (period, title, line) = greeting(&text(&config["user"]["name"]), &Local::now());
    *LAST_PERIOD.lock().unwrap() = Some(period);
    // Sore: ingatkan tugas yang belum selesai.
    let open: Vec<&Value> = config["todos"].as_array().map(|t| t.iter().filter(|t| t["done"] != json!(true)).collect()).unwrap_or_default();
    let remind = period == "sore" && !open.is_empty();
    let body = if remind {
        format!("Masih ada {} tugas belum selesai: {}{}", open.len(), text(&open[0]["text"]), if open.len() > 1 { ", …" } else { "" })
    } else {
        line.to_string()
    };
    let buddy = config["buddy"]["name"].as_str().filter(|s| !s.is_empty()).unwrap_or("Zenopod");
    core::show_peek(
        app,
        json!({ "kind": "greeting", "mood": "happy", "sound": "hello", "app": buddy, "title": title, "body": body, "seconds": if remind { 9 } else { 7 } }),
    );
}

// Lama sejak input terakhir (mouse/keyboard) di Windows; padanan lastActivity main.js (gerak kursor).
#[cfg(windows)]
fn idle_ms() -> u64 {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: info berukuran benar dan hidup selama pemanggilan.
    if unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        // SAFETY: tanpa argumen.
        let now = unsafe { GetTickCount() };
        u64::from(now.wrapping_sub(info.dwTime))
    } else {
        0
    }
}

#[cfg(not(windows))]
fn idle_ms() -> u64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(hour: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 10, 19, hour, 30, 0).earliest().unwrap()
    }

    #[test]
    fn bagian_hari() {
        assert_eq!(period(&at(3)), "malam");
        assert_eq!(period(&at(4)), "pagi");
        assert_eq!(period(&at(11)), "siang");
        assert_eq!(period(&at(15)), "sore");
        assert_eq!(period(&at(18)), "malam");
    }

    #[test]
    fn judul_sapaan() {
        let (p, title, line) = greeting("Ardi", &at(8));
        assert_eq!(p, "pagi");
        assert_eq!(title, "Selamat pagi, Ardi!");
        assert!(lines("pagi").contains(&line));
        assert_eq!(greeting("", &at(20)).1, "Selamat malam!");
    }
}
