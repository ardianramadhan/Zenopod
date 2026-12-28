// File yang dilepas ke island → kantong file. WebView2 tidak memberi path lewat objek File, jadi
// renderer/tauri-bridge.js mengirim File-nya lewat chrome.webview.postMessageWithAdditionalObjects
// ('zenopod:shelf-add'), dan path aslinya dibaca di sini (ICoreWebView2File).
// Penangan drag-drop bawaan Tauri dimatikan untuk island supaya event dragenter/drop DOM tetap jalan.

use tauri::{AppHandle, WebviewWindow};

pub fn install(app: &AppHandle, win: &WebviewWindow) {
    let app = app.clone();
    let _ = win.with_webview(move |webview| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2File, ICoreWebView2WebMessageReceivedEventArgs2};
        use webview2_com::{take_pwstr, WebMessageReceivedEventHandler};
        use windows_core::{Interface, PWSTR};

        let Ok(core) = webview.controller().CoreWebView2() else { return };
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_webview, args| {
            let Some(args) = args else { return Ok(()) };
            // Pesan IPC Tauri juga lewat sini: hanya pesan kita yang diproses.
            let mut text = PWSTR::null();
            if args.TryGetWebMessageAsString(&mut text).is_err() || take_pwstr(text) != "zenopod:shelf-add" {
                return Ok(());
            }
            let objects = args.cast::<ICoreWebView2WebMessageReceivedEventArgs2>()?.AdditionalObjects()?;
            let mut paths = Vec::new();
            let mut count = 0u32;
            objects.Count(&mut count)?;
            for i in 0..count {
                if let Ok(file) = objects.GetValueAtIndex(i)?.cast::<ICoreWebView2File>() {
                    let mut path = PWSTR::null();
                    if file.Path(&mut path).is_ok() {
                        paths.push(take_pwstr(path));
                    }
                }
            }
            if !paths.is_empty() {
                crate::features::shelf::add(&app, paths);
            }
            Ok(())
        }));
        let mut token = Default::default();
        let _ = core.add_WebMessageReceived(&handler, &mut token);
    });
}
