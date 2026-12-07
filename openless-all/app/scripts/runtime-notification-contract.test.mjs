import assert from 'node:assert/strict';
import { mergeRuntimeServiceDebugManifest } from '../../android/scripts/copy-android-scaffolding.mjs';

for (const application of [
  '',
  '<application />',
  '<application><activity android:name=".MainActivity" /></application>',
]) {
  const manifest = `<manifest xmlns:android="http://schemas.android.com/apk/res/android">\n${application}\n</manifest>`;
  for (const source of [manifest, manifest.replace(/\n/g, '\r\n')]) {
    const merged = mergeRuntimeServiceDebugManifest(source);
    assert(merged.changed);
    assert.match(merged.content, /android:name="com\.openless\.app\.OpenLessRuntimeService"/);
    assert.match(merged.content, /android:foregroundServiceType="specialUse"/);
    for (const permission of [
      'FOREGROUND_SERVICE',
      'FOREGROUND_SERVICE_SPECIAL_USE',
      'POST_NOTIFICATIONS',
    ]) {
      assert(merged.content.includes(`android.permission.${permission}"`));
    }
    assert.doesNotMatch(
      merged.content,
      /OpenLessApplication|OpenLessOverlayService|OpenLessImeService/,
    );
    assert.equal(mergeRuntimeServiceDebugManifest(merged.content).changed, false);
    assert.equal(mergeRuntimeServiceDebugManifest(merged.content).content, merged.content);
  }
}
console.log('Runtime notification contracts and isolated Android instrumentation manifest passed');
