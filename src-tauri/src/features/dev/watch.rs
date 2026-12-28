// Pantau server lokal (HTTP/TCP) dan status Git project. Semua lokal, tanpa layanan luar.
// Port dari lib/devwatch.js. service: { name, type: 'http'|'tcp', target: 'http://crm.localhost:3000' | '127.0.0.1:5433' }
// hasil: { status: 'up'|'error'|'down', detail, ms }

use serde_json::{json, Value};
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

// Kode error ala Node (detail kartu sama dengan versi Electron).
fn error_code(error: &std::io::Error) -> String {
    match error.kind() {
        ErrorKind::ConnectionRefused => "Mati".into(),
        ErrorKind::ConnectionReset => "ECONNRESET".into(),
        ErrorKind::ConnectionAborted => "ECONNABORTED".into(),
        ErrorKind::AddrNotAvailable => "EADDRNOTAVAIL".into(),
        ErrorKind::HostUnreachable => "EHOSTUNREACH".into(),
        ErrorKind::NetworkUnreachable => "ENETUNREACH".into(),
        _ => "Error".into(),
    }
}

enum Connect {
    Ok(TcpStream),
    Timeout,
    Failed(String),
}

// Coba tiap alamat hasil resolve (mis. localhost → ::1 lalu 127.0.0.1).
fn connect(host: &str, port: u16, timeout: Duration) -> Connect {
    let addrs: Vec<SocketAddr> = match (host, port).to_socket_addrs() {
        Ok(addrs) => addrs.collect(),
        Err(_) => return Connect::Failed("ENOTFOUND".into()),
    };
    let mut last = Connect::Failed("ENOTFOUND".into());
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => return Connect::Ok(stream),
            Err(e) if e.kind() == ErrorKind::TimedOut || e.kind() == ErrorKind::WouldBlock => last = Connect::Timeout,
            Err(e) => last = Connect::Failed(error_code(&e)),
        }
    }
    last
}

// "host:port" atau "port" saja (host bawaan 127.0.0.1).
pub fn parse_tcp(target: &str) -> (String, Option<u16>) {
    let (host, port) = match target.contains(':') {
        true => {
            let mut parts = target.split(':');
            (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string())
        }
        false => ("127.0.0.1".to_string(), target.to_string()),
    };
    let host = if host.is_empty() { "127.0.0.1".to_string() } else { host };
    (host, port.trim().parse::<u16>().ok().filter(|p| *p > 0))
}

fn check_tcp(target: &str) -> Value {
    let (host, port) = parse_tcp(target);
    let Some(port) = port else { return json!({ "status": "down", "detail": "Port tidak valid" }) };
    let started = Instant::now();
    match connect(&host, port, Duration::from_secs(2)) {
        Connect::Ok(_) => json!({ "status": "up", "detail": "Terhubung", "ms": started.elapsed().as_millis() as u64 }),
        Connect::Timeout => json!({ "status": "down", "detail": "Tidak menjawab" }),
        Connect::Failed(code) => json!({ "status": "down", "detail": code }),
    }
}

pub struct Url {
    pub hostname: String,
    pub host: String,
    pub port: u16,
    pub path: String,
}

// Cukup untuk alamat server lokal: skema://host[:port]/jalur?kueri (fragmen dibuang).
pub fn parse_url(target: &str) -> Option<Url> {
    let (scheme, rest) = target.trim().split_once("://")?;
    if !scheme.chars().next()?.is_ascii_alphabetic() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    let split = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = rest[..split].rsplit('@').next().unwrap_or("").to_lowercase();
    let mut path = rest[split..].split('#').next().unwrap_or("").to_string();
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    let (hostname, port) = match authority.rfind(':').filter(|&i| !authority[i..].contains(']')) {
        Some(i) => (authority[..i].to_string(), authority[i + 1..].to_string()),
        None => (authority.clone(), String::new()),
    };
    if hostname.is_empty() {
        return None;
    }
    let port_num = if port.is_empty() { None } else { Some(port.parse::<u16>().ok()?) };
    let default = match scheme.to_lowercase().as_str() {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    };
    let host = match port_num.filter(|p| Some(*p) != default) {
        Some(p) => format!("{hostname}:{p}"),
        None => hostname.clone(),
    };
    // Seperti http.get versi Electron: tanpa port = 80 (juga untuk https).
    let port = port_num.filter(|p| Some(*p) != default).unwrap_or(80);
    Some(Url { hostname, host, port, path })
}

