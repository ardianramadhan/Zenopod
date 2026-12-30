// Peluncur aplikasi & daftar aplikasi terpasang. main.js: launch, installed; lib/apps.js.
// Tombol peluncur (config.apps) di-resolve di latar (ikon, AUMID format lama) lalu island diberi kapsul:state.
// Daftar terpasang = shortcut Start Menu + aplikasi Store dari shell:AppsFolder, dimuat sekali lalu disimpan.

pub mod shell;

use super::Feature;
use crate::core::{self, arg_num, arg_str};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::AppHandle;

pub struct Apps;

// Tombol siap pakai { index, name, color, launch, icon } + config.apps yang menghasilkannya.
static ITEMS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
static RESOLVED_FOR: Mutex<Option<Value>> = Mutex::new(None);
static RESOLVE_GEN: AtomicU64 = AtomicU64::new(0);
// Aplikasi terpasang { key, name, target | aumid, iconPath, icon }; None = belum dimuat.
static INSTALLED: Mutex<Option<Vec<Value>>> = Mutex::new(None);
// Satu pemindaian sekaligus; pemanggil lain menunggu hasilnya.
static SCANNING: Mutex<()> = Mutex::new(());

impl Feature for Apps {
    fn name(&self) -> &'static str {
        "apps"
    }

    fn start(&self, app: &AppHandle) {
        refresh_items(app);
        // Untuk "buka …" (suara, chat) dan pencarian: dimuat di belakang.
        std::thread::spawn(installed_apps);
    }

    fn config_changed(&self, app: &AppHandle) {
        refresh_items(app);
    }

    fn send(&self, app: &AppHandle, channel: &str, args: &[Value]) -> bool {
        match channel {
            "kapsul:launch" => {
                let index = arg_num(args, 0);
                let item = (index >= 0.0).then(|| ITEMS.lock().unwrap().get(index as usize).cloned()).flatten();
                if let Some(item) = item {
                    launch(&item["launch"]);
                    crate::features::stats::add(app, "apps");
                }
                core::set_expanded(app, false, false, false);
            }
            "kapsul:launch-installed" => {
                let key = arg_str(args, 0);
                let found = INSTALLED.lock().unwrap().as_ref().and_then(|list| list.iter().find(|a| a["key"] == json!(key)).cloned());
                let Some(found) = found else { return true };
                launch(&installed_launch(&found));
                crate::features::stats::add(app, "apps");
                core::set_expanded(app, false, false, false);
            }
            _ => return false,
        }
        true
    }

    fn invoke(&self, _app: &AppHandle, channel: &str, _args: &[Value]) -> Option<Value> {
        match channel {
            "kapsul:installed" => {
                let list: Vec<Value> =
                    installed_apps().iter().map(|a| json!({ "key": a["key"], "name": a["name"], "icon": a["icon"] })).collect();
                Some(Value::Array(list))
            }
            "settings:installed-apps" => Some(Value::Array(installed_apps())),
            _ => None,
        }
    }

    fn settings_state(&self, app: &AppHandle, state: &mut Map<String, Value>) {
        state.insert("launcher".into(), Value::Array(public_items(app)));
    }
}

// Daftar aplikasi peluncur untuk island (tanpa detail cara membuka).
pub fn public_items(_app: &AppHandle) -> Vec<Value> {
    ITEMS
        .lock()
        .unwrap()
        .iter()
        .map(|item| {
            let mut item = item.clone();
            if let Some(o) = item.as_object_mut() {
                o.remove("launch");
            }
            item
        })
        .collect()
}

