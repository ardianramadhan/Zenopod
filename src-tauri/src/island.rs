// Jendela island: ukuran per keadaan, posisi (preset / geser bebas, gaya notch / pill), buka-tutup,
// antrean kartu peek, dan kursor untuk mata Zeno. Port dari bagian "Jendela kapsul" & "Kartu peek" main.js.

use crate::Core;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

pub const ISLAND: &str = "island";

// Persegi dalam satuan logis (DIP, sama dengan koordinat Electron): x, y, lebar, tinggi.
pub type Rect = (f64, f64, f64, f64);

#[derive(Default)]
pub struct Ui {
    pub expanded: bool,
    pub detail: bool,
    pub peek: Option<Value>,
    pub queue: VecDeque<Value>,
    pub peek_gen: u64,
    pub resize_gen: u64,
    pub bounds: Rect,
    // Skala DPI monitor tempat island berada (bounds dalam satuan logis monitor itu).
    pub scale: f64,
    // Dialog pilih file dari panel: jangan tutup panel saat fokus berpindah.
    pub keep_open: bool,
    // Sedang digeser (lihat drag_start).
    pub drag: Option<Drag>,
}

pub struct Drag {
    bounds: Rect,
    // Semua hitungan selama digeser memakai skala monitor awal (fisik = logis × scale).
    scale: f64,
    align: &'static str,
    valign: &'static str,
    snapped: Option<bool>,
}

// Lebar kapsul tertutup yang diminta renderer (baris lirik panjang); 0 = lebar biasa.
static PILL_WIDTH: AtomicU32 = AtomicU32::new(0);
const PILL_MAX: f64 = 460.0;

// Renderer meminta kapsul tertutup selebar `width` (dibatasi 236–460). true = berubah.
pub fn set_pill_width(width: f64) -> bool {
    let w = if width.is_finite() && width > size("collapsed").0 { width.min(PILL_MAX).round() as u32 } else { 0 };
    PILL_WIDTH.swap(w, Ordering::Relaxed) != w
}

fn size(state: &str) -> (f64, f64) {
    match state {
        "wide" => (f64::from(PILL_WIDTH.load(Ordering::Relaxed)), 40.0),
        // Mode game: kapsul mini (setengah lebar), supaya sesedikit mungkin menutupi layar game.
        "game" => (132.0, 40.0),
        "peek" => (388.0, 84.0),
        "peekTall" => (388.0, 122.0),
        "compact" => (580.0, 152.0),
        "expanded" => (580.0, 468.0),
        _ => (236.0, 40.0),
    }
}

pub fn current_state(ui: &Ui) -> &'static str {
    if ui.expanded {
        // Mode bioskop: island sendiri jadi layar video 16:9.
        return if crate::features::theater::active() {
            "theater"
        } else if ui.detail {
            "expanded"
        } else {
            "compact"
        };
    }
    match &ui.peek {
        Some(p) if p["actions"].as_array().is_some_and(|a| !a.is_empty()) => "peekTall",
        Some(_) => "peek",
        None if crate::features::live::gaming() => "game",
        None if PILL_WIDTH.load(Ordering::Relaxed) > 0 => "wide",
        None => "collapsed",
    }
}

pub fn emit(app: &AppHandle, channel: &str, payload: Value) {
    let _ = app.emit_to(ISLAND, channel, payload);
}

// ---------- Layar & posisi ----------

pub struct Screen {
    pub scale: f64,
    // Area kerja (tanpa taskbar) dalam satuan logis monitor ini (fisik / scale).
    work: Rect,
    top: f64,
    // Batas monitor dalam piksel fisik (koordinat global Windows), untuk mencari monitor sebuah titik.
    phys: Rect,
    primary: bool,
}

impl Screen {
    fn of(m: &tauri::Monitor, primary: bool) -> Screen {
        let s = m.scale_factor();
        let wa = m.work_area();
        let (pos, size) = (m.position(), m.size());
        Screen {
            scale: s,
            work: (wa.position.x as f64 / s, wa.position.y as f64 / s, wa.size.width as f64 / s, wa.size.height as f64 / s),
            top: pos.y as f64 / s,
            phys: (pos.x as f64, pos.y as f64, size.width as f64, size.height as f64),
            primary,
        }
    }

