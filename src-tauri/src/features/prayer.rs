// Jadwal sholat offline + pengingat adzan. main.js: Jadwal sholat; lib/prayer.js.
// Rumus astronomi dari praytimes.org; sudut Subuh/Isya mengikuti metode resmi tiap negara (bawaan Kemenag RI:
// Subuh 20°, Isya 18°). Ashar mazhab Syafi'i (bayangan = 1× tinggi benda), Maghrib = matahari terbenam.
// ihtiyat: menit pengaman seperti jadwal resmi Kemenag (2 menit). Lokasi = kota di Pengaturan › Cuaca.

use super::Feature;
use crate::core;
use chrono::{DateTime, Datelike, Local, TimeZone};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;
use tauri::AppHandle;

pub struct Prayer;

impl Feature for Prayer {
    fn name(&self) -> &'static str {
        "prayer"
    }

    fn start(&self, app: &AppHandle) {
        let app = app.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(30));
            check(&app);
        });
    }

    fn ready(&self, app: &AppHandle) {
        send_state(app, true);
    }

    fn config_changed(&self, app: &AppHandle) {
        send_state(app, true);
    }

    fn settings_state(&self, app: &AppHandle, state: &mut Map<String, Value>) {
        let methods: Map<String, Value> = METHODS.iter().map(|m| (m.id.to_string(), json!(m.name))).collect();
        state.insert("prayerMethods".into(), Value::Object(methods));
        let config = core::config(app);
        state.insert("prayerAuto".into(), json!(method_for("auto", &config["weather"]["city"]).id));
    }
}

// ---------- Hitungan (lib/prayer.js) ----------

pub struct Method {
    pub id: &'static str,
    pub name: &'static str,
    fajr: f64,
    isha: f64,
    // Isya sekian menit setelah Maghrib (Umm al-Qura).
    isha_minutes: Option<f64>,
    ihtiyat: f64,
    // Temkin Diyanet (menit) per waktu.
    offsets: &'static [(&'static str, f64)],
    countries: &'static [&'static str],
}

// Urutan penting: metode pertama yang memuat negara kota yang dipakai.
pub static METHODS: &[Method] = &[
    Method { id: "kemenag", name: "Kemenag RI", fajr: 20.0, isha: 18.0, isha_minutes: None, ihtiyat: 2.0, offsets: &[], countries: &["ID"] },
    Method { id: "jakim", name: "JAKIM Malaysia", fajr: 20.0, isha: 18.0, isha_minutes: None, ihtiyat: 0.0, offsets: &[], countries: &["MY", "BN", "SG"] },
    Method {
        id: "ummalqura",
        name: "Umm al-Qura",
        fajr: 18.5,
        isha: 0.0,
        isha_minutes: Some(90.0),
        ihtiyat: 0.0,
        offsets: &[],
        countries: &["SA", "AE", "QA", "KW", "BH", "OM", "YE"],
    },
    Method {
        id: "diyanet",
        name: "Diyanet Türkiye",
        fajr: 18.0,
        isha: 17.0,
        isha_minutes: None,
        ihtiyat: 0.0,
        offsets: &[("sunrise", -7.0), ("dhuhr", 5.0), ("asr", 4.0), ("maghrib", 7.0)],
        countries: &["TR"],
    },
    Method { id: "mwl", name: "Muslim World League", fajr: 18.0, isha: 17.0, isha_minutes: None, ihtiyat: 0.0, offsets: &[], countries: &["GB"] },
    Method { id: "isna", name: "ISNA (Amerika Utara)", fajr: 15.0, isha: 15.0, isha_minutes: None, ihtiyat: 0.0, offsets: &[], countries: &["US", "CA"] },
];

// Nama negara (dari wilayah kota lama tanpa kode negara) → kode.
const COUNTRY_NAMES: &[(&str, &str)] = &[
    ("indonesia", "ID"),
    ("malaysia", "MY"),
    ("brunei", "BN"),
    ("singapura", "SG"),
    ("singapore", "SG"),
    ("arab saudi", "SA"),
    ("saudi arabia", "SA"),
    ("turki", "TR"),
    ("türkiye", "TR"),
    ("turkey", "TR"),
    ("britania raya", "GB"),
    ("inggris raya", "GB"),
    ("united kingdom", "GB"),
    ("amerika serikat", "US"),
    ("united states", "US"),
    ("kanada", "CA"),
    ("canada", "CA"),
];

