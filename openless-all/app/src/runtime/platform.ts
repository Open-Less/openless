import { getPreviewProfile, unavailableMobileCapabilities } from '../preview/profiles';
import type { PlatformCapabilities, PlatformKind } from '../api/contracts';
import { getRuntimeEnvironment, type OS } from './environment';
import { invokeOrPreview } from './transport';

export type { PlatformCapabilities, PlatformKind };

let cachedCapabilities: PlatformCapabilities | null = null;
let pendingCapabilities: Promise<PlatformCapabilities> | null = null;

export function inferPlatformCapabilities(): PlatformCapabilities {
  const environment = getRuntimeEnvironment();
  if (environment.host === 'preview') return getPreviewProfile(environment.os).capabilities;
  return {
    ...unavailableMobileCapabilities,
    platform: environment.os,
    supportsInAppDictation: true,
  };
}

export function getPlatformCapabilities(): Promise<PlatformCapabilities> {
  if (cachedCapabilities) return Promise.resolve(cachedCapabilities);
  pendingCapabilities ??= invokeOrPreview(
    'get_platform_capabilities',
    undefined,
    inferPlatformCapabilities,
  )
    .then((capabilities) => (cachedCapabilities = capabilities))
    .finally(() => (pendingCapabilities = null));
  return pendingCapabilities;
}

export function supportsSherpaRuntime(os: OS, supportsLocalAsr: boolean): boolean {
  return os === 'android' && supportsLocalAsr;
}

export function getCachedPlatformCapabilities(): PlatformCapabilities | null {
  return cachedCapabilities;
}

export function isAndroid(): boolean {
  return (cachedCapabilities?.platform ?? getRuntimeEnvironment().os) === 'android';
}

export function isMobile(): boolean {
  return cachedCapabilities
    ? cachedCapabilities.platform !== 'desktop'
    : getRuntimeEnvironment().isMobile;
}

export function isDesktop(): boolean {
  return !isMobile();
}
