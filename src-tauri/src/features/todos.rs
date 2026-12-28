// Daftar tugas. main.js: todoCommand.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;
use serde_json::Value;
use tauri::AppHandle;

pub struct Todos;

impl Feature for Todos {
    fn name(&self) -> &'static str {
        "todos"
    }
}

// action: sama dengan kanal kapsul:todo (add, toggle, remove, due, ...).
pub fn command(_app: &AppHandle, _action: &str, _payload: &Value) {}
