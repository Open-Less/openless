import { preferences } from '@kit.ArkData';
import { common } from '@kit.AbilityKit';
import { TranslationConfig } from '../data/Types';

/** A local shortlist, like Android native-translation-page. Core still owns the
 * single default target; shortlist changes must never invent Core settings. */
export class TranslationTargets {
  static async load(context: common.UIAbilityContext, config: TranslationConfig): Promise<string[]> {
    const store: preferences.Preferences = await preferences.getPreferences(context, { name: 'translation_targets' });
    const raw: string = String(await store.get('targets', ''));
    const names: string[] = raw.length > 0 ? JSON.parse(raw) as string[] : ['English', '日本語', '한국어', 'Français'];
    return TranslationTargets.reconcile(names, config);
  }

  static reconcile(names: string[], config: TranslationConfig): string[] {
    const result: string[] = names.filter((name: string, index: number) =>
      names.indexOf(name) === index && config.catalog.some((item) => item.nativeName === name));
    if (config.targetLanguage.length > 0 && result.indexOf(config.targetLanguage) < 0) result.unshift(config.targetLanguage);
    return result;
  }

  static async save(context: common.UIAbilityContext, names: string[]): Promise<void> {
    const store: preferences.Preferences = await preferences.getPreferences(context, { name: 'translation_targets' });
    await store.put('targets', JSON.stringify(names));
    await store.flush();
  }
}
