// Aktivitas live: privasi mic/kamera, rapat (durasi + bisukan mic), unduhan di folder Downloads, Bluetooth,
// USB/drive, dan mode presentasi. main.js: Aktivitas live, Bluetooth, USB, Mode presentasi.
// Kecepatan internet (kapsul:net) sudah dikirim bridge.rs.

use super::Feature;
use crate::core::{self, arg_bool, arg_str};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Manager};

pub struct Live;

// Daftar berurutan dengan kunci unik (pengganti Map di main.js: urutan pertama dipertahankan).
type Keyed = Vec<(String, Value)>;

#[derive(Default)]
struct State {
    mic: Vec<String>,
    camera: Vec<String>,
    // Mikrofon dipakai aplikasi rapat/panggilan: (nama aplikasi, sejak ms).
    meeting: Option<(String, i64)>,
    // Jadwal "rapat selesai" yang sedang menunggu (generasi; None = tidak ada).
    meeting_end: Option<u64>,
    downloads: Vec<(String, Download)>,
    recently_finished: i64,
    // None = daftar pertama (yang sudah tersambung tidak dianggap baru).
    bluetooth: Option<Keyed>,
    bt_low: HashMap<String, i64>,
    // Perangkat suara keluaran sekarang (id, nama) dan kartu earbuds terakhir per perangkat (nama kecil → ms),
    // supaya kejadian Bluetooth yang menyusul beberapa detik kemudian tidak memunculkan kartu ganda.
    output: Option<(String, String)>,
    audio_shown: HashMap<String, (i64, bool)>,
    usb_devices: Option<Keyed>,
    usb_drives: Option<Keyed>,
    // Mode game: nama game layar penuh yang sedang di depan.
    game: Option<String>,
    // Mode presentasi.
    reason: Option<String>,
    auto: Option<String>,
    manual: bool,
    mirrored: bool,
}

#[derive(Clone)]
struct Download {
    name: String,
    bytes: u64,
    speed: f64,
    at: i64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static PRESENTING: AtomicBool = AtomicBool::new(false);
static HELD: AtomicU32 = AtomicU32::new(0);
static GEN: AtomicU64 = AtomicU64::new(0);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(State::default))
}

impl Feature for Live {
    fn name(&self) -> &'static str {
        "live"
    }

    fn start(&self, app: &AppHandle) {
        if let Ok(dir) = app.path().download_dir() {
            let watcher = app.clone();
            thread::spawn(move || watch_downloads(&watcher, &dir));
        }
        // Layar diduplikasi ke proyektor (padanan event display-added/removed di main.js): diperiksa berkala.
        let screens = app.clone();
        thread::spawn(move || loop {
            let mirrored = displays_mirrored(&screens);
            if with(|s| std::mem::replace(&mut s.mirrored, mirrored)) != mirrored {
                update_presenting(&screens);
            }
            thread::sleep(Duration::from_secs(3));
        });
    }

    fn ready(&self, app: &AppHandle) {
        let reason = with(|s| s.reason.clone());
        core::emit(app, "kapsul:presenting", json!({ "on": presenting(), "reason": reason }));
        core::emit(app, "kapsul:gaming", json!({ "on": gaming(), "name": with(|s| s.game.clone()) }));
        send_devices(app);
        send_live(app);
    }

    fn config_changed(&self, app: &AppHandle) {
        update_presenting(app);
        update_gaming(app);
        send_live(app);
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            "kapsul:mic-mute" => set_mic_muted(app, arg_bool(args, 0)),
            "kapsul:drive" => {
                let letter = arg_str(args, 1);
                let known = with(|s| s.usb_drives.as_ref().is_some_and(|d| d.iter().any(|(l, _)| *l == letter)));
                if known {
                    match arg_str(args, 0).as_str() {
                        "open" => open_drive(app, &letter),
                        "eject" => eject_drive(app, &letter),
                        _ => {}
                    }
                }
            }
            _ => return false,
        }
        true
    }

    fn bridge(&self, app: &AppHandle, message: &Value) {
        match message["type"].as_str().unwrap_or("") {
            "privacy" => on_privacy(app, message),
            "usb" => on_usb(app, message),
            "bluetooth" => on_bluetooth(app, &list(&message["devices"])),
            "game" => {
                let name = message["name"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
                with(|s| s.game = name);
                update_gaming(app);
            }
            "presenting" => {
                let reason = match &message["reason"] {
                    Value::Null => None,
                    Value::String(s) if s.is_empty() => None,
                    Value::String(s) => Some(s.clone()),
                    other => Some(other.to_string()),
                };
                with(|s| s.auto = reason);
                update_presenting(app);
            }
            "quick" => {
                on_output(app, message);
                // bridge.rs menyimpan keadaan baru sesudah pesan ini diteruskan: kirim ulang sesaat lagi.
                if mic_muted(app) != (message["micMuted"] == json!(true)) {
                    let app = app.clone();
                    thread::spawn(move || {
                        thread::sleep(Duration::from_millis(50));
                        send_live(&app);
                    });
                }
            }
            _ => {}
        }
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        let target = peek["ref"].as_str().unwrap_or("");
        match (peek["kind"].as_str().unwrap_or(""), action) {
            ("meeting", "mute") => set_mic_muted(app, !mic_muted(app)),
            ("download", "open") => {
                let _ = Command::new("explorer.exe").arg(target).spawn();
            }
            ("download", "folder") => show_in_folder(target),
            ("drive", "open") => open_drive(app, target),
            ("drive", "eject") => eject_drive(app, target),
            _ => return None,
        }
        Some(false)
    }
}

