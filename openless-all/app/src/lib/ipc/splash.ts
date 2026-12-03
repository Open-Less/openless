import { invokeOrMock } from './shared';
import { APP_VERSION } from '../appVersion';

/** Major-version marker matching Rust's `take_splash_playback`. */
export const SPLASH_MAJOR = APP_VERSION.split('.')[0] ?? '0';

const MOCK_SPLASH_MARKER_KEY = 'openless.splashSeenVersion';

let splashDecision: Promise<boolean> | null = null;

/** Consume and cache the first-launch splash-playback flag for this major version. */
export function takeSplashPlayback(): Promise<boolean> {
  splashDecision ??= invokeOrMock<boolean>('take_splash_playback', undefined, () => {
    if (window.localStorage.getItem(MOCK_SPLASH_MARKER_KEY) === SPLASH_MAJOR) {
      return false;
    }
    window.localStorage.setItem(MOCK_SPLASH_MARKER_KEY, SPLASH_MAJOR);
    return true;
  });
  return splashDecision;
}
