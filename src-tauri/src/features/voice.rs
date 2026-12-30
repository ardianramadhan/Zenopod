// Perintah suara offline (whisper) + suara Zeno (TTS). main.js: Perintah suara; lib/voice.js, lib/commands.js.
// Ctrl+Alt+Z → island merekam (berhenti sendiri setelah diam) → kapsul:audio (WAV) → whisper.cpp →
// commands::parse → aksi + jawaban (kartu + suara Windows lewat modul native "speak").
// Panggilan "Ok Zeno" / "Halo Zeno" (native/wake.rs): Zeno menjawab singkat "Yes?" dengan suara wanita
// Windows, lalu island merekam perintahnya seperti Ctrl+Alt+Z.

pub mod commands;
pub mod whisper;

use super::ask::{self, calc, indo};
use super::{apps, chat, focus, habits, pet, reminders, settings, snip, stats, timers, todos, wellness, Feature};
use crate::core::{self, arg, arg_str};
use crate::Core;
use base64::Engine;
use chrono::Local;
use commands::{AppName, Intent};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub struct Voice;

// Daftar suara TTS Windows (pesan native "voices").
static VOICES: Mutex<Vec<Value>> = Mutex::new(Vec::new());
// Shortcut suara yang sedang terdaftar.
static SHORTCUT: Mutex<Option<String>> = Mutex::new(None);
// Panggilan "Ok Zeno": sedang menyala, panggilan terakhir yang ditanggapi, dan status pengenal (Pengaturan).
static WAKE_ON: Mutex<Option<(bool, bool)>> = Mutex::new(None);
static LAST_WAKE: Mutex<Option<Instant>> = Mutex::new(None);
static WAKE_STATUS: Mutex<Option<Value>> = Mutex::new(None);

impl Feature for Voice {
    fn name(&self) -> &'static str {
        "voice"
    }

    fn start(&self, app: &AppHandle) {
        register_shortcut(app);
        sync_wake(app);
    }

    fn config_changed(&self, app: &AppHandle) {
        register_shortcut(app);
        sync_wake(app);
    }

    fn bridge(&self, app: &AppHandle, message: &Value) {
        match message["type"].as_str() {
            Some("voices") => {
                *VOICES.lock().unwrap() = match &message["voices"] {
                    Value::Array(list) => list.clone(),
                    Value::Null => Vec::new(),
                    one => vec![one.clone()],
                };
                core::settings_changed(app);
            }
            // Jawaban panggilan diputar island, lalu island mulai mendengarkan.
            Some("speech") if message["id"] == "wake" => core::emit(app, "kapsul:wake-reply", message["data"].clone()),
            Some("speech") => core::emit(app, "kapsul:speech", message["data"].clone()),
            Some("wake") => on_wake(app, message),
            Some("wake-status") => {
                *WAKE_STATUS.lock().unwrap() = Some(message.clone());
                core::settings_changed(app);
            }
            _ => {}
        }
    }

    fn invoke(&self, app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        Some(match channel {
            "kapsul:audio" => {
                let mode = Some(arg_str(args, 1)).filter(|m| !m.is_empty()).unwrap_or_else(|| "command".into());
                audio(app, &wav_bytes(&arg(args, 0)), &mode)
            }
            "settings:voice-download" => {
                let handle = app.clone();
                let accurate = arg_str(args, 0) == "accurate";
                std::thread::spawn(move || whisper::download(accurate, &|status| core::emit_settings(&handle, "settings:voice-status", status)));
                // Status awal setelah unduhan dimulai (DOWNLOADING sudah terisi atau belum, sama seperti Electron).
                std::thread::sleep(std::time::Duration::from_millis(50));
                whisper::status()
            }
            "settings:voice-test" => {
                if tts_voice(app).is_none() {
                    return Some(json!(false));
                }
                let config = core::config(app);
                let text = Some(arg_str(args, 0)).filter(|t| !t.is_empty()).unwrap_or_else(|| format!("Halo, aku {}!", buddy(&config)));
                speak(app, &text.chars().take(200).collect::<String>());
                json!(true)
            }
            _ => return None,
        })
    }

    fn settings_state(&self, app: &AppHandle, state: &mut Map<String, Value>) {
        state.insert("voiceStatus".into(), whisper::status());
        state.insert("ttsVoices".into(), json!(*VOICES.lock().unwrap()));
        state.insert("ttsAuto".into(), tts_voice(app).unwrap_or(Value::Null));
        // Mesin suara baru selesai diunduh: pendengar panggilan ikut menyala.
        sync_wake(app);
        state.insert("wakeStatus".into(), WAKE_STATUS.lock().unwrap().clone().unwrap_or(Value::Null));
    }
}

