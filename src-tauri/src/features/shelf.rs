// Kantong file: titip file sementara di island, seret keluar ke folder/aplikasi lain. main.js: Kantong file.
// shelf.json = daftar path (sama dengan versi Electron; file tidak disalin, hanya dicatat). Seret keluar memakai
// OLE (SHDoDragDrop) di thread utama, padanan webContents.startDrag.

use super::snip::imaging::{self, Format, Pixels};
use super::Feature;
use crate::core::{self, arg};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, SIZE};
use windows::Win32::Graphics::Gdi::{DeleteObject, GetDC, ReleaseDC};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, IDataObject, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Ole::{OleInitialize, DROPEFFECT_COPY, DROPEFFECT_LINK};
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, SHITEMID};
use windows::Win32::UI::Shell::{
    ILFree, IShellItemImageFactory, SHCreateDataObject, SHCreateItemFromParsingName, SHDoDragDrop, SHOpenFolderAndSelectItems,
    SHParseDisplayName, ShellExecuteW, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const MAX: usize = 30;
// Ikon file di detail Kantong.
const ICON_PX: i32 = 48;

#[derive(Clone)]
struct Item {
    id: String,
    path: String,
    name: String,
    size: Option<u64>,
    dir: bool,
    icon: Option<String>,
}

static SHELF: Mutex<Vec<Item>> = Mutex::new(Vec::new());
// Penambahan diproses satu per satu (urutan sama dengan yang dilepas).
static ADDING: Mutex<()> = Mutex::new(());

pub struct Shelf;

impl Feature for Shelf {
    fn name(&self) -> &'static str {
        "shelf"
    }

    fn start(&self, app: &AppHandle) {
        let paths: Vec<String> = std::fs::read_to_string(file())
            .ok()
            .and_then(|t| serde_json::from_str::<Vec<Value>>(&t).ok())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .filter(|p| Path::new(p).exists())
            .collect();
        add(app, paths);
    }

    fn ready(&self, app: &AppHandle) {
        send_shelf(app);
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            "kapsul:shelf-add" => {
                let paths = arg(args, 0).as_array().map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                add(app, paths);
            }
            "kapsul:shelf-remove" => remove(app, &ids(&arg(args, 0))),
            "kapsul:shelf-clear" => {
                let all: Vec<String> = SHELF.lock().unwrap().iter().map(|i| i.id.clone()).collect();
                remove(app, &all);
            }
            "kapsul:shelf-open" => {
                if let Some(item) = by_id(&id_of(&arg(args, 0))) {
                    shell_open(&item.path);
                }
            }
            "kapsul:shelf-reveal" => {
                if let Some(item) = by_id(&id_of(&arg(args, 0))) {
                    reveal(&item.path);
                }
            }
            "kapsul:shelf-drag" => drag(app, &ids(&arg(args, 0))),
            _ => return false,
        }
        true
    }
}

fn file() -> PathBuf {
    core::data_dir().join("shelf.json")
}

fn id_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

// Satu id atau daftar id.
fn ids(value: &Value) -> Vec<String> {
    match value.as_array() {
        Some(list) => list.iter().map(id_of).collect(),
        None => vec![id_of(value)],
    }
}

fn by_id(id: &str) -> Option<Item> {
    SHELF.lock().unwrap().iter().find(|i| i.id == id).cloned()
}

fn save(items: &[Item]) {
    let paths: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
    if let Err(error) = std::fs::write(file(), json!(paths).to_string()) {
        eprintln!("[zenopod] shelf simpan {error}");
    }
}

fn send_shelf(app: &AppHandle) {
    let list: Vec<Value> = SHELF
        .lock()
        .unwrap()
        .iter()
        .map(|i| json!({ "id": i.id, "name": i.name, "size": i.size, "dir": i.dir, "icon": i.icon }))
        .collect();
    core::emit(app, "kapsul:shelf", Value::Array(list));
}

