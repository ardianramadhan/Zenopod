// Pengaturan Zenopod: config.json yang sama dengan versi Electron (lib/config.js).
// Folder data: ZENOPOD_DATA_DIR, atau %APPDATA%\kapsul (dipakai bersama versi Electron).

use serde_json::{json, Value};
use std::path::PathBuf;

// Diekspor dari lib/config.js (DEFAULTS + DEFAULT_OFFSET), lihat scripts/build-tauri-bridge.js.
const DEFAULTS: &str = include_str!("defaults.json");

pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("ZENOPOD_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    appdata.join("kapsul")
}

fn file() -> PathBuf {
    data_dir().join("config.json")
}

fn defaults() -> Value {
    serde_json::from_str::<Value>(DEFAULTS).expect("defaults.json")["defaults"].clone()
}

pub fn default_offset(position: &str) -> f64 {
    serde_json::from_str::<Value>(DEFAULTS).expect("defaults.json")["offsets"][position].as_f64().unwrap_or(0.0)
}

// Objek digabung per kunci (seperti normalize() di lib/config.js); nilai lain (termasuk array) diganti.
fn merge(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (key, value) in o {
                match b.get_mut(key) {
                    Some(slot) if slot.is_object() && value.is_object() => merge(slot, value),
                    _ => {
                        b.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (slot, value) => *slot = value.clone(),
    }
}

pub fn normalize(raw: &Value) -> Value {
    let mut config = defaults();
    merge(&mut config, raw);
    if config["island"] != json!("pill") {
        config["island"] = json!("auto");
    }
    config["panelPinned"] = json!(config["panelPinned"] == json!(true));
    config
}

pub fn read() -> Value {
    let raw = std::fs::read_to_string(file())
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(|| json!({}));
    normalize(&raw)
}

pub fn write(config: &Value) {
    let path = file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(config) {
        let _ = std::fs::write(path, text + "\n");
    }
}
