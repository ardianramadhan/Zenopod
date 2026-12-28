// Video YouTube & mode bioskop. main.js: Mode bioskop, yt-info/yt-open.
// Mode bioskop: island sendiri jadi layar video 16:9 (lebar diatur pengguna, bisa dipindah bebas).
// Ukuran & posisi jendela dihitung di sini (size, free_bounds); island.rs memakainya untuk keadaan 'theater'.

use super::Feature;
use crate::core::{self, arg_bool, arg_num, arg_str};
use crate::island::{self, Rect};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager};

const MIN: f64 = 360.0;
const MAX: f64 = 1280.0;

static ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Gesture {
    // Lebar saat mulai diubah lewat gagang sudut, faktor arah, dan lebar sementara selama digeser.
    resize_from: Option<(f64, f64)>,
    live_width: Option<f64>,
    // Posisi jendela saat video mulai diseret.
    move_from: Option<Rect>,
}

static GESTURE: Mutex<Gesture> = Mutex::new(Gesture { resize_from: None, live_width: None, move_from: None });

pub struct Theater;

impl Feature for Theater {
    fn name(&self) -> &'static str {
        "theater"
    }

    fn ready(&self, app: &AppHandle) {
        // Island dimuat ulang: renderer mulai tanpa video.
        if ACTIVE.swap(false, Ordering::SeqCst) {
            island::resize(app);
        }
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            "kapsul:theater" => set(app, arg_bool(args, 0)),
            "kapsul:theater-move" => move_video(app, &arg_str(args, 0), arg_num(args, 1), arg_num(args, 2), arg_bool(args, 3)),
            "kapsul:theater-resize" => resize_video(app, &arg_str(args, 0), arg_num(args, 1)),
            "kapsul:yt-open" => {
                let id = arg_str(args, 0);
                let seconds = arg_num(args, 1);
                if valid_id(&id) {
                    let at = if seconds.is_finite() && seconds > 0.0 { format!("&t={}s", seconds.floor()) } else { String::new() };
                    super::shelf::shell_open(&format!("https://www.youtube.com/watch?v={id}{at}"));
                }
            }
            _ => return false,
        }
        true
    }

    fn invoke(&self, _app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        match channel {
            "kapsul:yt-info" => Some(yt_info(&arg_str(args, 0)).unwrap_or(Value::Null)),
            _ => None,
        }
    }

    // Panel ditutup (Esc, shortcut, tray): mode bioskop ikut selesai.
    fn expanded(&self, app: &AppHandle, open: bool) {
        if open || !ACTIVE.swap(false, Ordering::SeqCst) {
            return;
        }
        send_theater(app);
        // Video yang dipindah bebas: island langsung kembali ke tempatnya (tanpa menyusut di tempat video).
        if has_pos(&core::config(app)) {
            place_now(app);
        }
    }
}

// ---------- Untuk island.rs ----------

pub fn active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

// Ukuran jendela: lebar dibatasi layar, tinggi mengikuti 16:9 (+ 12px tepi transparan jendela).
// work = area kerja layar utama (satuan logis).
pub fn size(config: &Value, work: Rect) -> (f64, f64) {
    let wanted = GESTURE.lock().unwrap().live_width.or_else(|| config["theaterWidth"].as_f64());
    size_for(wanted, work)
}

pub fn size_for(width: Option<f64>, work: Rect) -> (f64, f64) {
    let width = width.filter(|w| w.is_finite() && *w != 0.0).unwrap_or(640.0);
    let w = MIN.max(width.min(MAX).min(work.2 - 24.0).min((work.3 - 24.0) * 16.0 / 9.0)).round();
    (w, (((w - 12.0) * 9.0) / 16.0).round() + 12.0)
}

fn has_pos(config: &Value) -> bool {
    config["theaterPos"]["x"].is_number() && config["theaterPos"]["y"].is_number()
}

// Mode bioskop yang sudah dipindah: di posisi pilihan pengguna (tetap di dalam area kerja).
// Untuk bounds_for("theater") di island.rs.
#[allow(dead_code)]
pub fn free_bounds(config: &Value, work: Rect) -> Option<Rect> {
    if !has_pos(config) {
        return None;
    }
    let (w, h) = size(config, work);
    let x = config["theaterPos"]["x"].as_f64()?;
    let y = config["theaterPos"]["y"].as_f64()?;
    Some((x.min(work.0 + work.2 - w).max(work.0).round(), y.min(work.1 + work.3 - h).max(work.1).round(), w, h))
}

// ---------- Jendela ----------

fn send_theater(app: &AppHandle) {
    core::emit(app, "kapsul:theater", json!({ "on": active(), "free": has_pos(&core::config(app)) }));
}

fn work_area(app: &AppHandle) -> Rect {
    match app.primary_monitor().ok().flatten() {
        Some(m) => {
            let s = m.scale_factor();
            let wa = m.work_area();
            (wa.position.x as f64 / s, wa.position.y as f64 / s, wa.size.width as f64 / s, wa.size.height as f64 / s)
        }
        None => (0.0, 0.0, 1920.0, 1040.0),
    }
}

