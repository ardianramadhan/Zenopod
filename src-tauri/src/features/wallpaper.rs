// Wallpaper dari island + slideshow. main.js: Wallpaper dari island; lib/wallpaper.js.
// Gambar yang diunggah pengguna disalin ke folder data (wallpapers/, sama dengan versi Electron), lalu dipasang
// sebagai wallpaper desktop lewat modul native ("wallpaper <file>").

use super::snip::imaging;
use super::Feature;
use crate::core::{self, arg, arg_bool, arg_num, arg_str};
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

pub const MAX_FILES: usize = 40;
const MAX_BYTES: usize = 30 * 1024 * 1024;
const TYPES: [(&str, &str); 4] = [("image/jpeg", "jpg"), ("image/png", "png"), ("image/webp", "webp"), ("image/bmp", "bmp")];
// Seperti Buffer.from(…, 'base64'): padding tidak wajib.
const B64: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent).with_decode_allow_trailing_bits(true),
);

// id → data URL thumbnail kecil (dibuat sekali).
static THUMBS: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

pub struct Wallpaper;

impl Feature for Wallpaper {
    fn name(&self) -> &'static str {
        "wallpaper"
    }

    // Slideshow: ganti ke gambar berikutnya (atau acak) setiap N menit, walau panel tertutup.
    fn start(&self, app: &AppHandle) {
        let app = app.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(30));
            slideshow_tick(&app);
        });
    }

    fn invoke(&self, app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
        Some(match channel {
            "kapsul:wallpapers" => state(app),
            "kapsul:wallpaper-add" => match add(&dir(), &arg_str(args, 0), core::now_ms()) {
                Ok(id) => use_wallpaper(app, &id),
                Err(error) => with_error(state(app), &error),
            },
            "kapsul:wallpaper-pick" => pick(app),
            "kapsul:wallpaper-use" => use_wallpaper(app, &id_arg(&arg(args, 0))),
            "kapsul:wallpaper-remove" => {
                let id = id_arg(&arg(args, 0));
                if remove(&dir(), &id) {
                    if let Some(thumbs) = THUMBS.lock().unwrap().as_mut() {
                        thumbs.remove(&id);
                    }
                    let w = core::config(app)["wallpaper"].clone();
                    if w["current"] == json!(id) {
                        save(app, w, json!({ "current": null }));
                    }
                }
                state(app)
            }
            "kapsul:wallpaper-slideshow" => {
                let minutes = arg_num(args, 0);
                // Mulai hitung dari sekarang supaya gambar tidak langsung berganti saat slideshow dinyalakan.
                let w = core::config(app)["wallpaper"].clone();
                save(app, w, json!({ "slideshow": if minutes.is_finite() { minutes } else { 0.0 }, "shuffle": arg_bool(args, 1), "changedAt": core::now_ms() }));
                state(app)
            }
            _ => return None,
        })
    }
}

// String(id ?? '').
fn id_arg(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

fn with_error(mut state: Value, error: &str) -> Value {
    state["error"] = json!(error);
    state
}

// ---------- Koleksi (lib/wallpaper.js) ----------

pub struct Item {
    pub id: String,
    pub file: PathBuf,
    pub at: f64,
}

fn is_image(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".jpg", ".jpeg", ".png", ".webp", ".bmp"].iter().any(|ext| lower.ends_with(ext))
}

pub fn list(dir: &Path) -> Vec<Item> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut items: Vec<Item> = read
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            if !is_image(&id) {
                return None;
            }
            let modified = e.metadata().ok()?.modified().ok()?;
            let at = modified.duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0);
            Some(Item { file: dir.join(&id), id, at })
        })
        .collect();
    items.sort_by(|a, b| a.at.total_cmp(&b.at));
    items
}

