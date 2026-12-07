export type GuideVideoKey = 'shortcut' | 'advanced' | 'materials';

export interface GuideVideoSource {
  /** Video file URL. Empty keeps the neutral placeholder frame. */
  src?: string;
  poster?: string;
}

const MEDIA = 'https://openless.top/assets/docs/media';

/** Tutorial video URLs; hosts must match media-src/img-src in tauri.conf.json. */
export const GUIDE_VIDEOS: Record<GuideVideoKey, GuideVideoSource> = {
  shortcut: { src: `${MEDIA}/shortcut-polish.mp4`, poster: `${MEDIA}/shortcut-polish-poster.jpg` },
  advanced: { src: `${MEDIA}/easier-dictation.mp4`, poster: `${MEDIA}/easier-dictation-poster.jpg` },
  materials: {
    src: `${MEDIA}/continuous-dictation-assets.mp4`,
    poster: `${MEDIA}/continuous-dictation-assets-poster.jpg`,
  },
};
