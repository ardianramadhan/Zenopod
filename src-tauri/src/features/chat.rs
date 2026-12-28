// Ngobrol dengan Zeno (Claude/ChatGPT/Gemini) + aksi (tool calling). main.js: Ngobrol, Aksi; lib/chat.js.
// API key disimpan terenkripsi (kompatibel safeStorage Electron, lihat secure.rs) di config.json dan tidak
// pernah dikirim ke tampilan. HTTP & tool loop ada di chat/providers.rs, definisi aksi di chat/tools.rs.

pub mod providers;
pub mod tools;

use super::ask::{calc, indo};
use super::voice::commands::{match_app, AppName};
use super::{apps, focus, reminders, settings, stats, timers, todos, voice, Feature};
use crate::core::{self, arg, arg_str};
use crate::{secure, Core};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Weekday};
use providers::{Answer, ClaudeAuth, Provider, PROVIDERS};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use tauri::{AppHandle, Manager};

const HISTORY_TURNS: usize = 10; // pesan terakhir yang diingat
const FORGET_AFTER_MS: i64 = 10 * 60_000; // diam 10 menit = mulai obrolan baru

pub struct Chat;

#[derive(Default)]
struct Conversation {
    // [{ role, content, files?, actions? }] seperti lib/chat.js.
    history: Vec<Value>,
    last_at: i64,
}

static CONVERSATION: LazyLock<Mutex<Conversation>> = LazyLock::new(Default::default);
// Jumlah pertanyaan yang sedang dijawab (kotak chat menampilkan "sedang mengetik").
static BUSY: AtomicUsize = AtomicUsize::new(0);

impl Feature for Chat {
    fn name(&self) -> &'static str {
        "chat"
    }

    fn ready(&self, app: &AppHandle) {
        send_chat(app);
    }

    fn config_changed(&self, app: &AppHandle) {
        send_chat(app);
    }

    fn send(&self, app: &AppHandle, channel: &str, _args: &[Value]) -> bool {
        match channel {
            "kapsul:chat-reset" => {
                reset();
                send_chat(app);
                true
            }
            _ => false,
        }
    }

    fn invoke(&self, app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        Some(match channel {
            "kapsul:chat-send" => chat_send(app, &arg_str(args, 0), &arg(args, 1), &arg(args, 2)),
            "kapsul:ask" => ask_from_search(app, &arg_str(args, 0)),
            "settings:chat-key" => {
                let provider = Some(arg_str(args, 1)).filter(|p| !p.is_empty()).unwrap_or_else(|| "anthropic".into());
                save_key(app, &arg(args, 0), &provider)
            }
            "settings:chat-test" => match ask_zeno(app, "Halo! Perkenalkan dirimu dalam satu kalimat.", Vec::new(), "card") {
                Ok(answer) => json!({ "ok": true, "answer": answer }),
                Err(error) => json!({ "ok": false, "error": error }),
            },
            "settings:chat-models" => account_models(app, &arg_str(args, 0)),
            _ => return None,
        })
    }

    fn settings_state(&self, app: &AppHandle, state: &mut Map<String, Value>) {
        let config = core::config(app);
        let anthropic = &PROVIDERS[0];
        state.insert("chatModels".into(), anthropic.models_json());
        state.insert("chatKeyMask".into(), json!(mask_key(config["chat"]["apiKeyEnc"].as_str().unwrap_or(""))));
        state.insert("chatEnvKey".into(), json!(env_set(anthropic.env)));
        // Per penyedia (tanpa pola key).
        let providers: Map<String, Value> = PROVIDERS
            .iter()
            .map(|p| {
                let info = json!({
                    "label": p.label,
                    "short": p.short,
                    "keyHint": p.key_hint,
                    "keyWhere": p.key_where,
                    "env": p.env,
                    "customModel": p.custom_model,
                    "modelField": p.model_field,
                    "models": p.models_json(),
                    "keyMask": mask_key(config["chat"][p.key_field].as_str().unwrap_or("")),
                    "envKey": env_set(p.env),
                });
                (p.id.to_string(), info)
            })
            .collect();
        state.insert("chatProviders".into(), Value::Object(providers));
    }
}

