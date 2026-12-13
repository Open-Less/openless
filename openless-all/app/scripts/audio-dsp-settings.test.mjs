import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { createInstance } from 'i18next';
import { I18nextProvider } from 'react-i18next';

process.env.TSX_TSCONFIG_PATH = fileURLToPath(new URL('../tsconfig.runtime.json', import.meta.url));
await import('tsx');
// The server render needs the viewport component, not its browser stylesheet.
const hooks = registerHooks({
  load(url, context, nextLoad) {
    if (url.endsWith('.css')) return { format: 'module', source: '', shortCircuit: true };
    return nextLoad(url, context);
  },
});
const { defaultAudioDsp, resolveAudioDspEffects } = await import('../src/lib/audioDsp.ts');
const { AudioDspSettings } = await import('../src/features/input/AudioDspSettings.tsx');
hooks.deregister();

const i18n = createInstance();
await i18n.init({ lng: 'en', resources: { en: { translation: {} } } });

function render(value = defaultAudioDsp, playbackEchoEnabled = false, softwareAecSupported = true) {
  return renderToStaticMarkup(createElement(I18nextProvider, {
    i18n,
    children: createElement(AudioDspSettings, {
      page: true, value, playbackEchoEnabled, softwareAecSupported, onChange: () => {},
    }),
  }));
}

test('settings follow the MicYou page order without changing the processing chain', () => {
  const html = render({ ...defaultAudioDsp, dereverbLevel: 50 });
  const labels = ['Input gain', 'Software echo cancellation', 'Noise reduction',
    'Noise reduction strength', 'Comb filter', 'Comb filter strength', 'Automatic gain',
    'Target level', 'Attack speed', 'Release speed', 'Speech gate', 'Equalizer', 'Processing order'];
  let previous = -1;
  for (const label of labels) {
    const index = html.indexOf(`>${label}<`);
    assert.ok(index > previous, `label missing or out of order: ${label}`);
    previous = index;
  }
  // Chain order is independent of the layout: AEC is before amplifier.
  assert.ok(html.indexOf('Move up Software echo cancellation') < html.indexOf('Move up Input gain'));
});

test('blocked controls show the owner and hide ineffective parameters', () => {
  const model = { ...defaultAudioDsp, aecMode: 'model' };
  const html = render(model);
  assert.match(html, /Model echo cancellation already suppresses noise/);
  assert.match(html, /<button[^>]*disabled=""[^>]*aria-label="Noise reduction"/);
  assert.doesNotMatch(html, /Noise reduction strength/);
  const system = render({ ...model, androidNoiseSuppressionEnabled: true, androidAgcEnabled: true });
  assert.match(system, /Turn off system noise suppression/);
  assert.match(system, /Turn off system automatic gain/);
  assert.doesNotMatch(system, /Noise reduction strength|Target level|Attack speed|Release speed/);
  assert.match(render(model, true), /Turn off playback echo cancellation/);
  assert.match(render(defaultAudioDsp, false, false), /does not provide a speaker reference/);
});

test('effect precedence matches the core, including Light AEC and legacy playback echo', () => {
  for (const androidAecEnabled of [false, true]) {
    for (const androidNoiseSuppressionEnabled of [false, true]) {
      for (const androidAgcEnabled of [false, true]) {
        for (const legacy of [false, true]) {
          for (const aecMode of ['off', 'light', 'model']) {
            const requested = {
              ...defaultAudioDsp, aecMode, androidAecEnabled, androidNoiseSuppressionEnabled, androidAgcEnabled,
            };
            const { config } = resolveAudioDspEffects(requested, legacy);
            const echoBlocked = androidAecEnabled || androidNoiseSuppressionEnabled || legacy;
            assert.equal(config.aecMode, echoBlocked ? 'off' : aecMode);
            assert.equal(config.noiseReduction,
              androidNoiseSuppressionEnabled || (!echoBlocked && aecMode === 'model') ? 'off' : 'rnnoise');
            assert.equal(config.agcEnabled, !androidAgcEnabled);
            assert.deepEqual(resolveAudioDspEffects(config, legacy).config, config);
          }
        }
      }
    }
  }
});
