// Teks untuk kartu & daftar aktivitas Claude: pesan terakhir dari transcript, markdown → paragraf pendek,
// label & rincian tool. Port dari lib/claude.js (lastAssistantText, plain, toolLabel, toolDetail).

use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};

// Nilai JSON → teks seperti String(x) di JS (null / tidak ada = kosong).
pub fn js_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

// Truthy ala JS: "" / 0 / false / null = tidak.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

// path.basename versi Windows: pemisah / atau \, garis miring di akhir diabaikan.
pub fn basename(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().unwrap_or("").to_string()
}

// Potong ke `max` karakter dengan elipsis (dipakai plain & clip).
fn shorten(clean: String, max: usize) -> String {
    if clean.chars().count() <= max {
        return clean;
    }
    let cut: String = clean.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

// \s+ → satu spasi, lalu trim.
fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ```blok kode``` → spasi (blok tanpa penutup dibiarkan, backticknya dibuang langkah berikutnya).
fn strip_code_blocks(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        let Some(len) = rest[start + 3..].find("```") else { break };
        out.push_str(&rest[..start]);
        out.push(' ');
        rest = &rest[start + 3 + len + 3..];
    }
    out.push_str(rest);
    out
}

// [teks](alamat) → teks, seperti /\[([^\]]+)\]\([^)]+\)/g.
fn strip_links(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            let close = chars[i + 1..].iter().position(|&c| c == ']').map(|p| i + 1 + p);
            if let Some(j) = close.filter(|&j| j > i + 1 && chars.get(j + 1) == Some(&'(')) {
                let end = chars[j + 2..].iter().position(|&c| c == ')').map(|p| j + 2 + p);
                if let Some(k) = end.filter(|&k| k > j + 2) {
                    out.extend(&chars[i + 1..j]);
                    i = k + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

// Teks markdown → satu paragraf pendek untuk kartu.
pub fn plain(text: &str, max: usize) -> String {
    let no_code = strip_code_blocks(text);
    let no_marks: String = no_code.chars().filter(|c| !matches!(c, '`' | '*' | '_' | '#' | '>' | '|')).collect();
    shorten(squash(&strip_links(&no_marks)), max)
}

// Perintah/pola ditampilkan apa adanya (hanya spasi dirapikan) — penting untuk keputusan izin.
fn clip(text: &str, max: usize) -> String {
    shorten(squash(text), max)
}

// new URL(x).host: nama host (+ port bila bukan bawaan); alamat tidak valid = kosong.
fn url_host(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return String::new() };
    let valid_scheme = scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !valid_scheme {
        return String::new();
    }
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("").to_lowercase();
    let default_port = match scheme.to_lowercase().as_str() {
        "http" | "ws" => ":80",
        "https" | "wss" => ":443",
        "ftp" => ":21",
        _ => "",
    };
    match host.strip_suffix(default_port) {
        Some(bare) if !default_port.is_empty() => bare.to_string(),
        _ => host,
    }
}

// Rincian singkat tool untuk daftar aktivitas & kartu izin: perintah, nama file, pola, atau alamat.
pub fn tool_detail(tool: &str, input: &Value, max: usize) -> String {
    let field = |key: &str| js_text(&input[key]);
    match tool {
        "Bash" | "PowerShell" => clip(&field("command"), max),
        "Read" | "Edit" | "Write" | "NotebookEdit" => {
            let path = if input["file_path"].is_null() { &input["notebook_path"] } else { &input["file_path"] };
            if truthy(path) {
                basename(&js_text(path))
            } else {
                String::new()
            }
        }
        "Grep" | "Glob" => clip(&field("pattern"), 60),
        "WebFetch" => url_host(&field("url")),
        "WebSearch" => clip(&field("query"), 60),
        "Task" | "Agent" => clip(&field("description"), 60),
        _ => String::new(),
    }
}

pub fn tool_label(tool: &str) -> String {
    if tool.is_empty() {
        return "Berpikir".into();
    }
    if tool.starts_with("mcp__") {
        return format!("Memakai {}", tool.split("__").nth(1).unwrap_or(""));
    }
    let label = match tool {
        "Read" => "Membaca file",
        "Edit" | "Write" | "NotebookEdit" => "Menulis kode",
        "Bash" | "PowerShell" => "Menjalankan perintah",
        "Grep" | "Glob" => "Mencari",
        "WebFetch" | "WebSearch" => "Browsing",
        "Task" | "Agent" => "Mengutus agen",
        "TodoWrite" => "Menyusun rencana",
        other => other,
    };
    label.to_string()
}

// Pesan terakhir Claude dari transcript JSONL (dibaca 512 KB terakhir saja).
pub fn last_assistant_text(transcript: &str) -> String {
    if transcript.is_empty() {
        return String::new();
    }
    let Ok(mut file) = std::fs::File::open(transcript) else { return String::new() };
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let length = size.min(512 * 1024);
    let mut buffer = Vec::with_capacity(length as usize);
    if file.seek(SeekFrom::Start(size - length)).is_err() || file.take(length).read_to_end(&mut buffer).is_err() {
        return String::new();
    }
    last_assistant_in(&String::from_utf8_lossy(&buffer))
}

fn last_assistant_in(text: &str) -> String {
    for line in text.split('\n').rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
        if entry["type"] != "assistant" {
            continue;
        }
        let Some(parts) = entry["message"]["content"].as_array() else { continue };
        let joined = parts
            .iter()
            .filter(|part| part["type"] == "text")
            .map(|part| js_text(&part["text"]))
            .collect::<Vec<_>>()
            .join(" ");
        let joined = joined.trim();
        if !joined.is_empty() {
            return joined.to_string();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plain_strips_markdown() {
        assert_eq!(plain("## Selesai\n\n**Tes** lulus, lihat [docs](https://x.dev/a).", 220), "Selesai Tes lulus, lihat docs.");
        assert_eq!(plain("Kode:\n```rust\nfn main() {}\n```\nberes", 220), "Kode: beres");
        assert_eq!(plain("`npm test` | > kutip", 220), "npm test kutip");
        assert_eq!(plain("[](x) [a]b [c](d", 220), "[](x) [a]b [c](d");
    }

    #[test]
    fn plain_truncates_with_ellipsis() {
        assert_eq!(plain("satu dua tiga empat", 10), "satu dua…");
        assert_eq!(plain("pendek", 10), "pendek");
        assert_eq!(plain("abcdefghij", 10), "abcdefghij");
    }

    #[test]
    fn labels() {
        assert_eq!(tool_label(""), "Berpikir");
        assert_eq!(tool_label("Edit"), "Menulis kode");
        assert_eq!(tool_label("mcp__github__create_issue"), "Memakai github");
        assert_eq!(tool_label("Lainnya"), "Lainnya");
    }

    #[test]
    fn details() {
        assert_eq!(tool_detail("Bash", &json!({ "command": "npm   run\n test" }), 80), "npm run test");
        assert_eq!(tool_detail("Edit", &json!({ "file_path": "C:\\proj\\src\\main.rs" }), 80), "main.rs");
        assert_eq!(tool_detail("NotebookEdit", &json!({ "notebook_path": "/a/b/nb.ipynb" }), 80), "nb.ipynb");
        assert_eq!(tool_detail("WebFetch", &json!({ "url": "https://Docs.rs:443/x?y" }), 80), "docs.rs");
        assert_eq!(tool_detail("WebFetch", &json!({ "url": "http://localhost:3000/" }), 80), "localhost:3000");
        assert_eq!(tool_detail("WebFetch", &json!({ "url": "bukan url" }), 80), "");
        assert_eq!(tool_detail("Grep", &json!({}), 80), "");
        assert_eq!(tool_detail("Unknown", &json!({ "command": "x" }), 80), "");
        let long = "a ".repeat(100);
        assert_eq!(tool_detail("Bash", &json!({ "command": long }), 10).chars().count(), 10);
    }

    #[test]
    fn last_assistant_from_jsonl() {
        let log = [
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Lama"}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Baru"},{"type":"tool_use"},{"type":"text","text":"sekali "}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use"}]}}"#,
            r#"{"type":"user","message":{"content":"halo"}}"#,
            "rusak {",
        ]
        .join("\n");
        assert_eq!(last_assistant_in(&log), "Baru sekali");
        assert_eq!(last_assistant_text(""), "");
        assert_eq!(last_assistant_text("Z:\\tidak\\ada.jsonl"), "");
    }

    #[test]
    fn basenames() {
        assert_eq!(basename("C:\\Project\\kapsul\\"), "kapsul");
        assert_eq!(basename("/home/a/b"), "b");
        assert_eq!(basename("tunggal"), "tunggal");
    }
}
