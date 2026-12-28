// Pengingat terjadwal. main.js: Pengingat; lib/schedule.js (bagian pengingat).
// config.reminders: { id, title, date: 'YYYY-MM-DD', time: 'HH:mm', repeat: 'none'|'daily'|'weekdays', note,
//   next: epoch ms kejadian berikutnya, firedFor: epoch ms kejadian yang sudah ditampilkan, done }

use super::{stats, Feature};
use crate::core;
use chrono::{DateTime, Datelike, Duration as Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use tauri::AppHandle;

// ---------- Jadwal (murni, lib/schedule.js) ----------

fn at(date: &str, time: &str) -> Option<NaiveDateTime> {
    let mut d = date.trim().split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.trim().split(':').map(|p| p.parse::<u32>().ok());
    let (hh, mm) = (t.next()??, t.next()??);
    let date = NaiveDate::from_ymd_opt(y as i32, m as u32, day as u32)?;
    Some(date.and_time(NaiveTime::from_hms_opt(hh, mm, 0)?))
}

fn local_ms(dt: NaiveDateTime) -> Option<i64> {
    Local.from_local_datetime(&dt).earliest().map(|d| d.timestamp_millis())
}

fn local(ms: i64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}

fn repeat(r: &Value) -> &str {
    r["repeat"].as_str().filter(|s| !s.is_empty()).unwrap_or("none")
}

fn is_weekday(date: NaiveDate) -> bool {
    date.weekday().num_days_from_monday() < 5
}

// Kejadian pertama pada/sesudah `from` (untuk 'none' selalu tanggal & jam yang diisi).
pub fn next_occurrence(r: &Value, from: i64) -> Option<i64> {
    let start = at(r["date"].as_str()?, r["time"].as_str()?)?;
    let start_ms = local_ms(start)?;
    let kind = repeat(r);
    if kind == "none" {
        return Some(start_ms);
    }
    let mut date = local(from.max(start_ms))?.date_naive();
    let ms = |d: NaiveDate| local_ms(d.and_time(start.time()));
    let candidate = ms(date)?;
    if candidate < from || candidate < start_ms {
        date += Days::days(1);
    }
    while kind == "weekdays" && !is_weekday(date) {
        date += Days::days(1);
    }
    ms(date)
}

fn merge(base: Value, over: &Value) -> Value {
    let mut out = base;
    if let (Some(out), Some(over)) = (out.as_object_mut(), over.as_object()) {
        for (k, v) in over {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

pub fn prepare(r: &Value, now: i64) -> Value {
    let mut out = merge(json!({ "repeat": "none", "done": false, "firedFor": null }), r);
    out["next"] = json!(next_occurrence(r, now));
    out
}

// Setelah "Oke": selesai (sekali) atau maju ke kejadian berikutnya (berulang).
pub fn acknowledge(r: &Value, now: i64) -> Value {
    let mut out = r.clone();
    if repeat(r) == "none" {
        out["done"] = json!(true);
    } else {
        out["next"] = json!(next_occurrence(r, now + 60_000));
        out["firedFor"] = Value::Null;
    }
    out
}

pub fn snooze(r: &Value, minutes: i64, now: i64) -> Value {
    let mut out = r.clone();
    out["next"] = json!(now + minutes * 60_000);
    out["firedFor"] = Value::Null;
    out
}

pub fn due(r: &Value, now: i64) -> bool {
    let Some(next) = r["next"].as_f64() else { return false };
    r["done"] != json!(true) && next <= now as f64 && r["firedFor"] != r["next"]
}

pub fn upcoming(list: &[Value], now: i64) -> Option<Value> {
    list.iter()
        .filter(|r| r["done"] != json!(true) && r["next"].as_f64().is_some_and(|n| n >= (now - 60_000) as f64))
        .min_by(|a, b| a["next"].as_f64().unwrap_or(0.0).total_cmp(&b["next"].as_f64().unwrap_or(0.0)))
        .cloned()
}

// Pengingat dari Pengaturan: jadwal dihitung ulang hanya untuk yang baru atau yang waktunya diubah,
// supaya status tunda/sudah tampil tidak hilang (padanan bagian reminders di settings:save).
pub fn reconcile(old: &[Value], next: &[Value], now: i64) -> Vec<Value> {
    next.iter()
        .map(|r| {
            let same = old.iter().find(|o| o["id"] == r["id"]).filter(|o| {
                o["date"] == r["date"] && o["time"] == r["time"] && o["repeat"] == r["repeat"] && !o["next"].is_null()
            });
            match same {
                Some(o) => {
                    let mut o = o.clone();
                    o["title"] = r["title"].clone();
                    o["note"] = r["note"].clone();
                    o
                }
                None if r["next"].is_null() || !old.is_empty() => prepare(r, now),
                // Belum ada pembanding (baru dibaca dari config.json): biarkan apa adanya.
                None => r.clone(),
            }
        })
        .collect()
}

// "Hari ini 09.30", "Besok 09.30", "Sen, 5 Jan 09.30"
pub fn format_time(ms: i64) -> String {
    format_time_at(ms, core::now_ms())
}

const WEEKDAYS: [&str; 7] = ["Min", "Sen", "Sel", "Rab", "Kam", "Jum", "Sab"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"];

pub fn format_time_at(ms: i64, now: i64) -> String {
    let (Some(date), Some(today), Some(tomorrow)) = (local(ms), local(now), local(now + 86_400_000)) else { return String::new() };
    let time = format!("{:02}.{:02}", date.hour(), date.minute());
    if date.date_naive() == today.date_naive() {
        return format!("Hari ini {time}");
    }
    if date.date_naive() == tomorrow.date_naive() {
        return format!("Besok {time}");
    }
    let weekday = WEEKDAYS[date.weekday().num_days_from_sunday() as usize];
    format!("{weekday}, {} {} {time}", date.day(), MONTHS[date.month0() as usize])
}

// ---------- Fitur ----------

// Pengingat terakhir yang diketahui (pembanding untuk reconcile). None = belum dibaca.
static KNOWN: Mutex<Option<Vec<Value>>> = Mutex::new(None);

fn reminders(app: &AppHandle) -> Vec<Value> {
    core::config(app)["reminders"].as_array().cloned().unwrap_or_default()
}

fn send(app: &AppHandle) {
    let list = reminders(app);
    let next = upcoming(&list, core::now_ms());
    // list: semua pengingat aktif untuk ditandai di kalender (repeat: none | daily | weekdays).
    let active: Vec<Value> = list
        .iter()
        .filter(|r| r["done"] != json!(true) && r["next"].as_f64().is_some_and(|n| n != 0.0))
        .map(|r| json!({ "title": r["title"], "next": r["next"], "repeat": r["repeat"] }))
        .collect();
    let payload = match next {
        Some(n) => json!({ "title": n["title"], "when": format_time(n["next"].as_f64().unwrap_or(0.0) as i64), "list": active }),
        None => json!({ "list": active }),
    };
    core::emit(app, "kapsul:reminders", payload);
}

// Simpan tanpa memuat ulang semua bagian (seperti saveConfig di main.js), lalu kabari island & Pengaturan.
fn save(app: &AppHandle, known: &mut Option<Vec<Value>>, list: Vec<Value>) {
    *known = Some(list.clone());
    core::write_config(app, json!({ "reminders": list }));
    send(app);
    core::settings_changed(app);
}

fn update(app: &AppHandle, id: &Value, change: impl Fn(&Value) -> Value) {
    let mut known = KNOWN.lock().unwrap();
    let list: Vec<Value> = reminders(app).iter().map(|r| if &r["id"] == id { change(r) } else { r.clone() }).collect();
    save(app, &mut known, list);
}

// Tambah pengingat { title, date: "YYYY-MM-DD", time: "HH:MM", repeat, note }; hasilnya pengingat tersimpan
// (dengan id & jadwal `next`).
#[allow(dead_code)] // dipakai fitur suara & chat
pub fn add(app: &AppHandle, reminder: Value) -> Value {
    let base = merge(json!({ "id": core::new_id(), "title": "", "repeat": "none", "note": "" }), &reminder);
    let prepared = prepare(&base, core::now_ms());
    let mut known = KNOWN.lock().unwrap();
    let mut list = reminders(app);
    list.push(prepared.clone());
    save(app, &mut known, list);
    prepared
}

// Dipanggil saat config berubah (Pengaturan › Pengingat, config.json diedit): siapkan jadwal pengingat baru/diubah.
pub fn sync(app: &AppHandle) {
    let mut known = KNOWN.lock().unwrap();
    let current = reminders(app);
    let next = reconcile(known.as_deref().unwrap_or(&[]), &current, core::now_ms());
    if next != current {
        core::write_config(app, json!({ "reminders": next }));
    }
    *known = Some(next);
}

fn check(app: &AppHandle) {
    let now = core::now_ms();
    let name = stats::buddy(app, "Zenopod");
    for r in reminders(app).iter().filter(|r| due(r, now)) {
        update(app, &r["id"], |r| {
            let mut r = r.clone();
            r["firedFor"] = r["next"].clone();
            r
        });
        let next = r["next"].as_f64().unwrap_or(0.0) as i64;
        core::show_peek(
            app,
            json!({
                "kind": "reminder",
                "mood": "alarm",
                "app": format!("{name} mengingatkan · {}", format_time(next)),
                "title": r["title"],
                "body": r["note"].as_str().unwrap_or(""),
                "sticky": true,
                "sound": "alarm",
                "ref": r["id"],
                "actions": [{ "id": "snooze", "label": "Tunda 10 menit" }, { "id": "ok", "label": "Oke", "primary": true }],
            }),
        );
    }
    send(app);
}

pub struct Reminders;

impl Feature for Reminders {
    fn name(&self) -> &'static str {
        "reminders"
    }

    fn start(&self, app: &AppHandle) {
        sync(app);
        let app = app.clone();
        thread::spawn(move || {
            // Saat dibuka (sesudah kenalan): cek pengingat yang terlewat.
            thread::sleep(Duration::from_millis(2500));
            if core::config(&app)["user"]["name"].as_str().is_some_and(|n| !n.is_empty()) {
                check(&app);
            }
            loop {
                thread::sleep(Duration::from_secs(15));
                check(&app);
            }
        });
    }

    fn ready(&self, app: &AppHandle) {
        send(app);
    }

    fn config_changed(&self, app: &AppHandle) {
        sync(app);
        send(app);
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "reminder" {
            return None;
        }
        let now = core::now_ms();
        if action == "snooze" {
            update(app, &peek["ref"], |r| snooze(r, 10, now));
        } else {
            stats::add(app, "reminders");
            update(app, &peek["ref"], |r| acknowledge(r, now));
        }
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(y: i32, m: u32, d: u32, hh: u32, mm: u32) -> i64 {
        local_ms(NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(hh, mm, 0).unwrap()).unwrap()
    }

    fn reminder(repeat: &str) -> Value {
        json!({ "id": "r1", "title": "Minum obat", "date": "2026-10-12", "time": "09:00", "repeat": repeat })
    }

    #[test]
    fn sekali_selalu_tanggal_yang_diisi() {
        assert_eq!(next_occurrence(&reminder("none"), ms(2026, 10, 20, 8, 0)), Some(ms(2026, 10, 12, 9, 0)));
        assert_eq!(next_occurrence(&json!({ "date": "2026-10-12", "time": "09:00" }), 0), Some(ms(2026, 10, 12, 9, 0)));
        assert_eq!(next_occurrence(&json!({ "date": "x", "time": "09:00" }), 0), None);
    }

    #[test]
    fn harian_dan_hari_kerja() {
        let daily = reminder("daily");
        // Sebelum tanggal mulai: kejadian pertama = tanggal mulai.
        assert_eq!(next_occurrence(&daily, ms(2026, 10, 1, 12, 0)), Some(ms(2026, 10, 12, 9, 0)));
        assert_eq!(next_occurrence(&daily, ms(2026, 10, 15, 8, 0)), Some(ms(2026, 10, 15, 9, 0)));
        assert_eq!(next_occurrence(&daily, ms(2026, 10, 15, 9, 30)), Some(ms(2026, 10, 16, 9, 0)));
        // Jumat 16 Okt sesudah jam 9 → Senin 19 Okt.
        assert_eq!(next_occurrence(&reminder("weekdays"), ms(2026, 10, 16, 10, 0)), Some(ms(2026, 10, 19, 9, 0)));
    }

    #[test]
    fn tampil_tunda_dan_oke() {
        let now = ms(2026, 10, 12, 9, 0);
        let r = prepare(&reminder("daily"), now - 3_600_000);
        assert_eq!(r["next"], json!(now));
        assert_eq!(r["done"], json!(false));
        assert!(due(&r, now));
        let mut fired = r.clone();
        fired["firedFor"] = fired["next"].clone();
        assert!(!due(&fired, now));
        let snoozed = snooze(&fired, 10, now);
        assert_eq!(snoozed["next"], json!(now + 600_000));
        assert!(due(&snoozed, now + 600_000));
        let next = acknowledge(&fired, now);
        assert_eq!(next["next"], json!(ms(2026, 10, 13, 9, 0)));
        let once = acknowledge(&prepare(&reminder("none"), now), now);
        assert_eq!(once["done"], json!(true));
        assert!(!due(&once, now));
    }

    #[test]
    fn berikutnya_dan_reconcile() {
        let now = ms(2026, 10, 12, 8, 0);
        let a = prepare(&json!({ "id": "a", "title": "A", "date": "2026-10-12", "time": "10:00" }), now);
        let b = prepare(&json!({ "id": "b", "title": "B", "date": "2026-10-12", "time": "09:00" }), now);
        assert_eq!(upcoming(&[a.clone(), b.clone()], now).unwrap()["id"], "b");

        let mut snoozed = snooze(&a, 10, now);
        snoozed["title"] = json!("A");
        // Judul diubah: status tunda tetap; jam diubah: dijadwalkan ulang.
        let edited = json!({ "id": "a", "title": "A2", "date": "2026-10-12", "time": "10:00", "repeat": "none", "next": 1 });
        let out = reconcile(&[snoozed.clone()], &[edited], now);
        assert_eq!(out[0]["title"], "A2");
        assert_eq!(out[0]["next"], snoozed["next"]);
        let moved = json!({ "id": "a", "title": "A", "date": "2026-10-12", "time": "11:00", "repeat": "none" });
        assert_eq!(reconcile(&[snoozed], &[moved], now)[0]["next"], json!(ms(2026, 10, 12, 11, 0)));
    }

    #[test]
    fn format_waktu() {
        let now = ms(2026, 1, 5, 8, 0);
        assert_eq!(format_time_at(ms(2026, 1, 5, 9, 5), now), "Hari ini 09.05");
        assert_eq!(format_time_at(ms(2026, 1, 6, 14, 30), now), "Besok 14.30");
        assert_eq!(format_time_at(ms(2026, 1, 12, 9, 5), now), "Sen, 12 Jan 09.05");
    }
}
