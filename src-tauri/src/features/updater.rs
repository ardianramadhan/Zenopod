// Pembaruan otomatis dari GitHub Releases. main.js: Update otomatis.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Updater;

impl Feature for Updater {
    fn name(&self) -> &'static str {
        "updater"
    }
}
