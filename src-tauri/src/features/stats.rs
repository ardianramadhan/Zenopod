// Statistik harian, peliharaan Zeno (data), waktu layar, laporan mingguan, ringkasan hari ini.
// main.js: Statistik harian, Waktu layar & laporan mingguan; lib/stats.js.
//
// stats.json (folder data, sama dengan versi Electron), 30 hari terakhir:
//   { days: { "2026-10-13": Hari }, habits: { id: ["2026-10-13", …] }, pet: { hunger, xp, level, updatedAt },
//     weeklyShownFor, lastSummary, updateSeen, … }
// Hari: { claudeMs, focus, focusMs, todos, reminders, water, eyes, apps, voice, feeds, habits,
//         songs: { "Judul · Artis": ms }, screen: { "Google Chrome": ms }, waterMl, waterLog, habitIds }
// Data disimpan sebagai serde_json::Value supaya bidang yang tidak dikenal (dari fitur lain) tetap utuh.

use super::Feature;
use crate::core::{self, arg_str};
use chrono::{Datelike, Duration as Days, Local, NaiveDate, Timelike};
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, Once};
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Manager};

const KEEP_DAYS: usize = 30;
const HUNGER_PER_HOUR: f64 = 12.5;
const XP: [(&str, f64); 7] = [("focus", 20.0), ("habits", 10.0), ("todos", 5.0), ("reminders", 3.0), ("water", 2.0), ("eyes", 2.0), ("feeds", 1.0)];
const DAY_FIELDS: [&str; 11] = ["claudeMs", "focus", "focusMs", "todos", "reminders", "water", "eyes", "apps", "voice", "feeds", "habits"];

// ---------- Bantuan bersama (juga dipakai modul produktivitas lain) ----------

