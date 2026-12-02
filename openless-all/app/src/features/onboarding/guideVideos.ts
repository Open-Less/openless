export type GuideVideoKey = 'shortcut' | 'advanced' | 'materials';

export interface GuideVideoSource {
  /** Video file URL. Empty keeps the neutral placeholder frame. */
  src?: string;
  /** Poster image URL shown before playback. */
  poster?: string;
}

const MEDIA = 'https://openless.top/assets/docs/media';

/**
 * The only place tutorial video URLs are configured. These are the same files the official
 * docs page (https://openless.top/zh/docs/vision/) plays, so a video updated on the website
 * updates here without an app release. Hosts must be allowed by `media-src` / `img-src` in
 * src-tauri/tauri.conf.json.
 */
export const GUIDE_VIDEOS: Record<GuideVideoKey, GuideVideoSource> = {
  shortcut: { src: `${MEDIA}/shortcut-polish.mp4`, poster: `${MEDIA}/shortcut-polish-poster.jpg` },
  advanced: { src: `${MEDIA}/easier-dictation.mp4`, poster: `${MEDIA}/easier-dictation-poster.jpg` },
  materials: {
    src: `${MEDIA}/continuous-dictation-assets.mp4`,
    poster: `${MEDIA}/continuous-dictation-assets-poster.jpg`,
  },
};
