import {
  availableServiceViews,
  isServiceViewInactive,
  resolveServiceView,
  searchSettingsSections,
  showsCursorContextControl,
  visibleAdvancedPages,
  visibleSettingsSections,
} from './navigation';

const assert = {
  deepEqual(actual: unknown, expected: unknown, message: string) {
    if (JSON.stringify(actual) !== JSON.stringify(expected)) throw new Error(message);
  },
  equal(actual: unknown, expected: unknown, message: string) {
    if (actual !== expected) throw new Error(message);
  },
};

const sections = [
  {
    id: 'general' as const,
    icon: 'mic',
    title: '录音与输入',
    description: '麦克风与手机输入',
    keywords: 'microphone remote PIN',
  },
  {
    id: 'services' as const,
    icon: 'cloud',
    title: 'AI 服务与模型',
    description: '配置识别和润色',
    keywords: 'API 本地模型 ASR LLM',
  },
];

assert.deepEqual(
  searchSettingsSections(sections, '  ＡＰＩ  ').map((item) => item.id),
  ['services'],
  'search normalizes width, case and surrounding whitespace',
);
assert.deepEqual(
  searchSettingsSections(sections, '润色').map((item) => item.id),
  ['services'],
  'search includes the explanation',
);
assert.deepEqual(
  searchSettingsSections(sections, '输入 PIN').map((item) => item.id),
  ['general'],
  'each search term must match within the same category',
);
assert.deepEqual(
  searchSettingsSections(sections, '麦克风 LLM'),
  [],
  'terms from different categories do not create a false result',
);
assert.deepEqual(searchSettingsSections(sections, '不存在'), [], 'unknown query has no results');
assert.deepEqual(
  searchSettingsSections(sections, '  '),
  sections,
  'clearing a query restores all categories',
);

assert.equal(
  visibleSettingsSections(false).some((item) => item.id === 'shortcuts'),
  false,
  'mobile cannot reach desktop-only shortcuts',
);
assert.equal(
  visibleSettingsSections(true).some((item) => item.id === 'shortcuts'),
  true,
  'desktop retains shortcuts',
);
assert.equal(
  visibleSettingsSections(false, 'android').some((item) => item.id === 'inputMethod'),
  true,
  'Android exposes input method settings',
);
assert.equal(
  visibleSettingsSections(true, 'desktop').some((item) => item.id === 'inputMethod'),
  false,
  'desktop hides Android input method settings',
);
assert.equal(
  visibleSettingsSections(false, 'harmony').some((item) => item.id === 'inputMethod'),
  false,
  'Harmony does not add Android input-method navigation',
);

assert.equal(showsCursorContextControl('mobile', 'mac'), false, 'generic mobile has no cursor reader');
assert.equal(showsCursorContextControl('desktop', 'mac'), true, 'macOS keeps cursor context');
assert.equal(showsCursorContextControl('desktop', 'win'), true, 'Windows keeps cursor context');
assert.equal(showsCursorContextControl('android', 'android'), true, 'Android keeps cursor context');
assert.equal(showsCursorContextControl('harmony', 'harmony'), false, 'Harmony has no cursor reader');

assert.equal(
  visibleAdvancedPages('desktop', 'mac', true).some(({ id }) => id === 'dictationReferences'),
  true,
  'attachments available when desktop host reports support',
);
assert.equal(
  visibleAdvancedPages('desktop', 'mac', false).some(({ id }) => id === 'dictationReferences'),
  false,
  'attachments hidden without host support',
);
assert.equal(
  visibleAdvancedPages('desktop', 'win').some((item) => item.id === 'liveInput'),
  true,
  'Windows retains liveInput page',
);
assert.equal(
  visibleAdvancedPages('desktop', 'mac').some((item) => item.id === 'liveInput'),
  false,
  'macOS omits Windows liveInput page',
);

const serviceViews = availableServiceViews(true);
assert.equal(resolveServiceView('llm', serviceViews, true), 'omni', 'multimodal leaves llm');
assert.equal(resolveServiceView('omni', serviceViews, false), 'llm', 'traditional leaves omni');
assert.equal(resolveServiceView('models', serviceViews, true), 'omni', 'multimodal leaves models');
assert.equal(resolveServiceView('models', serviceViews, false), 'models', 'traditional keeps models');
assert.equal(resolveServiceView('connections', serviceViews, true), 'connections', 'connections stays reachable');
assert.equal(isServiceViewInactive('models', false, 'mac'), true, 'Mac legacy entry is disabled');
assert.equal(
  resolveServiceView('models', availableServiceViews(false, 'mac'), false, 'mac'),
  'llm',
  'retired Mac models entry falls back to llm',
);

const phoneViews = availableServiceViews(false);
assert.equal(phoneViews.includes('models'), false, 'mobile omits local models');
assert.equal(resolveServiceView('models', phoneViews, false), 'llm', 'unavailable view falls back to llm');
assert.equal(resolveServiceView('models', phoneViews, true), 'omni', 'unavailable view falls back to omni');

assert.equal(
  resolveServiceView('models', serviceViews, true, 'win', true),
  'models',
  'voice activation can prepare models on Windows',
);
assert.equal(
  isServiceViewInactive('models', true, 'win', true),
  false,
  'Windows models active during voice activation',
);
assert.equal(
  isServiceViewInactive('models', true, 'mac', true),
  true,
  'voice activation does not unlock models on non-Windows platforms',
);
console.log('settings navigation tests passed');
