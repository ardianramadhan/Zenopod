// "Telinga" Zeno: whisper.cpp offline (port lib/voice.js). Biner & model diunduh sekali ke vendor/whisper
// (build debug, sama dengan `npm start`) atau folder data\whisper (versi terpasang, dipakai bersama versi
// Electron). Rekaman suara tidak pernah keluar dari laptop.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const BINARY_URL: &str = "https://github.com/ggml-org/whisper.cpp/releases/download/b5454/whisper-blas-bin-x64.zip";
const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin";
// Model "small" terkompresi: jauh lebih akurat untuk bahasa Indonesia, dipakai otomatis bila sudah diunduh.
const ACCURATE_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin";
const NO_WINDOW: u32 = 0x0800_0000;

// { stage, received, total } selama mengunduh.
static DOWNLOADING: Mutex<Option<Value>> = Mutex::new(None);

pub fn dir() -> PathBuf {
    if cfg!(debug_assertions) {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("vendor").join("whisper")
    } else {
        crate::core::data_dir().join("whisper")
    }
}

fn base_model() -> PathBuf {
    dir().join("models").join("ggml-base.bin")
}

fn accurate_model() -> PathBuf {
    dir().join("models").join("ggml-small-q5_1.bin")
}

fn accurate_ready() -> bool {
    std::fs::metadata(accurate_model()).is_ok_and(|m| m.len() > 150_000_000)
}

// Model yang dipakai menyalin: small bila ada, selain itu base.
fn model() -> PathBuf {
    if accurate_ready() {
        accurate_model()
    } else {
        base_model()
    }
}

fn find_exe(dir: &Path) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_exe(&path) {
                return Some(found);
            }
        } else if entry.file_name().to_string_lossy().eq_ignore_ascii_case("whisper-cli.exe") {
            return Some(path);
        }
    }
    None
}

fn model_ready() -> bool {
    accurate_ready() || std::fs::metadata(base_model()).is_ok_and(|m| m.len() > 100_000_000)
}

pub fn status() -> Value {
    let exe = find_exe(&dir()).is_some();
    let model = model_ready();
    let downloading = DOWNLOADING.lock().unwrap().clone();
    json!({ "ready": exe && model, "exe": exe, "model": model, "accurate": accurate_ready(), "downloading": downloading, "needsBrew": false })
}

pub fn ready() -> bool {
    find_exe(&dir()).is_some() && model_ready()
}

fn fetch_to(url: &str, file: &Path, report: &dyn Fn(u64, u64)) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
    let response = agent.get(url).call().map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Unduhan gagal (HTTP {})", response.status().as_u16()));
    }
    let total = response.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut temp = file.as_os_str().to_owned();
    temp.push(".part");
    let temp = PathBuf::from(temp);
    let mut out = std::fs::File::create(&temp).map_err(|e| e.to_string())?;
    let mut body = response.into_body().into_reader();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut received = 0u64;
    let mut last = Instant::now();
    loop {
        let n = body.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        out.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        received += n as u64;
        // Kemajuan dikirim paling sering 4x per detik (bukan tiap potongan seperti versi Electron).
        if last.elapsed() > Duration::from_millis(250) {
            last = Instant::now();
            report(received, total);
        }
    }
    drop(out);
    std::fs::rename(&temp, file).map_err(|e| e.to_string())
}

// Buka zip: tar.exe bawaan Windows 10+, cadangannya Expand-Archive (seperti versi Electron).
fn unzip(zip: &Path, dest: &Path) -> Result<(), String> {
    let tar = Command::new("tar.exe").arg("-xf").arg(zip).arg("-C").arg(dest).creation_flags(NO_WINDOW).status();
    if tar.is_ok_and(|s| s.success()) {
        return Ok(());
    }
    let quote = |p: &Path| p.to_string_lossy().replace('\'', "''");
    let script = format!("Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force", quote(zip), quote(dest));
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &script])
        .creation_flags(NO_WINDOW)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("Arsip whisper.cpp gagal dibuka".into())
    }
}

