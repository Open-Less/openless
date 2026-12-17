import { nativeMicrophonePairingPayload } from './NativeMicrophoneQr';

const actual = JSON.parse(
  nativeMicrophonePairingPayload('https://192.168.1.2:8443', '123456', 'ab'.repeat(32)),
);
if (
  actual.endpoint !== '192.168.1.2:8443' ||
  actual.pair_code !== '123456' ||
  actual.cert_sha256 !== 'ab'.repeat(32) ||
  Object.keys(actual).sort().join(',') !== 'cert_sha256,endpoint,pair_code'
) {
  throw new Error(
    'native microphone QR must carry exactly endpoint, code and certificate fingerprint',
  );
}
if (
  JSON.parse(nativeMicrophonePairingPayload('https://192.168.1.2:443', '123456', 'ab'.repeat(32)))
    .endpoint !== '192.168.1.2:443'
) {
  throw new Error('QR endpoint must retain the HTTPS default port explicitly');
}
for (const [url, code, fingerprint] of [
  ['http://192.168.1.2:8443', '123456', 'ab'.repeat(32)],
  ['https://192.168.1.2:8443', '12345x', 'ab'.repeat(32)],
  ['https://192.168.1.2:8443', '123456', 'label-not-a-hash'],
]) {
  let rejected = false;
  try {
    nativeMicrophonePairingPayload(url, code, fingerprint);
  } catch {
    rejected = true;
  }
  if (!rejected) throw new Error('invalid native pairing material must be rejected');
}
console.log(
  'native microphone QR: exact endpoint/code/CA fingerprint and malformed input rejection passed',
);
