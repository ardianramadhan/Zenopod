// Fokus Pomodoro. main.js: Fokus (Pomodoro); lib/focus.js.
// Pomodoro: fokus → istirahat pendek, setiap N sesi fokus → istirahat panjang.
// state: { phase: 'focus'|'break'|'long'|null, running, endsAt, remaining, total, cycle, done }
//   running=false + phase terisi = dijeda / menunggu dimulai (remaining = sisa waktu).
//   total = lama penuh fase sekarang (termasuk tambahan waktu), untuk lingkaran progres.

use super::{stats, Feature};
use crate::core::{self, arg_num, arg_str};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use tauri::AppHandle;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusState {
    pub phase: Option<&'static str>,
    pub running: bool,
    pub ends_at: Option<i64>,
    pub remaining: i64,
    pub total: i64,
    pub cycle: i64,
    pub done: i64,
}

// Pengaturan config.focus.
#[derive(Clone, Debug)]
pub struct Settings {
    pub focus_minutes: f64,
    pub break_minutes: f64,
    pub long_break_minutes: f64,
    pub cycles: i64,
    pub auto_start_break: bool,
}

impl Settings {
    pub fn from_config(focus: &Value) -> Settings {
        let n = |k: &str, d: f64| focus[k].as_f64().unwrap_or(d);
        Settings {
            focus_minutes: n("focusMinutes", 25.0),
            break_minutes: n("breakMinutes", 5.0),
            long_break_minutes: n("longBreakMinutes", 15.0),
            cycles: focus["cycles"].as_f64().unwrap_or(4.0) as i64,
            auto_start_break: focus["autoStartBreak"] == json!(true),
        }
    }
}

// Fase yang selesai: lama yang benar-benar dijalani (dilewati di tengah = sebagian saja).
pub struct PhaseEnd {
    pub phase: &'static str,
    pub spent: i64,
}

pub struct Pomodoro {
    pub state: FocusState,
    focus_ms: Option<i64>, // lama fokus pilihan untuk putaran ini (None = dari pengaturan)
}

impl Pomodoro {
    pub const fn new() -> Pomodoro {
        Pomodoro {
            state: FocusState { phase: None, running: false, ends_at: None, remaining: 0, total: 0, cycle: 1, done: 0 },
            focus_ms: None,
        }
    }

    fn minutes(&self, phase: &str, s: &Settings) -> i64 {
        if let (Some(ms), "focus") = (self.focus_ms, phase) {
            return ms;
        }
        let minutes = match phase {
            "focus" => s.focus_minutes,
            "break" => s.break_minutes,
            _ => s.long_break_minutes,
        };
        (minutes * 60_000.0).round() as i64
    }

    // Mulai fase (default: fokus). Fase yang sedang dijeda dilanjutkan dari sisanya.
    // minutes: lama fokus pilihan, dipakai untuk semua sesi fokus sampai dihentikan.
    pub fn start(&mut self, phase: Option<&'static str>, minutes: Option<f64>, s: &Settings, now: i64) {
        if let (Some("focus"), Some(m)) = (phase, minutes.filter(|m| *m > 0.0)) {
            self.focus_ms = Some((m * 60_000.0).round() as i64);
        }
        let next = phase.or(self.state.phase).unwrap_or("focus");
        let resume = phase.is_none() && self.state.phase.is_some() && !self.state.running && self.state.remaining > 0;
        let duration = if resume { self.state.remaining } else { self.minutes(next, s) };
        let total = if resume { self.state.total.max(duration) } else { duration };
        self.state = FocusState { phase: Some(next), running: true, ends_at: Some(now + duration), remaining: duration, total, ..self.state };
    }

    // Tambah waktu ke fase yang sedang berjalan atau dijeda.
    pub fn extend(&mut self, ms: i64) {
        if self.state.phase.is_none() || ms <= 0 {
            return;
        }
        let st = &mut self.state;
        if st.running {
            st.ends_at = st.ends_at.map(|e| e + ms);
        } else {
            st.remaining += ms;
        }
        st.total += ms;
    }

    pub fn pause(&mut self, now: i64) {
        if !self.state.running {
            return;
        }
        let left = (self.state.ends_at.unwrap_or(now) - now).max(0);
        self.state = FocusState { running: false, remaining: left, ends_at: None, ..self.state };
    }

    pub fn stop(&mut self) {
        self.focus_ms = None;
        self.state = FocusState { phase: None, running: false, ends_at: None, remaining: 0, total: 0, cycle: 1, ..self.state };
    }

    pub fn skip(&mut self, s: &Settings, now: i64) -> Option<PhaseEnd> {
        self.state.phase.is_some().then(|| self.finish(s, now))
    }