fn buddy(config: &Value) -> String {
    config["buddy"]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Zeno").to_string()
}

fn register_shortcut(app: &AppHandle) {
    let config = core::config(app);
    let wanted = (config["voice"]["enabled"] == json!(true)).then(|| config["voice"]["shortcut"].as_str().unwrap_or("").to_string()).filter(|s| !s.is_empty());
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
            core::emit(&handle, "kapsul:listen", json!("toggle"));
        }
    }) {
        Ok(()) => *current = Some(wanted),
        Err(error) => eprintln!("[zenopod] shortcut suara {wanted} tidak bisa dipakai: {error}"),
    }
}

// ---------- Panggilan "Ok Zeno" ----------

// Pendengar panggilan menyala bila disetel dan mesin suara (whisper) sudah ada untuk menyalin perintahnya.
fn sync_wake(app: &AppHandle) {
    let config = core::config(app);
    let on = config["voice"]["wake"] == json!(true) && whisper::ready();
    // Kepekaan tinggi = tanpa pembanding dikte (paling peka); rendah & sedang = dengan pembanding.
    let competitor = config["voice"]["wakeSensitivity"].as_str().unwrap_or("medium") != "high";
    let mut current = WAKE_ON.lock().unwrap();
    if *current == Some((on, competitor)) {
        return;
    }
    *current = Some((on, competitor));
    if !on {
        *WAKE_STATUS.lock().unwrap() = None;
    }
    crate::native::wake(on, competitor);
}

// Kepekaan: rendah = hanya yakin sekali (paling sedikit salah panggil), sedang = bawaan,
// tinggi = ikut menerima tangkapan samar (untuk suara pelan / mikrofon jauh).
pub fn wake_accepted(sensitivity: &str, confidence: &str, raw: f64) -> bool {
    match sensitivity {
        "low" => confidence == "high",
        "high" => confidence == "high" || confidence == "medium" || (confidence == "low" && raw >= 0.3),
        _ => confidence == "high" || confidence == "medium",
    }
}

fn on_wake(app: &AppHandle, message: &Value) {
    let config = core::config(app);
    if config["voice"]["wake"] != json!(true) {
        return;
    }
    let sensitivity = config["voice"]["wakeSensitivity"].as_str().unwrap_or("medium");
    let confidence = message["confidence"].as_str().unwrap_or("");
    let raw = message["raw"].as_f64().unwrap_or(0.0);
    eprintln!("[zenopod] panggilan: {} ({confidence} {raw:.2})", message["text"]);
    if !wake_accepted(sensitivity, confidence, raw) {
        return;
    }
    // Saat main game, presentasi, atau rapat: panggilan diabaikan (bisa jadi suara orang lain).
    if super::live::gaming() || super::live::presenting() || super::live::in_meeting() {
        return;
    }
    // Satu panggilan sekaligus: jawaban + mendengarkan perintah butuh beberapa detik.
    {
        let mut last = LAST_WAKE.lock().unwrap();
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(8)) {
            return;
        }
        *last = Some(Instant::now());
    }
    // Jawaban sesingkat mungkin supaya Zeno cepat siap mendengarkan perintah (suara wanita Windows, Inggris).
    let text = "Yes?".to_string();
    core::emit(app, "kapsul:wake", json!({ "text": text }));
    // Suara wanita berbahasa Inggris (mis. Microsoft Zira), suara asli tanpa efek.
    let voice = {
        let voices = VOICES.lock().unwrap();
        voices
            .iter()
            .find(|v| v["female"] == json!(true) && v["lang"].as_str().is_some_and(|l| l.starts_with("en")))
            .or_else(|| voices.iter().find(|v| v["female"] == json!(true)))
            .cloned()
    };
    let Some(voice) = voice else { return };
    let request = json!({ "text": text, "voice": voice["id"], "rate": 1.0, "pitch": 1.0 });
    let payload = base64::engine::general_purpose::STANDARD.encode(request.to_string());
    core::bridge(app, &format!("speak wake {payload}"));
}