pub fn day_key(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

pub fn today_key() -> String {
    day_key(Local::now().date_naive())
}

// Angka JSON: bilangan bulat tetap bulat (seperti JSON.stringify di JS), pecahan tetap pecahan.
pub fn num(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

fn f(v: &Value) -> f64 {
    v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0)
}

// "2 j 15 m" / "45 m" / "< 1 m"
pub fn duration(ms: f64) -> String {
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

// Nama Zeno dari Pengaturan, atau nama bawaan.
pub fn buddy(app: &AppHandle, fallback: &str) -> String {
    core::config(app)["buddy"]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(fallback).to_string()
}

// Senin minggu ini (atau minggu tanggal itu).
pub fn monday_of(date: NaiveDate) -> NaiveDate {
    date - Days::days(date.weekday().num_days_from_monday() as i64)
}

fn empty_day() -> Map<String, Value> {
    let mut day = Map::new();
    for field in DAY_FIELDS {
        day.insert(field.into(), json!(0));
    }
    day.insert("songs".into(), json!({}));
    day.insert("screen".into(), json!({}));
    day
}

// { ...emptyDay(), ...saved }
fn with_defaults(saved: Option<&Value>) -> Map<String, Value> {
    let mut day = empty_day();
    if let Some(Value::Object(saved)) = saved {
        for (key, value) in saved {
            day.insert(key.clone(), value.clone());
        }
    }
    day
}

fn sum_values(v: &Value) -> f64 {
    v.as_object().map(|o| o.values().map(f).sum()).unwrap_or(0.0)
}

// ---------- Penyimpanan (port kelas Stats di lib/stats.js) ----------

pub struct Store {
    pub data: Value,
    // Level baru yang belum dikabarkan (onLevelUp di versi JS).
    levels: Vec<i64>,
}

impl Store {
    pub fn new(saved: Option<Value>, now: i64) -> Store {
        let mut data = json!({ "days": {}, "habits": {}, "pet": { "hunger": 80, "xp": 0, "level": 1, "updatedAt": now } });
        if let Some(Value::Object(saved)) = saved {
            let mut pet = data["pet"].clone();
            if let (Some(pet), Some(over)) = (pet.as_object_mut(), saved.get("pet").and_then(Value::as_object)) {
                for (key, value) in over {
                    pet.insert(key.clone(), value.clone());
                }
            }
            let mut next = saved.clone();
            for key in ["days", "habits"] {
                if !next.get(key).is_some_and(Value::is_object) {
                    next.insert(key.into(), json!({}));
                }
            }
            next.insert("pet".into(), pet);
            data = Value::Object(next);
        }
        Store { data, levels: Vec::new() }
    }

    // Isi untuk ditulis: hanya 30 hari terakhir.
    pub fn trimmed(&mut self) -> Value {
        if let Some(days) = self.data["days"].as_object_mut() {
            let mut keys: Vec<String> = days.keys().cloned().collect();
            keys.sort();
            let drop = keys.len().saturating_sub(KEEP_DAYS);
            for key in &keys[..drop] {
                days.remove(key);
            }
        }
        self.data.clone()
    }

    pub fn day(&mut self, key: &str) -> &mut Map<String, Value> {
        if !self.data["days"].is_object() {
            self.data["days"] = json!({});
        }
        let days = self.data["days"].as_object_mut().expect("days");
        let day = with_defaults(days.get(key));
        days.insert(key.into(), Value::Object(day));
        days.get_mut(key).and_then(Value::as_object_mut).expect("day")
    }

    pub fn today(&mut self) -> &mut Map<String, Value> {
        self.day(&today_key())
    }

    // Tambah hitungan (fokus, tugas, …) dan XP Zeno kalau ada.
    pub fn add(&mut self, field: &str, amount: f64) {
        let d = self.today();
        let next = d.get(field).map(f).unwrap_or(0.0) + amount;
        d.insert(field.into(), num(next));
        if let Some((_, xp)) = XP.iter().find(|(k, _)| *k == field) {
            self.gain_xp(xp * amount);
        }
    }

    fn add_to(&mut self, bucket: &str, name: &str, ms: f64) {
        let d = self.today();
        if !d.get(bucket).is_some_and(Value::is_object) {
            d.insert(bucket.into(), json!({}));
        }
        let map = d.get_mut(bucket).and_then(Value::as_object_mut).expect("bucket");
        let next = map.get(name).map(f).unwrap_or(0.0) + ms;
        map.insert(name.into(), num(next));
    }

    pub fn song(&mut self, name: &str, ms: f64) {
        if !name.is_empty() {
            self.add_to("songs", name, ms);
        }
    }

    pub fn screen(&mut self, app: &str, ms: f64) {
        if !app.is_empty() && ms > 0.0 {
            self.add_to("screen", app, ms);
        }
    }

    // Waktu layar per aplikasi, digabung dari beberapa hari (terlama dulu).
    pub fn screen_apps(&self, keys: &[String]) -> Vec<(String, f64)> {
        let mut total: Vec<(String, f64)> = Vec::new();
        for key in keys {
            if let Some(screen) = self.data["days"][key.as_str()]["screen"].as_object() {
                for (app, ms) in screen {
                    match total.iter_mut().find(|(name, _)| name == app) {
                        Some((_, sum)) => *sum += f(ms),
                        None => total.push((app.clone(), f(ms))),
                    }
                }
            }
        }
        total.sort_by(|a, b| b.1.total_cmp(&a.1));
        total
    }

    // Laporan satu minggu (Senin–Minggu) yang dimulai di `monday`.
    pub fn week_report(&self, monday: NaiveDate) -> Value {
        let keys: Vec<String> = (0..7).map(|i| day_key(monday + Days::days(i))).collect();
        let days: Vec<Map<String, Value>> = keys.iter().map(|k| with_defaults(self.data["days"].get(k.as_str()))).collect();
        let sum = |pick: &dyn Fn(&Map<String, Value>) -> f64| days.iter().map(pick).sum::<f64>();
        let field = |name: &'static str| move |d: &Map<String, Value>| d.get(name).map(f).unwrap_or(0.0);
        let screen = |d: &Map<String, Value>| d.get("screen").map(sum_values).unwrap_or(0.0);
        let apps: Vec<Value> = self.screen_apps(&keys).into_iter().take(5).map(|(name, ms)| json!({ "name": name, "ms": num(ms) })).collect();
        json!({
            "from": keys[0],
            "to": keys[6],
            "screenMs": num(sum(&screen)),
            "apps": apps,
            "focusMs": num(sum(&field("focusMs"))),
            "focus": num(sum(&field("focus"))),
            "listenMs": num(sum(&|d| d.get("songs").map(sum_values).unwrap_or(0.0))),
            "todos": num(sum(&field("todos"))),
            "habits": num(sum(&field("habits"))),
            "activeDays": days.iter().filter(|d| screen(d) > 0.0 || d.get("focusMs").map(f).unwrap_or(0.0) > 0.0).count(),
        })
    }

    pub fn top_song(&mut self, key: &str) -> Option<(String, f64)> {
        let day = self.day(key);
        let songs = day.get("songs").and_then(Value::as_object)?;
        let mut list: Vec<(String, f64)> = songs.iter().map(|(name, ms)| (name.clone(), f(ms))).collect();
        list.sort_by(|a, b| b.1.total_cmp(&a.1));
        list.into_iter().next()
    }

    // 7 hari terakhir (lama → baru), untuk Pengaturan › Statistik.
    pub fn week(&mut self, today: NaiveDate) -> Vec<Value> {
        (0..7)
            .rev()
            .map(|i| {
                let key = day_key(today - Days::days(i));
                let top = self.top_song(&key);
                let mut day = Map::new();
                day.insert("key".into(), json!(key));
                for (k, v) in with_defaults(self.data["days"].get(key.as_str())) {
                    day.insert(k, v);
                }
                day.insert("top".into(), top.map(|(name, ms)| json!([name, num(ms)])).unwrap_or(Value::Null));
                Value::Object(day)
            })
            .collect()
    }

    // ---------- Zeno peliharaan ----------

    pub fn pet(&mut self, now: i64) -> Value {
        let p = &mut self.data["pet"];
        let hours = ((now as f64 - f(&p["updatedAt"])) / 3_600_000.0).max(0.0);
        // Lapar hanya turun saat Zenopod menyala (lompatan > 2 jam = laptop mati/tidur, tidak dihitung).
        if hours < 2.0 {
            p["hunger"] = num((f(&p["hunger"]) - hours * HUNGER_PER_HOUR).max(0.0));
        }
        p["updatedAt"] = json!(now);
        let mut out = p.clone();
        out["needed"] = num(xp_for_level(f(&p["level"])));
        out
    }

    pub fn feed(&mut self, amount: f64, now: i64) -> Value {
        self.pet(now);
        let hunger = (f(&self.data["pet"]["hunger"]) + amount).min(100.0);
        self.data["pet"]["hunger"] = num(hunger);
        self.add("feeds", 1.0);
        self.pet(now)
    }

    pub fn gain_xp(&mut self, amount: f64) {
        let p = &mut self.data["pet"];
        let mut xp = f(&p["xp"]) + amount;
        let mut level = f(&p["level"]).max(1.0);
        while xp >= xp_for_level(level) {
            xp -= xp_for_level(level);
            level += 1.0;
            self.levels.push(level as i64);
        }
        p["xp"] = num(xp);
        p["level"] = num(level);
    }

    fn take_levels(&mut self) -> Vec<i64> {
        std::mem::take(&mut self.levels)
    }
}

// XP yang dibutuhkan untuk naik dari level ini.
fn xp_for_level(level: f64) -> f64 {
    100.0 * level
}

// ---------- Keadaan global ----------

static STORE: Mutex<Option<Store>> = Mutex::new(None);
static DIRTY: AtomicBool = AtomicBool::new(false);
static SAVER: Once = Once::new();

fn file() -> std::path::PathBuf {
    core::data_dir().join("stats.json")
}

fn load() -> Store {
    let saved = std::fs::read_to_string(file()).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
    Store::new(saved, core::now_ms())
}

fn write(data: &Value) {
    let path = file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Tulis ke file sementara lalu ganti nama: stats.json tidak pernah setengah tertulis.
    let tmp = path.with_extension("json.tmp");
    let result = serde_json::to_string(data)
        .map_err(std::io::Error::other)
        .and_then(|text| std::fs::write(&tmp, text))
        .and_then(|_| std::fs::rename(&tmp, &path));
    if let Err(error) = result {
        eprintln!("[zenopod] stats.json: {error}");
    }
}

// Simpan paling lambat 2 detik setelah berubah (seperti save() yang ditunda di versi JS).
fn start_saver() {
    SAVER.call_once(|| {
        thread::spawn(|| loop {
            thread::sleep(Duration::from_secs(2));
            if DIRTY.swap(false, Ordering::Relaxed) {
                let data = STORE.lock().unwrap().as_mut().map(Store::trimmed);
                if let Some(data) = data {
                    write(&data);
                }
            }
        });
    });
}

// Baca/ubah data statistik; perubahan disimpan otomatis. Naik level = kartu peek.
pub fn with<R>(app: &AppHandle, f: impl FnOnce(&mut Store) -> R) -> R {
    let (result, levels) = {
        let mut guard = STORE.lock().unwrap();
        let store = guard.get_or_insert_with(load);
        let result = f(store);
        (result, store.take_levels())
    };
    DIRTY.store(true, Ordering::Relaxed);
    start_saver();
    for level in levels {
        level_up(app, level);
    }
    result
}

fn level_up(app: &AppHandle, level: i64) {
    let name = buddy(app, "Zeno");
    core::show_peek(
        app,
        json!({
            "kind": "pet",
            "mood": "laugh",
            "sound": "levelup",
            "costume": "party",
            "app": format!("{name} naik level!"),
            "title": format!("Level {level}"),
            "body": "Terima kasih sudah rajin hari ini.",
            "seconds": 7,
        }),
    );
}

// Bidang teratas stats.json (mis. updateSeen untuk pembaruan): lewat sini, jangan tulis stats.json sendiri.
#[allow(dead_code)] // dipakai fitur pembaruan
pub fn get(app: &AppHandle, key: &str) -> Value {
    with(app, |s| s.data[key].clone())
}

#[allow(dead_code)] // dipakai fitur pembaruan
pub fn set(app: &AppHandle, key: &str, value: Value) {
    with(app, |s| s.data[key] = value);
}

// Tambah hitungan statistik hari ini (mis. "reminders", "focus", "songs", "apps").
pub fn add(app: &AppHandle, key: &str) {
    add_by(app, key, 1.0);
}

// statsAdd(field, amount): mis. add_by(app, "claudeMs", 30000.0) dari fitur Claude.
pub fn add_by(app: &AppHandle, key: &str, amount: f64) {
    with(app, |s| s.add(key, amount));
    send(app);
}

// ---------- Kirim ke island ----------

static SEND_GEN: AtomicU64 = AtomicU64::new(0);

// kapsul:stats (ditunda 300 ms supaya beberapa perubahan beruntun cukup sekali kirim).
pub fn send(app: &AppHandle) {
    let gen = SEND_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        if SEND_GEN.load(Ordering::Relaxed) != gen {
            return;
        }
        let payload = with(&app, payload);
        core::emit(&app, "kapsul:stats", payload);
        core::settings_changed(&app);
    });
}

