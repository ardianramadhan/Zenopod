// Hook Claude Code tanpa Node: Zenopod.exe --zenopod-hook <Event>, data hook di stdin (JSON).
// Port dari hooks/kapsul-hook.js. Meneruskan event ke server hook Zenopod (127.0.0.1:47821) lalu keluar.
// Hanya PermissionRequest yang menulis ke stdout (keputusan Izinkan/Tolak); event lain diam karena output
// UserPromptSubmit masuk ke konteks Claude. Selalu exit 0, jadi Claude tetap jalan walau Zenopod sedang mati.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

const PORT: u16 = 47821;

fn token() -> String {
    let file = zenopod_lib::core::data_dir().join("hook-token");
    std::fs::read_to_string(file).map(|t| t.trim().to_string()).unwrap_or_default()
}

// stdin yang tidak pernah ditutup = kirim apa adanya setelah 1,5 dtk.
fn read_stdin() -> String {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = String::new();
        let _ = std::io::stdin().read_to_string(&mut input);
        let _ = tx.send(input);
    });
    rx.recv_timeout(Duration::from_millis(1500)).unwrap_or_default()
}

// POST ke server hook; None = Zenopod mati / waktu habis.
fn post(path: &str, body: &str, timeout: Duration) -> Option<String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], PORT));
    let mut stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\ncontent-type: application/json\r\nx-kapsul-token: {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        token(),
        body.len()
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).ok()?;
    let reply = String::from_utf8_lossy(&reply);
    let (_, body) = reply.split_once("\r\n\r\n")?;
    Some(body.to_string())
}

// Jawaban server → output hook PermissionRequest. Tanpa keputusan = tidak mencetak apa pun, sehingga
// Claude Code menampilkan dialog izin biasa di terminal.
pub fn decision_output(reply: &str) -> Option<String> {
    let decision = serde_json::from_str::<Value>(reply).ok()?["decision"].as_str()?.to_string();
    let decision = match decision.as_str() {
        "allow" => json!({ "behavior": "allow" }),
        "deny" => json!({ "behavior": "deny", "reason": "Ditolak dari Zenopod." }),
        _ => return None,
    };
    Some(json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } }).to_string())
}

pub fn run(event: &str) {
    let input = read_stdin();
    // Data rusak: tetap kirim nama event saja.
    let data = serde_json::from_str::<Value>(if input.trim().is_empty() { "{}" } else { &input }).unwrap_or_else(|_| json!({}));
    // PermissionRequest menunggu kamu menekan Izinkan/Tolak di Zenopod (maks. ~100 dtk).
    let asking = event == "PermissionRequest";
    let body = json!({ "event": event, "data": data }).to_string();
    let (path, timeout) = if asking { ("/claude/permission", Duration::from_secs(100)) } else { ("/claude", Duration::from_millis(800)) };
    let reply = post(path, &body, timeout);
    if asking {
        if let Some(output) = reply.as_deref().and_then(decision_output) {
            let mut stdout = std::io::stdout();
            let _ = stdout.write_all(output.as_bytes());
            let _ = stdout.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_output() {
        let allow: Value = serde_json::from_str(&decision_output(r#"{"decision":"allow"}"#).unwrap()).unwrap();
        assert_eq!(allow["hookSpecificOutput"]["decision"]["behavior"], "allow");
        let deny: Value = serde_json::from_str(&decision_output(r#"{"decision":"deny"}"#).unwrap()).unwrap();
        assert_eq!(deny["hookSpecificOutput"]["decision"]["reason"], "Ditolak dari Zenopod.");
        assert_eq!(deny["hookSpecificOutput"]["hookEventName"], "PermissionRequest");
        assert!(decision_output(r#"{"decision":null}"#).is_none());
        assert!(decision_output("rusak").is_none());
    }
}
