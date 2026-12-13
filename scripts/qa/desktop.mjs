import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const click = (target) => ({ target, click: true });
const capture = (target, name) => ({ target, capture: name });
const word = 'OpenLess QA 书签';
const navigation = Array.from({ length: 5 }, () => [
  { ...click('nav.history'), measure: 'history.desc' },
  { target: 'history.desc' },
  { ...click('nav.overview'), measure: 'overview.metricTotal' },
  { target: 'overview.metricTotal' },
]).flat();
const comparisonPages = [
  ['vocabulary', '词典', 'nav.vocab', 'vocab.newWord', '.ol-vocab-toolbar'],
  ['styles', '润色模式', 'nav.polishMode', 'style.pack.listDesc', '[data-ol-style-pack]', '风格'],
  ['routing', '自动风格', 'appStyles.title', 'appStyles.byCategory', '.ol-app-style-panels'],
  ['corrections', '纠正规则', 'nav.corrections', 'vocab.corrections.patternPlaceholder', '.ol-correction-add', '工具'],
  ['translation', '翻译', 'nav.translation', 'translation.desc', '.ol-translation-grid'],
  ['notes', '速记', 'nav.quickNote', 'quickNote.desc', '.ol-history-list-scroll, .ol-history-detail-card'],
  ['usage', '用量', 'shell.footer.usage', 'desktopUsage.description', '.ol-usage-controls'],
];
const comparisonSettings = [
  ...(process.platform === 'linux' ? [] : [['shortcuts', '快捷键']]),
  ['appearance', '外观与语言'],
  ['services', 'AI 与模型'],
  ['cloudServices', '云服务'],
  ['privacy', '权限与数据'],
  ['advanced', '高级功能'],
  ['about', '关于与更新'],
];

function seedWorkspace(directory) {
  const now = Date.now();
  const entries = Array.from({ length: 65 }, (_, index) => {
    const text = [
      '把本周的设计评审移到周四，给大家留一天准备。',
      '请把会议记录整理为三个部分，分别列出已决定的事项、待确认的问题和下次会议的安排。',
      '今天先核对配色和间距。',
      'Please review the draft with the design team and send an updated agenda before our next meeting.',
    ][index % 4];
    const mode = ['structured', 'light', 'formal', 'raw'][index % 4];
    return {
      id: `desktop-qa-${index}`,
      createdAt: new Date(now - index * 360000).toISOString(),
      source: index === 1 ? 'selection_polish' : index % 8 === 4 ? 'quick_note' : 'voice',
      rawTranscript: `原文 ${index + 1} ${text}`,
      finalText: index === 60 ? 'Juniper 61' : text,
      mode, stylePackId: `builtin.${mode}`, insertStatus: 'inserted',
      asrProvider: 'Speech', asrModel: 'streaming-transcription-model-with-a-long-name',
      llmProvider: 'Editor', llmModel: 'draft', asrMs: 182, polishMs: 417,
      durationMs: [8750, 12500, 3100, 14200][index % 4],
    };
  });
  const activity = {};
  for (let offset = 0; offset < 149; offset++) {
    const date = new Date(now - offset * 86400000);
    const key = [date.getFullYear(), String(date.getMonth() + 1).padStart(2, '0'), String(date.getDate()).padStart(2, '0')].join('-');
    const count = 1 + (offset * 13 + 40) % 97;
    activity[key] = { count, chars: count * 56, durationMs: count * 6150 };
  }
  for (const [file, value] of Object.entries({ history: entries, activity, preferences: { themeMode: 'dark', voiceEditEnabled: true } })) {
    writeFileSync(join(directory, `${file}.json`), JSON.stringify(value), { flag: 'wx' });
  }
}

