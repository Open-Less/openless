#!/usr/bin/env python3
"""Seal an all-platform Beta, or time a new source commit through public readback."""
import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import tempfile
import time
from xml.etree import ElementTree
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import urlopen

spec = importlib.util.spec_from_file_location('mirror', Path(__file__).with_name('mirror-oss.py'))
mirror = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mirror)
PROOF = mirror.BETA_PROOF


def git(*args):
    return subprocess.check_output(['git', *args], text=True).strip()


def source_version(sha):
    try:
        state = json.loads(git('show', f'{sha}:version.json'))
        if isinstance(state, dict) and state.get('version') and state.get('revision'):
            return str(state['version']).strip(), str(state['revision']).strip()
    except (subprocess.CalledProcessError, ValueError, json.JSONDecodeError):
        pass
    return git('show', f'{sha}:VERSION'), git('show', f'{sha}:platforms/linux/host/package-revision')


def source_release(sha):
    if not re.fullmatch(r'[0-9a-f]{40}', sha):
        raise ValueError('Expected a full source commit SHA')
    version, revision = source_version(sha)
    if not re.fullmatch(r'\d+\.\d+\.\d+-Beta\.\d+(?:\+[0-9A-Za-z.-]+)?', version):
        raise ValueError(f'Expected a Beta source version, got {version}')
    release_version = version.split('+', 1)[0]
    tag = f'v{release_version}-tauri'
    required = {f'OpenLess_{version}_{arch}.dmg' for arch in ('aarch64', 'x64')}
    required.update(f'OpenLess_{arch}.app.tar.gz' for arch in ('aarch64', 'x86_64'))
    required.update(f'OpenLess-Linux-{release_version}-{revision}-x86_64.{ext}' for ext in ('deb', 'rpm'))
    required.update([f'OpenLess_{version}_x64-setup.exe', f'OpenLess_{version}_ios_arm64-{sha[:8]}-signed.ipa',
                     mirror.SIGNATURE_INDEX])
    return tag, required


def inventory(directory, required):
    hashes = {}
    for line in (directory / 'SHA256SUMS').read_text().splitlines():
        match = re.fullmatch(r'([a-f0-9]{64}) +\*?([a-zA-Z0-9][a-zA-Z0-9_.+-]*)', line)
        if not match or match[2] in hashes or match[2] in ('SHA256SUMS', PROOF):
            raise ValueError(f'Invalid release inventory entry: {line}')
        hashes[match[2]] = match[1]
    missing = required - hashes.keys()
    if missing:
        raise ValueError(f'Missing Beta deliverables: {sorted(missing)}')
    return hashes


def proof_comment(tag, sha):
    return f'OpenLess Beta {tag} source {sha}'


def verify_public_tag(tag, sha):
    if mirror.public_tag_commit(mirror.DEFAULT_REPO, tag) != sha:
        raise ValueError('Public tag does not resolve to the measured source commit')


def public_key(sha, path):
    encoded = git('show', f'{sha}:apps/desktop/updater.pub')
    path.write_bytes(base64.b64decode(encoded, validate=True))


def updater_manifests(directory, tag, date, output, key, digests):
    def verify(payload, signature):
        detached = key.parent / 'updater.minisig'
        detached.write_bytes(base64.b64decode(signature, validate=True))
        subprocess.run(['minisign', '-Vqm', payload, '-p', key, '-x', detached], check=True)
    mirror.generate_manifests(directory, tag, 'beta', date, output, verify, mirror.DEFAULT_CDN_BASE, digests)


