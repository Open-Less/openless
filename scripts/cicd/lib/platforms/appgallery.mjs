import { createHash, createSign } from 'node:crypto';
import { readFileSync, statSync } from 'node:fs';
import { basename } from 'node:path';

const ORIGIN = 'https://connect-api.cloud.huawei.com';

function base64url(value) {
  return Buffer.from(value).toString('base64url');
}

function buildServiceAccountAssertion(account, audience) {
  const now = Math.floor(Date.now() / 1000);
  const header = base64url(JSON.stringify({ alg: 'RS256', typ: 'JWT', kid: account.key_id }));
  const payload = base64url(
    JSON.stringify({
      iss: account.sub_account,
      aud: audience ?? account.token_uri,
      iat: now,
      exp: now + 3600,
    }),
  );
  const signer = createSign('RSA-SHA256');
  signer.update(`${header}.${payload}`);
  signer.end();
  const sig = signer.sign(account.private_key).toString('base64url');
  return `${header}.${payload}.${sig}`;
}

async function agcRequest(path, init = {}) {
  const url = init.urlOverride ?? `${ORIGIN}${path}`;
  const response = await fetch(url, init);
  const text = await response.text();
  let body = null;
  try {
    body = text ? JSON.parse(text) : null;
  } catch {
    body = null;
  }
  return { status: response.status, body, text };
}

export async function uploadToAppGallery({
  filePath,
  channel = 'release',
  releaseType = 1,
  releasePhase = 0,
  dryRun = false,
  skipIfUnconfigured = false,
  env = process.env,
} = {}) {
  const clientId = env.APPGALLERY_CLIENT_ID ?? '';
  const clientSecret = env.APPGALLERY_CLIENT_SECRET ?? '';
  const appId = env.APPGALLERY_APP_ID ?? '';
  const saPath = env.APPGALLERY_SERVICE_ACCOUNT_JSON ?? '';
  const saBase64 = env.APPGALLERY_SERVICE_ACCOUNT_BASE64 ?? '';
  const hasServiceAccount = Boolean(saPath || saBase64);

  const missing = [];
  if (!hasServiceAccount && !clientId) missing.push('APPGALLERY_CLIENT_ID');
  if (!hasServiceAccount && !clientSecret) missing.push('APPGALLERY_CLIENT_SECRET');
  if (!appId) missing.push('APPGALLERY_APP_ID');
  if (!filePath) missing.push('filePath');

  if (missing.length > 0) {
    const msg = `AppGallery upload requires ${missing.join(', ')}`;
    if (skipIfUnconfigured) {
      process.stdout.write(`[appgallery] skipped: ${msg}\n`);
      return { skipped: true };
    }
    throw new Error(`[appgallery] ${msg}`);
  }

  const bytes = readFileSync(filePath);
  const size = statSync(filePath).size;
  const fileName = basename(filePath);
  const digest = createHash('sha256').update(bytes).digest('hex');
  process.stdout.write(
    `[appgallery] ${fileName} (${size} bytes, sha256=${digest}, channel=${channel})\n`,
  );

  if (dryRun) {
    return { dryRun: true, fileName, size, sha256: digest };
  }

  let accessToken;
  let clientHeader;
  if (hasServiceAccount) {
    const saRaw = saBase64
      ? Buffer.from(saBase64, 'base64').toString('utf8')
      : readFileSync(saPath, 'utf8');
    const account = JSON.parse(saRaw);
    for (const field of ['key_id', 'sub_account', 'private_key', 'token_uri']) {
      if (!account[field]) {
        throw new Error(`[appgallery] service account JSON missing "${field}"`);
      }
    }
    clientHeader = account.sub_account;
    const assertion = buildServiceAccountAssertion(account);
    const tokenRes = await agcRequest('', {
      method: 'POST',
      urlOverride: account.token_uri,
      headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
      body: new URLSearchParams({
        grant_type: 'urn:ietf:params:oauth:grant-type:jwt-bearer',
        assertion,
      }).toString(),
    });
    accessToken = tokenRes.body?.access_token;
    if (!accessToken) {
      throw new Error(
        `[appgallery] service account token failed: HTTP ${tokenRes.status} ${tokenRes.text.slice(0, 300)}`,
      );
    }
  } else {
    clientHeader = clientId;
    const tokenRes = await agcRequest('/api/oauth2/v1/token', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'cache-control': 'no-cache' },
      body: JSON.stringify({
        grant_type: 'client_credentials',
        client_id: clientId,
        client_secret: clientSecret,
      }),
    });
    accessToken = tokenRes.body?.access_token;
    if (!accessToken) {
      throw new Error(
        `[appgallery] OAuth token failed: HTTP ${tokenRes.status} ${tokenRes.text.slice(0, 300)}`,
      );
    }
  }

  const authHeaders = {
    Authorization: `Bearer ${accessToken}`,
    client_id: clientHeader,
  };
  const uploadUrlRes = await agcRequest(
    `/api/publish/v2/upload-url/for-obs?appId=${encodeURIComponent(appId)}&fileName=${encodeURIComponent(fileName)}&contentLength=${size}`,
    { headers: { ...authHeaders, 'Content-Type': 'application/json' } },
  );
  const urlInfo = uploadUrlRes.body?.urlInfo;
  if (uploadUrlRes.body?.ret?.code !== 0 || !urlInfo?.url || !urlInfo?.objectId) {
    throw new Error(
      `[appgallery] upload-url failed: HTTP ${uploadUrlRes.status} ${uploadUrlRes.text.slice(0, 300)}`,
    );
  }

  const putRes = await fetch(urlInfo.url, {
    method: 'PUT',
    headers: { ...(urlInfo.headers ?? {}), 'Content-Length': String(size) },
    body: bytes,
  });
  if (!putRes.ok) {
    throw new Error(
      `[appgallery] OBS PUT failed: HTTP ${putRes.status} ${(await putRes.text()).slice(0, 300)}`,
    );
  }

  const applyRes = await agcRequest(
    `/api/publish/v3/app-package-info?appId=${encodeURIComponent(appId)}&releaseType=${releaseType}&releasePhase=${releasePhase}`,
    {
      method: 'PUT',
      headers: { ...authHeaders, 'Content-Type': 'application/json' },
      body: JSON.stringify({ fileName, objectId: urlInfo.objectId }),
    },
  );
  if (applyRes.body?.ret?.code !== 0) {
    throw new Error(
      `[appgallery] app-package-info failed: HTTP ${applyRes.status} ${applyRes.text.slice(0, 300)}`,
    );
  }

  process.stdout.write(
    `[appgallery] uploaded ${fileName} to app ${appId} (${channel}); submit in AGC console when ready.\n`,
  );
  return { uploaded: true, objectId: urlInfo.objectId };
}