// ---------- Suara Zeno (TTS) ----------

// Suara Indonesia dipakai otomatis; tanpa itu Zeno menjawab lewat teks saja
// (kalimat Indonesia dengan suara Inggris terdengar aneh), kecuali dipilih manual.
fn tts_voice(app: &AppHandle) -> Option<Value> {
    let config = core::config(app);
    let voices = VOICES.lock().unwrap();
    match config["voice"]["voiceId"].as_str().filter(|id| !id.is_empty()) {
        Some(id) => voices.iter().find(|v| v["id"] == id).cloned(),
        None => voices.iter().find(|v| v["lang"].as_str().is_some_and(|l| l.to_lowercase().starts_with("id"))).cloned(),
    }
}

// Ucapkan teks dengan suara Zeno (bila suara aktif).
pub fn speak(app: &AppHandle, text: &str) {
    let config = core::config(app);
    let Some(chosen) = tts_voice(app).filter(|_| config["voice"]["speak"] == json!(true)) else { return };
    let request = json!({ "text": text, "voice": chosen["id"], "rate": config["voice"]["rate"], "pitch": config["voice"]["pitch"] });
    let payload = base64::engine::general_purpose::STANDARD.encode(request.to_string());
    core::bridge(app, &format!("speak {} {payload}", core::now_ms()));
}

// Tampilkan jawaban atas ucapan pengguna (kartu + suara).
pub fn reply(app: &AppHandle, heard: &str, answer: &str, mood: &str) {
    let source = if heard.is_empty() { "Perintah suara".to_string() } else { format!("Kamu: “{heard}”") };
    core::show_peek(app, json!({ "kind": "voice", "mood": mood, "app": source, "title": answer, "seconds": 6 }));
    speak(app, answer);
}

// ---------- Rekaman → teks ----------