fn list(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items.clone(),
        Value::Null => Vec::new(),
        other => vec![other.clone()],
    }
}

fn keyed(items: Vec<Value>, key: &str) -> Keyed {
    let mut out: Keyed = Vec::new();
    for item in items {
        let Some(id) = item[key].as_str().filter(|s| !s.is_empty()).map(str::to_string) else { continue };
        match out.iter_mut().find(|(k, _)| *k == id) {
            Some(slot) => slot.1 = item,
            None => out.push((id, item)),
        }
    }
    out
}

fn has(list: &Keyed, key: &str) -> bool {
    list.iter().any(|(k, _)| k == key)
}

fn svg_icon(fill: &str, glyph: &str) -> String {
    let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 40 40\"><rect width=\"40\" height=\"40\" rx=\"9\" fill=\"{fill}\"/>{glyph}</svg>");
    format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg))
}

fn expanded(app: &AppHandle) -> bool {
    core::island_expanded(app)
}

fn mic_muted(app: &AppHandle) -> bool {
    let core = app.state::<crate::Core>();
    let bridge = core.bridge.lock().unwrap_or_else(|e| e.into_inner());
    bridge.quick.as_ref().is_some_and(|q| q["micMuted"] == json!(true))
}

// ---------- Privasi & rapat ----------

// Aplikasi yang memakai mikrofon untuk rapat/panggilan (nama proses/paket, huruf kecil).
fn meeting_app(name: &str) -> Option<&'static str> {
    Some(match name.to_lowercase().as_str() {
        "zoom" | "zoom.us" => "Zoom",
        "msteams" | "teams" | "ms-teams" => "Teams",
        "webex" | "ciscocollabhost" => "Webex",
        "skype" => "Skype",
        "discord" => "Discord",
        "slack" => "Slack",
        "whatsapp" => "WhatsApp",
        "telegram" => "Telegram",
        "chrome" => "Chrome",
        "msedge" => "Edge",
        "firefox" => "Firefox",
        "brave" => "Brave",
        "opera" => "Opera",
        "facetime" => "FaceTime",
        _ => return None,
    })
}

fn app_label(name: &str) -> String {
    if let Some(label) = meeting_app(name) {
        return label.to_string();
    }
    let mut chars = name.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn send_live(app: &AppHandle) {
    let config = core::config(app);
    let live = &config["live"];
    let muted = mic_muted(app);
    let payload = with(|s| {
        let labels = |names: &[String]| names.iter().map(|n| app_label(n)).collect::<Vec<_>>();
        json!({
            "privacy": if live["privacy"] == json!(true) { json!({ "mic": labels(&s.mic), "camera": labels(&s.camera) }) } else { json!({ "mic": [], "camera": [] }) },
            "meeting": match &s.meeting {
                Some((name, since)) if live["meetings"] == json!(true) => json!({ "app": name, "since": since, "muted": muted, "camera": !s.camera.is_empty() }),
                _ => Value::Null,
            },
            "downloads": if live["downloads"] == json!(true) {
                s.downloads.iter().map(|(_, d)| json!({ "name": d.name, "bytes": d.bytes, "speed": d.speed })).collect::<Vec<_>>()
            } else {
                Vec::new()
            },
        })
    });
    core::emit(app, "kapsul:live", payload);
}

// Bisukan / nyalakan mic (tombol di kartu rapat & panel).
pub fn set_mic_muted(app: &AppHandle, muted: bool) {
    core::bridge(app, &format!("quick micmute {}", if muted { 1 } else { 0 }));
    {
        let core = app.state::<crate::Core>();
        let mut bridge = core.bridge.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(quick) = bridge.quick.as_mut() {
            quick["micMuted"] = json!(muted);
        }
    }
    send_live(app);
}

fn names(value: &Value) -> Vec<String> {
    list(value).iter().filter_map(|v| v.as_str().filter(|s| !s.is_empty()).map(str::to_string)).collect()
}

fn on_privacy(app: &AppHandle, message: &Value) {
    let config = core::config(app);
    let meetings = config["live"]["meetings"] == json!(true);
    let open = expanded(app);
    let muted = mic_muted(app);
    enum Next {
        Started(String),
        EndLater(u64),
        Nothing,
    }
    let next = with(|s| {
        s.mic = names(&message["mic"]);
        s.camera = names(&message["camera"]);
        let caller = s.mic.iter().find(|n| meeting_app(n).is_some()).cloned();
        if let Some(caller) = caller {
            s.meeting_end = None;
            let label = app_label(&caller);
            match &mut s.meeting {
                None => {
                    s.meeting = Some((label.clone(), core::now_ms()));
                    return Next::Started(label);
                }
                Some((name, _)) => *name = label,
            }
        } else if s.meeting.is_some() && s.meeting_end.is_none() {
            // Mikrofon dilepas sebentar (mis. ganti perangkat) belum berarti rapat selesai.
            let gen = GEN.fetch_add(1, Ordering::Relaxed) + 1;
            s.meeting_end = Some(gen);
            return Next::EndLater(gen);
        }
        Next::Nothing
    });
    match next {
        Next::Started(label) if meetings && !open => {
            core::show_peek(
                app,
                json!({
                    "kind": "meeting",
                    "mood": "hear",
                    "sound": "chime",
                    "app": format!("{label} · panggilan dimulai"),
                    "title": "Mikrofon sedang dipakai",
                    "body": if muted { "Mikrofon sedang dibisukan." } else { "Zeno bisa membisukan mikrofonmu kapan saja." },
                    "seconds": 8,
                    "actions": [
                        { "id": "ok", "label": "Oke" },
                        { "id": "mute", "label": if muted { "Nyalakan mic" } else { "Bisukan mic" }, "primary": true },
                    ],
                }),
            );
        }
        Next::EndLater(gen) => {
            let app = app.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(6));
                end_meeting(&app, gen);
            });
        }
        _ => {}
    }
    send_live(app);
}