// Urutan waktu dalam satu hari. Terbit hanya penanda batas Subuh, bukan sholat.
pub const KEYS: [&str; 6] = ["fajr", "sunrise", "dhuhr", "asr", "maghrib", "isha"];
pub const PRAYERS: [&str; 5] = ["fajr", "dhuhr", "asr", "maghrib", "isha"];

pub fn prayer_name(key: &str) -> &'static str {
    match key {
        "fajr" => "Subuh",
        "sunrise" => "Terbit",
        "dhuhr" => "Dzuhur",
        "asr" => "Ashar",
        "maghrib" => "Maghrib",
        _ => "Isya",
    }
}

fn method_by_id(id: &str) -> Option<&'static Method> {
    METHODS.iter().find(|m| m.id == id)
}

// Metode untuk pilihan pengguna ('auto' = dari negara kota). Negara lain = MWL; kota tanpa negara = Kemenag.
pub fn method_for(choice: &str, city: &Value) -> &'static Method {
    if let Some(method) = method_by_id(choice) {
        return method;
    }
    let text = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    let mut code = text(&city["country"]).to_uppercase();
    if code.is_empty() {
        let region = text(&city["region"]).to_lowercase();
        if !region.is_empty() {
            code = COUNTRY_NAMES.iter().find(|(name, _)| region.ends_with(name)).map(|(_, c)| c.to_string()).unwrap_or_default();
        }
    }
    if code.is_empty() {
        return &METHODS[0];
    }
    METHODS.iter().find(|m| m.countries.contains(&code.as_str())).or_else(|| method_by_id("mwl")).unwrap_or(&METHODS[0])
}

const RAD: f64 = std::f64::consts::PI / 180.0;
fn sin(d: f64) -> f64 {
    (d * RAD).sin()
}
fn cos(d: f64) -> f64 {
    (d * RAD).cos()
}
fn tan(d: f64) -> f64 {
    (d * RAD).tan()
}
fn arcsin(x: f64) -> f64 {
    x.asin() / RAD
}
fn arccos(x: f64) -> f64 {
    x.clamp(-1.0, 1.0).acos() / RAD
}
fn arctan2(y: f64, x: f64) -> f64 {
    y.atan2(x) / RAD
}
fn arccot(x: f64) -> f64 {
    (1.0 / x).atan() / RAD
}
fn fix(a: f64, b: f64) -> f64 {
    let r = a - b * (a / b).floor();
    if r < 0.0 {
        r + b
    } else {
        r
    }
}

fn julian(mut year: i32, mut month: u32, day: u32) -> f64 {
    if month <= 2 {
        year -= 1;
        month += 12;
    }
    let a = (year as f64 / 100.0).floor();
    let b = 2.0 - a + (a / 4.0).floor();
    (365.25 * (year as f64 + 4716.0)).floor() + (30.6001 * (month as f64 + 1.0)).floor() + day as f64 + b - 1524.5
}

// (deklinasi, persamaan waktu)
fn sun_position(jd: f64) -> (f64, f64) {
    let d = jd - 2451545.0;
    let g = fix(357.529 + 0.98560028 * d, 360.0);
    let q = fix(280.459 + 0.98564736 * d, 360.0);
    let l = fix(q + 1.915 * sin(g) + 0.02 * sin(2.0 * g), 360.0);
    let e = 23.439 - 0.00000036 * d;
    let ra = fix(arctan2(cos(e) * sin(l), cos(l)) / 15.0, 24.0);
    (arcsin(sin(e) * sin(l)), q / 15.0 - ra)
}

