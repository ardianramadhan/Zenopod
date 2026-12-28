// Istirahat mata & minum air. main.js: Istirahat mata & minum air.
// Sekali minum = config.wellness.waterMl; total ml hari ini disimpan di statistik (waterMl).
// Menghitung menit aktif (ada input). Pergi > 5 menit = sudah istirahat → hitungan diulang.

use super::{focus, stats, Feature};
use crate::core::{self, arg};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use tauri::AppHandle;

// Menit aktif sejak pengingat terakhir: (mata, minum).
static COUNTERS: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));

// 1500 → "1,5" (toLocaleString id-ID, maks. 2 desimal).
pub fn liters(ml: f64) -> String {
    let text = format!("{:.2}", ml / 1000.0);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    text.replace('.', ",")
}

fn n(v: &Value, fallback: f64) -> f64 {
    v.as_f64().filter(|n| *n > 0.0).unwrap_or(fallback)
}

pub fn drink(app: &AppHandle) {
    let ml = core::config(app)["wellness"]["waterMl"].as_f64().unwrap_or(250.0);
    stats::with(app, |s| {
        // Jam minum dicatat untuk grafik per jam di section Minum: [waktu, ml].
        let day = s.today();
        let mut log = day.get("waterLog").and_then(Value::as_array).cloned().unwrap_or_default();
        log.push(json!([core::now_ms(), stats::num(ml)]));
        let skip = log.len().saturating_sub(80);
        day.insert("waterLog".into(), Value::Array(log.split_off(skip)));
        s.add("waterMl", ml);
    });
    stats::add(app, "water");
}

// "Hari ini 0,5 dari 2 L (25%)." / "Target hari ini tercapai: 2,25 L. Mantap!"
pub fn water_text(app: &AppHandle) -> String {
    let drank = stats::with(app, |s| s.today().get("waterMl").and_then(Value::as_f64).unwrap_or(0.0));
    let target = core::config(app)["wellness"]["waterTargetMl"].as_f64().unwrap_or(2000.0);
    text_for(drank, target)
}

fn text_for(drank: f64, target: f64) -> String {
    if drank >= target {
        return format!("Target hari ini tercapai: {} L. Mantap!", liters(drank));
    }
    format!("Hari ini {} dari {} L ({}%).", liters(drank), liters(target), (drank / target * 100.0).round())
}

fn tick(app: &AppHandle) {
    let idle = stats::idle_ms();
    let mut counters = COUNTERS.lock().unwrap();
    if idle > 5 * 60_000 {
        *counters = (0.0, 0.0);
        return;
    }
    if idle > 2 * 60_000 {
        return; // tidak sedang di depan laptop
    }
    let config = core::config(app);
    let w = &config["wellness"];
    let (eyes, water) = (w["eyes"] == json!(true), w["water"] == json!(true));
    if eyes {
        counters.0 += 1.0;
    }
    if water {
        counters.1 += 1.0;
    }

    // Saat fokus (dengan notifikasi ditahan) tunggu sampai istirahat.
    if focus::focusing() && config["focus"]["muteNotifications"] == json!(true) {
        return;
    }

    let name = stats::buddy(app, "Zeno");
    if eyes && counters.0 >= n(&w["eyesMinutes"], 20.0) {
        counters.0 = 0.0;
        drop(counters);
        stats::add(app, "eyes");
        core::show_peek(
            app,
            json!({
                "kind": "wellness",
                "mood": "stretch",
                "sound": "today",
                "app": format!("{name} · Istirahat mata"),
                "title": "Lihat yang jauh 20 detik",
                "body": "Pandang sesuatu sekitar 6 meter, lalu kedipkan mata beberapa kali.",
                "seconds": 20,
            }),
        );
    } else if water && counters.1 >= n(&w["waterMinutes"], 60.0) {
        counters.1 = 0.0;
        drop(counters);
        core::show_peek(
            app,
            json!({
                "kind": "water",
                "mood": "happy",
                "sound": "wake",
                "app": format!("{name} · Minum air"),
                "title": "Waktunya minum air",
                "body": water_text(app),
                "seconds": 20,
                "actions": [
                    { "id": "later", "label": "Nanti" },
                    { "id": "drank", "label": format!("Sudah minum · {} ml", w["waterMl"]), "primary": true },
                ],
            }),
        );
    }
}

// Number(v) bila angka valid, selain itu nilai lama.
fn number(v: &Value, fallback: &Value) -> Value {
    match v {
        Value::Number(_) => v.clone(),
        Value::Null => json!(0),
        Value::Bool(b) => json!(*b as i64),
        Value::String(s) if s.trim().is_empty() => json!(0),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map(stats::num).unwrap_or_else(|| fallback.clone()),
        _ => fallback.clone(),
    }
}

// Pengaturan minum langsung dari section Minum: sekali minum, target, pengingat (nyala & jarak).
fn water_settings(app: &AppHandle, patch: &Value) {
    let mut w = core::config(app)["wellness"].clone();
    let field = |key: &str| patch.get(key);
    for (from, to) in [("ml", "waterMl"), ("target", "waterTargetMl"), ("minutes", "waterMinutes")] {
        if let Some(v) = field(from) {
            w[to] = number(v, &w[to]);
        }
    }
    if let Some(Value::Bool(remind)) = field("remind") {
        w["water"] = json!(remind);
    }
    // save_config memuat ulang semua bagian: kapsul:state (water) & Pengaturan ikut diperbarui.
    core::save_config(app, json!({ "wellness": w }));
}

pub struct Wellness;

impl Feature for Wellness {
    fn name(&self) -> &'static str {
        "wellness"
    }

    fn start(&self, app: &AppHandle) {
        let app = app.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(60));
            tick(&app);
        });
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            "kapsul:drink" => drink(app),
            "kapsul:water-settings" => water_settings(app, &arg(args, 0)),
            _ => return false,
        }
        true
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        match peek["kind"].as_str() {
            Some("water") => {
                if action == "drank" {
                    drink(app);
                }
                // "Nanti" = ingatkan lagi 10 menit kemudian.
                if action == "later" {
                    let minutes = n(&core::config(app)["wellness"]["waterMinutes"], 60.0);
                    COUNTERS.lock().unwrap().1 = (minutes - 10.0).max(0.0);
                }
                Some(false)
            }
            Some("wellness") => Some(false),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teks_minum() {
        assert_eq!(liters(1500.0), "1,5");
        assert_eq!(liters(2000.0), "2");
        assert_eq!(liters(12_345.0), "12,35");
        assert_eq!(liters(0.0), "0");
        assert_eq!(text_for(500.0, 2000.0), "Hari ini 0,5 dari 2 L (25%).");
        assert_eq!(text_for(2250.0, 2000.0), "Target hari ini tercapai: 2,25 L. Mantap!");
    }

    #[test]
    fn angka_dari_pengaturan_minum() {
        assert_eq!(number(&json!("300"), &json!(250)), json!(300));
        assert_eq!(number(&json!("abc"), &json!(250)), json!(250));
        assert_eq!(number(&json!(500), &json!(250)), json!(500));
    }
}
