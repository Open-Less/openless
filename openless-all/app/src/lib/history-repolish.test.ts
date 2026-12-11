import {
  defaultPackId,
  packDisplayName,
  resolveRepolishRetryPackId,
  resolveRepolishRetryPackIdWithFallback,
} from './history-repolish';
import type { PolishMode, StylePack } from './types';

function assert(condition: boolean, message: string) {
  if (!condition) throw new Error(message);
}

function pack(
  id: string,
  enabled: boolean,
  kind: StylePack['kind'] = 'imported',
  baseMode: PolishMode = 'structured',
): StylePack {
  return {
    id,
    name: `包 ${id}`,
    description: '',
    version: '1.0.0',
    kind,
    baseMode,
    selectionPrompt: '',
    voiceEditPrompt: '',
    prompt: '',
    examples: [],
    tags: [],
    enabled,
    active: false,
  };
}

const allPacks: StylePack[] = [
  pack('builtin.structured', true),
  pack('custom-alive', true),
  pack('custom-disabled', false),
];

const modeLabel: Record<PolishMode, string> = {
  raw: 'Raw',
  light: 'Light polish',
  structured: 'Structured',
  formal: 'Formal',
};

assert(
  resolveRepolishRetryPackId({ stylePackId: 'custom-alive' }, allPacks) === 'custom-alive',
  'retry should use the original pack id when the pack still exists',
);

assert(
  resolveRepolishRetryPackId({ stylePackId: 'custom-disabled' }, allPacks) === 'custom-disabled',
  'retry should use the original pack id even when the pack is disabled',
);

assert(
  resolveRepolishRetryPackId({ stylePackId: 'builtin.structured' }, allPacks) ===
    'builtin.structured',
  'retry should use the builtin pack id as-is',
);

assert(
  resolveRepolishRetryPackId({ stylePackId: 'deleted-pack' }, allPacks) === undefined,
  'retry should fall back when the original pack was deleted',
);

assert(
  resolveRepolishRetryPackId({ stylePackId: null }, allPacks) === undefined,
  'retry should fall back when the record has no stylePackId',
);

assert(
  resolveRepolishRetryPackId({ stylePackId: 'custom-alive' }, null) === undefined,
  'retry should fall back while style packs are still loading',
);

assert(
  packDisplayName(
    { ...pack('builtin.light', true, 'builtin', 'light'), name: '轻度润色' },
    modeLabel,
  ) === 'Light polish',
  'builtin packs should display the i18n mode label',
);
assert(
  packDisplayName(pack('builtin.light', true, 'builtin', 'light'), modeLabel) ===
    '包 builtin.light',
  'user-renamed builtin packs retain their chosen name',
);
assert(
  packDisplayName(pack('custom-alive', true), modeLabel) === '包 custom-alive',
  'custom packs should display their own name',
);

assert(
  defaultPackId([pack('a', true), { ...pack('b', true), active: true }, pack('c', true)]) === 'b',
  'default should prefer the active pack',
);
assert(
  defaultPackId([pack('a', true), pack('b', true)]) === 'a',
  'default should fall back to the first pack when none is active',
);
assert(defaultPackId([]) === '', 'default should be empty for an empty list');

const enabledPacks: StylePack[] = [
  { ...pack('active-pack', true), active: true },
  pack('idle-pack', true),
];
assert(
  resolveRepolishRetryPackIdWithFallback(
    { stylePackId: 'custom-alive' },
    allPacks,
    enabledPacks,
  ) === 'custom-alive',
  'retry-with-fallback should keep the original pack when it still exists',
);
assert(
  resolveRepolishRetryPackIdWithFallback(
    { stylePackId: 'deleted-pack' },
    allPacks,
    enabledPacks,
  ) === 'active-pack',
  'retry-with-fallback should use the active pack when the original was deleted',
);
assert(
  resolveRepolishRetryPackIdWithFallback({ stylePackId: null }, allPacks, [
    pack('only-pack', true),
  ]) === 'only-pack',
  'retry-with-fallback should use the first enabled pack when none is active',
);
assert(
  resolveRepolishRetryPackIdWithFallback({ stylePackId: 'custom-alive' }, null, []) === undefined,
  'retry-with-fallback should stay undefined when no pack list is available',
);
