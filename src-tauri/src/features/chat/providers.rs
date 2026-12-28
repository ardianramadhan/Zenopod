// Penyedia obrolan: Claude (Messages API), OpenAI (Chat Completions) dan Google Gemini (generateContent),
// langsung lewat HTTPS (tanpa SDK). Port lib/chat-providers.js + askClaude di lib/chat.js.
// Riwayat memakai bentuk yang sama untuk semua penyedia:
//   [{ role: 'user'|'assistant', content, files?: [{ name, mime, kind: 'image'|'pdf'|'text', data?, text? }] }]
// HTTP lewat `Fetch` supaya bisa diuji dengan jawaban palsu (lihat tests di bawah).

use super::tools::{call_tool, Runner, MAX_ROUNDS};
use regex::Regex;
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::sync::LazyLock;
use std::time::Duration;

pub struct Provider {
    pub id: &'static str,
    pub label: &'static str,
    pub short: &'static str,
    pub key_field: &'static str,
    pub model_field: &'static str,
    pub env: &'static str,
    pub key_prefixes: &'static [&'static str],
    pub key_hint: &'static str,
    pub key_error: &'static str,
    pub key_where: &'static str,
    pub custom_model: bool,
    pub models: &'static [(&'static str, &'static str)],
    pub default_model: &'static str,
}

impl Provider {
    pub fn key_ok(&self, key: &str) -> bool {
        self.key_prefixes.iter().any(|p| key.starts_with(p))
    }

    pub fn models_json(&self) -> Value {
        Value::Object(self.models.iter().map(|(id, label)| (id.to_string(), json!(label))).collect())
    }
}

// Model Claude (pilihan tetap, tanpa nama bebas).
pub const CLAUDE_MODELS: &[(&str, &str)] = &[
    ("claude-opus-5", "Claude Opus 5 (paling pintar)"),
    ("claude-sonnet-5", "Claude Sonnet 5 (seimbang)"),
    ("claude-haiku-4-5", "Claude Haiku 4.5 (paling cepat & murah)"),
];
pub const CLAUDE_DEFAULT: &str = "claude-opus-5";

pub static PROVIDERS: [Provider; 3] = [
    Provider {
        id: "anthropic",
        label: "Claude (Anthropic)",
        short: "Claude",
        key_field: "apiKeyEnc",
        model_field: "model",
        env: "ANTHROPIC_API_KEY",
        key_prefixes: &["sk-ant-"],
        key_hint: "sk-ant-…",
        key_error: "API key Claude diawali \"sk-ant-\".",
        key_where: "platform.claude.com › API Keys",
        custom_model: false,
        models: CLAUDE_MODELS,
        default_model: CLAUDE_DEFAULT,
    },
    Provider {
        id: "openai",
        label: "ChatGPT (OpenAI)",
        short: "ChatGPT",
        key_field: "openaiKeyEnc",
        model_field: "openaiModel",
        env: "OPENAI_API_KEY",
        key_prefixes: &["sk-"],
        key_hint: "sk-…",
        key_error: "API key OpenAI diawali \"sk-\".",
        key_where: "platform.openai.com › API keys",
        custom_model: true,
        models: &[
            ("gpt-5", "GPT-5 (paling pintar)"),
            ("gpt-5-mini", "GPT-5 mini (seimbang)"),
            ("gpt-5-nano", "GPT-5 nano (paling cepat & murah)"),
        ],
        default_model: "gpt-5-mini",
    },
    Provider {
        id: "gemini",
        label: "Gemini (Google)",
        short: "Gemini",
        key_field: "geminiKeyEnc",
        model_field: "geminiModel",
        env: "GEMINI_API_KEY",
        // Key AI Studio lama "AIza…", yang baru "AQ.…".
        key_prefixes: &["AIza", "AQ."],
        key_hint: "AIza… atau AQ.…",
        key_error: "API key Gemini diawali \"AIza\" atau \"AQ.\".",
        key_where: "aistudio.google.com › Get API key",
        custom_model: true,
        // Alias "-latest" selalu menunjuk ke versi terbaru, jadi tidak usang saat Google merilis model baru.
        models: &[
            ("gemini-flash-latest", "Gemini Flash terbaru (seimbang)"),
            ("gemini-pro-latest", "Gemini Pro terbaru (paling pintar, butuh paket berbayar)"),
            ("gemini-flash-lite-latest", "Gemini Flash-Lite terbaru (paling cepat & hemat)"),
        ],
        default_model: "gemini-flash-latest",
    },
];

pub fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

// Nama model bebas (untuk model baru): huruf, angka, titik, titik dua, garis.
pub fn valid_model(id: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w.:-]{2,80}$").unwrap());
    RE.is_match(id)
}

pub fn pick_model(p: &Provider, model: &str) -> String {
    if p.models.iter().any(|(id, _)| *id == model) || (p.custom_model && valid_model(model)) {
        return model.to_string();
    }
    p.default_model.to_string()
}

// ---------- HTTP ----------

pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
    // None = GET.
    pub body: Option<Value>,
    pub timeout: Duration,
}

// Hasil HTTP: (status, isi JSON atau Null). Err = tidak tersambung.
pub type Fetch<'a> = dyn Fn(&Request) -> Result<(u16, Value), String> + 'a;