const firstLaunch = [
  capture('desktopGuide.skipAll', '01-welcome'),
  click('desktopGuide.start'),
  capture('desktopGuide.microphoneTitle', '02-microphone'),
  click('desktopGuide.later'),
  ...(process.platform === 'darwin' ? [
    capture('desktopGuide.accessibilityTitle', '02-accessibility'),
    click('desktopGuide.later'),
  ] : []),
  capture('desktopGuide.modeTitle', '02-mode'),
  click('desktopGuide.next'),
  capture('desktopGuide.recognitionTitle', '02-recognition'),
  click('desktopGuide.configure'),
  capture('settings.channels.autoSaveHint', '02-service-setup'),
  click('settings.channels.done'),
  click(process.platform === 'win32' ? 'desktopGuide.checkConfig' : 'desktopGuide.later'),
  capture('desktopGuide.polishTitle', '02-polish'),
  click('desktopGuide.checkConfig'),
  capture('desktopGuide.configRequired', '02-service-missing'),
  click('desktopGuide.back'),
  click('desktopGuide.back'),
  ...(process.platform === 'darwin' ? [click('desktopGuide.back')] : []),
  click('desktopGuide.back'),
  click('desktopGuide.back'),
  { target: 'desktopGuide.start' },
  click('desktopGuide.skipAll'),
  { width: 1273, height: 818 },
  capture('overview.metricTotal', '03-overview'),
  click('overview.period.last30Days'),
  click('overview.metricName.chars'),
  capture('overview.metricName.duration', '03-month'),
  click('overview.period.last7Days'),
  click('overview.metricName.count'),
  click('nav.history'),
  click('把本周的设计评审移到周四，给大家留一天准备。'),
  capture('history.desc', '04-history'),
  click('history.rawLabel'),
  capture('原文 1 把本周的设计评审移到周四，给大家留一天准备。', '04-original'),
  { key: 'K', command: true },
  { type: 'Juniper' },
  capture('Juniper 61', '04-search'),
  { key: 'A', command: true },
  { key: 'Backspace' },
  click('把本周的设计评审移到周四，给大家留一天准备。'),
  click('nav.vocab'),
  capture('vocab.newWord', '05-vocabulary'),
  click('vocab.newWord'),
  { ...click('vocab.newWordInputPlaceholder'), type: word },
  click('vocab.editSave'),
  capture(word, '06-saved'),
  click('nav.group.style'),
  click('nav.polishMode'),
  capture('style.pack.listDesc', '07-styles'),
  click('style.pack.selectionTab'),
  capture('style.pack.selectionListDesc', '07-selection'),
  click('style.pack.dictationTab'),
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
  { type: 'microphone' },
  capture('modal.searchResults', '12-search'),
  { key: 'Escape' },
  click('settings.generalPages.recordingTitle'),
  capture('settings.recording.microphoneLabel', '12-recording'),
  { key: 'Escape' },
  capture('settings.generalPages.phoneTitle', '12-return'),
  click('settings.generalPages.textInputTitle'),
  click('voiceEdit.openPanel'),
  { waitForVoiceEdit: true },
  { key: 'Escape' },
  { target: 'settings.generalPages.phoneTitle' },
  click('modal.sections.shortcuts'),
  capture('uiRefinement.shortcutsSearch', '13-shortcuts'),
  ...(process.platform === 'darwin' ? [
    click('Fn'),
    capture('dictation-key-ready', '13-capture-fn'),
    capture('Fn', '13-restored-fn'),
    click('Fn'),
    capture('dictation-key-ready', '13-rearm-fn'),
    { key: 'Escape' },
    capture('Fn', '13-cancelled-fn'),
  ] : []),
  click('modal.sections.services'),
  capture('settings.providers.pipelineModeLabel', '14-services'),
  click('settings.channels.add'),
  capture('settings.channels.createTitle', '14-create-channel'),
  click('settings.channels.add'),
  click('settings.providers.pipelineModeMultimodal'),
  capture('style.pack.activate', '14-omni'),
  click('settings.providers.pipelineModeTraditional'),
  { target: 'settings.channels.add' },
  click('modal.sections.appearance'),
  capture('settings.theme.title', '15-appearance'),
  click('uiRefinement.back'),
  { target: 'desktopUsage.description' },
  click('nav.overview'),
  click('nav.group.tools'),
  click('nav.group.style'),
  { width: 620, height: 540 },
  capture('overview.metricTotal', '16-compact'),
  { width: 931, height: 616 },
  ...navigation,
  click('nav.history'),
  capture('history.backToList', 'native-history'),
  click('shell.footer.settings'),
  capture('settings.generalPages.recordingTitle', 'native-settings'),
  click('uiRefinement.back'),
  click('nav.overview'),
  capture('overview.metricTotal', 'native-overview'),
];
const restart = [
  click('desktopGuide.skipAll'),
  { ...click('shell.providerPrompt.later'), optional: true },
  click('nav.vocab'),
  capture(word, '17-restored'),
  click('vocab.edit'),
  click('vocab.removeAria'),
  capture('common.confirmAction', '18-confirmation'),
  click('common.cancel'),
  capture(word, '19-cancelled'),
  click('vocab.edit'),
  click('vocab.removeAria'),
  click('common.confirmAction'),
  capture('emptyStates.firstUse.vocabTitle', '20-deleted'),
  { width: 931, height: 616 },
  ...comparisonPages.flatMap(([name, , key, content, , group]) => [
    ...(group ? [click(group === '风格' ? 'nav.group.style' : 'nav.group.tools')] : []),
    click(key),
    capture(content, `native-${name}`),
  ]),
  click('shell.footer.settings'),
  click('settings.generalPages.recordingTitle'),
  capture('settings.recording.microphoneLabel', 'native-recording'),
  { key: 'Escape' },
  ...comparisonSettings.flatMap(([name]) => [
    click(`modal.sections.${name}`),
    capture(`modal.descriptions.${name}`, `native-${name}`),
  ]),
  click('uiRefinement.back'),
  { target: 'desktopUsage.description' },
];

