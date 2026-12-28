// Tanpa jendela konsol di versi rilis.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod hook;

fn main() {
    // Zenopod.exe --zenopod-hook <Event>: jalankan hook Claude Code saja (tanpa Tauri, tanpa Node.js).
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--zenopod-hook") {
        let event = args.get(i + 1).filter(|e| !e.is_empty()).map_or("Unknown", String::as_str);
        hook::run(event);
        return;
    }
    zenopod_lib::run()
}
