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
    '8105.yaml': ('iDvel/rime-ice/88bf44d41b4f33ed2578b896e9d9606b572f7592/cn_dicts/8105.dict.yaml', '1f9a42b91dea6982baee2551981780271aeffd78876662b9c9f324e56b37b120'),
    'base.yaml': ('iDvel/rime-ice/88bf44d41b4f33ed2578b896e9d9606b572f7592/cn_dicts/base.dict.yaml', 'c1f07daa4680a437a04169211e4a80b19923fd61cff322753d3ee98a7e1bffc8'),
    'en-frequency.txt': ('hermitdave/FrequencyWords/525f9b560de45753a5ea01069454e72e9aa541c6/content/2018/en/en_50k.txt', '5351ff405b1126ef555791dd4d9798a48e3e9a501a9fc481a9da957752cfb458'),
}


# Canonical upstream: RIME-LMDG was renamed to rime-wanxiang-data.
EMOJI_REF = 'rime/rime-emoji/39d232996de79a95d7bf4b5e8533feed5326b075/'
DOUBLE_REF = 'rime/rime-double-pinyin/01a13287cbd27819be1c34fa1ddc1b3643d5001b/'
WANXIANG_REF = 'amzxyz/rime-wanxiang-data/0694dcca1f0d02d3a4eede6ee39719717fc895c1/'
SOURCES.update({
    'emoji.json': (EMOJI_REF + 'opencc/emoji.json', '26fe9074c1596aebe08f19f5f66f47833fa9be940abcaa49d24a790256c09848'),
    'emoji_word.txt': (EMOJI_REF + 'opencc/emoji_word.txt', '301d3ea25833186aa89369ecc515f8f43fe6d9db2a9794df083f7316375b18f5'),
    'emoji_category.txt': (EMOJI_REF + 'opencc/emoji_category.txt', '325d5e92977a16fe00ed83cc202899e1ccecfd2912cd5f34eeee28fa76e2e69f'),
    'rime-emoji-LICENSE': (EMOJI_REF + 'LICENSE', 'da7eabb7bafdf7d3ae5e9f223aa5bdc1eece45ac569dc21b3b037520b4464768'),
    'rime-emoji-AUTHORS': (EMOJI_REF + 'AUTHORS', '4c701679925c37897b2e60f34aad73c40fa8fa484ee228be85b923207de5f195'),
    'rime-double-pinyin-LICENSE': (DOUBLE_REF + 'LICENSE', '8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903'),
    'rime-double-pinyin-AUTHORS': (DOUBLE_REF + 'AUTHORS', '2054d01e692dd893d63667f2d873e7742af3df834b59a74ad1b6a22f5439647d'),
    'wanxiang-LICENSE': (WANXIANG_REF + 'LICENSE', '9e5f1b3c610b9c2da5c313bf81d577a7d1acec686bdb0384edefa6df0f90cd94'),
    'wanxiang-LICENSE-SCOPE.md': (WANXIANG_REF + 'LICENSE-SCOPE.md', '41ba4ac41b6a28a117c172dd22fc8cf31ff3902f79737cc22e22b9412af624f4'),
    'wanxiang-NOTICE.md': (WANXIANG_REF + 'NOTICE.md', '6c624b06a54d95ad2a33a3200481107f9f8d029dd3e7a224988653daa04bca13'),
    'wanxiang-lts-zh-hans.gram': ('https://github.com/amzxyz/rime-wanxiang-data/releases/download/LTS/wanxiang-lts-zh-hans.gram', '9f521bdb673cd6b75d48c720955b4fdccc0dcdf746bde605b810026e54448a2f'),
})
for suffix, digest in {
    '': '763430a99d0cd693805766b49d60b9092bc2af0ca26eb107f1d044566ce765d3',
    '_abc': 'bb57bc3f3436aa1e9c98e7ad1a7f2b84810dbedc971f659d9bdfe2b5c81eac4f',
    '_flypy': '6b522a7e9cb743474287a14678597460bd124369f32573dd63e8f04e7c41d4b9',
    '_mspy': 'c72dc607000b39795ab267f80ec8727c6551015579b735a839f198422a75d7a2',
    '_pyjj': '31903e5cfc2e9c7cd959685cff91ae0f4634238238494dcf6904ad7fba330811',
    '_st': 'c62437635fd08b96cb5112a9eefae4395a0bf50dbb8faffb1d014ca463eb6d7e',
}.items():
    name = 'double_pinyin' + suffix + '.schema.yaml'
    SOURCES[name] = (DOUBLE_REF + name, digest)


