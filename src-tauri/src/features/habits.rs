// Kebiasaan harian (streak). main.js: Kebiasaan (streak); lib/habits.js.
// Daftar kebiasaan ada di config.habits: { id, name, emoji, days: [0–6] (0 = Minggu), remind: 'HH:MM' | '' }.
// Riwayat centang ada di stats.json (habits: { idKebiasaan: ['2026-10-13', …] }).
// Hari yang tidak dijadwalkan tidak memutus streak.

use super::{stats, Feature};
use crate::core::{self, arg_bool, arg_str};
use chrono::{Datelike, Duration as Days, Local, NaiveDate, NaiveDateTime};
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashSet};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use tauri::AppHandle;

const MAX_LOG: usize = 400; // hari tercatat per kebiasaan
const ALL_DAYS: [u32; 7] = [0, 1, 2, 3, 4, 5, 6];

#[derive(Clone, Debug, PartialEq)]
pub struct Habit {
    pub id: String,
    pub name: String,
    pub emoji: String,
    pub days: Vec<u32>,
    pub remind: String,
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

pub fn normalize(raw: &Value) -> Habit {
    let days: Vec<u32> = match raw["days"].as_array() {
        Some(list) => {
            let set: BTreeSet<u32> = list
                .iter()
                .filter_map(|d| d.as_f64().or_else(|| d.as_str().and_then(|s| s.trim().parse().ok())))
                .filter(|d| (0.0..=6.0).contains(d) && d.fract() == 0.0)
                .map(|d| d as u32)
                .collect();
            set.into_iter().collect()
        }
        None => ALL_DAYS.to_vec(),
    };
    let remind = raw["remind"].as_str().unwrap_or("");
    let valid_remind = remind.len() == 5 && remind.as_bytes()[2] == b':' && remind.chars().enumerate().all(|(i, c)| i == 2 || c.is_ascii_digit());
    let emoji: String = text(&raw["emoji"]).trim().chars().take(4).collect();
    Habit {
        id: text(&raw["id"]),
        name: text(&raw["name"]).trim().chars().take(40).collect(),
        emoji: if emoji.is_empty() { "✅".into() } else { emoji },
        days: if days.is_empty() { ALL_DAYS.to_vec() } else { days },
        remind: if valid_remind { remind.to_string() } else { String::new() },
    }
}

fn weekday(date: NaiveDate) -> u32 {
    date.weekday().num_days_from_sunday()
}

pub fn scheduled_on(habit: &Habit, date: NaiveDate) -> bool {
    habit.days.contains(&weekday(date))
}

// Streak berjalan: hari terjadwal berturut-turut yang dicentang, mundur dari hari ini.
// Hari ini belum dicentang = belum putus (masih bisa dikerjakan).
pub fn streak(habit: &Habit, done: &HashSet<String>, today: NaiveDate) -> u32 {
    let mut count = 0;
    let mut day = today;
    for i in 0..MAX_LOG {
        if scheduled_on(habit, day) {
            if done.contains(&stats::day_key(day)) {
                count += 1;
            } else if i > 0 {
                break;
            }
        }
        day -= Days::days(1);
    }
    count
}

fn done_set(log: &Value, id: &str) -> HashSet<String> {
    log[id].as_array().map(|a| a.iter().filter_map(|d| d.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

// Untuk panel & kapsul: kebiasaan beserta status hari ini.
pub fn today(habits: &[Habit], log: &Value, now: NaiveDate) -> Vec<Value> {
    let key = stats::day_key(now);
    habits
        .iter()
        .map(|h| {
            let done = done_set(log, &h.id);
            json!({
                "id": h.id, "name": h.name, "emoji": h.emoji, "days": h.days, "remind": h.remind,
                "scheduled": scheduled_on(h, now), "done": done.contains(&key), "streak": streak(h, &done, now),
            })
        })
        .collect()
}

// Centang / batal centang hari ini. Mengembalikan log baru.
pub fn set_done(log: &Value, id: &str, done: bool, now: NaiveDate) -> Value {
    let key = stats::day_key(now);
    let mut list: BTreeSet<String> = done_set(log, id).into_iter().collect();
    if done {
        list.insert(key);
    } else {
        list.remove(&key);
    }
    let list: Vec<String> = list.into_iter().collect();
    let keep = list[list.len().saturating_sub(MAX_LOG)..].to_vec();
    let mut next = log.as_object().cloned().unwrap_or_default();
    next.insert(id.into(), json!(keep));
    Value::Object(next)
}

fn clean(s: &str) -> String {
    let lower: String = s.to_lowercase().chars().map(|c| if c.is_alphanumeric() || c == ' ' { c } else { ' ' }).collect();
    lower.split_whitespace().collect::<Vec<_>>().join(" ")
}

// Cocokkan ucapan ("sudah olahraga") ke nama kebiasaan.
pub fn find_by_text<'a>(habits: &'a [Habit], said: &str) -> Option<&'a Habit> {
    let said = clean(said);
    if said.is_empty() {
        return None;
    }
    let words: Vec<&str> = said.split(' ').collect();
    habits
        .iter()
        .find(|h| clean(&h.name) == said)
        .or_else(|| {
            habits.iter().find(|h| {
                let name = clean(&h.name);
                said.contains(&name) || name.contains(&said)
            })
        })
        .or_else(|| habits.iter().find(|h| clean(&h.name).split(' ').any(|w| w.chars().count() > 3 && words.contains(&w))))
}

// ---------- Fitur ----------

// config.habits yang valid (sama dengan normalisasi di lib/config.js).
pub fn configured(app: &AppHandle) -> Vec<Habit> {
    core::config(app)["habits"].as_array().map(|list| list.iter().map(normalize).filter(|h| !h.id.is_empty() && !h.name.is_empty()).collect()).unwrap_or_default()
}

// Kebiasaan + status hari ini (isi kapsul:habits / habitsToday).
pub fn list(app: &AppHandle) -> Vec<Value> {
    let habits = configured(app);
    let log = stats::with(app, |s| s.data["habits"].clone());
    today(&habits, &log, Local::now().date_naive())
}

fn send(app: &AppHandle) {
    core::emit(app, "kapsul:habits", json!(list(app)));
}

pub fn done(app: &AppHandle, id: &str, done: bool) {
    mark(app, id, done);
}

// XP hanya sekali per kebiasaan per hari (centang-batal-centang tidak menambah XP lagi).
// Hasilnya kebiasaan itu beserta status & streak terbaru (None = tidak ada).
pub fn mark(app: &AppHandle, id: &str, done: bool) -> Option<Value> {
    if !configured(app).iter().any(|h| h.id == id) {
        return None;
    }
    let first = stats::with(app, |s| {
        s.data["habits"] = set_done(&s.data["habits"], id, done, Local::now().date_naive());
        let day = s.today();
        let mut ids = day.get("habitIds").and_then(Value::as_array).cloned().unwrap_or_default();
        let first = done && !ids.iter().any(|v| v == id);
        if first {
            ids.push(json!(id));
        }
        day.insert("habitIds".into(), Value::Array(ids));
        first
    });
    if first {
        stats::add(app, "habits");
    }
    if done {
        core::emit(app, "kapsul:pet-event", json!({ "type": "habit" }));
    }
    send(app);
    core::settings_changed(app);
    list(app).into_iter().find(|h| h["id"] == id)
}

// Cocokkan ucapan ke kebiasaan (untuk perintah suara "sudah olahraga").
#[allow(dead_code)] // dipakai fitur suara
pub fn find(app: &AppHandle, said: &str) -> Option<String> {
    find_by_text(&configured(app), said).map(|h| h.id.clone())
}

static REMINDED: Mutex<Option<HashSet<String>>> = Mutex::new(None); // "id:tanggal"

fn check(app: &AppHandle) {
    let now: NaiveDateTime = Local::now().naive_local();
    let time = now.format("%H:%M").to_string();
    let date = stats::day_key(now.date());
    let name = stats::buddy(app, "Zeno");
    let items = list(app);
    for h in &items {
        let remind = h["remind"].as_str().unwrap_or("");
        let key = format!("{}:{date}", h["id"].as_str().unwrap_or(""));
        if remind.is_empty() || h["scheduled"] != json!(true) || h["done"] == json!(true) || time.as_str() < remind {
            continue;
        }
        if !REMINDED.lock().unwrap().get_or_insert_with(HashSet::new).insert(key) {
            continue;
        }
        let streak = h["streak"].as_u64().unwrap_or(0);
        let habit_name = h["name"].as_str().unwrap_or("").to_lowercase();
        core::show_peek(
            app,
            json!({
                "kind": "habit",
                "mood": "happy",
                "sound": "today",
                "app": format!("{name} · Kebiasaan"),
                "title": format!("{} Sudah {habit_name} hari ini?", h["emoji"].as_str().unwrap_or("")),
                "body": if streak > 0 { format!("Streak {streak} hari, jangan sampai putus!") } else { "Yuk mulai streak-nya hari ini.".to_string() },
                "sticky": true,
                "ref": h["id"],
                "actions": [{ "id": "later", "label": "Nanti" }, { "id": "done", "label": "Sudah", "primary": true }],
            }),
        );
    }
    // Ganti hari = status centang ikut berganti.
    core::emit(app, "kapsul:habits", json!(items));
}

pub struct Habits;

impl Feature for Habits {
    fn name(&self) -> &'static str {
        "habits"
    }

    fn start(&self, app: &AppHandle) {
        let app = app.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(60));
            check(&app);
        });
    }

    fn ready(&self, app: &AppHandle) {
        send(app);
    }

    fn config_changed(&self, app: &AppHandle) {
        send(app);
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        if channel != "kapsul:habit" {
            return false;
        }
        done(app, &arg_str(args, 0), arg_bool(args, 1));
        true
    }

    fn invoke(&self, app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        if channel != "settings:habit-done" {
            return None;
        }
        done(app, &arg_str(args, 0), arg_bool(args, 1));
        Some(super::settings::state(app))
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "habit" {
            return None;
        }
        if action == "done" {
            done(app, peek["ref"].as_str().unwrap_or(""), true);
        }
        Some(false)
    }

    fn settings_state(&self, app: &AppHandle, state: &mut Map<String, Value>) {
        state.insert("habitsToday".into(), json!(list(app)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn habit(days: &[u32]) -> Habit {
        normalize(&json!({ "id": "h1", "name": "Olahraga", "days": days }))
    }

    fn set(keys: &[&str]) -> HashSet<String> {
        keys.iter().map(|k| k.to_string()).collect()
    }

    #[test]
    fn normalisasi() {
        let h = normalize(&json!({ "id": 7, "name": "  Baca buku  ", "days": [5, 1, "3", 9, 1], "remind": "7:00" }));
        assert_eq!(h.id, "7");
        assert_eq!(h.name, "Baca buku");
        assert_eq!(h.emoji, "✅");
        assert_eq!(h.days, vec![1, 3, 5]);
        assert_eq!(h.remind, "");
        assert_eq!(normalize(&json!({ "days": [] })).days, ALL_DAYS.to_vec());
        assert_eq!(normalize(&json!({ "remind": "07:30" })).remind, "07:30");
    }

    #[test]
    fn streak_hari_ini_belum_dicentang_belum_putus() {
        let h = habit(&ALL_DAYS);
        // 2026-10-14 = Rabu
        let done = set(&["2026-10-12", "2026-10-13"]);
        assert_eq!(streak(&h, &done, date(2026, 10, 14)), 2);
        let done = set(&["2026-10-12", "2026-10-14"]);
        assert_eq!(streak(&h, &done, date(2026, 10, 14)), 1);
    }

    #[test]
    fn hari_tidak_terjadwal_tidak_memutus_streak() {
        let h = habit(&[1, 2, 3, 4, 5]);
        // Jumat 9 Okt, Senin 12 Okt dicentang; Sabtu-Minggu dilewati.
        let done = set(&["2026-10-09", "2026-10-12"]);
        assert_eq!(streak(&h, &done, date(2026, 10, 12)), 2);
    }

    #[test]
    fn centang_dan_batal() {
        let log = set_done(&json!({}), "h1", true, date(2026, 10, 14));
        assert_eq!(log["h1"], json!(["2026-10-14"]));
        let list = today(&[habit(&ALL_DAYS)], &log, date(2026, 10, 14));
        assert_eq!(list[0]["done"], json!(true));
        assert_eq!(list[0]["streak"], json!(1));
        let log = set_done(&log, "h1", false, date(2026, 10, 14));
        assert_eq!(log["h1"], json!([]));
    }

    #[test]
    fn cocokkan_ucapan() {
        let habits = vec![
            normalize(&json!({ "id": "a", "name": "Olahraga pagi" })),
            normalize(&json!({ "id": "b", "name": "Baca buku" })),
        ];
        assert_eq!(find_by_text(&habits, "Baca buku!").map(|h| h.id.as_str()), Some("b"));
        assert_eq!(find_by_text(&habits, "sudah olahraga pagi").map(|h| h.id.as_str()), Some("a"));
        assert_eq!(find_by_text(&habits, "tadi olahraga").map(|h| h.id.as_str()), Some("a"));
        assert_eq!(find_by_text(&habits, "  "), None);
    }
}