// WAV dari island. ArrayBuffer tidak bisa lewat JSON IPC Tauri apa adanya, jadi diterima beberapa bentuk:
// array byte, objek {"0":..,"1":..} (Uint8Array), atau base64 / data URL.
fn wav_bytes(value: &Value) -> Vec<u8> {
    match value {
        Value::Array(list) => list.iter().map(|b| b.as_u64().unwrap_or(0) as u8).collect(),
        Value::Object(map) => {
            let mut bytes = vec![0u8; map.len()];
            for (key, b) in map {
                if let Some(slot) = key.parse::<usize>().ok().and_then(|i| bytes.get_mut(i)) {
                    *slot = b.as_u64().unwrap_or(0) as u8;
                }
            }
            bytes
        }
        Value::String(text) => {
            let data = text.split_once("base64,").map_or(text.as_str(), |(_, d)| d);
            base64::engine::general_purpose::STANDARD.decode(data).unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

// mode 'dictate' (mikrofon di kotak chat): suara → teks saja, tanpa menjalankan perintah.
fn audio(app: &AppHandle, wav: &[u8], mode: &str) -> Value {
    if !whisper::ready() {
        if mode == "dictate" {
            return json!({ "ok": false, "error": "Mesin suara belum diunduh. Buka Pengaturan › Perintah suara." });
        }
        reply(app, "", "Mesin suaraku belum diunduh. Buka Pengaturan › Perintah suara ya.", "confused");
        return json!({ "ok": false });
    }
    if wav.len() <= 44 {
        eprintln!("[zenopod] kapsul:audio: rekaman kosong (WAV tidak sampai lewat IPC)");
    }
    let prompt = if mode == "dictate" {
        "Zeno, tolong jelaskan, ringkas, terjemahkan.".to_string()
    } else {
        // Petunjuk ejaan untuk whisper: tombol panel + aplikasi terpasang (dibatasi supaya tetap pendek).
        let mut names: Vec<String> = apps::public_items(app).iter().filter_map(|i| i["name"].as_str().map(str::to_string)).collect();
        for name in apps::installed_names() {
            if names.iter().map(String::len).sum::<usize>() > 500 {
                break;
            }
            if name.len() <= 24 && !names.contains(&name) {
                names.push(name);
            }
        }
        format!("Zeno, buka {}. Putar musik, ingatkan aku, catat, jam berapa, cuaca.", names.join(", "))
    };
    match whisper::transcribe(wav, &prompt) {
        Ok(heard) if mode == "dictate" => json!({ "ok": true, "heard": heard }),
        Ok(heard) => {
            run_command(app, &heard);
            json!({ "ok": true, "heard": heard })
        }
        Err(error) => {
            reply(app, "", "Maaf, aku gagal mendengar. Coba lagi ya.", "cry");
            eprintln!("[zenopod] transkripsi gagal: {error}");
            json!({ "ok": false })
        }
    }
}

// ---------- Perintah ----------

fn voice_apps(app: &AppHandle) -> Vec<AppName> {
    apps::public_items(app).iter().filter_map(|i| i["name"].as_str()).map(|n| AppName { name: n.to_string(), priority: 0 }).collect()
}

// Kebiasaan yang namanya cocok dengan ucapan (port habits.findByText).
pub fn find_habit<'a>(habits: &'a [Value], text: &str) -> Option<&'a Value> {
    static NOT_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N} ]").unwrap());
    let clean = |s: &str| NOT_WORD.replace_all(&s.to_lowercase(), " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let said = clean(text);
    if said.is_empty() {
        return None;
    }
    let name = |h: &Value| clean(h["name"].as_str().unwrap_or(""));
    let words: Vec<&str> = said.split(' ').collect();
    habits
        .iter()
        .find(|h| name(h) == said)
        .or_else(|| habits.iter().find(|h| said.contains(&name(h)) || name(h).contains(&said)))
        .or_else(|| habits.iter().find(|h| name(h).split(' ').any(|w| w.chars().count() > 3 && words.contains(&w))))
}

fn quick_set(app: &AppHandle, what: &str, value: &str) {
    let value: String = value.split_whitespace().collect();
    core::bridge(app, &format!("quick {what} {value}"));
}

// "2 j 15 m" / "45 m" / "< 1 m" (duration di lib/stats.js).
fn short_duration(ms: f64) -> String {
    let minutes = (ms / 60_000.0).round() as i64;
    if minutes < 1 {
        return "< 1 m".into();
    }
    let h = minutes / 60;
    if h > 0 {
        format!("{h} j {} m", minutes % 60)
    } else {
        format!("{minutes} m")
    }
}

// Ringkasan hari ini dari statistik (statsWeek di settings:get; entri terakhir = hari ini).
fn summary_text(app: &AppHandle) -> String {
    let state = settings::state(app);
    let today = state["statsWeek"].as_array().and_then(|w| w.last()).cloned().unwrap_or(Value::Null);
    let n = |key: &str| today[key].as_f64().unwrap_or(0.0);
    let mut parts = Vec::new();
    if n("claudeMs") > 0.0 {
        parts.push(format!("Claude {}", short_duration(n("claudeMs"))));
    }
    for (key, label) in [("focus", "fokus"), ("todos", "tugas selesai"), ("habits", "kebiasaan"), ("reminders", "pengingat")] {
        if n(key) > 0.0 {
            parts.push(format!("{} {label}", n(key)));
        }
    }
    let title = if parts.is_empty() { "Hari yang santai".to_string() } else { parts.join(" · ") };
    let body = match today["top"].as_array().and_then(|t| Some((t.first()?.as_str()?, t.get(1)?.as_f64()?))) {
        Some((song, ms)) => format!("Lagu favorit: {song} ({})", short_duration(ms)),
        None => "Terima kasih sudah bekerja hari ini.".into(),
    };
    format!("{title}. {body}")
}

