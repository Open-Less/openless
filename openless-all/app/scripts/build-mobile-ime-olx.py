#!/usr/bin/env python3
"""Compile and stage only the pinned Rime Ice base, characters and English packs offline.

Optional, explicit, local-only opt-in: ``--with-ext`` folds the locked Rime Ice
``ext`` dictionary (``ime-native-sources.json`` entry ``ext``: GPL-3.0,
SHA-256 pinned) into the base pack. It is never fetched, never on by default,
and fails closed unless the local bytes match the lock. See
``merge_ext_rows`` and mobile-ime-olx.md.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import tempfile

HERE = Path(__file__).resolve().parent
COMPILER = runpy.run_path(str(HERE / 'ime-native.py'))
PACKS = ('base', 'characters', 'english')
CACHE_NAMES = {'base': 'base.yaml', 'characters': '8105.yaml', 'english': 'en.dict.yaml'}
NOTICES = HERE.parent / 'crates/openless-core/src/ime_host_bridge/data'
# Optional ext merge (opt-in only). The lock entry must stay GPL-3.0/pinyin;
# anything else fails closed. There is deliberately no ext .olx pack: the Rust
# loader requires exactly base/characters/english, so ext folds into base.
OPTIONAL_EXT_LICENSE = 'GPL-3.0'
OPTIONAL_EXT_CACHE_NAME = 'ext.yaml'
DEFAULT_EXT_MAX_NEW_WEIGHT = 100000
DEFAULT_EXT_MAX_NEW_ENTRIES = 50000


def _normalized_code(code):
    return ' '.join(code.replace('ü', 'v').split())


def _ext_rejection(word, code):
    """Mirror compile_pack validity, plus syllable count for all-CJK words."""
    if not word.isprintable() or any(ch.isspace() for ch in word):
        return 'bad_word'
    if not 0 < len(word.encode()) <= 256:
        return 'bad_word'
    if len(code) > 96 or not re.fullmatch(r'[a-z]+(?: [a-z]+)*', code):
        return 'bad_code'
    if all('\u3400' <= ch <= '\u9fff' for ch in word) and len(code.split()) != len(word):
        return 'syllable_count_mismatch'
    return None


def merge_ext_rows(base_rows, ext_rows, max_new_weight, max_new_entries):
    """Fold locked ext rows into base rows. Returns (rows, report).

    Existing (word, code) weights never decrease; a duplicate ext row may only
    raise a base weight with its capped contribution. New (word, code) keys --
    including new readings of known words, so polyphones survive -- enter with
    weight capped at max_new_weight, at most max_new_entries of them, chosen
    deterministically by descending capped weight. Higher capped weights
    always win outright; only a tie straddling the limit is sampled, by a
    stable SHA-256 of (code, word) -- never by code/word lexical order, so a
    partial tier is spread across spellings instead of truncating at the
    first code (e.g. ``dai``). Duplicate/base keys are never in the candidate
    pool, so original words and readings keep their protection unaffected.
    """
    merged = {}
    for word, code, weight in base_rows:
        key = (word, _normalized_code(code))
        merged[key] = min(0xffffffff, max(weight, merged.get(key, 1)))
    report = {'ext_rows': 0, 'duplicates': 0, 'capped': 0, 'rejected': {},
              'new_candidates': 0, 'new_added': 0, 'new_dropped_by_limit': 0}
    candidates = {}
    for word, raw_code, weight in ext_rows:
        report['ext_rows'] += 1
        code = _normalized_code(raw_code)
        reason = _ext_rejection(word, code)
        if reason:
            report['rejected'][reason] = report['rejected'].get(reason, 0) + 1
            continue
        capped = min(weight, max_new_weight)
        if capped != weight:
            report['capped'] += 1
        key = (word, code)
        if key in merged:
            report['duplicates'] += 1
            merged[key] = max(merged[key], capped)
        else:
            candidates[key] = max(capped, candidates.get(key, 0))
    report['new_candidates'] = len(candidates)
    report['new_cut_weight'] = None
    report['new_cut_tier_candidates'] = 0
    report['new_cut_tier_taken'] = 0
    report['new_cut_tier_hash_selected'] = 0
    # Group by capped weight, highest first. Fully-taken tiers are unaffected
    # by the sampling rule; only the tier straddling the limit is hash-sampled.
    tiers = {}
    for key, capped in candidates.items():
        tiers.setdefault(capped, []).append(key)
    remaining = max_new_entries
    for capped in sorted(tiers, reverse=True):
        if remaining <= 0:
            break
        tier = tiers[capped]
        report['new_cut_weight'] = capped
        report['new_cut_tier_candidates'] = len(tier)
        if len(tier) <= remaining:
            chosen = tier
        else:
            # Stable hash: SHA-256 over code and word, no lexical ordering.
            chosen = sorted(tier, key=lambda k: hashlib.sha256(
                (k[1] + '\x1f' + k[0]).encode('utf-8')).digest())[:remaining]
            report['new_cut_tier_hash_selected'] = len(chosen)
        for word, code in chosen:
            merged[(word, code)] = capped
            report['new_added'] += 1
        report['new_cut_tier_taken'] = len(chosen)
        remaining -= len(chosen)
    report['new_dropped_by_limit'] = len(candidates) - report['new_added']
    return [(word, code, weight) for (word, code), weight in merged.items()], report


def _load_ext(data):
    """Verify the locked ext entry, then parse it. Fail closed on any drift."""
    kind, license_, upstream, digest = COMPILER['SOURCES']['ext']
    if kind != 'pinyin' or license_ != OPTIONAL_EXT_LICENSE:
        raise ValueError(f'ext: lock must be pinyin/{OPTIONAL_EXT_LICENSE}, got {kind}/{license_}')
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError('ext: source digest mismatch')
    return list(COMPILER['table'](data.decode('utf-8-sig'))), {'source': upstream, 'sha256': digest,
                                                              'license': license_}


def generate(output, source_dir=None, cache=None, *, with_ext=False,
             ext_max_new_weight=DEFAULT_EXT_MAX_NEW_WEIGHT,
             ext_max_new_entries=DEFAULT_EXT_MAX_NEW_ENTRIES):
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
    ext_rows = ext_meta = None
    if with_ext:
        # Local only: resolved exactly like the base packs, never fetched.
        _, _, _, ext_digest = COMPILER['SOURCES']['ext']
        ext_path = source_dir / 'ext.yaml' if source_dir else cache / ext_digest / OPTIONAL_EXT_CACHE_NAME
        ext_rows, ext_meta = _load_ext(ext_path.read_bytes())
    # Compile everything before changing staging output, including on cache-hit builds.
    files = {}
    lock = {}
    ext_report = {}
    for name, (data, upstream, digest) in sources.items():
        kind = COMPILER['SOURCES'][name][0]
        rows = list(COMPILER['table'](data.decode('utf-8-sig')))
        if with_ext and name == 'base':
            rows, ext_report = merge_ext_rows(rows, ext_rows, ext_max_new_weight, ext_max_new_entries)
        pack = COMPILER['compile_pack'](kind, rows)
        files[name + '.olx'] = pack
        # Preserve original comments, contributor attribution and corresponding source.
        files['native-source-' + name + '.yaml'] = data
        lock[name] = {'source': upstream, 'sha256': digest,
                      'output_sha256': hashlib.sha256(pack).hexdigest(), 'license': 'GPL-3.0'}
    runtime = {name: {'output_sha256': row['output_sha256']} for name, row in lock.items()}
    files['native-olx-sources.json'] = (json.dumps(runtime, sort_keys=True, indent=2) + '\n').encode()
    if with_ext:
        # Folded into base.olx (no fourth pack); provenance records the merge, the
        # strict runtime manifest stays exactly base/characters/english.
        lock['base']['ext_overlay'] = {**ext_meta, 'max_new_weight': ext_max_new_weight,
                                       'max_new_entries': ext_max_new_entries, **ext_report}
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
    parser.add_argument('--with-ext', action='store_true',
                        help='opt-in, local-only: fold the locked Rime Ice ext dictionary '
                             '(GPL-3.0, SHA-pinned in ime-native-sources.json) into base.olx; '
                             'never fetched and never applied by default')
    parser.add_argument('--ext-max-new-weight', type=int, default=DEFAULT_EXT_MAX_NEW_WEIGHT,
                        help='cap for weights contributed by ext rows (default %(default)s)')
    parser.add_argument('--ext-max-new-entries', type=int, default=DEFAULT_EXT_MAX_NEW_ENTRIES,
                        help='max new (word, code) keys ext may add to base (default %(default)s); '
                             '0 disables new keys, duplicates still merge')
    parser.add_argument('--source-dir', type=Path,
                        default=Path(os.environ['OPENLESS_IME_OLX_SOURCE_DIR'])
                        if os.environ.get('OPENLESS_IME_OLX_SOURCE_DIR') else None,
                        help='local base.yaml, characters.yaml and english.yaml, checked against the source lock')
    args = parser.parse_args()
    if args.ext_max_new_weight < 0 or args.ext_max_new_entries < 0:
        parser.error('--ext-max-new-weight and --ext-max-new-entries must be non-negative')
    # Default path keeps the historical two-argument call; ext options are
    # passed only when the overlay is explicitly requested.
    if args.with_ext:
        generate(args.output, args.source_dir, with_ext=True,
                 ext_max_new_weight=args.ext_max_new_weight,
                 ext_max_new_entries=args.ext_max_new_entries)
    else:
        generate(args.output, args.source_dir)


if __name__ == '__main__':
    main()