    fn fallback() -> Screen {
        Screen { scale: 1.0, work: (0.0, 0.0, 1920.0, 1040.0), top: 0.0, phys: (0.0, 0.0, 1920.0, 1080.0), primary: true }
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.phys.0 && x < self.phys.0 + self.phys.2 && y >= self.phys.1 && y < self.phys.1 + self.phys.3
    }

    // Jarak (fisik) dari titik ke monitor ini; 0 bila di dalamnya.
    fn distance(&self, x: f64, y: f64) -> f64 {
        let dx = (self.phys.0 - x).max(0.0).max(x - (self.phys.0 + self.phys.2));
        let dy = (self.phys.1 - y).max(0.0).max(y - (self.phys.1 + self.phys.3));
        dx.hypot(dy)
    }
}

// Monitor utama (posisi preset kiri/tengah/kanan atas selalu di sini, seperti versi Electron).
pub fn screen(app: &AppHandle) -> Screen {
    match app.primary_monitor().ok().flatten() {
        Some(m) => Screen::of(&m, true),
        None => Screen::fallback(),
    }
}

fn screens(app: &AppHandle) -> Vec<Screen> {
    let primary = app.primary_monitor().ok().flatten().map(|m| (*m.position(), *m.size()));
    let list: Vec<Screen> = app
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| Screen::of(m, primary == Some((*m.position(), *m.size()))))
        .collect();
    if list.is_empty() {
        vec![screen(app)]
    } else {
        list
    }
}

// Monitor yang memuat titik fisik (x, y), atau yang terdekat (titik di sela monitor / di luar layar).
fn screen_at(app: &AppHandle, x: f64, y: f64) -> Screen {
    let mut list = screens(app);
    if let Some(i) = list.iter().position(|s| s.contains(x, y)) {
        return list.swap_remove(i);
    }
    list.sort_by(|a, b| a.distance(x, y).total_cmp(&b.distance(x, y)));
    list.into_iter().next().unwrap_or_else(Screen::fallback)
}

// Monitor tempat island berada: posisi bebas (config.custom, satuan logis monitornya) di monitor yang
// memuatnya; posisi preset di monitor utama.
pub fn screen_for(app: &AppHandle, c: &Value) -> Screen {
    if !is_custom(c) {
        return screen(app);
    }
    let (x, y) = (c["custom"]["x"].as_f64().unwrap_or(0.0), c["custom"]["y"].as_f64().unwrap_or(0.0));
    let mut list = screens(app);
    if let Some(i) = list.iter().position(|s| s.contains(x * s.scale + 1.0, y * s.scale + 1.0)) {
        return list.swap_remove(i);
    }
    let primary_scale = list.iter().find(|s| s.primary).map_or(1.0, |s| s.scale);
    screen_at(app, x * primary_scale, y * primary_scale)
}

fn is_custom(c: &Value) -> bool {
    c["position"] == "custom" && c["custom"].is_object()
}

struct Layout {
    px: f64,
    py: f64,
    top: bool,
    left: bool,
    upper: bool,
}

// Posisi bebas: config.custom = titik kiri-atas kapsul kecil; panel membuka ke arah yang masih muat.
fn custom_layout(c: &Value, sc: &Screen) -> Layout {
    let (wx, wy, ww, wh) = sc.work;
    let (cw, ch) = size("collapsed");
    let (ew, eh) = size("expanded");
    let px = c["custom"]["x"].as_f64().unwrap_or(0.0).round().max(wx).min(wx + ww - cw);
    let py = c["custom"]["y"].as_f64().unwrap_or(0.0).round().max(wy).min(wy + wh - ch);
    Layout { px, py, top: py <= wy, left: px + ew <= wx + ww, upper: py + eh <= wy + wh }
}

// Gaya otomatis: menempel di tepi atas = notch, digeser ke bawah = pill.
fn is_notch(c: &Value, sc: &Screen) -> bool {
    c["island"] != "pill" && (!is_custom(c) || custom_layout(c, sc).top)
}

