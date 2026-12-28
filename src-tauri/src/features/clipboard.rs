// Riwayat clipboard & catatan. main.js: Clipboard & catatan; lib/clipboard.js.
// Hanya di memori (tidak ditulis ke disk) karena clipboard sering berisi password/token. Salinan yang ditandai
// password manager sebagai "jangan dicatat" dilewati. Diperiksa tiap 800 ms, tapi isi clipboard baru dibaca
// bila nomor urut clipboard Windows berubah (hemat).

use super::snip::imaging::{self, Format, Pixels};
use super::Feature;
use crate::core::{self, arg_str};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;
use std::time::Duration;
use tauri::AppHandle;
use windows::core::PCWSTR;
use windows::Win32::System::DataExchange::{GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW};

// Format Windows yang dipasang password manager (Bitwarden, 1Password, KeePass, …).
const EXCLUDE_FORMATS: [&str; 3] = ["ExcludeClipboardContentFromMonitorProcessing", "CanIncludeInClipboardHistory", "Clipboard Viewer Ignore"];

#[derive(Clone)]
pub struct Image {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

#[derive(Clone)]
pub struct Item {
    pub id: String,
    pub kind: &'static str,
    pub text: String,
    pub thumb: Option<String>,
    pub at: i64,
    pub key: String,
    image: Option<Image>,
}

pub struct History {
    pub items: Vec<Item>,
    pub last_key: Option<String>,
    pub max: usize,
    enabled: bool,
    seq: u32,
}

impl History {
    const fn new() -> Self {
        History { items: Vec::new(), last_key: None, max: 20, enabled: false, seq: 0 }
    }

    // Item baru di paling atas; isi yang sama (kunci sama) tidak dobel.
    pub fn add(&mut self, item: Item) {
        self.items.retain(|i| i.key != item.key);
        self.items.insert(0, item);
        self.items.truncate(self.max);
    }

    // Salin ulang item lama: ia naik ke paling atas. Mengembalikan item untuk ditulis ke clipboard.
    pub fn touch(&mut self, id: &str, now: i64) -> Option<Item> {
        let at = self.items.iter().position(|i| i.id == id)?;
        let mut item = self.items.remove(at);
        item.at = now;
        self.last_key = Some(item.key.clone());
        self.items.insert(0, item.clone());
        Some(item)
    }

    // Untuk renderer: tanpa gambar penuh, teks dipotong.
    pub fn list(&self) -> Value {
        Value::Array(
            self.items
                .iter()
                .map(|i| {
                    let text = if i.text.chars().count() > 500 { i.text.chars().take(500).collect::<String>() + "…" } else { i.text.clone() };
                    let mut out = json!({ "id": i.id, "type": i.kind, "text": text, "at": i.at });
                    if let Some(thumb) = &i.thumb {
                        out["thumb"] = json!(thumb);
                    }
                    out
                })
                .collect(),
        )
    }
}

static HISTORY: Mutex<History> = Mutex::new(History::new());

pub struct Clipboard;

impl Feature for Clipboard {
    fn name(&self) -> &'static str {
        "clipboard"
    }

    fn start(&self, app: &AppHandle) {
        sync(app);
        let app = app.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(800));
            poll(&app);
        });
    }

    fn ready(&self, app: &AppHandle) {
        core::emit(app, "kapsul:clips", HISTORY.lock().unwrap().list());
    }

    fn config_changed(&self, app: &AppHandle) {
        sync(app);
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            "kapsul:clip" => {
                let id = arg_str(args, 1);
                match arg_str(args, 0).as_str() {
                    "copy" => copy(app, &id),
                    "remove" => change(app, |h| h.items.retain(|i| i.id != id)),
                    "clear" => change(app, |h| h.items.clear()),
                    _ => {}
                }
            }
            "kapsul:copy" => write_text(&arg_str(args, 0)),
            _ => return false,
        }
        true
    }
}

// Teks yang akan disalin Zenopod sendiri tapi tidak boleh masuk riwayat (mis. password dari Brankas).
pub fn ignore(text: &str) {
    HISTORY.lock().unwrap().last_key = Some(format!("t:{text}"));
}

pub fn write_text(text: &str) {
    match arboard::Clipboard::new() {
        Ok(mut board) => {
            if let Err(error) = board.set_text(text) {
                eprintln!("[zenopod] clipboard: {error}");
            }
        }
        Err(error) => eprintln!("[zenopod] clipboard: {error}"),
    }
}

fn change(app: &AppHandle, f: impl FnOnce(&mut History)) {
    let list = {
        let mut history = HISTORY.lock().unwrap();
        f(&mut history);
        history.list()
    };
    core::emit(app, "kapsul:clips", list);
}

