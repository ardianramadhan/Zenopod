// Cuaca dari Open-Meteo (gratis, tanpa API key). Yang dikirim hanya nama kota (cari) dan koordinat.
// Port lib/weather.js: olah jawaban jadi bentuk yang dipakai renderer, saran singkat, wujud Zeno.

use serde_json::{json, Value};
use std::time::Duration;

// Math.round di JS: setengah selalu ke atas (-2.5 → -2).
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

// Angka JSON dibulatkan; bukan angka = null (seperti NaN → null di JSON.stringify).
fn rounded(v: &Value) -> Value {
    match v.as_f64() {
        Some(n) if n.is_finite() => json!(js_round(n) as i64),
        _ => Value::Null,
    }
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

// Kode cuaca WMO → (teks, jenis).
pub fn describe(code: &Value) -> (&'static str, &'static str) {
    let Some(code) = code.as_f64() else { return ("Berawan", "cloud") };
    if code == 0.0 {
        ("Cerah", "clear")
    } else if code <= 2.0 {
        ("Cerah berawan", "cloud")
    } else if code == 3.0 {
        ("Berawan", "cloud")
    } else if code == 45.0 || code == 48.0 {
        ("Berkabut", "fog")
    } else if (51.0..=57.0).contains(&code) {
        ("Gerimis", "rain")
    } else if (61.0..=67.0).contains(&code) {
        ("Hujan", "rain")
    } else if (80.0..=82.0).contains(&code) {
        ("Hujan lokal", "rain")
    } else if code >= 95.0 {
        ("Hujan petir", "storm")
    } else {
        ("Berawan", "cloud")
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::new_with_config(ureq::config::Config::builder().timeout_global(Some(Duration::from_secs(10))).build())
}

fn get_json(url: &str) -> Result<Value, String> {
    let mut res = agent().get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(code) => format!("HTTP {code}"),
        e => e.to_string(),
    })?;
    res.body_mut().read_json::<Value>().map_err(|e| e.to_string())
}

// encodeURIComponent
fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn search_city(name: &str) -> Result<Vec<Value>, String> {
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?count=6&language=id&name={}", encode(name));
    let data = get_json(&url)?;
    let results = data["results"].as_array().cloned().unwrap_or_default();
    Ok(results
        .iter()
        .map(|r| {
            let region: Vec<&str> = [&r["admin1"], &r["country"]].iter().filter_map(|v| v.as_str()).filter(|s| !s.is_empty()).collect();
            json!({
                "name": r["name"],
                "region": region.join(", "),
                "country": r.get("country_code").filter(|v| !v.is_null()).cloned().unwrap_or(json!("")),
                "latitude": r["latitude"],
                "longitude": r["longitude"],
            })
        })
        .collect())
}

// Koordinat apa adanya di URL (angka dari config, atau teks).
fn coord_text(v: &Value) -> String {
    match v {
        Value::String(s) => encode(s),
        v => v.to_string(),
    }
}

pub fn current_weather(city: &Value, now_ms: i64) -> Result<Value, String> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,is_day,wind_speed_10m\
         &hourly=temperature_2m,weather_code,precipitation_probability,is_day&forecast_hours=13\
         &daily=temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max&forecast_days=1&timezone=auto",
        coord_text(&city["latitude"]),
        coord_text(&city["longitude"])
    );
    parse_forecast(&get_json(&url)?, now_ms)
}

// Jawaban Open-Meteo → bentuk yang dipakai Zenopod.
pub fn parse_forecast(data: &Value, now_ms: i64) -> Result<Value, String> {
    let c = data.get("current").filter(|c| c.is_object()).ok_or("jawaban tanpa data cuaca sekarang")?;
    let h = &data["hourly"];
    let d = &data["daily"];
    // Jam pertama = jam sekarang; ambil 12 jam berikutnya.
    let times = h["time"].as_array().cloned().unwrap_or_default();
    let hours: Vec<Value> = times
        .iter()
        .enumerate()
        .skip(1)
        .take(12)
        .map(|(i, time)| {
            let (text, kind) = describe(&h["weather_code"][i]);
            let hour: String = time.as_str().unwrap_or("").chars().skip(11).take(2).collect();
            let rain = h["precipitation_probability"].get(i).cloned().unwrap_or(Value::Null);
            let is_day = if h["is_day"].is_array() { json!(h["is_day"][i].as_f64() == Some(1.0)) } else { Value::Null };
            json!({ "hour": hour, "temperature": rounded(&h["temperature_2m"][i]), "rain": rain, "isDay": is_day, "text": text, "kind": kind })
        })
        .collect();
    let clock = |v: &Value| match v.as_str() {
        Some(iso) if !iso.is_empty() => json!(iso.chars().skip(11).take(5).collect::<String>().replace(':', ".")),
        _ => Value::Null,
    };
    let (text, kind) = describe(&c["weather_code"]);
    let wind = if c["wind_speed_10m"].is_null() { Value::Null } else { rounded(&c["wind_speed_10m"]) };
    let next: Vec<Value> = hours.iter().take(3).cloned().collect();
    Ok(json!({
        "temperature": rounded(&c["temperature_2m"]),
        "feels": rounded(&c["apparent_temperature"]),
        "humidity": c["relative_humidity_2m"],
        "wind": wind,
        "code": c["weather_code"],
        "isDay": c["is_day"].as_f64() == Some(1.0),
        "text": text,
        "kind": kind,
        "hours": hours,
        "next": next,
        "max": rounded(&d["temperature_2m_max"][0]),
        "min": rounded(&d["temperature_2m_min"][0]),
        "uv": rounded(&d["uv_index_max"][0]),
        "sunrise": clock(&d["sunrise"][0]),
        "sunset": clock(&d["sunset"][0]),
        "at": now_ms,
    }))
}

