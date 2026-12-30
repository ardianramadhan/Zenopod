// Pengganti helper/ZenoBridge.exe di dalam proses Zenopod (tanpa .NET, ±50 MB lebih hemat).
// Pesan & perintah sama persis dengan helper C# (lihat helper/ZenoBridge.cs), sehingga bridge.rs tidak berubah:
// pesan → bridge::handle(), perintah satu baris (toggle, seek 1234, quick volume 40, ...) → command().

mod devices;
mod game;
mod input;
mod media;
mod meet;
mod net;
mod notify;
mod ocr;
mod present;
mod quick;
mod speech;
mod wake;
mod winrt;

use serde_json::{json, Value};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use tauri::AppHandle;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

static COMMANDS: OnceLock<Mutex<Sender<String>>> = OnceLock::new();

// Pesan ke Zenopod, bentuknya sama dengan satu baris JSON dari helper C#.
pub struct Out {
    app: AppHandle,
}

impl Out {
    pub fn send(&self, kind: &str, mut message: Value) {
        message["type"] = json!(kind);
        crate::bridge::handle(&self.app, message);
    }
}

// Panggilan "Ok Zeno" (native/wake.rs): nyalakan / matikan pendengar frasa panggilan.
pub fn wake(on: bool, competitor: bool) {
    wake::set(on, competitor);
}

pub fn command(line: &str) {
    if let Some(tx) = COMMANDS.get() {
        let _ = tx.lock().unwrap().send(line.to_string());
    }
}

fn attempt(what: &str, result: windows::core::Result<()>) {
    if let Err(error) = result {
        eprintln!("[native] {what}: {error}");
    }
}

pub fn start(app: AppHandle) {
    wake::start(app.clone());
    let (tx, rx) = channel::<String>();
    let _ = COMMANDS.set(Mutex::new(tx));
    thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let out = Out { app };
        let mut media = media::Media::new();
        let mut notify = notify::Notify::new(&out);
        let mut quick = quick::Quick::new();
        let mut devices = devices::Devices::default();
        let mut input = input::Input::default();
        let mut net = net::Net::default();
        let mut present = present::Present::default();
        let mut game = game::Game::default();
        let speech = speech::Speech::new();

        attempt("media", media.emit(&out, true));
        attempt("notifications", notify.emit(&out, true));
        attempt("voices", speech.voices(&out));
        attempt("quick", quick.emit(&out, true));
        attempt("bluetooth", devices.bluetooth(&out, true));
        attempt("usb", devices.usb(&out, true));
        devices.privacy(&out, true);
        input.locks(&out, true);

        // Loop seperti helper C#: perintah ditunggu ≤300 ms, pemeriksaan cepat tiap putaran,
        // sisanya tiap ±0,9 dtk (musik, notifikasi, internet) dan lebih jarang (USB, Bluetooth, kontrol cepat).
        let (mut fast, mut slow) = (0u32, 0u32);
        loop {
            match rx.recv_timeout(Duration::from_millis(300)) {
                Ok(line) => {
                    run(&out, &line, &mut media, &mut notify, &mut quick, &mut devices, &speech);
                    thread::sleep(Duration::from_millis(150));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            input.typing(&out);
            input.locks(&out, false);
            quick.check_volume(&out);
            fast += 1;
            if fast < 3 {
                continue;
            }
            fast = 0;
            attempt("media", media.emit(&out, false));
            attempt("notifications", notify.emit(&out, false));
            input.foreground(&out);
            net.emit(&out);
            slow += 1;
            if slow % 2 == 0 {
                attempt("usb", devices.usb(&out, false));
                devices.privacy(&out, false);
                present.emit(&out);
                game.emit(&out);
                quick.check_brightness(&out);
            }
            if slow >= 6 {
                slow = 0;
                attempt("quick", quick.emit(&out, false));
                attempt("bluetooth", devices.bluetooth(&out, false));
            }
        }
    });
}

fn run(
    out: &Out,
    line: &str,
    media: &mut media::Media,
    notify: &mut notify::Notify,
    quick: &mut quick::Quick,
    devices: &mut devices::Devices,
    speech: &speech::Speech,
) {
    let line = line.trim();
    let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    let (a, b) = rest.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
    match cmd {
        "toggle" | "next" | "prev" | "seek" => attempt("media command", media.command(out, cmd, rest)),
        "refresh" => {
            attempt("media", media.emit(out, true));
            attempt("notifications", notify.emit(out, true));
        }
        "dismiss" => attempt("dismiss", notify.dismiss(rest.parse().unwrap_or(0))),
        "clear" => attempt("clear", notify.clear(out)),
        "eject" => devices::eject(rest),
        "wallpaper" => input::set_wallpaper(rest),
        "voices" => attempt("voices", speech.voices(out)),
        "speak" => attempt("speak", speech.speak(out, a, b)),
        "ocr" => ocr::read(out, a, b),
        "quick" => {
            attempt("quick set", quick.set(a, b));
            thread::sleep(Duration::from_millis(250));
            attempt("quick", quick.emit(out, true));
        }
        "meet" => {
            let result = meet::run(a, b);
            out.send("meet", json!({ "action": b, "result": result }));
            thread::sleep(Duration::from_millis(600));
            devices.privacy(out, true);
        }
        _ => {}
    }
}
