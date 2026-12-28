// Ikon tray & menunya. main.js: Tray.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Tray;

impl Feature for Tray {
    fn name(&self) -> &'static str {
        "tray"
    }
}
