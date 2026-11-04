'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const vault = require('../lib/vault.js');

// Pengganti safeStorage untuk tes: AES dengan kunci acak per "akun".
function account() {
  const key = crypto.randomBytes(32);
  return {
    encrypt(text) {
      const iv = crypto.randomBytes(12);
      const c = crypto.createCipheriv('aes-256-gcm', key, iv);
      const data = Buffer.concat([c.update(text, 'utf8'), c.final()]);
      return Buffer.concat([iv, c.getAuthTag(), data]);
    },
    decrypt(buf) {
      const d = crypto.createDecipheriv('aes-256-gcm', key, buf.subarray(0, 12));
      d.setAuthTag(buf.subarray(12, 28));
      return Buffer.concat([d.update(buf.subarray(28)), d.final()]).toString('utf8');
    },
  };
}

const ENTRY = { id: 'a', title: 'Stripe', kind: 'api', fields: [{ label: 'Secret key', value: 'sk_live_123', secret: true }] };

test('simpan lalu buka dengan akun yang sama', () => {
  const me = account();
  const file = vault.seal([ENTRY], me.encrypt);
  assert.deepEqual(vault.unseal(file, me.decrypt), [ENTRY]);
});

test('akun lain tidak bisa membuka = null', () => {
  const file = vault.seal([ENTRY], account().encrypt);
  assert.equal(vault.unseal(file, account().decrypt), null);
});

test('file tidak memuat teks rahasia maupun nama entri', () => {
  const text = JSON.stringify(vault.seal([ENTRY], account().encrypt));
  assert.ok(!text.includes('sk_live_123'));
  assert.ok(!text.includes('Stripe'));
});

test('file rusak / versi lain = null', () => {
  const me = account();
  assert.equal(vault.unseal({ v: 1, data: 'x' }, me.decrypt), null);
  assert.equal(vault.unseal(null, me.decrypt), null);
});

test('parseEnv: KEY=VALUE, kutip dibuang, komentar dilewati', () => {
  const fields = vault.parseEnv('# komentar\nDB_HOST=localhost\nexport API_KEY="abc 123"\n\nSECRET=\'x=y\'\nbukan baris env');
  assert.deepEqual(fields, [
    { label: 'DB_HOST', value: 'localhost', secret: true },
    { label: 'API_KEY', value: 'abc 123', secret: true },
    { label: 'SECRET', value: 'x=y', secret: true },
  ]);
});
