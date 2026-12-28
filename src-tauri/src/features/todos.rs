// Daftar tugas + tenggat. main.js: todoCommand, checkTodoDue, todoPeek.
// Tugas disimpan di config.todos: { id, text, done, at, due?, doneAt?, soonSent?, dueSent? }.

use super::{reminders, stats, Feature};
use crate::core::{self, arg, arg_str};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use tauri::AppHandle;

// Tenggat tugas: Zeno mengingatkan 30 menit sebelumnya, lalu sekali lagi saat waktunya tiba.
const TODO_SOON_MS: i64 = 30 * 60_000;

// Perubahan daftar tugas berurutan (island, suara, dan pemeriksa tenggat bisa bersamaan).
static LOCK: Mutex<()> = Mutex::new(());

// Tenggat tugas: angka ms (waktu lokal), atau None bila tanpa tenggat.
pub fn due_value(value: &Value) -> Option<i64> {
    let ms = match value {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    (ms.is_finite() && ms > 0.0).then(|| ms.round() as i64)
}

fn todos(app: &AppHandle) -> Vec<Value> {
    core::config(app)["todos"].as_array().cloned().unwrap_or_default()
}

fn save(app: &AppHandle, list: Vec<Value>) {
    core::write_config(app, json!({ "todos": list }));
    send(app);
}

fn send(app: &AppHandle) {
    core::emit(app, "kapsul:todos", json!(todos(app)));
}

// Ubah daftar tugas (murni, untuk diuji). None = tidak ada perubahan.
// `completed` diisi true bila ada tugas yang baru dicentang selesai (untuk statistik).
pub fn apply(list: &[Value], action: &str, payload: &Value, now: i64, id: impl FnOnce() -> String, completed: &mut bool) -> Option<Vec<Value>> {
    let target = payload["id"].clone();
    let mut list = list.to_vec();
    match action {
        "add" => {
            let text: String = match &payload["text"] {
                Value::Null => String::new(),
                Value::String(s) => s.trim().to_string(),
                v => v.to_string(),
            }
            .chars()
            .take(200)
            .collect();
            if text.is_empty() {
                return None;
            }
            let mut todo = json!({ "id": id(), "text": text, "done": false, "at": now });
            if let Some(due) = due_value(&payload["due"]) {
                todo["due"] = json!(due);
            }
            list.push(todo);
        }
        "due" => {
            // Ganti/hapus tenggat → pengingatnya disiapkan ulang.
            let due = due_value(&payload["due"]);
            for t in list.iter_mut().filter(|t| t["id"] == target) {
                t["due"] = json!(due);
                t["soonSent"] = json!(false);
                t["dueSent"] = json!(false);
            }
        }
        "toggle" => {
            for t in list.iter_mut().filter(|t| t["id"] == target) {
                let done = t["done"] == json!(true);
                if !done {
                    *completed = true;
                }
                t["done"] = json!(!done);
                t["doneAt"] = if done { Value::Null } else { json!(now) };
            }
        }
        "remove" => list.retain(|t| t["id"] != target),
        "clear-done" => list.retain(|t| t["done"] != json!(true)),
        _ => return None,
    }
    Some(list)
}

// action: sama dengan kanal kapsul:todo (add, toggle, remove, due, clear-done).
pub fn command(app: &AppHandle, action: &str, payload: &Value) {
    let mut completed = false;
    {
        let _guard = LOCK.lock().unwrap();
        let Some(list) = apply(&todos(app), action, payload, core::now_ms(), core::new_id, &mut completed) else { return };
        // Seperti saveConfig di main.js: hanya ditulis (tanpa memuat ulang semua bagian).
        save(app, list);
    }
    if completed {
        stats::add(app, "todos");
    }
}

// Satu kali pemeriksaan tenggat (murni): daftar baru + kartu yang perlu ditampilkan (tugas, terlambat).
pub fn due_check(list: &[Value], now: i64) -> (Vec<Value>, Vec<(Value, bool)>) {
    let mut peeks = Vec::new();
    let next = list
        .iter()
        .map(|t| {
            let Some(due) = t["due"].as_f64().filter(|d| *d != 0.0).map(|d| d as i64) else { return t.clone() };
            if t["done"] == json!(true) {
                return t.clone();
            }
            let mut t = t.clone();
            let late = now >= due;
            if late && t["dueSent"] != json!(true) {
                peeks.push((t.clone(), true));
                t["dueSent"] = json!(true);
                t["soonSent"] = json!(true);
            } else if !late && t["soonSent"] != json!(true) && due - now <= TODO_SOON_MS {
                peeks.push((t.clone(), false));
                t["soonSent"] = json!(true);
            }
            t
        })
        .collect();
    (next, peeks)
}

fn check_due(app: &AppHandle) {
    let peeks = {
        let _guard = LOCK.lock().unwrap();
        let (next, peeks) = due_check(&todos(app), core::now_ms());
        if peeks.is_empty() {
            return;
        }
        save(app, next);
        peeks
    };
    for (todo, late) in peeks {
        peek(app, &todo, late);
    }
}

fn peek(app: &AppHandle, todo: &Value, late: bool) {
    let due = todo["due"].as_f64().unwrap_or(0.0) as i64;
    let minutes = ((due - core::now_ms()) as f64 / 60_000.0).round().max(1.0);
    let name = stats::buddy(app, "Zeno");
    core::show_peek(
        app,
        json!({
            "kind": "todo",
            "mood": if late { "alarm" } else { "surprised" },
            "app": format!("{name} · Tenggat tugas · {}", reminders::format_time(due)),
            "title": todo["text"],
            "body": if late { "Sudah waktunya. Yuk, selesaikan sekarang.".to_string() } else { format!("{minutes} menit lagi tenggatnya.") },
            "sticky": late,
            "sound": if late { "alarm" } else { "notif" },
            "ref": todo["id"],
            "actions": [{ "id": "later", "label": "Tunda 1 jam" }, { "id": "done", "label": "Tandai selesai", "primary": true }],
        }),
    );
}

pub struct Todos;

impl Feature for Todos {
    fn name(&self) -> &'static str {
        "todos"
    }

    fn start(&self, app: &AppHandle) {
        let app = app.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(30));
            check_due(&app);
        });
    }

    fn ready(&self, app: &AppHandle) {
        send(app);
    }

    fn config_changed(&self, app: &AppHandle) {
        send(app);
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        if channel != "kapsul:todo" {
            return false;
        }
        let payload = match arg(args, 1) {
            Value::Null => json!({}),
            v => v,
        };
        command(app, &arg_str(args, 0), &payload);
        true
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "todo" {
            return None;
        }
        if let Some(todo) = todos(app).into_iter().find(|t| t["id"] == peek["ref"]) {
            if action == "done" && todo["done"] != json!(true) {
                command(app, "toggle", &json!({ "id": todo["id"] }));
            }
            if action == "later" {
                let base = todo["due"].as_f64().unwrap_or(0.0).max(core::now_ms() as f64);
                command(app, "due", &json!({ "id": todo["id"], "due": base + 3_600_000.0 }));
            }
        }
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(list: &[Value], action: &str, payload: Value) -> (Option<Vec<Value>>, bool) {
        let mut completed = false;
        let next = apply(list, action, &payload, 1000, || "baru".into(), &mut completed);
        (next, completed)
    }

    #[test]
    fn tambah_centang_hapus() {
        let (list, _) = run(&[], "add", json!({ "text": "  Kirim laporan  ", "due": "5000" }));
        let list = list.unwrap();
        assert_eq!(list[0], json!({ "id": "baru", "text": "Kirim laporan", "done": false, "at": 1000, "due": 5000 }));
        assert!(run(&list, "add", json!({ "text": "   " })).0.is_none());
        let (list, completed) = run(&list, "toggle", json!({ "id": "baru" }));
        let list = list.unwrap();
        assert!(completed);
        assert_eq!(list[0]["doneAt"], json!(1000));
        let (undone, completed) = run(&list, "toggle", json!({ "id": "baru" }));
        assert!(!completed);
        assert_eq!(undone.unwrap()[0]["doneAt"], Value::Null);
        assert!(run(&list, "clear-done", json!({})).0.unwrap().is_empty());
        assert!(run(&list, "unknown", json!({})).0.is_none());
    }

    #[test]
    fn tenggat_diingatkan_sekali_sebelum_dan_saat_tiba() {
        let now = 10_000_000;
        let list = vec![json!({ "id": "a", "text": "A", "done": false, "due": now + 20 * 60_000 })];
        let (list, peeks) = due_check(&list, now);
        assert_eq!(peeks.len(), 1);
        assert!(!peeks[0].1);
        assert!(due_check(&list, now).1.is_empty());
        let (list, peeks) = due_check(&list, now + 20 * 60_000);
        assert!(peeks[0].1);
        assert!(due_check(&list, now + 30 * 60_000).1.is_empty());
        // Tenggat diganti → disiapkan ulang.
        let (list, _) = run(&list, "due", json!({ "id": "a", "due": now + 3 * 3_600_000 }));
        assert_eq!(list.unwrap()[0]["soonSent"], json!(false));
    }
}
