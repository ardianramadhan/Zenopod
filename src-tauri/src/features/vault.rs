// Brankas credential. main.js: Brankas credential; lib/vault.js.
// Isi dienkripsi dengan akun Windows (crate::secure, kompatibel safeStorage Electron) tanpa kata sandi tambahan:
// vault.json milik versi Electron tetap terbuka, dan sebaliknya. Renderer menerima daftar tanpa nilai rahasia;
// nilai rahasia hanya dikirim saat diminta (lihat / salin).

use super::Feature;
use crate::core::{self, arg, arg_num, arg_str};
use base64::Engine;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::AppHandle;

const VERSION: i64 = 2;
// Nilai yang disalin dihapus dari clipboard setelah ini.
const CLIP_MS: u64 = 30_000;
const KINDS: [&str; 6] = ["api", "login", "db", "server", "env", "other"];
const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

struct State {
    entries: Vec<Value>,
    // false = enkripsi sistem tidak tersedia / file tidak bisa dibuka (tidak menyimpan apa pun).
    ready: bool,
}

static STATE: Mutex<State> = Mutex::new(State { entries: Vec::new(), ready: false });
static CLIP_GEN: AtomicU64 = AtomicU64::new(0);

pub struct Vault;

impl Feature for Vault {
    fn name(&self) -> &'static str {
        "vault"
    }

    // Dibaca sekali di awal supaya island langsung terisi.
    fn start(&self, app: &AppHandle) {
        read();
        send_vault(app);
    }

    fn ready(&self, app: &AppHandle) {
        send_vault(app);
    }

    fn invoke(&self, app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        Some(match channel {
            "vault:save" => save(app, &arg(args, 0)),
            "vault:delete" => delete(app, &arg_str(args, 0)),
            "vault:reveal" => value(&arg_str(args, 0), arg_num(args, 1)).map(Value::String).unwrap_or(Value::Null),
            "vault:copy" => copy(&arg_str(args, 0), arg_num(args, 1)),
            _ => return None,
        })
    }
}

// ---------- Format file (lib/vault.js) ----------

// encrypt(teks) → byte terenkripsi. { v: 2, data: base64 }.
pub fn seal(entries: &[Value], encrypt: impl Fn(&str) -> Option<Vec<u8>>) -> Option<Value> {
    let text = serde_json::to_string(entries).ok()?;
    Some(json!({ "v": VERSION, "data": B64.encode(encrypt(&text)?) }))
}

// Isi file → daftar entri; None bila file rusak / bukan milik akun ini.
pub fn unseal(file: &Value, decrypt: impl Fn(&[u8]) -> Option<String>) -> Option<Vec<Value>> {
    if file["v"].as_i64() != Some(VERSION) {
        return None;
    }
    let bytes = B64.decode(file["data"].as_str()?).ok()?;
    match serde_json::from_str::<Value>(&decrypt(&bytes)?).ok()? {
        Value::Array(entries) => Some(entries),
        _ => None,
    }
}

// Nama variabel .env: [A-Za-z_][A-Za-z0-9_.-]*, lalu "=" (spasi boleh di sekitarnya).
fn env_pair(line: &str) -> Option<(&str, &str)> {
    let mut chars = line.char_indices();
    let (_, first) = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let end = chars.find(|(_, c)| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))).map(|(i, _)| i).unwrap_or(line.len());
    let rest = line[end..].trim_start().strip_prefix('=')?;
    Some((&line[..end], rest))
}

// Isi file .env → baris { label, value, secret }. Komentar & baris kosong dilewati, tanda kutip dibuang.
pub fn parse_env(text: &str) -> Vec<Value> {
    let mut fields = Vec::new();
    for raw in text.split('\n') {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // "export NAMA=..." — tapi "export=1" adalah variabel bernama export.
        let exported = line
            .strip_prefix("export")
            .filter(|rest| rest.starts_with(char::is_whitespace))
            .and_then(|rest| env_pair(rest.trim_start()));
        let Some((label, value)) = exported.or_else(|| env_pair(line)) else { continue };
        let mut value = value.trim();
        if (value.starts_with('"') && value.ends_with('"')) || (value.starts_with('\'') && value.ends_with('\'')) {
            value = if value.len() >= 2 { &value[1..value.len() - 1] } else { "" };
        }
        fields.push(json!({ "label": label, "value": value, "secret": true }));
    }
    fields
}