// Seperti syncClipboard(): batas dari config; dimatikan = riwayat dikosongkan.
fn sync(app: &AppHandle) {
    let config = core::config(app);
    let max = config["clipboard"]["max"].as_f64().filter(|n| *n >= 1.0).map(|n| n as usize).unwrap_or(20);
    let enabled = config["clipboard"]["enabled"].as_bool().unwrap_or(false);
    let mut history = HISTORY.lock().unwrap();
    history.max = max;
    if enabled && !history.enabled {
        // Isi yang sudah ada sebelum dinyalakan tidak dicatat.
        history.enabled = true;
        history.seq = unsafe { GetClipboardSequenceNumber() };
        history.last_key = current().map(|(key, _)| key);
    } else if !enabled && history.enabled {
        history.enabled = false;
        drop(history);
        change(app, |h| h.items.clear());
    }
}

enum Content {
    Text(String),
    Image(Image),
}

fn hash(bytes: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

// Kunci isi clipboard sekarang: "t:<teks>" atau "i:<hash gambar>".
fn current() -> Option<(String, Content)> {
    let mut board = arboard::Clipboard::new().ok()?;
    if let Ok(text) = board.get_text() {
        if !text.is_empty() {
            return Some((format!("t:{text}"), Content::Text(text)));
        }
    }
    let image = board.get_image().ok()?;
    if image.width == 0 || image.height == 0 {
        return None;
    }
    let image = Image { width: image.width, height: image.height, rgba: image.bytes.into_owned() };
    Some((format!("i:{}", hash(&image.rgba)), Content::Image(image)))
}

fn excluded() -> bool {
    EXCLUDE_FORMATS.iter().any(|name| unsafe {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let format = RegisterClipboardFormatW(PCWSTR(wide.as_ptr()));
        format != 0 && IsClipboardFormatAvailable(format).is_ok()
    })
}

// Thumbnail PNG (sisi terpanjang 96 px) sebagai data URL.
fn thumb(image: &Image) -> Option<String> {
    let mut bgra = image.rgba.clone();
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let pixels = Pixels { width: image.width as u32, height: image.height as u32, bgra };
    let size = imaging::fit(pixels.width, pixels.height, 96);
    imaging::encode(&pixels, Format::Png, Some(size)).map(|png| imaging::data_url("image/png", &png))
}

fn poll(app: &AppHandle) {
    {
        let mut history = HISTORY.lock().unwrap();
        let seq = unsafe { GetClipboardSequenceNumber() };
        if !history.enabled || seq == history.seq {
            return;
        }
        history.seq = seq;
    }
    let Some((key, content)) = current() else { return };
    {
        let mut history = HISTORY.lock().unwrap();
        if history.last_key.as_deref() == Some(key.as_str()) {
            return;
        }
        history.last_key = Some(key.clone());
    }
    if excluded() {
        return;
    }
    let item = match content {
        Content::Text(text) => {
            if text.trim().is_empty() {
                return;
            }
            Item { id: core::new_id(), kind: "text", text, thumb: None, at: core::now_ms(), key, image: None }
        }
        Content::Image(image) => Item {
            id: core::new_id(),
            kind: "image",
            text: format!("Gambar {}×{}", image.width, image.height),
            thumb: thumb(&image),
            at: core::now_ms(),
            key,
            image: Some(image),
        },
    };
    change(app, |h| h.add(item));
}

fn copy(app: &AppHandle, id: &str) {
    let Some(item) = HISTORY.lock().unwrap().touch(id, core::now_ms()) else { return };
    match &item.image {
        None => write_text(&item.text),
        Some(image) => {
            if let Ok(mut board) = arboard::Clipboard::new() {
                let data = arboard::ImageData { width: image.width, height: image.height, bytes: Cow::Borrowed(&image.rgba) };
                if let Err(error) = board.set_image(data) {
                    eprintln!("[zenopod] clipboard gambar: {error}");
                }
            }
        }
    }
    change(app, |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(id: &str, text: &str) -> Item {
        Item { id: id.into(), kind: "text", text: text.into(), thumb: None, at: 1, key: format!("t:{text}"), image: None }
    }

    #[test]
    fn isi_sama_tidak_dobel_dan_dibatasi() {
        let mut h = History::new();
        h.max = 2;
        h.add(text("1", "a"));
        h.add(text("2", "b"));
        h.add(text("3", "a"));
        assert_eq!(h.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["3", "2"]);
        h.add(text("4", "c"));
        assert_eq!(h.items.len(), 2);
        assert_eq!(h.items[0].id, "4");
    }

    #[test]
    fn salin_ulang_naik_ke_atas_dan_tidak_dicatat_lagi() {
        let mut h = History::new();
        h.add(text("1", "a"));
        h.add(text("2", "b"));
        let item = h.touch("1", 99).unwrap();
        assert_eq!(item.at, 99);
        assert_eq!(h.items[0].id, "1");
        assert_eq!(h.last_key.as_deref(), Some("t:a"));
        assert!(h.touch("x", 1).is_none());
    }

    #[test]
    fn daftar_memotong_teks_panjang_tanpa_thumb_untuk_teks() {
        let mut h = History::new();
        h.add(text("1", &"é".repeat(600)));
        let list = h.list();
        let shown = list[0]["text"].as_str().unwrap();
        assert_eq!(shown.chars().count(), 501);
        assert!(shown.ends_with('…'));
        assert!(list[0].get("thumb").is_none());
        assert_eq!(list[0]["type"], "text");
    }
}
