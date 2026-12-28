// Mode presentasi: berbagi layar (Zoom, Meet, Teams, ...) atau slideshow PowerPoint. Kartu tidak penting ditahan.

use super::input::{process_name, window_pid, window_text};
use super::Out;
use serde_json::json;
use std::collections::HashMap;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, IsWindowVisible};

const SHARING: [&str; 14] = [
    "is sharing your screen",
    "is sharing a window",
    "is sharing this tab",
    "is sharing your entire screen",
    "sedang membagikan",
    "membagikan layar",
    "berbagi layar",
    "sharing control bar",
    "bilah kontrol berbagi",
    "you are screen sharing",
    "you're sharing",
    "anda sedang berbagi",
    "stop sharing",
    "hentikan berbagi",
];

#[derive(Default)]
pub struct Present {
    last: Option<String>,
    names: HashMap<u32, String>,
}

fn label(app: &str, title: &str) -> &'static str {
    if title.contains("meet.google") {
        "Google Meet"
    } else if title.contains("teams.") {
        "Teams"
    } else if app.starts_with("zoom") {
        "Zoom"
    } else if app.contains("teams") {
        "Teams"
    } else if app.contains("webex") || app.starts_with("ciscocollab") {
        "Webex"
    } else if app == "powerpnt" {
        "PowerPoint"
    } else if app == "chrome" {
        "Chrome"
    } else if app == "msedge" {
        "Edge"
    } else if ["firefox", "brave", "opera"].contains(&app) {
        "Browser"
    } else if app == "slack" {
        "Slack"
    } else if app == "discord" {
        "Discord"
    } else {
        "Berbagi layar"
    }
}

pub fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

// Semua jendela tingkat atas yang terlihat.
pub fn visible_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(h: HWND, l: LPARAM) -> BOOL {
        if unsafe { IsWindowVisible(h) }.as_bool() {
            unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
        }
        true.into()
    }
    let mut list: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

impl Present {
    // Alasan presentasi ("Zoom", "PowerPoint", ...) atau "" bila tidak sedang presentasi.
    fn reason(&mut self) -> String {
        for h in visible_windows() {
            let class = class_name(h);
            if class == "screenClass" {
                return "PowerPoint".into();
            }
            if class == "ZPFloatToolbarClass" {
                return "Zoom".into();
            }
            let title = window_text(h);
            if title.is_empty() {
                continue;
            }
            let lower = title.to_lowercase();
            if !SHARING.iter().any(|s| lower.contains(s)) {
                continue;
            }
            let pid = window_pid(h);
            if self.names.len() > 400 {
                self.names.clear();
            }
            let app = self.names.entry(pid).or_insert_with(|| process_name(pid).to_lowercase()).clone();
            return label(&app, &lower).into();
        }
        String::new()
    }

    pub fn emit(&mut self, out: &Out) {
        let reason = self.reason();
        if self.last.as_ref() == Some(&reason) {
            return;
        }
        out.send("presenting", json!({ "reason": if reason.is_empty() { None } else { Some(reason.clone()) } }));
        self.last = Some(reason);
    }
}
