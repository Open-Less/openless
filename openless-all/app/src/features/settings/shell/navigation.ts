import type { OS } from '../../../runtime/environment';
import type { PlatformKind } from '../../../api/contracts';

export type SettingsSectionId =
  | 'general'
  | 'inputMethod'
  | 'shortcuts'
  | 'appearance'
  | 'services'
  | 'cloudServices'
  | 'privacy'
  | 'advanced'
  | 'about';

export const ADVANCED_PAGES = [
  { id: 'localModels', icon: 'mic', titleKey: 'experimentalAsr.title', beta: true },
  { id: 'intentRouting', icon: 'sparkle', titleKey: 'askEntrySettings.routing', beta: true },
  {
    id: 'cursorContext',
    icon: 'search',
    titleKey: 'settings.advancedPages.cursorContextTitle',
    beta: true,
  },
  {
    id: 'dictationReferences',
    icon: 'paperclip',
    titleKey: 'settings.advancedPages.dictationReferencesTitle',
    beta: true,
  },
  {
    id: 'voiceEnhancement',
    icon: 'mic',
    titleKey: 'settings.advancedPages.voiceEnhancementTitle',
    beta: true,
  },
  {
    id: 'liveInput',
    icon: 'keyboard',
    titleKey: 'settings.advancedPages.liveInputTitle',
    beta: true,
  },
  {
    id: 'polishStrategy',
    icon: 'pencil',
    titleKey: 'settings.advancedPages.polishStrategyTitle',
    beta: true,
  },
  { id: 'webSearch', icon: 'search', titleKey: 'settings.advancedPages.webSearchTitle' },
  {
    id: 'startupDiagnostics',
    icon: 'bolt',
    titleKey: 'settings.advancedPages.startupDiagnosticsTitle',
  },
  { id: 'customSyncServer', icon: 'cloud', titleKey: 'cloudSyncE2ee.customServerTitle' },
  { id: 'debug', icon: 'bolt', titleKey: 'settings.debug.title' },
] as const;

export type AdvancedPage = (typeof ADVANCED_PAGES)[number];
export type AdvancedPageId = AdvancedPage['id'];

export function advancedPageDescriptionKey(page: AdvancedPageId): string | undefined {
  if (page === 'dictationReferences') return undefined;
  return page === 'intentRouting' ? 'askEntrySettings.routingHint' : `modal.advancedPages.${page}`;
}

export const GENERAL_PAGES = [
  {
    id: 'recording',
    icon: 'mic',
    titleKey: 'settings.generalPages.recordingTitle',
    descriptionKey: 'settings.generalPages.recordingDesc',
  },
  {
    id: 'textInput',
    icon: 'pencil',
    titleKey: 'settings.generalPages.textInputTitle',
    descriptionKey: 'settings.generalPages.textInputDesc',
  },
] as const;

export type GeneralPage = (typeof GENERAL_PAGES)[number];
export type GeneralPageId = GeneralPage['id'];

export function visibleGeneralPages(
  platform: PlatformKind | undefined,
  _os?: OS,
  _native = false,
): GeneralPage[] {
  return GENERAL_PAGES.filter((page) => page.id === 'recording' || platform === 'android');
}

export function visibleAdvancedPages(
  platform: PlatformKind | undefined,
  _os: OS,
  _dictationReferencesSupported = false,
): AdvancedPage[] {
  return ADVANCED_PAGES.filter((page) => {
    if (['localModels', 'intentRouting', 'liveInput', 'dictationReferences'].includes(page.id))
      return false;
    if (page.id === 'debug') return platform === 'android' || platform === 'harmony';
    return true;
  });
}

export function showsCursorContextControl(platform: PlatformKind | undefined, os: OS): boolean {
  return platform === 'android' || os === 'android';
}

export interface SettingsNavigationItem {
  id: SettingsSectionId;
  icon: string;
}

export const SETTINGS_SECTIONS: SettingsNavigationItem[] = [
  { id: 'general', icon: 'mic' },
  { id: 'inputMethod', icon: 'keyboard' },
  { id: 'services', icon: 'sparkle' },
  { id: 'cloudServices', icon: 'cloud' },
  { id: 'appearance', icon: 'settings' },
  { id: 'privacy', icon: 'shield' },
  { id: 'advanced', icon: 'flask' },
  { id: 'about', icon: 'info' },
];

export function visibleSettingsSections(
  _supportsDesktopHotkey: boolean,
  platform?: PlatformKind,
): SettingsNavigationItem[] {
  return SETTINGS_SECTIONS.filter((item) => {
    if (item.id === 'inputMethod') return platform === 'android';
    return true;
  });
}

export interface SearchableSettingsSection extends SettingsNavigationItem {
  title: string;
  description: string;
  keywords: string;
}

export interface SearchableSettingsTarget {
  key: string;
  section: SettingsSectionId;
  generalPage?: GeneralPageId;
  advancedPage?: AdvancedPageId;
  serviceView?: ServiceViewId;
  icon: string;
  title: string;
  parentTitle?: string;
  description: string;
  keywords: string;
}

