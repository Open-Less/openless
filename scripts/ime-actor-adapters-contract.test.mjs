import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const root = new URL('../', import.meta.url);
const read = p => readFileSync(new URL(p, root), 'utf8');

test('phase fifteen providers stay native-only and handwriting uses staged native Canvas', () => {
  const web=read('openless-all/harmony/entry/src/main/ets/HarmonyApi.ets');
  const sync=web.slice(web.indexOf('  invoke(command:'),web.indexOf('  private microphoneStatus'));
  const asyncRoute=web.slice(web.indexOf('  async invokeAsync('));
  assert.match(sync,/command === 'ime_translate'/);assert.match(sync,/Native-only IME operation/);
  assert.match(asyncRoute,/command === 'ime_translate'/);assert.match(asyncRoute,/Native-only IME operation/);
  assert.ok(read('openless-all/android/scripts/copy-android-scaffolding.mjs').includes("'ImeHandwritingView.kt'"));
  assert.match(read('openless-all/android/kotlin/ImeHandwritingView.kt'),/override fun onDraw\(canvas:Canvas\)/);
  const panel=read('openless-all/harmony/entry/src/main/ets/pages/InputMethodPanel.ets');
  assert.match(panel,/Canvas\(this\.handwritingContext\(\)\)/);
  assert.match(panel,/private handwritingContext\(\)[^{]+\{[^}]*this\.inkContext = new CanvasRenderingContext2D[^}]*return this\.inkContext/);
  const core=read('openless-all/app/crates/openless-core/src/ime_live_host.rs');assert.ok(core.includes('bridge::Command::ClaimTranslation'));
});

test('Android Kotlin declarations exactly match isolated Rust JNI symbols', () => {
  const declarations = read('openless-all/android/kotlin/OpenLessNative.kt');
  const rust = read('openless-all/android/rust/src/ime_actor.rs');
  for (const name of ['Create', 'DispatchJson', 'Destroy']) {
    assert.match(declarations, new RegExp(`@JvmStatic external fun nativeImeActor${name}\\(`));
    assert.ok(rust.includes(`Java_com_openless_app_OpenLessNative_nativeImeActor${name}`));
  }
  const factory = read('openless-all/android/kotlin/ImeActorNativeBridge.kt');
  assert.match(factory, /enabled: Boolean = false/);
  assert.ok(factory.includes('JSONObject'));
  assert.ok(factory.includes('ime_actor_destroy_rejected'));
  const controller = read('openless-all/android/kotlin/ImeActorBridge.kt');
  assert.match(controller, /Semaphore\(32\)/);
  assert.match(controller, /LinkedBlockingQueue<Runnable>\(33\)/);
  assert.ok(controller.includes('transportFactory()'));
  const staging = read('openless-all/android/scripts/copy-android-scaffolding.mjs');
  assert.ok(staging.includes("'ImeActorBridge.kt'"));
  assert.ok(staging.includes("'ImeActorNativeBridge.kt'"));
});

test('Harmony N-API exports, typings, ArkTS adapter and Rust ABI agree', () => {
  const napi = read('openless-all/harmony/entry/src/main/cpp/ime_actor_napi.cpp');
  const rust = read('openless-all/harmony/rust/src/ime_actor.rs');
  const types = read('openless-all/harmony/entry/src/main/cpp/types/libopenless_harmony/index.d.ts');
  const facade = read('openless-all/harmony/entry/src/main/ets/imeactor/ImeActorBridge.ets');
  for (const [js, abi] of [['Create','create'], ['DispatchJson','dispatch_json'], ['Destroy','destroy']]) {
    assert.ok(napi.includes(`"imeActor${js}"`));
    assert.ok(types.includes(`imeActor${js}:`));
    assert.ok(facade.includes(`nativeHost.imeActor${js}(`));
    assert.ok(napi.includes(`openless_ime_actor_${abi}`));
    assert.ok(rust.includes(`fn openless_ime_actor_${abi}`));
  }
  assert.ok(read('openless-all/harmony/entry/src/main/cpp/CMakeLists.txt').includes('bridge.cpp ime_actor_napi.cpp'));
  assert.ok(read('openless-all/harmony/entry/src/main/cpp/bridge.cpp').includes('RegisterImeActors(env, exports)'));
  assert.match(facade, /enabled: boolean = false/);
  assert.ok(napi.includes('openless_free(response)'));
  assert.ok(napi.includes('napi_create_async_work'));
  assert.ok(napi.includes('pending_destroy'));
});