// Kode status dari baris pertama jawaban HTTP.
pub fn status_code(head: &[u8]) -> Option<u16> {
    let line = String::from_utf8_lossy(head);
    let mut parts = line.split_whitespace();
    if !parts.next()?.starts_with("HTTP/") {
        return None;
    }
    parts.next()?.parse().ok()
}

// *.localhost tidak selalu bisa di-resolve di Windows: hubungi 127.0.0.1 dengan header Host.
fn check_http(target: &str) -> Value {
    let Some(url) = parse_url(target) else { return json!({ "status": "down", "detail": "Alamat tidak valid" }) };
    let local = url.hostname == "localhost" || url.hostname.ends_with(".localhost");
    let host = if local { "127.0.0.1".to_string() } else { url.hostname.trim_matches(['[', ']']).to_string() };
    let timeout = Duration::from_secs(8);
    let slow = || json!({ "status": "error", "detail": "Lambat (> 8 dtk)" });
    let started = Instant::now();
    let mut stream = match connect(&host, url.port, timeout) {
        Connect::Ok(stream) => stream,
        Connect::Timeout => return slow(),
        Connect::Failed(code) => return json!({ "status": "down", "detail": code }),
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let request = format!("GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n", url.path, url.host);
    if let Err(e) = stream.write_all(request.as_bytes()) {
        return json!({ "status": "down", "detail": error_code(&e) });
    }
    let mut head = Vec::new();
    let mut chunk = [0u8; 512];
    while !head.contains(&b'\n') && head.len() < 8192 {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => head.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == ErrorKind::TimedOut || e.kind() == ErrorKind::WouldBlock => return slow(),
            Err(e) => return json!({ "status": "down", "detail": error_code(&e) }),
        }
    }
    let ms = started.elapsed().as_millis() as u64;
    match status_code(&head) {
        // Server menjawab = hidup; 5xx = hidup tapi error.
        Some(code) if code >= 500 => json!({ "status": "error", "detail": format!("Error {code}"), "ms": ms }),
        Some(_) => json!({ "status": "up", "detail": format!("{ms} ms"), "ms": ms }),
        None if head.is_empty() => json!({ "status": "down", "detail": "ECONNRESET" }),
        None => json!({ "status": "down", "detail": "HPE_INVALID_CONSTANT" }),
    }
}

pub fn check_service(service: &Value) -> Value {
    // String(service.target)
    let target = match &service["target"] {
        Value::String(s) => s.clone(),
        Value::Null => "undefined".into(),
        other => other.to_string(),
    };
    if service["type"] == "tcp" {
        check_tcp(&target)
    } else {
        check_http(&target)
    }
}

// ---------- Git ----------

pub fn parse_git_status(stdout: &str) -> Value {
    let mut branch = String::new();
    let mut upstream = Value::Null;
    let (mut ahead, mut behind, mut changed, mut untracked) = (0i64, 0i64, 0, 0);
    for line in stdout.split('\n') {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("# branch.head ") {
            branch = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("# branch.upstream ") {
            upstream = json!(rest.trim());
        } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
            let mut parts = rest.trim().split(' ');
            ahead = parts.next().and_then(|a| a.parse::<i64>().ok()).unwrap_or(0).abs();
            behind = parts.next().and_then(|b| b.parse::<i64>().ok()).unwrap_or(0).abs();
        } else if line.starts_with("? ") {
            untracked += 1;
        } else if ["1 ", "2 ", "u "].iter().any(|p| line.starts_with(p)) {
            changed += 1;
        }
    }
    json!({ "ok": true, "branch": branch, "upstream": upstream, "ahead": ahead, "behind": behind, "changed": changed, "untracked": untracked })
}