def seal(directory, sha):
    tag, required = source_release(sha)
    hashes = inventory(directory, required)
    files = {p.name for p in directory.iterdir() if p.is_file()} - {'SHA256SUMS', PROOF}
    if files != hashes.keys():
        raise ValueError('A full fresh Beta must contain every signed inventory entry in this build')
    with tempfile.TemporaryDirectory() as scratch:
        private = Path(scratch) / 'key'
        encoded_key = ''.join(os.environ.pop('TAURI_SIGNING_PRIVATE_KEY').split())
        private.write_bytes(base64.b64decode(encoded_key, validate=True))
        public = Path(scratch) / 'public'
        public_key(sha, public)
        subprocess.run(['minisign', '-Sm', directory / 'SHA256SUMS', '-s', private, '-x', directory / PROOF,
                        '-t', proof_comment(tag, sha)], input=os.environ.pop('TAURI_SIGNING_PRIVATE_KEY_PASSWORD', '') + '\n',
                       text=True, check=True)
        mirror.verify_beta_proof(directory, public, tag, sha)


def activate(directory, sha):
    tag, required = source_release(sha)
    verify_public_tag(tag, sha)
    bucket = os.environ['OSS_BUCKET']
    if not bucket or not os.environ['RCLONE_CONFIG_OSS_ACCESS_KEY_ID'] or not os.environ['RCLONE_CONFIG_OSS_SECRET_ACCESS_KEY']:
        raise ValueError('Missing OSS release credentials')
    repo = mirror.DEFAULT_REPO
    def api(*args):
        return json.loads(subprocess.check_output(['gh', 'api', *args]))
    pages = api('--paginate', '--slurp', f'repos/{repo}/releases?per_page=100')
    releases = [r for page in pages for r in page]
    release, = [r for r in releases if r['tag_name'] == tag]
    if release['tag_name'] != tag or not release['prerelease']:
        raise ValueError('Expected a Beta prerelease')
    newest = mirror.select_releases(releases, 'beta').get('beta')
    if newest and newest['tag_name'] != tag and mirror.release_sort_key(newest) >= mirror.release_sort_key(release):
        raise ValueError(f'Newer Beta is already public: {newest["tag_name"]}')
    digests = inventory(directory, required)
    digests.update({name: mirror.file_digest(directory / name) for name in ('SHA256SUMS', PROOF)})
    with tempfile.TemporaryDirectory() as scratch:
        key = Path(scratch) / 'public'
        public_key(sha, key)
        mirror.verify_beta_proof(directory, key, tag, sha)
        manifests = Path(scratch) / 'updates'
        updater_manifests(directory, tag, '', manifests, key, digests)
        def stage_github():
            if release['draft']:
                files = [directory / name for name in sorted(digests)]
                subprocess.run(['gh', 'release', 'upload', tag, '--repo', repo, '--clobber', *files], check=True)
            assets = api(f'repos/{repo}/releases/{release["id"]}/assets?per_page=100')
            if {a['name']: a['digest'] for a in assets} != {n: 'sha256:' + h for n, h in digests.items()}:
                raise ValueError('GitHub release assets differ from the signed checksums')

        with ThreadPoolExecutor(max_workers=2) as pool:
            github = pool.submit(stage_github)
            objects = pool.submit(mirror.rclone_copy_dir, directory, f'oss:{bucket}/releases/{tag}',
                                  'public, max-age=31536000, immutable', 3600, immutable=True)
            github.result()
            objects.result()
        if release['draft']:
            release = api(f'repos/{repo}/releases/{release["id"]}', '--method', 'PATCH',
                          '-F', 'draft=false', '-F', 'prerelease=true', '-f', 'make_latest=false')
        if release['draft'] or not release['published_at']:
            raise ValueError('GitHub did not publish this Beta')
        for path in manifests.glob('*.json'):
            doc = json.loads(path.read_bytes())
            doc['pub_date'] = release['published_at']
            path.write_text(json.dumps(doc, indent=2) + '\n')
        mirror.rclone_copy_dir(manifests, f'oss:{bucket}/updates/beta', mirror.BETA_CACHE_CONTROL, 180)


def wait_for(get, deadline):
    while True:
        try:
            value = get()
            if value is not None:
                return value
        except HTTPError as error:
            if error.code not in (404, 408, 429, 500, 502, 503, 504):
                raise
        except (URLError, TimeoutError):
            pass
        if time.monotonic() >= deadline:
            raise TimeoutError('Timed out waiting for the public Beta')
        time.sleep(2)


