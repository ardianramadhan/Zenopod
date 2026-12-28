// Brankas credential. main.js: Brankas credential; lib/vault.js.
// BELUM DI-PORT: stub dengan fungsi lintas fitur yang sudah disepakati (tanda tangannya jangan diubah).

use super::Feature;

pub struct Vault;

impl Feature for Vault {
    fn name(&self) -> &'static str {
        "vault"
    }
}
