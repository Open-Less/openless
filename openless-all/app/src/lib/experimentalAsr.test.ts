import {
  downloadPercent,
  isExperimentalAsrProvider,
  isRetiredMacAsrProvider,
  type ExperimentalAsrModelStatus,
} from './experimentalAsr';

function assert(condition: unknown, message = 'assertion failed'): asserts condition {
  if (!condition) throw new Error(message);
}

assert(!isRetiredMacAsrProvider('apple-speech'), 'Apple system speech must remain usable');
assert(!isExperimentalAsrProvider('apple-speech'), 'system speech is not a downloaded experiment');
assert(isRetiredMacAsrProvider('apple-whisper'), 'retired models stay retired');
assert(isExperimentalAsrProvider('experimental-textstream'));
assert(isExperimentalAsrProvider('experimental-sensevoice'));
assert(isExperimentalAsrProvider('experimental-embedding-gemma'));
assert(!isExperimentalAsrProvider('sherpa-onnx-local'), 'legacy models must stay separate');

const sample = { downloadedBytes: 0, totalBytes: 100 } as ExperimentalAsrModelStatus;
assert(downloadPercent({ ...sample, downloadedBytes: -5 }) === 0);
assert(downloadPercent({ ...sample, downloadedBytes: 1e9 }) === 100);
console.log('experimental ASR classification tests passed');