pub fn bounds_for(c: &Value, sc: &Screen, state: &str) -> Rect {
    // Mode bioskop yang sudah dipindah: di posisi pilihan pengguna; selain itu menempel di island.
    if state == "theater" {
        if let Some(b) = crate::features::theater::free_bounds(c, sc.work) {
            return b;
        }
    }
    let (w, h) = if state == "theater" { crate::features::theater::size(c, sc.work) } else { size(state) };
    if is_custom(c) {
        let l = custom_layout(c, sc);
        let x = if l.left { l.px } else { l.px + size("collapsed").0 - w };
        if is_notch(c, sc) {
            return (x, sc.top, w, h);
        }
        return (x, if l.upper { l.py } else { l.py + size("collapsed").1 - h }, w, h);
    }
    let (wx, wy, ww, _) = sc.work;
    let offset = c["offsetX"].as_f64().unwrap_or(0.0);
    let x = match c["position"].as_str().unwrap_or("") {
        "top-left" => wx + offset,
        "top-right" => wx + ww - w - offset,
        _ => wx + (ww - w) / 2.0 + offset,
    };
    if is_notch(c, sc) {
        (x.round(), sc.top, w, h)
    } else {
        (x.round(), wy + 6.0, w, h)
    }
}

fn align(c: &Value, sc: &Screen) -> &'static str {
    if is_custom(c) {
        return if custom_layout(c, sc).left { "left" } else { "right" };
    }
    match c["position"].as_str().unwrap_or("") {
        "top-left" => "left",
        "top-right" => "right",
        _ => "center",
    }
}

fn valign(c: &Value, sc: &Screen) -> &'static str {
    if is_custom(c) && !is_notch(c, sc) && !custom_layout(c, sc).upper {
        "bottom"
    } else {
        "top"
    }
}

// Pindah + ubah ukuran sekaligus (satu SetWindowPos), tetap paling atas, tanpa mengambil fokus.
fn place(win: &WebviewWindow, b: Rect, scale: f64) {
    #[cfg(windows)]
    if let Ok(hwnd) = win.hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE};
        let r = |v: f64| (v * scale).round() as i32;
        unsafe {
            SetWindowPos(hwnd.0 as _, HWND_TOPMOST, r(b.0), r(b.1), r(b.2), r(b.3), SWP_NOACTIVATE);
        }
    }
}

// Island kecil & diam: WebView2 diminta membuang cache (MemoryUsageTargetLevel Low); dibuka = normal lagi.
pub fn memory_level(app: &AppHandle, low: bool) {
    let Some(win) = app.get_webview_window(ISLAND) else { return };
    let _ = win.with_webview(move |webview| {
        #[cfg(windows)]
        unsafe {
            use webview2_com::Microsoft::Web::WebView2::Win32::{
                ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
            };
            use windows_core::Interface;
            let Ok(core) = webview.controller().CoreWebView2() else { return };
            let Ok(core19) = core.cast::<ICoreWebView2_19>() else { return };
            let level = if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
            let _ = core19.SetMemoryUsageTargetLevel(level);
        }
    });
}

// Seperti place(), tapi semua nilai sudah dalam piksel fisik.
fn place_phys(win: &WebviewWindow, p: Rect) {
    #[cfg(windows)]
    if let Ok(hwnd) = win.hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE};
        let r = |v: f64| v.round() as i32;
        unsafe {
            SetWindowPos(hwnd.0 as _, HWND_TOPMOST, r(p.0), r(p.1), r(p.2), r(p.3), SWP_NOACTIVATE);
        }
    }
}

fn apply(app: &AppHandle, b: Rect, scale: f64) {
    {
        let core = app.state::<Core>();
        let mut ui = core.ui.lock().unwrap();
        ui.bounds = b;
        ui.scale = scale;
    }
    if let Some(win) = app.get_webview_window(ISLAND) {
        place(&win, b, scale);
    }
}

pub fn target_bounds(app: &AppHandle) -> (Rect, f64) {
    let core = app.state::<Core>();
    let config = core.config.lock().unwrap().clone();
    let sc = screen_for(app, &config);
    let ui = core.ui.lock().unwrap();
    (bounds_for(&config, &sc, current_state(&ui)), sc.scale)
}

// Membesar langsung; mengecil setelah animasi CSS selesai (220 ms).
pub fn resize(app: &AppHandle) {
    // Sedang digeser: posisi dipegang drag_move; ukuran dirapikan lagi setelah dilepas.
    if app.state::<Core>().ui.lock().unwrap().drag.is_some() {
        return;
    }
    let (next, scale) = target_bounds(app);
    let core = app.state::<Core>();
    let (grow, gen) = {
        let mut ui = core.ui.lock().unwrap();
        ui.resize_gen += 1;
        (next.2 * next.3 >= ui.bounds.2 * ui.bounds.3, ui.resize_gen)
    };
    if grow {
        apply(app, next, scale);
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(220));
        if app.state::<Core>().ui.lock().unwrap().resize_gen != gen {
            return;
        }
        let (next, scale) = target_bounds(&app);
        apply(&app, next, scale);
    });
}

