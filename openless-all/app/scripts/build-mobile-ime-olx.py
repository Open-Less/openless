#!/usr/bin/env python3
"""Compile and stage only the pinned Rime Ice base, characters and English packs offline."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import tempfile

HERE = Path(__file__).resolve().parent
COMPILER = runpy.run_path(str(HERE / 'ime-native.py'))
PACKS = ('base', 'characters', 'english')
CACHE_NAMES = {'base': 'base.yaml', 'characters': '8105.yaml', 'english': 'en.dict.yaml'}
NOTICES = HERE.parent / 'crates/openless-core/src/ime_host_bridge/data'


def generate(output, source_dir=None, cache=None):
    """Verify every local source before writing. Never fetch or accept extra packs."""
    allowed = {name + '.olx' for name in PACKS}
    unexpected = sorted(p.name for p in output.glob('*.olx') if p.name not in allowed)
    if unexpected:
        raise ValueError('Unapproved OLX packs in staging output: ' + ', '.join(unexpected))
    cache = cache or Path(os.environ.get('OPENLESS_CACHE_ROOT', '/data-win/openless-cache')) / 'ime-assets'
    sources = {}
    for name in PACKS:
        _, _, upstream, digest = COMPILER['SOURCES'][name]
        path = source_dir / (name + '.yaml') if source_dir else cache / digest / CACHE_NAMES[name]
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f'{name}: source digest mismatch: {path}')
        sources[name] = (data, upstream, digest)
    # Compile everything before changing staging output, including on cache-hit builds.
    files = {}
    lock = {}
    for name, (data, upstream, digest) in sources.items():
        kind = COMPILER['SOURCES'][name][0]
        pack = COMPILER['compile_pack'](kind, COMPILER['table'](data.decode('utf-8-sig')))
        files[name + '.olx'] = pack
        # Preserve original comments, contributor attribution and corresponding source.
        files['native-source-' + name + '.yaml'] = data
        lock[name] = {'source': upstream, 'sha256': digest,
                      'output_sha256': hashlib.sha256(pack).hexdigest(), 'license': 'GPL-3.0'}
    runtime = {name: {'output_sha256': row['output_sha256']} for name, row in lock.items()}
    files['native-olx-sources.json'] = (json.dumps(runtime, sort_keys=True, indent=2) + '\n').encode()
    files['native-olx-provenance.json'] = (json.dumps(lock, sort_keys=True, indent=2) + '\n').encode()
    files['native-olx-RIME-LICENSE'] = (NOTICES / 'RIME-LICENSE').read_bytes()
    files['native-olx-NOTICE.md'] = (HERE / 'mobile-ime-olx.md').read_bytes()
    # Existing TSV attribution remains available alongside the new OLX-specific notice.
    files['native-lexicon-README.md'] = (NOTICES / 'README.md').read_bytes()
    files['native-lexicon-CC-BY-SA-4.0.txt'] = (NOTICES / 'CC-BY-SA-4.0.txt').read_bytes()
    output.mkdir(parents=True, exist_ok=True)
    for name, data in sorted(files.items()):
        with tempfile.NamedTemporaryFile(dir=output, delete=False) as stream:
            temporary = Path(stream.name)
            try:
                stream.write(data)
                stream.close()
                temporary.replace(output / name)
            finally:
                temporary.unlink(missing_ok=True)
    manifest = sorted(p.name for p in output.iterdir() if p.is_file() and p.name != 'manifest.json')
    (output / 'manifest.json').write_text(json.dumps(manifest) + '\n', encoding='utf-8')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--source-dir', type=Path,
                        default=Path(os.environ['OPENLESS_IME_OLX_SOURCE_DIR'])
                        if os.environ.get('OPENLESS_IME_OLX_SOURCE_DIR') else None,
                        help='local base.yaml, characters.yaml and english.yaml, checked against the source lock')
    args = parser.parse_args()
    generate(args.output, args.source_dir)


if __name__ == '__main__':
    main()
