#!/usr/bin/env python3
"""Verify every Core double-pinyin syllable against locked official Rime algebra.
No third-party schema/dictionary is written into the checkout; no Cargo env overrides.
"""
import importlib.util
import os
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
APP = ROOT / 'openless-all/app'
spec = importlib.util.spec_from_file_location('assets', APP / 'scripts/ime-assets.py')
assets = importlib.util.module_from_spec(spec)
spec.loader.exec_module(assets)


def algebra(schema, syllable):
    block = schema.split('  algebra:', 1)[1].split('\ntranslator:', 1)[0]
    codes = {syllable}
    for line in block.splitlines():
        line = line.strip()
        if not line.startswith('- '):
            continue
        rule = line[2:].split('  #', 1)[0].strip().strip('"\'')
        op, *parts = rule.split('/')
        if op == 'erase':
            codes = {c for c in codes if not re.search(parts[0], c)}
        elif op in ('xform', 'derive'):
            replacement = re.sub(r'\$(\d)', r'\\g<\1>', parts[1])
            updated = {re.sub(parts[0], replacement, c) for c in codes}
            codes = codes | updated if op == 'derive' else updated
        elif op == 'xlit':
            codes = {c.translate(str.maketrans(parts[0], parts[1])) for c in codes}
        else:
            raise AssertionError('Unsupported official algebra: ' + rule)
    return sorted(codes)


if __name__ == '__main__':
    source = (APP / 'crates/openless-core/src/ime_pro.rs').read_text()
    block = source.split('const ROWS:', 1)[1].split('];', 1)[0]
    syllables = ' '.join(re.findall(r'"([a-z ]+)"', block)).split()
    assert len(syllables) > 400
    rows = []
    for scheme, suffix in [('flypy', '_flypy'), ('natural', ''), ('microsoft', '_mspy'),
                           ('abc', '_abc'), ('pyjj', '_pyjj'), ('ziguang', '_st')]:
        schema = assets.fetch('double_pinyin' + suffix + '.schema.yaml').read_text()
        for syllable in syllables:
            codes = algebra(schema, syllable)
            rows.append(f'{scheme}\t{syllable}\t{",".join(codes)}\n')
    assets.CACHE.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=assets.CACHE) as directory:
        oracle = Path(directory) / 'double-pinyin.tsv'
        oracle.write_text(''.join(rows))
        subprocess.run(['cargo', 'test', '--manifest-path', str(APP / 'Cargo.toml'),
                        '-p', 'openless-core', '--locked', '-j', '2', '--lib',
                        'official_double_pinyin_oracle', '--', '--ignored'], check=True,
                       env={**os.environ, 'IME_DOUBLE_PINYIN_ORACLE': str(oracle)})
    print(f'PASS: {len(rows)} official schema/syllable checks (SHA-256 verified)')
