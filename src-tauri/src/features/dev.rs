// Server lokal & Git. main.js: Dev; lib/devwatch.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Dev;

impl Feature for Dev {
    fn name(&self) -> &'static str {
        "dev"
    }
}