// Byte gambar dengan tipe MIME → file baru di koleksi. Mengembalikan id (nama file) atau pesan galat.
pub fn add_bytes(dir: &Path, mime: &str, bytes: &[u8], now: i64) -> Result<String, String> {
    let Some((_, ext)) = TYPES.iter().find(|(m, _)| *m == mime) else {
        return Err("Format gambar tidak didukung (pakai JPG, PNG, WebP, atau BMP).".into());
    };
    if bytes.len() > MAX_BYTES {
        return Err("Gambar terlalu besar (maksimal 30 MB).".into());
    }
    if list(dir).len() >= MAX_FILES {
        return Err(format!("Maksimal {MAX_FILES} wallpaper. Hapus beberapa dulu."));
    }
    let id = format!("wallpaper-{now}.{ext}");
    std::fs::create_dir_all(dir).and_then(|_| std::fs::write(dir.join(&id), bytes)).map_err(|_| "Gambar tidak bisa disimpan.".to_string())?;
    Ok(id)
}

// dataUrl "data:image/png;base64,…" → simpan sebagai file baru.
pub fn add(dir: &Path, data_url: &str, now: i64) -> Result<String, String> {
    let unsupported = || "Format gambar tidak didukung (pakai JPG, PNG, WebP, atau BMP).".to_string();
    let rest = data_url.strip_prefix("data:").ok_or_else(unsupported)?;
    let (mime, data) = rest.split_once(";base64,").ok_or_else(unsupported)?;
    let subtype = mime.strip_prefix("image/").ok_or_else(unsupported)?;
    let valid_data = !data.is_empty() && data.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    if subtype.is_empty() || !subtype.bytes().all(|b| b.is_ascii_lowercase()) || !valid_data {
        return Err(unsupported());
    }
    if !TYPES.iter().any(|(m, _)| *m == mime) {
        return Err(unsupported());
    }
    let bytes = B64.decode(data.trim_end_matches('=')).map_err(|_| unsupported())?;
    add_bytes(dir, mime, &bytes, now)
}

// id harus nama file di folder koleksi (bukan path lain).
pub fn file_for(dir: &Path, id: &str) -> Option<PathBuf> {
    let name = id.rsplit(['/', '\\']).next().unwrap_or("");
    if name != id || name.is_empty() || !list(dir).iter().any(|w| w.id == name) {
        return None;
    }
    Some(dir.join(name))
}

pub fn remove(dir: &Path, id: &str) -> bool {
    let Some(file) = file_for(dir, id) else { return false };
    let _ = std::fs::remove_file(file);
    true
}

// ---------- Island & Pengaturan ----------

fn dir() -> PathBuf {
    core::data_dir().join("wallpapers")
}

fn thumb(item: &Item) -> Option<String> {
    let mut cache = THUMBS.lock().unwrap();
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some(thumb) = cache.get(&item.id) {
        return thumb.clone();
    }
    let made = imaging::thumbnail(&item.file, 320, 0.78).map(|jpeg| imaging::data_url("image/jpeg", &jpeg));
    cache.insert(item.id.clone(), made.clone());
    made
}

fn state(app: &AppHandle) -> Value {
    let w = core::config(app)["wallpaper"].clone();
    let items: Vec<Value> = list(&dir()).iter().map(|item| json!({ "id": item.id, "thumb": thumb(item) })).collect();
    json!({
        "items": items,
        "current": w["current"],
        "hasOriginal": w["original"].as_str().is_some_and(|s| !s.is_empty()),
        "slideshow": w["slideshow"],
        "shuffle": w["shuffle"],
    })
}

// config.wallpaper digabung dengan patch lalu disimpan (seperti saveConfig: tanpa memuat ulang semua bagian).
fn save(app: &AppHandle, mut w: Value, patch: Value) {
    if !w.is_object() {
        w = json!({});
    }
    if let (Some(target), Some(patch)) = (w.as_object_mut(), patch.as_object()) {
        for (key, value) in patch {
            target.insert(key.clone(), value.clone());
        }
    }
    core::write_config(app, json!({ "wallpaper": w }));
}

