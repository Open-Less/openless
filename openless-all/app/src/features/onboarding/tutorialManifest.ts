import desktopGuide from './tutorials/desktop-guide.json';
import type { GuideVideoKey } from './guideVideos';

export type TutorialIcon = 'keyboard' | 'sparkles' | 'textSelect' | 'clipboardPlus' | 'repeat';

/** Values a tutorial can reference; resolved from the user's real settings at play time. */
export interface TutorialLabels {
  /** Formatted dictation shortcut, e.g. "Fn". */
  dictationKey: string;
  /** Mode-specific usage sentence for the dictation shortcut; empty until preferences load. */
  usageHint: string;
  /** Formatted selection-polish shortcut; null when the user disabled it. */
  selectionKey: string | null;
  /** Navigation path to the auto-style page. */
  stylePath: string;
}

export interface TutorialPoint {
  icon: TutorialIcon;
  /** i18n key; omitted when `label` supplies the text. */
  textKey?: string;
  /** Use a resolved label verbatim as the text. */
  label?: keyof TutorialLabels;
  /** i18n parameter name → label name. */
  params?: Record<string, keyof TutorialLabels>;
  /** Hide the point while this label is empty. */
  when?: keyof TutorialLabels;
}

export interface TutorialPage {
  id: string;
  titleKey: string;
  video: GuideVideoKey;
  points: TutorialPoint[];
}

export interface TutorialManifest {
  id: string;
  /** Bump to replay an updated tutorial for users who saw an earlier revision. */
  revision: number;
  /** Highest app version that still plays this tutorial for users without a record. */
  maxAppVersion?: string;
  pages: TutorialPage[];
}

export const DESKTOP_GUIDE_TUTORIAL = desktopGuide as TutorialManifest;

export function resolveTutorialPoints(page: TutorialPage, labels: TutorialLabels) {
  return page.points
    .filter((point) => !point.when || labels[point.when])
    .map((point) => ({
      icon: point.icon,
      label: point.label ? labels[point.label] : undefined,
      textKey: point.textKey,
      params: Object.fromEntries(
        Object.entries(point.params ?? {}).map(([name, source]) => [name, labels[source] ?? '']),
      ),
    }));
}