pub fn http(request: &Request) -> Result<(u16, Value), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(request.timeout))
        .build()
        .new_agent();
    let mut response = match &request.body {
        Some(body) => {
            let mut req = agent.post(&request.url).header("content-type", "application/json");
            for (key, value) in &request.headers {
                req = req.header(key.as_str(), value.as_str());
            }
            req.send_json(body)
        }
        None => {
            let mut req = agent.get(&request.url);
            for (key, value) in &request.headers {
                req = req.header(key.as_str(), value.as_str());
            }
            req.call()
        }
    }
    .map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let data = response.body_mut().with_config().limit(20 * 1024 * 1024).read_json::<Value>().unwrap_or(Value::Null);
    Ok((status, data))
}

fn short_name(provider: &str) -> &'static str {
    self::provider(provider).map_or("AI", |p| p.short)
}

// Pesan galat ramah untuk kartu Zeno.
pub fn http_error(provider: &str, status: u16, body: &Value) -> String {
    static INVALID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)API_KEY_INVALID|invalid api key|Incorrect API key").unwrap());
    static QUOTA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)quota|billing|insufficient").unwrap());
    let name = short_name(provider);
    let text = body.to_string();
    if status == 401 || INVALID.is_match(&text) {
        return format!("API key {name} tidak valid. Cek di Pengaturan › Ngobrol.");
    }
    match status {
        403 => format!("API key {name} tidak punya akses ke model yang dipilih."),
        404 => format!("Model {name} yang dipilih tidak ditemukan. Ganti model di Pengaturan › Ngobrol."),
        429 if QUOTA.is_match(&text) => {
            format!("Kuota {name} untuk model ini habis atau butuh paket berbayar. Coba model lain, atau cek tagihan akunnya.")
        }
        429 => "Lagi ramai, coba lagi sebentar.".into(),
        s if s >= 500 => format!("{name} sedang bermasalah ({s})."),
        s => format!("Permintaan ke {name} ditolak ({s})."),
    }
}

fn post(provider: &str, url: &str, headers: Vec<(String, String)>, body: &Value, fetch: &Fetch) -> Result<Value, String> {
    let request = Request { url: url.into(), headers, body: Some(body.clone()), timeout: Duration::from_secs(60) };
    let (status, data) = fetch(&request).map_err(|_| "Tidak bisa tersambung ke internet.".to_string())?;
    if !(200..300).contains(&status) {
        return Err(http_error(provider, status, &data));
    }
    Ok(data)
}

// Jawaban satu pertanyaan (setelah semua putaran aksi).
#[derive(Debug, Default)]
pub struct Answer {
    pub refusal: bool,
    pub text: String,
    pub actions: Vec<Value>,
}

// File teks/kode dikirim sebagai teks biasa, diberi nama supaya AI tahu asalnya.
fn file_text(f: &Value) -> String {
    format!("Isi file \"{}\":\n{}", f["name"].as_str().unwrap_or(""), f["text"].as_str().unwrap_or(""))
}

fn files(m: &Value) -> &[Value] {
    m["files"].as_array().map_or(&[], |v| v.as_slice())
}

// ---------- Claude: Messages API ----------

pub fn claude_messages(messages: &[Value]) -> Vec<Value> {
    messages
        .iter()
        .map(|m| {
            if files(m).is_empty() {
                return json!({ "role": m["role"], "content": m["content"] });
            }
            let mut blocks: Vec<Value> = files(m)
                .iter()
                .map(|f| match f["kind"].as_str() {
                    Some("image") => json!({ "type": "image", "source": { "type": "base64", "media_type": f["mime"], "data": f["data"] } }),
                    Some("pdf") => json!({
                        "type": "document",
                        "source": { "type": "base64", "media_type": "application/pdf", "data": f["data"] },
                        "title": f["name"]
                    }),
                    _ => json!({ "type": "text", "text": file_text(f) }),
                })
                .collect();
            blocks.push(json!({ "type": "text", "text": m["content"] }));
            json!({ "role": m["role"], "content": blocks })
        })
        .collect()
}

// Kredensial Claude: key tersimpan / ANTHROPIC_API_KEY (x-api-key), atau ANTHROPIC_AUTH_TOKEN (OAuth).
pub enum ClaudeAuth {
    Key(String),
    Bearer(String),
}

impl ClaudeAuth {
    pub fn resolve(stored: &str) -> Option<ClaudeAuth> {
        let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        if !stored.is_empty() {
            return Some(ClaudeAuth::Key(stored.into()));
        }
        env("ANTHROPIC_API_KEY").map(ClaudeAuth::Key).or_else(|| env("ANTHROPIC_AUTH_TOKEN").map(ClaudeAuth::Bearer))
    }
}

fn claude_error(status: u16, body: &Value) -> String {
    match status {
        401 => "API key Claude tidak valid. Cek di Pengaturan › Ngobrol.".into(),
        403 => "API key ini tidak punya akses ke model yang dipilih.".into(),
        429 => "Lagi ramai, coba lagi sebentar.".into(),
        400 => format!("Permintaan ditolak: {}", body["error"]["message"].as_str().unwrap_or("400")),
        s => format!("Claude sedang bermasalah ({s})."),
    }
}

