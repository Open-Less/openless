#!/usr/bin/env python3
"""Pinned mobile dictionaries. Download cache and generated assets stay outside Git.

Upstream licenses are unchanged: Wubi86 LGPL-3.0, Wubi98/Rime Ice GPL-3.0,
FrequencyWords content CC BY-SA 4.0. See the adjacent resource READMEs.
"""
import hashlib
import os
from pathlib import Path
import shutil
import tempfile
import urllib.request

APP = Path(__file__).resolve().parents[1]
CACHE = Path(os.environ.get('OPENLESS_CACHE_ROOT', '/data-win/openless-cache')) / 'ime-assets'
# Every remotely fetched byte is checked, including when reusing the download cache.
SOURCES = {
    'GPL-3.0.txt': ('iDvel/rime-ice/88bf44d41b4f33ed2578b896e9d9606b572f7592/LICENSE', '3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986'),
    'wubi86.dict.yaml': ('rime/rime-wubi/152a0d3f3efe40cae216d1e3b338242446848d07/wubi86.dict.yaml', 'f833d86b72341fe82e069a425b6625f29ef85f1bc0f34f6fb7975fe514888b5a'),
    'wubi98.dict.yaml': ('lotem/rime-wubi98/0bc5b2b296f536d38ffe38381d37e5011da55e59/wubi98.dict.yaml', '3aa57de7f4457c0eada32447a2b38a8180863cc09ec3ce3160d4c07850c37037'),
    'base.yaml': ('iDvel/rime-ice/88bf44d41b4f33ed2578b896e9d9606b572f7592/cn_dicts/base.dict.yaml', 'c1f07daa4680a437a04169211e4a80b19923fd61cff322753d3ee98a7e1bffc8'),
    'en-frequency.txt': ('hermitdave/FrequencyWords/525f9b560de45753a5ea01069454e72e9aa541c6/content/2018/en/en_50k.txt', '5351ff405b1126ef555791dd4d9798a48e3e9a501a9fc481a9da957752cfb458'),
}


def fetch(name):
    source, digest = SOURCES[name]
    path = CACHE / digest / name
    if path.is_file():
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise RuntimeError('Corrupt cached IME source: ' + str(path))
        return path
    path.parent.mkdir(parents=True, exist_ok=True)
    # Unique temporary files also permit parallel Android/Harmony builds.
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as output:
        temporary = Path(output.name)
        try:
            with urllib.request.urlopen('https://raw.githubusercontent.com/' + source, timeout=120) as response:
                shutil.copyfileobj(response, output)
            output.close()
            if hashlib.sha256(temporary.read_bytes()).hexdigest() != digest:
                raise RuntimeError('IME source SHA-256 mismatch: ' + source)
            temporary.replace(path)
        finally:
            temporary.unlink(missing_ok=True)
    return path


def stage_wubi(out):
    out.mkdir(parents=True, exist_ok=True)
    for name in ('wubi86.dict.yaml', 'wubi98.dict.yaml'):
        shutil.copy2(fetch(name), out / name)
    shutil.copy2(fetch('GPL-3.0.txt'), out / 'wubi-GPL-3.0.txt')


def generate_lexicon(out):
    import re
    out.mkdir(parents=True, exist_ok=True)
    zh = {}
    for line in fetch('base.yaml').read_text(encoding='utf-8').splitlines():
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
    for line in fetch('en-frequency.txt').read_text(encoding='utf-8').splitlines():
        word, count = line.rsplit(' ', 1)
        if re.fullmatch('[a-z]{2,32}', word):
            en.append((word, int(count)))
    en = sorted(en, key=lambda p: (-p[1], p[0]))[:16000]
    if (len(zh), len(en)) != (24000, 16000):
        raise RuntimeError('Unexpected upstream lexicon counts')
    (out / 'zh.tsv').write_text(''.join(f'{p}\t{t}\t{n}\n' for (p, t), n in zh), encoding='utf-8')
    (out / 'en.tsv').write_text(''.join(f'{w}\t{n}\n' for w, n in en), encoding='utf-8')
    notices = APP / 'crates/openless-core/src/ime_host_bridge/data'
    for name in ('RIME-LICENSE', 'CC-BY-SA-4.0.txt', 'README.md'):
        shutil.copy2(notices / name, out / ('native-lexicon-' + name))


if __name__ == '__main__':
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=CACHE / 'data')
    args = parser.parse_args()
    stage_wubi(args.output)
    generate_lexicon(args.output)
    print(args.output)