test('backend parity adapters remain unexported to UI and are staged for Android', () => {
  const staging = read('openless-all/android/scripts/copy-android-scaffolding.mjs');
  for (const file of ['ImeBackendExecutor.kt', 'ImeBackendAsrRelay.kt', 'ImeInputConnectionAdapter.kt']) {
    assert.ok(staging.includes(`'${file}'`));
  }
  const napi = read('openless-all/harmony/entry/src/main/cpp/ime_actor_napi.cpp');
  assert.doesNotMatch(napi, /"(?:executeWrite|commitText|setComposingText|deleteSurroundingText)"/);
  const kotlin = read('openless-all/android/kotlin/ImeBackendExecutor.kt');
  const arkts = read('openless-all/harmony/entry/src/main/ets/imeactor/ImeBackendExecutor.ts');
  assert.ok(kotlin.includes('enabled: Boolean = false'));
  assert.ok(arkts.includes('enabled: boolean = false'));
  assert.doesNotMatch(read('openless-all/android/kotlin/ImeActorNativeBridge.kt'), /ImeBackendExecutor/);
  assert.doesNotMatch(read('openless-all/harmony/entry/src/main/ets/imeactor/ImeActorBridge.ets'), /ImeBackendExecutor/);
});

test('live frontend routes remain opt-in, revision-bound, and use private native mailbox', () => {
  const service = read('openless-all/android/kotlin/OpenLessImeService.kt');
  assert.ok(service.includes('getBoolean("ime_actor_enabled", false)'));
  assert.ok(service.includes('startLiveImeIfAllowed'));
  assert.ok(service.includes('liveHandoff()'));
  const android = read('openless-all/android/kotlin/AndroidImeLivePort.kt');
  assert.ok(android.includes('ImeBackendExecutor'));
  assert.ok(android.includes('getExtractedText'));
  assert.ok(android.includes('claim?.invoke(before)'));
  const harmony = read('openless-all/harmony/entry/src/main/ets/inputmethod/InputSession.ets');
  assert.ok(harmony.includes("settings.get('actorEnabled', false)"));
  assert.ok(harmony.includes('selectActorCandidate(row:LiveRow)'));
  const panel = read('openless-all/harmony/entry/src/main/ets/pages/InputMethodPanel.ets');
  assert.ok(panel.includes('row.revision'));
  assert.doesNotMatch(panel, /instance\.animation\(/);
  const port = read('openless-all/harmony/entry/src/main/ets/imeactor/HarmonyImeLivePort.ets');
  assert.ok(port.includes('insertTextSync'));
  assert.ok(port.includes('this.claim(before)'));
  assert.doesNotMatch(port, /constructor\(private /);
  const cpp = read('openless-all/harmony/entry/src/main/cpp/ime_actor_napi.cpp');
  assert.ok(cpp.includes('openless_ime_actor_live_call'));
  assert.ok(read('openless-all/android/rust/src/ime_actor.rs').includes('nativeImeActorLiveCall'));
});

test('grey-rollout factory is not imported into legacy IME/gesture paths', () => {
  for (const path of [
    'openless-all/harmony/entry/src/main/ets/inputmethod/OpenLessInputMethod.ets',
    'openless-all/harmony/entry/src/main/ets/inputmethod/PanelLayout.ets',
  ]) assert.doesNotMatch(read(path), /ImeActorBridge|ImeActorController|imeActorDispatchJson/);
});
