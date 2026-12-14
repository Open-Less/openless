#!/usr/bin/env python3
"""Offline experiments only, NOT cleared for redistribution. No mobile build hook.

python3 scripts/ime-native.py /tmp/ime base characters english it wubi86 hot
To refresh hot, pass --hot-pin YYYY-MM-DD COMMIT SHA256 after reviewing
that daily JSON snapshot. Replace the hot slot, never append to base.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import struct
import tempfile
import urllib.request

HERE = Path(__file__).resolve().parent
SOURCES = json.loads((HERE / 'ime-native-sources.json').read_text())
KINDS = ['pinyin', 'english', 'wubi86', 'wubi98', 'domain', 'hot']


def fetch(name):
    _, _, path, digest = SOURCES[name]
    with urllib.request.urlopen('https://raw.githubusercontent.com/' + path, timeout=60) as response:
        data = response.read(64 << 20)
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f'{name}: source digest mismatch')
    return data.decode('utf-8-sig')


def table(source):
    for line in source.partition('\n...')[2].splitlines():
        if not line or line.startswith('#'):
            continue
        fields = line.split('\t')
        if len(fields) >= 2:
            weight = fields[2].strip().rstrip('%') if len(fields) > 2 else ''
            yield fields[0].strip(), fields[1].strip().lower(), int(weight) if weight.isdecimal() else 1


def readings():
    # Deterministic fallback only for unannotated overlays, not a polyphone model.
    best = {}
    for char, code, freq in table(fetch('characters')):
        best[char] = max(best.get(char, (0, '')), (freq, code))
    return {char: pair[1] for char, pair in best.items()}


def entries(kind, data, pronunciation):
    if kind == 'hot':
        rows = [(item['title'], 1) for item in json.loads(data)]
    elif kind == 'domain':
        rows = (line.split('\t') for line in data.splitlines() if '\t' in line)
    else:
        yield from table(data)
        return
    for word, weight in rows:
        word = word.strip()
        if all(c in pronunciation for c in word):
            yield word, ' '.join(pronunciation[c] for c in word), int(weight)


def compile_pack(kind, rows):
    # OLX1: kind, LE count, count+1 relative offsets, sorted postings.
    # Every trie node is an interval of postings sharing a byte prefix.
    pairs = {}
    for word, code, weight in rows:
        code = ' '.join(code.replace('ü', 'v').split())
        pattern = {'english': '[a-z]+', 'wubi86': '[a-z]{1,4}', 'wubi98': '[a-z]{1,4}'}.get(
            kind, '[a-z]+(?: [a-z]+)*')
        if not re.fullmatch(pattern, code) or len(code) > 96:
            continue
        if not word.isprintable() or not 0 < len(word.encode()) <= 256:
            continue
        key = (code, word)
        pairs[key] = min(0xffffffff, max(weight, pairs.get(key, 1)))
    if not pairs:
        raise ValueError(f'{kind}: no valid postings')
    index = bytearray(struct.pack('<4sBI', b'OLX1', KINDS.index(kind), len(pairs)))
    pool = bytearray()
    for (code, word), weight in sorted(pairs.items()):
        index.extend(struct.pack('<I', len(pool)))
        pool.extend(code.encode() + struct.pack('<BI', 0, weight) + word.encode())
    index.extend(struct.pack('<I', len(pool)))
    return index + pool


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    parser.add_argument('packs', choices=SOURCES, nargs='+')
    parser.add_argument('--hot-pin', nargs=3, metavar=('DATE', 'COMMIT', 'SHA256'))
    args = parser.parse_args()
    if args.hot_pin:
        day, commit, digest = args.hot_pin
        if ('hot' not in args.packs or not re.fullmatch(r'\d{4}-\d{2}-\d{2}', day)
                or not re.fullmatch('[a-f0-9]{40}', commit)
                or not re.fullmatch('[a-f0-9]{64}', digest)):
            parser.error('hot requires a daily snapshot, full commit and SHA256')
        repo = SOURCES['hot'][2].split('/', 2)[:2]
        SOURCES['hot'][2:] = ['/'.join([*repo, commit, 'raw', day + '.json']), digest]
    out = args.output.resolve()
    if out.is_relative_to(HERE.parents[2]) or any((p / '.git').exists() for p in [out, *out.parents]):
        parser.error('use a scratch directory outside Git')
    out.mkdir(parents=True, exist_ok=True)
    pronunciation = {}
    for name in args.packs:
        kind = SOURCES[name][0]
        if kind in ('domain', 'hot') and not pronunciation:
            pronunciation = readings()
        pack = compile_pack(kind, entries(kind, fetch(name), pronunciation))
        dest = out / (name + '.olx')
        with tempfile.NamedTemporaryFile(dir=out, delete=False) as tmp:
            tmp.write(pack)
        Path(tmp.name).replace(dest)
        print(hashlib.sha256(pack).hexdigest(), dest, flush=True)


if __name__ == '__main__':
    main()