// Waktu dalam jam UTC (urutan KEYS) untuk tanggal itu di lokasi itu.
fn compute_utc(year: i32, month: u32, day: u32, lat: f64, lon: f64, method: &Method) -> [f64; 6] {
    let jd = julian(year, month, day) - lon / (15.0 * 24.0);
    let mid_day = |t: f64| fix(12.0 - sun_position(jd + t).1, 24.0);
    let angle_time = |angle: f64, t: f64, before: bool| {
        let decl = sun_position(jd + t).0;
        let noon = mid_day(t);
        let h = arccos((-sin(angle) - sin(decl) * sin(lat)) / (cos(decl) * cos(lat))) / 15.0;
        noon + if before { -h } else { h }
    };
    let asr_time = |factor: f64, t: f64| {
        let decl = sun_position(jd + t).0;
        angle_time(-arccot(factor + tan((lat - decl).abs())), t, false)
    };
    // Perkiraan awal (jam lokal matahari) lalu dua iterasi (lintang tinggi butuh yang kedua).
    let mut solar = [5.0, 6.0, 12.0, 13.0, 18.0, 18.0];
    for _ in 0..2 {
        let p = solar.map(|v| v / 24.0);
        let maghrib = angle_time(0.833, p[4], false);
        let isha = match method.isha_minutes {
            Some(minutes) => maghrib + minutes / 60.0,
            None => angle_time(method.isha, p[5], false),
        };
        solar = [angle_time(method.fajr, p[0], true), angle_time(0.833, p[1], true), mid_day(p[2]), asr_time(1.0, p[3]), maghrib, isha];
    }
    solar.map(|v| v - lon / 15.0)
}

// Jadwal satu hari: epoch ms per waktu, urutan KEYS.
#[derive(Clone, Copy, Debug)]
pub struct Times(pub [i64; 6]);

impl Times {
    pub fn get(&self, key: &str) -> i64 {
        KEYS.iter().position(|k| *k == key).map(|i| self.0[i]).unwrap_or(0)
    }

    pub fn to_json(&self) -> Value {
        Value::Object(KEYS.iter().zip(self.0).map(|(k, v)| (k.to_string(), json!(v))).collect())
    }
}

// Koordinat dari config: angka, atau teks berisi angka. Kosong / bukan angka = None.
pub fn coord(value: &Value) -> Option<f64> {
    let n = match value {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) if !s.trim().is_empty() => s.trim().parse().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

// Jadwal untuk hari (di zona `date`) dari `date`. ihtiyat None = bawaan metode.
pub fn prayer_times<Tz: TimeZone>(date: &DateTime<Tz>, lat: f64, lon: f64, method: &Method, ihtiyat: Option<f64>) -> Option<Times> {
    if !lat.is_finite() || !lon.is_finite() {
        return None;
    }
    let ihtiyat = ihtiyat.unwrap_or(method.ihtiyat);
    let (y, m, d) = (date.year(), date.month(), date.day());
    let utc = compute_utc(y, m, d, lat, lon, method);
    let base = chrono::NaiveDate::from_ymd_opt(y, m, d)?.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis() as f64;
    let mut out = [0i64; 6];
    for (i, key) in KEYS.iter().enumerate() {
        // Terbit tidak diberi ihtiyat ke belakang: batas akhir Subuh justru dimajukan.
        let offset = method.offsets.iter().find(|(k, _)| k == key).map(|(_, v)| *v).unwrap_or(0.0);
        let extra = if *key == "sunrise" { -ihtiyat } else { ihtiyat } + offset;
        // Dibulatkan ke menit (jadwal resmi juga per menit); Math.round = setengah ke atas.
        let ms = base + utc[i] * 3_600_000.0 + extra * 60_000.0;
        out[i] = ((ms / 60_000.0 + 0.5).floor() * 60_000.0) as i64;
    }
    // Lokasi jauh dari zona waktu komputer: tanggal lokal bisa bergeser; geser sehari bila Dzuhur jatuh di hari lain.
    let tz = date.timezone();
    let dhuhr = tz.timestamp_millis_opt(out[2]).single()?;
    if dhuhr.day() != d {
        let shift = if out[2] < date.timestamp_millis() { 86_400_000 } else { -86_400_000 };
        for v in out.iter_mut() {
            *v += shift;
        }
    }
    Some(Times(out))
}

// Sholat berikutnya dari `now` (melewati Isya = Subuh besok): (kunci, epoch ms).
pub fn next_prayer<Tz: TimeZone>(now: &DateTime<Tz>, lat: f64, lon: f64, method: &Method, ihtiyat: Option<f64>) -> Option<(&'static str, i64)> {
    let today = prayer_times(now, lat, lon, method, ihtiyat)?;
    let now_ms = now.timestamp_millis();
    if let Some(key) = PRAYERS.iter().find(|k| today.get(k) > now_ms) {
        return Some((key, today.get(key)));
    }
    let tomorrow = now.timezone().timestamp_millis_opt(now_ms + 86_400_000).single()?;
    let times = prayer_times(&tomorrow, lat, lon, method, ihtiyat)?;
    Some(("fajr", times.get("fajr")))
}

// ---------- Keadaan & pengingat (main.js) ----------

struct State {
    // JSON terakhir yang dikirim (kirim ulang hanya bila berubah).
    key: String,
    // "YYYY-MM-DD-fajr" (+ "-early") yang kartunya sudah muncul.
    fired: BTreeSet<String>,
}

static STATE: Mutex<State> = Mutex::new(State { key: String::new(), fired: BTreeSet::new() });

// Kota dengan koordinat (kota di Pengaturan › Cuaca).
fn city_of(config: &Value) -> Option<(Value, f64, f64)> {
    let city = &config["weather"]["city"];
    let lat = coord(&city["latitude"])?;
    let lon = coord(&city["longitude"])?;
    Some((city.clone(), lat, lon))
}

// Metode hitung: pilihan di Pengaturan, atau otomatis dari negara kota.
fn method_of(config: &Value, city: &Value) -> &'static Method {
    method_for(config["prayer"]["method"].as_str().unwrap_or("auto"), city)
}