fn entry(path: &str) -> Option<Item> {
    let meta = std::fs::metadata(path).ok()?;
    let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| path.to_string());
    Some(Item {
        id: core::new_id(),
        path: path.to_string(),
        name,
        size: (!meta.is_dir()).then_some(meta.len()),
        dir: meta.is_dir(),
        icon: icon(path),
    })
}

// Ikon shell (seperti app.getFileIcon) sebagai PNG data URL. Butuh COM di thread pemanggil.
fn icon(path: &str) -> Option<String> {
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let bitmap = factory.GetImage(SIZE { cx: ICON_PX, cy: ICON_PX }, SIIGBF_ICONONLY).ok()?;
        let dc = GetDC(None);
        let pixels = imaging::bitmap_pixels(dc, bitmap, ICON_PX as u32, ICON_PX as u32);
        ReleaseDC(None, dc);
        let _ = DeleteObject(bitmap.into());
        let mut bgra = pixels?;
        // Bitmap shell ber-alpha premultiplied; PNG butuh alpha lurus.
        for px in bgra.chunks_exact_mut(4) {
            let a = px[3] as u32;
            if a > 0 && a < 255 {
                for c in &mut px[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        let png = imaging::encode(&Pixels { width: ICON_PX as u32, height: ICON_PX as u32, bgra }, Format::Png, None)?;
        Some(imaging::data_url("image/png", &png))
    }
}

// Ikon dibaca di thread latar (bisa lambat untuk file jaringan), lalu kantong disimpan & dikirim.
// pub: untuk path file yang dilepas ke island bila diteruskan dari Rust (lihat catatan drag-drop).
pub fn add(app: &AppHandle, paths: Vec<String>) {
    let app = app.clone();
    std::thread::spawn(move || {
        let _turn = ADDING.lock().unwrap();
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
        for path in paths {
            let known = SHELF.lock().unwrap().iter().any(|i| i.path == path);
            if known || !Path::new(&path).is_absolute() {
                continue;
            }
            // File sudah tidak ada = dilewati.
            if let Some(item) = entry(&path) {
                let mut shelf = SHELF.lock().unwrap();
                if !shelf.iter().any(|i| i.path == path) {
                    shelf.push(item);
                }
            }
        }
        {
            let mut shelf = SHELF.lock().unwrap();
            let extra = shelf.len().saturating_sub(MAX);
            shelf.drain(..extra);
            save(&shelf);
        }
        if com {
            unsafe { CoUninitialize() };
        }
        send_shelf(&app);
    });
}

fn remove(app: &AppHandle, ids: &[String]) {
    {
        let mut shelf = SHELF.lock().unwrap();
        shelf.retain(|i| !ids.contains(&i.id));
        save(&shelf);
    }
    send_shelf(app);
}

// ---------- Shell ----------

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

// Buka file / folder / URL dengan aplikasi bawaan (shell.openPath / openExternal). Di thread latar dengan COM
// apartemen tunggal, seperti saran dokumentasi ShellExecute.
pub fn shell_open(target: &str) {
    let target = target.to_string();
    std::thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let file = wide(&target);
        let verb = wide("open");
        let result = ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(file.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        if result.0 as isize <= 32 {
            eprintln!("[zenopod] gagal membuka {target}");
        }
        if com {
            CoUninitialize();
        }
    });
}

// PIDL absolut dari path; dibebaskan oleh pemanggil (ILFree).
unsafe fn pidl(path: &str) -> Option<*mut ITEMIDLIST> {
    let mut out: *mut ITEMIDLIST = std::ptr::null_mut();
    unsafe { SHParseDisplayName(&HSTRING::from(path), None, &mut out, 0, None).ok()? };
    (!out.is_null()).then_some(out)
}

// Tampilkan di folder (shell.showItemInFolder): Explorer terbuka dengan file terpilih.
fn reveal(path: &str) {
    let path = path.to_string();
    std::thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        if let Some(item) = pidl(&path) {
            if let Err(error) = SHOpenFolderAndSelectItems(item, None, 0) {
                eprintln!("[zenopod] tampilkan di folder: {}", error.message());
            }
            ILFree(Some(item));
        }
        if com {
            CoUninitialize();
        }
    });
}

