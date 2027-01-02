import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { constants, existsSync, readFileSync } from 'node:fs';
import * as fs from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

const harmony = fileURLToPath(new URL('../../harmony/', import.meta.url));
const ets = join(harmony, 'entry/src/main/ets');
const manifest = JSON.parse(readFileSync(join(harmony, 'scripts/default-offline-model.json')));
const model = 'sherpa-onnx/zipformer-zh-14m-streaming';
const ready = '.openless-model-ready';
const owner = '.openless-bundled-owner';
const sha = data => createHash('sha256').update(data).digest('hex');
const bytes = manifest.files.map((_, i) => Buffer.alloc(280_000 + i, i + 1));
bytes[0][270_000] = 127; // Exercise the second hash read, not repeated first chunks.
const specs = manifest.files.map((f, i) => ({ ...f, size: bytes[i].length, sha256: sha(bytes[i]) }));
const compiled = ts.transpileModule(readFileSync(join(ets, 'common/BundledOfflineModel.ets'), 'utf8')
  .replace(/^import .*;\n/gm, ''), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;

async function tempDir(t) {
  const dir = await fs.mkdtemp(join(tmpdir(), 'harmony-model-test-'));
  t.after(() => fs.rm(dir, { recursive: true, force: true }));
  return dir;
}

async function runtime(t, { corrupt = false, shortWrite = false, missing, failCleanup = false } = {}) {
  const faults = { failRename: false };
  const filesDir = await tempDir(t);
  const dest = join(filesDir, 'openless/models', model);
  const OpenMode = { READ_ONLY: constants.O_RDONLY, CREATE: constants.O_CREAT, WRITE_ONLY: constants.O_WRONLY };
  const handles = new Map();
  const events = [];
  const warnings = [];
  const exports = {};
  vm.runInNewContext(compiled, {
    exports, console: { warn: text => warnings.push(text) },
    util: { TextDecoder: { create: () => ({ decodeToString: input => new TextDecoder().decode(input) }) } },
    cryptoFramework: { createMd(algorithm) {
      assert.equal(algorithm, 'SHA256');
      const hash = createHash('sha256');
      return { update: async ({ data }) => { hash.update(data); }, digest: async () => ({ data: hash.digest() }) };
    } },
    fs: {
      OpenMode, lstat: async path => {
        try { return await fs.lstat(path); }
        catch (error) { if (error.code === 'ENOENT') error.code = 13900002; throw error; }
      },
      listFile: fs.readdir, readText: path => fs.readFile(path, 'utf8'),
      mkdir: (path, recursive) => fs.mkdir(path, { recursive }),
      mkdtemp: template => {
        assert.ok(template.endsWith('XXXXXX'));
        return fs.mkdtemp(template.slice(0, -6));
      },
      open: async (path, mode) => {
        const file = await fs.open(path, mode);
        handles.set(file.fd, file);
        return file;
      },
      close: async file => { handles.delete(file.fd); await file.close(); },
      read: async (fd, buffer, { length }) => (await handles.get(fd)
        .read(Buffer.from(buffer), 0, length, null)).bytesRead,
      write: async (fd, buffer) => {
        const data = Buffer.from(buffer);
        return (await handles.get(fd).write(shortWrite ? data.subarray(0, 1) : data)).bytesWritten;
      },
      fsync: fd => handles.get(fd).sync(),
      rename: async (source, target) => {
        if (target === dest && source.endsWith('/model')) {
          assert.equal(dirname(dirname(source)), dirname(dest));
          assert.equal(await fs.readFile(join(source, ready), 'utf8'), 'ready\n');
          events.push('publish');
          if (faults.failRename) throw new Error('rename denied');
        }
        await fs.rename(source, target);
      },
      rmdir: path => {
        if (failCleanup) throw new Error('cleanup denied');
        return fs.rm(path, { recursive: true });
      },
    },
  });
  const resources = {
    async getRawFileContent(path) {
      assert.ok(path.startsWith(`models/${model}/`));
      const name = path.split('/').at(-1);
      events.push(name);
      if (name === missing) throw Object.assign(new Error('rawfile not found'), { code: 9001005 });
      if (name === 'manifest.json') return Buffer.from(JSON.stringify(specs));
      const i = specs.findIndex(f => f.name === name);
      assert.notEqual(i, -1);
      return corrupt && i === 2 ? Buffer.alloc(bytes[i].length) : bytes[i];
    },
  };
  t.after(() => assert.equal(handles.size, 0));
  return { install: () => exports.prepareBundledOfflineModel(filesDir, resources), dest, events, warnings, faults };
}

test('startup copies verified files before one atomic publish; later startups do not recopy', async t => {
  const { install, dest, events } = await runtime(t);
  const first = install();
  assert.equal(install(), first);
  assert.equal(existsSync(dest), false);
  assert.equal(await first, 'ready');
  for (const spec of specs) assert.equal(sha(await fs.readFile(join(dest, spec.name))), spec.sha256);
  assert.deepEqual(events, ['manifest.json', ...specs.map(f => f.name), 'publish']);
  events.length = 0;
  assert.equal(await install(), 'ready');
  assert.deepEqual(events, ['manifest.json']);
});

for (const [fault, expected] of [['corrupt', 'invalid'], ['shortWrite', 'io-error'], ['failRename', 'conflict']]) {
  test(`${fault}: no ready model is exposed and temporary directory is removed`, async t => {
    const { install, dest, faults } = await runtime(t, { [fault]: true });
    faults.failRename = fault === 'failRename';
    assert.equal(await install(), expected);
    assert.deepEqual(await fs.readdir(dirname(dest)), []);
  });
}

test('a shared ready marker is not proof of ownership; unknown files are never removed', async t => {
  const { install, dest } = await runtime(t);
  assert.equal(await install(), 'ready');
  await fs.writeFile(join(dest, 'user-file'), 'preserve');
  await fs.unlink(join(dest, specs[0].name));
  assert.equal(await install(), 'conflict');
  assert.equal(await fs.readFile(join(dest, 'user-file'), 'utf8'), 'preserve');
  await fs.unlink(join(dest, 'user-file'));
  await fs.unlink(join(dest, owner));
  assert.equal(await install(), 'conflict');
  assert.equal(await fs.readFile(join(dest, ready), 'utf8'), 'ready\n');
  assert.deepEqual(await fs.readdir(dirname(dest)), [manifest.id]);
});

test('repair is limited to owned generations and restores the previous directory on a failed publish', async t => {
  const { install, dest, faults } = await runtime(t);
  assert.equal(await install(), 'ready');
  await fs.unlink(join(dest, ready));
  await fs.unlink(join(dest, specs[0].name));
  faults.failRename = true;
  assert.equal(await install(), 'conflict');
  assert.ok(existsSync(join(dest, owner)));
  assert.equal(existsSync(join(dest, specs[0].name)), false);
  assert.deepEqual(await fs.readdir(dirname(dest)), [manifest.id]);
  faults.failRename = false;
  assert.equal(await install(), 'ready');
  assert.equal(sha(await fs.readFile(join(dest, specs[0].name))), specs[0].sha256);
  assert.deepEqual(await fs.readdir(dirname(dest)), [manifest.id]);
});

test('missing raw resources and cleanup failure do not disguise the primary install result', async t => {
  for (const [opts, expected] of [[{ missing: specs[1].name }, 'missing'], [{ corrupt: true }, 'invalid'], [{}, 'ready']]) {
    const { install, dest, warnings } = await runtime(t, { ...opts, failCleanup: true });
    assert.equal(await install(), expected);
    assert.equal(existsSync(join(dest, ready)), expected === 'ready');
    assert.ok(warnings.some(text => text.includes('staging cleanup failed')));
  }
  const { install } = await runtime(t, { missing: 'manifest.json' });
  assert.equal(await install(), 'missing');
});

test('build staging copies pinned bytes only and rejects a corrupt download before replacing assets', async t => {
  assert.equal(`${manifest.runtime}/${manifest.id}`, model);
  assert.equal(manifest.files.reduce((n, f) => n + f.size, 0), 30_975_688);
  const root = await tempDir(t);
  const script = join(root, 'stage-offline-model.py');
  await fs.copyFile(join(harmony, 'scripts/stage-offline-model.py'), script);
  await fs.copyFile(join(harmony, 'scripts/LICENSE-APACHE-2.0'), join(root, 'LICENSE-APACHE-2.0'));
  await fs.writeFile(join(root, 'default-offline-model.json'), JSON.stringify({ ...manifest, files: specs }));
  const cache = join(root, 'cache');
  const bin = join(root, 'bin');
  await fs.mkdir(cache);
  await fs.mkdir(bin);
  const download = join(root, 'download');
  await fs.writeFile(download, 'corrupt');
  await fs.writeFile(join(bin, 'curl'), '#!/bin/sh\nwhile [ "$1" != --output ]; do shift; done\n' +
    '[ "$3" = "$EXPECTED_URL" ] && cp "$FAKE_DOWNLOAD" "$2"\n', { mode: 0o700 });
  const env = { ...process.env, PATH: `${bin}:${process.env.PATH}`, OPENLESS_HARMONY_OFFLINE_MODEL_CACHE: cache,
    FAKE_DOWNLOAD: download,
    EXPECTED_URL: `https://huggingface.co/${manifest.repository}/resolve/${manifest.revision}/${specs[0].name}` };
  const project = join(root, 'project');
  const stage = () => execFileSync('python3', [script, project, root], { env, stdio: 'pipe' });
  for (const [i, spec] of specs.entries()) await fs.writeFile(join(cache, spec.cacheName), bytes[i]);
  stage();
  const raw = join(project, 'entry/src/main/resources/rawfile/models', model);
  await fs.writeFile(join(cache, specs[0].name), Buffer.alloc(specs[0].size));
  await fs.unlink(join(cache, specs[0].cacheName));
  assert.throws(stage, /size\/SHA-256 mismatch/);
  for (const spec of specs) assert.equal(sha(await fs.readFile(join(raw, spec.name))), spec.sha256);
  assert.deepEqual(JSON.parse(await fs.readFile(join(raw, 'manifest.json'), 'utf8')),
    specs.map(({ name, size, sha256 }) => ({ name, size, sha256 })));
  assert.match(await fs.readFile(join(raw, 'NOTICE.txt'), 'utf8'), /Apache-2\.0/);
  await fs.writeFile(download, bytes[0]);
  stage();
  assert.equal(sha(await fs.readFile(join(cache, specs[0].name))), specs[0].sha256);
});

test('app startup publishes verified status and voice settings distinguish the system engine', () => {
  const entry = readFileSync(join(ets, 'entryability/EntryAbility.ets'), 'utf8');
  const settings = readFileSync(join(ets, 'pages/SettingsPage.ets'), 'utf8');
  assert.match(entry, /onCreate[\s\S]+prepareBundledOfflineModel\(this.context.filesDir, this.context.resourceManager\)/);
  assert.match(entry, /bundledOfflineModelState', state/);
  assert.match(settings, /@StorageLink\('bundledOfflineModelState'\)/);
  assert.match(settings, /已随包预置（待原生推理引擎启用）/);
  assert.match(settings, /'missing' \? '随包模型缺失'/);
  assert.match(settings, /'invalid' \? '随包模型校验失败'/);
  assert.match(settings, /'conflict' \? '已有模型目录，未覆盖'/);
  assert.match(settings, /独立于鸿蒙系统语音，不会切换当前听写引擎/);
});
