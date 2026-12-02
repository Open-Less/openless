import {
  ClipboardPlus,
  Keyboard,
  Repeat2,
  Sparkles,
  TextSelect,
  type LucideIcon,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { GuideVideo } from './GuideVideo';
import {
  resolveTutorialPoints,
  type TutorialIcon,
  type TutorialLabels,
  type TutorialPage,
} from './tutorialManifest';

const ICONS: Record<TutorialIcon, LucideIcon> = {
  keyboard: Keyboard,
  sparkles: Sparkles,
  textSelect: TextSelect,
  clipboardPlus: ClipboardPlus,
  repeat: Repeat2,
};

/** Renders one tutorial page's points from the JSON manifest. */
export function GuideTutorialPoints({
  page,
  labels,
}: {
  page: TutorialPage;
  labels: TutorialLabels;
}) {
  const { t } = useTranslation();
  const points = resolveTutorialPoints(page, labels)
    .map(({ icon, label, textKey, params }) => ({
      Icon: ICONS[icon],
      text: label ?? (textKey ? t(textKey, params) : ''),
    }))
    .filter((point) => point.text);
  return (
    <ul className="ol-guide-points">
      {points.map(({ Icon, text }) => (
        <li key={text}>
          <Icon size={18} aria-hidden="true" />
          <span>{text}</span>
        </li>
      ))}
    </ul>
  );
}

export function GuideTutorialVideo({ page, label }: { page: TutorialPage; label: string }) {
  return <GuideVideo videoKey={page.video} label={label} />;
}

/** Progress for the presentation pages; setup steps use no indicator. */
export function GuideProgressDots({ steps, current }: { steps: string[]; current: string }) {
  return (
    <div className="ol-guide-dots" aria-hidden="true">
      {steps.map((id) => (
        <span key={id} data-active={id === current ? 'true' : undefined} />
      ))}
    </div>
  );
}
