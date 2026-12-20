import type { PlatformCapabilities } from '../api/contracts';
import { getRuntimeOS, type OS } from '../runtime/environment';

interface PreviewProfile {
  capabilities: PlatformCapabilities;
}

export const unavailableMobileCapabilities: PlatformCapabilities = {
  platform: 'mobile',
  supportsDesktopHotkey: false,
  supportsTray: false,
  supportsOverlay: false,
  supportsImeInput: false,
  supportsLocalAsr: false,
  supportsLocalQwen3Mlx: false,
  supportsInAppDictation: false,
  supportsAutoUpdate: false,
  supportsVoiceEdit: false,
};

export function getPreviewProfile(os: OS = getRuntimeOS()): PreviewProfile {
  return {
    capabilities: {
      ...unavailableMobileCapabilities,
      platform: os,
      supportsInAppDictation: true,
      supportsOverlay: os === 'android',
      supportsAutoUpdate: os === 'android',
      supportsVoiceEdit: os === 'android',
    },
  };
}