fn enabled(config: &Value, key: &str) -> bool {
    config["prayer"][key] == json!(true)
}

fn city_name(city: &Value) -> Value {
    city.get("name").cloned().unwrap_or(Value::Null)
}

fn state(app: &AppHandle) -> Value {
    let config = core::config(app);
    let on = config["prayer"]["enabled"].clone();
    let Some((city, lat, lon)) = city_of(&config).filter(|_| enabled(&config, "enabled")) else {
        return json!({ "enabled": on, "city": null });
    };
    let now = Local::now();
    let method = method_of(&config, &city);
    let (Some(times), Some((key, at))) = (prayer_times(&now, lat, lon, method, None), next_prayer(&now, lat, lon, method, None)) else {
        return json!({ "enabled": on, "city": null });
    };
    json!({
        "enabled": true,
        "city": city_name(&city),
        "method": method.name,
        "times": times.to_json(),
        "next": { "key": key, "name": prayer_name(key), "at": at },
    })
}

fn send_state(app: &AppHandle, force: bool) {
    let state = state(app);
    let key = state.to_string();
    {
        let mut s = STATE.lock().unwrap();
        if !force && s.key == key {
            return;
        }
        s.key = key;
    }
    core::emit(app, "kapsul:prayer", state);
}

// Subuh, Maghrib, Isya = bulan; Dzuhur, Ashar = matahari (ikon kartu sholat).
fn glyph(key: &str) -> &'static str {
    if matches!(key, "fajr" | "maghrib" | "isha") {
        "moon"
    } else {
        "sun"
    }
}

fn clock(ms: i64) -> String {
    Local.timestamp_millis_opt(ms).single().map(|t| t.format("%H:%M").to_string()).unwrap_or_default()
}

