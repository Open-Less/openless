import i18n from '../i18n';

export type ErrorScope =
  | 'generic'
  | 'history'
  | 'audio'
  | 'vocab'
  | 'corrections'
  | 'marketplace'
  | 'usage'
  | 'settings'
  | 'models'
  | 'remoteInput'
  | 'channels'
  | 'translation';

export interface UserFacingError {
  title: string;
  description: string;
  details: string | null;
  isOffline: boolean;
}

const OFFLINE_PATTERN =
  /network|offline|econnrefused|enotfound|etimedout|timed?\s*out|failed to fetch|load failed|dns|socket|connection\s*(dropped|reset|refused|closed)|err_internet/i;
const PORT_IN_USE_PATTERN = /address already in use|eaddrinuse|port.*in use|端口.*占用/i;
const PERMISSION_PATTERN = /permission|denied|unauthorized|401|403|forbidden|not permitted/i;

export function rawErrorMessage(err: unknown): string {
  if (err instanceof Error) return err.message || String(err);
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object' && 'message' in err && typeof (err as { message: unknown }).message === 'string') {
    return (err as { message: string }).message;
  }
  return err == null ? '' : String(err);
}

/**
 * Converts a raw transport / IPC / runtime error into localized, reassuring UI copy
 * while logging the raw message for troubleshooting and preserving it for a Details toggle.
 */
export function toUserFacingError(err: unknown, scope: ErrorScope = 'generic'): UserFacingError {
  const details = rawErrorMessage(err).trim() || null;
  if (details) {
    console.warn(`[openless:${scope}]`, err);
  }

  const isOffline =
    (typeof navigator !== 'undefined' && navigator.onLine === false) ||
    Boolean(details && OFFLINE_PATTERN.test(details));

  const t = i18n.t.bind(i18n);

  if (scope === 'remoteInput' && details && PORT_IN_USE_PATTERN.test(details)) {
    return {
      title: t('emptyStates.failed.remoteInputPortTitle'),
      description: t('emptyStates.failed.remoteInputPortDesc'),
      details,
      isOffline: false,
    };
  }

  if (scope === 'marketplace') {
    return {
      title: isOffline
        ? t('emptyStates.failed.marketplaceOfflineTitle')
        : t('emptyStates.failed.marketplaceTitle'),
      description: isOffline
        ? t('emptyStates.failed.marketplaceOfflineDesc')
        : t('emptyStates.failed.marketplaceDesc'),
      details,
      isOffline,
    };
  }

  if (scope === 'models') {
    return {
      title: t('emptyStates.failed.modelsTitle'),
      description: isOffline
        ? t('emptyStates.failed.modelsOfflineDesc')
        : t('emptyStates.failed.modelsDesc'),
      details,
      isOffline,
    };
  }

  if (scope === 'history') {
    return {
      title: t('emptyStates.failed.historyTitle'),
      description: t('emptyStates.failed.historyDesc'),
      details,
      isOffline,
    };
  }

  if (scope === 'audio') {
    return {
      title: t('emptyStates.failed.audioTitle'),
      description: t('emptyStates.failed.audioDesc'),
      details,
      isOffline: false,
    };
  }

  if (scope === 'vocab') {
    return {
      title: t('emptyStates.failed.vocabTitle'),
      description: t('emptyStates.failed.vocabDesc'),
      details,
      isOffline,
    };
  }

  if (scope === 'corrections') {
    return {
      title: t('emptyStates.failed.correctionsTitle'),
      description: t('emptyStates.failed.correctionsDesc'),
      details,
      isOffline,
    };
  }

  if (scope === 'usage') {
    return {
      title: t('emptyStates.failed.usageTitle'),
      description: t('emptyStates.failed.usageDesc'),
      details,
      isOffline: false,
    };
  }

  if (scope === 'channels') {
    return {
      title: t('emptyStates.failed.channelsTitle'),
      description: t('emptyStates.failed.channelsDesc'),
      details,
      isOffline,
    };
  }

  if (scope === 'translation') {
    return {
      title: t('emptyStates.failed.translationTitle'),
      description: t('emptyStates.failed.translationDesc'),
      details,
      isOffline,
    };
  }

  if (scope === 'remoteInput') {
    return {
      title: t('emptyStates.failed.remoteInputTitle'),
      description: t('emptyStates.failed.remoteInputDesc'),
      details,
      isOffline: false,
    };
  }

  if (scope === 'settings') {
    return {
      title: t('emptyStates.failed.settingsTitle'),
      description: t('emptyStates.failed.settingsDesc'),
      details,
      isOffline,
    };
  }

  if (details && PERMISSION_PATTERN.test(details)) {
    return {
      title: t('emptyStates.failed.permissionTitle'),
      description: t('emptyStates.failed.permissionDesc'),
      details,
      isOffline: false,
    };
  }

  return {
    title: isOffline ? t('emptyStates.failed.offlineTitle') : t('emptyStates.failed.genericTitle'),
    description: isOffline ? t('emptyStates.failed.offlineDesc') : t('emptyStates.failed.genericDesc'),
    details,
    isOffline,
  };
}