// Buka aplikasi peluncur / terpasang yang namanya cocok (dipakai suara & chat). true = ketemu.
// Statistik 'apps' dicatat pemanggil (seperti main.js: open_app chat mencatat, perintah suara tidak).
pub fn launch_by_name(_app: &AppHandle, name: &str) -> bool {
    let items = ITEMS.lock().unwrap().clone();
    // Semua aplikasi terpasang (desktop + Microsoft Store); pemindaian yang belum selesai ditunggu,
    // supaya perintah pertama setelah Zenopod menyala tidak hanya mencari di tombol panel.
    let installed = installed_apps();
    // Tombol panel didahulukan, lalu semua aplikasi terpasang.
    let mut candidates: Vec<(&str, u8, Value)> = Vec::new();
    for item in &items {
        candidates.push((item["name"].as_str().unwrap_or(""), 0, item["launch"].clone()));
    }
    for app in &installed {
        candidates.push((app["name"].as_str().unwrap_or(""), 1, installed_launch(app)));
    }
    let names: Vec<(&str, u8)> = candidates.iter().map(|(n, p, _)| (*n, *p)).collect();
    match match_app(name, &names) {
        Some(i) => {
            launch(&candidates[i].2);
            true
        }
        None => false,
    }
}

// Aplikasi populer yang didahulukan dalam petunjuk ejaan whisper.
const POPULAR: [&str; 24] = [
    "teams", "whatsapp", "word", "excel", "powerpoint", "outlook", "chrome", "edge", "firefox", "spotify", "zoom", "discord",
    "telegram", "visual studio code", "notepad", "calculator", "kalkulator", "file explorer", "settings", "photos", "camera", "capcut",
    "steam", "obs",
];

// Nama aplikasi terpasang (untuk petunjuk whisper: nama seperti "Teams" lebih tepat terdengar), yang
// populer dulu. Kosong bila pemindaian belum selesai (tidak menunggu).
pub fn installed_names() -> Vec<String> {
    let mut names: Vec<String> = match INSTALLED.try_lock() {
        Ok(guard) => guard.iter().flatten().filter_map(|a| a["name"].as_str().map(str::to_string)).collect(),
        Err(_) => Vec::new(),
    };
    let rank = |name: &str| {
        let lower = name.to_lowercase();
        POPULAR.iter().position(|p| lower == *p || lower.ends_with(&format!(" {p}"))).unwrap_or(usize::MAX)
    };
    names.sort_by_key(|n| rank(n));
    names
}

// Situs terkenal untuk "buka youtube" dsb. bila tidak ada aplikasinya.
pub fn known_site(name: &str) -> Option<&'static str> {
    let key: String = name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    Some(match key.as_str() {
        "youtube" | "yutub" | "yt" => "https://www.youtube.com",
        "google" => "https://www.google.com",
        "gmail" | "email" | "surel" => "https://mail.google.com",
        "googledrive" | "drive" => "https://drive.google.com",
        "googlemaps" | "maps" | "peta" => "https://maps.google.com",
        "whatsappweb" => "https://web.whatsapp.com",
        "instagram" | "ig" => "https://www.instagram.com",
        "facebook" | "fb" => "https://www.facebook.com",
        "twitter" | "x" => "https://x.com",
        "tiktok" => "https://www.tiktok.com",
        "github" => "https://github.com",
        "netflix" => "https://www.netflix.com",
        "linkedin" => "https://www.linkedin.com",
        "chatgpt" => "https://chatgpt.com",
        "claude" => "https://claude.ai",
        "shopee" => "https://shopee.co.id",
        "tokopedia" => "https://www.tokopedia.com",
        _ => return None,
    })
}

// ---------- Tombol peluncur ----------

fn refresh_items(app: &AppHandle) {
    let apps = core::config(app)["apps"].clone();
    {
        let mut last = RESOLVED_FOR.lock().unwrap();
        if last.as_ref() == Some(&apps) {
            return;
        }
        *last = Some(apps.clone());
    }
    let gen = RESOLVE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        let list = apps.as_array().cloned().unwrap_or_default();
        let Some(items) = shell::com_thread(move || resolve_items(&list)) else { return };
        if RESOLVE_GEN.load(Ordering::SeqCst) != gen {
            return; // config berubah lagi selama resolve
        }
        *ITEMS.lock().unwrap() = items;
        core::emit(&app, "kapsul:state", crate::island::public_state(&app));
        core::settings_changed(&app);
    });
}