async function runJourney(app, name, steps) {
  const root = join(app.dataDir, 'native-qa');
  const panelRoot = join(app.dataDir, 'native-qa-VoiceEdit');
  mkdirSync(root);
  if (name === 'first-launch') {
    mkdirSync(panelRoot);
    writeFileSync(join(panelRoot, 'steps.json'), JSON.stringify([
      ...(process.platform === 'linux' ? [{ target: 'emptyStates.firstUse.voiceEditStart' }] : []),
      capture('emptyStates.firstUse.voiceEditTitle', 'voice-edit'),
      { key: 'Escape' },
    ]));
  }
  writeFileSync(join(root, 'steps.json'), JSON.stringify(steps));
  const report = join(root, 'result.json');
  const started = Date.now();
  try {
    await app.start();
    if (app.opts.platform === 'linux' && name === 'first-launch') {
      await enableTextAccess(app);
    }
    let advanced = started;
    let progress = '';
    const progressFile = join(root, 'progress.json');
    while (!existsSync(report)) {
      assert.equal(app.proc.exitCode, null, `host exited during ${name}`);
      assert.equal(app.rustPanics.length, 0, app.rustPanics.join('\n'));
      if (existsSync(progressFile)) {
        const current = readFileSync(progressFile, 'utf8');
        if (current && current !== progress) {
          progress = current;
          advanced = Date.now();
          if (current.endsWith('}') && JSON.parse(current).step?.capture === '13-capture-fn') {
            await app.qaPost('/qa/inject/hotkey', { capture: 'Fn' });
          }
        }
      }
      assert.ok(Date.now() - advanced < 45_000, `renderer stalled during ${name} after ${progress || 'launch'}`);
      await delay(150);
    }
    const result = JSON.parse(readFileSync(report, 'utf8'));
    writeFileSync(join(app.dirs.dumps, `${name}.json`), JSON.stringify(result, null, 2));
    if (result.failure) await delay(1200);
    assert.equal(result.failure, null, JSON.stringify(result.failure));
    assert.equal(result.completed.length, steps.length);
    for (const { step: { capture: screenshot } } of result.completed.filter(({ step, skipped }) => step.capture && !skipped)) {
      const image = readFileSync(join(root, `${screenshot}.png`));
      assert.ok(image.length > 2048 && image.readUInt32BE(0) === 0x89504e47, `empty image ${screenshot}`);
    }
    if (name === 'first-launch') {
      const voice = readFileSync(join(panelRoot, 'voice-edit.png'));
      assert.ok(voice.length > 2048 && voice.readUInt32BE(0) === 0x89504e47, 'missing Voice Edit panel');
      assert.ok(result.completed.find(({ step }) => step.capture === '16-compact').width < 760, 'compact navigation did not activate');
      assert.equal(result.navigation.length, 10, 'incomplete page transitions');
      for (const sample of result.navigation) {
        assert.ok(sample.releaseToNextFrameMs >= sample.releaseToLayoutMs);
      }
      if (app.opts.platform !== 'linux') {
        const state = await app.qaGet('/qa/state');
        const labels = state.extra.windows.map(window => window.label);
        writeFileSync(join(app.dirs.dumps, 'native-webviews.json'), JSON.stringify(labels));
        assert.equal(state.historyCount, 65);
        assert.equal(state.extra.voiceEditPid, null, 'Voice Edit stayed open after Escape');
        assert.ok(!labels.some(label => ['main', 'capsule', 'capsule-rail', 'voice-edit', 'selection-voice-intent', 'ask', 'qa'].includes(label)), `unexpected WebViews ${labels.join(', ')}`);
      }
      if (app.opts.platform === 'macos') {
        await delay(1600);
        const native = measure(app.proc.pid, result.pid);
        writeFileSync(join(app.dirs.dumps, 'native-idle.json'), JSON.stringify(native, null, 2));
      }
    }
    if (app.opts.platform === 'linux' && name !== 'tutorial') {
      const words = await app.invoke('list_vocab');
      assert.equal(words.some((entry) => entry.phrase === word), name === 'first-launch');
      const onboarding = await app.invoke('get_desktop_onboarding_state');
      assert.equal(onboarding.finished, false, 'Explore first must preserve unfinished onboarding');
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
    if (existsSync(panelRoot)) {
      for (const file of readdirSync(panelRoot)) {
        if (file.endsWith('.png')) copyFileSync(join(panelRoot, file), join(app.dirs.screenshots, `panel-${file}`));
        if (file === 'result.json') copyFileSync(join(panelRoot, file), join(app.dirs.dumps, 'voice-edit.json'));
      }
      rmSync(panelRoot, { recursive: true });
    }
    for (const file of readdirSync(root)) {
      if (file.endsWith('.png')) copyFileSync(join(root, file), join(app.dirs.screenshots, file));
      if (file === 'progress.json') copyFileSync(join(root, file), join(app.dirs.dumps, `${name}-progress.json`));
    }
    rmSync(root, { recursive: true });
  }
}

export async function runDesktop(app, runNativeCapsuleProbe, dictation) {
  const journeys = [];
  const summary = { platform: app.opts.platform, suite: 'egui', journeys, passed: false };
  try {
    seedWorkspace(app.dataDir);
    journeys.push(await runJourney(app, 'first-launch', firstLaunch));
    journeys.push(await runJourney(app, 'restart', restart));
    if (app.opts.capsuleBin) {
      summary.capsule = await runNativeCapsuleProbe(app.opts.capsuleBin, app.dirs.root, app);
      assert.equal(summary.capsule.exitCode, 0);
    }
    await compareWebView(app, dictation);
    journeys.push(await exerciseDictation(app, dictation));
    if (app.opts.platform === 'linux') {
      journeys.push(await exerciseTextField(app, dictation.mock));
    }
    writeFileSync(join(app.dataDir, 'desktop-guide-progress.json'), JSON.stringify({
      version: 1, step: 'tutorialShortcut', finished: false, name: '', answers: { shortcut: 'done' },
    }));
    journeys.push(await runJourney(app, 'tutorial', [
      capture('tutorialShortcut', 'guide-shortcut'),
      { ...click('tutorialShortcut:paused'), optional: true },
      click('tutorialShortcut:playing'),
      capture('tutorialShortcut:paused', 'guide-paused'),
      click('tutorialShortcut:paused'),
      capture('tutorialShortcut:playing', 'guide-resumed'),
      click('desktopGuide.next'),
      capture('tutorialAdvanced', 'guide-advanced'),
      click('desktopGuide.next'),
      capture('tutorialMaterials', 'guide-materials'),
      click('desktopGuide.next'),
      click('desktopGuide.enter'),
      { target: 'overview.metricTotal' },
    ]));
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

async function enableTextAccess(app) {
  // GTK registers on the private accessibility bus asynchronously during startup.
  const deadline = Date.now() + 8000;
  for (;;) {
    try {
      const status = await app.invoke('enable_linux_text_access');
      assert.equal(status.enabled, true);
      return;
    } catch (error) {
      if (Date.now() >= deadline) throw error;
      await delay(150);
    }
  }
}

async function exerciseTextField(app, mock) {
  const edits = () => readFileSync(process.env.OPENLESS_QA_FIELD, 'utf8').split('\n').slice(0, -1);
  const root = join(app.dataDir, 'native-qa-VoiceEdit');
  const report = join(root, 'result.json');
  const speech = 'OpenLess external editor';
  const before = 'Before: ';
  mkdirSync(root);
  try {
    assert.deepEqual(edits(), [before]);
    await app.start();
    const main = execFileSync('xdotool', ['search', '--sync', '--onlyvisible', '--name', '^OpenLess$'], { encoding: 'utf8', timeout: 12000 }).trim().split('\n')[0];
    execFileSync('xdotool', ['windowfocus', '--sync', main], { timeout: 4000 });
    await app.invoke('disable_linux_text_access');
    await assert.rejects(app.invoke('capture_voice_edit_field'), /AT-SPI|target|accessibility/i);
    await enableTextAccess(app);
    const win = execFileSync('xdotool', ['search', '--onlyvisible', '--all', '--pid', String(process.ppid), '--name', '^OpenLess QA editor$'], { encoding: 'utf8', timeout: 4000 }).trim().split('\n')[0];
    await delay(300);
    execFileSync('xdotool', ['windowfocus', '--sync', win, 'mousemove', '--window', win, '32', '16', 'click', '1', 'key', 'End'], { timeout: 4000 });
    const deadline = Date.now() + 6000;
    while (!(await app.invoke('get_linux_text_access_status')).targetAvailable) {
      assert.ok(Date.now() < deadline, 'GTK entry did not become an editable AT-SPI target');
      await delay(60);
    }
    mock.setControl({ asrQueue: [speech] });
    await app.qaPost('/qa/inject/audio', { label: 'external-editor', durationMs: 1400 });
    writeFileSync(join(root, 'steps.json'), JSON.stringify([
      click('emptyStates.firstUse.voiceEditStart'),
      capture('voiceEdit.finishDraft', 'field-recording'),
      click('voiceEdit.finishDraft'),
      capture('voiceEdit.commit', 'field-preview'),
      click('voiceEdit.commit'),
      capture('voiceEdit.phase.completed', 'field-written'),
      click('撤销字段替换'),
      { target: 'emptyStates.firstUse.voiceEditTitle' },
    ]));
    await app.invoke('voice_edit_window_open');
    const finished = Date.now() + 30000;
    while (!existsSync(report) && Date.now() < finished) await delay(120);
    assert.ok(existsSync(report), 'Voice Edit panel timed out');
    const result = JSON.parse(readFileSync(report, 'utf8'));
    assert.equal(result.failure, null, JSON.stringify(result.failure));
    assert.equal(result.completed.length, 8);
    assert.ok(edits().includes(`${before}Polished: ${speech}`), JSON.stringify(edits()));
    assert.equal(edits().at(-1), before, 'Undo did not restore the external field');
    return { name: 'linux-at-spi-voice-edit', steps: result.completed.length, restored: true };
  } finally {
    await app.stop();
    writeFileSync(join(app.dirs.dumps, 'field-changes.json'), JSON.stringify(edits()));
    for (const file of readdirSync(root)) {
      if (file.endsWith('.png')) copyFileSync(join(root, file), join(app.dirs.screenshots, `editor-${file}`));
      if (file === 'result.json' || file === 'progress.json') copyFileSync(join(root, file), join(app.dirs.dumps, `editor-${file}`));
    }
    rmSync(root, { recursive: true });
  }
}

function measure(pid, renderer) {
  const args = ['-B', 'scripts/qa/desktop-footprint.py', String(pid)];
  if (renderer) args.push('--renderer', String(renderer));
  return JSON.parse(execFileSync('python3', args, { encoding: 'utf8', timeout: 35000 }));
}

async function clickCapsule(app, confirm) {
  // Classic recording pill: the two button centres are 42 points from the middle,
  // 16 points above the lower inset. Use the OS window, including its DPI.
  const offset = confirm ? 42 : -42;
  if (app.opts.platform === 'windows') {
    execFileSync('python', ['-B', 'scripts/qa/windows-capsule-click.py', String(offset)], { timeout: 6000 });
    return;
  }
  const options = { encoding: 'utf8', timeout: 6000 };
  const { extra: { capsulePid } } = await app.qaGet('/qa/state');
  assert.ok(capsulePid, 'The native capsule did not open');
  const id = execFileSync('xdotool', ['search', '--sync', '--onlyvisible', '--pid', String(capsulePid)], options).trim().split('\n').at(-1);
  const bounds = execFileSync('xdotool', ['getwindowgeometry', '--shell', id], options);
  const width = Number(bounds.match(/^WIDTH=(\d+)$/m)?.[1]);
  const height = Number(bounds.match(/^HEIGHT=(\d+)$/m)?.[1]);
  assert.ok(width >= 116 && height >= 32, bounds);
  execFileSync('xdotool', ['mousemove', '--window', id, String(Math.round(width / 2) + offset), String(height - 32),
    'sleep', '0.12', 'mousedown', '1', 'sleep', '0.1', 'mouseup', '1'], options);
}

async function exerciseDictation(app, { mock, waitForDictationIdle }) {
  const turns = ['OpenLess first voice turn', 'OpenLess second voice turn', 'OpenLess third voice turn'];
  const results = [];
  mock.setControl({ asrQueue: [...turns] });
  try {
    await app.start();
    const linux = app.opts.platform === 'linux';
    const pointer = linux || app.opts.platform === 'windows';
    const initial = await app.qaGet('/qa/state');
    assert.equal(initial.preferences.hotkey.mode, 'hold');
    const attempts = pointer ? [-1, 0, 1, 2] : [0, 1, 2];
    for (const index of attempts) {
      const pressId = 101 + index;
      await app.qaPost('/qa/inject/audio', { label: `native-${pressId}`, durationMs: 1400 });
      const started = Date.now();
      if (linux) await app.invoke('start_dictation');
      else await app.qaPost('/qa/inject/hotkey', { pressId, pressed: true });
      let recording;
      do {
        recording = await app.qaGet('/qa/state');
        if (recording.snapshot.dictation.phase.toLowerCase() === 'recording') break;
        await delay(40);
      } while (Date.now() - started < 6000);
      assert.equal(recording.snapshot.dictation.phase.toLowerCase(), 'recording');
      const startMs = Date.now() - started;
      await delay(index <= 0 ? 750 : 160);
      if (index === -1 && linux) execFileSync('import', ['-window', 'root', join(app.dirs.screenshots, 'capsule-cancel.png')], { timeout: 5000 });
      if (!index) {
        if (linux) {
          execFileSync('import', ['-window', 'root', join(app.dirs.screenshots, 'native-recording-desktop.png')], { timeout: 5000 });
        } else {
          assert.ok(await app.screenshot('native-recording-desktop'));
          assert.deepEqual(recording.extra.windows.filter(win => win.visible), []);
        }
      }
      const released = Date.now();
      if (pointer && index <= 0) await clickCapsule(app, index === 0);
      else if (linux) await app.invoke('stop_dictation');
      else await app.qaPost('/qa/inject/hotkey', { pressId, pressed: false });
      const state = await waitForDictationIdle(app);
      if (pointer && !linux && index <= 0) await app.qaPost('/qa/inject/hotkey', { pressId, pressed: false });
      assert.equal(state.historyCount, initial.historyCount + index + 1);
      if (index === -1) {
        const cancelled = state.insertions.slice(initial.insertions.length);
        assert.deepEqual(cancelled.map(({ event, text, outcome }) => ({ event, text, outcome })), [
          { event: 'cancel', text: '', outcome: 'cancelled' },
        ]);
        writeFileSync(join(app.dirs.dumps, 'capsule-cancel.json'), JSON.stringify(cancelled));
        continue;
      }
      const text = turns[index];
      assert.equal(state.historyLatest.rawTranscript, text);
      const expected = `Polished: ${text}`;
      assert.equal(state.historyLatest.finalText, expected);
      const insertions = state.insertions.filter(event => event.event === 'finish' && event.outcome === 'Inserted');
      assert.equal(insertions.length, index + 1);
      assert.equal(insertions[index].text, expected);
      results.push({ startMs, finishMs: Date.now() - released, history: state.historyLatest });
    }
    const requests = mock.getState().requests;
    assert.equal(requests.filter(req => req.kind === 'asr' && req.wav.hasRiffWave && req.wav.totalBytes > 500).length, turns.length);
    assert.ok(requests.filter(req => req.kind === 'llm').length >= turns.length);
    await app.restart({ hardKill: true });
    const recovered = await app.qaGet('/qa/state');
    assert.equal(recovered.historyCount, initial.historyCount + turns.length);
    assert.equal(recovered.historyLatest.id, results.at(-1).history.id);
    assert.equal(recovered.historyLatest.finalText, `Polished: ${turns.at(-1)}`);
    return { name: 'native-continuous-dictation', turns: results.length, recovered: recovered.historyCount, pointerCancelAndConfirm: pointer };
  } finally {
    writeFileSync(join(app.dirs.dumps, 'native-dictation.json'), JSON.stringify(results, null, 2));
    await app.stop();
  }
}

async function compareWebView(app, { mock, configureLoopbackDictation }) {
  app.opts.suite = 'desktop-comparison';
  try {
    await app.start();
    const history = await app.invoke('list_history');
    assert.equal(history.length, 65);
    assert.equal(history[60].finalText, 'Juniper 61');
    await app.webviewEval(`
      localStorage.setItem('ol.locale', 'zh-CN');
      localStorage.setItem('ol-font-scale', 'large');
      return true;
    `);
    await app.restart();
    const initial = await app.webviewEval(`
      const start = performance.now();
      while (performance.now() - start < 12000) {
        const dialog = document.querySelector('[role="dialog"],[role="alertdialog"]');
        const buttons = Array.from((dialog ?? document).querySelectorAll('button'));
        const later = buttons.find(button => /^(Later|稍后|Explore first|先去看看)$/i.test(button.textContent.trim()));
        if (later) later.click();
        if (!dialog && document.querySelector('.ol-overview-metric') && document.querySelector('.ol-sidebar-nav-btn')) {
          return { language:document.documentElement.lang, width:innerWidth, height:innerHeight,
            startup:performance.getEntriesByType('mark').filter(entry=>entry.name.startsWith('openless:')).map(entry=>[entry.name,entry.startTime]) };
        }
        await new Promise(resolve => setTimeout(resolve, 100));
      }
      return null;
    `);
    assert.ok(initial, 'WebView dashboard not available');
    assert.equal(initial.language.toLowerCase(), 'zh-cn', 'Comparison requires the same locale on both renderers');
    writeFileSync(join(app.dirs.dumps, 'web-viewport.json'), JSON.stringify(initial, null, 2));
    await delay(1200);
    await app.webviewEval(`
      const later = Array.from(document.querySelectorAll('button')).find(button => /^(Later|稍后)$/i.test(button.textContent.trim()));
      if (later) later.click();
      return true;
    `);
    await delay(600);
    await app.screenshot('web-overview');
    if (app.opts.platform === 'macos') {
      const web = measure(app.proc.pid);
      writeFileSync(join(app.dirs.dumps, 'web-idle.json'), JSON.stringify(web, null, 2));
    }
    const timings = await app.webviewEval(`
      const samples = [];
      const open = async (name, selector) => {
        const button = Array.from(document.querySelectorAll('.ol-sidebar-nav-btn')).find(node => name.test(node.innerText.trim()));
        if (!button) throw new Error('No sidebar ' + name);
        const start = performance.now();
        button.click();
        while (!Array.from(document.querySelectorAll(selector)).some(node => node.getBoundingClientRect().width && !node.closest('[inert]'))) {
          if (performance.now() - start > 6000) {
            return { error: 'No destination', selector, heading: document.querySelector('h1')?.textContent, dialog: Boolean(document.querySelector('[role="dialog"]')) };
          }
          await new Promise(requestAnimationFrame);
        }
        const clickToLayoutMs = performance.now() - start;
        await new Promise(requestAnimationFrame);
        samples.push({ selector, clickToLayoutMs, clickToNextFrameMs: performance.now() - start });
        await new Promise(resolve => setTimeout(resolve, 350));
      };
      for (let cycle = 0; cycle < 5; cycle++) {
        const history = await open(/^(历史|History)$/i, '.ol-history-list-scroll, .ol-history-detail-card');
        if (history) return history;
        const overview = await open(/^(概览|Overview)$/i, '.ol-overview-metric');
        if (overview) return overview;
      }
      return samples;
    `);
    writeFileSync(join(app.dirs.dumps, 'web-navigation.json'), JSON.stringify(timings, null, 2));
    assert.equal(timings.length, 10, JSON.stringify(timings));
    const failures = [];
    for (const [name, pattern, selector, group, trigger = '.ol-sidebar-nav-btn'] of [
      ['history', '历史|History', '.ol-history-detail-card .ol-history-content-scroll'],
      ...comparisonPages.map(([name, label, , , selector, group]) => [name, label, selector, group]),
      ['settings', '设置|Settings', '[data-ol-general-entry="recording"]'],
      ['recording', '', '.ol-settings-page-title', null, '[data-ol-general-entry="recording"]'],
      ...comparisonSettings.map(([name, label]) => [name, label, `.ol-settings-sections[data-section="${name}"]`, null, '.ol-settings-rail-btn']),
    ]) {
      const result = await app.webviewEval(`
        const group = ${JSON.stringify(group ?? '')};
        if (group) {
          const header = Array.from(document.querySelectorAll('.ol-sidebar-nav-btn[aria-expanded]')).find(node => node.innerText.trim() === group);
          if (header?.getAttribute('aria-expanded') === 'false') header.click();
          await new Promise(resolve => setTimeout(resolve, 400));
        }
        const buttons = Array.from(document.querySelectorAll(${JSON.stringify(trigger)}));
        const button = buttons.find(node => !${JSON.stringify(pattern)} || /^(${pattern})$/i.test(node.innerText.trim()));
        if (!button) return { error: 'Action unavailable', labels:buttons.map(node => node.innerText.trim()) };
        button.click();
        await new Promise(resolve => setTimeout(resolve, 520));
        const deadline = performance.now() + 10000;
        while (performance.now() < deadline) {
          const node = Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find(item => !item.closest('[inert]') && item.getBoundingClientRect().width);
          if (node && node.innerText.trim() && node.getBoundingClientRect().height > 0 && !node.closest('[inert]')) {
            let visible = true;
            for (let parent = node; parent; parent = parent.parentElement) {
              const style = getComputedStyle(parent);
              if (Number(style.opacity) < 0.98 || style.visibility === 'hidden') visible = false;
            }
            if (visible) {
              await new Promise(requestAnimationFrame);
              await new Promise(requestAnimationFrame);
              const rect = node.getBoundingClientRect();
              return { x: rect.x, y: rect.y, width: rect.width, height: rect.height, text: node.innerText.trim().slice(0, 120) };
            }
          }
          await new Promise(resolve => setTimeout(resolve, 100));
        }
        return { error: 'View did not settle' };
      `);
      writeFileSync(join(app.dirs.dumps, `web-${name}.json`), JSON.stringify(result, null, 2));
      if (!(result.width > 0 && result.height > 0)) failures.push(`Missing ${name} content ${JSON.stringify(result)}`);
      if (name === 'history' && !result.text?.includes('把本周的设计评审移到周四')) failures.push('Unexpected selection');
      await app.screenshot(`web-${name}`);
    }
    assert.deepEqual(failures, []);
    await configureLoopbackDictation(app, mock);
    await app.invoke('update_setting_fields', { edits: { '/hotkey/mode': 'hold' } });
  } finally {
    await app.stop();
    app.opts.suite = 'egui';
  }
}
