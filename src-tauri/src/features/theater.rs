// Video YouTube & mode bioskop. main.js: Mode bioskop, yt-info/yt-open.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Theater;

impl Feature for Theater {
    fn name(&self) -> &'static str {
        "theater"
    }
}