// ---------- Buka / tutup ----------

// Dikunci terbuka: penutupan otomatis diabaikan; penutupan sengaja (Esc, shortcut) memakai force.
pub fn set_expanded(app: &AppHandle, next: bool, focus: bool, force: bool) {
    let core = app.state::<Core>();
    let pinned = core.config.lock().unwrap()["panelPinned"] == json!(true);
    // Mode bioskop juga tidak tertutup otomatis (video ditonton sambil bekerja di jendela lain).
    if !next && (pinned || crate::features::theater::active()) && !force {
        return;
    }
    let win = app.get_webview_window(ISLAND);
    let mut dropped_peek = false;
    {
        let mut ui = core.ui.lock().unwrap();
        // Hover/klik selama digeser diabaikan (panel akan melompat ke posisi lama).
        if ui.drag.is_some() {
            return;
        }
        if next == ui.expanded {
            if next && focus {
                if let Some(w) = &win {
                    let _ = w.set_focus();
                }
            }
            return;
        }
        ui.expanded = next;
        if next {
            // Kartu peek biasa hilang saat panel dibuka; yang sticky (pengingat) ditunda.
            if let Some(peek) = ui.peek.take() {
                if peek["sticky"] == json!(true) {
                    ui.queue.push_front(peek);
                }
                ui.peek_gen += 1;
                dropped_peek = true;
            }
        } else {
            ui.detail = false;
        }
    }
    if dropped_peek {
        emit(app, "kapsul:peek", Value::Null);
    }
    emit(app, "kapsul:expanded", json!(next));
    memory_level(app, !next);
    resize(app);
    crate::features::expanded(app, next);
    if next && focus {
        if let Some(w) = &win {
            let _ = w.set_focus();
        }
    }
    if !next && !core.ui.lock().unwrap().queue.is_empty() {
        later(app, 260, next_peek);
    }
}

fn later(app: &AppHandle, ms: u64, f: fn(&AppHandle)) {
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(ms));
        f(&app);
    });
}

// ---------- Kartu peek ----------
// { id, kind, mood, app, title, body, icon, actions: [{id, label, primary}], sticky, seconds, ref, sound }

fn new_id() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{nanos:x}")
}

// Selama presentasi: kartu penting ditahan sampai selesai, sisanya tidak muncul.
const PRESENTING_KEEP: [&str; 8] = ["permission", "reminder", "prayer", "timer", "todo", "focus", "meeting", "battery"];
// Kartu yang tetap tampil selama main game (sama dengan GAME_KEEP di features/live.rs).
const GAME_KEEP: [&str; 5] = ["battery", "prayer", "reminder", "timer", "todo"];

// Jangan ganggu: saat lagu diputar dengan lirik atau sesi fokus berjalan, hanya kartu yang perlu
// segera dijawab / tepat waktu yang muncul. Sisanya tidak ditampilkan (notifikasi tetap di Kotak masuk).
const QUIET_KEEP: [&str; 10] = ["permission", "reminder", "prayer", "timer", "focus", "meeting", "battery", "charging", "bluetooth", "usb"];

pub fn quiet(app: &AppHandle) -> bool {
    crate::features::focus::focusing() || crate::features::lyrics::showing(app)
}

pub fn show_peek(app: &AppHandle, mut peek: Value) {
    let kind = peek["kind"].as_str().unwrap_or("").to_string();
    if crate::features::live::presenting() && !PRESENTING_KEEP.contains(&kind.as_str()) {
        if kind == "notification" {
            crate::features::live::hold_notification();
        }
        return;
    }
    // Main game: hanya baterai, sholat, pengingat, timer, tenggat tugas; notifikasi lain diringkas setelahnya.
    if crate::features::live::gaming() && !GAME_KEEP.contains(&kind.as_str()) {
        if kind == "notification" {
            crate::features::live::hold_notification();
        }
        return;
    }
    if quiet(app) && !QUIET_KEEP.contains(&kind.as_str()) {
        return;
    }
    if peek["id"].is_null() {
        peek["id"] = json!(new_id());
    }
    if peek["seconds"].is_null() {
        peek["seconds"] = json!(6);
    }
    let idle = {
        let core = app.state::<Core>();
        let mut ui = core.ui.lock().unwrap();
        // Izin Claude didahulukan dari kartu lain yang sedang antre.
        if peek["kind"] == "permission" {
            ui.queue.push_front(peek);
        } else {
            ui.queue.push_back(peek);
        }
        ui.peek.is_none()
    };
    if idle {
        next_peek(app);
    }
}

