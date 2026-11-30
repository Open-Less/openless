import packageJson from '../../package.json' with { type: 'json' };

export const APP_VERSION = packageJson.version;
export const APP_VERSION_LABEL = `v${APP_VERSION}`;
// Temporary product hold, mirrored by the native window and request gates.
export const isAskAnythingAvailable = (_version: string) => false;
export const ASK_ANYTHING_AVAILABLE = isAskAnythingAvailable(APP_VERSION);
// Is this build a Beta? Convention: a semver prerelease segment (contains `-`) = Beta,
// e.g. `1.2.24-1` / `1.2.24-2`; stable builds have no `-`, e.g. `1.2.23` / `1.2.24`.
// Used for conditional UI rendering — the Beta badge appears only on Beta builds.
export const IS_BETA_BUILD = APP_VERSION.includes('-');

export const isStableChannelSwitch = (currentVersion: string, targetVersion: string) =>
  currentVersion.includes('-') && !targetVersion.includes('-');
