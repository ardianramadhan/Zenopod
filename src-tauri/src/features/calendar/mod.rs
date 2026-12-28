// Kalender dari alamat iCal (.ics) rahasia: Google Calendar ("Alamat rahasia dalam format iCal") atau
// Outlook/Microsoft 365 (tautan ICS). Hanya dibaca, tanpa login. Kartu rapat beberapa menit sebelum mulai.
// main.js: Kalender; lib/calendar.js (pengurai iCal di ical.rs, pengganti node-ical).

mod ical;

use super::Feature;
use crate::core::{self, arg_str};
use chrono::{Datelike, Local, TimeZone};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use tauri::AppHandle;

const LOOKAHEAD_MS: i64 = 35 * 86_400_000; // 35 hari ke depan: agenda dan kalender bulanan
const CHECK_SECONDS: u64 = 30;
const POLL_SECONDS: u64 = 10 * 60;

#[derive(Default)]
struct State {
    events: Vec<Value>,
    errors: Map<String, Value>,
    checked_at: Option<i64>,
    // Kunci daftar kalender terakhir yang dimuat (muat ulang hanya bila berubah).
    key: Option<String>,
    reminded: HashSet<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(State::default))
}

pub struct Calendar;

impl Feature for Calendar {
    fn name(&self) -> &'static str {
        "calendar"
    }

    fn start(&self, app: &AppHandle) {
        poll_if_changed(app);
        let check = app.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(CHECK_SECONDS));
            check_calendar(&check);
        });
        let poller = app.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(POLL_SECONDS));
            poll(&poller);
        });
    }

    fn ready(&self, app: &AppHandle) {
        send_calendar(app);
    }

    fn config_changed(&self, app: &AppHandle) {
        poll_if_changed(app);
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            "kapsul:meeting" => open_meeting(app, &arg_str(args, 0)),
            _ => return false,
        }
        true
    }

    fn invoke(&self, app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        match channel {
            "settings:calendar-add" => Some(add_feed(app, &arg_str(args, 0), &arg_str(args, 1))),
            "settings:calendar-refresh" => {
                poll(app);
                Some(crate::features::settings::state(app))
            }
            _ => None,
        }
    }

    fn peek_action(&self, app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
        // Tombol "mute" pada kartu rapat milik live.rs.
        if peek["kind"] != "meeting" || action != "join" {
            return None;
        }
        open_meeting(app, peek["ref"].as_str().unwrap_or(""));
        Some(false)
    }

    fn settings_state(&self, _app: &AppHandle, state: &mut Map<String, Value>) {
        let status = with(|s| {
            json!({
                "checkedAt": s.checked_at,
                "errors": s.errors,
                "count": s.events.len(),
                "next": next_timed(&s.events, core::now_ms()),
            })
        });
        state.insert("calendarStatus".into(), status);
    }
}

// ---------- Alamat & link rapat ----------

// webcal:// = https:// (Google & Outlook memakai keduanya).
pub fn normalize_url(url: &str) -> Option<String> {
    let value = url.trim();
    let value = match value.get(..9) {
        Some(head) if head.eq_ignore_ascii_case("webcal://") => format!("https://{}", &value[9..]),
        _ => value.to_string(),
    };
    let ok = value.get(..8).is_some_and(|h| h.eq_ignore_ascii_case("https://")) && value.len() > 8 && !value.chars().any(char::is_whitespace);
    ok.then_some(value)
}

fn host_of(url: &str) -> String {
    let rest = url.get(8..).unwrap_or("");
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    host.rsplit_once('@').map(|(_, h)| h).unwrap_or(host).to_lowercase()
}

