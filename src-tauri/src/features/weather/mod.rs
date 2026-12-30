// Cuaca (Open-Meteo), kostum musiman Zeno, baterai. main.js: Kostum, cuaca & baterai; lib/weather.js, lib/season.js.

mod forecast;
mod season;

use super::Feature;
use crate::core::{self, arg, arg_str};
use base64::Engine;
use chrono::Local;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;
use tauri::AppHandle;

pub struct Weather;

impl Feature for Weather {
    fn name(&self) -> &'static str {
        "weather"
    }

    // Cuaca tiap 30 menit, kostum tiap 10 menit (pergantian hari / Jumat / hari besar).
    fn start(&self, app: &AppHandle) {
        let app = app.clone();
        std::thread::spawn(move || {
            poll(&app);
            let mut minutes = 0u32;
            loop {
                std::thread::sleep(Duration::from_secs(60));
                minutes += 1;
                if minutes % 30 == 0 {
                    poll(&app);
                } else if minutes % 10 == 0 {
                    update_costume(&app, true);
                }
            }
        });
    }

    fn ready(&self, app: &AppHandle) {
        // Island bisa siap sebelum pengambilan cuaca pertama: kostum dihitung dulu (renderer butuh objeknya).
        if STATE.lock().unwrap().costume.is_null() {
            update_costume(app, false);
        }
        let (weather, costume) = {
            let s = STATE.lock().unwrap();
            (s.weather.clone(), s.costume.clone())
        };
        core::emit(app, "kapsul:weather", weather);
        core::emit(app, "kapsul:costume", costume);
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            "kapsul:battery" => {
                let state = arg(args, 0);
                if let Some(level) = state["level"].as_f64() {
                    on_battery(app, level, state["charging"] == json!(true), finite(&state["chargingTime"]), finite(&state["dischargingTime"]));
                }
            }
            _ => return false,
        }
        true
    }

    fn invoke(&self, _app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        match channel {
            "settings:search-city" => {
                let name: String = arg_str(args, 0).chars().take(80).collect();
                Some(match forecast::search_city(&name) {
                    Ok(results) => json!({ "results": results }),
                    Err(error) => json!({ "error": format!("Pencarian kota gagal: {error}"), "results": [] }),
                })
            }
            _ => None,
        }
    }

    // Kota / aktif berubah = ambil ulang cuaca; selain itu cukup hitung ulang kostum (mode / ulang tahun).
    fn config_changed(&self, app: &AppHandle) {
        let config = core::config(app);
        let wanted = source_key(&config);
        let changed = STATE.lock().unwrap().source != wanted;
        if changed {
            let app = app.clone();
            std::thread::spawn(move || poll(&app));
        } else {
            update_costume(app, false);
        }
    }

    fn settings_state(&self, _app: &AppHandle, state: &mut Map<String, Value>) {
        let s = STATE.lock().unwrap();
        state.insert("costumeNow".into(), s.costume.clone());
        state.insert("costumes".into(), season::costumes_json());
        state.insert("weatherNow".into(), s.weather.clone());
    }
}

// Cuaca terakhir (null = belum diatur / belum berhasil diambil). Dipakai juga perintah suara "cuaca".
#[allow(dead_code)] // dipanggil modul suara (voice.rs) saat porting selesai
pub fn current() -> Value {
    STATE.lock().unwrap().weather.clone()
}

struct State {
    weather: Value,
    costume: Value,
    // enabled + kota saat cuaca terakhir diambil (deteksi kota berganti).
    source: String,
    battery_warned: BTreeSet<u32>,
    // Status mengisi daya pada laporan sebelumnya.
    last_charging: Option<bool>,
}

static STATE: Mutex<State> = Mutex::new(State {
    weather: Value::Null,
    costume: Value::Null,
    source: String::new(),
    battery_warned: BTreeSet::new(),
    last_charging: None,
});

// Satu pengambilan cuaca dalam satu waktu (timer dan perubahan config bisa bersamaan).
static POLLING: Mutex<()> = Mutex::new(());

