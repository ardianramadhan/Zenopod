'use strict';

// Brankas credential: isi dienkripsi dengan akun pengguna sistem operasi (Electron safeStorage:
// DPAPI di Windows, Keychain di macOS) — tanpa kata sandi tambahan. File tidak bisa dibuka akun lain
// atau di komputer lain. Modul ini murni (tanpa Electron) supaya bisa dites: enkripsinya disuntikkan.

const VERSION = 2;

// encrypt(string) → Buffer, decrypt(Buffer) → string (mis. safeStorage.encryptString / decryptString).
function seal(entries, encrypt) {
  return { v: VERSION, data: encrypt(JSON.stringify(entries)).toString('base64') };
}

// Isi file → daftar entri; null bila file rusak / bukan milik akun ini.
function unseal(file, decrypt) {
  try {
    if (!file || file.v !== VERSION || typeof file.data !== 'string') return null;
    const entries = JSON.parse(decrypt(Buffer.from(file.data, 'base64')));
    return Array.isArray(entries) ? entries : null;
  } catch {
    return null;
  }
}

// Isi file .env → baris { label, value, secret }. Komentar & baris kosong dilewati, tanda kutip dibuang.
function parseEnv(text) {
  const fields = [];
  for (const raw of String(text ?? '').split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith('#')) continue;
    const match = /^(?:export\s+)?([A-Za-z_][A-Za-z0-9_.-]*)\s*=\s*(.*)$/.exec(line);
    if (!match) continue;
    let value = match[2].trim();
    if ((value.startsWith('"') && value.endsWith('"')) || (value.startsWith("'") && value.endsWith("'"))) value = value.slice(1, -1);
    fields.push({ label: match[1], value, secret: true });
  }
  return fields;
}

module.exports = { seal, unseal, parseEnv };
