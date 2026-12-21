import { createInstance } from 'i18next';
import { providerValidationCopy } from './providerValidation';
import zhCN from '../../../../shared/locales/zh-CN.json' with { type: 'json' };
import zhTW from '../../../../shared/locales/zh-TW.json' with { type: 'json' };
import en from '../../../../shared/locales/en.json' with { type: 'json' };
import ja from '../../../../shared/locales/ja.json' with { type: 'json' };
import ko from '../../../../shared/locales/ko.json' with { type: 'json' };
import es from '../../../../shared/locales/es.json' with { type: 'json' };
import fr from '../../../../shared/locales/fr.json' with { type: 'json' };
import de from '../../../../shared/locales/de.json' with { type: 'json' };

const realtime = providerValidationCopy('omni', 'openai-realtime');
for (const provider of ['dashscope-realtime', 'dashscope-realtime-legacy']) {
  if (JSON.stringify(providerValidationCopy('omni', provider)) !== JSON.stringify(realtime))
    throw new Error('All Realtime profiles must describe a socket/session configuration check');
}
if (
  realtime.hintKey !== 'settings.channels.validationHintRealtime' ||
  realtime.successKey !== 'settings.providers.validateSuccessRealtime'
)
  throw new Error('Realtime validation must not claim a generated text or audio test');
const textOmni = providerValidationCopy('omni', 'openai');
if (
  textOmni.hintKey !== 'settings.channels.validationHintOmni' ||
  textOmni.successKey !== 'settings.providers.validateSuccessOmni'
)
  throw new Error('Existing OpenAI Chat validation must keep its text-only description');
if (
  providerValidationCopy('omni', 'gemini', true).successKey !==
  'settings.providers.validateSuccessAudio'
)
  throw new Error('Gemini transcription audio checks must preserve their audio test description');
if (providerValidationCopy('llm', 'openai').successKey !== 'settings.providers.validateSuccess')
  throw new Error('Traditional text-provider checks must remain unchanged');

for (const [locale, translation] of Object.entries({
  'zh-CN': zhCN,
  'zh-TW': zhTW,
  en,
  ja,
  ko,
  es,
  fr,
  de,
})) {
  const instance = createInstance();
  await instance.init({
    lng: locale,
    fallbackLng: false,
    resources: { [locale]: { translation } },
  });
  for (const key of [
    realtime.hintKey,
    realtime.successKey,
    'settings.providers.openaiRealtimeOmniNotice',
    'settings.providers.presets.omniOpenaiRealtime',
  ]) {
    if (!instance.exists(key) || !instance.t(key).trim())
      throw new Error(`${locale}: native Realtime configuration copy is missing: ${key}`);
  }
}
console.log(
  'Realtime handshake copy and all eight locales distinguish it from generated validation',
);