fn payload(s: &mut Store) -> Value {
    let key = today_key();
    let top = s.top_song(&key);
    let mut today = s.day(&key).clone();
    let songs = today.remove("songs").unwrap_or(Value::Null);
    let week: Vec<Value> = s
        .week(Local::now().date_naive())
        .iter()
        .map(|d| {
            json!({
                "key": d["key"], "focus": d["focus"], "focusMs": d["focusMs"],
                "listenMs": num(sum_values(&d["songs"])), "waterMl": d.get("waterMl").cloned().filter(|v| !v.is_null()).unwrap_or(json!(0)),
            })
        })
        .collect();
    // Ringkasan musik di detail Musik: 5 lagu terlama hari ini + total waktu dengar.
    let mut list: Vec<(String, f64)> = songs.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), f(v))).collect()).unwrap_or_default();
    list.sort_by(|a, b| b.1.total_cmp(&a.1));
    let music = json!({
        "listenMs": num(sum_values(&songs)),
        "count": list.len(),
        "songs": list.iter().take(5).map(|(name, ms)| json!({ "name": name, "ms": num(*ms) })).collect::<Vec<_>>(),
    });
    today.insert("top".into(), top.map(|(name, ms)| json!([name, num(ms)])).unwrap_or(Value::Null));
    json!({ "today": today, "pet": s.pet(core::now_ms()), "week": week, "music": music })
}

