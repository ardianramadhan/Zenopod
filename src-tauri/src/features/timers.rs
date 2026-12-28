// Timer cepat. main.js: Timer cepat.
// Tiap timer ditunggu thread sendiri; timer yang dibatalkan tidak ada lagi di daftar saat thread bangun.

use super::{stats, Feature};
use crate::core::{self, arg, arg_num, arg_str};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use tauri::AppHandle;

#[derive(Clone)]
struct Timer {
    id: String,
    label: String,
    ends_at: i64,
    total: i64,
}

static TIMERS: Mutex<Vec<Timer>> = Mutex::new(Vec::new());

// "1 jam 5 menit", "30 detik" (calc.durationLabel).
pub fn duration_label(ms: i64) -> String {
    let s = (ms as f64 / 1000.0).round() as i64;
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    let parts: Vec<String> = [(h, "jam"), (m, "menit"), (sec, "detik")]
        .iter()
        .filter(|(n, _)| *n != 0)
        .map(|(n, unit)| format!("{n} {unit}"))
        .collect();
    if parts.is_empty() {
        "0 detik".into()
    } else {
        parts.join(" ")
    }
}

fn send(app: &AppHandle) {
    let mut list = TIMERS.lock().unwrap().clone();
    list.sort_by_key(|t| t.ends_at);
    let list: Vec<Value> =
        list.iter().map(|t| json!({ "id": t.id, "label": t.label, "endsAt": t.ends_at, "total": t.total })).collect();
    core::emit(app, "kapsul:timers", json!(list));
}

pub fn start(app: &AppHandle, ms: i64, label: &str) {
    start_timer(app, ms, label);
}

// Seperti start, tapi mengembalikan label yang dipakai (untuk jawaban suara / chat: "Timer 10 menit dimulai").
pub fn start_timer(app: &AppHandle, ms: i64, label: &str) -> String {
    let ms = ms.max(0);
    let timer = Timer {
        id: core::new_id(),
        label: if label.is_empty() { format!("Timer {}", duration_label(ms)) } else { label.to_string() },
        ends_at: core::now_ms() + ms,
        total: ms,
    };
    let (id, label) = (timer.id.clone(), timer.label.clone());
    TIMERS.lock().unwrap().push(timer);
    send(app);
    let app = app.clone();
    let fire_id = id;
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(ms as u64));
        fire(&app, &fire_id);
    });
    label
}

fn fire(app: &AppHandle, id: &str) {
    let timer = {
        let mut timers = TIMERS.lock().unwrap();
        let Some(index) = timers.iter().position(|t| t.id == id) else { return };
        timers.remove(index)
    };
    send(app);
    let name = stats::buddy(app, "Zeno");
    core::show_peek(
        app,
        json!({
            "kind": "timer",
            "mood": "alarm",
            "sound": "alarm",
            "app": format!("{name} · Timer"),
            "title": format!("{} selesai!", timer.label),
            "body": "",
            "sticky": true,
            "ref": { "total": timer.total, "label": timer.label },
            "actions": [{ "id": "again", "label": "Ulangi" }, { "id": "ok", "label": "Oke", "primary": true }],
        }),
    );
}

// id None = batalkan semua timer.
pub fn cancel(app: &AppHandle, id: Option<&str>) {
    TIMERS.lock().unwrap().retain(|t| id.is_some_and(|id| t.id != id));
    send(app);
}

// Jumlah timer yang sedang berjalan.
#[allow(dead_code)] // dipakai fitur suara ("batalkan timer")
pub fn count() -> usize {
    TIMERS.lock().unwrap().len()
}

pub struct Timers;

impl Feature for Timers {
    fn name(&self) -> &'static str {
        "timers"
    }

    fn ready(&self, app: &AppHandle) {
        send(app);
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        if channel != "kapsul:timer" {
            return false;
        }
        let payload = arg(args, 1);
        let one = |key: &str| std::slice::from_ref(&payload[key]).to_vec();
        match arg_str(args, 0).as_str() {
            "start" => {
                let ms = arg_num(&one("ms"), 0);
                if ms > 0.0 {
                    let label = payload["label"].as_str().unwrap_or("");
                    start(app, ms.round() as i64, label);
                }
            }
            "cancel" => {
                let id = arg_str(&one("id"), 0);
                cancel(app, (!id.is_empty()).then_some(id.as_str()));
            }
            _ => {}
        }
        true
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "timer" {
            return None;
        }
        if action == "again" {
            let total = peek["ref"]["total"].as_f64().unwrap_or(0.0) as i64;
            if total > 0 {
                start(app, total, peek["ref"]["label"].as_str().unwrap_or(""));
            }
        }
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_durasi() {
        assert_eq!(duration_label(600_000), "10 menit");
        assert_eq!(duration_label(3_930_000), "1 jam 5 menit 30 detik");
        assert_eq!(duration_label(400), "0 detik");
    }
}
