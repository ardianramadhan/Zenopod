// Jendela Pengaturan: settings:get / save dan kanal settings:* umum. main.js: Jendela Pengaturan.
// Juga: shortcut global island (config.shortcut, didaftar ulang saat config berubah), jalankan saat
// Windows mulai (Run key yang sama dengan versi Electron), perkenalan pertama.
// Kanal settings:* milik fitur lain (hooks, chat-*, calendar-*, voice-*, search-city, ...) ada di modulnya.

use super::Feature;
use crate::core::{self, arg_bool, arg_str};
use serde_json::{json, Map, Value};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub struct Settings;

// Shortcut island yang sedang terdaftar (None = gagal / dipakai aplikasi lain).
static SHORTCUT: Mutex<Option<String>> = Mutex::new(None);

impl Feature for Settings {
    fn name(&self) -> &'static str {
        "settings"
    }

    fn start(&self, app: &AppHandle) {
        // Perkenalan pertama (buka Pengaturan 'intro') diurus modul greet.
        register_shortcut(app);
    }

    fn config_changed(&self, app: &AppHandle) {
        register_shortcut(app);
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
            "settings:autostart" => {
                set_autostart(app, arg_bool(args, 0));
                Some(json!(autostart_enabled()))
            }
            "settings:preview" => {
                preview(app, &arg_str(args, 0));
                Some(json!(true))
            }
            "settings:pick-folder" => Some(pick_folder(app).map(Value::String).unwrap_or(Value::Null)),
            _ => None,
        }
    }

    fn settings_state(&self, _app: &AppHandle, state: &mut Map<String, Value>) {
        state.insert("autostart".into(), json!(autostart_enabled()));
    }
}

// Simpan dari Pengaturan: posisi baru tanpa jarak = jarak bawaan posisi itu.
fn save(app: &AppHandle, mut patch: Value) {
    let config = core::config(app);
    let first_intro = config["user"]["name"].as_str().unwrap_or("").is_empty()
        && patch["user"]["name"].as_str().is_some_and(|n| !n.is_empty());
    if let Some(position) = patch["position"].as_str().map(str::to_string) {
        if patch.get("offsetX").is_none() && config["position"] != json!(position) {
            patch["offsetX"] = json!(crate::config::default_offset(&position));
        }
    }
    core::save_config(app, patch);
    // Baru saja berkenalan: langsung disapa dengan nama.
    if first_intro {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(600));
            crate::features::greet::greet(&app);
        });
    }
}

// Tombol "Coba" di Pengaturan.
fn preview(app: &AppHandle, kind: &str) {
    match kind {
        "greeting" => crate::features::greet::greet(app),
        // Ringkasan harian & laporan mingguan milik modul stats (belum ada fungsi lintas fiturnya).
        "summary" | "weekly" => eprintln!("[zenopod] pratinjau {kind} belum tersedia"),
        _ => {}
    }
}

fn pick_folder(app: &AppHandle) -> Option<String> {
    let owner = app.get_webview_window("settings").and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize).unwrap_or(0);
    crate::features::apps::shell::pick_folder(owner, "Pilih folder project").map(|p| p.replace('\\', "/"))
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
    // Bagian awal lewat ?section= (dibaca settings.js dari location.search). URL aplikasi Tauri tidak
    // menerima query di path, jadi query dipasang skrip awal sebelum settings.js jalan.
    let section: String = section.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let script = if section.is_empty() { String::new() } else { format!("history.replaceState(null, '', '?section={section}');") };
    // Membuat jendela WebView2 dari thread utama di dalam command sinkron bisa macet di Windows: pakai thread lain.
    let handle = app.clone();
    std::thread::spawn(move || {
        let built = WebviewWindowBuilder::new(&handle, "settings", WebviewUrl::App("settings.html".into()))
            .title("Pengaturan Zenopod")
            .inner_size(860.0, 620.0)
            .min_inner_size(720.0, 520.0)
            .background_color(tauri::window::Color(11, 11, 13, 255))
            .additional_browser_args(&crate::browser_args())
            .initialization_script(&script)
            .build();
        if let Err(e) = built {
            eprintln!("[zenopod] jendela Pengaturan gagal dibuka: {e}");
        }
    });
    core::set_expanded(app, false, false, false);
}

