// Integrasi Claude Code: server hook lokal, izin, status kerja. main.js: Claude Code; lib/claude.js; hooks/kapsul-hook.js.
// Event dari hook → sesi per session_id → kapsul:claude (kartu Kerja) + kartu peek. Izin (PermissionRequest)
// ditahan sampai Izinkan / Tolak / Di terminal ditekan, atau 90 dtk lewat.

mod hooks;
mod server;
mod text;

use super::Feature;
use crate::core;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

pub struct Claude;

// Sesi yang 10 menit tanpa kabar dianggap diam.
const STALE_MS: i64 = 10 * 60_000;
const PERMISSION_WAIT: Duration = Duration::from_secs(90);

#[derive(Default)]
struct State {
    // session_id → { project, state: thinking|working|waiting|idle, label, updated, prompt, started, steps, activity }
    sessions: HashMap<String, Value>,
    // Sesi terakhir yang selesai: { project, endedAt, steps, ms, failed } (kartu Kerja saat diam).
    last: Value,
}

// Izin yang sedang menunggu jawaban, per id kartu peek.
struct Pending {
    reply: Sender<Option<&'static str>>,
    session: Option<String>,
    tool: String,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Mutex::default)
}

fn pending() -> &'static Mutex<HashMap<String, Pending>> {
    static PENDING: OnceLock<Mutex<HashMap<String, Pending>>> = OnceLock::new();
    PENDING.get_or_init(Mutex::default)
}

impl Feature for Claude {
    fn name(&self) -> &'static str {
        "claude"
    }

    fn start(&self, app: &AppHandle) {
        server::start(app.clone());
        // Versi terpasang: hook lama (exe Electron / skrip Node) diarahkan ke exe ini. Build debug tidak
        // menyentuh settings.json Claude Code yang asli.
        if !cfg!(debug_assertions) {
            std::thread::spawn(|| match hooks::repair(&hooks::settings_file()) {
                Ok(true) => eprintln!("[zenopod] hook Claude Code diarahkan ke exe ini"),
                Ok(false) => {}
                Err(e) => eprintln!("[zenopod] hook Claude Code tidak bisa diperbaiki: {e}"),
            });
        }
        // Sesi yang lama diam hilang dari kartu walau tidak ada event baru.
        let refresh = app.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(60));
            send_claude(&refresh);
        });
        // Tiap 30 dtk: catat lama Claude bekerja untuk statistik (seperti tickStats di main.js).
        let app = app.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(30));
            let now = core::now_ms();
            let busy = state().lock().unwrap().sessions.values().any(|s| {
                matches!(s["state"].as_str(), Some("thinking" | "working")) && now - s["updated"].as_i64().unwrap_or(0) < STALE_MS
            });
            if busy {
                crate::features::stats::add_by(&app, "claudeMs", 30_000.0);
            }
        });
    }

    fn ready(&self, app: &AppHandle) {
        send_claude(app);
    }

    fn invoke(&self, _app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        if channel != "settings:hooks" {
            return None;
        }
        let file = hooks::settings_file();
        let result = match core::arg_str(args, 0).as_str() {
            "install" => hooks::install(&file, hooks::exe_command),
            "uninstall" => hooks::uninstall(&file),
            _ => Ok(()),
        };
        let mut status = hooks::status(&file);
        // Versi Electron menolak invoke-nya; Pengaturan menampilkan error yang sama lewat hooks.error.
        if let Err(error) = result {
            status["installed"] = json!(false);
            status["error"] = json!(error);
        }
        Some(status)
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        if peek["kind"] != "permission" {
            return None;
        }
        let decision = match action {
            "allow" => Some("allow"),
            "deny" => Some("deny"),
            _ => None,
        };
        // finish() sudah menutup kartunya; tanpa izin yang menunggu = tutup biasa.
        Some(finish(app, peek["id"].as_str().unwrap_or(""), decision))
    }

    fn settings_state(&self, _app: &AppHandle, state: &mut Map<String, Value>) {
        state.insert("hooks".into(), hooks::status(&hooks::settings_file()));
    }
}

