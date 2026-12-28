// Aksi yang boleh dijalankan Zeno dari obrolan (tool calling). Port lib/zeno-tools.js.
// Definisi di sini netral (JSON Schema sederhana, tanpa fitur yang tidak didukung Gemini); providers.rs
// mengubahnya ke format Claude / OpenAI / Gemini. Yang menjalankan aksinya: chat.rs (run_tool).

use chrono::{Datelike, NaiveDateTime, Timelike};
use serde_json::{json, Value};

pub const MAX_ROUNDS: usize = 4; // maksimal putaran aksi per pertanyaan

// Penjalan aksi: (nama, argumen) → { ok, label, result }; Null = aksi tidak dikenal, Err = gagal.
pub type Runner<'a> = dyn FnMut(&str, &Value) -> Result<Value, String> + 'a;

pub fn tools() -> Vec<Value> {
    vec![
        json!({
            "name": "set_reminder",
            "description": "Buat pengingat yang muncul di island pada waktu tertentu. Pakai waktu lokal pengguna.",
            "parameters": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Isi pengingat, singkat. Contoh: \"Rapat tim\"." },
                    "date": { "type": "string", "description": "Tanggal, format YYYY-MM-DD." },
                    "time": { "type": "string", "description": "Jam 24 jam, format HH:MM." },
                    "repeat": { "type": "string", "enum": ["none", "daily", "weekdays"], "description": "Ulangi: none (sekali), daily (setiap hari), weekdays (hari kerja)." },
                    "note": { "type": "string", "description": "Catatan tambahan (opsional)." }
                },
                "required": ["title", "date", "time"]
            }
        }),
        json!({
            "name": "start_timer",
            "description": "Mulai timer hitung mundur yang tampil di island dan berbunyi saat selesai.",
            "parameters": {
                "type": "object",
                "properties": {
                    "minutes": { "type": "number", "description": "Lama timer dalam menit (boleh pecahan, mis. 0.5 = 30 detik)." },
                    "label": { "type": "string", "description": "Nama timer (opsional). Contoh: \"Rebus mi\"." }
                },
                "required": ["minutes"]
            }
        }),
        json!({
            "name": "focus",
            "description": "Atur sesi fokus Pomodoro: mulai (opsional dengan lama menit), jeda, atau hentikan.",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["start", "pause", "stop"] },
                    "minutes": { "type": "number", "description": "Lama fokus dalam menit (hanya untuk start, opsional)." }
                },
                "required": ["action"]
            }
        }),
        json!({
            "name": "open_app",
            "description": "Buka aplikasi yang terpasang di komputer pengguna berdasarkan namanya.",
            "parameters": {
                "type": "object",
                "properties": { "name": { "type": "string", "description": "Nama aplikasi. Contoh: \"Spotify\", \"VS Code\"." } },
                "required": ["name"]
            }
        }),
        json!({
            "name": "media_control",
            "description": "Kendalikan musik/video yang sedang diputar (Spotify, browser, dll.).",
            "parameters": {
                "type": "object",
                "properties": { "action": { "type": "string", "enum": ["play", "pause", "next", "prev"] } },
                "required": ["action"]
            }
        }),
        json!({
            "name": "add_todo",
            "description": "Tambahkan satu tugas ke daftar tugas pengguna. Panggil sekali per tugas.",
            "parameters": {
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "Isi tugas, singkat." },
                    "due_date": { "type": "string", "description": "Tenggat (opsional), format YYYY-MM-DD. Isi hanya bila pengguna menyebut kapan harus selesai." },
                    "due_time": { "type": "string", "description": "Jam tenggat (opsional), format HH:MM 24 jam." }
                },
                "required": ["text"]
            }
        }),
        json!({
            "name": "get_schedule",
            "description": "Baca jadwal kalender pengguna, pengingat yang akan datang, dan daftar tugas yang belum selesai.",
            "parameters": {
                "type": "object",
                "properties": { "day": { "type": "string", "enum": ["today", "tomorrow"] } },
                "required": ["day"]
            }
        }),
    ]
}