// "12,3 GB" / "512 MB" (bytes di lib/sysmon.js).
fn bytes_text(n: f64) -> String {
    let gb = n / 1024f64.powi(3);
    if gb >= 1.0 {
        let text = if gb >= 100.0 { format!("{gb:.0}") } else { format!("{gb:.1}") };
        return format!("{} GB", text.replace('.', ","));
    }
    format!("{} MB", (n / 1024f64.powi(2)).round())
}

fn system_text(s: &Value, what: &str) -> String {
    if what == "internet" {
        return match s["online"].as_bool() {
            None => "Sebentar, aku cek dulu koneksinya.".into(),
            Some(true) => match s["ms"].as_f64().filter(|ms| *ms > 0.0) {
                Some(ms) => format!("Internet tersambung, waktu respons {ms} milidetik."),
                None => "Internet tersambung.".into(),
            },
            Some(false) => "Internet sedang putus.".into(),
        };
    }
    let mut parts = Vec::new();
    if let Some(cpu) = s["cpu"].as_f64() {
        parts.push(format!("CPU {cpu}%"));
    }
    if let Some(percent) = s["memory"]["percent"].as_f64() {
        parts.push(format!("RAM {percent}%"));
    }
    if s["disk"].is_object() {
        let name = ["disk", s["disk"]["drive"].as_str().unwrap_or("")].iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" ");
        let free = s["disk"]["free"].as_f64().map_or_else(|| "–".to_string(), bytes_text);
        parts.push(format!("{name} sisa {free}"));
    }
    format!("{}.", parts.join(", "))
}

// "Buka …": tombol panel, aplikasi terpasang (desktop & Microsoft Store), lalu situs terkenal di browser.
fn open_anything(app: &AppHandle, heard: &str, name: &str) {
    if apps::launch_by_name(app, name) {
        return reply(app, heard, &format!("Membuka {name}."), "wink");
    }
    if let Some(url) = apps::known_site(name) {
        apps::shell::open(url);
        return reply(app, heard, &format!("Membuka {name} di browser."), "wink");
    }
    retry(app, heard, &format!("Aku nggak menemukan “{name}”. Coba ucapkan lagi."));
}

// Ucapan untuk membatalkan sesi perintah suara.
pub fn is_cancel(text: &str) -> bool {
    static CANCEL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(udah|sudah|udahan|batal|batalkan|cancel|stop|gak jadi|ga jadi|nggak jadi|enggak jadi|tidak jadi|nggak|gak|enggak|tidak)$").unwrap());
    CANCEL.is_match(text.trim())
}

// Ucapan pendek (1–3 kata, minimal 3 huruf) yang bisa jadi nama aplikasi saja.
pub fn bare_name(text: &str) -> bool {
    let words = text.split_whitespace().count();
    (1..=3).contains(&words) && text.chars().filter(|c| c.is_alphanumeric()).count() >= 3
}

// Bukan perintah yang dikenal: Zeno menjawab sendiri (tanpa AI luar), dengan contoh perintah.
fn fallback(app: &AppHandle, heard: &str) {
    retry(app, heard, "Maaf, aku belum paham. Coba ucapkan lagi, mis. “buka Spotify” atau “putar musik”.");
}

