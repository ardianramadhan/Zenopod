// Kantong file. main.js: Kantong file.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Shelf;

impl Feature for Shelf {
    fn name(&self) -> &'static str {
        "shelf"
    }
}