fn end_meeting(app: &AppHandle, gen: u64) {
    let ended = with(|s| {
        if s.meeting_end != Some(gen) {
            return None;
        }
        s.meeting_end = None;
        s.meeting.take()
    });
    let Some((name, since)) = ended else { return };
    let config = core::config(app);
    if config["live"]["meetings"] == json!(true) && !expanded(app) {
        let minutes = ((core::now_ms() - since) as f64 / 60_000.0).round().max(1.0) as i64;
        core::show_peek(
            app,
            json!({
                "kind": "meeting",
                "mood": "happy",
                "sound": "today",
                "app": format!("{name} · panggilan selesai"),
                "title": format!("Selesai dalam {minutes} menit"),
                "body": "Saatnya regangkan badan sebentar.",
                "seconds": 5,
            }),
        );
    }
    send_live(app);
}

// ---------- Unduhan ----------
// Browser menulis file sementara (.crdownload / .part / …) di folder Downloads, lalu menggantinya dengan
// nama akhir saat selesai.

const TEMP_EXT: [&str; 5] = [".crdownload", ".part", ".partial", ".download", ".opdownload"];

fn temp_stem(name: &str) -> Option<&str> {
    let lower = name.to_lowercase();
    TEMP_EXT.iter().find(|ext| lower.ends_with(*ext)).map(|ext| &name[..name.len() - ext.len()])
}

// "Unconfirmed 123456.crdownload" (Chrome belum tahu namanya) → tampil sebagai "File".
fn download_name(temp: &str) -> String {
    let unconfirmed = temp
        .strip_prefix("Unconfirmed ")
        .is_some_and(|rest| rest.chars().next().is_some_and(|c| c.is_ascii_digit()));
    if unconfirmed {
        "File".into()
    } else {
        temp_stem(temp).unwrap_or(temp).to_string()
    }
}

fn bytes_label(n: u64) -> String {
    let n = n as f64;
    let gb = 1024f64.powi(3);
    let mb = 1024f64.powi(2);
    if n >= gb {
        format!("{:.1} GB", n / gb).replace('.', ",")
    } else if n >= mb {
        format!("{:.1} MB", n / mb).replace('.', ",")
    } else {
        format!("{} KB", ((n / 1024.0).round() as i64).max(1))
    }
}

fn modified_ms(path: &Path) -> Option<i64> {
    let time = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    Some(time.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64)
}

fn newest_file(dir: &Path, names: &[String]) -> Option<String> {
    let mut best = None;
    let mut best_at = core::now_ms() - 10_000;
    for n in names {
        if temp_stem(n).is_some() || n.starts_with('.') || n.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        if let Some(at) = modified_ms(&dir.join(n)).filter(|at| *at > best_at) {
            best = Some(n.clone());
            best_at = at;
        }
    }
    best
}

// Satu pemeriksaan folder Downloads. true = masih ada unduhan berjalan.
fn scan_downloads(app: &AppHandle, dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let names: Vec<String> = entries.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let now = core::now_ms();
    let enabled = core::config(app)["live"]["downloads"] == json!(true);
    let temps: Vec<&String> = names.iter().filter(|n| temp_stem(n).is_some()).collect();
    let mut finished = Vec::new();
    let active = with(|s| {
        for temp in &temps {
            let Ok(meta) = std::fs::metadata(dir.join(temp)) else { continue };
            let bytes = meta.len();
            let name = download_name(temp);
            match s.downloads.iter_mut().find(|(k, _)| k == *temp) {
                Some((_, prev)) => {
                    let speed = (bytes as f64 - prev.bytes as f64).max(0.0) * 1000.0 / (now - prev.at).max(1) as f64;
                    *prev = Download { name, bytes, speed: prev.speed * 0.5 + speed * 0.5, at: now };
                }
                None => s.downloads.push(((*temp).clone(), Download { name, bytes, speed: 0.0, at: now })),
            }
        }
        // Selesai: file sementara hilang dan file akhirnya ada.
        let (keep, done): (Vec<_>, Vec<_>) = std::mem::take(&mut s.downloads).into_iter().partition(|(k, _)| temps.contains(&k));
        s.downloads = keep;
        for (_, d) in done {
            let last = if d.name != "File" && names.contains(&d.name) { Some(d.name.clone()) } else { newest_file(dir, &names) };
            if let Some(last) = last {
                if enabled && now - s.recently_finished > 1500 {
                    s.recently_finished = now;
                    finished.push((last, d.bytes));
                }
            }
        }
        !s.downloads.is_empty()
    });
    for (name, known) in finished {
        let full = dir.join(&name);
        let size = std::fs::metadata(&full).map(|m| m.len()).unwrap_or(known);
        core::show_peek(
            app,
            json!({
                "kind": "download",
                "mood": "starstruck",
                "sound": "connect",
                "app": "Unduhan selesai",
                "title": name,
                "body": bytes_label(size),
                "ref": full.to_string_lossy(),
                "seconds": 8,
                "actions": [
                    { "id": "folder", "label": "Tampilkan di folder" },
                    { "id": "open", "label": "Buka", "primary": true },
                ],
            }),
        );
    }
    send_live(app);
    active
}