// Satu permintaan Claude; diulang sekali bila putus / ramai / server error (seperti maxRetries: 1 di SDK).
fn claude_post(auth: &ClaudeAuth, betas: &[&str], body: &Value, fetch: &Fetch) -> Result<Value, String> {
    let mut betas: Vec<&str> = betas.to_vec();
    let mut headers = vec![("anthropic-version".to_string(), "2023-06-01".to_string())];
    match auth {
        ClaudeAuth::Key(key) => headers.push(("x-api-key".into(), key.clone())),
        ClaudeAuth::Bearer(token) => {
            headers.push(("authorization".into(), format!("Bearer {token}")));
            betas.push("oauth-2025-04-20");
        }
    }
    if !betas.is_empty() {
        headers.push(("anthropic-beta".into(), betas.join(",")));
    }
    let request = Request {
        url: "https://api.anthropic.com/v1/messages".into(),
        headers,
        body: Some(body.clone()),
        timeout: Duration::from_secs(60),
    };
    let mut last = Err("Tidak bisa tersambung ke internet.".to_string());
    for _ in 0..2 {
        match fetch(&request) {
            Ok((status, data)) if (200..300).contains(&status) => return Ok(data),
            Ok((status, data)) => {
                last = Err(claude_error(status, &data));
                if !(status == 408 || status == 409 || status == 429 || status >= 500) {
                    break;
                }
            }
            Err(_) => last = Err("Tidak bisa tersambung ke internet.".into()),
        }
    }
    last
}

// Claude → Answer; tool_use dijalankan lalu hasilnya dikirim balik. messages sudah dalam bentuk claude_messages.
pub fn ask_claude(
    auth: Option<&ClaudeAuth>,
    model: &str,
    system: &str,
    messages: Vec<Value>,
    tools: &[Value],
    mut run: Option<&mut Runner>,
    fetch: &Fetch,
) -> Result<Answer, String> {
    let Some(auth) = auth else { return Err("Belum ada API key Claude. Isi di Pengaturan › Ngobrol.".into()) };
    let chosen = if CLAUDE_MODELS.iter().any(|(id, _)| *id == model) { model } else { CLAUDE_DEFAULT };
    let mut body = json!({ "model": chosen, "max_tokens": 4096, "system": system, "messages": messages });
    if !tools.is_empty() && run.is_some() {
        body["tools"] = json!(tools
            .iter()
            .map(|t| json!({ "name": t["name"], "description": t["description"], "input_schema": t["parameters"] }))
            .collect::<Vec<_>>());
    }
    // Obrolan singkat: effort rendah (Haiku 4.5 tidak mendukung effort).
    if chosen != "claude-haiku-4-5" {
        body["output_config"] = json!({ "effort": "low" });
    }
    // Opus 5: kalau classifier menolak, server mengulang di model cadangan yang direkomendasikan.
    let betas: &[&str] = if chosen == "claude-opus-5" {
        body["fallbacks"] = json!("default");
        &["server-side-fallback-2026-07-01"]
    } else {
        &[]
    };

    let mut actions = Vec::new();
    for round in 0.. {
        let response = claude_post(auth, betas, &body, fetch)?;
        if response["stop_reason"] == "refusal" {
            return Ok(Answer { refusal: true, text: String::new(), actions });
        }
        let content = response["content"].as_array().cloned().unwrap_or_default();
        let uses: Vec<&Value> = content.iter().filter(|b| b["type"] == "tool_use").collect();
        let Some(run) = run.as_deref_mut().filter(|_| response["stop_reason"] == "tool_use" && !uses.is_empty() && round < MAX_ROUNDS)
        else {
            let text: Vec<&str> = content.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
            return Ok(Answer { refusal: false, text: text.join(" ").trim().to_string(), actions });
        };
        // Seluruh isi jawaban (termasuk blok thinking) dikirim balik, lalu hasil tiap aksi.
        let mut results = Vec::new();
        for use_ in &uses {
            let result = call_tool(run, use_["name"].as_str().unwrap_or(""), &use_["input"], &mut actions);
            let mut block = json!({ "type": "tool_result", "tool_use_id": use_["id"], "content": result.to_string() });
            if result["ok"] != json!(true) {
                block["is_error"] = json!(true);
            }
            results.push(block);
        }
        push(&mut body["messages"], json!({ "role": "assistant", "content": content }));
        push(&mut body["messages"], json!({ "role": "user", "content": results }));
    }
    unreachable!()
}

fn push(list: &mut Value, item: Value) {
    if let Some(list) = list.as_array_mut() {
        list.push(item);
    }
}

// ---------- OpenAI: Chat Completions ----------

fn openai_message(m: &Value) -> Value {
    if files(m).is_empty() {
        return json!({ "role": m["role"], "content": m["content"] });
    }
    let mut parts: Vec<Value> = files(m)
        .iter()
        .map(|f| {
            let data = f["data"].as_str().unwrap_or("");
            match f["kind"].as_str() {
                Some("image") => {
                    json!({ "type": "image_url", "image_url": { "url": format!("data:{};base64,{data}", f["mime"].as_str().unwrap_or("")) } })
                }
                Some("pdf") => json!({ "type": "file", "file": { "filename": f["name"], "file_data": format!("data:application/pdf;base64,{data}") } }),
                _ => json!({ "type": "text", "text": file_text(f) }),
            }
        })
        .collect();
    parts.push(json!({ "type": "text", "text": m["content"] }));
    json!({ "role": m["role"], "content": parts })
}

pub fn openai_request(model: &str, system: &str, messages: &[Value]) -> Value {
    static REASONING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(gpt-5|o\d)").unwrap());
    let mut all = vec![json!({ "role": "system", "content": system })];
    all.extend(messages.iter().map(openai_message));
    let mut body = json!({ "model": model, "messages": all, "max_completion_tokens": 2048 });
    // Model penalar (GPT-5, o-series): cukup berpikir sedikit untuk obrolan singkat.
    if REASONING.is_match(model) {
        body["reasoning_effort"] = json!("low");
    }
    body
}

