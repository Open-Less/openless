import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const read=p=>readFileSync(new URL('../'+p,import.meta.url),'utf8');
test('AI provider is native-only on Harmony and requires Core-issued claim, not arbitrary text',()=>{
  const api=read('openless-all/harmony/entry/src/main/ets/HarmonyApi.ets');
  assert.equal((api.match(/command === 'ime_ai'/g)||[]).length,2);
  for(const p of ['openless-all/android/rust/src/lib.rs','openless-all/harmony/rust/src/lib.rs'])assert.match(read(p),/native_ai_work/);
  const work=read('openless-all/app/crates/openless-core/src/ime_live_host.rs');
  assert.match(work,/Command::ClaimAi/);assert.match(work,/Event::AiWork/);
  const policy=read('openless-all/app/crates/openless-core/src/ime_pro.rs');
  assert.match(policy,/ai_panel: false/);assert.match(policy,/clipboard_auto: false/);
});
test('Harmony fail-closes BASIC/unknown security mode and revokes experimental owner on change',()=>{
  const session=read('openless-all/harmony/entry/src/main/ets/inputmethod/InputSession.ets');
  assert.match(session,/getSecurityMode\(\)!==inputMethodEngine.SecurityMode.FULL/);
  assert.match(session,/privacyRestricted\(\)\)\{this.stopLive\(\);this.cancelVoice\(\);\}/);
  const ability=read('openless-all/harmony/entry/src/main/ets/inputmethod/OpenLessInputMethod.ets');
  assert.match(ability,/on\('securityModeChange'/);assert.match(ability,/off\('securityModeChange'/);
});
test('Automatic recommendation sources are local history, not unattended OS pasteboard reads',()=>{
  const android=read('openless-all/android/kotlin/OpenLessImeService.kt');
  const source=android.slice(android.indexOf('clipboardHistory ='),android.indexOf('clipboardHistory =')+700);
  assert.match(source,/OpenLessClipboardHistory.load/);assert.doesNotMatch(source,/primaryClip/);
  const harmony=read('openless-all/harmony/entry/src/main/ets/inputmethod/InputSession.ets');
  assert.match(harmony,/LiveHistory\[\]=>\{const now=Date.now\(\);return \(this.clipboard\?\.list\(\)/);
  const core=read('openless-all/app/crates/openless-core/src/ime_host_bridge/twenty.rs');
  assert.match(core,/self\.clipboard_gate\(host\)/);assert.match(core,/clipboard_auto/);assert.match(core,/eligibility\.add/);
});
