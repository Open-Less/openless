import { presetsFor } from './channelCatalog';
import { filterOrcaRouterModels } from '../../lib/ipc/asr-credentials';

const coreAsr = presetsFor('asr', 'android', true, undefined, [
  {
    kind: 'asr',
    providerType: 'openai-compatible',
    labelKey: 'asrOpenAiCompatible',
    defaultEndpoint: null,
    defaultModel: null,
    authRequirement: 'endpoint_model_optional_api_key',
    validationProbe: 'asr_silence',
    staticModels: [],
    defaultRequestFormat: null,
    supportedRequestFormats: [],
  },
]);

if (coreAsr.length !== 1 || coreAsr[0].authRequirement !== 'endpoint_model_optional_api_key') {
  throw new Error(
    'Core provider descriptor must replace the browser fallback in the channel picker',
  );
}

const protocolCatalog = [
  { id: 'model/chat', supported_endpoint_types: ['openai'] },
  { id: 'model/responses', supported_endpoint_types: ['openai-response'] },
  { id: 'model/messages', supported_endpoint_types: ['anthropic'] },
  { id: 'model/all', supported_endpoint_types: ['openai', 'openai-response', 'anthropic'] },
  { id: 'model/unknown' },
];
for (const [format, expected] of [
  ['chat_completions', ['model/chat', 'model/all']],
  ['responses', ['model/responses', 'model/all']],
  ['messages', ['model/messages', 'model/all']],
] as const) {
  const actual = filterOrcaRouterModels(protocolCatalog, 'llm', format);
  if (actual.join(',') !== expected.join(',')) {
    throw new Error(`unexpected ${format} catalog: ${actual.join(',')}`);
  }
}

const asrCatalog = [
  {
    id: 'google/gemini-audio',
    supported_endpoint_types: ['openai'],
    architecture: { input_modalities: ['text', 'audio'] },
  },
  {
    id: 'google/gemini-text',
    supported_endpoint_types: ['openai'],
    architecture: { input_modalities: ['text'] },
  },
  { id: 'google/gemini-unknown', supported_endpoint_types: ['openai'] },
  {
    id: 'meta/audio',
    supported_endpoint_types: ['openai'],
    architecture: { input_modalities: ['audio'] },
  },
];
if (filterOrcaRouterModels(asrCatalog, 'asr').join(',') !== 'google/gemini-audio') {
  throw new Error('OrcaRouter ASR catalog must require declared Gemini audio input');
}
