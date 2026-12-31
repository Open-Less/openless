// Behavioral packaging contract using small ELF fixtures, not release binaries.
import assert from 'node:assert/strict';
import {
  mkdtempSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
  copyFileSync,
  chmodSync,
  readdirSync,
  rmSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const scripts = join(root, 'openless-all/linux/scripts');
const temp = mkdtempSync(join(tmpdir(), 'openless-editions-'));
const run = (command, args, env = {}) =>
  spawnSync(command, args, {
    encoding: 'utf8',
    env: { ...process.env, ...env },
    timeout: 120_000,
  });
const success = (result) => assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
try {
  for (const script of ['openless', 'package-linux.sh', 'verify-linux-host-packages.sh']) {
    success(run('bash', ['-n', join(scripts, script)]));
  }
  success(run('bash', [join(scripts, 'package-linux.sh'), '--help']));
  assert.equal(run('bash', [join(scripts, 'package-linux.sh'), '--edition', 'bad']).status, 2);
  assert.equal(run('bash', [join(scripts, 'package-linux.sh'), '--edition']).status, 2);
  for (const script of ['package-linux.sh', 'verify-linux-host-packages.sh']) {
    assert.equal(run('bash', [join(scripts, script), '--formats', 'bad']).status, 2);
    assert.equal(run('bash', [join(scripts, script), '--formats']).status, 2);
  }
  if (process.platform !== 'linux' || run('dpkg-deb', ['--version']).status !== 0) {
    // /bin/true must be an ELF fixture; macOS supplies Mach-O even if dpkg is installed.
    console.log('SKIP: deb payload tests require Linux ELF fixtures and dpkg-deb');
  } else {
    const revision = readFileSync(
      join(root, 'openless-all/linux/host/package-revision'),
      'utf8',
    ).trim();
    const version = `2.0.2-Beta.3-${revision}`;
    const bin = join(temp, 'bin');
    const plugin = join(temp, 'plugin');
    for (const dir of [bin, plugin]) mkdirSync(dir);
    // No edition is allowed to build GUI/native components with these overrides.
    for (const tool of ['cargo', 'cmake', 'g++']) {
      const path = join(bin, tool);
      writeFileSync(path, '#!/bin/sh\necho "unexpected build tool" >&2\nexit 99\n');
      chmodSync(path, 0o755);
    }
    const host = join(temp, 'backend');
    copyFileSync('/bin/true', host);
    chmodSync(host, 0o755);
    copyFileSync('/bin/true', join(plugin, 'libopenless.so'));
    writeFileSync(join(plugin, 'openless.conf'), '[Addon]\nName=fixture\n');
    for (const file of ['LICENSE', 'THIRD-PARTY.txt']) writeFileSync(join(temp, file), 'fixture');
    const output = join(temp, 'packages');
    const env = {
      PATH: `${bin}:${process.env.PATH}`,
      OPENLESS_LINUX_VERSION: version,
      OPENLESS_HOST_BINARY: host,
      OPENLESS_DESKTOP_BINARY: '/bin/true',
      OPENLESS_NOTICES_DIR: temp,
      OPENLESS_FCITX5_PLUGIN_ROOT: plugin,
      OPENLESS_SKIP_FCITX5_PLUGIN: '1',
      OPENLESS_PACKAGE_OUTPUT: output,
    };
    // CLI build works even when every UI input and GUI build override is absent.
    const cliEnv = {
      ...env,
      OPENLESS_DESKTOP_BINARY: '/does-not-exist',
      OPENLESS_FCITX5_PLUGIN_ROOT: '/does-not-exist',
      OPENLESS_SKIP_FCITX5_PLUGIN: '0',
    };
    success(run('bash', [join(scripts, 'package-linux.sh'), '--edition', 'cli'], cliEnv));
    const cliDeb = join(output, `OpenLess-CLI-Linux-${version}-x86_64.deb`);
    assert.equal(run('dpkg-deb', ['-f', cliDeb, 'Package']).stdout.trim(), 'openless-cli');
    const cliDeps = run('dpkg-deb', ['-f', cliDeb, 'Depends', 'Recommends']).stdout;
    assert.doesNotMatch(cliDeps, /qt|gtk|webkit|webengine|fcitx/i);
    const extracted = join(temp, 'extracted');
    success(run('dpkg-deb', ['-x', cliDeb, extracted]));
    assert.deepEqual(readdirSync(join(extracted, 'usr/lib/openless')), ['openless-cli']);
    assert.deepEqual(readdirSync(join(extracted, 'usr/share')), ['openless']);
    if (
      run('rpm', ['--version']).status === 0 &&
      readdirSync(output).some((name) => name.endsWith('.rpm'))
    ) {
      success(
        run('bash', [join(scripts, 'verify-linux-host-packages.sh'), '--edition', 'cli'], env),
      );
      const pristine = readFileSync(cliDeb);
      const repack = join(temp, 'repack');
      success(run('dpkg-deb', ['-R', cliDeb, repack]));
      const rewriteManifest = () =>
        success(
          run(
            'bash',
            ['-c', 'cd "$OPENLESS_PACKAGE_OUTPUT" && sha256sum ./*.deb ./*.rpm > SHA256SUMS'],
            env,
          ),
        );
      mkdirSync(join(repack, 'usr/lib/openless/web/dist'), { recursive: true });
      writeFileSync(join(repack, 'usr/lib/openless/web/dist/index.html'), 'forbidden GUI asset');
      success(run('dpkg-deb', ['--build', '--root-owner-group', repack, cliDeb]));
      rewriteManifest();
      const rejectedAsset = run(
        'bash',
        [join(scripts, 'verify-linux-host-packages.sh'), '--edition', 'cli'],
        env,
      );
      assert.notEqual(rejectedAsset.status, 0);
      assert.match(rejectedAsset.stderr, /Forbidden CLI payload/);
      rmSync(join(repack, 'usr/lib/openless/web'), { recursive: true });
      const control = join(repack, 'DEBIAN/control');
      writeFileSync(
        control,
        readFileSync(control, 'utf8').replace(/^Depends:.*$/m, 'Depends: fcitx5, libqt6core6'),
      );
      success(run('dpkg-deb', ['--build', '--root-owner-group', repack, cliDeb]));
      rewriteManifest();
      assert.notEqual(
        run('bash', [join(scripts, 'verify-linux-host-packages.sh'), '--edition', 'cli'], env)
          .status,
        0,
      );
      writeFileSync(cliDeb, pristine);
      rewriteManifest();
    }
    // Both editions survive in the same directory; default UI names stay stable.
    success(run('bash', [join(scripts, 'package-linux.sh'), '--edition', 'all'], env));
    const uiDeb = join(output, `OpenLess-Linux-${version}-x86_64.deb`);
    assert.equal(run('dpkg-deb', ['-f', uiDeb, 'Package']).stdout.trim(), 'openless');
    assert.equal(run('dpkg-deb', ['-f', cliDeb, 'Package']).stdout.trim(), 'openless-cli');
    const uiFiles = run('dpkg-deb', ['-c', uiDeb]).stdout;
    for (const path of [
      'usr/lib/openless/openless',
      'fcitx5/libopenless.so',
      'applications/openless.desktop',
      'extensions/openless@openless.top/extension.js',
    ]) {
      assert.ok(uiFiles.includes(path), path);
    }
    success(
      run(
        'bash',
        ['-c', 'cd "$OPENLESS_PACKAGE_OUTPUT" && sha256sum --check --strict SHA256SUMS'],
        env,
      ),
    );
    const sums = readFileSync(join(output, 'SHA256SUMS'), 'utf8');
    assert.ok(sums.includes('OpenLess-CLI-Linux-') && sums.includes('OpenLess-Linux-'));
    if (readdirSync(output).filter((name) => name.endsWith('.rpm')).length === 2) {
      for (const tool of ['desktop-file-validate', 'appstreamcli']) {
        writeFileSync(join(bin, tool), '#!/bin/sh\nexit 0\n');
        chmodSync(join(bin, tool), 0o755);
      }
      success(
        run('bash', [join(scripts, 'verify-linux-host-packages.sh'), '--edition', 'all'], env),
      );
    }
    // No --edition flag preserves legacy UI-only output.
    success(run('bash', [join(scripts, 'package-linux.sh')], env));
    assert.equal(readdirSync(output).filter((name) => name.endsWith('.deb')).length, 1);
    assert.equal(run('dpkg-deb', ['-f', uiDeb, 'Package']).stdout.trim(), 'openless');
    if (readdirSync(output).some((name) => name.endsWith('.rpm'))) {
      success(run('bash', [join(scripts, 'verify-linux-host-packages.sh')], env));
    }
    // Single-format output must not invoke the other distro's packager.
    success(
      run(
        'bash',
        [join(scripts, 'package-linux.sh'), '--edition', 'cli', '--formats', 'deb'],
        cliEnv,
      ),
    );
    assert.equal(readdirSync(output).filter((name) => name.endsWith('.rpm')).length, 0);
    success(
      run(
        'bash',
        [join(scripts, 'verify-linux-host-packages.sh'), '--edition', 'cli', '--formats', 'deb'],
        env,
      ),
    );
    if (run('rpmbuild', ['--version']).status === 0) {
      writeFileSync(join(bin, 'dpkg-deb'), '#!/bin/sh\necho "unexpected deb tool" >&2\nexit 99\n');
      chmodSync(join(bin, 'dpkg-deb'), 0o755);
      success(
        run(
          'bash',
          [join(scripts, 'package-linux.sh'), '--edition', 'cli', '--formats=rpm'],
          cliEnv,
        ),
      );
      assert.equal(readdirSync(output).filter((name) => name.endsWith('.deb')).length, 0);
      success(
        run(
          'bash',
          [join(scripts, 'verify-linux-host-packages.sh'), '--edition', 'cli', '--formats=rpm'],
          env,
        ),
      );
      rmSync(join(bin, 'dpkg-deb'));
    }

    assert.doesNotMatch(uiFiles, /openless-(qt|gtk|linux-web)|web\/dist/);
    console.log('Linux native and headless package payloads verified');
  }
} finally {
  rmSync(temp, { recursive: true, force: true });
}
