import { useMemo } from 'react';
import qrcode from 'qrcode-generator';

export function nativeMicrophonePairingPayload(
  url: string,
  code: string,
  fingerprint: string,
): string {
  const endpoint = new URL(url);
  if (
    endpoint.protocol !== 'https:' ||
    !/^\d{6}$/.test(code) ||
    !/^[a-f\d]{64}$/i.test(fingerprint)
  ) {
    throw new Error('Native microphone pairing status is invalid');
  }
  return JSON.stringify({
    endpoint: `${endpoint.hostname}:${endpoint.port || '443'}`,
    pair_code: code,
    cert_sha256: fingerprint,
  });
}

/** Separate native pairing QR; the browser URL and certificate-install flow stay unchanged. */
export function NativeMicrophoneQr({
  url,
  code,
  fingerprint,
}: {
  url: string;
  code: string;
  fingerprint: string;
}) {
  const image = useMemo(() => {
    const qr = qrcode(0, 'M');
    qr.addData(nativeMicrophonePairingPayload(url, code, fingerprint));
    qr.make();
    return qr.createDataURL(4, 12);
  }, [url, code, fingerprint]);
  return (
    <details>
      <summary>Android / 鸿蒙 · 原生远程麦克风配对</summary>
      <img src={image} alt="原生配对二维码：地址、配对码与证书 SHA-256" />
      <p>
        仅在手机原生远程麦克风页面扫码。二维码含配对密钥，请勿分享。手动连接只需 IP
        与配对码，无需安装证书。
      </p>
    </details>
  );
}
