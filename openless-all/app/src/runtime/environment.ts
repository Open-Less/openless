export type OS = 'android' | 'harmony';
export type RuntimeHost = 'preview' | 'tauri' | 'harmony';
export interface ShortcutPlatform {
  isMac: boolean;
  isWindows: boolean;
}
export interface RuntimeEnvironment {
  host: RuntimeHost;
  os: OS;
  isMobile: true;
}

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

interface EnvironmentHints {
  buildPlatform?: string;
  tauriPlatform?: string;
  protocol?: string;
  hostname?: string;
  search?: string;
  hasTauri?: boolean;
  hasHarmony?: boolean;
}

export function resolveRuntimeEnvironment(hints: EnvironmentHints): RuntimeEnvironment {
  const { protocol, hostname, buildPlatform, hasHarmony, hasTauri, tauriPlatform } = hints;
  if (
    buildPlatform === 'harmony' ||
    hasHarmony ||
    (protocol === 'resource:' && hostname === 'rawfile')
  ) {
    return { host: 'harmony', os: 'harmony', isMobile: true };
  }
  const nativeOrigin =
    protocol === 'tauri:' ||
    ((protocol === 'http:' || protocol === 'https:') && hostname === 'tauri.localhost');
  if (hasTauri || nativeOrigin || tauriPlatform === 'android' || tauriPlatform === 'androideabi') {
    return { host: 'tauri', os: 'android', isMobile: true };
  }
  const os = new URLSearchParams(hints.search).get('os') === 'harmony' ? 'harmony' : 'android';
  return { host: 'preview', os, isMobile: true };
}

export function getRuntimeEnvironment(): RuntimeEnvironment {
  const window = globalThis.window;
  return resolveRuntimeEnvironment({
    buildPlatform: import.meta.env?.VITE_OPENLESS_PLATFORM,
    tauriPlatform: import.meta.env?.TAURI_ENV_PLATFORM,
    protocol: window?.location?.protocol,
    hostname: window?.location?.hostname,
    search: window?.location?.search,
    hasTauri: window !== undefined && '__TAURI_INTERNALS__' in window,
    hasHarmony: window !== undefined && 'OpenLessHarmonyApi' in window,
  });
}

export const getRuntimeOS = () => getRuntimeEnvironment().os;
export const isPreviewHost = () => getRuntimeEnvironment().host === 'preview';
export const isTauriHost = () => getRuntimeEnvironment().host === 'tauri';
export const isHarmonyRuntime = () => getRuntimeEnvironment().host === 'harmony';
export const getShortcutPlatform = (): ShortcutPlatform => ({ isMac: false, isWindows: false });
