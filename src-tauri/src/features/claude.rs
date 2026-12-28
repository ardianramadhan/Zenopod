// Integrasi Claude Code: server hook lokal, izin, status kerja. main.js: Claude Code; lib/claude.js; hooks/kapsul-hook.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Claude;

impl Feature for Claude {
    fn name(&self) -> &'static str {
        "claude"
    }
}
