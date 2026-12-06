#!/usr/bin/env python3
"""Reproduce the mobile native lexicon from attributed upstream data (no pip deps).
Usage: python3 scripts/build-ime-native-lexicon.py SOURCE_DIRECTORY
SOURCE_DIRECTORY contains base.yaml and en-frequency.txt; verify upstream hashes in README.
"""
import hashlib
import pathlib
import re
import sys

source = pathlib.Path(sys.argv[1])
expected = {
    'base.yaml': 'c1f07daa4680a437a04169211e4a80b19923fd61cff322753d3ee98a7e1bffc8',
    'en-frequency.txt': '5351ff405b1126ef555791dd4d9798a48e3e9a501a9fc481a9da957752cfb458',
}
for name, digest in expected.items():
    if hashlib.sha256((source / name).read_bytes()).hexdigest() != digest:
        raise SystemExit(f'{name}: source hash does not match versioned resource')
out = pathlib.Path(__file__).resolve().parents[1] / 'openless-all/app/crates/openless-core/src/ime_host_bridge/data'
out.mkdir(parents=True, exist_ok=True)
zh = {}
for line in (source / 'base.yaml').read_text().splitlines():
    fields = line.split('\t')
    if len(fields) < 3 or not fields[2].isdigit() or int(fields[2]) == 0:
        continue
    text, pinyin, count = fields[:3]
    pinyin = pinyin.replace(' ', '')
    if not re.fullmatch('[a-z]{2,32}', pinyin) or not 2 <= len(text) <= 12 or not all('\u3400' <= c <= '\u9fff' for c in text):
        continue
    key = (pinyin, text)
    zh[key] = max(zh.get(key, 0), int(count))
zh = sorted(zh.items(), key=lambda p: (-p[1], p[0]))[:24000]
en = []
for line in (source / 'en-frequency.txt').read_text().splitlines():
    word, count = line.rsplit(' ', 1)
    if re.fullmatch('[a-z]{2,32}', word):
        en.append((word, int(count)))
en = sorted(en, key=lambda p: (-p[1], p[0]))[:16000]
(out / 'zh.tsv').write_text(''.join(f'{p}\t{t}\t{n}\n' for (p, t), n in zh))
(out / 'en.tsv').write_text(''.join(f'{w}\t{n}\n' for w, n in en))
for name in ['base.yaml', 'en-frequency.txt']:
    print(name, hashlib.sha256((source / name).read_bytes()).hexdigest())
print('Chinese', len(zh), 'English', len(en))
