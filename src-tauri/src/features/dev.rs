// Server lokal & Git. main.js: Dev; lib/devwatch.js.
// Server diperiksa tiap 30 dtk, Git tiap 20 dtk (juga saat config berubah dan tombol Periksa). Hasil dikirim
// sebagai kapsul:dev { services, projects, checkedAt }; server yang baru mati memunculkan kartu.

mod watch;

use super::Feature;
use crate::core;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::AppHandle;

pub struct Dev;

struct State {
    services: Vec<Value>,
    projects: Vec<Value>,
    checked_at: Value,
    // nama layanan → status terakhir (untuk deteksi "baru mati")
    last_status: HashMap<String, String>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State { services: vec![], projects: vec![], checked_at: Value::Null, last_status: HashMap::new() }))
}

impl Feature for Dev {
    fn name(&self) -> &'static str {
        "dev"
    }

    fn start(&self, app: &AppHandle) {
        every(app, 30, poll_services);
        every(app, 20, poll_git);
    }

    fn ready(&self, app: &AppHandle) {
        core::emit(app, "kapsul:dev", payload());
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            "kapsul:dev-open" => open(app, &core::arg_str(args, 0), core::arg_num(args, 1)),
            "kapsul:dev-refresh" => refresh(app),
            _ => return false,
        }
        true
    }

    fn config_changed(&self, app: &AppHandle) {
        refresh(app);
    }
}

// Langsung sekali, lalu berulang tiap `seconds` detik di thread sendiri.
fn every(app: &AppHandle, seconds: u64, poll: fn(&AppHandle)) {
    let app = app.clone();
    std::thread::spawn(move || loop {
        poll(&app);
        std::thread::sleep(Duration::from_secs(seconds));
    });
}

// Pemeriksaan bisa sampai 8 dtk: jangan di thread utama.
fn refresh(app: &AppHandle) {
    for poll in [poll_services as fn(&AppHandle), poll_git] {
        let app = app.clone();
        std::thread::spawn(move || poll(&app));
    }
}

fn payload() -> Value {
    let st = state().lock().unwrap();
    json!({ "services": st.services, "projects": st.projects, "checkedAt": st.checked_at })
}

fn config_list(app: &AppHandle, key: &str) -> Vec<Value> {
    core::config(app)["dev"][key].as_array().cloned().unwrap_or_default()
}

fn poll_services(app: &AppHandle) {
    let config = core::config(app);
    let services = config["dev"]["services"].as_array().cloned().unwrap_or_default();
    let alerts = config["dev"]["alerts"] == json!(true);
    // Semua server diperiksa bersamaan (seperti Promise.all).
    let checks: Vec<_> = services
        .iter()
        .cloned()
        .map(|s| std::thread::spawn(move || watch::check_service(&s)))
        .collect();
    let results: Vec<Value> = checks.into_iter().map(|h| h.join().unwrap_or_else(|_| json!({ "status": "down", "detail": "Error" }))).collect();

    let mut peeks = vec![];
    {
        let mut st = state().lock().unwrap();
        st.services = services
            .iter()
            .zip(results)
            .map(|(s, result)| {
                let mut entry = json!({ "name": s["name"], "type": s["type"], "target": s["target"] });
                if let (Some(entry), Some(result)) = (entry.as_object_mut(), result.as_object()) {
                    entry.extend(result.clone());
                }
                entry
            })
            .collect();
        st.checked_at = json!(core::now_ms());

        for s in st.services.clone() {
            let name = match &s["name"] {
                Value::String(n) => n.clone(),
                other => other.to_string(),
            };
            let status = s["status"].as_str().unwrap_or("").to_string();
            let before = st.last_status.insert(name.clone(), status.clone());
            // Hanya saat berubah dari hidup → mati (bukan saat Zenopod baru menyala).
            if before.as_deref() == Some("up") && status == "down" && alerts {
                peeks.push(json!({
                    "kind": "dev",
                    "mood": "surprised",
                    "app": "Server lokal",
                    "title": format!("{name} mati"),
                    "sound": "uhoh",
                    "body": s["target"],
                    "seconds": 8,
                }));
            }
        }
    }
    for peek in peeks {
        core::show_peek(app, peek);
    }
    core::emit(app, "kapsul:dev", payload());
}

fn poll_git(app: &AppHandle) {
    let dirs = config_list(app, "projects");
    let checks: Vec<_> = dirs
        .into_iter()
        .map(|dir| {
            std::thread::spawn(move || {
                let path = dir.as_str().unwrap_or("").to_string();
                let mut entry = json!({ "dir": dir, "name": watch::project_name(&path) });
                if let (Some(entry), Some(status)) = (entry.as_object_mut(), watch::git_status(&path).as_object()) {
                    entry.extend(status.clone());
                }
                entry
            })
        })
        .collect();
    let projects: Vec<Value> = checks.into_iter().filter_map(|h| h.join().ok()).collect();
    state().lock().unwrap().projects = projects;
    core::emit(app, "kapsul:dev", payload());
}

fn vscode() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
    local.join("Programs").join("Microsoft VS Code").join("Code.exe")
}

// Buka alamat / folder dengan aplikasi bawaan Windows (padanan shell.openExternal / shell.openPath).
fn shell_open(target: &str) {
    if let Err(e) = Command::new("explorer.exe").arg(target).spawn() {
        eprintln!("[zenopod] tidak bisa membuka {target}: {e}");
    }
}

fn open(app: &AppHandle, kind: &str, index: f64) {
    let pick = |key: &str| {
        if index.is_finite() && index >= 0.0 && index.fract() == 0.0 {
            config_list(app, key).get(index as usize).cloned()
        } else {
            None
        }
    };
    match kind {
        "service" => {
            if let Some(s) = pick("services").filter(|s| s["type"] == "http") {
                if let Some(target) = s["target"].as_str() {
                    shell_open(target);
                }
            }
        }
        "project" => {
            let Some(dir) = pick("projects").and_then(|d| d.as_str().map(str::to_string)).filter(|d| !d.is_empty()) else { return };
            // Buka dengan VS Code kalau ada; kalau tidak, buka foldernya di Explorer.
            let code = vscode();
            if !code.exists() || Command::new(&code).arg(&dir).spawn().is_err() {
                shell_open(&dir);
            }
        }
        _ => {}
    }
    core::set_expanded(app, false, false, false);
}
