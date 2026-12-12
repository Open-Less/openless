// Contract test for local HarmonyOS SDK preparation, HAP packaging, and signing checks.
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const appRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const prepare = readFileSync(join(appRoot, '../harmony/scripts/prepare-harmony-sdk.sh'), 'utf8');
const packaging = readFileSync(join(appRoot, '../harmony/scripts/package-harmony-hap.sh'), 'utf8');
const signing = readFileSync(join(appRoot, '../harmony/scripts/sign-harmony-hap.py'), 'utf8');
const verify = readFileSync(join(appRoot, '../harmony/scripts/verify-harmony-hap.sh'), 'utf8');

assert.match(prepare, /DEFAULT_PARTS="https:\/\/[^"\n]+\.tar\.gz\.aa https:\/\/[^"\n]+\.tar\.gz\.ab"/);
assert.match(prepare, /HARMONY_MIN_API:-26/);
assert.match(prepare, /DEFAULT_SHA256=[0-9a-f]{64}/);
assert.match(prepare, /checksum mismatch/);

assert.ok(existsSync(join(appRoot, '../harmony/scripts/package-harmony-hap.sh')));
assert.ok(existsSync(join(appRoot, '../harmony/scripts/check-harmony-signing.sh')));
assert.match(packaging, /@ohos\/hvigor\/bin\/hvigor\.js/);
assert.match(packaging, /OpenLess_harmony_arm64\.hap/);
assert.match(packaging, /OpenLess_harmony_arm64-signed\.hap/);
assert.doesNotMatch(packaging, /OpenLess_harmony\.hap/);
assert.match(packaging, /OPENLESS_HARMONY_CHANNEL/);
assert.match(packaging, /sign-harmony-hap\.py/);
assert.match(packaging, /--prefix "\$SIGN_PREFIX"/);
assert.match(packaging, /sha256sum \.\/OpenLess_harmony_arm64\.hap > SHA256SUMS/);

assert.match(signing, /--prefix/);
assert.match(signing, /HARMONY_KEYSTORE_PASSWORD/);
assert.match(signing, /\[redacted\]/);
assert.match(signing, /password = os\.environ\.get\('HARMONY_KEYSTORE_PASSWORD'/);
assert.match(signing, /key_password = key_password or password/);
assert.match(verify, /--allow-unsigned/);

console.log('harmony-packaging contract test passed');