export const SETTINGS_SUBPAGE_KEYWORDS: Record<string, string> = {
  'general:recording': 'microphone audio mute cue recording hotkey 麦克风 录音 静音 提示音',
  'general:translation': 'shift translate translation language 翻译 快捷键',
  'general:askEntry': 'ask anything fn entry 随处提问 入口',
  'general:askHistory': 'ask history 提问历史',
  'general:capsule': 'capsule floating bar display 胶囊 悬浮窗 显示',
  'general:textInput': 'paste clipboard typing insert 文本输入 粘贴 上屏',
  'general:phone': 'phone remote input lan qr 手机 远程输入 局域网',
  'services:llm': 'llm polish model api key openai deepseek claude gemini 语言模型 润色 渠道',
  'services:asr': 'asr speech recognition whisper qwen groq 语音识别 转写 渠道',
  'services:omni': 'omni multimodal audio llm 多模态 端到端',
  'services:models': 'local models offline download 本地模型 离线下载',
  'services:connections': 'network proxy timeout base url 网络 代理 连接',
  'advanced:localModels':
    'local speech model sherpa onnx textstream sensevoice gemma 本地语音模型 本地模型 支持库 离线',
  'advanced:intentRouting': 'intent routing ask 意图路由',
  'advanced:cursorContext':
    'cursor context vocabulary learning expression 光标上下文 词汇学习 表达学习 术语',
  'advanced:dictationReferences': 'copied materials clipboard image 复制素材 剪贴板 图片',
  'advanced:voiceEnhancement': 'voice enhancement dsp noise echo 语音增强 降噪 回声消除',
  'advanced:liveInput': 'live input 边说边输 实时输入',
  'advanced:polishStrategy': 'polish strategy prompt 润色策略',
  'advanced:webSearch': 'web search 联网搜索 搜索',
  'advanced:startupDiagnostics': 'startup diagnostics latency 启动诊断',
  'advanced:customSyncServer': 'custom sync server cloud e2ee 自定义同步服务器 云同步',
  'advanced:debug': 'debug error log audio export 调试 错误日志 导出',
};

export const ABOUT_LINK_KEYWORDS =
  'website docs documentation source github feedback issues qq community credits rare ui kubai 官网 文档 源码仓库 反馈渠道 社区 QQ 群 组件来源 开源';

export function searchSettingsSections<T extends SearchableSettingsSection>(
  sections: T[],
  query: string,
): T[] {
  const normalize = (text: string) => text.normalize('NFKC').toLocaleLowerCase();
  const terms = normalize(query).trim().split(/\s+/).filter(Boolean);
  return sections.filter((item) => {
    const text = normalize(`${item.title} ${item.description} ${item.keywords}`);
    return terms.every((term) => text.includes(term));
  });
}

export function searchSettingsTargets(
  targets: SearchableSettingsTarget[],
  query: string,
): SearchableSettingsTarget[] {
  const normalize = (text: string) => text.normalize('NFKC').toLocaleLowerCase();
  const normalizedQuery = normalize(query).trim();
  const terms = normalizedQuery.split(/\s+/).filter(Boolean);
  if (terms.length === 0) return [];
  const scored: Array<{ target: SearchableSettingsTarget; score: number }> = [];
  for (const target of targets) {
    const title = normalize(target.title);
    const parent = normalize(target.parentTitle ?? '');
    const description = normalize(target.description);
    const keywords = normalize(target.keywords);
    const haystack = `${title} ${parent} ${description} ${keywords}`;
    if (!terms.every((term) => haystack.includes(term))) continue;
    let score = 0;
    if (title === normalizedQuery) score += 100;
    else if (title.startsWith(normalizedQuery)) score += 60;
    else if (terms.every((term) => title.includes(term))) score += 40;
    else if (terms.every((term) => `${title} ${parent}`.includes(term))) score += 25;
    if (target.parentTitle) score += 5;
    scored.push({ target, score });
  }
  return scored.sort((a, b) => b.score - a.score).map((entry) => entry.target);
}

export type ServiceViewId = 'llm' | 'asr' | 'omni' | 'models' | 'connections';

export function availableServiceViews(localModels: boolean): ServiceViewId[] {
  return ['llm', 'asr', 'omni', ...(localModels ? (['models'] as const) : []), 'connections'];
}

export function isServiceViewInactive(view: ServiceViewId, multimodal: boolean): boolean {
  return multimodal ? view !== 'omni' && view !== 'connections' : view === 'omni';
}

export function resolveServiceView(
  requested: ServiceViewId,
  available: ServiceViewId[],
  multimodal: boolean,
): ServiceViewId {
  const enabled = available.filter((view) => !isServiceViewInactive(view, multimodal));
  return enabled.includes(requested) ? requested : enabled[0];
}
