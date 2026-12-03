import packageJson from '../../package.json' with { type: 'json' };

export const APP_VERSION = packageJson.version;
export const APP_VERSION_LABEL = `v${APP_VERSION}`;
export const isAskAnythingAvailable = (_version: string) => false;
export const ASK_ANYTHING_AVAILABLE = isAskAnythingAvailable(APP_VERSION);
export const IS_BETA_BUILD = APP_VERSION.includes('-');

export const isStableChannelSwitch = (currentVersion: string, targetVersion: string) =>
  currentVersion.includes('-') && !targetVersion.includes('-');