pub fn openai_answer(data: &Value) -> (bool, String) {
    let message = &data["choices"][0]["message"];
    if message["refusal"].as_str().is_some_and(|r| !r.is_empty()) {
        return (true, String::new());
    }
    let text = match &message["content"] {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    (false, text.trim().to_string())
}

// tools + run: Zeno boleh beraksi; tiap panggilan dijalankan lalu hasilnya dikirim balik
// sampai model menjawab dengan teks (maks. MAX_ROUNDS putaran). actions = chip untuk kotak chat.
pub fn ask_openai(
    api_key: &str,
    model: &str,
    system: &str,
    messages: &[Value],
    tools: &[Value],
    mut run: Option<&mut Runner>,
    fetch: &Fetch,
) -> Result<Answer, String> {
    if api_key.is_empty() {
        return Err("Belum ada API key OpenAI. Isi di Pengaturan › Ngobrol.".into());
    }
    let mut body = openai_request(model, system, messages);
    if !tools.is_empty() && run.is_some() {
        body["tools"] = json!(tools
            .iter()
            .map(|t| json!({ "type": "function", "function": { "name": t["name"], "description": t["description"], "parameters": t["parameters"] } }))
            .collect::<Vec<_>>());
    }
    let headers = || vec![("authorization".to_string(), format!("Bearer {api_key}"))];
    let mut actions = Vec::new();
    for round in 0.. {
        let data = post("openai", "https://api.openai.com/v1/chat/completions", headers(), &body, fetch)?;
        let message = data["choices"][0]["message"].clone();
        let calls = message["tool_calls"].as_array().cloned().unwrap_or_default();
        let Some(run) = run.as_deref_mut().filter(|_| !calls.is_empty() && round < MAX_ROUNDS) else {
            let (refusal, text) = openai_answer(&data);
            return Ok(Answer { refusal, text, actions });
        };
        push(&mut body["messages"], json!({ "role": "assistant", "content": message["content"], "tool_calls": calls }));
        for call in &calls {
            // Argumen rusak → aksi menolak sendiri.
            let args = call["function"]["arguments"]
                .as_str()
                .filter(|a| !a.is_empty())
                .and_then(|a| serde_json::from_str::<Value>(a).ok())
                .unwrap_or_else(|| json!({}));
            let result = call_tool(run, call["function"]["name"].as_str().unwrap_or(""), &args, &mut actions);
            push(&mut body["messages"], json!({ "role": "tool", "tool_call_id": call["id"], "content": result.to_string() }));
        }
    }
    unreachable!()
}

// ---------- Google Gemini: generateContent ----------

pub fn gemini_request(system: &str, messages: &[Value]) -> Value {
    let contents: Vec<Value> = messages
        .iter()
        .map(|m| {
            let mut parts: Vec<Value> = files(m)
                .iter()
                .map(|f| {
                    if f["kind"] == "text" {
                        json!({ "text": file_text(f) })
                    } else {
                        json!({ "inline_data": { "mime_type": f["mime"], "data": f["data"] } })
                    }
                })
                .collect();
            parts.push(json!({ "text": m["content"] }));
            json!({ "role": if m["role"] == "assistant" { "model" } else { "user" }, "parts": parts })
        })
        .collect();
    json!({
        "systemInstruction": { "parts": [{ "text": system }] },
        "contents": contents,
        "generationConfig": { "maxOutputTokens": 2048 }
    })
}

pub fn gemini_answer(data: &Value) -> (bool, String) {
    if data["promptFeedback"]["blockReason"].as_str().is_some_and(|r| !r.is_empty()) {
        return (true, String::new());
    }
    let candidate = &data["candidates"][0];
    if candidate["finishReason"] == "SAFETY" {
        return (true, String::new());
    }
    let parts = candidate["content"]["parts"].as_array().cloned().unwrap_or_default();
    let text: Vec<&str> = parts.iter().filter(|p| p["thought"] != json!(true)).filter_map(|p| p["text"].as_str()).collect();
    (false, text.join(" ").trim().to_string())
}

// Seperti encodeURIComponent.
fn encode_component(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

pub fn ask_gemini(
    api_key: &str,
    model: &str,
    system: &str,
    messages: &[Value],
    tools: &[Value],
    mut run: Option<&mut Runner>,
    fetch: &Fetch,
) -> Result<Answer, String> {
    if api_key.is_empty() {
        return Err("Belum ada API key Gemini. Isi di Pengaturan › Ngobrol.".into());
    }
    let url = format!("https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent", encode_component(model));
    let mut body = gemini_request(system, messages);
    if !tools.is_empty() && run.is_some() {
        let declarations: Vec<Value> =
            tools.iter().map(|t| json!({ "name": t["name"], "description": t["description"], "parameters": t["parameters"] })).collect();
        body["tools"] = json!([{ "functionDeclarations": declarations }]);
    }
    let headers = || vec![("x-goog-api-key".to_string(), api_key.to_string())];
    let mut actions = Vec::new();
    for round in 0.. {
        let data = post("gemini", &url, headers(), &body, fetch)?;
        let parts = data["candidates"][0]["content"]["parts"].as_array().cloned().unwrap_or_default();
        let calls: Vec<&Value> = parts.iter().filter(|p| p["functionCall"].is_object()).collect();
        let Some(run) = run.as_deref_mut().filter(|_| !calls.is_empty() && round < MAX_ROUNDS) else {
            let (refusal, text) = gemini_answer(&data);
            return Ok(Answer { refusal, text, actions });
        };
        // Bagian model dikirim balik apa adanya (termasuk thoughtSignature yang diwajibkan Gemini 3).
        let mut responses = Vec::new();
        for part in &calls {
            let call = &part["functionCall"];
            let args = if call["args"].is_object() { call["args"].clone() } else { json!({}) };
            let result = call_tool(run, call["name"].as_str().unwrap_or(""), &args, &mut actions);
            let mut response = json!({ "name": call["name"] });
            if !call["id"].is_null() {
                response["id"] = call["id"].clone();
            }
            response["response"] = result;
            responses.push(json!({ "functionResponse": response }));
        }
        push(&mut body["contents"], json!({ "role": "model", "parts": parts }));
        push(&mut body["contents"], json!({ "role": "user", "parts": responses }));
    }
    unreachable!()
}

// ---------- Daftar model dari akun pengguna ----------
// Hanya model obrolan teks (tanpa gambar, suara, embedding, dll.), terbaru dulu.

// Urutan seperti localeCompare('en', { numeric: true }): tanda baca < angka (dibandingkan sebagai bilangan) < huruf.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    fn chunks(s: &str) -> Vec<(u8, u128, String)> {
        let mut out = Vec::new();
        let chars: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c.is_ascii_digit() {
                let mut j = i;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
                let digits: String = chars[i..j].iter().collect();
                out.push((1, digits.parse().unwrap_or(u128::MAX), String::new()));
                i = j;
            } else if c.is_alphanumeric() {
                out.push((2, 0, c.to_lowercase().collect()));
                i += 1;
            } else {
                let rank = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$".find(c).unwrap_or(99) as u128;
                out.push((0, rank, String::new()));
                i += 1;
            }
        }
        out
    }
    chunks(a).cmp(&chunks(b)).then_with(|| a.cmp(b))
}

