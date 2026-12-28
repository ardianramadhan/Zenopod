// Pesan dari modul native (src/native, pengganti helper/ZenoBridge.exe): musik, notifikasi Windows, kontrol
// cepat, Caps/Num Lock, kecepatan internet, dll. Bentuk pesan & perintah sama dengan handleBridge() di main.js.

use crate::{island, native, Core};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::process::Command;
use tauri::{AppHandle, Manager};

#[derive(Default)]
pub struct Bridge {
    pub media: Value,
    pub quick: Option<Value>,
    access: Value,
    items: Vec<Value>,
    // None = belum ada daftar pertama (notifikasi lama tidak dianggap baru).
    known: Option<HashSet<i64>>,
    icons: HashMap<String, String>,
    locks: Option<(bool, bool)>,
}

pub fn start(app: AppHandle) {
    native::start(app);
}

// Perintah satu baris: toggle | next | prev | seek <ms> | dismiss <id> | clear | quick <apa> <nilai> | ...
pub fn command(_app: &AppHandle, command: &str) {
    native::command(command);
}

pub fn handle(app: &AppHandle, message: Value) {
    // Fitur juga menerima semua pesan (privacy, usb, bluetooth, foreground, presenting, voices, speech, ocr, meet, media, ...).
    crate::features::bridge(app, &message);
    let core = app.state::<Core>();
    match message["type"].as_str().unwrap_or("") {
        "media" => {
            core.bridge.lock().unwrap().media = message.clone();
            island::emit(app, "kapsul:media", message);
        }
        "icon" => {
            if let (Some(id), Some(data)) = (message["app"].as_str(), message["data"].as_str()) {
                core.bridge.lock().unwrap().icons.insert(id.to_string(), data.to_string());
            }
            send_notifications(app);
        }
        "notifications" => receive_notifications(app, &message),
        "quick" => {
            core.bridge.lock().unwrap().quick = Some(message.clone());
            island::emit(app, "kapsul:quick-state", message);
        }
        "typing" => island::emit(app, "kapsul:typing", json!(message["active"] == json!(true))),
        "locks" => {
            // Kondisi awal tidak diumumkan; hanya tombol yang baru saja ditekan.
            let now = (message["caps"] == json!(true), message["num"] == json!(true));
            let before = core.bridge.lock().unwrap().locks.replace(now);
            if let Some(before) = before {
                if now.0 != before.0 {
                    island::emit(app, "kapsul:locks", json!({ "key": "caps", "on": now.0 }));
                } else if now.1 != before.1 {
                    island::emit(app, "kapsul:locks", json!({ "key": "num", "on": now.1 }));
                }
            }
        }
        "net" => {
            if core.config.lock().unwrap()["live"]["netspeed"] == json!(true) {
                let n = |v: &Value| v.as_f64().unwrap_or(0.0).max(0.0);
                island::emit(app, "kapsul:net", json!({ "down": n(&message["down"]), "up": n(&message["up"]) }));
            }
        }
        _ => {}
    }
}

// ---------- Notifikasi Windows ----------

fn ignored(config: &Value, item: &Value) -> bool {
    let lower = |v: &Value| v.as_str().map(str::to_lowercase);
    config["notifications"]["ignore"].as_array().is_some_and(|list| {
        list.iter().filter_map(|n| n.as_str()).any(|name| {
            let needle = Some(name.to_lowercase());
            lower(&item["appName"]) == needle || lower(&item["app"]) == needle
        })
    })
}

pub fn send_notifications(app: &AppHandle) {
    let core = app.state::<Core>();
    let config = core.config.lock().unwrap().clone();
    let bridge = core.bridge.lock().unwrap();
    let mut items: Vec<Value> = bridge.items.iter().filter(|item| !ignored(&config, item)).cloned().collect();
    items.sort_by(|a, b| b["time"].as_f64().unwrap_or(0.0).total_cmp(&a["time"].as_f64().unwrap_or(0.0)));
    for item in &mut items {
        let icon = item["app"].as_str().and_then(|id| bridge.icons.get(id)).cloned();
        item["icon"] = json!(icon);
    }
    let payload = json!({ "access": bridge.access, "items": items });
    drop(bridge);
    island::emit(app, "kapsul:notifications", payload);
}

