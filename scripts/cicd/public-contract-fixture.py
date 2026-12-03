import base64
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
from urllib.parse import unquote
from unittest.mock import patch


root = Path.cwd()
spec = importlib.util.spec_from_file_location('beta', root / 'scripts/cicd/lib/release/public-beta.py')
beta = importlib.util.module_from_spec(spec)
spec.loader.exec_module(beta)
cli = root / 'openless-all/app/node_modules/@tauri-apps/cli/tauri.js'
real_run = subprocess.run
with tempfile.TemporaryDirectory() as temporary:
    work = Path(temporary)
    os.chdir(work)
    secret = work / 'secret'
    real_run(['node', cli, 'signer', 'generate', '--ci', '-p', 'fixture', '-w', secret], check=True, stdout=subprocess.DEVNULL)
    for name, text in {'VERSION': '2.0.5-Beta.1', 'openless-all/linux/host/package-revision': '245',
                       'openless-all/macos/src-tauri/tauri.conf.json': json.dumps({'plugins': {'updater': {'pubkey': secret.with_suffix('.pub').read_text().strip()}}})}.items():
        dest = work / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(text)
    for args in [['init', '-q'], ['add', 'VERSION', 'openless-all'], ['-c', 'user.name=Fixture', '-c', 'user.email=fixture@localhost', 'commit', '-qm', 'source']]:
        real_run(['git', *args], check=True)
    sha = beta.git('rev-parse', 'HEAD')
    tag, required = beta.source_release(sha)
    real_run(['git', 'tag', tag], check=True)
    stage = work / 'stage'
    raw = work / 'raw'
    store = work / 'mirror'
    raw.mkdir()
    index = {'schema': 1, 'release_tag': tag, 'artifacts': {}}
    for name in sorted(required - {beta.mirror.SIGNATURE_INDEX}):
        file = raw / name
        file.write_bytes(f'{sha} {name}'.encode())
        if any(beta.re.fullmatch(pattern, name) for pattern in beta.mirror.UPDATER_TARGETS.values()):
            real_run(['node', cli, 'signer', 'sign', '--app-version', '2.0.5-Beta.1', str(file)],
                     env={**os.environ, 'TAURI_SIGNING_PRIVATE_KEY': secret.read_text().strip(), 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD': 'fixture'},
                     check=True, stdout=subprocess.DEVNULL)
            sig = raw / (name + '.sig')
            index['artifacts'][name] = {'size': file.stat().st_size, 'sha256': beta.mirror.file_digest(file), 'signature': sig.read_text().strip()}
    tools = work / 'tools'
    tools.mkdir()
    fake_gh = tools / 'gh'
    fake_gh.write_text('#!/bin/sh\n[ "$1 $2" = "release view" ] || exit 1\necho \'{"isDraft":true,"assets":[]}\'\n')
    fake_gh.chmod(0o755)
    real_run(['node', root / 'scripts/cicd/cli.mjs', 'release', 'publish', tag,
              '--artifacts-dir', raw, '--stage-dir', stage, '--updater-dir', work / 'staged-updates',
              '--aliases-dir', work / 'aliases', '--platforms', 'all'],
             env={**os.environ, 'OPENLESS_FULL_BETA': 'true', 'LINUX_ACCEPTED_RELEASE_TAG': tag,
                  'PATH': str(tools) + os.pathsep + os.environ['PATH']}, check=True)
    assert json.loads((stage / beta.mirror.SIGNATURE_INDEX).read_bytes())['artifacts'] == index['artifacts']
    assert not (work / 'aliases').exists() and not list((work / 'staged-updates').iterdir())
    os.environ.update(TAURI_SIGNING_PRIVATE_KEY=secret.read_text().strip(), TAURI_SIGNING_PRIVATE_KEY_PASSWORD='fixture')
    beta.seal(stage, sha)
    print('Tauri encrypted private key signs inventory with minisign, and the embedded updater key verifies it', flush=True)
    gh = work / 'assets'
    gh.mkdir()
    def metadata():
        return [{'name': p.name, 'size': p.stat().st_size, 'digest': 'sha256:' + beta.mirror.file_digest(p),
                 'browser_download_url': f'https://github.com/{beta.mirror.DEFAULT_REPO}/releases/download/{tag}/{p.name}'} for p in gh.iterdir()]
    release = {'id': 7, 'tag_name': tag, 'draft': True, 'prerelease': True, 'published_at': None}
    def run(argv, *a, **kw):
        if argv[:2] == ['git', 'ls-remote']:
            argv = [*argv[:2], str(work), *argv[3:]]
        if argv[0] == 'gh':
            if argv[1:3] == ['release', 'upload']:
                assert release['draft']
                for file in argv[argv.index('--clobber') + 1:]:
                    shutil.copy(file, gh)
                return subprocess.CompletedProcess(argv, 0)
            if '--paginate' in argv: out = [[release]]
            elif '--method' in argv:
                assert (store / tag / beta.PROOF).is_file()
                release.update(draft=False, published_at='2026-12-03T12:00:00Z'); out = release
            elif '/assets?' in argv[-1]: out = metadata()
            else: out = release
            return subprocess.CompletedProcess(argv, 0, stdout=json.dumps(out).encode())
        if argv[0] == 'curl':
            shutil.copy(gh / unquote(argv[-1].split('/')[-1]), argv[argv.index('-o') + 1]); return subprocess.CompletedProcess(argv, 0)
        return real_run(argv, *a, **kw)
    def copy(src, dest, policy, timeout, *, immutable=False):
        if dest.endswith('/beta'): assert not release['draft'] and 'must-revalidate' in policy and not immutable
        else: assert immutable
        shutil.copytree(src, store / dest.split('/')[-1], dirs_exist_ok=True)
    visible = {'linux': tag}
    def read(url, **kw):
        if url.endswith('latest-linux-x86_64-beta.json'):
            raise beta.HTTPError(url, 404, 'Not found', {}, None)
        if url.endswith('releases.atom'):
            name = visible['linux']
            text = f'<feed xmlns="http://www.w3.org/2005/Atom"><entry><id>tag:github.com,2008:Repository/123/{name}</id><link rel="alternate" href="https://github.com/Open-Less/openless/releases/tag/{name}"/></entry></feed>'
            return io.BytesIO(text.encode())
        if url.endswith('releases?per_page=30'): return io.BytesIO(json.dumps([release]).encode())
        if 'api.github.com' in url: return io.BytesIO(json.dumps({**release, 'assets': metadata()}).encode())
        path = gh if 'github.com' in url else store / ('beta' if '/updates/' in url else tag)
        return io.BytesIO((path / unquote(url.split('/')[-1])).read_bytes())
    os.environ.update(OSS_BUCKET='fixture', RCLONE_CONFIG_OSS_ACCESS_KEY_ID='fixture', RCLONE_CONFIG_OSS_SECRET_ACCESS_KEY='fixture')
    with patch.object(subprocess, 'run', side_effect=run), patch.object(beta.mirror, 'rclone_copy_dir', side_effect=copy), patch.object(beta, 'urlopen', side_effect=read):
        with patch.object(beta.mirror, 'rclone_copy_dir', side_effect=OSError('interrupted upload')):
            try: beta.activate(stage, sha)
            except OSError: assert release['draft'] and not (store/'beta').exists()
            else: raise AssertionError('Beta went public before both writers completed')
        beta.activate(stage, sha)
        beta.activate(stage, sha)
        visible['linux'] = 'v2.0.4-tauri'
        assert beta.linux_discovers(tag) is None
        visible['linux'] = tag
        beta.observe(sha, time.monotonic()+5)
        (store / tag / 'OpenLess_harmony_arm64.hap').write_bytes(b'corrupt')
        try: beta.observe(sha, time.monotonic()+5)
        except ValueError as exc: assert 'CDN digest mismatch' in str(exc)
        else: raise AssertionError('Corrupt public payload accepted')
        (gh / beta.PROOF).write_text((gh / beta.PROOF).read_text().replace(sha, 'a'*40))
        try: beta.observe(sha, time.monotonic()+5)
        except (subprocess.CalledProcessError, ValueError): pass
        else: raise AssertionError('Changed signed source accepted')
    print('Activation retry, both public inventories, rolling manifests, corrupt bytes and a forged source were checked')
    (work / 'openless-all/source.rs').write_text('pub const VERSION: u8 = 2;\n')
    real_run(['git', 'add', 'openless-all/source.rs'], check=True)
    identity = {**os.environ, 'GIT_AUTHOR_NAME': 'Fixture', 'GIT_COMMITTER_NAME': 'Fixture',
                'GIT_AUTHOR_EMAIL': 'fixture@localhost', 'GIT_COMMITTER_EMAIL': 'fixture@localhost'}
    measured = real_run(['python3', root / 'scripts/cicd/lib/release/public-beta.py', 'measure', '-m', 'measured edit', '--',
                         'python3', '-c', 'import os,subprocess; assert os.environ["OPENLESS_RELEASE_SHA"] == subprocess.check_output(["git","rev-parse","HEAD"],text=True).strip(); raise SystemExit(42)'],
                        env=identity, capture_output=True, text=True)
    failure = json.loads(measured.stderr.splitlines()[-1])
    assert measured.returncode == 1 and not failure['verified'] and failure['elapsed_seconds'] > 0
    assert '42' in failure['reason'] and 'Beta-Measurement: ' in beta.git('log', '-1', '--format=%B')
    print('Verified that the clock creates a fresh commit and reports unsuccessful delivery')
