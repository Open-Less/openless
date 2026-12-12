#!/usr/bin/env node
import assert from 'node:assert/strict';
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdtempSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import {
  formatStringResource,
  hasStringResource,
  mergeMissingStringResources,
  mergeKeyboardSettingsDebugActivity,
  SHIZUKU_STRINGS_BY_LOCALE,
} from '../../android/scripts/copy-android-scaffolding.mjs';

const baseXml = `<?xml version="1.0" encoding="utf-8"?>
<resources>
    <string name="app_name">OpenLess</string>
</resources>`;

const partialXml = `<?xml version="1.0" encoding="utf-8"?>
<resources>
    <string name="openless_shizuku_permission_rationale">exists</string>
</resources>`;

const mergedAll = mergeMissingStringResources(baseXml, SHIZUKU_STRINGS_BY_LOCALE.values);
assert.equal(mergedAll.changed, true);
assert.ok(hasStringResource(mergedAll.content, 'openless_shizuku_permission_rationale'));
assert.ok(hasStringResource(mergedAll.content, 'openless_shizuku_permission_blocked'));
assert.ok(hasStringResource(mergedAll.content, 'openless_shizuku_open_manager'));

const mergedPartial = mergeMissingStringResources(partialXml, SHIZUKU_STRINGS_BY_LOCALE.values);
assert.equal(mergedPartial.changed, true);
assert.ok(hasStringResource(mergedPartial.content, 'openless_shizuku_open_manager'));
assert.ok(
  !mergedPartial.content.includes(
    'exists</string>\n    <string name="openless_shizuku_permission_rationale">',
  ),
);

const mergedTwice = mergeMissingStringResources(
  mergedAll.content,
  SHIZUKU_STRINGS_BY_LOCALE.values,
);
assert.equal(mergedTwice.changed, false);

for (const [locale, stringsByName] of Object.entries(SHIZUKU_STRINGS_BY_LOCALE)) {
  const localeMerged = mergeMissingStringResources(baseXml, stringsByName);
  assert.equal(localeMerged.changed, true, `locale ${locale} should merge`);
  for (const name of Object.keys(stringsByName)) {
    assert.ok(hasStringResource(localeMerged.content, name), `${locale} missing ${name}`);
  }
}

assert.match(
  formatStringResource('openless_shizuku_open_manager', 'Open Shizuku'),
  /<string name="openless_shizuku_open_manager">Open Shizuku<\/string>/,
);

console.log('copy-android-scaffolding string merge checks passed');

for (const application of [
  '',
  '<application android:usesCleartextTraffic="true" />',
  '<application android:usesCleartextTraffic="true"><activity android:name=".MainActivity" /></application>',
]) {
  const manifest = `<manifest xmlns:android="http://schemas.android.com/apk/res/android">
    <uses-permission android:name="android.permission.INTERNET" />
    ${application}
</manifest>`;
  const merged = mergeKeyboardSettingsDebugActivity(manifest);
  assert.equal(merged.changed, true);
  assert.match(
    merged.content,
    /android:name="com\.openless\.app\.OpenLessKeyboardSettingsActivity"/,
  );
  assert.match(merged.content, /android:exported="false"/);
  assert.match(merged.content, /android.permission.INTERNET/);
  if (application) assert.match(merged.content, /android:usesCleartextTraffic="true"/);
  if (application.includes('MainActivity'))
    assert.match(merged.content, /android:name="\.MainActivity"/);
  assert.equal((merged.content.match(/<application\b/g) ?? []).length, 1);
  assert.equal((merged.content.match(/<\/application>/g) ?? []).length, 1);
  assert.equal(mergeKeyboardSettingsDebugActivity(merged.content).changed, false);
  assert.doesNotMatch(merged.content, /OpenLessApplication|OpenLessRuntimeService/);
}
assert.equal(
  mergeKeyboardSettingsDebugActivity(
    '<manifest><application><activity android:name=".OpenLessKeyboardSettingsActivity" /></application></manifest>',
  ).changed,
  false,
);
console.log('keyboard settings debug manifest checks passed');

