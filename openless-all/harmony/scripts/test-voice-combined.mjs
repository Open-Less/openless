import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { runInNewContext } from 'node:vm';
import test from 'node:test';

const source = readFileSync(new URL('../entry/src/main/ets/inputmethod/VoiceClient.ets', import.meta.url), 'utf8');
const code = stripTypeScriptTypes(source.replace(/^import .*$/gm, '').replace(/^export /gm, ''));

for (const system of [true, false]) {
  for (const scenario of ['ok', 'empty polish', 'failed translation', 'timeout', 'revoke', 'cancel']) {
    test(`${system ? 'system' : 'native'}: ${scenario}`, async () => {
      const calls = [];
      let allowed = true;
      const nativeHost = { async invokeAsync(op, payload) {
        calls.push([op, JSON.parse(payload)]);
        const polished = scenario === 'empty polish' ? '' : '润色';
        if (op === 'repolish' || op === 'stop_dictation') {
          if (scenario === 'revoke') allowed = false;
          const value = system ? polished : { rawText: '原文', polishedText: polished };
          return JSON.stringify({ ok: true, value });
        }
        return JSON.stringify({ ok: true });
      } };
      const voice = runInNewContext(code + '\nnew VoiceClient()', {
        nativeHost, clearTimeout, setTimeout: fn => setTimeout(fn, 20)
      });
      voice.run = { allowed: () => allowed, session: system ? '' : 'id',
        systemSpeech: system ? { finish() {}, dispose() {} } : undefined,
        systemResult: Promise.resolve('原文'), startup: Promise.resolve(), delivery: Promise.resolve() };
      const pending = voice.stop('polish', 'formal', async (source, language) => {
        calls.push(['translate', source, language]);
        if (scenario === 'cancel') await voice.cancel();
        if (scenario === 'failed translation') throw Error('offline');
        if (scenario === 'timeout') return new Promise(() => {});
        return 'translated';
      }, 'en');
      if (scenario === 'revoke' || scenario === 'cancel') {
        await assert.rejects(pending, scenario === 'revoke' ? /不允许/ : /取消/);
      } else {
        const result = await pending;
        assert.equal(result.rawText, '原文');
        assert.equal(result.polishedText, scenario === 'ok' ? 'translated' : '');
        assert.equal(result.choiceFailed, scenario !== 'ok');
      }
      const expected = system ? [['repolish', { rawText: '原文', stylePackId: 'formal' }]] : [
        ['ime_recording_choice', { session: 'id', style: 'formal' }],
        ['stop_dictation', { session: 'id', streaming: false, translate: false }]
      ];
      if (!['empty polish', 'revoke'].includes(scenario)) expected.push(['translate', '润色', 'en']);
      assert.deepEqual(calls.filter(([op]) => op !== 'cancel_dictation'), expected);
    });
  }
}
