// Ikon tray & menunya. main.js: Tray (buildTrayMenu, createTray).
// Menu dibangun ulang setiap config berubah (label shortcut, posisi, gaya, autostart).

use super::Feature;
use crate::core;
use serde_json::json;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

pub struct Tray;

const TRAY_ID: &str = "main";
const POSITIONS: [(&str, &str); 3] = [("top-left", "Kiri atas"), ("top-center", "Tengah atas"), ("top-right", "Kanan atas")];
const STYLES: [(&str, &str); 2] = [("auto", "Otomatis (menempel di tepi atas)"), ("pill", "Selalu melayang (pill)")];

impl Feature for Tray {
    fn name(&self) -> &'static str {
        "tray"
    }

    fn start(&self, app: &AppHandle) {
        let menu = match build_menu(app) {
            Ok(menu) => menu,
            Err(e) => return eprintln!("[zenopod] menu tray gagal dibuat: {e}"),
        };
        let icon = app.default_window_icon().cloned().unwrap_or_else(|| dot_icon(16));
        let built = TrayIconBuilder::with_id(TRAY_ID)
            .icon(icon)
            .tooltip("Zenopod")
            .menu(&menu)
            .show_menu_on_left_click(false)
            .on_menu_event(on_menu)
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                    let app = tray.app_handle();
                    core::set_expanded(app, !core::island_expanded(app), true, true);
                }
            })
            .build(app);
        if let Err(e) = built {
            eprintln!("[zenopod] ikon tray gagal dibuat: {e}");
        }
    }

    fn config_changed(&self, app: &AppHandle) {
        refresh(app);
    }
}

// Bangun ulang menu tray (dipanggil juga saat autostart / mode presentasi berubah).
pub fn refresh(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    match build_menu(app) {
        Ok(menu) => {
            let _ = tray.set_menu(Some(menu));
        }
        Err(e) => eprintln!("[zenopod] menu tray gagal dibuat: {e}"),
    }
}