// Menunggu perubahan nama file di Downloads (tanpa polling); selama ada unduhan, diperbarui tiap detik.
fn watch_downloads(app: &AppHandle, dir: &PathBuf) {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::Storage::FileSystem::{FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME};
    use windows::Win32::System::Threading::WaitForSingleObject;

    let handle = unsafe { FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), false, FILE_NOTIFY_CHANGE_FILE_NAME) };
    let Ok(handle) = handle else {
        eprintln!("[zenopod] unduhan: folder Downloads tidak bisa dipantau, memakai pemeriksaan berkala");
        loop {
            scan_downloads(app, dir);
            thread::sleep(Duration::from_secs(3));
        }
    };
    let mut active = false;
    loop {
        let wait = if active { 1000 } else { 60_000 };
        let signaled = unsafe { WaitForSingleObject(handle, wait) } == WAIT_OBJECT_0;
        if signaled {
            let _ = unsafe { FindNextChangeNotification(handle) };
            thread::sleep(Duration::from_millis(250));
        } else if !active {
            continue;
        }
        active = scan_downloads(app, dir);
    }
}

fn show_in_folder(path: &str) {
    use std::os::windows::process::CommandExt;
    let _ = Command::new("explorer.exe").raw_arg(format!("/select,\"{path}\"")).spawn();
}

// ---------- Bluetooth ----------

const BT_AUDIO: &str = "<path d=\"M11 24v-4a9 9 0 0 1 18 0v4\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2.2\" stroke-linecap=\"round\"/><rect x=\"9\" y=\"22\" width=\"5.5\" height=\"9\" rx=\"2.5\" fill=\"#fff\"/><rect x=\"25.5\" y=\"22\" width=\"5.5\" height=\"9\" rx=\"2.5\" fill=\"#fff\"/>";
const BT_INPUT: &str = "<rect x=\"13\" y=\"9\" width=\"14\" height=\"22\" rx=\"7\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2.2\"/><path d=\"M20 13v5\" stroke=\"#fff\" stroke-width=\"2.2\" stroke-linecap=\"round\"/>";
const BT_PHONE: &str = "<rect x=\"13.5\" y=\"8\" width=\"13\" height=\"24\" rx=\"3\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2.2\"/><path d=\"M18.5 28h3\" stroke=\"#fff\" stroke-width=\"2.2\" stroke-linecap=\"round\"/>";
const BT_OTHER: &str = "<path d=\"M14.5 15 25 24.5 20 29.5V10.5l5 5-10.5 9.5\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>";

fn bluetooth_icon(kind: &str, connected: bool) -> String {
    let glyph = match kind {
        "audio" => BT_AUDIO,
        "input" => BT_INPUT,
        "phone" => BT_PHONE,
        _ => BT_OTHER,
    };
    svg_icon(if connected { "#2563eb" } else { "#3f3f46" }, glyph)
}

fn random_index(len: usize) -> usize {
    let mut b = [0u8; 4];
    let _ = getrandom::getrandom(&mut b);
    u32::from_le_bytes(b) as usize % len.max(1)
}

// Tersambung / terputus: kartu seperti "Claude selesai". Panel terbuka = Zeno yang bereaksi.
fn bluetooth_event(app: &AppHandle, event: &str, device: &Value) {
    if expanded(app) {
        core::emit(app, "kapsul:device", json!({ "event": event, "device": device }));
        return;
    }
    let connected = event == "connected";
    let kind = device["kind"].as_str().unwrap_or("other");
    let lines: &[&str] = match kind {
        "audio" => &["Siap untuk musik dan panggilan", "Asik, ayo dengar musik!"],
        "phone" => &["HP tersambung ke laptop"],
        _ => &["Siap dipakai"],
    };
    let battery = device["battery"].as_f64().map(|b| format!(" · baterai {b}%")).unwrap_or_default();
    let name = device["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Perangkat Bluetooth");
    core::show_peek(
        app,
        json!({
            "kind": "bluetooth",
            "mood": if connected { if kind == "audio" { "music" } else { "paired" } } else { "surprised" },
            "sound": if connected { "connect" } else { "disconnect" },
            "app": if connected { "Bluetooth · tersambung" } else { "Bluetooth · terputus" },
            "title": name,
            "body": if connected { format!("{}{battery}", lines[random_index(lines.len())]) } else { "Sampai jumpa lagi!".into() },
            "icon": bluetooth_icon(kind, connected),
            // Untuk lencana bergerak di renderer (cincin baterai + ikon perangkat).
            "device": kind,
            "battery": device["battery"],
            "connected": connected,
            "seconds": 5,
        }),
    );
}

