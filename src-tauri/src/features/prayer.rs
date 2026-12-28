// Jadwal sholat offline + pengingat adzan. main.js: Jadwal sholat; lib/prayer.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Prayer;

impl Feature for Prayer {
    fn name(&self) -> &'static str {
        "prayer"
    }
}
