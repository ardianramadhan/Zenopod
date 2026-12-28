// Cek versi baru dari GitHub Releases. main.js: Update otomatis.
// Versi Tauri tidak memakai electron-updater (latest.yml): rilis terbaru dibaca dari API GitHub tiap 6 jam,
// lalu kartu 'update' sekali per versi; "Unduh" membuka halaman rilis. Tidak ada unduh / pasang otomatis.

use super::Feature;
use crate::core;
use serde_json::{json, Map, Value};
use std::sync::Mutex;
use std::time::Duration;
use tauri::AppHandle;

pub struct Updater;

const API_URL: &str = "https://api.github.com/repos/ardianramadhan/Zenopod/releases/latest";
const RELEASES_URL: &str = "https://github.com/ardianramadhan/Zenopod/releases/latest";

// { state: dev | idle | checking | latest | manual | error, version, error? } (sama dengan renderer/settings.js).
static STATUS: Mutex<Option<Value>> = Mutex::new(None);
// Satu pengecekan sekaligus (otomatis & tombol Pengaturan).
static CHECKING: Mutex<()> = Mutex::new(());

fn status() -> Value {
    STATUS.lock().unwrap().clone().unwrap_or_else(|| {
        // Build debug = dijalankan dari kode: pembaruan lewat git pull.
        json!({ "state": if cfg!(debug_assertions) { "dev" } else { "idle" }, "version": null })
    })
}

fn set_status(value: Value) {
    *STATUS.lock().unwrap() = Some(value);
}

impl Feature for Updater {
    fn name(&self) -> &'static str {
        "updater"
    }

    fn start(&self, app: &AppHandle) {
        if cfg!(debug_assertions) {
            return;
        }
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(15));
            loop {
                check(&app);
                std::thread::sleep(Duration::from_secs(6 * 3600));
            }
        });
    }

    fn invoke(&self, app: &AppHandle, channel: &str, _args: &[Value]) -> Option<Value> {
        if channel != "settings:check-update" {
            return None;
        }
        // Versi baru sudah diketahui: tombolnya "Buka Releases".
        if status()["state"] == "manual" {
            crate::features::apps::shell::open(RELEASES_URL);
        }
        if status()["state"] != "dev" {
            check(app);
        }
        Some(status())
    }

    fn settings_state(&self, _app: &AppHandle, state: &mut Map<String, Value>) {
        state.insert("updateStatus".into(), status());
    }

    fn peek_action(&self, _app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "update" {
            return None;
        }
        if action == "download" {
            crate::features::apps::shell::open(RELEASES_URL);
        }
        Some(false)
    }
}

fn fetch_latest() -> Result<Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let mut response = agent
        .get(API_URL)
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "Zenopod")
        .call()
        .map_err(|e| e.to_string())?;
    response.body_mut().read_json::<Value>().map_err(|e| e.to_string())
}

fn check(app: &AppHandle) {
    let _one = CHECKING.lock().unwrap();
    let previous = status();
    set_status(json!({ "state": "checking", "version": null }));
    let release = match fetch_latest() {
        Ok(release) => release,
        Err(error) => {
            eprintln!("[zenopod] cek rilis gagal: {error}");
            // Sudah tahu ada versi baru: jangan hilang hanya karena koneksi putus.
            set_status(if previous["state"] == "manual" { previous } else { json!({ "state": "error", "version": null, "error": error }) });
            return;
        }
    };
    let version = release["tag_name"].as_str().unwrap_or("").trim_start_matches('v').to_string();
    let current = app.package_info().version.to_string();
    if !newer_version(&version, &current) {
        set_status(json!({ "state": "latest", "version": null }));
        return;
    }
    set_status(json!({ "state": "manual", "version": version }));
    core::settings_changed(app);
    if seen_version().as_deref() == Some(version.as_str()) {
        return;
    }
    save_seen(&version);
    let summary = release_summary(release["body"].as_str().unwrap_or(""));
    core::show_peek(
        app,
        json!({
            "kind": "update",
            "mood": "laugh",
            "sound": "levelup",
            "app": "Zenopod",
            "title": format!("Versi {version} tersedia"),
            "body": if summary.is_empty() { "Unduh versi baru dari halaman rilis Zenopod.".to_string() } else { summary },
            "sticky": true,
            "actions": [
                { "id": "later", "label": "Nanti" },
                { "id": "download", "label": "Unduh", "primary": true },
            ],
        }),
    );
}

// ---------- Versi yang sudah dikabarkan ----------
// Electron menyimpannya di stats.json (updateSeen); di sini berkas sendiri supaya tidak berebut tulis dengan
// modul stats, tapi nilai lama di stats.json tetap dihormati.

fn seen_version() -> Option<String> {
    let read = |file: &str| -> Option<String> {
        let text = std::fs::read_to_string(core::data_dir().join(file)).ok()?;
        serde_json::from_str::<Value>(&text).ok()?["updateSeen"].as_str().map(str::to_string)
    };
    read("update.json").or_else(|| read("stats.json"))
}

fn save_seen(version: &str) {
    let dir = core::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Err(e) = std::fs::write(dir.join("update.json"), json!({ "updateSeen": version }).to_string()) {
        eprintln!("[zenopod] update.json gagal disimpan: {e}");
    }
}

// ---------- Logika murni (diuji) ----------

// "0.4.10" > "0.4.9"
pub fn newer_version(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<f64> { v.trim_start_matches('v').split('.').map(|p| p.parse::<f64>().unwrap_or(f64::NAN)).collect() };
    let (pa, pb) = (parts(a), parts(b));
    // Seperti (x || 0) di JS: NaN / kosong = 0.
    let at = |p: &[f64], i: usize| p.get(i).copied().filter(|n| !n.is_nan()).unwrap_or(0.0);
    for i in 0..3 {
        let (x, y) = (at(&pa, i), at(&pb, i));
        if x != y {
            return x > y;
        }
    }
    false
}

// Catatan rilis (GitHub, bisa HTML/markdown) → satu kalimat pendek untuk kartu.
pub fn release_summary(notes: &str) -> String {
    // Tag HTML → spasi.
    let mut text = String::new();
    let chars: Vec<char> = notes.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == '>').filter(|&n| n > 0) {
                text.push(' ');
                i += end + 2;
                continue;
            }
        }
        text.push(chars[i]);
        i += 1;
    }
    // Tanda markdown → spasi, lalu rapikan spasi.
    let text: String = text.chars().map(|c| if "#*_`>-".contains(c) { ' ' } else { c }).collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > 140 {
        let cut: String = text.chars().take(137).collect();
        format!("{}…", cut.trim_end())
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_numerically() {
        assert!(newer_version("0.4.10", "0.4.9"));
        assert!(newer_version("v1.0.0", "0.15.0"));
        assert!(!newer_version("0.15.0", "0.15.0"));
        assert!(!newer_version("0.14.2", "0.15.0"));
        assert!(newer_version("0.15.1", "0.15"));
        assert!(!newer_version("", "0.1.0"));
    }

    #[test]
    fn summarizes_release_notes() {
        assert_eq!(release_summary("## Baru\n- **Widget** gabungan<br/>dan `sholat`"), "Baru Widget gabungan dan sholat");
        assert_eq!(release_summary("a < b"), "a < b");
        let long = "kata ".repeat(60);
        let s = release_summary(&long);
        assert!(s.ends_with('…'));
        assert!(s.chars().count() <= 138);
    }
}
