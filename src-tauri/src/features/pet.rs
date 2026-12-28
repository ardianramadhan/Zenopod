// Zeno peliharaan (lapar, makan, main). main.js: Zeno peliharaan.
// Data lapar/XP/level ada di stats.json (stats::Store::pet); di sini hanya aksi & kartu lapar.

use super::{stats, Feature};
use crate::core::{self, arg_str};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::thread;
use std::time::Duration;
use tauri::AppHandle;

static HUNGER_WARNED: AtomicBool = AtomicBool::new(false);
static LAST_PLAY: AtomicI64 = AtomicI64::new(0);

// (nama, banyaknya lapar yang terisi)
fn food(id: &str) -> (&'static str, f64) {
    match id {
        "apple" => ("apel", 25.0),
        "rice" => ("nasi", 40.0),
        _ => ("kue", 20.0),
    }
}

// food: cookie | apple | rice
pub fn feed(app: &AppHandle, food_id: &str) {
    feed_pet(app, food_id);
}

// Seperti feed; mengembalikan (keadaan Zeno, nama makanan) untuk jawaban suara / chat.
pub fn feed_pet(app: &AppHandle, food_id: &str) -> (Value, &'static str) {
    let (name, amount) = food(food_id);
    let pet = stats::with(app, |s| s.feed(amount, core::now_ms()));
    // Nama asli dari renderer tetap dikirim balik (seperti versi JS).
    core::emit(app, "kapsul:pet-event", json!({ "type": "eat", "food": food_id }));
    stats::send(app);
    (pet, name)
}

// Ajak main: trik kecil; XP paling banyak sekali tiap 10 menit (biar tidak bisa "farming").
pub fn play(app: &AppHandle) {
    let now = core::now_ms();
    if now - LAST_PLAY.load(Ordering::Relaxed) > 10 * 60_000 {
        stats::with(app, |s| s.gain_xp(3.0));
        LAST_PLAY.store(now, Ordering::Relaxed);
    }
    core::emit(app, "kapsul:pet-event", json!({ "type": "play" }));
    stats::send(app);
}

fn check_hunger(app: &AppHandle) {
    let pet = stats::with(app, |s| s.pet(core::now_ms()));
    let hunger = pet["hunger"].as_f64().unwrap_or(100.0);
    if hunger > 40.0 {
        HUNGER_WARNED.store(false, Ordering::Relaxed);
    }
    if hunger < 20.0 && !HUNGER_WARNED.swap(true, Ordering::Relaxed) {
        let name = stats::buddy(app, "Zeno");
        core::show_peek(
            app,
            json!({
                "kind": "pet",
                "mood": "hungry",
                "sound": "question",
                "app": name,
                "title": format!("{name} lapar…"),
                "body": "Boleh minta camilan?",
                "seconds": 15,
                "actions": [{ "id": "later", "label": "Nanti" }, { "id": "feed", "label": "Beri makan", "primary": true }],
            }),
        );
    }
}

pub struct Pet;

impl Feature for Pet {
    fn name(&self) -> &'static str {
        "pet"
    }

    // Diperiksa tiap 30 dtk (bagian dari tickStats di versi JS).
    fn start(&self, app: &AppHandle) {
        let app = app.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(30));
            check_hunger(&app);
        });
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        if channel != "kapsul:pet" {
            return false;
        }
        match arg_str(args, 0).as_str() {
            "feed" => feed(app, &arg_str(args, 1)),
            "play" => play(app),
            _ => {}
        }
        true
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "pet" {
            return None;
        }
        if action == "feed" {
            feed(app, "cookie");
        }
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makanan_tidak_dikenal_jadi_kue() {
        assert_eq!(food("rice").1, 40.0);
        assert_eq!(food("pizza").0, "kue");
    }
}