const sandbox = mkdtempSync(join(tmpdir(), 'openless-keyboard-debug-manifest-'));
const fixture = join(sandbox, 'app');
mkdirSync(fixture, { recursive: true });
try {
  mkdirSync(join(fixture, '../android/scripts'), { recursive: true });
  const script = join(fixture, '../android/scripts/copy-android-scaffolding.mjs');
  copyFileSync(
    new URL('../../android/scripts/copy-android-scaffolding.mjs', import.meta.url),
    script,
  );
  cpSync(new URL('../../android', import.meta.url), join(fixture, '../android'), {
    recursive: true,
  });
  writeFileSync(
    join(fixture, '../android/kotlin/OpenLessBuildInfo.kt'),
    'package com.openless.app\n',
  );
  cpSync(
    new URL('../src-tauri/icons/android/', import.meta.url),
    join(fixture, 'src-tauri/icons/android'),
    { recursive: true },
  );
  const app = join(fixture, 'src-tauri/gen/android/app');
  mkdirSync(join(app, 'src/debug'), { recursive: true });
  writeFileSync(join(app, 'build.gradle.kts'), 'android {\n    defaultConfig {\n    }\n}\n');
  const manifestPath = join(app, 'src/debug/AndroidManifest.xml');
  const original =
    '<manifest xmlns:android="http://schemas.android.com/apk/res/android"><application android:usesCleartextTraffic="true" /></manifest>';
  writeFileSync(manifestPath, original);
  const run = (args = []) => {
    const result = spawnSync(process.execPath, [script, ...args], { encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr);
    return readFileSync(manifestPath, 'utf8');
  };
  const gradlePath = join(app, 'build.gradle.kts');
  const originalGradle = readFileSync(gradlePath, 'utf8');
  assert.equal(run(['--dry-run']), original);
  assert.equal(readFileSync(gradlePath, 'utf8'), originalGradle);
  const buildSrcSettings = join(app, '../buildSrc/settings.gradle.kts');
  assert.equal(existsSync(buildSrcSettings), false, 'dry-run must not create buildSrc settings');
  const first = run();
  const expectedSettings = readFileSync(
    new URL('../../android/gradle/buildsrc-settings.gradle.kts', import.meta.url), 'utf8',
  );
  assert.equal(readFileSync(buildSrcSettings, 'utf8'), expectedSettings);
  const repositories = expectedSettings.slice(expectedSettings.indexOf('repositories {'));
  assert.match(repositories, /maven-central\.storage-download\.googleapis\.com\/maven2\//);
  assert.ok(repositories.indexOf('maven-central.') < repositories.indexOf('mavenCentral()'));
  assert.ok(repositories.indexOf('mavenCentral()') < repositories.indexOf('gradlePluginPortal()'));
  assert.match(repositories, /exclusiveContent\s*\{\s*forRepository\s*\{\s*gradlePluginPortal\(\)\s*\}/);
  const groupFilter = /includeGroupByRegex\(("[^"]+")\)/.exec(repositories);
  assert.ok(groupFilter, 'portal-only Kotlin DSL groups must bypass Central, including on 429');
  const portalOnlyGroup = new RegExp(`^(?:${JSON.parse(groupFilter[1])})$`);
  assert.ok(portalOnlyGroup.test('org.gradle.kotlin.kotlin-dsl'), 'route plugin marker to portal');
  assert.ok(portalOnlyGroup.test('org.gradle.kotlin'), 'route plugin implementation to portal');
  assert.equal(portalOnlyGroup.test('org.jetbrains.kotlin'), false, 'resolve Kotlin dependencies via Central');
  assert.equal(portalOnlyGroup.test('com.android.tools.build'), false, 'leave Android dependencies on Google');
  // Repair a stale generated project as well as a clean Tauri init.
  writeFileSync(buildSrcSettings, '// stale settings\n');
  const firstGradle = readFileSync(gradlePath, 'utf8');
  for (const dependency of [
    'com.google.android.gms:play-services-auth-api-phone:18.2.0',
    'com.google.android.gms:play-services-code-scanner:16.1.0',
  ]) {
    assert.ok(firstGradle.includes(`implementation("${dependency}")`));
  }
  // Fresh CI scaffolding must contain every checked-in source, not just files
  // that happened to exist in a developer's previously generated project.
  for (const [sourceSet, destination] of [
    ['', 'main'], ['test', 'test'], ['androidTest', 'androidTest'],
  ]) {
    const source = join(fixture, '../android/kotlin', sourceSet);
    for (const file of readdirSync(source).filter((name) => name.endsWith('.kt'))) {
      assert.equal(
        readFileSync(join(app, `src/${destination}/java/com/openless/app`, file), 'utf8'),
        readFileSync(join(source, file), 'utf8'),
        `${sourceSet || 'main'}/${file} must reach the generated Android project`,
      );
    }
  }
  assert.match(first, /android:name="com\.openless\.app\.OpenLessKeyboardSettingsActivity"/);
  assert.match(first, /android:name="com\.openless\.app\.OpenLessRuntimeService"/);
  assert.equal(
    readFileSync(
      join(app, 'src/androidTest/java/com/openless/app/OpenLessRuntimeServiceInstrumentedTest.kt'),
      'utf8',
    ),
    readFileSync(
      new URL(
        '../../android/kotlin/androidTest/OpenLessRuntimeServiceInstrumentedTest.kt',
        import.meta.url,
      ),
      'utf8',
    ),
    'runtime lifecycle regression must reach the generated instrumentation source set',
  );
  for (const [source, destination] of [
    ['kotlin/ImeGestureSession.kt', 'src/main/java/com/openless/app/ImeGestureSession.kt'],
    ['kotlin/OpenLessProducerCaptureBridge.kt', 'src/main/java/com/openless/app/OpenLessProducerCaptureBridge.kt'],
    ['kotlin/ImeKeyboardModels.kt', 'src/main/java/com/openless/app/ImeKeyboardModels.kt'],
    ['kotlin/ImeTypingPanel.kt', 'src/main/java/com/openless/app/ImeTypingPanel.kt'],
    [
      'kotlin/androidTest/ImeTypingPanelInstrumentedTest.kt',
      'src/androidTest/java/com/openless/app/ImeTypingPanelInstrumentedTest.kt',
    ],
    [
      'kotlin/test/ImeGestureSessionTest.kt',
      'src/test/java/com/openless/app/ImeGestureSessionTest.kt',
    ],
  ]) {
    assert.equal(
      readFileSync(join(app, destination), 'utf8'),
      readFileSync(new URL(`../../android/${source}`, import.meta.url), 'utf8'),
      'gesture behavior model and JVM tests must reach the generated Android project',
    );
  }
  assert.match(first, /android:usesCleartextTraffic="true"/);
  assert.equal(run(), first, 'repeated scaffolding copies must preserve the debug manifest');
  assert.equal(readFileSync(gradlePath, 'utf8'), firstGradle, 'dependency injection must be idempotent');
  assert.equal(readFileSync(buildSrcSettings, 'utf8'), expectedSettings, 'stale buildSrc settings must be repaired');
  run();
  assert.equal(readFileSync(buildSrcSettings, 'utf8'), expectedSettings, 'buildSrc settings must be idempotent');
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}
console.log('keyboard settings instrumentation scaffolding checks passed');