// Teks angka seperti JS (37 bukan 37.0).
fn show(v: &Value) -> String {
    match v.as_f64() {
        Some(n) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{}", n as i64),
        Some(n) => n.to_string(),
        None => v.as_str().map(str::to_string).unwrap_or_else(|| "null".into()),
    }
}

// Analisa singkat untuk halaman Cuaca: [{ icon, text }], paling penting dulu, maks. 3.
pub fn advice(w: &Value) -> Value {
    if w.is_null() {
        return json!([]);
    }
    let mut tips: Vec<Value> = Vec::new();
    let empty = Vec::new();
    let hours = w["hours"].as_array().unwrap_or(&empty);
    let kind = w["kind"].as_str().unwrap_or("");
    let wet = hours.iter().find(|h| num(&h["rain"]) >= 50.0 || h["kind"] == "rain" || h["kind"] == "storm");
    if kind == "storm" {
        tips.push(json!({ "icon": "storm", "text": "Ada petir, sebaiknya di dalam ruangan dulu." }));
    } else if kind == "rain" {
        tips.push(json!({ "icon": "rain", "text": "Sedang hujan, bawa payung kalau keluar." }));
    } else if let Some(wet) = wet {
        let chance = if wet["rain"].is_null() { String::new() } else { format!(" ({}%)", show(&wet["rain"])) };
        tips.push(json!({ "icon": "rain", "text": format!("Hujan kemungkinan mulai {}.00{chance}, siapkan payung.", show(&wet["hour"])) }));
    }
    let hottest = hours.iter().fold(None::<&Value>, |a, b| {
        let best = a.map(|a| a["temperature"].as_f64().unwrap_or(-99.0)).unwrap_or(-99.0);
        if num(&b["temperature"]) > best {
            Some(b)
        } else {
            a
        }
    });
    let temperature = num(&w["temperature"]);
    let hot = hottest.map(|h| num(&h["temperature"])).unwrap_or(-99.0);
    // Math.max: NaN menang.
    let peak = if temperature.is_nan() || hot.is_nan() { f64::NAN } else { temperature.max(hot) };
    if peak >= 33.0 {
        let when = match hottest {
            Some(h) if num(&h["temperature"]) >= temperature => format!(" sekitar {}.00", show(&h["hour"])),
            _ => " sekarang".to_string(),
        };
        tips.push(json!({ "icon": "hot", "text": format!("Terik, puncaknya {}°{when}. Minum air lebih sering.", show(&json!(peak))) }));
    }
    let uv = num(&w["uv"]);
    if uv >= 8.0 {
        tips.push(json!({ "icon": "uv", "text": format!("UV sangat tinggi ({}), pakai tabir surya kalau keluar siang.", show(&w["uv"])) }));
    } else if uv >= 6.0 {
        tips.push(json!({ "icon": "uv", "text": format!("UV tinggi ({}) di siang hari.", show(&w["uv"])) }));
    }
    if num(&w["wind"]) >= 30.0 {
        tips.push(json!({ "icon": "wind", "text": format!("Angin cukup kencang ({} km/j).", show(&w["wind"])) }));
    }
    if tips.is_empty() {
        tips.push(json!({ "icon": "ok", "text": "Cuaca bersahabat untuk beraktivitas." }));
    }
    tips.truncate(3);
    Value::Array(tips)
}

