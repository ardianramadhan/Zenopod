// Sistem & internet: CPU, RAM, disk sistem, dan koneksi internet; kartu saat internet putus / tersambung lagi
// dan saat sumber daya hampir habis. main.js: Sistem & internet; lib/sysmon.js.
// Internet dicek ke alamat uji koneksi Windows (yang juga dipakai ikon jaringan di taskbar).

use super::Feature;
use crate::core;
use serde_json::{json, Map, Value};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use tauri::AppHandle;
use windows::core::HSTRING;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

const PROBE_URL: &str = "http://www.msftconnecttest.com/connecttest.txt";
const PROBE_TEXT: &str = "Microsoft Connect Test";
const POLL_SECONDS: u64 = 15;

#[derive(Default)]
struct State {
    // { cpu, memory, disk, online, ms, offlineSince } untuk island & Pengaturan.
    now: Value,
    last_cpu: Option<(u64, u64)>,
    warned_cpu: bool,
    warned_memory: bool,
    warned_disk: Option<String>,
    cpu_high_ticks: u32,
    probe_fails: u32,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(|| State {
        now: json!({ "cpu": null, "memory": null, "disk": null, "online": null, "ms": null, "offlineSince": null }),
        ..Default::default()
    }))
}

pub struct System;

impl Feature for System {
    fn name(&self) -> &'static str {
        "system"
    }

    fn start(&self, app: &AppHandle) {
        let app = app.clone();
        thread::spawn(move || loop {
            poll(&app);
            thread::sleep(Duration::from_secs(POLL_SECONDS));
        });
    }

    fn ready(&self, app: &AppHandle) {
        core::emit(app, "kapsul:system", with(|s| s.now.clone()));
    }

    fn settings_state(&self, _app: &AppHandle, state: &mut Map<String, Value>) {
        state.insert("systemNow".into(), with(|s| s.now.clone()));
    }
}

// ---------- Pengukuran (lib/sysmon.js) ----------

fn ticks(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}

// (idle, total) sejak komputer menyala; waktu kernel sudah termasuk idle.
fn cpu_times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

// Persen CPU sejak pengukuran sebelumnya (pengukuran pertama = None).
fn cpu_percent(before: Option<(u64, u64)>, now: Option<(u64, u64)>) -> Option<i64> {
    let ((idle0, total0), (idle1, total1)) = (before?, now?);
    if total1 <= total0 {
        return None;
    }
    let idle = idle1.saturating_sub(idle0) as f64 / (total1 - total0) as f64;
    Some((100.0 * (1.0 - idle)).round() as i64)
}

fn memory() -> Value {
    let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_err() || status.ullTotalPhys == 0 {
        return Value::Null;
    }
    let total = status.ullTotalPhys;
    let used = total.saturating_sub(status.ullAvailPhys);
    json!({ "percent": (used as f64 / total as f64 * 100.0).round() as i64, "used": used, "total": total })
}

// Disk sistem (C:): { drive: "C:", percent, free, total }.
fn disk() -> Value {
    let drive = std::env::var("SystemDrive").ok().filter(|d| d.len() == 2).unwrap_or_else(|| "C:".into());
    let (mut free, mut total) = (0u64, 0u64);
    let root = HSTRING::from(format!("{drive}\\"));
    if unsafe { GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None) }.is_err() || total == 0 {
        return Value::Null;
    }
    json!({ "drive": drive, "percent": ((total - free.min(total)) as f64 / total as f64 * 100.0).round() as i64, "free": free, "total": total })
}

// (online, ms): online=false juga saat Wi-Fi tersambung tapi internetnya mati / butuh login hotspot.
fn probe() -> (bool, Option<i64>) {
    let started = Instant::now();
    let result = ureq::get(PROBE_URL)
        .header("Cache-Control", "no-store")
        .config()
        .timeout_global(Some(Duration::from_secs(6)))
        .http_status_as_error(false)
        .build()
        .call();
    match result {
        Ok(mut res) => {
            let ok = res.status().is_success();
            let body = res.body_mut().read_to_string().unwrap_or_default();
            (ok && body.trim().starts_with(PROBE_TEXT), Some(started.elapsed().as_millis() as i64))
        }
        Err(_) => (false, None),
    }
}

// 12,3 GB / 840 MB
pub fn bytes(n: Option<f64>) -> String {
    let Some(n) = n else { return "–".into() };
    let gb = n / 1024f64.powi(3);
    if gb >= 1.0 {
        let text = if gb >= 100.0 { format!("{gb:.0}") } else { format!("{gb:.1}") };
        format!("{} GB", text.replace('.', ","))
    } else {
        format!("{} MB", (n / 1024f64.powi(2)).round())
    }
}

// ---------- Pemantauan ----------

fn peek(app: &AppHandle, mood: &str, title: &str, body: &str, sound: &str) {
    let name = core::config(app)["buddy"]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Zeno").to_string();
    core::show_peek(app, json!({ "kind": "system", "mood": mood, "sound": sound, "app": format!("{name} · Sistem"), "title": title, "body": body, "seconds": 9 }));
}

fn day_key() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn disk_name(disk: &Value) -> String {
    ["Disk", disk["drive"].as_str().unwrap_or("")].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ")
}