// Tiap 30 detik: kartu saat masuk waktu sholat & beberapa menit sebelumnya.
fn check(app: &AppHandle) {
    send_state(app, false);
    let config = core::config(app);
    let Some((city, lat, lon)) = city_of(&config) else { return };
    if !enabled(&config, "enabled") || !enabled(&config, "remind") {
        return;
    }
    let now = Local::now();
    let now_ms = now.timestamp_millis();
    let today = now.format("%Y-%m-%d").to_string();
    let Some(times) = prayer_times(&now, lat, lon, method_of(&config, &city), None) else { return };
    let early_min = config["prayer"]["early"].as_f64().or_else(|| config["prayer"]["early"].as_str().and_then(|s| s.parse().ok()));
    let early = (early_min.filter(|v| v.is_finite()).unwrap_or(0.0).max(0.0) * 60_000.0) as i64;
    let name = city_name(&city);
    let mut peeks = Vec::new();
    {
        let mut s = STATE.lock().unwrap();
        for key in PRAYERS {
            let at = times.get(key);
            let id = format!("{today}-{key}");
            let base = json!({ "kind": "prayer", "glyph": glyph(key), "time": clock(at), "app": name, "title": prayer_name(key) });
            if now_ms >= at && now_ms - at < 3 * 60_000 && !s.fired.contains(&id) {
                s.fired.insert(id);
                let mut peek = base;
                peek["sound"] = json!("chime");
                peek["body"] = json!("Waktunya sholat");
                peek["seconds"] = json!(20);
                peeks.push(peek);
            } else if early > 0 && now_ms >= at - early && now_ms < at && now_ms - (at - early) < 3 * 60_000 && !s.fired.contains(&format!("{id}-early")) {
                s.fired.insert(format!("{id}-early"));
                let mut peek = base;
                peek["body"] = json!(format!("{} menit lagi", early / 60_000));
                peek["seconds"] = json!(10);
                peeks.push(peek);
            }
        }
        s.fired.retain(|id| id.starts_with(&today));
    }
    for peek in peeks {
        core::show_peek(app, peek);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn method(id: &str) -> &'static Method {
        method_by_id(id).unwrap()
    }

    fn utc(y: i32, m: u32, d: u32, h: u32) -> DateTime<Local> {
        let ms = chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, 0, 0).unwrap().and_utc().timestamp_millis();
        Local.timestamp_millis_opt(ms).unwrap()
    }

    // Menit dalam hari pada zona UTC + offset jam (tidak bergantung zona waktu komputer).
    fn local_minutes(ms: i64, offset: i64) -> i64 {
        (ms + offset * 3_600_000).rem_euclid(86_400_000) / 60_000
    }

    fn minutes(hhmm: &str) -> i64 {
        hhmm[..2].parse::<i64>().unwrap() * 60 + hhmm[3..].parse::<i64>().unwrap()
    }

    type Ref = (&'static str, f64, f64, (i32, u32, u32), &'static [(&'static str, &'static str)]);

    // Acuan: api.aladhan.com metode 20 (Kemenag RI, Subuh 20°, Isya 18°, tanpa ihtiyat), WIB (UTC+7).
    const REFERENCE: &[Ref] = &[
        ("Jakarta", -6.2088, 106.8456, (2026, 10, 27), &[("fajr", "04:08"), ("sunrise", "05:27"), ("dhuhr", "11:37"), ("asr", "14:51"), ("maghrib", "17:46"), ("isha", "18:57")]),
        ("Surabaya", -7.2575, 112.7521, (2026, 10, 27), &[("fajr", "03:43"), ("sunrise", "05:03"), ("dhuhr", "11:13"), ("asr", "14:26"), ("maghrib", "17:23"), ("isha", "18:34")]),
        ("Medan", 3.5952, 98.6722, (2026, 10, 27), &[("fajr", "04:50"), ("sunrise", "06:09"), ("dhuhr", "12:09"), ("asr", "15:30"), ("maghrib", "18:09"), ("isha", "19:20")]),
        ("Jakarta (Juni)", -6.2088, 106.8456, (2026, 6, 15), &[("fajr", "04:36"), ("sunrise", "06:00"), ("dhuhr", "11:53"), ("asr", "15:15"), ("maghrib", "17:46"), ("isha", "19:01")]),
    ];

    #[test]
    fn jadwal_sesuai_kemenag() {
        for (city, lat, lon, (y, m, d), times) in REFERENCE {
            // Siang WIB di hari itu, supaya tanggal lokalnya pasti benar di zona waktu mana pun.
            let day = utc(*y, *m, *d, 5);
            let got = prayer_times(&day, *lat, *lon, method("kemenag"), Some(0.0)).unwrap();
            for (key, expected) in *times {
                let diff = (local_minutes(got.get(key), 7) - minutes(expected)).abs();
                assert!(diff <= 1, "{city} {key}: {} vs {expected}", local_minutes(got.get(key), 7));
            }
        }
    }

    #[test]
    fn ihtiyat_menambah_dua_menit() {
        let day = utc(2026, 10, 27, 5);
        let raw = prayer_times(&day, -6.2088, 106.8456, method("kemenag"), Some(0.0)).unwrap();
        let safe = prayer_times(&day, -6.2088, 106.8456, method("kemenag"), None).unwrap();
        assert_eq!(safe.get("dhuhr") - raw.get("dhuhr"), 2 * 60_000);
        assert_eq!(safe.get("sunrise") - raw.get("sunrise"), -2 * 60_000);
    }

    #[test]
    fn sholat_berikutnya_setelah_isya_subuh_besok() {
        let day = utc(2026, 10, 27, 5);
        let k = method("kemenag");
        let times = prayer_times(&day, -6.2088, 106.8456, k, None).unwrap();
        let at = |ms: i64| Local.timestamp_millis_opt(ms).unwrap();
        let after_asr = next_prayer(&at(times.get("asr") + 60_000), -6.2088, 106.8456, k, None).unwrap();
        assert_eq!(after_asr.0, "maghrib");
        let late = next_prayer(&at(times.get("isha") + 60_000), -6.2088, 106.8456, k, None).unwrap();
        assert_eq!(late.0, "fajr");
        assert!(late.1 > times.get("isha"));
    }

    #[test]
    fn lokasi_tidak_valid() {
        assert!(coord(&Value::Null).is_none());
        assert!(coord(&json!("")).is_none());
        assert_eq!(coord(&json!("-6.2")), Some(-6.2));
        assert!(prayer_times(&Local::now(), f64::NAN, 106.0, method("kemenag"), None).is_none());
    }

    type World = (&'static str, &'static str, f64, f64, i64, &'static [(&'static str, &'static str)]);

    // Acuan api.aladhan.com 27-10-2026 (Ashar Syafi'i), metode resmi tiap negara, jam lokal = UTC + offset.
    const WORLD: &[World] = &[
        ("Kuala Lumpur", "jakim", 3.139, 101.6869, 8, &[("fajr", "05:38"), ("sunrise", "06:57"), ("dhuhr", "12:57"), ("asr", "16:18"), ("maghrib", "18:58"), ("isha", "20:08")]),
        ("Mekkah", "ummalqura", 21.4225, 39.8262, 3, &[("fajr", "05:04"), ("sunrise", "06:21"), ("dhuhr", "12:05"), ("asr", "15:22"), ("maghrib", "17:48"), ("isha", "19:18")]),
        ("Istanbul", "diyanet", 41.0082, 28.9784, 3, &[("fajr", "05:56"), ("dhuhr", "12:53"), ("asr", "15:47"), ("maghrib", "18:13"), ("isha", "19:34")]),
        ("London", "mwl", 51.5074, -0.1278, 0, &[("fajr", "04:53"), ("sunrise", "06:45"), ("dhuhr", "11:44"), ("asr", "14:16"), ("maghrib", "16:43"), ("isha", "18:29")]),
        ("New York", "isna", 40.7128, -74.006, -4, &[("fajr", "06:04"), ("sunrise", "07:21"), ("dhuhr", "12:40"), ("asr", "15:35"), ("maghrib", "17:58"), ("isha", "19:15")]),
    ];

    #[test]
    fn jadwal_dunia_sesuai_metode() {
        for (city, id, lat, lon, offset, times) in WORLD {
            let day = utc(2026, 10, 27, (12 - offset) as u32);
            let got = prayer_times(&day, *lat, *lon, method(id), None).unwrap();
            for (key, expected) in *times {
                let diff = (local_minutes(got.get(key), *offset) - minutes(expected)).abs();
                assert!(diff <= 3, "{city} {key}: {} vs {expected}", local_minutes(got.get(key), *offset));
            }
        }
    }

    #[test]
    fn metode_otomatis_dari_negara_kota() {
        assert_eq!(method_for("auto", &json!({ "country": "ID" })).id, "kemenag");
        assert_eq!(method_for("auto", &json!({ "country": "sa" })).id, "ummalqura");
        assert_eq!(method_for("auto", &json!({ "country": "FR" })).id, "mwl");
        assert_eq!(method_for("auto", &json!({ "region": "Selangor, Malaysia" })).id, "jakim");
        assert_eq!(method_for("auto", &json!({ "name": "Bogor" })).id, "kemenag");
        assert_eq!(method_for("diyanet", &json!({ "country": "ID" })).id, "diyanet");
        assert_eq!(method_for("auto", &Value::Null).id, "kemenag");
    }
}
