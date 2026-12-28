// Public, deterministic synthetic inputs only. Node 26 with OpenSSL support
// for ML-DSA-65 and ML-KEM-768. No Rust code or external packages.
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import {
  argon2Sync, createHash, createPrivateKey, createPublicKey, hkdfSync, verify,
} from 'node:crypto';

const fixture = JSON.parse(readFileSync(new URL('./epsilon.json', import.meta.url)));
const suite = 'OL-EPS/1';
const encode = data => data.toString('base64url');
const json = value => Buffer.from(JSON.stringify(value));
const h = data => createHash('sha256').update(data).digest();
const derive = (input, purpose) => Buffer.from(hkdfSync('sha256', input, suite, purpose, 32));
const seed = Buffer.from(Array.from({ length: 32 }, (_, i) => i));
assert.equal(fixture.suite, suite);
assert.equal(fixture.seed, encode(seed));

// DER PKCS#8 seed prefixes. OpenSSL derives and exports the public keys.
function key(prefix, seed) {
  const bytes = Buffer.concat([Buffer.from(prefix, 'hex'), seed]);
  return createPublicKey(createPrivateKey({ type: 'pkcs8', format: 'der', key: bytes }));
}
function raw(publicKey, length) {
  return publicKey.export({ format: 'der', type: 'spki' }).subarray(-length);
}
const ed = key('302e020100300506032b657004220420', derive(seed, 'Ed25519'));
const ml = key('3034020100300b060960864801650304031204228020', derive(seed, 'ML-DSA-65'));
const kem = createHash('shake256', { outputLength: 96 }).update(derive(seed, 'X-Wing-06')).digest();
const mlKem = key('3054020100300b060960864801650304040204428040', kem.subarray(0, 64));
const x = key('302e020100300506032b656e04220420', kem.subarray(64));
const fingerprint = h(json({
  kem: encode(Buffer.concat([raw(mlKem, 1184), raw(x, 32)])),
  ed: encode(raw(ed, 32)),
  ml: encode(raw(ml, 1952)),
}));
const path = purpose => encode(derive(fingerprint, purpose).subarray(0, 16));
const address = { vault: path('vault'), tip: path('tip'), root: encode(fingerprint) };
assert.deepEqual(fixture.address, address);
const aad = json([suite, address.vault, address.tip, 'tip', 7, encode(h('prior')), encode(Buffer.alloc(16, 3))]);
const body = json({ height: 22, writer: 'synthetic' });
assert.equal(fixture.aad, encode(aad));
assert.equal(fixture.body, encode(body));
const transcript = json([suite, 'signed', encode(h(aad)), encode(h(body))]);
const signature = Buffer.from(fixture.signature, 'base64url');
assert.equal(signature.length, 64 + 3309);
assert(verify(null, transcript, ed, signature.subarray(0, 64)));
assert(verify(null, transcript, ml, signature.subarray(64)));
const localKey = argon2Sync('argon2id', {
  message: 'test-passphrase', nonce: Buffer.alloc(16, 5),
  memory: 65536, passes: 3, parallelism: 4, tagLength: 32,
});
assert.equal(encode(localKey), fixture.argon2id);
console.log('Epsilon+ identity, routing, AAD, dual signature and local KDF vectors passed.');