// Baterai perangkat Bluetooth ≤ 20% (lalu ≤ 10%): kabari sekali per ambang selama tersambung.
fn check_device_battery(app: &AppHandle, device: &Value) {
    let Some(battery) = device["battery"].as_f64() else { return };
    let id = device["id"].as_str().unwrap_or("").to_string();
    let warn = with(|s| {
        if battery > 25.0 {
            s.bt_low.remove(&id);
            return false;
        }
        let threshold = if battery <= 10.0 { 10 } else if battery <= 20.0 { 20 } else { return false };
        if s.bt_low.get(&id).copied().unwrap_or(100) <= threshold {
            return false;
        }
        s.bt_low.insert(id, threshold);
        true
    });
    if !warn {
        return;
    }
    core::show_peek(
        app,
        json!({
            "kind": "bluetooth",
            "mood": "lowbat",
            "sound": "lowbat",
            "app": "Bluetooth · baterai lemah",
            "title": format!("{} · {battery}%", device["name"].as_str().unwrap_or("")),
            "body": if battery <= 10.0 { "Hampir habis, isi dayanya sekarang ya." } else { "Baterainya mulai lemah, siapkan charger." },
            "icon": bluetooth_icon(device["kind"].as_str().unwrap_or("other"), true),
            "seconds": 8,
        }),
    );
}

fn on_bluetooth(app: &AppHandle, devices: &[Value]) {
    let now = keyed(devices.to_vec(), "id");
    let before = with(|s| s.bluetooth.replace(now.clone()));
    send_devices(app);
    let alerts = core::config(app)["bluetooth"]["alerts"] == json!(true);
    if alerts {
        for (_, device) in &now {
            check_device_battery(app, device);
        }
    }
    let Some(before) = before.filter(|_| alerts) else { return };
    for (id, device) in &now {
        if !has(&before, id) && !audio_recent(device, true) {
            mark_audio(device, true);
            bluetooth_event(app, "connected", device);
        }
    }
    for (id, device) in &before {
        if !has(&now, id) && !audio_recent(device, false) {
            mark_audio(device, false);
            bluetooth_event(app, "disconnected", device);
        }
    }
}

// ---------- Earbuds lewat pergantian perangkat suara ----------
// Saat earbuds dilepas dari telinga / dikeluarkan dari case, Windows langsung memindahkan suara, sedangkan
// status Bluetooth baru berubah belakangan (atau tidak sama sekali selama case terbuka). Jadi pergantian
// perangkat suara dari / ke earbuds yang tersambung juga memunculkan kartu, seketika.

const AUDIO_DEDUPE_MS: i64 = 45_000;

fn audio_key(device: &Value) -> String {
    device["name"].as_str().unwrap_or("").to_lowercase()
}

// Kartu "tersambung" / "dilepas" untuk perangkat ini baru saja tampil: kejadian yang sama berikutnya dilewati
// (mis. suara sudah pindah, lalu status Bluetooth menyusul beberapa detik kemudian).
fn audio_recent(device: &Value, connected: bool) -> bool {
    let key = audio_key(device);
    with(|s| s.audio_shown.get(&key).is_some_and(|(at, was)| *was == connected && core::now_ms() - at < AUDIO_DEDUPE_MS))
}

fn mark_audio(device: &Value, connected: bool) {
    with(|s| s.audio_shown.insert(audio_key(device), (core::now_ms(), connected)));
}

// Perangkat Bluetooth audio yang namanya ada di nama perangkat suara, mis. "Headphones (Soundtech S18)".
fn bluetooth_audio(output_name: &str) -> Option<Value> {
    let lower = output_name.to_lowercase();
    with(|s| {
        s.bluetooth
            .iter()
            .flatten()
            .map(|(_, d)| d)
            .find(|d| d["kind"] == "audio" && d["name"].as_str().is_some_and(|n| !n.is_empty() && lower.contains(&n.to_lowercase())))
            .cloned()
    })
}

// "Speakers (Realtek(R) Audio)" → "Speakers".
fn short_output(name: &str) -> &str {
    name.split(" (").next().unwrap_or(name).trim()
}

fn on_output(app: &AppHandle, message: &Value) {
    let Some(id) = message["output"].as_str().map(str::to_string) else { return };
    let name = message["outputName"].as_str().unwrap_or("").to_string();
    let before = with(|s| s.output.replace((id.clone(), name.clone())));
    let Some((before_id, before_name)) = before else { return };
    if before_id == id || core::config(app)["bluetooth"]["alerts"] != json!(true) {
        return;
    }
    if let Some(device) = bluetooth_audio(&name) {
        // Suara pindah ke earbuds: tersambung / dipakai lagi.
        if !audio_recent(&device, true) {
            mark_audio(&device, true);
            bluetooth_event(app, "connected", &device);
        }
    } else if let Some(device) = bluetooth_audio(&before_name).filter(|d| !audio_recent(d, false)) {
        // Suara pindah dari earbuds ke perangkat lain: earbuds dilepas.
        mark_audio(&device, false);
        if core::island_expanded(app) {
            core::emit(app, "kapsul:device", json!({ "event": "disconnected", "device": device }));
            return;
        }
        let other = short_output(&name);
        core::show_peek(
            app,
            json!({
                "kind": "bluetooth",
                "mood": "surprised",
                "sound": "disconnect",
                "app": "Bluetooth · dilepas",
                "title": device["name"].as_str().unwrap_or("Earbuds"),
                "body": if other.is_empty() { "Suara pindah ke perangkat lain".to_string() } else { format!("Suara pindah ke {other}") },
                "device": "audio",
                "battery": device["battery"],
                "connected": false,
                "seconds": 5,
            }),
        );
    }
}

// ---------- USB ----------