// git status dengan batas 8 dtk, tanpa jendela konsol.
pub fn git_status(dir: &str) -> Value {
    let not_repo = || json!({ "ok": false, "detail": "Bukan repo Git" });
    let mut command = Command::new("git");
    command.args(["-C", dir, "status", "--porcelain=v2", "--branch"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let Ok(mut child) = command.spawn() else { return not_repo() };
    let Some(mut stdout) = child.stdout.take() else { return not_repo() };
    // Dibaca di thread lain supaya pipa tidak penuh selama menunggu.
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let text = reader.join().unwrap_or_default();
    if ok {
        parse_git_status(&text)
    } else {
        not_repo()
    }
}

pub fn project_name(dir: &str) -> String {
    let trimmed = dir.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn parses_porcelain_v2() {
        let out = "# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -1\n1 .M N... 100644 100644 100644 a b src/x.rs\n2 R. N... 100644 100644 100644 a b R100 n\to\nu UU N... 1 2 3 4 a b c f\n? baru.txt\n? lagi.txt\n";
        let status = parse_git_status(out);
        assert_eq!(status, json!({ "ok": true, "branch": "main", "upstream": "origin/main", "ahead": 2, "behind": 1, "changed": 3, "untracked": 2 }));
        let fresh = parse_git_status("# branch.oid (initial)\n# branch.head master\n");
        assert_eq!(fresh["upstream"], Value::Null);
        assert_eq!(fresh["ahead"], 0);
    }

    #[test]
    fn names_and_targets() {
        assert_eq!(project_name("C:\\Project\\kapsul\\"), "kapsul");
        assert_eq!(project_name("/home/me/app"), "app");
        assert_eq!(parse_tcp("127.0.0.1:5433"), ("127.0.0.1".into(), Some(5433)));
        assert_eq!(parse_tcp("5432"), ("127.0.0.1".into(), Some(5432)));
        assert_eq!(parse_tcp(":6379"), ("127.0.0.1".into(), Some(6379)));
        assert_eq!(parse_tcp("db:x").1, None);
    }

    #[test]
    fn parses_urls() {
        let url = parse_url("http://crm.localhost:3000/api?x=1#top").unwrap();
        assert_eq!((url.hostname.as_str(), url.host.as_str(), url.port, url.path.as_str()), ("crm.localhost", "crm.localhost:3000", 3000, "/api?x=1"));
        let url = parse_url("http://Example.com").unwrap();
        assert_eq!((url.host.as_str(), url.port, url.path.as_str()), ("example.com", 80, "/"));
        assert!(parse_url("crm.localhost:3000").is_none());
        assert!(parse_url("http://host:99999").is_none());
        assert_eq!(status_code(b"HTTP/1.1 503 Service Unavailable\r\n"), Some(503));
        assert_eq!(status_code(b"SSH-2.0\r\n"), None);
    }

    // Server uji di 127.0.0.1 port acak: menjawab satu kode status.
    fn serve(code: u16) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(format!("HTTP/1.1 {code} X\r\ncontent-length: 0\r\n\r\n").as_bytes());
            }
        });
        port
    }

    #[test]
    fn checks_local_services() {
        let port = serve(200);
        let up = check_service(&json!({ "type": "http", "target": format!("http://app.localhost:{port}/") }));
        assert_eq!(up["status"], "up");
        assert!(up["detail"].as_str().unwrap().ends_with(" ms"));

        let port = serve(500);
        let broken = check_service(&json!({ "type": "http", "target": format!("http://localhost:{port}") }));
        assert_eq!(broken["status"], "error");
        assert_eq!(broken["detail"], "Error 500");

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let tcp = check_service(&json!({ "type": "tcp", "target": format!("127.0.0.1:{port}") }));
        assert_eq!(tcp["status"], "up");
        drop(listener);
        let down = check_service(&json!({ "type": "tcp", "target": format!("127.0.0.1:{port}") }));
        assert_eq!(down["status"], "down");

        assert_eq!(check_service(&json!({ "type": "http", "target": "bukan url" }))["detail"], "Alamat tidak valid");
    }
}