def linux_discovers(tag):
    repo_url = f'https://github.com/{mirror.DEFAULT_REPO}'
    try:
        with urlopen(f'{mirror.DEFAULT_CDN_BASE}/updates/beta/latest-linux-x86_64-beta.json', timeout=15) as response:
            version = json.load(response).get('version')
    except HTTPError as error:
        if error.code != 404:
            raise
        # Match the Linux host's public Atom fallback and first usable entry.
        with urlopen(f'{repo_url}/releases.atom', timeout=15) as response:
            feed = ElementTree.parse(response)
        for entry in feed.findall('{*}entry'):
            published = entry.findtext('{*}id', '').rsplit('/', 1)[-1]
            link = entry.find('{*}link[@rel="alternate"]')
            if re.fullmatch(r'v\d[^/]*-tauri', published) and link is not None:
                return time.monotonic() if published == tag and link.get('href') == f'{repo_url}/releases/tag/{tag}' else None
        return None
    if not isinstance(version, str) or version.split('+', 1)[0] != mirror.tag_version(tag):
        return None
    # Existing clients construct this URL for a 200 Linux manifest. Verify
    # its actual redirect destination before reporting a usable download page.
    with urlopen(f'{repo_url}/releases/tag/v{quote(version)}', timeout=15) as page:
        return time.monotonic() if page.geturl() == f'{repo_url}/releases/tag/{tag}' else None


