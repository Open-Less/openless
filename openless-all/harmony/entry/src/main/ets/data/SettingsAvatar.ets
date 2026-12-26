import { http } from '@kit.NetworkKit';
import { image } from '@kit.ImageKit';

/** One decoded GitHub avatar shared by the settings entry and account detail. */
export class SettingsAvatar {
  private static url: string = '';
  private static bitmap: image.PixelMap | undefined = undefined;
  private static pending: Promise<image.PixelMap | undefined> | undefined = undefined;

  static clear(): void {
    SettingsAvatar.url = '';
    SettingsAvatar.bitmap = undefined;
    SettingsAvatar.pending = undefined;
  }

  static cached(url: string): image.PixelMap | undefined {
    return url === SettingsAvatar.url ? SettingsAvatar.bitmap : undefined;
  }

  static async load(url: string): Promise<image.PixelMap | undefined> {
    if (!/^https:\/\/avatars\.githubusercontent\.com\//i.test(url)) return undefined;
    if (url !== SettingsAvatar.url) {
      SettingsAvatar.clear();
      SettingsAvatar.url = url;
    }
    if (SettingsAvatar.bitmap) return SettingsAvatar.bitmap;
    if (SettingsAvatar.pending) return SettingsAvatar.pending;
    const request = SettingsAvatar.fetch(url);
    SettingsAvatar.pending = request;
    const result = await request;
    if (SettingsAvatar.pending !== request) return undefined;
    SettingsAvatar.bitmap = result;
    SettingsAvatar.pending = undefined;
    return result;
  }

  private static async fetch(url: string): Promise<image.PixelMap | undefined> {
    const client = http.createHttp();
    try {
      const response = await client.request(url, { expectDataType: http.HttpDataType.ARRAY_BUFFER,
        maxLimit: 4194304, connectTimeout: 8000, readTimeout: 10000 });
      if (response.responseCode !== 200 || !(response.result instanceof ArrayBuffer)) return undefined;
      const source = image.createImageSource(response.result);
      try {
        return await source.createPixelMap({ desiredSize: { width: 256, height: 256 } });
      } finally {
        await source.release();
      }
    } catch (_) {
      return undefined;
    } finally {
      client.destroy();
    }
  }
}
