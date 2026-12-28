// Lirik lagu (LRCLIB). main.js: Lirik lagu; lib/lyrics.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Lyrics;

impl Feature for Lyrics {
    fn name(&self) -> &'static str {
        "lyrics"
    }
}