// ---------- Waktu layar ----------
// Native mengirim aplikasi di depan saat berganti; tiap 15 dtk waktunya ditambahkan ke aplikasi itu,
// kecuali saat layar terkunci (LockApp = tanpa nama), laptop tidur, atau idle > 2 menit (video tetap dihitung).

const SCREEN_TICK_MS: i64 = 15_000;
const IDLE_LIMIT_MS: i64 = 120_000;
const NOT_SCREEN: [&str; 6] = ["zenopod", "electron", "lockapp", "searchhost", "shellexperiencehost", "startmenuexperiencehost"];

struct Screen {
    app: Option<String>,
    at: i64,
    ticks: u64,
}

static SCREEN: Mutex<Screen> = Mutex::new(Screen { app: None, at: 0, ticks: 0 });

fn not_screen(name: &str) -> bool {
    NOT_SCREEN.iter().any(|n| n.eq_ignore_ascii_case(name))
}

// Lama tanpa input (keyboard/mouse). GetLastInputInfo hanya memberi waktu input terakhir dalam detik sejak
// boot, jadi dibandingkan dengan pembacaan sebelumnya (diperbarui tiap 5 dtk oleh thread di start).
static LAST_INPUT: Mutex<(u32, i64)> = Mutex::new((0, 0));