fn source_key(config: &Value) -> String {
    json!([config["weather"]["enabled"], config["weather"]["city"]]).to_string()
}

fn update_costume(app: &AppHandle, notify_settings: bool) {
    let config = core::config(app);
    let mode = config["costume"].as_str().unwrap_or("auto");
    let costume = season::costume_for(mode, config["user"]["birthday"].as_str().unwrap_or(""), &Local::now());
    let changed = {
        let mut s = STATE.lock().unwrap();
        let changed = s.costume != costume;
        s.costume = costume.clone();
        changed
    };
    core::emit(app, "kapsul:costume", costume);
    if notify_settings && changed {
        core::settings_changed(app);
    }
}

fn is_wet(w: &Value) -> bool {
    matches!(w["kind"].as_str(), Some("rain" | "storm"))
}

fn poll(app: &AppHandle) {
    let _guard = POLLING.lock().unwrap_or_else(|e| e.into_inner());
    let config = core::config(app);
    let source = source_key(&config);
    let city = config["weather"]["city"].clone();
    if config["weather"]["enabled"] != json!(true) || !city.is_object() {
        {
            let mut s = STATE.lock().unwrap();
            s.weather = Value::Null;
            s.source = source;
        }
        core::emit(app, "kapsul:weather", Value::Null);
        update_costume(app, false);
        core::settings_changed(app);
        return;
    }
    match forecast::current_weather(&city, core::now_ms()) {
        Ok(mut now) => {
            now["city"] = city["name"].clone();
            now["look"] = forecast::weather_look(&now);
            now["advice"] = forecast::advice(&now);
            let before = {
                let mut s = STATE.lock().unwrap();
                s.source = source;
                std::mem::replace(&mut s.weather, now.clone())
            };
            // Kabari saat mulai hujan (bukan saat Zenopod baru menyala).
            if !before.is_null() && !is_wet(&before) && is_wet(&now) && config["weather"]["alerts"] == json!(true) {
                let text = now["text"].as_str().unwrap_or("Hujan");
                core::show_peek(
                    app,
                    json!({
                        "kind": "weather",
                        "mood": "surprised",
                        "sound": "rain",
                        "app": format!("Cuaca · {}", now["city"].as_str().unwrap_or("")),
                        "title": format!("{text} mulai turun"),
                        "body": "Jangan lupa bawa payung kalau mau keluar ya.",
                        "seconds": 9,
                    }),
                );
            }
        }
        // Gagal: cuaca lama tetap dipakai (sumber tidak dicatat supaya dicoba lagi saat config berubah).
        Err(error) => eprintln!("[zenopod] cuaca gagal: {error}"),
    }
    let weather = STATE.lock().unwrap().weather.clone();
    core::emit(app, "kapsul:weather", weather);
    update_costume(app, false);
    core::settings_changed(app);
}

// ---------- Baterai (dibaca renderer lewat navigator.getBattery) ----------

fn finite(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

// Ikon kartu (kanan): baterai dengan isi sesuai persen, hijau + petir saat mengisi.
fn battery_icon(percent: i64, charging: bool) -> String {
    let color = if charging {
        "#4ade80"
    } else if percent <= 20 {
        "#f87171"
    } else {
        "#e4e4e7"
    };
    let width = ((22.0 * percent as f64) / 100.0 + 0.5).floor().max(2.0) as i64;
    let bolt = if charging {
        r##"<path d="M21.5 11 15.5 20.5h4.2L18 29l6.5-10h-4.2z" fill="#14532d" stroke="#4ade80" stroke-width="0.8" stroke-linejoin="round"/>"##
    } else {
        ""
    };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><rect width="40" height="40" rx="9" fill="#1f1f24"/><rect x="6" y="13" width="26" height="14" rx="3.5" fill="none" stroke="{color}" stroke-opacity="0.6" stroke-width="1.6"/><rect x="33.2" y="17.5" width="2" height="5" rx="1" fill="{color}" fill-opacity="0.6"/><rect x="8" y="15" width="{width}" height="10" rx="2" fill="{color}"/>{bolt}</svg>"##
    );
    format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg))
}

