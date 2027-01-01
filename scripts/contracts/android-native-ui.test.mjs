import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

const app = join(REPO_ROOT, 'platforms/android/app');
const main = join(app, 'src/main');
const gradle = readFileSync(join(app, 'build.gradle.kts'), 'utf8');
assert.match(gradle, /^\s*applicationId\s*=\s*"com\.openless\.app"\s*$/m);
assert.doesNotMatch(gradle, /^\s*(?:api|implementation|runtimeOnly|compileOnly)\b.*cupertino/im,
  'The app must not depend directly on Cupertino');

const manifest = readFileSync(join(main, 'AndroidManifest.xml'), 'utf8').replace(/<!--[\s\S]*?-->/g, '');
for (const permission of ['RECORD_AUDIO', 'FOREGROUND_SERVICE', 'FOREGROUND_SERVICE_MICROPHONE']) {
  assert.ok(manifest.includes(`android:name="android.permission.${permission}"`), permission);
}
const services = manifest.match(/<service\b[^>]*>/g);
for (const [name, type] of [
  ['.mainui.capture.MicrophoneCaptureService', 'microphone'],
  ['.OpenLessRuntimeService', 'specialUse'],
]) {
  const matches = services.filter(tag => tag.includes(`android:name="${name}"`));
  assert.equal(matches.length, 1, name);
  assert.ok(matches[0].includes('android:exported="false"'), name);
  assert.ok(matches[0].includes(`android:foregroundServiceType="${type}"`), name);
}

function checkUi(path, source) {
  // Ignore examples in comments and UI copy. Check imports (including aliases)
  // and qualified references, since importing a whole SDK package is optional.
  const code = source.replace(/"""[\s\S]*?"""|"(?:\\.|[^"\\])*"|\/\/[^\n]*|\/\*[\s\S]*?\*\//g, ' ');
  const compose = /@(?:androidx\.compose\.runtime\.)?Composable\b|\bimport\s+androidx\.compose\b/.test(code);
  if (/\/mainui\/screens\/[^/]+Screen\.(kt|java)$/.test(path) && !path.endsWith('/NativeMainScreen.kt')) {
    assert.ok(path.endsWith('.kt') && compose, `New screen must use Kotlin and Compose: ${path}`);
  }
  if (!compose && !/\/mainui\/(screens|components)\//.test(path)) return;
  assert.doesNotMatch(code, /\b(?:AudioRecord|MediaRecorder|AccessibilityService|InputMethodService|WorkManager|NativeRuntimeGateway|WebView)\b|\bexternal\s+fun\b|\b(?:loadLibrary|startForegroundService|startService|registerReceiver|requestPermissions)\s*\(/, path);
  if (compose) {
    assert.doesNotMatch(code, /\b(?:startActivity|runBlocking|collectAsState)\s*\(/, path);
  }
  if (!/\/designsystem\//.test(path)) {
    assert.doesNotMatch(code, /\b(?:androidx\.compose\.material3?|[\w.]*cupertino[\w.]*)\b/i, path);
  }
}

const screen = 'java/com/openless/app/mainui/screens/Example.kt';
checkUi(screen, '@Composable fun Panel(onStart: () -> Unit) { RecordButton(onStart) }');
checkUi('java/com/openless/app/mainui/screens/SettingsScreen.kt', '@Composable fun SettingsScreen() {}');
assert.throws(() => checkUi('java/com/openless/app/mainui/screens/NewScreen.kt', 'class NewScreen'), /Compose/);
checkUi(screen, '// AudioRecord\nval label = "WebView"');
checkUi('java/designsystem/Button.kt', 'import androidx.compose.material3.Button');
for (const bad of [
  'import android.media.AudioRecord as Recorder', 'external fun openMic()',
  'import example.cupertino.Button', 'import androidx.compose.material3.Button as Button',
  '@Composable fun Screen() { activity.startActivity(intent) }',
  '@Composable fun Screen() { model.collectAsState() }',
]) assert.throws(() => checkUi(screen, bad), assert.AssertionError);

const files = readdirSync(main, { recursive: true }).filter(path => /\.(kt|java)$/.test(path));
assert.ok(files.some(path => path.endsWith('NativeMainScreen.kt')));
for (const file of files) checkUi(file.replaceAll('\\', '/'), readFileSync(join(main, file), 'utf8'));
