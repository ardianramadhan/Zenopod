// Ambil teks dari layar (OCR). main.js: Ambil teks dari layar (startSnip, snip:done, onOcr, registerOcrShortcut).
// Tangkap layar di bawah kursor (GDI) → jendela "snip" pilih area (renderer/snip.html) → potong → OCR Windows
// (modul native: "ocr <id> <file>") → clipboard + kartu peek dengan tombol "Ambil lagi".

pub mod imaging;

use super::Feature;
use crate::core::{self, arg};
use imaging::{Format, Pixels};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const LABEL: &str = "snip";

// Tangkapan yang sedang dipilih: piksel fisik + lebar logis layar (untuk skala kotak CSS → piksel).
struct Shot {
    image: Pixels,
    logical_width: f64,
}

static SHOT: Mutex<Option<Shot>> = Mutex::new(None);
// id → file gambar sementara.
static JOBS: Mutex<Option<HashMap<String, PathBuf>>> = Mutex::new(None);
static SHORTCUT: Mutex<Option<String>> = Mutex::new(None);
// Sedang menangkap / jendela pilih area terbuka.
static BUSY: AtomicBool = AtomicBool::new(false);
// Jendela sudah tampil (blur sebelum tampil tidak menutupnya).
static SHOWN: AtomicBool = AtomicBool::new(false);

pub struct Snip;

impl Feature for Snip {
    fn name(&self) -> &'static str {
        "snip"
    }

    fn start(&self, app: &AppHandle) {
        register_shortcut(app);
    }

    fn config_changed(&self, app: &AppHandle) {
        register_shortcut(app);
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            "kapsul:snip" => later(app, 250),
            "snip:done" => done(app, &arg(args, 0)),
            _ => return false,
        }
        true
    }

    fn bridge(&self, app: &AppHandle, message: &Value) {
        if message["type"] == "ocr" {
            on_ocr(app, message);
        }
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "ocr" {
            return None;
        }
        if action == "again" {
            later(app, 300);
        }
        Some(false)
    }
}

fn later(app: &AppHandle, ms: u64) {
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(ms));
        start_snip(&app);
    });
}

// Shortcut global config.ocr.shortcut (mis. "Control+Alt+O"); kosong = tanpa shortcut.
fn register_shortcut(app: &AppHandle) {
    let wanted = core::config(app)["ocr"]["shortcut"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let mut current = SHORTCUT.lock().unwrap();
    if *current == wanted {
        return;
    }
    if let Some(old) = current.take() {
        let _ = app.global_shortcut().unregister(old.as_str());
    }
    let Some(wanted) = wanted else { return };
    let handle = app.clone();
    match app.global_shortcut().on_shortcut(wanted.as_str(), move |_app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            start_snip(&handle);
        }
    }) {
        Ok(()) => *current = Some(wanted),
        Err(error) => eprintln!("[zenopod] shortcut ambil teks {wanted} tidak bisa dipakai: {error}"),
    }
}

fn peek(app: &AppHandle, mood: &str, title: &str, body: &str) {
    core::show_peek(app, json!({ "kind": "ocr", "mood": mood, "app": "Ambil teks", "title": title, "body": body, "seconds": 6 }));
}

// Mulai ambil teks: tidak memblokir pemanggil (tangkap layar & jendela dibuat di thread latar).
pub fn start_snip(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(LABEL) {
        let _ = win.set_focus();
        return;
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        if !open(&app) {
            BUSY.store(false, Ordering::SeqCst);
        }
    });
}

fn island_hwnd(app: &AppHandle) -> Option<windows::Win32::Foundation::HWND> {
    let win = app.get_webview_window(crate::island::ISLAND)?;
    win.hwnd().ok().map(|h| windows::Win32::Foundation::HWND(h.0 as _))
}