const USB_STORAGE: &str = "<rect x=\"13\" y=\"7\" width=\"14\" height=\"26\" rx=\"3\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2.2\"/><path d=\"M17 12h6M17 16h6\" stroke=\"#fff\" stroke-width=\"2.2\" stroke-linecap=\"round\"/>";
const USB_CAMERA: &str = "<rect x=\"8\" y=\"13\" width=\"24\" height=\"16\" rx=\"3\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2.2\"/><circle cx=\"20\" cy=\"21\" r=\"4.5\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2.2\"/><path d=\"M15 13l2-3h6l2 3\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2.2\" stroke-linejoin=\"round\"/>";
const USB_KEYBOARD: &str = "<rect x=\"7\" y=\"13\" width=\"26\" height=\"15\" rx=\"3\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2.2\"/><path d=\"M12 18h.01M16 18h.01M20 18h.01M24 18h.01M28 18h.01M14 23h12\" stroke=\"#fff\" stroke-width=\"2.2\" stroke-linecap=\"round\"/>";
const USB_OTHER: &str = "<path d=\"M20 8v20M20 8l-3 4h6zM20 28a2.5 2.5 0 1 0 0 .01M20 22l-6-4v-4M20 19l6-3v-3\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><rect x=\"12\" y=\"11\" width=\"4\" height=\"4\" fill=\"#fff\"/><circle cx=\"26\" cy=\"12\" r=\"2\" fill=\"#fff\"/>";

fn usb_icon(kind: &str, connected: bool) -> String {
    let glyph = match kind {
        "storage" => USB_STORAGE,
        "phone" => BT_PHONE,
        "camera" => USB_CAMERA,
        "audio" => BT_AUDIO,
        "mouse" => BT_INPUT,
        "keyboard" => USB_KEYBOARD,
        _ => USB_OTHER,
    };
    svg_icon(if connected { "#7c3aed" } else { "#3f3f46" }, glyph)
}

fn usb_text(kind: &str) -> &'static str {
    match kind {
        "phone" => "HP tersambung, bisa transfer file",
        "camera" => "Kamera siap dipakai",
        "audio" => "Audio siap dipakai",
        "mouse" => "Mouse siap dipakai",
        "keyboard" => "Keyboard siap dipakai",
        "network" => "Jaringan lewat USB tersambung",
        "serial" => "Port serial siap (mis. Arduino)",
        "printer" => "Printer siap dipakai",
        _ => "Perangkat USB siap dipakai",
    }
}

// Nama bawaan driver yang tidak berarti apa-apa bagi pengguna.
fn generic_usb(name: &str) -> bool {
    let lower = name.to_lowercase();
    ["usb composite device", "usb input device", "usb mass storage device", "usb serial device"].contains(&lower.as_str()) || lower.starts_with("hid-compliant ")
}

fn usb_name(device: &Value) -> String {
    match device["name"].as_str().filter(|n| !n.is_empty() && !generic_usb(n)) {
        Some(name) => name.to_string(),
        None => match device["kind"].as_str().unwrap_or("") {
            "phone" => "HP",
            "camera" => "Kamera USB",
            "audio" => "Audio USB",
            "mouse" => "Mouse USB",
            "keyboard" => "Keyboard USB",
            "network" => "Jaringan USB",
            "serial" => "Perangkat serial",
            "printer" => "Printer",
            _ => "Perangkat USB",
        }
        .to_string(),
    }
}

fn drive_bytes(n: f64) -> String {
    let gb = n / 1024f64.powi(3);
    if gb >= 1.0 {
        let text = if gb >= 100.0 { format!("{gb:.0}") } else { format!("{gb:.1}") };
        format!("{} GB", text.replace('.', ","))
    } else {
        format!("{} MB", (n / 1024f64.powi(2)).round())
    }
}

fn drive_name(drive: &Value) -> String {
    let label = drive["label"].as_str().filter(|l| !l.is_empty());
    let label = label.unwrap_or(if drive["removable"] == json!(true) { "Flashdisk" } else { "Drive eksternal" });
    format!("{label} ({})", drive["letter"].as_str().unwrap_or(""))
}

// Kartu seperti "Claude selesai". Panel terbuka = Zeno yang bereaksi.
fn usb_peek(app: &AppHandle, peek: Value, reaction: Value) {
    if expanded(app) {
        core::emit(app, "kapsul:device", reaction);
    } else {
        core::show_peek(app, peek);
    }
}

