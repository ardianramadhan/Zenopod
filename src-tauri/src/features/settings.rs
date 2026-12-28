// Jendela Pengaturan: settings:get / save dan semua kanal settings:*. main.js: Jendela Pengaturan.
// SEBAGIAN: buka jendela, settings:get (inti + sumbangan fitur lewat Feature::settings_state), settings:save.
// Belum: hooks, autostart, preview, pick-folder, check-update, chat-*, calendar-*, voice-*, search-city, dll.

use super::Feature;
use crate::core::{self, arg_str};
use serde_json::{json, Map, Value};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

pub struct Settings;

impl Feature for Settings {
    fn name(&self) -> &'static str {
        "settings"
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            "kapsul:settings" => open(app, &arg_str(args, 0)),
            _ => return false,
        }
        true
    }

    fn invoke(&self, app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        match channel {
            "settings:get" => Some(state(app)),
            "settings:save" => {
                let patch = args.first().cloned().unwrap_or(Value::Null);
                save(app, patch);
                Some(state(app))
            }
            _ => None,
        }
    }
}

// Simpan dari Pengaturan: posisi baru tanpa jarak = jarak bawaan posisi itu.
fn save(app: &AppHandle, mut patch: Value) {
    let config = core::config(app);
    if let Some(position) = patch["position"].as_str().map(str::to_string) {
        if patch.get("offsetX").is_none() && config["position"] != json!(position) {
            patch["offsetX"] = json!(crate::config::default_offset(&position));
        }
    }
    core::save_config(app, patch);
}

// Keadaan untuk jendela Pengaturan: config + sumbangan tiap fitur (padanan settingsState()).
pub fn state(app: &AppHandle) -> Value {
    let mut state = Map::new();
    state.insert("config".into(), core::config(app));
    state.insert("appVersion".into(), json!(app.package_info().version.to_string()));
    state.insert("platform".into(), json!("win32"));
    crate::features::settings_state(app, &mut state);
    Value::Object(state)
}

pub fn open(app: &AppHandle, section: &str) {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.show();
        let _ = win.set_focus();
        if !section.is_empty() {
            let _ = win.emit("settings:section", section);
        }
        return;
    }
    let url = if section.is_empty() { "settings.html".to_string() } else { format!("settings.html?section={section}") };
    let _ = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App(url.into()))
        .title("Pengaturan Zenopod")
        .inner_size(860.0, 620.0)
        .min_inner_size(720.0, 520.0)
        .background_color(tauri::window::Color(11, 11, 13, 255))
        .additional_browser_args(&crate::browser_args())
        .build();
    core::set_expanded(app, false, false, false);
}
