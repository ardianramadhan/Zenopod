// Pembaruan dari GitHub Releases, tanpa membuka GitHub. Rilis terbaru dibaca dari API GitHub tiap 6 jam
// (dan dari tombol Pengaturan › Pembaruan). Versi baru: installer Windows diunduh diam-diam ke
// <data>/updates, dicek sha512-nya terhadap latest.yml, lalu kartu "Versi X siap dipasang".
// "Pasang sekarang" = installer NSIS mode pasif (/P /UPDATE /R: hanya bilah progres, Zenopod ditutup lalu
// dibuka lagi). "Nanti" = dipasang otomatis saat Zenopod ditutup dari tray. Tanpa aset installer
// (mis. Mac) = kartu lama dengan tombol ke halaman rilis.

use super::Feature;
use crate::core;
use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use tauri::AppHandle;

pub struct Updater;

const API_URL: &str = "https://api.github.com/repos/ardianramadhan/Zenopod/releases/latest";
const RELEASES_URL: &str = "https://github.com/ardianramadhan/Zenopod/releases/latest";
// Berkas rilis langsung (bukan API GitHub, yang dibatasi 60 permintaan / jam per alamat IP): latest.yml
// rilis terbaru, dan installer per versi.
const MANIFEST_URL: &str = "https://github.com/ardianramadhan/Zenopod/releases/latest/download/latest.yml";
const DOWNLOAD_URL: &str = "https://github.com/ardianramadhan/Zenopod/releases/download";

// { state: dev | idle | checking | latest | downloading | ready | installing | manual | error, version, progress?, error? }
// (sama dengan renderer/settings.js).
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
        match status()["state"].as_str().unwrap_or("") {
            // Installer sudah diunduh & dicek: tombolnya "Pasang & mulai ulang".
            "ready" => install(app, true),
            // Tanpa installer Windows (Mac): tombolnya "Buka Releases".
            "manual" => {
                crate::features::apps::shell::open(RELEASES_URL);
                check(app);
            }
            "dev" | "downloading" | "installing" => {}
            _ => check(app),
        }
        Some(status())
    }

    fn settings_state(&self, _app: &AppHandle, state: &mut Map<String, Value>) {
        state.insert("updateStatus".into(), status());
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "update" {
            return None;
        }
        match action {
            "download" => crate::features::apps::shell::open(RELEASES_URL),
            "install" => install(app, true),
            _ => {}
        }
        Some(false)
    }
}

fn agent(timeout: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(timeout))).build().into()
}

fn fetch_latest() -> Result<Value, String> {
    let mut response = agent(20)
        .get(API_URL)
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "Zenopod")
        .call()
        .map_err(|e| e.to_string())?;
    response.body_mut().read_json::<Value>().map_err(|e| e.to_string())
}

fn fetch_manifest() -> Result<String, String> {
    let mut response = agent(20).get(MANIFEST_URL).header("user-agent", "Zenopod").call().map_err(|e| e.to_string())?;
    response.body_mut().read_to_string().map_err(|e| e.to_string())
}

// "version: 0.16.8" dari latest.yml.
pub fn manifest_version(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix("version:"))
        .map(|v| v.trim().trim_matches(|c| c == '\'' || c == '"').to_string())
        .filter(|v| !v.is_empty())
}

fn check(app: &AppHandle) {
    let _one = CHECKING.lock().unwrap();
    let previous = status();
    set_status(json!({ "state": "checking", "version": null }));
    let current = app.package_info().version.to_string();
    // Gagal mengecek: versi baru yang sudah diketahui / sudah diunduh jangan hilang karena koneksi putus.
    let failed = |error: String| {
        eprintln!("[zenopod] cek rilis gagal: {error}");
        let keep = ["manual", "ready"].contains(&previous["state"].as_str().unwrap_or(""));
        set_status(if keep { previous.clone() } else { json!({ "state": "error", "version": null, "error": error }) });
    };

    // Windows: latest.yml + installer dari berkas rilis langsung; catatan rilis dari API hanya tambahan.
    if cfg!(windows) {
        let manifest = match fetch_manifest() {
            Ok(text) => text,
            Err(error) => return failed(error),
        };
        let Some(version) = manifest_version(&manifest) else { return failed("latest.yml tanpa versi".into()) };
        if !newer_version(&version, &current) {
            set_status(json!({ "state": "latest", "version": null }));
            return;
        }
        let summary = fetch_latest().map(|r| release_summary(r["body"].as_str().unwrap_or(""))).unwrap_or_default();
        let installer = format!("{DOWNLOAD_URL}/v{version}/Zenopod-Setup-{version}.exe");
        // Unduh di thread sendiri supaya tombol Pengaturan langsung mendapat status "downloading".
        let app = app.clone();
        set_status(json!({ "state": "downloading", "version": version, "progress": 0 }));
        core::settings_changed(&app);
        std::thread::spawn(move || match download(&app, &version, &installer, &manifest) {
            Ok(()) => {
                set_status(json!({ "state": "ready", "version": version }));
                core::settings_changed(&app);
                announce(&app, &version, &summary, true);
            }
            Err(error) => {
                eprintln!("[zenopod] unduh pembaruan gagal: {error}");
                set_status(json!({ "state": "error", "version": version, "error": error }));
                core::settings_changed(&app);
            }
        });
        return;
    }

    // Selain Windows (Mac): tanpa pasang otomatis, kartu dengan tombol ke halaman rilis.
    let release = match fetch_latest() {
        Ok(release) => release,
        Err(error) => return failed(error),
    };
    let version = release["tag_name"].as_str().unwrap_or("").trim_start_matches('v').to_string();
    if !newer_version(&version, &current) {
        set_status(json!({ "state": "latest", "version": null }));
        return;
    }
    let summary = release_summary(release["body"].as_str().unwrap_or(""));
    set_status(json!({ "state": "manual", "version": version }));
    core::settings_changed(app);
    announce(app, &version, &summary, false);
}