pub fn idle_ms() -> i64 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let ok = unsafe { GetLastInputInfo(&mut info) }.as_bool();
    let now = core::now_ms();
    let mut last = LAST_INPUT.lock().unwrap();
    if last.1 == 0 || (ok && info.dwTime != last.0) {
        *last = (info.dwTime, now);
    }
    now - last.1
}

fn media_playing(app: &AppHandle) -> bool {
    app.state::<crate::Core>().bridge.lock().unwrap().media["playing"] == json!(true)
}

fn screen_tick(app: &AppHandle) {
    let now = core::now_ms();
    let foreground = {
        let mut screen = SCREEN.lock().unwrap();
        let elapsed = now - screen.at;
        screen.at = now;
        // Lompatan besar = laptop baru bangun dari tidur: tidak dihitung.
        match &screen.app {
            Some(name) if elapsed <= 4 * SCREEN_TICK_MS => Some((name.clone(), elapsed)),
            _ => None,
        }
    };
    let Some((name, elapsed)) = foreground else { return };
    if idle_ms() > IDLE_LIMIT_MS && !media_playing(app) {
        return;
    }
    with(app, |s| s.screen(&name, elapsed as f64));
}

fn on_foreground(app: &AppHandle, message: &Value) {
    screen_tick(app);
    let name: String = arg_str(std::slice::from_ref(&message["app"]), 0).trim().chars().take(60).collect();
    let process = arg_str(std::slice::from_ref(&message["process"]), 0);
    let next = (!name.is_empty() && !not_screen(&process) && !not_screen(&name)).then_some(name);
    SCREEN.lock().unwrap().app = next;
}

fn weekly_reports(s: &Store) -> (Value, Value) {
    let this_monday = monday_of(Local::now().date_naive());
    let last = this_monday - Days::days(7);
    (s.week_report(last), s.week_report(last - Days::days(7)))
}

// Selisih terhadap minggu sebelumnya: "12% lebih sedikit" / None kalau tidak ada pembanding.
pub fn change_text(now: f64, before: f64) -> Option<String> {
    if !(before > 30.0 * 60_000.0) || !(now > 0.0) {
        return None;
    }
    let pct = ((now - before) / before * 100.0).round() as i64;
    if pct.abs() < 3 {
        return Some("sama seperti minggu sebelumnya".into());
    }
    Some(format!("{}% {} dari minggu sebelumnya", pct.abs(), if pct < 0 { "lebih sedikit" } else { "lebih banyak" }))
}

pub fn send_screen(app: &AppHandle) {
    let payload = with(app, |s| {
        let key = today_key();
        let total = sum_values(&s.day(&key)["screen"]);
        let apps = s.screen_apps(&[key]);
        let week: Vec<Value> =
            s.week(Local::now().date_naive()).iter().map(|d| json!({ "key": d["key"], "ms": num(sum_values(&d["screen"])) })).collect();
        let (mut last, before) = weekly_reports(s);
        let last_week = if f(&last["screenMs"]) > 0.0 || f(&last["focusMs"]) > 0.0 {
            last["change"] = json!(change_text(f(&last["screenMs"]), f(&before["screenMs"])));
            last
        } else {
            Value::Null
        };
        json!({
            "today": {
                "totalMs": num(total),
                "apps": apps.iter().take(6).map(|(name, ms)| json!({ "name": name, "ms": num(*ms) })).collect::<Vec<_>>(),
                "count": apps.len(),
            },
            "week": week,
            "lastWeek": last_week,
        })
    });
    core::emit(app, "kapsul:screen", payload);
}

