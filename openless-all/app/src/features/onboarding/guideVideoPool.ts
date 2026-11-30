import { GUIDE_VIDEOS, type GuideVideoKey } from './guideVideos';

const pool = new Map<GuideVideoKey, HTMLVideoElement>();

/** One long-lived element per tutorial, so buffered data survives page changes. */
export function getGuideVideo(key: GuideVideoKey): HTMLVideoElement | null {
  const { src, poster } = GUIDE_VIDEOS[key];
  if (!src) return null;
  const cached = pool.get(key);
  if (cached && !cached.error) return cached;

  const video = document.createElement('video');
  video.defaultMuted = true;
  video.muted = true;
  video.loop = true;
  video.playsInline = true;
  video.controls = true;
  video.preload = 'auto';
  if (poster) video.poster = poster;
  video.src = src;
  video.load();
  pool.set(key, video);
  return video;
}

/** Start each video when the guide opens, even if an earlier file is slow. */
export function preloadGuideVideos(pages: readonly { video: GuideVideoKey }[]): void {
  for (const { video } of pages) getGuideVideo(video);
}
