import { common, ConfigurationConstant } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import { I18n } from './I18n';

export const ACCENT_COLORS: string[] = ['#2B5EED', '#0A84FF', '#0EA5E9', '#5856D6', '#10B981'];
export const ACCENT_NAMES: string[] = ['OpenLess 蓝', '天空蓝', '青碧', '靛紫', '翡翠'];

/**
 * System appearance.
 *
 * The v1 settings page exposed a 跟随系统 / 浅色 / 深色 switch that wrote a
 * preference nobody read: the app always followed the system. v2 applies the
 * preference through `ApplicationContext.setColorMode`, so the switch actually
 * works and both the main pages and the IME panel resources follow it.
 */
export class Appearance {
  static async load(context: common.UIAbilityContext): Promise<void> {
    await I18n.load(context);
    const store = await preferences.getPreferences(context, { name: 'appearance' });
    const accent = await store.get('accentIndex', 0) as number;
    AppStorage.setOrCreate<number>('accentIndex', accent >= 0 && accent < 5 ? accent : 0);
    AppStorage.setOrCreate<string>('canvasStyle', await store.get('canvasStyle', 'sky') as string);
  }

  static async save(context: common.UIAbilityContext, accent: number, canvas: string): Promise<void> {
    const store = await preferences.getPreferences(context, { name: 'appearance' });
    await store.put('accentIndex', accent);
    await store.put('canvasStyle', canvas);
    await store.flush();
  }

  static async loadMotion(context: common.UIAbilityContext): Promise<void> {
    const store = await preferences.getPreferences(context, { name: 'app_motion' });
    AppStorage.setOrCreate<boolean>('reduceMotion', (await store.get('reduceMotion', false)) === true);
  }

  static async saveMotion(context: common.UIAbilityContext, enabled: boolean): Promise<void> {
    const store = await preferences.getPreferences(context, { name: 'app_motion' });
    const previous = AppStorage.get<boolean>('reduceMotion') === true;
    try {
      await store.put('reduceMotion', enabled);
      await store.flush();
    } catch (_) {
      try { await store.put('reduceMotion', previous); await store.flush(); } catch (_) {
        await preferences.removePreferencesFromCache(context, 'app_motion');
        await Appearance.loadMotion(context);
      }
      throw new Error('减少动效设置保存失败，请重试');
    }
    AppStorage.setOrCreate<boolean>('reduceMotion', enabled);
  }

  static apply(context: common.UIAbilityContext, theme: string): void {
    try {
      const app = context.getApplicationContext();
      if (theme === 'light') {
        app.setColorMode(ConfigurationConstant.ColorMode.COLOR_MODE_LIGHT);
      } else if (theme === 'dark') {
        app.setColorMode(ConfigurationConstant.ColorMode.COLOR_MODE_DARK);
      } else {
        app.setColorMode(ConfigurationConstant.ColorMode.COLOR_MODE_NOT_SET);
      }
    } catch (error) {
      console.warn('[OpenLess Appearance] color mode not applied');
    }
  }
}
