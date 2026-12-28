// Mengetik (tanpa membaca tombol), Caps/Num Lock, aplikasi aktif, wallpaper; plus bantuan jendela & proses.

use super::Out;
use serde_json::json;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, POINT};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, GetLastInputInfo, LASTINPUTINFO, VK_CAPITAL, VK_NUMLOCK};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, SystemParametersInfoW, SPIF_SENDCHANGE,
    SPIF_UPDATEINIFILE, SPI_SETDESKWALLPAPER,
};

pub fn window_text(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn window_pid(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

// Path lengkap file program sebuah proses.
pub fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(handle);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

// Nama proses tanpa .exe, seperti Process.ProcessName di .NET ("chrome", "Zoom").
pub fn process_name(pid: u32) -> String {
    process_path(pid)
        .and_then(|p| std::path::Path::new(&p).file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

// Keterangan file (FileDescription), mis. "Google Chrome".
fn file_description(path: &str) -> Option<String> {
    unsafe {
        let file = HSTRING::from(path);
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&file, None, size, data.as_mut_ptr().cast()).ok()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(data.as_ptr().cast(), windows::core::w!("\\VarFileInfo\\Translation"), &mut ptr, &mut len).as_bool() || len < 4 {
            return None;
        }
        let lang = *(ptr as *const u16);
        let code = *(ptr as *const u16).add(1);
        let key = HSTRING::from(format!("\\StringFileInfo\\{lang:04x}{code:04x}\\FileDescription"));
        if !VerQueryValueW(data.as_ptr().cast(), PCWSTR(key.as_ptr()), &mut ptr, &mut len).as_bool() || len == 0 {
            return None;
        }
        let text = std::slice::from_raw_parts(ptr as *const u16, len as usize);
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        Some(String::from_utf16_lossy(&text[..end]))
    }
}

pub fn set_wallpaper(file: &str) {
    let mut path: Vec<u16> = file.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let _ = SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(path.as_mut_ptr().cast()), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE);
    }
}

#[derive(Default)]
pub struct Input {
    last_input: u32,
    last_cursor: (i32, i32),
    typing_until: Option<Instant>,
    typing: bool,
    last_locks: Option<(bool, bool)>,
    names: HashMap<u32, Option<String>>,
    last_foreground: Option<String>,
}

impl Input {
    // Mengetik = ada input baru sementara kursor mouse diam. Tombol yang ditekan TIDAK dibaca.
    pub fn typing(&mut self, out: &Out) {
        let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        let mut p = POINT::default();
        unsafe {
            let _ = GetLastInputInfo(&mut info);
            let _ = GetCursorPos(&mut p);
        }
        let cursor = (p.x, p.y);
        if self.last_input != 0 && info.dwTime != self.last_input && cursor == self.last_cursor {
            self.typing_until = Some(Instant::now() + Duration::from_millis(1400));
        }
        self.last_input = info.dwTime;
        self.last_cursor = cursor;
        let active = self.typing_until.is_some_and(|t| t > Instant::now());
        if active != self.typing {
            self.typing = active;
            out.send("typing", json!({ "active": active }));
        }
    }

    pub fn locks(&mut self, out: &Out, force: bool) {
        let (caps, num) = unsafe { (GetKeyState(VK_CAPITAL.0 as i32) & 1 != 0, GetKeyState(VK_NUMLOCK.0 as i32) & 1 != 0) };
        if !force && self.last_locks == Some((caps, num)) {
            return;
        }
        self.last_locks = Some((caps, num));
        out.send("locks", json!({ "caps": caps, "num": num }));
    }

    pub fn foreground(&mut self, out: &Out) {
        let h = unsafe { GetForegroundWindow() };
        let pid = window_pid(h);
        let (mut name, mut process) = (None, None);
        if pid > 0 {
            let path = process_path(pid);
            let proc_name = path
                .as_deref()
                .and_then(|p| std::path::Path::new(p).file_stem())
                .map(|s| s.to_string_lossy().into_owned());
            if let Some(proc_name) = proc_name {
                name = if proc_name == "ApplicationFrameHost" {
                    Some(window_text(h)) // aplikasi Store: judul jendela
                } else if proc_name == "LockApp" || proc_name == "Idle" {
                    None
                } else {
                    if self.names.len() > 300 {
                        self.names.clear();
                    }
                    self.names
                        .entry(pid)
                        .or_insert_with(|| {
                            let desc = path.as_deref().and_then(file_description).map(|d| d.trim().to_string());
                            Some(desc.filter(|d| !d.is_empty() && d.chars().count() <= 40).unwrap_or_else(|| proc_name.clone()))
                        })
                        .clone()
                };
                process = Some(proc_name);
            }
        }
        let key = format!("{pid}|{name:?}");
        if self.last_foreground.as_ref() == Some(&key) {
            return;
        }
        self.last_foreground = Some(key);
        out.send("foreground", json!({ "app": name, "process": process }));
    }
}
