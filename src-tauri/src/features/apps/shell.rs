// Shell Windows untuk peluncur: ikon file / aplikasi Store (pengganti app.getFileIcon & logo manifest),
// daftar shell:AppsFolder (pengganti Get-StartApps lewat PowerShell), membaca shortcut, ShellExecute,
// dan dialog pilih folder. Semua panggilan COM berjalan di thread STA sendiri (lihat com_thread).

use base64::Engine;
use std::path::{Path, PathBuf};
use windows::core::{Interface, GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::{HWND, PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IEnumShellItems, IFileOpenDialog, IShellItem, IShellItem2, IShellItemImageFactory, IShellLinkW, SHCreateItemFromParsingName,
    SHGetKnownFolderItem, ShellExecuteW, ShellLink, BHID_EnumItems, FOLDERID_AppsFolder, FOS_PICKFOLDERS, KF_FLAG_DEFAULT, SIGDN_FILESYSPATH,
    SIGDN_NORMALDISPLAY, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

// System.AppUserModel.ID
const PKEY_APP_USER_MODEL_ID: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };

// Jalankan f di thread baru yang sudah CoInitialize (STA): thread pool invoke bisa sudah memakai mode COM lain.
pub fn com_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    std::thread::spawn(move || unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = f();
        if init {
            CoUninitialize();
        }
        result
    })
    .join()
    .ok()
}

fn take_pwstr(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let text = unsafe { p.to_string().ok() };
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    text
}

// ---------- Ikon ----------

// HBITMAP 32-bit dari shell → PNG data URL. Shell memberi alpha premultiplied; dikembalikan ke alpha biasa.
fn bitmap_png(hbmp: HBITMAP) -> Option<String> {
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(hbmp.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 || w > 1024 || h > 1024 {
            return None;
        }
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // atas ke bawah
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, hbmp, 0, h as u32, Some(bgra.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines == 0 {
            return None;
        }
        png_data_url(w as u32, h as u32, bgra)
    }
}

fn png_data_url(w: u32, h: u32, mut px: Vec<u8>) -> Option<String> {
    let no_alpha = px.chunks(4).all(|p| p[3] == 0);
    let premultiplied = !no_alpha && px.chunks(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);
    for p in px.chunks_mut(4) {
        p.swap(0, 2); // BGRA → RGBA
        if no_alpha {
            p[3] = 255;
        } else if premultiplied && p[3] > 0 && p[3] < 255 {
            let a = p[3] as u32;
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&px).ok()?;
    }
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(out)))
}

fn shell_item_icon(item: &IShellItem, size: i32) -> Option<String> {
    unsafe {
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let hbmp = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY).ok()?;
        let url = bitmap_png(hbmp);
        let _ = DeleteObject(hbmp.into());
        url
    }
}

// Ikon untuk path / nama parsing shell (mis. "shell:AppsFolder\<AUMID>"). Harus dari thread com_thread.
pub fn icon(parsing_name: &str, size: i32) -> Option<String> {
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(parsing_name), None).ok()? };
    shell_item_icon(&item, size)
}

// Shortcut (.lnk) dibaca sampai ke ikon/aplikasi aslinya; kalau tidak, Windows memberi ikon shortcut kosong.
pub fn icon_source(file: &Path) -> PathBuf {
    let is_lnk = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    if !is_lnk {
        return file.to_path_buf();
    }
    unsafe {
        let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else { return file.to_path_buf() };
        let Ok(persist) = link.cast::<IPersistFile>() else { return file.to_path_buf() };
        if persist.Load(&HSTRING::from(file.as_os_str()), STGM_READ).is_err() {
            return file.to_path_buf();
        }
        let mut buf = [0u16; 1024];
        let mut index = 0;
        if link.GetIconLocation(&mut buf, &mut index).is_ok() {
            let icon = PathBuf::from(wide(&buf));
            if !icon.as_os_str().is_empty() && icon.exists() {
                return icon;
            }
        }
        let mut buf = [0u16; 1024];
        if link.GetPath(&mut buf, std::ptr::null_mut(), 0).is_ok() {
            let target = PathBuf::from(wide(&buf));
            if !target.as_os_str().is_empty() && target.exists() {
                return target;
            }
        }
    }
    file.to_path_buf()
}

fn wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if end == 0 {
        return String::new(); // expand_env("") = "." (ada), jadi jangan dinormalisasi
    }
    // %VARIABEL% di lokasi ikon (mis. %SystemRoot%\system32\shell32.dll).
    super::expand_env(&String::from_utf16_lossy(&buf[..end]))
}

// Ikon file seperti app.getFileIcon (32 px di Windows).
pub fn file_icon(file: &Path) -> Option<String> {
    icon(&icon_source(file).to_string_lossy(), 32)
}

// ---------- shell:AppsFolder ----------

pub struct StartApp {
    pub name: String,
    pub aumid: String,
    pub icon: Option<String>,
}

// Semua aplikasi di Start (seperti Get-StartApps). with_icons = ikon 32 px sekalian.
pub fn apps_folder(with_icons: bool) -> Vec<StartApp> {
    let mut list = Vec::new();
    unsafe {
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else { return list };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return list };
        loop {
            let mut slot = [None];
            let mut fetched = 0u32;
            if items.Next(&mut slot, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = slot[0].take() else { break };
            let Ok(item2) = item.cast::<IShellItem2>() else { continue };
            let Some(aumid) = item2.GetString(&PKEY_APP_USER_MODEL_ID).ok().and_then(take_pwstr) else { continue };
            let Some(name) = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok().and_then(take_pwstr) else { continue };
            let icon = if with_icons { shell_item_icon(&item, 32) } else { None };
            list.push(StartApp { name, aumid, icon });
        }
    }
    list
}

// ---------- Membuka & memilih ----------

// shell.openPath / shell.openExternal: file, folder, atau URL dengan aplikasi bawaannya.
pub fn open(target: &str) {
    let target = target.to_string();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(target.as_str()), None, None, SW_SHOWNORMAL);
    });
}

// Dialog pilih folder (modal terhadap owner). None = dibatalkan.
pub fn pick_folder(owner: isize, title: &str) -> Option<String> {
    let title = title.to_string();
    com_thread(move || unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS).ok()?;
        let _ = dialog.SetTitle(&HSTRING::from(title.as_str()));
        let owner = (owner != 0).then_some(HWND(owner as *mut _));
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        take_pwstr(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?)
    })
    .flatten()
}