// Senin (mulai jam 9, atau saat pertama dibuka sesudahnya): ringkasan minggu lalu, sekali per minggu.
// force: dari tombol pratinjau di Pengaturan (tanpa menandai sudah tampil).
pub fn check_weekly(app: &AppHandle, force: bool) {
    let now = Local::now();
    let monday = day_key(monday_of(now.date_naive()));
    let config = core::config(app);
    let reports = with(app, |s| {
        if !force {
            if config["stats"]["weekly"] != json!(true) || s.data["weeklyShownFor"] == json!(monday) {
                return None;
            }
            if now.weekday().num_days_from_sunday() == 1 && now.hour() < 9 {
                return None;
            }
            s.data["weeklyShownFor"] = json!(monday);
        }
        Some(weekly_reports(s))
    });
    let Some((last, before)) = reports else { return };
    let (screen, focus_ms) = (f(&last["screenMs"]), f(&last["focusMs"]));
    if !(screen > 0.0 || focus_ms > 0.0) {
        if force {
            core::show_peek(
                app,
                json!({
                    "kind": "weekly", "mood": "thinking", "app": "Laporan minggu lalu", "title": "Belum ada data minggu lalu",
                    "body": "Zeno mulai mencatat waktu layar & fokus minggu ini. Laporan pertama muncul Senin depan.", "seconds": 7,
                }),
            );
        }
        return;
    }
    let change = change_text(screen, f(&before["screenMs"])).map(|c| format!(", {c}")).unwrap_or_default();
    let mut lines = Vec::new();
    if screen > 0.0 {
        lines.push(format!("Waktu layar {}{change}.", duration(screen)));
    }
    if let Some(top) = last["apps"].get(0) {
        lines.push(format!("Paling lama di {} ({}).", top["name"].as_str().unwrap_or(""), duration(f(&top["ms"]))));
    }
    if focus_ms > 0.0 {
        lines.push(format!("Fokus {} dalam {} sesi.", duration(focus_ms), f(&last["focus"])));
    }
    if f(&last["listenMs"]) > 0.0 {
        lines.push(format!("Musik {}.", duration(f(&last["listenMs"]))));
    }
    if f(&last["todos"]) > 0.0 {
        lines.push(format!("{} tugas selesai.", f(&last["todos"])));
    }
    core::show_peek(
        app,
        json!({
            "kind": "weekly",
            "mood": "starstruck",
            "sound": "today",
            "app": "Laporan minggu lalu",
            "title": format!("{} hari aktif minggu lalu", last["activeDays"]),
            "body": lines.join(" "),
            "seconds": 14,
            "actions": [{ "id": "ok", "label": "Oke" }, { "id": "open", "label": "Lihat detail", "primary": true }],
        }),
    );
}

// ---------- Ringkasan hari ini ----------

// { title, body } untuk kartu ringkasan (juga dipakai jawaban suara "statistik hari ini").
pub fn summary_text(app: &AppHandle) -> (String, String) {
    with(app, |s| {
        let key = today_key();
        let top = s.top_song(&key);
        let d = s.day(&key).clone();
        let n = |k: &str| d.get(k).map(f).unwrap_or(0.0);
        let mut parts = Vec::new();
        if n("claudeMs") > 0.0 {
            parts.push(format!("Claude {}", duration(n("claudeMs"))));
        }
        for (field, label) in [("focus", "fokus"), ("todos", "tugas selesai"), ("habits", "kebiasaan"), ("reminders", "pengingat")] {
            if n(field) > 0.0 {
                parts.push(format!("{} {label}", n(field)));
            }
        }
        let title = if parts.is_empty() { "Hari yang santai".to_string() } else { parts.join(" · ") };
        let body = match top {
            Some((name, ms)) => format!("Lagu favorit: {name} ({})", duration(ms)),
            None => "Terima kasih sudah bekerja hari ini.".to_string(),
        };
        (title, body)
    })
}

pub fn show_summary(app: &AppHandle) {
    let (title, body) = summary_text(app);
    let name = buddy(app, "Zeno");
    core::show_peek(
        app,
        json!({ "kind": "stats", "mood": "happy", "sound": "today", "app": format!("{name} · Ringkasan hari ini"), "title": title, "body": body, "seconds": 12 }),
    );
}

