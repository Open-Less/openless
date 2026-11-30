import type { CredentialsStatus } from './types';
import { invokeOrMock } from './ipc/shared';
import { areProvidersConfigured, PROVIDER_SETUP_PROMPT_DEFERRED_KEY } from './providerSetup';
import { HOTKEY_MODE_MIGRATION_DEFERRED_KEY } from './hotkeyMigration';
import {
  parseTutorialRecords,
  type TutorialGate,
  type TutorialRecords,
} from './tutorialRecords';

export const DESKTOP_ONBOARDING_KEY = 'ol.desktopOnboarding.v1';
export const REOPEN_ONBOARDING_EVENT = 'openless:reopen-onboarding';
export const ONBOARDING_SESSION_KEY = 'ol.onboardingFinishedThisSession';

export interface DesktopOnboardingState {
  finished: boolean;
  /** Tutorials already shown on this device, from the native desktop-onboarding.json. */
  tutorials: TutorialRecords;
}

// Browser preview has no native file; it keeps the same shape in localStorage.
const PREVIEW_TUTORIALS_KEY = 'ol.previewTutorialRecords';

function previewTutorials(): TutorialRecords {
  try {
    return parseTutorialRecords(JSON.parse(localStorage.getItem(PREVIEW_TUTORIALS_KEY) ?? 'null'));
  } catch {
    return {};
  }
}

export function getDesktopOnboardingState(): Promise<DesktopOnboardingState> {
  return invokeOrMock<unknown>('get_desktop_onboarding_state', undefined, () => ({
    finished: false,
    tutorials: previewTutorials(),
  })).then((value) => {
    const state = typeof value === 'object' && value !== null ? (value as Record<string, unknown>) : {};
    return { finished: state.finished === true, tutorials: parseTutorialRecords(state.tutorials) };
  });
}

export function setDesktopOnboardingFinished(finished: boolean): Promise<void> {
  return invokeOrMock('set_desktop_onboarding_finished', { finished }, () => undefined);
}

/** Records that a tutorial was shown; the native file keeps it across WebView resets. */
export function markTutorialSeen(
  gate: Pick<TutorialGate, 'id' | 'revision'>,
  appVersion: string,
  options: { skipped?: boolean } = {},
): Promise<void> {
  const skipped = options.skipped === true;
  const completedAt = new Date().toISOString();
  return invokeOrMock(
    'mark_tutorial_seen',
    { id: gate.id, revision: gate.revision, appVersion, skipped, completedAt },
    () => {
      try {
        localStorage.setItem(
          PREVIEW_TUTORIALS_KEY,
          JSON.stringify({
            ...previewTutorials(),
            [gate.id]: { revision: gate.revision, appVersion, completedAt, skipped },
          }),
        );
      } catch {
        /* preview only */
      }
    },
  );
}
export const GUIDE_STEPS = [
  'welcome',
  'microphone',
  'accessibility',
  'mode',
  'recognition',
  'polish',
  'shortcut',
  'tutorialShortcut',
  'tutorialAdvanced',
  'tutorialMaterials',
  'finish',
] as const;
export type GuideStep = (typeof GUIDE_STEPS)[number];
/** Presentation-only pages after configuration; they never gate completion. */
export const GUIDE_TUTORIAL_STEPS = [
  'tutorialShortcut',
  'tutorialAdvanced',
  'tutorialMaterials',
] as const satisfies readonly GuideStep[];
export type GuideTutorialStep = (typeof GUIDE_TUTORIAL_STEPS)[number];
export function isTutorialStep(step: GuideStep): step is GuideTutorialStep {
  return (GUIDE_TUTORIAL_STEPS as readonly GuideStep[]).includes(step);
}
/** Step ids saved by earlier builds, mapped to where the same position now lives. */
const LEGACY_STEPS: Record<string, GuideStep> = { features: 'tutorialShortcut' };
export type GuideAnswer = 'done' | 'later';
export interface GuideProgress {
  version: 1;
  step: GuideStep;
  name: string;
  answers: Partial<Record<GuideStep, GuideAnswer>>;
  finished: boolean;
}
export function newGuideProgress(): GuideProgress {
  return { version: 1, step: 'welcome', name: '', answers: {}, finished: false };
}