fn is_label(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

// Host = `base` atau satu label + "." + `base` (seperti (?:[\w-]+\.)? di lib/calendar.js).
fn host_is(host: &str, base: &str) -> bool {
    host == base || host.strip_suffix(base).and_then(|h| h.strip_suffix('.')).is_some_and(is_label)
}

const STOP: [char; 4] = ['"', '\'', '<', '>'];

// Satu kandidat URL (mulai dari "http") → link rapat yang dikenali (Zoom, Meet, Teams, Webex) atau None.
fn match_link(candidate: &str) -> Option<String> {
    let lower = candidate.to_ascii_lowercase();
    let scheme = if lower.starts_with("https://") { 8 } else if lower.starts_with("http://") { 7 } else { return None };
    let end = candidate.find(|c: char| c.is_whitespace() || STOP.contains(&c)).unwrap_or(candidate.len());
    let url = &candidate[..end];
    let lower = &lower[..end];
    let slash = lower[scheme..].find('/').map(|i| i + scheme)?;
    let host = &lower[scheme..slash];
    let path = &lower[slash..];
    let rest_after = |prefix: &str| path.strip_prefix(prefix).is_some_and(|r| !r.is_empty());
    let found = if host_is(host, "zoom.us") {
        (rest_after("/j/") || rest_after("/my/") || rest_after("/w/")).then_some(end)
    } else if host_is(host, "meet.google.com") {
        // Hanya kode rapatnya ([a-z0-9-]+), tanpa ?authuser=... di belakangnya.
        let code = path[1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(path.len() - 1);
        (code > 0).then_some(slash + 1 + code)
    } else if host == "teams.microsoft.com" {
        (rest_after("/l/meetup-join/") || rest_after("/meet/")).then_some(end)
    } else if host == "teams.live.com" {
        rest_after("/meet/").then_some(end)
    } else {
        // [\w-]+\.webex\.com, boleh satu label lagi di depannya.
        let sub = host.strip_suffix(".webex.com");
        let ok = sub.is_some_and(|s| is_label(s) || s.split_once('.').is_some_and(|(a, b)| is_label(a) && is_label(b)));
        (ok && path.len() > 1).then_some(end)
    }?;
    Some(url[..found].trim_end_matches([')', '.', ',']).to_string())
}

fn link_in(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("http").map(|i| i + from) {
        if let Some(link) = match_link(&text[i..]) {
            return Some(link);
        }
        from = i + 4;
    }
    None
}

// Link rapat dari lokasi, URL, deskripsi, atau bidang Teams.
pub fn meeting_link(event: &ical::Event) -> Option<String> {
    [&event.location, &event.url, &event.description, &event.teams].into_iter().find_map(|f| link_in(f.trim()))
}

// ---------- Ambil & urai ----------

pub struct Feed {
    pub id: String,
    pub name: String,
    pub url: String,
}

fn events_from_ics(body: &str, feed: &Feed, from: i64, to: i64) -> Vec<Value> {
    let cal = ical::parse(body);
    cal.instances(from, to)
        .into_iter()
        .map(|i| {
            let (source, parent) = (i.source, i.parent);
            let title = source.summary.trim();
            let location = if source.location.is_empty() { &parent.location } else { &source.location };
            let key = source.uid.clone().unwrap_or_else(|| title.to_string());
            json!({
                "id": format!("{}:{}:{}", feed.id, key, i.start),
                "title": if title.is_empty() { "(Tanpa judul)" } else { title },
                "start": i.start,
                "end": i.end,
                "allDay": i.all_day,
                "location": location.trim().chars().take(120).collect::<String>(),
                "link": meeting_link(source).or_else(|| meeting_link(parent)),
                "calendar": feed.name,
            })
        })
        .collect()
}

fn fetch_feed(feed: &Feed, url: &str, from: i64, to: i64) -> Result<Vec<Value>, String> {
    let agent_request = ureq::get(url)
        .header("accept", "text/calendar, */*")
        .config()
        .timeout_global(Some(Duration::from_secs(20)))
        .build();
    let mut res = agent_request.call().map_err(|error| match error {
        ureq::Error::StatusCode(404 | 401 | 403) => "alamat tidak valid atau sudah diganti".to_string(),
        ureq::Error::StatusCode(code) => format!("HTTP {code}"),
        ureq::Error::Timeout(_) => "tidak menjawab (20 dtk)".to_string(),
        other => other.to_string(),
    })?;
    let body = res.body_mut().with_config().limit(64 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
    if !body.contains("BEGIN:VCALENDAR") {
        return Err("bukan file kalender (.ics)".into());
    }
    Ok(events_from_ics(&body, feed, from, to))
}

// Semua kalender sekaligus → (acara urut waktu tanpa duplikat, galat per kalender).
pub fn upcoming(feeds: &[Feed], now: i64) -> (Vec<Value>, Map<String, Value>) {
    let today = Local.timestamp_millis_opt(now).single().unwrap_or_else(Local::now);
    // Sejak awal bulan ini (kalender bulanan).
    let from = Local
        .with_ymd_and_hms(today.year(), today.month(), 1, 0, 0, 0)
        .earliest()
        .map(|d| d.timestamp_millis())
        .unwrap_or(now);
    let to = now + LOOKAHEAD_MS;
    let results: Vec<Result<Vec<Value>, String>> = thread::scope(|scope| {
        let jobs: Vec<_> = feeds
            .iter()
            .map(|feed| {
                scope.spawn(move || match normalize_url(&feed.url) {
                    Some(url) => fetch_feed(feed, &url, from, to),
                    None => Err("alamat harus diawali https:// atau webcal://".into()),
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err("gagal dibaca".into()))).collect()
    });
    let mut errors = Map::new();
    let mut seen = HashSet::new();
    let mut events = Vec::new();
    for (feed, result) in feeds.iter().zip(results) {
        match result {
            Ok(list) => events.extend(list.into_iter().filter(|e| seen.insert(e["id"].as_str().unwrap_or("").to_string()))),
            Err(error) => {
                errors.insert(feed.id.clone(), json!(error));
            }
        }
    }
    let num = |e: &Value, k: &str| e[k].as_i64().unwrap_or(0);
    events.sort_by(|a, b| num(a, "start").cmp(&num(b, "start")).then(num(a, "end").cmp(&num(b, "end"))));
    (events, errors)
}

// Acara berjam (bukan seharian) berikutnya yang belum selesai.
pub fn next_timed(events: &[Value], now: i64) -> Value {
    events
        .iter()
        .find(|e| e["allDay"] != json!(true) && e["end"].as_i64().unwrap_or(0) > now)
        .cloned()
        .unwrap_or(Value::Null)
}

// ---------- Keadaan & kartu ----------

fn feeds(config: &Value) -> Vec<Feed> {
    config["calendar"]["feeds"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|f| Feed {
                    id: f["id"].as_str().unwrap_or("").to_string(),
                    name: f["name"].as_str().unwrap_or("").to_string(),
                    url: f["urlEnc"].as_str().filter(|s| !s.is_empty()).and_then(crate::secure::decrypt_b64).unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn send_calendar(app: &AppHandle) {
    let config = core::config(app);
    let connected = config["calendar"]["enabled"] == json!(true) && config["calendar"]["feeds"].as_array().is_some_and(|f| !f.is_empty());
    let events: Vec<Value> = with(|s| s.events.iter().take(400).cloned().collect());
    core::emit(app, "kapsul:calendar", json!({ "connected": connected, "events": events }));
}

// Memblokir (HTTP): panggil dari thread latar atau invoke.
fn poll(app: &AppHandle) {
    let config = core::config(app);
    let list = if config["calendar"]["enabled"] == json!(true) { feeds(&config) } else { Vec::new() };
    if list.is_empty() {
        with(|s| {
            s.events.clear();
            s.errors.clear();
            s.checked_at = None;
        });
    } else {
        let (events, errors) = upcoming(&list, core::now_ms());
        // Semua gagal (mis. internet putus sebentar) = pakai daftar terakhir.
        let failed_all = errors.len() == list.len();
        if !errors.is_empty() {
            eprintln!("[zenopod] kalender: {}", Value::Object(errors.clone()));
        }
        with(|s| {
            if !failed_all {
                s.events = events;
            }
            s.errors = errors;
            s.checked_at = Some(core::now_ms());
        });
    }
    send_calendar(app);
    core::settings_changed(app);
}

// Muat ulang hanya bila daftar kalender berubah (config_changed dipanggil tiap kali config disimpan).
fn poll_if_changed(app: &AppHandle) {
    let config = core::config(app);
    let ids: Vec<String> = config["calendar"]["feeds"]
        .as_array()
        .map(|l| l.iter().map(|f| format!("{}{}", f["id"].as_str().unwrap_or(""), f["urlEnc"].as_str().unwrap_or(""))).collect())
        .unwrap_or_default();
    let key = json!([config["calendar"]["enabled"], ids]).to_string();
    let changed = with(|s| {
        if s.key.as_deref() == Some(key.as_str()) {
            return false;
        }
        s.key = Some(key);
        true
    });
    if changed {
        let app = app.clone();
        thread::spawn(move || poll(&app));
    }
}

fn hhmm(ms: i64) -> String {
    Local.timestamp_millis_opt(ms).single().map(|d| d.format("%H.%M").to_string()).unwrap_or_default()
}

// Kartu rapat beberapa menit sebelum mulai (sekali per acara), dengan tombol Gabung kalau ada link.
fn check_calendar(app: &AppHandle) {
    send_calendar(app);
    let config = core::config(app);
    let lead = config["calendar"]["remindMinutes"].as_f64().unwrap_or(0.0);
    if lead <= 0.0 || lead.is_nan() {
        return;
    }
    let now = core::now_ms();
    let due: Vec<Value> = with(|s| {
        let mut due = Vec::new();
        for e in &s.events {
            let id = e["id"].as_str().unwrap_or("").to_string();
            let start = e["start"].as_i64().unwrap_or(0);
            if e["allDay"] == json!(true) || s.reminded.contains(&id) {
                continue;
            }
            if (start - now) as f64 > lead * 60_000.0 || start < now - 60_000 {
                continue;
            }
            s.reminded.insert(id);
            due.push(e.clone());
        }
        due
    });
    for e in due {
        let start = e["start"].as_i64().unwrap_or(0);
        let minutes = ((start - now) as f64 / 60_000.0).round().max(0.0) as i64;
        let link = e["link"].as_str().filter(|l| !l.is_empty());
        let when = if minutes > 0 { format!("Mulai {minutes} menit lagi") } else { "Mulai sekarang".into() };
        let location = if link.is_some() { "" } else { e["location"].as_str().unwrap_or("") };
        let body: Vec<&str> = [when.as_str(), location].into_iter().filter(|s| !s.is_empty()).collect();
        let actions = if link.is_some() {
            json!([{ "id": "later", "label": "Nanti" }, { "id": "join", "label": "Gabung", "primary": true }])
        } else {
            json!([{ "id": "ok", "label": "Oke", "primary": true }])
        };
        core::show_peek(
            app,
            json!({
                "kind": "meeting",
                "mood": "alarm",
                "sound": "alarm",
                "app": format!("{} · {}–{}", e["calendar"].as_str().unwrap_or(""), hhmm(start), hhmm(e["end"].as_i64().unwrap_or(start))),
                "title": e["title"],
                "body": body.join(" · "),
                "sticky": true,
                "ref": link,
                "actions": actions,
            }),
        );
    }
}

fn open_url(url: &str) {
    let _ = std::process::Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url]).spawn();
}

// Buka link rapat (hanya https://) lalu tutup panel.
pub fn open_meeting(app: &AppHandle, url: &str) {
    if url.get(..8).is_some_and(|h| h.eq_ignore_ascii_case("https://")) {
        open_url(url);
    }
    core::set_expanded(app, false, false, false);
}

// Jawaban suara "jadwal hari ini" / "rapat besok" (untuk perintah suara & alat chat).
#[allow(dead_code)]
pub fn agenda_text(app: &AppHandle, tomorrow: bool) -> String {
    let config = core::config(app);
    if config["calendar"]["feeds"].as_array().is_none_or(|f| f.is_empty()) {
        return "Kalender belum disambungkan. Tambahkan di Pengaturan › Kalender ya.".into();
    }
    let now = Local::now();
    let date = now.date_naive() + chrono::Duration::days(if tomorrow { 1 } else { 0 });
    let day = Local.from_local_datetime(&date.and_time(chrono::NaiveTime::MIN)).earliest().map(|d| d.timestamp_millis()).unwrap_or(0);
    let day_end = day + 86_400_000;
    let after = day.max(if tomorrow { 0 } else { now.timestamp_millis() });
    let list: Vec<Value> = with(|s| {
        s.events.iter().filter(|e| e["start"].as_i64().unwrap_or(0) < day_end && e["end"].as_i64().unwrap_or(0) > after).cloned().collect()
    });
    let when = if tomorrow { "Besok" } else { "Hari ini" };
    if list.is_empty() {
        return format!("{when} tidak ada acara lagi.");
    }
    let parts: Vec<String> = list
        .iter()
        .take(4)
        .map(|e| {
            let title = e["title"].as_str().unwrap_or("");
            if e["allDay"] == json!(true) {
                format!("{title} (seharian)")
            } else {
                format!("{title} jam {}", hhmm(e["start"].as_i64().unwrap_or(0)))
            }
        })
        .collect();
    let more = if list.len() > 4 { ", dan lainnya" } else { "" };
    format!("{when} ada {} acara: {}{more}.", list.len(), parts.join(", "))
}

fn uuid() -> String {
    let mut b = [0u8; 16];
    let _ = getrandom::getrandom(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

// Alamat iCal = kunci baca kalender: dienkripsi, hanya host-nya yang ditampilkan.
fn add_feed(app: &AppHandle, name: &str, url: &str) -> Value {
    let Some(clean) = normalize_url(url) else {
        return json!({ "ok": false, "error": "Alamat kalender diawali https:// atau webcal:// dan berakhiran .ics." });
    };
    let name: String = name.trim().chars().take(30).collect();
    let feed = Feed { id: uuid(), name: if name.is_empty() { "Kalender".into() } else { name }, url: clean.clone() };
    let (_, errors) = upcoming(std::slice::from_ref(&feed), core::now_ms());
    if let Some(error) = errors.get(&feed.id) {
        return json!({ "ok": false, "error": format!("Kalender tidak bisa dibaca: {}.", error.as_str().unwrap_or("")) });
    }
    let Some(encrypted) = crate::secure::encrypt_b64(&clean) else {
        return json!({ "ok": false, "error": "Enkripsi Windows tidak tersedia." });
    };
    let config = core::config(app);
    let mut calendar = config["calendar"].clone();
    let mut list = calendar["feeds"].as_array().cloned().unwrap_or_default();
    list.push(json!({ "id": feed.id, "name": feed.name, "host": host_of(&clean), "urlEnc": encrypted }));
    calendar["enabled"] = json!(true);
    calendar["feeds"] = json!(list);
    core::save_config(app, json!({ "calendar": calendar }));
    json!({ "ok": true, "state": crate::features::settings::state(app) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed() -> Feed {
        Feed { id: "f1".into(), name: "Kantor".into(), url: String::new() }
    }

    #[test]
    fn alamat_webcal_jadi_https() {
        assert_eq!(normalize_url(" webcal://calendar.google.com/a/basic.ics ").as_deref(), Some("https://calendar.google.com/a/basic.ics"));
        assert_eq!(normalize_url("https://outlook.office365.com/x.ics").as_deref(), Some("https://outlook.office365.com/x.ics"));
        assert_eq!(normalize_url("http://contoh.com/a.ics"), None);
        assert_eq!(normalize_url("https://a b"), None);
        assert_eq!(normalize_url(""), None);
        assert_eq!(host_of("https://Calendar.Google.com/a/b.ics"), "calendar.google.com");
    }

    #[test]
    fn link_rapat_dikenali() {
        assert_eq!(link_in("Gabung: https://us02web.zoom.us/j/123456?pwd=abc)."), Some("https://us02web.zoom.us/j/123456?pwd=abc".into()));
        assert_eq!(link_in("https://meet.google.com/abc-defg-hij?authuser=0"), Some("https://meet.google.com/abc-defg-hij".into()));
        assert_eq!(
            link_in("<https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d>"),
            Some("https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d".into())
        );
        assert_eq!(link_in("https://acme.webex.com/meet/budi"), Some("https://acme.webex.com/meet/budi".into()));
        assert_eq!(link_in("Ruang Rapat 3"), None);
        assert_eq!(link_in("https://zoom.us/pricing"), None);
        assert_eq!(link_in("https://evil.com/zoom.us/j/1"), None);
    }

    #[test]
    fn ics_jadi_acara() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:r1\r\nSUMMARY:Sprint review\r\nLOCATION:Ruang 2\r\nDESCRIPTION:Link: https://meet.google.com/abc-defg-hij\r\nDTSTART:20240110T030000Z\r\nDTEND:20240110T040000Z\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:r2\r\nSTATUS:CANCELLED\r\nSUMMARY:Batal\r\nDTSTART:20240111T030000Z\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:r3\r\nDTSTART:20240112T030000Z\r\nX-MICROSOFT-SKYPETEAMSMEETINGURL:https://teams.microsoft.com/l/meetup-join/abc\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let from = 1_704_067_200_000; // 2024-01-01 UTC
        let list = events_from_ics(ics, &feed(), from, from + 31 * 86_400_000);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["id"], "f1:r1:1704855600000");
        assert_eq!(list[0]["title"], "Sprint review");
        assert_eq!(list[0]["location"], "Ruang 2");
        assert_eq!(list[0]["link"], "https://meet.google.com/abc-defg-hij");
        assert_eq!(list[0]["calendar"], "Kantor");
        assert_eq!(list[0]["allDay"], false);
        assert_eq!(list[1]["title"], "(Tanpa judul)");
        assert_eq!(list[1]["link"], "https://teams.microsoft.com/l/meetup-join/abc");
        assert_eq!(list[1]["end"], list[1]["start"]);
    }

    #[test]
    fn acara_berjam_berikutnya() {
        let events = vec![
            json!({ "title": "Libur", "allDay": true, "start": 0, "end": 10_000 }),
            json!({ "title": "Lewat", "allDay": false, "start": 0, "end": 100 }),
            json!({ "title": "Rapat", "allDay": false, "start": 500, "end": 900 }),
        ];
        assert_eq!(next_timed(&events, 200)["title"], "Rapat");
        assert_eq!(next_timed(&events, 1000), Value::Null);
    }

    // Jaringan: kalender libur publik Google. cargo test -- --ignored kalender_publik --nocapture
    #[test]
    #[ignore]
    fn kalender_publik() {
        let url = "webcal://calendar.google.com/calendar/ical/en.indonesian%23holiday%40group.v.calendar.google.com/public/basic.ics";
        let feed = Feed { id: "x".into(), name: "Libur".into(), url: url.into() };
        let (events, errors) = upcoming(&[feed], core::now_ms());
        println!("{} acara, galat {errors:?}", events.len());
        for e in events.iter().take(5) {
            println!("{e}");
        }
        assert!(errors.is_empty());
    }
}
