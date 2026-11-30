import { useState } from 'react';
import { ClipboardPlus, Sparkles } from 'lucide-react';
import { useTranslation } from 'react-i18next';

/** Remote video and poster origins must be allowed by the desktop WebView CSP. */
export interface TutorialVideoSource {
  url?: string;
  posterUrl?: string;
}

function GuideTutorialMedia({ url, posterUrl, label }: TutorialVideoSource & { label: string }) {
  const [failedUrl, setFailedUrl] = useState<string>();
  if (!url || failedUrl === url) return null;
  return (
    <video
      key={url}
      className="ol-guide-tutorial-media"
      aria-label={label}
      src={url}
      poster={posterUrl}
      controls
      playsInline
      preload="metadata"
      onError={() => setFailedUrl(url)}
    />
  );
}

export function GuideFeaturesStep({
  autoStyleVideo,
  materialsVideo,
}: {
  autoStyleVideo?: TutorialVideoSource;
  materialsVideo?: TutorialVideoSource;
}) {
  const { t } = useTranslation();
  const features = [
    { key: 'autoStyle', Icon: Sparkles, video: autoStyleVideo },
    { key: 'materials', Icon: ClipboardPlus, video: materialsVideo },
  ] as const;

  return (
    <div className="ol-guide-features">
      {features.map(({ key, Icon, video }) => {
        const title = t(`desktopGuide.${key}Title`);
        return (
          <article className="ol-guide-feature" key={key}>
            <Icon size={20} aria-hidden="true" />
            <h3>{title}</h3>
            <p>{t(`desktopGuide.${key}Body`)}</p>
            {video && <GuideTutorialMedia {...video} label={title} />}
          </article>
        );
      })}
    </div>
  );
}
