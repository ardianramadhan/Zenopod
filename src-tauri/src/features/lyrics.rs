// Lirik lagu dari LRCLIB (lrclib.net): gratis, tanpa API key, banyak yang tersinkron (format LRC).
// Spotify tidak membagikan liriknya ke aplikasi lain, jadi dicari dari judul + artis + durasi.
// main.js: Lirik lagu; lib/lyrics.js.

use super::Feature;
use crate::core;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Manager};

const API: &str = "https://lrclib.net/api";
const USER_AGENT: &str = "Zenopod (https://github.com/ardianramadhan/Zenopod)";

// Gagal (mis. LRCLIB sibuk / 503): coba lagi untuk lagu yang sama setelah 15 dtk, 45 dtk, 2 & 5 mnt.
const RETRY_MS: [u64; 4] = [15_000, 45_000, 120_000, 300_000];

struct State {
    // { key, status, synced, lines } yang dikirim ke island.
    current: Value,
    retry_key: Option<String>,
    tries: usize,
    // Naik tiap kali jadwal coba lagi dibatalkan (pengganti clearTimeout).
    retry_gen: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static CACHE: Mutex<Option<(HashMap<String, Option<Value>>, VecDeque<String>)>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(|| State { current: empty(), retry_key: None, tries: 0, retry_gen: 0 }))
}

// Lagu sedang diputar dengan lirik tersinkron yang tampil di island: dipakai mode jangan ganggu.
pub fn showing(app: &AppHandle) -> bool {
    let playing = app.state::<crate::Core>().bridge.lock().unwrap().media["playing"] == json!(true);
    playing
        && crate::core::config(app)["lyrics"]["enabled"] == json!(true)
        && with(|s| s.current["synced"] == json!(true) && s.current["lines"].as_array().is_some_and(|l| !l.is_empty()))
}

fn empty() -> Value {
    json!({ "key": null, "status": "none", "synced": false, "lines": [] })
}

pub struct Lyrics;

impl Feature for Lyrics {
    fn name(&self) -> &'static str {
        "lyrics"
    }

    fn ready(&self, app: &AppHandle) {
        core::emit(app, "kapsul:lyrics", with(|s| s.current.clone()));
    }

    fn config_changed(&self, app: &AppHandle) {
        let media = app.state::<crate::Core>().bridge.lock().unwrap_or_else(|e| e.into_inner()).media.clone();
        update(app, &media, false);
    }

    fn bridge(&self, app: &AppHandle, message: &Value) {
        if message["type"] == "media" {
            update(app, message, false);
        }
    }
}

fn js(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "undefined".into(),
        other => other.to_string(),
    }
}

fn track_key(media: &Value) -> Option<String> {
    let title = media["title"].as_str().filter(|t| !t.is_empty())?;
    Some(format!("{}|{}|{}", js(&media["app"]), title, js(&media["artist"])))
}

// Lagu berganti (atau lirik dinyalakan/dimatikan): cari lirik di thread latar.
fn update(app: &AppHandle, media: &Value, force: bool) {
    let enabled = core::config(app)["lyrics"]["enabled"] == json!(true);
    let key = if enabled { track_key(media) } else { None };
    let start = with(|s| {
        if !force && s.current["key"].as_str() == key.as_deref() {
            return None;
        }
        if key != s.retry_key {
            s.retry_gen += 1;
            s.retry_key = key.clone();
            s.tries = 0;
        }
        s.current = match &key {
            Some(k) => json!({ "key": k, "status": "loading", "synced": false, "lines": [] }),
            None => empty(),
        };
        Some(s.current.clone())
    });
    let Some(current) = start else { return };
    core::emit(app, "kapsul:lyrics", current);
    let Some(key) = key else { return };
    let app = app.clone();
    let media = media.clone();
    thread::spawn(move || lookup(&app, &media, key));
}