fn send_claude(app: &AppHandle) {
    let now = core::now_ms();
    let payload = {
        let st = state().lock().unwrap();
        let mut active: Vec<Value> = st
            .sessions
            .values()
            .filter(|s| s["state"] != "idle" && now - s["updated"].as_i64().unwrap_or(0) < STALE_MS)
            .cloned()
            .collect();
        active.sort_by_key(|s| std::cmp::Reverse(s["updated"].as_i64().unwrap_or(0)));
        json!({ "active": active, "last": st.last })
    };
    core::emit(app, "kapsul:claude", payload);
}

fn project_of(data: &Value) -> String {
    if text::truthy(&data["cwd"]) {
        text::basename(&text::js_text(&data["cwd"]))
    } else {
        "Claude Code".into()
    }
}

fn session_id(data: &Value) -> String {
    if text::truthy(&data["session_id"]) {
        text::js_text(&data["session_id"])
    } else {
        "default".into()
    }
}

fn claude_config(app: &AppHandle, key: &str) -> bool {
    text::truthy(&core::config(app)["claude"][key])
}

// Teks pertama yang truthy (seperti a || b || 'cadangan').
fn first_text(values: &[&Value], fallback: &str) -> String {
    values.iter().find(|v| text::truthy(v)).map(|v| text::js_text(v)).unwrap_or_else(|| fallback.to_string())
}

fn finished(project: &str, session: &Value, failed: bool) -> Value {
    let now = core::now_ms();
    let started = session["started"].as_i64();
    json!({
        "project": project,
        "endedAt": now,
        "steps": session["steps"].as_i64().unwrap_or(0),
        "ms": started.map_or(0, |s| now - s),
        "failed": failed,
    })
}

// Event biasa dari hook (padanan onClaudeEvent).
pub(crate) fn on_event(app: &AppHandle, event: &str, data: &Value) {
    let id = session_id(data);
    let project = project_of(data);
    let now = core::now_ms();
    let peek_on = claude_config(app, "peek");
    // Transcript dibaca di luar kunci (bisa sampai 512 KB).
    let last_text = if event == "Stop" && peek_on { text::last_assistant_text(&text::js_text(&data["transcript_path"])) } else { String::new() };

    let mut peek = None;
    {
        let mut st = state().lock().unwrap();
        let session = st.sessions.entry(id.clone()).or_insert_with(|| json!({ "project": project, "state": "idle", "label": "" }));
        session["project"] = json!(project);
        session["updated"] = json!(now);
        match event {
            "UserPromptSubmit" => {
                session["state"] = json!("thinking");
                session["label"] = json!("Berpikir");
                session["prompt"] = json!(text::plain(&text::js_text(&data["prompt"]), 140));
                session["started"] = json!(now);
                session["steps"] = json!(0);
                session["activity"] = json!([]);
            }
            "PreToolUse" => {
                let tool = text::js_text(&data["tool_name"]);
                let label = text::tool_label(&tool);
                let mut activity = session["activity"].as_array().cloned().unwrap_or_default();
                activity.push(json!({ "label": label, "detail": text::tool_detail(&tool, &data["tool_input"], 80) }));
                // Simpan 4 aktivitas terakhir untuk kartu Claude di panel.
                let skip = activity.len().saturating_sub(4);
                session["activity"] = Value::Array(activity.split_off(skip));
                session["state"] = json!("working");
                session["label"] = json!(label);
                session["steps"] = json!(session["steps"].as_i64().unwrap_or(0) + 1);
                if session["started"].is_null() {
                    session["started"] = json!(now);
                }
            }
            "Notification" => {
                session["state"] = json!("waiting");
                session["label"] = json!("Menunggu kamu");
                peek = Some(json!({
                    "kind": "claude",
                    "mood": "surprised",
                    "app": format!("{project} · Claude Code"),
                    "title": "Claude butuh kamu",
                    "sound": "attention",
                    "body": text::plain(&first_text(&[&data["message"]], "Claude menunggu jawabanmu."), 220),
                    "seconds": 10,
                }));
            }
            "Stop" | "StopFailure" => {
                let failed = event == "StopFailure";
                let last = finished(&project, session, failed);
                session["state"] = json!("idle");
                session["label"] = json!("");
                st.last = last;
                peek = Some(if failed {
                    json!({
                        "kind": "claude",
                        "mood": "cry",
                        "app": format!("{project} · Claude Code"),
                        "title": "Claude berhenti karena error",
                        "sound": "error",
                        "body": text::plain(&first_text(&[&data["error"], &data["message"]], "Coba cek terminalnya."), 220),
                        "seconds": 10,
                    })
                } else {
                    let body = text::plain(&last_text, 220);
                    json!({
                        "kind": "claude",
                        "mood": "happy",
                        "app": format!("{project} · Claude Code selesai"),
                        "title": "Claude selesai",
                        "sound": "success",
                        "body": if body.is_empty() { "Tugasnya sudah beres.".to_string() } else { body },
                        "seconds": 10,
                    })
                });
            }
            "SessionEnd" => {
                st.sessions.remove(&id);
            }
            _ => {}
        }
    }
    if let Some(peek) = peek.filter(|_| peek_on) {
        core::show_peek(app, peek);
    }
    send_claude(app);
}