// Tangkap layar tempat kursor berada, lalu buka jendela pilih area di atasnya. false = gagal.
fn open(app: &AppHandle) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE, SW_SHOWNA};

    core::set_expanded(app, false, false, true);
    let monitors = app.available_monitors().unwrap_or_default();
    let cursor = app.cursor_position().ok();
    let monitor = cursor
        .and_then(|c| {
            monitors.iter().find(|m| {
                let (p, s) = (m.position(), m.size());
                c.x >= p.x as f64 && c.x < p.x as f64 + s.width as f64 && c.y >= p.y as f64 && c.y < p.y as f64 + s.height as f64
            })
        })
        .cloned()
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        peek(app, "confused", "Layar tidak bisa ditangkap", "Coba lagi sebentar lagi.");
        return false;
    };
    let (pos, size, scale) = (*monitor.position(), *monitor.size(), monitor.scale_factor());

    // Kapsul disembunyikan sebentar supaya tidak ikut tertangkap.
    let island = island_hwnd(app);
    if let Some(hwnd) = island {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        thread::sleep(Duration::from_millis(80));
    }
    let image = imaging::capture_screen(pos.x, pos.y, size.width, size.height);
    if let Some(hwnd) = island {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNA);
        }
    }
    let Some(image) = image else {
        peek(app, "confused", "Layar tidak bisa ditangkap", "Coba lagi sebentar lagi.");
        return false;
    };
    // Layar beku hanya untuk dilihat: JPEG jauh lebih kecil & cepat dari PNG; potongan OCR memakai piksel asli.
    let Some(jpeg) = imaging::encode(&image, Format::Jpeg(0.92), None) else {
        peek(app, "confused", "Layar tidak bisa ditangkap", "Coba lagi sebentar lagi.");
        return false;
    };
    let data_url = imaging::data_url("image/jpeg", &jpeg);
    *SHOT.lock().unwrap() = Some(Shot { image, logical_width: size.width as f64 / scale });
    SHOWN.store(false, Ordering::SeqCst);

    let loaded = app.clone();
    let built = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("snip.html".into()))
        .additional_browser_args(&crate::browser_args())
        .title("Ambil teks dari layar")
        .position(pos.x as f64 / scale, pos.y as f64 / scale)
        .inner_size(size.width as f64 / scale, size.height as f64 / scale)
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .background_color(tauri::window::Color(0, 0, 0, 255))
        .on_page_load(move |win, payload| {
            if payload.event() != tauri::webview::PageLoadEvent::Finished {
                return;
            }
            let (app, win, data_url) = (loaded.clone(), win.clone(), data_url.clone());
            // Listener window.snip.onImage terdaftar secara asinkron: beri jeda sebelum gambar dikirim.
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(150));
                let _ = app.emit_to(LABEL, "snip:image", data_url);
                let _ = win.set_position(PhysicalPosition::new(pos.x, pos.y));
                let _ = win.set_size(PhysicalSize::new(size.width, size.height));
                let _ = win.show();
                let _ = win.set_focus();
                SHOWN.store(true, Ordering::SeqCst);
            });
        })
        .build();
    let win = match built {
        Ok(win) => win,
        Err(error) => {
            eprintln!("[zenopod] jendela ambil teks: {error}");
            *SHOT.lock().unwrap() = None;
            return false;
        }
    };
    let closing = app.clone();
    win.on_window_event(move |event| match event {
        WindowEvent::Focused(false) if SHOWN.load(Ordering::SeqCst) => close(&closing),
        WindowEvent::Destroyed => BUSY.store(false, Ordering::SeqCst),
        _ => {}
    });
    true
}

fn close(app: &AppHandle) {
    SHOWN.store(false, Ordering::SeqCst);
    if let Some(win) = app.get_webview_window(LABEL) {
        let _ = win.destroy();
    }
}

