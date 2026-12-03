import assert from 'node:assert/strict';
import { createHash, createPublicKey, verify } from 'node:crypto';
import { readFileSync } from 'node:fs';

const [installer, publicKey] = process.argv.slice(2);
const lines = (path) => Buffer.from(readFileSync(path, 'utf8').trim(), 'base64').toString('utf8').trim().split(/\r?\n/);
const key = Buffer.from(lines(publicKey)[1], 'base64');
const [, signatureLine, comment, commentSignature] = lines(`${installer}.sig`);
const packet = Buffer.from(signatureLine, 'base64');
assert.deepEqual(key.subarray(2, 10), packet.subarray(2, 10));
const pem = createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), key.subarray(10)]), format: 'der', type: 'spki' });
const payload = readFileSync(installer);
const algorithm = packet.toString('ascii', 0, 2);
assert.ok(['Ed', 'ED'].includes(algorithm));
const signed = algorithm === 'ED' ? createHash('blake2b512').update(payload).digest() : payload;
assert.ok(verify(null, signed, pem, packet.subarray(10)));
assert.ok(comment.startsWith('trusted comment: '));
assert.ok(verify(null, Buffer.concat([packet.subarray(10), Buffer.from(comment.slice(17))]), pem, Buffer.from(commentSignature, 'base64')));