// Gagal paham: tampilkan sebabnya sebentar, lalu island langsung mendengarkan lagi (maks. 2x, lihat
// onVoiceRetry di renderer) supaya pengguna bisa mengulang tanpa memanggil "Ok Zeno" lagi.
fn retry(app: &AppHandle, heard: &str, text: &str) {
    let source = if heard.is_empty() { "Perintah suara".to_string() } else { format!("Kamu: “{heard}”") };
    core::show_peek(app, json!({ "kind": "voice", "mood": "confused", "app": source, "title": text, "seconds": 1.8 }));
    core::emit(app, "kapsul:voice-retry", json!(text));
}

pub fn run_command(app: &AppHandle, heard: &str) {
    let intent = commands::parse(heard, &voice_apps(app), Local::now().naive_local());
    eprintln!("[zenopod] perintah: “{heard}” → {intent:?}");
    if intent != Intent::Empty {
        stats::add(app, "voice");
    }
    let config = core::config(app);
    let first_name = config["user"]["name"].as_str().unwrap_or("").split_whitespace().next().unwrap_or("").to_string();
    let say = |text: &str, mood: &str| reply(app, heard, text, mood);
    match intent {
        // Tidak ada ucapan (mis. panggilan tak sengaja): tutup diam-diam, tanpa kartu.
        Intent::Empty => {}
        Intent::Open(target) => open_anything(app, heard, &target.name),
        // Belum cocok dengan tombol panel: semua aplikasi terpasang, lalu situs terkenal.
        Intent::OpenMissing(query) => open_anything(app, heard, &query),
        Intent::Settings => {
            settings::open(app, "");
            say("Membuka pengaturan.", "wink");
        }
        Intent::Media(command) => {
            let playing = app.state::<Core>().bridge.lock().unwrap().media["playing"] == json!(true);
            if (command == "play" && !playing) || (command == "pause" && playing) {
                core::bridge(app, "toggle");
            }
            if command == "next" || command == "prev" {
                core::bridge(app, command);
            }
            let text = match command {
                "play" => "Oke, musik diputar.",
                "pause" => "Musik dijeda.",
                "next" => "Lagu berikutnya.",
                _ => "Lagu sebelumnya.",
            };
            say(text, "music");
        }
        Intent::Focus(command) => {
            focus::command(app, command, None);
            let minutes = config["focus"]["focusMinutes"].as_f64().unwrap_or(25.0);
            let text = match command {
                "focus" => format!("Mulai fokus {minutes} menit. Semangat!"),
                "pause" => "Fokus dijeda.".into(),
                _ => "Fokus dihentikan.".into(),
            };
            say(&text, "focus");
        }
        Intent::Reminder { title, date, time, when } => {
            reminders::add(app, json!({ "title": title, "date": date, "time": time, "repeat": "none", "note": "" }));
            let day = if when.date() == Local::now().date_naive() { "hari ini" } else { "besok" };
            say(&format!("Siap, aku ingatkan “{title}” {day} jam {}.", indo::hhmm(&when)), "happy");
        }
        Intent::ReminderMissingTime => say("Jam berapa? Coba bilang: ingatkan aku rapat jam 3.", "confused"),
        Intent::Todo(text) => {
            todos::command(app, "add", &json!({ "text": text }));
            say(&format!("Dicatat: {text}."), "happy");
        }
        Intent::Time => say(&format!("Sekarang jam {}.", indo::hhmm(&Local::now())), "clock"),
        Intent::Date => {
            let now = Local::now();
            let text = match indo::hijri_today() {
                Some(hijri) => format!("Hari ini {}, atau {hijri}.", indo::long_date(&now)),
                None => format!("Hari ini {}.", indo::long_date(&now)),
            };
            say(&text, "clock");
        }
        Intent::Weather => {
            let w = super::weather::current();
            if !w.is_object() {
                return say("Cuaca belum diatur. Pilih kota dulu di pengaturan ya.", "confused");
            }
            let s = |key: &str| match &w[key] {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            let mood = if w["look"]["costume"] == "umbrella" { "surprised" } else { "happy" };
            say(
                &format!("Di {} {} derajat, {}. Terasa {} derajat.", s("city"), s("temperature"), s("text").to_lowercase(), s("feels")),
                mood,
            );
        }
        Intent::Greet => {
            let name = if first_name.is_empty() { String::new() } else { format!(" {first_name}") };
            say(&format!("Halo{name}! Ada yang bisa aku bantu?"), "greet");
        }
        Intent::Power(command) => ask::ask_power(app, command, heard),
        Intent::Timer(text) => {
            let Some(ms) = calc::parse_duration(&text) else { return say("Berapa lama? Coba bilang: timer 10 menit.", "confused") };
            let label = format!("Timer {}", calc::duration_label(ms));
            timers::start(app, ms, &label);
            say(&format!("{label} dimulai."), "clock");
        }
        // Fitur timer belum punya fungsi lintas fitur untuk membatalkan: lewat kanalnya (kapsul:timer cancel).
        Intent::TimerCancel => {
            super::send(app, "kapsul:timer", &[json!("cancel"), json!({})]);
            say("Timer dibatalkan.", "happy");
        }
        Intent::Calc(text) => {
            let Some(value) = calc::evaluate(&text) else { return say("Maaf, aku belum bisa menghitung itu.", "confused") };
            if let Ok(mut clipboard) = arboard::Clipboard::new() {
                let _ = clipboard.set_text(value.to_string());
            }
            say(&format!("Hasilnya {}.", calc::format(value)), "happy");
        }
        Intent::Feed => {
            pet::feed(app, "cookie");
            say("Nyam! Terima kasih kuenya.", "eat");
        }
        Intent::Play => {
            super::send(app, "kapsul:pet", &[json!("play")]);
            say("Yeay, main!", "laugh");
        }
        Intent::Quick { what, value, delta } => {
            let q = app.state::<Core>().bridge.lock().unwrap().quick.clone().unwrap_or(Value::Null);
            let target = |now: f64| value.as_deref().and_then(|v| v.parse::<f64>().ok()).unwrap_or_else(|| (now + delta as f64).clamp(0.0, 100.0));
            match what {
                "volume" => {
                    let next = target(q["volume"].as_f64().unwrap_or(50.0));
                    quick_set(app, "volume", &next.to_string());
                    say(&format!("Volume {next}%."), "music");
                }
                "mute" => {
                    let on = value.as_deref() == Some("1");
                    quick_set(app, "mute", if on { "1" } else { "0" });
                    say(if on { "Suara dibisukan." } else { "Suara dinyalakan." }, "happy");
                }
                "brightness" => {
                    let Some(now) = q["brightness"].as_f64() else { return say("Kecerahan layar ini tidak bisa diatur dari Zenopod.", "confused") };
                    let next = target(now);
                    quick_set(app, "brightness", &next.to_string());
                    say(&format!("Kecerahan {next}%."), "happy");
                }
                _ => {
                    let value = value.unwrap_or_default();
                    quick_set(app, what, &value);
                    let name = if what == "wifi" { "Wi-Fi" } else { "Bluetooth" };
                    say(&format!("{name} {}.", if value == "on" { "dinyalakan" } else { "dimatikan" }), "happy");
                }
            }
        }
        Intent::Stats => say(&summary_text(app), "happy"),
        Intent::Habit(text) => {
            let list = config["habits"].as_array().cloned().unwrap_or_default();
            if let Some(found) = find_habit(&list, &text) {
                habits::done(app, found["id"].as_str().unwrap_or(""), true);
                return say(&format!("Mantap! {} tercatat.", found["name"].as_str().unwrap_or("Kebiasaan")), "laugh");
            }
            static DRINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bminum\b").unwrap());
            if DRINK.is_match(&text) {
                wellness::drink(app);
                return say("Sip, minum air tercatat.", "happy");
            }
            say(&format!("Kebiasaan “{text}” belum ada. Tambahkan di Pengaturan › Kebiasaan ya."), "confused");
        }
        Intent::Ocr => {
            let handle = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(400));
                snip::start_snip(&handle);
            });
            say("Seret kotak di sekitar teksnya ya.", "wink");
        }
        Intent::Agenda { tomorrow } => say(&chat::agenda_text(app, tomorrow), "clock"),
        Intent::System(what) => {
            let system = settings::state(app)["systemNow"].clone();
            let mood = if system["online"] == json!(false) { "cry" } else { "happy" };
            say(&system_text(&system, what), mood);
        }
        // "Udah", "batal", "nggak jadi": tutup tanpa minta mengulang.
        Intent::Unknown(text) if is_cancel(&text) => say("Oke.", "happy"),
        // Hanya nama aplikasi / situs ("Teams", "YouTube"): kata "buka" bisa terpotong di awal rekaman.
        Intent::Unknown(text) if bare_name(&text) && (apps::known_site(&text).is_some() || apps::launch_by_name(app, &text)) => {
            if let Some(url) = apps::known_site(&text) {
                apps::shell::open(url);
                say(&format!("Membuka {text} di browser."), "wink");
            } else {
                say(&format!("Membuka {text}."), "wink");
            }
        }
        Intent::Unknown(_) => fallback(app, heard),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cancel_words() {
        assert!(super::is_cancel("udah"));
        assert!(super::is_cancel("nggak jadi"));
        assert!(!super::is_cancel("teams"));
    }

    #[test]
    fn bare_names_are_short() {
        assert!(super::bare_name("teams"));
        assert!(super::bare_name("microsoft teams"));
        assert!(!super::bare_name("ok"));
        assert!(!super::bare_name("tolong carikan resep nasi goreng"));
    }

    #[test]
    fn wake_sensitivity_levels() {
        assert!(super::wake_accepted("low", "high", 0.9));
        assert!(!super::wake_accepted("low", "medium", 0.7));
        assert!(super::wake_accepted("medium", "medium", 0.6));
        assert!(!super::wake_accepted("medium", "low", 0.5));
        assert!(super::wake_accepted("high", "low", 0.35));
        assert!(!super::wake_accepted("high", "low", 0.2));
        assert!(!super::wake_accepted("high", "rejected", 0.9));
    }

    use super::*;

    #[test]
    fn wav_dari_berbagai_bentuk_ipc() {
        assert_eq!(wav_bytes(&json!([82, 73, 70, 70])), b"RIFF");
        assert_eq!(wav_bytes(&json!({ "1": 73, "0": 82 })), b"RI");
        assert_eq!(wav_bytes(&json!("data:audio/wav;base64,UklGRg==")), b"RIFF");
        assert!(wav_bytes(&json!({})).is_empty());
    }

    #[test]
    fn kebiasaan_dari_ucapan() {
        let habits = vec![json!({ "id": "a", "name": "Olahraga" }), json!({ "id": "b", "name": "Baca buku 10 menit" })];
        assert_eq!(find_habit(&habits, "olahraga").unwrap()["id"], "a");
        assert_eq!(find_habit(&habits, "baca buku").unwrap()["id"], "b");
        assert!(find_habit(&habits, "minum air").is_none());
        assert!(find_habit(&habits, "!!").is_none());
    }

    #[test]
    fn teks_sistem_dan_durasi() {
        assert_eq!(system_text(&json!({ "online": true, "ms": 42 }), "internet"), "Internet tersambung, waktu respons 42 milidetik.");
        assert_eq!(system_text(&json!({}), "internet"), "Sebentar, aku cek dulu koneksinya.");
        let s = json!({ "cpu": 12, "memory": { "percent": 60 }, "disk": { "drive": "C:", "free": 53_687_091_200u64 } });
        assert_eq!(system_text(&s, "resources"), "CPU 12%, RAM 60%, disk C: sisa 50,0 GB.");
        assert_eq!(short_duration(8_100_000.0), "2 j 15 m");
        assert_eq!(short_duration(10_000.0), "< 1 m");
        assert_eq!(bytes_text(512.0 * 1024.0 * 1024.0), "512 MB");
    }
}