// ---------- Shortcut island ----------

// Shortcut island yang terdaftar (untuk label tray). None = belum / gagal didaftarkan.
pub fn island_shortcut() -> Option<String> {
    SHORTCUT.lock().unwrap().clone()
}

// Seperti registerShortcut() main.js: hanya bila config.shortcut berubah (atau sebelumnya gagal).
fn register_shortcut(app: &AppHandle) {
    let wanted = core::config(app)["shortcut"].as_str().unwrap_or("").to_string();
    let mut current = SHORTCUT.lock().unwrap();
    if current.as_deref() == Some(wanted.as_str()) {
        return;
    }
    let gs = app.global_shortcut();
    if let Some(old) = current.take() {
        let _ = gs.unregister(old.as_str());
    }
    if wanted.is_empty() {
        return;
    }
    let result = gs.on_shortcut(wanted.as_str(), |app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            core::set_expanded(app, !core::island_expanded(app), true, true);
        }
    });
    match result {
        Ok(()) => *current = Some(wanted),
        // Sudah didaftarkan di setup lib.rs (sebelum modul ini dipakai): anggap milik kita.
        Err(_) if gs.is_registered(wanted.as_str()) => *current = Some(wanted),
        Err(e) => eprintln!("[zenopod] shortcut {wanted} tidak bisa didaftarkan: {e}"),
    }
}

// ---------- Jalankan saat Windows mulai ----------
// Sama dengan app.setLoginItemSettings Electron: nilai bernama AppUserModelId ('local.kapsul') di Run,
// isinya path exe berkutip; versi Tauri menimpa entri versi Electron (bukan dua-duanya jalan).

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVED_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
const RUN_NAME: &str = "local.kapsul";

fn run_command() -> Option<String> {
    std::env::current_exe().ok().map(|exe| format!("\"{}\"", exe.display()))
}

pub fn autostart_enabled() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let Ok(run) = hkcu.open_subkey(RUN_KEY) else { return false };
    let Ok(value) = run.get_value::<String, _>(RUN_NAME) else { return false };
    run_command().is_some_and(|cmd| cmd.eq_ignore_ascii_case(value.trim()))
}

pub fn set_autostart(app: &AppHandle, enabled: bool) {
    use winreg::enums::{RegType, HKEY_CURRENT_USER};
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let result = (|| -> std::io::Result<()> {
        let (run, _) = hkcu.create_subkey(RUN_KEY)?;
        if enabled {
            let cmd = run_command().ok_or_else(|| std::io::Error::other("path exe tidak diketahui"))?;
            run.set_value(RUN_NAME, &cmd)?;
            // Dimatikan lewat Task Manager sebelumnya = tetap tidak jalan; tandai aktif lagi.
            if let Ok((approved, _)) = hkcu.create_subkey(APPROVED_KEY) {
                let mut bytes = vec![0u8; 12];
                bytes[0] = 2;
                let _ = approved.set_raw_value(RUN_NAME, &winreg::RegValue { bytes, vtype: RegType::REG_BINARY });
            }
        } else {
            let _ = run.delete_value(RUN_NAME);
            if let Ok(approved) = hkcu.open_subkey_with_flags(APPROVED_KEY, winreg::enums::KEY_ALL_ACCESS) {
                let _ = approved.delete_value(RUN_NAME);
            }
        }
        Ok(())
    })();
    if let Err(e) = result {
        eprintln!("[zenopod] autostart gagal diubah: {e}");
    }
    crate::features::tray::refresh(app);
}
