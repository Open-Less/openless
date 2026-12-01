import { Play } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { getGuideVideo } from './guideVideoPool';
import type { GuideVideoKey } from './guideVideos';

/**
 * Tutorial frame. The video autoplays (muted, looping) from a pre-buffered element and falls
 * back to a quiet placeholder when it has no usable source.
 */
export function GuideVideo({ videoKey, label }: { videoKey: GuideVideoKey; label: string }) {
  const frame = useRef<HTMLDivElement>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const container = frame.current;
    const video = getGuideVideo(videoKey);
    if (!container || !video) {
      setFailed(true);
      return;
    }
    setFailed(false);
    const onError = () => {
      video.remove();
      setFailed(true);
    };
    video.addEventListener('error', onError);
    video.muted = true;
    video.autoplay = true;
    container.appendChild(video);
    if (video.currentTime !== 0) video.currentTime = 0;
    void video.play().catch(() => {
      /* The browser refused autoplay; the controls remain available. */
    });
    return () => {
      video.removeEventListener('error', onError);
      video.autoplay = false;
      video.pause();
      video.remove();
    };
  }, [videoKey]);

  useEffect(() => {
    frame.current?.querySelector('video')?.setAttribute('aria-label', label);
  }, [videoKey, label]);

  return (
    <div ref={frame} className="ol-guide-video" data-empty={failed ? 'true' : undefined}>
      {failed && <Play size={28} strokeWidth={1.5} aria-hidden="true" />}
    </div>
  );
}