// Wallpaper desktop saat ini (registri), disimpan sekali supaya bisa dikembalikan.
fn current_desktop_wallpaper() -> Option<String> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey("Control Panel\\Desktop").ok()?;
    let value: String = key.get_value("WallPaper").ok()?;
    Some(value.trim().to_string()).filter(|v| !v.is_empty())
}

fn set_desktop_wallpaper(app: &AppHandle, file: &str) {
    core::bridge(app, &format!("wallpaper {file}"));
}

fn use_wallpaper(app: &AppHandle, id: &str) -> Value {
    let w = core::config(app)["wallpaper"].clone();
    if id == "original" {
        if let Some(original) = w["original"].as_str().filter(|s| !s.is_empty()) {
            set_desktop_wallpaper(app, original);
        }
        save(app, w, json!({ "current": null }));
        return state(app);
    }
    let folder = dir();
    let Some(file) = file_for(&folder, id) else { return state(app) };
    let mut patch = json!({ "current": id, "changedAt": core::now_ms() });
    let has_original = w["original"].as_str().is_some_and(|s| !s.is_empty());
    if !has_original && w["current"].is_null() {
        if let Some(original) = current_desktop_wallpaper().filter(|o| !o.starts_with(&*folder.to_string_lossy())) {
            patch["original"] = json!(original);
        }
    }
    set_desktop_wallpaper(app, &file.to_string_lossy());
    save(app, w, patch);
    state(app)
}

fn random_below(n: usize) -> usize {
    let mut bytes = [0u8; 8];
    let _ = getrandom::getrandom(&mut bytes);
    (u64::from_le_bytes(bytes) % n.max(1) as u64) as usize
}

// Indeks berikutnya: urut, atau acak selain yang sekarang.
pub fn next_index(len: usize, at: Option<usize>, shuffle: bool, random: usize) -> usize {
    if !shuffle {
        return at.map(|i| (i + 1) % len).unwrap_or(0);
    }
    let mut next = random % (len - 1).max(1);
    if let Some(at) = at {
        if next >= at {
            next += 1;
        }
    }
    next
}

fn slideshow_tick(app: &AppHandle) {
    let w = core::config(app)["wallpaper"].clone();
    let minutes = w["slideshow"].as_f64().unwrap_or(0.0);
    if minutes <= 0.0 {
        return;
    }
    let items = list(&dir());
    let changed_at = w["changedAt"].as_f64().unwrap_or(0.0);
    if items.len() < 2 || (core::now_ms() as f64) - changed_at < minutes * 60_000.0 {
        return;
    }
    let at = items.iter().position(|i| Value::String(i.id.clone()) == w["current"]);
    let shuffle = w["shuffle"] == json!(true);
    let next = next_index(items.len(), at, shuffle, random_below(items.len() - 1));
    use_wallpaper(app, &items[next].id);
    core::settings_changed(app);
}

// ---------- Pilih file ----------

// Dialog "Pilih gambar wallpaper" (IFileOpenDialog) di thread STA tersendiri; panel island tidak ditutup
// selama dialog terbuka.
fn pick(app: &AppHandle) -> Value {
    let owner = app.get_webview_window("settings").or_else(|| app.get_webview_window(crate::island::ISLAND));
    let hwnd = owner.as_ref().and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize);
    app.state::<crate::Core>().ui.lock().unwrap().keep_open = true;
    let picked = std::thread::spawn(move || dialog::open_images(hwnd)).join().unwrap_or_default();
    app.state::<crate::Core>().ui.lock().unwrap().keep_open = false;
    if let Some(win) = &owner {
        let _ = win.set_focus();
    }
    if picked.is_empty() {
        return state(app);
    }
    let folder = dir();
    let (mut last, mut error) = (None::<String>, None::<String>);
    for file in picked.iter().take(10) {
        let ext = Path::new(file).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let ext = if ext == "jpg" { "jpeg".to_string() } else { ext };
        let Ok(bytes) = std::fs::read(file) else {
            error = Some("Gambar tidak bisa dibaca.".into());
            continue;
        };
        match add_bytes(&folder, &format!("image/{ext}"), &bytes, core::now_ms() + if last.is_some() { 1 } else { 0 }) {
            Ok(id) => last = Some(id),
            Err(e) => error = Some(e),
        }
    }
    let state = match &last {
        Some(id) => use_wallpaper(app, id),
        None => state(app),
    };
    match error {
        Some(error) => with_error(state, &error),
        None => state,
    }
}