// Kartu penting yang tidak boleh terlewat: durasinya sendiri, tidak ikut setelan "Lama tampil".
const KEEP_DURATION: [&str; 5] = ["reminder", "prayer", "timer", "todo", "battery"];

// Lama kartu tampil: setelan Pengaturan › Notifikasi › Lama tampil untuk semua kartu biasa; kartu
// penting & kartu bertombol memakai durasinya sendiri.
fn peek_seconds(app: &AppHandle, peek: &Value) -> f64 {
    let own = peek["seconds"].as_f64().unwrap_or(6.0);
    let kind = peek["kind"].as_str().unwrap_or("");
    let has_actions = peek["actions"].as_array().is_some_and(|a| !a.is_empty());
    if KEEP_DURATION.contains(&kind) || has_actions {
        return own;
    }
    crate::core::config(app)["notifications"]["peekSeconds"].as_f64().filter(|s| *s > 0.0).unwrap_or(own)
}

pub fn next_peek(app: &AppHandle) {
    let core = app.state::<Core>();
    let (peek, gen) = {
        let mut ui = core.ui.lock().unwrap();
        // Kartu yang datang selama digeser / presentasi menunggu (drag_end & akhir presentasi memanggil next_peek).
        if ui.expanded || ui.peek.is_some() || ui.drag.is_some() || crate::features::live::presenting() {
            return;
        }
        let Some(peek) = ui.queue.pop_front() else { return };
        ui.peek = Some(peek.clone());
        ui.peek_gen += 1;
        (peek, ui.peek_gen)
    };
    emit(app, "kapsul:peek", peek.clone());
    resize(app);
    if peek["sticky"] != json!(true) {
        let seconds = peek_seconds(app, &peek);
        let app = app.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs_f64(seconds));
            if app.state::<Core>().ui.lock().unwrap().peek_gen == gen {
                end_peek(&app);
            }
        });
    }
}

pub fn end_peek(app: &AppHandle) {
    let core = app.state::<Core>();
    let more = {
        let mut ui = core.ui.lock().unwrap();
        if ui.peek.take().is_none() {
            return;
        }
        ui.peek_gen += 1;
        !ui.queue.is_empty()
    };
    emit(app, "kapsul:peek", Value::Null);
    resize(app);
    if more {
        later(app, 400, next_peek);
    }
}

pub fn current_peek(app: &AppHandle) -> Option<Value> {
    app.state::<Core>().ui.lock().unwrap().peek.clone()
}

// ---------- Keadaan untuk renderer ----------

pub fn public_state(app: &AppHandle) -> Value {
    let core = app.state::<Core>();
    let c = core.config.lock().unwrap().clone();
    let sc = screen_for(app, &c);
    let shortcut: Vec<String> = c["shortcut"]
        .as_str()
        .unwrap_or("")
        .split('+')
        .filter(|k| !k.is_empty())
        .map(|k| if k == "Control" { "Ctrl".to_string() } else { k.to_string() })
        .collect();
    let dev = &c["dev"];
    json!({
        "apps": crate::features::apps::public_items(app),
        "align": align(&c, &sc),
        "valign": valign(&c, &sc),
        "position": c["position"],
        "island": if is_notch(&c, &sc) { "notch" } else { "pill" },
        "notchInset": 0,
        "buddyName": c["buddy"]["name"],
        "chatReady": crate::features::chat::ready(app),
        "chatName": crate::features::chat::short_name(app),
        "devEnabled": dev["services"].as_array().is_some_and(|a| !a.is_empty()) || dev["projects"].as_array().is_some_and(|a| !a.is_empty()),
        "focus": c["focus"],
        "water": {
            "ml": c["wellness"]["waterMl"],
            "target": c["wellness"]["waterTargetMl"],
            "remind": c["wellness"]["water"],
            "minutes": c["wellness"]["waterMinutes"],
        },
        "sound": c["sound"],
        "ticker": c["ticker"],
        "lyrics": c["lyrics"],
        "clockMode": c["clockMode"],
        "panelPinned": c["panelPinned"],
        "battery": c["battery"],
        "userName": c["user"]["name"],
        "shortcut": shortcut,
        "platform": "win32",
    })
}