// Pindah + ubah ukuran langsung (seperti win.setBounds), tetap paling atas tanpa mengambil fokus.
fn place(app: &AppHandle, b: Rect) {
    let scale = island::screen(app).scale;
    app.state::<crate::Core>().ui.lock().unwrap().bounds = b;
    let Some(win) = app.get_webview_window(island::ISLAND) else { return };
    if let Ok(hwnd) = win.hwnd() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE};
        let r = |v: f64| (v * scale).round() as i32;
        unsafe {
            let _ = SetWindowPos(HWND(hwnd.0 as _), Some(HWND_TOPMOST), r(b.0), r(b.1), r(b.2), r(b.3), SWP_NOACTIVATE);
        }
    }
}

// Ukuran untuk keadaan sekarang, tanpa jeda animasi penyusutan.
fn place_now(app: &AppHandle) {
    let (b, _) = island::target_bounds(app);
    place(app, b);
}

fn set(app: &AppHandle, on: bool) {
    if ACTIVE.swap(on, Ordering::SeqCst) == on {
        return;
    }
    send_theater(app);
    if on && !core::island_expanded(app) {
        core::set_expanded(app, true, false, true);
    } else if !on && has_pos(&core::config(app)) {
        // Keluar dari posisi bebas: langsung kembali ke island.
        place_now(app);
    } else {
        island::resize(app);
    }
}

// Seret video: jendela ikut kursor; dilepas = posisi disimpan (island kecil tetap di tempatnya).
fn move_video(app: &AppHandle, phase: &str, dx: f64, dy: f64, moved: bool) {
    if !active() {
        return;
    }
    let mut gesture = GESTURE.lock().unwrap();
    if phase == "start" {
        gesture.move_from = Some(app.state::<crate::Core>().ui.lock().unwrap().bounds);
        return;
    }
    let Some(from) = gesture.move_from else { return };
    let num = |v: f64| if v.is_finite() { v } else { 0.0 };
    if phase == "move" {
        drop(gesture);
        place(app, ((from.0 + num(dx)).round(), (from.1 + num(dy)).round(), from.2, from.3));
        return;
    }
    gesture.move_from = None;
    drop(gesture);
    if !moved {
        return;
    }
    let b = app.state::<crate::Core>().ui.lock().unwrap().bounds;
    core::write_config(app, json!({ "theaterPos": { "x": b.0.round(), "y": b.1.round() } }));
    place_now(app);
    send_theater(app);
}

// Gagang sudut: dx = geseran horizontal kursor sejak mulai. Island di tengah melebar ke dua sisi (x2),
// island di kanan melebar ke kiri (gagang di sudut kiri bawah).
fn resize_video(app: &AppHandle, phase: &str, dx: f64) {
    if !active() {
        return;
    }
    let config = core::config(app);
    let work = work_area(app);
    if phase == "start" {
        let factor = if has_pos(&config) {
            1.0
        } else {
            match island::public_state(app)["align"].as_str() {
                Some("center") => 2.0,
                Some("right") => -1.0,
                _ => 1.0,
            }
        };
        let from = size(&config, work).0;
        GESTURE.lock().unwrap().resize_from = Some((from, factor));
        return;
    }
    let Some((from, factor)) = GESTURE.lock().unwrap().resize_from else { return };
    let dx = if dx.is_finite() { dx } else { 0.0 };
    let width = size_for(Some(from + factor * dx), work).0;
    GESTURE.lock().unwrap().live_width = Some(width);
    place_now(app);
    if phase == "end" {
        core::write_config(app, json!({ "theaterWidth": width }));
        let mut gesture = GESTURE.lock().unwrap();
        gesture.resize_from = None;
        gesture.live_width = None;
    }
}

// ---------- YouTube ----------

// Id video YouTube: tepat 11 karakter [A-Za-z0-9_-].
pub fn valid_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

// Judul & channel lewat oEmbed (tanpa API key).
fn yt_info(id: &str) -> Option<Value> {
    if !valid_id(id) {
        return None;
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(8))).build().into();
    let url = format!("https://www.youtube.com/oembed?format=json&url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3D{id}");
    let data: Value = agent.get(&url).call().ok()?.body_mut().read_json().ok()?;
    let text = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    Some(json!({ "title": text(&data["title"]), "author": text(&data["author_name"]) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = (0.0, 0.0, 1920.0, 1040.0);

    #[test]
    fn ukuran_16_9_dibatasi_layar() {
        assert_eq!(size_for(Some(640.0), WORK), (640.0, 365.0));
        assert_eq!(size_for(None, WORK), (640.0, 365.0));
        assert_eq!(size_for(Some(100.0), WORK).0, 360.0);
        assert_eq!(size_for(Some(5000.0), WORK).0, 1280.0);
        // Layar kecil: dibatasi lebar & tinggi area kerja.
        assert_eq!(size_for(Some(1280.0), (0.0, 0.0, 800.0, 600.0)).0, 776.0);
    }

    #[test]
    fn posisi_bebas_tetap_di_dalam_layar() {
        let config = json!({ "theaterWidth": 640, "theaterPos": { "x": 5000, "y": -50 } });
        assert_eq!(free_bounds(&config, WORK), Some((1280.0, 0.0, 640.0, 365.0)));
        assert_eq!(free_bounds(&json!({ "theaterPos": null }), WORK), None);
    }

    #[test]
    fn id_youtube() {
        assert!(valid_id("dQw4w9WgXcQ"));
        assert!(!valid_id("dQw4w9WgXc"));
        assert!(!valid_id("dQw4w9WgXc/"));
    }
}