    // Fase habis: tentukan fase berikutnya. Istirahat bisa langsung berjalan;
    // fokus berikutnya selalu menunggu kamu menekan Mulai.
    pub fn finish(&mut self, s: &Settings, now: i64) -> PhaseEnd {
        let FocusState { phase, cycle, done, .. } = self.state;
        let phase = phase.unwrap_or("focus");
        let left = if self.state.running { (self.state.ends_at.unwrap_or(now) - now).max(0) } else { self.state.remaining };
        let spent = (self.state.total - left).max(0);

        if phase == "focus" {
            let next = if s.cycles > 0 && cycle % s.cycles == 0 { "long" } else { "break" };
            let ms = self.minutes(next, s);
            self.state = FocusState { phase: Some(next), running: false, ends_at: None, remaining: ms, total: ms, done: done + 1, ..self.state };
            if s.auto_start_break {
                self.start(Some(next), None, s, now);
            }
        } else {
            let ms = self.minutes("focus", s);
            self.state = FocusState {
                phase: Some("focus"),
                running: false,
                ends_at: None,
                remaining: ms,
                total: ms,
                cycle: if phase == "long" { 1 } else { cycle + 1 },
                ..self.state
            };
        }
        PhaseEnd { phase, spent }
    }
}

impl Default for Pomodoro {
    fn default() -> Self {
        Self::new()
    }
}

// ---------- Keadaan global & efek samping ----------

static STATE: Mutex<Pomodoro> = Mutex::new(Pomodoro::new());
// Naik tiap kali jadwal berubah: thread penunggu yang usang tidak menyelesaikan fase.
static TIMER_GEN: AtomicU64 = AtomicU64::new(0);

fn settings(app: &AppHandle) -> Settings {
    Settings::from_config(&core::config(app)["focus"])
}

fn state_json() -> Value {
    serde_json::to_value(&STATE.lock().unwrap().state).unwrap_or(Value::Null)
}

// Kirim keadaan + atur ulang penunggu akhir fase.
fn changed(app: &AppHandle) {
    core::emit(app, "kapsul:focus", state_json());
    let gen = TIMER_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let ends_at = {
        let st = STATE.lock().unwrap();
        st.state.running.then_some(st.state.ends_at).flatten()
    };
    let Some(ends_at) = ends_at else { return };
    let app = app.clone();
    thread::spawn(move || {
        let wait = (ends_at - core::now_ms()).max(0) as u64;
        thread::sleep(Duration::from_millis(wait));
        if TIMER_GEN.load(Ordering::Relaxed) != gen {
            return;
        }
        let s = settings(&app);
        let end = {
            let mut st = STATE.lock().unwrap();
            if !st.state.running {
                return;
            }
            st.finish(&s, core::now_ms())
        };
        changed(&app);
        phase_end(&app, end);
    });
}

fn phase_end(app: &AppHandle, end: PhaseEnd) {
    let config = core::config(app);
    let f = &config["focus"];
    let name = stats::buddy(app, "Zenopod");
    let state = STATE.lock().unwrap().state.clone();
    if end.phase == "focus" {
        stats::add(app, "focus");
        if end.spent > 0 {
            stats::add_by(app, "focusMs", end.spent as f64);
        }
        let long = state.phase == Some("long");
        let minutes = if long { &f["longBreakMinutes"] } else { &f["breakMinutes"] };
        let mut peek = json!({
            "kind": "focus",
            "mood": "stretch",
            "app": format!("{name} · Fokus {} selesai", state.done),
            "title": if long { format!("Kerja bagus! Istirahat panjang {minutes} menit") } else { format!("Waktunya istirahat {minutes} menit") },
            "body": "Berdiri, regangkan badan, dan minum air dulu.",
            "sound": "chime",
            "seconds": 10,
        });
        if f["autoStartBreak"] != json!(true) {
            peek["sticky"] = json!(true);
            peek["actions"] = json!([{ "id": "later", "label": "Nanti" }, { "id": "break", "label": "Mulai istirahat", "primary": true }]);
        }
        core::show_peek(app, peek);
    } else {
        core::show_peek(
            app,
            json!({
                "kind": "focus",
                "mood": "happy",
                "app": format!("{name} · Istirahat selesai"),
                "title": "Siap fokus lagi?",
                "body": format!("{} menit berikutnya, semangat!", f["focusMinutes"]),
                "sound": "wake",
                "sticky": true,
                "actions": [{ "id": "later", "label": "Nanti" }, { "id": "start", "label": "Mulai fokus", "primary": true }],
            }),
        );
    }
}

// Sedang sesi fokus (bukan istirahat).
pub fn focusing() -> bool {
    let st = STATE.lock().unwrap();
    st.state.phase == Some("focus") && st.state.running
}