// ---------- Entri ----------

// String(value ?? '') ala JavaScript.
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(js_string).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
        other => other.to_string(),
    }
}

fn clip(value: &Value, max: usize) -> String {
    js_string(value).chars().take(max).collect()
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

// Number.isInteger(field.from) → indeks field lama.
fn integer(value: &Value) -> Option<i64> {
    let n = value.as_f64()?;
    (n.fract() == 0.0).then_some(n as i64)
}

// Entri dari renderer: field rahasia yang dikosongkan saat edit memakai nilai lama.
pub fn clean_entry(input: &Value, old: Option<&Value>, id: String, now: i64) -> Value {
    let kind = input["kind"].as_str().filter(|k| KINDS.contains(k)).unwrap_or("other");
    let empty = Vec::new();
    let mut fields: Vec<Value> = input["fields"]
        .as_array()
        .unwrap_or(&empty)
        .iter()
        .take(60)
        .map(|field| {
            let previous = integer(&field["from"])
                .filter(|i| *i >= 0)
                .and_then(|i| old.and_then(|o| o["fields"].get(i as usize)));
            let given = &field["value"];
            let value = if given.is_null() || (given == "" && previous.is_some()) {
                previous.map(|p| p["value"].clone()).filter(|v| !v.is_null()).unwrap_or_else(|| json!(""))
            } else {
                json!(clip(given, 10_000))
            };
            let label = clip(&field["label"], 60).trim().to_string();
            json!({
                "label": if label.is_empty() { "Nilai".to_string() } else { label },
                "value": value,
                "secret": field["secret"] != json!(false),
            })
        })
        .collect();
    if kind == "env" && truthy(&input["envText"]) {
        fields.extend(parse_env(&clip(&input["envText"], 100_000)));
        fields.truncate(200);
    }
    fields.retain(|field| field["value"] != "" || truthy(&field["label"]));
    let title = clip(&input["title"], 80).trim().to_string();
    json!({
        "id": old.map(|o| o["id"].clone()).unwrap_or_else(|| json!(id)),
        "title": if title.is_empty() { "Tanpa judul".to_string() } else { title },
        "kind": kind,
        "url": clip(&input["url"], 300).trim(),
        "note": clip(&input["note"], 2000),
        "fields": fields,
        "createdAt": old.map(|o| o["createdAt"].clone()).filter(|v| !v.is_null()).unwrap_or_else(|| json!(now)),
        "updatedAt": now,
    })
}

// Untuk renderer: nilai field rahasia diganti null.
pub fn public_entry(entry: &Value) -> Value {
    let fields: Vec<Value> = entry["fields"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|f| json!({ "label": f["label"], "secret": f["secret"], "value": if truthy(&f["secret"]) { Value::Null } else { f["value"].clone() } }))
                .collect()
        })
        .unwrap_or_default();
    let or_empty = |v: &Value| if truthy(v) { v.clone() } else { json!("") };
    json!({
        "id": entry["id"],
        "title": entry["title"],
        "kind": entry["kind"],
        "url": or_empty(&entry["url"]),
        "note": or_empty(&entry["note"]),
        "updatedAt": entry["updatedAt"],
        "fields": fields,
    })
}

// ---------- File ----------

fn path() -> PathBuf {
    core::data_dir().join("vault.json")
}

fn read() {
    let mut state = STATE.lock().unwrap();
    state.ready = crate::secure::available();
    if !state.ready {
        return;
    }
    let file = path();
    // Belum ada brankas (atau bukan JSON, seperti versi Electron: dianggap kosong).
    let Some(content) = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return };
    match unseal(&content, crate::secure::decrypt) {
        Some(entries) => state.entries = entries,
        None => set_aside(&mut state, &file),
    }
}