// Wujud Zeno di halaman Cuaca.
pub fn weather_look(w: &Value) -> Value {
    if w.is_null() {
        return json!({ "mood": "idle", "costume": null });
    }
    let (mood, costume) = match w["kind"].as_str().unwrap_or("") {
        "storm" => ("surprised", Some("umbrella")),
        "rain" => ("idle", Some("umbrella")),
        _ if num(&w["temperature"]) >= 33.0 => ("smug", Some("sunglasses")),
        "fog" => ("confused", None),
        "clear" => ("happy", None),
        _ => ("idle", None),
    };
    json!({ "mood": mood, "costume": costume })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hourly(codes: &[i64], rain: &[i64], temps: &[f64]) -> Value {
        json!({
            "time": (0..codes.len()).map(|i| format!("2026-10-19T{:02}:00", 10 + i)).collect::<Vec<_>>(),
            "weather_code": codes,
            "precipitation_probability": rain,
            "temperature_2m": temps,
            "is_day": (0..codes.len()).map(|i| if 10 + i < 18 { 1 } else { 0 }).collect::<Vec<_>>(),
        })
    }

    fn sample() -> Value {
        json!({
            "current": { "temperature_2m": 32.9, "apparent_temperature": 37.4, "relative_humidity_2m": 45, "weather_code": 3, "is_day": 1, "wind_speed_10m": 5.1 },
            "hourly": hourly(&[3, 3, 3, 3, 3, 2, 2, 53, 53], &[0, 0, 2, 6, 13, 24, 30, 46, 73], &[32.6, 33.7, 34.9, 35.8, 36.7, 36.3, 34.3, 31.0, 28.9]),
            "daily": { "temperature_2m_max": [36.7], "temperature_2m_min": [23.4], "sunrise": ["2026-10-19T05:29"], "sunset": ["2026-10-19T17:48"], "uv_index_max": [9.2] },
        })
    }

    #[test]
    fn ramalan_diolah() {
        let w = parse_forecast(&sample(), 0).unwrap();
        assert_eq!(w["temperature"], json!(33));
        assert_eq!(w["hours"].as_array().unwrap().len(), 8);
        assert_eq!(w["hours"][0], json!({ "hour": "11", "temperature": 34, "rain": 0, "isDay": true, "text": "Berawan", "kind": "cloud" }));
        assert_eq!(w["next"], json!(w["hours"].as_array().unwrap()[..3]));
        assert_eq!(w["max"], json!(37));
        assert_eq!(w["uv"], json!(9));
        assert_eq!(w["sunrise"], json!("05.29"));
        assert_eq!(w["sunset"], json!("17.48"));
        assert_eq!(w["wind"], json!(5));
    }

    #[test]
    fn saran_hujan_nanti_terik_uv() {
        let tips = advice(&parse_forecast(&sample(), 0).unwrap());
        let icons: Vec<&str> = tips.as_array().unwrap().iter().map(|t| t["icon"].as_str().unwrap()).collect();
        assert_eq!(icons, ["rain", "hot", "uv"]);
        assert!(tips[0]["text"].as_str().unwrap().contains("mulai 17.00"));
        assert!(tips[1]["text"].as_str().unwrap().contains("37° sekitar 14.00"));
    }

    #[test]
    fn saran_sedang_hujan_angin_aman() {
        let icons = |w: Value| advice(&w).as_array().unwrap().iter().map(|t| t["icon"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(icons(json!({ "kind": "rain", "temperature": 25, "hours": [] }))[0], "rain");
        assert_eq!(icons(json!({ "kind": "cloud", "temperature": 26, "wind": 35, "hours": [] })), ["wind"]);
        assert_eq!(icons(json!({ "kind": "clear", "temperature": 28, "uv": 3, "hours": [{ "hour": "12", "temperature": 29, "rain": 10, "kind": "clear" }] })), ["ok"]);
        assert_eq!(advice(&Value::Null), json!([]));
    }

    #[test]
    fn jawaban_rusak_ditolak() {
        assert!(parse_forecast(&json!({}), 0).is_err());
    }

    #[test]
    fn wujud_zeno() {
        assert_eq!(weather_look(&json!({ "kind": "rain", "temperature": 25 }))["costume"], json!("umbrella"));
        assert_eq!(weather_look(&json!({ "kind": "cloud", "temperature": 34 }))["mood"], json!("smug"));
        assert_eq!(weather_look(&Value::Null)["costume"], Value::Null);
    }

    #[test]
    fn kode_url() {
        assert_eq!(encode("Bandar Lampung"), "Bandar%20Lampung");
        assert_eq!(encode("İzmir"), "%C4%B0zmir");
    }
}
