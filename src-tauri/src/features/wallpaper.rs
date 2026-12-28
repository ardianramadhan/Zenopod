// Wallpaper dari island + slideshow. main.js: Wallpaper dari island; lib/wallpaper.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Wallpaper;

impl Feature for Wallpaper {
    fn name(&self) -> &'static str {
        "wallpaper"
    }
}
