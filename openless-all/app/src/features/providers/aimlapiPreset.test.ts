import type { OS } from '../../runtime/environment';
import type { ProviderDescriptor } from '../../lib/ipc/index';
import generated from '../../lib/ipc/provider-descriptors.generated.json';
import mockDescriptors from '../../lib/ipc/mock-provider-descriptors.json';
import { de } from '../../i18n/de';
import { en } from '../../i18n/en';
import { es } from '../../i18n/es';
import { fr } from '../../i18n/fr';
import { ja } from '../../i18n/ja';
import { ko } from '../../i18n/ko';
import { zhCN } from '../../i18n/zh-CN';
import { zhTW } from '../../i18n/zh-TW';
import { presetsFor } from './channelCatalog';
import { LLM_LABELS } from './labels';

const AIMLAPI_ENDPOINT = 'https://api.aimlapi.com/v1';

if (!LLM_LABELS.some((label) => label.id === 'aimlapi' && label.nameKey === 'aimlapi')) {
  throw new Error('AI/ML API must be listed as an LLM provider label');
}

for (const [locale, messages] of Object.entries({ de, en, es, fr, ja, ko, zhCN, zhTW })) {
  if (messages.settings.providers.presets.aimlapi !== 'AI/ML API') {
    throw new Error(`${locale} must label the aimlapi preset as "AI/ML API"`);
  }
}

const generatedEntry = generated.llm.find((entry) => entry.providerType === 'aimlapi');
const mockEntry = mockDescriptors.find(
  (entry) => entry.kind === 'llm' && entry.providerType === 'aimlapi',
);
for (const [source, entry] of [
  ['generated', generatedEntry],
  ['mock', mockEntry],
] as const) {
  if (!entry) throw new Error(`${source} descriptors must contain the aimlapi LLM preset`);
  if (entry.defaultEndpoint !== AIMLAPI_ENDPOINT) {
    throw new Error(`${source} aimlapi endpoint must be exactly ${AIMLAPI_ENDPOINT}`);
  }
  if (new URL(entry.defaultEndpoint).hostname !== 'api.aimlapi.com') {
    throw new Error(`${source} aimlapi endpoint must target api.aimlapi.com only`);
  }
  if (entry.defaultModel !== 'openai/gpt-4.1-mini') {
    throw new Error(`${source} aimlapi default model changed unexpectedly`);
  }
  if (entry.authRequirement !== 'api_key_unless_custom_endpoint') {
    throw new Error(`${source} aimlapi preset must require an API key`);
  }
}

const preset = presetsFor(
  'llm',
  'linux' as OS,
  true,
  undefined,
  mockDescriptors as unknown as ProviderDescriptor[],
).find((option) => option.id === 'aimlapi');
if (!preset || preset.defaultEndpoint !== AIMLAPI_ENDPOINT || preset.nameKey !== 'aimlapi') {
  throw new Error('the LLM preset picker must offer AI/ML API with its fixed endpoint');
}

const defaultLlm = generated.llm[0]?.providerType;
if (defaultLlm !== 'ark') {
  throw new Error('adding AI/ML API must not change the first (default) LLM preset');
}

console.log('AI/ML API LLM preset: label, locales, descriptors and endpoint passed');
