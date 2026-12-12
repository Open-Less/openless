#!/usr/bin/env python3
"""Fail-closed final APK/HAP/ZIP or unpacked-package consistency gate.
Usage: --package app.apk --manifest release-ime.json --capabilities runtime.json
Manifest must be produced/approved from the FINAL artifact by the release coordinator,
not from source presence. Hashes cover every native library and rime resource, and the
runtime snapshot must come from that installed artifact after create_exact. Epochs are
never accepted as resource content hashes. No build, network, AOCI or upload is performed.
"""
import argparse
import contextlib
import hashlib
import json
import re
import shutil
import subprocess
import tempfile
import zipfile
from pathlib import Path, PurePosixPath

REQUIRED = {'protocol', 'core_revision', 'core_source_id', 'core_dirty',
            'rime.available', 'rime.revision', 'rime.schema', 'rime.resource_digest',
            'rime.candidate_query'}
EXPORTS = {'openless_ime_actor_live_call', 'openless_ime_rime_identity',
           'openless_ime_rime_acquire', 'openless_ime_rime_release',
           'openless_rime_request', 'openless_rime_free', 'openless_rime_bind_identity'}


def relevant(name):
    return bool(re.search(r'\.(so(?:\.\d+)*|dll|dylib)$', name) or
                'rime' in PurePosixPath(name).parts or 'rime-prebuilt' in PurePosixPath(name).parts)


def check(package, manifest, capabilities):
    expected = manifest['files']
    requirements = manifest['requirements']
    assert manifest['format'] == 1 and REQUIRED <= requirements.keys(), 'manifest protocol requirements incomplete'
    assert requirements['protocol'] == 1 and requirements['rime.available'] is True
    assert requirements['rime.revision'] == '1.17.0'
    assert requirements['rime.schema'] == 'openless_pinyin_exact'
    assert requirements['rime.candidate_query'] == 'librime-1.17.0-cxx-span-v1'
    assert re.fullmatch(r'sha1:[0-9a-f]{40}', requirements['rime.resource_digest']), 'content digest required, not epoch'
    assert re.fullmatch(r'[0-9a-f]{16}', requirements['core_source_id']), 'core source content identity required'
    assert capabilities.get('compatible') is True and not capabilities.get('missing'), 'runtime incompatible'
    for key, wanted in requirements.items():
        actual = capabilities
        for part in key.split('.'):
            actual = actual[part]
        assert actual == wanted, f'runtime mismatch: {key}'
    with contextlib.ExitStack() as stack:
        if package.is_dir():
            files = {p.relative_to(package).as_posix() for p in package.rglob('*')
                     if p.is_file() and relevant(p.relative_to(package).as_posix())}
            def open_file(name): return (package/name).open('rb')
        else:
            archive = stack.enter_context(zipfile.ZipFile(package))
            names = archive.namelist()
            assert len(names) == len(set(names)), 'duplicate archive entries'
            assert all(not n.startswith('/') and '..' not in PurePosixPath(n).parts for n in names), 'unsafe archive path'
            files = {n for n in names if relevant(n) and not n.endswith('/')}
            def open_file(name): return archive.open(name)
        assert files and files == set(expected), f'package inventory mismatch: missing={set(expected)-files}, extra={files-set(expected)}'
        assert any('rime' in p and not p.endswith('.so') for p in files), 'Rime resources absent'
        exports = set()
        # Stream potentially huge grammar/dictionary resources; only stage native libraries.
        with tempfile.TemporaryDirectory(prefix='ime-package-check-') as temp:
            for index, name in enumerate(sorted(files)):
                with open_file(name) as stream:
                    digest = hashlib.file_digest(stream, 'sha256').hexdigest()
                assert digest == expected[name]['sha256'], f'content mismatch: {name}'
                if re.search(r'\.so(?:\.\d+)*$', name):
                    path = Path(temp) / f'{index}.so'
                    with open_file(name) as stream, path.open('wb') as output:
                        shutil.copyfileobj(stream, output)
                    symbols = subprocess.check_output(['readelf', '--dyn-syms', '--wide', str(path)], text=True)
                    exports.update(line.split()[-1].split('@')[0] for line in symbols.splitlines()
                                   if len(line.split()) >= 8 and line.split()[6] != 'UND' and line.split()[4] in ('GLOBAL', 'WEAK'))
        assert EXPORTS <= exports, f'final native ABI missing: {EXPORTS-exports}'
        return len(files)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--package', required=True, type=Path)
    parser.add_argument('--manifest', required=True, type=Path)
    parser.add_argument('--capabilities', required=True, type=Path)
    args = parser.parse_args()
    count = check(args.package, json.loads(args.manifest.read_text()), json.loads(args.capabilities.read_text()))
    print(f'PASS: {count} final native/resource files, content hashes, ABI and runtime protocol identity')


if __name__ == '__main__':
    main()
