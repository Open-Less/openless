import type { Channel, ProviderDescriptor } from '../../api/providers';
import raw from '../../lib/ipc/mock-provider-descriptors.json';
import { approveBackup, backupChoices } from './channelFailoverPolicy';

function equal(actual: unknown, expected: unknown) {
  if (JSON.stringify(actual) !== JSON.stringify(expected))
    throw new Error(JSON.stringify({ actual, expected }));
}

const channel = (id: string, providerType: string, enabled = true): Channel => ({
  id,
  providerType,
  name: id,
  order: 0,
  lastTest: null,
  enabled,
});
const descriptors = (raw as ProviderDescriptor[]).filter((d) => d.kind === 'asr');
const list = [
  channel('first', 'whisper'),
  channel('two', 'whisper'),
  channel('three', 'groq'),
  channel('disabled', 'groq', false),
  channel('local', 'sherpa-onnx-local'),
];
const choices = (allowed: Channel[]) => backupChoices('asr', list, 'first', descriptors, allowed);
const selected = (allowed: Channel[]) =>
  choices(allowed)
    .filter((c) => c.approved)
    .map((c) => c.id);
equal(
  choices([]).map((c) => c.id),
  ['two', 'three'],
);
equal(selected([]), []);
equal(selected([list[2], list[1]]), ['two', 'three']);
equal(selected([channel('two', 'groq')]), []);
equal(backupChoices('asr', list, 'local', descriptors, list), []);
equal(backupChoices('asr', list, null, descriptors, list), []);
const approved = approveBackup([], list[1], true);
equal(approved, [{ id: 'two', providerType: 'whisper' }]);
equal(approveBackup(approved, list[1], false), []);
