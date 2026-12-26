import { InsightIntentExecutor, insightIntent } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';
import { Boot } from '../common/Boot';
import { Store } from '../common/Store';
import { Nav } from '../components/Nav';
import { Api, Runtime } from '../data/Api';
import { StylePack, TranslationLanguage } from '../data/Types';

const AUDIO_SWITCHES: string[] = ['/audioEnhancementEnabled', '/audioDsp/vadEnabled'];

export default class OpenLessIntentExecutor extends InsightIntentExecutor {
  onExecuteInUIAbilityForegroundMode(name: string, param: Record<string, Object>,
    _pageLoader: window.WindowStage): Promise<insightIntent.ExecuteResult> {
    return this.execute(name, param, true);
  }

  onExecuteInUIAbilityBackgroundMode(name: string, param: Record<string, Object>): Promise<insightIntent.ExecuteResult> {
    return this.execute(name, param, false);
  }

  private async execute(name: string, param: Record<string, Object>, foreground: boolean): Promise<insightIntent.ExecuteResult> {
    try {
      if (foreground && name === 'OpenSettings') {
        const route = param['route'];
        const target = typeof route === 'string' && (Nav.isSettings(route) || route === Nav.STYLE ||
          route === Nav.CREDENTIALS) ? route : Nav.SETTINGS;
        if (!Boot.mainWindow) Boot.pendingRoute = target;
        Store.put<string>('deepLinkRoute', target);
        return { code: 0 };
      }
      if (name === 'UpdateConfig' && await this.update(param)) return { code: 0 };
      return { code: 401 };
    } catch (_) {
      return { code: 500 };
    }
  }

  private async update(param: Record<string, Object>): Promise<boolean> {
    const action = param['action'];
    if (action === 'activate_style' || action === 'set_style_enabled') {
      const id = param['id'];
      const enabled = param['enabled'];
      if (typeof id !== 'string' || !id || (action === 'set_style_enabled' && typeof enabled !== 'boolean')) return false;
      await Runtime.ensureBackend();
      if (!(await Api.stylePacks()).some((pack: StylePack) => pack.id === id)) return false;
      if (action === 'activate_style') await Api.activateStylePack(id);
      else await Api.setStylePackEnabled(id, enabled as boolean);
    } else if (action === 'set_pipeline') {
      const mode = param['mode'];
      if (mode !== 'traditional' && mode !== 'multimodal') return false;
      await Runtime.ensureBackend();
      await Api.writePipelineMode(mode as string);
    } else if (action === 'set_bool') {
      const pointer = param['pointer'];
      const value = param['value'];
      if (typeof pointer !== 'string' || !AUDIO_SWITCHES.includes(pointer) || typeof value !== 'boolean') return false;
      await Runtime.ensureBackend();
      await Api.writeBool(pointer, value, (await Api.settings()).revision);
    } else if (action === 'set_translation_target') {
      const target = param['target'];
      if (typeof target !== 'string') return false;
      await Runtime.ensureBackend();
      const config = await Api.translationConfig();
      if (!config.writable || (target !== '' && !config.catalog.some((item: TranslationLanguage) => item.nativeName === target))) {
        return false;
      }
      if (target !== config.targetLanguage) await Api.saveTranslationTarget(target, config.revision);
    } else {
      return false;
    }
    return true;
  }
}