def sha256(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def external_output(out):
    out = out.resolve()
    checkout = APP.parents[1]
    if out == checkout or checkout in out.parents:
        raise ValueError('IME assets must be generated outside the Git checkout')
    return out


def stage_upstreams(out, wanxiang=False):
    import json
    out = external_output(out)
    out.mkdir(parents=True, exist_ok=True)
    for name in SOURCES:
        if name.startswith(('emoji', 'rime-emoji-', 'double_pinyin', 'rime-double-pinyin-')):
            shutil.copy2(fetch(name), out / name)
    model = out / 'wanxiang-lts-zh-hans.gram'
    if wanxiang:
        for name in ('wanxiang-LICENSE', 'wanxiang-LICENSE-SCOPE.md', 'wanxiang-NOTICE.md'):
            shutil.copy2(fetch(name), out / name)
        # Explicit opt-in fails closed on network/hash errors; absence at runtime falls back.
        shutil.copy2(fetch(model.name), model)
    else:
        # Reusing a build directory must not silently retain a previously opted-in model.
        for name in ('wanxiang-lts-zh-hans.gram', 'wanxiang-LICENSE', 'wanxiang-LICENSE-SCOPE.md', 'wanxiang-NOTICE.md'):
            (out / name).unlink(missing_ok=True)
    (out / 'rime-upstreams.lock.json').write_text(json.dumps({
        name: {'source': source, 'sha256': digest}
        for name, (source, digest) in SOURCES.items()
        if (out / name).is_file()
    }, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')


def fetch(name):
    source, digest = SOURCES[name]
    path = CACHE / digest / name
    if path.is_file():
        if sha256(path) != digest:
            raise RuntimeError('Corrupt cached IME source: ' + str(path))
        return path
    path.parent.mkdir(parents=True, exist_ok=True)
    # Unique temporary files also permit parallel Android/Harmony builds.
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as output:
        temporary = Path(output.name)
        try:
            url = source if source.startswith('https://') else 'https://raw.githubusercontent.com/' + source
            with urllib.request.urlopen(url, timeout=120) as response:
                shutil.copyfileobj(response, output)
            output.close()
            if sha256(temporary) != digest:
                raise RuntimeError('IME source SHA-256 mismatch: ' + source)
            temporary.replace(path)
        finally:
            temporary.unlink(missing_ok=True)
    return path


def stage_wubi(out):
    out = external_output(out)
    out.mkdir(parents=True, exist_ok=True)
    for name in ('wubi86.dict.yaml', 'wubi98.dict.yaml'):
        shutil.copy2(fetch(name), out / name)
    shutil.copy2(fetch('GPL-3.0.txt'), out / 'wubi-GPL-3.0.txt')


def generate_lexicon(out):
    out = external_output(out)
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
    # Keep the general word budget, but retain explicitly reviewed everyday phrases
    # whose upstream counts put them below the cutoff.
    everyday = {'红烧排骨'}
    supplements = {key: count for key, count in zh.items() if key[1] in everyday}
    ranked = sorted(zh.items(), key=lambda p: (-p[1], p[0]))[:96000]
    zh = ranked[:24000]
    long_phrases = [(key, count) for key, count in ranked[24000:] if key not in supplements]
    singles = {}
    for line in fetch('8105.yaml').read_text(encoding='utf-8').splitlines():
        fields = line.split('\t')
        if len(fields) < 3:
            continue
        text, pinyin, count = fields[:3]
        if (len(text) == 1 and '\u3400' <= text <= '\u9fff'
                and re.fullmatch('[a-z]{1,6}', pinyin) and count.isdigit() and int(count) > 0):
            key = (pinyin, text)
            singles[key] = max(singles.get(key, 0), int(count))
    if not singles or {key[1] for key in supplements} != everyday:
        raise RuntimeError('Missing upstream IME fallback rows')
    en = []
    for line in fetch('en-frequency.txt').read_text(encoding='utf-8').splitlines():
        word, count = line.rsplit(' ', 1)
        if re.fullmatch('[a-z]{2,32}', word):
            en.append((word, int(count)))
    # Same pinned CC BY-SA source and attribution; retain more proper/common words
    # for mixed composition, not only the small high-frequency prediction lane.
    en = sorted(en, key=lambda p: (-p[1], p[0]))[:32000]
    if (len(ranked), len(en)) != (96000, 32000):
        raise RuntimeError('Unexpected upstream lexicon counts')
    rows = dict(zh) | supplements | singles
    rows = sorted(rows.items(), key=lambda p: (-p[1], p[0]))
    (out / 'zh.tsv').write_text(''.join(f'{p}\t{t}\t{n}\n' for (p, t), n in rows), encoding='utf-8')
    (out / 'zh-long.tsv').write_text(''.join(f'{p}\t{t}\t{n}\n' for (p, t), n in long_phrases), encoding='utf-8')
    (out / 'en.tsv').write_text(''.join(f'{w}\t{n}\n' for w, n in en), encoding='utf-8')
    notices = APP / 'crates/openless-core/src/ime_host_bridge/data'
    for name in ('RIME-LICENSE', 'CC-BY-SA-4.0.txt', 'README.md'):
        shutil.copy2(notices / name, out / ('native-lexicon-' + name))


if __name__ == '__main__':
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=CACHE / 'data')
    parser.add_argument('--wanxiang', action='store_true', help='Opt in to the 382 MB verified LTS language model')
    args = parser.parse_args()
    stage_upstreams(args.output, args.wanxiang)
    stage_wubi(args.output)
    generate_lexicon(args.output)
    print(args.output)
