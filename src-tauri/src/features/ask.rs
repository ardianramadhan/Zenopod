// Perintah cepat (kotak cari: kalkulator & timer) dan daya. main.js: quickQuery, Daya; lib/calc.js.
// Kontrol cepat (kapsul:quick-set, kapsul:quick-state) sudah ditangani ipc.rs / bridge.rs.

pub mod calc;
pub mod indo;

use super::{voice, Feature};
use crate::core::{self, arg_str};
use regex::Regex;
use serde_json::{json, Value};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::LazyLock;
use tauri::AppHandle;

pub struct Ask;

impl Feature for Ask {
    fn name(&self) -> &'static str {
        "ask"
    }

    fn send(&self, _app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            // Dari lembar Daya di panel (sudah ada hitung mundur konfirmasi di tampilan).
            "kapsul:power" => {
                let action = arg_str(args, 0);
                if label(&action).is_some() {
                    run(&action);
                }
                true
            }
            _ => false,
        }
    }

    fn invoke(&self, _app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        match channel {
            "kapsul:quick" => Some(quick_query(&arg_str(args, 0))),
            _ => None,
        }
    }

    fn peek_action(&self, _app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "power" {
            return None;
        }
        if action == "confirm" {
            if let Some(what) = peek["ref"].as_str().filter(|a| label(a).is_some()) {
                run(what);
            }
        }
        Some(false)
    }
}

// Kotak cari: "= 250.000*12" → hasil; "timer 10" → tawaran timer.
pub fn quick_query(query: &str) -> Value {
    static TIMER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:timer|tmr)\s+(.+)$").unwrap());
    let q = query.trim();
    if let Some(m) = TIMER.captures(q) {
        return match calc::parse_duration(&m[1]) {
            Some(ms) => json!({ "kind": "timer", "ms": ms, "label": format!("Timer {}", calc::duration_label(ms)) }),
            None => Value::Null,
        };
    }
    if calc::looks_like_math(q) {
        return match calc::evaluate(q.strip_prefix('=').unwrap_or(q)) {
            Some(value) => json!({ "kind": "math", "value": value, "text": calc::format(value) }),
            None => Value::Null,
        };
    }
    Value::Null
}

// ---------- Daya: kunci, tidur, mulai ulang, matikan, keluar akun ----------
// Tanpa /f: aplikasi yang punya pekerjaan belum disimpan tetap bisa menahan/menanyakan.

fn label(action: &str) -> Option<&'static str> {
    Some(match action {
        "lock" => "Kunci layar",
        "sleep" => "Tidur",
        "restart" => "Mulai ulang",
        "shutdown" => "Matikan",
        "signout" => "Keluar akun",
        _ => return None,
    })
}

fn needs_confirm(action: &str) -> bool {
    matches!(action, "restart" | "shutdown" | "signout")
}

// Jalankan aksi daya sekarang (tanpa konfirmasi).
fn run(action: &str) {
    eprintln!("[zenopod] power {action}");
    let shutdown = |args: &[&str]| {
        if let Err(error) = Command::new("shutdown.exe").args(args).creation_flags(0x0800_0000).spawn() {
            eprintln!("[zenopod] power {action}: {error}");
        }
    };
    match action {
        "lock" => unsafe {
            if let Err(error) = windows::Win32::System::Shutdown::LockWorkStation() {
                eprintln!("[zenopod] power lock: {error}");
            }
        },
        // SetSuspendState(hibernate = false) = tidur, seperti Application.SetSuspendState('Suspend').
        // Memblokir sampai laptop bangun lagi, jadi di thread sendiri.
        "sleep" => {
            std::thread::spawn(|| unsafe {
                let _ = windows::Win32::System::Power::SetSuspendState(false, false, false);
            });
        }
        "restart" => shutdown(&["/r", "/t", "0"]),
        "shutdown" => shutdown(&["/s", "/t", "0"]),
        "signout" => shutdown(&["/l"]),
        _ => {}
    }
}

// action: lock | sleep | restart | shutdown | signout (yang berbahaya minta konfirmasi lewat kartu).
// Fungsi lintas fitur (tray, dll.), belum tentu dipanggil di setiap tahap port.
#[allow(dead_code)]
pub fn power(app: &AppHandle, action: &str) {
    ask_power(app, action, "");
}

// Dari suara: kunci/tidur langsung; mulai ulang/matikan/keluar akun lewat kartu konfirmasi.
pub fn ask_power(app: &AppHandle, action: &str, heard: &str) {
    let Some(name) = label(action) else { return };
    if !needs_confirm(action) {
        voice::reply(app, heard, if action == "lock" { "Mengunci layar." } else { "Selamat istirahat, laptop." }, "sleep");
        let action = action.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            run(&action);
        });
        return;
    }
    core::show_peek(
        app,
        json!({
            "kind": "power",
            "mood": "cry",
            "sound": "uhoh",
            "app": if heard.is_empty() { "Daya".to_string() } else { format!("Kamu: “{heard}”") },
            "title": format!("{name} sekarang?"),
            "body": "Simpan pekerjaanmu dulu ya.",
            "sticky": true,
            "ref": action,
            "actions": [
                { "id": "cancel", "label": "Batal" },
                { "id": "confirm", "label": name, "primary": true },
            ],
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kotak_cari_hitung_dan_timer() {
        assert_eq!(quick_query("= 250.000*12"), json!({ "kind": "math", "value": 3_000_000.0, "text": "3.000.000" }));
        assert_eq!(quick_query("timer 10"), json!({ "kind": "timer", "ms": 600_000, "label": "Timer 10 menit" }));
        assert_eq!(quick_query("TMR 1 jam 30 menit")["ms"], 5_400_000);
        assert_eq!(quick_query("timer nanti"), Value::Null);
        assert_eq!(quick_query("=2+"), Value::Null);
        assert_eq!(quick_query("spotify"), Value::Null);
    }

    #[test]
    fn label_daya() {
        assert_eq!(label("shutdown"), Some("Matikan"));
        assert_eq!(label("format"), None);
        assert!(needs_confirm("restart") && !needs_confirm("lock"));
    }
}
