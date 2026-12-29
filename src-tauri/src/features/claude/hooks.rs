// Pasang / lepas hook Zenopod di ~/.claude/settings.json tanpa menyentuh hook lain (mis. Coucou).
// Port dari lib/claude.js (hooksStatus, installHooks, uninstallHooks). Hook versi Electron (node kapsul-hook.js)
// juga dikenali sebagai milik kita, jadi status & pelepasan sama di kedua versi.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const EVENTS: [&str; 8] = ["SessionStart", "UserPromptSubmit", "PreToolUse", "PermissionRequest", "Notification", "Stop", "StopFailure", "SessionEnd"];
const MARK: &str = "kapsul-hook.js";
pub const EXE_MARK: &str = "--zenopod-hook";

pub fn settings_file() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    home.join(".claude").join("settings.json")
}

// PermissionRequest menunggu jawaban dari Zenopod (Zenopod menyerah setelah 90 dtk).
fn timeout(event: &str) -> u64 {
    if event == "PermissionRequest" {
        120
    } else {
        5
    }
}

// Zenopod.exe ini sendiri menjalankan hook (tanpa Node): "<exe>" --zenopod-hook <Event>.
pub fn exe_command(event: &str) -> String {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    format!("\"{exe}\" {EXE_MARK} {event}")
}

fn ours(hook: &Value) -> bool {
    hook["command"].as_str().is_some_and(|c| c.contains(MARK) || c.contains(EXE_MARK))
}

fn group_has_ours(group: &Value) -> bool {
    group["hooks"].as_array().is_some_and(|hooks| hooks.iter().any(ours))
}

fn read(file: &Path) -> Result<Value, String> {
    let fail = |message: String| format!("settings.json Claude Code tidak bisa dibaca: {message}");
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(fail(e.to_string())),
    };
    let settings: Value = serde_json::from_str(&text).map_err(|e| fail(e.to_string()))?;
    if !settings.is_object() {
        return Err(fail("isinya bukan objek JSON".into()));
    }
    Ok(settings)
}