// calc.durationLabel(dibulatkan ke menit): "1 jam 5 menit".
fn about_time(seconds: f64) -> String {
    let s = ((seconds / 60.0 + 0.5).floor() * 60.0) as i64;
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    let parts: Vec<String> = [(h, "jam"), (m, "menit"), (sec, "detik")].iter().filter(|(n, _)| *n != 0).map(|(n, unit)| format!("{n} {unit}")).collect();
    if parts.is_empty() {
        "0 detik".into()
    } else {
        parts.join(" ")
    }
}

fn on_battery(app: &AppHandle, level: f64, charging: bool, charging_time: Option<f64>, discharging_time: Option<f64>) {
    let percent = (level * 100.0 + 0.5).floor() as i64;
    let config = core::config(app);
    let buddy = config["buddy"]["name"].as_str().filter(|s| !s.is_empty());
    let mut peeks = Vec::new();
    {
        let mut s = STATE.lock().unwrap();
        // Charger dicolok / dicabut: kartu dengan baterai yang terisi bergerak (ikut saklar peringatan baterai).
        // Panel terbuka = Zeno yang bereaksi.
        if s.last_charging.is_some_and(|was| was != charging) && !core::island_expanded(app) && config["battery"]["alerts"] != json!(false) {
            let time = if charging {
                match charging_time.filter(|t| *t > 0.0) {
                    Some(t) => format!("penuh sekitar {}", about_time(t)),
                    None if percent >= 95 => "hampir penuh".into(),
                    None => "Nyam, setrum!".into(),
                }
            } else {
                match discharging_time.filter(|t| *t > 0.0) {
                    Some(t) => format!("cukup sekitar {}", about_time(t)),
                    None => "Hemat-hemat ya.".into(),
                }
            };
            peeks.push(json!({
                "kind": "charging",
                "mood": if charging { "charging" } else { "unplug" },
                "sound": if charging { "charge" } else { "unplug" },
                "app": format!("{} · Baterai", buddy.unwrap_or("Zeno")),
                "title": if charging { "Mengisi daya" } else { "Charger dicabut" },
                "body": time,
                "icon": battery_icon(percent, charging),
                // Untuk ikon baterai bergerak di renderer (persen di kanan kartu).
                "battery": percent,
                "charging": charging,
                "seconds": 5,
            }));
        }
        if charging || percent > 25 {
            s.battery_warned.clear();
        }
        if !charging && config["battery"]["alerts"] == json!(true) {
            for threshold in [20u32, 10] {
                if percent <= threshold as i64 && !s.battery_warned.contains(&threshold) {
                    s.battery_warned.insert(threshold);
                    if percent <= 10 {
                        s.battery_warned.insert(20);
                    }
                    peeks.push(json!({
                        "kind": "battery",
                        "mood": "lowbat",
                        "sound": "lowbat",
                        "app": format!("{} · Baterai", buddy.unwrap_or("Zenopod")),
                        "title": format!("Baterai tinggal {percent}%"),
                        "body": if percent <= 10 { "Aku hampir pingsan… colokkan charger sekarang ya." } else { "Aku mulai lemas, colokkan charger ya." },
                        "seconds": 10,
                    }));
                    break;
                }
            }
        }
        s.last_charging = Some(charging);
    }
    for peek in peeks {
        core::show_peek(app, peek);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lama_baterai() {
        assert_eq!(about_time(3_900.0), "1 jam 5 menit");
        assert_eq!(about_time(20.0), "0 detik");
        assert_eq!(about_time(1_790.0), "30 menit");
    }

    #[test]
    fn ikon_baterai() {
        assert!(battery_icon(50, true).starts_with("data:image/svg+xml;base64,"));
    }
}
