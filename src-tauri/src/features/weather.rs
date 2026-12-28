// Cuaca (Open-Meteo), kostum musiman Zeno, baterai. main.js: Kostum, cuaca & baterai; lib/weather.js, lib/season.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Weather;

impl Feature for Weather {
    fn name(&self) -> &'static str {
        "weather"
    }
}