def observe(sha, deadline, start=None):
    tag, required = source_release(sha)
    repo = mirror.DEFAULT_REPO
    cdn = mirror.DEFAULT_CDN_BASE
    download = f'https://github.com/{repo}/releases/download/{tag}'
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch)
        def fetch_proof():
            with urlopen(f'{download}/{PROOF}', timeout=10) as response:
                return time.monotonic() if response.read(1) else None
        release_seen = wait_for(fetch_proof, deadline)
        verify_public_tag(tag, sha)
        with urlopen(f'https://api.github.com/repos/{repo}/releases/tags/{tag}', timeout=20) as response:
            release = json.load(response)
        if release['draft'] or not release['prerelease'] or release['tag_name'] != tag:
            raise ValueError('Expected the public GitHub prerelease for this tag')
        stage = root / 'github'
        stage.mkdir()
        published = {}
        for asset in release['assets']:
            name = asset['name']
            digest = asset.get('digest') or ''
            if not re.fullmatch(r'[a-zA-Z0-9][a-zA-Z0-9_.+-]*', name) or name in published or not re.fullmatch(r'sha256:[0-9a-f]{64}', digest):
                raise ValueError(f'Invalid public asset metadata for {name!r}')
            published[name] = digest[7:]
        key = root / 'public'
        public_key(sha, key)
        expected = root / 'manifests'

        def check_asset(item):
            name, wanted = item
            def get():
                with urlopen(f'{cdn}/releases/{tag}/{quote(name)}', timeout=45) as response:
                    checksum = hashlib.sha256()
                    for block in iter(lambda: response.read(1024 * 1024), b''):
                        checksum.update(block)
                if checksum.hexdigest() != wanted:
                    raise ValueError(f'Public CDN digest mismatch for {name}')
                return True
            wait_for(get, deadline)

        def check_manifest(path):
            wanted = json.loads(path.read_bytes())
            def get():
                with urlopen(f'{cdn}/updates/beta/{path.name}', timeout=10) as response:
                    actual = json.load(response)
                return time.monotonic() if actual == wanted else None
            return wait_for(get, deadline)

        def listed_beta():
            with urlopen(f'https://api.github.com/repos/{repo}/releases?per_page=30', timeout=15) as response:
                latest = mirror.select_releases(json.load(response), 'beta').get('beta')
            return time.monotonic() if latest and latest['tag_name'] == tag else None

        with ThreadPoolExecutor(max_workers=8) as pool:
            listed = pool.submit(wait_for, listed_beta, deadline)
            linux = pool.submit(wait_for, lambda: linux_discovers(tag), deadline)
            github = pool.submit(mirror.download_assets, release, repo, stage)
            cdn_assets = [pool.submit(check_asset, item) for item in published.items()]
            digests = github.result()
            mirror.verify_beta_proof(stage, key, tag, sha)
            hashes = inventory(stage, required)
            if digests != published or {k: v for k, v in digests.items() if k not in ('SHA256SUMS', PROOF)} != hashes:
                raise ValueError('Public GitHub files differ from the signed inventory')
            updater_manifests(stage, tag, release['published_at'], expected, key, digests)
            manifests = [pool.submit(check_manifest, p) for p in expected.glob('*.json')]
            for task in cdn_assets:
                task.result()
            manifests_seen = max(task.result() for task in manifests)
            discovery_seen = max(listed.result(), linux.result())
        elapsed = time.monotonic() - start if start is not None else None
        print(json.dumps(dict(source=sha, tag=tag, verified_assets=len(digests), verified_manifests=len(manifests),
                              github_observed_seconds=release_seen-start if start is not None else None,
                              discovery_observed_seconds=discovery_seen-start if start is not None else None,
                              manifests_observed_seconds=manifests_seen-start if start is not None else None,
                              commit_to_verified_seconds=elapsed, within_30s=elapsed <= 30 if elapsed is not None else None)))
        return elapsed


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='action', required=True)
    for mode in ('seal', 'activate'):
        signing = sub.add_parser(mode)
        signing.add_argument('directory', type=Path)
        signing.add_argument('sha')
    check = sub.add_parser('observe')
    check.add_argument('sha')
    check.add_argument('--timeout', type=int, default=60)
    measure = sub.add_parser('measure', help='Commit staged product sources and run the delivery command under one clock')
    measure.add_argument('--timeout', type=int, default=7200)
    measure.add_argument('-m', '--message', required=True, help='Message for the new measured source commit')
    measure.add_argument('command', nargs=argparse.REMAINDER)
    args = parser.parse_args()
    if args.action == 'seal':
        seal(args.directory, args.sha)
    elif args.action == 'activate':
        activate(args.directory, args.sha)
    elif args.action == 'observe':
        observe(args.sha, time.monotonic() + args.timeout)
    else:
        cmd = args.command[1:] if args.command[:1] == ['--'] else args.command
        if not cmd:
            parser.error('Provide the command that delivers HEAD to the release branch and pushes its Beta tag')
        before = git('rev-parse', 'HEAD')
        edits = git('diff', '--cached', '--name-only', before, '--', 'apps', 'crates', 'platforms', 'shared', 'packaging').splitlines()
        if not any(not name.endswith('.md') for name in edits):
            parser.error('Stage a product source change before starting the measurement')
        start = time.monotonic()
        try:
            # Binding the newly created commit to this observation prevents a
            # switch to a previously built descendant from passing as a new release.
            nonce = secrets.token_hex(16)
            subprocess.run(['git', 'commit', '-m', args.message, '-m', f'Beta-Measurement: {nonce}'], check=True)
            after = git('rev-parse', 'HEAD')
            if git('rev-parse', f'{after}^') != before or f'Beta-Measurement: {nonce}' not in git('log', '-1', '--format=%B', after).splitlines():
                raise ValueError('Unexpected source commit while measuring')
            tag, _ = source_release(after)
            subprocess.run(cmd, check=True, env={**os.environ, 'OPENLESS_RELEASE_SHA': after, 'OPENLESS_RELEASE_TAG': tag})
            elapsed = observe(after, start + args.timeout, start)
        except Exception as error:
            print(json.dumps(dict(verified=False, within_30s=False, elapsed_seconds=time.monotonic()-start,
                                  reason=str(error))), file=sys.stderr)
            sys.exit(1)
        sys.exit(0 if elapsed <= 30 else 2)