// Kartu versi baru, sekali per versi.
fn announce(app: &AppHandle, version: &str, summary: &str, ready: bool) {
    if seen_version().as_deref() == Some(version) {
        return;
    }
    save_seen(version);
    let (title, fallback, actions) = if ready {
        (
            format!("Versi {version} siap dipasang"),
            "Sudah diunduh. Pasang sekarang, atau otomatis saat Zenopod ditutup.",
            json!([{ "id": "later", "label": "Nanti" }, { "id": "install", "label": "Pasang sekarang", "primary": true }]),
        )
    } else {
        (
            format!("Versi {version} tersedia"),
            "Unduh versi baru dari halaman rilis Zenopod.",
            json!([{ "id": "later", "label": "Nanti" }, { "id": "download", "label": "Unduh", "primary": true }]),
        )
    };
    core::show_peek(
        app,
        json!({
            "kind": "update",
            "mood": "laugh",
            "sound": "levelup",
            "app": "Zenopod",
            "title": title,
            "body": if summary.is_empty() { fallback.to_string() } else { summary.to_string() },
            "sticky": true,
            "actions": actions,
        }),
    );
}

// ---------- Unduh, cek, pasang ----------

fn updates_dir() -> PathBuf {
    core::data_dir().join("updates")
}

fn installer_path(version: &str) -> PathBuf {
    updates_dir().join(format!("Zenopod-Setup-{version}.exe"))
}

// sha512 (base64) dari latest.yml (scripts/prepare-release.js).
pub fn manifest_sha512(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix("sha512:"))
        .map(|v| v.trim().trim_matches(|c| c == '\'' || c == '"').to_string())
        .filter(|v| !v.is_empty())
}

fn file_sha512(path: &std::path::Path) -> Option<String> {
    use base64::Engine;
    use sha2::{Digest, Sha512};
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha512::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(base64::engine::general_purpose::STANDARD.encode(hasher.finalize()))
}

// manifest = isi latest.yml (sudah diambil saat mengecek): sha512 installer untuk dicocokkan.
fn download(app: &AppHandle, version: &str, installer: &str, manifest: &str) -> Result<(), String> {
    let expected = manifest_sha512(manifest).ok_or("latest.yml tanpa sha512")?;
    let dir = updates_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // Installer versi lain (sudah terpasang / terlewati) dibuang.
    let keep = installer_path(version);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            if entry.path() != keep {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    if file_sha512(&keep).as_deref() == Some(expected.as_str()) {
        return Ok(());
    }
    let mut response = agent(600).get(installer).header("user-agent", "Zenopod").call().map_err(|e| e.to_string())?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let part = keep.with_extension("part");
    let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut reader = response.body_mut().with_config().limit(512 * 1024 * 1024).reader();
    let (mut done, mut shown) = (0u64, 0u64);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        let pct = if total > 0 { done * 100 / total } else { 0 };
        if pct >= shown + 5 {
            shown = pct;
            set_status(json!({ "state": "downloading", "version": version, "progress": pct }));
            core::settings_changed(app);
        }
    }
    drop(out);
    if file_sha512(&part).as_deref() != Some(expected.as_str()) {
        let _ = std::fs::remove_file(&part);
        return Err("installer tidak cocok dengan sha512 di latest.yml".into());
    }
    std::fs::rename(&part, &keep).map_err(|e| e.to_string())
}

// Jalankan installer pasif lalu tutup Zenopod (installer menunggu / menutupnya, lalu /R membukanya lagi).
fn install(app: &AppHandle, relaunch: bool) {
    let version = status()["version"].as_str().unwrap_or("").to_string();
    let path = installer_path(&version);
    if version.is_empty() || !path.exists() {
        return;
    }
    let mut args = vec!["/P", "/UPDATE"];
    if relaunch {
        args.push("/R");
    }
    match std::process::Command::new(&path).args(&args).spawn() {
        Ok(_) => {
            set_status(json!({ "state": "installing", "version": version }));
            core::settings_changed(app);
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                app.exit(0);
            });
        }
        Err(error) => eprintln!("[zenopod] installer gagal dijalankan: {error}"),
    }
}

// Tray › Keluar: versi baru yang sudah siap dipasang sekalian (tanpa membuka Zenopod lagi).
// true = installer berjalan dan menutup Zenopod sendiri.
pub fn install_on_quit(app: &AppHandle) -> bool {
    if status()["state"] != "ready" {
        return false;
    }
    install(app, false);
    status()["state"] == "installing"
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

    #[test]
    fn reads_version_from_latest_yml() {
        assert_eq!(manifest_version("version: 0.16.8\nfiles: []").as_deref(), Some("0.16.8"));
        assert_eq!(manifest_version("path: x"), None);
    }

    #[test]
    fn reads_sha512_from_latest_yml() {
        let yml = "version: 0.16.2\nfiles:\n  - url: Zenopod-Setup-0.16.2.exe\n    sha512: abc+/=\n    size: 10\npath: Zenopod-Setup-0.16.2.exe\nsha512: abc+/=\nreleaseDate: '2026-12-30'\n";
        assert_eq!(manifest_sha512(yml).as_deref(), Some("abc+/="));
        assert_eq!(manifest_sha512("sha512: 'xyz'").as_deref(), Some("xyz"));
        assert_eq!(manifest_sha512("version: 1"), None);
    }
}