fn on_usb(app: &AppHandle, message: &Value) {
    let devices = keyed(list(&message["devices"]), "id");
    let drives = keyed(list(&message["drives"]), "letter");
    let (before_devices, before_drives) = with(|s| (s.usb_devices.replace(devices.clone()), s.usb_drives.replace(drives.clone())));
    send_devices(app);
    let Some(before_devices) = before_devices else { return };
    if core::config(app)["usb"]["alerts"] != json!(true) {
        return;
    }
    let before_drives = before_drives.unwrap_or_default();

    for (letter, drive) in &drives {
        if has(&before_drives, letter) {
            continue;
        }
        let removable = drive["removable"] == json!(true);
        let size = drive["size"].as_f64().filter(|s| *s != 0.0);
        usb_peek(
            app,
            json!({
                "kind": "drive",
                "mood": "starstruck",
                "sound": "connect",
                "app": format!("USB · {} tersambung", if removable { "Flashdisk" } else { "Penyimpanan" }),
                "title": drive_name(drive),
                "body": size.map(|s| format!("{} kosong dari {}", drive_bytes(drive["free"].as_f64().unwrap_or(0.0)), drive_bytes(s))).unwrap_or_default(),
                "icon": usb_icon("storage", true),
                "ref": letter,
                "seconds": 8,
                "actions": [
                    { "id": "eject", "label": "Keluarkan" },
                    { "id": "open", "label": "Buka", "primary": true },
                ],
            }),
            json!({ "event": "connected", "device": { "name": drive_name(drive), "kind": "storage" } }),
        );
    }
    for (letter, drive) in &before_drives {
        if has(&drives, letter) {
            continue;
        }
        usb_peek(
            app,
            json!({ "kind": "usb", "mood": "surprised", "sound": "disconnect", "app": "USB · dilepas", "title": drive_name(drive), "body": "Sudah aman dicabut.", "icon": usb_icon("storage", false), "seconds": 4 }),
            json!({ "event": "disconnected", "device": { "name": drive_name(drive), "kind": "storage" } }),
        );
    }
    // Penyimpanan USB diwakili kartu drive di atas.
    let named = |device: &Value| {
        let mut d = device.clone();
        d["name"] = json!(usb_name(device));
        d
    };
    for (id, device) in &devices {
        let kind = device["kind"].as_str().unwrap_or("other");
        if has(&before_devices, id) || kind == "storage" {
            continue;
        }
        usb_peek(
            app,
            json!({ "kind": "usb", "mood": if kind == "audio" { "music" } else { "happy" }, "sound": "connect", "app": "USB · tersambung", "title": usb_name(device), "body": usb_text(kind), "icon": usb_icon(kind, true), "device": kind, "connected": true, "seconds": 5 }),
            json!({ "event": "connected", "device": named(device) }),
        );
    }
    for (id, device) in &before_devices {
        let kind = device["kind"].as_str().unwrap_or("other");
        if has(&devices, id) || kind == "storage" {
            continue;
        }
        usb_peek(
            app,
            json!({ "kind": "usb", "mood": "surprised", "sound": "disconnect", "app": "USB · dicabut", "title": usb_name(device), "body": "Sampai jumpa lagi!", "icon": usb_icon(kind, false), "device": kind, "connected": false, "seconds": 4 }),
            json!({ "event": "disconnected", "device": named(device) }),
        );
    }
}

// Daftar perangkat tersambung untuk section Perangkat di panel.
fn send_devices(app: &AppHandle) {
    let payload = with(|s| {
        let values = |l: &Option<Keyed>| l.iter().flatten().map(|(_, v)| v.clone()).collect::<Vec<_>>();
        let rename = |l: &Option<Keyed>, name: fn(&Value) -> String| {
            l.iter()
                .flatten()
                .map(|(_, v)| {
                    let mut v = v.clone();
                    v["name"] = json!(name(&v));
                    v
                })
                .collect::<Vec<_>>()
        };
        json!({ "bluetooth": values(&s.bluetooth), "usb": rename(&s.usb_devices, usb_name), "drives": rename(&s.usb_drives, drive_name) })
    });
    core::emit(app, "kapsul:devices", payload);
}

// Buka drive di File Explorer.
pub fn open_drive(_app: &AppHandle, letter: &str) {
    if valid_letter(letter) {
        let _ = Command::new("explorer.exe").arg(format!("{letter}\\")).spawn();
    }
}

pub fn eject_drive(app: &AppHandle, letter: &str) {
    if valid_letter(letter) {
        core::bridge(app, &format!("eject {letter}"));
    }
}