// Keadaan Pomodoro saat ini (sama dengan isi event kapsul:focus).
#[allow(dead_code)] // untuk fitur lain (chat/suara)
pub fn state() -> Value {
    state_json()
}

// action: sama dengan kanal kapsul:focus (start, focus, extend, pause, stop, skip); minutes opsional.
pub fn command(app: &AppHandle, action: &str, minutes: Option<f64>) {
    let s = settings(app);
    let now = core::now_ms();
    let end = {
        let mut st = STATE.lock().unwrap();
        match action {
            "start" => st.start(None, None, &s, now),
            "focus" => st.start(Some("focus"), minutes, &s, now),
            "extend" => st.extend((minutes.filter(|m| *m > 0.0).unwrap_or(5.0) * 60_000.0).round() as i64),
            "pause" => st.pause(now),
            "stop" => st.stop(),
            "skip" => {}
            _ => return,
        }
        if action == "skip" {
            st.skip(&s, now)
        } else {
            None
        }
    };
    changed(app);
    if let Some(end) = end {
        phase_end(app, end);
    }
}

pub struct Focus;

impl Feature for Focus {
    fn name(&self) -> &'static str {
        "focus"
    }

    fn ready(&self, app: &AppHandle) {
        core::emit(app, "kapsul:focus", state_json());
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        if channel != "kapsul:focus" {
            return false;
        }
        // Number(minutes) || undefined
        let minutes = Some(arg_num(args, 1)).filter(|m| m.is_finite() && *m != 0.0);
        command(app, &arg_str(args, 0), minutes);
        true
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "focus" {
            return None;
        }
        match action {
            "start" => command(app, "focus", None),
            "break" => command(app, "start", None),
            _ => {}
        }
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings { focus_minutes: 25.0, break_minutes: 5.0, long_break_minutes: 15.0, cycles: 4, auto_start_break: false }
    }

    #[test]
    fn lama_fokus_pilihan_dipakai_sampai_dihentikan() {
        let s = settings();
        let mut f = Pomodoro::new();
        f.start(Some("focus"), Some(45.0), &s, 0);
        assert_eq!(f.state.total, 45 * 60_000);
        f.finish(&s, 0); // → istirahat
        f.finish(&s, 0); // → fokus berikutnya, menunggu
        assert_eq!(f.state.phase, Some("focus"));
        assert_eq!(f.state.remaining, 45 * 60_000);
        f.stop();
        f.start(Some("focus"), None, &s, 0);
        assert_eq!(f.state.total, 25 * 60_000);
    }

    #[test]
    fn tambah_waktu_saat_berjalan_dan_dijeda() {
        let s = settings();
        let mut f = Pomodoro::new();
        f.start(Some("focus"), None, &s, 1_000);
        let ends_at = f.state.ends_at.unwrap();
        f.extend(5 * 60_000);
        assert_eq!(f.state.ends_at, Some(ends_at + 5 * 60_000));
        assert_eq!(f.state.total, 30 * 60_000);
        f.pause(2_000);
        let left = f.state.remaining;
        f.extend(60_000);
        assert_eq!(f.state.remaining, left + 60_000);
        assert_eq!(f.state.total, 31 * 60_000);
        // Dilanjutkan: total tetap termasuk tambahan.
        f.start(None, None, &s, 3_000);
        assert_eq!(f.state.total, 31 * 60_000);
        f.stop();
        f.extend(60_000); // tanpa fase: diabaikan
        assert_eq!(f.state.phase, None);
    }

    #[test]
    fn lama_fokus_dijalani_dilaporkan() {
        let s = settings();
        let mut f = Pomodoro::new();
        f.start(Some("focus"), None, &s, 0);
        f.state.ends_at = Some(15 * 60_000); // tersisa 15 dari 25 menit
        let end = f.skip(&s, 0).unwrap();
        assert_eq!(end.phase, "focus");
        assert_eq!(end.spent, 10 * 60_000);
    }

    #[test]
    fn istirahat_panjang_tiap_n_sesi() {
        let s = Settings { auto_start_break: true, ..settings() };
        let mut f = Pomodoro::new();
        for _ in 0..3 {
            f.start(Some("focus"), None, &s, 0);
            f.finish(&s, 0);
            assert_eq!(f.state.phase, Some("break"));
            assert!(f.state.running);
            f.finish(&s, 0);
        }
        f.start(Some("focus"), None, &s, 0);
        f.finish(&s, 0);
        assert_eq!(f.state.phase, Some("long"));
        assert_eq!(f.state.done, 4);
        f.finish(&s, 0);
        assert_eq!(f.state.cycle, 1);
    }
}