// Kotak dari snip.js (piksel CSS jendela) → potong, perbesar teks kecil, simpan PNG sementara, kirim ke OCR.
fn done(app: &AppHandle, rect: &Value) {
    let shot = SHOT.lock().unwrap().take();
    close(app);
    let Some(shot) = shot else { return };
    if !rect.is_object() {
        return;
    }
    let scale = shot.image.width as f64 / shot.logical_width;
    let num = |key: &str| rect[key].as_f64().unwrap_or(f64::NAN);
    let (x, y) = ((num("x") * scale).round().max(0.0), (num("y") * scale).round().max(0.0));
    let (w, h) = ((num("width") * scale).round(), (num("height") * scale).round());
    if !(w > 4.0 && h > 4.0) {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        let Some(part) = shot.image.crop(x as u32, y as u32, w as u32, h as u32) else { return };
        // Teks kecil lebih mudah dibaca OCR kalau gambarnya diperbesar.
        let scale = (part.height < 120).then_some((part.width * 2, part.height * 2));
        let Some(png) = imaging::encode(&part, Format::Png, scale) else { return };
        let id = core::new_id()[..8].to_string();
        let file = std::env::temp_dir().join(format!("zenopod-ocr-{id}.png"));
        if let Err(error) = std::fs::write(&file, png) {
            eprintln!("[zenopod] simpan potongan layar: {error}");
            return;
        }
        JOBS.lock().unwrap().get_or_insert_with(HashMap::new).insert(id.clone(), file.clone());
        core::bridge(&app, &format!("ocr {id} {}", file.display()));
        thread::sleep(Duration::from_secs(20));
        let _ = std::fs::remove_file(&file);
        if take_job(&id).is_some() {
            peek(&app, "confused", "Teksnya tidak terbaca", "Helper Windows tidak menjawab. Coba lagi ya.");
        }
    });
}

fn take_job(id: &str) -> Option<PathBuf> {
    JOBS.lock().unwrap().as_mut()?.remove(id)
}

fn ocr_peek(app: &AppHandle, mood: &str, title: &str, body: &str, sound: Option<&str>) {
    let mut card = json!({
        "kind": "ocr",
        "mood": mood,
        "app": "Ambil teks dari layar",
        "title": title,
        "body": body,
        "seconds": 8,
        "actions": [{ "id": "again", "label": "Ambil lagi" }, { "id": "ok", "label": "Oke", "primary": true }],
    });
    if let Some(sound) = sound {
        card["sound"] = json!(sound);
    }
    core::show_peek(app, card);
}

// Ringkasan untuk kartu: spasi dirapatkan, maksimal 160 karakter.
pub fn summary(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect()
}

fn on_ocr(app: &AppHandle, message: &Value) {
    let id = match &message["id"] {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    let Some(file) = take_job(&id) else { return };
    // Gambar potongan layar tidak disimpan (modul native juga menghapusnya; ini cadangan).
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(1));
        let _ = std::fs::remove_file(file);
    });
    if let Some(error) = message["error"].as_str().filter(|e| !e.is_empty()) {
        eprintln!("[zenopod] ocr gagal: {error}");
        if error == "no-language" {
            ocr_peek(app, "confused", "Paket OCR Windows belum ada", "Tambahkan bahasa Inggris di Pengaturan Windows › Waktu & bahasa › Bahasa, lalu coba lagi.", None);
        } else {
            ocr_peek(app, "confused", "Teksnya tidak terbaca", "Coba pilih area yang lebih pas ya.", None);
        }
        return;
    }
    let text = message["text"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() {
        ocr_peek(app, "confused", "Tidak ada teks di area itu", "Coba pilih area yang berisi tulisan ya.", None);
        return;
    }
    super::clipboard::write_text(&text);
    super::stats::add(app, "ocr");
    let lines = text.split('\n').count();
    ocr_peek(app, "happy", &format!("Teks tersalin · {lines} baris"), &summary(&text), Some("pop"));
}

#[cfg(test)]
mod tests {
    #[test]
    fn ringkasan_kartu() {
        assert_eq!(super::summary("  satu\n dua\t tiga "), "satu dua tiga");
        assert_eq!(super::summary(&"a".repeat(300)).len(), 160);
    }
}
