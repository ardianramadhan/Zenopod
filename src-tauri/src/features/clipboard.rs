// Riwayat clipboard & catatan. main.js: Clipboard & catatan; lib/clipboard.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Clipboard;

impl Feature for Clipboard {
    fn name(&self) -> &'static str {
        "clipboard"
    }
}
