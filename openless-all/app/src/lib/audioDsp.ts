import type { AudioDspConfig } from './types';

// Match AudioProcessor::new and AudioDspConfig::normalized's effect precedence.
// Keep numeric bounds and processing-order validation in the core.
export function resolveAudioDspEffects(config: AudioDspConfig, playbackEchoEnabled = false) {
  const aecBlockedBy = config.androidAecEnabled ? 'systemAec'
    : config.androidNoiseSuppressionEnabled ? 'systemNoise'
    : playbackEchoEnabled ? 'playbackEcho' : null;
  const aecMode = aecBlockedBy ? 'off' : config.aecMode;
  const noiseBlockedBy = config.androidNoiseSuppressionEnabled ? 'systemNoise'
    : aecMode === 'model' ? 'modelAec' : null;
  return {
    aecBlockedBy,
    noiseBlockedBy,
    config: {
      ...config,
      aecMode,
      noiseReduction: noiseBlockedBy ? 'off' : config.noiseReduction,
      agcEnabled: !config.androidAgcEnabled && config.agcEnabled,
    } satisfies AudioDspConfig,
  };
}

export const defaultAudioDsp: AudioDspConfig = {
  aecMode: 'off',
  androidAecEnabled: false,
  androidNoiseSuppressionEnabled: false,
  androidAgcEnabled: false,
  noiseReduction: 'rnnoise',
  noiseStrength: 80,
  gainDb: 0,
  agcEnabled: true,
  agcTarget: 35,
  agcAttack: 50,
  agcDecay: 50,
  vadEnabled: false,
  vadThresholdDb: -50,
  dereverbLevel: 0,
  equalizerEnabled: false,
  equalizerPreampDb: 0,
  equalizerBandsDb: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
  processingOrder: [
    'acousticEchoCancellation',
    'noiseReduction',
    'dereverb',
    'equalizer',
    'amplifier',
    'agc',
    'vad',
  ],
};

// MicYou EqualizerPanel.vue, pinned upstream revision in micyou-upstream.json.
export const audioEqualizerPresets = {
  normal: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
  brightVocal: [-2, -1, 0, 1, 2, 3, 4, 4, 3, 2],
  deepVoice: [3, 4, 4, 3, 1, 0, -1, -2, -2, -1],
  podcast: [2, 3, 2, 0, -1, -1, 1, 2, 3, 2],
  vocalClarity: [-1, -1, 0, 1, 2, 3, 4, 3, 2, 1],
  warmVocal: [1, 2, 3, 2, 1, 0, -1, -1, 0, 1],
};

export const equalizerFrequencies = [
  '31 Hz',
  '63 Hz',
  '125 Hz',
  '250 Hz',
  '500 Hz',
  '1 kHz',
  '2 kHz',
  '4 kHz',
  '8 kHz',
  '16 kHz',
];
