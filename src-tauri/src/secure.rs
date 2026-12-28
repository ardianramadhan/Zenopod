// Enkripsi data rahasia (API key chat, brankas, alamat kalender), kompatibel dengan Electron safeStorage:
// "v10" + nonce 12 byte + AES-256-GCM (ciphertext + tag). Kunci AES ada di "Local State" folder data
// (os_crypt.encrypted_key = base64("DPAPI" + kunci yang dilindungi DPAPI akun Windows)).
// Jadi data lama dari versi Electron tetap terbuka, dan sebaliknya.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use serde_json::{json, Value};
use std::sync::OnceLock;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};

static KEY: OnceLock<Option<[u8; 32]>> = OnceLock::new();
const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

fn dpapi(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        let ok = if protect {
            CryptProtectData(&input, None, None, None, None, 0, &mut output)
        } else {
            CryptUnprotectData(&input, None, None, None, None, 0, &mut output)
        };
        ok.ok()?;
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Some(bytes)
    }
}

// Kunci dari "Local State"; belum ada = buat kunci baru (sama seperti Chromium/Electron).
fn load_key() -> Option<[u8; 32]> {
    let path = crate::config::data_dir().join("Local State");
    let mut state: Value = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}));
    if let Some(encoded) = state["os_crypt"]["encrypted_key"].as_str() {
        let raw = B64.decode(encoded).ok()?;
        let key = dpapi(raw.strip_prefix(b"DPAPI")?, false)?;
        return key.try_into().ok();
    }
    let mut key = [0u8; 32];
    getrandom::getrandom(&mut key).ok()?;
    let protected = dpapi(&key, true)?;
    let mut stored = b"DPAPI".to_vec();
    stored.extend(protected);
    if !state.is_object() {
        state = json!({});
    }
    state["os_crypt"] = json!({ "encrypted_key": B64.encode(stored) });
    let _ = std::fs::create_dir_all(crate::config::data_dir());
    std::fs::write(&path, serde_json::to_string(&state).ok()?).ok()?;
    Some(key)
}

fn key() -> Option<[u8; 32]> {
    *KEY.get_or_init(load_key)
}

pub fn available() -> bool {
    key().is_some()
}

// Seperti safeStorage.encryptString(text): byte terenkripsi.
pub fn encrypt(text: &str) -> Option<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(&key()?).ok()?;
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).ok()?;
    let sealed = cipher.encrypt(Nonce::from_slice(&nonce), text.as_bytes()).ok()?;
    let mut out = b"v10".to_vec();
    out.extend_from_slice(&nonce);
    out.extend(sealed);
    Some(out)
}

// Seperti safeStorage.decryptString(buffer).
pub fn decrypt(data: &[u8]) -> Option<String> {
    let body = data.strip_prefix(b"v10")?;
    if body.len() < 12 {
        return None;
    }
    let cipher = Aes256Gcm::new_from_slice(&key()?).ok()?;
    let plain = cipher.decrypt(Nonce::from_slice(&body[..12]), &body[12..]).ok()?;
    String::from_utf8(plain).ok()
}

// Bentuk yang disimpan di config.json (chat.apiKeyEnc, calendar.feeds[].urlEnc): base64 dari encrypt().
pub fn encrypt_b64(text: &str) -> Option<String> {
    encrypt(text).map(|bytes| B64.encode(bytes))
}

pub fn decrypt_b64(encoded: &str) -> Option<String> {
    decrypt(&B64.decode(encoded).ok()?)
}

#[cfg(test)]
mod tests {
    // Hanya membaca: buka vault.json milik versi Electron (ZENOPOD_DATA_DIR = folder data), cetak jumlah entri saja.
    #[test]
    #[ignore]
    fn opens_electron_vault() {
        use base64::Engine;
        let file = super::crate_data().join("vault.json");
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let data = super::B64.decode(json["data"].as_str().unwrap()).unwrap();
        let text = super::decrypt(&data).expect("gagal membuka");
        let entries: serde_json::Value = serde_json::from_str(&text).unwrap();
        println!("OK: {} entri terbuka", entries.as_array().map(|a| a.len()).unwrap_or(0));
        // Bolak-balik: enkripsi baru bisa dibuka lagi.
        assert_eq!(super::decrypt(&super::encrypt("uji").unwrap()).as_deref(), Some("uji"));
    }
}

#[cfg(test)]
fn crate_data() -> std::path::PathBuf {
    crate::config::data_dir()
}
