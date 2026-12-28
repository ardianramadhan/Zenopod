// API bersama untuk semua modul fitur (src/features): config, event ke jendela, kartu peek, perintah native.
// Padanan saveConfig / loadConfig / send / sendSettingsChanged / bridgeCommand di main.js.

use crate::{config, features, island, Core};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

pub use crate::island::{current_peek, end_peek, set_expanded, show_peek};

pub fn data_dir() -> PathBuf {
    config::data_dir()
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// Id acak pendek (pengganti crypto.randomUUID untuk id internal).
pub fn new_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; 8];
    let _ = getrandom::getrandom(&mut bytes);
    format!("{:016x}{:x}", u64::from_le_bytes(bytes), COUNTER.fetch_add(1, Ordering::Relaxed))
}

// ---------- Config ----------

// Salinan config saat ini (sudah dinormalisasi).
pub fn config(app: &AppHandle) -> Value {
    app.state::<Core>().config.lock().unwrap().clone()
}

static SELF_WRITE: AtomicU64 = AtomicU64::new(0);

// Ganti kunci-kunci teratas config (seperti saveConfig({ ...config, ...patch })), simpan, lalu kabari
// semua bagian (reload). Untuk mengubah satu bidang di dalam objek, kirim objek lengkapnya.
pub fn save_config(app: &AppHandle, patch: Value) {
    write_config(app, patch);
    reload(app);
}

// Simpan tanpa reload (untuk perubahan kecil yang sering, mis. catatan aplikasi notifikasi).
pub fn write_config(app: &AppHandle, patch: Value) {
    let core = app.state::<Core>();
    let mut config = core.config.lock().unwrap();
    let mut next = config.clone();
    if let (Some(target), Some(patch)) = (next.as_object_mut(), patch.as_object()) {
        for (key, value) in patch {
            target.insert(key.clone(), value.clone());
        }
    }
    *config = config::normalize(&next);
    SELF_WRITE.store(now_ms() as u64, Ordering::Relaxed);
    config::write(&config);
}

// Setelah config berubah (dari Pengaturan, island, atau file diedit dari luar): seperti loadConfig().
pub fn reload(app: &AppHandle) {
    island::resize(app);
    emit(app, "kapsul:state", island::public_state(app));
    features::config_changed(app);
    settings_changed(app);
}

// config.json diubah dari luar (editor teks): muat ulang. Diperiksa tiap 2 detik lewat waktu ubah file.
pub fn watch_config(app: AppHandle) {
    std::thread::spawn(move || {
        let path = data_dir().join("config.json");
        let stamp = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let mut last = stamp(&path);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let now = stamp(&path);
            if now == last {
                continue;
            }
            last = now;
            if (now_ms() as u64).saturating_sub(SELF_WRITE.load(Ordering::Relaxed)) < 3000 {
                continue;
            }
            *app.state::<Core>().config.lock().unwrap() = config::read();
            reload(&app);
        }
    });
}

// ---------- Event ke jendela ----------

// Ke island (window.kapsul.onX).
pub fn emit(app: &AppHandle, channel: &str, payload: Value) {
    island::emit(app, channel, payload);
}

// Ke jendela Pengaturan (window.settings.onX), bila terbuka.
pub fn emit_settings(app: &AppHandle, channel: &str, payload: Value) {
    let _ = app.emit_to("settings", channel, payload);
}

// settings:changed: Pengaturan memuat ulang keadaannya (settings:get).
pub fn settings_changed(app: &AppHandle) {
    emit_settings(app, "settings:changed", Value::Null);
}

// Perintah ke modul native (pengganti helper): "toggle", "quick volume 40", "speak <id> <b64>", ...
pub fn bridge(app: &AppHandle, line: &str) {
    crate::bridge::command(app, line);
}

pub fn island_expanded(app: &AppHandle) -> bool {
    app.state::<Core>().ui.lock().unwrap().expanded
}

// Kartu jawaban singkat (dipakai suara, chat, perintah).
pub fn peek_text(app: &AppHandle, kind: &str, mood: &str, title: &str, body: &str, seconds: u64) {
    show_peek(app, json!({ "kind": kind, "mood": mood, "title": title, "body": body, "seconds": seconds }));
}

// ---------- Argumen IPC ----------

pub fn arg_bool(args: &[Value], i: usize) -> bool {
    match args.get(i) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Null) | None => false,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

pub fn arg_str(args: &[Value], i: usize) -> String {
    match args.get(i) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(v) => v.to_string(),
    }
}

pub fn arg_num(args: &[Value], i: usize) -> f64 {
    match args.get(i) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => s.parse().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

pub fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Null)
}