// Milik akun/komputer lain atau rusak: jangan ditimpa, simpan cadangan dan mulai kosong.
fn set_aside(state: &mut State, file: &PathBuf) {
    let backup = PathBuf::from(format!("{}.unreadable-{}", file.display(), core::now_ms()));
    if std::fs::rename(file, backup).is_err() {
        state.ready = false;
    }
}

// Tulis ke file sementara lalu ganti nama: brankas tidak pernah setengah tertulis.
fn write(entries: &[Value]) -> bool {
    let Some(sealed) = seal(entries, crate::secure::encrypt) else { return false };
    let file = path();
    let tmp = PathBuf::from(format!("{}.tmp", file.display()));
    let written = std::fs::write(&tmp, sealed.to_string()).and_then(|_| std::fs::rename(&tmp, &file));
    if let Err(error) = &written {
        eprintln!("[zenopod] brankas gagal disimpan: {error}");
    }
    written.is_ok()
}

fn send_vault(app: &AppHandle) {
    let state = STATE.lock().unwrap();
    let entries: Vec<Value> = state.entries.iter().map(public_entry).collect();
    core::emit(app, "kapsul:vault", json!({ "ready": state.ready, "entries": entries }));
}

// ---------- Kanal ----------

fn save(app: &AppHandle, input: &Value) -> Value {
    let (id, ok) = {
        let mut state = STATE.lock().unwrap();
        if !state.ready {
            return json!({ "ok": false, "error": "Enkripsi sistem tidak tersedia, brankas tidak bisa menyimpan." });
        }
        let wanted = truthy(&input["id"]).then(|| js_string(&input["id"]));
        let old = wanted.and_then(|id| state.entries.iter().find(|e| e["id"] == json!(id)).cloned());
        let entry = clean_entry(input, old.as_ref(), core::new_id(), core::now_ms());
        let id = entry["id"].clone();
        match &old {
            Some(old) => {
                for e in state.entries.iter_mut().filter(|e| e["id"] == old["id"]) {
                    *e = entry.clone();
                }
            }
            None => state.entries.insert(0, entry),
        }
        (id, write(&state.entries))
    };
    send_vault(app);
    if ok {
        json!({ "ok": true, "id": id })
    } else {
        json!({ "ok": false, "error": "Brankas gagal disimpan ke disk." })
    }
}

fn delete(app: &AppHandle, id: &str) -> Value {
    let ok = {
        let mut state = STATE.lock().unwrap();
        if !state.ready {
            return json!({ "ok": false });
        }
        state.entries.retain(|e| e["id"] != json!(id));
        write(&state.entries)
    };
    send_vault(app);
    json!({ "ok": ok })
}

fn value(id: &str, index: f64) -> Option<String> {
    if !(index >= 0.0 && index.fract() == 0.0) {
        return None;
    }
    let state = STATE.lock().unwrap();
    let field = state.entries.iter().find(|e| e["id"] == json!(id))?["fields"].get(index as usize)?;
    match &field["value"] {
        Value::Null => None,
        v => Some(js_string(v)),
    }
}

// Tidak masuk riwayat klip Zenopod, dan dihapus dari clipboard setelah 30 detik (kalau belum diganti).
fn copy(id: &str, index: f64) -> Value {
    let Some(value) = value(id, index) else { return json!({ "ok": false }) };
    super::clipboard::ignore(&value);
    super::clipboard::write_text(&value);
    let gen = CLIP_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(CLIP_MS));
        if CLIP_GEN.load(Ordering::SeqCst) != gen {
            return;
        }
        if let Ok(mut board) = arboard::Clipboard::new() {
            if board.get_text().ok().as_deref() == Some(value.as_str()) {
                let _ = board.clear();
            }
        }
    });
    json!({ "ok": true, "clearIn": CLIP_MS / 1000 })
}

