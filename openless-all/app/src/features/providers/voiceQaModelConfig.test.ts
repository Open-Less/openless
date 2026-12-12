import {
  DEEPSEEK_SUITE_ASK_ID,
  FOLLOW_POLISH_OPTION_VALUE,
  filterSupportedAskChannels,
  formatAskChannelOptionLabel,
  fromAskModelOptionValue,
  parseAskModelConfig,
  serializeAskModelConfig,
  toAskModelOptionValue,
} from './voiceQaModelConfig';

const assert = (value: unknown, message: string) => {
  if (!value) throw new Error(message);
};

// 1. parseAskModelConfig handles null/empty/malformed/valid JSON
assert(parseAskModelConfig(null).providerId === '', 'null parses to empty providerId');
assert(parseAskModelConfig('').providerId === '', 'empty string parses to empty providerId');
assert(parseAskModelConfig('not-json').providerId === '', 'malformed JSON parses to empty providerId');
assert(
  parseAskModelConfig('{"providerId":"  openai-qa  "}').providerId === 'openai-qa',
  'valid JSON trims providerId',
);
assert(
  serializeAskModelConfig({ providerId: ' openai-qa ' }) === '{"providerId":"openai-qa"}',
  'serialize trims providerId',
);

// 2. Option value round-trip maps empty string <-> FOLLOW_POLISH_OPTION_VALUE
assert(toAskModelOptionValue('') === FOLLOW_POLISH_OPTION_VALUE, 'empty maps to follow polish');
assert(toAskModelOptionValue('   ') === FOLLOW_POLISH_OPTION_VALUE, 'blank maps to follow polish');
assert(
  toAskModelOptionValue(DEEPSEEK_SUITE_ASK_ID) === DEEPSEEK_SUITE_ASK_ID,
  'deepseek suite id preserved',
);
assert(fromAskModelOptionValue(FOLLOW_POLISH_OPTION_VALUE) === '', 'follow polish maps to empty');
assert(fromAskModelOptionValue('openai-qa') === 'openai-qa', 'channel id preserved');

// 3. filterSupportedAskChannels excludes unsupported OAuth/SIWC protocols and sorts by order
const filtered = filterSupportedAskChannels([
  { id: 'c2', name: 'Gemini', providerType: 'gemini', enabled: false, order: 2, lastTest: null },
  { id: 'codex', name: 'Codex', providerType: 'codex_oauth', enabled: true, order: 0, lastTest: null },
  { id: 'siwc', name: 'SIWC', providerType: 'chatgpt_siwc', enabled: true, order: 1, lastTest: null },
  { id: 'c1', name: 'OpenAI', providerType: 'openai', enabled: true, order: 1, lastTest: null },
]);
assert(
  filtered.length === 2 && filtered[0].id === 'c1' && filtered[1].id === 'c2',
  'unsupported OAuth/SIWC channels filtered and sorted by order',
);

// 4. formatAskChannelOptionLabel formats enabled/disabled channels and models clearly
assert(
  formatAskChannelOptionLabel({
    channel: { id: 'c1', name: '主问答', providerType: 'openai', enabled: true },
    providerLabel: 'OpenAI',
    modelId: 'gpt-4.1',
    zh: true,
  }) === '主问答 · gpt-4.1',
  'enabled channel with model formatted cleanly',
);
assert(
  formatAskChannelOptionLabel({
    channel: { id: 'c2', name: '', providerType: 'gemini', enabled: false },
    providerLabel: 'Gemini',
    modelId: 'gemini-2.5-pro',
    zh: true,
  }) === 'Gemini · gemini-2.5-pro（未用于润色）',
  'disabled channel in zh indicates polish off',
);
assert(
  formatAskChannelOptionLabel({
    channel: { id: 'c2', name: '', providerType: 'gemini', enabled: false },
    providerLabel: 'Gemini',
    modelId: '',
    zh: false,
  }) === 'Gemini (polish off)',
  'disabled channel in en indicates polish off',
);

console.log('voiceQaModelConfig.test.ts passed');
