#!/usr/bin/env python3
"""Stage the Harmony default ASR model pinned by PR #1544's ModelCatalog."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def verified(path, spec):
    if not path.is_file() or path.stat().st_size != spec['size']:
        return False
    digest = hashlib.sha256()
    with path.open('rb') as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b''):
            digest.update(chunk)
    return digest.hexdigest() == spec['sha256']


def stage(project, cache_root):
    manifest = json.loads(Path(__file__).with_name('default-offline-model.json').read_text())
    relative = Path(manifest['runtime']) / manifest['id']
    dest = project / 'entry/src/main/resources/rawfile/models' / relative
    cache = Path(os.environ.get('OPENLESS_HARMONY_OFFLINE_MODEL_CACHE',
                                cache_root / 'harmony/models' / relative))
    legacy = cache_root / 'agent/scratch/asr-ab/zh'
    cache.mkdir(parents=True, exist_ok=True)
    dest.parent.mkdir(parents=True, exist_ok=True)
    # Keep abandoned temporary files out of rawfile even after a killed build.
    with tempfile.TemporaryDirectory(prefix='.offline-model-', dir=project) as temp:
        staging = Path(temp) / manifest['id']
        staging.mkdir()
        for spec in manifest['files']:
            name = spec['name']
            output = staging / name
            for source in (cache / name, cache / spec['cacheName'], legacy / spec['cacheName']):
                if verified(source, spec):
                    shutil.copyfile(source, output)
                    break
            else:
                url = f"https://huggingface.co/{manifest['repository']}/resolve/{manifest['revision']}/{name}"
                subprocess.run(['curl', '--fail', '--location', '--retry', '3',
                                '--connect-timeout', '20', '--max-time', '300',
                                '--output', str(output), url], check=True)
            if not verified(output, spec):
                raise SystemExit(f'offline model size/SHA-256 mismatch: {name}')
            if not verified(cache / name, spec):
                with tempfile.NamedTemporaryFile(dir=cache, delete=False) as temp_file:
                    temp_path = Path(temp_file.name)
                try:
                    shutil.copyfile(output, temp_path)
                    temp_path.replace(cache / name)
                finally:
                    temp_path.unlink(missing_ok=True)
        runtime_files = [{key: spec[key] for key in ('name', 'size', 'sha256')} for spec in manifest['files']]
        (staging / 'manifest.json').write_text(json.dumps(runtime_files) + '\n')
        shutil.copyfile(Path(__file__).with_name('LICENSE-APACHE-2.0'), staging / 'LICENSE-APACHE-2.0')
        (staging / 'NOTICE.txt').write_text(
            f"Zipformer 14M Streaming (zh) — {manifest['license']}\n"
            f"Model source: https://huggingface.co/{manifest['repository']}/tree/{manifest['revision']}\n",
            encoding='utf-8',
        )
        if dest.exists():
            shutil.rmtree(dest)
        staging.rename(dest)
    print(f"Staged Harmony offline model: {relative} ({sum(f['size'] for f in manifest['files']):,} bytes)")


if __name__ == '__main__':
    stage(*map(Path, sys.argv[1:]))