// Tiap 30 dtk: catat lagu yang diputar; ringkasan sekali sehari di jam yang dipilih.
// (Lama Claude bekerja dicatat fitur Claude lewat add_by("claudeMs", …).)
fn tick(app: &AppHandle) {
    let media = app.state::<crate::Core>().bridge.lock().unwrap().media.clone();
    let title = media["title"].as_str().unwrap_or("");
    if media["playing"] == json!(true) && !title.is_empty() {
        let artist = media["artist"].as_str().unwrap_or("");
        let name = if artist.is_empty() { title.to_string() } else { format!("{title} · {artist}") };
        with(app, |s| s.song(&name, 30_000.0));
    }

    let config = core::config(app);
    let time = config["stats"]["time"].as_str().filter(|t| !t.is_empty()).unwrap_or("20:00");
    let mut parts = time.split(':').map(|p| p.trim().parse::<u32>().ok());
    let (hh, mm) = (parts.next().flatten(), parts.next().flatten());
    let now = Local::now();
    let due = match (hh, mm) {
        (Some(hh), Some(mm)) => now.hour() > hh || (now.hour() == hh && now.minute() >= mm),
        _ => false,
    };
    if config["stats"]["summary"] == json!(true) && due {
        let key = today_key();
        let fresh = with(app, |s| {
            let fresh = s.data["lastSummary"] != json!(key);
            if fresh {
                s.data["lastSummary"] = json!(key);
            }
            fresh
        });
        if fresh {
            show_summary(app);
        }
    }
    send(app);
}

// ---------- Fitur ----------

pub struct Stats;

