import { LOCAL_ASR_KEEP_LOADED_OPTIONS, isLocalAsrModelSupportedOnOs } from './localAsr';

function assertEqual(actual: boolean, expected: boolean, name: string) {
  if (actual !== expected) {
    throw new Error(`${name}: expected ${expected}, got ${actual}`);
  }
}

const qwen = { runtime: 'generic', family: 'qwen3' } as const;
const whisper = { runtime: 'generic', family: 'whisper' } as const;
const foundry = { runtime: 'foundry', family: 'whisper' } as const;
const sherpa = { runtime: 'sherpa_onnx', family: 'qwen3_asr' } as const;
for (const os of ['android', 'harmony'] as const) {
  for (const model of [qwen, whisper, foundry])
    assertEqual(isLocalAsrModelSupportedOnOs(model, os), false, model.runtime);
  assertEqual(isLocalAsrModelSupportedOnOs(sherpa, os), os === 'android', 'Android Sherpa');
}

const keepLoadedSeconds = LOCAL_ASR_KEEP_LOADED_OPTIONS.map((option) => option.seconds);
if (JSON.stringify(keepLoadedSeconds) !== JSON.stringify([0, 60, 300, 1800, 86400])) {
  throw new Error(`unexpected keep-loaded options: ${keepLoadedSeconds.join(', ')}`);
}
