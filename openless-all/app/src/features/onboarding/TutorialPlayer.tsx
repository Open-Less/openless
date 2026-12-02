import { ArrowRight, ChevronLeft } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { TransitionViewport } from '../../components/ui/TransitionViewport';
import { useHotkeySettings } from '../../data/preferences';
import { APP_VERSION } from '../../lib/appVersion';
import { markTutorialSeen } from '../../api/onboarding';
import { Button } from '../../ui/controls/Button';
import { HeadingText } from '../../ui/layout/HeadingText';
import { getRuntimeOS } from '../../runtime/environment';
import { preloadGuideVideos } from './guideVideoPool';
import { GuideProgressDots, GuideTutorialPoints, GuideTutorialVideo } from './GuideTutorialStep';
import { buildTutorialLabels } from './tutorialLabels';
import type { TutorialManifest } from './tutorialManifest';
import './desktop-onboarding.css';

const CLOSING = 'closing';

/**
 * Plays a tutorial described by a JSON manifest. It only presents pages; whether a tutorial
 * plays is decided by the tutorial record, which this player writes when it ends.
 */
export function TutorialPlayer({
  tutorial,
  onComplete,
}: {
  tutorial: TutorialManifest;
  onComplete: () => void | Promise<void>;
}) {
  const { t } = useTranslation();
  const { prefs } = useHotkeySettings();
  const [index, setIndex] = useState(0);
  const [leaving, setLeaving] = useState(false);
  useEffect(() => preloadGuideVideos(tutorial.pages), [tutorial.pages]);
  const labels = buildTutorialLabels(prefs, t);
  const ids = [...tutorial.pages.map((page) => page.id), CLOSING];
  const id = ids[index];
  const page = tutorial.pages.find((item) => item.id === id);
  const last = id === CLOSING;

  const leave = async (skipped: boolean) => {
    if (leaving) return;
    setLeaving(true);
    await markTutorialSeen(tutorial, APP_VERSION, { skipped }).catch((reason) =>
      console.warn('[tutorial] record failed', reason),
    );
    await onComplete();
  };

  return (
    <div className="ol-guide" data-os={getRuntimeOS()}>
      <header className="ol-guide-header" data-tauri-drag-region>
        <div className="ol-guide-brand">
          <img src="/AppIcon.png" width="25" height="25" alt="" />
          <span>OpenLess</span>
        </div>
        {!last && (
          <Button
            className="ol-guide-text-button"
            variant="text"
            size="sm"
            onClick={() => void leave(true)}
            disabled={leaving}
          >
            {t('desktopGuide.skipAll')}
          </Button>
        )}
      </header>
      <main className="ol-guide-center" data-layout="split" aria-label={t('onboarding.welcome')}>
        <div className="ol-guide-stage">
          <TransitionViewport
            contentKey={id}
            className="ol-guide-reading ol-thinscroll"
            style={{ overflowY: 'auto' }}
          >
            <section className="ol-guide-turn" data-layout="split" aria-labelledby={`tutorial-${id}`}>
              <div className="ol-guide-copy">
                <h2 id={`tutorial-${id}`} tabIndex={-1}>
                  <HeadingText>
                    {page
                      ? t(page.titleKey, { key: labels.dictationKey })
                      : t('desktopGuide.finishTitle', { name: '' })}
                  </HeadingText>
                </h2>
                {page && <GuideTutorialPoints page={page} labels={labels} />}
              </div>
              {page && <GuideTutorialVideo page={page} label={t(page.titleKey, { key: labels.dictationKey })} />}
            </section>
          </TransitionViewport>
        </div>
        <div className="ol-guide-interaction">
          <div className="ol-guide-actions">
            <div className="ol-guide-actions-start">
              {index > 0 && (
                <Button
                  variant="text"
                  size="sm"
                  trailingIcon={null}
                  className="ol-guide-text-button"
                  disabled={leaving}
                  onClick={() => setIndex((value) => Math.max(0, value - 1))}
                >
                  <ChevronLeft size={14} />
                  {t('desktopGuide.back')}
                </Button>
              )}
              <GuideProgressDots steps={ids} current={id} />
            </div>
            <div className="ol-guide-actions-end">
              <Button
                variant="primary"
                trailingIcon={<ArrowRight size={16} aria-hidden="true" />}
                className="ol-guide-primary"
                disabled={leaving}
                onClick={() => (last ? void leave(false) : setIndex((value) => value + 1))}
              >
                {last ? t('desktopGuide.enter') : t('desktopGuide.next')}
              </Button>
            </div>
          </div>
        </div>
      </main>
    </div>
  );
}