pub fn chat_models(provider: &str, data: &Value) -> Vec<Value> {
    static NOT_CHAT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(tts|image|banana|lyria|robotics|computer-use|transcribe|omni|embedding|embed|live|audio|realtime|search|moderation|dall-e|whisper|instruct|codex|deep-research|antigravity|aqa|veo|imagen)").unwrap()
    });
    static OPENAI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(gpt-|o\d|chatgpt-)").unwrap());
    let mut list: Vec<(String, String)> = if provider == "gemini" {
        data["models"]
            .as_array()
            .map(|v| v.as_slice())
            .unwrap_or_default()
            .iter()
            .filter(|m| m["supportedGenerationMethods"].as_array().is_some_and(|s| s.iter().any(|x| x == "generateContent")))
            .map(|m| {
                let id = m["name"].as_str().unwrap_or("");
                (id.strip_prefix("models/").unwrap_or(id).to_string(), m["displayName"].as_str().unwrap_or("").to_string())
            })
            .filter(|(id, _)| id.starts_with("gemini-") && !NOT_CHAT.is_match(id))
            .collect()
    } else {
        data["data"]
            .as_array()
            .map(|v| v.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|m| (m["id"].as_str().unwrap_or("").to_string(), String::new()))
            .filter(|(id, _)| OPENAI.is_match(id) && !NOT_CHAT.is_match(id))
            .collect()
    };
    list.sort_by(|a, b| natural_cmp(&b.0, &a.0));
    list.into_iter().map(|(id, label)| json!({ "id": id, "label": label })).collect()
}

pub fn list_models(provider: &str, api_key: &str, fetch: &Fetch) -> Result<Vec<Value>, String> {
    if api_key.is_empty() {
        return Ok(Vec::new());
    }
    let (url, header) = if provider == "gemini" {
        ("https://generativelanguage.googleapis.com/v1beta/models?pageSize=200", ("x-goog-api-key".to_string(), api_key.to_string()))
    } else {
        ("https://api.openai.com/v1/models", ("authorization".to_string(), format!("Bearer {api_key}")))
    };
    let request = Request { url: url.into(), headers: vec![header], body: None, timeout: Duration::from_secs(20) };
    let (status, data) = fetch(&request).map_err(|_| "Tidak bisa tersambung ke internet.".to_string())?;
    if !(200..300).contains(&status) {
        return Err(http_error(provider, status, &data));
    }
    Ok(chat_models(provider, &data))
}

#[cfg(test)]
mod tests {
    use super::super::tools::tools;
    use super::*;
    use std::cell::RefCell;

    fn messages() -> Vec<Value> {
        vec![
            json!({ "role": "user", "content": "Halo" }),
            json!({ "role": "assistant", "content": "Hai!" }),
            json!({ "role": "user", "content": "Apa kabar?" }),
        ]
    }

    // fetch palsu: catat permintaan, jawab berurutan (isi terakhir dipakai terus).
    struct Fake {
        calls: RefCell<Vec<(String, Vec<(String, String)>, Value)>>,
        replies: Vec<(u16, Value)>,
    }

    impl Fake {
        fn new(replies: Vec<(u16, Value)>) -> Self {
            Fake { calls: RefCell::new(Vec::new()), replies }
        }

        fn fetch(&self, r: &Request) -> Result<(u16, Value), String> {
            let mut calls = self.calls.borrow_mut();
            calls.push((r.url.clone(), r.headers.clone(), r.body.clone().unwrap_or(Value::Null)));
            Ok(self.replies[(calls.len() - 1).min(self.replies.len() - 1)].clone())
        }

