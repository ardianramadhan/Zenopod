// Satu pintu untuk semua pesan dari renderer (renderer/tauri-bridge.js): ipc_send = ipcRenderer.send,
// ipc_invoke = ipcRenderer.invoke. Kanal inti island ditangani di sini; sisanya diteruskan ke modul fitur
// (src/features). Kanal yang belum dimiliki siapa pun dicatat.

use crate::core::{arg_bool, arg_num, arg_str};
use crate::{bridge, config, core, features, island, Core};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

#[tauri::command]
pub fn ipc_send(app: AppHandle, channel: String, args: Vec<Value>) {
    if core_send(&app, &channel, &args) || features::send(&app, &channel, &args) {
        return;
    }
    eprintln!("[zenopod] kanal belum di-port: {channel}");
}

#[tauri::command]
pub async fn ipc_invoke(app: AppHandle, channel: String, args: Vec<Value>) -> Result<Value, String> {
    // Di thread latar: banyak invoke memblokir (HTTP, WinRT, berkas).
    let result = tauri::async_runtime::spawn_blocking(move || match features::invoke(&app, &channel, &args) {
        Some(value) => value,
        None => {
            eprintln!("[zenopod] invoke belum di-port: {channel}");
            Value::Null
        }
    })
    .await;
    result.map_err(|e| e.to_string())
}

fn core_send(app: &AppHandle, channel: &str, args: &[Value]) -> bool {
    let core = app.state::<Core>();
    match channel {
        "kapsul:ready" => on_ready(app),
        "kapsul:expand" => island::set_expanded(app, arg_bool(args, 0), arg_bool(args, 1), true),
        "kapsul:detail" => {
            let expanded = {
                let mut ui = core.ui.lock().unwrap();
                ui.detail = arg_bool(args, 0);
                ui.expanded
            };
            if expanded {
                island::resize(app);
            }
        }
        // Kapsul lirik: lebar mengikuti panjang baris lirik (lihat island::set_pill_width).
        "kapsul:pill-width" => {
            if island::set_pill_width(arg_num(args, 0)) && !core.ui.lock().unwrap().expanded {
                island::resize(app);
            }
        }
        "kapsul:pin" => {
            let pinned = arg_bool(args, 0);
            core::save_config(app, json!({ "panelPinned": pinned }));
            island::emit(app, "kapsul:pinned", json!(pinned));
            if pinned {
                island::set_expanded(app, true, false, false);
            }
        }
        "kapsul:position" => {
            let position = arg_str(args, 0);
            if ["top-left", "top-center", "top-right"].contains(&position.as_str()) {
                core::save_config(app, json!({ "position": position, "offsetX": config::default_offset(&position) }));
            }
        }
        "kapsul:drag-start" => island::drag_start(app),
        "kapsul:drag-move" => island::drag_move(app, arg_num(args, 0), arg_num(args, 1)),
        "kapsul:drag-end" => island::drag_end(app),
        "kapsul:media" => {
            let cmd = arg_str(args, 0);
            if ["toggle", "next", "prev", "refresh"].contains(&cmd.as_str()) {
                bridge::command(app, &cmd);
            }
        }
        "kapsul:seek" => {
            let ms = arg_num(args, 0);
            let media = core.bridge.lock().unwrap().media.clone();
            let duration = media["duration"].as_f64().unwrap_or(0.0);
            if media["title"].is_string() && ms >= 0.0 && (duration == 0.0 || ms <= duration) {
                bridge::command(app, &format!("seek {}", ms.round()));
            }
        }
        "kapsul:quick-set" => {
            let what = arg_str(args, 0);
            if ["volume", "mute", "micmute", "brightness", "wifi", "bluetooth"].contains(&what.as_str()) {
                let value: String = arg_str(args, 1).split_whitespace().collect();
                bridge::command(app, &format!("quick {what} {value}"));
            }
        }
        "kapsul:notif-open" => bridge::open_notification(app, arg_num(args, 0) as i64),
        "kapsul:notif-dismiss" => bridge::command(app, &format!("dismiss {}", arg_num(args, 0) as i64)),
        "kapsul:notif-clear" => bridge::command(app, "clear"),
        "kapsul:peek-action" => peek_action(app, &arg_str(args, 0), &arg_str(args, 1)),
        "kapsul:peek-click" => {
            if let Some(peek) = island::current_peek(app).filter(|p| p["id"] == json!(arg_str(args, 0))) {
                if peek["kind"] == "notification" || peek["kind"] == "drive" {
                    peek_action(app, &arg_str(args, 0), "open");
                } else if peek["sticky"] != json!(true) {
                    island::end_peek(app);
                }
            }
        }
        _ => return false,
    }
    true
}

// Tombol di kartu peek: notifikasi diurus di sini, jenis lain oleh fitur pemiliknya.
fn peek_action(app: &AppHandle, id: &str, action: &str) {
    let Some(peek) = island::current_peek(app).filter(|p| p["id"] == json!(id)) else { return };
    if peek["kind"] == "notification" {
        if action == "open" {
            if let Some(id) = peek["ref"].as_i64() {
                bridge::open_notification(app, id);
            }
        }
        island::end_peek(app);
        return;
    }
    if features::peek_action(app, &peek, action) != Some(true) {
        island::end_peek(app);
    }
}

fn on_ready(app: &AppHandle) {
    let core = app.state::<Core>();
    island::emit(app, "kapsul:state", island::public_state(app));
    let (media, quick) = {
        let bridge = core.bridge.lock().unwrap();
        (bridge.media.clone(), bridge.quick.clone())
    };
    island::emit(app, "kapsul:media", media);
    if let Some(quick) = quick {
        island::emit(app, "kapsul:quick-state", quick);
    }
    bridge::send_notifications(app);
    features::ready(app);
    if let Some(peek) = island::current_peek(app) {
        island::emit(app, "kapsul:peek", peek);
    }
}