fn valid_letter(letter: &str) -> bool {
    let b = letter.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

// ---------- Mode game ----------
// Otomatis saat game layar penuh di depan (native/game.rs): kapsul diam tanpa animasi, island tidak merebut
// posisi paling atas (penyebab layar game berkedip), kartu tidak penting ditahan lalu diringkas.

// Kartu yang tetap tampil selama main game (sama dengan GAME_KEEP di island.rs).
const GAME_KEEP: [&str; 5] = ["battery", "prayer", "reminder", "timer", "todo"];

static GAMING: AtomicBool = AtomicBool::new(false);

// Sedang panggilan / rapat (mikrofon dipakai aplikasi rapat).
pub fn in_meeting() -> bool {
    with(|s| s.meeting.is_some())
}

pub fn gaming() -> bool {
    GAMING.load(Ordering::Relaxed)
}

fn update_gaming(app: &AppHandle) {
    let enabled = core::config(app)["live"]["game"] != json!(false);
    let name = if enabled { with(|s| s.game.clone()) } else { None };
    let now = name.is_some();
    if GAMING.swap(now, Ordering::Relaxed) == now {
        return;
    }
    core::emit(app, "kapsul:gaming", json!({ "on": now, "name": name }));
    crate::island::resize(app);
    if now {
        let current = core::current_peek(app);
        if current.is_some_and(|p| !GAME_KEEP.contains(&p["kind"].as_str().unwrap_or(""))) {
            core::end_peek(app);
        }
        return;
    }
    let held = HELD.swap(0, Ordering::Relaxed);
    if held > 0 && !presenting() {
        core::show_peek(
            app,
            json!({ "kind": "system", "mood": "happy", "app": "Mode game", "title": "Selesai main", "body": format!("{held} notifikasi menunggu di Kotak masuk."), "seconds": 7 }),
        );
    }
}

// ---------- Mode presentasi ----------
// Otomatis saat berbagi layar (Zoom, Meet, Teams, …), slideshow PowerPoint, atau layar diduplikasi ke
// proyektor: kartu notifikasi tidak muncul dan kapsul hanya menampilkan jam. Bisa juga manual dari tray.

// Kartu yang tetap tampil selama presentasi (sama dengan PRESENTING_KEEP di island.rs).
const PRESENTING_KEEP: [&str; 8] = ["permission", "reminder", "prayer", "timer", "todo", "focus", "meeting", "battery"];

// Sedang presentasi / berbagi layar: kartu tidak penting ditahan.
pub fn presenting() -> bool {
    PRESENTING.load(Ordering::Relaxed)
}

// Notifikasi yang ditahan selama presentasi (diringkas setelah selesai).
pub fn hold_notification() {
    HELD.fetch_add(1, Ordering::Relaxed);
}

// Untuk menu tray: (sedang presentasi, alasan otomatis bila ada, dinyalakan manual).
#[allow(dead_code)]
pub fn presenting_state() -> (bool, Option<String>, bool) {
    let (auto, manual) = with(|s| (s.auto.clone(), s.manual));
    (presenting(), auto, manual)
}

// Centang "Mode presentasi" di tray.
pub fn set_presenting_manual(app: &AppHandle, on: bool) {
    with(|s| {
        s.manual = on;
        if !on {
            s.auto = None;
        }
    });
    update_presenting(app);
}

fn displays_mirrored(app: &AppHandle) -> bool {
    let Ok(monitors) = app.available_monitors() else { return false };
    let spots: Vec<(i32, i32)> = monitors.iter().map(|m| (m.position().x, m.position().y)).collect();
    spots.iter().enumerate().any(|(i, a)| spots.iter().skip(i + 1).any(|b| a == b))
}

fn update_presenting(app: &AppHandle) {
    let enabled = core::config(app)["live"]["presenting"] == json!(true);
    let changed = with(|s| {
        let reason = if s.manual {
            Some("manual".to_string())
        } else if enabled {
            s.auto.clone().or_else(|| s.mirrored.then(|| "Proyektor".to_string()))
        } else {
            None
        };
        if reason.is_some() == presenting() && reason == s.reason {
            return None;
        }
        s.reason = reason.clone();
        Some(reason)
    });
    let Some(reason) = changed else { return };
    let was = PRESENTING.swap(reason.is_some(), Ordering::Relaxed);
    let now = reason.is_some();
    core::emit(app, "kapsul:presenting", json!({ "on": now, "reason": reason }));
    crate::features::tray::refresh(app);
    if now {
        let current = core::current_peek(app);
        if current.is_some_and(|p| !PRESENTING_KEEP.contains(&p["kind"].as_str().unwrap_or(""))) {
            core::end_peek(app);
        }
    }
    if was && !now {
        let held = HELD.swap(0, Ordering::Relaxed);
        if held > 0 {
            core::show_peek(
                app,
                json!({ "kind": "system", "mood": "happy", "app": "Mode presentasi", "title": "Presentasi selesai", "body": format!("{held} notifikasi menunggu di Kotak masuk."), "seconds": 7 }),
            );
        }
        let app = app.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            crate::island::next_peek(&app);
        });
    } else if !now {
        HELD.store(0, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nama_aplikasi_rapat() {
        assert_eq!(app_label("Zoom"), "Zoom");
        assert_eq!(app_label("msteams"), "Teams");
        assert_eq!(app_label("obs64"), "Obs64");
        assert!(meeting_app("notepad").is_none());
    }

    #[test]
    fn nama_unduhan_sementara() {
        assert_eq!(download_name("laporan.pdf.crdownload"), "laporan.pdf");
        assert_eq!(download_name("Unconfirmed 123456.crdownload"), "File");
        assert_eq!(download_name("film.mkv.PART"), "film.mkv");
        assert!(temp_stem("foto.jpg").is_none());
        assert_eq!(bytes_label(500), "1 KB");
        assert_eq!(bytes_label(5 * 1024 * 1024 + 512 * 1024), "5,5 MB");
        assert_eq!(bytes_label(3 * 1024 * 1024 * 1024), "3,0 GB");
    }

    #[test]
    fn nama_perangkat_usb_dan_drive() {
        assert_eq!(usb_name(&json!({ "name": "USB Composite Device", "kind": "camera" })), "Kamera USB");
        assert_eq!(usb_name(&json!({ "name": "HID-compliant mouse", "kind": "mouse" })), "Mouse USB");
        assert_eq!(usb_name(&json!({ "name": "Logitech C920", "kind": "camera" })), "Logitech C920");
        assert_eq!(drive_name(&json!({ "label": "", "removable": true, "letter": "E:" })), "Flashdisk (E:)");
        assert_eq!(drive_name(&json!({ "label": "DATA", "letter": "F:" })), "DATA (F:)");
        assert_eq!(drive_bytes(14.6 * 1024f64.powi(3)), "14,6 GB");
        assert!(valid_letter("E:") && !valid_letter("E:\\") && !valid_letter("1:"));
    }

    #[test]
    fn daftar_berkunci_tanpa_duplikat() {
        let list = keyed(vec![json!({ "id": "a", "n": 1 }), json!({ "id": "b" }), json!({ "id": "a", "n": 2 }), json!({ "n": 3 })], "id");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].1["n"], 2);
    }
}