// ---------- Kursor: mata Zeno & tutup saat kursor keluar ----------

// Posisi kursor (relatif ke island) dikirim hanya saat bergerak dan dekat island; jauh = tanda aktivitas
// tiap detik. Panel terbuka lewat hover (tanpa fokus) ditutup ±0,4 dtk setelah kursor keluar.
const CURSOR_NEAR: f64 = 360.0;

fn left_button_down() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        return GetAsyncKeyState(VK_LBUTTON as i32) < 0;
    }
    #[allow(unreachable_code)]
    false
}

pub fn start_cursor_loop(app: AppHandle) {
    thread::spawn(move || {
        let mut last = (i32::MIN, i32::MIN);
        let mut far_sent = Instant::now() - Duration::from_secs(2);
        let mut outside = 0;
        let mut tick: u64 = 0;
        let mut released = 0;

        loop {
            thread::sleep(Duration::from_millis(60));
            tick += 1;
            let Some(win) = app.get_webview_window(ISLAND) else { continue };
            let Ok(pos) = app.cursor_position() else { continue };
            let (b, expanded, scale, dragging) = {
                let core = app.state::<Core>();
                let ui = core.ui.lock().unwrap();
                (ui.bounds, ui.expanded, ui.scale, ui.drag.is_some())
            };
            // Pengaman: tombol kiri sudah dilepas tapi island masih dianggap digeser (pesan "lepas" dari
            // halaman hilang) = selesaikan, supaya ukuran & posisi dirapikan lagi.
            if dragging && !left_button_down() {
                released += 1;
                if released >= 5 {
                    released = 0;
                    drag_end(&app);
                }
            } else {
                released = 0;
            }
            let (x, y) = (pos.x / scale, pos.y / scale);

            if expanded && tick % 3 == 0 {
                if win.is_focused().unwrap_or(false) {
                    outside = 0;
                } else {
                    let inside = x >= b.0 && x < b.0 + b.2 && y >= b.1 - 6.0 && y < b.1 + b.3;
                    outside = if inside { 0 } else { outside + 1 };
                    if outside >= 2 {
                        outside = 0;
                        set_expanded(&app, false, false, false);
                    }
                }
            } else if !expanded {
                outside = 0;
            }

            let key = (x as i32, y as i32);
            if key == last {
                continue;
            }
            last = key;
            let near = expanded || (x > b.0 - CURSOR_NEAR && x < b.0 + b.2 + CURSOR_NEAR && y < b.1 + b.3 + CURSOR_NEAR);
            if near {
                emit(&app, "kapsul:cursor", json!({ "x": x - b.0, "y": y - b.1 }));
            } else if far_sent.elapsed() > Duration::from_secs(1) {
                far_sent = Instant::now();
                emit(&app, "kapsul:cursor", json!({ "far": true }));
            }
        }
    });
}

// Aplikasi lain (video layar penuh, rapat) bisa merebut posisi paling atas: tiap 4 detik island
// ditaruh di atas lagi tanpa mengambil fokus. Kecuali saat main game: merebut posisi di atas game layar
// penuh membuat layarnya berkedip / tersendat.
pub fn guard_topmost(app: AppHandle) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(4));
        if crate::features::live::gaming() {
            continue;
        }
        let (b, scale) = {
            let core = app.state::<Core>();
            let ui = core.ui.lock().unwrap();
            (ui.bounds, ui.scale)
        };
        if let Some(win) = app.get_webview_window(ISLAND) {
            place(&win, b, scale);
        }
    });
}

// ---------- Geser island ----------
// Dekat tepi atas = menempel (jadi notch), lebih ke bawah = melayang (pill). Dilepas dekat kiri/tengah/kanan
// atas = kembali ke posisi preset itu; di tempat lain disimpan sebagai posisi bebas (config.custom).

const SNAP_TOP: f64 = 28.0;

