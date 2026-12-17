import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const manifest = readFileSync(
  new URL('../../android/app/src/main/AndroidManifest.xml', import.meta.url),
  'utf8',
);
const overlayManifest = readFileSync(
  new URL('../../android/scripts/merge-android-overlay-manifest.mjs', import.meta.url),
  'utf8',
);
const scaffolding = readFileSync(
  new URL('../../android/scripts/copy-android-scaffolding.mjs', import.meta.url),
  'utf8',
);
const service = readFileSync(
  new URL('../../android/kotlin/OpenLessSelectToSpeakService.kt', import.meta.url),
  'utf8',
);
const baseService = readFileSync(
  new URL('../../android/kotlin/OpenLessAccessibilityService.kt', import.meta.url),
  'utf8',
);
const nativeJni = readFileSync(
  new URL('../../app/src-tauri/src/android/jni.rs', import.meta.url),
  'utf8',
);

const compatibilityClass = 'com.google.android.accessibility.selecttospeak.SelectToSpeakService';
const escapedCompatibilityClass = compatibilityClass.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

assert.match(manifest, new RegExp(`android:name="${escapedCompatibilityClass}"`));
assert.doesNotMatch(manifest, /android:name="\.OpenLessAccessibilityService"/);
assert.match(overlayManifest, new RegExp(`android:name="${escapedCompatibilityClass}"`));
assert.match(scaffolding, /'OpenLessSelectToSpeakService\.kt'/);
assert.match(service, /package com\.google\.android\.accessibility\.selecttospeak/);
assert.match(service, /class SelectToSpeakService\s*:\s*OpenLessAccessibilityService\(\)/);
assert.match(baseService, /open class OpenLessAccessibilityService\s*:\s*AccessibilityService\(\)/);
assert.match(
  baseService,
  new RegExp(`SERVICE_COMPONENT_CLASS_NAME\\s*=\\s*\\n?\\s*"${escapedCompatibilityClass}"`),
);
assert.match(baseService, /legacyServiceComponentId\(\)/);
assert.match(
  nativeJni,
  new RegExp(
    `ACCESSIBILITY_SERVICE_CLASS:\\s*&str\\s*=\\s*\\n?\\s*"${escapedCompatibilityClass}"`,
  ),
);
assert.doesNotMatch(
  nativeJni,
  /ACCESSIBILITY_SERVICE_CLASS:\s*&str\s*=\s*"com\.openless\.app\.OpenLessAccessibilityService"/,
);

console.log('Android WeChat accessibility service contract checks passed');