fn lookup(app: &AppHandle, media: &Value, key: String) {
    let title = media["title"].as_str().unwrap_or("");
    let artist = media["artist"].as_str().unwrap_or("");
    let duration = media["duration"].as_f64().filter(|d| *d > 0.0);
    let (status, found) = match find(title, artist, duration) {
        Ok(Some(found)) if found["instrumental"] == json!(true) => ("instrumental", Some(found)),
        Ok(Some(found)) => ("ready", Some(found)),
        Ok(None) => ("missing", None),
        Err(error) => {
            eprintln!("[zenopod] lirik: {error}");
            ("error", None)
        }
    };
    let next = with(|s| {
        // Lagu sudah berganti selagi mencari: hasilnya dibuang.
        if s.current["key"].as_str() != Some(key.as_str()) {
            return None;
        }
        let found = found.unwrap_or(Value::Null);
        s.current = json!({
            "key": key,
            "status": status,
            "synced": found["synced"] == json!(true),
            "lines": found.get("lines").cloned().unwrap_or_else(|| json!([])),
        });
        let retry = (status == "error" && s.tries < RETRY_MS.len()).then(|| {
            let wait = RETRY_MS[s.tries];
            s.tries += 1;
            (wait, s.retry_gen)
        });
        Some((s.current.clone(), retry))
    });
    let Some((current, retry)) = next else { return };
    core::emit(app, "kapsul:lyrics", current);
    if let Some((wait, gen)) = retry {
        thread::sleep(Duration::from_millis(wait));
        let still = with(|s| s.retry_gen == gen && s.current["key"].as_str() == Some(key.as_str()));
        if still {
            let media = app.state::<crate::Core>().bridge.lock().unwrap_or_else(|e| e.into_inner()).media.clone();
            // Pemutar sudah berganti lagu tanpa pesan baru: pakai pesan terakhir.
            if track_key(&media).as_deref() == Some(key.as_str()) {
                update(app, &media, true);
            }
        }
    }
}

// ---------- LRCLIB ----------

// "[01:23.45] baris" → [{ t: 83450, text: "baris" }]; satu baris bisa punya beberapa waktu.
pub fn parse_lrc(text: &str) -> Vec<Value> {
    let mut lines: Vec<(u64, String)> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let mut stamps = Vec::new();
        let mut after = 0;
        let mut i = 0;
        let bytes = raw.as_bytes();
        while i < bytes.len() {
            if bytes[i] == b'[' {
                if let Some((t, len)) = stamp(&raw[i..]) {
                    stamps.push(t);
                    i += len;
                    after = i;
                    continue;
                }
            }
            i += 1;
        }
        if stamps.is_empty() {
            continue;
        }
        let words = raw[after..].trim();
        for t in stamps {
            lines.push((t, words.to_string()));
        }
    }
    lines.sort_by_key(|(t, _)| *t);
    lines.into_iter().map(|(t, text)| json!({ "t": t, "text": text })).collect()
}

// [mm:ss], [mm:ss.x], [mm:ss.xx], [mm:ss:xxx] → (milidetik, panjang tanda).
fn stamp(s: &str) -> Option<(u64, usize)> {
    let b = s.as_bytes();
    let digits = |from: usize, max: usize| {
        let n = b[from..].iter().take(max).take_while(|c| c.is_ascii_digit()).count();
        (n > 0).then_some(n)
    };
    let mut i = 1;
    let min_len = digits(i, usize::MAX)?;
    let min: u64 = s[i..i + min_len].parse().ok()?;
    i += min_len;
    if b.get(i) != Some(&b':') {
        return None;
    }
    i += 1;
    let sec_len = digits(i, 2)?;
    let sec: u64 = s[i..i + sec_len].parse().ok()?;
    i += sec_len;
    let mut frac = 0;
    if matches!(b.get(i), Some(b'.') | Some(b':')) {
        let n = digits(i + 1, 3)?;
        frac = format!("{:0<3}", &s[i + 1..i + 1 + n]).parse().ok()?;
        i += 1 + n;
    }
    (b.get(i) == Some(&b']')).then_some((min * 60_000 + sec * 1000 + frac, i + 1))
}

// Indeks baris yang sedang dinyanyikan pada posisi `ms` (-1 = sebelum baris pertama). Hanya untuk uji:
// renderer punya versinya sendiri.
#[cfg(test)]
fn line_at(times: &[u64], ms: u64) -> i64 {
    times.partition_point(|t| *t <= ms) as i64 - 1
}