// Unduh biner + model (memblokir; panggil dari thread latar). on_change menerima status terbaru.
// accurate = juga model small (lebih akurat).
pub fn download(accurate: bool, on_change: &dyn Fn(Value)) {
    {
        let mut downloading = DOWNLOADING.lock().unwrap();
        if downloading.is_some() {
            return;
        }
        *downloading = Some(json!({ "stage": "Menyiapkan", "received": 0, "total": 0 }));
    }
    let report = |stage: &str, received: u64, total: u64| {
        *DOWNLOADING.lock().unwrap() = Some(json!({ "stage": stage, "received": received, "total": total }));
        on_change(status());
    };
    let result = (|| -> Result<(), String> {
        let base = dir();
        std::fs::create_dir_all(base.join("models")).map_err(|e| e.to_string())?;
        if find_exe(&base).is_none() {
            let zip = base.join("whisper.zip");
            fetch_to(BINARY_URL, &zip, &|r, t| report("Mengunduh whisper.cpp", r, t))?;
            report("Membuka arsip", 0, 0);
            unzip(&zip, &base)?;
            let _ = std::fs::remove_file(&zip);
        }
        if !model_ready() && !accurate {
            fetch_to(MODEL_URL, &base_model(), &|r, t| report("Mengunduh model suara", r, t))?;
        }
        if accurate && !accurate_ready() {
            fetch_to(ACCURATE_URL, &accurate_model(), &|r, t| report("Mengunduh model akurat", r, t))?;
        }
        Ok(())
    })();
    *DOWNLOADING.lock().unwrap() = None;
    let mut done = status();
    if let Err(error) = result {
        eprintln!("[zenopod] unduh whisper: {error}");
        done["error"] = json!(error);
    }
    on_change(done);
}

// Baris keluaran whisper → teks (tanpa penanda seperti "[BLANK_AUDIO]").
pub fn clean_output(stdout: &str) -> String {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !(line.starts_with('[') && line.ends_with(']')))
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// WAV 16 kHz mono → teks. prompt = kosakata yang sering dipakai (nama aplikasi, perintah).
pub fn transcribe(wav: &[u8], prompt: &str) -> Result<String, String> {
    let exe = find_exe(&dir()).filter(|_| model_ready()).ok_or("Mesin suara belum diunduh.")?;
    let file = std::env::temp_dir().join(format!("kapsul-{}.wav", crate::core::now_ms()));
    std::fs::write(&file, wav).map_err(|e| e.to_string())?;
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(1).clamp(2, 8);
    let mut command = Command::new(&exe);
    command.arg("-m").arg(model()).arg("-f").arg(&file).args(["-l", "id", "-nt", "-np", "-t", &threads.to_string()]);
    if !prompt.is_empty() {
        command.args(["--prompt", prompt]);
    }
    if let Some(cwd) = exe.parent() {
        command.current_dir(cwd);
    }
    let result = run_with_timeout(command, Duration::from_secs(60));
    let _ = std::fs::remove_file(&file);
    result.map(|out| clean_output(&out))
}

fn run_with_timeout(mut command: Command, limit: Duration) -> Result<String, String> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
        .map_err(|e| e.to_string())?;
    // stdout dibaca di thread lain supaya pipa tidak penuh selama menunggu.
    let mut stdout = child.stdout.take().ok_or("stdout whisper tidak tersedia")?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if started.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("whisper terlalu lama".into());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let output = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(format!("whisper keluar dengan kode {:?}", status.code()));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keluaran_whisper_dibersihkan() {
        assert_eq!(clean_output(" Buka   Spotify.\r\n[BLANK_AUDIO]\n\n putar musik \n"), "Buka Spotify. putar musik");
        assert_eq!(clean_output("[Musik]"), "");
    }
}