// Memblokir (uji internet ≤ 6 dtk): dipanggil dari thread latar.
fn poll(app: &AppHandle) {
    let now_times = cpu_times();
    let cpu = with(|s| cpu_percent(std::mem::replace(&mut s.last_cpu, now_times), now_times));
    let memory = memory();
    let disk = disk();
    let (reachable, ms) = probe();
    let config = core::config(app);
    let internet_alerts = config["system"]["internetAlerts"] == json!(true);
    let resource_alerts = config["system"]["resourceAlerts"] == json!(true);
    let mut peeks: Vec<(&str, String, String, &str)> = Vec::new();

    let state = with(|s| {
        let before = s.now["online"].as_bool();
        let mut online = s.now["online"].clone();
        let mut offline_since = s.now["offlineSince"].clone();
        // Dua kali gagal berturut-turut baru dianggap putus (satu kali bisa cuma lambat).
        if reachable {
            if before == Some(false) && internet_alerts {
                let since = offline_since.as_i64().unwrap_or_else(core::now_ms);
                let minutes = (((core::now_ms() - since) as f64) / 60_000.0).round().max(1.0) as i64;
                peeks.push(("laugh", "Internet tersambung lagi".into(), format!("Tadi putus sekitar {minutes} menit."), "success"));
            }
            s.probe_fails = 0;
            online = json!(true);
            offline_since = Value::Null;
        } else {
            s.probe_fails += 1;
            if s.probe_fails >= 2 && before != Some(false) {
                online = json!(false);
                offline_since = json!(core::now_ms() - 15_000);
                if before == Some(true) && internet_alerts {
                    peeks.push(("cry", "Internet putus".into(), "Aku kabari lagi kalau sudah tersambung.".into(), "uhoh"));
                }
            }
        }

        if resource_alerts {
            // CPU ≥ 90% selama ±1 menit, RAM ≥ 90%, disk sisa < 10% (sekali sehari).
            s.cpu_high_ticks = if cpu.is_some_and(|c| c >= 90) { s.cpu_high_ticks + 1 } else { 0 };
            if s.cpu_high_ticks >= 4 && !s.warned_cpu {
                s.warned_cpu = true;
                peeks.push(("stretch", format!("CPU sibuk {}%", cpu.unwrap_or(0)), "Laptop sedang kerja keras. Tutup aplikasi yang tidak dipakai ya.".into(), "uhoh"));
            }
            if cpu.is_some_and(|c| c < 70) {
                s.warned_cpu = false;
            }
            let percent = memory["percent"].as_i64().unwrap_or(0);
            if percent >= 90 && !s.warned_memory {
                s.warned_memory = true;
                let left = memory["total"].as_f64().unwrap_or(0.0) - memory["used"].as_f64().unwrap_or(0.0);
                peeks.push((
                    "stretch",
                    format!("RAM terpakai {percent}%"),
                    format!("Sisa {}. Tutup tab atau aplikasi yang berat ya.", bytes(Some(left))),
                    "uhoh",
                ));
            }
            if percent < 80 {
                s.warned_memory = false;
            }
            let today = day_key();
            if disk.is_object() && 100 - disk["percent"].as_i64().unwrap_or(0) < 10 && s.warned_disk.as_deref() != Some(today.as_str()) {
                s.warned_disk = Some(today);
                peeks.push((
                    "surprised",
                    format!("{} hampir penuh", disk_name(&disk)),
                    format!("Sisa {}. Kosongkan Downloads atau Recycle Bin ya.", bytes(disk["free"].as_f64())),
                    "uhoh",
                ));
            }
        }

        let cpu = cpu.map(|c| json!(c)).unwrap_or_else(|| s.now["cpu"].clone());
        s.now = json!({
            "cpu": cpu,
            "memory": memory,
            "disk": disk,
            "online": online,
            "ms": if reachable { json!(ms) } else { Value::Null },
            "offlineSince": offline_since,
        });
        s.now.clone()
    });
    for (mood, title, body, sound) in peeks {
        peek(app, mood, &title, &body, sound);
    }
    core::emit(app, "kapsul:system", state);
}

// Jawaban suara "cek internet" / "kondisi laptop" (untuk perintah suara).
#[allow(dead_code)]
pub fn system_text(what: &str) -> String {
    let s = with(|s| s.now.clone());
    if what == "internet" {
        return match s["online"].as_bool() {
            None => "Sebentar, aku cek dulu koneksinya.".into(),
            Some(true) => match s["ms"].as_i64().filter(|m| *m != 0) {
                Some(ms) => format!("Internet tersambung, waktu respons {ms} milidetik."),
                None => "Internet tersambung.".into(),
            },
            Some(false) => "Internet sedang putus.".into(),
        };
    }
    let mut parts = Vec::new();
    if let Some(cpu) = s["cpu"].as_i64() {
        parts.push(format!("CPU {cpu}%"));
    }
    if s["memory"].is_object() {
        parts.push(format!("RAM {}%", s["memory"]["percent"].as_i64().unwrap_or(0)));
    }
    if s["disk"].is_object() {
        let name = ["disk", s["disk"]["drive"].as_str().unwrap_or("")].iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" ");
        parts.push(format!("{name} sisa {}", bytes(s["disk"]["free"].as_f64())));
    }
    format!("{}.", parts.join(", "))
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ukuran_byte_mudah_dibaca() {
        assert_eq!(bytes(None), "–");
        assert_eq!(bytes(Some(840.0 * 1024.0 * 1024.0)), "840 MB");
        assert_eq!(bytes(Some(12.34 * 1024f64.powi(3))), "12,3 GB");
        assert_eq!(bytes(Some(250.0 * 1024f64.powi(3))), "250 GB");
    }

    #[test]
    fn persen_cpu_dari_dua_pengukuran() {
        assert_eq!(cpu_percent(None, Some((10, 100))), None);
        assert_eq!(cpu_percent(Some((0, 0)), Some((75, 100))), Some(25));
        assert_eq!(cpu_percent(Some((0, 100)), Some((0, 100))), None);
    }

    #[test]
    fn pengukuran_windows_berjalan() {
        assert!(memory()["total"].as_u64().unwrap_or(0) > 0);
        assert!(disk()["total"].as_u64().unwrap_or(0) > 0);
        assert!(cpu_times().is_some());
    }
}