// "Control+Alt+K" → "Ctrl+Alt+K" (seperti shortcutKeys di main.js).
fn keys(combo: &str) -> String {
    combo.split('+').filter(|k| !k.is_empty()).map(|k| if k == "Control" { "Ctrl" } else { k }).collect::<Vec<_>>().join("+")
}

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let config = core::config(app);
    let open_label = match crate::features::settings::island_shortcut() {
        Some(s) => format!("Buka Zenopod ({})", keys(&s)),
        None => "Buka Zenopod".to_string(),
    };
    let ocr = config["ocr"]["shortcut"].as_str().unwrap_or("");
    let snip_label = if ocr.is_empty() { "Ambil teks dari layar".to_string() } else { format!("Ambil teks dari layar ({})", keys(ocr)) };

    let open = MenuItem::with_id(app, "tray:open", open_label, true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "tray:settings", "Pengaturan…", true, None::<&str>)?;
    let snip = MenuItem::with_id(app, "tray:snip", snip_label, true, None::<&str>)?;

    let position = config["position"].as_str().unwrap_or("");
    let mut position_items = Vec::new();
    for (value, label) in POSITIONS {
        position_items.push(CheckMenuItem::with_id(app, format!("tray:pos:{value}"), label, true, position == value, None::<&str>)?);
    }
    position_items.push(CheckMenuItem::with_id(app, "tray:pos:custom", "Bebas (hasil geser)", false, position == "custom", None::<&str>)?);
    let position_refs: Vec<&dyn IsMenuItem<Wry>> = position_items.iter().map(|i| i as &dyn IsMenuItem<Wry>).collect();
    let position_menu = Submenu::with_items(app, "Posisi", true, &position_refs)?;

    let island = config["island"].as_str().unwrap_or("");
    let mut style_items = Vec::new();
    for (value, label) in STYLES {
        style_items.push(CheckMenuItem::with_id(app, format!("tray:island:{value}"), label, true, island == value, None::<&str>)?);
    }
    let style_refs: Vec<&dyn IsMenuItem<Wry>> = style_items.iter().map(|i| i as &dyn IsMenuItem<Wry>).collect();
    let style_menu = Submenu::with_items(app, "Gaya", true, &style_refs)?;

    let reload = MenuItem::with_id(app, "tray:reload", "Muat ulang", true, None::<&str>)?;
    let (on, auto, manual) = crate::features::live::presenting_state();
    let label = match &auto {
        Some(reason) if !manual => format!("Mode presentasi (otomatis: {reason})"),
        _ => "Mode presentasi".to_string(),
    };
    let presenting = CheckMenuItem::with_id(app, "tray:presenting", label, true, on, None::<&str>)?;
    let autostart = CheckMenuItem::with_id(
        app,
        "tray:autostart",
        "Jalankan saat Windows mulai",
        true,
        crate::features::settings::autostart_enabled(),
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "tray:quit", "Keluar", true, None::<&str>)?;

    Menu::with_items(
        app,
        &[
            &open,
            &settings,
            &snip,
            &position_menu,
            &style_menu,
            &reload,
            &PredefinedMenuItem::separator(app)?,
            &presenting,
            &autostart,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    let id = event.id().as_ref().to_string();
    let Some(id) = id.strip_prefix("tray:") else { return };
    match id {
        "open" => core::set_expanded(app, true, true, false),
        "settings" => crate::features::settings::open(app, ""),
        "snip" => crate::features::snip::start_snip(app),
        "reload" => {
            *app.state::<crate::Core>().config.lock().unwrap() = crate::config::read();
            core::reload(app);
            core::bridge(app, "refresh");
        }
        // Mematikan saat terdeteksi otomatis: deteksi diabaikan sampai berbagi layar selesai.
        "presenting" => crate::features::live::set_presenting_manual(app, !crate::features::live::presenting()),
        "autostart" => {
            let on = !crate::features::settings::autostart_enabled();
            crate::features::settings::set_autostart(app, on);
        }
        // Versi baru yang sudah diunduh dipasang sekalian saat keluar (installer yang menutup Zenopod).
        "quit" => {
            if !crate::features::updater::install_on_quit(app) {
                app.exit(0);
            }
        }
        _ => {
            if let Some(position) = id.strip_prefix("pos:") {
                set_position(app, position);
            } else if let Some(island) = id.strip_prefix("island:") {
                set_island(app, island);
            }
        }
    }
    // Centang bawaan menu ikut berubah saat diklik; samakan lagi dengan config.
    refresh(app);
}

fn set_position(app: &AppHandle, position: &str) {
    if !POSITIONS.iter().any(|(v, _)| *v == position) || core::config(app)["position"] == json!(position) {
        return;
    }
    core::save_config(app, json!({ "position": position, "offsetX": crate::config::default_offset(position) }));
}

fn set_island(app: &AppHandle, island: &str) {
    if !STYLES.iter().any(|(v, _)| *v == island) || core::config(app)["island"] == json!(island) {
        return;
    }
    core::save_config(app, json!({ "island": island }));
}

// Cadangan bila ikon aplikasi tidak ada: titik bulat biru (seperti dotIcon di main.js).
fn dot_icon(size: u32) -> Image<'static> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let r = size as f64 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f64 + 0.5 - r).powi(2) + (y as f64 + 0.5 - r).powi(2)).sqrt();
            let alpha = (r - 1.0 - d + 0.5).clamp(0.0, 1.0);
            let i = ((y * size + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[0x5b, 0xa8, 0xf5, (alpha * 255.0).round() as u8]);
        }
    }
    Image::new_owned(rgba, size, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_label_uses_ctrl() {
        assert_eq!(keys("Control+Alt+K"), "Ctrl+Alt+K");
        assert_eq!(keys("Alt+Shift+O"), "Alt+Shift+O");
    }
}
