// Kontrol rapat: kamera / mikrofon lewat pintasan bawaan aplikasi rapat (Zoom, Teams, Meet di browser, ...).

use super::input::{process_name, window_pid, window_text};
use super::present::visible_windows;
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
};
use windows::Win32::System::Threading::AttachThreadInput;

const BROWSERS: [&str; 5] = ["chrome", "msedge", "firefox", "brave", "opera"];

// Judul tab Google Meet: "Meet - ...", "Meet – ...", "Google Meet", "meet.google.com".
fn meet_title(title: &str) -> bool {
    let lower = title.to_lowercase();
    if lower.contains("google meet") || lower.contains("meet.google.com") {
        return true;
    }
    lower.strip_prefix("meet").is_some_and(|rest| matches!(rest.trim_start().chars().next(), Some('-' | '–')))
}

// Jendela rapat Zoom ("Zoom Meeting" / "Rapat Zoom"), bukan jendela utama Zoom Workplace.
fn zoom_meeting(title: &str) -> bool {
    let lower = title.to_lowercase();
    ["zoom meeting", "rapat zoom", "zoom webinar"].iter().any(|t| lower.contains(t))
}

// Tab Meet di browser; jendela rapat Zoom; selain itu jendela terbesar milik aplikasi rapat itu.
fn find(app: &str) -> Option<HWND> {
    let browser = BROWSERS.contains(&app);
    let mut best = None;
    let mut best_area = 0i64;
    for h in visible_windows() {
        let title = window_text(h);
        if title.is_empty() {
            continue;
        }
        let name = process_name(window_pid(h)).to_lowercase();
        if browser {
            if BROWSERS.contains(&name.as_str()) && meet_title(&title) {
                return Some(h);
            }
            continue;
        }
        if app == "zoom" {
            if name == "zoom" && zoom_meeting(&title) {
                return Some(h);
            }
            continue;
        }
        if !(name == app || (app.contains("teams") && name.contains("teams"))) {
            continue;
        }
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(h, &mut r);
        }
        let area = (r.right - r.left) as i64 * (r.bottom - r.top) as i64;
        if area > best_area {
            best_area = area;
            best = Some(h);
        }
    }
    best
}

// Pintasan bawaan tiap aplikasi rapat (Ctrl 0x11, Shift 0x10, Alt 0x12).
fn keys(app: &str, action: &str) -> Option<&'static [u8]> {
    let cam = action == "camera";
    Some(if app == "zoom" {
        if cam { &[0x12, 0x56] } else { &[0x12, 0x41] }
    } else if app.contains("teams") {
        if cam { &[0x11, 0x10, 0x4F] } else { &[0x11, 0x10, 0x4D] }
    } else if app == "webex" || app == "ciscocollabhost" {
        if cam { &[0x11, 0x10, 0x56] } else { &[0x11, 0x4D] }
    } else if app == "skype" {
        if cam { &[0x11, 0x10, 0x4B] } else { &[0x11, 0x4D] }
    } else if BROWSERS.contains(&app) {
        if cam { &[0x11, 0x45] } else { &[0x11, 0x44] }
    } else {
        return None;
    })
}

fn focus(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let me = GetCurrentThreadId();
        let _ = AttachThreadInput(me, fg_thread, true);
        let _ = BringWindowToTop(h);
        let _ = SetForegroundWindow(h);
        let _ = AttachThreadInput(me, fg_thread, false);
    }
}

// action: "camera" | "mic" | "show". Hasil: ok | none (jendela tidak ketemu) | unsupported.
pub fn run(app: &str, action: &str) -> &'static str {
    let app = app.to_lowercase();
    let Some(h) = find(&app) else { return "none" };
    if action == "show" {
        focus(h);
        return "ok";
    }
    let Some(keys) = keys(&app, action) else { return "unsupported" };
    let previous = unsafe { GetForegroundWindow() };
    focus(h);
    thread::sleep(Duration::from_millis(150));
    unsafe {
        for &k in keys {
            keybd_event(k, 0, KEYBD_EVENT_FLAGS(0), 0);
        }
        for &k in keys.iter().rev() {
            keybd_event(k, 0, KEYEVENTF_KEYUP, 0);
        }
    }
    thread::sleep(Duration::from_millis(120));
    if !previous.is_invalid() && previous != h {
        focus(previous);
    }
    "ok"
}