impl Feature for Stats {
    fn name(&self) -> &'static str {
        "stats"
    }

    fn start(&self, app: &AppHandle) {
        SCREEN.lock().unwrap().at = core::now_ms();
        idle_ms();
        let handle = app.clone();
        thread::spawn(move || {
            let mut elapsed = 0u64;
            loop {
                thread::sleep(Duration::from_secs(5));
                elapsed += 5;
                idle_ms();
                if elapsed.is_multiple_of(15) {
                    screen_tick(&handle);
                    let ticks = {
                        let mut screen = SCREEN.lock().unwrap();
                        screen.ticks += 1;
                        screen.ticks
                    };
                    // Detail Perangkat diperbarui tiap menit selama panel terbuka.
                    if core::island_expanded(&handle) && ticks % 4 == 0 {
                        send_screen(&handle);
                    }
                }
                if elapsed.is_multiple_of(30) {
                    tick(&handle);
                }
                if elapsed == 20 || (elapsed > 20 && (elapsed - 20).is_multiple_of(1800)) {
                    check_weekly(&handle, false);
                }
            }
        });
    }

    fn ready(&self, app: &AppHandle) {
        send_screen(app);
        send(app);
    }

    fn invoke(&self, app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        // Pratinjau sapaan ditangani fitur sapaan (kanal yang sama, jenis lain).
        if channel != "settings:preview" {
            return None;
        }
        match arg_str(args, 0).as_str() {
            "summary" => show_summary(app),
            "weekly" => check_weekly(app, true),
            _ => return None,
        }
        Some(json!(true))
    }

    fn bridge(&self, app: &AppHandle, message: &Value) {
        if message["type"] == "foreground" {
            on_foreground(app, message);
        }
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "weekly" {
            return None;
        }
        // Renderer membuka detail Perangkat (lastPeek 'weekly').
        if action == "open" {
            core::end_peek(app);
            core::set_expanded(app, true, true, false);
            return Some(true);
        }
        Some(false)
    }

    fn settings_state(&self, app: &AppHandle, state: &mut Map<String, Value>) {
        let (week, pet) = with(app, |s| {
            let week: Vec<Value> = s
                .week(Local::now().date_naive())
                .into_iter()
                .map(|mut d| {
                    if let Some(d) = d.as_object_mut() {
                        d.remove("songs");
                    }
                    d
                })
                .collect();
            (week, s.pet(core::now_ms()))
        });
        state.insert("statsWeek".into(), json!(week));
        state.insert("pet".into(), pet);
    }

    fn expanded(&self, app: &AppHandle, open: bool) {
        if open {
            send_screen(app);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Store {
        Store::new(None, core::now_ms())
    }

    #[test]
    fn waktu_layar_dijumlahkan_dan_diurutkan() {
        let mut s = fresh();
        s.screen("Google Chrome", 60_000.0);
        s.screen("Visual Studio Code", 90_000.0);
        s.screen("Google Chrome", 60_000.0);
        s.screen("", 10_000.0);
        s.screen("Spotify", -5.0);
        assert_eq!(
            s.screen_apps(&[today_key()]),
            vec![("Google Chrome".to_string(), 120_000.0), ("Visual Studio Code".to_string(), 90_000.0)]
        );
    }

    #[test]
    fn laporan_mingguan_senin_sampai_minggu() {
        let mut s = fresh();
        s.data["days"] = json!({
            "2026-10-12": { "screen": { "Chrome": 3_600_000 }, "focusMs": 1_500_000, "focus": 1, "songs": { "A · B": 600_000 } },
            "2026-10-14": { "screen": { "Chrome": 1_800_000, "Code": 7_200_000 }, "todos": 2 },
            "2026-10-18": { "screen": { "Code": 600_000 } },
            "2026-10-19": { "screen": { "Chrome": 99_000_000 } },
        });
        let r = s.week_report(NaiveDate::from_ymd_opt(2026, 10, 12).unwrap());
        assert_eq!(r["from"], "2026-10-12");
        assert_eq!(r["to"], "2026-10-18");
        assert_eq!(r["screenMs"], json!(3_600_000 + 1_800_000 + 7_200_000 + 600_000));
        assert_eq!(r["apps"][0], json!({ "name": "Code", "ms": 7_800_000 }));
        assert_eq!(r["focusMs"], json!(1_500_000));
        assert_eq!(r["listenMs"], json!(600_000));
        assert_eq!(r["todos"], json!(2));
        assert_eq!(r["activeDays"], json!(3));
    }

    #[test]
    fn xp_dan_naik_level() {
        let mut s = fresh();
        s.add("focus", 5.0); // 100 XP = level 2
        assert_eq!(s.data["pet"]["level"], json!(2));
        assert_eq!(s.data["pet"]["xp"], json!(0));
        assert_eq!(s.take_levels(), vec![2]);
        assert_eq!(s.today()["focus"], json!(5));
    }

    #[test]
    fn lapar_turun_dan_makan() {
        let now = 10_000_000;
        let mut s = Store::new(Some(json!({ "pet": { "hunger": 50, "updatedAt": now - 3_600_000 } })), now);
        assert_eq!(s.pet(now)["hunger"], json!(37.5));
        // Lompatan > 2 jam (laptop mati) tidak dihitung.
        s.data["pet"]["updatedAt"] = json!(now - 5 * 3_600_000);
        assert_eq!(s.pet(now)["hunger"], json!(37.5));
        assert_eq!(s.feed(80.0, now)["hunger"], json!(100));
        assert_eq!(s.today()["feeds"], json!(1));
    }

    #[test]
    fn hanya_30_hari_disimpan_dan_bidang_lain_utuh() {
        let mut s = Store::new(Some(json!({ "updateSeen": "1.0.0" })), 0);
        for i in 0..40 {
            s.day(&day_key(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap() + Days::days(i)));
        }
        let saved = s.trimmed();
        assert_eq!(saved["days"].as_object().unwrap().len(), 30);
        assert!(saved["days"].get("2026-01-01").is_none());
        assert_eq!(saved["updateSeen"], "1.0.0");
    }

    #[test]
    fn durasi_dan_selisih() {
        assert_eq!(duration(20_000.0), "< 1 m");
        assert_eq!(duration(45.0 * 60_000.0), "45 m");
        assert_eq!(duration(135.0 * 60_000.0), "2 j 15 m");
        assert_eq!(change_text(88.0, 100.0 * 60_000.0), Some("100% lebih sedikit dari minggu sebelumnya".into()));
        assert_eq!(change_text(3_600_000.0, 3_600_000.0), Some("sama seperti minggu sebelumnya".into()));
        assert_eq!(change_text(3_600_000.0, 0.0), None);
        assert_eq!(monday_of(NaiveDate::from_ymd_opt(2026, 10, 18).unwrap()), NaiveDate::from_ymd_opt(2026, 10, 12).unwrap());
    }
}