#[cfg(test)]
mod tests {
    // Port test/vault.test.js. Pengganti safeStorage: AES-GCM dengan kunci acak per "akun".
    use super::*;
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Nonce};

    struct Account(Aes256Gcm);

    fn account() -> Account {
        let mut key = [0u8; 32];
        getrandom::getrandom(&mut key).unwrap();
        Account(Aes256Gcm::new_from_slice(&key).unwrap())
    }

    impl Account {
        fn encrypt(&self, text: &str) -> Option<Vec<u8>> {
            let mut nonce = [0u8; 12];
            getrandom::getrandom(&mut nonce).ok()?;
            let mut out = nonce.to_vec();
            out.extend(self.0.encrypt(Nonce::from_slice(&nonce), text.as_bytes()).ok()?);
            Some(out)
        }
        fn decrypt(&self, data: &[u8]) -> Option<String> {
            let plain = self.0.decrypt(Nonce::from_slice(data.get(..12)?), &data[12..]).ok()?;
            String::from_utf8(plain).ok()
        }
    }

    fn entry() -> Value {
        json!({ "id": "a", "title": "Stripe", "kind": "api", "fields": [{ "label": "Secret key", "value": "sk_live_123", "secret": true }] })
    }

    #[test]
    fn simpan_lalu_buka_dengan_akun_yang_sama() {
        let me = account();
        let file = seal(&[entry()], |t| me.encrypt(t)).unwrap();
        assert_eq!(unseal(&file, |d| me.decrypt(d)), Some(vec![entry()]));
    }

    #[test]
    fn akun_lain_tidak_bisa_membuka() {
        let (me, other) = (account(), account());
        let file = seal(&[entry()], |t| me.encrypt(t)).unwrap();
        assert_eq!(unseal(&file, |d| other.decrypt(d)), None);
    }

    #[test]
    fn file_tidak_memuat_teks_rahasia_maupun_nama_entri() {
        let me = account();
        let text = seal(&[entry()], |t| me.encrypt(t)).unwrap().to_string();
        assert!(!text.contains("sk_live_123"));
        assert!(!text.contains("Stripe"));
    }

    #[test]
    fn file_rusak_atau_versi_lain() {
        let me = account();
        assert_eq!(unseal(&json!({ "v": 1, "data": "x" }), |d| me.decrypt(d)), None);
        assert_eq!(unseal(&Value::Null, |d| me.decrypt(d)), None);
    }

    #[test]
    fn parse_env_kutip_dibuang_komentar_dilewati() {
        let fields = parse_env("# komentar\nDB_HOST=localhost\nexport API_KEY=\"abc 123\"\n\nSECRET='x=y'\nbukan baris env");
        assert_eq!(
            fields,
            vec![
                json!({ "label": "DB_HOST", "value": "localhost", "secret": true }),
                json!({ "label": "API_KEY", "value": "abc 123", "secret": true }),
                json!({ "label": "SECRET", "value": "x=y", "secret": true }),
            ]
        );
        assert_eq!(parse_env("export=1\r\n")[0]["label"], "export");
    }

    #[test]
    fn edit_field_rahasia_kosong_memakai_nilai_lama() {
        let old = json!({ "id": "a", "createdAt": 5, "fields": [{ "label": "Key", "value": "lama", "secret": true }] });
        let input = json!({ "id": "a", "title": "  ", "kind": "aneh", "fields": [{ "label": "", "value": "", "from": 0 }, { "label": "B", "value": "baru", "secret": false }] });
        let entry = clean_entry(&input, Some(&old), "baru-id".into(), 9);
        assert_eq!(entry["id"], "a");
        assert_eq!(entry["title"], "Tanpa judul");
        assert_eq!(entry["kind"], "other");
        assert_eq!(entry["createdAt"], 5);
        assert_eq!(entry["fields"][0], json!({ "label": "Nilai", "value": "lama", "secret": true }));
        let public = public_entry(&entry);
        assert_eq!(public["fields"][0]["value"], Value::Null);
        assert_eq!(public["fields"][1]["value"], "baru");
    }
}