// Item config → tombol siap pakai (dengan ikon & cara menjalankan). Harus di thread COM.
fn resolve_items(apps: &[Value]) -> Vec<Value> {
    // Format lama { appx: "NamaPaket" }: AUMID dicari di shell:AppsFolder (PackageFamilyName = Nama_hash).
    let start = if apps.iter().any(|i| i["appx"].is_string()) { shell::apps_folder(false) } else { Vec::new() };
    apps.iter()
        .enumerate()
        .map(|(index, item)| {
            let from_appx = item["appx"].as_str().and_then(|name| {
                let prefix = format!("{}_", name.to_lowercase());
                start.iter().find(|s| s.aumid.to_lowercase().starts_with(&prefix)).map(|s| s.aumid.clone())
            });
            let launch = if item["aumid"].is_string() {
                json!({ "aumid": item["aumid"] })
            } else if item["appx"].is_string() {
                json!({ "aumid": from_appx })
            } else {
                json!({ "target": item["target"], "args": item["args"].as_array().cloned().unwrap_or_default() })
            };
            json!({
                "index": index,
                "name": item["name"],
                "color": item.get("color").cloned().unwrap_or(Value::Null),
                "launch": launch,
                "icon": icon_for(item, launch["aumid"].as_str()),
            })
        })
        .collect()
}

fn icon_for(item: &Value, aumid: Option<&str>) -> Option<String> {
    if let Some(icon) = item["icon"].as_str().filter(|s| !s.is_empty()) {
        let path = PathBuf::from(expand_env(icon));
        if is_image_file(&path) {
            return appx_logo(&path).and_then(|logo| image_data_url(&logo));
        }
        return shell::file_icon(&path);
    }
    // Aplikasi Store tanpa logo tersimpan: ikon dari shell:AppsFolder.
    if let Some(aumid) = aumid {
        return shell::icon(&format!("shell:AppsFolder\\{aumid}"), 32);
    }
    match item["target"].as_str() {
        Some(target) if !is_uri(target) => shell::file_icon(Path::new(&expand_env(target))),
        _ => None,
    }
}

fn is_image_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["png", "jpg", "jpeg"].contains(&e.to_lowercase().as_str()))
}

fn image_data_url(path: &Path) -> Option<String> {
    use base64::Engine;
    let bytes = std::fs::read(path).ok()?;
    let mime = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) { "image/png" } else { "image/jpeg" };
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

// Logo aplikasi Store punya banyak varian (scale-100, targetsize-48, ...); ambil yang paling pas.
fn appx_logo(full: &Path) -> Option<PathBuf> {
    if full.exists() {
        return Some(full.to_path_buf());
    }
    let folder = full.parent()?;
    let base = full.file_stem()?.to_string_lossy().to_string();
    let files: Vec<String> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    pick_logo(&base, &files).map(|f| folder.join(f))
}

fn pick_logo(base: &str, files: &[String]) -> Option<String> {
    let mut files: Vec<&String> = files.iter().filter(|f| f.starts_with(&format!("{base}.")) && f.ends_with(".png")).collect();
    files.sort();
    const PREFER: [&str; 6] =
        ["targetsize-48.png", "targetsize-48_altform-unplated.png", "scale-200.png", "targetsize-64.png", "scale-150.png", "scale-100.png"];
    for suffix in PREFER {
        let want = format!("{base}.{suffix}");
        if let Some(hit) = files.iter().find(|f| ***f == want) {
            return Some((*hit).clone());
        }
    }
    files.first().map(|f| (*f).clone())
}

// ---------- Menjalankan ----------

// launch = { aumid } | { target, args }.
fn launch(launch: &Value) {
    let args: Vec<String> =
        launch["args"].as_array().map(|a| a.iter().map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).collect()).unwrap_or_default();
    if let Some(aumid) = launch["aumid"].as_str() {
        spawn_detached("explorer.exe", &[format!("shell:AppsFolder\\{aumid}")]);
    } else if let Some(target) = launch["target"].as_str().filter(|t| !t.is_empty()) {
        if is_uri(target) {
            shell::open(target);
        } else if !args.is_empty() {
            // Aplikasi sudah dihapus / dipindah: cukup gagal diam-diam.
            spawn_detached(&expand_env(target), &args);
        } else {
            shell::open(&expand_env(target));
        }
    }
}