// Jalankan satu aksi dengan aman; catat chip-nya untuk kotak chat.
pub fn call_tool(run: &mut Runner, name: &str, args: &Value, actions: &mut Vec<Value>) -> Value {
    let args = if args.is_object() { args.clone() } else { json!({}) };
    let outcome = match run(name, &args) {
        Ok(Value::Null) => json!({ "ok": false, "label": "Aksi tidak dikenal", "result": { "error": "unknown tool" } }),
        Ok(outcome) => outcome,
        Err(error) => json!({ "ok": false, "label": "Gagal menjalankan aksi", "result": { "error": error } }),
    };
    let ok = outcome["ok"] == json!(true);
    // get_schedule hanya membaca: tidak perlu chip.
    if let Some(label) = outcome["label"].as_str().filter(|l| !l.is_empty()) {
        actions.push(json!({ "name": name, "label": label, "ok": ok }));
    }
    let mut result = json!({ "ok": ok });
    if let Some(extra) = outcome["result"].as_object() {
        for (key, value) in extra {
            result[key] = value.clone();
        }
    }
    result
}

// Teks pengganti kalau model hanya beraksi tanpa menulis jawaban.
pub fn actions_text(actions: &[Value]) -> String {
    if actions.is_empty() {
        return String::new();
    }
    if actions.iter().all(|a| a["ok"] == json!(true)) { "Beres!" } else { "Ada yang gagal, coba cek lagi ya." }.into()
}

pub fn tool_prompt(now: NaiveDateTime) -> String {
    [
        format!(
            "Sekarang {}, {}-{:02}-{:02} jam {:02}:{:02} (waktu lokal pengguna).",
            crate::features::ask::indo::weekday(&now),
            now.year(),
            now.month(),
            now.day(),
            now.hour(),
            now.minute()
        ),
        "Kamu bisa menjalankan aksi di komputer pengguna lewat tool: pengingat, timer, fokus, membuka aplikasi, mengatur musik, menambah tugas, dan membaca jadwal.".into(),
        "Jalankan aksi hanya kalau pengguna memintanya (atau jelas menginginkannya); kalau waktunya tidak jelas, tanya dulu.".into(),
        "Setelah beraksi, konfirmasi singkat dalam satu kalimat apa yang sudah kamu lakukan.".into(),
    ]
    .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn definisi_tool_nama_unik_dan_properti_wajib_ada() {
        let tools = tools();
        let names: HashSet<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(names.len(), tools.len());
        for t in &tools {
            assert_eq!(t["parameters"]["type"], "object");
            for key in t["parameters"]["required"].as_array().unwrap() {
                assert!(t["parameters"]["properties"][key.as_str().unwrap()].is_object(), "{}.{key}", t["name"]);
            }
        }
    }

    #[test]
    fn call_tool_error_dan_aksi_baca_saja() {
        let mut actions = Vec::new();
        let failed = call_tool(&mut |_: &str, _: &Value| Err("rusak".to_string()), "x", &json!({}), &mut actions);
        assert_eq!(failed["ok"], false);
        assert_eq!(actions[0]["ok"], false);
        call_tool(
            &mut |_: &str, _: &Value| Ok(json!({ "ok": true, "label": "", "result": { "calendar": "kosong" } })),
            "get_schedule",
            &json!({}),
            &mut actions,
        );
        assert_eq!(actions.len(), 1); // tanpa chip
        let unknown = call_tool(&mut |_: &str, _: &Value| Ok(Value::Null), "y", &json!(null), &mut actions);
        assert_eq!(unknown, json!({ "ok": false, "error": "unknown tool" }));
        assert_eq!(actions_text(&[json!({ "ok": true })]), "Beres!");
        assert_eq!(actions_text(&[]), "");
    }

    #[test]
    fn prompt_waktu_lokal() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 28).unwrap().and_hms_opt(9, 5, 0).unwrap();
        assert!(tool_prompt(now).starts_with("Sekarang Senin, 2026-12-28 jam 09:05"));
    }
}