// Data object shell (CF_HDROP + daftar item shell) untuk beberapa file dari folder mana pun: PIDL absolut
// relatif terhadap Desktop (PIDL kosong).
pub fn data_object(paths: &[String]) -> Option<IDataObject> {
    unsafe {
        let pidls: Vec<*mut ITEMIDLIST> = paths.iter().filter_map(|p| pidl(p)).collect();
        if pidls.len() != paths.len() {
            for p in pidls {
                ILFree(Some(p));
            }
            return None;
        }
        let desktop = ITEMIDLIST { mkid: SHITEMID { cb: 0, abID: [0] } };
        let children: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| *p as *const _).collect();
        let data = SHCreateDataObject::<_, IDataObject>(Some(&desktop), Some(&children), None);
        for p in pidls {
            ILFree(Some(p));
        }
        data.map_err(|error| eprintln!("[zenopod] data seret: {}", error.message())).ok()
    }
}

// Seret keluar. Renderer membatalkan seret bawaan browser di dragstart lalu mengirim kanal ini selagi tombol
// mouse masih ditekan; DoDragDrop dijalankan setelah handler IPC selesai (loop modal OLE sendiri).
fn drag(app: &AppHandle, ids: &[String]) {
    let paths: Vec<String> = {
        let shelf = SHELF.lock().unwrap();
        ids.iter().filter_map(|id| shelf.iter().find(|i| &i.id == id)).filter(|i| Path::new(&i.path).exists()).map(|i| i.path.clone()).collect()
    };
    if paths.is_empty() {
        return;
    }
    let owner = app.get_webview_window(crate::island::ISLAND).and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize);
    let _ = app.run_on_main_thread(move || unsafe {
        // Thread utama tao sudah OLE; dipanggil lagi hanya menaikkan hitungan.
        let _ = OleInitialize(None);
        let Some(data) = data_object(&paths) else { return };
        let owner = owner.map(|h| HWND(h as _));
        if let Err(error) = SHDoDragDrop(owner, &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK) {
            eprintln!("[zenopod] seret file: {}", error.message());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::{ReleaseStgMedium, CF_HDROP};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    // Data object berisi CF_HDROP dengan file dari dua folder berbeda (hanya file sementara).
    #[test]
    fn data_seret_berisi_cf_hdrop() {
        let base = std::env::temp_dir().join(format!("zeno-shelf-{}", core::new_id()));
        let (a, b) = (base.join("satu"), base.join("dua"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let files = [a.join("x.txt"), b.join("y.txt")];
        for f in &files {
            std::fs::write(f, "hai").unwrap();
        }
        let paths: Vec<String> = files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
        unsafe {
            let _ = OleInitialize(None);
            let data = data_object(&paths).expect("data object");
            let format = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
            let mut medium = data.GetData(&format).expect("CF_HDROP");
            let global = medium.u.hGlobal;
            let drop = HDROP(GlobalLock(global));
            let count = DragQueryFileW(drop, u32::MAX, None);
            let mut got = Vec::new();
            for i in 0..count {
                let mut buf = [0u16; 520];
                let n = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                got.push(String::from_utf16_lossy(&buf[..n]));
            }
            let _ = GlobalUnlock(global);
            ReleaseStgMedium(&mut medium);
            assert_eq!(got.len(), 2);
            for (got, want) in got.iter().zip(&paths) {
                assert!(got.eq_ignore_ascii_case(want), "{got} != {want}");
            }
        }
        let _ = std::fs::remove_dir_all(base);
    }
}
