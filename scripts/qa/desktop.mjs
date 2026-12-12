import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const click = (target) => ({ target, click: true });
const capture = (target, name) => ({ target, capture: name });
const word = 'OpenLess QA 书签';
const firstLaunch = [
  capture('desktopGuide.skipAll', '01-welcome'),
  click('desktopGuide.start'),
  capture('desktopGuide.microphoneTitle', '02-microphone'),
  click('desktopGuide.back'),
  click('desktopGuide.skipAll'),
  capture('overview.metricTotal', '03-overview'),
  click('nav.history'),
  capture('history.desc', '04-history'),
  click('nav.vocab'),
  capture('vocab.searchPlaceholder', '05-vocabulary'),
  click('common.add'),
  { ...click('vocab.placeholder'), type: word },
  click('vocab.editSave'),
  capture(word, '06-saved'),
  click('nav.group.style'),
  click('nav.polishMode'),
  capture('style.pack.addPackTileTitle', '07-styles'),
  click('nav.group.tools'),
  click('nav.corrections'),
  capture('vocab.corrections.patternPlaceholder', '08-corrections'),
  click('nav.translation'),
  capture('translation.desc', '09-translation'),
  click('nav.quickNote'),
  capture('quickNote.desc', '10-notes'),
  click('shell.footer.usage'),
  capture('desktopUsage.description', '11-usage'),
  click('shell.footer.settings'),
  capture('settings.generalPages.recordingTitle', '12-settings'),
  click('settings.generalPages.recordingTitle'),
  capture('settings.recording.microphoneLabel', '12-recording'),
  { key: 'Escape' },
  capture('settings.generalPages.phoneTitle', '12-return'),
  { ...click('modal.sections.shortcuts'), optional: process.platform === 'linux' },
  { ...capture('settings.shortcuts.title', '13-shortcuts'), optional: process.platform === 'linux' },
  click('modal.sections.services'),
  capture('settings.providers.providerLabel', '14-services'),
  click('modal.sections.appearance'),
  capture('settings.theme.title', '15-appearance'),
  click('uiRefinement.back'),
  { target: 'desktopUsage.description' },
  click('nav.overview'),
  { width: 620, height: 540 },
  capture('overview.metricTotal', '16-compact'),
];
const restart = [
  { ...click('desktopGuide.skipAll'), optional: true },
  click('nav.vocab'),
  capture(word, '17-restored'),
  click('vocab.removeAria'),
  capture('common.confirmAction', '18-confirmation'),
  click('common.cancel'),
  capture(word, '19-cancelled'),
  click('vocab.removeAria'),
  click('common.confirmAction'),
  capture('vocab.empty', '20-deleted'),
];

async function runJourney(app, name, steps) {
  const root = join(app.dataDir, 'native-qa');
  mkdirSync(root);
  writeFileSync(join(root, 'steps.json'), JSON.stringify(steps));
  const report = join(root, 'result.json');
  const started = Date.now();
  await app.start();
  try {
    while (!existsSync(report)) {
      assert.equal(app.proc.exitCode, null, `host exited during ${name}`);
      assert.equal(app.rustPanics.length, 0, app.rustPanics.join('\n'));
      assert.ok(Date.now() - started < 85_000, `no native renderer response during ${name}`);
      await delay(150);
    }
    const result = JSON.parse(readFileSync(report, 'utf8'));
    writeFileSync(join(app.dirs.dumps, `${name}.json`), JSON.stringify(result, null, 2));
    if (result.failure) await delay(1200);
    for (const file of readdirSync(root).filter((entry) => entry.endsWith('.png'))) {
      copyFileSync(join(root, file), join(app.dirs.screenshots, file));
    }
    assert.equal(result.failure, null, JSON.stringify(result.failure));
    assert.equal(result.completed.length, steps.length);
    for (const { step: { capture: screenshot } } of result.completed.filter(({ step, skipped }) => step.capture && !skipped)) {
      const image = readFileSync(join(root, `${screenshot}.png`));
      assert.ok(image.length > 2048 && image.readUInt32BE(0) === 0x89504e47, `empty image ${screenshot}`);
    }
    if (name === 'first-launch') {
      assert.ok(result.completed.at(-1).width < 760, 'compact navigation did not activate');
    }
    if (app.opts.platform === 'linux') {
      const words = await app.invoke('list_vocab');
      assert.equal(words.some((entry) => entry.phrase === word), name === 'first-launch');
      const onboarding = await app.invoke('get_desktop_onboarding_state');
      assert.equal(onboarding.finished, true);
      const window = execFileSync('xdotool', ['search', '--onlyvisible', '--pid', String(result.pid)], { encoding: 'utf8' }).trim().split('\n')[0];
      execFileSync('xdotool', ['windowfocus', '--sync', window, 'key', 'ctrl+comma'], { timeout: 5000 });
      await delay(550);
      execFileSync('import', ['-window', window, join(app.dirs.screenshots, `${name}-keyboard.png`)], { timeout: 5000 });
      execFileSync('xdotool', ['key', 'Escape']);
    }
    console.log(`Native ${name} passed ${steps.length} steps in ${Date.now() - started} ms`);
    return { name, steps: steps.length, durationMs: Date.now() - started };
  } finally {
    await app.stop();
    rmSync(root, { recursive: true });
  }
}

export async function runDesktop(app) {
  const journeys = [];
  const summary = { platform: app.opts.platform, suite: 'egui', journeys, passed: false };
  try {
    journeys.push(await runJourney(app, 'first-launch', firstLaunch));
    journeys.push(await runJourney(app, 'restart', restart));
    assert.equal(app.rustPanics.length, 0, app.rustPanics.join('\n'));
    summary.passed = true;
  } catch (error) {
    summary.failure = error.message;
    throw error;
  } finally {
    await app.stop();
    writeFileSync(join(app.dirs.root, 'summary.json'), JSON.stringify(summary, null, 2));
    app.cleanup();
  }
}