fn spawn_detached(program: &str, args: &[String]) {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    if let Err(e) = std::process::Command::new(program).args(args).creation_flags(CREATE_NEW_PROCESS_GROUP).spawn() {
        eprintln!("[zenopod] gagal membuka {program}: {e}");
    }
}

fn installed_launch(found: &Value) -> Value {
    if found["aumid"].is_string() {
        json!({ "aumid": found["aumid"] })
    } else {
        json!({ "target": found["target"] })
    }
}

// ---------- Aplikasi terpasang ----------

fn start_menus() -> Vec<PathBuf> {
    let program_data = std::env::var("ProgramData").unwrap_or_else(|_| "C:/ProgramData".into());
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    vec![
        PathBuf::from(program_data).join("Microsoft\\Windows\\Start Menu\\Programs"),
        PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs"),
    ]
}

fn skip_name(name: &str) -> bool {
    const SKIP: [&str; 9] = ["uninstall", "readme", "read me", "help", "documentation", "release notes", "website", "license", "changelog"];
    let lower = name.to_lowercase();
    SKIP.iter().any(|s| lower.contains(s))
}

fn walk_lnk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            walk_lnk(&path, out);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
            out.push(path);
        }
    }
}

// Daftar aplikasi terpasang (sekali dipindai, lalu dari cache).
fn installed_apps() -> Vec<Value> {
    if let Some(list) = INSTALLED.lock().unwrap().clone() {
        return list;
    }
    let _scan = SCANNING.lock().unwrap();
    if let Some(list) = INSTALLED.lock().unwrap().clone() {
        return list;
    }
    let list = shell::com_thread(scan_installed).unwrap_or_default();
    *INSTALLED.lock().unwrap() = Some(list.clone());
    list
}

fn scan_installed() -> Vec<Value> {
    // Aplikasi desktop: shortcut di Start Menu (nama pertama menang, ProgramData dulu).
    let mut shortcuts: Vec<(String, PathBuf)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for root in start_menus() {
        let mut files = Vec::new();
        walk_lnk(&root, &mut files);
        for file in files {
            let Some(name) = file.file_stem().map(|s| s.to_string_lossy().to_string()) else { continue };
            if skip_name(&name) || !seen.insert(name.to_lowercase()) {
                continue;
            }
            shortcuts.push((name, file));
        }
    }
    let mut list: Vec<Value> = shortcuts
        .iter()
        .map(|(name, target)| {
            let target = target.to_string_lossy().to_string();
            json!({ "key": format!("lnk:{target}"), "name": name, "target": target, "icon": shell::file_icon(Path::new(&target)) })
        })
        .collect();
    // Aplikasi Microsoft Store: AUMID berbentuk Paket!App.
    for item in shell::apps_folder(true) {
        if !item.aumid.contains('!') || seen.contains(&item.name.to_lowercase()) {
            continue;
        }
        seen.insert(item.name.to_lowercase());
        list.push(json!({ "key": format!("aumid:{}", item.aumid), "name": item.name, "aumid": item.aumid, "iconPath": null, "icon": item.icon }));
    }
    list.sort_by_cached_key(|a| a["name"].as_str().unwrap_or("").to_lowercase());
    list
}

// ---------- Logika murni (diuji) ----------

// Path boleh memakai "/" dan %VARIABEL%; ubah ke bentuk Windows (seperti path.normalize).
pub fn expand_env(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match std::env::var(name) {
                    Ok(v) => out.push_str(&v),
                    Err(_) => out.push_str(&format!("%{name}%")),
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    normalize_path(&out)
}

fn normalize_path(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let path = path.replace('/', "\\");
    // Awalan: "C:", "\\server" (UNC), atau "\" (akar).
    let (prefix, body) = if path.len() >= 2 && path.as_bytes()[1] == b':' {
        path.split_at(2)
    } else if path.starts_with("\\\\") {
        ("\\\\", &path[2..])
    } else {
        ("", path.as_str())
    };
    let absolute = body.starts_with('\\');
    let mut parts: Vec<&str> = Vec::new();
    for part in body.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            p => parts.push(p),
        }
    }
    let mut out = String::from(prefix);
    if absolute && prefix != "\\\\" {
        out.push('\\');
    }
    out.push_str(&parts.join("\\"));
    if body.ends_with('\\') && !parts.is_empty() {
        out.push('\\');
    }
    if out.is_empty() {
        out.push('.');
    }
    out
}