mod dialog {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};

    pub fn open_images(owner: Option<isize>) -> Vec<String> {
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let picked = show(owner).unwrap_or_default();
            if com {
                CoUninitialize();
            }
            picked
        }
    }

    unsafe fn show(owner: Option<isize>) -> windows::core::Result<Vec<String>> {
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(w!("Pilih gambar wallpaper"))?;
            let filters = [COMDLG_FILTERSPEC { pszName: w!("Gambar"), pszSpec: w!("*.jpg;*.jpeg;*.png;*.webp;*.bmp") }];
            dialog.SetFileTypes(&filters)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)?;
            // Dibatalkan = galat ERROR_CANCELLED → daftar kosong.
            if dialog.Show(owner.map(|h| HWND(h as _))).is_err() {
                return Ok(Vec::new());
            }
            let results = dialog.GetResults()?;
            let mut files = Vec::new();
            for i in 0..results.GetCount()? {
                let name = results.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                files.push(PCWSTR(name.0).to_string().unwrap_or_default());
                CoTaskMemFree(Some(name.0 as _));
            }
            Ok(files)
        }
    }
}

#[cfg(test)]
mod tests {
    // Port test/wallpaper.test.js (folder sementara, bukan folder data pengguna).
    use super::*;

    const PNG: &str = "data:image/png;base64,iVBORw0KGgo=";

    fn tmp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zeno-wall-{}", core::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn menambah_mendaftar_dan_menghapus() {
        let dir = tmp();
        let a = add(&dir, PNG, 1000).unwrap();
        let b = add(&dir, PNG, 2000).unwrap();
        let mut ids: Vec<String> = list(&dir).into_iter().map(|w| w.id).collect();
        ids.sort();
        assert_eq!(ids, vec![a.clone(), b.clone()]);
        assert_eq!(std::fs::read(dir.join(&a)).unwrap(), b"\x89PNG\r\n\x1a\n");
        assert!(file_for(&dir, &a).unwrap().ends_with(&a));
        assert!(remove(&dir, &a));
        assert_eq!(list(&dir).into_iter().map(|w| w.id).collect::<Vec<_>>(), vec![b]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn menolak_format_lain_dan_id_di_luar_folder() {
        let dir = tmp();
        assert!(add(&dir, "data:text/plain;base64,aGFp", 1).is_err());
        assert!(add(&dir, "bukan data url", 1).is_err());
        add(&dir, PNG, 3000).unwrap();
        assert!(file_for(&dir, "../config.json").is_none());
        assert!(file_for(&dir, "tidak-ada.png").is_none());
        assert!(!remove(&dir, "..\\config.json"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn folder_belum_ada_koleksi_kosong() {
        assert!(list(&tmp().join("belum-ada")).is_empty());
    }

    #[test]
    fn slideshow_berikutnya() {
        assert_eq!(next_index(3, Some(2), false, 0), 0);
        assert_eq!(next_index(3, None, false, 0), 0);
        // Acak tidak pernah memilih gambar yang sedang terpasang.
        for r in 0..10 {
            assert_ne!(next_index(3, Some(1), true, r), 1);
            assert!(next_index(3, Some(1), true, r) < 3);
        }
    }
}