// ---------- Penyedia & key ----------

fn env_set(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.is_empty())
}

fn active(config: &Value) -> &'static Provider {
    config["chat"]["provider"].as_str().and_then(providers::provider).unwrap_or(&PROVIDERS[0])
}

fn decrypt_key(encrypted: &str) -> String {
    if encrypted.is_empty() {
        return String::new();
    }
    secure::decrypt_b64(encrypted).unwrap_or_default()
}

// "sk-ant-…a1b2" untuk ditampilkan di Pengaturan.
fn mask_key(encrypted: &str) -> String {
    let key: Vec<char> = decrypt_key(encrypted).chars().collect();
    if key.is_empty() {
        return String::new();
    }
    let head: String = key.iter().take(7).collect();
    let tail: String = key[key.len().saturating_sub(4)..].iter().collect();
    format!("{head}…{tail}")
}

// API key penyedia aktif tersedia.
pub fn ready(app: &AppHandle) -> bool {
    let config = core::config(app);
    let p = active(&config);
    config["chat"]["enabled"] == json!(true) && (config["chat"][p.key_field].as_str().is_some_and(|k| !k.is_empty()) || env_set(p.env))
}

// Nama pendek penyedia aktif ("Claude", "ChatGPT", "Gemini").
pub fn short_name(app: &AppHandle) -> String {
    active(&core::config(app)).short.into()
}

// API key hanya lewat sini: dienkripsi sebelum disimpan, tidak pernah dikirim balik utuh.
fn save_key(app: &AppHandle, key: &Value, provider: &str) -> Value {
    let Some(p) = providers::provider(provider) else { return json!({ "ok": false, "error": "Penyedia tidak dikenal." }) };
    let value = key.as_str().map(str::trim).unwrap_or("");
    if !value.is_empty() && !p.key_ok(value) {
        return json!({ "ok": false, "error": p.key_error });
    }
    let encrypted = if value.is_empty() {
        String::new()
    } else {
        match secure::encrypt_b64(value) {
            Some(e) => e,
            None => return json!({ "ok": false, "error": "Enkripsi Windows tidak tersedia." }),
        }
    };
    let mut chat = core::config(app)["chat"].clone();
    chat[p.key_field] = json!(encrypted);
    core::save_config(app, json!({ "chat": chat }));
    reset();
    json!({ "ok": true, "state": settings::state(app) })
}

// Model yang tersedia untuk key tersimpan (OpenAI & Gemini), supaya pilihan model tidak usang.
fn account_models(app: &AppHandle, provider: &str) -> Value {
    let Some(p) = providers::provider(provider).filter(|p| p.id != "anthropic") else { return json!({ "ok": false, "models": [] }) };
    let config = core::config(app);
    let key = Some(decrypt_key(config["chat"][p.key_field].as_str().unwrap_or("")))
        .filter(|k| !k.is_empty())
        .or_else(|| std::env::var(p.env).ok())
        .unwrap_or_default();
    match providers::list_models(provider, &key, &providers::http) {
        Ok(models) => json!({ "ok": true, "models": models }),
        Err(error) => json!({ "ok": false, "error": error, "models": [] }),
    }
}

// ---------- Obrolan ----------

fn reset() {
    CONVERSATION.lock().unwrap().history.clear();
}

fn display() -> Vec<Value> {
    let conversation = CONVERSATION.lock().unwrap();
    if core::now_ms() - conversation.last_at > FORGET_AFTER_MS {
        return Vec::new();
    }
    conversation
        .history
        .iter()
        .map(|m| {
            let files: Vec<Value> = m["files"]
                .as_array()
                .map(|v| v.as_slice())
                .unwrap_or_default()
                .iter()
                .map(|f| json!({ "name": f["name"], "kind": f["kind"] }))
                .collect();
            let actions = if m["actions"].is_array() { m["actions"].clone() } else { json!([]) };
            json!({ "role": m["role"], "text": m["content"], "files": files, "actions": actions })
        })
        .collect()
}