/** This device-local record contains UI progress only, never provider credentials. */
export function parseGuideProgress(raw: string | null): GuideProgress | null {
  if (!raw) return null;
  try {
    const value = JSON.parse(raw);
    const step: GuideStep | undefined = LEGACY_STEPS[value?.step] ?? value?.step;
    if (value?.version !== 1 || !step || !GUIDE_STEPS.includes(step)) return null;
    const answers: GuideProgress['answers'] = {};
    for (const step of GUIDE_STEPS) {
      if (value.answers?.[step] === 'done' || value.answers?.[step] === 'later') {
        answers[step] = value.answers[step];
      }
    }
    return {
      version: 1,
      step,
      answers,
      name: typeof value.name === 'string' ? value.name.slice(0, 40) : '',
      finished: value.finished === true,
    };
  } catch {
    return null;
  }
}
export function readGuideProgress(): GuideProgress | null {
  try {
    return parseGuideProgress(localStorage.getItem(DESKTOP_ONBOARDING_KEY));
  } catch {
    return null;
  }
}
export function saveGuideProgress(progress: GuideProgress): boolean {
  try {
    localStorage.setItem(DESKTOP_ONBOARDING_KEY, JSON.stringify(progress));
    return true;
  } catch {
    return false;
  }
}
export function guideSteps(mac: boolean, multimodal: boolean): GuideStep[] {
  return GUIDE_STEPS.filter(
    (step) => (mac || step !== 'accessibility') && (!multimodal || step !== 'polish'),
  );
}
export type PermissionGate =
  { gate: 'ready' } | { gate: 'onboarding'; step: 'microphone' | 'accessibility' };

// A finished install must not reopen the microphone prompt when the status
// read is still undetermined. Closing the main window destroys the WebView,
// and the next open can observe NotDetermined even though TCC already granted
// the microphone. Denied and restricted still return to onboarding.
export function permissionGate(input: {
  os: string;
  persistedFinished: boolean;
  accessibility: string;
  microphone: string;
}): PermissionGate {
  const accessibilityOk =
    input.accessibility === 'granted' || input.accessibility === 'notApplicable';
  const microphoneOk =
    input.microphone === 'granted' ||
    input.microphone === 'notApplicable' ||
    input.microphone === 'noDevice';
  if (accessibilityOk && microphoneOk) return { gate: 'ready' };
  if (input.persistedFinished && accessibilityOk && input.microphone === 'notDetermined') {
    return { gate: 'ready' };
  }
  return {
    gate: 'onboarding',
    step: !accessibilityOk && input.os === 'mac' ? 'accessibility' : 'microphone',
  };
}

export function needsDesktopGuide(
  progress: GuideProgress | null,
  credentials: CredentialsStatus,
  persistedFinished = false,
): boolean {
  if (persistedFinished) return false;
  // Existing configured installations retain their normal startup. An unfinished
  // guide resumes even when credentials were configured during an earlier step.
  return progress ? !progress.finished : !areProvidersConfigured(credentials);
}
export function deferPostGuidePrompts() {
  try {
    sessionStorage.setItem(PROVIDER_SETUP_PROMPT_DEFERRED_KEY, '1');
    sessionStorage.setItem(HOTKEY_MODE_MIGRATION_DEFERRED_KEY, '1');
    sessionStorage.setItem(ONBOARDING_SESSION_KEY, '1');
  } catch {
    /* Storage denial must not prevent entering the application. */
  }
}
export function guideFinishedThisSession(): boolean {
  try {
    return sessionStorage.getItem(ONBOARDING_SESSION_KEY) === '1';
  } catch {
    return false;
  }
}
