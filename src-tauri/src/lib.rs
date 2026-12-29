// Zenopod versi Rust (Tauri). Tampilan sama dengan versi Electron (renderer/), logika utama di sini.
// Fitur ada di src/features (satu modul per fitur); kanal yang tidak dimiliki siapa pun dicatat di ipc.rs.

mod bridge;
mod config;
pub mod core;
mod drop;
mod features;
mod island;
mod ipc;
mod native;
mod secure;

use serde_json::Value;
use std::sync::Mutex;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

pub struct Core {
    pub config: Mutex<Value>,
    pub ui: Mutex<island::Ui>,
    pub bridge: Mutex<bridge::Bridge>,
}

// Argumen WebView2, sama untuk semua jendela (satu lingkungan WebView2 harus memakai argumen yang sama).
// Hemat memori (diukur, lihat catatan rilis Tauri): tanpa GPU seperti versi Electron, mode perangkat
// low-end (cache lebih kecil), V8 lite, serta GPU & network di dalam proses utama WebView2
// (2 proses lebih sedikit). Hasil: ±257 → ±184 MB private untuk seluruh aplikasi.
// Build debug + ZENOPOD_CDP=<port>: bisa diperiksa lewat DevTools Protocol (uji tampilan).
pub fn browser_args() -> String {
    #[allow(unused_mut)]
    let mut args = [
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection",
        "--disable-gpu",
        "--disable-gpu-compositing",
        "--in-process-gpu",
        "--enable-features=NetworkServiceInProcess,NetworkServiceInProcess2",
        "--enable-low-end-device-mode",
        "--js-flags=--lite-mode",
    ]
    .join(" ");
    #[cfg(debug_assertions)]
    if let Ok(port) = std::env::var("ZENOPOD_CDP") {
        args.push_str(&format!(" --remote-debugging-port={port}"));
    }
    args
}

pub fn run() {
    tauri::Builder::default()
        // Dibuka lagi saat sudah berjalan = buka panel.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            island::set_expanded(app, true, true, true);
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![ipc::ipc_send, ipc::ipc_invoke])
        .setup(|app| {
            app.manage(Core {
                config: Mutex::new(config::read()),
                ui: Mutex::new(island::Ui::default()),
                bridge: Mutex::new(bridge::Bridge::default()),
            });
            let handle = app.handle().clone();

            let (b, scale) = island::target_bounds(&handle);
            let win = WebviewWindowBuilder::new(app, island::ISLAND, WebviewUrl::App("index.html".into()))
                .additional_browser_args(&browser_args())
                .title("Zenopod")
                .inner_size(b.2, b.3)
                .position(b.0, b.1)
                .transparent(true)
                .decorations(false)
                .shadow(false)
                .resizable(false)
                .maximizable(false)
                .minimizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .focused(false)
                .visible(true)
                // File yang dilepas ditangani halaman (event DOM) + drop.rs, bukan penangan Tauri.
                .disable_drag_drop_handler()
                .build()?;
            drop::install(&handle, &win);
            {
                let core = handle.state::<Core>();
                let mut ui = core.ui.lock().unwrap();
                ui.bounds = b;
                ui.scale = scale;
            }
            // Posisi awal builder memakai skala monitor utama: tempatkan ulang di monitor island yang benar.
            island::resize(&handle);

            // Klik di luar island = tutup panel (kecuali selama dialog pilih file dari panel).
            let blur = handle.clone();
            win.on_window_event(move |event| {
                if let WindowEvent::Focused(false) = event {
                    if !blur.state::<Core>().ui.lock().unwrap().keep_open {
                        island::set_expanded(&blur, false, false, false);
                    }
                }
            });

            // Shortcut island (config.shortcut) didaftarkan modul Pengaturan (features/settings.rs).

            // Mulai dalam keadaan tertutup = hemat memori (setelah WebView2 siap).
            let idle = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(4));
                island::memory_level(&idle, true);
            });

            bridge::start(handle.clone());
            features::start(&handle);
            core::watch_config(handle.clone());
            island::start_cursor_loop(handle.clone());
            island::guard_topmost(handle);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Zenopod gagal berjalan");
}