// Kotak chat di panel: riwayat obrolan + status sedang menjawab.
fn send_chat(app: &AppHandle) {
    let payload = json!({
        "messages": display(),
        "busy": BUSY.load(Ordering::SeqCst) > 0,
        "ready": ready(app),
        "provider": short_name(app),
    });
    core::emit(app, "kapsul:chat", payload);
}

// style 'card' = jawaban di kartu kecil / dibacakan; 'chat' = kotak chat (boleh lebih panjang).
fn system_prompt(buddy: &str, user: &str, style: &str, with_tools: bool) -> String {
    let chat = style == "chat";
    let buddy = if buddy.is_empty() { "Zeno" } else { buddy };
    [
        format!("Kamu adalah {buddy}, maskot berbentuk bola kecil yang lucu di aplikasi desktop Zenopod."),
        if user.is_empty() { String::new() } else { format!("Kamu sedang mengobrol dengan {user}.") },
        if chat {
            "Jawab dalam bahasa Indonesia yang santai dan ramah. Ringkas, tapi boleh beberapa paragraf pendek atau daftar sederhana dengan tanda \"-\" kalau perlu (misalnya saat merangkum file). Tanpa tabel dan tanpa judul markdown."
        } else {
            "Jawab dalam bahasa Indonesia yang santai dan ramah, maksimal 2-3 kalimat pendek, karena jawabanmu tampil di kartu kecil dan bisa dibacakan."
        }
        .into(),
        if chat { "Kalau ada file terlampir, gunakan isinya untuk menjawab." } else { "Tanpa markdown, tanpa daftar, tanpa emoji berlebihan." }.into(),
        "Kalau tidak tahu, bilang saja tidak tahu.".into(),
        if with_tools { tools::tool_prompt(Local::now().naive_local()) } else { String::new() },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

// Satu pertanyaan ke penyedia aktif (padanan Chat.ask di lib/chat.js). Memblokir thread pemanggil.
fn converse(app: &AppHandle, text: &str, files: Vec<Value>, style: &str) -> Result<String, String> {
    let config = core::config(app);
    let messages = {
        let mut conversation = CONVERSATION.lock().unwrap();
        let now = core::now_ms();
        if now - conversation.last_at > FORGET_AFTER_MS {
            conversation.history.clear();
        }
        conversation.last_at = now;
        let mut message = json!({ "role": "user", "content": text.chars().take(4000).collect::<String>() });
        if !files.is_empty() {
            message["files"] = json!(files);
        }
        let mut messages = conversation.history.clone();
        messages.push(message);
        messages
    };
    let with_tools = config["chat"]["actions"] == json!(true);
    let text_of = |v: &Value| v.as_str().unwrap_or("").to_string();
    let system = system_prompt(&text_of(&config["buddy"]["name"]), &text_of(&config["user"]["name"]), style, with_tools);
    let tool_list = if with_tools { tools::tools() } else { Vec::new() };
    let mut runner = |name: &str, input: &Value| run_tool(app, name, input);
    let run: Option<&mut tools::Runner> = if with_tools { Some(&mut runner) } else { None };

    let p = active(&config);
    let stored = decrypt_key(config["chat"][p.key_field].as_str().unwrap_or(""));
    let model = text_of(&config["chat"][p.model_field]);
    let result: Answer = match p.id {
        "openai" | "gemini" => {
            let key = if stored.is_empty() { std::env::var(p.env).unwrap_or_default() } else { stored };
            let ask = if p.id == "openai" { providers::ask_openai } else { providers::ask_gemini };
            ask(&key, &providers::pick_model(p, &model), &system, &messages, &tool_list, run, &providers::http)?
        }
        // Claude: tanpa key tersimpan, ANTHROPIC_API_KEY / ANTHROPIC_AUTH_TOKEN dipakai bila ada.
        _ => {
            let auth = ClaudeAuth::resolve(&stored);
            providers::ask_claude(auth.as_ref(), &model, &system, providers::claude_messages(&messages), &tool_list, run, &providers::http)?
        }
    };
    if result.refusal && result.actions.is_empty() {
        return Ok("Maaf, aku tidak bisa membantu yang itu.".into());
    }
    let answer = if result.text.is_empty() { tools::actions_text(&result.actions) } else { result.text };

    let mut reply = json!({ "role": "assistant", "content": if answer.is_empty() { "…" } else { answer.as_str() } });
    if !result.actions.is_empty() {
        reply["actions"] = json!(result.actions);
    }
    {
        let mut conversation = CONVERSATION.lock().unwrap();
        let mut history = messages;
        history.push(reply);
        let skip = history.len().saturating_sub(HISTORY_TURNS);
        history.drain(..skip);
        // Riwayat harus diawali pesan user.
        while history.first().is_some_and(|m| m["role"] != "user") {
            history.remove(0);
        }
        conversation.history = history;
    }
    Ok(if answer.is_empty() { "Hmm, aku kehabisan kata-kata.".into() } else { answer })
}

fn ask_zeno(app: &AppHandle, question: &str, files: Vec<Value>, style: &str) -> Result<String, String> {
    BUSY.fetch_add(1, Ordering::SeqCst);
    send_chat(app);
    let result = converse(app, question, files, style);
    BUSY.fetch_sub(1, Ordering::SeqCst);
    send_chat(app);
    if let Err(error) = &result {
        eprintln!("[zenopod] chat: {error}");
    }
    result
}

// Pertanyaan satu kali (dipakai perintah suara sebagai jawaban cadangan). Memblokir thread pemanggil.
pub fn ask(app: &AppHandle, question: &str) -> Result<String, String> {
    ask_zeno(app, question, Vec::new(), "card")
}

fn not_ready_text(app: &AppHandle) -> String {
    format!("Atur dulu API key {} di Pengaturan › Ngobrol ya.", short_name(app))
}

// Kotak chat: pertanyaan (+ file) → jawaban; riwayat dikirim lewat 'kapsul:chat'.
fn chat_send(app: &AppHandle, text: &str, files: &Value, options: &Value) -> Value {
    let q = text.trim();
    let attached = clean_files(files);
    if q.is_empty() && attached.is_empty() {
        return json!({ "ok": false });
    }
    if !ready(app) {
        return json!({ "ok": false, "error": not_ready_text(app) });
    }
    let question = if q.is_empty() { "Tolong jelaskan file ini." } else { q };
    match ask_zeno(app, question, attached, "chat") {
        Ok(answer) => {
            // Ditanya lewat suara: jawabannya dibacakan.
            if options["spoken"] == json!(true) {
                voice::speak(app, &answer);
            }
            json!({ "ok": true, "answer": answer })
        }
        Err(error) => json!({ "ok": false, "error": error }),
    }
}

// Pertanyaan dari kotak cari: jawaban muncul di kartu.
fn ask_from_search(app: &AppHandle, question: &str) -> Value {
    let q = question.trim();
    if q.is_empty() {
        return json!({ "ok": false });
    }
    if !ready(app) {
        voice::reply(app, q, &not_ready_text(app), "confused");
        return json!({ "ok": false });
    }
    match ask_zeno(app, q, Vec::new(), "card") {
        Ok(answer) => {
            show_answer(app, q, &answer, "happy");
            json!({ "ok": true, "answer": answer })
        }
        Err(error) => {
            voice::reply(app, q, &error, "confused");
            json!({ "ok": false })
        }
    }
}

// Lampiran dari kotak chat: gambar ≤ 5 MB, PDF ≤ 10 MB, teks ≤ 300 rb karakter; maks. 4 file.
pub fn clean_files(files: &Value) -> Vec<Value> {
    const IMAGES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
    let Some(list) = files.as_array() else { return Vec::new() };
    list.iter()
        .take(4)
        .filter_map(|f| {
            let name: String = f["name"].as_str().unwrap_or("file").chars().take(120).collect();
            if let (Some("text"), Some(text)) = (f["kind"].as_str(), f["text"].as_str()) {
                let text: String = text.chars().take(300_000).collect();
                return Some(json!({ "name": name, "mime": "text/plain", "kind": "text", "text": text }));
            }
            let data = f["data"].as_str()?;
            let bytes = data.len() * 3 / 4;
            let mime = f["mime"].as_str().unwrap_or("");
            match f["kind"].as_str() {
                Some("image") if IMAGES.contains(&mime) && bytes <= 5 * 1024 * 1024 => {
                    Some(json!({ "name": name, "mime": mime, "kind": "image", "data": data }))
                }
                Some("pdf") if bytes <= 10 * 1024 * 1024 => Some(json!({ "name": name, "mime": "application/pdf", "kind": "pdf", "data": data })),
                _ => None,
            }
        })
        .collect()
}

// Teks polos untuk kartu (padanan claude.plain di lib/claude.js).
pub fn plain(text: &str, max: usize) -> String {
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)```.*?```").unwrap());
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[`*_#>|]").unwrap());
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\([^)]+\)").unwrap());
    static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
    let t = CODE.replace_all(text, " ");
    let t = MARKS.replace_all(&t, "");
    let t = LINK.replace_all(&t, "$1");
    let clean = SPACE.replace_all(&t, " ").trim().to_string();
    if clean.chars().count() > max {
        let cut: String = clean.chars().take(max.saturating_sub(1)).collect();
        return format!("{}…", cut.trim_end());
    }
    clean
}

// Tampilkan jawaban di kartu (lama tampil mengikuti panjang jawaban) dan bacakan.
pub fn show_answer(app: &AppHandle, question: &str, answer: &str, mood: &str) {
    let config = core::config(app);
    let buddy = config["buddy"]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Zeno").to_string();
    let seconds = (6 + answer.chars().count().div_ceil(20)).min(25);
    core::show_peek(
        app,
        json!({
            "kind": "chat",
            "mood": mood,
            "app": format!("Kamu: “{}”", plain(question, 80)),
            "title": buddy,
            "body": answer,
            "seconds": seconds,
        }),
    );
    voice::speak(app, answer);
}

// ---------- Aksi dari obrolan (tool calling) ----------
// Tiap aksi → { ok, label (chip di kotak chat; kosong = tanpa chip), result (dikirim balik ke AI) }.

fn date_ok(text: &str) -> Option<NaiveDate> {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap());
    RE.is_match(text).then(|| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()).flatten()
}

fn time_ok(text: &str) -> Option<NaiveTime> {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([01]?\d|2[0-3]):[0-5]\d$").unwrap());
    RE.is_match(text).then(|| NaiveTime::parse_from_str(text, "%H:%M").ok()).flatten()
}

fn pad5(text: &str) -> String {
    format!("{text:0>5}")
}

fn local_ms(date: NaiveDate, time: NaiveTime) -> Option<i64> {
    Local.from_local_datetime(&date.and_time(time)).earliest().map(|d| d.timestamp_millis())
}

// Kejadian pertama pada/sesudah sekarang (padanan schedule.nextOccurrence), cadangan bila reminders::add
// tidak mengembalikan `next`.
fn next_occurrence(date: NaiveDate, time: NaiveTime, repeat: &str, now: i64) -> Option<i64> {
    let start = local_ms(date, time)?;
    if repeat == "none" {
        return Some(start);
    }
    let from = now.max(start);
    let mut day = indo::local(from)?.date_naive();
    let mut at = local_ms(day, time)?;
    if at < from {
        day += Duration::days(1);
        at = local_ms(day, time)?;
    }
    while repeat == "weekdays" && matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
        day += Duration::days(1);
        at = local_ms(day, time)?;
    }
    Some(at)
}

fn outcome(ok: bool, label: impl Into<String>, result: Value) -> Result<Value, String> {
    Ok(json!({ "ok": ok, "label": label.into(), "result": result }))
}

fn run_tool(app: &AppHandle, name: &str, input: &Value) -> Result<Value, String> {
    let text = |v: &Value, max: usize| -> String {
        let raw = match v {
            Value::Null => String::new(),
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        raw.trim().chars().take(max).collect()
    };
    let config = core::config(app);
    let now = core::now_ms();
    match name {
        "set_reminder" => {
            let title = text(&input["title"], 120);
            let date = date_ok(&text(&input["date"], 200));
            let time = time_ok(&pad5(&text(&input["time"], 200)));
            let (Some(date), Some(time), false) = (date, time, title.is_empty()) else {
                return outcome(false, "Pengingat gagal: waktunya tidak jelas", json!({ "error": "title, date (YYYY-MM-DD), dan time (HH:MM) wajib" }));
            };
            let repeat = input["repeat"].as_str().filter(|r| ["none", "daily", "weekdays"].contains(r)).unwrap_or("none");
            let next = next_occurrence(date, time, repeat, now).unwrap_or(now);
            if repeat == "none" && next < now - 60_000 {
                return outcome(false, "Pengingat gagal: waktunya sudah lewat", json!({ "error": "waktu sudah lewat" }));
            }
            let saved = reminders::add(
                app,
                json!({
                    "title": title,
                    "date": date.format("%Y-%m-%d").to_string(),
                    "time": time.format("%H:%M").to_string(),
                    "repeat": repeat,
                    "note": text(&input["note"], 200),
                }),
            );
            let when = indo::format_time(saved["next"].as_i64().unwrap_or(next));
            outcome(true, format!("Pengingat · {title} · {when}"), json!({ "when": when }))
        }
        "start_timer" => {
            let ms = (input["minutes"].as_f64().or_else(|| text(&input["minutes"], 20).parse().ok()).unwrap_or(f64::NAN) * 60_000.0).round();
            if !(5000.0..=24.0 * 3_600_000.0).contains(&ms) {
                return outcome(false, "Timer gagal: lamanya tidak valid", json!({ "error": "minutes antara 0.1 dan 1440" }));
            }
            let ms = ms as i64;
            let label = Some(text(&input["label"], 60)).filter(|l| !l.is_empty()).unwrap_or_else(|| format!("Timer {}", calc::duration_label(ms)));
            timers::start(app, ms, &label);
            outcome(true, format!("Timer · {label}"), json!({ "label": label }))
        }
        "focus" => match input["action"].as_str().unwrap_or("") {
            "start" => {
                let minutes = input["minutes"].as_f64().map(f64::round).filter(|m| (1.0..=180.0).contains(m));
                focus::command(app, "focus", minutes);
                let shown = minutes.or_else(|| config["focus"]["focusMinutes"].as_f64()).unwrap_or(25.0);
                outcome(true, format!("Fokus · {shown} menit dimulai"), json!({}))
            }
            action @ ("pause" | "stop") => {
                focus::command(app, action, None);
                outcome(true, if action == "pause" { "Fokus dijeda" } else { "Fokus dihentikan" }, json!({}))
            }
            _ => outcome(false, "Aksi fokus tidak dikenal", json!({ "error": "action: start | pause | stop" })),
        },
        "open_app" => {
            let query = text(&input["name"], 80);
            // Nama resmi dari tombol panel bila cocok; aplikasi terpasang dicari oleh apps::launch_by_name.
            let known: Vec<AppName> = apps::public_items(app)
                .iter()
                .filter_map(|i| i["name"].as_str())
                .map(|n| AppName { name: n.to_string(), priority: 0 })
                .collect();
            let name = match_app(&query, &known).map_or_else(|| query.clone(), |a| a.name.clone());
            if query.is_empty() || !apps::launch_by_name(app, &name) {
                let short: String = query.chars().take(40).collect();
                return outcome(false, format!("Aplikasi “{short}” tidak ditemukan"), json!({ "error": "aplikasi tidak ditemukan" }));
            }
            stats::add(app, "apps");
            outcome(true, format!("Membuka {name}"), json!({ "opened": name }))
        }
        "media_control" => {
            let action = input["action"].as_str().unwrap_or("");
            if !["play", "pause", "next", "prev"].contains(&action) {
                return outcome(false, "Aksi musik tidak dikenal", json!({ "error": "action: play | pause | next | prev" }));
            }
            let media = app.state::<Core>().bridge.lock().unwrap().media.clone();
            let Some(title) = media["title"].as_str().filter(|t| !t.is_empty()) else {
                return outcome(false, "Tidak ada musik yang terbuka", json!({ "error": "tidak ada pemutar media aktif" }));
            };
            let playing = media["playing"] == json!(true);
            if (action == "play" && !playing) || (action == "pause" && playing) {
                core::bridge(app, "toggle");
            }
            if action == "next" || action == "prev" {
                core::bridge(app, action);
            }
            let label = match action {
                "play" => "Musik diputar",
                "pause" => "Musik dijeda",
                "next" => "Lagu berikutnya",
                _ => "Lagu sebelumnya",
            };
            let artist = media["artist"].as_str().filter(|a| !a.is_empty()).map(|a| format!(" - {a}")).unwrap_or_default();
            outcome(true, label, json!({ "track": format!("{title}{artist}") }))
        }
        "add_todo" => {
            let todo = text(&input["text"], 200);
            if todo.is_empty() {
                return outcome(false, "Tugas kosong", json!({ "error": "text wajib" }));
            }
            // Tenggat opsional: tanggal YYYY-MM-DD (+ jam HH:MM, bawaan 17:00).
            let time = time_ok(&pad5(&text(&input["due_time"], 200))).unwrap_or(NaiveTime::from_hms_opt(17, 0, 0).unwrap_or_default());
            let due = date_ok(&text(&input["due_date"], 200)).and_then(|d| local_ms(d, time));
            todos::command(app, "add", &json!({ "text": todo, "due": due }));
            match due {
                Some(due) => {
                    let when = indo::format_time(due);
                    outcome(true, format!("Tugas · {todo} · tenggat {when}"), json!({ "due": when }))
                }
                None => outcome(true, format!("Tugas · {todo}"), json!({})),
            }
        }
        "get_schedule" => {
            let tomorrow = input["day"] == "tomorrow";
            let today = Local::now().date_naive();
            let day_end = local_ms(today + Duration::days(if tomorrow { 2 } else { 1 }), NaiveTime::MIN).unwrap_or(i64::MAX);
            let mut upcoming: Vec<(i64, String)> = config["reminders"]
                .as_array()
                .map(|v| v.as_slice())
                .unwrap_or_default()
                .iter()
                .filter(|r| r["done"] != json!(true))
                .filter_map(|r| Some((r["next"].as_f64()? as i64, r["title"].as_str().unwrap_or("").to_string())))
                .filter(|(next, _)| *next >= now - 60_000 && *next < day_end)
                .collect();
            upcoming.sort_by_key(|(next, _)| *next);
            let reminders: Vec<String> = upcoming.iter().map(|(next, title)| format!("{} {title}", indo::format_time(*next))).collect();
            let todos: Vec<&str> = config["todos"]
                .as_array()
                .map(|v| v.as_slice())
                .unwrap_or_default()
                .iter()
                .filter(|t| t["done"] != json!(true))
                .filter_map(|t| t["text"].as_str())
                .take(20)
                .collect();
            // Membaca saja: tanpa chip.
            outcome(true, "", json!({ "calendar": agenda_text(app, tomorrow), "reminders": reminders, "todos": todos }))
        }
        _ => outcome(false, "", json!({ "error": format!("tool {name} tidak ada") })),
    }
}

// Ringkasan agenda kalender. Fitur kalender belum punya fungsi lintas fitur untuk daftar acara, jadi dipakai
// ringkasan calendarStatus dari settings:get (jumlah + acara berikutnya).
pub fn agenda_text(app: &AppHandle, tomorrow: bool) -> String {
    let config = core::config(app);
    if config["calendar"]["feeds"].as_array().is_none_or(|f| f.is_empty()) {
        return "Kalender belum disambungkan. Tambahkan di Pengaturan › Kalender ya.".into();
    }
    let when = if tomorrow { "Besok" } else { "Hari ini" };
    let status = settings::state(app)["calendarStatus"].clone();
    let today = Local::now().date_naive();
    let day = today + Duration::days(i64::from(tomorrow));
    let start = local_ms(day, NaiveTime::MIN).unwrap_or(0);
    let end = start + 86_400_000;
    let next = &status["next"];
    match next["start"].as_f64().map(|s| s as i64) {
        Some(at) if at < end && next["end"].as_f64().map_or(at, |e| e as i64) > start.max(if tomorrow { 0 } else { core::now_ms() }) => {
            let title = next["title"].as_str().unwrap_or("Acara");
            let detail = if next["allDay"] == json!(true) {
                format!("{title} (seharian)")
            } else {
                format!("{title} jam {}", indo::local(at).map(|d| indo::hhmm(&d)).unwrap_or_default())
            };
            format!("{when} ada acara: {detail}.")
        }
        _ => format!("{when} tidak ada acara lagi."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lampiran_dibersihkan() {
        let big = "A".repeat(8 * 1024 * 1024);
        let files = json!([
            { "name": "a.png", "kind": "image", "mime": "image/png", "data": "AAAA" },
            { "name": "b.bmp", "kind": "image", "mime": "image/bmp", "data": "AAAA" },
            { "name": "c.txt", "kind": "text", "text": "halo" },
            { "name": "d.pdf", "kind": "pdf", "mime": "x", "data": big },
            { "name": "e.pdf", "kind": "pdf", "data": "AAAA" }
        ]);
        let clean = clean_files(&files);
        let names: Vec<&str> = clean.iter().map(|f| f["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["a.png", "c.txt", "d.pdf"]);
        assert_eq!(clean[1]["mime"], "text/plain");
        assert!(clean_files(&json!(null)).is_empty());
    }

    #[test]
    fn teks_polos() {
        assert_eq!(plain("**Halo** [dunia](http://x)  `kode`", 80), "Halo dunia kode");
        assert_eq!(plain("abcdefghij", 5), "abcd…");
    }

    #[test]
    fn prompt_sistem() {
        let prompt = system_prompt("", "Ardian", "card", false);
        assert!(prompt.starts_with("Kamu adalah Zeno,"));
        assert!(prompt.contains("Kamu sedang mengobrol dengan Ardian."));
        assert!(prompt.contains("maksimal 2-3 kalimat"));
        assert!(system_prompt("Bulat", "", "chat", true).contains("lewat tool"));
    }

    #[test]
    fn jam_dan_kejadian_berikutnya() {
        assert_eq!(pad5("9:00"), "09:00");
        assert!(time_ok("24:00").is_none());
        assert!(date_ok("2026-02-30").is_none());
        let date = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap(); // Sabtu
        let time = NaiveTime::from_hms_opt(8, 0, 0).unwrap();
        let start = local_ms(date, time).unwrap();
        let next = next_occurrence(date, time, "weekdays", start - 1000).unwrap();
        assert_eq!(indo::local(next).unwrap().weekday(), Weekday::Mon);
        assert_eq!(next_occurrence(date, time, "none", 0), Some(start));
        assert_eq!(next_occurrence(date, time, "daily", start + 1000).unwrap() - start, 86_400_000);
    }
}