// Judul dari Spotify sering berekor: "Lagu - Remastered 2011", "Lagu (feat. X)", "Lagu - Live".
pub fn clean_title(title: &str) -> String {
    let mut text = title.to_string();
    // " - apa pun" sampai akhir.
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (n, &(i, c)) in chars.iter().enumerate() {
        let spaced = |k: Option<&(usize, char)>| k.is_some_and(|(_, c)| c.is_whitespace());
        if c == '-' && n > 0 && spaced(chars.get(n - 1)) && spaced(chars.get(n + 1)) {
            let begin = chars[..n].iter().rev().take_while(|(_, c)| c.is_whitespace()).last().map(|(j, _)| *j).unwrap_or(i);
            text.truncate(begin);
            break;
        }
    }
    // "(feat. X)", "[Live]", "(Remastered)", ...
    const TAGS: [&str; 7] = ["feat", "ft", "with", "from", "remaster", "live", "versi"];
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(open) = rest.find(['(', '[']) {
        let lower = rest[open + 1..].to_ascii_lowercase();
        let close = rest[open + 1..].find([')', ']']);
        match close {
            Some(close) if TAGS.iter().any(|t| lower.starts_with(t)) => {
                out.push_str(rest[..open].trim_end());
                rest = &rest[open + 1 + close + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

// Artis pertama saja: "Tulus, Gita" / "Tulus & Gita" / "Tulus feat. Gita" → "Tulus".
pub fn first_artist(artist: &str) -> String {
    let lower = artist.to_ascii_lowercase();
    let cut = [",", "&", " feat. ", " feat ", " ft. ", " ft ", " x "].iter().filter_map(|s| lower.find(s)).min().unwrap_or(artist.len());
    artist[..cut].trim().to_string()
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        _ => true,
    }
}

// Hasil pencarian terbaik: yang tersinkron, durasinya paling dekat dengan lagu yang diputar.
pub fn pick_best(results: &[Value], duration_ms: Option<f64>) -> Option<Value> {
    let usable = results.iter().filter(|r| r.is_object() && (truthy(&r["syncedLyrics"]) || truthy(&r["plainLyrics"]) || truthy(&r["instrumental"])));
    let off = |r: &Value| match (duration_ms, r["duration"].as_f64().filter(|d| *d != 0.0)) {
        (Some(ms), Some(d)) => (d * 1000.0 - ms).abs(),
        _ => 0.0,
    };
    // Durasi beda jauh = kemungkinan versi lain (live, remix, potongan).
    let mut close: Vec<&Value> = usable.filter(|r| duration_ms.is_none() || !truthy(&r["duration"]) || off(r) < 8000.0).collect();
    close.sort_by(|a, b| truthy(&b["syncedLyrics"]).cmp(&truthy(&a["syncedLyrics"])).then(off(a).total_cmp(&off(b))));
    close.first().map(|r| (*r).clone())
}

// Bentuk untuk tampilan: { synced, lines } atau { instrumental, synced: false, lines: [] } atau None.
pub fn to_lyrics(record: &Value) -> Option<Value> {
    if !record.is_object() {
        return None;
    }
    if truthy(&record["instrumental"]) {
        return Some(json!({ "instrumental": true, "synced": false, "lines": [] }));
    }
    let synced = parse_lrc(record["syncedLyrics"].as_str().unwrap_or(""));
    if !synced.is_empty() {
        return Some(json!({ "synced": true, "lines": synced }));
    }
    let plain: Vec<Value> = record["plainLyrics"].as_str().unwrap_or("").split('\n').map(|l| json!({ "t": 0, "text": l.trim() })).collect();
    plain.iter().any(|l| l["text"] != "").then(|| json!({ "synced": false, "lines": plain }))
}

fn request(endpoint: &str, params: &[(&str, String)]) -> Result<Value, String> {
    let mut req = ureq::get(format!("{API}/{endpoint}")).header("User-Agent", USER_AGENT);
    for (k, v) in params {
        req = req.query(*k, v);
    }
    let result = req.config().timeout_global(Some(Duration::from_secs(8))).build().call();
    match result {
        Ok(mut res) => res.body_mut().read_json::<Value>().map_err(|e| e.to_string()),
        Err(ureq::Error::StatusCode(404)) => Ok(Value::Null),
        Err(ureq::Error::StatusCode(code)) => Err(format!("LRCLIB {code}")),
        Err(error) => Err(error.to_string()),
    }
}

// Judul + artis + durasi (ms) → lirik, None (tidak ditemukan), atau galat jaringan (tidak disimpan di cache,
// supaya dicoba lagi).
fn find(title: &str, artist: &str, duration: Option<f64>) -> Result<Option<Value>, String> {
    let key = format!("{artist}\n{title}").to_lowercase();
    if let Some((map, _)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if let Some(hit) = map.get(&key) {
            return Ok(hit.clone());
        }
    }
    let track = Some(clean_title(title)).filter(|t| !t.is_empty()).unwrap_or_else(|| title.to_string());
    let singer = Some(first_artist(artist)).filter(|a| !a.is_empty()).unwrap_or_else(|| artist.to_string());
    let mut record = Value::Null;
    if !singer.is_empty() {
        let mut exact = vec![("track_name", track.clone()), ("artist_name", singer.clone())];
        if let Some(d) = duration {
            exact.push(("duration", ((d / 1000.0).round() as i64).to_string()));
        }
        record = request("get", &exact)?;
    }
    if !truthy(&record["syncedLyrics"]) {
        let params = if singer.is_empty() { vec![("q", track)] } else { vec![("track_name", track), ("artist_name", singer)] };
        let results = request("search", &params)?;
        if let Some(best) = pick_best(results.as_array().map(Vec::as_slice).unwrap_or(&[]), duration) {
            record = best;
        }
    }
    let lyrics = to_lyrics(&record);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let (map, order) = cache.get_or_insert_with(Default::default);
    if map.len() > 200 {
        if let Some(old) = order.pop_front() {
            map.remove(&old);
        }
    }
    if map.insert(key.clone(), lyrics.clone()).is_none() {
        order.push_back(key);
    }
    Ok(lyrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lirik_lrc_jadi_baris_bertanda_waktu() {
        let lines = parse_lrc("[ar: Tulus]\n[00:12.34] Perjalanan membawamu\n[00:15.5]Bertemu denganku\n[01:02.003][01:30.00] Reff\n[00:20.00]\nbaris tanpa waktu");
        assert_eq!(
            Value::Array(lines),
            json!([
                { "t": 12340, "text": "Perjalanan membawamu" },
                { "t": 15500, "text": "Bertemu denganku" },
                { "t": 20000, "text": "" },
                { "t": 62003, "text": "Reff" },
                { "t": 90000, "text": "Reff" },
            ])
        );
        assert!(parse_lrc("").is_empty());
    }

    #[test]
    fn baris_yang_sedang_dinyanyikan() {
        let lines = [1000, 5000, 9000];
        assert_eq!(line_at(&lines, 0), -1);
        assert_eq!(line_at(&lines, 1000), 0);
        assert_eq!(line_at(&lines, 8999), 1);
        assert_eq!(line_at(&lines, 60000), 2);
        assert_eq!(line_at(&[], 5000), -1);
    }

    #[test]
    fn judul_dan_artis_dirapikan_untuk_pencarian() {
        assert_eq!(clean_title("Here Comes The Sun - Remastered 2009"), "Here Comes The Sun");
        assert_eq!(clean_title("Sial (feat. Mahalini)"), "Sial");
        assert_eq!(clean_title("Hati-Hati di Jalan"), "Hati-Hati di Jalan");
        assert_eq!(clean_title("Lagu [Live] (Bonus)"), "Lagu (Bonus)");
        assert_eq!(first_artist("Tulus, Gita Gutawa"), "Tulus");
        assert_eq!(first_artist("Nadin Amizah & Sal Priadi"), "Nadin Amizah");
        assert_eq!(first_artist("Tulus"), "Tulus");
        assert_eq!(first_artist("A feat. B"), "A");
    }

    #[test]
    fn hasil_pencarian_tersinkron_dan_durasi_terdekat() {
        let results = vec![
            json!({ "id": 1, "duration": 4, "syncedLyrics": "[00:01.00]a" }),
            json!({ "id": 2, "duration": 250, "plainLyrics": "b" }),
            json!({ "id": 3, "duration": 262, "syncedLyrics": "[00:01.00]c" }),
            json!({ "id": 4, "duration": 243, "syncedLyrics": "[00:01.00]d" }),
        ];
        assert_eq!(pick_best(&results, Some(242_000.0)).unwrap()["id"], 4);
        assert_eq!(pick_best(&results[..2], Some(251_000.0)).unwrap()["id"], 2);
        assert_eq!(pick_best(&[], Some(1000.0)), None);
    }

    #[test]
    fn bentuk_lirik_untuk_tampilan() {
        assert_eq!(to_lyrics(&json!({ "syncedLyrics": "[00:01.00]Halo" })), Some(json!({ "synced": true, "lines": [{ "t": 1000, "text": "Halo" }] })));
        assert_eq!(
            to_lyrics(&json!({ "plainLyrics": "Satu\nDua" })),
            Some(json!({ "synced": false, "lines": [{ "t": 0, "text": "Satu" }, { "t": 0, "text": "Dua" }] }))
        );
        assert_eq!(to_lyrics(&json!({ "instrumental": true })), Some(json!({ "instrumental": true, "synced": false, "lines": [] })));
        assert_eq!(to_lyrics(&Value::Null), None);
        assert_eq!(to_lyrics(&json!({ "plainLyrics": "" })), None);
    }
}
