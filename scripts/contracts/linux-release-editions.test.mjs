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
import { platformOutputPaths } from '../cicd/lib/artifacts.mjs';
import { DESKTOP_ROOT, REPO_ROOT } from '../cicd/lib/context.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const scripts = join(root, 'platforms/linux/scripts');
const temp = mkdtempSync(join(tmpdir(), 'openless-editions-'));
const run = (command, args, env = {}) =>
  spawnSync(command, args, {
    encoding: 'utf8',
    env: { ...process.env, ...env },
    timeout: 120_000,
  });
const success = (result) => assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
const archContracts = {
  x86_64: { deb: 'amd64', machine: 62, other: 'aarch64' },
  aarch64: { deb: 'arm64', machine: 183, other: 'x86_64' },
};
try {
  // Linux custom target / package override and default paths share one resolver.
  const linuxTarget = join(temp, 'linux-target');
  const linuxPkgOut = join(temp, 'linux-pkgs');
  assert.ok(platformOutputPaths('linux', { mode: 'release', env: { CARGO_TARGET_DIR: linuxTarget } })
    .includes(join(linuxTarget, 'linux-host-packages', '*.deb')));
  assert.ok(platformOutputPaths('linux', { mode: 'release', env: { CARGO_TARGET_DIR: linuxTarget, OPENLESS_PACKAGE_OUTPUT: linuxPkgOut } })
    .includes(join(linuxPkgOut, '*.deb')));
  const linuxDefault = platformOutputPaths('linux', { mode: 'release', env: {} });
  assert.ok(linuxDefault.includes(join(DESKTOP_ROOT, 'linux', 'target', 'release', 'openless')));
  assert.ok(linuxDefault.includes(join(REPO_ROOT, 'target', 'linux-host-packages', '*.deb')));
  assert.ok(platformOutputPaths('linux', { format: 'none' }).every((file) => file.endsWith('openless')));
  assert.ok(platformOutputPaths('linux', { format: 'rpm' }).every((file) => !file.endsWith('openless') && !file.endsWith('.deb')));

  for (const script of [
    'openless',
    'linux-package-arch.sh',
    'package-linux.sh',
    'verify-linux-host-packages.sh',
    'build-linux-packages.sh',
    'fedora-host-packages.sh',
  ]) {
    success(run('bash', ['-n', join(scripts, script)]));
  }
  success(run('bash', [join(scripts, 'package-linux.sh'), '--help']));
  assert.equal(run('bash', [join(scripts, 'package-linux.sh'), '--edition', 'bad']).status, 2);
  assert.equal(run('bash', [join(scripts, 'package-linux.sh'), '--edition']).status, 2);
  for (const script of ['package-linux.sh', 'verify-linux-host-packages.sh']) {
    assert.equal(run('bash', [join(scripts, script), '--formats', 'bad']).status, 2);
    assert.equal(run('bash', [join(scripts, script), '--formats']).status, 2);
  }

  // The shared architecture and ELF header checks can run without Linux package tools.
  const mockTools = join(temp, 'arch-tools');
  mkdirSync(mockTools);
  writeFileSync(join(mockTools, 'uname'), '#!/bin/sh\nprintf "%s\\n" "$TEST_LINUX_ARCH"\n', {
    mode: 0o755,
  });
  const checkArch = (arch, fixture) =>
    run(
      'bash',
      [
        '-euc',
        [
          'source "$1"',
          'linux_package_arch',
          'require_native_elf "$2"',
          'printf "%s\\n" "$LINUX_DEB_ARCH" "$LINUX_RUST_TARGET" "$LINUX_DEB_PLUGIN" "$LINUX_RPM_PLUGIN"',
        ].join('\n'),
        'check-arch',
        join(scripts, 'linux-package-arch.sh'),
        fixture,
      ],
      { PATH: `${mockTools}:${process.env.PATH}`, TEST_LINUX_ARCH: arch },
    );
  for (const [arch, { deb, machine, other }] of Object.entries(archContracts)) {
    const header = Buffer.alloc(64);
    Buffer.from([0x7f, 0x45, 0x4c, 0x46, 2, 1, 1]).copy(header);
    header.writeUInt16LE(3, 16);
    header.writeUInt16LE(machine, 18);
    const fixture = join(temp, `${arch}.elf`);
    writeFileSync(fixture, header);
    const accepted = checkArch(arch, fixture);
    success(accepted);
    assert.deepEqual(accepted.stdout.trim().split('\n'), [
      deb,
      `${arch}-unknown-linux-gnu`,
      `/usr/lib/${arch}-linux-gnu/fcitx5/libopenless.so`,
      '/usr/lib64/fcitx5/libopenless.so',
    ]);
    const wrongArch = checkArch(other, fixture);
    assert.notEqual(wrongArch.status, 0);
    assert.match(wrongArch.stderr, /Expected a 64-bit .* ELF/);
    const unsupported = checkArch('riscv64', fixture);
    assert.notEqual(unsupported.status, 0);
    assert.match(unsupported.stderr, /Unsupported Linux package architecture/);
  }
  if (process.platform !== 'linux' || run('dpkg-deb', ['--version']).status !== 0) {
    // /bin/true must be an ELF fixture; macOS supplies Mach-O even if dpkg is installed.
    console.log('SKIP: deb payload tests require Linux ELF fixtures and dpkg-deb');
  } else {
    const arch = run('uname', ['-m']).stdout.trim();
    const { deb: debArch, other } = archContracts[arch];
    const revision = readFileSync(
      join(root, 'platforms/linux/host/package-revision'),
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
    const foreignElf = join(temp, `${other}.elf`);
    const badPlugin = join(temp, 'wrong-plugin');
    mkdirSync(badPlugin);
    copyFileSync(foreignElf, join(badPlugin, 'libopenless.so'));
    for (const [edition, override] of [
      ['cli', { OPENLESS_HOST_BINARY: foreignElf }],
      ['ui', { OPENLESS_DESKTOP_BINARY: foreignElf }],
      ['ui', { OPENLESS_FCITX5_PLUGIN_ROOT: badPlugin }],
    ]) {
      const rejected = run(
        'bash',
        [join(scripts, 'package-linux.sh'), '--edition', edition, '--formats', 'deb'],
        { ...env, ...override },
      );
      assert.notEqual(rejected.status, 0);
      assert.match(rejected.stderr, /Expected a 64-bit .* ELF/);
    }
    success(run('bash', [join(scripts, 'package-linux.sh'), '--edition', 'cli'], cliEnv));
    const cliDeb = join(output, `OpenLess-CLI-Linux-${version}-${arch}.deb`);
    assert.equal(run('dpkg-deb', ['-f', cliDeb, 'Package']).stdout.trim(), 'openless-cli');
    assert.equal(run('dpkg-deb', ['-f', cliDeb, 'Architecture']).stdout.trim(), debArch);
    const cliDeps = run('dpkg-deb', ['-f', cliDeb, 'Depends', 'Recommends']).stdout;
    assert.doesNotMatch(cliDeps, /qt|gtk|webkit|webengine|fcitx/i);
    const extracted = join(temp, 'extracted');
    success(run('dpkg-deb', ['-x', cliDeb, extracted]));
    assert.deepEqual(readdirSync(join(extracted, 'usr/lib/openless')), ['openless-cli']);
    assert.deepEqual(readdirSync(join(extracted, 'usr/share')), ['openless']);
    {
      const format = readdirSync(output).some((name) => name.endsWith('.rpm')) ? 'all' : 'deb';
      const verify = [
        join(scripts, 'verify-linux-host-packages.sh'),
        '--edition',
        'cli',
        '--formats',
        format,
      ];
      success(run('bash', verify, env));
      const pristine = readFileSync(cliDeb);
      const repack = join(temp, 'repack');
      success(run('dpkg-deb', ['-R', cliDeb, repack]));
      const rewriteManifest = () =>
        success(
          run(
            'bash',
            [
              '-c',
              'shopt -s nullglob\ncd "$OPENLESS_PACKAGE_OUTPUT" && sha256sum ./*.deb ./*.rpm > SHA256SUMS',
            ],
            env,
          ),
        );
      mkdirSync(join(repack, 'usr/lib/openless/web/dist'), { recursive: true });
      writeFileSync(join(repack, 'usr/lib/openless/web/dist/index.html'), 'forbidden GUI asset');
      success(run('dpkg-deb', ['--build', '--root-owner-group', repack, cliDeb]));
      rewriteManifest();
      const rejectedAsset = run('bash', verify, env);
      assert.notEqual(rejectedAsset.status, 0);
      assert.match(rejectedAsset.stderr, /Forbidden CLI payload/);
      rmSync(join(repack, 'usr/lib/openless/web'), { recursive: true });
      const control = join(repack, 'DEBIAN/control');
      const pristineControl = readFileSync(control, 'utf8');
      writeFileSync(
        control,
        pristineControl.replace(/^Depends:.*$/m, 'Depends: fcitx5, libqt6core6'),
      );
      success(run('dpkg-deb', ['--build', '--root-owner-group', repack, cliDeb]));
      rewriteManifest();
      assert.match(run('bash', verify, env).stderr, /Forbidden dependency or payload match/);
      writeFileSync(
        control,
        pristineControl.replace(/^Architecture:.*$/m, `Architecture: ${archContracts[other].deb}`),
      );
      success(run('dpkg-deb', ['--build', '--root-owner-group', repack, cliDeb]));
      rewriteManifest();
      const rejectedArch = run('bash', verify, env);
      assert.notEqual(rejectedArch.status, 0);
      assert.match(rejectedArch.stderr, /Expected package architecture/);
      writeFileSync(control, pristineControl);
      const repackedCli = join(repack, 'usr/lib/openless/openless-cli');
      copyFileSync(foreignElf, repackedCli);
      chmodSync(repackedCli, 0o755);
      success(run('dpkg-deb', ['--build', '--root-owner-group', repack, cliDeb]));
      rewriteManifest();
      const rejectedElf = run('bash', verify, env);
      assert.notEqual(rejectedElf.status, 0);
      assert.match(rejectedElf.stderr, /Expected a 64-bit .* ELF/);
      writeFileSync(cliDeb, pristine);
      rewriteManifest();
    }
    // Both editions survive in the same directory; default UI names stay stable.
    // A private build umask must still produce executable maintainer scripts.
    success(run('bash', ['-c', 'umask 077 && exec bash "$@"', 'package',
      join(scripts, 'package-linux.sh'), '--edition', 'all'], env));
    const uiDeb = join(output, `OpenLess-Linux-${version}-${arch}.deb`);
    assert.equal(run('dpkg-deb', ['-f', uiDeb, 'Package']).stdout.trim(), 'openless');
    assert.equal(run('dpkg-deb', ['-f', uiDeb, 'Architecture']).stdout.trim(), debArch);
    assert.equal(run('dpkg-deb', ['-f', cliDeb, 'Package']).stdout.trim(), 'openless-cli');
    const uiFiles = run('dpkg-deb', ['-c', uiDeb]).stdout;
    for (const path of [
      'usr/lib/openless/openless',
      `usr/lib/${arch}-linux-gnu/fcitx5/libopenless.so`,
      'applications/openless.desktop',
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
    for (const tool of ['desktop-file-validate', 'appstreamcli']) {
      writeFileSync(join(bin, tool), '#!/bin/sh\nexit 0\n', { mode: 0o755 });
    }
    const rpms = readdirSync(output).filter((name) => name.endsWith('.rpm'));
    if (rpms.length > 0) {
      assert.equal(rpms.length, 2);
      for (const pkg of rpms) {
        assert.ok(pkg.endsWith(`-${arch}.rpm`));
        const rpmArch = run('rpm', ['-qp', '--queryformat', '%{ARCH}', join(output, pkg)]);
        success(rpmArch);
        assert.equal(rpmArch.stdout, arch);
      }
    }
    success(
      run(
        'bash',
        [
          join(scripts, 'verify-linux-host-packages.sh'),
          '--edition',
          'all',
          '--formats',
          rpms.length > 0 ? 'all' : 'deb',
        ],
        env,
      ),
    );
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

    const foreignPackage = join(output, `OpenLess-Linux-${version}-${other}.deb`);
    writeFileSync(foreignPackage, 'previous foreign package');
    success(
      run('bash', [join(scripts, 'package-linux.sh'), '--edition', 'all', '--formats', 'deb'], env),
    );
    assert.equal(readFileSync(foreignPackage, 'utf8'), 'previous foreign package');
    success(
      run(
        'bash',
        [join(scripts, 'verify-linux-host-packages.sh'), '--edition', 'all', '--formats', 'deb'],
        env,
      ),
    );

    assert.doesNotMatch(uiFiles, /openless-(qt|gtk|linux-web)|web\/dist/);
    console.log('Linux native and headless package payloads verified');
  }
} finally {
  rmSync(temp, { recursive: true, force: true });
}