        fn header(&self, i: usize, name: &str) -> Option<String> {
            self.calls.borrow()[i].1.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
        }

        fn body(&self, i: usize) -> Value {
            self.calls.borrow()[i].2.clone()
        }
    }

    fn fake_run(log: &RefCell<Vec<(String, Value)>>) -> impl FnMut(&str, &Value) -> Result<Value, String> + '_ {
        move |name: &str, input: &Value| {
            log.borrow_mut().push((name.to_string(), input.clone()));
            if name == "set_reminder" {
                return Ok(json!({ "ok": true, "label": format!("Pengingat · {}", input["title"].as_str().unwrap_or("")), "result": { "when": "Besok 09.00" } }));
            }
            Ok(json!({ "ok": false, "label": "Gagal", "result": { "error": "x" } }))
        }
    }

    fn openai() -> &'static Provider {
        provider("openai").unwrap()
    }

    fn gemini() -> &'static Provider {
        provider("gemini").unwrap()
    }

    #[test]
    fn model_daftar_nama_bebas_atau_bawaan() {
        assert_eq!(pick_model(openai(), "gpt-5"), "gpt-5");
        assert_eq!(pick_model(openai(), "gpt-5.1-preview"), "gpt-5.1-preview");
        assert_eq!(pick_model(openai(), "nama model; hapus"), openai().default_model);
        assert_eq!(pick_model(gemini(), ""), gemini().default_model);
        assert_eq!(pick_model(provider("anthropic").unwrap(), "claude-bebas"), CLAUDE_DEFAULT);
    }

    #[test]
    fn openai_pesan_sistem_dan_effort_rendah() {
        let body = openai_request("gpt-5-mini", "Kamu Zeno.", &messages());
        assert_eq!(body["messages"][0], json!({ "role": "system", "content": "Kamu Zeno." }));
        assert_eq!(body["messages"].as_array().unwrap().len(), 4);
        assert_eq!(body["reasoning_effort"], "low");
        assert!(openai_request("gpt-4.1-mini", "s", &messages())["reasoning_effort"].is_null());
        assert_eq!(openai_answer(&json!({ "choices": [{ "message": { "content": " Baik! " } }] })), (false, "Baik!".into()));
        assert!(openai_answer(&json!({ "choices": [{ "message": { "refusal": "tidak" } }] })).0);
    }

    #[test]
    fn openai_memanggil_api_dengan_bearer() {
        let fake = Fake::new(vec![(200, json!({ "choices": [{ "message": { "content": "Baik kok." } }] }))]);
        let answer = ask_openai("sk-test", "gpt-5-mini", "s", &messages(), &[], None, &|r: &Request| fake.fetch(r)).unwrap();
        assert_eq!(answer.text, "Baik kok.");
        assert_eq!(fake.calls.borrow()[0].0, "https://api.openai.com/v1/chat/completions");
        assert_eq!(fake.header(0, "authorization").as_deref(), Some("Bearer sk-test"));
    }

    #[test]
    fn gemini_peran_model_dan_tanpa_thought() {
        let body = gemini_request("Kamu Zeno.", &messages());
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "Kamu Zeno.");
        let roles: Vec<&str> = body["contents"].as_array().unwrap().iter().map(|c| c["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["user", "model", "user"]);
        let data = json!({ "candidates": [{ "content": { "parts": [{ "text": "mikir", "thought": true }, { "text": "Baik!" }] } }] });
        assert_eq!(gemini_answer(&data), (false, "Baik!".into()));
        assert!(gemini_answer(&json!({ "promptFeedback": { "blockReason": "SAFETY" } })).0);

        let fake = Fake::new(vec![(200, json!({ "candidates": [{ "content": { "parts": [{ "text": "Halo juga!" }] } }] }))]);
        let answer = ask_gemini("AIza-test", "gemini-2.5-flash", "s", &messages(), &[], None, &|r: &Request| fake.fetch(r)).unwrap();
        assert_eq!(answer.text, "Halo juga!");
        assert!(fake.calls.borrow()[0].0.ends_with("models/gemini-2.5-flash:generateContent"));
        assert_eq!(fake.header(0, "x-goog-api-key").as_deref(), Some("AIza-test"));
    }

    #[test]
    fn galat_jadi_pesan_ramah() {
        let cases = [
            ("openai", 401, json!({}), "tidak valid"),
            ("openai", 429, json!({ "error": { "code": "insufficient_quota" } }), "Kuota ChatGPT untuk model ini habis"),
            ("gemini", 400, json!({ "error": { "status": "INVALID_ARGUMENT", "details": [{ "reason": "API_KEY_INVALID" }] } }), "API key Gemini tidak valid"),
            ("gemini", 404, json!({}), "tidak ditemukan"),
        ];
        for (p, status, body, pattern) in cases {
            let fake = Fake::new(vec![(status, body)]);
            let fetch = |r: &Request| fake.fetch(r);
            let result = if p == "openai" {
                ask_openai("k", "m-1", "s", &messages(), &[], None, &fetch)
            } else {
                ask_gemini("k", "m-1", "s", &messages(), &[], None, &fetch)
            };
            let error = result.unwrap_err();
            assert!(error.contains(pattern), "{error}");
        }
        let offline = |_: &Request| -> Result<(u16, Value), String> { Err("ENOTFOUND".into()) };
        assert!(ask_openai("", "gpt-5", "s", &messages(), &[], None, &offline).unwrap_err().contains("Belum ada API key OpenAI"));
        assert!(ask_gemini("k", "gemini-2.5-flash", "s", &messages(), &[], None, &offline).unwrap_err().contains("internet"));
    }

    #[test]
    fn gemini_key_aq_diterima() {
        assert!(gemini().key_ok("AQ.contoh-key-palsu"));
        assert!(gemini().key_ok("AIzaSyX"));
        assert!(!gemini().key_ok("sk-abc"));
        assert_eq!(gemini().default_model, "gemini-flash-latest");
    }

    #[test]
    fn daftar_model_hanya_obrolan_terbaru_dulu() {
        let gemini = chat_models(
            "gemini",
            &json!({ "models": [
                { "name": "models/gemini-3.5-flash", "displayName": "Gemini 3.5 Flash", "supportedGenerationMethods": ["generateContent"] },
                { "name": "models/gemini-3.8-flash", "displayName": "Gemini 3.8 Flash", "supportedGenerationMethods": ["generateContent"] },
                { "name": "models/gemini-3.8-flash-tts", "supportedGenerationMethods": ["generateContent"] },
                { "name": "models/gemini-3.1-flash-image", "supportedGenerationMethods": ["generateContent"] },
                { "name": "models/text-embedding-004", "supportedGenerationMethods": ["embedContent"] },
                { "name": "models/gemma-4-31b-it", "supportedGenerationMethods": ["generateContent"] }
            ] }),
        );
        let ids: Vec<&str> = gemini.iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["gemini-3.8-flash", "gemini-3.5-flash"]);
        let openai = chat_models(
            "openai",
            &json!({ "data": [{ "id": "gpt-5-mini" }, { "id": "gpt-5.2" }, { "id": "gpt-4o-realtime-preview" }, { "id": "text-embedding-3-small" }, { "id": "o4-mini" }, { "id": "dall-e-3" }] }),
        );
        let ids: Vec<&str> = openai.iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["o4-mini", "gpt-5.2", "gpt-5-mini"]);
    }

    // ---------- Aksi (tool calling), dari test/tools.test.js ----------

    #[test]
    fn openai_panggil_tool_kirim_hasil_lalu_jawab() {
        let fake = Fake::new(vec![
            (200, json!({ "choices": [{ "message": { "content": null, "tool_calls": [{ "id": "c1", "type": "function", "function": { "name": "set_reminder", "arguments": "{\"title\":\"Rapat\",\"date\":\"2026-10-20\",\"time\":\"09:00\"}" } }] } }] })),
            (200, json!({ "choices": [{ "message": { "content": "Siap, besok jam 9 aku ingatkan." } }] })),
        ]);
        let log = RefCell::new(Vec::new());
        let mut run = fake_run(&log);
        let msgs = [json!({ "role": "user", "content": "Ingatkan aku rapat besok jam 9" })];
        let answer = ask_openai("sk", "gpt-5-mini", "s", &msgs, &tools(), Some(&mut run), &|r: &Request| fake.fetch(r)).unwrap();
        assert_eq!(answer.text, "Siap, besok jam 9 aku ingatkan.");
        assert_eq!(answer.actions, vec![json!({ "name": "set_reminder", "label": "Pengingat · Rapat", "ok": true })]);
        assert_eq!(log.borrow()[0].1, json!({ "title": "Rapat", "date": "2026-10-20", "time": "09:00" }));
        assert_eq!(fake.body(0)["tools"].as_array().unwrap().len(), tools().len());
        let sent = fake.body(1)["messages"].as_array().unwrap().clone();
        let tail = &sent[sent.len() - 2..];
        assert_eq!(tail[0]["tool_calls"][0]["id"], "c1");
        assert_eq!(tail[1], json!({ "role": "tool", "tool_call_id": "c1", "content": json!({ "ok": true, "when": "Besok 09.00" }).to_string() }));
    }

    #[test]
    fn openai_tanpa_runner_tidak_ada_daftar_tool() {
        let fake = Fake::new(vec![(200, json!({ "choices": [{ "message": { "content": "Halo" } }] }))]);
        ask_openai("sk", "gpt-5-mini", "s", &messages(), &tools(), None, &|r: &Request| fake.fetch(r)).unwrap();
        assert!(fake.body(0)["tools"].is_null());
    }

    #[test]
    fn gemini_function_call_ke_function_response() {
        let model_parts = json!([{ "functionCall": { "name": "set_reminder", "args": { "title": "Rapat", "date": "2026-10-20", "time": "09:00" } }, "thoughtSignature": "sig" }]);
        let fake = Fake::new(vec![
            (200, json!({ "candidates": [{ "content": { "role": "model", "parts": model_parts } }] })),
            (200, json!({ "candidates": [{ "content": { "parts": [{ "text": "Sudah kucatat." }] } }] })),
        ]);
        let log = RefCell::new(Vec::new());
        let mut run = fake_run(&log);
        let answer = ask_gemini("AIza", "gemini-flash-latest", "s", &messages(), &tools(), Some(&mut run), &|r: &Request| fake.fetch(r)).unwrap();
        assert_eq!(answer.text, "Sudah kucatat.");
        assert_eq!(answer.actions.len(), 1);
        assert_eq!(fake.body(0)["tools"][0]["functionDeclarations"].as_array().unwrap().len(), tools().len());
        let contents = fake.body(1)["contents"].as_array().unwrap().clone();
        let (model, user) = (&contents[contents.len() - 2], &contents[contents.len() - 1]);
        assert_eq!(*model, json!({ "role": "model", "parts": model_parts }));
        assert_eq!(user["parts"][0]["functionResponse"], json!({ "name": "set_reminder", "response": { "ok": true, "when": "Besok 09.00" } }));
    }

    #[test]
    fn putaran_aksi_dibatasi() {
        let looping = json!({ "choices": [{ "message": { "content": null, "tool_calls": [{ "id": "c", "function": { "name": "open_app", "arguments": "{}" } }] } }] });
        let fake = Fake::new(vec![(200, looping)]);
        let log = RefCell::new(Vec::new());
        let mut run = fake_run(&log);
        let answer = ask_openai("sk", "gpt-5-mini", "s", &messages(), &tools(), Some(&mut run), &|r: &Request| fake.fetch(r)).unwrap();
        assert_eq!(fake.calls.borrow().len(), 5);
        assert_eq!(answer.actions.len(), 4);
    }

    #[test]
    fn claude_opus_5_cadangan_server_dan_tool_use() {
        let fake = Fake::new(vec![
            (200, json!({ "stop_reason": "tool_use", "content": [
                { "type": "thinking", "thinking": "", "signature": "s" },
                { "type": "tool_use", "id": "tu1", "name": "set_reminder", "input": { "title": "Rapat", "date": "2026-10-20", "time": "09:00" } }
            ] })),
            (200, json!({ "stop_reason": "end_turn", "content": [{ "type": "text", "text": "Siap!" }] })),
        ]);
        let log = RefCell::new(Vec::new());
        let mut run = fake_run(&log);
        let auth = ClaudeAuth::Key("sk-ant-test".into());
        let msgs = claude_messages(&messages());
        let answer = ask_claude(Some(&auth), "claude-opus-5", "s", msgs, &tools(), Some(&mut run), &|r: &Request| fake.fetch(r)).unwrap();
        assert_eq!(answer.text, "Siap!");
        assert_eq!(answer.actions.len(), 1);
        assert_eq!(fake.calls.borrow()[0].0, "https://api.anthropic.com/v1/messages");
        assert_eq!(fake.header(0, "x-api-key").as_deref(), Some("sk-ant-test"));
        assert_eq!(fake.header(0, "anthropic-version").as_deref(), Some("2023-06-01"));
        assert_eq!(fake.header(0, "anthropic-beta").as_deref(), Some("server-side-fallback-2026-07-01"));
        let first = fake.body(0);
        assert_eq!(first["fallbacks"], "default");
        assert_eq!(first["output_config"]["effort"], "low");
        assert!(first["tools"][0]["input_schema"].is_object());
        let sent = fake.body(1)["messages"].as_array().unwrap().clone();
        assert_eq!(sent[sent.len() - 2]["content"][0]["type"], "thinking");
        let result = &sent[sent.len() - 1]["content"][0];
        assert_eq!(result["tool_use_id"], "tu1");
        assert!(result["is_error"].is_null());
    }

    #[test]
    fn claude_haiku_tanpa_effort_dan_galat() {
        let fake = Fake::new(vec![(200, json!({ "stop_reason": "refusal", "content": [] }))]);
        let auth = ClaudeAuth::Bearer("tok".into());
        let answer = ask_claude(Some(&auth), "claude-haiku-4-5", "s", claude_messages(&messages()), &[], None, &|r: &Request| fake.fetch(r)).unwrap();
        assert!(answer.refusal);
        assert!(fake.body(0)["output_config"].is_null());
        assert!(fake.body(0)["fallbacks"].is_null());
        assert_eq!(fake.header(0, "authorization").as_deref(), Some("Bearer tok"));
        assert_eq!(fake.header(0, "anthropic-beta").as_deref(), Some("oauth-2025-04-20"));

        // 429 diulang sekali, 401 tidak.
        let busy = Fake::new(vec![(429, json!({}))]);
        let error = ask_claude(Some(&auth), "claude-sonnet-5", "s", vec![], &[], None, &|r: &Request| busy.fetch(r)).unwrap_err();
        assert_eq!(error, "Lagi ramai, coba lagi sebentar.");
        assert_eq!(busy.calls.borrow().len(), 2);
        let invalid = Fake::new(vec![(401, json!({}))]);
        let error = ask_claude(Some(&auth), "claude-sonnet-5", "s", vec![], &[], None, &|r: &Request| invalid.fetch(r)).unwrap_err();
        assert!(error.contains("tidak valid"));
        assert_eq!(invalid.calls.borrow().len(), 1);
        assert!(ask_claude(None, "claude-opus-5", "s", vec![], &[], None, &|r: &Request| invalid.fetch(r)).unwrap_err().contains("Belum ada API key Claude"));
    }

    #[test]
    fn claude_lampiran_jadi_blok() {
        let msgs = claude_messages(&[json!({ "role": "user", "content": "Jelaskan", "files": [
            { "name": "a.png", "mime": "image/png", "kind": "image", "data": "AAA" },
            { "name": "b.pdf", "mime": "application/pdf", "kind": "pdf", "data": "BBB" },
            { "name": "c.txt", "mime": "text/plain", "kind": "text", "text": "isi" }
        ] })]);
        let blocks = msgs[0]["content"].as_array().unwrap();
        assert_eq!(blocks[0]["source"]["media_type"], "image/png");
        assert_eq!(blocks[1]["type"], "document");
        assert_eq!(blocks[2]["text"], "Isi file \"c.txt\":\nisi");
        assert_eq!(blocks[3]["text"], "Jelaskan");
    }
}
