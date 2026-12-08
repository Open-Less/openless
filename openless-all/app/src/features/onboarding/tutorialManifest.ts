import desktopGuide from './tutorials/desktop-guide.json';
import type { GuideVideoKey } from './guideVideos';

export type TutorialIcon = 'keyboard' | 'sparkles' | 'textSelect' | 'clipboardPlus' | 'repeat';

export interface TutorialLabels {
  dictationKey: string;
  usageHint: string;
  selectionKey: string | null;
  stylePath: string;
}

export interface TutorialPoint {
  icon: TutorialIcon;
  textKey?: string;
  label?: keyof TutorialLabels;
  params?: Record<string, keyof TutorialLabels>;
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
