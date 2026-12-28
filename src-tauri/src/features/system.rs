// Sistem & internet: CPU/RAM/disk, peringatan sumber daya, internet putus. main.js: Sistem & internet; lib/sysmon.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct System;

impl Feature for System {
    fn name(&self) -> &'static str {
        "system"
    }
}
