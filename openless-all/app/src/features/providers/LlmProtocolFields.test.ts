import { protocolValidationError, showsFastMode, type ProtocolValues } from './llmProtocol';

function assert(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

const values: ProtocolValues = {
  'ark.request_format': '',
  'ark.messages_thinking': '',
  'ark.max_tokens': '',
  'ark.thinking_budget': '',
  'ark.service_tier': '',
};
assert(
  protocolValidationError(values, 'messages') === null,
  'Core-compatible defaults must be valid',
);
assert(
  protocolValidationError({ ...values, 'ark.request_format': 'invalid' }, 'messages') ===
    'llmRequestFormatInvalid',
  'Unknown formats must not silently fall back',
);
assert(
  protocolValidationError({ ...values, 'ark.service_tier': 'turbo' }, 'messages') ===
    'llmServiceTierInvalid',
  'Unknown Ark service tiers must be rejected',
);
assert(
  protocolValidationError({ ...values, 'ark.max_tokens': '0' }, 'messages') ===
    'llmTokenLimitInvalid',
  'Zero output tokens must be rejected',
);
assert(
  protocolValidationError(
    { ...values, 'ark.messages_thinking': 'budget', 'ark.max_tokens': '1024' },
    'messages',
  ) === 'llmThinkingBudgetInvalid',
  'Fixed thinking must leave room for output',
);
assert(
  protocolValidationError(
    {
      ...values,
      'ark.messages_thinking': 'budget',
      'ark.max_tokens': '4096',
      'ark.thinking_budget': '2048',
    },
    'messages',
  ) === null,
  'Valid fixed budget must be accepted',
);

for (const format of ['chat_completions', 'responses', 'messages']) {
  assert(showsFastMode('ark', format), `Ark Fast must remain selectable for ${format}`);
  assert(
    showsFastMode('openai', format) === (format !== 'messages'),
    `OpenAI Fast control must match the request format: ${format}`,
  );
  assert(!showsFastMode('openai-compatible', format), 'Compatible endpoints must not expose Fast');
}
