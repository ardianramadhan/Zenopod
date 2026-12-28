// Modul fitur Zenopod (port dari main.js + lib/*.js). Tiap fitur satu file, berdiri sendiri, dengan
// antarmuka `Feature` di bawah. Keadaan fitur disimpan di dalam modulnya (static Mutex / OnceLock).
// Fungsi lintas fitur (mis. stats::add, focus::focusing) adalah `pub fn` biasa di modul pemiliknya.

use serde_json::{Map, Value};
use tauri::AppHandle;

// Suasana sekitar
pub mod greet;
pub mod prayer;
pub mod weather;
// Produktivitas
pub mod focus;
pub mod habits;
pub mod pet;
pub mod reminders;
pub mod stats;
pub mod timers;
pub mod todos;
pub mod wellness;
// Developer
pub mod claude;
pub mod dev;
// Chat & suara
pub mod ask;
pub mod chat;
pub mod voice;
// Info & aktivitas
pub mod calendar;
pub mod live;
pub mod lyrics;
pub mod system;
// File & media
pub mod clipboard;
pub mod shelf;
pub mod snip;
pub mod theater;
pub mod vault;
pub mod wallpaper;
// Aplikasi
pub mod apps;
pub mod settings;
pub mod tray;
pub mod updater;

pub trait Feature: Sync {
    // Nama modul (untuk log & diagnosa).
    #[allow(dead_code)]
    fn name(&self) -> &'static str;
    // Sekali saat aplikasi siap: timer / thread latar, shortcut global.
    fn start(&self, _app: &AppHandle) {}
    // Island (re)load: kirim keadaan awal (padanan bagian 'kapsul:ready' di main.js).
    fn ready(&self, _app: &AppHandle) {}
    // ipcRenderer.send dari renderer. true = kanal ini milik fitur ini (sudah ditangani).
    fn send(&self, _app: &AppHandle, _channel: &str, _args: &[Value]) -> bool {
        false
    }
    // ipcRenderer.invoke. Some(hasil) = kanal ini milik fitur ini.
    fn invoke(&self, _app: &AppHandle, _channel: &str, _args: &[Value]) -> Option<Value> {
        None
    }
    // Config berubah (padanan loadConfig): daftar ulang shortcut, kirim ulang keadaan, dst.
    fn config_changed(&self, _app: &AppHandle) {}
    // Pesan dari modul native (type: privacy, usb, bluetooth, foreground, voices, speech, ocr, meet, presenting, ...).
    fn bridge(&self, _app: &AppHandle, _message: &Value) {}
    // Tombol di kartu peek. true = fitur ini sudah mengurus kartunya (tidak ditutup otomatis).
    fn peek_action(&self, _app: &AppHandle, _peek: &Value, _action: &str) -> Option<bool> {
        None
    }
    // Sumbangan bidang untuk settings:get (padanan settingsState()).
    fn settings_state(&self, _app: &AppHandle, _state: &mut Map<String, Value>) {}
    // Island dibuka / ditutup.
    fn expanded(&self, _app: &AppHandle, _open: bool) {}
}

pub static ALL: &[&dyn Feature] = &[
    &greet::Greet,
    &prayer::Prayer,
    &weather::Weather,
    &focus::Focus,
    &habits::Habits,
    &pet::Pet,
    &reminders::Reminders,
    &stats::Stats,
    &timers::Timers,
    &todos::Todos,
    &wellness::Wellness,
    &claude::Claude,
    &dev::Dev,
    &ask::Ask,
    &chat::Chat,
    &voice::Voice,
    &calendar::Calendar,
    &live::Live,
    &lyrics::Lyrics,
    &system::System,
    &clipboard::Clipboard,
    &shelf::Shelf,
    &snip::Snip,
    &theater::Theater,
    &vault::Vault,
    &wallpaper::Wallpaper,
    &apps::Apps,
    &settings::Settings,
    &tray::Tray,
    &updater::Updater,
];

pub fn start(app: &AppHandle) {
    for f in ALL {
        f.start(app);
    }
}

pub fn ready(app: &AppHandle) {
    for f in ALL {
        f.ready(app);
    }
}

pub fn send(app: &AppHandle, channel: &str, args: &[Value]) -> bool {
    ALL.iter().any(|f| f.send(app, channel, args))
}

pub fn invoke(app: &AppHandle, channel: &str, args: &[Value]) -> Option<Value> {
    ALL.iter().find_map(|f| f.invoke(app, channel, args))
}

pub fn config_changed(app: &AppHandle) {
    for f in ALL {
        f.config_changed(app);
    }
}

pub fn bridge(app: &AppHandle, message: &Value) {
    for f in ALL {
        f.bridge(app, message);
    }
}

pub fn peek_action(app: &AppHandle, peek: &Value, action: &str) -> Option<bool> {
    ALL.iter().find_map(|f| f.peek_action(app, peek, action))
}

pub fn settings_state(app: &AppHandle, state: &mut Map<String, Value>) {
    for f in ALL {
        f.settings_state(app, state);
    }
}

pub fn expanded(app: &AppHandle, open: bool) {
    for f in ALL {
        f.expanded(app, open);
    }
}