pub fn drag_start(app: &AppHandle) {
    let core = app.state::<Core>();
    let config = core.config.lock().unwrap().clone();
    let sc = screen_for(app, &config);
    let mut ui = core.ui.lock().unwrap();
    ui.resize_gen += 1; // batalkan pengecilan yang tertunda
    let scale = ui.scale;
    ui.drag = Some(Drag { bounds: ui.bounds, scale, align: align(&config, &sc), valign: valign(&config, &sc), snapped: None });
}

// Titik kiri-atas kapsul kecil dari posisi jendela sekarang.
fn pill_point(d: &Drag, b: Rect) -> (f64, f64) {
    let (pw, ph) = size("collapsed");
    let px = match d.align {
        "right" => b.0 + b.2 - pw,
        "center" => b.0 + (b.2 - pw) / 2.0,
        _ => b.0,
    };
    let py = if d.valign == "bottom" { b.1 + b.3 - ph } else { b.1 };
    (px, py)
}

pub fn drag_move(app: &AppHandle, dx: f64, dy: f64) {
    if !dx.is_finite() || !dy.is_finite() {
        return;
    }
    let core = app.state::<Core>();
    let pill_only = core.config.lock().unwrap()["island"] == "pill";
    let Some((bounds, scale, point)) = core.ui.lock().unwrap().drag.as_ref().map(|d| {
        let next = ((d.bounds.0 + dx).round(), (d.bounds.1 + dy).round(), d.bounds.2, d.bounds.3);
        (next, d.scale, pill_point(d, next))
    }) else {
        return;
    };
    // Monitor di bawah kapsul (bisa monitor lain): dekat tepi atasnya = menempel ke situ.
    let sc = screen_at(app, point.0 * scale, point.1 * scale);
    let work_top = sc.work.1 * sc.scale / scale;
    let mut next = bounds;
    let snapped = !pill_only && point.1 - work_top < SNAP_TOP;
    if snapped {
        next.1 = work_top;
    }
    let changed = {
        let mut ui = core.ui.lock().unwrap();
        let Some(d) = ui.drag.as_mut() else { return };
        let changed = d.snapped != Some(snapped);
        d.snapped = Some(snapped);
        ui.bounds = next;
        changed.then_some(snapped)
    };
    if let Some(win) = app.get_webview_window(ISLAND) {
        // Posisi tetap dalam skala awal (mengikuti kursor), ukuran mengikuti skala monitor di bawah kapsul
        // supaya isi tidak bergeser / terpotong saat melintas ke monitor dengan skala DPI lain.
        place_phys(&win, (next.0 * scale, next.1 * scale, next.2 * sc.scale, next.3 * sc.scale));
    }
    if let Some(snapped) = changed {
        emit(app, "kapsul:island-preview", json!(if snapped { "notch" } else { "pill" }));
    }
}

fn preset_x(preset: &str, work: Rect) -> f64 {
    let w = size("collapsed").0;
    match preset {
        "top-left" => work.0 + 12.0,
        "top-right" => work.0 + work.2 - w - 160.0,
        _ => work.0 + (work.2 - w) / 2.0,
    }
}

pub fn drag_end(app: &AppHandle) {
    let core = app.state::<Core>();
    let (point, scale) = {
        let mut ui = core.ui.lock().unwrap();
        let Some(d) = ui.drag.take() else { return };
        (pill_point(&d, ui.bounds), d.scale)
    };
    // Monitor tempat kapsul dilepas; posisi disimpan dalam satuan logis monitor itu.
    let sc = screen_at(app, point.0 * scale, point.1 * scale);
    let (px, py) = (point.0 * scale / sc.scale, point.1 * scale / sc.scale);
    let pill_only = core.config.lock().unwrap()["island"] == "pill";
    let work = sc.work;
    let top = py - work.1 < SNAP_TOP || py < work.1;
    let mut patch = None;
    if top && sc.primary {
        for preset in ["top-left", "top-center", "top-right"] {
            if (px - preset_x(preset, work)).abs() < 60.0 {
                patch = Some(json!({ "position": preset, "offsetX": crate::config::default_offset(preset) }));
                break;
            }
        }
    }
    let patch = patch.unwrap_or_else(|| {
        let y = if top && !pill_only { work.1 } else { py.max(work.1) };
        json!({ "position": "custom", "custom": { "x": px.round(), "y": y.round() } })
    });
    crate::core::save_config(app, patch);
    if !core.ui.lock().unwrap().queue.is_empty() {
        later(app, 300, next_peek);
    }
}