// "C:\..." juga berbentuk "x:", jadi skema harus lebih dari satu huruf.
pub fn is_uri(target: &str) -> bool {
    let Some(colon) = target.find(':') else { return false };
    let scheme = &target[..colon];
    let mut chars = scheme.chars();
    scheme.len() >= 2
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

fn squash(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect()
}

fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
        }
        prev = cur;
    }
    prev[b.len()]
}

// Cocokkan nama aplikasi (lib/commands.js matchApp): sama persis > diawali > mengandung > beda sedikit huruf;
// skor sama = prioritas kecil menang (tombol panel 0, terpasang 1). Hasil: indeks kandidat.
pub fn match_app(query: &str, apps: &[(&str, u8)]) -> Option<usize> {
    let q = squash(query);
    if q.is_empty() {
        return None;
    }
    let mut best: Option<(usize, u8, u8)> = None; // (indeks, skor, prioritas)
    for (i, (name, priority)) in apps.iter().enumerate() {
        let name = squash(name);
        let score = if name == q {
            0
        } else if name.starts_with(&q) || q.starts_with(&name) {
            1
        } else if name.contains(&q) {
            2
        } else if distance(&name, &q) <= (q.chars().count() / 4).max(1) {
            3
        } else {
            continue;
        };
        if best.is_none_or(|(_, s, p)| score < s || (score == s && *priority < p)) {
            best = Some((i, score, *priority));
        }
    }
    best.map(|(i, _, _)| i).or_else(|| match_sound(&q, apps))
}