// Claude minta izin: kartu Izinkan / Tolak / Di terminal. Tanpa jawaban 90 dtk, hook berhenti duluan,
// atau fitur dimatikan = None (hook diam, Claude Code menampilkan dialog izin biasa di terminal).
// Dipanggil dari thread koneksi server; memblokir sampai ada keputusan.
pub(crate) fn permission(app: &AppHandle, data: &Value, hook_gone: impl Fn() -> bool) -> Option<&'static str> {
    if !claude_config(app, "permissions") {
        return None;
    }
    let id = core::new_id();
    let project = project_of(data);
    let sid = session_id(data);
    let tool = text::js_text(&data["tool_name"]);
    let has_session = {
        let mut st = state().lock().unwrap();
        match st.sessions.get_mut(&sid) {
            Some(session) => {
                session["state"] = json!("waiting");
                session["label"] = json!("Minta izin");
                session["updated"] = json!(core::now_ms());
                true
            }
            None => false,
        }
    };
    send_claude(app);

    let (tx, rx) = mpsc::channel();
    pending().lock().unwrap().insert(id.clone(), Pending { reply: tx, session: has_session.then_some(sid), tool: tool.clone() });
    let detail = text::tool_detail(&tool, &data["tool_input"], 200);
    core::show_peek(
        app,
        json!({
            "id": id,
            "kind": "permission",
            "mood": "surprised",
            "app": format!("{project} · Claude minta izin"),
            "title": text::tool_label(&tool),
            "body": if detail.is_empty() { tool } else { detail },
            "sticky": true,
            "sound": "question",
            "actions": [
                { "id": "deny", "label": "Tolak" },
                { "id": "terminal", "label": "Di terminal" },
                { "id": "allow", "label": "Izinkan", "primary": true },
            ],
        }),
    );

    let deadline = Instant::now() + PERMISSION_WAIT;
    loop {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(decision) => return decision,
            Err(RecvTimeoutError::Disconnected) => return None,
            // Hook berhenti duluan (Claude dibatalkan) atau terlalu lama = tutup kartunya.
            Err(RecvTimeoutError::Timeout) => {
                if hook_gone() || Instant::now() >= deadline {
                    finish(app, &id, None);
                }
            }
        }
    }
}

// Jawab izin sekali saja, kembalikan sesinya ke "bekerja", dan buang kartunya. false = tidak ada yang menunggu.
fn finish(app: &AppHandle, id: &str, decision: Option<&'static str>) -> bool {
    let Some(entry) = pending().lock().unwrap().remove(id) else { return false };
    let _ = entry.reply.send(decision);
    if let Some(sid) = entry.session {
        if let Some(session) = state().lock().unwrap().sessions.get_mut(&sid) {
            session["state"] = json!("working");
            session["label"] = json!(text::tool_label(&entry.tool));
            session["updated"] = json!(core::now_ms());
        }
    }
    send_claude(app);
    drop_peek(app, id);
    true
}

// Buang kartu tertentu, baik yang sedang tampil maupun yang masih antre.
fn drop_peek(app: &AppHandle, id: &str) {
    app.state::<crate::Core>().ui.lock().unwrap().queue.retain(|p| p["id"] != id);
    if core::current_peek(app).is_some_and(|p| p["id"] == id) {
        core::end_peek(app);
    }
}