fn receive_notifications(app: &AppHandle, message: &Value) {
    let core = app.state::<Core>();
    let config = core.config.lock().unwrap().clone();
    let items = message["items"].as_array().cloned().unwrap_or_default();
    let fresh: Vec<Value> = {
        let mut bridge = core.bridge.lock().unwrap();
        bridge.access = message["access"].clone();
        let ids: HashSet<i64> = items.iter().filter_map(|i| i["id"].as_i64()).collect();
        let fresh = match &bridge.known {
            Some(known) => items
                .iter()
                .filter(|i| i["id"].as_i64().is_some_and(|id| !known.contains(&id)) && !ignored(&config, i))
                .cloned()
                .collect(),
            None => Vec::new(),
        };
        bridge.known = Some(ids);
        bridge.items = items.clone();
        fresh
    };
    remember_apps(app, &items);
    send_notifications(app);

    let expanded = core.ui.lock().unwrap().expanded;
    // Saat fokus, notifikasi tetap masuk daftar tapi kartunya ditahan.
    let muted = crate::features::focus::focusing() && config["focus"]["muteNotifications"] == json!(true);
    if fresh.is_empty() || config["notifications"]["peek"] != json!(true) || expanded || muted {
        return;
    }
    let newest = fresh
        .iter()
        .max_by(|a, b| a["time"].as_f64().unwrap_or(0.0).total_cmp(&b["time"].as_f64().unwrap_or(0.0)))
        .unwrap();
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let app_name = text(&newest["appName"]).unwrap_or_else(|| "Aplikasi".into());
    let icon = newest["app"].as_str().and_then(|id| core.bridge.lock().unwrap().icons.get(id).cloned());
    island::show_peek(
        app,
        json!({
            "kind": "notification",
            "mood": "surprised",
            "sound": "notif",
            "app": format!("{app_name} · baru saja"),
            "title": text(&newest["title"]).unwrap_or(app_name),
            "body": text(&newest["body"]).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" "),
            "icon": icon,
            "seconds": config["notifications"]["peekSeconds"].as_f64().filter(|s| *s > 0.0).unwrap_or(6.0),
            "ref": newest["id"],
        }),
    );
}

// Catat aplikasi yang pernah mengirim notifikasi, untuk pilihan di Pengaturan.
fn remember_apps(app: &AppHandle, items: &[Value]) {
    let config = crate::core::config(app);
    let mut seen = config["notifications"]["seen"].as_array().cloned().unwrap_or_default();
    let mut names: HashSet<String> = seen.iter().filter_map(|s| s["name"].as_str().map(str::to_string)).collect();
    let before = seen.len();
    for item in items {
        if let Some(name) = item["appName"].as_str().filter(|n| !n.is_empty()) {
            if names.insert(name.to_string()) {
                seen.push(json!({ "name": name, "app": item["app"] }));
            }
        }
    }
    if seen.len() != before {
        let mut notifications = config["notifications"].clone();
        notifications["seen"] = json!(seen);
        crate::core::write_config(app, json!({ "notifications": notifications }));
        crate::core::settings_changed(app);
    }
}

pub fn open_notification(app: &AppHandle, id: i64) {
    let item = {
        let core = app.state::<Core>();
        let bridge = core.bridge.lock().unwrap();
        bridge.items.iter().find(|n| n["id"].as_i64() == Some(id)).cloned()
    };
    let Some(item) = item else { return };
    if let Some(aumid) = item["app"].as_str().filter(|a| !a.is_empty()) {
        let _ = Command::new("explorer.exe").arg(format!("shell:AppsFolder\\{aumid}")).spawn();
    }
    command(app, &format!("dismiss {id}"));
    island::set_expanded(app, false, false, false);
}