// Kerangka konsonan ("teams" → "tms", "pims" → "pms"): ucapan yang salah dengar biasanya masih
// menyisakan konsonan yang mirip. Cadangan terakhir: hanya bila tepat satu aplikasi yang paling dekat
// (beda ≤ 1 huruf), dicocokkan dengan nama utuh atau tiap katanya ("Microsoft Teams" → "teams").
fn skeleton(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().filter(|c| c.is_ascii_alphabetic() && !"aeiouy".contains(*c)) {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

fn match_sound(query: &str, apps: &[(&str, u8)]) -> Option<usize> {
    let q = skeleton(query);
    if q.len() < 3 {
        return None;
    }
    let mut found: Vec<(usize, usize)> = Vec::new(); // (indeks, jarak)
    for (i, (name, _)) in apps.iter().enumerate() {
        let lower = name.to_lowercase();
        let near = std::iter::once(lower.as_str())
            .chain(lower.split_whitespace())
            .map(|part| skeleton(&squash(part)))
            .filter(|k| k.len() >= 3)
            .map(|k| distance(&k, &q))
            .min();
        if let Some(d) = near.filter(|d| *d <= 1) {
            found.push((i, d));
        }
    }
    let best = found.iter().map(|(_, d)| *d).min()?;
    let winners: Vec<usize> = found.iter().filter(|(_, d)| *d == best).map(|(i, _)| *i).collect();
    (winners.len() == 1).then(|| winners[0])
}

#[cfg(test)]
mod tests {

    #[test]
    fn opens_known_sites() {
        assert_eq!(known_site("YouTube"), Some("https://www.youtube.com"));
        assert_eq!(known_site("Gmail"), Some("https://mail.google.com"));
        assert_eq!(known_site("Microsoft Teams"), None);
    }

    #[test]
    fn matches_misheard_app_by_sound() {
        let apps = [("Spotify", 0u8), ("Microsoft Teams", 1), ("Microsoft Word", 1), ("WhatsApp", 1)];
        assert_eq!(match_app("pims", &apps), Some(1));
        assert_eq!(match_app("spotipy", &apps), Some(0));
        assert_eq!(match_app("zz", &apps), None);
    }

    #[test]
    fn matches_store_app_by_short_name() {
        let apps = [("Spotify", 0u8), ("Microsoft Teams", 1), ("Microsoft Word", 1)];
        assert_eq!(match_app("teams", &apps), Some(1));
        assert_eq!(match_app("word", &apps), Some(2));
    }
    use super::*;

    #[test]
    fn uri_needs_scheme_longer_than_one_letter() {
        assert!(is_uri("https://example.com"));
        assert!(is_uri("ms-settings:display"));
        assert!(is_uri("spotify:"));
        assert!(!is_uri("C:\\Windows\\notepad.exe"));
        assert!(!is_uri("notepad.exe"));
        assert!(!is_uri("1password:x"));
    }

    #[test]
    fn expand_env_and_normalize() {
        std::env::set_var("ZENOPOD_TEST_DIR", "C:\\Users\\zeno");
        assert_eq!(expand_env("%ZENOPOD_TEST_DIR%/AppData/../Desktop/app.exe"), "C:\\Users\\zeno\\Desktop\\app.exe");
        assert_eq!(expand_env("%ZENOPOD_TIDAK_ADA%/x"), "%ZENOPOD_TIDAK_ADA%\\x");
        assert_eq!(expand_env("C:/Program Files//App/./a.exe"), "C:\\Program Files\\App\\a.exe");
        assert_eq!(expand_env("50% off"), "50% off");
    }

    #[test]
    fn match_app_prefers_exact_then_prefix_then_priority() {
        let apps = [("Visual Studio Code", 1), ("Code", 0), ("Spotify", 1), ("Notepad++", 1), ("Notepad", 1)];
        assert_eq!(match_app("code", &apps), Some(1));
        assert_eq!(match_app("spotif", &apps), Some(2));
        assert_eq!(match_app("notepad", &apps), Some(3)); // "Notepad++" juga persis setelah disaring
        assert_eq!(match_app("spotfy", &apps), Some(2)); // salah ketik 1 huruf
        assert_eq!(match_app("studio", &apps), Some(0));
        assert_eq!(match_app("excel", &apps), None);
        assert_eq!(match_app("  ", &apps), None);
        // Skor sama: tombol panel (prioritas 0) menang.
        assert_eq!(match_app("chrome", &[("Chrome", 1), ("Chrome", 0)]), Some(1));
    }

    #[test]
    fn logo_variant_preference() {
        let files: Vec<String> =
            ["Logo.scale-100.png", "Logo.scale-200.png", "Logo.targetsize-48.png", "Other.png"].iter().map(|s| s.to_string()).collect();
        assert_eq!(pick_logo("Logo", &files).as_deref(), Some("Logo.targetsize-48.png"));
        let files: Vec<String> = ["Logo.scale-100.png", "Logo.scale-200.png"].iter().map(|s| s.to_string()).collect();
        assert_eq!(pick_logo("Logo", &files).as_deref(), Some("Logo.scale-200.png"));
        let files: Vec<String> = ["Logo.contrast-black_scale-100.png"].iter().map(|s| s.to_string()).collect();
        assert_eq!(pick_logo("Logo", &files).as_deref(), Some("Logo.contrast-black_scale-100.png"));
        assert_eq!(pick_logo("Logo", &[]), None);
    }

    #[test]
    fn skips_helper_shortcuts() {
        assert!(skip_name("Uninstall Foo"));
        assert!(skip_name("Foo Release Notes"));
        assert!(!skip_name("Firefox"));
    }

    // Membaca Start Menu & shell:AppsFolder komputer ini (tanpa membuka apa pun): cargo test -- --ignored
    #[test]
    #[ignore]
    fn scans_installed_apps_with_icons() {
        let start = std::time::Instant::now();
        let list = shell::com_thread(scan_installed).unwrap_or_default();
        let with_icon = list.iter().filter(|a| a["icon"].as_str().is_some_and(|i| i.starts_with("data:image/png;base64,"))).count();
        let store = list.iter().filter(|a| a["aumid"].is_string()).count();
        eprintln!("{} aplikasi ({store} Store), {with_icon} berikon, {:?}", list.len(), start.elapsed());
        for a in list.iter().filter(|a| a["icon"].is_null()).take(15) {
            eprintln!("  {} {} {}", a["key"], a["name"], a["icon"].as_str().map(|i| i.len()).unwrap_or(0));
        }
        assert!(!list.is_empty());
        assert!(with_icon * 2 > list.len());
    }
}
