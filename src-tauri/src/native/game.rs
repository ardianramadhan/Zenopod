// Mode game: game layar penuh sedang di depan (Steam, Epic, dll.). Island diam & tidak merebut posisi
// paling atas, kartu tidak penting ditahan (lihat features/live.rs).

use super::input::{process_path, window_pid};
use super::present::class_name;
use super::Out;
use serde_json::json;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowRect};

// Folder tempat launcher memasang game.
const GAME_DIRS: [&str; 8] = [
    "\\steamapps\\common\\",
    "\\epic games\\",
    "\\riot games\\",
    "\\xboxgames\\",
    "\\gog galaxy\\games\\",
    "\\ubisoft game launcher\\games\\",
    "\\ea games\\",
    "\\battle.net\\",
];

// Kelas jendela bawaan mesin game.
const ENGINE_CLASSES: [&str; 5] = ["UnityWndClass", "UnrealWindow", "SDL_app", "GLFW30", "CryENGINE"];

// Jendela desktop & taskbar yang juga menutupi layar tetapi bukan game.
const SHELL_CLASSES: [&str; 4] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

#[derive(Default)]
pub struct Game {
    last: Option<String>,
}

// Jendela menutupi seluruh monitor tempatnya berada (layar penuh eksklusif atau borderless).
fn covers_monitor(h: windows::Win32::Foundation::HWND) -> bool {
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(h, &mut rect).is_err() {
            return false;
        }
        let monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
        let m = info.rcMonitor;
        rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
    }
}

impl Game {
    // Nama game (nama file program) atau "" bila tidak sedang main game.
    fn name(&self) -> String {
        let h = unsafe { GetForegroundWindow() };
        if h.0.is_null() {
            return String::new();
        }
        let pid = window_pid(h);
        if pid == 0 || pid == std::process::id() {
            return String::new();
        }
        let class = class_name(h);
        if SHELL_CLASSES.contains(&class.as_str()) || !covers_monitor(h) {
            return String::new();
        }
        let path = process_path(pid).unwrap_or_default();
        let d3d = unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
        let lower = path.to_lowercase();
        let game = d3d || GAME_DIRS.iter().any(|d| lower.contains(d)) || ENGINE_CLASSES.contains(&class.as_str());
        if !game {
            return String::new();
        }
        std::path::Path::new(&path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Game".into())
    }

    pub fn emit(&mut self, out: &Out) {
        let name = self.name();
        if self.last.as_ref() == Some(&name) {
            return;
        }
        out.send("game", json!({ "name": if name.is_empty() { None } else { Some(name.clone()) } }));
        self.last = Some(name);
    }
}