fn write(file: &Path, settings: &Value) -> Result<(), String> {
    if file.exists() {
        let mut backup = file.as_os_str().to_owned();
        backup.push(".kapsul-backup");
        std::fs::copy(file, PathBuf::from(backup)).map_err(|e| e.to_string())?;
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(file, text + "\n").map_err(|e| e.to_string())
}

pub fn status(file: &Path) -> Value {
    let path = file.to_string_lossy().to_string();
    let settings = match read(file) {
        Ok(settings) => settings,
        Err(error) => return json!({ "installed": false, "error": error, "file": path }),
    };
    let installed = EVENTS
        .iter()
        .all(|event| settings["hooks"][*event].as_array().is_some_and(|groups| groups.iter().any(group_has_ours)));
    json!({ "installed": installed, "file": path })
}

pub fn install(file: &Path, command: impl Fn(&str) -> String) -> Result<(), String> {
    let mut settings = read(file)?;
    if settings["hooks"].is_null() {
        settings["hooks"] = json!({});
    }
    let Some(hooks) = settings["hooks"].as_object_mut() else {
        return Err("Bagian \"hooks\" di settings.json Claude Code tidak dikenali.".into());
    };
    for event in EVENTS {
        let groups = hooks.entry(event).or_insert(json!([]));
        if groups.is_null() {
            *groups = json!([]);
        }
        let Some(list) = groups.as_array_mut() else {
            return Err(format!("Bagian hooks.{event} di settings.json Claude Code tidak dikenali."));
        };
        if !list.iter().any(group_has_ours) {
            list.push(json!({ "hooks": [{ "type": "command", "command": command(event), "timeout": timeout(event) }] }));
        }
    }
    write(file, &settings)
}

// Hook Zenopod terpasang tapi menunjuk exe/skrip lain (mis. Zenopod versi Electron yang sudah dicopot):
// arahkan ulang ke exe ini. true = diperbaiki.
pub fn repair(file: &Path) -> Result<bool, String> {
    let settings = read(file)?;
    let stale = EVENTS.iter().any(|event| {
        let want = exe_command(event);
        settings["hooks"][*event].as_array().is_some_and(|groups| {
            groups
                .iter()
                .flat_map(|g| g["hooks"].as_array().into_iter().flatten())
                .any(|h| ours(h) && h["command"].as_str() != Some(want.as_str()))
        })
    });
    if !stale {
        return Ok(false);
    }
    uninstall(file)?;
    install(file, exe_command)?;
    Ok(true)
}

pub fn uninstall(file: &Path) -> Result<(), String> {
    let mut settings = read(file)?;
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else { return Ok(()) };
    let events: Vec<String> = hooks.keys().cloned().collect();
    for event in events {
        let Some(groups) = hooks[&event].as_array() else { continue };
        let kept: Vec<Value> = groups
            .iter()
            .filter_map(|group| {
                // Bentuk grup yang tidak dikenal dibiarkan apa adanya.
                if group.is_object() && !group["hooks"].is_null() && !group["hooks"].is_array() {
                    return Some(group.clone());
                }
                let mut group = group.as_object()?.clone();
                let hooks: Vec<Value> = group.get("hooks").and_then(Value::as_array).into_iter().flatten().filter(|h| !ours(h)).cloned().collect();
                if hooks.is_empty() {
                    return None;
                }
                group.insert("hooks".into(), Value::Array(hooks));
                Some(Value::Object(group))
            })
            .collect();
        if kept.is_empty() {
            hooks.remove(&event);
        } else {
            hooks.insert(event, Value::Array(kept));
        }
    }
    write(file, &settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zenopod-hooks-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join(".claude").join("settings.json")
    }

    #[test]
    fn install_keeps_other_hooks_and_uninstall_restores() {
        let file = temp_file("roundtrip");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let original = json!({
            "model": "opus",
            "hooks": {
                "Stop": [{ "hooks": [{ "type": "command", "command": "coucou stop" }] }],
                "PreCompact": [{ "matcher": "x", "hooks": [{ "type": "command", "command": "lain" }] }]
            }
        });
        std::fs::write(&file, serde_json::to_string_pretty(&original).unwrap()).unwrap();

        assert_eq!(status(&file)["installed"], false);
        install(&file, |e| format!("\"C:/Zenopod.exe\" --zenopod-hook {e}")).unwrap();
        let after: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(status(&file)["installed"], true);
        assert_eq!(after["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(after["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"], 120);
        assert_eq!(after["hooks"]["Notification"][0]["hooks"][0]["timeout"], 5);
        assert_eq!(after["hooks"]["SessionEnd"][0]["hooks"][0]["command"], "\"C:/Zenopod.exe\" --zenopod-hook SessionEnd");
        // Urutan kunci asli dipertahankan.
        assert_eq!(after.as_object().unwrap().keys().next().unwrap(), "model");
        assert!(file.with_file_name("settings.json.kapsul-backup").exists());

        // Pasang dua kali tidak menggandakan.
        install(&file, exe_command).unwrap();
        let twice: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(twice["hooks"]["Stop"].as_array().unwrap().len(), 2);

        uninstall(&file).unwrap();
        let back: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(back, original);
        assert_eq!(status(&file)["installed"], false);
        let _ = std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn repair_points_old_hooks_to_this_exe() {
        let file = temp_file("repair");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{ "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "lain" }] }] } }"#).unwrap();
        // Dipasang versi Electron lama (exe di folder lain).
        install(&file, |e| format!("\"C:/Old/Zenopod.exe\" --zenopod-hook {e}")).unwrap();
        assert!(repair(&file).unwrap());
        let after: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(after["hooks"]["Stop"][0]["hooks"][0]["command"], "lain");
        assert_eq!(after["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(after["hooks"]["SessionEnd"][0]["hooks"][0]["command"].as_str(), Some(exe_command("SessionEnd").as_str()));
        // Sudah benar: tidak ditulis ulang.
        assert!(!repair(&file).unwrap());
        let _ = std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn recognizes_electron_node_hooks() {
        let file = temp_file("node");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut hooks = serde_json::Map::new();
        for event in EVENTS {
            hooks.insert(event.into(), json!([{ "hooks": [{ "type": "command", "command": format!("\"node\" \"C:/k/hooks/kapsul-hook.js\" {event}") }] }]));
        }
        std::fs::write(&file, json!({ "hooks": hooks }).to_string()).unwrap();
        assert_eq!(status(&file)["installed"], true);
        uninstall(&file).unwrap();
        let back: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(back, json!({ "hooks": {} }));
        let _ = std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn missing_and_broken_files() {
        let file = temp_file("missing");
        assert_eq!(status(&file)["installed"], false);
        assert!(status(&file)["error"].is_null());
        install(&file, exe_command).unwrap();
        assert_eq!(status(&file)["installed"], true);
        std::fs::write(&file, "{ rusak").unwrap();
        assert!(status(&file)["error"].as_str().unwrap().contains("tidak bisa dibaca"));
        assert!(install(&file, exe_command).is_err());
        let _ = std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap());
    }
}
