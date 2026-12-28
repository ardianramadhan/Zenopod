// Server hook lokal: hooks/kapsul-hook.js (atau Zenopod.exe --zenopod-hook) mengirim event ke sini.
// Port dari startServer di lib/claude.js: hanya 127.0.0.1:47821, header x-kapsul-token harus sama dengan
// file hook-token di folder data.
// /claude            → event biasa, langsung dijawab 204.
// /claude/permission → ditahan sampai ada keputusan, dijawab {"decision": "allow"|"deny"|null}.
// Ditulis langsung di atas TcpStream (bukan tiny_http) supaya bisa tahu kapan hook berhenti menunggu.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;
use tauri::AppHandle;

pub const PORT: u16 = 47821;
const MAX_BODY: usize = 1_000_000;

pub fn token_file() -> std::path::PathBuf {
    crate::core::data_dir().join("hook-token")
}

pub fn ensure_token() -> String {
    let file = token_file();
    if let Ok(existing) = std::fs::read_to_string(&file) {
        let existing = existing.trim();
        if !existing.is_empty() {
            return existing.to_string();
        }
    }
    let mut bytes = [0u8; 24];
    let _ = getrandom::getrandom(&mut bytes);
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&file, &token) {
        eprintln!("[zenopod] token hook Claude tidak bisa ditulis: {e}");
    }
    token
}

pub fn start(app: AppHandle) {
    let token = ensure_token();
    let listener = match TcpListener::bind(("127.0.0.1", PORT)) {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("[zenopod] Server hook Claude tidak bisa dibuka: {e}");
            return;
        }
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let app = app.clone();
            let token = token.clone();
            std::thread::spawn(move || handle(&app, stream, &token));
        }
    });
}

pub struct Request {
    pub method: String,
    pub path: String,
    pub token: String,
    pub body: Vec<u8>,
}

// Baca satu permintaan HTTP sederhana (header + body sepanjang content-length). None = rusak / terlalu besar.
pub fn read_request(stream: &mut impl Read) -> Option<Request> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if data.len() > 64 * 1024 {
            return None;
        }
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let path = first.next()?.to_string();
    let mut token = String::new();
    let mut length = 0usize;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else { continue };
        match name.trim().to_ascii_lowercase().as_str() {
            "x-kapsul-token" => token = value.trim().to_string(),
            "content-length" => length = value.trim().parse().ok()?,
            _ => {}
        }
    }
    if length > MAX_BODY {
        return None;
    }
    let mut body = data[head_end + 4..].to_vec();
    while body.len() < length {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(length);
    Some(Request { method, path, token, body })
}

fn reply(stream: &mut TcpStream, status: &str, body: Option<&str>) {
    let response = match body {
        Some(body) => format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        ),
        None => format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"),
    };
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

// Hook sudah berhenti (Claude dibatalkan / waktu habis): soket ditutup dari seberang.
fn closed(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let gone = match stream.peek(&mut [0u8; 1]) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
    };
    let _ = stream.set_nonblocking(false);
    gone
}

fn handle(app: &AppHandle, mut stream: TcpStream, token: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let Some(request) = read_request(&mut stream) else { return };
    let known = request.path == "/claude" || request.path == "/claude/permission";
    if request.method != "POST" || !known || request.token != token {
        reply(&mut stream, "404 Not Found", None);
        return;
    }
    let message = serde_json::from_slice::<Value>(&request.body).ok();
    let data = |m: &Value| if m["data"].is_null() { json!({}) } else { m["data"].clone() };

    if request.path == "/claude/permission" {
        let decision = match &message {
            Some(m) => super::permission(app, &data(m), || closed(&stream)),
            None => None,
        };
        let body = json!({ "decision": decision }).to_string();
        reply(&mut stream, "200 OK", Some(&body));
        return;
    }

    reply(&mut stream, "204 No Content", None);
    if let Some(m) = message {
        super::on_event(app, &super::text::js_text(&m["event"]), &data(&m));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hook_request() {
        let body = r#"{"event":"Stop","data":{}}"#;
        let raw = format!("POST /claude HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Kapsul-Token: abc\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        let request = read_request(&mut raw.as_bytes()).unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/claude");
        assert_eq!(request.token, "abc");
        assert_eq!(request.body, body.as_bytes());
    }

    #[test]
    fn rejects_broken_or_huge_requests() {
        assert!(read_request(&mut "POST /claude HTTP/1.1\r\n".as_bytes()).is_none());
        let huge = "POST /claude HTTP/1.1\r\ncontent-length: 2000000\r\n\r\n";
        assert!(read_request(&mut huge.as_bytes()).is_none());
    }
}
